use super::*;
use crate::roster::INPUT_SETTLE;

const STEP: Duration = Duration::from_secs(1);

fn idle(s: &mut Session) -> Duration {
    s.api().player(PlayerId(0)).expect("connected").idle
}

// The camera front turned `degrees` from +y about the vertical.
fn turned(degrees: f32) -> [f32; 3] {
    let r = degrees.to_radians();
    [r.sin(), r.cos(), 0.0]
}

// A player on foot at `pos` holding no key and looking along +y.
fn still(pos: [f32; 3]) -> Frame {
    Frame {
        pos,
        keys: 0,
        cam: turned(0.0),
        vel: [0.0; 3],
        move_state: 0,
        ..frame_at(pos)
    }
}

// The frame of addr(1) a second after the last, as `seq`, from a client that has every event sent before it; returns
// the next seq.
fn step(s: &mut Session, seq: u32, frame: Frame) -> u32 {
    s.advance(STEP);
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    sync(s, addr(1), seq, frame);
    seq + 1
}

// The frame of addr(1) a second after the last, from a client that does not have the latest events yet.
fn step_unacked(s: &mut Session, seq: u32, frame: Frame) -> u32 {
    s.advance(STEP);
    sync(s, addr(1), seq, frame);
    seq + 1
}

// `secs` frames of addr(1), a second apart; returns the next seq.
fn hold(s: &mut Session, mut seq: u32, frame: Frame, secs: u32) -> u32 {
    for _ in 0..secs {
        seq = step(s, seq, frame);
    }
    seq
}

// `frames` of addr(1), `tick` apart, as `step` sends them; returns the next seq.
fn ticks(s: &mut Session, mut seq: u32, tick: Duration, frames: impl IntoIterator<Item = Frame>) -> u32 {
    for frame in frames {
        s.advance(tick);
        s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        sync(s, addr(1), seq, frame);
        seq += 1;
    }
    seq
}

#[test]
fn a_still_player_accumulates_idle_time_and_its_input_resets_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = test_frame().pos;
    sync(&mut s, addr(1), 1, still(at));
    let start = idle(&mut s);
    let mut seq = hold(&mut s, 2, still(at), 30);
    assert_eq!(idle(&mut s), start + 30 * STEP, "a still player");

    let sway = Frame {
        pos: [at[0] + 1.5, at[1], at[2] + 4.0],
        cam: turned(4.0),
        ..still(at)
    };
    seq = step(&mut s, seq, sway);
    assert_eq!(
        idle(&mut s),
        start + 31 * STEP,
        "a sway of the camera and a shift of the body, a fall"
    );

    seq = step(
        &mut s,
        seq,
        Frame {
            keys: 0x0001,
            ..still(at)
        },
    );
    assert_eq!(idle(&mut s), Duration::ZERO, "a key goes down");
    seq = hold(
        &mut s,
        seq,
        Frame {
            keys: 0x0001,
            ..still(at)
        },
        5,
    );
    assert_eq!(idle(&mut s), 5 * STEP, "a held key is no change");
    seq = step(&mut s, seq, still(at));
    assert_eq!(idle(&mut s), Duration::ZERO, "the key goes up");

    seq = hold(
        &mut s,
        seq,
        Frame {
            cam: turned(3.0),
            ..still(at)
        },
        2,
    );
    seq = step(
        &mut s,
        seq,
        Frame {
            cam: turned(6.0),
            ..still(at)
        },
    );
    assert_eq!(idle(&mut s), Duration::ZERO, "a slow turn past the threshold");

    seq = hold(
        &mut s,
        seq,
        Frame {
            cam: turned(6.0),
            ..still(at)
        },
        3,
    );
    assert_eq!(idle(&mut s), 3 * STEP);
    step(
        &mut s,
        seq,
        Frame {
            pos: [at[0] + 3.0, at[1], at[2]],
            cam: turned(6.0),
            ..still(at)
        },
    );
    assert_eq!(idle(&mut s), Duration::ZERO, "a walk");
}

#[test]
fn a_paused_game_is_idle_whatever_its_frames_show() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = test_frame().pos;
    sync(&mut s, addr(1), 1, still(at));
    let start = idle(&mut s);
    let mut seq = hold(&mut s, 2, still(at), 2);

    let menu = |x: f32, keys: u32, degrees: f32| Frame {
        paused: true,
        pos: [at[0] + x, at[1], at[2]],
        keys,
        cam: turned(degrees),
        ..still(at)
    };
    seq = step(&mut s, seq, menu(0.0, 0x0001, 0.0));
    seq = step(&mut s, seq, menu(10.0, 0x0080, 40.0));
    seq = step(&mut s, seq, menu(20.0, 0, 90.0));
    assert!(s.api().player(PlayerId(0)).expect("connected").paused);
    assert_eq!(idle(&mut s), start + 5 * STEP, "the world runs under the menu");

    // Back from the menu somewhere else and looking elsewhere: only a change after that counts.
    let back = Frame {
        pos: [at[0] + 25.0, at[1], at[2]],
        cam: turned(120.0),
        ..still(at)
    };
    seq = hold(&mut s, seq, back, 3);
    assert!(!s.api().player(PlayerId(0)).expect("connected").paused);
    assert_eq!(idle(&mut s), start + 8 * STEP, "the resume is no input");
    step(&mut s, seq, Frame { keys: 0x0001, ..back });
    assert_eq!(idle(&mut s), Duration::ZERO);
}

#[test]
fn a_respawn_is_no_input() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = test_frame().pos;
    sync(&mut s, addr(1), 1, still(at));
    let start = idle(&mut s);
    let mut seq = hold(&mut s, 2, still(at), 2);

    kill(&mut s, addr(1));
    let corpse = |keys: u32| Frame {
        alive: false,
        keys,
        ..still(at)
    };
    seq = step(&mut s, seq, corpse(0x0001));
    seq = step(&mut s, seq, corpse(0x0020));
    s.advance(MIN_RESPAWN_TIME - 2 * STEP);
    s.handle(Inbound::RespawnRequest, addr(1));
    // The respawn rides outside the reliable lane: its client has the lane's events but lives the new life only later.
    for _ in 0..3 {
        seq = step(&mut s, seq, corpse(0));
    }

    // The new life starts elsewhere, its camera swings behind it, and it holds another key.
    let spawn = s.api().spawn_point().pos;
    let born = |degrees: f32| Frame {
        keys: 0x0010,
        cam: turned(degrees),
        ..still(spawn)
    };
    let tick = INPUT_SETTLE / 4;
    seq = ticks(&mut s, seq, tick, [born(90.0), born(150.0), born(180.0)]);
    seq = hold(&mut s, seq, born(180.0), 3);
    let elapsed = 2 * STEP + MIN_RESPAWN_TIME + 6 * STEP + 3 * tick;
    assert_eq!(idle(&mut s), start + elapsed, "death and respawn are no input");
    step(&mut s, seq, born(0.0));
    assert_eq!(idle(&mut s), Duration::ZERO, "a turn of the new life");
}

#[test]
fn a_teleport_by_the_server_is_no_input() {
    let at = [100.0, 100.0, 10.0];
    let (mut s, _, _) = strict_pair(at);
    sync(&mut s, addr(1), 2, still(at));
    let start = idle(&mut s);
    let mut seq = hold(&mut s, 3, still(at), 3);

    let to = [400.0, 100.0, 10.0];
    s.api().teleport(PlayerId(0), to, 180.0, 0).expect("teleport");
    // A frame from before it, then the landing and the camera swinging behind the new heading, within the settle.
    let tick = INPUT_SETTLE / 4;
    let swing = [
        still(at),
        Frame {
            cam: turned(90.0),
            ..still(to)
        },
        Frame {
            cam: turned(180.0),
            ..still(to)
        },
    ];
    seq = ticks(&mut s, seq, tick, swing);
    seq = hold(
        &mut s,
        seq,
        Frame {
            cam: turned(180.0),
            ..still(to)
        },
        3,
    );
    assert_eq!(idle(&mut s), start + 6 * STEP + 3 * tick, "the teleport is no input");

    step(
        &mut s,
        seq,
        Frame {
            pos: [to[0] + 3.0, to[1], to[2]],
            cam: turned(180.0),
            ..still(to)
        },
    );
    assert_eq!(idle(&mut s), Duration::ZERO, "a walk from where it landed");
}

#[test]
fn a_camera_or_a_seat_the_server_changes_is_no_input() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    sync(&mut s, addr(1), 1, still(at));
    let start = idle(&mut s);
    let mut seq = hold(&mut s, 2, still(at), 2);

    // Behind the player: after a frame from before the command its camera snaps round.
    s.api().reset_camera(PlayerId(0)).expect("camera");
    let tick = INPUT_SETTLE / 4;
    seq = ticks(
        &mut s,
        seq,
        tick,
        [
            still(at),
            Frame {
                cam: turned(150.0),
                ..still(at)
            },
        ],
    );
    seq = hold(
        &mut s,
        seq,
        Frame {
            cam: turned(150.0),
            ..still(at)
        },
        3,
    );
    assert_eq!(idle(&mut s), start + 5 * STEP + 2 * tick, "a camera command");

    // Seated at the wheel of a car parked a few meters away: its client has the command at once, but seats the body
    // only once it has the car, well after the settle.
    let parked = [at[0] + 5.0, at[1], at[2]];
    let car = infernus_at(&mut s, parked);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(car), 0)
        .expect("seat");
    let seated = |degrees: f32| Frame {
        pos: parked,
        cam: turned(degrees),
        ..still(at)
    };
    seq = hold(&mut s, seq, still(at), 3);
    seq = ticks(&mut s, seq, tick, [seated(0.0), seated(40.0)]);
    seq = hold(&mut s, seq, seated(40.0), 3);
    assert_eq!(idle(&mut s), start + 11 * STEP + 4 * tick, "a seat command");

    // The car moves by its driver's vehicle frames.
    vehicle_frame(
        &mut s,
        addr(1),
        car,
        driving_state([parked[0] + 10.0, parked[1], parked[2]]),
    );
    step(&mut s, seq, seated(40.0));
    assert_eq!(idle(&mut s), Duration::ZERO, "the driver drives off");
}

#[test]
fn a_passenger_counts_by_its_keys_alone() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    let car = infernus_at(&mut s, at);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(car), 1)
        .expect("seat");
    sync(&mut s, addr(1), 1, still(at));
    let start = idle(&mut s);
    let mut seq = hold(&mut s, 2, still(at), 2);

    // Driven along a curve, its camera following the car.
    for (i, degrees) in [20.0, 45.0, 90.0].into_iter().enumerate() {
        let x = 20.0 * (i + 1) as f32;
        seq = step(
            &mut s,
            seq,
            Frame {
                pos: [at[0] + x, at[1], at[2]],
                cam: turned(degrees),
                ..still(at)
            },
        );
    }
    assert_eq!(idle(&mut s), start + 5 * STEP, "riding is no input");
    step(
        &mut s,
        seq,
        Frame {
            keys: 0x0100,
            ..still(at)
        },
    );
    assert_eq!(idle(&mut s), Duration::ZERO, "a drive-by aim");
}

#[test]
fn the_free_camera_of_an_edit_session_is_input() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = test_frame().pos;
    sync(&mut s, addr(1), 1, still(at));
    s.api().begin_edit(PlayerId(0), 1.0, 15.0, None).expect("session");
    let seq = hold(
        &mut s,
        2,
        Frame {
            keys: 0x0001,
            ..still(at)
        },
        4,
    );
    let before = idle(&mut s);
    assert!(before >= 4 * STEP, "the session takes the player's controls");
    let report = |seq: u32, y: f32| Inbound::EditCamera {
        seq,
        pos: [at[0], at[1] + y, at[2]],
        front: [1.0, 0.0, 0.0],
    };
    s.handle(report(0, 5.0), addr(1));
    assert_eq!(idle(&mut s), before, "the first report shows where the camera starts");
    s.advance(STEP);
    s.handle(report(1, 5.0), addr(1));
    assert_eq!(idle(&mut s), before + STEP, "the client repeats an unmoved camera");
    s.handle(report(2, 6.0), addr(1));
    assert_eq!(idle(&mut s), Duration::ZERO, "the player flew its camera");
    step(&mut s, seq, still(at));
    assert_eq!(idle(&mut s), STEP);
}

#[test]
fn a_freeze_by_the_server_is_no_input() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = test_frame().pos;
    let held = Frame {
        keys: 0x0001,
        ..still(at)
    };
    sync(&mut s, addr(1), 1, held);
    let start = idle(&mut s);
    let mut seq = hold(&mut s, 2, held, 2);
    // A frame from before the freeze, then the frozen client's, which hold no key.
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    seq = step_unacked(&mut s, seq, held);
    seq = hold(&mut s, seq, still(at), 2);
    // A frame from before the thaw, then the key the player kept down all along.
    s.api().set_frozen(PlayerId(0), false).expect("thaw");
    seq = step_unacked(&mut s, seq, still(at));
    seq = hold(&mut s, seq, held, 3);
    assert_eq!(
        idle(&mut s),
        start + 9 * STEP,
        "the freeze and its end, with a key held throughout"
    );
    step(&mut s, seq, still(at));
    assert_eq!(idle(&mut s), Duration::ZERO, "the key goes up");
}

#[test]
fn a_freeze_and_its_end_between_two_frames_are_no_input() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = test_frame().pos;
    let held = Frame {
        keys: 0x0001,
        ..still(at)
    };
    sync(&mut s, addr(1), 1, held);
    let start = idle(&mut s);
    let mut seq = hold(&mut s, 2, held, 2);
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    s.api().set_frozen(PlayerId(0), false).expect("thaw");
    // A frame of its client while frozen, which holds no key, then the key the player kept down.
    seq = step_unacked(&mut s, seq, still(at));
    seq = hold(&mut s, seq, held, 3);
    assert_eq!(idle(&mut s), start + 6 * STEP);
    step(&mut s, seq, still(at));
    assert_eq!(idle(&mut s), Duration::ZERO, "the key goes up");
}

#[test]
fn a_server_move_that_arrives_late_is_no_input() {
    let at = [100.0, 100.0, 10.0];
    let (mut s, _, _) = strict_pair(at);
    sync(&mut s, addr(1), 2, still(at));
    let start = idle(&mut s);
    let mut seq = hold(&mut s, 3, still(at), 3);

    // A short move, so a frame from before it lands it; its client has it well after the settle would have run out.
    let to = [110.0, 100.0, 10.0];
    s.api().teleport(PlayerId(0), to, 180.0, 0).expect("teleport");
    for _ in 0..3 {
        seq = step_unacked(&mut s, seq, still(at));
    }
    assert!(INPUT_SETTLE < 3 * STEP);
    let tick = INPUT_SETTLE / 4;
    let swing = [
        Frame {
            cam: turned(90.0),
            ..still(to)
        },
        Frame {
            cam: turned(180.0),
            ..still(to)
        },
    ];
    seq = ticks(&mut s, seq, tick, swing);
    seq = hold(
        &mut s,
        seq,
        Frame {
            cam: turned(180.0),
            ..still(to)
        },
        3,
    );
    assert_eq!(
        idle(&mut s),
        start + 9 * STEP + 2 * tick,
        "the late teleport is no input"
    );

    step(
        &mut s,
        seq,
        Frame {
            pos: [to[0] + 3.0, to[1], to[2]],
            cam: turned(180.0),
            ..still(to)
        },
    );
    assert_eq!(idle(&mut s), Duration::ZERO, "a walk from where it landed");
}

#[test]
fn a_menu_opened_again_at_once_is_no_input() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = test_frame().pos;
    sync(&mut s, addr(1), 1, still(at));
    let held = Frame {
        keys: 0x0001,
        ..still(at)
    };
    let menu = Frame {
        paused: true,
        ..still(at)
    };
    let mut seq = step(&mut s, 2, still(at));
    seq = step(&mut s, seq, held);
    assert_eq!(idle(&mut s), Duration::ZERO, "a key goes down");

    // Into the menu, back with the key still held, and into the menu again before the server takes another pause edge.
    seq = step(&mut s, seq, menu);
    seq = step(&mut s, seq, held);
    let tick = PAUSE_EDGE_INTERVAL / 4;
    ticks(&mut s, seq, tick, [menu, menu]);
    assert!(
        !s.api().player(PlayerId(0)).expect("connected").paused,
        "the edge waits"
    );
    assert_eq!(
        idle(&mut s),
        2 * STEP + 2 * tick,
        "a frame from the menu shows no input"
    );
}

#[test]
fn world_bounds_that_move_the_body_are_no_input() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = test_frame().pos;
    sync(&mut s, addr(1), 1, still(at));
    let start = idle(&mut s);
    let mut seq = hold(&mut s, 2, still(at), 2);

    // Their east edge runs 10 m west of the body: its client puts it on the edge, and the server holds its frames there.
    let edge = at[0] - 10.0;
    let bounds = ([edge - 50.0, at[1] - 50.0], [edge, at[1] + 50.0]);
    s.api().set_world_bounds(PlayerId(0), Some(bounds)).expect("bounds");
    seq = step(&mut s, seq, still(at));
    let on_edge = [edge, at[1], at[2]];
    seq = hold(&mut s, seq, still(on_edge), 3);
    assert_eq!(idle(&mut s), start + 6 * STEP, "the bounds are no input");

    step(&mut s, seq, still([edge - 3.0, at[1], at[2]]));
    assert_eq!(idle(&mut s), Duration::ZERO, "a walk from the edge");
}
