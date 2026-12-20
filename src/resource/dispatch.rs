//! Scoped dispatch context: bindings reach `ServerApi` only while the host runs a dispatch under `with_api`. The facade
//! is a short-lived borrow of `Session`, so it can't be captured by 'static closures; its pointer is installed into a
//! shared cell for one dispatch and cleared by RAII. Produced `Send`s are collected and returned, delivered after the
//! borrow ends.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::debug::Debug;
use mlua::{HookTriggers, Lua, Thread, VmState};

use super::lua_time::{Call, Meter};
use crate::sdk::ServerApi;
use crate::session::Send;

/// Wall-clock budget per Lua callback or script load: a kill switch, not a scheduler.
pub(crate) const CALLBACK_TIME_LIMIT: Duration = Duration::from_secs(1);

#[cfg(test)]
thread_local! {
    static TEST_TIME_LIMIT: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// Shortens the budget on this thread until dropped, for tests that run into it on purpose. Per test, not a shorter
/// constant: a normal callback stalled by a loaded machine must not read as a timeout.
#[cfg(test)]
pub(crate) fn short_time_limit() -> impl Drop {
    test_time_limit(Duration::from_millis(50))
}

/// Sets the budget on this thread until dropped: also a longer one, for a test whose callback does at full scale what
/// an unoptimized build on a loaded machine takes about the budget for.
#[cfg(test)]
pub(crate) fn test_time_limit(limit: Duration) -> impl Drop {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_TIME_LIMIT.set(None);
        }
    }
    TEST_TIME_LIMIT.set(Some(limit));
    Reset
}

fn time_limit() -> Duration {
    #[cfg(test)]
    if let Some(limit) = TEST_TIME_LIMIT.get() {
        return limit;
    }
    CALLBACK_TIME_LIMIT
}

pub(crate) const TIME_LIMIT_ERROR: &str = "resource callback exceeded the time limit";

/// Memory one resource VM may hold; an allocation past it raises `not enough memory` in the running callback.
pub(crate) const VM_MEMORY_LIMIT: usize = 256 * 1024 * 1024;

/// Pause of each resource VM's incremental collector, in percent of the heap the last cycle left. Lua's 200 lets the
/// heap grow without bound when all garbage is handles, whose finalizers keep them a cycle longer (ADR 0122). Lua 5.4
/// stores the pause in steps of 4, so 150 takes effect as 148.
pub(crate) const VM_GC_PAUSE: std::ffi::c_int = 150;

#[cfg(test)]
thread_local! {
    static TEST_MEMORY_LIMIT: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Lowers the memory limit of the VMs created on this thread until dropped.
#[cfg(test)]
pub(crate) fn test_memory_limit(limit: usize) -> impl Drop {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_MEMORY_LIMIT.set(None);
        }
    }
    TEST_MEMORY_LIMIT.set(Some(limit));
    Reset
}

pub(crate) fn memory_limit() -> usize {
    #[cfg(test)]
    if let Some(limit) = TEST_MEMORY_LIMIT.get() {
        return limit;
    }
    VM_MEMORY_LIMIT
}

/// How many VM instructions between watchdog checks. Coarse on purpose: cheap
/// enough to leave always-on, frequent enough to catch a busy loop within ~ms.
pub(crate) const WATCHDOG_STRIDE: u32 = 10_000;

/// Cap on nested calls between resources, export calls and raised events together: stops `a -> b -> a` recursion before
/// it blows the native stack (the watchdog would be too late).
pub(crate) const MAX_NESTING: u32 = 16;

pub(crate) struct DispatchCtx {
    /// Type-erased `*mut ServerApi<'_>`; `Some` only inside `ResourceHost::with_api`.
    api: Option<NonNull<()>>,
    pub(crate) sends: Vec<Send>,
    /// Current nesting of calls between resources; guarded by `enter_nested`. A `Cell` so it is touched through short
    /// shared borrows, never held across the call.
    nesting: Cell<u32>,
    /// Liveness shared by the player handles of each connected player id, by id.
    pub(crate) player_lives: HashMap<u32, Rc<Cell<bool>>>,
    /// The step time of the latest `with_api` (ADR 0046). Kept through `suspend`, so a timer armed by a top-level chunk
    /// counts from the step that started its resource; `None` before the first step.
    pub(crate) now: Option<Instant>,
    /// The step the event being delivered was raised in; `None` outside the delivery of an event.
    pub(crate) raised: Option<Instant>,
    /// What `print` wrote while a console command ran: the command's answer for a remote console. `None` outside one.
    pub(crate) console_output: Option<String>,
}

/// The longest answer kept of one console command; what `print` writes past it reaches only the log.
pub(crate) const MAX_CONSOLE_OUTPUT: usize = 64 * 1024;

pub(crate) type SharedDispatch = Rc<RefCell<DispatchCtx>>;

pub(crate) fn new_shared() -> SharedDispatch {
    Rc::new(RefCell::new(DispatchCtx {
        api: None,
        sends: Vec::new(),
        nesting: Cell::new(0),
        player_lives: HashMap::new(),
        now: None,
        raised: None,
        console_output: None,
    }))
}

/// RAII installation of the facade pointer; dropping clears it even if the
/// dispatch panics, so a stale pointer can never survive the scope.
pub(crate) struct ApiScope<'a> {
    ctx: &'a SharedDispatch,
}

pub(crate) fn install<'s>(ctx: &'s SharedDispatch, api: &mut ServerApi<'_>) -> ApiScope<'s> {
    let mut c = ctx.borrow_mut();
    debug_assert!(c.api.is_none(), "nested dispatch contexts are not supported");
    c.now = Some(api.now());
    c.api = Some(NonNull::from(api).cast::<()>());
    ApiScope { ctx }
}

impl Drop for ApiScope<'_> {
    fn drop(&mut self) {
        self.ctx.borrow_mut().api = None;
    }
}

/// Removes the facade for top-level script execution: actions are valid only in handler/timer dispatch, even when the
/// whole start runs under `with_api`.
pub(crate) struct SuspendScope<'a> {
    ctx: &'a SharedDispatch,
    saved: Option<NonNull<()>>,
}

pub(crate) fn suspend(ctx: &SharedDispatch) -> SuspendScope<'_> {
    let saved = ctx.borrow_mut().api.take();
    SuspendScope { ctx, saved }
}

impl Drop for SuspendScope<'_> {
    fn drop(&mut self) {
        self.ctx.borrow_mut().api = self.saved;
    }
}

/// A facade is installed; preconditions check this up front instead of failing halfway.
pub(crate) fn is_installed(ctx: &SharedDispatch) -> bool {
    ctx.borrow().api.is_some()
}

/// Runs action `f` against the installed facade and send queue; outside a dispatch it is a Lua error. The streaming pass
/// the callback's earlier changes deferred runs first, so the action sees what each client is shown (ADR 0035).
pub(crate) fn access<R>(
    ctx: &SharedDispatch,
    f: impl FnOnce(&mut ServerApi<'_>, &mut Vec<Send>) -> R,
) -> mlua::Result<R> {
    run(ctx, true, f)
}

/// `access` for an action whose result and packets do not depend on what clients are shown (an entity created or
/// destroyed, a world change): the deferred streaming pass keeps waiting, for one pass after the callback.
pub(crate) fn access_deferred<R>(
    ctx: &SharedDispatch,
    f: impl FnOnce(&mut ServerApi<'_>, &mut Vec<Send>) -> R,
) -> mlua::Result<R> {
    run(ctx, false, f)
}

/// Reads through the facade without sending anything; the deferred streaming pass keeps waiting, so `f` must not consult
/// what clients are shown (such a read goes through `access`).
/// Whether a dispatch is open: inside handlers and timers, not while the resource's scripts load.
pub(crate) fn in_dispatch(ctx: &SharedDispatch) -> bool {
    ctx.borrow().api.is_some()
}

pub(crate) fn read<R>(ctx: &SharedDispatch, f: impl FnOnce(&mut ServerApi<'_>) -> R) -> mlua::Result<R> {
    run(ctx, false, |api, _| f(api))
}

fn run<R>(
    ctx: &SharedDispatch,
    flush_first: bool,
    f: impl FnOnce(&mut ServerApi<'_>, &mut Vec<Send>) -> R,
) -> mlua::Result<R> {
    let mut c = ctx.borrow_mut();
    let Some(ptr) = c.api else {
        return Err(mlua::Error::RuntimeError(
            "dlmp action outside a dispatch context (only valid inside handlers and timers)".into(),
        ));
    };
    // SAFETY: `ptr` comes from a live `&mut ServerApi` and is cleared when that scope drops, so it outlives this call. The
    // host is single-threaded and the facade never re-enters Lua, so no aliasing exists while `f` runs; nothing escapes (owned
    // returns only).
    let api: &mut ServerApi = unsafe { &mut *ptr.as_ptr().cast() };
    let c = &mut *c;
    let before = c.sends.len();
    if flush_first {
        api.flush_stream_batch();
    }
    let result = f(api, &mut c.sends);
    // A streaming pass the action ran early belongs before the action's own sends.
    let flushed = api.take_flushed_streams();
    if !flushed.is_empty() {
        c.sends.splice(before..before, flushed);
    }
    Ok(result)
}

/// Enters a call into other resources, an export call or a raised event: bumps the nesting counter (Lua error past
/// MAX_NESTING) and returns a guard that decrements on drop. No `DispatchCtx` borrow is held while the nested Lua runs.
pub(crate) fn enter_nested(ctx: &SharedDispatch) -> mlua::Result<NestingGuard> {
    let c = ctx.borrow();
    let depth = c.nesting.get() + 1;
    if depth > MAX_NESTING {
        return Err(mlua::Error::RuntimeError(format!(
            "nesting exceeded {MAX_NESTING} export calls and events between resources (recursion?)"
        )));
    }
    c.nesting.set(depth);
    Ok(NestingGuard { ctx: ctx.clone() })
}

pub(crate) struct NestingGuard {
    ctx: SharedDispatch,
}

impl Drop for NestingGuard {
    fn drop(&mut self) {
        let c = self.ctx.borrow();
        c.nesting.set(c.nesting.get().saturating_sub(1));
    }
}

/// Per-VM watchdog: `arm()` sets a deadline the VM instruction hook enforces; disarmed outside host-driven calls.
/// `arm()` is a STACK: a re-entry into the same VM (`A -> A`, `A -> B -> A`) saves and restores the outer deadline, so the
/// outer callback keeps its guard.
#[derive(Clone)]
pub(crate) struct Watchdog {
    deadline: Rc<Cell<Option<Instant>>>,
    /// Where the calls `arm` guards count their time (`perf`); None for a Lua state the host does not run.
    meter: Option<Meter>,
}

impl Watchdog {
    pub(crate) fn new() -> Watchdog {
        Watchdog {
            deadline: Rc::new(Cell::new(None)),
            meter: None,
        }
    }

    /// A watchdog that also times the calls it guards on `meter`.
    pub(crate) fn metered(meter: Meter) -> Watchdog {
        Watchdog {
            meter: Some(meter),
            ..Watchdog::new()
        }
    }

    #[cfg(test)]
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.deadline.get()
    }

    /// Whether the armed callback ran past its deadline.
    pub(crate) fn expired(&self) -> bool {
        self.deadline.get().is_some_and(|deadline| Instant::now() > deadline)
    }

    /// Guards `call`, an entry into the VM with a time limit of its own, and times it.
    pub(crate) fn arm<'a>(&self, call: Call<'a>) -> WatchdogScope<'a> {
        let now = Instant::now();
        let timing = self.meter.as_ref().map(|meter| {
            meter.open();
            Timing {
                meter: meter.clone(),
                call,
                started: now,
            }
        });
        self.arm_until(now + time_limit(), timing)
    }

    /// Like `arm`, but never past the deadline already armed: code that runs inside a callback on its behalf, as a
    /// module loaded by `require`, takes no time of its own, and its time counts for that callback.
    pub(crate) fn arm_within(&self) -> WatchdogScope<'static> {
        let fresh = Instant::now() + time_limit();
        self.arm_until(self.deadline.get().map_or(fresh, |armed| armed.min(fresh)), None)
    }

    fn arm_until<'a>(&self, deadline: Instant, timing: Option<Timing<'a>>) -> WatchdogScope<'a> {
        let previous = self.deadline.replace(Some(deadline));
        WatchdogScope {
            cell: self.deadline.clone(),
            previous,
            deadline,
            timing,
        }
    }
}

/// Enforces `watchdog` on the thread running now: the main thread outside Lua, the calling thread inside a binding.
/// Fails only when the VM is out of memory.
pub(crate) fn hook_running(lua: &Lua, watchdog: &Watchdog) -> mlua::Result<()> {
    lua.set_hook(watchdog_triggers(), watchdog_hook(watchdog.clone()))
}

/// Enforces `watchdog` on a task's thread. A hook belongs to one thread: a new thread inherits Lua's hook but not
/// mlua's callback, so mlua clears it at its first check, and each task thread needs its own.
pub(crate) fn hook_thread(thread: &Thread, watchdog: &Watchdog) -> mlua::Result<()> {
    thread.set_hook(watchdog_triggers(), watchdog_hook(watchdog.clone()))
}

fn watchdog_triggers() -> HookTriggers {
    HookTriggers::new().every_nth_instruction(WATCHDOG_STRIDE)
}

fn watchdog_hook(watchdog: Watchdog) -> impl Fn(&Lua, &Debug) -> mlua::Result<VmState> {
    move |_, _| {
        if watchdog.expired() {
            Err(mlua::Error::RuntimeError(TIME_LIMIT_ERROR.into()))
        } else {
            Ok(VmState::Continue)
        }
    }
}

pub(crate) struct WatchdogScope<'a> {
    cell: Rc<Cell<Option<Instant>>>,
    /// The deadline in effect before this scope armed; restored on drop so a
    /// nested arm never disarms the callback it was nested inside.
    previous: Option<Instant>,
    deadline: Instant,
    timing: Option<Timing<'a>>,
}

struct Timing<'a> {
    meter: Meter,
    call: Call<'a>,
    started: Instant,
}

impl WatchdogScope<'_> {
    /// Whether the guarded callback ran past its time limit, even if it caught the guard's error.
    pub(crate) fn expired(&self) -> bool {
        Instant::now() > self.deadline
    }
}

impl Drop for WatchdogScope<'_> {
    fn drop(&mut self) {
        self.cell.set(self.previous);
        if let Some(timing) = &self.timing {
            timing.meter.close(&timing.call, timing.started, Instant::now());
        }
    }
}
