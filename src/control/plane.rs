//! The decision layer of the control channel: who may open it, which requests run and what each one is answered. No
//! socket I/O and no clock: connections hand it their frames with the step time, and it returns the frames to write and
//! the requests for the consumers. A channel session outlives its TCP connection, so a request repeated after a
//! reconnect gets the reply it already had.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};
use tracing::{info, warn};

use dlmp_control::pin::proof_message;
use dlmp_control::wire::{
    AUTH_VERSION, AuthRequest, BINDING_LEN, CloseReason, Consumer, OPERATOR_SESSION_LEN, OPERATOR_VERSION, OpenRefusal,
    OperatorRequest, Role, ServerFrame, Status, VERSION,
};
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::protocol::{CREDENTIAL_KEY_LEN, SERVER_KEY_LEN};
use crate::tcp::peer_key;

/// Requests of one channel session that may wait for their replies at once.
pub const MAX_IN_FLIGHT: usize = 4;
/// How long a consumer has to answer a request.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Replies a channel session keeps for a repeated request.
const STORED_REPLIES: usize = 8;
/// Console sessions one operator may hold, connected or kept for a reconnect.
const OPERATOR_SESSIONS: usize = 4;
/// How long a console session whose connection closed is kept for a reconnect.
const OPERATOR_DETACHED: Duration = Duration::from_secs(60);
/// A console connection that asked nothing for this long is closed.
const OPERATOR_IDLE: Duration = Duration::from_secs(15 * 60);
/// Refused opens an address may make in `FAILED_OPEN_WINDOW`; past them every open from it is turned away unread.
const FAILED_OPENS: u32 = 5;
const FAILED_OPEN_WINDOW: Duration = Duration::from_secs(60);
/// Addresses and player ids whose refused opens are counted at once; past it a new one is not counted.
const FAILED_OPEN_ADDRESSES: usize = 4096;
/// Player ids of one address whose refused opens are counted apart; further ids count together, so one address cannot
/// take the table from the others.
const FAILED_OPEN_IDS: usize = 4;
/// Auth requests a connection may make before the auth resource lets it in: with a credential and without one.
const PREAUTH_REQUESTS: u32 = 20;
const PREAUTH_REQUESTS_NO_CREDENTIAL: u32 = 10;
/// The request budget of a channel session: (burst, refill per second).
const PLAYER_BUDGET: (f32, f32) = (5.0, 0.5);
const OPERATOR_BUDGET: (f32, f32) = (20.0, 10.0);

/// One TCP connection of the channel, named by its listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConnId(pub u64);

/// What a channel session is bound to: a game connection (its player id and generation) or an operator's console session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionKey {
    Player {
        id: u32,
        token: u32,
    },
    Operator {
        operator: usize,
        session: [u8; OPERATOR_SESSION_LEN],
    },
}

/// An operator of the server config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operator {
    pub name: String,
    /// SHA-256 of the operator's token.
    pub token_hash: [u8; 32],
    /// The console command words the operator may run; `*` is every command.
    pub allow: Vec<String>,
}

impl Operator {
    fn allows(&self, command: &str) -> bool {
        self.allow.iter().any(|a| a == "*" || a == command)
    }
}

/// What the game session knows of the connection a player channel names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GameBinding {
    pub(crate) secret: u64,
    pub(crate) token: u32,
    pub(crate) credential: Option<[u8; CREDENTIAL_KEY_LEN]>,
    /// Still waiting for the auth resource.
    pub(crate) pending: bool,
}

/// The game session as the plane reads it.
pub(crate) trait Game {
    fn binding(&self, player_id: u32) -> Option<GameBinding>;
    /// Whether an auth resource is configured to take auth requests.
    fn auth_configured(&self) -> bool;
    fn server_key(&self) -> [u8; SERVER_KEY_LEN];
}

/// What a connection brought.
pub enum Input {
    /// The first frame of `conn`; `binding` is the exporter value of its TLS session.
    Open {
        conn: ConnId,
        ip: IpAddr,
        version: u16,
        role: Role,
        binding: [u8; BINDING_LEN],
    },
    Request {
        conn: ConnId,
        request_id: u32,
        consumer: u8,
        version: u8,
        body: Vec<u8>,
    },
    Cancel {
        conn: ConnId,
        request_id: u32,
    },
    /// The connection is gone, whoever closed it.
    Closed {
        conn: ConnId,
    },
}

/// An auth request admitted for the auth resource.
pub struct AuthCall {
    pub id: u32,
    pub token: u32,
    pub request_id: u32,
    pub request: AuthRequest,
}

/// A console line admitted for the operator `operator` connected from `ip`. The line may set a password, so this
/// implements no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct OperatorCall {
    pub session: SessionKey,
    pub request_id: u32,
    pub operator: String,
    pub ip: IpAddr,
    pub line: String,
}

/// What the plane decided.
pub enum Output {
    Frame {
        conn: ConnId,
        frame: ServerFrame,
    },
    /// Close `conn` once the frames before this are written.
    Close {
        conn: ConnId,
    },
    Auth(AuthCall),
    Operator(OperatorCall),
    /// A console line the operator's list of commands does not allow; it was answered `Forbidden`.
    Denied {
        operator: String,
        ip: IpAddr,
        line: String,
    },
}

struct Budget {
    tokens: f32,
    at: Instant,
}

impl Budget {
    fn take(&mut self, now: Instant, (burst, rate): (f32, f32)) -> bool {
        let gained = now.saturating_duration_since(self.at).as_secs_f32() * rate;
        self.tokens = (self.tokens + gained).min(burst);
        self.at = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}

struct ChannelSession {
    conn: Option<ConnId>,
    ip: IpAddr,
    last_id: u32,
    in_flight: Vec<(u32, Instant)>,
    replies: VecDeque<(u32, Status, Vec<u8>)>,
    budget: Budget,
    // Auth requests admitted while the connection waited for the auth resource.
    preauth_requests: u32,
    last_request: Instant,
    // When the connection of an operator session closed; None while one is attached.
    detached: Option<Instant>,
}

impl ChannelSession {
    // Writes the reply when a connection is there and keeps it for a repeat of the request.
    fn answer(&mut self, request_id: u32, status: Status, body: Vec<u8>, out: &mut Vec<Output>) {
        if let Some(conn) = self.conn {
            out.push(Output::Frame {
                conn,
                frame: ServerFrame::Reply {
                    request_id,
                    status,
                    body: body.clone(),
                },
            });
        }
        if self.replies.len() == STORED_REPLIES {
            self.replies.pop_front();
        }
        self.replies.push_back((request_id, status, body));
    }
}

/// The channel's sessions and their requests.
#[derive(Default)]
pub struct Plane {
    operators: Vec<Operator>,
    sessions: HashMap<SessionKey, ChannelSession>,
    conns: HashMap<ConnId, SessionKey>,
    failed_opens: HashMap<FailedOpen, (u32, Instant)>,
}

/// Whose refused opens count together: those of one address (an IPv6 /64) for one player id, or for the console. A
/// stale client of one player on a shared address then does not turn the others away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FailedOpen {
    peer: IpAddr,
    who: Opener,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Opener {
    Player(u32),
    /// The player ids of an address past the `FAILED_OPEN_IDS` it has counted, together.
    OtherPlayers,
    Console,
}

impl FailedOpen {
    fn of(ip: IpAddr, role: &Role) -> Self {
        let who = match role {
            Role::Player { player_id, .. } => Opener::Player(*player_id),
            Role::Operator { .. } => Opener::Console,
        };
        Self {
            peer: peer_key(ip),
            who,
        }
    }
}

impl Plane {
    pub fn set_operators(&mut self, operators: Vec<Operator>) {
        self.operators = operators;
    }

    pub(crate) fn input(&mut self, now: Instant, input: Input, game: &dyn Game) -> Vec<Output> {
        let mut out = Vec::new();
        match input {
            Input::Open {
                conn,
                ip,
                version,
                role,
                binding,
            } => self.open(now, conn, ip, version, role, &binding, game, &mut out),
            Input::Request {
                conn,
                request_id,
                consumer,
                version,
                body,
            } => self.request(now, conn, request_id, consumer, version, &body, game, &mut out),
            Input::Cancel { conn, request_id } => match self.conns.get(&conn).copied() {
                Some(key) => {
                    self.finish(key, request_id, Status::Cancelled, Vec::new(), &mut out);
                }
                None => protocol_error(conn, &mut out),
            },
            Input::Closed { conn } => {
                if let Some(key) = self.conns.remove(&conn)
                    && let Some(session) = self.sessions.get_mut(&key)
                    && session.conn == Some(conn)
                {
                    session.conn = None;
                    session.detached = Some(now);
                }
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn open(
        &mut self,
        now: Instant,
        conn: ConnId,
        ip: IpAddr,
        version: u16,
        role: Role,
        binding: &[u8; BINDING_LEN],
        game: &dyn Game,
        out: &mut Vec<Output>,
    ) {
        if self.conns.contains_key(&conn) {
            return protocol_error(conn, out);
        }
        let reject = |reason, out: &mut Vec<Output>| {
            out.push(Output::Frame {
                conn,
                frame: ServerFrame::OpenReject {
                    reason,
                    version: VERSION,
                },
            });
            out.push(Output::Close { conn });
        };
        if version != VERSION {
            return reject(OpenRefusal::Version, out);
        }
        let failed = self.counted_as(now, FailedOpen::of(ip, &role));
        // The refusals of an address keep out the opens that cannot be the player's own. A matching session secret is
        // known only to its player and costs a compare; the signature check it leads to costs less than the TLS
        // handshake every open needs. So refusals counted by others at the same address (a NAT, a proxy) or by someone
        // guessing never keep a player out of their own channel.
        let own_secret = match &role {
            Role::Player {
                player_id,
                session_token,
                ..
            } => game.binding(*player_id).is_some_and(|b| b.secret ^ *session_token == 0),
            Role::Operator { .. } => false,
        };
        if !own_secret && self.over_failed_opens(now, failed) {
            return reject(OpenRefusal::Busy, out);
        }
        let key = match &role {
            Role::Player {
                player_id,
                session_token,
                proof,
            } => player_key(*player_id, *session_token, proof.as_ref(), binding, game),
            Role::Operator { name, token, session } => self.operator_key(name, token, session),
        };
        let Some(key) = key else {
            match &role {
                Role::Player { player_id, .. } => warn!(from = %ip, player_id, "control channel open refused"),
                Role::Operator { name, .. } => warn!(from = %ip, operator = ?name, "console open refused"),
            }
            self.note_failed_open(now, failed);
            return reject(OpenRefusal::Refused, out);
        };
        if !self.sessions.contains_key(&key)
            && let SessionKey::Operator { operator, .. } = key
            && !self.make_room(operator)
        {
            return reject(OpenRefusal::Busy, out);
        }
        let burst = match key {
            SessionKey::Player { .. } => PLAYER_BUDGET.0,
            SessionKey::Operator { .. } => OPERATOR_BUDGET.0,
        };
        let session = self.sessions.entry(key).or_insert_with(|| ChannelSession {
            conn: None,
            ip,
            last_id: 0,
            in_flight: Vec::new(),
            replies: VecDeque::new(),
            budget: Budget { tokens: burst, at: now },
            preauth_requests: 0,
            last_request: now,
            detached: None,
        });
        if let Some(old) = session.conn.replace(conn) {
            self.conns.remove(&old);
            close(old, CloseReason::Replaced, out);
        }
        session.ip = ip;
        session.detached = None;
        session.last_request = now;
        self.conns.insert(conn, key);
        if let SessionKey::Operator { operator, .. } = key {
            info!(from = %ip, operator = %self.operators[operator].name, "console session opened");
        }
        out.push(Output::Frame {
            conn,
            frame: ServerFrame::OpenOk {
                version: VERSION,
                last_request_id: session.last_id,
                max_in_flight: MAX_IN_FLIGHT as u8,
                request_timeout_secs: REQUEST_TIMEOUT.as_secs() as u16,
            },
        });
    }

    // The operator `name` when `token` is its token. The hash is taken and compared whether or not the name is known, so
    // the time tells nothing about the names.
    fn operator_key(&self, name: &str, token: &[u8], session: &[u8; OPERATOR_SESSION_LEN]) -> Option<SessionKey> {
        let hash: [u8; 32] = Sha256::digest(token).into();
        let operator = self.operators.iter().position(|o| o.name == name);
        let expected = operator.map_or([0u8; 32], |i| self.operators[i].token_hash);
        let equal = hash.iter().zip(&expected).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
        operator.filter(|_| equal).map(|operator| SessionKey::Operator {
            operator,
            session: *session,
        })
    }

    // Room for one more console session of `operator`: the one that has been without a connection longest gives way.
    fn make_room(&mut self, operator: usize) -> bool {
        let own = |key: &SessionKey| matches!(key, SessionKey::Operator { operator: o, .. } if *o == operator);
        if self.sessions.keys().filter(|k| own(k)).count() < OPERATOR_SESSIONS {
            return true;
        }
        let oldest = self
            .sessions
            .iter()
            .filter(|(key, _)| own(key))
            .filter_map(|(key, s)| Some((*key, s.detached?)))
            .min_by_key(|&(_, at)| at);
        match oldest {
            Some((key, _)) => {
                self.sessions.remove(&key);
                true
            }
            None => false,
        }
    }

    // The key the refused opens of `failed` count under: its own while its address has fewer player ids counted than
    // `FAILED_OPEN_IDS`, else the address's one for its other player ids.
    fn counted_as(&self, now: Instant, failed: FailedOpen) -> FailedOpen {
        if !matches!(failed.who, Opener::Player(_)) || self.failed_opens.contains_key(&failed) {
            return failed;
        }
        let live = |since: Instant| now.saturating_duration_since(since) < FAILED_OPEN_WINDOW;
        let ids = self
            .failed_opens
            .iter()
            .filter(|(k, (_, since))| k.peer == failed.peer && matches!(k.who, Opener::Player(_)) && live(*since))
            .count();
        if ids < FAILED_OPEN_IDS {
            failed
        } else {
            FailedOpen {
                who: Opener::OtherPlayers,
                ..failed
            }
        }
    }

    fn over_failed_opens(&mut self, now: Instant, failed: FailedOpen) -> bool {
        match self.failed_opens.get(&failed) {
            Some(&(count, since)) if now.saturating_duration_since(since) < FAILED_OPEN_WINDOW => count >= FAILED_OPENS,
            Some(_) => {
                self.failed_opens.remove(&failed);
                false
            }
            None => false,
        }
    }

    // A full table counts no new address: its opens are still checked, since turning every new address away would let
    // the addresses in the table lock the players out. The secrets are too long to guess either way.
    fn note_failed_open(&mut self, now: Instant, failed: FailedOpen) {
        if self.failed_opens.len() >= FAILED_OPEN_ADDRESSES && !self.failed_opens.contains_key(&failed) {
            return;
        }
        self.failed_opens.entry(failed).or_insert((0, now)).0 += 1;
    }

    #[allow(clippy::too_many_arguments)]
    fn request(
        &mut self,
        now: Instant,
        conn: ConnId,
        request_id: u32,
        consumer: u8,
        version: u8,
        body: &[u8],
        game: &dyn Game,
        out: &mut Vec<Output>,
    ) {
        let Some(key) = self.conns.get(&conn).copied() else {
            return protocol_error(conn, out);
        };
        let pending = match key {
            SessionKey::Player { id, token } => match game.binding(id).filter(|b| b.token == token) {
                Some(binding) => Some(binding),
                None => return self.end(key, CloseReason::SessionEnded, out),
            },
            SessionKey::Operator { .. } => None,
        };
        let Some(session) = self.sessions.get_mut(&key) else {
            return protocol_error(conn, out);
        };
        session.last_request = now;
        if session.in_flight.iter().any(|&(id, _)| id == request_id) {
            return; // its reply is still to come
        }
        if let Some((_, status, body)) = session.replies.iter().find(|(id, ..)| *id == request_id) {
            out.push(Output::Frame {
                conn,
                frame: ServerFrame::Reply {
                    request_id,
                    status: *status,
                    body: body.clone(),
                },
            });
            return;
        }
        if request_id <= session.last_id {
            out.push(Output::Frame {
                conn,
                frame: ServerFrame::Reply {
                    request_id,
                    status: Status::Stale,
                    body: Vec::new(),
                },
            });
            return;
        }
        session.last_id = request_id;

        let admitted = (|| {
            let budget = match (Consumer::from_u8(consumer), key) {
                (Some(Consumer::Auth), SessionKey::Player { .. }) if version == AUTH_VERSION => PLAYER_BUDGET,
                (Some(Consumer::Operator), SessionKey::Operator { .. }) if version == OPERATOR_VERSION => {
                    OPERATOR_BUDGET
                }
                (Some(Consumer::Auth), SessionKey::Player { .. })
                | (Some(Consumer::Operator), SessionKey::Operator { .. })
                | (None, _) => return Err(Status::Unsupported),
                (Some(_), _) => return Err(Status::Forbidden),
            };
            if !session.budget.take(now, budget) {
                return Err(Status::RateLimited);
            }
            if session.in_flight.len() >= MAX_IN_FLIGHT {
                return Err(Status::Busy);
            }
            match key {
                SessionKey::Player { id, token } => {
                    let request = AuthRequest::decode(body).ok_or(Status::Malformed)?;
                    if !game.auth_configured() {
                        return Err(Status::Unavailable);
                    }
                    if let Some(binding) = pending.filter(|b| b.pending) {
                        let cap = match binding.credential {
                            Some(_) => PREAUTH_REQUESTS,
                            None => PREAUTH_REQUESTS_NO_CREDENTIAL,
                        };
                        if session.preauth_requests >= cap {
                            return Err(Status::RateLimited);
                        }
                        session.preauth_requests += 1;
                    }
                    Ok(Output::Auth(AuthCall {
                        id,
                        token,
                        request_id,
                        request,
                    }))
                }
                SessionKey::Operator { operator, .. } => {
                    let OperatorRequest { line } = OperatorRequest::decode(body).ok_or(Status::Malformed)?;
                    let operator = &self.operators[operator];
                    if !line.split_whitespace().next().is_some_and(|word| operator.allows(word)) {
                        out.push(Output::Denied {
                            operator: operator.name.clone(),
                            ip: session.ip,
                            line,
                        });
                        return Err(Status::Forbidden);
                    }
                    Ok(Output::Operator(OperatorCall {
                        session: key,
                        request_id,
                        operator: operator.name.clone(),
                        ip: session.ip,
                        line,
                    }))
                }
            }
        })();
        match admitted {
            Ok(call) => {
                session.in_flight.push((request_id, now + REQUEST_TIMEOUT));
                out.push(call);
            }
            Err(status) => session.answer(request_id, status, Vec::new(), out),
        }
    }

    /// The consumer's answer to a request it was given. False when the request is no longer waiting: it timed out, was
    /// cancelled, or its session ended.
    pub(crate) fn complete(&mut self, key: SessionKey, request_id: u32, body: Vec<u8>) -> (bool, Vec<Output>) {
        let mut out = Vec::new();
        let done = self.finish(key, request_id, Status::Done, body, &mut out);
        (done, out)
    }

    /// Ends a waiting request without a consumer body (`Unavailable` when its consumer is not running).
    pub(crate) fn fail(&mut self, key: SessionKey, request_id: u32, status: Status) -> Vec<Output> {
        let mut out = Vec::new();
        self.finish(key, request_id, status, Vec::new(), &mut out);
        out
    }

    // Answers the waiting request `request_id`; false when it is not waiting.
    fn finish(
        &mut self,
        key: SessionKey,
        request_id: u32,
        status: Status,
        body: Vec<u8>,
        out: &mut Vec<Output>,
    ) -> bool {
        let Some(session) = self.sessions.get_mut(&key) else {
            return false;
        };
        let Some(at) = session.in_flight.iter().position(|&(id, _)| id == request_id) else {
            return false;
        };
        session.in_flight.swap_remove(at);
        session.answer(request_id, status, body, out);
        true
    }

    // Drops the session and closes its connection with `reason`.
    fn end(&mut self, key: SessionKey, reason: CloseReason, out: &mut Vec<Output>) {
        if let Some(session) = self.sessions.remove(&key)
            && let Some(conn) = session.conn
        {
            self.conns.remove(&conn);
            close(conn, reason, out);
        }
    }

    /// Once a second: requests out of time, channels whose game connection ended, console sessions idle or left.
    pub(crate) fn tick(&mut self, now: Instant, game: &dyn Game) -> Vec<Output> {
        let mut out = Vec::new();
        let overdue: Vec<(SessionKey, u32)> = self
            .sessions
            .iter()
            .flat_map(|(key, s)| {
                s.in_flight
                    .iter()
                    .filter(|&&(_, due)| now >= due)
                    .map(|&(id, _)| (*key, id))
            })
            .collect();
        for (key, id) in overdue {
            self.finish(key, id, Status::Timeout, Vec::new(), &mut out);
        }
        let keys: Vec<SessionKey> = self.sessions.keys().copied().collect();
        for key in keys {
            let session = &self.sessions[&key];
            match key {
                SessionKey::Player { id, token } => {
                    if game.binding(id).is_none_or(|b| b.token != token) {
                        self.end(key, CloseReason::SessionEnded, &mut out);
                    }
                }
                SessionKey::Operator { .. } => match (session.conn, session.detached) {
                    (None, Some(at)) if now.saturating_duration_since(at) >= OPERATOR_DETACHED => {
                        self.sessions.remove(&key);
                    }
                    (Some(conn), _)
                        if session.in_flight.is_empty()
                            && now.saturating_duration_since(session.last_request) >= OPERATOR_IDLE =>
                    {
                        self.conns.remove(&conn);
                        close(conn, CloseReason::Idle, &mut out);
                        if let Some(session) = self.sessions.get_mut(&key) {
                            session.conn = None;
                            session.detached = Some(now);
                        }
                    }
                    _ => {}
                },
            }
        }
        self.failed_opens
            .retain(|_, &mut (_, since)| now.saturating_duration_since(since) < FAILED_OPEN_WINDOW);
        out
    }

    /// The server stops: every connection is told and closed.
    pub(crate) fn shutdown(&mut self) -> Vec<Output> {
        let mut out = Vec::new();
        for (conn, _) in self.conns.drain() {
            close(conn, CloseReason::Shutdown, &mut out);
        }
        self.sessions.clear();
        out
    }

    /// Channel sessions held, for the performance report.
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }
}

// The channel session of the game connection `player_id` when `session_token` is its secret and, for a connection that
// brought a credential, `proof` is that credential's signature over this TLS connection.
fn player_key(
    player_id: u32,
    session_token: u64,
    proof: Option<&[u8; 64]>,
    binding: &[u8; BINDING_LEN],
    game: &dyn Game,
) -> Option<SessionKey> {
    let game_binding = game.binding(player_id)?;
    if game_binding.secret ^ session_token != 0 {
        return None;
    }
    if let Some(credential) = game_binding.credential {
        let key = VerifyingKey::from_bytes(&credential).ok()?;
        let signature = Signature::from_bytes(proof?);
        key.verify_strict(&proof_message(&game.server_key(), binding), &signature)
            .ok()?;
    }
    Some(SessionKey::Player {
        id: player_id,
        token: game_binding.token,
    })
}

fn close(conn: ConnId, reason: CloseReason, out: &mut Vec<Output>) {
    out.push(Output::Frame {
        conn,
        frame: ServerFrame::Closed { reason },
    });
    out.push(Output::Close { conn });
}

fn protocol_error(conn: ConnId, out: &mut Vec<Output>) {
    close(conn, CloseReason::ProtocolError, out);
}

#[cfg(test)]
mod tests;
