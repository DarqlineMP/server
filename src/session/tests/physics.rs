use super::*;
use crate::protocol::{
    Ceilings, WORLD_PROPERTIES, WORLD_PROPERTY_CARS_ON_WATER, WORLD_PROPERTY_FLYING_CARS,
    WORLD_PROPERTY_HIGH_BUNNY_HOP, WORLD_PROPERTY_HIGH_JUMP,
};

// --- Body physics ---

fn owner_packets(sends: &[Send], to: SocketAddr) -> Vec<Outbound> {
    sends
        .iter()
        .filter(|sd| sd.to == vec![to])
        .map(|sd| sd.packet.clone())
        .collect()
}

#[test]
fn a_velocity_goes_to_a_living_player_on_foot_within_the_limit() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let send = s
        .api()
        .set_player_velocity(PlayerId(0), [0.0, 10.0, 25.0])
        .expect("velocity");
    assert_eq!(send.to, vec![addr(1)], "only the owner hears of it");
    let Outbound::SetVelocity { vel, .. } = send.packet else {
        panic!("{:?}", send.packet);
    };
    assert_eq!(vel, [0.0, 0.2, 0.5], "units per step on the wire");

    for bad in [[f32::NAN, 0.0, 0.0], [0.0, 0.0, f32::INFINITY], [80.0, 0.0, 80.0]] {
        assert!(
            matches!(
                s.api().set_player_velocity(PlayerId(0), bad),
                Err(ApiError::InvalidPhysics(_))
            ),
            "{bad:?}"
        );
    }
    assert!(matches!(
        s.api().set_player_velocity(PlayerId(9), [0.0; 3]),
        Err(ApiError::PlayerNotFound(_))
    ));
    kill(&mut s, addr(1));
    assert!(matches!(
        s.api().set_player_velocity(PlayerId(0), [0.0; 3]),
        Err(ApiError::PlayerNotAlive(_))
    ));
    s.advance(MIN_RESPAWN_TIME);
    s.handle(Inbound::RespawnRequest, addr(1));
    assert!(matches!(
        s.api().set_player_velocity(PlayerId(0), [0.0; 3]),
        Err(ApiError::PlayerNotAlive(_))
    ));
    s.handle(
        Inbound::PlayerSync {
            seq: 9,
            frame: test_frame(),
        },
        addr(1),
    );
    let send = s.api().set_player_velocity(PlayerId(0), [0.0; 3]).expect("new life");
    assert!(
        matches!(send.packet, Outbound::SetVelocity { life: 1, .. }),
        "a throw names the life it is for: a late one cannot reach the next"
    );
}

#[test]
fn a_velocity_is_refused_in_a_vehicle() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    assert!(matches!(
        s.api().set_player_velocity(PlayerId(0), [1.0, 0.0, 0.0]),
        Err(ApiError::PlayerInVehicle(_))
    ));
}

#[test]
fn a_thrown_body_may_cover_the_ground_its_speed_takes_it_once_its_client_threw_it() {
    // `echo`: the physics revision its frames carry; `between`: what happens after the throw, before them.
    let throw = |echo: u16, between: &dyn Fn(&mut Session)| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api()
            .set_player_velocity(PlayerId(0), [60.0, 0.0, 0.0])
            .expect("velocity");
        between(&mut s);
        let start = s.now();
        for seq in 10..70u32 {
            s.advance(Duration::from_millis(16));
            let secs = s.now().duration_since(start).as_secs_f32();
            let frame = Frame {
                physics_rev: echo,
                ..frame_at([100.0 + 50.0 * secs, 100.0, 20.0])
            };
            send_frame(&mut s, addr(1), seq, frame);
        }
        suspicions(&mut s)
    };
    let nothing = |_: &mut Session| {};
    assert_eq!(
        throw(0, &nothing),
        vec![(0, "speed")],
        "its client has not thrown it yet"
    );
    assert!(throw(1, &nothing).is_empty(), "the server threw it");
    let teleported = |s: &mut Session| {
        s.api().teleport(PlayerId(0), ORIGIN, 0.0, 0).expect("teleport");
    };
    assert_eq!(
        throw(1, &teleported),
        vec![(0, "speed")],
        "a teleport stops the body before the echo"
    );
    let respawned = |s: &mut Session| {
        kill(s, addr(1));
        s.advance(MIN_RESPAWN_TIME);
        s.handle(Inbound::RespawnRequest, addr(1));
        s.place_for_test(&addr(1), ORIGIN);
    };
    assert_eq!(
        throw(1, &respawned),
        vec![(0, "speed")],
        "a throw meant for the last life gives the next nothing"
    );
    let acked = |s: &mut Session| {
        s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        s.advance(PHYSICS_ACK_GRACE);
    };
    assert!(throw(0, &acked).is_empty(), "acked long enough ago, it counts unechoed");
    let delivered_late = |s: &mut Session| {
        s.advance(Duration::from_secs(5));
        s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    };
    assert!(
        throw(1, &delivered_late).is_empty(),
        "a throw the lane delivered late counts from its delivery"
    );
}

#[test]
fn the_frame_that_echoes_a_throw_may_show_what_it_took_since_the_last() {
    // Applied at once, the frames since lost on the way up; `ack_first`: its ack, as late, lands before the frame.
    let lost = |ack_first: bool| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api()
            .set_player_velocity(PlayerId(0), [60.0, 0.0, 0.0])
            .expect("velocity");
        send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
        s.advance(Duration::from_millis(1000));
        if ack_first {
            s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        }
        let shown = Frame {
            physics_rev: 1,
            ..frame_at([160.0, 100.0, 20.0])
        };
        send_frame(&mut s, addr(1), 2, shown);
        suspicions(&mut s)
    };
    assert!(lost(false).is_empty(), "the frames between were lost");
    assert!(lost(true).is_empty(), "a late ack does not say when it came");
}

#[test]
fn a_fast_throw_overwritten_by_a_still_one_counts_only_until_the_frame_that_echoes_it() {
    // 100 m/s, then 0; `acked`: the ack lands before the echo; `moved`: where the echoed frame shows the body, half a
    // second after the throws; then, half a second on, a frame 60 m further (walking and the jitter cover ~20 m).
    let run = |acked: bool, moved: f32| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api()
            .set_player_velocity(PlayerId(0), [100.0, 0.0, 0.0])
            .expect("fast");
        s.api().set_player_velocity(PlayerId(0), [0.0; 3]).expect("still");
        s.advance(Duration::from_millis(500));
        if acked {
            s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        }
        let echoed = |x: f32| Frame {
            physics_rev: 2,
            ..frame_at([ORIGIN[0] + x, ORIGIN[1], ORIGIN[2]])
        };
        send_frame(&mut s, addr(1), 1, echoed(moved));
        let at_echo = suspicions(&mut s);
        s.advance(Duration::from_millis(500));
        send_frame(&mut s, addr(1), 2, echoed(moved + 60.0));
        (at_echo, suspicions(&mut s))
    };
    for acked in [false, true] {
        let (at_echo, after) = run(acked, 0.0);
        assert!(at_echo.is_empty());
        assert!(
            !after.is_empty(),
            "acked {acked}: what it did not take by the echo is gone"
        );
        let (at_echo, after) = run(acked, 45.0);
        assert!(
            at_echo.is_empty(),
            "acked {acked}: the path before the echo was its, frames lost"
        );
        assert!(!after.is_empty(), "acked {acked}");
    }
}

#[test]
fn a_stricter_gravity_its_client_acked_but_does_not_echo_holds_after_the_grace() {
    let air = |echo: u16| Frame {
        on_ground: false,
        physics_rev: echo,
        ..frame_at([100.0, 100.0, 27.0])
    };
    // Long in the air already when the mode makes its gravity stricter.
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, air(0));
    s.advance(Duration::from_secs(60));
    s.api().set_gravity(PlayerId(0), Some(-0.002)).expect("rev 1");
    s.api().set_gravity(PlayerId(0), Some(DEFAULT_GRAVITY)).expect("rev 2");
    send_frame(&mut s, addr(1), 2, air(1));
    assert!(
        suspicions(&mut s).is_empty(),
        "the game's gravity may still be on its way"
    );
    s.advance(PHYSICS_ACK_GRACE);
    send_frame(&mut s, addr(1), 3, air(1));
    assert!(suspicions(&mut s).is_empty(), "unacked, its client may not have it yet");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    // Past the grace the gravity is in force, and the hang is timed under it from here.
    s.advance(PHYSICS_ACK_GRACE);
    send_frame(&mut s, addr(1), 4, air(1));
    s.advance(Duration::from_secs(60));
    send_frame(&mut s, addr(1), 5, air(1));
    assert_eq!(
        suspicions(&mut s),
        vec![(0, "fly")],
        "acked, an echo held back keeps the looser check no longer"
    );
    send_frame(&mut s, addr(1), 6, air(2));
    assert!(suspicions(&mut s).is_empty(), "its late echo changes nothing");
    assert_eq!(s.pending_physics_for_test(&addr(1)), 0);

    // Acks that trickle in keep the lane alive, but hold the looser check no longer than the send limit.
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, air(0));
    s.advance(Duration::from_secs(60));
    s.api().set_gravity(PlayerId(0), Some(-0.002)).expect("rev 1");
    s.api().set_gravity(PlayerId(0), Some(DEFAULT_GRAVITY)).expect("rev 2");
    send_frame(&mut s, addr(1), 2, air(1));
    assert!(suspicions(&mut s).is_empty(), "within the send limit");
    s.advance(PHYSICS_SEND_LIMIT);
    send_frame(&mut s, addr(1), 3, air(1));
    s.advance(Duration::from_secs(60));
    send_frame(&mut s, addr(1), 4, air(1));
    assert_eq!(suspicions(&mut s), vec![(0, "fly")], "unacked past the send limit");
}

#[test]
fn a_dead_body_echoes_its_gravity_too() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, a watcher
    kill(&mut s, addr(1));
    s.api().set_gravity(PlayerId(0), Some(0.002)).expect("valid while dead");
    let frame = Frame {
        alive: false,
        physics_rev: 1,
        ..test_frame()
    };
    let sends = sync_and_tick(&mut s, addr(1), 1000, frame);
    assert_eq!(
        traits_to(&sends, addr(2), 0).map(|t| t.gravity),
        Some(0.002),
        "the gravity is not the life's: the corpse falls with it"
    );
}

#[test]
fn a_throw_its_body_sat_down_before_applying_is_dropped() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .set_player_velocity(PlayerId(0), [60.0, 0.0, 0.0])
        .expect("velocity");
    assert_eq!(s.pending_physics_for_test(&addr(1)), 1);
    enter(&mut s, addr(1), 1, vid, 0);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    assert_eq!(
        s.pending_physics_for_test(&addr(1)),
        0,
        "seated, it has nothing to throw"
    );
}

#[test]
fn physics_commands_count_in_order_up_to_the_revision_the_owner_echoes() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, a watcher near enough for every frame
    s.place_for_test(&addr(2), test_frame().pos);
    s.api().set_gravity(PlayerId(0), Some(0.002)).expect("rev 1");
    s.api().set_gravity(PlayerId(0), Some(0.016)).expect("rev 2");
    let (mut seq, mut shown) = (0, DEFAULT_GRAVITY);
    // The gravity the watcher's copy falls with after the frame.
    let mut relayed = |s: &mut Session, echo: u16| {
        seq += 1;
        let frame = Frame {
            physics_rev: echo,
            ..test_frame()
        };
        if let Some(traits) = traits_to(&sync_and_tick(s, addr(1), seq, frame), addr(2), 0) {
            shown = traits.gravity;
        }
        shown
    };
    assert_eq!(relayed(&mut s, 0), DEFAULT_GRAVITY, "nothing applied yet");
    assert_eq!(relayed(&mut s, 7), DEFAULT_GRAVITY, "an echo past what was sent");
    assert_eq!(relayed(&mut s, 1), 0.002, "the first applied, the second on its way");
    assert_eq!(relayed(&mut s, 2), 0.016);
    assert_eq!(relayed(&mut s, 1), 0.016, "an echo going back changes nothing");
    assert_eq!(relayed(&mut s, 2), 0.016, "nor one repeated");

    for _ in 0..PHYSICS_PENDING_MAX {
        s.api()
            .set_player_velocity(PlayerId(0), [0.0, 0.0, 1.0])
            .expect("within the queue");
    }
    assert!(
        matches!(
            s.api().set_player_velocity(PlayerId(0), [0.0, 0.0, 1.0]),
            Err(ApiError::ReliableQueueFull)
        ),
        "a client that never echoes holds no more"
    );
    relayed(&mut s, 2 + PHYSICS_PENDING_MAX as u16);
    s.api()
        .set_player_velocity(PlayerId(0), [0.0, 0.0, 1.0])
        .expect("the echo freed the queue");
}

#[test]
fn gravity_is_stored_relayed_and_kept_through_a_respawn() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, a watcher near enough
    s.place_for_test(&addr(2), test_frame().pos);
    let sends = s.api().set_gravity(PlayerId(0), Some(0.002)).expect("gravity");
    assert!(matches!(
        owner_packets(&sends, addr(1)).as_slice(),
        [Outbound::SetGravity { gravity, rev: 1, .. }] if *gravity == 0.002
    ));
    assert!(
        s.api()
            .set_gravity(PlayerId(0), Some(0.002))
            .expect("no change")
            .is_empty()
    );
    for bad in [f32::NAN, 0.2, -0.11] {
        assert!(matches!(
            s.api().set_gravity(PlayerId(0), Some(bad)),
            Err(ApiError::InvalidPhysics(_))
        ));
    }
    let sync = |s: &mut Session, seq: u32| {
        let frame = Frame {
            physics_rev: 1,
            ..test_frame()
        };
        let sends = sync_and_tick(s, addr(1), seq, frame);
        traits_to(&sends, addr(2), 0).map(|t| t.gravity)
    };
    assert_eq!(sync(&mut s, 1), Some(0.002), "observers fall with it");
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    s.handle(Inbound::RespawnRequest, addr(1));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().gravity, 0.002, "kept");
    assert!(
        sync(&mut s, 2).is_none_or(|g| g == 0.002),
        "a show after the respawn carries it too"
    );
}

#[test]
fn a_light_body_may_jump_higher_and_hang_longer_and_a_weightless_one_rise() {
    // Each session sets the gravity once: its frames echo revision 1.
    let air = |z: f32| Frame {
        on_ground: false,
        physics_rev: 1,
        ..frame_at([100.0, 100.0, z])
    };
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_gravity(PlayerId(0), Some(0.001)).expect("an eighth");
    send_frame(&mut s, addr(1), 1, air(27.0));
    s.advance(Duration::from_secs(20));
    send_frame(&mut s, addr(1), 2, air(27.0));
    assert!(suspicions(&mut s).is_empty(), "a long jump");
    s.advance(Duration::from_secs(20));
    send_frame(&mut s, addr(1), 3, air(27.0));
    assert_eq!(suspicions(&mut s), vec![(0, "fly")], "but not forever");

    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_gravity(PlayerId(0), Some(0.001)).expect("an eighth");
    send_frame(&mut s, addr(1), 1, air(40.0));
    assert_eq!(suspicions(&mut s), vec![(0, "fly")], "a light body climbs no faster");

    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_gravity(PlayerId(0), Some(1e-30)).expect("next to none");
    send_frame(&mut s, addr(1), 1, air(27.0));
    s.advance(Duration::from_secs(600));
    send_frame(&mut s, addr(1), 2, air(27.0));
    assert!(suspicions(&mut s).is_empty(), "it comes down later than anyone waits");

    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_gravity(PlayerId(0), Some(-0.002)).expect("up");
    send_frame(&mut s, addr(1), 1, air(27.0));
    s.advance(Duration::from_secs(60));
    send_frame(&mut s, addr(1), 2, air(27.0));
    assert!(suspicions(&mut s).is_empty(), "the mode pulls it up");
    send_frame(&mut s, addr(1), 3, air(300.0));
    assert_eq!(
        suspicions(&mut s),
        vec![(0, "fly")],
        "no faster than the game lets it climb"
    );

    // Long in the air when the mode pulls it up; its frames still echo the old revision.
    let (mut s, _, _) = strict_pair(ORIGIN);
    let unapplied = |z: f32| Frame {
        physics_rev: 0,
        ..air(z)
    };
    send_frame(&mut s, addr(1), 1, unapplied(27.0));
    s.advance(Duration::from_secs(60));
    s.api().set_gravity(PlayerId(0), Some(-0.002)).expect("up");
    send_frame(&mut s, addr(1), 2, unapplied(27.0));
    assert_eq!(suspicions(&mut s), vec![(0, "fly")], "not before its client runs on it");

    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_gravity(PlayerId(0), Some(0.016)).expect("heavy");
    let heavy = Frame {
        physics_rev: 1,
        ..frame_at([100.0, 100.0, 80.0])
    };
    send_frame(&mut s, addr(1), 1, heavy);
    assert_eq!(suspicions(&mut s), vec![(0, "fly")], "a heavy body climbs no higher");
}

#[test]
fn the_drunk_level_is_stored_and_the_respawn_grant_sobers_the_player_up() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let sends = s.api().set_drunk_level(PlayerId(0), 200).expect("drunk");
    assert!(matches!(
        owner_packets(&sends, addr(1)).as_slice(),
        [Outbound::SetDrunkLevel { level: 200, .. }]
    ));
    assert!(s.api().set_drunk_level(PlayerId(0), 200).expect("no change").is_empty());
    assert_eq!(s.api().player(PlayerId(0)).unwrap().drunk_level, 200);
    kill(&mut s, addr(1));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().drunk_level, 200, "death keeps it");
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        owner_packets(&grant, addr(1))
            .iter()
            .any(|p| matches!(p, Outbound::SetDrunkLevel { level: 0, .. })),
        "the grant sobers it up on the owner"
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().drunk_level, 0);
    // Sober, the next grant owes nothing.
    kill_as_event(&mut s, addr(1), 2);
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        !owner_packets(&grant, addr(1))
            .iter()
            .any(|p| matches!(p, Outbound::SetDrunkLevel { .. }))
    );
}

#[test]
fn stats_start_full_and_are_kept_per_stat() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let view = s.api().player(PlayerId(0)).unwrap();
    assert_eq!((view.stamina, view.lung_capacity), (1000, 1000));
    let sends = s
        .api()
        .set_player_stat(PlayerId(0), PlayerStat::Stamina, 250)
        .expect("stamina");
    assert!(matches!(
        owner_packets(&sends, addr(1)).as_slice(),
        [Outbound::SetPlayerStats {
            stamina: 250,
            lung_capacity: 1000,
            ..
        }]
    ));
    let sends = s
        .api()
        .set_player_stat(PlayerId(0), PlayerStat::LungCapacity, 0)
        .expect("lungs");
    assert!(matches!(
        owner_packets(&sends, addr(1)).as_slice(),
        [Outbound::SetPlayerStats {
            stamina: 250,
            lung_capacity: 0,
            ..
        }]
    ));
    assert!(
        s.api()
            .set_player_stat(PlayerId(0), PlayerStat::LungCapacity, 0)
            .expect("no change")
            .is_empty()
    );
    assert!(matches!(
        s.api().set_player_stat(PlayerId(0), PlayerStat::Stamina, 1001),
        Err(ApiError::InvalidPhysics(_))
    ));
}

#[test]
fn world_bounds_hold_the_frames_of_the_body_and_of_the_vehicle_it_drives() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, a watcher
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), at);
    s.tick();
    let min = [at[0] - 10.0, at[1] - 10.0];
    let max = [at[0] + 10.0, at[1] + 10.0];
    for bad in [(max, min), ([f32::NAN, 0.0], [1.0, 1.0]), ([-7000.0, 0.0], [0.0, 10.0])] {
        assert!(matches!(
            s.api().set_world_bounds(PlayerId(0), Some(bad)),
            Err(ApiError::InvalidPhysics(_))
        ));
    }
    let sends = s.api().set_world_bounds(PlayerId(0), Some((min, max))).expect("bounds");
    assert!(matches!(
        owner_packets(&sends, addr(1)).as_slice(),
        [Outbound::SetWorldBounds { bounds: Some(_), .. }]
    ));
    assert!(
        s.api()
            .set_world_bounds(PlayerId(0), Some((min, max)))
            .expect("no change")
            .is_empty()
    );

    let out = Frame {
        pos: [at[0] + 30.0, at[1] - 30.0, at[2]],
        vel: [0.3, -0.3, 0.1],
        ..test_frame()
    };
    let relayed = frozen_relay(&mut s, 3, out).expect("relayed");
    assert_eq!(relayed.pos, [max[0], min[1], at[2]], "at the edges it crossed");
    assert_eq!(relayed.vel, [0.0, 0.0, 0.1], "without the speed out");
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, relayed.pos);

    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    let mut state = driving_state([at[0] - 40.0, at[1], at[2]]);
    state.move_speed = [-0.5, 0.2, 0.0];
    vehicle_frame(&mut s, addr(1), vid, state);
    let v = s.api().vehicle(VehicleId(vid)).unwrap();
    assert_eq!(v.pos, [min[0], at[1], at[2]], "the vehicle it drives stays in too");

    s.api().set_world_bounds(PlayerId(0), None).expect("whole world");
    assert_eq!(s.api().player(PlayerId(0)).unwrap().world_bounds, None);
}

#[test]
fn world_bounds_that_leave_the_body_outside_move_its_movement_check_to_the_edge() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let (min, max) = ([300.0, 0.0], [400.0, 200.0]);
    s.api().set_world_bounds(PlayerId(0), Some((min, max))).expect("bounds");
    send_frame(&mut s, addr(1), 1, frame_at([300.0, 100.0, 20.0]));
    assert!(suspicions(&mut s).is_empty(), "the client put it at the edge");
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, [300.0, 100.0, 20.0]);

    s.api()
        .teleport(PlayerId(0), [100.0, 100.0, 20.0], 0.0, 0)
        .expect("teleport out");
    send_frame(&mut s, addr(1), 2, frame_at([300.0, 100.0, 20.0]));
    assert!(suspicions(&mut s).is_empty(), "the warp lands at the edge too");
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, [300.0, 100.0, 20.0]);
}

#[test]
fn world_bounds_hold_a_vehicle_by_its_driver_and_leave_a_passenger_to_it() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), at);
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    let bounds = ([at[0] - 10.0, at[1] - 10.0], [at[0] + 10.0, at[1] + 10.0]);
    s.api().set_world_bounds(PlayerId(0), Some(bounds)).expect("bounds");
    let out = [at[0] + 40.0, at[1], at[2]];

    // A bounded passenger rides out with the vehicle.
    enter(&mut s, addr(2), 1, vid, 0);
    enter(&mut s, addr(1), 1, vid, 1);
    vehicle_frame(&mut s, addr(2), vid, driving_state(out));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, out);
    sync_pos(&mut s, 3, addr(1), out);
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, out, "the seat, not the edge");

    // A bounded driver that paused leaves the vehicle to a syncer, and its bounds with it.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), at);
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    s.api().set_world_bounds(PlayerId(0), Some(bounds)).expect("bounds");
    enter(&mut s, addr(1), 1, vid, 0);
    let paused = Frame {
        pos: at,
        paused: true,
        ..test_frame()
    };
    frozen_relay(&mut s, 3, paused);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(1)));
    vehicle_frame(&mut s, addr(2), vid, driving_state(out));
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().pos,
        [bounds.1[0], at[1], at[2]],
        "the syncer's frames stay in too"
    );
}

// --- World gravity (ADR 0093) ---

fn world_gravity(gravity: f32, virtual_world: u32) -> crate::sdk::WorldGravityParams {
    crate::sdk::WorldGravityParams {
        gravity,
        scope: WorldScope {
            virtual_world,
            interior: 0,
            instance: 0,
        },
    }
}

// Gravity values by recipient.
type Gravities = Vec<(SocketAddr, f32)>;

// The `WorldGravity` and `SetGravity` values in `sends`.
fn gravities(sends: &[Send]) -> (Gravities, Gravities) {
    let mut world = Vec::new();
    let mut body = Vec::new();
    for send in sends {
        match send.packet {
            Outbound::WorldGravity { gravity, .. } => world.push((send.to[0], gravity)),
            Outbound::SetGravity { gravity, .. } => body.push((send.to[0], gravity)),
            _ => {}
        }
    }
    (world, body)
}

#[test]
fn a_world_gravity_reaches_its_scope_and_pulls_the_bodies_without_their_own() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    let (id, sends) = s.api().set_world_gravity(world_gravity(0.002, 0)).expect("valid");
    let light = vec![(addr(1), 0.002)];
    assert_eq!(gravities(&sends), (light.clone(), light.clone()), "only its scope");
    assert_eq!(s.api().world_gravity(WorldScope::default()), Some(0.002));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().gravity, 0.002);
    let game = vec![(addr(1), DEFAULT_GRAVITY)];
    let left = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(gravities(&left), (game.clone(), game.clone()), "the game's elsewhere");
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(gravities(&back), (light.clone(), light));
    let reset = s.api().reset_world_gravity(id).expect("known");
    assert_eq!(gravities(&reset), (game.clone(), game));
    assert_eq!(s.api().reset_world_gravity(id), Err(ApiError::WorldGravityNotFound(id)));
    assert!(
        s.api().set_world_gravity(world_gravity(0.5, 0)).is_err(),
        "out of range"
    );
}

#[test]
fn a_body_with_its_own_gravity_keeps_it_in_any_world() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api().set_gravity(PlayerId(0), Some(0.016)).expect("heavy");
    let (_, sends) = s.api().set_world_gravity(world_gravity(0.002, 0)).expect("valid");
    assert_eq!(
        gravities(&sends),
        (vec![(addr(1), 0.002)], vec![]),
        "its body keeps its own"
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().gravity, 0.016);
    let sends = s.api().set_gravity(PlayerId(0), None).expect("its world's");
    assert_eq!(gravities(&sends), (vec![], vec![(addr(1), 0.002)]));
    let sends = s
        .api()
        .set_gravity(PlayerId(0), Some(DEFAULT_GRAVITY))
        .expect("the game's");
    assert_eq!(
        gravities(&sends),
        (vec![], vec![(addr(1), DEFAULT_GRAVITY)]),
        "its own, though it is the game's"
    );
}

#[test]
fn the_latest_world_gravity_of_a_scope_wins_and_resetting_it_brings_back_the_one_before() {
    let mut s = session();
    join(&mut s, addr(1));
    let (first, _) = s.api().set_world_gravity(world_gravity(0.002, 0)).expect("valid");
    let (second, sends) = s.api().set_world_gravity(world_gravity(-0.001, 0)).expect("valid");
    assert_eq!(gravities(&sends).0, vec![(addr(1), -0.001)]);
    let sends = s.api().reset_world_gravity(second).expect("known");
    assert_eq!(gravities(&sends).0, vec![(addr(1), 0.002)]);
    let (_, sends) = s.api().set_world_gravity(world_gravity(0.0, 7)).expect("valid");
    assert_eq!(gravities(&sends), (vec![], vec![]), "another scope");
    let sends = s.api().reset_world_gravity(first).expect("known");
    assert_eq!(gravities(&sends).0, vec![(addr(1), DEFAULT_GRAVITY)]);
}

#[test]
fn a_player_joining_later_gets_the_gravity_of_its_world() {
    let mut s = session();
    s.api().set_world_gravity(world_gravity(0.004, 0)).expect("valid");
    let mut sends = s.client_hello(&crate::test_support::hello_of(nm_at(addr(1))), addr(1));
    let sp = s.api().spawn_point();
    s.api()
        .spawn_player(PlayerId(0), sp, skin_for(0), variant_for(0))
        .expect("arm connect spawn");
    sends.extend(s.handle(Inbound::RequestSpawn, addr(1)));
    let light = vec![(addr(1), 0.004)];
    assert_eq!(gravities(&sends), (light.clone(), light));
}

#[test]
fn a_vehicle_climbs_as_far_as_its_world_gravity_lets_it() {
    // An Infernus goes up to ~87 m/s and climbs at ~61 m/s under the game's gravity.
    let climb = |gravity: Option<f32>, speed: f32| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        if let Some(g) = gravity {
            s.api().set_world_gravity(world_gravity(g, 0)).expect("valid");
        }
        let vid = infernus_at(&mut s, ORIGIN);
        s.api()
            .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
            .expect("driver");
        let start = s.now();
        for seq in 1..=50u32 {
            s.advance(Duration::from_millis(100));
            let z = ORIGIN[2] + speed * s.now().duration_since(start).as_secs_f32();
            let mut st = driving_state([ORIGIN[0], ORIGIN[1], z]);
            st.move_speed = [0.0, 0.0, speed / 50.0];
            vehicle_frame_seq(&mut s, addr(1), vid, seq, st);
        }
        suspicions(&mut s)
    };
    assert_eq!(climb(None, 75.0), vec![(0, "vehicle_speed")], "the game's gravity");
    assert!(
        climb(Some(0.002), 75.0).is_empty(),
        "a light world keeps a jump's climb"
    );
    assert_eq!(
        climb(Some(0.002), 120.0),
        vec![(0, "vehicle_speed")],
        "no faster than the vehicle goes"
    );
    assert!(climb(Some(-0.002), 120.0).is_empty(), "a world that pulls up lifts it");
}

#[test]
fn a_climb_built_under_a_light_world_gravity_outlasts_its_reset() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let (id, _) = s.api().set_world_gravity(world_gravity(-0.002, 0)).expect("valid");
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    let mut seq = 0;
    let mut z = ORIGIN[2];
    let mut climb = |s: &mut Session, secs: u32, speed: f32| {
        for _ in 0..secs * 10 {
            seq += 1;
            s.advance(Duration::from_millis(100));
            z += speed * 0.1;
            let mut st = driving_state([ORIGIN[0], ORIGIN[1], z]);
            st.move_speed = [0.0, 0.0, speed / 50.0];
            vehicle_frame_seq(s, addr(1), vid, seq, st);
        }
    };
    climb(&mut s, 3, 120.0);
    s.api().reset_world_gravity(id).expect("known");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    climb(&mut s, 3, 100.0);
    assert!(suspicions(&mut s).is_empty(), "the climb it built goes on");
    climb(&mut s, 12, 100.0);
    assert_eq!(
        suspicions(&mut s),
        vec![(0, "vehicle_speed")],
        "until the game's gravity has stopped it"
    );
}

#[test]
fn a_world_gravity_waits_while_the_body_that_follows_it_cannot_take_its_own() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    while s.api().set_player_velocity(PlayerId(0), [0.0, 0.0, 1.0]).is_ok() {}
    let (_, sends) = s.api().set_world_gravity(world_gravity(0.002, 0)).expect("valid");
    let other = vec![(addr(2), 0.002)];
    assert_eq!(
        gravities(&sends),
        (other.clone(), other),
        "neither goes out to the player whose physics queue is full"
    );
    // Its client echoes every command: the queue empties, and both go out together.
    send_frame(
        &mut s,
        addr(1),
        1,
        Frame {
            physics_rev: 32,
            ..frame_at(ORIGIN)
        },
    );
    let sends = s.reconcile_streaming();
    assert_eq!(gravities(&sends), (vec![(addr(1), 0.002)], vec![(addr(1), 0.002)]));
}

#[test]
fn a_resource_gives_its_world_gravity_a_new_value_even_with_every_slot_taken() {
    let mut s = session();
    let mut first = None;
    for i in 0..crate::world_elements::MAX_WORLD_GRAVITIES as u32 {
        let (id, _) = s.api().set_world_gravity(world_gravity(0.004, i)).expect("room");
        first.get_or_insert(id);
    }
    assert!(s.api().set_world_gravity(world_gravity(0.004, 9999)).is_err(), "full");
    s.api()
        .replace_world_gravity(first.expect("set"), 0.006)
        .expect("a new value needs no new slot");
    assert_eq!(s.api().world_gravity(WorldScope::default()), Some(0.006));
}

#[test]
fn a_vehicle_pulled_up_climbs_at_the_speed_its_frames_carry_through_uneven_frames() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_world_gravity(world_gravity(-0.1, 0)).expect("valid");
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    let speed = 245.0;
    let mut z = ORIGIN[2];
    for seq in 1..=12u32 {
        // Frames 250 ms apart: late, though not yet a stall.
        s.advance(Duration::from_millis(250));
        z += speed * 0.25;
        let mut st = driving_state([ORIGIN[0], ORIGIN[1], z]);
        st.move_speed = [0.0, 0.0, speed / 50.0];
        vehicle_frame_seq(&mut s, addr(1), vid, seq, st);
    }
    assert!(suspicions(&mut s).is_empty());
}

// --- World properties (ADR 0137) ---

fn world_properties(properties: u8, virtual_world: u32) -> crate::sdk::WorldPropertiesParams {
    crate::sdk::WorldPropertiesParams {
        properties,
        scope: WorldScope {
            virtual_world,
            interior: 0,
            instance: 0,
        },
    }
}

// The `WorldProperties` in `sends`, by recipient.
fn properties_sent(sends: &[Send]) -> Vec<(SocketAddr, u8)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::WorldProperties { properties, .. } => Some((s.to[0], properties)),
            _ => None,
        })
        .collect()
}

// Player 0 in a new vehicle of `model` at the origin, which its frames then move at a steady speed.
struct Ride {
    vid: u32,
    seq: u32,
    pos: [f32; 3],
}

impl Ride {
    fn new(s: &mut Session, model: u16) -> Self {
        let vid = vehicle_of_at(s, model, ORIGIN);
        s.api()
            .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
            .expect("driver");
        Ride {
            vid,
            seq: 0,
            pos: ORIGIN,
        }
    }

    // Moves it for `secs` at `across` and `up`, m/s.
    fn go(&mut self, s: &mut Session, secs: f32, across: f32, up: f32) {
        for _ in 0..(secs * 10.0).round() as u32 {
            self.seq += 1;
            s.advance(Duration::from_millis(100));
            self.pos[0] += across * 0.1;
            self.pos[2] += up * 0.1;
            let mut st = driving_state(self.pos);
            st.move_speed = [across / 50.0, 0.0, up / 50.0];
            let v = s.roster.vehicle(self.vid).expect("vehicle");
            (st.epoch, st.pose_rev) = (v.epoch, v.pose_rev);
            vehicle_frame_seq(s, addr(1), self.vid, self.seq, st);
        }
    }
}

const TRACTOR: u16 = 531;
const BMX: u16 = 481;
const INFERNUS: u16 = 411;

#[test]
fn world_properties_reach_their_scope_and_go_with_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    let set = WORLD_PROPERTY_FLYING_CARS | WORLD_PROPERTY_CARS_ON_WATER;
    let (id, sends) = s.api().set_world_properties(world_properties(set, 0)).expect("room");
    assert_eq!(properties_sent(&sends), vec![(addr(1), set)], "only its scope");
    let left = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(properties_sent(&left), vec![(addr(1), 0)], "none elsewhere");
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(properties_sent(&back), vec![(addr(1), set)]);
    let (over, sends) = s
        .api()
        .set_world_properties(world_properties(WORLD_PROPERTY_HIGH_JUMP, 0))
        .expect("room");
    assert_eq!(properties_sent(&sends), vec![(addr(1), WORLD_PROPERTY_HIGH_JUMP)]);
    let sends = s.api().reset_world_properties(over).expect("known");
    assert_eq!(properties_sent(&sends), vec![(addr(1), set)], "the ones set before");
    let sends = s.api().reset_world_properties(id).expect("known");
    assert_eq!(properties_sent(&sends), vec![(addr(1), 0)]);
    assert_eq!(
        s.api().reset_world_properties(id),
        Err(ApiError::WorldPropertiesNotFound(id))
    );
}

#[test]
fn a_resource_gives_its_world_properties_a_new_set_even_with_every_slot_taken() {
    let mut s = session();
    let mut first = None;
    for i in 0..crate::world_elements::MAX_WORLD_PROPERTIES as u32 {
        let (id, _) = s.api().set_world_properties(world_properties(0, i)).expect("room");
        first.get_or_insert(id);
    }
    assert!(s.api().set_world_properties(world_properties(0, 9999)).is_err(), "full");
    s.api()
        .replace_world_properties(first.expect("set"), WORLD_PROPERTY_HIGH_JUMP)
        .expect("a new set needs no new slot");
    assert_eq!(
        s.api().world_properties(WorldScope::default()),
        WORLD_PROPERTY_HIGH_JUMP
    );
}

#[test]
fn a_car_flies_as_fast_as_the_game_lets_it_only_in_a_world_of_flying_cars() {
    // What a tractor did in flight: 75 m/s down a dive and level out of it, ~36 m/s up.
    let fly = |properties: u8, model: u16, across: f32, up: f32| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api()
            .set_world_properties(world_properties(properties, 0))
            .expect("room");
        Ride::new(&mut s, model).go(&mut s, 6.0, across, up);
        suspicions(&mut s)
    };
    let flagged = vec![(0, "vehicle_speed")];
    let others = WORLD_PROPERTIES & !WORLD_PROPERTY_FLYING_CARS;
    for (across, up) in [(75.0, 0.0), (60.0, 36.0), (20.0, 72.0)] {
        assert!(
            fly(WORLD_PROPERTY_FLYING_CARS, TRACTOR, across, up).is_empty(),
            "{across} {up}"
        );
        assert_eq!(fly(others, TRACTOR, across, up), flagged, "{across} {up} on the ground");
    }
    assert_eq!(
        fly(WORLD_PROPERTY_FLYING_CARS, TRACTOR, 100.0, 0.0),
        flagged,
        "too fast"
    );
    assert_eq!(
        fly(WORLD_PROPERTY_FLYING_CARS, TRACTOR, 0.0, 100.0),
        flagged,
        "too steep"
    );
    assert_eq!(
        fly(WORLD_PROPERTY_FLYING_CARS, BMX, 75.0, 0.0),
        flagged,
        "a bicycle does not fly"
    );
    assert!(
        fly(WORLD_PROPERTY_FLYING_CARS, INFERNUS, 85.0, 0.0).is_empty(),
        "a fast car keeps its own top speed"
    );
}

#[test]
fn a_flight_outlasts_the_property_that_let_it_until_its_speed_is_gone() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let (id, _) = s
        .api()
        .set_world_properties(world_properties(WORLD_PROPERTY_FLYING_CARS, 0))
        .expect("room");
    let mut ride = Ride::new(&mut s, TRACTOR);
    ride.go(&mut s, 3.0, 40.0, 60.0);
    s.api().reset_world_properties(id).expect("known");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    ride.go(&mut s, 3.0, 60.0, 50.0);
    ride.go(&mut s, 10.0, 60.0, -10.0);
    assert!(suspicions(&mut s).is_empty(), "it glides on");
    ride.go(&mut s, 30.0, 60.0, 0.0);
    assert!(suspicions(&mut s).contains(&(0, "vehicle_speed")), "not for good");
}

#[test]
fn a_respawned_vehicle_starts_without_the_flight_of_its_old_life() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let (id, _) = s
        .api()
        .set_world_properties(world_properties(WORLD_PROPERTY_FLYING_CARS, 0))
        .expect("room");
    let mut ride = Ride::new(&mut s, TRACTOR);
    ride.go(&mut s, 2.0, 60.0, 0.0);
    s.api().reset_world_properties(id).expect("known");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    s.advance(Duration::from_secs(2));
    s.api().respawn_vehicle(VehicleId(ride.vid)).expect("known");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(ride.vid), 0)
        .expect("driver");
    ride.pos = ORIGIN;
    ride.go(&mut s, 3.0, 75.0, 0.0);
    assert_eq!(suspicions(&mut s), vec![(0, "vehicle_speed")]);
}

#[test]
fn a_bicycle_hops_high_within_its_limits_and_goes_on_under_a_light_gravity() {
    // The hardest high hop measured: 59 m/s off the ground, 68 m up in 2.8 s.
    let measured = |s: &mut Session, ride: &mut Ride| {
        for i in 0..28 {
            ride.go(s, 0.1, 15.0, (56.0 - 2.25 * i as f32).max(0.0));
        }
    };
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api()
        .set_world_properties(world_properties(WORLD_PROPERTY_HIGH_BUNNY_HOP, 0))
        .expect("room");
    let mut ride = Ride::new(&mut s, BMX);
    measured(&mut s, &mut ride);
    assert!(suspicions(&mut s).is_empty());
    assert!(
        (s.api().vehicle(VehicleId(ride.vid)).unwrap().pos[2] - ride.pos[2]).abs() < 0.01,
        "taken as it is"
    );

    // The hop is as hard on a bicycle whose handling makes it slow, one hop after another. Returns what the check says
    // and the most it cut a height by.
    let slow = |properties: u8| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api()
            .set_world_properties(world_properties(properties, 0))
            .expect("room");
        let mut ride = Ride::new(&mut s, BMX);
        let max_velocity = crate::sdk::vehicle_handling_property("max_velocity").expect("property");
        s.api()
            .set_vehicle_handling(VehicleId(ride.vid), max_velocity, Some(20.0))
            .expect("valid");
        // Past the time its old top speed still bounds it.
        ride.go(&mut s, 31.0, 0.0, 0.0);
        let mut cut = 0.0_f32;
        for _ in 0..3 {
            for i in 0..28 {
                ride.go(&mut s, 0.1, 5.0, (56.0 - 2.25 * i as f32).max(0.0));
                let taken = s.api().vehicle(VehicleId(ride.vid)).unwrap().pos[2];
                cut = cut.max(ride.pos[2] - taken);
            }
            ride.go(&mut s, 3.2, 5.0, -ride.pos[2] / 3.2);
        }
        (suspicions(&mut s), cut)
    };
    let (flags, cut) = slow(WORLD_PROPERTY_HIGH_BUNNY_HOP);
    assert!(flags.is_empty(), "a slow bicycle");
    assert!(cut < 0.01, "every height taken as it is, cut by {cut}");
    assert!(
        slow(0).0.contains(&(0, "vehicle_speed")),
        "a slow bicycle without the property"
    );

    let float = |properties: u8, model: u16, speed: f32, reset: bool| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api().set_world_gravity(world_gravity(0.0005, 0)).expect("valid");
        let (id, _) = s
            .api()
            .set_world_properties(world_properties(properties, 0))
            .expect("room");
        let mut ride = Ride::new(&mut s, model);
        ride.go(&mut s, 1.0, 5.0, 0.0);
        if reset {
            s.api().reset_world_properties(id).expect("known");
            s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        }
        ride.go(&mut s, 7.0, 5.0, speed);
        suspicions(&mut s)
    };
    let flagged = vec![(0, "vehicle_speed")];
    assert!(float(WORLD_PROPERTY_HIGH_BUNNY_HOP, BMX, 59.0, false).is_empty());
    assert!(
        float(WORLD_PROPERTY_HIGH_BUNNY_HOP, BMX, 59.0, true).is_empty(),
        "under way at the reset"
    );
    assert_eq!(
        float(WORLD_PROPERTY_HIGH_JUMP, BMX, 59.0, false),
        flagged,
        "another property"
    );
    assert_eq!(
        float(WORLD_PROPERTY_HIGH_BUNNY_HOP, BMX, 90.0, false),
        flagged,
        "too fast"
    );
    assert_eq!(
        float(WORLD_PROPERTY_HIGH_BUNNY_HOP, TRACTOR, 59.0, false),
        flagged,
        "a car does not hop"
    );
}

#[test]
fn a_high_jump_fits_the_limits_and_goes_on_under_a_light_gravity() {
    // Rises for `secs` at the game's climb limit; returns what the check says.
    let rise = |properties: u8, gravity: Option<f32>, secs: f32| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api()
            .set_world_properties(world_properties(properties, 0))
            .expect("room");
        let mut rev = 0;
        if let Some(g) = gravity {
            s.api().set_gravity(PlayerId(0), Some(g)).expect("valid");
            rev = 1;
        }
        let mut z = ORIGIN[2];
        for seq in 1..=(secs * 10.0) as u32 {
            s.advance(Duration::from_millis(100));
            z += 1.25;
            let frame = Frame {
                on_ground: false,
                physics_rev: rev,
                ..frame_at([ORIGIN[0], ORIGIN[1], z])
            };
            send_frame(&mut s, addr(1), seq, frame);
        }
        suspicions(&mut s)
    };
    let flagged = vec![(0, "fly")];
    assert!(
        rise(0, None, 0.7).is_empty(),
        "a whole high jump is within the usual limits"
    );
    assert!(
        rise(WORLD_PROPERTY_HIGH_JUMP, Some(0.0005), 8.0).is_empty(),
        "a light body"
    );
    assert_eq!(rise(0, Some(0.0005), 8.0), flagged, "without the property");
    assert_eq!(
        rise(WORLD_PROPERTY_HIGH_JUMP, None, 8.0),
        flagged,
        "the game's gravity ends a jump"
    );
}

// --- World ceilings (ADR 0138) ---

fn aircraft_ceiling(aircraft: f32, virtual_world: u32) -> crate::sdk::WorldCeilingsParams {
    crate::sdk::WorldCeilingsParams {
        ceilings: Ceilings {
            jetpack: None,
            aircraft: Some(aircraft),
        },
        scope: WorldScope {
            virtual_world,
            interior: 0,
            instance: 0,
        },
    }
}

// The `WorldCeilings` in `sends`, by recipient.
fn ceilings_sent(sends: &[Send]) -> Vec<(SocketAddr, Ceilings)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::WorldCeilings { ceilings, .. } => Some((s.to[0], ceilings)),
            _ => None,
        })
        .collect()
}

// How far below the claimed height the server took the ride's vehicle, m.
fn cut(s: &mut Session, ride: &Ride) -> f32 {
    ride.pos[2] - s.api().vehicle(VehicleId(ride.vid)).expect("vehicle").pos[2]
}

fn ack_all(s: &mut Session) {
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
}

const HYDRA: u16 = 520;
const MAVERICK: u16 = 487;
const OVER_CEILING: &str = "vehicle_ceiling";

#[test]
fn world_ceilings_reach_their_scope_and_go_with_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    let both = Ceilings {
        jetpack: Some(30.0),
        aircraft: Some(200.0),
    };
    let scope = WorldScope::default();
    let (id, sends) = s
        .api()
        .set_world_ceilings(crate::sdk::WorldCeilingsParams { ceilings: both, scope })
        .expect("room");
    assert_eq!(ceilings_sent(&sends), vec![(addr(1), both)], "only its scope");
    let left = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(ceilings_sent(&left), vec![(addr(1), Ceilings::default())]);
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(ceilings_sent(&back), vec![(addr(1), both)]);
    let over = aircraft_ceiling(500.0, 0);
    let (over_id, sends) = s.api().set_world_ceilings(over).expect("room");
    assert_eq!(ceilings_sent(&sends), vec![(addr(1), over.ceilings)], "applies whole");
    let sends = s.api().reset_world_ceilings(over_id).expect("known");
    assert_eq!(ceilings_sent(&sends), vec![(addr(1), both)], "the ones set before");
    let sends = s.api().reset_world_ceilings(id).expect("known");
    assert_eq!(ceilings_sent(&sends), vec![(addr(1), Ceilings::default())]);
    assert_eq!(
        s.api().reset_world_ceilings(id),
        Err(ApiError::WorldCeilingsNotFound(id))
    );
}

#[test]
fn world_ceilings_are_refused_out_of_range_and_past_their_number() {
    let mut s = session();
    for bad in [-1.0, 3001.0, f32::NAN] {
        assert!(s.api().set_world_ceilings(aircraft_ceiling(bad, 0)).is_err(), "{bad}");
    }
    let mut first = None;
    for i in 0..crate::world_elements::MAX_WORLD_CEILINGS as u32 {
        let (id, _) = s.api().set_world_ceilings(aircraft_ceiling(100.0, i)).expect("room");
        first.get_or_insert(id);
    }
    let first = first.expect("set");
    assert!(
        s.api().set_world_ceilings(aircraft_ceiling(100.0, 9999)).is_err(),
        "full"
    );
    let new = aircraft_ceiling(300.0, 0).ceilings;
    s.api()
        .replace_world_ceilings(first, new)
        .expect("new values need no new slot");
    assert_eq!(s.api().world_ceilings(WorldScope::default()), new);
    assert!(
        s.api()
            .replace_world_ceilings(first, aircraft_ceiling(-1.0, 0).ceilings)
            .is_err()
    );
}

#[test]
fn an_aircraft_goes_past_its_ceiling_as_far_as_the_game_lets_it_and_is_cut_there() {
    // Climbs from 20 m at 30 m/s under a ceiling of 100 m; returns the most it was cut and what the check says.
    let climb = |model: u16, properties: u8, ceiling: Option<f32>, secs: f32| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api()
            .set_world_properties(world_properties(properties, 0))
            .expect("room");
        if let Some(c) = ceiling {
            s.api().set_world_ceilings(aircraft_ceiling(c, 0)).expect("room");
        }
        ack_all(&mut s);
        s.advance(Duration::from_secs(2));
        let mut ride = Ride::new(&mut s, model);
        ride.go(&mut s, secs, 10.0, 30.0);
        (cut(&mut s, &ride), suspicions(&mut s))
    };
    for model in [HYDRA, MAVERICK] {
        // Within the farthest measured, 101 m past the ceiling.
        assert_eq!(
            climb(model, 0, Some(100.0), 5.8),
            (0.0, vec![]),
            "{model} on its inertia"
        );
        let (cut, flags) = climb(model, 0, Some(100.0), 20.0);
        assert!((cut - 400.0).abs() < 1.0, "{model} held at 220 m, cut by {cut}");
        assert_eq!(flags[0], (0, OVER_CEILING), "{model}");
        assert_eq!(climb(model, 0, None, 20.0), (0.0, vec![]), "{model} without a ceiling");
        assert_eq!(climb(model, 0, Some(700.0), 20.0), (0.0, vec![]), "{model} below it");
    }
    let (cut, flags) = climb(INFERNUS, WORLD_PROPERTY_FLYING_CARS, Some(100.0), 20.0);
    assert!((cut - 320.0).abs() < 1.0, "a flying car is held at 300 m, cut by {cut}");
    assert_eq!(flags[0], (0, OVER_CEILING));
    let (_, flags) = climb(INFERNUS, 0, Some(100.0), 20.0);
    assert!(
        flags.iter().all(|f| f.1 != OVER_CEILING),
        "a car that does not fly has no ceiling"
    );
}

#[test]
fn a_ceiling_lowered_under_a_flight_lets_it_fall_and_no_more() {
    // A Hydra at 920 m when the ceiling comes down to 100 m: it climbs on for a moment, then sinks at `sink` m/s.
    let lowered = |sink: f32| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api().set_world_ceilings(aircraft_ceiling(1000.0, 0)).expect("room");
        let mut ride = Ride::new(&mut s, HYDRA);
        ride.go(&mut s, 9.0, 0.0, 100.0);
        s.api().set_world_ceilings(aircraft_ceiling(100.0, 0)).expect("room");
        ack_all(&mut s);
        ride.go(&mut s, 2.0, 30.0, 20.0);
        let mut most = 0.0_f32;
        while ride.pos[2] > 200.0 && ride.seq < 900 {
            ride.go(&mut s, 0.5, 5.0, -sink);
            most = most.max(cut(&mut s, &ride));
        }
        (most, suspicions(&mut s))
    };
    // The slowest fall measured.
    assert_eq!(lowered(15.0), (0.0, vec![]));
    let (most, flags) = lowered(0.0);
    assert!(most > 300.0, "one that stays up is brought down, cut by {most}");
    assert_eq!(flags[0], (0, OVER_CEILING));
}

#[test]
fn a_flight_far_below_its_old_ceiling_falls_from_where_it_is_when_the_ceiling_comes_down() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_world_ceilings(aircraft_ceiling(3000.0, 0)).expect("room");
    ack_all(&mut s);
    s.advance(Duration::from_secs(2));
    let mut ride = Ride::new(&mut s, HYDRA);
    ride.go(&mut s, 9.0, 0.0, 100.0);
    // Long after the time a new ceiling gives a flight.
    ride.go(&mut s, 10.0, 30.0, 0.0);
    s.api().set_world_ceilings(aircraft_ceiling(100.0, 0)).expect("room");
    ack_all(&mut s);
    ride.go(&mut s, 6.0, 30.0, 0.0);
    assert_eq!(cut(&mut s, &ride), 0.0, "it still has time to fall");
    ride.go(&mut s, 40.0, 5.0, 0.0);
    let held = cut(&mut s, &ride);
    assert!(held > 100.0, "one that stays up is brought down, cut by {held}");
    assert_eq!(suspicions(&mut s)[0], (0, OVER_CEILING));
}

#[test]
fn a_ceiling_that_keeps_coming_down_gives_a_flight_no_new_height() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_world_ceilings(aircraft_ceiling(700.0, 0)).expect("room");
    ack_all(&mut s);
    s.advance(Duration::from_secs(2));
    let mut ride = Ride::new(&mut s, HYDRA);
    ride.go(&mut s, 6.0, 0.0, 100.0);
    for step in 1..=30 {
        s.api()
            .set_world_ceilings(aircraft_ceiling(700.0 - 20.0 * step as f32, 0))
            .expect("room");
        ack_all(&mut s);
        ride.go(&mut s, 2.0, 0.0, 20.0);
    }
    let height = s.api().vehicle(VehicleId(ride.vid)).expect("vehicle").pos[2];
    assert!(height < 820.0, "never past the first ceiling's bound, at {height}");
    assert_eq!(suspicions(&mut s)[0], (0, OVER_CEILING));
}

#[test]
fn a_flight_let_go_above_its_ceiling_falls_from_where_it_was_frozen() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_world_ceilings(aircraft_ceiling(1000.0, 0)).expect("room");
    ack_all(&mut s);
    s.advance(Duration::from_secs(2));
    let mut ride = Ride::new(&mut s, HYDRA);
    ride.go(&mut s, 9.0, 0.0, 100.0);
    s.api().set_world_ceilings(aircraft_ceiling(100.0, 0)).expect("room");
    ack_all(&mut s);
    ride.go(&mut s, 20.0, 5.0, 0.0);
    assert_eq!(cut(&mut s, &ride), 0.0, "little is left of its height");
    let id = VehicleId(ride.vid);
    s.api().set_vehicle_frozen(id, true).expect("known");
    ride.go(&mut s, 20.0, 0.0, 0.0);
    s.api().set_vehicle_frozen(id, false).expect("known");
    let mut most = 0.0_f32;
    for _ in 0..40 {
        ride.go(&mut s, 0.5, 5.0, -15.0);
        most = most.max(cut(&mut s, &ride));
    }
    assert_eq!((most, suspicions(&mut s)), (0.0, vec![]));
}

#[test]
fn a_claim_of_a_raised_sea_out_of_reach_gives_a_flight_no_new_height() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let scope = WorldScope::default();
    s.api()
        .set_sea_level(crate::sdk::SeaLevelParams { level: 900.0, scope })
        .expect("room");
    s.api().set_world_ceilings(aircraft_ceiling(100.0, 0)).expect("room");
    ack_all(&mut s);
    s.advance(Duration::from_secs(2));
    let mut ride = Ride::new(&mut s, HYDRA);
    ride.pos = [1200.0, -1000.0, 850.0];
    s.api()
        .set_vehicle_position(VehicleId(ride.vid), ride.pos)
        .expect("placed");
    // Hovers over dry ground; one frame in twenty claims the sea 1.8 km away.
    let dry = ride.pos;
    for _ in 0..60 {
        ride.go(&mut s, 1.9, 1.0, 0.0);
        ride.pos = [170.0, -2500.0, dry[2]];
        ride.go(&mut s, 0.1, 0.0, 0.0);
        ride.pos = dry;
    }
    let height = s.api().vehicle(VehicleId(ride.vid)).expect("vehicle").pos[2];
    assert!(height < 230.0, "it stays at {height}");
}

#[test]
fn a_ceiling_does_not_hold_what_floats_on_a_raised_sea() {
    const SKIMMER: u16 = 460;
    // Afloat over the ground the sea covers, and as high beyond it.
    for (x, y, afloat) in [(170.0, -2500.0, true), (1200.0, -1000.0, false)] {
        let (mut s, _, _) = strict_pair(ORIGIN);
        let scope = WorldScope::default();
        s.api()
            .set_sea_level(crate::sdk::SeaLevelParams { level: 800.0, scope })
            .expect("room");
        s.api().set_world_ceilings(aircraft_ceiling(100.0, 0)).expect("room");
        ack_all(&mut s);
        let mut ride = Ride::new(&mut s, SKIMMER);
        ride.pos = [x, y, 801.0];
        s.api()
            .set_vehicle_position(VehicleId(ride.vid), ride.pos)
            .expect("placed");
        ride.go(&mut s, 60.0, 10.0, 0.0);
        let held = cut(&mut s, &ride);
        assert_eq!(held == 0.0, afloat, "cut by {held}");
        assert_eq!(suspicions(&mut s).is_empty(), afloat);
    }
}

#[test]
fn a_ceiling_reset_lets_a_flight_climb_on() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let (id, _) = s.api().set_world_ceilings(aircraft_ceiling(100.0, 0)).expect("room");
    let mut ride = Ride::new(&mut s, MAVERICK);
    ride.go(&mut s, 5.0, 0.0, 30.0);
    s.api().reset_world_ceilings(id).expect("known");
    ride.go(&mut s, 20.0, 0.0, 30.0);
    assert_eq!((cut(&mut s, &ride), suspicions(&mut s)), (0.0, vec![]));
}

#[test]
fn a_ceiling_does_not_hold_what_stands_on_high_ground_hangs_free_of_gravity_or_was_thrown() {
    // A Maverick set down on the summit of Mount Chiliad, on its wheels or on its side.
    for wheels in [crate::protocol::VEHICLE_WHEELS_KNOWN | 0x0F, 0] {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api().set_world_ceilings(aircraft_ceiling(100.0, 0)).expect("room");
        let ride = Ride::new(&mut s, MAVERICK);
        let summit = [-2300.0, -1650.0, 484.0];
        s.api()
            .set_vehicle_position(VehicleId(ride.vid), summit)
            .expect("placed");
        for seq in 1..=600 {
            s.advance(Duration::from_millis(100));
            let v = s.roster.vehicle(ride.vid).expect("vehicle");
            let mut st = driving_state(summit);
            (st.epoch, st.pose_rev, st.move_speed, st.wheels) = (v.epoch, v.pose_rev, [0.0; 3], wheels);
            vehicle_frame_seq(&mut s, addr(1), ride.vid, seq, st);
        }
        assert_eq!(s.api().vehicle(VehicleId(ride.vid)).expect("vehicle").pos[2], summit[2]);
        assert!(suspicions(&mut s).is_empty());
    }

    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_world_ceilings(aircraft_ceiling(100.0, 0)).expect("room");
    s.api().set_world_gravity(world_gravity(0.0, 0)).expect("valid");
    let mut ride = Ride::new(&mut s, MAVERICK);
    ride.go(&mut s, 30.0, 0.0, 30.0);
    assert_eq!((cut(&mut s, &ride), suspicions(&mut s)), (0.0, vec![]), "no gravity");

    // Thrown at 200 m/s: gravity stops it 1000 m up.
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_world_ceilings(aircraft_ceiling(100.0, 0)).expect("room");
    let mut ride = Ride::new(&mut s, MAVERICK);
    ride.go(&mut s, 1.0, 0.0, 0.0);
    s.api()
        .set_vehicle_velocity(VehicleId(ride.vid), [0.0, 0.0, 4.0])
        .expect("thrown");
    for i in 0..100 {
        s.advance(Duration::from_millis(100));
        ride.pos[2] += (200.0 - 2.0 * i as f32) * 0.1;
        let v = s.roster.vehicle(ride.vid).expect("vehicle");
        let mut st = driving_state(ride.pos);
        (st.epoch, st.pose_rev, st.move_speed) = (v.epoch, v.pose_rev, [0.0, 0.0, 4.0 - 0.04 * i as f32]);
        ride.seq += 1;
        vehicle_frame_seq(&mut s, addr(1), ride.vid, ride.seq, st);
    }
    assert!(ride.pos[2] > 1000.0);
    assert!(
        suspicions(&mut s).iter().all(|f| f.1 != OVER_CEILING),
        "the throw carries it past the ceiling"
    );
}

// --- World game speed (ADR 0139) ---

fn game_speed(speed: f32, virtual_world: u32) -> crate::sdk::WorldGameSpeedParams {
    crate::sdk::WorldGameSpeedParams {
        speed,
        scope: WorldScope {
            virtual_world,
            interior: 0,
            instance: 0,
        },
    }
}

// The `WorldGameSpeed` in `sends`, by recipient.
fn speeds_sent(sends: &[Send]) -> Vec<(SocketAddr, f32)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::WorldGameSpeed { speed, .. } => Some((s.to[0], speed)),
            _ => None,
        })
        .collect()
}

// A pair under strict checks in a world at `speed`, long enough for its client to run at nothing else.
fn pair_at(speed: f32) -> Session {
    let (mut s, _, _) = strict_pair(ORIGIN);
    set_speed(&mut s, speed);
    s
}

// Player 0 on foot, whose frames move it at a steady speed.
struct Walk {
    seq: u32,
    pos: [f32; 3],
    on_ground: bool,
}

impl Walk {
    fn new(s: &mut Session, on_ground: bool) -> Self {
        let mut w = Walk {
            seq: 0,
            pos: ORIGIN,
            on_ground,
        };
        w.go(s, 0.1, 0.0);
        w
    }

    // Moves it for `secs` at `across` m/s; how far behind its claim the server then has it, m.
    fn go(&mut self, s: &mut Session, secs: f32, across: f32) -> f32 {
        let mut behind = 0.0;
        for _ in 0..(secs * 10.0).round() as u32 {
            self.seq += 1;
            s.advance(Duration::from_millis(100));
            self.pos[0] += across * 0.1;
            let frame = Frame {
                on_ground: self.on_ground,
                ..frame_at(self.pos)
            };
            send_frame(s, addr(1), self.seq, frame);
            behind = self.pos[0] - s.api().player(PlayerId(0)).expect("player").pos[0];
        }
        behind
    }
}

#[test]
fn a_world_game_speed_reaches_its_scope_and_goes_with_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    let (id, sends) = s.api().set_world_game_speed(game_speed(0.5, 0)).expect("room");
    assert_eq!(speeds_sent(&sends), vec![(addr(1), 0.5)], "only its scope");
    let left = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(speeds_sent(&left), vec![(addr(1), 1.0)]);
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(speeds_sent(&back), vec![(addr(1), 0.5)]);
    let joined = { s.api().set_virtual_world(PlayerId(1), 0).expect("known") };
    assert_eq!(speeds_sent(&joined), vec![(addr(2), 0.5)]);
    let sends = s.api().reset_world_game_speed(id).expect("known");
    let mut sent = speeds_sent(&sends);
    sent.sort_by_key(|&(to, _)| to);
    assert_eq!(sent, vec![(addr(1), 1.0), (addr(2), 1.0)]);
    assert_eq!(
        s.api().reset_world_game_speed(id),
        Err(ApiError::WorldGameSpeedNotFound(id))
    );
}

#[test]
fn a_world_game_speed_is_refused_out_of_range_and_past_their_number() {
    let mut s = session();
    for bad in [0.0, 0.05, 3.1, -1.0, f32::NAN] {
        assert!(s.api().set_world_game_speed(game_speed(bad, 0)).is_err(), "{bad}");
    }
    let mut first = None;
    for i in 0..crate::world_elements::MAX_WORLD_GAME_SPEEDS as u32 {
        let (id, _) = s.api().set_world_game_speed(game_speed(2.0, i)).expect("room");
        first.get_or_insert(id);
    }
    let first = first.expect("set");
    assert!(s.api().set_world_game_speed(game_speed(2.0, 9999)).is_err(), "full");
    s.api()
        .replace_world_game_speed(first, 0.5)
        .expect("a new value needs no new slot");
    assert_eq!(s.api().world_game_speed(WorldScope::default()), Some(0.5));
    assert!(s.api().replace_world_game_speed(first, 0.0).is_err());
}

#[test]
fn a_body_runs_as_fast_as_its_world_and_no_faster() {
    // A sprint is 8.1 m/s and the limit 9.5, in game time.
    for speed in [0.5, 1.0, 2.0] {
        let mut s = pair_at(speed);
        let mut w = Walk::new(&mut s, true);
        assert!(w.go(&mut s, 20.0, 8.1 * speed) < 0.01, "a sprint at {speed}");
        assert!(suspicions(&mut s).is_empty(), "a sprint at {speed}");
        assert!(w.go(&mut s, 60.0 / speed, 12.0 * speed) > 12.0, "too fast at {speed}");
        assert_eq!(suspicions(&mut s)[0], (0, "speed"), "too fast at {speed}");
    }
}

#[test]
fn a_vehicle_drives_as_fast_as_its_world_and_no_faster() {
    // The Infernus goes 66.7 m/s by its handling, and the limit is 1.3 of that.
    for speed in [0.5, 1.0, 2.0] {
        let mut s = pair_at(speed);
        let mut ride = Ride::new(&mut s, INFERNUS);
        ride.go(&mut s, 20.0, 62.0 * speed, 0.0);
        assert!(suspicions(&mut s).is_empty(), "at top speed in a world at {speed}");
        ride.go(&mut s, 20.0 / speed, 110.0 * speed, 0.0);
        assert_eq!(
            suspicions(&mut s).first(),
            Some(&(0, "vehicle_speed")),
            "too fast in a world at {speed}"
        );
    }
}

#[test]
fn a_body_hangs_in_the_air_as_long_as_the_game_time_it_has() {
    // Four seconds of game time without a fall are too long.
    for (speed, within, past) in [(0.5, 7.5, 1.0), (1.0, 3.7, 0.7), (2.0, 1.8, 0.5)] {
        let mut s = pair_at(speed);
        let mut w = Walk::new(&mut s, false);
        w.go(&mut s, within, 0.0);
        assert!(suspicions(&mut s).is_empty(), "{within} s at {speed}");
        w.go(&mut s, past, 0.0);
        assert_eq!(suspicions(&mut s), vec![(0, "fly")], "{} s at {speed}", within + past);
    }
}

#[test]
fn a_change_of_speed_flags_nobody() {
    let mut s = pair_at(2.0);
    let mut w = Walk::new(&mut s, true);
    // Its client takes each speed a moment after the server sent it and acks it later still.
    let mut before = 2.0;
    for next in [0.5, 3.0, 0.1, 2.0, 1.0] {
        w.go(&mut s, 5.0, 8.1 * before);
        s.api().set_world_game_speed(game_speed(next, 0)).expect("room");
        w.go(&mut s, 0.3, 8.1 * before);
        w.go(&mut s, 0.3, 8.1 * next);
        ack_all(&mut s);
        assert!(w.go(&mut s, 5.0, 8.1 * next) < 0.01, "from {before} to {next}");
        assert!(suspicions(&mut s).is_empty(), "from {before} to {next}");
        before = next;
    }
    // From a slow world into a fast one: a jump half over when the speed changes.
    let mut s = pair_at(0.5);
    let mut w = Walk::new(&mut s, false);
    w.go(&mut s, 3.0, 0.0);
    set_speed(&mut s, 2.0);
    w.go(&mut s, 0.1, 0.0);
    assert!(suspicions(&mut s).is_empty(), "3.7 s of game time in the air");
}

#[test]
fn a_new_speed_lends_nothing_for_the_time_before_it() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let mut w = Walk::new(&mut s, true);
    w.go(&mut s, 60.0, 0.0);
    s.api().set_world_game_speed(game_speed(3.0, 0)).expect("room");
    // One frame of 200 m, far less than a minute of running.
    assert!(w.go(&mut s, 0.1, 2000.0) > 100.0);
    assert_eq!(suspicions(&mut s).first(), Some(&(0, "teleport")));
}

#[test]
fn a_refused_explosion_report_lends_the_driver_no_speed_of_its_senders_world() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_world_game_speed(game_speed(3.0, 7)).expect("room");
    s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    let mut ride = Ride::new(&mut s, INFERNUS);
    ride.go(&mut s, 0.1, 0.0, 0.0);
    let epoch = s.roster.vehicle(ride.vid).expect("vehicle").epoch;
    for event_id in 1..=200 {
        let report = Inbound::VehicleExplode {
            event_id,
            vehicle_id: ride.vid,
            epoch,
            cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
            attacker: None,
        };
        s.handle(report, addr(2));
        ride.go(&mut s, 0.1, 110.0, 0.0);
    }
    assert_eq!(suspicions(&mut s).first(), Some(&(0, "vehicle_speed")));
}

#[test]
fn a_faster_world_lends_nothing_once_its_client_left_it() {
    let mut s = pair_at(2.0);
    let mut w = Walk::new(&mut s, true);
    w.go(&mut s, 5.0, 16.0);
    s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    ack_all(&mut s);
    w.go(&mut s, 1.5, 8.1);
    assert!(suspicions(&mut s).is_empty(), "back at the game's own speed");
    w.go(&mut s, 5.0, 16.0);
    assert_eq!(suspicions(&mut s).first(), Some(&(0, "speed")));
}

#[test]
fn a_blast_throws_a_body_as_far_as_its_world_carries_it() {
    // 40 m/s for 50 points of loss, fading over 4 s, in game time.
    let thrown = |speed: f32, real_ms: u64, far: f32| {
        let mut s = pair_at(speed);
        send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
        s.note_blow(addr(1), s.now());
        let hurt = |pos| Frame {
            hp: 50.0,
            ..frame_at(pos)
        };
        send_frame(&mut s, addr(1), 2, hurt(ORIGIN));
        s.advance(Duration::from_millis(real_ms));
        let pos = [ORIGIN[0] + far, ORIGIN[1], ORIGIN[2]];
        relayed_pos(&send_frame(&mut s, addr(1), 3, hurt(pos))).expect("relayed")[0] - ORIGIN[0]
    };
    assert_eq!(thrown(1.0, 1000, 50.0), 50.0);
    assert_eq!(thrown(2.0, 500, 50.0), 50.0, "twice as fast");
    assert_eq!(thrown(0.5, 2000, 50.0), 50.0, "half as fast");
    assert!(thrown(0.5, 1000, 50.0) < 50.0, "no sooner");
}

#[test]
fn fire_is_held_to_the_pace_of_its_world() {
    // A rifle every second of game time: three at once, then one a second.
    for speed in [0.5, 1.0, 2.0] {
        let mut s = pair_at(speed);
        let second = Duration::from_secs(1);
        let taken = (0..100)
            .filter(|_| {
                s.advance(Duration::from_millis(100));
                ack_all(&mut s);
                s.spend_fire_pace_for_test(&addr(1), 33, second)
            })
            .count() as f32;
        let fair = 10.0 * speed / 0.9;
        assert!((fair..fair + 3.5).contains(&taken), "{taken} in 10 s at {speed}");
    }
}

#[test]
fn a_vehicle_burns_out_in_game_time() {
    // The server takes an explosion after 4 s of burning.
    let explodes = |speed: f32, real_ms: u64| {
        let mut s = pair_at(speed);
        let mut ride = Ride::new(&mut s, INFERNUS);
        ride.go(&mut s, 0.1, 0.0, 0.0);
        s.roster.burn_vehicle_for_test(ride.vid);
        s.advance(Duration::from_millis(real_ms));
        let epoch = s.roster.vehicle(ride.vid).expect("vehicle").epoch;
        let report = Inbound::VehicleExplode {
            event_id: 1,
            vehicle_id: ride.vid,
            epoch,
            cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
            attacker: None,
        };
        s.handle(report, addr(1))
            .iter()
            .any(|s| matches!(s.packet, Outbound::VehicleDeath { .. }))
    };
    assert!(explodes(1.0, 4100) && !explodes(1.0, 3500));
    assert!(explodes(2.0, 2100) && !explodes(2.0, 1500));
    assert!(explodes(0.5, 8100) && !explodes(0.5, 7000));
}

#[test]
fn a_new_controller_does_not_recount_the_time_a_vehicle_stood_idle() {
    // It burns for 2 s at the game's own speed, then its first driver, whose client runs at 3, blows it up.
    let mut s = pair_at(3.0);
    let mut ride = Ride::new(&mut s, INFERNUS);
    s.roster.burn_vehicle_for_test(ride.vid);
    s.advance(Duration::from_secs(2));
    ride.go(&mut s, 0.1, 0.0, 0.0);
    let epoch = s.roster.vehicle(ride.vid).expect("vehicle").epoch;
    let report = Inbound::VehicleExplode {
        event_id: 1,
        vehicle_id: ride.vid,
        epoch,
        cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
        attacker: None,
    };
    let sends = s.handle(report, addr(1));
    assert!(!sends.iter().any(|s| matches!(s.packet, Outbound::VehicleDeath { .. })));
}

#[test]
fn a_flight_falls_to_a_lowered_ceiling_at_the_pace_of_its_world() {
    // A Hydra 720 m over the new ceiling sinks at the slowest fall measured, 15 m a game second.
    for speed in [0.5, 2.0] {
        let mut s = pair_at(speed);
        s.api().set_world_ceilings(aircraft_ceiling(1000.0, 0)).expect("room");
        let mut ride = Ride::new(&mut s, HYDRA);
        ride.go(&mut s, 9.0 / speed, 0.0, 100.0 * speed);
        s.api().set_world_ceilings(aircraft_ceiling(100.0, 0)).expect("room");
        ack_all(&mut s);
        ride.go(&mut s, 2.0 / speed, 30.0 * speed, 20.0 * speed);
        let mut most = 0.0_f32;
        while ride.pos[2] > 200.0 && ride.seq < 2500 {
            ride.go(&mut s, 0.5, 5.0, -15.0 * speed);
            most = most.max(cut(&mut s, &ride));
        }
        assert_eq!((most, suspicions(&mut s)), (0.0, vec![]), "at {speed}");
    }
}

#[test]
fn a_loose_trailer_does_not_fly_in_a_world_of_flying_cars() {
    const ARTICULATED_TRAILER: u16 = 435;
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api()
        .set_world_properties(world_properties(WORLD_PROPERTY_FLYING_CARS, 0))
        .expect("room");
    // Nobody drives it: player 0 beside it syncs it.
    let vid = vehicle_of_at(&mut s, ARTICULATED_TRAILER, ORIGIN);
    s.tick();
    let mut ride = Ride {
        vid,
        seq: 0,
        pos: ORIGIN,
    };
    ride.go(&mut s, 6.0, 20.0, 72.0);
    assert_eq!(suspicions(&mut s), vec![(0, "vehicle_speed")]);
}

#[test]
fn a_high_hop_on_a_slope_throws_a_slow_bicycle_across_too() {
    // At 60 m/s along the up of a bicycle on a 30 degree slope, until it is back at its height.
    let hop = |properties: u8| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        s.api()
            .set_world_properties(world_properties(properties, 0))
            .expect("room");
        let mut ride = Ride::new(&mut s, BMX);
        let max_velocity = crate::sdk::vehicle_handling_property("max_velocity").expect("property");
        s.api()
            .set_vehicle_handling(VehicleId(ride.vid), max_velocity, Some(20.0))
            .expect("valid");
        // Past the time its old top speed still bounds it.
        ride.go(&mut s, 31.0, 0.0, 0.0);
        for i in 0..52 {
            ride.go(&mut s, 0.1, 30.0, 52.0 - 2.0 * i as f32);
        }
        suspicions(&mut s)
    };
    assert!(hop(WORLD_PROPERTY_HIGH_BUNNY_HOP).is_empty());
    assert_eq!(hop(0), vec![(0, "vehicle_speed")]);
}
