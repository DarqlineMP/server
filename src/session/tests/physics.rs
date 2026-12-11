use super::*;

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
