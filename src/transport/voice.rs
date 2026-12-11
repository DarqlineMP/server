//! The voice relay of the game connection (ADR 0051). A thread of its own takes the voice frames the reader opened,
//! checks them, follows the routes the voice plane gave it and sends one sealed copy to each listener. It never holds
//! up the reader or the server loop: its queue is bounded, and a copy the socket does not take is lost. A speaker's route
//! carries listeners only while it speaks: the first frames of a transmission wait in the relay until the loop picks
//! them (ADR 0051).

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use dlmp_game::{BINDING_LEN, Frame};
use dlmp_voice::wire::{ClientVoice, NEARBY, ServerVoice};
use tokio::sync::{Notify, OwnedSemaphorePermit};

use super::{Counts, Link, SWEEP, Shared, State};
use crate::voice::intake::{Drop, Intake};
use crate::voice::{Peer, Route, RouteChange, Targets};

/// Voice frames the reader handed over and the relay has not taken yet, all connections together.
pub(super) const VOICE_QUEUE: usize = 1024;
/// Voice frames one connection may have waiting: more than the relay's burst, so no speaker takes the whole queue.
pub(super) const VOICE_QUEUED_PER_CONNECTION: usize = 16;
/// How long voice sends nothing after the socket refused a datagram, so the game packets get the room that frees.
const VOICE_YIELD: Duration = Duration::from_millis(100);
/// The frames the relay holds for one speaker until a pass picks its listeners: 320 ms of speech. Past it the oldest is
/// dropped. A speaker holds no room another one needs, so the frames of all are bounded by the connections.
const HELD_PER_SPEAKER: usize = 16;
/// How long a held frame stays worth sending: as long as the frames held for one speaker last.
const HELD_AGE: Duration = Duration::from_millis(20 * HELD_PER_SPEAKER as u64);
/// How long a speaker's frames wait before the relay asks the loop for its listeners again.
const ASK_AGAIN: Duration = SWEEP;

/// One voice frame the reader opened, from the connection at `from` with `binding`.
pub(super) struct VoiceIn {
    pub(super) from: SocketAddr,
    pub(super) binding: [u8; BINDING_LEN],
    pub(super) bytes: Vec<u8>,
    // Its place in the connection's share of the queue, given back once the frame is handled.
    pub(super) _queued: OwnedSemaphorePermit,
}

/// What the relay counted since the last call. Counts only: no payload is ever logged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VoiceStats {
    pub frames_in: u64,
    pub bytes_in: u64,
    /// Copies sent to listeners.
    pub frames_out: u64,
    pub bytes_out: u64,
    /// Frames that are no voice envelope of the profile.
    pub dropped_malformed: u64,
    /// Frames from a player that may not transmit now, or not to that target.
    pub dropped_not_allowed: u64,
    /// Frames into a channel the speaker is not a member of, or that does not exist.
    pub dropped_channel: u64,
    /// Duplicates, late frames, frames that overlap the last one or jump far ahead of it, and frames that waited too
    /// long for the speaker's listeners.
    pub dropped_stale: u64,
    pub dropped_flood: u64,
    /// Frames the reader dropped: the relay's queue, or the connection's share of it, was full.
    pub dropped_queue: u64,
    /// Copies the socket did not take, and copies held back so the game packets keep the socket: for a while after it
    /// refused a datagram, and while its send buffer was half full.
    pub send_failed: u64,
}

#[derive(Default)]
pub(super) struct Counters {
    frames_in: AtomicU64,
    bytes_in: AtomicU64,
    frames_out: AtomicU64,
    bytes_out: AtomicU64,
    dropped_malformed: AtomicU64,
    dropped_not_allowed: AtomicU64,
    dropped_channel: AtomicU64,
    dropped_stale: AtomicU64,
    dropped_flood: AtomicU64,
    pub(super) dropped_queue: AtomicU64,
    send_failed: AtomicU64,
}

fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

fn bump_by(counter: &AtomicU64, n: usize) {
    counter.fetch_add(n as u64, Ordering::Relaxed);
}

/// What the relay's queue brings.
pub(super) enum RelayIn {
    Frame(VoiceIn),
    /// Wakes an idle relay: the loop changed the routes, and frames held for a speaker may have listeners now.
    Routes,
}

/// The relay's part of the listener's state.
#[derive(Default)]
pub(super) struct VoiceShared {
    // The route of every connection that may transmit, by its address, and how many times the loop changed them.
    pub(super) routes: RwLock<HashMap<SocketAddr, Arc<Route>>>,
    pub(super) generation: AtomicU64,
    // The addresses whose route the loop took away since the relay last looked: their streams end.
    pub(super) removed: Mutex<Vec<SocketAddr>>,
    // The (player id, token) of every speaker whose frames the relay took since the loop last asked.
    pub(super) talking: Mutex<HashSet<(u32, u32)>>,
    // The (player id, token) of every speaker whose frames the relay holds for listeners, since the loop last asked.
    pub(super) waiting: Mutex<HashSet<(u32, u32)>>,
    // Rung with each new entry of `waiting`.
    pub(super) asks: Arc<Notify>,
    pub(super) counters: Counters,
    // The relay's traffic on the wire, its copies to each listener among it.
    pub(super) wire: Mutex<Counts>,
}

impl VoiceShared {
    // Whether the voice plane gave the connection of `frame` a route; a frame without one is counted and dropped.
    pub(super) fn admits(&self, frame: &VoiceIn) -> bool {
        let routes = self.routes.read().expect("the voice routes");
        if routes
            .get(&frame.from)
            .is_some_and(|route| route.binding == frame.binding)
        {
            return true;
        }
        let c = &self.counters;
        bump(&c.frames_in);
        c.bytes_in.fetch_add(frame.bytes.len() as u64, Ordering::Relaxed);
        bump(&c.dropped_not_allowed);
        false
    }

    // Applies the plane's changes in order. The removals and the generation change under the table's lock, so whoever
    // reads the changed table reads them with it.
    pub(super) fn apply(&self, changes: Vec<RouteChange>) {
        let mut routes = self.routes.write().expect("the voice routes");
        let mut removed = self.removed.lock().expect("the removed voice routes");
        for change in changes {
            match change {
                RouteChange::Set(addr, route) => {
                    routes.insert(addr, Arc::new(route));
                }
                RouteChange::Remove(peer) => {
                    if routes
                        .get(&peer.addr)
                        .is_some_and(|route| route.binding == peer.binding)
                    {
                        routes.remove(&peer.addr);
                        removed.push(peer.addr);
                    }
                }
            }
        }
        self.generation.fetch_add(1, Ordering::Release);
    }

    pub(super) fn take_stats(&self) -> VoiceStats {
        let c = &self.counters;
        let take = |counter: &AtomicU64| counter.swap(0, Ordering::Relaxed);
        VoiceStats {
            frames_in: take(&c.frames_in),
            bytes_in: take(&c.bytes_in),
            frames_out: take(&c.frames_out),
            bytes_out: take(&c.bytes_out),
            dropped_malformed: take(&c.dropped_malformed),
            dropped_not_allowed: take(&c.dropped_not_allowed),
            dropped_channel: take(&c.dropped_channel),
            dropped_stale: take(&c.dropped_stale),
            dropped_flood: take(&c.dropped_flood),
            dropped_queue: take(&c.dropped_queue),
            send_failed: take(&c.send_failed),
        }
    }
}

/// Runs the relay until the reader is gone or the listener stops.
pub(super) fn run(shared: Arc<Shared>, socket: UdpSocket, inputs: Receiver<RelayIn>) {
    let mut relay = Relay {
        shared,
        socket,
        intakes: HashMap::new(),
        held: HashMap::new(),
        generation: 0,
        refusals: 0,
        quiet_until: Instant::now(),
    };
    while !relay.shared.stop.load(Ordering::Relaxed) {
        let input = inputs.recv_timeout(SWEEP);
        // Every change of the routes meets the held frames before the next frame does, also when its wakeup was lost to
        // a full queue.
        let generation = relay.shared.voice.generation.load(Ordering::Acquire);
        if generation != relay.generation {
            relay.generation = generation;
            relay.end_removed_streams();
            relay.sweep_held();
        }
        match input {
            Ok(RelayIn::Frame(input)) => relay.frame(input),
            Ok(RelayIn::Routes) => {}
            Err(RecvTimeoutError::Timeout) => relay.sweep_held(),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

// Sends `datagrams` in chunks of `chunk`, each only while `may_send` allows it just before; `send` sends the chunk that
// starts at an index and says how many of it the socket took. True when the socket refused a copy, which ends it.
pub(super) fn fan_out<'a>(
    datagrams: &[(&'a [u8], SocketAddr)],
    chunk: usize,
    mut may_send: impl FnMut() -> bool,
    mut send: impl FnMut(usize, &[(&'a [u8], SocketAddr)]) -> usize,
) -> bool {
    for (n, part) in datagrams.chunks(chunk).enumerate() {
        if !may_send() {
            return false;
        }
        if send(n * chunk, part) < part.len() {
            return true;
        }
    }
    false
}

// The frames held for one speaker with the time each came, oldest first, and when the relay last asked the loop for its
// listeners.
struct Held {
    binding: [u8; BINDING_LEN],
    player: (u32, u32),
    frames: VecDeque<(Instant, Vec<u8>)>,
    asked: Option<Instant>,
}

struct Relay {
    shared: Arc<Shared>,
    socket: UdpSocket,
    // The frames of each speaker so far, by its address, for the connection of that binding.
    intakes: HashMap<SocketAddr, ([u8; BINDING_LEN], Intake)>,
    // The frames of speakers whose routes carried no listeners, by address.
    held: HashMap<SocketAddr, Held>,
    // The generation of the routes the held frames last met.
    generation: u64,
    // The socket's refusals last seen, and until when voice yields the socket after the last one.
    refusals: u64,
    quiet_until: Instant,
}

impl Relay {
    fn frame(&mut self, input: VoiceIn) {
        let c = &self.shared.voice.counters;
        bump(&c.frames_in);
        c.bytes_in.fetch_add(input.bytes.len() as u64, Ordering::Relaxed);
        let Some(frame) = ClientVoice::decode(&input.bytes) else {
            bump(&c.dropped_malformed);
            return;
        };
        let (route, generation) = {
            let routes = self.shared.voice.routes.read().expect("the voice routes");
            let generation = self.shared.voice.generation.load(Ordering::Acquire);
            (
                routes.get(&input.from).filter(|r| r.binding == input.binding).cloned(),
                generation,
            )
        };
        // A route taken away and given back since this iteration looked ends its stream before this frame meets it.
        if generation != self.generation {
            self.end_removed_streams();
        }
        let Some(route) = route else {
            bump(&self.shared.voice.counters.dropped_not_allowed);
            return;
        };
        // What waited for the listeners goes first. A frame the speaker may not send there takes no place in the stream.
        if let Some(targets) = &route.targets {
            self.release(input.from, &route, targets);
            if !pick(&self.shared.voice.counters, targets, frame.channel) {
                return;
            }
        }
        let c = &self.shared.voice.counters;
        let now = Instant::now();
        let (binding, intake) = self
            .intakes
            .entry(input.from)
            .or_insert_with(|| (input.binding, Intake::new(now)));
        if *binding != input.binding {
            *binding = input.binding;
            *intake = Intake::new(now);
        }
        match intake.take(now, &frame) {
            Ok(()) => {}
            Err(Drop::Stale | Drop::Overlap | Drop::Jump) => {
                bump(&c.dropped_stale);
                return;
            }
            Err(Drop::Flood) => {
                bump(&c.dropped_flood);
                return;
            }
        }
        match &route.targets {
            Some(targets) => self.forward(&route, targets, &frame),
            None => self.hold(input.from, &route, input.bytes, now),
        }
    }

    // Keeps a frame of a speaker whose route carries no listeners until a pass picks them, and asks the loop for that
    // pass when the speaker starts waiting or has waited a while.
    fn hold(&mut self, from: SocketAddr, route: &Route, bytes: Vec<u8>, now: Instant) {
        let c = &self.shared.voice.counters;
        let player = (route.player_id, route.player_token);
        let held = self.held.entry(from).or_insert_with(|| Held {
            binding: route.binding,
            player,
            frames: VecDeque::new(),
            asked: None,
        });
        if held.binding != route.binding {
            // Another connection at the address: what the old one left is nobody's.
            bump_by(&c.dropped_not_allowed, held.frames.len());
            *held = Held {
                binding: route.binding,
                player,
                frames: VecDeque::new(),
                asked: None,
            };
        }
        if held.frames.len() >= HELD_PER_SPEAKER {
            held.frames.pop_front();
            bump(&c.dropped_stale);
        }
        held.frames.push_back((now, bytes));
        if held
            .asked
            .is_none_or(|at| now.saturating_duration_since(at) >= ASK_AGAIN)
        {
            held.asked = Some(now);
            ask_for(&self.shared.voice, player);
        }
    }

    // Sends the frames held for the speaker at `from` now that its route carries listeners, oldest first; one that
    // waited too long is dropped.
    fn release(&mut self, from: SocketAddr, route: &Route, targets: &Targets) {
        let Some(held) = self.held.remove(&from) else {
            return;
        };
        if held.binding != route.binding {
            bump_by(&self.shared.voice.counters.dropped_not_allowed, held.frames.len());
            return;
        }
        let now = Instant::now();
        for (at, bytes) in &held.frames {
            if now.saturating_duration_since(*at) > HELD_AGE {
                bump(&self.shared.voice.counters.dropped_stale);
                continue;
            }
            if let Some(frame) = ClientVoice::decode(bytes)
                && pick(&self.shared.voice.counters, targets, frame.channel)
            {
                self.forward(route, targets, &frame);
            }
        }
    }

    // A speaker whose route the loop took away starts a new stream if it comes back, and the frames held for it are
    // dropped, also when the route came back before the relay looked. Only the removed routes are read, so the streams of
    // every player who ever spoke cost nothing while nobody does.
    fn end_removed_streams(&mut self) {
        let removed = std::mem::take(&mut *self.shared.voice.removed.lock().expect("the removed voice routes"));
        for addr in removed {
            self.intakes.remove(&addr);
            if let Some(held) = self.held.remove(&addr) {
                bump_by(&self.shared.voice.counters.dropped_not_allowed, held.frames.len());
            }
        }
    }

    // The routes changed, or a while passed: the frames of a speaker that got listeners leave, those of one that may no
    // longer transmit and those that waited too long are dropped, and a speaker still without listeners asks again
    // after a while.
    fn sweep_held(&mut self) {
        if self.held.is_empty() {
            return;
        }
        let now = Instant::now();
        let shared = self.shared.clone();
        let c = &shared.voice.counters;
        let addrs: Vec<SocketAddr> = self.held.keys().copied().collect();
        for addr in addrs {
            // Read just before its frames leave, so a change the loop made while others left reaches them.
            let route = {
                let binding = self.held[&addr].binding;
                let table = shared.voice.routes.read().expect("the voice routes");
                table.get(&addr).filter(|r| r.binding == binding).cloned()
            };
            match route.as_deref() {
                None => {
                    let held = self.held.remove(&addr).expect("held");
                    bump_by(&c.dropped_not_allowed, held.frames.len());
                }
                Some(
                    route @ Route {
                        targets: Some(targets), ..
                    },
                ) => self.release(addr, route, targets),
                Some(Route { targets: None, .. }) => {
                    let held = self.held.get_mut(&addr).expect("held");
                    while held
                        .frames
                        .front()
                        .is_some_and(|(at, _)| now.saturating_duration_since(*at) > HELD_AGE)
                    {
                        held.frames.pop_front();
                        bump(&c.dropped_stale);
                    }
                    if held.frames.is_empty() {
                        self.held.remove(&addr);
                    } else if held
                        .asked
                        .is_none_or(|at| now.saturating_duration_since(at) >= ASK_AGAIN)
                    {
                        held.asked = Some(now);
                        ask_for(&shared.voice, held.player);
                    }
                }
            }
        }
    }

    // One copy of `frame` to each listener its target names, under the speaker's identity. The caller checked the target
    // (`pick`).
    fn forward(&mut self, route: &Route, targets: &Targets, frame: &ClientVoice<'_>) {
        let (in_channel, nearby) = listeners(targets, frame.channel).expect("a target picked");
        self.shared
            .voice
            .talking
            .lock()
            .expect("the voice talking set")
            .insert((route.player_id, route.player_token));

        // The speaker's identity is the server's word: the sender has no field for it.
        let envelope = |channel| {
            ServerVoice {
                player_id: route.player_id,
                player_token: route.player_token,
                sequence: frame.sequence,
                timestamp: frame.timestamp,
                flags: frame.flags,
                channel,
                distance: targets.distance,
                opus: frame.opus,
            }
            .encode()
        };
        // The listeners are picked under the table's lock and sealed for after it, so the reader and the loop's sends
        // never wait for a fan-out.
        let mut links: Vec<(Arc<Link>, SocketAddr, usize)> = Vec::new();
        let groups = [(in_channel, frame.channel), (nearby, NEARBY)];
        {
            let table = self.shared.table.lock().expect("the game connection table");
            for (group, (listeners, _)) in groups.iter().enumerate() {
                for peer in *listeners {
                    // Only the connection the route names: a later one from the same address has another binding.
                    let Some(listener) = table.connections.get(&peer.addr) else {
                        continue;
                    };
                    if listener.binding != peer.binding || !matches!(listener.state, State::Answered(_) | State::Open) {
                        continue;
                    }
                    links.push((listener.link.clone(), peer.addr, group));
                }
            }
        }
        if links.is_empty() {
            return;
        }
        let envelopes = groups.map(|(listeners, channel)| (!listeners.is_empty()).then(|| envelope(channel)));
        let out: Vec<(Vec<u8>, SocketAddr)> = links
            .iter()
            .filter_map(|(link, addr, group)| {
                let bytes = envelopes[*group].as_ref()?;
                Some((link.sealer.seal(Frame::Voice, bytes)?, *addr))
            })
            .collect();
        self.send(&out);
    }

    // Game packets come first on the way out. Copies leave in chunks, each only while the send buffer is under half
    // full (where that can be measured) and the socket refused nothing: after a refusal of a game packet or a copy,
    // voice sends nothing for `VOICE_YIELD`.
    fn send(&mut self, out: &[(Vec<u8>, SocketAddr)]) {
        if out.is_empty() {
            return;
        }
        let c = &self.shared.voice.counters;
        // Elsewhere than Linux each copy is a send of its own, and a game packet refused meanwhile is seen before the
        // next one.
        const CHUNK: usize = if cfg!(target_os = "linux") { 64 } else { 1 };
        let datagrams: Vec<(&[u8], SocketAddr)> = out.iter().map(|(bytes, to)| (bytes.as_slice(), *to)).collect();
        let mut left = vec![false; out.len()];
        let (shared, socket) = (&self.shared, &self.socket);
        let (seen, quiet_until) = (&mut self.refusals, &mut self.quiet_until);
        let refused = fan_out(
            &datagrams,
            CHUNK,
            || {
                // A game packet refused since the last chunk waits for the room the next one would take.
                let now = Instant::now();
                let refusals = shared.refusals.load(Ordering::Relaxed);
                if refusals != *seen {
                    *seen = refusals;
                    *quiet_until = now + VOICE_YIELD;
                }
                now >= *quiet_until && !crate::udp_io::send_buffer_half_full(socket)
            },
            |at, chunk| {
                let mut taken = 0;
                crate::udp_io::send_all(socket, chunk, |i| {
                    left[at + i] = true;
                    taken += 1;
                });
                taken
            },
        );
        if refused {
            self.quiet_until = Instant::now() + VOICE_YIELD;
        }
        let (mut bytes, mut datagrams) = (0u64, 0u64);
        let mut wire = self.shared.voice.wire.lock().expect("the relay's counts");
        for ((sealed, to), left) in out.iter().zip(left) {
            if !left {
                bump(&c.send_failed);
                continue;
            }
            bytes += sealed.len() as u64;
            datagrams += 1;
            // A listener's voice counts in its own traffic, next to its game packets.
            let peer = wire.by_peer.entry(*to).or_default();
            peer.bytes += sealed.len() as u64;
            peer.datagrams += 1;
        }
        wire.out_bytes += bytes;
        wire.out_datagrams += datagrams;
        drop(wire);
        c.frames_out.fetch_add(datagrams, Ordering::Relaxed);
        c.bytes_out.fetch_add(bytes, Ordering::Relaxed);
    }
}

// Asks the loop for the listeners of `player`, whose frames the relay holds.
fn ask_for(voice: &VoiceShared, player: (u32, u32)) {
    voice.waiting.lock().expect("the voice waiting set").insert(player);
    voice.asks.notify_one();
}

// Listeners who hear a frame to `channel` in that channel, and listeners who hear it as a voice nearby. Err(true) when
// the speaker may not speak there, Err(false) when it is in no such channel.
fn listeners(targets: &Targets, channel: u32) -> Result<(&[Peer], &[Peer]), bool> {
    if channel == NEARBY {
        return match &targets.nearby {
            Some(nearby) => Ok((&[], nearby)),
            None => Err(true),
        };
    }
    match targets.channels.iter().find(|(id, _)| *id == channel) {
        Some((_, Some(target))) => Ok((&target.members, &target.nearby)),
        Some((_, None)) => Err(true),
        None => Err(false),
    }
}

// Whether the speaker may send a frame to `channel`; a frame it may not send is counted.
fn pick(c: &Counters, targets: &Targets, channel: u32) -> bool {
    match listeners(targets, channel) {
        Ok(_) => true,
        Err(true) => {
            bump(&c.dropped_not_allowed);
            false
        }
        Err(false) => {
            bump(&c.dropped_channel);
            false
        }
    }
}
