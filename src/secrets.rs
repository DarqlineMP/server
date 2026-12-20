//! What a resource needs to keep logins safe without writing cryptography in Lua: password hashes (Argon2id, on a
//! thread of their own) and the check of hashes other servers stored, time-based one-time codes (RFC 6238), sealing of
//! what it stores, and random tokens. The primitives are the libraries'; this module only fixes the parameters and the
//! formats.

use std::path::Path;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine as _;
use base64::alphabet::BCRYPT;
use base64::engine::GeneralPurpose;
use base64::engine::general_purpose::NO_PAD;
use blowfish::Blowfish;
use md5::Md5;
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use ring::hmac;
use sha2::Digest as _;
use sha2::Sha256;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use whirlpool::Digest as _;
use whirlpool::Whirlpool;

use crate::web_auth::{base64url_decode, base64url_encode};

/// The key file name, next to `resources/`: 32 random bytes that seal what resources store.
pub const SECRETS_FILE: &str = "server_secrets.key";

pub const MAX_PASSWORD_LEN: usize = 256;
pub const MAX_SEALED_TEXT_LEN: usize = 4096;
pub const MAX_TOKEN_BYTES: usize = 64;
/// Password jobs that may wait for the worker; past it a request is refused, not queued.
const MAX_JOBS: usize = 256;

// Argon2id with the parameters OWASP recommends as its minimum: 19 MiB, 2 passes, 1 lane.
const ARGON2_MEMORY_KIB: u32 = 19 * 1024;
const ARGON2_PASSES: u32 = 2;
const SALT_LEN: usize = 16;
// The most a stored hash may ask of the worker. One made elsewhere, or tampered with, must not hold the only password
// thread: a hash that asks for more never matches.
const ARGON2_MAX_MEMORY_KIB: u32 = 256 * 1024;
const ARGON2_MAX_PASSES: u32 = 16;
const ARGON2_MAX_LANES: u32 = 16;
// The same bound for a bcrypt hash: 2^14 rounds, above the costs of 10 to 12 that account systems use.
const BCRYPT_MAX_COST: u32 = 14;
const BCRYPT_MIN_COST: u32 = 4;
// bcrypt's Base64: its own alphabet, no padding, and no stray bits in the last character.
const BCRYPT_BASE64: GeneralPurpose = GeneralPurpose::new(&BCRYPT, NO_PAD);
pub const MAX_LEGACY_SALT_LEN: usize = 256;

const TOTP_STEP_SECS: u64 = 30;
const TOTP_DIGITS: usize = 6;
const TOTP_SECRET_LEN: usize = 20;
const NONCE_LEN: usize = 12;

enum Job {
    Hash {
        ticket: u64,
        password: String,
    },
    Verify {
        ticket: u64,
        password: String,
        hash: String,
    },
    VerifyLegacy {
        ticket: u64,
        password: Vec<u8>,
        hash: LegacyHash,
    },
}

/// A password hash from another server's account database. The server only checks such a hash and never makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyHash {
    /// A `$2a$`, `$2b$`, `$2x$` or `$2y$` string with its cost and salt in it.
    Bcrypt(String),
    /// The hex digest, in either case, of the password with `salt` after it, or before it with `salt_first`.
    Digest {
        algorithm: LegacyDigest,
        hex: String,
        salt: Vec<u8>,
        salt_first: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyDigest {
    Whirlpool,
    Sha256,
    Md5,
}

/// The outcome of a password job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// The hash in the PHC string format, or None when it could not be made.
    Hashed {
        ticket: u64,
        hash: Option<String>,
    },
    Verified {
        ticket: u64,
        matches: bool,
    },
}

impl Done {
    pub fn ticket(&self) -> u64 {
        match self {
            Done::Hashed { ticket, .. } | Done::Verified { ticket, .. } => *ticket,
        }
    }
}

fn argon2() -> Argon2<'static> {
    let params = Params::new(ARGON2_MEMORY_KIB, ARGON2_PASSES, 1, None).expect("fixed Argon2 parameters");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

fn hash_password(password: &str) -> Option<String> {
    let mut salt = [0u8; SALT_LEN];
    getrandom::fill(&mut salt).ok()?;
    let salt = SaltString::encode_b64(&salt).ok()?;
    let hash = argon2().hash_password(password.as_bytes(), &salt).ok()?;
    Some(hash.to_string())
}

// The hash names its own parameters, so one made with older ones still verifies.
fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    // The hash's own memory in KiB, passes and lanes; one that leaves any of them out is not ours.
    let within = |name: &str, most: u32| parsed.params.get_decimal(name).is_some_and(|cost| cost <= most);
    within("m", ARGON2_MAX_MEMORY_KIB)
        && within("t", ARGON2_MAX_PASSES)
        && within("p", ARGON2_MAX_LANES)
        && Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok()
}

fn verify_legacy(password: &[u8], hash: &LegacyHash) -> bool {
    match hash {
        LegacyHash::Bcrypt(hash) => bcrypt_matches(password, hash),
        LegacyHash::Digest {
            algorithm,
            hex,
            salt,
            salt_first,
        } => {
            let Some(stored) = hex_decode(hex) else {
                return false;
            };
            let input = if *salt_first {
                [salt.as_slice(), password].concat()
            } else {
                [password, salt.as_slice()].concat()
            };
            let digest = match algorithm {
                LegacyDigest::Whirlpool => Whirlpool::digest(&input).to_vec(),
                LegacyDigest::Sha256 => Sha256::digest(&input).to_vec(),
                LegacyDigest::Md5 => Md5::digest(&input).to_vec(),
            };
            stored.len() == digest.len() && stored.iter().zip(&digest).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
        }
    }
}

// A bcrypt hash string checked as crypt_blowfish, the implementation behind most account systems, checks it: `$2b$` and
// `$2y$` are the correct algorithm and `$2x$` its old sign-extension flaw. `$2a$` is the correct algorithm as other
// implementations make it, or crypt_blowfish's countermeasure for a password that the flaw collides with.
fn bcrypt_matches(password: &[u8], hash: &str) -> bool {
    // "$2y$10$", 22 characters of salt and 31 of hash.
    let text = hash.as_bytes();
    if text.len() != 60
        || !text.starts_with(b"$2")
        || text[3] != b'$'
        || text[6] != b'$'
        || !text[4..6].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let cost = u32::from(text[4] - b'0') * 10 + u32::from(text[5] - b'0');
    let (mut salt, mut stored) = ([0u8; 16], [0u8; 23]);
    if !(BCRYPT_MIN_COST..=BCRYPT_MAX_COST).contains(&cost)
        || !matches!(BCRYPT_BASE64.decode_slice(&text[7..29], &mut salt), Ok(16))
        || !matches!(BCRYPT_BASE64.decode_slice(&text[29..], &mut stored), Ok(23))
    {
        return false;
    }
    let key = bcrypt_key(password);
    let matches = |first: &[u32; 18], words: &[u32; 18]| {
        let made = eks_blowfish(cost, &salt, first, words);
        made.iter().zip(&stored).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
    };
    match text[2] {
        b'b' | b'y' => matches(&key.correct, &key.correct),
        b'x' => matches(&key.flawed, &key.flawed),
        b'a' => {
            matches(&key.correct, &key.correct)
                || key.collides && {
                    let mut first = key.correct;
                    first[0] ^= 0x1_0000;
                    matches(&first, &key.correct)
                }
        }
        _ => false,
    }
}

// The 18 key words crypt_blowfish makes of a password: its bytes up to the first NUL and that NUL, repeated over 72
// bytes. `flawed` sign-extends each byte above 127 as `$2x$` does; `collides` tells that such a byte left the words
// unchanged, so the flaw gives the same words for other passwords.
struct BcryptKey {
    correct: [u32; 18],
    flawed: [u32; 18],
    collides: bool,
}

fn bcrypt_key(password: &[u8]) -> BcryptKey {
    let text = &password[..password.iter().position(|&b| b == 0).unwrap_or(password.len())];
    let (mut correct, mut flawed) = ([0u32; 18], [0u32; 18]);
    let (mut extended, mut differ) = (false, false);
    let mut at = 0;
    for (word, flawed_word) in correct.iter_mut().zip(flawed.iter_mut()) {
        for j in 0..4 {
            let byte = text.get(at).copied().unwrap_or(0);
            *word = *word << 8 | u32::from(byte);
            *flawed_word = *flawed_word << 8 | byte as i8 as u32;
            // The extension of a word's first byte shifts out of it; that of a later byte stays.
            extended |= j > 0 && byte > 127;
            at = if at < text.len() { at + 1 } else { 0 };
        }
        differ |= word != flawed_word;
    }
    BcryptKey {
        correct,
        flawed,
        collides: extended && !differ,
    }
}

// Blowfish's expensive key schedule, then "OrpheanBeholderScryDoubt" encrypted 64 times: the 23 bytes a bcrypt hash
// string holds. `first` keys the salted setup and `words` every round after it.
fn eks_blowfish(cost: u32, salt: &[u8; 16], first: &[u32; 18], words: &[u32; 18]) -> [u8; 23] {
    // 72 bytes are 18 words, so the schedule's cycling over the key reads exactly these words.
    let key = |words: &[u32; 18]| {
        let mut key = [0u8; 72];
        for (bytes, word) in key.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *bytes = word.to_be_bytes();
        }
        key
    };
    let words = key(words);
    let mut state = Blowfish::bc_init_state();
    state.salted_expand_key(salt, &key(first));
    for _ in 0..1u32 << cost {
        state.bc_expand_key(&words);
        state.bc_expand_key(salt);
    }
    let mut text = *b"OrpheanBeholderScryDoubt";
    for block in text.as_chunks_mut::<8>().0 {
        let word = |at: usize| u32::from_be_bytes([block[at], block[at + 1], block[at + 2], block[at + 3]]);
        let mut half = [word(0), word(4)];
        for _ in 0..64 {
            half = state.bc_encrypt(half);
        }
        block[..4].copy_from_slice(&half[0].to_be_bytes());
        block[4..].copy_from_slice(&half[1].to_be_bytes());
    }
    let mut made = [0u8; 23];
    made.copy_from_slice(&text[..23]);
    made
}

// Hex digits of either case; None for anything else.
fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let digit = |c: u8| char::from(c).to_digit(16);
    text.as_bytes()
        .chunks(2)
        .map(|pair| Some((digit(pair[0])? << 4 | digit(pair[1])?) as u8))
        .collect()
}

/// The server's secret primitives: the sealing key and the password worker.
pub struct Secrets {
    seal: LessSafeKey,
    jobs: SyncSender<Job>,
}

impl Secrets {
    /// The primitives over the sealing key `key`, and where the password jobs' outcomes arrive.
    pub fn new(key: [u8; 32]) -> (Secrets, UnboundedReceiver<Done>) {
        let (jobs, queue) = sync_channel::<Job>(MAX_JOBS);
        let (done, answers): (UnboundedSender<Done>, _) = unbounded_channel();
        let worker = std::thread::Builder::new().name("password-hash".into()).spawn(move || {
            for job in queue {
                let outcome = match job {
                    Job::Hash { ticket, password } => Done::Hashed {
                        ticket,
                        hash: hash_password(&password),
                    },
                    Job::Verify { ticket, password, hash } => Done::Verified {
                        ticket,
                        matches: verify_password(&password, &hash),
                    },
                    Job::VerifyLegacy { ticket, password, hash } => Done::Verified {
                        ticket,
                        matches: verify_legacy(&password, &hash),
                    },
                };
                if done.send(outcome).is_err() {
                    return; // the server loop is gone
                }
            }
        });
        if let Err(e) = worker {
            tracing::error!("cannot start the password worker: {e}");
        }
        let seal = LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &key).expect("a 32-byte key"));
        (Secrets { seal, jobs }, answers)
    }

    /// The primitives over the key file at `path`, made on the first start like the identity key.
    pub fn load_or_create(path: &Path) -> Result<(Secrets, UnboundedReceiver<Done>), String> {
        crate::identity::load_or_create_seed(path).map(Secrets::new)
    }

    /// Queues the hashing of `password`; its `Done::Hashed` follows. False when the queue is full.
    pub fn hash(&self, ticket: u64, password: String) -> bool {
        self.queue(Job::Hash { ticket, password })
    }

    /// Queues the check of `password` against `hash`; its `Done::Verified` follows. False when the queue is full.
    pub fn verify(&self, ticket: u64, password: String, hash: String) -> bool {
        self.queue(Job::Verify { ticket, password, hash })
    }

    /// Queues the check of `password` against `hash` from another server; its `Done::Verified` follows. False when the
    /// queue is full.
    pub fn verify_legacy(&self, ticket: u64, password: Vec<u8>, hash: LegacyHash) -> bool {
        self.queue(Job::VerifyLegacy { ticket, password, hash })
    }

    fn queue(&self, job: Job) -> bool {
        match self.jobs.try_send(job) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        }
    }

    /// Encrypts `text` for `scope` (the resource's name): only `open` with the same scope on a server with the same key
    /// file reads it back. None without OS randomness.
    pub fn seal(&self, scope: &str, text: &[u8]) -> Option<String> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).ok()?;
        let mut sealed = text.to_vec();
        self.seal
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(scope.as_bytes()),
                &mut sealed,
            )
            .ok()?;
        Some(base64url_encode(&[nonce.as_slice(), &sealed].concat()))
    }

    /// What `seal` encrypted for `scope`; None for anything else.
    pub fn open(&self, scope: &str, sealed: &str) -> Option<Vec<u8>> {
        let mut bytes = base64url_decode(sealed)?;
        if bytes.len() < NONCE_LEN {
            return None;
        }
        let mut text = bytes.split_off(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(&bytes).ok()?;
        let len = self
            .seal
            .open_in_place(nonce, Aad::from(scope.as_bytes()), &mut text)
            .ok()?
            .len();
        text.truncate(len);
        Some(text)
    }
}

/// `bytes` random bytes as lowercase hex. None without OS randomness.
pub fn random_token(bytes: usize) -> Option<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).ok()?;
    Some(buf.iter().map(|b| format!("{b:02x}")).collect())
}

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn base32_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &byte in bytes {
        acc = acc << 8 | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(BASE32[(acc >> bits & 31) as usize]));
        }
    }
    if bits > 0 {
        out.push(char::from(BASE32[(acc << (5 - bits) & 31) as usize]));
    }
    out
}

// Base32 as authenticator apps show it: either case, spaces and padding ignored.
fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|c| !matches!(c, b' ' | b'=' | b'-')) {
        let value = BASE32.iter().position(|&a| a == c.to_ascii_uppercase())? as u32;
        acc = acc << 5 | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// A fresh secret for an authenticator app: 20 random bytes in Base32. None without OS randomness.
pub fn totp_secret() -> Option<String> {
    let mut secret = [0u8; TOTP_SECRET_LEN];
    getrandom::fill(&mut secret).ok()?;
    Some(base32_encode(&secret))
}

fn totp_code(key: &[u8], step: u64) -> u32 {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key);
    let mac = hmac::sign(&key, &step.to_be_bytes());
    let mac = mac.as_ref();
    let at = usize::from(mac[mac.len() - 1] & 0x0F);
    let word = u32::from_be_bytes([mac[at], mac[at + 1], mac[at + 2], mac[at + 3]]) & 0x7FFF_FFFF;
    word % 10u32.pow(TOTP_DIGITS as u32)
}

/// Checks the six-digit `code` of the Base32 `secret` at `unix_now`: the current 30-second step or one next to it, and
/// only a step after `after_step`. Returns the step the code belongs to; a caller that stores it and passes it as
/// `after_step` next time takes each code once.
pub fn totp_verify(secret: &str, code: &str, unix_now: u64, after_step: Option<u64>) -> Option<u64> {
    let key = base32_decode(secret).filter(|k| !k.is_empty())?;
    let code = code.trim();
    if code.len() != TOTP_DIGITS || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let code: u32 = code.parse().ok()?;
    let now = unix_now / TOTP_STEP_SECS;
    let mut matched = None;
    // Every candidate is computed and compared, so the time does not tell which step matched.
    for step in [now.saturating_sub(1), now, now + 1] {
        let equal = totp_code(&key, step) ^ code == 0;
        if equal && after_step.is_none_or(|last| step > last) && matched.is_none() {
            matched = Some(step);
        }
    }
    matched
}

/// The code an authenticator app shows for the Base32 `secret` at `unix_now`.
#[cfg(test)]
pub(crate) fn totp_code_at(secret: &str, unix_now: u64) -> String {
    let key = base32_decode(secret).expect("a Base32 secret");
    format!("{:06}", totp_code(&key, unix_now / TOTP_STEP_SECS))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets() -> (Secrets, UnboundedReceiver<Done>) {
        Secrets::new([7; 32])
    }

    #[test]
    fn a_password_hash_is_argon2id_with_a_salt_of_its_own_and_verifies_only_its_password() {
        let (s, mut done) = secrets();
        assert!(s.hash(1, "correct horse".into()));
        assert!(s.hash(2, "correct horse".into()));
        let Some(Done::Hashed {
            ticket: 1,
            hash: Some(first),
        }) = done.blocking_recv()
        else {
            panic!("expected the first hash");
        };
        let Some(Done::Hashed {
            ticket: 2,
            hash: Some(second),
        }) = done.blocking_recv()
        else {
            panic!("expected the second hash");
        };
        assert!(first.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{first}");
        assert_ne!(first, second, "each hash has its own salt");
        assert!(!first.contains("correct"));

        assert!(s.verify(3, "correct horse".into(), first.clone()));
        assert!(s.verify(4, "wrong horse".into(), first));
        assert!(s.verify(5, "correct horse".into(), "not a hash".into()));
        assert_eq!(
            done.blocking_recv(),
            Some(Done::Verified {
                ticket: 3,
                matches: true
            })
        );
        assert_eq!(
            done.blocking_recv(),
            Some(Done::Verified {
                ticket: 4,
                matches: false
            })
        );
        assert_eq!(
            done.blocking_recv(),
            Some(Done::Verified {
                ticket: 5,
                matches: false
            })
        );
    }

    #[test]
    fn a_hash_that_asks_for_more_than_the_worker_gives_never_matches() {
        // A well-formed Argon2id hash with 4 GiB of memory: checking it would hold the worker, so it is not run.
        let costly = "$argon2id$v=19$m=4194304,t=2,p=1$c29tZXNhbHQxMjM0NTY$RdescudvJCsgt3ub+b+dWRWJTmaaJObG";
        assert!(PasswordHash::new(costly).is_ok(), "the hash parses");
        let started = std::time::Instant::now();
        assert!(!verify_password("password", costly));
        assert!(!verify_password(
            "password",
            &costly.replace("m=4194304,t=2", "m=19456,t=1000")
        ));
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "neither was run");
    }

    fn digest(algorithm: LegacyDigest, hex: &str, salt: &str, salt_first: bool) -> LegacyHash {
        LegacyHash::Digest {
            algorithm,
            hex: hex.into(),
            salt: salt.into(),
            salt_first,
        }
    }

    #[test]
    fn legacy_hex_digests_match_their_reference_vectors_in_either_case() {
        // ISO/IEC 10118-3 (NESSIE) for Whirlpool, FIPS 180-2 for SHA-256, RFC 1321 for MD5.
        let vectors = [
            (
                LegacyDigest::Whirlpool,
                "abc",
                "4E2448A4C6F486BB16B6562C73B4020BF3043E3A731BCE721AE1B303D97E6D4C\
                 7181EEBDB6C57E277D0E34957114CBD6C797FC9D95D8B582D225292076D4EEF5",
            ),
            (
                LegacyDigest::Whirlpool,
                "The quick brown fox jumps over the lazy dog",
                "B97DE512E91E3828B40D2B0FDCE9CEB3C4A71F9BEA8D88E75C4FA854DF36725F\
                 D2B52EB6544EDCACD6F8BEDDFEA403CB55AE31F03AD62A5EF54E42EE82C3FB35",
            ),
            (
                LegacyDigest::Sha256,
                "abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (LegacyDigest::Md5, "abc", "900150983cd24fb0d6963f7d28e17f72"),
            (LegacyDigest::Md5, "message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
        ];
        for (algorithm, password, hex) in vectors {
            let check =
                |password: &str, hex: &str| verify_legacy(password.as_bytes(), &digest(algorithm, hex, "", false));
            assert!(check(password, hex), "{algorithm:?} {password}");
            assert!(
                check(password, &hex.to_lowercase()),
                "{algorithm:?} {password} in lowercase"
            );
            assert!(
                check(password, &hex.to_uppercase()),
                "{algorithm:?} {password} in uppercase"
            );
            assert!(!check("abd", hex), "{algorithm:?}: a wrong password");
            assert!(!check(password, &hex[2..]), "{algorithm:?}: a short digest");
            assert!(!check(password, &format!("{hex}00")), "{algorithm:?}: a long digest");
            assert!(
                !check(password, &hex.replacen(&hex[..1], "g", 1)),
                "{algorithm:?}: not hex"
            );
        }
        // A digest of another length is another scheme's.
        assert!(!verify_legacy(
            b"abc",
            &digest(LegacyDigest::Sha256, "900150983cd24fb0d6963f7d28e17f72", "", false)
        ));
    }

    #[test]
    fn a_legacy_salt_goes_after_the_password_unless_it_goes_first() {
        // SHA-256 of "abc" as the password "ab" with the salt "c", and as "bc" with the salt "a" before it.
        let abc = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        assert!(verify_legacy(b"ab", &digest(LegacyDigest::Sha256, abc, "c", false)));
        assert!(verify_legacy(b"bc", &digest(LegacyDigest::Sha256, abc, "a", true)));
        assert!(!verify_legacy(b"bc", &digest(LegacyDigest::Sha256, abc, "a", false)));
        assert!(!verify_legacy(b"ab", &digest(LegacyDigest::Sha256, abc, "c", true)));
        assert!(
            !verify_legacy(b"ab", &digest(LegacyDigest::Sha256, abc, "", false)),
            "the salt counts"
        );
    }

    #[test]
    fn legacy_bcrypt_hashes_match_the_openwall_vectors_of_every_version() {
        // crypt_blowfish's test vectors; `$2b$` and `$2y$` hash an ASCII password as `$2a$` does.
        let long = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789chars after 72 are ignored";
        let vectors: [(&[u8], &str); 6] = [
            (b"U*U", "$2a$05$CCCCCCCCCCCCCCCCCCCCC.E5YPO9kmyuRGyh0XouQYb4YMJKvyOeW"),
            (b"U*U*", "$2a$05$CCCCCCCCCCCCCCCCCCCCC.VGOzA784oUp/Z0DY336zx7pLYAy0lwK"),
            (b"U*U*U", "$2a$05$XXXXXXXXXXXXXXXXXXXXXOAcXxm9kjPGEMsLznoKqmqw7tc8WCx4a"),
            (
                long.as_bytes(),
                "$2a$05$abcdefghijklmnopqrstuu5s2v8.iXieOjg/.AySBTTZIIVFJeBui",
            ),
            (b"\xa3", "$2a$05$/OK.fbVrR/bpIqNJ5ianF.Sa7shbm4.OzKpvFnX1pQLmQW96oUlCq"),
            (b"\xa3", "$2y$05$/OK.fbVrR/bpIqNJ5ianF.Sa7shbm4.OzKpvFnX1pQLmQW96oUlCq"),
        ];
        for (password, hash) in vectors {
            assert!(verify_legacy(password, &LegacyHash::Bcrypt(hash.into())), "{hash}");
        }
        let u = "$2a$05$CCCCCCCCCCCCCCCCCCCCC.E5YPO9kmyuRGyh0XouQYb4YMJKvyOeW";
        for version in ["2b", "2x", "2y"] {
            let hash = u.replacen("2a", version, 1);
            assert!(verify_legacy(b"U*U", &LegacyHash::Bcrypt(hash)), "{version}");
        }
        assert!(
            !verify_legacy(b"U*V", &LegacyHash::Bcrypt(u.into())),
            "a wrong password"
        );
        assert!(
            !verify_legacy(b"U*U", &LegacyHash::Bcrypt(u[..59].into())),
            "a cut hash"
        );
        assert!(!verify_legacy(b"U*U", &LegacyHash::Bcrypt(u.replacen("2a", "3a", 1))));
        assert!(!verify_legacy(b"U*U", &LegacyHash::Bcrypt("not a hash".into())));
        assert!(!verify_legacy(b"U*U", &LegacyHash::Bcrypt(String::new())));
    }

    #[test]
    fn legacy_bcrypt_hashes_of_bytes_above_127_match_as_crypt_blowfish_made_them() {
        // crypt_blowfish's test vectors: `$2x$` reproduces its sign-extension flaw, `$2a$` its countermeasure for a
        // password the flaw collides with, `$2b$` and `$2y$` the correct algorithm.
        let ce5 = "/OK.fbVrR/bpIqNJ5ianF.CE5elHaaO4EbggVDjb8P19RukzXSM3e";
        let n25 = "/OK.fbVrR/bpIqNJ5ianF.o./n25XVfn6oAPaUvHe.Csk4zRfsYPi";
        let rht = "/OK.fbVrR/bpIqNJ5ianF.nRht2l/HRhr6zmCp9vYUvvsqynflf9e";
        let ifl = "/OK.fbVrR/bpIqNJ5ianF.6IflQkJytoRVc1yuaNtHfiuq.FRlSIS";
        let long: &[u8] = b"\xff\xa334\xff\xff\xff\xa3345";
        let vectors: [(&[u8], &str, &str); 17] = [
            (b"\xa3", "2x", ce5),
            (b"\xff\xff\xa3", "2x", ce5),
            (b"\xff\xff\xa3", "2y", ce5),
            (b"\xff\xff\xa3", "2b", ce5),
            (
                b"\xff\xff\xa3",
                "2a",
                "/OK.fbVrR/bpIqNJ5ianF.nqd1wy.pTMdcvrRWxyiGL2eMz.2a85.",
            ),
            (b"1\xa3345", "2x", n25),
            (b"\xff\xa3345", "2x", n25),
            (long, "2x", n25),
            (long, "2y", n25),
            (long, "2a", "/OK.fbVrR/bpIqNJ5ianF.ZC1JEJ8Z4gPfpe1JOr/oyPXTWl9EFd."),
            (b"\xff\xa3345", "2y", rht),
            (b"\xff\xa3345", "2a", rht),
            (b"\xa3ab", "2a", ifl),
            (b"\xa3ab", "2x", ifl),
            (b"\xa3ab", "2y", ifl),
            (
                b"\xd1\x91",
                "2x",
                "6bNw2HLQYeqHYyBfLMsv/OiwqTymGIGzFsA4hOTWebfehXHNprcAS",
            ),
            (
                b"\xd0\xc1\xd2\xcf\xcc\xd8",
                "2x",
                "6bNw2HLQYeqHYyBfLMsv/O9LIGgn8OMzuDoHfof8AQimSGfcSWxnS",
            ),
        ];
        let bcrypt = |version: &str, rest: &str| LegacyHash::Bcrypt(format!("${version}$05${rest}"));
        for (password, version, rest) in vectors {
            assert!(
                verify_legacy(password, &bcrypt(version, rest)),
                "{password:?} ${version}$"
            );
        }
        // Another library's `$2a$` is the correct algorithm, with no countermeasure.
        assert!(verify_legacy(b"\xff\xff\xa3", &bcrypt("2a", ce5)));
        // The flaw and the countermeasure belong to their own versions only.
        let sa7 = "/OK.fbVrR/bpIqNJ5ianF.Sa7shbm4.OzKpvFnX1pQLmQW96oUlCq";
        assert!(verify_legacy(b"\xa3", &bcrypt("2y", sa7)), "the correct hash of \\xa3");
        assert!(!verify_legacy(b"\xa3", &bcrypt("2x", sa7)));
        assert!(!verify_legacy(b"\xa3", &bcrypt("2y", ce5)));
        assert!(!verify_legacy(
            b"\xff\xff\xa3",
            &bcrypt("2y", "/OK.fbVrR/bpIqNJ5ianF.nqd1wy.pTMdcvrRWxyiGL2eMz.2a85.")
        ));
        // A password ends at its first NUL, as in C.
        assert!(verify_legacy(b"\xa3\0tail", &bcrypt("2y", sa7)));
    }

    #[test]
    fn a_legacy_bcrypt_hash_that_asks_for_more_than_the_worker_gives_never_matches() {
        let started = std::time::Instant::now();
        let costly = "$2a$31$CCCCCCCCCCCCCCCCCCCCC.E5YPO9kmyuRGyh0XouQYb4YMJKvyOeW";
        assert!(!verify_legacy(b"U*U", &LegacyHash::Bcrypt(costly.into())));
        assert!(!verify_legacy(
            b"U*U",
            &LegacyHash::Bcrypt(costly.replacen("31", "15", 1))
        ));
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "neither was run");
    }

    #[test]
    fn a_legacy_check_runs_on_the_password_worker() {
        let (s, mut done) = secrets();
        let abc = "900150983CD24FB0D6963F7D28E17F72";
        assert!(s.verify_legacy(1, b"abc".to_vec(), digest(LegacyDigest::Md5, abc, "", false)));
        assert!(s.verify_legacy(2, b"abd".to_vec(), digest(LegacyDigest::Md5, abc, "", false)));
        assert_eq!(
            done.blocking_recv(),
            Some(Done::Verified {
                ticket: 1,
                matches: true
            })
        );
        assert_eq!(
            done.blocking_recv(),
            Some(Done::Verified {
                ticket: 2,
                matches: false
            })
        );
    }

    #[test]
    fn totp_matches_the_rfc_6238_vectors() {
        // RFC 6238 appendix B, SHA-1, the ASCII key "12345678901234567890"; the vectors are 8 digits, ours the last 6.
        let secret = base32_encode(b"12345678901234567890");
        for (time, code) in [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
        ] {
            assert_eq!(totp_verify(&secret, code, time, None), Some(time / 30), "{time}");
        }
        assert_eq!(totp_verify(&secret, "287083", 59, None), None, "a wrong code");
        assert_eq!(totp_verify(&secret, "28708", 59, None), None, "a short code");
        assert_eq!(totp_verify(&secret, "28708a", 59, None), None, "not digits");
        assert_eq!(totp_verify("", "287082", 59, None), None, "no secret");
        assert_eq!(totp_verify("not base32!", "287082", 59, None), None);
    }

    #[test]
    fn a_totp_code_is_taken_in_the_steps_next_to_now_and_only_once() {
        let secret = totp_secret().expect("secret");
        assert_eq!(secret.len(), 32);
        let key = base32_decode(&secret).expect("base32");
        let now = 1_800_000_000u64;
        let step = now / 30;
        let code = |step| format!("{:06}", totp_code(&key, step));

        assert_eq!(totp_verify(&secret, &code(step), now, None), Some(step));
        assert_eq!(
            totp_verify(&secret, &code(step - 1), now, None),
            Some(step - 1),
            "a slow clock"
        );
        assert_eq!(
            totp_verify(&secret, &code(step + 1), now, None),
            Some(step + 1),
            "a fast clock"
        );
        assert_eq!(totp_verify(&secret, &code(step - 2), now, None), None, "too old");
        assert_eq!(
            totp_verify(&secret, &code(step), now, Some(step)),
            None,
            "the code of a step already taken"
        );
        assert_eq!(totp_verify(&secret, &code(step), now, Some(step - 1)), Some(step));
        assert_eq!(
            totp_verify(&secret.to_lowercase(), &code(step), now, None),
            Some(step),
            "as an app shows it"
        );
    }

    #[test]
    fn sealed_text_opens_only_in_its_scope_with_its_key_and_untouched() {
        let (s, _done) = secrets();
        let sealed = s.seal("accounts", b"JBSWY3DPEHPK3PXP").expect("sealed");
        assert!(!sealed.contains("JBSWY"));
        assert_ne!(
            sealed,
            s.seal("accounts", b"JBSWY3DPEHPK3PXP").expect("sealed"),
            "a nonce of its own"
        );
        assert_eq!(
            s.open("accounts", &sealed).as_deref(),
            Some(b"JBSWY3DPEHPK3PXP".as_slice())
        );
        assert_eq!(s.open("other", &sealed), None, "another resource");
        let (other_key, _d) = Secrets::new([8; 32]);
        assert_eq!(other_key.open("accounts", &sealed), None, "another server");
        let mut damaged = sealed.clone().into_bytes();
        damaged[20] = if damaged[20] == b'A' { b'B' } else { b'A' };
        assert_eq!(s.open("accounts", &String::from_utf8(damaged).unwrap()), None);
        assert_eq!(s.open("accounts", "short"), None);
        assert_eq!(s.open("accounts", ""), None);
    }

    #[test]
    fn a_random_token_is_hex_of_the_asked_length() {
        let token = random_token(16).expect("token");
        assert_eq!(token.len(), 32);
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(Some(token), random_token(16));
    }

    #[test]
    fn base32_round_trips() {
        for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar"] {
            assert_eq!(base32_decode(&base32_encode(bytes)).as_deref(), Some(bytes));
        }
        assert_eq!(base32_encode(b"foobar"), "MZXW6YTBOI");
    }
}
