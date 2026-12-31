//! Server-domain facade (ADR 0009): the typed, id-based surface the operator console and Lua bind to. A thin view
//! over the `Roster`; `Session` stays the separate wire plane, and nothing here touches sockets or encodes packets (methods
//! return `Send`s).
//!
//! Flat API addressing players/pickups/vehicles by typed id handles, not borrowed objects: it binds trivially to Lua and
//! avoids borrow friction on list/batch operations. The facade maps roster summaries/errors to `PlayerView`/`ApiError`.
//!
//! `ServerApi` is one type; each submodule adds the `impl ServerApi` block of one section of the Lua SDK reference
//! (`resources/.types/dlmp.lua`) together with its parameter and view types. Every public type is re-exported here, so
//! callers use `sdk::Name` and never a submodule path.

use std::time::Instant;

use crate::bans::BanList;
use crate::clock::ClockPolicy;
use crate::roster::{ReliableSendError, Roster};
use crate::send::Send;
use crate::spawn::SpawnPolicy;

mod animations;
mod audit;
mod body;
mod camera;
mod clothing;
mod dialogs;
mod editing;
mod effects;
mod elements;
mod entity_textures;
mod entrances;
mod error;
mod hud;
mod input;
mod lookup;
mod places;
mod players;
mod requests;
mod roles;
mod server;
mod shops;
mod sounds;
mod surface_effects;
#[cfg(test)]
mod test_reads;
#[cfg(test)]
mod tests;
mod vehicles;
mod voice;
mod weapons;
mod world;
mod world_weapons;

pub use body::{
    AnimationParams, GhostMode, MAX_ANIM_TIME_MS, PlayerAnimation, PlayerStat, SpecialAction, WorldBounds,
    default_walking_style_for_skin,
};
pub use camera::{CameraView, MAX_CAMERA_TRANSITION_MS, MIN_CAMERA_LOOK_DISTANCE};
pub use dialogs::{
    DialogParams, FormField, FormFieldKind, FormParams, MAX_MENU_DEPTH, MAX_MENU_TREE_ITEMS, MenuItem, MenuParams,
    OfferParams, TableCell, TableColumn, TableParams,
};
pub use dlmp_voice::wire::ChannelSound;
pub use editing::{EditParams, LoadedMap};
pub use effects::EffectParams;
pub use elements::{
    BLIP_DRAW_DISTANCES, BlipParams, BuildingRemovalParams, CheckpointParams, DEFAULT_GANG_ZONE_ALPHA,
    DEFAULT_LABEL_DRAW_DISTANCE, GangZoneParams, GangZoneView, LabelParams, MarkerParams, SeaLevelParams,
    TrafficLightsSetting, WorldCeilingsParams, WorldGameSpeedParams, WorldGravityParams, WorldMarkerParams,
    WorldPropertiesParams,
};
pub use entrances::{EntranceLanding, EntranceView};
pub use error::ApiError;
pub use hud::{
    AnnouncementParams, GaugeParams, NotificationParams, ProgressParams, SpeedometerParams, StatusLineParams,
};
pub use lookup::{FindError, FindTarget};
pub use places::{NearScope, WorldEntity};
pub use players::{ChatRecipients, FindPlayerError, PLAYER_KEY_NAMES, PlayerCarrier, PlayerView, TeamView};
pub(crate) use players::{is_ped_base, is_retexturable_skin};
pub use roles::{Issuer, RoleChange, RoleTarget};
pub use server::{PendingPlayerView, RedirectParams};
pub use shops::MAX_PRICE_FACTOR;
pub use sounds::{SoundParams, StreamSource};
pub use surface_effects::EffectPatch;
pub(crate) use vehicles::check_respawn_delay;
pub use vehicles::{
    HandlingKind, HandlingOwner, HandlingProfile, MAX_VEHICLE_MODEL, MAX_VEHICLE_RESPAWN_DELAY,
    MAX_VEHICLE_TURN_VELOCITY, MAX_VEHICLE_VELOCITY, MIN_VEHICLE_MODEL, TRAIN_MAX_SPEED_KMH, TrainView,
    VEHICLE_DRIVE_TYPES, VehicleDamage, VehicleModelInfo, VehicleView, WheelsOnGround, find_game_vehicle_model,
    game_vehicle_model_info, vehicle_compatible_components, vehicle_component_slot, vehicle_handling_kind,
    vehicle_handling_properties, vehicle_handling_property, vehicle_paintjobs,
};
pub use voice::VoiceChannelView;
pub use weapons::{
    DEFAULT_EXTINGUISH_RADIUS, DEFAULT_FIRE_SIZE, EffectScope, MAX_PROJECTILE_START_SPEED, ProjectileSpec, WeaponInfo,
    default_projectile_speed, find_weapon, weapon_info, weapon_property_index, weapon_property_names,
};
pub use world::{
    ActorAimTarget, ActorAnimation, ActorParams, ActorVitals, DEFAULT_OBJECT_STREAM_DISTANCE, HoursOwner,
    MAX_OBJECT_STREAM_DISTANCE, MaterialLook, ObjectAttachment, ObjectParams, ObjectParentId, PICKUP_SCALES,
    PhysicsOwner, SurfaceOwner,
};
pub use world_weapons::{
    MAX_SHOWN_WORLD_WEAPONS, MAX_WORLD_WEAPONS, WORLD_WEAPON_STREAM_DISTANCE, WorldWeaponAimTarget, WorldWeaponParams,
    WorldWeaponView, default_world_weapon_interval,
};

// Types of the facade's surface defined by the modules that own the state, so `roster` and `event` never import
// `sdk`. `Grant` is internal (ADR 0019) and deliberately not re-exported: callers use the named verbs, and a
// pickup carries no effect.
pub use crate::actors::{ACTOR_STREAM_DISTANCE, MAX_ACTORS, MAX_SHOWN_ACTORS};
pub use crate::anticheat::SuspicionClass;
pub use crate::client_files::{ClientFile, ClientResource};
pub use crate::colshapes::{ColshapeForm, MAX_POLYGON_POINTS};
pub use crate::dialogs::{FormAnswer, FormValue, OfferAnswer};
pub use crate::effects::{
    EFFECT_STREAM_DISTANCE, EffectKind, EffectLimit, EffectOwner, MAX_EFFECTS, MAX_EFFECTS_PER_ENTITY,
    MAX_EFFECTS_PER_OWNER, MAX_SHOWN_EFFECTS,
};
pub use crate::event::{
    AuditEntry, AuditIssuer, AuditRole, AuditTarget, AuthIdentityEvent, AuthRequestEvent, CheckpointEvent,
    ColshapeEntity, ColshapeEvent, DialogResponse, DisconnectReason, EditEntity, EditEvent, EditEventKind, EntranceUse,
    GameEvent, MenuEvent, MenuEventKind, ModShopLeave, OfferEvent, PendingAuthEvent, PendingDisconnect, PendingEnd,
    PickupInteracted, PlayerActionInput, PlayerChat, PlayerCommand, PlayerDamage, PlayerDeath, PlayerInteriorChange,
    PlayerKeyChange, PlayerPause, PlayerProjectileCreate, PlayerRemoteExit, PlayerRoleChange, PlayerStateChange,
    PlayerStreamChange, PlayerSuspicion, PlayerVehicleChange, PlayerVoice, PlayerWaypoint, PlayerWeaponFire,
    PlayerWeaponReload, PlayerWeaponSwitch, RedirectEvent, RemoteEnterRequest, RemoteExitReason, RoleChangeReason,
    SatchelDetonateRequest, ServerEvent, ShopAct, ShopRequest, ShotTarget, SpectateLoss, SpectateTarget,
    StealthKillRequest, StudioAction, StudioEvent, StudioValueArg, TrailerHitchRequest, TrailerUnhitch,
    VehicleControlRequest, VehicleDamageChange, VehicleDeath, VehicleDeathCause, VehicleEnterRequest,
    VehicleJackRequest, VehicleSyncerChange, ViewActionEvent, ViewClosed, ViewReady, VoiceChannelChange,
    WinchLiftRequest, WinchRelease, WorldMarkerEvent,
};
pub use crate::hud::{HudOwner, HudTarget};
pub use crate::ids::{
    ActorId, BlipId, BuildingRemovalId, CheckpointId, ColshapeId, DialogId, EffectId, GangZoneId, LabelId, MarkerId,
    MenuId, ObjectId, OfferId, PickupId, PlayerId, RedirectId, SeaLevelId, SoundId, TeamId, TrafficLightsId, VehicleId,
    ViewId, VoiceChannelId, WorldCeilingsId, WorldGameSpeedId, WorldGravityId, WorldMarkerId, WorldPropertiesId,
    WorldWeaponId,
};
pub use crate::input_actions::PlatformAction;
pub use crate::objects::{ObjectMovement, PedBone};
pub use crate::pickups::{PickupBehavior, PickupSpec};
pub use crate::players::{PlayerLifeState, PlayerListScope};
pub use crate::protocol::MAX_CAMERA_COORD;
pub use crate::protocol::{MODEL_PHYSICS_PROPERTIES, ModelPhysics, SurfaceProperties};
pub use crate::protocol::{PedestrianLight, TrafficLight};
pub use crate::roster::screens::ScreenCamera;
pub use crate::shops::ShopPlace;
pub use crate::sounds::{MAX_SHOWN_SOUNDS, MAX_SOUNDS, MAX_SOUNDS_PER_ENTITY, SoundEntity, SoundLimit, SoundPlace};
pub use crate::spawn::SpawnPoint;
pub use crate::traffic_lights::TrafficLightsView;
pub use crate::vehicle_models::VehicleKind;
pub use crate::vehicles::{
    NitroMode, PlayerVehicleParams, VehicleDoor, VehicleParam, VehicleSpec, VehicleVariant, Winch,
};
pub use crate::views::{
    HudLayer, ViewAction, ViewCloseReason, ViewField, ViewFieldKind, ViewInput, ViewPage, ViewParams, ViewValue,
};
pub use crate::weapons::WEAPON_SLOT_COUNT;
pub use crate::weapons::WeaponSlot;
pub use crate::web_auth::Provider;
pub use crate::world_elements::Attach;
pub use crate::world_scope::WorldScope;

/// The facade: borrows the `Roster` per action batch (`Session::api`), owns no sockets. What it raises (a `kick`'s
/// `PlayerDisconnected`) goes into the event stream the `Roster` holds (ADR 0048).
pub struct ServerApi<'a> {
    roster: &'a mut Roster,
    spawn: &'a mut SpawnPolicy,
    clock: &'a mut ClockPolicy,
    bans: &'a mut BanList,
    roles: &'a mut crate::roles::RoleBook,
    control: &'a mut crate::control::Channel,
    voice: &'a mut crate::voice::Voice,
}

impl<'a> ServerApi<'a> {
    /// Starts deferring the streaming passes of the changes made through this facade (`Roster::begin_stream_batch`).
    pub(crate) fn begin_stream_batch(&mut self) {
        self.roster.begin_stream_batch();
    }

    /// Ends the deferral: the one streaming pass the changes since `begin_stream_batch` want.
    pub(crate) fn end_stream_batch(&mut self) -> Vec<Send> {
        self.roster.end_stream_batch()
    }

    /// Runs the deferred streaming pass now; its sends wait for `take_flushed_streams`.
    pub(crate) fn flush_stream_batch(&mut self) {
        self.roster.flush_stream_batch();
    }

    /// The sends of the streaming passes a check ran early; they go before the sends of the change that ran them.
    pub(crate) fn take_flushed_streams(&mut self) -> Vec<Send> {
        self.roster.take_flushed_streams()
    }

    /// The time of the current server step (ADR 0046).
    pub(crate) fn now(&self) -> Instant {
        self.roster.now()
    }

    /// The time of the current server step in whole milliseconds since the server started (ADR 0046).
    pub(crate) fn uptime_ms(&self) -> u64 {
        self.roster.uptime_ms()
    }

    /// The calendar of the current server step in unix seconds (ADR 0046).
    pub(crate) fn unix_now(&self) -> u64 {
        self.roster.unix_now()
    }

    pub(crate) fn new(
        roster: &'a mut Roster,
        spawn: &'a mut SpawnPolicy,
        clock: &'a mut ClockPolicy,
        bans: &'a mut BanList,
        roles: &'a mut crate::roles::RoleBook,
        control: &'a mut crate::control::Channel,
        voice: &'a mut crate::voice::Voice,
    ) -> Self {
        Self {
            roster,
            spawn,
            clock,
            bans,
            roles,
            control,
            voice,
        }
    }

    // A store-after-enqueue send that may have nothing to send.
    fn store_send(
        &mut self,
        id: PlayerId,
        send: impl FnOnce(&mut Roster) -> Result<Option<Send>, ReliableSendError>,
    ) -> Result<Vec<Send>, ApiError> {
        send(self.roster)
            .map(|out| out.into_iter().collect())
            .map_err(ApiError::reliable(id))
    }

    fn attach_exists(&self, attach: Attach) -> Result<(), ApiError> {
        match attach {
            Attach::None => Ok(()),
            Attach::Player(id) => self.viewer_exists(Some(PlayerId(id))),
            Attach::Vehicle(id) => match self.roster.vehicle(id) {
                Some(_) => Ok(()),
                None => Err(ApiError::VehicleNotFound(VehicleId(id))),
            },
        }
    }

    fn viewer_exists(&self, viewer: Option<PlayerId>) -> Result<(), ApiError> {
        match viewer {
            Some(id) if !self.roster.player_exists(id.0) => Err(ApiError::PlayerNotFound(id)),
            _ => Ok(()),
        }
    }
}

/// `text` in a fixed zero-padded field that keeps its terminating NUL; None if it does not fit or has a NUL itself.
fn text_field<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() >= N || text.contains('\0') {
        return None;
    }
    let mut field = [0u8; N];
    field[..text.len()].copy_from_slice(text.as_bytes());
    Some(field)
}

/// The text of a field `text_field` filled.
fn field_text(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}
