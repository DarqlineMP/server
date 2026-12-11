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
