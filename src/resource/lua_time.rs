//! The Lua time of the resources for `perf`: every entry into a resource's Lua that the time limit guards is timed and
//! counted for its resource, and the slowest calls of a window are kept with the place of their function. A call's own
//! time leaves out the exports it called, which count for their own resource, so the resources' times add up to the
//! time the server spent in Lua.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::Function;
use tracing::warn;

use crate::perf::{LuaCall, LuaTimes, ResourceLuaTime};
use crate::rate_limit::RateLimit;

/// The slowest calls one report lists.
pub(crate) const SLOWEST_CALLS: usize = 5;

// Slow call warnings: this many at once, then one every five seconds; the rest are counted in the next one.
const WARN_BURST: f32 = 5.0;
const WARN_PER_SEC: f32 = 0.2;

/// What an entry into a resource's Lua runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CallKind {
    /// A script or module at the resource's start.
    Load,
    Event,
    /// A player's chat command.
    Command,
    /// A console command of the resource.
    Console,
    Timer,
    /// A function a request or a player's answer calls back: a dialog, a storage answer and the like.
    Callback,
    /// A task resumed with the answer it waited for.
    Task,
    /// A function another resource called.
    Export,
}

impl CallKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            CallKind::Load => "load",
            CallKind::Event => "event",
            CallKind::Command => "command",
            CallKind::Console => "console",
            CallKind::Timer => "timer",
            CallKind::Callback => "callback",
            CallKind::Task => "task",
            CallKind::Export => "export",
        }
    }
}

/// A timed entry: its kind, what it is called (the event, the command, the export, the callback's kind, what a task
/// waited for, the file a load runs; empty for a timer) and the function it runs, whose place is looked up only for a
/// call slow enough to be reported.
#[derive(Clone, Copy)]
pub(crate) struct Call<'a> {
    kind: CallKind,
    name: &'a str,
    func: Option<&'a Function>,
}

impl<'a> Call<'a> {
    pub(crate) fn new(kind: CallKind, name: &'a str, func: &'a Function) -> Call<'a> {
        Call {
            kind,
            name,
            func: Some(func),
        }
    }

    /// A script of the resource, `chunk` its file.
    pub(crate) fn load(chunk: &'a str) -> Call<'a> {
        Call {
            kind: CallKind::Load,
            name: chunk,
            func: None,
        }
    }
}

/// Where a Lua function is defined, `file.lua:line`; None for a function of the server.
fn place(func: &Function) -> Option<String> {
    let info = func.info();
    let line = info.line_defined?;
    let source = info.source?;
    // `@` and `=` mark a chunk name that is not the source itself.
    let source = source.strip_prefix(['@', '=']).unwrap_or(&source);
    Some(format!("{source}:{line}"))
}

/// The resources' Lua time over a `perf` window; the watchdog of each resource feeds it through its `Meter`.
#[derive(Clone, Default)]
pub(crate) struct LuaClock(Rc<RefCell<Clock>>);

#[derive(Default)]
struct Clock {
    /// One per resource name started since the server did: a reloaded resource adds to its line.
    tallies: Vec<Tally>,
    /// Of each timed call running now, innermost last: the time of the calls nested in it, which is not its own.
    nested: Vec<Duration>,
    /// Slowest first, at most `SLOWEST_CALLS`.
    slowest: Vec<LuaCall>,
    /// A call whose own time is longer is logged; None logs none.
    slow_after: Option<Duration>,
    warnings: Option<RateLimit>,
    /// Slow calls not logged since the last warning.
    unlogged: u64,
}

#[derive(Default)]
struct Tally {
    resource: String,
    calls: u64,
    total: Duration,
    max: Duration,
    slow: u64,
}

impl LuaClock {
    /// The meter of the resource `name`; a resource of the same name started before shares it.
    pub(crate) fn meter(&self, name: &str) -> Meter {
        let mut clock = self.0.borrow_mut();
        let slot = match clock.tallies.iter().position(|t| t.resource == name) {
            Some(slot) => slot,
            None => {
                clock.tallies.push(Tally {
                    resource: name.to_string(),
                    ..Tally::default()
                });
                clock.tallies.len() - 1
            }
        };
        Meter {
            clock: self.clone(),
            slot,
        }
    }

    pub(crate) fn set_slow_after(&self, after: Option<Duration>) {
        self.0.borrow_mut().slow_after = after;
    }

    /// Closes the window: the resources that ran Lua in it, most time first, and its slowest calls.
    pub(crate) fn take(&self) -> LuaTimes {
        let mut clock = self.0.borrow_mut();
        let mut resources: Vec<ResourceLuaTime> = clock
            .tallies
            .iter_mut()
            .filter(|t| t.calls > 0)
            .map(|t| {
                let tally = std::mem::replace(
                    t,
                    Tally {
                        resource: t.resource.clone(),
                        ..Tally::default()
                    },
                );
                ResourceLuaTime {
                    resource: tally.resource,
                    calls: tally.calls,
                    total: tally.total,
                    max: tally.max,
                    slow: tally.slow,
                }
            })
            .collect();
        resources.sort_by_key(|r| std::cmp::Reverse(r.total));
        LuaTimes {
            resources,
            slowest: std::mem::take(&mut clock.slowest),
        }
    }
}

/// A resource's place on the `LuaClock`. Calls open and close in nested order, as the scopes of the watchdog do.
#[derive(Clone)]
pub(crate) struct Meter {
    clock: LuaClock,
    slot: usize,
}

impl Meter {
    pub(crate) fn open(&self) {
        self.clock.0.borrow_mut().nested.push(Duration::ZERO);
    }

    /// Ends the call opened last, which ran from `started` to `ended`.
    pub(crate) fn close(&self, call: &Call<'_>, started: Instant, ended: Instant) {
        let took = ended.saturating_duration_since(started);
        let warning = {
            let mut clock = self.clock.0.borrow_mut();
            let clock = &mut *clock;
            let nested = clock.nested.pop().unwrap_or_default();
            if let Some(outer) = clock.nested.last_mut() {
                *outer += took;
            }
            let own = took.saturating_sub(nested);
            let slow = clock.slow_after.is_some_and(|after| own > after);
            let tally = &mut clock.tallies[self.slot];
            tally.calls += 1;
            tally.total += own;
            tally.max = tally.max.max(own);
            tally.slow += u64::from(slow);
            let ranks = clock.slowest.len() < SLOWEST_CALLS || clock.slowest.last().is_some_and(|s| own > s.took);
            if !slow && !ranks {
                return;
            }
            let record = LuaCall {
                took: own,
                resource: tally.resource.clone(),
                kind: call.kind.name(),
                name: call.name.to_string(),
                at: call.func.and_then(place),
            };
            let limit = clock
                .warnings
                .get_or_insert_with(|| RateLimit::new(WARN_BURST, WARN_PER_SEC, ended));
            let warning = match slow {
                false => None,
                true if limit.allow(ended) => Some((record.clone(), std::mem::take(&mut clock.unlogged))),
                true => {
                    clock.unlogged += 1;
                    None
                }
            };
            if ranks {
                let at = clock.slowest.partition_point(|s| s.took >= own);
                clock.slowest.insert(at, record);
                clock.slowest.truncate(SLOWEST_CALLS);
            }
            warning
        };
        if let Some((record, unlogged)) = warning {
            let mut what = record.kind.to_string();
            if !record.name.is_empty() {
                what.push_str(&format!(" '{}'", record.name));
            }
            if let Some(at) = &record.at {
                what.push_str(&format!(" at {at}"));
            }
            let unlogged = match unlogged {
                0 => String::new(),
                n => format!("; {n} slow calls before it were not logged"),
            };
            warn!(
                resource = %record.resource,
                "slow Lua call: {what} took {:.1} ms{unlogged}",
                record.took.as_secs_f64() * 1000.0
            );
        }
        // Looking up the place and writing the warning are not the Lua time of the call this one is nested in either.
        if let Some(outer) = self.clock.0.borrow_mut().nested.last_mut() {
            *outer += Instant::now().saturating_duration_since(ended);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(meter: &Meter, call: Call<'_>, start: Instant, ms: u64) {
        meter.open();
        meter.close(&call, start, start + Duration::from_millis(ms));
    }

    #[test]
    fn the_slowest_calls_stay_in_order_and_the_window_starts_over() {
        let clock = LuaClock::default();
        let a = clock.meter("a");
        let b = clock.meter("b");
        let start = Instant::now();
        for ms in [3, 9, 1, 7, 5, 8, 2] {
            run(&a, Call::load("server.lua"), start, ms);
        }
        run(&b, Call::load("main.lua"), start, 4);
        let times = clock.take();
        let took: Vec<u64> = times.slowest.iter().map(|c| c.took.as_millis() as u64).collect();
        assert_eq!(took, [9, 8, 7, 5, 4]);
        assert_eq!(times.slowest[4].resource, "b");
        assert_eq!(times.resources.len(), 2);
        assert_eq!(
            (times.resources[0].resource.as_str(), times.resources[0].calls),
            ("a", 7)
        );
        assert_eq!(times.resources[0].total, Duration::from_millis(35));
        assert_eq!(times.resources[0].max, Duration::from_millis(9));
        assert_eq!(clock.take(), LuaTimes::default());
    }

    #[test]
    fn a_nested_call_counts_for_its_own_resource_only() {
        let clock = LuaClock::default();
        let (a, b) = (clock.meter("a"), clock.meter("b"));
        // Ahead of the clock, so the work `close` does after the nested call's end adds nothing to the outer call.
        let start = Instant::now() + Duration::from_secs(3600);
        a.open();
        b.open();
        b.close(
            &Call::load("b.lua"),
            start + Duration::from_millis(2),
            start + Duration::from_millis(9),
        );
        a.close(&Call::load("a.lua"), start, start + Duration::from_millis(10));
        let times = clock.take();
        let total = |name: &str| times.resources.iter().find(|r| r.resource == name).map(|r| r.total);
        assert_eq!(total("a"), Some(Duration::from_millis(3)));
        assert_eq!(total("b"), Some(Duration::from_millis(7)));
        assert_eq!(times.slowest[0].resource, "b");
    }

    #[test]
    fn the_bookkeeping_of_a_nested_call_is_not_the_outer_call_s_time() {
        let clock = LuaClock::default();
        let (a, b) = (clock.meter("a"), clock.meter("b"));
        let start = Instant::now()
            .checked_sub(Duration::from_millis(100))
            .expect("an instant 100 ms ago");
        a.open();
        b.open();
        // `b` ended 99 ms before its close returned, as if writing its record had taken that long.
        b.close(&Call::load("b.lua"), start, start + Duration::from_millis(1));
        a.close(&Call::load("a.lua"), start, Instant::now());
        let times = clock.take();
        let a = times.resources.iter().find(|r| r.resource == "a").expect("a ran");
        assert!(a.total < Duration::from_millis(50), "{times:?}");
    }

    #[test]
    fn a_restarted_resource_adds_to_its_line() {
        let clock = LuaClock::default();
        let start = Instant::now();
        run(&clock.meter("a"), Call::load("server.lua"), start, 1);
        run(&clock.meter("a"), Call::load("server.lua"), start, 1);
        let times = clock.take();
        assert_eq!(times.resources.len(), 1);
        assert_eq!(times.resources[0].calls, 2);
    }

    #[test]
    fn slow_calls_are_counted_past_the_threshold() {
        let clock = LuaClock::default();
        clock.set_slow_after(Some(Duration::from_millis(5)));
        let a = clock.meter("a");
        let start = Instant::now();
        for ms in [5, 6, 50] {
            run(&a, Call::load("server.lua"), start, ms);
        }
        assert_eq!(clock.take().resources[0].slow, 2);
    }
}
