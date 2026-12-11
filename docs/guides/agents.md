# Developing with a coding agent

`darqlinemp-server mcp` runs a developer server for a coding agent such as Claude Code, Codex or Cursor. The agent
talks to it over the [Model Context Protocol](https://modelcontextprotocol.io) (MCP). It can start and reload
resources, read the server log with each Lua error's file and line, run a resource's
[headless tests](testing.md) and check its maps, all without the game. You can join the same server with the game to
see the result.

## Connect the agent

The server folder, the one that holds `resources/` and `server.toml`, must be the server's working directory. Add the
server to the agent's MCP configuration as a command that runs over standard input and output. For Claude Code,
started in the server folder:

```text
claude mcp add darqlinemp -- darqlinemp-server mcp
```

Other clients take the same command in their configuration file:

```json
{
  "mcpServers": {
    "darqlinemp": { "command": "darqlinemp-server", "args": ["mcp"] }
  }
}
```

The developer server reads `server.toml` and starts the startup resources like a regular server, on the configured
ports or on the ports given after `mcp` (`darqlinemp-server mcp 23377`). Its differences from a regular server:

- A startup resource that fails to start stays stopped, and the server keeps running so the agent can read the reason
  and fix it.
- The log goes to standard error and to the `logs` tool. Standard input and output carry the protocol, so the server
  has no console of its own; the `console` tool takes its place.
- The server stops when the agent closes the connection.
- It listens on 127.0.0.1 only: a game client on the same computer can join it, players on other computers cannot.

The agent has the full power of the server console and reads the log, players' chat included. That is why the
developer server takes no players from other computers: to play a mode with others, run a regular server.

## Tools

| Tool | Does |
|---|---|
| `status` | The server's name, ports, players and running resources. |
| `resource` | `list` the installed resources, or `start`, `stop` or `reload` one. A start or reload answers once the resource runs, or with the error that stopped it, with a Lua error's file and line. |
| `console` | Runs one [console](../server/README.md#console) line, such as `players` or a resource's console command, and returns the answer. |
| `logs` | The log after a line number, ending with the number of the last line, so the next call reads only what is new. `script_errors` shows only the errors that escaped resources' handlers, timers and commands; each line that names a script ends with its file and line. |
| `run_tests` | Runs a resource's `tests/*.lua` and returns the [report](testing.md#when-a-test-fails). |
| `check_map` | Checks a resource's maps as `dlmp.load_map` would and resolves the ids they name: scenario rules and resource models. |

The same checks run without an agent: `darqlinemp-server test <resource> [filter]` and
`darqlinemp-server check-map <resource> [map]`, in the server folder.

## Example: an agent writes and tests a game mode

The [`zone_capture`](../../examples/zone-capture/zone_capture/) example shows the loop. Asked for "a mode where
standing in a zone for five seconds captures it", an agent goes through these steps:

1. **It writes the resource.** It writes `resources/zone_capture/resource.toml` and `server.lua`, with the API from
   [`dlmp.lua`](../../resources/.types/dlmp.lua), and starts it with `resource` `start zone_capture`. A mistake comes back
   at once:

   ```text
   resource start: script: zone_capture/server.lua: syntax error: [string "zone_capture/server.lua"]:93: unexpected symbol near '='
   ```

   It fixes line 93 and starts the resource again. A failed start leaves the resource stopped; once it runs, each
   further change is loaded with `reload`.

2. **It writes the tests.** It writes `tests/zone_capture.lua` with [`dlmp_test.lua`](../../resources/.types/dlmp_test.lua)
   as the reference: a player walks into the zone, the clock moves five seconds, and the test checks the message, the
   money and the `captures` export. `run_tests` runs them:

   ```text
   FAIL zone_capture/tests/zone_capture.lua: holding the zone for five seconds captures it (9 ms)
       zone_capture/tests/zone_capture.lua:24: expected Zone captured!, got Capturing... stay in the zone.
       script error: timer callback error: runtime error: [string "zone_capture/server.lua"]:49: attempt to perform arithmetic on a nil value (field '?')
   ```

   The report names both lines: the test's failed check and the resource's error behind it. The agent fixes the timer,
   reloads the resource and runs the tests again until all of them pass.

3. **It checks the rest.** If the mode loads maps, `check_map` reports any broken reference before a player finds it.
   While you play the mode on this server, `logs` with `script_errors` shows any Lua error your session triggers.

What a virtual player cannot do, such as driving, shooting or using an interface, you check in the game. The tests
then keep the mode from breaking as it grows.
