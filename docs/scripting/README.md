# Lua scripting

A game mode consists of one or more Lua resources. Each resource runs on the server and uses the `dlmp` API
to interact with the game. Start with [Your first resource](../start/first-resource.md) to add a chat command.

| Page | What it covers |
|---|---|
| [Resources](resources.md) | The resource folder, the `resource.toml` manifest, dependencies, `require` and `dlmp.import`, client files, storage, and start, stop, reload and shutdown |
| [Elements](elements.md) | Element families, ownership, handles, players, and events whose source was removed |
| [Events, commands and timers](events.md) | Event subscriptions, execution order, cancellation, player and console commands, timers |
| [Errors and the sandbox](errors-and-sandbox.md) | `nil, err` versus raised errors, errors in callbacks, the libraries, the time limit and what a resource cannot reach |

Explore the [API reference](../api/README.md) or follow the [guides](../guides/chat-and-commands.md)
to see how the [sample resources](../../resources/) work. The reference and your editor's Lua completions
use the same [type definitions](../../resources/.types/dlmp.lua).

For design decisions, see the [architecture records](../adr/README.md). For packet formats, see the [protocol](../protocol/README.md).
