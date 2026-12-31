//! A pass that looks through the grids, the tick's pass over what changed and a join's pass leave nothing to do for a
//! pass that walks every entity for every viewer: they show exactly what it shows.

use super::super::*;
use crate::actors::{ActorSeat, ActorSpec};
use crate::effects::{EffectKind, EffectOwner, EffectSpec};
use crate::grid::walk_all;
use crate::objects::{ObjectParent, ObjectSpec};
use crate::protocol::{AudioSource, LABEL_TEXT_LEN, MARKER_TEXT_LEN};
use crate::sounds::{SoundEntity, SoundSpec};
use crate::test_support::{TEST_BINDING, addr, nm_at};
use crate::world_elements::{Attach, BlipSpec, LabelSpec, MarkerSpec};

const AREA: f32 = 1200.0;
const PLAYERS: u16 = 48;

struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    fn below(&mut self, n: u32) -> u32 {
        ((self.unit() * n as f32) as u32).min(n - 1)
    }

    fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }

    fn pos(&mut self) -> [f32; 3] {
        [
            (self.unit() * 2.0 - 1.0) * AREA,
            (self.unit() * 2.0 - 1.0) * AREA,
            self.unit() * 30.0,
        ]
    }

    fn scope(&mut self) -> WorldScope {
        WorldScope {
            virtual_world: u32::from(self.chance(0.15)),
            interior: if self.chance(0.1) { 3 } else { 0 },
            instance: 0,
        }
    }

    fn near(&mut self, at: [f32; 3], by: f32) -> [f32; 3] {
        [
            at[0] + (self.unit() * 2.0 - 1.0) * by,
            at[1] + (self.unit() * 2.0 - 1.0) * by,
            at[2],
        ]
    }
}

fn player_ids(r: &Roster) -> Vec<u32> {
    let mut ids: Vec<u32> = r.clients.values().map(|c| c.player.id).collect();
    ids.sort_unstable();
    ids
}

fn vehicle_ids(r: &Roster) -> Vec<u32> {
    r.vehicles.iter().map(|v| v.id).collect()
}

fn attach(rng: &mut Rng, r: &Roster) -> Attach {
    match rng.below(4) {
        0 => Attach::Player(player_ids(r)[rng.below(PLAYERS.into()) as usize]),
        1 => Attach::Vehicle(vehicle_ids(r)[rng.below(r.vehicles.len() as u32) as usize]),
        _ => Attach::None,
    }
}

// Every viewer's queue empty again, as if each client acked all it got.
fn ack_all(r: &mut Roster) {
    let now = r.now;
    for c in r.clients.values_mut() {
        c.reliable.seal();
        c.reliable.ack(u32::MAX, now);
    }
}

// Takes the events waiting, counting the stream changes among them.
fn stream_events(r: &mut Roster) -> usize {
    std::iter::from_fn(|| r.events.pop())
        .filter(|e| matches!(e, GameEvent::PlayerStream(_)))
        .count()
}

// The roster and the ids of its objects.
fn world(rng: &mut Rng) -> (Roster, Vec<u32>) {
    let start = Instant::now();
    let mut r = Roster::new(start);
    for n in 1..=PLAYERS {
        let a = addr(n);
        r.register(a, nm_at(a), TEST_BINDING).expect("a free slot");
        let (pos, scope) = (rng.pos(), rng.scope());
        let c = r.clients.get_mut(&a).expect("registered");
        c.player.last_pos = pos;
        c.player.scope = scope;
        c.player.spawned = rng.chance(0.9);
        c.player.hidden = rng.chance(0.08);
    }
    for _ in 0..24 {
        let spec = VehicleSpec {
            model: 411,
            pos: rng.pos(),
            heading: 0.0,
            colors: [1, 1],
            clockwise: false,
            variant: None,
            dirt: None,
            damage_proof: false,
        };
        let scope = rng.scope();
        let (id, _) = r.add_vehicle(spec, scope);
        // Some carry the players that drive them, in their scope and at their place.
        if rng.chance(0.4) {
            let player = player_ids(&r)[rng.below(PLAYERS.into()) as usize];
            if r.vehicles.seat_of(player).is_none() {
                let at = r.vehicles.get(id).expect("added").pos;
                r.vehicles.set_occupant(id, 0, Some(player), r.now);
                let c = r.clients.by_id_mut(player).expect("a player");
                (c.player.last_pos, c.player.scope, c.player.hidden) = (at, scope, false);
            }
        }
    }
    for _ in 0..30 {
        let spec = PickupSpec {
            model: 1240,
            pos: rng.pos(),
            ..Default::default()
        };
        let scope = rng.scope();
        r.add_pickup_scoped(spec, scope);
    }
    let mut objects = Vec::new();
    for _ in 0..30 {
        let parent = match rng.below(5) {
            0 => Some(ObjectParent::Player(player_ids(&r)[rng.below(PLAYERS.into()) as usize])),
            1 => Some(ObjectParent::Vehicle(
                vehicle_ids(&r)[rng.below(r.vehicles.len() as u32) as usize],
            )),
            _ => None,
        };
        let spec = ObjectSpec {
            model: 3095,
            pos: if parent.is_some() { [0.0, 0.0, 1.0] } else { rng.pos() },
            rot: [0.0; 3],
            stream_distance: 50.0 + rng.unit() * 400.0,
            parent,
            viewer: None,
            scope: rng.scope(),
            scale: 1.0,
            collision: true,
        };
        objects.push(r.add_object(spec).expect("an object").0);
    }
    for _ in 0..30 {
        let attach = attach(rng, &r);
        let spec = LabelSpec {
            text: [b'x'; LABEL_TEXT_LEN],
            color: 0xFFFF_FFFF,
            pos: if attach == Attach::None {
                rng.pos()
            } else {
                [0.0, 0.0, 1.0]
            },
            draw_distance: 20.0 + rng.unit() * 700.0,
            attach,
            viewer: None,
            scope: rng.scope(),
        };
        r.add_label(spec).expect("a label");
    }
    for _ in 0..12 {
        let spec = BlipSpec {
            sprite: 1,
            color: 0xFF00_00FF,
            pos: rng.pos(),
            attach: attach(rng, &r),
            viewer: None,
            scope: rng.scope(),
            size: 1.0,
            pulse: false,
            short_range: false,
            draw_distance: rng.chance(0.5).then(|| 100.0 + rng.unit() * 600.0),
        };
        r.add_blip(spec).expect("a blip");
    }
    for _ in 0..40 {
        let spec = MarkerSpec {
            icon: 1,
            color: 0xFF00_00FF,
            text: [0; MARKER_TEXT_LEN],
            pos: rng.pos(),
            attach: attach(rng, &r),
            viewer: None,
            scope: rng.scope(),
        };
        r.add_marker(spec).expect("a marker");
    }
    for _ in 0..16 {
        let seat = rng.chance(0.3).then(|| ActorSeat {
            vehicle: vehicle_ids(&r)[rng.below(r.vehicles.len() as u32) as usize],
            seat: 1,
        });
        let spec = ActorSpec {
            model: 7,
            variant: 0,
            pos: rng.pos(),
            heading: 0.0,
            scope: rng.scope(),
            weapon: 0,
            aim: None,
            seat,
            on_ground: false,
            clothes: crate::clothing::default_outfit(),
            vulnerable: false,
            firing: false,
        };
        r.add_actor(spec).expect("an actor");
    }
    for _ in 0..16 {
        let attach = attach(rng, &r);
        let spec = EffectSpec {
            kind: EffectKind::Smoke,
            pos: if attach == Attach::None { rng.pos() } else { [0.0; 3] },
            attach,
            scope: rng.scope(),
            expires_at: rng
                .chance(0.4)
                .then(|| start + Duration::from_secs(u64::from(rng.below(8)) + 1)),
            owner: EffectOwner(1),
        };
        r.add_effect(spec).expect("an effect");
    }
    for _ in 0..10 {
        let attach = match rng.below(3) {
            0 => Some(SoundEntity::Player(player_ids(&r)[rng.below(PLAYERS.into()) as usize])),
            1 => Some(SoundEntity::Vehicle(
                vehicle_ids(&r)[rng.below(r.vehicles.len() as u32) as usize],
            )),
            _ => None,
        };
        let spec = SoundSpec {
            source: AudioSource::none(),
            volume: 1.0,
            distance: 20.0 + rng.unit() * 300.0,
            pos: if attach.is_none() { rng.pos() } else { [0.0; 3] },
            attach,
            scope: rng.scope(),
            viewer: None,
        };
        r.add_sound(spec).expect("a sound");
    }
    (r, objects)
}

// What moves between passes without a pass of its own: players walk and drive, a few stand still far off, hide, change
// world or fly their camera; vehicles take and lose drivers; objects start moving; pickups come back.
fn wander(r: &mut Roster, objects: &[u32], rng: &mut Rng) {
    let ids = player_ids(r);
    for &id in &ids {
        if id % 7 == 0 {
            continue; // idle all along
        }
        let seat = r.vehicles.seat_of(id);
        let c = r.clients.by_id_mut(id).expect("a player");
        if seat.is_none() {
            c.player.last_pos = if rng.chance(0.05) {
                rng.pos()
            } else {
                rng.near(c.player.last_pos, 40.0)
            };
            if rng.chance(0.04) {
                c.player.scope = rng.scope();
            }
            if rng.chance(0.03) {
                c.player.hidden = !c.player.hidden;
            }
        }
        if rng.chance(0.03) {
            c.player.camera = match c.player.camera {
                Camera::Own => Camera::Free { pos: rng.pos() },
                _ => Camera::Own,
            };
        }
        if let Camera::Free { pos } = &mut c.player.camera {
            *pos = rng.near(*pos, 30.0);
        }
    }
    for i in 0..r.vehicles.len() {
        let (id, scope) = (r.vehicles[i].id, r.vehicles[i].scope);
        if r.vehicles[i].occupants[0].is_some() {
            let pos = rng.near(r.vehicles[i].pos, 60.0);
            r.vehicles[i].pos = pos;
            for player in r.vehicles[i].occupants.into_iter().flatten() {
                r.clients.by_id_mut(player).expect("a player").player.last_pos = pos;
            }
            if rng.chance(0.1) {
                r.vehicles.set_occupant(id, 0, None, r.now);
            }
        } else if rng.chance(0.1) {
            let player = ids[rng.below(ids.len() as u32) as usize];
            if r.vehicles.seat_of(player).is_none() {
                let at = r.vehicles[i].pos;
                r.vehicles.set_occupant(id, 0, Some(player), r.now);
                let c = r.clients.by_id_mut(player).expect("a player");
                (c.player.last_pos, c.player.scope, c.player.hidden) = (at, scope, false);
            }
        }
    }
    let now = r.now;
    for &id in objects {
        if rng.chance(0.05) {
            let to = rng.pos();
            let _ = r.objects.start_move(id, to, [0.0; 3], Duration::from_secs(3), now);
        }
    }
    for p in r.pickups.iter_mut() {
        if rng.chance(0.05) {
            p.active = !p.active;
        }
    }
}

#[test]
fn every_pass_shows_what_a_walk_over_everything_shows() {
    for seed in 1..=6 {
        let mut rng = Rng(seed);
        let (mut r, objects) = world(&mut rng);
        let clock = ClockPolicy::new(r.now);
        ack_all(&mut r);
        let _ = r.reconcile_streaming();
        ack_all(&mut r);
        stream_events(&mut r);
        let mut ticked = 0;
        for round in 1..=12u64 {
            wander(&mut r, &objects, &mut rng);
            let now = r.now + Duration::from_secs(1);
            r.set_now(now);
            ack_all(&mut r);
            ticked += r.step_world(&clock, TickPart::WHOLE).len();
            stream_events(&mut r);
            let left = r.reconcile_streaming();
            assert!(left.is_empty(), "seed {seed} round {round}: the tick left {left:?}");
            assert_eq!(stream_events(&mut r), 0, "seed {seed} round {round}");

            walk_all(true);
            let missed = r.reconcile_streaming();
            walk_all(false);
            assert!(
                missed.is_empty(),
                "seed {seed} round {round}: the grid missed {missed:?}"
            );
            assert_eq!(stream_events(&mut r), 0, "seed {seed} round {round}");

            // A join between ticks: its pass leaves nothing to a pass of every viewer either.
            let a = addr(1000 + round as u16);
            r.register(a, nm_at(a), TEST_BINDING).expect("a free slot");
            let at = rng.pos();
            let _ = r.stream_on_join(a, at);
            stream_events(&mut r);
            let left = r.reconcile_streaming();
            assert!(left.is_empty(), "seed {seed} round {round}: the join left {left:?}");
            assert_eq!(stream_events(&mut r), 0, "seed {seed} round {round}");
            ack_all(&mut r);

            // A departure without a pass of its own: the tick follows it.
            if round % 3 == 0 {
                let gone = addr(u16::try_from(round).expect("small") + 1);
                r.disconnect(gone);
            }
        }
        assert!(ticked > 0, "the ticks streamed something");
    }
}

#[test]
fn the_tick_skips_the_viewers_near_which_nothing_changed() {
    let start = Instant::now();
    let mut r = Roster::new(start);
    let clock = ClockPolicy::new(start);
    let (still, walker) = (addr(1), addr(2));
    for (a, x) in [(still, 0.0), (walker, 3000.0)] {
        r.register(a, nm_at(a), TEST_BINDING).expect("a free slot");
        let c = r.clients.get_mut(&a).expect("registered");
        (c.player.last_pos, c.player.spawned) = ([x, 0.0, 10.0], true);
    }
    let pickup = |x: f32| PickupSpec {
        model: 1240,
        pos: [x, 0.0, 10.0],
        ..Default::default()
    };
    r.add_pickup_scoped(pickup(10.0), WorldScope::default());
    r.add_pickup_scoped(pickup(3060.0), WorldScope::default());
    ack_all(&mut r);
    r.set_now(start + Duration::from_secs(1));
    let _ = r.step_world(&clock, TickPart::WHOLE);
    ack_all(&mut r);

    // Each forgets one pickup it holds: a pass that looks at a viewer shows it again.
    let near =
        [(20.0, still), (3070.0, walker)].map(|(x, a)| (r.add_pickup_scoped(pickup(x), WorldScope::default()).0, a));
    for (id, a) in near {
        assert!(
            r.clients
                .get_mut(&a)
                .expect("registered")
                .player
                .streamed
                .remove(&id)
                .is_some()
        );
    }
    let c = r.clients.get_mut(&walker).expect("registered");
    c.player.last_pos[0] += 5.0;
    r.set_now(start + Duration::from_secs(2));
    let sends = r.step_world(&clock, TickPart::WHOLE);
    let to: Vec<SocketAddr> = sends.iter().flat_map(|s| s.to.clone()).collect();
    assert_eq!(to, vec![walker], "only the one that moved is looked at");
}

#[test]
fn the_joins_of_one_dispatch_stream_once_at_its_end() {
    let mut r = Roster::new(Instant::now());
    let (a, b) = (addr(1), addr(2));
    r.begin_stream_batch();
    for (n, at) in [(a, [0.0, 0.0, 10.0]), (b, [30.0, 0.0, 10.0])] {
        r.register(n, nm_at(n), TEST_BINDING).expect("a free slot");
        assert!(
            r.stream_on_join(n, at).is_empty(),
            "nothing streams inside the dispatch"
        );
    }
    let sends = r.end_stream_batch();
    let ids = |n: SocketAddr, r: &Roster| r.clients.get(&n).expect("joined").player.id;
    let (id_a, id_b) = (ids(a, &r), ids(b, &r));
    assert!(
        r.clients
            .get(&a)
            .expect("joined")
            .player
            .streamed_players
            .contains(id_b)
    );
    assert!(
        r.clients
            .get(&b)
            .expect("joined")
            .player
            .streamed_players
            .contains(id_a)
    );
    assert!(
        sends
            .iter()
            .any(|s| s.to == [a] && matches!(s.packet, Outbound::PlayerSkills { id, .. } if id == id_b)),
        "each is shown the other: {sends:?}"
    );
}

#[test]
fn the_parts_of_the_tick_bring_every_viewer_up_to_date_within_a_round() {
    const PARTS: u32 = 10;
    let part = |index: u32| TickPart { index, count: PARTS };
    for seed in 1..=4 {
        let mut rng = Rng(seed);
        let (mut r, objects) = world(&mut rng);
        let clock = ClockPolicy::new(r.now);
        ack_all(&mut r);
        let _ = r.reconcile_streaming();
        ack_all(&mut r);
        stream_events(&mut r);
        let mut next = 0;
        // The clock stands within a round: what moves on its own (objects) would otherwise change the world after the
        // last part, as it changes after a whole tick.
        let mut run = |r: &mut Roster, parts: u32| {
            for _ in 0..parts {
                ack_all(r);
                let _ = if next == 0 {
                    r.step_world(&clock, part(0))
                } else {
                    r.stream_changes(part(next))
                };
                next = (next + 1) % PARTS;
            }
        };
        for round in 1..=8u32 {
            // The world changes in the middle of a round: the viewers of the parts already run that it touched wait for
            // theirs in the next round.
            run(&mut r, 1 + round % PARTS);
            let now = r.now + Duration::from_secs(1);
            r.set_now(now);
            wander(&mut r, &objects, &mut rng);
            run(&mut r, PARTS);
            stream_events(&mut r);
            let left = r.reconcile_streaming();
            assert!(left.is_empty(), "seed {seed} round {round}: the parts left {left:?}");
            assert_eq!(stream_events(&mut r), 0, "seed {seed} round {round}");
            ack_all(&mut r);
        }
    }
}

#[test]
fn a_part_of_the_tick_leaves_the_other_viewers_a_change_touched_to_their_own() {
    let start = Instant::now();
    let mut r = Roster::new(start);
    let clock = ClockPolicy::new(start);
    let (first, second) = (addr(1), addr(2));
    for a in [first, second] {
        r.register(a, nm_at(a), TEST_BINDING).expect("a free slot");
        let c = r.clients.get_mut(&a).expect("registered");
        (c.player.last_pos, c.player.spawned) = ([0.0, 0.0, 10.0], true);
    }
    let id = |a: SocketAddr, r: &Roster| r.clients.get(&a).expect("registered").player.id;
    let part = |a: SocketAddr, r: &Roster| TickPart {
        index: id(a, r) % 2,
        count: 2,
    };
    assert_ne!(part(first, &r), part(second, &r), "one viewer in each part");
    let pickup = PickupSpec {
        model: 1240,
        pos: [10.0, 0.0, 10.0],
        ..Default::default()
    };
    let (pickup, _) = r.add_pickup_scoped(pickup, WorldScope::default());
    ack_all(&mut r);
    r.set_now(start + Duration::from_secs(1));
    let _ = r.step_world(&clock, TickPart::WHOLE);
    ack_all(&mut r);
    for a in [first, second] {
        assert!(
            r.clients
                .get(&a)
                .expect("registered")
                .player
                .streamed
                .contains_key(&pickup)
        );
    }

    // The pickup goes: the first part hides it from its own viewer only, the second part from the other.
    r.pickups.iter_mut().for_each(|p| p.active = false);
    let shown = |a: SocketAddr, r: &Roster| {
        r.clients
            .get(&a)
            .expect("registered")
            .player
            .streamed
            .contains_key(&pickup)
    };
    let sends = r.stream_changes(part(first, &r));
    assert!(
        sends.iter().all(|s| s.to == [first]),
        "only the first part's viewer: {sends:?}"
    );
    assert!(!shown(first, &r) && shown(second, &r));
    let sends = r.stream_changes(part(first, &r));
    assert!(sends.is_empty(), "the first part has nothing left: {sends:?}");
    let sends = r.stream_changes(part(second, &r));
    assert!(
        sends.iter().all(|s| s.to == [second]) && !sends.is_empty(),
        "the second part's viewer: {sends:?}"
    );
    assert!(!shown(second, &r));
}

#[test]
fn a_viewer_that_goes_away_and_back_before_its_part_still_sees_what_changed_meanwhile() {
    let start = Instant::now();
    let mut r = Roster::new(start);
    let clock = ClockPolicy::new(start);
    let (first, second) = (addr(1), addr(2));
    for a in [first, second] {
        r.register(a, nm_at(a), TEST_BINDING).expect("a free slot");
        let c = r.clients.get_mut(&a).expect("registered");
        (c.player.last_pos, c.player.spawned) = ([0.0, 0.0, 10.0], true);
    }
    let id = |a: SocketAddr, r: &Roster| r.clients.get(&a).expect("registered").player.id;
    let part = |a: SocketAddr, r: &Roster| TickPart {
        index: id(a, r) % 2,
        count: 2,
    };
    assert_ne!(part(first, &r), part(second, &r), "one viewer in each part");
    let pickup = PickupSpec {
        model: 1240,
        pos: [10.0, 0.0, 10.0],
        ..Default::default()
    };
    let (pickup, _) = r.add_pickup_scoped(pickup, WorldScope::default());
    r.pickups.iter_mut().for_each(|p| p.active = false);
    // The second looks through a free camera: its own body, which a pass marks wherever it goes, stays.
    let set_camera = |r: &mut Roster, pos: [f32; 3]| {
        r.clients.get_mut(&second).expect("registered").player.camera = Camera::Free { pos };
    };
    set_camera(&mut r, [0.0, 0.0, 10.0]);
    ack_all(&mut r);
    r.set_now(start + Duration::from_secs(1));
    let _ = r.step_world(&clock, TickPart::WHOLE);
    ack_all(&mut r);
    let shown = |a: SocketAddr, r: &Roster| {
        r.clients
            .get(&a)
            .expect("registered")
            .player
            .streamed
            .contains_key(&pickup)
    };
    assert!(!shown(first, &r) && !shown(second, &r));

    // The second camera is far away when the pickup comes back and the first part runs, and back before its own part.
    set_camera(&mut r, [3000.0, 0.0, 10.0]);
    r.pickups.iter_mut().for_each(|p| p.active = true);
    let _ = r.stream_changes(part(first, &r));
    ack_all(&mut r);
    assert!(shown(first, &r) && !shown(second, &r));
    set_camera(&mut r, [0.0, 0.0, 10.0]);
    let _ = r.stream_changes(part(second, &r));
    assert!(
        shown(second, &r),
        "the change near where it looks from again reaches it"
    );
}
