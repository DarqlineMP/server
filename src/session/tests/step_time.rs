use super::*;

#[test]
fn uptime_is_the_step_time_in_milliseconds_since_the_start() {
    let mut s = session();
    assert_eq!(s.api().uptime_ms(), 0);

    s.advance(Duration::from_millis(1_234));
    let first = s.api().uptime_ms();
    assert_eq!(first, 1_234, "it moves exactly with the step time");
    assert_eq!(s.api().uptime_ms(), first, "one value within a step");

    s.advance(Duration::from_micros(999));
    assert_eq!(s.api().uptime_ms(), first, "whole milliseconds");
    s.advance(Duration::from_micros(1));
    assert_eq!(s.api().uptime_ms(), first + 1);

    let earlier = s.now() - Duration::from_secs(1);
    s.set_now(earlier);
    assert_eq!(
        s.api().uptime_ms(),
        first + 1,
        "a step in the past does not take it back"
    );

    s.set_wall_clock(s.now(), crate::test_support::UNIX_START - 3_600);
    assert_eq!(s.api().uptime_ms(), first + 1, "the calendar set back does not move it");
}
