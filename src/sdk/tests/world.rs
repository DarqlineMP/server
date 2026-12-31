use super::*;

#[test]
fn set_time_validates_range_and_targets_the_owner() {
    // Recipient-implicit runtime time on the player's own reliable lane (event_id 2 after the join
    // PlayerSkills push at event_id 1). Out-of-range hours/minutes and unknown id are typed errors (no send).
    let mut s = session();
    connect(&mut s, addr(1)); // id 0

    let send = s.api().set_time(PlayerId(0), 23, 59).expect("valid time");
    assert_eq!(send.to, vec![addr(1)]);
    assert_eq!(
        send.packet,
        Outbound::SetTime {
            event_id: 2,
            hours: 23,
            minutes: 59,
        }
    );

    assert_eq!(s.api().set_time(PlayerId(0), 24, 0), Err(ApiError::InvalidTime(24, 0)));
    assert_eq!(s.api().set_time(PlayerId(0), 0, 60), Err(ApiError::InvalidTime(0, 60)));
    assert_eq!(
        s.api().set_time(PlayerId(42), 12, 0),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn set_weather_validates_range_and_targets_the_owner() {
    // Recipient-implicit runtime weather on the player's own reliable lane. The id is bounded to the
    // classic NUM_WEATHERS range (0..=MAX_WEATHER); a higher id is rejected before relay (timecycle OOB guard).
    let mut s = session();
    connect(&mut s, addr(1)); // id 0

    let send = s.api().set_weather(PlayerId(0), MAX_WEATHER).expect("valid weather");
    assert_eq!(send.to, vec![addr(1)]);
    assert_eq!(
        send.packet,
        Outbound::SetWeather {
            event_id: 2,
            weather: MAX_WEATHER,
        }
    );

    assert_eq!(
        s.api().set_weather(PlayerId(0), MAX_WEATHER + 1),
        Err(ApiError::InvalidWeather(MAX_WEATHER + 1))
    );
    assert_eq!(
        s.api().set_weather(PlayerId(42), 1),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

// The weather of one ServerHello, the join's first packet.
fn hello_weather(s: &mut Session, a: SocketAddr) -> u8 {
    let sends = s.client_hello(&crate::test_support::hello_of(nm_at(a)), a);
    s.seal_reliable();
    match sends[0].packet {
        Outbound::ServerHello { weather, .. } => weather,
        ref other => panic!("expected ServerHello, got {other:?}"),
    }
}

#[test]
fn the_world_weather_reaches_players_without_their_own_and_joining_players() {
    let mut s = session();
    assert_eq!(hello_weather(&mut s, addr(1)), crate::roster::DEFAULT_WEATHER);
    connect(&mut s, addr(2)); // id 1
    assert_eq!(s.api().world_weather(), crate::roster::DEFAULT_WEATHER);
    s.api().set_weather(PlayerId(0), 8).expect("own weather");

    let sends = s.api().set_world_weather(5).expect("valid weather");
    assert_eq!(sends.len(), 1, "the player with its own weather is skipped: {sends:?}");
    assert_eq!(sends[0].to, vec![addr(2)]);
    assert!(matches!(sends[0].packet, Outbound::SetWeather { weather: 5, .. }));
    assert_eq!(s.api().world_weather(), 5);
    assert_eq!(s.api().player_weather(PlayerId(0)), Some(8));
    assert_eq!(s.api().player_weather(PlayerId(1)), Some(5));
    assert_eq!(s.api().player_weather(PlayerId(42)), None);

    assert_eq!(
        s.api().set_world_weather(5),
        Ok(Vec::new()),
        "no change, nothing goes out"
    );
    assert_eq!(
        s.api().set_world_weather(MAX_WEATHER + 1),
        Err(ApiError::InvalidWeather(MAX_WEATHER + 1))
    );
    assert_eq!(s.api().world_weather(), 5);

    assert_eq!(
        hello_weather(&mut s, addr(3)),
        5,
        "a joining player gets the world weather"
    );
    assert_eq!(s.api().player_weather(PlayerId(2)), Some(5));
}

#[test]
fn the_world_weather_is_critical_on_a_full_reliable_queue() {
    use crate::reliable::MAX_PENDING_RELIABLE;
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    for _ in 0..MAX_PENDING_RELIABLE + 1 {
        if s.api().set_wanted(PlayerId(0), 1) == Err(ApiError::ReliableQueueFull) {
            break;
        }
        s.seal_reliable();
    }
    assert_eq!(s.api().set_wanted(PlayerId(0), 1), Err(ApiError::ReliableQueueFull));
    let sends = s.api().set_world_weather(9).expect("valid weather");
    assert_eq!(
        sends.len(),
        1,
        "the weather has no resync, so a full queue still takes it"
    );
}

#[test]
fn own_weather_holds_until_its_reset() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    s.api().set_world_weather(3).expect("world weather");
    assert_eq!(
        s.api().reset_weather(PlayerId(0)),
        Ok(Vec::new()),
        "already on the world weather"
    );

    s.api().set_weather(PlayerId(0), 8).expect("own weather");
    assert!(s.api().set_world_weather(4).expect("world weather").is_empty());
    assert_eq!(s.api().player_weather(PlayerId(0)), Some(8), "the own weather holds");

    let sends = s.api().reset_weather(PlayerId(0)).expect("reset");
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(matches!(sends[0].packet, Outbound::SetWeather { weather: 4, .. }));
    assert_eq!(s.api().player_weather(PlayerId(0)), Some(4));
    let sends = s.api().set_world_weather(6).expect("world weather");
    assert_eq!(sends.len(), 1, "back on the world weather");
    assert_eq!(s.api().reset_weather(PlayerId(0)), Ok(Vec::new()));
    assert_eq!(
        s.api().reset_weather(PlayerId(42)),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn own_time_holds_over_the_world_clock_until_its_reset() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1
    assert_eq!(
        s.api().reset_time(PlayerId(0)),
        Ok(Vec::new()),
        "already on the world clock"
    );
    s.api().set_time(PlayerId(0), 23, 0).expect("own time");

    // A frozen and a running world clock both skip the player with its own time.
    let sends = s.api().freeze_clock(9, 15).expect("freeze");
    assert_eq!(sends.len(), 1, "{sends:?}");
    assert_eq!(sends[0].to, vec![addr(2)]);
    let sends = s.api().run_clock(6, 0, 1000).expect("run");
    assert_eq!(sends.len(), 1, "{sends:?}");
    assert_eq!(sends[0].to, vec![addr(2)]);
    s.advance(Duration::from_secs(61));
    assert_eq!(s.api().player_time(PlayerId(0)), Some((23, 0)), "the own time holds");
    assert_eq!(s.api().player_time(PlayerId(1)), Some((7, 1)));
    assert_eq!(s.api().player_time(PlayerId(42)), None);

    // Back to a running clock: RunClock at its time now.
    let sends = s.api().reset_time(PlayerId(0)).expect("reset");
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(matches!(
        sends[0].packet,
        Outbound::RunClock {
            hours: 7,
            minutes: 1,
            minute_ms: 1000,
            ..
        }
    ));
    assert_eq!(s.api().player_time(PlayerId(0)), Some((7, 1)));
    assert_eq!(
        s.api().run_clock(8, 0, 1000).expect("run").len(),
        2,
        "back on the world clock"
    );

    // Back to a frozen clock: SetTime at its time.
    s.api().freeze_clock(10, 30).expect("freeze");
    s.api().set_time(PlayerId(0), 1, 2).expect("own time");
    let sends = s.api().reset_time(PlayerId(0)).expect("reset");
    assert!(matches!(
        sends[0].packet,
        Outbound::SetTime {
            hours: 10,
            minutes: 30,
            ..
        }
    ));
    assert_eq!(s.api().reset_time(PlayerId(0)), Ok(Vec::new()));
    assert_eq!(
        s.api().reset_time(PlayerId(42)),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn the_clock_reads_its_time_running_and_frozen() {
    let mut s = session();
    assert_eq!(s.api().clock_time(), (12, 0), "frozen noon by default");
    s.api().freeze_clock(9, 15).expect("freeze");
    s.advance(Duration::from_secs(3600));
    assert_eq!(s.api().clock_time(), (9, 15), "a frozen clock stands still");

    s.api().run_clock(23, 59, 500).expect("run");
    assert_eq!(s.api().clock_time(), (23, 59));
    s.advance(Duration::from_millis(1500));
    assert_eq!(s.api().clock_time(), (0, 2), "a running clock advances across midnight");
}

#[test]
fn set_garage_open_validates_and_broadcasts_changes_to_all() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1
    assert_eq!(s.api().garage_open(0), Some(false), "shut by default");

    let sends = s.api().set_garage_open(7, true).expect("valid garage");
    assert_eq!(sends.len(), 2, "GarageDoors goes to every connected client");
    for send in &sends {
        assert!(matches!(send.packet, Outbound::GarageDoors { open, .. } if open == 1 << 7));
    }
    assert_eq!(s.api().garage_open(7), Some(true));
    let sends = s.api().set_garage_open(49, true).expect("last garage");
    assert!(matches!(sends[0].packet, Outbound::GarageDoors { open, .. } if open == (1 << 7) | (1 << 49)));

    // A door already so: no change, nothing goes out.
    assert_eq!(s.api().set_garage_open(7, true), Ok(Vec::new()));
    assert_eq!(s.api().set_garage_open(3, false), Ok(Vec::new()));

    let sends = s.api().set_garage_open(7, false).expect("shut");
    assert!(matches!(sends[0].packet, Outbound::GarageDoors { open, .. } if open == 1 << 49));
    assert_eq!(s.api().garage_open(7), Some(false));

    // Out of range: a typed error, nothing changes or goes out.
    for id in [GARAGE_COUNT, 64, u32::MAX] {
        assert_eq!(s.api().set_garage_open(id, true), Err(ApiError::InvalidGarage(id)));
        assert_eq!(s.api().garage_open(id), None);
    }
    assert_eq!(s.api().garage_open(49), Some(true));
}

#[test]
fn add_and_remove_pickup_validate_position_and_id() {
    // A pickup is pure existence/visual/touch policy — no reward arg (the effect is the gamemode's).
    let mut s = session();
    connect(&mut s, addr(1)); // a recipient so create/remove streams are non-empty
    // The recipient's last-known position is seeded to its spawn at join, so place the pickup at
    // spawn to keep it within the player's stream distance (it is then shown/hidden to that player).
    let spawn = s.api().spawn_point().pos;

    let (id, sends) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1212,
            pos: spawn,
            ..Default::default()
        })
        .expect("finite position");
    assert!(matches!(sends[0].packet, Outbound::PickupSync { active: true, .. }));

    // Non-finite position is rejected in the domain layer.
    assert_eq!(
        s.api()
            .add_pickup(PickupSpec {
                model: 1212,
                pos: [f32::NAN, 0.0, 0.0],
                ..Default::default()
            })
            .err(),
        Some(ApiError::InvalidPosition)
    );

    // Remove the created pickup, then a second remove of the same id is PickupNotFound.
    let sends = s.api().remove_pickup(id).expect("existing pickup");
    assert!(matches!(sends[0].packet, Outbound::PickupSync { active: false, .. }));
    assert_eq!(s.api().remove_pickup(id), Err(ApiError::PickupNotFound(id)));
}

#[test]
fn a_pickup_is_refused_a_model_scale_or_place_no_client_shows() {
    let mut s = session();
    let spec = |model: u32, pos: [f32; 3], scale: f32| PickupSpec {
        model,
        pos,
        scale,
        ..Default::default()
    };
    for (name, bad) in [
        ("a vehicle", spec(411, [1.0, 2.0, 3.0], 1.0)),
        ("a gap among the weapons", spec(329, [1.0, 2.0, 3.0], 1.0)),
        ("a model without collision", spec(784, [1.0, 2.0, 3.0], 1.0)),
        ("past the i16 of the client", spec(1240, [4096.0, 0.0, 3.0], 1.0)),
        ("too deep", spec(1240, [0.0, 0.0, -201.0], 1.0)),
        ("a scale too small", spec(1240, [1.0, 2.0, 3.0], 0.05)),
        ("a scale too big", spec(1240, [1.0, 2.0, 3.0], 10.5)),
        ("a scale NaN", spec(1240, [1.0, 2.0, 3.0], f32::NAN)),
    ] {
        assert!(s.api().add_pickup(bad).is_err(), "{name}");
    }
    assert!(
        s.api().add_pickup(spec(356, [-4095.0, 4095.0, 3.0], 10.0)).is_ok(),
        "a weapon at the edge"
    );
}

#[test]
fn a_moved_pickup_is_shown_again_under_a_new_revision() {
    let mut s = session();
    connect(&mut s, addr(1));
    let spawn = s.api().spawn_point().pos;
    let (id, _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos: spawn,
            ..Default::default()
        })
        .expect("valid");
    assert_eq!(s.api().pickup_pose_rev(id), Some(0));
    let to = [spawn[0] + 3.0, spawn[1], spawn[2]];
    let sends = s.api().set_pickup_position(id, to).expect("known");
    assert!(sends.iter().any(|send| send.to == [addr(1)]
        && matches!(send.packet, Outbound::PickupSync { active: true, rev: 1, pos, .. } if pos == to)));
    assert_eq!(s.api().pickup_pose_rev(id), Some(1));

    assert_eq!(
        s.api().set_pickup_position(id, [f32::NAN, 0.0, 0.0]),
        Err(ApiError::InvalidPosition)
    );
    assert_eq!(
        s.api().set_pickup_position(id, [5000.0, 0.0, 0.0]),
        Err(ApiError::InvalidPosition)
    );
    assert_eq!(s.api().pickup_pose_rev(id), Some(1), "a refused move moves nothing");

    let far = [spawn[0] - 2000.0, spawn[1], spawn[2]];
    let sends = s.api().set_pickup_position(id, far).expect("known");
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::PickupSync { active: false, .. })),
        "out of reach: hidden"
    );
    assert_eq!(
        s.api().set_pickup_position(PickupId(999), to),
        Err(ApiError::PickupNotFound(PickupId(999)))
    );
}

#[test]
fn collect_pickup_consumes_collectibles_only() {
    // Collect_pickup despawns an active collectible, but a Static pickup is never consumable (a
    // gamemode-callable method must not be able to delete a permanent interaction marker) -> PickupNotFound.
    let mut s = session();
    connect(&mut s, addr(1)); // a recipient so the despawn stream is non-empty
    // Place the pickups within the recipient's stream distance (seeded to its spawn at join) so the
    // collectible's despawn is streamed to it.
    let spawn = s.api().spawn_point().pos;

    let (collectible, _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos: spawn,
            ..Default::default()
        })
        .expect("finite");
    let (static_pickup, _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1318,
            pos: [spawn[0] + 1.0, spawn[1], spawn[2]],
            behavior: PickupBehavior::Static,
            ..Default::default()
        })
        .expect("finite");

    // A static pickup is not consumable -> PickupNotFound, and it stays (a later remove still finds it).
    assert_eq!(
        s.api().collect_pickup(static_pickup),
        Err(ApiError::PickupNotFound(static_pickup))
    );
    assert!(
        s.api().remove_pickup(static_pickup).is_ok(),
        "the static pickup was not consumed"
    );

    // The collectible consumes once (despawn broadcast); a second collect is PickupNotFound (gone).
    let sends = s.api().collect_pickup(collectible).expect("active collectible");
    assert!(matches!(sends[0].packet, Outbound::PickupSync { active: false, .. }));
    assert_eq!(
        s.api().collect_pickup(collectible),
        Err(ApiError::PickupNotFound(collectible))
    );
}

#[test]
fn add_pickup_scoped_validates_position() {
    // Scoped creation validates the position like add_pickup; the scope itself is free server data.
    let mut s = session();
    connect(&mut s, addr(1)); // a recipient so a streamed create would be non-empty
    let scope = WorldScope {
        virtual_world: 2,
        interior: 7,
        instance: 0,
    };
    assert!(
        s.api()
            .add_pickup_scoped(
                PickupSpec {
                    model: 1240,
                    pos: [1.0, 2.0, 3.0],
                    ..Default::default()
                },
                scope
            )
            .is_ok()
    );
    assert_eq!(
        s.api()
            .add_pickup_scoped(
                PickupSpec {
                    model: 1240,
                    pos: [f32::NAN, 0.0, 0.0],
                    ..Default::default()
                },
                scope
            )
            .err(),
        Some(ApiError::InvalidPosition)
    );
}

#[test]
fn a_pickup_reads_back_its_position_and_who_it_is_shown_to_until_it_is_removed() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1
    let spawn = s.api().spawn_point().pos;
    let mut api = s.api();
    let (pickup, _) = api
        .add_pickup(PickupSpec {
            model: 1212,
            pos: spawn,
            ..Default::default()
        })
        .expect("a pickup");
    let moved = [spawn[0] + 5.0, spawn[1], spawn[2]];
    api.set_pickup_position(pickup, moved).expect("moved");
    let p = api.pickup(pickup).expect("there");
    assert_eq!((p.model, p.pos, p.viewer), (1212, moved, None));

    api.set_pickup_visible(pickup, Some(PlayerId(1)), false)
        .expect("hidden from one");
    assert_eq!(api.pickup_shown(pickup, PlayerId(0)), Ok(true));
    assert_eq!(api.pickup_shown(pickup, PlayerId(1)), Ok(false));
    api.set_pickup_visible(pickup, None, true).expect("shown to everyone");
    assert_eq!(api.pickup_shown(pickup, PlayerId(1)), Ok(true));
    assert_eq!(
        api.pickup_shown(pickup, PlayerId(7)),
        Err(ApiError::PlayerNotFound(PlayerId(7)))
    );

    // A pickup of one player is shown to nobody else.
    let (own, _) = api
        .add_pickup(PickupSpec {
            model: 1212,
            pos: spawn,
            viewer: Some(PlayerId(0)),
            ..Default::default()
        })
        .expect("a pickup of one player");
    assert_eq!(api.pickup(own).expect("there").viewer, Some(PlayerId(0)));
    assert_eq!(api.pickup_shown(own, PlayerId(0)), Ok(true));
    assert_eq!(api.pickup_shown(own, PlayerId(1)), Ok(false));

    api.remove_pickup(pickup).expect("removed");
    assert!(api.pickup(pickup).is_none());
    assert_eq!(
        api.pickup_shown(pickup, PlayerId(0)),
        Err(ApiError::PickupNotFound(pickup))
    );
}

#[test]
fn an_object_reads_back_its_movement_and_attachment_until_it_is_removed() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    let crate_at = |pos: [f32; 3], parent: Option<ObjectParentId>| ObjectParams {
        model: 1225,
        pos,
        rot: [0.0, 0.0, 90.0],
        stream_distance: 100.0,
        parent,
        viewer: None,
        scope: WorldScope::default(),
        scale: 1.0,
        collision: true,
    };
    let (object, _) = s.api().add_object(crate_at([0.0, 0.0, 10.0], None)).expect("an object");
    assert_eq!(s.api().object_movement(object), Some(None), "it stands");
    assert_eq!(s.api().object_attachment(object), Some(None), "it is free");

    // 30 m in 2 s; without a target rotation it ends at its own.
    s.api()
        .move_object(object, [30.0, 0.0, 10.0], None, 2000)
        .expect("moving");
    s.advance(Duration::from_millis(500));
    let m = s.api().object_movement(object).expect("there").expect("moving");
    assert_eq!(
        (m.target, m.rotation, m.speed),
        ([30.0, 0.0, 10.0], [0.0, 0.0, 90.0], 15.0)
    );
    s.api()
        .move_object(object, [30.0, 0.0, 20.0], Some([0.0, 0.0, 180.0]), 1000)
        .expect("a new movement");
    let m = s.api().object_movement(object).expect("there").expect("moving");
    assert_eq!((m.target, m.rotation), ([30.0, 0.0, 20.0], [0.0, 0.0, 180.0]));
    s.api().stop_object(object).expect("stopped");
    assert_eq!(s.api().object_movement(object), Some(None));

    let (parent, _) = s.api().add_object(crate_at([5.0, 5.0, 10.0], None)).expect("a parent");
    s.api()
        .attach_object(
            object,
            ObjectParentId::Object(parent),
            [0.0, 0.0, 1.5],
            [0.0, 0.0, 45.0],
        )
        .expect("attached");
    assert_eq!(
        s.api().object_attachment(object),
        Some(Some(ObjectAttachment {
            parent: ObjectParentId::Object(parent),
            offset: [0.0, 0.0, 1.5],
            rotation: [0.0, 0.0, 45.0],
        }))
    );
    s.api()
        .attach_object(
            object,
            ObjectParentId::PlayerBone(PlayerId(0), PedBone::Head),
            [0.1, 0.0, 0.0],
            [0.0; 3],
        )
        .expect("on a bone");
    assert_eq!(
        s.api()
            .object_attachment(object)
            .expect("there")
            .expect("attached")
            .parent,
        ObjectParentId::PlayerBone(PlayerId(0), PedBone::Head)
    );
    s.api().detach_object(object).expect("detached");
    assert_eq!(s.api().object_attachment(object), Some(None));

    s.api().remove_object(object).expect("removed");
    assert_eq!(s.api().object_movement(object), None);
    assert_eq!(s.api().object_attachment(object), None);
}
