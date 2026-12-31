# Elements

Everything a resource can point at in the world is an element: players, vehicles, pickups, objects and the rest. The
server holds every element; a resource holds only handles to them. This page describes which elements exist, who owns
them, what a handle is and what happens to handles and events when an element goes away. The functions of each family
are in the API reference, [`dlmp.lua`](../../resources/.types/dlmp.lua).

## The element tree

Events are addressed through a tree of elements ([Events](events.md#matching-and-order)):

```text
root                                 dlmp.root
├── resource:<id>                    dlmp.resource (of that resource)
│   └── resource_root:<id>           dlmp.resource_root
│       ├── vehicle:<id>             created by this resource
│       ├── pickup:<id>
│       ├── object:<id>
│       ├── checkpoint:<id>
│       ├── world_marker:<id>
│       ├── colshape:<id>
│       └── gang_zone:<id>
└── player:<id>
```

- An element a resource created hangs under that resource's `dlmp.resource_root`, so a handler attached there hears the
  events of the resource's own elements and nothing else.
- Players belong to no resource and hang directly under the root.
- Only the elements in the tree raise events. Labels, blips, objective markers, effects, sounds, world weapons and teams have handles but raise none. An actor is not in the tree: its `actor_damage` and `actor_death` reach its owner's `resource_root`.

These tree nodes reach Lua as `Element` handles: `dlmp.root`, `dlmp.resource`, `dlmp.resource_root`, and `dlmp.source`
while an event is being dispatched. An `Element` only addresses events; reading and acting go through the family
handles below.

## Families

| Family | Created by | Removed by | Handle |
|---|---|---|---|
| player | a connection joining the server (once the auth resource accepts it, when one is configured) | its departure: quit, timeout, kick or ban | `Player` |
| vehicle | `dlmp.create_vehicle`; a train engine model creates the whole train as one vehicle | `dlmp.destroy_vehicle`; the owner's stop | `Vehicle` |
| pickup | `dlmp.create_pickup` | `dlmp.destroy_pickup`; `dlmp.collect_pickup` of a collectible without `respawn_ms`; the owner's stop; the departure of the only player who sees it | `Pickup` |
| object | `dlmp.create_object` | `dlmp.destroy_object` (with everything attached to it); the owner's stop; the removal of its parent; the departure of the only player who sees it | `Object` |
| actor | `dlmp.create_actor` | `dlmp.destroy_actor`; the owner's stop | `Actor` |
| world weapon | `dlmp.create_weapon` | `dlmp.destroy_weapon`; the owner's stop | `Weapon` |
| effect | `dlmp.create_effect` | `dlmp.destroy_effect`; the end of its duration; the owner's stop; the removal of the player or vehicle it is on | `Effect` |
| sound | `dlmp.create_sound` | `dlmp.destroy_sound`; the owner's stop; the removal of the player, vehicle, object or actor it is on; the departure of the only player who hears it | `Sound` |
| label | `dlmp.create_label` | `dlmp.destroy_label`; the owner's stop; the removal of the player or vehicle it is attached to; the departure of the only player who sees it | `Label` |
| blip | `dlmp.create_blip` | as a label | `Blip` |
| objective marker | `dlmp.create_objective_marker` | `dlmp.destroy_objective_marker`; otherwise as a label | `ObjectiveMarker` |
| gang zone | `dlmp.create_gang_zone` | `dlmp.destroy_gang_zone`; the owner's stop | `GangZone` |
| building removal | `dlmp.remove_buildings` | `dlmp.restore_buildings`; the owner's stop | `BuildingRemoval` |
| sea level | `dlmp.set_sea_level` | `dlmp.reset_sea_level`; the owner's stop | `SeaLevel` |
| world gravity | `dlmp.set_world_gravity` | `dlmp.reset_world_gravity`; the owner's stop | `WorldGravity` |
| world properties | `dlmp.set_world_properties` | `dlmp.reset_world_properties`; the owner's stop | `WorldProperties` |
| world ceilings | `dlmp.set_world_ceilings` | `dlmp.reset_world_ceilings`; the owner's stop | `WorldCeilings` |
| world game speed | `dlmp.set_world_game_speed` | `dlmp.reset_world_game_speed`; the owner's stop | `WorldGameSpeed` |
| traffic lights | `dlmp.set_traffic_lights` | `dlmp.reset_traffic_lights`; the owner's stop | `TrafficLights` |
| checkpoint | `dlmp.create_checkpoint` | `dlmp.destroy_checkpoint`; the owner's stop; the departure of its player | `Checkpoint` |
| world marker | `dlmp.create_world_marker` | `dlmp.destroy_world_marker`; the owner's stop; the departure of the only player who sees it | `WorldMarker` |
| colshape | `dlmp.create_colshape` | `dlmp.destroy_colshape`; the owner's stop | `Colshape` |
| team | `dlmp.create_team` | `dlmp.destroy_team`; the owner's stop; its members go teamless | `Team` |
| voice channel | `dlmp.create_voice_channel` | `dlmp.destroy_voice_channel`; the owner's stop; its members stop hearing it | `VoiceChannel` |

The ids of created elements count up and are not reused while the server runs. A player id is a slot: the next
connection may get the id of a player who left ([Players](#players)).

### Limits

A create past the server's limit fails with `nil, err`. A player is shown the nearest elements of a family up to its
limit for one player, within the stream distance; the rest come as they get nearer.

| Family | On the server | Shown to one player | Stream distance |
|---|---|---|---|
| player | `max_players` | 50, the spectate target and the players in vehicles it is shown first | 420 m |
| vehicle | 4096 | 1000, the ones it sits in first | 200 m |
| pickup | 4096 | 620 | 100 m |
| object | 65536 | 12000 | the object's `stream_distance`, 300 m by default, up to 1500 m |
| actor | 1000 | 100 | 150 m |
| world weapon | 1000 | 64 | 350 m |
| effect | 4096; 1024 a resource, 4 on one player or vehicle | 128 | 200 m |
| sound | 1024; 4 on one entity | 4 | the sound's `distance`, 50 m by default, up to 500 m |
| label, blip, objective marker, gang zone, colshape | 4096 each | 256 labels, 100 blips, 32 objective markers, 1024 gang zones, 256 colshapes | |
| building removal | 1024 | 1024 | |
| sea level | 256 | | |
| world gravity | 256 | | |
| world properties | 256 | | |
| world ceilings | 256 | | |
| checkpoint | 16 a player | 16 | |
| world marker | 4096 | 12 cylinders, arrows and rings and 32 coronas | |
| team, voice channel | 4096 each | | |

A map document holds up to 65536 objects, 1024 effects, 512 points and checkpoints and 256 of each other family, in a
file of up to 32 MiB; `dlmp.load_map` fails without placing anything when the server has no room for all of it.

A respawn (`dlmp.respawn_vehicle`, or the server's own after the vehicle's respawn delay) keeps the vehicle, its id and
its handles. A vehicle that blew up or drowned stays a wreck until it is respawned or destroyed. A collectible pickup collected with `respawn_ms` is not removed: until it
respawns, `dlmp.collect_pickup` returns `nil, err`, and `dlmp.destroy_pickup` still removes it.

### Other state a resource holds

Some things are not elements but still belong to the resource that made them and end with its stop:

- the dialog, passive table, menu and offer a resource shows a player (one of each per player), and an edit session;
- views (`dlmp.open_view`) and the resource's client files;
- what a map placed (`dlmp.load_map`; `map:unload()` removes it earlier);
- HUD entries (announcements, countdowns, status lines, the kill feed, progress bars, notifications, gauges, the
  speedometer, action prompts) the resource wrote last;
- declared actions (`dlmp.register_action`) and platform key overrides;
- model draw distances (`dlmp.set_model_draw_distance`) and model hours (`dlmp.set_model_hours`);
- the UI theme (`dlmp.set_ui_theme`) and the server list's mode and map texts (`dlmp.set_mode_text`,
  `dlmp.set_map_text`), when this resource set them.

Server-wide settings are no one's: the spawn point, vehicle jacking, the RC range, the player list scope, garage doors, open mod shops and Pay'n'Sprays,
weapon properties and allowances, damage multipliers, the drive-by interval and the server password stay as they were
set after the resource that set them stops. Explosions, fires and projectiles are effects, not elements: there is
nothing to hold or remove.

## Ownership

- The resource that creates an element owns it. Ownership means two things: the stop of the resource removes the
  element, and the element's events are sourced under the resource's `dlmp.resource_root`.
- Ownership is not access control. Any resource may read, change and destroy an element another resource created, for
  example any vehicle in `dlmp.vehicles()`. A destroy by another resource removes the element for its owner too.
- A stop removes the resource's elements after its `resource_stop` handlers ran, so the elements those handlers created
  go as well; elements already gone are skipped. A `resource_start` that fails removes what it created the same way.
- A reload is a stop and a start: the elements of the old run are removed, and the old VM's handles go with it.
- Each family has its own typed `dlmp.create_<family>` and `dlmp.destroy_<family>`; there is no generic destroy, since
  each family checks and cleans up in its own way (destroying a vehicle lets go of its RC driver, its trailer and what
  its winch carries, and takes the labels, blips, objective markers and objects attached to it along).
- A destroy raises no events: no `player_exit_vehicle`, `trailer_detach`, `winch_detach`, `colshape_leave`,
  `checkpoint_leave` or `world_marker_leave` comes from it.

## Handles

A handle holds only the element's family and id; a player handle also remembers the connection it belongs to. Every read
and every action goes through the server at the moment of the call, so a handle kept across server steps never returns
stale data.

- An event gives each handler fresh handles. Handles of the same element compare equal with `==`; `tostring` names the
  family and the id (`"vehicle:5"`).
- A handle is a Lua value, and two equal handles are still two different table keys. Key per-element state by
  `handle:id()`.
- A handle belongs to the VM that made it: it cannot cross into another resource ([Calling other
  resources](resources.md#calling-other-resources)). Pass the id and look the element up on the other side
  (`dlmp.get_player(id)`).
- A handle of the wrong family where another is expected (`dlmp.destroy_vehicle(pickup)`) raises an error.

### Handles after removal

| Call | A player that left | A removed vehicle, pickup or other element | A timer that ended |
|---|---|---|---|
| `id()`, `==`, `tostring` | work | work | — |
| reads | `nil, err` | `nil, err` | `is_active()` is `false` |
| actions, `dlmp.destroy_*`, passing it to another function | `nil, err` | `nil, err` | `cancel()` does nothing |
| after its id is taken again | remains bound to the disconnected player | ids are not reused | — |

A timer ends after its last repeat, on `cancel()` and with the stop of its resource; it is not an element.

## Players

- A player comes into being when a connection joins, and lives from `player_connect` until `player_disconnect`. With an
  auth resource configured, a connection is first a `Pending` that only the auth resource sees; it becomes a player
  when that resource accepts it ([ADR 0052](../adr/0052-auth-gate-preauth.md)).
- Players have no owner and hang under the root. Player events therefore reach `dlmp.root` handlers, never
  `dlmp.resource_root` ones, and the stop of a resource does nothing to the players.
- Every departure goes through one removal path ([ADR 0021](../adr/0021-single-player-removal-cleanup-seam.md)) and
  raises `player_disconnect(player, reason)` with `reason` `"quit"`, `"timeout"`, `"kicked"`, `"overflow"` or
  `"replaced"` (the same device joined again, [Rejoin](../protocol/connection.md#rejoin))
  ([Disconnect](../protocol/connection.md#disconnect)). The player chooses `"replaced"` as freely as `"quit"`: a mode
  that punishes leaving a fight treats both alike. It also comes after a kick from a timer or from another handler.
  Inside its handlers the player is already removed: `id()` works, reads and actions return `nil, err`.
- A player id is a slot that a later connection reuses, but never before `player_disconnect` of the previous player has
  been delivered. A handle belongs to one connection: after `player_disconnect` it can no longer act on any
  player, even if another player now holds the id, and it equals only handles of its own connection.
- Keep per-player state in a table keyed by `player:id()` and clear the entry in `player_disconnect`.
- `dlmp.source` of a player event is the player's tree node, and the tree knows players by id. A handler attached to a
  saved player `dlmp.source` stays until the resource stops and fires for the next player of that id too, so attach
  player handlers to `dlmp.root` and filter there.

```lua
local kills = {}

dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    kills[player:id()] = 0
end)

dlmp.add_event_handler("player_death", dlmp.root, function(victim, killer)
    if killer and kills[killer:id()] then
        kills[killer:id()] = kills[killer:id()] + 1
    end
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    kills[player:id()] = nil
end)
```

### A safe zone

[`player:set_damage_proof(class, proof)`](../../resources/.types/dlmp.lua#Player:set_damage_proof) protects a player
from the damage another player deals (`"players"`), from everything else (`"environment"`) or from both (`"all"`). The
player's own game refuses such damage before it applies, so the player shows no hit reaction, loses no health and raises
no `player_damage` ([ADR 0133](../adr/0133-damage-protection-of-players.md)). Protection stays through death and
respawn, so a mode turns it off itself when the reason ends.

Protection alone lets players inside the zone shoot those outside it.
[`player:set_control_enabled(control, enabled)`](../../resources/.types/dlmp.lua#Player:set_control_enabled) takes
single controls away and leaves walking: with `"fire"` and `"aim"` off, the player's game neither shoots nor punches,
and the server refuses the shots and blows a modified client still sends. Disabled controls also stay through death and
respawn. A safe zone around a spawn is a colshape:

```lua
local zone = dlmp.create_colshape({ kind = "sphere", x = 2495.0, y = -1670.0, z = 13.3, radius = 25.0 })

local function make_safe(player, safe)
    player:set_damage_proof("players", safe)
    player:set_control_enabled("fire", not safe)
    player:set_control_enabled("aim", not safe)
end

dlmp.add_event_handler("colshape_enter", zone, function(_, player)
    if player then
        make_safe(player, true)
    end
end)

dlmp.add_event_handler("colshape_leave", zone, function(_, player)
    if player then
        make_safe(player, false)
    end
end)
```

### Racers that pass through each other

[`player:set_ghost(ghost)`](../../resources/.types/dlmp.lua#Player:set_ghost) lets a player and the vehicle it drives pass
through every player (`true`) or through the players of the same group (a number); `false` makes it solid again
([ADR 0135](../adr/0135-ghost-modes.md)). The mode follows the player from vehicle to vehicle and stays through death and
respawn, so a race sets it when a player joins and clears it when the player leaves:

```lua
local RACE_GROUP = 1

local function join_race(player)
    player:set_ghost(RACE_GROUP)
end

local function leave_race(player)
    player:set_ghost(false)
end
```

The racers still collide with players outside the race. Vehicles that nobody drives are obstacles for everyone, so remove
a car its driver abandoned on the track.

## Events with a removed source

Events reach the resources one at a time in the order the server committed them
([ADR 0048](../adr/0048-game-event-stream.md)), so an element may be gone by the time an event about it is delivered:
a handler of an earlier event in the same server step may have removed it.

- **Removed inside a dispatch.** When a handler removes the source of the event it is handling, the remaining handlers
  of that event still run with the same source; their reads of it return `nil, err`.
- **Vehicles, objects, checkpoints, world markers and colshapes** removed after the event was raised take the event with them: it is
  dropped. A refusable event about a removed vehicle counts as refused, and the server decides the request against the
  current state. `colshape_enter` and `colshape_leave` are also dropped when the player or vehicle crossing was removed.
  `voice_channel_join` and `voice_channel_leave` are dropped when the channel or the player was removed.
  `vehicle_syncer` names only players who are still there; one who left is `nil`.
- **Events that need a live player** leave with a player who was removed after they were raised: `player_action`,
  offer answers, `player_stream_in` and `player_stream_out`, checkpoint, world marker and colshape crossings, view callbacks,
  `player_key_change`, `player_weapon_reload` and `player_suspicion`.
- **Facts the server already committed** about a removed player are still delivered: damage, death (with the killer
  for scoring), chat, commands and the rest. Their player handles read `nil, err`, and `player_disconnect` of that
  player follows in the same step.
- **`pickup_interact`** is delivered even when an earlier handler removed the pickup; actions on the pickup then return
  `nil, err`.
- **Removal raises nothing on its own:** destroying an object raises no `object_move_end`, destroying a colshape,
  checkpoint or world marker raises no leave, and a player leaving raises only `player_disconnect`.
