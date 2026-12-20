//! Player roles and rights (ADR 0132): the roles the operator defines, who holds which of them (`store`), and the
//! authority a person acts with. The facade answers every rights check from here; the console router and the Lua
//! bindings only name the right.

mod store;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

pub use store::{Assignment, ROLE_FILE, RoleStore};

use crate::protocol::resource_name_str_ok;

/// Roles the configuration may define.
pub const MAX_ROLES: usize = 128;
/// Rights one role may list of its own.
pub const MAX_ROLE_RIGHTS: usize = 1024;
/// Roles one role may include, and roles it may grant.
pub const MAX_ROLE_LINKS: usize = 128;
/// Rights one resource may declare.
pub const MAX_RESOURCE_RIGHTS: usize = 256;
/// Role assignments the server keeps.
pub const MAX_ASSIGNMENTS: usize = 10_000;
/// The longest reason of a role change or an audit entry, in bytes.
pub const MAX_REASON: usize = 256;
/// The longest data of a resource's audit entry, in bytes of JSON.
pub const MAX_AUDIT_DATA: usize = 4096;
/// The highest rank of a role.
pub const MAX_RANK: u8 = 100;
/// The longest account key, in bytes.
pub const MAX_ACCOUNT_KEY: usize = 64;
/// How long after its request an issuer still acts.
pub const ISSUER_LIFETIME: Duration = Duration::from_secs(60);
/// The longest role name, and the longest name of a resource's own right, in bytes.
const MAX_NAME: usize = 32;

/// The server's own rights (ADR 0132 §Roles and rights).
pub const SERVER_RIGHTS: [&str; 8] = [
    "info",
    "players",
    "players_ip",
    "password",
    "shutdown",
    "resources_view",
    "resources_manage",
    "roles_view",
];

/// Whether `name` names a role: `[a-z0-9_-]`, 1..32 bytes.
pub fn role_name_ok(name: &str) -> bool {
    (1..=MAX_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Whether `name` names a right a resource declares: `[a-z0-9_]`, 1..32 bytes.
pub fn right_name_ok(name: &str) -> bool {
    (1..=MAX_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Whether `key` is an account key: 1..64 printable ASCII characters without spaces.
pub fn account_key_ok(key: &str) -> bool {
    (1..=MAX_ACCOUNT_KEY).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
}

/// A right as a role, a check or a console command names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Right<'a> {
    /// One of `SERVER_RIGHTS`.
    Server(&'a str),
    /// `"<resource>:<right>"`, a right the resource declares in `resource.toml`.
    Resource { resource: &'a str, right: &'a str },
}

/// Reads a right name: a right of the server or `"<resource>:<right>"`. `"*"` is no right; a role lists it apart.
pub fn parse_right(text: &str) -> Result<Right<'_>, String> {
    match text.split_once(':') {
        Some((resource, right)) => {
            if !resource_name_str_ok(resource) {
                return Err(format!(
                    "'{text}': the resource of a right is named [a-z0-9_-], 1..31 bytes"
                ));
            }
            if !right_name_ok(right) {
                return Err(format!("'{text}': a resource's right is named [a-z0-9_], 1..32 bytes"));
            }
            Ok(Right::Resource { resource, right })
        }
        None if SERVER_RIGHTS.contains(&text) => Ok(Right::Server(text)),
        None => Err(format!(
            "'{text}' is not a right of the server ({}) or \"<resource>:<right>\"",
            SERVER_RIGHTS.join(", ")
        )),
    }
}

/// A role as the configuration defines it, before `includes` is resolved.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleDef {
    pub name: String,
    pub rank: Option<i64>,
    pub rights: Vec<String>,
    pub includes: Vec<String>,
    pub grants: Vec<String>,
    pub confirm: bool,
}

/// One role, with what `includes` adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    pub name: String,
    /// The staff level, 1..=100; None for a role that only adds rights.
    pub rank: Option<u8>,
    /// Its rights, `"*"` for every right.
    pub rights: BTreeSet<String>,
    /// The roles it may hand out and take away, `"*"` for every role.
    pub grants: BTreeSet<String>,
    /// It acts only in a session the auth resource confirmed.
    pub confirm: bool,
}

/// The roles of the configuration, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleSet {
    roles: BTreeMap<String, Role>,
}

impl RoleSet {
    /// Checks the definitions and resolves `includes`: every name, rank and right is valid, every role named exists, no
    /// definition includes itself through others, and only a role of a higher rank includes a role with a rank.
    pub fn resolve(defs: Vec<RoleDef>) -> Result<RoleSet, String> {
        if defs.len() > MAX_ROLES {
            return Err(format!("at most {MAX_ROLES} roles"));
        }
        let mut by_name: BTreeMap<&str, &RoleDef> = BTreeMap::new();
        for def in &defs {
            if !role_name_ok(&def.name) {
                return Err(format!("'{}': a role is named [a-z0-9_-], 1..32 bytes", def.name));
            }
            by_name.insert(&def.name, def);
        }
        for def in &defs {
            check_def(def, &by_name)?;
        }
        let mut roles = BTreeMap::new();
        for def in &defs {
            let mut rights = BTreeSet::new();
            let mut grants = BTreeSet::new();
            let mut confirm = false;
            let mut seen = BTreeSet::new();
            collect(def, &by_name, &mut seen, &mut vec![def.name.as_str()], &mut |d| {
                rights.extend(d.rights.iter().cloned());
                grants.extend(d.grants.iter().cloned());
                confirm |= d.confirm;
            })?;
            roles.insert(
                def.name.clone(),
                Role {
                    name: def.name.clone(),
                    rank: def.rank.map(|r| r as u8),
                    rights,
                    grants,
                    confirm,
                },
            );
        }
        Ok(RoleSet { roles })
    }

    pub fn get(&self, name: &str) -> Option<&Role> {
        self.roles.get(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Role> {
        self.roles.values()
    }

    pub fn is_empty(&self) -> bool {
        self.roles.is_empty()
    }

    /// The rank of the role with a rank among `roles`, 0 without one.
    pub fn rank<'a>(&self, roles: impl IntoIterator<Item = &'a str>) -> u8 {
        roles
            .into_iter()
            .filter_map(|r| self.get(r).and_then(|r| r.rank))
            .max()
            .unwrap_or(0)
    }

    /// The authority of a person whose acting roles are `roles`.
    pub fn authority<'a>(&self, roles: impl IntoIterator<Item = &'a str>) -> Authority {
        let mut authority = Authority::default();
        for role in roles.into_iter().filter_map(|r| self.get(r)) {
            authority.rights.extend(role.rights.iter().cloned());
            authority.grants.extend(role.grants.iter().cloned());
            authority.rank = authority.rank.max(role.rank.unwrap_or(0));
        }
        authority
    }

    /// Every right of resource `resource` that a role lists, in order.
    pub fn resource_rights(&self, resource: &str) -> BTreeSet<&str> {
        self.iter()
            .flat_map(|r| r.rights.iter())
            .filter_map(|r| match parse_right(r) {
                Ok(Right::Resource { resource: res, right }) if res == resource => Some(right),
                _ => None,
            })
            .collect()
    }
}

// The checks of one definition that need the other definitions only by name.
fn check_def(def: &RoleDef, by_name: &BTreeMap<&str, &RoleDef>) -> Result<(), String> {
    let name = &def.name;
    if let Some(rank) = def.rank
        && !(1..=i64::from(MAX_RANK)).contains(&rank)
    {
        return Err(format!("'{name}': rank is 1..{MAX_RANK}"));
    }
    if def.rights.len() > MAX_ROLE_RIGHTS {
        return Err(format!("'{name}': at most {MAX_ROLE_RIGHTS} rights"));
    }
    for right in &def.rights {
        if right != "*" {
            parse_right(right).map_err(|e| format!("'{name}': rights: {e}"))?;
        }
    }
    for (list, names) in [("includes", &def.includes), ("grants", &def.grants)] {
        if names.len() > MAX_ROLE_LINKS {
            return Err(format!("'{name}': at most {MAX_ROLE_LINKS} roles in {list}"));
        }
        for (i, other) in names.iter().enumerate() {
            if names[..i].contains(other) {
                return Err(format!("'{name}': {list} lists '{other}' twice"));
            }
            if list == "grants" && other == "*" {
                continue;
            }
            if !by_name.contains_key(other.as_str()) {
                return Err(format!(
                    "'{name}': {list} names '{other}', which [roles] does not define"
                ));
            }
        }
    }
    for included in &def.includes {
        if let Some(rank) = by_name[included.as_str()].rank
            && def.rank.is_none_or(|own| own <= rank)
        {
            return Err(format!(
                "'{name}': only a role of a rank higher than {rank} may include '{included}'"
            ));
        }
    }
    Ok(())
}

// Calls `f` with `def` and every role it includes, each once; `path` holds the chain from the role being resolved, so a
// definition that leads back into it is a cycle.
fn collect<'a>(
    def: &'a RoleDef,
    by_name: &BTreeMap<&'a str, &'a RoleDef>,
    seen: &mut BTreeSet<&'a str>,
    path: &mut Vec<&'a str>,
    f: &mut impl FnMut(&RoleDef),
) -> Result<(), String> {
    if !seen.insert(&def.name) {
        return Ok(());
    }
    f(def);
    for included in &def.includes {
        if path.contains(&included.as_str()) {
            return Err(format!(
                "'{}': includes form a cycle: {} -> {included}",
                path[0],
                path.join(" -> ")
            ));
        }
        path.push(included);
        collect(by_name[included.as_str()], by_name, seen, path, f)?;
        path.pop();
    }
    Ok(())
}

/// The role definitions and who holds them: the state the facade answers every rights check from.
#[derive(Debug, Default)]
pub struct RoleBook {
    pub set: RoleSet,
    pub store: RoleStore,
}

/// What a person acts with: rights, grants and rank. The local console holds every right and role and outranks
/// everybody.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Authority {
    rights: BTreeSet<String>,
    grants: BTreeSet<String>,
    rank: u8,
    console: bool,
}

impl Authority {
    /// The local console's.
    pub fn console() -> Authority {
        Authority {
            console: true,
            ..Authority::default()
        }
    }

    /// Whether the person holds `right`, a valid right name.
    pub fn has_right(&self, right: &str) -> bool {
        self.console || self.rights.contains("*") || self.rights.contains(right)
    }

    /// Whether the person holds every right (`"*"`): what a resource's console command without a right needs.
    pub fn has_every_right(&self) -> bool {
        self.console || self.rights.contains("*")
    }

    /// Whether the person may hand out and take away `role`.
    pub fn grants(&self, role: &str) -> bool {
        self.console || self.grants.contains("*") || self.grants.contains(role)
    }

    /// Whether the person outranks an account of rank `rank`.
    pub fn outranks(&self, rank: u8) -> bool {
        self.console || self.rank > rank
    }

    /// The rank the person acts with; the local console has none of its own.
    pub fn rank(&self) -> u8 {
        self.rank
    }
}

/// Why a role change, a read of roles or an audit entry was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleError {
    /// No auth resource names accounts on this server.
    NoAuthResource,
    UnknownRole(String),
    InvalidAccount,
    PlayerNotFound(u32),
    /// The player has no account.
    Guest(u32),
    InvalidReason,
    /// The person changes roles of their own account.
    OwnRoles,
    /// The role is not in the issuer's grants.
    NotGranted(String),
    /// The issuer does not outrank the target account.
    NotOutranked,
    /// The issuer's rank is not above the rank of this role.
    RankTooLow(String),
    NotHeld(String),
    TooManyAssignments,
    /// The issuer's request is over.
    IssuerExpired,
    /// `roles.toml` could not be written: nothing changed.
    Write(String),
    /// An audit entry's action is not named `[a-z0-9_]`, 1..32 bytes.
    InvalidAction(String),
    /// An audit entry's data is over `MAX_AUDIT_DATA` bytes of JSON.
    DataTooLarge,
}

impl fmt::Display for RoleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RoleError::NoAuthResource => write!(f, "no auth resource names accounts on this server"),
            RoleError::UnknownRole(role) => write!(f, "[roles] does not define '{role}'"),
            RoleError::InvalidAccount => write!(
                f,
                "an account key is 1..{MAX_ACCOUNT_KEY} printable ASCII characters without spaces"
            ),
            RoleError::PlayerNotFound(id) => write!(f, "no player with id {id}"),
            RoleError::Guest(id) => write!(f, "player {id} is a guest and holds no role"),
            RoleError::InvalidReason => write!(f, "a reason is printable text of up to {MAX_REASON} bytes"),
            RoleError::OwnRoles => write!(f, "nobody changes their own roles"),
            RoleError::NotGranted(role) => write!(f, "'{role}' is not among the roles you may hand out"),
            RoleError::NotOutranked => write!(f, "you do not outrank the account"),
            RoleError::RankTooLow(role) => write!(f, "only a higher rank than that of '{role}' changes it"),
            RoleError::NotHeld(role) => write!(f, "the account does not hold '{role}'"),
            RoleError::TooManyAssignments => write!(f, "the server keeps at most {MAX_ASSIGNMENTS} role assignments"),
            RoleError::IssuerExpired => write!(f, "the issuer's request is over"),
            RoleError::Write(e) => write!(f, "the role list could not be written, nothing changed: {e}"),
            RoleError::InvalidAction(action) => {
                write!(f, "'{action}': an audit action is named [a-z0-9_], 1..{MAX_NAME} bytes")
            }
            RoleError::DataTooLarge => write!(f, "an audit entry's data is over {MAX_AUDIT_DATA} bytes of JSON"),
        }
    }
}

impl std::error::Error for RoleError {}
