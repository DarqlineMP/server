//! The server's TCP listeners. A port serves the client files (`http`), the secure control channel (`control`) or both:
//! a TLS connection starts with a handshake record, an HTTP request with a letter, so the first byte tells them apart.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::net::{TcpListener, TcpStream};
use tracing::{debug, warn};

use crate::control::listener::Acceptor as ControlAcceptor;
use crate::http::Acceptor as FilesAcceptor;
use crate::rate_limit::RateLimit;

/// Accept fails over and over when the process is out of descriptors: wait instead of spinning.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);
/// The first byte of a TLS record that carries a handshake message.
const TLS_HANDSHAKE: u8 = 0x16;
/// Connections that may wait for their first byte at once, all and from one address, and how long each may take.
pub(crate) const UNDECIDED: usize = 1024;
pub(crate) const UNDECIDED_PER_IP: usize = 8;
// Both kinds of client speak first and at once, so a silent connection holds its place only briefly.
pub(crate) const FIRST_BYTE: Duration = Duration::from_secs(3);
/// Addresses whose connection rate is counted at once; past it a new address is not limited.
const RATE_ADDRESSES: usize = 4096;
/// A full rate table is swept for refilled entries at most this often; in between a new address is not limited.
const RATE_SWEEP: Duration = Duration::from_secs(1);

/// The address a connection counts against: an IPv6 host gets a whole /64, so it is one address here.
/// Whether the per-address limits apply to `ip`: to every address but this machine's (loopback), where bots and local
/// clients share one address, unless `limit_local` (a tunnel or a proxy on this machine brings every player from it).
pub fn limited(ip: IpAddr, limit_local: bool) -> bool {
    limit_local || !ip.is_loopback()
}

pub(crate) fn peer_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & (u128::MAX << 64))),
        },
        v4 => v4,
    }
}

/// The open connections of one service by address; a slot is held for the connection's life.
#[derive(Default)]
pub(crate) struct Slots {
    total: usize,
    by_ip: HashMap<IpAddr, usize>,
}

pub(crate) struct Slot {
    slots: Arc<Mutex<Slots>>,
    ip: IpAddr,
}

impl Slot {
    /// A slot for `ip` while fewer than `total` are held and fewer than `per_ip` by that address.
    pub(crate) fn take(slots: &Arc<Mutex<Slots>>, ip: IpAddr, total: usize, per_ip: usize) -> Option<Slot> {
        let mut s = slots.lock().unwrap_or_else(|e| e.into_inner());
        let of_ip = s.by_ip.get(&ip).copied().unwrap_or(0);
        if s.total >= total || of_ip >= per_ip {
            return None;
        }
        s.total += 1;
        s.by_ip.insert(ip, of_ip + 1);
        Some(Slot {
            slots: slots.clone(),
            ip,
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut s = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        s.total -= 1;
        if let Some(n) = s.by_ip.get_mut(&self.ip) {
            *n -= 1;
            if *n == 0 {
                s.by_ip.remove(&self.ip);
            }
        }
    }
}

/// Descriptors the TCP listeners may hold at their limits, with room for the rest of the server.
#[cfg(unix)]
fn descriptors_needed() -> usize {
    let files = crate::http::Limits::SERVER;
    let control = crate::control::listener::Limits::SERVER.connections;
    UNDECIDED + files.waiting + files.connections + control + 512
}

/// Raises the soft limit of open files to the hard one, so that the listeners' own limits decide who is refused, and
/// warns when the hard limit is below what they may hold. Unix only: elsewhere there is no such limit to raise.
pub fn raise_descriptor_limit() {
    #[cfg(unix)]
    {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: getrlimit writes the rlimit it is given and nothing else.
        if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
            warn!("open files limit unknown: {}", std::io::Error::last_os_error());
            return;
        }
        if limit.rlim_cur < limit.rlim_max {
            let raised = libc::rlimit {
                rlim_cur: limit.rlim_max,
                rlim_max: limit.rlim_max,
            };
            // SAFETY: setrlimit reads the rlimit it is given and nothing else.
            if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raised) } == 0 {
                limit.rlim_cur = limit.rlim_max;
            }
        }
        let needed = descriptors_needed() as libc::rlim_t;
        if limit.rlim_cur < needed {
            warn!(
                "open files are limited to {}, below the {needed} the TCP listeners may hold: past it new connections \
                 fail before their limits are checked; raise it (ulimit -n, LimitNOFILE, compose ulimits)",
                limit.rlim_cur
            );
        }
    }
}

/// How often each address connected lately, for one service.
#[derive(Default)]
pub(crate) struct ConnectionRates {
    by_ip: HashMap<IpAddr, RateLimit>,
    swept: Option<Instant>,
}

impl ConnectionRates {
    /// Whether `peer` may connect once more under `(burst, per_second)`. A full table limits no new address: turning
    /// them all away would let the addresses in the table lock the players out.
    pub(crate) fn allow(&mut self, peer: IpAddr, (burst, per_second): (f32, f32), now: Instant) -> bool {
        self.bucket(peer, (burst, per_second), now)
            .is_none_or(|rate| rate.allow(now))
    }

    /// Takes `amount` more from `peer`'s budget, below zero too: it connects again once the rate has paid it back.
    pub(crate) fn spend(&mut self, peer: IpAddr, rate: (f32, f32), amount: f32, now: Instant) {
        if let Some(bucket) = self.bucket(peer, rate, now) {
            bucket.left(now); // refilled up to the burst first, so the time spent is not paid back twice
            bucket.spend(amount);
        }
    }

    // The budget of `peer`, made full when new; none when the table is full.
    fn bucket(&mut self, peer: IpAddr, (burst, per_second): (f32, f32), now: Instant) -> Option<&mut RateLimit> {
        if self.by_ip.len() >= RATE_ADDRESSES && !self.by_ip.contains_key(&peer) {
            // Each sweep reads the whole table: an address flood must not make every connection pay for one.
            if self
                .swept
                .is_some_and(|at| now.saturating_duration_since(at) < RATE_SWEEP)
            {
                return None;
            }
            self.swept = Some(now);
            self.by_ip.retain(|_, rate| rate.left(now) < burst); // a refilled entry is as good as none
            if self.by_ip.len() >= RATE_ADDRESSES {
                return None;
            }
        }
        Some(
            self.by_ip
                .entry(peer)
                .or_insert_with(|| RateLimit::new(burst, per_second, now)),
        )
    }
}

/// Accepts connections until the listener fails and hands each to the service it is for. With both services on the
/// port, a connection is told apart by its first byte, which it must send within `FIRST_BYTE`.
pub async fn serve(listener: TcpListener, files: Option<FilesAcceptor>, control: Option<ControlAcceptor>) {
    let undecided = Arc::new(Mutex::new(Slots::default()));
    loop {
        let (stream, addr) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(e) => {
                warn!(from = "unknown", "tcp accept error: {e}");
                tokio::time::sleep(ACCEPT_BACKOFF).await;
                continue;
            }
        };
        match (&files, &control) {
            (Some(files), None) => files.accept(stream, addr),
            (None, Some(control)) => control.accept(stream, addr),
            (None, None) => {}
            (Some(files), Some(control)) => {
                let Some(slot) = Slot::take(&undecided, peer_key(addr.ip()), UNDECIDED, UNDECIDED_PER_IP) else {
                    debug!(from = %addr, "tcp connection over the limit of undecided ones - closed");
                    continue;
                };
                let (files, control) = (files.clone(), control.clone());
                tokio::spawn(async move {
                    let first = first_byte(&stream).await;
                    drop(slot);
                    match first {
                        Some(TLS_HANDSHAKE) => control.accept(stream, addr),
                        Some(_) => files.accept(stream, addr),
                        None => debug!(from = %addr, "tcp connection sent nothing - closed"),
                    }
                });
            }
        }
    }
}

// The first byte the peer sent, left in the socket for the service that reads it.
async fn first_byte(stream: &TcpStream) -> Option<u8> {
    let mut byte = [0u8; 1];
    match tokio::time::timeout(FIRST_BYTE, stream.peek(&mut byte)).await {
        Ok(Ok(1)) => Some(byte[0]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_are_limited_per_address_and_freed_on_drop() {
        let slots = Arc::new(Mutex::new(Slots::default()));
        let ip: IpAddr = "10.0.0.1".parse().unwrap();
        let held: Vec<Slot> = (0..4).map(|_| Slot::take(&slots, ip, 64, 4).unwrap()).collect();
        assert!(Slot::take(&slots, ip, 64, 4).is_none());
        assert!(Slot::take(&slots, "10.0.0.2".parse().unwrap(), 64, 4).is_some());
        assert!(
            Slot::take(&slots, "10.0.0.2".parse().unwrap(), 4, 4).is_none(),
            "the total"
        );
        drop(held);
        assert!(Slot::take(&slots, ip, 64, 4).is_some());
        assert_eq!(slots.lock().unwrap().total, 0);
    }

    #[test]
    fn an_ipv6_host_counts_as_its_slash_64() {
        let key = |s: &str| peer_key(s.parse().unwrap());
        assert_eq!(key("2001:db8:1:2::1"), key("2001:db8:1:2:ffff::9"));
        assert_ne!(key("2001:db8:1:2::1"), key("2001:db8:1:3::1"));
        assert_eq!(key("::ffff:10.0.0.1"), key("10.0.0.1"));
    }

    fn ip(n: u32) -> IpAddr {
        IpAddr::from(n.to_be_bytes())
    }

    #[test]
    fn an_address_connects_a_burst_at_once_and_then_at_the_rate() {
        let (mut rates, now) = (ConnectionRates::default(), Instant::now());
        let rate = (3.0, 1.0);
        assert_eq!((0..10).filter(|_| rates.allow(ip(1), rate, now)).count(), 3);
        assert!(rates.allow(ip(2), rate, now), "another address has a budget of its own");
        assert!(!rates.allow(ip(1), rate, now + Duration::from_millis(500)));
        assert!(rates.allow(ip(1), rate, now + Duration::from_millis(1500)));
    }

    #[test]
    fn a_full_rate_table_drops_its_refilled_entries_and_limits_no_new_address() {
        let (mut rates, now) = (ConnectionRates::default(), Instant::now());
        let rate = (1.0, 1.0);
        for n in 0..RATE_ADDRESSES as u32 {
            assert!(rates.allow(ip(n), rate, now));
        }
        let stranger = ip(RATE_ADDRESSES as u32);
        assert!(
            (0..5).all(|_| rates.allow(stranger, rate, now)),
            "not counted, not limited"
        );
        assert_eq!(rates.by_ip.len(), RATE_ADDRESSES);
        // Once the others have their budgets back, the table has room again and the address is counted.
        let later = now + Duration::from_secs(2);
        assert!(rates.allow(stranger, rate, later));
        assert_eq!(rates.by_ip.len(), 1);
        assert!(!rates.allow(stranger, rate, later));
    }

    #[test]
    fn a_full_table_is_swept_at_most_once_a_second() {
        let (mut rates, now) = (ConnectionRates::default(), Instant::now());
        let rate = (1.0, 0.001); // nothing refills: every sweep keeps the whole table
        for n in 0..RATE_ADDRESSES as u32 {
            rates.allow(ip(n), rate, now);
        }
        let stranger = ip(RATE_ADDRESSES as u32);
        assert!(rates.allow(stranger, rate, now));
        assert_eq!(rates.swept, Some(now));
        let soon = now + Duration::from_millis(500);
        assert!(rates.allow(ip(RATE_ADDRESSES as u32 + 1), rate, soon));
        assert_eq!(rates.swept, Some(now), "no sweep within the second");
        let later = now + RATE_SWEEP;
        assert!(rates.allow(stranger, rate, later));
        assert_eq!(rates.swept, Some(later));
    }

    #[test]
    fn a_spent_budget_holds_the_address_back_until_the_rate_pays_it() {
        let (mut rates, now) = (ConnectionRates::default(), Instant::now());
        let rate = (2.0, 1.0);
        rates.spend(ip(1), rate, 5.0, now);
        assert!(!rates.allow(ip(1), rate, now + Duration::from_millis(3900)));
        assert!(rates.allow(ip(1), rate, now + Duration::from_millis(4100)));
    }
}
