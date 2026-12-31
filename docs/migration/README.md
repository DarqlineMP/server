# Moving a game mode

Port your game mode to a DarqlineMP Lua resource. Use the [SA:MP and open.mp](samp.md) or [MTA](mta.md) tables to
find replacements for the functions and events your mode uses. The [deathmatch example](example.md) shows how
spawning, pickups and scoring work in a ported resource.

- [Feature status](features.md): which systems DarqlineMP has, plans or will not add
- [From SA:MP and open.mp](samp.md)
- [From MTA](mta.md)
- [Example: porting a deathmatch](example.md): a small Pawn game mode and its Lua resource
- [Importing a mapping](map-import.md): SA:MP and MTA objects and building removals into a map
- [Importing models](model-import.md): DFF, TXD and COL files into models of a resource

## What is different

**Server-side Lua.** A game mode consists of [resources](../scripting/resources.md) that run on the server.
Use built-in dialogs, menus and HUD widgets for common interfaces. For custom interfaces, create a
[view](../scripting/resources.md#client-files-and-views). The client displays an HTML page from your resource
and exchanges messages with your server code.

**Server authority.** The server tracks health, armor, weapons, money, vehicles and the world.
It validates client reports and decides which changes to accept. The client of the player who was hit
confirms the hit. Your Lua code reads the server's values.

**Handles and IDs.** Call methods directly on a handle, as in `player:set_health(50)`. Use `player:id()`
for table keys or to exchange IDs between resources. A `Player` handle refers to a single connection.
After disconnect, `id()` still returns the original ID. Methods that require a connected player return
`nil, err` even if the server has reassigned that ID.

**Ownership.** Everything a resource creates (vehicles, pickups, objects, labels, timers, dialogs) belongs to it and is
removed when the resource stops. A reload starts from a clean state, with nothing to clean up by hand.

**Errors are return values.** An action the server cannot perform returns `nil` and a reason; a bug in the script
raises an error. See [Errors and the sandbox](../scripting/errors-and-sandbox.md).

**Named events.** Handlers subscribe to an event by name with
[`dlmp.add_event_handler`](../../resources/.types/dlmp.lua#dlmp.add_event_handler); a handler cancels a cancelable event
by returning `false`. Player commands and console commands are registered separately. See
[Events, commands and timers](../scripting/events.md).

**World clock and weather.** All players share a world clock. By default, the time stays at noon. [`dlmp.freeze_clock`](../../resources/.types/dlmp.lua#dlmp.freeze_clock) freezes the clock at a specified time,
[`dlmp.run_clock`](../../resources/.types/dlmp.lua#dlmp.run_clock) runs the clock at a chosen pace, and
[`dlmp.realtime_clock`](../../resources/.types/dlmp.lua#dlmp.realtime_clock) follows the server's calendar.
[`dlmp.set_world_weather`](../../resources/.types/dlmp.lua#dlmp.set_world_weather) sets the weather for everyone,
including players who join later. Use `player:set_time` and `player:set_weather` to override these settings
for one player. The overrides remain in effect until you call `player:reset_time` and `player:reset_weather`,
respectively.

**Built-in storage.** Each resource declares its schema and runs queries through `dlmp.db`.
The server supports SQLite, PostgreSQL, MySQL and MariaDB. See [Storing data](../guides/storage.md).

## How to port

1. Start from [Your first resource](../start/first-resource.md) and port one system at a time: spawning first, then
   chat and commands, then the rest.
2. Replace each callback with its event, and each native or function with its entry in the mapping pages.
3. Key your data by account, not by player name: the bundled `accounts` resource gives each launcher installation a
   stable account id.
4. Rebuild text draws and client GUIs as HUD widgets, dialogs or a view.
5. Bring the maps: [import](map-import.md) a mapping into the `map_editor` resource, open it in the Studio
   (`resource start map_editor`, then `editor <player id> <map>` on the console) and save it there. Then copy `resources/map_editor/maps/<map>.toml` into
   the `maps/` folder of your game mode and load it from the game mode with
   [`dlmp.load_map`](../../resources/.types/dlmp.lua#dlmp.load_map); a map saved in the Studio moves the same way.

```lua
dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    local map = assert(dlmp.load_map("garage"))
end)
```

6. [Import your models](model-import.md). Add each DFF with its TXD and COL files into a resource of your game mode.
   The import adds it to the resource's `resource.toml`; with `--replaces` it stands in for a game model for every
   player.
7. [Migrate accounts](../guides/storage.md#move-accounts-from-another-server) and supported password hashes into your resource's storage. Players keep their
   passwords. The resource can update each hash when the player first signs in.
