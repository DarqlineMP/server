//! Authoritative session, the decision layer: owns the `Roster` and decides what to send for inbound packets and
//! timeouts. `handle` / `tick` return `Send`s without touching a socket, so the rules are testable without transport.
//! State lives in the roster; this layer goes through its domain methods, never raw fields.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use tracing::{info, warn};

use crate::bans::BanList;
use crate::clock::ClockPolicy;
use crate::event::GameEvent;
use crate::event::PendingEnd;
use crate::event::{
    ColshapeEntity, PlayerDeath, PlayerInteriorChange, PlayerKeyChange, PlayerStateChange, PlayerVehicleChange,
    ServerEvent,
};
use crate::event::{EditEvent, EditEventKind};
use crate::handshake::Handshake;
use crate::identity::Identity;
use crate::ids::{ActorId, PlayerId, VehicleId, WorldWeaponId};
pub use dlmp_game::CloseCode;

use crate::protocol::{
    BINDING_LEN, CONNECT_REJECT_TEXT_LEN, CREDENTIAL_KEY_LEN, ConnectRefusal, HelloCredential, Inbound, NAME_LEN,
    Outbound, PASSWORD_PROOF_LEN, PROTOCOL_VERSION, password_proof_ok,
};
use crate::roster::{Roster, ServerDeath, TickPart};
use crate::sdk::ServerApi;
pub use crate::send::Send;
use crate::spawn::SpawnPolicy;
use crate::text::{name_str, password_ok, reject_text, valid_name};

mod control;
mod inbound;
mod voice;

// The pass over the players' life states and interiors runs at most this often: at the server's step of 20 per second, a
// change and its reversal within one raise nothing.
const PLAYER_CHANGES_INTERVAL: Duration = Duration::from_millis(50);

#[cfg(not(test))]
fn derive_password_key(password: &str, server_key: &[u8; 32]) -> [u8; PASSWORD_PROOF_LEN] {
    crate::protocol::password_key(password.as_bytes(), server_key)
}

// The tests share one derivation per password and key across the run: it is slow on purpose.
#[cfg(test)]
fn derive_password_key(password: &str, server_key: &[u8; 32]) -> [u8; PASSWORD_PROOF_LEN] {
    crate::test_support::password_key(password, server_key)
}

/// The `ClientHello` of a game connection, with the binding of the connection it came on: what its proofs cover.
#[derive(Debug, Clone, Copy)]
pub struct Hello {
    pub version: u16,
    pub name: [u8; NAME_LEN],
    pub binding: [u8; BINDING_LEN],
    pub password_proof: [u8; PASSWORD_PROOF_LEN],
    pub credential: HelloCredential,
}

impl Hello {
    /// The hello of `packet` on the connection of `binding`; None for any other packet.
    pub fn new(packet: &Inbound, binding: [u8; BINDING_LEN]) -> Option<Hello> {
        let &Inbound::ClientHello {
            version,
            name,
            password_proof,
            credential,
        } = packet
        else {
            return None;
        };
        Some(Hello {
            version,
            name,
            binding,
            password_proof,
            credential,
        })
    }
}

// A new connection the core would admit: its accepted name, and the connection holding that name it replaces.
struct Admission {
    name: String,
    replaces: Option<SocketAddr>,
}

// A core refusal of a new connection: the fields of its `ConnectReject`.
struct Refusal {
    reason: ConnectRefusal,
    text: [u8; CONNECT_REJECT_TEXT_LEN],
    ban_seconds: u32,
}

// What a connection the auth resource never decided on is told.
const AUTH_TIMEOUT_TEXT: &str = "Login timed out.";

/// Who answers a `ClientHello`, decided before `Session::client_hello` sees it.
#[derive(Debug, PartialEq)]
pub enum HelloGate {
    /// The gamemode's `player_connecting` first, for this accepted name.
    Gamemode(String),
    /// Nobody: the connection is closed without a refusal (another revision, over the attempt limit, a hello on a
    /// connection that already has a session).
    Close(CloseCode),
    /// The core's refusal, decided here once: a ban that ends before `Session::client_hello` must not let the connection
    /// past `player_connecting`.
    Refuse(Box<Send>),
}

/// How a datagram of `datagrams` reaches its connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carriage {
    /// A game packet of the connection.
    Datagram,
    /// A latest-wins frame of the player or vehicle `subject` names, relayed to its viewers: a newer frame of the same
    /// subject takes the place of one still waiting for its connection's datagram, and the transport sends frames after
    /// the rest and drops them first when the socket has no room (ADR 0112).
    Frame { subject: u64 },
    /// The answer to the hello: `ServerHello`.
    Hello,
    /// The reason of the connection's close with this code: `ConnectReject` or `KickNotify`.
    Close(CloseCode),
}

impl Carriage {
    fn of(packet: &Outbound) -> Carriage {
        match packet {
            Outbound::ServerHello { .. } => Carriage::Hello,
            Outbound::ConnectReject { .. } => Carriage::Close(CloseCode::Refused),
            Outbound::KickNotify { .. } => Carriage::Close(CloseCode::Kicked),
            Outbound::RemotePlayerSync { id, .. } => Carriage::Frame {
                subject: u64::from(*id),
            },
            Outbound::RemoteVehicleFrame { vehicle_id, .. } => Carriage::Frame {
                subject: 1 << 32 | u64::from(*vehicle_id),
            },
            _ => Carriage::Datagram,
        }
    }

    pub fn is_frame(self) -> bool {
        matches!(self, Carriage::Frame { .. })
    }
}

/// One datagram for the wire and every address it goes to.
#[derive(Debug, PartialEq)]
pub struct Datagram {
    pub bytes: Vec<u8>,
    pub to: Vec<SocketAddr>,
    pub carriage: Carriage,
}

/// The datagrams of `sends`, in order: each packet encoded once for all its recipients, except that the reliable packets
/// of one recipient's bundle (one `event_id`) travel as one `ReliableBundle` in the place of the first (ADR 0007).
pub fn datagrams(sends: &[Send]) -> Vec<Datagram> {
    // One datagram to be: a lone packet, or the packets of one bundle so far.
    struct Part {
        event_id: Option<u32>,
        packets: Vec<Vec<u8>>,
        to: Vec<SocketAddr>,
        carriage: Carriage,
    }
    let mut parts: Vec<Part> = Vec::with_capacity(sends.len());
    let mut bundles: HashMap<(SocketAddr, u32), usize> = HashMap::new();
    for send in sends {
        let bytes = send.packet.encode();
        match (send.packet.event_id(), send.to.as_slice()) {
            (Some(event_id), &[addr]) => match bundles.entry((addr, event_id)) {
                Entry::Occupied(at) => parts[*at.get()].packets.push(bytes),
                Entry::Vacant(at) => {
                    at.insert(parts.len());
                    parts.push(Part {
                        event_id: Some(event_id),
                        packets: vec![bytes],
                        to: vec![addr],
                        carriage: Carriage::Datagram,
                    });
                }
            },
            _ => parts.push(Part {
                event_id: None,
                packets: vec![bytes],
                to: send.to.clone(),
                carriage: Carriage::of(&send.packet),
            }),
        }
    }
    parts
        .into_iter()
        .map(|mut part| Datagram {
            bytes: match part.event_id {
                Some(event_id) if part.packets.len() > 1 => Outbound::encode_bundle(event_id, &part.packets),
                _ => part.packets.swap_remove(0),
            },
            to: part.to,
            carriage: part.carriage,
        })
        .collect()
}

/// The authoritative game session.
pub struct Session {
    roster: Roster,
    handshake: Handshake,
    // What the proofs of a Hello are bound to, and the audience of web auth assertions. A session starts with a key of
    // its own; the server gives it the one from its key file.
    identity: Identity,
    // Game connections the transport closes after the step, without a packet: their session ended or never began.
    closing: Vec<(SocketAddr, CloseCode)>,
    // The roster's password and its proof key: the derivation is slow on purpose, so it runs once per password.
    password_key: Option<(String, [u8; PASSWORD_PROOF_LEN])>,
    bans: BanList,
    // The role definitions and who holds them (ADR 0132).
    roles: crate::roles::RoleBook,
    // Server-owned spawn policy (ADR 0012): selects the spawn point for both connect and
    // respawn. A server-domain decision, separate from the wire grant that carries it.
    spawn: SpawnPolicy,
    // Server-owned global clock policy: frozen (default noon) or running at a server rate. Drives the
    // ServerHello time, the connect RunClock for a running clock, and the periodic resync in `tick`.
    clock: ClockPolicy,
    // When the running clock was last resynced to all clients. Seeded to `now` so the first resync
    // fires one interval after startup, not immediately.
    // The last pass over the players' life states and interiors.
    last_player_changes: Option<Instant>,
    // Whether the last delivery pass left events for the next one (logged once when that starts).
    event_backlog: bool,
    // What ServerHello announces for the client files; never 0.
    client_files_port: u16,
    // What ServerHello announces for the secure control channel; never 0.
    control_port: u16,
    control: crate::control::Channel,
    voice: crate::voice::Voice,
    // How long a new connection waits in PreAuth for the auth resource; None is guest mode, joining at once (ADR 0052).
    auth_timeout: Option<Duration>,
    // Connections whose packets wait in the server loop's inbox, as the loop saw before the tick.
    inbound_waiting: HashSet<SocketAddr>,
    // In-game console lines (`/rcon`) the server loop runs after the step.
    player_console: Vec<PlayerConsoleLine>,
}

/// A player's in-game console line (`/rcon <line>`), for the server loop to run in the player's name (ADR 0132).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerConsoleLine {
    pub issuer: crate::sdk::Issuer,
    pub line: String,
}

impl Session {
    /// A session whose first step time is `now` (ADR 0046).
    pub fn new(now: Instant) -> Self {
        Self {
            roster: Roster::new(now),
            handshake: Handshake::new(now),
            closing: Vec::new(),
            identity: Identity::generate().expect("the OS random source is required to start the server"),
            password_key: None,
            bans: BanList::in_memory(),
            roles: crate::roles::RoleBook::default(),
            spawn: SpawnPolicy::new(),
            clock: ClockPolicy::new(now),
            last_player_changes: None,
            event_backlog: false,
            client_files_port: crate::config::DEFAULT_GAME_PORT,
            control_port: crate::config::DEFAULT_GAME_PORT,
            control: crate::control::Channel::default(),
            voice: crate::voice::Voice::default(),
            auth_timeout: None,
            inbound_waiting: HashSet::new(),
            player_console: Vec::new(),
        }
    }

    /// Replaces the identity (the one the server loaded from its key file at start).
    pub fn set_identity(&mut self, identity: Identity) {
        self.identity = identity;
        self.password_key = None;
        self.proof_key();
    }

    /// The server identity: what the handshake proofs are bound to and, through the server loop, what signs the query
    /// answers.
    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    /// Slots held: the players, spawned or not, and the connections waiting for the auth resource.
    pub fn occupied_slots(&self) -> usize {
        self.roster.occupied_slots()
    }

    /// Makes every new connection wait in PreAuth for the auth resource's decision, for at most `timeout`; None lets
    /// everyone join at once (the config's `[auth]`).
    pub fn set_auth(&mut self, timeout: Option<Duration>) {
        self.auth_timeout = timeout;
    }

    /// The auth sites of the config (ADR 0055): what the auth resource's login screen may reach and whose JWTs count.
    pub fn set_auth_providers(&mut self, providers: Vec<crate::web_auth::Provider>) {
        self.roster.set_auth_providers(providers);
    }

    /// Whether new connections wait for an auth resource.
    pub fn auth_required(&self) -> bool {
        self.auth_timeout.is_some()
    }

    /// The refusal of a new connection while the configured auth resource is not running.
    pub fn refuse_auth_unavailable(&mut self, from: SocketAddr, name: &[u8; NAME_LEN]) -> Send {
        self.refusal_send(
            from,
            name,
            Refusal {
                reason: ConnectRefusal::AuthUnavailable,
                text: [0; CONNECT_REJECT_TEXT_LEN],
                ban_seconds: 0,
            },
        )
    }

    // The `ConnectReject` of `refusal`, the reason the connection is closed with.
    fn refusal_send(&mut self, from: SocketAddr, name: &[u8; NAME_LEN], refusal: Refusal) -> Send {
        warn!(%from, name = ?name_str(name), "ClientHello rejected: {:?}", refusal.reason);
        Send::one(
            from,
            Outbound::ConnectReject {
                reason: refusal.reason,
                text: refusal.text,
                ban_seconds: refusal.ban_seconds,
            },
        )
    }

    // The credential of a new connection's Hello: its key, None without one; Err when the proof does not verify for this
    // server and connection. Checked after the attempt limit: verifying costs.
    fn check_credential(&self, hello: &Hello) -> Result<Option<[u8; CREDENTIAL_KEY_LEN]>, ()> {
        if !hello.credential.present() {
            return Ok(None);
        }
        if !hello.credential.verify(&self.identity.public_key(), &hello.binding) {
            return Err(());
        }
        Ok(Some(hello.credential.key))
    }

    /// Queues the in-game console line of player `id` for the server loop, in the name of the player as it is now;
    /// nothing when no player has the id.
    pub fn queue_player_console(&mut self, id: PlayerId, line: &str) {
        if let Some(issuer) = self.api().player_issuer(id) {
            self.player_console.push(PlayerConsoleLine {
                issuer,
                line: line.to_string(),
            });
        }
    }

    /// The in-game console lines queued since the last call, oldest first.
    pub fn take_player_console(&mut self) -> Vec<PlayerConsoleLine> {
        std::mem::take(&mut self.player_console)
    }

    /// The game connections to close without a packet since the last call, with their codes: sessions that ended (a
    /// timeout, a stuck lane, a removal that sent nothing) and hellos that get no session.
    pub fn take_closing(&mut self) -> Vec<(SocketAddr, CloseCode)> {
        self.closing.extend(
            self.roster
                .take_ended()
                .into_iter()
                .map(|addr| (addr, CloseCode::Ended)),
        );
        std::mem::take(&mut self.closing)
    }

    /// Replaces the ban list (the one the server loaded from its file at start).
    pub fn set_bans(&mut self, bans: BanList) {
        self.bans = bans;
    }

    /// Replaces the role definitions and who holds them (the configuration's and those the server loaded from its file
    /// at start).
    pub fn set_roles(&mut self, roles: crate::roles::RoleBook) {
        self.roles = roles;
    }

    /// The TCP port of the client files that `ServerHello` announces (the server config's). Panics on 0.
    pub fn set_client_files_port(&mut self, port: u16) {
        assert_ne!(port, 0, "the client files port is 1..65535");
        self.client_files_port = port;
    }

    /// Limits new connections to `max` slots (the server config's `max_players`). Panics outside `1..=MAX_PLAYERS`.
    pub fn set_max_players(&mut self, max: usize) {
        self.roster.set_max_players(max);
    }

    /// Slots open to connections.
    pub fn max_players(&self) -> usize {
        self.roster.max_players()
    }

    /// Limits the connections one address may hold (the server config's `max_connections_per_ip`); loopback is
    /// exempt. Panics outside `1..=MAX_PLAYERS`.
    pub fn set_max_connections_per_ip(&mut self, max: usize) {
        self.roster.set_max_connections_per_ip(max);
    }

    /// Gives connections from this machine (loopback) the per-address limits of any other (the server config's
    /// `limit_local_connections`).
    pub fn set_limit_local_connections(&mut self, limit_local: bool) {
        self.roster.set_limit_local(limit_local);
        self.handshake.set_limit_local(limit_local);
    }

    /// Sets how many new connections one address may try per minute after the first few (the server config's
    /// `connection_attempts_per_minute`); loopback is exempt. Panics outside
    /// `1..=MAX_CONNECTION_ATTEMPTS_PER_MINUTE`.
    pub fn set_connection_attempts_per_minute(&mut self, per_minute: u32) {
        self.handshake.set_attempts_per_minute(per_minute);
    }

    /// Sets the server password (the config's `password`), checked by `password_ok`; None lets everyone in.
    pub fn set_password(&mut self, password: Option<String>) {
        debug_assert!(password.as_deref().is_none_or(password_ok));
        self.roster.set_password(password);
        self.proof_key(); // at start, not on the first join
    }

    // The key proofs of the current password are checked with; a password changed through the API is derived here, on
    // the first Hello after the change.
    fn proof_key(&mut self) -> Option<[u8; PASSWORD_PROOF_LEN]> {
        let password = self.roster.password()?;
        if self.password_key.as_ref().is_none_or(|(known, _)| known != password) {
            let key = derive_password_key(password, &self.identity.public_key());
            self.password_key = Some((password.to_owned(), key));
        }
        self.password_key.as_ref().map(|(_, key)| *key)
    }

    /// Whether joining needs the server password (what the query answer says).
    pub fn password_required(&self) -> bool {
        self.roster.password().is_some()
    }

    // `admission`, with a wrong password charged to the address.
    fn check_new_connection(&mut self, hello: &Hello, from: SocketAddr) -> Result<Admission, Refusal> {
        let checked = self.admission(hello, from);
        if checked
            .as_ref()
            .is_err_and(|refusal| refusal.reason == ConnectRefusal::WrongPassword)
        {
            self.handshake.charge_password(from.ip(), self.roster.now());
        }
        checked
    }

    // Whether a new connection may have a slot, as far as the core decides, or the refusal. A banned address learns
    // nothing else, and one without the server password nothing past it; over its limit of wrong passwords no password is
    // checked. A holder of the name is replaced only when its Hello proved the key this one claims (ADR 0111); this proof
    // is verified later, after the attempt limit, and before anything is replaced.
    fn admission(&mut self, hello: &Hello, from: SocketAddr) -> Result<Admission, Refusal> {
        if let Some(ban) = self.bans.active(from.ip(), self.roster.unix_now()) {
            return Err(Refusal {
                reason: ConnectRefusal::Banned,
                text: reject_text(&ban.reason).unwrap_or_default(),
                ban_seconds: ban.seconds_left.map_or(0, |s| u32::try_from(s).unwrap_or(u32::MAX)),
            });
        }
        let core = |reason| Refusal {
            reason,
            text: [0; CONNECT_REJECT_TEXT_LEN],
            ban_seconds: 0,
        };
        if self.roster.password().is_some() {
            let now = self.roster.now();
            if let Some(wait) = self.handshake.password_wait(from.ip(), now) {
                return Err(Refusal {
                    reason: ConnectRefusal::PasswordAttempts,
                    text: [0; CONNECT_REJECT_TEXT_LEN],
                    ban_seconds: wait,
                });
            }
            let key = self.proof_key().expect("the server has a password");
            let server_key = self.identity.public_key();
            if !password_proof_ok(&key, &server_key, &hello.binding, &hello.password_proof) {
                return Err(core(ConnectRefusal::WrongPassword));
            }
        }
        let name = valid_name(&hello.name).ok_or(core(ConnectRefusal::InvalidName))?;
        let replaces = match self.roster.name_holder(from, &name) {
            None => None,
            Some(holder)
                if hello.credential.present() && self.roster.credential_at(holder) == Some(hello.credential.key) =>
            {
                Some(holder)
            }
            Some(_) => return Err(core(ConnectRefusal::NameTaken)),
        };
        if self.roster.ip_at_limit(from.ip(), replaces) {
            return Err(core(ConnectRefusal::TooManyConnections));
        }
        if self.roster.is_full(replaces) {
            return Err(core(ConnectRefusal::ServerFull));
        }
        Ok(Admission { name, replaces })
    }

    /// Ends the session holding the name of `from`'s hello when that session proved the device credential this hello
    /// proves (ADR 0111): a player leaves with reason `replaced`, a connection in PreAuth ends for the auth resource with
    /// the same reason, and its connection closes with `ended`. The last step before the hello takes its slot, after every
    /// check and `player_connecting`; the departure must reach the resources before `client_hello`, which takes only a
    /// free name.
    pub fn take_over(&mut self, hello: &Hello, from: SocketAddr) -> Vec<Send> {
        let name = valid_name(&hello.name);
        if name.is_none_or(|name| self.roster.name_holder(from, &name).is_none()) {
            return vec![];
        }
        // Uncharged: `client_hello` checks this hello again and charges a wrong password once.
        let Ok(Admission {
            replaces: Some(holder), ..
        }) = self.admission(hello, from)
        else {
            return vec![];
        };
        if !matches!(self.check_credential(hello), Ok(Some(_))) {
            return vec![];
        }
        info!(%from, %holder, name = ?name_str(&hello.name), "ClientHello proves the credential of the session holding its name - that session ends");
        if self.roster.is_pending(holder) {
            self.roster.end_pending(holder, PendingEnd::Replaced);
            return vec![];
        }
        match self.roster.replace(holder) {
            Some((id, player_token)) => self.leave_sends(id, player_token),
            None => vec![],
        }
    }

    /// Who answers a `ClientHello`. The gamemode hears only of a connection the core would admit, at a limited rate per
    /// IP.
    pub fn hello_gate(&mut self, hello: &Hello, from: SocketAddr) -> HelloGate {
        if hello.version != PROTOCOL_VERSION {
            warn!(%from, "ClientHello of version {}, the server speaks {PROTOCOL_VERSION}", hello.version);
            return HelloGate::Close(CloseCode::Version);
        }
        // The transport holds one connection per address and ends its session before another one can say hello.
        if self.roster.is_registered(from) {
            warn!(%from, "ClientHello from an address that already has a session");
            return HelloGate::Close(CloseCode::ProtocolError);
        }
        let admission = match self.check_new_connection(hello, from) {
            Ok(admission) => admission,
            Err(refusal) => return HelloGate::Refuse(Box::new(self.refusal_send(from, &hello.name, refusal))),
        };
        if !self.handshake.allow_attempt(from.ip(), self.roster.now()) {
            warn!(%from, "ClientHello over the connection attempt limit - closed");
            return HelloGate::Close(CloseCode::Busy);
        }
        if self.check_credential(hello).is_ok() {
            return HelloGate::Gamemode(admission.name);
        }
        // A bad proof of the holder's key is refused like any other key, so a refusal never tells whose key it is.
        let reason = if admission.replaces.is_some() {
            ConnectRefusal::NameTaken
        } else {
            ConnectRefusal::InvalidCredential
        };
        let refusal = Refusal {
            reason,
            text: [0; CONNECT_REJECT_TEXT_LEN],
            ban_seconds: 0,
        };
        HelloGate::Refuse(Box::new(self.refusal_send(from, &hello.name, refusal)))
    }

    /// Closes the connection of `from` without a packet once the step ends.
    pub fn close(&mut self, from: SocketAddr, code: CloseCode) {
        self.closing.push((from, code));
    }

    /// The `player_connecting` refusal of `from`, with the handler's reason if it fits the packet.
    pub fn refuse_connecting(&mut self, from: SocketAddr, name: &[u8; NAME_LEN], reason: Option<&str>) -> Send {
        warn!(%from, "ClientHello refused by the gamemode: {reason:?}");
        let text = reason.and_then(|r| {
            let field = reject_text(r);
            if field.is_none() {
                warn!("[NET] refusal reason {r:?} dropped: printable and up to {CONNECT_REJECT_TEXT_LEN} bytes only");
            }
            field
        });
        self.refusal_send(
            from,
            name,
            Refusal {
                reason: ConnectRefusal::Gamemode,
                text: text.unwrap_or_default(),
                ban_seconds: 0,
            },
        )
    }

    /// Settles the hits nobody reported on, prunes timed-out and stuck connections (announcing each departure), then runs
    /// the world's own step (`Roster::step_world`) with the streaming of every viewer.
    pub fn tick(&mut self) -> Vec<Send> {
        self.tick_with(TickPart::WHOLE)
    }

    /// `tick` with the streaming of the viewers of `part` only: the first part of the server loop's tick (ADR 0035).
    pub(crate) fn tick_with(&mut self, part: TickPart) -> Vec<Send> {
        let now = self.roster.now();
        let mut sends = Vec::new();
        self.control_tick();
        self.roster.settle_quiet_hits(now);
        // A connection whose packets still wait for the loop is neither silent nor stuck: they may hold its
        // acknowledgements, and the server's own backlog is no fault of the peer.
        let waiting = std::mem::take(&mut self.inbound_waiting);
        for (addr, end) in self.roster.prune_pending(|addr| waiting.contains(addr)) {
            if end == PendingEnd::AuthTimeout {
                info!(%addr, "PreAuth timed out - the auth resource gave no decision");
                sends.push(Send::kick(addr, AUTH_TIMEOUT_TEXT));
            }
        }
        for (_addr, id, token) in self.roster.prune(|addr| waiting.contains(addr)) {
            sends.extend(self.leave_sends(id, token));
        }
        // Tear down connections whose reliable lane is stuck: a dead link CLIENT_TIMEOUT misses because other packets refresh
        // liveness. Same leave path as a timeout, distinct log reason.
        for (_addr, id, token) in self.roster.prune_stuck_reliable(|addr| waiting.contains(addr)) {
            warn!(id, "reliable lane stuck - disconnecting (peer not acking)");
            sends.extend(self.leave_sends(id, token));
        }
        sends.extend(self.roster.step_world(&self.clock, part));
        sends.extend(self.api().step_shops());
        // The tick anchors the wall clock anew after `set_now`, which may move the step's unix second.
        self.api().expire_roles();
        sends
    }

    /// The streaming of the viewers of `part`: every other part of the server loop's tick (ADR 0035).
    pub(crate) fn stream_part(&mut self, part: TickPart) -> Vec<Send> {
        self.roster.stream_changes(part)
    }

    /// A keepalive to every connection, each with its own nonce and round trip, and the ping of the rows its open player
    /// list shows. After `tick`, so a client it just removed hears silence.
    pub fn keepalive(&mut self) -> Vec<Send> {
        let mut out = self.roster.keepalives();
        out.extend(self.roster.list_pings());
        out
    }

    /// The connections whose packets wait in the server loop's inbox, for the next `tick`.
    pub fn note_inbound_waiting(&mut self, waiting: HashSet<SocketAddr>) {
        self.inbound_waiting = waiting;
    }

    /// While the server loop is behind, each viewer gets one in `share` of a subject's frames from now on (1: all).
    pub fn set_frame_share(&mut self, share: u32) {
        self.roster.set_frame_share(share);
    }

    /// Reliable event-lane resend tick (ADR 0007). Driven on a faster cadence than `tick`; the
    /// interval is only the wakeup granularity — each pending event is resent strictly once its age
    /// reaches the RTO. Returns one `Send` per due resend (per-recipient stream, so per-addr packets).
    pub fn reliable_tick(&mut self) -> Vec<Send> {
        self.roster.reliable_resends().into_iter().collect()
    }

    /// Every connection's reliable lane counters since the previous call (`perf`), gathered on `reliable_tick`.
    pub fn take_lane_stats(&mut self) -> crate::perf::LaneStats {
        self.roster.take_lane_stats()
    }

    /// Whether `addr` holds a connection, a player or one waiting for the auth resource (`perf`).
    pub fn is_connection(&self, addr: &SocketAddr) -> bool {
        self.roster.is_connection(addr)
    }

    /// Live connections and entities (`perf`); the resource fields stay zero for the resource host to fill.
    pub fn census(&self) -> crate::perf::Census {
        self.roster.census()
    }

    /// Opens a server step: every decision until the next call reads `now` (ADR 0046), and the roles that ended by then
    /// are taken away before any of them (ADR 0132). Only the server loop calls it.
    pub fn set_now(&mut self, now: Instant) {
        self.roster.set_now(now);
        self.api().expire_roles();
    }

    /// Ends every connection's open reliable bundle: the sends produced so far are being handed to the wire, and a later
    /// event must not join a bundle that already left (ADR 0007).
    pub fn seal_reliable(&mut self) {
        self.roster.seal_reliable();
    }

    /// The wall clock read `unix` seconds at `at`: the server loop anchors it at the start and every tick, and the
    /// steps date in unix seconds from it.
    pub fn set_wall_clock(&mut self, at: Instant, unix: u64) {
        self.roster.set_wall_clock(at, unix);
    }

    /// The time of the current step.
    pub fn now(&self) -> Instant {
        self.roster.now()
    }

    /// The calendar of the current step in unix seconds.
    #[cfg(test)]
    pub(crate) fn unix_now(&self) -> u64 {
        self.roster.unix_now()
    }

    /// Moves the step time forward, as the server loop would between steps.
    #[cfg(test)]
    pub(crate) fn advance(&mut self, by: Duration) {
        let now = self.now() + by;
        self.set_now(now);
    }

    /// The server-domain facade (ADR 0009). Operator commands and the Lua resources
    /// act and look up through this — NOT through `Session`/`Roster` internals. Borrows the
    /// roster transiently; `Session::handle`/`tick` remain the separate inbound wire-decision plane.
    pub fn api(&mut self) -> ServerApi<'_> {
        ServerApi::new(
            &mut self.roster,
            &mut self.spawn,
            &mut self.clock,
            &mut self.bans,
            &mut self.roles,
            &mut self.control,
            &mut self.voice,
        )
    }

    /// The next event for the resources (ADR 0048) with the step it was raised in, oldest first; None once the stream is
    /// empty. An event whose source went after it was raised is dropped here (docs/scripting/elements.md §Events with a
    /// removed source); a taken `player_disconnect` frees its player's id slot.
    pub fn next_event(&mut self) -> Option<(Instant, GameEvent)> {
        loop {
            let (at, mut event) = self.roster.events_mut().pop_entry()?;
            if self.still_live(&mut event) {
                self.taken(&event);
                return Some((at, event));
            }
        }
    }

    /// Whether events wait in the stream.
    pub fn has_events(&self) -> bool {
        !self.roster.events().is_empty()
    }

    /// Records whether a delivery pass left events for the next one; true when that has just started, so it is logged
    /// once.
    pub fn note_event_backlog(&mut self, backlogged: bool) -> bool {
        let started = backlogged && !self.event_backlog;
        self.event_backlog = backlogged;
        started
    }

    // A vehicle, object, checkpoint, world marker or colshape removed after the event was raised takes the event with it (their ids
    // are never reused); a syncer change names only the players still here.
    fn still_live(&self, event: &mut GameEvent) -> bool {
        match event {
            GameEvent::VehicleRespawn(vehicle) => self.roster.vehicle(vehicle.0).is_some(),
            GameEvent::VehicleSyncer(change) => {
                let here = |id: &PlayerId| self.roster.addr_of(id.0).is_some();
                change.syncer = change.syncer.filter(here);
                change.previous = change.previous.filter(here);
                self.roster.vehicle(change.vehicle.0).is_some()
            }
            GameEvent::ObjectMoveEnd(object) => self.roster.object_exists(object.0),
            GameEvent::Auth(pending) => self.roster.pending(pending.id.0, pending.token).is_some(),
            GameEvent::AuthIdentity(identity) => self.roster.pending(identity.id.0, identity.token).is_some(),
            GameEvent::AuthRequest(request) => self
                .roster
                .control_binding(request.id.0)
                .is_some_and(|b| b.token == request.token),
            GameEvent::Checkpoint(crossing) => self.roster.checkpoint_player(crossing.checkpoint.0).is_some(),
            GameEvent::WorldMarker(crossing) => self.roster.world_marker_spec(crossing.marker.0).is_some(),
            GameEvent::Colshape(crossing) => {
                self.roster.colshape_exists(crossing.colshape.0)
                    && match crossing.entity {
                        ColshapeEntity::Player(id) => self.roster.addr_of(id.0).is_some(),
                        ColshapeEntity::Vehicle(id) => self.roster.vehicle(id.0).is_some(),
                    }
            }
            _ => true,
        }
    }

    fn taken(&mut self, event: &GameEvent) {
        if let GameEvent::Lifecycle(ServerEvent::PlayerDisconnected { id, .. }) = event {
            self.roster.free_slot(id.0);
        }
    }

    /// The events waiting in the stream, oldest first.
    #[cfg(test)]
    pub(crate) fn waiting_events(&self) -> impl Iterator<Item = &GameEvent> {
        self.roster.events().iter()
    }

    /// Takes the events `pick` claims, oldest first, as `next_event` would hand them out; the rest stay in order.
    #[cfg(test)]
    pub(crate) fn take_events<T>(&mut self, mut pick: impl FnMut(GameEvent) -> Result<T, GameEvent>) -> Vec<T> {
        let mut taken = Vec::new();
        let mut kept = Vec::new();
        while let Some((at, mut event)) = self.roster.events_mut().pop_entry() {
            if !self.still_live(&mut event) {
                continue;
            }
            let disconnect = match &event {
                GameEvent::Lifecycle(ServerEvent::PlayerDisconnected { id, .. }) => Some(id.0),
                _ => None,
            };
            match pick(event) {
                Ok(t) => {
                    if let Some(id) = disconnect {
                        self.roster.free_slot(id);
                    }
                    taken.push(t);
                }
                Err(event) => kept.push((at, event)),
            }
        }
        for (at, event) in kept {
            self.roster.events_mut().push(at, event);
        }
        taken
    }

    /// Writes the changes of the players' life states and interiors since the last pass into the stream, key releases a
    /// freeze or death left owed ahead of them. A pass walks every player and vehicle and a step may run it, so it runs at
    /// most every PLAYER_CHANGES_INTERVAL.
    pub fn observe_player_changes(&mut self) {
        let now = self.now();
        if self
            .last_player_changes
            .is_some_and(|last| now.saturating_duration_since(last) < PLAYER_CHANGES_INTERVAL)
        {
            return;
        }
        self.last_player_changes = Some(now);
        let changes = self.roster.drain_player_changes();
        for (id, previous) in changes.key_releases {
            self.roster.push_event(GameEvent::KeyChange(PlayerKeyChange {
                player: PlayerId(id),
                previous,
                current: 0,
            }));
        }
        for (id, previous, current) in changes.states {
            self.roster.push_event(GameEvent::StateChange(PlayerStateChange {
                player: PlayerId(id),
                previous,
                current,
            }));
        }
        for (id, previous, current) in changes.interiors {
            self.roster.push_event(GameEvent::InteriorChange(PlayerInteriorChange {
                player: PlayerId(id),
                previous,
                current,
            }));
        }
    }

    /// Ends the offers whose time is up. Driven on the fast tick: the card goes off the screen on the client's own clock,
    /// so the mode should not hear of it a second later.
    pub fn expire_offers(&mut self) -> Vec<Send> {
        let now = self.now();
        self.roster.expire_offers(now).into_iter().collect()
    }

    fn deny_vehicle_enter(&mut self, addr: SocketAddr, vehicle_id: u32, seat: u8) -> Vec<Send> {
        self.roster.occupancy_deny(addr, vehicle_id, seat).into_iter().collect()
    }

    // PlayerLeave to every remaining client (the leaver is already removed). Carries the leaver's
    // generation (player_token) so a client only retires the matching generation of that id.
    /// What a committed death does past the commit: `player_death` with its killer, the end of what the dead player held
    /// (edit session, passive table, satchels, RC, seat), and `PlayerWasted` in `pose` to everyone it is shown to but
    /// itself (`victim`, which played its own death).
    fn announce_death(
        &mut self,
        victim: SocketAddr,
        player_id: u32,
        player_token: u32,
        (weapon, anim_group, anim): (u8, u16, u16),
    ) -> Vec<Send> {
        let mut sends = Vec::new();
        // Surface the death once (a commit is once per life), joined with the victim's last accepted damage for
        // killer/weapon/body part (ADR 0029).
        let ctx = self.roster.death_context(victim, weapon as u32, anim_group);
        // Logged AFTER the join, and carrying its result: the pose alone says nothing about who got the kill, which is the
        // half that is worth watching when attribution changes.
        info!(
            "[WASTED] id={} pose weapon={} anim={}/{} -> killer={} weapon={} part={}",
            player_id,
            weapon,
            anim_group,
            anim,
            ctx.killer.map_or("none".to_string(), |k| k.to_string()),
            ctx.weapon,
            ctx.body_part
        );
        self.roster.push_event(GameEvent::Death(PlayerDeath {
            player: PlayerId(player_id),
            killer: ctx.killer.map(PlayerId),
            actor: ctx.actor.map(ActorId),
            world_weapon: ctx.world_weapon.map(WorldWeaponId),
            weapon: ctx.weapon,
            body_part: ctx.body_part,
        }));
        if let Some(packets) = self.roster.end_edit(player_id) {
            sends.extend(packets);
            self.roster.push_event(GameEvent::Edit(EditEvent {
                player: PlayerId(player_id),
                kind: EditEventKind::Ended,
            }));
        }
        // A table held on a key does not stay over the death screen, whatever becomes of the key.
        sends.extend(self.roster.hide_passive_table(player_id, None));
        // Its satchels go with it, after any detonation granted before the death.
        sends.extend(self.roster.end_satchels_for_death(player_id));
        // A dead player drives no RC any more.
        if let Some((_, out)) = self.roster.release_remote(player_id) {
            sends.extend(out);
        }
        // A dead occupant no longer holds its seat. The exit reaches everyone the vehicle is streamed to; receivers leave a
        // dead ped where its death put it.
        if let Some((vehicle_id, seat, out)) = self.roster.vacate_player(player_id) {
            self.roster.push_event(GameEvent::VehicleChange(PlayerVehicleChange {
                player: PlayerId(player_id),
                vehicle: VehicleId(vehicle_id),
                seat,
                entered: false,
                other: None,
            }));
            sends.extend(out);
        }
        sends.extend(
            self.roster
                .broadcast_wasted(player_id, player_token, victim, weapon, anim_group, anim),
        );
        sends
    }

    /// Commits the deaths the server counted whose victims sent no `DeathReport` in time (ADR 0045 §5): the victim gets
    /// `SetHealth(0)`, everyone else the death as if reported. Driven on the fast tick.
    pub fn commit_due_deaths(&mut self) -> Vec<Send> {
        let now = self.now();
        let mut sends = Vec::new();
        for ServerDeath {
            addr,
            player_id,
            player_token,
            pose,
            set_health,
        } in self.roster.commit_due_deaths(now)
        {
            info!("[WASTED] id={player_id} committed by the server: no DeathReport in time");
            sends.extend(set_health);
            sends.extend(self.announce_death(addr, player_id, player_token, pose));
        }
        sends
    }

    fn leave_sends(&self, id: u32, player_token: u32) -> Vec<Send> {
        let rest = self.roster.all();
        if rest.is_empty() {
            return vec![];
        }
        vec![Send {
            to: rest,
            packet: Outbound::PlayerLeave { id, player_token },
        }]
    }
}

#[cfg(test)]
mod test_seams;
#[cfg(test)]
mod tests;
