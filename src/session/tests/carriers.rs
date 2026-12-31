use super::*;
use crate::objects::rotate;
use crate::protocol::{Carrier, CarrierKind};
use crate::train_tracks;

// What the watcher at `to` gets of player 0's frame: where it stands and the carrier it names.
fn relayed(sends: &[Send], to: SocketAddr) -> Option<([f32; 3], Option<Carrier>)> {
    sends.iter().find_map(|snd| match snd.packet {
        Outbound::RemotePlayerSync { frame, .. } if snd.to.contains(&to) => Some((frame.pos, frame.carrier)),
        _ => None,
    })
}

fn on(kind: CarrierKind, id: u32, offset: [f32; 3]) -> Option<Carrier> {
    Some(Carrier { kind, id, offset })
}

fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= by)
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

const ROOF: [f32; 3] = [0.5, -1.0, 1.2];

// Player 1 drives an Infernus along +x at `speed` m/s from x = 100 while player 0 stands on its roof and names it or
// not; each step player 1's frame of the vehicle comes first. Returns the last relay of player 0's frame to player 1.
fn ride(s: &mut Session, speed: f32, steps: u32, names: bool) -> Option<([f32; 3], Option<Carrier>)> {
    let vid = infernus_at(s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(vid), 0)
        .expect("driver");
    let start = s.now();
    let mut last = None;
    for seq in 1..=steps {
        s.advance(Duration::from_millis(20));
        let x = 100.0 + speed * s.now().duration_since(start).as_secs_f32();
        let mut st = driving_state([x, 100.0, 20.0]);
        st.move_speed = [speed / STEPS_PER_SECOND, 0.0, 0.0];
        vehicle_frame_seq(s, addr(2), vid, seq, st);
        let spot = add(st.pos, rotate(st.rot, ROOF));
        // The owner's copy of the vehicle is a little behind the server's.
        let claim = add(spot, [-0.4, 0.0, 0.0]);
        let carrier = if names {
            on(CarrierKind::Vehicle { carriage: 0 }, vid, ROOF)
        } else {
            None
        };
        let sends = send_frame(
            s,
            addr(1),
            seq,
            Frame {
                carrier,
                ..frame_at(claim)
            },
        );
        last = relayed(&sends, addr(2)).or(last);
    }
    last
}

#[test]
fn a_body_on_a_vehicle_it_names_rides_at_its_speed_and_stands_on_its_spot() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let (pos, carrier) = ride(&mut s, 30.0, 60, true).expect("relayed");
    assert!(suspicions(&mut s).is_empty());
    assert_eq!(
        carrier,
        on(CarrierKind::Vehicle { carriage: 0 }, carrier.unwrap().id, ROOF)
    );
    // Where the server's vehicle puts the roof spot, not the owner's claim behind it.
    let vehicle = s.api().vehicle(VehicleId(carrier.unwrap().id)).expect("vehicle");
    let spot = add(vehicle.pos, rotate(driving_state(vehicle.pos).rot, ROOF));
    assert!(near(pos, spot, 0.01), "{pos:?} {spot:?}");
    assert_eq!(s.api().player_carrier(PlayerId(0)).map(|_| ()), Some(()));
}

#[test]
fn a_body_riding_without_naming_its_carrier_is_held_to_its_own_speed() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let (_, carrier) = ride(&mut s, 30.0, 150, false).expect("relayed");
    assert_eq!(carrier, None);
    assert_eq!(suspicions(&mut s), vec![(0, "speed")]);
}

#[test]
fn a_carrier_unknown_too_far_or_off_the_frames_position_is_refused() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    // Standing at heading 0: its axes are the world's. Player 1 holds the wheel.
    let vid = infernus_at(&mut s, ORIGIN);
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(vid), 0)
        .expect("driver");
    s.tick();
    let roof = add(ORIGIN, ROOF);
    let vehicle = CarrierKind::Vehicle { carriage: 0 };
    for (seq, carrier, claim, why) in [
        (1, on(vehicle, vid + 100, ROOF), roof, "no such vehicle"),
        (
            2,
            on(vehicle, vid, [0.0, 0.0, 5.5]),
            add(ORIGIN, [0.0, 0.0, 5.5]),
            "above the Infernus past its reach and a body's height",
        ),
        (
            3,
            on(vehicle, vid, ROOF),
            add(roof, [5.0, 0.0, 0.0]),
            "the frame is elsewhere",
        ),
        (
            4,
            on(CarrierKind::Vehicle { carriage: 1 }, vid, ROOF),
            roof,
            "a car has no carriages",
        ),
    ] {
        s.advance(Duration::from_millis(50));
        let sends = send_frame(
            &mut s,
            addr(1),
            seq,
            Frame {
                carrier,
                ..frame_at(claim)
            },
        );
        let (_, relayed_carrier) = relayed(&sends, addr(2)).expect("the frame stands");
        assert_eq!(relayed_carrier, None, "{why}");
        assert_eq!(s.api().player_carrier(PlayerId(0)), None, "{why}");
    }
    s.advance(Duration::from_millis(50));
    let sends = send_frame(
        &mut s,
        addr(1),
        5,
        Frame {
            carrier: on(vehicle, vid, ROOF),
            ..frame_at(roof)
        },
    );
    assert_eq!(
        relayed(&sends, addr(2)).expect("relayed").1,
        on(vehicle, vid, ROOF),
        "the roof itself"
    );
}

#[test]
fn a_carrier_in_another_world_is_refused() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    s.api().set_virtual_world(PlayerId(0), 7).expect("world");
    s.api().set_virtual_world(PlayerId(1), 7).expect("world");
    s.tick();
    let carrier = on(CarrierKind::Vehicle { carriage: 0 }, vid, ROOF);
    let sends = send_frame(
        &mut s,
        addr(1),
        1,
        Frame {
            carrier,
            ..frame_at(add(ORIGIN, ROOF))
        },
    );
    assert_eq!(relayed(&sends, addr(2)).expect("relayed").1, None);
}

#[test]
fn a_body_on_a_carriage_stands_where_the_track_lays_it() {
    // A freight train at Unity Station, its first flatcar under the players.
    let (track, meters) = (3, 2961.667);
    let car = train_tracks::carriage_at(track, meters, 537, 1, true, true).expect("a flatcar");
    let (mut s, _, _) = strict_pair(car.pos);
    let train = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 537,
            pos: car.pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("train")
        .0
        .0;
    s.api()
        .set_train_position(VehicleId(train), meters, Some(track))
        .expect("on its track");
    s.tick();
    // On the flatcar's deck, a step to its right: the flatcar faces -x here, so its right is +y.
    let offset = [1.0, 2.0, 0.5];
    let spot = [car.pos[0] - 2.0, car.pos[1] + 1.0, car.pos[2] + 0.5];
    let carrier = on(CarrierKind::Vehicle { carriage: 1 }, train, offset);
    let sends = send_frame(
        &mut s,
        addr(1),
        1,
        Frame {
            carrier,
            ..frame_at(add(spot, [0.3, 0.0, 0.0]))
        },
    );
    let (pos, relayed_carrier) = relayed(&sends, addr(2)).expect("relayed");
    assert_eq!(relayed_carrier, carrier);
    assert!(near(pos, spot, 0.01), "{pos:?} {spot:?}");
    // A carriage past the train's is no carrier.
    let past = on(CarrierKind::Vehicle { carriage: 3 }, train, offset);
    s.advance(Duration::from_millis(50));
    let sends = send_frame(
        &mut s,
        addr(1),
        2,
        Frame {
            carrier: past,
            ..frame_at(spot)
        },
    );
    assert_eq!(
        relayed(&sends, addr(2)).expect("relayed").1,
        None,
        "the third flatcar is 37 m away"
    );
}

#[test]
fn a_body_on_a_carriage_rides_the_train_at_its_speed() {
    // A freight train at Unity Station driven by player 1 at 25 m/s, player 0 on its first flatcar.
    let (track, meters) = (3, 2961.667);
    let car = train_tracks::carriage_at(track, meters, 537, 1, true, true).expect("a flatcar");
    let (mut s, _, _) = strict_pair(car.pos);
    // Its driver's frames put it on its track.
    let train = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 537,
            pos: train_tracks::engine_at(track, meters).expect("on the track"),
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("train")
        .0
        .0;
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(train), 0)
        .expect("driver");
    s.tick();
    let speed = 25.0;
    let offset = [0.0, 0.0, 1.0];
    let carrier = on(CarrierKind::Vehicle { carriage: 1 }, train, offset);
    let start = s.now();
    let mut last = None;
    // A frame each 40 ms: a driver's frames come no faster than its client's pace.
    for seq in 1..=75u32 {
        s.advance(Duration::from_millis(40));
        let distance = meters + speed * s.now().duration_since(start).as_secs_f32();
        let engine = train_tracks::engine_at(track, distance).expect("on the track");
        let ahead = train_tracks::engine_at(track, distance + 1.0).expect("on the track");
        let mut st = driving_state(engine);
        st.move_speed = [0, 1, 2].map(|k| (ahead[k] - engine[k]) * speed / STEPS_PER_SECOND);
        (st.rail, st.rail_speed, st.track) = (distance, speed / STEPS_PER_SECOND, track);
        vehicle_frame_seq(&mut s, addr(2), train, seq, st);
        let car = train_tracks::carriage_at(track, distance, 537, 1, true, true).expect("a flatcar");
        let spot = add(car.pos, offset);
        // The owner's copy of the train is a little behind the server's.
        let claim = add(spot, car.forward.map(|f| -0.5 * f));
        let sends = send_frame(
            &mut s,
            addr(1),
            seq,
            Frame {
                carrier,
                ..frame_at(claim)
            },
        );
        if let Some((pos, relayed_carrier)) = relayed(&sends, addr(2)) {
            assert_eq!(relayed_carrier, carrier, "frame {seq}");
            last = Some((pos, spot));
        }
        if seq % 12 == 0 {
            s.tick();
        }
    }
    assert!(suspicions(&mut s).is_empty());
    let (pos, spot) = last.expect("relayed");
    assert!(near(pos, spot, 0.05), "{pos:?} {spot:?}");
}

// A floor plate at `pos` that slides 60 m along +x in 4 s from when it is added.
fn sliding_plate(s: &mut Session, pos: [f32; 3]) -> crate::sdk::ObjectId {
    let plate = crate::sdk::ObjectParams {
        model: 3095,
        pos,
        rot: [0.0; 3],
        stream_distance: 300.0,
        parent: None,
        viewer: None,
        scope: crate::sdk::WorldScope::default(),
        scale: 1.0,
        collision: true,
    };
    let (id, _) = s.api().add_object(plate).expect("plate");
    s.tick();
    s.api()
        .move_object(id, add(pos, [60.0, 0.0, 0.0]), None, 4000)
        .expect("move");
    id
}

#[test]
fn a_moving_object_carries_the_body_that_names_it() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    // A floor plate under the players.
    let id = sliding_plate(&mut s, [100.0, 100.0, 18.5]);
    let start = s.now();
    let offset = [0.0, 0.0, 1.5];
    let mut last = None;
    for seq in 1..=220u32 {
        s.advance(Duration::from_millis(20));
        let x = 100.0 + 15.0 * s.now().duration_since(start).as_secs_f32().min(4.0);
        let carrier = on(CarrierKind::Object, id.0, offset);
        let sends = send_frame(
            &mut s,
            addr(1),
            seq,
            Frame {
                carrier,
                ..frame_at([x - 0.3, 100.0, 20.0])
            },
        );
        last = relayed(&sends, addr(2)).or(last);
        if seq % 25 == 0 {
            s.tick();
        }
    }
    assert!(suspicions(&mut s).is_empty());
    let (pos, carrier) = last.expect("relayed");
    assert_eq!(carrier, on(CarrierKind::Object, id.0, offset));
    assert!(near(pos, [160.0, 100.0, 20.0], 0.01), "{pos:?}");
}

#[test]
fn a_jump_off_a_moving_carrier_keeps_its_speed_for_a_while() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let speed = 20.0;
    ride(&mut s, speed, 25, true).expect("riding");
    let from = s.api().player(PlayerId(0)).expect("player").pos;
    let start = s.now();
    // Off the roof, flying on at the vehicle's speed: a jump keeps it for a moment, then the feet hold it.
    let mut flagged_at = None;
    for seq in 26..=400u32 {
        s.advance(Duration::from_millis(20));
        let secs = s.now().duration_since(start).as_secs_f32();
        send_frame(
            &mut s,
            addr(1),
            seq,
            frame_at([from[0] + speed * secs, from[1], from[2]]),
        );
        if !suspicions(&mut s).is_empty() {
            flagged_at = Some(secs);
            break;
        }
    }
    let flagged_at = flagged_at.expect("the carrier's speed fades out");
    assert!(flagged_at > 1.0, "flagged at {flagged_at} s");
}

#[test]
fn an_object_carries_a_body_whose_copy_lags_past_the_end_of_its_movement() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let id = sliding_plate(&mut s, [100.0, 100.0, 18.5]);
    let start = s.now();
    let offset = [0.0, 0.0, 1.5];
    let carrier = on(CarrierKind::Object, id.0, offset);
    for seq in 1..=250u32 {
        s.advance(Duration::from_millis(20));
        // The owner's copy of the plate runs 0.3 s behind the server's, so it still moves once the server's stopped.
        let secs = s.now().duration_since(start).as_secs_f32();
        let x = 100.0 + 15.0 * (secs - 0.3).clamp(0.0, 4.0);
        let sends = send_frame(
            &mut s,
            addr(1),
            seq,
            Frame {
                carrier,
                ..frame_at([x, 100.0, 20.0])
            },
        );
        if let Some((_, relayed_carrier)) = relayed(&sends, addr(2)) {
            assert_eq!(relayed_carrier, carrier, "at {secs} s");
        }
        if seq % 25 == 0 {
            s.tick();
        }
    }
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_carrier_out_of_reach_of_the_body_is_refused_and_lends_no_speed() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    // Shown to the player, but 30 m off: no body gets onto it in one frame.
    let id = sliding_plate(&mut s, [130.0, 100.0, 18.5]);
    let start = s.now();
    for seq in 1..=50u32 {
        s.advance(Duration::from_millis(20));
        let secs = s.now().duration_since(start).as_secs_f32();
        let sends = send_frame(
            &mut s,
            addr(1),
            seq,
            Frame {
                carrier: on(CarrierKind::Object, id.0, [0.0, 0.0, 1.5]),
                ..frame_at([130.0 + 15.0 * secs, 100.0, 20.0])
            },
        );
        assert_eq!(relayed(&sends, addr(2)).expect("relayed").1, None, "frame {seq}");
        assert_eq!(s.api().player_carrier(PlayerId(0)), None);
    }
    // Held on foot: the burst and a second at a run, none of the plate's speed toward it.
    let held = s.api().player(PlayerId(0)).expect("player").pos;
    assert!(held[0] < 100.0 + 15.0 + 10.0, "{held:?}");
    // Running on at the plate's speed from where the server held it: the refused claim lent it nothing.
    let from = held;
    let start = s.now();
    let mut claim = from;
    for seq in 51..=100u32 {
        s.advance(Duration::from_millis(20));
        let secs = s.now().duration_since(start).as_secs_f32();
        claim = [from[0] + 15.0 * secs, from[1], from[2]];
        send_frame(&mut s, addr(1), seq, frame_at(claim));
    }
    let held = s.api().player(PlayerId(0)).expect("player").pos;
    assert!(held[0] < claim[0] - 1.0, "{held:?} {claim:?}");
}

#[test]
fn a_vehicle_the_player_moves_itself_carries_no_one() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let vid = infernus_at(&mut s, ORIGIN);
    // Player 1 goes away: player 0 alone syncs the empty vehicle and would set the speed it rides at.
    s.api()
        .teleport(PlayerId(1), [2000.0, 2000.0, 20.0], 0.0, 0)
        .expect("teleport");
    s.tick();
    let roof = add(ORIGIN, ROOF);
    let carrier = on(CarrierKind::Vehicle { carriage: 0 }, vid, ROOF);
    s.advance(Duration::from_millis(50));
    send_frame(
        &mut s,
        addr(1),
        1,
        Frame {
            carrier,
            ..frame_at(roof)
        },
    );
    assert_eq!(s.api().player_carrier(PlayerId(0)), None);
    // With a driver at its wheel the same claim stands.
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(vid), 0)
        .expect("driver");
    s.tick();
    s.advance(Duration::from_millis(50));
    send_frame(
        &mut s,
        addr(1),
        2,
        Frame {
            carrier,
            ..frame_at(roof)
        },
    );
    assert!(s.api().player_carrier(PlayerId(0)).is_some());
}

#[test]
fn a_train_its_syncer_rides_carries_it_only_on_its_rails() {
    let (track, meters) = (3, 2961.667);
    let engine = train_tracks::engine_at(track, meters).expect("a track the game has");
    let (mut s, _, _) = strict_pair(engine);
    let train = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 538,
            pos: engine,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("train")
        .0
        .0;
    s.api()
        .set_train_position(VehicleId(train), meters, Some(track))
        .expect("on its track");
    // Player 1 goes away: player 0 alone syncs the empty train.
    s.api()
        .teleport(PlayerId(1), [2000.0, 2000.0, 20.0], 0.0, 0)
        .expect("teleport");
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(train)), Some(PlayerId(0)));
    let offset = [0.0, 0.0, 2.0];
    let carrier = on(CarrierKind::Vehicle { carriage: 0 }, train, offset);
    let roof = |s: &mut Session| add(s.api().vehicle(VehicleId(train)).expect("train").pos, offset);
    s.advance(Duration::from_millis(50));
    let spot = roof(&mut s);
    send_frame(
        &mut s,
        addr(1),
        1,
        Frame {
            carrier,
            ..frame_at(spot)
        },
    );
    assert!(
        s.api().player_carrier(PlayerId(0)).is_some(),
        "on its rails the train moves along its track whoever syncs it"
    );

    // Off its rails its syncer's frames take it anywhere, so it carries the syncer no more.
    s.api().set_train_derailed(VehicleId(train), true).expect("derailed");
    s.tick();
    s.advance(Duration::from_millis(50));
    let spot = roof(&mut s);
    send_frame(
        &mut s,
        addr(1),
        2,
        Frame {
            carrier,
            ..frame_at(spot)
        },
    );
    assert_eq!(s.api().player_carrier(PlayerId(0)), None);
}

#[test]
fn a_teleport_another_world_or_a_freeze_ends_the_carrier_at_once() {
    for how in ["teleport", "world", "freeze"] {
        let (mut s, _, _) = strict_pair(ORIGIN);
        ride(&mut s, 20.0, 25, true).expect("riding");
        assert!(s.api().player_carrier(PlayerId(0)).is_some());
        match how {
            "world" => {
                s.api().set_virtual_world(PlayerId(0), 7).expect("world");
            }
            "freeze" => {
                s.api().set_frozen(PlayerId(0), true).expect("freeze");
            }
            _ => {
                s.api()
                    .teleport(PlayerId(0), [300.0, 300.0, 20.0], 0.0, 0)
                    .expect("teleport");
            }
        }
        assert_eq!(s.api().player_carrier(PlayerId(0)), None, "{how}");
    }
}

#[test]
fn a_fast_object_carries_a_body_through_a_slow_world() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    set_speed(&mut s, 0.1);
    // 60 m in 1 s of real time: 600 m a game second.
    let id = sliding_plate(&mut s, [100.0, 100.0, 18.5]);
    s.api().move_object(id, [160.0, 100.0, 18.5], None, 1000).expect("move");
    let start = s.now();
    let mut off = 0.0_f32;
    for seq in 1..=60u32 {
        s.advance(Duration::from_millis(20));
        let x = 100.0 + 60.0 * s.now().duration_since(start).as_secs_f32().min(1.0);
        // The plate ran on for a second after it carried the body, which jumped off at its end.
        let carrier = (seq <= 50)
            .then(|| on(CarrierKind::Object, id.0, [0.0, 0.0, 1.5]))
            .flatten();
        let pos = [x + (seq.saturating_sub(50) as f32) * 1.2, 100.0, 20.0];
        send_frame(
            &mut s,
            addr(1),
            seq,
            Frame {
                carrier,
                ..frame_at(pos)
            },
        );
        let at = s.api().player(PlayerId(0)).unwrap().pos;
        off = (0..3).map(|k| (at[k] - pos[k]).abs()).fold(off, f32::max);
        if seq % 10 == 0 {
            s.tick();
        }
    }
    assert!(off < 5.0, "{off}");
    assert!(suspicions(&mut s).is_empty());
}
