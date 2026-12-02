//! The world: per-player time and weather, garages, pickups, objects and actors.

use std::time::Duration;

use crate::actors::{ActorAim, ActorAnim, ActorSeatError, ActorSpec};
use crate::ids::{ActorId, ObjectId, PickupId, PlayerId, VehicleId};
use crate::object_models::{is_object_model, is_pickup_model, is_placeable_model, model_scalable, scale_fits};
use crate::objects::{ObjectEditError, ObjectParent, ObjectSpec, PedBone};
use crate::pickups::PickupSpec;
use crate::protocol::{
    ANIM_NAME_LEN, GARAGE_COUNT, MAX_AREA, MAX_OBJECT_MATERIAL_SLOT, MAX_OBJECT_MOVE_MS, MAX_TIME_HOURS,
    MAX_TIME_MINUTES, MAX_WEATHER, ObjectMaterial, actor_heading_ok, is_actor_weapon, object_offset_ok,
    object_rotation_ok, object_scale_ok,
};
use crate::protocol::{pickup_pos_in_world, pos_in_world};
use crate::send::Send;
use crate::world_scope::WorldScope;

use super::ServerApi;
use super::body::{AnimationParams, MAX_ANIM_TIME_MS, anim_flags, anim_name_field, anim_params};
use super::error::ApiError;
use super::players::is_allowed_skin;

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
}

/// An object to create. `pos` is the offset and `rot` relative when `parent` is set; `viewer` shows it to that player
/// alone; `stream_distance` is how far from a player's view it is shown, up to `MAX_OBJECT_STREAM_DISTANCE`; `scale` is
/// times the model's size, as `set_object_scale` takes it.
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
    /// Freezes one player's clock at HH:MM (validated). No value is stored. Holds only while the global clock is frozen: a
    /// running global clock reasserts itself at the next resync, by design.
    pub fn set_time(&mut self, id: PlayerId, hours: u8, minutes: u8) -> Result<Send, ApiError> {
        if hours > MAX_TIME_HOURS || minutes > MAX_TIME_MINUTES {
            return Err(ApiError::InvalidTime(hours, minutes));
        }
        self.roster
            .set_time(id.0, hours, minutes)
            .map_err(ApiError::reliable(id))
    }

    /// Per-player weather, validated 0..=MAX_WEATHER (an out-of-range id would read out of bounds on the client).
    pub fn set_weather(&mut self, id: PlayerId, weather: u8) -> Result<Send, ApiError> {
        if weather > MAX_WEATHER {
            return Err(ApiError::InvalidWeather(weather));
        }
        self.roster.set_weather(id.0, weather).map_err(ApiError::reliable(id))
    }

    /// Creates a pickup: existence, visual and touch policy only; the effect is the gamemode's (ADR 0019). Refused for a
    /// model no pickup shows, a position off the pickups' world or a scale out of `PICKUP_SCALES`. Returns the id and
    /// stream sends.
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
            ObjectEditError::Unbreakable => ApiError::InvalidPrimitive("the game never breaks this object's model"),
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

    fn check_actor(params: &ActorParams) -> Result<(), ApiError> {
        if !is_allowed_skin(params.model) {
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
        Self::check_actor(&params)?;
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
        Self::check_actor(&params)?;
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
        let lib = anim_name_field(lib)?;
        let name = anim_name_field(name)?;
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
    /// `set_vehicle_jacking`; only the door moves, the garage itself (respray, bombs, tuning, storage) stays off.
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
}
