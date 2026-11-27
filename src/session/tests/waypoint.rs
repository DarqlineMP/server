use super::*;
use crate::protocol::MAX_WAYPOINT_COORD;
use crate::test_support::connect;

fn report(s: &mut Session, event_id: u32, from: SocketAddr, active: u8, pos: [f32; 2]) {
    let sends = s.handle(Inbound::PlayerWaypoint { event_id, active, pos }, from);
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::ServerAck { .. })),
        "a report is acknowledged, taken or not"
    );
}

fn changes(s: &mut Session) -> Vec<(u32, Option<[f32; 2]>)> {
    drain!(s, Waypoint).into_iter().map(|w| (w.player.0, w.pos)).collect()
}

#[test]
fn a_waypoint_change_reaches_the_resources_once() {
    let mut s = session();
    join(&mut s, addr(1));
    report(&mut s, 1, addr(1), 1, [100.0, -200.0]);
    assert_eq!(changes(&mut s), vec![(0, Some([100.0, -200.0]))]);
    assert_eq!(s.api().waypoint(PlayerId(0)), Ok(Some([100.0, -200.0])));

    report(&mut s, 2, addr(1), 1, [100.4, -200.3]);
    assert!(changes(&mut s).is_empty(), "the same waypoint again is no change");
    report(&mut s, 3, addr(1), 0, [0.0, 0.0]);
    assert_eq!(changes(&mut s), vec![(0, None)], "taken off");
    report(&mut s, 4, addr(1), 0, [5.0, 5.0]);
    assert!(changes(&mut s).is_empty(), "none again is no change");
    assert_eq!(s.api().waypoint(PlayerId(0)), Ok(None));
}

#[test]
fn a_bad_waypoint_report_changes_nothing() {
    let mut s = session();
    join(&mut s, addr(1));
    connect(&mut s, addr(2));

    report(&mut s, 1, addr(2), 1, [10.0, 10.0]);
    assert!(changes(&mut s).is_empty(), "before the first spawn");
    let sends = s.handle(
        Inbound::PlayerWaypoint {
            event_id: 1,
            active: 1,
            pos: [10.0, 10.0],
        },
        addr(9),
    );
    assert!(sends.is_empty(), "another address is not even acknowledged");
    for (event_id, (active, pos)) in (1..).zip([
        (1, [f32::NAN, 0.0]),
        (1, [0.0, f32::INFINITY]),
        (1, [MAX_WAYPOINT_COORD + 1.0, 0.0]),
        (1, [0.0, -MAX_WAYPOINT_COORD - 1.0]),
        (2, [0.0, 0.0]),
    ]) {
        report(&mut s, event_id, addr(1), active, pos);
        s.advance(Duration::from_secs(1));
    }
    assert!(changes(&mut s).is_empty(), "out of range or not a flag");
    assert_eq!(s.api().waypoint(PlayerId(0)), Ok(None));
}

#[test]
fn a_waypoint_change_past_the_flood_budget_is_told_later_the_latest_only() {
    let mut s = session();
    join(&mut s, addr(1));
    for i in 0..20u32 {
        report(&mut s, i + 1, addr(1), 1, [i as f32 * 10.0, 0.0]);
    }
    let told = changes(&mut s).len();
    assert!((1..=5).contains(&told), "the burst, then nothing: {told}");
    assert_eq!(
        s.api().waypoint(PlayerId(0)),
        Ok(Some([190.0, 0.0])),
        "every report is taken"
    );
    s.tick();
    assert!(changes(&mut s).is_empty(), "the budget is spent");
    s.advance(Duration::from_secs(1));
    s.tick();
    assert_eq!(changes(&mut s), vec![(0, Some([190.0, 0.0]))], "the latest, once");
    s.advance(Duration::from_secs(1));
    s.tick();
    assert!(changes(&mut s).is_empty());
}

#[test]
fn a_resource_waypoint_goes_to_its_player_and_its_echo_is_no_change() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let sends = s.api().set_waypoint(PlayerId(0), Some([300.0, 400.0])).expect("valid");
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(matches!(
        sends[0].packet,
        Outbound::SetWaypoint {
            active: true,
            pos: [300.0, 400.0],
            ..
        }
    ));
    report(&mut s, 1, addr(1), 1, [300.01, 399.99]);
    assert!(changes(&mut s).is_empty(), "the client reads back what it was given");

    let sends = s.api().set_waypoint(PlayerId(0), None).expect("valid");
    assert!(matches!(sends[0].packet, Outbound::SetWaypoint { active: false, .. }));
    assert_eq!(s.api().waypoint(PlayerId(0)), Ok(None));
    for bad in [[f32::NAN, 0.0], [MAX_WAYPOINT_COORD + 1.0, 0.0]] {
        assert_eq!(
            s.api().set_waypoint(PlayerId(0), Some(bad)),
            Err(ApiError::InvalidPosition)
        );
    }
    assert!(s.api().set_waypoint(PlayerId(9), Some([0.0, 0.0])).is_err());
}

#[test]
fn a_ground_teleport_lands_at_any_height_under_its_point() {
    let mut s = session();
    join(&mut s, addr(1));
    let sends = s
        .api()
        .teleport_to_ground(PlayerId(0), [1000.0, -1000.0, 0.0], 0.0, 0)
        .expect("valid");
    assert!(sends.iter().any(|send| matches!(
        send.packet,
        Outbound::TeleportPlayer {
            ground: true,
            pos: [1000.0, -1000.0, 0.0],
            ..
        }
    )));
    // The ground there is 180 m up: the landing ends the warp, and the frame after it moves from there.
    s.advance(Duration::from_millis(500));
    let frame = Frame {
        pos: [1000.5, -1000.5, 180.0],
        ..test_frame()
    };
    s.handle(Inbound::PlayerSync { seq: 100, frame }, addr(1));
    let pos = s.api().player(PlayerId(0)).expect("known").pos;
    assert_eq!(pos, [1000.5, -1000.5, 180.0], "the landing is taken");
}

#[test]
fn a_ground_warp_waits_for_its_client_to_stand_on_the_ground() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let to = [1000.0, -1000.0, 0.0];
    s.api().teleport_to_ground(PlayerId(0), to, 0.0, 0).expect("valid");
    // Held in the air while the ground under it streams in, longer than a hover: not a landing.
    let held = Frame {
        on_ground: false,
        ..frame_at([1000.0, -1000.0, 1000.0])
    };
    for seq in 10..70u32 {
        s.advance(Duration::from_millis(100));
        send_frame(&mut s, addr(1), seq, held);
    }
    // Then it stands 180 m up, and walks on from there.
    for seq in 70..100u32 {
        s.advance(Duration::from_millis(16));
        let step = (seq - 70) as f32 * 0.05;
        send_frame(&mut s, addr(1), seq, frame_at([1000.0 + step, -1000.0, 180.0]));
    }
    assert!(suspicions(&mut s).is_empty(), "the landing is no climb");
    assert_eq!(s.api().player(PlayerId(0)).expect("known").pos[2], 180.0);
}

#[test]
fn a_ground_warp_waits_from_when_its_client_has_the_teleport() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    let sends = s
        .api()
        .teleport_to_ground(PlayerId(0), [1000.0, -1000.0, 0.0], 0.0, 0)
        .expect("valid");
    let event = sends
        .iter()
        .find_map(|send| match send.packet {
            Outbound::TeleportPlayer { event_id, .. } => Some(event_id),
            _ => None,
        })
        .expect("a teleport");
    let held = Frame {
        on_ground: false,
        ..frame_at([1000.0, -1000.0, 1000.0])
    };
    let mut seq = 10;
    let mut hold_for = |s: &mut Session, secs: u64| {
        for _ in 0..secs * 2 {
            s.advance(Duration::from_millis(500));
            send_frame(s, addr(1), seq, held);
            seq += 1;
        }
    };
    // Delivered late: the wait has not started.
    hold_for(&mut s, 35);
    assert!(suspicions(&mut s).is_empty(), "the client has not had the teleport");
    s.handle(Inbound::ClientAck { ack: event }, addr(1));
    hold_for(&mut s, 25);
    assert!(suspicions(&mut s).is_empty(), "the client waits for the ground");
    // The wait is over: a body still up there flies.
    hold_for(&mut s, 10);
    assert!(!suspicions(&mut s).is_empty());
}

#[test]
fn a_frozen_player_is_held_where_a_ground_warp_lands_it() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    s.api()
        .teleport_to_ground(PlayerId(0), [1000.0, -1000.0, 0.0], 0.0, 0)
        .expect("valid");
    // A frame from before the teleport, standing where it was: the warp is still on its way.
    s.advance(Duration::from_millis(16));
    send_frame(&mut s, addr(1), 10, frame_at(ORIGIN));
    for seq in 11..20u32 {
        s.advance(Duration::from_millis(16));
        send_frame(&mut s, addr(1), seq, frame_at([1000.0, -1000.0, 180.0]));
    }
    assert_eq!(
        s.api().player(PlayerId(0)).expect("known").pos,
        [1000.0, -1000.0, 180.0],
        "held on the ground it landed on, not at the guess"
    );
    assert!(suspicions(&mut s).is_empty());
}
