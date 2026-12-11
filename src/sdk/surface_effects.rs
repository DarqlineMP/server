//! Effects of one vehicle, player, actor or object, and the values of the resources' effects (ADR 0107).

use crate::protocol::{
    EFFECT_GLOW, EFFECT_OPACITY, EFFECT_PROPERTY_NAMES, EFFECT_SCROLL, EFFECT_TINT, EFFECT_UV_OFFSET, EFFECT_UV_SCALE,
    EFFECT_VALUE_FIELDS, MAX_EFFECT_CHANGE_MS, MAX_ENTITY_EFFECTS,
};
use crate::roster::{EntityKey, EntitySurface, SurfaceLayer, TextureTarget};
use crate::send::Send;

use super::ServerApi;
use super::entity_textures::gone;
use super::error::ApiError;

/// A change of an effect's values: the properties a script names, each `None` where it keeps its value. A glow's color
/// and strength change apart.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct EffectPatch {
    pub tint: Option<[f32; 4]>,
    pub glow: Option<[f32; 3]>,
    pub glow_strength: Option<f32>,
    pub opacity: Option<f32>,
    pub scroll: Option<[f32; 2]>,
    pub uv_scale: Option<f32>,
    pub uv_offset: Option<[f32; 2]>,
}

impl EffectPatch {
    // Which values it names, in the order of `EffectValues`.
    fn moved(&self) -> [bool; EFFECT_VALUE_FIELDS] {
        [
            self.tint.is_some(),
            self.glow.is_some(),
            self.glow_strength.is_some(),
            self.opacity.is_some(),
            self.scroll.is_some(),
            self.uv_scale.is_some(),
            self.uv_offset.is_some(),
        ]
    }

    // The bits of the properties it names.
    fn properties(&self) -> u8 {
        let mut bits = 0;
        for (named, bit) in [
            (self.tint.is_some(), EFFECT_TINT),
            (self.glow.is_some() || self.glow_strength.is_some(), EFFECT_GLOW),
            (self.opacity.is_some(), EFFECT_OPACITY),
            (self.scroll.is_some(), EFFECT_SCROLL),
            (self.uv_scale.is_some(), EFFECT_UV_SCALE),
            (self.uv_offset.is_some(), EFFECT_UV_OFFSET),
        ] {
            if named {
                bits |= bit;
            }
        }
        bits
    }
}

impl ServerApi<'_> {
    // The number of effect `effect`: `<resource>.<effect>` of a running resource, or a bare name of `caller`'s.
    fn surface_effect(&self, effect: &str, caller: &str) -> Result<u16, ApiError> {
        let (resource, name) = effect.split_once('.').unwrap_or((caller, effect));
        self.roster
            .resource_effect(resource, name)
            .ok_or(ApiError::UnknownEffect)
    }

    /// Gives entity `key` effect `effect` over its surfaces of `texture` (ADR 0107), or with None takes the one it has
    /// there off. `texture` names a texture of a game model or a material of a resource model, as `set_texture` does;
    /// `caller` is the resource whose effects a bare name names. A scrolling effect goes only on an object. Clients the
    /// entity is shown to draw it from the next streaming pass, which runs here.
    pub(crate) fn set_entity_effect(
        &mut self,
        key: EntityKey,
        texture: &str,
        effect: Option<&str>,
        caller: &str,
    ) -> Result<Vec<Send>, ApiError> {
        let model = self.roster.entity_model(key).ok_or_else(|| gone(key))?;
        let mut effects = self.roster.entity_surfaces(SurfaceLayer::Effects, key).to_vec();
        let at = effects.iter().position(|t| t.name == texture);
        let target = |api: &Self| match api.texture_target(key, model, texture)? {
            TextureTarget::Paintjob => Err(ApiError::EffectOnPaintjob),
            target => Ok(target),
        };
        match (effect, at) {
            (None, Some(at)) => {
                effects.remove(at);
            }
            (None, None) => {
                target(self)?;
            }
            (Some(effect), _) => {
                let number = self.surface_effect(effect, caller)?;
                let (properties, _) = self.roster.effect_values(number).ok_or(ApiError::UnknownEffect)?;
                if properties & EFFECT_SCROLL != 0 && !matches!(key, EntityKey::Object(_)) {
                    return Err(ApiError::ScrollOnlyOnObjects);
                }
                let entry = EntitySurface {
                    name: texture.to_string(),
                    target: target(self)?,
                    number,
                };
                match at {
                    Some(at) => effects[at] = entry,
                    None if effects.len() >= MAX_ENTITY_EFFECTS => return Err(ApiError::TooManyEntityEffects),
                    None => effects.push(entry),
                }
            }
        }
        if effects.as_slice() == self.roster.entity_surfaces(SurfaceLayer::Effects, key) {
            return Ok(Vec::new());
        }
        self.roster.set_entity_surfaces(SurfaceLayer::Effects, key, effects);
        Ok(self.roster.reconcile_streaming())
    }

    /// The effects of entity `key` as (texture, `<resource>.<effect>`); None when the entity is gone.
    pub(crate) fn entity_effect_names(&self, key: EntityKey) -> Option<Vec<(String, String)>> {
        self.roster.entity_model(key)?;
        Some(
            self.roster
                .entity_surfaces(SurfaceLayer::Effects, key)
                .iter()
                .filter_map(|t| {
                    let (resource, effect) = self.roster.resource_effect_name(t.number)?;
                    Some((t.name.clone(), format!("{resource}.{effect}")))
                })
                .collect(),
        )
    }

    /// Changes the properties `patch` names of effect `effect` (`<resource>.<effect>`, or a bare name of `caller`'s) for
    /// every player (ADR 0107): each value it names moves from where it is to the new one over `duration_ms`, and the
    /// others keep their moves. A property the effect does not declare, a value out of its range and a duration over
    /// `MAX_EFFECT_CHANGE_MS` fail.
    pub(crate) fn set_effect(
        &mut self,
        effect: &str,
        caller: &str,
        patch: &EffectPatch,
        duration_ms: u32,
    ) -> Result<Vec<Send>, ApiError> {
        let number = self.surface_effect(effect, caller)?;
        let (properties, mut values) = self.roster.effect_values(number).ok_or(ApiError::UnknownEffect)?;
        if let Some(&(_, name)) = EFFECT_PROPERTY_NAMES
            .iter()
            .find(|&&(bit, _)| patch.properties() & bit != 0 && properties & bit == 0)
        {
            return Err(ApiError::UndeclaredEffectProperty(name));
        }
        if duration_ms > MAX_EFFECT_CHANGE_MS {
            return Err(ApiError::InvalidEffectChange(
                "a change of an effect takes 0..600000 ms",
            ));
        }
        values.tint = patch.tint.unwrap_or(values.tint);
        values.glow = patch.glow.unwrap_or(values.glow);
        values.glow_strength = patch.glow_strength.unwrap_or(values.glow_strength);
        values.opacity = patch.opacity.unwrap_or(values.opacity);
        values.scroll = patch.scroll.unwrap_or(values.scroll);
        values.uv_scale = patch.uv_scale.unwrap_or(values.uv_scale);
        values.uv_offset = patch.uv_offset.unwrap_or(values.uv_offset);
        if let Some(rule) = values.error() {
            return Err(ApiError::InvalidEffectChange(rule));
        }
        Ok(self
            .roster
            .set_effect_values(number, values, patch.moved(), duration_ms))
    }
}
