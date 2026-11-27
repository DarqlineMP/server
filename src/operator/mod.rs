//! Operator control plane (ADR 0026): a typed, adapter-agnostic dispatcher over `ServerApi` that parses one command line
//! and returns a typed reply plus the `Send`s produced, with no socket I/O. The server loop is the only adapter: it
//! feeds the stdin console and the remote console alike.
//!
//! Handlers see ONLY `ServerApi`, so this is not a second mutation path (ADR 0009). `resource ...` is separate (it mutates
//! the `ResourceHost`). The Rust operator holds read-only built-ins (`players`) and the server's own config set at run time
//! (`password`); gameplay/world/admin mutations belong to resources.

use crate::sdk::ServerApi;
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

/// One built-in command: name and handler (argument cursor + `ServerApi`). A resource-owned registry would be a second
/// lookup stage, not a rewrite.
struct BuiltinCommand {
    name: &'static str,
    handler: fn(&mut Args, &mut ServerApi) -> OperatorOutcome,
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
];

/// The built-in operator command names, for the console `help` listing.
pub fn command_names() -> impl Iterator<Item = &'static str> {
    COMMANDS.iter().map(|c| c.name)
}

/// Parses and dispatches a line; `None` for a blank one. Synchronous and socket-free: the caller's `ServerApi` borrow
/// ends before any `.await`.
pub fn dispatch(line: &str, api: &mut ServerApi) -> Option<OperatorOutcome> {
    let mut args = Args::new(line);
    let name = args.next_str()?; // blank line -> no-op
    let outcome = match COMMANDS.iter().find(|c| c.name == name) {
        Some(c) => (c.handler)(&mut args, api),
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
fn cmd_password(args: &mut Args, api: &mut ServerApi) -> OperatorOutcome {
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

// A read-only list of connected players: the canonical operator/admin built-in. Pure
// facade read — no wire.
fn cmd_players(_args: &mut Args, api: &mut ServerApi) -> OperatorOutcome {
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
        text.push_str(&format!(
            "\n  id={} name={} skin={} alive={} spawned={}",
            p.id.0,
            field_str(&p.name),
            p.skin,
            p.alive,
            p.spawned
        ));
    }
    // Slots held by connections the auth resource has not let in yet (ADR 0052).
    for (id, p) in &pending {
        text.push_str(&format!("\n  id={} name={} pre-auth ip={}", id.0, p.name, p.ip));
    }
    OperatorOutcome::report(text)
}
