//! The IP ban list: server state the gamemode or the operator changes, kept in a TOML file next to `resources/` so it
//! outlives a restart. If the server cannot read the file, it does not start
//! (fail-closed): an empty list would let every banned address back in.

use std::collections::HashMap;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::file_replace::{GAME_LOOP_WAIT, replace};
use crate::text::reject_text;

/// The ban file's name, next to the `resources` directory.
pub const BAN_FILE: &str = "bans.toml";

/// One active ban as the facade reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ban {
    pub ip: IpAddr,
    /// Shown to the banned player: printable, up to `CONNECT_REJECT_TEXT_LEN` bytes, may be empty.
    pub reason: String,
    /// Whole seconds until it ends, rounded up; None for a permanent ban.
    pub seconds_left: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BanRecord {
    ip: IpAddr,
    #[serde(default)]
    reason: String,
    /// Unix seconds the ban ends at; absent for a permanent ban.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<u64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BanFile {
    #[serde(default)]
    ban: Vec<BanRecord>,
}

/// The ban list and the file that keeps it; without a file (tests) it lives in memory only.
#[derive(Debug, Default)]
pub struct BanList {
    path: Option<PathBuf>,
    bans: HashMap<IpAddr, BanRecord>,
}

// One address, one key: an IPv4-mapped IPv6 address is the IPv4 address the socket reports.
fn key(ip: IpAddr) -> IpAddr {
    ip.to_canonical()
}

impl BanList {
    /// A list kept in memory only.
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Reads the list from `path`; a missing file is an empty list. A file that does not parse, repeats an address or
    /// holds a reason the refusal cannot carry is an error naming the problem.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        let file: BanFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut bans = HashMap::new();
        for record in file.ban {
            if reject_text(&record.reason).is_none() {
                return Err(format!(
                    "{}: the reason of {} is not printable or too long",
                    path.display(),
                    record.ip
                ));
            }
            let ip = key(record.ip);
            if bans.insert(ip, BanRecord { ip, ..record }).is_some() {
                return Err(format!("{}: {ip} is banned twice", path.display()));
            }
        }
        Ok(Self {
            path: Some(path.to_path_buf()),
            bans,
        })
    }

    /// The ban `ip` is under at `now`, if any.
    pub fn active(&self, ip: IpAddr, now: u64) -> Option<Ban> {
        self.bans
            .get(&key(ip))
            .filter(|r| r.until.is_none_or(|until| until > now))
            .map(|r| Ban {
                ip: r.ip,
                reason: r.reason.clone(),
                seconds_left: r.until.map(|until| until - now),
            })
    }

    /// Every ban active at `now`, by address.
    pub fn list(&self, now: u64) -> Vec<Ban> {
        let mut bans: Vec<Ban> = self.bans.keys().filter_map(|&ip| self.active(ip, now)).collect();
        bans.sort_by_key(|b| b.ip);
        bans
    }

    /// Bans `ip` for `seconds` from `now` (None: for good), replacing a ban it had, and writes the file. The caller
    /// checked the reason. On a write failure nothing changes.
    pub fn ban(&mut self, ip: IpAddr, reason: &str, seconds: Option<u64>, now: u64) -> std::io::Result<()> {
        let ip = key(ip);
        let record = BanRecord {
            ip,
            reason: reason.to_string(),
            until: seconds.map(|s| now.saturating_add(s)),
        };
        let previous = self.bans.insert(ip, record);
        self.commit(now).inspect_err(|_| match previous {
            Some(previous) => {
                self.bans.insert(ip, previous);
            }
            None => {
                self.bans.remove(&ip);
            }
        })
    }

    /// Lifts the active ban of `ip` and writes the file; false when it had none. On a write failure nothing changes.
    pub fn unban(&mut self, ip: IpAddr, now: u64) -> std::io::Result<bool> {
        let ip = key(ip);
        if self.active(ip, now).is_none() {
            return Ok(false);
        }
        let Some(previous) = self.bans.remove(&ip) else {
            return Ok(false);
        };
        self.commit(now).inspect_err(|_| {
            self.bans.insert(ip, previous);
        })?;
        Ok(true)
    }

    // Writes the active bans to the file through a temporary one, so a crash mid-write leaves the old file whole.
    fn commit(&mut self, now: u64) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let mut records: Vec<BanRecord> = self
            .bans
            .values()
            .filter(|r| r.until.is_none_or(|until| until > now))
            .cloned()
            .collect();
        records.sort_by_key(|r| r.ip);
        let text = toml::to_string(&BanFile { ban: records }).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("toml.tmp");
        // A new file, not one an interrupted write left: it names the banned players' addresses, readable by the
        // server's user only.
        let _ = std::fs::remove_file(&tmp);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp)?;
        file.write_all(text.as_bytes())?;
        // On the disk before the name moves: an empty file after a power cut would read as no bans.
        file.sync_all()?;
        drop(file);
        replace(&tmp, path, GAME_LOOP_WAIT)
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn ip(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, last))
    }

    // A fresh file path under the system temp directory, removed by the guard.
    struct TempFile(PathBuf);

    impl TempFile {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            Self(std::env::temp_dir().join(format!("dlmp-bans-{}-{n}.toml", std::process::id())))
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            std::fs::remove_file(&self.0).ok();
        }
    }

    #[test]
    fn a_ban_ends_at_its_time_and_a_permanent_one_never() {
        let mut list = BanList::in_memory();
        list.ban(ip(1), "flood", Some(60), NOW).unwrap();
        list.ban(ip(2), "", None, NOW).unwrap();
        assert_eq!(list.active(ip(1), NOW + 59).and_then(|b| b.seconds_left), Some(1));
        assert!(list.active(ip(1), NOW + 60).is_none(), "ended");
        assert_eq!(list.active(ip(2), u64::MAX - 1).map(|b| b.seconds_left), Some(None));
        assert_eq!(list.list(NOW + 60).len(), 1, "the list leaves an ended ban out");
    }

    #[test]
    fn unban_lifts_only_an_active_ban() {
        let mut list = BanList::in_memory();
        list.ban(ip(1), "x", Some(10), NOW).unwrap();
        assert!(!list.unban(ip(2), NOW).unwrap(), "never banned");
        assert!(!list.unban(ip(1), NOW + 10).unwrap(), "already ended");
        list.ban(ip(1), "x", Some(10), NOW).unwrap();
        assert!(list.unban(ip(1), NOW).unwrap());
        assert!(list.active(ip(1), NOW).is_none());
    }

    #[test]
    fn an_ipv4_mapped_address_is_the_ipv4_one() {
        let mut list = BanList::in_memory();
        list.ban("::ffff:203.0.113.1".parse().unwrap(), "x", None, NOW).unwrap();
        assert!(list.active(ip(1), NOW).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_server_user_reads_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let file = TempFile::new();
        let mut list = BanList::load(&file.0).expect("a missing file is an empty list");
        list.ban(ip(1), "flood", None, NOW).unwrap();
        let mode = std::fs::metadata(&file.0).expect("the file").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[cfg(windows)]
    #[test]
    fn a_ban_the_file_cannot_take_changes_nothing() {
        let file = TempFile::new();
        let mut list = BanList::load(&file.0).expect("a missing file is an empty list");
        list.ban(ip(1), "flood", None, NOW).unwrap();
        let held = crate::file_replace::hold_open(&file.0);
        assert!(list.ban(ip(2), "flood", None, NOW).is_err());
        assert!(list.unban(ip(1), NOW).is_err());
        assert!(list.active(ip(2), NOW).is_none());
        assert!(list.active(ip(1), NOW).is_some());
        drop(held);
        list.ban(ip(2), "flood", None, NOW)
            .expect("saved once the file is let go");
        assert_eq!(BanList::load(&file.0).expect("loads").list(NOW).len(), 2);
    }

    #[test]
    fn the_file_outlives_a_restart_without_the_ended_bans() {
        let file = TempFile::new();
        let mut list = BanList::load(&file.0).expect("a missing file is an empty list");
        list.ban(ip(1), "Кидала", None, NOW).unwrap();
        list.ban(ip(2), "short", Some(5), NOW).unwrap();
        list.ban(ip(3), "gone", Some(100), NOW).unwrap();
        list.unban(ip(3), NOW).unwrap();

        let restarted = BanList::load(&file.0).expect("the file it wrote loads");
        assert_eq!(
            restarted.active(ip(1), NOW + 1_000_000),
            Some(Ban {
                ip: ip(1),
                reason: "Кидала".into(),
                seconds_left: None,
            })
        );
        assert_eq!(restarted.active(ip(2), NOW + 1).and_then(|b| b.seconds_left), Some(4));
        assert!(restarted.active(ip(3), NOW).is_none(), "the lifted ban stays lifted");

        // The next write drops the ban that ended meanwhile.
        let mut restarted = restarted;
        restarted.ban(ip(4), "", None, NOW + 10).unwrap();
        let text = std::fs::read_to_string(&file.0).unwrap();
        assert!(!text.contains("203.0.113.2"), "{text}");
    }

    #[test]
    fn a_damaged_file_is_an_error_not_an_empty_list() {
        let file = TempFile::new();
        for bad in [
            "[[ban]\nip = \"1.2.3.4\"",                      // not TOML
            "[[ban]]\nip = \"1.2.3.999\"",                   // not an address
            "[[ban]]\nreason = \"x\"",                       // no address
            "[[ban]]\nip = \"1.2.3.4\"\nuntil = -1",         // a time before 1970
            "[[ban]]\nip = \"1.2.3.4\"\nby = \"admin\"",     // an unknown field
            "[[ban]]\nip = \"1.2.3.4\"\nreason = \"a\\nb\"", // a reason the refusal cannot carry
            "[[ban]]\nip = \"1.2.3.4\"\nreason = \"123456789012345678901\"",
            "[[ban]]\nip = \"1.2.3.4\"\n[[ban]]\nip = \"::ffff:1.2.3.4\"", // one address twice
        ] {
            std::fs::write(&file.0, bad).unwrap();
            assert!(BanList::load(&file.0).is_err(), "{bad:?} must not load");
        }
    }

    #[test]
    fn a_failed_write_changes_nothing() {
        let dir = TempFile::new();
        std::fs::create_dir(&dir.0).unwrap();
        // The file's place is taken by a directory, so the rename over it fails.
        let path = dir.0.join(BAN_FILE);
        std::fs::create_dir(&path).unwrap();
        let mut list = BanList {
            path: Some(path.clone()),
            bans: HashMap::new(),
        };
        assert!(list.ban(ip(1), "x", None, NOW).is_err());
        assert!(list.active(ip(1), NOW).is_none());
        std::fs::remove_dir(&path).ok();
        std::fs::remove_file(path.with_extension("toml.tmp")).ok();
        std::fs::remove_dir(&dir.0).ok();
    }
}
