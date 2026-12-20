# The operator console is a typed, socket-free dispatcher over the server facade

Status: Accepted (2026-07-07); revised 2026-12-18: operators also reach the console over the control channel
([ADR 0062](0062-secure-control-channel.md)) and players through `/rcon`, the dispatcher is a private module of the
library, and a line carries who runs it and needs the right of its command
([ADR 0132](0132-player-roles-and-rights.md)).

## Context

The operator console had grown into one large async function: every command parsed its own arguments, sent its own
packets on the socket and logged its own outcome. Parsing, the domain action and socket I/O were mixed, so no command
could be tested without a socket, and a second way into the console (a TCP or web admin adapter) would have meant
rewriting every command.

The console needs enough structure that future adapters and resource-owned commands fit without changing the contract,
but no code for consumers that do not exist yet. It builds on the server facade
([ADR 0009](0009-server-domain-facade-shape.md)).

## Decision

- **The dispatcher is synchronous and adapter-agnostic.** `operator::dispatch(line, issuer, &mut ServerApi)` returns
  `Option<OperatorOutcome>`: a typed reply (`status` and `text`) plus the `Send`s the command produced; `None` is a
  blank line. The issuer is the local console, an operator or a player ([ADR 0132](0132-player-roles-and-rights.md)):
  the `role` command acts in its name, and a resource's console command reads it with `dlmp.issuer()`. The dispatcher
  does no socket I/O. The
  adapter (standard input, the remote console or the in-game console) delivers the sends and logs the reply. The facade
  borrow ends before any `.await`, as everywhere else in the server.
- **Commands are a table, not an enum.** A built-in command is a `BuiltinCommand { name, handler }` in a static table;
  the dispatcher looks the name up and calls the handler, which parses its own arguments and owns its usage string.
  Each command is testable on its own, and a second lookup stage (resource-owned commands) adds to the table lookup
  instead of rewriting it.
- **A handler sees only `ServerApi`.** No handler touches the wire plane, the roster, the transport or protocol types,
  so the console is not a second mutation path around the facade.
- **The module is `src/operator/`, run by the server loop.** The loop is a library type
  ([ADR 0063](0063-server-loop-in-the-library.md)), so the console is tested with the loop it runs in.
- **Outcomes are typed.** `Success`, `Usage` (bad arguments, nothing changed), `Failed` (the facade refused, nothing
  changed) and `Unknown` (no such command). A remote adapter can map them to request results; the stdin adapter maps
  `Success` to an info log line and the rest to warnings.
- **Ownership of console commands.** The core keeps only what is the server's own business; gameplay, world and admin
  actions belong to resources:
  - `resource list | start | stop | reload` manages the resource host ([ADR 0025](0025-resource-exports-and-reload.md))
    and is handled by the server loop, because it mutates the host rather than the facade;
  - `help`, `status`, `uptime`, `version` (`sver`), `perf` (the performance report) and `shutdown [reason]` need
    server-loop context the facade deliberately lacks (ports, uptime, the resource host, the counters, the stop
    signal) and are routed by `src/console.rs`. `shutdown` (like Ctrl-C or SIGTERM) stops every resource, each after
    the ones that depend on it, then exits;
  - the operator table holds `players` (a read-only listing, including connections still waiting for login),
    `password set <text> | clear` (the server password, as in the config) and `role list | add | remove` (who holds
    which role, [ADR 0132](0132-player-roles-and-rights.md));
  - a resource adds console commands with `dlmp.add_console_command(name, fn, { right })` (one resource per name,
    removed with the resource's stop); the shipped `demo` resource provides `ban`, `unban` and `bans` this way.

  The console tries these planes in that order: the core's words route before any resource command, and
  `dlmp.add_console_command` refuses them. So a `password` line, which carries the password, never reaches a resource.

## Consequences

- Each command is a small function tested without a socket.
- A command's reply is text with a typed status rather than structured log fields; argument names and order are kept
  stable.
- The remote console ([ADR 0062](0062-secure-control-channel.md)) runs its lines through the same router as standard
  input (`ServerLoop::run_console_line`: the planes above, with `operator::dispatch` for the operator table), so it is
  not a second path into the server state, and neither is the in-game console (`/rcon`). Every command needs a right
  ([ADR 0132](0132-player-roles-and-rights.md)): the core's commands, and the subcommands that do something else,
  by a table of the core, and a resource's command by the right it registers with. The router checks the issuer's
  rights before a command runs; the local console has them all.
- Remote lines and their replies travel over the control channel. In-game lines travel as a player command, and their
  replies come back as server messages ([ADR 0016](0016-player-command-path-and-server-message.md)); the client knows
  nothing about the console, and the gameplay protocol does not change.

## Alternatives considered

- **An `OperatorCommand` enum parsed first and executed in a central match.** Rejected: two matches per command, and it
  cannot take dynamic, resource-owned commands without moving to boxed handlers later.
- **Making the dispatcher part of the library's public API.** Rejected: it would expose console-only data and concerns
  as public domain API and blur the console/domain boundary. The module is private to the crate.
- **A boolean success flag or raw log levels as the outcome.** Rejected: future adapters need a shared, typed meaning of
  the result.
- **Keeping gameplay commands (weapons, wanted level, kick, teleport, time, weather) as core built-ins.** Rejected: they
  are gamemode policy and belong to resources, which can expose them through `dlmp.add_console_command`.
