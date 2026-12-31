//! The world: its weather and each player's own time and weather, garages, model draw distances, hours and physics,
//! surface properties, pickups, objects and actors.

use std::time::Duration;

use crate::actors::{ActorAim, ActorAnim, ActorSeatError, ActorSpec};
use crate::ids::{ActorId, ObjectId, PickupId, PlayerId, VehicleId};
use crate::object_models::{
    is_object_model, is_physical_model, is_pickup_model, is_placeable_model, is_time_model, model_scalable, scale_fits,
};
use crate::objects::{ObjectEditError, ObjectMovement, ObjectParent, ObjectSpec, PedBone};
use crate::pickups::PickupSpec;
use crate::protocol::{
    ANIM_NAME_LEN, GARAGE_COUNT, MAX_AREA, MAX_MODEL_DRAW_DISTANCES, MAX_OBJECT_MATERIAL_SLOT, MAX_OBJECT_MOVE_MS,
    MAX_TIME_HOURS, MAX_TIME_MINUTES, MAX_WEATHER, ModelPhysics, ObjectMaterial, SurfaceProperties, actor_heading_ok,
    is_actor_weapon, model_draw_distance_ok, model_hours_ok, object_offset_ok, object_rotation_ok, object_scale_ok,
};
use crate::protocol::{MAX_VITAL_SET, pickup_pos_in_world, pos_in_world};
use crate::roster::{LookKey, ModelDrawDistance, TooManyModelHours, TooManyModelPhysics, TooManySurfaceProperties};
use crate::send::Send;
use crate::world_scope::WorldScope;

use super::ServerApi;
use super::body::{AnimationParams, MAX_ANIM_TIME_MS, anim_flags, anim_name_field, anim_params};
use super::error::ApiError;

/// The resource that set hours of a model; only it resets them, and its stop does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoursOwner(pub u32);

/// The resource that set physical properties of a model; only it resets them, and its stop does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicsOwner(pub u32);

/// The resource that set properties of a surface; only it resets them, and its stop does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceOwner(pub u32);

/// The scales a pickup is shown at; 1.0 is the game's.
pub const PICKUP_SCALES: std::ops::RangeInclusive<f32> = 0.1..=10.0;

/// What an object follows, as the facade names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectParentId {
    /// The player's root.
    Player(PlayerId),
    /// A bone of the player's body: the offset and rotation are in the bone's frame, which only clients know, so the
    /// server streams and detaches the object at the player's root.
    PlayerBone(PlayerId, PedBone),
    Vehicle(VehicleId),
    Object(ObjectId),
}

impl ObjectParentId {
    fn core(self) -> ObjectParent {
        match self {
            ObjectParentId::Player(id) => ObjectParent::Player(id.0),
            ObjectParentId::PlayerBone(id, bone) => ObjectParent::PlayerBone(id.0, bone),
            ObjectParentId::Vehicle(id) => ObjectParent::Vehicle(id.0),
            ObjectParentId::Object(id) => ObjectParent::Object(id.0),
        }
    }

    fn of(parent: ObjectParent) -> Self {
        match parent {
            ObjectParent::Player(id) => ObjectParentId::Player(PlayerId(id)),
            ObjectParent::PlayerBone(id, bone) => ObjectParentId::PlayerBone(PlayerId(id), bone),
            ObjectParent::Vehicle(id) => ObjectParentId::Vehicle(VehicleId(id)),
            ObjectParent::Object(id) => ObjectParentId::Object(ObjectId(id)),
        }
    }
}

/// What an object hangs on, with its offset and rotation (degrees) relative to the parent, or to the bone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectAttachment {
    pub parent: ObjectParentId,
    pub offset: [f32; 3],
    pub rotation: [f32; 3],
}

/// An object to create. `pos` is the offset and `rot` relative when `parent` is set; `viewer` shows it to that player
/// alone; `stream_distance` is how far from a player's view it is shown, up to `MAX_OBJECT_STREAM_DISTANCE`; `scale` is
/// times the model's size, as `set_object_scale` takes it; `collision` as `set_object_collision` sets it.
#[derive(Debug, Clone, Copy)]
pub struct ObjectParams {
    pub model: u16,
    pub pos: [f32; 3],
    pub rot: [f32; 3],
    pub stream_distance: f32,
    pub parent: Option<ObjectParentId>,
    pub viewer: Option<PlayerId>,
    pub scope: WorldScope,
    pub scale: f32,
    pub collision: bool,
}

/// How a material slot of an object looks instead of its model's: `color` (0xRRGGBB) over the slot's material, the
/// material of slot `source.1` of object model `source.0`, or both, the color then over that material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaterialLook {
    pub color: Option<u32>,
    pub source: Option<(u16, u8)>,
}

/// A static actor to create, or as it is now: a character that stands at `pos` facing `heading` (degrees) and takes
/// no damage. `model` and `variant` are a player skin, as `set_skin` takes them. With `on_ground`, each client stands it
/// on the surface under `pos` (from 2 units above down to 4 below `pos`) rather than at the exact height; the server
/// keeps `pos` as given.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActorParams {
    pub model: u32,
    pub variant: u16,
    pub pos: [f32; 3],
    pub heading: f32,
    pub scope: WorldScope,
    pub on_ground: bool,
}

/// An actor's health and armor, which the server alone keeps, and whether it lies dead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActorVitals {
    pub health: f32,
    pub armor: f32,
    pub dead: bool,
}

/// What an actor aims its weapon at: a world point, or a player it follows on every copy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActorAimTarget {
    Point([f32; 3]),
    Player(PlayerId),
}

/// Read-back of an actor's current animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActorAnimation {
    pub lib: [u8; ANIM_NAME_LEN],
    pub name: [u8; ANIM_NAME_LEN],
    pub params: AnimationParams,
}

/// Shown from this far by default: well past where a map piece matters, within the player view distance.
pub const DEFAULT_OBJECT_STREAM_DISTANCE: f32 = 300.0;
pub const MAX_OBJECT_STREAM_DISTANCE: f32 = 1500.0;
// A movement faster than this is a teleport by mistake: a client cannot carry a player on it.
const MAX_OBJECT_SPEED: f32 = 100.0;

impl ServerApi<'_> {
    /// Freezes one player's clock at HH:MM (validated) until `reset_time`: changes and resyncs of the world clock pass
    /// the player by.
    pub fn set_time(&mut self, id: PlayerId, hours: u8, minutes: u8) -> Result<Send, ApiError> {
        if hours > MAX_TIME_HOURS || minutes > MAX_TIME_MINUTES {
            return Err(ApiError::InvalidTime(hours, minutes));
        }
        self.roster
            .set_time(id.0, hours, minutes)
            .map_err(ApiError::reliable(id))
    }

    /// Returns a player with its own time (`set_time`) to the world clock; nothing goes out for one already on it.
    pub fn reset_time(&mut self, id: PlayerId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .reset_time(id.0, &*self.clock)
            .map(|out| out.into_iter().collect())
            .map_err(ApiError::reliable(id))
    }

    /// The time of day (hours, minutes) the player sees: its own, else the world clock's. None for no such player.
    pub fn player_time(&self, id: PlayerId) -> Option<(u8, u8)> {
        self.roster.player_time(id.0, &*self.clock)
    }

    /// One player's own weather until `reset_weather`, validated 0..=MAX_WEATHER (an out-of-range id would read out of
    /// bounds on the client). A change of the world weather passes the player by.
    pub fn set_weather(&mut self, id: PlayerId, weather: u8) -> Result<Send, ApiError> {
        if weather > MAX_WEATHER {
            return Err(ApiError::InvalidWeather(weather));
        }
        self.roster.set_weather(id.0, weather).map_err(ApiError::reliable(id))
    }

    /// Returns a player with its own weather (`set_weather`) to the world weather; nothing goes out for one already on
    /// it.
    pub fn reset_weather(&mut self, id: PlayerId) -> Result<Vec<Send>, ApiError> {
        self.store_send(id, |roster| roster.reset_weather(id.0))
    }

    /// The weather the player sees: its own, else the world's. None for no such player.
    pub fn player_weather(&self, id: PlayerId) -> Option<u8> {
        self.roster.player_weather(id.0)
    }

    /// Sets the weather of every player without its own, players who join later included (validated like
    /// `set_weather`). Server-wide: it stays after the resource that set it stops. Nothing goes out when it is already
    /// so.
    pub fn set_world_weather(&mut self, weather: u8) -> Result<Vec<Send>, ApiError> {
        if weather > MAX_WEATHER {
            return Err(ApiError::InvalidWeather(weather));
        }
        Ok(self.roster.set_world_weather(weather))
    }

    /// The weather of every player without its own (clear until a resource sets one).
    pub fn world_weather(&self) -> u8 {
        self.roster.world_weather()
    }

    /// Creates a pickup: existence, visual and touch policy only; the effect is the gamemode's (ADR 0019). Refused for a
    /// model no pickup shows, a position off the pickups' world, a scale out of `PICKUP_SCALES` or a `viewer` that is not
    /// connected. Returns the id and stream sends.
    pub fn add_pickup(&mut self, spec: PickupSpec) -> Result<(PickupId, Vec<Send>), ApiError> {
        self.add_pickup_scoped(spec, WorldScope::default())
    }

    /// Same in an explicit world scope (server-only), streamed only to players sharing it.
    pub fn add_pickup_scoped(
        &mut self,
        spec: PickupSpec,
        scope: WorldScope,
    ) -> Result<(PickupId, Vec<Send>), ApiError> {
        if !is_pickup_model(spec.model) {
            return Err(ApiError::InvalidPrimitive("not a pickup model"));
        }
        if !pickup_pos_in_world(spec.pos) {
            return Err(ApiError::InvalidPosition);
        }
        if !PICKUP_SCALES.contains(&spec.scale) {
            return Err(ApiError::InvalidPrimitive("a pickup's scale must be within 0.1..10"));
        }
        self.viewer_exists(spec.viewer)?;
        if self.roster.pickup_room() == 0 {
            return Err(ApiError::TooManyPickups);
        }
        let (id, sends) = self.roster.add_pickup_scoped(spec, scope);
        Ok((PickupId(id), sends))
    }

    /// Moves a pickup under a new revision; its touch policy and respawn stay. `InvalidPosition` off the pickups' world.
    pub fn set_pickup_position(&mut self, id: PickupId, pos: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        if !pickup_pos_in_world(pos) {
            return Err(ApiError::InvalidPosition);
        }
        self.roster
            .set_pickup_position(id.0, pos)
            .ok_or(ApiError::PickupNotFound(id))
    }

    /// Shows or hides the pickup for one player, or for everyone, which drops the per-player choices. A per-player choice
    /// is dropped when that player leaves. Only a player who is shown the pickup can touch it. A pickup created for one
    /// player refuses a choice for another one.
    pub fn set_pickup_visible(
        &mut self,
        id: PickupId,
        player: Option<PlayerId>,
        visible: bool,
    ) -> Result<Vec<Send>, ApiError> {
        self.viewer_exists(player)?;
        let viewer = self.roster.pickup_viewer(id.0).ok_or(ApiError::PickupNotFound(id))?;
        if let (Some(viewer), Some(player)) = (viewer, player)
            && viewer != player.0
        {
            return Err(ApiError::InvalidPrimitive("this pickup is shown only to its player"));
        }
        self.roster
            .set_pickup_visible(id.0, player.map(|p| p.0), visible)
            .ok_or(ApiError::PickupNotFound(id))
    }

    /// The pickup as it is now, or `None` if it is gone; a collectible waiting to respawn is still there.
    pub fn pickup(&self, id: PickupId) -> Option<PickupSpec> {
        self.roster.pickup(id.0).map(|p| PickupSpec {
            model: p.model,
            pos: p.pos,
            scale: p.scale,
            highlight: p.highlight,
            behavior: p.behavior,
            respawn: p.respawn,
            viewer: p.viewer.map(PlayerId),
        })
    }

    /// Whether the pickup's player and its show and hide choices show it to `player`; it is shown only while the player
    /// is in its scope and it is not waiting to respawn too.
    pub fn pickup_shown(&self, id: PickupId, player: PlayerId) -> Result<bool, ApiError> {
        self.viewer_exists(Some(player))?;
        let p = self.roster.pickup(id.0).ok_or(ApiError::PickupNotFound(id))?;
        Ok(p.viewer.is_none_or(|v| v == player.0) && p.visibility.shows(player.0))
    }

    /// Consumes an active COLLECTIBLE (despawn + respawn schedule, or remove) on the gamemode's decision; the effect is
    /// applied separately. `PickupNotFound` for statics and absent/consumed ids (idempotent).
    pub fn collect_pickup(&mut self, id: PickupId) -> Result<Vec<Send>, ApiError> {
        match self.roster.consume_pickup(id.0) {
            Some(sends) => Ok(sends),
            None => Err(ApiError::PickupNotFound(id)),
        }
    }

    /// Removes a server-owned pickup and broadcasts its removal, or `PickupNotFound`.
    pub fn remove_pickup(&mut self, id: PickupId) -> Result<Vec<Send>, ApiError> {
        match self.roster.remove_pickup(id.0) {
            Some(sends) => Ok(sends),
            None => Err(ApiError::PickupNotFound(id)),
        }
    }

    pub(super) fn object_error(id: ObjectId, error: ObjectEditError) -> ApiError {
        match error {
            ObjectEditError::NotFound => ApiError::ObjectNotFound(id),
            ObjectEditError::Attached => ApiError::ObjectAttached(id),
            ObjectEditError::ParentNotFound => ApiError::ObjectParentInvalid("the parent object does not exist"),
            ObjectEditError::Cycle => ApiError::ObjectParentInvalid("an object cannot hang on itself"),
            ObjectEditError::TooDeep => ApiError::ObjectParentInvalid("the attach chain is too long"),
            ObjectEditError::TooFar => ApiError::ObjectParentInvalid("the object is too far from that parent"),
            ObjectEditError::OnBone => ApiError::ObjectParentInvalid(
                "an object on a bone carries no objects, and only an offset places one on a bone",
            ),
            ObjectEditError::Broken => {
                ApiError::InvalidPrimitive("a broken object goes on no bone, and one on a bone does not break")
            }
            ObjectEditError::SatchelOnObject => {
                ApiError::ObjectParentInvalid("an object of the satchel's model (363) cannot hang on another object")
            }
            ObjectEditError::Unbreakable => ApiError::InvalidPrimitive(
                "the object's model never breaks: a game model the game does not break, or a resource model without a \
                 broken look or pieces",
            ),
            ObjectEditError::FixedSize => ApiError::InvalidPrimitive("this object's model keeps its own size"),
            ObjectEditError::TooManySizes => ApiError::InvalidPrimitive(
                "too many models at other sizes in the world: reuse a size or scale fewer models",
            ),
            ObjectEditError::TooLarge => {
                ApiError::InvalidPrimitive("at that scale the object would be larger than any model of the game")
            }
            ObjectEditError::TooManyMaterialSources => ApiError::InvalidPrimitive(
                "objects wear the materials of too many models: reuse a model's materials or reset some",
            ),
        }
    }

    fn check_object_parent(&self, parent: ObjectParentId) -> Result<(), ApiError> {
        match parent {
            ObjectParentId::Player(id) | ObjectParentId::PlayerBone(id, _) if self.player(id).is_none() => {
                Err(ApiError::PlayerNotFound(id))
            }
            ObjectParentId::Vehicle(id) if self.vehicle(id).is_none() => Err(ApiError::VehicleNotFound(id)),
            _ => Ok(()),
        }
    }

    /// Creates an object. Refused for a model no client can place, a pose out of range or an unknown parent or viewer.
    pub fn add_object(&mut self, params: ObjectParams) -> Result<(ObjectId, Vec<Send>), ApiError> {
        // A resource model (ADR 0074) keeps its own size: clients do not scale one.
        let resource_model = self.roster.is_resource_model(params.model);
        if !resource_model && !is_placeable_model(params.model) {
            return Err(ApiError::InvalidPrimitive("not an object model"));
        }
        if !object_rotation_ok(params.rot) {
            return Err(ApiError::InvalidPrimitive(
                "an object's rotation must be finite and in range",
            ));
        }
        if !resource_model {
            Self::check_object_scale(params.model, params.scale)?;
        } else if params.scale != 1.0 {
            return Err(Self::object_error(ObjectId(0), ObjectEditError::FixedSize));
        }
        if !self.roster.object_size_room(params.model, params.scale, None) {
            return Err(Self::object_error(ObjectId(0), ObjectEditError::TooManySizes));
        }
        if !params.stream_distance.is_finite()
            || params.stream_distance <= 0.0
            || params.stream_distance > MAX_OBJECT_STREAM_DISTANCE
        {
            return Err(ApiError::InvalidPrimitive(
                "an object's stream distance is out of range",
            ));
        }
        match params.parent {
            Some(parent) => {
                if !object_offset_ok(params.pos) {
                    return Err(ApiError::InvalidPrimitive("an object's offset is out of range"));
                }
                self.check_object_parent(parent)?;
            }
            None if !pos_in_world(params.pos) => return Err(ApiError::InvalidPosition),
            None => {}
        }
        if let Some(viewer) = params.viewer
            && self.player(viewer).is_none()
        {
            return Err(ApiError::PlayerNotFound(viewer));
        }
        let spec = ObjectSpec {
            model: params.model,
            pos: params.pos,
            rot: params.rot,
            stream_distance: params.stream_distance,
            parent: params.parent.map(ObjectParentId::core),
            viewer: params.viewer.map(|v| v.0),
            scope: params.scope,
            scale: params.scale,
            collision: params.collision,
        };
        if !self.roster.has_object_room() {
            return Err(ApiError::TooManyPrimitives);
        }
        let (id, sends) = self
            .roster
            .add_object(spec)
            .map_err(|e| Self::object_error(ObjectId(0), e))?;
        Ok((ObjectId(id), sends))
    }

    fn check_actor(&self, params: &ActorParams) -> Result<(), ApiError> {
        if !self.skin_ok(params.model) {
            return Err(ApiError::InvalidSkin(params.model));
        }
        if params.variant == 0 {
            return Err(ApiError::InvalidVariant(params.variant));
        }
        if !pos_in_world(params.pos) {
            return Err(ApiError::InvalidPosition);
        }
        if !actor_heading_ok(params.heading) {
            return Err(ApiError::InvalidActorHeading(params.heading));
        }
        if !(0..=MAX_AREA).contains(&params.scope.interior) {
            return Err(ApiError::InvalidInterior(params.scope.interior));
        }
        Ok(())
    }

    /// Creates a static actor, shown to players of its scope within `ACTOR_STREAM_DISTANCE`, the nearest
    /// `MAX_SHOWN_ACTORS` of them at once. Refused for a model that is not a player skin, a pose out of range or past
    /// `MAX_ACTORS`.
    pub fn add_actor(&mut self, params: ActorParams) -> Result<(ActorId, Vec<Send>), ApiError> {
        self.check_actor(&params)?;
        let spec = ActorSpec {
            model: params.model,
            variant: params.variant,
            pos: params.pos,
            heading: params.heading,
            scope: params.scope,
            weapon: 0,
            aim: None,
            seat: None,
            on_ground: params.on_ground,
            clothes: crate::clothing::default_outfit(),
            vulnerable: false,
            firing: false,
        };
        let (id, sends) = self.roster.add_actor(spec).ok_or(ApiError::TooManyActors)?;
        Ok((ActorId(id), sends))
    }

    pub fn remove_actor(&mut self, id: ActorId) -> Result<Vec<Send>, ApiError> {
        self.roster.remove_actor(id.0).ok_or(ApiError::ActorNotFound(id))
    }

    pub fn actor(&self, id: ActorId) -> Option<ActorParams> {
        self.roster.actor_spec(id.0).map(|spec| ActorParams {
            model: spec.model,
            variant: spec.variant,
            pos: spec.pos,
            heading: spec.heading,
            scope: spec.scope,
            on_ground: spec.on_ground,
        })
    }

    // Applies `change` to the actor after checking what it yields.
    fn edit_actor(&mut self, id: ActorId, change: impl Fn(&mut ActorParams)) -> Result<Vec<Send>, ApiError> {
        let mut params = self.actor(id).ok_or(ApiError::ActorNotFound(id))?;
        change(&mut params);
        self.check_actor(&params)?;
        self.roster
            .edit_actor(id.0, |spec| {
                spec.model = params.model;
                spec.variant = params.variant;
                spec.pos = params.pos;
                spec.heading = params.heading;
            })
            .ok_or(ApiError::ActorNotFound(id))
    }

    pub fn set_actor_position(&mut self, id: ActorId, pos: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        self.edit_actor(id, |actor| actor.pos = pos)
    }

    /// Sets the heading in degrees.
    pub fn set_actor_heading(&mut self, id: ActorId, heading: f32) -> Result<Vec<Send>, ApiError> {
        self.edit_actor(id, |actor| actor.heading = heading)
    }

    /// Sets the skin, as `set_skin` does for a player. The animation plays on.
    pub fn set_actor_model(&mut self, id: ActorId, model: u32, variant: u16) -> Result<Vec<Send>, ApiError> {
        self.edit_actor(id, |actor| {
            actor.model = model;
            actor.variant = variant;
        })
    }

    /// Plays a named animation on the actor, checked the way `apply_animation` checks one for a player. It is stored: a
    /// player the actor is shown to later sees it from where it is by then.
    pub fn apply_actor_animation(
        &mut self,
        id: ActorId,
        lib: &str,
        name: &str,
        params: AnimationParams,
    ) -> Result<Vec<Send>, ApiError> {
        let (lib_field, name_field) = (anim_name_field(lib)?, anim_name_field(name)?);
        self.resource_clip_ok(lib, name)?;
        let (lib, name) = (lib_field, name_field);
        if !params.delta.is_finite() || params.delta <= 0.0 {
            return Err(ApiError::InvalidAnimDelta(params.delta));
        }
        if params.time_ms > MAX_ANIM_TIME_MS {
            return Err(ApiError::InvalidAnimTime(params.time_ms));
        }
        let anim = ActorAnim {
            lib,
            name,
            delta: params.delta,
            flags: anim_flags(params),
            time_ms: params.time_ms,
            started_at: self.roster.now(),
        };
        self.roster
            .set_actor_anim(id.0, Some(anim))
            .ok_or(ApiError::ActorNotFound(id))
    }

    /// Stops the actor's animation, one that ended by itself too, so a viewer that started it late stops it; nothing
    /// changes for an actor that plays none.
    pub fn clear_actor_animations(&mut self, id: ActorId) -> Result<Vec<Send>, ApiError> {
        self.roster.clear_actor_anim(id.0).ok_or(ApiError::ActorNotFound(id))
    }

    /// The animation the actor still plays. The outer `None` is no such actor.
    pub fn actor_animation(&self, id: ActorId) -> Option<Option<ActorAnimation>> {
        self.roster.actor_anim(id.0).map(|anim| {
            anim.map(|a| ActorAnimation {
                lib: a.lib,
                name: a.name,
                params: anim_params(a.delta, a.flags, a.time_ms),
            })
        })
    }

    /// Puts `weapon` in the actor's hands, 0 for none: a melee weapon or a hand gun up to the rifle (`is_actor_weapon`).
    /// It fires nothing.
    pub fn set_actor_weapon(&mut self, id: ActorId, weapon: u8) -> Result<Vec<Send>, ApiError> {
        if weapon != 0 && !is_actor_weapon(weapon) {
            return Err(ApiError::InvalidWeapon(u32::from(weapon)));
        }
        self.roster
            .edit_actor(id.0, |spec| spec.weapon = weapon)
            .ok_or(ApiError::ActorNotFound(id))
    }

    /// The weapon in the actor's hands, 0 for none. None for no such actor.
    pub fn actor_weapon(&self, id: ActorId) -> Option<u8> {
        self.roster.actor_spec(id.0).map(|spec| spec.weapon)
    }

    /// Aims the actor's weapon at `target`, or lowers it with `None`. A player target is followed as it moves; the aim
    /// ends when that player leaves. An actor in a vehicle does not aim until it stands again.
    pub fn set_actor_aim(&mut self, id: ActorId, target: Option<ActorAimTarget>) -> Result<Vec<Send>, ApiError> {
        let aim = match target {
            None => None,
            Some(ActorAimTarget::Point(p)) if pos_in_world(p) => Some(ActorAim::Point(p)),
            Some(ActorAimTarget::Point(_)) => return Err(ApiError::InvalidPosition),
            // The connection's generation: a client never follows a newcomer that took the id over.
            Some(ActorAimTarget::Player(player)) => match self.roster.player_token(player.0) {
                Some(token) => Some(ActorAim::Player { id: player.0, token }),
                None => return Err(ApiError::PlayerNotFound(player)),
            },
        };
        self.roster
            .edit_actor(id.0, |spec| spec.aim = aim)
            .ok_or(ApiError::ActorNotFound(id))
    }

    /// The actor's health, armor and whether it lies dead. None for no such actor.
    pub fn actor_vitals(&self, id: ActorId) -> Option<ActorVitals> {
        self.roster.actor_life(id.0).map(|life| ActorVitals {
            health: life.health,
            armor: life.armor,
            dead: life.dead,
        })
    }

    /// Sets the health of a living actor, finite and within `0..=MAX_VITAL_SET`; 0 kills it, with the last damage of its
    /// life as the killer.
    pub fn set_actor_health(&mut self, id: ActorId, health: f32) -> Result<Vec<Send>, ApiError> {
        self.set_actor_vitals(id, Some(health), None)
    }

    /// Sets the armor of a living actor, finite and within `0..=MAX_VITAL_SET`.
    pub fn set_actor_armor(&mut self, id: ActorId, armor: f32) -> Result<Vec<Send>, ApiError> {
        self.set_actor_vitals(id, None, Some(armor))
    }

    fn set_actor_vitals(
        &mut self,
        id: ActorId,
        health: Option<f32>,
        armor: Option<f32>,
    ) -> Result<Vec<Send>, ApiError> {
        for value in health.into_iter().chain(armor) {
            if !value.is_finite() || !(0.0..=MAX_VITAL_SET).contains(&value) {
                return Err(ApiError::InvalidVital(value));
            }
        }
        match self.roster.set_actor_vitals(id.0, health, armor) {
            None => Err(ApiError::ActorNotFound(id)),
            Some(None) => Err(ApiError::ActorDead(id)),
            Some(Some(sends)) => Ok(sends),
        }
    }

    /// Stands the actor up with full health and no armor, alive where it is, its weapon, aim and animation kept; on a
    /// living actor it only restores those.
    pub fn respawn_actor(&mut self, id: ActorId) -> Result<Vec<Send>, ApiError> {
        self.roster.respawn_actor(id.0).ok_or(ApiError::ActorNotFound(id))
    }

    /// Makes the actor take damage from players' weapons, blows, explosions and fire, or none.
    pub fn set_actor_vulnerable(&mut self, id: ActorId, vulnerable: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_actor_spec(id, |spec| spec.vulnerable = vulnerable)
    }

    /// Makes the actor fire its weapon at its aim target on every client while it stands, aims, lives and holds a hand
    /// gun, or stop.
    pub fn set_actor_firing(&mut self, id: ActorId, firing: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_actor_spec(id, |spec| spec.firing = firing)
    }

    /// Whether the actor takes damage and whether it fires. None for no such actor.
    pub fn actor_combat(&self, id: ActorId) -> Option<(bool, bool)> {
        self.roster.actor_spec(id.0).map(|spec| (spec.vulnerable, spec.firing))
    }

    // Changes the actor under a new revision only when `change` changed it.
    fn edit_actor_spec(&mut self, id: ActorId, change: impl Fn(&mut ActorSpec)) -> Result<Vec<Send>, ApiError> {
        let mut spec = self.roster.actor_spec(id.0).ok_or(ApiError::ActorNotFound(id))?;
        let before = spec;
        change(&mut spec);
        if spec == before {
            return Ok(Vec::new());
        }
        self.roster.edit_actor(id.0, change).ok_or(ApiError::ActorNotFound(id))
    }

    /// What the actor aims at. The outer `None` is no such actor.
    pub fn actor_aim(&self, id: ActorId) -> Option<Option<ActorAimTarget>> {
        self.roster.actor_spec(id.0).map(|spec| {
            spec.aim.map(|aim| match aim {
                ActorAim::Point(p) => ActorAimTarget::Point(p),
                ActorAim::Player { id, .. } => ActorAimTarget::Player(PlayerId(id)),
            })
        })
    }

    /// Sits the actor in `seat` of `vehicle` (0 is the driver), out of a seat it held before. The seat must be one of the
    /// vehicle's own and free; while the actor holds it, no player gets in there. The actor is shown with the vehicle,
    /// keeps its seat through a respawn and stands at its own place again when the vehicle is removed.
    pub fn put_actor_in_vehicle(&mut self, id: ActorId, vehicle: VehicleId, seat: u8) -> Result<Vec<Send>, ApiError> {
        self.seat_actor(id, Some((vehicle, seat)))
    }

    /// Stands the actor at its own place again; nothing changes for an actor in no vehicle.
    pub fn remove_actor_from_vehicle(&mut self, id: ActorId) -> Result<Vec<Send>, ApiError> {
        self.seat_actor(id, None)
    }

    fn seat_actor(&mut self, id: ActorId, seat: Option<(VehicleId, u8)>) -> Result<Vec<Send>, ApiError> {
        self.roster.seat_actor(id.0, seat.map(|(v, s)| (v.0, s))).map_err(|e| {
            let (vehicle, seat) = seat.unwrap_or((VehicleId(0), 0));
            match e {
                ActorSeatError::ActorNotFound => ApiError::ActorNotFound(id),
                ActorSeatError::VehicleNotFound => ApiError::VehicleNotFound(vehicle),
                ActorSeatError::InvalidSeat => ApiError::InvalidVehicleSeat(seat),
                ActorSeatError::SeatTaken => ApiError::VehicleSeatTaken(seat),
            }
        })
    }

    /// The vehicle and seat the actor sits in. The outer `None` is no such actor.
    pub fn actor_vehicle(&self, id: ActorId) -> Option<Option<(VehicleId, u8)>> {
        self.roster
            .actor_spec(id.0)
            .map(|spec| spec.seat.map(|s| (VehicleId(s.vehicle), s.seat)))
    }

    /// Removes the object and what hangs on it, without events.
    pub fn remove_object(&mut self, id: ObjectId) -> Result<Vec<Send>, ApiError> {
        self.roster.remove_object(id.0).ok_or(ApiError::ObjectNotFound(id))
    }

    pub fn object_exists(&self, id: ObjectId) -> bool {
        self.roster.object_exists(id.0)
    }

    pub fn object_model(&self, id: ObjectId) -> Option<u16> {
        self.roster.object_spec(id.0).map(|s| s.model)
    }

    /// Gives the object `model` on every copy, keeping its id, pose, movement, parent, what hangs on it and its scale
    /// (ADR 0105); a broken object comes back whole and its material slots wear the new model's own. Refused for a model
    /// an object cannot have and for one that cannot take the object's scale. True if it changed.
    pub fn set_object_model(&mut self, id: ObjectId, model: u16) -> Result<(bool, Vec<Send>), ApiError> {
        if !self.roster.object_exists(id.0) {
            return Err(ApiError::ObjectNotFound(id));
        }
        if !self.roster.is_resource_model(model) && !is_placeable_model(model) {
            return Err(ApiError::InvalidPrimitive("not an object model"));
        }
        self.roster
            .set_object_model(id.0, model)
            .map_err(|e| Self::object_error(id, e))
    }

    /// Whether other objects hang on the object now; false for an unknown one.
    pub fn object_carries(&self, id: ObjectId) -> bool {
        self.roster.object_carries(id.0)
    }

    /// The current position and rotation: relative to the parent when attached.
    pub fn object_pose(&self, id: ObjectId) -> Option<([f32; 3], [f32; 3])> {
        self.roster.object_pose(id.0)
    }

    pub fn object_moving(&self, id: ObjectId) -> Option<bool> {
        self.roster.object_moving(id.0)
    }

    /// Where the object's movement ends and how fast it goes; Some(None) while it stands, None if it is gone.
    pub fn object_movement(&self, id: ObjectId) -> Option<Option<ObjectMovement>> {
        self.roster.object_movement(id.0)
    }

    /// What the object hangs on; Some(None) for a free object, None if it is gone.
    pub fn object_attachment(&self, id: ObjectId) -> Option<Option<ObjectAttachment>> {
        self.roster.object_spec(id.0).map(|s| {
            s.parent.map(|parent| ObjectAttachment {
                parent: ObjectParentId::of(parent),
                offset: s.pos,
                rotation: s.rot,
            })
        })
    }

    pub fn object_broken(&self, id: ObjectId) -> Option<bool> {
        self.roster.object_broken(id.0)
    }

    /// Breaks the object on every copy, or makes it whole again. Only for a model the game breaks, and never on a bone. A
    /// broken object has no collision: a shot passes through it. True if it changed.
    pub fn set_object_broken(&mut self, id: ObjectId, on: bool) -> Result<(bool, Vec<Send>), ApiError> {
        self.roster
            .set_object_broken(id.0, on)
            .map_err(|e| Self::object_error(id, e))
    }

    fn check_object_scale(model: u16, scale: f32) -> Result<(), ApiError> {
        if !object_scale_ok(scale) {
            return Err(ApiError::InvalidPrimitive(
                "an object's scale must be from MIN_OBJECT_SCALE to MAX_OBJECT_SCALE",
            ));
        }
        if scale != 1.0 && !model_scalable(model) {
            return Err(Self::object_error(ObjectId(0), ObjectEditError::FixedSize));
        }
        if !scale_fits(model, scale) {
            return Err(Self::object_error(ObjectId(0), ObjectEditError::TooLarge));
        }
        Ok(())
    }

    pub fn object_scale(&self, id: ObjectId) -> Option<f32> {
        self.roster.object_scale(id.0)
    }

    /// Whether the object's collision is on, as `set_object_collision` sets it.
    pub fn object_has_collision(&self, id: ObjectId) -> Option<bool> {
        self.roster.object_has_collision(id.0)
    }

    /// Turns the object's collision on or off on every copy. Without it players, vehicles and shots pass through the
    /// object, and the server counts no shot at it. A broken object, an object on a bone and an object of a weapon model
    /// have no collision whatever this says. True if it changed.
    pub fn set_object_collision(&mut self, id: ObjectId, on: bool) -> Result<(bool, Vec<Send>), ApiError> {
        self.roster
            .set_object_collision(id.0, on)
            .map_err(|e| Self::object_error(id, e))
    }

    /// Shows the object at `scale` times its model's size on every copy, its collision and the reach of a shot at it
    /// included; what hangs on it keeps its offsets. Refused out of `MIN_OBJECT_SCALE..=MAX_OBJECT_SCALE`, for a model that
    /// keeps its size, past the collision sphere of the largest model at its own size and past `MAX_OBJECT_SIZES` models at
    /// other sizes in the world. True if it changed.
    pub fn set_object_scale(&mut self, id: ObjectId, scale: f32) -> Result<(bool, Vec<Send>), ApiError> {
        let model = self.roster.object_spec(id.0).ok_or(ApiError::ObjectNotFound(id))?.model;
        Self::check_object_scale(model, scale)?;
        self.roster
            .set_object_scale(id.0, scale)
            .map_err(|e| Self::object_error(id, e))
    }

    /// The look of material slot `slot` of the object: None when it wears its model's. None for no such object.
    pub fn object_material(&self, id: ObjectId, slot: u8) -> Option<Option<MaterialLook>> {
        self.roster.object_material(id.0, slot).map(|m| {
            m.map(|m| MaterialLook {
                color: m.color,
                source: m.source,
            })
        })
    }

    /// Gives material slot `slot` of the object `look` on every copy, or its model's own look with None; a client draws
    /// a slot its model lacks, or a source slot its model lacks, as the model's own. Refused for a slot above
    /// `MAX_OBJECT_MATERIAL_SLOT`, a look with neither a color nor a source, a color above 0xFFFFFF, a source that is not
    /// an object model or names a slot above `MAX_OBJECT_MATERIAL_SLOT`, and past `MAX_MATERIAL_SOURCES` models whose
    /// materials objects wear. True if it changed.
    pub fn set_object_material(
        &mut self,
        id: ObjectId,
        slot: u8,
        look: Option<MaterialLook>,
    ) -> Result<(bool, Vec<Send>), ApiError> {
        let material = look.map(|l| ObjectMaterial {
            slot,
            color: l.color,
            source: l.source,
        });
        if slot > MAX_OBJECT_MATERIAL_SLOT {
            return Err(ApiError::InvalidPrimitive("a material slot must be within 0..15"));
        }
        if let Some(m) = material {
            if m.color.is_none() && m.source.is_none() {
                return Err(ApiError::InvalidPrimitive(
                    "a material look needs a color, a source model or both",
                ));
            }
            if m.color.is_some_and(|c| c > 0xFF_FFFF) {
                return Err(ApiError::InvalidPrimitive("a material color must be 0xRRGGBB"));
            }
            if let Some((model, source_slot)) = m.source {
                if !is_object_model(model) {
                    return Err(ApiError::InvalidPrimitive("a material source must be an object model"));
                }
                if source_slot > MAX_OBJECT_MATERIAL_SLOT {
                    return Err(ApiError::InvalidPrimitive(
                        "a material source slot must be within 0..15",
                    ));
                }
            }
            debug_assert!(m.is_valid(), "checked above");
        }
        self.roster
            .set_object_material(id.0, slot, material)
            .map_err(|e| Self::object_error(id, e))
    }

    fn check_object_place(&self, id: ObjectId, pos: [f32; 3]) -> Result<(), ApiError> {
        let spec = self.roster.object_spec(id.0).ok_or(ApiError::ObjectNotFound(id))?;
        if spec.parent.is_some() {
            if !object_offset_ok(pos) {
                return Err(ApiError::InvalidPrimitive("an object's offset is out of range"));
            }
        } else if !pos_in_world(pos) {
            return Err(ApiError::InvalidPosition);
        }
        Ok(())
    }

    /// Attaches to `parent` where the object stands now, keeping its pose in the world.
    pub fn attach_object_in_place(&mut self, id: ObjectId, parent: ObjectParentId) -> Result<Vec<Send>, ApiError> {
        self.check_object_parent(parent)?;
        self.roster
            .attach_object_in_place(id.0, parent.core())
            .map_err(|e| Self::object_error(id, e))
    }

    /// Sets the position, or the offset when attached; ends a movement without `object_move_end`.
    pub fn set_object_position(&mut self, id: ObjectId, pos: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        self.check_object_place(id, pos)?;
        self.roster
            .set_object_position(id.0, pos)
            .ok_or(ApiError::ObjectNotFound(id))
    }

    /// Sets the rotation in degrees; ends a movement without `object_move_end`.
    pub fn set_object_rotation(&mut self, id: ObjectId, rot: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        if !object_rotation_ok(rot) {
            return Err(ApiError::InvalidPrimitive(
                "an object's rotation must be finite and in range",
            ));
        }
        self.roster
            .set_object_rotation(id.0, rot)
            .ok_or(ApiError::ObjectNotFound(id))
    }

    /// Moves at constant speed to `to` in `duration_ms`; `rot_to` None keeps the rotation. Replaces a running movement.
    /// Refused while attached.
    pub fn move_object(
        &mut self,
        id: ObjectId,
        to: [f32; 3],
        rot_to: Option<[f32; 3]>,
        duration_ms: u32,
    ) -> Result<Vec<Send>, ApiError> {
        if !pos_in_world(to) {
            return Err(ApiError::InvalidPosition);
        }
        if rot_to.is_some_and(|r| !object_rotation_ok(r)) {
            return Err(ApiError::InvalidPrimitive(
                "an object's rotation must be finite and in range",
            ));
        }
        if duration_ms == 0 || duration_ms > MAX_OBJECT_MOVE_MS {
            return Err(ApiError::InvalidPrimitive("an object's movement time is out of range"));
        }
        let spec = self.roster.object_spec(id.0).ok_or(ApiError::ObjectNotFound(id))?;
        if spec.parent.is_some() {
            return Err(ApiError::ObjectAttached(id));
        }
        let (from, _) = self.roster.object_pose(id.0).ok_or(ApiError::ObjectNotFound(id))?;
        let distance = (0..3).map(|i| (to[i] - from[i]).powi(2)).sum::<f32>().sqrt();
        if distance / (duration_ms as f32 / 1000.0) > MAX_OBJECT_SPEED {
            return Err(ApiError::InvalidPrimitive("an object's movement is too fast"));
        }
        self.roster
            .move_object(id.0, to, rot_to, Duration::from_millis(u64::from(duration_ms)))
            .map_err(|e| Self::object_error(id, e))
    }

    /// Stops where it is now, without `object_move_end`. True if it was moving.
    pub fn stop_object(&mut self, id: ObjectId) -> Result<(bool, Vec<Send>), ApiError> {
        self.roster.stop_object(id.0).ok_or(ApiError::ObjectNotFound(id))
    }

    /// Attaches to a player's root or body bone, a vehicle or an object, with an offset and a rotation relative to it.
    /// Death, respawn and a skin change keep it; the parent's removal takes the object along. An object on a bone carries
    /// no objects.
    pub fn attach_object(
        &mut self,
        id: ObjectId,
        parent: ObjectParentId,
        offset: [f32; 3],
        rot: [f32; 3],
    ) -> Result<Vec<Send>, ApiError> {
        if !object_offset_ok(offset) {
            return Err(ApiError::InvalidPrimitive("an object's offset is out of range"));
        }
        if !object_rotation_ok(rot) {
            return Err(ApiError::InvalidPrimitive(
                "an object's rotation must be finite and in range",
            ));
        }
        self.check_object_parent(parent)?;
        self.roster
            .attach_object(id.0, parent.core(), offset, rot)
            .map_err(|e| Self::object_error(id, e))
    }

    /// Lets go where the object is now, in the scope of its parent. True if it was attached.
    pub fn detach_object(&mut self, id: ObjectId) -> Result<(bool, Vec<Send>), ApiError> {
        self.roster.detach_object(id.0).ok_or(ApiError::ObjectNotFound(id))
    }

    /// Opens or shuts the door of native garage `garage` for every client (all shut by default). Server-wide like
    /// `set_vehicle_jacking`; only the door moves, the garage itself (respray, bombs, tuning, storage) stays off. The door
    /// of an open mod shop or Pay'n'Spray is the shop's.
    pub fn set_garage_open(&mut self, garage: u32, open: bool) -> Result<Vec<Send>, ApiError> {
        if garage >= GARAGE_COUNT {
            return Err(ApiError::InvalidGarage(garage));
        }
        Ok(self.roster.set_garage_open(garage, open).into_iter().collect())
    }

    /// Whether the door of native garage `garage` is open, None for an id out of range.
    pub fn garage_open(&self, garage: u32) -> Option<bool> {
        (garage < GARAGE_COUNT).then(|| self.roster.garage_doors() & (1 << garage) != 0)
    }

    /// Every client draws the objects of `model`, and the game's buildings of that number, up to `meters` from the
    /// camera (ADR 0085), in the name of the running resource `holder`. `model` is an object model of the game or of a
    /// running resource. Fails when another resource holds the model's distance; ends with `holder`'s stop
    /// (`reset_model_draw_distances_of`) and, for a resource model, with its resource.
    pub fn set_model_draw_distance(&mut self, model: u32, meters: f32, holder: &str) -> Result<Vec<Send>, ApiError> {
        let number = self.draw_distance_model(model)?;
        if !model_draw_distance_ok(meters) {
            return Err(ApiError::InvalidDrawDistance(meters));
        }
        match self.roster.model_draw_distance(number) {
            Some(d) if d.holder != holder => return Err(ApiError::DrawDistanceHeld(number)),
            None if self.roster.model_draw_distance_count() >= MAX_MODEL_DRAW_DISTANCES => {
                return Err(ApiError::TooManyDrawDistances);
            }
            _ => {}
        }
        let distance = ModelDrawDistance {
            holder: holder.to_string(),
            meters,
        };
        Ok(self.roster.set_model_draw_distance(number, distance))
    }

    /// `model` draws as far as the game's own value says again, if `holder` set its distance; nothing to do when no
    /// resource did. Fails when another resource holds it.
    pub fn reset_model_draw_distance(&mut self, model: u32, holder: &str) -> Result<Vec<Send>, ApiError> {
        let Ok(number) = u16::try_from(model) else {
            return Ok(Vec::new());
        };
        match self.roster.model_draw_distance(number) {
            None => Ok(Vec::new()),
            Some(d) if d.holder != holder => Err(ApiError::DrawDistanceHeld(number)),
            Some(_) => Ok(self.roster.reset_model_draw_distances(&[number])),
        }
    }

    /// The draw distance of `model` in meters and the resource that set it; None while it draws as far as the game's
    /// own value says.
    pub fn model_draw_distance(&self, model: u32) -> Option<(f32, String)> {
        let d = self.roster.model_draw_distance(u16::try_from(model).ok()?)?;
        Some((d.meters, d.holder.clone()))
    }

    /// Every model whose distance `holder` set draws as far as the game's own value says again: `holder` stopped.
    pub fn reset_model_draw_distances_of(&mut self, holder: &str) -> Vec<Send> {
        let models = self.roster.model_draw_distances_of(holder);
        self.roster.reset_model_draw_distances(&models)
    }

    /// Every client draws the objects of `model` from hour `on` up to hour `off` (ADR 0104), in the name of `owner`, in
    /// place of the hours `owner` set before; the latest hours set for a model apply. `model` is a timed object model of
    /// the game or a running resource's object model with hours. The game's map buildings of the number do not follow
    /// them. At most `MAX_MODEL_HOURS` values exist; they end with `owner`'s stop (`reset_model_hours_of`) and, for a
    /// resource model, with its resource.
    pub fn set_model_hours(&mut self, model: u32, on: u32, off: u32, owner: HoursOwner) -> Result<Vec<Send>, ApiError> {
        let number = self.hours_model(model)?;
        let hours = u8::try_from(on)
            .ok()
            .zip(u8::try_from(off).ok())
            .filter(|&(on, off)| model_hours_ok(on, off))
            .ok_or(ApiError::InvalidModelHours(on, off))?;
        self.roster
            .set_model_hours(number, owner.0, hours)
            .map_err(|TooManyModelHours| ApiError::TooManyModelHours)
    }

    /// Takes away the hours `owner` set for `model`, if any: the hours set before apply again, or the model's own.
    pub fn reset_model_hours(&mut self, model: u32, owner: HoursOwner) -> Result<Vec<Send>, ApiError> {
        let number = self.hours_model(model)?;
        Ok(self.roster.reset_model_hours(number, owner.0))
    }

    /// The hours `model` is drawn between, set by a resource; None while it keeps its own.
    pub fn model_hours(&self, model: u32) -> Option<(u8, u8)> {
        self.roster.model_hours(u16::try_from(model).ok()?)
    }

    /// Takes away every value of model hours `owner` set: `owner` stopped.
    pub fn reset_model_hours_of(&mut self, owner: HoursOwner) -> Vec<Send> {
        self.roster.reset_model_hours_of(owner.0)
    }

    /// Gives game object model `model` the physical properties `physics` in the name of `owner` (ADR 0109), in place of
    /// the ones `owner` set before; the latest set applies, for every player, to the objects of the game's map, which
    /// each client moves. The model is one the game has physical properties for. At most `MAX_MODEL_PHYSICS` values
    /// exist; they end with `owner`'s stop (`reset_model_physics_of`).
    pub fn set_model_physics(
        &mut self,
        model: u32,
        physics: ModelPhysics,
        owner: PhysicsOwner,
    ) -> Result<Vec<Send>, ApiError> {
        let number = physics_model(model)?;
        if let Some((name, value)) = physics.out_of_range() {
            return Err(ApiError::InvalidModelPhysics(name, value));
        }
        if physics.fixed_with_mass() {
            return Err(ApiError::FixedModelMass);
        }
        self.roster
            .set_model_physics(number, owner.0, physics)
            .map_err(|TooManyModelPhysics| ApiError::TooManyModelPhysics)
    }

    /// Takes away the physical properties `owner` set for `model`, if any: the ones set before apply again, or the
    /// game's.
    pub fn reset_model_physics(&mut self, model: u32, owner: PhysicsOwner) -> Result<Vec<Send>, ApiError> {
        let number = physics_model(model)?;
        Ok(self.roster.reset_model_physics(number, owner.0))
    }

    /// The physical properties `model` has, set by a resource; None while it keeps the game's.
    pub fn model_physics(&self, model: u32) -> Option<ModelPhysics> {
        self.roster.model_physics(u16::try_from(model).ok()?)
    }

    /// Takes away every physical property `owner` set: `owner` stopped.
    pub fn reset_model_physics_of(&mut self, owner: PhysicsOwner) -> Vec<Send> {
        self.roster.reset_model_physics_of(owner.0)
    }

    /// Gives game surface `surface` the properties `properties` in the name of `owner` (ADR 0110), in place of the ones
    /// `owner` set before; the latest set applies, for every player, to every collision of the surface. At most
    /// `MAX_SURFACE_PROPERTIES` values exist; they end with `owner`'s stop (`reset_surface_properties_of`).
    pub fn set_surface(
        &mut self,
        surface: u32,
        properties: SurfaceProperties,
        owner: SurfaceOwner,
    ) -> Result<Vec<Send>, ApiError> {
        let number = surface_number(surface)?;
        if !properties.in_range() {
            return Err(ApiError::InvalidSurfaceProperties);
        }
        self.roster
            .set_surface_properties(number, owner.0, properties)
            .map_err(|TooManySurfaceProperties| ApiError::TooManySurfaceProperties)
    }

    /// Takes away the properties `owner` set for `surface`, if any: the ones set before apply again, or the game's.
    pub fn reset_surface(&mut self, surface: u32, owner: SurfaceOwner) -> Result<Vec<Send>, ApiError> {
        let number = surface_number(surface)?;
        Ok(self.roster.reset_surface_properties(number, owner.0))
    }

    /// The properties `surface` has, set by a resource; None while it keeps the game's.
    pub fn surface_properties(&self, surface: u32) -> Option<SurfaceProperties> {
        self.roster.surface_properties(u8::try_from(surface).ok()?)
    }

    /// Takes away every surface property `owner` set: `owner` stopped.
    pub fn reset_surface_properties_of(&mut self, owner: SurfaceOwner) -> Vec<Send> {
        self.roster.reset_surface_properties_of(owner.0)
    }

    /// Shows player `id` the replacement of game model `model`, or hides it from them (ADR 0081). The choice
    /// lasts until the player leaves or the replacing resource stops.
    pub fn show_replacement(&mut self, id: PlayerId, model: u32, shown: bool) -> Result<Vec<Send>, ApiError> {
        let key = replacement_key(model)?;
        self.show_look(id, key, shown)
            .map_err(|e| e.unwrap_or(ApiError::NotReplaced(model)))
    }

    /// Whether player `id` sees the replacement of game model `model`.
    pub fn replacement_shown(&self, id: PlayerId, model: u32) -> Result<bool, ApiError> {
        let key = replacement_key(model)?;
        self.look_shown(id, &key)
            .map_err(|e| e.unwrap_or(ApiError::NotReplaced(model)))
    }

    /// Shows player `id` the texture `texture` a running resource gives game model `model` (ADR 0082), or every model of
    /// the game with None (ADR 0107), or hides it from them (ADR 0081). The choice lasts until the player leaves or the
    /// retexturing resource stops.
    pub fn show_retexture(
        &mut self,
        id: PlayerId,
        model: Option<u32>,
        texture: &str,
        shown: bool,
    ) -> Result<Vec<Send>, ApiError> {
        let key = retexture_key(model, texture)?;
        self.show_look(id, key, shown)
            .map_err(|e| e.unwrap_or(ApiError::NotRetextured(model)))
    }

    /// Whether player `id` sees the texture `texture` a running resource gives game model `model`, or every model of the
    /// game with None.
    pub fn retexture_shown(&self, id: PlayerId, model: Option<u32>, texture: &str) -> Result<bool, ApiError> {
        let key = retexture_key(model, texture)?;
        self.look_shown(id, &key)
            .map_err(|e| e.unwrap_or(ApiError::NotRetextured(model)))
    }

    // Err(None) when no running resource declares `key`.
    fn show_look(&mut self, id: PlayerId, key: LookKey, shown: bool) -> Result<Vec<Send>, Option<ApiError>> {
        match self.roster.show_look(id.0, key, shown) {
            None => Err(Some(ApiError::PlayerNotFound(id))),
            Some(false) => Err(None),
            Some(true) => Ok(self.roster.reconcile_streaming()),
        }
    }

    // Err(None) when no running resource declares `key`.
    fn look_shown(&self, id: PlayerId, key: &LookKey) -> Result<bool, Option<ApiError>> {
        if self.player(id).is_none() {
            return Err(Some(ApiError::PlayerNotFound(id)));
        }
        self.roster.look_shown(id.0, key).ok_or(None)
    }

    // A timed game object model or a running resource's object model with hours.
    fn hours_model(&self, model: u32) -> Result<u16, ApiError> {
        u16::try_from(model)
            .ok()
            .filter(|&m| is_time_model(m) || self.roster.is_timed_resource_model(m))
            .ok_or(ApiError::NoModelHours(model))
    }

    // A game object model (`create_object` takes it, a weapon's excepted) or a running resource's object model.
    fn draw_distance_model(&self, model: u32) -> Result<u16, ApiError> {
        u16::try_from(model)
            .ok()
            .filter(|&m| is_object_model(m) || self.roster.is_resource_model(m))
            .ok_or(ApiError::NoDrawDistanceModel(model))
    }
}

// A game object model with physical properties: a resource model's objects are always the server's, which never move.
fn physics_model(model: u32) -> Result<u16, ApiError> {
    u16::try_from(model)
        .ok()
        .filter(|&m| is_physical_model(m))
        .ok_or(ApiError::NoModelPhysics(model))
}

fn surface_number(surface: u32) -> Result<u8, ApiError> {
    u8::try_from(surface)
        .ok()
        .filter(|&s| crate::surfaces::surface_ok(s))
        .ok_or(ApiError::NoSurface(surface))
}

// A number past the game's models is no model any resource replaces.
fn replacement_key(model: u32) -> Result<LookKey, ApiError> {
    u16::try_from(model)
        .map(LookKey::Replacement)
        .map_err(|_| ApiError::NotReplaced(model))
}

// Model 0 stands for every model of the game, which a script names with None.
fn retexture_key(model: Option<u32>, texture: &str) -> Result<LookKey, ApiError> {
    match model {
        None => Ok(LookKey::Texture(0, texture.to_string())),
        Some(number) => u16::try_from(number)
            .ok()
            .filter(|&m| m != 0)
            .map(|m| LookKey::Texture(m, texture.to_string()))
            .ok_or(ApiError::NotRetextured(model)),
    }
}
