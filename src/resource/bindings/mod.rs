//! Per-VM `dlmp` namespace and sandbox: registration (events, commands), timers, and typed wrappers over `ServerApi`
//! reached through the scoped dispatch context, plus lookups (`dlmp.players()`, `dlmp.get_player(id)`). Semantic failures
//! return `nil, err`; malformed arguments raise Lua errors. `ServerApi` validation stays authoritative.

mod body;
mod dialogs;
mod editing;
mod elements;
mod http;
mod hud;
mod input;
mod lists;
mod players;
pub(crate) mod resource_events;
pub(crate) mod roles;
mod scenario;
mod secrets;
mod server;
mod settings;
mod storage;
mod vehicles;
mod views;
mod voice;
mod weapons;
mod world;

pub(crate) use world::entrance_table;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use mlua::{AnyUserData, Function, Lua, MultiValue, ObjectLike, Table, Value, Variadic};
use tracing::info;

use crate::protocol::WEAPON_PROPERTY_FIRST_FLAG;
use crate::sdk::{
    ApiError, EffectOwner, HudOwner, PlatformAction, PlayerId, PlayerListScope, PlayerVehicleParams, ServerApi,
    VehicleParam,
};
use crate::session::Send;

use super::ResourceId;
use super::actions::{self, fail, ok_true};
use super::dispatch::{self, SharedDispatch, Watchdog};
use super::elements::{ElementId, LuaElement};
use super::handles::{
    LuaActor, LuaBlip, LuaBuildingRemoval, LuaCheckpoint, LuaColshape, LuaEffect, LuaGangZone, LuaLabel, LuaMarker,
    LuaObject, LuaPickup, LuaPlayer, LuaSeaLevel, LuaSound, LuaTeam, LuaTrafficLights, LuaVehicle, LuaVoiceChannel,
    LuaWorldCeilings, LuaWorldGameSpeed, LuaWorldGravity, LuaWorldMarker, LuaWorldProperties, LuaWorldWeapon,
    PLAYER_TWINS,
};
use super::lua_time::{Call, CallKind};
use super::marshal;
use super::ownership::{Owned, OwnedKind};
use super::registry::DialogEntry;
use super::registry::MenuEntry;
use super::registry::OfferEntry;
use super::registry::RedirectEntry;
use super::registry::{
    CommandHandler, ConsoleCommand, EventHandler, LuaTimer, MIN_TIMER_DELAY_MS, Priority, SharedRegistries, SleepCall,
    TimerControl, TimerEntry,
};
use super::{args, handles, tasks};

/// The built-in events a handler can refuse (ADR 0038): an explicit `false`, an error or a timeout refuses them.
pub(crate) const REFUSABLE_EVENTS: [&str; 15] = [
    "vehicle_start_enter",
    "vehicle_jack",
    "vehicle_control",
    "trailer_attach",
    "winch_attach",
    "mod_shop_enter",
    "vehicle_mod",
    "vehicle_paintjob",
    "vehicle_respray",
    "player_use_entrance",
    "player_remote_enter",
    "player_detonate_satchels",
    "player_stealth_kill",
    "player_chat",
    "player_connecting",
];

/// Accepted built-in event names. Events between resources are named `<resource>:<event>` (ADR 0129).
pub(crate) const BUILTIN_EVENTS: [&str; 68] = [
    "resource_start",
    "resource_stop",
    "player_auth",
    "player_auth_disconnect",
    "auth_request",
    "player_connect",
    "player_disconnect",
    "player_spawn",
    "player_pause",
    "player_voice",
    "voice_channel_join",
    "voice_channel_leave",
    "player_waypoint",
    "player_weapon_switch",
    "player_weapon_reload",
    "player_suspicion",
    "player_key_change",
    "player_state_change",
    "player_interior_change",
    "player_role_change",
    "audit",
    "player_stealth_kill",
    "player_death",
    "pickup_interact",
    "checkpoint_enter",
    "checkpoint_leave",
    "world_marker_enter",
    "world_marker_leave",
    "colshape_enter",
    "colshape_leave",
    "object_move_end",
    "entity_select",
    "entity_edit",
    "studio_action",
    "edit_end",
    "player_weapon_fire",
    "player_projectile_create",
    "player_chat",
    "player_action",
    "player_damage",
    "actor_damage",
    "actor_death",
    "player_enter_vehicle",
    "player_exit_vehicle",
    "player_connecting",
    "player_remote_enter",
    "player_remote_exit",
    "player_detonate_satchels",
    "vehicle_death",
    "vehicle_damage",
    "vehicle_control",
    "vehicle_start_enter",
    "vehicle_jack",
    "vehicle_syncer",
    "spectate_lost",
    "player_stream_in",
    "player_stream_out",
    "vehicle_respawn",
    "trailer_attach",
    "trailer_detach",
    "winch_attach",
    "winch_detach",
    "mod_shop_enter",
    "mod_shop_leave",
    "vehicle_mod",
    "vehicle_paintjob",
    "vehicle_respray",
    "player_use_entrance",
];

const MAX_COMMAND_NAME: usize = 64;

/// Registry key of the per-VM `require` cache; dies with the VM, so reload resets it.
const MODULE_CACHE_KEY: &str = "dlmp.require.modules";

/// Stable identity of a Lua function within its VM.
fn fn_key(f: &Function) -> usize {
    Value::Function(f.clone()).to_pointer() as usize
}

/// A weapon skill tier by its Lua name (`nil` = "std"), None for any other.
fn weapon_skill_arg(name: Option<&str>) -> Option<u8> {
    use crate::protocol::{WEAPON_SKILL_POOR, WEAPON_SKILL_PRO, WEAPON_SKILL_STD};
    match name {
        Some("poor") => Some(WEAPON_SKILL_POOR),
        None | Some("std") => Some(WEAPON_SKILL_STD),
        Some("pro") => Some(WEAPON_SKILL_PRO),
        Some(_) => None,
    }
}

/// `dlmp.find_vehicle_model` and `dlmp.find_weapon`: the number `find` takes from a command argument, or `nil, err`.
/// A missing argument (nil) names nothing, like empty text, and an integer is always a number. Taken as a `Value`
/// because mlua's string conversion would turn any number, `1.5` or `-1` too, into name text.
fn find_by_name(
    lua: &Lua,
    text: Value,
    target: crate::sdk::FindTarget,
    find: impl FnOnce(&str) -> mlua::Result<Result<u32, crate::sdk::FindError>>,
) -> mlua::Result<actions::LuaPair> {
    let text = match text {
        Value::Nil => String::new(),
        Value::String(s) => s.to_str()?.to_string(),
        Value::Integer(n) if n >= 0 => n.to_string(),
        Value::Integer(n) => {
            return fail(
                lua,
                &crate::sdk::FindError::NoSuchNumber(target, n.to_string()).to_string(),
            );
        }
        other => {
            return Err(mlua::Error::runtime(format!(
                "expected a number or a name, got {}",
                other.type_name()
            )));
        }
    };
    match find(&text)? {
        Ok(number) => Ok((Value::Integer(i64::from(number)), Value::Nil)),
        Err(e) => fail(lua, &e.to_string()),
    }
}

fn parse_priority(opts: Option<&Table>) -> mlua::Result<Priority> {
    let Some(opts) = opts else { return Ok(Priority::Normal) };
    match opts.get::<Option<String>>("priority")? {
        None => Ok(Priority::Normal),
        Some(s) => Priority::parse(&s)
            .ok_or_else(|| mlua::Error::RuntimeError(format!("unknown priority '{s}' (high/normal/low)"))),
    }
}

/// Everything the VM install needs beyond the `Lua` handle: the resource's
/// identity, on-disk directory, declared dependencies and the shared host wiring.
pub(crate) struct InstallCtx<'a> {
    pub id: ResourceId,
    pub name: &'a str,
    pub dir: Option<PathBuf>,
    pub dependencies: Vec<String>,
    /// The short names of the events it raises (ADR 0129).
    pub events: Vec<String>,
    /// The short names of the rights it checks (ADR 0132).
    pub rights: Vec<String>,
    pub registries: SharedRegistries,
    pub dispatch: SharedDispatch,
    pub watchdog: Watchdog,
    /// The namespace of a resource with `[storage]`; `dlmp.db` exists only then.
    pub storage: Option<Rc<crate::storage::Namespace>>,
    /// The values its settings take in this run (ADR 0130).
    pub settings: std::collections::BTreeMap<String, super::settings::Value>,
}

pub(crate) use http::reply_args as http_reply_args;

/// The callback arguments of the end of a model reload: the names of the models that changed, or `nil, err`.
pub(crate) fn model_reload_args(lua: &Lua, result: Result<Vec<String>, String>) -> mlua::Result<MultiValue> {
    match result {
        Ok(changed) => Ok(MultiValue::from_vec(vec![Value::Table(
            lua.create_sequence_from(changed)?,
        )])),
        Err(e) => Ok(MultiValue::from_vec(vec![
            Value::Nil,
            Value::String(lua.create_string(e)?),
        ])),
    }
}
pub(crate) use storage::reply_args as storage_reply_args;
pub(crate) use views::{ViewOwner, open_view};

/// Installs the sandbox baseline, the callback watchdog hook and the `dlmp`
/// table into a fresh resource VM.
/// The answer of a `dlmp.create_*`: the new entity is recorded as `owner`'s and returned as its handle; a facade refusal
/// is `nil, err`.
fn created<T: OwnedKind, H: mlua::UserData + 'static>(
    lua: &Lua,
    registries: &SharedRegistries,
    owner: ResourceId,
    made: Result<T, String>,
    handle: impl FnOnce(T) -> H,
) -> mlua::Result<actions::LuaPair> {
    match made {
        Ok(entity) => {
            registries.borrow_mut().owned.own(owner, entity);
            Ok((Value::UserData(lua.create_userdata(handle(entity))?), Value::Nil))
        }
        Err(msg) => fail(lua, &msg),
    }
}

/// `dlmp.destroy_*`: removes the entity through the facade and drops its owner record whatever the answer.
fn destroy_owned(
    lua: &Lua,
    ctx: &SharedDispatch,
    registries: &SharedRegistries,
    entity: impl Into<Owned>,
) -> mlua::Result<actions::LuaPair> {
    let entity = entity.into();
    let remove = |api: &mut ServerApi<'_>| entity.remove(api);
    let result = if entity.defers_streaming() {
        actions::act_deferred(lua, ctx, remove)
    } else {
        actions::act(lua, ctx, remove)
    }?;
    registries.borrow_mut().owned.release(entity);
    Ok(result)
}

pub(crate) fn install(lua: &Lua, ctx: InstallCtx<'_>) -> mlua::Result<()> {
    let InstallCtx {
        id,
        name,
        dir,
        dependencies,
        events,
        rights,
        registries,
        dispatch,
        watchdog,
        storage,
        settings,
    } = ctx;
    let globals = lua.globals();

    // Sandbox: base + table + string + math only (no os/io/package/debug), and code loading stripped from base. `require`
    // is reinstalled as a narrow resource-scoped loader, not Lua's `package`.
    globals.set("load", Value::Nil)?;
    let raw_xpcall: Function = globals.get("xpcall")?;
    globals.set("loadfile", Value::Nil)?;
    globals.set("dofile", Value::Nil)?;

    // Time guard: a per-callback deadline armed around every Lua entry; a busy loop errors out instead of wedging the
    // server. Lua has no error `pcall` cannot catch, so past the deadline `pcall` and `xpcall` raise it again when the
    // call they protect returns. Lua turns hooks off while an `xpcall` handler answers the hook's error and while a
    // finalizer runs: a handler is skipped past the deadline, and `__gc` is refused.
    let wd = watchdog.clone();
    let expired = lua.create_function(move |_, ()| Ok(wd.expired()))?;
    lua.load(
        r#"
        local expired, message = ...
        local raw_pcall, raw_xpcall, raw_setmetatable, rawget, error, type = pcall, xpcall, setmetatable, rawget, error, type
        local function after(...)
            if expired() then
                error(message, 0)
            end
            return ...
        end
        pcall = function(...)
            return after(raw_pcall(...))
        end
        xpcall = function(f, handler, ...)
            if type(handler) ~= "function" then
                return raw_xpcall(f, handler, ...)
            end
            return after(raw_xpcall(f, function(...)
                if expired() then
                    return message
                end
                return handler(...)
            end, ...))
        end
        setmetatable = function(t, mt)
            if type(mt) == "table" and rawget(mt, "__gc") ~= nil then
                error("__gc is not available in a resource", 2)
            end
            return raw_setmetatable(t, mt)
        end
        "#,
    )
    .set_name("=sandbox")
    .call::<()>((expired, dispatch::TIME_LIMIT_ERROR))?;
    super::stdlib::install(lua, &watchdog)?;
    dispatch::hook_running(lua, &watchdog)?;

    // Loaded only for the server's tasks (ADR 0068): a resource cannot suspend or resume a coroutine itself.
    let coroutine: Table = globals.get("coroutine")?;
    globals.set("coroutine", Value::Nil)?;

    // Script output goes to the server log, tagged with the resource name.
    let res_name = name.to_string();
    let print_ctx = dispatch.clone();
    globals.set(
        "print",
        lua.create_function(move |_, args: Variadic<Value>| {
            let text = args.iter().map(display_value).collect::<Vec<_>>().join("\t");
            info!("[lua:{res_name}] {text}");
            if let Ok(mut ctx) = print_ctx.try_borrow_mut()
                && let Some(output) = ctx.console_output.as_mut()
                && output.len() + text.len() < dispatch::MAX_CONSOLE_OUTPUT
            {
                output.push_str(&text);
                output.push('\n');
            }
            Ok(())
        })?,
    )?;

    let dlmp = lua.create_table()?;
    dlmp.set("root", LuaElement(ElementId::Root))?;
    dlmp.set("resource", LuaElement(ElementId::Resource(id)))?;
    dlmp.set("resource_root", LuaElement(ElementId::ResourceRoot(id)))?;

    let subscriber = Subscriber {
        id,
        name: name.to_string(),
        dependencies: dependencies.clone(),
        events: events.clone(),
        rights,
    };
    install_registration(lua, &dlmp, subscriber, &registries, &dispatch)?;
    resource_events::install(lua, &dlmp, id, name, events, &registries, &dispatch, &watchdog)?;
    install_sdk(lua, &dlmp, id, &registries, &dispatch)?;
    roles::install(lua, &dlmp, id, name, &registries, &dispatch)?;
    views::install(lua, &dlmp, id, name, &registries, &dispatch)?;
    install_import(lua, &dlmp, name, dependencies, &registries, &dispatch, &watchdog)?;
    install_models(lua, &dlmp, id, name, &registries, &dispatch)?;
    editing::install(lua, &dlmp, id, dir.clone(), &registries, &dispatch)?;
    super::files::install(lua, &dlmp, dir.clone())?;
    install_require(lua, dir, &dispatch, &watchdog)?;
    let task_owner = tasks::Owner {
        resource: id,
        name: name.to_string(),
        watchdog: watchdog.clone(),
        registries: registries.clone(),
        dispatch: dispatch.clone(),
    };
    let awaiting = tasks::install(lua, &dlmp, &coroutine, raw_xpcall, task_owner.clone())?;
    if let Some(namespace) = storage {
        storage::install(lua, &dlmp, namespace, &task_owner, &awaiting)?;
    }
    http::install(lua, &dlmp, &task_owner, &awaiting)?;
    install_sleep(lua, &dlmp, &task_owner, &awaiting)?;
    super::json::install(lua, &dlmp)?;
    super::encoding::install(lua, &dlmp)?;
    secrets::install(lua, &dlmp, id, name, &registries, &dispatch)?;
    settings::install(lua, &dlmp, name, settings)?;

    super::install_context(lua, id, name, &dlmp, &watchdog)?;
    globals.set("dlmp", dlmp)?;
    Ok(())
}

/// Resource-local `require`: loads a `.lua` file from the resource directory, runs it once with the facade suspended
/// (load-time code) under a fresh watchdog, caches the result per VM.
fn install_require(
    lua: &Lua,
    dir: Option<PathBuf>,
    dispatch: &SharedDispatch,
    watchdog: &Watchdog,
) -> mlua::Result<()> {
    lua.set_named_registry_value(MODULE_CACHE_KEY, lua.create_table()?)?;
    // Names currently mid-load, in order: the require chain for cycle detection.
    // Shared across every (re-entrant) require call in this VM.
    let loading: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let disp = dispatch.clone();
    let wd = watchdog.clone();
    lua.globals().set(
        "require",
        lua.create_function(move |lua, name: String| require_module(lua, dir.as_deref(), &disp, &wd, &loading, &name))?,
    )?;
    Ok(())
}

/// Cache hit returns the stored value; otherwise load once and cache. A name mid-load is a circular require; a failing
/// module is not cached.
fn require_module(
    lua: &Lua,
    dir: Option<&Path>,
    dispatch: &SharedDispatch,
    watchdog: &Watchdog,
    loading: &Rc<RefCell<Vec<String>>>,
    name: &str,
) -> mlua::Result<Value> {
    let root = dir.ok_or_else(|| {
        mlua::Error::RuntimeError("require is unavailable: this resource has no on-disk directory".into())
    })?;
    let rel = module_rel_path(name).map_err(mlua::Error::RuntimeError)?;

    // Modules are singletons per VM. Nil returns normalize to `true`, so a
    // present cache entry is never nil — a nil read means "not loaded yet".
    let cache: Table = lua.named_registry_value(MODULE_CACHE_KEY)?;
    let cached: Value = cache.get(name)?;
    if !matches!(cached, Value::Nil) {
        return Ok(cached);
    }

    // The name is already being loaded further up the chain: a require cycle.
    if loading.borrow().iter().any(|n| n == name) {
        let mut chain = loading.borrow().clone();
        chain.push(name.to_string());
        return Err(mlua::Error::RuntimeError(format!(
            "circular require: {}",
            chain.join(" -> ")
        )));
    }

    // Beyond the name allowlist, the real file after every link must be inside the resource directory.
    let failed = |e: &dyn std::fmt::Display| {
        mlua::Error::RuntimeError(format!(
            "cannot load module '{name}' from {}: {e}",
            root.join(&rel).display()
        ))
    };
    let path = super::files::file(root, &rel).map_err(|e| failed(&e))?;
    let code = std::fs::read_to_string(&path).map_err(|e| failed(&e))?;

    loading.borrow_mut().push(name.to_string());
    let result = {
        // Module bodies run as load-time code: no facade reachable. A module loaded at the top level gets a time budget
        // of its own; one required inside a callback runs on the callback's, so a chain of modules cannot outlast it.
        let _no_api = dispatch::suspend(dispatch);
        let _wd = watchdog.arm_within();
        lua.load(code.as_str()).set_name(format!("{name}.lua")).eval::<Value>()
    };
    loading.borrow_mut().pop();

    // Propagate a module error WITHOUT caching it (the loading mark is cleared).
    let value = result?;
    // A module that returns nothing (or nil) caches as `true`, Lua-style, so it
    // is not re-executed on the next require.
    let value = if matches!(value, Value::Nil) {
        Value::Boolean(true)
    } else {
        value
    };
    cache.set(name, &value)?;
    Ok(value)
}

/// Module name -> resource-relative `.lua` path. Segment allowlist `[A-Za-z0-9_-]` with `/`, which structurally bans
/// `..`, backslashes, drives, absolute paths and extensions.
fn module_rel_path(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() {
        return Err("empty module name".into());
    }
    let mut path = PathBuf::new();
    for seg in name.split('/') {
        if seg.is_empty() {
            return Err(format!("invalid module name '{name}': empty path segment"));
        }
        if !seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err(format!(
                "invalid module name '{name}': segments may use only letters, digits, '_' and '-' ('/' separates directories)"
            ));
        }
        path.push(seg);
    }
    path.set_extension("lua");
    Ok(path)
}

/// `dlmp.get_model(name [, resource])`: the number a model of this resource, or of the running resource `resource`,
/// holds for objects (ADR 0074); nil when there is no such model. The number holds for the run, so it is never stored.
/// `dlmp.get_model_name(number)`: the model and resource names of the running resource model that holds `number`.
fn install_models(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    resource_name: &str,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    let this = resource_name.to_string();
    let ctx = dispatch.clone();
    dlmp.set(
        "get_model",
        lua.create_function(move |_, (model, resource): (String, Option<String>)| {
            let resource = resource.unwrap_or_else(|| this.clone());
            dispatch::read(&ctx, |api| api.resource_model(&resource, &model))
        })?,
    )?;
    let ctx = dispatch.clone();
    dlmp.set(
        "get_model_name",
        lua.create_function(move |_, number: i64| {
            let Ok(number) = u16::try_from(number) else {
                return Ok((None, None));
            };
            let named = dispatch::read(&ctx, |api| api.resource_model_name(number))?;
            Ok(named.map_or((None, None), |(resource, model)| (Some(model), Some(resource))))
        })?,
    )?;

    // dlmp.model_textures(model) -> string[] | nil: the texture names `[textures.*]` (ADR 0082) and `set_texture`
    // (ADR 0087) take for model `model`.
    let ctx = dispatch.clone();
    dlmp.set(
        "model_textures",
        lua.create_function(move |_, model: i64| {
            let Ok(model) = u32::try_from(model) else {
                return Ok(None);
            };
            dispatch::read(&ctx, |api| api.model_textures(model))
        })?,
    )?;

    // dlmp.model_texture_size(model, texture) -> width, height | nil: the size in pixels of texture `texture` of game
    // model `model`, from the catalog of the game's models; `overlay.rect` of an effect (ADR 0107) is in its shares.
    dlmp.set(
        "model_texture_size",
        lua.create_function(|_, (model, texture): (i64, String)| {
            let size = u16::try_from(model)
                .ok()
                .and_then(|model| crate::model_textures::game_texture_size(model, &texture));
            Ok(size.map_or((None, None), |(width, height)| (Some(width), Some(height))))
        })?,
    )?;

    // dlmp.reload_models(resource [, callback]) -> true | nil, err (ADR 0074): the server reads the models of the running
    // resource `resource` again off its loop and puts those whose file changed in place; `callback(changed)` gets their
    // names, `callback(nil, err)` why none changed.
    let reg = registries.clone();
    dlmp.set(
        "reload_models",
        lua.create_function(move |lua, (resource, callback): (String, Option<Function>)| {
            let mut reg = reg.borrow_mut();
            if reg.model_reloads.iter().any(|c| c.target == resource) {
                return actions::fail(lua, &format!("the models of '{resource}' are being read already"));
            }
            reg.next_ticket += 1;
            let ticket = reg.next_ticket;
            reg.model_reloads.push(crate::resource::registry::ModelReloadCall {
                ticket,
                resource: id,
                target: resource,
                callback,
                begun: false,
            });
            Ok(actions::ok_true())
        })?,
    )?;

    // dlmp.set_model_draw_distance(model, meters) / dlmp.reset_model_draw_distance(model) -> true | nil, err (ADR 0085).
    // A model held by another running resource fails with an error that names it; this resource's stop resets the
    // models it holds.
    let held_by = |lua: &Lua, ctx: &SharedDispatch, model: u32, this: &str| -> mlua::Result<Option<actions::LuaPair>> {
        let holder = dispatch::read(ctx, |api| api.model_draw_distance(model).map(|(_, holder)| holder))?;
        match holder {
            Some(holder) if holder != this => Ok(Some(actions::fail(
                lua,
                &format!("the draw distance of model {model} is held by resource '{holder}'"),
            )?)),
            _ => Ok(None),
        }
    };
    let this = resource_name.to_string();
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_model_draw_distance",
        lua.create_function(move |lua, (model, meters): (u32, f32)| {
            if let Some(held) = held_by(lua, &ctx, model, &this)? {
                return Ok(held);
            }
            let result = actions::act_deferred(lua, &ctx, |api| api.set_model_draw_distance(model, meters, &this))?;
            if matches!(result.0, Value::Boolean(true)) {
                let mut reg = reg.borrow_mut();
                if !reg.draw_distance_writers.contains(&id) {
                    reg.draw_distance_writers.push(id);
                }
            }
            Ok(result)
        })?,
    )?;
    let this = resource_name.to_string();
    let ctx = dispatch.clone();
    dlmp.set(
        "reset_model_draw_distance",
        lua.create_function(move |lua, model: u32| {
            if let Some(held) = held_by(lua, &ctx, model, &this)? {
                return Ok(held);
            }
            actions::act_deferred(lua, &ctx, |api| api.reset_model_draw_distance(model, &this))
        })?,
    )?;

    // dlmp.set_model_hours(model, on, off) / dlmp.reset_model_hours(model) -> true | nil, err (ADR 0104). A call replaces
    // this resource's own hours for the model and the latest applies; a reset or the stop brings back the hours set
    // before.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_model_hours",
        lua.create_function(move |lua, (model, on, off): (f64, f64, f64)| {
            let (Some(model), Some(on), Some(off)) = (whole(model), whole(on), whole(off)) else {
                return actions::fail(lua, "the model and the hours are whole numbers");
            };
            let owner = crate::sdk::HoursOwner(id.0);
            let result = actions::act_deferred(lua, &ctx, |api| api.set_model_hours(model, on, off, owner))?;
            if matches!(result.0, Value::Boolean(true)) {
                let mut reg = reg.borrow_mut();
                if !reg.hours_writers.contains(&id) {
                    reg.hours_writers.push(id);
                }
            }
            Ok(result)
        })?,
    )?;
    let ctx = dispatch.clone();
    dlmp.set(
        "reset_model_hours",
        lua.create_function(move |lua, model: f64| {
            let Some(model) = whole(model) else {
                return actions::fail(lua, "the model is a whole number");
            };
            let owner = crate::sdk::HoursOwner(id.0);
            actions::act_deferred(lua, &ctx, |api| api.reset_model_hours(model, owner))
        })?,
    )?;

    // dlmp.set_model_physics(model, properties) / dlmp.reset_model_physics(model) -> true | nil, err (ADR 0109). A call
    // replaces this resource's own properties for the model and the latest applies; a reset or the stop brings back the
    // properties set before.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_model_physics",
        lua.create_function(move |lua, (model, t): (f64, Table)| {
            let Some(model) = whole(model) else {
                return actions::fail(lua, "the model is a whole number");
            };
            let physics = match model_physics(&t) {
                Ok(physics) => physics,
                Err(e) => return actions::fail(lua, &e),
            };
            let owner = crate::sdk::PhysicsOwner(id.0);
            let result = actions::act_deferred(lua, &ctx, |api| api.set_model_physics(model, physics, owner))?;
            if matches!(result.0, Value::Boolean(true)) {
                let mut reg = reg.borrow_mut();
                if !reg.physics_writers.contains(&id) {
                    reg.physics_writers.push(id);
                }
            }
            Ok(result)
        })?,
    )?;
    let ctx = dispatch.clone();
    dlmp.set(
        "reset_model_physics",
        lua.create_function(move |lua, model: f64| {
            let Some(model) = whole(model) else {
                return actions::fail(lua, "the model is a whole number");
            };
            let owner = crate::sdk::PhysicsOwner(id.0);
            actions::act_deferred(lua, &ctx, |api| api.reset_model_physics(model, owner))
        })?,
    )?;

    // dlmp.set_surface(surface, properties) / dlmp.reset_surface(surface) -> true | nil, err (ADR 0110). A call replaces
    // this resource's own properties for the surface and the latest applies; a reset or the stop brings back the
    // properties set before.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_surface",
        lua.create_function(move |lua, (surface, t): (String, Table)| {
            let Some(number) = crate::surfaces::surface(&surface) else {
                return actions::fail(lua, &format!("unknown surface {surface:?}"));
            };
            let properties = match surface_properties(&t) {
                Ok(properties) => properties,
                Err(e) => return actions::fail(lua, &e),
            };
            let owner = crate::sdk::SurfaceOwner(id.0);
            let result = actions::act_deferred(lua, &ctx, |api| api.set_surface(u32::from(number), properties, owner))?;
            if matches!(result.0, Value::Boolean(true)) {
                let mut reg = reg.borrow_mut();
                if !reg.surface_writers.contains(&id) {
                    reg.surface_writers.push(id);
                }
            }
            Ok(result)
        })?,
    )?;
    let ctx = dispatch.clone();
    dlmp.set(
        "reset_surface",
        lua.create_function(move |lua, surface: String| {
            let Some(number) = crate::surfaces::surface(&surface) else {
                return actions::fail(lua, &format!("unknown surface {surface:?}"));
            };
            let owner = crate::sdk::SurfaceOwner(id.0);
            actions::act_deferred(lua, &ctx, |api| api.reset_surface(u32::from(number), owner))
        })?,
    )?;
    Ok(())
}

// Surface properties from a table of property names and values, in the wire's units: wet grip in steps of 0.01, the
// kinds by name. An unknown name, a value of the wrong kind or out of range refuses the whole table.
fn surface_properties(t: &Table) -> Result<crate::sdk::SurfaceProperties, String> {
    use crate::protocol::{
        MAX_SURFACE_WET_GRIP, SURFACE_ADHESIONS, SURFACE_BULLET_EFFECTS, SURFACE_SKIDMARKS, SURFACE_SWITCHES,
    };
    let mut properties = crate::sdk::SurfaceProperties::default();
    for pair in t.pairs::<Value, Value>() {
        let (key, value) = pair.map_err(|e| e.to_string())?;
        let Some(name) = args::str_value(&key) else {
            return Err("surface properties are keyed by property names".into());
        };
        let name = &*name;
        let number = || match value {
            Value::Integer(n) => Ok(n as f64),
            Value::Number(n) => Ok(n),
            _ => Err(format!("{name} is a number")),
        };
        let kind = |kinds: &[&str]| {
            args::str_value(&value)
                .and_then(|v| kinds.iter().position(|k| *k == &*v))
                .map(|i| i as u8)
                .ok_or_else(|| format!("{name} is one of {}", kinds.join(", ")))
        };
        match name {
            "wet_grip" => {
                let max = f64::from(MAX_SURFACE_WET_GRIP) / 100.0;
                let grip = number()?;
                if !(-max..=max).contains(&grip) {
                    return Err(format!("wet_grip {grip} out of range (-{max}..={max})"));
                }
                properties.wet_grip = Some((grip * 100.0).round() as i8);
            }
            "adhesion" => properties.adhesion = Some(kind(&SURFACE_ADHESIONS)?),
            "skidmarks" => properties.skidmarks = Some(kind(&SURFACE_SKIDMARKS)?),
            "bullet_effect" => properties.bullet_effect = Some(kind(&SURFACE_BULLET_EFFECTS)?),
            _ => {
                let Some(index) = SURFACE_SWITCHES.iter().position(|s| *s == name) else {
                    return Err(format!("unknown surface property {name:?}"));
                };
                let Value::Boolean(on) = value else {
                    return Err(format!("{name} is true or false"));
                };
                properties.switches[index] = Some(on);
            }
        }
    }
    Ok(properties)
}

// Physical properties from a table of property names and values: an unknown name or a value of the wrong kind refuses
// the whole table; the ranges are the facade's.
fn model_physics(t: &Table) -> Result<crate::sdk::ModelPhysics, String> {
    let mut physics = crate::sdk::ModelPhysics::default();
    for pair in t.pairs::<Value, Value>() {
        let (key, value) = pair.map_err(|e| e.to_string())?;
        let Some(name) = args::str_value(&key) else {
            return Err("physical properties are keyed by property names".into());
        };
        if &*name == "fixed" {
            let Value::Boolean(fixed) = value else {
                return Err("fixed is true or false".into());
            };
            physics.fixed = fixed;
            continue;
        }
        let Some(index) = crate::sdk::MODEL_PHYSICS_PROPERTIES
            .iter()
            .position(|(n, _)| *n == &*name)
        else {
            return Err(format!("unknown physical property {:?}", &*name));
        };
        let number = match value {
            Value::Integer(n) => n as f64,
            Value::Number(n) => n,
            _ => return Err(format!("{} is a number", &*name)),
        };
        physics.values[index] = Some(number as f32);
    }
    Ok(physics)
}

// A Lua number that is a whole u32: an hour or a model number, refused with a fraction rather than cut to one.
fn whole(n: f64) -> Option<u32> {
    (n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&n)).then_some(n as u32)
}

/// `dlmp.import("<resource>")`, the only public entry to another resource's exports (ADR 0027), gated on a declared
/// dependency so the contract has teeth: the caller's own, or a running target's that names the caller. Returns a proxy
/// resolving functions lazily by name at call time, which keeps it reload-safe.
fn install_import(
    lua: &Lua,
    dlmp: &Table,
    resource_name: &str,
    dependencies: Vec<String>,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
    watchdog: &Watchdog,
) -> mlua::Result<()> {
    let reg = registries.clone();
    let disp = dispatch.clone();
    let wd = watchdog.clone();
    let this = resource_name.to_string();
    dlmp.set(
        "import",
        lua.create_function(move |lua, target: String| {
            // A dependency is checked against the caller's manifest only; whether it runs is resolved per call. A
            // dependent's manifest can change on its reload, so its proxy checks the edge again on every call.
            let dependent_of = if dependencies.contains(&target) {
                None
            } else if reg.borrow().depends_on(&target, &this) {
                Some(this.clone())
            } else {
                return Err(mlua::Error::RuntimeError(format!(
                    "'{target}' is not a declared dependency of '{this}' (add it to [server] dependencies), \
                     nor a running resource that depends on it"
                )));
            };
            build_export_proxy(lua, reg.clone(), disp.clone(), wd.clone(), target, dependent_of)
        })?,
    )?;
    Ok(())
}

/// Export proxy: `proxy.<fn>` resolves lazily in `call_export`. An unknown/stopped target or a callee error is a Lua
/// error (catchable with `pcall`). `dependent_of` names the caller when the target is a resource that depends on it.
fn build_export_proxy(
    lua: &Lua,
    registries: SharedRegistries,
    dispatch: SharedDispatch,
    caller_watchdog: Watchdog,
    resource: String,
    dependent_of: Option<String>,
) -> mlua::Result<Table> {
    let proxy = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.set(
        "__index",
        lua.create_function(move |lua, (_, fn_name): (Table, String)| {
            let reg = registries.clone();
            let disp = dispatch.clone();
            let resource = resource.clone();
            let dependent_of = dependent_of.clone();
            let caller_wd = caller_watchdog.clone();
            lua.create_function(move |lua, args: MultiValue| {
                if let Some(caller) = &dependent_of
                    && !reg.borrow().depends_on(&resource, caller)
                {
                    return Err(mlua::Error::RuntimeError(format!(
                        "'{resource}' is not running, or no longer depends on '{caller}'"
                    )));
                }
                call_export(lua, &reg, &disp, &caller_wd, &resource, &fn_name, args)
            })
        })?,
    )?;
    proxy.set_metatable(Some(meta))?;
    Ok(proxy)
}

/// `call_export` from a Lua state the host does not run (the developer kit's tests): it has no time limit of its own.
pub(super) fn call_export_from(
    caller: &Lua,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
    resource: &str,
    func: &str,
    args: MultiValue,
) -> mlua::Result<MultiValue> {
    call_export(caller, registries, dispatch, &Watchdog::new(), resource, func, args)
}

/// One cross-VM call: marshal args out, resolve the target, guard nesting, run the callee (its watchdog, its
/// `this_resource`), marshal results back.
fn call_export(
    caller: &Lua,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
    caller_watchdog: &Watchdog,
    resource: &str,
    func: &str,
    args: MultiValue,
) -> mlua::Result<MultiValue> {
    // Copy the arguments out of the caller VM before touching the target.
    let owned_args = marshal::to_owned_multi(args)?;

    // Lazy by-name resolution (short borrow, released before the call).
    let target = registries.borrow().find_export(resource, func).ok_or_else(|| {
        mlua::Error::RuntimeError(format!(
            "export '{resource}.{func}' is not available (resource not running or not exported)"
        ))
    })?;

    // Bound recursion; the guard decrements on drop.
    let _nesting = dispatch::enter_nested(dispatch)?;

    let target_args = marshal::into_multi(&target.lua, &owned_args)?;

    // Present the callee's own resource as `dlmp.this_resource` for its duration, with no event: an export call is not
    // an event dispatch. Whatever was there comes back after (the caller may itself be the target mid-event).
    let ctx_guard = super::NestedContext::enter(&target.lua, None, None)?;
    let wd = target.watchdog.arm(Call::new(CallKind::Export, func, &target.func));
    let result = without_issuer(registries, || target.func.call::<MultiValue>(target_args));
    drop(wd);
    drop(ctx_guard);
    // The callee had a budget of its own, so the caller's ran on meanwhile, unchecked: its hook counts the caller's
    // instructions only. A loop of export calls that each return in time ends with the caller's budget.
    if caller_watchdog.expired() {
        return Err(mlua::Error::RuntimeError(dispatch::TIME_LIMIT_ERROR.into()));
    }
    let ret = result?;

    // Copy the results back into the caller VM.
    let owned_ret = marshal::to_owned_multi(ret)?;
    marshal::into_multi(caller, &owned_ret)
}

/// Runs `f`, an export or a handler of an event a resource raised, outside the request being handled: the issuer stays
/// with the handler of its request (ADR 0132 §Issuers), even when `f` runs in the same resource.
fn without_issuer<R>(registries: &SharedRegistries, f: impl FnOnce() -> R) -> R {
    let outer = registries.borrow_mut().issuer_binding.take();
    let result = f();
    registries.borrow_mut().issuer_binding = outer;
    result
}

/// What decides which events a resource may subscribe to: its own declared events and its dependencies' (ADR 0129).
struct Subscriber {
    id: ResourceId,
    name: String,
    dependencies: Vec<String>,
    events: Vec<String>,
    /// The short names of the rights it checks (ADR 0132).
    rights: Vec<String>,
}

/// Event/command registration and timers.
fn install_registration(
    lua: &Lua,
    dlmp: &Table,
    subscriber: Subscriber,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    let id = subscriber.id;
    let (resource_name, rights) = (subscriber.name.clone(), subscriber.rights.clone());
    // dlmp.add_event_handler(name, element, fn, [opts {propagate=true, priority="normal"}])
    let reg = registries.clone();
    dlmp.set(
        "add_event_handler",
        lua.create_function(
            move |lua, (event, element, func, opts): (String, AnyUserData, Function, Option<Table>)| {
                let element = element.borrow::<LuaElement>()?.0;
                if let Some((publisher, short)) = resource_events::split(&event) {
                    let Subscriber {
                        name,
                        dependencies,
                        events,
                        ..
                    } = &subscriber;
                    if let Some(why) =
                        resource_events::subscription_refusal(&reg, name, dependencies, events, publisher, short)
                    {
                        return fail(lua, &why);
                    }
                } else if !BUILTIN_EVENTS.contains(&event.as_str()) {
                    return fail(lua, &format!("unknown event '{event}'"));
                }
                let propagate = match &opts {
                    Some(o) => args::opt_flag(o, "propagate")?.unwrap_or(true),
                    None => true,
                };
                let priority = parse_priority(opts.as_ref())?;
                let key = fn_key(&func);
                let mut reg = reg.borrow_mut();
                if reg
                    .events
                    .iter()
                    .any(|h| h.resource == id && h.event == event && h.element == element && h.fn_key == key)
                {
                    return fail(lua, "handler already registered for this event and element");
                }
                let seq = reg.next_seq();
                reg.events.push(EventHandler {
                    resource: id,
                    event,
                    element,
                    func,
                    fn_key: key,
                    propagate,
                    priority,
                    seq,
                });
                Ok(ok_true())
            },
        )?,
    )?;

    // dlmp.remove_event_handler(name, element, fn)
    let reg = registries.clone();
    dlmp.set(
        "remove_event_handler",
        lua.create_function(move |lua, (event, element, func): (String, AnyUserData, Function)| {
            let element = element.borrow::<LuaElement>()?.0;
            let key = fn_key(&func);
            let mut reg = reg.borrow_mut();
            let before = reg.events.len();
            reg.events
                .retain(|h| !(h.resource == id && h.event == event && h.element == element && h.fn_key == key));
            if reg.events.len() == before {
                return fail(lua, "no such handler");
            }
            Ok(ok_true())
        })?,
    )?;

    // dlmp.add_command_handler(name, fn, [opts {case_sensitive=false, priority="normal"}])
    let reg = registries.clone();
    dlmp.set(
        "add_command_handler",
        lua.create_function(move |lua, (name, func, opts): (String, Function, Option<Table>)| {
            if name.is_empty() || name.len() > MAX_COMMAND_NAME || name.chars().any(char::is_whitespace) {
                return fail(lua, "command name must be non-empty, short and without whitespace");
            }
            if name.eq_ignore_ascii_case(crate::console::PLAYER_CONSOLE) {
                return fail(lua, "the server core holds this command");
            }
            let case_sensitive = match &opts {
                Some(o) => args::opt_flag(o, "case_sensitive")?.unwrap_or(false),
                None => false,
            };
            let priority = parse_priority(opts.as_ref())?;
            let key = fn_key(&func);
            let mut reg = reg.borrow_mut();
            if reg
                .commands
                .iter()
                .any(|c| c.resource == id && c.name == name && c.fn_key == key)
            {
                return fail(lua, "handler already registered for this command");
            }
            let seq = reg.next_seq();
            reg.commands.push(CommandHandler {
                resource: id,
                name,
                func,
                fn_key: key,
                case_sensitive,
                priority,
                seq,
            });
            Ok(ok_true())
        })?,
    )?;

    // dlmp.add_console_command(name, fn, [opts {right}]): a line of the server console. `right`, one of the resource's
    // `[server] rights`, lets an issuer run it; without one only the local console and holders of "*" do (ADR 0132).
    let reg = registries.clone();
    dlmp.set(
        "add_console_command",
        lua.create_function(move |lua, (name, func, opts): (String, Function, Option<Table>)| {
            if name.is_empty() || name.len() > MAX_COMMAND_NAME || name.chars().any(char::is_whitespace) {
                return fail(lua, "command name must be non-empty, short and without whitespace");
            }
            if crate::event_dispatch::CORE_CONSOLE_COMMANDS.contains(&name.as_str()) {
                return fail(lua, "the server core holds this console command");
            }
            let right = match &opts {
                Some(o) => o.get::<Option<String>>("right")?,
                None => None,
            };
            if let Some(right) = &right
                && !rights.contains(right)
            {
                return fail(
                    lua,
                    &format!("'{right}' is not among the rights the resource declares in [server] rights"),
                );
            }
            let mut reg = reg.borrow_mut();
            if reg.console_commands.iter().any(|c| c.name == name) {
                return fail(lua, "another resource holds this console command");
            }
            reg.console_commands.push(ConsoleCommand {
                resource: id,
                name,
                func,
                right: right.map(|r| format!("{resource_name}:{r}")),
            });
            Ok(ok_true())
        })?,
    )?;

    // dlmp.remove_command_handler(name, fn)
    let reg = registries.clone();
    dlmp.set(
        "remove_command_handler",
        lua.create_function(move |lua, (name, func): (String, Function)| {
            let key = fn_key(&func);
            let mut reg = reg.borrow_mut();
            let before = reg.commands.len();
            reg.commands
                .retain(|c| !(c.resource == id && c.name == name && c.fn_key == key));
            if reg.commands.len() == before {
                return fail(lua, "no such handler");
            }
            Ok(ok_true())
        })?,
    )?;

    // dlmp.set_timer(delay_ms, repeats, fn, ...) -> timer
    // The delay clamps up to 50ms; repeats=0 means infinite. Counted from the step time of the dispatch it runs in.
    let reg = registries.clone();
    let ctx = dispatch.clone();
    dlmp.set(
        "set_timer",
        lua.create_function(
            move |_, (delay_ms, repeats, func, args): (i64, u32, Function, Variadic<Value>)| {
                let delay = Duration::from_millis((delay_ms.max(0) as u64).max(MIN_TIMER_DELAY_MS));
                let now = ctx
                    .borrow()
                    .now
                    .ok_or_else(|| mlua::Error::RuntimeError("dlmp.set_timer before the first server step".into()))?;
                let control = Rc::new(TimerControl::new(now, delay, (repeats != 0).then_some(repeats)));
                let mut reg = reg.borrow_mut();
                reg.timers.push(TimerEntry {
                    resource: id,
                    func,
                    args: args.into_iter().collect(),
                    control: control.clone(),
                });
                Ok(LuaTimer {
                    control,
                    ctx: ctx.clone(),
                })
            },
        )?,
    )?;

    Ok(())
}

// dlmp.sleep(ms): suspends the task until the step time is `ms` later, at least the timer floor; the timer step of that
// time resumes it (ADR 0068).
fn install_sleep(lua: &Lua, dlmp: &Table, owner: &tasks::Owner, awaiting: &Function) -> mlua::Result<()> {
    let o = owner.clone();
    let submit = lua.create_function(move |_, ms: i64| {
        // As before any other wait: a task past its deadline fails here, where its stack still shows why.
        if o.watchdog.expired() {
            return Err(mlua::Error::RuntimeError(dispatch::TIME_LIMIT_ERROR.into()));
        }
        let now = o
            .dispatch
            .borrow()
            .now
            .ok_or_else(|| mlua::Error::RuntimeError("dlmp.sleep before the first server step".into()))?;
        let wait = Duration::from_millis((ms.max(0) as u64).max(MIN_TIMER_DELAY_MS));
        let mut reg = o.registries.borrow_mut();
        reg.next_ticket += 1;
        let ticket = reg.next_ticket;
        reg.sleeps.push(SleepCall {
            ticket,
            resource: o.resource,
            due: now + wait,
        });
        Ok((Value::Integer(ticket as i64), Value::Nil))
    })?;
    dlmp.set("sleep", awaiting.call::<Function>(("dlmp.sleep", submit))?)
}

/// Lookups + the facade verbs. Each verb is a thin wrapper —
/// `ServerApi` validates, produced `Send`s land in the dispatch context.
// A HUD write in the caller's name: a stop then has entries of this resource to look for.
fn hud_write(
    lua: &Lua,
    ctx: &SharedDispatch,
    registries: &SharedRegistries,
    id: ResourceId,
    write: impl FnOnce(&mut ServerApi<'_>, HudOwner) -> Result<Vec<Send>, ApiError>,
) -> mlua::Result<actions::LuaPair> {
    let result = actions::act(lua, ctx, |api| write(api, HudOwner(id.0)))?;
    if matches!(result.0, Value::Boolean(true)) {
        let mut registries = registries.borrow_mut();
        if !registries.hud_writers.contains(&id) {
            registries.hud_writers.push(id);
        }
    }
    Ok(result)
}

fn install_sdk(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    players::install(lua, dlmp, id, registries, dispatch)?;
    body::install(lua, dlmp, id, registries, dispatch)?;
    dialogs::install(lua, dlmp, id, registries, dispatch)?;
    elements::install(lua, dlmp, id, registries, dispatch)?;
    hud::install(lua, dlmp, id, registries, dispatch)?;
    input::install(lua, dlmp, id, registries, dispatch)?;
    lists::install(lua, dlmp, id, registries, dispatch)?;
    server::install(lua, dlmp, id, registries, dispatch)?;
    vehicles::install(lua, dlmp, id, registries, dispatch)?;
    voice::install(lua, dlmp, id, registries, dispatch)?;
    weapons::install(lua, dlmp, id, registries, dispatch)?;
    world::install(lua, dlmp, id, registries, dispatch)?;
    Ok(())
}

/// Human-readable rendering for `print` arguments; mirrors what a script author expects.
fn display_value(v: &Value) -> String {
    match v {
        Value::Nil => "nil".into(),
        Value::Boolean(b) => b.to_string(),
        Value::Integer(i) => i.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.to_string_lossy().to_string(),
        other => format!("<{}>", other.type_name()),
    }
}
