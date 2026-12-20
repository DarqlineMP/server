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

**Server-side Lua only.** A game mode is a set of [resources](../scripting/resources.md) that run on the server; there
are no client-side scripts. Built-in dialogs, menus and HUD widgets cover most interface needs. For anything else, use a
[view](../scripting/resources.md#client-files-and-views): an HTML page from your resource that the client displays and
that communicates with your server code.

**The server is authoritative.** The server holds the state of health, armor, weapons, money, vehicles and the world.
Clients report what their player does and the server decides what to accept; damage is confirmed by the player who
takes it. Setters change the server's state and clients follow it, so the values you read back are the server's own.

**Handles instead of ids.** Functions take and return handles: you write `player:set_health(50)` rather than passing a
player id. Ids are still available (`player:id()`) for table keys and for data you pass between resources. A `Player`
handle, however, belongs to one connection: after the player disconnects, `id()` still returns the old id, and calls
that need a connected player return `nil, err`, even if another player now has that id.

**Ownership.** Everything a resource creates (vehicles, pickups, objects, labels, timers, dialogs) belongs to it and is
removed when the resource stops. A reload starts from a clean state, with nothing to clean up by hand.

**Errors are return values.** An action the server cannot perform returns `nil` and a reason; a bug in the script
raises an error. See [Errors and the sandbox](../scripting/errors-and-sandbox.md).

**Named events.** Handlers subscribe to an event by name with
[`dlmp.add_event_handler`](../../resources/.types/dlmp.lua#dlmp.add_event_handler); a handler cancels a cancelable event
by returning `false`. Player commands and console commands are registered separately. See
[Events, commands and timers](../scripting/events.md).

**World clock and weather.** The server keeps one time of day for every player. It stands still at 12:00 until a
resource changes it: [`dlmp.freeze_clock`](../../resources/.types/dlmp.lua#dlmp.freeze_clock) holds another time,
[`dlmp.run_clock`](../../resources/.types/dlmp.lua#dlmp.run_clock) runs the clock at a chosen pace, and
[`dlmp.realtime_clock`](../../resources/.types/dlmp.lua#dlmp.realtime_clock) follows the server's calendar.
[`dlmp.set_world_weather`](../../resources/.types/dlmp.lua#dlmp.set_world_weather) sets the weather for everyone,
players who join later included. `player:set_time` and `player:set_weather` give one player its own time and weather,
which the world's changes leave alone until `player:reset_time` and `player:reset_weather`.

**Built-in storage.** A resource declares its schema and queries it through `dlmp.db`, with no database plugin; the
server keeps the data in SQLite files, PostgreSQL, MySQL or MariaDB.
See [Storing data](../guides/storage.md).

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

6. Bring the models: [import](model-import.md) each DFF with its TXD and COL files into a resource of your game mode.
   The import adds it to the resource's `resource.toml`; with `--replaces` it stands in for a game model for every
   player.
7. Bring the accounts: copy them with their password hashes into your resource's storage. Players keep their
   passwords, and each account moves to a new hash at its first sign-in: [Move accounts from another server](../guides/storage.md#move-accounts-from-another-server).
