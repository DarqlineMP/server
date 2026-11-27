//! Global time-of-day policy (one clock for the server), three modes:
//! - `Frozen { hours, minutes }` (default): time stands still;
//! - `Running`: advances at a server rate from an authoritative anchor (`base_minutes` at `base_at`, one game-minute per
//!   `minute_ms`), computed on demand; `RunClock` goes out on connect, mode change and periodic resync;
//! - `Realtime { utc_offset_min }`: real pace, `current()` reads the step calendar at a fixed offset (no anchor, no
//!   drift).
//!
//! Weather is not here. Per-player running clocks and persistence are out of scope.

use std::time::Instant;

/// Minutes in a game day; the running phase and the frozen target are both a minute-of-day in `[0, MINUTES_PER_DAY)`.
const MINUTES_PER_DAY: u32 = 24 * 60;

/// Real pace for the realtime clock: 60000 ms per game-minute = 1 real minute per game-minute, so the in-game clock
/// tracks wall-clock time hour-for-hour.
pub(crate) const REALTIME_MINUTE_MS: u32 = 60_000;

/// UTC offset bounds in minutes (UTC-12:00..UTC+14:00); minutes allow +5:30 / +5:45. No DST.
pub(crate) const MIN_UTC_OFFSET_MIN: i32 = -12 * 60;
pub(crate) const MAX_UTC_OFFSET_MIN: i32 = 14 * 60;

/// Whether the global clock stands still, advances at a server rate, or tracks the calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Frozen,
    Running,
    Realtime,
}

/// `current()` feeds ServerHello and the resync; the client mirrors the running anchor math. Default: frozen noon.
pub struct ClockPolicy {
    mode: Mode,
    /// Minute-of-day in `[0, MINUTES_PER_DAY)`: the frozen target, or the running phase as of `base_at`.
    base_minutes: u32,
    /// Running only: the wall-clock instant `base_minutes` was the authoritative time.
    base_at: Instant,
    /// Running/Realtime: real milliseconds per game-minute (the native `ms_per_game_minute`).
    minute_ms: u32,
    /// Realtime only: fixed UTC offset in minutes applied to the calendar.
    utc_offset_min: i32,
}

/// Clamps `hours`/`minutes` to a minute-of-day. The facade validates the range before this is reached; the clamp is
/// defence in depth so a stray value can never produce an out-of-range time.
fn to_minutes(hours: u8, minutes: u8) -> u32 {
    let h = (hours as u32).min(23);
    let m = (minutes as u32).min(59);
    h * 60 + m
}

fn from_minutes(minutes_of_day: u32) -> (u8, u8) {
    let m = minutes_of_day % MINUTES_PER_DAY;
    ((m / 60) as u8, (m % 60) as u8)
}

/// Minute-of-day (0..MINUTES_PER_DAY) for a UNIX timestamp at a fixed UTC offset (minutes). `rem_euclid` wraps a negative offset across midnight.
fn minutes_from_unix(unix_secs: u64, utc_offset_min: i32) -> u32 {
    let utc_min = (unix_secs / 60) as i64;
    (utc_min + utc_offset_min as i64).rem_euclid(MINUTES_PER_DAY as i64) as u32
}

impl ClockPolicy {
    /// The default policy: frozen noon (the world baseline). `base_at`/`minute_ms` are seeded but unused while
    /// frozen.
    pub fn new(now: Instant) -> Self {
        Self {
            mode: Mode::Frozen,
            base_minutes: 12 * 60,
            base_at: now,
            minute_ms: crate::protocol::DEFAULT_MINUTE_MS,
            utc_offset_min: 0,
        }
    }

    /// The authoritative time-of-day at step time `now` with the step calendar `unix_now` (ADR 0046). Frozen: the fixed
    /// target. Running: the anchor phase plus the game-minutes elapsed since `base_at` at the current rate, wrapped across
    /// midnight. Realtime: the calendar at the UTC offset.
    pub fn current(&self, now: Instant, unix_now: u64) -> (u8, u8) {
        let minutes_of_day = match self.mode {
            Mode::Frozen => self.base_minutes,
            Mode::Running => {
                let elapsed_ms = now.saturating_duration_since(self.base_at).as_millis();
                // minute_ms is facade-validated >= MIN_MINUTE_MS; max(1) guards the division regardless.
                let advanced = (elapsed_ms / self.minute_ms.max(1) as u128) as u32;
                (self.base_minutes + advanced) % MINUTES_PER_DAY
            }
            Mode::Realtime => minutes_from_unix(unix_now, self.utc_offset_min),
        };
        from_minutes(minutes_of_day)
    }

    /// Freezes the clock at HH:MM (the frozen half of the policy).
    pub fn set_frozen(&mut self, hours: u8, minutes: u8) {
        self.mode = Mode::Frozen;
        self.base_minutes = to_minutes(hours, minutes);
    }

    /// Re-anchored on every call (incl. resyncs), so `current()` stays exact with no accumulated drift.
    pub fn set_running(&mut self, now: Instant, hours: u8, minutes: u8, minute_ms: u32) {
        self.mode = Mode::Running;
        self.base_minutes = to_minutes(hours, minutes);
        self.base_at = now;
        self.minute_ms = minute_ms;
    }

    /// Realtime: follows the calendar at `REALTIME_MINUTE_MS` pace. No DST.
    pub fn set_realtime(&mut self, utc_offset_min: i32) {
        self.mode = Mode::Realtime;
        self.minute_ms = REALTIME_MINUTE_MS;
        self.utc_offset_min = utc_offset_min;
    }

    /// Whether the clock advances (drives the connect/resync `RunClock` emission): Running or Realtime, not Frozen.
    pub fn is_advancing(&self) -> bool {
        matches!(self.mode, Mode::Running | Mode::Realtime)
    }

    /// The current game-minute duration (sent in `RunClock`).
    pub fn minute_ms(&self) -> u32 {
        self.minute_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn default_is_frozen_noon() {
        let c = ClockPolicy::new(Instant::now());
        assert!(!c.is_advancing());
        assert_eq!(c.current(Instant::now(), 0), (12, 0));
    }

    #[test]
    fn frozen_ignores_elapsed_time() {
        let mut c = ClockPolicy::new(Instant::now());
        let t0 = Instant::now();
        c.set_frozen(6, 30);
        assert_eq!(c.current(t0, 0), (6, 30));
        assert_eq!(
            c.current(t0 + Duration::from_secs(3600), 0),
            (6, 30),
            "frozen time does not advance"
        );
    }

    #[test]
    fn running_advances_at_the_rate() {
        let mut c = ClockPolicy::new(Instant::now());
        let t0 = Instant::now();
        // 1000 ms per game-minute (classic): 60 real seconds -> 60 game-minutes -> 06:00 becomes 07:00.
        c.set_running(t0, 6, 0, 1000);
        assert!(c.is_advancing());
        assert_eq!(c.current(t0, 0), (6, 0));
        assert_eq!(c.current(t0 + Duration::from_millis(30_000), 0), (6, 30));
        assert_eq!(c.current(t0 + Duration::from_millis(60_000), 0), (7, 0));
    }

    #[test]
    fn running_rate_scales() {
        let mut c = ClockPolicy::new(Instant::now());
        let t0 = Instant::now();
        // 100 ms per game-minute: 10x faster. 6_000 ms -> 60 game-minutes.
        c.set_running(t0, 0, 0, 100);
        assert_eq!(c.current(t0 + Duration::from_millis(6_000), 0), (1, 0));
    }

    #[test]
    fn running_wraps_across_midnight() {
        let mut c = ClockPolicy::new(Instant::now());
        let t0 = Instant::now();
        // 23:30 + 60 game-minutes (at 1000 ms/min over 60s) -> 00:30 the next day.
        c.set_running(t0, 23, 30, 1000);
        assert_eq!(c.current(t0 + Duration::from_millis(60_000), 0), (0, 30));
    }

    #[test]
    fn set_frozen_after_running_stops_advancing() {
        let mut c = ClockPolicy::new(Instant::now());
        let t0 = Instant::now();
        c.set_running(t0, 6, 0, 1000);
        c.set_frozen(9, 15);
        assert!(!c.is_advancing());
        assert_eq!(c.current(t0 + Duration::from_secs(3600), 0), (9, 15));
    }

    #[test]
    fn realtime_minutes_apply_utc_offset() {
        // 1970-01-01 12:00:00 UTC = 43200s.
        assert_eq!(minutes_from_unix(43_200, 0), 12 * 60); // 12:00 UTC
        assert_eq!(minutes_from_unix(43_200, 60), 13 * 60); // UTC+1 -> 13:00
        assert_eq!(minutes_from_unix(43_200, -60), 11 * 60); // UTC-1 -> 11:00
        assert_eq!(minutes_from_unix(43_200, 330), 17 * 60 + 30); // UTC+5:30 -> 17:30
        // Negative offset wrapping across midnight: 00:30 UTC at UTC-1 -> 23:30 the previous day.
        assert_eq!(minutes_from_unix(30 * 60, -60), 23 * 60 + 30);
    }

    #[test]
    fn set_realtime_advances_at_real_pace() {
        let mut c = ClockPolicy::new(Instant::now());
        c.set_realtime(180);
        assert!(c.is_advancing());
        assert_eq!(c.minute_ms(), REALTIME_MINUTE_MS); // real pace so the client native clock matches wall time
    }
}
