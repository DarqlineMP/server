use super::*;

#[test]
fn vehicle_rotation_reads_back_as_set() {
    // Level at a heading is the heading's own quaternion; pitch, roll and heading come back as set (pitch within
    // -90..=90).
    let level = rotation_of_euler(0.0, 0.0, 90.0);
    let plain = crate::roster::rotation_of_heading(90.0);
    assert!(level.iter().zip(plain).all(|(a, b)| (a - b).abs() < 1e-6));
    for set in [
        [0.0, 0.0, 0.0],
        [30.0, -45.0, 120.0],
        [-80.0, 170.0, -10.0],
        [0.0, 180.0, 45.0],
    ] {
        let back = euler_of_rotation(&rotation_of_euler(set[0], set[1], set[2]));
        for (b, s) in back.iter().zip(set) {
            let d = (b - s).rem_euclid(360.0);
            assert!(d.min(360.0 - d) < 1e-2, "{set:?} -> {back:?}");
        }
    }
    // Positive pitch raises the nose: the forward axis (+Y at heading 0) gains height.
    let [x, y, z, w] = rotation_of_euler(30.0, 0.0, 0.0);
    assert!(2.0 * (y * z + w * x) > 0.49);
}

#[test]
fn add_vehicle_streams_in_reads_back_and_removes() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0; last-known position seeded to the spawn at join
    let spawn = s.api().spawn_point().pos;

    let (id, sends) = s.api().add_vehicle(vehicle_at(spawn)).expect("valid vehicle");
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(matches!(
        sends[0].packet,
        Outbound::VehicleSync {
            vehicle_id,
            active: true,
            model: 411,
            heading,
            colors: [3, 126],
            ..
        } if vehicle_id == id.0 && heading == 90.0
    ));

    let view = s.api().vehicle(id).expect("readback");
    assert_eq!(view.model, 411);
    assert_eq!(view.pos, spawn);
    assert_eq!(view.colors, [3, 126]);
    assert_eq!(view.scope, WorldScope::default());

    let sends = s.api().remove_vehicle(id).expect("existing vehicle");
    assert!(matches!(
        sends[0].packet,
        Outbound::VehicleSync { vehicle_id, active: false, .. } if vehicle_id == id.0
    ));
    assert_eq!(s.api().vehicle(id), None);
    assert_eq!(s.api().remove_vehicle(id), Err(ApiError::VehicleNotFound(id)));
}

#[test]
fn add_vehicle_rejects_bad_model_position_and_heading() {
    let mut s = session();
    let spawn = s.api().spawn_point().pos;
    let bad_model = VehicleSpec {
        model: 399,
        ..vehicle_at(spawn)
    };
    assert_eq!(
        s.api().add_vehicle(bad_model).map(|_| ()),
        Err(ApiError::InvalidVehicleModel(399))
    );
    let bad_model = VehicleSpec {
        model: 612,
        ..vehicle_at(spawn)
    };
    assert_eq!(
        s.api().add_vehicle(bad_model).map(|_| ()),
        Err(ApiError::InvalidVehicleModel(612))
    );
    let bad_pos = vehicle_at([f32::NAN, 0.0, 0.0]);
    assert_eq!(s.api().add_vehicle(bad_pos).map(|_| ()), Err(ApiError::InvalidPosition));
    let bad_heading = VehicleSpec {
        heading: f32::INFINITY,
        ..vehicle_at(spawn)
    };
    assert_eq!(
        s.api().add_vehicle(bad_heading).map(|_| ()),
        Err(ApiError::InvalidHeading)
    );
}

#[test]
fn add_vehicle_spawns_trailers_and_train_engines_but_no_carriage() {
    let mut s = session();
    let spawn = s.api().spawn_point().pos;
    for model in [435u16, 450, 584, 591, 606, 607, 608, 610, 611] {
        assert!(
            s.api()
                .add_vehicle(VehicleSpec {
                    model,
                    ..vehicle_at(spawn)
                })
                .is_ok(),
            "trailer {model}"
        );
    }
    for model in [449u16, 537, 538] {
        let (id, _) = s
            .api()
            .add_vehicle(VehicleSpec {
                model,
                ..vehicle_at(spawn)
            })
            .unwrap();
        assert!(s.api().vehicle(id).unwrap().train.is_some(), "engine {model}");
    }
    for model in [569u16, 570, 590] {
        let spec = VehicleSpec {
            model,
            ..vehicle_at(spawn)
        };
        assert_eq!(
            s.api().add_vehicle(spec).map(|_| ()),
            Err(ApiError::InvalidVehicleModel(model))
        );
    }
}

#[test]
fn a_train_takes_speed_direction_and_derail_from_the_gamemode() {
    let mut s = session();
    let spawn = s.api().spawn_point().pos;
    let (car, _) = s.api().add_vehicle(vehicle_at(spawn)).unwrap();
    let (train, _) = s
        .api()
        .add_vehicle(VehicleSpec {
            model: 538,
            clockwise: false,
            ..vehicle_at(spawn)
        })
        .unwrap();
    let view = |s: &mut Session| s.api().vehicle(train).unwrap().train.unwrap();
    assert_eq!(
        view(&mut s),
        TrainView {
            clockwise: false,
            derailed: false,
            speed_kmh: 0.0
        }
    );
    assert_eq!(s.api().vehicle(car).unwrap().train, None);

    assert_eq!(s.api().set_train_speed(car, 50.0), Err(ApiError::VehicleNotTrain(car)));
    assert_eq!(
        s.api().set_train_direction(car, true),
        Err(ApiError::VehicleNotTrain(car))
    );
    assert_eq!(
        s.api().set_train_derailed(car, true),
        Err(ApiError::VehicleNotTrain(car))
    );
    for bad in [f32::NAN, TRAIN_MAX_SPEED_KMH + 1.0, -TRAIN_MAX_SPEED_KMH - 1.0] {
        assert!(matches!(
            s.api().set_train_speed(train, bad),
            Err(ApiError::InvalidTrainSpeed(_))
        ));
    }

    // The speed crosses in km/h where it faces; facing against the track it is negative along it.
    let sends = s.api().set_train_speed(train, 90.0).unwrap();
    assert_eq!(view(&mut s).speed_kmh, 90.0);
    assert!(
        sends.iter().all(|send| matches!(
            send.packet,
            Outbound::TrainState {
                speed: Some(v),
                ..
            } if v == -0.5
        )),
        "every copy is told the speed along the track"
    );
    // Turned round it keeps its way along the track: now it backs.
    s.api().set_train_direction(train, true).unwrap();
    assert_eq!(view(&mut s).speed_kmh, -90.0);

    s.api().set_train_derailed(train, true).unwrap();
    assert!(view(&mut s).derailed);
    assert_eq!(view(&mut s).speed_kmh, 0.0);
    assert_eq!(
        s.api().set_train_speed(train, 10.0),
        Err(ApiError::TrainDerailed(train))
    );
    s.api().set_train_derailed(train, false).unwrap();
    assert!(!view(&mut s).derailed);

    // A new life starts on its rails at rest, facing as it spawned.
    s.api().set_train_derailed(train, true).unwrap();
    s.api().respawn_vehicle(train).unwrap();
    assert_eq!(
        view(&mut s),
        TrainView {
            clockwise: false,
            derailed: false,
            speed_kmh: 0.0
        }
    );
}

#[test]
fn put_player_in_vehicle_moves_between_vehicles_and_validates() {
    use crate::protocol::{OCCUPANCY_EXIT, OCCUPANCY_WARP};
    let mut s = session();
    connect(&mut s, addr(1)); // id 0, at the spawn
    let sp = s.api().spawn_point();
    s.api().spawn_player(PlayerId(0), sp, 9, 1).expect("arm spawn");
    s.handle(Inbound::RequestSpawn, addr(1)); // seats need a spawned, alive player
    let spawn = sp.pos;
    let (a, _) = s.api().add_vehicle(vehicle_at(spawn)).expect("vehicle a");
    let (b, _) = s.api().add_vehicle(vehicle_at(spawn)).expect("vehicle b");

    let sends = s.api().put_player_in_vehicle(PlayerId(0), a, 0).expect("put driver");
    assert!(matches!(
        sends[0].packet,
        Outbound::VehicleOccupancy {
            kind: OCCUPANCY_WARP,
            seat: 0,
            ..
        }
    ));
    assert_eq!(s.api().player_vehicle(PlayerId(0)), Some((a, 0)));
    assert_eq!(s.api().vehicle_occupant(a, 0), Some(PlayerId(0)));

    // Moving to another vehicle frees the first seat (exit) before the warp into the second.
    let sends = s.api().put_player_in_vehicle(PlayerId(0), b, 1).expect("put passenger");
    let kinds: Vec<u8> = sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::VehicleOccupancy { kind, .. } => Some(kind),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, vec![OCCUPANCY_EXIT, OCCUPANCY_WARP]);
    assert_eq!(s.api().vehicle_occupant(a, 0), None);
    assert_eq!(s.api().player_vehicle(PlayerId(0)), Some((b, 1)));

    assert_eq!(
        s.api().put_player_in_vehicle(PlayerId(0), a, 2).map(|_| ()),
        Err(ApiError::InvalidVehicleSeat(2))
    );
    assert_eq!(
        s.api().put_player_in_vehicle(PlayerId(9), a, 0).map(|_| ()),
        Err(ApiError::PlayerNotFound(PlayerId(9)))
    );
    assert_eq!(
        s.api().put_player_in_vehicle(PlayerId(0), VehicleId(99), 0).map(|_| ()),
        Err(ApiError::VehicleNotFound(VehicleId(99)))
    );

    assert!(s.api().remove_player_from_vehicle(PlayerId(0)).is_ok());
    assert_eq!(
        s.api().remove_player_from_vehicle(PlayerId(0)).map(|_| ()),
        Err(ApiError::PlayerNotInVehicle(PlayerId(0)))
    );
}

#[test]
fn vehicle_streaming_respects_distance_and_world_scope() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0 at the spawn
    let spawn = s.api().spawn_point().pos;

    // Out of stream distance: created, but not shown to the player.
    let far = [spawn[0] + 1000.0, spawn[1], spawn[2]];
    let (_, sends) = s.api().add_vehicle(vehicle_at(far)).expect("valid vehicle");
    assert!(sends.is_empty());

    // In range but in another virtual world: hidden until the player moves into that world.
    let scope = WorldScope {
        virtual_world: 3,
        interior: 0,
    };
    let (vw_id, sends) = s
        .api()
        .add_vehicle_scoped(vehicle_at(spawn), scope)
        .expect("valid vehicle");
    assert!(sends.is_empty());
    let sends = s.api().set_virtual_world(PlayerId(0), 3).expect("known player");
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::VehicleSync { vehicle_id, active: true, .. } if vehicle_id == vw_id.0
    )));

    // Back to the main world: the scoped vehicle streams out again.
    let sends = s.api().set_virtual_world(PlayerId(0), 0).expect("known player");
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::VehicleSync { vehicle_id, active: false, .. } if vehicle_id == vw_id.0
    )));
}
