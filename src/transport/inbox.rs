//! The server loop's inbox: what the reader opened, waiting until the loop takes it.
//!
//! Each connection has a queue of its own in arrival order, and the loop serves the connections in turn, taking a whole
//! queue at a time: a busy connection never holds up the others, and nothing reorders the packets of one connection.
//! Under load the queue keeps the newest movement instead of a backlog: a newer frame takes out the waiting frame of
//! the same subject and goes to the end, and acknowledgements that come one after another merge into the newest.
//! Reliable events, acknowledgements and the connection's end have a share of their own, so frames and other unreliable
//! packets never take their place. Hellos wait in a queue of their own, and the loop lets them in at its own pace
//! (`admit`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::Mutex;

use dlmp_game::BINDING_LEN;
use tokio::sync::Notify;

use super::Input;
use crate::protocol::{Inbound, NONCE_LEN};

/// Movement subjects one connection may have a frame of waiting: its body, the vehicles it syncs and its editor camera.
const QUEUED_SUBJECTS: usize = 8;
/// Reliable events and runs of acknowledgements one connection may have waiting.
const QUEUED_EVENTS_PER_CONNECTION: usize = 64;
/// Reliable events and runs of acknowledgements of all connections that may wait together: they are never dropped for
/// the others, but a flood of them is bounded.
const QUEUED_EVENTS: usize = 16384;
/// Places in the join line that joins left before their turn, beyond the joins still waiting, before the line drops
/// them: connections that come and go while others wait cannot grow it without bound.
const LINE_GAPS: usize = 64;

/// The listener's shares of the loop's queue.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shares {
    /// Unreliable packets other than frames, of all connections and of one.
    pub(super) unreliable: usize,
    pub(super) unreliable_per_connection: usize,
    pub(super) queries: usize,
}

/// What a packet is to the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Latest-wins state of one subject: a newer frame of it replaces the waiting one.
    Frame(Subject),
    /// A reliable event or a packet of the connection's upkeep: never dropped for frames or unreliable packets.
    Event,
    /// Any other unreliable packet: dropped once its share is full, as a congested link would lose it.
    Unreliable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Subject {
    Body,
    Vehicle(u32),
    Camera,
}

fn kind(packet: &Inbound) -> Kind {
    match *packet {
        Inbound::PlayerSync { .. } => Kind::Frame(Subject::Body),
        Inbound::VehicleFrame { vehicle_id, .. } => Kind::Frame(Subject::Vehicle(vehicle_id)),
        Inbound::EditCamera { .. } => Kind::Frame(Subject::Camera),
        Inbound::ClientAck { .. } | Inbound::ClientPong { .. } => Kind::Event,
        _ if packet.event_id().is_some() => Kind::Event,
        _ => Kind::Unreliable,
    }
}

// The sequence number of a frame, which counts up within a connection.
fn frame_seq(packet: &Inbound) -> Option<u32> {
    match *packet {
        Inbound::PlayerSync { seq, .. } | Inbound::VehicleFrame { seq, .. } | Inbound::EditCamera { seq, .. } => {
            Some(seq)
        }
        _ => None,
    }
}

#[expect(
    clippy::large_enum_variant,
    reason = "nearly every entry is a packet: a box would only add an allocation"
)]
enum Entry {
    Packet {
        packet: Inbound,
        len: usize,
        kind: Kind,
        // More acknowledgements of the same value that came right after this one.
        repeats: u32,
    },
    Closed,
}

impl Entry {
    fn ack(&self) -> Option<u32> {
        match self {
            Entry::Packet {
                packet: Inbound::ClientAck { ack },
                ..
            } => Some(*ack),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Queue {
    entries: VecDeque<Entry>,
    frames: usize,
    events: usize,
    unreliable: usize,
}

impl Queue {
    // Merges the acknowledgement at `at` into the one before it, if both are acknowledgements: the later one says all
    // the earlier did. One of the same value counts as a repeat, which tells the lane a datagram arrived past a gap. The
    // entry's `len` stays the bytes of the packets it stands for: itself and its repeats.
    fn merge_acks(&mut self, at: usize) -> bool {
        if at == 0 || at >= self.entries.len() {
            return false;
        }
        let (Some(earlier), Some(later)) = (self.entries[at - 1].ack(), self.entries[at].ack()) else {
            return false;
        };
        let Some(Entry::Packet {
            repeats: later_repeats,
            len,
            ..
        }) = self.entries.remove(at)
        else {
            return false;
        };
        if let Entry::Packet {
            packet,
            repeats,
            len: kept,
            ..
        } = &mut self.entries[at - 1]
        {
            if later == earlier {
                *repeats = repeats.saturating_add(later_repeats).saturating_add(1);
                *kept = kept.saturating_add(len);
            } else if later > earlier {
                *packet = Inbound::ClientAck { ack: later };
                *repeats = later_repeats;
                *kept = len;
            }
        }
        self.events -= 1;
        true
    }
}

struct Join {
    seq: u64,
    binding: [u8; BINDING_LEN],
    bytes: Vec<u8>,
}

struct Query {
    from: SocketAddr,
    nonce: [u8; NONCE_LEN],
    len: usize,
}

struct State {
    queues: HashMap<SocketAddr, Queue>,
    // Connections with something waiting, each once, in the order they got it.
    ready: VecDeque<SocketAddr>,
    queries: VecDeque<Query>,
    // The line: each join's address and place. A join that left before its turn leaves a gap here.
    line: VecDeque<(SocketAddr, u64)>,
    // The joins still waiting, by address.
    joining: HashMap<SocketAddr, Join>,
    next_join: u64,
    // The place in line of the next join the loop takes.
    taken_joins: u64,
    // Joins the loop lets in before it says again.
    admitted: usize,
    unreliable: usize,
    events: usize,
    dropped: u64,
    // The reader stopped: nothing more comes.
    closed: bool,
}

pub(super) struct Inbox {
    state: Mutex<State>,
    notify: Notify,
    shares: Shares,
}

/// What `Inbox::take` found.
pub(super) enum Taken {
    /// Inputs were moved to the batch.
    Some,
    Empty,
    /// The reader stopped and everything it left was taken.
    Closed,
}

impl Inbox {
    pub(super) fn new(shares: Shares) -> Inbox {
        Inbox {
            state: Mutex::new(State {
                queues: HashMap::new(),
                ready: VecDeque::new(),
                queries: VecDeque::new(),
                line: VecDeque::new(),
                joining: HashMap::new(),
                next_join: 0,
                taken_joins: 0,
                admitted: 0,
                unreliable: 0,
                events: 0,
                dropped: 0,
                closed: false,
            }),
            notify: Notify::new(),
            shares,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("the loop's inbox")
    }

    /// Queues a game packet of `from`, `len` bytes on the wire; false when its share was full and it was dropped.
    pub(super) fn push(&self, from: SocketAddr, packet: Inbound, len: usize) -> bool {
        let kind = kind(&packet);
        let mut state = self.lock();
        let shares = self.shares;
        let State {
            queues,
            ready,
            unreliable,
            events,
            dropped,
            ..
        } = &mut *state;
        let created = !queues.contains_key(&from);
        let queue = queues.entry(from).or_default();
        let fits = match kind {
            Kind::Frame(subject) => {
                let waiting = queue
                    .entries
                    .iter()
                    .position(|e| matches!(e, Entry::Packet { kind: Kind::Frame(s), .. } if *s == subject));
                // A frame the network reordered behind the waiting one is older than it, and the session would drop it
                // after that one anyway: the waiting one stays.
                if let (Some(at), Some(seq)) = (waiting, frame_seq(&packet))
                    && let Entry::Packet { packet: held, .. } = &queue.entries[at]
                    && frame_seq(held).is_some_and(|held| seq.wrapping_sub(held) as i32 <= 0)
                {
                    return true;
                }
                match waiting {
                    Some(at) => {
                        queue.entries.remove(at);
                        queue.frames -= 1;
                        // The acknowledgements on either side of the frame are neighbors now.
                        if queue.merge_acks(at) {
                            *events -= 1;
                        }
                        true
                    }
                    None => queue.frames < QUEUED_SUBJECTS,
                }
            }
            Kind::Event => {
                let merges = packet_ack(&packet).is_some() && queue.entries.back().and_then(Entry::ack).is_some();
                merges || (queue.events < QUEUED_EVENTS_PER_CONNECTION && *events < QUEUED_EVENTS)
            }
            Kind::Unreliable => queue.unreliable < shares.unreliable_per_connection && *unreliable < shares.unreliable,
        };
        if !fits {
            *dropped += 1;
            if created {
                queues.remove(&from);
            }
            return false;
        }
        queue.entries.push_back(Entry::Packet {
            packet,
            len,
            kind,
            repeats: 0,
        });
        match kind {
            Kind::Frame(_) => queue.frames += 1,
            Kind::Event => {
                queue.events += 1;
                *events += 1;
                let last = queue.entries.len() - 1;
                if queue.merge_acks(last) {
                    *events -= 1;
                }
            }
            Kind::Unreliable => {
                queue.unreliable += 1;
                *unreliable += 1;
            }
        }
        if created {
            ready.push_back(from);
        }
        drop(state);
        self.notify.notify_one();
        true
    }

    /// Queues the end of the connection of `from`, after everything it sent; a join of it still waiting leaves the line.
    pub(super) fn push_closed(&self, from: SocketAddr) {
        let mut state = self.lock();
        if state.joining.remove(&from).is_some() && state.line.len() > state.joining.len() + LINE_GAPS {
            let State { line, joining, .. } = &mut *state;
            line.retain(|(from, seq)| joining.get(from).is_some_and(|join| join.seq == *seq));
        }
        let created = !state.queues.contains_key(&from);
        state.queues.entry(from).or_default().entries.push_back(Entry::Closed);
        if created {
            state.ready.push_back(from);
        }
        drop(state);
        self.notify.notify_one();
    }

    /// Puts the hello of a new connection in line; returns its place, which `ahead` reads.
    pub(super) fn push_hello(&self, from: SocketAddr, binding: [u8; BINDING_LEN], bytes: Vec<u8>) -> u64 {
        let mut state = self.lock();
        // What still waits of the address belongs to a connection this end closed before this one opened: handled, it
        // would reach the new session, and its frames would outrank the new ones by `seq`.
        if let Some(stale) = state.queues.remove(&from) {
            state.events -= stale.events;
            state.unreliable -= stale.unreliable;
        }
        let seq = state.next_join;
        state.next_join += 1;
        state.joining.insert(from, Join { seq, binding, bytes });
        state.line.push_back((from, seq));
        let admitted = state.admitted > 0;
        drop(state);
        if admitted {
            self.notify.notify_one();
        }
        seq
    }

    /// How many joins are ahead of the one of `from` at most, or None when it is not waiting: the loop took it, or it
    /// never came.
    pub(super) fn ahead(&self, from: SocketAddr) -> Option<u64> {
        let state = self.lock();
        let seq = state.joining.get(&from)?.seq;
        Some(seq.saturating_sub(state.taken_joins))
    }

    /// Queues a server query; false when the queries' share is full.
    pub(super) fn push_query(&self, from: SocketAddr, nonce: [u8; NONCE_LEN], len: usize) -> bool {
        let mut state = self.lock();
        if state.queries.len() >= self.shares.queries {
            return false;
        }
        state.queries.push_back(Query { from, nonce, len });
        drop(state);
        self.notify.notify_one();
        true
    }

    /// The reader or a sender stopped: once the loop took what is left, `take` says so.
    pub(super) fn close(&self) {
        self.lock().closed = true;
        self.notify.notify_one();
    }

    /// Lets the loop take at most `count` joins from now until it says again.
    pub(super) fn admit(&self, count: usize) {
        let any = {
            let mut state = self.lock();
            state.admitted = count;
            count > 0 && !state.joining.is_empty()
        };
        if any {
            self.notify.notify_one();
        }
    }

    /// Moves the next inputs to `batch`: a query, else an admitted join, else everything one connection has waiting.
    pub(super) fn take(&self, batch: &mut VecDeque<Input>) -> Taken {
        let mut state = self.lock();
        if let Some(Query { from, nonce, len }) = state.queries.pop_front() {
            batch.push_back(Input::Query { from, nonce, len });
            return Taken::Some;
        }
        while state.admitted > 0
            && let Some((from, seq)) = state.line.pop_front()
        {
            state.taken_joins = seq + 1;
            // A join that left the line before its turn costs nothing; its address may wait in line again since.
            if state.joining.get(&from).is_none_or(|join| join.seq != seq) {
                continue;
            }
            let Some(join) = state.joining.remove(&from) else {
                continue;
            };
            state.admitted -= 1;
            batch.push_back(Input::Hello {
                from,
                binding: join.binding,
                bytes: join.bytes,
            });
            return Taken::Some;
        }
        while let Some(from) = state.ready.pop_front() {
            let Some(queue) = state.queues.remove(&from) else {
                continue;
            };
            state.events -= queue.events;
            state.unreliable -= queue.unreliable;
            for entry in queue.entries {
                batch.push_back(match entry {
                    Entry::Packet {
                        packet, len, repeats, ..
                    } => Input::Packet {
                        from,
                        packet,
                        len,
                        repeats,
                    },
                    Entry::Closed => Input::Closed { from },
                });
            }
            return Taken::Some;
        }
        if state.closed { Taken::Closed } else { Taken::Empty }
    }

    /// Resolves once something may have come since the last `take`.
    pub(super) async fn changed(&self) {
        self.notify.notified().await;
    }

    /// The addresses with packets waiting.
    pub(super) fn waiting(&self) -> HashSet<SocketAddr> {
        self.lock().queues.keys().copied().collect()
    }

    /// Packets dropped for a full share since the last call.
    pub(super) fn take_dropped(&self) -> u64 {
        std::mem::take(&mut self.lock().dropped)
    }
}

fn packet_ack(packet: &Inbound) -> Option<u32> {
    match packet {
        Inbound::ClientAck { ack } => Some(*ack),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Frame;

    fn shares() -> Shares {
        Shares {
            unreliable: 4,
            unreliable_per_connection: 2,
            queries: 2,
        }
    }

    fn addr(n: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], n))
    }

    fn sync(seq: u32) -> Inbound {
        Inbound::PlayerSync {
            seq,
            frame: Frame::default(),
        }
    }

    fn ack(ack: u32) -> Inbound {
        Inbound::ClientAck { ack }
    }

    fn shot() -> Inbound {
        Inbound::RequestSpawn
    }

    fn chat(event_id: u32) -> Inbound {
        Inbound::ClientChat {
            event_id,
            text: [0; crate::protocol::CHAT_LEN],
        }
    }

    // Everything the next `take` hands over, as (from, packet, repeats); a close is None.
    fn take(inbox: &Inbox) -> Vec<(SocketAddr, Option<(Inbound, u32)>)> {
        let mut batch = VecDeque::new();
        inbox.take(&mut batch);
        batch
            .into_iter()
            .map(|input| match input {
                Input::Packet {
                    from, packet, repeats, ..
                } => (from, Some((packet, repeats))),
                Input::Closed { from } => (from, None),
                Input::Hello { from, .. } | Input::Query { from, .. } => (from, None),
            })
            .collect()
    }

    #[test]
    fn a_newer_frame_takes_out_the_waiting_one_and_goes_after_what_came_before_it() {
        let inbox = Inbox::new(shares());
        inbox.push(addr(1), sync(1), 10);
        inbox.push(addr(1), chat(1), 10);
        inbox.push(addr(1), sync(2), 10);
        assert_eq!(
            take(&inbox),
            vec![(addr(1), Some((chat(1), 0))), (addr(1), Some((sync(2), 0)))]
        );
    }

    #[test]
    fn a_frame_older_than_the_waiting_one_leaves_it_in_place() {
        let inbox = Inbox::new(shares());
        inbox.push(addr(1), sync(12), 10);
        inbox.push(addr(1), chat(1), 10);
        inbox.push(addr(1), sync(11), 10);
        inbox.push(addr(1), sync(12), 10);
        assert_eq!(
            take(&inbox),
            vec![(addr(1), Some((sync(12), 0))), (addr(1), Some((chat(1), 0)))]
        );
        // Order follows the counter past its wrap.
        inbox.push(addr(1), sync(u32::MAX), 10);
        inbox.push(addr(1), sync(0), 10);
        assert_eq!(take(&inbox), vec![(addr(1), Some((sync(0), 0)))]);
    }

    #[test]
    fn a_new_connection_of_an_address_leaves_behind_what_waited_of_the_closed_one() {
        let inbox = Inbox::new(shares());
        inbox.push(addr(1), sync(100), 10);
        inbox.push(addr(1), chat(5), 10);
        inbox.push_hello(addr(1), [0; BINDING_LEN], vec![1]);
        inbox.push(addr(1), sync(1), 10);
        assert_eq!(take(&inbox), vec![(addr(1), Some((sync(1), 0)))]);
        assert!(inbox.waiting().is_empty());
    }

    #[test]
    fn acknowledgements_in_a_row_merge_into_the_newest_and_count_repeats() {
        let inbox = Inbox::new(shares());
        for a in [3, 4, 4, 4] {
            inbox.push(addr(1), ack(a), 5);
        }
        assert_eq!(take(&inbox), vec![(addr(1), Some((ack(4), 2)))]);
        // An older one past the newest says nothing new.
        inbox.push(addr(1), ack(7), 5);
        inbox.push(addr(1), ack(6), 5);
        assert_eq!(take(&inbox), vec![(addr(1), Some((ack(7), 0)))]);
    }

    #[test]
    fn acknowledgements_around_a_replaced_frame_merge() {
        let inbox = Inbox::new(shares());
        inbox.push(addr(1), ack(1), 5);
        inbox.push(addr(1), sync(1), 10);
        inbox.push(addr(1), ack(2), 5);
        inbox.push(addr(1), sync(2), 10);
        assert_eq!(
            take(&inbox),
            vec![(addr(1), Some((ack(2), 0))), (addr(1), Some((sync(2), 0)))]
        );
    }

    #[test]
    fn the_loop_takes_the_connections_in_turn_a_whole_queue_at_a_time() {
        let inbox = Inbox::new(shares());
        inbox.push(addr(1), chat(1), 10);
        inbox.push(addr(2), chat(1), 10);
        inbox.push(addr(1), chat(2), 10);
        assert_eq!(
            take(&inbox),
            vec![(addr(1), Some((chat(1), 0))), (addr(1), Some((chat(2), 0)))]
        );
        inbox.push(addr(1), chat(3), 10);
        assert_eq!(take(&inbox), vec![(addr(2), Some((chat(1), 0)))]);
        assert_eq!(take(&inbox), vec![(addr(1), Some((chat(3), 0)))]);
        assert!(matches!(inbox.take(&mut VecDeque::new()), Taken::Empty));
    }

    #[test]
    fn unreliable_packets_take_only_their_share_and_never_the_place_of_events() {
        let inbox = Inbox::new(shares());
        assert!(inbox.push(addr(1), shot(), 10));
        assert!(inbox.push(addr(1), shot(), 10));
        assert!(!inbox.push(addr(1), shot(), 10), "over the connection's share");
        assert!(inbox.push(addr(2), shot(), 10));
        assert!(inbox.push(addr(2), shot(), 10));
        assert!(!inbox.push(addr(3), shot(), 10), "over the share of all");
        assert!(inbox.push(addr(1), chat(1), 10));
        assert!(inbox.push(addr(3), ack(1), 5));
        assert!(inbox.push(addr(3), sync(1), 10));
        assert_eq!(inbox.take_dropped(), 2);
        // Taking a queue gives its share back.
        take(&inbox);
        assert!(inbox.push(addr(4), shot(), 10));
    }

    // A `VehicleFrame` of `vehicle_id` with a zero state and no blocks.
    fn vehicle_frame(seq: u32, vehicle_id: u32) -> Inbound {
        const PKT_VEHICLE_FRAME: u8 = 0x3A;
        let mut bytes = vec![PKT_VEHICLE_FRAME];
        bytes.extend(seq.to_le_bytes());
        bytes.extend(vehicle_id.to_le_bytes());
        let state = crate::protocol::VehicleState::CORE_SIZE + crate::protocol::VehicleState::ECHO_SIZE;
        bytes.resize(bytes.len() + state, 0);
        Inbound::decode(&bytes).expect("a vehicle frame")
    }

    #[test]
    fn a_connection_has_a_frame_of_a_bounded_number_of_subjects() {
        let inbox = Inbox::new(shares());
        for vehicle_id in 0..QUEUED_SUBJECTS as u32 {
            assert!(inbox.push(addr(1), vehicle_frame(1, vehicle_id), 10));
        }
        assert!(!inbox.push(addr(1), sync(1), 10));
        assert!(
            inbox.push(addr(1), vehicle_frame(2, 0), 10),
            "a newer frame of a waiting subject"
        );
    }

    #[test]
    fn the_end_comes_after_everything_the_connection_sent_and_takes_its_join_out_of_line() {
        let inbox = Inbox::new(shares());
        inbox.push_hello(addr(2), [0; BINDING_LEN], vec![1]);
        inbox.push(addr(1), chat(1), 10);
        inbox.push_closed(addr(1));
        inbox.push_closed(addr(2));
        assert_eq!(take(&inbox), vec![(addr(1), Some((chat(1), 0))), (addr(1), None)]);
        assert_eq!(take(&inbox), vec![(addr(2), None)]);
        inbox.admit(5);
        assert!(matches!(inbox.take(&mut VecDeque::new()), Taken::Empty));
    }

    #[test]
    fn joins_wait_in_line_until_the_loop_admits_them() {
        let inbox = Inbox::new(shares());
        for n in 1..=3 {
            inbox.push_hello(addr(n), [0; BINDING_LEN], vec![n as u8]);
        }
        assert!(matches!(inbox.take(&mut VecDeque::new()), Taken::Empty));
        assert_eq!(inbox.ahead(addr(3)), Some(2));
        inbox.admit(1);
        let mut batch = VecDeque::new();
        inbox.take(&mut batch);
        assert!(matches!(batch.pop_front(), Some(Input::Hello { from, .. }) if from == addr(1)));
        assert!(matches!(inbox.take(&mut batch), Taken::Empty), "one admitted");
        assert_eq!(inbox.ahead(addr(3)), Some(1));
        assert_eq!(inbox.ahead(addr(1)), None, "taken");
        // A join that left the line takes no admission.
        inbox.push_closed(addr(2));
        inbox.admit(1);
        inbox.take(&mut batch);
        inbox.take(&mut batch);
        assert!(matches!(batch.pop_front(), Some(Input::Hello { from, .. }) if from == addr(3)));
        assert!(matches!(batch.pop_front(), Some(Input::Closed { from }) if from == addr(2)));
    }

    #[test]
    fn a_new_connection_of_an_address_whose_join_left_the_line_waits_for_its_own_turn() {
        let inbox = Inbox::new(shares());
        inbox.push_hello(addr(1), [0; BINDING_LEN], vec![1]);
        inbox.push_hello(addr(2), [0; BINDING_LEN], vec![2]);
        inbox.push_closed(addr(1));
        inbox.push_hello(addr(1), [0; BINDING_LEN], vec![3]);
        inbox.admit(5);
        let mut hellos = Vec::new();
        let mut batch = VecDeque::new();
        while !matches!(inbox.take(&mut batch), Taken::Empty) {}
        for input in batch {
            if let Input::Hello { from, bytes, .. } = input {
                hellos.push((from, bytes));
            }
        }
        assert_eq!(hellos, vec![(addr(2), vec![2]), (addr(1), vec![3])]);
    }

    #[test]
    fn joins_that_come_and_go_while_others_wait_do_not_grow_the_line() {
        let inbox = Inbox::new(shares());
        inbox.push_hello(addr(1), [0; BINDING_LEN], vec![1]);
        for n in 0..1000 {
            inbox.push_hello(addr(2), [0; BINDING_LEN], vec![2]);
            inbox.push_closed(addr(2));
            assert!(inbox.lock().line.len() <= 1 + LINE_GAPS + 1, "after {n}");
        }
        inbox.admit(5);
        let mut batch = VecDeque::new();
        while !matches!(inbox.take(&mut batch), Taken::Empty) {}
        let hellos: Vec<SocketAddr> = batch
            .iter()
            .filter_map(|input| match input {
                Input::Hello { from, .. } => Some(*from),
                _ => None,
            })
            .collect();
        assert_eq!(hellos, vec![addr(1)]);
    }

    #[test]
    fn queries_have_a_share_of_their_own() {
        let inbox = Inbox::new(shares());
        assert!(inbox.push_query(addr(1), [0; NONCE_LEN], 30));
        assert!(inbox.push_query(addr(1), [0; NONCE_LEN], 30));
        assert!(!inbox.push_query(addr(1), [0; NONCE_LEN], 30));
        inbox.close();
        let mut batch = VecDeque::new();
        assert!(matches!(inbox.take(&mut batch), Taken::Some));
        assert!(matches!(inbox.take(&mut batch), Taken::Some));
        assert!(matches!(inbox.take(&mut batch), Taken::Closed));
    }
}
