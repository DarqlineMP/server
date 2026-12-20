//! Preset visual effects.

use std::time::Duration;

use crate::effects::{EffectKind, EffectOwner, EffectSpec};
use crate::ids::EffectId;
use crate::protocol::{MAX_EFFECT_DURATION_MS, MAX_EFFECT_OFFSET, pos_in_world};
use crate::send::Send;
use crate::world_elements::Attach;
use crate::world_scope::WorldScope;

use super::{ApiError, ServerApi};

/// A preset visual effect to create, or as it is now. `pos` is the world position, or the offset from `attach` when
/// attached; an attached effect takes its entity's scope. `duration_ms` is how long it plays, None until removed; read
/// back, it is how long it still plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectParams {
    pub kind: EffectKind,
    pub pos: [f32; 3],
    pub attach: Attach,
    pub duration_ms: Option<u32>,
    pub scope: WorldScope,
}

impl ServerApi<'_> {
    /// Creates an effect of `owner` and plays it for the players of its scope within `EFFECT_STREAM_DISTANCE`, the
    /// nearest `MAX_SHOWN_EFFECTS` for each. It ends by itself after `duration_ms`, and with its entity, its owner's
    /// stop or `remove_effect`.
    pub fn add_effect(&mut self, owner: EffectOwner, params: EffectParams) -> Result<(EffectId, Vec<Send>), ApiError> {
        if !params.pos.iter().all(|v| v.is_finite()) {
            return Err(ApiError::InvalidPosition);
        }
        match params.attach {
            Attach::None if !pos_in_world(params.pos) => return Err(ApiError::InvalidPosition),
            Attach::Player(_) | Attach::Vehicle(_) if params.pos.iter().any(|v| v.abs() > MAX_EFFECT_OFFSET) => {
                return Err(ApiError::InvalidEffect("effect offset out of range"));
            }
            _ => {}
        }
        if params.duration_ms.is_some_and(|d| d == 0 || d > MAX_EFFECT_DURATION_MS) {
            return Err(ApiError::InvalidEffect("effect duration out of range"));
        }
        self.attach_exists(params.attach)?;
        let now = self.roster.now();
        let spec = EffectSpec {
            kind: params.kind,
            pos: params.pos,
            attach: params.attach,
            scope: params.scope,
            expires_at: params.duration_ms.map(|d| now + Duration::from_millis(u64::from(d))),
            owner,
        };
        let (id, sends) = self.roster.add_effect(spec).map_err(ApiError::TooManyEffects)?;
        Ok((EffectId(id), sends))
    }

    pub fn remove_effect(&mut self, id: EffectId) -> Result<Vec<Send>, ApiError> {
        self.roster.remove_effect(id.0).ok_or(ApiError::EffectNotFound(id))
    }

    /// The effect as it is now; None once removed or ended.
    pub fn effect(&self, id: EffectId) -> Option<EffectParams> {
        let now = self.roster.now();
        self.roster.effect_spec(id.0).map(|spec| EffectParams {
            kind: spec.kind,
            pos: spec.pos,
            attach: spec.attach,
            duration_ms: spec.expires_at.map(|t| {
                t.saturating_duration_since(now)
                    .as_millis()
                    .clamp(1, u128::from(MAX_EFFECT_DURATION_MS)) as u32
            }),
            scope: spec.scope,
        })
    }

    /// The live effects of `owner`, oldest first.
    pub fn effects_of(&self, owner: EffectOwner) -> Vec<EffectId> {
        self.roster.effects_of(owner).into_iter().map(EffectId).collect()
    }

    /// Removes every effect of `owner`: its resource stopped.
    pub fn remove_effects_of(&mut self, owner: EffectOwner) -> Vec<Send> {
        self.roster.remove_effects_of(owner)
    }
}
