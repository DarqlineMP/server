//! World elements: 3D labels, map blips, objective markers, world markers, gang zones, removals of the game's buildings,
//! sea levels, gravities, world properties, flight ceilings, game speeds, traffic lights, per-player checkpoints and the colshapes a client is shown. The server owns them; a client gets what is visible to it and draws or applies
//! that. See docs/protocol/world.md §Label3D.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use tracing::warn;

use crate::colshapes::ShownColshape;
use crate::entrances::Entrances;
use crate::footprints::{Footprint, Footprints, Kind};
use crate::game_clock::GameSpeed;
use crate::grid::Placed;
use crate::id_hash::{IdMap, IdSet};
use crate::player_set::PlayerSet;
use crate::protocol::pos_in_world;
use crate::protocol::{
    ATTACH_NONE, ATTACH_PLAYER, ATTACH_VEHICLE, BLIP_PULSE, BLIP_SHORT_RANGE, BUILDING_ANY_MODEL, CHECKPOINT_AIR,
    CHECKPOINT_AIR_FINISH, COLSHAPE_PART_POINTS, Ceilings, DEFAULT_GRAVITY, GAME_SPEED, LABEL_TEXT_LEN,
    MARKER_TEXT_LEN, Outbound, TrafficLights, WORLD_MARKER_CORONA, WORLD_MARKER_CYLINDER,
};
use crate::reliable::{ReliableEndpoint, bundles_for};
use crate::send::Send;
use crate::traffic_lights::{TrafficLightsView, phase_ms, runs_on_phase, stopped_at, view_at};
use crate::world_scope::WorldScope;

/// Elements of one family alive at once: an upper bound on what every reconcile walks.
pub(crate) const MAX_ELEMENTS: usize = 4096;
/// Removals of the game's buildings alive at once (ADR 0071).
pub(crate) const MAX_BUILDING_REMOVALS: usize = 1024;
/// Sea levels alive at once (ADR 0072): far more than world scopes a gamemode floods.
pub(crate) const MAX_SEA_LEVELS: usize = 256;
// How late a frame its client sent under a sea level, world gravity, world properties or ceilings may come after the ack of the next: a client
// applies one at its next frame, and frames do not wait on one another.
const FRAME_LATENESS: Duration = Duration::from_secs(1);
// Sea levels sent to one client and not yet replaced for every check. At the bound the next waits until its client
// confirms one: it applies only the latest level anyway, so skipped ones change nothing.
const MAX_UNSETTLED_SEAS: usize = 32;
/// World gravities alive at once (ADR 0093), as many as sea levels.
pub(crate) const MAX_WORLD_GRAVITIES: usize = 256;
/// Sets of world properties alive at once (ADR 0137), as many as gravities.
pub(crate) const MAX_WORLD_PROPERTIES: usize = 256;
/// Settings of traffic lights alive at once (ADR 0142), as many as gravities.
pub(crate) const MAX_TRAFFIC_LIGHTS: usize = 256;
/// Sets of flight ceilings alive at once (ADR 0138), as many as gravities.
pub(crate) const MAX_WORLD_CEILINGS: usize = 256;
/// World game speeds alive at once (ADR 0139), as many as gravities.
pub(crate) const MAX_WORLD_GAME_SPEEDS: usize = 256;
// World gravities, sets of world properties or of ceilings sent to one client whose ack is not a frame window old. At the bound the
// next waits: the client applies only the latest anyway.
const MAX_UNSETTLED: usize = 32;
/// Checkpoints of one player, well within what a client draws.
pub(crate) const MAX_CHECKPOINTS_PER_PLAYER: usize = 16;
// Shown to one player at once, nearest first: what a client draws and its map stays readable with.
const MAX_SHOWN_LABELS: usize = 256;
const MAX_SHOWN_BLIPS: usize = 100;
const MAX_SHOWN_MARKERS: usize = 32;
const MARKER_SHOWN_FAVOR: f32 = 0.64;
// A client draws world markers other than coronas in the game's 32 marker slots, which its checkpoints and the arrow
// over a vehicle share; coronas cost no slot. See docs/protocol/world.md §WorldMarker.
const MAX_SHOWN_WORLD_MARKERS: usize = 12;
const MAX_SHOWN_CORONAS: usize = 32;
const MAX_SHOWN_GANG_ZONES: usize = 1024;
const MAX_SHOWN_COLSHAPES: usize = 256;
// Queue room colshape shows leave free: a polygon takes up to two packets of a kilobyte, and 256 of them must not hold
// up the chat line behind them.
const COLSHAPE_QUEUE_RESERVE: usize = 32;
const MAX_SHOWN_BUILDING_REMOVALS: usize = 1024;
// A ground checkpoint is a cylinder at least this tall each way: a jump or a ramp does not leave it.
const CHECKPOINT_MIN_HALF_HEIGHT: f32 = 5.0;
// A blip on an entity not shown to its viewer stands at this position, so it moves only this often and this far.
const BLIP_REFRESH_INTERVAL: Duration = Duration::from_secs(1);
const BLIP_REFRESH_DISTANCE: f32 = 5.0;
// A shown blip with a draw distance stays until this much farther, so a viewer on the edge does not toggle it.
const BLIP_DRAW_HYSTERESIS: f32 = 10.0;

/// What a label or blip follows. Its scope is then the entity's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Attach {
    #[default]
    None,
    Player(u32),
    Vehicle(u32),
}

impl Attach {
    pub(crate) fn wire(self) -> (u8, u32) {
        match self {
            Attach::None => (ATTACH_NONE, 0),
            Attach::Player(id) => (ATTACH_PLAYER, id),
            Attach::Vehicle(id) => (ATTACH_VEHICLE, id),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LabelSpec {
    pub text: [u8; LABEL_TEXT_LEN],
    pub color: u32,
    pub pos: [f32; 3], // the offset when attached
    pub draw_distance: f32,
    pub attach: Attach,
    pub viewer: Option<u32>, // None = everyone
    pub scope: WorldScope,
}

#[derive(Debug, Clone, Copy)]
pub struct BlipSpec {
    pub sprite: u8,
    pub color: u32,
    pub pos: [f32; 3],
    pub attach: Attach,
    pub viewer: Option<u32>,
    pub scope: WorldScope,
    pub size: f32,
    pub pulse: bool,
    pub short_range: bool,
    pub draw_distance: Option<f32>, // None = any distance
}

impl BlipSpec {
    fn flags(&self) -> u8 {
        (if self.pulse { BLIP_PULSE } else { 0 }) | (if self.short_range { BLIP_SHORT_RANGE } else { 0 })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MarkerSpec {
    pub icon: u8,
    pub color: u32,
    pub text: [u8; MARKER_TEXT_LEN],
    pub pos: [f32; 3],
    pub attach: Attach,
    pub viewer: Option<u32>,
    pub scope: WorldScope,
}

/// A world marker: `kind` is a `WORLD_MARKER_*`, a ring faces `target`.
#[derive(Debug, Clone, Copy)]
pub struct WorldMarkerSpec {
    pub kind: u8,
    pub pos: [f32; 3],
    pub size: f32,
    pub color: u32,
    pub alpha: u8,
    pub target: [f32; 3],
    pub viewer: Option<u32>, // None = everyone in scope
    pub scope: WorldScope,
}

impl WorldMarkerSpec {
    // A cylinder is a tube `size` wide and tall from its base, the rest are spheres of radius `size`.
    fn contains(&self, pos: [f32; 3]) -> bool {
        let d = [pos[0] - self.pos[0], pos[1] - self.pos[1], pos[2] - self.pos[2]];
        let horizontal = d[0] * d[0] + d[1] * d[1];
        let r2 = self.size * self.size;
        if self.kind == WORLD_MARKER_CYLINDER {
            return horizontal <= r2 && (0.0..=self.size).contains(&d[2]);
        }
        horizontal + d[2] * d[2] <= r2
    }

    fn concerns(&self, player: u32) -> bool {
        self.viewer.is_none_or(|v| v == player)
    }
}

/// Who a gang zone or a pickup is shown to: everyone but `except`, or nobody but `except`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerVisibility {
    pub everyone: bool,
    pub except: Vec<u32>,
}

impl PlayerVisibility {
    /// Shown to everyone or to nobody, with no per-player choice.
    pub(crate) fn all(visible: bool) -> Self {
        Self {
            everyone: visible,
            except: Vec::new(),
        }
    }

    pub(crate) fn shows(&self, player: u32) -> bool {
        self.everyone != self.except.contains(&player)
    }

    pub(crate) fn set_for(&mut self, player: u32, visible: bool) {
        self.except.retain(|&p| p != player);
        if visible != self.everyone {
            self.except.push(player);
        }
    }

    /// Drops the choice made for a departed player: its id will name another one.
    pub(crate) fn forget(&mut self, player: u32) {
        self.except.retain(|&p| p != player);
    }
}

#[derive(Debug, Clone)]
pub struct GangZoneSpec {
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub color: u32,
    pub alpha: u8,
    pub flash_color: Option<u32>,
    pub scope: WorldScope,
}

/// A removal of the game's buildings: those of `model` (any model when None) whose origin lies within `radius` of
/// `pos`, for the players in `scope`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuildingRemovalSpec {
    pub model: Option<u16>,
    pub pos: [f32; 3],
    pub radius: f32,
    pub scope: WorldScope,
}

#[derive(Debug, Clone, Copy)]
pub struct CheckpointSpec {
    pub player: u32,
    pub kind: u8,
    pub pos: [f32; 3],
    pub next: [f32; 3],
    pub radius: f32,
    pub color: u32,
    pub scope: WorldScope,
}

// `rev` counts the changes: a viewer holding an older one gets the element again.
struct Label {
    id: u32,
    spec: LabelSpec,
    rev: u32,
}

impl Label {
    // Its own point, or its entity's with its offset; None while the entity has no place.
    fn place(&self, entities: &Entities) -> Option<([f32; 3], WorldScope)> {
        let (pos, scope) = entities.place(self.spec.attach, self.spec.pos, self.spec.scope)?;
        let at = match self.spec.attach {
            Attach::None => pos,
            _ => [0, 1, 2].map(|i| pos[i] + self.spec.pos[i]),
        };
        Some((at, scope))
    }
}

struct Blip {
    id: u32,
    spec: BlipSpec,
    rev: u32,
    refreshed: Instant,
}

struct Marker {
    id: u32,
    spec: MarkerSpec,
    rev: u32,
    // The revision of its last edit: a later one only carries a position.
    edited_rev: u32,
    refreshed: Instant,
}

// `inside` holds the players its events have said are inside.
struct WorldMarker {
    id: u32,
    spec: WorldMarkerSpec,
    rev: u32,
    inside: PlayerSet,
}

struct GangZone {
    id: u32,
    spec: GangZoneSpec,
    visibility: PlayerVisibility,
    rev: u32,
}

impl GangZone {
    fn dist2_to(&self, pos: [f32; 3]) -> f32 {
        let center = [
            (self.spec.min[0] + self.spec.max[0]) / 2.0,
            (self.spec.min[1] + self.spec.max[1]) / 2.0,
        ];
        (pos[0] - center[0]).powi(2) + (pos[1] - center[1]).powi(2)
    }
}

// Never edited: a removal is created and destroyed whole, so its revision stays 1.
struct BuildingRemoval {
    id: u32,
    spec: BuildingRemovalSpec,
}

// A sea level set for a scope; the latest one set for a scope is its sea.
struct SeaLevel {
    id: u32,
    level: f32,
    scope: WorldScope,
}

// The values of one kind that resources set for world scopes by calls (ADR 0092), oldest first: the latest one set for a
// scope applies there.
struct ScopeValues<T> {
    set: Vec<ScopeValue<T>>,
}

struct ScopeValue<T> {
    id: u32,
    value: T,
    scope: WorldScope,
}

impl<T: Copy> ScopeValues<T> {
    fn remove(&mut self, id: u32) -> bool {
        let before = self.set.len();
        self.set.retain(|v| v.id != id);
        self.set.len() != before
    }

    // Gives `id` a new value, as the latest set for its scope; false if there is none.
    fn replace(&mut self, id: u32, value: T) -> bool {
        let Some(i) = self.set.iter().position(|v| v.id == id) else {
            return false;
        };
        let held = self.set.remove(i);
        self.set.push(ScopeValue { value, ..held });
        true
    }

    fn scope_of(&self, id: u32) -> Option<WorldScope> {
        self.set.iter().find(|v| v.id == id).map(|v| v.scope)
    }

    fn of(&self, scope: WorldScope) -> Option<T> {
        self.set.iter().rev().find(|v| v.scope == scope).map(|v| v.value)
    }
}

struct Checkpoint {
    id: u32,
    spec: CheckpointSpec,
    rev: u32,
    inside: bool,
}

impl Checkpoint {
    fn contains(&self, pos: [f32; 3]) -> bool {
        let c = &self.spec;
        let d = [pos[0] - c.pos[0], pos[1] - c.pos[1], pos[2] - c.pos[2]];
        let horizontal = d[0] * d[0] + d[1] * d[1];
        if matches!(c.kind, CHECKPOINT_AIR | CHECKPOINT_AIR_FINISH) {
            return horizontal + d[2] * d[2] <= c.radius * c.radius;
        }
        horizontal <= c.radius * c.radius && d[2].abs() <= c.radius.max(CHECKPOINT_MIN_HALF_HEIGHT)
    }
}

/// A player crossed the bounds of its checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CheckpointCrossing {
    pub player: u32,
    pub checkpoint: u32,
    pub entered: bool,
}

/// A player crossed the bounds of a world marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WorldMarkerCrossing {
    pub player: u32,
    pub marker: u32,
    pub entered: bool,
}

/// Where things a label or blip may follow are now.
#[derive(Default)]
pub(crate) struct Entities {
    pub players: IdMap<u32, ([f32; 3], WorldScope)>,
    pub vehicles: IdMap<u32, ([f32; 3], WorldScope)>,
    // Players past their connect spawn: before it a player has no position to mark and sees no player's.
    pub spawned_players: PlayerSet,
}

impl Entities {
    fn place(&self, attach: Attach, pos: [f32; 3], scope: WorldScope) -> Option<([f32; 3], WorldScope)> {
        match attach {
            Attach::None => Some((pos, scope)),
            Attach::Player(id) => self.players.get(&id).copied(),
            Attach::Vehicle(id) => self.vehicles.get(&id).copied(),
        }
    }
}

/// One player, as what it sees depends on it.
#[derive(Clone, Copy)]
pub(crate) struct Viewer<'a> {
    pub id: u32,
    pub pos: [f32; 3],
    pub scope: WorldScope,
    pub streamed_players: &'a PlayerSet,
    pub streamed_vehicles: &'a IdSet<u32>,
    /// A new world gravity waits: the body that follows it could not take its `SetGravity` now.
    pub world_gravity_held: bool,
}

impl Viewer<'_> {
    // A player does not get a label or blip on itself: it would sit on the camera.
    fn may_see(&self, attach: Attach, viewer: Option<u32>) -> bool {
        attach != Attach::Player(self.id) && viewer.is_none_or(|v| v == self.id)
    }

    // A label carries only its offset: the client places it on the entity it was streamed.
    fn can_place(&self, attach: Attach) -> bool {
        match attach {
            Attach::None => true,
            Attach::Player(id) => self.streamed_players.contains(id),
            Attach::Vehicle(id) => self.streamed_vehicles.contains(&id),
        }
    }
}

/// The primitives shown to one player, id -> the revision it has. Mutated only on a successful reliable enqueue and
/// dropped with the player, like the pickup stream.
#[derive(Default)]
pub(crate) struct Shown {
    labels: HashMap<u32, u32>,
    blips: HashMap<u32, u32>,
    markers: HashMap<u32, u32>,
    world_markers: HashMap<u32, u32>,
    gang_zones: HashMap<u32, u32>,
    building_removals: HashMap<u32, u32>,
    checkpoints: HashMap<u32, u32>,
    colshapes: HashMap<u32, u32>,
    // The sea level its client has applied for sure, None for the game's own: what a new connection starts with.
    sea_applied: Option<f32>,
    // The sea levels sent since, oldest first, which it may have applied.
    seas_sent: Vec<SentSea>,
    // The world gravity its client runs, None for the game's own.
    gravity: Delivery<Option<f32>>,
    // The world properties its client runs (`WORLD_PROPERTY_*` bits).
    properties: Delivery<u8>,
    // The flight ceilings its client runs.
    ceilings: Delivery<Ceilings>,
    // The world game speed its client runs at; None is the game's own.
    game_speed: Delivery<Option<f32>>,
    // The traffic lights sent to its client last; None while they are owed: before the first, and once the queue had no
    // room to tell the phase again.
    traffic_lights: Option<TrafficLights>,
    // A zone or form was marked stale since the last reconcile, which sends it again.
    resend: bool,
}

// A value of its world scope as one client runs it: the one it has applied for sure, and those sent since, oldest
// first, any of which its frames may show.
#[derive(Default)]
struct Delivery<T> {
    applied: T,
    sent: Vec<Sent<T>>,
}

struct Sent<T> {
    value: T,
    event_id: u32,
    acked: Option<Instant>,
}

impl<T> Sent<T> {
    // Whether every frame its client sent before it applied this value has come by `now`.
    fn replaces_earlier(&self, now: Instant) -> bool {
        self.acked
            .is_some_and(|t| now.saturating_duration_since(t) >= FRAME_LATENESS)
    }
}

impl<T: Copy + PartialEq> Delivery<T> {
    // What a frame the server takes at `now` may have been sent under: the last value whose ack is a frame window old,
    // then each sent since. A change the server has not sent yet is not among them.
    fn known(&self, now: Instant) -> impl Iterator<Item = T> + '_ {
        let (applied, sent) = match self.sent.iter().rposition(|s| s.replaces_earlier(now)) {
            Some(i) => (None, &self.sent[i..]),
            None => (Some(self.applied), &self.sent[..]),
        };
        applied.into_iter().chain(sent.iter().map(|s| s.value))
    }

    fn note_acks(&mut self, acked: impl Fn(u32) -> bool, now: Instant) {
        for s in self.sent.iter_mut().filter(|s| s.acked.is_none()) {
            if acked(s.event_id) {
                s.acked = Some(now);
            }
        }
        self.settle(now);
    }

    // Forgets the values a later one replaced for every frame.
    fn settle(&mut self, now: Instant) {
        if let Some(i) = self.sent.iter().rposition(|s| s.replaces_earlier(now)) {
            self.applied = self.sent[i].value;
            self.sent.drain(..=i);
        }
    }

    // The value sent last, or the one applied.
    fn latest(&self) -> T {
        self.sent.last().map_or(self.applied, |s| s.value)
    }

    // Whether its client runs `value` for sure and waits for no other.
    fn settled_with(&self, value: T) -> bool {
        self.sent.is_empty() && self.applied == value
    }

    // Whether `value` is to be sent now.
    fn wants(&self, value: T) -> bool {
        self.latest() != value && self.sent.len() < MAX_UNSETTLED
    }

    fn note_sent(&mut self, value: T, event_id: u32) {
        self.sent.push(Sent {
            value,
            event_id,
            acked: None,
        });
    }
}

struct SentSea {
    level: Option<f32>,
    // No other level shares it: each level starts a bundle.
    event_id: u32,
    acked: Option<Instant>,
    // Its client's `WaterApplied` named it.
    applied: bool,
}

impl SentSea {
    // Whether what its client sent before it applied this level has come by `now`, for a check of `witness`.
    fn replaces_earlier(&self, witness: SeaWitness, now: Instant) -> bool {
        match witness {
            SeaWitness::Frame => self
                .acked
                .is_some_and(|t| now.saturating_duration_since(t) >= FRAME_LATENESS),
            SeaWitness::Report => self.applied,
        }
    }
}

/// What a client sent that a check is about, which tells the sea levels it may have been sent under.
#[derive(Clone, Copy)]
pub(crate) enum SeaWitness {
    /// A frame: unordered, and never sent after the next applied level's ack by more than `FRAME_LATENESS`.
    Frame,
    /// A report on the ordered lane: the client's `WaterApplied` of a level comes after every report it sent before,
    /// however long the lane holds them. A client that never confirms keeps the earlier levels for its own reports.
    Report,
}

impl Shown {
    /// The sea levels what the client sent and the server takes at `now` may have been sent under, None for the game's
    /// own: the last level that replaced the earlier ones for `witness`, then each sent since. A level reaches the
    /// client only once sent, so a change the server has not sent yet is not among them.
    pub(crate) fn sea_levels(&self, witness: SeaWitness, now: Instant) -> impl Iterator<Item = Option<f32>> + '_ {
        let replaced = |s: &SentSea| s.replaces_earlier(witness, now);
        let (applied, sent) = match self.seas_sent.iter().rposition(replaced) {
            Some(i) => (None, &self.seas_sent[i..]),
            None => (Some(self.sea_applied), &self.seas_sent[..]),
        };
        applied.into_iter().chain(sent.iter().map(|s| s.level))
    }

    /// Notes when the client acked each sea level sent to it; `acked` tells whether it acked an event.
    pub(crate) fn note_sea_acks(&mut self, acked: impl Fn(u32) -> bool, now: Instant) {
        for s in self.seas_sent.iter_mut().filter(|s| s.acked.is_none()) {
            if acked(s.event_id) {
                s.acked = Some(now);
            }
        }
        self.settle_seas(now);
    }

    /// Takes the client's word that it applied the level sent as event `level_event`, which replaces those sent before
    /// it for reports; false if no level waiting for that word was sent under that id.
    pub(crate) fn note_sea_applied(&mut self, level_event: u32, now: Instant) -> bool {
        let Some(s) = self
            .seas_sent
            .iter_mut()
            .find(|s| s.event_id == level_event && !s.applied)
        else {
            return false;
        };
        s.applied = true;
        self.settle_seas(now);
        true
    }

    fn note_sea_sent(&mut self, level: Option<f32>, event_id: u32) {
        self.seas_sent.push(SentSea {
            level,
            event_id,
            acked: None,
            applied: false,
        });
    }

    // Forgets the levels that every check has seen replaced.
    fn settle_seas(&mut self, now: Instant) {
        let last = |witness| {
            self.seas_sent
                .iter()
                .rposition(|s: &SentSea| s.replaces_earlier(witness, now))
        };
        if let (Some(frame), Some(report)) = (last(SeaWitness::Frame), last(SeaWitness::Report)) {
            let i = frame.min(report);
            self.sea_applied = self.seas_sent[i].level;
            self.seas_sent.drain(..=i);
        }
    }

    // The sea level sent last, or the one applied.
    fn sea_level(&self) -> Option<f32> {
        self.seas_sent.last().map_or(self.sea_applied, |s| s.level)
    }

    /// The world gravities a frame the server takes at `now` may have been sent under, None for the game's own.
    pub(crate) fn world_gravities(&self, now: Instant) -> impl Iterator<Item = Option<f32>> + '_ {
        self.gravity.known(now)
    }

    /// Every world property on in any set a frame the server takes at `now` may have been sent under.
    pub(crate) fn world_properties(&self, now: Instant) -> u8 {
        self.properties.known(now).fold(0, |all, p| all | p)
    }

    /// The highest aircraft ceiling a frame the server takes at `now` may have been sent under; None if it may have been
    /// sent under none.
    pub(crate) fn aircraft_ceiling(&self, now: Instant) -> Option<f32> {
        self.ceilings
            .known(now)
            .map(|c| c.aircraft)
            .reduce(|a, b| Some(a?.max(b?)))
            .flatten()
    }

    /// The game speeds a frame the server takes at `now` may have been sent under.
    pub(crate) fn game_speed(&self, now: Instant) -> GameSpeed {
        self.game_speed
            .known(now)
            .map(|s| GameSpeed::of(s.unwrap_or(GAME_SPEED)))
            .reduce(GameSpeed::with)
            .unwrap_or_default()
    }

    /// Notes when the client acked each world gravity, set of world properties and of ceilings sent to it; `acked` tells whether it
    /// acked an event.
    pub(crate) fn note_world_acks(&mut self, acked: impl Fn(u32) -> bool, now: Instant) {
        self.gravity.note_acks(&acked, now);
        self.properties.note_acks(&acked, now);
        self.ceilings.note_acks(&acked, now);
        self.game_speed.note_acks(&acked, now);
    }

    /// Whether its client has applied `sea`, `gravity`, `properties`, `ceilings` and `game_speed` for sure and waits for no other, and was
    /// sent `traffic_lights`: a later pass has nothing of them to send or to settle.
    pub(crate) fn settled_with(
        &self,
        sea: Option<f32>,
        gravity: Option<f32>,
        properties: u8,
        ceilings: Ceilings,
        game_speed: Option<f32>,
        traffic_lights: TrafficLights,
    ) -> bool {
        !self.resend
            && self.seas_sent.is_empty()
            && self.sea_applied.map(f32::to_bits) == sea.map(f32::to_bits)
            && self.gravity.settled_with(gravity)
            && self.properties.settled_with(properties)
            && self.ceilings.settled_with(ceilings)
            && self.game_speed.settled_with(game_speed)
            && self.traffic_lights == Some(traffic_lights)
    }

    /// The world gravity sent to its client last, or the one it applied; None for the game's own.
    pub(crate) fn world_gravity(&self) -> Option<f32> {
        self.gravity.latest()
    }

    pub(crate) fn has_colshape(&self, id: u32) -> bool {
        self.colshapes.contains_key(&id)
    }

    /// As `stale_gang_zone`, for a colshape's form.
    pub(crate) fn stale_colshape(&mut self, id: u32) {
        if let Some(rev) = self.colshapes.get_mut(&id) {
            *rev = 0;
            self.resend = true;
        }
    }

    pub(crate) fn has_gang_zone(&self, id: u32) -> bool {
        self.gang_zones.contains_key(&id)
    }

    /// The next reconcile shows the zone again if it is still to be shown, or hides it: whatever its copy holds goes
    /// away. A zone's revision starts at 1, so 0 is never current; one not shown stays not shown.
    pub(crate) fn stale_gang_zone(&mut self, id: u32) {
        if let Some(rev) = self.gang_zones.get_mut(&id) {
            *rev = 0;
            self.resend = true;
        }
    }
}

/// Every label, blip, gang zone, building removal, sea level, world gravity, set of world properties or ceilings and checkpoint. Ids are
/// monotonic and never reused.
pub(crate) struct WorldElements {
    labels: Vec<Label>,
    blips: Vec<Blip>,
    markers: Vec<Marker>,
    world_markers: Vec<WorldMarker>,
    gang_zones: Vec<GangZone>,
    building_removals: Vec<BuildingRemoval>,
    sea_levels: Vec<SeaLevel>,
    world_gravities: ScopeValues<f32>,
    world_properties: ScopeValues<u8>,
    world_ceilings: ScopeValues<Ceilings>,
    world_game_speeds: ScopeValues<f32>,
    traffic_lights: ScopeValues<TrafficLights>,
    // When the traffic light cycle began: with the server.
    traffic_cycle_start: Instant,
    checkpoints: Vec<Checkpoint>,
    /// The game's interior entrances: their markers are world markers no resource owns.
    pub(crate) entrances: Entrances,
    next_id: u32,
    crossings: Vec<CheckpointCrossing>,
    marker_crossings: Vec<WorldMarkerCrossing>,
}

/// How many of each primitive exist.
pub(crate) struct ElementCounts {
    pub(crate) labels: usize,
    pub(crate) blips: usize,
    pub(crate) markers: usize,
    pub(crate) world_markers: usize,
    pub(crate) gang_zones: usize,
    pub(crate) building_removals: usize,
    pub(crate) sea_levels: usize,
    pub(crate) world_gravities: usize,
    pub(crate) world_properties: usize,
    pub(crate) world_ceilings: usize,
    pub(crate) world_game_speeds: usize,
    pub(crate) traffic_lights: usize,
    pub(crate) checkpoints: usize,
}

impl WorldElements {
    pub(crate) fn counts(&self) -> ElementCounts {
        ElementCounts {
            labels: self.labels.len(),
            blips: self.blips.len(),
            markers: self.markers.len(),
            world_markers: self.world_markers.len(),
            gang_zones: self.gang_zones.len(),
            building_removals: self.building_removals.len(),
            sea_levels: self.sea_levels.len(),
            world_gravities: self.world_gravities.set.len(),
            world_properties: self.world_properties.set.len(),
            world_ceilings: self.world_ceilings.set.len(),
            world_game_speeds: self.world_game_speeds.set.len(),
            traffic_lights: self.traffic_lights.set.len(),
            checkpoints: self.checkpoints.len(),
        }
    }

    pub(crate) fn new(now: Instant) -> Self {
        Self {
            labels: Vec::new(),
            blips: Vec::new(),
            markers: Vec::new(),
            world_markers: Vec::new(),
            gang_zones: Vec::new(),
            building_removals: Vec::new(),
            sea_levels: Vec::new(),
            world_gravities: ScopeValues { set: Vec::new() },
            world_properties: ScopeValues { set: Vec::new() },
            world_ceilings: ScopeValues { set: Vec::new() },
            world_game_speeds: ScopeValues { set: Vec::new() },
            traffic_lights: ScopeValues { set: Vec::new() },
            traffic_cycle_start: now,
            checkpoints: Vec::new(),
            entrances: Entrances::default(),
            next_id: 1,
            crossings: Vec::new(),
            marker_crossings: Vec::new(),
        }
    }

    fn take_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        id
    }

    /// Opens or shuts one of the game's interior entrances.
    pub(crate) fn set_entrance_open(&mut self, entrance: u16, open: bool) {
        let next_id = &mut self.next_id;
        self.entrances.set_open(entrance, open, |count| {
            let first = if next_id.checked_add(count).is_some() {
                *next_id
            } else {
                1
            };
            *next_id = first + count;
            first
        });
    }

    /// Free slots of each family, so something that adds to several can be refused before it adds to any.
    pub(crate) fn room(&self) -> ElementRoom {
        let free = |len: usize| MAX_ELEMENTS.saturating_sub(len);
        ElementRoom {
            labels: free(self.labels.len()),
            blips: free(self.blips.len()),
            markers: free(self.markers.len()),
            gang_zones: free(self.gang_zones.len()),
            building_removals: MAX_BUILDING_REMOVALS.saturating_sub(self.building_removals.len()),
        }
    }

    pub(crate) fn add_label(&mut self, spec: LabelSpec) -> Option<u32> {
        if self.labels.len() >= MAX_ELEMENTS {
            return None;
        }
        let id = self.take_id();
        self.labels.push(Label { id, spec, rev: 1 });
        Some(id)
    }

    pub(crate) fn add_blip(&mut self, spec: BlipSpec, now: Instant) -> Option<u32> {
        if self.blips.len() >= MAX_ELEMENTS {
            return None;
        }
        let id = self.take_id();
        self.blips.push(Blip {
            id,
            spec,
            rev: 1,
            refreshed: now,
        });
        Some(id)
    }

    pub(crate) fn add_marker(&mut self, spec: MarkerSpec, now: Instant) -> Option<u32> {
        if self.markers.len() >= MAX_ELEMENTS {
            return None;
        }
        let id = self.take_id();
        self.markers.push(Marker {
            id,
            spec,
            rev: 1,
            edited_rev: 0,
            refreshed: now,
        });
        Some(id)
    }

    pub(crate) fn add_world_marker(&mut self, spec: WorldMarkerSpec) -> Option<u32> {
        if self.world_markers.len() >= MAX_ELEMENTS {
            return None;
        }
        let id = self.take_id();
        self.world_markers.push(WorldMarker {
            id,
            spec,
            rev: 1,
            inside: PlayerSet::default(),
        });
        Some(id)
    }

    pub(crate) fn remove_world_marker(&mut self, id: u32) -> bool {
        let before = self.world_markers.len();
        self.world_markers.retain(|m| m.id != id);
        self.world_markers.len() != before
    }

    /// Applies `edit` to the world marker and marks it changed; false if it is gone. Who is inside is the caller's to
    /// check again.
    pub(crate) fn edit_world_marker(&mut self, id: u32, edit: impl FnOnce(&mut WorldMarkerSpec)) -> bool {
        let Some(marker) = self.world_markers.iter_mut().find(|m| m.id == id) else {
            return false;
        };
        edit(&mut marker.spec);
        marker.rev = marker.rev.wrapping_add(1);
        true
    }

    pub(crate) fn world_marker(&self, id: u32) -> Option<WorldMarkerSpec> {
        self.world_markers.iter().find(|m| m.id == id).map(|m| m.spec)
    }

    /// The players inside the world marker as its events have told, ascending; None if it is gone.
    pub(crate) fn world_marker_players(&self, id: u32) -> Option<Vec<u32>> {
        self.world_markers
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.inside.iter().collect())
    }

    pub(crate) fn add_gang_zone(&mut self, spec: GangZoneSpec, everyone: bool) -> Option<u32> {
        if self.gang_zones.len() >= MAX_ELEMENTS {
            return None;
        }
        let id = self.take_id();
        self.gang_zones.push(GangZone {
            id,
            spec,
            visibility: PlayerVisibility::all(everyone),
            rev: 1,
        });
        Some(id)
    }

    pub(crate) fn add_building_removal(&mut self, spec: BuildingRemovalSpec) -> Option<u32> {
        if self.building_removals.len() >= MAX_BUILDING_REMOVALS {
            return None;
        }
        let id = self.take_id();
        self.building_removals.push(BuildingRemoval { id, spec });
        Some(id)
    }

    pub(crate) fn remove_building_removal(&mut self, id: u32) -> bool {
        let before = self.building_removals.len();
        self.building_removals.retain(|r| r.id != id);
        self.building_removals.len() != before
    }

    pub(crate) fn building_removal_exists(&self, id: u32) -> bool {
        self.building_removals.iter().any(|r| r.id == id)
    }

    /// Sets the sea of `scope` to `level` until this one is removed or a later one is set for the scope.
    pub(crate) fn add_sea_level(&mut self, level: f32, scope: WorldScope) -> Option<u32> {
        if self.sea_levels.len() >= MAX_SEA_LEVELS {
            return None;
        }
        let id = self.take_id();
        self.sea_levels.push(SeaLevel { id, level, scope });
        Some(id)
    }

    pub(crate) fn remove_sea_level(&mut self, id: u32) -> bool {
        let before = self.sea_levels.len();
        self.sea_levels.retain(|s| s.id != id);
        self.sea_levels.len() != before
    }

    /// The sea level of `scope`: the latest set there, None for the game's own.
    pub(crate) fn sea_level(&self, scope: WorldScope) -> Option<f32> {
        self.sea_levels.iter().rev().find(|s| s.scope == scope).map(|s| s.level)
    }

    /// Sets the gravity of `scope` until this one is removed or a later one is set for the scope.
    pub(crate) fn add_world_gravity(&mut self, gravity: f32, scope: WorldScope) -> Option<u32> {
        if self.world_gravities.set.len() >= MAX_WORLD_GRAVITIES {
            return None;
        }
        let id = self.take_id();
        self.world_gravities.set.push(ScopeValue {
            id,
            value: gravity,
            scope,
        });
        Some(id)
    }

    pub(crate) fn remove_world_gravity(&mut self, id: u32) -> bool {
        self.world_gravities.remove(id)
    }

    /// Gives world gravity `id` a new value, as the latest set for its scope; false if there is no such gravity.
    pub(crate) fn replace_world_gravity(&mut self, id: u32, gravity: f32) -> bool {
        self.world_gravities.replace(id, gravity)
    }

    pub(crate) fn world_gravity_scope(&self, id: u32) -> Option<WorldScope> {
        self.world_gravities.scope_of(id)
    }

    /// The gravity of `scope`: the latest set there, None for the game's own.
    pub(crate) fn world_gravity(&self, scope: WorldScope) -> Option<f32> {
        self.world_gravities.of(scope)
    }

    /// Sets the properties of `scope` (`WORLD_PROPERTY_*` bits) until these are removed or later ones are set for the
    /// scope.
    pub(crate) fn add_world_properties(&mut self, properties: u8, scope: WorldScope) -> Option<u32> {
        if self.world_properties.set.len() >= MAX_WORLD_PROPERTIES {
            return None;
        }
        let id = self.take_id();
        self.world_properties.set.push(ScopeValue {
            id,
            value: properties,
            scope,
        });
        Some(id)
    }

    pub(crate) fn remove_world_properties(&mut self, id: u32) -> bool {
        self.world_properties.remove(id)
    }

    /// Gives world properties `id` a new set, as the latest set for their scope; false if there are none.
    pub(crate) fn replace_world_properties(&mut self, id: u32, properties: u8) -> bool {
        self.world_properties.replace(id, properties)
    }

    pub(crate) fn world_properties_scope(&self, id: u32) -> Option<WorldScope> {
        self.world_properties.scope_of(id)
    }

    /// The properties of `scope`: the latest set there, none on without one.
    pub(crate) fn world_properties(&self, scope: WorldScope) -> u8 {
        self.world_properties.of(scope).unwrap_or(0)
    }

    /// Sets the flight ceilings of `scope` until these are removed or later ones are set for the scope.
    pub(crate) fn add_world_ceilings(&mut self, ceilings: Ceilings, scope: WorldScope) -> Option<u32> {
        if self.world_ceilings.set.len() >= MAX_WORLD_CEILINGS {
            return None;
        }
        let id = self.take_id();
        self.world_ceilings.set.push(ScopeValue {
            id,
            value: ceilings,
            scope,
        });
        Some(id)
    }

    pub(crate) fn remove_world_ceilings(&mut self, id: u32) -> bool {
        self.world_ceilings.remove(id)
    }

    /// Gives world ceilings `id` new values, as the latest set for their scope; false if there are none.
    pub(crate) fn replace_world_ceilings(&mut self, id: u32, ceilings: Ceilings) -> bool {
        self.world_ceilings.replace(id, ceilings)
    }

    pub(crate) fn world_ceilings_scope(&self, id: u32) -> Option<WorldScope> {
        self.world_ceilings.scope_of(id)
    }

    /// The flight ceilings of `scope`: the latest set there, the game's own without one.
    pub(crate) fn world_ceilings(&self, scope: WorldScope) -> Ceilings {
        self.world_ceilings.of(scope).unwrap_or_default()
    }

    /// Sets the game speed of `scope` until this one is removed or a later one is set for the scope.
    pub(crate) fn add_world_game_speed(&mut self, speed: f32, scope: WorldScope) -> Option<u32> {
        if self.world_game_speeds.set.len() >= MAX_WORLD_GAME_SPEEDS {
            return None;
        }
        let id = self.take_id();
        self.world_game_speeds.set.push(ScopeValue {
            id,
            value: speed,
            scope,
        });
        Some(id)
    }

    pub(crate) fn remove_world_game_speed(&mut self, id: u32) -> bool {
        self.world_game_speeds.remove(id)
    }

    /// Gives world game speed `id` a new value, as the latest set for its scope; false if there is none.
    pub(crate) fn replace_world_game_speed(&mut self, id: u32, speed: f32) -> bool {
        self.world_game_speeds.replace(id, speed)
    }

    pub(crate) fn world_game_speed_scope(&self, id: u32) -> Option<WorldScope> {
        self.world_game_speeds.scope_of(id)
    }

    /// The game speed of `scope`: the latest set there, None for the game's own.
    pub(crate) fn world_game_speed(&self, scope: WorldScope) -> Option<f32> {
        self.world_game_speeds.of(scope)
    }

    /// Sets the traffic lights of `scope` until this setting is removed or a later one is made for the scope.
    pub(crate) fn add_traffic_lights(&mut self, lights: TrafficLights, scope: WorldScope) -> Option<u32> {
        if self.traffic_lights.set.len() >= MAX_TRAFFIC_LIGHTS {
            return None;
        }
        let id = self.take_id();
        self.traffic_lights.set.push(ScopeValue {
            id,
            value: lights,
            scope,
        });
        Some(id)
    }

    pub(crate) fn remove_traffic_lights(&mut self, id: u32) -> bool {
        self.traffic_lights.remove(id)
    }

    /// Gives setting `id` new lights, as the latest set for its scope; false if there is none.
    pub(crate) fn replace_traffic_lights(&mut self, id: u32, lights: TrafficLights) -> bool {
        self.traffic_lights.replace(id, lights)
    }

    pub(crate) fn traffic_lights_scope(&self, id: u32) -> Option<WorldScope> {
        self.traffic_lights.scope_of(id)
    }

    /// The traffic lights of `scope`: the latest set there, else the cycle.
    pub(crate) fn traffic_lights(&self, scope: WorldScope) -> TrafficLights {
        self.traffic_lights.of(scope).unwrap_or(TrafficLights::Cycle)
    }

    /// What the lights of `scope` show at `now`.
    pub(crate) fn traffic_lights_view(&self, scope: WorldScope, now: Instant) -> TrafficLightsView {
        view_at(self.traffic_lights(scope), phase_ms(self.traffic_cycle_start, now))
    }

    /// The lights the cycle shows at `now`, as a setting that keeps them.
    pub(crate) fn stopped_traffic_lights(&self, now: Instant) -> TrafficLights {
        stopped_at(phase_ms(self.traffic_cycle_start, now))
    }

    fn send_traffic_lights(
        &self,
        lights: TrafficLights,
        shown: &mut Shown,
        reliable: &mut ReliableEndpoint<Outbound>,
        addr: SocketAddr,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        let phase_ms = phase_ms(self.traffic_cycle_start, now);
        let sent = reliable.enqueue(now, |event_id| Outbound::TrafficLights {
            event_id,
            lights,
            phase_ms,
        });
        shown.traffic_lights = sent.is_some().then_some(lights);
        out.extend(sent.map(|pkt| Send::one(addr, pkt)));
    }

    /// Tells a client the phase again if what it was sent last needs one; without room in its queue the next reconcile does.
    pub(crate) fn resync_traffic_lights(
        &self,
        shown: &mut Shown,
        reliable: &mut ReliableEndpoint<Outbound>,
        addr: SocketAddr,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        if let Some(lights) = shown.traffic_lights.filter(|&l| runs_on_phase(l)) {
            self.send_traffic_lights(lights, shown, reliable, addr, now, out);
        }
    }

    pub(crate) fn add_checkpoint(&mut self, spec: CheckpointSpec) -> Option<u32> {
        let owned = self.checkpoints.iter().filter(|c| c.spec.player == spec.player).count();
        if owned >= MAX_CHECKPOINTS_PER_PLAYER {
            return None;
        }
        let id = self.take_id();
        self.checkpoints.push(Checkpoint {
            id,
            spec,
            rev: 1,
            inside: false,
        });
        Some(id)
    }

    pub(crate) fn remove_label(&mut self, id: u32) -> bool {
        let before = self.labels.len();
        self.labels.retain(|l| l.id != id);
        self.labels.len() != before
    }

    pub(crate) fn remove_blip(&mut self, id: u32) -> bool {
        let before = self.blips.len();
        self.blips.retain(|b| b.id != id);
        self.blips.len() != before
    }

    pub(crate) fn remove_marker(&mut self, id: u32) -> bool {
        let before = self.markers.len();
        self.markers.retain(|m| m.id != id);
        self.markers.len() != before
    }

    pub(crate) fn remove_gang_zone(&mut self, id: u32) -> bool {
        let before = self.gang_zones.len();
        self.gang_zones.retain(|z| z.id != id);
        self.gang_zones.len() != before
    }

    pub(crate) fn remove_checkpoint(&mut self, id: u32) -> bool {
        let before = self.checkpoints.len();
        self.checkpoints.retain(|c| c.id != id);
        self.checkpoints.len() != before
    }

    /// Applies `edit` to the label and marks it changed; false if it is gone.
    pub(crate) fn edit_label(&mut self, id: u32, edit: impl FnOnce(&mut LabelSpec)) -> bool {
        let Some(label) = self.labels.iter_mut().find(|l| l.id == id) else {
            return false;
        };
        edit(&mut label.spec);
        label.rev = label.rev.wrapping_add(1);
        true
    }

    /// Applies `edit` to the blip and marks it changed; false if it is gone.
    pub(crate) fn edit_blip(&mut self, id: u32, edit: impl FnOnce(&mut BlipSpec)) -> bool {
        let Some(blip) = self.blips.iter_mut().find(|b| b.id == id) else {
            return false;
        };
        edit(&mut blip.spec);
        blip.rev = blip.rev.wrapping_add(1);
        true
    }

    /// Applies `edit` to the marker and marks it changed; false if it is gone.
    pub(crate) fn edit_marker(&mut self, id: u32, edit: impl FnOnce(&mut MarkerSpec)) -> bool {
        let Some(marker) = self.markers.iter_mut().find(|m| m.id == id) else {
            return false;
        };
        edit(&mut marker.spec);
        marker.rev = marker.rev.wrapping_add(1);
        marker.edited_rev = marker.rev;
        true
    }

    pub(crate) fn label(&self, id: u32) -> Option<LabelSpec> {
        self.labels.iter().find(|l| l.id == id).map(|l| l.spec)
    }

    pub(crate) fn marker(&self, id: u32) -> Option<MarkerSpec> {
        self.markers.iter().find(|m| m.id == id).map(|m| m.spec)
    }

    /// The gang zone and its revision, if it is there and `viewer` may see it.
    pub(crate) fn gang_zone_for(&self, id: u32, viewer: u32) -> Option<(&GangZoneSpec, u32)> {
        self.gang_zones
            .iter()
            .find(|z| z.id == id && z.visibility.shows(viewer))
            .map(|z| (&z.spec, z.rev))
    }

    pub(crate) fn gang_zone_rev(&self, id: u32) -> Option<u32> {
        self.gang_zones.iter().find(|z| z.id == id).map(|z| z.rev)
    }

    pub(crate) fn gang_zone_area(&self, id: u32) -> Option<([f32; 2], [f32; 2])> {
        self.gang_zones
            .iter()
            .find(|z| z.id == id)
            .map(|z| (z.spec.min, z.spec.max))
    }

    pub(crate) fn gang_zone(&self, id: u32) -> Option<&GangZoneSpec> {
        self.gang_zones.iter().find(|z| z.id == id).map(|z| &z.spec)
    }

    /// Whether the gang zone's show and hide choices show it to `player`, its scope aside; None if it is gone.
    pub(crate) fn gang_zone_shows(&self, id: u32, player: u32) -> Option<bool> {
        self.gang_zones
            .iter()
            .find(|z| z.id == id)
            .map(|z| z.visibility.shows(player))
    }

    /// Applies `edit` to the gang zone and marks it changed; false if it is gone.
    pub(crate) fn edit_gang_zone(&mut self, id: u32, edit: impl FnOnce(&mut GangZoneSpec)) -> bool {
        let Some(zone) = self.gang_zones.iter_mut().find(|z| z.id == id) else {
            return false;
        };
        edit(&mut zone.spec);
        zone.rev = zone.rev.wrapping_add(1);
        true
    }

    /// Shows or hides the gang zone for one player, or for everyone (dropping the per-player choices); false if it is
    /// gone.
    pub(crate) fn set_gang_zone_visible(&mut self, id: u32, player: Option<u32>, visible: bool) -> bool {
        let Some(zone) = self.gang_zones.iter_mut().find(|z| z.id == id) else {
            return false;
        };
        match player {
            Some(player) => zone.visibility.set_for(player, visible),
            None => zone.visibility = PlayerVisibility::all(visible),
        }
        true
    }

    pub(crate) fn blip(&self, id: u32) -> Option<BlipSpec> {
        self.blips.iter().find(|b| b.id == id).map(|b| b.spec)
    }

    /// Whether the checkpoint's player is inside it; None if it is gone.
    pub(crate) fn checkpoint_inside(&self, id: u32) -> Option<bool> {
        self.checkpoints.iter().find(|c| c.id == id).map(|c| c.inside)
    }

    pub(crate) fn checkpoint_player(&self, id: u32) -> Option<u32> {
        self.checkpoints.iter().find(|c| c.id == id).map(|c| c.spec.player)
    }

    pub(crate) fn checkpoint_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.checkpoints.iter().map(|c| c.id)
    }

    // The removals a player at `pos` in `scope` is shown, nearest first.
    fn removals_for(&self, scope: WorldScope, pos: [f32; 3]) -> Vec<(&BuildingRemoval, f32)> {
        let mut removals: Vec<(&BuildingRemoval, f32)> = self
            .building_removals
            .iter()
            .filter(|r| r.spec.scope == scope)
            .map(|r| (r, dist2(r.spec.pos, pos)))
            .collect();
        nearest(&mut removals, MAX_SHOWN_BUILDING_REMOVALS);
        removals.sort_by(|a, b| a.1.total_cmp(&b.1));
        removals
    }

    // What a player shown `shown` lacks of the removals at `pos` in `scope`: the lifts, then the removals to apply.
    fn removal_changes(&self, scope: WorldScope, pos: [f32; 3], shown: &Shown) -> Vec<(u32, Option<&BuildingRemoval>)> {
        let wanted = self.removals_for(scope, pos);
        let mut changes: Vec<(u32, Option<&BuildingRemoval>)> = shown
            .building_removals
            .keys()
            .filter(|id| !wanted.iter().any(|(r, _)| r.id == **id))
            .map(|&id| (id, None))
            .collect();
        changes.extend(
            wanted
                .iter()
                .filter(|(r, _)| !shown.building_removals.contains_key(&r.id))
                .map(|&(r, _)| (r.id, Some(r))),
        );
        changes
    }

    /// The reliable bundles a player landing at `pos` in `scope` needs for every removal change there: all of them fit in
    /// a few, since a datagram holds dozens.
    pub(crate) fn removal_bundles_at(&self, scope: WorldScope, pos: [f32; 3], shown: &Shown) -> usize {
        let changes = self.removal_changes(scope, pos, shown).len();
        bundles_for(changes, building_removal_hide(0, 0).encode().len())
    }

    /// Brings every removal change a player landing at `pos` in `scope` lacks ahead of a teleport on the same stream, so
    /// the client hides all it lands among before it looks for the ground. The caller checks the room with
    /// `removal_bundles_at` first.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_removals_at(
        &self,
        scope: WorldScope,
        pos: [f32; 3],
        shown: &mut Shown,
        reliable: &mut ReliableEndpoint<Outbound>,
        addr: SocketAddr,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        for (id, removal) in self.removal_changes(scope, pos, shown) {
            let enqueued = reliable.enqueue(now, |event_id| match removal {
                Some(r) => building_removal_show(event_id, r),
                None => building_removal_hide(event_id, id),
            });
            let Some(pkt) = enqueued else {
                return;
            };
            match removal {
                Some(_) => shown.building_removals.insert(id, 1),
                None => shown.building_removals.remove(&id),
            };
            out.push(Send::one(addr, pkt));
        }
    }

    /// Takes away everything bound to a departed player: its id will name another one.
    pub(crate) fn forget_player(&mut self, id: u32) {
        self.labels
            .retain(|l| l.spec.attach != Attach::Player(id) && l.spec.viewer != Some(id));
        self.blips
            .retain(|b| b.spec.attach != Attach::Player(id) && b.spec.viewer != Some(id));
        self.markers
            .retain(|m| m.spec.attach != Attach::Player(id) && m.spec.viewer != Some(id));
        self.world_markers.retain(|m| m.spec.viewer != Some(id));
        for marker in &mut self.world_markers {
            marker.inside.remove(id);
        }
        for zone in &mut self.gang_zones {
            zone.visibility.forget(id);
        }
        self.checkpoints.retain(|c| c.spec.player != id);
        self.entrances.forget(id);
    }

    /// Takes away the labels and blips on a removed vehicle.
    pub(crate) fn forget_vehicle(&mut self, id: u32) {
        self.labels.retain(|l| l.spec.attach != Attach::Vehicle(id));
        self.blips.retain(|b| b.spec.attach != Attach::Vehicle(id));
        self.markers.retain(|m| m.spec.attach != Attach::Vehicle(id));
    }

    /// Records up to `budget` crossings of one player's checkpoints and of the world markers it may enter, from where the
    /// server last knows it; a dead or unspawned one is outside all. The rest keep their state for a later call. Returns
    /// how many.
    pub(crate) fn update_crossings(
        &mut self,
        player: u32,
        pos: [f32; 3],
        scope: WorldScope,
        live: bool,
        budget: usize,
    ) -> usize {
        let before = self.crossings.len();
        for c in self.checkpoints.iter_mut().filter(|c| c.spec.player == player) {
            if self.crossings.len() - before == budget {
                break;
            }
            let inside = live && c.spec.scope == scope && c.contains(pos);
            if inside != c.inside {
                c.inside = inside;
                self.crossings.push(CheckpointCrossing {
                    player,
                    checkpoint: c.id,
                    entered: inside,
                });
            }
        }
        let mut crossed = self.crossings.len() - before;
        for m in self.world_markers.iter_mut().filter(|m| m.spec.concerns(player)) {
            if crossed == budget {
                break;
            }
            let inside = live && m.spec.scope == scope && m.spec.contains(pos);
            if inside != m.inside.contains(player) {
                if inside {
                    m.inside.insert(player);
                } else {
                    m.inside.remove(player);
                }
                self.marker_crossings.push(WorldMarkerCrossing {
                    player,
                    marker: m.id,
                    entered: inside,
                });
                crossed += 1;
            }
        }
        crossed
    }

    pub(crate) fn drain_crossings(&mut self) -> Vec<CheckpointCrossing> {
        std::mem::take(&mut self.crossings)
    }

    pub(crate) fn drain_world_marker_crossings(&mut self) -> Vec<WorldMarkerCrossing> {
        std::mem::take(&mut self.marker_crossings)
    }

    /// Moves the blips on entities to where those are now, at most once per `BLIP_REFRESH_INTERVAL` each.
    pub(crate) fn refresh_blips(&mut self, entities: &Entities, now: Instant) {
        for b in &mut self.blips {
            let place = match b.spec.attach {
                Attach::None => continue,
                Attach::Player(id) => entities.players.get(&id),
                Attach::Vehicle(id) => entities.vehicles.get(&id),
            };
            let Some(&(pos, _)) = place else {
                continue;
            };
            let moved = (0..3).map(|i| (pos[i] - b.spec.pos[i]).powi(2)).sum::<f32>();
            // A player reports its own position, and the client's decoder refuses a blip outside the world: such a packet
            // would stall the viewer's reliable lane, so the blip keeps its last good place.
            if pos_in_world(pos)
                && moved > BLIP_REFRESH_DISTANCE * BLIP_REFRESH_DISTANCE
                && now.duration_since(b.refreshed) >= BLIP_REFRESH_INTERVAL
            {
                b.spec.pos = pos;
                b.rev = b.rev.wrapping_add(1);
                b.refreshed = now;
            }
        }
    }

    /// Moves the markers on entities as `refresh_blips` does, for the viewers the entity is not streamed to.
    pub(crate) fn refresh_markers(&mut self, entities: &Entities, now: Instant) {
        for m in &mut self.markers {
            let place = match m.spec.attach {
                Attach::None => continue,
                Attach::Player(id) => entities.players.get(&id),
                Attach::Vehicle(id) => entities.vehicles.get(&id),
            };
            let Some(&(pos, _)) = place else {
                continue;
            };
            if pos_in_world(pos)
                && dist2(pos, m.spec.pos) > BLIP_REFRESH_DISTANCE * BLIP_REFRESH_DISTANCE
                && now.duration_since(m.refreshed) >= BLIP_REFRESH_INTERVAL
            {
                m.spec.pos = pos;
                m.rev = m.rev.wrapping_add(1);
                m.refreshed = now;
            }
        }
    }

    /// Where each label stands in this pass, by its index: `reconcile` finds them through it.
    pub(crate) fn place_labels(&self, entities: &Entities, placed: &mut Placed) {
        placed.clear();
        for l in &self.labels {
            placed.push(l.place(entities), l.spec.draw_distance);
        }
    }

    /// The footprints of the labels, blips and markers: the labels as `labels` placed them.
    pub(crate) fn footprints(&self, entities: &Entities, labels: &Placed, out: &mut Footprints) {
        for (i, l) in self.labels.iter().enumerate() {
            if let Some((pos, scope)) = labels.get(i) {
                let reach = l.spec.draw_distance;
                let stamp = u64::from(l.rev);
                out.add(
                    Kind::Label,
                    l.id,
                    Footprint {
                        scope,
                        pos,
                        reach,
                        stamp,
                    },
                );
            }
        }
        // One on a player shows only while both have spawned: the viewer's own spawn is part of its own state.
        let spawned = |attach: Attach| matches!(attach, Attach::Player(id) if entities.spawned_players.contains(id));
        for b in &self.blips {
            if let Some((pos, scope)) = entities.place(b.spec.attach, b.spec.pos, b.spec.scope) {
                let reach = b.spec.draw_distance.map_or(f32::INFINITY, |d| d + BLIP_DRAW_HYSTERESIS);
                let stamp = u64::from(b.rev) << 1 | u64::from(spawned(b.spec.attach));
                out.add(
                    Kind::Blip,
                    b.id,
                    Footprint {
                        scope,
                        pos,
                        reach,
                        stamp,
                    },
                );
            }
        }
        // The nearest are shown at any distance.
        for m in &self.markers {
            if let Some((pos, scope)) = entities.place(m.spec.attach, m.spec.pos, m.spec.scope) {
                let stamp = u64::from(m.rev) << 33 | u64::from(m.edited_rev) << 1 | u64::from(spawned(m.spec.attach));
                let reach = f32::INFINITY;
                out.add(
                    Kind::Marker,
                    m.id,
                    Footprint {
                        scope,
                        pos,
                        reach,
                        stamp,
                    },
                );
            }
        }
    }

    /// Brings what `viewer` is shown to what is visible to it now: hides first, then shows and updates. Best effort like
    /// the pickup stream: what does not fit the reliable queue is retried by the next reconcile. `labels` holds where the
    /// labels stand (`place_labels`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reconcile(
        &self,
        viewer: Viewer<'_>,
        entities: &Entities,
        labels: &Placed,
        candidates: &mut Vec<u32>,
        shown: &mut Shown,
        reliable: &mut ReliableEndpoint<Outbound>,
        addr: SocketAddr,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        shown.resend = false;
        let placed = labels;
        placed.near(viewer.scope, viewer.pos, candidates);
        let mut labels: Vec<(&Label, f32)> = candidates
            .iter()
            .map(|&i| (&self.labels[i as usize], i as usize))
            .filter(|(l, _)| viewer.may_see(l.spec.attach, l.spec.viewer) && viewer.can_place(l.spec.attach))
            .filter_map(|(l, i)| {
                let (at, scope) = placed.get(i)?;
                let d2 = dist2(at, viewer.pos);
                (scope == viewer.scope && d2 <= l.spec.draw_distance * l.spec.draw_distance).then_some((l, d2))
            })
            .collect();
        nearest(&mut labels, MAX_SHOWN_LABELS);
        let wanted: Vec<(u32, u32)> = labels.iter().map(|(l, _)| (l.id, l.rev)).collect();
        sync_family(
            &wanted,
            &mut shown.labels,
            reliable,
            addr,
            now,
            out,
            label_hide,
            |id, event_id| {
                let l = labels.iter().find(|(l, _)| l.id == id).map(|(l, _)| *l)?;
                let (attach_kind, attach_id) = l.spec.attach.wire();
                Some(Outbound::Label3D {
                    event_id,
                    label_id: id,
                    active: true,
                    color: l.spec.color,
                    pos: l.spec.pos,
                    draw_distance: l.spec.draw_distance,
                    attach_kind,
                    attach_id,
                    text: Box::new(l.spec.text),
                })
            },
        );

        let mut blips: Vec<(&Blip, f32)> = self
            .blips
            .iter()
            .filter(|b| viewer.may_see(b.spec.attach, b.spec.viewer))
            // A client that has not spawned must not read where players are by stopping before its spawn.
            .filter(|b| {
                !matches!(b.spec.attach, Attach::Player(id)
                    if !entities.spawned_players.contains(id) || !entities.spawned_players.contains(viewer.id))
            })
            .filter_map(|b| {
                let (pos, scope) = entities.place(b.spec.attach, b.spec.pos, b.spec.scope)?;
                let d2 = dist2(pos, viewer.pos);
                let near = b.spec.draw_distance.is_none_or(|d| {
                    let limit = d + if shown.blips.contains_key(&b.id) {
                        BLIP_DRAW_HYSTERESIS
                    } else {
                        0.0
                    };
                    d2 <= limit * limit
                });
                (scope == viewer.scope && near).then_some((b, d2))
            })
            .collect();
        nearest(&mut blips, MAX_SHOWN_BLIPS);
        let wanted: Vec<(u32, u32)> = blips.iter().map(|(b, _)| (b.id, b.rev)).collect();
        sync_family(
            &wanted,
            &mut shown.blips,
            reliable,
            addr,
            now,
            out,
            blip_hide,
            |id, event_id| {
                let b = blips.iter().find(|(b, _)| b.id == id).map(|(b, _)| *b)?;
                let (attach_kind, attach_id) = b.spec.attach.wire();
                Some(Outbound::Blip {
                    event_id,
                    blip_id: id,
                    active: true,
                    sprite: b.spec.sprite,
                    color: b.spec.color,
                    pos: b.spec.pos,
                    attach_kind,
                    attach_id,
                    size: b.spec.size,
                    flags: b.spec.flags(),
                })
            },
        );

        let mut markers: Vec<(&Marker, f32)> = self
            .markers
            .iter()
            .filter(|m| viewer.may_see(m.spec.attach, m.spec.viewer))
            .filter(|m| {
                !matches!(m.spec.attach, Attach::Player(id)
                    if !entities.spawned_players.contains(id) || !entities.spawned_players.contains(viewer.id))
            })
            .filter_map(|m| {
                let (pos, scope) = entities.place(m.spec.attach, m.spec.pos, m.spec.scope)?;
                (scope == viewer.scope).then_some((m, dist2(pos, viewer.pos)))
            })
            .collect();
        // A marker shown stays shown until another is clearly nearer: a player dashing to and fro across the line of the
        // nearest must not hide and show one on every pass.
        for (m, d2) in &mut markers {
            if shown.markers.contains_key(&m.id) {
                *d2 *= MARKER_SHOWN_FAVOR;
            }
        }
        nearest(&mut markers, MAX_SHOWN_MARKERS);
        // One on a player this viewer has streamed sits on the puppet: the coarse position would only cost a packet.
        let wanted: Vec<(u32, u32)> = markers
            .iter()
            .map(|(m, _)| {
                let rev = match (m.spec.attach, shown.markers.get(&m.id)) {
                    (Attach::Player(id), Some(&rev)) if viewer.streamed_players.contains(id) && rev >= m.edited_rev => {
                        rev
                    }
                    _ => m.rev,
                };
                (m.id, rev)
            })
            .collect();
        sync_family(
            &wanted,
            &mut shown.markers,
            reliable,
            addr,
            now,
            out,
            marker_hide,
            |id, event_id| {
                let m = markers.iter().find(|(m, _)| m.id == id).map(|(m, _)| *m)?;
                let (attach_kind, attach_id) = m.spec.attach.wire();
                Some(Outbound::ObjectiveMarker {
                    event_id,
                    marker_id: id,
                    active: true,
                    icon: m.spec.icon,
                    color: m.spec.color,
                    pos: m.spec.pos,
                    attach_kind,
                    attach_id,
                    text: m.spec.text,
                })
            },
        );

        // Models and coronas are capped apart: a corona takes none of the client's marker slots.
        let mut models: Vec<((u32, u32, WorldMarkerSpec), f32)> = Vec::new();
        let mut coronas: Vec<((u32, u32, WorldMarkerSpec), f32)> = Vec::new();
        // The marker of an entrance never changes, so its revision stays 1.
        let entrances = self
            .entrances
            .markers_near(viewer.id, viewer.pos, viewer.scope)
            .map(|(id, spec)| (id, 1, spec));
        for m in self
            .world_markers
            .iter()
            .filter(|m| m.spec.scope == viewer.scope && m.spec.concerns(viewer.id))
            .map(|m| (m.id, m.rev, m.spec))
            .chain(entrances)
        {
            let entry = (m, dist2(m.2.pos, viewer.pos));
            if m.2.kind == WORLD_MARKER_CORONA {
                coronas.push(entry);
            } else {
                models.push(entry);
            }
        }
        nearest(&mut models, MAX_SHOWN_WORLD_MARKERS);
        nearest(&mut coronas, MAX_SHOWN_CORONAS);
        models.extend(coronas);
        // The client limits each kind apart: a shown marker changing kind frees its slot before a new one takes it.
        let mut wanted: Vec<(u32, u32)> = models.iter().map(|((id, rev, _), _)| (*id, *rev)).collect();
        wanted.sort_by_key(|(id, _)| !shown.world_markers.contains_key(id));
        sync_family(
            &wanted,
            &mut shown.world_markers,
            reliable,
            addr,
            now,
            out,
            world_marker_hide,
            |id, event_id| {
                let spec = models
                    .iter()
                    .find(|((m, ..), _)| *m == id)
                    .map(|((.., spec), _)| *spec)?;
                Some(Outbound::WorldMarker {
                    event_id,
                    marker_id: id,
                    active: true,
                    kind: spec.kind,
                    pos: spec.pos,
                    size: spec.size,
                    color: spec.color,
                    alpha: spec.alpha,
                    target: spec.target,
                })
            },
        );

        let mut zones: Vec<(&GangZone, f32)> = self
            .gang_zones
            .iter()
            .filter(|z| z.spec.scope == viewer.scope && z.visibility.shows(viewer.id))
            .map(|z| (z, z.dist2_to(viewer.pos)))
            .collect();
        nearest(&mut zones, MAX_SHOWN_GANG_ZONES);
        let wanted: Vec<(u32, u32)> = zones.iter().map(|(z, _)| (z.id, z.rev)).collect();
        sync_family(
            &wanted,
            &mut shown.gang_zones,
            reliable,
            addr,
            now,
            out,
            gang_zone_hide,
            |id, event_id| {
                let z = zones.iter().find(|(z, _)| z.id == id).map(|(z, _)| *z)?;
                Some(Outbound::GangZone {
                    event_id,
                    zone_id: id,
                    active: true,
                    flashing: z.spec.flash_color.is_some(),
                    color: z.spec.color,
                    alpha: z.spec.alpha,
                    flash_color: z.spec.flash_color.unwrap_or(0),
                    min: z.spec.min,
                    max: z.spec.max,
                    rev: z.rev,
                })
            },
        );

        let removals = self.removals_for(viewer.scope, viewer.pos);
        let wanted: Vec<(u32, u32)> = removals.iter().map(|(r, _)| (r.id, 1)).collect();
        sync_family(
            &wanted,
            &mut shown.building_removals,
            reliable,
            addr,
            now,
            out,
            building_removal_hide,
            |id, event_id| {
                let r = removals.iter().find(|(r, _)| r.id == id).map(|(r, _)| *r)?;
                Some(building_removal_show(event_id, r))
            },
        );

        // A level's frame window may have passed since its client's word: room for the next.
        shown.settle_seas(now);
        let sea = self.sea_level(viewer.scope);
        if sea.map(f32::to_bits) != shown.sea_level().map(f32::to_bits) && shown.seas_sent.len() < MAX_UNSETTLED_SEAS {
            // An event id no other level shares: the client confirms a level by it.
            reliable.seal();
            let mut sent_id = 0;
            if let Some(pkt) = reliable.enqueue(now, |event_id| {
                sent_id = event_id;
                Outbound::WaterLevel { event_id, sea }
            }) {
                shown.note_sea_sent(sea, sent_id);
                out.push(Send::one(addr, pkt));
            }
        }

        shown.gravity.settle(now);
        let gravity = self.world_gravity(viewer.scope);
        if shown.gravity.wants(gravity) && !viewer.world_gravity_held {
            let mut sent_id = 0;
            if let Some(pkt) = reliable.enqueue(now, |event_id| {
                sent_id = event_id;
                Outbound::WorldGravity {
                    event_id,
                    gravity: gravity.unwrap_or(DEFAULT_GRAVITY),
                }
            }) {
                shown.gravity.note_sent(gravity, sent_id);
                out.push(Send::one(addr, pkt));
            }
        }

        shown.properties.settle(now);
        let properties = self.world_properties(viewer.scope);
        if shown.properties.wants(properties) {
            let mut sent_id = 0;
            if let Some(pkt) = reliable.enqueue(now, |event_id| {
                sent_id = event_id;
                Outbound::WorldProperties { event_id, properties }
            }) {
                shown.properties.note_sent(properties, sent_id);
                out.push(Send::one(addr, pkt));
            }
        }

        shown.ceilings.settle(now);
        let ceilings = self.world_ceilings(viewer.scope);
        if shown.ceilings.wants(ceilings) {
            let mut sent_id = 0;
            if let Some(pkt) = reliable.enqueue(now, |event_id| {
                sent_id = event_id;
                Outbound::WorldCeilings { event_id, ceilings }
            }) {
                shown.ceilings.note_sent(ceilings, sent_id);
                out.push(Send::one(addr, pkt));
            }
        }

        shown.game_speed.settle(now);
        let game_speed = self.world_game_speed(viewer.scope);
        if shown.game_speed.wants(game_speed) {
            let mut sent_id = 0;
            if let Some(pkt) = reliable.enqueue(now, |event_id| {
                sent_id = event_id;
                Outbound::WorldGameSpeed {
                    event_id,
                    speed: game_speed.unwrap_or(GAME_SPEED),
                }
            }) {
                shown.game_speed.note_sent(game_speed, sent_id);
                out.push(Send::one(addr, pkt));
            }
        }

        let traffic_lights = self.traffic_lights(viewer.scope);
        if shown.traffic_lights != Some(traffic_lights) {
            self.send_traffic_lights(traffic_lights, shown, reliable, addr, now, out);
        }

        let checkpoints: Vec<&Checkpoint> = self
            .checkpoints
            .iter()
            .filter(|c| c.spec.player == viewer.id && c.spec.scope == viewer.scope)
            .collect();
        let wanted: Vec<(u32, u32)> = checkpoints.iter().map(|c| (c.id, c.rev)).collect();
        sync_family(
            &wanted,
            &mut shown.checkpoints,
            reliable,
            addr,
            now,
            out,
            checkpoint_hide,
            |id, event_id| {
                let c = checkpoints.iter().find(|c| c.id == id)?;
                Some(Outbound::Checkpoint {
                    event_id,
                    checkpoint_id: id,
                    active: true,
                    kind: c.spec.kind,
                    pos: c.spec.pos,
                    next: c.spec.next,
                    radius: c.spec.radius,
                    color: c.spec.color,
                })
            },
        );
    }
}

/// Brings the colshape forms `viewer` is shown to `shapes`, the ones shown to it now in its scope, as `reconcile` does.
/// A form goes in its parts all at once, while the lane keeps `COLSHAPE_QUEUE_RESERVE` free; the rest waits for a later
/// pass.
pub(crate) fn reconcile_colshapes(
    mut shapes: Vec<ShownColshape<'_>>,
    shown: &mut Shown,
    reliable: &mut ReliableEndpoint<Outbound>,
    addr: SocketAddr,
    now: Instant,
    out: &mut Vec<Send>,
) {
    if shapes.len() > MAX_SHOWN_COLSHAPES {
        shapes.sort_by(|a, b| a.dist2.total_cmp(&b.dist2));
        shapes.truncate(MAX_SHOWN_COLSHAPES);
    }
    let keep: HashSet<u32> = shapes.iter().map(|s| s.id).collect();
    hide_stale(&keep, &mut shown.colshapes, reliable, addr, now, out, colshape_hide);
    for s in &shapes {
        if shown.colshapes.get(&s.id) == Some(&s.rev) {
            continue;
        }
        let (form, a, b, points) = s.form.wire();
        let total = u16::try_from(points.len()).unwrap_or(u16::MAX);
        let parts: Vec<(u16, &[[f32; 2]])> = if points.is_empty() {
            vec![(0, &[])]
        } else {
            (0u16..)
                .step_by(COLSHAPE_PART_POINTS)
                .zip(points.chunks(COLSHAPE_PART_POINTS))
                .collect()
        };
        if reliable.droppable_room() < parts.len() + COLSHAPE_QUEUE_RESERVE {
            return;
        }
        for (first, part) in parts {
            let packet = |event_id| Outbound::ColshapeShape {
                event_id,
                colshape_id: s.id,
                active: true,
                form,
                a,
                b,
                rev: s.rev,
                points: total,
                first,
                part: part.to_vec(),
            };
            // Not refused: the room was checked. The client drops an unfinished polygon at its next show.
            let Some(pkt) = reliable.enqueue(now, packet) else {
                warn!(from = %addr, "reliable tx queue full - colshape show retried on the next reconcile");
                return;
            };
            out.push(Send::one(addr, pkt));
        }
        shown.colshapes.insert(s.id, s.rev);
    }
}

fn colshape_hide(event_id: u32, colshape_id: u32) -> Outbound {
    Outbound::ColshapeShape {
        event_id,
        colshape_id,
        active: false,
        form: 0,
        a: [0.0; 3],
        b: [0.0; 3],
        rev: 0,
        points: 0,
        first: 0,
        part: Vec::new(),
    }
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

// Keeps the `cap` nearest of (element, squared distance), in no particular order.
fn nearest<T>(items: &mut Vec<(T, f32)>, cap: usize) {
    if items.len() > cap {
        items.sort_by(|a, b| a.1.total_cmp(&b.1));
        items.truncate(cap);
    }
}

fn label_hide(event_id: u32, label_id: u32) -> Outbound {
    Outbound::Label3D {
        event_id,
        label_id,
        active: false,
        color: 0,
        pos: [0.0; 3],
        draw_distance: 0.0,
        attach_kind: ATTACH_NONE,
        attach_id: 0,
        text: Box::new([0; LABEL_TEXT_LEN]),
    }
}

fn blip_hide(event_id: u32, blip_id: u32) -> Outbound {
    Outbound::Blip {
        event_id,
        blip_id,
        active: false,
        sprite: 0,
        color: 0,
        pos: [0.0; 3],
        attach_kind: ATTACH_NONE,
        attach_id: 0,
        size: 1.0,
        flags: 0,
    }
}

fn marker_hide(event_id: u32, marker_id: u32) -> Outbound {
    Outbound::ObjectiveMarker {
        event_id,
        marker_id,
        active: false,
        icon: 0,
        color: 0,
        pos: [0.0; 3],
        attach_kind: ATTACH_NONE,
        attach_id: 0,
        text: [0; MARKER_TEXT_LEN],
    }
}

fn world_marker_hide(event_id: u32, marker_id: u32) -> Outbound {
    Outbound::WorldMarker {
        event_id,
        marker_id,
        active: false,
        kind: 0,
        pos: [0.0; 3],
        size: 0.0,
        color: 0,
        alpha: 0,
        target: [0.0; 3],
    }
}

fn gang_zone_hide(event_id: u32, zone_id: u32) -> Outbound {
    Outbound::GangZone {
        event_id,
        zone_id,
        active: false,
        flashing: false,
        color: 0,
        alpha: 0,
        flash_color: 0,
        min: [0.0; 2],
        max: [0.0; 2],
        rev: 0,
    }
}

fn building_removal_show(event_id: u32, r: &BuildingRemoval) -> Outbound {
    Outbound::BuildingRemoval {
        event_id,
        removal_id: r.id,
        active: true,
        model: r.spec.model.map_or(BUILDING_ANY_MODEL, i32::from),
        pos: r.spec.pos,
        radius: r.spec.radius,
    }
}

fn building_removal_hide(event_id: u32, removal_id: u32) -> Outbound {
    Outbound::BuildingRemoval {
        event_id,
        removal_id,
        active: false,
        model: BUILDING_ANY_MODEL,
        pos: [0.0; 3],
        radius: 0.0,
    }
}

fn checkpoint_hide(event_id: u32, checkpoint_id: u32) -> Outbound {
    Outbound::Checkpoint {
        event_id,
        checkpoint_id,
        active: false,
        kind: 0,
        pos: [0.0; 3],
        next: [0.0; 3],
        radius: 0.0,
        color: 0,
    }
}

pub(crate) struct ElementRoom {
    pub(crate) labels: usize,
    pub(crate) blips: usize,
    pub(crate) markers: usize,
    pub(crate) gang_zones: usize,
    pub(crate) building_removals: usize,
}

// Hides what `shown` holds and `keep` does not; one the lane refuses stays shown for the next pass.
fn hide_stale(
    keep: &HashSet<u32>,
    shown: &mut HashMap<u32, u32>,
    reliable: &mut ReliableEndpoint<Outbound>,
    addr: SocketAddr,
    now: Instant,
    out: &mut Vec<Send>,
    hide: fn(u32, u32) -> Outbound,
) {
    let stale: Vec<u32> = shown.keys().copied().filter(|id| !keep.contains(id)).collect();
    for id in stale {
        match reliable.enqueue(now, |event_id| hide(event_id, id)) {
            Some(pkt) => {
                shown.remove(&id);
                out.push(Send::one(addr, pkt));
            }
            None => warn!(from = %addr, "reliable tx queue full - primitive hide retried on the next reconcile"),
        }
    }
}

// One family's pass: `wanted` is what should be shown as (id, rev), `show` builds an id's packet.
#[allow(clippy::too_many_arguments)]
fn sync_family(
    wanted: &[(u32, u32)],
    shown: &mut HashMap<u32, u32>,
    reliable: &mut ReliableEndpoint<Outbound>,
    addr: SocketAddr,
    now: Instant,
    out: &mut Vec<Send>,
    hide: fn(u32, u32) -> Outbound,
    show: impl Fn(u32, u32) -> Option<Outbound>,
) {
    let keep: HashSet<u32> = wanted.iter().map(|&(id, _)| id).collect();
    hide_stale(&keep, shown, reliable, addr, now, out, hide);
    for &(id, rev) in wanted {
        if shown.get(&id) == Some(&rev) {
            continue;
        }
        let Some(pkt) = reliable.enqueue(now, |event_id| show(id, event_id).unwrap_or_else(|| hide(event_id, id)))
        else {
            warn!(from = %addr, "reliable tx queue full - primitive show retried on the next reconcile");
            return;
        };
        shown.insert(id, rev);
        out.push(Send::one(addr, pkt));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels(shown: &Shown, witness: SeaWitness, now: Instant) -> Vec<Option<f32>> {
        shown.sea_levels(witness, now).collect()
    }

    fn send(shown: &mut Shown, level: Option<f32>, event_id: u32) {
        shown.note_sea_sent(level, event_id);
    }

    #[test]
    fn a_client_may_show_each_sea_level_sent_to_it_until_a_later_one_replaces_it() {
        let now = Instant::now();
        let mut shown = Shown::default();
        assert_eq!(levels(&shown, SeaWitness::Frame, now), vec![None], "the game's own sea");
        send(&mut shown, Some(15.0), 1);
        send(&mut shown, Some(-20.0), 2);
        let all = vec![None, Some(15.0), Some(-20.0)];
        assert_eq!(levels(&shown, SeaWitness::Frame, now), all, "none acked");
        shown.note_sea_acks(|event| event <= 1, now);
        assert_eq!(levels(&shown, SeaWitness::Frame, now), all, "just acked");
        let t1 = now + FRAME_LATENESS;
        let from_15 = vec![Some(15.0), Some(-20.0)];
        assert_eq!(
            levels(&shown, SeaWitness::Frame, t1),
            from_15,
            "a frame comes soon after the ack"
        );
        let much_later = t1 + Duration::from_secs(3600);
        assert_eq!(
            levels(&shown, SeaWitness::Report, much_later),
            all,
            "a report may wait on the ordered lane, however long"
        );

        assert!(shown.note_sea_applied(1, t1));
        assert_eq!(levels(&shown, SeaWitness::Report, t1), from_15);
        assert!(!shown.note_sea_applied(1, t1), "applied already");
        assert!(!shown.note_sea_applied(9, t1), "never sent");

        send(&mut shown, None, 3);
        shown.note_sea_acks(|_| true, t1);
        assert!(
            shown.note_sea_applied(3, t1),
            "latest wins on the client: it may skip a level"
        );
        assert_eq!(levels(&shown, SeaWitness::Report, t1), vec![None]);
        assert_eq!(
            levels(&shown, SeaWitness::Frame, t1),
            vec![Some(15.0), Some(-20.0), None],
            "a frame sent under the levels before may still come"
        );
        let t2 = t1 + FRAME_LATENESS;
        assert_eq!(levels(&shown, SeaWitness::Frame, t2), vec![None]);
        shown.note_sea_acks(|_| true, t2);
        assert_eq!((shown.sea_applied, shown.seas_sent.len()), (None, 0), "settled");
    }
}
