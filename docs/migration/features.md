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
| Performance statistics | Available | The console's `perf` command and a periodic log line: step times, traffic, and the Lua time of each resource with the slowest calls ([Performance report](../server/README.md#performance-report)). |
| Accounts and login | Available | The bundled `accounts` resource keeps one profile per launcher installation: [Configuration](../server/configuration.md). |
| Admin rights (ACL) | Not yet | A game mode keeps its own rights, for example by account id in its database. |
| Kicks, bans, server password | Available | [`player:kick`](../../resources/.types/dlmp.lua#Player:kick), [`dlmp.ban_player`](../../resources/.types/dlmp.lua#dlmp.ban_player), [`dlmp.set_server_password`](../../resources/.types/dlmp.lua#dlmp.set_server_password). |
| Server list | Available | Players find servers in the launcher's server list; the server's `name` is set in [Configuration](../server/configuration.md). |

## Players

| System | Status | Notes |
|---|---|---|
| Spawn, health, armor, money, skin | Available | Server-owned state: setters change the server's value and clients follow it. [`player:spawn`](../../resources/.types/dlmp.lua#Player:spawn), [`player:set_health`](../../resources/.types/dlmp.lua#Player:set_health). |
| Class selection | Not yet | Choose the skin and the place yourself, for example in a dialog, then call `player:spawn`. |
| Player character clothing | Available | The player character (skin 0) wears an item per body slot, from the game's [clothing catalog](../catalog/clothing.md) or declared by a resource as a skinned glb; players and actors, kept across skin changes and respawns, as MTA's `addPedClothes` ([ADR 0086](../adr/0086-cj-clothing.md), [`Player:wear_clothes`](../../resources/.types/dlmp.lua#Player:wear_clothes), [Clothing items](../scripting/resources.md#clothing-items)). |
| Position, virtual worlds, interiors | Available | [`player:teleport`](../../resources/.types/dlmp.lua#Player:teleport), [`player:set_virtual_world`](../../resources/.types/dlmp.lua#Player:set_virtual_world). |
| Teams and friendly fire | Available | [`dlmp.create_team`](../../resources/.types/dlmp.lua#dlmp.create_team). |
| Nametags, colors, chat bubbles | Available | Per viewer as well: [`player:set_nametag_visible_for`](../../resources/.types/dlmp.lua#Player:set_nametag_visible_for). |
| Animations, walking and fighting styles | Available | [Animation catalog](../catalog/animations.md), [walking styles](../catalog/walking-styles.md). |
| Animations of resources | Available | A resource ships blocks of character animations as IFP files, plays them on players and actors with `apply_animation` and replaces a game clip on one player or actor, as MTA's `engineLoadIFP` and `engineReplaceAnimation` do per client, but set by the server so every player sees it ([ADR 0088](../adr/0088-resource-animations.md), [Character animations](../scripting/resources.md#character-animations)). |
| Special actions, stats, weapon skills | Available | [`player:set_special_action`](../../resources/.types/dlmp.lua#Player:set_special_action), [`player:set_stat`](../../resources/.types/dlmp.lua#Player:set_stat). |
| Gravity | Available | Per virtual world and interior, for every vehicle, object and actor there and for the bodies of players without their own: [`dlmp.set_world_gravity`](../../resources/.types/dlmp.lua#dlmp.set_world_gravity), [ADR 0093](../adr/0093-world-gravity-by-world-scope.md). A vehicle falls the same way whoever drives or syncs it. Per player, for the player's own body only: [`player:set_gravity`](../../resources/.types/dlmp.lua#Player:set_gravity). A gravity vector per vehicle, to drive on walls, is not covered. |
| Keys | Available | `player_key_change`, and actions with their own keys: [`dlmp.register_action`](../../resources/.types/dlmp.lua#dlmp.register_action). |
| Camera and spectating players and vehicles | Available | [`player:set_camera`](../../resources/.types/dlmp.lua#Player:set_camera), [`player:spectate`](../../resources/.types/dlmp.lua#Player:spectate). |
| Player list (scoreboard) | Partial | Built in; [`dlmp.set_player_list_scope`](../../resources/.types/dlmp.lua#dlmp.set_player_list_scope) limits whom it shows. It shows each player's ping, which the theme's `show_player_list_ping` hides. It has no score column. |

## Weapons and damage

| System | Status | Notes |
|---|---|---|
| Weapons and ammo | Available | Server-owned inventory: [`player:give_weapon`](../../resources/.types/dlmp.lua#Player:give_weapon). [Weapon catalog](../catalog/weapons.md). |
| Weapon properties and damage | Available | [`dlmp.set_weapon_property`](../../resources/.types/dlmp.lua#dlmp.set_weapon_property), [`dlmp.set_damage_multiplier`](../../resources/.types/dlmp.lua#dlmp.set_damage_multiplier), `player_damage` and `player_death` with the killer and the cause. |
| Explosions and fire | Available | [`dlmp.create_explosion`](../../resources/.types/dlmp.lua#dlmp.create_explosion), [`dlmp.create_fire`](../../resources/.types/dlmp.lua#dlmp.create_fire). |

## Vehicles

| System | Status | Notes |
|---|---|---|
| Vehicles | Available | Create, seat players, colors, extras (the same on every client, where each SA:MP client picks its own), paintjobs, components, plates, health and damage, doors, locks, engine, lights, alarm, siren, handling, nitro: [`dlmp.create_vehicle`](../../resources/.types/dlmp.lua#dlmp.create_vehicle). [Vehicle catalog](../catalog/vehicles.md). |
| Vehicle wheel contact | Available | Which wheels of a vehicle are on the ground, from the player driving or syncing it, for drift, jump and landing rules on the server: [`Vehicle:wheels_on_ground`](../../resources/.types/dlmp.lua#Vehicle:wheels_on_ground) ([ADR 0090](../adr/0090-vehicle-wheel-contact.md)). |
| Advanced vehicle handling | Available | Drive type, suspension upper and lower limits, front/rear suspension bias, anti-dive and rear-wheel steering of one vehicle, as MTA's `setVehicleHandling` sets them: [`dlmp.set_vehicle_handling`](../../resources/.types/dlmp.lua#dlmp.set_vehicle_handling) ([ADR 0089](../adr/0089-advanced-vehicle-handling.md)). |
| Changing an element's model | Available | An object or a vehicle takes another model in place, as MTA's `setElementModel` does: same id, place and attachments; a vehicle keeps its speed and the occupants of the seats the new model has, and the server drops what the new model cannot take (parts, paintjob, seats, links): [`dlmp.set_vehicle_model`](../../resources/.types/dlmp.lua#dlmp.set_vehicle_model), [`Object:set_model`](../../resources/.types/dlmp.lua#Object:set_model) ([ADR 0105](../adr/0105-changing-the-model-of-an-object-or-a-vehicle.md)). |
| Vehicle handling profiles | Available | A handling profile for every vehicle of a model, as MTA's `setModelHandling` gives, with the latest resource's profile applying and a stopped resource's profile replaced by the one set before; a whole profile on one vehicle in one call: [`dlmp.set_model_handling`](../../resources/.types/dlmp.lua#dlmp.set_model_handling), [`dlmp.set_vehicle_handling`](../../resources/.types/dlmp.lua#dlmp.set_vehicle_handling) ([ADR 0091](../adr/0091-model-handling-profiles.md)). |
| Trailers, trains, RC vehicles, winch and magnet | Available | [`dlmp.attach_trailer`](../../resources/.types/dlmp.lua#dlmp.attach_trailer), [`dlmp.set_train_speed`](../../resources/.types/dlmp.lua#dlmp.set_train_speed), [`dlmp.set_remote_vehicle`](../../resources/.types/dlmp.lua#dlmp.set_remote_vehicle), [`dlmp.set_vehicle_winch`](../../resources/.types/dlmp.lua#dlmp.set_vehicle_winch). |

## World

| System | Status | Notes |
|---|---|---|
| Objects | Available | Create, move, attach to players, bones, vehicles and objects, show to one player, break by the game mode, turn collision off for every player ([`Object:set_collision`](../../resources/.types/dlmp.lua#Object:set_collision)), report the object a shot hits; streamed by the server: [`dlmp.create_object`](../../resources/.types/dlmp.lua#dlmp.create_object). |
| Object scale | Available | One size on all three axes, 0.1 to 10 times the model's, its collision included: players stand on a scaled object and shots stop at it. Models with a damaged look or a time of day and resource models keep their size; up to 256 models at other sizes in the world at once: [`Object:set_scale`](../../resources/.types/dlmp.lua#Object:set_scale). |
| Object materials | Available | Per object and material slot: a color that tints the slot's material, the material of a slot of another object model, or both; other objects of the model keep its look. Text on a material is not planned; up to 64 source models in the world at once: [`Object:set_material`](../../resources/.types/dlmp.lua#Object:set_material). |
| Removing the game's buildings | Available | By model (or every model) within a sphere, in a virtual world and interior: the look and the collision go for the players there, removals add up and come back when destroyed or when their resource stops; also in map documents. From about 0.5 km away the game draws the area from prebuilt meshes that still show the building: [`dlmp.remove_buildings`](../../resources/.types/dlmp.lua#dlmp.remove_buildings), [ADR 0071](../adr/0071-building-removal-by-world-scope.md). |
| Custom models | Available | A resource ships object models as glTF binary files with an optional COL3 collision; the server checks and compiles them, a server runs up to 3739 of them and each player loads the ones shown to them; objects of them draw and collide like the game's own; map documents name them `resource/model` and the Studio's library offers them with previews ([ADR 0074](../adr/0074-resource-models.md), [`dlmp.get_model`](../../resources/.types/dlmp.lua#dlmp.get_model)). Materials follow glTF's metallic-roughness model with normal maps, emission and transparency, drawn on the file's own normals and tangents, or MikkTSpace tangents where it has none, so a normal map baked in Blender lights as it did there; the server compresses every image with its mipmaps, as a TXD carries them, so detailed images do not shimmer at a distance and take a third of the memory, and models that use the same image, as MTA's models of one TXD do, download and hold it once without declaring anything ([ADR 0074](../adr/0074-resource-models.md)). Vehicle models from glTF files of named frames play as a game vehicle of any kind they name as their base, with every feature the game ties to the base's model number (a siren, a turret, a weapon, a moving part, a hitch): each player sees and collides with the resource's look, the server applies the base's rules ([ADR 0079](../adr/0079-resource-vehicles.md)); a part of the model breaks into its own damaged look, its paint and body draw the author's images under the vehicle's colors or the game's shared vehicle textures by name, its number plate shows the plate text the server sets, it has paintjobs of its own, and the base's tuning parts go on its tuning points ([ADR 0079](../adr/0079-resource-vehicles.md), [Vehicle models](../scripting/resources.md#vehicle-models)). Ped models (skins) from skinned glTF files on the game's ped bones play as a game skin they name as their base: players and actors wear them with `player:set_skin` and `dlmp.create_actor`, the game animates them and finds the hit body parts on their skeleton, a node `<weapon model>_socket` under the right hand seats that weapon where the author put it, and a stopped resource dresses their wearers in the base ([ADR 0080](../adr/0080-resource-peds.md), [Ped models](../scripting/resources.md#ped-models)); unlike MTA's `engineRequestModel("ped")` and `engineReplaceModel`, the server numbers them, so every player sees the same skin. A DFF with its TXD and COL files becomes an object, vehicle or ped model with [`import-model`](model-import.md), which reports what it could not carry over. Object models break into a look of their own when the gamemode breaks them, show only at the hours they name and loop an animation of their parts, as MTA's damageable, timed and animated models do, and throw pieces of their own that fall to the ground for a few seconds ([ADR 0083](../adr/0083-breakable-timed-animated-resource-models.md), [Broken looks, hours and moving parts](../scripting/resources.md#broken-looks-hours-and-moving-parts)). Edited models of a running resource go in place from the console, a script or the Studio, under the same numbers and with every object, vehicle and wearer standing, where an MTA client script loads the files and replaces the model again ([ADR 0074](../adr/0074-resource-models.md), [Reloading models](../scripting/resources.md#reloading-models)). |
| Replacing the game's models | Available | A resource model in place of one of the game's object, vehicle, skin or weapon models for every player, its collision included, as MTA's `engineReplaceModel` and `engineReplaceCOL` do; declared per resource with `replaces` in `resource.toml`, and the replacement ends when the resource stops ([ADR 0081](../adr/0081-replacing-game-models.md), [Replacing the game's models](../scripting/resources.md#replacing-the-games-models)). Where an MTA client script turns a mod on for one player, a resource declares it for every player or for the chosen ones and any script shows or hides it per player with `player:show_replacement`, such as detailed cars on request or light models for a slow computer ([ADR 0081](../adr/0081-replacing-game-models.md), [Looks for some players](../scripting/resources.md#looks-for-some-players)). |
| Retexturing the game's models | Available | A resource gives a texture of a game model an image of its own for every player, as MTA's `engineImportTXD` does, but for the model it names rather than for every model that shares the texture: objects and map props, weapons, vehicles and skins, a ped's clothes with every variant; [`dlmp.model_textures`](../../resources/.types/dlmp.lua#dlmp.model_textures) returns the textures a model draws, as MTA's `engineGetModelTextureNames` does, and [`dlmp.model_texture_size`](../../resources/.types/dlmp.lua#dlmp.model_texture_size) their sizes; the [Textures](../catalog/textures.md) catalog lists both, and the Studio the names ([ADR 0082](../adr/0082-retexturing-game-models.md), [Retexturing the game's models](../scripting/resources.md#retexturing-the-games-models)); a script shows or hides a texture per player with `player:show_retexture` ([ADR 0081](../adr/0081-replacing-game-models.md)). |
| Textures of one entity | Available | One vehicle, player, actor or object draws an image or a screen of the resource in place of a texture of its model, as MTA's `engineApplyShaderToWorldTexture` does for an element, but set by the server so every player sees it; a vehicle's livery covers its body under its colors: [`vehicle:set_texture`](../../resources/.types/dlmp.lua#Vehicle:set_texture) ([ADR 0087](../adr/0087-entity-textures.md), [Textures of one entity](../scripting/resources.md#textures-of-one-entity)). |
| Surface effects | Available | A resource declares effects (a tint, a glow, transparency, a moving or rescaled texture, an image over a part of the texture that keeps the rest of it) and puts them on a texture of a game model for every player, or on one vehicle, player, actor or object with [`set_effect`](../../resources/.types/dlmp.lua#Object:set_effect); [`dlmp.set_effect`](../../resources/.types/dlmp.lua#dlmp.set_effect) changes their values for every player over a duration, and a player who joins later sees the latest. An effect draws over the image a surface shows. Effects and images name textures by name or by a pattern such as `*road*`, of one game model or of every model and the map's buildings ([Texture name patterns](../scripting/resources.md#texture-name-patterns)). MTA's shaders applied with `engineApplyShaderToWorldTexture` map to these; scripts cannot write shaders of their own, since the game's build cannot compile them ([ADR 0107](../adr/0107-surface-effects.md), [Effects on surfaces](../scripting/resources.md#effects-on-surfaces), the `model_showcase` resource). |
| Pages on surfaces | Available | A web page of the resource, fed with snapshots from the server and animating on its own, drawn on a texture of an object, a vehicle, a player, an actor or a game model: scoreboards, screens and billboards, where MTA draws render targets and browsers from client scripts. Each player's client renders the four nearest pages, keeps the last frame of the others and leaves every surface its own look without a browser ([ADR 0108](../adr/0108-pages-and-cameras-on-surfaces.md), [Screens](../scripting/resources.md#screens), the `screen_showcase` resource). |
| Camera views on surfaces | Available | The view of a camera the resource places, drawn on a surface as a page is: security monitors and replay screens. Each player's client renders the two nearest cameras of its world and interior, by turns when there are two, and keeps the last view of the others ([ADR 0108](../adr/0108-pages-and-cameras-on-surfaces.md), [`dlmp.set_screen_camera`](../../resources/.types/dlmp.lua#dlmp.set_screen_camera), [Screens](../scripting/resources.md#screens), the `screen_showcase` resource). |
| Model draw distance | Available | How far away the game's object models and resource object models draw, 1 to 750 m, farther or closer than the game's own, as MTA's `engineSetModelLODDistance` sets: one distance per model for every player, held by one resource and given back with its stop; the game's buildings draw no further than the detailed map: [`dlmp.set_model_draw_distance`](../../resources/.types/dlmp.lua#dlmp.set_model_draw_distance), [`dlmp.reset_model_draw_distance`](../../resources/.types/dlmp.lua#dlmp.reset_model_draw_distance) ([ADR 0085](../adr/0085-model-draw-distance.md)). |
| Model levels of detail | Available | Coarser meshes an author puts in a resource object, vehicle or ped model's glb (`lod1` to `lod3`) draw at a distance in place of the full mesh, from distances the model declares or the server derives from its size, the same at any draw distance setting and window shape ([ADR 0074](../adr/0074-resource-models.md), [Levels of detail](../scripting/resources.md#levels-of-detail), the `model_showcase` resource). A ped animates and takes hits, and a vehicle's parts move and break, at every level. MTA's `setLowLODElement` has no counterpart: the levels belong to the model, so every object of it has them. |
| Model hours | Available | The hours of the day the objects of a timed game model or of a resource model with `hours` are drawn between, as MTA's `engineSetModelVisibleTime` sets, for every player: the latest call of any resource applies, and a reset or the resource's stop brings back the hours set before; the game's map buildings keep their own look by the time of day: [`dlmp.set_model_hours`](../../resources/.types/dlmp.lua#dlmp.set_model_hours), [`dlmp.reset_model_hours`](../../resources/.types/dlmp.lua#dlmp.reset_model_hours) ([ADR 0104](../adr/0104-hours-of-time-models.md)). |
| Model physics | Available | The physical properties of a game object model that the game moves (mass, turn mass, air resistance, elasticity, how deep it floats, how hard a hit must be to uproot it, the damage a collision does, or fixed in place), as MTA's `engineSetObjectGroupPhysicalProperty` sets them for a group of models, for every player and per model: the objects of the map take them, the latest call of any resource applies, and a reset or the resource's stop brings back the properties set before; the server's own objects stay fixed: [`dlmp.set_model_physics`](../../resources/.types/dlmp.lua#dlmp.set_model_physics), [`dlmp.reset_model_physics`](../../resources/.types/dlmp.lua#dlmp.reset_model_physics) ([ADR 0109](../adr/0109-physical-properties-of-game-object-models.md)). |
| Collision surfaces | Available | A resource model's manifest maps the materials of its glb to the game surfaces its collision is made of, as a COL file names them: a wooden wall throws wood chips when shot and bullets pass a chain-link fence ([ADR 0110](../adr/0110-collision-surfaces-and-surface-properties.md), [Models](../scripting/resources.md#models), the [catalog of surfaces](../catalog/surfaces.md)). |
| Surface properties | Available | A resource sets the properties of a game surface for every player: how tyres hold it and lose grip in the rain, the marks they leave, the effect of bullets, whether bullets or the camera pass, steep slopes and climbing, as MTA's `engineSetSurfaceProperties` does on one client; stopping the resource gives the game's back ([ADR 0110](../adr/0110-collision-surfaces-and-surface-properties.md), [Surface properties](../scripting/resources.md#surface-properties), `/planks` of the `model_showcase` resource). |
| Model drawing flags | Not planned | SA DE draws a model by its materials, and MTA's drawing flags of a model do not change it: a resource model's glb materials choose translucency, cut-outs and two faces, and surface effects change a game model's look. |
| Water level | Available | The sea within the map, per virtual world and interior, look and gameplay alike: players swim, drown and float boats at the new height, and a lower sea leaves its bed dry. The latest level set for a world applies; resetting it or stopping its resource brings back the one before. Lakes, rivers, pools, the sea beyond the map's edge, new water areas and waves are not covered: [`dlmp.set_sea_level`](../../resources/.types/dlmp.lua#dlmp.set_sea_level), [ADR 0072](../adr/0072-sea-level-by-world-scope.md). |
| Visual effects | Partial | Preset effects of the game: smoke, a small puff of smoke, a signal flare, blowing sand and two water jets, at a point or on a player or vehicle, for a set time or until destroyed; streamed by the server. Purely visual: no damage, fire or collision. Sparks, explosions, fire and custom effects are not covered: [`dlmp.create_effect`](../../resources/.types/dlmp.lua#dlmp.create_effect). |
| Pickups, 3D text labels, map icons | Available | [`dlmp.create_pickup`](../../resources/.types/dlmp.lua#dlmp.create_pickup), [`dlmp.create_label`](../../resources/.types/dlmp.lua#dlmp.create_label), [`dlmp.create_blip`](../../resources/.types/dlmp.lua#dlmp.create_blip). |
| Checkpoints | Done | Normal, race and air checkpoints of one player: [`dlmp.create_checkpoint`](../../resources/.types/dlmp.lua#dlmp.create_checkpoint). MTA markers of type cylinder, arrow, ring and corona, seen by everyone in a world or by one player: [`dlmp.create_world_marker`](../../resources/.types/dlmp.lua#dlmp.create_world_marker). |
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
| Sounds and audio streams | Partial | The game's sounds by id ([sound catalog](../catalog/sounds.md)) at a point or on an entity, one audio stream per player by URL ([`player:play_audio_stream`](../../resources/.types/dlmp.lua#Player:play_audio_stream)) and audio streams placed in the world or on a player, vehicle, object or actor that everyone near hears ([`dlmp.create_sound`](../../resources/.types/dlmp.lua#dlmp.create_sound)); a player hears the 4 nearest. No pause, seek, volume change or sound effects. |
| Voice chat | Available | Built in, by distance and in channels: [Configuration](../server/configuration.md), [`dlmp.create_voice_channel`](../../resources/.types/dlmp.lua#dlmp.create_voice_channel). |
| Discord Rich Presence | Partial | The launcher shows the server, its game mode and the time played; a game mode cannot set the status yet. |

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
