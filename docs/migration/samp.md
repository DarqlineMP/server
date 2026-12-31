# From SA:MP and open.mp

Use the tables below to find equivalents for SA:MP and open.mp callbacks and native functions.
Start with [Moving a game mode](README.md), then compare the [deathmatch example](example.md) in Pawn and Lua.

A native that takes `playerid` usually maps to a method on a [`Player`](../../resources/.types/dlmp.lua#Player)
handle. Many methods also have a `dlmp.<name>(player, ...)` form. Setters return `true` on success
or `nil` and a reason on failure.

Review any automatically converted code. When a row says “none,” the API has no direct equivalent.
Check the suggested alternative and [feature status](features.md), then adapt the part of your game mode that uses that function or event.

## From ids to handles

| SA:MP | DarqlineMP |
|---|---|
| `playerid`, `vehicleid`, `objectid`, ... | A handle: `Player`, `Vehicle`, `Object`, ... Creation returns it, events pass it. |
| `INVALID_PLAYER_ID`, `INVALID_VEHICLE_ID` | `nil` |
| `IsPlayerConnected(i)` in a `for` loop up to `MAX_PLAYERS` | `for _, player in ipairs(dlmp.players()) do ... end` |
| A global array indexed by `playerid` | A Lua table keyed by `player:id()`, cleared in `player_disconnect` |
| An id stored for later | The handle itself. A `Player` handle belongs to one connection: after the player disconnects, `id()` still returns the old id, and calls that need a connected player return `nil, err`, even if another player now has that id. `dlmp.get_player(id)` turns an id from another resource back into a handle. |
| `GetPlayerPoolSize`, `GetVehiclePoolSize`, `GetActorPoolSize`, `GetPlayers`, `GetVehicles`, `GetActors` | `dlmp.players()`, `dlmp.vehicles()`; `dlmp.actors()` lists the actors of the calling resource |
| `IsValidVehicle`, `IsValidObject`, `IsValidActor`, `IsValidPickup`, `IsValid3DTextLabel`, `IsValidGangZone`, `IsValidMenu`, `IsValidPlayerObject`, `IsValidPlayerPickup`, `IsValidPlayer3DTextLabel`, `IsValidPlayerGangZone`, `IsValidTextDraw`, `IsValidPlayerTextDraw` | Methods that need the entity return `nil, err` after it is removed. `id()` still returns its id. |

## From filterscripts to resources

| SA:MP | DarqlineMP |
|---|---|
| Game mode (`.amx` in `gamemodes/`) | A [resource](../scripting/resources.md) of `type = "gamemode"` |
| Filterscript | A separate resource with its own start, stop and reload cycle. The server cleans up its elements on stop. |
| `OnFilterScriptInit`, `OnFilterScriptExit` | `resource_start`, `resource_stop` with `dlmp.resource_root` as the source |
| `#include` of shared code | `require` within the resource, or an export of a library resource called through `dlmp.import(name)` |
| `CallRemoteFunction`, `CallLocalFunction` | Call an exported function through `dlmp.import(name)` or raise an [event](../scripting/events.md#events-between-resources) with `dlmp.trigger_event` to notify subscribers. Within a resource, call the Lua function directly. |
| `GameModeExit` | `resource stop` or `resource reload` on the [console](../server/README.md#console) |
| `server.cfg` (`gamemode0`, `filterscripts`, `plugins`) | `server.toml` and the resources it starts: [Configuration](../server/configuration.md) |
| `SetSVarInt`, `GetSVarInt` and the other server variables | Store values in a Lua table. Export a function for other resources to access them. |

## Callbacks

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `OnGameModeInit`, `OnGameModeExit` | `resource_start`, `resource_stop` with `dlmp.resource_root` as the source |
| `OnFilterScriptInit`, `OnFilterScriptExit` | Handle `resource_start` and `resource_stop` in the resource that replaces the filterscript. |
| `OnIncomingConnection` | `player_connecting(name, ip)`. Return `false, reason` to reject the connection and show the reason to the player. |
| `OnPlayerConnect`, `OnPlayerDisconnect` | `player_connect`, `player_disconnect` (with the reason) |
| `OnPlayerFinishedDownloading`, `OnPlayerRequestDownload` | none: the server delivers resource models and client files itself |
| `OnPlayerRequestClass`, `OnPlayerRequestSpawn` | none: choose the skin and the place yourself, for example in a dialog, then `player:spawn(args)` |
| `OnPlayerSpawn`, `OnPlayerDeath` | `player_spawn`, `player_death(player, killer, weapon, body_part)` |
| `OnPlayerTakeDamage`, `OnPlayerGiveDamage` | `player_damage`, raised once for the victim with the attacker |
| `OnPlayerGiveDamageActor` | `actor_damage(actor, attacker, weapon, body_part, amount)` for the resource that created the actor; `actor_death` when it dies |
| `OnPlayerText` | `player_chat`; return `false` to stop the broadcast |
| `OnPlayerCommandText` | [`dlmp.add_command_handler`](../../resources/.types/dlmp.lua#dlmp.add_command_handler), one handler per command, with the arguments split |
| `OnRconCommand` | [`dlmp.add_console_command`](../../resources/.types/dlmp.lua#dlmp.add_console_command) |
| `OnRconLoginAttempt` | none: the [remote console](../server/remote-console.md) signs operators in by key, and `/rcon <command>` in the game needs no login: it runs within the rights of the player's [roles](../server/roles.md#the-console-from-the-game) |
| `OnDialogResponse` | the callback passed to [`dlmp.show_dialog`](../../resources/.types/dlmp.lua#dlmp.show_dialog) |
| `OnPlayerSelectedMenuRow`, `OnPlayerExitedMenu` | the callbacks passed to [`dlmp.show_menu`](../../resources/.types/dlmp.lua#dlmp.show_menu) |
| `OnPlayerStateChange` | `player_state_change`; `player_enter_vehicle` and `player_exit_vehicle` for seats |
| `OnPlayerEnterVehicle`, `OnPlayerExitVehicle` | `vehicle_start_enter` (return `false` to keep the player out), `player_exit_vehicle` |
| `OnVehicleDeath`, `OnVehicleSpawn` | `vehicle_death`, `vehicle_respawn` |
| `OnVehicleDamageStatusUpdate` | `vehicle_damage` |
| `OnUnoccupiedVehicleUpdate` | `vehicle_syncer` identifies the player simulating an unoccupied vehicle. The server tracks its position. |
| `OnTrailerUpdate` | `trailer_attach`, `trailer_detach` |
| `OnVehicleMod`, `OnVehiclePaintjob`, `OnVehicleRespray`, `OnEnterExitModShop` | `vehicle_mod`, `vehicle_paintjob`, `vehicle_respray` (return `false` to refuse), `mod_shop_enter` (can be refused too) and `mod_shop_leave`. The shops are shut until [`dlmp.set_mod_shops_open`](../../resources/.types/dlmp.lua#dlmp.set_mod_shops_open) and [`dlmp.set_resprays_open`](../../resources/.types/dlmp.lua#dlmp.set_resprays_open) open them, and no money is taken: charge the `price` of the event |
| `OnVehicleSirenStateChange` | none: `vehicle:siren()` reads the state; `vehicle_control` reports a driver's engine and lights switches |
| `OnVehicleStreamIn`, `OnVehicleStreamOut`, `OnActorStreamIn`, `OnActorStreamOut` | none: the server streams them |
| `OnPlayerStreamIn`, `OnPlayerStreamOut` | `player_stream_in`, `player_stream_out` |
| `OnPlayerPickUpPickup`, `OnPlayerPickUpPlayerPickup` | `pickup_interact(player, pickup, info)` |
| `OnPlayerEnterCheckpoint`, `OnPlayerLeaveCheckpoint`, `OnPlayerEnterRaceCheckpoint`, `OnPlayerLeaveRaceCheckpoint` | `checkpoint_enter`, `checkpoint_leave` for every kind of checkpoint |
| `OnPlayerEnterGangZone`, `OnPlayerLeaveGangZone`, `OnPlayerEnterPlayerGangZone`, `OnPlayerLeavePlayerGangZone` | `colshape_enter`, `colshape_leave` of a box colshape over the zone |
| `OnPlayerClickGangZone`, `OnPlayerClickPlayerGangZone` | `player_waypoint` with the point the player marked |
| `OnPlayerKeyStateChange` | `player_key_change`, or `player_action` for a key of your own ([`dlmp.register_action`](../../resources/.types/dlmp.lua#dlmp.register_action)) |
| `OnPlayerWeaponShot` | `player_weapon_fire` |
| `OnPlayerInteriorChange` | `player_interior_change` |
| `OnPlayerClickMap` | `player_waypoint` |
| `OnPlayerClickPlayer` | none: open a menu or a dialog of players instead |
| `OnPlayerClickTextDraw`, `OnPlayerClickPlayerTextDraw` | a menu, a dialog, an action key or a [view](../guides/views.md) |
| `OnPlayerUpdate` | none: use the events of what changes, or a timer that reads the player; for AFK checks, `player:is_paused()` with `player_pause` for an open menu and [`player:idle_ms()`](../../resources/.types/dlmp.lua#Player:idle_ms) for a player who stopped touching the controls |
| `OnObjectMoved`, `OnPlayerObjectMoved` | `object_move_end` |
| `OnPlayerEditObject`, `OnPlayerEditAttachedObject`, `OnPlayerSelectObject` | an edit session ([`dlmp.begin_edit`](../../resources/.types/dlmp.lua#dlmp.begin_edit)), or the `map_editor` Studio |
| `OnClientCheckResponse` | none: the server checks the client's build and files itself |
| `OnScriptLoadPlayer`, `OnScriptUnloadPlayer` | `player_connect` in the resource's `resource_start` loop over `dlmp.players()` |
| `OnNPC...` callbacks of the open.mp NPC component | none yet: NPCs that move are [planned](features.md#world) |

## Server

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `SetGameModeText` | `dlmp.set_mode_text(text)` |
| `SendRconCommand`, `SendRconCommandf` | the matching call: `dlmp.set_server_password` for `password`, `dlmp.ban_ip` for `banip`; other settings live in `server.toml` |
| `GetConsoleVarAsBool`, `GetConsoleVarAsInt`, `GetConsoleVarAsFloat`, `GetConsoleVarAsString`, `GetServerVarAsBool`, `GetServerVarAsInt`, `GetServerVarAsFloat`, `GetServerVarAsString` | [`dlmp.setting(name)`](../../resources/.types/dlmp.lua#dlmp.setting) for a value the operator sets for the resource: the resource declares the setting with its type, default and range under `[settings]` in `resource.toml`, and the operator sets it in `server.toml` ([Settings](../scripting/resources.md#settings)). `hostname` and `maxplayers` are [`dlmp.server_name()`](../../resources/.types/dlmp.lua#dlmp.server_name) and [`dlmp.max_players()`](../../resources/.types/dlmp.lua#dlmp.max_players); the server's other values are not readable |
| `AddServerRule`, `SetServerRule`, `RemoveServerRule`, `IsValidServerRule` | a fixed set instead of free rules: `dlmp.set_map_text` for `mapname`; `language`, `website` (for `weburl`) and `discord` in [`server.toml`](../server/configuration.md); the launcher shows them in the server's panel |
| `GetMaxPlayers` | [`dlmp.max_players()`](../../resources/.types/dlmp.lua#dlmp.max_players): `max_players` of `server.toml` |
| `GetTickCount` | `dlmp.uptime_ms()`: milliseconds since the server started, the same within one server step; `dlmp.set_timer` for delays |
| `gettime`, `getdate` | [`dlmp.date`](../../resources/.types/dlmp.lua#dlmp.date): the date and the time of day of `dlmp.unix_time()` at a fixed UTC offset in minutes, with the weekday and the day of the year; [`dlmp.time`](../../resources/.types/dlmp.lua#dlmp.time) turns a date back into unix seconds |
| `GetServerTickRate`, `GetNetworkStats`, `GetPlayerNetworkStats`, `NetStats_BytesReceived`, `NetStats_BytesSent`, `NetStats_ConnectionStatus`, `NetStats_GetConnectedTime`, `NetStats_GetIpPort`, `NetStats_MessagesReceived`, `NetStats_MessagesRecvPerSecond`, `NetStats_MessagesSent`, `NetStats_PacketLossPercent` | `player:ping()`; the console's `perf` command reports the server's load |
| `BlockIpAddress`, `UnBlockIpAddress`, `IsBanned`, `ClearBanList` | `dlmp.ban_ip(ip, reason, seconds)`, `dlmp.unban_ip(ip)`, `dlmp.bans()` |
| `SetTimer`, `SetTimerEx` | [`dlmp.set_timer(ms, repeats, fn, ...)`](../../resources/.types/dlmp.lua#dlmp.set_timer). Set `repeats` to 0 to repeat until canceled. |
| `KillTimer`, `IsValidTimer`, `IsRepeatingTimer`, `GetTimerInterval`, `GetTimerRemaining`, `CountRunningTimers`, `GetRunningTimers` | `timer:cancel()`, `timer:is_active()`, `timer:remaining_ms()`; keep your own list for a count |
| `HTTP` | [`dlmp.http.request`](../../resources/.types/dlmp.lua#DlmpHttp.request): HTTPS to public addresses only; the callback gets the status, headers and body |
| `SHA256_PassHash` | [`dlmp.hash_password`](../../resources/.types/dlmp.lua#dlmp.hash_password) and `dlmp.verify_password` (a slow, salted hash) for new passwords; [`dlmp.verify_legacy_password`](../../resources/.types/dlmp.lua#dlmp.verify_legacy_password) with `scheme = "sha256"` and the salt checks the hashes it stored: [Move accounts from another server](../guides/storage.md#move-accounts-from-another-server) |
| `print`, `printf`, `format` | `print`, `string.format` |
| `floatstr`, `VectorSize`, `acos`, `asin`, `atan`, `atan2` | `tonumber`, `math.sqrt(x*x + y*y + z*z)`, `math.acos`, `math.asin`, `math.atan(y, x)` (degrees through `math.deg`) |
| `GetWeaponName`, `GetWeaponSlot` | Read `name` and `slot` from `dlmp.weapon_info(weapon)`. It also provides names for causes of death. |
| `AllowInteriorWeapons`, `AreInteriorWeaponsAllowed` | `dlmp.set_weapon_allowed(weapon, allowed)` per weapon |
| `AllowAdminTeleport`, `IsAdminTeleportAllowed`, `AllowPlayerTeleport`, `IsPlayerTeleportAllowed` | `player_waypoint` and `player:teleport` |
| `AllowNickNameCharacter`, `IsNickNameCharacterAllowed`, `IsValidNickName` | none: the server checks names; refuse others in `player_connecting` |
| `ToggleChatTextReplacement`, `ChatTextReplacementToggled` | none: chat is sent as typed, without control characters |
| `LimitGlobalChatRadius` | `player_chat`: return `false` and `player:send_chat(recipients, text)` to the players [`dlmp.players_near`](../../resources/.types/dlmp.lua#dlmp.players_near) finds; the bundled `local_chat` resource does this ([Nearby chat](../guides/chat-and-commands.md#nearby-chat)) |
| `LimitPlayerMarkerRadius`, `ShowPlayerMarkers`, `SetPlayerMarkerForPlayer`, `GetPlayerMarkerForPlayer` | a blip attached to the player: `dlmp.create_blip({ attach_player = player, player = viewer })` |
| `ShowNameTags`, `SetNameTagDrawDistance`, `DisableNameTagLOS` | `player:set_nametag_visible(visible)`, `player:set_nametag_distance(distance)` |
| `SetTeamCount` | none: [`dlmp.create_team`](../../resources/.types/dlmp.lua#dlmp.create_team) makes as many as needed |
| `SetDeathDropAmount` | none: drop money yourself in `player_death` |
| `EnableTirePopping` | none: tires pop as in the game |
| `EnableZoneNames` | `dlmp.set_game_hud_visible(target, "zone_name", visible)` |
| `EnableStuntBonusForAll`, `EnableStuntBonusForPlayer` | none: there are no stunt bonuses |
| `UsePlayerPedAnims`, `EnableAllAnimations`, `AreAllAnimationsEnabled`, `IsValidAnimationLibrary` | `player:set_walking_style(style)`; every library of the [animation catalog](../catalog/animations.md) is available |
| `DisableInteriorEnterExits` | Entrances are closed by default. To enable them, call [`dlmp.set_entrances_open(true)`](../../resources/.types/dlmp.lua#dlmp.set_entrances_open); a `player_use_entrance` handler can deny access |
| `ConnectNPC` | none yet: NPCs that move are [planned](features.md#world) |

## World

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `SetWorldTime`, `GetWorldTime` | `dlmp.freeze_clock(hour, 0)`, `dlmp.clock_time()`; `dlmp.run_clock` and `dlmp.realtime_clock` let the clock run |
| `SetPlayerTime`, `GetPlayerTime` | `player:set_time(hour, minute)` until `player:reset_time()`, `player:time()` |
| `TogglePlayerClock`, `PlayerHasClockEnabled` | `dlmp.set_game_hud_visible(player, "clock", visible)` |
| `SetWeather`, `GetWeather` | `dlmp.set_world_weather(weather)`, `dlmp.world_weather()`: players who join later get it too |
| `SetPlayerWeather`, `GetPlayerWeather` | `player:set_weather(weather)` until `player:reset_weather()`, `player:weather()`. Unlike `SetWeather`, the world weather does not replace it |
| `SetGravity`, `GetGravity` | `dlmp.set_world_gravity({ gravity = g })` for each virtual world and interior you use; it pulls vehicles, objects and the bodies of players without their own gravity. If you need to read it later, store the value in your resource. |
| `CreateExplosion`, `CreateExplosionForPlayer` | `dlmp.create_explosion(spec)` in a virtual world and interior |
| `RemoveBuildingForPlayer`, `GetPlayerBuildingsRemoved` | `dlmp.remove_buildings(spec)`: for everyone in a virtual world and interior rather than one player, undone by `dlmp.restore_buildings(removal)`; model `-1` is a spec without `model`, limited to 250 m; `#dlmp.building_removals()` counts the removals of the calling resource. A mapping's lines become a map's building removals with [`import-map`](map-import.md) |

## Players

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `SendClientMessage`, `SendClientMessagef` | `player:send_message(text)`, or a list of colored runs `{ { text = "...", color = 0xRRGGBB } }` |
| `SendClientMessageToAll`, `SendClientMessageToAllf` | [`dlmp.send_message(dlmp.root, text)`](../../resources/.types/dlmp.lua#dlmp.send_message); a list of players instead of `dlmp.root` reaches only them |
| `SendPlayerMessageToPlayer`, `SendPlayerMessageToPlayerf`, `SendPlayerMessageToAll`, `SendPlayerMessageToAllf` | `player:send_chat(recipients, text)` |
| `GetPlayerName`, `SetPlayerName` | `player:name()`, `player:set_name(name)` |
| `GetPlayerIp`, `GetPlayerRawIp` | `player:ip()`, which returns the address as text, such as `"127.0.0.1"`; there is no integer form; inside `player_disconnect` it returns `nil, err`, so read the address earlier if the disconnect handler logs it |
| `gpci`, `GetPlayerVersion`, `IsPlayerUsingOfficialClient`, `IsPlayerUsingOmp`, `SendClientCheck` | none: every player runs the DarqlineMP client that the launcher keeps up to date; an account is the stable id of an installation (`accounts` resource) |
| `IsPlayerNPC` | none: every player is a person |
| `IsPlayerAdmin`, `SetPlayerAdmin` | `player:has_right(right)` and `player:rank()` against the [roles](../server/roles.md) `server.toml` defines; the console's `role add <id> <role> <minutes>` gives a role. There is no RCON password login (`/rcon login`): rights come from the player's account, and `/rcon <command>` runs a console command within them |
| `SpawnPlayer`, `SetSpawnInfo`, `GetSpawnInfo` | `player:spawn(args)`; `player:set_respawn(args)` decides where a death respawns; `dlmp.set_spawn_point(point)` for the first spawn |
| `IsPlayerSpawned` | `player:is_spawned()` |
| `SetPlayerPos`, `SetPlayerPosFindZ`, `SetPlayerFacingAngle`, `SetPlayerInterior` | `player:teleport({ x, y, z, heading, interior })`; `ground = true` finds the ground; it fails for a dead player, whose respawn point `player:set_respawn` sets |
| `GetPlayerPos`, `GetPlayerFacingAngle`, `GetPlayerInterior` | `player:position()`, `player:heading()`, `player:interior()` |
| `GetPlayerZoneName`, `GetPlayer2DZone`, `GetPlayer3DZone` and other zone-name helpers from includes | `dlmp.zone_name(x, y, z)` with `player:position()`: the district the game's HUD shows there and its city, in English |
| `GetPlayerDistanceFromPoint`, `IsPlayerInRangeOfPoint` | [`player:distance_to(x, y, z)`](../../resources/.types/dlmp.lua#Player:distance_to); the player is in range when the distance is at most the range. `player:distance_to(other)` measures to a player or vehicle in the same virtual world and interior |
| `GetPlayerRotationQuat` | `player:heading()`: a player stands upright |
| `SetPlayerVirtualWorld`, `GetPlayerVirtualWorld` | `player:set_virtual_world(world)`, `player:virtual_world()` |
| `SetPlayerHealth`, `GetPlayerHealth` | `player:set_health(value)`, `player:health()`; `player:add_health(amount, max)` heals up to a cap |
| `SetPlayerHealth(playerid, FLOAT_INFINITY)` or a very large health for god mode, a safe zone or spawn protection | [`player:set_damage_proof(class, true)`](../../resources/.types/dlmp.lua#Player:set_damage_proof) with `"all"`, `"players"` or `"environment"`: health stays within 0..200, and the player's client prevents both the damage and the hit reaction; `player:set_damage_proof(class, false)` ends it |
| `SetPlayerArmour`, `GetPlayerArmour` | `player:set_armor(value)`, `player:armor()`; `player:add_armor(amount, max)` |
| `GivePlayerMoney`, `GetPlayerMoney`, `ResetPlayerMoney` | `player:give_money(amount)`, `player:money()`, `player:set_money(0)` |
| `SetPlayerScore`, `GetPlayerScore` | none: keep scores in the game mode; show them with a status line or a table |
| `SetPlayerSkin`, `GetPlayerSkin`, `GetPlayerCustomSkin` | `player:set_skin(model, variant)`, `player:skin()` |
| `SetPlayerWantedLevel`, `GetPlayerWantedLevel` | `player:set_wanted(level)`, `player:wanted()` |
| `PlayCrimeReportForPlayer` | none |
| `SetPlayerColor`, `GetPlayerColor`, `GetDefaultPlayerColour` | `player:set_color(color)`, `player:color()` (nil: the theme's color) |
| `SetPlayerTeam`, `GetPlayerTeam` | `player:set_team(team)`, `player:team()` with a team from `dlmp.create_team` |
| `SetPlayerVelocity`, `GetPlayerVelocity` | `player:set_velocity(x, y, z)`, `player:velocity()` |
| `SetPlayerDrunkLevel`, `GetPlayerDrunkLevel` | `player:set_drunk_level(level)`, `player:drunk_level()` |
| `SetPlayerGravity`, `GetPlayerGravity` | `player:set_gravity(gravity)`, `player:gravity()`; it pulls only the player's body, not the vehicle the player drives |
| `SetPlayerWorldBounds`, `GetPlayerWorldBounds`, `ClearPlayerWorldBounds` | `player:set_world_bounds(min_x, min_y, max_x, max_y)`, `player:world_bounds()`, `player:clear_world_bounds()` |
| `TogglePlayerControllable`, `IsPlayerControllable` | `player:set_frozen(frozen)`, `player:is_frozen()` (the opposite flag) |
| `TogglePlayerGhostMode`, `GetPlayerGhostMode` | [`player:set_ghost(true)`](../../resources/.types/dlmp.lua#Player:set_ghost), `player:ghost()`; it covers the vehicle the player drives too |
| `DisableRemoteVehicleCollisions` | `player:set_ghost(true)` for each player, or `player:set_ghost(group)` so that only the players of one group pass through each other. Players on foot pass through each other as well; parked vehicles stay solid |
| `TogglePlayerWidescreen`, `IsPlayerWidescreenToggled` | none |
| `SetPlayerShopName` | none: shops are closed; build a shop with a menu |
| `GetPlayerState` | `player:state()`: `"on_foot"`, `"driver"`, `"passenger"`, `"dead"`, `"spectating"` |
| `GetPlayerKeys` | `player:keys()`: the names of the held keys (see [Keys](#keys)) |
| `GetPlayerPing` | `player:ping()` |
| `IsPlayerConnected` | the handle: `player:name()` returns `nil, err` once the player has left |
| `IsPlayerStreamedIn` | `player_stream_in`, `player_stream_out` |
| `IsPlayerCuffed` | `player:special_action() == "cuffed"`; a cuffed passenger keeps the cuffs |
| `GetPlayerSurfingVehicleID`, `GetPlayerSurfingObjectID`, `GetPlayerSurfingOffsets`, `GetPlayerSurfingPlayerObjectID` | `player:carrier()`: the vehicle or object, the offset in its own axes (right, forward, up) and the carriage of a train; there are no per-player objects to stand on |
| `GetPlayerTargetPlayer`, `GetPlayerTargetActor` | `player:target()` (a client claim; do not reward or punish by it) |
| `ApplyAnimation`, `ClearAnimations` | `player:apply_animation(args)`, `player:clear_animations()` |
| `GetPlayerAnimationIndex`, `GetPlayerAnimationFlags`, `GetPlayerAnimFlags`, `GetAnimationName` | `player:animation()` |
| `SetPlayerSpecialAction`, `GetPlayerSpecialAction` | `player:set_special_action(action)`, `player:special_action()`: `SPECIAL_ACTION_USEJETPACK` is `"jetpack"`, `HANDSUP` `"hands_up"`, `USECELLPHONE` `"phone"`, `DANCE1..4` `"dance1".."dance4"`, `CARRY` `"carry"`, `DRINK_BEER` `"beer"`, `SMOKE_CIGGY` `"smoke"`, `DRINK_WINE` `"wine"`, `DRINK_SPRUNK` `"sprunk"`, `CUFFED` `"cuffed"`, `PISSING` `"urinate"`; `STOPUSECELLPHONE` is `"none"`. Entering, leaving or sitting in a vehicle is not a special action: read `player:state()` |
| `SetPlayerFightingStyle`, `GetPlayerFightingStyle` | `player:set_fighting_style(style)`, `player:fighting_style()` |
| `SetPlayerChatBubble` | `player:set_chat_bubble(text, time_ms, color, distance)`, `player:clear_chat_bubble()` |
| `ShowPlayerNameTagForPlayer(viewer, target, show)` | `target:set_nametag_visible_for(viewer, show)`: the method belongs to the player whose nametag it is |
| `SetPlayerMapIcon`, `RemovePlayerMapIcon` | `dlmp.create_blip({ x, y, z, icon, player = viewer })`, `dlmp.destroy_blip(blip)` |
| `PlayerPlaySound` | `player:play_sound(sound, x, y, z)`; only the ids of the [sound catalog](../catalog/sounds.md) |
| `PlayAudioStreamForPlayer`, `StopAudioStreamForPlayer` | `player:play_audio_stream(url, opts)`, `player:stop_audio_stream()`; the player allows each host first. An audio file the resource ships plays without that question: `player:play_audio_stream("music/theme.mp3")` |
| `Kick`, `Ban`, `BanEx` | `player:kick(reason)`, `player:ban(reason, seconds)` |
| `SendDeathMessage`, `SendDeathMessageToPlayer` | [`dlmp.add_kill_feed(target, { killer, victim, cause })`](../../resources/.types/dlmp.lua#dlmp.add_kill_feed) |
| `GameTextForPlayer`, `GameTextForPlayerf`, `GameTextForAll`, `GameTextForAllf`, `HideGameTextForPlayer`, `HideGameTextForAll`, `HasGameText`, `GetGameText` | `dlmp.show_announcement(target, spec)`, `dlmp.hide_announcement(target)`; `dlmp.root` as the target reaches everyone |
| `IsPlayerInDriveByMode` | `player:state()` is `"passenger"` and `player:armed()` holds a weapon |
| `GetPlayerLastShotVectors` | `player_weapon_fire` gives the shot |
| `StartRecordingPlayerData`, `StopRecordingPlayerData` | none |

### Keys

A `KEY_*` bit is a pad button whose meaning depends on where the player is. DarqlineMP names the game control instead,
as the player bound it, and reports it wherever the player is: a key bound to two controls (Space to jump and to the
handbrake by default) reports both names, so check `player:vehicle()` when the place matters.

| SA:MP key | On foot | In a vehicle |
|-----------|---------|--------------|
| `KEY_UP`, `KEY_DOWN`, `KEY_LEFT`, `KEY_RIGHT` | `"forward"`, `"backward"`, `"left"`, `"right"` | the same names: the on-foot movement keys, which drive with the default keys |
| `KEY_SPRINT` | `"sprint"` | accelerating: none; `"forward"` with the default keys |
| `KEY_JUMP` | `"jump"` | braking: none; `"backward"` with the default keys |
| `KEY_WALK` | `"walk"` | none |
| `KEY_FIRE` | `"fire"` | `"vehicle_fire"`; nitro is its own control, `"nitro"` |
| `KEY_HANDBRAKE` | `"aim"` | `"handbrake"` |
| `KEY_CROUCH` | `"crouch"` | `"horn"` |
| `KEY_SECONDARY_ATTACK` | `"enter_exit"` | `"enter_exit"` |
| `KEY_LOOK_BEHIND` | `"look_behind"` | `"look_behind"` |
| `KEY_LOOK_LEFT`, `KEY_LOOK_RIGHT` | none | `"look_left"`, `"look_right"` |
| `KEY_ACTION`, `KEY_SUBMISSION`, `KEY_YES`, `KEY_NO`, `KEY_CTRL_BACK`, `KEY_ANALOG_*` | a key of your own: [`dlmp.register_action`](../../resources/.types/dlmp.lua#dlmp.register_action) | the same |

A freeroam "nitro while the key is held" needs no key handler: `dlmp.set_vehicle_nitro_mode(vehicle, "hold")` makes a
vehicle's nitro burn while its driver holds the Nitro key, without running out, and the vehicle needs a nitro component
(1008, 1009 or 1010) as usual. `vehicle:nitro_burning()` tells whether the nitro burns.

## Camera and spectating

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `SetPlayerCameraPos`, `SetPlayerCameraLookAt`, `InterpolateCameraPos`, `InterpolateCameraLookAt` | `player:set_camera(x, y, z, look_x, look_y, look_z, transition_ms)` |
| `SetCameraBehindPlayer` | `player:reset_camera()` |
| `GetPlayerCameraFrontVector`, `GetPlayerCameraMode` | `player:camera_front()`, `player:camera_mode()` |
| `GetPlayerCameraPos`, `GetPlayerCameraAspectRatio`, `GetPlayerCameraZoom`, `GetPlayerZAim` | none: `player:camera_front()` gives the direction |
| `EnablePlayerCameraTarget`, `IsPlayerCameraTargetEnabled`, `GetPlayerCameraTargetPlayer`, `GetPlayerCameraTargetVehicle`, `GetPlayerCameraTargetObject`, `GetPlayerCameraTargetActor`, `GetPlayerCameraTargetPlayerObj` | `player:target()` for players |
| `AttachCameraToObject`, `AttachCameraToPlayerObject` | none: move the camera with `player:set_camera` |
| `TogglePlayerSpectating`, `PlayerSpectatePlayer`, `PlayerSpectateVehicle` | `player:spectate(target, opts)` with a player or a vehicle; `player:reset_camera()` ends it |
| `GetPlayerSpectateID`, `GetPlayerSpectateType` | `player:spectate_target()` |

## Weapons

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `GivePlayerWeapon` | `player:give_weapon(weapon, ammo, set_current)` |
| `RemovePlayerWeapon`, `ResetPlayerWeapons` | `player:take_weapon(weapon)`, `player:clear_weapons()` |
| `SetPlayerAmmo`, `GetPlayerAmmo` | `player:set_ammo(weapon, ammo, clip)`, `player:armed().total` |
| `SetPlayerArmedWeapon`, `GetPlayerWeapon` | `player:set_armed_weapon(weapon)`, `player:armed().weapon` |
| `GetPlayerWeaponData` | `player:weapon(weapon)` by weapon id rather than slot: `{ weapon, slot, clip, total }`; loop over the weapons the mode gave |
| `GetPlayerWeaponState` | `player:armed().clip` |
| `SetPlayerSkillLevel`, `GetPlayerSkillLevel` | `player:set_weapon_skill(skill, value)`, `player:skills()` |
| `AllowPlayerWeapons`, `ArePlayerWeaponsAllowed` | `dlmp.set_weapon_allowed(weapon, allowed)` for the server |

## Vehicles

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `CreateVehicle`, `AddStaticVehicle`, `AddStaticVehicleEx` | [`dlmp.create_vehicle(spec)`](../../resources/.types/dlmp.lua#dlmp.create_vehicle); a map's vehicles with `dlmp.load_map`. Coordinates carry over: `z` is the height of the bottom of the vehicle |
| `DestroyVehicle` | `dlmp.destroy_vehicle(vehicle)` |
| `SetVehicleToRespawn`, `SetVehicleRespawnDelay`, `GetVehicleRespawnDelay` | `dlmp.respawn_vehicle(vehicle)`; `respawn_delay` in `dlmp.create_vehicle` and in a map, `dlmp.set_vehicle_respawn_delay(vehicle, seconds)`, `vehicle:respawn_delay()`. 0 means never, where SA:MP uses -1; `vehicle:respawn_in()` tells the seconds left |
| `GetVehicleRespawnTick` | none: `vehicle_respawn` tells when a vehicle respawns |
| `SetVehicleSpawnInfo`, `GetVehicleSpawnInfo` | `dlmp.set_vehicle_respawn_point(vehicle, x, y, z, heading)`, `vehicle:respawn_point()`; the vehicle retains its colors, interior and world |
| `PutPlayerInVehicle`, `RemovePlayerFromVehicle` | `dlmp.put_player_in_vehicle(player, vehicle, seat)`, `dlmp.remove_player_from_vehicle(player)` |
| `GetPlayerVehicleID`, `GetPlayerVehicleSeat`, `IsPlayerInVehicle`, `IsPlayerInAnyVehicle` | `player:vehicle()`: the vehicle and the seat, nil on foot |
| `GetVehicleDriver`, `GetVehicleOccupant`, `IsVehicleOccupied`, `CountVehicleOccupants`, `GetVehicleLastDriver`, `HasVehicleBeenOccupied`, `GetVehicleOccupiedTick` | `vehicle:occupant(seat)`, `vehicle:occupant_count()`, `vehicle:last_driver()` |
| `SetVehiclePos`, `GetVehiclePos` | `dlmp.set_vehicle_position(vehicle, x, y, z)`, `vehicle:position()` |
| `GetVehicleDistanceFromPoint` | [`vehicle:distance_to(x, y, z)`](../../resources/.types/dlmp.lua#Vehicle:distance_to) |
| `SetVehicleZAngle`, `GetVehicleZAngle`, `GetVehicleRotation`, `GetVehicleRotationQuat`, `GetVehicleMatrix` | `dlmp.set_vehicle_rotation(vehicle, pitch, roll, heading)`, `vehicle:heading()`, `vehicle:rotation()` |
| `SetVehicleVelocity`, `GetVehicleVelocity`, `SetVehicleAngularVelocity` | `dlmp.set_vehicle_velocity`, `vehicle:velocity()`, `dlmp.set_vehicle_turn_velocity` |
| `SetVehicleHealth`, `GetVehicleHealth`, `RepairVehicle`, `IsVehicleDead` | `dlmp.set_vehicle_health`, `vehicle:health()`, `dlmp.repair_vehicle`, `vehicle:is_wrecked()` |
| `SetVehicleHealth` with a very large health for a vehicle that cannot be destroyed | [`dlmp.set_vehicle_damage_proof(vehicle, true)`](../../resources/.types/dlmp.lua#dlmp.set_vehicle_damage_proof) or `damage_proof = true` in `dlmp.create_vehicle`: this prevents health loss, visible damage, tire blowouts, fire and explosions. Raising health alone cannot prevent these effects. |
| `GetVehicleDamageStatus`, `UpdateVehicleDamageStatus` | `vehicle:damage_status()`, `dlmp.set_vehicle_damage_status(vehicle, status)` |
| `ChangeVehicleColor`, `GetVehicleColor`, `GetRandomCarColPair`, `CarColIndexToColour` | `dlmp.set_vehicle_colors(vehicle, color1, color2)`, `vehicle:colors()`; [vehicle catalog](../catalog/vehicles.md) |
| `ChangeVehiclePaintjob`, `GetVehiclePaintjob` | `dlmp.set_vehicle_paintjob(vehicle, paintjob)`, `vehicle:paintjob()`; `dlmp.vehicle_paintjobs(model)` |
| `AddVehicleComponent`, `RemoveVehicleComponent`, `GetVehicleComponentInSlot`, `GetVehicleComponentType`, `VehicleCanHaveComponent` | `dlmp.add_vehicle_component`, `dlmp.remove_vehicle_component`, `vehicle:components()`, `dlmp.vehicle_component_slot(component)`, `dlmp.vehicle_compatible_components(model)` |
| `SetVehicleNumberPlate`, `GetVehicleNumberPlate` | `dlmp.set_vehicle_plate(vehicle, text)`, `vehicle:plate()` |
| `SetVehicleParamsEx`, `GetVehicleParamsEx`, `ManualVehicleEngineAndLights` | `dlmp.set_vehicle_engine`, `_lights`, `_alarm`, `_locked`, one call per setting; `vehicle:engine()`, `lights()`, `alarm()`, `is_locked()` |
| `SetVehicleParamsForPlayer` | `dlmp.set_vehicle_objective(vehicle, player, on)` and `dlmp.set_vehicle_locked_for(vehicle, player, locked)` |
| `SetVehicleParamsCarDoors`, `GetVehicleParamsCarDoors` | `dlmp.set_vehicle_door(vehicle, door, open)`, `vehicle:door(door)` |
| `SetVehicleParamsCarWindows`, `GetVehicleParamsCarWindows` | none yet: opening side windows is [planned](features.md#vehicles) |
| `SetVehicleParamsSirenState`, `GetVehicleParamsSirenState`, `GetVehicleSirenState`, `GetPlayerSirenState`, `ToggleVehicleSirenEnabled`, `IsVehicleSirenEnabled` | `dlmp.set_vehicle_siren(vehicle, on)`, `vehicle:siren()`, `dlmp.set_vehicle_has_siren(vehicle, has)`, `vehicle:has_siren()` |
| `AttachTrailerToVehicle`, `DetachTrailerFromVehicle`, `IsTrailerAttachedToVehicle`, `GetVehicleTrailer`, `GetVehicleCab` | `dlmp.attach_trailer(trailer, tractor)`, `dlmp.detach_trailer(trailer)`, `vehicle:trailer()`, `vehicle:tractor()` |
| `GetVehicleTrainSpeed`, `GetPlayerTrainSpeed` | `vehicle:train_speed()`; `dlmp.set_train_speed(train, kmh)` |
| `GetVehicleTower` | `vehicle:lifter()` |
| `GetVehicleHydraReactorAngle`, `GetPlayerHydraReactorAngle`, `GetVehicleLandingGearState`, `GetPlayerLandingGearState` | `vehicle:moving_part()` (the Hydra's nozzles, 0 pointing back ..= 1 pointing down), `vehicle:is_landing_gear_down()`; the gamemode can also move both: `dlmp.set_vehicle_moving_part(vehicle, position)`, `dlmp.set_vehicle_landing_gear_down(vehicle, down)` |
| `LinkVehicleToInterior`, `GetVehicleInterior`, `SetVehicleVirtualWorld`, `GetVehicleVirtualWorld` | the `interior` and `virtual_world` of `dlmp.create_vehicle`; set when the vehicle is created |
| `GetVehicleModel`, `GetVehicleSeats`, `GetVehicleMaxPassengers`, `GetVehicleModelCount`, `GetVehicleModelsUsed` | `vehicle:model()`; `dlmp.vehicle_model_info(model).seats` counts the driver's seat too |
| `GetVehicleModelInfo` | `dlmp.vehicle_model_info(model)` gives the name, type and seats; none for the sizes and seat positions |
| `IsVehicleStreamedIn` | none: the server streams vehicles |
| `EnableVehicleFriendlyFire` | `team:set_friendly_fire(on)` |
| `IsPlayerInModShop` | `player:mod_shop() ~= nil` |

## Objects

`CreatePlayerObject` and the other `...PlayerObject...` natives are the same calls with `player` in the spec: the object
is shown to that player alone.

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `CreateObject`, `CreatePlayerObject` | [`dlmp.create_object(spec)`](../../resources/.types/dlmp.lua#dlmp.create_object); a mapping becomes a map with [`import-map`](map-import.md) |
| `DestroyObject`, `DestroyPlayerObject` | `dlmp.destroy_object(object)` |
| `SetObjectPos`, `GetObjectPos`, `SetPlayerObjectPos`, `GetPlayerObjectPos` | `object:set_position(x, y, z)`, `object:position()` |
| `SetObjectRot`, `GetObjectRot`, `SetPlayerObjectRot`, `GetPlayerObjectRot` | `object:set_rotation(rx, ry, rz)`, `object:rotation()` |
| `GetObjectModel`, `GetPlayerObjectModel` | `object:model()` |
| `MoveObject`, `MovePlayerObject`, `StopObject`, `StopPlayerObject`, `IsObjectMoving`, `IsPlayerObjectMoving` | `object:move(x, y, z, duration_ms, rx, ry, rz)`, `object:stop()`, `object:is_moving()`: a duration instead of a speed |
| `GetObjectMoveSpeed`, `GetObjectMovingTargetPos`, `GetObjectMovingTargetRot`, `GetPlayerObjectMoveSpeed`, `GetPlayerObjectMovingTargetPos`, `GetPlayerObjectMovingTargetRot` | `object:movement()`: the target position and rotation and the speed in m/s, or nil while the object stands |
| `AttachObjectToObject`, `AttachObjectToVehicle`, `AttachObjectToPlayer`, `AttachPlayerObjectToObject`, `AttachPlayerObjectToVehicle`, `AttachPlayerObjectToPlayer` | `object:attach(parent, x, y, z, rx, ry, rz)`; `object:attach_in_place(parent)` keeps where it stands; `object:detach()` |
| `GetObjectAttachedData`, `GetObjectAttachedOffset`, `GetPlayerObjectAttachedData`, `GetPlayerObjectAttachedOffset`, `GetObjectTarget`, `GetPlayerObjectTarget` | `object:attachment()`: the parent, the bone, and the offset and rotation, or nil for a free object |
| `SetPlayerAttachedObject`, `RemovePlayerAttachedObject`, `IsPlayerAttachedObjectSlotUsed`, `GetPlayerAttachedObject` | `object:attach_bone(player, bone, x, y, z, rx, ry, rz)` on a separate object. Remove it with `dlmp.destroy_object(object)`. No slot numbers are required. |
| `SetObjectMaterial`, `SetPlayerObjectMaterial`, `GetObjectMaterial`, `GetPlayerObjectMaterial`, `IsObjectMaterialSlotUsed`, `IsPlayerObjectMaterialSlotUsed` | `object:set_material(slot, look)`, `object:material(slot)`: a color and the material of a slot of another model, not a texture by name |
| `SetObjectMaterialText`, `SetPlayerObjectMaterialText`, `GetObjectMaterialText`, `GetPlayerObjectMaterialText` | none: a 3D text label at the object (`dlmp.create_label`) |
| `GetObjectDrawDistance`, `GetPlayerObjectDrawDistance` | the `stream_distance` of the spec |
| `SetObjectNoCameraCol`, `SetPlayerObjectNoCameraCol`, `IsObjectNoCameraCol`, `IsPlayerObjectNoCameraCol`, `SetObjectsDefaultCameraCol`, `SetObjectsDefaultCameraCollision` | none |
| `GetObjectSyncRotation`, `GetPlayerObjectSyncRotation`, `GetObjectType` | none |
| `EditObject`, `EditPlayerObject`, `BeginObjectEditing`, `BeginPlayerObjectEditing`, `EditAttachedObject`, `SelectObject`, `BeginObjectSelecting`, `CancelEdit`, `EndObjectEditing`, `IsPlayerEditingObject`, `IsPlayerEditingAttachedObject` | an edit session: [`dlmp.begin_edit`](../../resources/.types/dlmp.lua#dlmp.begin_edit), `dlmp.end_edit`; or the `map_editor` Studio |
| `CreateObject` of a particle model (18xxx), `AttachObjectToPlayer` of one | `dlmp.create_effect(spec)` with a preset name and `attach_to`; `dlmp.destroy_effect(effect)` |

## Pickups, labels, checkpoints, zones and actors

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `CreatePickup`, `AddStaticPickup`, `CreatePlayerPickup` | `dlmp.create_pickup(spec)`: `behavior = "collectible"` with `respawn_ms`, or `"static"`, and `player` for one viewer; the game mode gives its effect in `pickup_interact` |
| `DestroyPickup`, `DestroyPlayerPickup` | `dlmp.destroy_pickup(pickup)`; `dlmp.collect_pickup(pickup)` takes a collectible |
| `SetPickupPos`, `GetPickupPos`, `SetPlayerPickupPos`, `GetPlayerPickupPos` | `pickup:set_position(x, y, z)`, `pickup:position()` |
| `SetPickupModel`, `GetPickupModel`, `SetPickupType`, `GetPickupType`, `SetPickupVirtualWorld`, `GetPickupVirtualWorld`, `SetPlayerPickupModel`, `GetPlayerPickupModel`, `SetPlayerPickupType`, `GetPlayerPickupType`, `SetPlayerPickupVirtualWorld`, `GetPlayerPickupVirtualWorld` | Set when the pickup is created. If you need to read them later, store the values in your resource. |
| `ShowPickupForPlayer`, `HidePickupForPlayer`, `IsPickupHiddenForPlayer` | `pickup:show(player)`, `pickup:hide(player)`, `pickup:is_shown_to(player)`: `IsPickupHiddenForPlayer` is true where `is_shown_to` returns `false`; a hidden pickup cannot be picked up |
| `IsPickupStreamedIn`, `IsPlayerPickupStreamedIn` | none: the server streams pickups |
| `Create3DTextLabel`, `CreatePlayer3DTextLabel` | `dlmp.create_label(spec)`, with `player` for one viewer |
| `Delete3DTextLabel`, `DeletePlayer3DTextLabel` | `dlmp.destroy_label(label)` |
| `Update3DTextLabelText`, `UpdatePlayer3DTextLabelText`, `Get3DTextLabelText`, `Get3DTextLabelColor`, `GetPlayer3DTextLabelText`, `GetPlayer3DTextLabelColor` | `label:set_text(text)`, `label:set_color(color)`, `label:text()`, `label:color()` |
| `Attach3DTextLabelToPlayer`, `Attach3DTextLabelToVehicle`, `Get3DTextLabelAttachedData`, `GetPlayer3DTextLabelAttached`, `GetPlayer3DTextLabelAttachedData` | the `attach_player` or `attach_vehicle` of the spec; `label:attached_to()` reads it |
| `Get3DTextLabelPos`, `GetPlayer3DTextLabelPos` | `label:position()`: the offset from the entity for an attached label |
| `Set3DTextLabelDrawDistance`, `Get3DTextLabelDrawDistance`, `SetPlayer3DTextLabelDrawDistance`, `SetPlayer3DTextLabelDrawDist`, `GetPlayer3DTextLabelDrawDistance`, `GetPlayer3DTextLabelDrawDist` | the `draw_distance` of the spec |
| `Set3DTextLabelVirtualWorld`, `Get3DTextLabelVirtualWorld`, `GetPlayer3DTextLabelVirtualWorld`, `GetPlayer3DTextLabelVirtualW` | the `virtual_world` of the spec |
| `Set3DTextLabelLOS`, `Get3DTextLabelLOS`, `SetPlayer3DTextLabelLOS`, `GetPlayer3DTextLabelLOS`, `Is3DTextLabelStreamedIn` | none |
| `SetPlayerCheckpoint`, `SetPlayerRaceCheckpoint` | `dlmp.create_checkpoint({ player, x, y, z, kind, next_x, ... })` |
| `DisablePlayerCheckpoint`, `DisablePlayerRaceCheckpoint` | `dlmp.destroy_checkpoint(checkpoint)` |
| `IsPlayerInCheckpoint`, `IsPlayerInRaceCheckpoint`, `IsPlayerCheckpointActive`, `IsPlayerRaceCheckpointActive`, `GetPlayerCheckpoint`, `GetPlayerRaceCheckpoint` | `checkpoint:is_inside()`, `checkpoint:player()`; a player may hold several checkpoints |
| `GangZoneCreate`, `CreatePlayerGangZone` | `dlmp.create_gang_zone(spec)` |
| `GangZoneDestroy`, `PlayerGangZoneDestroy` | `dlmp.destroy_gang_zone(zone)` |
| `GangZoneShowForAll`, `GangZoneShowForPlayer`, `GangZoneHideForAll`, `GangZoneHideForPlayer`, `PlayerGangZoneShow`, `PlayerGangZoneHide`, `IsGangZoneVisibleForPlayer`, `IsPlayerGangZoneVisible` | `zone:show(player)`, `zone:hide(player)`, `zone:is_shown_to(player)`; the spec's `visible` for everyone |
| `GangZoneFlashForAll`, `GangZoneFlashForPlayer`, `GangZoneStopFlashForAll`, `GangZoneStopFlashForPlayer`, `PlayerGangZoneFlash`, `PlayerGangZoneStopFlash`, `IsGangZoneFlashingForPlayer`, `IsPlayerGangZoneFlashing` | `zone:flash(color)`, `zone:stop_flash()`; `zone:flash_color()` returns `nil` when the zone is not flashing |
| `GangZoneGetColorForPlayer`, `GangZoneGetColourForPlayer`, `GangZoneGetFlashColorForPlayer`, `GangZoneGetFlashColourForPlayer`, `PlayerGangZoneGetColor`, `PlayerGangZoneGetColour`, `PlayerGangZoneGetFlashColor`, `PlayerGangZoneGetFlashColour` | `zone:color()` and `zone:flash_color()`: one color for every player, set with `zone:set_color(color, alpha)` and `zone:flash(color)` |
| `GangZoneGetPos`, `PlayerGangZoneGetPos` | `zone:area()`; `zone:set_area(min_x, min_y, max_x, max_y)` sets it |
| `IsPlayerInGangZone`, `IsPlayerInPlayerGangZone`, `UseGangZoneCheck`, `UsePlayerGangZoneCheck` | a box colshape over the zone: `dlmp.create_colshape`, `colshape:players()`, `colshape_enter` |
| `CreateActor`, `DestroyActor` | `dlmp.create_actor(spec)`, `dlmp.destroy_actor(actor)` |
| `SetActorPos`, `GetActorPos`, `SetActorFacingAngle`, `GetActorFacingAngle` | `actor:set_position(x, y, z)`, `actor:position()`, `actor:set_heading(degrees)`, `actor:heading()` |
| `SetActorSkin`, `GetActorSkin` | `actor:set_model(model, variant)`, `actor:model()` |
| `ApplyActorAnimation`, `ClearActorAnimations`, `GetActorAnimation` | `actor:apply_animation(args)`, `actor:clear_animations()`, `actor:animation()` |
| `SetActorVirtualWorld`, `GetActorVirtualWorld`, `GetActorSpawnInfo` | the `virtual_world` of the spec |
| `SetActorHealth`, `GetActorHealth`, `SetActorInvulnerable`, `IsActorInvulnerable` | `actor:set_health(value)`, `actor:health()`, `actor:set_vulnerable(not invulnerable)`, `not actor:is_vulnerable()`; a dead actor lies until `actor:respawn()` |
| `IsActorStreamedIn` | none: the server streams actors |

Beyond SA:MP, an actor holds a weapon (`actor:set_weapon`), aims it (`actor:aim_at`), fires it at its target
(`actor:set_firing`), has armor (`actor:set_armor`) and sits in a vehicle (`actor:put_in_vehicle`).

## Dialogs, menus and classes

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `ShowPlayerDialog` | [`dlmp.show_dialog(player, spec, callback)`](../../resources/.types/dlmp.lua#dlmp.show_dialog): `message`, `list`, `input`, `table` and forms of several fields; the callback replaces `OnDialogResponse` and the dialog id |
| `HidePlayerDialog`, `GetPlayerDialog`, `GetPlayerDialogID`, `GetPlayerDialogData` | `dlmp.hide_dialog(player)`; `dlmp.update_dialog(player, spec)` changes the open one |
| `CreateMenu`, `AddMenuItem`, `SetMenuColumnHeader`, `ShowMenuForPlayer` | `dlmp.show_menu(player, spec, callbacks)`: a menu spec with items, values and submenus |
| `HideMenuForPlayer`, `DestroyMenu` | `dlmp.hide_menu(player)` |
| `DisableMenu`, `DisableMenuRow`, `IsMenuDisabled`, `IsMenuRowDisabled` | `disabled = true` on an item |
| `GetPlayerMenu`, `GetMenuItem`, `GetMenuItems`, `GetMenuColumns`, `GetMenuColumnHeader`, `GetMenuColumnWidth`, `GetMenuPos` | none: keep the spec you showed |
| `AddPlayerClass`, `AddPlayerClassEx`, `EditPlayerClass`, `GetAvailableClasses`, `GetPlayerClass`, `ForceClassSelection` | none: offer skins in a menu or a dialog and spawn the player with `player:spawn({ skin, ... })` |

## Text draws

There is no drawing API. Pick the replacement by what the text draw does on the screen:

| What the text draw shows | DarqlineMP |
|---|---|
| A big centered message (`GameText`-like) | `dlmp.show_announcement(target, { title, subtitle, duration_ms })` |
| A value that stays: score, money of a mode, round, team | `dlmp.set_status_line(target, slot, { label, text })`, up to 8 lines |
| A time limit | `dlmp.show_countdown(target, { duration_ms, label })` |
| A progress bar (loading, capturing) | `dlmp.show_progress(target, spec)` |
| A short notice | `dlmp.add_notification(target, spec)` |
| A meter (fuel, hunger) | `dlmp.set_gauge(target, slot, spec)` |
| A speedometer | `dlmp.set_speedometer(target, spec)` |
| A kill list | `dlmp.add_kill_feed(target, entry)` |
| A prompt for a key | `dlmp.register_action` and `dlmp.show_action_prompt(player, action, text)` |
| A clickable menu or a selection screen | `dlmp.show_menu`, `dlmp.show_dialog` |
| A logo, a login screen, a custom panel | a [view](../guides/views.md): an HTML page of the resource |
| A 3D preview of a skin, vehicle or object | a view with the resource's own `.glb` models; previews of the game's models are not available yet |

This covers every native that starts with `TextDraw` or `PlayerTextDraw`, and `CreatePlayerTextDraw`,
`IsTextDrawVisibleForPlayer`, `IsPlayerTextDrawVisible`, `SelectTextDraw` and `CancelSelectTextDraw`.
The HUD widgets take the theme of the server ([Dialogs and the HUD](../guides/dialogs-and-hud.md)).

## Variables, data and models

| SA:MP / open.mp | DarqlineMP |
|---|---|
| `SetPVarInt`, `SetPVarFloat`, `SetPVarString`, `GetPVarInt`, `GetPVarFloat`, `GetPVarString`, `DeletePVar`, `GetPVarType`, `GetPVarsUpperIndex`, `GetPVarNameAtIndex` | A Lua table keyed by `player:id()` in the resource that owns the value; other resources read it through an export: [Data on players and entities](../scripting/resources.md#data-on-players-and-entities) |
| `SetSVarInt`, `SetSVarFloat`, `SetSVarString`, `GetSVarInt`, `GetSVarFloat`, `GetSVarString`, `DeleteSVar`, `GetSVarType`, `GetSVarsUpperIndex`, `GetSVarNameAtIndex` | Store server variables in a Lua table within the resource. |
| `fopen`, `fread`, `fblockread`, `fgetchar`, `fseek`, `flength`, `fexist`, `fclose` | [`dlmp.read_file`](../../resources/.types/dlmp.lua#dlmp.read_file)`(path)` reads an entire file as a string. Place files in the resource directory instead of `scriptfiles/`. The call returns `nil, err` if the file is missing, exceeds 4 MiB or lies outside the directory ([Data files](../scripting/resources.md#data-files)); split lines with `string.gmatch` or decode JSON with `dlmp.json.decode` |
| `fwrite`, `fblockwrite`, `fputchar`, `fremove`, `ftemp`, `fmatch` | none: a resource writes no files; keep data in [`dlmp.db`](../guides/storage.md) |
| `db_open`, `db_query`, `db_close`, the other `db_*` natives and `DB_*` natives | [`dlmp.db`](../guides/storage.md): each resource has its own database with a schema and migrations; `dlmp.db.query(sql, params, callback)` |
| `AddSimpleModel`, `AddSimpleModelTimed`, `AddCharModel`, `IsValidCustomModel`, `GetCustomModelPath`, `FindModelFileNameFromCRC`, `FindTextureFileNameFromCRC`, `RedirectDownload` | object, vehicle and ped models of a resource from glTF files ([Models](../scripting/resources.md#models), [`dlmp.get_model`](../../resources/.types/dlmp.lua#dlmp.get_model)); `AddSimpleModelTimed`'s hours are the model's `hours`; the DFF and TXD files become such models with [`import-model`](model-import.md) |
| `NPC_...` natives of the open.mp NPC component | none yet: NPCs that move are [planned](features.md#world); [actors](#pickups-labels-checkpoints-zones-and-actors) stand and play animations |

## Plugins

| Plugin | DarqlineMP |
|---|---|
| MySQL, SQLite | `dlmp.db`, the resource's own storage in SQLite, PostgreSQL, MySQL or MariaDB: [Storing data](../guides/storage.md) |
| bcrypt, whirlpool | `dlmp.hash_password`, `dlmp.verify_password` for new passwords; [`dlmp.verify_legacy_password`](../../resources/.types/dlmp.lua#dlmp.verify_legacy_password) checks the hashes they stored, so accounts move without a password reset: [Move accounts from another server](../guides/storage.md#move-accounts-from-another-server) |
| sscanf | Command arguments arrive split; `tonumber` and `string.match` for the rest. For the `u` specifier, [`dlmp.find_player(text)`](../../resources/.types/dlmp.lua#dlmp.find_player) accepts a player ID, an exact name or a unique partial name |
| Commands (zcmd, Pawn.CMD, y_commands) | `dlmp.add_command_handler` |
| Dialogs (easyDialog, y_dialog) | `dlmp.show_dialog` with a callback |
| Streamer | Built in: the server streams objects, pickups, labels, map icons, checkpoints and areas; use the standard creation functions for `CreateDynamicObject` and similar calls. For `CreateDynamicArea`, create a [colshape](../../resources/.types/dlmp.lua#dlmp.create_colshape) |
| Timers (y_timers, timerfix) | `dlmp.set_timer`; `timer:pause()`, `timer:resume()` and `timer:reset()` |
| PawnPlus tasks (`wait_ms`) | [`dlmp.sleep(ms)`](../../resources/.types/dlmp.lua#dlmp.sleep) inside a [`dlmp.async`](../../resources/.types/dlmp.lua#dlmp.async) task |
| Iterators (foreach, y_iterate) | `ipairs(dlmp.players())`, `ipairs(dlmp.vehicles())` |
| Requests (requests, pawn-requests) | `dlmp.http.request`, with `dlmp.async` and `request_await` |
| ColAndreas, MapAndreas | none: the server has no collision of the world yet |
| FCNPC, RNPC | none yet: NPCs that move are [planned](features.md#world) |
| Audio plugins | `player:play_audio_stream(url, opts)` |
| Discord connectors | `dlmp.http.request` to the Discord API |
| Pawn.RakNet, anti-cheats | none: the server owns the state and checks what clients send |
| Mapping (Texture Studio, MTA converters) | [`import-map`](map-import.md) and the `map_editor` Studio |
| Model converters (DFF, TXD and COL to other formats) | [`import-model`](model-import.md) |
