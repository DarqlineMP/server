//! Keeps a bad peer from filling the log: warnings with a `from` field pass a per-IP budget and a shared one. The shared
//! budget is what holds against a flood from spoofed addresses, each new with a full budget of its own; a `from` that is no
//! address (a receive error names nobody) passes only that one. What is dropped is counted for `take_suppressed`.

use std::collections::HashMap;
use std::fmt::Debug;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer};

use crate::rate_limit::RateLimit;

const PEER_BURST: f32 = 20.0;
const PEER_PER_SEC: f32 = 1.0;
const SHARED_BURST: f32 = 200.0;
const SHARED_PER_SEC: f32 = 20.0;
const MAX_PEERS: usize = 4096;
const PURGE_INTERVAL: Duration = Duration::from_secs(1);

struct Budgets {
    peers: HashMap<IpAddr, RateLimit>,
    shared: RateLimit,
    last_purge: Option<Instant>,
}

impl Budgets {
    fn allow(&mut self, ip: IpAddr, now: Instant) -> bool {
        if self.peers.len() >= MAX_PEERS && !self.peers.contains_key(&ip) {
            // A scan of the table per packet would be the flood's lever, so at most one a second.
            if self
                .last_purge
                .is_some_and(|at| now.saturating_duration_since(at) < PURGE_INTERVAL)
            {
                return false;
            }
            self.last_purge = Some(now);
            self.peers.retain(|_, limit| limit.left(now) < PEER_BURST); // a refilled entry is as good as none
            if self.peers.len() >= MAX_PEERS {
                return false;
            }
        }
        let peer = self
            .peers
            .entry(ip)
            .or_insert_with(|| RateLimit::new(PEER_BURST, PEER_PER_SEC, now));
        // The peer goes first: one flooding its own budget away must not spend the shared one.
        peer.allow(now) && self.shared.allow(now)
    }
}

/// The layer `main` installs. Other events pass untouched.
pub struct PeerLogLimit {
    budgets: Mutex<Budgets>,
    suppressed: Arc<AtomicU64>,
}

impl PeerLogLimit {
    /// Reads and clears the count of warnings dropped so far; lives on after the layer is installed.
    pub fn suppressed_counter(&self) -> SuppressedCounter {
        SuppressedCounter(self.suppressed.clone())
    }
}

#[derive(Clone)]
pub struct SuppressedCounter(Arc<AtomicU64>);

impl SuppressedCounter {
    pub fn take(&self) -> u64 {
        self.0.swap(0, Ordering::Relaxed)
    }
}

impl Default for PeerLogLimit {
    fn default() -> Self {
        Self {
            budgets: Mutex::new(Budgets {
                peers: HashMap::new(),
                shared: RateLimit::new(SHARED_BURST, SHARED_PER_SEC, Instant::now()),
                last_purge: None,
            }),
            suppressed: Arc::new(AtomicU64::new(0)),
        }
    }
}

// None: no `from` field. Some(None): a `from` that names no address. A `from` is a socket address or an IP address.
struct PeerField(Option<Option<IpAddr>>);

impl Visit for PeerField {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "from" {
            let text = format!("{value:?}");
            let ip = text
                .parse::<SocketAddr>()
                .map(|a| a.ip())
                .or_else(|_| text.parse::<IpAddr>());
            self.0 = Some(ip.ok());
        }
    }
}

impl<S: Subscriber> Layer<S> for PeerLogLimit {
    fn event_enabled(&self, event: &Event<'_>, _: Context<'_, S>) -> bool {
        if *event.metadata().level() != Level::WARN {
            return true;
        }
        let mut peer = PeerField(None);
        event.record(&mut peer);
        let Some(from) = peer.0 else {
            return true;
        };
        // Log volume is a wall-clock budget, not a server step: this layer reads the clock itself (ADR 0046).
        let now = Instant::now();
        let allowed = self.budgets.lock().is_ok_and(|mut b| match from {
            Some(ip) => b.allow(ip, now),
            None => b.shared.allow(now),
        });
        if !allowed {
            self.suppressed.fetch_add(1, Ordering::Relaxed);
        }
        allowed
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use tracing::warn;
    use tracing_subscriber::layer::SubscriberExt;

    use super::*;

    struct Count(Arc<AtomicUsize>);

    impl<S: Subscriber> Layer<S> for Count {
        fn on_event(&self, _: &Event<'_>, _: Context<'_, S>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn logged(f: impl FnOnce()) -> usize {
        let count = Arc::new(AtomicUsize::new(0));
        let subscriber = tracing_subscriber::registry()
            .with(PeerLogLimit::default())
            .with(Count(count.clone()));
        tracing::subscriber::with_default(subscriber, f);
        count.load(Ordering::Relaxed)
    }

    fn peer(last: u8) -> SocketAddr {
        SocketAddr::from(([203, 0, 113, last], 5000))
    }

    #[test]
    fn a_flooding_peer_runs_out_and_others_still_log() {
        let (flood, other) = (peer(1), peer(2));
        let n = logged(|| {
            for _ in 0..1000 {
                warn!(from = %flood, "bad packet");
            }
            warn!(from = %other, "bad packet");
        });
        // A little refill may land while the loop runs.
        assert!((PEER_BURST as usize + 1..PEER_BURST as usize + 10).contains(&n), "{n}");
    }

    #[test]
    fn a_spoofed_flood_runs_out_of_the_shared_budget() {
        let n = logged(|| {
            for i in 0..2000u32 {
                let from = SocketAddr::from((i.to_be_bytes(), 5000));
                warn!(%from, "bad packet");
            }
        });
        assert!((SHARED_BURST as usize..SHARED_BURST as usize + 30).contains(&n), "{n}");
    }

    #[test]
    fn a_from_that_is_no_address_passes_only_the_shared_budget() {
        let n = logged(|| {
            for _ in 0..2000 {
                warn!(from = "unknown", "recv error");
            }
        });
        assert!((SHARED_BURST as usize..SHARED_BURST as usize + 30).contains(&n), "{n}");
    }

    #[test]
    fn what_is_dropped_is_counted() {
        let limit = PeerLogLimit::default();
        let counter = limit.suppressed_counter();
        let subscriber = tracing_subscriber::registry().with(limit);
        let flood = peer(1);
        tracing::subscriber::with_default(subscriber, || {
            for _ in 0..100 {
                warn!(from = %flood, "bad packet");
            }
        });
        assert!((70..=80).contains(&counter.take()));
        assert_eq!(counter.take(), 0);
    }

    #[test]
    fn a_full_table_is_scanned_at_most_once_a_second() {
        let limit = PeerLogLimit::default();
        let mut b = limit.budgets.lock().expect("uncontended");
        for i in 0..MAX_PEERS as u32 {
            let mut spent = RateLimit::new(PEER_BURST, PEER_PER_SEC, Instant::now());
            spent.spend(PEER_BURST);
            b.peers.insert(IpAddr::from(i.to_be_bytes()), spent);
        }
        let stranger = IpAddr::from([203, 0, 113, 9]);
        assert!(!b.allow(stranger, Instant::now()));
        let scanned_at = b.last_purge;
        assert!(scanned_at.is_some());
        assert!(!b.allow(stranger, Instant::now()));
        assert_eq!(b.last_purge, scanned_at);
    }

    #[test]
    fn events_without_a_peer_are_not_limited() {
        let n = logged(|| {
            for _ in 0..1000 {
                warn!("the server's own warning");
            }
        });
        assert_eq!(n, 1000);
    }
}
