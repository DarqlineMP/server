//! Console lines in the loop: the local console's from stdin and the remote one's from the control channel run the same
//! way (`run_console_line`); a remote line also leaves an audit line.

use std::time::Instant;

use dlmp_control::wire::{OperatorOutcome, OperatorReply as WireReply};
use tracing::{info, warn};

use crate::control::{OperatorCall, Output as ControlOutput};
use crate::event_dispatch;
use crate::operator::{self, OperatorStatus};
use crate::perf::StepKind;

use super::ServerLoop;

/// A console line's answer, for whoever sent the line: the local console logs it, the remote one gets it as its reply.
pub(super) struct ConsoleAnswer {
    pub(super) status: OperatorStatus,
    pub(super) text: String,
    /// The text is in the log already, written by the command itself (a resource's `print`).
    logged: bool,
    /// The line asks the server to stop, for this reason.
    pub(super) shutdown: Option<String>,
    pub(super) kind: StepKind,
}

impl ConsoleAnswer {
    fn new(status: OperatorStatus, text: impl Into<String>) -> ConsoleAnswer {
        ConsoleAnswer {
            status,
            text: text.into(),
            logged: false,
            shutdown: None,
            kind: StepKind::Console,
        }
    }
}

/// One line of the remote console's audit trail: who asked for what, and how it ended. Never the text of a password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Audit {
    pub(super) operator: String,
    pub(super) ip: std::net::IpAddr,
    pub(super) command: String,
    /// The console's outcome, or `None` for a line the operator's list of commands does not allow.
    pub(super) outcome: Option<OperatorStatus>,
}

impl Audit {
    pub(super) fn log(&self) {
        // The address is not a `from` field: the peer log limit drops warnings by that one, and an audit line is never
        // dropped. The command is quoted and escaped, so nothing in it reads as another field or another line.
        let (operator, address, command) = (&self.operator, self.ip, &self.command);
        match self.outcome {
            Some(outcome) => info!(%operator, %address, ?command, ?outcome, "[AUDIT] remote console"),
            None => warn!(%operator, %address, ?command, outcome = %"Forbidden", "[AUDIT] remote console"),
        }
    }
}

/// What a remote console line left behind.
#[derive(Default)]
pub(super) struct Remote {
    pub(super) audit: Option<Audit>,
    /// The line asked the server to stop, for this reason.
    pub(super) shutdown: Option<String>,
}

// The local console's answer goes to the log: success as info, every other status as a warning.
pub(super) fn log_answer(answer: &ConsoleAnswer) {
    if answer.logged {
        return;
    }
    for line in answer.text.lines() {
        match answer.status {
            OperatorStatus::Success => info!("{line}"),
            OperatorStatus::Unknown | OperatorStatus::Usage | OperatorStatus::Failed => warn!("{line}"),
        }
    }
}

/// A console line as the audit trail keeps it: whole, except that the text of `password set` is left out.
pub(super) fn audit_command(line: &str) -> String {
    let mut words = line.split_whitespace();
    match (words.next(), words.next(), words.next()) {
        (Some("password"), Some(verb), Some(_)) => format!("password {verb} <redacted>"),
        _ => line.to_string(),
    }
}

// The folder `name` directly under the resources root; None for a path that leads anywhere else (a separator, `..`, a
// drive or a root), which a console line, local or remote, must not reach.
pub(super) fn installed_dir(root: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    let mut parts = std::path::Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(std::path::Component::Normal(_)), None) => Some(root.join(name)),
        _ => None,
    }
}

impl ServerLoop {
    // Runs one console line on its plane (`console::plane`): core words never reach a resource; a `password` line
    // carries the password. None for a blank line. Both the local console and the remote one come through here.
    pub(super) fn run_console_line(&mut self, line: &str) -> Option<ConsoleAnswer> {
        line.split_whitespace().next()?;
        let answer = match crate::console::plane(line) {
            crate::console::Plane::Perf => ConsoleAnswer::new(OperatorStatus::Success, self.perf_report().join("\n")),
            crate::console::Plane::Resource => {
                let (status, text) = self.resource_command(line);
                let lifecycle = matches!(line.split_whitespace().nth(1), Some("start" | "stop" | "reload"));
                ConsoleAnswer {
                    kind: if lifecycle {
                        StepKind::Resource
                    } else {
                        StepKind::Console
                    },
                    ..ConsoleAnswer::new(status, text)
                }
            }
            crate::console::Plane::Server => {
                let info = crate::console::ServerInfo {
                    name: &self.config.name,
                    port: self.config.game_port,
                    client_files_port: self.config.client_files_port(),
                    control_port: self.config.control_port(),
                    start: self.start,
                    player_count: self.session.api().players().len(),
                    max_players: self.session.max_players(),
                    resources: &self.resources,
                };
                match crate::console::handle(line, &info, Instant::now()) {
                    crate::console::ConsoleAction::Handled(text) => ConsoleAnswer::new(OperatorStatus::Success, text),
                    crate::console::ConsoleAction::Shutdown(reason) => ConsoleAnswer {
                        shutdown: Some(reason.clone()),
                        ..ConsoleAnswer::new(OperatorStatus::Success, format!("shutting down: {reason}"))
                    },
                }
            }
            crate::console::Plane::ResourceCommand => {
                match event_dispatch::console_command_answer(&mut self.session, &mut self.resources, line) {
                    Some((sends, answer)) => {
                        self.deliver(&sends);
                        let (status, text) = match answer {
                            Ok(text) => (OperatorStatus::Success, text),
                            Err(text) => (OperatorStatus::Failed, text),
                        };
                        ConsoleAnswer {
                            logged: true,
                            ..ConsoleAnswer::new(status, text)
                        }
                    }
                    None => self.run_operator_line(line)?,
                }
            }
            crate::console::Plane::Operator => self.run_operator_line(line)?,
        };
        let sends = event_dispatch::lifecycle(&mut self.session, &mut self.resources); // a kick emits a lifecycle event
        self.deliver(&sends);
        Some(answer)
    }

    fn run_operator_line(&mut self, line: &str) -> Option<ConsoleAnswer> {
        // The `ServerApi` borrow ends before the Sends go out, so they are owned.
        let outcome = operator::dispatch(line, &mut self.session.api())?;
        self.deliver(&outcome.sends);
        Some(ConsoleAnswer::new(outcome.reply.status, outcome.reply.text))
    }

    // What the control channel left for the loop: an operator's console line to run and answer, or a line it refused.
    // Either one leaves an audit line.
    pub(super) fn run_remote(&mut self, output: ControlOutput) -> Remote {
        match output {
            ControlOutput::Operator(call) => {
                let OperatorCall {
                    session,
                    request_id,
                    operator,
                    ip,
                    line,
                } = call;
                let answer = self
                    .run_console_line(&line)
                    .unwrap_or_else(|| ConsoleAnswer::new(OperatorStatus::Usage, "an empty line"));
                let outcome = match answer.status {
                    OperatorStatus::Success => OperatorOutcome::Success,
                    OperatorStatus::Unknown => OperatorOutcome::Unknown,
                    OperatorStatus::Usage => OperatorOutcome::Usage,
                    OperatorStatus::Failed => OperatorOutcome::Failed,
                };
                self.session
                    .complete_operator_request(session, request_id, &WireReply::new(outcome, &answer.text));
                Remote {
                    shutdown: answer
                        .shutdown
                        .map(|reason| format!("{reason} (operator '{operator}')")),
                    audit: Some(Audit {
                        operator,
                        ip,
                        command: audit_command(&line),
                        outcome: Some(answer.status),
                    }),
                }
            }
            ControlOutput::Denied { operator, ip, line } => Remote {
                audit: Some(Audit {
                    operator,
                    ip,
                    command: audit_command(&line),
                    outcome: None,
                }),
                shutdown: None,
            },
            ControlOutput::Frame { .. } | ControlOutput::Close { .. } | ControlOutput::Auth(_) => Remote::default(),
        }
    }

    // `resource list|start|stop|reload <name>`; mutations run under a dispatch context, Sends go out after. The root
    // holds the installed resources (subdirectories with a `resource.toml`).
    fn resource_command(&mut self, line: &str) -> (OperatorStatus, String) {
        const USAGE: &str = "usage: resource list | start <name> | stop <name> | reload <name>";
        let root = self.resources_dir.clone();
        let mut parts = line.split_whitespace();
        parts.next(); // "resource"
        let (verb, name) = (parts.next(), parts.next());
        let usage = |verb: &str| (OperatorStatus::Usage, format!("usage: resource {verb} <name>"));
        match (verb, name) {
            (Some("list"), _) => {
                let listed = self.resources.list_installed(&root);
                if listed.is_empty() {
                    return (
                        OperatorStatus::Success,
                        format!("no installed resources found under {}", root.display()),
                    );
                }
                let lines: Vec<String> = listed
                    .iter()
                    .map(|r| format!("resource name={} running={}", r.name, r.running))
                    .collect();
                (OperatorStatus::Success, lines.join("\n"))
            }
            (Some(verb @ ("start" | "stop" | "reload")), None) => usage(verb),
            (Some("start"), Some(name)) => {
                if self.resources.resource_id(name).is_some() {
                    return (OperatorStatus::Failed, format!("resource '{name}' is already running"));
                }
                let Some(dir) = installed_dir(&root, name) else {
                    return (
                        OperatorStatus::Failed,
                        format!("resource start: '{name}' is not a folder name"),
                    );
                };
                let (result, sends) = {
                    let mut api = self.session.api();
                    self.resources
                        .with_api(&mut api, |host| host.start_resource_from_dir(&dir))
                };
                self.deliver(&sends);
                match result {
                    Ok(id) => (
                        OperatorStatus::Success,
                        format!("resource started name={name} id={}", id.0),
                    ),
                    Err(e) => (OperatorStatus::Failed, format!("resource start: {e}")),
                }
            }
            (Some("stop"), Some(name)) => {
                let Some(id) = self.resources.resource_id(name) else {
                    return (
                        OperatorStatus::Failed,
                        format!("resource stop: '{name}' is not running"),
                    );
                };
                let (result, sends) = {
                    let mut api = self.session.api();
                    self.resources.with_api(&mut api, |host| host.stop_resource(id))
                };
                self.deliver(&sends);
                match result {
                    Ok(()) => (OperatorStatus::Success, format!("resource stopped name={name}")),
                    Err(e) => (OperatorStatus::Failed, format!("resource stop: {e}")),
                }
            }
            (Some("reload"), Some(name)) => {
                let Some(id) = self.resources.resource_id(name) else {
                    return (
                        OperatorStatus::Failed,
                        format!("resource reload: '{name}' is not running"),
                    );
                };
                let (result, sends) = {
                    let mut api = self.session.api();
                    self.resources.with_api(&mut api, |host| host.reload_resource(id))
                };
                self.deliver(&sends);
                match result {
                    Ok(id) => (
                        OperatorStatus::Success,
                        format!("resource reloaded name={name} id={}", id.0),
                    ),
                    Err(e) => (OperatorStatus::Failed, format!("resource reload: {e}")),
                }
            }
            _ => (OperatorStatus::Usage, USAGE.to_string()),
        }
    }
}
