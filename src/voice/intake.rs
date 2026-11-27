//! The checks one speaker's frames pass before the relay forwards them: after the last one taken, close to it, and no
//! faster than real time. The envelope itself is checked by its decoder.

use std::time::{Duration, Instant};

use dlmp_voice::wire::{ClientVoice, FRAME_SAMPLES, SAMPLE_RATE};

/// Frames a speaker may send at once after a pause in delivery: a fifth of a second.
const BURST: f32 = 10.0;
const FRAMES_PER_SECOND: f32 = (SAMPLE_RATE / FRAME_SAMPLES) as f32;
/// With no frame taken for this long the next one starts the stream anew, whatever its counters: a transmission after
/// a pause, or a speaker let back in.
pub const RESTART: Duration = Duration::from_secs(2);
/// How far a frame may be ahead of the last one taken while the stream runs: the frames and the samples of `RESTART`.
/// A listener never has to bridge a wider gap.
const MAX_AHEAD: u16 = (RESTART.as_secs() as u32 * (SAMPLE_RATE / FRAME_SAMPLES)) as u16;
const MAX_PAUSE_SAMPLES: u32 = RESTART.as_secs() as u32 * SAMPLE_RATE;

/// Why a frame was not forwarded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drop {
    /// Not after the last frame taken: a duplicate or one that arrived late.
    Stale,
    /// Its timestamp leaves less than a frame's time since the last one.
    Overlap,
    /// Further ahead of the last frame than a running stream goes.
    Jump,
    /// More frames than real time has room for.
    Flood,
}

/// The frames of one voice connection.
pub struct Intake {
    // The sequence and timestamp of the last frame taken, and when it was taken.
    last: Option<(u16, u32, Instant)>,
    tokens: f32,
    at: Instant,
}

impl Intake {
    pub fn new(now: Instant) -> Intake {
        Intake {
            last: None,
            tokens: BURST,
            at: now,
        }
    }

    /// Whether the relay forwards `frame`, which arrived at `now`.
    pub fn take(&mut self, now: Instant, frame: &ClientVoice<'_>) -> Result<(), Drop> {
        let running = self
            .last
            .filter(|&(_, _, taken)| now.saturating_duration_since(taken) < RESTART);
        if let Some((sequence, timestamp, _)) = running {
            // Serial arithmetic: the counters wrap, and a frame is newer when it is less than half a turn ahead.
            let ahead = frame.sequence.wrapping_sub(sequence);
            if ahead == 0 || ahead > u16::MAX / 2 {
                return Err(Drop::Stale);
            }
            if ahead > MAX_AHEAD {
                return Err(Drop::Jump);
            }
            let advanced = frame.timestamp.wrapping_sub(timestamp);
            let frames = u32::from(ahead) * FRAME_SAMPLES;
            if advanced > u32::MAX / 2 || advanced < frames {
                return Err(Drop::Overlap);
            }
            if advanced - frames > MAX_PAUSE_SAMPLES {
                return Err(Drop::Jump);
            }
        }
        let gained = now.saturating_duration_since(self.at).as_secs_f32() * FRAMES_PER_SECOND;
        self.tokens = (self.tokens + gained).min(BURST);
        self.at = now;
        if self.tokens < 1.0 {
            return Err(Drop::Flood);
        }
        self.tokens -= 1.0;
        self.last = Some((frame.sequence, frame.timestamp, now));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(sequence: u16, timestamp: u32) -> ClientVoice<'static> {
        ClientVoice {
            sequence,
            timestamp,
            flags: 0,
            channel: 0,
            opus: &[0xf8],
        }
    }

    #[test]
    fn a_frame_must_follow_the_last_one_taken() {
        let now = Instant::now();
        let mut intake = Intake::new(now);
        assert_eq!(intake.take(now, &frame(65534, u32::MAX - 959)), Ok(()));
        assert_eq!(intake.take(now, &frame(65534, u32::MAX - 959)), Err(Drop::Stale));
        assert_eq!(intake.take(now, &frame(65533, u32::MAX - 1919)), Err(Drop::Stale));
        // Both counters wrap; a lost frame leaves a gap and the next one is still taken.
        assert_eq!(intake.take(now, &frame(0, 960)), Ok(()));
        // Two frames ahead with one frame's time between them.
        assert_eq!(intake.take(now, &frame(2, 1920)), Err(Drop::Overlap));
        assert_eq!(intake.take(now, &frame(1, 900)), Err(Drop::Overlap));
        // A short pause in the transmission: the timestamp jumps, the sequence does not.
        assert_eq!(intake.take(now, &frame(1, 48_000)), Ok(()));
    }

    #[test]
    fn a_running_stream_takes_no_jump_and_a_silent_one_starts_anew() {
        let start = Instant::now();
        let mut intake = Intake::new(start);
        assert_eq!(intake.take(start, &frame(10, 9_600)), Ok(()));
        // Further ahead than two seconds of frames, or of samples.
        assert_eq!(intake.take(start, &frame(111, 111 * 960)), Err(Drop::Jump));
        assert_eq!(intake.take(start, &frame(11, 10_560 + 96_001)), Err(Drop::Jump));
        assert_eq!(intake.take(start, &frame(110, 110 * 960)), Ok(()));

        // After two seconds without a frame taken the counters may be anywhere, even behind.
        let later = start + RESTART;
        assert_eq!(intake.take(later, &frame(5, 4_000_000_000)), Ok(()));
        assert_eq!(intake.take(later, &frame(5, 4_000_000_000)), Err(Drop::Stale));
        // Frames that were dropped do not keep the stream running: it starts anew two seconds after the last one taken.
        let dropped = later + RESTART - Duration::from_millis(1);
        assert_eq!(intake.take(dropped, &frame(40_000, 0)), Err(Drop::Stale));
        assert_eq!(intake.take(later + RESTART, &frame(40_000, 0)), Ok(()));
    }

    #[test]
    fn frames_faster_than_real_time_are_dropped() {
        let start = Instant::now();
        let mut intake = Intake::new(start);
        let mut taken = 0;
        for i in 0..100u16 {
            if intake.take(start, &frame(i, u32::from(i) * FRAME_SAMPLES)).is_ok() {
                taken += 1;
            }
        }
        assert_eq!(taken, 10);
        // A dropped frame did not move the counters: the stream goes on from the last one taken.
        let later = start + Duration::from_millis(20);
        assert_eq!(intake.take(later, &frame(100, 100 * FRAME_SAMPLES)), Ok(()));
        assert_eq!(intake.take(later, &frame(101, 101 * FRAME_SAMPLES)), Err(Drop::Flood));
        // At the frame rate every frame is taken.
        let mut intake = Intake::new(start);
        for i in 0..500u16 {
            let at = start + Duration::from_millis(20 * u64::from(i));
            assert_eq!(intake.take(at, &frame(i, u32::from(i) * FRAME_SAMPLES)), Ok(()));
        }
    }
}
