//! What the tests of both ends and the fuzz targets share: the check against the known-answer vectors of the
//! connection, the property of the replay window, repeatable connections, and handshake datagrams sealed as anyone who
//! knows the server's identity key can seal them.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::time::Instant;

use ed25519_dalek::SigningKey;

use crate::handshake::{
    COOKIE_REPLY_LEN, COOKIE_REQUEST_LENS, ClientHandshake, ClientStep, FIRST_LEN, INIT_LENS, KEYS_LEN, RESPONSE_LEN,
    Request, Responder, SECOND_LEN, SIGNATURE_LEN, noise, prologue,
};
use crate::mask::Mask;
use crate::random::Random;
use crate::session::{
    Connection, MASK_KEY_LEN, Opener, PACKET_NUMBER_LEN, ReplayWindow, Sealer, WINDOW, mask_cipher, number_mask,
};
use crate::{Frame, IDENTITY_LEN};

pub use crate::handshake::{COOKIE, COOKIE_LEN, COOKIE_REQUEST, INIT, NONCE_LEN, RESPONSE};
pub use crate::session::{CLOSE_AT, SEAL_LIMIT};

/// The identity key of the holder of the Ed25519 secret key `seed`.
pub fn identity(seed: &[u8; 32]) -> [u8; IDENTITY_LEN] {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

/// A handshake datagram of `kind` carrying `body`, `len` bytes long or the shortest: what anyone who knows the
/// server's identity key can send. Its nonce is zeros.
pub fn seal_handshake(identity: &[u8; IDENTITY_LEN], kind: u8, body: &[u8], len: usize) -> Vec<u8> {
    Mask::new(identity).seal(&Random::fixed(Vec::new()), kind, body, len)
}

/// The kind and the padded body of a handshake datagram; None when it does not open under `identity`.
pub fn open_handshake(identity: &[u8; IDENTITY_LEN], datagram: &[u8]) -> Option<(u8, Vec<u8>)> {
    Mask::new(identity).open(datagram)
}

/// An answer to the client's `init` from anyone who reads it and knows the server's identity key: a Noise reply that
/// carries `keys`, then `signature` where the server's signature goes. `len` bytes long or the shortest; None when
/// `init` is no init.
pub fn forge_response(
    identity: &[u8; IDENTITY_LEN],
    init: &[u8],
    keys: &[u8; KEYS_LEN],
    signature: &[u8; SIGNATURE_LEN],
    len: usize,
) -> Option<Vec<u8>> {
    let mask = Mask::new(identity);
    let (kind, body) = mask.open(init)?;
    if kind != INIT {
        return None;
    }
    let first = body.get(COOKIE_LEN..COOKIE_LEN + FIRST_LEN)?;
    let random = Random::fixed(Vec::new());
    let mut noise = noise(&random)
        .prologue(&prologue(identity))
        .and_then(|builder| builder.build_responder())
        .ok()?;
    noise.read_message(first, &mut []).ok()?;
    let mut second = [0u8; SECOND_LEN];
    if noise.write_message(keys, &mut second).ok()? != SECOND_LEN {
        return None;
    }
    Some(mask.seal(&random, RESPONSE, &[second.as_slice(), signature].concat(), len))
}

/// A datagram of the connection carrying `plain` where the frame byte and the payload go, as the peer holding its keys
/// can seal it: any frame byte, or none. It takes the sealer's next packet number.
pub fn seal_plain(sealer: &Sealer, plain: &[u8]) -> Option<Vec<u8>> {
    sealer.seal_plain(plain)
}

/// Makes `number` the sealer's next packet number: a test reaches the seal limit without sealing up to it.
pub fn skip_to(sealer: &Sealer, number: u64) {
    sealer.skip_to(number);
}

/// The client's and the server's end of a connection that a handshake with the holder of `seed` opened from `from`.
/// The same arguments give the same connection.
pub fn connected(seed: &[u8; 32], from: SocketAddr) -> (Connection, Connection) {
    let now = Instant::now();
    let identity = identity(seed);
    let mut client = ClientHandshake::with_random(&identity, Random::fixed(vec![1; 256])).expect("an Ed25519 key");
    let mut server = Responder::with_random(seed, now, Random::fixed(vec![2; 256]));
    let Some(Request::Cookie { nonce, len }) = server.open(client.datagram()) else {
        unreachable!("the server reads the cookie request");
    };
    client.handle(&server.cookie(&nonce, from, len, now));
    let Some(Request::Init { cookie, first, len }) = server.open(client.datagram()) else {
        unreachable!("the server reads the init");
    };
    let (server_side, response) = server.accept(&cookie, &first, from, len, now).expect("a valid init");
    let ClientStep::Done(client_side) = client.handle(&response) else {
        unreachable!("the client completes the handshake");
    };
    (*client_side, server_side)
}

/// Checks this crate against the known-answer vectors of the connection (docs/fixtures/protocol/game_connection.txt):
/// the handshake under their fixed randomness, then datagrams of the connection both ways. The error names the first
/// value that differs.
pub fn check_vectors(text: &str) -> Result<(), String> {
    let v = Vectors::parse(text)?;
    let seed: [u8; 32] = v.array("identity_seed")?;
    let identity = identity(&seed);
    same("identity_key", &identity, &v.bytes("identity_key")?)?;
    let from = v.address("client_address")?;
    let now = Instant::now();

    let request_len = v.length("cookie_request_len")?;
    let init_len = v.length("init_len")?;
    // Each side draws in this order; `between` turns 4 bytes into a length.
    let client_random = Random::fixed(
        [
            v.bytes("client_nonce")?,
            drawn(
                "cookie_request_len",
                request_len,
                COOKIE_REQUEST_LENS.0,
                COOKIE_REQUEST_LENS.1,
            )?,
            v.bytes("cookie_request_seal_nonce")?,
            v.bytes("client_ephemeral")?,
            drawn("init_len", init_len, INIT_LENS.0, INIT_LENS.1)?,
            v.bytes("init_seal_nonce")?,
        ]
        .concat(),
    );
    let server_random = Random::fixed(
        [
            v.bytes("cookie_secret")?,
            drawn("cookie_len", v.length("cookie_len")?, COOKIE_REPLY_LEN, request_len)?,
            v.bytes("cookie_seal_nonce")?,
            v.bytes("mask_keys")?,
            v.bytes("server_ephemeral")?,
            drawn("response_len", v.length("response_len")?, RESPONSE_LEN, init_len)?,
            v.bytes("response_seal_nonce")?,
        ]
        .concat(),
    );

    let mut client = ClientHandshake::with_random(&identity, client_random.clone()).ok_or("identity_key is no key")?;
    same("cookie_request", client.datagram(), &v.bytes("cookie_request")?)?;
    let mut server = Responder::with_random(&seed, now, server_random.clone());
    let Some(Request::Cookie { nonce, len }) = server.open(client.datagram()) else {
        return Err("the server reads no cookie request".into());
    };
    same("client_nonce", &nonce, &v.bytes("client_nonce")?)?;
    let reply = server.cookie(&nonce, from, len, now);
    same("cookie_reply", &reply, &v.bytes("cookie_reply")?)?;
    if !matches!(client.handle(&reply), ClientStep::Send) {
        return Err("the client does not take cookie_reply".into());
    }
    same("init", client.datagram(), &v.bytes("init")?)?;
    let Some(Request::Init { cookie, first, len }) = server.open(client.datagram()) else {
        return Err("the server reads no init".into());
    };
    same("cookie", &cookie, &v.bytes("cookie")?)?;
    let (mut server_side, response) = server
        .accept(&cookie, &first, from, len, now)
        .ok_or("the server refuses the init")?;
    same("response", &response, &v.bytes("response")?)?;
    let (_, body) = Mask::new(&identity).open(&response).ok_or("response does not open")?;
    same(
        "signature",
        &body[SECOND_LEN..SECOND_LEN + SIGNATURE_LEN],
        &v.bytes("signature")?,
    )?;
    let ClientStep::Done(client_side) = client.handle(&response) else {
        return Err("the client does not complete the handshake with response".into());
    };
    let mut client_side = *client_side;
    same("binding (the client's)", &client_side.binding, &v.bytes("binding")?)?;
    same("binding (the server's)", &server_side.binding, &v.bytes("binding")?)?;
    if client_random.remaining() != 0 || server_random.remaining() != 0 {
        return Err("the handshake drew fewer random bytes than the vectors list".into());
    }

    let v6 = v.address("cookie_v6_address")?;
    let cookie_v6: [u8; COOKIE_LEN] = v.array("cookie_v6")?;
    if !server.cookie_valid(&cookie_v6, v6, now) {
        return Err("the server does not take cookie_v6 from cookie_v6_address".into());
    }
    let other_port = SocketAddr::new(v6.ip(), v6.port().wrapping_add(1));
    if server.cookie_valid(&cookie_v6, other_port, now) {
        return Err("the server takes cookie_v6 from another port".into());
    }

    let mask_keys: [u8; 2 * MASK_KEY_LEN] = v.array("mask_keys")?;
    let (client_mask, server_mask) = mask_keys.split_at(MASK_KEY_LEN);
    let client_mask: [u8; MASK_KEY_LEN] = client_mask.try_into().expect("half the mask keys");
    let server_mask: [u8; MASK_KEY_LEN] = server_mask.try_into().expect("half the mask keys");
    let mut counts = [0; 3];
    while v.has(&format!("up{}_datagram", counts[0])) {
        let name = format!("up{}", counts[0]);
        let sealed = Sent::Sealed(&client_side.sealer);
        datagram(&v, &name, counts[0], sealed, &mut server_side.opener, &client_mask)?;
        counts[0] += 1;
    }
    while v.has(&format!("down{}_datagram", counts[1])) {
        let name = format!("down{}", counts[1]);
        let sealed = Sent::Sealed(&server_side.sealer);
        datagram(&v, &name, counts[1], sealed, &mut client_side.opener, &server_mask)?;
        counts[1] += 1;
    }
    while v.has(&format!("far{}_datagram", counts[2])) {
        let name = format!("far{}", counts[2]);
        let number = v.number(&format!("{name}_number"))?;
        datagram(&v, &name, number, Sent::Given, &mut client_side.opener, &server_mask)?;
        counts[2] += 1;
    }
    if counts.contains(&0) {
        return Err("the vectors lack up, down or far datagrams".into());
    }
    Ok(())
}

// How a datagram of the vectors came to be: sealed by this crate's sender too, or only given.
enum Sent<'a> {
    Sealed(&'a Sealer),
    Given,
}

// Checks the datagram `name` with packet number `number`: its seal, its packet number mask, and that the receiver opens
// it once.
fn datagram(
    v: &Vectors<'_>,
    name: &str,
    number: u64,
    sent: Sent<'_>,
    opener: &mut Opener,
    mask_key: &[u8; MASK_KEY_LEN],
) -> Result<(), String> {
    let frame = v.number(&format!("{name}_frame"))?;
    let frame = u8::try_from(frame)
        .ok()
        .and_then(Frame::from_byte)
        .ok_or(format!("{name}_frame: no frame"))?;
    let payload = v.bytes(&format!("{name}_payload"))?;
    let datagram = v.bytes(&format!("{name}_datagram"))?;
    if let Sent::Sealed(sealer) = sent {
        let sealed = sealer
            .seal(frame, &payload)
            .ok_or(format!("{name}_payload is too long"))?;
        same(&format!("{name}_datagram"), &sealed, &datagram)?;
    }
    if datagram.len() < PACKET_NUMBER_LEN + 16 {
        return Err(format!("{name}_datagram is too short"));
    }
    let mask = number_mask(&mask_cipher(mask_key), &datagram[PACKET_NUMBER_LEN..]);
    same(&format!("{name}_mask"), &mask, &v.bytes(&format!("{name}_mask"))?)?;
    let masked: Vec<u8> = number.to_be_bytes().iter().zip(mask).map(|(n, m)| n ^ m).collect();
    same(
        &format!("{name}_datagram's packet number"),
        &datagram[..PACKET_NUMBER_LEN],
        &masked,
    )?;
    if opener.open(&datagram) != Some((frame, payload)) {
        return Err(format!("{name}_datagram does not open to its frame and payload"));
    }
    if opener.open(&datagram).is_some() {
        return Err(format!("{name}_datagram opens twice"));
    }
    Ok(())
}

// The 4 bytes `Random::between(min, max)` turns into `len`.
fn drawn(name: &str, len: usize, min: usize, max: usize) -> Result<Vec<u8>, String> {
    if !(min..=max).contains(&len) {
        return Err(format!("{name}: {len} is outside {min}..={max}"));
    }
    Ok(u32::try_from(len - min)
        .expect("a datagram length")
        .to_le_bytes()
        .to_vec())
}

fn same(name: &str, got: &[u8], want: &[u8]) -> Result<(), String> {
    if got == want {
        return Ok(());
    }
    Err(format!(
        "{name}: the crate gives {}, the vectors {}",
        hex(got),
        hex(want)
    ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// The `key = value` lines of the vectors file; `#` starts a comment line.
struct Vectors<'a>(HashMap<&'a str, &'a str>);

impl<'a> Vectors<'a> {
    fn parse(text: &'a str) -> Result<Vectors<'a>, String> {
        let mut values = HashMap::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line.split_once('=').ok_or(format!("line {}: no `=`", i + 1))?;
            if values.insert(key.trim(), value.trim()).is_some() {
                return Err(format!("line {}: {} again", i + 1, key.trim()));
            }
        }
        Ok(Vectors(values))
    }

    fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    fn text(&self, key: &str) -> Result<&'a str, String> {
        self.0.get(key).copied().ok_or(format!("the vectors lack {key}"))
    }

    fn bytes(&self, key: &str) -> Result<Vec<u8>, String> {
        let text = self.text(key)?;
        if text.len() % 2 != 0 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("{key}: not hex"));
        }
        Ok((0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex digits"))
            .collect())
    }

    fn array<const N: usize>(&self, key: &str) -> Result<[u8; N], String> {
        self.bytes(key)?
            .try_into()
            .map_err(|bytes: Vec<u8>| format!("{key}: {} bytes, not {N}", bytes.len()))
    }

    fn number(&self, key: &str) -> Result<u64, String> {
        self.text(key)?.parse().map_err(|_| format!("{key}: not a number"))
    }

    fn length(&self, key: &str) -> Result<usize, String> {
        usize::try_from(self.number(key)?).map_err(|_| format!("{key}: too large"))
    }

    fn address(&self, key: &str) -> Result<SocketAddr, String> {
        self.text(key)?.parse().map_err(|_| format!("{key}: not an address"))
    }
}

/// Checks `ReplayWindow` against a model that remembers every number it accepted, over `sequences` random sequences
/// drawn from `seed`. The model follows the specification: a number is fresh when it is above the highest accepted one,
/// or within the `WINDOW` numbers up to that one and not accepted; Noise never authenticates `u64::MAX`, so it is never
/// fresh. As `Opener` does, a fresh number is accepted only now and then: a forged datagram leaves the window alone.
pub fn check_replay_window(seed: u64, sequences: usize) -> Result<(), String> {
    const STEPS: usize = 2000;
    let mut rng = SplitMix(seed);
    for sequence in 0..sequences {
        let mut window = ReplayWindow::default();
        let mut model = Model::default();
        let mut accepted = Vec::new();
        for step in 0..STEPS {
            let number = model.pick(&mut rng, &accepted);
            let fresh = window.is_fresh(number);
            if fresh != model.is_fresh(number) {
                let last = &accepted[accepted.len().saturating_sub(8)..];
                return Err(format!(
                    "sequence {sequence} of seed {seed}, step {step}: is_fresh({number}) is {fresh} after {} accepted \
                     numbers ending in {last:?}",
                    accepted.len()
                ));
            }
            if fresh && rng.below(4) != 0 {
                window.accept(number);
                model.accept(number);
                accepted.push(number);
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Model {
    highest: Option<u64>,
    accepted: HashSet<u64>,
}

impl Model {
    fn is_fresh(&self, number: u64) -> bool {
        if number == u64::MAX {
            return false;
        }
        match self.highest {
            None => true,
            Some(highest) => number > highest || (highest - number < WINDOW && !self.accepted.contains(&number)),
        }
    }

    fn accept(&mut self, number: u64) {
        self.highest = self.highest.max(Some(number));
        self.accepted.insert(number);
    }

    // A number near what the window holds, with its edges, its replays and the extremes of u64.
    fn pick(&self, rng: &mut SplitMix, accepted: &[u64]) -> u64 {
        let highest = self.highest.unwrap_or(0);
        match rng.below(16) {
            0..=4 => highest.saturating_add(rng.below(4)),
            5..=7 => highest.saturating_sub(rng.below(WINDOW + 64)),
            8 => highest.saturating_sub(WINDOW - 1 + rng.below(3)),
            9 | 10 => highest.saturating_add(rng.below(3 * WINDOW)),
            11 => rng.next(),
            12 => u64::MAX - rng.below(3),
            _ if accepted.is_empty() => rng.below(4),
            _ => accepted[accepted.len() - 1 - rng.below(accepted.len().min(64) as u64) as usize],
        }
    }
}

// SplitMix64: a small generator that makes a sequence repeatable from its seed.
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}
