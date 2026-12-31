# Testing without the game

Put Lua tests in your resource's `tests/` directory. Each test starts a fresh server instance with the resource.
You can connect virtual players, simulate their actions and check the results without launching the game,
opening a network connection or waiting for the game clock. For design details, see [ADR 0078](../adr/0078-developer-kit.md).

The examples on this page test [`zone_capture`](../../examples/zone-capture/zone_capture/server.lua), a small game
mode: standing in a zone for five seconds captures it for $100, a knockout pays the killer $50, a pickup gives armor,
and the `taunt` action messages everyone.

## Write a test

A test file registers its tests with `test(name, fn)`. Each `fn` gets `w`, a world that already runs the resource and
the resources it depends on:

```lua
-- resources/zone_capture/tests/zone_capture.lua
local ZONE = { 1491.0, -1742.3, 13.55 }

test("holding the zone for five seconds captures it", function(w)
    local p = w:join("Alice")
    p:walk_to(ZONE[1], ZONE[2], ZONE[3])
    assert_eq(p:last_message(), "Capturing... stay in the zone.")
    w:advance(4000)
    assert_eq(w:call("zone_capture", "captures", p:id()), 0, "not yet")
    w:advance(1000)
    assert_eq(p:last_message(), "Zone captured!")
    assert_eq(p:money(), 100)
    assert_eq(w:call("zone_capture", "captures", p:id()), 1)
end)
```

- `w:join(name)` connects a virtual player. The resource's `player_connect` spawns it, as it would spawn a real player.
  A refused connection fails the test with the server's reason; a test of the refusal itself uses `w:try_join(name)`,
  which returns `nil, reason`.
- `p:walk_to(x, y, z)` runs there at 7 m/s. Time passes during the walk, and the server checks the player's position on
  the way, so `colshape_enter` fires when the player reaches the zone.
- `w:advance(ms)` moves the clock forward, and timers fire on schedule; `dlmp.uptime_ms` moves with it in whole
  milliseconds. Nothing waits in real time.
- `w:set_unix_time(unix)` sets the calendar that `dlmp.unix_time` reads, without running the timers in between, so a
  test can reach a date a week away. The calendar starts at the real date.
- `w:call(resource, name, ...)` calls one of the resource's exports. Use this to read state the game does not show.
- `assert_eq(actual, expected, message)` and `assert_near(actual, expected, tolerance, message)` raise errors at the
  test's line; `tolerance` defaults to 0.01, and `message` is optional. Plain `assert` and `error` work too, and `print`
  writes to the test's log. Test names are unique within a file.
- A test file runs in the same sandbox as a resource's scripts: it has the `table`, `string` and `math` libraries but
  no `os`, `io`, `require`, `load` or `coroutine`. Running the tests of a resource you did not write does not give its
  test files access to your machine.

The full API, with every method of the world and of a virtual player, is in
[`resources/.types/dlmp_test.lua`](../../resources/.types/dlmp_test.lua). It also gives the editor completion in test
files. The most common calls are below.

| Call | Does |
|---|---|
| `p:chat(text)`, `p:command("/score")` | Sends a chat line or a command. |
| `p:press(name)`, `p:release(name)` | Presses or releases the key bound to a registered action. |
| `p:walk_to(x, y, z)` | Moves to the destination and triggers zone entry and exit events along the way. |
| `p:pickup(id)` | Runs to a visible pickup from `p:pickups()` and touches it. |
| `p:die(killer)` | Reports the player's death; `killer` gets the credit when standing within reach. |
| `p:leave()` | Quits the game; `player_disconnect` fires with `quit`. |
| `p:messages()`, `p:last_message()` | Returns the message history in chronological order or just the latest message. |
| `p:view()`, `p:view_action(name, args)` | Reads the open view's latest snapshots and sends one of its actions, as its page would. |
| `p:offer()`, `p:answer_offer(accept)` | Reads the current offer or accepts or declines it. |
| `p:health()`, `p:money()`, `p:position()`, `p:is_alive()` | The server's view of the player, as the resource sees it. |

A test of a death and a respawn:

```lua
test("a knockout pays the killer and the victim respawns", function(w)
    local alice, bob = w:join("Alice"), w:join("Bob")
    w:advance(200) -- the players see each other
    bob:die(alice)
    assert(not bob:is_alive())
    assert_eq(alice:money(), 50)
    w:advance(3500)
    assert(bob:is_alive(), "respawned after three seconds")
end)
```

## Run the tests

In the server folder:

```text
$ darqlinemp-server test zone_capture
PASS zone_capture/tests/zone_capture.lua: a new player is spawned and welcomed (4 ms)
PASS zone_capture/tests/zone_capture.lua: holding the zone for five seconds captures it (5 ms)
...
6 passed, 0 failed
```

`darqlinemp-server test zone_capture capture` runs only the tests whose names contain `capture`. The exit code is 0
when every test passes and 1 otherwise, which suits a CI job. The MCP server's `run_tests` tool runs the same tests
([Developing with a coding agent](agents.md)).

## When a test fails

Any uncaught Lua error in the test or resource fails the test, even if every assertion passes.
The report includes the failing test line, the resource error with its filename and line number,
and recent server log entries. In this example, the capture timer uses `captured[player]` instead of `captured[id]`:

```text
FAIL zone_capture/tests/zone_capture.lua: holding the zone for five seconds captures it (9 ms)
    zone_capture/tests/zone_capture.lua:24: expected Zone captured!, got Capturing... stay in the zone.
    script error: timer callback error: runtime error: [string "zone_capture/server.lua"]:49: attempt to perform arithmetic on a nil value (field '?')
    stack traceback:
        [C]: in metamethod 'add'
        [string "zone_capture/server.lua"]:49: in function <[string "zone_capture/server.lua"]:47>
    log:
       INFO resource 'zone_capture' started (id 0)
       INFO [LIFECYCLE] player connected id=0 skin=9 name=Alice
       WARN timer callback error: runtime error: [string "zone_capture/server.lua"]:49: attempt to perform arithmetic on a nil value (field '?')
            stack traceback:
                [C]: in metamethod 'add'
                [string "zone_capture/server.lua"]:49: in function <[string "zone_capture/server.lua"]:47>
       INFO resource 'zone_capture' stopped (id 0)
```

If the resource cannot start, every test fails with the startup error. The runner also fails any test
whose Lua code runs for more than 60 seconds.

## What a test world is

- **The real server.** The resource runs in the server's own Lua runtime and session, the same code that runs on a
  live server. A virtual player's packets go through the same checks as a game's.
- **A fresh world for each test.** Each test starts the resource with empty storage and no connected players.
  Tests cannot access each other's state.
- **Settings take their defaults.** The test world reads no `server.toml`, so `dlmp.setting` returns the default each
  setting declares in `resource.toml`.
- **Storage works.** `dlmp.db` and password hashing run as they do on a server, and each step waits for their answers.
  Outbound HTTPS is not available: `dlmp.http` returns `nil, err`.
- **Virtual players have limits.** They join as guests, walk in straight lines and fight with their fists.
  Views load immediately without a browser. Tests can inspect snapshots and send actions. Virtual players cannot
  drive, shoot or respond to dialogs. Check physics and visual presentation in the game.
