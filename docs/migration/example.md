# Example: porting a deathmatch

Compare the [original deathmatch and its Lua port](https://github.com/DarqlineMP/server/tree/main/examples/migration-deathmatch).
The Pawn source is in `deathmatch.pwn`. The `deathmatch/` directory contains the DarqlineMP resource.

To try the port, copy `deathmatch/` into `resources/`. Stop the current game mode with `resource stop demo`
if you use the default configuration, then run `resource start deathmatch`.

Players spawn in Ganton, Los Santos, with a pistol and a rifle. Each kill earns money and updates an on-screen
counter. The game announces the first player to reach 10 kills. The map includes health and armor pickups.
Players can use `/kill`, `/stats` and `/top`.

## What changes

| Pawn | Lua | Why |
|---|---|---|
| `new gKills[MAX_PLAYERS]` | `local kills = {}` keyed by `player:id()`, cleared in `player_disconnect` | Lua tables grow as needed; a handle never acts on a later player with the same id |
| `OnGameModeInit` | `resource_start` with `dlmp.resource_root` | The same moment: the resource has started |
| `SetGameModeText`, `SetWorldTime(12)` | `dlmp.set_mode_text`, `dlmp.freeze_clock(12, 0)` | |
| `AddPlayerClass` and `OnPlayerRequestClass` | a random skin in `player:spawn` from `player_connect` | There is no class selection; a menu would offer the skins |
| `SetPlayerPos` in `OnPlayerSpawn` | `x`, `y`, `z` of `player:spawn` and `player:set_respawn` | The place is part of the spawn, not a teleport after it |
| `SetPlayerHealth(playerid, 100.0)` on spawn | nothing | A spawn starts with full health |
| `SetPlayerArmour`, `GivePlayerWeapon` in `OnPlayerSpawn` | `player:add_armor`, `player:give_weapon` in `player_spawn` | |
| `CreatePickup(1240, 2, ...)` | `dlmp.create_pickup` with `respawn_ms`, and the health it gives in `pickup_interact` | A pickup does nothing on its own: the game mode decides its effect and collects it |
| `CreateObject` | `dlmp.create_object` | Bigger mappings go through [`import-map`](map-import.md) into a map |
| `SetTimer("Advert", 120000, true)` | `dlmp.set_timer(120000, 0, fn)` | A function instead of a public's name; 0 repeats until cancelled |
| `SendClientMessageToAll` | `dlmp.send_message(dlmp.root, runs)` | Colors are `0xRRGGBB` in colored runs |
| `SendDeathMessage` | `dlmp.add_kill_feed(dlmp.root, { killer, victim, cause })` | |
| `OnPlayerDeath(playerid, killerid, reason)` | `player_death(player, killer, weapon)` | `killer` is a handle or `nil` instead of `INVALID_PLAYER_ID` |
| `SetPlayerScore` and the kills text draw | `dlmp.set_status_line(player, 1, { label, text })` | There is no score column and no text draws; a status line stays on the screen |
| `GameTextForAll` | `dlmp.show_announcement(dlmp.root, spec)` | |
| `OnPlayerCommandText` with `strcmp` | one `dlmp.add_command_handler` per command | Arguments arrive split |
| `ShowPlayerDialog` with `DIALOG_STYLE_LIST` and `\t` columns | `dlmp.show_dialog` with `kind = "table"` and columns | The callback replaces the dialog id and `OnDialogResponse` |

## The port

The resource contains `server.lua` and `resource.toml`:

```toml
name = "deathmatch"
type = "gamemode"

[server]
scripts = ["server.lua"]
```

The `player_death` handler adds a kill feed entry, schedules the victim's respawn and updates the killer's score:

```lua
dlmp.add_event_handler("player_death", dlmp.root, function(player, killer, weapon)
    dlmp.add_kill_feed(dlmp.root, { killer = killer, victim = player, cause = weapon })
    deaths[player:id()] = (deaths[player:id()] or 0) + 1
    local args = random_spawn()
    args.delay_ms = RESPAWN_MS
    player:set_respawn(args)
    if not killer or killer:id() == player:id() then
        return
    end
    local id = killer:id()
    kills[id] = (kills[id] or 0) + 1
    killer:give_money(KILL_REWARD)
    show_kills(killer)
    if kills[id] >= WIN_KILLS then
        dlmp.show_announcement(dlmp.root, { title = killer:name() .. " wins!", duration_ms = 5000 })
        for _, other in ipairs(dlmp.players()) do
            kills[other:id()] = 0
            show_kills(other)
        end
    end
end)
```
