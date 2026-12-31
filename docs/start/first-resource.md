# Your first resource

The server includes a sample resource called [`hello`](../../resources/hello/). It greets players when they join
and adds a `/heal` command. Open the two files below to follow along. If you installed the server without
the sample, create `resources/hello/` and save the examples there.

## The manifest

Open `resources/hello/resource.toml`. The resource name must match the folder name.
The server runs the scripts in the order listed, in a Lua VM dedicated to this resource.

<<< @/../resources/hello/resource.toml

## An event handler

Open `resources/hello/server.lua`. The first handler runs when a player connects.
Using `dlmp.root` as the event source lets the handler greet every player.

<<< @/../resources/hello/server.lua#welcome

`player` is a handle: its methods read and change that player's state on the server at the moment you call them. See
[`Player`](../../resources/.types/dlmp.lua#Player) for the full list.

## A command

The second handler goes in the same file. When a player types `/heal 50` in chat, the server passes
the player handle and the string `"50"` to the handler. With no argument, the command sets health to 100.

<<< @/../resources/hello/server.lua#heal

The script checks whether the health change succeeded and tells the server it handled the command.

- `player:set_health` returns `true` on success or `nil` and an error message on failure. Try `/heal 500`.
  Health cannot exceed 200, so the script displays the error. Passing the wrong type to the API raises
  a Lua error. See [Errors and the sandbox](../scripting/errors-and-sandbox.md).
- The command handler returns `true` even if the health change fails. This stops the server from trying
  other handlers for `/heal`. If no handler accepts a command, the server displays `Unknown command`.

## Run it

While the server is running, start the resource from the server console:

```text
resource start hello
```

Join the server or reconnect to see the greeting. Type `/heal 50` in chat while your character is alive.
The reply should be `Health set to 50.` The command sets health to 50 even if you started with more.

After editing the script, run `resource reload hello` in the server console. Reloading resets the resource's Lua state.
To start `hello` automatically, add it to the existing `startup` list under `[resources]` in `server.toml`.
With the default resources, the result looks like this:

```toml
[resources]
startup = ["accounts", "demo", "hello"]
```

On the next server start, you can skip `resource start hello`.

## Editor support

[`resources/.types/dlmp.lua`](../../resources/.types/dlmp.lua) describes the whole API for the Lua Language Server, and
[`.luarc.json`](../../.luarc.json) at the repository root configures the language server to use it. Open the repository
in an editor with the Lua extension to get completion and type checking in your scripts.

## Next steps

- [Resources](../scripting/resources.md): the manifest, modules, dependencies, storage and the resource lifecycle.
- [Events, commands and timers](../scripting/events.md): every event and the order in which handlers run.
- [Guides](../guides/chat-and-commands.md): chat, dialogs, the HUD and storage, with code from the bundled resources.
- [Testing without the game](../guides/testing.md): tests that join virtual players and check what the resource does.
- The [`demo`](../../resources/demo/) resource: a complete freeroam game mode.
