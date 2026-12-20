//! Who holds which role: `roles.toml` next to `resources/`, like `bans.toml`. A change is written before it applies, and
//! a file the server cannot read stops it (fail-closed): an empty list would drop every role on the next write.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{MAX_ASSIGNMENTS, MAX_REASON, RoleSet, account_key_ok};
use crate::file_replace::{GAME_LOOP_WAIT, replace};

/// The role file's name, next to the `resources` directory.
pub const ROLE_FILE: &str = "roles.toml";

/// One role an account holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub account: String,
    pub role: String,
    /// Unix seconds the role ends at; absent for good.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<u64>,
    /// Who gave it: `console`, `operator:<name>` or `account:<key>`.
    pub given_by: String,
    /// Unix seconds it was given at.
    pub given_at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleFile {
    /// The auth resource whose account keys the file lists.
    auth_resource: String,
    #[serde(default)]
    role: Vec<Assignment>,
}

/// The role assignments and the file that keeps them; without a file (tests) they live in memory only.
#[derive(Debug, Default)]
pub struct RoleStore {
    path: Option<PathBuf>,
    auth_resource: Option<String>,
    assignments: Vec<Assignment>,
    // The earliest end in `assignments`: `expire` runs at every step and has nothing to do before it.
    next_end: Option<u64>,
}

impl RoleStore {
    /// A list kept in memory only, of the accounts of `auth_resource`.
    pub fn in_memory(auth_resource: Option<String>) -> Self {
        Self::with(None, auth_resource, Vec::new())
    }

    fn with(path: Option<PathBuf>, auth_resource: Option<String>, assignments: Vec<Assignment>) -> Self {
        Self {
            path,
            auth_resource,
            next_end: next_end(&assignments),
            assignments,
        }
    }

    /// Reads the list from `path`; a missing file is an empty list. A file that does not parse, names another auth
    /// resource than `auth_resource`, or lists what `check` refuses is an error naming the problem.
    pub fn load(path: &Path, auth_resource: Option<&str>, roles: &RoleSet) -> Result<Self, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::with(
                    Some(path.to_path_buf()),
                    auth_resource.map(str::to_string),
                    Vec::new(),
                ));
            }
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        let file: RoleFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if Some(file.auth_resource.as_str()) != auth_resource {
            return Err(format!(
                "{} lists the accounts of the auth resource '{}', but [auth] resource is {}: another auth resource may \
                 give the same key to somebody else (change the name in the file after moving the accounts with their \
                 keys, or delete the file after emptying the accounts)",
                path.display(),
                file.auth_resource,
                auth_resource.map_or("not set".to_string(), |name| format!("'{name}'"))
            ));
        }
        check(&file.role, roles).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self::with(
            Some(path.to_path_buf()),
            auth_resource.map(str::to_string),
            file.role,
        ))
    }

    /// The auth resource whose accounts hold the roles; None when no auth resource names accounts.
    pub fn auth_resource(&self) -> Option<&str> {
        self.auth_resource.as_deref()
    }

    pub fn assignments(&self) -> &[Assignment] {
        &self.assignments
    }

    /// The roles `account` holds.
    pub fn of<'a>(&'a self, account: &'a str) -> impl Iterator<Item = &'a Assignment> {
        self.assignments.iter().filter(move |a| a.account == account)
    }

    /// Writes `next` to the file and then takes it as the list; on a write failure nothing changes. The caller checked
    /// it.
    pub fn replace(&mut self, next: Vec<Assignment>) -> std::io::Result<()> {
        self.write(&next)?;
        self.next_end = next_end(&next);
        self.assignments = next;
        Ok(())
    }

    /// Takes away the roles that end at or before `now` and writes the rest; they are taken away even when the write
    /// fails, since their ends stay in the file and apply again at the next start. Returns them, and the write's error.
    pub fn expire(&mut self, now: u64) -> (Vec<Assignment>, Option<std::io::Error>) {
        if self.next_end.is_none_or(|end| end > now) {
            return (Vec::new(), None);
        }
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.assignments)
            .into_iter()
            .partition(|a| ended(a, now));
        let error = self.write(&kept).err();
        self.next_end = next_end(&kept);
        self.assignments = kept;
        (gone, error)
    }

    // Writes the list through a temporary file, so a crash mid-write leaves the old file whole.
    fn write(&self, assignments: &[Assignment]) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let auth_resource = self
            .auth_resource
            .clone()
            .ok_or_else(|| std::io::Error::other("no auth resource names the accounts"))?;
        let text = toml::to_string(&RoleFile {
            auth_resource,
            role: assignments.to_vec(),
        })
        .map_err(std::io::Error::other)?;
        let tmp = path.with_extension("toml.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp)?;
        file.write_all(text.as_bytes())?;
        // On the disk before the name moves: an empty file after a power cut would read as no roles.
        file.sync_all()?;
        drop(file);
        replace(&tmp, path, GAME_LOOP_WAIT)
    }
}

fn ended(a: &Assignment, now: u64) -> bool {
    a.ends_at.is_some_and(|end| end <= now)
}

fn next_end(assignments: &[Assignment]) -> Option<u64> {
    assignments.iter().filter_map(|a| a.ends_at).min()
}

/// Checks a list of assignments against the roles: a defined role, a valid key and reason, no account twice under one
/// role and none with two roles with a rank, at most `MAX_ASSIGNMENTS`.
pub(super) fn check(assignments: &[Assignment], roles: &RoleSet) -> Result<(), String> {
    if assignments.len() > MAX_ASSIGNMENTS {
        return Err(format!("at most {MAX_ASSIGNMENTS} role assignments"));
    }
    let mut held = BTreeSet::new();
    let mut ranked = BTreeSet::new();
    for a in assignments {
        if !account_key_ok(&a.account) {
            return Err(format!("'{}' is not an account key", a.account.escape_debug()));
        }
        let Some(role) = roles.get(&a.role) else {
            return Err(format!(
                "account '{}' holds '{}', which [roles] does not define",
                a.account, a.role
            ));
        };
        if a.reason.len() > MAX_REASON || a.reason.chars().any(char::is_control) {
            return Err(format!(
                "the reason of '{}' for '{}' is not printable or longer than {MAX_REASON} bytes",
                a.role, a.account
            ));
        }
        if !held.insert((a.account.as_str(), a.role.as_str())) {
            return Err(format!("account '{}' holds '{}' twice", a.account, a.role));
        }
        if role.rank.is_some() && !ranked.insert(a.account.as_str()) {
            return Err(format!("account '{}' holds two roles with a rank", a.account));
        }
    }
    Ok(())
}
