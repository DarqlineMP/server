//! Events between resources (ADR 0129): a resource raises the events its manifest declares, and the handlers of its own
//! and of the resources that depend on it run before `dlmp.trigger_event` returns; in the resource's own
//! `resource_stop`, once that handler returns.

use mlua::{Function, Lua, MultiValue, Table};
use tracing::warn;

use super::super::dispatch::{self, SharedDispatch, Watchdog};
use super::super::elements::{ElementId, is_ancestor};
use super::super::lua_time::{Call, CallKind};
use super::super::manifest::{MAX_EVENT_NAME, event_name_ok};
use super::super::marshal::{self, Owned};
use super::super::registry::{SharedRegistries, StopEvents};
use super::super::{NestedContext, ResourceId, SCRIPT_ERRORS, vm_watchdog};

/// The publisher and the short name of an event between resources, `<resource>:<event>`; None for a built-in name,
/// which has no `:`.
pub(super) fn split(event: &str) -> Option<(&str, &str)> {
    event.rsplit_once(':')
}

/// Why resource `this` may not subscribe to `publisher:event`, None when it may: its own declared events and the events
/// of its dependencies, checked against the publisher's manifest while the publisher runs.
pub(super) fn subscription_refusal(
    registries: &SharedRegistries,
    this: &str,
    dependencies: &[String],
    own: &[String],
    publisher: &str,
    event: &str,
) -> Option<String> {
    // The form is checked even while the publisher is down: no manifest can declare such a name.
    if !event_name_ok(event) {
        return Some(format!(
            "event '{event}' needs a name of [a-z0-9_], 1..{MAX_EVENT_NAME} bytes"
        ));
    }
    if publisher == this {
        return (!own.iter().any(|e| e == event))
            .then(|| format!("'{this}' does not declare the event '{event}' in [server] events"));
    }
    if !dependencies.iter().any(|d| d == publisher) {
        return Some(format!(
            "'{publisher}' is not a declared dependency of '{this}' (add it to [server] dependencies)"
        ));
    }
    match registries.borrow().declares_event(publisher, event) {
        Some(false) => Some(format!("'{publisher}' does not declare the event '{event}'")),
        _ => None,
    }
}

/// The most events a resource raises in its own `resource_stop`, which wait for that handler to return.
pub(crate) const MAX_STOP_EVENTS: usize = 4096;

/// `dlmp.trigger_event(event, ...)`: raises one of the resource's declared events, by its short name.
#[allow(clippy::too_many_arguments)]
pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    name: &str,
    events: Vec<String>,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
    watchdog: &Watchdog,
) -> mlua::Result<()> {
    let reg = registries.clone();
    let disp = dispatch.clone();
    let wd = watchdog.clone();
    let this = name.to_string();
    dlmp.set(
        "trigger_event",
        lua.create_function(move |_, (event, args): (String, MultiValue)| {
            if !events.contains(&event) {
                return Err(mlua::Error::RuntimeError(format!(
                    "'{this}' does not declare the event '{event}' in [server] events"
                )));
            }
            // Copied out once, before any handler runs: a bad argument fails the publisher, not a subscriber.
            let args = marshal::to_owned_multi(args)?;
            let event = format!("{this}:{event}");
            match queue_while_stopping(&reg, id, &event, args)? {
                Some(args) => raise(&reg, &disp, Some(&wd), id, &event, &args),
                None => Ok(()),
            }
        })?,
    )?;
    Ok(())
}

// Queues `event` when `publisher` raises it while the handlers of its `resource_stop` run (in its own, or in an export
// another resource's handler calls), where its handlers would spend the stop's time limit: a resource that announces an
// end for every player reaches every subscriber. Gives `args` back otherwise.
fn queue_while_stopping(
    registries: &SharedRegistries,
    publisher: ResourceId,
    event: &str,
    args: Vec<Owned>,
) -> mlua::Result<Option<Vec<Owned>>> {
    let mut reg = registries.borrow_mut();
    let Some(stop) = reg.stop_events.last_mut().filter(|s| s.publisher == publisher) else {
        return Ok(Some(args));
    };
    let weight = marshal::weight(&args);
    if stop.queue.len() >= MAX_STOP_EVENTS || weight > stop.weight_left {
        return Err(mlua::Error::RuntimeError(format!(
            "a stopping resource raises at most {MAX_STOP_EVENTS} events of {} MiB of arguments together",
            marshal::MAX_COPY_BYTES / (1024 * 1024)
        )));
    }
    stop.weight_left -= weight;
    stop.queue.push((event.to_string(), args));
    Ok(None)
}

/// Runs the events the publisher of `stop` raised during its `resource_stop`, in order, after the stop's handlers
/// returned: each handler on its own time limit, none on the publisher's.
pub(crate) fn deliver_stop_events(registries: &SharedRegistries, dispatch: &SharedDispatch, stop: StopEvents) {
    for (event, args) in &stop.queue {
        if let Err(e) = raise(registries, dispatch, None, stop.publisher, event, args) {
            warn!(target: SCRIPT_ERRORS, "'{event}' raised in resource_stop: {e}");
        }
    }
}

/// Runs the handlers of `event` sourced at the publisher's resource root, by priority and then registration across all
/// resources. A handler's failure is logged; the publisher fails only past the nesting cap or its own time limit, which
/// a stop's delivery has none of.
fn raise(
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
    publisher_watchdog: Option<&Watchdog>,
    publisher: ResourceId,
    event: &str,
    args: &[Owned],
) -> mlua::Result<()> {
    let _nesting = dispatch::enter_nested(dispatch)?;
    let source = ElementId::ResourceRoot(publisher);
    let handlers: Vec<Function> = {
        let reg = registries.borrow();
        let mut matched: Vec<_> = reg
            .events
            .iter()
            .filter(|h| h.event == event && (h.element == source || (h.propagate && is_ancestor(h.element, source))))
            .collect();
        matched.sort_by_key(|h| (h.priority.rank(), h.seq));
        matched.iter().map(|h| h.func.clone()).collect()
    };
    for func in handlers {
        // The VM of a resource that stopped since is gone, and its handlers with it.
        let Some(lua) = func.weak_lua().try_upgrade() else {
            continue;
        };
        if let Err(e) = super::without_issuer(registries, || call(&lua, &func, event, source, args)) {
            warn!(target: SCRIPT_ERRORS, "'{event}' handler error: {e}");
        }
        // The handler ran under its own time limit while the publisher's went on, unchecked by its hook.
        if publisher_watchdog.is_some_and(Watchdog::expired) {
            return Err(mlua::Error::RuntimeError(dispatch::TIME_LIMIT_ERROR.into()));
        }
    }
    Ok(())
}

/// One handler in its own VM: its context, its time limit, its own copy of the arguments; return values are ignored.
fn call(lua: &Lua, func: &Function, event: &str, source: ElementId, args: &[Owned]) -> mlua::Result<()> {
    let watchdog = vm_watchdog(lua)?;
    let _context = NestedContext::enter(lua, Some(event), Some(source))?;
    let guard = watchdog.arm(Call::new(CallKind::Event, event, func));
    let result = marshal::into_multi(lua, args).and_then(|a| func.call::<()>(a));
    // A handler that caught the guard's error itself (`pcall`) still ran past its time.
    match result {
        Ok(()) if guard.expired() => Err(mlua::Error::RuntimeError(dispatch::TIME_LIMIT_ERROR.into())),
        r => r,
    }
}
