//! The traffic lights of the game's map (ADR 0142): one cycle that runs with the server's time for every player, and
//! what the lights show in a setting of a world scope.

use std::time::{Duration, Instant};

use crate::protocol::{PedestrianLight, TRAFFIC_CYCLE_MS, TrafficLight, TrafficLights};

/// How often a client is told the phase of the cycle again: it runs the cycle on its own clock, from a packet that may
/// have waited in its queue.
pub(crate) const TRAFFIC_LIGHTS_RESYNC_INTERVAL: Duration = Duration::from_secs(45);

// The cycle, ms from its start: north and south go first, east and west follow, pedestrians cross last.
const NORTH_SOUTH_YELLOW: u16 = 10_000;
const NORTH_SOUTH_RED: u16 = 12_000;
const EAST_WEST_YELLOW: u16 = 22_000;
const EAST_WEST_RED: u16 = 24_000;
const DO_NOT_WALK: u16 = 30_768;

/// What the lights of a world scope show at one moment. `cycle` tells whether they change by themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrafficLightsView {
    pub north_south: TrafficLight,
    pub east_west: TrafficLight,
    pub pedestrians: PedestrianLight,
    pub cycle: bool,
}

/// How far the cycle that began at `started` is at `now`, ms.
pub(crate) fn phase_ms(started: Instant, now: Instant) -> u16 {
    (now.saturating_duration_since(started).as_millis() % u128::from(TRAFFIC_CYCLE_MS)) as u16
}

/// What the cycle shows at `phase`, north-south first.
pub(crate) fn cycle_at(phase: u16) -> (TrafficLight, TrafficLight) {
    use TrafficLight::{Green, Red, Yellow};
    if phase < NORTH_SOUTH_YELLOW {
        (Green, Red)
    } else if phase < NORTH_SOUTH_RED {
        (Yellow, Red)
    } else if phase < EAST_WEST_YELLOW {
        (Red, Green)
    } else if phase < EAST_WEST_RED {
        (Red, Yellow)
    } else {
        (Red, Red)
    }
}

pub(crate) fn view_at(lights: TrafficLights, phase: u16) -> TrafficLightsView {
    match lights {
        TrafficLights::Cycle => {
            let (north_south, east_west) = cycle_at(phase);
            TrafficLightsView {
                north_south,
                east_west,
                pedestrians: if (EAST_WEST_RED..DO_NOT_WALK).contains(&phase) {
                    PedestrianLight::Walk
                } else {
                    PedestrianLight::Stop
                },
                cycle: true,
            }
        }
        TrafficLights::Fixed {
            north_south,
            east_west,
            pedestrians,
        } => TrafficLightsView {
            north_south,
            east_west,
            pedestrians,
            cycle: false,
        },
    }
}

/// The lights of each way as a game mode sets them, with the pedestrian lights that go with them.
pub(crate) fn fixed(north_south: TrafficLight, east_west: TrafficLight) -> TrafficLights {
    let unlit = |l| matches!(l, TrafficLight::Off | TrafficLight::BlinkingYellow);
    let pedestrians = if unlit(north_south) || unlit(east_west) {
        PedestrianLight::Off
    } else if (north_south, east_west) == (TrafficLight::Red, TrafficLight::Red) {
        PedestrianLight::Walk
    } else {
        PedestrianLight::Stop
    };
    TrafficLights::Fixed {
        north_south,
        east_west,
        pedestrians,
    }
}

/// The lights the cycle shows at `phase`, kept.
pub(crate) fn stopped_at(phase: u16) -> TrafficLights {
    let view = view_at(TrafficLights::Cycle, phase);
    TrafficLights::Fixed {
        north_south: view.north_south,
        east_west: view.east_west,
        pedestrians: view.pedestrians,
    }
}

/// Whether a client needs the phase to show `lights`.
pub(crate) fn runs_on_phase(lights: TrafficLights) -> bool {
    match lights {
        TrafficLights::Cycle => true,
        TrafficLights::Fixed {
            north_south, east_west, ..
        } => [north_south, east_west].contains(&TrafficLight::BlinkingYellow),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cycle_never_lets_two_ways_go_at_once_and_ends_with_the_pedestrians() {
        use PedestrianLight::{Stop, Walk};
        use TrafficLight::{Green, Red, Yellow};
        for (phase, north_south, east_west, pedestrians) in [
            (0, Green, Red, Stop),
            (9_999, Green, Red, Stop),
            (10_000, Yellow, Red, Stop),
            (12_000, Red, Green, Stop),
            (22_000, Red, Yellow, Stop),
            (24_000, Red, Red, Walk),
            (30_767, Red, Red, Walk),
            (30_768, Red, Red, Stop),
            (32_767, Red, Red, Stop),
        ] {
            let view = TrafficLightsView {
                north_south,
                east_west,
                pedestrians,
                cycle: true,
            };
            assert_eq!(view_at(TrafficLights::Cycle, phase), view, "{phase}");
            let stopped = TrafficLightsView { cycle: false, ..view };
            assert_eq!(view_at(stopped_at(phase), 0), stopped, "stopped at {phase}");
        }
    }

    #[test]
    fn pedestrians_cross_at_fixed_lights_only_while_both_ways_are_red() {
        use TrafficLight::{BlinkingYellow, Green, Off, Red};
        // Late enough in the cycle for its own pedestrians to stop.
        let pedestrians = |north_south, east_west| view_at(fixed(north_south, east_west), 32_000).pedestrians;
        assert_eq!(pedestrians(Red, Red), PedestrianLight::Walk);
        assert_eq!(pedestrians(Red, Green), PedestrianLight::Stop);
        assert_eq!(pedestrians(BlinkingYellow, BlinkingYellow), PedestrianLight::Off);
        assert_eq!(pedestrians(Red, Off), PedestrianLight::Off);
    }

    #[test]
    fn the_phase_starts_over_with_every_cycle() {
        let started = Instant::now();
        let at = |ms| phase_ms(started, started + Duration::from_millis(ms));
        assert_eq!((at(0), at(32_767), at(32_768), at(32_768 * 5 + 7)), (0, 32_767, 0, 7));
    }
}
