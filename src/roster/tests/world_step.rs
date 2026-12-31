//! The world's own step without a packet: what `step_world` sends once its time comes, and nothing before.

use super::super::*;
use crate::protocol::{PedestrianLight, TRAFFIC_CYCLE_MS, TrafficLight, TrafficLights};
use crate::test_support::{TEST_BINDING, addr, nm_at};

// The clock's own packets of a step.
fn clocks(sends: Vec<Send>) -> Vec<Send> {
    sends
        .into_iter()
        .filter(|send| matches!(send.packet, Outbound::RunClock { .. }))
        .collect()
}

#[test]
fn a_running_clock_is_resynced_once_its_interval_is_up() {
    let start = Instant::now();
    let mut r = Roster::new(start);
    r.register(addr(1), nm_at(addr(1)), TEST_BINDING).expect("a free slot");
    let mut clock = ClockPolicy::new(start);
    assert!(
        clocks(r.step_world(&clock, TickPart::WHOLE)).is_empty(),
        "a frozen clock is never resynced"
    );

    clock.set_running(start, 12, 0, 1000);
    r.set_now(start + CLOCK_RESYNC_INTERVAL / 2);
    assert!(
        clocks(r.step_world(&clock, TickPart::WHOLE)).is_empty(),
        "within the interval"
    );

    r.set_now(start + CLOCK_RESYNC_INTERVAL);
    let sends = clocks(r.step_world(&clock, TickPart::WHOLE));
    assert_eq!(sends.len(), 1, "{sends:?}");
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(
        clocks(r.step_world(&clock, TickPart::WHOLE)).is_empty(),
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
    let resyncs = clocks(r.step_world(&clock, TickPart::WHOLE));
    assert_eq!(resyncs.len(), 1, "{resyncs:?}");
    assert_eq!(resyncs[0].to, vec![addr(2)]);
    assert_eq!(r.player_time(own, &clock), Some((23, 0)));
}

#[test]
fn the_phase_of_the_traffic_lights_is_told_again_only_where_they_need_it() {
    let start = Instant::now();
    let mut r = Roster::new(start);
    let clock = ClockPolicy::new(start);
    r.register(addr(1), nm_at(addr(1)), TEST_BINDING).expect("a free slot");
    r.register(addr(2), nm_at(addr(2)), TEST_BINDING).expect("a free slot");
    let told = |sends: Vec<Send>| {
        let mut told: Vec<_> = sends
            .iter()
            .filter_map(|send| match send.packet {
                Outbound::TrafficLights { lights, phase_ms, .. } => Some((send.to[0], lights, phase_ms)),
                _ => None,
            })
            .collect();
        told.sort_by_key(|&(to, ..)| to);
        told
    };
    let cycle = TrafficLights::Cycle;
    assert_eq!(
        told(r.step_world(&clock, TickPart::WHOLE)),
        vec![(addr(1), cycle, 0), (addr(2), cycle, 0)]
    );
    r.set_now(start + TRAFFIC_LIGHTS_RESYNC_INTERVAL / 2);
    assert!(
        told(r.step_world(&clock, TickPart::WHOLE)).is_empty(),
        "within the interval"
    );
    r.set_now(start + TRAFFIC_LIGHTS_RESYNC_INTERVAL);
    let phase = (TRAFFIC_LIGHTS_RESYNC_INTERVAL.as_millis() % u128::from(TRAFFIC_CYCLE_MS)) as u16;
    assert_eq!(
        told(r.step_world(&clock, TickPart::WHOLE)),
        vec![(addr(1), cycle, phase), (addr(2), cycle, phase)],
        "one phase for everyone"
    );

    let red = TrafficLights::Fixed {
        north_south: TrafficLight::Red,
        east_west: TrafficLight::Red,
        pedestrians: PedestrianLight::Walk,
    };
    let (_, sends) = r.add_traffic_lights(red, WorldScope::default()).expect("room");
    assert_eq!(told(sends).len(), 2);
    r.set_now(start + TRAFFIC_LIGHTS_RESYNC_INTERVAL * 2);
    assert!(
        told(r.step_world(&clock, TickPart::WHOLE)).is_empty(),
        "lights that stay the same need no phase"
    );
}

#[test]
fn a_phase_with_no_room_in_the_queue_is_told_once_there_is_room() {
    let start = Instant::now();
    let mut r = Roster::new(start);
    let clock = ClockPolicy::new(start);
    let (id, ..) = r.register(addr(1), nm_at(addr(1)), TEST_BINDING).expect("a free slot");
    let phases = |sends: Vec<Send>| -> Vec<u16> {
        sends
            .iter()
            .filter_map(|send| match send.packet {
                Outbound::TrafficLights { phase_ms, .. } => Some(phase_ms),
                _ => None,
            })
            .collect()
    };
    assert_eq!(phases(r.step_world(&clock, TickPart::WHOLE)), vec![0]);
    r.saturate_reliable_tx(id);
    let due = start + TRAFFIC_LIGHTS_RESYNC_INTERVAL;
    r.set_now(due);
    assert!(phases(r.step_world(&clock, TickPart::WHOLE)).is_empty(), "no room");

    let later = due + Duration::from_secs(1);
    r.set_now(later);
    let c = r.clients.get_mut(&addr(1)).expect("registered");
    c.reliable.seal();
    c.reliable.ack(u32::MAX, later);
    let phase = ((later - start).as_millis() % u128::from(TRAFFIC_CYCLE_MS)) as u16;
    assert_eq!(phases(r.step_world(&clock, TickPart::WHOLE)), vec![phase]);
    assert!(phases(r.step_world(&clock, TickPart::WHOLE)).is_empty(), "told once");
}
