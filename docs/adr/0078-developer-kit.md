# Resources are tested without the game: a headless world and a developer MCP server

Status: Accepted (2026-12-02); revised 2026-12-12: a virtual player shows views and answers offers

## Context

A resource author checks a change by starting the server, joining with the game and playing the case through. That
is slow for a person and impossible for a coding agent, which can edit files and run commands but cannot play. The game
client is not the place to add automation: a command channel or a developer mode in the client would ship to every
player and give cheats a ready-made interface, so the client gets no such tool.

The server already has what a test needs. Every server step has one time that only the loop moves
([ADR 0046](0046-server-step-time.md)), the loop is a library type ([ADR 0063](0063-server-loop-in-the-library.md)),
and the server's own tests drive the session and the resource host without sockets.

## Decision

- **A headless world runs the real server.** The library's developer kit runs the session and the resource host of the
  server loop on a virtual clock, with no sockets. The resource under test starts with its dependencies, as a startup
  list starts them. Storage and password jobs run on their real workers in a fresh storage folder, and each step waits
  for their answers, so a test is repeatable. Outbound HTTPS is not available.
- **Virtual players are clients, not shortcuts.** A virtual player sends what the game sends: each packet is encoded,
  decoded and handled by the session as a datagram from the network, on the same reliable lane, and the resources hear
  its events before the next packet. It keeps what a game keeps of the server's packets (its spawn, position and
  vitals, the actions and pickups it was shown, the lines it was told, its open view with the latest snapshot of each
  topic, the offer on its screen) and acknowledges them. It has no browser: a view's page counts as loaded as soon as
  the view opens, and its actions go through the view's schema and revision checks like a page's. The server checks it
  like any other client: a walk stays under the speed limit, a kill needs the killer within reach. A test can do only
  what a game could; there is no privileged path.
- **Tests are Lua files of the resource.** `tests/*.lua` in the resource's folder registers tests with `test(name, fn)`.
  The server never loads them: a resource runs the scripts its manifest lists. A test file runs in the sandbox of a
  resource's scripts, without coroutines: running the tests of a downloaded resource is as safe as running the
  resource. Each test gets a fresh world. A test
  reads the server's view of a player, what its client was shown, and the resource's state through the resource's
  exports, copied as between resources ([ADR 0025](0025-resource-exports-and-reload.md)). A test fails on its own
  error, or when an error escapes a resource's Lua code while it runs.
- **The MCP server is a mode of the server binary.** `darqlinemp-server mcp` runs the developer server in the process
  and speaks the Model Context Protocol on standard input and output; the log goes to standard error and to a buffer
  the tools read. Its tools run console lines as the local console does, start, stop and reload resources, read the
  log with the Lua errors of resources marked with their file and line, run the headless tests and check maps. A
  startup resource that fails to start stays stopped and the server keeps running, so the client can read why and fix
  it; the server stops when the client closes its input. Players can join this server with the game.
- **The map check is the load check.** `check-map` and the `check_map` tool read a resource's map documents with the
  checks of `dlmp.load_map` ([ADR 0043](0043-edit-session-and-map-documents.md)), then resolve what the document names
  by id: scenario rules ([ADR 0077](0077-map-scenarios-run-in-the-loading-resource.md)) and the resource models of its
  objects.

## Consequences

- An agent can write a game mode, run its tests and read its errors with no game. A person gets the same through
  `darqlinemp-server test` and `check-map`.
- The virtual player moves with the protocol: it is part of the server and uses the server's codec, so a change of the
  wire is tested by the same build.
- A virtual player is a simple game. It walks in straight lines, does not drive or shoot, kills only with its fists
  and leaves dialogs unanswered.
  What depends on the game's physics or weapons is checked with the game; the test API grows when a resource needs one
  more action of a player, like the rest of the SDK.
- The MCP server has the full power of the server console. Whoever starts the process owns that server; the tools do
  not reach any other server.
