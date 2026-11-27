//! The I/O of the game connection (ADR 0066) on the game's UDP port. A thread of its own reads the socket: it answers
//! handshakes, opens the datagrams of established connections and hands the server loop their hellos, their game
//! packets and their ends. The loop's answers are sealed and sent from its own thread. Voice frames go to the relay
//! (`voice`) instead, through a queue of their own. A server query on the same port goes to the loop once it is well
//! formed and within its limits.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use dlmp_game::{
    BINDING_LEN, CloseCode, Frame, MAX_UDP_PAYLOAD, Opener, RESEND, Request, Responder, Sealer, close_payload,
    parse_close,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

use crate::handshake::IpBudget;
use crate::identity::Identity;
use crate::protocol::{NONCE_LEN, QUERY_MAGIC, QUERY_PACKET_ID, read_query_request};
use crate::query::QueryLimit;
use crate::rate_limit::Shares;
use crate::session::{Carriage, Datagram};
use crate::tcp::peer_key;
use crate::voice::Routes;

mod voice;
pub use voice::VoiceStats;
use voice::{VOICE_QUEUE, VOICE_QUEUED_PER_CONNECTION, VoiceIn, VoiceShared};

/// Game packets of all connections that may wait in the loop's queue; past it a packet is dropped.
const QUEUED_DATAGRAMS: usize = 4096;
/// Inputs one connection may have waiting in the loop's queue; past it its datagrams are dropped, so no connection takes
/// the queue from the others.
const QUEUED_PER_CONNECTION: usize = 64;
/// Server queries that may wait in the loop's queue together; past it a query is dropped, so queries never take the
/// room of the game traffic.
const QUEUED_QUERIES: usize = 64;
/// How often the reader looks for connections past their time when the socket is quiet.
const SWEEP: Duration = Duration::from_millis(100);
/// How long the game packets of one send may wait in all for room in the socket's send buffer, where a full one
/// refuses them (Windows): longer than the link takes to free a datagram's room, short against a step.
const GAME_SEND_WAIT: Duration = Duration::from_millis(5);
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
    /// Game packets of all connections that may wait for the loop together.
    pub queued_datagrams: usize,
    /// This machine (loopback) gets the per-IP limits too.
    pub limit_local: bool,
}

impl Limits {
    /// The limits for a server whose sessions allow `max_connections_per_ip` per address, a few more in their
    /// handshake, and `attempts_per_minute` connection attempts per address: every attempt is one handshake, so twice
    /// as many handshakes leave room for a client that starts over.
    pub fn server(max_connections_per_ip: usize, attempts_per_minute: u32, limit_local: bool) -> Limits {
        Limits {
            connections: crate::roster::MAX_PLAYERS + 100,
            connections_per_ip: max_connections_per_ip + 4,
            answer: Duration::from_secs(10),
            hello: Duration::from_secs(3),
            linger: dlmp_game::CLOSE_LINGER,
            handshakes_per_sec: 2.0 * attempts_per_minute as f32 / 60.0,
            queued_datagrams: QUEUED_DATAGRAMS,
            limit_local,
        }
    }
}

/// What the listener hands to the server loop.
#[derive(Debug)]
pub enum Input {
    /// A connection completed its handshake and sent its hello. `binding` names the connection to the proofs the hello
    /// carries.
    Hello {
        from: SocketAddr,
        binding: [u8; BINDING_LEN],
        bytes: Vec<u8>,
    },
    /// A game packet of a connection past its hello. `queued` is its place in the connection's share of the queue and
    /// `room` in the share of all game packets, given back when the input is dropped.
    Datagram {
        from: SocketAddr,
        bytes: Bytes,
        queued: OwnedSemaphorePermit,
        room: OwnedSemaphorePermit,
    },
    /// The client closed a connection past its hello, or the loop did not answer its hello in time. Its address takes
    /// no new connection until the loop calls `Hub::release` for it.
    Closed { from: SocketAddr },
    /// A well-formed server query within the query limits, `len` bytes long. `queued` is its place in the queries'
    /// share of the queue.
    Query {
        from: SocketAddr,
        nonce: [u8; NONCE_LEN],
        len: usize,
        queued: OwnedSemaphorePermit,
    },
}

/// The UDP traffic of the game port since the last call, handshakes and closes included, server queries not.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Wire {
    pub in_bytes: u64,
    pub in_datagrams: u64,
    pub out_bytes: u64,
    pub out_datagrams: u64,
    /// (address, bytes, datagrams) of the game packets and voice frames sent to each connection.
    pub out_by_peer: Vec<(SocketAddr, u64, u64)>,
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
    // Shared with the voice relay, which seals its copies outside the table's lock.
    sealer: Arc<Sealer>,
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
    queued: Arc<Semaphore>,
    // Its share of the relay's queue.
    voice_queued: Arc<Semaphore>,
}

impl Connection {
    // Whether the loop heard of the connection: it then hears of its end too.
    fn heard(&self) -> bool {
        !matches!(self.state, State::Handshaken)
    }
}

struct Table {
    connections: HashMap<SocketAddr, Connection>,
    by_ip: HashMap<IpAddr, usize>,
    wire: Wire,
    out_by_peer: HashMap<SocketAddr, (u64, u64)>,
}

impl Table {
    fn remove(&mut self, addr: SocketAddr) {
        self.out_by_peer.remove(&addr);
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
    limits: Limits,
    dropped: AtomicU64,
    // Game packets the socket refused: after one, voice yields the socket for a while.
    refusals: AtomicU64,
    stop: AtomicBool,
    // The log said once that connections from this machine skip the limits per address.
    warned_local: AtomicBool,
    voice: VoiceShared,
}

/// The server loop's end of the listener.
pub struct Hub {
    inputs: mpsc::Receiver<Input>,
    shared: Arc<Shared>,
    socket: UdpSocket,
}

/// Starts the listener on the game `socket` for the holder of `identity`.
pub fn listen(identity: &Identity, socket: UdpSocket, limits: Limits) -> Result<Hub, String> {
    socket
        .set_read_timeout(Some(SWEEP))
        .map_err(|e| format!("the game socket: {e}"))?;
    crate::udp_send::never_wait(&socket).map_err(|e| format!("the game socket: {e}"))?;
    let reader = socket.try_clone().map_err(|e| format!("the game socket: {e}"))?;
    let relay = socket.try_clone().map_err(|e| format!("the game socket: {e}"))?;
    // Game packets and queries have shares of their own; the rest is room for one hello and one close of every
    // connection the table can hold, so the reader never waits to hand them over.
    let (tx, rx) = mpsc::channel(limits.queued_datagrams + QUEUED_QUERIES + 2 * limits.connections);
    let (voice_tx, voice_rx) = std::sync::mpsc::sync_channel(VOICE_QUEUE);
    let shared = Arc::new(Shared {
        table: Mutex::new(Table {
            connections: HashMap::new(),
            by_ip: HashMap::new(),
            wire: Wire::default(),
            out_by_peer: HashMap::new(),
        }),
        limits,
        dropped: AtomicU64::new(0),
        refusals: AtomicU64::new(0),
        stop: AtomicBool::new(false),
        warned_local: AtomicBool::new(false),
        voice: VoiceShared::default(),
    });
    let relay_shared = shared.clone();
    std::thread::Builder::new()
        .name("voice-relay".into())
        .spawn(move || voice::run(relay_shared, relay, voice_rx))
        .map_err(|e| format!("the voice relay: {e}"))?;
    let read = Reader {
        socket: reader,
        shared: shared.clone(),
        inputs: tx,
        responder: identity.game_responder(Instant::now()),
        inits: {
            let mut inits = IpBudget::new(HANDSHAKE_BURST, limits.handshakes_per_sec);
            inits.set_limit_local(limits.limit_local);
            inits
        },
        cookies: Shares::new(COOKIE_SHARES, COOKIE_SHARE, COOKIES_PER_SEC, Instant::now()),
        queries: QueryLimit::new(),
        queued_queries: Arc::new(Semaphore::new(QUEUED_QUERIES)),
        queued_datagrams: Arc::new(Semaphore::new(limits.queued_datagrams)),
        voice: voice_tx,
    };
    std::thread::Builder::new()
        .name("game-reader".into())
        .spawn(move || read.run())
        .map_err(|e| format!("the game socket's reader: {e}"))?;
    Ok(Hub {
        inputs: rx,
        shared,
        socket,
    })
}

impl Hub {
    /// What a connection brought next.
    pub async fn recv(&mut self) -> Option<Input> {
        self.inputs.recv().await
    }

    /// The address the listener is bound to.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// Seals `datagrams` for their connections and sends them, calling `sent` for each game packet that left. An
    /// address without a connection past its hello is skipped: its connection is gone, or the packet raced its hello.
    pub fn deliver(&self, datagrams: &[Datagram], sent: impl FnMut(SocketAddr, usize)) {
        let mut out: Vec<(Vec<u8>, SocketAddr, Option<usize>)> = Vec::new();
        {
            let mut table = self.shared.table.lock().expect("the game connection table");
            let now = Instant::now();
            for datagram in datagrams {
                for &to in &datagram.to {
                    let Some(connection) = table.connections.get_mut(&to) else {
                        continue;
                    };
                    match datagram.carriage {
                        Carriage::Datagram => {
                            if !matches!(connection.state, State::Answered(_) | State::Open) {
                                continue;
                            }
                            match connection.sealer.seal(Frame::Packet, &datagram.bytes) {
                                Some(sealed) => out.push((sealed, to, Some(datagram.bytes.len()))),
                                None => {
                                    self.shared.dropped.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                        Carriage::Hello => {
                            if connection.state != State::Asked {
                                continue;
                            }
                            if let Some(sealed) = connection.sealer.seal(Frame::Hello, &datagram.bytes) {
                                out.push((sealed, to, Some(datagram.bytes.len())));
                            }
                            connection.state = State::Answered(datagram.bytes.clone());
                            connection.since = now;
                            connection.answered = now;
                        }
                        Carriage::Close(code) => {
                            if let Some(sealed) = close(connection, code, &datagram.bytes, now) {
                                out.push((sealed, to, Some(datagram.bytes.len())));
                            }
                        }
                    }
                }
            }
        }
        self.send(&out, sent);
    }

    /// Whether the connection of `from` still waits for the loop's answer to its hello: a hello that waited in the queue
    /// past the answer deadline belongs to a connection already closed, and admits nobody.
    pub fn awaits_answer(&self, from: SocketAddr) -> bool {
        let table = self.shared.table.lock().expect("the game connection table");
        table.connections.get(&from).is_some_and(|c| c.state == State::Asked)
    }

    /// Lets the address of a connection whose `Closed` the loop has handled take a new connection once its close
    /// lingered. Called after the step of that `Closed`, so whatever the step sent for the old session never reaches a
    /// new connection.
    pub fn release(&self, from: SocketAddr) {
        let mut table = self.shared.table.lock().expect("the game connection table");
        if let Some(Connection {
            state: State::Closing { released, .. },
            ..
        }) = table.connections.get_mut(&from)
        {
            *released = true;
        }
    }

    /// Closes the connection of `to` with `code` and no reason; nothing when it is gone.
    pub fn close(&self, to: SocketAddr, code: CloseCode) {
        let sealed = {
            let mut table = self.shared.table.lock().expect("the game connection table");
            let Some(connection) = table.connections.get_mut(&to) else {
                return;
            };
            close(connection, code, &[], Instant::now())
        };
        if let Some(sealed) = sealed {
            self.send(&[(sealed, to, None)], |_, _| {});
        }
    }

    /// Sends the answer to a server query, if the socket takes it now.
    pub fn answer_query(&self, to: SocketAddr, answer: &[u8]) -> bool {
        crate::udp_send::send_one(&self.socket, answer, to)
    }

    /// Game packets that did not leave since the last call: the socket refused them, or they were too large.
    pub fn take_dropped(&self) -> u64 {
        self.shared.dropped.swap(0, Ordering::Relaxed)
    }

    /// The routes the voice relay follows from now on.
    pub fn publish_voice(&self, routes: Routes) {
        *self.shared.voice.routes.write().expect("the voice routes") = Arc::new(routes);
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
        let mut table = self.shared.table.lock().expect("the game connection table");
        let mut wire = std::mem::take(&mut table.wire);
        wire.out_by_peer = table
            .out_by_peer
            .drain()
            .map(|(addr, (bytes, datagrams))| (addr, bytes, datagrams))
            .collect();
        wire
    }

    /// Closes every connection the loop heard of with `shutdown`.
    pub fn shutdown(&self) {
        let out: Vec<(Vec<u8>, SocketAddr, Option<usize>)> = {
            let mut table = self.shared.table.lock().expect("the game connection table");
            let now = Instant::now();
            table
                .connections
                .iter_mut()
                .filter(|(_, connection)| connection.heard())
                .filter_map(|(&to, connection)| Some((close(connection, CloseCode::Shutdown, &[], now)?, to, None)))
                .collect()
        };
        self.send(&out, |_, _| {});
    }

    // Sends `out` on the game socket; `sent` hears of each game packet that left, with its payload's length.
    fn send(&self, out: &[(Vec<u8>, SocketAddr, Option<usize>)], mut sent: impl FnMut(SocketAddr, usize)) {
        if out.is_empty() {
            return;
        }
        let datagrams: Vec<(&[u8], SocketAddr)> = out.iter().map(|(bytes, to, _)| (bytes.as_slice(), *to)).collect();
        let mut left = vec![false; out.len()];
        // A refusal stops voice at once, so the room that frees while a game packet waits is the game packets'.
        crate::udp_send::send_all_waiting(
            &self.socket,
            &datagrams,
            GAME_SEND_WAIT,
            || {
                self.shared.refusals.fetch_add(1, Ordering::Relaxed);
            },
            |i| left[i] = true,
        );
        let mut table = self.shared.table.lock().expect("the game connection table");
        for ((bytes, to, payload), left) in out.iter().zip(left) {
            if !left {
                self.shared.dropped.fetch_add(1, Ordering::Relaxed);
                // Where the send did not tell of it (Linux), the drop stops voice too.
                if cfg!(target_os = "linux") {
                    self.shared.refusals.fetch_add(1, Ordering::Relaxed);
                }
                continue;
            }
            table.wire.out_bytes += bytes.len() as u64;
            table.wire.out_datagrams += 1;
            if let Some(len) = *payload {
                let peer = table.out_by_peer.entry(*to).or_default();
                peer.0 += bytes.len() as u64;
                peer.1 += 1;
                sent(*to, len);
            }
        }
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

// Closes `connection` from this end with `code` and `reason`: the sealed close to send, None when it was closing
// already. The loop knows of this end, so its address needs no release.
fn close(connection: &mut Connection, code: CloseCode, reason: &[u8], now: Instant) -> Option<Vec<u8>> {
    if matches!(connection.state, State::Closing { .. }) {
        return None;
    }
    let payload = close_payload(code, reason);
    let sealed = connection.sealer.seal(Frame::Close, &payload);
    connection.state = State::Closing {
        reply: Some(payload),
        released: true,
    };
    connection.since = now;
    sealed
}

fn is_query(datagram: &[u8]) -> bool {
    datagram.first() == Some(&QUERY_PACKET_ID) && datagram.get(1..5) == Some(&QUERY_MAGIC[..])
}

// The reader thread: the socket's only receiver, and the only user of the responder, so key work holds no lock.
struct Reader {
    socket: UdpSocket,
    shared: Arc<Shared>,
    inputs: mpsc::Sender<Input>,
    responder: Responder,
    inits: IpBudget,
    cookies: Shares,
    queries: QueryLimit,
    queued_queries: Arc<Semaphore>,
    queued_datagrams: Arc<Semaphore>,
    voice: std::sync::mpsc::SyncSender<VoiceIn>,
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
        // One byte more than a datagram may have, so a longer one shows as too long.
        let mut buf = [0u8; MAX_UDP_PAYLOAD + 1];
        let mut swept = Instant::now();
        while !self.shared.stop.load(Ordering::Relaxed) && !self.inputs.is_closed() {
            // A timeout, or an error a peer caused (a reset on Windows), only means nothing to read now.
            if crate::udp_send::wait_readable(&self.socket, SWEEP)
                && let Ok((len, from)) = self.socket.recv_from(&mut buf)
                && !self.datagram(&buf[..len], from)
            {
                return;
            }
            if swept.elapsed() >= SWEEP {
                swept = Instant::now();
                if !self.sweep(swept) {
                    return;
                }
            }
        }
    }

    // Handles one datagram; false once the loop is gone.
    fn datagram(&mut self, datagram: &[u8], from: SocketAddr) -> bool {
        if is_query(datagram) {
            self.query(datagram, from);
            return true;
        }
        if datagram.len() > MAX_UDP_PAYLOAD {
            return true;
        }
        let now = Instant::now();
        let mut out = Vec::new();
        let mut input = None;
        let mut voice = None;
        let next = {
            let mut table = self.shared.table.lock().expect("the game connection table");
            table.wire.in_bytes += datagram.len() as u64;
            table.wire.in_datagrams += 1;
            match table.connections.get_mut(&from) {
                Some(connection) => {
                    match established(connection, datagram, from, now, &self.queued_datagrams, &mut out) {
                        Outcome::Nothing => Next::Done,
                        Outcome::Input(found) => {
                            input = Some(found);
                            Next::Done
                        }
                        Outcome::Voice(frame) => {
                            voice = Some(frame);
                            Next::Done
                        }
                        Outcome::VoiceOverShare => {
                            self.shared.voice.counters.dropped_queue.fetch_add(1, Ordering::Relaxed);
                            Next::Done
                        }
                        Outcome::NotOurs => Next::Restart,
                    }
                }
                None => Next::Handshake,
            }
        };
        if !matches!(next, Next::Done) {
            self.handshake(datagram, from, now, matches!(next, Next::Restart), &mut out);
        }
        self.reply(&out, from);
        // A frame without a route takes no place in the queue. A full queue drops the frame: voice is lost before the
        // game traffic waits for it.
        if let Some(frame) = voice
            && self.shared.voice.admits(&frame)
            && self.voice.try_send(frame).is_err()
        {
            self.shared.voice.counters.dropped_queue.fetch_add(1, Ordering::Relaxed);
        }
        match input {
            // A game packet holds a place of the packets' share and a hello or a close has room of its own (see
            // `listen`), so this send never waits for the loop.
            Some(input) => self.inputs.blocking_send(input).is_ok(),
            None => true,
        }
    }

    // A server query: checked and charged before it takes a place in the queries' share of the queue. Anything else is
    // dropped without a word, as a full queue drops it.
    fn query(&mut self, datagram: &[u8], from: SocketAddr) {
        let Some(nonce) = read_query_request(datagram) else {
            return;
        };
        let Ok(queued) = self.queued_queries.clone().try_acquire_owned() else {
            return;
        };
        if self.queries.allow(from.ip(), Instant::now()) {
            let _ = self.inputs.try_send(Input::Query {
                from,
                nonce,
                len: datagram.len(),
                queued,
            });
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
                        sealer: Arc::new(connection.sealer),
                        opener: connection.opener,
                        binding: connection.binding,
                        state: State::Handshaken,
                        since: now,
                        first,
                        answer,
                        answered: now,
                        queued: Arc::new(Semaphore::new(QUEUED_PER_CONNECTION)),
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

    // Ends what overstayed: a handshake without a hello, a hello the loop did not answer, a close that lingered.
    fn sweep(&self, now: Instant) -> bool {
        let limits = self.shared.limits;
        let mut out = Vec::new();
        let mut closed = Vec::new();
        {
            let mut table = self.shared.table.lock().expect("the game connection table");
            let mut gone = Vec::new();
            for (&addr, connection) in table.connections.iter_mut() {
                let age = now.saturating_duration_since(connection.since);
                match &connection.state {
                    State::Handshaken if age >= limits.hello => gone.push(addr),
                    State::Asked if age >= limits.answer => {
                        if let Some(sealed) = close(connection, CloseCode::Busy, &[], now) {
                            out.push((sealed, addr));
                        }
                        // The loop heard of it, so it hears of its end and releases the address.
                        if let State::Closing { released, .. } = &mut connection.state {
                            *released = false;
                        }
                        closed.push(addr);
                    }
                    State::Closing { released: true, .. } if age >= limits.linger => gone.push(addr),
                    _ => {}
                }
            }
            for addr in gone {
                table.remove(addr);
            }
        }
        for (sealed, to) in &out {
            crate::udp_send::send_one(&self.socket, sealed, *to);
        }
        closed
            .into_iter()
            .all(|from| self.inputs.blocking_send(Input::Closed { from }).is_ok())
    }

    fn reply(&self, out: &[Vec<u8>], to: SocketAddr) {
        let (mut bytes, mut datagrams) = (0, 0);
        for datagram in out {
            if crate::udp_send::send_one(&self.socket, datagram, to) {
                bytes += datagram.len() as u64;
                datagrams += 1;
            }
        }
        if datagrams > 0 {
            let mut table = self.shared.table.lock().expect("the game connection table");
            table.wire.out_bytes += bytes;
            table.wire.out_datagrams += datagrams;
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
enum Outcome {
    Nothing,
    /// It brings this for the loop.
    Input(Input),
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
    queued_datagrams: &Arc<Semaphore>,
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
            && let Some(sealed) = connection.sealer.seal(Frame::Close, reply)
        {
            out.push(sealed);
        }
        return Outcome::Nothing;
    }
    match frame {
        Frame::Hello => match &connection.state {
            State::Handshaken => {
                connection.state = State::Asked;
                connection.since = now;
                connection.answer = Vec::new();
                Outcome::Input(Input::Hello {
                    from,
                    binding: connection.binding,
                    bytes: payload,
                })
            }
            // A client that did not get the answer asks again every `RESEND`; more often gets nothing.
            State::Answered(hello) => {
                if now.saturating_duration_since(connection.answered) >= RESEND / 2
                    && let Some(sealed) = connection.sealer.seal(Frame::Hello, hello)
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
            // Over its share or the share of all game packets the datagram is dropped, as a congested link would lose it.
            let Ok(queued) = connection.queued.clone().try_acquire_owned() else {
                return Outcome::Nothing;
            };
            let Ok(room) = queued_datagrams.clone().try_acquire_owned() else {
                return Outcome::Nothing;
            };
            Outcome::Input(Input::Datagram {
                from,
                bytes: Bytes::from(payload),
                queued,
                room,
            })
        }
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
            connection.state = State::Closing {
                reply: None,
                released: !heard,
            };
            connection.since = now;
            if heard {
                Outcome::Input(Input::Closed { from })
            } else {
                Outcome::Nothing
            }
        }
    }
}

#[cfg(test)]
mod tests;
