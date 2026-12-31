# From MTA

This page maps every server-side function and event of MTA: San Andreas to DarqlineMP. MTA and DarqlineMP both run Lua
resources with a manifest, events and exports, so server-side resources port with few structural changes. Read
[Moving a game mode](README.md) first for what works differently.

- **No client scripts.** Client-side Lua, its GUI, DX drawing and `triggerClientEvent` have no equivalent. Use the
  built-in dialogs, menus and HUD widgets, or a [view](../guides/views.md): an HTML page of your resource that exchanges
  actions and data with your server code. This page lists every client-side `engine` function in
  [Models and textures](#models-and-textures), and other client-side functions only where the server has a
  counterpart.
- **Elements are typed handles.** Instead of one `setElementPosition(element, ...)` for every element type, each type
  has its own calls: `player:teleport`, `dlmp.set_vehicle_position`, `object:set_position`. There is no element tree and
  no element data.
- **`cancelEvent()` becomes a return value.** A handler cancels a cancelable event by returning `false`.
- **Manifest.** `meta.xml` becomes [`resource.toml`](../scripting/resources.md#manifest); `<script type="server">` is
  `[server] scripts`, `<export>` is `[server] exports`, `<include>` is `[server] dependencies`.
- **Roles in place of the ACL, and no built-in accounts.** The bundled `accounts` resource gives each launcher
  installation a stable account, and a game mode keeps its profiles in its database. Rights come from
  [roles](../server/roles.md) that `server.toml` defines and the console hands out to accounts: a role is a set of
  rights such as `"map_editor:sessions"`, roles include each other, and an account holds one role with a rank and any
  number without. Resources ask `player:has_right`; there are no ACL objects, groups or resource rights to manage.

"None" means DarqlineMP has no such call; the note says what to do instead, and [Feature status](features.md) says
whether it is planned. If a tool or an AI assistant ports the mode, review the result like your own code. If an entry
says "none", adapt the part of your game mode that uses that function or event.

## Events

| MTA | DarqlineMP |
|---|---|
| `onResourceStart`, `onResourceStop` | `resource_start`, `resource_stop` with `dlmp.resource_root` as the source |
| `onResourcePreStart`, `onResourceLoadStateChange`, `onResourceStateChange`, `onPlayerResourceStart` | none |
| `onPlayerConnect` | `player_connecting(name, ip)`. Return `false, reason` to reject the connection and show the reason to the player. |
| `onPlayerJoin`, `onPlayerQuit` | `player_connect`, `player_disconnect` |
| `onPlayerSpawn`, `onPlayerWasted`, `onPedWasted` | `player_spawn`, `player_death`; for an actor, `actor_death` |
| `onPlayerDamage`, `onPedDamage` | `player_damage`; for an actor, `actor_damage` |
| `onPlayerChat`, `onChatMessage` | `player_chat`; return `false` to stop the broadcast |
| `onPlayerPrivateMessage` | none: add a `/pm` command |
| `onPlayerCommand` | handlers of [`dlmp.add_command_handler`](../../resources/.types/dlmp.lua#dlmp.add_command_handler) |
| `onConsole` | [`dlmp.add_console_command`](../../resources/.types/dlmp.lua#dlmp.add_console_command) |
| `onVehicleStartEnter`, `onVehicleEnter`, `onVehicleExit`, `onPlayerVehicleEnter`, `onPlayerVehicleExit`, `onPedVehicleEnter`, `onPedVehicleExit` | `vehicle_start_enter` (return `false` to keep the player out), `player_enter_vehicle`, `player_exit_vehicle` |
| `onVehicleStartExit` | none: `player_exit_vehicle` follows the exit |
| `onVehicleExplode`, `onVehicleRespawn` | `vehicle_death`, `vehicle_respawn` |
| `onVehicleDamage` | `vehicle_damage` |
| `onTrailerAttach`, `onTrailerDetach` | `trailer_attach`, `trailer_detach` |
| `onPickupHit`, `onPickupUse`, `onPlayerPickupHit`, `onPlayerPickupUse` | `pickup_interact` |
| `onPickupLeave`, `onPlayerPickupLeave`, `onPickupSpawn` | none |
| `onColShapeHit`, `onColShapeLeave`, `onElementColShapeHit`, `onElementColShapeLeave` | `colshape_enter`, `colshape_leave` |
| `onMarkerHit`, `onMarkerLeave`, `onPlayerMarkerHit`, `onPlayerMarkerLeave` | `world_marker_enter`, `world_marker_leave` (players only); `checkpoint_enter`, `checkpoint_leave` for a checkpoint |
| `onPlayerWeaponFire`, `onWeaponFire` | `player_weapon_fire` |
| `onPlayerWeaponSwitch`, `onPedWeaponSwitch` | `player_weapon_switch` |
| `onPlayerWeaponReload`, `onPedWeaponReload` | `player_weapon_reload` |
| `onPlayerStealthKill` | `player_stealth_kill`; return `false` to stop the kill before either player plays it |
| `onPlayerDetonateSatchels` | `player_detonate_satchels` |
| `onPlayerProjectileCreation` | `player_projectile_create` |
| `onExplosion` | none: explosions of the game are part of the damage the server confirms |
| `onPlayerTarget` | none: `player:target()` reads the target |
| `onPlayerVoiceStart`, `onPlayerVoiceStop` | `player_voice` |
| `onPlayerTeleport` | none: the server moves players itself |
| `onElementInteriorChange` | `player_interior_change` |
| `onElementDimensionChange` | none: `player:set_virtual_world` is the only way a world changes |
| `onElementStartSync`, `onElementStopSync` | `vehicle_syncer` for vehicles |
| `onElementDestroy` | none: `dlmp.destroy_...` is the resource's own call; a stopped resource takes its elements |
| `onElementDataChange` | an event that the resource owning the value declares and raises when it changes the value: [Data on players and entities](../scripting/resources.md#data-on-players-and-entities) |
| `onElementModelChange` | none |
| `onElementAttach`, `onElementDetach` | none |
| `onElementClicked`, `onPlayerClick` | none: there is no cursor in the world; use `player_waypoint`, a menu or a view |
| `onPlayerContact` | none |
| `onPlayerChangeNick` | none: names change only by `player:set_name` |
| `onPlayerTeamChange` | none: teams change only by `player:set_team` |
| `onPlayerMute`, `onPlayerUnmute` | none: `player:set_voice_muted` mutes voice; chat muting is the game mode's in `player_chat` |
| `onPlayerLogin`, `onPlayerLogout`, `onAccountCreate`, `onAccountDataChange`, `onAccountNameChange`, `onAccountRemove` | `player_auth` and the exports of the bundled `accounts` resource |
| `onBan`, `onUnban`, `onPlayerBan` | none: bans are the resource's own calls |
| `onPlayerACInfo`, `onPlayerModInfo`, `onPlayerChangesProtectedData`, `onPlayerChangesWorldSpecialProperty`, `onPlayerTriggerInvalidEvent`, `onPlayerTriggerEventThreshold` | `player_suspicion`: the server reports what it refused |
| `onPlayerNetworkStatus` | `player_pause` while the client is not sending |
| `onPlayerScreenShot` | none: a server cannot take a player's screenshot ([Feature status](features.md#scripting-and-the-server)) |
| `onDebugMessage`, `onShutdown` | none; `resource_stop` runs on shutdown |
| `onSettingChange` | none: a setting changes only at the resource's next start, `resource reload` included ([Settings](../scripting/resources.md#settings)) |

## Resources, events, commands and timers

| MTA | DarqlineMP |
|---|---|
| `addEventHandler(name, root, fn)`, `removeEventHandler` | [`dlmp.add_event_handler(name, dlmp.root, fn)`](../../resources/.types/dlmp.lua#dlmp.add_event_handler), `dlmp.remove_event_handler` |
| `addEvent`, `triggerEvent` | `[server] events` in `resource.toml` and [`dlmp.trigger_event(name, ...)`](../../resources/.types/dlmp.lua#dlmp.trigger_event); other resources handle `"<resource>:<name>"` along a declared dependency, and arguments cross as plain data ([Events between resources](../scripting/events.md#events-between-resources)) |
| `triggerClientEvent`, `triggerLatentClientEvent`, `cancelLatentEvent`, `getLatentEventHandles`, `getLatentEventStatus` | none: talk to a [view](../guides/views.md) with `view:send` and its actions |
| `cancelEvent`, `wasEventCancelled`, `getCancelReason` | return `false` from the handler of an [event that can be refused](../scripting/events.md#refusable-events) |
| `getEventHandlers`, `isElementCallPropagationEnabled`, `setElementCallPropagationEnabled` | none; `opts.propagate` of `dlmp.add_event_handler` |
| `addCommandHandler`, `removeCommandHandler` | `dlmp.add_command_handler` and `dlmp.remove_command_handler` for players, `dlmp.add_console_command` for the console |
| `executeCommandHandler`, `getCommandHandlers` | call the handler function directly |
| `setTimer(fn, ms, times, ...)` | [`dlmp.set_timer(ms, times, fn, ...)`](../../resources/.types/dlmp.lua#dlmp.set_timer): `times` 0 runs until cancelled |
| `killTimer`, `isTimer`, `getTimerDetails` | `timer:cancel()`, `timer:is_active()`, `timer:remaining_ms()` |
| `resetTimer`, `setTimerPaused`, `isTimerPaused` | `timer:reset()`, `timer:pause()` and `timer:resume()`, `timer:is_paused()` |
| `getTimers` | none: keep your own list |
| `coroutine` with a timer that resumes it | [`dlmp.async`](../../resources/.types/dlmp.lua#dlmp.async) for the task and [`dlmp.sleep(ms)`](../../resources/.types/dlmp.lua#dlmp.sleep) to wait inside it; the sandbox has no `coroutine` |
| `exports.name:fn(...)`, `call` | `dlmp.import("name").fn(...)`, with `name` in `[server] dependencies`, or `name` a running resource that depends on the caller |
| `getThisResource`, `getResourceRootElement`, `getRootElement`, `getResourceDynamicElementRoot`, `getResourceMapRootElement` | `dlmp.resource_root`, `dlmp.root` |
| `getResourceName`, `getResourceFromName`, `getResources`, `getResourceState`, `getResourceInfo`, `setResourceInfo`, `getResourceExportedFunctions`, `getResourceLastStartTime`, `getResourceLoadTime`, `getResourceLoadFailureReason`, `getResourceOrganizationalPath`, `getResourceACLRequests`, `isResourceArchived`, `isResourceProtected` | none: resources do not inspect each other |
| `startResource`, `stopResource`, `restartResource`, `refreshResources` | the operator's `resource start`, `stop` and `reload` on the [console](../server/README.md#console) |
| `createResource`, `copyResource`, `renameResource`, `deleteResource`, `removeResourceFile` | none |
| `get` of a setting from `<settings>` in `meta.xml` | [`dlmp.setting(name)`](../../resources/.types/dlmp.lua#dlmp.setting): the resource declares each setting with its type, default and range under `[settings]` in `resource.toml`, and the operator sets its value in `server.toml` ([Settings](../scripting/resources.md#settings)) |
| `set`, `setResourceDefaultSetting`, `removeResourceDefaultSetting` | none: the defaults are in `resource.toml`, the operator's values in `server.toml`, and a resource only reads them; keep a value that changes while the resource runs in its own state or database |
| `getResourceConfig`, `addResourceConfig` | none: keep settings in `[settings]` and data in the resource's database |
| `addResourceMap`, `loadMapData`, `saveMapData`, `getMapName`, `setMapName`, `resetMapInfo` | [`dlmp.load_map`](../../resources/.types/dlmp.lua#dlmp.load_map), `dlmp.read_map`, `dlmp.save_map`, `dlmp.list_maps`; a `.map` file becomes a map with [`import-map`](map-import.md) |
| `load`, `loadstring` | none: the [sandbox](../scripting/errors-and-sandbox.md) runs the resource's own files |
| `addDebugHook`, `removeDebugHook`, `getPerformanceStats`, `getNetworkStats`, `getNetworkUsageData`, `getLoadedModules`, `getModuleInfo`, `getDevelopmentMode`, `setDevelopmentMode` | the console's `perf` command, which also gives the Lua time of each resource and the slowest calls |
| `setGameType`, `getGameType` | `dlmp.set_mode_text`, `dlmp.mode_text` |
| `getRuleValue`, `setRuleValue`, `removeRuleValue` | a fixed set instead of free rules: `dlmp.set_map_text` and `dlmp.map_text` for the map; `language`, `website` and `discord` in [`server.toml`](../server/configuration.md); the launcher shows them in the server's panel |
| `getServerName`, `getMaxPlayers` | [`dlmp.server_name()`](../../resources/.types/dlmp.lua#dlmp.server_name), [`dlmp.max_players()`](../../resources/.types/dlmp.lua#dlmp.max_players): `name` and `max_players` of `server.toml` |
| `getServerPort`, `getServerHttpPort`, `getServerIpFromMasterServer`, `getServerConfigSetting`, `getVersion`, `setMaxPlayers` | none: these are the operator's settings in `server.toml` |
| `getServerPassword`, `setServerPassword` | `dlmp.set_server_password` |
| `outputServerLog`, `outputDebugString`, `outputConsole`, `print` | `print`: it goes to the server log |
| `clearChatBox` | none |
| `setTransferBoxVisible`, `isTransferBoxVisible` | none |
| `dbConnect`, `dbQuery`, `dbExec`, `dbPoll`, `dbFree`, `dbPrepareString` | `dlmp.db.query`, `dlmp.db.exec`, `dlmp.db.transaction` with `?` parameters, and `query_await` and the other `_await` calls inside `dlmp.async`: [Storing data](../guides/storage.md) |
| `executeSQLQuery`, `executeSQLCreateTable`, `executeSQLDropTable`, `executeSQLInsert`, `executeSQLSelect`, `executeSQLUpdate`, `executeSQLDelete` | the same `dlmp.db` calls; the schema is the resource's migrations |
| `fetchRemote`, `callRemote`, `getRemoteRequests`, `getRemoteRequestInfo`, `abortRemoteRequest` | [`dlmp.http.request`](../../resources/.types/dlmp.lua#DlmpHttp.request), or `request_await` inside `dlmp.async`: HTTPS to public addresses only, redirects are not followed |

## Accounts, bans and rights

| MTA | DarqlineMP |
|---|---|
| `getPlayerAccount`, `getAccount`, `getAccountByID`, `getAccountID`, `getAccountName`, `getAccounts`, `getAccountPlayer`, `getAccountIP`, `getAccountSerial`, `getAccountType`, `getAccountsByData`, `getAccountsByIP`, `getAccountsBySerial`, `isGuestAccount`, `addAccount`, `removeAccount`, `logIn`, `logOut`, `setAccountName`, `setAccountPassword`, `setAccountSerial` | the bundled `accounts` resource: one account per launcher installation, through its exports and `player_auth`; a password sign-in is the game mode's, with `dlmp.hash_password` and `dlmp.verify_password` |
| `getAccountData`, `setAccountData`, `getAllAccountData`, `copyAccountData` | a table of the resource's database keyed by the account id |
| `getPlayerSerial` | the account id of the `accounts` resource |
| `getPlayerIP` | `player:ip()`; inside `player_disconnect` it returns `nil, err`, so read the address earlier if the disconnect handler logs it |
| `kickPlayer`, `banPlayer` | `player:kick(reason)`, `player:ban(reason, seconds)` |
| `addBan`, `removeBan`, `getBans`, `isBan`, `reloadBans` | `dlmp.ban_ip(ip, reason, seconds)`, `dlmp.ban_player(player, reason, seconds)`, `dlmp.unban_ip(ip)`, `dlmp.bans()` |
| `getBanIP`, `getBanNick`, `getBanReason`, `getBanTime`, `getUnbanTime`, `getBanAdmin`, `getBanSerial`, `getBanUsername`, `setBanAdmin`, `setBanNick`, `setBanReason`, `setUnbanTime` | the entries of `dlmp.bans()` |
| `hasObjectPermissionTo`, `isObjectInACLGroup` | `player:has_right(right)`, `player:roles()` |
| `aclCreate`, `aclCreateGroup`, `aclDestroy`, `aclDestroyGroup`, `aclGet`, `aclGetGroup`, `aclGetName`, `aclGetRight`, `aclGroupAddACL`, `aclGroupAddObject`, `aclGroupGetName`, `aclGroupList`, `aclGroupListACL`, `aclGroupListObjects`, `aclGroupRemoveACL`, `aclGroupRemoveObject`, `aclList`, `aclListRights`, `aclObjectGetGroups`, `aclReload`, `aclRemoveRight`, `aclSave`, `aclSetRight` | none: `[roles]` in `server.toml` defines the roles and their rights, `dlmp.roles()` and `dlmp.role_assignments()` read them, and the console's `role` command hands them out ([Roles and rights](../server/roles.md)) |

## Elements

| MTA | DarqlineMP |
|---|---|
| `createElement`, `cloneElement`, `getElementByID`, `getElementByIndex`, `setElementID`, `getElementID`, `getElementChild`, `getElementChildren`, `getElementChildrenCount`, `getElementParent`, `setElementParent`, `getElementType`, `isElement`, `getUserdataType` | none: keep handles in Lua tables. Methods that need the entity return `nil, err` after it is removed. `id()` still returns its id. |
| `getElementsByType` | `dlmp.players()`, `dlmp.vehicles()`; `dlmp.objects()`, `dlmp.pickups()`, `dlmp.labels()` and the lists of the other kinds hold the entities of the calling resource; the lists of a loaded map: `map:vehicles()`, `map:pickups()`, `map:labels()` and the rest |
| `destroyElement` | `dlmp.destroy_vehicle`, `dlmp.destroy_object`, `dlmp.destroy_pickup` and the other `dlmp.destroy_...` calls |
| `getElementPosition`, `setElementPosition` | `player:position()` and `player:teleport({ x, y, z })`; `vehicle:position()` and `dlmp.set_vehicle_position`; `position()` and `set_position` of an object, actor, pickup, label, blip, objective marker, world marker or weapon |
| `getElementRotation`, `setElementRotation`, `getElementMatrix`, `setElementMatrix` | `player:heading()`; `vehicle:rotation()` and `dlmp.set_vehicle_rotation`; `object:rotation()` and `object:set_rotation` |
| `getElementVelocity`, `setElementVelocity`, `getElementAngularVelocity`, `setElementAngularVelocity` | `player:velocity()`, `player:set_velocity`; `vehicle:velocity()`, `dlmp.set_vehicle_velocity`, `vehicle:turn_velocity()`, `dlmp.set_vehicle_turn_velocity` |
| `getElementHealth`, `setElementHealth` | `player:health()`, `player:set_health`; `vehicle:health()`, `dlmp.set_vehicle_health`; `actor:health()`, `actor:set_health` |
| `getElementModel`, `setElementModel` | `player:skin()`, `player:set_skin`; `vehicle:model()`, `dlmp.set_vehicle_model`; `object:model()`, `object:set_model`; `actor:set_model`. The server decides what a vehicle keeps: occupants of seats the new model has stay seated, and parts, the paintjob and links the new model cannot take are removed |
| `getElementInterior`, `setElementInterior`, `getElementDimension`, `setElementDimension` | `player:interior()`, `player:teleport({ ..., interior })`, `player:virtual_world()`, `player:set_virtual_world`; other elements take them when created |
| `setElementFrozen`, `isElementFrozen` | `player:set_frozen`, `player:is_frozen()`; `dlmp.set_vehicle_frozen`, `vehicle:is_frozen()` |
| `setElementOnFire`, `isElementOnFire` | `player:set_on_fire`, `player:is_on_fire()` |
| `isElementInWater` | none |
| `attachElements`, `detachElements`, `getAttachedElements`, `getElementAttachedTo`, `getElementAttachedOffsets`, `setElementAttachedOffsets`, `isElementAttached` | `object:attach(parent, ...)`, `object:attach_in_place(parent)`, `object:detach()`; `object:attachment()` reads the parent and the offsets. A label, blip, effect or sound takes `attach_player`, `attach_vehicle` or `attach_to`; `attached_to()` of a label, blip or sound reads it |
| `setElementVisibleTo`, `isElementVisibleTo`, `clearElementVisibleTo` | `player` in the spec of an object, label, blip, marker or pickup; `zone:show(player)`, `pickup:show(player)`, `colshape:show(player)`; `zone:is_shown_to(player)`, `pickup:is_shown_to(player)` |
| `setElementAlpha`, `getElementAlpha` | `player:set_visible(visible)` for players |
| `setElementCollisionsEnabled`, `getElementCollisionsEnabled` (objects) | `object:set_collision(on)`, `object:has_collision()`; `collision = false` in `dlmp.create_object` and in a map document. The server sets it for every player, and counts no `hit_object` on an object without collision |
| `setElementDoubleSided`, `isElementDoubleSided` | none |
| `setLowLODElement`, `getLowLODElement`, `isElementLowLOD` | the model's own levels of detail: meshes `lod1` to `lod3` in its glb and `lod_distances` in its `[models.<name>]` table, for every object, vehicle or ped of the model ([Levels of detail](../scripting/resources.md#levels-of-detail)); there is no low-detail element to pair |
| `getElementData`, `setElementData`, `removeElementData`, `hasElementData`, `getAllElementData`, `addElementDataSubscriber`, `removeElementDataSubscriber`, `hasElementDataSubscriber` | a Lua table keyed by the handle's `id()` in the resource that owns the value; other resources read it through an export: [Data on players and entities](../scripting/resources.md#data-on-players-and-entities) |
| `getElementSyncer`, `setElementSyncer` | `vehicle_syncer` reports it; the server picks the syncer |
| `getElementZoneName`, `getZoneName` | `dlmp.zone_name(x, y, z)` returns the district and the city at once, in English; take the position from the element, such as `player:position()`. It returns nil where MTA returns `"Unknown"`, and it does not take an element's interior into account |
| `getElementColShape`, `getElementsWithinColShape`, `isElementWithinColShape`, `isElementWithinMarker` | `colshape:players()`, `colshape:vehicles()`; `world_marker:players()`; `checkpoint:is_inside()` |
| `getElementsWithinRange` | [`dlmp.players_near`](../../resources/.types/dlmp.lua#dlmp.players_near)`(x, y, z, radius, scope)` and [`dlmp.vehicles_near`](../../resources/.types/dlmp.lua#dlmp.vehicles_near), nearest first. The scope is required: a `{ virtual_world, interior }` table, or a player or vehicle whose dimension and interior it takes |

## Players and peds

| MTA | DarqlineMP |
|---|---|
| `outputChatBox(text, visibleTo, r, g, b)` | [`dlmp.send_message(target, text)`](../../resources/.types/dlmp.lua#dlmp.send_message) with a player, a list of players or `dlmp.root`, or a list of colored runs instead of `text`; `dlmp.send_chat(sender, recipients, text)` for chat lines of a player |
| `showChat` | `dlmp.set_game_hud_visible` covers the game's HUD; the chat stays |
| `getPlayerName`, `setPlayerName`, `getPlayerUserName`, `getPlayerCommunityID` | `player:name()`, `player:set_name(name)` |
| `getPlayerFromName`, `getPlayerFromNick` | [`dlmp.find_player(text)`](../../resources/.types/dlmp.lua#dlmp.find_player): an id, a whole name or the part of exactly one name, without case |
| `getPlayerCount`, `getAlivePlayers`, `getDeadPlayers`, `getRandomPlayer` | `dlmp.players()` and `player:is_alive()` |
| `spawnPlayer` | `player:spawn(args)`; `player:set_respawn(args)` decides where a death respawns |
| `killPed` | `player:set_health(0)` |
| `cancelEvent()` in `onClientPlayerDamage` (god mode, a safe zone, spawn protection) | [`player:set_damage_proof(class, true)`](../../resources/.types/dlmp.lua#Player:set_damage_proof) on the server, with `"players"` (damage another player deals), `"environment"` (everything else) or `"all"`: the player's game refuses such damage before it applies; a stealth kill on it is refused and it survives the explosion of its vehicle. There is no per-hit decision: set the protection when the condition starts and clear it when it ends |
| `setElementCollidableWith`, `isElementCollidableWith` between players and their vehicles | [`player:set_ghost(true)`](../../resources/.types/dlmp.lua#Player:set_ghost) to pass through everyone, `player:set_ghost(group)` to pass through the players of one group, `player:ghost()`; the vehicle the player drives takes the mode. There is no setting for a single pair of elements, and none for objects, actors and vehicles nobody drives |
| `isPedDead` | `not player:is_alive()`; `actor:is_dead()` |
| `getPedArmor`, `setPedArmor` | `player:armor()`, `player:set_armor(value)` |
| `givePlayerMoney`, `takePlayerMoney`, `setPlayerMoney`, `getPlayerMoney` | `player:give_money(delta)`, `player:set_money(amount)`, `player:money()` |
| `setPlayerWantedLevel`, `getPlayerWantedLevel` | `player:set_wanted(level)`, `player:wanted()` |
| `getPlayerPing`, `getPlayerIdleTime` | `player:ping()`; [`player:idle_ms()`](../../resources/.types/dlmp.lua#Player:idle_ms), which counts key presses and camera turns as well as moves; `player:is_paused()` tells an open menu apart |
| `getPlayerVersion`, `getPlayerACInfo`, `resendPlayerACInfo`, `resendPlayerModInfo`, `getPlayerScriptDebugLevel`, `setPlayerScriptDebugLevel` | none: every player runs the DarqlineMP client that the launcher keeps up to date |
| `getPlayerNametagColor`, `setPlayerNametagColor`, `getPlayerNametagText`, `setPlayerNametagText`, `isPlayerNametagShowing`, `setPlayerNametagShowing` | `player:color()`, `player:set_color`, `player:nametag_text()`, `player:set_nametag_text`, `player:is_nametag_visible(viewer)`, `player:set_nametag_visible`; per viewer with `player:set_nametag_visible_for` |
| `getPlayerTeam`, `setPlayerTeam`, `countPlayersInTeam`, `getPlayersInTeam` | `player:team()`, `player:set_team(team)`, `team:players()` |
| `createTeam`, `getTeamFromName`, `getTeamName`, `setTeamName`, `getTeamColor`, `setTeamColor`, `getTeamFriendlyFire`, `setTeamFriendlyFire` | `dlmp.create_team(spec)`, `team:name()`, `team:set_name`, `team:color()`, `team:set_color`, `team:friendly_fire()`, `team:set_friendly_fire` |
| `setPedAnimation`, `setPedAnimationProgress`, `setPedAnimationSpeed` | `player:apply_animation(args)`, `player:clear_animations()`, `player:set_animation_progress`, `player:set_animation_speed` |
| `getPedStat`, `setPedStat` | `player:stat(stat)`, `player:set_stat(stat, value)` |
| `getPedWalkingStyle`, `setPedWalkingStyle`, `getPedFightingStyle`, `setPedFightingStyle` | `player:walking_style()`, `player:set_walking_style`, `player:fighting_style()`, `player:set_fighting_style` |
| `getPedGravity`, `setPedGravity` | `player:gravity()`, `player:set_gravity` |
| `getPedRotation`, `setPedRotation` | `player:heading()`, `player:teleport({ ..., heading })` |
| `isPedDucked`, `isPedOnGround`, `isPedOnFire`, `setPedOnFire` | `player:is_ducked()`, `player:is_on_ground()`, `player:is_on_fire()`, `player:set_on_fire` |
| `isPedHeadless`, `setPedHeadless` | `player:is_headless()`, `player:set_headless` |
| `isPedFrozen`, `setPedFrozen` | `player:set_frozen(frozen)`, `player:is_frozen()` |
| `toggleControl`, `toggleAllControls`, `isControlEnabled` | [`player:set_control_enabled(control, enabled)`](../../resources/.types/dlmp.lua#Player:set_control_enabled), `player:is_control_enabled(control)`. The controls are `fire` (melee included), `aim` (`aim_weapon`), `weapon_switch` (`next_weapon`, `previous_weapon`), `enter_exit` (`enter_exit`, `enter_passenger`), `sprint`, `jump`, `crouch`, `vehicle_fire` (`vehicle_fire`, `vehicle_secondary_fire`) and `all` for `toggleAllControls`; the server also refuses the shots, blows and vehicle entries of disabled controls. Movement (`forwards`, `backwards`, `left`, `right`) stops only with `player:set_frozen`; other controls have no counterpart |
| `setControlState` | none: the server does not press a player's controls; move the player with `player:teleport` or `player:set_velocity` |
| `getControlState` | `player:keys()` lists the held controls and `player_key_change` reports each change; the names are MTA's with `forwards` → `forward`, `backwards` → `backward`, `aim_weapon` → `aim`, `vehicle_look_left` → `look_left`, `vehicle_look_right` → `look_right`, `vehicle_look_behind` → `look_behind`, and `sprint`, `jump`, `walk`, `crouch`, `fire`, `enter_exit`, `look_behind`, `handbrake`, `horn` and `vehicle_fire` as they are; nitro is its own control, `nitro`; other controls have no counterpart. A control is reported wherever the player is, as the player bound it |
| `isPedWearingJetpack`, `setPedWearingJetpack` | `player:special_action()`, `player:set_special_action("jetpack")` |
| `isPedChoking`, `setPedChoking` | none |
| `isPedDoingGangDriveby`, `setPedDoingGangDriveby` | none: a passenger aims on its own; `dlmp.set_driveby_interval` tunes the fire rate |
| `getPedOccupiedVehicle`, `getPedOccupiedVehicleSeat`, `isPedInVehicle` | `player:vehicle()`: the vehicle and the seat |
| `warpPedIntoVehicle`, `removePedFromVehicle` | `dlmp.put_player_in_vehicle(player, vehicle, seat)`, `dlmp.remove_player_from_vehicle(player)` |
| `getPedTarget`, `getPedContactElement` | `player:target()`; `player:carrier()` for the vehicle or object under the player, with its offset |
| `addPedClothes`, `removePedClothes`, `getPedClothes`, `getClothesByTypeIndex`, `getClothesTypeName`, `getTypeIndexFromClothes`, `getBodyPartName` | `player:wear_clothes(item)` by the item's name (MTA's texture name), `player:remove_clothes(slot)`, `player:clothes()` by slot name, the same on actors; the slots and items are in the [clothing catalog](../catalog/clothing.md). Other skins have variants (`player:set_skin(model, variant)`) |
| `getValidPedModels` | the [skin catalog](../catalog/skins.md) |
| `createPed` | `dlmp.create_actor(spec)`: a character that stands, plays animations, aims and fires, sits in a vehicle, and takes damage and dies once `actor:set_vulnerable(true)`; `onPedDamage` and `onPedWasted` map to `actor_damage` and `actor_death` (observe-only) |
| `bindKey`, `unbindKey`, `isKeyBound`, `getFunctionsBoundToKey`, `getKeyBoundToFunction` | [`dlmp.register_action`](../../resources/.types/dlmp.lua#dlmp.register_action) and `player_action`; the player can bind the action to another key |
| `showCursor`, `isCursorShowing` | a dialog, a menu or a view takes the mouse on its own |
| `forcePlayerMap`, `isPlayerMapForced`, `isPlayerScoreboardForced` | none |
| `setPlayerHudComponentVisible`, `showPlayerHudComponent` | `dlmp.set_game_hud_visible(player, component, visible)` for one player or `dlmp.root`; the theme's `game_hud` sets the same for the whole server. Components: `radar`, `health`, `armor`, `breath`, `money`, `weapon` (with its ammo), `wanted`, `zone_name`, `vehicle_name`, `clock`. The radio station name cannot be hidden. `game_hud = { health = "core" }` draws a component with the built-in widget in the theme's colors; a [view](../scripting/resources.md#client-files-and-views) draws its own from `darqlinemp.onHud` |
| `setPlayerBlurLevel`, `getPlayerBlurLevel` | none |
| `setPlayerMuted`, `isPlayerMuted` | `player:set_voice_muted(muted)`, `player:is_voice_muted()` for voice; chat muting in `player_chat` |
| `setPlayerVoiceBroadcastTo`, `setPlayerVoiceIgnoreFrom`, `isVoiceEnabled` | voice channels: [`dlmp.create_voice_channel`](../../resources/.types/dlmp.lua#dlmp.create_voice_channel), `channel:add_player`, `dlmp.set_voice_distance` |
| `getPlayerAnnounceValue`, `setPlayerAnnounceValue` | none |
| `redirectPlayer` | [`dlmp.redirect_player(player, {host, port, password}, on_answer)`](../../resources/.types/dlmp.lua#dlmp.redirect_player): the player agrees on the client's card first, and the launcher joins the other server with its identity checks; `on_answer` gets `"accept"` or `"decline"`. An empty `host` is the address the player joined this server by; the port is required |
| `takePlayerScreenShot` | none, and not planned ([Feature status](features.md#scripting-and-the-server)): watch the player with `player:spectate(target)` and handle `player_suspicion` |
| `playSoundFrontEnd`, `playMissionAudio`, `preloadMissionAudio` | `player:play_sound(sound, x, y, z)`; only the ids of the [sound catalog](../catalog/sounds.md) |
| `playSFX3D` attached to an element | `player:play_sound(sound, entity)`; only the world sounds of the [sound catalog](../catalog/sounds.md) |
| `playSound3D`, `playSound` attached with `attachElements`, `setSoundMaxDistance`, `setSoundVolume`, `stopSound` | [`dlmp.create_sound`](../../resources/.types/dlmp.lua#dlmp.create_sound) with `url` or `file`, `attach_to`, `distance` and `volume`, `dlmp.destroy_sound`; created on the server for every player near it, the 4 nearest each; a change of distance or volume is a new sound |
| `playSound` of a file of the resource (`playSound("music.mp3")`) | [`player:play_audio_stream("music.mp3")`](../../resources/.types/dlmp.lua#Player:play_audio_stream) from the server, with the file in `[client].files`; it plays without a question, under the player's stream settings. In a page (`<audio>` in a CEF browser) a sound does not play: the page sends an action, and the resource plays the file |
| `detonateSatchels` | `dlmp.detonate_satchels(player)` |

## Camera

| MTA | DarqlineMP |
|---|---|
| `setCameraMatrix`, `getCameraMatrix` | `player:set_camera(x, y, z, look_x, look_y, look_z, transition_ms)`; `player:camera_front()` reads the direction |
| `setCameraTarget`, `getCameraTarget` | `player:spectate(target)` for another player or a vehicle, `player:reset_camera()` for the player itself, `player:spectate_target()` |
| `setCameraInterior`, `getCameraInterior` | the interior of `player:teleport` |
| `fadeCamera` | none: an announcement or a view covers the screen |

## Weapons

| MTA | DarqlineMP |
|---|---|
| `giveWeapon`, `giveWeaponAmmo` | `player:give_weapon(weapon, ammo, set_current)` |
| `takeWeapon`, `takeWeaponAmmo`, `takeAllWeapons` | `player:take_weapon(weapon)`, `player:set_ammo(weapon, ammo, clip)`, `player:clear_weapons()` |
| `setWeaponAmmo`, `setPlayerAmmo`, `getPedTotalAmmo`, `getPedAmmoInClip` | `player:set_ammo(weapon, ammo, clip)`, `player:armed()` and `player:weapon(weapon)`: `{ weapon, slot, clip, total }` |
| `getPedWeapon`, `getPedWeaponSlot`, `setPedWeaponSlot` | `player:armed()`; `player:set_armed_weapon(weapon)` takes the weapon id, not the slot |
| `reloadPedWeapon` | `player:reload_weapon()` |
| `isPedReloadingWeapon` | none; `player_weapon_reload` reports reloads |
| `getSlotFromWeapon`, `getWeaponNameFromID`, `getWeaponIDFromName` | `dlmp.weapon_info(weapon)` (its `slot` and `name`), `dlmp.find_weapon(name)` |
| `setWeaponProperty`, `getWeaponProperty`, `getOriginalWeaponProperty` | `dlmp.set_weapon_property(weapon, skill, property, value)`, `dlmp.weapon_property` |
| `createWeapon`, `fireWeapon`, `setWeaponState`, `getWeaponState`, `setWeaponTarget`, `getWeaponTarget`, `getWeaponFiringRate`, `setWeaponFiringRate`, `resetWeaponFiringRate` | [`dlmp.create_weapon(spec)`](../../resources/.types/dlmp.lua#dlmp.create_weapon) on the server, `weapon:fire()`, `weapon:set_firing(on)` and `weapon:is_firing()` (firing or ready; it never reloads), `weapon:aim_at(player \| vehicle \| x, y, z)`, `weapon:stop_aiming()` and `weapon:aim_target()`, `weapon:fire_interval()` and `weapon:set_fire_interval(ms \| nil)`. Every client fires its own copy and the player hit confirms the damage; `player_damage` gives the weapon as its last argument |
| `getWeaponAmmo`, `setWeaponClipAmmo`, `getWeaponClipAmmo`, `getWeaponFlags`, `setWeaponFlags`, `getWeaponOwner`, `setWeaponOwner` | none: a world weapon has unlimited rounds and no clip, no flags and no owner client; it fires bullets only (launch rockets and grenades with `dlmp.create_projectile`) |
| `createProjectile` | [`dlmp.create_projectile(spec)`](../../resources/.types/dlmp.lua#dlmp.create_projectile) on the server: a type, a point, `dx, dy, dz` and `speed` (m/s) for the velocity, a `creator` credited with its damage, a `target` vehicle for a heat-seeking rocket; there is no model or rotation of its own |
| `getProjectileCreator`, `getProjectileForce`, `getProjectileTarget`, `getProjectileType`, `getProjectileCounter`, `setProjectileCounter` | none: a projectile is not an element; each client flies its own copy |
| `createExplosion` | `dlmp.create_explosion(spec)` |

## Vehicles

| MTA | DarqlineMP |
|---|---|
| `createVehicle`, `spawnVehicle` | [`dlmp.create_vehicle(spec)`](../../resources/.types/dlmp.lua#dlmp.create_vehicle); a map's vehicles with `dlmp.load_map`. `z` is the height of the bottom of the vehicle, usually the ground level, where `createVehicle` takes its center |
| `respawnVehicle`, `toggleVehicleRespawn`, `isVehicleRespawnable`, `setVehicleRespawnDelay`, `getVehicleRespawnDelay`, `setVehicleIdleRespawnDelay`, `getVehicleIdleRespawnDelay`, `resetVehicleIdleTime`, `setVehicleRespawnPosition`, `getVehicleRespawnPosition`, `setVehicleRespawnRotation`, `getVehicleRespawnRotation` | `dlmp.respawn_vehicle(vehicle)`; one delay serves both an idle vehicle and a wreck: `respawn_delay` in `dlmp.create_vehicle` and in a map, `dlmp.set_vehicle_respawn_delay(vehicle, seconds)` (0 turns the respawn off), `vehicle:respawn_delay()`, `vehicle:respawn_in()`; `dlmp.set_vehicle_respawn_point(vehicle, x, y, z, heading)`, `vehicle:respawn_point()`. Getting in stops the idle count; there is no reset without a user |
| `blowVehicle`, `isVehicleBlown` | `dlmp.set_vehicle_health(vehicle, 0)`, `vehicle:is_wrecked()` |
| `fixVehicle` | `dlmp.repair_vehicle(vehicle)` |
| `getVehicleOccupant`, `getVehicleOccupants`, `getVehicleController`, `getVehicleMaxPassengers` | `vehicle:occupant(seat)`, `vehicle:occupant_count()`; `dlmp.vehicle_model_info(model).seats` counts the driver's seat too |
| `getVehicleRotation`, `setVehicleRotation`, `getVehicleTurnVelocity`, `setVehicleTurnVelocity` | `vehicle:rotation()`, `dlmp.set_vehicle_rotation(vehicle, pitch, roll, heading)`, `vehicle:turn_velocity()`, `dlmp.set_vehicle_turn_velocity` |
| `setVehicleFrozen`, `isVehicleFrozen` | `dlmp.set_vehicle_frozen`, `vehicle:is_frozen()` |
| `getVehicleColor`, `setVehicleColor` | `vehicle:colors()`, `dlmp.set_vehicle_colors(vehicle, color1, color2)`: the game's color ids, not RGB |
| `getVehicleHeadLightColor`, `setVehicleHeadLightColor` | none yet: headlight colors are [planned](features.md#vehicles) |
| `getVehiclePaintjob`, `setVehiclePaintjob` | `vehicle:paintjob()`, `dlmp.set_vehicle_paintjob` |
| `getVehicleVariant`, `setVehicleVariant` | `vehicle:variant()`, `dlmp.set_vehicle_variant(vehicle, extras)` and `variant` in `dlmp.create_vehicle`: a list of at most two extras numbered from 1 (MTA's 0 is 1), `{}` for none (MTA's 255, 255); `dlmp.vehicle_extras(model)` counts a model's extras. A model change picks the new model's extras at random, where MTA keeps valid ones |
| `addVehicleUpgrade`, `removeVehicleUpgrade`, `getVehicleUpgrades`, `getVehicleUpgradeOnSlot`, `getVehicleUpgradeSlotName`, `getVehicleCompatibleUpgrades` | `dlmp.add_vehicle_component`, `dlmp.remove_vehicle_component`, `vehicle:components()`, `dlmp.vehicle_component_slot`, `dlmp.vehicle_compatible_components(model)` |
| `getVehiclePlateText`, `setVehiclePlateText` | `vehicle:plate()`, `dlmp.set_vehicle_plate` |
| `getVehicleEngineState`, `setVehicleEngineState` | `vehicle:engine()`, `dlmp.set_vehicle_engine` |
| `getVehicleOverrideLights`, `setVehicleOverrideLights` | `vehicle:lights()`, `dlmp.set_vehicle_lights` |
| `getVehicleLightState`, `setVehicleLightState`, `getVehicleDoorState`, `setVehicleDoorState`, `getVehiclePanelState`, `setVehiclePanelState`, `getVehicleWheelStates`, `setVehicleWheelStates`, `setVehicleDoorsUndamageable` | `vehicle:damage_status()`, `dlmp.set_vehicle_damage_status(vehicle, status)` |
| `getVehicleDoorOpenRatio`, `setVehicleDoorOpenRatio` | `vehicle:door(door)`, `dlmp.set_vehicle_door(vehicle, door, open)` |
| `isVehicleLocked`, `setVehicleLocked` | `vehicle:is_locked()`, `dlmp.set_vehicle_locked`; per player `dlmp.set_vehicle_locked_for` |
| `getVehicleGravity`, `setVehicleGravity` | `vehicle:gravity()`, `dlmp.set_vehicle_gravity(vehicle, x, y, z)`. The vector is in the units of the world's gravity, not a multiple of it: MTA's `0, 0, -1` is `0, 0, -0.008`. It is set on the server and applies for every player ([ADR 0143](../adr/0143-vehicle-gravity.md)) |
| `isVehicleDamageProof`, `setVehicleDamageProof` | `vehicle:is_damage_proof()`, `dlmp.set_vehicle_damage_proof(vehicle, proof)`, and `damage_proof` in `dlmp.create_vehicle`; the server also refuses the health loss, damage and explosion a client reports for it ([ADR 0134](../adr/0134-damage-proof-vehicles.md)) |
| `isVehicleFuelTankExplodable`, `setVehicleFuelTankExplodable`, `resetVehicleExplosionTime` | none |
| `getVehicleSirensOn`, `setVehicleSirensOn`, `addVehicleSirens`, `removeVehicleSirens`, `getVehicleSirens`, `getVehicleSirenParams`, `setVehicleSirens` | `vehicle:siren()`, `dlmp.set_vehicle_siren`, `dlmp.set_vehicle_has_siren`, `vehicle:has_siren()`; custom siren lights have no counterpart |
| `isVehicleTaxiLightOn`, `setVehicleTaxiLightOn` | `vehicle:taxi_light()`, `dlmp.set_vehicle_taxi_light` |
| `setVehicleDirtLevel` | `dlmp.set_vehicle_dirt(vehicle, level)` |
| `setVehicleNitroActivated` | none: only the driver lights the nitro. Unlimited nitro that burns while the driver holds the Nitro key is `dlmp.set_vehicle_nitro_mode(vehicle, "hold")` |
| `setVehicleNitroCount` | `dlmp.set_vehicle_nitro_charges(vehicle, charges)`, 0..100; for 101 (infinite), `dlmp.set_vehicle_nitro_mode(vehicle, "hold")` |
| `isVehicleNitroActivated`, `getVehicleNitroCount` | `vehicle:nitro_burning()`, `vehicle:nitro_charges()`; `vehicle:nitro_mode()` |
| `getVehicleHandling`, `setVehicleHandling`, `getOriginalHandling`, `getModelHandling`, `setModelHandling` | `vehicle:handling()`, `dlmp.set_vehicle_handling(vehicle, property, value)` or `dlmp.set_vehicle_handling(vehicle, profile)` per vehicle; `dlmp.model_handling(model)`, `dlmp.set_model_handling(model, profile)` and `dlmp.reset_model_handling(model)` per model, where a property set on a vehicle overrides its model's profile and `vehicle:handling()` of a vehicle with nothing set gives the model's; `getOriginalHandling` has no counterpart; `driveType`, `suspensionUpperLimit`, `suspensionLowerLimit`, `suspensionFrontRearBias` and `suspensionAntiDiveMultiplier` are `drive_type` (`"fwd"`, `"rwd"`, `"awd"`) and `suspension_*`; of the handling flags, `steer_rear_wheels` and `handbrake_rear_wheel_steer` |
| `attachTrailerToVehicle`, `detachTrailerFromVehicle`, `getVehicleTowedByVehicle`, `getVehicleTowingVehicle` | `dlmp.attach_trailer`, `dlmp.detach_trailer`, `vehicle:trailer()`, `vehicle:tractor()` |
| `getTrainSpeed`, `setTrainSpeed`, `getTrainDirection`, `setTrainDirection`, `isTrainDerailed`, `setTrainDerailed` | `vehicle:train_speed()`, `dlmp.set_train_speed`, `vehicle:train_clockwise()`, `dlmp.set_train_direction`, `vehicle:is_derailed()`, `dlmp.set_train_derailed` |
| `isTrainDerailable`, `setTrainDerailable` | `vehicle:is_derailable()`, `dlmp.set_train_derailable`; a respawn keeps the setting |
| `getTrainPosition`, `setTrainPosition`, `getTrainTrack`, `setTrainTrack` | `vehicle:train_position()`, `vehicle:train_track()`, `dlmp.set_train_position(train, meters, track)`: the train stops at the new place, and one call sets the distance and the track (without a track it stays on its own); both readers are nil while the train is off its rails and until a player has reported where a new or respawned train stands |
| `getVehicleLandingGearDown`, `setVehicleLandingGearDown` | `vehicle:is_landing_gear_down()`, `dlmp.set_vehicle_landing_gear_down(vehicle, down)`: only on the planes whose gear retracts (Rustler, Shamal, Hydra, Nevada, AT-400, Andromada), with or without a pilot |
| `getVehicleTurretPosition`, `setVehicleTurretPosition` | `vehicle:turret()`, `dlmp.set_vehicle_turret(vehicle, yaw, pitch)`: in degrees, not radians, and only while the vehicle has no driver (a driver's aim turns the turret back) |
| `getVehicleAdjustableProperty`, `setVehicleAdjustableProperty` | `vehicle:moving_part()`, `dlmp.set_vehicle_moving_part(vehicle, position)`: a share of the part's travel from 0 to 1 (MTA's value divided by 5000 on the Hydra and by 2500 on the Dumper, Packer, Dozer, Forklift and Andromada), only while the vehicle has no driver; the tow truck's and farm tractor's boom moves the same way |
| `spawnVehicleFlyingComponent` | none |
| `isVehicleOnGround`; client-side `isVehicleWheelOnGround` | `vehicle:wheels_on_ground()`: every wheel at once, as the driver's (or syncer's) copy last reported them; nil without a report from the last half second |
| `getVehicleName`, `getVehicleNameFromModel`, `getVehicleModelFromName`, `getVehicleType`, `getVehiclesOfType` | `dlmp.vehicle_model_info(vehicle:model())` (its `name` and `type`), `dlmp.find_vehicle_model(name)`; for the vehicles of a type, filter `dlmp.vehicles()` by it |

## Objects, pickups and the world

| MTA | DarqlineMP |
|---|---|
| `createObject` | [`dlmp.create_object(spec)`](../../resources/.types/dlmp.lua#dlmp.create_object); a `.map` file becomes a map with [`import-map`](map-import.md) |
| `moveObject`, `stopObject`, `isObjectMoving` | `object:move(x, y, z, duration_ms, rx, ry, rz)`, `object:stop()`, `object:is_moving()` |
| `getObjectRotation`, `setObjectRotation` | `object:rotation()`, `object:set_rotation(rx, ry, rz)` |
| `getObjectScale`, `setObjectScale` | `object:scale()`, `object:set_scale(scale)`: one size on all three axes |
| `breakObject`, `respawnObject` | `object:set_broken(true)`, `object:set_broken(false)`; `object:is_broken()` reads the state |
| `isObjectBreakable`, `setObjectBreakable`, `isObjectRespawnable`, `toggleObjectRespawn` | none: a game model breaks as the game breaks it, a resource model when it has a broken look or pieces ([Broken looks, hours and moving parts](../scripting/resources.md#broken-looks-hours-and-moving-parts)); `Object:set_broken` breaks and restores |
| `createBuilding` | `dlmp.create_object(spec)` |
| `createPickup` | `dlmp.create_pickup(spec)`; the game mode gives its effect in `pickup_interact` |
| `usePickup`, `isPickupSpawned`, `getPickupType`, `setPickupType`, `getPickupAmmo`, `getPickupAmount`, `getPickupWeapon`, `getPickupRespawnInterval`, `setPickupRespawnInterval` | `dlmp.collect_pickup(pickup)`; the spec's `behavior` and `respawn_ms` |
| `createBlip`, `createBlipAttachedTo` | `dlmp.create_blip(spec)` with `attach_player` or `attach_vehicle` |
| `getBlipColor`, `setBlipColor`, `getBlipIcon`, `setBlipIcon`, `getBlipSize`, `setBlipSize`, `getBlipVisibleDistance`, `setBlipVisibleDistance`, `getBlipOrdering`, `setBlipOrdering` | `blip:color()`, `blip:set_color`, `blip:size()`, `blip:set_size`, `blip:draw_distance()`, `blip:set_draw_distance`, `blip:set_pulse`, `blip:set_short_range`; the icon is set when the blip is created |
| `createRadarArea`, `getRadarAreaColor`, `setRadarAreaColor`, `getRadarAreaSize`, `setRadarAreaSize`, `isRadarAreaFlashing`, `setRadarAreaFlashing`, `isInsideRadarArea` | `dlmp.create_gang_zone(spec)`, `zone:color()`, `zone:set_color`, `zone:area()`, `zone:set_area`, `zone:flash_color()`, `zone:flash`, `zone:stop_flash`; a box colshape over it tells who is inside |
| `createColSphere`, `createColTube`, `createColCuboid` | `dlmp.create_colshape(spec)` of kind `sphere`, `cylinder` or `box` |
| `createColCircle`, `createColRectangle` | a `cylinder` or `box` colshape tall enough to cover the heights |
| `createColPolygon`, `getColPolygonPoints`, `getColPolygonPointPosition`, `getColPolygonHeight` | `dlmp.create_colshape(spec)` of kind `polygon`: `points`, `min_z` and `max_z` (both required; for MTA's default unlimited height, use the world's lowest and highest z, -200 and 4000); `colshape:form()` reads them back. MTA's center argument has no counterpart |
| `addColPolygonPoint`, `removeColPolygonPoint`, `setColPolygonPointPosition`, `setColPolygonHeight` | change the table `colshape:form()` returns and pass it to `colshape:set_form(form)` |
| `getColShapeType`, `getColShapeRadius`, `setColShapeRadius`, `getColShapeSize`, `setColShapeSize`, `isInsideColShape` | `colshape:form()`, `colshape:set_form(form)`, `colshape:players()` |
| `showcol` of the development mode | `colshape:show(player)`: the player sees the outline of a colshape of any form during an edit session (`dlmp.begin_edit`) and proposes new forms there, including new and removed points of a polygon |
| `createMarker` of type `cylinder`, `arrow`, `ring` or `corona` | [`dlmp.create_world_marker(spec)`](../../resources/.types/dlmp.lua#dlmp.create_world_marker); `visibleTo` of one player is `player` in the spec |
| `createMarker` of type `checkpoint` | `dlmp.create_checkpoint(spec)` of kind `normal` or `race`, for one player |
| `getMarkerType`, `getMarkerSize`, `setMarkerSize`, `getMarkerColor`, `setMarkerColor`, `getMarkerTarget`, `setMarkerTarget` | `marker:kind()`, `marker:size()`, `marker:set_size(size)`, `marker:color()`, `marker:set_color(rgb, alpha)`, `marker:target()`, `marker:set_target(x, y, z)` |
| `getMarkerCount` | `#dlmp.world_markers() + #dlmp.checkpoints()`: the world markers and checkpoints of the calling resource |
| `setMarkerType`, `getMarkerTargetArrowProperties`, `setMarkerTargetArrowProperties` | none: create a marker of the other kind |
| `getMarkerIcon`, `setMarkerIcon` | an objective marker with an icon and a text ([`dlmp.create_objective_marker`](../../resources/.types/dlmp.lua#dlmp.create_objective_marker), `marker:set_text`, `marker:set_color`) |
| `textCreateDisplay`, `textDestroyDisplay`, `textCreateTextItem`, `textDestroyTextItem`, `textDisplayAddText`, `textDisplayRemoveText`, `textDisplayAddObserver`, `textDisplayRemoveObserver`, `textDisplayGetObservers`, `textDisplayIsObserver`, `textItemGetText`, `textItemSetText`, `textItemGetColor`, `textItemSetColor`, `textItemGetPosition`, `textItemSetPosition`, `textItemGetPriority`, `textItemSetPriority`, `textItemGetScale`, `textItemSetScale` | HUD widgets: status lines, announcements, countdowns, progress, notifications, gauges ([Dialogs and the HUD](../guides/dialogs-and-hud.md)), or a view |
| `removeWorldModel`, `restoreWorldModel`, `restoreAllWorldModels` | `dlmp.remove_buildings(spec)`, `dlmp.restore_buildings(removal)`: a removal is an element in a virtual world and interior; `dlmp.building_removals()` lists the calling resource's removals to restore them all, and a stop of the owning resource restores them all too |
| `setWaterLevel(level, false, ...)` (the sea only), `resetWaterLevel` | `dlmp.set_sea_level(spec)`, `dlmp.reset_sea_level(sea_level)`: a level is an element in a virtual world and interior |
| `createWater`, `getWaterVertexPosition`, `setWaterVertexPosition`, `getWaterColor`, `setWaterColor`, `resetWaterColor`, `getWaveHeight`, `setWaveHeight` | none: lakes, pools, the sea beyond the map's edge and waves have no counterpart |
| `setTime`, `getTime`, `setMinuteDuration`, `getMinuteDuration` | `dlmp.run_clock(hour, minute, minute_ms)` and `dlmp.freeze_clock` for everyone, `dlmp.clock_time()` to read; `player:set_time(hour, minute)` for one player until `player:reset_time()`, `player:time()` to read. A resource that needs the minute duration later keeps the value it passed |
| `setWeather`, `setWeatherBlended`, `getWeather` | `dlmp.set_world_weather(weather)` and `dlmp.world_weather()`; `player:set_weather(weather)` for one player until `player:reset_weather()`, `player:weather()` to read. The weather changes at once |
| `setGravity`, `getGravity` | `dlmp.set_world_gravity({ gravity = g })` for each virtual world and interior you use. If you need to read it later, store the value in your resource. |
| `setGarageOpen`, `isGarageOpen` | `dlmp.set_garage_open(id, open)`, `dlmp.is_garage_open(id)`; `dlmp.set_mod_shops_open(open)` and `dlmp.set_resprays_open(open)` also make the mod shops and Pay'n'Sprays work, which MTA leaves to resources |
| `setGlitchEnabled`, `isGlitchEnabled` | `dlmp.set_glitch_allowed(glitch, allowed)`, `dlmp.is_glitch_allowed(glitch)`: `fast_fire` covers MTA's `crouchbug` and `fastfire`, `quick_reload` is `quickreload`; `fastsprint` has nothing to switch, as tapping sprint is no faster than holding it in the Definitive Edition; the others have no switch |
| `setWorldSpecialPropertyEnabled`, `isWorldSpecialPropertyEnabled` | `dlmp.set_world_properties({ cars_on_water = true, flying_cars = true, high_jump = true, high_bunny_hop = true })` for `hovercars`, `aircars`, `extrajump` and `extrabunny`, for each virtual world and interior you use. A call replaces the whole set, so name every property that stays on. If you need to read it later, store the value in your resource. The other properties: none. |
| `setJetpackMaxHeight`, `getJetpackMaxHeight`, `setAircraftMaxHeight`, `getAircraftMaxHeight` | `dlmp.set_world_ceilings({ jetpack = 100, aircraft = 800 })`, with the same heights as in MTA, for each virtual world and interior you use. A call replaces both, so name each one that is not the game's own. `aircraft` also holds remote-controlled aircraft, which MTA leaves at the game's heights. If you need to read them later, store the values in your resource. |
| `setGameSpeed`, `getGameSpeed` | `dlmp.set_world_game_speed({ speed = value })` for each virtual world and interior you use, from 0.1 to 3 (MTA takes 0 to 10). If you need to read it later, store the value in your resource. |
| `resetWorldProperties`, `setJetpackWeaponEnabled`, `getJetpackWeaponEnabled`, `setAircraftMaxVelocity`, `getAircraftMaxVelocity`, `setFPSLimit`, `getFPSLimit` | none |
| `setTrafficLightState`, `getTrafficLightState`, `setTrafficLightsLocked`, `areTrafficLightsLocked` | `dlmp.set_traffic_lights({ north_south = "red", east_west = "green" })` for each virtual world and interior you use, with `green`, `yellow`, `red`, `off` or `blinking_yellow` instead of the state numbers; `dlmp.set_traffic_lights({ cycle = false })` stops the lights where the server's cycle is, also if you had set others before, and `{ cycle = true }` lets them run. Lights that you set stay until your next call. `dlmp.reset_traffic_lights` removes your setting, and the world gets the one another resource made before it, or else the cycle. `dlmp.traffic_lights()` returns what they show and whether the cycle runs |
| `setSkyGradient`, `getSkyGradient`, `resetSkyGradient`, `setHeatHaze`, `getHeatHaze`, `resetHeatHaze`, `setCloudsEnabled`, `getCloudsEnabled`, `setFogDistance`, `getFogDistance`, `resetFogDistance`, `setFarClipDistance`, `getFarClipDistance`, `resetFarClipDistance`, `setRainLevel`, `getRainLevel`, `resetRainLevel`, `setSunColor`, `getSunColor`, `resetSunColor`, `setSunSize`, `getSunSize`, `resetSunSize`, `setMoonSize`, `getMoonSize`, `resetMoonSize`, `setWindVelocity`, `getWindVelocity`, `resetWindVelocity`, `setOcclusionsEnabled`, `getOcclusionsEnabled`, `setInteriorSoundsEnabled`, `getInteriorSoundsEnabled` | none: the weather sets the sky |

## Models and textures

An MTA client script loads and replaces models on its own client. A DarqlineMP resource declares its models, textures
and animations in `resource.toml`, and the server sends them to every player; what a script changes while the resource
runs, the server also sets for every player, or for the players the script names.

| MTA | DarqlineMP |
|---|---|
| `engineLoadDFF`, `engineLoadTXD`, `engineLoadCOL`, `engineReplaceModel`, `engineReplaceCOL` | `[models.<name>]` in `resource.toml` with `replaces` for a game model, its collision included ([Replacing the game's models](../scripting/resources.md#replacing-the-games-models)); a DFF with its TXD and COL files becomes such a model with [`import-model`](model-import.md) |
| `engineRestoreModel`, `engineRestoreCOL` | `player:show_replacement(model, false)` shows one player the game model again ([Looks for some players](../scripting/resources.md#looks-for-some-players)); the replacement ends for every player when its resource stops. A collision is restored only with its model |
| `engineRequestModel`, `engineFreeModel` | `[models.<name>]` with `base`: an [object](../scripting/resources.md#models), [vehicle](../scripting/resources.md#vehicle-models) or [ped](../scripting/resources.md#ped-models) model under a number that the server gives, the same for every player; `dlmp.get_model(name)` returns the number, and the stop of the resource frees it |
| `engineImportTXD` | `[textures.<name>]` with `model`, `texture` and `image`: an image in place of a texture of the game model it names, not of every model that shares the texture ([Retexturing the game's models](../scripting/resources.md#retexturing-the-games-models)); `player:show_retexture` shows or hides it for one player |
| `engineAddClothingTXD`, `engineAddClothingModel` | none: the clothes of skin 0 are the game's items of the [clothing catalog](../catalog/clothing.md); a [ped model](../scripting/resources.md#ped-models) of a resource gives a character a look of its own |
| `engineGetModelTextureNames` | [`dlmp.model_textures(model)`](../../resources/.types/dlmp.lua#dlmp.model_textures); the [Textures](../catalog/textures.md) catalog |
| `engineGetModelTextures` | none: textures are not script elements, and scripts do not get the pixels of the game's textures; `dlmp.model_textures(model)` returns their names. To draw over a game texture and keep the rest of it, as a render target that draws the texture and then an image does, declare an effect with `overlay`: an image of the resource over a rectangle of the texture, and the texture tinted around it ([Effects on surfaces](../scripting/resources.md#effects-on-surfaces)) |
| `dxGetMaterialSize` on a texture of a game model | [`dlmp.model_texture_size(model, texture)`](../../resources/.types/dlmp.lua#dlmp.model_texture_size); the [Textures](../catalog/textures.md) catalog |
| `engineGetVisibleTextureNames` | none: the textures a player draws at a given moment are the state of their client; `dlmp.model_textures(model)` returns the texture names of a model |
| `engineApplyShaderToWorldTexture`, `engineRemoveShaderFromWorldTexture` | an effect, `[effects.<name>]` in `resource.toml`: a tint, a glow, opacity, a moving or rescaled texture, an image over a part of the texture (`overlay`), drawn with the game's own materials. With `model` and `texture` it draws on every entity of a game model; `vehicle:set_effect(texture, effect)`, `player:set_effect`, `actor:set_effect` and `object:set_effect` put it on one entity, nil takes it off ([Effects on surfaces](../scripting/resources.md#effects-on-surfaces)). An image or a [screen](../scripting/resources.md#screens) replaces a whole texture: `set_texture` for one entity ([Textures of one entity](../scripting/resources.md#textures-of-one-entity)), `[textures]` for every entity of a game model. A texture name may be a pattern such as `*road*`, and a texture or an effect without `model` covers every model of the game and the map's buildings, as a shader applied to a pattern of world textures does ([Texture name patterns](../scripting/resources.md#texture-name-patterns)) |
| `dxCreateShader`, `dxSetShaderValue`, `dxSetShaderTessellation` | no shaders of a script's own: the game's build cannot compile them. A declared effect takes the place of a shader file, and `dlmp.set_effect(effect, properties, duration_ms)` that of `dxSetShaderValue`: it changes an effect's values for every player, moving to them over the duration ([Effects on surfaces](../scripting/resources.md#effects-on-surfaces)) |
| `dxCreateRenderTarget`, `dxSetRenderTarget` with `dxDraw*` on a world texture | a page screen: `[screens.<name>]` with `page`, `width` and `height` in `resource.toml`, an HTML page of the resource that draws the snapshots of `dlmp.send_screen` and may animate on its own; a surface shows it by `screen` in `[textures]` or by `set_texture` ([Screens](../scripting/resources.md#screens)). There is no drawing that a script does per frame on the client. A camera screen (`camera = true`) shows the view of a camera the resource places with `dlmp.set_screen_camera` to the players of the camera's world and interior, which MTA has no counterpart for: `dxCreateScreenSource` copies the player's own view |
| `createBrowser`, `guiCreateBrowser`, `loadBrowserURL`, `executeBrowserJavascript` on a world texture | a page screen ([Screens](../scripting/resources.md#screens)): a page of the resource's client files, not a web site, without input; `dlmp.send_screen(screen, topic, data)` sends it data. A page on the player's own screen is a [view](../guides/views.md) |
| `engineGetModelTXDID`, `engineSetModelTXDID`, `engineResetModelTXDID` | none: SA DE has no TXD slots. Each model draws its own textures, and models of resources that use the same image share it ([Models](../scripting/resources.md#models)) |
| `engineGetModelNameFromID`, `engineGetModelIDFromName` | the [catalogs](../catalog/README.md) for game models; `dlmp.get_model(name)` and `dlmp.get_model_name(number)` for models of resources |
| `engineSetModelLODDistance`, `engineGetModelLODDistance`, `engineResetModelLODDistance` | `dlmp.set_model_draw_distance(model, meters)`, `dlmp.reset_model_draw_distance(model)` for an object model, for every player ([Draw distance of a model](../scripting/resources.md#draw-distance-of-a-model)); the game's own distance is not readable, so keep the distance you set in your resource's own state |
| `engineSetModelVisibleTime`, `engineGetModelVisibleTime` | `dlmp.set_model_hours(model, on, off)`, `dlmp.reset_model_hours(model)` for every player: objects of the model follow the hours, the game's map buildings do not ([Hours of a model](../scripting/resources.md#hours-of-a-model)). The hours cannot be read back: when several resources set them, the hours set last apply, so a resource knows only the hours it set itself |
| `engineLoadIFP`, `engineReplaceAnimation`, `engineRestoreAnimation` | `[animations.<name>]` in `resource.toml` and `lib = "<resource>.<block>"` in `apply_animation`; `player:replace_animation(lib, name, "<resource>.<block>/<clip>")`, `player:restore_animation`, the same on actors, set by the server for every player ([Character animations](../scripting/resources.md#character-animations)) |
| `engineGetModelPhysicalPropertiesGroup`, `engineSetModelPhysicalPropertiesGroup`, `engineRestoreModelPhysicalPropertiesGroup`, `engineGetObjectGroupPhysicalProperty`, `engineSetObjectGroupPhysicalProperty`, `engineRestoreObjectGroupPhysicalProperties` | `dlmp.set_model_physics(model, properties)`, `dlmp.reset_model_physics(model)` for every player: a game model gets values of its own rather than a group shared with other models, and a model that should move like another one takes that model's values ([Physical properties of a model](../scripting/resources.md#physical-properties-of-a-model)). The server sets the values and stopping the resource takes them back; they cannot be read back. A model of a resource takes its mass from its `base` |
| `engineGetSurfaceProperties`, `engineSetSurfaceProperties`, `engineResetSurfaceProperties` | `dlmp.set_surface(surface, properties)`, `dlmp.reset_surface(surface)` for every player, with the surface by name from the [catalog of surfaces](../catalog/surfaces.md): `adhesion` (MTA's `adhesiongroup`), `wet_grip` (`wetgrip`), `skidmarks` (`skidmarktype`), `bullet_effect` (`bulleteffect`), `shoot_through` (`shootthrough`), `see_through` (`seethrough`), `steep_slope` (`steepslope`), `climbable` (`canclimb`) ([Surface properties](../scripting/resources.md#surface-properties)). The server sets the values, stopping the resource takes them back, and they cannot be read back. `tyregrip` has no counterpart, since SA DE never reads it; `stairs`, sounds, footsteps, wheel effects, roughness, `glass`, `pavement` and `softlanding` have none until their effect in SA DE is confirmed. A model of a resource takes the surfaces it collides by from its collision ([Models](../scripting/resources.md#models)) |
| `engineGetModelFlags`, `engineSetModelFlags`, `engineGetModelFlag`, `engineSetModelFlag`, `engineResetModelFlags` | none: SA DE draws a model by its materials, and the drawing flags (`draw_last`, `additive`, `no_zbuffer_write`, `dont_receive_shadows`, `disable_backface_culling`) do not change it. A resource model draws translucent or cut out by the `alphaMode` of its glb materials and shows both faces by `doubleSided`; a game model's look changes with surface effects ([ADR 0107](../adr/0107-surface-effects.md)). The flags that say what a model is (road, glass, tree, garage door, tag and the others) stay the game's: a resource model takes them from its `base` |
| `engineStreamingFreeUpMemory`, `engineStreamingGetUsedMemory`, `engineStreamingSetMemorySize`, `engineStreamingGetMemorySize`, `engineStreamingRestoreMemorySize`, `engineStreamingSetModelCacheLimits`, `engineStreamingSetBufferSize`, `engineStreamingGetBufferSize`, `engineStreamingRestoreBufferSize`, `engineSetAsynchronousLoading` | none: each player's client loads and frees models on its own; the models of resources a player holds stay within 256 MiB of images ([Models](../scripting/resources.md#models)) |
| `engineStreamingRequestModel`, `engineStreamingReleaseModel`, `engineStreamingGetModelLoadState`, `engineRequestTXD`, `engineFreeTXD`, `enginePreloadWorldArea`, `engineRestream`, `engineRestreamModel`, `engineRestreamWorld` | none: a player's client loads a model when an entity of it is shown to them; [`dlmp.reload_models`](../scripting/resources.md#reloading-models) puts edited models of a resource in place |
| `engineGetPoolCapacity`, `engineGetPoolDefaultCapacity`, `engineGetPoolUsedCapacity`, `engineSetPoolCapacity` | none: the client sizes its own pools |
| `engineLoadIMG`, `engineAddImage`, `engineRemoveImage`, `engineImageLinkDFF`, `engineImageLinkTXD`, `engineRestoreDFFImage`, `engineRestoreTXDImage`, `engineImageGetFilesCount`, `engineImageGetFiles`, `engineImageGetFile` | none: SA DE has no IMG archives; a resource declares its models in `resource.toml`, and `import-model` converts DFF, TXD and COL files |

## Shared functions

| MTA | DarqlineMP |
|---|---|
| `getTickCount` | `dlmp.uptime_ms()`: milliseconds since the server started, the same within one server step; `dlmp.set_timer` for delays |
| `getRealTime` | [`dlmp.date`](../../resources/.types/dlmp.lua#dlmp.date)`(unix?, utc_offset_min?)`: the date and the time of day of `dlmp.unix_time()` or a given unix time, at a fixed UTC offset in minutes; `weekday` runs 1..7 from Monday, `month` 1..12 and `yearday` from 1, unlike the zero-based fields of `getRealTime`. [`dlmp.time`](../../resources/.types/dlmp.lua#dlmp.time) turns the fields back into unix seconds |
| `getDistanceBetweenPoints2D`, `getDistanceBetweenPoints3D` | [`dlmp.distance_2d`](../../resources/.types/dlmp.lua#dlmp.distance_2d)`(x1, y1, x2, y2)`, [`dlmp.distance`](../../resources/.types/dlmp.lua#dlmp.distance)`(x1, y1, z1, x2, y2, z2)`; [`player:distance_to`](../../resources/.types/dlmp.lua#Player:distance_to) and `vehicle:distance_to` measure from an element to a point or to an element in the same dimension and interior |
| `interpolateBetween`, `getEasingValue` | plain Lua arithmetic |
| `toJSON`, `fromJSON` | [`dlmp.json.encode`](../../resources/.types/dlmp.lua#DlmpJson.encode) and [`dlmp.json.decode`](../../resources/.types/dlmp.lua#DlmpJson.decode), which return `nil, err` for a value that does not convert. Unlike `toJSON`, the text has no outer array, a table with number keys other than `1..n` fails instead of becoming an object, and element handles do not encode. Tables pass between resources through exports and to a view through `view:send` without JSON |
| `split`, `gettok` | `string.gmatch` |
| `pregFind`, `pregMatch`, `pregReplace` | Lua patterns: `string.find`, `string.match`, `string.gsub` |
| `utfLen`, `utfSub`, `utfChar`, `utfCode`, `utfSeek` | the `utf8` library: `utf8.len`, `utf8.char`, `utf8.codepoint`, `utf8.offset`; `string` works on bytes, so `utfSub(s, i, j)` is `s:sub(utf8.offset(s, i), utf8.offset(s, j + 1) - 1)` for `1 <= i <= j <= utf8.len(s)` (no negative positions) ([Libraries](../scripting/errors-and-sandbox.md#libraries)) |
| `bitAnd`, `bitOr`, `bitXor`, `bitNot`, `bitLShift`, `bitRShift`, `bitArShift`, `bitLRotate`, `bitRRotate`, `bitExtract`, `bitReplace`, `bitTest` | the bitwise operators of Lua 5.4: `&`, `\|`, `~`, `<<`, `>>` |
| `tocolor`, `getColorFromString` | a number `0xRRGGBB` |
| `passwordHash`, `passwordVerify` | `dlmp.hash_password`, `dlmp.verify_password` for new passwords; [`dlmp.verify_legacy_password`](../../resources/.types/dlmp.lua#dlmp.verify_legacy_password) with `scheme = "bcrypt"` checks the hashes `passwordHash` stored: [Move accounts from another server](../guides/storage.md#move-accounts-from-another-server) |
| `base64Encode`, `base64Decode` | [`dlmp.base64_encode`](../../resources/.types/dlmp.lua#dlmp.base64_encode) and `dlmp.base64_decode`; pass `true` for the URL-safe alphabet without padding. Decoding is strict and returns `nil, err` for invalid input |
| `hash`, `sha256` | [`dlmp.sha256`](../../resources/.types/dlmp.lua#dlmp.sha256) for `hash("sha256", data)` and `sha256(data)`, [`dlmp.hmac_sha256(key, data)`](../../resources/.types/dlmp.lua#dlmp.hmac_sha256) for `hash("hmac", data, { algorithm = "sha256", key = key })`. Both return lowercase hex, or the raw bytes; MTA's `sha256` returns uppercase hex, so call `:upper()` on the result to compare it with hashes stored from it. A password hash stored with `sha256` or `hash("sha256")` is checked by [`dlmp.verify_legacy_password`](../../resources/.types/dlmp.lua#dlmp.verify_legacy_password) with `scheme = "sha256"`. MD5, SHA-1, SHA-224, SHA-384 and SHA-512 are not available |
| `md5`, `teaEncode`, `teaDecode`, `encodeString`, `decodeString`, `generateKeyPair` | none for MD5: `dlmp.sha256` for a checksum, and [`dlmp.verify_legacy_password`](../../resources/.types/dlmp.lua#dlmp.verify_legacy_password) with `scheme = "md5"` for a password hash stored with `md5`; `dlmp.seal` and `dlmp.unseal` for a token the server reads back, `dlmp.random_token` for a secret |
| `fileGetContents`, `fileOpen`, `fileRead`, `fileClose`, `fileExists`, `fileGetSize`, `fileGetPos`, `fileSetPos`, `fileIsEOF`, `fileGetHash`, `pathIsFile` | [`dlmp.read_file`](../../resources/.types/dlmp.lua#dlmp.read_file)`(path)` returns a whole file of the resource's own folder as a string, or `nil, err` for a missing file, a file over 4 MiB or a path outside the folder ([Data files](../scripting/resources.md#data-files)). There is no file handle: `#text` is the size, `text:sub(i, j)` reads a range, and `dlmp.sha256(text)` is `fileGetHash(file, "sha256")`. The path is relative to the folder, without `:` or `..`, so `":other_resource/file"` has no equivalent |
| `fileCreate`, `fileWrite`, `fileFlush`, `fileDelete`, `fileRename`, `fileCopy`, `fileGetPath`, `pathIsDirectory`, `pathListDir` | none: a resource writes no files; keep data in `dlmp.db` and maps with `dlmp.save_map` |
| `xmlLoadFile`, `xmlLoadString`, `xmlCreateFile`, `xmlSaveFile`, `xmlUnloadFile`, `xmlCopyFile`, `xmlCreateChild`, `xmlDestroyNode`, `xmlFindChild`, `xmlNodeGetAttribute`, `xmlNodeGetAttributes`, `xmlNodeSetAttribute`, `xmlNodeGetChildren`, `xmlNodeGetName`, `xmlNodeSetName`, `xmlNodeGetParent`, `xmlNodeGetValue`, `xmlNodeSetValue` | none: there is no XML parser; ship the data as JSON and read it with [`dlmp.read_file`](../../resources/.types/dlmp.lua#dlmp.read_file) and `dlmp.json.decode` |
| `print` | `print` |
| `getProcessMemoryStats`, `debugSleep`, `isOOPEnabled`, `ref`, `deref`, `private`, `resident`, `shared`, `virtual` | none |

## Deprecated names

MTA keeps old names as aliases; they map like the current ones above.

| MTA | Current name |
|---|---|
| `getPlayerOccupiedVehicle`, `getPlayerOccupiedVehicleSeat`, `isPlayerInVehicle`, `removePlayerFromVehicle`, `warpPlayerIntoVehicle` | `getPedOccupiedVehicle`, `getPedOccupiedVehicleSeat`, `isPedInVehicle`, `removePedFromVehicle`, `warpPedIntoVehicle` |
| `getPlayerSkin`, `setPlayerSkin`, `getPedSkin`, `setPedSkin`, `getVehicleModel`, `setVehicleModel`, `getObjectModel`, `setObjectModel`, `getVehicleID` | `getElementModel`, `setElementModel` |
| `getPlayerArmor`, `setPlayerArmor`, `getPlayerStat`, `setPlayerStat`, `getPlayerGravity`, `setPlayerGravity`, `getPlayerFightingStyle`, `setPlayerFightingStyle`, `getPlayerRotation`, `setPlayerRotation`, `getPlayerTarget`, `getPlayerContactElement` | the `Ped` forms |
| `getPlayerWeapon`, `getPlayerWeaponSlot`, `setPlayerWeaponSlot`, `getPlayerTotalAmmo`, `getPlayerAmmoInClip` | `getPedWeapon`, `getPedWeaponSlot`, `setPedWeaponSlot`, `getPedTotalAmmo`, `getPedAmmoInClip` |
| `isPlayerDead`, `isPlayerDucked`, `isPlayerOnGround`, `isPlayerInWater`, `isPedInWater`, `isPlayerChoking`, `setPlayerChoking`, `killPlayer` | `isPedDead`, `isPedDucked`, `isPedOnGround`, `isElementInWater`, `isPedChoking`, `setPedChoking`, `killPed` |
| `doesPlayerHaveJetPack`, `doesPedHaveJetPack`, `givePlayerJetPack`, `givePedJetPack`, `removePlayerJetPack`, `removePedJetPack` | `isPedWearingJetpack`, `setPedWearingJetpack` |
| `getPlayerClothes`, `addPlayerClothes`, `removePlayerClothes` | `getPedClothes`, `addPedClothes`, `removePedClothes` |
| `getClientName`, `setClientName`, `getClientIP`, `getClientAccount` | `getPlayerName`, `setPlayerName`, `getPlayerIP`, `getPlayerAccount` |
| `getVehicleIDFromName`, `getVehicleNameFromID` | `getVehicleModelFromName`, `getVehicleNameFromModel` |
| `attachElementToElement`, `detachElementFromElement` | `attachElements`, `detachElements` |
| `xmlCreateSubNode`, `xmlFindSubNode`, `xmlNodeGetSubNodes` | `xmlCreateChild`, `xmlFindChild`, `xmlNodeGetChildren` |
| `setPlayerDiscordJoinParams` | none |
