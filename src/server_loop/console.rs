//! Console lines in the loop: the local console's from stdin and the remote one's from the control channel run the same
//! way (`run_console_line`); a remote line also leaves an audit line.

use std::path::PathBuf;
use std::time::Instant;

use dlmp_control::wire::{OperatorOutcome, OperatorReply as WireReply};
use tracing::{info, warn};

use crate::control::{OperatorCall, Output as ControlOutput};
use crate::event_dispatch;
use crate::operator::{self, OperatorStatus};
use crate::perf::StepKind;
use crate::resource::{Prepared, PreparedModels, ResourceError, ResourceHost};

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
    /// The line starts or reloads a resource, or reloads its models, from its folder read off the loop; it is answered
    /// when that ends.
    pub(super) load: Option<Load>,
}

impl ConsoleAnswer {
    fn new(status: OperatorStatus, text: impl Into<String>) -> ConsoleAnswer {
        ConsoleAnswer {
            status,
            text: text.into(),
            logged: false,
            shutdown: None,
            kind: StepKind::Console,
            load: None,
        }
    }
}

/// What a load does with the folder it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadKind {
    Start,
    Reload,
    /// Only the models of the running resource are read again (ADR 0074).
    Models,
}

/// `resource start`, `reload` or `reload_models` of `name`, from `dir`.
pub(super) struct Load {
    pub(super) kind: LoadKind,
    pub(super) name: String,
    pub(super) dir: PathBuf,
}

impl Load {
    fn verb(&self) -> &'static str {
        match self.kind {
            LoadKind::Start => "start",
            LoadKind::Reload => "reload",
            LoadKind::Models => "reload_models",
        }
    }
}

/// Who waits for a load's answer.
pub(super) enum Asker {
    /// The local console: the answer goes to the log.
    Local,
    /// A remote operator: the answer is the call's reply, and the audit line is written with it.
    Remote(OperatorCall),
    /// A tool in the process: the answer goes back to it.
    Tool(tokio::sync::oneshot::Sender<super::ConsoleReply>),
    /// A resource's `dlmp.reload_models` with this ticket: the answer goes to its callback.
    Resource(u64),
}

/// A console answer as a tool in the process gets it.
pub(super) fn reply_of(status: OperatorStatus, text: String) -> super::ConsoleReply {
    super::ConsoleReply {
        ok: status == OperatorStatus::Success,
        text,
    }
}

/// What a load read from the folder.
enum Read {
    Resource(Box<Result<Prepared, ResourceError>>),
    Models(Box<Result<PreparedModels, ResourceError>>),
}

/// A load whose folder was read, for the loop to start.
pub(super) struct Loaded {
    load: Load,
    asker: Asker,
    read: Read,
}

/// What a `resource` line did: answered now, or a load to begin.
enum ResourceLine {
    Done(OperatorStatus, String),
    Load(Load),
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

fn outcome_of(status: OperatorStatus) -> OperatorOutcome {
    match status {
        OperatorStatus::Success => OperatorOutcome::Success,
        OperatorStatus::Unknown => OperatorOutcome::Unknown,
        OperatorStatus::Usage => OperatorOutcome::Usage,
        OperatorStatus::Failed => OperatorOutcome::Failed,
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
            crate::console::Plane::Perf => self.perf_command(line),
            crate::console::Plane::Resource => {
                let lifecycle = matches!(
                    line.split_whitespace().nth(1),
                    Some("start" | "stop" | "reload" | "reload_models")
                );
                let kind = if lifecycle {
                    StepKind::Resource
                } else {
                    StepKind::Console
                };
                match self.resource_command(line) {
                    ResourceLine::Done(status, text) => ConsoleAnswer {
                        kind,
                        ..ConsoleAnswer::new(status, text)
                    },
                    ResourceLine::Load(load) => ConsoleAnswer {
                        kind,
                        load: Some(load),
                        ..ConsoleAnswer::new(OperatorStatus::Success, "")
                    },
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
                let mut answer = self
                    .run_console_line(&line)
                    .unwrap_or_else(|| ConsoleAnswer::new(OperatorStatus::Usage, "an empty line"));
                if let Some(load) = answer.load.take() {
                    let call = OperatorCall {
                        session,
                        request_id,
                        operator,
                        ip,
                        line,
                    };
                    self.begin_load(load, Asker::Remote(call));
                    return Remote::default();
                }
                self.session.complete_operator_request(
                    session,
                    request_id,
                    &WireReply::new(outcome_of(answer.status), &answer.text),
                );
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

    /// Reads the load's folder on a blocking thread; the loop starts the resource, or takes its models, when `Loaded`
    /// comes back.
    pub(super) fn begin_load(&mut self, load: Load, asker: Asker) {
        self.loading.push(load.name.clone());
        let options = self.resources.prepare_options();
        let store = self.resources.client_store();
        let done = self.loaded_tx.clone();
        tokio::task::spawn_blocking(move || {
            let panicked = || ResourceError::Io("reading the resource's files panicked".into());
            // A panic still answers, or the name would stay in `loading` for good.
            let read = match load.kind {
                LoadKind::Models => Read::Models(Box::new(
                    std::panic::catch_unwind(|| ResourceHost::prepare_models(&load.dir, &options, &store))
                        .unwrap_or_else(|_| Err(panicked())),
                )),
                LoadKind::Start | LoadKind::Reload => Read::Resource(Box::new(
                    std::panic::catch_unwind(|| ResourceHost::prepare(&load.dir, &options))
                        .unwrap_or_else(|_| Err(panicked())),
                )),
            };
            // After the loop ended nobody waits for it.
            let _ = done.send(Loaded { load, asker, read });
        });
    }

    /// Begins the model reloads resources asked for with `dlmp.reload_models`; one that cannot begin is answered now, in
    /// this step: a callback that asks again is begun after the next step, so asking cannot recurse.
    pub(super) fn begin_model_reloads(&mut self) {
        for (ticket, name) in self.resources.take_model_reloads() {
            let dir = self
                .resources
                .resource_id(&name)
                .and_then(|id| self.resources.resource_dir(id));
            let refused = if self.loading.contains(&name) {
                Some(format!("resource '{name}' is being read already"))
            } else if dir.is_none() {
                Some(format!("resource '{name}' does not run from a folder"))
            } else {
                None
            };
            match (refused, dir) {
                (None, Some(dir)) => self.begin_load(
                    Load {
                        kind: LoadKind::Models,
                        name,
                        dir,
                    },
                    Asker::Resource(ticket),
                ),
                (why, _) => {
                    let why = why.unwrap_or_default();
                    let sends =
                        event_dispatch::after_model_reload(&mut self.session, &mut self.resources, ticket, Err(why));
                    self.deliver(&sends);
                }
            }
        }
    }

    /// Starts what a load read and answers whoever asked, in one step.
    pub(super) fn loaded(&mut self, loaded: Loaded) {
        let Loaded { load, asker, read } = loaded;
        self.loading.retain(|name| *name != load.name);
        self.step(StepKind::Resource, |s| {
            let (status, text, models) = match read {
                Read::Resource(result) => {
                    let (status, text) = s.finish_load(&load, *result);
                    (status, text, None)
                }
                Read::Models(result) => {
                    let result = s.finish_models(&load.name, *result);
                    let (status, text) = match &result {
                        Ok(changed) if changed.is_empty() => (
                            OperatorStatus::Success,
                            format!("resource models unchanged name={}", load.name),
                        ),
                        Ok(changed) => (
                            OperatorStatus::Success,
                            format!(
                                "resource models reloaded name={} changed={}",
                                load.name,
                                changed.join(",")
                            ),
                        ),
                        Err(e) => (OperatorStatus::Failed, format!("resource reload_models: {e}")),
                    };
                    (status, text, Some(result))
                }
            };
            let sends = event_dispatch::lifecycle(&mut s.session, &mut s.resources);
            s.deliver(&sends);
            match asker {
                Asker::Resource(ticket) => {
                    let result = models.unwrap_or_else(|| Err(text.clone()));
                    if let Err(e) = &result {
                        warn!("resource '{}': models not reloaded: {e}", load.name);
                    }
                    let sends = event_dispatch::after_model_reload(&mut s.session, &mut s.resources, ticket, result);
                    s.deliver(&sends);
                }
                Asker::Local => log_answer(&ConsoleAnswer::new(status, text)),
                Asker::Tool(reply) => {
                    let _ = reply.send(reply_of(status, text));
                }
                Asker::Remote(call) => {
                    s.session.complete_operator_request(
                        call.session,
                        call.request_id,
                        &WireReply::new(outcome_of(status), &text),
                    );
                    Audit {
                        command: audit_command(&call.line),
                        operator: call.operator,
                        ip: call.ip,
                        outcome: Some(status),
                    }
                    .log();
                }
            }
        });
    }

    // Takes the models a load read in place of the running resource's: the names of those that changed, or why not.
    fn finish_models(
        &mut self,
        name: &str,
        result: Result<PreparedModels, ResourceError>,
    ) -> Result<Vec<String>, String> {
        let prepared = result.map_err(|e| e.to_string())?;
        if self.resources.resource_id(name).is_none() {
            return Err(format!("'{name}' stopped while its models were read"));
        }
        let (result, sends) = {
            let mut api = self.session.api();
            self.resources
                .with_api(&mut api, |host| host.reload_models_prepared(name, prepared))
        };
        self.deliver(&sends);
        result.map_err(|e| e.to_string())
    }

    // The state may have moved while the folder was read: a reload finds the resource by name again.
    fn finish_load(&mut self, load: &Load, result: Result<Prepared, ResourceError>) -> (OperatorStatus, String) {
        let (verb, name) = (load.verb(), &load.name);
        let prepared = match result {
            Ok(prepared) => prepared,
            Err(e) => return (OperatorStatus::Failed, format!("resource {verb}: {e}")),
        };
        let (result, sends) = if load.kind == LoadKind::Reload {
            let Some(id) = self.resources.resource_id(name) else {
                return (
                    OperatorStatus::Failed,
                    format!("resource reload: '{name}' stopped while its folder was read"),
                );
            };
            let mut api = self.session.api();
            self.resources
                .with_api(&mut api, |host| host.reload_prepared(id, prepared))
        } else {
            let mut api = self.session.api();
            self.resources.with_api(&mut api, |host| host.start_prepared(prepared))
        };
        self.deliver(&sends);
        match result {
            Ok(id) if load.kind == LoadKind::Reload => (
                OperatorStatus::Success,
                format!("resource reloaded name={name} id={}", id.0),
            ),
            Ok(id) => (
                OperatorStatus::Success,
                format!("resource started name={name} id={}", id.0),
            ),
            Err(e) => (OperatorStatus::Failed, format!("resource {verb}: {e}")),
        }
    }

    // `perf` closes the performance window; `perf memory` collects every Lua state in full and leaves the window open.
    fn perf_command(&mut self, line: &str) -> ConsoleAnswer {
        let mut parts = line.split_whitespace().skip(1);
        match (parts.next(), parts.next()) {
            (None, _) => ConsoleAnswer::new(OperatorStatus::Success, self.perf_report().join("\n")),
            (Some("memory"), None) => {
                let (bytes, gc) = self.resources.live_lua();
                ConsoleAnswer::new(OperatorStatus::Success, crate::perf::memory_line(bytes, gc))
            }
            _ => ConsoleAnswer::new(OperatorStatus::Usage, "usage: perf [memory]"),
        }
    }

    // `resource list|start|stop|reload|reload_models <name>`; mutations run under a dispatch context, Sends go out after.
    // A start, a reload and a reload of models read the folder off the loop first (`begin_load`). The root holds the
    // installed resources (subdirectories with a `resource.toml`).
    fn resource_command(&mut self, line: &str) -> ResourceLine {
        const USAGE: &str = "usage: resource list | start <name> | stop <name> | reload <name> | reload_models <name>";
        let root = self.resources_dir.clone();
        let mut parts = line.split_whitespace();
        parts.next(); // "resource"
        let (verb, name) = (parts.next(), parts.next());
        let failed = |text: String| ResourceLine::Done(OperatorStatus::Failed, text);
        let usage = |verb: &str| ResourceLine::Done(OperatorStatus::Usage, format!("usage: resource {verb} <name>"));
        if let (Some("start" | "reload" | "reload_models"), Some(name)) = (verb, name)
            && self.loading.iter().any(|n| n == name)
        {
            return failed(format!("resource '{name}' is being read already"));
        }
        match (verb, name) {
            (Some("list"), _) => {
                let listed = self.resources.list_installed(&root);
                if listed.is_empty() {
                    return ResourceLine::Done(
                        OperatorStatus::Success,
                        format!("no installed resources found under {}", root.display()),
                    );
                }
                let lines: Vec<String> = listed
                    .iter()
                    .map(|r| format!("resource name={} running={}", r.name, r.running))
                    .collect();
                ResourceLine::Done(OperatorStatus::Success, lines.join("\n"))
            }
            (Some(verb @ ("start" | "stop" | "reload" | "reload_models")), None) => usage(verb),
            (Some("start"), Some(name)) => {
                if self.resources.resource_id(name).is_some() {
                    return failed(format!("resource '{name}' is already running"));
                }
                match installed_dir(&root, name) {
                    Some(dir) => ResourceLine::Load(Load {
                        kind: LoadKind::Start,
                        name: name.to_string(),
                        dir,
                    }),
                    None => failed(format!("resource start: '{name}' is not a folder name")),
                }
            }
            (Some("stop"), Some(name)) => {
                let Some(id) = self.resources.resource_id(name) else {
                    return failed(format!("resource stop: '{name}' is not running"));
                };
                let (result, sends) = {
                    let mut api = self.session.api();
                    self.resources.with_api(&mut api, |host| host.stop_resource(id))
                };
                self.deliver(&sends);
                match result {
                    Ok(()) => ResourceLine::Done(OperatorStatus::Success, format!("resource stopped name={name}")),
                    Err(e) => failed(format!("resource stop: {e}")),
                }
            }
            (Some(verb @ ("reload" | "reload_models")), Some(name)) => {
                let Some(id) = self.resources.resource_id(name) else {
                    return failed(format!("resource {verb}: '{name}' is not running"));
                };
                match self.resources.resource_dir(id) {
                    Some(dir) => ResourceLine::Load(Load {
                        kind: if verb == "reload" {
                            LoadKind::Reload
                        } else {
                            LoadKind::Models
                        },
                        name: name.to_string(),
                        dir,
                    }),
                    None => failed(format!("resource {verb}: {}", ResourceError::NotReloadable)),
                }
            }
            _ => ResourceLine::Done(OperatorStatus::Usage, USAGE.to_string()),
        }
    }
}
