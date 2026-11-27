//! What a resource needs to keep logins safe without writing cryptography in Lua: password hashes (Argon2id, on a
//! thread of their own), time-based one-time codes (RFC 6238), sealing of what it stores, and random tokens. The
//! primitives are the libraries'; this module only fixes the parameters and the formats.

use std::path::Path;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use ring::hmac;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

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
