//! Connection packets: hello, keepalive, reject, kick, acknowledgements and the server query
//! (docs/protocol/connection.md).

use super::*;

/// `ServerKeepalive.rtt_ms` before the connection's first round-trip sample; a measured one is capped one below.
pub const KEEPALIVE_NO_RTT: u16 = u16::MAX;

/// The asker's nonce of a server query, the server identity key and an Ed25519 signature.
pub const NONCE_LEN: usize = 32;

pub const SERVER_KEY_LEN: usize = 32;

pub const SIGNATURE_LEN: usize = 64;

/// The binding of a game connection, which the handshake proofs cover. docs/protocol/connection.md §Handshake.
pub use dlmp_game::BINDING_LEN;

/// What a credential proof covers besides the server key and the connection's binding.
pub const CREDENTIAL_CONTEXT: &[u8] = b"DarqlineMP credential\0";

pub const CREDENTIAL_KEY_LEN: usize = 32;

/// Largest `ReliableBundle` the server sends: one game connection datagram at the minimum path MTU
/// (`dlmp_game::MAX_DATAGRAM_LEN`). A packet that would not fit with the others travels on its own.
pub const RELIABLE_BUNDLE_MAX_LEN: usize = dlmp_game::MAX_DATAGRAM_LEN;

/// The server-scoped credential a `ClientHello` may carry: the player's public key for this server and its Ed25519
/// signature over `credential_message`. All zeros: none. docs/protocol/connection.md §Handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelloCredential {
    pub key: [u8; CREDENTIAL_KEY_LEN],
    pub proof: [u8; SIGNATURE_LEN],
}

impl HelloCredential {
    pub const NONE: HelloCredential = HelloCredential {
        key: [0; CREDENTIAL_KEY_LEN],
        proof: [0; SIGNATURE_LEN],
    };

    /// Whether the Hello carries a credential at all; a zero key is none, whatever the proof.
    pub fn present(&self) -> bool {
        self.key != [0; CREDENTIAL_KEY_LEN]
    }

    /// Whether `proof` is the key's signature for this server and the connection of `binding`. A key that is no curve
    /// point, or a weak one, fails.
    pub fn verify(&self, server_key: &[u8; SERVER_KEY_LEN], binding: &[u8; BINDING_LEN]) -> bool {
        let Ok(key) = ed25519_dalek::VerifyingKey::from_bytes(&self.key) else {
            return false;
        };
        let signature = ed25519_dalek::Signature::from_bytes(&self.proof);
        key.verify_strict(&credential_message(server_key, binding), &signature)
            .is_ok()
    }
}

/// What a credential proof signs: bound to the server (its key) and to one connection (its binding), so it is useless
/// anywhere else.
pub fn credential_message(server_key: &[u8; SERVER_KEY_LEN], binding: &[u8; BINDING_LEN]) -> Vec<u8> {
    [CREDENTIAL_CONTEXT, server_key, binding].concat()
}

/// The first byte of a server query and of its answer; no game packet uses it. docs/protocol/connection.md §Server query.
pub const QUERY_PACKET_ID: u8 = 0xFF;
pub const QUERY_MAGIC: [u8; 4] = *b"DQRY";
pub const QUERY_VERSION: u8 = 2;
/// A request is padded to at least this many bytes, so no answer is larger than the request that drew it.
pub const QUERY_REQUEST_LEN: usize = 512;
/// A request padded to at least this many bytes gets the answer with the server's listing fields after the rotations.
pub const QUERY_FIELDS_REQUEST_LEN: usize = 1024;
pub const QUERY_SIGNATURE_CONTEXT: &[u8] = b"DarqlineMP query\0";
/// The longest `mode` a query answer carries (`dlmp.set_mode_text`), bytes of UTF-8.
pub const MODE_TEXT_LEN: usize = 32;
/// The longest `map` a query answer carries (`dlmp.set_map_text`), bytes of UTF-8.
pub const MAP_TEXT_LEN: usize = 32;
/// The longest `language` a query answer carries (`language` in `server.toml`), bytes of UTF-8.
pub const LANGUAGE_LEN: usize = 48;
/// The longest `website` link a query answer carries, bytes.
pub const WEBSITE_LEN: usize = 128;
/// The longest `discord` invite link a query answer carries, bytes.
pub const DISCORD_LEN: usize = 64;
const QUERY_VERSION_TEXT_LEN: usize = 32;
const QUERY_NAME_LEN: usize = 64;
/// The newest key rotation statements an answer carries.
pub const QUERY_MAX_ROTATIONS: usize = 2;
// packet_id, magic, query_version and the server key: what the signature covers ahead of the body.
const QUERY_HEAD_LEN: usize = 1 + 4 + 1 + SERVER_KEY_LEN;

/// The nonce of a well-formed query; None for anything else, which gets no answer.
pub fn read_query_request(buf: &[u8]) -> Option<[u8; NONCE_LEN]> {
    if buf.len() < QUERY_REQUEST_LEN || buf[0] != QUERY_PACKET_ID || buf[1..5] != QUERY_MAGIC {
        return None;
    }
    // buf[5] is the newest query_version the asker reads; there is one format, whose fields only grow at the end.
    buf[6..6 + NONCE_LEN].try_into().ok()
}

/// What a query answer reports. A string longer than its field is cut at a character boundary rather than breaking the
/// format.
pub struct QueryAnswer<'a> {
    pub server_version: &'a str,
    pub minimum_client_version: &'a str,
    pub name: &'a str,
    pub mode: &'a str,
    pub players: u16,
    pub max_players: u16,
    /// Joining needs the server password.
    pub password: bool,
    /// Key rotation statements, oldest first, as (previous key, its signature); the answer carries the newest
    /// `QUERY_MAX_ROTATIONS`.
    pub rotations: &'a [([u8; SERVER_KEY_LEN], [u8; SIGNATURE_LEN])],
    /// The listing fields, for a request of at least `QUERY_FIELDS_REQUEST_LEN` bytes; None ends the answer after the
    /// rotations.
    pub fields: Option<QueryFields<'a>>,
}

/// What the server list shows of a server besides its name, mode and players; empty strings when unset.
#[derive(Clone, Copy)]
pub struct QueryFields<'a> {
    pub map: &'a str,
    pub language: &'a str,
    pub website: &'a str,
    pub discord: &'a str,
}

// A string cut to `limit` bytes at a character boundary.
fn put_query_str(body: &mut Writer, text: &str, limit: usize) {
    let mut end = text.len().min(limit);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    body.u8(end as u8);
    body.bytes(&text.as_bytes()[..end]);
}

/// A query answer before its signature: the head with the server key and the body. The signature goes between them.
pub struct UnsignedQueryAnswer {
    head: Vec<u8>,
    body: Vec<u8>,
}

impl UnsignedQueryAnswer {
    pub fn new(server_key: &[u8; SERVER_KEY_LEN], answer: &QueryAnswer<'_>) -> Self {
        let mut head = Writer(Vec::with_capacity(QUERY_HEAD_LEN));
        head.u8(QUERY_PACKET_ID);
        head.bytes(&QUERY_MAGIC);
        head.u8(QUERY_VERSION);
        head.bytes(server_key);
        let mut body = Writer(Vec::new());
        body.put(PROTOCOL_VERSION);
        for (text, limit) in [
            (answer.server_version, QUERY_VERSION_TEXT_LEN),
            (answer.minimum_client_version, QUERY_VERSION_TEXT_LEN),
            (answer.name, QUERY_NAME_LEN),
            (answer.mode, MODE_TEXT_LEN),
        ] {
            put_query_str(&mut body, text, limit);
        }
        body.put(answer.players);
        body.put(answer.max_players);
        body.u8(u8::from(answer.password)); // flags: bit 0, a password
        // Each statement names the key before and is signed by it; the key after is the next statement's, or this one's.
        let rotations = &answer.rotations[answer.rotations.len().saturating_sub(QUERY_MAX_ROTATIONS)..];
        body.u8(rotations.len() as u8);
        for (previous, signature) in rotations {
            body.bytes(previous);
            body.bytes(signature);
        }
        if let Some(fields) = answer.fields {
            for (text, limit) in [
                (fields.map, MAP_TEXT_LEN),
                (fields.language, LANGUAGE_LEN),
                (fields.website, WEBSITE_LEN),
                (fields.discord, DISCORD_LEN),
            ] {
                put_query_str(&mut body, text, limit);
            }
        }
        Self {
            head: head.0,
            body: body.0,
        }
    }

    /// What the server identity signs for the query that carried `nonce`.
    pub fn signed_message(&self, nonce: &[u8; NONCE_LEN]) -> Vec<u8> {
        [QUERY_SIGNATURE_CONTEXT, nonce, &self.head, &self.body].concat()
    }

    /// The answer's bytes with the signature of `signed_message`.
    pub fn signed(self, signature: &[u8; SIGNATURE_LEN]) -> Vec<u8> {
        [self.head, signature.to_vec(), self.body].concat()
    }
}

const PKT_CLIENT_HELLO: u8 = 0x01;

const PKT_SERVER_HELLO: u8 = 0x02;

const PKT_PLAYER_LEAVE: u8 = 0x06;

const PKT_CLIENT_ACK: u8 = 0x0E;

const PKT_SERVER_ACK: u8 = 0x0F;

const PKT_KICK_NOTIFY: u8 = 0x14;

const PKT_CONNECT_REJECT: u8 = 0x76;

const PKT_SERVER_KEEPALIVE: u8 = 0x8C;

const PKT_CLIENT_PONG: u8 = 0x9F;

const PKT_AUTH_ACCEPTED: u8 = 0xA1;

const PKT_AUTH_ASSERTION: u8 = 0xA2;

const PKT_JOIN_QUEUED: u8 = 0xC5;

const PKT_REDIRECT_OFFER: u8 = 0xD2;

const PKT_REDIRECT_RESPONSE: u8 = 0xD3;

/// The host field of a `RedirectOffer`: a DNS name or an IPv4 address, at most this many bytes of ASCII.
pub const REDIRECT_HOST_LEN: usize = 253;

/// A host a `RedirectOffer` may name: ASCII letters, digits, `-` and `.`, labels of 1..=63 bytes that neither start nor
/// end with `-`. Empty is the address the player joined by.
pub fn redirect_host_ok(host: &str) -> bool {
    host.is_empty()
        || (host.len() <= REDIRECT_HOST_LEN
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }))
}

/// The text of a NUL-padded field: its bytes before the first NUL, if only NULs follow them.
fn padded_text(field: &[u8]) -> Option<&str> {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    if field[end..].iter().any(|&b| b != 0) {
        return None;
    }
    std::str::from_utf8(&field[..end]).ok()
}

/// Whether a `RedirectOffer`'s fields are acceptable: a host `redirect_host_ok` takes, a port, and no password or one
/// `text::password_ok` takes.
pub fn redirect_offer_ok(host: &[u8; REDIRECT_HOST_LEN], port: u16, password: &[u8; MAX_PASSWORD_BYTES]) -> bool {
    let host_ok = padded_text(host).is_some_and(redirect_host_ok);
    let password_ok = padded_text(password).is_some_and(|p| p.is_empty() || crate::text::password_ok(p));
    host_ok && port != 0 && password_ok
}

/// A nickname is 3..=32 Unicode scalar values (and at most `NAME_LEN` bytes of UTF-8).
pub const MIN_NAME_CHARS: usize = 3;

pub const MAX_NAME_CHARS: usize = 32;

/// Bytes of the JWT an `AuthAssertion` carries.
pub const AUTH_ASSERTION_LEN: usize = 1024;

/// A JWT in compact form: three base64url parts, nothing else.
pub fn auth_assertion_str_ok(jwt: &str) -> bool {
    !jwt.is_empty()
        && jwt.len() <= AUTH_ASSERTION_LEN
        && jwt.split('.').count() == 3
        && jwt
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// The width of a `ConnectReject` reason text.
pub const CONNECT_REJECT_TEXT_LEN: usize = 20;

/// The server password: 1..=64 bytes of UTF-8 without control characters; an empty one is no password.
pub const MAX_PASSWORD_BYTES: usize = 64;

pub const PASSWORD_PROOF_LEN: usize = 32;

/// Comes first in what the password proof covers, so it proves nothing for any other message.
pub const PASSWORD_PROOF_CONTEXT: &[u8] = b"DarqlineMP password\0";

/// PBKDF2 rounds of the password key: a guess costs this many HMACs, a join and a password change one derivation (a
/// fraction of a second).
pub const PASSWORD_KEY_ROUNDS: u32 = 600_000;

/// The key a password proof is made with: PBKDF2-HMAC-SHA256 of the password, salted by the context and the server's key, so
/// a guess is slow and holds for one server only.
pub fn password_key(password: &[u8], server_key: &[u8; SERVER_KEY_LEN]) -> [u8; PASSWORD_PROOF_LEN] {
    use hmac::Mac;
    let prf = hmac::Hmac::<sha2::Sha256>::new_from_slice(password).expect("HMAC takes a key of any length");
    let mut round = prf.clone();
    round.update(PASSWORD_PROOF_CONTEXT);
    round.update(server_key);
    round.update(&1u32.to_be_bytes()); // the only block: the key is one hash long
    let mut u: [u8; PASSWORD_PROOF_LEN] = round.finalize().into_bytes().into();
    let mut key = u;
    for _ in 1..PASSWORD_KEY_ROUNDS {
        let mut round = prf.clone();
        round.update(&u);
        u = round.finalize().into_bytes().into();
        key.iter_mut().zip(u).for_each(|(k, b)| *k ^= b);
    }
    key
}

/// The proof that a `ClientHello` knows the password of `key` (`password_key`): HMAC-SHA256 over the context, the server's
/// key and the connection's binding. Useless on another connection or at another server.
pub fn password_proof(
    key: &[u8; PASSWORD_PROOF_LEN],
    server_key: &[u8; SERVER_KEY_LEN],
    binding: &[u8; BINDING_LEN],
) -> [u8; PASSWORD_PROOF_LEN] {
    use hmac::Mac;
    password_mac(key, server_key, binding).finalize().into_bytes().into()
}

/// Whether `proof` is the password proof for these values, compared in constant time.
pub fn password_proof_ok(
    key: &[u8; PASSWORD_PROOF_LEN],
    server_key: &[u8; SERVER_KEY_LEN],
    binding: &[u8; BINDING_LEN],
    proof: &[u8; PASSWORD_PROOF_LEN],
) -> bool {
    use hmac::Mac;
    password_mac(key, server_key, binding).verify_slice(proof).is_ok()
}

fn password_mac(
    key: &[u8; PASSWORD_PROOF_LEN],
    server_key: &[u8; SERVER_KEY_LEN],
    binding: &[u8; BINDING_LEN],
) -> hmac::Hmac<sha2::Sha256> {
    use hmac::Mac;
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(PASSWORD_PROOF_CONTEXT);
    mac.update(server_key);
    mac.update(binding);
    mac
}

/// Why a new connection was refused. Wire: u8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ConnectRefusal {
    InvalidName = 1,
    NameTaken = 2,
    ServerFull = 3,
    Gamemode = 4,
    TooManyConnections = 5,
    Banned = 6,
    // The server has a password and the Hello proved another or none.
    WrongPassword = 7,
    // Too many wrong passwords from the address: not checked now; `ban_seconds` is the wait.
    PasswordAttempts = 8,
    // The configured auth resource is not running: nobody is let in until it is (ADR 0052).
    AuthUnavailable = 9,
    // The Hello's credential proof does not verify for this server and connection.
    InvalidCredential = 10,
}

impl ConnectRefusal {
    fn from_wire(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::InvalidName),
            2 => Some(Self::NameTaken),
            3 => Some(Self::ServerFull),
            4 => Some(Self::Gamemode),
            5 => Some(Self::TooManyConnections),
            6 => Some(Self::Banned),
            7 => Some(Self::WrongPassword),
            8 => Some(Self::PasswordAttempts),
            9 => Some(Self::AuthUnavailable),
            10 => Some(Self::InvalidCredential),
            _ => None,
        }
    }
}

impl Inbound {
    pub(super) fn decode_connection(id: u8, payload: &[u8]) -> Option<Inbound> {
        match id {
            PKT_CLIENT_HELLO => {
                let mut r = Reader::new(payload);
                let version = r.u16()?;
                let name = r.name()?;
                let password_proof = r.array()?;
                let credential = HelloCredential {
                    key: r.array()?,
                    proof: r.array()?,
                };
                let packet = Inbound::ClientHello {
                    version,
                    name,
                    password_proof,
                    credential,
                };
                r.finish(packet)
            }
            PKT_CLIENT_ACK => {
                let mut r = Reader::new(payload);
                let packet = Inbound::ClientAck { ack: r.u32()? };
                r.finish(packet)
            }
            PKT_AUTH_ASSERTION => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let len = u16::from_le_bytes([r.u8()?, r.u8()?]);
                let jwt: [u8; AUTH_ASSERTION_LEN] = r.array()?;
                let text = std::str::from_utf8(jwt.get(..usize::from(len))?).ok()?;
                if !auth_assertion_str_ok(text) || jwt[usize::from(len)..].iter().any(|&b| b != 0) {
                    return None;
                }
                r.finish(Inbound::AuthAssertion { event_id, len, jwt })
            }
            PKT_CLIENT_PONG => {
                let mut r = Reader::new(payload);
                let packet = Inbound::ClientPong { nonce: r.u32()? };
                r.finish(packet)
            }
            PKT_REDIRECT_RESPONSE => {
                let mut r = Reader::new(payload);
                let packet = Inbound::RedirectResponse {
                    event_id: r.u32()?,
                    redirect_id: r.u32()?,
                    accept: r.u8()?,
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
    pub(super) fn encode_connection(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Inbound::ClientHello {
                version,
                name,
                password_proof,
                credential,
            } => {
                let mut b = Writer::new(PKT_CLIENT_HELLO);
                b.put(version);
                b.bytes(&name);
                b.bytes(&password_proof);
                b.bytes(&credential.key);
                b.bytes(&credential.proof);
                b.finish()
            }
            Inbound::ClientAck { ack } => {
                let mut b = Writer::new(PKT_CLIENT_ACK);
                b.put(ack);
                b.finish()
            }
            Inbound::AuthAssertion { event_id, len, jwt } => {
                let mut b = Writer::new(PKT_AUTH_ASSERTION);
                b.put(event_id);
                b.put(len);
                b.bytes(&jwt);
                b.finish()
            }
            Inbound::ClientPong { nonce } => {
                let mut b = Writer::new(PKT_CLIENT_PONG);
                b.put(nonce);
                b.finish()
            }
            Inbound::RedirectResponse {
                event_id,
                redirect_id,
                accept,
            } => {
                let mut b = Writer::new(PKT_REDIRECT_RESPONSE);
                b.put(event_id);
                b.put(redirect_id);
                b.u8(accept);
                b.finish()
            }
            _ => return None,
        })
    }
}

impl Outbound {
    pub(super) fn encode_connection(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Outbound::ServerKeepalive { nonce, rtt_ms } => {
                let mut b = Writer::new(PKT_SERVER_KEEPALIVE);
                b.put(nonce);
                b.put(rtt_ms);
                b.finish()
            }
            Outbound::ServerHello {
                version,
                id,
                token,
                player_token,
                time_hours,
                time_minutes,
                weather,
                driveby_intervals,
                garage_doors,
                client_files_port,
                control_port,
                auth_pending,
                voice,
            } => {
                let mut b = Writer::new(PKT_SERVER_HELLO);
                b.put(version);
                b.put(id);
                b.put(token);
                b.put(player_token);
                b.u8(time_hours); // world baseline: time-of-day + weather id
                b.u8(time_minutes);
                b.u8(weather);
                for i in driveby_intervals {
                    b.put(i);
                }
                b.put(garage_doors);
                b.put(client_files_port);
                b.put(control_port);
                b.u8(u8::from(auth_pending));
                b.u8(u8::from(voice));
                b.finish()
            }
            Outbound::JoinQueued { ahead } => {
                let mut b = Writer::new(PKT_JOIN_QUEUED);
                b.put(ahead);
                b.finish()
            }
            Outbound::PlayerLeave { id, player_token } => {
                let mut b = Writer::new(PKT_PLAYER_LEAVE);
                b.put(id);
                b.put(player_token);
                b.finish()
            }
            Outbound::ServerAck { ack } => {
                let mut b = Writer::new(PKT_SERVER_ACK);
                b.put(ack);
                b.finish()
            }
            Outbound::ConnectReject {
                reason,
                text,
                ban_seconds,
            } => {
                let mut b = Writer::new(PKT_CONNECT_REJECT);
                b.u8(reason as u8);
                b.bytes(&text);
                b.put(ban_seconds);
                b.finish()
            }
            Outbound::AuthAccepted { event_id } => {
                let mut b = Writer::new(PKT_AUTH_ACCEPTED);
                b.put(event_id);
                b.finish()
            }
            Outbound::KickNotify { reason } => {
                let mut b = Writer::new(PKT_KICK_NOTIFY);
                b.bytes(&reason);
                b.finish()
            }
            Outbound::RedirectOffer {
                event_id,
                redirect_id,
                ref host,
                port,
                password,
            } => {
                let mut b = Writer::new(PKT_REDIRECT_OFFER);
                b.put(event_id);
                b.put(redirect_id);
                b.bytes(&host[..]);
                b.put(port);
                b.bytes(&password);
                b.finish()
            }
            _ => return None,
        })
    }
    pub(super) fn decode_connection(id: u8, payload: &[u8]) -> Option<Outbound> {
        match id {
            PKT_SERVER_HELLO => {
                let mut r = Reader::new(payload);
                let (version, id, token, player_token) = (r.u16()?, r.u32()?, r.u64()?, r.u32()?);
                let (time_hours, time_minutes, weather) = (r.u8()?, r.u8()?, r.u8()?); // world baseline
                let mut driveby_intervals = [0u16; DRIVEBY_WEAPON_COUNT];
                for v in &mut driveby_intervals {
                    *v = r.u16()?;
                }
                let garage_doors = r.u64()?;
                let (client_files_port, control_port) = (r.u16()?, r.u16()?);
                if client_files_port == 0 || control_port == 0 {
                    return None;
                }
                let (auth_pending, voice) = (r.flag()?, r.flag()?);
                let packet = Outbound::ServerHello {
                    version,
                    id,
                    token,
                    player_token,
                    time_hours,
                    time_minutes,
                    weather,
                    driveby_intervals,
                    garage_doors,
                    client_files_port,
                    control_port,
                    auth_pending,
                    voice,
                };
                r.finish(packet)
            }
            PKT_SERVER_KEEPALIVE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::ServerKeepalive {
                    nonce: r.u32()?,
                    rtt_ms: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_JOIN_QUEUED => {
                let mut r = Reader::new(payload);
                let packet = Outbound::JoinQueued { ahead: r.u16()? };
                r.finish(packet)
            }
            PKT_PLAYER_LEAVE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::PlayerLeave {
                    id: r.u32()?,
                    player_token: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_SERVER_ACK => {
                let mut r = Reader::new(payload);
                let packet = Outbound::ServerAck { ack: r.u32()? };
                r.finish(packet)
            }
            PKT_CONNECT_REJECT => {
                let mut r = Reader::new(payload);
                let packet = Outbound::ConnectReject {
                    reason: ConnectRefusal::from_wire(r.u8()?)?,
                    text: r.array()?,
                    ban_seconds: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_AUTH_ACCEPTED => {
                let mut r = Reader::new(payload);
                let packet = Outbound::AuthAccepted { event_id: r.u32()? };
                r.finish(packet)
            }
            PKT_KICK_NOTIFY => {
                let mut r = Reader::new(payload);
                let packet = Outbound::KickNotify { reason: r.reason()? };
                r.finish(packet)
            }
            PKT_REDIRECT_OFFER => {
                let mut r = Reader::new(payload);
                let (event_id, redirect_id) = (r.u32()?, r.u32()?);
                let host: [u8; REDIRECT_HOST_LEN] = r.array()?;
                let port = r.u16()?;
                let password: [u8; MAX_PASSWORD_BYTES] = r.array()?;
                if !redirect_offer_ok(&host, port, &password) {
                    return None;
                }
                r.finish(Outbound::RedirectOffer {
                    event_id,
                    redirect_id,
                    host: Box::new(host),
                    port,
                    password,
                })
            }
            _ => None,
        }
    }
}
