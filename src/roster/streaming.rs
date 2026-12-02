//! What each client is shown: streaming of players, vehicles and pickups and the packets that show or hide them.

use super::*;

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
pub(super) fn pickup_event(event_id: u32, p: Pickup, active: bool) -> Outbound {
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
        model: v.model,
        pos: v.pos,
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
        part: v.part,
        siren_rev: v.siren_rev,
        pose_rev: v.pose_rev,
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
        part: 0,
        siren_rev: 0,
        pose_rev: 0,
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

/// What streaming needs of one player, read before the per-recipient pass borrows the roster mutably.
#[derive(Clone, Copy)]
pub(super) struct StreamSubject {
    pub(super) id: u32,
    pub(super) token: u32,
    pub(super) last_seq: u32,
    pub(super) last_shot_order: u32,
    pub(super) skills: [u16; WEAPON_SKILL_COUNT],
    pub(super) anim: Option<AnimState>,
    pub(super) nametag: Nametag,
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
    pub(super) in_scope: HashMap<WorldScope, PlayerSet>,
    // By id, apart from `by_id`: every recipient reads them for every player of its scope.
    pub(super) pos: Vec<[f32; 3]>,
    // Index in the vehicles of the pass.
    pub(super) seated_in: Vec<Option<usize>>,
    pub(super) show_distance: f32,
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
/// scope at any distance, then the nearest in its scope within the stream distance, up to `MAX_SHOWN_VEHICLES`.
pub(super) fn shown_vehicles(
    vehicles: &[Vehicle],
    me: u32,
    scope: WorldScope,
    center: [f32; 3],
    spectated: Option<u32>,
) -> ShownVehicles {
    let mut near: Vec<(f32, usize)> = vehicles
        .iter()
        .enumerate()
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

/// The pickups streamed to a player at `center`, nearest first as (squared distance, id): active ones in its scope
/// (virtual world and interior, so one at the same coordinates in another world is never streamed) within the stream
/// distance, up to `MAX_SHOWN_PICKUPS`.
pub(super) fn shown_pickups(pickups: &[Pickup], scope: WorldScope, center: [f32; 3]) -> Vec<(f32, u32)> {
    let r2 = PICKUP_STREAM_DISTANCE * PICKUP_STREAM_DISTANCE;
    let mut near: Vec<(f32, u32)> = pickups
        .iter()
        .filter(|p| p.active && p.scope == scope)
        .map(|p| ((0..3).map(|i| (center[i] - p.pos[i]).powi(2)).sum::<f32>(), p.id))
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
    pub(super) vehicles: &'a [Vehicle],
    // id -> generation
    pub(super) tokens: &'a HashMap<u32, u32>,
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

/// The other players of a client's scope it should see: its camera's spectate target, a seated player while its vehicle
/// is streamed to the client, any other within the stream distance of `center` (the hide distance for one it already sees).
pub(super) fn visible_players(
    client: &Client,
    subjects: &StreamSubjects,
    center: [f32; 3],
    vehicles: &[Vehicle],
) -> PlayerSet {
    let (me, scope) = (client.player.id, client.player.scope);
    let spectated = spectated_by(client);
    let mut visible = PlayerSet::default();
    for id in subjects.in_scope.get(&scope).copied().unwrap_or_default().iter() {
        let shown = id != me
            && (spectated == Some(id)
                || match subjects.seated_in[id as usize] {
                    Some(i) => client.player.streamed_vehicles.contains(&vehicles[i].id),
                    None if client.player.streamed_players.contains(id) => within(
                        center,
                        subjects.pos[id as usize],
                        subjects.show_distance + PLAYER_HIDE_MARGIN,
                    ),
                    None => within(center, subjects.pos[id as usize], subjects.show_distance),
                });
        if shown {
            visible.insert(id);
        }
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
            out.push(Send::one(addr, pkt));
        }
        None => warn!(from = %addr, "reliable tx queue full - player stream-out delayed for this recipient"),
    }
}

// The droppable packets of a player's show: the skills, the nametag, the chat bubble and the animation if any.
pub(super) fn player_show_size(s: &StreamSubject) -> usize {
    2 + usize::from(s.chat_bubble.is_some()) + usize::from(s.anim.is_some())
}

/// Shows a player: the caller has made sure of `player_show_size` of room, as the snapshot goes whole or not at all (a part
/// sent without the show would reach a client the subject is not shown to, and nothing would hide it).
pub(super) fn enqueue_player_show(
    addr: SocketAddr,
    client: &mut Client,
    s: &StreamSubject,
    changes: &mut Vec<(u32, u32, bool)>,
    now: Instant,
    out: &mut Vec<Send>,
) {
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
    if let Some(b) = &s.chat_bubble {
        let bubble = client.reliable.enqueue(now, |event_id| {
            chat_bubble_packet(s.id, s.token, Some(b), now, event_id)
        });
        out.extend(bubble.map(|pkt| Send::one(addr, pkt)));
    }
    client.player.owed_chat_bubbles.remove(s.id);
    if let Some(a) = s.anim {
        let elapsed_ms = now.duration_since(a.started_at).as_millis().min(u32::MAX as u128) as u32;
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
    client.player.streamed_players.insert(s.id);
    changes.push((s.id, me, true));
}

/// Sends the hides of occupied vehicles that did not fit yet, each with its occupants' or not at all, oldest first.
pub(super) fn flush_occupied_hides(addr: SocketAddr, client: &mut Client, pass: &StreamPass, out: &mut Vec<Send>) {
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
        enqueue_vehicle_hide(addr, client, batch.vehicle, pass.now, out);
    }
}

/// Stops showing each vehicle with someone else in it together with its occupants, then shows the vehicles the client
/// should hold while its pool has room: those with someone else in it first, with their occupants, then the rest, each
/// nearest first. So a seated
/// player is never shown without its vehicle or its vehicle without it. Runs before the other streams of the pass, which
/// cannot take its room. A stop closes the relays at once and its packets go as one batch once they fit; an occupied
/// start fits the queue whole or waits for the next reconcile, after any batch still owed. A spectated occupant stays
/// shown on its own. A vehicle whose new life did not fit (`owed_respawns`) is shown again.
pub(super) fn reconcile_vehicles(
    addr: SocketAddr,
    client: &mut Client,
    shown: &ShownVehicles,
    pass: &StreamPass,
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
    // Every stop first, so no start takes the room of its packets.
    for v in pass.vehicles.iter().filter(|v| seats_another(v, me)) {
        if shown.contains(&v.id) || !client.player.streamed_vehicles.contains(&v.id) {
            continue;
        }
        let leaving = moving(client, v, false);
        for s in &leaving {
            client.player.streamed_players.remove(s.id);
            client.player.owed_stream_outs.insert(s.id);
            changes.push((s.id, me, false));
        }
        client.player.streamed_vehicles.remove(&v.id);
        client.player.owed_respawns.remove(&v.id);
        client.player.owed_occupied_hides.push(OwedOccupiedHide {
            vehicle: v.id,
            players: leaving.iter().map(|s| s.id).collect(),
        });
    }
    flush_occupied_hides(addr, client, pass, out);
    // The occupied first, then the rest, each nearest first: a seated pair's show is never left without room.
    let occupied_hides_owed = !client.player.owed_occupied_hides.is_empty();
    for occupied in [true, false] {
        for v in shown.order.iter().map(|&i| &pass.vehicles[i]) {
            if seats_another(v, me) != occupied || (occupied && occupied_hides_owed) {
                continue;
            }
            let held = client.player.streamed_vehicles.contains(&v.id);
            let hide_owed = client.player.owed_occupied_hides.iter().any(|b| b.vehicle == v.id);
            if (held && !client.player.owed_respawns.contains(&v.id)) || hide_owed {
                continue;
            }
            if !held && !vehicle_room(client) {
                return;
            }
            if !occupied {
                enqueue_vehicle_show(addr, client, v, pass, out);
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
                enqueue_player_show(addr, client, s, changes, pass.now, out);
            }
            enqueue_vehicle_show(addr, client, v, pass, out);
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
    subjects: &StreamSubjects,
    visible: PlayerSet,
    changes: &mut Vec<(u32, u32, bool)>,
    now: Instant,
    out: &mut Vec<Send>,
) {
    for id in client.player.streamed_players.without(&visible).iter() {
        client.player.streamed_players.remove(id);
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
        enqueue_player_show(addr, client, &s, changes, now, out);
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

pub(super) fn enqueue_vehicle_hide(addr: SocketAddr, client: &mut Client, id: u32, now: Instant, out: &mut Vec<Send>) {
    match client
        .reliable
        .enqueue(now, |event_id| vehicle_hide_event(event_id, id))
    {
        Some(pkt) => {
            client.player.streamed_vehicles.remove(&id);
            client.player.owed_respawns.remove(&id);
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
    out: &mut Vec<Send>,
) {
    let now = pass.now;
    let mine = client.player.vehicle_params.get(&v.id).copied();
    match client
        .reliable
        .enqueue(now, |event_id| vehicle_event(event_id, *v, mine.as_ref()))
    {
        Some(pkt) => {
            client.player.streamed_vehicles.insert(v.id);
            client.player.owed_respawns.remove(&v.id);
            out.push(Send::one(addr, pkt));
        }
        None => {
            warn!(from = %addr, "reliable tx queue full - vehicle stream-in dropped for this recipient");
            return;
        }
    }
    // The show is retried while it does not fit, but nothing repeats the tuning and the seats that follow it:
    // they go critical (ADR 0017).
    enqueue_after_show(&mut client.reliable, now, addr, v, out);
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
    out: &mut Vec<Send>,
) {
    let me = client.player.id;
    let stale: Vec<u32> = client
        .player
        .streamed_vehicles
        .iter()
        .copied()
        .filter(|&id| !shown.contains(&id) && !pass.vehicles.iter().any(|v| v.id == id && seats_another(v, me)))
        .collect();
    for id in stale {
        enqueue_vehicle_hide(addr, client, id, pass.now, out);
    }
}

/// Reconciles a client's streamed pickups with what is visible NOW (active, in range, same scope): show newly
/// visible, hide the rest. The set changes only when the reliable enqueue succeeds, so a full queue just retries next
/// time.
pub(super) fn reconcile_client(
    addr: SocketAddr,
    client: &mut Client,
    center: [f32; 3],
    pickups: &[Pickup],
    now: Instant,
    out: &mut Vec<Send>,
) {
    let near = shown_pickups(pickups, client.player.scope, center);
    let wanted: HashSet<u32> = near.iter().map(|(_, id)| *id).collect();

    // Hides: streamed ids no longer visible (out of range, deactivated, or the pickup is gone). Collect first to
    // release the immutable borrow of `streamed` before mutating it below.
    let stale: Vec<u32> = client
        .player
        .streamed
        .iter()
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

    // Shows: wanted pickups not yet streamed to this client, nearest first. Collect first for the same borrow reason.
    let by_id: HashMap<u32, &Pickup> = pickups.iter().map(|p| (p.id, p)).collect();
    let fresh: Vec<Pickup> = near
        .iter()
        .filter(|(_, id)| !client.player.streamed.contains(id))
        .filter_map(|(_, id)| by_id.get(id).map(|p| **p))
        .collect();
    for p in fresh {
        match client.reliable.enqueue(now, |event_id| pickup_event(event_id, p, true)) {
            Some(pkt) => {
                client.player.streamed.insert(p.id);
                out.push(Send::one(addr, pkt));
            }
            None => warn!(from = %addr, "reliable tx queue full - pickup stream-in dropped for this recipient"),
        }
    }
}

/// The streaming pass of one resource dispatch, deferred to its end (`Roster::begin_stream_batch`).
#[derive(Default)]
pub(crate) struct StreamBatch {
    active: bool,
    // A change wants a pass that has not run yet.
    dirty: bool,
    // The sends of a pass run early (`flush_stream_batch`), ahead of the change that needed it.
    flushed: Vec<Send>,
}

impl Roster {
    /// Defers every streaming pass until `end_stream_batch`: a resource callback that moves 30 players or creates 100
    /// entities pays for one pass, not one per change. Inside a batch the streamed sets lag the world, so whatever reads
    /// them calls `flush_stream_batch` first: the resource dispatch does it before every action but entity creation and
    /// removal, world changes and the reads that do not consult the shown sets (ADR 0056); the checks below that can run
    /// inside a batch do it themselves.
    pub(crate) fn begin_stream_batch(&mut self) {
        debug_assert!(!self.stream_batch.active, "stream batches do not nest");
        self.stream_batch.active = true;
    }

    /// Ends the batch: the sends of any early pass, then the deferred one.
    pub(crate) fn end_stream_batch(&mut self) -> Vec<Send> {
        let mut out = std::mem::take(&mut self.stream_batch.flushed);
        let dirty = std::mem::take(&mut self.stream_batch.dirty);
        self.stream_batch.active = false;
        if dirty {
            let pass = self.streaming_pass();
            // A mass change streams thousands of packets: moved, not copied into a new buffer, when nothing came before.
            if out.is_empty() {
                out = pass;
            } else {
                out.extend(pass);
            }
        }
        out
    }

    /// Runs a deferred pass now, for a check that reads the streamed sets. Its sends wait in the batch
    /// (`take_flushed_streams`), so a change that fails after it loses none of them.
    pub(crate) fn flush_stream_batch(&mut self) {
        if std::mem::take(&mut self.stream_batch.dirty) {
            let out = self.streaming_pass();
            self.stream_batch.flushed.extend(out);
        }
    }

    /// The sends of the early passes so far; the caller puts them before the sends of the change that ran them.
    pub(crate) fn take_flushed_streams(&mut self) -> Vec<Send> {
        std::mem::take(&mut self.stream_batch.flushed)
    }

    /// Streams a just-joined player in both directions: the pickups, vehicles and players it sees, and itself to the players
    /// in its scope. Its last-known position is seeded to `spawn` first (it will appear there), so the snapshot and the
    /// following tick deltas match where it really is.
    pub(crate) fn stream_on_join(&mut self, addr: SocketAddr, spawn: [f32; 3]) -> Vec<Send> {
        if let Some(c) = self.clients.get_mut(&addr) {
            c.player.last_pos = spawn;
            c.player.freeze_anchor = spawn;
        }
        self.reconcile_streaming()
    }

    /// Reconciles the streamed-pickup set of EVERY connected player against current visibility, returning
    /// the show/hide sends. Idempotent — a player already at the right set produces nothing — so it is safe to call
    /// after any pickup-set change (add/remove/consume/respawn) and on the periodic tick (player movement deltas).
    /// Inside a stream batch it settles only the authoritative state the next change may check (lost spectates, the holds
    /// of frozen drivers) and defers the rest.
    pub(crate) fn reconcile_streaming(&mut self) -> Vec<Send> {
        if self.stream_batch.active {
            self.stream_batch.dirty = true;
            return self.settle_holds();
        }
        self.streaming_pass()
    }

    // Ends the spectates whose target is gone from the spectator's world and holds the vehicles of frozen drivers.
    fn settle_holds(&mut self) -> Vec<Send> {
        let now = self.now;
        let mut out = self.end_lost_spectates(now);
        out.extend(self.sync_vehicle_holds());
        out
    }

    fn streaming_pass(&mut self) -> Vec<Send> {
        let now = self.now;
        let holds = self.settle_holds();
        let tokens = self.player_tokens();
        let mut subjects = StreamSubjects {
            by_id: vec![None; MAX_PLAYERS],
            everyone: PlayerSet::default(),
            spawned: PlayerSet::default(),
            in_world: HashMap::new(),
            in_scope: HashMap::new(),
            pos: vec![[0.0; 3]; MAX_PLAYERS],
            seated_in: vec![None; MAX_PLAYERS],
            show_distance: PLAYER_STREAM_DISTANCE
                .max(self.weapon_properties.longest_mode_ray() + PLAYER_STREAM_RAY_MARGIN),
        };
        for c in self.clients.values() {
            let id = c.player.id;
            subjects.by_id[id as usize] = Some(StreamSubject {
                id,
                token: c.conn.token,
                last_seq: c.player.last_sync_seq.unwrap_or(0),
                last_shot_order: c.player.combat.relayed_shot_order(),
                skills: c.player.skills,
                anim: c.player.current_anim(now),
                nametag: c.player.nametag,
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
            // Out of the scope's set rather than hidden on the client: a modified client learns nothing of where it is.
            if !c.player.is_hidden() {
                subjects.in_scope.entry(c.player.scope).or_default().insert(id);
            }
            subjects.pos[id as usize] = c.player.last_pos;
        }
        for (i, v) in self.vehicles.iter().enumerate() {
            for id in v.occupants.iter().flatten() {
                subjects.seated_in[*id as usize] = Some(i);
            }
        }
        let entities = Entities {
            players: self
                .clients
                .values()
                .map(|c| (c.player.id, (c.player.last_pos, c.player.scope)))
                .collect(),
            vehicles: self.vehicles.iter().map(|v| (v.id, (v.pos, v.scope))).collect(),
            spawned_players: subjects.spawned,
        };
        self.world_elements.refresh_blips(&entities, now);
        self.world_elements.refresh_markers(&entities, now);
        let object_parents = self.object_parents();
        let placed_objects = self.objects.places(&object_parents, now);
        let objects = &self.objects;
        let actors = &self.actors;
        let effects = &self.effects;
        let pickups = &self.pickups;
        let vehicles = &self.vehicles;
        let primitives = &self.world_elements;
        let colshapes = &self.colshapes;
        let mut stream_changes = Vec::new();
        let changes = &mut stream_changes;
        let list_scope = self.player_list_scope;
        let pass = StreamPass {
            subjects: &subjects,
            vehicles,
            tokens: &tokens,
            now,
        };
        let mut out = holds;
        for (&addr, c) in self.clients.iter_mut() {
            if let Some(m) = &mut c.player.camera_move {
                let live = c
                    .player
                    .last_frame_at
                    .is_some_and(|t| now.saturating_duration_since(t) <= CAMERA_MOVE_FRAME_WINDOW);
                m.advance(live && c.reliable.acked(m.event_id), now);
            }
            let center = c.player.stream_center(&entities.players, &entities.vehicles);
            reconcile_client(addr, c, center, pickups, now, &mut out);
            let shown = shown_vehicles(vehicles, c.player.id, c.player.scope, center, spectated_vehicle(c));
            hide_stale_vehicles(addr, c, &shown, &pass, &mut out);
            reconcile_vehicles(addr, c, &shown, &pass, changes, &mut out);
            let visible = visible_players(c, &subjects, center, vehicles);
            reconcile_client_players(addr, c, &subjects, visible, changes, now, &mut out);
            // After them: an attached label follows its entity's stream of this pass.
            let viewer = Viewer {
                id: c.player.id,
                pos: center,
                scope: c.player.scope,
                streamed_players: &c.player.streamed_players,
                streamed_vehicles: &c.player.streamed_vehicles,
            };
            primitives.reconcile(
                viewer,
                &entities,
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
                    &placed_objects,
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
                    &entities.vehicles,
                    &mut c.shown_actors,
                    &mut c.reliable,
                    addr,
                    now,
                    &mut out,
                );
                effects.reconcile(
                    &viewer,
                    &entities,
                    &mut c.shown_effects,
                    &mut c.reliable,
                    addr,
                    now,
                    &mut out,
                );
            }
            reconcile_player_list(addr, c, &subjects, list_scope, now, &mut out);
        }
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
