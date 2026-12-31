//! Roster: the connected clients and the world state the server owns for them.
//!
//! `Roster` owns id allocation, token issuance and cross-player / lifecycle operations. A client is its transport
//! `Connection` and its `PlayerState` (`clients`, `player_state`). The decision layer (`session`) routes packets through
//! the roster, which returns the `Send`s its changes produce; `session` never mutates these fields directly. The other
//! domains of the roster live in the submodules below.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque, hash_map};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tracing::warn;

use crate::actors::{ActorAnim, ActorLife, ActorSeat, ActorSeatError, ActorSpec, Actors, HeldActor, VehiclePlaces};
use crate::anticheat::{
    HitLedger, MoveCheck, MoveLimits, PathSpeed, Pose, PoseHistory, PositionHistory, SUSPICION_INTERVAL,
    SuspicionClass, Unfelt, dist2_segments,
};
use crate::client_files::ClientResource;
use crate::clock::ClockPolicy;
use crate::colshapes::{Collider, ColshapeForm, ColshapePass, Colshapes};
use crate::damage_proof::{DamageClass, DamageProof, VehicleProofRemovals};
use crate::dialogs::{
    DialogResponseError, FormAnswer, FormContent, FormRule, MenuInputError, MenuLevel, MenuOutcome, OfferAnswer,
    OfferResponseError, OfferShowError, OpenDialog, OpenMenu, OpenOffer, ShownTable, TableContent, parse_form_values,
    table_row_chunks,
};
use crate::effects::{EffectLimit, EffectOwner, EffectSpec, Effects};
use crate::event::{
    ActorDeath, CheckpointEvent, ColshapeEntity, ColshapeEvent, DisconnectReason, OfferEvent, PlayerActionInput,
    PlayerDeath, PlayerStreamChange, PlayerSuspicion, PlayerWaypoint, ServerEvent, SpectateLoss, SpectateTarget,
    VehicleSyncerChange, WorldMarkerEvent,
};
use crate::event::{EventStream, GameEvent};
use crate::game_clock::{GameClock, GameSpeed, Moment};
#[cfg(not(test))]
use crate::handshake::random_nonzero;
use crate::hud::{HudOwner, HudPacket, HudState, HudTarget};
use crate::id_hash::{IdMap, IdSet};
use crate::ids::{
    ActorId, CheckpointId, ColshapeId, ObjectId, OfferId, PlayerId, VehicleId, WorldMarkerId, WorldWeaponId,
};
use crate::input_actions::DEFAULT_PLATFORM_KEYS;
use crate::objects::{LANDING_OBJECTS_REQUIRED, ObjectMovement, ObjectPass, ParentPlace, ShotMark, ShownObject};
use crate::objects::{
    ObjectEditError, ObjectParent, ObjectParents, ObjectSpec, ObjectViewer, Objects, rotate, unit_or_none,
};
use crate::perf::{Census, LaneStats};
use crate::pickups::{PickupBehavior, PickupSpec};
use crate::player_set::PlayerSet;
use crate::players::{PlayerLifeState, PlayerListScope};
use crate::protocol::{
    ACTION_DESCRIPTION_LEN, ACTION_NAME_LEN, AMMO_CLIP_UNSET, ANIM_FLAG_DONT_INTERRUPT, ANIM_FLAG_FREEZE,
    ANIM_NAME_LEN, CAMERA_FIXED, CAMERA_FREE, CAMERA_OWN, CAMERA_SPECTATE, CAMERA_SPECTATE_VEHICLE,
    CHAT_BUBBLE_TEXT_LEN, CHAT_LEN, CHAT_SEGMENTS, ChatSegment, DEFAULT_DEATH_POSE, DEFAULT_FIGHTING_STYLE,
    DIALOG_BODY_LEN, DIALOG_BUTTON_LEN, DIALOG_FORM, DIALOG_TABLE, DIALOG_TITLE_LEN, DRIVEBY_ON_FOOT,
    DRIVEBY_WEAPON_COUNT, FRAME_KEYS, Frame, GAME_SPEED, GARAGE_COUNT, GHOST_EVERYONE, GHOST_NONE, HANDLING_PROPERTIES,
    HANDLING_SUSPENSION_LOWER, HANDLING_SUSPENSION_UPPER, JET_ANGLE_MAX, JET_STRAFE_MAX, KEEPALIVE_NO_RTT, KEY_AIM,
    KEY_FIRE, MAX_MONEY, MAX_PARACHUTE_STAGE, MAX_SPECIAL_ACTION, MAX_VEHICLE_DIRT, MAX_WEAPON_AMMO, MIN_MONEY,
    NAME_LEN, NAMETAG_DEFAULT_DISTANCE, NAMETAG_TEXT_LEN, NO_AIM_TARGET, NO_PLAYER, OCCUPANCY_DENY, OCCUPANCY_ENTER,
    OCCUPANCY_EXIT, OCCUPANCY_JACKED, OCCUPANCY_WARP, Outbound, PLATFORM_ACTIONS, PLAYER_COLOR_DEFAULT,
    PLAYER_LIST_PING_MAX_ROWS, Ray, Relation, SPECIAL_ACTION_BEER, SPECIAL_ACTION_CUFFED, SPECIAL_ACTION_JETPACK,
    SPECIAL_ACTION_NONE, SPECIAL_ACTION_URINATE, SPECIAL_ACTION_WINE, ShotHit, ShotRewind, TUNING_UNSET, UiTheme,
    VEHICLE_COMPONENT_SLOTS, VEHICLE_CONTROL_ENGINE, VEHICLE_CONTROL_LIGHTS, VEHICLE_CONTROL_LOCK,
    VEHICLE_DEATH_DROWNED, VEHICLE_DEATH_EXPLODED, VEHICLE_FLAG_DERAILED, VEHICLE_FLAG_SEARCHLIGHT, VEHICLE_FLAG_SIREN,
    VEHICLE_FLAG_WATER_CANNON, VEHICLE_GEAR_POSITION, VEHICLE_GEAR_UP, VEHICLE_PARAM_ALARM, VEHICLE_PARAM_DAMAGE_PROOF,
    VEHICLE_PARAM_ENGINE, VEHICLE_PARAM_HAS_SIREN, VEHICLE_PARAM_LIGHTS, VEHICLE_PARAM_LOCKED, VEHICLE_PARAM_MAGNET,
    VEHICLE_PARAM_OBJECTIVE, VEHICLE_PARAM_SIREN, VEHICLE_PARAM_SMALL_MAGNET, VEHICLE_PLATE_LEN,
    VEHICLE_TRANSFORM_FROZEN, VEHICLE_TRANSFORM_INTERIOR, VEHICLE_TRANSFORM_MOVE, VEHICLE_TRANSFORM_POS,
    VEHICLE_TRANSFORM_RAIL, VEHICLE_TRANSFORM_ROT, VEHICLE_TRANSFORM_TURN, VEHICLE_TUNING_NITRO_HOLD,
    VEHICLE_TUNING_TAXI_LIGHT, VehicleDamageStatus, VehicleState, WEAPON_EXPLOSION, WEAPON_EXTINGUISHER,
    WEAPON_FLAMETHROWER, WEAPON_FREEFALL_BOMB, WEAPON_PROPERTIES, WEAPON_PROPERTY_DAMAGE, WEAPON_ROCKET_HS,
    WEAPON_SKILL_COUNT, WEAPON_SKILL_STD, WEAPON_SPRAYCAN, is_area_damage_weapon, is_continuous_damage_weapon,
    is_environment_damage_weapon, is_hitscan_weapon, is_melee_weapon, is_vehicle_damage_weapon, is_vehicle_ordnance,
    special_action_holds_item,
};
use crate::protocol::{
    COLSHAPE_POLYGON, EDIT_COMMIT, EDIT_DESELECT, EDIT_KIND_COLSHAPE, EDIT_KIND_GANG_ZONE, EDIT_KIND_OBJECT,
    EDIT_KIND_PICKUP, EDIT_KIND_VEHICLE, EDIT_PICK, EDIT_SELECT, EditPoints, edit_kind_ok, object_offset_ok,
    object_rotation_ok,
};
use crate::protocol::{CONTROL_AIM, CONTROL_CROUCH, CONTROL_FIRE, CONTROL_SPRINT, CONTROL_VEHICLE_FIRE, control_keys};
use crate::protocol::{Carrier, CarrierKind, DEFAULT_GRAVITY, MAX_PLAYER_STAT, ObjectMaterial, PlayerTraits};
use crate::protocol::{MENU_INPUT_BACK, MENU_INPUT_HOVER, MENU_INPUT_SELECT, MENU_NO_ITEM, OFFER_TEXT_LEN};
use crate::protocol::{
    TRAIN_MAX_SPEED, VEHICLE_DOOR_OPEN, VEHICLE_FLAG_HANDBRAKE, VEHICLE_FLAG_HELD, VEHICLE_FLAG_HOP_JUMP,
    VEHICLE_FLAGS_MASK, VEHICLE_FULL_HEALTH, VEHICLE_LIGHTS_MASK, VEHICLE_MAX_DOOR_STATE, VEHICLE_MAX_MOVE_SPEED,
    VEHICLE_PANELS, VEHICLE_WHEELS_KNOWN, WORLD_PROPERTY_FLYING_CARS, WORLD_PROPERTY_HIGH_BUNNY_HOP,
    WORLD_PROPERTY_HIGH_JUMP, damage_status_ok, handling_suspension_ok, vehicle_max_part, vehicle_state_ok,
};
use crate::protocol::{camera_point_ok, gang_zone_area_ok, pickup_pos_in_world, pos_in_world};
use crate::rate_limit::RateLimit;
use crate::reliable::{Lanes, MAX_PENDING_RELIABLE, RELIABLE_STALL_LIMIT, ReliableEndpoint, WAITING_STALL_LIMIT};
use crate::send::Send;
use crate::sounds::{SoundEntity, SoundLimit, SoundSpec, Sounds};
use crate::spawn::SpawnPoint;
use crate::traffic_lights::TRAFFIC_LIGHTS_RESYNC_INTERVAL;
use crate::train_tracks;
use crate::vehicle_gravity::{Climb, Pull, VehicleGravityChanges};
use crate::vehicle_handling;
use crate::vehicle_models;
use crate::vehicle_tuning;
use crate::vehicles::{NitroMode, PlayerVehicleParams, VehicleParam, VehicleSpec, VehicleVariant, Winch};
use crate::views::OpenView;
use crate::vitals::{ReportVitals, Vital, VitalLedger};
use crate::water;
use crate::weapons::WeaponSlot;
use crate::weapons::{
    self, DamageMultiplierDelivery, DamageMultiplierTable, WEAPON_SLOT_COUNT, WeaponPropertyError, WeaponPropertyTable,
};
use crate::world_elements::MAX_ELEMENTS;
use crate::world_elements::{
    Attach, BlipSpec, BuildingRemovalSpec, CheckpointSpec, Entities, GangZoneSpec, LabelSpec, MarkerSpec,
    PlayerVisibility, SeaWitness, Shown, Viewer, WorldElements, WorldMarkerSpec, reconcile_colshapes,
};
use crate::world_scope::WorldScope;
use crate::world_weapons::{HeldWorldWeapon, WorldWeaponSpec, WorldWeapons};

mod actor_combat;
mod auth;
mod camera;
mod clients;
mod clothing;
mod combat;
mod damage;
mod deadlines;
pub(crate) use deadlines::DeathWatch;
use deadlines::IdDeadlines;
mod derailment;
mod draw_distances;
mod entity_textures;
mod ghosts;
mod hud_pages;
mod idle;
pub(crate) use entity_textures::{EntityKey, EntitySurface, SurfaceLayer, TextureTarget};
#[cfg(test)]
pub(crate) use idle::INPUT_SETTLE;
use idle::{InputSample, InputWatch, Lane};
mod animations;
pub(crate) use animations::AnimationReplacement;
mod edit;
mod entities;
mod entrances;
mod input;
mod lane;
mod looks;
pub(crate) use looks::LookKey;
mod model_handling;
mod model_hours;
mod model_physics;
mod player_state;
mod players;
mod redirect;
pub(crate) use redirect::RedirectError;
pub(crate) mod screens;
pub(crate) mod shops;
mod streaming;
mod studio;
mod surface_effects;
mod surface_properties;
mod syncers;
mod teams;
mod test_seams;
#[cfg(test)]
mod tests;
mod towing;
mod ui;
mod vehicle_model;
mod vehicle_table;
use vehicle_table::{Idle, VehicleTable};
mod vehicles;
mod viewers;
use viewers::Viewers;
mod views;
mod waypoint;
mod weapon_rules;
mod world_weapon_combat;

pub(crate) use actor_combat::*;
pub(crate) use auth::*;
pub(crate) use camera::*;
pub(crate) use clients::*;
pub(crate) use combat::*;
pub(crate) use damage::*;
pub(crate) use draw_distances::*;
pub(crate) use edit::*;
pub(crate) use entities::*;
use ghosts::vehicle_ghost_event;
pub(crate) use hud_pages::HudError;
pub(crate) use input::*;
pub(crate) use model_handling::*;
pub(crate) use model_hours::TooManyModelHours;
pub(crate) use model_physics::TooManyModelPhysics;
pub(crate) use player_state::*;
pub(crate) use players::*;
pub(crate) use streaming::*;
pub(crate) use studio::*;
pub(crate) use surface_properties::TooManySurfaceProperties;
pub(crate) use syncers::*;
pub(crate) use teams::*;
pub(crate) use towing::*;
pub(crate) use ui::*;
pub(crate) use vehicles::*;
use views::ResourceVehicle;
pub(crate) use views::ViewError;
pub(crate) use weapon_rules::ReloadError;
#[cfg(test)]
pub(crate) use weapon_rules::{GLITCH_CHANGE_GRACE, WEAPON_PROPERTY_REV_GRACE};

/// The connected-client registry. Owns id allocation, token issuance and the cross-player / lifecycle
/// operations; per-client domain mutations live on `Connection` / `PlayerState`.
pub(crate) struct Roster {
    // The step time (ADR 0046): set by `Session` at the start of each server step, read instead of the clock.
    now: Instant,
    // The step time of the server's start: `uptime_ms` counts from it.
    started: Instant,
    // While the server loop is behind, each viewer gets one in this many of a subject's frames; 1 is all of them.
    frame_share: u32,
    // The wall clock, unix seconds at an instant, anchored by the server loop: what the step time is in unix seconds.
    wall: (Instant, u64),
    // When a running clock was last resynced to every client (`step_world`).
    last_clock_resync: Instant,
    // When the clients were last told the phase of the traffic lights (`step_world`).
    last_traffic_lights_resync: Instant,
    clients: Clients,
    // Who each player and vehicle is streamed to.
    viewers: Viewers,
    // The lives the server looks at by a moment, and the players by when the time of their last offer is up.
    deaths: DeathWatch,
    offer_deadlines: IdDeadlines,
    slot_used: [bool; MAX_PLAYERS],
    // Slots open to connections, `1..=MAX_PLAYERS`: ids are taken lowest first, so every id stays below it.
    max_players: usize,
    // Connections one address may hold, `1..=MAX_PLAYERS`; loopback is exempt unless `limit_local`.
    max_connections_per_ip: usize,
    limit_local: bool,
    // A resource dispatch runs one streaming pass at its end instead of one per change (`begin_stream_batch`).
    stream_batch: StreamBatch,
    // The grids and buffers of the last streaming pass, for the next to reuse.
    stream_scratch: Option<Box<StreamScratch>>,
    // What a new connection must prove it knows (`text::password_ok`); None lets everyone in.
    password: Option<String>,
    next_token: u32, // monotonic nonce source; nonzero, unique while this process lives
    // Server-owned world pickups, streamed to each player they are shown to (`reconcile_client`).
    // `next_pickup_id` is monotonic 1-based.
    pickups: Vec<Pickup>,
    next_pickup_id: u32,
    // Server-owned vehicles, streamed per player like pickups. `next_vehicle_id` is 1-based.
    vehicles: VehicleTable,
    next_vehicle_id: u32,
    // Where each vehicle's frames took it, by id: `Vehicle` is copied too freely to carry it.
    vehicle_poses: IdMap<u32, PoseHistory>,
    // Per-(static pickup, player) inside latch: one interaction per entry, not per client retry. Cleared when the player
    // leaves the radius or disconnects. Collectibles despawn instead.
    static_inside: HashMap<u32, HashSet<u32>>,
    // Server-wide, not owned by a resource.
    vehicle_jacking: bool,
    player_list_scope: PlayerListScope,
    // Server-wide drive-by fire interval per drive-by weapon (ms or DRIVEBY_ON_FOOT); every client paces its drive-by by
    // it.
    driveby_intervals: [u16; DRIVEBY_WEAPON_COUNT],
    // Server-wide open garage doors, bit per garage id; all shut by default.
    garage_doors: u64,
    // Those of them the gamemode opened; an open shop's door is open besides.
    mode_garage_doors: u64,
    shops: shops::Shops,
    // The weather every player sees unless it has its own (ADR 0010).
    world_weather: u8,
    // Server-wide draw distances of object models, by model (ADR 0085); every client draws the models by them.
    model_draw_distances: BTreeMap<u16, ModelDrawDistance>,
    // Handling profiles of vehicle models in the order they were set (`model_handling`).
    model_handlings: Vec<ModelHandling>,
    // Hours of timed object models in the order they were set (ADR 0104).
    model_hours: Vec<model_hours::ModelHoursValue>,
    // Hours changed in a resource dispatch not sent yet, by model (`flush_model_hours_changes`).
    model_hours_changes: BTreeMap<u16, (u8, u8)>,
    // Physical properties of game object models in the order they were set (ADR 0109).
    model_physics: Vec<model_physics::ModelPhysicsValue>,
    // Properties changed in a resource dispatch not sent yet, by model (`flush_model_physics_changes`).
    model_physics_changes: BTreeMap<u16, crate::protocol::ModelPhysics>,
    // Properties of the game's surfaces in the order they were set (ADR 0110).
    surface_properties: Vec<surface_properties::SurfaceValue>,
    // Properties changed in a resource dispatch not sent yet, by surface (`flush_surface_changes`).
    surface_changes: BTreeMap<u8, crate::protocol::SurfaceProperties>,
    // Changes of a resource dispatch not sent yet, by model (`flush_draw_distance_changes`).
    draw_distance_changes: BTreeMap<u16, f32>,
    // Vehicles whose handling a model profile changed in a resource dispatch, not sent yet (`flush_handling_changes`).
    handling_changes: BTreeSet<u32>,
    // Server-wide weapon properties the gamemode set; every client writes them into its weapon table.
    weapon_properties: WeaponPropertyTable,
    // Their revision, one per change, which a client echoes in its shots, and the tables changes replaced: (revision,
    // table, when replaced), oldest first. A shot is checked by the table of its revision (`weapon_properties_at`).
    weapon_properties_rev: u16,
    weapon_properties_history: VecDeque<(u16, WeaponPropertyTable, Instant)>,
    // Server-wide damage multipliers the gamemode set; every victim's client scales the game's damage by them.
    damage_multipliers: DamageMultiplierTable,
    // Server-wide weapon glitches the gamemode allows (`GLITCH_*` bits), and when it last forbade fast fire.
    glitches: u8,
    fast_fire_forbidden_at: Option<Instant>,
    // Server-wide weapons the gamemode disallowed, bit per weapon id: nobody holds one, nothing that names one is accepted.
    disallowed_weapons: u64,
    // The built-in UI look the gamemode set; a newcomer gets it on connect.
    ui_theme: UiTheme,
    // The HUD a newcomer starts from: what was last written to the root.
    hud_root: HudState,
    // The declared script actions in declaration order; an id is never reused, so a stale press cannot hit a later one.
    input_actions: Vec<InputAction>,
    next_input_action: u32,
    platform_keys: [u8; PLATFORM_ACTIONS],
    // Server-wide: how far an RC may get from its driver's body before the server takes it back.
    rc_range: f32,
    world_elements: WorldElements,
    objects: Objects,
    actors: Actors,
    effects: Effects,
    sounds: Sounds,
    world_weapons: WorldWeapons,
    // Whether frames are held to the movement limits: always, but for tests that place a body by its frames to reach
    // some other rule. New players and frames read it.
    strict_checks: bool,
    colshapes: Colshapes,
    teams: BTreeMap<u32, Team>,
    next_team_id: u32,
    // Raised by every change of a damage group; orders `Relation` stamps across lanes.
    damage_rev: u32,
    // Dialog ids are monotonic: an answer to a replaced dialog can never match the open one.
    next_dialog_id: u32,
    // Every menu level put on any screen takes one, so input to a level gone can never match.
    next_menu_id: u32,
    // Monotonic for the same reason: an answer to an offer gone can never match the open one.
    next_offer_id: u32,
    // And an answer to a replaced move can never match the open one.
    next_redirect_id: u32,
    // The client parts of the running resources: every connection has their manifests.
    client_resources: Vec<Arc<ClientResource>>,
    // The number each model of a running resource holds: resource, model name, number (ADR 0074).
    resource_models: Vec<(String, String, u16)>,
    // A run, a connection or a player's choice changed what some client should be sent of the runs' looks (ADR 0081).
    looks_changed: bool,
    // Each running resource vehicle model (ADR 0079), by number; object models are in `objects`.
    resource_vehicles: std::collections::HashMap<u16, ResourceVehicle>,
    // The base skin of each running resource ped model (ADR 0080), by number.
    resource_peds: std::collections::HashMap<u16, u16>,
    // The clothing items of the running resources and their numbers (ADR 0086).
    resource_items: Vec<clothing::ResourceItem>,
    // The images of entity textures of the running resources and their numbers, and the next number to try (ADR 0087).
    resource_images: Vec<entity_textures::ResourceImage>,
    next_image: u16,
    // The textures and the effects of each vehicle, player, actor and object that has some, and the revision the last
    // change of either took.
    entity_textures: HashMap<entity_textures::EntityKey, entity_textures::EntitySurfaceSet>,
    entity_effects: HashMap<entity_textures::EntityKey, entity_textures::EntitySurfaceSet>,
    texture_rev: u32,
    // The effects of the running resources and their numbers, and the next number to try (ADR 0107); where a script's
    // changes have taken the values of each, by number, and the revision the last change took.
    resource_effects: Vec<surface_effects::ResourceEffect>,
    next_effect: u16,
    effect_moves: HashMap<u16, surface_effects::EffectMove>,
    effect_rev: u32,
    // The latest snapshot of each topic of each page screen and the camera of each camera screen that has one, by
    // screen number (ADR 0108), and the revision the last change of either took.
    screen_data: HashMap<u16, BTreeMap<String, screens::ScreenSnapshot>>,
    screen_cameras: HashMap<u16, screens::PlacedCamera>,
    screen_rev: u32,
    // The latest snapshot of each topic of each HUD page for all players, by resource name (ADR 0123); the revision the
    // last snapshot for anyone took, and the one the last snapshot for all players took.
    hud_data: HashMap<String, BTreeMap<String, screens::ScreenSnapshot>>,
    hud_rev: u32,
    hud_global_rev: u32,
    // The animation blocks of the running resources and their numbers, and the next number to try (ADR 0088).
    resource_anim_blocks: Vec<animations::ResourceAnimationBlock>,
    next_anim_block: u16,
    // The replacements of each player and actor that has some, and the revision the last change took.
    anim_replacements: HashMap<EntityKey, animations::ReplacementSet>,
    replacement_rev: u32,
    // Monotonic like dialogs: input of a view gone can never match the open one.
    next_view_id: u32,
    // The game event stream (ADR 0048), next to the step time: Session, ServerApi and Roster write it, `event_dispatch` takes it.
    events: EventStream,
    // Addresses whose session ended since `take_ended`: their game connections are closed after the step.
    ended: Vec<SocketAddr>,
    // Players that joined or left since `take_joins_and_leaves`, in order: voice follows them without walking the players.
    joins_and_leaves: Vec<crate::voice::plane::Membership>,
    // Connections in PreAuth (ADR 0052): they hold a slot and a session, but stay out of `clients` until accepted, so
    // nothing that walks the players reaches them.
    pending: HashMap<SocketAddr, PendingAuth>,
    // The auth sites of `[auth] providers` (ADR 0055).
    auth_providers: Vec<crate::web_auth::Provider>,
    // What every connection's reliable lane shares: the hand-offs to the wire, the busy lanes and the counters.
    lanes: Lanes,
}

// `count` keepalive nonces from one draw of the OS generator. Without it this second goes unmeasured (all None): a
// guessable nonce lets a pong come early.
fn draw_nonces(count: usize) -> Vec<Option<u32>> {
    let mut bytes = vec![0; count * 4];
    if getrandom::fill(&mut bytes).is_err() {
        return vec![None; count];
    }
    let (words, _) = bytes.as_chunks::<4>();
    words.iter().map(|&w| Some(u32::from_le_bytes(w))).collect()
}

// Recipient lists in one order, for the checks that compare an index with the pass it replaces.
fn sorted(mut addrs: Vec<SocketAddr>) -> Vec<SocketAddr> {
    addrs.sort_unstable();
    addrs
}

/// A round trip in ms as `ServerKeepalive` and `PlayerListPing` carry it: `KEEPALIVE_NO_RTT` before the first sample,
/// a longer one capped one below.
fn rtt_wire_ms(rtt: Option<Duration>) -> u16 {
    rtt.map_or(KEEPALIVE_NO_RTT, |rtt| {
        u16::try_from(rtt.as_millis()).map_or(KEEPALIVE_NO_RTT - 1, |ms| ms.min(KEEPALIVE_NO_RTT - 1))
    })
}

impl Roster {
    /// The world's own step, once per tick: due pickups come back, vehicles idle for their respawn delay respawn, crossings and waypoints are told, objects move, timed
    /// actor animations end, the streaming of the viewers of `part` follows all of it and spawn grants held for their
    /// floor go out; static pickup latches clear for players who left; a running clock and the traffic lights are resynced to
    /// everyone every `CLOCK_RESYNC_INTERVAL` and `TRAFFIC_LIGHTS_RESYNC_INTERVAL`.
    pub(crate) fn step_world(&mut self, clock: &ClockPolicy, part: TickPart) -> Vec<Send> {
        self.reactivate_due_pickups();
        let mut sends = self.respawn_idle_vehicles();
        self.update_all_crossings();
        self.tell_waypoints();
        self.advance_objects();
        self.expire_actor_anims();
        self.effects.expire(self.now);
        sends.extend(self.stream_changes(part));
        let now = self.now;
        self.reconcile_screens(now, &mut sends);
        self.reconcile_huds(now, &mut sends);
        self.reconcile_effect_values(now, &mut sends);
        sends.extend(self.release_spawn_grants());
        self.clear_static_latches();
        // The client runs its clock locally between resyncs, so a resync only corrects drift (hitches, the pause menu).
        let now = self.now;
        if clock.is_advancing() && now.duration_since(self.last_clock_resync) >= CLOCK_RESYNC_INTERVAL {
            self.last_clock_resync = now;
            let (h, m) = clock.current(now, self.unix_now());
            sends.extend(self.run_clock_all(h, m, clock.minute_ms(), /* critical */ false));
        }
        if now.duration_since(self.last_traffic_lights_resync) >= TRAFFIC_LIGHTS_RESYNC_INTERVAL {
            self.last_traffic_lights_resync = now;
            for (&addr, c) in self.clients.iter_mut() {
                self.world_elements.resync_traffic_lights(
                    &mut c.shown_elements,
                    &mut c.reliable,
                    addr,
                    now,
                    &mut sends,
                );
            }
        }
        sends
    }
}

impl Roster {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            now,
            started: now,
            frame_share: 1,
            wall: (now, 0),
            last_clock_resync: now,
            last_traffic_lights_resync: now,
            clients: Clients::default(),
            viewers: Viewers::default(),
            deaths: DeathWatch::default(),
            offer_deadlines: IdDeadlines::default(),
            pending: HashMap::new(),
            auth_providers: Vec::new(),
            lanes: Lanes::default(),
            slot_used: [false; MAX_PLAYERS],
            max_players: MAX_PLAYERS,
            max_connections_per_ip: MAX_CONNECTIONS_PER_IP,
            limit_local: false,
            stream_batch: StreamBatch::default(),
            stream_scratch: None,
            password: None,
            next_token: 1,
            pickups: Vec::new(),
            next_pickup_id: 1,
            vehicles: VehicleTable::default(),
            next_vehicle_id: 1,
            vehicle_poses: IdMap::default(),
            static_inside: HashMap::new(),
            vehicle_jacking: true,
            player_list_scope: PlayerListScope::default(),
            driveby_intervals: [DRIVEBY_ON_FOOT; DRIVEBY_WEAPON_COUNT],
            garage_doors: 0,
            mode_garage_doors: 0,
            shops: shops::Shops::default(),
            world_weather: DEFAULT_WEATHER,
            model_draw_distances: BTreeMap::new(),
            model_handlings: Vec::new(),
            model_hours: Vec::new(),
            model_hours_changes: BTreeMap::new(),
            model_physics: Vec::new(),
            model_physics_changes: BTreeMap::new(),
            surface_properties: Vec::new(),
            surface_changes: BTreeMap::new(),
            draw_distance_changes: BTreeMap::new(),
            handling_changes: BTreeSet::new(),
            weapon_properties: WeaponPropertyTable::default(),
            weapon_properties_rev: 0,
            weapon_properties_history: VecDeque::new(),
            damage_multipliers: DamageMultiplierTable::default(),
            glitches: 0,
            fast_fire_forbidden_at: None,
            disallowed_weapons: 0,
            ui_theme: UiTheme::default(),
            hud_root: HudState::default(),
            input_actions: Vec::new(),
            next_input_action: 1,
            platform_keys: DEFAULT_PLATFORM_KEYS,
            rc_range: RC_DEFAULT_RANGE,
            world_elements: WorldElements::new(now),
            objects: Objects::default(),
            actors: Actors::default(),
            effects: Effects::default(),
            sounds: Sounds::default(),
            world_weapons: WorldWeapons::default(),
            strict_checks: !cfg!(test),
            colshapes: Colshapes::new(),
            teams: BTreeMap::new(),
            next_team_id: 1,
            damage_rev: 0,
            next_dialog_id: 1,
            next_menu_id: 1,
            next_offer_id: 1,
            next_redirect_id: 1,
            client_resources: Vec::new(),
            resource_models: Vec::new(),
            looks_changed: false,
            resource_vehicles: std::collections::HashMap::new(),
            resource_peds: std::collections::HashMap::new(),
            resource_items: Vec::new(),
            resource_images: Vec::new(),
            next_image: 1,
            entity_textures: HashMap::new(),
            entity_effects: HashMap::new(),
            texture_rev: 0,
            resource_effects: Vec::new(),
            next_effect: 1,
            effect_moves: HashMap::new(),
            effect_rev: 0,
            screen_data: HashMap::new(),
            screen_cameras: HashMap::new(),
            screen_rev: 0,
            hud_data: HashMap::new(),
            hud_rev: 0,
            hud_global_rev: 0,
            resource_anim_blocks: Vec::new(),
            next_anim_block: 1,
            anim_replacements: HashMap::new(),
            replacement_rev: 0,
            next_view_id: 1,
            events: EventStream::default(),
            ended: Vec::new(),
            joins_and_leaves: Vec::new(),
        }
    }

    pub(crate) fn now(&self) -> Instant {
        self.now
    }

    /// Opens a server step at `now`; the step time never goes back. The previous step's events are on the wire, so its
    /// open reliable bundles end.
    pub(crate) fn set_now(&mut self, now: Instant) {
        self.now = self.now.max(now);
        self.seal_reliable();
    }

    /// Ends every connection's open reliable bundle: what was enqueued so far leaves for the wire.
    pub(crate) fn seal_reliable(&mut self) {
        self.lanes.seal_all();
    }

    /// The step time in whole milliseconds since the server started: monotonic, unlike the calendar.
    pub(crate) fn uptime_ms(&self) -> u64 {
        u64::try_from(self.now.duration_since(self.started).as_millis()).unwrap_or(u64::MAX)
    }

    /// The wall clock read `unix` seconds at `at`.
    pub(crate) fn set_wall_clock(&mut self, at: Instant, unix: u64) {
        self.wall = (at, unix);
    }

    /// The step time in unix seconds, for what an outside party dates on the wall clock (a JWT's `exp`).
    pub(crate) fn unix_now(&self) -> u64 {
        let (at, unix) = self.wall;
        unix + self.now.saturating_duration_since(at).as_secs()
    }

    /// The game event stream (ADR 0048).
    pub(crate) fn events(&self) -> &EventStream {
        &self.events
    }

    pub(crate) fn events_mut(&mut self) -> &mut EventStream {
        &mut self.events
    }

    pub(crate) fn push_event(&mut self, event: GameEvent) {
        self.events.push(self.now, event);
    }

    // Hands out the next nonzero token (skips 0; wraps after u32::MAX in a multi-year-uptime edge case —
    // collision with a still-live token is astronomically unlikely and only weakens the stale-guard, not safety).
    fn issue_token(&mut self) -> u32 {
        let t = self.next_token;
        self.next_token = self.next_token.checked_add(1).unwrap_or(1);
        t
    }

    /// Whether another connection than `addr` plays as `name`, by `text::name_key` (case, `_` for a space).
    pub(crate) fn name_taken(&self, addr: SocketAddr, name: &str) -> bool {
        self.name_holder(addr, name).is_some()
    }

    /// The connection other than `addr`, a player or one in PreAuth, that plays as `name` by `text::name_key`.
    pub(crate) fn name_holder(&self, addr: SocketAddr, name: &str) -> Option<SocketAddr> {
        let key = crate::text::name_key(name);
        let names = self
            .clients
            .iter()
            .map(|(&a, c)| (a, &c.player.name))
            .chain(self.pending.iter().map(|(&a, p)| (a, &p.client.player.name)));
        names.into_iter().find_map(|(a, held)| {
            let end = held.iter().position(|&b| b == 0).unwrap_or(NAME_LEN);
            (a != addr && crate::text::name_key(&String::from_utf8_lossy(&held[..end])) == key).then_some(a)
        })
    }

    /// The credential key the Hello of the connection at `addr` proved, a player's or one in PreAuth.
    pub(crate) fn credential_at(&self, addr: SocketAddr) -> Option<[u8; crate::protocol::CREDENTIAL_KEY_LEN]> {
        self.session(&addr)?.conn.credential
    }

    /// Whether no slot would be free with the connection at `leaving` gone.
    pub(crate) fn is_full(&self, leaving: Option<SocketAddr>) -> bool {
        let freed = leaving.and_then(|a| self.session(&a)).map(|c| c.player.id as usize);
        self.slot_used[..self.max_players]
            .iter()
            .enumerate()
            .all(|(id, &used)| used && Some(id) != freed)
    }

    /// Limits new connections to `max` slots; held slots above it stay. Panics outside `1..=MAX_PLAYERS`.
    pub(crate) fn set_max_players(&mut self, max: usize) {
        assert!((1..=MAX_PLAYERS).contains(&max), "max_players out of range: {max}");
        self.max_players = max;
    }

    /// Slots open to connections.
    pub(crate) fn max_players(&self) -> usize {
        self.max_players
    }

    /// Limits the connections of one address (except loopback) to `max`; connections already held stay. Panics
    /// outside `1..=MAX_PLAYERS`.
    pub(crate) fn set_max_connections_per_ip(&mut self, max: usize) {
        assert!(
            (1..=MAX_PLAYERS).contains(&max),
            "max_connections_per_ip out of range: {max}"
        );
        self.max_connections_per_ip = max;
    }

    /// Sets the server password, checked by the caller; None lets everyone in. Players already in stay.
    pub(crate) fn set_password(&mut self, password: Option<String>) {
        self.password = password;
    }

    /// The server password new connections must prove, if any.
    pub(crate) fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }

    /// Limits the connections of this machine (loopback) like those of any other address.
    pub(crate) fn set_limit_local(&mut self, limit_local: bool) {
        self.limit_local = limit_local;
    }

    /// Whether this machine (loopback) gets the limits per address.
    pub(crate) fn limit_local(&self) -> bool {
        self.limit_local
    }

    /// Whether `ip` holds as many connections as one address may, with the connection at `leaving` gone. Loopback is
    /// exempt (bots and local clients share it) unless the local connections are limited.
    pub(crate) fn ip_at_limit(&self, ip: IpAddr, leaving: Option<SocketAddr>) -> bool {
        let held = self
            .clients
            .keys()
            .chain(self.pending.keys())
            .filter(|&&a| a.ip() == ip && Some(a) != leaving)
            .count();
        crate::tcp::limited(ip, self.limit_local) && held >= self.max_connections_per_ip
    }

    /// The C->S secret of the connection at `addr`.
    pub(crate) fn secret(&self, addr: SocketAddr) -> Option<u64> {
        let pending = || self.pending.get(&addr).map(|p| p.client.conn.secret);
        self.clients.get(&addr).map(|c| c.conn.secret).or_else(pending)
    }

    /// Keeps the verified credential key of the Hello that registered `addr`.
    pub(crate) fn set_credential(&mut self, addr: SocketAddr, credential: [u8; crate::protocol::CREDENTIAL_KEY_LEN]) {
        if let Some(c) = self.clients.get_mut(&addr) {
            c.conn.credential = Some(credential);
        }
    }

    /// Queues one voice packet for the player of `key`, critical: a lost one would leave its policy or channels off the
    /// server's for the rest of the connection. None when that connection is gone.
    pub(crate) fn send_voice(&mut self, key: (u32, u32), build: impl FnMut(u32) -> Outbound) -> Option<Send> {
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(key.0)?;
        if c.conn.token != key.1 {
            return None;
        }
        let pkt = c.reliable.enqueue_critical(now, build)?;
        Some(Send::one(addr, pkt))
    }

    /// What a control channel must prove to speak for the connection that holds `id`, a player or one still in PreAuth.
    pub(crate) fn control_binding(&self, id: u32) -> Option<crate::control::plane::GameBinding> {
        let binding = |c: &Client, pending| crate::control::plane::GameBinding {
            secret: c.conn.secret,
            token: c.conn.token,
            credential: c.conn.credential,
            pending,
        };
        let pending = || self.pending.values().find(|p| p.client.player.id == id);
        match self.clients.by_id(id) {
            Some(c) => Some(binding(c, false)),
            None => pending().map(|p| binding(&p.client, true)),
        }
    }

    /// Appends every player as the voice plane reads it to `out`.
    pub(crate) fn voice_players(&self, out: &mut Vec<crate::voice::plane::VoicePlayer>) {
        out.extend(self.clients.iter().map(|(&addr, c)| {
            // The seat does not matter here: a driver and a passenger talk like a player on foot.
            let state = c.player.life_state(None);
            crate::voice::plane::VoicePlayer {
                id: c.player.id,
                token: c.conn.token,
                peer: crate::voice::Peer {
                    addr,
                    binding: c.conn.binding,
                },
                scope: c.player.scope,
                pos: c.player.last_pos(),
                talks: state == PlayerLifeState::OnFoot,
                hears: matches!(state, PlayerLifeState::OnFoot | PlayerLifeState::Dead),
            }
        }));
    }

    /// The players that joined, past PreAuth, or left since the last call, in order.
    pub(crate) fn take_joins_and_leaves(&mut self) -> Vec<crate::voice::plane::Membership> {
        std::mem::take(&mut self.joins_and_leaves)
    }

    // A player joined at `addr`, in `clients` now.
    fn note_join(&mut self, addr: SocketAddr) {
        let c = &self.clients[&addr];
        self.joins_and_leaves.push(crate::voice::plane::Membership::Joined {
            key: (c.player.id, c.conn.token),
            peer: crate::voice::Peer {
                addr,
                binding: c.conn.binding,
            },
        });
    }

    /// The player id of the connection at `addr`.
    pub(crate) fn id_at(&self, addr: SocketAddr) -> Option<u32> {
        self.clients.get(&addr).map(|c| c.player.id)
    }

    /// Whether `addr` already holds a slot, as a player or waiting for the auth resource.
    pub(crate) fn is_registered(&self, addr: SocketAddr) -> bool {
        self.clients.contains_key(&addr) || self.pending.contains_key(&addr)
    }

    /// Registers the game connection of `addr` with the `binding` of its handshake, which holds no slot yet, and returns
    /// (id, skin, variant, token). None when full or without OS randomness for the secret.
    pub(crate) fn register(
        &mut self,
        addr: SocketAddr,
        name: [u8; NAME_LEN],
        binding: [u8; crate::protocol::BINDING_LEN],
    ) -> Option<(u32, u32, u16, u32)> {
        debug_assert!(!self.is_registered(addr), "{addr} already holds a slot");
        let (id, token, secret) = self.reserve_slot()?;
        let client = self.new_client(addr, id, token, secret, name, binding);
        let (skin, variant) = (client.player.skin, client.player.variant);
        self.clients.insert(addr, client);
        self.note_join(addr);
        Some((id, skin, variant, token))
    }

    // Takes the lowest free id with a fresh token and secret; None when full or without OS randomness for the secret.
    fn reserve_slot(&mut self) -> Option<(u32, u32, u64)> {
        let slot = self.slot_used[..self.max_players].iter().position(|&used| !used)?;
        let token = self.issue_token();
        let secret = new_secret(token)?;
        self.slot_used[slot] = true;
        Some((slot as u32, token, secret))
    }

    // A fresh player on its reserved id: the state every connection starts its game with.
    fn new_client(
        &self,
        addr: SocketAddr,
        id: u32,
        token: u32,
        secret: u64,
        name: [u8; NAME_LEN],
        binding: [u8; crate::protocol::BINDING_LEN],
    ) -> Client {
        let skin = skin_for(id as usize);
        let variant = variant_for(id as usize);
        Client {
            conn: Connection {
                secret,
                token,
                last_seen: self.now,
                keepalive: None,
                credential: None,
                binding,
                account: None,
                roles_confirmed: false,
            },
            player: PlayerState {
                id,
                skin,
                variant,
                name,
                last_pos: [0.0; 3],
                strict_checks: self.strict_checks,
                mover: MoveCheck::new([0.0; 3], self.now),
                clock: GameClock::new(self.now),
                history: PositionHistory::default(),
                airborne: None,
                seat_speed: None,
                limit_speed: 0.0,
                suspected_at: [None; SuspicionClass::COUNT],
                combat: CombatState::default(),
                switch_budget: RateLimit::new(WEAPON_SWITCH_BURST, WEAPON_SWITCH_RATE, self.now),
                vitals: VitalLedger::new(),
                multiplier_delivery: DamageMultiplierDelivery::default(),
                doom: None,
                deaths: self.deaths.clone(),
                death_watched: None,
                death_fence: None,
                carrier: None,
                carrier_speed: 0.0,
                boarded: None,
                blow_claim: None,
                loss_at: None,
                blown_at: None,
                pending_hits: VecDeque::new(),
                hit_ledger: HitLedger::default(),
                last_melee_hit: None,
                last_yaw: 0.0,
                last_move_state: 0,
                last_ducked: false,
                last_vel: [0.0; 3],
                last_cam: [0.0; 3],
                last_on_ground: true,
                keys: 0,
                key_free_at: None,
                key_taps: 0,
                released_keys: 0,
                reloading: false,
                reload_edge_at: None,
                aim_target: None,
                surfaced_state: PlayerLifeState::PreSpawn,
                surfaced_interior: 0,
                last_speed: 0.0,
                paused: false,
                on_fire: false,
                pause_edge_at: None,
                last_frame_at: None,
                input: InputWatch::new(self.now),
                fire_edge_at: None,
                ignite_sent: false,
                last_sync_seq: None,
                relayed_frames: 0,
                thin_phase: getrandom::u32().unwrap_or_default(),
                last_stealth_kill: None,
                stealth_pending: None,
                last_damage_seq: 0,
                vehicle_seqs: IdMap::default(),
                vehicle_params: IdMap::default(),
                credited_shots: VecDeque::new(),
                tick_credits: Vec::new(),
                lethal_tick_reported: false,
                last_damage: None, // no damage yet to attribute a kill to
                vehicle_kill: None,
                death_at: None,
                alive: true,
                life_epoch: 0,
                respawning: false,
                connect_spawn: None, // PreSpawn — the gamemode has not spawned this player yet
                pending_respawn: None,
                granted_spawn: None,
                spawned: false, // PreSpawn until the connect SpawnPlayer is granted (gates PlayerSync)
                spawn_pending: true, // connect ped owes a spawn edge, fired on its first alive PlayerSync
                skills: skills_for(id),
                previous_skills: None,
                streamed: HashMap::new(),
                streamed_vehicles: IdSet::default(),
                streamed_players: PlayerSet::default(),
                paced_frames: IdMap::default(),
                pass_center: [0.0; 3],
                owed_stream_outs: PlayerSet::default(),
                listed_players: PlayerSet::default(),
                list_rows_shown: 0,
                owed_unlists: PlayerSet::default(),
                owed_list_rows: PlayerSet::default(),
                color: None,
                owed_occupied_hides: Vec::new(),
                owed_shows: HashSet::new(),
                owed_nametags: PlayerSet::default(),
                owed_clothes: PlayerSet::default(),
                held_clothes: HashMap::new(),
                clothes: crate::clothing::default_outfit(),
                owed_chat_bubbles: PlayerSet::default(),
                owed_traits: PlayerSet::default(),
                traits_dirty: false,
                regrouped: false,
                nametag: Nametag::default(),
                chat_bubble: None,
                scope: WorldScope::default(), // fresh player starts in the main world
                money: 0,                     // fresh connect has no money (server-owned)
                wanted: 0,
                walk_style: 0, // fresh connect walks the default gait (server-owned)
                fight_style: DEFAULT_FIGHTING_STYLE,
                headless: false,
                hidden: false,
                frozen: false,
                disabled_controls: 0,
                frozen_by_mode: false,
                entrances_held: Some(Vec::new()),
                camera: Camera::Own,
                camera_move: None,
                edit: None,
                studio: None,
                freeze_anchor: [0.0; 3],
                team: None,
                damage_group: NO_DAMAGE_GROUP,
                damage_proof: DamageProof::default(),
                ghost: GHOST_NONE,
                vehicle_proof_removals: VehicleProofRemovals::default(),
                vehicle_gravity_changes: VehicleGravityChanges::default(),
                special_action: SPECIAL_ACTION_NONE,
                special_rev: 0,
                special_uses: 0,
                special_use_at: None,
                special_sent: false,
                own_gravity: None,
                gravity: DEFAULT_GRAVITY,
                gravity_live: DEFAULT_GRAVITY,
                high_jump_until: None,
                physics_rev: 0,
                physics_echo: 0,
                physics_pending: VecDeque::new(),
                ground_warp_event: None,
                drunk_level: 0,
                stamina: MAX_PLAYER_STAT,
                lung_capacity: MAX_PLAYER_STAT,
                world_bounds: None,
                own_time: None,
                own_weather: None,
                anim: None,                         // nothing playing on a fresh connect
                weapons: [None; WEAPON_SLOT_COUNT], // fresh connect is weaponless (the spawn baseline)
                armed_weapon: 0,
                weapon_rev: 0,
                surfaced_armed: 0,
                fire_floor: None,
            },
            // Fresh reliable endpoint per connection: event_id starts at 1, so reconnect/id-reuse
            // needs no per-event generation tag (the connection's lifetime isolates it, ADR 0007).
            reliable: ReliableEndpoint::new(self.now, &self.lanes, addr),
            flood: FloodGuard::new(self.now),
            actions_down: HashSet::new(),
            dialog: None,
            modal_table: None,
            modal_form: None,
            passive_table: None,
            menu: None,
            offer: None,
            redirect: None,
            waypoint: None,
            waypoint_told: None,
            shown_elements: Shown::default(),
            shown_objects: HashMap::new(),
            shown_actors: HashMap::new(),
            shown_world_weapons: HashMap::new(),
            shown_effects: HashSet::new(),
            shown_sounds: HashSet::new(),
            sent_textures: HashMap::new(),
            sent_effects: HashMap::new(),
            sent_effect_values: HashMap::new(),
            effects_seen: None,
            sent_screen_data: HashMap::new(),
            sent_screen_cameras: HashMap::new(),
            screens_seen: None,
            hud_own: HashMap::new(),
            sent_hud: HashMap::new(),
            huds_seen: None,
            hud_dirty: false,
            sent_replacements: HashMap::new(),
            look_choices: HashMap::new(),
            sent_looks: HashMap::new(),
            held_spawn_grant: None,
            hud: HudState::default(),
            view: None,
            stream: ViewerStream::default(),
        }
    }

    /// Takes one event of class `kind` from the flood budget of the connection at `addr`, a player or one in PreAuth;
    /// false once it is spent.
    pub(crate) fn allow(&mut self, addr: SocketAddr, kind: Flood) -> bool {
        let now = self.now;
        self.session_mut(&addr).is_some_and(|c| c.allow(kind, now))
    }

    /// Gates a C->S packet from `addr`: refreshes liveness and returns the live `Client` so the caller can read its
    /// identity and drive its domain methods. None when the address holds no session (the caller drops the packet).
    /// A connection in PreAuth passes too:
    /// `session::inbound` lets it reach only the packets PreAuth admits, so no other caller may rely on this alone.
    pub(crate) fn validate(&mut self, addr: SocketAddr) -> Option<&mut Client> {
        let now = self.now;
        let c = self.session_mut(&addr)?;
        c.conn.touch(now);
        Some(c)
    }

    /// Removes the client of a game connection that closed, freeing its id. Returns the freed (id, token) for the leave
    /// announcement; None when the address holds no player.
    pub(crate) fn disconnect(&mut self, addr: SocketAddr) -> Option<(u32, u32)> {
        self.remove_client(addr, DisconnectReason::Quit)
    }

    /// Removes the player at `addr` for a new connection that proved its device credential (ADR 0111), like
    /// `disconnect`.
    pub(crate) fn replace(&mut self, addr: SocketAddr) -> Option<(u32, u32)> {
        self.remove_client(addr, DisconnectReason::Replaced)
    }

    /// Removes clients idle longer than CLIENT_TIMEOUT, freeing their ids for reuse; one whose packets `waiting` names
    /// still wait for the loop is not idle. Returns each departed (addr, id, token) so the leave announcement carries the
    /// right generation.
    pub(crate) fn prune(&mut self, waiting: impl Fn(&SocketAddr) -> bool) -> Vec<(SocketAddr, u32, u32)> {
        let now = self.now;
        let idle: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(addr, c)| now.duration_since(c.conn.last_seen) > CLIENT_TIMEOUT && !waiting(addr))
            .map(|(&addr, _)| addr)
            .collect();
        self.remove_all(&idle, DisconnectReason::Timeout)
    }

    /// Removes connections whose reliable lane is stuck: the critical stream hit the hard cap or the oldest event is unacked
    /// past the limit. A dead link that CLIENT_TIMEOUT alone wouldn't catch because other packets keep refreshing liveness.
    /// A lane past the limit is left until the packets of its connection that `waiting` names are handled, but not past
    /// `WAITING_STALL_LIMIT`. Returns the departed (addr, id, token) like `prune`.
    pub(crate) fn prune_stuck_reliable(
        &mut self,
        waiting: impl Fn(&SocketAddr) -> bool,
    ) -> Vec<(SocketAddr, u32, u32)> {
        let now = self.now;
        let stuck: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(addr, c)| {
                c.reliable.is_overflowed()
                    || c.reliable.is_stalled(now) && (c.reliable.stall(now) > WAITING_STALL_LIMIT || !waiting(addr))
            })
            .map(|(&addr, _)| addr)
            .collect();
        self.remove_all(&stuck, DisconnectReason::Overflow)
    }

    // Removes the clients at `addrs` through the single seam (`remove_client`), so a bulk removal shares the exact same
    // removal and cleanup path as bye or kick.
    fn remove_all(&mut self, addrs: &[SocketAddr], reason: DisconnectReason) -> Vec<(SocketAddr, u32, u32)> {
        addrs
            .iter()
            .filter_map(|&addr| self.remove_client(addr, reason).map(|(id, token)| (addr, id, token)))
            .collect()
    }

    // The single player-removal seam (ADR 0021): bye, timeout and kick all go through here. Dropping the `Client` drops
    // everything inside it (connection, player state, reliable endpoint); `release_player` frees what lives outside. The
    // departure goes into the event stream here, a death of one who left dying ahead of it; its id slot is freed when its
    // `player_disconnect` is taken (`free_slot`). Returns the removed (id, token), or None.
    fn remove_client(&mut self, addr: SocketAddr, reason: DisconnectReason) -> Option<(u32, u32)> {
        if let Some((id, pose)) = self
            .clients
            .get(&addr)
            .and_then(|c| c.player.doom_pose().map(|pose| (c.player.id, pose)))
        {
            let ctx = self.death_context(addr, pose.0 as u32, pose.1);
            self.events.push(
                self.now,
                GameEvent::Death(PlayerDeath {
                    player: PlayerId(id),
                    killer: ctx.killer.map(PlayerId),
                    actor: ctx.actor.map(ActorId),
                    world_weapon: ctx.world_weapon.map(WorldWeaponId),
                    weapon: ctx.weapon,
                    body_part: ctx.body_part,
                }),
            );
        }
        let mut c = self.clients.remove(&addr)?;
        self.viewers.forget_viewer(&mut c.player);
        self.ended.push(addr);
        self.joins_and_leaves
            .push(crate::voice::plane::Membership::Left((c.player.id, c.conn.token)));
        self.release_player(c.player.id);
        self.events.push(
            self.now,
            GameEvent::Lifecycle(ServerEvent::PlayerDisconnected {
                id: PlayerId(c.player.id),
                reason,
            }),
        );
        Some((c.player.id, c.conn.token))
    }

    /// The addresses whose session ended since the last call.
    pub(crate) fn take_ended(&mut self) -> Vec<SocketAddr> {
        std::mem::take(&mut self.ended)
    }

    /// Frees the id slot of a departed player once the resources heard of its departure: a newcomer never takes the id
    /// before its `player_disconnect` was dispatched.
    pub(crate) fn free_slot(&mut self, id: u32) {
        if !self.player_exists(id) {
            self.slot_used[id as usize] = false;
        }
    }

    // Frees per-player state outside the `Client`: the static-pickup latches and its place in the others' streamed
    // sets, together, so a reused id never inherits a latch or a stream (`PlayerLeave` retires the puppet). The id
    // slot waits for `free_slot`.
    fn release_player(&mut self, id: u32) {
        self.events.forget_player(PlayerId(id));
        self.world_elements.forget_player(id);
        self.objects.forget_player(id);
        self.colshapes.forget_player(id);
        self.forget_player_latches(id);
        self.forget_player_pickups(id);
        self.actors.forget_player(id);
        self.world_weapons.forget_player(id);
        self.effects.forget(Attach::Player(id));
        self.sounds.forget_player(id);
        self.drop_entity_surfaces(EntityKey::Player(id));
        for c in self.clients.values_mut() {
            self.viewers.hide_player(&mut c.player, id);
            c.player.owed_stream_outs.remove(id);
            for batch in &mut c.player.owed_occupied_hides {
                batch.players.retain(|&player| player != id);
            }
            c.player.owed_nametags.remove(id);
            c.player.owed_clothes.remove(id);
            c.player.held_clothes.remove(&id);
            c.player.owed_chat_bubbles.remove(id);
            c.player.owed_traits.remove(id);
            c.player.owed_list_rows.remove(id);
            c.player.nametag.forget_viewer(id);
            if c.player.listed_players.contains(id) {
                c.player.listed_players.remove(id);
                c.player.owed_unlists.insert(id);
            }
        }
        // A departed player's seat is free again; no occupancy broadcast — the PlayerLeave every
        // client receives retires the occupant itself.
        if let Some((vehicle, seat)) = self.vehicles.seat_of(id) {
            self.vehicles.set_occupant(vehicle, seat, None, self.now);
        }
        if let Some(rc) = self.vehicles.remote_of(id) {
            self.vehicles.set_remote(rc, None, self.now);
        }
        for v in self.vehicles.iter_mut() {
            if v.last_driver == Some(id) {
                v.last_driver = None;
            }
            // Whoever gets this id next answers for nothing of its old owner.
            if v.frames_from == Some(id) {
                v.frames_from = None;
                v.path.clear();
            }
            if v.hit_owner == Some(id) {
                v.hit_owner = None;
                v.hit_ledger.reset();
            }
        }
    }

    // Drops a departed player's static enter-latches immediately. Player ids are reused, so a new
    // owner could otherwise have its first interaction suppressed as "already inside" until the next tick's
    // clear_static_latches. Freeing the id and its latches together closes that race.
    fn forget_player_latches(&mut self, player_id: u32) {
        self.static_inside.retain(|_, players| {
            players.remove(&player_id);
            !players.is_empty()
        });
    }

    /// The connections player `subject_id` is shown to (the relay recipients of its packets); never the subject itself.
    pub(crate) fn streamed_to(&self, subject_id: u32) -> Vec<SocketAddr> {
        let to = self.viewer_addrs(self.viewers.of_player(subject_id), None);
        debug_assert_eq!(
            sorted(to.clone()),
            sorted(
                self.clients
                    .iter()
                    .filter(|(_, c)| c.player.streamed_players.contains(subject_id))
                    .map(|(&addr, _)| addr)
                    .collect()
            ),
            "viewers of player {subject_id} out of sync"
        );
        to
    }

    /// The connections vehicle `id` is streamed to, but the one of player `except`.
    pub(crate) fn vehicle_viewers(&self, id: u32, except: Option<u32>) -> Vec<SocketAddr> {
        let to = self.viewer_addrs(self.viewers.of_vehicle(id), except);
        debug_assert_eq!(
            sorted(to.clone()),
            sorted(
                self.clients
                    .iter()
                    .filter(|(_, c)| Some(c.player.id) != except && c.player.streamed_vehicles.contains(&id))
                    .map(|(&addr, _)| addr)
                    .collect()
            ),
            "viewers of vehicle {id} out of sync"
        );
        to
    }

    fn viewer_addrs(&self, viewers: PlayerSet, except: Option<u32>) -> Vec<SocketAddr> {
        let mut to = Vec::with_capacity(viewers.len());
        to.extend(
            viewers
                .iter()
                .filter(|&id| Some(id) != except)
                .filter_map(|id| self.clients.addr_of(id)),
        );
        to
    }

    /// Each viewer gets one in `share` of a subject's frames from now on (at least 1: all).
    pub(crate) fn set_frame_share(&mut self, share: u32) {
        self.frame_share = share.max(1);
    }

    /// The viewers of `subject`, but player `except`, that get its `count`-th relayed frame, which places it at `pos`
    /// (ADR 0035). Under `frame_share` each viewer gets one in so many, a different one for each viewer, so the frames
    /// that go still reach every viewer evenly; the subject's own counter, not its `seq`, and each viewer's secret phase
    /// pick them: a client can neither choose nor tell which of its frames another viewer misses. A viewer gets every
    /// frame placed within `FRAME_NEAR_DISTANCE` of its stream center that its camera may show (`PlayerState::may_see`),
    /// any other one at most every `PACED_FRAME_INTERVAL`. A frame that carries an `edge` reaches every viewer.
    pub(crate) fn frame_viewers(
        &mut self,
        subject: FrameSubject,
        except: Option<u32>,
        pos: [f32; 3],
        count: u32,
        edge: bool,
    ) -> Vec<SocketAddr> {
        let viewers = match subject {
            FrameSubject::Player(id) => self.viewers.of_player(id),
            FrameSubject::Vehicle(id) => self.viewers.of_vehicle(id),
        };
        let (share, now, key) = (self.frame_share, self.now, subject.key());
        let mut to = Vec::with_capacity(viewers.len());
        for id in viewers.iter().filter(|&id| Some(id) != except) {
            let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
                continue;
            };
            let viewer = &mut c.player;
            if !edge && share > 1 && count.wrapping_add(viewer.thin_phase) % share != 0 {
                continue;
            }
            let near = streaming::dist2(viewer.frame_center(), pos) <= FRAME_NEAR_DISTANCE * FRAME_NEAR_DISTANCE;
            let in_view = near && {
                let rc = self.vehicles.remote_of(id).and_then(|rc| self.vehicles.get(rc));
                viewer.may_see(rc.map_or(viewer.last_pos, |v| v.pos), pos)
            };
            if !in_view {
                let paced = viewer
                    .paced_frames
                    .get(&key)
                    .is_some_and(|&at| now.saturating_duration_since(at) < PACED_FRAME_INTERVAL);
                if paced && !edge {
                    continue;
                }
                viewer.paced_frames.insert(key, now);
            }
            to.push(addr);
        }
        to
    }

    /// Every registered address (broadcast recipients, e.g. chat).
    pub(crate) fn all(&self) -> Vec<SocketAddr> {
        self.clients.keys().copied().collect()
    }

    /// One `ServerKeepalive` per connection with a fresh nonce and its round trip; only the newest nonce is answerable.
    pub(crate) fn keepalives(&mut self) -> Vec<Send> {
        let now = self.now;
        let mut nonces = draw_nonces(self.pending.len() + self.clients.len()).into_iter();
        let mut out = self.pending_keepalives(&mut nonces);
        out.extend(self.clients.iter_mut().map(|(&addr, c)| {
            let nonce = nonces.next().flatten();
            c.conn.keepalive = nonce.map(|n| (n, now));
            Send::one(
                addr,
                Outbound::ServerKeepalive {
                    nonce: nonce.unwrap_or(0),
                    rtt_ms: rtt_wire_ms(c.reliable.rtt()),
                },
            )
        }));
        out
    }

    /// Takes how many rows of other players the connection's player list shows, 0 while it is closed; sends nothing; the
    /// next `list_pings` reads it. `None` for an address without a session.
    pub(crate) fn set_list_rows_shown(&mut self, addr: SocketAddr, rows: u16) -> Option<()> {
        self.validate(addr)?.player.list_rows_shown = rows;
        Some(())
    }

    /// The ping of the rows each open player list shows, the first ones of the list by id, as one `PlayerListPing` per
    /// list with at most `PLAYER_LIST_PING_MAX_ROWS` rows (docs/protocol/ui.md §PlayerListPing).
    pub(crate) fn list_pings(&self) -> Vec<Send> {
        let shown = |c: &Client| usize::from(c.player.list_rows_shown).min(PLAYER_LIST_PING_MAX_ROWS);
        if self.clients.values().all(|c| shown(c) == 0) {
            return Vec::new();
        }
        let mut ping = vec![KEEPALIVE_NO_RTT; MAX_PLAYERS];
        for c in self.clients.values() {
            ping[c.player.id as usize] = rtt_wire_ms(c.reliable.rtt());
        }
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter() {
            let rows: Vec<(u32, u16)> = c
                .player
                .listed_players
                .iter()
                .take(shown(c))
                .map(|id| (id, ping[id as usize]))
                .collect();
            if !rows.is_empty() {
                out.push(Send::one(addr, Outbound::PlayerListPing { rows }));
            }
        }
        out
    }

    /// A `ClientPong`: samples the round trip once if it echoes the last keepalive's nonce. `None` for an address without
    /// a session, `Some(false)` for any other nonce or a repeat.
    pub(crate) fn pong(&mut self, addr: SocketAddr, nonce: u32) -> Option<bool> {
        let now = self.now;
        let c = self.validate(addr)?;
        let Some((_, at)) = c.conn.keepalive.filter(|&(sent, _)| sent == nonce) else {
            return Some(false);
        };
        c.conn.keepalive = None;
        c.reliable.sample_rtt(now.saturating_duration_since(at));
        Some(true)
    }

    // --- Server-domain facade primitives. Player lookup/list + server-initiated removal. --------

    /// Read-only summaries of every connected player (facade list). Order is unspecified (address-hashed).
    pub(crate) fn player_summaries(&self) -> Vec<PlayerSummary> {
        self.clients.values().map(|c| c.player.summary(self.now)).collect()
    }

    /// Where each spawned player stands, as (id, latest frame position, world scope), without the rest of a summary.
    /// Order is unspecified.
    pub(crate) fn spawned_player_positions(&self) -> impl Iterator<Item = (u32, [f32; 3], WorldScope)> + '_ {
        self.clients
            .values()
            .map(|c| &c.player)
            .filter(|p| p.is_spawned())
            .map(|p| (p.id, p.last_pos(), p.scope))
    }

    /// Read-only summary of one player by id (facade lookup), or None if no such id is connected.
    pub(crate) fn player_summary(&self, id: u32) -> Option<PlayerSummary> {
        self.clients.by_id(id).map(|c| c.player.summary(self.now))
    }

    /// What the player is doing in the world, or None if no such id is connected.
    pub(crate) fn player_life_state(&self, id: u32) -> Option<PlayerLifeState> {
        let seat = self.vehicle_seat_of(id).map(|(_, seat)| seat);
        self.clients.by_id(id).map(|c| c.player.life_state(seat))
    }

    /// The smoothed round trip of the player's connection; None before its first sample or if no such id is connected.
    pub(crate) fn player_rtt(&self, id: u32) -> Option<Duration> {
        self.clients.by_id(id).and_then(|c| c.reliable.rtt())
    }

    /// The changes of life state and interior since the last call, one per player that differs by now: what changed and
    /// changed back in between raises nothing. Also the key releases no frame has carried yet.
    pub(crate) fn drain_player_changes(&mut self) -> PlayerChanges {
        let mut changes = PlayerChanges::default();
        for c in self.clients.values_mut() {
            let p = &mut c.player;
            let state = p.life_state(self.vehicles.seat_of(p.id).map(|(_, seat)| seat));
            if state != p.surfaced_state {
                changes.states.push((p.id, p.surfaced_state, state));
                p.surfaced_state = state;
            }
            if p.scope.interior != p.surfaced_interior {
                changes.interiors.push((p.id, p.surfaced_interior, p.scope.interior));
                p.surfaced_interior = p.scope.interior;
            }
            if p.released_keys != 0 {
                changes.key_releases.push((p.id, std::mem::take(&mut p.released_keys)));
            }
        }
        changes
    }

    /// The player's respawn grant is out but its client has not confirmed the new life yet.
    pub(crate) fn player_respawning(&self, id: u32) -> bool {
        self.clients.by_id(id).is_some_and(|c| c.player.is_respawning())
    }

    /// Server-initiated removal by id (kick): same cleanup as `disconnect`, no token needed. Returns (addr, token) to
    /// notify the kicked client and announce the leave; None if absent.
    pub(crate) fn remove_by_id(&mut self, id: u32) -> Option<(SocketAddr, u32)> {
        let addr = *self.clients.entry_by_id(id)?.0;
        let (_, token) = self.remove_client(addr, DisconnectReason::Kicked)?; // single removal seam
        Some((addr, token))
    }

    // --- Reliable event lane (ADR 0007). Per-connection chat stream in both directions. -------

    pub(crate) fn frozen_seat_pos(&self, addr: SocketAddr) -> Option<[f32; 3]> {
        self.clients.get(&addr).filter(|c| c.player.frozen)?;
        self.seat_at(addr).map(|(_, pos, _)| pos)
    }

    pub(crate) fn player_frozen(&self, id: u32) -> bool {
        self.clients.by_id(id).is_some_and(|c| c.player.frozen)
    }

    /// Whether player `id` may not use any of `controls` (`CONTROL_*`).
    pub(crate) fn player_control_disabled(&self, id: u32, controls: u16) -> bool {
        self.clients
            .by_id(id)
            .is_some_and(|c| c.player.control_disabled(controls))
    }

    pub(crate) fn player_cuffed(&self, id: u32) -> bool {
        self.clients.by_id(id).is_some_and(|c| c.player.cuffed())
    }

    fn player_inactive(&self, id: u32) -> bool {
        self.clients.by_id(id).is_some_and(|c| c.player.inactive())
    }

    // The vehicle's driver has its game paused or is frozen; false without a driver.
    // The world bounds of the vehicle's driver: they hold the vehicle whoever syncs it.
    fn driver_bounds(&self, vehicle_id: u32) -> Option<([f32; 2], [f32; 2])> {
        let driver = self.vehicles.get(vehicle_id)?.occupants[0]?;
        self.clients.by_id(driver)?.player.world_bounds
    }

    pub(crate) fn driver_inactive(&self, vehicle_id: u32) -> bool {
        self.vehicles
            .get(vehicle_id)
            .and_then(|v| v.occupants[0])
            .is_some_and(|d| self.player_inactive(d))
    }

    // player id -> generation token, for occupancy events that name another player.
    pub(crate) fn player_token(&self, id: u32) -> Option<u32> {
        self.clients.by_id(id).map(|c| c.conn.token)
    }

    pub(crate) fn addr_of(&self, player_id: u32) -> Option<SocketAddr> {
        self.clients.entry_by_id(player_id).map(|(&addr, _)| addr)
    }

    pub(crate) fn player_exists(&self, id: u32) -> bool {
        self.clients.by_id(id).is_some()
    }

    /// Resends the reliable tx events whose age has reached the RTO, of players and of connections in PreAuth, and
    /// samples their lanes' counters: only the lanes that held unacked bundles since the last call are visited. The
    /// caller drives this from a periodic tick; the tick interval is only the wakeup granularity (age gates resends).
    pub(crate) fn reliable_resends(&mut self) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        for addr in self.lanes.take_busy() {
            let Some(c) = self.session_mut(&addr).filter(|c| c.reliable.listed()) else {
                continue;
            };
            c.reliable.drain_stats();
            let heard = Some(c.conn.last_seen);
            out.extend(
                c.reliable
                    .due_resends(now, heard)
                    .into_iter()
                    .map(|pkt| Send::one(addr, pkt)),
            );
        }
        out
    }

    /// The reliable lane counters since the previous call.
    pub(crate) fn take_lane_stats(&mut self) -> LaneStats {
        self.lanes.take_stats()
    }

    /// Whether `addr` holds a connection, a player or one waiting for the auth resource.
    pub(crate) fn is_connection(&self, addr: &SocketAddr) -> bool {
        self.clients.get(addr).is_some() || self.pending.contains_key(addr)
    }

    /// Live connections and entities, for the performance report; resource counts are left to the resource host.
    pub(crate) fn census(&self) -> Census {
        let primitives = self.world_elements.counts();
        Census {
            players: self.clients.len(),
            pending: self.pending.len(),
            vehicles: self.vehicles.len(),
            objects: self.objects.len(),
            pickups: self.pickups.len(),
            labels: primitives.labels,
            blips: primitives.blips,
            markers: primitives.markers,
            world_markers: primitives.world_markers,
            gang_zones: primitives.gang_zones,
            building_removals: primitives.building_removals,
            sea_levels: primitives.sea_levels,
            world_gravities: primitives.world_gravities,
            world_properties: primitives.world_properties,
            world_ceilings: primitives.world_ceilings,
            world_game_speeds: primitives.world_game_speeds,
            traffic_lights: primitives.traffic_lights,
            checkpoints: primitives.checkpoints,
            colshapes: self.colshapes.len(),
            teams: self.teams.len(),
            resources: Default::default(),
        }
    }

    // The session of a player or of a connection in PreAuth at `addr`: its connection, lane, view and limits. Only the
    // packets PreAuth admits reach a pending one (session::inbound).
    fn session(&self, addr: &SocketAddr) -> Option<&Client> {
        let pending = || self.pending.get(addr).map(|p| &p.client);
        self.clients.get(addr).or_else(pending)
    }

    fn session_mut(&mut self, addr: &SocketAddr) -> Option<&mut Client> {
        if self.clients.get(addr).is_some() {
            return self.clients.get_mut(addr);
        }
        self.pending.get_mut(addr).map(|p| &mut p.client)
    }

    fn session_by_id_mut(&mut self, id: u32) -> Option<(SocketAddr, &mut Client)> {
        if self.clients.entry_by_id(id).is_some() {
            return self.clients.entry_by_id_mut(id).map(|(&addr, c)| (addr, c));
        }
        self.pending
            .iter_mut()
            .find(|(_, p)| p.client.player.id == id)
            .map(|(&addr, p)| (addr, &mut p.client))
    }

    fn session_by_id(&self, id: u32) -> Option<&Client> {
        self.clients.by_id(id).or_else(|| {
            self.pending
                .values()
                .find(|p| p.client.player.id == id)
                .map(|p| &p.client)
        })
    }

    /// Names the auth sites views of connections in PreAuth may reach and whose JWTs the core takes. Set once at start.
    pub(crate) fn set_auth_providers(&mut self, providers: Vec<crate::web_auth::Provider>) {
        self.auth_providers = providers;
    }

    // --- Test-only seams: keep the behavioral suite (session.rs) as the regression net without exposing
    // combat/lifecycle fields to the rest of the crate. -----------------------------------------------
}
