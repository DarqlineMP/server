//! Game time as a client runs it (ADR 0139): the game speed of a world scope makes it pass faster or slower than the
//! server's. Whatever the game times is measured on it; what the network or the server times stays on the server's clock.

use std::time::{Duration, Instant};

use crate::protocol::GAME_SPEED;

/// How fast a client's game may be running: a frame may have been sent under any speed between the two.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GameSpeed {
    pub(crate) slowest: f32,
    pub(crate) fastest: f32,
}

impl Default for GameSpeed {
    fn default() -> Self {
        Self::of(GAME_SPEED)
    }
}

impl GameSpeed {
    pub(crate) fn of(speed: f32) -> Self {
        Self {
            slowest: speed,
            fastest: speed,
        }
    }

    pub(crate) fn with(self, other: Self) -> Self {
        Self {
            slowest: self.slowest.min(other.slowest),
            fastest: self.fastest.max(other.fastest),
        }
    }
}

/// A moment on the server's clock and on the game's, by the most game time that may have passed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Moment {
    pub(crate) real: Instant,
    pub(crate) game: Instant,
    pub(crate) fastest: f32,
}

/// At the game's own speed the two clocks are one.
impl From<Instant> for Moment {
    fn from(now: Instant) -> Self {
        Self {
            real: now,
            game: now,
            fastest: GAME_SPEED,
        }
    }
}

/// The game time of one client, or of a body it steps. The server does not know when a new speed reached the client, so
/// it keeps two readings: a check that asks whether enough time has passed takes the most, one that asks whether too much
/// has takes the least. A reading compares only with an earlier one of the same kind.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GameClock {
    speed: GameSpeed,
    at: Instant,
    least: Instant,
    most: Instant,
}

impl GameClock {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            speed: GameSpeed::default(),
            at: now,
            least: now,
            most: now,
        }
    }

    pub(crate) fn at_speed(speed: f32, now: Instant) -> Self {
        Self {
            speed: GameSpeed::of(speed),
            ..Self::new(now)
        }
    }

    /// Takes the speeds the client may run at now. Any of them may already have held since the last call.
    pub(crate) fn observe(&mut self, speed: GameSpeed, now: Instant) {
        self.speed = self.speed.with(speed);
        self.run_to(now);
        self.speed = speed;
    }

    /// Changes the speed at `now` exactly.
    pub(crate) fn set(&mut self, speed: f32, now: Instant) {
        if self.speed == GameSpeed::of(speed) {
            return;
        }
        self.run_to(now);
        self.speed = GameSpeed::of(speed);
    }

    /// Runs both readings up to `now`: a speed observed later does not recount the time before.
    pub(crate) fn settle(&mut self, now: Instant) {
        self.run_to(now);
    }

    fn run_to(&mut self, now: Instant) {
        (self.least, self.most) = (self.least(now), self.most(now));
        self.at = self.at.max(now);
    }

    pub(crate) fn speed(&self) -> GameSpeed {
        self.speed
    }

    /// The least game time that may have passed by `now`.
    pub(crate) fn least(&self, now: Instant) -> Instant {
        self.least + scaled(now.saturating_duration_since(self.at), self.speed.slowest)
    }

    /// The most game time that may have passed by `now`.
    pub(crate) fn most(&self, now: Instant) -> Instant {
        self.most + scaled(now.saturating_duration_since(self.at), self.speed.fastest)
    }

    /// When the least reading gets to `game` at the speeds of `now`: `now` once it has.
    pub(crate) fn least_reaches(&self, game: Instant, now: Instant) -> Instant {
        now + game
            .saturating_duration_since(self.least(now))
            .div_f64(f64::from(self.speed.slowest))
    }

    pub(crate) fn moment(&self, now: Instant) -> Moment {
        Moment {
            real: now,
            game: self.most(now),
            fastest: self.speed.fastest,
        }
    }

    /// The earliest and the latest moment, on the reading of `moment`, of something that happened within `from..=to`.
    /// `to` may still be ahead of `now`.
    pub(crate) fn span(&self, from: Instant, to: Instant, now: Instant) -> (Instant, Instant) {
        let game = self.most(now);
        let back = |t: Instant, speed: f32| {
            game.checked_sub(scaled(now.saturating_duration_since(t), speed))
                .unwrap_or(game)
        };
        let latest = if to > now {
            game + scaled(to - now, self.speed.fastest)
        } else {
            back(to, self.speed.slowest)
        };
        (back(from, self.speed.fastest), latest)
    }
}

/// `time` of real time as game time at `speed`.
pub(crate) fn scaled(time: Duration, speed: f32) -> Duration {
    if speed == GAME_SPEED {
        time
    } else {
        time.mul_f64(f64::from(speed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn at_the_games_own_speed_game_time_is_the_servers() {
        let start = Instant::now();
        let clock = GameClock::new(start);
        let now = start + 7 * SECOND;
        assert_eq!((clock.least(now), clock.most(now)), (now, now));
        assert_eq!(clock.moment(now), Moment::from(now));
    }

    #[test]
    fn a_new_speed_may_have_held_since_the_last_look() {
        let start = Instant::now();
        let mut clock = GameClock::new(start);
        clock.observe(
            GameSpeed {
                slowest: 1.0,
                fastest: 2.0,
            },
            start + 3 * SECOND,
        );
        let at = start + 3 * SECOND;
        assert_eq!(clock.least(at), start + 3 * SECOND);
        assert_eq!(clock.most(at), start + 6 * SECOND);
        clock.observe(GameSpeed::of(2.0), start + 4 * SECOND);
        let at = start + 5 * SECOND;
        assert_eq!(clock.least(at), start + 6 * SECOND, "3 + 1 at the old speed, then 2");
        assert_eq!(clock.most(at), start + 10 * SECOND);
    }

    #[test]
    fn a_new_speed_changes_nothing_before_the_last_look() {
        let start = Instant::now();
        let mut clock = GameClock::new(start);
        clock.observe(GameSpeed::of(1.0), start + 60 * SECOND);
        let mut slowed = clock;
        let now = start + 61 * SECOND;
        clock.observe(GameSpeed::of(2.0), now);
        assert_eq!((clock.least(now), clock.most(now)), (now, now + SECOND));
        slowed.observe(GameSpeed::of(0.5), now);
        assert_eq!((slowed.least(now), slowed.most(now)), (now - SECOND / 2, now));
    }

    #[test]
    fn a_settled_clock_recounts_nothing_before() {
        let start = Instant::now();
        let mut clock = GameClock::new(start);
        let idle = start + 60 * SECOND;
        clock.settle(idle);
        clock.observe(GameSpeed::of(3.0), idle + SECOND);
        let now = idle + SECOND;
        assert_eq!((clock.least(now), clock.most(now)), (now, idle + 3 * SECOND));
    }

    #[test]
    fn the_least_reading_reaches_a_moment_at_the_slowest_speed() {
        let start = Instant::now();
        let clock = GameClock::at_speed(0.5, start);
        let now = start + 2 * SECOND;
        assert_eq!(clock.least_reaches(start + 3 * SECOND, now), start + 6 * SECOND);
        assert_eq!(clock.least_reaches(start + SECOND, now), now);
    }

    #[test]
    fn a_speed_set_at_a_moment_counts_from_it() {
        let start = Instant::now();
        let mut clock = GameClock::new(start);
        clock.set(0.5, start + 2 * SECOND);
        let at = start + 6 * SECOND;
        assert_eq!(
            (clock.least(at), clock.most(at)),
            (start + 4 * SECOND, start + 4 * SECOND)
        );
    }

    #[test]
    fn a_span_is_the_widest_on_the_game_clock() {
        let start = Instant::now();
        let mut clock = GameClock::new(start);
        let now = start + 60 * SECOND;
        clock.observe(
            GameSpeed {
                slowest: 0.5,
                fastest: 2.0,
            },
            now,
        );
        let game = clock.most(now);
        let (from, to) = clock.span(now - 4 * SECOND, now - 2 * SECOND, now);
        assert_eq!((game - from, game - to), (8 * SECOND, SECOND));
        let (_, ahead) = clock.span(now, now + SECOND, now);
        assert_eq!(ahead - game, 2 * SECOND);
    }
}
