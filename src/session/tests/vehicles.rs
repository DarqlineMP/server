use super::shots::dist;
use super::*;
use crate::sdk::{NitroMode, VehicleDamage};

// --- vehicle weapons ------------------------------------------------------------------------------------

#[test]
fn an_rc_tigers_minigun_fires_for_its_remote_driver_only() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    let vid = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 564,
            pos: test_frame().pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    assert!(
        s.handle(vshot(1, vid, &[GUN_RAY]), addr(1)).is_empty(),
        "nobody drives it yet"
    );
    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(vid))
        .expect("hand the RC over");
    assert!(
        s.handle(vshot(1, vid, &[GUN_RAY]), addr(1)).is_empty(),
        "its fire key blows it up while its detonation is on"
    );
    s.api()
        .set_vehicle_rc_detonation(VehicleId(vid), false)
        .expect("detonation off");
    assert!(
        s.handle(vshot(1, vid, &[GUN_RAY]), addr(2)).is_empty(),
        "another player's volley"
    );
    let sends = s.handle(vshot(2, vid, &[GUN_RAY]), addr(1));
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(2)]);
    s.handle(report(1, 0, gen_of(atk), 2, 38), addr(2));
    let damages = drain!(s, Damage);
    assert_eq!(damages.len(), 1, "the minigun hit is the remote driver's");
    assert_eq!((damages[0].attacker, damages[0].weapon), (Some(PlayerId(0)), 38));

    s.api().remove_remote_vehicle(PlayerId(0)).expect("let go");
    s.advance(vehicle_shot_gap(564));
    assert!(
        s.handle(vshot(3, vid, &[GUN_RAY]), addr(1)).is_empty(),
        "no volley once let go"
    );
}

#[test]
fn a_hunter_volley_relays_to_observers_and_its_hits_credit_the_pilot() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    let vid = armed_vehicle(&mut s, 425);
    let sends = s.handle(vshot(1, vid, &[GUN_RAY]), addr(1));
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(2)], "relayed to the observer, not the shooter");
    match sends[0].packet {
        Outbound::RemoteVehicleShot {
            id,
            player_token,
            order,
            vehicle_id,
            count,
            rays,
            ..
        } => {
            assert_eq!(
                (id, player_token, order, vehicle_id, count),
                (0, gen_of(atk), 1, vid, 1)
            );
            assert_eq!(rays[0], GUN_RAY);
        }
        ref other => panic!("expected RemoteVehicleShot, got {other:?}"),
    }
    // Later volleys do not push the first one out of the correlation: a hit names any recent ray.
    for order in 2..=3 {
        s.advance(vehicle_shot_gap(425));
        assert_eq!(s.handle(vshot(order, vid, &[GUN_RAY]), addr(1)).len(), 1);
    }
    s.handle(report(1, 0, gen_of(atk), 1, 38), addr(2));
    let damages = drain!(s, Damage);
    assert_eq!(damages.len(), 1, "the minigun hit of volley 1 is credited");
    assert_eq!((damages[0].attacker, damages[0].weapon), (Some(PlayerId(0)), 38));
    // Not the M4: the Hunter's guns fire the minigun.
    s.handle(report(2, 0, gen_of(atk), 2, 31), addr(2));
    assert!(drain!(s, Damage).is_empty());
}

#[test]
fn a_rustler_volley_carries_both_guns_and_each_ray_takes_its_order() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    let vid = armed_vehicle(&mut s, 476);
    assert!(
        s.handle(vshot(1, vid, &[GUN_RAY]), addr(1)).is_empty(),
        "one gun of a pair"
    );
    assert_eq!(s.handle(vshot(1, vid, &[GUN_RAY, SIDE_GUN_RAY]), addr(1)).len(), 1);
    s.handle(report(1, 0, gen_of(atk), 2, 31), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1, "the second gun's ray is order 2");
    // The next volley starts past both orders.
    s.advance(vehicle_shot_gap(476));
    assert!(s.handle(vshot(2, vid, &[GUN_RAY, SIDE_GUN_RAY]), addr(1)).is_empty());
    assert_eq!(s.handle(vshot(3, vid, &[GUN_RAY, SIDE_GUN_RAY]), addr(1)).len(), 1);
}

#[test]
fn a_vehicle_shot_needs_the_driver_of_an_armed_intact_vehicle_and_plausible_rays() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let car = armed_vehicle(&mut s, 411);
    assert!(
        s.handle(vshot(1, car, &[GUN_RAY]), addr(1)).is_empty(),
        "a car has no guns"
    );
    let hunter = armed_vehicle(&mut s, 425);
    assert!(
        s.handle(vshot(1, hunter, &[GUN_RAY]), addr(2)).is_empty(),
        "not the driver"
    );
    assert!(
        s.handle(vshot(1, 9999, &[GUN_RAY]), addr(1)).is_empty(),
        "no such vehicle"
    );
    assert!(
        s.handle(vshot(1, hunter, &[GUN_RAY]), addr(9)).is_empty(),
        "another address"
    );
    let far = ([101.0, 2.0, 3.0], [140.0, 2.0, 3.0]);
    assert!(
        s.handle(vshot(1, hunter, &[far]), addr(1)).is_empty(),
        "origin away from the vehicle"
    );
    let long = ([1.0, 2.0, 3.0], [400.0, 2.0, 3.0]);
    assert!(
        s.handle(vshot(1, hunter, &[long]), addr(1)).is_empty(),
        "beyond the weapon's range"
    );
    assert_eq!(s.handle(vshot(5, hunter, &[GUN_RAY]), addr(1)).len(), 1);
    s.advance(vehicle_shot_gap(425));
    assert!(
        s.handle(vshot(5, hunter, &[GUN_RAY]), addr(1)).is_empty(),
        "a repeated order"
    );
    assert_eq!(s.handle(vshot(6, hunter, &[GUN_RAY]), addr(1)).len(), 1);
    assert!(
        s.handle(vshot(7, hunter, &[GUN_RAY]), addr(1)).is_empty(),
        "faster than the guns"
    );
    // A dead pilot fires nothing.
    s.advance(vehicle_shot_gap(425));
    kill(&mut s, addr(1));
    assert!(s.handle(vshot(8, hunter, &[GUN_RAY]), addr(1)).is_empty());
}

#[test]
fn a_wrecked_vehicle_fires_nothing() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let vid = armed_vehicle(&mut s, 425);
    die(&mut s, addr(1), 1, vid, 0, crate::protocol::VEHICLE_DEATH_DROWNED);
    assert!(s.api().vehicle(VehicleId(vid)).unwrap().wrecked);
    assert!(s.handle(vshot(1, vid, &[GUN_RAY]), addr(1)).is_empty());
}

#[test]
fn a_rhino_shell_credits_its_blast_but_not_as_a_bullet() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    assert!(!area_report(&mut s, gen_of(atk), 1, WEAPON_EXPLOSION), "no shot yet");
    let vid = armed_vehicle(&mut s, 432);
    assert_eq!(s.handle(vshot(1, vid, &[GUN_RAY]), addr(1)).len(), 1);
    assert!(area_report(&mut s, gen_of(atk), 2, WEAPON_EXPLOSION));
    assert_eq!(drain!(s, Damage)[0].weapon, WEAPON_EXPLOSION);
    // The shell is no bullet: nothing correlates as a hitscan hit.
    s.handle(report(3, 0, gen_of(atk), 1, 38), addr(2));
    assert!(drain!(s, Damage).is_empty());
    // The cannon reloads for longer than a gun.
    assert!(s.handle(vshot(2, vid, &[GUN_RAY]), addr(1)).is_empty());
}

#[test]
fn a_rhino_shell_credits_only_victims_near_its_aim_ray() {
    let mut s = session();
    let atk = join(&mut s, addr(1)).token;
    join(&mut s, addr(2));
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(1),
    );
    // The victim stands 114 ahead of the tank, past the blast reach of its muzzle.
    s.handle(
        Inbound::PlayerSync {
            seq: 0,
            frame: Frame {
                pos: [115.0, 2.0, 3.0],
                ..test_frame()
            },
        },
        addr(2),
    );
    let vid = armed_vehicle(&mut s, 432);
    let behind = ([1.0, 2.0, 3.0], [-89.0, 2.0, 3.0]);
    assert_eq!(s.handle(vshot(1, vid, &[behind]), addr(1)).len(), 1);
    assert!(
        !area_report(&mut s, gen_of(atk), 1, WEAPON_EXPLOSION),
        "a shell fired away from the victim"
    );
    s.advance(vehicle_shot_gap(432));
    let ahead = ([1.0, 2.0, 3.0], [91.0, 2.0, 3.0]);
    assert_eq!(s.handle(vshot(2, vid, &[ahead]), addr(1)).len(), 1);
    assert!(
        area_report(&mut s, gen_of(atk), 2, WEAPON_EXPLOSION),
        "within the blast of the ray's end"
    );
}

#[test]
fn a_predator_hit_names_one_exact_ray_once() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    let vid = armed_vehicle(&mut s, 430);
    assert_eq!(s.handle(vshot(1, vid, &[GUN_RAY, SIDE_GUN_RAY]), addr(1)).len(), 1);
    s.handle(report(1, 0, gen_of(atk), 0, 52), addr(2));
    assert!(drain!(s, Damage).is_empty(), "order 0 names no ray");
    s.handle(report(2, 0, gen_of(atk), 1, 52), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
    s.handle(report(3, 0, gen_of(atk), 1, 52), addr(2));
    assert!(drain!(s, Damage).is_empty(), "a ray credits once");
    s.handle(report(4, 0, gen_of(atk), 2, 52), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1, "the second gun's ray");
    s.handle(report(5, 0, gen_of(atk), 1, 52), addr(2));
    assert!(drain!(s, Damage).is_empty(), "the first ray, again after the second");
}

#[test]
fn a_victim_credits_each_shot_once_and_a_bounded_number_in_the_window() {
    let mut s = session();
    join(&mut s, addr(1));
    let mut seq = 0;
    let mut credit = |s: &mut Session, order| {
        seq += 1;
        s.credit_shot(&addr(1), seq, (7, 9, order))
    };
    for order in 1..=64 {
        assert!(credit(&mut s, order), "shot {order}");
    }
    assert!(!credit(&mut s, 1), "a credited shot, again");
    assert!(!credit(&mut s, 65), "past the bound within the window");
    s.advance(Duration::from_millis(510));
    assert!(credit(&mut s, 65), "the window passed");
}

#[test]
fn a_turret_and_a_water_cannon_reach_others_only_from_their_models() {
    let mut s = session();
    join(&mut s, addr(1));
    let _tok_b = join(&mut s, addr(2)).token;
    let pos = s.api().spawn_point().pos;
    let mut st = driving_state(pos);
    st.turret_yaw = 1.5;
    st.turret_pitch = 0.25;
    st.flags = crate::protocol::VEHICLE_FLAG_WATER_CANNON;
    let relayed = |sends: Vec<Send>| match sends.first().map(|sd| sd.packet.clone()) {
        Some(Outbound::RemoteVehicleFrame { state, .. }) => state,
        other => panic!("expected RemoteVehicleFrame, got {other:?}"),
    };
    let car = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, car, 0);
    let got = relayed(vehicle_frame(&mut s, addr(1), car, st));
    assert_eq!((got.turret_yaw, got.turret_pitch, got.flags), (0.0, 0.0, 0));
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: car,
        },
        addr(1),
    );
    let truck = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: vehicle_models::FIRETRUCK,
            pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    enter(&mut s, addr(1), 3, truck, 0);
    let got = relayed(vehicle_frame(&mut s, addr(1), truck, st));
    assert_eq!((got.turret_yaw, got.turret_pitch), (1.5, 0.25));
    assert_eq!(got.flags, crate::protocol::VEHICLE_FLAG_WATER_CANNON);
    // A turret past its range drops the frame whole.
    st.turret_pitch = 2.0;
    assert!(vehicle_frame(&mut s, addr(1), truck, st).is_empty());
}

#[test]
fn a_moving_part_reaches_others_only_as_far_as_its_model_moves_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let _tok_b = join(&mut s, addr(2)).token;
    let pos = s.api().spawn_point().pos;
    let mut st = driving_state(pos);
    // (model, sent, relayed): the boom of the tow truck and tractor goes to 20000, the Hydra's nozzle to 5000, the
    // Dumper's, Packer's, Dozer's, Forklift's and Andromada's part to 2500; a car and any other aircraft have none.
    let cases = [
        (525u16, 20000u16, 20000u16),
        (531, 15000, 15000),
        (520, 5000, 5000),
        (520, 5001, 5000),
        (406, 2500, 2500),
        (443, 2501, 2500),
        (486, 15000, 2500),
        (530, 2500, 2500),
        (592, 15000, 2500),
        (411, 15000, 0),
        (425, 5000, 0),
    ];
    for (event_id, (model, sent, want)) in cases.into_iter().enumerate() {
        let vid = vehicle_of(&mut s, model, pos);
        // A part with collision starts near its top, so the model bounds it here and not its speed.
        s.put_vehicle_part(vid, 2400);
        let event_id = 2 * event_id as u32 + 1;
        enter(&mut s, addr(1), event_id, vid, 0);
        st.part = sent;
        assert_eq!(
            relayed_part(&vehicle_frame(&mut s, addr(1), vid, st)),
            Some(want),
            "model {model}, sent {sent}"
        );
        s.handle(
            Inbound::VehicleExit {
                event_id: event_id + 1,
                vehicle_id: vid,
            },
            addr(1),
        );
    }
    // Past the furthest part of any model the frame is dropped whole.
    st.part = 20001;
    let vid = vehicle_of(&mut s, 525, pos);
    enter(&mut s, addr(1), 2 * cases.len() as u32 + 1, vid, 0);
    assert!(vehicle_frame(&mut s, addr(1), vid, st).is_empty());
}

// The part a frame relays, None when the frame was dropped.
fn relayed_part(sends: &[Send]) -> Option<u16> {
    sends.iter().find_map(|sd| match sd.packet {
        Outbound::RemoteVehicleFrame { state, .. } => Some(state.part),
        _ => None,
    })
}

#[test]
fn a_part_with_collision_moves_no_faster_than_the_game_moves_it() {
    let mut s = session();
    let tok_a = join(&mut s, addr(1)).token;
    let tok_b = join(&mut s, addr(2)).token;
    let pos = s.api().spawn_point().pos;
    let packer = vehicle_of(&mut s, 443, pos);
    enter(&mut s, addr(1), 1, packer, 0);
    let mut st = driving_state(pos);
    let mut send = |s: &mut Session, vid: u32, part: u16| {
        st.part = part;
        relayed_part(&vehicle_frame(s, addr(1), vid, st)).expect("relayed")
    };
    // A jump goes half a second of the game's pace (500 a second), then only as far as the time since allows.
    assert_eq!(send(&mut s, packer, 2500), 250);
    assert_eq!(send(&mut s, packer, 2500), 250, "no time passed");
    s.advance(Duration::from_millis(200));
    let later = send(&mut s, packer, 2500);
    assert_eq!(later, 350);
    // Flipping back is bounded the same way, the allowance capped at half a second however long it saved up.
    s.advance(Duration::from_secs(10));
    let back = send(&mut s, packer, 0);
    assert_eq!(back, later - 250);
    assert_eq!(
        s.api().vehicle_part(VehicleId(packer)),
        back,
        "the server keeps what it relayed"
    );

    // A part moved at the game's pace passes as sent, a frame every 33 ms.
    let mut part = back;
    for _ in 0..30 {
        s.advance(Duration::from_millis(33));
        part += 16;
        assert_eq!(send(&mut s, packer, part), part);
    }

    // A part held back by a burst catches up with later frames, after its pilot left too: the syncer's frames carry
    // it on toward where the pilot put it.
    let held = send(&mut s, packer, 2500);
    assert!(held < 2500);
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: packer,
        },
        addr(1),
    );
    let (_, a) = match s.api().vehicle_syncer(VehicleId(packer)).map(|p| p.0) {
        Some(0) => (tok_a, addr(1)),
        Some(1) => (tok_b, addr(2)),
        other => panic!("syncer {other:?}"),
    };
    s.advance(Duration::from_secs(10));
    let mut parked = driving_state(pos);
    parked.part = 0;
    assert_eq!(
        relayed_part(&vehicle_frame(&mut s, a, packer, parked)),
        Some((held + 250).min(2500))
    );

    // The Forklift lowers its fork at twice the pace it raises it.
    let forklift = vehicle_of(&mut s, 530, pos);
    enter(&mut s, addr(1), 3, forklift, 0);
    assert_eq!(send(&mut s, forklift, 2500), 250, "up at 500 a second");
    s.put_vehicle_part(forklift, 2500);
    s.advance(Duration::from_secs(10));
    assert_eq!(send(&mut s, forklift, 0), 2000, "down at 1000 a second");
}

#[test]
fn only_the_pilot_moves_a_part_and_every_new_show_carries_it() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, drives
    join(&mut s, addr(2)); // id 1, watches from beyond the syncer distance
    let pos = s.api().spawn_point().pos;
    let (near, watch, gone) = (
        offset_from_spawn(&mut s, 10.0),
        offset_from_spawn(&mut s, 150.0),
        offset_from_spawn(&mut s, 400.0),
    );
    sync_pos(&mut s, 2, addr(2), watch);
    let packer = vehicle_of(&mut s, 443, pos);
    let tow_truck = vehicle_of(&mut s, 525, near);
    s.tick();
    enter(&mut s, addr(1), 1, packer, 0);
    let mut st = driving_state(pos);
    st.part = 250;
    assert_eq!(relayed_part(&vehicle_frame(&mut s, addr(1), packer, st)), Some(250));
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: packer,
        },
        addr(1),
    );
    // Nobody at the wheel moves it: the syncer's frame carries the server's part, whatever its copy shows.
    assert_eq!(s.api().vehicle_syncer(VehicleId(packer)), Some(PlayerId(0)));
    st.part = 0;
    s.advance(crate::roster::PACED_FRAME_INTERVAL); // the watcher is far
    assert_eq!(relayed_part(&vehicle_frame(&mut s, addr(1), packer, st)), Some(250));
    assert_eq!(s.api().vehicle_part(VehicleId(packer)), 250);
    // A boom also moves on a hitch made on the syncer's copy.
    assert_eq!(s.api().vehicle_syncer(VehicleId(tow_truck)), Some(PlayerId(0)));
    let mut boom = driving_state(near);
    boom.part = 10000;
    assert_eq!(
        relayed_part(&vehicle_frame(&mut s, addr(1), tow_truck, boom)),
        Some(10000)
    );

    let shown_part = |sends: &[Send]| {
        sends.iter().find_map(|sd| match sd.packet {
            Outbound::VehicleSync {
                vehicle_id,
                active: true,
                part,
                ..
            } if vehicle_id == packer => Some(part),
            _ => None,
        })
    };
    // Back in the world scope, or back in range, the show carries the part.
    s.api().set_virtual_world(PlayerId(1), 1).expect("away");
    let back = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    assert_eq!(shown_part(&back), Some(250));
    sync_pos(&mut s, 3, addr(2), gone);
    s.tick();
    sync_pos(&mut s, 4, addr(2), watch);
    assert_eq!(shown_part(&s.tick()), Some(250));
    // A late joiner too; a respawn starts the part over.
    let late = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(3)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(3),
    );
    assert_eq!(shown_part(&late), Some(250));
    let respawn = s.api().respawn_vehicle(VehicleId(packer)).expect("respawn");
    assert_eq!(shown_part(&respawn), Some(0));
    assert_eq!(s.api().vehicle_part(VehicleId(packer)), 0);
}

// Whether the server took a frame of `a` for vehicle `v`: its relay serial moved, whoever it reaches.
fn accepted(s: &mut Session, a: SocketAddr, v: u32, state: VehicleState) -> bool {
    let before = s.api().vehicle_relay_seq(VehicleId(v));
    vehicle_frame(s, a, v, state);
    s.api().vehicle_relay_seq(VehicleId(v)) != before
}

#[test]
fn vehicle_frames_past_the_rate_a_client_sends_them_are_dropped() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2)); // watches from beyond the syncer distance
    let watch = offset_from_spawn(&mut s, 150.0);
    sync_pos(&mut s, 2, addr(2), watch);
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let st = driving_state(s.api().spawn_point().pos);
    let flood = |s: &mut Session| (0..40).filter(|_| accepted(s, addr(1), vid, st)).count();
    // A driver: half a second of its 31 a second at once.
    let driven = flood(&mut s);
    assert!((15..=16).contains(&driven), "got {driven}");
    s.advance(Duration::from_secs(1));
    assert!(flood(&mut s) >= 15, "the allowance comes back with time");
    // A syncer of the empty vehicle: half a second of its 10.5 a second.
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: vid,
        },
        addr(1),
    );
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(0)));
    s.advance(Duration::from_secs(1));
    let synced = flood(&mut s);
    assert!((5..=6).contains(&synced), "got {synced}");
}

#[test]
fn a_syncer_of_many_vehicles_shares_one_allowance_across_them() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2)); // watches from beyond the syncer distance
    let watch = offset_from_spawn(&mut s, 150.0);
    sync_pos(&mut s, 2, addr(2), watch);
    let driven = infernus_at_spawn(&mut s);
    let parked: Vec<u32> = (0..20).map(|_| infernus_at_spawn(&mut s)).collect();
    s.tick();
    enter(&mut s, addr(1), 1, driven, 0);
    assert!(
        parked
            .iter()
            .all(|&v| s.api().vehicle_syncer(VehicleId(v)).map(|p| p.0) == Some(0))
    );
    let st = driving_state(s.api().spawn_point().pos);
    let sent = |s: &mut Session, v: u32| accepted(s, addr(1), v, st);
    // What a client sends: its car every 33 ms, eight of the vehicles it syncs every 100 ms, the eight taking turns.
    for tick in 0..30 {
        s.advance(Duration::from_millis(100));
        assert!((0..3).all(|_| sent(&mut s, driven)), "the driven car at tick {tick}");
        for i in 0..8 {
            let v = parked[(tick * 8 + i) % parked.len()];
            assert!(sent(&mut s, v), "vehicle {v} at tick {tick}");
        }
    }
    // Five frames of each of twenty vehicles, all within each vehicle's own allowance: the connection lets through
    // half a second of its 115 a second.
    s.advance(Duration::from_secs(1));
    let flood = parked
        .iter()
        .flat_map(|&v| std::iter::repeat_n(v, 5))
        .filter(|&v| sent(&mut s, v))
        .count();
    assert!((57..=58).contains(&flood), "got {flood}");
    assert!(!sent(&mut s, driven), "the driven car shares the drained allowance");
    s.advance(Duration::from_secs(1));
    assert!(sent(&mut s, driven), "the allowance comes back with time");
}

#[test]
fn a_grenade_explosion_credits_the_thrower_with_the_grenade() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 16, 5);
    assert!(!area_report(&mut s, gen_of(atk), 1, 51), "no throw yet -> no cause");
    s.handle(throw(1, 0.5), addr(1));
    assert!(!area_report(&mut s, gen_of(atk), 2, 37), "a grenade starts no fire");
    assert!(area_report(&mut s, gen_of(atk), 3, 51));
    let damages = drain!(s, Damage);
    assert_eq!(damages.len(), 1);
    assert_eq!(damages[0].attacker, Some(PlayerId(0)));
    assert_eq!(damages[0].weapon, 16, "the cause's weapon, not the explosion class");
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 51,
            anim_group: 0,
            anim: 0,
        },
        addr(2),
    );
    let deaths = drain!(s, Death);
    assert_eq!(deaths.len(), 1);
    assert_eq!(deaths[0].killer, Some(PlayerId(0)));
    assert_eq!(deaths[0].weapon, 16);
}

#[test]
fn an_area_report_is_bound_to_its_cause_window_reach_and_class() {
    let mut s = session();
    let (atk, _) = area_pair(&mut s, 35, 5);
    s.handle(launch(1, 19, [1.0, 2.0, 3.0]), addr(1));
    assert!(
        !area_report(&mut s, gen_of(atk) + 1, 2, 51),
        "another generation of the attacker"
    );
    assert!(
        !{
            s.handle(report(3, 0, gen_of(atk), 7, 51), addr(2));
            s.last_damage_seq(&addr(2)) == 3
        },
        "area damage carries no shot order"
    );
    assert!(area_report(&mut s, gen_of(atk), 4, 51));
    assert_eq!(drain!(s, Damage)[0].weapon, 19);

    let victim_at = |s: &mut Session, seq: u32, pos: [f32; 3]| {
        let mut f = test_frame();
        f.pos = pos;
        s.handle(Inbound::PlayerSync { seq, frame: f }, addr(2));
    };
    victim_at(&mut s, 2, [500.0, 0.0, 0.0]);
    assert!(
        !area_report(&mut s, gen_of(atk), 5, 51),
        "the victim is beyond the rocket's reach"
    );
    victim_at(&mut s, 3, [1.0, 2.0, 3.0]);
    s.advance(Duration::from_secs(5));
    assert!(
        !area_report(&mut s, gen_of(atk), 6, 51),
        "the rocket's window has passed"
    );
    assert!(area_report(&mut s, gen_of(atk), 7, 37), "the fire it started burns on");
    assert_eq!(drain!(s, Damage)[0].weapon, 19);
}

#[test]
fn a_satchel_explosion_needs_the_detonation() {
    let mut s = session();
    let (tok, _) = area_pair(&mut s, 39, 5);
    s.handle(throw_satchel(1), addr(1));
    assert!(
        !area_report(&mut s, gen_of(tok), 1, 51),
        "a lying satchel explodes only on detonation"
    );
    detonate(&mut s, 2, addr(1), true);
    assert!(area_report(&mut s, gen_of(tok), 2, 51));
    assert_eq!(drain!(s, Damage)[0].weapon, 39);
}

// --- vehicle occupancy authority -----------------------------------------------

#[test]
fn vehicle_frame_not_newer_than_the_last_accepted_is_dropped() {
    let mut s = session();
    join(&mut s, addr(1));
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    let mut newer = s.api().spawn_point().pos;
    newer[0] += 10.0;
    let mut older = s.api().spawn_point().pos;
    older[0] += 5.0;
    vehicle_frame_seq(&mut s, addr(1), vid, 2, driving_state(newer));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, newer);
    // A datagram from before, reordered behind it, and a duplicate: neither relayed nor applied.
    assert!(vehicle_frame_seq(&mut s, addr(1), vid, 1, driving_state(older)).is_empty());
    assert!(vehicle_frame_seq(&mut s, addr(1), vid, 2, driving_state(older)).is_empty());
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().pos,
        newer,
        "the server state is not rolled back"
    );
    vehicle_frame_seq(&mut s, addr(1), vid, 3, driving_state(older));
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().pos,
        older,
        "a newer frame still counts"
    );
    // The fields past the driving outputs are bounded too.
    let mut wild = driving_state(newer);
    wild.yaw = 1e6;
    assert!(vehicle_frame_seq(&mut s, addr(1), vid, 4, wild).is_empty());
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, older);
}

#[test]
fn vehicle_frames_of_different_vehicles_do_not_shadow_each_other() {
    let mut s = session();
    join(&mut s, addr(1));
    let first = infernus_at_spawn(&mut s);
    let second = infernus_at_spawn(&mut s);
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(first)), Some(PlayerId(0)));
    assert_eq!(s.api().vehicle_syncer(VehicleId(second)), Some(PlayerId(0)));
    let mut pos = s.api().spawn_point().pos;
    pos[0] += 7.0;
    // One counter numbers both: the second vehicle's frame overtakes the first one's on the way.
    vehicle_frame_seq(&mut s, addr(1), second, 11, driving_state(pos));
    vehicle_frame_seq(&mut s, addr(1), first, 10, driving_state(pos));
    assert_eq!(s.api().vehicle(VehicleId(second)).unwrap().pos, pos);
    assert_eq!(
        s.api().vehicle(VehicleId(first)).unwrap().pos,
        pos,
        "nothing newer was accepted for this vehicle"
    );
}

#[test]
fn vehicle_frame_delayed_from_an_earlier_control_period_is_dropped() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    let exit = |s: &mut Session, a: SocketAddr, event_id: u32| {
        s.handle(
            Inbound::VehicleExit {
                event_id,
                vehicle_id: vid,
            },
            a,
        );
    };
    let base = s.api().spawn_point().pos;
    let at = |dx: f32| [base[0] + dx, base[1], base[2]];
    enter(&mut s, addr(1), 1, vid, 0);
    vehicle_frame_seq(&mut s, addr(1), vid, 10, driving_state(at(1.0)));
    exit(&mut s, addr(1), 2);
    enter(&mut s, addr(2), 1, vid, 0);
    vehicle_frame_seq(&mut s, addr(2), vid, 50, driving_state(at(2.0)));
    exit(&mut s, addr(2), 2);
    enter(&mut s, addr(1), 3, vid, 0);
    assert_eq!(s.api().vehicle_occupant(VehicleId(vid), 0).map(|p| p.0), Some(0));
    // A frame A sent before seq 10, delayed past B's period, does not roll back what B left.
    vehicle_frame_seq(&mut s, addr(1), vid, 9, driving_state(at(3.0)));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, at(2.0));
    vehicle_frame_seq(&mut s, addr(1), vid, 11, driving_state(at(4.0)));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, at(4.0));
}

#[test]
fn relayed_vehicle_frames_keep_one_order_across_controllers() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    join(&mut s, addr(3)); // id 2, watches
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    let pos = s.api().spawn_point().pos;
    let relayed_seq = |sends: &[Send]| {
        sends.iter().find_map(|s| match s.packet {
            Outbound::RemoteVehicleFrame { seq, .. } if s.to.contains(&addr(3)) => Some(seq),
            _ => None,
        })
    };
    enter(&mut s, addr(1), 1, vid, 0);
    let first = relayed_seq(&vehicle_frame_seq(&mut s, addr(1), vid, 100, driving_state(pos)));
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: vid,
        },
        addr(1),
    );
    enter(&mut s, addr(2), 1, vid, 0);
    // B's own counter is far behind A's, the relay order is not.
    let second = relayed_seq(&vehicle_frame_seq(&mut s, addr(2), vid, 5, driving_state(pos)));
    let (first, second) = (first.expect("relayed"), second.expect("relayed"));
    assert_eq!(second, first.wrapping_add(1));
}

#[test]
fn vehicle_show_carries_the_relay_serial_it_was_built_at() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, watches
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    let pos = s.api().spawn_point().pos;
    vehicle_frame_seq(&mut s, addr(1), vid, 1, driving_state(pos));
    vehicle_frame_seq(&mut s, addr(1), vid, 2, driving_state(pos));
    // The respawn show is as new as the second relay, so a relay up to it is older than the show; a new life does
    // not restart the serial.
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    let shown = sends.iter().find_map(|send| match send.packet {
        Outbound::VehicleSync {
            vehicle_id,
            active: true,
            relay_seq,
            ..
        } if vehicle_id == vid && send.to.contains(&addr(2)) => Some(relay_seq),
        _ => None,
    });
    assert_eq!(shown, Some(2));
}

#[test]
fn a_show_tells_a_moved_vehicle_from_one_at_its_spawn_point() {
    // What a newcomer at the spawn point is sent while it spawns.
    fn arrive(s: &mut Session, a: SocketAddr, id: u32) -> Vec<Send> {
        let mut sends = s.client_hello(
            &crate::session::Hello {
                version: PROTOCOL_VERSION,
                name: nm_at(a),
                binding: crate::test_support::TEST_BINDING,
                password_proof: [0; 32],
                credential: crate::protocol::HelloCredential::NONE,
            },
            a,
        );
        let sp = s.api().spawn_point();
        s.api()
            .spawn_player(PlayerId(id), sp, skin_for(id as usize), variant_for(id as usize))
            .expect("arm");
        sends.extend(s.handle(Inbound::RequestSpawn, a));
        sends.extend(s.tick());
        sends
    }
    let mut s = session();
    let vid = infernus_at_spawn(&mut s);
    let moved = |sends: &[Send], to: SocketAddr| {
        sends.iter().find_map(|send| match send.packet {
            Outbound::VehicleSync {
                vehicle_id,
                active: true,
                moved,
                ..
            } if vehicle_id == vid && send.to.contains(&to) => Some(moved),
            _ => None,
        })
    };
    let sends = arrive(&mut s, addr(1), 0);
    assert_eq!(
        moved(&sends, addr(1)),
        Some(false),
        "a new vehicle stands at its spawn point"
    );
    enter(&mut s, addr(1), 1, vid, 0);
    let pos = s.api().spawn_point().pos;
    vehicle_frame_seq(&mut s, addr(1), vid, 1, driving_state(pos));
    let sends = arrive(&mut s, addr(2), 1);
    assert_eq!(
        moved(&sends, addr(2)),
        Some(true),
        "a driven vehicle is shown at its origin"
    );
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert_eq!(
        moved(&sends, addr(2)),
        Some(false),
        "a respawn puts it back at its spawn point"
    );
    s.api()
        .set_vehicle_position(VehicleId(vid), [pos[0], pos[1], pos[2] + 1.0])
        .expect("move");
    let sends = arrive(&mut s, addr(3), 2);
    assert_eq!(moved(&sends, addr(3)), Some(true), "a gamemode move places its origin");
}

#[test]
fn vehicle_frame_seq_wraps_around() {
    let mut s = session();
    join(&mut s, addr(1));
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    let base = s.api().spawn_point().pos;
    for (step, seq) in [u32::MAX - 1, u32::MAX, 0, 1].into_iter().enumerate() {
        let mut pos = base;
        pos[0] += step as f32 + 1.0;
        vehicle_frame_seq(&mut s, addr(1), vid, seq, driving_state(pos));
        assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, pos, "seq {seq} is newer");
    }
    // A frame from before the wrap is older than every one after it.
    assert!(vehicle_frame_seq(&mut s, addr(1), vid, u32::MAX, driving_state(base)).is_empty());
    assert_ne!(s.api().vehicle(VehicleId(vid)).unwrap().pos, base);
}

#[test]
fn vehicle_enter_needs_the_vehicle_in_the_players_world_now() {
    use crate::protocol::OCCUPANCY_DENY;
    let mut s = session();
    join(&mut s, addr(1));
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)));
    // The stream-out of the world change finds no room, so the streamed set lags behind it.
    s.api().set_virtual_world(PlayerId(0), 7).expect("known id");
    s.keep_vehicle_streamed(0, vid);
    s.saturate_reliable_tx(0);
    let got = occupancy(&enter(&mut s, addr(1), 1, vid, 0));
    assert_eq!(got, vec![(addr(1), 0, 0, OCCUPANCY_DENY)]);
    assert_eq!(s.api().vehicle_occupant(VehicleId(vid), 0).map(|p| p.0), None);
}

#[test]
fn vehicle_occupancy_reaches_an_observer_whose_queue_is_full() {
    use crate::protocol::OCCUPANCY_ENTER;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    assert!(s.api().is_vehicle_streamed(PlayerId(1), VehicleId(vid)));
    // Nothing repeats an occupancy change, so it rides over the droppable cap.
    s.saturate_reliable_tx(1);
    let got = occupancy(&enter(&mut s, addr(1), 1, vid, 0));
    assert!(got.contains(&(addr(2), 0, 0, OCCUPANCY_ENTER)), "got {got:?}");
}

#[test]
fn vehicle_enter_is_validated_and_broadcast_to_streamed_players() {
    use crate::protocol::{OCCUPANCY_DENY, OCCUPANCY_ENTER};
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);

    // A takes the driver seat: both A (its confirm) and B (the observer) get the enter.
    let mut got = occupancy(&enter(&mut s, addr(1), 1, vid, 0));
    got.sort_by_key(|o| o.0.port());
    assert_eq!(
        got,
        vec![(addr(1), 0, 0, OCCUPANCY_ENTER), (addr(2), 0, 0, OCCUPANCY_ENTER)]
    );
    assert_eq!(
        s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)),
        Some((vid, 0))
    );
    let changes = drain!(s, VehicleChange);
    assert_eq!(changes.len(), 1);
    assert!(changes[0].entered && changes[0].seat == 0);

    // With jacking off, B asks for the taken driver seat, then for a seat the Infernus does not have: both denied to
    // B only.
    s.api().set_vehicle_jacking(false);
    assert_eq!(
        occupancy(&enter(&mut s, addr(2), 1, vid, 0)),
        vec![(addr(2), 1, 0, OCCUPANCY_DENY)]
    );
    assert_eq!(
        occupancy(&enter(&mut s, addr(2), 2, vid, 2)),
        vec![(addr(2), 1, 2, OCCUPANCY_DENY)]
    );
    // The passenger seat is free.
    assert_eq!(occupancy(&enter(&mut s, addr(2), 3, vid, 1)).len(), 2);
    // A, already seated, cannot take another seat.
    assert_eq!(
        occupancy(&enter(&mut s, addr(1), 2, vid, 1)),
        vec![(addr(1), 0, 1, OCCUPANCY_DENY)]
    );
    // A vehicle the player is not streamed is denied too.
    let far = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos: [5000.0, 0.0, 0.0],
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    s.handle(
        Inbound::VehicleExit {
            event_id: 3,
            vehicle_id: vid,
        },
        addr(1),
    );
    assert_eq!(
        occupancy(&enter(&mut s, addr(1), 4, far, 0)),
        vec![(addr(1), 0, 0, OCCUPANCY_DENY)]
    );
}

// --- driver sync ----------------------------------------------------------------

// The (recipient, clockwise, derailed, speed) of every TrainState in `sends`.
fn train_states(sends: &[Send]) -> Vec<(SocketAddr, bool, bool, Option<f32>)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::TrainState {
                clockwise,
                derailed,
                speed,
                ..
            } => Some((s.to[0], clockwise, derailed, speed)),
            _ => None,
        })
        .collect()
}

// The relayed state in `sends`.
fn relayed_state(sends: &[Send]) -> VehicleState {
    sends
        .iter()
        .find_map(|s| match s.packet {
            Outbound::RemoteVehicleFrame { state, .. } => Some(state),
            _ => None,
        })
        .expect("a relayed frame")
}

#[test]
fn a_train_derails_from_its_drivers_frame_only_at_speed() {
    use crate::protocol::VEHICLE_FLAG_DERAILED;
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    let _tok_b = join(&mut s, addr(2)).token; // id 1, an observer
    let train = train_at_station(&mut s, 538, &[addr(1), addr(2)]);
    enter(&mut s, addr(1), 1, train, 0);
    let rail = |speed: f32, derailed: bool| {
        let mut st = on_rails(STATION_RAIL, 0);
        st.rail_speed = speed;
        st.flags = if derailed { VEHICLE_FLAG_DERAILED } else { 0 };
        st
    };
    let derailed = |s: &mut Session| s.api().vehicle(VehicleId(train)).unwrap().train.unwrap().derailed;

    // Too slow for the game to derail it: the report is dropped, the frame relayed on its rails.
    let sends = vehicle_frame(&mut s, addr(1), train, rail(0.5, true));
    assert!(train_states(&sends).is_empty());
    assert_eq!(relayed_state(&sends).flags & VEHICLE_FLAG_DERAILED, 0);
    assert_eq!(relayed_state(&sends).rail, STATION_RAIL);
    assert!(!derailed(&mut s));
    assert_eq!(
        s.api().vehicle(VehicleId(train)).unwrap().train.unwrap().speed_kmh,
        90.0
    );

    // A speed its driver only claims derails nothing either: the train has not moved.
    vehicle_frame(&mut s, addr(1), train, rail(1.2, false));
    let sends = vehicle_frame(&mut s, addr(1), train, rail(1.2, true));
    assert!(train_states(&sends).is_empty());
    assert!(!derailed(&mut s));

    // Fast enough: derailed, and everyone it is streamed to hears it, the driver too.
    speed_up(&mut s, train);
    vehicle_frame(&mut s, addr(1), train, rail(1.2, false));
    let sends = vehicle_frame(&mut s, addr(1), train, rail(1.2, true));
    let mut told = train_states(&sends);
    told.sort_by_key(|t| t.0);
    assert_eq!(told, vec![(addr(1), true, true, None), (addr(2), true, true, None)]);
    assert!(derailed(&mut s));
    assert_ne!(relayed_state(&sends).flags & VEHICLE_FLAG_DERAILED, 0);
    // A copy cannot put it back on its rails.
    let sends = vehicle_frame(&mut s, addr(1), train, rail(0.0, false));
    assert!(derailed(&mut s));
    assert_ne!(relayed_state(&sends).flags & VEHICLE_FLAG_DERAILED, 0);

    // The gamemode can; a derailed frame sent before the driver's copy took that does not derail it again.
    s.api().set_train_derailed(crate::sdk::VehicleId(train), false).unwrap();
    speed_up(&mut s, train);
    let sends = vehicle_frame(&mut s, addr(1), train, rail(1.2, true));
    assert!(train_states(&sends).is_empty());
    assert!(!derailed(&mut s));
    speed_up(&mut s, train);
    vehicle_frame(&mut s, addr(1), train, rail(1.2, false));
    vehicle_frame(&mut s, addr(1), train, rail(1.2, true));
    assert!(derailed(&mut s), "back on its rails, the copy derails it again");

    // Out of bounds: the frame is dropped whole.
    let mut fast = rail(crate::protocol::TRAIN_MAX_SPEED + 0.5, false);
    assert!(vehicle_frame(&mut s, addr(1), train, fast).is_empty());
    fast = rail(0.5, false);
    fast.track = 4;
    assert!(vehicle_frame(&mut s, addr(1), train, fast).is_empty());
    // On its rails, a train stands where its track puts it for its distance.
    s.api().set_train_derailed(VehicleId(train), false).unwrap();
    let mut elsewhere = rail(0.5, false);
    elsewhere.rail += 500.0;
    assert!(vehicle_frame(&mut s, addr(1), train, elsewhere).is_empty());
    elsewhere.track = 0;
    elsewhere.rail = STATION_RAIL;
    assert!(vehicle_frame(&mut s, addr(1), train, elsewhere).is_empty());
    assert!(!vehicle_frame(&mut s, addr(1), train, rail(0.5, false)).is_empty());
}

// The gamemode sets the train to a speed that derails it on a curve.
fn speed_up(s: &mut Session, train: u32) {
    s.api().set_train_speed(VehicleId(train), 216.0).expect("on its rails");
}

// A strict world where player 0 drives a train along the station's track for `secs` at `speed` m/s by its frames.
// Returns the train and the last frame, whose number is `secs * 10 + 1`.
fn driven_along_the_track(speed: f32, secs: u32) -> (Session, u32, VehicleState) {
    let (mut s, _, _) = strict_pair(station_at(STATION_RAIL));
    let train = train_at_station(&mut s, 538, &[addr(1), addr(2)]);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(train), 0)
        .expect("driver");
    let mut st = on_rails(STATION_RAIL, 0);
    st.pose_rev = s.api().vehicle_pose_rev(VehicleId(train)).expect("vehicle");
    let mut seq = 0;
    for i in 0..=secs * 10 {
        seq += 1;
        s.advance(Duration::from_millis(100));
        let distance = STATION_RAIL + speed * i as f32 * 0.1;
        (st.pos, st.rail) = (station_at(distance), distance);
        st.rail_speed = speed / 50.0;
        st.move_speed = [-speed / 50.0, 0.0, 0.0];
        vehicle_frame_seq(&mut s, addr(1), train, seq, st);
    }
    assert!(suspicions(&mut s).is_empty());
    (s, train, st)
}

// As `driven_along_the_track`, then its driver reports a derail. Returns the number of the last frame too.
fn driven_off_its_rails(speed: f32, secs: u32) -> (Session, u32, u32, VehicleState) {
    let (mut s, train, mut st) = driven_along_the_track(speed, secs);
    let seq = secs * 10 + 2;
    st.flags = crate::protocol::VEHICLE_FLAG_DERAILED;
    s.advance(Duration::from_millis(100));
    vehicle_frame_seq(&mut s, addr(1), train, seq, st);
    (s, train, seq, st)
}

#[test]
fn a_train_derails_at_the_speed_its_way_along_the_track_shows() {
    for (speed, derails) in [(60.0, true), (25.0, false), (0.0, false)] {
        let (mut s, train, _, mut st) = driven_off_its_rails(speed, 4);
        let on = |s: &mut Session| s.api().vehicle(VehicleId(train)).unwrap().train.unwrap().derailed;
        assert_eq!(on(&mut s), derails, "at {speed} m/s");
        // Whatever speed it claims now.
        st.rail_speed = crate::protocol::TRAIN_MAX_SPEED;
        s.advance(Duration::from_millis(100));
        vehicle_frame_seq(&mut s, addr(1), train, 1000, st);
        assert_eq!(on(&mut s), derails, "at {speed} m/s");
    }
}

#[test]
fn a_derailed_train_coasts_to_a_stop_whatever_its_driver_claims() {
    let (mut s, train, mut seq, mut st) = driven_off_its_rails(60.0, 4);
    let from = s.api().vehicle(VehicleId(train)).unwrap().pos;
    let pos = |s: &mut Session| s.api().vehicle(VehicleId(train)).unwrap().pos;
    let mut drive = |s: &mut Session, secs: u32, speed: f32| {
        for _ in 0..secs * 10 {
            seq += 1;
            s.advance(Duration::from_millis(100));
            st.pos[0] -= speed * 0.1;
            vehicle_frame_seq(s, addr(1), train, seq, st);
        }
    };
    // It slides on at the speed it had.
    drive(&mut s, 2, 60.0);
    assert!(suspicions(&mut s).is_empty(), "the game slides it so");
    assert!(dist(pos(&mut s), from) > 115.0);
    // A driver that goes on at that speed is held back, then left with a nudge.
    drive(&mut s, 60, 60.0);
    assert!(suspicions(&mut s).contains(&(0, "vehicle_speed")));
    let slid = dist(pos(&mut s), from);
    assert!(slid < 1500.0, "{slid}");
    let stopped = pos(&mut s);
    drive(&mut s, 10, 60.0);
    let crept = dist(pos(&mut s), stopped);
    assert!(crept < 60.0, "{crept}");
}

// The frame that takes a train off its rails is held to its coast already, whatever a pause before it saved up.
#[test]
fn the_frame_that_derails_a_train_carries_it_no_further_than_its_coast() {
    for off in [[-600.0, 0.0, 0.0], [0.0, 600.0, 0.0], [0.0, 0.0, 420.0]] {
        let (mut s, train, mut st) = driven_along_the_track(60.0, 4);
        let from = s.api().vehicle(VehicleId(train)).unwrap().pos;
        s.advance(Duration::from_secs(3));
        st.pos = [0, 1, 2].map(|i| from[i] + off[i]);
        st.flags = crate::protocol::VEHICLE_FLAG_DERAILED;
        vehicle_frame_seq(&mut s, addr(1), train, 1000, st);
        let v = s.api().vehicle(VehicleId(train)).unwrap();
        assert!(v.train.unwrap().derailed);
        let went = dist(v.pos, from);
        assert!(went < 260.0, "{went} toward {off:?}");
    }
}

// A run long over derails nothing, though no frame came since.
#[test]
fn a_train_that_went_fast_long_ago_does_not_derail() {
    let (mut s, train, mut st) = driven_along_the_track(60.0, 4);
    s.advance(Duration::from_secs(11));
    st.flags = crate::protocol::VEHICLE_FLAG_DERAILED;
    vehicle_frame_seq(&mut s, addr(1), train, 1000, st);
    assert!(!s.api().vehicle(VehicleId(train)).unwrap().train.unwrap().derailed);
}

// A wreck at the station pulled along at 60 m/s with another vehicle beside it for 10 s, how far it got.
fn wreck_beside(model: u16) -> f32 {
    let (mut s, train, mut seq, mut st) = driven_off_its_rails(0.0, 1);
    s.api().set_train_derailed(VehicleId(train), true).expect("derailed");
    let from = s.api().vehicle(VehicleId(train)).unwrap().pos;
    let beside = vehicle_of(&mut s, model, from);
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(beside), 0)
        .expect("driver");
    s.tick();
    for i in 1..=100 {
        s.advance(Duration::from_millis(100));
        let distance = STATION_RAIL + 6.0 * i as f32;
        let mut other = on_rails(distance, 0);
        (other.rail_speed, other.move_speed) = (1.2, [-1.2, 0.0, 0.0]);
        vehicle_frame_seq(&mut s, addr(2), beside, i, other);
        seq += 1;
        st.pos = station_at(distance);
        vehicle_frame_seq(&mut s, addr(1), train, seq, st);
    }
    dist(s.api().vehicle(VehicleId(train)).unwrap().pos, from)
}

#[test]
fn only_a_train_on_its_rails_shoves_a_derailed_one_along() {
    let shoved = wreck_beside(538);
    assert!(shoved > 500.0, "{shoved}");
    // The nudge, the burst, and what the slope the track goes down there gives it.
    let beside_a_car = wreck_beside(411);
    assert!(beside_a_car < 200.0, "{beside_a_car}");
}

#[test]
fn a_train_the_gamemode_derails_at_rest_goes_nowhere() {
    let (mut s, train, seq, mut st) = driven_off_its_rails(0.0, 1);
    s.api().set_train_derailed(VehicleId(train), true).expect("derailed");
    let from = s.api().vehicle(VehicleId(train)).unwrap().pos;
    for i in 1..=100 {
        s.advance(Duration::from_millis(100));
        st.pos[0] -= 20.0;
        vehicle_frame_seq(&mut s, addr(1), train, seq + i, st);
    }
    let went = dist(s.api().vehicle(VehicleId(train)).unwrap().pos, from);
    assert!(went < 100.0, "{went}");
    // Put back on its rails, it is bound by its track again.
    s.api()
        .set_train_derailed(VehicleId(train), false)
        .expect("on its rails");
    s.api()
        .set_train_position(VehicleId(train), STATION_RAIL, Some(STATION_TRACK))
        .expect("on its track");
    assert_eq!(s.api().vehicle(VehicleId(train)).unwrap().pos, station_at(STATION_RAIL));
}

#[test]
fn a_train_never_blows_up_or_drowns() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    let pos = s.api().spawn_point().pos;
    let (VehicleId(train), _) = s
        .api()
        .add_vehicle_scoped(
            crate::vehicles::VehicleSpec {
                model: 537,
                pos,
                heading: 0.0,
                colors: [1, 1],
                clockwise: true,
                variant: None,
                dirt: None,
                damage_proof: false,
            },
            WorldScope::default(),
        )
        .expect("valid vehicle");
    s.tick();
    enter(&mut s, addr(1), 1, train, 0);
    // Burning long enough for any other vehicle to blow up.
    let mut st = driving_state(pos);
    st.health = 200.0;
    vehicle_frame(&mut s, addr(1), train, st);
    s.advance(Duration::from_secs(10));
    for (event_id, cause) in [
        (2, crate::protocol::VEHICLE_DEATH_EXPLODED),
        (3, crate::protocol::VEHICLE_DEATH_DROWNED),
    ] {
        let sends = die(&mut s, addr(1), event_id, train, 0, cause);
        assert!(vehicle_deaths(&sends).is_empty());
    }
    assert!(!s.api().vehicle(VehicleId(train)).unwrap().wrecked);
}

#[test]
fn nobody_fires_from_a_train() {
    for model in [449, 537, 538] {
        for (weapon, seat) in [(29, 0), (24, 1), (29, 2)] {
            assert!(
                !crate::roster::seat_fires(weapon, seat, model),
                "model {model} seat {seat}"
            );
        }
    }
    assert!(crate::roster::seat_fires(24, 1, 411), "a car passenger still fires");

    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let (VehicleId(train), _) = s
        .api()
        .add_vehicle_scoped(
            crate::vehicles::VehicleSpec {
                model: 449,
                pos: test_frame().pos,
                heading: 0.0,
                colors: [1, 1],
                clockwise: true,
                variant: None,
                dirt: None,
                damage_proof: false,
            },
            WorldScope::default(),
        )
        .expect("valid vehicle");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(train), 1)
        .expect("seat the shooter");
    assert!(s.handle(shot(1, 24), addr(1)).is_empty());
}

#[test]
fn a_train_seats_its_carriages_along_its_length() {
    use crate::protocol::{OCCUPANCY_DENY, OCCUPANCY_ENTER};
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let base = test_frame().pos;
    let (VehicleId(train), _) = s
        .api()
        .add_vehicle_scoped(
            crate::vehicles::VehicleSpec {
                model: 538,
                pos: base,
                heading: 0.0,
                colors: [1, 1],
                clockwise: true,
                variant: None,
                dirt: None,
                damage_proof: false,
            },
            WorldScope::default(),
        )
        .expect("valid vehicle");
    // Player 0 by the last carriage, 60 m down the train; player 1 past the train's end.
    for (i, dy) in [60.0, 100.0].into_iter().enumerate() {
        let mut frame = test_frame();
        frame.pos[1] += dy;
        s.handle(Inbound::PlayerSync { seq: 1, frame }, addr(i as u16 + 1));
    }
    s.tick();
    // The engine's six seats and five per carriage: 0..=20.
    let got = occupancy(&enter(&mut s, addr(1), 1, train, 21));
    assert_eq!(got, vec![(addr(1), 0, 21, OCCUPANCY_DENY)]);
    // The reach is the requested seat's carriage's: the engine's seats and the first carriage's are too far.
    for (seq, seat) in [(2, 0), (3, 5), (4, 6)] {
        let got = occupancy(&enter(&mut s, addr(1), seq, train, seat));
        assert_eq!(
            got,
            vec![(addr(1), 0, seat, OCCUPANCY_DENY)],
            "seat {seat} from the last carriage"
        );
    }
    let got = occupancy(&enter(&mut s, addr(1), 5, train, 20));
    assert!(got.contains(&(addr(1), 0, 20, OCCUPANCY_ENTER)));
    let got = occupancy(&enter(&mut s, addr(2), 1, train, 19));
    assert_eq!(
        got,
        vec![(addr(2), 1, 19, OCCUPANCY_DENY)],
        "farther than the train reaches"
    );
}

#[test]
fn only_its_driver_derails_a_train() {
    use crate::protocol::VEHICLE_FLAG_DERAILED;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let train = train_at_station(&mut s, 538, &[addr(1), addr(2)]);
    let syncer = s
        .api()
        .vehicle_syncer(VehicleId(train))
        .map(|p| p.0)
        .expect("an empty train near players has a syncer");
    speed_up(&mut s, train);
    let rail = |speed: f32, derailed: bool| {
        let mut st = on_rails(STATION_RAIL, 0);
        st.rail_speed = speed;
        st.flags = if derailed { VEHICLE_FLAG_DERAILED } else { 0 };
        st
    };
    vehicle_frame(&mut s, addr(syncer as u16 + 1), train, rail(1.2, false));
    let sends = vehicle_frame(&mut s, addr(syncer as u16 + 1), train, rail(1.2, true));
    assert!(!sends.is_empty(), "the syncer's frame is relayed");
    assert!(train_states(&sends).is_empty());
    assert_eq!(relayed_state(&sends).flags & VEHICLE_FLAG_DERAILED, 0);
    assert!(
        !s.api().vehicle(VehicleId(train)).unwrap().train.unwrap().derailed,
        "the syncer of an empty train"
    );
    // Nor does its copy, off its rails, tell where on its track the train is.
    let mut off = rail(0.0, true);
    off.rail = STATION_RAIL + 300.0;
    vehicle_frame(&mut s, addr(syncer as u16 + 1), train, off);
    assert_eq!(
        s.api().vehicle(VehicleId(train)).unwrap().train.unwrap().position,
        Some(STATION_RAIL)
    );
}

#[test]
fn a_derail_the_server_refuses_frees_no_position_from_the_track() {
    use crate::protocol::VEHICLE_FLAG_DERAILED;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let train = train_at_station(&mut s, 538, &[addr(1), addr(2)]);
    let syncer = s
        .api()
        .vehicle_syncer(VehicleId(train))
        .map(|p| p.0)
        .expect("an empty train near players has a syncer");
    speed_up(&mut s, train);
    let lifted = |derailed: bool| {
        let mut st = on_rails(STATION_RAIL, 0);
        st.rail_speed = 1.2;
        st.flags = if derailed { VEHICLE_FLAG_DERAILED } else { 0 };
        st.pos[2] += 40.0;
        st
    };
    let pos = |s: &mut Session| s.api().vehicle(VehicleId(train)).unwrap().pos;
    vehicle_frame(&mut s, addr(syncer as u16 + 1), train, on_rails(STATION_RAIL, 0));
    let at = pos(&mut s);

    // The syncer of the empty train derails nothing, so its frame off the track is dropped like one without the bit.
    let sends = vehicle_frame(&mut s, addr(syncer as u16 + 1), train, lifted(true));
    assert!(sends.is_empty(), "the syncer's frame off the track is dropped");
    assert_eq!(pos(&mut s), at);

    // The driver of a train the gamemode keeps on its rails: the same.
    enter(&mut s, addr(1), 1, train, 0);
    s.api().set_train_derailable(VehicleId(train), false).unwrap();
    let mut fast = on_rails(STATION_RAIL, 0);
    fast.rail_speed = 1.2;
    vehicle_frame(&mut s, addr(1), train, fast);
    let sends = vehicle_frame(&mut s, addr(1), train, lifted(true));
    assert!(sends.is_empty(), "the driver's refused derail off the track is dropped");
    assert_eq!(pos(&mut s), at);
    assert!(!s.api().vehicle(VehicleId(train)).unwrap().train.unwrap().derailed);

    // On the track the refused derail is taken without its bit, and the train keeps its place there.
    let mut near = fast;
    near.flags = VEHICLE_FLAG_DERAILED;
    let relayed = relayed_states(&vehicle_frame(&mut s, addr(1), train, near));
    assert!(!relayed.is_empty(), "the frame on the track is taken");
    assert!(
        relayed.iter().all(|r| r.flags & VEHICLE_FLAG_DERAILED == 0),
        "{relayed:?}"
    );
    let view = s.api().vehicle(VehicleId(train)).unwrap().train.unwrap();
    assert!(!view.derailed);
    assert_eq!(view.track, Some(STATION_TRACK));

    // A derail slower than the game's is refused too, from the driver of a train that may derail.
    s.api().set_train_derailable(VehicleId(train), true).unwrap();
    s.api().set_train_speed(VehicleId(train), 90.0).unwrap();
    vehicle_frame(&mut s, addr(1), train, on_rails(STATION_RAIL, 0));
    let mut slow = lifted(true);
    slow.rail_speed = 0.5;
    let sends = vehicle_frame(&mut s, addr(1), train, slow);
    assert!(sends.is_empty(), "a slow derail off the track is dropped");
    assert_eq!(pos(&mut s), at);

    // A derail the server takes frees the train from its track at once.
    s.advance(Duration::from_secs(1)); // the driver's frame budget refills
    speed_up(&mut s, train);
    vehicle_frame(&mut s, addr(1), train, fast);
    vehicle_frame(&mut s, addr(1), train, lifted(true));
    let view = s.api().vehicle(VehicleId(train)).unwrap();
    assert!(view.train.unwrap().derailed);
    assert_eq!(view.pos, lifted(true).pos);
}

// Unity Station: a place on track 3 where the tests' trains stand.
const STATION_TRACK: u8 = 3;
const STATION_RAIL: f32 = 2961.67;

// Where the track puts a train's engine `distance` along the station's track.
fn station_at(distance: f32) -> [f32; 3] {
    crate::train_tracks::engine_at(STATION_TRACK, distance).expect("a track the game has")
}

// A train of `model` at the station, with the players at `players` beside it.
fn train_at_station(s: &mut Session, model: u16, players: &[SocketAddr]) -> u32 {
    let pos = station_at(STATION_RAIL);
    let train = vehicle_of(s, model, pos);
    for a in players {
        s.place_for_test(a, pos);
    }
    s.tick();
    train
}

// The (recipient, rail, track, pose_rev) of every place on its track a train is given in `sends`.
fn train_places(sends: &[Send]) -> Vec<(SocketAddr, f32, u8, u16)> {
    use crate::protocol::VEHICLE_TRANSFORM_RAIL;
    let mut places: Vec<_> = sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::VehicleTransform {
                flags,
                rail,
                track,
                pose_rev,
                ..
            } if flags == VEHICLE_TRANSFORM_RAIL => Some((s.to[0], rail, track, pose_rev)),
            _ => None,
        })
        .collect();
    places.sort_by_key(|p| p.0);
    places
}

// A train state on its rails `distance` along the station's track, where the track puts its engine, at rest, echoing
// transform revision `pose_rev`.
fn on_rails(distance: f32, pose_rev: u16) -> VehicleState {
    let mut st = driving_state(station_at(distance));
    (st.move_speed, st.turn_speed) = ([0.0; 3], [0.0; 3]);
    (st.rail, st.rail_speed, st.track) = (distance, 0.0, STATION_TRACK);
    st.pose_rev = pose_rev;
    st
}

#[test]
fn a_train_set_on_its_track_moves_there_and_waits_for_its_controller_there() {
    let (mut s, _, _) = strict_pair(station_at(STATION_RAIL));
    let train = vehicle_of(&mut s, 538, station_at(STATION_RAIL));
    s.tick();
    enter(&mut s, addr(1), 1, train, 0);
    let view = |s: &mut Session| s.api().vehicle(VehicleId(train)).unwrap();
    vehicle_frame(&mut s, addr(1), train, on_rails(STATION_RAIL, 0));
    let t = view(&mut s).train.unwrap();
    assert_eq!(
        (t.position, t.track),
        (Some(STATION_RAIL), Some(STATION_TRACK)),
        "as its driver reports it"
    );

    let sends = s.api().set_train_position(VehicleId(train), 3082.0, None).unwrap();
    assert_eq!(
        train_places(&sends),
        vec![(addr(1), 3082.0, STATION_TRACK, 1), (addr(2), 3082.0, STATION_TRACK, 1)],
        "every copy, its driver's too, on the track it is on"
    );
    // The server moves it, and its driver with it, to where the track puts it.
    let there = station_at(3082.0);
    assert_eq!(view(&mut s).pos, there);
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, there);

    // A frame sent before the driver's copy took the place would take the train back: it is dropped.
    assert!(vehicle_frame(&mut s, addr(1), train, on_rails(STATION_RAIL + 10.0, 0)).is_empty());
    // A copy that shows the train anywhere but there is held there, its place too, as a teleported body is.
    let sends = vehicle_frame(&mut s, addr(1), train, on_rails(6000.0, 1));
    assert_eq!((relayed_state(&sends).pos, relayed_state(&sends).rail), (there, 3082.0));
    assert_eq!(view(&mut s).train.unwrap().position, Some(3082.0));
    // So does one off its rails whose derail the server refuses.
    s.advance(crate::roster::PACED_FRAME_INTERVAL); // the watcher is far
    let mut off = on_rails(6000.0, 1);
    off.flags = crate::protocol::VEHICLE_FLAG_DERAILED;
    let relayed = relayed_state(&vehicle_frame(&mut s, addr(1), train, off));
    assert_eq!(
        (relayed.pos, relayed.rail, relayed.track),
        (there, 3082.0, STATION_TRACK)
    );
    // One that shows it there ends the hold: the next frame carries on from there.
    vehicle_frame(&mut s, addr(1), train, on_rails(3082.0, 1));
    let mut on = on_rails(3083.0, 1);
    on.rail_speed = 0.02;
    vehicle_frame(&mut s, addr(1), train, on);
    assert_eq!(view(&mut s).train.unwrap().position, Some(3083.0));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_train_set_on_its_track_stays_held_there_for_a_new_controller() {
    let (mut s, _, _) = strict_pair(station_at(STATION_RAIL));
    let train = vehicle_of(&mut s, 538, station_at(STATION_RAIL));
    s.tick();
    let syncer = s
        .api()
        .vehicle_syncer(VehicleId(train))
        .map(|p| p.0)
        .expect("an empty train near players has a syncer");
    let from = addr(syncer as u16 + 1);
    s.api()
        .set_train_position(VehicleId(train), 3082.0, Some(STATION_TRACK))
        .unwrap();
    // The syncer's first frame of this train shows it far from its place: the train stays there.
    vehicle_frame(&mut s, from, train, on_rails(6000.0, 1));
    assert_eq!(s.api().vehicle(VehicleId(train)).unwrap().pos, station_at(3082.0));
    assert!(suspicions(&mut s).is_empty());
}

#[test]
fn a_train_kept_on_its_rails_refuses_its_drivers_derail() {
    use crate::protocol::VEHICLE_FLAG_DERAILED;
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, an observer
    let train = train_at_station(&mut s, 537, &[addr(1), addr(2)]);
    enter(&mut s, addr(1), 1, train, 0);
    speed_up(&mut s, train);
    let fast = |derailed: bool| {
        let mut st = on_rails(STATION_RAIL, 0);
        st.rail_speed = 1.2;
        st.flags = if derailed { VEHICLE_FLAG_DERAILED } else { 0 };
        st
    };
    let derailable = |sends: &[Send]| {
        let mut told: Vec<_> = sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::TrainState { derailable, .. } => Some((s.to[0], derailable)),
                _ => None,
            })
            .collect();
        told.sort_by_key(|t| t.0);
        told
    };

    let sends = s.api().set_train_derailable(VehicleId(train), false).unwrap();
    assert_eq!(derailable(&sends), vec![(addr(1), false), (addr(2), false)]);
    vehicle_frame(&mut s, addr(1), train, fast(false));
    let sends = vehicle_frame(&mut s, addr(1), train, fast(true));
    assert!(train_states(&sends).is_empty());
    assert_eq!(relayed_state(&sends).flags & VEHICLE_FLAG_DERAILED, 0);
    let t = s.api().vehicle(VehicleId(train)).unwrap().train.unwrap();
    assert!(!t.derailed);
    assert_eq!(
        t.position,
        Some(STATION_RAIL),
        "its place stays the last one on its rails"
    );

    // Let derail again, the next such frame derails it.
    s.api().set_train_derailable(VehicleId(train), true).unwrap();
    vehicle_frame(&mut s, addr(1), train, fast(false));
    let sends = vehicle_frame(&mut s, addr(1), train, fast(true));
    assert_eq!(derailable(&sends), vec![(addr(1), true), (addr(2), true)]);
    assert!(s.api().vehicle(VehicleId(train)).unwrap().train.unwrap().derailed);
}

#[test]
fn a_train_shown_later_goes_to_its_place_on_the_track() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let train = train_at_station(&mut s, 449, &[addr(1), addr(2)]);
    s.api().set_train_derailable(VehicleId(train), false).unwrap();
    let shows = |sends: &[Send]| {
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::VehicleSync {
                    vehicle_id,
                    active: true,
                    train_derailable,
                    ..
                } if vehicle_id == train => Some((s.to[0], train_derailable)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    // Before the server knows its place, a show places the copy at the track point nearest the train's position.
    let away = s.api().set_virtual_world(PlayerId(1), 1).expect("away");
    assert!(train_places(&away).is_empty());
    let back = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    assert_eq!(shows(&back), vec![(addr(2), false)], "shown kept on its rails");
    assert!(train_places(&back).is_empty());

    s.api().set_virtual_world(PlayerId(1), 1).expect("away");
    let sends = s.api().set_train_position(VehicleId(train), 3000.0, Some(3)).unwrap();
    assert_eq!(train_places(&sends), vec![(addr(1), 3000.0, STATION_TRACK, 1)]);
    let back = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    assert_eq!(shows(&back), vec![(addr(2), false)]);
    assert_eq!(
        train_places(&back),
        vec![(addr(2), 3000.0, STATION_TRACK, 1)],
        "then put at its place"
    );
}

#[test]
fn nobody_gets_into_a_derailed_train_on_its_own() {
    use crate::protocol::{OCCUPANCY_DENY, OCCUPANCY_ENTER, OCCUPANCY_WARP};
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let pos = s.api().spawn_point().pos;
    let (VehicleId(train), _) = s
        .api()
        .add_vehicle_scoped(
            crate::vehicles::VehicleSpec {
                model: 449,
                pos,
                heading: 0.0,
                colors: [1, 1],
                clockwise: true,
                variant: None,
                dirt: None,
                damage_proof: false,
            },
            WorldScope::default(),
        )
        .expect("valid vehicle");
    s.tick();
    s.api().set_train_derailed(crate::sdk::VehicleId(train), true).unwrap();
    let got = occupancy(&enter(&mut s, addr(1), 1, train, 1));
    assert_eq!(got, vec![(addr(1), 0, 1, OCCUPANCY_DENY)]);
    assert_eq!(s.api().vehicle_occupant(VehicleId(train), 1).map(|p| p.0), None);

    // The gamemode still seats a player in it.
    let sends = s
        .api()
        .put_player_in_vehicle(crate::sdk::PlayerId(0), crate::sdk::VehicleId(train), 1)
        .unwrap();
    assert!(occupancy(&sends).contains(&(addr(1), 0, 1, OCCUPANCY_WARP)));
    // Back on its rails, it takes a player's own entry again.
    s.api().set_train_derailed(crate::sdk::VehicleId(train), false).unwrap();
    s.api().remove_player_from_vehicle(crate::sdk::PlayerId(0)).unwrap();
    let got = occupancy(&enter(&mut s, addr(1), 2, train, 1));
    assert_eq!(got, vec![(addr(1), 0, 1, OCCUPANCY_ENTER)]);
}

#[test]
fn a_vehicle_that_is_not_a_train_relays_no_track() {
    use crate::protocol::VEHICLE_FLAG_DERAILED;
    let mut s = session();
    join(&mut s, addr(1));
    let _tok_b = join(&mut s, addr(2)).token;
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    let mut st = driving_state(s.api().spawn_point().pos);
    (st.rail, st.rail_speed, st.track) = (850.0, 1.5, 2);
    st.flags = VEHICLE_FLAG_DERAILED;
    let sends = vehicle_frame(&mut s, addr(1), vid, st);
    let got = relayed_state(&sends);
    assert_eq!((got.rail, got.rail_speed, got.track, got.flags), (0.0, 0.0, 0, 0));
    assert!(train_states(&sends).is_empty());
}

#[test]
fn driver_vehicle_frame_moves_the_vehicle_and_reaches_only_its_observers() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, an observer
    join(&mut s, addr(3)); // id 2, far away
    let vid = infernus_at_spawn(&mut s);
    sync_pos(&mut s, 2, addr(3), [5000.0, 0.0, 0.0]);
    // B watches from beyond the syncer distance but within stream range, so the empty vehicle's syncer is A.
    let mut far = s.api().spawn_point().pos;
    far[0] += 150.0;
    sync_pos(&mut s, 2, addr(2), far);
    s.tick();
    assert!(
        !s.api().is_vehicle_streamed(PlayerId(2), VehicleId(vid)),
        "C is out of stream range"
    );
    assert!(
        s.api().is_vehicle_streamed(PlayerId(1), VehicleId(vid)),
        "B still sees the vehicle"
    );
    enter(&mut s, addr(1), 1, vid, 0);

    let mut pos = s.api().spawn_point().pos;
    pos[0] += 10.0;
    let st = driving_state(pos);
    let sends = vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(sends.len(), 1);
    assert_eq!(
        sends[0].to,
        vec![addr(2)],
        "relayed to the observer only, not the driver or C"
    );
    match sends[0].packet {
        Outbound::RemoteVehicleFrame {
            source_id,
            seq,
            vehicle_id,
            state,
            ..
        } => {
            assert_eq!((source_id, seq, vehicle_id), (0, 1, vid));
            assert_eq!(state, st, "relayed verbatim");
        }
        ref other => panic!("expected RemoteVehicleFrame, got {other:?}"),
    }
    let v = s.api().vehicle(VehicleId(vid)).unwrap();
    assert_eq!(v.pos, pos, "the server position follows the driver");
    assert!(
        (v.heading - 90.0).abs() < 1e-3,
        "heading from the rotation, got {}",
        v.heading
    );

    // A passenger / bystander is not the driver: dropped, the vehicle stays.
    assert!(vehicle_frame(&mut s, addr(2), vid, driving_state([0.0, 0.0, 0.0])).is_empty());
    // An implausible state from the driver: dropped too.
    let mut bad = st;
    bad.pos[0] += 5.0;
    bad.move_speed = [50.0, 0.0, 0.0];
    assert!(vehicle_frame(&mut s, addr(1), vid, bad).is_empty());
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, pos);

    // Once the driver leaves, the empty vehicle is synced by the nearest player - A itself here (B is beyond the
    // syncer distance) - so A's frames now count as the syncer's, and B's still do not.
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: vid,
        },
        addr(1),
    );
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(0)));
    assert!(vehicle_frame(&mut s, addr(2), vid, driving_state([0.0, 0.0, 0.0])).is_empty());
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().pos,
        pos,
        "the vehicle stays where its driver left it"
    );
    let mut rolled = pos;
    rolled[1] += 2.0;
    s.advance(crate::roster::PACED_FRAME_INTERVAL); // B is far
    assert_eq!(vehicle_frame(&mut s, addr(1), vid, driving_state(rolled)).len(), 1);
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().pos,
        rolled,
        "the syncer moves the empty vehicle"
    );
}

// --- unoccupied sync ------------------------------------------------------------

#[test]
fn empty_vehicle_syncer_is_the_nearest_player_and_hands_over_when_it_leaves() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let near = offset_from_spawn(&mut s, 10.0);
    let mid = offset_from_spawn(&mut s, 60.0);
    sync_pos(&mut s, 2, addr(1), near);
    sync_pos(&mut s, 2, addr(2), mid);
    let vid = infernus_at_spawn(&mut s); // the syncer is picked as it appears
    s.tick();
    assert_eq!(
        s.api().vehicle_syncer(VehicleId(vid)),
        Some(PlayerId(0)),
        "A is nearest"
    );

    // B steps closer than A: the syncer stays A - a syncer keeps the vehicle while it is in range.
    let closer = offset_from_spawn(&mut s, 5.0);
    sync_pos(&mut s, 3, addr(2), closer);
    assert!(syncer_changes(&s.tick()).is_empty());
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(0)));

    // A walks away out of the syncer distance: handed to B, A is told to stop and B to start.
    let gone = offset_from_spawn(&mut s, 180.0);
    sync_pos(&mut s, 3, addr(1), gone);
    let changes = syncer_changes(&s.tick());
    assert_eq!(changes, vec![(addr(1), vid, false), (addr(2), vid, true)]);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(1)));

    // Only the syncer's frame is accepted for the empty vehicle.
    assert!(vehicle_frame(&mut s, addr(1), vid, driving_state(near)).is_empty());
    let relayed = vehicle_frame(&mut s, addr(2), vid, driving_state(near));
    assert_eq!(relayed.len(), 1);
    assert_eq!(
        relayed[0].to,
        vec![addr(1)],
        "relayed to A, which still sees the vehicle"
    );
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().pos,
        near,
        "the server position follows the syncer"
    );

    // Everyone leaves the syncer distance: no syncer.
    sync_pos(&mut s, 4, addr(2), gone);
    let changes = syncer_changes(&s.tick());
    assert_eq!(changes, vec![(addr(2), vid, false)]);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), None);
}

#[test]
fn a_passenger_syncs_a_vehicle_without_driver_and_a_driver_ends_unoccupied_sync() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, a bystander right at the vehicle
    join(&mut s, addr(2)); // id 1, the passenger
    join(&mut s, addr(3)); // id 2, the driver later
    let at = offset_from_spawn(&mut s, 1.0);
    let mid = offset_from_spawn(&mut s, 40.0);
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), mid);
    sync_pos(&mut s, 2, addr(3), mid);
    let vid = infernus_at_spawn(&mut s); // the syncer is picked as it appears
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(0)));

    // A passenger takes over from the nearer bystander (it walked up to get in).
    sync_pos(&mut s, 3, addr(2), at);
    let changes = syncer_changes(&enter(&mut s, addr(2), 1, vid, 1));
    assert_eq!(changes, vec![(addr(1), vid, false), (addr(2), vid, true)]);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(1)));

    // A driver syncs the vehicle itself: the passenger stops, the vehicle has no syncer.
    sync_pos(&mut s, 3, addr(3), at);
    let changes = syncer_changes(&enter(&mut s, addr(3), 1, vid, 0));
    assert_eq!(changes, vec![(addr(2), vid, false)]);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), None);
    assert!(
        vehicle_frame(&mut s, addr(2), vid, driving_state(at)).is_empty(),
        "the former syncer's frame no longer counts"
    );

    // The driver leaves: the passenger syncs again.
    let changes = syncer_changes(&s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: vid,
        },
        addr(3),
    ));
    assert_eq!(changes, vec![(addr(2), vid, true)]);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(1)));
}

#[test]
fn a_paused_driver_hands_the_vehicle_to_a_syncer_until_it_resumes() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, a bystander
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), at);
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), None);

    let pause = |s: &mut Session, seq: u32, paused: bool| {
        let mut f = test_frame();
        f.pos = at;
        f.paused = paused;
        s.handle(Inbound::PlayerSync { seq, frame: f }, addr(1))
    };

    // Paused: the bystander syncs the vehicle, the driver's frames no longer count.
    assert_eq!(syncer_changes(&pause(&mut s, 3, true)), vec![(addr(2), vid, true)]);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(1)));
    assert!(!vehicle_frame(&mut s, addr(2), vid, driving_state(at)).is_empty());
    assert!(
        vehicle_frame(&mut s, addr(1), vid, driving_state(at)).is_empty(),
        "a paused driver does not control the vehicle"
    );

    // Resumed: the driver takes it back.
    s.advance(PAUSE_EDGE_INTERVAL);
    assert_eq!(syncer_changes(&pause(&mut s, 4, false)), vec![(addr(2), vid, false)]);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), None);
    assert!(!vehicle_frame(&mut s, addr(1), vid, driving_state(at)).is_empty());
}

#[test]
fn a_reordered_pause_frame_does_not_resume_the_player() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, a bystander
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), at);
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    drain!(s, Pause);

    let pause = |s: &mut Session, seq: u32, paused: bool| {
        let mut f = test_frame();
        f.pos = at;
        f.paused = paused;
        s.handle(Inbound::PlayerSync { seq, frame: f }, addr(1))
    };

    // seq 11 (paused) overtakes seq 10 (not paused): the late frame is dropped, not relayed, and changes nothing.
    assert_eq!(syncer_changes(&pause(&mut s, 11, true)), vec![(addr(2), vid, true)]);
    assert!(pause(&mut s, 10, false).is_empty());
    assert!(pause(&mut s, 11, false).is_empty(), "a duplicate seq is dropped too");
    assert!(s.api().player(PlayerId(0)).unwrap().paused);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(1)));
    let pauses = drain!(s, Pause);
    assert_eq!(pauses.len(), 1);
    assert!(pauses[0].paused);

    // The order survives the u32 wrap: u32::MAX is older than 0.
    pause(&mut s, 1 << 31, true);
    pause(&mut s, u32::MAX, true);
    s.advance(PAUSE_EDGE_INTERVAL);
    assert_eq!(syncer_changes(&pause(&mut s, 0, false)), vec![(addr(2), vid, false)]);
    assert!(pause(&mut s, u32::MAX, true).is_empty());
    assert!(!s.api().player(PlayerId(0)).unwrap().paused);
}

// --- health, explosion, respawn ---------------------------------------------------

#[test]
fn the_controlling_player_blows_a_vehicle_up_once_and_everyone_streamed_learns_it() {
    use crate::protocol::OCCUPANCY_DENY;
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, a bystander
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);

    // The driver's health reaches the server.
    let mut st = driving_state(s.api().spawn_point().pos);
    st.health = 240.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().health, 240.0);

    // Neither a bystander nor another life of the vehicle can blow it up.
    assert!(vehicle_deaths(&explode(&mut s, addr(2), 1, vid, 0)).is_empty());
    assert!(vehicle_deaths(&explode(&mut s, addr(1), 2, vid, 1)).is_empty());
    assert!(drain!(s, VehicleDeath).is_empty());

    // The driver's explosion: a wreck for everyone it is streamed to, the reporter included.
    let mut deaths = vehicle_deaths(&explode(&mut s, addr(1), 3, vid, 0));
    deaths.sort_by_key(|d| d.0);
    assert_eq!(deaths, vec![(addr(1), vid, 0), (addr(2), vid, 0)]);
    let view = s.api().vehicle(VehicleId(vid)).unwrap();
    assert!(view.wrecked);
    assert_eq!(view.health, 0.0);
    assert_eq!(
        drain!(s, VehicleDeath),
        vec![VehicleDeath {
            vehicle: VehicleId(vid),
            cause: VehicleDeathCause::Exploded,
            killer: None,
        }]
    );

    // Once per life: a second report is dropped, and a wreck keeps health 0 whatever its frames say.
    assert!(vehicle_deaths(&explode(&mut s, addr(1), 4, vid, 0)).is_empty());
    assert!(drain!(s, VehicleDeath).is_empty());
    let spawn = s.api().spawn_point().pos;
    vehicle_frame(&mut s, addr(1), vid, driving_state(spawn));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().health, 0.0);

    // Nobody gets into a wreck.
    assert_eq!(
        occupancy(&enter(&mut s, addr(2), 2, vid, 1)),
        vec![(addr(2), 1, 1, OCCUPANCY_DENY)]
    );
}

// --- vehicle kill: the explosion's killer --------------------------------------------

#[test]
fn a_frame_only_lowers_the_health_and_cannot_undo_a_gamemode_set() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let health = |s: &mut Session| s.api().vehicle(VehicleId(vid)).unwrap().health;
    let mut st = driving_state(s.api().spawn_point().pos);

    st.health = 600.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(health(&mut s), 600.0);
    // A repair from the frame is not taken, and the others see the server's health.
    st.health = 1000.0;
    let sends = vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(health(&mut s), 600.0);
    assert_eq!(relayed_states(&sends)[0].health, 600.0);

    // The gamemode repairs; a frame that left before the driver's copy took it cannot drag it back down.
    s.api().set_vehicle_health(VehicleId(vid), 1000.0).expect("set");
    st.health = 600.0;
    let sends = vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(health(&mut s), 1000.0);
    let relayed = relayed_states(&sends)[0];
    assert_eq!((relayed.health, relayed.health_rev), (1000.0, 1));
    // A frame of the copy that took it lowers it again.
    st.health_rev = 1;
    st.health = 900.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(health(&mut s), 900.0);

    // A copy a full 256 sets behind (within the reliable lane's room) still echoes a stale revision.
    for _ in 0..256 {
        s.api().set_vehicle_health(VehicleId(vid), 1000.0).expect("set");
    }
    st.health = 100.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(health(&mut s), 1000.0);
}

#[test]
fn a_vehicle_blows_up_only_after_burning_and_an_aircraft_on_impact() {
    let mut s = session();
    let tok_a = join(&mut s, addr(1)).token; // id 0, the driver
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let boom = |s: &mut Session, event_id: u32, vehicle_id: u32, attacker: Option<(u32, u32)>| {
        let sends = s.handle(
            Inbound::VehicleExplode {
                event_id,
                vehicle_id,
                epoch: 0,
                cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
                attacker,
            },
            addr(1),
        );
        !vehicle_deaths(&sends).is_empty()
    };
    // A car parked at full health is no bomb.
    assert!(!boom(&mut s, 2, vid, None));
    // On fire, it blows up once it burned the time the game takes.
    let mut st = driving_state(s.api().spawn_point().pos);
    st.health = 200.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    assert!(!boom(&mut s, 3, vid, None), "set alight a moment ago");
    s.advance(Duration::from_secs(4));
    assert!(boom(&mut s, 4, vid, Some((0, gen_of(tok_a)))));
    assert_eq!(
        drain!(s, VehicleDeath)[0].killer,
        None,
        "the reporter does not name itself"
    );

    // An aircraft blows up at once on impact at speed or on fire.
    let pos = s.api().spawn_point().pos;
    let hydra = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 520,
            pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    enter(&mut s, addr(2), 1, hydra, 0);
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: hydra,
        },
        addr(2),
    );
    s.handle(
        Inbound::VehicleExit {
            event_id: 5,
            vehicle_id: vid,
        },
        addr(1),
    );
    enter(&mut s, addr(1), 6, hydra, 0);
    st.move_speed = [0.0; 3];
    st.health = 1000.0;
    vehicle_frame(&mut s, addr(1), hydra, st);
    assert!(!boom(&mut s, 7, hydra, None), "a sound aircraft standing on the runway");
    st.move_speed = [0.0, 0.5, -1.5];
    vehicle_frame(&mut s, addr(1), hydra, st);
    assert!(!boom(&mut s, 8, hydra, None), "a dive it only claims");
    s.drive_vehicle_for_test(hydra, 80.0);
    assert!(boom(&mut s, 9, hydra, None), "a nose dive into the ground");
}

#[test]
fn a_damage_report_only_adds_damage_from_a_copy_that_took_the_last_set() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let mut dented = VehicleDamageStatus {
        panels: 0x0000_0012,
        doors: [0, 2, 0, 0, 0, 0],
        lights: 0x01,
        wheels: [1, 0, 0, 0],
    };
    damage(&mut s, addr(1), 2, vid, 0, dented);
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().damage,
        VehicleDamage::from_wire(&dented)
    );

    // A report of a repaired car keeps the damage, and an unchanged result goes to nobody.
    let sends = damage(&mut s, addr(1), 3, vid, 0, VehicleDamageStatus::default());
    assert!(remote_damage(&sends).is_empty());
    assert!(drain!(s, VehicleDamage).len() == 1, "only the first report changed it");
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().damage,
        VehicleDamage::from_wire(&dented)
    );

    // New damage adds per component; light bits outside the four lights never pass.
    let more = VehicleDamageStatus {
        panels: 0x0000_0301,
        doors: [4, 0, 0, 0, 0, 0],
        lights: 0xFFFF_FF04,
        wheels: [0, 2, 0, 0],
    };
    let sends = damage(&mut s, addr(1), 4, vid, 0, more);
    dented = VehicleDamageStatus {
        panels: 0x0000_0312,
        doors: [4, 2, 0, 0, 0, 0],
        lights: 0x05,
        wheels: [1, 2, 0, 0],
    };
    assert_eq!(remote_damage(&sends), vec![(addr(2), dented)]);

    // The gamemode repairs; a report that crossed it is not taken.
    s.api()
        .set_vehicle_damage(VehicleId(vid), crate::sdk::VehicleDamage::default())
        .expect("repair");
    let sends = s.handle(
        Inbound::VehicleDamage {
            event_id: 5,
            vehicle_id: vid,
            epoch: 0,
            status: dented,
            damage_rev: 0,
        },
        addr(1),
    );
    assert!(remote_damage(&sends).is_empty());
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().damage,
        VehicleDamage::default()
    );
}

#[test]
fn a_reported_door_counts_by_its_damage_alone() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    // Standing open (bit 0) is not damage, so a door that swings shut is not held open.
    let open = VehicleDamageStatus {
        doors: [1, 3, 4, 0, 0, 0],
        ..VehicleDamageStatus::default()
    };
    damage(&mut s, addr(1), 2, vid, 0, open);
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().damage.doors,
        [0, 2, 4, 0, 0, 0]
    );
}

// --- damage status ------------------------------------------------------------

// The (recipient, status) of every RemoteVehicleDamage in `sends`.
fn remote_damage(sends: &[Send]) -> Vec<(SocketAddr, VehicleDamageStatus)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::RemoteVehicleDamage { status, .. } => Some((s.to[0], status)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_controlling_players_damage_status_reaches_the_others_and_late_shows() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let dented = VehicleDamageStatus {
        panels: 0x0020_0003,
        doors: [0, 0, 4, 0, 0, 0],
        lights: 1,
        wheels: [1, 0, 0, 0],
    };

    // Only the driver's status of the current life counts, and only in range.
    assert!(remote_damage(&damage(&mut s, addr(2), 1, vid, 0, dented)).is_empty());
    assert!(remote_damage(&damage(&mut s, addr(1), 2, vid, 1, dented)).is_empty());
    let mut bad = dented;
    bad.doors[0] = 5;
    assert!(remote_damage(&damage(&mut s, addr(1), 3, vid, 0, bad)).is_empty());
    let mut bad_panel = dented;
    bad_panel.panels = 0x4000_0000; // an eighth panel does not exist
    assert!(remote_damage(&damage(&mut s, addr(1), 4, vid, 0, bad_panel)).is_empty());

    // The driver's status reaches the observer, not the driver itself.
    assert_eq!(
        remote_damage(&damage(&mut s, addr(1), 5, vid, 0, dented)),
        vec![(addr(2), dented)]
    );

    // A late observer gets it in the show.
    let tok_c = join(&mut s, addr(3)).token; // id 2, joins at the spawn
    let _ = tok_c;
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().damage,
        VehicleDamage::from_wire(&dented)
    );

    // A wreck takes no more damage status; a respawn clears it.
    explode(&mut s, addr(1), 6, vid, 0);
    assert!(remote_damage(&damage(&mut s, addr(1), 7, vid, 0, VehicleDamageStatus::default(),)).is_empty());
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().damage,
        VehicleDamage::from_wire(&dented)
    );
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert!(sends.iter().any(|x| matches!(
        x.packet,
        Outbound::VehicleSync { active: true, epoch: 1, damage, .. } if damage == VehicleDamageStatus::default()
    )));
}

#[test]
fn the_gamemode_sets_health_and_damage_on_every_copy_and_only_reports_raise_the_event() {
    use crate::sdk::{ApiError, VehicleDamage, VehicleDamageChange};
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    let _tok_b = join(&mut s, addr(2)).token; // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let health_to = |sends: &[Send]| -> Vec<(SocketAddr, f32)> {
        let mut v: Vec<_> = sends
            .iter()
            .filter_map(|x| match x.packet {
                Outbound::VehicleHealth {
                    vehicle_id,
                    epoch: 0,
                    health,
                    ..
                } if vehicle_id == vid => Some((x.to[0], health)),
                _ => None,
            })
            .collect();
        v.sort_by_key(|(a, _)| *a);
        v
    };

    // Health goes to every copy, the driver's too.
    let sends = s.api().set_vehicle_health(VehicleId(vid), 300.0).expect("set health");
    assert_eq!(health_to(&sends), vec![(addr(1), 300.0), (addr(2), 300.0)]);
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().health, 300.0);
    assert!(matches!(
        s.api().set_vehicle_health(VehicleId(vid), f32::NAN),
        Err(ApiError::InvalidVehicleHealth(h)) if h.is_nan()
    ));
    assert!(s.api().set_vehicle_health(VehicleId(vid), -1.0).is_err());

    // A status the gamemode sets reaches the driver too, and raises no event.
    let flat = VehicleDamage {
        wheels: [1, 1, 0, 0],
        lights: [1, 0, 0, 0],
        doors: [4, 0, 0, 0, 0, 0],
        ..VehicleDamage::default()
    };
    let sends = s.api().set_vehicle_damage(VehicleId(vid), flat).expect("set damage");
    let mut to: Vec<_> = remote_damage(&sends);
    to.sort_by_key(|(a, _)| *a);
    let wire = VehicleDamageStatus {
        panels: 0,
        doors: [4, 0, 0, 0, 0, 0],
        lights: 1,
        wheels: [1, 1, 0, 0],
    };
    assert_eq!(to, vec![(addr(1), wire), (addr(2), wire)]);
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().damage, flat);
    assert!(drain!(s, VehicleDamage).is_empty());
    let mut open_door = flat;
    open_door.doors[2] = 1; // open is not damage
    assert_eq!(
        s.api().set_vehicle_damage(VehicleId(vid), open_door).map(|_| ()),
        Err(ApiError::InvalidVehicleDamage)
    );

    // The driver echoing the set status is no change; new damage of its own is.
    damage(&mut s, addr(1), 2, vid, 0, wire);
    assert!(drain!(s, VehicleDamage).is_empty());
    let mut worse = wire;
    worse.panels = 0x0000_0003;
    damage(&mut s, addr(1), 3, vid, 0, worse);
    assert_eq!(
        drain!(s, VehicleDamage),
        vec![VehicleDamageChange {
            vehicle: VehicleId(vid),
            player: PlayerId(0),
        }]
    );
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().damage.panels,
        [3, 0, 0, 0, 0, 0, 0]
    );

    // A repair is full health plus an intact status, to everyone.
    let sends = s.api().repair_vehicle(VehicleId(vid)).expect("repair");
    assert_eq!(health_to(&sends), vec![(addr(1), 1000.0), (addr(2), 1000.0)]);
    assert_eq!(remote_damage(&sends).len(), 2);
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().damage,
        VehicleDamage::default()
    );

    // A wreck only respawns.
    explode(&mut s, addr(1), 4, vid, 0);
    assert_eq!(
        s.api().set_vehicle_health(VehicleId(vid), 500.0).map(|_| ()),
        Err(ApiError::VehicleWrecked(VehicleId(vid)))
    );
    assert_eq!(
        s.api().repair_vehicle(VehicleId(vid)).map(|_| ()),
        Err(ApiError::VehicleWrecked(VehicleId(vid)))
    );
}

// --- gamemode transform, freeze and colors ----------------------------------------------

// (recipient, flags, pose_rev, pos, relay_seq) of every VehicleTransform of `vid` in `sends`, by recipient.
fn transforms(sends: &[Send], vid: u32) -> Vec<(SocketAddr, u8, u16, [f32; 3], u32)> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleTransform {
                vehicle_id,
                flags,
                pose_rev,
                pos,
                relay_seq,
                ..
            } if vehicle_id == vid => Some((x.to[0], flags, pose_rev, pos, relay_seq)),
            _ => None,
        })
        .collect();
    out.sort_by_key(|t| t.0);
    out
}

fn with_pose_rev(mut state: VehicleState, pose_rev: u16) -> VehicleState {
    state.pose_rev = pose_rev;
    state
}

#[test]
fn a_transform_reaches_every_copy_and_drops_the_drivers_frames_from_before() {
    use crate::protocol::{VEHICLE_TRANSFORM_POS, VEHICLE_TRANSFORM_ROT};
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    let _tok_b = join(&mut s, addr(2)).token; // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let here = offset_from_spawn(&mut s, 5.0);
    assert_eq!(
        relayed(&vehicle_frame(&mut s, addr(1), vid, driving_state(here)), vid).len(),
        1
    );
    let relay_seq = s.api().vehicle_relay_seq(VehicleId(vid));

    // Every copy takes the move, the driver's too, at the relay serial it was made at; the vehicle stops there.
    let dest = offset_from_spawn(&mut s, 40.0);
    let sends = s.api().set_vehicle_position(VehicleId(vid), dest).expect("move");
    assert_eq!(
        transforms(&sends, vid),
        vec![
            (addr(1), VEHICLE_TRANSFORM_POS, 1, dest, relay_seq),
            (addr(2), VEHICLE_TRANSFORM_POS, 1, dest, relay_seq),
        ]
    );
    let view = s.api().vehicle(VehicleId(vid)).unwrap();
    assert_eq!((view.pos, view.velocity), (dest, [0.0; 3]));

    // A frame the driver sent before its copy took the move is not applied nor relayed; one echoing it is.
    assert!(vehicle_frame(&mut s, addr(1), vid, driving_state(here)).is_empty());
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, dest, "not moved back");
    let after = offset_from_spawn(&mut s, 41.0);
    let relays = relayed(
        &vehicle_frame(&mut s, addr(1), vid, with_pose_rev(driving_state(after), 1)),
        vid,
    );
    assert_eq!(
        relays.iter().map(|r| (r.pos, r.pose_rev)).collect::<Vec<_>>(),
        vec![(after, 1)]
    );

    // A rotation keeps the speeds and moves the heading.
    let sends = s
        .api()
        .set_vehicle_rotation(VehicleId(vid), 0.0, 180.0, 90.0)
        .expect("flip");
    assert_eq!(
        transforms(&sends, vid).iter().map(|t| (t.1, t.2)).collect::<Vec<_>>(),
        vec![(VEHICLE_TRANSFORM_ROT, 2), (VEHICLE_TRANSFORM_ROT, 2)]
    );
    let view = s.api().vehicle(VehicleId(vid)).unwrap();
    assert!((view.heading - 90.0).abs() < 1e-3 && (view.rotation[1].abs() - 180.0).abs() < 1e-3);
    assert_eq!(view.velocity, driving_state(after).move_speed.map(|v| v * 50.0));
    assert_eq!(s.api().vehicle_pose_rev(VehicleId(vid)).unwrap(), 2);

    // Bad values change nothing.
    for bad in [[f32::NAN, 0.0, 0.0], [7000.0, 0.0, 10.0], [0.0, 0.0, -500.0]] {
        assert_eq!(
            s.api().set_vehicle_position(VehicleId(vid), bad).map(|_| ()),
            Err(ApiError::InvalidVehiclePosition)
        );
    }
    assert_eq!(
        s.api()
            .set_vehicle_rotation(VehicleId(vid), f32::INFINITY, 0.0, 0.0)
            .map(|_| ()),
        Err(ApiError::InvalidVehicleRotation)
    );
    assert!(matches!(
        s.api().set_vehicle_velocity(VehicleId(vid), [300.0, 0.0, 0.0]),
        Err(ApiError::InvalidVehicleVelocity(_))
    ));
    assert!(matches!(
        s.api().set_vehicle_turn_velocity(VehicleId(vid), [0.0, 0.0, f32::NAN]),
        Err(ApiError::InvalidVehicleTurnVelocity(_))
    ));
    assert_eq!(s.api().vehicle_pose_rev(VehicleId(vid)).unwrap(), 2);
    assert_eq!(
        s.api().set_vehicle_position(VehicleId(999), dest).map(|_| ()),
        Err(ApiError::VehicleNotFound(VehicleId(999)))
    );
}

#[test]
fn an_empty_vehicle_takes_a_transform_through_its_syncer() {
    use crate::protocol::VEHICLE_TRANSFORM_MOVE;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let near = offset_from_spawn(&mut s, 10.0);
    sync_pos(&mut s, 2, addr(1), near);
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(0)));

    // A push in m/s goes out in units per step; the syncer's frames from before it are dropped.
    let sends = s
        .api()
        .set_vehicle_velocity(VehicleId(vid), [10.0, 0.0, 5.0])
        .expect("push");
    assert!(sends.iter().any(|x| matches!(
        x.packet,
        Outbound::VehicleTransform {
            flags: VEHICLE_TRANSFORM_MOVE,
            pose_rev: 1,
            move_speed: [0.2, 0.0, 0.1],
            ..
        }
    ) && x.to == vec![addr(1)]));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().velocity, [10.0, 0.0, 5.0]);
    let rolled = offset_from_spawn(&mut s, 2.0);
    vehicle_frame(&mut s, addr(1), vid, driving_state(rolled));
    assert_ne!(s.api().vehicle(VehicleId(vid)).unwrap().pos, rolled);
    vehicle_frame(&mut s, addr(1), vid, with_pose_rev(driving_state(rolled), 1));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, rolled);
}

#[test]
fn a_transform_reaches_only_those_the_vehicle_is_streamed_to_and_streaming_follows_it() {
    let mut s = session();
    let _tok_a = join(&mut s, addr(1)).token; // id 0, at the spawn
    let tok_b = join(&mut s, addr(2)).token; // id 1, moved to another world
    join(&mut s, addr(3)); // id 2, far away
    s.api().set_virtual_world(PlayerId(1), 7).expect("world");
    let far = offset_from_spawn(&mut s, 1000.0);
    sync_pos(&mut s, 2, addr(3), far);
    let _ = tok_b;
    let vid = infernus_at_spawn(&mut s);
    s.tick();

    // Only A has it: B is in another world, C out of range.
    let sends = s
        .api()
        .set_vehicle_rotation(VehicleId(vid), 0.0, 0.0, 45.0)
        .expect("turn");
    assert_eq!(
        transforms(&sends, vid).iter().map(|t| t.0).collect::<Vec<_>>(),
        vec![addr(1)]
    );

    // Moved next to C: A loses it, C is shown it at the new place with the revision of the move.
    let dest = [far[0] + 3.0, far[1], far[2]];
    let sends = s.api().set_vehicle_position(VehicleId(vid), dest).expect("move");
    assert_eq!(
        transforms(&sends, vid).iter().map(|t| t.0).collect::<Vec<_>>(),
        vec![addr(1)]
    );
    let mut shows: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleSync {
                vehicle_id,
                active,
                pos,
                pose_rev,
                ..
            } if vehicle_id == vid => Some((x.to[0], active, pos, pose_rev)),
            _ => None,
        })
        .collect();
    shows.sort_by_key(|s| s.0);
    assert_eq!(shows, vec![(addr(1), false, [0.0; 3], 0), (addr(3), true, dest, 2)]);
    assert!(
        !s.api().is_vehicle_streamed(PlayerId(1), VehicleId(vid)),
        "never to another world"
    );
}

#[test]
fn a_frozen_vehicle_is_held_where_the_server_has_it_on_every_copy() {
    use crate::protocol::{VEHICLE_TRANSFORM_FROZEN, VEHICLE_TRANSFORM_POS, VEHICLE_TRANSFORM_ROT};
    let held = VEHICLE_TRANSFORM_FROZEN | VEHICLE_TRANSFORM_POS | VEHICLE_TRANSFORM_ROT;
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    let _tok_b = join(&mut s, addr(2)).token; // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let here = offset_from_spawn(&mut s, 5.0);
    vehicle_frame(&mut s, addr(1), vid, driving_state(here));

    // Held at the server's place, on both copies; no speeds while frozen, a second freeze is no change.
    let sends = s.api().set_vehicle_frozen(VehicleId(vid), true).expect("freeze");
    assert_eq!(
        transforms(&sends, vid)
            .iter()
            .map(|t| (t.0, t.1, t.3))
            .collect::<Vec<_>>(),
        vec![(addr(1), held, here), (addr(2), held, here)]
    );
    assert!(
        s.api()
            .set_vehicle_frozen(VehicleId(vid), true)
            .expect("again")
            .is_empty()
    );
    assert_eq!(
        s.api()
            .set_vehicle_velocity(VehicleId(vid), [1.0, 0.0, 0.0])
            .map(|_| ()),
        Err(ApiError::VehicleFrozen(VehicleId(vid)))
    );
    let view = s.api().vehicle(VehicleId(vid)).unwrap();
    assert!(view.frozen && view.velocity == [0.0; 3]);

    // The driver's frames still count but relay the held place, at rest.
    let away = offset_from_spawn(&mut s, 9.0);
    let relays = relayed(
        &vehicle_frame(&mut s, addr(1), vid, with_pose_rev(driving_state(away), 1)),
        vid,
    );
    assert_eq!(relays.len(), 1);
    assert_eq!(
        (relays[0].pos, relays[0].move_speed, relays[0].turn_speed),
        (here, [0.0; 3], [0.0; 3])
    );
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, here);

    // A move still moves it, and it stays held there.
    let sends = s.api().set_vehicle_position(VehicleId(vid), away).expect("move");
    assert_eq!(transforms(&sends, vid)[0].1, held);

    // A newcomer's show is followed by the freeze; a respawn keeps it, held where and as each copy stands at the spawn
    // point (not an origin, so no position, and no rotation the gamemode set), and is reported.
    let tok_c = join(&mut s, addr(3)).token;
    let _ = tok_c;
    assert!(s.api().is_vehicle_streamed(PlayerId(2), VehicleId(vid)));
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    let in_place = VEHICLE_TRANSFORM_FROZEN;
    assert_eq!(
        transforms(&sends, vid)
            .iter()
            .map(|t| (t.0, t.1, t.3))
            .collect::<Vec<_>>(),
        vec![
            (addr(1), in_place, [0.0; 3]),
            (addr(2), in_place, [0.0; 3]),
            (addr(3), in_place, [0.0; 3])
        ]
    );
    assert_eq!(drain!(s, VehicleRespawn), vec![VehicleId(vid)]);
    assert!(drain!(s, VehicleRespawn).is_empty());

    // Let go: no freeze bit, no fields.
    let sends = s.api().set_vehicle_frozen(VehicleId(vid), false).expect("unfreeze");
    assert!(transforms(&sends, vid).iter().all(|t| t.1 == 0));
    assert!(!s.api().vehicle(VehicleId(vid)).unwrap().frozen);
}

#[test]
fn a_vehicle_frozen_at_its_spawn_point_is_held_where_it_stands_until_it_moves() {
    use crate::protocol::{
        VEHICLE_FLAG_HANDBRAKE, VEHICLE_FLAG_HELD, VEHICLE_FLAG_HORN, VEHICLE_TRANSFORM_FROZEN, VEHICLE_TRANSFORM_POS,
        VEHICLE_TRANSFORM_ROT,
    };
    // Each copy holds it where and as it stands: the server knows neither its origin nor the tilt of the ground.
    let in_place = VEHICLE_TRANSFORM_FROZEN;
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    let _tok_b = join(&mut s, addr(2)).token; // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let sends = s.api().set_vehicle_frozen(VehicleId(vid), true).expect("freeze");
    assert_eq!(
        transforms(&sends, vid)
            .iter()
            .map(|t| (t.0, t.1, t.3))
            .collect::<Vec<_>>(),
        vec![(addr(1), in_place, [0.0; 3]), (addr(2), in_place, [0.0; 3])]
    );
    // The driver's frame is taken and carries the held spawn point back, which does not make it an origin: the relay
    // says so, with no input that would drive a copy whose freeze is late. The horn still sounds.
    let away = offset_from_spawn(&mut s, 3.0);
    let mut pressing = with_pose_rev(driving_state(away), 1);
    pressing.flags = VEHICLE_FLAG_HANDBRAKE | VEHICLE_FLAG_HORN;
    let relays = relayed(&vehicle_frame(&mut s, addr(1), vid, pressing), vid);
    assert_eq!(relays.len(), 1);
    let r = relays[0];
    assert_eq!(r.flags, VEHICLE_FLAG_HELD | VEHICLE_FLAG_HORN);
    assert_eq!(
        (r.pos, r.move_speed, r.turn_speed),
        (s.api().spawn_point().pos, [0.0; 3], [0.0; 3])
    );
    assert_eq!((r.raw_steer, r.steer, r.gas, r.brake), (0.0, 0.0, 0.0, 0.0));
    let sends = s.api().set_vehicle_frozen(VehicleId(vid), false).expect("unfreeze");
    assert!(transforms(&sends, vid).iter().all(|t| t.1 == 0));
    let sends = s.api().set_vehicle_frozen(VehicleId(vid), true).expect("freeze again");
    assert!(transforms(&sends, vid).iter().all(|t| t.1 == in_place));
    // Once moved, the freeze holds it at the server's origin and rotation.
    let dest = offset_from_spawn(&mut s, 4.0);
    let held = in_place | VEHICLE_TRANSFORM_POS | VEHICLE_TRANSFORM_ROT;
    let sends = s.api().set_vehicle_position(VehicleId(vid), dest).expect("move");
    assert_eq!(
        transforms(&sends, vid)
            .iter()
            .map(|t| (t.0, t.1, t.3))
            .collect::<Vec<_>>(),
        vec![(addr(1), held, dest), (addr(2), held, dest)]
    );
    // Its frames now carry the origin the copies hold.
    let relays = relayed(
        &vehicle_frame(&mut s, addr(1), vid, with_pose_rev(driving_state(away), 4)),
        vid,
    );
    assert_eq!(relays.len(), 1);
    assert_eq!((relays[0].flags & VEHICLE_FLAG_HELD, relays[0].pos), (0, dest));
}

#[test]
fn a_vehicle_the_gamemode_turned_at_its_spawn_point_is_frozen_at_that_rotation() {
    use crate::protocol::{VEHICLE_TRANSFORM_FROZEN, VEHICLE_TRANSFORM_ROT};
    let mut s = session();
    let _tok_a = join(&mut s, addr(1)).token;
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    s.api()
        .set_vehicle_rotation(VehicleId(vid), 10.0, 0.0, 90.0)
        .expect("turn");
    let sends = s.api().set_vehicle_frozen(VehicleId(vid), true).expect("freeze");
    let rots: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleTransform {
                vehicle_id, flags, rot, ..
            } if vehicle_id == vid => Some((flags, rot != [0.0; 4])),
            _ => None,
        })
        .collect();
    assert_eq!(rots, vec![(VEHICLE_TRANSFORM_FROZEN | VEHICLE_TRANSFORM_ROT, true)]);
    // A respawn returns it to its spawn heading, which each copy's ground tilts again.
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert_eq!(
        transforms(&sends, vid).iter().map(|t| t.1).collect::<Vec<_>>(),
        vec![VEHICLE_TRANSFORM_FROZEN]
    );
}

#[test]
fn a_newcomer_is_shown_a_frozen_vehicle_with_its_freeze_after_the_show() {
    let mut s = session();
    let _tok_a = join(&mut s, addr(1)).token;
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    s.api().set_vehicle_frozen(VehicleId(vid), true).expect("freeze");
    // Everything the newcomer's join brings, in order.
    let mut sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert!(matches!(sends[0].packet, Outbound::ServerHello { .. }));
    let sp = s.api().spawn_point();
    s.api()
        .spawn_player(PlayerId(1), sp, skin_for(1), variant_for(1))
        .expect("arm");
    sends.extend(s.handle(Inbound::RequestSpawn, addr(2)));
    sends.extend(s.tick());
    sends.retain(|x| x.to == vec![addr(2)]);
    let show = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::VehicleSync { vehicle_id, active: true, .. } if vehicle_id == vid));
    let freeze = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::VehicleTransform { vehicle_id, .. } if vehicle_id == vid));
    assert!(
        matches!((show, freeze), (Some(a), Some(b)) if a < b),
        "{show:?} {freeze:?}"
    );
}

#[test]
fn a_newcomer_is_shown_a_tilted_vehicle_with_its_rotation_after_the_show() {
    use crate::protocol::VEHICLE_TRANSFORM_ROT;
    let mut s = session();
    let _tok_a = join(&mut s, addr(1)).token;
    let level = infernus_at_spawn(&mut s);
    let at = offset_from_spawn(&mut s, 5.0);
    let flipped = infernus_at(&mut s, at);
    s.tick();
    s.api()
        .set_vehicle_rotation(VehicleId(level), 0.0, 0.0, 90.0)
        .expect("turn");
    s.api()
        .set_vehicle_rotation(VehicleId(flipped), 0.0, 180.0, 90.0)
        .expect("flip");
    let mut sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert!(matches!(sends[0].packet, Outbound::ServerHello { .. }));
    let sp = s.api().spawn_point();
    s.api()
        .spawn_player(PlayerId(1), sp, skin_for(1), variant_for(1))
        .expect("arm");
    sends.extend(s.handle(Inbound::RequestSpawn, addr(2)));
    sends.extend(s.tick());
    sends.retain(|x| x.to == vec![addr(2)]);
    let show = |vid: u32| {
        sends.iter().position(
            |x| matches!(x.packet, Outbound::VehicleSync { vehicle_id, active: true, .. } if vehicle_id == vid),
        )
    };
    let turn = |vid: u32| {
        sends.iter().position(|x| {
            matches!(x.packet, Outbound::VehicleTransform { vehicle_id, flags, .. }
                    if vehicle_id == vid && flags == VEHICLE_TRANSFORM_ROT)
        })
    };
    assert!(show(level).is_some());
    assert_eq!(
        turn(level),
        None,
        "the show alone stands a level vehicle at its heading"
    );
    assert!(
        matches!((show(flipped), turn(flipped)), (Some(a), Some(b)) if a < b),
        "{:?} {:?}",
        show(flipped),
        turn(flipped)
    );
}

#[test]
fn trains_and_wrecks_take_no_transform() {
    let mut s = session();
    join(&mut s, addr(1));
    let pos = s.api().spawn_point().pos;
    let train = vehicle_of(&mut s, 537, pos);
    assert_eq!(
        s.api().set_vehicle_position(VehicleId(train), pos).map(|_| ()),
        Err(ApiError::VehicleIsTrain(VehicleId(train)))
    );
    assert_eq!(
        s.api().set_vehicle_frozen(VehicleId(train), true).map(|_| ()),
        Err(ApiError::VehicleIsTrain(VehicleId(train)))
    );
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    explode(&mut s, addr(1), 2, vid, 0);
    assert_eq!(
        s.api().set_vehicle_rotation(VehicleId(vid), 0.0, 0.0, 0.0).map(|_| ()),
        Err(ApiError::VehicleWrecked(VehicleId(vid)))
    );
    assert_eq!(
        s.api().set_vehicle_colors(VehicleId(vid), [1, 2]).map(|_| ()),
        Err(ApiError::VehicleWrecked(VehicleId(vid)))
    );
}

#[test]
fn vehicle_colors_reach_every_copy_and_outlive_a_respawn() {
    let mut s = session();
    let _tok_a = join(&mut s, addr(1)).token;
    let _tok_b = join(&mut s, addr(2)).token;
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    let sends = s.api().set_vehicle_colors(VehicleId(vid), [6, 126]).expect("paint");
    let mut to: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleColors { vehicle_id, colors, .. } if vehicle_id == vid => Some((x.to[0], colors)),
            _ => None,
        })
        .collect();
    to.sort_by_key(|t| t.0);
    assert_eq!(to, vec![(addr(1), [6, 126]), (addr(2), [6, 126])]);
    assert!(
        s.api()
            .set_vehicle_colors(VehicleId(vid), [6, 126])
            .expect("same")
            .is_empty()
    );
    assert_eq!(
        s.api().set_vehicle_colors(VehicleId(vid), [128, 0]).map(|_| ()),
        Err(ApiError::InvalidVehicleColor(128))
    );
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert!(sends.iter().any(|x| matches!(
        x.packet,
        Outbound::VehicleSync { vehicle_id, active: true, colors: [6, 126], .. } if vehicle_id == vid
    )));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().colors, [6, 126]);
}

#[test]
fn the_last_driver_is_kept_until_that_player_leaves() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    let view = |s: &mut Session| s.api().vehicle(VehicleId(vid)).unwrap();
    assert_eq!((view(&mut s).last_driver, view(&mut s).occupant_count), (None, 0));
    enter(&mut s, addr(2), 1, vid, 1);
    assert_eq!(
        (view(&mut s).last_driver, view(&mut s).occupant_count),
        (None, 1),
        "a passenger is no driver"
    );
    enter(&mut s, addr(1), 1, vid, 0);
    assert_eq!(
        (view(&mut s).last_driver, view(&mut s).occupant_count),
        (Some(PlayerId(0)), 2)
    );
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    assert_eq!(
        (view(&mut s).last_driver, view(&mut s).occupant_count),
        (Some(PlayerId(0)), 1)
    );
    s.closed(addr(1));
    assert_eq!(view(&mut s).last_driver, None);
    assert_eq!(s.api().vehicles(), vec![VehicleId(vid)]);
}

#[test]
fn a_drowning_is_judged_by_the_sea_levels_its_client_may_show() {
    use crate::protocol::VEHICLE_DEATH_DROWNED;
    let mut s = session();
    // Santa Maria Beach: its shallows lie under the game's sea.
    s.api()
        .set_spawn(crate::spawn::SpawnPoint {
            pos: [330.0, -1990.0, 8.0],
            heading: 0.0,
            interior: 0,
        })
        .expect("finite point");
    join(&mut s, addr(1));
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let mut st = driving_state(s.api().spawn_point().pos);
    st.pos[2] = 1.0;
    // The sea level and the event id of the `WaterLevel` that took it to the client.
    let drain = |s: &mut Session| {
        let (id, sends) = s
            .api()
            .set_sea_level(crate::sdk::SeaLevelParams {
                level: -20.0,
                scope: WorldScope::default(),
            })
            .expect("valid");
        let event = sends
            .iter()
            .find_map(|x| match x.packet {
                Outbound::WaterLevel { event_id, .. } => Some(event_id),
                _ => None,
            })
            .expect("sent");
        (id, event)
    };
    let applied = |s: &mut Session, event_id: u32, level_event: u32| {
        let sends = s.handle(Inbound::WaterApplied { event_id, level_event }, addr(1));
        assert!(
            sends
                .iter()
                .any(|x| matches!(x.packet, Outbound::ServerAck { ack } if ack == event_id)),
            "acked, applied or not"
        );
    };
    let (drained, event) = drain(&mut s);
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    // Its client applied the drain after every report it sent before.
    applied(&mut s, 2, event);
    vehicle_frame(&mut s, addr(1), vid, st);
    assert!(
        vehicle_deaths(&die(&mut s, addr(1), 3, vid, 0, VEHICLE_DEATH_DROWNED)).is_empty(),
        "drowned on a drained seabed its client has"
    );
    // Its client has not applied the levels since: a report may come from under the game's sea.
    s.api().reset_sea_level(drained).expect("known");
    drain(&mut s);
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    // Naming a level never sent, or one applied before, moves nothing on.
    applied(&mut s, 4, u32::MAX);
    applied(&mut s, 5, event);
    s.advance(Duration::from_secs(10));
    vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(
        vehicle_deaths(&die(&mut s, addr(1), 6, vid, 0, VEHICLE_DEATH_DROWNED)).len(),
        1,
        "drowned just before the sea drained"
    );
}

#[test]
fn a_drowned_vehicle_is_a_wreck_that_keeps_its_health_and_shows_as_drowned() {
    use crate::protocol::{VEHICLE_DEATH_DROWNED, VEHICLE_DEATH_EXPLODED};
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    let _tok_b = join(&mut s, addr(2)).token; // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let spawn = s.api().spawn_point().pos;
    let mut st = driving_state(spawn);
    st.health = 700.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    assert!(
        vehicle_deaths(&die(&mut s, addr(1), 2, vid, 0, VEHICLE_DEATH_DROWNED)).is_empty(),
        "drowned on a street"
    );
    // A raised sea floods only the ground under the game's sea, which the street is not.
    let (flood, _) = s
        .api()
        .set_sea_level(crate::sdk::SeaLevelParams {
            level: 15.0,
            scope: WorldScope::default(),
        })
        .expect("valid");
    vehicle_frame(&mut s, addr(1), vid, st);
    assert!(
        vehicle_deaths(&die(&mut s, addr(1), 3, vid, 0, VEHICLE_DEATH_DROWNED)).is_empty(),
        "drowned on a street by a flood"
    );
    s.api().reset_sea_level(flood).expect("known");
    st.pos = [spawn[0], spawn[1], 1.0];
    vehicle_frame(&mut s, addr(1), vid, st);

    // An unknown cause is dropped; drowning reaches everyone with its cause.
    assert!(vehicle_deaths(&die(&mut s, addr(1), 4, vid, 0, 7)).is_empty());
    let sends = die(&mut s, addr(1), 5, vid, 0, VEHICLE_DEATH_DROWNED);
    let causes: Vec<u8> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleDeath { cause, .. } => Some(cause),
            _ => None,
        })
        .collect();
    assert_eq!(causes, vec![VEHICLE_DEATH_DROWNED; 2]);
    assert_eq!(
        drain!(s, VehicleDeath),
        vec![VehicleDeath {
            vehicle: VehicleId(vid),
            cause: VehicleDeathCause::Drowned,
            killer: None,
        }]
    );
    let view = s.api().vehicle(VehicleId(vid)).unwrap();
    assert!(view.wrecked);
    assert_eq!(view.health, 700.0);

    // It stays dead: no explosion after it; a late observer is shown a drowned wreck; a respawn clears it.
    assert!(vehicle_deaths(&die(&mut s, addr(1), 4, vid, 0, VEHICLE_DEATH_EXPLODED)).is_empty());
    assert!(s.api().vehicle_drowned(VehicleId(vid)));
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert!(sends.iter().any(|x| matches!(
        x.packet,
        Outbound::VehicleSync {
            active: true,
            wrecked: false,
            drowned: false,
            epoch: 1,
            ..
        }
    )));
}

#[test]
fn vehicle_params_reach_everyone_lock_refuses_entry_and_only_the_driver_controls() {
    use crate::protocol::{
        OCCUPANCY_DENY, VEHICLE_CONTROL_LIGHTS, VEHICLE_PARAM_ENGINE, VEHICLE_PARAM_LIGHTS, VEHICLE_PARAM_LOCKED,
    };
    use crate::sdk::{VehicleControlRequest, VehicleDoor, VehicleParam};
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let params_to = |sends: &[Send]| -> Vec<(SocketAddr, u16, u8, u8)> {
        let mut v: Vec<_> = sends
            .iter()
            .filter_map(|x| match x.packet {
                Outbound::VehicleParams {
                    vehicle_id,
                    params,
                    doors,
                    doors_set,
                    ..
                } if vehicle_id == vid => Some((x.to[0], params, doors, doors_set)),
                _ => None,
            })
            .collect();
        v.sort_by_key(|p| p.0);
        v
    };
    let control = |s: &mut Session, a: SocketAddr, event_id: u32, value: bool| {
        s.handle(
            Inbound::VehicleControl {
                event_id,
                vehicle_id: vid,
                control: VEHICLE_CONTROL_LIGHTS,
                value,
            },
            a,
        )
    };

    // Only the driver's key is a request; nothing changes until it is applied.
    control(&mut s, addr(2), 1, true);
    assert!(drain!(s, VehicleControl).is_empty());
    control(&mut s, addr(1), 2, true);
    assert_eq!(
        drain!(s, VehicleControl),
        vec![VehicleControlRequest {
            vehicle: VehicleId(vid),
            player: PlayerId(0),
            param: VehicleParam::Lights,
            on: true,
        }]
    );
    assert!(!s.api().vehicle(VehicleId(vid)).unwrap().lights);

    // A param change goes to everyone with the whole state; a door command names the door it moved.
    let sends = s
        .api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Engine, true)
        .unwrap();
    assert_eq!(
        params_to(&sends),
        vec![
            (addr(1), VEHICLE_PARAM_ENGINE, 0, 0),
            (addr(2), VEHICLE_PARAM_ENGINE, 0, 0)
        ]
    );
    let sends = s
        .api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Door(VehicleDoor::Boot), true)
        .unwrap();
    assert_eq!(params_to(&sends)[0], (addr(1), VEHICLE_PARAM_ENGINE, 0b10, 0b10));
    s.api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Lights, true)
        .unwrap();
    let view = s.api().vehicle(VehicleId(vid)).unwrap();
    assert!(view.engine && view.lights && !view.locked);
    assert_eq!(view.doors_open, [false, true, false, false, false, false]);

    // A locked vehicle refuses a player's own entry, not a server put.
    s.api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Locked, true)
        .unwrap();
    let sends = enter(&mut s, addr(2), 2, vid, 1);
    assert!(occupancy(&sends).contains(&(addr(2), 1, 1, OCCUPANCY_DENY)));
    assert!(s.api().put_player_in_vehicle(PlayerId(1), VehicleId(vid), 1).is_ok());

    // A respawn is a new life with the default params: switched off, doors shut, unlocked, so a player gets in.
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert!(sends.iter().any(|x| matches!(
        x.packet,
        Outbound::VehicleSync {
            active: true,
            epoch: 1,
            params: 0,
            doors: 0,
            ..
        }
    )));
    let view = s.api().vehicle(VehicleId(vid)).unwrap();
    assert!(!view.engine && !view.lights && !view.locked);
    let sends = enter(&mut s, addr(2), 3, vid, 1);
    assert!(
        occupancy(&sends).contains(&(addr(2), 1, 1, OCCUPANCY_ENTER)),
        "got {:?}",
        occupancy(&sends)
    );
    let _ = (VEHICLE_PARAM_LIGHTS, VEHICLE_PARAM_LOCKED);
}

// A vehicle of `model` at the default spawn, streamed to every join().token'd player.
fn vehicle_at_spawn(s: &mut Session, model: u16) -> u32 {
    let pos = s.api().spawn_point().pos;
    vehicle_of_at(s, model, pos)
}

// The (recipient, params) of every VehicleParams of `vid` in `sends`, by recipient.
fn vehicle_params_of(sends: &[Send], vid: u32) -> Vec<(SocketAddr, u16)> {
    let mut v: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleParams { vehicle_id, params, .. } if vehicle_id == vid => Some((x.to[0], params)),
            _ => None,
        })
        .collect();
    v.sort_by_key(|p| p.0);
    v
}

#[test]
fn a_seat_request_waits_for_the_gamemode_and_an_invalid_one_is_denied_at_once() {
    use crate::protocol::{OCCUPANCY_DENY, OCCUPANCY_ENTER};
    use crate::sdk::VehicleParam;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);

    // A free seat: nothing moves until the request is resolved.
    assert!(occupancy(&request_enter(&mut s, addr(1), 1, vid, 0)).is_empty());
    let requests = drain!(s, VehicleEnter);
    assert_eq!(
        requests,
        vec![VehicleEnterRequest {
            vehicle: VehicleId(vid),
            player: PlayerId(0),
            seat: 0,
            jacked: None,
            epoch: 0,
        }]
    );
    assert_eq!(s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)), None);

    // A handler refused: only the requester hears, nobody sits, no enter event.
    assert_eq!(
        occupancy(&s.api().resolve_vehicle_enter(requests[0], false)),
        vec![(addr(1), 0, 0, OCCUPANCY_DENY)]
    );
    assert_eq!(s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)), None);
    assert!(drain!(s, VehicleChange).is_empty());

    // Allowed: everyone sees the enter, and the enter event follows.
    request_enter(&mut s, addr(1), 2, vid, 0);
    let request = drain!(s, VehicleEnter)[0];
    let mut got = occupancy(&s.api().resolve_vehicle_enter(request, true));
    got.sort_by_key(|o| o.0.port());
    assert_eq!(
        got,
        vec![(addr(1), 0, 0, OCCUPANCY_ENTER), (addr(2), 0, 0, OCCUPANCY_ENTER)]
    );
    assert_eq!(drain!(s, VehicleChange).len(), 1);

    // A seat taken meanwhile is denied on resolution.
    request_enter(&mut s, addr(2), 1, vid, 1);
    let request = drain!(s, VehicleEnter)[0];
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(vid), 1)
        .expect("put");
    s.api().remove_player_from_vehicle(PlayerId(1)).expect("remove");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 1)
        .expect("move A");
    assert_eq!(
        occupancy(&s.api().resolve_vehicle_enter(request, true)),
        vec![(addr(2), 1, 1, OCCUPANCY_DENY)]
    );

    // A request the core refuses never reaches the gamemode: a locked vehicle, a seat the model lacks, another address.
    s.api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Locked, true)
        .unwrap();
    assert_eq!(
        occupancy(&request_enter(&mut s, addr(2), 2, vid, 0)),
        vec![(addr(2), 1, 0, OCCUPANCY_DENY)]
    );
    s.api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Locked, false)
        .unwrap();
    assert_eq!(
        occupancy(&request_enter(&mut s, addr(2), 3, vid, 5)),
        vec![(addr(2), 1, 5, OCCUPANCY_DENY)]
    );
    assert!(request_enter(&mut s, addr(9), 4, vid, 0).is_empty());
    assert!(drain!(s, VehicleEnter).is_empty());

    // A handler that locks the vehicle for the player, or removes it, refuses the request it lets through.
    request_enter(&mut s, addr(2), 4, vid, 0);
    let request = drain!(s, VehicleEnter)[0];
    s.api()
        .set_player_vehicle_params(
            VehicleId(vid),
            PlayerId(1),
            crate::sdk::PlayerVehicleParams {
                locked: Some(true),
                objective: false,
            },
        )
        .unwrap();
    assert_eq!(
        occupancy(&s.api().resolve_vehicle_enter(request, true)),
        vec![(addr(2), 1, 0, OCCUPANCY_DENY)]
    );
    s.api()
        .set_player_vehicle_params(VehicleId(vid), PlayerId(1), Default::default())
        .unwrap();
    request_enter(&mut s, addr(2), 5, vid, 0);
    let request = drain!(s, VehicleEnter)[0];
    s.api().remove_vehicle(VehicleId(vid)).unwrap();
    assert_eq!(
        occupancy(&s.api().resolve_vehicle_enter(request, true)),
        vec![(addr(2), 1, 0, OCCUPANCY_DENY)]
    );
    assert_eq!(s.api().player_vehicle(PlayerId(1)).map(|(v, seat)| (v.0, seat)), None);
}

#[test]
fn a_players_own_lock_and_objective_reach_that_player_only_and_go_with_a_respawn_or_its_leave() {
    use crate::protocol::{OCCUPANCY_DENY, OCCUPANCY_ENTER, VEHICLE_PARAM_LOCKED, VEHICLE_PARAM_OBJECTIVE};
    use crate::sdk::{PlayerVehicleParams, VehicleParam};
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    let mine = |locked, objective| PlayerVehicleParams { locked, objective };

    // Locked for B alone: only B hears it, B is refused, A gets in.
    let sends = s
        .api()
        .set_player_vehicle_params(VehicleId(vid), PlayerId(1), mine(Some(true), true))
        .unwrap();
    assert_eq!(
        vehicle_params_of(&sends, vid),
        vec![(addr(2), VEHICLE_PARAM_LOCKED | VEHICLE_PARAM_OBJECTIVE)]
    );
    assert_eq!(s.api().vehicle_locked_for(VehicleId(vid), PlayerId(1)), Ok(true));
    assert_eq!(s.api().vehicle_locked_for(VehicleId(vid), PlayerId(0)), Ok(false));
    assert_eq!(
        s.api().vehicle_locked_for(VehicleId(vid), PlayerId(9)),
        Err(crate::sdk::ApiError::PlayerNotFound(PlayerId(9)))
    );
    assert_eq!(
        s.api().vehicle_objective(VehicleId(vid), PlayerId(9)),
        Err(crate::sdk::ApiError::PlayerNotFound(PlayerId(9)))
    );
    // The same params again send nothing.
    assert!(
        s.api()
            .set_player_vehicle_params(VehicleId(vid), PlayerId(1), mine(Some(true), true))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        occupancy(&enter(&mut s, addr(2), 1, vid, 1)),
        vec![(addr(2), 1, 1, OCCUPANCY_DENY)]
    );
    assert!(occupancy(&enter(&mut s, addr(1), 1, vid, 0)).contains(&(addr(1), 0, 0, OCCUPANCY_ENTER)));

    // A vehicle-wide change keeps each player's own view of the lock.
    let sends = s
        .api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Lights, true)
        .unwrap();
    let lights = crate::protocol::VEHICLE_PARAM_LIGHTS;
    assert_eq!(
        vehicle_params_of(&sends, vid),
        vec![
            (addr(1), lights),
            (addr(2), lights | VEHICLE_PARAM_LOCKED | VEHICLE_PARAM_OBJECTIVE)
        ]
    );

    // Unlocked for B on a locked vehicle: B gets in, the vehicle stays locked to others.
    s.api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Locked, true)
        .unwrap();
    s.api()
        .set_player_vehicle_params(VehicleId(vid), PlayerId(1), mine(Some(false), false))
        .unwrap();
    assert!(occupancy(&enter(&mut s, addr(2), 2, vid, 1)).contains(&(addr(2), 1, 1, OCCUPANCY_ENTER)));

    // Unknown vehicle or player.
    assert_eq!(
        s.api()
            .set_player_vehicle_params(VehicleId(vid + 100), PlayerId(1), mine(None, true)),
        Err(crate::sdk::ApiError::VehicleNotFound(VehicleId(vid + 100)))
    );
    assert_eq!(
        s.api()
            .set_player_vehicle_params(VehicleId(vid), PlayerId(9), mine(None, true)),
        Err(crate::sdk::ApiError::PlayerNotFound(PlayerId(9)))
    );

    // A respawn clears them: the show carries the vehicle's own lock to B.
    s.api()
        .set_player_vehicle_params(VehicleId(vid), PlayerId(1), mine(Some(false), true))
        .unwrap();
    s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert_eq!(
        s.api().player_vehicle_params(VehicleId(vid), PlayerId(1)),
        PlayerVehicleParams::default()
    );

    // A leave clears them: a reused id does not inherit them.
    s.api()
        .set_player_vehicle_params(VehicleId(vid), PlayerId(1), mine(Some(true), true))
        .unwrap();
    s.closed(addr(2));
    join(&mut s, addr(3)); // id 1 again
    assert_eq!(
        s.api().player_vehicle_params(VehicleId(vid), PlayerId(1)),
        PlayerVehicleParams::default()
    );
}

#[test]
fn the_show_carries_the_recipients_own_params_and_the_alarm() {
    use crate::protocol::{VEHICLE_PARAM_ALARM, VEHICLE_PARAM_LOCKED, VEHICLE_PARAM_OBJECTIVE};
    use crate::sdk::{PlayerVehicleParams, VehicleParam};
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    let far = offset_from_spawn(&mut s, 500.0);
    sync_pos(&mut s, 2, addr(2), far);
    s.tick();
    assert!(!s.api().is_vehicle_streamed(PlayerId(1), VehicleId(vid)));

    s.api()
        .set_player_vehicle_params(
            VehicleId(vid),
            PlayerId(1),
            PlayerVehicleParams {
                locked: Some(true),
                objective: true,
            },
        )
        .unwrap();
    let sends = s
        .api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Alarm, true)
        .unwrap();
    assert_eq!(vehicle_params_of(&sends, vid), vec![(addr(1), VEHICLE_PARAM_ALARM)]);
    // The same state again sends nothing.
    assert!(
        s.api()
            .set_vehicle_param(VehicleId(vid), VehicleParam::Alarm, true)
            .unwrap()
            .is_empty()
    );
    assert!(s.api().vehicle(VehicleId(vid)).unwrap().alarm);

    let spawn = s.api().spawn_point().pos;
    sync_pos(&mut s, 3, addr(2), spawn);
    let sends = s.tick();
    let shown: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleSync {
                vehicle_id,
                active: true,
                params,
                ..
            } if vehicle_id == vid && x.to[0] == addr(2) => Some(params),
            _ => None,
        })
        .collect();
    assert_eq!(
        shown,
        vec![VEHICLE_PARAM_ALARM | VEHICLE_PARAM_LOCKED | VEHICLE_PARAM_OBJECTIVE]
    );

    // A respawn silences the alarm.
    s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert!(!s.api().vehicle(VehicleId(vid)).unwrap().alarm);
}

#[test]
fn the_siren_is_the_pilots_switch_on_a_vehicle_that_has_one_and_a_gamemode_switch_holds() {
    use crate::protocol::{VEHICLE_FLAG_SIREN, VEHICLE_PARAM_HAS_SIREN, VEHICLE_PARAM_SIREN};
    use crate::sdk::VehicleParam;
    let mut s = session();
    let tok_a = join(&mut s, addr(1)).token; // id 0, the pilot
    let tok_b = join(&mut s, addr(2)).token; // id 1, a passenger
    let police = vehicle_at_spawn(&mut s, 596);
    let infernus = infernus_at_spawn(&mut s);
    assert!(s.api().vehicle(VehicleId(police)).unwrap().has_siren);
    assert!(!s.api().vehicle(VehicleId(infernus)).unwrap().has_siren);
    // The relayed (siren, siren_rev) of a frame; each frame gets a fresh frame and siren switch allowance (a syncer
    // and a pilot of one vehicle share the first; the second is the subject of its own test).
    let frame = |s: &mut Session, a: SocketAddr, vid: u32, on: bool, rev: u16| {
        let mut st = driving_state(s.api().spawn_point().pos);
        st.flags = if on { VEHICLE_FLAG_SIREN } else { 0 };
        st.siren_rev = rev;
        s.advance(Duration::from_secs(1));
        vehicle_frame(s, a, vid, st).iter().find_map(|x| match &x.packet {
            Outbound::RemoteVehicleFrame { state, .. } => {
                Some((state.flags & VEHICLE_FLAG_SIREN != 0, state.siren_rev))
            }
            _ => None,
        })
    };
    let params_rev = |sends: &[Send], vid: u32| {
        sends
            .iter()
            .filter_map(|x| match x.packet {
                Outbound::VehicleParams {
                    vehicle_id,
                    params,
                    siren_rev,
                    ..
                } if vehicle_id == vid => Some((x.to[0], params, siren_rev)),
                _ => None,
            })
            .collect::<std::collections::BTreeSet<_>>()
    };

    // Without a driver its syncer's frame carries the server's.
    let syncer = s.api().vehicle_syncer(VehicleId(police)).map(|p| p.0).expect("synced");
    let (_, addr_s) = if syncer == 0 {
        (tok_a, addr(1))
    } else {
        (tok_b, addr(2))
    };
    assert_eq!(frame(&mut s, addr_s, police, true, 0), Some((false, 0)));
    assert!(!s.api().vehicle(VehicleId(police)).unwrap().siren);

    // No siren: refused, and a frame cannot switch one on.
    assert_eq!(
        s.api()
            .set_vehicle_param(VehicleId(infernus), VehicleParam::Siren, true),
        Err(crate::sdk::ApiError::VehicleNoSiren(VehicleId(infernus)))
    );
    enter(&mut s, addr(1), 1, infernus, 0);
    assert_eq!(frame(&mut s, addr(1), infernus, true, 0), Some((false, 0)));
    s.api().remove_player_from_vehicle(PlayerId(0)).unwrap();

    // The pilot's frame switches it; a passenger's frame is not taken.
    enter(&mut s, addr(1), 2, police, 0);
    enter(&mut s, addr(2), 1, police, 1);
    assert_eq!(frame(&mut s, addr(2), police, true, 0), None);
    assert!(!s.api().vehicle(VehicleId(police)).unwrap().siren);
    assert_eq!(frame(&mut s, addr(1), police, true, 0), Some((true, 0)));
    assert!(s.api().vehicle(VehicleId(police)).unwrap().siren);

    // A gamemode switch reaches everyone with its revision; the pilot's frames from before it (off, then on) do not
    // undo it, whatever they show.
    let sends = s
        .api()
        .set_vehicle_param(VehicleId(police), VehicleParam::Siren, false)
        .unwrap();
    assert_eq!(
        params_rev(&sends, police),
        [
            (addr(1), VEHICLE_PARAM_HAS_SIREN, 1),
            (addr(2), VEHICLE_PARAM_HAS_SIREN, 1)
        ]
        .into()
    );
    assert_eq!(frame(&mut s, addr(1), police, false, 0), Some((false, 1)));
    assert_eq!(frame(&mut s, addr(1), police, true, 0), Some((false, 1)));
    assert!(!s.api().vehicle(VehicleId(police)).unwrap().siren);
    // A frame of a copy that took it switches again.
    assert_eq!(frame(&mut s, addr(1), police, true, 1), Some((true, 1)));

    // Taking the siren away switches it off for good; giving one to another model is a switch of its own.
    let sends = s.api().set_vehicle_has_siren(VehicleId(police), false).unwrap();
    assert_eq!(
        params_rev(&sends, police)
            .iter()
            .map(|&(_, params, rev)| (params & (VEHICLE_PARAM_SIREN | VEHICLE_PARAM_HAS_SIREN), rev))
            .collect::<Vec<_>>(),
        vec![(0, 2), (0, 2)]
    );
    assert_eq!(frame(&mut s, addr(1), police, true, 2), Some((false, 2)));
    s.api().remove_player_from_vehicle(PlayerId(0)).unwrap();
    s.api().remove_player_from_vehicle(PlayerId(1)).unwrap();
    s.api().set_vehicle_has_siren(VehicleId(infernus), true).unwrap();
    enter(&mut s, addr(1), 3, infernus, 0);
    assert_eq!(frame(&mut s, addr(1), infernus, true, 0), Some((false, 1)));
    assert_eq!(frame(&mut s, addr(1), infernus, true, 1), Some((true, 1)));

    // A respawn switches it off and keeps the given siren.
    s.api().respawn_vehicle(VehicleId(infernus)).expect("respawn");
    let view = s.api().vehicle(VehicleId(infernus)).unwrap();
    assert!(view.has_siren && !view.siren);
}

#[test]
fn the_pilots_siren_switches_past_a_few_a_second_wait_for_a_later_frame() {
    use crate::protocol::VEHICLE_FLAG_SIREN;
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the pilot
    let police = vehicle_at_spawn(&mut s, 596);
    let ranger = vehicle_at_spawn(&mut s, 599);
    enter(&mut s, addr(1), 1, police, 0);
    let switch_rev = |s: &mut Session, vid: u32, on: bool, rev: u16| {
        let mut st = driving_state(s.api().spawn_point().pos);
        st.flags = if on { VEHICLE_FLAG_SIREN } else { 0 };
        st.siren_rev = rev;
        s.advance(Duration::from_millis(33)); // the pilot's frame pace
        vehicle_frame(s, addr(1), vid, st);
        s.api().vehicle(VehicleId(vid)).unwrap().siren
    };
    let switch = |s: &mut Session, vid: u32, on: bool| switch_rev(s, vid, on, 0);
    // Two at once; the next waits, also in another vehicle, and a frame after the allowance came back takes it.
    assert!(switch(&mut s, police, true));
    assert!(!switch(&mut s, police, false));
    assert!(!switch(&mut s, police, true));
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    enter(&mut s, addr(1), 2, ranger, 0);
    assert!(!switch(&mut s, ranger, true));
    s.advance(Duration::from_millis(250));
    assert!(switch(&mut s, ranger, true));
    // A frame that keeps it as it is spends nothing, nor does one that crossed a gamemode switch.
    assert!(switch(&mut s, ranger, true));
    s.advance(Duration::from_millis(250));
    s.api()
        .set_vehicle_param(VehicleId(ranger), crate::sdk::VehicleParam::Siren, false)
        .unwrap();
    assert!(!switch_rev(&mut s, ranger, true, 0));
    assert!(switch_rev(&mut s, ranger, true, 1));
}

#[test]
fn a_siren_is_given_only_to_a_model_that_sounds_one() {
    let mut s = session();
    join(&mut s, addr(1));
    for (model, sounds) in [
        (411, true),  // a car
        (522, true),  // a motorbike
        (539, true),  // the Vortex
        (430, false), // the Predator boat, no siren of its own either
        (473, false), // a boat
        (487, false), // a helicopter
        (441, false), // an RC model
        (435, false), // a trailer
    ] {
        let vid = vehicle_at_spawn(&mut s, model);
        assert!(!s.api().vehicle(VehicleId(vid)).unwrap().has_siren, "model {model}");
        let given = s.api().set_vehicle_has_siren(VehicleId(vid), true).map(|_| ());
        if sounds {
            assert_eq!(given, Ok(()), "model {model}");
        } else {
            assert_eq!(
                given,
                Err(crate::sdk::ApiError::VehicleSirenUnsupported(VehicleId(vid))),
                "model {model}"
            );
            assert_eq!(s.api().set_vehicle_has_siren(VehicleId(vid), false).map(|_| ()), Ok(()));
        }
    }
}

// The parts of every VehicleTuning of `vid` in `sends`, with its recipients.
fn tuning_of(sends: &[Send], vid: u32) -> Vec<(Vec<SocketAddr>, [u16; crate::protocol::VEHICLE_COMPONENT_SLOTS])> {
    sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleTuning {
                vehicle_id, components, ..
            } if vehicle_id == vid => Some((x.to.clone(), components)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_part_its_model_takes_reaches_everyone_and_replaces_its_kind() {
    use crate::sdk::ApiError;
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let landstalker = VehicleId(vehicle_at_spawn(&mut s, 400));
    s.tick();

    // Not on its list: refused, nothing sent.
    assert_eq!(
        s.api().add_vehicle_component(landstalker, 1000).map(|_| ()),
        Err(ApiError::VehicleComponentUnfit(landstalker, 1000))
    );
    let sends = s.api().add_vehicle_component(landstalker, 1010).unwrap();
    let sent = tuning_of(&sends, landstalker.0);
    assert_eq!(sent.len(), 2, "both players see it");
    assert_eq!(sent[0].1[8], 1010, "nitro is its kind 8");
    // An exhaust replaces the exhaust; the same part again changes nothing.
    s.api().add_vehicle_component(landstalker, 1020).unwrap();
    let sends = s.api().add_vehicle_component(landstalker, 1021).unwrap();
    assert_eq!(tuning_of(&sends, landstalker.0)[0].1[13], 1021);
    assert!(s.api().add_vehicle_component(landstalker, 1021).unwrap().is_empty());
    let mut parts = s.api().vehicle(landstalker).unwrap().components.to_vec();
    parts.retain(|&c| c != 0);
    assert_eq!(parts, vec![1010, 1021]);

    assert_eq!(
        s.api().remove_vehicle_component(landstalker, 1020).map(|_| ()),
        Err(ApiError::VehicleNoComponent(landstalker, 1020))
    );
    let sends = s.api().remove_vehicle_component(landstalker, 1010).unwrap();
    assert_eq!(tuning_of(&sends, landstalker.0)[0].1[8], 0);

    // A boat takes nothing.
    let boat = VehicleId(vehicle_at_spawn(&mut s, 430));
    assert_eq!(
        s.api().add_vehicle_component(boat, 1010).map(|_| ()),
        Err(ApiError::VehicleComponentUnfit(boat, 1010))
    );
}

#[test]
fn paintjob_plate_dirt_and_taxi_light_are_checked() {
    use crate::sdk::ApiError;
    let mut s = session();
    join(&mut s, addr(1));
    let remington = VehicleId(vehicle_at_spawn(&mut s, 534));
    let landstalker = VehicleId(vehicle_at_spawn(&mut s, 400));
    let taxi = VehicleId(vehicle_at_spawn(&mut s, 420));
    s.tick();

    assert!(s.api().set_vehicle_paintjob(remington, Some(2)).is_ok());
    assert_eq!(
        s.api().set_vehicle_paintjob(remington, Some(3)).map(|_| ()),
        Err(ApiError::VehicleNoPaintjob(remington, 3))
    );
    assert_eq!(
        s.api().set_vehicle_paintjob(landstalker, Some(0)).map(|_| ()),
        Err(ApiError::VehicleNoPaintjob(landstalker, 0))
    );
    assert_eq!(s.api().vehicle(remington).unwrap().paintjob, Some(2));
    assert!(s.api().set_vehicle_paintjob(remington, None).is_ok());

    for bad in ["", "TOOLONG99", "dlmp", "A_B"] {
        assert_eq!(
            s.api().set_vehicle_plate(landstalker, Some(bad)).map(|_| ()),
            Err(ApiError::InvalidVehiclePlate),
            "plate {bad:?}"
        );
    }
    assert!(s.api().set_vehicle_plate(landstalker, Some("DLMP 1")).is_ok());
    assert_eq!(s.api().vehicle(landstalker).unwrap().plate, Some(*b"DLMP 1  "));

    assert_eq!(
        s.api().set_vehicle_dirt(landstalker, 16).map(|_| ()),
        Err(ApiError::InvalidVehicleDirt(16))
    );
    assert!(s.api().set_vehicle_dirt(landstalker, 15).is_ok());

    assert_eq!(
        s.api().set_vehicle_taxi_light(landstalker, true).map(|_| ()),
        Err(ApiError::VehicleNotTaxi(landstalker))
    );
    let sends = s.api().set_vehicle_taxi_light(taxi, true).unwrap();
    assert!(sends.iter().any(|x| matches!(
        x.packet,
        Outbound::VehicleTuning { vehicle_id, flags, .. }
            if vehicle_id == taxi.0 && flags == crate::protocol::VEHICLE_TUNING_TAXI_LIGHT
    )));
}

// The nitro charges every VehicleTuning of `vid` in `sends` carries.
fn nitro_sent(sends: &[Send], vid: u32) -> Vec<u8> {
    sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleTuning { vehicle_id, nitro, .. } if vehicle_id == vid => Some(nitro),
            _ => None,
        })
        .collect()
}

// Players 0 (driving) and 1 by a Landstalker at the spawn: (session, driver's token, bystander's token, vehicle).
fn nitro_setup() -> (Session, u64, u64, u32) {
    let mut s = session();
    let tok_a = join(&mut s, addr(1)).token;
    let tok_b = join(&mut s, addr(2)).token;
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), at);
    let vid = vehicle_of(&mut s, 400, at);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    (s, tok_a, tok_b, vid)
}

// The relayed state and the sends of the driver's frame with nitro level `nitro`.
fn nitro_frame(s: &mut Session, a: SocketAddr, vid: u32, nitro: f32) -> (VehicleState, Vec<Send>) {
    let mut state = driving_state(s.api().vehicle(VehicleId(vid)).unwrap().pos);
    state.nitro = nitro;
    let sends = vehicle_frame(s, a, vid, state);
    (relayed_state(&sends), sends)
}

#[test]
fn nitro_burns_only_with_the_part_one_charge_each_time_and_goes_with_the_last() {
    let (mut s, _, _, vid) = nitro_setup();
    assert_eq!(
        nitro_frame(&mut s, addr(1), vid, -0.1).0.nitro,
        1.0,
        "no part, no nitro"
    );

    s.api().add_vehicle_component(VehicleId(vid), 1009).unwrap();
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().nitro, 2, "the part comes full");
    let burning = |s: &mut Session| s.api().vehicle(VehicleId(vid)).unwrap().nitro_burning;
    assert!(!burning(&mut s));
    let (st, sends) = nitro_frame(&mut s, addr(1), vid, -0.01);
    assert_eq!(st.nitro, -0.01);
    assert!(burning(&mut s));
    assert_eq!(
        nitro_sent(&sends, vid),
        vec![1, 1],
        "lighting it spends a charge, the driver hears too"
    );
    let (st, sends) = nitro_frame(&mut s, addr(1), vid, -0.5);
    assert_eq!(
        (st.nitro, nitro_sent(&sends, vid).len()),
        (-0.5, 0),
        "the same charge burns on"
    );
    let (st, sends) = nitro_frame(&mut s, addr(1), vid, 0.2);
    assert_eq!((st.nitro, nitro_sent(&sends, vid).len()), (0.2, 0), "refilling");
    assert!(!burning(&mut s));
    // The next charge lights only once the tank has had time to refill.
    let (st, sends) = nitro_frame(&mut s, addr(1), vid, -0.01);
    assert_eq!((st.nitro, nitro_sent(&sends, vid).len()), (0.2, 0), "not refilled yet");
    assert!(!burning(&mut s), "a charge the server did not take does not burn");
    s.advance(Duration::from_secs(20));
    assert_eq!(nitro_frame(&mut s, addr(1), vid, -0.01).0.nitro, -0.01);
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().nitro, 0);
    assert!(burning(&mut s));

    // The last charge burnt out: the part goes.
    let (st, sends) = nitro_frame(&mut s, addr(1), vid, 0.01);
    assert_eq!(st.nitro, 1.0);
    assert_eq!(tuning_of(&sends, vid)[0].1[crate::vehicle_tuning::NITRO_KIND], 0);
    assert_eq!(nitro_frame(&mut s, addr(1), vid, -0.1).0.nitro, 1.0);
    assert!(!burning(&mut s));
}

#[test]
fn nitro_left_burning_without_frames_burns_out_in_its_time() {
    let (mut s, _, _, vid) = nitro_setup();
    s.api().add_vehicle_component(VehicleId(vid), 1010).unwrap();
    nitro_frame(&mut s, addr(1), vid, -0.1);
    s.advance(Duration::from_secs(20));
    assert!(
        s.api().vehicle(VehicleId(vid)).unwrap().nitro_burning,
        "within a charge"
    );
    s.advance(Duration::from_secs(6));
    assert!(
        !s.api().vehicle(VehicleId(vid)).unwrap().nitro_burning,
        "past the longest charge"
    );
}

#[test]
fn nitro_taken_off_while_burning_stops_burning_at_once() {
    let (mut s, _, _, vid) = nitro_setup();
    s.api().add_vehicle_component(VehicleId(vid), 1010).unwrap();
    nitro_frame(&mut s, addr(1), vid, -0.1);
    assert!(s.api().vehicle(VehicleId(vid)).unwrap().nitro_burning);
    s.api().remove_vehicle_component(VehicleId(vid), 1010).unwrap();
    assert!(
        !s.api().vehicle(VehicleId(vid)).unwrap().nitro_burning,
        "before the next frame"
    );
    s.api().add_vehicle_component(VehicleId(vid), 1010).unwrap();
    assert!(
        !s.api().vehicle(VehicleId(vid)).unwrap().nitro_burning,
        "a part fitted again starts full"
    );
    // The full tank lights at once, a new charge.
    nitro_frame(&mut s, addr(1), vid, -0.1);
    let v = s.api().vehicle(VehicleId(vid)).unwrap();
    assert!(v.nitro_burning);
    assert_eq!(v.nitro, 9);
}

#[test]
fn a_nitro_charge_burns_no_longer_than_it_lasts_and_a_respawn_refills() {
    let (mut s, _, _, vid) = nitro_setup();
    s.api().add_vehicle_component(VehicleId(vid), 1010).unwrap();
    nitro_frame(&mut s, addr(1), vid, -0.1);
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().nitro, 9);
    s.advance(Duration::from_secs(30));
    assert_eq!(
        nitro_frame(&mut s, addr(1), vid, -0.6).0.nitro,
        0.0,
        "burnt out, refilling"
    );
    assert_eq!(nitro_frame(&mut s, addr(1), vid, -0.6).0.nitro, 0.0, "still refilling");
    // Burning on past the refill lights the next charge.
    s.advance(Duration::from_secs(20));
    assert_eq!(nitro_frame(&mut s, addr(1), vid, -0.6).0.nitro, -0.6);
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().nitro, 8);

    s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().nitro, 10);
}

#[test]
fn nitro_and_hydraulics_move_under_their_pilot_only() {
    let (mut s, _, _, vid) = nitro_setup();
    let pos = s.api().vehicle(VehicleId(vid)).unwrap().pos;
    let state = |hydraulics: u16, axes: [i16; 2], nitro: f32| {
        let mut st = driving_state(pos);
        (st.hydraulics, st.hydraulic_axes, st.nitro) = (hydraulics, axes, nitro);
        st
    };
    let st = relayed_state(&vehicle_frame(&mut s, addr(1), vid, state(500, [128, 0], 1.0)));
    assert_eq!(
        (st.hydraulics, st.hydraulic_axes),
        (0, [0, 0]),
        "no part, no hydraulics"
    );
    s.api().add_vehicle_component(VehicleId(vid), 1087).unwrap();
    s.api().add_vehicle_component(VehicleId(vid), 1008).unwrap();
    let st = relayed_state(&vehicle_frame(&mut s, addr(1), vid, state(500, [128, -128], 1.0)));
    assert_eq!((st.hydraulics, st.hydraulic_axes), (500, [128, -128]));

    // Paused: the bystander syncs, but neither raises nor poses the hydraulics, nor lights the nitro.
    let mut f = test_frame();
    f.pos = s.api().vehicle(VehicleId(vid)).unwrap().pos;
    f.paused = true;
    s.handle(Inbound::PlayerSync { seq: 3, frame: f }, addr(1));
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(1)));
    let st = relayed_state(&vehicle_frame(&mut s, addr(2), vid, state(60, [-128, 0], -0.1)));
    assert_eq!((st.hydraulics, st.hydraulic_axes, st.nitro), (500, [0, 0], 1.0));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().nitro, 5);
}

#[test]
fn a_frame_past_the_nitro_or_hydraulics_bounds_is_dropped() {
    let (mut s, _, _, vid) = nitro_setup();
    s.api().add_vehicle_component(VehicleId(vid), 1087).unwrap();
    let pos = s.api().vehicle(VehicleId(vid)).unwrap().pos;
    for (nitro, hydraulics, axes) in [
        (1.5, 0, [0, 0]),
        (-1.5, 0, [0, 0]),
        (1.0, 61, [0, 0]),
        (1.0, 499, [0, 0]),
        (1.0, 505, [0, 0]),
        (1.0, 0, [129, 0]),
    ] {
        let mut st = driving_state(pos);
        (st.nitro, st.hydraulics, st.hydraulic_axes) = (nitro, hydraulics, axes);
        assert!(
            vehicle_frame(&mut s, addr(1), vid, st).is_empty(),
            "{nitro} {hydraulics} {axes:?}"
        );
    }
}

#[test]
fn a_wreck_lights_no_nitro_and_moves_no_hydraulics() {
    let (mut s, _, _, vid) = nitro_setup();
    s.api().add_vehicle_component(VehicleId(vid), 1010).unwrap();
    s.api().add_vehicle_component(VehicleId(vid), 1087).unwrap();
    explode(&mut s, addr(1), 2, vid, 0);
    let mut st = driving_state(s.api().vehicle(VehicleId(vid)).unwrap().pos);
    (st.nitro, st.hydraulics, st.hydraulic_axes) = (-0.1, 500, [128, 0]);
    let st = relayed_state(&vehicle_frame(&mut s, addr(1), vid, st));
    assert_eq!((st.nitro, st.hydraulics, st.hydraulic_axes), (1.0, 0, [0, 0]));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().nitro, 10);
}

// The `VEHICLE_TUNING_*` flags of every VehicleTuning of `vid` in `sends`.
fn tuning_flags_sent(sends: &[Send], vid: u32) -> Vec<u8> {
    sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleTuning { vehicle_id, flags, .. } if vehicle_id == vid => Some(flags),
            _ => None,
        })
        .collect()
}

#[test]
fn held_nitro_burns_while_its_pilot_says_so_and_spends_no_charge() {
    use crate::protocol::VEHICLE_TUNING_NITRO_HOLD;
    let (mut s, _, _, vid) = nitro_setup();
    let v = VehicleId(vid);
    let sends = s.api().set_vehicle_nitro_mode(v, NitroMode::Hold).unwrap();
    assert_eq!(
        tuning_flags_sent(&sends, vid),
        vec![VEHICLE_TUNING_NITRO_HOLD; 2],
        "the mode goes to every copy, without the part too"
    );
    assert_eq!(
        nitro_frame(&mut s, addr(1), vid, -0.1).0.nitro,
        1.0,
        "no part, no nitro"
    );
    s.api().add_vehicle_component(v, 1010).unwrap();
    assert_eq!(s.api().vehicle(v).unwrap().nitro_mode, NitroMode::Hold);
    let burning = |s: &mut Session| s.api().vehicle(v).unwrap().nitro_burning;

    let (st, sends) = nitro_frame(&mut s, addr(1), vid, -0.01);
    assert_eq!(
        (st.nitro, nitro_sent(&sends, vid).len()),
        (-0.01, 0),
        "lit, no charge spent"
    );
    assert!(burning(&mut s));
    assert_eq!(
        nitro_frame(&mut s, addr(1), vid, 1.0).0.nitro,
        1.0,
        "out on the release"
    );
    assert!(!burning(&mut s));
    assert_eq!(
        nitro_frame(&mut s, addr(1), vid, -0.01).0.nitro,
        -0.01,
        "lit again at once: no tank to refill"
    );
    s.advance(Duration::from_secs(60));
    let (st, sends) = nitro_frame(&mut s, addr(1), vid, -0.5);
    assert_eq!(
        (st.nitro, nitro_sent(&sends, vid).len()),
        (-0.5, 0),
        "longer than any charge"
    );
    assert!(burning(&mut s));
    assert_eq!(s.api().vehicle(v).unwrap().nitro, 10);
    assert_eq!(
        s.api().vehicle(v).unwrap().components[crate::vehicle_tuning::NITRO_KIND],
        1010
    );
}

#[test]
fn held_nitro_burns_only_under_a_live_pilot() {
    let (mut s, _, _, vid) = nitro_setup();
    let v = VehicleId(vid);
    s.api().add_vehicle_component(v, 1010).unwrap();
    s.api().set_vehicle_nitro_mode(v, NitroMode::Hold).unwrap();
    nitro_frame(&mut s, addr(1), vid, -0.2);

    // Paused: the bystander syncs, and its copy lights no nitro.
    let mut f = test_frame();
    f.pos = s.api().vehicle(v).unwrap().pos;
    f.paused = true;
    s.handle(Inbound::PlayerSync { seq: 3, frame: f }, addr(1));
    assert_eq!(s.api().vehicle_syncer(v), Some(PlayerId(1)));
    assert!(
        !s.api().vehicle(v).unwrap().nitro_burning,
        "out before any frame of the syncer"
    );
    assert_eq!(nitro_frame(&mut s, addr(2), vid, -0.2).0.nitro, 1.0);
    assert!(!s.api().vehicle(v).unwrap().nitro_burning);
}

#[test]
fn held_nitro_left_burning_goes_out_with_its_driver() {
    let (mut s, _, _, vid) = nitro_setup();
    let v = VehicleId(vid);
    s.api().add_vehicle_component(v, 1010).unwrap();
    s.api().set_vehicle_nitro_mode(v, NitroMode::Hold).unwrap();
    nitro_frame(&mut s, addr(1), vid, -0.2);
    assert!(s.api().vehicle(v).unwrap().nitro_burning);
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: vid,
        },
        addr(1),
    );
    s.tick();
    assert!(!s.api().vehicle(v).unwrap().nitro_burning);
    enter(&mut s, addr(2), 1, vid, 0);
    assert_eq!(s.api().vehicle_occupant(v, 0), Some(PlayerId(1)));
    assert!(
        !s.api().vehicle(v).unwrap().nitro_burning,
        "the next driver holds no key yet"
    );
}

#[test]
fn nitro_back_to_charges_spends_a_charge_to_burn_on() {
    let (mut s, _, _, vid) = nitro_setup();
    let v = VehicleId(vid);
    s.api().add_vehicle_component(v, 1009).unwrap();
    s.api().set_vehicle_nitro_mode(v, NitroMode::Hold).unwrap();
    nitro_frame(&mut s, addr(1), vid, -0.2);
    let sends = s.api().set_vehicle_nitro_mode(v, NitroMode::Charges).unwrap();
    assert_eq!(tuning_flags_sent(&sends, vid), vec![0; 2]);
    let (st, sends) = nitro_frame(&mut s, addr(1), vid, -0.3);
    assert_eq!((st.nitro, nitro_sent(&sends, vid)), (-0.3, vec![1, 1]));
    // The charge burns out in its time, as any.
    s.advance(Duration::from_secs(30));
    assert!(!s.api().vehicle(v).unwrap().nitro_burning);
    assert_eq!(
        nitro_frame(&mut s, addr(1), vid, -0.9).0.nitro,
        0.0,
        "burnt out, refilling"
    );
}

#[test]
fn held_nitro_burning_relays_none_once_back_to_charges_without_one() {
    let (mut s, _, _, vid) = nitro_setup();
    let v = VehicleId(vid);
    s.api().add_vehicle_component(v, 1009).unwrap();
    s.api().set_vehicle_nitro_charges(v, 0).unwrap();
    s.api().set_vehicle_nitro_mode(v, NitroMode::Hold).unwrap();
    assert_eq!(nitro_frame(&mut s, addr(1), vid, -0.2).0.nitro, -0.2);
    s.api().set_vehicle_nitro_mode(v, NitroMode::Charges).unwrap();
    let (st, sends) = nitro_frame(&mut s, addr(1), vid, -1.0);
    assert_eq!(
        (st.nitro, nitro_sent(&sends, vid).len()),
        (1.0, 0),
        "no charge, no burning"
    );
    assert!(!s.api().vehicle(v).unwrap().nitro_burning);
}

#[test]
fn nitro_charges_are_set_only_on_a_vehicle_with_nitro() {
    use crate::protocol::MAX_VEHICLE_NITRO;
    use crate::sdk::ApiError;
    let (mut s, _, _, vid) = nitro_setup();
    let v = VehicleId(vid);
    assert_eq!(
        s.api().set_vehicle_nitro_charges(v, 3).map(|_| ()),
        Err(ApiError::VehicleNoNitro(v))
    );
    s.api().add_vehicle_component(v, 1010).unwrap();
    assert_eq!(
        s.api().set_vehicle_nitro_charges(v, MAX_VEHICLE_NITRO + 1).map(|_| ()),
        Err(ApiError::InvalidVehicleNitro(MAX_VEHICLE_NITRO + 1))
    );
    assert_eq!(
        nitro_sent(&s.api().set_vehicle_nitro_charges(v, 3).unwrap(), vid),
        vec![3, 3]
    );
    assert!(
        s.api().set_vehicle_nitro_charges(v, 3).unwrap().is_empty(),
        "no change, nothing sent"
    );
    // Putting the part on again fills it; taking it off empties it.
    s.api().add_vehicle_component(v, 1010).unwrap();
    assert_eq!(s.api().vehicle(v).unwrap().nitro, 10);
    s.api().remove_vehicle_component(v, 1010).unwrap();
    assert_eq!(s.api().vehicle(v).unwrap().nitro, 0);
}

// The handling mask and values of every VehicleHandling of `vid` in `sends`, with its recipients.
fn handling_of(sends: &[Send], vid: u32) -> Vec<(Vec<SocketAddr>, u32, [f32; crate::protocol::HANDLING_PROPERTIES])> {
    sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleHandling {
                vehicle_id,
                mask,
                values,
                ..
            } if vehicle_id == vid => Some((x.to.clone(), mask, values)),
            _ => None,
        })
        .collect()
}

#[test]
fn handling_set_from_lua_reaches_everyone_and_is_checked() {
    use crate::sdk::ApiError;
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let infernus = VehicleId(vehicle_at_spawn(&mut s, 411));
    s.tick();
    let max_velocity = crate::sdk::vehicle_handling_property("max_velocity").unwrap();
    assert_eq!(
        s.api().vehicle(infernus).unwrap().handling[max_velocity],
        240.0,
        "the model's own"
    );

    let sends = s
        .api()
        .set_vehicle_handling(infernus, max_velocity, Some(300.0))
        .unwrap();
    let sent = handling_of(&sends, infernus.0);
    assert_eq!(sent.len(), 2, "both players get it");
    assert_eq!((sent[0].1, sent[0].2[max_velocity]), (1 << max_velocity, 300.0));
    assert_eq!(s.api().vehicle(infernus).unwrap().handling[max_velocity], 300.0);
    assert!(
        s.api()
            .set_vehicle_handling(infernus, max_velocity, Some(300.0))
            .unwrap()
            .is_empty(),
        "no change"
    );

    // Out of range, half a gear, an unknown property: refused, nothing sent.
    assert_eq!(
        s.api()
            .set_vehicle_handling(infernus, max_velocity, Some(5000.0))
            .map(|_| ()),
        Err(ApiError::InvalidHandlingValue("max_velocity", 5000.0))
    );
    let gears = crate::sdk::vehicle_handling_property("number_of_gears").unwrap();
    assert!(s.api().set_vehicle_handling(infernus, gears, Some(2.5)).is_err());
    assert_eq!(
        s.api().set_vehicle_handling(infernus, 99, Some(1.0)).map(|_| ()),
        Err(ApiError::UnknownHandlingProperty(99))
    );

    // Back to the model's own: the mask is empty again.
    let sends = s.api().set_vehicle_handling(infernus, max_velocity, None).unwrap();
    assert_eq!(handling_of(&sends, infernus.0)[0].1, 0);
    assert_eq!(s.api().vehicle(infernus).unwrap().handling[max_velocity], 240.0);
}

#[test]
fn advanced_handling_is_sent_and_a_broken_suspension_is_refused() {
    use crate::sdk::ApiError;
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    // The Infernus: all-wheel drive, 0.25 / -0.1 m of travel, suspension force 1.2.
    let infernus = VehicleId(vehicle_at_spawn(&mut s, 411));
    s.tick();
    let index = |name| crate::sdk::vehicle_handling_property(name).unwrap();
    let (drive, upper, lower, force, steer) = (
        index("drive_type"),
        index("suspension_upper_limit"),
        index("suspension_lower_limit"),
        index("suspension_force_level"),
        index("steer_rear_wheels"),
    );
    let h = s.api().vehicle(infernus).unwrap().handling;
    assert_eq!((h[drive], h[upper], h[lower], h[steer]), (2.0, 0.25, -0.1, 0.0));

    let sends = s.api().set_vehicle_handling(infernus, drive, Some(1.0)).unwrap();
    let sent = handling_of(&sends, infernus.0);
    assert_eq!(sent.len(), 2, "both players get it");
    assert_eq!((sent[0].1, sent[0].2[drive]), (1 << drive, 1.0));
    assert!(
        s.api().set_vehicle_handling(infernus, drive, Some(3.0)).is_err(),
        "no fourth drive type"
    );
    assert!(
        s.api().set_vehicle_handling(infernus, steer, Some(0.5)).is_err(),
        "half a flag"
    );
    assert!(
        !s.api()
            .set_vehicle_handling(infernus, steer, Some(1.0))
            .unwrap()
            .is_empty()
    );

    // Against the model's lower limit -0.1, then against the gamemode's.
    let refused = Err(ApiError::InvalidHandlingSuspension(infernus));
    assert_eq!(
        s.api().set_vehicle_handling(infernus, upper, Some(-0.095)).map(|_| ()),
        refused
    );
    let sends = s.api().set_vehicle_handling(infernus, upper, Some(0.4)).unwrap();
    assert_eq!(handling_of(&sends, infernus.0)[0].2[upper], 0.4);
    assert_eq!(
        s.api().set_vehicle_handling(infernus, lower, Some(0.395)).map(|_| ()),
        refused
    );
    assert!(s.api().set_vehicle_handling(infernus, lower, Some(0.3)).is_ok());
    // No suspension force below 0.01 while a limit is set; one without a limit keeps any force in range.
    assert_eq!(
        s.api().set_vehicle_handling(infernus, force, Some(0.005)).map(|_| ()),
        refused
    );
    // The model's upper limit 0.25 under the gamemode's lower 0.3: the lower one goes first.
    assert_eq!(s.api().set_vehicle_handling(infernus, upper, None).map(|_| ()), refused);
    assert!(s.api().set_vehicle_handling(infernus, lower, None).is_ok());
    assert!(s.api().set_vehicle_handling(infernus, upper, None).is_ok());
    let sends = s.api().set_vehicle_handling(infernus, force, Some(0.0)).unwrap();
    assert_eq!(handling_of(&sends, infernus.0)[0].2[force], 0.0);
    assert_eq!(
        s.api().set_vehicle_handling(infernus, lower, Some(0.0)).map(|_| ()),
        refused
    );
    let h = s.api().vehicle(infernus).unwrap().handling;
    assert_eq!(
        (h[upper], h[lower], h[force]),
        (0.25, -0.1, 0.0),
        "a refused change changes nothing"
    );
}

#[test]
fn handling_follows_a_show_and_a_respawn_and_a_wreck_keeps_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let vid = vehicle_at_spawn(&mut s, 400);
    s.tick();
    s.api().set_vehicle_handling(VehicleId(vid), 0, Some(2500.0)).unwrap();
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    let sent = handling_of(&sends, vid);
    assert_eq!(
        (sent.len(), sent[0].1, sent[0].2[0]),
        (1, 1, 2500.0),
        "the new life gets it after its show"
    );

    enter(&mut s, addr(1), 1, vid, 0);
    explode(&mut s, addr(1), 2, vid, 1);
    assert_eq!(
        s.api().set_vehicle_handling(VehicleId(vid), 0, Some(900.0)).map(|_| ()),
        Err(crate::sdk::ApiError::VehicleWrecked(VehicleId(vid)))
    );
}

// Everything a newcomer at `a` is sent through its connect and spawn.
fn join_sends(s: &mut Session, a: SocketAddr) -> Vec<Send> {
    let mut sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(a),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        a,
    );
    let (id, _) = match sends[0].packet {
        Outbound::ServerHello { id, token, .. } => (id, token),
        _ => panic!("expected ServerHello"),
    };
    let sp = s.api().spawn_point();
    s.api()
        .spawn_player(PlayerId(id), sp, skin_for(id as usize), variant_for(id as usize))
        .expect("arm connect spawn");
    sends.extend(s.handle(Inbound::RequestSpawn, a));
    sends.extend(s.tick());
    sends
}

#[test]
fn a_model_profile_reaches_every_vehicle_of_the_model_under_their_own() {
    use crate::sdk::{HandlingOwner, HandlingProfile};
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let index = |name| crate::sdk::vehicle_handling_property(name).unwrap();
    let (mass, top) = (index("mass"), index("max_velocity"));
    let first = VehicleId(vehicle_at_spawn(&mut s, 411));
    let second = VehicleId(vehicle_at_spawn(&mut s, 411));
    let other = VehicleId(vehicle_at_spawn(&mut s, 400));
    s.tick();

    let mut profile = HandlingProfile::default();
    profile[mass] = Some(2000.0);
    profile[top] = Some(200.0);
    let sends = s.api().set_model_handling(411, profile, HandlingOwner(1)).unwrap();
    for v in [first, second] {
        let sent = handling_of(&sends, v.0);
        assert_eq!(sent.len(), 2, "both players get vehicle {}", v.0);
        assert_eq!(
            (sent[0].1, sent[0].2[mass], sent[0].2[top]),
            ((1 << mass) | (1 << top), 2000.0, 200.0)
        );
        assert_eq!(s.api().vehicle(v).unwrap().handling[mass], 2000.0);
    }
    assert!(handling_of(&sends, other.0).is_empty(), "another model keeps its own");
    assert_eq!(s.api().model_handling(411).unwrap()[mass], 2000.0);

    // A property set on the vehicle wins; set back to nil it is the model's profile again, not the game's.
    let sends = s.api().set_vehicle_handling(first, mass, Some(900.0)).unwrap();
    assert_eq!(handling_of(&sends, first.0)[0].2[mass], 900.0);
    assert_eq!(s.api().vehicle(second).unwrap().handling[mass], 2000.0);
    let mut own = HandlingProfile::default();
    own[top] = Some(260.0);
    let sends = s.api().set_vehicle_handling_profile(first, own).unwrap();
    let sent = handling_of(&sends, first.0);
    assert_eq!(
        (sent[0].1, sent[0].2[mass], sent[0].2[top]),
        ((1 << mass) | (1 << top), 2000.0, 260.0),
        "a profile on the vehicle replaces what was set on it"
    );
    let sends = s
        .api()
        .set_vehicle_handling_profile(first, HandlingProfile::default())
        .unwrap();
    assert_eq!(handling_of(&sends, first.0)[0].2[top], 200.0);

    // A vehicle created later, a newcomer and a respawn get it too.
    let pos = s.api().spawn_point().pos;
    let (later, sends) = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle");
    assert_eq!(handling_of(&sends, later.0).len(), 2);
    let sends = join_sends(&mut s, addr(3));
    for v in [first, second, later] {
        assert_eq!(
            handling_of(&sends, v.0)[0].2[mass],
            2000.0,
            "newcomer gets vehicle {}",
            v.0
        );
    }
    let sends = s.api().respawn_vehicle(second).expect("respawn");
    assert_eq!(handling_of(&sends, second.0).len(), 3);
    assert_eq!(handling_of(&sends, second.0)[0].2[mass], 2000.0);

    // Without the profile the game's values come back; nothing goes out when nothing was set.
    let sends = s.api().reset_model_handling(411, HandlingOwner(1));
    assert_eq!(handling_of(&sends, first.0)[0].1, 0);
    assert_eq!(s.api().vehicle(later).unwrap().handling[mass], 1400.0);
    assert!(s.api().reset_model_handling(411, HandlingOwner(1)).is_empty());
}

#[test]
fn a_later_model_profile_wins_and_a_reset_brings_back_the_one_before() {
    use crate::sdk::{HandlingOwner, HandlingProfile};
    let mut s = session();
    join(&mut s, addr(1));
    let car = VehicleId(vehicle_at_spawn(&mut s, 411));
    s.tick();
    let mass = crate::sdk::vehicle_handling_property("mass").unwrap();
    let with_mass = |kg| {
        let mut p = HandlingProfile::default();
        p[mass] = Some(kg);
        p
    };
    let (map, race) = (HandlingOwner(1), HandlingOwner(2));
    let mass_now = |s: &mut Session| s.api().vehicle(car).unwrap().handling[mass];

    s.api().set_model_handling(411, with_mass(2000.0), map).unwrap();
    s.api().set_model_handling(411, with_mass(3000.0), race).unwrap();
    assert_eq!(mass_now(&mut s), 3000.0, "the latest wins");
    s.api().set_model_handling(411, with_mass(2500.0), map).unwrap();
    assert_eq!(mass_now(&mut s), 2500.0, "set again, it is the latest");

    // Taking away one under the latest changes nothing anyone sees.
    let sends = s.api().set_model_handling(411, with_mass(2600.0), race).unwrap();
    assert_eq!(handling_of(&sends, car.0)[0].2[mass], 2600.0);
    assert!(s.api().reset_model_handling(411, map).is_empty());
    s.api().set_model_handling(411, with_mass(2500.0), map).unwrap();
    let sends = s.api().reset_model_handlings_of(map);
    assert_eq!(handling_of(&sends, car.0)[0].2[mass], 2600.0, "the one set before");
    s.api().reset_model_handlings_of(race);
    assert_eq!(mass_now(&mut s), 1400.0, "the game's");

    // Profiles are counted over every model and resource.
    for owner in 0..crate::roster::MAX_MODEL_HANDLINGS as u32 {
        s.api()
            .set_model_handling(400, with_mass(1500.0), HandlingOwner(owner))
            .unwrap();
    }
    assert_eq!(
        s.api().set_model_handling(411, with_mass(1500.0), map).map(|_| ()),
        Err(crate::sdk::ApiError::TooManyModelHandlings)
    );
    assert!(
        s.api()
            .set_model_handling(400, with_mass(1600.0), HandlingOwner(0))
            .is_ok(),
        "in place of its own"
    );
}

#[test]
fn a_model_profile_is_checked_whole_against_the_model_and_its_vehicles() {
    use crate::sdk::{ApiError, HandlingOwner, HandlingProfile};
    let mut s = session();
    join(&mut s, addr(1));
    // The Infernus: 0.25 / -0.1 m of travel.
    let car = VehicleId(vehicle_at_spawn(&mut s, 411));
    s.tick();
    let index = |name| crate::sdk::vehicle_handling_property(name).unwrap();
    let (mass, upper, lower, force) = (
        index("mass"),
        index("suspension_upper_limit"),
        index("suspension_lower_limit"),
        index("suspension_force_level"),
    );
    let travel = |up: f32, low: f32| {
        let mut p = HandlingProfile::default();
        p[upper] = Some(up);
        p[lower] = Some(low);
        p
    };
    let (map, race) = (HandlingOwner(1), HandlingOwner(2));

    // A value out of range or a suspension that fails on the model refuses the whole profile.
    let mut bad = travel(0.4, 0.3);
    bad[mass] = Some(2000.0);
    bad[force] = Some(-1.0);
    assert_eq!(
        s.api().set_model_handling(411, bad, map).map(|_| ()),
        Err(ApiError::InvalidHandlingValue("suspension_force_level", -1.0))
    );
    let mut bad = travel(0.1, 0.095);
    bad[mass] = Some(2000.0);
    assert_eq!(
        s.api().set_model_handling(411, bad, map).map(|_| ()),
        Err(ApiError::InvalidModelHandlingSuspension(411))
    );
    assert_eq!(
        s.api().set_model_handling(399, travel(0.4, 0.3), map).map(|_| ()),
        Err(ApiError::InvalidVehicleModel(399))
    );
    assert_eq!(s.api().vehicle(car).unwrap().handling[mass], 1400.0, "nothing changed");

    // A vehicle's own limits hold over the profile, or the profile is refused.
    s.api().set_vehicle_handling(car, upper, Some(0.4)).unwrap();
    let mut no_force = HandlingProfile::default();
    no_force[force] = Some(0.0);
    assert_eq!(
        s.api().set_model_handling(411, no_force, map).map(|_| ()),
        Err(ApiError::InvalidHandlingSuspension(car))
    );
    s.api().set_vehicle_handling(car, upper, None).unwrap();

    // The properties of a vehicle hold over every profile its model may fall back to: here `map`'s 0.3 lower limit under
    // `race`'s.
    s.api().set_model_handling(411, travel(0.6, 0.3), map).unwrap();
    s.api().set_model_handling(411, travel(0.5, -0.2), race).unwrap();
    assert_eq!(
        s.api().set_vehicle_handling(car, upper, Some(0.2)).map(|_| ()),
        Err(ApiError::InvalidHandlingSuspension(car))
    );
    let mut low = HandlingProfile::default();
    low[upper] = Some(0.2);
    low[mass] = Some(2000.0);
    assert_eq!(
        s.api().set_vehicle_handling_profile(car, low).map(|_| ()),
        Err(ApiError::InvalidHandlingSuspension(car))
    );
    assert_eq!(
        s.api().vehicle(car).unwrap().handling[mass],
        1400.0,
        "a refused profile changes nothing"
    );
    s.api().set_vehicle_handling(car, upper, Some(0.35)).unwrap();
    s.api().reset_model_handlings_of(race);
    let h = s.api().vehicle(car).unwrap().handling;
    assert_eq!((h[upper], h[lower]), (0.35, 0.3));
}

#[test]
fn tuning_follows_a_show_and_survives_a_respawn() {
    let mut s = session();
    join(&mut s, addr(1));
    let vid = VehicleId(vehicle_at_spawn(&mut s, 400));
    s.tick();
    // An untuned vehicle is shown without tuning.
    let sends = join_sends(&mut s, addr(2));
    assert!(
        sends
            .iter()
            .any(|x| matches!(x.packet, Outbound::VehicleSync { vehicle_id, active: true, .. } if vehicle_id == vid.0))
    );
    assert!(tuning_of(&sends, vid.0).is_empty());

    s.api().add_vehicle_component(vid, 1010).unwrap();
    // A newcomer gets the show, then the tuning.
    let sends = join_sends(&mut s, addr(3));
    let show = sends.iter().position(
        |x| matches!(x.packet, Outbound::VehicleSync { vehicle_id, active: true, .. } if vehicle_id == vid.0),
    );
    let tuning = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::VehicleTuning { vehicle_id, .. } if vehicle_id == vid.0));
    assert!(show.is_some() && tuning > show, "the tuning follows the show");

    // A respawn keeps it and sends it after the new life's show.
    let sends = s.api().respawn_vehicle(vid).expect("respawn");
    assert_eq!(tuning_of(&sends, vid.0).len(), 3);
    assert_eq!(s.api().vehicle(vid).unwrap().components[8], 1010);
}

#[test]
fn a_seat_request_is_refused_after_a_respawn_jacking_switched_off_or_a_leave() {
    use crate::protocol::OCCUPANCY_DENY;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);

    // A handler respawned the vehicle: the request was for its old life.
    request_enter(&mut s, addr(1), 1, vid, 0);
    let request = drain!(s, VehicleEnter)[0];
    s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert_eq!(
        occupancy(&s.api().resolve_vehicle_enter(request, true)),
        vec![(addr(1), 0, 0, OCCUPANCY_DENY)]
    );
    assert_eq!(s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)), None);

    // A handler switched jacking off: the driver keeps the vehicle.
    enter(&mut s, addr(2), 1, vid, 0);
    s.api().set_vehicle_jacking(true);
    request_enter(&mut s, addr(1), 2, vid, 0);
    let request = drain!(s, VehicleEnter)[0];
    assert_eq!(request.jacked, Some(PlayerId(1)));
    s.api().set_vehicle_jacking(false);
    assert_eq!(
        occupancy(&s.api().resolve_vehicle_enter(request, true)),
        vec![(addr(1), 0, 0, OCCUPANCY_DENY)]
    );
    assert_eq!(
        s.api().player_vehicle(PlayerId(1)).map(|(v, seat)| (v.0, seat)),
        Some((vid, 0))
    );

    // A handler respawned the vehicle a jack was asked for: its driver is out, yet the seat is not taken.
    s.api().set_vehicle_jacking(true);
    request_enter(&mut s, addr(1), 3, vid, 0);
    let request = drain!(s, VehicleEnter)[0];
    s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert_eq!(s.api().player_vehicle(PlayerId(1)).map(|(v, seat)| (v.0, seat)), None);
    assert_eq!(
        occupancy(&s.api().resolve_vehicle_enter(request, true)),
        vec![(addr(1), 0, 0, OCCUPANCY_DENY)]
    );
    assert_eq!(s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)), None);

    // The player left meanwhile: nobody gets in, nobody is told.
    request_enter(&mut s, addr(1), 4, vid, 0);
    let request = drain!(s, VehicleEnter)[0];
    s.closed(addr(1));
    assert!(occupancy(&s.api().resolve_vehicle_enter(request, true)).is_empty());
    assert_eq!(s.api().vehicle_occupant(VehicleId(vid), 0).map(|p| p.0), None);
}

#[test]
fn an_rc_follows_the_players_own_lock() {
    use crate::sdk::{PlayerVehicleParams, VehicleParam};
    let (mut s, _, rc) = rc_setup(441);
    let mine = |locked| PlayerVehicleParams {
        locked,
        objective: false,
    };
    // Locked for one player alone: that player's key is refused, the other's asks.
    s.api()
        .set_player_vehicle_params(VehicleId(rc), PlayerId(1), mine(Some(true)))
        .unwrap();
    remote_enter(&mut s, addr(2), 1, rc);
    assert!(drain!(s, RemoteEnter).is_empty());
    remote_enter(&mut s, addr(1), 1, rc);
    assert_eq!(drain!(s, RemoteEnter).len(), 1);
    // A locked RC opened for one player alone: that player's key asks.
    s.api()
        .set_vehicle_param(VehicleId(rc), VehicleParam::Locked, true)
        .unwrap();
    s.api()
        .set_player_vehicle_params(VehicleId(rc), PlayerId(1), mine(Some(false)))
        .unwrap();
    remote_enter(&mut s, addr(2), 2, rc);
    assert_eq!(drain!(s, RemoteEnter).len(), 1);
}

#[test]
fn removing_a_vehicle_drops_the_players_own_params_of_it() {
    use crate::sdk::PlayerVehicleParams;
    let mut s = session();
    join(&mut s, addr(1));
    let vid = infernus_at_spawn(&mut s);
    let mine = PlayerVehicleParams {
        locked: Some(true),
        objective: true,
    };
    s.api()
        .set_player_vehicle_params(VehicleId(vid), PlayerId(0), mine)
        .unwrap();
    assert_eq!(s.api().player_vehicle_params(VehicleId(vid), PlayerId(0)), mine);
    s.api().remove_vehicle(VehicleId(vid)).expect("remove");
    assert_eq!(
        s.api().player_vehicle_params(VehicleId(vid), PlayerId(0)),
        PlayerVehicleParams::default()
    );
}

#[test]
fn syncer_changes_of_one_pass_fold_and_pause_flapping_moves_a_syncer_once() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the only player near
    join(&mut s, addr(2)); // id 1, too far to sync
    let at = offset_from_spawn(&mut s, 1.0);
    let far = offset_from_spawn(&mut s, 150.0);
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), far);
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    drain!(s, VehicleSyncer);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(0)));

    // Taken and given back before the changes are surfaced: nothing to surface.
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("put");
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), None);
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(0)));
    assert!(drain!(s, VehicleSyncer).is_empty());

    // A burst of pause edges, each packet surfaced on its own as the server does: they count once a second, so the
    // syncer moves once.
    let mut changes = Vec::new();
    for seq in 3..20 {
        let mut f = test_frame();
        f.pos = at;
        f.paused = seq % 2 == 1;
        s.handle(Inbound::PlayerSync { seq, frame: f }, addr(1));
        changes.extend(drain!(s, VehicleSyncer));
    }
    assert_eq!(
        changes,
        vec![VehicleSyncerChange {
            vehicle: VehicleId(vid),
            syncer: None,
            previous: Some(PlayerId(0)),
        }]
    );
}

#[test]
fn a_syncer_change_still_waiting_from_a_step_before_is_not_folded_into_a_later_one() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    let vid = infernus_at_spawn(&mut s);
    drain!(s, VehicleSyncer);

    // Taken in one step and given back in the next, the first change still waiting (a pass at its limit): both reach
    // the resources.
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("put");
    s.advance(Duration::from_millis(1));
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    let syncers: Vec<_> = drain!(s, VehicleSyncer)
        .into_iter()
        .map(|c| (c.syncer, c.previous))
        .collect();
    assert_eq!(syncers, vec![(None, Some(PlayerId(0))), (Some(PlayerId(0)), None)]);
}

#[test]
fn a_syncer_change_is_surfaced_once_with_the_previous_syncer() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let vid = infernus_at_spawn(&mut s);
    assert_eq!(
        drain!(s, VehicleSyncer),
        vec![VehicleSyncerChange {
            vehicle: VehicleId(vid),
            syncer: Some(PlayerId(0)),
            previous: None,
        }]
    );
    // Nothing moved: nothing to surface.
    s.tick();
    assert!(drain!(s, VehicleSyncer).is_empty());

    // A driver: nobody syncs it.
    enter(&mut s, addr(1), 1, vid, 0);
    assert_eq!(
        drain!(s, VehicleSyncer),
        vec![VehicleSyncerChange {
            vehicle: VehicleId(vid),
            syncer: None,
            previous: Some(PlayerId(0)),
        }]
    );

    // The syncer leaves: the previous one is not named any more.
    s.api().remove_player_from_vehicle(PlayerId(0)).unwrap();
    join(&mut s, addr(2)); // id 1
    drain!(s, VehicleSyncer);
    let far = offset_from_spawn(&mut s, 500.0);
    sync_pos(&mut s, 2, addr(2), far);
    s.closed(addr(1));
    drain!(s, VehicleSyncer);
    let near = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 3, addr(2), near);
    s.tick();
    let changes = drain!(s, VehicleSyncer);
    assert_eq!(changes.last().map(|c| c.syncer), Some(Some(PlayerId(1))));
    assert!(changes.iter().all(|c| c.previous.is_none()));

    // A removed vehicle surfaces nothing.
    s.api().remove_vehicle(VehicleId(vid)).unwrap();
    assert!(drain!(s, VehicleSyncer).is_empty());
}

#[test]
fn a_respawned_vehicle_is_a_new_life_at_its_spawn_point() {
    use crate::protocol::OCCUPANCY_EXIT;
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    let _tok_b = join(&mut s, addr(2)).token; // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    let spawn = s.api().spawn_point().pos;
    enter(&mut s, addr(1), 1, vid, 0);
    let moved = offset_from_spawn(&mut s, 20.0);
    let mut st = driving_state(moved);
    st.health = 300.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    explode(&mut s, addr(1), 2, vid, 0);

    // Out goes the driver, back comes the vehicle at its spawn point, intact, as epoch 1, to both players.
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert!(occupancy(&sends).contains(&(addr(1), 0, 0, OCCUPANCY_EXIT)));
    let mut shows: Vec<SocketAddr> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleSync {
                vehicle_id,
                active: true,
                pos,
                health,
                wrecked: false,
                epoch: 1,
                ..
            } if vehicle_id == vid && pos == spawn && health == 1000.0 => Some(x.to[0]),
            _ => None,
        })
        .collect();
    shows.sort();
    assert_eq!(shows, vec![addr(1), addr(2)]);
    assert_eq!(s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)), None);
    let view = s.api().vehicle(VehicleId(vid)).unwrap();
    assert!(!view.wrecked);
    assert_eq!((view.pos, view.health), (spawn, 1000.0));

    // The previous life is over: its late frame and explosion are dropped.
    enter(&mut s, addr(1), 3, vid, 0);
    assert!(vehicle_frame(&mut s, addr(1), vid, driving_state(moved)).is_empty());
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, spawn);
    assert!(vehicle_deaths(&explode(&mut s, addr(1), 4, vid, 0)).is_empty());
    let mut current = driving_state(moved);
    current.epoch = 1;
    assert_eq!(vehicle_frame(&mut s, addr(1), vid, current).len(), 1);
    assert_eq!(
        s.api().respawn_vehicle(VehicleId(vid + 100)),
        Err(crate::sdk::ApiError::VehicleNotFound(VehicleId(vid + 100)))
    );
}

#[test]
fn a_jack_waits_for_the_gamemode_then_moves_the_driver_seat() {
    use crate::protocol::{OCCUPANCY_DENY, OCCUPANCY_ENTER, OCCUPANCY_JACKED};
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    drain!(s, VehicleChange);

    // B's request for A's seat changes nothing until resolved.
    assert!(occupancy(&enter(&mut s, addr(2), 1, vid, 0)).is_empty());
    let jacks = drain!(s, VehicleEnter);
    assert_eq!(
        jacks,
        vec![VehicleEnterRequest {
            vehicle: VehicleId(vid),
            player: PlayerId(1),
            seat: 0,
            jacked: Some(PlayerId(0)),
            epoch: 0,
        }]
    );
    assert_eq!(
        s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)),
        Some((vid, 0))
    );

    // A handler refused: B alone is denied, A keeps driving.
    assert_eq!(
        occupancy(&s.api().resolve_vehicle_enter(jacks[0], false)),
        vec![(addr(2), 1, 0, OCCUPANCY_DENY)]
    );
    assert_eq!(
        s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)),
        Some((vid, 0))
    );
    assert!(drain!(s, VehicleChange).is_empty());

    // Allowed: everyone sees A jacked, then B entering; the events name the other side.
    enter(&mut s, addr(2), 2, vid, 0);
    let jack = drain!(s, VehicleEnter)[0];
    let mut got = occupancy(&s.api().resolve_vehicle_enter(jack, true));
    got.sort_by_key(|o| (o.0.port(), o.1));
    assert_eq!(
        got,
        vec![
            (addr(1), 0, 0, OCCUPANCY_JACKED),
            (addr(1), 1, 0, OCCUPANCY_ENTER),
            (addr(2), 0, 0, OCCUPANCY_JACKED),
            (addr(2), 1, 0, OCCUPANCY_ENTER),
        ]
    );
    assert_eq!(s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)), None);
    assert_eq!(
        s.api().player_vehicle(PlayerId(1)).map(|(v, seat)| (v.0, seat)),
        Some((vid, 0))
    );
    let changes = drain!(s, VehicleChange);
    assert_eq!(changes.len(), 2);
    assert!(!changes[0].entered && changes[0].player == PlayerId(0) && changes[0].other == Some(PlayerId(1)));
    assert!(changes[1].entered && changes[1].player == PlayerId(1) && changes[1].other == Some(PlayerId(0)));
}

#[test]
fn a_jack_is_denied_when_jacking_is_off_too_far_or_stale() {
    use crate::protocol::{OCCUPANCY_DENY, OCCUPANCY_ENTER};
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    join(&mut s, addr(3)); // id 2
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);

    // Off: denied at once, no vehicle_jack.
    s.api().set_vehicle_jacking(false);
    assert!(!s.api().vehicle_jacking());
    assert_eq!(
        occupancy(&enter(&mut s, addr(2), 1, vid, 0)),
        vec![(addr(2), 1, 0, OCCUPANCY_DENY)]
    );
    assert!(drain!(s, VehicleEnter).is_empty());
    s.api().set_vehicle_jacking(true);

    // Streamed but far from B: denied whatever the gamemode would say.
    let mut far_pos = s.api().spawn_point().pos;
    far_pos[0] += 50.0;
    let far = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos: far_pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    s.api()
        .put_player_in_vehicle(PlayerId(2), VehicleId(far), 0)
        .expect("seat C");
    assert_eq!(
        occupancy(&enter(&mut s, addr(2), 2, far, 0)),
        vec![(addr(2), 1, 0, OCCUPANCY_DENY)]
    );
    assert!(drain!(s, VehicleEnter).is_empty());

    // The driver left before the resolution: the jacker just enters.
    enter(&mut s, addr(2), 3, vid, 0);
    let jack = drain!(s, VehicleEnter)[0];
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: vid,
        },
        addr(1),
    );
    drain!(s, VehicleChange);
    let got = occupancy(&s.api().resolve_vehicle_enter(jack, true));
    assert!(got.iter().all(|o| o.1 == 1 && o.3 == OCCUPANCY_ENTER));
    let changes = drain!(s, VehicleChange);
    assert_eq!(changes.len(), 1);
    assert!(changes[0].entered && changes[0].other.is_none());

    // A jack of a driver who is not the driver any more is refused.
    enter(&mut s, addr(1), 3, vid, 0);
    let mut stale = drain!(s, VehicleEnter)[0];
    assert_eq!(stale.jacked, Some(PlayerId(1)));
    stale.jacked = Some(PlayerId(2));
    assert_eq!(
        occupancy(&s.api().resolve_vehicle_enter(stale, true)),
        vec![(addr(1), 0, 0, OCCUPANCY_DENY)]
    );
    assert_eq!(
        s.api().player_vehicle(PlayerId(1)).map(|(v, seat)| (v.0, seat)),
        Some((vid, 0))
    );
}

#[test]
fn vehicle_exit_death_and_disconnect_free_the_seat() {
    use crate::protocol::OCCUPANCY_EXIT;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);

    enter(&mut s, addr(1), 1, vid, 0);
    drain!(s, VehicleChange);
    // A stale exit for another vehicle is ignored; the real one frees the seat for everyone.
    let stale = s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: vid + 100,
        },
        addr(1),
    );
    assert!(occupancy(&stale).is_empty());
    let out = s.handle(
        Inbound::VehicleExit {
            event_id: 3,
            vehicle_id: vid,
        },
        addr(1),
    );
    assert_eq!(occupancy(&out).len(), 2);
    assert!(occupancy(&out).iter().all(|o| o.3 == OCCUPANCY_EXIT));
    assert_eq!(s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)), None);
    assert!(!drain!(s, VehicleChange)[0].entered);

    // A dead driver loses the seat (with an exit change for the gamemode).
    enter(&mut s, addr(1), 4, vid, 0);
    drain!(s, VehicleChange);
    let out = s.handle(
        Inbound::DeathReport {
            event_id: 5,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    assert!(occupancy(&out).iter().any(|o| o.1 == 0 && o.3 == OCCUPANCY_EXIT));
    assert_eq!(s.api().player_vehicle(PlayerId(0)).map(|(v, seat)| (v.0, seat)), None);
    assert!(!drain!(s, VehicleChange)[0].entered);

    // B sits, disconnects: the seat is free again (no broadcast — PlayerLeave retires B everywhere).
    enter(&mut s, addr(2), 1, vid, 0);
    assert_eq!(s.api().vehicle_occupant(VehicleId(vid), 0).map(|p| p.0), Some(1));
    s.closed(addr(2));
    assert_eq!(s.api().vehicle_occupant(VehicleId(vid), 0).map(|p| p.0), None);
}

#[test]
fn a_newly_streamed_vehicle_carries_its_occupants() {
    use crate::protocol::OCCUPANCY_WARP;
    let mut s = session();
    join(&mut s, addr(1)); // id 0, at the spawn
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);

    // B joins at the spawn (streamed on join), walks out of range and back: the fresh show is followed by A's
    // seat as a warp, so a late observer sees the driver seated.
    join(&mut s, addr(2)); // id 1
    assert!(s.api().is_vehicle_streamed(PlayerId(1), VehicleId(vid)));
    sync_pos(&mut s, 2, addr(2), [5000.0, 0.0, 0.0]);
    s.tick();
    assert!(!s.api().is_vehicle_streamed(PlayerId(1), VehicleId(vid)));
    let spawn = s.api().spawn_point().pos;
    sync_pos(&mut s, 3, addr(2), spawn);
    let sends = s.tick();
    assert!(occupancy(&sends).contains(&(addr(2), 0, 0, OCCUPANCY_WARP)));
}

// The way the game shows it: a train rolls into a wreck for a moment, and the wreck slides on alone.
#[test]
fn a_short_knock_sends_a_wreck_sliding() {
    let (mut s, train, mut seq, mut st) = driven_off_its_rails(0.0, 1);
    s.api().set_train_derailed(VehicleId(train), true).expect("derailed");
    let from = s.api().vehicle(VehicleId(train)).unwrap().pos;
    let other = vehicle_of(&mut s, 538, from);
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(other), 0)
        .expect("driver");
    s.tick();
    let mut distance = STATION_RAIL;
    for i in 1..=40 {
        s.advance(Duration::from_millis(100));
        // Within reach for half a second.
        if i <= 5 {
            let mut frame = on_rails(STATION_RAIL + 4.0 * i as f32, 0);
            (frame.rail_speed, frame.move_speed) = (0.8, [-0.8, 0.0, 0.0]);
            vehicle_frame_seq(&mut s, addr(2), other, i, frame);
        } else if i == 6 {
            s.api().remove_vehicle(VehicleId(other)).expect("gone");
        }
        distance += 3.0;
        seq += 1;
        st.pos = station_at(distance);
        vehicle_frame_seq(&mut s, addr(1), train, seq, st);
    }
    let slid = dist(s.api().vehicle(VehicleId(train)).unwrap().pos, from);
    assert!(slid > 110.0, "{slid}");
}
