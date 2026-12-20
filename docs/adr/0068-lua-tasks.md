# A resource waits for storage in a task the server resumes

Status: Accepted (2026-11-28); revised 2026-12-20: a task also waits for time, in `dlmp.sleep`, and a running task
counts toward the limit

## Context

Storage answers in a later server step ([ADR 0054](0054-resource-storage.md)), so a sequence of requests, such as an
account lookup that falls back to creating the account, becomes a chain of nested callbacks. The sandbox has no
`coroutine` library: a coroutine the resource resumes itself would run outside the time limit and the dispatch context
the server sets up for every entry into Lua, and nothing would release it when the resource stops. Further storage
backends will add more requests that answer later, so the way a task waits must not depend on SQLite.

## Decision

- **A task is a coroutine the server owns.** `dlmp.async(fn, ...)` creates one for `fn(...)` and runs it at once, inside
  the call, until it first waits or ends. It returns `true`, or `nil, err` when 256 tasks of the resource are already
  waiting, counting the tasks that run at the moment, such as one that starts another; a non-function raises. The resource gets no handle to the task and cannot resume it: only the server does,
  with the answer the task waits for.
- **Await variants of the storage calls.** `dlmp.db.query_await(sql, params?)`, `exec_await(sql, params?)` and
  `transaction_await(statements)` queue the same request as `query`, `exec` and `transaction`, suspend the task until
  the answer, and return what the callback would get: rows, a change count or `true`, or `nil, err`. A full queue
  returns `nil, err` at once, without suspending. A malformed argument raises, as in the callback variants. Outside a
  task, or where Lua cannot suspend (inside a function the server calls back, an export or a library call such as the
  comparator of `table.sort`), an await variant raises before it queues anything. The callback variants stay.
- **Waiting for time.** `dlmp.sleep(ms)` suspends the task for `ms` milliseconds of server time
  ([ADR 0046](0046-server-step-time.md)), counted from the current step and raised to at least 50 ms, the floor of a
  timer's delay, so a loop of sleeps cannot spin the server loop. The timer step whose time reaches it resumes the task
  with no values, after the timers due in that step; tasks whose time passed together resume earliest first. Where
  `dlmp.sleep` can be called is as for the await variants. It replaces a chain of timers in a sequence such as a
  countdown, and needs no handle: a stop drops the sleeping task like any other.
- **A resume is a callback of its own.** The server resumes a task in the step that delivers its answer, with a fresh
  1-second time limit, no event context (`dlmp.event_name` and `dlmp.source` are `nil`) and the facade installed, as for
  a timer. The code before the first wait runs inside `dlmp.async`, on the caller's time limit and context. No server
  state stays borrowed while a task is suspended: the world may change between two segments, so a task checks again
  what it relies on, and a handle it holds answers `nil, err` once its element is gone.
- **An error ends the task.** An error that escapes the task, or a segment that ran past its time limit, ends the task;
  the server logs it with the resource name and a Lua traceback. A segment that ran past the limit between two of the
  VM's checks fails at its next wait without queuing the request, also when the limit passed while the request was
  being built; only one that ended past the limit leaves no stack to show. `dlmp.async` does not raise the error to
  the code that started the task, also when it happens before the first wait.
- **A sign-in task fails closed.** A task the auth resource starts while it handles `player_auth`, or starts from such a
  task, belongs to that waiting connection; a task another resource starts meanwhile, through an export, does not. An
  error that ends it turns the connection away as a failing `player_auth` handler does, unless the connection was
  already accepted or rejected. Once the auth resource accepts or rejects the connection, its tasks go on without
  signing it in. When the connection ends without that decision (it quit, timed out, was kicked or banned, or a task's
  error turned it away), its tasks never resume: an answer finds the connection gone and drops the task, also while
  `player_auth_disconnect` still waits in the event queue, and that event drops the rest before its handlers run.
  Other synchronous points do not wait for the tasks they start: a refusable event is decided by its handlers' return
  values, an export returns its own results, and `resource_start` and `resource_stop` finish without them.
- **A stop drops the tasks.** Stopping or reloading a resource drops its tasks; they never resume, and the code after
  their wait does not run (to-be-closed variables included). The storage requests they queued keep the ADR 0054
  semantics: writes still run, and a failure nobody waits for any more is logged. Their HTTP requests are aborted
  ([ADR 0076](0076-outbound-https-from-resources.md)).
- **Answers one at a time.** The server delivers at most 64 storage answers per step, callbacks and resumes together;
  the others wait for the next step in their order. After each answer a delivery pass dispatches the events waiting,
  in the order the server committed them; past the pass limit of [ADR 0048](0048-game-event-stream.md) the rest wait
  for a later pass, so no rule of tasks depends on an event having run.
- **Limits.** Per resource, 256 waiting tasks; a task that runs counts, since it waits next. A task waits for one answer at a time, and an answer resumes its task
  at most once.
- **One way to wait.** A task suspends on the ticket of the request it queued, and whatever completes that ticket
  resumes it. A future backend reuses this without a new concept in the SDK.

## Consequences

- The wire protocol does not change. The `coroutine` library stays unavailable to resources.
- The shipped `accounts` resource signs a device in as one sequential task: lookup, create, lookup again after a
  parallel first sign-in of the same device.
- A transaction stays an atomic batch with no Lua between its statements; a task does not make it interactive.

## Alternatives considered

- **The `coroutine` library in the sandbox.** A resource would resume a coroutine outside the server's time limit and
  dispatch context, and could keep one suspended past its stop.
- **Implicit waiting in synchronous handlers.** A refusable event, an export or a start that waits for storage would
  hold the step or need a second, deferred decision path.
- **A task handle with cancellation and joining.** No current resource needs one; it can be added when one does.
- **A generic `dlmp.await(callback_api, ...)`.** It cannot know whether a callback API answers exactly once, so a task
  could hang or resume twice.
