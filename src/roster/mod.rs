//! Roster: the connected clients and the world state the server owns for them.
//!
//! `Roster` owns id allocation, token issuance and cross-player / lifecycle operations. A client is its transport
//! `Connection` and its `PlayerState` (`clients`, `player_state`). The decision layer (`session`) routes packets through
//! the roster, which returns the `Send`s its changes produce; `session` never mutates these fields directly. The other
//! domains of the roster live in the submodules below.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque, hash_map};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tracing::warn;

use crate::actors::{ActorAnim, ActorSeat, ActorSeatError, ActorSpec, Actors, HeldActor, VehiclePlaces};
use crate::anticheat::{
    HitLedger, MoveCheck, MoveLimits, PathSpeed, Pose, PoseHistory, PositionHistory, SUSPICION_INTERVAL,
    SuspicionClass, Unfelt, dist2_segments,
};
use crate::client_files::ClientResource;
use crate::clock::ClockPolicy;
use crate::colshapes::{Collider, ColshapeForm, ColshapePass, Colshapes};
use crate::dialogs::{
    DialogResponseError, FormAnswer, FormContent, FormRule, MenuInputError, MenuLevel, MenuOutcome, OfferAnswer,
    OfferResponseError, OfferShowError, OpenDialog, OpenMenu, OpenOffer, ShownTable, TableContent, parse_form_values,
    table_row_chunks,
};
use crate::effects::{EffectLimit, EffectOwner, EffectSpec, Effects};
use crate::event::{
    CheckpointEvent, ColshapeEntity, ColshapeEvent, DisconnectReason, OfferEvent, PlayerActionInput, PlayerDeath,
    PlayerStreamChange, PlayerSuspicion, PlayerWaypoint, ServerEvent, SpectateLoss, SpectateTarget,
    VehicleSyncerChange,
};
use crate::event::{EventStream, GameEvent};
#[cfg(not(test))]
use crate::handshake::random_nonzero;
use crate::hud::{HudOwner, HudPacket, HudState, HudTarget};
use crate::ids::{CheckpointId, ColshapeId, ObjectId, OfferId, PlayerId, VehicleId};
use crate::input_actions::DEFAULT_PLATFORM_KEYS;
use crate::objects::{LANDING_OBJECTS_REQUIRED, ObjectPass, ParentPlace, ShotMark, ShownObject};
use crate::objects::{ObjectEditError, ObjectParent, ObjectParents, ObjectSpec, ObjectViewer, Objects};
use crate::perf::{Census, LaneStats};
use crate::pickups::{PickupBehavior, PickupSpec};
use crate::player_set::PlayerSet;
use crate::players::{PlayerLifeState, PlayerListScope};
use crate::protocol::{
    ACTION_DESCRIPTION_LEN, ACTION_NAME_LEN, AMMO_CLIP_UNSET, ANIM_FLAG_DONT_INTERRUPT, ANIM_FLAG_FREEZE,
    ANIM_NAME_LEN, CAMERA_FIXED, CAMERA_FREE, CAMERA_OWN, CAMERA_SPECTATE, CAMERA_SPECTATE_VEHICLE,
    CHAT_BUBBLE_TEXT_LEN, CHAT_LEN, CHAT_SEGMENTS, ChatSegment, DEFAULT_DEATH_POSE, DEFAULT_FIGHTING_STYLE,
    DIALOG_BODY_LEN, DIALOG_BUTTON_LEN, DIALOG_FORM, DIALOG_TABLE, DIALOG_TITLE_LEN, DRIVEBY_ON_FOOT,
    DRIVEBY_WEAPON_COUNT, Frame, GARAGE_COUNT, HANDLING_PROPERTIES, JET_ANGLE_MAX, JET_STRAFE_MAX, KEEPALIVE_NO_RTT,
    KEY_FIRE, MAX_MONEY, MAX_PARACHUTE_STAGE, MAX_SPECIAL_ACTION, MAX_WEAPON_AMMO, MIN_MONEY, NAME_LEN,
    NAMETAG_DEFAULT_DISTANCE, NAMETAG_TEXT_LEN, NO_AIM_TARGET, NO_PLAYER, OCCUPANCY_DENY, OCCUPANCY_ENTER,
    OCCUPANCY_EXIT, OCCUPANCY_JACKED, OCCUPANCY_WARP, Outbound, PLATFORM_ACTIONS, PLAYER_COLOR_DEFAULT, Ray, Relation,
    SPECIAL_ACTION_JETPACK, SPECIAL_ACTION_NONE, ShotHit, ShotRewind, TUNING_UNSET, UiTheme, VEHICLE_COMPONENT_SLOTS,
    VEHICLE_CONTROL_ENGINE, VEHICLE_CONTROL_LIGHTS, VEHICLE_CONTROL_LOCK, VEHICLE_DEATH_DROWNED,
    VEHICLE_DEATH_EXPLODED, VEHICLE_FLAG_DERAILED, VEHICLE_FLAG_SEARCHLIGHT, VEHICLE_FLAG_SIREN,
    VEHICLE_FLAG_WATER_CANNON, VEHICLE_PARAM_ALARM, VEHICLE_PARAM_ENGINE, VEHICLE_PARAM_HAS_SIREN,
    VEHICLE_PARAM_LIGHTS, VEHICLE_PARAM_LOCKED, VEHICLE_PARAM_MAGNET, VEHICLE_PARAM_OBJECTIVE, VEHICLE_PARAM_SIREN,
    VEHICLE_PARAM_SMALL_MAGNET, VEHICLE_PLATE_LEN, VEHICLE_TRANSFORM_FROZEN, VEHICLE_TRANSFORM_MOVE,
    VEHICLE_TRANSFORM_POS, VEHICLE_TRANSFORM_ROT, VEHICLE_TRANSFORM_TURN, VEHICLE_TUNING_TAXI_LIGHT,
    VehicleDamageStatus, VehicleState, WEAPON_EXPLOSION, WEAPON_EXTINGUISHER, WEAPON_FLAMETHROWER, WEAPON_PROPERTIES,
    WEAPON_PROPERTY_DAMAGE, WEAPON_ROCKET_HS, WEAPON_SKILL_COUNT, WEAPON_SKILL_STD, WEAPON_SPRAYCAN,
    is_area_damage_weapon, is_continuous_damage_weapon, is_environment_damage_weapon, is_hitscan_weapon,
    is_melee_weapon, is_vehicle_damage_weapon, is_vehicle_ordnance,
};
use crate::protocol::{DEFAULT_GRAVITY, MAX_PLAYER_STAT, ObjectMaterial};
use crate::protocol::{
    EDIT_COMMIT, EDIT_DESELECT, EDIT_KIND_COLSHAPE, EDIT_KIND_GANG_ZONE, EDIT_KIND_OBJECT, EDIT_KIND_PICKUP,
    EDIT_KIND_VEHICLE, EDIT_PICK, EDIT_SELECT, edit_kind_ok, object_offset_ok, object_rotation_ok,
};
use crate::protocol::{MENU_INPUT_BACK, MENU_INPUT_HOVER, MENU_INPUT_SELECT, MENU_NO_ITEM, OFFER_TEXT_LEN};
use crate::protocol::{
    TRAIN_MAX_SPEED, VEHICLE_DOOR_OPEN, VEHICLE_FLAGS_MASK, VEHICLE_FULL_HEALTH, VEHICLE_LIGHTS_MASK,
    VEHICLE_MAX_DOOR_STATE, VEHICLE_MAX_MOVE_SPEED, VEHICLE_PANELS, damage_status_ok, vehicle_max_part,
    vehicle_state_ok,
};
use crate::protocol::{camera_point_ok, gang_zone_area_ok, pickup_pos_in_world, pos_in_world};
use crate::rate_limit::RateLimit;
use crate::reliable::{MAX_PENDING_RELIABLE, RELIABLE_STALL_LIMIT, ReliableEndpoint};
use crate::send::Send;
use crate::spawn::SpawnPoint;
use crate::vehicle_handling;
use crate::vehicle_models;
use crate::vehicle_tuning;
use crate::vehicles::{PlayerVehicleParams, VehicleParam, VehicleSpec, Winch};
use crate::views::OpenView;
use crate::vitals::{ReportVitals, Vital, VitalLedger};
use crate::water;
use crate::weapons::WeaponSlot;
use crate::weapons::{
    self, DamageMultiplierDelivery, DamageMultiplierTable, WEAPON_SLOT_COUNT, WeaponPropertyError, WeaponPropertyTable,
};
use crate::world_elements::MAX_ELEMENTS;
use crate::world_elements::{
    Attach, BlipSpec, BuildingRemovalSpec, CheckpointSpec, Entities, GangZoneSpec, LabelSpec, MarkerSpec, SeaWitness,
    Shown, Viewer, WorldElements, reconcile_colshapes,
};
use crate::world_scope::WorldScope;

mod auth;
mod camera;
mod clients;
mod combat;
mod damage;
mod edit;
mod entities;
mod input;
mod lane;
mod player_state;
mod players;
mod streaming;
mod studio;
mod syncers;
mod teams;
mod test_seams;
#[cfg(test)]
mod tests;
mod towing;
mod ui;
mod vehicles;
mod views;
mod waypoint;
mod weapon_rules;

pub(crate) use auth::*;
pub(crate) use camera::*;
pub(crate) use clients::*;
pub(crate) use combat::*;
pub(crate) use damage::*;
pub(crate) use edit::*;
pub(crate) use entities::*;
pub(crate) use input::*;
pub(crate) use player_state::*;
pub(crate) use players::*;
pub(crate) use streaming::*;
pub(crate) use studio::*;
pub(crate) use syncers::*;
pub(crate) use teams::*;
pub(crate) use towing::*;
pub(crate) use ui::*;
pub(crate) use vehicles::*;
pub(crate) use views::ViewError;
#[cfg(test)]
pub(crate) use weapon_rules::WEAPON_PROPERTY_REV_GRACE;

/// The connected-client registry. Owns id allocation, token issuance and the cross-player / lifecycle
/// operations; per-client domain mutations live on `Connection` / `PlayerState`.
pub(crate) struct Roster {
    // The step time (ADR 0046): set by `Session` at the start of each server step, read instead of the clock.
    now: Instant,
    // The wall clock, unix seconds at an instant, anchored by the server loop: what the step time is in unix seconds.
    wall: (Instant, u64),
    // When a running clock was last resynced to every client (`step_world`).
    last_clock_resync: Instant,
    clients: Clients,
    slot_used: [bool; MAX_PLAYERS],
    // Slots open to connections, `1..=MAX_PLAYERS`: ids are taken lowest first, so every id stays below it.
    max_players: usize,
    // Connections one address may hold, `1..=MAX_PLAYERS`; loopback is exempt unless `limit_local`.
    max_connections_per_ip: usize,
    limit_local: bool,
    // A resource dispatch runs one streaming pass at its end instead of one per change (`begin_stream_batch`).
    stream_batch: StreamBatch,
    // What a new connection must prove it knows (`text::password_ok`); None lets everyone in.
    password: Option<String>,
    next_token: u32, // monotonic nonce source; nonzero, unique while this process lives
    // Server-owned world pickups. Global (not per-player); broadcast to every connection on the
    // reliable lane and replayed to a newcomer on join. `next_pickup_id` is monotonic 1-based.
    pickups: Vec<Pickup>,
    next_pickup_id: u32,
    // Server-owned vehicles, streamed per player like pickups. `next_vehicle_id` is 1-based.
    vehicles: Vec<Vehicle>,
    next_vehicle_id: u32,
    // Where each vehicle's frames took it, by id: `Vehicle` is copied too freely to carry it.
    vehicle_poses: HashMap<u32, PoseHistory>,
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
    // Server-wide weapon properties the gamemode set; every client writes them into its weapon table.
    weapon_properties: WeaponPropertyTable,
    // Their revision, one per change, which a client echoes in its shots, and the tables changes replaced: (revision,
    // table, when replaced), oldest first. A shot is checked by the table of its revision (`weapon_properties_at`).
    weapon_properties_rev: u16,
    weapon_properties_history: VecDeque<(u16, WeaponPropertyTable, Instant)>,
    // Server-wide damage multipliers the gamemode set; every victim's client scales the game's damage by them.
    damage_multipliers: DamageMultiplierTable,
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
    // The client parts of the running resources: every connection has their manifests.
    client_resources: Vec<Arc<ClientResource>>,
    // The number each model of a running resource holds: resource, model name, number (ADR 0074).
    resource_models: Vec<(String, String, u16)>,
    // Monotonic like dialogs: input of a view gone can never match the open one.
    next_view_id: u32,
    // The game event stream (ADR 0048), next to the step time: Session, ServerApi and Roster write it, `event_dispatch` takes it.
    events: EventStream,
    // Addresses whose session ended since `take_ended`: their game connections are closed after the step.
    ended: Vec<SocketAddr>,
    // Connections in PreAuth (ADR 0052): they hold a slot and a session, but stay out of `clients` until accepted, so
    // nothing that walks the players reaches them.
    pending: HashMap<SocketAddr, PendingAuth>,
    // The auth sites of `[auth] providers` (ADR 0055).
    auth_providers: Vec<crate::web_auth::Provider>,
    // Every connection's reliable lane counters since the last `take_lane_stats`, gathered on the reliable tick.
    lane_stats: LaneStats,
}

impl Roster {
    /// The world's own step, once per tick: due pickups come back, crossings and waypoints are told, objects move, timed
    /// actor animations end, the streaming follows all of it and spawn grants held for their floor go out; static pickup
    /// latches clear for players who left; a running clock is resynced to everyone every `CLOCK_RESYNC_INTERVAL`.
    pub(crate) fn step_world(&mut self, clock: &ClockPolicy) -> Vec<Send> {
        self.reactivate_due_pickups();
        self.update_all_crossings();
        self.tell_waypoints();
        self.advance_objects();
        self.expire_actor_anims();
        self.effects.expire(self.now);
        let mut sends = self.reconcile_streaming();
        sends.extend(self.release_spawn_grants());
        self.clear_static_latches();
        // The client runs its clock locally between resyncs, so a resync only corrects drift (hitches, the pause menu).
        let now = self.now;
        if clock.is_advancing() && now.duration_since(self.last_clock_resync) >= CLOCK_RESYNC_INTERVAL {
            self.last_clock_resync = now;
            let (h, m) = clock.current(now, self.unix_now());
            sends.extend(self.run_clock_all(h, m, clock.minute_ms(), /* critical */ false));
        }
        sends
    }
}

impl Roster {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            now,
            wall: (now, 0),
            last_clock_resync: now,
            clients: Clients::default(),
            pending: HashMap::new(),
            auth_providers: Vec::new(),
            lane_stats: LaneStats::default(),
            slot_used: [false; MAX_PLAYERS],
            max_players: MAX_PLAYERS,
            max_connections_per_ip: MAX_CONNECTIONS_PER_IP,
            limit_local: false,
            stream_batch: StreamBatch::default(),
            password: None,
            next_token: 1,
            pickups: Vec::new(),
            next_pickup_id: 1,
            vehicles: Vec::new(),
            next_vehicle_id: 1,
            vehicle_poses: HashMap::new(),
            static_inside: HashMap::new(),
            vehicle_jacking: true,
            player_list_scope: PlayerListScope::default(),
            driveby_intervals: [DRIVEBY_ON_FOOT; DRIVEBY_WEAPON_COUNT],
            garage_doors: 0,
            weapon_properties: WeaponPropertyTable::default(),
            weapon_properties_rev: 0,
            weapon_properties_history: VecDeque::new(),
            damage_multipliers: DamageMultiplierTable::default(),
            disallowed_weapons: 0,
            ui_theme: UiTheme::default(),
            hud_root: HudState::default(),
            input_actions: Vec::new(),
            next_input_action: 1,
            platform_keys: DEFAULT_PLATFORM_KEYS,
            rc_range: RC_DEFAULT_RANGE,
            world_elements: WorldElements::new(),
            objects: Objects::default(),
            actors: Actors::default(),
            effects: Effects::default(),
            strict_checks: !cfg!(test),
            colshapes: Colshapes::new(),
            teams: BTreeMap::new(),
            next_team_id: 1,
            damage_rev: 0,
            next_dialog_id: 1,
            next_menu_id: 1,
            next_offer_id: 1,
            client_resources: Vec::new(),
            resource_models: Vec::new(),
            next_view_id: 1,
            events: EventStream::default(),
            ended: Vec::new(),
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
        let lanes = self
            .clients
            .values_mut()
            .chain(self.pending.values_mut().map(|p| &mut p.client));
        for c in lanes {
            c.reliable.seal();
        }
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
        let key = crate::text::name_key(name);
        let names = self
            .clients
            .iter()
            .map(|(&a, c)| (a, &c.player.name))
            .chain(self.pending.iter().map(|(&a, p)| (a, &p.client.player.name)));
        names.into_iter().any(|(a, held)| {
            a != addr && {
                let end = held.iter().position(|&b| b == 0).unwrap_or(NAME_LEN);
                crate::text::name_key(&String::from_utf8_lossy(&held[..end])) == key
            }
        })
    }

    /// Whether no slot is free.
    pub(crate) fn is_full(&self) -> bool {
        self.slot_used[..self.max_players].iter().all(|&used| used)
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

    /// Whether `ip` holds as many connections as one address may. Loopback is exempt (bots and local clients share it)
    /// unless the local connections are limited.
    pub(crate) fn ip_at_limit(&self, ip: IpAddr) -> bool {
        let held = self
            .clients
            .keys()
            .chain(self.pending.keys())
            .filter(|a| a.ip() == ip)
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

    /// Keeps the binding of the game connection that registered `addr`, a player or one still in PreAuth.
    pub(crate) fn set_binding(&mut self, addr: SocketAddr, binding: [u8; crate::protocol::BINDING_LEN]) {
        if let Some(c) = self.clients.get_mut(&addr) {
            c.conn.binding = binding;
        } else if let Some(p) = self.pending.get_mut(&addr) {
            p.client.conn.binding = binding;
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

    /// Every player as the voice plane reads it.
    pub(crate) fn voice_players(&self) -> Vec<crate::voice::plane::VoicePlayer> {
        self.clients
            .iter()
            .map(|(&addr, c)| {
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
            })
            .collect()
    }

    /// The player id of the connection at `addr`.
    pub(crate) fn id_at(&self, addr: SocketAddr) -> Option<u32> {
        self.clients.get(&addr).map(|c| c.player.id)
    }

    /// Whether `addr` already holds a slot, as a player or waiting for the auth resource.
    pub(crate) fn is_registered(&self, addr: SocketAddr) -> bool {
        self.clients.contains_key(&addr) || self.pending.contains_key(&addr)
    }

    /// Registers the game connection of `addr`, which holds no slot yet, and returns (id, skin, variant, token). None when
    /// full or without OS randomness for the secret.
    pub(crate) fn register(&mut self, addr: SocketAddr, name: [u8; NAME_LEN]) -> Option<(u32, u32, u16, u32)> {
        debug_assert!(!self.is_registered(addr), "{addr} already holds a slot");
        let (id, token, secret) = self.reserve_slot()?;
        let client = self.new_client(id, token, secret, name);
        let (skin, variant) = (client.player.skin, client.player.variant);
        self.clients.insert(addr, client);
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
    fn new_client(&self, id: u32, token: u32, secret: u64, name: [u8; NAME_LEN]) -> Client {
        let skin = skin_for(id as usize);
        let variant = variant_for(id as usize);
        Client {
            conn: Connection {
                secret,
                token,
                last_seen: self.now,
                keepalive: None,
                credential: None,
                binding: [0; crate::protocol::BINDING_LEN],
            },
            player: PlayerState {
                id,
                skin,
                variant,
                name,
                last_pos: [0.0; 3],
                strict_checks: self.strict_checks,
                mover: MoveCheck::new([0.0; 3], self.now),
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
                death_fence: None,
                carrier_scan: None,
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
                fire_edge_at: None,
                ignite_sent: false,
                last_sync_seq: None,
                last_stealth_kill: None,
                stealth_pending: None,
                last_damage_seq: 0,
                vehicle_seqs: HashMap::new(),
                vehicle_params: HashMap::new(),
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
                streamed: HashSet::new(),
                streamed_vehicles: HashSet::new(),
                streamed_players: PlayerSet::default(),
                owed_stream_outs: PlayerSet::default(),
                listed_players: PlayerSet::default(),
                owed_unlists: PlayerSet::default(),
                owed_list_rows: PlayerSet::default(),
                color: None,
                owed_occupied_hides: Vec::new(),
                owed_respawns: HashSet::new(),
                owed_nametags: PlayerSet::default(),
                owed_chat_bubbles: PlayerSet::default(),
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
                frozen_by_mode: false,
                camera: Camera::Own,
                camera_move: None,
                edit: None,
                studio: None,
                freeze_anchor: [0.0; 3],
                team: None,
                damage_group: NO_DAMAGE_GROUP,
                special_action: SPECIAL_ACTION_NONE,
                special_rev: 0,
                special_sent: false,
                gravity: DEFAULT_GRAVITY,
                gravity_live: DEFAULT_GRAVITY,
                physics_rev: 0,
                physics_echo: 0,
                physics_pending: VecDeque::new(),
                ground_warp_event: None,
                drunk_level: 0,
                stamina: MAX_PLAYER_STAT,
                lung_capacity: MAX_PLAYER_STAT,
                world_bounds: None,
                anim: None,                         // nothing playing on a fresh connect
                weapons: [None; WEAPON_SLOT_COUNT], // fresh connect is weaponless (the spawn baseline)
                armed_weapon: 0,
                weapon_rev: 0,
                surfaced_armed: 0,
                fire_floor: None,
            },
            // Fresh reliable endpoint per connection: event_id starts at 1, so reconnect/id-reuse
            // needs no per-event generation tag (the connection's lifetime isolates it, ADR 0007).
            reliable: ReliableEndpoint::new(self.now),
            flood: FloodGuard::new(self.now),
            actions_down: HashSet::new(),
            dialog: None,
            modal_table: None,
            modal_form: None,
            passive_table: None,
            menu: None,
            offer: None,
            waypoint: None,
            waypoint_told: None,
            shown_elements: Shown::default(),
            shown_objects: HashMap::new(),
            shown_actors: HashMap::new(),
            shown_effects: HashSet::new(),
            held_spawn_grant: None,
            hud: HudState::default(),
            view: None,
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

    /// Removes clients idle longer than CLIENT_TIMEOUT, freeing their ids for reuse. Returns each departed
    /// (addr, id, token) so the leave announcement carries the right generation.
    pub(crate) fn prune(&mut self) -> Vec<(SocketAddr, u32, u32)> {
        let now = self.now;
        self.remove_where(DisconnectReason::Timeout, |c| {
            now.duration_since(c.conn.last_seen) > CLIENT_TIMEOUT
        })
    }

    /// Removes connections whose reliable lane is stuck: the critical stream hit the hard cap or the oldest event is unacked
    /// past the limit. A dead link that CLIENT_TIMEOUT alone wouldn't catch because other packets keep refreshing liveness.
    /// Returns the departed (addr, id, token) like `prune`.
    pub(crate) fn prune_stuck_reliable(&mut self) -> Vec<(SocketAddr, u32, u32)> {
        let now = self.now;
        self.remove_where(DisconnectReason::Overflow, |c| {
            c.reliable.is_overflowed() || c.reliable.is_stalled(now)
        })
    }

    /// Removes every client matching `pred` through the single seam (`remove_client`), so a bulk removal shares the
    /// EXACT same removal+cleanup path as bye/kick rather than a parallel `retain` + separate cleanup
    /// loop. Collects the addresses first (the predicate borrows `&Client` immutably), then removes each.
    fn remove_where(
        &mut self,
        reason: DisconnectReason,
        pred: impl Fn(&Client) -> bool,
    ) -> Vec<(SocketAddr, u32, u32)> {
        let matched: Vec<SocketAddr> = self
            .clients
            .iter()
            .filter(|(_, c)| pred(c))
            .map(|(&addr, _)| addr)
            .collect();
        matched
            .into_iter()
            .filter_map(|addr| self.remove_client(addr, reason).map(|(id, token)| (addr, id, token)))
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
                    weapon: ctx.weapon,
                    body_part: ctx.body_part,
                }),
            );
        }
        let c = self.clients.remove(&addr)?;
        self.ended.push(addr);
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
        self.actors.forget_player(id);
        self.effects.forget(Attach::Player(id));
        for c in self.clients.values_mut() {
            c.player.streamed_players.remove(id);
            c.player.owed_stream_outs.remove(id);
            for batch in &mut c.player.owed_occupied_hides {
                batch.players.retain(|&player| player != id);
            }
            c.player.owed_nametags.remove(id);
            c.player.owed_chat_bubbles.remove(id);
            c.player.owed_list_rows.remove(id);
            c.player.nametag.forget_viewer(id);
            if c.player.listed_players.contains(id) {
                c.player.listed_players.remove(id);
                c.player.owed_unlists.insert(id);
            }
        }
        // A departed player's seat is free again; no occupancy broadcast — the PlayerLeave every
        // client receives retires the occupant itself.
        for v in &mut self.vehicles {
            for seat in v.occupants.iter_mut().filter(|s| **s == Some(id)) {
                *seat = None;
            }
            if v.remote == Some(id) {
                v.remote = None;
            }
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
        self.clients
            .iter()
            .filter(|(_, c)| c.player.streamed_players.contains(subject_id))
            .map(|(&addr, _)| addr)
            .collect()
    }

    /// Every registered address (broadcast recipients, e.g. chat).
    pub(crate) fn all(&self) -> Vec<SocketAddr> {
        self.clients.keys().copied().collect()
    }

    /// One `ServerKeepalive` per connection with a fresh nonce and its round trip; only the newest nonce is answerable.
    pub(crate) fn keepalives(&mut self) -> Vec<Send> {
        let now = self.now;
        let mut out = self.pending_keepalives();
        out.extend(self.clients.iter_mut().map(|(&addr, c)| {
            // Without the OS generator this second goes unmeasured: a guessable nonce lets a pong come early.
            let nonce = getrandom::u32().ok();
            c.conn.keepalive = nonce.map(|n| (n, now));
            let rtt_ms = c.reliable.rtt().map_or(KEEPALIVE_NO_RTT, |rtt| {
                u16::try_from(rtt.as_millis()).map_or(KEEPALIVE_NO_RTT - 1, |ms| ms.min(KEEPALIVE_NO_RTT - 1))
            });
            Send::one(
                addr,
                Outbound::ServerKeepalive {
                    nonce: nonce.unwrap_or(0),
                    rtt_ms,
                },
            )
        }));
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
        let mut seats: HashMap<u32, u8> = HashMap::new();
        for v in &self.vehicles {
            for (seat, occupant) in v.occupants.iter().enumerate() {
                if let Some(id) = *occupant {
                    seats.insert(id, seat as u8);
                }
            }
        }
        let mut changes = PlayerChanges::default();
        for c in self.clients.values_mut() {
            let p = &mut c.player;
            let state = p.life_state(seats.get(&p.id).copied());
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

    fn player_inactive(&self, id: u32) -> bool {
        self.clients.by_id(id).is_some_and(|c| c.player.inactive())
    }

    // The vehicle's driver has its game paused or is frozen; false without a driver.
    // The world bounds of the vehicle's driver: they hold the vehicle whoever syncs it.
    fn driver_bounds(&self, vehicle_id: u32) -> Option<([f32; 2], [f32; 2])> {
        let driver = self.vehicle(vehicle_id)?.occupants[0]?;
        self.clients.by_id(driver)?.player.world_bounds
    }

    fn driver_inactive(&self, vehicle_id: u32) -> bool {
        self.vehicle(vehicle_id)
            .and_then(|v| v.occupants[0])
            .is_some_and(|d| self.player_inactive(d))
    }

    // player id -> generation token, for occupancy events that name another player.
    pub(crate) fn player_token(&self, id: u32) -> Option<u32> {
        self.clients.by_id(id).map(|c| c.conn.token)
    }

    fn player_tokens(&self) -> HashMap<u32, u32> {
        self.clients.values().map(|c| (c.player.id, c.conn.token)).collect()
    }

    pub(crate) fn addr_of(&self, player_id: u32) -> Option<SocketAddr> {
        self.clients.entry_by_id(player_id).map(|(&addr, _)| addr)
    }

    pub(crate) fn player_exists(&self, id: u32) -> bool {
        self.clients.by_id(id).is_some()
    }

    /// Resends every connection's reliable tx events whose age has reached the RTO, those in PreAuth too. The caller
    /// drives this from a periodic tick; the tick interval is only the wakeup granularity (age gates resends).
    pub(crate) fn reliable_resends(&mut self) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        let sessions = self
            .clients
            .iter_mut()
            .map(|(&addr, c)| (addr, c))
            .chain(self.pending.iter_mut().map(|(&addr, p)| (addr, &mut p.client)));
        for (addr, c) in sessions {
            c.reliable.drain_stats(&mut self.lane_stats);
            for pkt in c.reliable.due_resends(now, Some(c.conn.last_seen)) {
                out.push(Send::one(addr, pkt));
            }
        }
        self.lane_stats.resends += out.len() as u64;
        out
    }

    /// The reliable lane counters since the previous call, those the endpoints gathered after the last reliable tick
    /// included.
    pub(crate) fn take_lane_stats(&mut self) -> LaneStats {
        let lanes = self
            .clients
            .values_mut()
            .chain(self.pending.values_mut().map(|p| &mut p.client));
        for c in lanes {
            c.reliable.drain_stats(&mut self.lane_stats);
        }
        std::mem::take(&mut self.lane_stats)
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
            gang_zones: primitives.gang_zones,
            building_removals: primitives.building_removals,
            sea_levels: primitives.sea_levels,
            checkpoints: primitives.checkpoints,
            colshapes: self.colshapes.len(),
            teams: self.teams.len(),
            resources: Default::default(),
        }
    }

    // The session of a player or of a connection in PreAuth at `addr`: its connection, lane, view and limits. Only the
    // packets PreAuth admits reach a pending one (session::inbound).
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
