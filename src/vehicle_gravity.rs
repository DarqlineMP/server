//! What a vehicle's own gravity (ADR 0143) lets it do past its handling, and the changes of it a client may not have
//! taken yet.

use std::time::{Duration, Instant};

use crate::protocol::DEFAULT_GRAVITY;

/// How long after a client acknowledged a new gravity a frame from before it may still arrive.
const ACK_GRACE: Duration = Duration::from_secs(1);

// A pull across smaller than this does not move a vehicle on the ground: rounding of a vector meant to point down.
const SIDEWAYS_MIN: f32 = 1.0e-4;

/// How a gravity lets a vehicle climb, the freest first (ADR 0093).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Climb {
    /// It pulls up: the vehicle rises as fast as its frames may carry.
    PulledUp,
    /// It is lighter than the game's: a jump keeps its climb up to the vehicle's speed.
    Light,
    /// The game's gravity or a heavier one.
    Game,
}

impl Climb {
    /// Of a gravity that pulls down with `gravity`, units per step a step.
    pub(crate) fn of(gravity: f32) -> Self {
        if gravity < 0.0 {
            Climb::PulledUp
        } else if gravity < DEFAULT_GRAVITY {
            Climb::Light
        } else {
            Climb::Game
        }
    }
}

/// What the gravities a vehicle may be falling by let it do, the freest of each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pull {
    pub(crate) climb: Climb,
    /// It falls sideways: across the ground too as fast as its frames may carry.
    pub(crate) sideways: bool,
    /// It may fall by the gravity of its world.
    pub(crate) world: bool,
}

impl Pull {
    /// Of a vehicle's own gravity, None while it falls by its world's.
    pub(crate) fn of(gravity: Option<[f32; 3]>) -> Self {
        let Some([x, y, z]) = gravity else {
            return Self {
                climb: Climb::Game,
                sideways: false,
                world: true,
            };
        };
        let sideways = x.hypot(y) > SIDEWAYS_MIN;
        Self {
            // A curved wall turns a fall sideways into a climb at the same speed.
            climb: if sideways { Climb::PulledUp } else { Climb::of(-z) },
            sideways,
            world: false,
        }
    }

    pub(crate) fn with(self, other: Self) -> Self {
        Self {
            climb: self.climb.min(other.climb),
            sideways: self.sideways || other.sideways,
            world: self.world || other.world,
        }
    }
}

/// The gravities of vehicles a client may still run after newer ones were sent to it: until `ACK_GRACE` past its
/// acknowledgement of the newest.
#[derive(Debug, Clone, Default)]
pub(crate) struct VehicleGravityChanges(Vec<Change>);

#[derive(Debug, Clone, Copy)]
struct Change {
    vehicle: u32,
    event: u32,
    before: Pull,
    acked: Option<Instant>,
}

impl VehicleGravityChanges {
    /// Notes that `vehicle` goes from a gravity of `before` to another, sent in reliable event `event`.
    pub(crate) fn note(&mut self, vehicle: u32, event: u32, before: Pull, now: Instant) {
        let before = self
            .earlier(vehicle, now)
            .map_or(before, |earlier| earlier.with(before));
        self.0.retain(|c| c.vehicle != vehicle);
        self.0.push(Change {
            vehicle,
            event,
            before,
            acked: None,
        });
    }

    /// Notes when the client acknowledged each change and forgets the settled ones.
    pub(crate) fn note_acks(&mut self, acked: impl Fn(u32) -> bool, now: Instant) {
        for c in self.0.iter_mut().filter(|c| c.acked.is_none() && acked(c.event)) {
            c.acked = Some(now);
        }
        self.0.retain(|c| c.live(now));
    }

    /// What the gravities before the newest one of `vehicle` let the client's copy do now, None once it has taken it.
    pub(crate) fn earlier(&self, vehicle: u32, now: Instant) -> Option<Pull> {
        self.0
            .iter()
            .find(|c| c.vehicle == vehicle && c.live(now))
            .map(|c| c.before)
    }

    /// The vehicle is gone, or starts a new life.
    pub(crate) fn forget(&mut self, vehicle: u32) {
        self.0.retain(|c| c.vehicle != vehicle);
    }
}

impl Change {
    fn live(&self, now: Instant) -> bool {
        self.acked.is_none_or(|t| now.saturating_duration_since(t) < ACK_GRACE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_frees_what_it_moves_the_vehicle_by() {
        let down = Pull::of(Some([0.0, 0.0, -DEFAULT_GRAVITY]));
        assert_eq!((down.climb, down.sideways, down.world), (Climb::Game, false, false));
        assert_eq!(Pull::of(Some([0.0, 0.0, -0.002])).climb, Climb::Light);
        assert_eq!(Pull::of(Some([0.0; 3])).climb, Climb::Light);
        assert_eq!(Pull::of(Some([0.0, 0.0, 0.008])).climb, Climb::PulledUp);
        let wall = Pull::of(Some([0.0, 0.008, -0.05]));
        assert_eq!((wall.climb, wall.sideways), (Climb::PulledUp, true));
        assert!(Pull::of(None).world);
    }

    #[test]
    fn an_earlier_gravity_counts_until_the_grace_after_the_newest_is_acked() {
        let t0 = Instant::now();
        let mut changes = VehicleGravityChanges::default();
        changes.note(7, 1, Pull::of(None), t0);
        changes.note(7, 2, Pull::of(Some([0.008, 0.0, 0.0])), t0);
        changes.note_acks(|event| event == 1, t0);
        let late = t0 + Duration::from_secs(30);
        let earlier = changes.earlier(7, late).expect("the newest is not acked");
        assert!(earlier.sideways && earlier.world, "both before it");
        assert_eq!(changes.earlier(8, late), None);

        changes.note_acks(|event| event == 2, late);
        assert!(changes.earlier(7, late + ACK_GRACE / 2).is_some());
        assert_eq!(changes.earlier(7, late + ACK_GRACE), None);
        changes.note_acks(|_| true, late + ACK_GRACE);
        assert!(changes.0.is_empty(), "settled");
    }
}
