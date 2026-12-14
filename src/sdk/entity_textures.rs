//! Textures of one vehicle, player, actor or object (ADR 0087): an image or a screen (ADR 0108) of a resource in place
//! of a texture of the entity's model.

use crate::ids::{ActorId, ObjectId, PlayerId, VehicleId};
use crate::protocol::{
    MAX_AREA, MAX_ENTITY_TEXTURES, MAX_SCREEN_CAMERA_FOV, MIN_SCREEN_CAMERA_FOV, camera_point_ok, screen_camera_ok,
    texture_pattern_str_ok,
};
use crate::roster::screens::ScreenCamera;
use crate::roster::{EntityKey, EntitySurface, SurfaceLayer, TextureTarget};
use crate::send::Send;

use super::ServerApi;
use super::error::ApiError;

/// The name of the livery of a vehicle's body.
const PAINTJOB: &str = "paintjob";

pub(super) fn gone(key: EntityKey) -> ApiError {
    match key {
        EntityKey::Vehicle(id) => ApiError::VehicleNotFound(VehicleId(id)),
        EntityKey::Player(id) => ApiError::PlayerNotFound(PlayerId(id)),
        EntityKey::Actor(id) => ApiError::ActorNotFound(ActorId(id)),
        EntityKey::Object(id) => ApiError::ObjectNotFound(ObjectId(id)),
    }
}

impl ServerApi<'_> {
    // What `texture` names on an entity of `model`: the livery of a vehicle, a material of a resource model by its glb
    // name, or a texture of a game model by its name.
    pub(super) fn texture_target(&self, key: EntityKey, model: u32, texture: &str) -> Result<TextureTarget, ApiError> {
        if texture == PAINTJOB {
            return match key {
                EntityKey::Vehicle(_) => Ok(TextureTarget::Paintjob),
                _ => Err(ApiError::PaintjobOnlyOnVehicles),
            };
        }
        let materials = u16::try_from(model)
            .ok()
            .and_then(|m| self.roster.resource_model_materials(m));
        match materials {
            Some(names) => names
                .iter()
                .any(|n| n.as_deref() == Some(texture))
                .then(|| TextureTarget::Material(texture.to_string()))
                .ok_or(ApiError::UnknownModelMaterial(model)),
            None if texture_pattern_str_ok(texture) => Ok(TextureTarget::Name(texture.to_string())),
            None => Err(ApiError::InvalidTextureName),
        }
    }

    // The number of image or screen `image`: `<resource>.<image>` of a running resource, or a bare name of `caller`'s.
    fn entity_image(&self, image: &str, caller: &str) -> Result<u16, ApiError> {
        let (resource, name) = image.split_once('.').unwrap_or((caller, image));
        self.roster
            .resource_image(resource, name)
            .ok_or(ApiError::UnknownEntityImage)
    }

    /// Gives entity `key` image or screen `image` in place of `texture` (ADR 0087, ADR 0108), or with None the texture
    /// its model draws again. `caller` is the resource whose images and screens a bare name names. Clients the entity is
    /// shown to draw it from the next streaming pass, which runs here.
    pub(crate) fn set_entity_texture(
        &mut self,
        key: EntityKey,
        texture: &str,
        image: Option<&str>,
        caller: &str,
    ) -> Result<Vec<Send>, ApiError> {
        let model = self.roster.entity_model(key).ok_or_else(|| gone(key))?;
        let mut textures = self.roster.entity_surfaces(SurfaceLayer::Textures, key).to_vec();
        // A texture is named as it was given, so one comes off even after a reload of models took its material away.
        let at = textures.iter().position(|t| t.name == texture);
        match (image, at) {
            (None, Some(at)) => {
                textures.remove(at);
            }
            (None, None) => {
                self.texture_target(key, model, texture)?;
            }
            (Some(image), _) => {
                let texture = EntitySurface {
                    name: texture.to_string(),
                    target: self.texture_target(key, model, texture)?,
                    number: self.entity_image(image, caller)?,
                };
                match at {
                    Some(at) => textures[at] = texture,
                    None if textures.len() >= MAX_ENTITY_TEXTURES => return Err(ApiError::TooManyEntityTextures),
                    None => textures.push(texture),
                }
            }
        }
        if textures.as_slice() == self.roster.entity_surfaces(SurfaceLayer::Textures, key) {
            return Ok(Vec::new());
        }
        self.roster.set_entity_surfaces(SurfaceLayer::Textures, key, textures);
        Ok(self.roster.reconcile_streaming())
    }

    /// The names of the textures model `model` draws, which `set_texture` and, for a game model, `[textures.*]` take: a
    /// game model's from the catalog of the game's models, sorted; a running resource model's named materials in the
    /// order of its slots. None for a number that is neither. A material named `paintjob` is left out: that name is the
    /// livery.
    pub(crate) fn model_textures(&self, model: u32) -> Option<Vec<String>> {
        let number = u16::try_from(model).ok()?;
        if let Some(materials) = self.roster.resource_model_materials(number) {
            let mut names: Vec<String> = Vec::with_capacity(materials.len());
            for name in materials.iter().flatten() {
                if name != PAINTJOB && !names.contains(name) {
                    names.push(name.clone());
                }
            }
            return Some(names);
        }
        crate::model_textures::game_model_textures(number)
            .map(|textures| textures.iter().map(|t| t.name.to_string()).collect())
    }

    /// The textures of entity `key` as (texture, `<resource>.<image>` or `<resource>.<screen>`); None when the entity is
    /// gone.
    pub(crate) fn entity_texture_names(&self, key: EntityKey) -> Option<Vec<(String, String)>> {
        self.roster.entity_model(key)?;
        Some(
            self.roster
                .entity_surfaces(SurfaceLayer::Textures, key)
                .iter()
                .filter_map(|t| {
                    let (resource, image) = self.roster.resource_image_name(t.number)?;
                    Some((t.name.clone(), format!("{resource}.{image}")))
                })
                .collect(),
        )
    }

    /// Keeps `json` as the latest snapshot of `topic` for screen `screen` of resource `resource` (ADR 0108) and sends it
    /// to every client, now or once its lane has room.
    pub(crate) fn send_screen(
        &mut self,
        resource: &str,
        screen: &str,
        topic: &str,
        json: &str,
    ) -> Result<Vec<Send>, ApiError> {
        self.roster
            .send_screen_data(resource, screen, topic, json)
            .map_err(ApiError::Screen)
    }

    /// Keeps `json` as the latest snapshot of `topic` for the HUD page of resource `resource` (ADR 0123), for every
    /// player or for `player` alone, and sends it, now or once each lane has room.
    pub(crate) fn send_hud(
        &mut self,
        resource: &str,
        player: Option<PlayerId>,
        topic: &str,
        json: &str,
    ) -> Result<Vec<Send>, ApiError> {
        self.roster
            .send_hud_data(resource, player.map(|p| p.0), topic, json)
            .map_err(ApiError::Hud)
    }

    /// Places the camera of camera screen `screen` of resource `resource` (ADR 0108) and sends it to every client in
    /// `camera.scope`; the clients of the scope it stood in before lose it. `fov` is in degrees,
    /// `MIN_SCREEN_CAMERA_FOV..=MAX_SCREEN_CAMERA_FOV`.
    pub(crate) fn set_screen_camera(
        &mut self,
        resource: &str,
        screen: &str,
        camera: ScreenCamera,
    ) -> Result<Vec<Send>, ApiError> {
        if !camera_point_ok(camera.pos) || !camera_point_ok(camera.look_at) {
            return Err(ApiError::InvalidPosition);
        }
        if !(0..=MAX_AREA).contains(&camera.scope.interior) {
            return Err(ApiError::InvalidInterior(camera.scope.interior));
        }
        if !(MIN_SCREEN_CAMERA_FOV..=MAX_SCREEN_CAMERA_FOV).contains(&camera.fov) {
            return Err(ApiError::InvalidCamera("a screen camera's fov is 1 to 170 degrees"));
        }
        if !screen_camera_ok(camera.pos, camera.look_at, camera.fov) {
            return Err(ApiError::InvalidCamera("the camera looks at its own position"));
        }
        self.roster
            .set_screen_camera(resource, screen, camera)
            .map_err(ApiError::Screen)
    }
}
