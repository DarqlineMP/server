//! The world's own step without a packet: what `step_world` sends once its time comes, and nothing before.

use super::super::*;
use crate::test_support::{TEST_BINDING, addr, nm_at};

#[test]
fn a_running_clock_is_resynced_once_its_interval_is_up() {
    let start = Instant::now();
    let mut r = Roster::new(start);
    r.register(addr(1), nm_at(addr(1)), TEST_BINDING).expect("a free slot");
    let mut clock = ClockPolicy::new(start);
    assert!(
        r.step_world(&clock, TickPart::WHOLE).is_empty(),
        "a frozen clock is never resynced"
    );

    clock.set_running(start, 12, 0, 1000);
    r.set_now(start + CLOCK_RESYNC_INTERVAL / 2);
    assert!(r.step_world(&clock, TickPart::WHOLE).is_empty(), "within the interval");

    r.set_now(start + CLOCK_RESYNC_INTERVAL);
    let sends = r.step_world(&clock, TickPart::WHOLE);
    assert_eq!(sends.len(), 1, "{sends:?}");
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(
        r.step_world(&clock, TickPart::WHOLE).is_empty(),
        "the next resync waits a whole interval again"
    );
}

#[test]
fn the_resync_skips_a_player_with_its_own_time() {
    let start = Instant::now();
    let mut r = Roster::new(start);
    let (own, ..) = r.register(addr(1), nm_at(addr(1)), TEST_BINDING).expect("a free slot");
    r.register(addr(2), nm_at(addr(2)), TEST_BINDING).expect("a free slot");
    assert!(r.set_time(own, 23, 0).is_ok(), "own time");
    let mut clock = ClockPolicy::new(start);
    clock.set_running(start, 12, 0, 1000);
    r.set_now(start + CLOCK_RESYNC_INTERVAL);
    let resyncs: Vec<_> = r
        .step_world(&clock, TickPart::WHOLE)
        .into_iter()
        .filter(|send| matches!(send.packet, Outbound::RunClock { .. }))
        .collect();
    assert_eq!(resyncs.len(), 1, "{resyncs:?}");
    assert_eq!(resyncs[0].to, vec![addr(2)]);
    assert_eq!(r.player_time(own, &clock), Some((23, 0)));
}
