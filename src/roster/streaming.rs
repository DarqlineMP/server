//! What each client is shown: streaming of players, vehicles and pickups and the packets that show or hide them.

use super::*;
use crate::footprints::{Footprint, Footprints, Kind};
use crate::grid::{Grid, Placed};
use crate::objects::ObjectPlaces;
use crate::sounds::{SoundEntity, SoundViewer};
use crate::world_weapons::world_weapon_grid;

// Pickup stream distance: shown only within this distance of the player's last-known position (and same scope).
// One conservative default; comfortably above the touch radius so a pickup is always shown before it can be touched.
const PICKUP_STREAM_DISTANCE: f32 = 100.0;

// Per-player vehicle stream distance (the conventional SA multiplayer stream radius). Same visibility
// rule as pickups (distance from the last-known position + world scope); a single default until a slice needs a
// per-vehicle or per-server value.
const VEHICLE_STREAM_DISTANCE: f32 = 200.0;

// Shown to one player at once, nearest first: what the game's vehicle and pickup pools hold
// (docs/protocol/README.md §Server state limits).
const MAX_SHOWN_VEHICLES: usize = 1000;
const MAX_SHOWN_PICKUPS: usize = 620;

// A player is shown within the first distance of the viewer's stream center and hidden the margin past it, so a puppet on
// the edge is not rebuilt by every reconcile. Above the longest hitscan ray (400 m, `weapons::hitscan_spec`): a victim the
// shooter is not shown to gets no shot. A range the gamemode set may lengthen the distance (`player_stream_distance`). The
// rest covers movement between two reconciles (1 s).
pub(crate) const PLAYER_STREAM_DISTANCE: f32 = 420.0;
pub(crate) const PLAYER_HIDE_MARGIN: f32 = 40.0;
const PLAYER_STREAM_RAY_MARGIN: f32 = 20.0;

// A viewer is shown at most this many players: the spectate target and those seated in a vehicle it is shown first, then
// the nearest of the rest; a shown one counts as nearer by this factor of its distance, so two players at about the same
// distance do not take turns (ADR 0035).
pub(crate) const MAX_SHOWN_PLAYERS: usize = 200;
const SHOWN_PLAYER_NEARER: f32 = 0.8;

// A viewer gets every frame of a player or vehicle within this distance of its stream center that its camera may show; of
// the others, one at most every interval (ADR 0035). The interval is shorter than the ~300 ms a syncer keeps sending a
// vehicle that came to rest, so a paced viewer gets its rest pose too.
pub(crate) const FRAME_NEAR_DISTANCE: f32 = 100.0;
pub(crate) const PACED_FRAME_INTERVAL: Duration = Duration::from_millis(200);

// What the camera of a viewer may show (`PlayerState::may_see`): a cone around the camera front of its latest frame from a
// point this far behind its body or its RC, since the camera follows it from behind and farther in a vehicle; this wide on
// each side, past the corners of the widest view the game gives, with room for a turn between two frames.
pub(super) const VIEW_APEX_BEHIND: f32 = 15.0;
pub(super) const VIEW_HALF_ANGLE_COS: f32 = 0.258_819; // cos 75°

// Cells of the grids a pass finds players, vehicles and pickups by: no smaller than their stream distances, so a look
// walks at most nine.
const PLAYER_CELL: f32 = 500.0;
const ENTITY_CELL: f32 = 250.0;

// How long after its last frame a camera in transition still counts as moving on the client: a few of its heartbeats.
const CAMERA_MOVE_FRAME_WINDOW: Duration = Duration::from_millis(250);

/// The `WeaponProperties` of one entry at reliable position `event_id`, with `following` more entries of `rev` after it.
/// Ids fit: entries exist only for hitscan weapons.
pub(super) fn weapon_properties_event(
    event_id: u32,
    weapon: u32,
    skill: u8,
    mask: u16,
    values: [f32; WEAPON_PROPERTIES],
    rev: u16,
    following: u8,
) -> Outbound {
    Outbound::WeaponProperties {
        event_id,
        weapon: weapon as u8,
        skill,
        mask,
        values,
        rev,
        following,
    }
}

/// Builds a `PickupSync` for pickup `p` at reliable position `event_id`. `active` = create vs remove.
pub(super) fn pickup_event(event_id: u32, p: &Pickup, active: bool) -> Outbound {
    Outbound::PickupSync {
        event_id,
        pickup_id: p.id,
        active,
        model: p.model,
        pos: p.pos,
        scale: p.scale,
        highlight: p.highlight,
        rev: p.rev,
    }
}

/// Builds a remove (`active=0`) `PickupSync` for streaming a pickup OUT of a player. The client erases
/// its mirrored pickup by id alone on a remove, so the visual fields are neutral placeholders — a streamed-out
/// pickup may already be gone from the registry, in which case only its id is known.
pub(super) fn pickup_hide_event(event_id: u32, pickup_id: u32) -> Outbound {
    Outbound::PickupSync {
        event_id,
        pickup_id,
        active: false,
        model: 0,
        pos: [0.0; 3],
        scale: 0.0,
        highlight: false,
        rev: 0,
    }
}

// Squared distance between two points.
pub(super) fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

// Squared distance from `p` to the segment `a`-`b`.
pub(super) fn dist2_to_segment(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len2: f32 = ab.iter().map(|x| x * x).sum();
    let t = if len2 > 0.0 {
        ((0..3).map(|i| (p[i] - a[i]) * ab[i]).sum::<f32>() / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (0..3).map(|i| (a[i] + ab[i] * t - p[i]).powi(2)).sum()
}

/// Builds a `VehicleSync` show for vehicle `v` at reliable position `event_id`, with the params of the recipient's own
/// (`mine`).
pub(super) fn vehicle_event(event_id: u32, v: Vehicle, mine: Option<&PlayerVehicleParams>) -> Outbound {
    Outbound::VehicleSync {
        event_id,
        vehicle_id: v.id,
        active: true,
        model: v.look,
        pos: v.pos,
        moved: v.moved,
        heading: v.heading,
        colors: v.colors,
        health: v.health,
        wrecked: v.wrecked,
        drowned: v.drowned,
        epoch: v.epoch,
        damage: v.damage,
        params: v.param_bits(mine),
        doors: v.doors_open,
        relay_seq: v.relay_seq,
        health_rev: v.health_rev,
        damage_rev: v.damage_rev,
        tractor: v.towed_by,
        lifter: v.lifted_by,
        train_clockwise: v.train.is_some_and(|t| t.clockwise),
        train_derailed: v.train.is_some_and(|t| t.derailed),
        train_derailable: v.train.is_none_or(|t| t.derailable),
        part: v.part,
        gear: v.gear,
        turret: v.turret,
        siren_rev: v.siren_rev,
        pose_rev: v.pose_rev,
        gear_rev: v.gear_rev,
        turret_rev: v.turret_rev,
        part_rev: v.part_rev,
        variant: v.variant,
        dirt: v.dirt,
    }
}

/// Builds a `VehicleSync` hide. The client removes by id alone (the vehicle may already be gone
/// from the registry), so the spawn fields are neutral placeholders.
pub(super) fn vehicle_hide_event(event_id: u32, vehicle_id: u32) -> Outbound {
    Outbound::VehicleSync {
        event_id,
        vehicle_id,
        active: false,
        model: 0,
        pos: [0.0; 3],
        moved: false,
        heading: 0.0,
        colors: [0; 2],
        health: 0.0,
        wrecked: false,
        drowned: false,
        epoch: 0,
        damage: VehicleDamageStatus::default(),
        params: 0,
        doors: 0,
        relay_seq: 0,
        health_rev: 0,
        damage_rev: 0,
        tractor: None,
        lifter: None,
        train_clockwise: false,
        train_derailed: false,
        train_derailable: true,
        part: 0,
        gear: 0,
        turret: [0.0; 2],
        siren_rev: 0,
        pose_rev: 0,
        gear_rev: 0,
        turret_rev: 0,
        part_rev: 0,
        variant: [None; 2],
        dirt: 0,
    }
}

/// Builds a `VehicleOccupancy` for `player_id` (generation `player_token`) in `seat` of `vehicle_id`.
pub(super) fn occupancy_event(
    event_id: u32,
    vehicle_id: u32,
    player_id: u32,
    player_token: u32,
    seat: u8,
    kind: u8,
) -> Outbound {
    Outbound::VehicleOccupancy {
        event_id,
        vehicle_id,
        player_id,
        player_token,
        seat,
        kind,
    }
}

/// What a relayed frame moves: a player or a vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameSubject {
    Player(u32),
    Vehicle(u32),
}

impl FrameSubject {
    /// One key for both kinds of id.
    pub(super) fn key(self) -> u64 {
        match self {
            FrameSubject::Player(id) => u64::from(id),
            FrameSubject::Vehicle(id) => 1 << 32 | u64::from(id),
        }
    }
}

/// What streaming needs of one player, read before the per-recipient pass borrows the roster mutably.
#[derive(Clone, Copy)]
pub(super) struct StreamSubject {
    pub(super) id: u32,
    pub(super) token: u32,
    pub(super) last_seq: u32,
    pub(super) last_shot_order: u32,
    pub(super) skills: [u16; WEAPON_SKILL_COUNT],
    pub(super) anim: Option<(AnimState, Duration)>, // and how long it has played
    pub(super) nametag: Nametag,
    pub(super) clothes: crate::clothing::Outfit,
    pub(super) traits: PlayerTraits,
    // A live one only: the pass does not show an expired bubble.
    pub(super) chat_bubble: Option<ChatBubble>,
    pub(super) name: [u8; NAME_LEN],
}

/// What a player's nametag shows the others; each viewer gets its own `shown`. A viewer's own say beats `visible`.
#[derive(Clone, Copy)]
pub(crate) struct Nametag {
    pub visible: bool,
    pub(super) shown_to: PlayerSet,
    pub(super) hidden_from: PlayerSet,
    pub text: [u8; NAMETAG_TEXT_LEN],
    pub distance: f32,
    // The player's color as drawn, kept by `sync_player_colors`; the list rows read it too.
    pub color: u32,
}

impl Default for Nametag {
    fn default() -> Self {
        Self {
            visible: true,
            shown_to: PlayerSet::default(),
            hidden_from: PlayerSet::default(),
            text: [0; NAMETAG_TEXT_LEN],
            distance: NAMETAG_DEFAULT_DISTANCE,
            color: PLAYER_COLOR_DEFAULT,
        }
    }
}

impl Nametag {
    pub(super) fn shown_to(&self, viewer: u32) -> bool {
        self.shown_to.contains(viewer) || (self.visible && !self.hidden_from.contains(viewer))
    }

    // Drops the viewer's say, so a reused id does not inherit it.
    pub(super) fn forget_viewer(&mut self, viewer: u32) {
        self.shown_to.remove(viewer);
        self.hidden_from.remove(viewer);
    }

    pub(super) fn packet(
        &self,
        id: u32,
        player_token: u32,
        name: [u8; NAME_LEN],
        viewer: u32,
        event_id: u32,
    ) -> Outbound {
        Outbound::PlayerNametag {
            id,
            player_token,
            event_id,
            shown: self.shown_to(viewer),
            distance: self.distance,
            text: self.text,
            color: self.color,
            name,
        }
    }
}

/// The text over a player and how it looks. The client counts the time down, so its end sends nothing.
#[derive(Clone, Copy)]
pub(crate) struct ChatBubble {
    pub text: [u8; CHAT_BUBBLE_TEXT_LEN],
    pub color: u32,
    pub distance: f32,
    pub expires_at: Instant,
}

// The current bubble for the time it has left; one gone or expired takes the viewer's copy down.
pub(super) fn chat_bubble_packet(
    id: u32,
    player_token: u32,
    bubble: Option<&ChatBubble>,
    now: Instant,
    event_id: u32,
) -> Outbound {
    let live = bubble.filter(|b| b.expires_at > now);
    Outbound::PlayerChatBubble {
        id,
        player_token,
        event_id,
        time_ms: live.map_or(0, |b| b.expires_at.duration_since(now).as_millis().max(1) as u32),
        distance: live.map_or(NAMETAG_DEFAULT_DISTANCE, |b| b.distance),
        color: live.map_or(PLAYER_COLOR_DEFAULT, |b| b.color),
        text: Box::new(live.map_or([0; CHAT_BUBBLE_TEXT_LEN], |b| b.text)),
    }
}

/// The players as one reconcile pass sees them.
pub(super) struct StreamSubjects {
    pub(super) by_id: Vec<Option<StreamSubject>>,
    pub(super) everyone: PlayerSet,
    pub(super) spawned: PlayerSet,
    pub(super) in_world: HashMap<u32, PlayerSet>,
    // By id: the scope a player is streamed in, None while it is hidden or gone. Out of every scope rather than hidden on
    // the client: a modified client learns nothing of where it is.
    pub(super) scope_of: Vec<Option<WorldScope>>,
    // The ids of `scope_of` by where they stand.
    pub(super) grid: Grid,
    // By id, apart from `by_id`: every recipient reads them for every player near it.
    pub(super) pos: Vec<[f32; 3]>,
    // Index in the vehicles of the pass.
    pub(super) seated_in: Vec<Option<usize>>,
    pub(super) show_distance: f32,
}

impl Default for StreamSubjects {
    fn default() -> Self {
        Self {
            by_id: vec![None; MAX_PLAYERS],
            everyone: PlayerSet::default(),
            spawned: PlayerSet::default(),
            in_world: HashMap::new(),
            scope_of: vec![None; MAX_PLAYERS],
            grid: Grid::new(PLAYER_CELL),
            pos: vec![[0.0; 3]; MAX_PLAYERS],
            seated_in: vec![None; MAX_PLAYERS],
            show_distance: PLAYER_STREAM_DISTANCE,
        }
    }
}

impl StreamSubjects {
    // Forgets the players of the last pass and keeps the room.
    fn clear(&mut self) {
        for id in self.everyone.iter() {
            self.by_id[id as usize] = None;
            self.scope_of[id as usize] = None;
        }
        self.everyone = PlayerSet::default();
        self.spawned = PlayerSet::default();
        self.in_world.clear();
        self.grid.clear();
        self.seated_in.fill(None);
    }
}

/// Puts each vehicle of `vehicles` in `grid` by its index.
pub(super) fn fill_vehicle_grid(grid: &mut Grid, vehicles: &[Vehicle]) {
    grid.clear();
    for (i, v) in vehicles.iter().enumerate() {
        grid.insert(v.scope, v.pos, i as u32);
    }
}

/// Puts each active pickup of `pickups` in `grid` by its index.
pub(super) fn fill_pickup_grid(grid: &mut Grid, pickups: &[Pickup]) {
    grid.clear();
    for (i, p) in pickups.iter().enumerate().filter(|(_, p)| p.active) {
        grid.insert(p.scope, p.pos, i as u32);
    }
}

/// What a pass builds and the room it looks with, kept so the next pass reuses them, and the footprints the next tick
/// compares with.
pub(crate) struct StreamScratch {
    subjects: StreamSubjects,
    // id -> generation
    tokens: IdMap<u32, u32>,
    entities: Entities,
    parents: ObjectParents,
    vehicles: Grid,
    pickups: Grid,
    objects: ObjectPlaces,
    labels: Placed,
    actors: Placed,
    effects: Placed,
    sounds: Placed,
    world_weapons: Placed,
    // By player id: where each viewer looks from in this pass.
    centers: Vec<[f32; 3]>,
    viewer_grid: Grid,
    footprints: Footprints,
    baseline: Baseline,
    dirt: Dirt,
    candidates: Vec<u32>,
    // The players a viewer may be shown past its spectate target and seats, with their squared distances.
    nearest_players: Vec<(f32, u32)>,
}

impl Default for StreamScratch {
    fn default() -> Self {
        Self {
            subjects: StreamSubjects::default(),
            tokens: IdMap::default(),
            entities: Entities::default(),
            parents: ObjectParents::default(),
            vehicles: Grid::new(ENTITY_CELL),
            pickups: Grid::new(ENTITY_CELL),
            objects: ObjectPlaces::default(),
            labels: Placed::new(ENTITY_CELL),
            actors: Placed::new(ENTITY_CELL),
            effects: Placed::new(ENTITY_CELL),
            sounds: Placed::new(ENTITY_CELL),
            world_weapons: world_weapon_grid(),
            centers: vec![[0.0; 3]; MAX_PLAYERS],
            viewer_grid: Grid::new(PLAYER_CELL),
            footprints: Footprints::default(),
            baseline: Baseline::default(),
            dirt: Dirt::default(),
            candidates: Vec::new(),
            nearest_players: Vec::new(),
        }
    }
}

pub(super) fn within(a: [f32; 3], b: [f32; 3], distance: f32) -> bool {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>() <= distance * distance
}

/// The vehicles streamed to a player: `order` indexes the pass's vehicles in the order their shows go, `ids` is the same
/// set for lookups.
pub(super) struct ShownVehicles {
    pub(super) order: Vec<usize>,
    pub(super) ids: HashSet<u32>,
}

impl ShownVehicles {
    pub(super) fn contains(&self, id: &u32) -> bool {
        self.ids.contains(id)
    }
}

/// The vehicles streamed to a player at `center`: the ones it sits in anywhere and the one its camera follows in its
/// scope at any distance, then the nearest in its scope within the stream distance, up to `MAX_SHOWN_VEHICLES`. `grid`
/// holds `vehicles` by index (`fill_vehicle_grid`).
pub(super) fn shown_vehicles(
    vehicles: &VehicleTable,
    grid: &Grid,
    me: u32,
    scope: WorldScope,
    center: [f32; 3],
    spectated: Option<u32>,
    candidates: &mut Vec<u32>,
) -> ShownVehicles {
    candidates.clear();
    grid.near(scope, center, VEHICLE_STREAM_DISTANCE, candidates);
    let own = vehicles.seat_of(me).map(|(id, _)| id);
    candidates.extend(
        [own, spectated]
            .into_iter()
            .flatten()
            .filter_map(|id| vehicles.index_of(id))
            .map(|i| i as u32),
    );
    candidates.sort_unstable();
    candidates.dedup();
    let mut near: Vec<(f32, usize)> = candidates
        .iter()
        .map(|&i| (i as usize, &vehicles[i as usize]))
        .filter_map(|(i, v)| {
            if v.occupants.contains(&Some(me)) || (spectated == Some(v.id) && v.scope == scope) {
                return Some((-1.0, i));
            }
            let d2 = (0..3).map(|i| (center[i] - v.pos[i]).powi(2)).sum::<f32>();
            (v.scope == scope && d2 <= VEHICLE_STREAM_DISTANCE * VEHICLE_STREAM_DISTANCE).then_some((d2, i))
        })
        .collect();
    nearest(&mut near, MAX_SHOWN_VEHICLES);
    let order: Vec<usize> = near.into_iter().map(|(_, i)| i).collect();
    let ids = order.iter().map(|&i| vehicles[i].id).collect();
    ShownVehicles { order, ids }
}

/// Whether one more vehicle fits the client's pool: what it still holds counts until its hide has gone out.
fn vehicle_room(client: &Client) -> bool {
    client.player.streamed_vehicles.len() + client.player.owed_occupied_hides.len() < MAX_SHOWN_VEHICLES
}

/// The pickups streamed to player `player` at `center`, nearest first as (squared distance, (id, index in `pickups`)):
/// active ones shown to it in its scope (virtual world and interior, so one at the same coordinates in another world is
/// never streamed) within the stream distance, up to `MAX_SHOWN_PICKUPS`. `grid` holds `pickups` by index
/// (`fill_pickup_grid`).
pub(super) fn shown_pickups(
    pickups: &[Pickup],
    grid: &Grid,
    player: u32,
    scope: WorldScope,
    center: [f32; 3],
    candidates: &mut Vec<u32>,
) -> Vec<(f32, (u32, usize))> {
    let r2 = PICKUP_STREAM_DISTANCE * PICKUP_STREAM_DISTANCE;
    candidates.clear();
    grid.near(scope, center, PICKUP_STREAM_DISTANCE, candidates);
    let mut near: Vec<(f32, (u32, usize))> = candidates
        .iter()
        .map(|&i| (i as usize, &pickups[i as usize]))
        .filter(|(_, p)| p.shown_to(player, scope))
        .map(|(i, p)| ((0..3).map(|i| (center[i] - p.pos[i]).powi(2)).sum::<f32>(), (p.id, i)))
        .filter(|(d2, _)| *d2 <= r2)
        .collect();
    nearest(&mut near, MAX_SHOWN_PICKUPS);
    near
}

// Keeps the `cap` nearest of (squared distance, id), the older first at one distance, in that order.
fn nearest<T: Ord>(near: &mut Vec<(f32, T)>, cap: usize) {
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    near.truncate(cap);
}

/// The hide of an occupied vehicle and of the players who left the stream with it.
pub(super) struct OwedOccupiedHide {
    pub(super) vehicle: u32,
    pub(super) players: Vec<u32>,
}

/// What one reconcile pass reads for every recipient.
pub(super) struct StreamPass<'a> {
    pub(super) subjects: &'a StreamSubjects,
    pub(super) vehicles: &'a VehicleTable,
    // id -> generation
    pub(super) tokens: &'a IdMap<u32, u32>,
    // The revision of the damage groups, which `PlayerTraits` stamps into the relation.
    pub(super) damage_rev: u32,
    pub(super) now: Instant,
}

/// The player a client's camera follows.
pub(super) fn spectated_by(client: &Client) -> Option<u32> {
    match client.player.camera {
        Camera::Spectate {
            target: CameraTarget::Player { id, .. },
            ..
        } => Some(id),
        _ => None,
    }
}

/// The vehicle a client's camera follows.
pub(super) fn spectated_vehicle(client: &Client) -> Option<u32> {
    match client.player.camera {
        Camera::Spectate {
            target: CameraTarget::Vehicle(id),
            ..
        } => Some(id),
        _ => None,
    }
}

// Whether someone but `me` sits in it: its stream then moves together with theirs (`reconcile_vehicles`).
pub(super) fn seats_another(v: &Vehicle, me: u32) -> bool {
    v.occupants.iter().flatten().any(|&id| id != me)
}

/// The other players of a client's scope it should see: its camera's spectate target and a seated player while its vehicle
/// is streamed to the client, at any number, then of the others within the stream distance of `center` (the hide distance
/// for one it already sees) the nearest up to `MAX_SHOWN_PLAYERS` in all.
pub(super) fn visible_players(
    client: &Client,
    subjects: &StreamSubjects,
    center: [f32; 3],
    vehicles: &VehicleTable,
    candidates: &mut Vec<u32>,
    near: &mut Vec<(f32, u32)>,
) -> PlayerSet {
    let (me, scope) = (client.player.id, client.player.scope);
    let spectated = spectated_by(client);
    candidates.clear();
    subjects
        .grid
        .near(scope, center, subjects.show_distance + PLAYER_HIDE_MARGIN, candidates);
    // At any distance: the spectate target and whoever sits in a vehicle the client is streamed.
    candidates.extend(spectated);
    for id in &client.player.streamed_vehicles {
        candidates.extend(vehicles.get(*id).into_iter().flat_map(|v| v.occupants.iter().flatten()));
    }
    let mut visible = PlayerSet::default();
    near.clear();
    for &id in candidates.iter() {
        if id == me || subjects.scope_of.get(id as usize) != Some(&Some(scope)) {
            continue;
        }
        if spectated == Some(id) {
            visible.insert(id);
            continue;
        }
        match subjects.seated_in[id as usize] {
            Some(i) => {
                if client.player.streamed_vehicles.contains(&vehicles[i].id) {
                    visible.insert(id);
                }
            }
            None => {
                let shown = client.player.streamed_players.contains(id);
                let reach = subjects.show_distance + if shown { PLAYER_HIDE_MARGIN } else { 0.0 };
                let d2 = dist2(center, subjects.pos[id as usize]);
                if d2 <= reach * reach {
                    near.push((d2, id));
                }
            }
        }
    }
    let room = MAX_SHOWN_PLAYERS.saturating_sub(visible.len());
    if near.len() > room {
        for (d2, id) in near.iter_mut() {
            if client.player.streamed_players.contains(*id) {
                *d2 *= SHOWN_PLAYER_NEARER * SHOWN_PLAYER_NEARER;
            }
        }
        nearest(near, room);
    }
    for &(_, id) in near.iter() {
        visible.insert(id);
    }
    visible
}

pub(super) fn enqueue_player_hide(
    addr: SocketAddr,
    client: &mut Client,
    s: &StreamSubject,
    now: Instant,
    out: &mut Vec<Send>,
) {
    match client.reliable.enqueue(now, |event_id| Outbound::PlayerStreamOut {
        id: s.id,
        player_token: s.token,
        event_id,
        last_seq: s.last_seq,
        last_shot_order: s.last_shot_order,
    }) {
        Some(pkt) => {
            client.player.owed_stream_outs.remove(s.id);
            client.player.held_clothes.remove(&s.id);
            out.push(Send::one(addr, pkt));
        }
        None => warn!(from = %addr, "reliable tx queue full - player stream-out delayed for this recipient"),
    }
}

// The droppable packets of a player's show: the traits, the skills, the nametag, the clothes, the chat bubble and the
// animation if any.
pub(super) fn player_show_size(s: &StreamSubject) -> usize {
    4 + usize::from(s.chat_bubble.is_some()) + usize::from(s.anim.is_some())
}

/// The traits of player `id` for a viewer in damage group `viewer_group`.
pub(super) fn traits_packet(
    id: u32,
    player_token: u32,
    traits: PlayerTraits,
    viewer_group: u32,
    damage_rev: u32,
    event_id: u32,
) -> Outbound {
    Outbound::PlayerTraits {
        id,
        player_token,
        event_id,
        traits,
        relation: Relation {
            rev: damage_rev,
            teammate: same_damage_group(traits.damage_group, viewer_group),
        },
    }
}

fn clothes_show(s: &StreamSubject, event_id: u32) -> Outbound {
    Outbound::PlayerClothes {
        id: s.id,
        player_token: s.token,
        event_id,
        items: s.clothes,
    }
}

/// Shows a player: the caller has made sure of `player_show_size` of room, as the snapshot goes whole or not at all (a part
/// sent without the show would reach a client the subject is not shown to, and nothing would hide it). The traits go
/// first: the client builds the copy only once it has them.
pub(super) fn enqueue_player_show(
    addr: SocketAddr,
    client: &mut Client,
    s: &StreamSubject,
    viewers: &mut Viewers,
    changes: &mut Vec<(u32, u32, bool)>,
    pass: &StreamPass,
    out: &mut Vec<Send>,
) {
    let (group, now) = (client.player.damage_group, pass.now);
    let traits = client.reliable.enqueue(now, |event_id| {
        traits_packet(s.id, s.token, s.traits, group, pass.damage_rev, event_id)
    });
    out.extend(traits.map(|pkt| Send::one(addr, pkt)));
    client.player.owed_traits.remove(s.id);
    let skills = client.reliable.enqueue(now, |event_id| Outbound::PlayerSkills {
        id: s.id,
        player_token: s.token,
        event_id,
        skills: s.skills,
    });
    out.extend(skills.map(|pkt| Send::one(addr, pkt)));
    let me = client.player.id;
    let nametag = client
        .reliable
        .enqueue(now, |event_id| s.nametag.packet(s.id, s.token, s.name, me, event_id));
    out.extend(nametag.map(|pkt| Send::one(addr, pkt)));
    client.player.owed_nametags.remove(s.id);
    if let Some(pkt) = client.reliable.enqueue(now, |event_id| clothes_show(s, event_id)) {
        client.player.held_clothes.insert(s.id, s.clothes);
        out.push(Send::one(addr, pkt));
    }
    client.player.owed_clothes.remove(s.id);
    if let Some(b) = &s.chat_bubble {
        let bubble = client.reliable.enqueue(now, |event_id| {
            chat_bubble_packet(s.id, s.token, Some(b), now, event_id)
        });
        out.extend(bubble.map(|pkt| Send::one(addr, pkt)));
    }
    client.player.owed_chat_bubbles.remove(s.id);
    if let Some((a, played)) = s.anim {
        let elapsed_ms = played.as_millis().min(u32::MAX as u128) as u32;
        let anim = client.reliable.enqueue(now, |event_id| Outbound::ApplyAnimation {
            id: s.id,
            player_token: s.token,
            event_id,
            lib: a.lib,
            name: a.name,
            delta: a.delta,
            flags: a.flags,
            time: a.time_ms,
            speed: a.speed,
            elapsed_ms,
        });
        out.extend(anim.map(|pkt| Send::one(addr, pkt)));
    }
    viewers.show_player(&mut client.player, s.id);
    changes.push((s.id, me, true));
}

/// Sends the hides of occupied vehicles that did not fit yet, each with its occupants' or not at all, oldest first.
pub(super) fn flush_occupied_hides(
    addr: SocketAddr,
    client: &mut Client,
    pass: &StreamPass,
    viewers: &mut Viewers,
    out: &mut Vec<Send>,
) {
    while let Some(batch) = client.player.owed_occupied_hides.first() {
        if client.reliable.droppable_room() < batch.players.len() + 1 {
            warn!(from = %addr, "reliable tx queue full - occupied vehicle stream-out delayed for this recipient");
            return;
        }
        let batch = client.player.owed_occupied_hides.remove(0);
        for id in batch.players {
            if let Some(s) = pass.subjects.by_id[id as usize] {
                enqueue_player_hide(addr, client, &s, pass.now, out);
            }
        }
        enqueue_vehicle_hide(addr, client, batch.vehicle, viewers, pass.now, out);
    }
}

/// Stops showing each vehicle with someone else in it together with its occupants, then shows the vehicles the client
/// should hold while its pool has room: those with someone else in it first, with their occupants, then the rest, each
/// nearest first. So a seated
/// player is never shown without its vehicle or its vehicle without it. Runs before the other streams of the pass, which
/// cannot take its room. A stop closes the relays at once and its packets go as one batch once they fit; an occupied
/// start fits the queue whole or waits for the next reconcile, after any batch still owed. A spectated occupant stays
/// shown on its own. A vehicle whose new life or model did not fit (`owed_shows`) is shown again.
pub(super) fn reconcile_vehicles(
    addr: SocketAddr,
    client: &mut Client,
    shown: &ShownVehicles,
    pass: &StreamPass,
    viewers: &mut Viewers,
    changes: &mut Vec<(u32, u32, bool)>,
    out: &mut Vec<Send>,
) {
    let me = client.player.id;
    let spectated = spectated_by(client);
    let moving = |client: &Client, v: &Vehicle, show: bool| -> Vec<StreamSubject> {
        v.occupants
            .iter()
            .flatten()
            .filter(|&&id| id != me && client.player.streamed_players.contains(id) != show && spectated != Some(id))
            .filter_map(|&id| pass.subjects.by_id[id as usize])
            .collect()
    };
    // Every stop first, so no start takes the room of its packets; in the order of the vehicles of the pass.
    let mut stops: Vec<usize> = client
        .player
        .streamed_vehicles
        .iter()
        .filter(|id| !shown.contains(id))
        .filter_map(|&id| pass.vehicles.index_of(id))
        .filter(|&i| seats_another(&pass.vehicles[i], me))
        .collect();
    stops.sort_unstable();
    for v in stops.into_iter().map(|i| &pass.vehicles[i]) {
        let leaving = moving(client, v, false);
        for s in &leaving {
            viewers.hide_player(&mut client.player, s.id);
            client.player.owed_stream_outs.insert(s.id);
            changes.push((s.id, me, false));
        }
        viewers.hide_vehicle(&mut client.player, v.id);
        client.player.owed_shows.remove(&v.id);
        client.player.owed_occupied_hides.push(OwedOccupiedHide {
            vehicle: v.id,
            players: leaving.iter().map(|s| s.id).collect(),
        });
    }
    flush_occupied_hides(addr, client, pass, viewers, out);
    // The occupied first, then the rest, each nearest first: a seated pair's show is never left without room.
    let occupied_hides_owed = !client.player.owed_occupied_hides.is_empty();
    for occupied in [true, false] {
        for v in shown.order.iter().map(|&i| &pass.vehicles[i]) {
            if seats_another(v, me) != occupied || (occupied && occupied_hides_owed) {
                continue;
            }
            let held = client.player.streamed_vehicles.contains(&v.id);
            let hide_owed = client.player.owed_occupied_hides.iter().any(|b| b.vehicle == v.id);
            if (held && !client.player.owed_shows.contains(&v.id)) || hide_owed {
                continue;
            }
            if !held && !vehicle_room(client) {
                return;
            }
            if !occupied {
                enqueue_vehicle_show(addr, client, v, pass, viewers, out);
                continue;
            }
            let coming = moving(client, v, true);
            let needed: usize = 1 + coming
                .iter()
                .map(|s| player_show_size(s) + usize::from(client.player.owed_stream_outs.contains(s.id)))
                .sum::<usize>();
            if client.reliable.droppable_room() < needed {
                warn!(from = %addr, "reliable tx queue full - occupied vehicle stream-in delayed for this recipient");
                continue;
            }
            // Players before the vehicle: its show carries their seats.
            for s in &coming {
                if client.player.owed_stream_outs.contains(s.id) {
                    enqueue_player_hide(addr, client, s, pass.now, out);
                }
                enqueue_player_show(addr, client, s, viewers, changes, pass, out);
            }
            enqueue_vehicle_show(addr, client, v, pass, viewers, out);
        }
    }
}

/// Reconciles the players shown to a client (`visible_players`). A show is the subject's state snapshot (skills, current
/// animation; the puppet itself appears with the next relayed frame), a hide is `PlayerStreamOut`. Membership in
/// `streamed_players` gates the relays, so it follows visibility at once; only the packets wait for queue room and are
/// retried by the next reconcile, like the pickup and vehicle streams. Each change of the set lands in `changes`.
pub(super) fn reconcile_client_players(
    addr: SocketAddr,
    client: &mut Client,
    pass: &StreamPass,
    visible: PlayerSet,
    viewers: &mut Viewers,
    changes: &mut Vec<(u32, u32, bool)>,
    out: &mut Vec<Send>,
) {
    let (subjects, now) = (pass.subjects, pass.now);
    for id in client.player.streamed_players.without(&visible).iter() {
        viewers.hide_player(&mut client.player, id);
        client.player.owed_stream_outs.insert(id);
        changes.push((id, client.player.id, false));
    }
    let mut batched = PlayerSet::default();
    for id in client.player.owed_occupied_hides.iter().flat_map(|b| &b.players) {
        batched.insert(*id);
    }
    for id in client.player.owed_stream_outs.without(&batched).iter() {
        // Gone: `PlayerLeave` retires it. One shown again still gets its hide, first: what happened to it unseen reaches
        // the client only as a new puppet (docs/protocol/README.md, Player streaming).
        let Some(s) = subjects.by_id[id as usize] else {
            client.player.owed_stream_outs.remove(id);
            continue;
        };
        enqueue_player_hide(addr, client, &s, now, out);
    }

    for id in visible
        .without(&client.player.streamed_players)
        .without(&client.player.owed_stream_outs)
        .iter()
    {
        let Some(s) = subjects.by_id[id as usize] else {
            continue;
        };
        if client.reliable.droppable_room() < player_show_size(&s) {
            warn!(from = %addr, "reliable tx queue full - player stream-in delayed for this recipient");
            continue;
        }
        enqueue_player_show(addr, client, &s, viewers, changes, pass, out);
    }

    for id in client.player.owed_traits.iter() {
        // No longer shown: the next show carries the traits.
        let Some(s) = subjects.by_id[id as usize].filter(|_| client.player.streamed_players.contains(id)) else {
            client.player.owed_traits.remove(id);
            continue;
        };
        let group = client.player.damage_group;
        match client.reliable.enqueue(now, |event_id| {
            traits_packet(s.id, s.token, s.traits, group, pass.damage_rev, event_id)
        }) {
            Some(pkt) => {
                client.player.owed_traits.remove(id);
                out.push(Send::one(addr, pkt));
            }
            None => warn!(from = %addr, "reliable tx queue full - player traits delayed for this recipient"),
        }
    }

    for id in client.player.owed_nametags.iter() {
        // No longer shown: the next show carries the state.
        let Some(s) = subjects.by_id[id as usize].filter(|_| client.player.streamed_players.contains(id)) else {
            client.player.owed_nametags.remove(id);
            continue;
        };
        let me = client.player.id;
        match client
            .reliable
            .enqueue(now, |event_id| s.nametag.packet(s.id, s.token, s.name, me, event_id))
        {
            Some(pkt) => {
                client.player.owed_nametags.remove(id);
                out.push(Send::one(addr, pkt));
            }
            None => warn!(from = %addr, "reliable tx queue full - nametag delayed for this recipient"),
        }
    }

    for id in client.player.owed_clothes.iter() {
        // No longer shown: the next show carries the outfit.
        let Some(s) = subjects.by_id[id as usize].filter(|_| client.player.streamed_players.contains(id)) else {
            client.player.owed_clothes.remove(id);
            continue;
        };
        match client.reliable.enqueue(now, |event_id| clothes_show(&s, event_id)) {
            Some(pkt) => {
                client.player.owed_clothes.remove(id);
                client.player.held_clothes.insert(id, s.clothes);
                out.push(Send::one(addr, pkt));
            }
            None => warn!(from = %addr, "reliable tx queue full - clothes delayed for this recipient"),
        }
    }

    for id in client.player.owed_chat_bubbles.iter() {
        // No longer shown: the next show carries the state.
        let Some(s) = subjects.by_id[id as usize].filter(|_| client.player.streamed_players.contains(id)) else {
            client.player.owed_chat_bubbles.remove(id);
            continue;
        };
        let bubble = client.reliable.enqueue(now, |event_id| {
            chat_bubble_packet(s.id, s.token, s.chat_bubble.as_ref(), now, event_id)
        });
        match bubble {
            Some(pkt) => {
                client.player.owed_chat_bubbles.remove(id);
                out.push(Send::one(addr, pkt));
            }
            None => warn!(from = %addr, "reliable tx queue full - chat bubble delayed for this recipient"),
        }
    }
}

/// Reconciles a client's player list with what `scope` gives it: after its streamed players of the pass, which the
/// `Stream` scope reads. A new row leaves half the queue to the world and the chat, so a full server's list arrives over a
/// few reconciles; a row that does not fit is retried by the next one.
pub(super) fn reconcile_player_list(
    addr: SocketAddr,
    client: &mut Client,
    subjects: &StreamSubjects,
    scope: PlayerListScope,
    now: Instant,
    out: &mut Vec<Send>,
) {
    let mut wanted = match scope {
        PlayerListScope::All => subjects.everyone,
        PlayerListScope::World => subjects
            .in_world
            .get(&client.player.scope.virtual_world)
            .copied()
            .unwrap_or_default(),
        PlayerListScope::Stream => client.player.streamed_players,
    };
    wanted.remove(client.player.id);

    for id in client.player.listed_players.without(&wanted).iter() {
        client.player.listed_players.remove(id);
        client.player.owed_unlists.insert(id);
    }
    for id in client.player.owed_unlists.iter() {
        let unlist = client.reliable.enqueue(now, |event_id| Outbound::PlayerListEntry {
            id,
            event_id,
            listed: false,
            name: [0; NAME_LEN],
            color: PLAYER_COLOR_DEFAULT,
        });
        let Some(pkt) = unlist else {
            warn!(from = %addr, "reliable tx queue full - player list removal delayed for this recipient");
            break;
        };
        client.player.owed_unlists.remove(id);
        out.push(Send::one(addr, pkt));
    }
    for id in wanted
        .without(&client.player.listed_players)
        .without(&client.player.owed_unlists)
        .iter()
    {
        let Some(s) = subjects.by_id[id as usize] else {
            continue;
        };
        if client.reliable.droppable_room() <= MAX_PENDING_RELIABLE / 2 {
            break;
        }
        let row = client.reliable.enqueue(now, |event_id| Outbound::PlayerListEntry {
            id,
            event_id,
            listed: true,
            name: s.name,
            color: s.nametag.color,
        });
        out.extend(row.map(|pkt| Send::one(addr, pkt)));
        client.player.listed_players.insert(id);
    }
    for id in client.player.owed_list_rows.iter() {
        // A row listed later carries the color by itself.
        let has_row = id == client.player.id || client.player.listed_players.contains(id);
        let Some(s) = subjects.by_id[id as usize].filter(|_| has_row) else {
            client.player.owed_list_rows.remove(id);
            continue;
        };
        let row = client.reliable.enqueue(now, |event_id| Outbound::PlayerListEntry {
            id,
            event_id,
            listed: true,
            name: s.name,
            color: s.nametag.color,
        });
        let Some(pkt) = row else {
            warn!(from = %addr, "reliable tx queue full - player list row delayed for this recipient");
            break;
        };
        client.player.owed_list_rows.remove(id);
        out.push(Send::one(addr, pkt));
    }
}

pub(super) fn enqueue_vehicle_hide(
    addr: SocketAddr,
    client: &mut Client,
    id: u32,
    viewers: &mut Viewers,
    now: Instant,
    out: &mut Vec<Send>,
) {
    match client
        .reliable
        .enqueue(now, |event_id| vehicle_hide_event(event_id, id))
    {
        Some(pkt) => {
            viewers.hide_vehicle(&mut client.player, id);
            client.player.owed_shows.remove(&id);
            out.push(Send::one(addr, pkt));
        }
        None => warn!(from = %addr, "reliable tx queue full - vehicle stream-out dropped for this recipient"),
    }
}

/// Shows a vehicle, followed by a warp `VehicleOccupancy` per occupant so late observers see them seated.
pub(super) fn enqueue_vehicle_show(
    addr: SocketAddr,
    client: &mut Client,
    v: &Vehicle,
    pass: &StreamPass,
    viewers: &mut Viewers,
    out: &mut Vec<Send>,
) {
    let now = pass.now;
    let mine = client.player.vehicle_params.get(&v.id).copied();
    // An owed show of a vehicle the client holds: its copy may be of another model (ADR 0105).
    let held = client.player.streamed_vehicles.contains(&v.id);
    match client
        .reliable
        .enqueue(now, |event_id| vehicle_event(event_id, *v, mine.as_ref()))
    {
        Some(pkt) => {
            viewers.show_vehicle(&mut client.player, v.id);
            client.player.owed_shows.remove(&v.id);
            out.push(Send::one(addr, pkt));
        }
        None => {
            warn!(from = %addr, "reliable tx queue full - vehicle stream-in dropped for this recipient");
            return;
        }
    }
    // The show is retried while it does not fit, but nothing repeats the tuning and the seats that follow it:
    // they go critical (ADR 0017).
    enqueue_after_show(&mut client.reliable, now, addr, v, held, out);
    for (seat, occupant) in v.occupants.iter().enumerate() {
        let Some(player_id) = *occupant else { continue };
        let token = pass.tokens.get(&player_id).copied().unwrap_or(0);
        match client.reliable.enqueue_critical(now, |event_id| {
            occupancy_event(event_id, v.id, player_id, token, seat as u8, OCCUPANCY_WARP)
        }) {
            Some(pkt) => out.push(Send::one(addr, pkt)),
            None => {
                warn!(from = %addr, "reliable lane overflowed - vehicle occupant snapshot not queued, the link is torn down")
            }
        }
    }
}

/// Reconciles a client's streamed vehicles with `shown` (`shown_vehicles`), same best-effort contract as
/// `reconcile_client`. One with someone else in it moves with its occupants instead (`reconcile_vehicles`).
/// Hides the unoccupied vehicles a client holds and should not; the occupied pass hides its own with their seats. Runs
/// before any show of the pass, so a vehicle that takes another's place finds room in the client's pool.
pub(super) fn hide_stale_vehicles(
    addr: SocketAddr,
    client: &mut Client,
    shown: &ShownVehicles,
    pass: &StreamPass,
    viewers: &mut Viewers,
    out: &mut Vec<Send>,
) {
    let me = client.player.id;
    let stale: Vec<u32> = client
        .player
        .streamed_vehicles
        .iter()
        .copied()
        .filter(|&id| !shown.contains(&id) && !pass.vehicles.get(id).is_some_and(|v| seats_another(v, me)))
        .collect();
    for id in stale {
        enqueue_vehicle_hide(addr, client, id, viewers, pass.now, out);
    }
}

/// Reconciles a client's streamed pickups with what is visible NOW (active, shown to it, in range, same scope): show newly
/// visible, hide the rest. The set changes only when the reliable enqueue succeeds, so a full queue just retries next
/// time.
#[allow(clippy::too_many_arguments)]
pub(super) fn reconcile_client(
    addr: SocketAddr,
    client: &mut Client,
    center: [f32; 3],
    pickups: &[Pickup],
    grid: &Grid,
    candidates: &mut Vec<u32>,
    now: Instant,
    out: &mut Vec<Send>,
) {
    let near = shown_pickups(pickups, grid, client.player.id, client.player.scope, center, candidates);
    let wanted: HashSet<u32> = near.iter().map(|(_, (id, _))| *id).collect();

    // Hides: streamed ids no longer visible (out of range, deactivated, hidden, or the pickup is gone). Collect first to
    // release the immutable borrow of `streamed` before mutating it below.
    let stale: Vec<u32> = client
        .player
        .streamed
        .keys()
        .copied()
        .filter(|id| !wanted.contains(id))
        .collect();
    for id in stale {
        match client.reliable.enqueue(now, |event_id| pickup_hide_event(event_id, id)) {
            Some(pkt) => {
                client.player.streamed.remove(&id);
                out.push(Send::one(addr, pkt));
            }
            None => warn!(from = %addr, "reliable tx queue full - pickup stream-out dropped for this recipient"),
        }
    }

    // Shows: wanted pickups not yet streamed to this client, or whose copy holds an older revision, nearest first.
    // Collect first for the same borrow reason.
    let fresh: Vec<&Pickup> = near
        .iter()
        .map(|(_, (_, i))| &pickups[*i])
        .filter(|p| client.player.streamed.get(&p.id) != Some(&Some(p.rev)))
        .collect();
    for p in fresh {
        match client.reliable.enqueue(now, |event_id| pickup_event(event_id, p, true)) {
            Some(pkt) => {
                client.player.streamed.insert(p.id, Some(p.rev));
                out.push(Send::one(addr, pkt));
            }
            None => warn!(from = %addr, "reliable tx queue full - pickup stream-in dropped for this recipient"),
        }
    }
}

/// The viewers one part of the tick reconciles: those whose player id leaves remainder `index` divided by `count`
/// (ADR 0035).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TickPart {
    pub(crate) index: u32,
    pub(crate) count: u32,
}

impl TickPart {
    /// Every viewer in one part: the whole tick in one step.
    pub(crate) const WHOLE: TickPart = TickPart { index: 0, count: 1 };

    fn holds(self, id: u32) -> bool {
        id % self.count == self.index
    }
}

/// Which viewers a streaming pass brings up to date.
#[derive(Clone, Copy)]
enum PassScope {
    /// Every viewer: after a change whose reach the pass cannot tell.
    All,
    /// The viewers of the tick's part whose own state or surroundings changed since the last pass of every viewer or of
    /// the tick, those a change touched while other parts ran, and those a pass left work to (`ViewerStream`).
    Changed(TickPart),
    /// The players that joined and the viewers that can see them; and every viewer's player list.
    Joined(PlayerSet),
}

/// The streaming pass the changes of a resource dispatch want, deferred to its end.
#[derive(Default)]
enum Wanted {
    #[default]
    Nothing,
    Joined(PlayerSet),
    All,
}

impl Wanted {
    fn join(&mut self, id: u32) {
        match self {
            Wanted::Nothing => {
                let mut joined = PlayerSet::default();
                joined.insert(id);
                *self = Wanted::Joined(joined);
            }
            Wanted::Joined(joined) => joined.insert(id),
            Wanted::All => {}
        }
    }
}

/// The streaming pass of one resource dispatch, deferred to its end (`Roster::begin_stream_batch`).
#[derive(Default)]
pub(crate) struct StreamBatch {
    active: bool,
    // What the changes so far want of a pass that has not run yet.
    wanted: Wanted,
    // The sends of a pass run early (`flush_stream_batch`), ahead of the change that needed it.
    flushed: Vec<Send>,
}

/// What a viewer's last reconcile read of the viewer itself, and whether it left work to a later pass: the tick's pass
/// skips a viewer whose own state is as it was, that is owed nothing and near which nothing changed.
#[derive(Default)]
pub(super) struct ViewerStream {
    key: Option<ViewerKey>,
    settled: bool,
}

// What a viewer's reconcile reads of the viewer itself and can change without a pass of every viewer.
#[derive(Clone, Copy, PartialEq)]
struct ViewerKey {
    center: [u32; 3],
    scope: WorldScope,
    spawned: bool,
    seat: Option<u32>,
    spectated: Option<u32>,
    spectated_vehicle: Option<u32>,
}

impl ViewerKey {
    fn of(c: &Client, center: [f32; 3], subjects: &StreamSubjects, vehicles: &VehicleTable) -> Self {
        Self {
            center: center.map(f32::to_bits),
            scope: c.player.scope,
            spawned: c.player.spawned,
            seat: subjects.seated_in[c.player.id as usize].map(|i| vehicles[i].id),
            spectated: spectated_by(c),
            spectated_vehicle: spectated_vehicle(c),
        }
    }
}

// Queue room a reconcile leaves its viewer for that viewer to count as settled: every stream refuses only with less, so
// with more left at the end nothing was refused on the way.
const SETTLED_ROOM: usize = MAX_PENDING_RELIABLE / 2;

// Whether a pass with the same world would still have something to send `c` or to wait for: what a change could not
// send it yet, a camera move or spawn grant under way, a water level, world gravity, world properties, ceilings, game speed or body
// gravity not applied for sure, traffic lights not sent, a zone or form to send again. Read when its reconcile ends and again at the tick, as a change between them may
// leave it owed.
fn owes(c: &Client, world: &WorldElements) -> bool {
    let p = &c.player;
    let gravity = p
        .own_gravity
        .or_else(|| c.shown_elements.world_gravity())
        .unwrap_or(DEFAULT_GRAVITY);
    !(p.owed_stream_outs.is_empty()
        && p.owed_nametags.is_empty()
        && p.owed_clothes.is_empty()
        && p.owed_chat_bubbles.is_empty()
        && p.owed_traits.is_empty()
        && p.owed_occupied_hides.is_empty()
        && p.owed_shows.is_empty()
        && p.camera_move.is_none()
        && c.held_spawn_grant.is_none()
        && c.shown_elements.settled_with(
            world.sea_level(p.scope),
            world.world_gravity(p.scope),
            world.world_properties(p.scope),
            world.world_ceilings(p.scope),
            world.world_game_speed(p.scope),
            world.traffic_lights(p.scope),
        )
        && p.gravity.to_bits() == gravity.to_bits())
}

impl Roster {
    /// Defers every streaming pass until `end_stream_batch`: a resource callback that moves 30 players or creates 100
    /// entities pays for one pass, not one per change. Inside a batch the streamed sets lag the world, so whatever reads
    /// them calls `flush_stream_batch` first: the resource dispatch does it before every action but entity creation and
    /// removal, world changes, joins and the reads that do not consult the shown sets (ADR 0035); the checks below that
    /// can run inside a batch do it themselves.
    pub(crate) fn stream_batch_active(&self) -> bool {
        self.stream_batch.active
    }

    pub(crate) fn begin_stream_batch(&mut self) {
        debug_assert!(!self.stream_batch.active, "stream batches do not nest");
        self.stream_batch.active = true;
    }

    /// Ends the batch: the sends of any early pass, the dispatch's draw distance, model hours, model physics, surface and
    /// handling changes, then the deferred pass, so the objects it shows come after their models' distances, hours and
    /// physics.
    pub(crate) fn end_stream_batch(&mut self) -> Vec<Send> {
        let mut out = std::mem::take(&mut self.stream_batch.flushed);
        let wanted = std::mem::take(&mut self.stream_batch.wanted);
        self.stream_batch.active = false;
        out.extend(self.flush_draw_distance_changes());
        out.extend(self.flush_model_hours_changes());
        out.extend(self.flush_model_physics_changes());
        out.extend(self.flush_surface_changes());
        out.extend(self.flush_handling_changes());
        let pass = self.wanted_pass(wanted);
        // A mass change streams thousands of packets: moved, not copied into a new buffer, when nothing came before.
        if out.is_empty() {
            out = pass;
        } else {
            out.extend(pass);
        }
        out
    }

    /// Runs a deferred pass now, for a check that reads the streamed sets. Its sends wait in the batch
    /// (`take_flushed_streams`), so a change that fails after it loses none of them.
    pub(crate) fn flush_stream_batch(&mut self) {
        let wanted = std::mem::take(&mut self.stream_batch.wanted);
        if !matches!(wanted, Wanted::Nothing) {
            // The objects this pass shows come after their models' distances, hours and physics, as at the end of the
            // batch.
            let distances = self.flush_draw_distance_changes();
            self.stream_batch.flushed.extend(distances);
            let hours = self.flush_model_hours_changes();
            self.stream_batch.flushed.extend(hours);
            let physics = self.flush_model_physics_changes();
            self.stream_batch.flushed.extend(physics);
            let surfaces = self.flush_surface_changes();
            self.stream_batch.flushed.extend(surfaces);
            let out = self.wanted_pass(wanted);
            self.stream_batch.flushed.extend(out);
        }
    }

    /// The sends of the early passes so far; the caller puts them before the sends of the change that ran them.
    pub(crate) fn take_flushed_streams(&mut self) -> Vec<Send> {
        std::mem::take(&mut self.stream_batch.flushed)
    }

    fn wanted_pass(&mut self, wanted: Wanted) -> Vec<Send> {
        match wanted {
            Wanted::Nothing => Vec::new(),
            Wanted::Joined(joined) => self.streaming_pass(PassScope::Joined(joined)),
            Wanted::All => self.streaming_pass(PassScope::All),
        }
    }

    /// Streams a just-joined player in both directions: the pickups, vehicles and players it sees, and itself to the players
    /// that see its place; every player list gets its row. Its last-known position is seeded to `spawn` first (it will
    /// appear there), so the snapshot and the following tick deltas match where it really is. Inside a stream batch the
    /// joins share one pass at its end.
    pub(crate) fn stream_on_join(&mut self, addr: SocketAddr, spawn: [f32; 3]) -> Vec<Send> {
        let Some(c) = self.clients.get_mut(&addr) else {
            return Vec::new();
        };
        c.player.last_pos = spawn;
        c.player.freeze_anchor = spawn;
        let id = c.player.id;
        if self.stream_batch.active {
            self.stream_batch.wanted.join(id);
            return Vec::new();
        }
        let mut joined = PlayerSet::default();
        joined.insert(id);
        self.streaming_pass(PassScope::Joined(joined))
    }

    /// Reconciles what EVERY connected player is shown against current visibility, returning the show/hide sends.
    /// Idempotent — a player already at the right set produces nothing — so it is safe to call after any change of what
    /// streams. Inside a stream batch it settles only the authoritative state the next change may check (lost spectates,
    /// the holds of frozen drivers) and defers the rest.
    pub(crate) fn reconcile_streaming(&mut self) -> Vec<Send> {
        if self.stream_batch.active {
            self.stream_batch.wanted = Wanted::All;
            return self.settle_holds();
        }
        self.streaming_pass(PassScope::All)
    }

    /// The periodic pass, which follows what moves between the other passes: only the viewers of `part` whose own state or
    /// surroundings changed since the last pass of every viewer or of the tick, and those left owed.
    pub(crate) fn stream_changes(&mut self, part: TickPart) -> Vec<Send> {
        debug_assert!(!self.stream_batch.active, "the tick runs outside resource dispatches");
        self.streaming_pass(PassScope::Changed(part))
    }

    // Ends the spectates whose target is gone from the spectator's world, holds the vehicles of frozen drivers and gives
    // every vehicle the ghost mode of the player who moves it.
    fn settle_holds(&mut self) -> Vec<Send> {
        let now = self.now;
        let mut out = self.end_lost_spectates(now);
        out.extend(self.sync_vehicle_holds());
        out.extend(self.sync_vehicle_ghosts());
        out
    }

    // Turns the traits and damage groups changed since the last pass into what each viewer is owed: the traits of a
    // changed player shown to it, and after its own group changed, those of every player shown to it.
    fn owe_changed_traits(&mut self) {
        let mut changed = PlayerSet::default();
        for c in self.clients.values_mut() {
            if std::mem::take(&mut c.player.traits_dirty) {
                changed.insert(c.player.id);
            }
            if std::mem::take(&mut c.player.regrouped) {
                let shown = c.player.streamed_players;
                c.player.owed_traits.extend(&shown);
            }
        }
        if changed.is_empty() {
            return;
        }
        for c in self.clients.values_mut() {
            let owed = c.player.streamed_players.intersection(&changed);
            c.player.owed_traits.extend(&owed);
        }
    }

    /// Sends the current traits of player `id` on the critical lane edge to every client its copy may stand at: the
    /// player is shown to it or its hide still waits for room.
    pub(super) fn send_traits_to_viewers_critical(&mut self, id: u32) -> Vec<Send> {
        let now = self.now;
        let damage_rev = self.damage_rev;
        let Some((token, traits)) = self.clients.by_id(id).map(|c| (c.conn.token, c.player.traits())) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (&addr, viewer) in self.clients.iter_mut() {
            let p = &viewer.player;
            let held = p.streamed_players.contains(id)
                || p.owed_stream_outs.contains(id)
                || p.owed_occupied_hides.iter().any(|b| b.players.contains(&id));
            if p.id == id || !held {
                continue;
            }
            let group = p.damage_group;
            if let Some(pkt) = viewer.reliable.enqueue_critical(now, |event_id| {
                traits_packet(id, token, traits, group, damage_rev, event_id)
            }) {
                viewer.player.owed_traits.remove(id);
                out.push(Send::one(addr, pkt));
            }
        }
        out
    }

    fn streaming_pass(&mut self, scope: PassScope) -> Vec<Send> {
        let mut scratch = self.stream_scratch.take().unwrap_or_default();
        let out = self.stream_with(&mut scratch, scope);
        self.stream_scratch = Some(scratch);
        out
    }

    fn stream_with(&mut self, scratch: &mut StreamScratch, scope: PassScope) -> Vec<Send> {
        self.owe_changed_traits();
        // Before any viewer: a sound goes with its entity, however that was removed.
        let mut sounds = std::mem::take(&mut self.sounds);
        sounds.prune(|e| self.sound_entity_exists(e));
        self.sounds = sounds;
        let now = self.now;
        let holds = self.settle_holds();
        let StreamScratch {
            subjects,
            tokens,
            entities,
            parents: object_parents,
            vehicles: vehicle_grid,
            pickups: pickup_grid,
            objects: placed_objects,
            labels: placed_labels,
            actors: placed_actors,
            effects: placed_effects,
            sounds: placed_sounds,
            world_weapons: placed_world_weapons,
            centers,
            viewer_grid,
            footprints,
            baseline,
            dirt,
            candidates,
            nearest_players,
        } = scratch;
        tokens.clear();
        tokens.extend(self.clients.values().map(|c| (c.player.id, c.conn.token)));
        subjects.clear();
        subjects.show_distance =
            PLAYER_STREAM_DISTANCE.max(self.weapon_properties.longest_mode_ray() + PLAYER_STREAM_RAY_MARGIN);
        for c in self.clients.values() {
            let id = c.player.id;
            subjects.by_id[id as usize] = Some(StreamSubject {
                id,
                token: c.conn.token,
                last_seq: c.player.last_sync_seq.unwrap_or(0),
                last_shot_order: c.player.combat.relayed_shot_order(),
                skills: c.player.skills,
                anim: c.player.playing_anim(now),
                nametag: c.player.nametag,
                clothes: c.player.clothes,
                traits: c.player.traits(),
                chat_bubble: c.player.chat_bubble.filter(|b| b.expires_at > now),
                name: c.player.name,
            });
            subjects.everyone.insert(id);
            if c.player.spawned {
                subjects.spawned.insert(id);
            }
            subjects
                .in_world
                .entry(c.player.scope.virtual_world)
                .or_default()
                .insert(id);
            if !c.player.is_hidden() {
                subjects.scope_of[id as usize] = Some(c.player.scope);
                subjects.grid.insert(c.player.scope, c.player.last_pos, id);
            }
            subjects.pos[id as usize] = c.player.last_pos;
        }
        for (i, v) in self.vehicles.iter().enumerate() {
            for id in v.occupants.iter().flatten() {
                subjects.seated_in[*id as usize] = Some(i);
            }
        }
        let subjects = &*subjects;
        fill_vehicle_grid(vehicle_grid, &self.vehicles);
        fill_pickup_grid(pickup_grid, &self.pickups);
        entities.players.clear();
        entities.players.extend(
            self.clients
                .values()
                .map(|c| (c.player.id, (c.player.last_pos, c.player.scope))),
        );
        entities.vehicles.clear();
        entities
            .vehicles
            .extend(self.vehicles.iter().map(|v| (v.id, (v.pos, v.scope))));
        entities.spawned_players = subjects.spawned;
        let entities = &*entities;
        self.world_elements.refresh_blips(entities, now);
        self.world_elements.refresh_markers(entities, now);
        self.object_parents_into(object_parents);
        let object_parents = &*object_parents;
        self.objects.places_into(object_parents, now, placed_objects);
        let placed_objects = &*placed_objects;
        let objects = &self.objects;
        let actors = &self.actors;
        let effects = &self.effects;
        let sounds = &self.sounds;
        let world_weapons = &self.world_weapons;
        let primitives = &self.world_elements;
        primitives.place_labels(entities, placed_labels);
        actors.places_into(&entities.vehicles, placed_actors);
        effects.places_into(entities, now, placed_effects);
        world_weapons.places_into(placed_world_weapons);
        sounds.places_into(
            |entity| match entity {
                SoundEntity::Player(id) => object_parents.players.get(&id).copied(),
                SoundEntity::Vehicle(id) => object_parents.vehicles.get(&id).copied(),
                SoundEntity::Object(id) => objects.world_place(id, object_parents, now),
                SoundEntity::Actor(id) => actors.world_place(id, &object_parents.vehicles),
            },
            placed_sounds,
        );
        let (placed_labels, placed_actors, placed_effects, placed_sounds, placed_world_weapons) = (
            &*placed_labels,
            &*placed_actors,
            &*placed_effects,
            &*placed_sounds,
            &*placed_world_weapons,
        );

        // Where each viewer looks from, once its camera moved on to now.
        for c in self.clients.values_mut() {
            if let Some(m) = &mut c.player.camera_move {
                let live = c
                    .player
                    .last_frame_at
                    .is_some_and(|t| now.saturating_duration_since(t) <= CAMERA_MOVE_FRAME_WINDOW);
                m.advance(live && c.reliable.acked(m.event_id), now);
            }
            let center = c.player.stream_center(&entities.players, &entities.vehicles);
            centers[c.player.id as usize] = center;
            c.player.pass_center = center;
        }
        // `moved`: the viewers of other parts that look from elsewhere than at their last reconcile. The diff marks
        // them by where they look from now, so one that goes away and comes back before its part would miss what
        // changed near it meanwhile; they stay owed until their part instead.
        let mut moved = PlayerSet::default();
        let dirty = match scope {
            PassScope::All => subjects.everyone,
            PassScope::Joined(joined) => {
                fill_viewer_grid(viewer_grid, &self.clients, centers);
                let reach = subjects.show_distance + PLAYER_HIDE_MARGIN;
                let mut dirty = joined;
                for id in joined.iter() {
                    if let Some(scope) = subjects.scope_of[id as usize] {
                        let pos = subjects.pos[id as usize];
                        mark_near(viewer_grid, centers, scope, pos, reach, candidates, &mut dirty);
                    }
                }
                dirty
            }
            PassScope::Changed(part) => {
                fill_viewer_grid(viewer_grid, &self.clients, centers);
                let mut dirty = PlayerSet::default();
                for c in self.clients.values() {
                    let key = ViewerKey::of(c, centers[c.player.id as usize], subjects, &self.vehicles);
                    if !part.holds(c.player.id) {
                        if c.stream.key != Some(key) {
                            moved.insert(c.player.id);
                        }
                    } else if !c.stream.settled || c.stream.key != Some(key) || owes(c, &self.world_elements) {
                        dirty.insert(c.player.id);
                    }
                }
                dirty
            }
        };
        // The footprints of this pass, against which the next tick tells what changed. A join pass leaves the last
        // ones: the viewers it brought up to date are owed a pass of the tick.
        let dirty = if matches!(scope, PassScope::Joined(_)) {
            dirty
        } else {
            footprints.clear();
            for c in self.clients.values() {
                let p = &c.player;
                let stamp = u64::from(p.is_hidden()) << 1
                    | u64::from(p.spawned)
                    | subjects.seated_in[p.id as usize].map_or(0, |i| u64::from(self.vehicles[i].id) + 1) << 2;
                let reach = subjects.show_distance + PLAYER_HIDE_MARGIN;
                let footprint = Footprint {
                    scope: p.scope,
                    pos: p.last_pos,
                    reach,
                    stamp,
                };
                footprints.add(Kind::Player, p.id, footprint);
            }
            for v in self.vehicles.iter() {
                let footprint = Footprint {
                    scope: v.scope,
                    pos: v.pos,
                    reach: VEHICLE_STREAM_DISTANCE,
                    stamp: u64::from(v.seats_rev),
                };
                footprints.add(Kind::Vehicle, v.id, footprint);
            }
            for p in self.pickups.iter().filter(|p| p.active) {
                let footprint = Footprint {
                    scope: p.scope,
                    pos: p.pos,
                    reach: PICKUP_STREAM_DISTANCE,
                    stamp: u64::from(p.rev),
                };
                footprints.add(Kind::Pickup, p.id, footprint);
            }
            objects.footprints(placed_objects, footprints);
            primitives.footprints(entities, placed_labels, footprints);
            actors.footprints(placed_actors, footprints);
            effects.footprints(placed_effects, footprints);
            sounds.footprints(placed_sounds, footprints);
            world_weapons.footprints(placed_world_weapons, footprints);
            let mut dirty = dirty;
            if let PassScope::Changed(part) = scope {
                // Every viewer the changes since the last part touched; those of other parts stay owed until theirs.
                let mut touched = baseline.owed.intersection(&subjects.everyone);
                touched.extend(&moved);
                if baseline.show_distance.to_bits() != subjects.show_distance.to_bits() {
                    touched = subjects.everyone;
                } else if !subjects.everyone.without(&dirty).without(&touched).is_empty() {
                    dirt.clear();
                    footprints.changes(&baseline.footprints, |was, now| {
                        for f in [was, now].into_iter().flatten() {
                            dirt.add(f);
                        }
                    });
                    dirt.mark(viewer_grid, &self.clients, candidates, &mut touched);
                }
                let mut members = PlayerSet::default();
                for id in subjects.everyone.iter().filter(|&id| part.holds(id)) {
                    members.insert(id);
                }
                dirty.extend(&touched.intersection(&members));
                baseline.owed = touched.without(&members);
            } else {
                baseline.owed = PlayerSet::default();
            }
            std::mem::swap(footprints, &mut baseline.footprints);
            baseline.show_distance = subjects.show_distance;
            dirty
        };

        let pickups = &self.pickups;
        let vehicles = &self.vehicles;
        let viewers = &mut self.viewers;
        let colshapes = &self.colshapes;
        let mut stream_changes = Vec::new();
        let changes = &mut stream_changes;
        let list_scope = self.player_list_scope;
        let pass = StreamPass {
            subjects,
            vehicles,
            tokens,
            damage_rev: self.damage_rev,
            now,
        };
        let joining = matches!(scope, PassScope::Joined(_));
        let mut out = holds;
        for (&addr, c) in self.clients.iter_mut() {
            let reconciles = dirty.contains(c.player.id);
            let center = centers[c.player.id as usize];
            if reconciles {
                reconcile_client(addr, c, center, pickups, pickup_grid, candidates, now, &mut out);
                let shown = shown_vehicles(
                    vehicles,
                    vehicle_grid,
                    c.player.id,
                    c.player.scope,
                    center,
                    spectated_vehicle(c),
                    candidates,
                );
                hide_stale_vehicles(addr, c, &shown, &pass, viewers, &mut out);
                reconcile_vehicles(addr, c, &shown, &pass, viewers, changes, &mut out);
                let visible = visible_players(c, subjects, center, vehicles, candidates, nearest_players);
                reconcile_client_players(addr, c, &pass, visible, viewers, changes, &mut out);
                // After them: an attached label follows its entity's stream of this pass.
                let viewer = Viewer {
                    id: c.player.id,
                    pos: center,
                    scope: c.player.scope,
                    streamed_players: &c.player.streamed_players,
                    streamed_vehicles: &c.player.streamed_vehicles,
                    world_gravity_held: c.player.own_gravity.is_none() && c.player.next_physics_rev().is_none(),
                };
                primitives.reconcile(
                    viewer,
                    entities,
                    placed_labels,
                    candidates,
                    &mut c.shown_elements,
                    &mut c.reliable,
                    addr,
                    now,
                    &mut out,
                );
                reconcile_colshapes(
                    colshapes.shown_to(c.player.id, c.player.scope, center),
                    &mut c.shown_elements,
                    &mut c.reliable,
                    addr,
                    now,
                    &mut out,
                );
                // A player not yet spawned stands nowhere: the spawn grant streams what it lands on.
                if c.player.spawned {
                    let object_viewer = ObjectViewer {
                        id: c.player.id,
                        pos: center,
                        scope: c.player.scope,
                        streamed_players: &c.player.streamed_players,
                        streamed_vehicles: &c.player.streamed_vehicles,
                    };
                    objects.reconcile(
                        object_viewer,
                        placed_objects,
                        &mut c.shown_objects,
                        &mut c.reliable,
                        addr,
                        now,
                        &mut out,
                        ObjectPass::Regular,
                    );
                    actors.reconcile(
                        center,
                        c.player.scope,
                        placed_actors,
                        candidates,
                        &mut c.shown_actors,
                        &mut c.reliable,
                        addr,
                        now,
                        &mut out,
                    );
                    effects.reconcile(
                        &viewer,
                        placed_effects,
                        candidates,
                        &mut c.shown_effects,
                        &mut c.reliable,
                        addr,
                        now,
                        &mut out,
                    );
                    world_weapons.reconcile(
                        center,
                        c.player.scope,
                        placed_world_weapons,
                        candidates,
                        &mut c.shown_world_weapons,
                        &mut c.reliable,
                        addr,
                        now,
                        &mut out,
                    );
                    // After objects and actors: a sound on one plays only where this pass shows it.
                    let sound_viewer = SoundViewer {
                        id: c.player.id,
                        pos: center,
                        scope: c.player.scope,
                        streamed_players: &c.player.streamed_players,
                        streamed_vehicles: &c.player.streamed_vehicles,
                        shown_objects: &c.shown_objects,
                        shown_actors: &c.shown_actors,
                    };
                    sounds.reconcile(
                        &sound_viewer,
                        placed_sounds,
                        candidates,
                        &mut c.shown_sounds,
                        &mut c.reliable,
                        addr,
                        now,
                        &mut out,
                    );
                }
            }
            // Every viewer's: a join or a departure changes every list.
            reconcile_player_list(addr, c, subjects, list_scope, now, &mut out);
            if reconciles {
                // A body without its own gravity falls with the world gravity its client was sent, so its vehicles and
                // it never run on two; a full physics queue leaves it to a later pass.
                let gravity = c
                    .player
                    .own_gravity
                    .or_else(|| c.shown_elements.world_gravity())
                    .unwrap_or(DEFAULT_GRAVITY);
                if let Ok(Some(send)) = send_body_gravity(addr, c, gravity, now) {
                    out.push(send);
                }
                let key = ViewerKey::of(c, center, subjects, vehicles);
                c.stream = ViewerStream {
                    key: Some(key),
                    // What a join pass brought up to date may have moved since the tick's footprints.
                    settled: !joining && c.reliable.droppable_room() > SETTLED_ROOM && !owes(c, primitives),
                };
            }
        }
        // After the shows of this pass: a client draws an entity's textures and effects on the entity it was just shown.
        self.reconcile_entity_surfaces(now, &mut out);
        self.reconcile_resource_looks(now, &mut out);
        self.reconcile_animation_replacements(now, &mut out);
        for (player, for_player, shown) in stream_changes {
            self.events.push(
                self.now,
                GameEvent::PlayerStream(PlayerStreamChange {
                    player: PlayerId(player),
                    for_player: PlayerId(for_player),
                    shown,
                }),
            );
        }
        self.reconcile_syncers(now, &mut out);
        out
    }
}

/// The footprints of the last pass of every viewer or of the tick, which the next tick compares its own with, and the
/// viewers the changes since touched that wait for their part of the tick.
#[derive(Default)]
pub(super) struct Baseline {
    footprints: Footprints,
    show_distance: f32,
    owed: PlayerSet,
}

// Puts every viewer in `grid` by where it looks from.
fn fill_viewer_grid(grid: &mut Grid, clients: &Clients, centers: &[[f32; 3]]) {
    grid.clear();
    for c in clients.values() {
        grid.insert(c.player.scope, centers[c.player.id as usize], c.player.id);
    }
}

/// Where the entities whose footprint changed stand, by cells of the player grid, each with the farthest a viewer's stream
/// reads one of them from: a pass marks the viewers near each cell at once rather than near each entity.
#[derive(Default)]
pub(super) struct Dirt {
    cells: IdMap<(WorldScope, i32, i32), f32>,
    // Scopes where something changed that every viewer of the scope reads.
    everywhere: Vec<WorldScope>,
}

impl Dirt {
    fn clear(&mut self) {
        self.cells.clear();
        self.everywhere.clear();
    }

    fn add(&mut self, f: &Footprint) {
        if f.reach.is_infinite() {
            if !self.everywhere.contains(&f.scope) {
                self.everywhere.push(f.scope);
            }
            return;
        }
        // Saturating casts: a place far outside the world, or not a number, still falls in a cell.
        let cell = (
            f.scope,
            (f.pos[0] / PLAYER_CELL).floor() as i32,
            (f.pos[1] / PLAYER_CELL).floor() as i32,
        );
        let reach = self.cells.entry(cell).or_insert(0.0);
        *reach = reach.max(f.reach);
    }

    // Adds to `dirty` every viewer that looks from within the reach of a cell, and some farther.
    fn mark(&self, viewers: &Grid, clients: &Clients, candidates: &mut Vec<u32>, dirty: &mut PlayerSet) {
        for (&(scope, x, y), &reach) in &self.cells {
            let middle = [(x as f32 + 0.5) * PLAYER_CELL, (y as f32 + 0.5) * PLAYER_CELL, 0.0];
            candidates.clear();
            viewers.near(scope, middle, reach + PLAYER_CELL / 2.0, candidates);
            for &id in candidates.iter() {
                dirty.insert(id);
            }
        }
        if !self.everywhere.is_empty() {
            for c in clients.values().filter(|c| self.everywhere.contains(&c.player.scope)) {
                dirty.insert(c.player.id);
            }
        }
    }
}

// Adds to `dirty` the viewers in `scope` that look from within `reach` of `pos`.
fn mark_near(
    grid: &Grid,
    centers: &[[f32; 3]],
    scope: WorldScope,
    pos: [f32; 3],
    reach: f32,
    candidates: &mut Vec<u32>,
    dirty: &mut PlayerSet,
) {
    candidates.clear();
    grid.near(scope, pos, reach, candidates);
    for &id in candidates.iter() {
        if within(centers[id as usize], pos, reach) {
            dirty.insert(id);
        }
    }
}
