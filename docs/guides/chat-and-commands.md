# Chat and commands

The code on this page comes from the [`demo`](../../resources/demo/) and [`local_chat`](../../resources/local_chat/)
resources and is covered by the server's tests.

## Plain chat

Every line a player types that is not a command raises `player_chat`. Unless a handler returns `false`, the server
broadcasts the line to everyone. The demo limits chat to the sender's virtual world and replies to `!ping` privately:

<<< @/../resources/demo/chat.lua

- [`Player:send_message`](../../resources/.types/dlmp.lua#Player:send_message) shows a server message to one player;
  [`dlmp.send_message`](../../resources/.types/dlmp.lua#dlmp.send_message) also takes a list of players or `dlmp.root`.
- [`Player:send_chat`](../../resources/.types/dlmp.lua#Player:send_chat) sends a chat line in the player's name to the
  recipients you choose.
- Returning `false` cancels the event, which here suppresses the default broadcast. See
  [Events](../scripting/events.md#refusable-events) for which events can be canceled and how multiple handlers combine.

## Nearby chat

The bundled [`local_chat`](../../resources/local_chat/server.lua) resource limits chat to the players near the speaker
and shows each line as a bubble over the speaker. Start it next to a game mode that does not handle `player_chat`
itself, such as `hello`: `resource start local_chat` on the console, or add it to `[resources] startup` in
`server.toml`. Stopping it puts the default broadcast back and takes its bubbles down.

A line carries 40 meters by default, as far as voice chat does. The resource reads the distance from its `say_distance`
[setting](../scripting/resources.md#settings), and the whisper and shout distances derive from it:

<<< @/../resources/local_chat/server.lua#distances

To change it, set the value in `server.toml` (1 to 50 meters) and run `resource reload local_chat`:

```toml
[resources.settings.local_chat]
say_distance = 30
```

The `player_chat` handler sends the line to the players that
[`dlmp.players_near`](../../resources/.types/dlmp.lua#dlmp.players_near) finds within that distance of the speaker, and
returns `false`, so the server does not broadcast it as well. The speaker passed as the scope keeps the line in its
virtual world and interior; only spawned players count, the speaker included, so a player before its first spawn is told
to use `/o`. [`Player:set_chat_bubble`](../../resources/.types/dlmp.lua#Player:set_chat_bubble) takes the same distance.
The line goes to the players within it when it is sent, while each client measures the bubble's distance from its camera
and hides it behind walls, so near the edge one may show without the other:

<<< @/../resources/local_chat/server.lua#speak

`/w` whispers, `/s` shouts and `/o` writes to everyone on the server:

<<< @/../resources/local_chat/server.lua#commands

Handlers and commands go away with the resource, but a bubble it set stays until it expires, so the resource takes its
unexpired bubbles down when it stops:

<<< @/../resources/local_chat/server.lua#cleanup

## Colored messages

A message is either a string or a list of runs, each with its own color:

<<< @/../resources/demo/spawn.lua#welcome

[`dlmp.show_announcement`](../../resources/.types/dlmp.lua#dlmp.show_announcement) shows a title in the center of the
screen for a set time.

## Commands with arguments

For `/city sf`, the handler receives the player and `"sf"`. Arguments always arrive as strings: validate them before
use, and reply with a usage line when one is invalid:

<<< @/../resources/demo/spawn.lua#city-command

The handler returns `true` in every branch, so the demo handles `/city` whatever arguments follow it.

An argument that names a player, as in `/spec 3` or `/spec bob`, goes to
[`dlmp.find_player`](../../resources/.types/dlmp.lua#dlmp.find_player). Digits are an id; any other text is a name,
whole or the part of exactly one name, without case. Arguments are split at spaces, so a name with spaces is typed with
`_` in place of each space: `/spec john_doe`. When the argument is missing or names nobody or several players, the second
return value says so and is ready to show:

```lua
dlmp.add_command_handler("spec", function(player, who)
    local target, err = dlmp.find_player(who)
    local ok = false
    if target then
        ok, err = player:spectate(target)
    end
    if not ok then
        player:send_message(err)
    end
    return true
end)
```

A vehicle model or a weapon, as in `/veh infernus` or `/weapon m4`, goes the same way to
[`dlmp.find_vehicle_model`](../../resources/.types/dlmp.lua#dlmp.find_vehicle_model) and [`dlmp.find_weapon`](../../resources/.types/dlmp.lua#dlmp.find_weapon). Digits are a
model number or a weapon type; a name is matched by its letters and digits alone, so `fire_truck` and `firetruck` both
name the Fire Truck. [`dlmp.vehicle_model_info`](../../resources/.types/dlmp.lua#dlmp.vehicle_model_info) and
[`dlmp.weapon_info`](../../resources/.types/dlmp.lua#dlmp.weapon_info) give the name to show back:

```lua
dlmp.add_command_handler("veh", function(player, name)
    local model, err = dlmp.find_vehicle_model(name)
    if not model then
        player:send_message(err)
        return true
    end
    local x, y, z = player:position()
    local vehicle
    vehicle, err = dlmp.create_vehicle({ model = model, x = x + 4, y = y, z = z })
    player:send_message(vehicle and dlmp.vehicle_model_info(model).name .. " is yours" or err)
    return true
end)
```

## Console commands from the game

Staff run server console commands from the chat with `/rcon <line>`, such as `/rcon players` or `/rcon ban 4 60 spam`,
within the rights of their [roles](../server/roles.md). The server holds `/rcon` itself, so no resource can handle it.
To offer a staff action both on the console and in the game, register it as a console command with a right, and check
finer rights in its handler with `dlmp.issuer()`
([The console from the game](../server/roles.md#the-console-from-the-game)).

[Commands](../scripting/events.md#commands) covers priorities, case sensitivity and console commands.
