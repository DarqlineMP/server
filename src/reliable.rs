//! Reliable event lane endpoint (ADR 0007): one connection's end of an in-order event stream, both directions.
//! Go-Back-N + cumulative ack:
//! - rx: deliver only the next expected `event_id`; gaps and duplicates are dropped, and the cumulative ack tells the
//!   peer what to resend;
//! - tx: assign monotonic `event_id`s, hold events until acked, resend past the RTO.
//!
//! An outgoing event is a bundle: the payloads enqueued for the connection within one step share its `event_id` while
//! they fit in one datagram, and travel, get acked and get resent together (ADR 0007). `Lanes::seal_all` ends the open
//! bundle of every lane when the payloads leave for the wire.
//!
//! `event_id` is 1-based and resets with the endpoint, so reconnect / id reuse needs no per-event generation tag: the
//! game connection's lifetime, which is the endpoint's, isolates generations.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::perf::LaneStats;
use crate::protocol::{
    Outbound, RELIABLE_BUNDLE_HEADER_LEN, RELIABLE_BUNDLE_ITEM_LEN, RELIABLE_BUNDLE_MAX_COUNT, RELIABLE_BUNDLE_MAX_LEN,
};

/// An outgoing payload of the lane: its encoded length decides how many share a bundle.
pub(crate) trait LanePayload: Clone {
    fn wire_len(&self) -> usize;
}

impl LanePayload for Outbound {
    fn wire_len(&self) -> usize {
        self.encode().len()
    }
}

/// The most bundles `count` events of `wire_len` bytes each take when enqueued one after another, whatever bundle is
/// open before them: the room `droppable_room` must show for them.
pub(crate) fn bundles_for(count: usize, wire_len: usize) -> usize {
    let per_bundle = ((RELIABLE_BUNDLE_MAX_LEN - RELIABLE_BUNDLE_HEADER_LEN) / (RELIABLE_BUNDLE_ITEM_LEN + wire_len))
        .clamp(1, RELIABLE_BUNDLE_MAX_COUNT);
    count.div_ceil(per_bundle)
}

/// The retransmission timeout before the first round-trip sample, and its floor after (ADR 0007): a link that acks
/// within it resends as with a fixed RTO. The tick that drives resends is only the wakeup granularity; the age of an
/// event's last send gates its resend.
pub(crate) const RELIABLE_RTO_MIN: Duration = Duration::from_millis(250);

/// The ceiling of the RTO and of an event's backoff.
pub(crate) const RELIABLE_RTO_MAX: Duration = Duration::from_secs(2);

/// Soft bound, in unacked bundles, for DROPPABLE events (chat, skills, pickups, wanted): beyond it they are dropped
/// without disconnecting. A guard against a stalled link, not a rate limit.
pub(crate) const MAX_PENDING_RELIABLE: usize = 256;

/// Hard ceiling for CRITICAL events, above the soft cap, so a queue full of droppable events never starves a
/// critical edge (ADR 0020). Reaching it means ~512 unacked events: a dead link, so the endpoint latches `overflowed`
/// and the session disconnects it.
pub(crate) const RELIABLE_HARD_CAP: usize = 2 * MAX_PENDING_RELIABLE;

/// Most events one connection gets resent per call of `due_resends`, oldest first: what a peer that stops acking can pull
/// from the server. The rest stay due; Go-Back-N needs the oldest first anyway. A lost event makes everything behind it
/// due, so this has to outrun what a busy lane enqueues or a little loss ends in the hard cap.
pub(crate) const RELIABLE_RESEND_BUDGET: usize = 32;

/// The lane may hold unacked events without an ack moving this long. A live link acks well within it, whatever else its
/// peer sends; a lossy one drains slowly, but keeps moving.
pub(crate) const RELIABLE_STALL_LIMIT: Duration = Duration::from_secs(15);

/// A lane whose acks may still wait in the server's own inbox is stalled only past this: the inbox lags one pass over
/// the connections, far less, so only a client that keeps its packets waiting without acking reaches it.
pub(crate) const WAITING_STALL_LIMIT: Duration = Duration::from_secs(RELIABLE_STALL_LIMIT.as_secs() * 2);

/// Acks in a row that leave the oldest unacked bundle pending: the peer receives later datagrams but not that one, so it
/// is resent without waiting for its RTO (fast retransmit, ADR 0007).
pub(crate) const FAST_RESEND_DUP_ACKS: u32 = 2;

/// What the lanes of one server share: the hand-offs of its sends to the wire, each of which ends every open bundle at
/// once; the lanes that may hold unacked bundles, which the resend tick visits instead of every connection; and the
/// counters of all of them (`perf`).
#[derive(Clone, Default)]
pub(crate) struct Lanes(Rc<SharedLanes>);

#[derive(Default)]
struct SharedLanes {
    handoffs: Cell<u64>,
    busy: RefCell<Vec<SocketAddr>>,
    stats: RefCell<LaneStats>,
}

impl Lanes {
    /// Ends the open bundle of every lane: what was enqueued so far leaves for the wire.
    pub(crate) fn seal_all(&self) {
        self.0.handoffs.set(self.0.handoffs.get().wrapping_add(1));
    }

    /// The lanes that held unacked bundles since the last call, each once. `due_resends` lists a lane again while it
    /// still holds some.
    pub(crate) fn take_busy(&self) -> Vec<SocketAddr> {
        let mut busy = self.0.busy.take();
        busy.sort_unstable();
        busy.dedup();
        busy
    }

    /// The counters of every lane since the last call: delivery times and resends as they happen, depth and RTO as the
    /// resend tick sampled them (`drain_stats`).
    pub(crate) fn take_stats(&self) -> LaneStats {
        self.0.stats.take()
    }

    fn handoff(&self) -> u64 {
        self.0.handoffs.get()
    }
}

/// One bundle: the events of one step for the connection that fit in a datagram.
struct Pending<P> {
    event_id: u32,
    payloads: Vec<P>,
    len: usize, // the bundle's datagram length, as `Outbound::encode_bundle` writes it
    // Takes the events of this step until a hand-off to the wire after `handoff`, or a resend, ends it.
    open: bool,
    handoff: u64,
    last_sent: Instant,
    first_sent: Instant,
    timeouts: u32, // resends by the timer: each doubles the wait before the next while the peer is silent
    resent: bool,  // sent more than once: its ack may answer either copy
    lost: bool,    // the acks show the peer lacks it: resent at the next check, whatever its age
}

/// One connection's reliable event-lane endpoint (see module docs). Generic over the outgoing payload
/// `P` (the server enqueues `Outbound`); the rx side is payload-agnostic (it only orders `event_id`).
pub(crate) struct ReliableEndpoint<P> {
    rx_expected: u32, // next event_id to deliver in order (1-based; 1 = nothing delivered yet)
    tx_next: u32,     // next event_id to assign to an outgoing event (1-based)
    tx_unacked: VecDeque<Pending<P>>, // outgoing bundles awaiting ack, ascending event_id
    // Latched at the hard cap: the peer stopped acking a never-dropped stream; the session tears the connection down
    // instead of leaking. Sticky.
    overflowed: bool,
    rtt: Option<Duration>, // the connection's smoothed round trip: acks of events sent once, keepalive pongs
    rtt_var: Duration,     // how far the samples stray from it
    dup_acks: u32,         // acks in a row that moved nothing
    last_progress: Instant, // the last ack that covered an event, or the first event into an empty queue
    // The deepest the tx queue got since the last `drain_stats`.
    peak_depth: usize,
    lanes: Lanes,
    // The connection's address, by which `Lanes` lists it, and whether it is listed.
    addr: SocketAddr,
    listed: bool,
}

impl<P: LanePayload> ReliableEndpoint<P> {
    /// The lane of the connection at `addr`, one of `lanes`.
    pub(crate) fn new(now: Instant, lanes: &Lanes, addr: SocketAddr) -> Self {
        Self {
            rx_expected: 1,
            tx_next: 1,
            tx_unacked: VecDeque::new(),
            overflowed: false,
            rtt: None,
            rtt_var: Duration::ZERO,
            dup_acks: 0,
            last_progress: now,
            peak_depth: 0,
            lanes: lanes.clone(),
            addr,
            listed: false,
        }
    }

    /// A lane sharing nothing with any other.
    #[cfg(test)]
    pub(crate) fn detached(now: Instant) -> Self {
        Self::new(now, &Lanes::default(), SocketAddr::from(([127, 0, 0, 1], 0)))
    }

    /// Returns `(deliver, ack)`: deliver only the next in-order event; the cumulative ack is returned even for a
    /// duplicate or gap, so a lost ack self-heals.
    pub(crate) fn receive(&mut self, event_id: u32) -> (bool, u32) {
        let deliver = event_id == self.rx_expected;
        if deliver {
            self.rx_expected += 1;
        }
        (deliver, self.rx_expected - 1)
    }

    /// The last event delivered in order (0 = none yet): every event the peer sent up to it has been handled.
    pub(crate) fn delivered(&self) -> u32 {
        self.rx_expected - 1
    }

    /// The last event enqueued (0 = none yet): the peer cannot have received a later one.
    pub(crate) fn sent(&self) -> u32 {
        self.tx_next - 1
    }

    /// How many droppable events `enqueue` accepts at least, so several that must go together can be checked up front:
    /// each may need a bundle of its own.
    pub(crate) fn droppable_room(&self) -> usize {
        MAX_PENDING_RELIABLE.saturating_sub(self.tx_unacked.len())
    }

    fn note_first_unacked(&mut self, now: Instant) {
        if self.tx_unacked.is_empty() {
            self.last_progress = now;
            self.list();
        }
    }

    /// Whether the lane is on the list of `Lanes::take_busy`. An address there may belong to a lane that has since closed
    /// and to a new one that took the address and is not listed.
    pub(crate) fn listed(&self) -> bool {
        self.listed
    }

    // Puts the lane on the resend tick's list.
    fn list(&mut self) {
        if !self.listed {
            self.listed = true;
            self.lanes.0.busy.borrow_mut().push(self.addr);
        }
    }

    /// Enqueue and send now: into the open bundle if it has room, else into a new one. `None` when a new bundle is needed
    /// and the queue is full: NO `event_id` is consumed (Go-Back-N would stall on a gap) and the caller drops the event.
    pub(crate) fn enqueue(&mut self, now: Instant, build: impl FnMut(u32) -> P) -> Option<P> {
        self.push(now, MAX_PENDING_RELIABLE, build)
    }

    /// Enqueue a CRITICAL event (lifecycle edges, detonation, clock): never refused at the soft cap, so it is never lost
    /// on a live link. Past `RELIABLE_HARD_CAP` it latches `overflowed` and returns `None`; the session then disconnects
    /// (edges are moot, the client re-syncs on reconnect).
    pub(crate) fn enqueue_critical(&mut self, now: Instant, build: impl FnMut(u32) -> P) -> Option<P> {
        let payload = self.push(now, RELIABLE_HARD_CAP, build);
        if payload.is_none() {
            self.overflowed = true;
        }
        payload
    }

    fn push(&mut self, now: Instant, cap: usize, mut build: impl FnMut(u32) -> P) -> Option<P> {
        let handoff = self.lanes.handoff();
        if let Some(open) = self.tx_unacked.back_mut().filter(|p| p.open && p.handoff == handoff) {
            let payload = build(open.event_id);
            let len = open.len + RELIABLE_BUNDLE_ITEM_LEN + payload.wire_len();
            if open.payloads.len() < RELIABLE_BUNDLE_MAX_COUNT && len <= RELIABLE_BUNDLE_MAX_LEN {
                open.len = len;
                open.payloads.push(payload.clone());
                return Some(payload);
            }
        }
        if self.tx_unacked.len() >= cap {
            return None;
        }
        self.seal();
        self.note_first_unacked(now);
        let event_id = self.tx_next;
        self.tx_next += 1;
        let payload = build(event_id);
        self.tx_unacked.push_back(Pending {
            event_id,
            len: RELIABLE_BUNDLE_HEADER_LEN + RELIABLE_BUNDLE_ITEM_LEN + payload.wire_len(),
            payloads: vec![payload.clone()],
            open: true,
            handoff,
            last_sent: now,
            first_sent: now,
            timeouts: 0,
            resent: false,
            lost: false,
        });
        self.peak_depth = self.peak_depth.max(self.tx_unacked.len());
        Some(payload)
    }

    /// Ends this lane's open bundle: its events are on their way to the wire, so a later event must not share its
    /// `event_id`.
    pub(crate) fn seal(&mut self) {
        if let Some(open) = self.tx_unacked.back_mut() {
            open.open = false;
        }
    }

    /// tx: whether this endpoint's critical stream ever hit the hard cap (`enqueue_critical` overflow). The session
    /// tears such a connection down — the peer is not acking a never-dropped lane, so the link cannot recover.
    pub(crate) fn is_overflowed(&self) -> bool {
        self.overflowed
    }

    /// tx: apply the peer's cumulative `ack` — drop every unacked event with `event_id <= ack`
    /// (front-to-back, since the queue is ascending). The newest of them samples the round trip if it was sent only once:
    /// the ack of a resent event may answer either copy (Karn's algorithm). Keepalive pongs measure a link slower than
    /// the RTO. An ack that moves nothing counts toward a fast retransmit.
    pub(crate) fn ack(&mut self, ack: u32, now: Instant) {
        let mut newest = None;
        while self.tx_unacked.front().is_some_and(|p| p.event_id <= ack) {
            newest = self.tx_unacked.pop_front();
            if let Some(p) = &newest {
                let age = now.saturating_duration_since(p.first_sent);
                let us = age.as_micros().try_into().unwrap_or(u64::MAX);
                self.lanes.0.stats.borrow_mut().delivery_us.record(us);
            }
        }
        let Some(p) = newest else {
            self.note_duplicate_ack(ack, now);
            return;
        };
        self.last_progress = now;
        self.dup_acks = 0;
        if !p.resent {
            self.sample_rtt(now.saturating_duration_since(p.first_sent));
            return;
        }
        // Go-Back-N: a resend filled the gap, and the peer dropped the later bundles that reached it before the resend
        // did. Those sent before it are lost; the ones sent after it are on their way.
        for q in self.tx_unacked.iter_mut().filter(|q| q.last_sent < p.last_sent) {
            q.lost = true;
        }
    }

    // An ack that moves nothing answers a datagram past a gap, or a duplicate. Enough of them in a row mark the oldest
    // unacked bundle lost. Once resent, it is marked again only a round trip after: the acks of the datagrams that were
    // already on their way when the resend left say nothing of it.
    fn note_duplicate_ack(&mut self, ack: u32, now: Instant) {
        if self
            .tx_unacked
            .front()
            .is_none_or(|p| p.event_id != ack.wrapping_add(1))
        {
            return;
        }
        self.dup_acks += 1;
        if self.dup_acks < FAST_RESEND_DUP_ACKS {
            return;
        }
        let rtt = self.rtt.unwrap_or(RELIABLE_RTO_MIN);
        if let Some(front) = self.tx_unacked.front_mut()
            && (!front.resent || now.saturating_duration_since(front.last_sent) >= rtt)
        {
            front.lost = true;
            self.dup_acks = 0;
        }
    }

    /// Folds one round-trip sample of the connection into the smoothed RTT and its variation (RFC 6298). A keepalive
    /// pong samples it too, so an idle lane does not keep a stale value.
    pub(crate) fn sample_rtt(&mut self, sample: Duration) {
        match self.rtt {
            None => {
                self.rtt = Some(sample);
                self.rtt_var = sample / 2;
            }
            Some(rtt) => {
                self.rtt_var = (self.rtt_var * 3 + rtt.abs_diff(sample)) / 4;
                self.rtt = Some((rtt * 7 + sample) / 8);
            }
        }
    }

    /// The connection's retransmission timeout: the smoothed round trip plus four times its variation, within
    /// `RELIABLE_RTO_MIN..=RELIABLE_RTO_MAX` (ADR 0007).
    pub(crate) fn rto(&self) -> Duration {
        self.rtt
            .map_or(RELIABLE_RTO_MIN, |rtt| rtt + self.rtt_var * 4)
            .clamp(RELIABLE_RTO_MIN, RELIABLE_RTO_MAX)
    }

    /// The smoothed round trip, as of the last sample; None before the first.
    pub(crate) fn rtt(&self) -> Option<Duration> {
        self.rtt
    }

    #[cfg(test)]
    pub(crate) fn set_rtt_for_test(&mut self, rtt: Duration) {
        self.rtt = Some(rtt);
    }

    /// tx: whether the peer has acked `event_id`.
    pub(crate) fn acked(&self, event_id: u32) -> bool {
        self.tx_unacked.front().is_none_or(|p| p.event_id > event_id)
    }

    /// tx: every event that waits for its ack, oldest first.
    #[cfg(test)]
    pub(crate) fn unacked(&self) -> impl Iterator<Item = &P> {
        self.tx_unacked.iter().flat_map(|p| p.payloads.iter())
    }

    /// tx: the `event_id` of the newest unacked event that matches, if any.
    pub(crate) fn newest_unacked(&self, matches: impl Fn(&P) -> bool) -> Option<u32> {
        self.tx_unacked
            .iter()
            .rev()
            .find(|p| p.payloads.iter().any(&matches))
            .map(|p| p.event_id)
    }

    /// tx: the events of the oldest unacked bundles the acks showed lost or whose age has reached the RTO, up to
    /// `RELIABLE_RESEND_BUDGET` bundles, marking them resent at `now`. `heard` is the last packet from the peer: silent
    /// since a bundle's last send, it waits the RTO doubled for each earlier resend by the timer (at most
    /// `RELIABLE_RTO_MAX`); a live peer lost a datagram, not its link. A resent bundle is sealed. The lane stays on the
    /// list of `Lanes::take_busy` while bundles remain unacked.
    pub(crate) fn due_resends(&mut self, now: Instant, heard: Option<Instant>) -> Vec<P> {
        let rto = self.rto();
        let mut out = Vec::new();
        let mut bundles = 0;
        for p in self.tx_unacked.iter_mut() {
            if bundles == RELIABLE_RESEND_BUDGET {
                break;
            }
            let backoff = if heard.is_some_and(|h| h > p.last_sent) {
                0
            } else {
                p.timeouts.min(8)
            };
            let wait = rto.saturating_mul(1 << backoff).min(RELIABLE_RTO_MAX);
            if p.lost || now.duration_since(p.last_sent) >= wait {
                if !p.lost {
                    p.timeouts += 1;
                }
                p.lost = false;
                p.resent = true;
                p.last_sent = now;
                p.open = false;
                out.extend(p.payloads.iter().cloned());
                bundles += 1;
            }
        }
        self.lanes.0.stats.borrow_mut().resends += out.len() as u64;
        self.listed = false;
        if !self.tx_unacked.is_empty() {
            self.list();
        }
        out
    }

    /// Records the queue's peak depth in bundles since the previous call and the current RTO, one sample each, into the
    /// counters of `Lanes`. The next peak starts from the current depth.
    pub(crate) fn drain_stats(&mut self) {
        let mut stats = self.lanes.0.stats.borrow_mut();
        stats.depth.record(self.peak_depth as u64);
        stats
            .rto_us
            .record(self.rto().as_micros().try_into().unwrap_or(u64::MAX));
        self.peak_depth = self.tx_unacked.len();
    }

    /// tx: whether events have waited with no ack moving for `RELIABLE_STALL_LIMIT`: the peer stopped acking, even if it
    /// keeps the connection alive with other packets.
    pub(crate) fn is_stalled(&self, now: Instant) -> bool {
        self.stall(now) > RELIABLE_STALL_LIMIT
    }

    /// tx: how long events have waited with no ack moving; zero when nothing is unacked.
    pub(crate) fn stall(&self, now: Instant) -> Duration {
        if self.tx_unacked.is_empty() {
            Duration::ZERO
        } else {
            now.saturating_duration_since(self.last_progress)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Each test payload takes 100 bytes in a bundle: 11 share one.
    impl LanePayload for u32 {
        fn wire_len(&self) -> usize {
            100
        }
    }

    const PER_BUNDLE: usize = (RELIABLE_BUNDLE_MAX_LEN - RELIABLE_BUNDLE_HEADER_LEN) / (RELIABLE_BUNDLE_ITEM_LEN + 100);

    // A reliable stream of distinct payloads, so a test can assert WHICH event was delivered/resent.
    fn ep() -> ReliableEndpoint<u32> {
        ReliableEndpoint::detached(Instant::now())
    }

    // One event in a step of its own: a bundle of one.
    fn one(e: &mut ReliableEndpoint<u32>, now: Instant, build: impl FnMut(u32) -> u32) -> Option<u32> {
        let payload = e.enqueue(now, build);
        e.seal();
        payload
    }

    fn one_critical(e: &mut ReliableEndpoint<u32>, now: Instant, build: impl FnMut(u32) -> u32) -> Option<u32> {
        let payload = e.enqueue_critical(now, build);
        e.seal();
        payload
    }

    #[test]
    fn the_events_of_a_step_share_a_bundle_until_it_fills() {
        let mut e = ep();
        let now = Instant::now();
        for _ in 0..PER_BUNDLE {
            assert_eq!(e.enqueue(now, |id| id), Some(1));
        }
        // The next one does not fit in the datagram: a bundle of its own.
        assert_eq!(e.enqueue(now, |id| id), Some(2));
        assert_eq!(e.tx_unacked.len(), 2);
        assert_eq!(e.sent(), 2);
    }

    #[test]
    fn events_in_a_row_take_no_more_bundles_than_counted() {
        let now = Instant::now();
        for count in [0, 1, PER_BUNDLE, PER_BUNDLE + 1, 600] {
            let mut e = ep();
            e.enqueue(now, |id| id);
            let before = e.tx_unacked.len();
            for _ in 0..count {
                e.enqueue(now, |id| id);
            }
            assert!(e.tx_unacked.len() - before <= bundles_for(count, 100), "{count}");
        }
        assert_eq!(bundles_for(PER_BUNDLE + 1, 100), 2);
    }

    #[test]
    fn a_sealed_bundle_takes_no_more_events() {
        let mut e = ep();
        let now = Instant::now();
        assert_eq!(e.enqueue(now, |id| id), Some(1));
        e.seal();
        assert_eq!(e.enqueue(now, |id| id), Some(2));
        assert_eq!(e.enqueue(now, |id| id), Some(2));
    }

    #[test]
    fn a_bundle_is_acked_and_resent_whole() {
        let mut e = ep();
        let t0 = Instant::now();
        for _ in 0..3 {
            e.enqueue(t0, |id| id);
        }
        e.seal();
        assert_eq!(one(&mut e, t0, |id| id * 10), Some(20));
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN, None), vec![1, 1, 1, 20]);
        e.ack(1, t0 + RELIABLE_RTO_MIN);
        // Bundle 2 was resent once too: its next resend waits twice the RTO.
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN * 3, None), vec![20]);
        assert!(e.acked(1) && !e.acked(2));
    }

    #[test]
    fn a_resent_bundle_takes_no_more_events() {
        let mut e = ep();
        let t0 = Instant::now();
        e.enqueue(t0, |id| id);
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN, None), vec![1]);
        assert_eq!(e.enqueue(t0 + RELIABLE_RTO_MIN, |id| id), Some(2));
    }

    #[test]
    fn a_bundle_holds_at_most_255_events() {
        #[derive(Clone)]
        struct Empty;
        impl LanePayload for Empty {
            fn wire_len(&self) -> usize {
                1
            }
        }
        let mut e = ReliableEndpoint::<Empty>::detached(Instant::now());
        let now = Instant::now();
        for _ in 0..RELIABLE_BUNDLE_MAX_COUNT {
            e.enqueue(now, |_| Empty);
        }
        assert_eq!(e.tx_unacked.len(), 1);
        e.enqueue(now, |_| Empty);
        assert_eq!(e.tx_unacked.len(), 2);
    }

    #[test]
    fn a_full_queue_still_fills_its_open_bundle() {
        let mut e = ep();
        let now = Instant::now();
        for _ in 0..MAX_PENDING_RELIABLE - 1 {
            one(&mut e, now, |id| id);
        }
        let last = MAX_PENDING_RELIABLE as u32;
        assert_eq!(e.enqueue(now, |id| id), Some(last));
        // The queue is full, but the open bundle has room: the event costs no queue slot.
        assert_eq!(e.enqueue(now, |id| id), Some(last));
        e.seal();
        assert_eq!(e.enqueue(now, |id| id), None);
        assert_eq!(e.sent(), last);
    }

    #[test]
    fn the_newest_unacked_match_is_found_inside_a_bundle() {
        let mut e = ep();
        let now = Instant::now();
        one(&mut e, now, |_| 7);
        e.enqueue(now, |_| 8);
        e.enqueue(now, |_| 9);
        assert_eq!(e.newest_unacked(|&p| p == 7), Some(1));
        assert_eq!(e.newest_unacked(|&p| p == 8), Some(2));
        assert_eq!(e.newest_unacked(|&p| p == 5), None);
    }

    #[test]
    fn drain_stats_reports_peak_depth_and_delivery_times() {
        let start = Instant::now();
        let lanes = Lanes::default();
        let mut e = ReliableEndpoint::<u32>::new(start, &lanes, SocketAddr::from(([127, 0, 0, 1], 1)));
        for _ in 0..3 {
            one(&mut e, start, |id| id);
        }
        e.ack(2, start + Duration::from_millis(40));
        e.drain_stats();
        let stats = lanes.take_stats();
        assert_eq!((stats.depth.count(), stats.depth.max()), (1, 3));
        assert_eq!(stats.delivery_us.count(), 2);
        assert_eq!(stats.delivery_us.max(), 40_000);

        // The next window's peak starts from what is still queued.
        e.drain_stats();
        let next = lanes.take_stats();
        assert_eq!((next.depth.max(), next.delivery_us.count()), (1, 0));
    }

    #[test]
    fn a_handoff_of_the_lanes_ends_every_open_bundle() {
        let now = Instant::now();
        let lanes = Lanes::default();
        let mut a = ReliableEndpoint::<u32>::new(now, &lanes, SocketAddr::from(([127, 0, 0, 1], 1)));
        let mut b = ReliableEndpoint::<u32>::new(now, &lanes, SocketAddr::from(([127, 0, 0, 1], 2)));
        assert_eq!((a.enqueue(now, |id| id), b.enqueue(now, |id| id)), (Some(1), Some(1)));
        assert_eq!(a.enqueue(now, |id| id), Some(1), "the bundle of the step is open");
        lanes.seal_all();
        assert_eq!((a.enqueue(now, |id| id), b.enqueue(now, |id| id)), (Some(2), Some(2)));
    }

    #[test]
    fn only_lanes_with_unacked_bundles_are_busy() {
        let now = Instant::now();
        let lanes = Lanes::default();
        let (at_a, at_b) = (
            SocketAddr::from(([127, 0, 0, 1], 1)),
            SocketAddr::from(([127, 0, 0, 1], 2)),
        );
        let mut a = ReliableEndpoint::<u32>::new(now, &lanes, at_a);
        let _idle = ReliableEndpoint::<u32>::new(now, &lanes, at_b);
        a.enqueue(now, |id| id);
        a.enqueue(now, |id| id);
        assert_eq!(lanes.take_busy(), vec![at_a]);
        assert!(lanes.take_busy().is_empty(), "taken once");
        // Still unacked after the tick's visit: listed again.
        assert!(a.due_resends(now, None).is_empty());
        assert_eq!(lanes.take_busy(), vec![at_a]);
        a.ack(1, now);
        assert!(a.due_resends(now, None).is_empty());
        assert!(lanes.take_busy().is_empty(), "nothing left to resend");
        // The next event lists it again.
        lanes.seal_all();
        a.enqueue(now, |id| id);
        assert_eq!(lanes.take_busy(), vec![at_a]);
    }

    #[test]
    fn a_lane_that_takes_the_address_of_a_busy_one_is_not_listed() {
        let now = Instant::now();
        let lanes = Lanes::default();
        let at = SocketAddr::from(([127, 0, 0, 1], 1));
        let mut closed = ReliableEndpoint::<u32>::new(now, &lanes, at);
        closed.enqueue(now, |id| id);
        drop(closed);
        let next = ReliableEndpoint::<u32>::new(now, &lanes, at);
        assert_eq!(lanes.take_busy(), vec![at], "the address outlives its lane");
        assert!(!next.listed());
    }

    #[test]
    fn rx_delivers_in_order_and_acks_cumulatively() {
        let mut e = ep();
        assert_eq!(e.receive(1), (true, 1)); // first in-order -> deliver, ack 1
        assert_eq!(e.receive(2), (true, 2));
        assert_eq!(e.receive(3), (true, 3));
    }

    #[test]
    fn rx_drops_gap_and_holds_ack_until_filled() {
        let mut e = ep();
        assert_eq!(e.receive(1), (true, 1));
        // event 2 lost; 3 arrives early -> dropped, ack stays at 1 so the peer resends from 2.
        assert_eq!(e.receive(3), (false, 1));
        assert_eq!(e.receive(4), (false, 1));
        // the resent 2 fills the gap; now the buffered-but-dropped 3/4 are re-sent in order.
        assert_eq!(e.receive(2), (true, 2));
        assert_eq!(e.receive(3), (true, 3));
        assert_eq!(e.receive(4), (true, 4));
    }

    #[test]
    fn rx_reacks_duplicate_without_redelivering() {
        let mut e = ep();
        assert_eq!(e.receive(1), (true, 1));
        assert_eq!(e.receive(2), (true, 2));
        // a duplicate of an already-delivered event -> not delivered, but re-acked (self-heals a lost ack).
        assert_eq!(e.receive(1), (false, 2));
        assert_eq!(e.receive(2), (false, 2));
    }

    #[test]
    fn tx_assigns_monotonic_ids_and_sends_immediately() {
        let mut e = ep();
        let now = Instant::now();
        assert_eq!(one(&mut e, now, |id| id * 10), Some(10)); // event_id 1
        assert_eq!(one(&mut e, now, |id| id * 10), Some(20)); // event_id 2
        assert_eq!(one(&mut e, now, |id| id * 10), Some(30)); // event_id 3
    }

    #[test]
    fn tx_ack_drops_covered_events() {
        let mut e = ep();
        let now = Instant::now();
        for _ in 0..4 {
            one(&mut e, now, |id| id);
        }
        e.ack(2, now); // covers event_id 1 and 2
        // only 3 and 4 remain unacked: after RTO they resend, 1/2 do not.
        let due = e.due_resends(now + RELIABLE_RTO_MIN, None);
        assert_eq!(due, vec![3, 4]);
    }

    #[test]
    fn rtt_samples_the_newest_acked_event_and_smooths() {
        let mut e = ep();
        let t0 = Instant::now();
        assert_eq!(e.rtt(), None);
        one(&mut e, t0, |id| id);
        one(&mut e, t0 + Duration::from_millis(40), |id| id);
        // A cumulative ack answers the newest event it covers, not the older one that waited for it.
        e.ack(2, t0 + Duration::from_millis(120));
        assert_eq!(e.rtt(), Some(Duration::from_millis(80)));
        one(&mut e, t0 + Duration::from_millis(200), |id| id);
        e.ack(3, t0 + Duration::from_millis(360));
        assert_eq!(e.rtt(), Some(Duration::from_millis(90)));
        // An ack covering nothing new samples nothing.
        e.ack(3, t0 + Duration::from_secs(9));
        assert_eq!(e.rtt(), Some(Duration::from_millis(90)));
    }

    #[test]
    fn the_ack_of_a_resent_event_samples_nothing_and_a_pong_still_measures_the_link() {
        let mut e = ep();
        let t0 = Instant::now();
        one(&mut e, t0, |id| id);
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN, None), vec![1]);
        e.ack(1, t0 + Duration::from_millis(400));
        assert_eq!(e.rtt(), None, "it may answer either copy");
        assert!(e.acked(1), "the ack still counts");
        e.sample_rtt(Duration::from_millis(400));
        assert_eq!(e.rtt(), Some(Duration::from_millis(400)));
    }

    #[test]
    fn the_rto_is_the_round_trip_plus_four_variations_within_its_bounds() {
        let mut e = ep();
        assert_eq!(e.rto(), RELIABLE_RTO_MIN, "before the first sample");
        e.sample_rtt(Duration::from_millis(40));
        // 40 + 4 * 20 = 120: a quick link keeps the floor.
        assert_eq!(e.rto(), RELIABLE_RTO_MIN);
        let mut slow = ep();
        slow.sample_rtt(Duration::from_millis(300));
        // 300 + 4 * 150.
        assert_eq!(slow.rto(), Duration::from_millis(900));
        for _ in 0..50 {
            slow.sample_rtt(Duration::from_millis(300));
        }
        // A steady link: the variation fades, the RTO comes down to the round trip.
        assert!(slow.rto() < Duration::from_millis(310), "{:?}", slow.rto());
        let mut far = ep();
        far.sample_rtt(Duration::from_secs(3));
        assert_eq!(far.rto(), RELIABLE_RTO_MAX);
    }

    #[test]
    fn a_link_slower_than_the_floor_gets_no_resend_before_its_ack_can_arrive() {
        let mut e = ep();
        let t0 = Instant::now();
        for _ in 0..20 {
            e.sample_rtt(Duration::from_millis(400));
        }
        one(&mut e, t0, |id| id);
        assert!(e.due_resends(t0 + Duration::from_millis(400), None).is_empty());
        e.ack(1, t0 + Duration::from_millis(400));
        assert!(e.due_resends(t0 + RELIABLE_RTO_MAX, None).is_empty());
    }

    #[test]
    fn tx_resends_only_after_rto() {
        let mut e = ep();
        let t0 = Instant::now();
        one(&mut e, t0, |id| id); // event 1, last_sent = t0
        // before RTO: nothing due.
        assert!(e.due_resends(t0 + RELIABLE_RTO_MIN / 2, None).is_empty());
        // at/after RTO: resent, and last_sent advances so it is not resent again immediately.
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN, None), vec![1]);
        assert!(e.due_resends(t0 + RELIABLE_RTO_MIN, None).is_empty());
        // Each resend doubles the wait before the next one.
        assert!(e.due_resends(t0 + RELIABLE_RTO_MIN * 2, None).is_empty());
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN * 3, None), vec![1]);
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN * 7, None), vec![1]);
        // ... up to the ceiling.
        let mut at = t0 + RELIABLE_RTO_MIN * 7;
        for _ in 0..4 {
            at += RELIABLE_RTO_MAX;
            assert_eq!(e.due_resends(at, None), vec![1]);
        }
    }

    #[test]
    fn two_acks_that_move_nothing_resend_the_oldest_bundle_without_waiting_for_the_rto() {
        let mut e = ep();
        let t0 = Instant::now();
        e.sample_rtt(Duration::from_millis(100));
        for _ in 0..3 {
            one(&mut e, t0, |id| id);
        }
        // Sooner than the smoothed round trip: this link is a little quicker right now.
        let at = t0 + Duration::from_millis(90);
        // Bundle 1 is lost: 2 and 3 arrive past the gap, and each is answered with ack 0.
        e.ack(0, at);
        assert!(e.due_resends(at, None).is_empty(), "one such ack may be a duplicate");
        e.ack(0, at);
        assert_eq!(e.due_resends(at, None), vec![1]);
        // More of them within a round trip of the resend wait for it.
        e.ack(0, at);
        e.ack(0, at);
        assert!(e.due_resends(at + Duration::from_millis(50), None).is_empty());
    }

    #[test]
    fn a_resend_that_fills_the_gap_sends_again_what_went_before_it_and_not_what_came_after() {
        let mut e = ep();
        let t0 = Instant::now();
        e.sample_rtt(Duration::from_millis(100));
        one(&mut e, t0, |id| id);
        one(&mut e, t0, |id| id);
        let resent = t0 + Duration::from_millis(110);
        e.ack(0, resent);
        e.ack(0, resent);
        assert_eq!(e.due_resends(resent, None), vec![1]);
        one(&mut e, resent + Duration::from_millis(10), |id| id);
        // The resend fills the gap: the peer dropped 2, which reached it first; 3 left after the resend.
        e.ack(1, resent + Duration::from_millis(100));
        assert_eq!(e.due_resends(resent + Duration::from_millis(100), None), vec![2]);
    }

    #[test]
    fn a_peer_heard_from_since_the_last_send_gets_no_backoff() {
        let mut e = ep();
        let t0 = Instant::now();
        one(&mut e, t0, |id| id);
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN, None), vec![1]);
        // A frame came in after the resend: the link lives, the resend was lost.
        let heard = Some(t0 + RELIABLE_RTO_MIN + Duration::from_millis(10));
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN * 2, heard), vec![1]);
        // Silent since: the wait doubles for each of the two resends by the timer.
        assert!(e.due_resends(t0 + RELIABLE_RTO_MIN * 5, heard).is_empty());
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN * 6, heard), vec![1]);
    }

    #[test]
    fn the_events_behind_a_filled_gap_wait_only_the_base_rto() {
        let mut e = ep();
        let t0 = Instant::now();
        one(&mut e, t0, |id| id);
        one(&mut e, t0 + RELIABLE_RTO_MIN, |id| id);
        // Event 1 is lost and resent once; event 2, sent later, waits behind the gap.
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN, None), vec![1]);
        e.ack(1, t0 + RELIABLE_RTO_MIN + Duration::from_millis(50));
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN * 2, None), vec![2]);
    }

    #[test]
    fn resends_are_budgeted_oldest_first_and_the_rest_stay_due() {
        let mut e = ep();
        let t0 = Instant::now();
        let total = RELIABLE_RESEND_BUDGET as u32 + 5;
        for _ in 0..total {
            one(&mut e, t0, |id| id);
        }
        let first: Vec<u32> = (1..=RELIABLE_RESEND_BUDGET as u32).collect();
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN, None), first);
        let rest: Vec<u32> = (RELIABLE_RESEND_BUDGET as u32 + 1..=total).collect();
        assert_eq!(e.due_resends(t0 + RELIABLE_RTO_MIN, None), rest);
    }

    #[test]
    fn a_lane_that_keeps_draining_is_not_stalled_however_old_its_events() {
        let mut e = ep();
        let t0 = Instant::now();
        for _ in 0..3 {
            one(&mut e, t0, |id| id);
        }
        e.ack(1, t0 + RELIABLE_STALL_LIMIT);
        e.ack(2, t0 + RELIABLE_STALL_LIMIT * 2);
        assert!(!e.is_stalled(t0 + RELIABLE_STALL_LIMIT * 2 + Duration::from_secs(1)));
        // A repeated ack moves nothing.
        e.ack(2, t0 + RELIABLE_STALL_LIMIT * 3);
        assert!(e.is_stalled(t0 + RELIABLE_STALL_LIMIT * 3 + Duration::from_millis(1)));
    }

    #[test]
    fn stall_is_no_ack_moving_past_the_limit() {
        let mut e = ep();
        let t0 = Instant::now();
        assert!(!e.is_stalled(t0 + RELIABLE_STALL_LIMIT * 2), "nothing unacked");
        one(&mut e, t0, |id| id);
        assert!(!e.is_stalled(t0 + RELIABLE_STALL_LIMIT));
        assert!(e.is_stalled(t0 + RELIABLE_STALL_LIMIT + Duration::from_millis(1)));
        // A resend does not restart the wait: only an ack does.
        e.due_resends(t0 + RELIABLE_STALL_LIMIT, None);
        assert!(e.is_stalled(t0 + RELIABLE_STALL_LIMIT + Duration::from_millis(1)));
        e.ack(1, t0 + RELIABLE_STALL_LIMIT);
        assert!(!e.is_stalled(t0 + RELIABLE_STALL_LIMIT * 2));
    }

    #[test]
    fn enqueue_critical_rides_over_droppable_cap_then_hard_bounds() {
        let mut e = ep();
        let now = Instant::now();
        // A critical still queues past the DROPPABLE soft cap (ADR 0020: it must ride over a full chat queue) —
        // up to the higher hard cap it never drops on a live link, and does not flag.
        for _ in 0..RELIABLE_HARD_CAP {
            assert!(one_critical(&mut e, now, |id| id).is_some());
        }
        assert!(!e.is_overflowed());
        // At the hard cap: no further growth (queue stays bounded), and the endpoint is flagged so the session
        // disconnects the peer (it stopped acking a never-dropped lane).
        assert_eq!(one_critical(&mut e, now, |id| id), None);
        assert!(e.is_overflowed());
        assert_eq!(e.tx_unacked.len(), RELIABLE_HARD_CAP);
    }

    #[test]
    fn tx_full_queue_refuses_without_consuming_an_id() {
        let mut e = ep();
        let now = Instant::now();
        for _ in 0..MAX_PENDING_RELIABLE {
            assert!(one(&mut e, now, |id| id).is_some());
        }
        // queue full -> refuse, and consume no event_id (no gap in the stream).
        assert_eq!(one(&mut e, now, |id| id), None);
        // ack everything; the next enqueue resumes at the very next id (no skip from the refusal).
        e.ack(MAX_PENDING_RELIABLE as u32, now);
        assert_eq!(one(&mut e, now, |id| id), Some(MAX_PENDING_RELIABLE as u32 + 1));
    }
}
