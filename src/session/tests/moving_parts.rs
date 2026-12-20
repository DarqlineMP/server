//! The landing gear, the turret and the moving part: their controller's frames move them, a gamemode command holds
//! against the frames that crossed it.

use super::*;
use crate::protocol::{VEHICLE_GEAR_POSITION, VEHICLE_GEAR_UP};
use crate::sdk::{ActorParams, VehicleId};

const SHAMAL: u16 = 519;
const DODO: u16 = 593;
const RHINO: u16 = 432;
const PACKER: u16 = 443;
const TOW_TRUCK: u16 = 525;
const HYDRA: u16 = 520;
const NEVADA: u16 = 553;
const INFERNUS: u16 = 411;

// What one `VehicleMovingParts` of `vid` carries: (recipient, gear, turret, part, gear_rev, turret_rev, part_rev).
type MovingParts = (SocketAddr, u8, [f32; 2], u16, u16, u16, u16);

fn moving_parts(sends: &[Send], vid: u32) -> Vec<MovingParts> {
    let mut out: Vec<MovingParts> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleMovingParts {
                vehicle_id,
                gear,
                turret,
                part,
                gear_rev,
                turret_rev,
                part_rev,
                ..
            } if vehicle_id == vid => Some((x.to[0], gear, turret, part, gear_rev, turret_rev, part_rev)),
            _ => None,
        })
        .collect();
    out.sort_by_key(|m| m.0);
    out
}

// The relay of one frame of `a` for `vid`, a second after the last (a fresh frame allowance); None when dropped.
fn frame(s: &mut Session, a: SocketAddr, vid: u32, st: VehicleState) -> Option<VehicleState> {
    s.advance(Duration::from_secs(1));
    relayed(&vehicle_frame(s, a, vid, st), vid).first().copied()
}

// The player syncing `vid` and its address.
fn syncer_of(s: &mut Session, vid: u32) -> (PlayerId, SocketAddr) {
    let id = s.api().vehicle_syncer(VehicleId(vid)).expect("synced");
    (id, addr(1 + id.0 as u16))
}

fn exit(s: &mut Session, a: SocketAddr, event_id: u32, vid: u32) {
    s.handle(
        Inbound::VehicleExit {
            event_id,
            vehicle_id: vid,
        },
        a,
    );
}

#[test]
fn a_landing_gear_command_holds_against_the_pilots_and_the_syncers_frames_from_before_it() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the pilot
    join(&mut s, addr(2)); // id 1, watches
    let pos = s.api().spawn_point().pos;
    let shamal = vehicle_of(&mut s, SHAMAL, pos);
    let gear_down = |s: &mut Session| s.api().vehicle(VehicleId(shamal)).unwrap().landing_gear_down;
    assert_eq!(gear_down(&mut s), Some(true), "a new plane has its gear down");
    enter(&mut s, addr(1), 1, shamal, 0);
    let mut st = driving_state(pos);
    let up = VEHICLE_GEAR_UP | VEHICLE_GEAR_POSITION;

    // The pilot's key moves it.
    st.gear = up;
    assert_eq!(frame(&mut s, addr(1), shamal, st).map(|r| r.gear), Some(up));
    assert_eq!(gear_down(&mut s), Some(false));

    // A command to a plane with a pilot reaches everyone, the pilot too, from where the gear stands.
    let sends = s.api().set_vehicle_landing_gear_down(VehicleId(shamal), true).unwrap();
    let down = VEHICLE_GEAR_POSITION;
    assert_eq!(
        moving_parts(&sends, shamal),
        [
            (addr(1), down, [0.0; 2], 0, 1, 0, 0),
            (addr(2), down, [0.0; 2], 0, 1, 0, 0)
        ]
    );
    assert_eq!(gear_down(&mut s), Some(true));
    // The same command again changes nothing.
    assert!(
        s.api()
            .set_vehicle_landing_gear_down(VehicleId(shamal), true)
            .unwrap()
            .is_empty()
    );

    // The pilot's frames from before it do not undo it; one of a copy that took it moves the gear on.
    assert_eq!(frame(&mut s, addr(1), shamal, st).map(|r| r.gear), Some(down));
    assert_eq!(gear_down(&mut s), Some(true));
    st.gear_rev = 1;
    st.gear = 0x40;
    assert_eq!(frame(&mut s, addr(1), shamal, st).map(|r| r.gear), Some(0x40));
    st.gear = up;
    assert_eq!(
        frame(&mut s, addr(1), shamal, st).map(|r| r.gear),
        Some(up),
        "the pilot may raise it again"
    );

    // Without a pilot the syncer's copy says how far a commanded gear got, under the same rule, but not where it goes.
    exit(&mut s, addr(1), 2, shamal);
    let (_, syncer) = syncer_of(&mut s, shamal);
    let sends = s.api().set_vehicle_landing_gear_down(VehicleId(shamal), true).unwrap();
    assert_eq!(moving_parts(&sends, shamal).len(), 2);
    assert_eq!(
        frame(&mut s, syncer, shamal, st).map(|r| r.gear),
        Some(down),
        "a frame from before it"
    );
    st.gear_rev = 2;
    st.gear = 0x20;
    assert_eq!(frame(&mut s, syncer, shamal, st).map(|r| r.gear), Some(0x20));
    st.gear = VEHICLE_GEAR_UP | 0x10;
    assert_eq!(
        frame(&mut s, syncer, shamal, st).map(|r| r.gear),
        Some(0x10),
        "a syncer does not raise it"
    );
    assert_eq!(gear_down(&mut s), Some(true));

    // A show carries the gear and its revision; a respawn puts it down and keeps the revision.
    let shown = |sends: &[Send]| {
        sends.iter().find_map(|x| match x.packet {
            Outbound::VehicleSync {
                vehicle_id,
                active: true,
                gear,
                gear_rev,
                ..
            } if vehicle_id == shamal => Some((gear, gear_rev)),
            _ => None,
        })
    };
    s.api().set_vehicle_landing_gear_down(VehicleId(shamal), false).unwrap();
    let sends = s.api().respawn_vehicle(VehicleId(shamal)).unwrap();
    assert_eq!(shown(&sends), Some((0, 3)));
    assert_eq!(gear_down(&mut s), Some(true));
}

#[test]
fn only_a_plane_whose_gear_retracts_takes_a_landing_gear() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2)); // sees the relay
    let pos = s.api().spawn_point().pos;
    for model in [DODO, INFERNUS] {
        let vid = vehicle_of(&mut s, model, pos);
        assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().landing_gear_down, None);
        assert_eq!(
            s.api().set_vehicle_landing_gear_down(VehicleId(vid), false),
            Err(ApiError::VehicleNoLandingGear(VehicleId(vid)))
        );
    }
    // A frame cannot raise a gear the game keeps down.
    let dodo = vehicle_of(&mut s, DODO, pos);
    enter(&mut s, addr(1), 1, dodo, 0);
    let mut st = driving_state(pos);
    st.gear = VEHICLE_GEAR_UP | VEHICLE_GEAR_POSITION;
    assert_eq!(frame(&mut s, addr(1), dodo, st).map(|r| r.gear), Some(0));
}

#[test]
fn a_turret_command_turns_a_standing_turret_and_holds_against_frames_from_before_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let pos = s.api().spawn_point().pos;
    let rhino = vehicle_of(&mut s, RHINO, pos);
    let turret = |s: &mut Session| s.api().vehicle(VehicleId(rhino)).unwrap().turret;
    assert_eq!(turret(&mut s), Some([0.0, 0.0]));

    // Without a driver: every copy turns it; the yaw wraps to -180 ..= 180.
    let sends = s.api().set_vehicle_turret(VehicleId(rhino), 270.0, 10.0).unwrap();
    let got = moving_parts(&sends, rhino);
    assert_eq!(
        got.iter().map(|m| (m.0, m.5)).collect::<Vec<_>>(),
        [(addr(1), 1), (addr(2), 1)]
    );
    let [yaw, pitch] = got[0].2;
    assert!((yaw + std::f32::consts::FRAC_PI_2).abs() < 1e-5 && (pitch - 10f32.to_radians()).abs() < 1e-6);
    let [yaw, pitch] = turret(&mut s).unwrap();
    assert!((yaw + 90.0).abs() < 1e-3 && (pitch - 10.0).abs() < 1e-3);

    // The syncer's frames carry the server's turret, from before the command or after it: only a driver aims it.
    let (_, syncer) = syncer_of(&mut s, rhino);
    let mut st = driving_state(pos);
    (st.turret_yaw, st.turret_pitch) = (0.5, 0.25);
    let relayed_turret = |r: VehicleState| (r.turret_yaw, r.turret_pitch);
    for rev in [0, 1] {
        st.turret_rev = rev;
        let held = frame(&mut s, syncer, rhino, st).map(relayed_turret).unwrap();
        assert!((held.0 + std::f32::consts::FRAC_PI_2).abs() < 1e-5, "turret_rev {rev}");
    }

    // A driver aims it: a command is refused. One who got in before its copy took the last command does not undo it;
    // once it did, the driver's frames move it.
    s.api().set_vehicle_turret(VehicleId(rhino), 0.0, 0.0).unwrap();
    enter(&mut s, addr(1), 1, rhino, 0);
    assert_eq!(
        s.api().set_vehicle_turret(VehicleId(rhino), 0.0, 0.0),
        Err(ApiError::VehicleDriven(VehicleId(rhino)))
    );
    (st.turret_yaw, st.turret_pitch) = (-1.0, 0.125);
    assert_eq!(frame(&mut s, addr(1), rhino, st).map(relayed_turret), Some((0.0, 0.0)));
    st.turret_rev = 2;
    assert_eq!(
        frame(&mut s, addr(1), rhino, st).map(relayed_turret),
        Some((-1.0, 0.125))
    );

    // A model without a turret and a pitch past a quarter turn are refused.
    let car = vehicle_of(&mut s, INFERNUS, pos);
    assert_eq!(
        s.api().set_vehicle_turret(VehicleId(car), 0.0, 0.0),
        Err(ApiError::VehicleNoTurret(VehicleId(car)))
    );
    assert_eq!(s.api().vehicle(VehicleId(car)).unwrap().turret, None);
    assert_eq!(
        s.api().set_vehicle_turret(VehicleId(rhino), 0.0, 91.0),
        Err(ApiError::InvalidVehicleTurret(0.0, 91.0))
    );
    assert!(matches!(
        s.api().set_vehicle_turret(VehicleId(rhino), f32::NAN, 0.0),
        Err(ApiError::InvalidVehicleTurret(..))
    ));

    // A respawn turns it straight ahead.
    s.api().respawn_vehicle(VehicleId(rhino)).unwrap();
    assert_eq!(turret(&mut s), Some([0.0, 0.0]));
}

#[test]
fn a_moving_part_command_puts_the_part_at_once_and_holds_against_frames_from_before_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let pos = s.api().spawn_point().pos;
    let packer = vehicle_of(&mut s, PACKER, pos);
    let part = |s: &mut Session, vid: u32| s.api().vehicle(VehicleId(vid)).unwrap().moving_part;
    assert_eq!(part(&mut s, packer), Some(0.0));

    // Without a driver it goes there at once on every copy, past the pace of a pilot's input.
    let sends = s.api().set_vehicle_moving_part(VehicleId(packer), 1.0).unwrap();
    assert_eq!(
        moving_parts(&sends, packer)
            .iter()
            .map(|m| (m.0, m.3, m.6))
            .collect::<Vec<_>>(),
        [(addr(1), 2500, 1), (addr(2), 2500, 1)]
    );
    assert_eq!(part(&mut s, packer), Some(1.0));
    assert!(
        s.api()
            .set_vehicle_moving_part(VehicleId(packer), 1.0)
            .unwrap()
            .is_empty()
    );

    // A pilot who got in before its copy took it does not undo it; once it did, its input moves the part again.
    enter(&mut s, addr(1), 1, packer, 0);
    let mut st = driving_state(pos);
    st.part = 0;
    assert_eq!(frame(&mut s, addr(1), packer, st).map(|r| r.part), Some(2500));
    st.part_rev = 1;
    st.part = 2400;
    assert_eq!(frame(&mut s, addr(1), packer, st).map(|r| r.part), Some(2400));
    // A driver's input moves it: a command is refused.
    assert_eq!(
        s.api().set_vehicle_moving_part(VehicleId(packer), 0.0),
        Err(ApiError::VehicleDriven(VehicleId(packer)))
    );

    // The boom follows its syncer's frames, under the same rule.
    let truck = vehicle_of(&mut s, TOW_TRUCK, pos);
    s.api().set_vehicle_moving_part(VehicleId(truck), 0.5).unwrap();
    let (_, syncer) = syncer_of(&mut s, truck);
    let mut boom = driving_state(pos);
    boom.part = 20000;
    assert_eq!(frame(&mut s, syncer, truck, boom).map(|r| r.part), Some(10000));
    boom.part_rev = 1;
    assert_eq!(frame(&mut s, syncer, truck, boom).map(|r| r.part), Some(20000));

    // The Hydra's nozzles are its moving part; a car has none; a position past the travel is refused.
    let hydra = vehicle_of(&mut s, HYDRA, pos);
    s.api().set_vehicle_moving_part(VehicleId(hydra), 0.5).unwrap();
    assert_eq!(s.api().vehicle_part(VehicleId(hydra)), 2500);
    let car = vehicle_of(&mut s, INFERNUS, pos);
    assert_eq!(part(&mut s, car), None);
    assert_eq!(
        s.api().set_vehicle_moving_part(VehicleId(car), 0.5),
        Err(ApiError::VehicleNoMovingPart(VehicleId(car)))
    );
    assert_eq!(
        s.api().set_vehicle_moving_part(VehicleId(hydra), 1.5),
        Err(ApiError::InvalidVehicleMovingPart(1.5))
    );
}

#[test]
fn a_command_carries_the_relay_serial_of_the_last_frame_before_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let pos = s.api().spawn_point().pos;
    let packer = vehicle_of(&mut s, PACKER, pos);
    let (_, syncer) = syncer_of(&mut s, packer);
    s.advance(Duration::from_secs(1));
    let sends = vehicle_frame(&mut s, syncer, packer, driving_state(pos));
    let seq = sends
        .iter()
        .find_map(|x| match x.packet {
            Outbound::RemoteVehicleFrame { vehicle_id, seq, .. } if vehicle_id == packer => Some(seq),
            _ => None,
        })
        .expect("relayed");
    let sends = s.api().set_vehicle_moving_part(VehicleId(packer), 1.0).unwrap();
    let carried: Vec<u32> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleMovingParts {
                vehicle_id, relay_seq, ..
            } if vehicle_id == packer => Some(relay_seq),
            _ => None,
        })
        .collect();
    assert_eq!(carried, [seq, seq]);
}

#[test]
fn a_model_change_resets_the_landing_gear_against_the_old_copys_frames() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let pos = s.api().spawn_point().pos;
    let shamal = vehicle_of(&mut s, SHAMAL, pos);
    enter(&mut s, addr(1), 1, shamal, 0);
    let mut st = driving_state(pos);
    st.gear = VEHICLE_GEAR_UP | VEHICLE_GEAR_POSITION;
    assert_eq!(frame(&mut s, addr(1), shamal, st).map(|r| r.gear), Some(st.gear));

    // The show puts the gear down under a new revision, as a command would.
    let sends = s.api().set_vehicle_model(VehicleId(shamal), NEVADA).unwrap();
    let (gear, gear_rev, pose_rev) = sends
        .iter()
        .find_map(|x| match x.packet {
            Outbound::VehicleSync {
                vehicle_id,
                active: true,
                gear,
                gear_rev,
                pose_rev,
                ..
            } if vehicle_id == shamal => Some((gear, gear_rev, pose_rev)),
            _ => None,
        })
        .expect("shown again");
    assert_eq!((gear, gear_rev), (0, 1));

    // The old copy, kept until the new model loads, takes the new pose revision: its frames do not raise the gear again
    // until the copy took the reset.
    st.pose_rev = pose_rev;
    assert_eq!(frame(&mut s, addr(1), shamal, st).map(|r| r.gear), Some(0));
    assert_eq!(
        s.api().vehicle(VehicleId(shamal)).unwrap().landing_gear_down,
        Some(true)
    );
    st.gear_rev = 1;
    st.gear = 0x40;
    assert_eq!(frame(&mut s, addr(1), shamal, st).map(|r| r.gear), Some(0x40));
}

#[test]
fn an_actor_in_the_drivers_seat_refuses_turret_and_moving_part_commands() {
    let mut s = session();
    join(&mut s, addr(1));
    let pos = s.api().spawn_point().pos;
    let rhino = vehicle_of(&mut s, RHINO, pos);
    let packer = vehicle_of(&mut s, PACKER, pos);
    for vid in [rhino, packer] {
        let (actor, _) = s
            .api()
            .add_actor(ActorParams {
                model: 28,
                variant: 1,
                pos,
                heading: 0.0,
                scope: WorldScope::default(),
                on_ground: false,
            })
            .expect("valid");
        s.api().put_actor_in_vehicle(actor, VehicleId(vid), 0).expect("free");
    }
    assert_eq!(
        s.api().set_vehicle_turret(VehicleId(rhino), 90.0, 0.0),
        Err(ApiError::VehicleDriven(VehicleId(rhino)))
    );
    assert_eq!(
        s.api().set_vehicle_moving_part(VehicleId(packer), 1.0),
        Err(ApiError::VehicleDriven(VehicleId(packer)))
    );
}
