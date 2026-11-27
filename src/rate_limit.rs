//! A token bucket: the rate limit of a connection's packets, of log lines and of handshakes.

use std::time::Instant;

/// Up to `burst` at once, refilled at `per_sec`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RateLimit {
    tokens: f32,
    at: Instant,
    burst: f32,
    per_sec: f32,
}

impl RateLimit {
    pub(crate) fn new(burst: f32, per_sec: f32, now: Instant) -> Self {
        Self {
            tokens: burst,
            at: now,
            burst,
            per_sec,
        }
    }

    // A bucket that lets through `per_sec` on average and the jitter window's worth at once.
    pub(crate) fn jittered(per_sec: f32, now: Instant) -> Self {
        Self::new(per_sec * JITTER_WINDOW_SECS, per_sec, now)
    }

    fn refill(&mut self, now: Instant) {
        let refill = now.saturating_duration_since(self.at).as_secs_f32() * self.per_sec;
        self.tokens = (self.tokens + refill).min(self.burst);
        self.at = now;
    }

    pub(crate) fn allow(&mut self, now: Instant) -> bool {
        self.refill(now);
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }

    /// Seconds until one more is allowed; 0 when one is now.
    pub(crate) fn secs_to_next(&mut self, now: Instant) -> f32 {
        self.refill(now);
        if self.tokens >= 1.0 {
            0.0
        } else {
            (1.0 - self.tokens) / self.per_sec
        }
    }

    // What is left after the refill.
    pub(crate) fn left(&mut self, now: Instant) -> f32 {
        self.refill(now);
        self.tokens
    }

    pub(crate) fn spend(&mut self, amount: f32) {
        self.tokens -= amount;
    }

    // Keeps the tokens (within the new burst) under a new rate.
    pub(crate) fn retune(&mut self, per_sec: f32, now: Instant) {
        self.refill(now);
        self.per_sec = per_sec;
        self.burst = per_sec * JITTER_WINDOW_SECS;
        self.tokens = self.tokens.min(self.burst);
    }
}

// How much a rate limit on a client's continuous state lets through at once: its rate over this window, so network
// jitter bunching the packets of half a second does not drop them.
const JITTER_WINDOW_SECS: f32 = 0.5;

/// A budget shared out among sources by a keyed hash of each: a source spends the bucket it falls into and the total,
/// so a few busy sources cannot take the whole budget from the rest. The memory is fixed whatever the number of sources,
/// spoofed ones included; sources that fall into one bucket share it.
pub(crate) struct Shares {
    hasher: std::hash::RandomState,
    buckets: Vec<RateLimit>,
    total: RateLimit,
}

impl Shares {
    /// `buckets` buckets of `burst` refilled at `per_sec` each, within a total of `total_per_sec` (and as much at
    /// once).
    pub(crate) fn new(buckets: usize, (burst, per_sec): (f32, f32), total_per_sec: f32, now: Instant) -> Self {
        Self {
            hasher: std::hash::RandomState::new(),
            buckets: vec![RateLimit::new(burst, per_sec, now); buckets.max(1)],
            total: RateLimit::new(total_per_sec, total_per_sec, now),
        }
    }

    /// Takes one from the bucket of `source` and from the total.
    pub(crate) fn allow(&mut self, source: impl std::hash::Hash, now: Instant) -> bool {
        use std::hash::BuildHasher;
        let at = (self.hasher.hash_one(source) % self.buckets.len() as u64) as usize;
        // Both must have one before either is spent: a source past its share spends no total, and a full total spends no
        // share.
        if self.buckets[at].left(now) < 1.0 || self.total.left(now) < 1.0 {
            return false;
        }
        self.buckets[at].spend(1.0);
        self.total.spend(1.0);
        true
    }

    /// Takes one from the total alone, for a source no share applies to.
    pub(crate) fn allow_total(&mut self, now: Instant) -> bool {
        self.total.allow(now)
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_busy_source_spends_its_share_and_leaves_the_rest_to_the_others() {
        let t0 = Instant::now();
        let mut shares = Shares::new(1024, (4.0, 1.0), 100.0, t0);
        let busy = IpAddr::from([203, 0, 113, 1]);
        assert_eq!((0..1000).filter(|_| shares.allow(busy, t0)).count(), 4);
        // A thousand others: the total, not the busy one, decides.
        let others = (0..1000u32)
            .filter(|i| shares.allow(IpAddr::from((0x0A00_0000 + i).to_be_bytes()), t0))
            .count();
        assert_eq!(others, 96, "the total less what the busy one took");
        assert!(shares.allow(busy, t0 + Duration::from_secs(1)), "a share refills");
    }

    #[test]
    fn a_spent_total_spends_no_share() {
        let t0 = Instant::now();
        let mut shares = Shares::new(1, (2.0, 1.0), 1.0, t0);
        assert!(shares.allow(1u32, t0), "the one of the total");
        assert!(!shares.allow(1u32, t0), "the total is spent");
        // A second later the total has one again, and the share still holds the one the refusal did not take.
        let later = t0 + Duration::from_secs(1);
        assert!(shares.allow(1u32, later));
        assert_eq!(shares.buckets[0].left(later), 1.0);
    }

    #[test]
    fn the_memory_stays_the_same_for_any_number_of_sources() {
        let t0 = Instant::now();
        let mut shares = Shares::new(64, (1.0, 1.0), 1e9, t0);
        for i in 0..100_000u32 {
            shares.allow(i, t0);
        }
        assert_eq!(shares.buckets.len(), 64);
    }
}
