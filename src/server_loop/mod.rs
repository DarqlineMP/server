//! The server loop: one step per input (a game connection's hello, packet or close, a timer, a tick, a storage,
//! secrets or HTTP answer, a control channel input, a console line). Every step opens with its time ([ADR 0046](../../docs/adr/0046-server-step-time.md)),
//! hands what it sent to the game port's senders, which seal and send it off the loop
//! ([ADR 0112](../../docs/adr/0112-overload-sheds-frames-not-players.md)), counts itself for `perf` and then hands the
//! voice relay its routes and the control channel what it decided. Frames wait for the next flush, every `FRAME_FLUSH`,
//! which packs those of one connection together ([ADR 0112](../../docs/adr/0112-overload-sheds-frames-not-players.md)). The loop
//! measures how busy it and the busiest sender are and paces by it what it can put off: joins wait in line, and each
//! viewer gets fewer frames ([ADR 0112](../../docs/adr/0112-overload-sheds-frames-not-players.md)). The binary binds the
//! sockets and starts the loop.

mod console;
#[cfg(test)]
mod tests;

use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufRead, Lines};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tracing::{info, warn};

use crate::config::ServerConfig;
use crate::control::listener::Hub as ControlHub;
use crate::event_dispatch;
use crate::identity::Rotation;
use crate::log_limit::SuppressedCounter;
use crate::perf::{PerfCounters, StepKind};
use crate::protocol::{Inbound, QueryFields};
use crate::query::{self, QueryInfo};
use crate::resource::ResourceHost;
use crate::roster::TickPart;
use crate::sdk::Issuer;
use crate::session::{CloseCode, Hello, Send, Session, datagrams};
use crate::transport::{Hub as GameHub, Input as GameInput};
use crate::transport::{SendStats, VoiceStats};
use crate::voice::plane::Refresh;

pub use crate::console::version_text;

/// What the loop is built from: the started listeners and subsystems.
pub struct Parts {
    /// The game connections' listener on the game port.
    pub game: GameHub,
    pub session: Session,
    pub resources: ResourceHost,
    pub config: ServerConfig,
    /// Where the installed resources are, for `resource start`.
    pub resources_dir: PathBuf,
    /// The identity's rotation statements, for the query answer.
    pub rotations: Vec<Rotation>,
    pub control: ControlHub,
    /// Peer warnings the log limit dropped; each tick logs how many.
    pub suppressed_warnings: SuppressedCounter,
    /// The server start, for `uptime` and `status`.
    pub start: Instant,
}

/// A console line from a tool in the server's process (the developer kit's MCP server), answered once it has run: a
/// `resource start` or `reload` when the resource is up or failed to start.
pub struct ConsoleRequest {
    pub line: String,
    pub reply: tokio::sync::oneshot::Sender<ConsoleReply>,
}

/// The answer to a `ConsoleRequest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleReply {
    pub ok: bool,
    pub text: String,
}

/// What the loop waits on besides its own intervals and channels.
pub struct Inputs<C> {
    pub storage: UnboundedReceiver<crate::storage::Completion>,
    pub secrets: UnboundedReceiver<crate::secrets::Done>,
    pub http: UnboundedReceiver<crate::fetch::Done>,
    /// The operator console, one command per line; the loop stops reading it at its end.
    pub console: Lines<C>,
    /// Console lines of a tool in the process, each answered to its sender; None without such a tool.
    pub requests: Option<UnboundedReceiver<ConsoleRequest>>,
    /// Resolves when the process is asked to stop.
    pub stop: Pin<Box<dyn Future<Output = ()>>>,
}

pub struct ServerLoop {
    game: GameHub,
    perf: PerfCounters,
    load: Load,
    session: Session,
    resources: ResourceHost,
    config: ServerConfig,
    resources_dir: PathBuf,
    /// The absolute forms of the server's folder and working directory; an answer to a player names paths relative to
    /// them (`console::path_roots`).
    path_roots: Vec<String>,
    rotations: Vec<Rotation>,
    control: ControlHub,
    suppressed_warnings: SuppressedCounter,
    start: Instant,
    /// The part of the tick that runs next, below `TICK_PARTS`.
    tick_part: u32,
    /// Set by a step that asks the server to stop, with the reason.
    shutdown: Option<String>,
    /// Resources whose folders are being read, by name, with whoever asked for each: the loop answers them when the read
    /// comes back, or when it stops first.
    loading: Vec<(String, console::Asker)>,
    loaded_tx: UnboundedSender<console::Loaded>,
    loaded_rx: UnboundedReceiver<console::Loaded>,
}

/// The OS calendar in unix seconds: the anchor of the step calendar (ADR 0046), read nowhere else. Bans date on it, so a
/// ban's end means the same after a restart.
pub fn wall_unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl ServerLoop {
    pub fn new(parts: Parts) -> ServerLoop {
        let (loaded_tx, loaded_rx) = tokio::sync::mpsc::unbounded_channel();
        ServerLoop {
            loading: Vec::new(),
            loaded_tx,
            loaded_rx,
            game: parts.game,
            perf: PerfCounters::new(Instant::now()),
            load: Load::new(Instant::now()),
            session: parts.session,
            resources: parts.resources,
            config: parts.config,
            path_roots: console::path_roots(&parts.resources_dir),
            resources_dir: parts.resources_dir,
            rotations: parts.rotations,
            control: parts.control,
            suppressed_warnings: parts.suppressed_warnings,
            start: parts.start,
            tick_part: 0,
            shutdown: None,
        }
    }

    /// Starts the startup resources in order, each under a dispatch context so its `resource_start` handlers can act.
    /// Fails with the message of the first one that does not start; the caller refuses to run.
    pub fn start_resources(&mut self, order: &[PathBuf]) -> Result<(), String> {
        for dir in order {
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            // Before the loop runs: not a step `perf` counts.
            self.step_as(|s| {
                let (result, sends) = {
                    let mut api = s.session.api();
                    s.resources.with_api(&mut api, |host| host.start_resource_from_dir(dir))
                };
                s.deliver(&sends);
                (None, result)
            })
            .map_err(|e| format!("resource '{name}' failed to start: {e}"))?;
        }
        Ok(())
    }

    /// Runs the loop until a stop signal or a `shutdown` line, then stops every resource and closes the channels.
    pub async fn run<C: AsyncBufRead + Unpin>(mut self, mut inputs: Inputs<C>) {
        // The tick runs in parts (ADR 0035); its first sends every connection a keepalive and every open player list its
        // pings. Each part counts its interval from the end of the step before, so a stalled or slow step never sends them
        // twice within a second.
        let mut tick = tokio::time::interval(Duration::from_secs(1) / TICK_PARTS);
        // Reliable event-lane resend tick (ADR 0007). The interval is only the wakeup granularity; each pending event is
        // resent strictly once its age reaches the RTO.
        let mut reliable_tick = tokio::time::interval(Duration::from_millis(100));
        // Rung by the voice relay when it holds frames of a speaker without listeners.
        let voice_asks = self.game.voice_asks();
        let mut frame_flush = tokio::time::interval(FRAME_FLUSH);
        // After a stalled loop, one flush takes what waited.
        frame_flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut console_open = true;
        let mut requests_open = inputs.requests.is_some();
        // The periodic `perf` report; the first one covers a whole interval.
        let mut perf_log = (self.config.metrics_log_interval_seconds > 0).then(|| {
            let period = Duration::from_secs(u64::from(self.config.metrics_log_interval_seconds));
            let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
            // After a stalled loop, one report covers the stall instead of a burst of empty ones.
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            interval
        });

        while self.shutdown.is_none() {
            let timer_deadline = self.resources.next_timer_deadline().map(tokio::time::Instant::from_std);
            // The hubs' receivers, borrowed apart from the rest of the loop, which the branch bodies take.
            let (game, control, loaded) = (&mut self.game, &mut self.control, &mut self.loaded_rx);
            tokio::select! {
                Some(done) = loaded.recv() => self.loaded(done),
                _ = tokio::time::sleep_until(
                    timer_deadline.unwrap_or_else(|| tokio::time::Instant::now() + Duration::from_secs(3600)),
                ), if timer_deadline.is_some() => self.timers(),
                Some(done) = inputs.storage.recv() => self.storage(done, &mut inputs.storage),
                Some(done) = inputs.secrets.recv() => self.secrets(done, &mut inputs.secrets),
                Some(done) = inputs.http.recv() => self.http(done, &mut inputs.http),
                input = game.recv() => match input {
                    Some(input) => self.game_input(input),
                    // The socket's reader or a sender is gone: the server cannot serve everyone, so it stops
                    // instead of idling.
                    None => self.shutdown = Some("a thread of the game socket stopped".to_string()),
                },
                _ = tick.tick() => {
                    self.tick();
                    tick.reset();
                }
                _ = reliable_tick.tick() => self.reliable_tick(),
                _ = frame_flush.tick() => self.flush_frames(),
                _ = voice_asks.notified() => self.voice(Refresh::New),
                Some(input) = control.recv() => self.control_input(input),
                request = async {
                    match inputs.requests.as_mut() {
                        Some(requests) => requests.recv().await,
                        None => std::future::pending().await,
                    }
                }, if requests_open => match request {
                    Some(request) => self.console_request(request),
                    None => requests_open = false, // the tool is gone
                },
                res = inputs.console.next_line(), if console_open => match res {
                    Ok(Some(line)) => self.console_line(&line),
                    Ok(None) => console_open = false, // stdin EOF (no tty / closed pipe): the branch is off
                    Err(e) => {
                        warn!("stdin error: {e}");
                        console_open = false; // a broken stdin is not read again rather than spun on
                    }
                },
                _ = async {
                    match perf_log.as_mut() {
                        Some(interval) => {
                            interval.tick().await;
                        }
                        None => std::future::pending::<()>().await,
                    }
                } => {
                    for line in self.perf_report() {
                        info!("{line}");
                    }
                }
                _ = &mut inputs.stop => self.shutdown = Some("stop signal".to_string()),
            }
        }
        if let Some(reason) = &self.shutdown {
            info!("shutdown requested: {reason}");
        }
        self.stop().await;
    }

    /// Opens a step: sets its time, runs `f`, counts the step for `perf` as the kind `f` names (none: not counted), and
    /// takes what the voice plane and the control channel decided in it.
    fn step_as<R>(&mut self, f: impl FnOnce(&mut Self) -> (Option<StepKind>, R)) -> R {
        let started = Instant::now();
        self.session.set_now(started);
        let (kind, result) = f(self);
        // A model reload a script asked for in the step, refused at once, answers the script within the step.
        self.begin_model_reloads();
        if let Some(kind) = kind {
            self.perf.step(kind, started.elapsed());
        }
        self.after_step();
        self.load.busy(started.elapsed());
        result
    }

    fn step<R>(&mut self, kind: StepKind, f: impl FnOnce(&mut Self) -> R) -> R {
        self.step_as(|s| (Some(kind), f(s)))
    }

    // Timer callbacks may act through the facade; the Sends they produce go out after the borrow ends.
    fn timers(&mut self) {
        self.step(StepKind::Timer, |s| {
            let sends = event_dispatch::after_timers(&mut s.session, &mut s.resources);
            s.deliver(&sends);
        });
    }

    // The first answer and the others already waiting, up to the step's share, as one step.
    fn storage(&mut self, first: crate::storage::Completion, more: &mut UnboundedReceiver<crate::storage::Completion>) {
        self.step(StepKind::Storage, |s| {
            let completions = std::iter::once(first)
                .chain(std::iter::from_fn(|| more.try_recv().ok()))
                .take(crate::storage::MAX_ANSWERS_PER_STEP)
                .collect();
            let sends = event_dispatch::after_storage(&mut s.session, &mut s.resources, completions);
            s.deliver(&sends);
        });
    }

    // As `storage`, with the same share of answers per step.
    fn http(&mut self, first: crate::fetch::Done, more: &mut UnboundedReceiver<crate::fetch::Done>) {
        self.step(StepKind::Http, |s| {
            let done = std::iter::once(first)
                .chain(std::iter::from_fn(|| more.try_recv().ok()))
                .take(crate::storage::MAX_ANSWERS_PER_STEP)
                .collect();
            let sends = event_dispatch::after_http(&mut s.session, &mut s.resources, done);
            s.deliver(&sends);
        });
    }

    fn secrets(&mut self, first: crate::secrets::Done, more: &mut UnboundedReceiver<crate::secrets::Done>) {
        self.step(StepKind::Storage, |s| {
            let finished = std::iter::once(first)
                .chain(std::iter::from_fn(|| more.try_recv().ok()))
                .collect();
            let sends = event_dispatch::after_secrets(&mut s.session, &mut s.resources, finished);
            s.deliver(&sends);
        });
    }

    fn game_input(&mut self, input: GameInput) {
        match input {
            GameInput::Query { from, nonce, len } => self.query(&nonce, len, from),
            GameInput::Hello { from, binding, bytes } => self.hello(&bytes, binding, from),
            GameInput::Packet {
                from,
                packet,
                len,
                repeats,
            } => self.packet(packet, len, repeats, from),
            GameInput::Closed { from } => {
                self.step(StepKind::Packet, |s| {
                    let sends = s.session.closed(from);
                    s.deliver(&sends);
                    let sends = event_dispatch::after_packet(&mut s.session, &mut s.resources);
                    s.deliver(&sends);
                });
                // After the step: what it closed for the old session cannot reach a new connection from the address.
                self.game.release(from);
            }
        }
    }

    // A query reads no game state the step time moves and changes none, so it opens no step: counted, nothing more.
    // A query the listener checked and charged to its limits (`transport::Reader::query`).
    fn query(&mut self, nonce: &[u8; crate::protocol::NONCE_LEN], len: usize, from: SocketAddr) {
        self.perf.received(1, len);
        let started = Instant::now();
        let answer = self.query_answer(nonce, len);
        if self.game.answer_query(from, &answer) {
            self.perf.answered_query(answer.len());
        }
        self.perf.step(StepKind::Query, started.elapsed());
    }

    fn hello(&mut self, buf: &[u8], binding: [u8; crate::protocol::BINDING_LEN], from: SocketAddr) {
        self.perf.received(1, buf.len());
        if !self.game.awaits_answer(from) {
            return;
        }
        self.step(StepKind::Packet, |s| {
            let Some(hello) = Inbound::decode(buf).and_then(|packet| Hello::new(&packet, binding)) else {
                warn!(%from, "a hello that is no ClientHello - closed");
                s.session.close(from, CloseCode::ProtocolError);
                return;
            };
            let (sends, admitted) = event_dispatch::admit(&mut s.session, &mut s.resources, &hello, from);
            s.deliver(&sends);
            if !admitted {
                return;
            }
            let sends = s.session.client_hello(&hello, from);
            s.deliver(&sends);
            let sends = event_dispatch::after_packet(&mut s.session, &mut s.resources);
            s.deliver(&sends);
        });
    }

    // A packet and the `repeats` of it that came right after (acknowledgements merged in the inbox), as one step.
    fn packet(&mut self, packet: Inbound, len: usize, repeats: u32, from: SocketAddr) {
        self.perf.received(1 + u64::from(repeats), len);
        self.step(StepKind::Packet, |s| {
            let sends = event_dispatch::before_packet(&mut s.session, &mut s.resources);
            s.deliver(&sends);
            let mut sends = Vec::new();
            // Repeats past what fast retransmit counts tell the lane nothing more, so a flood of one acknowledgement
            // costs the step no more than a few.
            for _ in 0..=repeats.min(crate::reliable::FAST_RESEND_DUP_ACKS) {
                sends.extend(s.session.handle(packet, from));
            }
            s.deliver(&sends);
            // The packet's events reach the Lua resource host before the next packet.
            let sends = event_dispatch::after_packet(&mut s.session, &mut s.resources);
            s.deliver(&sends);
        });
    }

    fn tick(&mut self) {
        let part = TickPart {
            index: self.tick_part,
            count: TICK_PARTS,
        };
        self.tick_part = (self.tick_part + 1) % TICK_PARTS;
        if part.index != 0 {
            self.step(StepKind::Tick, |s| {
                let sends = s.session.stream_part(part);
                s.deliver(&sends);
                let sends = event_dispatch::lifecycle(&mut s.session, &mut s.resources);
                s.deliver(&sends);
            });
            return;
        }
        let waiting = self.game.waiting();
        self.session.note_inbound_waiting(waiting);
        self.step(StepKind::Tick, |s| {
            let now = s.session.now();
            s.session.set_wall_clock(now, wall_unix_now());
            let suppressed = s.suppressed_warnings.take();
            if suppressed > 0 {
                warn!(suppressed, "peer warnings over the log limit dropped");
            }
            let mut sends = s.session.tick_with(part);
            sends.extend(s.session.keepalive());
            s.deliver(&sends);
            let sends = event_dispatch::lifecycle(&mut s.session, &mut s.resources); // a timeout prune emits a disconnect
            s.deliver(&sends);
        });
    }

    fn reliable_tick(&mut self) {
        self.load.send_busy(self.game.take_send_busy());
        let pace = self.load.sample(Instant::now());
        self.session.set_frame_share(pace.frame_share);
        self.game.admit_joins(pace.joins);
        self.step(StepKind::Reliable, |s| {
            let mut sends = s.session.reliable_tick();
            sends.extend(event_dispatch::offer_deadlines(&mut s.session, &mut s.resources));
            sends.extend(event_dispatch::death_deadlines(&mut s.session, &mut s.resources));
            s.deliver(&sends);
        });
        self.voice(Refresh::All);
    }

    // A voice pass: every speaker's listeners on the reliable tick, as the players moved; only those of the speakers
    // whose frames the relay holds when it asks (ADR 0051).
    fn voice(&mut self, refresh: Refresh) {
        self.step(StepKind::Voice, |s| {
            s.session.voice_talking(s.game.take_voice_talking());
            s.session.voice_waiting(s.game.take_voice_waiting());
            let sends = match refresh {
                Refresh::All => s.session.voice_pass(),
                Refresh::New => s.session.voice_new_speakers(),
            };
            s.deliver(&sends);
        });
    }

    fn control_input(&mut self, input: crate::control::Input) {
        self.step(StepKind::Control, |s| {
            s.session.control_input(input);
            // An admitted auth request reaches the auth resource before the next packet.
            let sends = event_dispatch::lifecycle(&mut s.session, &mut s.resources);
            s.deliver(&sends);
        });
    }

    /// A line of the local console: its answer goes to the log.
    fn console_line(&mut self, line: &str) {
        self.step_as(|s| match s.run_console_line(line, &Issuer::Console) {
            Some(mut answer) => {
                // Answered when the folder is read (`loaded`).
                if let Some(load) = answer.load.take() {
                    s.begin_load(load, console::Asker::Local);
                    return (Some(answer.kind), ());
                }
                console::log_answer(&answer);
                if let Some(reason) = &answer.shutdown {
                    s.shutdown = Some(reason.clone());
                }
                (Some(answer.kind), ())
            }
            None => (None, ()),
        });
    }

    /// A console line of a tool in the process: its answer goes back to the tool, not to the log.
    fn console_request(&mut self, request: ConsoleRequest) {
        let ConsoleRequest { line, reply } = request;
        self.step_as(|s| match s.run_console_line(&line, &Issuer::Console) {
            Some(mut answer) => {
                if let Some(load) = answer.load.take() {
                    s.begin_load(load, console::Asker::Tool(reply));
                    return (Some(answer.kind), ());
                }
                if let Some(reason) = &answer.shutdown {
                    s.shutdown = Some(reason.clone());
                }
                let _ = reply.send(console::reply_of(answer.status, answer.text));
                (Some(answer.kind), ())
            }
            None => {
                let _ = reply.send(ConsoleReply {
                    ok: false,
                    text: "an empty line".to_string(),
                });
                (None, ())
            }
        });
    }

    // The voice routes and what the control channel decided in the step. A console line an operator or a player sent
    // runs here, each as a step of its own, and may ask for the shutdown too.
    fn after_step(&mut self) {
        // Connections whose session ended, after the packets that told them why.
        for (to, code) in self.session.take_closing() {
            self.game.close(to, code);
        }
        loop {
            let players = self.session.take_player_console();
            let pending = self.control.deliver(self.session.take_control_output());
            if players.is_empty() && pending.is_empty() {
                break;
            }
            for request in players {
                let started = Instant::now();
                self.session.set_now(started);
                let sends = self.run_player_console(request);
                self.deliver(&sends);
                self.perf.step(StepKind::Console, started.elapsed());
            }
            for output in pending {
                let started = Instant::now();
                self.session.set_now(started);
                let done = self.run_remote(output);
                if let Some(audit) = &done.audit {
                    audit.log();
                }
                if let Some(reason) = done.shutdown {
                    self.shutdown = Some(reason);
                }
                self.perf.step(StepKind::Console, started.elapsed());
            }
        }
        // After the operators' commands, which may mute a player.
        self.game.publish_voice(self.session.take_voice_routes());
    }

    // Each resource gets its `resource_stop` and queues its last writes; dropping the host waits for every storage queue.
    async fn stop(mut self) {
        self.session.set_now(Instant::now());
        // Before the resources stop and the control channel closes: a load's asker may be a resource or an operator.
        self.end_loads();
        let sends = event_dispatch::shutdown(&mut self.session, &mut self.resources);
        self.deliver(&sends);
        self.game.flush_frames();
        self.session.stop_control();
        self.control.deliver(self.session.take_control_output());
        self.control.drain(Duration::from_millis(500)).await;
        self.game.shutdown();
        drop(self.resources);
        info!("server stopped");
    }

    // Hands `sends` to the senders of their game connections (`session::datagrams`); the frames wait for the next flush.
    // Every hand-off ends the open reliable bundles first, so an event enqueued after it cannot join a bundle that
    // already left.
    fn deliver(&mut self, sends: &[Send]) {
        self.session.seal_reliable();
        let datagrams = datagrams(sends);
        let started = Instant::now();
        let count = self.game.deliver(datagrams);
        self.perf.wrote(count, started.elapsed());
    }

    // The frames since the last flush, and those the senders hold from the last one, as a step of their own: they leave
    // after everything handed over before them (ADR 0112).
    fn flush_frames(&mut self) {
        let started = Instant::now();
        let Some(count) = self.game.flush_frames() else {
            return;
        };
        self.perf.wrote(count, started.elapsed());
        self.perf.step(StepKind::Frames, started.elapsed());
        self.load.busy(started.elapsed());
    }

    fn query_answer(&mut self, nonce: &[u8; crate::protocol::NONCE_LEN], request_len: usize) -> Vec<u8> {
        let mode = self.resources.mode_text();
        let map = self.resources.map_text();
        let info = QueryInfo {
            server_version: env!("CARGO_PKG_VERSION"),
            minimum_client_version: "",
            name: &self.config.name,
            mode: &mode,
            players: u16::try_from(self.session.occupied_slots()).unwrap_or(u16::MAX),
            max_players: u16::try_from(self.session.max_players()).unwrap_or(u16::MAX),
            password: self.session.password_required(),
            rotations: &self.rotations,
            fields: QueryFields {
                map: &map,
                language: &self.config.language,
                website: &self.config.website,
                discord: &self.config.discord,
            },
        };
        query::answer(self.session.identity(), nonce, request_len, &info)
    }

    // Closes the performance window and returns the report, one line per section.
    fn perf_report(&mut self) -> Vec<String> {
        let mut census = self.session.census();
        census.resources = self.resources.census();
        let lanes = self.session.take_lane_stats();
        let lua = self.resources.take_lua_times();
        // The game packets that left, as the senders counted them for each connection.
        let wire = self.game.take_wire();
        for (addr, peer) in &wire.out_by_peer {
            if peer.packets > 0 {
                self.perf.sent(*addr, peer.packet_bytes, peer.packets);
            }
        }
        self.perf
            .sent_to_gone(wire.out_gone.packet_bytes, wire.out_gone.packets);
        let session = &self.session;
        let report = self
            .perf
            .report(Instant::now(), lanes, lua, census, |addr| session.is_connection(addr));
        let mut lines = report.lines();
        lines.push(wire_line(
            &wire,
            self.game.take_dropped(),
            self.game.take_shed(),
            self.game.take_in_dropped(),
            report.window,
            |addr| session.is_connection(addr),
        ));
        lines.push(send_line(&self.game.take_send_stats(), report.window));
        lines.push(self.load.line());
        if self.config.voice_enabled {
            lines.push(voice_line(
                &self.game.take_voice_stats(),
                self.session.voice_participants(),
                report.window,
            ));
        }
        lines
    }
}

// The game port's line of the performance report: what it put on the wire and took from it, the encryption's overhead,
// handshakes and closes included, the datagrams of frames per connection, the game packets that did not leave, the
// frames shed for a full send buffer and the game packets the inbox dropped for a full share.
fn wire_line(
    wire: &crate::transport::Wire,
    dropped: u64,
    shed: u64,
    in_dropped: u64,
    window: Duration,
    connected: impl Fn(&SocketAddr) -> bool,
) -> String {
    let secs = window.as_secs_f64().max(0.001);
    let rate = |n: u64| (n as f64 / secs).round() as u64;
    let peers: Vec<&crate::transport::PeerWire> = wire
        .out_by_peer
        .iter()
        .filter(|(addr, _)| connected(addr))
        .map(|(_, peer)| peer)
        .collect();
    let count = peers.len().max(1) as u64;
    let sum = |of: fn(&crate::transport::PeerWire) -> u64| peers.iter().map(|p| of(p)).sum::<u64>();
    let max = |of: fn(&crate::transport::PeerWire) -> u64| peers.iter().map(|p| of(p)).max().unwrap_or(0);
    format!(
        "perf wire in_bps={} in_pps={} out_bps={} out_pps={} out_peer_avg_bps={} out_peer_max_bps={} \
         out_peer_avg_pps={} out_peer_avg_frame_pps={} out_peer_max_frame_pps={} dropped={} shed={} in_dropped={}",
        rate(wire.in_bytes),
        rate(wire.in_datagrams),
        rate(wire.out_bytes),
        rate(wire.out_datagrams),
        rate(sum(|p| p.bytes) / count),
        rate(max(|p| p.bytes)),
        rate(sum(|p| p.datagrams) / count),
        rate(sum(|p| p.frame_datagrams) / count),
        rate(max(|p| p.frame_datagrams)),
        dropped,
        shed,
        in_dropped
    )
}

/// The parts of a second's tick: each streams the viewers of its own part (ADR 0035).
const TICK_PARTS: u32 = 10;
/// How often the frames waiting go out, one datagram of them to a connection.
const FRAME_FLUSH: Duration = Duration::from_millis(10);
/// The load above which the loop sheds frames, and the share of a frame each viewer gets at most.
const LOAD_HIGH: f32 = 0.85;
/// The load below which the loop takes on more frames again, as it would be with one viewer's share more if all its
/// work were frames: low enough that taking them back does not cross `LOAD_HIGH`.
const LOAD_TAKE_BACK: f32 = 0.75;
/// The load under which joins come in at full pace.
const LOAD_IDLE: f32 = 0.5;
/// Each viewer gets at least one in this many of a subject's frames.
const FRAME_SHARE_MAX: u32 = 16;
/// Joins let in per reliable tick (100 ms) on an idle loop; at `LOAD_HIGH` one per tick, and with the frames already
/// shed to the most, one per `JOIN_SLOW_TICKS`.
const JOINS_PER_TICK: usize = 10;
const JOIN_SLOW_TICKS: u32 = 5;
/// The shortest interval the load is measured over.
const LOAD_SAMPLE_MIN: Duration = Duration::from_millis(50);
/// How soon after a change of the frame share the loop sheds more, and takes frames back.
const SHED_AFTER: Duration = Duration::from_millis(300);
const TAKE_BACK_AFTER: Duration = Duration::from_secs(2);

/// What the loop lets through until the next reliable tick.
struct Pace {
    joins: usize,
    frame_share: u32,
}

/// How busy the server is: the share of the wall time the loop's steps took, or the busiest sender's jobs if more, smoothed
/// over about half a second.
struct Load {
    since: Instant,
    busy: Duration,
    send_busy: Duration,
    smoothed: f32,
    frame_share: u32,
    changed: Instant,
    ticks: u32,
    // The highest frame share and load since the last report line.
    peak_share: u32,
    peak_load: f32,
}

impl Load {
    fn new(now: Instant) -> Load {
        Load {
            since: now,
            busy: Duration::ZERO,
            send_busy: Duration::ZERO,
            smoothed: 0.0,
            frame_share: 1,
            changed: now,
            ticks: 0,
            peak_share: 1,
            peak_load: 0.0,
        }
    }

    fn busy(&mut self, took: Duration) {
        self.busy += took;
    }

    // The busiest sender's time since the last call.
    fn send_busy(&mut self, took: Duration) {
        self.send_busy += took;
    }

    // Closes the interval since the last call and paces the next one by it. Ticks that come in a burst after a stall
    // add their time to the next sample instead of each standing for a whole interval.
    fn sample(&mut self, now: Instant) -> Pace {
        let wall = now.saturating_duration_since(self.since);
        if wall >= LOAD_SAMPLE_MIN {
            let busy = self.busy.max(self.send_busy);
            let share = (busy.as_secs_f32() / wall.as_secs_f32()).min(1.0);
            self.smoothed = 0.7 * self.smoothed + 0.3 * share;
            self.since = now;
            self.busy = Duration::ZERO;
            self.send_busy = Duration::ZERO;
        }
        self.ticks = self.ticks.wrapping_add(1);
        let load = self.smoothed;
        let since_change = now.saturating_duration_since(self.changed);
        if load > LOAD_HIGH && self.frame_share < FRAME_SHARE_MAX && since_change >= SHED_AFTER {
            self.frame_share += 1;
            self.changed = now;
        } else if self.frame_share > 1
            && since_change >= TAKE_BACK_AFTER
            && load * self.frame_share as f32 / (self.frame_share - 1) as f32 <= LOAD_TAKE_BACK
        {
            self.frame_share -= 1;
            self.changed = now;
        }
        self.peak_share = self.peak_share.max(self.frame_share);
        self.peak_load = self.peak_load.max(load);
        let joins = if load <= LOAD_IDLE {
            JOINS_PER_TICK
        } else if load < LOAD_HIGH {
            let room = (LOAD_HIGH - load) / (LOAD_HIGH - LOAD_IDLE);
            ((JOINS_PER_TICK as f32 * room).round() as usize).max(1)
        } else if self.frame_share < FRAME_SHARE_MAX {
            1
        } else {
            usize::from(self.ticks.is_multiple_of(JOIN_SLOW_TICKS))
        };
        Pace {
            joins,
            frame_share: self.frame_share,
        }
    }

    // The report's line: the load and frame share now and their highest since the last line.
    fn line(&mut self) -> String {
        let line = format!(
            "perf load busy={:.2} busy_max={:.2} frame_share={} frame_share_max={}",
            self.smoothed, self.peak_load, self.frame_share, self.peak_share
        );
        self.peak_share = self.frame_share;
        self.peak_load = self.smoothed;
        line
    }
}

// The senders' line of the performance report: how many there are, the share of the window the busiest one spent on
// the loop's datagrams, and how long a hand-off of the loop waited until its datagrams left.
fn send_line(stats: &SendStats, window: Duration) -> String {
    let ms = |us: u64| format!("{:.3}", us as f64 / 1000.0);
    format!(
        "perf send senders={} busy_max={:.2} lag_p50_ms={} lag_p99_ms={} lag_max_ms={}",
        stats.senders,
        stats.busy_max.as_secs_f64() / window.as_secs_f64().max(0.001),
        ms(stats.lag.percentile(50.0)),
        ms(stats.lag.percentile(99.0)),
        ms(stats.lag.max())
    )
}

// The voice relay's line of the performance report: counts and rates only, never what was said. Its bytes are the
// envelopes; the sealed datagrams are in the wire line.
fn voice_line(stats: &VoiceStats, players: usize, window: Duration) -> String {
    let secs = window.as_secs_f64().max(0.001);
    let rate = |n: u64| (n as f64 / secs).round() as u64;
    format!(
        "perf voice players={} in_fps={} in_bps={} out_fps={} out_bps={} dropped_malformed={} dropped_not_allowed={} \
         dropped_channel={} dropped_stale={} dropped_flood={} dropped_queue={} send_failed={}",
        players,
        rate(stats.frames_in),
        rate(stats.bytes_in),
        rate(stats.frames_out),
        rate(stats.bytes_out),
        stats.dropped_malformed,
        stats.dropped_not_allowed,
        stats.dropped_channel,
        stats.dropped_stale,
        stats.dropped_flood,
        stats.dropped_queue,
        stats.send_failed
    )
}
