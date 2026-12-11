//! The handshake: a cookie that proves the client's address, then Noise NN, whose hash the server signs with its
//! identity key. Every datagram of it is sealed (`mask`) and padded to a random length, and no answer is longer than
//! the datagram it answers.

use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use snow::HandshakeState;

use crate::mask::{self, Mask};
use crate::random::Random;
use crate::session::{Connection, MASK_KEY_LEN};
use crate::{BINDING_LEN, IDENTITY_LEN};

const NOISE: &str = "Noise_NN_25519_AESGCM_BLAKE2s";
/// Mixed into the handshake hash with the server's identity key.
const PROLOGUE: &[u8] = b"DarqlineMP game\0";
/// What the server's signature covers before the handshake hash.
const SIGNATURE_CONTEXT: &[u8] = b"DarqlineMP game handshake\0";

pub const COOKIE_REQUEST: u8 = 1;
pub const COOKIE: u8 = 2;
pub const INIT: u8 = 3;
pub const RESPONSE: u8 = 4;

pub const NONCE_LEN: usize = 16;
pub const COOKIE_LEN: usize = 16;
/// Noise NN's first message: the client's ephemeral key.
pub(crate) const FIRST_LEN: usize = 32;
/// The payload of Noise NN's second message: the packet number mask keys, client's then server's.
pub(crate) const KEYS_LEN: usize = 2 * MASK_KEY_LEN;
/// Noise NN's second message: the server's ephemeral key and the sealed keys.
pub(crate) const SECOND_LEN: usize = 32 + KEYS_LEN + 16;
pub(crate) const SIGNATURE_LEN: usize = 64;

pub(crate) const COOKIE_REPLY_LEN: usize = mask::OVERHEAD + NONCE_LEN + COOKIE_LEN;
pub(crate) const RESPONSE_LEN: usize = mask::OVERHEAD + SECOND_LEN + SIGNATURE_LEN;
/// The lengths a client pads its cookie request and its handshake to: never shorter than the answers.
pub(crate) const COOKIE_REQUEST_LENS: (usize, usize) = (96, 192);
pub(crate) const INIT_LENS: (usize, usize) = (256, 384);

/// A cookie stays valid for one to two of these from when the server gave it.
const COOKIE_ROTATION: Duration = Duration::from_secs(60);

pub(crate) fn noise(random: &Random) -> snow::Builder<'static> {
    random.noise(NOISE.parse().expect("a valid Noise pattern"))
}

pub(crate) fn prologue(identity: &[u8; IDENTITY_LEN]) -> Vec<u8> {
    [PROLOGUE, identity.as_slice()].concat()
}

fn signed(hash: &[u8]) -> Vec<u8> {
    [SIGNATURE_CONTEXT, hash].concat()
}

/// What the client's next handshake datagram did.
pub enum ClientStep {
    /// Not an answer to this handshake.
    Ignored,
    /// The handshake moved on: send `ClientHandshake::datagram` now.
    Send,
    /// The server proved its identity: the connection is established.
    Done(Box<Connection>),
    /// An answer that is not signed by the identity key this client expects: the handshake started over, so send
    /// `ClientHandshake::datagram` now. Anyone who saw the start can forge such an answer, so it proves nothing alone.
    WrongIdentity,
}

/// The client's end of a handshake with the holder of one identity key.
pub struct ClientHandshake {
    random: Random,
    mask: Mask,
    identity: VerifyingKey,
    prologue: Vec<u8>,
    nonce: [u8; NONCE_LEN],
    noise: Option<HandshakeState>,
    datagram: Vec<u8>,
}

impl ClientHandshake {
    /// None when `identity` is no Ed25519 key.
    pub fn new(identity: &[u8; IDENTITY_LEN]) -> Option<ClientHandshake> {
        Self::drawing(identity, Random::OS)
    }

    /// `new` with its randomness from `random`.
    #[cfg(feature = "test-support")]
    pub fn with_random(identity: &[u8; IDENTITY_LEN], random: Random) -> Option<ClientHandshake> {
        Self::drawing(identity, random)
    }

    fn drawing(identity: &[u8; IDENTITY_LEN], random: Random) -> Option<ClientHandshake> {
        let verifying = VerifyingKey::from_bytes(identity).ok()?;
        let mut handshake = ClientHandshake {
            random,
            mask: Mask::new(identity),
            identity: verifying,
            prologue: prologue(identity),
            nonce: [0u8; NONCE_LEN],
            noise: None,
            datagram: Vec::new(),
        };
        handshake.restart();
        Some(handshake)
    }

    // Back to the cookie request, with a new nonce.
    fn restart(&mut self) {
        self.random.fill(&mut self.nonce);
        self.noise = None;
        self.datagram = self.mask.seal(
            &self.random,
            COOKIE_REQUEST,
            &self.nonce,
            self.random.between(COOKIE_REQUEST_LENS.0, COOKIE_REQUEST_LENS.1),
        );
    }

    /// The datagram to send now, and again every `RESEND` while no answer comes.
    pub fn datagram(&self) -> &[u8] {
        &self.datagram
    }

    pub fn handle(&mut self, datagram: &[u8]) -> ClientStep {
        let Some((kind, body)) = self.mask.open(datagram) else {
            return ClientStep::Ignored;
        };
        match (kind, self.noise.is_some()) {
            (COOKIE, false) if body.len() >= NONCE_LEN + COOKIE_LEN && body[..NONCE_LEN] == self.nonce => {
                self.start(&body[NONCE_LEN..NONCE_LEN + COOKIE_LEN])
            }
            (RESPONSE, true) if body.len() >= SECOND_LEN + SIGNATURE_LEN => self.finish(&body),
            _ => ClientStep::Ignored,
        }
    }

    fn start(&mut self, cookie: &[u8]) -> ClientStep {
        let Ok(mut noise) = noise(&self.random)
            .prologue(&self.prologue)
            .and_then(|builder| builder.build_initiator())
        else {
            return ClientStep::Ignored;
        };
        // Snow wants room for a tag even where the message has none.
        let mut first = [0u8; FIRST_LEN + 16];
        if noise.write_message(&[], &mut first) != Ok(FIRST_LEN) {
            return ClientStep::Ignored;
        }
        let first = &first[..FIRST_LEN];
        self.datagram = self.mask.seal(
            &self.random,
            INIT,
            &[cookie, first].concat(),
            self.random.between(INIT_LENS.0, INIT_LENS.1),
        );
        self.noise = Some(noise);
        ClientStep::Send
    }

    fn finish(&mut self, body: &[u8]) -> ClientStep {
        let Some(mut noise) = self.noise.take() else {
            return ClientStep::Ignored;
        };
        let mut keys = [0u8; KEYS_LEN];
        if noise.read_message(&body[..SECOND_LEN], &mut keys) != Ok(KEYS_LEN) {
            // Not the server's answer to this handshake; the state is spent, so the client starts over.
            self.restart();
            return ClientStep::Send;
        }
        let mut binding = [0u8; BINDING_LEN];
        binding.copy_from_slice(noise.get_handshake_hash());
        let signature = Signature::from_bytes(
            body[SECOND_LEN..SECOND_LEN + SIGNATURE_LEN]
                .try_into()
                .expect("a 64-byte signature"),
        );
        if self.identity.verify(&signed(&binding), &signature).is_err() {
            self.restart();
            return ClientStep::WrongIdentity;
        }
        let Ok(transport) = noise.into_stateless_transport_mode() else {
            return ClientStep::Ignored;
        };
        let (mine, theirs) = split_keys(&keys);
        ClientStep::Done(Box::new(Connection::new(transport, mine, theirs, binding)))
    }
}

/// A handshake datagram the server can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// A client asks for a cookie; `len` is its datagram's length, which the answer does not exceed.
    Cookie { nonce: [u8; NONCE_LEN], len: usize },
    /// A client starts the handshake. `first` names the attempt: a datagram sent again carries the same one.
    Init {
        cookie: [u8; COOKIE_LEN],
        first: [u8; FIRST_LEN],
        len: usize,
    },
}

/// The server's end of every handshake.
pub struct Responder {
    random: Random,
    mask: Mask,
    signing: SigningKey,
    prologue: Vec<u8>,
    secret: [u8; 32],
    previous: [u8; 32],
    /// When `secret` was made.
    rotated: Instant,
    /// When `previous` was made: it holds until two rotations past that, however long the server stayed idle.
    previous_made: Instant,
}

impl Responder {
    /// The responder for the holder of the Ed25519 secret key `seed`.
    pub fn new(seed: &[u8; 32], now: Instant) -> Responder {
        Self::drawing(seed, now, Random::OS)
    }

    /// `new` with its randomness from `random`.
    #[cfg(feature = "test-support")]
    pub fn with_random(seed: &[u8; 32], now: Instant, random: Random) -> Responder {
        Self::drawing(seed, now, random)
    }

    fn drawing(seed: &[u8; 32], now: Instant, random: Random) -> Responder {
        let signing = SigningKey::from_bytes(seed);
        let identity = signing.verifying_key().to_bytes();
        let mut secret = [0u8; 32];
        random.fill(&mut secret);
        Responder {
            random,
            mask: Mask::new(&identity),
            signing,
            prologue: prologue(&identity),
            secret,
            previous: secret,
            rotated: now,
            previous_made: now,
        }
    }

    /// What a datagram from an address without a connection asks for; None for anything else.
    pub fn open(&self, datagram: &[u8]) -> Option<Request> {
        let (kind, body) = self.mask.open(datagram)?;
        match kind {
            // An answer must fit in the request: a shorter request gets none.
            COOKIE_REQUEST if body.len() >= NONCE_LEN && datagram.len() >= COOKIE_REPLY_LEN => Some(Request::Cookie {
                nonce: body[..NONCE_LEN].try_into().ok()?,
                len: datagram.len(),
            }),
            INIT if body.len() >= COOKIE_LEN + FIRST_LEN && datagram.len() >= RESPONSE_LEN => Some(Request::Init {
                cookie: body[..COOKIE_LEN].try_into().ok()?,
                first: body[COOKIE_LEN..COOKIE_LEN + FIRST_LEN].try_into().ok()?,
                len: datagram.len(),
            }),
            _ => None,
        }
    }

    /// The cookie for `from`, answering a cookie request of `len` bytes.
    pub fn cookie(&mut self, nonce: &[u8; NONCE_LEN], from: SocketAddr, len: usize, now: Instant) -> Vec<u8> {
        self.rotate(now);
        let cookie = cookie(&self.secret, from);
        self.mask.seal(
            &self.random,
            COOKIE,
            &[nonce.as_slice(), cookie.as_slice()].concat(),
            self.random.between(COOKIE_REPLY_LEN, len),
        )
    }

    /// Whether `cookie` is one this server gave `from` lately: a cheap check that proves the address before anything is
    /// charged to it.
    pub fn cookie_valid(&mut self, cookie: &[u8; COOKIE_LEN], from: SocketAddr, now: Instant) -> bool {
        self.rotate(now);
        self.knows(cookie, from, now)
    }

    /// Completes the handshake of an `Init` request from `from`: the connection and the answer to send. None when its
    /// cookie is not one this server gave `from` lately, or its first message is not Noise's.
    pub fn accept(
        &mut self,
        cookie: &[u8; COOKIE_LEN],
        first: &[u8; FIRST_LEN],
        from: SocketAddr,
        len: usize,
        now: Instant,
    ) -> Option<(Connection, Vec<u8>)> {
        self.rotate(now);
        if !self.knows(cookie, from, now) {
            return None;
        }
        let mut noise = noise(&self.random)
            .prologue(&self.prologue)
            .and_then(|builder| builder.build_responder())
            .ok()?;
        noise.read_message(first, &mut []).ok()?;
        let mut keys = [0u8; KEYS_LEN];
        self.random.fill(&mut keys);
        let mut second = [0u8; SECOND_LEN];
        if noise.write_message(&keys, &mut second).ok()? != SECOND_LEN {
            return None;
        }
        let mut binding = [0u8; BINDING_LEN];
        binding.copy_from_slice(noise.get_handshake_hash());
        let signature = self.signing.sign(&signed(&binding)).to_bytes();
        let transport = noise.into_stateless_transport_mode().ok()?;
        let (theirs, mine) = split_keys(&keys);
        let answer = self.mask.seal(
            &self.random,
            RESPONSE,
            &[second.as_slice(), signature.as_slice()].concat(),
            self.random.between(RESPONSE_LEN, len),
        );
        Some((Connection::new(transport, mine, theirs, binding), answer))
    }

    fn rotate(&mut self, now: Instant) {
        if now.saturating_duration_since(self.rotated) >= COOKIE_ROTATION {
            self.previous = self.secret;
            self.previous_made = self.rotated;
            self.random.fill(&mut self.secret);
            self.rotated = now;
        }
    }

    // After `rotate`: `secret` is younger than one rotation.
    fn knows(&self, cookie: &[u8; COOKIE_LEN], from: SocketAddr, now: Instant) -> bool {
        valid(&self.secret, from, cookie)
            || (now.saturating_duration_since(self.previous_made) < 2 * COOKIE_ROTATION
                && valid(&self.previous, from, cookie))
    }
}

// The packet number mask keys: the client's sending one, then the server's.
fn split_keys(keys: &[u8; KEYS_LEN]) -> ([u8; MASK_KEY_LEN], [u8; MASK_KEY_LEN]) {
    let mut client = [0u8; MASK_KEY_LEN];
    let mut server = [0u8; MASK_KEY_LEN];
    client.copy_from_slice(&keys[..MASK_KEY_LEN]);
    server.copy_from_slice(&keys[MASK_KEY_LEN..]);
    (client, server)
}

fn cookie_mac(secret: &[u8; 32], from: SocketAddr) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("HMAC takes any key");
    match from.ip() {
        IpAddr::V4(ip) => mac.update(&ip.octets()),
        IpAddr::V6(ip) => mac.update(&ip.octets()),
    }
    mac.update(&from.port().to_be_bytes());
    mac
}

fn cookie(secret: &[u8; 32], from: SocketAddr) -> [u8; COOKIE_LEN] {
    let out = cookie_mac(secret, from).finalize().into_bytes();
    let mut cookie = [0u8; COOKIE_LEN];
    cookie.copy_from_slice(&out[..COOKIE_LEN]);
    cookie
}

fn valid(secret: &[u8; 32], from: SocketAddr, cookie: &[u8; COOKIE_LEN]) -> bool {
    cookie_mac(secret, from).verify_truncated_left(cookie).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Frame;
    use crate::session::{CLOSE_AT, SEAL_LIMIT};

    const SEED: [u8; 32] = [3; 32];

    fn identity() -> [u8; IDENTITY_LEN] {
        SigningKey::from_bytes(&SEED).verifying_key().to_bytes()
    }

    fn from() -> SocketAddr {
        "10.0.0.2:5000".parse().unwrap()
    }

    // Runs the handshake through `server`; the client's and the server's connection.
    fn handshake(server: &mut Responder, client: &mut ClientHandshake) -> (Connection, Connection) {
        let now = Instant::now();
        let Some(Request::Cookie { nonce, len }) = server.open(client.datagram()) else {
            panic!("a cookie request");
        };
        let reply = server.cookie(&nonce, from(), len, now);
        assert!(reply.len() <= len, "no answer is longer than its request");
        assert!(matches!(client.handle(&reply), ClientStep::Send));
        let Some(Request::Init { cookie, first, len }) = server.open(client.datagram()) else {
            panic!("an init");
        };
        let (server_side, answer) = server.accept(&cookie, &first, from(), len, now).expect("accepted");
        assert!(answer.len() <= len, "no answer is longer than its request");
        let ClientStep::Done(client_side) = client.handle(&answer) else {
            panic!("established");
        };
        (*client_side, server_side)
    }

    #[test]
    fn both_ends_agree_on_the_binding_and_exchange_frames() {
        let mut server = Responder::new(&SEED, Instant::now());
        let mut client = ClientHandshake::new(&identity()).unwrap();
        let (mut c, mut s) = handshake(&mut server, &mut client);
        assert_eq!(c.binding, s.binding);
        let up = c.sealer.seal(Frame::Hello, b"hello").unwrap();
        assert_eq!(s.opener.open(&up), Some((Frame::Hello, b"hello".to_vec())));
        let down = s.sealer.seal(Frame::Packet, b"answer").unwrap();
        assert_eq!(c.opener.open(&down), Some((Frame::Packet, b"answer".to_vec())));
    }

    #[test]
    fn a_key_seals_up_to_its_limit_and_asks_for_the_close_before() {
        let mut server = Responder::new(&SEED, Instant::now());
        let mut client = ClientHandshake::new(&identity()).unwrap();
        let (mut c, s) = handshake(&mut server, &mut client);
        s.sealer.skip_to(CLOSE_AT - 1);
        assert!(!s.sealer.spent());
        let last_before = s.sealer.seal(Frame::Packet, b"x").unwrap();
        assert!(s.sealer.spent());
        assert_eq!(c.opener.open(&last_before), Some((Frame::Packet, b"x".to_vec())));
        s.sealer.skip_to(SEAL_LIMIT - 1);
        let last = s.sealer.seal(Frame::Close, b"\x08").unwrap();
        assert_eq!(c.opener.open(&last), Some((Frame::Close, b"\x08".to_vec())));
        assert_eq!(s.sealer.seal(Frame::Close, b"\x08"), None, "past the limit");
    }

    #[test]
    fn a_replayed_or_modified_datagram_is_refused() {
        let mut server = Responder::new(&SEED, Instant::now());
        let mut client = ClientHandshake::new(&identity()).unwrap();
        let (c, mut s) = handshake(&mut server, &mut client);
        let first = c.sealer.seal(Frame::Packet, b"one").unwrap();
        let second = c.sealer.seal(Frame::Packet, b"two").unwrap();
        assert!(s.opener.open(&second).is_some());
        assert!(s.opener.open(&first).is_some(), "out of order is fine");
        assert!(s.opener.open(&first).is_none(), "a replay is not");
        let mut third = c.sealer.seal(Frame::Packet, b"three").unwrap();
        third[10] ^= 1;
        assert!(s.opener.open(&third).is_none());
        third[10] ^= 1;
        third[0] ^= 1;
        assert!(s.opener.open(&third).is_none(), "a modified packet number fails too");
    }

    #[test]
    fn another_server_cannot_complete_the_handshake() {
        let mut client = ClientHandshake::new(&identity()).unwrap();
        // An impostor that holds another key cannot even read the client's datagrams.
        let impostor = Responder::new(&[4; 32], Instant::now());
        assert_eq!(impostor.open(client.datagram()), None);
        // One that knows the client's expected key but signs with its own is caught by the signature.
        let mut server = Responder::new(&SEED, Instant::now());
        server.signing = SigningKey::from_bytes(&[4; 32]);
        let now = Instant::now();
        let Some(Request::Cookie { nonce, len }) = server.open(client.datagram()) else {
            panic!();
        };
        client.handle(&server.cookie(&nonce, from(), len, now));
        let Some(Request::Init { cookie, first, len }) = server.open(client.datagram()) else {
            panic!();
        };
        let (_, answer) = server.accept(&cookie, &first, from(), len, now).unwrap();
        assert!(matches!(client.handle(&answer), ClientStep::WrongIdentity));
    }

    #[test]
    fn a_cookie_holds_for_its_address_and_a_while_only() {
        let start = Instant::now();
        let mut server = Responder::new(&SEED, start);
        let mut client = ClientHandshake::new(&identity()).unwrap();
        let Some(Request::Cookie { nonce, len }) = server.open(client.datagram()) else {
            panic!();
        };
        client.handle(&server.cookie(&nonce, from(), len, start));
        let Some(Request::Init { cookie, first, len }) = server.open(client.datagram()) else {
            panic!();
        };
        let elsewhere: SocketAddr = "10.0.0.3:5000".parse().unwrap();
        assert!(server.accept(&cookie, &first, elsewhere, len, start).is_none());
        let later = start + COOKIE_ROTATION;
        assert!(
            server.accept(&cookie, &first, from(), len, later).is_some(),
            "one rotation later"
        );
        let much_later = later + COOKIE_ROTATION;
        assert!(server.accept(&cookie, &first, from(), len, much_later).is_none());
    }

    #[test]
    fn a_cookie_does_not_outlive_two_rotations_of_an_idle_server() {
        let start = Instant::now();
        let mut server = Responder::new(&SEED, start);
        let mut client = ClientHandshake::new(&identity()).unwrap();
        let Some(Request::Cookie { nonce, len }) = server.open(client.datagram()) else {
            panic!();
        };
        client.handle(&server.cookie(&nonce, from(), len, start));
        let Some(Request::Init { cookie, .. }) = server.open(client.datagram()) else {
            panic!();
        };
        // Nothing reached the server for ten rotations: the first check after that rotates once, and the cookie's
        // secret, now the previous one, is long past its time.
        let idle = start + 10 * COOKIE_ROTATION;
        assert!(!server.cookie_valid(&cookie, from(), idle));
        let in_time = start + 2 * COOKIE_ROTATION - Duration::from_secs(1);
        let mut fresh = Responder::new(&SEED, start);
        let mut client = ClientHandshake::new(&identity()).unwrap();
        let Some(Request::Cookie { nonce, len }) = fresh.open(client.datagram()) else {
            panic!();
        };
        client.handle(&fresh.cookie(&nonce, from(), len, start));
        let Some(Request::Init { cookie, .. }) = fresh.open(client.datagram()) else {
            panic!();
        };
        assert!(fresh.cookie_valid(&cookie, from(), in_time), "within two rotations");
    }

    #[test]
    fn a_short_request_gets_no_answer() {
        let server = Responder::new(&SEED, Instant::now());
        let short = Mask::new(&identity()).seal(&Random::OS, COOKIE_REQUEST, &[0; NONCE_LEN], 0);
        assert_eq!(server.open(&short), None);
        let short = Mask::new(&identity()).seal(&Random::OS, INIT, &[0; COOKIE_LEN + FIRST_LEN], 0);
        assert_eq!(server.open(&short), None);
    }

    #[test]
    fn a_stale_or_foreign_answer_is_ignored() {
        let mut client = ClientHandshake::new(&identity()).unwrap();
        let mask = Mask::new(&identity());
        assert!(matches!(
            client.handle(&mask.seal(&Random::OS, COOKIE, &[0; NONCE_LEN + COOKIE_LEN], 0)),
            ClientStep::Ignored
        ));
        assert!(matches!(client.handle(&[0u8; 120]), ClientStep::Ignored));
    }

    #[test]
    fn handshake_datagrams_vary_in_length() {
        let lens: std::collections::HashSet<usize> = (0..50)
            .map(|_| ClientHandshake::new(&identity()).unwrap().datagram().len())
            .collect();
        assert!(lens.len() > 10);
        assert!(lens.iter().all(|len| (96..=192).contains(len)));
    }
}
