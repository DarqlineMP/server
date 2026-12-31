//! World elements: labels, blips, objective markers, world markers, gang zones, building removals, checkpoints and
//! colshapes.

use std::collections::HashSet;

use crate::colshapes::{ColshapeForm, MAX_POLYGON_POINTS};
use crate::ids::{
    BlipId, BuildingRemovalId, CheckpointId, ColshapeId, GangZoneId, LabelId, MarkerId, PlayerId, SeaLevelId,
    TrafficLightsId, VehicleId, WorldCeilingsId, WorldGameSpeedId, WorldGravityId, WorldMarkerId, WorldPropertiesId,
};
use crate::object_models::is_object_model;
use crate::protocol::{
    ATTACH_NONE, ATTACH_PLAYER, ATTACH_VEHICLE, Ceilings, HUD_COLOR_THEME, LABEL_TEXT_LEN, MARKER_TEXT_LEN,
    MAX_BLIP_SIZE, MIN_BLIP_SIZE, TrafficLight, TrafficLights, UI_COLOR_MAX, WORLD_PROPERTIES, blip_ok,
    building_removal_ok, ceilings_ok, checkpoint_ok, game_speed_ok, gang_zone_ok, gravity_ok, label_ok, marker_ok,
    sea_level_ok, world_marker_ok,
};
use crate::protocol::{gang_zone_area_ok, pos_in_world};
use crate::send::Send;
use crate::traffic_lights::{self, TrafficLightsView};
use crate::world_elements::{
    Attach, BlipSpec, BuildingRemovalSpec, CheckpointSpec, GangZoneSpec, LabelSpec, MarkerSpec, WorldMarkerSpec,
};
use crate::world_scope::WorldScope;

use super::error::ApiError;
use super::hud::{hud_color, hud_text};
use super::{ServerApi, field_text, text_field};

/// A label's draw distance when its script names none.
pub const DEFAULT_LABEL_DRAW_DISTANCE: f32 = 20.0;
/// The draw distances a blip takes, in meters.
pub const BLIP_DRAW_DISTANCES: std::ops::RangeInclusive<f32> = 1.0..=20_000.0;
pub const DEFAULT_GANG_ZONE_ALPHA: u8 = 128;

/// A 3D text label to create. `pos` is the offset when attached; an attached label takes its entity's scope.
#[derive(Debug, Clone)]
pub struct LabelParams {
    pub text: String,
    pub color: u32,
    pub pos: [f32; 3],
    pub draw_distance: f32,
    pub attach: Attach,
    pub viewer: Option<PlayerId>,
    pub scope: WorldScope,
}

/// An on-screen marker to create. `icon` indexes `UI_ICONS`; no `color` takes the theme's. An attached one follows its
/// entity and takes its scope.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkerParams {
    pub icon: u8,
    pub color: Option<u32>,
    pub text: String,
    pub pos: [f32; 3],
    pub attach: Attach,
    pub viewer: Option<PlayerId>,
    pub scope: WorldScope,
}

/// A map blip to create. `sprite` 0 is the colored dot; an attached one has no icon and takes its entity's scope.
/// `size` multiplies the native size of the dot or icon; `pulse` makes it pulse on the pause map; `short_range` keeps it
/// off the radar while it is outside the radar's view; `draw_distance` hides it from a player farther away, None never.
#[derive(Debug, Clone, Copy)]
pub struct BlipParams {
    pub sprite: u8,
    pub color: u32,
    pub pos: [f32; 3],
    pub attach: Attach,
    pub viewer: Option<PlayerId>,
    pub scope: WorldScope,
    pub size: f32,
    pub pulse: bool,
    pub short_range: bool,
    pub draw_distance: Option<f32>,
}

/// A gang zone to create: a world rectangle, `min` below `max` on both axes. `visible` is whether everyone sees it from
/// the start.
#[derive(Debug, Clone, Copy)]
pub struct GangZoneParams {
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub color: u32,
    pub alpha: u8,
    pub visible: bool,
    pub scope: WorldScope,
}

/// A gang zone as it is now: `flash_color` is the color it pulses to while it flashes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GangZoneView {
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub color: u32,
    pub alpha: u8,
    pub flash_color: Option<u32>,
    pub scope: WorldScope,
}

/// A removal of the game's buildings to create: those of `model` (every model when None) whose origin lies within
/// `radius` of `pos`, for the players in `scope` (ADR 0071).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuildingRemovalParams {
    pub model: Option<u16>,
    pub pos: [f32; 3],
    pub radius: f32,
    pub scope: WorldScope,
}

/// A sea level to set: the height of the game's sea for the players in `scope` (ADR 0072).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeaLevelParams {
    pub level: f32,
    pub scope: WorldScope,
}

/// A gravity to set: what pulls every vehicle, object and body without its own gravity in `scope` (ADR 0093).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldGravityParams {
    pub gravity: f32,
    pub scope: WorldScope,
}

/// World properties to set: the `WORLD_PROPERTY_*` bits on in `scope`, every other one off (ADR 0137).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldPropertiesParams {
    pub properties: u8,
    pub scope: WorldScope,
}

/// Flight ceilings to set for `scope`, each None for the game's own (ADR 0138).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldCeilingsParams {
    pub ceilings: Ceilings,
    pub scope: WorldScope,
}

const CEILINGS_RANGE: &str = "a ceiling is 0 to 3000 m";

/// A game speed to set: how fast everything in `scope` runs (ADR 0139).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldGameSpeedParams {
    pub speed: f32,
    pub scope: WorldScope,
}

const GAME_SPEED_RANGE: &str = "a game speed is 0.1 to 3";

/// How the traffic lights of a world scope are to work (ADR 0142).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrafficLightsSetting {
    /// The server's cycle.
    Cycle,
    /// The lights the server's cycle shows at the moment of the call, kept, those of pedestrians too.
    Stopped,
    Fixed {
        north_south: TrafficLight,
        east_west: TrafficLight,
    },
}

/// A checkpoint of one player to create. `kind` is a `CHECKPOINT_*`; `next` is where a race checkpoint points.
#[derive(Debug, Clone, Copy)]
pub struct CheckpointParams {
    pub player: PlayerId,
    pub kind: u8,
    pub pos: [f32; 3],
    pub next: [f32; 3],
    pub radius: f32,
    pub color: u32,
    pub scope: WorldScope,
}

/// A world marker to create. `kind` is a `WORLD_MARKER_*`; a ring faces `target`. Without a `viewer` everyone in `scope`
/// sees it and may enter it.
#[derive(Debug, Clone, Copy)]
pub struct WorldMarkerParams {
    pub kind: u8,
    pub pos: [f32; 3],
    pub size: f32,
    pub color: u32,
    pub alpha: u8,
    pub target: [f32; 3],
    pub viewer: Option<PlayerId>,
    pub scope: WorldScope,
}

fn world_marker_spec_ok(spec: &WorldMarkerSpec) -> Result<(), ApiError> {
    if !pos_in_world(spec.pos) {
        return Err(ApiError::InvalidPosition);
    }
    if !world_marker_ok(spec.kind, spec.pos, spec.size, spec.color, spec.target) {
        return Err(ApiError::InvalidPrimitive(
            "world marker kind, size, color or target out of range",
        ));
    }
    Ok(())
}

fn blip_draw_distance_ok(draw_distance: Option<f32>) -> Result<(), ApiError> {
    match draw_distance {
        Some(d) if !BLIP_DRAW_DISTANCES.contains(&d) => {
            Err(ApiError::InvalidPrimitive("blip draw distance out of range"))
        }
        _ => Ok(()),
    }
}

fn attach_wire(attach: Attach) -> (u8, u32) {
    match attach {
        Attach::None => (ATTACH_NONE, 0),
        Attach::Player(id) => (ATTACH_PLAYER, id),
        Attach::Vehicle(id) => (ATTACH_VEHICLE, id),
    }
}

fn label_text_field(text: &str) -> Result<[u8; LABEL_TEXT_LEN], ApiError> {
    if text.is_empty() {
        return Err(ApiError::InvalidPrimitive("empty label text"));
    }
    text_field(text).ok_or(ApiError::InvalidPrimitive("label text too long"))
}

// The polygon message names the limit.
const _: () = assert!(MAX_POLYGON_POINTS == 256);

fn check_colshape_form(form: &ColshapeForm) -> Result<(), ApiError> {
    if form.is_valid() {
        return Ok(());
    }
    Err(ApiError::InvalidPrimitive(match form {
        ColshapeForm::Polygon { .. } => {
            "a polygon colshape needs 3 to 256 points in the world, edges that neither cross nor touch, and max_z above \
             min_z"
        }
        _ => "a colshape needs a position in the world and a size above 0 on every axis",
    }))
}

impl ServerApi<'_> {
    /// Creates a 3D text label; visible to whoever is in its scope within its draw distance.
    pub fn add_label(&mut self, params: LabelParams) -> Result<(LabelId, Vec<Send>), ApiError> {
        let (attach_kind, _) = attach_wire(params.attach);
        if !pos_in_world(params.pos) {
            return Err(ApiError::InvalidPosition);
        }
        if !label_ok(params.color, params.pos, params.draw_distance, attach_kind) {
            return Err(ApiError::InvalidPrimitive(
                "label color, position or draw distance out of range",
            ));
        }
        self.attach_exists(params.attach)?;
        self.viewer_exists(params.viewer)?;
        let spec = LabelSpec {
            text: label_text_field(&params.text)?,
            color: params.color,
            pos: params.pos,
            draw_distance: params.draw_distance,
            attach: params.attach,
            viewer: params.viewer.map(|p| p.0),
            scope: params.scope,
        };
        let (id, sends) = self.roster.add_label(spec).ok_or(ApiError::TooManyPrimitives)?;
        Ok((LabelId(id), sends))
    }

    pub fn remove_label(&mut self, id: LabelId) -> Result<Vec<Send>, ApiError> {
        self.roster.remove_label(id.0).ok_or(ApiError::LabelNotFound(id))
    }

    pub fn set_label_text(&mut self, id: LabelId, text: &str) -> Result<Vec<Send>, ApiError> {
        let text = label_text_field(text)?;
        self.roster
            .edit_label(id.0, |l| l.text = text)
            .ok_or(ApiError::LabelNotFound(id))
    }

    pub fn set_label_color(&mut self, id: LabelId, color: u32) -> Result<Vec<Send>, ApiError> {
        if color > UI_COLOR_MAX {
            return Err(ApiError::InvalidUiColor(color));
        }
        self.roster
            .edit_label(id.0, |l| l.color = color)
            .ok_or(ApiError::LabelNotFound(id))
    }

    /// Moves the label; the offset of an attached one.
    pub fn set_label_position(&mut self, id: LabelId, pos: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        if !pos_in_world(pos) {
            return Err(ApiError::InvalidPosition);
        }
        self.roster
            .edit_label(id.0, |l| l.pos = pos)
            .ok_or(ApiError::LabelNotFound(id))
    }

    /// The label as it is now, or `None` if it is gone; `pos` is the offset of an attached one.
    pub fn label(&self, id: LabelId) -> Option<LabelParams> {
        self.roster.label_spec(id.0).map(|s| LabelParams {
            text: field_text(&s.text),
            color: s.color,
            pos: s.pos,
            draw_distance: s.draw_distance,
            attach: s.attach,
            viewer: s.viewer.map(PlayerId),
            scope: s.scope,
        })
    }

    /// Creates a map blip, visible to whoever is in its scope.
    pub fn add_blip(&mut self, params: BlipParams) -> Result<(BlipId, Vec<Send>), ApiError> {
        let (attach_kind, _) = attach_wire(params.attach);
        if !pos_in_world(params.pos) {
            return Err(ApiError::InvalidPosition);
        }
        if !blip_ok(params.sprite, params.color, params.pos, attach_kind, params.size, 0) {
            return Err(ApiError::InvalidPrimitive(
                "blip icon, color, size or position out of range, or an icon on an attached blip",
            ));
        }
        blip_draw_distance_ok(params.draw_distance)?;
        self.attach_exists(params.attach)?;
        self.viewer_exists(params.viewer)?;
        let spec = BlipSpec {
            sprite: params.sprite,
            color: params.color,
            pos: params.pos,
            attach: params.attach,
            viewer: params.viewer.map(|p| p.0),
            scope: params.scope,
            size: params.size,
            pulse: params.pulse,
            short_range: params.short_range,
            draw_distance: params.draw_distance,
        };
        let (id, sends) = self.roster.add_blip(spec).ok_or(ApiError::TooManyPrimitives)?;
        Ok((BlipId(id), sends))
    }

    pub fn remove_blip(&mut self, id: BlipId) -> Result<Vec<Send>, ApiError> {
        self.roster.remove_blip(id.0).ok_or(ApiError::BlipNotFound(id))
    }

    pub fn set_blip_color(&mut self, id: BlipId, color: u32) -> Result<Vec<Send>, ApiError> {
        if color > UI_COLOR_MAX {
            return Err(ApiError::InvalidUiColor(color));
        }
        self.roster
            .edit_blip(id.0, |b| b.color = color)
            .ok_or(ApiError::BlipNotFound(id))
    }

    /// Sets the multiplier of the native size of the blip's dot or icon.
    pub fn set_blip_size(&mut self, id: BlipId, size: f32) -> Result<Vec<Send>, ApiError> {
        if !(MIN_BLIP_SIZE..=MAX_BLIP_SIZE).contains(&size) {
            return Err(ApiError::InvalidPrimitive("blip size out of range"));
        }
        self.roster
            .edit_blip(id.0, |b| b.size = size)
            .ok_or(ApiError::BlipNotFound(id))
    }

    /// Whether the blip pulses on the pause map.
    pub fn set_blip_pulse(&mut self, id: BlipId, pulse: bool) -> Result<Vec<Send>, ApiError> {
        self.roster
            .edit_blip(id.0, |b| b.pulse = pulse)
            .ok_or(ApiError::BlipNotFound(id))
    }

    /// Whether the blip stays off the radar while it is outside the radar's view; the map always shows it.
    pub fn set_blip_short_range(&mut self, id: BlipId, short_range: bool) -> Result<Vec<Send>, ApiError> {
        self.roster
            .edit_blip(id.0, |b| b.short_range = short_range)
            .ok_or(ApiError::BlipNotFound(id))
    }

    /// Hides the blip from a player farther than `draw_distance`; None shows it at any distance.
    pub fn set_blip_draw_distance(&mut self, id: BlipId, draw_distance: Option<f32>) -> Result<Vec<Send>, ApiError> {
        blip_draw_distance_ok(draw_distance)?;
        self.roster
            .edit_blip(id.0, |b| b.draw_distance = draw_distance)
            .ok_or(ApiError::BlipNotFound(id))
    }

    /// Moves a blip on a coordinate; an attached one follows its entity.
    pub fn set_blip_position(&mut self, id: BlipId, pos: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        if !pos_in_world(pos) {
            return Err(ApiError::InvalidPosition);
        }
        let spec = self.roster.blip_spec(id.0).ok_or(ApiError::BlipNotFound(id))?;
        if spec.attach != Attach::None {
            return Err(ApiError::InvalidPrimitive("an attached blip follows its entity"));
        }
        self.roster
            .edit_blip(id.0, |b| b.pos = pos)
            .ok_or(ApiError::BlipNotFound(id))
    }

    /// The blip as it is now, or `None` if it is gone. An attached one's `pos` is where its entity was at the last
    /// refresh.
    pub fn blip(&self, id: BlipId) -> Option<BlipParams> {
        self.roster.blip_spec(id.0).map(|s| BlipParams {
            sprite: s.sprite,
            color: s.color,
            pos: s.pos,
            attach: s.attach,
            viewer: s.viewer.map(PlayerId),
            scope: s.scope,
            size: s.size,
            pulse: s.pulse,
            short_range: s.short_range,
            draw_distance: s.draw_distance,
        })
    }

    /// Creates an on-screen marker, shown at any distance to whoever is in its scope.
    pub fn add_marker(&mut self, params: MarkerParams) -> Result<(MarkerId, Vec<Send>), ApiError> {
        let (attach_kind, _) = attach_wire(params.attach);
        if !pos_in_world(params.pos) {
            return Err(ApiError::InvalidPosition);
        }
        let color = hud_color(params.color)?;
        if !marker_ok(params.icon, color, params.pos, attach_kind) {
            return Err(ApiError::InvalidPrimitive("marker icon or color out of range"));
        }
        let text: [u8; MARKER_TEXT_LEN] = hud_text(&params.text)?;
        self.attach_exists(params.attach)?;
        self.viewer_exists(params.viewer)?;
        let spec = MarkerSpec {
            icon: params.icon,
            color,
            text,
            pos: params.pos,
            attach: params.attach,
            viewer: params.viewer.map(|p| p.0),
            scope: params.scope,
        };
        let (id, sends) = self.roster.add_marker(spec).ok_or(ApiError::TooManyPrimitives)?;
        Ok((MarkerId(id), sends))
    }

    pub fn remove_marker(&mut self, id: MarkerId) -> Result<Vec<Send>, ApiError> {
        self.roster.remove_marker(id.0).ok_or(ApiError::MarkerNotFound(id))
    }

    /// Changes the marker's text; empty shows only its icon and distance.
    pub fn set_marker_text(&mut self, id: MarkerId, text: &str) -> Result<Vec<Send>, ApiError> {
        let text: [u8; MARKER_TEXT_LEN] = hud_text(text)?;
        self.roster
            .edit_marker(id.0, |m| m.text = text)
            .ok_or(ApiError::MarkerNotFound(id))
    }

    pub fn set_marker_color(&mut self, id: MarkerId, color: Option<u32>) -> Result<Vec<Send>, ApiError> {
        let color = hud_color(color)?;
        self.roster
            .edit_marker(id.0, |m| m.color = color)
            .ok_or(ApiError::MarkerNotFound(id))
    }

    /// Moves a marker on a coordinate; an attached one follows its entity.
    pub fn set_marker_position(&mut self, id: MarkerId, pos: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        if !pos_in_world(pos) {
            return Err(ApiError::InvalidPosition);
        }
        let spec = self.roster.marker_spec(id.0).ok_or(ApiError::MarkerNotFound(id))?;
        if spec.attach != Attach::None {
            return Err(ApiError::InvalidPrimitive("an attached marker follows its entity"));
        }
        self.roster
            .edit_marker(id.0, |m| m.pos = pos)
            .ok_or(ApiError::MarkerNotFound(id))
    }

    /// The marker as it is now, or `None` if it is gone: `color` None for the theme's, the text as `set_marker_text`
    /// cleaned it, and for an attached one `pos` where its entity was at the last refresh.
    pub fn marker(&self, id: MarkerId) -> Option<MarkerParams> {
        self.roster.marker_spec(id.0).map(|s| MarkerParams {
            icon: s.icon,
            color: (s.color != HUD_COLOR_THEME).then_some(s.color),
            text: field_text(&s.text),
            pos: s.pos,
            attach: s.attach,
            viewer: s.viewer.map(PlayerId),
            scope: s.scope,
        })
    }

    /// Creates a gang zone, drawn on the radar and map of whoever sees it in its scope.
    pub fn add_gang_zone(&mut self, params: GangZoneParams) -> Result<(GangZoneId, Vec<Send>), ApiError> {
        if !gang_zone_ok(params.min, params.max, params.color, 0) {
            return Err(ApiError::InvalidPrimitive(
                "a gang zone needs min below max on both axes and a color in range",
            ));
        }
        if !pos_in_world([params.min[0], params.min[1], 0.0]) || !pos_in_world([params.max[0], params.max[1], 0.0]) {
            return Err(ApiError::InvalidPosition);
        }
        let spec = GangZoneSpec {
            min: params.min,
            max: params.max,
            color: params.color,
            alpha: params.alpha,
            flash_color: None,
            scope: params.scope,
        };
        let (id, sends) = self
            .roster
            .add_gang_zone(spec, params.visible)
            .ok_or(ApiError::TooManyPrimitives)?;
        Ok((GangZoneId(id), sends))
    }

    /// Removes the game's buildings that match for the players in the removal's scope; they come back when it is
    /// destroyed and no other removal covers them.
    pub fn add_building_removal(
        &mut self,
        params: BuildingRemovalParams,
    ) -> Result<(BuildingRemovalId, Vec<Send>), ApiError> {
        if params.model.is_some_and(|m| !is_object_model(m)) {
            return Err(ApiError::InvalidPrimitive(
                "a building removal needs a model of the game's map",
            ));
        }
        if !params.pos.iter().all(|v| v.is_finite()) || !pos_in_world(params.pos) {
            return Err(ApiError::InvalidPosition);
        }
        let model = params.model.map_or(crate::protocol::BUILDING_ANY_MODEL, i32::from);
        if !building_removal_ok(model, params.pos, params.radius) {
            return Err(ApiError::InvalidPrimitive(
                "a building removal radius is above 0 and up to 1000 m, up to 250 m without a model",
            ));
        }
        let spec = BuildingRemovalSpec {
            model: params.model,
            pos: params.pos,
            radius: params.radius,
            scope: params.scope,
        };
        let (id, sends) = self
            .roster
            .add_building_removal(spec)
            .ok_or(ApiError::TooManyBuildingRemovals)?;
        Ok((BuildingRemovalId(id), sends))
    }

    /// Sets the sea of the scope to the level, look and gameplay alike, until this one is reset; a later one set for the
    /// same scope takes over while it exists.
    pub fn set_sea_level(&mut self, params: SeaLevelParams) -> Result<(SeaLevelId, Vec<Send>), ApiError> {
        if !sea_level_ok(params.level) {
            return Err(ApiError::InvalidPrimitive("a sea level is -100 to 900 m"));
        }
        let (id, sends) = self
            .roster
            .add_sea_level(params.level, params.scope)
            .ok_or(ApiError::TooManySeaLevels)?;
        Ok((SeaLevelId(id), sends))
    }

    pub fn reset_sea_level(&mut self, id: SeaLevelId) -> Result<Vec<Send>, ApiError> {
        self.roster.remove_sea_level(id.0).ok_or(ApiError::SeaLevelNotFound(id))
    }

    /// The sea level of a world scope, None for the game's own.
    pub fn sea_level(&self, scope: WorldScope) -> Option<f32> {
        self.roster.sea_level(scope)
    }

    /// Sets the gravity of the scope in the game's units (`DEFAULT_GRAVITY` is the game's own, up to `MAX_GRAVITY` either
    /// way; below 0 pulls up) for its vehicles, objects and the bodies without their own (`set_gravity`), until this one
    /// is reset; a later one set for the same scope takes over while it exists.
    pub fn set_world_gravity(&mut self, params: WorldGravityParams) -> Result<(WorldGravityId, Vec<Send>), ApiError> {
        if !gravity_ok(params.gravity) {
            return Err(ApiError::InvalidPhysics("gravity (finite, -0.1..=0.1)"));
        }
        let (id, sends) = self
            .roster
            .add_world_gravity(params.gravity, params.scope)
            .ok_or(ApiError::TooManyWorldGravities)?;
        Ok((WorldGravityId(id), sends))
    }

    /// Gives world gravity `id` a new value, which applies as the latest set for its scope (ADR 0092: a resource's new
    /// value replaces its own).
    pub fn replace_world_gravity(&mut self, id: WorldGravityId, gravity: f32) -> Result<Vec<Send>, ApiError> {
        if !gravity_ok(gravity) {
            return Err(ApiError::InvalidPhysics("gravity (finite, -0.1..=0.1)"));
        }
        self.roster
            .replace_world_gravity(id.0, gravity)
            .ok_or(ApiError::WorldGravityNotFound(id))
    }

    pub fn reset_world_gravity(&mut self, id: WorldGravityId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .remove_world_gravity(id.0)
            .ok_or(ApiError::WorldGravityNotFound(id))
    }

    /// The gravity of a world scope, None for the game's own.
    pub fn world_gravity(&self, scope: WorldScope) -> Option<f32> {
        self.roster.world_gravity(scope)
    }

    /// The scope a world gravity was set for, None once it is reset.
    pub fn world_gravity_scope(&self, id: WorldGravityId) -> Option<WorldScope> {
        self.roster.world_gravity_scope(id.0)
    }

    /// Sets the special properties of the scope (`WORLD_PROPERTY_*` bits, the rest off) until these are reset; later ones
    /// set for the same scope take over while they exist.
    pub fn set_world_properties(
        &mut self,
        params: WorldPropertiesParams,
    ) -> Result<(WorldPropertiesId, Vec<Send>), ApiError> {
        let (id, sends) = self
            .roster
            .add_world_properties(params.properties & WORLD_PROPERTIES, params.scope)
            .ok_or(ApiError::TooManyWorldProperties)?;
        Ok((WorldPropertiesId(id), sends))
    }

    /// Gives world properties `id` a new set, which applies as the latest set for their scope (ADR 0092: a resource's new
    /// value replaces its own).
    pub fn replace_world_properties(&mut self, id: WorldPropertiesId, properties: u8) -> Result<Vec<Send>, ApiError> {
        self.roster
            .replace_world_properties(id.0, properties & WORLD_PROPERTIES)
            .ok_or(ApiError::WorldPropertiesNotFound(id))
    }

    pub fn reset_world_properties(&mut self, id: WorldPropertiesId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .remove_world_properties(id.0)
            .ok_or(ApiError::WorldPropertiesNotFound(id))
    }

    /// The special properties on in a world scope, `WORLD_PROPERTY_*` bits.
    pub fn world_properties(&self, scope: WorldScope) -> u8 {
        self.roster.world_properties(scope)
    }

    /// The scope world properties were set for, None once they are reset.
    pub fn world_properties_scope(&self, id: WorldPropertiesId) -> Option<WorldScope> {
        self.roster.world_properties_scope(id.0)
    }

    /// Sets how high jetpacks and aircraft fly in the scope until these are reset; later ones set for the same scope
    /// take over whole while they exist.
    pub fn set_world_ceilings(
        &mut self,
        params: WorldCeilingsParams,
    ) -> Result<(WorldCeilingsId, Vec<Send>), ApiError> {
        if !ceilings_ok(&params.ceilings) {
            return Err(ApiError::InvalidPrimitive(CEILINGS_RANGE));
        }
        let (id, sends) = self
            .roster
            .add_world_ceilings(params.ceilings, params.scope)
            .ok_or(ApiError::TooManyWorldCeilings)?;
        Ok((WorldCeilingsId(id), sends))
    }

    /// Gives world ceilings `id` new values, which apply as the latest set for their scope (ADR 0092: a resource's new
    /// value replaces its own).
    pub fn replace_world_ceilings(&mut self, id: WorldCeilingsId, ceilings: Ceilings) -> Result<Vec<Send>, ApiError> {
        if !ceilings_ok(&ceilings) {
            return Err(ApiError::InvalidPrimitive(CEILINGS_RANGE));
        }
        self.roster
            .replace_world_ceilings(id.0, ceilings)
            .ok_or(ApiError::WorldCeilingsNotFound(id))
    }

    pub fn reset_world_ceilings(&mut self, id: WorldCeilingsId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .remove_world_ceilings(id.0)
            .ok_or(ApiError::WorldCeilingsNotFound(id))
    }

    /// The flight ceilings of a world scope.
    pub fn world_ceilings(&self, scope: WorldScope) -> Ceilings {
        self.roster.world_ceilings(scope)
    }

    /// The scope world ceilings were set for, None once they are reset.
    pub fn world_ceilings_scope(&self, id: WorldCeilingsId) -> Option<WorldScope> {
        self.roster.world_ceilings_scope(id.0)
    }

    /// Sets how fast the game runs in the scope (`GAME_SPEED` is the game's own, `MIN_GAME_SPEED` to `MAX_GAME_SPEED`)
    /// for everything the game plays there, until this one is reset; a later one set for the same scope takes over while
    /// it exists. What the server times (object moves, the world clock, timers) stays in real time.
    pub fn set_world_game_speed(
        &mut self,
        params: WorldGameSpeedParams,
    ) -> Result<(WorldGameSpeedId, Vec<Send>), ApiError> {
        if !game_speed_ok(params.speed) {
            return Err(ApiError::InvalidPrimitive(GAME_SPEED_RANGE));
        }
        let (id, sends) = self
            .roster
            .add_world_game_speed(params.speed, params.scope)
            .ok_or(ApiError::TooManyWorldGameSpeeds)?;
        Ok((WorldGameSpeedId(id), sends))
    }

    /// Gives world game speed `id` a new value, which applies as the latest set for its scope (ADR 0092: a resource's new
    /// value replaces its own).
    pub fn replace_world_game_speed(&mut self, id: WorldGameSpeedId, speed: f32) -> Result<Vec<Send>, ApiError> {
        if !game_speed_ok(speed) {
            return Err(ApiError::InvalidPrimitive(GAME_SPEED_RANGE));
        }
        self.roster
            .replace_world_game_speed(id.0, speed)
            .ok_or(ApiError::WorldGameSpeedNotFound(id))
    }

    pub fn reset_world_game_speed(&mut self, id: WorldGameSpeedId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .remove_world_game_speed(id.0)
            .ok_or(ApiError::WorldGameSpeedNotFound(id))
    }

    /// The game speed of a world scope, None for the game's own.
    pub fn world_game_speed(&self, scope: WorldScope) -> Option<f32> {
        self.roster.world_game_speed(scope)
    }

    /// The scope a world game speed was set for, None once it is reset.
    pub fn world_game_speed_scope(&self, id: WorldGameSpeedId) -> Option<WorldScope> {
        self.roster.world_game_speed_scope(id.0)
    }

    fn traffic_lights_of(&self, setting: TrafficLightsSetting) -> TrafficLights {
        match setting {
            TrafficLightsSetting::Cycle => TrafficLights::Cycle,
            TrafficLightsSetting::Stopped => self.roster.stopped_traffic_lights(),
            TrafficLightsSetting::Fixed { north_south, east_west } => traffic_lights::fixed(north_south, east_west),
        }
    }

    /// Sets how the traffic lights of `scope` work until this setting is reset; a later one made for the same scope
    /// takes over while it exists. Without any the lights run the server's cycle.
    pub fn set_traffic_lights(
        &mut self,
        setting: TrafficLightsSetting,
        scope: WorldScope,
    ) -> Result<(TrafficLightsId, Vec<Send>), ApiError> {
        let lights = self.traffic_lights_of(setting);
        let (id, sends) = self
            .roster
            .add_traffic_lights(lights, scope)
            .ok_or(ApiError::TooManyTrafficLights)?;
        Ok((TrafficLightsId(id), sends))
    }

    /// Gives setting `id` new lights, which apply as the latest set for its scope (ADR 0092: a resource's new value
    /// replaces its own).
    pub fn replace_traffic_lights(
        &mut self,
        id: TrafficLightsId,
        setting: TrafficLightsSetting,
    ) -> Result<Vec<Send>, ApiError> {
        let lights = self.traffic_lights_of(setting);
        self.roster
            .replace_traffic_lights(id.0, lights)
            .ok_or(ApiError::TrafficLightsNotFound(id))
    }

    pub fn reset_traffic_lights(&mut self, id: TrafficLightsId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .remove_traffic_lights(id.0)
            .ok_or(ApiError::TrafficLightsNotFound(id))
    }

    /// What the traffic lights of a world scope show at this step.
    pub fn traffic_lights(&self, scope: WorldScope) -> TrafficLightsView {
        self.roster.traffic_lights_view(scope)
    }

    /// The scope traffic lights were set for, None once they are reset.
    pub fn traffic_lights_scope(&self, id: TrafficLightsId) -> Option<WorldScope> {
        self.roster.traffic_lights_scope(id.0)
    }

    pub fn remove_building_removal(&mut self, id: BuildingRemovalId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .remove_building_removal(id.0)
            .ok_or(ApiError::BuildingRemovalNotFound(id))
    }

    pub fn building_removal_exists(&self, id: BuildingRemovalId) -> bool {
        self.roster.building_removal_exists(id.0)
    }

    pub fn remove_gang_zone(&mut self, id: GangZoneId) -> Result<Vec<Send>, ApiError> {
        self.roster.remove_gang_zone(id.0).ok_or(ApiError::GangZoneNotFound(id))
    }

    /// Moves the zone onto `min`..`max`.
    pub fn set_gang_zone_area(&mut self, id: GangZoneId, min: [f32; 2], max: [f32; 2]) -> Result<Vec<Send>, ApiError> {
        if !gang_zone_ok(min, max, 0, 0) {
            return Err(ApiError::InvalidPrimitive(
                "a gang zone needs min below max on both axes",
            ));
        }
        if !gang_zone_area_ok(min, max) {
            return Err(ApiError::InvalidPosition);
        }
        // The same rectangle again sends nothing.
        if self.roster.gang_zone_area(id.0) == Some((min, max)) {
            return Ok(Vec::new());
        }
        self.roster
            .edit_gang_zone(id.0, |z| {
                z.min = min;
                z.max = max;
            })
            .ok_or(ApiError::GangZoneNotFound(id))
    }

    /// Recolors the zone; `alpha` None keeps its opacity.
    pub fn set_gang_zone_color(
        &mut self,
        id: GangZoneId,
        color: u32,
        alpha: Option<u8>,
    ) -> Result<Vec<Send>, ApiError> {
        if color > UI_COLOR_MAX {
            return Err(ApiError::InvalidUiColor(color));
        }
        self.roster
            .edit_gang_zone(id.0, |z| {
                z.color = color;
                z.alpha = alpha.unwrap_or(z.alpha);
            })
            .ok_or(ApiError::GangZoneNotFound(id))
    }

    /// Makes the zone pulse between its color and `flash_color`; None stops it.
    pub fn set_gang_zone_flash(&mut self, id: GangZoneId, flash_color: Option<u32>) -> Result<Vec<Send>, ApiError> {
        if let Some(color) = flash_color
            && color > UI_COLOR_MAX
        {
            return Err(ApiError::InvalidUiColor(color));
        }
        self.roster
            .edit_gang_zone(id.0, |z| z.flash_color = flash_color)
            .ok_or(ApiError::GangZoneNotFound(id))
    }

    /// The zone as it is now, or `None` if it is gone.
    pub fn gang_zone(&self, id: GangZoneId) -> Option<GangZoneView> {
        self.roster.gang_zone_spec(id.0).map(|s| GangZoneView {
            min: s.min,
            max: s.max,
            color: s.color,
            alpha: s.alpha,
            flash_color: s.flash_color,
            scope: s.scope,
        })
    }

    /// Whether the zone's show and hide choices show it to `player`; it is drawn only while the player is in its scope
    /// too.
    pub fn gang_zone_shown(&self, id: GangZoneId, player: PlayerId) -> Result<bool, ApiError> {
        self.viewer_exists(Some(player))?;
        self.roster
            .gang_zone_shows(id.0, player.0)
            .ok_or(ApiError::GangZoneNotFound(id))
    }

    /// Shows or hides the zone for one player, or for everyone, which drops the per-player choices. A per-player
    /// choice is dropped when that player leaves.
    pub fn set_gang_zone_visible(
        &mut self,
        id: GangZoneId,
        player: Option<PlayerId>,
        visible: bool,
    ) -> Result<Vec<Send>, ApiError> {
        self.viewer_exists(player)?;
        self.roster
            .set_gang_zone_visible(id.0, player.map(|p| p.0), visible)
            .ok_or(ApiError::GangZoneNotFound(id))
    }

    /// Creates a checkpoint of one player. Entering and leaving it surface as `CheckpointEvent`.
    pub fn add_checkpoint(&mut self, params: CheckpointParams) -> Result<(CheckpointId, Vec<Send>), ApiError> {
        if !pos_in_world(params.pos) || !pos_in_world(params.next) {
            return Err(ApiError::InvalidPosition);
        }
        if !checkpoint_ok(params.kind, params.pos, params.next, params.radius, params.color) {
            return Err(ApiError::InvalidPrimitive(
                "checkpoint kind, position, radius or color out of range",
            ));
        }
        self.viewer_exists(Some(params.player))?;
        let spec = CheckpointSpec {
            player: params.player.0,
            kind: params.kind,
            pos: params.pos,
            next: params.next,
            radius: params.radius,
            color: params.color,
            scope: params.scope,
        };
        let (id, sends) = self.roster.add_checkpoint(spec).ok_or(ApiError::TooManyPrimitives)?;
        Ok((CheckpointId(id), sends))
    }

    /// Removes a checkpoint; no leave event follows.
    pub fn remove_checkpoint(&mut self, id: CheckpointId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .remove_checkpoint(id.0)
            .ok_or(ApiError::CheckpointNotFound(id))
    }

    /// Whether the checkpoint's player is inside it now, or `None` if it is gone.
    pub fn checkpoint_inside(&self, id: CheckpointId) -> Option<bool> {
        self.roster.checkpoint_inside(id.0)
    }

    /// The player a checkpoint belongs to, or `None` if it is gone.
    pub fn checkpoint_player(&self, id: CheckpointId) -> Option<PlayerId> {
        self.roster.checkpoint_player(id.0).map(PlayerId)
    }

    /// The checkpoints of `ids` that still exist, in order, found in one pass over every player's checkpoints rather than
    /// one pass per id.
    pub fn live_checkpoints(&self, ids: Vec<CheckpointId>) -> Vec<CheckpointId> {
        let live: HashSet<u32> = self.roster.checkpoint_ids().collect();
        ids.into_iter().filter(|id| live.contains(&id.0)).collect()
    }

    /// Creates a world marker. Entering and leaving it surface as `WorldMarkerEvent`.
    pub fn add_world_marker(&mut self, params: WorldMarkerParams) -> Result<(WorldMarkerId, Vec<Send>), ApiError> {
        let spec = WorldMarkerSpec {
            kind: params.kind,
            pos: params.pos,
            size: params.size,
            color: params.color,
            alpha: params.alpha,
            target: params.target,
            viewer: params.viewer.map(|p| p.0),
            scope: params.scope,
        };
        world_marker_spec_ok(&spec)?;
        self.viewer_exists(params.viewer)?;
        let (id, sends) = self.roster.add_world_marker(spec).ok_or(ApiError::TooManyPrimitives)?;
        Ok((WorldMarkerId(id), sends))
    }

    /// Removes a world marker; no leave event follows.
    pub fn remove_world_marker(&mut self, id: WorldMarkerId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .remove_world_marker(id.0)
            .ok_or(ApiError::WorldMarkerNotFound(id))
    }

    /// The world marker as it is now, or `None` if it is gone.
    pub fn world_marker(&self, id: WorldMarkerId) -> Option<WorldMarkerParams> {
        self.roster.world_marker_spec(id.0).map(|s| WorldMarkerParams {
            kind: s.kind,
            pos: s.pos,
            size: s.size,
            color: s.color,
            alpha: s.alpha,
            target: s.target,
            viewer: s.viewer.map(PlayerId),
            scope: s.scope,
        })
    }

    /// Changes a world marker's look or place; who is inside is checked again at once.
    pub fn edit_world_marker(
        &mut self,
        id: WorldMarkerId,
        edit: impl FnOnce(&mut WorldMarkerParams),
    ) -> Result<Vec<Send>, ApiError> {
        let mut params = self.world_marker(id).ok_or(ApiError::WorldMarkerNotFound(id))?;
        let (viewer, scope) = (params.viewer, params.scope);
        edit(&mut params);
        let spec = WorldMarkerSpec {
            kind: params.kind,
            pos: params.pos,
            size: params.size,
            color: params.color,
            alpha: params.alpha,
            target: params.target,
            viewer: viewer.map(|p| p.0),
            scope,
        };
        world_marker_spec_ok(&spec)?;
        self.roster
            .edit_world_marker(id.0, |m| *m = spec)
            .ok_or(ApiError::WorldMarkerNotFound(id))
    }

    /// The players inside a world marker as its events have told, ascending; `None` if it is gone.
    pub fn world_marker_players(&self, id: WorldMarkerId) -> Option<Vec<PlayerId>> {
        self.roster
            .world_marker_players(id.0)
            .map(|players| players.into_iter().map(PlayerId).collect())
    }

    /// Creates a colshape. Crossing it surfaces as `ColshapeEvent`; a dead player and a wreck count as outside.
    pub fn add_colshape(&mut self, form: ColshapeForm, scope: WorldScope) -> Result<ColshapeId, ApiError> {
        check_colshape_form(&form)?;
        self.roster
            .add_colshape(form, scope)
            .map(ColshapeId)
            .ok_or(ApiError::TooManyPrimitives)
    }

    /// Removes a colshape; no leave event follows. Its outline goes from whom it was shown to.
    pub fn remove_colshape(&mut self, id: ColshapeId) -> Result<Vec<Send>, ApiError> {
        self.roster.remove_colshape(id.0).ok_or(ApiError::ColshapeNotFound(id))
    }

    pub fn colshape_exists(&self, id: ColshapeId) -> bool {
        self.roster.colshape_exists(id.0)
    }

    /// Gives the colshape a new form, of any kind; who is inside is checked again at once, with its events, on the crossing
    /// budget of each player it moves in or out, as a new colshape does. Applying an edit session's proposal hands that to
    /// the editing player: give a session its own world. The same form again sends nothing.
    pub fn set_colshape_form(&mut self, id: ColshapeId, form: ColshapeForm) -> Result<Vec<Send>, ApiError> {
        check_colshape_form(&form)?;
        match self.roster.colshape_form(id.0) {
            None => Err(ApiError::ColshapeNotFound(id)),
            Some(now) if now == form => Ok(Vec::new()),
            Some(_) => self
                .roster
                .set_colshape_form(id.0, form)
                .ok_or(ApiError::ColshapeNotFound(id)),
        }
    }

    pub fn colshape_form(&self, id: ColshapeId) -> Option<ColshapeForm> {
        self.roster.colshape_form(id.0)
    }

    /// Shows or hides the colshape's outline to the player: its client draws it in an edit session. Nobody is shown one
    /// by default; the choice is dropped when the player leaves.
    pub fn set_colshape_visible(
        &mut self,
        id: ColshapeId,
        player: PlayerId,
        visible: bool,
    ) -> Result<Vec<Send>, ApiError> {
        self.viewer_exists(Some(player))?;
        self.roster
            .set_colshape_shown(id.0, player.0, visible)
            .ok_or(ApiError::ColshapeNotFound(id))
    }

    /// The players inside the colshape now, or `None` if it is gone.
    pub fn colshape_players(&self, id: ColshapeId) -> Option<Vec<PlayerId>> {
        let players = self.roster.colshape_players(id.0)?;
        Some(players.into_iter().map(PlayerId).collect())
    }

    /// The vehicles inside the colshape now, or `None` if it is gone.
    pub fn colshape_vehicles(&self, id: ColshapeId) -> Option<Vec<VehicleId>> {
        let vehicles = self.roster.colshape_vehicles(id.0)?;
        Some(vehicles.into_iter().map(VehicleId).collect())
    }
}
