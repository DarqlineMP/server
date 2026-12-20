//! Operator control plane (ADR 0026): a typed, adapter-agnostic dispatcher over `ServerApi` that parses one command line
//! and returns a typed reply plus the `Send`s produced, with no socket I/O. The server loop is the only adapter: it
//! feeds the stdin console and the remote console alike.
//!
//! Handlers see ONLY `ServerApi`, so this is not a second mutation path (ADR 0009). `resource ...` is separate (it mutates
//! the `ResourceHost`). The Rust operator holds read-only built-ins (`players`), the server's own config set at run time
//! (`password`) and the roles of accounts (`role`, ADR 0132); gameplay/world/admin mutations belong to resources. Each
//! handler gets the issuer of the line: the router checked the line's right, and a handler reads finer rights from it.

use crate::sdk::{Issuer, RoleChange, RoleTarget, ServerApi};
use crate::session::Send;

mod args;
#[cfg(test)]
mod tests;

pub use args::Args;

/// Reply status; the stdin adapter maps it to a log level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatorStatus {
    /// The command ran and did what it says.
    Success,
    /// No built-in command by that name (produced by the dispatcher, not a handler).
    Unknown,
    /// The arguments are not what the command takes; nothing changed.
    Usage,
    /// The server refused the value; nothing changed.
    Failed,
}

/// A single command's textual reply plus its typed status.
#[derive(Debug, Clone)]
pub struct OperatorReply {
    pub status: OperatorStatus,
    pub text: String,
}

/// Reply plus the produced `Send`s (none on the read-only surface; the seam for mutating commands). The adapter delivers
/// them.
pub struct OperatorOutcome {
    pub reply: OperatorReply,
    pub sends: Vec<Send>,
}

impl OperatorOutcome {
    /// Read-only / no-wire success (`players`).
    fn report(text: impl Into<String>) -> Self {
        Self {
            reply: OperatorReply {
                status: OperatorStatus::Success,
                text: text.into(),
            },
            sends: Vec::new(),
        }
    }

    fn unknown(text: impl Into<String>) -> Self {
        Self::status(OperatorStatus::Unknown, text)
    }

    fn status(status: OperatorStatus, text: impl Into<String>) -> Self {
        Self {
            reply: OperatorReply {
                status,
                text: text.into(),
            },
            sends: Vec::new(),
        }
    }
}

/// One built-in command: name and handler (argument cursor, `ServerApi` and the line's issuer).
struct BuiltinCommand {
    name: &'static str,
    handler: fn(&mut Args, &mut ServerApi, &Issuer) -> OperatorOutcome,
}

/// Built-in operator commands. `resource ...` lives in the server loop because it mutates the `ResourceHost`.
const COMMANDS: &[BuiltinCommand] = &[
    BuiltinCommand {
        name: "players",
        handler: cmd_players,
    },
    BuiltinCommand {
        name: "password",
        handler: cmd_password,
    },
    BuiltinCommand {
        name: "role",
        handler: cmd_role,
    },
];

/// The usage of `role`, for its answers and the console `help`.
pub const ROLE_USAGE: &str = "role list [<id> | account:<key>] | role add <id> | account:<key> <role> <minutes, 0 for good> \
                              [reason] | role remove <id> | account:<key> <role> [reason]";

/// The built-in operator command names, for the console `help` listing.
pub fn command_names() -> impl Iterator<Item = &'static str> {
    COMMANDS.iter().map(|c| c.name)
}

/// Parses and dispatches a line of `issuer`; `None` for a blank one. Synchronous and socket-free: the caller's `ServerApi`
/// borrow ends before any `.await`.
pub fn dispatch(line: &str, api: &mut ServerApi, issuer: &Issuer) -> Option<OperatorOutcome> {
    let mut args = Args::new(line);
    let name = args.next_str()?; // blank line -> no-op
    let outcome = match COMMANDS.iter().find(|c| c.name == name) {
        Some(c) => (c.handler)(&mut args, api, issuer),
        None => OperatorOutcome::unknown(format!("unknown command: {name}")),
    };
    Some(outcome)
}

/// Decodes a null-terminated fixed byte field (the player name) to a `String`.
fn field_str(f: &[u8]) -> String {
    let end = f.iter().position(|&b| b == 0).unwrap_or(f.len());
    String::from_utf8_lossy(&f[..end]).into_owned()
}

// --- built-in handlers -------------------------------------------------------------------------

// `password set <text>` (the rest of the line, its spaces kept) and `password clear`: the server password, as the config's
// `password`. The reply never repeats the password: the console may be logged.
fn cmd_password(args: &mut Args, api: &mut ServerApi, _issuer: &Issuer) -> OperatorOutcome {
    const USAGE: &str = "usage: password set <text> | password clear";
    let (value, done) = match args.next_str() {
        Some("set") => match args.rest() {
            "" => return OperatorOutcome::status(OperatorStatus::Usage, USAGE),
            text => (Some(text), "password set: new connections must prove it"),
        },
        Some("clear") if args.next_str().is_none() => (None, "password cleared: anyone may join"),
        _ => return OperatorOutcome::status(OperatorStatus::Usage, USAGE),
    };
    match api.set_server_password(value) {
        Ok(()) => OperatorOutcome::report(done),
        Err(e) => OperatorOutcome::status(OperatorStatus::Failed, format!("password: {e}")),
    }
}

// A read-only list of connected players with their accounts and roles; their addresses only for an issuer with
// `players_ip`. Pure facade read — no wire.
fn cmd_players(_args: &mut Args, api: &mut ServerApi, issuer: &Issuer) -> OperatorOutcome {
    let addresses = api.issuer_authority(issuer).is_ok_and(|a| a.has_right("players_ip"));
    let players = api.players();
    let pending = api.pending_players();
    if players.is_empty() && pending.is_empty() {
        return OperatorOutcome::report("no players connected");
    }
    let mut text = if pending.is_empty() {
        format!("{} player(s):", players.len())
    } else {
        format!("{} player(s), {} waiting for login:", players.len(), pending.len())
    };
    for p in &players {
        let account = api.player_account(p.id).ok().flatten();
        let roles = api.player_roles(p.id).unwrap_or_default();
        text.push_str(&format!(
            "\n  id={} name={} account={} roles={} skin={} alive={} spawned={}",
            p.id.0,
            field_str(&p.name),
            account.as_deref().unwrap_or("-"),
            if roles.is_empty() {
                "-".to_string()
            } else {
                roles.join(",")
            },
            p.skin,
            p.alive,
            p.spawned
        ));
        if addresses && let Some(ip) = api.player_ip(p.id) {
            text.push_str(&format!(" ip={ip}"));
        }
    }
    // Slots held by connections the auth resource has not let in yet (ADR 0052).
    for (id, p) in &pending {
        text.push_str(&format!("\n  id={} name={} pre-auth", id.0, p.name));
        if addresses {
            text.push_str(&format!(" ip={}", p.ip));
        }
    }
    OperatorOutcome::report(text)
}

// `role list [<target>]`, `role add <target> <role> <minutes> [reason]` and `role remove <target> <role> [reason]`: the
// roles of accounts, changed through the facade's one delegation check in the name of the line's issuer (ADR 0132).
fn cmd_role(args: &mut Args, api: &mut ServerApi, issuer: &Issuer) -> OperatorOutcome {
    let usage = || OperatorOutcome::status(OperatorStatus::Usage, format!("usage: {ROLE_USAGE}"));
    match args.next_str() {
        Some("list") => match args.next_str() {
            None => OperatorOutcome::report(role_list(api)),
            Some(target) => match (target_of(target), args.next_str()) {
                (Some(target), None) => role_list_of(api, &target),
                _ => usage(),
            },
        },
        Some(verb @ ("add" | "remove")) => {
            let (Some(target), Some(role)) = (args.next_str().and_then(target_of), args.next_str()) else {
                return usage();
            };
            let change = if verb == "add" {
                match args.next_str().and_then(|m| m.parse::<u64>().ok()) {
                    Some(0) => RoleChange::Add { seconds: None },
                    Some(minutes) => RoleChange::Add {
                        seconds: Some(minutes.saturating_mul(60)),
                    },
                    None => return usage(),
                }
            } else {
                RoleChange::Remove
            };
            let reason = args.rest().trim();
            match api.change_role(issuer, &target, role, change, reason) {
                Ok(()) => {
                    let done = match change {
                        RoleChange::Add { seconds: None } => format!("role add: {role} given for good"),
                        RoleChange::Add { seconds: Some(s) } => {
                            format!("role add: {role} given for {} min", s / 60)
                        }
                        RoleChange::Remove => format!("role remove: {role} taken away"),
                    };
                    OperatorOutcome::report(done)
                }
                Err(e) => OperatorOutcome::status(OperatorStatus::Failed, format!("role {verb}: {e}")),
            }
        }
        _ => usage(),
    }
}

// A role target: a connected player's id, or `account:<key>`.
fn target_of(text: &str) -> Option<RoleTarget> {
    match text.strip_prefix("account:") {
        Some(key) => Some(RoleTarget::Account(key.to_string())),
        None => text
            .parse::<u32>()
            .ok()
            .map(|id| RoleTarget::Player(crate::sdk::PlayerId(id))),
    }
}

// The roles of the configuration and who holds each.
fn role_list(api: &ServerApi) -> String {
    let roles = api.role_definitions();
    if roles.is_empty() {
        return "no roles defined: [roles] in server.toml defines them".to_string();
    }
    let assignments = api.role_assignments(None);
    let now = api.unix_now();
    let mut text = format!("{} role(s):", roles.len());
    for role in &roles {
        let list = |set: &std::collections::BTreeSet<String>| {
            if set.is_empty() {
                "-".to_string()
            } else {
                set.iter().cloned().collect::<Vec<_>>().join(",")
            }
        };
        text.push_str(&format!(
            "\n  {} rank={} confirm={} rights={} grants={}",
            role.name,
            role.rank.map_or("-".to_string(), |r| r.to_string()),
            role.confirm,
            list(&role.rights),
            list(&role.grants)
        ));
        for a in assignments.iter().filter(|a| a.role == role.name) {
            text.push_str(&format!("\n    account={} {}", a.account, assignment_text(a, now)));
        }
    }
    text
}

// The roles of one account.
fn role_list_of(api: &ServerApi, target: &RoleTarget) -> OperatorOutcome {
    let account = match target {
        RoleTarget::Account(key) => Some(key.clone()),
        RoleTarget::Player(id) => match api.player_account(*id) {
            Ok(account) => account,
            Err(e) => return OperatorOutcome::status(OperatorStatus::Failed, format!("role list: {e}")),
        },
    };
    let Some(account) = account else {
        return OperatorOutcome::report("a guest holds no role");
    };
    let held = api.role_assignments(Some(&account));
    if held.is_empty() {
        return OperatorOutcome::report(format!("account {account} holds no role"));
    }
    let now = api.unix_now();
    let mut text = format!("account {account}:");
    for a in &held {
        text.push_str(&format!("\n  {} {}", a.role, assignment_text(a, now)));
    }
    OperatorOutcome::report(text)
}

fn assignment_text(a: &crate::roles::Assignment, now: u64) -> String {
    let end = match a.ends_at {
        None => "for good".to_string(),
        Some(until) => format!("{} min left", until.saturating_sub(now).div_ceil(60)),
    };
    let mut text = format!("{end} by={}", a.given_by);
    if !a.reason.is_empty() {
        text.push_str(&format!(" reason={:?}", a.reason));
    }
    text
}
