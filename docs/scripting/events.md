# Events, commands and timers

Use event handlers to respond to game events, command handlers to process player and console commands,
and timers to schedule work. The server runs one callback at a time on its
[main loop](errors-and-sandbox.md#threading-and-timing) and unregisters all three when the resource stops.

## Events

### Subscribing

```lua
dlmp.add_event_handler(event, element, fn, opts) -- true | nil, err
dlmp.remove_event_handler(event, element, fn)    -- true | nil, err
```

| Argument | Contract |
|---|---|
| `event` | A built-in event name, or `"<resource>:<event>"` for an [event between resources](#events-between-resources). The built-in names and the arguments of each event are listed at `dlmp.add_event_handler` in [`dlmp.lua`](../../resources/.types/dlmp.lua). An unknown name returns `nil, err`. |
| `element` | An `Element`: `dlmp.root`, `dlmp.resource`, `dlmp.resource_root`, or a `dlmp.source` kept from an earlier event. Passing any other value, including a `Player` or `Vehicle` handle, raises an error. |
| `fn` | The handler. Registering the same combination of `event`, `element` and `fn` twice in one resource returns `nil, err`. Removing an unregistered handler also returns `nil, err`. |
| `opts.propagate` | `true` by default: the handler also fires for events whose source lies below `element` in the [element tree](elements.md#the-element-tree). `false`: only for events sourced at `element` itself. |
| `opts.priority` | `"high"`, `"normal"` (the default) or `"low"`. Any other string raises an error. |

Handlers can be registered at load time (the top level of a script or module) and from any callback.

### Event sources

Every event has a source element; the source decides which handlers hear it.

| Source | Events |
|---|---|
| the starting or stopping resource's `resource_root` | `resource_start`, `resource_stop` |
| the root | `player_connecting` (no player exists yet), `player_auth`, `player_auth_disconnect` and `auth_request` (only the auth resource hears them) |
| the player | every other `player_*` event |
| the pickup | `pickup_interact` |
| the vehicle | `vehicle_*` events; `trailer_attach`, `trailer_detach` at the trailer; `winch_attach`, `winch_detach` at the lifted vehicle |
| the checkpoint | `checkpoint_enter`, `checkpoint_leave` |
| the world marker | `world_marker_enter`, `world_marker_leave` |
| the colshape | `colshape_enter`, `colshape_leave` |
| the voice channel | `voice_channel_join`, `voice_channel_leave` |
| the object | `object_move_end` |
| the edited element, or the editing resource's `resource_root` | `entity_select`, `entity_edit`, `edit_end` of an edit session |
| the raising resource's `resource_root` | [events between resources](#events-between-resources) |

Players belong directly under `dlmp.root`. Elements created by a resource belong under its
`dlmp.resource_root`. With propagation enabled, a handler on `dlmp.root` receives matching events from
the entire tree, including player events. A handler on `dlmp.resource_root` receives matching events
from that resource's elements, plus its own `resource_start` and `resource_stop`.

### Matching and order

- A handler matches when its element is the source, or, with `propagate`, an ancestor of the source. Handlers of every
  resource match alike: a `dlmp.root` handler hears the `resource_start` of every resource.
- Matched handlers run by priority, then in the order they were registered, across all resources. Within one resource
  the order of registration is the order of the script and module code that registers them.
- The set of handlers is fixed before the first one runs: a handler added or removed in a callback takes effect from
  the next event.
- Every matched handler runs. A handler cannot stop the others, and the return value matters only for
  [refusable events](#refusable-events).

### The callback context

While a handler runs, `dlmp.event_name` is the event's name, `dlmp.source` the source `Element` and
`dlmp.this_resource` the resource whose handler it is. They are `nil` outside callbacks. Command, timer and other
callbacks set `dlmp.this_resource` only.

### Arguments

- Each event passes its own arguments; the list is at `dlmp.add_event_handler` in
  [`dlmp.lua`](../../resources/.types/dlmp.lua). Lua drops the arguments a function does not declare, so a handler
  takes only the ones it needs.
- Elements arrive as fresh handles for every handler, and tables (such as the `info` of `pickup_interact`) are fresh for
  every handler too.
- A handle reads the server when it is called, not when the event was raised: a handler sees the state the events and
  handlers before it left. An optional player, such as a killer who already left, is `nil`.
- `resource_start` and `resource_stop` pass the source element only.

### Delivery order

Resources get the server's events as one stream, in the order the server committed them, whatever their kind
([ADR 0048](../adr/0048-game-event-stream.md)):

- Events reach handlers one at a time; each handler sees the state the events before it left.
- What a handler causes (a kick, a respawn, a seat change) raises its events after the current one, in the same server
  step.
- One delivery pass takes at most 8192 events. The rest follow in the next pass, in the same order, and the server logs
  a warning; a chain of handlers that keep raising each other's events therefore cannot hang the server.
- An event about an element that is gone by the time of delivery follows the rules of
  [Events with a removed source](elements.md#events-with-a-removed-source).

### Lifecycle events

`resource_start` and `resource_stop` are raised on the resource's own `dlmp.resource_root`
([Lifecycle](resources.md#lifecycle)). `resource_start` is the first place the resource may act on the game; an error
in one of its handlers fails the start. An error in a `resource_stop` handler is logged and the stop goes on.

```lua
dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    dlmp.set_spawn_point({ x = 2458.6, y = -1668.4, z = 13.3, heading = 0.0 })
    assert(dlmp.create_vehicle({ model = 411, x = 2470.0, y = -1660.0, z = 13.3 }))
end)
```

### Refusable events

Some events ask before the server acts: a handler can refuse them by returning `false`
([ADR 0038](../adr/0038-refusable-events-fail-closed.md)). They are `vehicle_start_enter`, `vehicle_jack`,
`vehicle_control`, `trailer_attach`, `winch_attach`, `mod_shop_enter`, `vehicle_mod`, `vehicle_paintjob`,
`vehicle_respray`, `player_use_entrance`, `player_remote_enter`, `player_detonate_satchels`, `player_stealth_kill`,
`player_chat` and `player_connecting`.

- One handler returning `false` refuses the event; `nil`, `true` and any other value let it through. All handlers run
  in any case.
- They fail closed: a handler that raises an error or runs past the [time limit](errors-and-sandbox.md#time-limit)
  refuses the event, even if it caught the time-limit error with `pcall`.
- `player_connecting` takes a reason as the second return value (`return false, "Members only"`), shown to the player;
  the first reason given wins.
- A refused `player_chat` is not broadcast. A resource that wants other text or other recipients refuses it and sends
  its own line.

```lua
local muted = {} -- player id -> true

dlmp.add_event_handler("player_chat", dlmp.root, function(player, text)
    if muted[player:id()] then
        player:send_message("You are muted.")
        return false
    end
end)
```

The return value of every other event is ignored.

### Events between resources

A resource announces its own news, such as a player signing in, with events that any resource depending on it can
handle; the raising resource does not know who listens ([ADR 0129](../adr/0129-events-between-resources.md)). A
resource that needs an answer calls an [export](resources.md#calling-other-resources) instead.

```toml
# accounts/resource.toml
[server]
scripts = ["server.lua"]
events = ["login", "logout"]
```

```lua
-- accounts/server.lua
dlmp.trigger_event("login", player:id(), account)
```

```lua
-- a resource with dependencies = ["accounts"]
dlmp.add_event_handler("accounts:login", dlmp.root, function(player_id, account)
    print(("player %d signed in as account %d"):format(player_id, account))
end)
```

- `[server] events` lists the events a resource raises. `dlmp.trigger_event(event, ...)` raises one of them by its
  short name; a name the resource does not list raises an error. No other resource can raise them.
- The full name is `"<resource>:<event>"`. A resource subscribes to its own events and to those of the resources in its
  `[server] dependencies`; any other name returns `nil, err`, and so does an event the running publisher does not list.
  While the publisher is not running, only the form of the name is checked.
- The source is the raising resource's `dlmp.resource_root`, so `dlmp.root` handlers hear it. A handler on a
  subscriber's own `dlmp.resource_root` does not.
- The handlers run inside `dlmp.trigger_event`, before it returns, by priority and then in registration order across
  all resources. `dlmp.event_name` is the full name and `dlmp.this_resource` the resource whose handler runs.
- Arguments are copied to each handler as plain data, by the rules of
  [exports](resources.md#calling-other-resources): a player crosses as its `id()`. A function, a handle or a cyclic table
  raises an error in the raising resource, and no handler runs.
- Return values are ignored and nothing can refuse the event; `dlmp.trigger_event` returns nothing.
- An error or a timeout in a handler is logged, and the other handlers still run. The handlers' time counts against the
  raising callback's [time limit](errors-and-sandbox.md#time-limit): once that runs out, `dlmp.trigger_event` raises
  the time-limit error and the remaining handlers do not run.
- While the handlers of the raising resource's `resource_stop` run (its own, and other resources' handlers on
  `dlmp.root`, which may call its exports), `dlmp.trigger_event` only queues the event: the handlers run after the last
  of them returns, each on its own time limit, before the resource's entities are removed and before
  the players of a stopping auth resource are disconnected. So a resource that announces a logout for each player when
  it stops reaches every subscriber. A stop queues at most 4096 events with 64 MiB of arguments together.
- Events raised from handlers and export calls nest at most 16 deep together; past that, `dlmp.trigger_event` raises
  an error.
- A subscription belongs to the subscriber and goes with its stop or reload. It names the event, not a run of the
  publisher, so it hears the publisher again after the publisher's reload. Nothing is kept for later while the
  publisher is down. A handler on the publisher's `dlmp.resource_root`, kept from `dlmp.source`, hears only that run
  of the publisher: a reload gives it a new resource root.
- These events are not part of the game's [event stream](#delivery-order): what the handlers cause in the game is
  raised after the current game event, as always.

## Commands

### Player commands

A line a player types starting with `/` reaches the server as a command
([ClientCommand](../protocol/ui.md#clientcommand-0x19), [ADR 0016](../adr/0016-player-command-path-and-server-message.md)).

```lua
dlmp.add_command_handler(name, fn, opts)  -- true | nil, err
dlmp.remove_command_handler(name, fn)     -- true | nil, err
```

- `name` is the command without the `/`: not empty, at most 64 bytes, no whitespace; otherwise `nil, err`. The same
  `name` and `fn` registered twice by one resource returns `nil, err`.
- `opts.case_sensitive` is `false` by default (ASCII letters match either case); `opts.priority` is `"high"`,
  `"normal"` (the default) or `"low"`.
- The handler gets the player followed by the rest of the line split on whitespace, each word a string. It gets no
  command name and no unsplit text.
- Several resources may handle the same command. Handlers run by priority, then in registration order; the first that
  returns `true` consumes the command and the rest do not run. A handler that returns anything else, or raises an error
  (logged), lets the next one run.
- A command no handler consumes gets the answer `Unknown command: /<name>`. A bare `/` is ignored.
- The server holds `rcon`: `/rcon <line>` runs a console line in the player's name
  ([The console from the game](../server/roles.md#the-console-from-the-game)). No handler sees it, and registering
  `rcon` in any case returns `nil, err`.
- A command is a request of the player: in each handler, and in the tasks it starts, `dlmp.issuer()` returns the player
  ([Issuers](../server/roles.md#issuers)). Answers to dialogs and menus, actions of views and HUD pages and
  `player_action` are requests too.

```lua
dlmp.add_command_handler("heal", function(player, amount)
    local ok, err = player:set_health(tonumber(amount) or 100)
    if not ok then
        player:send_message("heal failed: " .. err)
    end
    return true
end)
```

### Console commands

```lua
dlmp.add_console_command(name, fn, opts) -- true | nil, err
```

A console command is a line of the server console, for the local console, the operators of the
[remote console](../server/remote-console.md) and players who run it from the game with
[`/rcon`](../server/roles.md#the-console-from-the-game).

- `name` follows the rules of player commands and matches exactly. One resource holds a name: a name that any resource
  already holds returns `nil, err`.
- The server's own console commands are `resource`, `perf`, `help`, `status`, `uptime`, `version`, `sver`, `shutdown`,
  `players`, `password` and `role`. Registering one of these names returns `nil, err`, and no resource sees their lines.
- `opts.right` names the right, one of the resource's `[server] rights`, that lets an operator or a player run the
  command; a right the resource does not declare returns `nil, err`. A command without a right runs only for the local console and for
  holders of `"*"` ([Roles and rights](../server/roles.md#in-resources)).
- The handler gets the words after the name, each a string, and no player. `print` writes its answer to the server
  log, and to the remote operator or the player who sent the line. An error is logged.
- `dlmp.issuer()` returns the issuer of the line, the local console, the operator or the player, in the handler and in
  the tasks the handler starts, for 60 seconds after the line; `nil` anywhere else. Its `has_right` lets a command check finer
  rights for some of its arguments, such as a permanent ban. Kept anywhere else, such as in a table a timer reads
  later, the issuer raises an error on every call ([Issuers](../server/roles.md#issuers)).
- A line that neither the server nor a resource holds is logged as an unknown command.
- There is no remove function: a console command goes with its resource's stop.

## Secure requests

A page of the auth resource can send what must stay private, such as a password or a one-time code, with
`darqlinemp.secure`. The request travels over the server's
[secure control channel](../protocol/control-channel.md), not in a game packet, and reaches only the resource named by
`[auth] resource`:

```js
// In the page. Resolves to { ok, fields }; rejects when the channel fails.
const reply = await darqlinemp.secure("login", [name, password]);
```

```lua
dlmp.add_event_handler("auth_request", dlmp.root, function(request)
    local pending = request:pending() -- nil once the connection is a player
    local name, password = table.unpack(request:fields())
    dlmp.verify_password(password, stored_hash_of(name), function(matches)
        if request:reply(matches) and matches then
            pending:accept()
        end
    end)
end)
```

- `darqlinemp.secure(action, fields)` takes an action name (`[a-z0-9_]`, 1..32 bytes) and up to 4 strings of up to 256
  bytes.
- The promise rejects with an `Error` whose message is `forbidden` (the page is not in a view the auth resource has
  open: the server checks, so no other resource's page can reach yours), `unavailable` (no auth resource, no
  `auth_request` handler, or the handler raised an error), `timeout` (no reply within 30 seconds), `rate_limited`,
  `busy`, or `closed` (the channel could not be opened or was lost).
- A connection may send 5 requests at once, then one every 2 seconds. Before the login decision it may send 20 in
  total, or 10 if it has no launcher credential. Lock an account after repeated failures yourself: the limit is per
  connection, not per account.
- `request:pending()` is the connection while it waits for the login decision and `request:player()` the player after
  it, so the same handler serves the login form and a signed-in player's account settings.
- Call `request:reply(ok, fields)` with up to eight strings of up to 512 bytes each. The call returns
  `nil, err` if the page canceled the request, the deadline passed or the connection closed.
- The password functions below run asynchronously. By the time the callback runs, the client may have disconnected
  and another connection may have the same ID. Before updating your resource's state, check that
  `request:reply` succeeded or that the ID still refers to the state you captured.

Use these functions to implement sign-in and account recovery.

| Function | Purpose |
|---|---|
| `dlmp.hash_password(password, callback)`, `dlmp.verify_password(password, hash, callback)` | Store an Argon2id hash with its own salt, never the password. Both run off the server loop and answer through the callback. |
| `dlmp.verify_legacy_password(password, legacy, callback)` | Check a password against the hash another server stored, to move its accounts without a password reset: [Move accounts from another server](../guides/storage.md#move-accounts-from-another-server). |
| `dlmp.totp_secret()`, `dlmp.totp_verify(secret, code, after_step)` | Set up and verify authenticator app codes. Save the last accepted step and pass it as `after_step` to prevent reuse. |
| `dlmp.seal(text)`, `dlmp.unseal(sealed)` | Encrypt and decrypt stored values, such as authenticator secrets, using the key in `server_secrets.key`. |
| `dlmp.random_token(bytes)` | Generate unpredictable values such as recovery codes. Delete a recovery code when it is used. |

Never print a request's fields, and never keep a password in a variable longer than the handler needs it. The shipped
`sandbox` resource has a complete example in `passlogin.lua`: registration, login, an authenticator app as a second
step, and recovery codes.

## Timers

```lua
local timer = dlmp.set_timer(delay_ms, repeats, fn, ...)
timer:cancel()
timer:is_active()
timer:remaining_ms()
timer:pause()
timer:resume()
timer:is_paused()
timer:reset()
```

- `delay_ms` is raised to at least 50. `repeats` is the number of runs; `0` repeats until cancelled.
- The extra arguments are passed to `fn` on every run.
- A timer counts from the server step of the callback that set it; a timer set at load time counts from the step the
  resource started in. It runs from the server's main loop. A timer that fell behind runs once and is next due one
  `delay_ms` after that run: missed runs are not made up.
- An error in `fn` is logged; a repeating timer keeps running.
- `pause()` stops the countdown and keeps the time left; `resume()` counts it down again from the current step. A
  paused timer stays active, and `remaining_ms()` returns the time it has left. `reset()` starts the countdown again
  from the full `delay_ms`, also on a paused timer, which stays paused; the runs left stay as they were.
- After its last run, after `cancel()` and after its resource's stop, `is_active()` is `false` and the timer never runs
  again. `cancel()` on such a timer does nothing; `pause()`, `resume()` and `reset()` return `nil, err`.
- A timer is not an element: it raises no events, and while it runs `dlmp.event_name` and `dlmp.source` are `nil`.

```lua
local countdown = 10
local timer
timer = dlmp.set_timer(1000, 0, function()
    countdown = countdown - 1
    dlmp.show_announcement(dlmp.root, { title = tostring(countdown), duration_ms = 900 })
    if countdown == 0 then
        timer:cancel()
    end
end)
```

### Waiting in a task

Inside a [`dlmp.async`](../../resources/.types/dlmp.lua#dlmp.async) task,
[`dlmp.sleep(ms)`](../../resources/.types/dlmp.lua#dlmp.sleep) suspends the task for `ms` milliseconds, at least 50,
counted from the current step, so a sequence of steps reads top to bottom instead of as a chain of timers. The server
resumes the task when the time comes, as a callback of its own: the world may have changed meanwhile, so check again
what the task relies on. The stop of the resource drops the task. Outside a task `dlmp.sleep` raises.

```lua
dlmp.async(function()
    for n = 3, 1, -1 do
        dlmp.show_announcement(dlmp.root, { title = tostring(n), duration_ms = 900 })
        dlmp.sleep(1000)
    end
    dlmp.show_announcement(dlmp.root, { title = "Go!", duration_ms = 1500 })
end)
```

### Elapsed time

`dlmp.uptime_ms()` returns the time of the current server step in whole milliseconds since the server started. It never
goes back, so the difference of two readings is how long something in the game took, such as a lap. Every call within
one server step returns the same value. It starts again from zero after a restart: date what must outlive one on the
calendar. Like every call that reads the game, it works in handlers and timers but not at the top level of a script.

```lua
-- `runs[id]` holds the player's own `start` and `finish` checkpoints, created when the player signs up.
local runs = {}

dlmp.add_event_handler("checkpoint_enter", dlmp.root, function(player, checkpoint)
    local run = runs[player:id()]
    if not run then
        return
    end
    if checkpoint:id() == run.start:id() then
        run.started_ms = dlmp.uptime_ms()
    elseif checkpoint:id() == run.finish:id() and run.started_ms then
        local lap_ms = dlmp.uptime_ms() - run.started_ms
        run.started_ms = nil
        -- ... report lap_ms
    end
end)
```

### The calendar

`dlmp.unix_time()` returns the server's calendar in whole unix seconds (UTC). It dates what a timer cannot hold across a
restart, such as the end of a season or a cooldown kept in storage. Every call within one server step returns the same
value. The calendar follows the computer's clock, which may be set back, so measure delays with timers.

[`dlmp.date`](../../resources/.types/dlmp.lua#dlmp.date) turns unix seconds into a date and a time of day at a fixed UTC
offset in minutes, and [`dlmp.time`](../../resources/.types/dlmp.lua#dlmp.time) turns a date back into unix seconds. The
offset does not follow daylight saving, and the sandbox has no `os.date` or `os.time`, which would read the computer's
time zone. A field out of its range carries into the next one, so date arithmetic adds to a field:

```lua
-- Monday 00:00 at UTC+3 after `now`. Monday is weekday 1.
local function next_monday(now)
    local today = dlmp.date(now, 180)
    return dlmp.time({ year = today.year, month = today.month, day = today.day + 8 - today.weekday }, 180)
end

local d = dlmp.date(dlmp.unix_time(), 180)
local MONTHS = { "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec" }
print(string.format("%d %s %d, %02d:%02d", d.day, MONTHS[d.month], d.year, d.hour, d.minute))
```
