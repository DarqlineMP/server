//! Server console built-ins: read-only `help`/`status`/`uptime`/`version` and a graceful `shutdown`. They need loop
//! context the facade deliberately lacks (port, uptime, `ResourceHost`, shutdown signal), so the server loop runs them,
//! not the ServerApi-only dispatcher (ADR 0026).

use std::time::Instant;

use crate::event_dispatch::CORE_CONSOLE_COMMANDS;
use crate::protocol::PROTOCOL_VERSION;
use crate::resource::ResourceHost;

/// Server crate version (from Cargo.toml), surfaced by `version`/`status`; independent of the wire revision.
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Diagnostic build id (`build.rs`: CI passes the commit, local builds say `dev`); never compared.
const BUILD_ID: &str = env!("DARQLINEMP_BUILD_ID");

/// The server-console command names — the routing set of the server loop and the `help` listing. `sver`
/// is a short alias for `version`.
pub const SERVER_COMMANDS: &[&str] = &["help", "status", "uptime", "version", "sver", "shutdown"];

/// Read-only server-loop context a status command reads (gathered by the server loop per invocation).
pub struct ServerInfo<'a> {
    pub name: &'a str,
    pub port: u16,
    pub client_files_port: u16,
    pub control_port: u16,
    pub start: Instant,
    pub player_count: usize,
    pub max_players: usize,
    pub resources: &'a ResourceHost,
}

/// Where a console line goes, by its first word.
#[derive(Debug, PartialEq, Eq)]
pub enum Plane {
    Perf,
    /// `resource ...`: the Lua lifecycle on the `ResourceHost`.
    Resource,
    /// A `SERVER_COMMANDS` built-in, through `handle`.
    Server,
    /// The operator dispatcher only; no resource sees the line.
    Operator,
    /// A resource console command when one holds the word, else the operator dispatcher's unknown-command reply.
    ResourceCommand,
}

/// Routes a console line: the core's words before any resource's console command.
pub fn plane(line: &str) -> Plane {
    match line.split_whitespace().next() {
        Some("perf") => Plane::Perf,
        Some("resource") => Plane::Resource,
        Some(c) if SERVER_COMMANDS.contains(&c) => Plane::Server,
        Some(c) if CORE_CONSOLE_COMMANDS.contains(&c) => Plane::Operator,
        Some(_) => Plane::ResourceCommand,
        None => Plane::Operator,
    }
}

/// The player command the core holds: `/rcon <line>` runs a console line in the player's name (ADR 0132 §The console
/// from the game).
pub const PLAYER_CONSOLE: &str = "rcon";

/// The console line of the player command `command` (typed without its slash) when it is `rcon <line>`, trimmed; None
/// for another command. The name matches without case, as command handlers match by default.
pub fn player_console_line(command: &str) -> Option<&str> {
    let command = command.trim_start();
    let end = command.find(char::is_whitespace).unwrap_or(command.len());
    command[..end]
        .eq_ignore_ascii_case(PLAYER_CONSOLE)
        .then(|| command[end..].trim())
}

/// A console line as the audit trail keeps it: whole, except for what follows `password` (after its verb) or `login`, in
/// any case. Only `password set` sets a secret, but another form may still carry one, typed wrong or by habit.
pub fn audit_command(line: &str) -> String {
    let mut words = line.split_whitespace();
    let Some(first) = words.next() else {
        return line.to_string();
    };
    if !first.eq_ignore_ascii_case("password") && !first.eq_ignore_ascii_case("login") {
        return line.to_string();
    }
    match (words.next(), words.next()) {
        (None, _) | (Some("set" | "clear"), None) => line.to_string(),
        (Some(verb @ ("set" | "clear")), Some(_)) => format!("{first} {verb} <redacted>"),
        (Some(_), _) => format!("{first} <redacted>"),
    }
}

/// A player command as the log keeps it: an in-game console line as the audit trail keeps it.
pub fn command_for_log(command: &str) -> String {
    match player_console_line(command) {
        Some(line) => format!("{PLAYER_CONSOLE} {}", audit_command(line)),
        None => command.to_string(),
    }
}

/// What a console line needs to run (ADR 0132 §Roles and rights).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    /// No right: `help`, a line no command answers, and `role add` and `role remove`, which the delegation check guards.
    Nothing,
    /// A right of the server or of a resource.
    Right(String),
    /// Every right (`"*"`): a resource's console command that names no right.
    Everything,
}

/// The right a line of the core needs, by its command and subcommand; None for a line a resource's console command may
/// answer. A subcommand the command does not know needs the lighter right of the command, for its usage answer.
pub fn core_need(line: &str) -> Option<Need> {
    let mut words = line.split_whitespace();
    let right = |r: &str| Some(Need::Right(r.to_string()));
    match (words.next()?, words.next()) {
        ("help", _) => Some(Need::Nothing),
        ("status" | "uptime" | "version" | "sver" | "perf", _) => right("info"),
        ("players", _) => right("players"),
        ("password", _) => right("password"),
        ("shutdown", _) => right("shutdown"),
        ("resource", Some("start" | "stop" | "reload" | "reload_models")) => right("resources_manage"),
        ("resource", _) => right("resources_view"),
        ("role", Some("list")) => right("roles_view"),
        ("role", _) => Some(Need::Nothing),
        _ => None,
    }
}

/// What a console command answers and what the caller must do after it: nothing, or stop the main loop with a reason.
pub enum ConsoleAction {
    Handled(String),
    Shutdown(String),
}

/// Handles one console line; `now` is passed in so uptime is deterministic in tests.
pub fn handle(line: &str, info: &ServerInfo, now: Instant) -> ConsoleAction {
    let mut parts = line.split_whitespace();
    match parts.next() {
        Some("help") => ConsoleAction::Handled(help_text()),
        Some("status") => ConsoleAction::Handled(status_text(info, now)),
        Some("uptime") => ConsoleAction::Handled(format!("uptime: {}", uptime_text(info.start, now))),
        Some("version" | "sver") => ConsoleAction::Handled(version_text()),
        Some("shutdown") => {
            // The remaining tokens are a free-form reason; a default stands in when omitted.
            let reason = parts.collect::<Vec<_>>().join(" ");
            let reason = if reason.is_empty() {
                "operator request".to_string()
            } else {
                reason
            };
            ConsoleAction::Shutdown(reason)
        }
        // Unreachable in practice: the server loop routes here only for `SERVER_COMMANDS`.
        _ => ConsoleAction::Handled(String::new()),
    }
}

/// `DarqlineMP server v<crate> (build <id>), protocol v<wire>` — the `version` reply and the startup log line.
pub fn version_text() -> String {
    format!("DarqlineMP server v{SERVER_VERSION} (build {BUILD_ID}), protocol v{PROTOCOL_VERSION}")
}

/// `<h>h <mm>m <ss>s` since `start` (whole seconds).
pub fn uptime_text(start: Instant, now: Instant) -> String {
    let secs = now.saturating_duration_since(start).as_secs();
    format!("{}h {:02}m {:02}s", secs / 3600, (secs % 3600) / 60, secs % 60)
}

/// The multi-line `status` reply: name, ports, players and slots, running resources, uptime, version.
pub fn status_text(info: &ServerInfo, now: Instant) -> String {
    let running = info.resources.running_resource_names();
    let mut text = String::from("DarqlineMP server status:");
    text.push_str(&format!("\n  name: {}", info.name));
    text.push_str(&format!(
        "\n  port: {} (UDP game), {} (TCP client files), {} (TCP control channel)",
        info.port, info.client_files_port, info.control_port
    ));
    text.push_str(&format!("\n  players: {}/{}", info.player_count, info.max_players));
    text.push_str(&format!(
        "\n  resources running: {} [{}]",
        running.len(),
        running.join(", ")
    ));
    text.push_str(&format!("\n  uptime: {}", uptime_text(info.start, now)));
    text.push_str(&format!(
        "\n  version: v{SERVER_VERSION} (build {BUILD_ID}, protocol v{PROTOCOL_VERSION})"
    ));
    text
}

/// The `help` listing: server, operator and resource console commands.
pub fn help_text() -> String {
    let operator = crate::operator::command_names().collect::<Vec<_>>().join(", ");
    let mut text = String::from("available console commands:");
    text.push_str("\n  server: help, status, uptime, version (sver), perf, shutdown [reason]");
    text.push_str(&format!("\n  operator: {operator}"));
    text.push_str("\n  resource: resource list | start <name> | stop <name> | reload <name> | reload_models <name>");
    text.push_str(&format!("\n  roles: {}", crate::operator::ROLE_USAGE));
    text
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn version_reports_crate_and_protocol() {
        let t = version_text();
        assert!(t.contains(env!("CARGO_PKG_VERSION")));
        assert!(t.contains(&format!("v{PROTOCOL_VERSION}")));
    }

    #[test]
    fn sver_is_an_alias_for_version() {
        let host = ResourceHost::new();
        let now = Instant::now();
        let info = ServerInfo {
            name: "Test",
            port: 7777,
            client_files_port: 7777,
            control_port: 7777,
            start: now,
            player_count: 0,
            max_players: 50,
            resources: &host,
        };
        // Both spellings are handled here (not routed to operator::dispatch as unknown).
        assert!(matches!(handle("version", &info, now), ConsoleAction::Handled(_)));
        assert!(matches!(handle("sver", &info, now), ConsoleAction::Handled(_)));
    }

    #[test]
    fn core_words_route_before_resource_commands() {
        assert_eq!(plane("players"), Plane::Operator);
        assert_eq!(plane("password set x"), Plane::Operator);
        assert_eq!(plane("help"), Plane::Server);
        assert_eq!(plane("resource list"), Plane::Resource);
        assert_eq!(plane("perf"), Plane::Perf);
        assert_eq!(plane("ban 1 10"), Plane::ResourceCommand);
        assert_eq!(plane("   "), Plane::Operator);
    }

    #[test]
    fn console_planes_answer_exactly_the_core_words() {
        let mut planes: Vec<&str> = vec!["resource", "perf"];
        planes.extend(SERVER_COMMANDS);
        planes.extend(crate::operator::command_names());
        planes.sort_unstable();
        let mut core = CORE_CONSOLE_COMMANDS.to_vec();
        core.sort_unstable();
        assert_eq!(planes, core);
    }

    #[test]
    fn the_audit_trail_keeps_a_line_whole_but_never_a_password() {
        assert_eq!(audit_command("ban 5 10 bad manners"), "ban 5 10 bad manners");
        assert_eq!(
            audit_command("password set hunter2 and more"),
            "password set <redacted>"
        );
        assert_eq!(audit_command("password clear"), "password clear");
        assert_eq!(audit_command("players"), "players");
        assert_eq!(audit_command("PASSWORD set hunter2"), "PASSWORD set <redacted>");
        assert_eq!(audit_command("password hunter2"), "password <redacted>");
        assert_eq!(audit_command("login hunter2"), "login <redacted>");
        assert_eq!(audit_command("Login"), "Login");
        assert_eq!(audit_command("loginx hunter2"), "loginx hunter2");
    }

    #[test]
    fn rcon_takes_the_rest_of_the_command_as_a_console_line() {
        assert_eq!(player_console_line("rcon ban 5 10"), Some("ban 5 10"));
        assert_eq!(player_console_line("RCon   players  "), Some("players"));
        assert_eq!(player_console_line("rcon"), Some(""));
        assert_eq!(player_console_line("rconx players"), None);
        assert_eq!(player_console_line("say rcon"), None);
        assert_eq!(
            command_for_log("rcon password set hunter2"),
            "rcon password set <redacted>"
        );
        assert_eq!(
            command_for_log("password set hunter2"),
            "password set hunter2",
            "not a console line"
        );
    }

    #[test]
    fn uptime_formats_h_m_s() {
        let start = Instant::now();
        let now = start + Duration::from_secs(3661); // 1h 1m 1s
        assert_eq!(uptime_text(start, now), "1h 01m 01s");
        assert_eq!(uptime_text(start, start), "0h 00m 00s");
    }

    #[test]
    fn status_lists_name_port_slots_and_no_resources_on_empty_host() {
        let host = ResourceHost::new();
        let start = Instant::now();
        let info = ServerInfo {
            name: "Test",
            port: 7777,
            client_files_port: 7777,
            control_port: 7777,
            start,
            player_count: 3,
            max_players: 50,
            resources: &host,
        };
        let t = status_text(&info, start + Duration::from_secs(5));
        assert!(t.contains("name: Test"));
        assert!(t.contains("port: 7777 (UDP game), 7777 (TCP client files), 7777 (TCP control channel)"));
        assert!(t.contains("players: 3/50"));
        assert!(t.contains("resources running: 0 []"));
        assert!(t.contains("uptime: 0h 00m 05s"));
    }

    #[test]
    fn help_lists_the_operator_players_builtin() {
        let t = help_text();
        assert!(t.contains("server:"));
        assert!(t.contains("resource:"));
        assert!(t.contains("players"));
    }

    #[test]
    fn shutdown_defaults_reason_when_omitted() {
        let host = ResourceHost::new();
        let now = Instant::now();
        let info = ServerInfo {
            name: "Test",
            port: 7777,
            client_files_port: 7777,
            control_port: 7777,
            start: now,
            player_count: 0,
            max_players: 50,
            resources: &host,
        };
        match handle("shutdown", &info, now) {
            ConsoleAction::Shutdown(reason) => assert_eq!(reason, "operator request"),
            _ => panic!("expected shutdown"),
        }
    }

    #[test]
    fn shutdown_keeps_the_given_reason() {
        let host = ResourceHost::new();
        let now = Instant::now();
        let info = ServerInfo {
            name: "Test",
            port: 7777,
            client_files_port: 7777,
            control_port: 7777,
            start: now,
            player_count: 0,
            max_players: 50,
            resources: &host,
        };
        match handle("shutdown  restarting for update", &info, now) {
            ConsoleAction::Shutdown(reason) => assert_eq!(reason, "restarting for update"),
            _ => panic!("expected shutdown"),
        }
    }
}
