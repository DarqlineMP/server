use super::*;
use crate::protocol::DEFAULT_GRAVITY;
use crate::sdk::ApiError;

const WALL: [f32; 3] = [0.0, DEFAULT_GRAVITY, 0.0];

fn pull(s: &mut Session, vid: u32, gravity: Option<[f32; 3]>) -> Vec<Send> {
    s.api().set_vehicle_gravity(VehicleId(vid), gravity).expect("gravity")
}

fn gravity_of(s: &mut Session, vid: u32) -> Option<[f32; 3]> {
    s.api().vehicle(VehicleId(vid)).expect("vehicle").gravity
}

// The (recipient, gravity) of every VehicleGravity of `vid` in `sends`.
fn gravities(sends: &[Send], vid: u32) -> Vec<(SocketAddr, Option<[f32; 3]>)> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleGravity {
                vehicle_id, gravity, ..
            } if vehicle_id == vid => Some((x.to[0], gravity)),
            _ => None,
        })
        .collect();
    out.sort_by_key(|p| p.0);
    out
}

#[test]
fn a_vehicles_gravity_reaches_everyone_who_sees_it_and_whoever_sees_it_later() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let vid = infernus_at_spawn(&mut s);
    assert_eq!(gravity_of(&mut s, vid), None);

    let sends = pull(&mut s, vid, Some(WALL));
    assert_eq!(
        gravities(&sends, vid),
        vec![(addr(1), Some(WALL)), (addr(2), Some(WALL))]
    );
    assert!(pull(&mut s, vid, Some(WALL)).is_empty(), "no packet for no change");

    let comes_back = |s: &mut Session| {
        s.api().set_virtual_world(PlayerId(1), 5).expect("away");
        s.api().set_virtual_world(PlayerId(1), 0).expect("back")
    };
    let sends = comes_back(&mut s);
    assert_eq!(gravities(&sends, vid), vec![(addr(2), Some(WALL))], "after its show");

    let sends = pull(&mut s, vid, None);
    assert_eq!(gravities(&sends, vid), vec![(addr(1), None), (addr(2), None)]);
    let sends = comes_back(&mut s);
    assert!(gravities(&sends, vid).is_empty(), "a vehicle of its world's needs none");
}

#[test]
fn a_change_of_driver_and_a_respawn_keep_the_gravity() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let vid = infernus_at_spawn(&mut s);
    pull(&mut s, vid, Some(WALL));

    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    let sends = s
        .api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(vid), 0)
        .expect("driver");
    assert!(gravities(&sends, vid).is_empty(), "every copy already falls by it");
    assert_eq!(gravity_of(&mut s, vid), Some(WALL));

    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert_eq!(gravity_of(&mut s, vid), Some(WALL));
    let shown: Vec<_> = sends
        .iter()
        .filter(|x| matches!(x.packet, Outbound::VehicleSync { vehicle_id, active: true, .. } if vehicle_id == vid))
        .map(|x| x.to[0])
        .collect();
    for to in shown {
        assert!(
            gravities(&sends, vid).contains(&(to, Some(WALL))),
            "a new copy takes it again"
        );
    }
}

#[test]
fn a_gravity_too_strong_or_of_a_train_is_refused() {
    let mut s = session();
    let vid = infernus_at_spawn(&mut s);
    for bad in [[0.08, 0.0, 0.08], [f32::NAN, 0.0, 0.0], [0.0, 0.0, f32::INFINITY]] {
        assert!(matches!(
            s.api().set_vehicle_gravity(VehicleId(vid), Some(bad)),
            Err(ApiError::InvalidPhysics(_))
        ));
    }
    pull(&mut s, vid, Some([0.0, 0.0, -0.1]));
    let train = VehicleId(vehicle_of_at(&mut s, 538, [2000.0, -1954.0, 13.5]));
    assert_eq!(
        s.api().set_vehicle_gravity(train, Some(WALL)),
        Err(ApiError::VehicleIsTrain(train))
    );
}

// A driver whose vehicle goes along `way` (unit) at `speed` m/s for `secs`, by frames 100 ms apart.
struct Drive {
    vid: u32,
    seq: u32,
    pos: [f32; 3],
}

impl Drive {
    fn new(s: &mut Session) -> Self {
        let vid = infernus_at(s, ORIGIN);
        s.api()
            .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
            .expect("driver");
        Self {
            vid,
            seq: 0,
            pos: ORIGIN,
        }
    }

    fn go(&mut self, s: &mut Session, secs: u32, way: [f32; 3], speed: f32) {
        for _ in 0..secs * 10 {
            self.seq += 1;
            s.advance(Duration::from_millis(100));
            for (at, way) in self.pos.iter_mut().zip(way) {
                *at += way * speed * 0.1;
            }
            let mut st = driving_state(self.pos);
            let v = s.roster.vehicle(self.vid).expect("vehicle");
            (st.epoch, st.pose_rev) = (v.epoch, v.pose_rev);
            st.move_speed = way.map(|w| w * speed / 50.0);
            vehicle_frame_seq(s, addr(1), self.vid, self.seq, st);
        }
    }
}

const NORTH: [f32; 3] = [0.0, 1.0, 0.0];
const UP: [f32; 3] = [0.0, 0.0, 1.0];

#[test]
fn a_vehicle_moves_as_its_own_gravity_lets_it() {
    // An Infernus goes up to ~87 m/s and climbs at ~61 m/s under the game's gravity.
    let moved = |gravity: Option<[f32; 3]>, way: [f32; 3], speed: f32| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        let mut drive = Drive::new(&mut s);
        pull(&mut s, drive.vid, gravity);
        drive.go(&mut s, 5, way, speed);
        suspicions(&mut s)
    };
    let fast = vec![(0, "vehicle_speed")];
    assert_eq!(moved(None, NORTH, 150.0), fast, "the game's gravity");
    assert!(moved(Some(WALL), NORTH, 150.0).is_empty(), "it falls to the wall");
    assert!(moved(Some(WALL), UP, 80.0).is_empty(), "it drives up the wall");
    assert_eq!(moved(None, UP, 80.0), fast);
    let down = Some([0.0, 0.0, -0.016]);
    assert_eq!(moved(down, NORTH, 150.0), fast, "a pull straight down frees nothing");
    assert_eq!(moved(down, UP, 80.0), fast);
    assert!(moved(Some([0.0, 0.0, 0.008]), UP, 150.0).is_empty(), "it falls up");
    assert_eq!(moved(Some([0.0, 0.0, 0.008]), NORTH, 150.0), fast);
}

#[test]
fn a_vehicles_own_gravity_takes_it_out_of_its_worlds() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let mut drive = Drive::new(&mut s);
    pull(&mut s, drive.vid, Some([0.0, 0.0, -DEFAULT_GRAVITY]));
    s.api()
        .set_world_gravity(crate::sdk::WorldGravityParams {
            gravity: -0.002,
            scope: WorldScope::default(),
        })
        .expect("valid");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    s.advance(Duration::from_secs(2));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    drive.go(&mut s, 5, UP, 120.0);
    assert_eq!(suspicions(&mut s), vec![(0, "vehicle_speed")]);
}

#[test]
fn a_fall_sideways_outlasts_the_gravity_until_its_speed_is_gone() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let mut drive = Drive::new(&mut s);
    pull(&mut s, drive.vid, Some(WALL));
    drive.go(&mut s, 3, NORTH, 150.0);
    pull(&mut s, drive.vid, None);
    drive.go(&mut s, 5, NORTH, 150.0);
    assert!(suspicions(&mut s).is_empty(), "its client may not have the change yet");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    drive.go(&mut s, 10, NORTH, 150.0);
    assert!(suspicions(&mut s).is_empty(), "the speed it fell to goes on");
    drive.go(&mut s, 25, NORTH, 10.0);
    drive.go(&mut s, 5, NORTH, 150.0);
    assert_eq!(
        suspicions(&mut s),
        vec![(0, "vehicle_speed")],
        "then its handling bounds it"
    );
}

#[test]
fn the_climb_of_a_fall_sideways_ends_before_its_speed() {
    let after = |way: [f32; 3], speed: f32| {
        let (mut s, _, _) = strict_pair(ORIGIN);
        let mut drive = Drive::new(&mut s);
        pull(&mut s, drive.vid, Some(WALL));
        drive.go(&mut s, 3, NORTH, 150.0);
        pull(&mut s, drive.vid, None);
        s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        drive.go(&mut s, 16, NORTH, 10.0);
        assert!(suspicions(&mut s).is_empty());
        drive.go(&mut s, 5, way, speed);
        suspicions(&mut s)
    };
    assert!(after(NORTH, 150.0).is_empty(), "the speed it fell to goes on");
    assert_eq!(
        after(UP, 80.0),
        vec![(0, "vehicle_speed")],
        "a climb goes by its handling"
    );
}

#[test]
fn a_respawn_right_after_a_reset_ends_the_fall_sideways() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let mut drive = Drive::new(&mut s);
    pull(&mut s, drive.vid, Some(WALL));
    drive.go(&mut s, 3, NORTH, 150.0);
    pull(&mut s, drive.vid, None);
    s.api().respawn_vehicle(VehicleId(drive.vid)).expect("respawn");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(drive.vid), 0)
        .expect("driver");
    drive.pos = ORIGIN;
    drive.go(&mut s, 5, NORTH, 150.0);
    assert_eq!(suspicions(&mut s), vec![(0, "vehicle_speed")]);
}
