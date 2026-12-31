//! Resource-owned registries (event handlers, commands, timers), each entry tagged with its owner so stop/reload revokes
//! everything it created. Shared as `Rc<RefCell<Registries>>` with the bindings; the host snapshots and releases the borrow
//! BEFORE calling Lua, because callbacks re-enter the registry.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{AnyUserData, Function, Lua, UserData, UserDataMethods, Value};

use crate::sdk::{DialogId, MenuId, OfferId, PlatformAction, PlayerId, RedirectId, ViewId};

use super::ResourceId;
use super::actions::{fail, ok_true};
use super::dispatch::{SharedDispatch, Watchdog};
use super::elements::ElementId;
use super::ownership::Ownership;

/// Legacy-compatible timer floor: intervals below this are clamped up, protecting the server loop
/// from a script-made busy loop.
pub(crate) const MIN_TIMER_DELAY_MS: u64 = 50;

pub(crate) type SharedRegistries = Rc<RefCell<Registries>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Priority {
    High,
    Normal,
    Low,
}

impl Priority {
    pub(crate) fn rank(self) -> u8 {
        match self {
            Priority::High => 0,
            Priority::Normal => 1,
            Priority::Low => 2,
        }
    }

    pub(crate) fn parse(s: &str) -> Option<Priority> {
        match s {
            "high" => Some(Priority::High),
            "normal" => Some(Priority::Normal),
            "low" => Some(Priority::Low),
            _ => None,
        }
    }
}

pub(crate) struct EventHandler {
    pub resource: ResourceId,
    pub event: String,
    pub element: ElementId,
    pub func: Function,
    /// Lua function identity (Value::to_pointer) for duplicate/removal matching.
    pub fn_key: usize,
    pub propagate: bool,
    pub priority: Priority,
    pub seq: u64,
}

pub(crate) struct CommandHandler {
    pub resource: ResourceId,
    pub name: String,
    pub func: Function,
    pub fn_key: usize,
    pub case_sensitive: bool,
    pub priority: Priority,
    pub seq: u64,
}

/// A command the server's console hands to a resource: `name args...` on a line the core does not know.
pub(crate) struct ConsoleCommand {
    pub resource: ResourceId,
    pub name: String,
    pub func: Function,
    /// The right that lets an issuer run it, `"<resource>:<right>"`; None: only the local console and holders of `"*"`.
    pub right: Option<String>,
}

/// The request being handled (ADR 0132 §Issuers): who made it and when. Its serial tells it from every other request, so
/// an issuer kept past its request finds the binding changed.
#[derive(Debug, Clone)]
pub(crate) struct IssuerBinding {
    pub serial: u64,
    pub issuer: crate::sdk::Issuer,
    /// The step time of the request.
    pub at: std::time::Instant,
}

/// An exported function: holds the target VM's `Lua` and `Function` so another VM can call it directly (owned handles
/// stay valid while the record lives and keep the VM alive; `purge_resource` breaks the cycle on stop). `watchdog` is the
/// target's own, armed around the call.
pub(crate) struct ExportEntry {
    pub resource: ResourceId,
    /// Owning resource's name — the key a `dlmp.import("<name>")` proxy resolves
    /// against (the per-VM binding sees the registry, not the host's id->name map).
    pub resource_name: String,
    pub name: String,
    pub lua: Lua,
    pub func: Function,
    pub watchdog: Watchdog,
}

/// What the other resources' calls check of a running resource's manifest: a resource it depends on may import it
/// (ADR 0027), and its dependents subscribe to the events it declares (ADR 0129).
pub(crate) struct RunningResource {
    pub resource: ResourceId,
    pub name: String,
    pub dependencies: Vec<String>,
    pub events: Vec<String>,
    /// The short names of the rights it checks (ADR 0132).
    pub rights: Vec<String>,
}

/// Resolved export target: VM, function, watchdog (cheap handles).
pub(crate) struct ExportTarget {
    pub lua: Lua,
    pub func: Function,
    pub watchdog: Watchdog,
}

/// A dialog a resource showed: its callback waits for the answer.
pub(crate) struct MenuEntry {
    pub resource: ResourceId,
    pub player: PlayerId,
    pub menu: MenuId,
    pub on_hover: Option<Function>,
    pub on_select: Option<Function>,
    pub on_close: Option<Function>,
}

/// A view a resource opened: its handle, passed to every callback, and the callbacks.
pub(crate) struct ViewEntry {
    pub resource: ResourceId,
    pub player: PlayerId,
    pub view: ViewId,
    pub handle: AnyUserData,
    pub on_ready: Option<Function>,
    pub on_action: Option<Function>,
    pub on_close: Option<Function>,
}

/// A web auth ticket the auth resource issued: its callback waits for the assertion that spends it (ADR 0055).
pub(crate) struct WebAuthEntry {
    pub resource: ResourceId,
    pub player: PlayerId,
    pub token: u32,
    pub callback: Function,
}

/// An offer a resource showed: its callback waits for the answer or the timeout.
pub(crate) struct OfferEntry {
    pub resource: ResourceId,
    pub player: PlayerId,
    pub offer: OfferId,
    pub on_answer: Option<Function>,
}

/// A move to another server a resource offered: its callback waits for the player's answer (ADR 0125).
pub(crate) struct RedirectEntry {
    pub resource: ResourceId,
    pub player: PlayerId,
    pub redirect: RedirectId,
    pub on_answer: Option<Function>,
}

pub(crate) struct DialogEntry {
    pub resource: ResourceId,
    pub player: PlayerId,
    pub dialog: DialogId,
    pub func: Function,
}

/// State shared between the registry entry and the Lua timer handle, so the handle needs no registry borrow mid-tick.
#[derive(Debug)]
pub(crate) struct TimerControl {
    pub interval: Duration,
    pub cancelled: Cell<bool>,
    pub active: Cell<bool>,
    pub next_due: Cell<Instant>,
    /// The time the timer had left when it was paused; None while it runs.
    pub paused_left: Cell<Option<Duration>>,
    /// Runs left; None = infinite (`repeats=0`).
    pub remaining: Cell<Option<u32>>,
}

impl TimerControl {
    /// A running timer first due one `interval` after `now`, for `remaining` runs.
    pub(crate) fn new(now: Instant, interval: Duration, remaining: Option<u32>) -> TimerControl {
        TimerControl {
            interval,
            cancelled: Cell::new(false),
            active: Cell::new(true),
            next_due: Cell::new(now + interval),
            paused_left: Cell::new(None),
            remaining: Cell::new(remaining),
        }
    }

    /// Counts a run at `now`: the last one ends the timer, any other is followed by the next one `interval` later.
    pub(crate) fn count_run(&self, now: Instant) {
        let left = self.remaining.get().map(|n| n.saturating_sub(1));
        self.remaining.set(left);
        if left == Some(0) {
            self.active.set(false);
        } else {
            self.next_due.set(now + self.interval);
        }
    }

    /// Not yet past its last run and not cancelled; a paused timer is alive.
    pub(crate) fn alive(&self) -> bool {
        self.active.get() && !self.cancelled.get()
    }

    /// When the timer runs next; None once it ended or while it is paused.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        (self.alive() && self.paused_left.get().is_none()).then(|| self.next_due.get())
    }

    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.deadline().is_some_and(|due| due <= now)
    }
}

pub(crate) struct TimerEntry {
    pub resource: ResourceId,
    pub func: Function,
    pub args: Vec<Value>,
    pub control: Rc<TimerControl>,
}

/// Opaque Lua handle over a timer: `cancel`, `is_active`, `remaining_ms`, `reset`, `pause`, `resume`, `is_paused`.
pub(crate) struct LuaTimer {
    pub control: Rc<TimerControl>,
    pub ctx: SharedDispatch,
}

const TIMER_ENDED: &str = "the timer has ended";

impl LuaTimer {
    // The step time the handle counts from, as the timer itself does (ADR 0046).
    fn now(&self) -> mlua::Result<Instant> {
        self.ctx
            .borrow()
            .now
            .ok_or_else(|| mlua::Error::RuntimeError("a timer call before the first server step".into()))
    }
}

impl UserData for LuaTimer {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("cancel", |_, this, ()| {
            this.control.cancelled.set(true);
            this.control.active.set(false);
            Ok(())
        });
        methods.add_method("is_active", |_, this, ()| Ok(this.control.alive()));
        methods.add_method("remaining_ms", |_, this, ()| {
            if !this.control.alive() {
                return Ok(0);
            }
            let left = match this.control.paused_left.get() {
                Some(left) => left,
                None => this.control.next_due.get().saturating_duration_since(this.now()?),
            };
            Ok(u64::try_from(left.as_millis()).unwrap_or(u64::MAX))
        });
        methods.add_method("reset", |lua, this, ()| {
            if !this.control.alive() {
                return fail(lua, TIMER_ENDED);
            }
            match this.control.paused_left.get() {
                Some(_) => this.control.paused_left.set(Some(this.control.interval)),
                None => this.control.next_due.set(this.now()? + this.control.interval),
            }
            Ok(ok_true())
        });
        methods.add_method("pause", |lua, this, ()| {
            if !this.control.alive() {
                return fail(lua, TIMER_ENDED);
            }
            if this.control.paused_left.get().is_none() {
                let left = this.control.next_due.get().saturating_duration_since(this.now()?);
                this.control.paused_left.set(Some(left));
            }
            Ok(ok_true())
        });
        methods.add_method("resume", |lua, this, ()| {
            if !this.control.alive() {
                return fail(lua, TIMER_ENDED);
            }
            if let Some(left) = this.control.paused_left.get() {
                this.control.next_due.set(this.now()? + left);
                this.control.paused_left.set(None);
            }
            Ok(ok_true())
        });
        methods.add_method("is_paused", |_, this, ()| {
            Ok(this.control.alive() && this.control.paused_left.get().is_some())
        });
    }
}

/// A task waiting in `dlmp.sleep` until the step time reaches `due`; the ticket resumes it (ADR 0068).
pub(crate) struct SleepCall {
    pub ticket: u64,
    pub resource: ResourceId,
    pub due: Instant,
}

/// The events a stopping resource raised in its `resource_stop`, waiting for that handler to return (ADR 0129).
pub(crate) struct StopEvents {
    pub publisher: ResourceId,
    /// Full names and the arguments copied out of the publisher.
    pub queue: Vec<(String, Vec<super::marshal::Owned>)>,
    /// What the queued arguments may still weigh (`marshal::weight`).
    pub weight_left: usize,
}

impl StopEvents {
    pub(crate) fn new(publisher: ResourceId) -> Self {
        StopEvents {
            publisher,
            queue: Vec::new(),
            weight_left: super::marshal::MAX_COPY_BYTES,
        }
    }
}

/// The server's name and slot count from its config, as `dlmp.server_name` and `dlmp.max_players` report them.
pub(crate) struct ServerDetails {
    pub name: String,
    pub max_players: usize,
}

impl Default for ServerDetails {
    fn default() -> Self {
        let config = crate::config::ServerConfig::default();
        ServerDetails {
            name: config.name,
            max_players: config.max_players,
        }
    }
}

/// A queued `dlmp.db` request and the callback its answer goes to; none for a write whose result nobody waits for.
pub(crate) struct StorageCall {
    pub ticket: u64,
    pub resource: ResourceId,
    /// For the log line of a failed write that outlived its resource.
    pub resource_name: String,
    pub callback: Option<Function>,
}

/// A running `dlmp.http` request and the callback its answer goes to; none for a task's request or one nobody waits for.
pub(crate) struct HttpCall {
    pub ticket: u64,
    pub resource: ResourceId,
    pub resource_name: String,
    /// For the log line of a failure nobody waits for; the URL's path and query may hold secrets.
    pub host: String,
    pub callback: Option<Function>,
    pub abort: tokio::task::AbortHandle,
}

/// A `dlmp.reload_models` call: the resource whose models are read again (ADR 0074) and the callback the end goes to.
pub(crate) struct ModelReloadCall {
    pub ticket: u64,
    pub resource: ResourceId,
    pub target: String,
    pub callback: Option<Function>,
    /// The server loop began reading the models.
    pub begun: bool,
}

/// A password job waiting for the worker's answer.
pub(crate) struct SecretCall {
    pub ticket: u64,
    pub resource: ResourceId,
    pub callback: Function,
    /// The address whose share the job counts toward, None for a job no connection asked for.
    pub address: Option<std::net::IpAddr>,
}

#[derive(Default)]
pub(crate) struct Registries {
    pub events: Vec<EventHandler>,
    pub commands: Vec<CommandHandler>,
    pub console_commands: Vec<ConsoleCommand>,
    pub timers: Vec<TimerEntry>,
    /// Entities the resources created; a stop removes the ones still alive.
    pub owned: Ownership,
    /// Resources that set a player's voice distance: a stop puts the default back where it set the value last.
    pub voice_distance_writers: Vec<ResourceId>,
    /// Resources that set a model's draw distance: a stop gives the models it holds the game's distance back.
    pub draw_distance_writers: Vec<ResourceId>,
    /// Resources that set a model's handling profile: a stop takes away the profiles it set.
    pub handling_writers: Vec<ResourceId>,
    /// Resources that set hours of a model: a stop takes away the hours they set.
    pub hours_writers: Vec<ResourceId>,
    /// Resources that set physical properties of a model: a stop takes away the properties they set.
    pub physics_writers: Vec<ResourceId>,
    /// Resources that set properties of a surface: a stop takes away the properties they set.
    pub surface_writers: Vec<ResourceId>,
    /// Edit sessions and the resource that opened each. One per player: an entry of a departed player is replaced when
    /// its id opens a new one, and its stop ends only a session the core still holds.
    pub edit_sessions: Vec<(ResourceId, PlayerId)>,
    /// Dialogs waiting for an answer. An entry whose dialog is no longer open is dropped on the next show.
    pub dialogs: Vec<DialogEntry>,
    pub menus: Vec<MenuEntry>,
    pub offers: Vec<OfferEntry>,
    /// Moves waiting for an answer. An entry whose move was replaced or whose player left is dropped on the next move.
    pub redirects: Vec<RedirectEntry>,
    /// Views the resource opened. An entry whose view closed without a callback is dropped on the next open.
    pub views: Vec<ViewEntry>,
    /// Resources whose client files are announced; a stop takes them back.
    pub client_resources: Vec<(ResourceId, String)>,
    /// Passive tables the resource showed, as (resource, player, table). An entry whose table is gone is dropped on the
    /// next show.
    pub passive_tables: Vec<(ResourceId, PlayerId, DialogId)>,
    /// The resource whose `set_ui_theme` holds the built-in UI theme; its stop puts the default back.
    pub ui_theme_owner: Option<ResourceId>,
    /// The mode text the server query reports and the resource that set it last; its stop clears the text.
    pub mode_text: Option<(ResourceId, String)>,
    /// The map text the server query reports and the resource that set it last; its stop clears the text.
    pub map_text: Option<(ResourceId, String)>,
    /// Resources that wrote to the HUD: a stop takes down the entries still theirs.
    pub hud_writers: Vec<ResourceId>,
    /// Resources that created effects: a stop removes the ones still playing.
    pub effect_owners: Vec<ResourceId>,
    /// Input actions declared through `dlmp.register_action`; taken back from every client on stop.
    pub owned_actions: Vec<(ResourceId, String)>,
    /// Platform actions whose default key a resource holds moved; a stop puts the stock key back.
    pub owned_platform_keys: Vec<(ResourceId, PlatformAction)>,
    /// Functions resources expose to each other, resolved from the
    /// manifest `exports` list right after a resource's scripts run.
    pub exports: Vec<ExportEntry>,
    /// The manifests of the running resources, from the end of their load on.
    pub running: Vec<RunningResource>,
    /// Storage requests waiting for their answer. A stop drops the ones with a callback, which never runs; a write
    /// nobody waits for stays, so its failure is still logged.
    pub storage_calls: Vec<StorageCall>,
    /// The latest web auth ticket of each waiting connection, by the auth resource.
    pub web_auth: Vec<WebAuthEntry>,
    /// The ticket of the latest storage, HTTP or sleep request: one sequence, so a task waits on a ticket nothing else
    /// answers.
    pub next_ticket: u64,
    /// The server's HTTP client; None on a host that was given none.
    pub http: Option<std::sync::Arc<crate::fetch::Fetcher>>,
    /// HTTP requests waiting for their answer; a stop aborts its resource's, and their callbacks never run.
    pub http_calls: Vec<HttpCall>,
    /// Model reloads waiting to begin or for their end; a stop drops its resource's, and their callbacks never run.
    pub model_reloads: Vec<ModelReloadCall>,
    /// The server's secret primitives; None on a host that was given none.
    pub secrets: Option<std::sync::Arc<crate::secrets::Secrets>>,
    /// Password jobs waiting for their answer; a stop drops its resource's, and their callbacks never run.
    pub secret_calls: Vec<SecretCall>,
    pub next_secret_ticket: u64,
    /// The address of the auth request being dispatched, for the share of its password jobs.
    pub auth_address: Option<std::net::IpAddr>,
    /// Tasks waiting for an answer (ADR 0068). A stop drops its resource's; they never resume.
    pub tasks: Vec<super::tasks::TaskEntry>,
    /// The resources of the tasks that run now, the innermost last: each will wait or end, so it counts toward
    /// `MAX_TASKS` as a waiting one does.
    pub running_tasks: Vec<super::ResourceId>,
    /// The resource whose task started now signs a waiting connection in, and that connection: set while `player_auth`
    /// runs and while a task of that connection runs. A task another resource starts meanwhile, through an export,
    /// signs nothing in.
    pub task_binding: Option<(ResourceId, super::tasks::PendingKey)>,
    /// The resource whose handler, or whose task the handler started, handles a request now, and that request: what
    /// `dlmp.issuer()` returns in that resource.
    pub issuer_binding: Option<(ResourceId, IssuerBinding)>,
    pub next_issuer_serial: u64,
    /// Tasks waiting in `dlmp.sleep`; a stop drops its resource's with the tasks.
    pub sleeps: Vec<SleepCall>,
    /// The server's name and slots, set once before the resources start.
    pub server: ServerDetails,
    /// The events of the resources whose `resource_stop` runs, the innermost stop last.
    pub stop_events: Vec<StopEvents>,
    seq: u64,
}

impl Registries {
    /// Global registration order: the deterministic tiebreak inside a priority level.
    pub(crate) fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// Whether `resource` runs and lists `dependency` in its `[server] dependencies`.
    pub(crate) fn depends_on(&self, resource: &str, dependency: &str) -> bool {
        self.running
            .iter()
            .any(|r| r.name == resource && r.dependencies.iter().any(|d| d == dependency))
    }

    /// Whether the running resource `resource` declares the right `right`; None while it does not run.
    pub(crate) fn declares_right(&self, resource: &str, right: &str) -> Option<bool> {
        self.running
            .iter()
            .find(|r| r.name == resource)
            .map(|r| r.rights.iter().any(|e| e == right))
    }

    /// Whether the running resource `resource` declares the event `event`; None while it does not run.
    pub(crate) fn declares_event(&self, resource: &str, event: &str) -> Option<bool> {
        self.running
            .iter()
            .find(|r| r.name == resource)
            .map(|r| r.events.iter().any(|e| e == event))
    }

    /// Export lookup by (resource, function) name; lazy, so a handle heals after the target reloads.
    pub(crate) fn find_export(&self, resource: &str, func: &str) -> Option<ExportTarget> {
        self.exports
            .iter()
            .find(|e| e.name == func && e.resource_name == resource)
            .map(|e| ExportTarget {
                lua: e.lua.clone(),
                func: e.func.clone(),
                watchdog: e.watchdog.clone(),
            })
    }

    pub(crate) fn offers_of(&self, id: ResourceId) -> Vec<(PlayerId, OfferId)> {
        self.offers
            .iter()
            .filter(|o| o.resource == id)
            .map(|o| (o.player, o.offer))
            .collect()
    }

    pub(crate) fn edit_sessions_of(&self, id: ResourceId) -> Vec<PlayerId> {
        self.edit_sessions
            .iter()
            .filter(|(r, _)| *r == id)
            .map(|(_, p)| *p)
            .collect()
    }

    /// Dialogs the resource is waiting on, as (player, dialog).
    pub(crate) fn views_of(&self, id: ResourceId) -> Vec<(PlayerId, ViewId)> {
        self.views
            .iter()
            .filter(|v| v.resource == id)
            .map(|v| (v.player, v.view))
            .collect()
    }

    pub(crate) fn dialogs_of(&self, id: ResourceId) -> Vec<(PlayerId, DialogId)> {
        self.dialogs
            .iter()
            .filter(|d| d.resource == id)
            .map(|d| (d.player, d.dialog))
            .collect()
    }

    /// Passive tables the resource showed, as (player, table).
    pub(crate) fn menus_of(&self, id: ResourceId) -> Vec<(PlayerId, MenuId)> {
        self.menus
            .iter()
            .filter(|m| m.resource == id)
            .map(|m| (m.player, m.menu))
            .collect()
    }

    pub(crate) fn passive_tables_of(&self, id: ResourceId) -> Vec<(PlayerId, DialogId)> {
        self.passive_tables
            .iter()
            .filter(|(r, _, _)| *r == id)
            .map(|&(_, player, table)| (player, table))
            .collect()
    }

    /// Input actions the resource declared.
    pub(crate) fn owned_actions_of(&self, id: ResourceId) -> Vec<String> {
        self.owned_actions
            .iter()
            .filter(|(r, _)| *r == id)
            .map(|(_, name)| name.clone())
            .collect()
    }

    /// Platform actions whose key the resource holds moved.
    pub(crate) fn owned_platform_keys_of(&self, id: ResourceId) -> Vec<PlatformAction> {
        self.owned_platform_keys
            .iter()
            .filter(|(r, _)| *r == id)
            .map(|(_, action)| *action)
            .collect()
    }

    /// Whether a resource other than `id` holds the key of `action`.
    pub(crate) fn platform_key_held_by_other(&self, id: ResourceId, action: PlatformAction) -> bool {
        self.owned_platform_keys.iter().any(|(r, a)| *r != id && *a == action)
    }

    /// Whether the resource holds anything server-owned (entities, the UI theme) that a stop must undo.
    pub(crate) fn owns_entities(&self, id: ResourceId) -> bool {
        self.owned.holds_any(id)
            || self.offers.iter().any(|o| o.resource == id)
            || self.voice_distance_writers.contains(&id)
            || self.draw_distance_writers.contains(&id)
            || self.handling_writers.contains(&id)
            || self.hours_writers.contains(&id)
            || self.physics_writers.contains(&id)
            || self.surface_writers.contains(&id)
            || self.edit_sessions.iter().any(|(r, _)| *r == id)
            || self.dialogs.iter().any(|d| d.resource == id)
            || self.menus.iter().any(|m| m.resource == id)
            || self.views.iter().any(|v| v.resource == id)
            || self.client_resources.iter().any(|(r, _)| *r == id)
            || self.ui_theme_owner == Some(id)
            || self.hud_writers.contains(&id)
            || self.effect_owners.contains(&id)
            || self.owned_actions.iter().any(|(r, _)| *r == id)
            || self.owned_platform_keys.iter().any(|(r, _)| *r == id)
    }

    /// Revokes commands, then handlers, then timers; owner records drop too (the entities themselves are removed
    /// through the facade beforehand).
    pub(crate) fn purge_resource(&mut self, id: ResourceId) {
        self.commands.retain(|c| c.resource != id);
        self.console_commands.retain(|c| c.resource != id);
        self.events.retain(|e| e.resource != id);
        self.timers.retain(|t| {
            if t.resource == id {
                t.control.cancelled.set(true);
                t.control.active.set(false);
                false
            } else {
                true
            }
        });
        self.owned.release_all(id);
        self.offers.retain(|o| o.resource != id);
        self.redirects.retain(|r| r.resource != id);
        self.voice_distance_writers.retain(|r| *r != id);
        self.draw_distance_writers.retain(|r| *r != id);
        self.handling_writers.retain(|r| *r != id);
        self.hours_writers.retain(|r| *r != id);
        self.physics_writers.retain(|r| *r != id);
        self.surface_writers.retain(|r| *r != id);
        self.edit_sessions.retain(|(r, _)| *r != id);
        self.dialogs.retain(|d| d.resource != id);
        self.menus.retain(|m| m.resource != id);
        self.views.retain(|v| v.resource != id);
        self.client_resources.retain(|(r, _)| *r != id);
        self.owned_actions.retain(|(r, _)| *r != id);
        self.owned_platform_keys.retain(|(r, _)| *r != id);
        self.hud_writers.retain(|r| *r != id);
        self.effect_owners.retain(|r| *r != id);
        if self.ui_theme_owner == Some(id) {
            self.ui_theme_owner = None;
        }
        for text in [&mut self.mode_text, &mut self.map_text] {
            if text.as_ref().is_some_and(|(owner, _)| *owner == id) {
                *text = None;
            }
        }
        // Dropping the export records releases this resource's `Lua`+`Function`
        // clones, breaking the refcount cycle that kept its VM alive.
        self.exports.retain(|e| e.resource != id);
        self.running.retain(|r| r.resource != id);
        self.storage_calls.retain(|c| c.resource != id || c.callback.is_none());
        self.web_auth.retain(|w| w.resource != id);
        self.secret_calls.retain(|c| c.resource != id);
        self.http_calls.retain(|c| {
            if c.resource == id {
                c.abort.abort();
            }
            c.resource != id
        });
        self.tasks.retain(|t| t.resource != id);
        self.sleeps.retain(|s| s.resource != id);
        self.model_reloads.retain(|c| c.resource != id);
    }
}
