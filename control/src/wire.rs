//! Frames of the secure control channel and the bodies of its consumers. Little-endian, fixed order, strict: a frame or a
//! body with a wrong length, an unknown value or trailing bytes does not decode. See docs/protocol/control-channel.md.

/// The channel's revision, offered in `Open`; a server that speaks another one answers `OpenReject`.
pub const VERSION: u16 = 1;

/// Bytes of a frame after its length field, by direction. A longer frame ends the connection.
pub const MAX_CLIENT_FRAME: usize = 2048;
pub const MAX_SERVER_FRAME: usize = 65535;

/// The TLS exporter value both ends derive for a connection, and what a player's credential signs with it.
pub const BINDING_LEN: usize = 32;
pub const PROOF_LEN: usize = 64;
pub const OPERATOR_TOKEN_LEN: usize = 32;
pub const OPERATOR_SESSION_LEN: usize = 16;
pub const MAX_NAME_LEN: usize = 32;

pub const MAX_AUTH_REQUEST_FIELDS: usize = 4;
pub const MAX_AUTH_REQUEST_FIELD_LEN: usize = 256;
pub const MAX_AUTH_REPLY_FIELDS: usize = 8;
pub const MAX_AUTH_REPLY_FIELD_LEN: usize = 512;
pub const MAX_OPERATOR_LINE_LEN: usize = 1024;
pub const MAX_OPERATOR_TEXT_LEN: usize = 60000;

const OPEN: u8 = 0x01;
const REQUEST: u8 = 0x02;
const CANCEL: u8 = 0x03;
const OPEN_OK: u8 = 0x81;
const OPEN_REJECT: u8 = 0x82;
const REPLY: u8 = 0x83;
const CLOSED: u8 = 0x84;

const ROLE_PLAYER: u8 = 1;
const ROLE_OPERATOR: u8 = 2;

/// Who a request is for. Each consumer has a schema and a version of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consumer {
    /// The auth resource's login requests, from a player connection.
    Auth = 1,
    /// Console lines of an operator.
    Operator = 2,
}

impl Consumer {
    pub fn from_u8(value: u8) -> Option<Consumer> {
        match value {
            1 => Some(Consumer::Auth),
            2 => Some(Consumer::Operator),
            _ => None,
        }
    }
}

pub const AUTH_VERSION: u8 = 1;
pub const OPERATOR_VERSION: u8 = 1;

/// Who opens the channel and what proves it.
#[derive(Clone, PartialEq, Eq)]
pub enum Role {
    /// A game connection: its player id, the session secret of its `ServerHello` and, when the connection brought a
    /// credential, that credential's signature over this TLS connection.
    Player {
        player_id: u32,
        session_token: u64,
        proof: Option<[u8; PROOF_LEN]>,
    },
    /// An operator of the server config. `session` is the client's own random id of this console session: reopened with
    /// the same one, the channel answers a repeated request with the reply it already gave.
    Operator {
        name: String,
        token: [u8; OPERATOR_TOKEN_LEN],
        session: [u8; OPERATOR_SESSION_LEN],
    },
}

// The secrets of an `Open` stay out of every log line.
impl std::fmt::Debug for Role {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Role::Player { player_id, proof, .. } => f
                .debug_struct("Player")
                .field("player_id", player_id)
                .field("proof", &proof.is_some())
                .finish_non_exhaustive(),
            Role::Operator { name, .. } => f.debug_struct("Operator").field("name", name).finish_non_exhaustive(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum ClientFrame {
    /// The first frame of a connection.
    Open {
        version: u16,
        role: Role,
    },
    /// `request_id` grows by at least one with every new request of a channel session; a repeated id asks for the
    /// stored reply.
    Request {
        request_id: u32,
        consumer: u8,
        version: u8,
        body: Vec<u8>,
    },
    Cancel {
        request_id: u32,
    },
}

// A request's body may hold a password: only its length is shown.
impl std::fmt::Debug for ClientFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientFrame::Open { version, role } => f
                .debug_struct("Open")
                .field("version", version)
                .field("role", role)
                .finish(),
            ClientFrame::Request {
                request_id,
                consumer,
                version,
                body,
            } => f
                .debug_struct("Request")
                .field("request_id", request_id)
                .field("consumer", consumer)
                .field("version", version)
                .field("body_len", &body.len())
                .finish(),
            ClientFrame::Cancel { request_id } => f.debug_struct("Cancel").field("request_id", request_id).finish(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenRefusal {
    /// The server speaks another revision; `OpenReject.version` names it.
    Version = 1,
    /// The role, the session or its proof was not accepted. One reason for all of them.
    Refused = 2,
    /// Too many channels or attempts; try again later.
    Busy = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The consumer answered; its body follows.
    Done = 0,
    /// No such consumer or consumer version.
    Unsupported = 1,
    /// The role may not ask this.
    Forbidden = 2,
    /// Too many requests are waiting for their replies.
    Busy = 3,
    RateLimited = 4,
    /// The consumer did not answer in time.
    Timeout = 5,
    Cancelled = 6,
    /// The id is not above the session's last one and no reply is stored for it.
    Stale = 7,
    /// The consumer is not running.
    Unavailable = 8,
    /// The body does not follow the consumer's schema.
    Malformed = 9,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// The game connection the channel was bound to has ended.
    SessionEnded = 1,
    /// Another connection opened the same channel session.
    Replaced = 2,
    Idle = 3,
    ProtocolError = 4,
    Shutdown = 5,
    /// The peer did not read its replies.
    Overloaded = 6,
}

#[derive(Clone, PartialEq, Eq)]
pub enum ServerFrame {
    OpenOk {
        version: u16,
        /// The highest request id the channel session has seen; 0 for a new session.
        last_request_id: u32,
        max_in_flight: u8,
        request_timeout_secs: u16,
    },
    OpenReject {
        reason: OpenRefusal,
        version: u16,
    },
    Reply {
        request_id: u32,
        status: Status,
        body: Vec<u8>,
    },
    /// The last frame before the server closes the connection.
    Closed {
        reason: CloseReason,
    },
}

// A reply's body may hold a one-time code or a key: only its length is shown.
impl std::fmt::Debug for ServerFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServerFrame::OpenOk {
                version,
                last_request_id,
                max_in_flight,
                request_timeout_secs,
            } => f
                .debug_struct("OpenOk")
                .field("version", version)
                .field("last_request_id", last_request_id)
                .field("max_in_flight", max_in_flight)
                .field("request_timeout_secs", request_timeout_secs)
                .finish(),
            ServerFrame::OpenReject { reason, version } => f
                .debug_struct("OpenReject")
                .field("reason", reason)
                .field("version", version)
                .finish(),
            ServerFrame::Reply {
                request_id,
                status,
                body,
            } => f
                .debug_struct("Reply")
                .field("request_id", request_id)
                .field("status", status)
                .field("body_len", &body.len())
                .finish(),
            ServerFrame::Closed { reason } => f.debug_struct("Closed").field("reason", reason).finish(),
        }
    }
}

/// The length a frame's two-byte prefix announces.
pub fn frame_len(prefix: [u8; 2]) -> usize {
    usize::from(u16::from_le_bytes(prefix))
}

fn framed(kind: u8, payload: &[u8]) -> Vec<u8> {
    let len = u16::try_from(1 + payload.len()).expect("a frame fits its length field");
    let mut out = Vec::with_capacity(3 + payload.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.push(kind);
    out.extend_from_slice(payload);
    out
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    fn str8(&mut self, max: usize) -> Option<&'a str> {
        let len = usize::from(self.u8()?);
        self.text(len, max)
    }

    fn str16(&mut self, max: usize) -> Option<&'a str> {
        let len = usize::from(self.u16()?);
        self.text(len, max)
    }

    fn text(&mut self, len: usize, max: usize) -> Option<&'a str> {
        if len > max {
            return None;
        }
        std::str::from_utf8(self.take(len)?).ok()
    }

    fn end(self) -> Option<()> {
        self.0.is_empty().then_some(())
    }
}

fn put_str8(out: &mut Vec<u8>, text: &str) {
    out.push(u8::try_from(text.len()).expect("a short string fits one length byte"));
    out.extend_from_slice(text.as_bytes());
}

fn put_str16(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(
        &u16::try_from(text.len())
            .expect("a string fits two length bytes")
            .to_le_bytes(),
    );
    out.extend_from_slice(text.as_bytes());
}

/// Whether `name` may name an operator: `[a-z0-9_-]`, 1..32 bytes.
pub fn operator_name_ok(name: &str) -> bool {
    (1..=MAX_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Whether `action` may name an auth request: `[a-z0-9_]`, 1..32 bytes.
pub fn auth_action_ok(action: &str) -> bool {
    (1..=MAX_NAME_LEN).contains(&action.len())
        && action
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Whether `line` is a console line the channel carries: 1..1024 bytes, no control characters.
pub fn operator_line_ok(line: &str) -> bool {
    (1..=MAX_OPERATOR_LINE_LEN).contains(&line.len()) && !line.chars().any(char::is_control)
}

impl ClientFrame {
    /// The frame with its length prefix. Panics on a value the wire cannot carry (a name or a body over its limit).
    pub fn encode(&self) -> Vec<u8> {
        let mut p = Vec::new();
        let kind = match self {
            ClientFrame::Open { version, role } => {
                p.extend_from_slice(&version.to_le_bytes());
                match role {
                    Role::Player {
                        player_id,
                        session_token,
                        proof,
                    } => {
                        p.push(ROLE_PLAYER);
                        p.extend_from_slice(&player_id.to_le_bytes());
                        p.extend_from_slice(&session_token.to_le_bytes());
                        match proof {
                            Some(proof) => {
                                p.push(PROOF_LEN as u8);
                                p.extend_from_slice(proof);
                            }
                            None => p.push(0),
                        }
                    }
                    Role::Operator { name, token, session } => {
                        assert!(operator_name_ok(name), "an operator name is [a-z0-9_-], 1..32 bytes");
                        p.push(ROLE_OPERATOR);
                        put_str8(&mut p, name);
                        p.extend_from_slice(token);
                        p.extend_from_slice(session);
                    }
                }
                OPEN
            }
            ClientFrame::Request {
                request_id,
                consumer,
                version,
                body,
            } => {
                p.extend_from_slice(&request_id.to_le_bytes());
                p.push(*consumer);
                p.push(*version);
                p.extend_from_slice(body);
                REQUEST
            }
            ClientFrame::Cancel { request_id } => {
                p.extend_from_slice(&request_id.to_le_bytes());
                CANCEL
            }
        };
        assert!(
            p.len() < MAX_CLIENT_FRAME,
            "a client frame is at most {MAX_CLIENT_FRAME} bytes"
        );
        framed(kind, &p)
    }

    /// Decodes the bytes after a frame's length prefix.
    pub fn decode(frame: &[u8]) -> Option<ClientFrame> {
        if frame.len() > MAX_CLIENT_FRAME {
            return None;
        }
        let mut r = Reader(frame);
        match r.u8()? {
            OPEN => {
                let version = r.u16()?;
                let role = match r.u8()? {
                    ROLE_PLAYER => {
                        let player_id = r.u32()?;
                        let session_token = r.u64()?;
                        let proof = match usize::from(r.u8()?) {
                            0 => None,
                            PROOF_LEN => Some(r.array()?),
                            _ => return None,
                        };
                        Role::Player {
                            player_id,
                            session_token,
                            proof,
                        }
                    }
                    ROLE_OPERATOR => {
                        let name = r.str8(MAX_NAME_LEN)?;
                        if !operator_name_ok(name) {
                            return None;
                        }
                        Role::Operator {
                            name: name.to_string(),
                            token: r.array()?,
                            session: r.array()?,
                        }
                    }
                    _ => return None,
                };
                r.end()?;
                Some(ClientFrame::Open { version, role })
            }
            REQUEST => {
                let request_id = r.u32()?;
                let consumer = r.u8()?;
                let version = r.u8()?;
                Some(ClientFrame::Request {
                    request_id,
                    consumer,
                    version,
                    body: r.0.to_vec(),
                })
            }
            CANCEL => {
                let request_id = r.u32()?;
                r.end()?;
                Some(ClientFrame::Cancel { request_id })
            }
            _ => None,
        }
    }
}

impl ServerFrame {
    /// The frame with its length prefix. Panics on a body over the frame limit.
    pub fn encode(&self) -> Vec<u8> {
        let mut p = Vec::new();
        let kind = match self {
            ServerFrame::OpenOk {
                version,
                last_request_id,
                max_in_flight,
                request_timeout_secs,
            } => {
                p.extend_from_slice(&version.to_le_bytes());
                p.extend_from_slice(&last_request_id.to_le_bytes());
                p.push(*max_in_flight);
                p.extend_from_slice(&request_timeout_secs.to_le_bytes());
                OPEN_OK
            }
            ServerFrame::OpenReject { reason, version } => {
                p.push(*reason as u8);
                p.extend_from_slice(&version.to_le_bytes());
                OPEN_REJECT
            }
            ServerFrame::Reply {
                request_id,
                status,
                body,
            } => {
                p.extend_from_slice(&request_id.to_le_bytes());
                p.push(*status as u8);
                p.extend_from_slice(body);
                REPLY
            }
            ServerFrame::Closed { reason } => {
                p.push(*reason as u8);
                CLOSED
            }
        };
        assert!(
            p.len() < MAX_SERVER_FRAME,
            "a server frame is at most {MAX_SERVER_FRAME} bytes"
        );
        framed(kind, &p)
    }

    /// Decodes the bytes after a frame's length prefix.
    pub fn decode(frame: &[u8]) -> Option<ServerFrame> {
        let mut r = Reader(frame);
        match r.u8()? {
            OPEN_OK => {
                let frame = ServerFrame::OpenOk {
                    version: r.u16()?,
                    last_request_id: r.u32()?,
                    max_in_flight: r.u8()?,
                    request_timeout_secs: r.u16()?,
                };
                r.end()?;
                Some(frame)
            }
            OPEN_REJECT => {
                let reason = match r.u8()? {
                    1 => OpenRefusal::Version,
                    2 => OpenRefusal::Refused,
                    3 => OpenRefusal::Busy,
                    _ => return None,
                };
                let version = r.u16()?;
                r.end()?;
                Some(ServerFrame::OpenReject { reason, version })
            }
            REPLY => {
                let request_id = r.u32()?;
                let status = match r.u8()? {
                    0 => Status::Done,
                    1 => Status::Unsupported,
                    2 => Status::Forbidden,
                    3 => Status::Busy,
                    4 => Status::RateLimited,
                    5 => Status::Timeout,
                    6 => Status::Cancelled,
                    7 => Status::Stale,
                    8 => Status::Unavailable,
                    9 => Status::Malformed,
                    _ => return None,
                };
                Some(ServerFrame::Reply {
                    request_id,
                    status,
                    body: r.0.to_vec(),
                })
            }
            CLOSED => {
                let reason = match r.u8()? {
                    1 => CloseReason::SessionEnded,
                    2 => CloseReason::Replaced,
                    3 => CloseReason::Idle,
                    4 => CloseReason::ProtocolError,
                    5 => CloseReason::Shutdown,
                    6 => CloseReason::Overloaded,
                    _ => return None,
                };
                r.end()?;
                Some(ServerFrame::Closed { reason })
            }
            _ => None,
        }
    }
}

/// An auth request: the view whose page asks, an action the auth resource names and up to four text fields. A field
/// may hold a password, so nothing here implements `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct AuthRequest {
    /// The id of the open view the page belongs to; the client fills it in, never the page.
    pub view_id: u32,
    pub action: String,
    pub fields: Vec<String>,
}

impl AuthRequest {
    /// The request body. Panics on an action or a field the wire cannot carry.
    pub fn encode(&self) -> Vec<u8> {
        assert!(auth_action_ok(&self.action), "an auth action is [a-z0-9_], 1..32 bytes");
        assert!(self.fields.len() <= MAX_AUTH_REQUEST_FIELDS, "too many fields");
        let mut out = self.view_id.to_le_bytes().to_vec();
        put_str8(&mut out, &self.action);
        out.push(self.fields.len() as u8);
        for field in &self.fields {
            assert!(field.len() <= MAX_AUTH_REQUEST_FIELD_LEN, "a field is too long");
            put_str16(&mut out, field);
        }
        out
    }

    pub fn decode(body: &[u8]) -> Option<AuthRequest> {
        let mut r = Reader(body);
        let view_id = r.u32()?;
        let action = r.str8(MAX_NAME_LEN)?;
        if !auth_action_ok(action) {
            return None;
        }
        let count = usize::from(r.u8()?);
        if count > MAX_AUTH_REQUEST_FIELDS {
            return None;
        }
        let mut fields = Vec::with_capacity(count);
        for _ in 0..count {
            fields.push(r.str16(MAX_AUTH_REQUEST_FIELD_LEN)?.to_string());
        }
        r.end()?;
        Some(AuthRequest {
            view_id,
            action: action.to_string(),
            fields,
        })
    }
}

/// The auth resource's answer: whether it took the request and up to eight text fields for its page.
#[derive(Clone, PartialEq, Eq)]
pub struct AuthReply {
    pub ok: bool,
    pub fields: Vec<String>,
}

impl AuthReply {
    /// The reply body. Panics on a field the wire cannot carry.
    pub fn encode(&self) -> Vec<u8> {
        assert!(self.fields.len() <= MAX_AUTH_REPLY_FIELDS, "too many fields");
        let mut out = vec![u8::from(self.ok), self.fields.len() as u8];
        for field in &self.fields {
            assert!(field.len() <= MAX_AUTH_REPLY_FIELD_LEN, "a field is too long");
            put_str16(&mut out, field);
        }
        out
    }

    pub fn decode(body: &[u8]) -> Option<AuthReply> {
        let mut r = Reader(body);
        let ok = match r.u8()? {
            0 => false,
            1 => true,
            _ => return None,
        };
        let count = usize::from(r.u8()?);
        if count > MAX_AUTH_REPLY_FIELDS {
            return None;
        }
        let mut fields = Vec::with_capacity(count);
        for _ in 0..count {
            fields.push(r.str16(MAX_AUTH_REPLY_FIELD_LEN)?.to_string());
        }
        r.end()?;
        Some(AuthReply { ok, fields })
    }
}

/// One console line of an operator. A line may set a password, so this implements no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct OperatorRequest {
    pub line: String,
}

impl OperatorRequest {
    /// The request body. Panics on a line the wire cannot carry.
    pub fn encode(&self) -> Vec<u8> {
        assert!(
            operator_line_ok(&self.line),
            "a console line is 1..1024 bytes without control characters"
        );
        let mut out = Vec::new();
        put_str16(&mut out, &self.line);
        out
    }

    pub fn decode(body: &[u8]) -> Option<OperatorRequest> {
        let mut r = Reader(body);
        let line = r.str16(MAX_OPERATOR_LINE_LEN)?;
        r.end()?;
        operator_line_ok(line).then(|| OperatorRequest { line: line.to_string() })
    }
}

/// How the console took a line; the same four outcomes the local console has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatorOutcome {
    Success = 0,
    /// Neither the server nor a resource has such a command.
    Unknown = 1,
    /// The arguments are not what the command takes; nothing changed.
    Usage = 2,
    /// The server refused; nothing changed.
    Failed = 3,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorReply {
    pub outcome: OperatorOutcome,
    /// The console's answer was longer than `MAX_OPERATOR_TEXT_LEN` and `text` is its beginning.
    pub truncated: bool,
    pub text: String,
}

impl OperatorReply {
    /// A reply with `text` cut to what the wire carries, at a character boundary.
    pub fn new(outcome: OperatorOutcome, text: &str) -> OperatorReply {
        let mut end = text.len().min(MAX_OPERATOR_TEXT_LEN);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        OperatorReply {
            outcome,
            truncated: end < text.len(),
            text: text[..end].to_string(),
        }
    }

    /// The reply body. Panics on a text over the limit; `new` cuts it.
    pub fn encode(&self) -> Vec<u8> {
        assert!(self.text.len() <= MAX_OPERATOR_TEXT_LEN, "the text is too long");
        let mut out = vec![self.outcome as u8, u8::from(self.truncated)];
        put_str16(&mut out, &self.text);
        out
    }

    pub fn decode(body: &[u8]) -> Option<OperatorReply> {
        let mut r = Reader(body);
        let outcome = match r.u8()? {
            0 => OperatorOutcome::Success,
            1 => OperatorOutcome::Unknown,
            2 => OperatorOutcome::Usage,
            3 => OperatorOutcome::Failed,
            _ => return None,
        };
        let truncated = match r.u8()? {
            0 => false,
            1 => true,
            _ => return None,
        };
        let text = r.str16(MAX_OPERATOR_TEXT_LEN)?.to_string();
        r.end()?;
        Some(OperatorReply {
            outcome,
            truncated,
            text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(frame: &[u8]) -> &[u8] {
        assert_eq!(frame_len([frame[0], frame[1]]), frame.len() - 2);
        &frame[2..]
    }

    #[test]
    fn client_frames_round_trip() {
        let frames = [
            ClientFrame::Open {
                version: VERSION,
                role: Role::Player {
                    player_id: 7,
                    session_token: 0x0102_0304_0506_0708,
                    proof: None,
                },
            },
            ClientFrame::Open {
                version: VERSION,
                role: Role::Player {
                    player_id: 999,
                    session_token: u64::MAX,
                    proof: Some([9; PROOF_LEN]),
                },
            },
            ClientFrame::Open {
                version: VERSION,
                role: Role::Operator {
                    name: "night-shift_2".into(),
                    token: [3; OPERATOR_TOKEN_LEN],
                    session: [4; OPERATOR_SESSION_LEN],
                },
            },
            ClientFrame::Request {
                request_id: 5,
                consumer: Consumer::Auth as u8,
                version: AUTH_VERSION,
                body: vec![1, 2, 3],
            },
            ClientFrame::Cancel { request_id: 5 },
        ];
        for frame in frames {
            assert_eq!(ClientFrame::decode(body(&frame.encode())), Some(frame));
        }
    }

    #[test]
    fn server_frames_round_trip() {
        let frames = [
            ServerFrame::OpenOk {
                version: VERSION,
                last_request_id: 41,
                max_in_flight: 4,
                request_timeout_secs: 30,
            },
            ServerFrame::OpenReject {
                reason: OpenRefusal::Version,
                version: VERSION,
            },
            ServerFrame::Reply {
                request_id: 5,
                status: Status::Done,
                body: vec![0, 0],
            },
            ServerFrame::Reply {
                request_id: 6,
                status: Status::RateLimited,
                body: vec![],
            },
            ServerFrame::Closed {
                reason: CloseReason::SessionEnded,
            },
        ];
        for frame in frames {
            assert_eq!(ServerFrame::decode(body(&frame.encode())), Some(frame));
        }
    }

    #[test]
    fn a_frame_with_a_wrong_length_or_an_unknown_value_does_not_decode() {
        let open = ClientFrame::Open {
            version: VERSION,
            role: Role::Player {
                player_id: 1,
                session_token: 2,
                proof: None,
            },
        }
        .encode();
        let open = body(&open);
        assert!(ClientFrame::decode(&open[..open.len() - 1]).is_none(), "short");
        assert!(ClientFrame::decode(&[open, &[0]].concat()).is_none(), "trailing byte");
        let mut role = open.to_vec();
        role[3] = 9;
        assert!(ClientFrame::decode(&role).is_none(), "unknown role");
        let mut proof = open.to_vec();
        *proof.last_mut().expect("proof length") = 63;
        assert!(ClientFrame::decode(&proof).is_none(), "a proof of a wrong length");
        assert!(ClientFrame::decode(&[0x7F]).is_none(), "unknown frame");
        assert!(ClientFrame::decode(&[]).is_none(), "empty");
        assert!(
            ClientFrame::decode(&vec![REQUEST; MAX_CLIENT_FRAME + 1]).is_none(),
            "oversize"
        );
        assert!(
            ServerFrame::decode(&[REPLY, 1, 0, 0, 0, 99]).is_none(),
            "unknown status"
        );
        assert!(ServerFrame::decode(&[CLOSED, 1, 0]).is_none(), "trailing byte");
    }

    #[test]
    fn an_operator_name_outside_its_alphabet_does_not_decode() {
        let mut frame = vec![OPEN];
        frame.extend_from_slice(&VERSION.to_le_bytes());
        frame.push(ROLE_OPERATOR);
        frame.push(5);
        frame.extend_from_slice(b"Admin");
        frame.extend_from_slice(&[0; OPERATOR_TOKEN_LEN + OPERATOR_SESSION_LEN]);
        assert!(ClientFrame::decode(&frame).is_none());
        frame[5] = b'a';
        assert!(ClientFrame::decode(&frame).is_some());
    }

    #[test]
    fn the_secrets_of_an_open_stay_out_of_its_debug_text() {
        let player = Role::Player {
            player_id: 1,
            session_token: 0xDEAD_BEEF_DEAD_BEEF,
            proof: None,
        };
        assert!(!format!("{player:?}").to_lowercase().contains("dead"));
        let operator = Role::Operator {
            name: "ops".into(),
            token: [0xAB; OPERATOR_TOKEN_LEN],
            session: [0; OPERATOR_SESSION_LEN],
        };
        let text = format!("{operator:?}");
        assert!(text.contains("ops") && !text.contains("171") && !text.to_lowercase().contains("ab,"));
    }

    #[test]
    fn the_body_of_a_request_or_a_reply_stays_out_of_its_debug_text() {
        let request = ClientFrame::Request {
            request_id: 7,
            consumer: Consumer::Auth as u8,
            version: AUTH_VERSION,
            body: vec![0xAB; 3],
        };
        let text = format!("{request:?}");
        assert!(text.contains("request_id: 7") && text.contains("body_len: 3"), "{text}");
        assert!(!text.contains("171"), "{text}");
        let reply = ServerFrame::Reply {
            request_id: 7,
            status: Status::Done,
            body: vec![0xAB; 3],
        };
        let text = format!("{reply:?}");
        assert!(text.contains("Done") && text.contains("body_len: 3"), "{text}");
        assert!(!text.contains("171"), "{text}");
    }

    #[test]
    fn auth_bodies_round_trip_and_keep_their_limits() {
        let request = AuthRequest {
            view_id: 7,
            action: "login".into(),
            fields: vec!["name".into(), "p\u{e4}ss word".into()],
        };
        let bytes = request.encode();
        assert!(AuthRequest::decode(&bytes) == Some(request));
        assert!(AuthRequest::decode(&bytes[..bytes.len() - 1]).is_none());
        assert!(AuthRequest::decode(&[bytes.as_slice(), &[0]].concat()).is_none());

        let mut many = vec![7, 0, 0, 0, 5];
        many.extend_from_slice(b"login");
        many.push(MAX_AUTH_REQUEST_FIELDS as u8 + 1);
        many.extend(std::iter::repeat_n(0, 2 * (MAX_AUTH_REQUEST_FIELDS + 1)));
        assert!(AuthRequest::decode(&many).is_none(), "too many fields");

        let mut long = vec![7, 0, 0, 0, 5];
        long.extend_from_slice(b"login");
        long.push(1);
        long.extend_from_slice(&(MAX_AUTH_REQUEST_FIELD_LEN as u16 + 1).to_le_bytes());
        long.extend(std::iter::repeat_n(b'a', MAX_AUTH_REQUEST_FIELD_LEN + 1));
        assert!(AuthRequest::decode(&long).is_none(), "a field over the limit");

        let mut action = vec![7, 0, 0, 0, 5];
        action.extend_from_slice(b"Login");
        action.push(0);
        assert!(AuthRequest::decode(&action).is_none(), "an action outside its alphabet");

        let mut text = vec![7, 0, 0, 0, 5];
        text.extend_from_slice(b"login");
        text.extend_from_slice(&[1, 2, 0, 0xFF, 0xFE]);
        assert!(AuthRequest::decode(&text).is_none(), "a field that is not UTF-8");

        let reply = AuthReply {
            ok: true,
            fields: vec!["welcome".into()],
        };
        assert!(AuthReply::decode(&reply.encode()) == Some(reply));
        assert!(AuthReply::decode(&[2, 0]).is_none());
    }

    #[test]
    fn operator_bodies_round_trip_and_a_long_answer_is_cut_at_a_character() {
        let request = OperatorRequest {
            line: "ban 5 10 bad manners".into(),
        };
        assert!(OperatorRequest::decode(&request.encode()) == Some(request));
        let mut control = vec![3, 0];
        control.extend_from_slice(b"a\nb");
        assert!(OperatorRequest::decode(&control).is_none(), "a control character");
        assert!(OperatorRequest::decode(&[0, 0]).is_none(), "an empty line");

        let reply = OperatorReply::new(OperatorOutcome::Usage, "usage: ban <id>");
        assert!(!reply.truncated);
        assert_eq!(OperatorReply::decode(&reply.encode()), Some(reply));

        let long = "\u{44f}".repeat(MAX_OPERATOR_TEXT_LEN / 2 + 10);
        let cut = OperatorReply::new(OperatorOutcome::Success, &long);
        assert!(cut.truncated && cut.text.len() <= MAX_OPERATOR_TEXT_LEN);
        assert_eq!(OperatorReply::decode(&cut.encode()), Some(cut));
    }
}
