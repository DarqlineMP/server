//! The senders of the game port (ADR 0112): threads that seal the loop's datagrams for their connections and send them,
//! so the loop never waits for encryption or the socket. Each connection belongs to one sender, picked by its address,
//! and its datagrams leave in the order the loop handed them over. A sender knows a connection from the loop's answer to
//! its hello until the loop closes it or releases its address; only those steps take the connection table's lock.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dlmp_game::{CloseCode, Frame, batch};

use super::{Counts, Link, SEALED_OVERHEAD, Shared, State, Stopped, close};
use crate::perf::Histogram;
use crate::session::Carriage;

/// Frames leave this part of the socket's send buffer to the reliable packets: a quarter.
const FRAME_RESERVE: usize = 4;
/// How long the game packets of one send may wait in all for room in the socket's send buffer: longer than the link
/// takes to free a datagram's room, short against a step.
const GAME_SEND_WAIT: Duration = Duration::from_millis(5);
/// The datagrams a sender seals from the hand-offs waiting for it before it sends them together.
const GATHER: usize = 256;

/// One datagram of the loop for some of its recipients, all of one sender.
pub(super) struct Plain {
    pub(super) bytes: Arc<Vec<u8>>,
    pub(super) to: Vec<SocketAddr>,
    pub(super) carriage: Carriage,
    /// Whether it counts for its connections: all but a close without a reason.
    pub(super) counted: bool,
}

/// What the loop asks of a sender, in the order it asks.
pub(super) enum Job {
    /// The datagrams of one hand-off, at once; frames among them go alone.
    Send { datagrams: Vec<Plain>, handed: Instant },
    /// The frames since the last flush, then the flush (ADR 0112).
    Flush { frames: Vec<Plain>, handed: Instant },
    /// The loop handled the `Closed` of this address: it may take a new connection once its close lingered.
    Release(SocketAddr),
    /// Closes every connection of the sender the loop heard of with `shutdown`, then answers.
    Shutdown(std::sync::mpsc::Sender<()>),
    /// Answers once everything handed before it left.
    #[cfg(test)]
    Settled(std::sync::mpsc::Sender<()>),
}

/// A sender's part of the listener's state.
#[derive(Default)]
pub(super) struct SenderShared {
    pub(super) counts: Mutex<Counts>,
    /// Nanoseconds spent on jobs since the sender started: how busy it is.
    pub(super) busy: AtomicU64,
    /// Frames wait for the sender's next flush.
    pub(super) waiting: AtomicBool,
    /// A flush waits for the sender: the loop hands it no other until the sender starts on this one.
    pub(super) flush_queued: AtomicBool,
    /// From each hand-off to its datagrams leaving, in microseconds, since the last report.
    pub(super) lag: Mutex<Histogram>,
}

/// The sender of the connection at `addr`, of `senders`: any spread will do, as long as an address keeps its sender.
pub(super) fn sender_of(addr: SocketAddr, senders: usize) -> usize {
    if senders <= 1 {
        return 0;
    }
    let ip = match addr.ip() {
        IpAddr::V4(ip) => u64::from(ip.to_bits()),
        IpAddr::V6(ip) => {
            let bits = ip.to_bits();
            (bits >> 64) as u64 ^ bits as u64
        }
    };
    let key = (ip << 16 | u64::from(addr.port())).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (key >> 32) as usize % senders
}

// The frames of one connection, oldest first, each with its subject (`Carriage::Frame`).
type FrameQueue = Vec<(u64, Arc<Vec<u8>>)>;

// A sealed datagram for `to`. `carried`: the game packets and their bytes it carries, None for one that does not count
// for its connection (a close without a reason).
struct Out {
    bytes: Vec<u8>,
    to: SocketAddr,
    carried: Option<(u64, usize)>,
    frames: bool,
}

impl Out {
    fn of(bytes: Vec<u8>, to: SocketAddr, plain: &Plain) -> Out {
        Out {
            bytes,
            to,
            carried: plain.counted.then_some((1, plain.bytes.len())),
            frames: false,
        }
    }
}

pub(super) struct Sender {
    index: usize,
    shared: Arc<Shared>,
    socket: UdpSocket,
    jobs: Receiver<Job>,
    // The connections of this sender the loop answered, until it closes them or releases their address.
    links: HashMap<SocketAddr, Arc<Link>>,
    // The frames of each connection that did not fit its datagram at the last flush.
    waiting: Vec<(SocketAddr, FrameQueue)>,
    // A job taken while gathering hand-offs, to run next.
    next: Option<Job>,
}

impl Sender {
    pub(super) fn new(index: usize, shared: Arc<Shared>, socket: UdpSocket, jobs: Receiver<Job>) -> Sender {
        Sender {
            index,
            shared,
            socket,
            jobs,
            links: HashMap::new(),
            waiting: Vec::new(),
            next: None,
        }
    }

    /// Runs the jobs until the hub is gone and every job it left is done.
    pub(super) fn run(mut self) {
        let _stopped = Stopped(self.shared.clone());
        loop {
            let job = match self.next.take() {
                Some(job) => job,
                None => match self.jobs.recv() {
                    Ok(job) => job,
                    Err(_) => return,
                },
            };
            let started = Instant::now();
            match job {
                Job::Send { datagrams, handed } => self.send_handed(datagrams, handed),
                Job::Flush { frames, handed } => {
                    self.me().flush_queued.store(false, Ordering::Relaxed);
                    let (out, unsent) = self.seal_frames(&frames);
                    self.send(&out);
                    self.shared.frames_unsent.fetch_sub(unsent, Ordering::Relaxed);
                    self.record_lag(&[handed]);
                }
                Job::Release(addr) => self.release(addr),
                Job::Shutdown(done) => {
                    let out = self.close_all();
                    self.send(&out);
                    let _ = done.send(());
                }
                #[cfg(test)]
                Job::Settled(done) => {
                    let _ = done.send(());
                }
            }
            let took = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
            self.me().busy.fetch_add(took, Ordering::Relaxed);
        }
    }

    fn me(&self) -> &SenderShared {
        &self.shared.senders[self.index]
    }

    // Seals the datagrams of a hand-off and of those right behind it, up to `GATHER`, and sends them together.
    fn send_handed(&mut self, datagrams: Vec<Plain>, handed: Instant) {
        let mut out = Vec::new();
        let mut handoffs = vec![handed];
        self.seal(datagrams, &mut out);
        while out.len() < GATHER {
            match self.jobs.try_recv() {
                Ok(Job::Send { datagrams, handed }) => {
                    self.seal(datagrams, &mut out);
                    handoffs.push(handed);
                }
                Ok(other) => {
                    self.next = Some(other);
                    break;
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        self.send(&out);
        self.record_lag(&handoffs);
    }

    // Seals `datagrams` in order. A game packet goes only to a connection the loop answered that is not closing: its
    // connection is gone, or the packet raced its hello. A hello's answer and a close change the connection's state
    // under the table's lock.
    fn seal(&mut self, datagrams: Vec<Plain>, out: &mut Vec<Out>) {
        let mut dropped = 0;
        for plain in datagrams {
            for &to in &plain.to {
                match plain.carriage {
                    Carriage::Datagram | Carriage::Frame { .. } => {
                        let Some(link) = self.links.get(&to).filter(|link| link.is_open()) else {
                            continue;
                        };
                        match link.sealer.seal(Frame::Packet, &plain.bytes) {
                            Some(sealed) => out.push(Out::of(sealed, to, &plain)),
                            None => dropped += 1,
                        }
                    }
                    Carriage::Hello => {
                        let mut table = self.shared.table.lock().expect("the game connection table");
                        let Some(connection) = table.connections.get_mut(&to) else {
                            continue;
                        };
                        if connection.state != State::Asked {
                            continue;
                        }
                        if let Some(sealed) = connection.link.sealer.seal(Frame::Hello, &plain.bytes) {
                            out.push(Out::of(sealed, to, &plain));
                        }
                        connection.answer(plain.bytes.to_vec(), Instant::now());
                        self.links.insert(to, connection.link.clone());
                    }
                    Carriage::Close(code) => {
                        // Once the connection is closing, the reader answers its datagrams with the close at once: what
                        // was sealed for it before leaves first.
                        if out.iter().any(|o| o.to == to) {
                            self.send(out);
                            out.clear();
                        }
                        let sealed = {
                            let mut table = self.shared.table.lock().expect("the game connection table");
                            table
                                .connections
                                .get_mut(&to)
                                .and_then(|connection| close(connection, code, &plain.bytes, Instant::now()))
                        };
                        self.forget(to);
                        out.extend(sealed.map(|sealed| Out::of(sealed, to, &plain)));
                    }
                }
            }
        }
        if dropped > 0 {
            self.shared.dropped.fetch_add(dropped, Ordering::Relaxed);
        }
    }

    // Seals one datagram of frames for each connection, connections in the order their first frame came: its waiting
    // frames first, then `frames`, as many as fit; the rest wait, and a newer frame of a subject takes the place of its
    // waiting one. The datagrams go only while the socket's send buffer has room past its reserve, this sender's share
    // of it; the frames of the others are shed. Where the buffer cannot be measured, every datagram goes. Also returns
    // the room the datagrams took, added to `frames_unsent` until they are sent.
    fn seal_frames(&mut self, frames: &[Plain]) -> (Vec<Out>, usize) {
        let mut queues = std::mem::take(&mut self.waiting);
        let mut at: HashMap<SocketAddr, usize> = queues.iter().enumerate().map(|(i, (to, _))| (*to, i)).collect();
        for frame in frames {
            let Carriage::Frame { subject } = frame.carriage else {
                continue;
            };
            for &to in &frame.to {
                let i = *at.entry(to).or_insert_with(|| {
                    queues.push((to, Vec::new()));
                    queues.len() - 1
                });
                let queue = &mut queues[i].1;
                match queue.iter_mut().find(|(waiting, _)| *waiting == subject) {
                    Some(newest) => newest.1 = frame.bytes.clone(),
                    None => queue.push((subject, frame.bytes.clone())),
                }
            }
        }
        // The senders share the room: each takes no more than its part of what is free now, less what the others took
        // and have not sent yet, so together they never fill the reserve, whichever measures first.
        let senders = self.shared.senders.len();
        let unsent = self.shared.frames_unsent.load(Ordering::Relaxed);
        let measured = crate::udp_io::send_queue(&self.socket)
            .map(|(queued, size)| (size - size / FRAME_RESERVE).saturating_sub(queued + unsent) / senders);
        let mut room = measured;
        let mut out = Vec::new();
        let (mut shed, mut dropped) = (0u64, 0u64);
        for (to, mut queue) in queues {
            let Some(link) = self.links.get(&to).filter(|link| link.is_open()) else {
                continue;
            };
            let packets: Vec<&[u8]> = queue.iter().map(|(_, bytes)| bytes.as_slice()).collect();
            let Some(batch) = batch(&packets) else {
                continue;
            };
            let rest = queue.split_off(batch.packets);
            if !rest.is_empty() {
                self.waiting.push((to, rest));
            }
            let packets = batch.packets as u64;
            if let Some(left) = room.as_mut() {
                let cost = crate::udp_io::datagram_cost(batch.payload.len() + SEALED_OVERHEAD);
                if *left < cost {
                    shed += packets;
                    continue;
                }
                *left -= cost;
            }
            match link.sealer.seal(batch.frame, &batch.payload) {
                Some(sealed) => out.push(Out {
                    bytes: sealed,
                    to,
                    carried: Some((packets, batch.payload.len())),
                    frames: true,
                }),
                None => dropped += packets,
            }
        }
        self.note_waiting();
        if shed > 0 {
            self.shared.shed.fetch_add(shed, Ordering::Relaxed);
        }
        if dropped > 0 {
            self.shared.dropped.fetch_add(dropped, Ordering::Relaxed);
        }
        let taken = measured.zip(room).map_or(0, |(measured, left)| measured - left);
        self.shared.frames_unsent.fetch_add(taken, Ordering::Relaxed);
        (out, taken)
    }

    // Lets the address of a connection whose `Closed` the loop handled take a new connection once its close lingered.
    // Everything the loop sent for the old session went before, so none of it reaches a new connection.
    fn release(&mut self, addr: SocketAddr) {
        self.forget(addr);
        let mut table = self.shared.table.lock().expect("the game connection table");
        if let Some(connection) = table.connections.get_mut(&addr)
            && let State::Closing { released, .. } = &mut connection.state
        {
            *released = true;
        }
    }

    // Closes every connection of this sender the loop heard of with `shutdown`.
    fn close_all(&mut self) -> Vec<Out> {
        let (index, senders) = (self.index, self.shared.senders.len());
        let now = Instant::now();
        let out: Vec<Out> = {
            let mut table = self.shared.table.lock().expect("the game connection table");
            table
                .connections
                .iter_mut()
                .filter(|(to, connection)| sender_of(**to, senders) == index && connection.heard())
                .filter_map(|(&to, connection)| {
                    Some(Out {
                        bytes: close(connection, CloseCode::Shutdown, &[], now)?,
                        to,
                        carried: None,
                        frames: false,
                    })
                })
                .collect()
        };
        self.links.clear();
        self.waiting.clear();
        self.note_waiting();
        out
    }

    // Forgets the connection at `to` and drops the frames waiting for it: its address may take a new connection.
    fn forget(&mut self, to: SocketAddr) {
        self.links.remove(&to);
        let before = self.waiting.len();
        self.waiting.retain(|(waiting, _)| *waiting != to);
        if self.waiting.len() != before {
            self.note_waiting();
        }
    }

    fn note_waiting(&self) {
        self.me().waiting.store(!self.waiting.is_empty(), Ordering::Relaxed);
    }

    fn record_lag(&self, handoffs: &[Instant]) {
        let now = Instant::now();
        let mut lag = self.me().lag.lock().expect("the senders' lag");
        for handed in handoffs {
            let took = now.saturating_duration_since(*handed);
            lag.record(u64::try_from(took.as_micros()).unwrap_or(u64::MAX));
        }
    }

    // Sends `out` and counts what left; a datagram the socket refused, after the wait, counts as dropped.
    fn send(&self, out: &[Out]) {
        if out.is_empty() {
            return;
        }
        let datagrams: Vec<(&[u8], SocketAddr)> = out.iter().map(|o| (o.bytes.as_slice(), o.to)).collect();
        let mut left = vec![false; out.len()];
        // A refusal stops voice at once, so the room that frees while a game packet waits is the game packets'.
        crate::udp_io::send_all_waiting(
            &self.socket,
            &datagrams,
            GAME_SEND_WAIT,
            || {
                self.shared.refusals.fetch_add(1, Ordering::Relaxed);
            },
            |i| left[i] = true,
        );
        let mut dropped = 0;
        let mut counts = self.me().counts.lock().expect("the sender's counts");
        for (o, left) in out.iter().zip(left) {
            if !left {
                dropped += o.carried.map_or(1, |(packets, _)| packets);
                continue;
            }
            counts.out_bytes += o.bytes.len() as u64;
            counts.out_datagrams += 1;
            if let Some((packets, bytes)) = o.carried {
                let peer = counts.by_peer.entry(o.to).or_default();
                peer.bytes += o.bytes.len() as u64;
                peer.datagrams += 1;
                peer.frame_datagrams += u64::from(o.frames);
                peer.packets += packets;
                peer.packet_bytes += bytes as u64;
            }
        }
        drop(counts);
        if dropped > 0 {
            self.shared.dropped.fetch_add(dropped, Ordering::Relaxed);
        }
    }
}
