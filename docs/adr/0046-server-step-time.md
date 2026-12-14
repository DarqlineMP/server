# Domain code does not read the clock: every server step has one time

Status: Accepted (2026-11-05); revised 2026-12-13: resources read the step time (`dlmp.uptime_ms`) and calendar (`dlmp.unix_time`)

## Context

When every part of the server reads the system clock for itself, two checks of one packet see two different times, and a
comparison at the edge of a window depends on which check runs first. Tests then need hooks in production code that age
one timestamp of one subsystem at a time, and such a test never exercises the rest of the world moving on. The server is
single-threaded per step, so nothing requires each decision to have its own time.

## Decision

- **Step time:** one `Instant` per server step: receiving a packet, a timer tick, a lifecycle transition, a deadline, a
  console command. Only the server loop sets it, at the entry of the step (`Session::set_now`); it never goes back.
  `Session`, `Roster`, the server facade, `event_dispatch` and Lua timers read it; domain modules receive it as a
  parameter. A resource reads it with `dlmp.uptime_ms`, in whole milliseconds since the server started, and measures
  how long something in the game took without the calendar, which may go back.
- **It lives in one place,** the `Roster`. `Session` sets and reads it there; the facade sees it through the `Roster`.
- **Calendar time follows the step too.** The loop anchors a wall-clock reading (unix seconds) at start and on every
  tick. Everything dated on the calendar (the expiry of a web sign-in token or a ban, the `saved_at` stamp of a saved map,
  the realtime mode of the world clock, the calendar a resource reads with `dlmp.unix_time`) is the step time converted
  through that anchor. A headless test sets the anchor as a change of the computer's clock would.
- **Only limits on real execution read the real clock:** the server loop (step time, timer schedule, uptime), the time
  limit of a Lua callback, the time limit of a storage statement, log throttling, and the rate and flood limits of the
  control connections and the voice relay, which run off the server loop and have no step. They bound how long code
  actually runs, how much it logs and how fast a peer may send, not game time.
- **Tests move the step time** (`Session::advance`); there are no hooks that age one subsystem. A test that needs time to
  pass lets all of it pass: every other timer of the world runs too.

## Consequences

- All decisions of one step see the same time, so checks on the edge of a window do not depend on their order.
- Domain code does not call `Instant::now()` or `SystemTime::now()`; it takes the step's time and calendar. The real
  clock is read only by the server loop (`src/server_loop/`, [ADR 0063](0063-server-loop-in-the-library.md)),
  `main.rs` and the limits listed above.
- A step that was not opened sees the time of the previous one. That is why only the entry points of the server loop set
  the time.

## Alternatives considered

- **Pass `now` to every method of the roster and the facade.** The most explicit option, but time would appear in hundreds
  of signatures and in every Lua binding, with no gain over a step time: the step is single-threaded anyway.
- **A clock adapter (a trait, or an enum of real and manual clocks).** It gives a real seam, but a manual clock is mutable
  state shared between the test and the session, again with no gain over a step time.
