//! What guards the handshake before a connection has a slot: the per-IP limit on the connection attempts that reach the
//! gamemode and the one on wrong server passwords. The game connection proved the address before (ADR 0066).

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use crate::rate_limit::RateLimit;

// New connections an address may try (each runs `player_connecting`): enough for a household and for retries. The
// refill rate is the server config's `connection_attempts_per_minute`; this is its default.
const ATTEMPT_BURST: f32 = 5.0;
pub(crate) const CONNECTION_ATTEMPTS_PER_MINUTE: u32 = 30;
pub(crate) const MAX_CONNECTION_ATTEMPTS_PER_MINUTE: u32 = 6000;
const ATTEMPTS_PER_SEC: f32 = CONNECTION_ATTEMPTS_PER_MINUTE as f32 / 60.0;
// Wrong server passwords an address may try: typos and a retry, then one every 30 s, so guessing is slow.
const PASSWORD_BURST: f32 = 5.0;
const PASSWORDS_PER_SEC: f32 = 1.0 / 30.0;
// Addresses a full table can't track share one bucket: guessing through it stays slow for all of them together, and a
// right password from a new address still gets in.
const OVERFLOW_PASSWORD_BURST: f32 = 5.0;
const OVERFLOW_PASSWORDS_PER_SEC: f32 = 1.0;
// Only addresses whose game connection completed its handshake are tracked, so this bounds real ones, not a spoofed
// flood.
pub(crate) const MAX_TRACKED_ADDRESSES: usize = 4096;
const PURGE_INTERVAL: Duration = Duration::from_secs(1);
// The addresses a full table cannot track share one bucket this many times an address's: new players still get in
// while the table holds a flood of real addresses, and that flood gains no more than one address's worth from it.
const OVERFLOW_SHARES: f32 = 16.0;

/// A new random `u64` from the OS, never 0 (the wire's "none"). None if the OS has no randomness to give.
pub(crate) fn random_nonzero() -> Option<u64> {
    getrandom::u64().ok().map(|v| v.max(1))
}

/// A token bucket per address, and one the addresses a full table cannot track share. Loopback is exempt: bots and
/// local clients share it.
pub(crate) struct IpBudget {
    burst: f32,
    per_sec: f32,
    spent: HashMap<IpAddr, RateLimit>,
    overflow: Option<RateLimit>,
    last_purge: Option<Instant>,
    limit_local: bool,
}

impl IpBudget {
    pub(crate) fn new(burst: f32, per_sec: f32) -> Self {
        Self {
            burst,
            per_sec,
            spent: HashMap::new(),
            overflow: None,
            last_purge: None,
            limit_local: false,
        }
    }

    /// Limits this machine (loopback) like any other address.
    pub(crate) fn set_limit_local(&mut self, limit_local: bool) {
        self.limit_local = limit_local;
    }

    pub(crate) fn allow(&mut self, ip: IpAddr, now: Instant) -> bool {
        if !crate::tcp::limited(ip, self.limit_local) {
            return true;
        }
        if self.spent.len() >= MAX_TRACKED_ADDRESSES && !self.spent.contains_key(&ip) {
            // A scan of the table per packet would be the flood's lever, so at most one a second.
            let purge = self
                .last_purge
                .is_none_or(|at| now.saturating_duration_since(at) >= PURGE_INTERVAL);
            if purge {
                self.last_purge = Some(now);
                let burst = self.burst;
                self.spent.retain(|_, limit| limit.left(now) < burst); // a refilled entry is as good as none
            }
            if self.spent.len() >= MAX_TRACKED_ADDRESSES {
                let (burst, per_sec) = (self.burst * OVERFLOW_SHARES, self.per_sec * OVERFLOW_SHARES);
                return self
                    .overflow
                    .get_or_insert_with(|| RateLimit::new(burst, per_sec, now))
                    .allow(now);
            }
        }
        let (burst, per_sec) = (self.burst, self.per_sec);
        self.spent
            .entry(ip)
            .or_insert_with(|| RateLimit::new(burst, per_sec, now))
            .allow(now)
    }
}

// Wrong server passwords per address; each connection is one guess. Loopback is exempt like the other limits.
struct PasswordGuard {
    spent: HashMap<IpAddr, RateLimit>,
    overflow: RateLimit,
    last_purge: Option<Instant>,
    limit_local: bool,
}

impl PasswordGuard {
    fn new(now: Instant) -> Self {
        Self {
            spent: HashMap::new(),
            overflow: RateLimit::new(OVERFLOW_PASSWORD_BURST, OVERFLOW_PASSWORDS_PER_SEC, now),
            last_purge: None,
            limit_local: false,
        }
    }

    fn wait(&mut self, ip: IpAddr, now: Instant) -> Option<u32> {
        if !crate::tcp::limited(ip, self.limit_local) {
            return None;
        }
        if !self.spent.contains_key(&ip) && self.has_room(now) {
            return None;
        }
        let limit = match self.spent.get_mut(&ip) {
            Some(limit) => limit,
            None => &mut self.overflow,
        };
        let secs = limit.secs_to_next(now);
        (secs > 0.0).then(|| secs.ceil() as u32)
    }

    fn charge(&mut self, ip: IpAddr, now: Instant) {
        if !crate::tcp::limited(ip, self.limit_local) {
            return;
        }
        if let Some(limit) = self.spent.get_mut(&ip) {
            limit.allow(now);
            return;
        }
        if self.has_room(now) {
            let mut limit = RateLimit::new(PASSWORD_BURST, PASSWORDS_PER_SEC, now);
            limit.allow(now);
            self.spent.insert(ip, limit);
        } else {
            self.overflow.allow(now);
        }
    }

    // A refilled entry is as good as none; the table is scanned at most once a second, so a flood has no lever on it.
    fn has_room(&mut self, now: Instant) -> bool {
        if self.spent.len() < MAX_TRACKED_ADDRESSES {
            return true;
        }
        if self
            .last_purge
            .is_some_and(|at| now.saturating_duration_since(at) < PURGE_INTERVAL)
        {
            return false;
        }
        self.last_purge = Some(now);
        self.spent.retain(|_, limit| limit.left(now) < PASSWORD_BURST);
        self.spent.len() < MAX_TRACKED_ADDRESSES
    }
}

pub(crate) struct Handshake {
    attempts: IpBudget,
    passwords: PasswordGuard,
}

impl Handshake {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            attempts: IpBudget::new(ATTEMPT_BURST, ATTEMPTS_PER_SEC),
            passwords: PasswordGuard::new(now),
        }
    }

    /// Refills each address's new-connection attempts at `per_minute` after the first `ATTEMPT_BURST`; budgets already
    /// spent start over. Panics outside `1..=MAX_CONNECTION_ATTEMPTS_PER_MINUTE`.
    pub(crate) fn set_attempts_per_minute(&mut self, per_minute: u32) {
        assert!(
            (1..=MAX_CONNECTION_ATTEMPTS_PER_MINUTE).contains(&per_minute),
            "connection_attempts_per_minute out of range: {per_minute}"
        );
        let limit_local = self.attempts.limit_local;
        self.attempts = IpBudget::new(ATTEMPT_BURST, per_minute as f32 / 60.0);
        self.attempts.set_limit_local(limit_local);
    }

    /// Limits this machine (loopback) like any other address: its attempts and its wrong passwords.
    pub(crate) fn set_limit_local(&mut self, limit_local: bool) {
        self.attempts.set_limit_local(limit_local);
        self.passwords.limit_local = limit_local;
    }

    /// Takes one new-connection attempt from `ip`'s budget. Loopback is exempt: bots and local clients share it.
    pub(crate) fn allow_attempt(&mut self, ip: IpAddr, now: Instant) -> bool {
        self.attempts.allow(ip, now)
    }

    /// Seconds `ip` must wait before its next server password is checked; None while one may be.
    pub(crate) fn password_wait(&mut self, ip: IpAddr, now: Instant) -> Option<u32> {
        self.passwords.wait(ip, now)
    }

    /// Charges a wrong server password to `ip`.
    pub(crate) fn charge_password(&mut self, ip: IpAddr, now: Instant) {
        self.passwords.charge(ip, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::SocketAddr;

    fn addr(last: u8, port: u16) -> SocketAddr {
        SocketAddr::from(([203, 0, 113, last], port))
    }

    #[test]
    fn secrets_are_not_a_sequence() {
        let drawn: std::collections::HashSet<u64> = (0..64).map(|_| random_nonzero().expect("OS randomness")).collect();
        assert_eq!(drawn.len(), 64);
        assert!(drawn.iter().any(|v| v >> 32 != 0), "the whole 64 bits are random");
    }

    #[test]
    fn attempts_are_limited_per_address_except_loopback() {
        let mut h = Handshake::new(Instant::now());
        let ip = addr(1, 5000).ip();
        for _ in 0..ATTEMPT_BURST as usize {
            assert!(h.allow_attempt(ip, Instant::now()));
        }
        assert!(!h.allow_attempt(ip, Instant::now()));
        assert!(
            h.allow_attempt(addr(2, 5000).ip(), Instant::now()),
            "another address has its own budget"
        );
        for _ in 0..100 {
            assert!(h.allow_attempt(IpAddr::from([127, 0, 0, 1]), Instant::now()));
        }
    }

    #[test]
    fn this_machine_is_limited_like_any_address_once_local_connections_are_limited() {
        let mut h = Handshake::new(Instant::now());
        h.set_limit_local(true);
        h.set_attempts_per_minute(CONNECTION_ATTEMPTS_PER_MINUTE);
        let local = IpAddr::from([127, 0, 0, 1]);
        let allowed = (0..20).filter(|_| h.allow_attempt(local, Instant::now())).count();
        assert_eq!(allowed, ATTEMPT_BURST as usize, "the flag outlives a new attempt rate");
    }

    #[test]
    fn the_attempt_rate_is_set_per_minute() {
        let (mut h, t0) = (Handshake::new(Instant::now()), Instant::now());
        let ip = addr(1, 5000).ip();
        h.set_attempts_per_minute(600);
        assert_eq!(
            (0..20).filter(|_| h.allow_attempt(ip, t0)).count(),
            ATTEMPT_BURST as usize
        );
        assert!(h.allow_attempt(ip, t0 + Duration::from_millis(100)), "10 a second");
        h.set_attempts_per_minute(CONNECTION_ATTEMPTS_PER_MINUTE);
        assert_eq!(
            (0..20).filter(|_| h.allow_attempt(ip, t0)).count(),
            ATTEMPT_BURST as usize
        );
        assert!(
            !h.allow_attempt(ip, t0 + Duration::from_millis(100)),
            "one in 2 s by default"
        );
        assert!(h.allow_attempt(ip, t0 + Duration::from_secs(2)));
    }

    #[test]
    fn tracked_addresses_stay_bounded_and_refilled_ones_make_room() {
        let mut h = Handshake::new(Instant::now());
        for i in 0..MAX_TRACKED_ADDRESSES as u32 {
            h.attempts.spent.insert(
                IpAddr::from(i.to_be_bytes()),
                RateLimit::new(ATTEMPT_BURST, ATTEMPTS_PER_SEC, Instant::now()),
            );
        }
        // All refilled: the newcomer evicts them.
        assert!(h.allow_attempt(addr(1, 5000).ip(), Instant::now()));
        assert_eq!(h.attempts.spent.len(), 1);
        for i in 0..MAX_TRACKED_ADDRESSES as u32 {
            let mut spent = RateLimit::new(ATTEMPT_BURST, ATTEMPTS_PER_SEC, Instant::now());
            spent.spend(ATTEMPT_BURST);
            h.attempts.spent.insert(IpAddr::from(i.to_be_bytes()), spent);
        }
        // None refilled: newcomers share the overflow bucket, and the table does not grow.
        h.attempts.last_purge = None;
        let before = h.attempts.spent.len();
        let t0 = Instant::now();
        // From 2 on: 203.0.113.1 is in the table already.
        let newcomers = (2..202u8).filter(|&i| h.allow_attempt(addr(i, 5000).ip(), t0)).count();
        assert_eq!(newcomers, (ATTEMPT_BURST * OVERFLOW_SHARES) as usize);
        assert_eq!(h.attempts.spent.len(), before);
    }
}
