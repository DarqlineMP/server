//! The server identity: an Ed25519 key kept in a file next to `resources/`. The launcher and the client pin its public
//! half, so the key outlives every restart and update; a new key looks to every player like another server
//! pretending to be this one. See docs/protocol/connection.md §Server query.

use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::file_replace::replace;
use crate::protocol::{SERVER_KEY_LEN, SIGNATURE_LEN};

/// The key file name, next to `resources/`. Its 32 bytes are the Ed25519 seed.
pub const IDENTITY_FILE: &str = "server_identity.key";

/// The file of rotation statements, next to the key file: how this identity came to its current key.
pub const ROTATION_FILE: &str = "server_identity.rotation";
/// What a rotation statement's signature covers before the two keys.
pub const ROTATION_SIGNATURE_CONTEXT: &[u8] = b"DarqlineMP rotation\0";

const SEED_LEN: usize = 32;
const ROTATION_RECORD_LEN: usize = SERVER_KEY_LEN + SERVER_KEY_LEN + SIGNATURE_LEN;
// Far more rotations than a server makes; a longer file is damaged.
const MAX_ROTATIONS: usize = 64;

/// The holder of `previous` hands the server identity over to `next`: `signature` is Ed25519 by `previous` over the
/// context and both keys. See docs/protocol/connection.md §Key rotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rotation {
    pub previous: [u8; SERVER_KEY_LEN],
    pub next: [u8; SERVER_KEY_LEN],
    pub signature: [u8; SIGNATURE_LEN],
}

impl Rotation {
    pub fn verifies(&self) -> bool {
        let message = [ROTATION_SIGNATURE_CONTEXT, &self.previous, &self.next].concat();
        VerifyingKey::from_bytes(&self.previous).is_ok_and(|key| {
            key.verify_strict(&message, &Signature::from_bytes(&self.signature))
                .is_ok()
        })
    }
}

// PrivateKeyInfo of an Ed25519 key (RFC 8410): this prefix, then the 32 seed bytes.
const PKCS8_PREFIX: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];

pub struct Identity {
    key: SigningKey,
}

impl Identity {
    /// The key in `path`, or a new one written there when the file doesn't exist. Any other failure is an error: a key
    /// replaced behind the operator's back would lock every player out, and one others can read signs for them too.
    pub fn load_or_create(path: &Path) -> Result<Identity, String> {
        load_or_create_seed(path).map(Identity::from_seed)
    }

    /// A key that lives only in memory: tests, and a session the server hasn't given its own key yet.
    pub fn generate() -> Option<Identity> {
        let mut seed = [0u8; SEED_LEN];
        getrandom::fill(&mut seed).ok()?;
        Some(Identity::from_seed(seed))
    }

    pub fn from_seed(seed: [u8; SEED_LEN]) -> Identity {
        Identity {
            key: SigningKey::from_bytes(&seed),
        }
    }

    pub fn public_key(&self) -> [u8; SERVER_KEY_LEN] {
        self.key.verifying_key().to_bytes()
    }

    pub fn sign(&self, message: &[u8]) -> [u8; SIGNATURE_LEN] {
        self.key.sign(message).to_bytes()
    }

    /// The server's end of the game connection's handshakes, which this key signs.
    pub fn game_responder(&self, now: std::time::Instant) -> dlmp_game::Responder {
        dlmp_game::Responder::new(&self.key.to_bytes(), now)
    }

    /// The statement that hands this identity over to the key `next`.
    pub fn hand_over(&self, next: &[u8; SERVER_KEY_LEN]) -> Rotation {
        let previous = self.public_key();
        Rotation {
            previous,
            next: *next,
            signature: self.sign(&[ROTATION_SIGNATURE_CONTEXT, &previous, next].concat()),
        }
    }

    /// The key as an unencrypted PKCS #8 document (RFC 8410), for the TLS of the control channel.
    pub(crate) fn pkcs8(&self) -> [u8; PKCS8_PREFIX.len() + SEED_LEN] {
        let mut der = [0u8; PKCS8_PREFIX.len() + SEED_LEN];
        der[..PKCS8_PREFIX.len()].copy_from_slice(&PKCS8_PREFIX);
        der[PKCS8_PREFIX.len()..].copy_from_slice(&self.key.to_bytes());
        der
    }

    /// The short form players compare: the first 8 bytes of SHA-256 of the public key, in groups of four hex digits.
    pub fn fingerprint(&self) -> String {
        let digest = Sha256::digest(self.public_key());
        digest[..8]
            .chunks(2)
            .map(|pair| format!("{:02X}{:02X}", pair[0], pair[1]))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The whole public key in hex, as the launcher's list of known servers takes it.
    pub fn public_key_hex(&self) -> String {
        self.public_key().iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// The 32 secret bytes in `path`, or new random ones written there when the file doesn't exist: the identity key and
/// the other key files next to `resources/`. The file must be the server's own (`open_private`) and is never replaced.
pub(crate) fn load_or_create_seed(path: &Path) -> Result<[u8; SEED_LEN], String> {
    match read_key(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut seed = [0u8; SEED_LEN];
            getrandom::fill(&mut seed).map_err(|_| "no OS randomness for a new key".to_string())?;
            match write_new(path, &seed) {
                Ok(()) => Ok(seed),
                // Another server on the same folder wrote its key first: both go on with that one.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    read_key(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
                }
                Err(e) => Err(format!("cannot write {}: {e}", path.display())),
            }
        }
        read => read.map_err(|e| format!("cannot read {}: {e}", path.display())),
    }
}

/// The rotation statements in `path` that lead to the key `current`, oldest first; none without the file. A file
/// whose statements do not chain to `current` is an error. A last statement that leads on from `current` is one a
/// rotation wrote before it was interrupted: its new key never came into use, so it is left out.
pub fn load_rotations(path: &Path, current: &[u8; SERVER_KEY_LEN]) -> Result<Vec<Rotation>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let damaged = |why: &str| format!("{} is damaged: {why}", path.display());
    if bytes.len() % ROTATION_RECORD_LEN != 0 || bytes.len() / ROTATION_RECORD_LEN > MAX_ROTATIONS {
        return Err(damaged("its length is not a list of statements"));
    }
    let mut rotations: Vec<Rotation> = bytes
        .chunks(ROTATION_RECORD_LEN)
        .map(|record| Rotation {
            previous: record[..SERVER_KEY_LEN].try_into().expect("key"),
            next: record[SERVER_KEY_LEN..2 * SERVER_KEY_LEN].try_into().expect("key"),
            signature: record[2 * SERVER_KEY_LEN..].try_into().expect("signature"),
        })
        .collect();
    if !rotations.iter().all(Rotation::verifies) {
        return Err(damaged("a statement's signature does not verify"));
    }
    if rotations.windows(2).any(|pair| pair[0].next != pair[1].previous) {
        return Err(damaged("its statements do not follow one another"));
    }
    match rotations.last() {
        None => Ok(rotations),
        Some(last) if last.next == *current => Ok(rotations),
        Some(last) if last.previous == *current => {
            rotations.pop();
            Ok(rotations)
        }
        Some(_) => Err(format!(
            "{} does not lead to the key in use: it belongs to another identity key",
            path.display()
        )),
    }
}

/// Replaces the identity key in `key_path` with a new one and records the hand-over, signed by the old key, in
/// `rotation_path`. The old key is kept beside the new one as `<key file>.old`. Returns the old and the new identity.
/// The statement is written before the key: an interruption between the two leaves the old key in use and a statement
/// `load_rotations` ignores.
pub fn rotate(key_path: &Path, rotation_path: &Path) -> Result<(Identity, Identity), String> {
    let old = read_key(key_path)
        .map(Identity::from_seed)
        .map_err(|e| format!("cannot read {}: {e}", key_path.display()))?;
    let mut rotations = load_rotations(rotation_path, &old.public_key())?;
    if rotations.len() >= MAX_ROTATIONS {
        return Err(format!(
            "{} holds {MAX_ROTATIONS} rotations already",
            rotation_path.display()
        ));
    }
    let new = Identity::generate().ok_or("no OS randomness for a new identity key")?;
    rotations.push(old.hand_over(&new.public_key()));
    let records: Vec<u8> = rotations
        .iter()
        .flat_map(|r| [r.previous.as_slice(), &r.next, &r.signature].concat())
        .collect();
    let write = |path: &Path, bytes: &[u8]| {
        write_over(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
    };
    write(&key_path.with_extension("key.old"), &old.key.to_bytes())?;
    write(rotation_path, &records)?;
    write(key_path, &new.key.to_bytes())?;
    Ok((old, new))
}

// Keys are rotated by a command of their own, not by a running server: a wait stalls nobody.
const REPLACE_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

// Writes `path` whole, over what is there: to a temporary file of its own, readable by the owner only where the OS has
// the notion, then renamed into place.
fn write_over(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let tmp = path.with_file_name(name);
    let _ = fs::remove_file(&tmp);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written
        .and_then(|()| replace(&tmp, path, REPLACE_WAIT))
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
}

fn read_key(path: &Path) -> io::Result<[u8; SEED_LEN]> {
    let mut bytes = Vec::with_capacity(SEED_LEN);
    open_private(path)?.take(SEED_LEN as u64 + 1).read_to_end(&mut bytes)?;
    bytes
        .try_into()
        .map_err(|b: Vec<u8>| io::Error::other(format!("it holds {} bytes, a key file is {SEED_LEN}", b.len())))
}

// Opens the key file only if it is the server's own: a regular file, not a link to one, and on Unix owned by the user
// the server runs as and closed to group and others.
fn open_private(path: &Path) -> io::Result<fs::File> {
    let refuse = |why: String| io::Error::other(why);
    // A link is refused without opening it: on Unix the open itself won't follow one.
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(refuse("it is a symbolic link; put the key file itself there".into()));
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW);
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(refuse("it is not a regular file".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.mode() & 0o077 != 0 {
            return Err(refuse(format!(
                "group or others may access it (mode {:03o}); `chmod 600` it",
                meta.mode() & 0o777
            )));
        }
        // SAFETY: geteuid has no preconditions and cannot fail.
        let me = unsafe { libc::geteuid() };
        if meta.uid() != me {
            return Err(refuse(format!(
                "it belongs to user {}, the server runs as user {me}; `chown` it",
                meta.uid()
            )));
        }
    }
    Ok(file)
}

// The file appears whole or not at all, readable by the owner only where the OS has the notion, and never over a key
// already there: `AlreadyExists` when another process published first. The temporary file has a name of its own and
// is created anew; it is published by a hard link, which unlike a rename doesn't replace an existing file.
fn write_new(path: &Path, seed: &[u8]) -> io::Result<()> {
    let mut tag = [0u8; 8];
    getrandom::fill(&mut tag).map_err(|e| io::Error::other(e.to_string()))?;
    let tag: String = tag.iter().map(|b| format!("{b:02x}")).collect();
    let tmp = path.with_extension(format!("key.{tag}.tmp"));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp)?;
    let published = file.write_all(seed).and_then(|()| file.sync_all()).and_then(|()| {
        drop(file);
        fs::hard_link(&tmp, path)
    });
    // The temporary name holds the secret too; once linked, the key lives on at `path`.
    let _ = fs::remove_file(&tmp);
    published
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("dlmp-identity-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_new_key_is_written_once_and_read_back() {
        let dir = temp_dir("create");
        let path = dir.join(IDENTITY_FILE);
        let first = Identity::load_or_create(&path).expect("created");
        assert_eq!(fs::read(&path).expect("file").len(), SEED_LEN);
        let again = Identity::load_or_create(&path).expect("loaded");
        assert_eq!(first.public_key(), again.public_key());
        assert!(!dir.join("server_identity.key.tmp").exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_damaged_key_file_is_an_error_and_stays_as_it_was() {
        let dir = temp_dir("damaged");
        let path = dir.join(IDENTITY_FILE);
        fs::write(&path, b"not a key").expect("write");
        // Owner-only, as the server demands of a key file: the length check is what this test reaches.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod");
        }
        let err = Identity::load_or_create(&path).err().expect("refused");
        assert!(err.contains("9 bytes"), "{err}");
        assert_eq!(fs::read(&path).expect("file"), b"not a key");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_new_key_never_replaces_one_already_published() {
        let dir = temp_dir("published");
        let path = dir.join(IDENTITY_FILE);
        fs::write(&path, [5u8; SEED_LEN]).expect("published");
        let err = write_new(&path, &[6u8; SEED_LEN]).expect_err("refused");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).expect("file"), [5u8; SEED_LEN]);
        assert_eq!(fs::read_dir(&dir).expect("dir").count(), 1, "no temporary file left");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn servers_starting_together_on_one_folder_end_up_with_one_key() {
        const SERVERS: usize = 16;
        let dir = temp_dir("race");
        let path = dir.join(IDENTITY_FILE);
        let start = std::sync::Barrier::new(SERVERS);
        let keys: Vec<_> = std::thread::scope(|s| {
            let started: Vec<_> = (0..SERVERS)
                .map(|_| {
                    s.spawn(|| {
                        start.wait();
                        Identity::load_or_create(&path).expect("identity").public_key()
                    })
                })
                .collect();
            started.into_iter().map(|t| t.join().expect("thread")).collect()
        });
        let on_disk = Identity::load_or_create(&path).expect("loaded").public_key();
        assert!(
            keys.iter().all(|k| *k == on_disk),
            "every server holds the published key"
        );
        assert_eq!(fs::read_dir(&dir).expect("dir").count(), 1, "no temporary file left");
        fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_key_others_can_read_or_a_link_to_one_is_refused() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = temp_dir("private");
        let path = dir.join(IDENTITY_FILE);
        Identity::load_or_create(&path).expect("created");
        assert_eq!(fs::metadata(&path).expect("meta").permissions().mode() & 0o777, 0o600);

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("chmod");
        let err = Identity::load_or_create(&path).err().expect("refused");
        assert!(err.contains("chmod 600"), "{err}");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod back");

        let link = dir.join("linked.key");
        symlink(&path, &link).expect("symlink");
        let err = Identity::load_or_create(&link).err().expect("refused");
        assert!(err.contains("symbolic link"), "{err}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_unreadable_key_path_is_an_error() {
        let dir = temp_dir("unreadable");
        let path = dir.join(IDENTITY_FILE);
        fs::create_dir(&path).expect("a directory in place of the file");
        assert!(Identity::load_or_create(&path).is_err());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_rotation_replaces_the_key_and_leaves_a_statement_the_old_key_signed() {
        let dir = temp_dir("rotate");
        let (key, statements) = (dir.join(IDENTITY_FILE), dir.join(ROTATION_FILE));
        let first = Identity::load_or_create(&key).expect("created");
        assert_eq!(
            load_rotations(&statements, &first.public_key()),
            Ok(vec![]),
            "no file, no rotations"
        );

        let (old, second) = rotate(&key, &statements).expect("rotated");
        assert_eq!(old.public_key(), first.public_key());
        assert_ne!(second.public_key(), first.public_key());
        assert_eq!(
            Identity::load_or_create(&key).expect("loaded").public_key(),
            second.public_key(),
            "the key file holds the new key"
        );
        assert_eq!(
            fs::read(dir.join("server_identity.key.old")).expect("backup"),
            first.key.to_bytes(),
            "the old key is kept"
        );
        let chain = load_rotations(&statements, &second.public_key()).expect("chain");
        assert_eq!(chain, vec![first.hand_over(&second.public_key())]);
        assert!(chain[0].verifies());

        let (_, third) = rotate(&key, &statements).expect("rotated again");
        let chain = load_rotations(&statements, &third.public_key()).expect("chain");
        assert_eq!(
            chain.iter().map(|r| (r.previous, r.next)).collect::<Vec<_>>(),
            vec![
                (first.public_key(), second.public_key()),
                (second.public_key(), third.public_key())
            ]
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn statements_that_do_not_lead_to_the_key_in_use_stop_the_start() {
        let dir = temp_dir("rotation-check");
        let path = dir.join(ROTATION_FILE);
        let (a, b, c) = (
            Identity::from_seed([1; 32]),
            Identity::from_seed([2; 32]),
            Identity::from_seed([3; 32]),
        );
        let record = |r: &Rotation| [r.previous.as_slice(), &r.next, &r.signature].concat();
        let a_to_b = a.hand_over(&b.public_key());

        fs::write(&path, record(&a_to_b)).expect("write");
        assert_eq!(load_rotations(&path, &b.public_key()), Ok(vec![a_to_b.clone()]));
        assert_eq!(
            load_rotations(&path, &a.public_key()),
            Ok(vec![]),
            "an interrupted rotation: the old key is still in use"
        );
        assert!(
            load_rotations(&path, &c.public_key()).is_err(),
            "another identity's file"
        );

        let mut forged = a_to_b.clone();
        forged.next = c.public_key();
        fs::write(&path, record(&forged)).expect("write");
        assert!(
            load_rotations(&path, &c.public_key()).is_err(),
            "a statement the old key did not sign"
        );

        let gap = [record(&a_to_b), record(&c.hand_over(&a.public_key()))].concat();
        fs::write(&path, gap).expect("write");
        assert!(
            load_rotations(&path, &a.public_key()).is_err(),
            "statements out of order"
        );

        fs::write(&path, &record(&a_to_b)[..100]).expect("write");
        assert!(load_rotations(&path, &b.public_key()).is_err(), "a cut file");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn fingerprint_and_hex_name_the_public_key() {
        let id = Identity::from_seed([7; SEED_LEN]);
        let fp = id.fingerprint();
        assert_eq!(fp.len(), 19);
        assert_eq!(fp.split(' ').count(), 4);
        assert_eq!(id.public_key_hex().len(), 64);
        assert_ne!(Identity::from_seed([8; SEED_LEN]).fingerprint(), fp);
    }
}
