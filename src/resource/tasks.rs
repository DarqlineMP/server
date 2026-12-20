//! Tasks (`dlmp.async`, ADR 0068): coroutines the server owns. A task suspends on the ticket of the request it queued,
//! and the server resumes it with the answer, as a callback of its own. The resource has no way to resume one itself.

use std::net::IpAddr;

use mlua::thread::ThreadStatus;
use mlua::{Function, Lua, MultiValue, Table, Thread, Value};
use tracing::warn;

use super::actions::{self, fail, ok_true};
use super::dispatch::{self, SharedDispatch, Watchdog, WatchdogScope};
use super::lua_time::{Call, CallKind};
use super::registry::{IssuerBinding, SharedRegistries};
use super::{AUTH_FAILED_TEXT, ResourceId};
use crate::sdk::PlayerId;

/// Tasks of one resource waiting at once.
pub(crate) const MAX_TASKS: usize = 256;

/// A connection waiting for the auth resource's decision, by id and connection token.
pub(crate) type PendingKey = (PlayerId, u32);

/// A suspended task and the ticket whose answer resumes it.
pub(crate) struct TaskEntry {
    pub resource: ResourceId,
    pub thread: Thread,
    /// The function the task runs: its place names the task in `perf`.
    pub func: Function,
    pub ticket: u64,
    /// The waiting connection the task signs in: an error that ends the task turns the connection away, and the end of
    /// the connection without a decision drops the task.
    pub pending: Option<PendingKey>,
    /// The request whose handler started the task: `dlmp.issuer()` in it returns that request's issuer (ADR 0132).
    pub issuer: Option<IssuerBinding>,
    /// The address of the auth request whose handler started the task: its password jobs count toward that address's
    /// share after a wait too.
    pub address: Option<IpAddr>,
}

/// The resource a task runs for, and the server wiring a segment needs.
#[derive(Clone)]
pub(crate) struct Owner {
    pub resource: ResourceId,
    pub name: String,
    pub watchdog: Watchdog,
    pub registries: SharedRegistries,
    pub dispatch: SharedDispatch,
}

/// Frames of a task's traceback after the one that raised.
const MAX_TRACEBACK_FRAMES: usize = 20;

/// Installs `dlmp.async` and returns the maker of await variants: `make(name, submit)` is a function that raises where
/// a task cannot suspend, returns the `nil, err` of `submit(...)` at once, and otherwise suspends the task on the ticket
/// `submit` returned until the server resumes it with the answer.
pub(crate) fn install(
    lua: &Lua,
    dlmp: &Table,
    coroutine: &Table,
    raw_xpcall: Function,
    owner: Owner,
) -> mlua::Result<Function> {
    // A task runs `body(fn, ...)`, which returns `true, ...` or `false, text`. An error object becomes text inside the
    // task, under its time limit: past the coroutine, mlua would run its `__tostring` on a thread the limit does not
    // cover. The sandbox's `xpcall` would skip the handler past the deadline and lose the stack of a timed-out task;
    // the hook's own error converts in Rust, with hooks off.
    let (body, make): (Function, Function) = lua
        .load(
            r#"
            local yield, isyieldable, error, xpcall, tostring, traceback = ...
            local function on_error(e)
                return traceback(tostring(e))
            end
            local function body(f, ...)
                return xpcall(f, on_error, ...)
            end
            return body, function(name, submit)
                local message = name .. " can suspend only inside a dlmp.async task"
                return function(...)
                    if not isyieldable() then
                        error(message, 2)
                    end
                    local ticket, err = submit(...)
                    if not ticket then
                        return nil, err
                    end
                    return yield(ticket)
                end
            end
            "#,
        )
        .set_name("=tasks")
        .call((
            coroutine.get::<Function>("yield")?,
            coroutine.get::<Function>("isyieldable")?,
            lua.globals().get::<Function>("error")?,
            raw_xpcall,
            lua.globals().get::<Function>("tostring")?,
            lua.create_function(|lua, message: String| Ok(traceback(lua, message)))?,
        ))?;
    dlmp.set(
        "async",
        lua.create_function(
            move |lua, (f, args): (Value, MultiValue)| -> mlua::Result<actions::LuaPair> {
                let Value::Function(f) = f else {
                    return Err(mlua::Error::RuntimeError("dlmp.async needs a function".into()));
                };
                // A task that runs now, such as the one starting this, waits next and counts already.
                let waiting = {
                    let reg = owner.registries.borrow();
                    let running = reg.running_tasks.iter().filter(|&&r| r == owner.resource).count();
                    reg.tasks.iter().filter(|t| t.resource == owner.resource).count() + running
                };
                if waiting >= MAX_TASKS {
                    return fail(lua, &format!("{MAX_TASKS} tasks are already waiting"));
                }
                let thread = lua.create_thread(body.clone())?;
                let (pending, issuer, address) = {
                    let reg = owner.registries.borrow();
                    let pending = match reg.task_binding {
                        Some((resource, pending)) if resource == owner.resource => Some(pending),
                        _ => None,
                    };
                    let issuer = match &reg.issuer_binding {
                        Some((resource, binding)) if *resource == owner.resource => Some(binding.clone()),
                        _ => None,
                    };
                    (pending, issuer, reg.auth_address)
                };
                // The hook stays on the thread across its waits, so a resume sets none: setting one allocates in the
                // VM and could fail the answer near the memory limit. A task without the hook must not run.
                match dispatch::hook_thread(&thread, &owner.watchdog) {
                    Ok(()) => {
                        // The code before the first wait is part of the caller's callback.
                        let scope = owner.watchdog.arm_within();
                        let mut call = MultiValue::from_vec(vec![Value::Function(f.clone())]);
                        call.extend(args);
                        run(&owner, &scope, thread, f, call, (pending, issuer, address));
                    }
                    Err(e) => failed(&owner, pending, &e.to_string()),
                }
                // Each task counts its own instructions, so a loop of short tasks could run past the deadline between
                // the caller's checks.
                if owner.watchdog.expired() {
                    return Err(mlua::Error::RuntimeError(dispatch::TIME_LIMIT_ERROR.into()));
                }
                Ok(ok_true())
            },
        )?,
    )?;
    Ok(make)
}

/// `message` and the stack of the running task, as Lua's own traceback lists it. Called by the task's error handler, so
/// level 0 is this function and level 1 the handler.
fn traceback(lua: &Lua, mut message: String) -> String {
    message.push_str(
        "
stack traceback:",
    );
    for level in 2.. {
        let Some(line) = lua.inspect_stack(level, |frame| {
            let source = frame.source();
            let short = source.short_src.as_deref().unwrap_or("?");
            let place = if source.what == "C" {
                "[C]".to_string()
            } else {
                format!("{short}:{}", frame.current_line().map_or(-1, |line| line as i64))
            };
            let what = match (frame.names().name, source.what) {
                (Some(name), _) => format!("function '{name}'"),
                (None, "main") => "main chunk".to_string(),
                (None, "C") => "?".to_string(),
                (None, _) => format!("function <{short}:{}>", source.line_defined.unwrap_or(0)),
            };
            format!(
                "
	{place}: in {what}"
            )
        }) else {
            break;
        };
        if level > MAX_TRACEBACK_FRAMES + 1 {
            message.push_str(
                "
	...",
            );
            break;
        }
        message.push_str(&line);
    }
    message
}

/// Runs `thread`, the task of `func`, with `args` until it suspends or ends, within the deadline `scope` armed, with the
/// connection it signs in, the request whose issuer it acts for and the address of the auth request that started it. A suspended task is kept with its ticket; one that
/// failed or ran past the deadline is logged, and the connection it signs in is turned away.
pub(crate) fn run(
    owner: &Owner,
    scope: &WatchdogScope<'_>,
    thread: Thread,
    func: Function,
    args: MultiValue,
    (pending, issuer, address): (Option<PendingKey>, Option<IssuerBinding>, Option<IpAddr>),
) {
    let binding = pending.map(|p| (owner.resource, p));
    let (outer, outer_issuer, outer_address) = {
        let mut reg = owner.registries.borrow_mut();
        let issuer = issuer.clone().map(|b| (owner.resource, b));
        (
            std::mem::replace(&mut reg.task_binding, binding),
            std::mem::replace(&mut reg.issuer_binding, issuer),
            std::mem::replace(&mut reg.auth_address, address),
        )
    };
    owner.registries.borrow_mut().running_tasks.push(owner.resource);
    let result = thread.resume::<MultiValue>(args);
    let signs_in = {
        let mut reg = owner.registries.borrow_mut();
        reg.running_tasks.pop();
        reg.issuer_binding = outer_issuer;
        reg.auth_address = outer_address;
        let signs_in = reg.task_binding.is_some();
        // A decision in this segment also ends the binding of the code that started the task, for the same connection.
        reg.task_binding = match outer {
            Some((_, p)) if !signs_in && Some(p) == pending => None,
            outer => outer,
        };
        signs_in
    };
    let pending = pending.filter(|_| signs_in);
    let finished = thread.status() != ThreadStatus::Resumable;
    match result {
        Ok(values) if finished && matches!(values.front(), Some(Value::Boolean(false))) => {
            let text = values.get(1).map(|e| e.to_string().unwrap_or_default());
            failed(owner, pending, &text.unwrap_or_default());
        }
        // A task that caught the time limit's error itself (`pcall`) still ran past its time.
        Ok(_) if scope.expired() => failed(owner, pending, dispatch::TIME_LIMIT_ERROR),
        Ok(_) if finished => {}
        // Only an await variant suspends a task, and it yields its ticket.
        Ok(values) => match values.front() {
            Some(&Value::Integer(ticket)) if ticket > 0 => owner.registries.borrow_mut().tasks.push(TaskEntry {
                resource: owner.resource,
                thread,
                func,
                ticket: ticket as u64,
                pending,
                issuer,
                address,
            }),
            _ => failed(owner, pending, "the task suspended without a request"),
        },
        Err(e) => failed(owner, pending, &e.to_string()),
    }
}

/// Takes out the task waiting for the answer to `ticket`, so that answer resumes it once.
pub(crate) fn take_waiting(registries: &SharedRegistries, ticket: u64) -> Option<TaskEntry> {
    let mut reg = registries.borrow_mut();
    let at = reg.tasks.iter().position(|t| t.ticket == ticket)?;
    Some(reg.tasks.remove(at))
}

/// Whether `task` may take its answer: false when the connection it signs in ended without the auth resource's
/// decision, also before `player_auth_disconnect` has run. Such a task is dropped.
pub(crate) fn may_resume(owner: &Owner, task: &TaskEntry) -> bool {
    let Some((id, token)) = task.pending else {
        return true;
    };
    let waits = dispatch::read(&owner.dispatch, |api| api.connection_stage(id, token));
    matches!(waits, Ok(Some(true)))
}

/// Resumes `task` with the answer to its `waited` request (`storage`, `HTTP`), on a time limit of its own.
pub(crate) fn resume(owner: &Owner, task: TaskEntry, answer: mlua::Result<MultiValue>, waited: &str) {
    let func = task.func.clone();
    let scope = owner.watchdog.arm(Call::new(CallKind::Task, waited, &func));
    match answer {
        Ok(args) => run(
            owner,
            &scope,
            task.thread,
            task.func,
            args,
            (task.pending, task.issuer, task.address),
        ),
        Err(e) => failed(owner, task.pending, &e.to_string()),
    }
}

/// The auth resource accepted or rejected `pending`: its tasks go on, but no longer sign it in.
pub(crate) fn decided(registries: &SharedRegistries, pending: PendingKey) {
    let mut reg = registries.borrow_mut();
    for task in reg.tasks.iter_mut().filter(|t| t.pending == Some(pending)) {
        task.pending = None;
    }
    if reg.task_binding.is_some_and(|(_, p)| p == pending) {
        reg.task_binding = None;
    }
}

/// Drops the tasks that sign `pending` in: the connection ended without a decision, and they never resume.
pub(crate) fn drop_signing_in(registries: &SharedRegistries, pending: PendingKey) {
    let gone: Vec<TaskEntry> = {
        let mut reg = registries.borrow_mut();
        let (gone, kept) = std::mem::take(&mut reg.tasks)
            .into_iter()
            .partition(|t| t.pending == Some(pending));
        reg.tasks = kept;
        reg.sleeps.retain(|s| !gone.iter().any(|t| t.ticket == s.ticket));
        gone
    };
    drop(gone);
}

#[cfg(test)]
thread_local! {
    static ERRORS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The task errors logged on this thread since the last call.
#[cfg(test)]
pub(crate) fn take_errors() -> Vec<String> {
    ERRORS.take()
}

fn failed(owner: &Owner, pending: Option<PendingKey>, error: &str) {
    warn!(target: super::SCRIPT_ERRORS, "resource '{}': task error: {error}", owner.name);
    #[cfg(test)]
    ERRORS.with_borrow_mut(|errors| errors.push(error.to_string()));
    if let Some((id, token)) = pending {
        // Already accepted or rejected: that decision stands.
        let _ = dispatch::access(&owner.dispatch, |api, sends| {
            if let Ok(rejected) = api.fail_pending(id, token, AUTH_FAILED_TEXT) {
                sends.extend(rejected);
            }
        });
    }
}
