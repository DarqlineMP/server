# Feature status

This page shows which systems of SA:MP, open.mp and MTA: San Andreas DarqlineMP has. It lists systems, not single
functions: the [SA:MP and open.mp](samp.md) and [MTA](mta.md) mappings name the calls. DarqlineMP is in alpha, and
planned items have no dates. [What DarqlineMP adds](#what-darqlinemp-adds) lists what is built in beyond them.

| Status | Meaning |
|---|---|
| Available | In the current release. |
| Partial | Available, with the gap named in the notes. |
| Planned | Accepted for development; no date yet. |
| Not yet | Not available and not planned yet. |
| Not planned | Will not be added; the notes say why. |

## Scripting and the server

| System | Status | Notes |
|---|---|---|
| Server-side scripts | Available | Lua 5.4 [resources](../scripting/resources.md) with a manifest, [events, commands and timers](../scripting/events.md). |
| Calls between resources | Available | A resource's exports, called through [`dlmp.import`](../../resources/.types/dlmp.lua#dlmp.import). |
| Client-side scripts | Not yet | Game modes run on the server, and interfaces use the built-in dialogs, menus and HUD widgets or a [view](../guides/views.md) ([ADR 0049](../adr/0049-resource-client-files-and-views.md)). Client-side scripting is considered when game modes need what these tools cannot do. |
| Pawn scripts, script compatibility | Not planned | Game modes are ported, not loaded unchanged: see [Moving a game mode](README.md). |
| Native plugins and modules | Not planned | Resources run in a [sandbox](../scripting/errors-and-sandbox.md); storage, commands and dialogs are built in. |
| Database | Available | Each resource has its own database in the server's SQLite, PostgreSQL, MySQL or MariaDB storage; a call is queued and answers in a callback or, inside a task, as the result of an `_await` call: [Storing data](../guides/storage.md). |
| PostgreSQL | Available | Versions 16 to 18, chosen in [`server.toml`](../server/configuration.md#storage-on-postgresql); each resource gets a schema and roles of its own. |
| MySQL and MariaDB | Available | MySQL 8.4 and 9.7, MariaDB 10.11 to 12.3, chosen in [`server.toml`](../server/configuration.md#storage-on-mysql-and-mariadb); each resource gets a database and users of its own. Other servers of the MySQL protocol are not supported. |
| Database calls with `await` | Available | [`dlmp.async`](../../resources/.types/dlmp.lua#dlmp.async) starts a task the server resumes with each answer of [`dlmp.db.query_await`](../../resources/.types/dlmp.lua#DlmpDb.query_await) and the other `_await` calls ([ADR 0068](../adr/0068-lua-tasks.md)). |
| HTTP requests from resources | Available | HTTPS to public addresses through [`dlmp.http.request`](../../resources/.types/dlmp.lua#DlmpHttp.request), answered in a callback or a task ([ADR 0076](../adr/0076-outbound-https-from-resources.md)). |
| Remote console | Available | [Remote console](../server/remote-console.md). |
| Accounts and login | Available | The bundled `accounts` resource keeps one profile per launcher installation: [Configuration](../server/configuration.md). |
| Admin rights (ACL) | Not yet | A game mode keeps its own rights, for example by account id in its database. |
| Kicks, bans, server password | Available | [`player:kick`](../../resources/.types/dlmp.lua#Player:kick), [`dlmp.ban_player`](../../resources/.types/dlmp.lua#dlmp.ban_player), [`dlmp.set_server_password`](../../resources/.types/dlmp.lua#dlmp.set_server_password). |
| Server list | Available | Players find servers in the launcher's server list; the server's `name` is set in [Configuration](../server/configuration.md). |

## Players

| System | Status | Notes |
|---|---|---|
| Spawn, health, armor, money, skin | Available | Server-owned state: setters change the server's value and clients follow it. [`player:spawn`](../../resources/.types/dlmp.lua#Player:spawn), [`player:set_health`](../../resources/.types/dlmp.lua#Player:set_health). |
| Class selection | Not yet | Choose the skin and the place yourself, for example in a dialog, then call `player:spawn`. |
| Position, virtual worlds, interiors | Available | [`player:teleport`](../../resources/.types/dlmp.lua#Player:teleport), [`player:set_virtual_world`](../../resources/.types/dlmp.lua#Player:set_virtual_world). |
| Teams and friendly fire | Available | [`dlmp.create_team`](../../resources/.types/dlmp.lua#dlmp.create_team). |
| Nametags, colors, chat bubbles | Available | Per viewer as well: [`player:set_nametag_visible_for`](../../resources/.types/dlmp.lua#Player:set_nametag_visible_for). |
| Animations, walking and fighting styles | Available | [Animation catalog](../catalog/animations.md), [walking styles](../catalog/walking-styles.md). |
| Special actions, stats, weapon skills | Available | [`player:set_special_action`](../../resources/.types/dlmp.lua#Player:set_special_action), [`player:set_stat`](../../resources/.types/dlmp.lua#Player:set_stat). |
| Gravity | Partial | Per player, for the player's own body: [`player:set_gravity`](../../resources/.types/dlmp.lua#Player:set_gravity). Vehicles keep the game's gravity. |
| Keys | Available | `player_key_change`, and actions with their own keys: [`dlmp.register_action`](../../resources/.types/dlmp.lua#dlmp.register_action). |
| Camera and spectating players and vehicles | Available | [`player:set_camera`](../../resources/.types/dlmp.lua#Player:set_camera), [`player:spectate`](../../resources/.types/dlmp.lua#Player:spectate). |
| Player list (scoreboard) | Partial | Built in; [`dlmp.set_player_list_scope`](../../resources/.types/dlmp.lua#dlmp.set_player_list_scope) limits whom it shows. It has no score column. |

## Weapons and damage

| System | Status | Notes |
|---|---|---|
| Weapons and ammo | Available | Server-owned inventory: [`player:give_weapon`](../../resources/.types/dlmp.lua#Player:give_weapon). [Weapon catalog](../catalog/weapons.md). |
| Weapon properties and damage | Available | [`dlmp.set_weapon_property`](../../resources/.types/dlmp.lua#dlmp.set_weapon_property), [`dlmp.set_damage_multiplier`](../../resources/.types/dlmp.lua#dlmp.set_damage_multiplier), `player_damage` and `player_death` with the killer and the cause. |
| Explosions and fire | Available | [`dlmp.create_explosion`](../../resources/.types/dlmp.lua#dlmp.create_explosion), [`dlmp.create_fire`](../../resources/.types/dlmp.lua#dlmp.create_fire). |

## Vehicles

| System | Status | Notes |
|---|---|---|
| Vehicles | Available | Create, seat players, colors, paintjobs, components, plates, health and damage, doors, locks, engine, lights, alarm, siren, handling, nitro: [`dlmp.create_vehicle`](../../resources/.types/dlmp.lua#dlmp.create_vehicle). [Vehicle catalog](../catalog/vehicles.md). |
| Trailers, trains, RC vehicles, winch and magnet | Available | [`dlmp.attach_trailer`](../../resources/.types/dlmp.lua#dlmp.attach_trailer), [`dlmp.set_train_speed`](../../resources/.types/dlmp.lua#dlmp.set_train_speed), [`dlmp.set_remote_vehicle`](../../resources/.types/dlmp.lua#dlmp.set_remote_vehicle), [`dlmp.set_vehicle_winch`](../../resources/.types/dlmp.lua#dlmp.set_vehicle_winch). |

## World

| System | Status | Notes |
|---|---|---|
| Objects | Available | Create, move, attach to players, bones, vehicles and objects, show to one player, break by the game mode, report the object a shot hits; streamed by the server: [`dlmp.create_object`](../../resources/.types/dlmp.lua#dlmp.create_object). |
| Object scale | Available | One size on all three axes, 0.1 to 10 times the model's, its collision included: players stand on a scaled object and shots stop at it. Models with a damaged look or a time of day and resource models keep their size; up to 256 models at other sizes in the world at once: [`Object:set_scale`](../../resources/.types/dlmp.lua#Object:set_scale). |
| Object materials | Available | Per object and material slot: a color that tints the slot's material, the material of a slot of another object model, or both; other objects of the model keep its look. Text on a material is not planned; up to 64 source models in the world at once: [`Object:set_material`](../../resources/.types/dlmp.lua#Object:set_material). |
| Removing the game's buildings | Available | By model (or every model) within a sphere, in a virtual world and interior: the look and the collision go for the players there, removals add up and come back when destroyed or when their resource stops; also in map documents. From about 0.5 km away the game draws the area from prebuilt meshes that still show the building: [`dlmp.remove_buildings`](../../resources/.types/dlmp.lua#dlmp.remove_buildings), [ADR 0071](../adr/0071-building-removal-by-world-scope.md). |
| Custom models | Partial | A resource ships object models as glTF binary files with an optional COL3 collision; the server checks and compiles them, a server runs up to 3739 of them and each player loads the ones shown to them; objects of them draw and collide like the game's own; map documents name them `resource/model` and the Studio's library offers them with previews ([ADR 0074](../adr/0074-resource-models.md), [ADR 0075](../adr/0075-resource-models-at-scale.md), [`dlmp.get_model`](../../resources/.types/dlmp.lua#dlmp.get_model)). Materials follow glTF's metallic-roughness model with normal maps, emission and transparency. Vehicle and ped models are planned. |
| Water level | Available | The sea within the map, per virtual world and interior, look and gameplay alike: players swim, drown and float boats at the new height, and a lower sea leaves its bed dry. The latest level set for a world applies; resetting it or stopping its resource brings back the one before. Lakes, rivers, pools, the sea beyond the map's edge, new water areas and waves are not covered: [`dlmp.set_sea_level`](../../resources/.types/dlmp.lua#dlmp.set_sea_level), [ADR 0072](../adr/0072-sea-level-by-world-scope.md). |
| Visual effects | Partial | Preset effects of the game: smoke, a small puff of smoke, a signal flare, blowing sand and two water jets, at a point or on a player or vehicle, for a set time or until destroyed; streamed by the server. Purely visual: no damage, fire or collision. Sparks, explosions, fire and custom effects are not covered: [`dlmp.create_effect`](../../resources/.types/dlmp.lua#dlmp.create_effect). |
| Pickups, 3D text labels, map icons | Available | [`dlmp.create_pickup`](../../resources/.types/dlmp.lua#dlmp.create_pickup), [`dlmp.create_label`](../../resources/.types/dlmp.lua#dlmp.create_label), [`dlmp.create_blip`](../../resources/.types/dlmp.lua#dlmp.create_blip). |
| Checkpoints | Partial | Normal, race and air checkpoints: [`dlmp.create_checkpoint`](../../resources/.types/dlmp.lua#dlmp.create_checkpoint). MTA markers other than checkpoints (cylinder, arrow, ring, corona) have no counterpart. |
| Gang zones, collision shapes | Available | [`dlmp.create_gang_zone`](../../resources/.types/dlmp.lua#dlmp.create_gang_zone), [`dlmp.create_colshape`](../../resources/.types/dlmp.lua#dlmp.create_colshape). |
| Time, weather, garages, world bounds | Available | [`dlmp.run_clock`](../../resources/.types/dlmp.lua#dlmp.run_clock), [`player:set_weather`](../../resources/.types/dlmp.lua#Player:set_weather), [`dlmp.set_garage_open`](../../resources/.types/dlmp.lua#dlmp.set_garage_open), [`player:set_world_bounds`](../../resources/.types/dlmp.lua#Player:set_world_bounds). |
| Actors | Partial | Characters that stand, play animations, aim a weapon and sit in vehicles: [`Actor`](../../resources/.types/dlmp.lua#Actor). An actor has no health, takes no damage, never fires and raises no hit events. |
| NPCs that move | Planned | Characters that walk through the world under the server's control. |
| NPC combat, driving and recordings | Not yet | |
| Map editor and map files | Available | The bundled `map_editor` resource edits maps in the game's built-in Studio: a library of the game's models and of the running resources' models with previews, placing under the cursor, the scene list and an inspector of typed fields, object sizes and material looks, building removals and preset effects. A game mode loads the maps with [`dlmp.load_map`](../../resources/.types/dlmp.lua#dlmp.load_map) ([ADR 0043](../adr/0043-edit-session-and-map-documents.md), [ADR 0073](../adr/0073-native-studio-driven-by-the-editing-resource.md)); another editing resource drives the same Studio with `dlmp.studio_state`, `studio_rows` and `studio_form`. SA:MP and MTA mappings become maps with [`import-map`](map-import.md). |
| Map logic without code | Available | A map document holds a scenario: variables, timers and "when, if, do, else" rules over the map's entities, which the server checks with the map. Objects, vehicles and pickups can wait to be created by [`Map:spawn`](../../resources/.types/dlmp.lua#Map:spawn). The game mode that loaded the map runs its scenario with [`Map:start_scenario`](../../resources/.types/dlmp.lua#Map:start_scenario), adds the players and hears the outcomes and signals. The `map_editor` Studio builds the rules on a Logic tab, picking what they name in the world, and plays the map in a world of its own; the `demo` heist is built this way: [Scenarios without code](../guides/scenarios.md), [Maps and scenarios](../scripting/maps.md), [ADR 0077](../adr/0077-map-scenarios-run-in-the-loading-resource.md). |

## Interface and sound

| System | Status | Notes |
|---|---|---|
| Chat and commands | Available | [Chat and commands](../guides/chat-and-commands.md). |
| Dialogs, menus, tables | Available | [Dialogs and the HUD](../guides/dialogs-and-hud.md). |
| Text draws, DX drawing | Not planned | There is no drawing API. HUD widgets replace common text draws: status lines, announcements, countdowns, progress, notifications, gauges, speedometer, kill feed ([Dialogs and the HUD](../guides/dialogs-and-hud.md)); a [view](../guides/views.md) draws a custom interface in HTML. |
| 3D model previews | Partial | A [view](../guides/views.md) draws the resource's own 3D models with WebGL from `.glb` client files. Previews of the game's own skins, vehicles and objects, as SA:MP preview text draws show them, are not available yet and would come as a built-in widget. |
| Custom interfaces (HTML) | Available | [Views](../guides/views.md): an HTML page of the resource, isolated from the game and the network. |
| The game's HUD | Available | Hide or redraw its components, themes: [`dlmp.set_game_hud_visible`](../../resources/.types/dlmp.lua#dlmp.set_game_hud_visible), [Theme editor](../theme-editor.md). |
| Sounds and audio streams | Partial | The game's sounds by id ([sound catalog](../catalog/sounds.md)) and one audio stream per player by URL: [`player:play_audio_stream`](../../resources/.types/dlmp.lua#Player:play_audio_stream). A sound cannot follow an element. |
| Voice chat | Available | Built in, by distance and in channels: [Configuration](../server/configuration.md), [`dlmp.create_voice_channel`](../../resources/.types/dlmp.lua#dlmp.create_voice_channel). |
| Discord Rich Presence | Planned | |

## What DarqlineMP adds

Built into DarqlineMP; a SA:MP or MTA server usually gets these from plugins and community resources, or not at all.

**Server authority**

- The server keeps health and armor and decides deaths; damage counts once the player who takes it confirms the hit
  ([ADR 0045](../adr/0045-server-vital-ledger.md)).
- A shot is checked against where its target was when the shooter fired
  ([ADR 0041](../adr/0041-shot-rewind-on-the-recipient.md)).
- The server owns every weapon inventory ([ADR 0024](../adr/0024-server-owned-weapon-inventory-reconciliation.md)).
- A refusable event is refused when its handler fails ([ADR 0038](../adr/0038-refusable-events-fail-closed.md)).

**Network**

- The game connection is encrypted and authenticated, with no fixed bytes that traffic filtering could recognize
  ([ADR 0066](../adr/0066-encrypted-game-connection.md)).
- Voice chat by distance and in team or radio channels, relayed by the server on the game port
  ([Configuration](../server/configuration.md), [ADR 0051](../adr/0051-server-relayed-voice-chat.md)).

**Game mode tools**

- HUD widgets, and a [theme editor](../theme-editor.md) for the built-in interface and the game's HUD:
  [Dialogs and the HUD](../guides/dialogs-and-hud.md).
- Dialogs with forms, tables and offers: [`dlmp.show_dialog`](../../resources/.types/dlmp.lua#dlmp.show_dialog),
  [`dlmp.show_table`](../../resources/.types/dlmp.lua#dlmp.show_table),
  [`dlmp.show_offer`](../../resources/.types/dlmp.lua#dlmp.show_offer).
- [Views](../guides/views.md): HTML pages of a resource, isolated from the game and the network.
- Actions with their own keys, which a player can bind to another key:
  [`dlmp.register_action`](../../resources/.types/dlmp.lua#dlmp.register_action).
- An in-game map editor; game modes load its maps with
  [`dlmp.load_map`](../../resources/.types/dlmp.lua#dlmp.load_map). Maps carry rules built in the editor without code:
  [Scenarios without code](../guides/scenarios.md).

**Resources**

- Each resource has its own database with migrations, in SQLite, PostgreSQL, MySQL or MariaDB:
  [Storing data](../guides/storage.md).
- Tasks wait for database answers and HTTPS requests with `await` instead of nesting callbacks:
  [`dlmp.async`](../../resources/.types/dlmp.lua#dlmp.async).
- Object models from glTF binary files, with metallic-roughness materials, checked and compiled by the server:
  [ADR 0074](../adr/0074-resource-models.md).
- Everything a resource creates is removed when it stops, so a reload starts clean:
  [Lifecycle](../scripting/resources.md#lifecycle).
- A handle never acts on a new player who got a reused id: [Handles after removal](../scripting/elements.md#handles-after-removal).
- Password hashing, TOTP codes and sealed tokens for sign-in:
  [`dlmp.hash_password`](../../resources/.types/dlmp.lua#dlmp.hash_password),
  [`dlmp.totp_verify`](../../resources/.types/dlmp.lua#dlmp.totp_verify), [`dlmp.seal`](../../resources/.types/dlmp.lua#dlmp.seal).

**Players and hosting**

- A server knows a player by their launcher installation, not by name, and can confirm a sign-in on its own website
  before the player joins ([Configuration](../server/configuration.md), [ADR 0055](../adr/0055-web-auth-assertion.md)).
- Players get the game client through a launcher with signed updates and find servers in its server list. A server runs
  from a release download, [Docker](../server/README.md#docker) or [Pterodactyl](../server/README.md#pterodactyl).
