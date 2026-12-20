use super::*;
use crate::protocol::{
    CONTROL_AIM, CONTROL_CROUCH, CONTROL_ENTER_EXIT, CONTROL_FIRE, CONTROL_JUMP, CONTROL_SPRINT, CONTROL_VEHICLE_FIRE,
    CONTROLS_ALL,
};

// Disables player `id`'s `controls`, or enables them again.
fn controls(s: &mut Session, id: u32, controls: u16, enabled: bool) -> Vec<Send> {
    s.api()
        .set_controls_enabled(PlayerId(id), controls, enabled)
        .expect("controls")
}

fn disabled(s: &mut Session, id: u32) -> u16 {
    s.api().player(PlayerId(id)).expect("connected").disabled_controls
}

fn denied(sends: &[Send]) -> bool {
    sends.iter().any(|sd| {
        matches!(
            sd.packet,
            Outbound::VehicleOccupancy {
                kind: crate::protocol::OCCUPANCY_DENY,
                ..
            }
        )
    })
}

#[test]
fn the_owner_alone_hears_of_disabled_controls_and_they_last_through_death_and_respawn_but_not_a_disconnect() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sends = controls(&mut s, 0, CONTROL_FIRE | CONTROL_AIM, false);
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(1)], "only the owner hears of it");
    assert!(matches!(
        sends[0].packet,
        Outbound::SetDisabledControls { controls: 0x0003, .. }
    ));
    assert!(
        controls(&mut s, 0, CONTROL_FIRE, false).is_empty(),
        "no change, no packet"
    );
    let sends = controls(&mut s, 0, CONTROL_FIRE, true);
    assert!(matches!(
        sends[0].packet,
        Outbound::SetDisabledControls {
            controls: CONTROL_AIM,
            ..
        }
    ));
    assert_eq!(disabled(&mut s, 0), CONTROL_AIM, "the other control stays");

    kill(&mut s, addr(1));
    assert_eq!(disabled(&mut s, 0), CONTROL_AIM, "death keeps it");
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        !grant
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::SetDisabledControls { .. })),
        "the respawn grant keeps it"
    );
    assert_eq!(disabled(&mut s, 0), CONTROL_AIM);

    s.closed(addr(1));
    join(&mut s, addr(1)); // id 0 again
    assert_eq!(disabled(&mut s, 0), 0, "not inherited by a reused id");
}

#[test]
fn no_control_or_an_unknown_one_is_an_error() {
    let mut s = session();
    join(&mut s, addr(1));
    for bad in [0, CONTROLS_ALL + 1, 0x8000] {
        assert!(matches!(
            s.api().set_controls_enabled(PlayerId(0), bad, false),
            Err(ApiError::InvalidControls(c)) if c == bad
        ));
    }
    assert!(matches!(
        s.api().set_controls_enabled(PlayerId(7), CONTROL_FIRE, false),
        Err(ApiError::PlayerNotFound(_))
    ));
}

#[test]
fn the_keys_of_disabled_controls_are_cleared_from_the_frame_before_anyone_reads_it() {
    const FIRE: u32 = 1 << 7;
    const SPRINT: u32 = 1 << 4;
    const JUMP: u32 = 1 << 5;
    const FORWARD: u32 = 1;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, the viewer
    let frame = || Frame {
        keys: FORWARD | SPRINT | JUMP | FIRE,
        ..test_frame()
    };
    frozen_relay(&mut s, 1, frame()).expect("relayed");
    controls(&mut s, 0, CONTROL_SPRINT | CONTROL_JUMP | CONTROL_FIRE, false);
    s.advance(Duration::from_millis(250));
    drain!(s, KeyChange);
    let relayed = frozen_relay(&mut s, 2, frame()).expect("relayed");
    assert_eq!(relayed.keys, FORWARD, "walking still counts");
    assert_eq!(s.api().player(PlayerId(0)).unwrap().keys, FORWARD);

    controls(&mut s, 0, CONTROLS_ALL, true);
    s.advance(Duration::from_millis(250));
    let relayed = frozen_relay(&mut s, 3, frame()).expect("relayed");
    assert_eq!(relayed.keys, FORWARD | SPRINT | JUMP | FIRE);
}

#[test]
fn without_fire_a_player_cannot_shoot_throw_detonate_or_stealth_kill() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    assert!(!s.handle(shot(1, 24), addr(1)).is_empty(), "armed and accepted");
    controls(&mut s, 0, CONTROL_FIRE, false);
    s.advance(shot_gap());
    assert!(s.handle(shot(2, 24), addr(1)).is_empty(), "the shot is dropped");
    controls(&mut s, 0, CONTROL_FIRE, true);
    s.advance(shot_gap());
    assert!(!s.handle(shot(3, 24), addr(1)).is_empty(), "enabled, it shoots again");

    let mut s = session();
    thrower_pair(&mut s);
    controls(&mut s, 0, CONTROL_FIRE, false);
    let sends = s.handle(throw(1, 0.5), addr(1));
    assert_eq!(sends.len(), 1, "acked, not relayed");
    assert!(matches!(sends[0].packet, Outbound::ServerAck { ack: 1 }));

    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.handle(throw_satchel(1), addr(1));
    controls(&mut s, 0, CONTROL_FIRE, false);
    let sends = detonate(&mut s, 2, addr(1), true);
    assert_eq!(sends.len(), 1, "acked only");
    assert!(matches!(sends[0].packet, Outbound::ServerAck { ack: 2 }));

    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    controls(&mut s, 0, CONTROL_FIRE, false);
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert!(
        !sends
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RemoteStealthKill { .. })),
        "the request is refused"
    );
}

#[test]
fn without_aim_a_player_cannot_stealth_kill_or_shoot_from_a_passenger_seat() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    controls(&mut s, 0, CONTROL_AIM, false);
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert!(
        !sends
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RemoteStealthKill { .. })),
        "the kill takes aim at the victim"
    );

    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let mut still = test_frame();
    still.vel = [0.0; 3];
    s.handle(Inbound::PlayerSync { seq: 2, frame: still }, addr(1));
    s.api().give_weapon(PlayerId(0), 28, 100, true).expect("uzi");
    let car = infernus_at(&mut s, test_frame().pos);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(car), 1)
        .expect("ride");
    let fire = |s: &mut Session, order: u32| {
        s.advance(shot_gap());
        !s.handle(shot(order, 28), addr(1)).is_empty()
    };
    assert!(fire(&mut s, 1), "a passenger leaning out");
    controls(&mut s, 0, CONTROL_AIM, false);
    assert!(!fire(&mut s, 2), "a passenger does not lean out without aim");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(car), 0)
        .expect("drive");
    assert!(fire(&mut s, 3), "a driver's drive-by takes no aim");
}

#[test]
fn without_fire_a_player_is_not_credited_with_a_melee_hit() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    sync_victim_close(&mut s);
    controls(&mut s, 0, CONTROL_FIRE, false);
    s.handle(report(1, 0, gen_of(atk), 0, 0), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 0, "no punch without fire");
    controls(&mut s, 0, CONTROL_FIRE, true);
    s.handle(report(2, 0, gen_of(atk), 0, 0), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 2, "enabled, it can again");
}

#[test]
fn other_controls_leave_fire_alone() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    controls(&mut s, 0, CONTROLS_ALL & !CONTROL_FIRE, false);
    assert!(!s.handle(shot(1, 24), addr(1)).is_empty(), "the shot is accepted");
}

#[test]
fn without_vehicle_fire_a_driver_fires_neither_the_vehicle_guns_nor_its_rockets() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let vid = armed_vehicle(&mut s, 425);
    controls(&mut s, 0, CONTROL_VEHICLE_FIRE, false);
    assert!(
        s.handle(vshot(1, vid, &[GUN_RAY]), addr(1)).is_empty(),
        "the volley is dropped"
    );
    controls(&mut s, 0, CONTROL_VEHICLE_FIRE, true);
    assert!(
        !s.handle(vshot(2, vid, &[GUN_RAY]), addr(1)).is_empty(),
        "enabled, it fires"
    );

    // An aircraft's rocket is the vehicle's fire, whatever the player's own fire.
    let fired = |disabled: u16| {
        let mut s = session();
        aircraft_pair(&mut s, 520, 0);
        let hydra = s.api().player_vehicle(PlayerId(0)).expect("flying").0.0;
        let mut flying = driving_state(test_frame().pos);
        flying.move_speed = [5.0, 0.0, 0.0];
        vehicle_frame(&mut s, addr(1), hydra, flying);
        s.drive_vehicle_for_test(hydra, 100.0);
        if disabled != 0 {
            controls(&mut s, 0, disabled, false);
        }
        let sends = s.handle(
            Inbound::ProjectileCreate {
                event_id: 2,
                seen_event: 0,
                weapon: 19,
                origin: test_frame().pos,
                velocity: [2.2, 0.0, 0.0],
                forward: [1.0, 0.0, 0.0],
                from_vehicle: true,
                target: None,
            },
            addr(1),
        );
        sends.len() > 1
    };
    assert!(fired(0));
    assert!(fired(CONTROL_FIRE), "the player's fire has no say");
    assert!(!fired(CONTROL_VEHICLE_FIRE));
}

#[test]
fn without_vehicle_fire_a_water_cannon_reaches_nobody() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, the viewer
    let pos = s.api().spawn_point().pos;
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
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(truck), 0)
        .expect("drive");
    let mut st = driving_state(pos);
    st.flags = crate::protocol::VEHICLE_FLAG_WATER_CANNON;
    let relayed_flags = |s: &mut Session| match vehicle_frame(s, addr(1), truck, st).first().map(|sd| &sd.packet) {
        Some(Outbound::RemoteVehicleFrame { state, .. }) => state.flags,
        other => panic!("expected RemoteVehicleFrame, got {other:?}"),
    };
    controls(&mut s, 0, CONTROL_VEHICLE_FIRE, false);
    assert_eq!(relayed_flags(&mut s), 0);
    controls(&mut s, 0, CONTROL_FIRE, false);
    controls(&mut s, 0, CONTROL_VEHICLE_FIRE, true);
    assert_eq!(
        relayed_flags(&mut s),
        crate::protocol::VEHICLE_FLAG_WATER_CANNON,
        "the player's fire has no say"
    );
}

#[test]
fn a_disabled_control_lets_its_keys_go_at_once_and_owes_no_press() {
    const FIRE: u32 = 1 << 7;
    const JUMP: u32 = 1 << 5;
    const FORWARD: u32 = 1;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, the viewer
    let keys = |keys: u32| Frame { keys, ..test_frame() };
    frozen_relay(&mut s, 1, keys(FORWARD | FIRE));
    // Within the key-change limit: the jump stays owed.
    frozen_relay(&mut s, 2, keys(FORWARD | FIRE | JUMP));
    drain!(s, KeyChange);
    controls(&mut s, 0, CONTROL_FIRE | CONTROL_JUMP, false);
    assert_eq!(s.api().player(PlayerId(0)).unwrap().keys, FORWARD);
    let changes = drain!(s, KeyChange);
    assert_eq!(changes.len(), 1);
    assert_eq!((changes[0].previous, changes[0].current), (FORWARD | FIRE, FORWARD));
    s.advance(Duration::from_millis(250));
    frozen_relay(&mut s, 3, keys(FORWARD | FIRE | JUMP));
    assert!(drain!(s, KeyChange).is_empty(), "the owed jump is gone");
}

#[test]
fn a_request_waiting_for_its_handlers_is_refused_once_its_control_is_disabled() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let vid = infernus_at_spawn(&mut s);
    request_enter(&mut s, addr(1), 1, vid, 0);
    let pending = drain!(s, VehicleEnter);
    assert_eq!(pending.len(), 1);
    controls(&mut s, 0, CONTROL_ENTER_EXIT, false);
    let sends = s.api().resolve_vehicle_enter(pending[0], true);
    assert!(denied(&sends));
    assert!(s.api().player_vehicle(PlayerId(0)).is_none());

    let (mut s, _, rc) = rc_setup(441);
    remote_enter(&mut s, addr(1), 1, rc);
    let pending = drain!(s, RemoteEnter);
    assert_eq!(pending.len(), 1);
    controls(&mut s, 0, CONTROL_ENTER_EXIT, false);
    assert!(s.api().resolve_remote_enter(pending[0], true).is_empty());
    assert!(s.api().remote_vehicle(PlayerId(0)).is_none());

    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.handle(throw_satchel(1), addr(1));
    s.handle(Inbound::SatchelDetonate { event_id: 2 }, addr(1));
    let pending = drain!(s, SatchelDetonation);
    assert_eq!(pending.len(), 1);
    controls(&mut s, 0, CONTROL_FIRE, false);
    assert!(s.api().resolve_satchel_detonation(pending[0], true).is_empty());
}

#[test]
fn without_enter_exit_a_player_cannot_ask_for_a_seat_or_an_rc_but_can_get_out() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let vid = infernus_at_spawn(&mut s);
    controls(&mut s, 0, CONTROL_ENTER_EXIT, false);
    assert!(denied(&request_enter(&mut s, addr(1), 1, vid, 0)), "not as the driver");
    assert!(denied(&request_enter(&mut s, addr(1), 2, vid, 1)), "nor as a passenger");
    assert!(drain!(s, VehicleEnter).is_empty());
    // The gamemode still seats it, and it gets out: a fall off a bike or a burning vehicle throws it out anyway.
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("seat");
    s.handle(
        Inbound::VehicleExit {
            event_id: 3,
            vehicle_id: vid,
        },
        addr(1),
    );
    assert!(s.api().player_vehicle(PlayerId(0)).is_none(), "the exit is accepted");
    controls(&mut s, 0, CONTROL_ENTER_EXIT, true);
    assert!(!denied(&request_enter(&mut s, addr(1), 4, vid, 0)), "enabled, it asks");
    assert_eq!(drain!(s, VehicleEnter).len(), 1);

    let (mut s, _, rc) = rc_setup(441);
    controls(&mut s, 0, CONTROL_ENTER_EXIT, false);
    remote_enter(&mut s, addr(1), 1, rc);
    assert!(drain!(s, RemoteEnter).is_empty());
}

#[test]
fn the_frame_of_a_player_without_sprint_crouch_or_fire_shows_none_of_them() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, the viewer
    let pose = |ducked: bool| Frame {
        move_state: 7,
        ducked,
        state: 1,
        ..test_frame()
    };
    let shown = |f: Frame| (f.move_state, f.ducked, f.state);
    let relay = |s: &mut Session, seq: u32, ducked: bool| {
        s.advance(Duration::from_millis(250));
        frozen_relay(s, seq, pose(ducked)).expect("relayed")
    };
    controls(&mut s, 0, CONTROL_SPRINT | CONTROL_CROUCH | CONTROL_FIRE, false);
    let relayed = relay(&mut s, 1, true);
    assert_eq!(shown(relayed), (6, false, 0), "a run, standing, the weapon ready");
    assert!(!s.api().player(PlayerId(0)).unwrap().ducked);

    controls(&mut s, 0, CONTROLS_ALL, true);
    let relayed = relay(&mut s, 2, true);
    assert_eq!(shown(relayed), (7, true, 1));
    // A crouch the player was already in lasts until it stands up.
    controls(&mut s, 0, CONTROL_CROUCH, false);
    assert!(relay(&mut s, 3, true).ducked);
    assert!(!relay(&mut s, 4, false).ducked);
    assert!(!relay(&mut s, 5, true).ducked, "and does not come back");
}

#[test]
fn without_aim_a_player_aims_at_nobody() {
    let mut s = session();
    combat_pair(&mut s);
    sync(
        &mut s,
        addr(2),
        1,
        Frame {
            pos: [30.0, 2.0, 3.0],
            ..test_frame()
        },
    );
    let aiming = Frame {
        aim_target: 1,
        cam: [1.0, 0.0, 0.0],
        ..test_frame()
    };
    sync(&mut s, addr(1), 2, aiming);
    assert_eq!(s.api().player_aim_target(PlayerId(0)), Some(PlayerId(1)));
    controls(&mut s, 0, CONTROL_AIM, false);
    assert_eq!(s.api().player_aim_target(PlayerId(0)), None, "lost with the control");
    sync(&mut s, addr(1), 3, aiming);
    controls(&mut s, 0, CONTROL_AIM, true);
    assert_eq!(
        s.api().player_aim_target(PlayerId(0)),
        None,
        "a claim made without aim is not kept"
    );
    sync(&mut s, addr(1), 4, aiming);
    assert_eq!(s.api().player_aim_target(PlayerId(0)), Some(PlayerId(1)));
}

#[test]
fn without_aim_a_player_fires_no_sniper_rifle_or_rocket_launcher_even_burning() {
    let sniper_fires = |burning: bool| {
        let mut s = session();
        combat_pair(&mut s);
        s.api().give_weapon(PlayerId(0), 34, 10, true).expect("sniper rifle");
        sync(
            &mut s,
            addr(1),
            2,
            Frame {
                on_fire: burning,
                ..test_frame()
            },
        );
        controls(&mut s, 0, CONTROL_AIM, false);
        !s.handle(shot(1, 34), addr(1)).is_empty()
    };
    assert!(!sniper_fires(false), "it fires only from its scope");
    // Burning is the sender's own claim, so it does not stand for the aim the gamemode took away.
    assert!(!sniper_fires(true), "nor from the hip of a burning player");

    let launches = |burning: bool| {
        let mut s = session();
        thrower_pair(&mut s);
        s.api().give_weapon(PlayerId(0), 35, 5, false).expect("rocket launcher");
        sync(
            &mut s,
            addr(1),
            2,
            Frame {
                on_fire: burning,
                ..test_frame()
            },
        );
        controls(&mut s, 0, CONTROL_AIM, false);
        let sends = s.handle(launch(1, 19, [1.0, 2.0, 3.0]), addr(1));
        assert_eq!(sends.len(), 1, "acked, not relayed");
        controls(&mut s, 0, CONTROL_AIM, true);
        assert!(s.handle(launch(2, 19, [1.0, 2.0, 3.0]), addr(1)).len() > 1);
    };
    launches(false);
    launches(true);
}

#[test]
fn without_vehicle_fire_only_an_rc_bandits_crash_blows_an_rc_up() {
    let detonates = |model: u16| {
        let (mut s, toks, rc) = rc_setup(model);
        s.api()
            .set_remote_vehicle(PlayerId(0), VehicleId(rc))
            .expect("give the RC");
        controls(&mut s, 0, CONTROL_VEHICLE_FIRE, false);
        let sends = s.handle(
            Inbound::VehicleExplode {
                event_id: 1,
                vehicle_id: rc,
                epoch: 0,
                cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
                attacker: Some((0, gen_of(toks[0]))),
            },
            addr(1),
        );
        !vehicle_deaths(&sends).is_empty()
    };
    assert!(detonates(441), "an RC Bandit blows up on a crash");
    assert!(!detonates(564), "an RC Tiger blows up by the fire key alone");
}
