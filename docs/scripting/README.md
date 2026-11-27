# Lua scripting

Game modes and server features are Lua resources that the server runs and that act on the game only through the `dlmp`
API. These pages are the contract resource authors rely on:

| Page | What it covers |
|---|---|
| [Resources](resources.md) | The resource folder, the `resource.toml` manifest, dependencies, `require` and `dlmp.import`, client files, storage, and start, stop, reload and shutdown |
| [Elements](elements.md) | Element families, ownership, handles, players, and events whose source was removed |
| [Events, commands and timers](events.md) | Subscribing to events, their order and refusal, player and console commands, timers |
| [Errors and the sandbox](errors-and-sandbox.md) | `nil, err` versus raised errors, errors in callbacks, the libraries, the time limit and what a resource cannot reach |

The function-by-function [API reference](../api/README.md) is built from
[`resources/.types/dlmp.lua`](../../resources/.types/dlmp.lua), a type stub for Lua language servers that editors read
for completion and checks. The shipped resources in [`resources/`](../../resources/) are working examples, and the
[guides](../guides/chat-and-commands.md) walk through parts of them. Decisions behind the API are in the
[architecture decisions](../adr/README.md); what crosses the wire is in the [protocol](../protocol/README.md).
