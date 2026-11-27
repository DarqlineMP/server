use super::*;

#[test]
fn run_clock_validates_and_broadcasts_to_all() {
    // The global running-clock setter validates time + rate and enqueues a RunClock on every connected
    // player's own reliable lane (event_id 2 after the join PlayerSkills push at event_id 1).
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1

    let sends = s.api().run_clock(6, 30, 1000).expect("valid running clock");
    assert_eq!(sends.len(), 2, "RunClock goes to every connected client");
    for send in &sends {
        assert!(matches!(
            send.packet,
            Outbound::RunClock {
                hours: 6,
                minutes: 30,
                minute_ms: 1000,
                ..
            }
        ));
    }

    // Out-of-range time / rate are typed errors (no send, no policy change).
    assert_eq!(s.api().run_clock(24, 0, 1000), Err(ApiError::InvalidTime(24, 0)));
    assert_eq!(s.api().run_clock(0, 60, 1000), Err(ApiError::InvalidTime(0, 60)));
    assert_eq!(s.api().run_clock(12, 0, 0), Err(ApiError::InvalidMinuteMs(0)));
    assert_eq!(
        s.api().run_clock(12, 0, MAX_MINUTE_MS + 1),
        Err(ApiError::InvalidMinuteMs(MAX_MINUTE_MS + 1))
    );
}

#[test]
fn freeze_clock_validates_and_broadcasts_to_all() {
    // The global freeze setter validates the time and broadcasts a SetTime to every connected client
    // (the frozen counterpart of run_clock).
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1

    let sends = s.api().freeze_clock(9, 15).expect("valid freeze");
    assert_eq!(sends.len(), 2);
    for send in &sends {
        assert!(matches!(
            send.packet,
            Outbound::SetTime {
                hours: 9,
                minutes: 15,
                ..
            }
        ));
    }

    assert_eq!(s.api().freeze_clock(24, 0), Err(ApiError::InvalidTime(24, 0)));
}

#[test]
fn realtime_clock_validates_offset_and_broadcasts_real_pace() {
    // The global clock tracks the step calendar at a fixed UTC offset; clients get a RunClock
    // at real pace (60000 ms/game-minute). Out-of-range offsets are rejected before relay.
    use crate::clock::{MAX_UTC_OFFSET_MIN, MIN_UTC_OFFSET_MIN};
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1

    let sends = s.api().realtime_clock(330).expect("valid offset (UTC+5:30)");
    assert_eq!(sends.len(), 2, "RunClock goes to every connected client");
    for send in &sends {
        assert!(matches!(send.packet, Outbound::RunClock { minute_ms, .. } if minute_ms == 60_000));
    }

    assert_eq!(
        s.api().realtime_clock(MAX_UTC_OFFSET_MIN + 1),
        Err(ApiError::InvalidUtcOffset(MAX_UTC_OFFSET_MIN + 1))
    );
    assert_eq!(
        s.api().realtime_clock(MIN_UTC_OFFSET_MIN - 1),
        Err(ApiError::InvalidUtcOffset(MIN_UTC_OFFSET_MIN - 1))
    );
}

#[test]
fn realtime_clock_follows_the_step_calendar() {
    // The test calendar starts at 00:00 UTC.
    let mut s = session();
    connect(&mut s, addr(1));
    let time = |sends: Vec<Send>| match sends[0].packet {
        Outbound::RunClock { hours, minutes, .. } => (hours, minutes),
        ref other => panic!("expected RunClock, got {other:?}"),
    };
    assert_eq!(time(s.api().realtime_clock(180).expect("UTC+3")), (3, 0));
    s.advance(Duration::from_secs(90 * 60));
    assert_eq!(time(s.api().realtime_clock(180).expect("UTC+3")), (4, 30));
    assert_eq!(time(s.api().realtime_clock(-300).expect("UTC-5")), (20, 30));
}

#[test]
fn run_clock_with_no_players_changes_policy_without_sends() {
    // The policy still takes effect (a later joiner gets RunClock on connect) even with no one connected.
    let mut s = session();
    let sends = s.api().run_clock(6, 0, 500).expect("valid running clock");
    assert!(
        sends.is_empty(),
        "no connected clients -> no sends, but the policy is set"
    );

    // A newcomer now gets a RunClock right after its ServerHello / skills push.
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::RunClock { minute_ms: 500, .. })),
        "a running clock is sent to a newcomer on connect"
    );
}

#[test]
fn global_clock_changes_are_critical_on_a_full_reliable_queue() {
    // A global clock mode change must reach a client even with a full reliable queue (frozen time never self-heals), so
    // both freeze_clock and run_clock use the critical lane.
    use crate::reliable::MAX_PENDING_RELIABLE;
    let mut s = session();
    connect(&mut s, addr(1)); // id 0

    // Fill the player's reliable tx queue via the droppable lane (set_wanted uses enqueue, not enqueue_critical)
    // until it is refused — the join PlayerSkills push already used one slot. Each change is a step of its own, so
    // each takes a bundle.
    let mut filled = false;
    for _ in 0..MAX_PENDING_RELIABLE + 1 {
        if s.api().set_wanted(PlayerId(0), 1) == Err(ApiError::ReliableQueueFull) {
            filled = true;
            break;
        }
        s.seal_reliable();
    }
    assert!(
        filled,
        "expected the reliable queue to fill (droppable enqueue refused)"
    );
    // The droppable lane is now refused...
    assert_eq!(s.api().set_wanted(PlayerId(0), 1), Err(ApiError::ReliableQueueFull));

    // ...but freeze_clock is critical: it still returns and enqueues the SetTime for the client.
    let sends = s
        .api()
        .freeze_clock(9, 15)
        .expect("freeze must deliver on a full queue");
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(matches!(
        sends[0].packet,
        Outbound::SetTime {
            hours: 9,
            minutes: 15,
            ..
        }
    ));

    // run_clock is critical on a full queue too (the mode-switch broadcast must not be dropped).
    let sends = s
        .api()
        .run_clock(6, 0, 1000)
        .expect("run_clock must deliver on a full queue");
    assert_eq!(sends.len(), 1);
    assert!(matches!(
        sends[0].packet,
        Outbound::RunClock {
            hours: 6,
            minutes: 0,
            minute_ms: 1000,
            ..
        }
    ));
}

#[test]
fn kick_notifies_target_announces_leave_and_frees_the_id() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0, the kick target
    connect(&mut s, addr(2)); // id 1, stays connected
    let _ = drain!(s, Lifecycle); // clear the two connect events

    let sends = s.api().kick(PlayerId(0), "cheating").expect("known id");
    // A server-initiated kick emits a Kicked disconnect on the SAME channel as bye/timeout.
    assert_eq!(
        drain!(s, Lifecycle),
        vec![ServerEvent::PlayerDisconnected {
            id: PlayerId(0),
            reason: DisconnectReason::Kicked,
        }]
    );
    // Best-effort KickNotify to the kicked client, then PlayerLeave to everyone still connected.
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert_eq!(
        sends[0].packet,
        Outbound::KickNotify {
            reason: reason_buf("cheating")
        }
    );
    assert_eq!(sends[1].to, vec![addr(2)]);
    assert!(matches!(sends[1].packet, Outbound::PlayerLeave { id: 0, .. }));

    // The player is gone; a second kick of the same id is PlayerNotFound.
    assert!(s.api().player(PlayerId(0)).is_none());
    assert_eq!(
        s.api().kick(PlayerId(0), "again"),
        Err(ApiError::PlayerNotFound(PlayerId(0)))
    );
    assert!(
        drain!(s, Lifecycle).is_empty(),
        "a PlayerNotFound kick emits no lifecycle event"
    );
}

#[test]
fn kick_rejects_overlong_reason_without_removing() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    let _ = drain!(s, Lifecycle); // clear the connect event
    let long = "x".repeat(KICK_REASON_LEN + 1);
    assert_eq!(s.api().kick(PlayerId(0), &long), Err(ApiError::InvalidReason));
    // A rejected kick must NOT have removed the player.
    assert!(
        s.api().player(PlayerId(0)).is_some(),
        "overlong reason leaves the player connected"
    );
    assert!(
        drain!(s, Lifecycle).is_empty(),
        "a rejected kick emits no lifecycle event"
    );
}
