//! The voice relay of the game connection (ADR 0067). A thread of its own takes the voice frames the reader opened,
//! checks them, follows the routes of the last voice pass and sends one sealed copy to each listener. It never holds up
//! the reader or the server loop: its queue is bounded, and a copy the socket does not take is lost.

use std::collections::{HashMap, HashSet};
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use dlmp_game::{BINDING_LEN, Frame, Sealer};
use dlmp_voice::wire::{ClientVoice, NEARBY, ServerVoice};
use tokio::sync::OwnedSemaphorePermit;

use super::{SWEEP, Shared, State};
use crate::voice::intake::{Drop, Intake};
use crate::voice::{Peer, Routes};

/// Voice frames the reader handed over and the relay has not taken yet, all connections together.
pub(super) const VOICE_QUEUE: usize = 1024;
/// Voice frames one connection may have waiting: more than the relay's burst, so no speaker takes the whole queue.
pub(super) const VOICE_QUEUED_PER_CONNECTION: usize = 16;
/// How long voice sends nothing after the socket refused a datagram, so the game packets get the room that frees.
const VOICE_YIELD: Duration = Duration::from_millis(100);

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
    /// Duplicates, late frames, and frames that overlap the last one or jump far ahead of it.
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

/// The relay's part of the listener's state.
#[derive(Default)]
pub(super) struct VoiceShared {
    pub(super) routes: RwLock<Arc<Routes>>,
    // The (player id, token) of every speaker whose frames the relay took since the loop last asked.
    pub(super) talking: Mutex<HashSet<(u32, u32)>>,
    pub(super) counters: Counters,
}

impl VoiceShared {
    // Whether the last voice pass gave the connection of `frame` a route; a frame without one is counted and dropped.
    pub(super) fn admits(&self, frame: &VoiceIn) -> bool {
        let routes = self.routes.read().expect("the voice routes");
        if routes
            .speakers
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
pub(super) fn run(shared: Arc<Shared>, socket: UdpSocket, inputs: Receiver<VoiceIn>) {
    let mut relay = Relay {
        shared,
        socket,
        routes: Arc::default(),
        intakes: HashMap::new(),
        refusals: 0,
        quiet_until: Instant::now(),
    };
    while !relay.shared.stop.load(Ordering::Relaxed) {
        match inputs.recv_timeout(SWEEP) {
            Ok(input) => relay.frame(&input),
            Err(RecvTimeoutError::Timeout) => {}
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

struct Relay {
    shared: Arc<Shared>,
    socket: UdpSocket,
    // The routes the intakes were last pruned against.
    routes: Arc<Routes>,
    // The frames of each speaker so far, by its address, for the connection of that binding.
    intakes: HashMap<SocketAddr, ([u8; BINDING_LEN], Intake)>,
    // The socket's refusals last seen, and until when voice yields the socket after the last one.
    refusals: u64,
    quiet_until: Instant,
}

impl Relay {
    fn frame(&mut self, input: &VoiceIn) {
        let c = &self.shared.voice.counters;
        bump(&c.frames_in);
        c.bytes_in.fetch_add(input.bytes.len() as u64, Ordering::Relaxed);
        let Some(frame) = ClientVoice::decode(&input.bytes) else {
            bump(&c.dropped_malformed);
            return;
        };
        let routes = self.shared.voice.routes.read().expect("the voice routes").clone();
        if !Arc::ptr_eq(&routes, &self.routes) {
            // A speaker the new routes no longer name starts a new stream if it comes back.
            self.intakes
                .retain(|addr, (binding, _)| routes.speakers.get(addr).is_some_and(|r| r.binding == *binding));
            self.routes = routes.clone();
        }
        let Some(route) = routes.speakers.get(&input.from).filter(|r| r.binding == input.binding) else {
            bump(&c.dropped_not_allowed);
            return;
        };
        // Listeners who hear the frame in its channel, and listeners who hear it as a voice nearby.
        let (in_channel, nearby): (&[Peer], &[Peer]) = if frame.channel == NEARBY {
            match &route.nearby {
                Some(nearby) => (&[], nearby),
                None => {
                    bump(&c.dropped_not_allowed);
                    return;
                }
            }
        } else {
            match route.channels.iter().find(|(id, _)| *id == frame.channel) {
                Some((_, Some(target))) => (&target.members, &target.nearby),
                Some((_, None)) => {
                    bump(&c.dropped_not_allowed);
                    return;
                }
                None => {
                    bump(&c.dropped_channel);
                    return;
                }
            }
        };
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
                distance: route.distance,
                opus: frame.opus,
            }
            .encode()
        };
        // The listeners are picked under the table's lock and sealed for after it, so the reader and the loop's sends
        // never wait for a fan-out.
        let mut sealers: Vec<(Arc<Sealer>, SocketAddr, usize)> = Vec::new();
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
                    sealers.push((listener.sealer.clone(), peer.addr, group));
                }
            }
        }
        if sealers.is_empty() {
            return;
        }
        let envelopes = groups.map(|(listeners, channel)| (!listeners.is_empty()).then(|| envelope(channel)));
        let out: Vec<(Vec<u8>, SocketAddr)> = sealers
            .iter()
            .filter_map(|(sealer, addr, group)| {
                let bytes = envelopes[*group].as_ref()?;
                Some((sealer.seal(Frame::Voice, bytes)?, *addr))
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
                now >= *quiet_until && !crate::udp_send::send_buffer_half_full(socket)
            },
            |at, chunk| {
                let mut taken = 0;
                crate::udp_send::send_all(socket, chunk, |i| {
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
        let mut table = self.shared.table.lock().expect("the game connection table");
        for ((sealed, to), left) in out.iter().zip(left) {
            if !left {
                bump(&c.send_failed);
                continue;
            }
            bytes += sealed.len() as u64;
            datagrams += 1;
            // A listener's voice counts in its own traffic, next to its game packets.
            let peer = table.out_by_peer.entry(*to).or_default();
            peer.0 += sealed.len() as u64;
            peer.1 += 1;
        }
        table.wire.out_bytes += bytes;
        table.wire.out_datagrams += datagrams;
        drop(table);
        c.frames_out.fetch_add(datagrams, Ordering::Relaxed);
        c.bytes_out.fetch_add(bytes, Ordering::Relaxed);
    }
}
