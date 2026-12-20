//! Lua resource runtime: `ResourceHost` runs one sandboxed Lua 5.4 VM per resource
//! with resource-owned event/command/timer registries, and dispatches the game event stream (ADR 0048) into built-in
//! events and the command registry. Lua never sees `Session`, `Roster`, transport or protocol types; it acts through `ServerApi` only.
//! Single-threaded: `mlua` without `send`, and no Lua call crosses an `.await`.

mod actions;
mod args;
mod bindings;
mod calendar;
mod dispatch;
mod elements;
mod encoding;
mod events;
pub(crate) mod files;
mod handles;
mod host;
pub(crate) mod json;
mod lua_time;
mod manifest;
mod marshal;
mod ownership;
mod patterns;
mod registry;
mod settings;
mod stdlib;
mod tasks;

#[cfg(test)]
mod tests;

/// The log target of an error that escaped a resource's Lua code; the developer kit tells script errors apart by it.
pub const SCRIPT_ERRORS: &str = "lua";

/// The models the resource at `dir` declares in its manifest: name and mesh file, relative to `dir`.
pub(crate) fn declared_models(dir: &Path) -> Result<Vec<(String, String)>, ResourceError> {
    Ok(manifest::load(dir)?
        .models
        .into_iter()
        .map(|(name, model)| (name, model.mesh))
        .collect())
}

use std::cell::RefCell;
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use mlua::{IntoLua, IntoLuaMulti, Lua, LuaOptions, MultiValue, StdLib, Table, Value};
use tracing::{info, warn};

use crate::client_files::{ClientFileStore, ClientResource};
use crate::event::{
    AuthIdentityEvent, AuthRequestEvent, PendingAuthEvent, PendingDisconnect, PendingEnd, ViewActionEvent, ViewClosed,
    ViewReady,
};
use crate::sdk::ViewValue;
use crate::sdk::{
    CheckpointEvent, ColshapeEntity, ColshapeEvent, DialogResponse, PLAYER_KEY_NAMES, PickupBehavior, PickupInteracted,
    PlayerId, PlayerInteriorChange, PlayerKeyChange, PlayerRemoteExit, PlayerStateChange, PlayerStreamChange,
    PlayerSuspicion, PlayerVehicleChange, PlayerWeaponFire, RemoteEnterRequest, RemoteExitReason,
    SatchelDetonateRequest, ServerApi, ShotTarget, SpectateLoss, SpectateTarget, StealthKillRequest,
    TrailerHitchRequest, TrailerUnhitch, VehicleControlRequest, VehicleDamageChange, VehicleDeath, VehicleDeathCause,
    VehicleEnterRequest, VehicleId, VehicleJackRequest, VehicleParam, VehicleSyncerChange, WinchLiftRequest,
    WinchRelease, WorldMarkerEvent,
};
use crate::sdk::{
    EditEntity, EditEvent, EditEventKind, MenuEvent, MenuEventKind, ObjectId, OfferAnswer, OfferEvent, PickupId,
    StudioEvent, StudioValueArg,
};
use crate::session::Send;
use crate::storage::{Completion, Migration, Reply, Storage};
use bindings::REFUSABLE_EVENTS;
use dispatch::{SharedDispatch, Watchdog};
use elements::{ElementId, LuaElement, is_ancestor};
use handles::{
    LuaAuthRequest, LuaCheckpoint, LuaColshape, LuaGangZone, LuaObject, LuaPending, LuaPickup, LuaPlayer, LuaVehicle,
    LuaWorldMarker, PlayerArg,
};
use lua_time::{Call, CallKind, LuaClock};
use registry::{Registries, SharedRegistries};

/// Opaque identity of a loaded resource. Not reused within a host's lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceId(pub u32);

#[derive(Debug)]
pub enum ResourceError {
    Manifest(String),
    Io(String),
    Script(String),
    UnknownResource,
    DuplicateName(String),
    /// The operation must run under `with_api` (the resource owns server
    /// entities that can only be removed through the facade).
    NoDispatchContext,
    /// A required dependency is not running. Startup is fail-closed:
    /// the dependent never starts.
    MissingDependency {
        resource: String,
        dependency: String,
    },
    /// The declared dependencies form a cycle; no start order exists.
    DependencyCycle(Vec<String>),
    /// A `resource.toml` `exports` name did not resolve to a global function
    /// after the scripts ran.
    MissingExport {
        resource: String,
        export: String,
    },
    /// The resource has no on-disk directory to reload from (e.g. started from
    /// in-memory scripts by a test).
    NotReloadable,
    /// Its storage namespace did not open or a migration failed (ADR 0054).
    Storage(String),
    /// The operator's values of its settings did not read or do not fit what it declares (ADR 0130).
    Settings(String),
}

impl std::fmt::Display for ResourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResourceError::Manifest(m) => write!(f, "manifest: {m}"),
            ResourceError::Io(m) => write!(f, "io: {m}"),
            ResourceError::Script(m) => write!(f, "script: {m}"),
            ResourceError::UnknownResource => write!(f, "unknown resource"),
            ResourceError::DuplicateName(n) => write!(f, "resource '{n}' is already loaded"),
            ResourceError::NoDispatchContext => {
                write!(
                    f,
                    "requires an active dispatch context (the resource owns server entities)"
                )
            }
            ResourceError::MissingDependency { resource, dependency } => {
                write!(f, "resource '{resource}' requires '{dependency}', which is not running")
            }
            ResourceError::DependencyCycle(names) => {
                write!(f, "dependency cycle among resources: {}", names.join(", "))
            }
            ResourceError::MissingExport { resource, export } => {
                write!(
                    f,
                    "resource '{resource}' declares export '{export}' but no such global function exists after load"
                )
            }
            ResourceError::NotReloadable => write!(f, "resource has no on-disk directory to reload from"),
            ResourceError::Storage(m) => write!(f, "storage: {m}"),
            ResourceError::Settings(m) => write!(f, "settings: {m}"),
        }
    }
}

impl std::error::Error for ResourceError {}

struct ResourceEntry {
    id: ResourceId,
    name: String,
    lua: Lua,
    running: bool,
    /// Per-VM callback deadline; the VM instruction hook enforces it.
    watchdog: Watchdog,
    /// Required dependency names; drives the stop-with-dependents warning.
    dependencies: Vec<String>,
    /// Source directory for reload; `None` when started from in-memory scripts (tests).
    dir: Option<PathBuf>,
}

/// Non-script start inputs: required dependencies, export names, on-disk directory (for reload). Empty for in-memory
/// tests.
#[derive(Default)]
struct StartSpec {
    dependencies: Vec<String>,
    exports: Vec<String>,
    /// The short names of the events it raises (ADR 0129).
    events: Vec<String>,
    /// The short names of the rights it checks (ADR 0132).
    rights: Vec<String>,
    dir: Option<PathBuf>,
    client: Option<ClientResource>,
    /// The migrations of a resource with `[storage]`.
    storage: Option<Vec<Migration>>,
    /// The values its settings take in this run (ADR 0130).
    settings: std::collections::BTreeMap<String, settings::Value>,
}

/// A resource read from disk and checked, ready to start (`ResourceHost::prepare`); it holds no Lua, so it may be made on
/// another thread.
pub struct Prepared {
    name: String,
    scripts: Vec<(String, String)>,
    spec: StartSpec,
}

/// A running resource's models read and compiled again off the loop, and its client files with them
/// (`ResourceHost::prepare_models`), for `ResourceHost::reload_models_prepared` (ADR 0074).
pub struct PreparedModels {
    name: String,
    /// The running client files they were made from: they go in only in place of these.
    base: std::sync::Arc<ClientResource>,
    reloaded: ClientResource,
    /// The models whose file or material names changed.
    changed: Vec<String>,
}

/// What `ResourceHost::prepare` takes from the host, so it may run on another thread.
#[derive(Debug, Clone, Default)]
pub struct PrepareOptions {
    /// The backend whose migrations a resource with `[storage]` runs; None on a server without storage.
    pub storage_backend: Option<&'static str>,
    /// Where compiled model images are kept between starts; None compiles every image.
    pub image_cache: Option<PathBuf>,
    /// The server config whose `[resources.settings]` gives the operator's values of resource settings (ADR 0130); None
    /// starts every resource with its defaults.
    pub settings_file: Option<PathBuf>,
}

/// What the handlers of a refusable event decided; `reason` is the first one a refusing handler gave.
#[derive(Debug, Default)]
pub struct Refusal {
    pub refused: bool,
    pub reason: Option<String>,
    /// A handler failed (an error or the time guard), which refuses too.
    pub failed: bool,
}

// What the connections are told when the auth resource fails them (ADR 0052): within `KICK_REASON_LEN`.
const AUTH_FAILED_TEXT: &str = "Login failed.";
const AUTH_STOPPED_TEXT: &str = "The server's login stopped.";

/// A resource visible to the operator: whether it is running now (`Running`) or
/// merely installed on disk (`Installed`, startable on demand).
#[derive(Debug, Clone)]
pub struct ResourceListing {
    pub name: String,
    pub running: bool,
}

pub struct ResourceHost {
    registries: SharedRegistries,
    /// Scoped `ServerApi` access + outgoing `Send` collection for Lua bindings.
    dispatch: SharedDispatch,
    resources: Vec<ResourceEntry>,
    next_id: u32,
    /// What the HTTP endpoint serves: the client files of the running resources.
    client_store: ClientFileStore,
    /// Of client-file runs: a reload announces a new one, so a client never mixes files of two.
    next_generation: u32,
    /// The resource that decides who gets in (the config's `[auth] resource`); None is guest mode (ADR 0052).
    auth_resource: Option<String>,
    /// Where compiled model images are kept between starts (ADR 0074); None compiles every image at every start.
    image_cache: Option<PathBuf>,
    /// The server config each start reads the operator's values of the resource's settings from (ADR 0130).
    settings_file: Option<PathBuf>,
    /// The resources' Lua time since the last `perf` report.
    lua_clock: LuaClock,
    /// Last field: dropped after the VMs, it waits for the writes they queued.
    storage: Option<Storage>,
}

impl Default for ResourceHost {
    fn default() -> Self {
        Self::new()
    }
}

/// What the callback context is made of, once per VM: the `dlmp` table the bindings made, its keys, the resource's own
/// element, its watchdog and the names of the events the VM heard so far. The context is written raw into that table,
/// never through the globals or a metamethod: both are the resource's to change, and code they would run here has no
/// time limit.
struct ContextValues {
    dlmp: Table,
    event_name: mlua::LuaString,
    source: mlua::LuaString,
    this_resource: mlua::LuaString,
    resource: Value,
    resource_name: String,
    watchdog: Watchdog,
    events: RefCell<HashMap<String, mlua::LuaString>>,
}

impl ContextValues {
    fn event(&self, lua: &Lua, event: &str) -> mlua::Result<mlua::LuaString> {
        if let Some(name) = self.events.borrow().get(event) {
            return Ok(name.clone());
        }
        let name = lua.create_string(event)?;
        self.events.borrow_mut().insert(event.to_owned(), name.clone());
        Ok(name)
    }
}

/// Keeps the `dlmp` table of resource `rid` for its callback context. The bindings call it once, as they install it.
fn install_context(lua: &Lua, rid: ResourceId, name: &str, dlmp: &Table, watchdog: &Watchdog) -> mlua::Result<()> {
    let values = ContextValues {
        dlmp: dlmp.clone(),
        event_name: lua.create_string("event_name")?,
        source: lua.create_string("source")?,
        this_resource: lua.create_string("this_resource")?,
        resource: LuaElement(ElementId::Resource(rid)).into_lua(lua)?,
        resource_name: name.to_string(),
        watchdog: watchdog.clone(),
        events: RefCell::default(),
    };
    lua.set_app_data(values);
    Ok(())
}

/// The name of the resource whose VM this is: the one a call from Lua comes from.
pub(crate) fn this_resource_name(lua: &Lua) -> mlua::Result<String> {
    lua.app_data_ref::<ContextValues>()
        .map(|values| values.resource_name.clone())
        .ok_or_else(|| mlua::Error::RuntimeError("callback context values are missing".into()))
}

/// The watchdog of the resource whose VM this is: the time limit a call into it from another resource runs under.
fn vm_watchdog(lua: &Lua) -> mlua::Result<Watchdog> {
    lua.app_data_ref::<ContextValues>()
        .map(|values| values.watchdog.clone())
        .ok_or_else(|| mlua::Error::RuntimeError("callback context values are missing".into()))
}

/// The callback context of a VM that another resource calls into (an export, an event between resources): set on
/// `enter`, with the VM's own resource as `dlmp.this_resource`, and the context it replaced put back on drop, since the
/// VM may be inside a callback of its own.
struct NestedContext {
    dlmp: Table,
    event_name: Value,
    source: Value,
    this_resource: Value,
}

impl NestedContext {
    // Raw, on the table the bindings installed: this runs outside the callee's time limit, where no code of the
    // resource may run.
    fn enter(lua: &Lua, event: Option<&str>, source: Option<ElementId>) -> mlua::Result<NestedContext> {
        let values = lua
            .app_data_ref::<ContextValues>()
            .ok_or_else(|| mlua::Error::RuntimeError("callback context values are missing".into()))?;
        let saved = NestedContext {
            dlmp: values.dlmp.clone(),
            event_name: values.dlmp.raw_get(&values.event_name)?,
            source: values.dlmp.raw_get(&values.source)?,
            this_resource: values.dlmp.raw_get(&values.this_resource)?,
        };
        let event = event.map(|e| values.event(lua, e)).transpose()?;
        values.dlmp.raw_set(&values.event_name, event)?;
        values.dlmp.raw_set(&values.source, source.map(LuaElement))?;
        values.dlmp.raw_set(&values.this_resource, &values.resource)?;
        Ok(saved)
    }
}

impl Drop for NestedContext {
    fn drop(&mut self) {
        let _ = self.dlmp.raw_set("event_name", self.event_name.clone());
        let _ = self.dlmp.raw_set("source", self.source.clone());
        let _ = self.dlmp.raw_set("this_resource", self.this_resource.clone());
    }
}

/// Exposes the callback context for the duration of a dispatch:
/// `dlmp.event_name`, `dlmp.source`, `dlmp.this_resource`.
fn set_context(lua: &Lua, event: Option<&str>, source: Option<ElementId>) {
    let Some(values) = lua.app_data_ref::<ContextValues>() else {
        return;
    };
    let event = event.and_then(|e| values.event(lua, e).ok());
    let _ = values.dlmp.raw_set(&values.event_name, event);
    let _ = values.dlmp.raw_set(&values.source, source.map(LuaElement));
    let _ = values.dlmp.raw_set(&values.this_resource, &values.resource);
}

fn clear_context(lua: &Lua) {
    let Some(values) = lua.app_data_ref::<ContextValues>() else {
        return;
    };
    let _ = values.dlmp.raw_set(&values.event_name, Value::Nil);
    let _ = values.dlmp.raw_set(&values.source, Value::Nil);
    let _ = values.dlmp.raw_set(&values.this_resource, Value::Nil);
}
