use super::*;
use crate::protocol::VEHICLE_WHEELS_KNOWN;
use crate::roster::WHEEL_CONTACT_FRESH;

// --- wheels on the ground ----------------------------------------------------------

fn wheels(s: &mut Session, vid: u32) -> Option<Vec<bool>> {
    s.api()
        .vehicle(VehicleId(vid))
        .unwrap()
        .wheels_on_ground
        .map(|w| w.wheels().to_vec())
}

// A frame taken once its sender's physics found the wheels in the vehicle's life and pose.
fn with_wheels(mut state: VehicleState, wheels: u8) -> VehicleState {
    state.wheels = wheels | VEHICLE_WHEELS_KNOWN;
    state
}

// A frame taken before that: its wheels say nothing.
fn unknown_wheels(mut state: VehicleState, wheels: u8) -> VehicleState {
    state.wheels = wheels;
    state
}

fn with_pose_rev(mut state: VehicleState, pose_rev: u16) -> VehicleState {
    state.pose_rev = pose_rev;
    state
}

fn settle(s: &mut Session, a: SocketAddr, vid: u32, state: VehicleState, wheels: u8) {
    vehicle_frame(s, a, vid, with_wheels(state, wheels));
}

// The transform revision a gamemode command sent its vehicle to.
fn pose_rev_sent(sends: &[Send]) -> u16 {
    sends
        .iter()
        .find_map(|x| match x.packet {
            Outbound::VehicleTransform { pose_rev, .. } => Some(pose_rev),
            _ => None,
        })
        .expect("a transform")
}

fn exit_vehicle(s: &mut Session, a: SocketAddr, event_id: u32, vehicle_id: u32) {
    s.handle(Inbound::VehicleExit { event_id, vehicle_id }, a);
}

fn pause(s: &mut Session, a: SocketAddr, seq: u32, at: [f32; 3], paused: bool) {
    let mut f = test_frame();
    f.pos = at;
    f.paused = paused;
    s.handle(Inbound::PlayerSync { seq, frame: f }, a);
}

#[test]
fn a_drivers_frames_tell_which_wheels_are_on_the_ground() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    assert_eq!(wheels(&mut s, vid), None, "no report yet");
    enter(&mut s, addr(1), 1, vid, 0);
    let at = offset_from_spawn(&mut s, 1.0);
    let sends = vehicle_frame(&mut s, addr(1), vid, with_wheels(driving_state(at), 0b0101));
    // Front-left and front-right down, the rear ones up: a wheelie.
    assert_eq!(wheels(&mut s, vid), Some(vec![true, false, true, false]));
    let relayed = relayed(&sends, vid);
    assert!(!relayed.is_empty());
    assert!(relayed.iter().all(|st| st.wheels == 0), "the copies get no wheels");

    vehicle_frame(&mut s, addr(1), vid, with_wheels(driving_state(at), 0));
    assert_eq!(wheels(&mut s, vid), Some(vec![false; 4]), "airborne");
    vehicle_frame(&mut s, addr(1), vid, with_wheels(driving_state(at), 0b1111));
    assert_eq!(wheels(&mut s, vid), Some(vec![true; 4]), "landed");
}

#[test]
fn a_frame_with_wheels_past_four_is_dropped() {
    let mut s = session();
    join(&mut s, addr(1));
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    let at = offset_from_spawn(&mut s, 1.0);
    settle(&mut s, addr(1), vid, driving_state(at), 0b1111);
    let further = offset_from_spawn(&mut s, 2.0);
    assert!(vehicle_frame(&mut s, addr(1), vid, with_wheels(driving_state(further), 0x10)).is_empty());
    assert!(vehicle_frame(&mut s, addr(1), vid, unknown_wheels(driving_state(further), 0x40)).is_empty());
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, at);
    assert_eq!(wheels(&mut s, vid), Some(vec![true; 4]));
}

#[test]
fn a_bike_has_two_wheels_and_a_boat_none() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = offset_from_spawn(&mut s, 1.0);
    let bike = vehicle_of(&mut s, 522, at);
    s.tick();
    enter(&mut s, addr(1), 1, bike, 0);
    settle(&mut s, addr(1), bike, driving_state(at), 0b1110);
    assert_eq!(wheels(&mut s, bike), Some(vec![false, true]), "front up, rear down");
    exit_vehicle(&mut s, addr(1), 2, bike);

    let boat = vehicle_of(&mut s, 452, at);
    s.tick();
    enter(&mut s, addr(1), 3, boat, 0);
    let afloat = offset_from_spawn(&mut s, 2.0);
    settle(&mut s, addr(1), boat, driving_state(afloat), 0b1111);
    assert_eq!(
        s.api().vehicle(VehicleId(boat)).unwrap().pos,
        afloat,
        "the frames count"
    );
    assert_eq!(wheels(&mut s, boat), None);
}

#[test]
fn the_reading_goes_stale_without_frames() {
    let mut s = session();
    join(&mut s, addr(1));
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    let at = offset_from_spawn(&mut s, 1.0);
    settle(&mut s, addr(1), vid, driving_state(at), 0b1111);
    s.advance(WHEEL_CONTACT_FRESH);
    assert_eq!(wheels(&mut s, vid), Some(vec![true; 4]));
    s.advance(Duration::from_millis(1));
    assert_eq!(wheels(&mut s, vid), None);
    vehicle_frame(&mut s, addr(1), vid, with_wheels(driving_state(at), 0b0011));
    assert_eq!(
        wheels(&mut s, vid),
        Some(vec![true, true, false, false]),
        "the same driver"
    );
}

#[test]
fn a_change_of_driver_revokes_the_reading_and_the_old_drivers_late_frame_is_ignored() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    let at = offset_from_spawn(&mut s, 1.0);
    enter(&mut s, addr(1), 1, vid, 0);
    vehicle_frame_seq(&mut s, addr(1), vid, 10, with_wheels(driving_state(at), 0b1111));
    assert_eq!(wheels(&mut s, vid), Some(vec![true; 4]));

    exit_vehicle(&mut s, addr(1), 2, vid);
    assert_eq!(wheels(&mut s, vid), None, "the driver left: its reading goes with it");
    enter(&mut s, addr(2), 1, vid, 0);
    assert_eq!(wheels(&mut s, vid), None);
    // A frame the first driver sent while still at the wheel arrives late: it no longer controls the vehicle.
    assert!(vehicle_frame_seq(&mut s, addr(1), vid, 11, with_wheels(driving_state(at), 0b0001)).is_empty());
    assert_eq!(wheels(&mut s, vid), None);
    vehicle_frame_seq(&mut s, addr(2), vid, 20, with_wheels(driving_state(at), 0b0110));
    assert_eq!(wheels(&mut s, vid), Some(vec![false, true, true, false]));
}

#[test]
fn a_driver_back_at_the_wheel_starts_a_new_reading() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    let at = offset_from_spawn(&mut s, 1.0);
    enter(&mut s, addr(1), 1, vid, 0);
    settle(&mut s, addr(1), vid, driving_state(at), 0b1111);
    // Out and back in at once, before any other frame: the old reading stays gone.
    exit_vehicle(&mut s, addr(1), 2, vid);
    enter(&mut s, addr(1), 3, vid, 0);
    assert_eq!(wheels(&mut s, vid), None, "a controller back in control starts anew");
    vehicle_frame(&mut s, addr(1), vid, with_wheels(driving_state(at), 0b0011));
    assert_eq!(wheels(&mut s, vid), Some(vec![true, true, false, false]));
}

#[test]
fn a_paused_drivers_syncer_reports_its_own_reading() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, a bystander
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), at);
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    settle(&mut s, addr(1), vid, driving_state(at), 0b1111);
    pause(&mut s, addr(1), 3, at, true);
    settle(&mut s, addr(2), vid, driving_state(at), 0b1100);
    assert_eq!(wheels(&mut s, vid), Some(vec![false, false, true, true]));
}

#[test]
fn a_respawn_a_transform_and_a_freeze_revoke_the_reading() {
    let mut s = session();
    join(&mut s, addr(1));
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    let at = offset_from_spawn(&mut s, 1.0);
    settle(&mut s, addr(1), vid, driving_state(at), 0b1111);
    let pose_rev = pose_rev_sent(
        &s.api()
            .set_vehicle_rotation(VehicleId(vid), 0.0, 90.0, 0.0)
            .expect("turn"),
    );
    assert_eq!(wheels(&mut s, vid), None, "a transform");
    // Frames taken before the copy's physics found the wheels in its new pose carry the old pose's wheels, unknown;
    // one of them may come twice (the sender's latest state sent again).
    let turned = with_pose_rev(driving_state(at), pose_rev);
    vehicle_frame(&mut s, addr(1), vid, unknown_wheels(turned, 0b1111));
    vehicle_frame(&mut s, addr(1), vid, unknown_wheels(turned, 0b1111));
    assert_eq!(wheels(&mut s, vid), None, "frames before a step in the new pose");
    vehicle_frame(&mut s, addr(1), vid, with_wheels(turned, 0b0011));
    assert_eq!(
        wheels(&mut s, vid),
        Some(vec![true, true, false, false]),
        "on its left side"
    );

    let pose_rev = pose_rev_sent(&s.api().set_vehicle_frozen(VehicleId(vid), true).expect("freeze"));
    settle(&mut s, addr(1), vid, with_pose_rev(driving_state(at), pose_rev), 0b1111);
    assert_eq!(wheels(&mut s, vid), None, "a frozen vehicle's frame does not move it");

    let pose_rev = pose_rev_sent(&s.api().set_vehicle_frozen(VehicleId(vid), false).expect("thaw"));
    settle(&mut s, addr(1), vid, with_pose_rev(driving_state(at), pose_rev), 0b1111);
    assert_eq!(wheels(&mut s, vid), Some(vec![true; 4]));
    s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert_eq!(wheels(&mut s, vid), None, "a respawn");
}
