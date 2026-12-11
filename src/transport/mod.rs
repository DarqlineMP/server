//! The I/O of the game connection (ADR 0066) on the game's UDP port. A thread of its own reads the socket: it answers
//! handshakes, opens and decodes the datagrams of established connections and hands the server loop their hellos, their
//! game packets and their ends through the loop's inbox (`inbox`). The loop hands its datagrams to the senders
//! (`sender`, ADR 0112), threads that seal and send them, each for its share of the connections. Voice frames go to the
//! relay (`voice`) instead, through a queue of their own. A server query on the same port goes to the loop once it is
//! well formed and within its limits.

mod inbox;
mod sender;

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dlmp_game::{
    BINDING_LEN, CloseCode, Frame, MAX_UDP_PAYLOAD, Opener, RESEND, Request, Responder, Sealer, close_payload,
    parse_close,
};
use tokio::sync::Semaphore;
use tracing::warn;

use crate::handshake::IpBudget;
use crate::identity::Identity;
use crate::perf::Histogram;
use crate::protocol::{
    Inbound, NONCE_LEN, Outbound, PROTOCOL_VERSION, QUERY_MAGIC, QUERY_PACKET_ID, read_query_request,
};
use crate::query::QueryLimit;
use crate::rate_limit::Shares;
use crate::session::{Carriage, Datagram};
use crate::tcp::peer_key;
use crate::voice::RouteChange;

use inbox::{Inbox, Taken};
use sender::{Job, Plain, SenderShared, sender_of};

mod voice;
pub use voice::VoiceStats;
use voice::{RelayIn, VOICE_QUEUE, VOICE_QUEUED_PER_CONNECTION, VoiceIn, VoiceShared};

/// Unreliable game packets other than frames, of all connections, that may wait in the loop's inbox; past it such a
/// packet is dropped.
const QUEUED_DATAGRAMS: usize = 4096;
/// Unreliable game packets other than frames one connection may have waiting; past it they are dropped, so no
/// connection takes the inbox from the others.
const QUEUED_PER_CONNECTION: usize = 64;
/// Server queries that may wait in the loop's inbox together; past it a query is dropped, so queries never take the
/// room of the game traffic.
const QUEUED_QUERIES: usize = 64;
/// What sealing adds to a game packet: the packet number, the frame byte and the tag.
const SEALED_OVERHEAD: usize = 25;
/// How often the reader looks for connections past their time when the socket is quiet.
const SWEEP: Duration = Duration::from_millis(100);
/// The most senders a server runs, however many cores it may use.
const MAX_SENDERS: usize = 4;
/// The hand-offs a sender may have waiting; past them the loop waits for the sender, so a sender that cannot keep up
/// slows the loop down instead of holding ever more datagrams.
const QUEUED_HANDOFFS: usize = 4096;
/// How long `Hub::shutdown` waits in all for the senders to send the closes.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);
/// Handshakes one IPv4 address or IPv6 /64 may make the server do at once, before `Limits::handshakes_per_sec`. Each
/// costs two key agreements and a signature.
const HANDSHAKE_BURST: f32 = 10.0;
/// Cookie requests the server answers per second, all addresses together. An answer is no larger than its request and
/// one address gets only its share, so the total bounds the reader's work, not what reaches any one address. A request
/// comes before the address is proven: a flood from spoofed addresses spreads over every share and crowds out honest
/// requests in all of them. That flood is a volumetric attack, which only filtering in front of the host stops.
const COOKIES_PER_SEC: f32 = 5000.0;
/// The shares of the addresses in the cookie answers, and each one's (burst, refill per second): a client asks again
/// every `dlmp_game::RESEND` until it gets one.
const COOKIE_SHARES: usize = 1024;
const COOKIE_SHARE: (f32, f32) = (16.0, 4.0);

/// The listener's limits. Fixed in the server; tests shorten the times.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Connections held at once, handshaking and closing ones included, all and from one IP; this machine (loopback)
    /// has no per-IP limit.
    pub connections: usize,
    pub connections_per_ip: usize,
    /// The loop answers a hello within this.
    pub answer: Duration,
    /// The hello arrives within this of the handshake: a client sends it at once.
    pub hello: Duration,
    /// A closed connection answers its peer's datagrams with the close for this long.
    pub linger: Duration,
    /// Handshakes one IP may make the server do per second, after a burst of `HANDSHAKE_BURST`; loopback has no limit.
    pub handshakes_per_sec: f32,
    /// Unreliable game packets other than frames, of all connections, that may wait for the loop together.
    pub queued_datagrams: usize,
    /// This machine (loopback) gets the per-IP limits too.
    pub limit_local: bool,
    /// The threads that seal and send the loop's datagrams, each for its share of the connections; at least one.
    pub senders: usize,
}

impl Limits {
    /// The limits for a server whose sessions allow `max_connections_per_ip` per address, a few more in their
    /// handshake, and `attempts_per_minute` connection attempts per address: every attempt is one handshake, so twice
    /// as many handshakes leave room for a client that starts over. The senders take the cores the process may use
    /// beyond the loop's and the reader's, up to `MAX_SENDERS`.
    pub fn server(max_connections_per_ip: usize, attempts_per_minute: u32, limit_local: bool) -> Limits {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Limits {
            connections: crate::roster::MAX_PLAYERS + 100,
            connections_per_ip: max_connections_per_ip + 4,
            answer: Duration::from_secs(10),
            hello: Duration::from_secs(3),
            linger: dlmp_game::CLOSE_LINGER,
            handshakes_per_sec: 2.0 * attempts_per_minute as f32 / 60.0,
            queued_datagrams: QUEUED_DATAGRAMS,
            limit_local,
            senders: cores.saturating_sub(2).clamp(1, MAX_SENDERS),
        }
    }
}

/// What the listener hands to the server loop.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "nearly every input is a packet: a box would only add an allocation"
)]
pub enum Input {
    /// A connection completed its handshake and sent a hello of the server's protocol revision, and the loop admitted
    /// its join (`Hub::admit_joins`). `binding` names the connection to the proofs the hello carries.
    Hello {
        from: SocketAddr,
        binding: [u8; BINDING_LEN],
        bytes: Vec<u8>,
    },
    /// A game packet of a connection past its hello, `len` bytes on the wire. `repeats`: as many more of the same came
    /// right after it (acknowledgements only; see `inbox`).
    Packet {
        from: SocketAddr,
        packet: Inbound,
        len: usize,
        repeats: u32,
    },
    /// The client closed a connection the loop heard of or whose join waits, or the loop did not answer its hello in
    /// time. Its address takes no new connection until the loop calls `Hub::release` for it.
    Closed { from: SocketAddr },
    /// A well-formed server query within the query limits, `len` bytes long.
    Query {
        from: SocketAddr,
        nonce: [u8; NONCE_LEN],
        len: usize,
    },
}

/// The UDP traffic of the game port since the last call, handshakes and closes included, server queries not.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Wire {
    pub in_bytes: u64,
    pub in_datagrams: u64,
    pub out_bytes: u64,
    pub out_datagrams: u64,
    /// What each connection was sent of game packets and voice frames.
    pub out_by_peer: Vec<(SocketAddr, PeerWire)>,
    /// What the connections that left the listener since were sent, together: they are no longer in `out_by_peer`.
    pub out_gone: PeerWire,
}

/// The datagrams of game packets and voice frames sent to one connection, and their bytes on the wire.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PeerWire {
    pub bytes: u64,
    pub datagrams: u64,
    /// Of them, the datagrams of frames.
    pub frame_datagrams: u64,
    /// The game packets they carried, as the loop handed them over, and their bytes.
    pub packets: u64,
    pub packet_bytes: u64,
}

impl PeerWire {
    fn add(&mut self, other: &PeerWire) {
        self.bytes += other.bytes;
        self.datagrams += other.datagrams;
        self.frame_datagrams += other.frame_datagrams;
        self.packets += other.packets;
        self.packet_bytes += other.packet_bytes;
    }
}

/// What the senders did since the last call.
#[derive(Default)]
pub struct SendStats {
    pub senders: usize,
    /// The time the busiest sender spent on the loop's datagrams.
    pub busy_max: Duration,
    /// From each hand-off of the loop to its datagrams leaving, in microseconds.
    pub lag: Histogram,
}

// What one thread put on the wire and took from it since the last `Hub::take_wire`: the reader, the voice relay and each
// sender count apart, so none waits for another to count.
#[derive(Default)]
struct Counts {
    in_bytes: u64,
    in_datagrams: u64,
    out_bytes: u64,
    out_datagrams: u64,
    by_peer: HashMap<SocketAddr, PeerWire>,
    // What the connections that left were sent, together.
    gone: PeerWire,
}

impl Counts {
    // Moves what `addr` was sent into `gone`.
    fn forget(&mut self, addr: &SocketAddr) {
        if let Some(peer) = self.by_peer.remove(addr) {
            self.gone.add(&peer);
        }
    }
}

/// The sending side of a connection. The table holds it, and the senders and the voice relay seal with it outside the
/// table's lock.
struct Link {
    sealer: Sealer,
    // Whether the connection is past the loop's answer to its hello and not closing: only then does a packet of the loop
    // go to it. It changes with the connection's state, under the table's lock.
    open: AtomicBool,
}

impl Link {
    fn is_open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    /// The handshake is done; the hello has not come yet.
    Handshaken,
    /// The loop has the hello and has not answered.
    Asked,
    /// The loop answered with this `ServerHello`; no game packet came yet, so a repeated hello gets it again.
    Answered(Vec<u8>),
    /// Past the hello.
    Open,
    /// Closed. `reply` is the close payload this end answers the peer's datagrams with; the address stays held until
    /// the linger ends and, for a connection the loop heard of, the loop released it.
    Closing { reply: Option<Vec<u8>>, released: bool },
}

struct Connection {
    link: Arc<Link>,
    opener: Opener,
    binding: [u8; BINDING_LEN],
    state: State,
    // When the state began.
    since: Instant,
    // The client's first handshake message and the answer to it, for a client that did not get the answer.
    first: [u8; 32],
    answer: Vec<u8>,
    // When the answer last left.
    answered: Instant,
    // Its share of the relay's queue.
    voice_queued: Arc<Semaphore>,
}

impl Connection {
    // Whether the loop heard of the connection: it then hears of its end too.
    fn heard(&self) -> bool {
        !matches!(self.state, State::Handshaken)
    }

    // The loop answered the hello with `hello`: the connection takes the loop's packets from now on.
    fn answer(&mut self, hello: Vec<u8>, now: Instant) {
        self.state = State::Answered(hello);
        self.since = now;
        self.answered = now;
        self.link.open.store(true, Ordering::Relaxed);
    }

    // The connection closes: it takes no more packets of the loop.
    fn begin_closing(&mut self, reply: Option<Vec<u8>>, released: bool, now: Instant) {
        self.state = State::Closing { reply, released };
        self.since = now;
        self.link.open.store(false, Ordering::Relaxed);
    }
}

struct Table {
    connections: HashMap<SocketAddr, Connection>,
    by_ip: HashMap<IpAddr, usize>,
}

impl Table {
    fn remove(&mut self, addr: SocketAddr) {
        if self.connections.remove(&addr).is_some()
            && let Some(count) = self.by_ip.get_mut(&peer_key(addr.ip()))
        {
            *count -= 1;
            if *count == 0 {
                self.by_ip.remove(&peer_key(addr.ip()));
            }
        }
    }
}

struct Shared {
    table: Mutex<Table>,
    inbox: Inbox,
    limits: Limits,
    dropped: AtomicU64,
    shed: AtomicU64,
    // Game packets the socket refused: after one, voice yields the socket for a while.
    refusals: AtomicU64,
    // The bytes of the frame datagrams the senders took room for and have not handed to the socket yet: a sender that
    // measures the room counts them as taken.
    frames_unsent: AtomicUsize,
    stop: AtomicBool,
    // The log said once that connections from this machine skip the limits per address.
    warned_local: AtomicBool,
    voice: VoiceShared,
    // What the reader put on the wire and took from it.
    reader_wire: Mutex<Counts>,
    senders: Vec<SenderShared>,
}

impl Shared {
    // Drops what the voice relay and the senders counted for the addresses in `gone`, whose connections left the table:
    // the counts stay bounded without reports, and a new connection of an address starts its own.
    fn forget_wire(&self, gone: &[SocketAddr]) {
        if gone.is_empty() {
            return;
        }
        let mut voice = self.voice.wire.lock().expect("the relay's counts");
        for addr in gone {
            voice.forget(addr);
        }
        drop(voice);
        for addr in gone {
            let sender = &self.senders[sender_of(*addr, self.senders.len())];
            sender.counts.lock().expect("the sender's counts").forget(addr);
        }
    }
}

/// The server loop's end of the listener.
pub struct Hub {
    shared: Arc<Shared>,
    socket: UdpSocket,
    // What the loop took from the inbox and has not handled yet.
    batch: VecDeque<Input>,
    // Wakes the voice relay when the routes change.
    relay: std::sync::mpsc::SyncSender<RelayIn>,
    // The job queue of each sender.
    jobs: Vec<std::sync::mpsc::SyncSender<Job>>,
    // The frames since the last flush, for each sender's connections.
    frames: Vec<Vec<Plain>>,
    // The busy time of each sender the load and the report last took, in nanoseconds.
    busy_for_load: Vec<u64>,
    busy_for_report: Vec<u64>,
}

/// Starts the listener on the game `socket` for the holder of `identity`.
pub fn listen(identity: &Identity, socket: UdpSocket, limits: Limits) -> Result<Hub, String> {
    let error = |e: io::Error| format!("the game socket: {e}");
    socket.set_read_timeout(Some(SWEEP)).map_err(error)?;
    crate::udp_io::never_wait(&socket).map_err(error)?;
    let reader = socket.try_clone().map_err(error)?;
    let relay = socket.try_clone().map_err(error)?;
    let (voice_tx, voice_rx) = std::sync::mpsc::sync_channel(VOICE_QUEUE);
    let senders = limits.senders.max(1);
    let shared = Arc::new(Shared {
        table: Mutex::new(Table {
            connections: HashMap::new(),
            by_ip: HashMap::new(),
        }),
        inbox: Inbox::new(inbox::Shares {
            unreliable: limits.queued_datagrams,
            unreliable_per_connection: QUEUED_PER_CONNECTION,
            queries: QUEUED_QUERIES,
        }),
        limits,
        dropped: AtomicU64::new(0),
        shed: AtomicU64::new(0),
        refusals: AtomicU64::new(0),
        frames_unsent: AtomicUsize::new(0),
        stop: AtomicBool::new(false),
        warned_local: AtomicBool::new(false),
        voice: VoiceShared::default(),
        reader_wire: Mutex::new(Counts::default()),
        senders: (0..senders).map(|_| SenderShared::default()).collect(),
    });
    let mut jobs = Vec::with_capacity(senders);
    for index in 0..senders {
        let (tx, rx) = std::sync::mpsc::sync_channel(QUEUED_HANDOFFS);
        let sender = sender::Sender::new(index, shared.clone(), socket.try_clone().map_err(error)?, rx);
        std::thread::Builder::new()
            .name(format!("game-send-{index}"))
            .spawn(move || sender.run())
            .map_err(|e| format!("the game socket's sender: {e}"))?;
        jobs.push(tx);
    }
    let relay_shared = shared.clone();
    std::thread::Builder::new()
        .name("voice-relay".into())
        .spawn(move || voice::run(relay_shared, relay, voice_rx))
        .map_err(|e| format!("the voice relay: {e}"))?;
    let read = Reader {
        socket: reader,
        shared: shared.clone(),
        responder: identity.game_responder(Instant::now()),
        inits: {
            let mut inits = IpBudget::new(HANDSHAKE_BURST, limits.handshakes_per_sec);
            inits.set_limit_local(limits.limit_local);
            inits
        },
        cookies: Shares::new(COOKIE_SHARES, COOKIE_SHARE, COOKIES_PER_SEC, Instant::now()),
        queries: QueryLimit::new(),
        voice: voice_tx.clone(),
    };
    std::thread::Builder::new()
        .name("game-reader".into())
        .spawn(move || read.run())
        .map_err(|e| format!("the game socket's reader: {e}"))?;
    Ok(Hub {
        shared,
        socket,
        batch: VecDeque::new(),
        relay: voice_tx,
        jobs,
        frames: (0..senders).map(|_| Vec::new()).collect(),
        busy_for_load: vec![0; senders],
        busy_for_report: vec![0; senders],
    })
}

impl Hub {
    /// What a connection brought next; None once the reader stopped. Cancel safe: what was taken from the inbox waits in
    /// the hub for the next call.
    pub async fn recv(&mut self) -> Option<Input> {
        loop {
            if let Some(input) = self.batch.pop_front() {
                return Some(input);
            }
            match self.shared.inbox.take(&mut self.batch) {
                Taken::Some => {}
                Taken::Empty => self.shared.inbox.changed().await,
                Taken::Closed => return None,
            }
        }
    }

    /// Lets in at most `count` of the joins waiting in line, oldest first, until the next call.
    pub fn admit_joins(&self, count: usize) {
        self.shared.inbox.admit(count);
    }

    /// The connections whose packets wait for the loop, in the inbox or already taken from it: their acknowledgements may
    /// be among them.
    pub fn waiting(&self) -> HashSet<SocketAddr> {
        let mut waiting = self.shared.inbox.waiting();
        waiting.extend(self.batch.iter().filter_map(|input| match input {
            Input::Packet { from, .. } => Some(*from),
            _ => None,
        }));
        waiting
    }

    /// The address the listener is bound to.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// Hands `datagrams` to the senders of their connections and returns how many it handed, one per recipient. Frames
    /// (`Carriage::Frame`) wait for the next `flush_frames`, which counts them; every other datagram leaves at once. A
    /// sender drops a game packet to an address without a connection past its hello: its connection is gone, or the
    /// packet raced its hello. A close drops the frames that wait for its address, so a new connection from the address
    /// never gets them. Waits for a sender that has `QUEUED_HANDOFFS` waiting.
    pub fn deliver(&mut self, datagrams: Vec<Datagram>) -> u64 {
        let handed = Instant::now();
        let mut jobs: Vec<Vec<Plain>> = (0..self.jobs.len()).map(|_| Vec::new()).collect();
        let mut count = 0;
        let mut closed = Vec::new();
        for datagram in datagrams {
            if matches!(datagram.carriage, Carriage::Close(_)) {
                closed.extend_from_slice(&datagram.to);
            }
            let into = if datagram.carriage.is_frame() {
                &mut self.frames
            } else {
                count += datagram.to.len() as u64;
                &mut jobs
            };
            split(datagram.bytes, datagram.to, datagram.carriage, into);
        }
        for to in closed {
            self.forget_frames(to);
        }
        for (jobs, datagrams) in self.jobs.iter().zip(jobs) {
            if !datagrams.is_empty() {
                // A sender that stopped has stopped the listener: the loop hears of it from `recv`.
                let _ = jobs.send(Job::Send { datagrams, handed });
            }
        }
        count
    }

    /// Hands each sender the frames since the last flush, or only the flush when it holds frames that did not fit its
    /// last datagrams (ADR 0112); returns the frames handed, one per viewer, or None when no sender had frames to send.
    /// A sender that has not started on its last flush gets none: its frames wait here for the next one, so a sender
    /// that falls behind holds one flush at most.
    pub fn flush_frames(&mut self) -> Option<u64> {
        let handed = Instant::now();
        let mut flushed = None;
        for ((frames, jobs), sender) in self.frames.iter_mut().zip(&self.jobs).zip(&self.shared.senders) {
            if frames.is_empty() && !sender.waiting.load(Ordering::Relaxed) {
                continue;
            }
            if sender.flush_queued.load(Ordering::Relaxed) {
                continue;
            }
            *flushed.get_or_insert(0) += frames.iter().map(|frame| frame.to.len() as u64).sum::<u64>();
            let frames = std::mem::take(frames);
            sender.flush_queued.store(true, Ordering::Relaxed);
            let _ = jobs.send(Job::Flush { frames, handed });
        }
        flushed
    }

    // Drops the frames that wait here for `to`; its sender drops those it holds when it closes or releases the address.
    fn forget_frames(&mut self, to: SocketAddr) {
        let frames = &mut self.frames[sender_of(to, self.jobs.len())];
        for frame in frames.iter_mut() {
            frame.to.retain(|&waiting| waiting != to);
        }
        frames.retain(|frame| !frame.to.is_empty());
    }

    /// Whether the connection of `from` still waits for the loop's answer to its hello: a hello that waited in the queue
    /// past the answer deadline belongs to a connection already closed, and admits nobody.
    pub fn awaits_answer(&self, from: SocketAddr) -> bool {
        let table = self.shared.table.lock().expect("the game connection table");
        table.connections.get(&from).is_some_and(|c| c.state == State::Asked)
    }

    /// Lets the address of a connection whose `Closed` the loop has handled take a new connection once its close
    /// lingered, and drops the frames that wait for it. Called after the step of that `Closed`: its sender releases the
    /// address after everything handed to it before, so nothing sent for the old session reaches a new connection.
    pub fn release(&mut self, from: SocketAddr) {
        self.forget_frames(from);
        let _ = self.jobs[sender_of(from, self.jobs.len())].send(Job::Release(from));
    }

    /// Closes the connection of `to` with `code` and no reason, after what was handed to its sender before; nothing
    /// when it is gone. The frames that wait for it are dropped.
    pub fn close(&mut self, to: SocketAddr, code: CloseCode) {
        self.forget_frames(to);
        let datagrams = vec![Plain {
            bytes: Arc::new(Vec::new()),
            to: vec![to],
            carriage: Carriage::Close(code),
            counted: false,
        }];
        let handed = Instant::now();
        let _ = self.jobs[sender_of(to, self.jobs.len())].send(Job::Send { datagrams, handed });
    }

    /// Sends the answer to a server query, if the socket takes it now.
    pub fn answer_query(&self, to: SocketAddr, answer: &[u8]) -> bool {
        crate::udp_io::send_one(&self.socket, answer, to)
    }

    /// Game packets that did not leave since the last call: the socket refused them, or they were too large.
    pub fn take_dropped(&self) -> u64 {
        self.shared.dropped.swap(0, Ordering::Relaxed)
    }

    /// Frames shed since the last call: the socket's send buffer had no room for them past its reserve.
    pub fn take_shed(&self) -> u64 {
        self.shared.shed.swap(0, Ordering::Relaxed)
    }

    /// Game packets the inbox dropped for a full share since the last call.
    pub fn take_in_dropped(&self) -> u64 {
        self.shared.inbox.take_dropped()
    }

    /// Applies the voice plane's route changes, in order, and wakes the relay for the frames it holds.
    pub fn publish_voice(&self, changes: Vec<RouteChange>) {
        if changes.is_empty() {
            return;
        }
        self.shared.voice.apply(changes);
        // A full queue keeps the relay busy: the speaker's next frame or the sweep releases what it holds.
        let _ = self.relay.try_send(RelayIn::Routes);
    }

    /// The (player id, token) of every speaker whose frames the relay holds for listeners, since the last call.
    pub fn take_voice_waiting(&self) -> Vec<(u32, u32)> {
        self.shared
            .voice
            .waiting
            .lock()
            .expect("the voice waiting set")
            .drain()
            .collect()
    }

    /// Notified when the relay holds the frames of a speaker without listeners: the loop takes `take_voice_waiting` and
    /// picks their listeners.
    pub fn voice_asks(&self) -> Arc<tokio::sync::Notify> {
        self.shared.voice.asks.clone()
    }

    /// The (player id, token) of every speaker whose frames the relay took since the last call.
    pub fn take_voice_talking(&self) -> Vec<(u32, u32)> {
        self.shared
            .voice
            .talking
            .lock()
            .expect("the voice talking set")
            .drain()
            .collect()
    }

    /// What the voice relay counted since the last call.
    pub fn take_voice_stats(&self) -> VoiceStats {
        self.shared.voice.take_stats()
    }

    /// The traffic of the game port since the last call.
    pub fn take_wire(&self) -> Wire {
        let mut wire = Wire::default();
        let mut peers: HashMap<SocketAddr, PeerWire> = HashMap::new();
        let senders = self.shared.senders.iter().map(|sender| &sender.counts);
        for counts in [&self.shared.reader_wire, &self.shared.voice.wire]
            .into_iter()
            .chain(senders)
        {
            let counts = std::mem::take(&mut *counts.lock().expect("the wire counts"));
            wire.in_bytes += counts.in_bytes;
            wire.in_datagrams += counts.in_datagrams;
            wire.out_bytes += counts.out_bytes;
            wire.out_datagrams += counts.out_datagrams;
            for (addr, peer) in &counts.by_peer {
                peers.entry(*addr).or_default().add(peer);
            }
            wire.out_gone.add(&counts.gone);
        }
        wire.out_by_peer = peers.into_iter().collect();
        wire
    }

    /// The time the busiest sender spent on the loop's datagrams since the last call: the loop's load counts it.
    pub fn take_send_busy(&mut self) -> Duration {
        Duration::from_nanos(take_busy(&self.shared.senders, &mut self.busy_for_load))
    }

    /// What the senders did since the last call, for the performance report.
    pub fn take_send_stats(&mut self) -> SendStats {
        let busy_max = Duration::from_nanos(take_busy(&self.shared.senders, &mut self.busy_for_report));
        let mut lag = Histogram::default();
        for sender in &self.shared.senders {
            lag.merge(&std::mem::take(&mut *sender.lag.lock().expect("the senders' lag")));
        }
        SendStats {
            senders: self.shared.senders.len(),
            busy_max,
            lag,
        }
    }

    /// Closes every connection the loop heard of with `shutdown`, after what was handed to the senders before, and waits
    /// for the senders to send the closes, `SHUTDOWN_WAIT` at most in all: a sender whose queue stays full that long
    /// closes nothing.
    pub fn shutdown(&mut self) {
        let deadline = Instant::now() + SHUTDOWN_WAIT;
        let mut done = Vec::new();
        for jobs in &self.jobs {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut job = Job::Shutdown(tx);
            loop {
                match jobs.try_send(job) {
                    Ok(()) => {
                        done.push(rx);
                        break;
                    }
                    Err(std::sync::mpsc::TrySendError::Full(back)) if Instant::now() < deadline => {
                        job = back;
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    Err(_) => break,
                }
            }
        }
        for done in done {
            let _ = done.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        }
    }

    /// Waits until every sender has handled what was handed to it before.
    #[cfg(test)]
    fn settle(&self) {
        for jobs in &self.jobs {
            let (tx, rx) = std::sync::mpsc::channel();
            jobs.send(Job::Settled(tx)).expect("the sender runs");
            rx.recv_timeout(Duration::from_secs(5)).expect("the sender settles");
        }
    }

    /// Whether frames wait here or in a sender for the next flush.
    #[cfg(test)]
    fn frames_waiting(&self) -> bool {
        self.settle();
        self.frames.iter().any(|frames| !frames.is_empty())
            || self
                .shared
                .senders
                .iter()
                .any(|sender| sender.waiting.load(Ordering::Relaxed))
    }

    /// The frames held here for the next flush, one per viewer.
    #[cfg(test)]
    pub(crate) fn frames_held(&self) -> usize {
        self.frames.iter().flatten().map(|frame| frame.to.len()).sum()
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

// Puts one datagram in the jobs of its recipients' senders, `to` split among them in order.
fn split(bytes: Vec<u8>, to: Vec<SocketAddr>, carriage: Carriage, jobs: &mut [Vec<Plain>]) {
    let Some(&first) = to.first() else {
        return;
    };
    let senders = jobs.len();
    let bytes = Arc::new(bytes);
    let sender = sender_of(first, senders);
    if to.iter().all(|&addr| sender_of(addr, senders) == sender) {
        jobs[sender].push(Plain {
            bytes,
            to,
            carriage,
            counted: true,
        });
        return;
    }
    let mut parts: Vec<Vec<SocketAddr>> = vec![Vec::new(); senders];
    for addr in to {
        parts[sender_of(addr, senders)].push(addr);
    }
    for (job, to) in jobs.iter_mut().zip(parts) {
        if !to.is_empty() {
            job.push(Plain {
                bytes: bytes.clone(),
                to,
                carriage,
                counted: true,
            });
        }
    }
}

// The most busy time one of `senders` added since `seen`, which takes their times now.
fn take_busy(senders: &[SenderShared], seen: &mut [u64]) -> u64 {
    senders
        .iter()
        .zip(seen)
        .map(|(sender, seen)| {
            let busy = sender.busy.load(Ordering::Relaxed);
            let added = busy.saturating_sub(*seen);
            *seen = busy;
            added
        })
        .max()
        .unwrap_or(0)
}

// Closes `connection` from this end with `code` and `reason`: the sealed close to send, None when it was closing
// already. The loop knows of this end, so its address needs no release.
fn close(connection: &mut Connection, code: CloseCode, reason: &[u8], now: Instant) -> Option<Vec<u8>> {
    if matches!(connection.state, State::Closing { .. }) {
        return None;
    }
    let payload = close_payload(code, reason);
    let sealed = connection.link.sealer.seal(Frame::Close, &payload);
    connection.begin_closing(Some(payload), true, now);
    sealed
}

// Closes a connection the loop heard of from this end, without the loop asking: the loop hears of its end and releases
// the address.
fn end_heard(connection: &mut Connection, code: CloseCode, now: Instant) -> Option<Vec<u8>> {
    let sealed = close(connection, code, &[], now);
    if let State::Closing { released, .. } = &mut connection.state {
        *released = false;
    }
    sealed
}

fn is_query(datagram: &[u8]) -> bool {
    datagram.first() == Some(&QUERY_PACKET_ID) && datagram.get(1..5) == Some(&QUERY_MAGIC[..])
}

// The reader thread: the socket's only receiver, and the only user of the responder, so key work holds no lock.
struct Reader {
    socket: UdpSocket,
    shared: Arc<Shared>,
    responder: Responder,
    inits: IpBudget,
    cookies: Shares,
    queries: QueryLimit,
    voice: std::sync::mpsc::SyncSender<RelayIn>,
}

// Tells the loop the reader or a sender stopped, also when it panicked: the loop then stops instead of waiting for
// nothing. The reader stops with it, so the inbox runs dry and the loop hears of it however busy the port is.
struct Stopped(Arc<Shared>);

impl Drop for Stopped {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Relaxed);
        self.0.inbox.close();
    }
}

// What a datagram from the address of a connection leaves to the handshake.
enum Next {
    Done,
    /// The address has no connection.
    Handshake,
    /// The address has a connection still waiting for its hello, and the datagram is none of it: a cookie request or a
    /// handshake of a client that started over.
    Restart,
}

impl Reader {
    fn run(mut self) {
        let _stopped = Stopped(self.shared.clone());
        // One byte more than a datagram may have, so a longer one shows as too long.
        let mut batch = crate::udp_io::RecvBatch::new(MAX_UDP_PAYLOAD + 1);
        let mut swept = Instant::now();
        while !self.shared.stop.load(Ordering::Relaxed) {
            if crate::udp_io::wait_readable(&self.socket, SWEEP) && batch.recv(&self.socket) > 0 {
                let (mut bytes, mut datagrams) = (0, 0);
                for (datagram, from) in batch.datagrams() {
                    if self.datagram(datagram, from) {
                        bytes += datagram.len() as u64;
                        datagrams += 1;
                    }
                }
                let mut wire = self.shared.reader_wire.lock().expect("the reader's counts");
                wire.in_bytes += bytes;
                wire.in_datagrams += datagrams;
            }
            if swept.elapsed() >= SWEEP {
                swept = Instant::now();
                self.sweep(swept);
            }
        }
    }

    // One datagram; true when it counts for the port's traffic: it is no server query, and not too long.
    fn datagram(&mut self, datagram: &[u8], from: SocketAddr) -> bool {
        if is_query(datagram) {
            self.query(datagram, from);
            return false;
        }
        if datagram.len() > MAX_UDP_PAYLOAD {
            return false;
        }
        let now = Instant::now();
        let mut out = Vec::new();
        let mut found = None;
        let next = {
            let mut table = self.shared.table.lock().expect("the game connection table");
            match table.connections.get_mut(&from) {
                Some(connection) => match established(connection, datagram, from, now, &self.shared.inbox, &mut out) {
                    Outcome::NotOurs => Next::Restart,
                    outcome => {
                        found = Some(outcome);
                        Next::Done
                    }
                },
                None => Next::Handshake,
            }
        };
        if !matches!(next, Next::Done) {
            self.handshake(datagram, from, now, matches!(next, Next::Restart), &mut out);
        }
        self.reply(&out, from);
        let inbox = &self.shared.inbox;
        match found {
            Some(Outcome::Hello { binding, bytes }) => {
                inbox.push_hello(from, binding, bytes);
            }
            Some(Outcome::Packet { packet, len }) => {
                inbox.push(from, packet, len);
            }
            Some(Outcome::Malformed) => warn!(%from, "dropped malformed packet"),
            Some(Outcome::Closed) => inbox.push_closed(from),
            // A frame without a route takes no place in the queue. A full queue drops the frame: voice is lost before
            // the game traffic waits for it.
            Some(Outcome::Voice(frame)) => {
                if self.shared.voice.admits(&frame) && self.voice.try_send(RelayIn::Frame(frame)).is_err() {
                    self.shared.voice.counters.dropped_queue.fetch_add(1, Ordering::Relaxed);
                }
            }
            Some(Outcome::VoiceOverShare) => {
                self.shared.voice.counters.dropped_queue.fetch_add(1, Ordering::Relaxed);
            }
            Some(Outcome::Nothing | Outcome::NotOurs) | None => {}
        }
        true
    }

    // A server query: checked and charged before it takes a place in the queries' share of the inbox. Anything else is
    // dropped without a word, as a full share drops it.
    fn query(&mut self, datagram: &[u8], from: SocketAddr) {
        let Some(nonce) = read_query_request(datagram) else {
            return;
        };
        if self.queries.allow(from.ip(), Instant::now()) {
            self.shared.inbox.push_query(from, nonce, datagram.len());
        }
    }

    // A handshake datagram from `from`. `restart`: the address has a connection waiting for its hello.
    fn handshake(&mut self, datagram: &[u8], from: SocketAddr, now: Instant, restart: bool, out: &mut Vec<Vec<u8>>) {
        match self.responder.open(datagram) {
            Some(Request::Cookie { nonce, len }) => {
                // This machine has no share of its own, as it has no other per-address limit: bots run here.
                let allowed = if !crate::tcp::limited(from.ip(), self.shared.limits.limit_local) {
                    self.cookies.allow_total(now)
                } else {
                    self.cookies.allow(peer_key(from.ip()), now)
                };
                if allowed {
                    out.push(self.responder.cookie(&nonce, from, len, now));
                }
            }
            Some(Request::Init { cookie, first, len }) => {
                if restart && self.answer_again(from, &first, len, now, out) {
                    return;
                }
                // The cookie first: only an address that proved itself is charged, so a forged sender cannot spend
                // another's handshakes.
                if !self.room(from, restart)
                    || !self.responder.cookie_valid(&cookie, from, now)
                    || !self.inits.allow(peer_key(from.ip()), now)
                {
                    return;
                }
                let Some((connection, answer)) = self.responder.accept(&cookie, &first, from, len, now) else {
                    return;
                };
                let mut table = self.shared.table.lock().expect("the game connection table");
                // The table may have changed while the keys were made.
                match table.connections.get(&from).map(|c| &c.state) {
                    Some(State::Handshaken) => table.remove(from),
                    Some(_) => return,
                    None => {}
                }
                if !make_room(&mut table, from, self.shared.limits) {
                    return;
                }
                if !crate::tcp::limited(from.ip(), self.shared.limits.limit_local)
                    && !self.shared.warned_local.swap(true, Ordering::Relaxed)
                {
                    tracing::warn!(
                        "a game connection came from this machine ({}): the limits per address do not apply to it, and a \
                         ban of this address turns away every connection from here. Behind a tunnel or a proxy on this \
                         machine, set [network] limit_local_connections = true",
                        from.ip()
                    );
                }
                out.push(answer.clone());
                table.connections.insert(
                    from,
                    Connection {
                        link: Arc::new(Link {
                            sealer: connection.sealer,
                            open: AtomicBool::new(false),
                        }),
                        opener: connection.opener,
                        binding: connection.binding,
                        state: State::Handshaken,
                        since: now,
                        first,
                        answer,
                        answered: now,
                        voice_queued: Arc::new(Semaphore::new(VOICE_QUEUED_PER_CONNECTION)),
                    },
                );
                *table.by_ip.entry(peer_key(from.ip())).or_insert(0) += 1;
            }
            None => {}
        }
    }

    // A client that did not get the handshake's answer sends its start again: the same answer, no longer than the
    // datagram and at most every half `RESEND`. True when `first` is the connection's own.
    fn answer_again(
        &self,
        from: SocketAddr,
        first: &[u8; 32],
        len: usize,
        now: Instant,
        out: &mut Vec<Vec<u8>>,
    ) -> bool {
        let mut table = self.shared.table.lock().expect("the game connection table");
        let Some(connection) = table.connections.get_mut(&from) else {
            return false;
        };
        if connection.state != State::Handshaken || connection.first != *first {
            return false;
        }
        if len >= connection.answer.len() && now.saturating_duration_since(connection.answered) >= RESEND / 2 {
            connection.answered = now;
            out.push(connection.answer.clone());
        }
        true
    }

    // Whether a new connection from `from` could fit, before any key work for it.
    fn room(&self, from: SocketAddr, restart: bool) -> bool {
        let table = self.shared.table.lock().expect("the game connection table");
        let limits = self.shared.limits;
        let per_ip = table.by_ip.get(&peer_key(from.ip())).copied().unwrap_or(0);
        // A restart replaces the address's own connection.
        let per_ip = per_ip.saturating_sub(usize::from(restart));
        if crate::tcp::limited(from.ip(), limits.limit_local) && per_ip >= limits.connections_per_ip {
            return false;
        }
        restart
            || table.connections.len() < limits.connections
            || table.connections.values().any(|c| c.state == State::Handshaken)
    }

    // Ends what overstayed: a handshake without a hello, a hello the loop did not answer or a join whose client stopped
    // asking, a close that lingered; and a connection whose key is nearly spent (ADR 0066).
    fn sweep(&self, now: Instant) {
        let limits = self.shared.limits;
        let mut out = Vec::new();
        let mut closed = Vec::new();
        let mut gone = Vec::new();
        {
            let mut table = self.shared.table.lock().expect("the game connection table");
            for (&addr, connection) in table.connections.iter_mut() {
                let age = now.saturating_duration_since(connection.since);
                match &connection.state {
                    State::Handshaken if age >= limits.hello => gone.push(addr),
                    State::Asked if age >= limits.answer => {
                        out.extend(end_heard(connection, CloseCode::Busy, now).map(|sealed| (sealed, addr)));
                        closed.push(addr);
                    }
                    State::Asked | State::Answered(_) | State::Open if connection.link.sealer.spent() => {
                        out.extend(end_heard(connection, CloseCode::KeyLimit, now).map(|sealed| (sealed, addr)));
                        closed.push(addr);
                    }
                    State::Closing { released: true, .. } if age >= limits.linger => gone.push(addr),
                    _ => {}
                }
            }
            for &addr in &gone {
                table.remove(addr);
            }
        }
        for (sealed, to) in &out {
            crate::udp_io::send_one(&self.socket, sealed, *to);
        }
        for from in closed {
            self.shared.inbox.push_closed(from);
        }
        self.shared.forget_wire(&gone);
    }

    fn reply(&self, out: &[Vec<u8>], to: SocketAddr) {
        let (mut bytes, mut datagrams) = (0, 0);
        for datagram in out {
            if crate::udp_io::send_one(&self.socket, datagram, to) {
                bytes += datagram.len() as u64;
                datagrams += 1;
            }
        }
        if datagrams > 0 {
            let mut wire = self.shared.reader_wire.lock().expect("the reader's counts");
            wire.out_bytes += bytes;
            wire.out_datagrams += datagrams;
        }
    }
}

// Frees a place for a new connection from `from` within `limits`: a full table gives up its oldest connection still
// waiting for a hello, so handshakes that never finish cannot keep everyone out. False when there is no place.
fn make_room(table: &mut Table, from: SocketAddr, limits: Limits) -> bool {
    let per_ip = table.by_ip.get(&peer_key(from.ip())).copied().unwrap_or(0);
    if crate::tcp::limited(from.ip(), limits.limit_local) && per_ip >= limits.connections_per_ip {
        return false;
    }
    if table.connections.len() < limits.connections {
        return true;
    }
    let oldest = table
        .connections
        .iter()
        .filter(|(_, c)| c.state == State::Handshaken)
        .min_by_key(|(_, c)| c.since)
        .map(|(&addr, _)| addr);
    match oldest {
        Some(addr) => {
            table.remove(addr);
            true
        }
        None => false,
    }
}

// What a datagram of a connection did.
#[expect(
    clippy::large_enum_variant,
    reason = "nearly every outcome is a packet: a box would only add an allocation"
)]
enum Outcome {
    Nothing,
    /// The connection's hello, of the server's revision: its join goes in line.
    Hello {
        binding: [u8; BINDING_LEN],
        bytes: Vec<u8>,
    },
    /// A game packet for the loop, `len` bytes on the wire.
    Packet {
        packet: Inbound,
        len: usize,
    },
    /// A packet frame that holds no game packet.
    Malformed,
    /// The client closed a connection the loop hears of.
    Closed,
    /// It brings this voice frame for the relay.
    Voice(VoiceIn),
    /// A voice frame over the connection's share of the relay's queue.
    VoiceOverShare,
    /// It is not one of a connection that waits for its hello: maybe a handshake datagram.
    NotOurs,
}

// A datagram from the address of a connection; replies go to `out`.
fn established(
    connection: &mut Connection,
    datagram: &[u8],
    from: SocketAddr,
    now: Instant,
    inbox: &Inbox,
    out: &mut Vec<Vec<u8>>,
) -> Outcome {
    let Some((frame, payload)) = connection.opener.open(datagram) else {
        return if connection.state == State::Handshaken {
            Outcome::NotOurs
        } else {
            Outcome::Nothing
        };
    };
    if let State::Closing { reply, .. } = &connection.state {
        if frame != Frame::Close
            && let Some(reply) = reply
            && let Some(sealed) = connection.link.sealer.seal(Frame::Close, reply)
        {
            out.push(sealed);
        }
        return Outcome::Nothing;
    }
    match frame {
        Frame::Hello => match &connection.state {
            State::Handshaken => {
                // Another revision or no hello at all is closed here, before it waits in line for an answer it could
                // not read.
                let code = match Inbound::decode(&payload) {
                    Some(Inbound::ClientHello { version, .. }) if version == PROTOCOL_VERSION => None,
                    Some(Inbound::ClientHello { .. }) => Some(CloseCode::Version),
                    _ => Some(CloseCode::ProtocolError),
                };
                if let Some(code) = code {
                    out.extend(close(connection, code, &[], now));
                    return Outcome::Nothing;
                }
                connection.state = State::Asked;
                connection.since = now;
                connection.answer = Vec::new();
                Outcome::Hello {
                    binding: connection.binding,
                    bytes: payload,
                }
            }
            // A join waiting in line: the client is still there, and hears how many are ahead of it, at most every half
            // `RESEND`.
            State::Asked => {
                if let Some(ahead) = inbox.ahead(from) {
                    connection.since = now;
                    if now.saturating_duration_since(connection.answered) >= RESEND / 2 {
                        let ahead = u16::try_from(ahead).unwrap_or(u16::MAX);
                        if let Some(sealed) = connection
                            .link
                            .sealer
                            .seal(Frame::Hello, &Outbound::JoinQueued { ahead }.encode())
                        {
                            connection.answered = now;
                            out.push(sealed);
                        }
                    }
                }
                Outcome::Nothing
            }
            // A client that did not get the answer asks again every `RESEND`; more often gets nothing.
            State::Answered(hello) => {
                if now.saturating_duration_since(connection.answered) >= RESEND / 2
                    && let Some(sealed) = connection.link.sealer.seal(Frame::Hello, hello)
                {
                    connection.answered = now;
                    out.push(sealed);
                }
                Outcome::Nothing
            }
            _ => Outcome::Nothing,
        },
        Frame::Packet => {
            match connection.state {
                State::Answered(_) => connection.state = State::Open,
                State::Open => {}
                _ => return Outcome::Nothing,
            }
            match Inbound::decode(&payload) {
                Some(packet) => Outcome::Packet {
                    packet,
                    len: payload.len(),
                },
                None => Outcome::Malformed,
            }
        }
        // Only the server packs packets.
        Frame::Packets => Outcome::Malformed,
        Frame::Voice => {
            match connection.state {
                State::Answered(_) => connection.state = State::Open,
                State::Open => {}
                _ => return Outcome::Nothing,
            }
            let Ok(queued) = connection.voice_queued.clone().try_acquire_owned() else {
                return Outcome::VoiceOverShare;
            };
            Outcome::Voice(VoiceIn {
                from,
                binding: connection.binding,
                bytes: payload,
                _queued: queued,
            })
        }
        Frame::Close => {
            if parse_close(&payload).is_none() {
                return Outcome::Nothing;
            }
            let heard = connection.heard();
            // A connection the loop never heard of lingers too, so its place is not free at once: the per-address
            // limit then bounds how fast one address can make the server do handshakes.
            connection.begin_closing(None, !heard, now);
            if heard { Outcome::Closed } else { Outcome::Nothing }
        }
    }
}

#[cfg(test)]
mod tests;
