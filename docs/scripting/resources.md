# Resources

A resource is a directory of Lua scripts and data that the server starts, stops and reloads as a unit.
It can provide a game mode, a shared library or an authentication service. Each resource runs in its own
Lua VM and owns its elements, event handlers, commands, timers and exports.

## Resource folder

Resources live in the `resources/` directory next to `server.toml`; the server reads it from its working directory and
refuses to start without it. Each subdirectory with a valid `resource.toml` is an installed resource, named after the
directory.

```text
resources/
  my_mode/
    resource.toml
    server.lua                       -- [server] scripts
    spawn.lua                        -- require("spawn")
    util/strings.lua                 -- require("util/strings")
    maps/arena.toml                  -- dlmp.load_map("arena")
    data/spawns.json                 -- dlmp.read_file("data/spawns.json")
    ui/index.html                    -- [client] files
    models/ramp.glb                  -- [models.ramp] mesh
    models/ramp.col                  -- [models.ramp] collision
    migrations/sqlite/001_init.sql   -- [storage.migrations] sqlite
    migrations/postgres/001_init.sql -- [storage.migrations] postgres
    migrations/mysql/001_init.sql    -- [storage.migrations] mysql, mariadb
```

A minimal resource is a manifest and one script:

```toml
name = "my_mode"
type = "gamemode"

[server]
scripts = ["server.lua"]
```

## Manifest

The resource fails to start if `resource.toml` contains unknown keys or sections, incorrect types or invalid values.

| Key | Type | Required | Rules |
|---|---|---|---|
| `name` | string | yes | Not empty, equal to the directory name. A resource with `[client]` files, `[models]` or `[storage]` needs a name of `[a-z0-9_-]`, 1..31 bytes. |
| `type` | string | yes | `"gamemode"` or `"library"`. The runtime treats both alike; the type tells a reader what the resource is for. |
| `[server] scripts` | array of strings | yes, not empty | Paths relative to the resource folder, with no absolute part, `.` or `..`. They run in this order in the resource's VM, sharing its globals. |
| `[server] exports` | array of strings | no | Names of global functions other resources may call (see [Calling other resources](#calling-other-resources)). Not empty, no duplicates. Each must name a function once the scripts have run, or the start fails. |
| `[server] dependencies` | array of strings | no | Resources that must be running before this one starts. Not empty, no duplicates, not the resource itself. |
| `[server] events` | array of strings | no | Events the resource raises for others (see [Events between resources](events.md#events-between-resources)). Names of `[a-z0-9_]`, 1..32 bytes, no duplicates. |
| `[server] rights` | array of strings | no | Rights the resource checks, which roles grant as `"<resource>:<right>"` (see [Roles and rights](../server/roles.md#rights)). Names of `[a-z0-9_]`, 1..32 bytes, no duplicates, up to 256; the resource needs a name of `[a-z0-9_-]`, 1..31 bytes. |
| `[client] files` | array of strings | no | Files the resource's views load on clients, and folders (`"ui/"`) of such files; see [Client files and views](#client-files-and-views). |
| `[client] hud`, `chat` | string, boolean | no | Set `hud` to an `.html` file listed in `[client] files`. Set `chat` to replace the built-in chat with that [HUD page](#hud-pages). `chat` requires `hud`. Up to 4 running resources can display HUD pages, and only one can replace chat. |
| `[models.<name>]` `mesh`, `collision`, `base`, `paintjobs`, `replaces`, `players`, `hours`, `surfaces` | string, string, integer, array of strings, integer, string, array of two integers, table of strings | no; `mesh` and `base` in each model | Object, vehicle and ped models the resource ships; see [Models](#models), [Vehicle models](#vehicle-models) and [Ped models](#ped-models). Up to 1024 models, each named `[a-z0-9_-]`, 1..31 bytes, with the resource's name and the model's together up to 57 bytes; paths as for scripts. `paintjobs` only for a vehicle model. `replaces` names a game model the model replaces; see [Replacing the game's models](#replacing-the-games-models). `players`, `"all"` (the default) or `"chosen"`, only with `replaces`; see [Looks for some players](#looks-for-some-players). `hours` only for an object model; see [Broken looks, hours and moving parts](#broken-looks-hours-and-moving-parts). `surfaces` only for an object model without `collision`; see [Models](#models). |
| `[textures.<name>]` `model`, `texture`, `image`, `screen`, `players` | integer, string, string, string, string | no; `model`, `texture` and either `image` or `screen` in each texture | Textures of the game's models the resource retextures; see [Retexturing the game's models](#retexturing-the-games-models). Up to 1024 textures, and 2048 among the running resources, each named `[a-z0-9_-]`, 1..31 bytes; `image` a path as for scripts, `screen` one of the resource's `[screens]`; `players` as for a model. |
| `[images.<name>]` `file` | string | no; `file` in each image | Images scripts give vehicles, players, actors and objects as their textures; see [Textures of one entity](#textures-of-one-entity). Up to 1024 images, and 4096 images and screens among the running resources, each named `[a-z0-9_-]`, 1..31 bytes; `file` a path as for scripts. |
| `[screens.<name>]` `page`, `camera`, `width`, `height` | string, boolean, integer, integer | no; `width`, `height` and either `page` or `camera = true` in each screen | Web pages of the resource and views of its cameras that surfaces show in place of a texture; see [Screens](#screens). Up to 32 screens, each named `[a-z0-9_-]`, 1..31 bytes and not as an image of the resource; `page` an `.html` file of `[client] files`; `width` and `height` 1..1024 pixels. |
| `[animations.<name>]` `file` | string | no; `file` in each block | Blocks of character animations scripts play on players and actors as `<resource>.<block>`; see [Character animations](#character-animations). Up to 16 blocks and 512 clips among the running resources, each named `[a-z0-9_-]` so that `<resource>.<block>` takes at most 31 bytes; `file` a path as for scripts. |
| `[settings.<name>]` `type`, `default`, `min`, `max`, `description` | string, as `type`, number, number, string | no; `type`, `default` and `description` in each setting | Values the operator sets in `server.toml`; see [Settings](#settings). Each named `[a-z0-9_]`, 1..32 bytes; `type` `"boolean"`, `"integer"`, `"number"` or `"string"`; `min` and `max` only for `integer` and `number`, with `default` within them; `description` not empty. |
| `[storage.migrations] sqlite`, `postgres`, `mysql`, `mariadb` | array of strings | with `[storage]`, at least one | Migration files of the resource's storage for each backend it supports, applied in order. Not empty, no duplicates, relative paths as for scripts. `mysql` and `mariadb` may list the same files. A resource without a list for the server's backend does not start. |

## Dependencies and start order

A dependency is a start-order contract, not a runtime lock:

- A resource starts only while every resource in its `dependencies` is running; otherwise the start fails and says
  which dependency is missing.
- The startup list is ordered so that dependencies start first; resources with no order between them keep the order of
  the list. A dependency that is not itself in the startup list, or a cycle, stops the server before anything starts.
- A dependency may be stopped or reloaded while its dependents run; the server logs a warning. Calls into it raise an
  error until it runs again.
- `dlmp.import` works only along a declared dependency, in either direction: a resource calls the resources it depends
  on and the running resources that depend on it, so a manifest names every pair of resources that call each other.
- A resource handles the [events](events.md#events-between-resources) of the resources it depends on, never of others.

## Modules: `require`

`require(name)` loads a Lua file of the same resource. It is not Lua's package system: there is no `package` table, no
search path, no C modules and no way to require another resource's files.

- `"spawn"` loads `spawn.lua`, `"util/strings"` loads `util/strings.lua`, relative to the resource folder. A segment
  uses only letters, digits, `_` and `-`; `/` separates directories. Names are case-sensitive, so match the file name
  exactly. There is no `init.lua` lookup and no dotted `a.b` form.
- The file must resolve inside the resource folder, also through symbolic links.
- A module runs once per VM; later calls return the cached value. A module that returns nothing is cached as `true`.
- A module that raises an error is not cached, and the error reaches the caller of `require`. A circular `require`
  (`a` -> `b` -> `a`) raises an error naming the chain.
- `require` works at load time and later from callbacks. Either way the module body runs as load-time code: it may
  register handlers, commands and timers, but a call that reads or changes the game raises an error. It gets a fresh
  [time limit](errors-and-sandbox.md#time-limit).
- A reload starts with an empty cache.

```lua
-- spawn.lua
local M = {}

function M.give_loadout(player)
    player:give_weapon(24, 100)
    player:set_armor(50)
end

return M
```

```lua
-- server.lua
local spawn = require("spawn")

dlmp.add_event_handler("player_spawn", dlmp.root, function(player)
    spawn.give_loadout(player)
end)
```

## Calling other resources

Resources share no Lua state. One resource calls another through the functions the callee lists in `[server] exports`
and the caller imports with `dlmp.import` ([ADR 0025](../adr/0025-resource-exports-and-reload.md),
[ADR 0027](../adr/0027-import-over-public-exports.md)).

- An export is a global function of the callee, looked up by name after its scripts ran. A function defined in a module
  becomes an export only when the main script makes it a global of that name.
- `dlmp.import(name)` raises an error unless `name` is in the caller's `[server] dependencies`, or is a running resource
  that lists the caller in its own `[server] dependencies`. It returns a proxy whose functions are looked up by name on
  each call, so the proxy keeps working across a reload of the callee.
- The second form lets a resource take plug-ins without listing them: a plug-in declares the dependency and calls in
  from its `resource_start` handler to announce itself, and the resource imports it by name at that point. While the
  plug-in's scripts load, it cannot be imported yet. Each call through such a proxy checks again that the plug-in runs
  and still declares the dependency.
- A call may come back: a plug-in calls the resource, which calls the plug-in within the same call. While its own call
  is still running, the callee can be entered again, so update state before calling out.
- A call into a resource that is not running, a name it does not export, or an error inside the callee raises an error
  at the call site; catch it with `pcall` where the caller can go on without the answer.
- Arguments and results are copied between the VMs. Only plain data crosses: `nil`, booleans, numbers, strings and
  tables of these, nested at most 16 levels deep and at most 64 MiB once copied, counting 16 bytes for each value and
  key and the bytes of each string. A table that several fields share is copied once for each of them. Functions,
  handles, cyclic tables and a copy past its size raise an error, so pass a player's `id()`, not the player.
- The callee runs with its own time limit, and `dlmp.this_resource` names the callee while it runs. Calls nested more
  than 16 deep raise an error, which also ends two resources calling each other without end; raised
  [events](events.md#events-between-resources) count toward the same depth.
- To announce news to resources it does not know, a resource raises an
  [event](events.md#events-between-resources) instead of calling each one.

```toml
[server]
scripts = ["server.lua"]
dependencies = ["accounts"]
```

```lua
local accounts = dlmp.import("accounts")

dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    local account = accounts.account_id(player:id())
    print(("player %d is account %s"):format(player:id(), tostring(account)))
end)
```

### Data on players and entities

There is no store of values on players, vehicles or other entities that any resource can read. A value that several
resources need, such as a player's faction or job, belongs to one resource:

- The owner keeps it in a table keyed by the handle's `id()` and drops the entry in its `player_disconnect` handler or
  when it destroys the entity.
- Readers get it through an export of the owner and list the owner in `[server] dependencies`. A reader that also
  works without the owner wraps the call in `pcall`: a call into a stopped resource fails.
- To let readers react to a change, the owner declares an [event](events.md#events-between-resources) and raises it
  with the new value, as `accounts` raises `login` and `logout`. A reader that needs the value often can keep its own
  copy from these events.

Stopping a resource removes its tables. Check the manifests to see which resources read data from each table.

## Client files and views

A view is a web page that a resource displays in the game. It renders data from the server and can request
only actions declared by the resource. The server decides whether to perform each action
([ADR 0049](../adr/0049-resource-client-files-and-views.md)).

- `[client] files` lists every file a client downloads: the files a page may load and the audio files the resource
  plays. A page cannot load an audio file; the resource plays it with `player:play_audio_stream` or `dlmp.create_sound`
  ([ADR 0095](../adr/0095-sounds-placed-in-the-world.md)). Paths, extensions and size limits are in
  [Resource client files](../protocol/resources.md#resource-client-files). The resource fails to start if a path is invalid,
  a file exceeds a limit or a link points [outside the resource directory](errors-and-sandbox.md#files-and-network).
- A trailing slash, as in `"ui/"`, includes every file under that directory. Keep only the files you want to send
  to clients. An unsupported extension or an uppercase letter in a filename prevents startup.
  The error identifies the offending file.
- The server reads and hashes the files when the resource starts and serves that snapshot until the resource stops,
  even if the files on disk change. Every start, a reload included, announces a new generation of the files to the
  players.
- `dlmp.open_view` opens a view for one player; the stop of the resource closes its views and withdraws its files.

[Building views](../guides/views.md) covers the page's side: its API, TypeScript and frameworks, and how to develop a
page in a browser.

### HUD pages

A [HUD page](../adr/0123-resource-hud-pages.md) displays a persistent overlay, such as a logo, a scoreboard
or counters above the radar. Each resource can declare one HUD page. Every client loads it as soon as the
resource files arrive. By default, the page leaves keyboard and mouse input to the game.

```toml
[client]
files = ["ui/"]
hud = "ui/hud.html"
```

**Visibility.** The page fills the screen and has a transparent background. Clients draw HUD pages in resource
startup order, above the game but below built-in HUD widgets, chat, views, dialogs and menus. If you replace
a built-in widget, hide it in the theme with `dlmp.set_ui_theme`.

The client hides HUD pages when the pause menu is open, when players hide the interface with F7 or when HUD
widgets are disabled. Focused pages remain visible with F7. A page with `chat = true` also remains visible
while chat input is open, except under the pause menu.

**Sending updates.** Use `dlmp.send_hud(topic, data)` to update all players or
`dlmp.send_hud(player, topic, data)` to update one player. The page receives the latest snapshot for each
topic through `darqlinemp.on`, including after a page reload.

- Each resource can publish up to 8 global topics and 8 additional topics per player.
- New players receive the latest global snapshots. Per-player snapshots expire when that player disconnects.
- If a topic has both a global and a personal snapshot, the player receives whichever was sent more recently.

**Focus and input.** The page receives theme, voice and HUD updates even without focus. While unfocused,
the client ignores `action` and `setInputRegions` calls and sends no load notification to the resource.
On a HUD page, `secure` requests return `forbidden` even when the page has focus.

Call `dlmp.focus_hud(player, {input?, actions?, layer?}, callbacks?)` to turn the existing page into an
interactive view, for example to open an inventory. This replaces the player's current view and returns a view
handle without reloading the page. The page receives focus changes through `darqlinemp.onFocus`.
If the page has already loaded, `on_ready` runs immediately. Otherwise it runs when loading finishes.

- Input modes, declared actions, callbacks, `view:send` and Esc work as they do with `dlmp.open_view`.
- Each focus session starts at revision 0. Updates sent with `dlmp.send_hud` leave the view revision unchanged.
  Use separate topics for HUD updates and `view:send` snapshots.
- The default `layer = "hud"` keeps the page below built-in HUD widgets, notifications and chat.
  Use `layer = "view"` to display an interactive menu above them while the page has focus.
- Closing the view or opening another one returns the page to its original layer without input.
  Try `/hudmenu` in the `sandbox` resource to compare both layers.

**Custom chat.** Set `chat = true` to replace the built-in chat. Only one running resource can provide chat.
The client delivers incoming lines through `darqlinemp.onChat` and signals the chat key through
`darqlinemp.onChatInput`. Call `darqlinemp.chat` to submit text and `darqlinemp.closeChat` to close the input.
The server processes `player_chat` and commands exactly as it does for built-in chat.
See [`chat_page`](../../resources/chat_page/) for a complete example.

The following handler updates the online count whenever a player connects.

```lua
dlmp.add_event_handler("player_connect", dlmp.root, function()
    dlmp.send_hud("online", { count = #dlmp.players() })
end)
```

## Models

A resource can ship object models of its own ([ADR 0074](../adr/0074-resource-models.md)). The
[`model_showcase`](../../resources/model_showcase/README.md) resource has a working example of each kind of model below,
with the script that builds them:

```toml
[models.ramp]
mesh = "models/ramp.glb"       # glTF 2.0 binary
collision = "models/ramp.col"  # optional, COL3
base = 3095                    # a game object model it behaves as
```

- `mesh` is a glTF 2.0 binary file, as Blender and most tools export it. The default scene is drawn with every node's
  transform; glTF's Y-up axes turn into the game's Z-up ones, so a model exported from a Z-up tool stands as it did
  there. Materials draw as glTF's metallic-roughness model: base color, metallic and roughness with their image,
  normal map, emission (with `KHR_materials_emissive_strength`), and the `OPAQUE`, `MASK` and `BLEND` alpha modes.
  Occlusion images, texture transforms and texture coordinate sets other than the first are not drawn; emission is lit
  by the base color, so an emissive part is best given a light base color; masked and translucent materials draw both
  sides, and a translucent material that does not emit draws by its metallic and roughness factors only. Vertex normals
  and tangents come from the file, so hard edges and smoothing stay as authored. A vertex without a normal takes the
  normal of the triangles around it; without tangents in the file the server computes MikkTSpace tangents, as Blender
  bakes normal maps against, so a baked normal map needs no tangents exported. A vertex that mirrored texture
  coordinates give two tangents counts twice against the vertex limit.
- `collision` is a COL3 file with spheres, boxes and a triangle mesh; only its first model is read, and lines and disks
  are refused. Without it, the mesh named `collision` in the glb is the collision and is not drawn; without that, the
  drawn triangles collide, apart from the broken look, the moving parts and the pieces.
- `base` specifies the in-game object model that supplies the mass. Choose a model that cannot break,
  has no damaged variant and is visible at all times of day.
- Each collision triangle, sphere and box has a surface type. It determines tire grip, bullet impact effects
  and whether bullets and the camera can pass through the surface
  ([ADR 0110](../adr/0110-collision-surfaces-and-surface-properties.md)); the
  [catalog of surfaces](../catalog/surfaces.md) lists them. A collision file names its own surfaces. The collision
  triangles of the glb take theirs from `surfaces`, a table of glb material names to surface names; a material it
  leaves out gets `default`. `surfaces = { planks = "wood_solid", mesh = "metal_chain_fence" }` makes the triangles of
  material `planks` throw wood chips when shot and lets bullets through those of material `mesh`. A material the glb
  does not have, a surface that does not exist, `surfaces` with a collision file and `surfaces` of a vehicle or ped
  model refuse the start.
- Limits: a glb of up to 32 MiB with up to 65535 vertices, 65535 triangles, 64 materials and 32 images (PNG or JPEG
  inside the file, up to 2048 pixels on a side, an image used both as a color and as a normal or metallic-roughness map
  counting twice) of up to 32 MiB of image data together as the server compiles them (below); a collision file of up
  to 1 MiB, up to 65535 triangles, 1024 spheres and 1024 boxes; every point within 255.99 m of the model's origin on
  each axis. Sphere radii must be nonnegative. The resource fails to start if a file exceeds a limit
  or the server cannot decode an entire image.
- The server compiles models and images into separate downloads. Both count toward the resource's client file limits.
  Each model uses 34 bytes per vertex. If you omit the collision file, the server stores another copy of the mesh
  for collision detection. If the compiled file exceeds 4 MiB, the resource fails to start and the error identifies
  the model. See
  [Model files](../protocol/resources.md#model-files).
- The server compresses color and metallic-roughness textures as BC7 and normal maps as BC5.
  [Mipmaps](../adr/0074-resource-models.md) reduce shimmering at a distance. Each texture uses one byte per
  pixel plus approximately one third for mipmaps. A 2048 × 2048 texture requires a 5,592,452-byte download,
  often larger than the original PNG. The server stretches each dimension to the next multiple of 4 if needed.
- Compressing a 2048 × 2048 texture can take a fraction of a second on a machine with many CPU cores or several
  seconds on a small server. The server caches compiled images in `cache/images/` next to `resources/`
  to speed up subsequent starts and reloads. You can delete this cache at any time.
- Clients download and store identical images only once. This includes atlases embedded in multiple GLB files
  and images with identical decoded pixels, even across different file formats, models, paint jobs, replacement
  textures and entity textures. Each model still counts the entire atlas toward its own 32 MiB limit.
- `dlmp.get_model("ramp")` returns the model ID for `dlmp.create_object`. Use `dlmp.get_model("ramp", "other")`
  to look up a model in another running resource. Store the name because the ID can change when the resource
  restarts. `dlmp.get_model_name(number)` returns the model and resource names or `nil` for a built-in model.
  Objects created from resource models retain their original size.
- The server supports up to 3,739 resource models at once. A resource that would exceed this limit
  fails to start ([ADR 0074](../adr/0074-resource-models.md)).
- Clients load a model when an object using it becomes visible and unload it some time after the last instance
  disappears. Each client has a 256 MiB budget for loaded object, vehicle and ped textures, replacement textures
  and entity textures. Shared images count once. This budget fits about 45 models with two unique 2048 × 2048
  textures each. If a scene exceeds the budget, some objects, vehicles or skins appear only after others leave
  the scene. Reserve large textures for models that rarely appear together.
- If a client cannot load a model, its objects remain invisible and its vehicles and skins use their base models.
  The client retries automatically while an instance is nearby. Drivers see the updated vehicle when they exit.
- Stopping the resource removes every object that uses its models, including objects created by other resources.
  [Reloading models](#reloading-models) preserves those objects.

### Reloading models

You can [update models](../adr/0074-resource-models.md) without restarting the resource. The server rereads
`resource.toml`, recompiles the models and replaces changed files under their existing model IDs.
Objects, vehicles, players and actors keep their positions and update their appearance once clients receive
the files. Drivers see changes to their own vehicle when they exit.

- **Console.** Run `resource reload_models <name>` to reload models and list the ones that changed.
- **Lua.** Call `dlmp.reload_models(name, function(changed, err) ... end)` from any resource to reload models
  from any running resource. The server reads files asynchronously. The callback receives a list of changed
  model names or `nil` and an error message.
- **Studio.** Click **Reload** above the resource's models in the library. This also works for resources
  that contain only vehicles or ped models.

Scripts and other files keep their original versions until the resource restarts. The server keeps the
current models and rejects a reload if any of the following conditions apply.

- A file exceeds a limit, or the resource adds or removes a model.
- A model's `base`, `replaces` or `players` setting changes.
- A model gains or loses the ability to break into pieces or switch to a damaged appearance.
- A vehicle's paint jobs or frames change.
- New images would exceed the resource's client file limits. Images added by earlier reloads still count
  until the next resource start.

[Per-entity textures](#textures-of-one-entity) follow the material name. If the updated model lacks that
material, the texture remains hidden until a model with the same material name loads.

### Broken looks, hours and moving parts

An object model can break into a look of its own and throw pieces, show only at some hours and move parts of itself
([ADR 0083](../adr/0083-breakable-timed-animated-resource-models.md),
[ADR 0083](../adr/0083-breakable-timed-animated-resource-models.md)):

```toml
[models.windmill]
mesh = "models/windmill.glb"   # a mesh named broken, a node named pieces, and an animation of the blades
base = 3095

[models.lamp]
mesh = "models/lamp.glb"
base = 3095
hours = [22, 7]                # drawn from 22:00 up to 07:00
```

- **Broken look.** A mesh named `broken`, or every mesh under a node named `broken`, is drawn only once the object is
  broken, instead of the rest of the model. `Object:set_broken` breaks and restores an object of a model with a broken
  look or pieces; it fails for a model with neither. A broken object has no collision, as any broken object.
- **Pieces.** Each node directly under a node named `pieces`, with the nodes under it, is a piece. Pieces are not drawn
  on an intact object, so model them again in the intact look. When an object breaks, every player who sees it sees
  each piece start where it stands on the model, fly out from the middle of the pieces and up, tumble, and fall onto the
  ground under the object; the pieces collide only with each other and the ground there, and disappear five seconds
  later. Each piece collides as the box around its triangles, so model a long piece along an axis of its node. Players
  see the pieces land in different places; a player who sees the object only after it broke sees no pieces, and
  restoring the object removes them. A model with pieces and no broken look draws nothing once broken. A piece lies
  outside the broken mesh and the moving parts, holds no moving node and draws triangles.
- **Hours.** `hours = [on, off]`, two different whole hours from 0 to 23: each player sees the model's objects while their
  game clock is at or past `on` and before `off`, through midnight when `off` is smaller. The objects collide all day;
  remove an object to take it away. A script can change the hours while the resource runs
  ([Hours of a model](#hours-of-a-model)).
- **Moving parts.** The glb's first animation loops on every object of the model; other animations are ignored. Each
  node it moves, with the nodes under it, is a part that turns, moves and scales by the animation's keys, linear or
  step (export cubic spline keys as linear). A moving node has a translation, rotation and scale rather than a matrix,
  lies under no other moving node and outside the broken mesh, and draws triangles; morph target animation is refused.
  Parts do not collide: the model collides by its collision file, its collision mesh or the triangles that stand still.
  Each player plays the loop from when the object is shown to them, so players can see a part at different points of
  it. A broken object draws its broken look without parts.
- The model draws something that stands still, outside the broken mesh, the parts and the pieces. Up to 16 moving
  nodes, 4096 keys in all, an animation of up to 600 seconds and 32 pieces; the broken mesh, the parts and the pieces
  count toward the model's limits.
- A model that replaces a game model has no broken look, pieces, hours or moving parts: the start is refused.

### Levels of detail

A model can carry coarser versions of itself that players draw in its place from a distance
([ADR 0074](../adr/0074-resource-models.md)), so a detailed prop placed many times, or a crowd of peds
or traffic of vehicles, costs little where it looks small. The
[`model_showcase`](../../resources/model_showcase/README.md) resource has a globe with three levels, and a courier and a
roadster with two each.

```toml
[models.globe]
mesh = "models/globe.glb"            # meshes named lod1, lod2 and lod3
base = 3095
lod_distances = [20.0, 40.0, 80.0]   # optional: meters from which each level draws
```

- **Levels.** A mesh named `lod1`, `lod2` or `lod3`, or every mesh under a node of that name, is that level of detail: a
  coarser version of the intact look, in the model's space and in the glb's materials. The name may go on after a dot or
  an underscore, as Blender names a second object `lod1.001`, so several meshes can make one level. Blender's Decimate
  modifier makes one from a copy of the full mesh; keep it where the full mesh stands. `lod2` needs `lod1` and `lod3`
  needs `lod2`, and each level has fewer triangles than the look before it. Each level has the limits of a mesh of its
  own: 65535 vertices and 65535 triangles, every point within 255.99 m of the origin. A level lies outside the broken
  mesh, the moving parts and the pieces, and holds no collision mesh.
- **Distances.** `lod_distances` lists the meters from which each level draws, one for each level, increasing, each
  from 1 to 750. Without it, level `n` draws from `10 × r × 2^(n-1)` meters, where `r` is the radius of the sphere
  around the intact look's bounding box: a model 2 m wide on each side switches at about 17, 35 and 69 m.
- The distances hold at the game's camera on foot, whatever the player's draw distance setting or the shape of the
  player's window; a narrower view, such as aiming, keeps a finer level farther out, since the model looks larger there.
  The coarsest level draws up to the model's [draw distance](#draw-distance-of-a-model), and nothing draws beyond it.
- Levels stand in for the intact look only: the broken look, the moving parts and the pieces draw at full detail. The
  model collides by its collision file, its collision mesh or its full mesh, never by a level, and the server never
  uses levels for its checks.
- Each level adds its vertices and triangles to the model file, which stays within 4 MiB.
- **Ped models.** A level is a mesh on the same skin as the full mesh, weighted to the game's ped bones as the full mesh
  is; the ped walks, aims and takes hits on its body parts by the same bones at every level. A clothing item has no
  levels.
- **Vehicle models.** A level hangs on the frames it stands for: a node `lod1`, `lod2` or `lod3` (or `lod1.door`,
  `lod2.001`, ...) right under a frame node carries that frame's coarser mesh, in the model's space like the frame's own
  mesh. If a frame has no mesh for a given level, it reuses the previous level's mesh, starting with the
  full mesh. Doors, hoods and damaged parts still move and detach with their frames at every level.
  Wheels always use the full mesh. Points have no mesh. Adding a level under a wheel or point prevents startup.
  The server compares the total triangle count for the whole vehicle at each level against the level before.

### Vehicle models

A model whose `base` is a vehicle model of the game (400..611) is a vehicle model
([ADR 0079](../adr/0079-resource-vehicles.md)): it changes how a vehicle looks and collides, and the vehicle plays as
its base in everything else.

```toml
[models.roadster]
mesh = "models/roadster.glb"       # glTF 2.0 binary, one node per vehicle frame
collision = "models/roadster.col"  # optional, COL3
base = 451                         # the game vehicle it plays as
paintjobs = ["models/roadster_flames.png", "models/roadster_stripes.png"]  # optional, up to 3
```

- Every node of the glb is a frame of the base's kind of vehicle and is named after it, but for the
  [levels of detail](#levels-of-detail) under them; any other node name prevents the resource from starting. The triangles of a node
  move with its frame. For a car:

  | Node | What it is |
  |---|---|
  | `chassis` | the body; required for every kind |
  | `wheel_lf`, `wheel_rf`, `wheel_lb`, `wheel_rb` | the wheels, each placed at its hub: it turns and steers around it; all four required |
  | `door_lf`, `door_rf`, `door_lr`, `door_rr`, `bonnet`, `boot`, `bump_front`, `bump_rear`, `wing_lf`, `wing_rf`, `windscreen` | parts that open or break, each placed at its hinge; their geometry is on the children `<part>_ok` (intact) and, optionally, `<part>_dam` (shown once the part is damaged) |
  | `ped_frontseat`, `ped_backseat`, `headlights`, `taillights`, `exhaust`, `engine`, `petrolcap` | places without geometry: the seats, the lamps, the exhaust smoke, the engine smoke and the fuel cap |
  | `siren_l`, `siren_r` | places without geometry where the lights of a siren shine, on a base with a siren |
  | `ug_spoiler`, `ug_roof`, `ug_nitro`, `ug_wing_left`, `ug_wing_right`, `ug_bonnet`, `ug_bonnet_left`, `ug_bonnet_right`, `ug_frontbullbar`, `ug_backbullbar`, `ug_lights` | places without geometry where tuning parts go: a spoiler, a roof scoop, the nitro bottle, the side skirts, the hood scoop, the vents, the bull bars, the lamps |
  | `exhaust_ok` | the exhaust pipe, a part that a tuning exhaust replaces |
  | `plate`, `plate_front`, `plate_dam`, `plate_front_dam` | places without geometry where the game draws the vehicle's number plate text (`dlmp.set_vehicle_plate`): at the rear, at the front, and on a part's damaged look; any kind of vehicle may have them |

  Other kinds name their own parts: a bike its `forks_front`, `forks_rear`, `handlebars`, `wheel_front` and
  `wheel_rear`, a helicopter its `static_rotor` and `moving_rotor`, a plane its propellers, rudder, elevators and
  ailerons, a boat its propellers and flaps. [Vehicle model files](../protocol/resources.md#vehicle-model-files) lists
  the frames of every kind and which are required.

  The game spins both frames of a rotor or propeller pair (`static_rotor` and `moving_rotor`, `static_prop` and
  `moving_prop`, and their `2` pairs) and draws whatever triangles they carry: model the blades on one of them, without
  a blur disc, which would show over the blades at every speed.

  A node's rotation and scale shape its triangles; only its position makes the frame, but for a plate point. A plate
  point's rotation tilts its text, which with none stands upright facing the rear (`plate`) or the front
  (`plate_front`), and its scale sizes the text: at 1 eight characters are 0.2625 m wide and 0.0558 m high, as on the
  game's own vehicles at 1 to 1.2. Every plate point of a model has the same scale.
- A base that moves a part of its own moves the frame its own model uses for it: the Dumper's bed and the Dozer's blade
  are `misc_a`, the Forklift's forks and the Packer's ramp `misc_a`, the Rhino's turret and barrel `misc_a` to
  `misc_c` (it fires from `misc_c`); a semi truck hitches a trailer at `misc_a`. A model needs every `misc_*` frame
  of its kind that its base's own model has, even as a node without triangles: the start fails with the name of the
  one missing.
- A material takes one of the game's vehicle materials by a word in its name, in any case: `color1` and `color2` paint
  with the vehicle's colors, `glass` is window glass, `light_fl`, `light_fr`, `light_rl` and `light_rr` are the front
  left, front right, rear left and rear right lamps, `chrome` is chrome, `plateback` is the back of the number plate, which
  shows the plate design of the vehicle's city, and `decal` is a sticker or scratches drawn translucent over what is
  behind them ([ADR 0079](../adr/0079-resource-vehicles.md)), `shatter` is cracked window glass, and `siren_l`
  and `siren_r` are the left (-X) and right half of a light bar, which glow and flash in turn while the siren is on, on
  the bases with a light bar: 407, 416, 427, 490, 523 and 596 to 599
  ([ADR 0079](../adr/0079-resource-vehicles.md)); any other material draws as the game's generic body
  material.
- A `color1`, `color2`, `decal`, `siren_l`, `siren_r` or generic body material draws its base color image, if it has
  one, with the mesh's first texture coordinates. On `color1` and `color2` the vehicle's color multiplies the image: its
  white areas take the paint the server gives, its darker areas darken it. A generic body, `decal` or light bar
  material draws its base color factor, times its image where it has one; a `decal` draws with the factor's alpha times the image's alpha as its opacity.
  Images of glass, lamps and chrome are not drawn. Every other image is drawn opaque.
- Instead of an image, such a material may draw one of the game's shared vehicle textures, which SA Classic vehicle
  models draw their lamps, grilles, tires and dashboards with: name it in the material's `extras` as
  `{"game_texture": "vehiclegeneric256"}`. The names are `vehiclegeneric256`, `vehiclegrunge256`, `vehiclelights128`,
  `vehiclelightson128`, `vehicletyres128`, `vehicledash32`, `vehiclesteering128`, `vehiclepoldecals128` and
  `vehiclescratch64`; their
  layouts are those of the same textures in SA Classic. A generic body material in a game texture takes the game's own
  material of it, with its relief, metal and roughness. The resource fails to start if a material uses both an image and a game texture
  or has an unsupported name.
- Vertex normals and tangents are read and computed as for object models, so hard edges and smoothing stay as authored.
- The lamps light while the vehicle's lights are on (`dlmp.set_vehicle_lights`): `light_fl` and `light_fr` only on a
  model with a `headlights` node, `light_rl` and `light_rr` only on one with a `taillights` node. Each pair of lights
  shines from its node and from the node's mirror image across the model's center line.
- `paintjobs` are PNG or JPEG images, numbered from 0 in their order, for `dlmp.set_vehicle_paintjob`. A paintjob
  covers every `color1` material with its image while the vehicle carries it, drawn on the same texture coordinates,
  and `color2` keeps its paint; taking it off gives the vehicle its colors back. The base's own paintjobs do not apply.
  A model with paintjobs draws all its `color1` materials with one image or none.
- The base's tuning parts go on the model's tuning points: a spoiler on `ug_spoiler`, side skirts on both `ug_wing_left`
  and `ug_wing_right`, and so on. A part that replaces a frame (a bumper, an exhaust) takes that frame's place, so it
  needs the model's `bump_front`, `bump_rear` or `exhaust_ok`. Nitro, hydraulics, the stereo and wheels go on any
  model. The server refuses a part whose point or frame the model lacks. Part geometry is the game's, built around the
  base's frames: put the model's tuning points and replaced frames where the base has them relative to the part.
- `collision` accepts a COL3 file with 1 to 128 spheres. Vehicles collide with the world and other vehicles
  through their spheres and wheels. Boxes and triangles detect hits from players and bullets.
  Without a collision file, the server generates about 64 spheres across the bounding boxes of the vehicle's
  parts, excluding wheels and damaged variants. The minimum radius is 0.25 m. On thin parts, spheres align
  with the bottom and extend above the part. Keep the body clear of the road when the vehicle rests on its wheels.
  A collision damages the part assigned to the sphere or box in the COL file (hood, trunk, bumper, door,
  fender or windshield). Generated spheres belong to the part they fill.
- A trailer hitches at its `hookup` point. Keep its collision clear of the truck around that point, with the floor
  above the hitch and the legs behind the truck's wheels: a trailer that reaches into its truck is pushed away from the
  hitch and comes off it.
- `base` is any vehicle the server spawns: a car, a monster truck, the quad, a bike, a bicycle, a boat, a helicopter, a
  plane, a train engine, a trailer or a remote-controlled model. A train carriage (569, 570, 590) comes with its engine
  and is never created alone, so a model takes one as its base only to replace it: the carriages of every train then
  draw as the model ([Replacing the game's models](#replacing-the-games-models)). The
  vehicle takes everything of the base but its look and collision: seats, handling, health, damage, sounds, radio, and
  the features the game gives the base by its model number, such as a siren, a turret, a weapon, a water cannon, a tow
  boom, a moving part, a trailer hitch or a taxi light. The server checks it as the base.
- Limits: a glb of up to 32 MiB with up to 65535 vertices, 65535 triangles, 128 nodes and 64 materials; every point and
  every frame within 32 m of the model's origin on each axis; the collision file as for object models, within the same
  32 m; up to 32 images with the paintjobs, each up to 2048 pixels on a side and 4 MiB, compiled as object model images
  are, and up to 32 MiB of image data together. See
  [Vehicle model files](../protocol/resources.md#vehicle-model-files).
- `dlmp.get_model("roadster")` gives the number for `dlmp.create_vehicle`. A vehicle reads back that number as its
  model.
- A player loads a vehicle model when a vehicle of it is first shown to them; the vehicle appears once its file has
  arrived and its images fit the player's image budget (see [Models](#models)). A player whose copy of the model fails
  to load sees the base instead.
- When the resource stops, every vehicle of its models goes, whichever resource made it, and then the models.

### Ped models

A model whose `base` is a skin of the game (1..311) is a ped model, a skin of the resource
([ADR 0080](../adr/0080-resource-peds.md)): it changes how a ped looks and how it is built, and the ped plays as its
base in everything else.

```toml
[models.courier]
mesh = "models/courier.glb"   # glTF 2.0 binary with a skin on the game's ped bones
base = 22                     # the game skin it plays as
```

- The glb has one skin whose joints are the game's ped bones, each once, each under the game's parent:

  | Bone | Parent | Bone | Parent |
  |---|---|---|---|
  | `Root` | none | `Pelvis` | `Root` |
  | `Spine` | `Pelvis` | `Spine1` | `Spine` |
  | `Neck` | `Spine1` | `Head` | `Neck` |
  | `Jaw`, `L_Brow`, `R_Brow` | `Head` | `Bip01_L_Clavicle`, `Bip01_R_Clavicle` | `Neck` |
  | `L_UpperArm` | `Bip01_L_Clavicle` | `L_ForeArm` | `L_UpperArm` |
  | `L_Hand` | `L_ForeArm` | `L_Finger` | `L_Hand` |
  | `L_Finger01` | `L_Finger` | `R_UpperArm`, `R_ForeArm`, `R_Hand`, `R_Finger`, `R_Finger01` | as on the left |
  | `L_breast`, `R_breast` | `Spine1` | `Belly` | `Spine` |
  | `L_Thigh`, `R_Thigh` | `Pelvis` | `L_Calf`, `L_Foot`, `L_Toe0` | `L_Thigh`, `L_Calf`, `L_Foot` |
  | `R_Calf`, `R_Foot`, `R_Toe0` | `R_Thigh`, `R_Calf`, `R_Foot` | | |

  A name may use spaces for underscores and any case (`Bip01 L Clavicle`). Other nodes may sit between joints, such
  as an armature node above `Root`; every mesh of the glb follows the skin.
- The game turns each bone in its own axes, so each joint keeps the axes of the game's bone: rig the model on the
  game's ped skeleton, as skins of the game have always been made, in its rest pose. The joints' positions set the
  body's proportions, and the parts a shot can hit follow them. The model's origin is the ped's position, about the
  height of the hips.
- A vertex follows up to four joints. Normals and tangents are read and computed as for object models.
- A weapon sits in the right hand where a socket puts it: a node named `<model>_socket` right under the `R_Hand`
  joint, such as an empty parented to the bone, with `<model>` one of the weapon models below. The ped holds that
  weapon at the node's place and turn (no scale), the way the game's skins hold weapons on their own sockets. Without a
  socket a weapon sits where the client fits the grip of the model's hand, which suits a hand shaped like the game's.

  | Weapons | Models |
  |---|---|
  | Melee | `brassknuckle`, `golfclub`, `nitestick`, `knifecur`, `bat`, `shovel`, `poolcue`, `katana`, `chnsaw`, `gun_dildo1`, `gun_dildo2`, `gun_vibe1`, `gun_vibe2`, `flowera`, `gun_cane` |
  | Thrown and placed | `grenade`, `teargas`, `molotov`, `satchel`, `bomb` (the detonator) |
  | Pistols, shotguns | `colt45`, `silenced`, `desert_eagle`, `chromegun`, `sawnoff`, `shotgspa` |
  | Machine guns, rifles | `micro_uzi`, `mp5lng`, `tec9`, `ak47`, `m4`, `cuntgun`, `sniper` |
  | Heavy | `rocketla`, `heatseek`, `flame`, `minigun` |
  | Other | `spraycan`, `fire_ex`, `camera`, `nvgoggles`, `irgoggles` |

  A name may use spaces for underscores and any case; each model has at most one socket. A model's origin sits on the
  socket, its barrel along the socket's +X and its top along the socket's up axis (+Y in glTF, +Z in Blender), as the
game's weapon models are made. The start fails on a socket under
  another node, of an unknown model, scaled, carrying a mesh, or a second one for the same model.
- Materials draw as for object models, on the game's character materials: base color, metallic and roughness with
  their image and a normal map. A material with `skin` in its name, in any case, takes the game's skin shading; any
  other the clothing shading. Every material draws opaque; emission is not drawn.
- A ped model has no collision file: the ped collides with the world as its base does.
- `base` is a plain ped skin of the game: not the player character (0), a story character or a dressed skin. The ped
  takes the base's voice, walking style, gender and stats, and the server treats it as the base.
- Limits: a glb of up to 32 MiB with up to 65535 vertices, 65535 triangles, 64 materials and images as for object models;
  every point and joint within 2 m of the model's origin on each axis. See
  [Ped model files](../protocol/resources.md#ped-model-files).
- `dlmp.get_model("courier")` gives the number for `player:set_skin`, `dlmp.create_actor` and `actor:set_model`;
  `player:skin()` reads it back. A resource ped model has no variations.
- A player loads a ped model when a player or actor wearing it is first shown to them; until its file has arrived and
  its images fit the player's image budget (see [Models](#models)) the ped keeps the look it had. A player whose copy of
  the model fails to load sees the base instead.
- When the resource stops, every player and actor wearing one of its models changes to the model's base, whichever
  resource dressed them, and then the models go.

### Clothing items

The player character (skin 0) wears an item in each body slot ([ADR 0086](../adr/0086-cj-clothing.md)): the game's
items of the [clothing catalog](../catalog/clothing.md) and items a resource declares in its `resource.toml`:

```toml
[clothes.jacket]
mesh = "clothes/jacket.glb"   # glTF 2.0 binary with a skin on the game's ped bones
slot = "torso"                # the body slot it is worn on
```

- The glb follows the rules and limits of a [ped model](#ped-models): one skin on the game's ped bones, materials on the
  game's character materials, a glb of up to 32 MiB. The mesh replaces the body part of its slot: an item on `torso`,
  `hair`, `legs` or `shoes` draws the skin it covers, as the game's items do.
- `slot` is one of `torso`, `hair`, `legs`, `shoes`, `tattoo_left_upper_arm`, `tattoo_left_lower_arm`,
  `tattoo_right_upper_arm`, `tattoo_right_lower_arm`, `tattoo_back`, `tattoo_left_chest`, `tattoo_right_chest`,
  `tattoo_stomach`, `tattoo_lower_back`, `necklace`, `watch`, `glasses` and `hat`.
- Lua names the item `"<resource>.<item>"`: `player:wear_clothes("fashion.jacket")`, `actor:wear_clothes(...)`. Any
  running resource may put it on. `player:clothes()` reads the outfit back by slot.
- A player loads an item when a player or actor wearing it is first shown to them; until it has loaded, and when it does
  not load, the slot shows its item of the default outfit.
- When the resource stops, every player and actor wearing one of its items gets the default of its slot, whichever
  resource dressed them, and then the items go.
- The running resources hold up to 1024 clothing items together.

### Replacing the game's models

A model can stand in for one of the game's models wherever the game shows it
([ADR 0081](../adr/0081-replacing-game-models.md)):

```toml
[models.pole]
mesh = "models/pole.glb"
base = 3095
replaces = 1308   # every telegraph pole of the map, and every object of 1308

[models.taxi]
mesh = "models/taxi.glb"
base = 420
replaces = 420    # a vehicle or ped model replaces its own base
```

- An object model replaces an object model of the game that `dlmp.create_object` takes, the map's buildings and props
  of that number included, or a weapon's model. A vehicle or ped model replaces only its base. The resource fails to start if the ID belongs to a different
  model type or another model in the same resource already replaces that ID.
- While the resource runs, every player who sees the replacement ([Looks for some players](#looks-for-some-players))
  draws each entity of the number as the model once its file has loaded: the
  entities standing then and those that appear later, objects placed at another size included. An object collides by
  the model's collision; a weapon, in a hand, as a pickup or as an object, has no collision, as the game's weapons do. A
  vehicle of the base is created as the vehicle model where it stands; a vehicle a player sits in when the replacement
  arrives or goes changes for them once they leave it. A player or actor wearing the skin wears the ped model.
- Everything else stays the game model's: Lua and the server see the game number, an object breaks into the game's
  pieces and keeps its mass, a weapon keeps its behavior and HUD icon, a vehicle and a ped play as the base. The merged
  scenery the game draws far away keeps the game's look. The server checks hits on placed objects against the larger of
  the game model's size and the replacement's, so a hit anywhere on a much larger replacement counts as a hit on the
  object.
- A weapon model is drawn in the game weapon's own axes: export it with the barrel along +X, its top along +Y (glTF's
  up) and the point where the hand holds it at the origin.
- A player whose copy of the model did not load sees the game model.
- A game number has one replacement at a time: the start of a resource that replaces a number a running resource
  replaces is refused, and the error names both. When the resource stops, every entity shows the game model again.

### Retexturing the game's models

A resource can give a texture of a game model an image of its own wherever the game shows the model
([ADR 0082](../adr/0082-retexturing-game-models.md)):

```toml
[textures.barrel]
model = 1225                  # every barrel of the map, and every object of 1225
texture = "redallu"           # the game's texture T_redallu_BC
image = "textures/barrel.png"

[textures.uniform]
model = 9
texture = "bfori_clothes"     # and every variant, bfori_clothes_var1, _var2, ...
image = "textures/uniform.png"

[textures.posters]
texture = "bbback*"           # no model: every texture of the game whose name starts with bbback
image = "textures/poster.png"
```

- `model` is an object model of the game that `dlmp.create_object` takes, the map's buildings and props of that number
  included, a weapon's model, a vehicle model or a skin other than 0. Without `model` the texture covers every model of
  the game and every building of the map ([Texture name patterns](#texture-name-patterns)). `texture` is the name of a
  texture the model draws
  as its color, without `T_` and `_BC`, in lower case: [`dlmp.model_textures`](../../resources/.types/dlmp.lua#dlmp.model_textures)
  returns the names a model draws, the [Textures](../catalog/textures.md) catalog lists them, and the Studio's library
  shows those of the model under the pointer. A name without the `_var<N>` suffix
  matches all variants. An exact variant name applies only to that variant and overrides the base name.
  Uniformed skins (306..309) use texture names from the body under the uniform. Replacing a texture on a
  uniformed skin changes the uniform only for characters wearing that skin. Replacing the same texture
  on the underlying body model leaves uniformed characters unchanged.
- `image` is a PNG or a JPEG file of the resource, up to 2048 pixels on a side; the server compiles it as a model's
  color image and it becomes a client file of the resource. In place of `image`, `screen` names a screen of the resource:
  the texture shows its page ([Screens](#screens)). Only the color changes: the surface keeps the game's relief, shininess and its color tint, and a vehicle
  keeps its colors over the image.
- While the resource runs, every player who sees the texture ([Looks for some players](#looks-for-some-players)) draws
  the image on each entity of the number once an entity of it stands near them and the image has loaded: the entities standing then and those that appear later. A player whose copy of the
  image did not load sees the game's texture, and so does one near whom no entity of the model has stood for a while:
  the image counts toward the [image budget](#models) of loaded models while entities of the model stand near.
- A slot that `Object:set_material` dressed on a placed object draws what the script set. The merged scenery the game
  draws far away keeps the game's look. A name the model does not draw changes nothing.
- A pair of a model, or of no model, and a texture has one resource at a time: the start of a resource that declares a
  pair a running resource declares is refused, and the error names both. A number a running resource replaces
  ([Replacing the game's models](#replacing-the-games-models)) cannot be retextured and a retextured number cannot be
  replaced; nor can one resource do both for a number, or declare one pair twice. When the resource stops, every entity
  shows the game's texture again.

### Texture name patterns

A texture name in `[textures]`, in `[effects]`, in `set_texture` and in `set_effect` may be a pattern, and a texture or
an effect declared without `model` covers every model of the game and every building of the map
([ADR 0107](../adr/0107-surface-effects.md)): a tint for the whole map at night, an image on every window, a glow on
every neon sign.

```toml
[effects.night]
texture = "*"                 # every surface of the map
tint = [0.45, 0.5, 0.85, 1.0]
players = "chosen"

[textures.signs]
model = 1259
texture = "bb*"               # each texture of the billboard whose name starts with bb
image = "textures/sign.png"
```

```lua
player:show_retexture(nil, "*", true)    -- the night for this player; nil names the declarations of no model
car:set_effect("*glass*", "ghost")       -- the windows of this car
```

- `*` stands for any run of characters and `?` for one; besides them a pattern takes the characters of a name,
  `[a-z0-9_-]`, 1..63 bytes. A pattern matches a texture whose name it matches, or whose base name it matches when the
  texture is a variant (`bfori_clothes_var3` matches `*_clothes`).
- A name or a pattern is matched against the name of the game's texture a surface draws by default: an image or a
  screen in its place does not change it. A surface that draws an image of a resource's model, the drawn objects,
  vehicles and peds of resources and a game model a resource replaces, matches no name and no pattern.
- Each surface displays one image and one effect. The same selection rules apply to both. The client checks
  [per-entity overrides](#textures-of-one-entity) first, then model-specific entries, then entries without a model.
  Within each group, an exact texture name takes priority over a variant's base name, followed by a pattern match.
  If multiple patterns match, the most recently started resource wins. Within a resource, the first entry name
  in alphabetical order under `[textures]` or `[effects]` wins. For a single entity, the first matching pattern
  in alphabetical order wins. All players use the same rules.
- A texture of no model draws an image, not a screen: a player renders the screens nearest to them, which only a model
  places. Its image loads as soon as the player sees the texture and stays while the resource runs.
- A player's client gives the surfaces of the map their images and effects within a share of each frame, so a pattern
  that covers the whole map shows within seconds of a level loading, and a change of an effect's values reaches its
  thousands of surfaces over a few frames. Each material of the game a pattern covers takes one material of the
  client's, so a pattern as wide as `*` costs more than a name.

### Looks for some players

A replacement, a texture and an [effect](#effects-on-surfaces) of a game model can be shown to some players only
([ADR 0081](../adr/0081-replacing-game-models.md)): detailed cars for the players who ask for them, light
models for a slow computer, a uniform inside one game mode.

```toml
[models.infernus_hd]
mesh = "models/infernus_hd.glb"
base = 411
replaces = 411
players = "chosen"   # scripts control which players see it
```

```lua
-- In any resource, such as the gamemode's settings menu.
dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    player:show_replacement(411, true)
    player:show_retexture(1225, "redallu", false) -- this player sees the game's barrels
end)
```

- `players = "all"` (the default) makes the replacement, texture or effect visible to everyone.
  A script can hide it from individual players. With `players = "chosen"`, scripts must explicitly enable it
  for each player. Setting `players` on a model without `replaces` or an effect without `texture` prevents startup.
- `Player:show_replacement(model, shown)` and `Player:show_retexture(model, texture, shown)` name the game model, and
  the texture's name, as the manifest does, with nil for a texture or an effect of no model; they work for whichever
  running resource declares it, and any resource may call them. `show_retexture` shows or hides the image and the effect of the texture together.
  `Player:is_replacement_shown(model)` and `Player:is_retexture_shown(model, texture)` read the result; with no choice
  made for the texture, `is_retexture_shown` reads the `players` of its image when it has one. They fail when no running
  resource replaces the model or retextures the texture or puts an effect on it.
- A choice lasts until the player leaves or no running resource declares the replacement or the texture any more: the
  image and the effect of one texture may come from two resources, and the stop of one keeps the choice for the other.
  A player who connects later, and every player after the resource starts again, sees what `players` says. The choice does not follow the player's virtual
  world or interior: show a mode's look when a player enters the mode and hide it when they leave.
- The change shows at once on the entities standing near the player. A player who does not see a replacement or a
  texture does not load it and it takes nothing of their image budget; its files still download with the resource. A
  model already loading when it is hidden finishes and then goes as an unused model does.
- A replacement with its own collision gives the players who see it another shape of the world than the others: they
  may stand on, or shoot through, something the others do not see. Keep such a replacement for every player when the
  shape matters to the game, or give it the game model's shape.

### Textures of one entity

A script can give one vehicle, player, actor or object an image or a [screen](#screens) in place of a texture of its
model, while the other entities of the model keep theirs ([ADR 0087](../adr/0087-entity-textures.md)). The images are
declared in `resource.toml`:

```toml
[images.police]
file = "images/police_livery.png"

[images.red_team]
file = "images/red_jacket.png"
```

```lua
car:set_texture("paintjob", "police")             -- a livery over the whole body, under the car's colors
car:set_texture("sabre92interior128", "red_team")
player:set_texture("bfori_clothes", "red_team")    -- this player only, whatever variant they wear
player:set_texture("bfori_clothes", nil)           -- back to the skin's own look
print(car:textures().paintjob)                     --> "<this resource>.police"
```

- `file` is a PNG or a JPEG of the resource, up to 2048 pixels on a side; the server compiles it as a model's color
  image and it becomes a client file of the resource. A
  script names an image or a screen of its own resource by its name, and one of another running resource as
  `"<resource>.<name>"`.
- `texture` names what the image replaces on the entity's model now. On a game model it is the texture's name as
  [Retexturing the game's models](#retexturing-the-games-models) gives it, variants included, or a
  [pattern](#texture-name-patterns). On a model of a resource it
  is the name of a material of the model's glb, 1..63 bytes without control characters; a material with no name or a
  longer one takes no texture. The texture stays on the material of that name when the model is reloaded with its
  materials in another order, and draws nowhere while the model has no material of that name; nil still takes it off
  by that name. `"paintjob"`, on a vehicle only, is a livery: the image covers the body along its texture coordinates
  as the game's paintjobs do, the vehicle's colors tint it and every color change reaches it, and it stands in for a
  paintjob while set. An image made for one model's body does not fit another's.
- Only the color changes: the surface keeps its relief and shininess. A vehicle's paint draws its texture as a layer of
  dirt that fades as the vehicle is clean, so an image there barely shows: give the body a `"paintjob"` instead. An
  entity's texture takes precedence over a texture of its model. An entity holds up to 16 textures; `set_texture` with
  nil takes one off.
- Every player the entity is shown to draws the image once it has loaded, again when the entity streams back in; until
  then, and for a player whose copy did not load, the entity shows its model's look. Images count toward the
  [image budget](#models) of loaded models while an entity shown to the player uses them.
- A texture belongs to the entity's model: when a player or an actor changes skin, or an object its model, the server
  takes all of its textures off, and the gamemode sets them again for the new model. A texture also goes when the entity
  is destroyed, and when the resource of its image stops. A slot of an object that `Object:set_material` dressed keeps
  that look.

### Screens

A screen is a web page of the resource, or the view of a camera the resource places, that surfaces in the world show in
place of a texture: a scoreboard, a billboard with the leader's name, a security monitor
([ADR 0108](../adr/0108-pages-and-cameras-on-surfaces.md)). The resource sends a page snapshots, as it does a view's;
the page draws them, and may animate on its own. A camera shows the world as each player's client sees it. The
[`screen_showcase`](../../resources/screen_showcase/README.md) resource shows pages on an object and on every entity of
a game model, and two cameras on objects.

```toml
[client]
files = ["screens/"]

[screens.scoreboard]
page = "screens/scoreboard.html"
width = 512
height = 256

[textures.tvs]
model = 1429                  # every TV of this model shows the screen
texture = "cj_tv_screen"
screen = "scoreboard"
```

```lua
local board = dlmp.create_object({ model = 7617, x = 1479, y = -1650, z = 13.6 })
board:set_texture("scoreboardvgn_256", "scoreboard")       -- this object alone
dlmp.send_screen("scoreboard", "board", { leader = "Ann", laps = 3 })
```

```toml
[screens.lobby]
camera = true
width = 512
height = 256
```

```lua
local monitor = dlmp.create_object({ model = 1792, x = 1484, y = -1626, z = 13.31, rz = 180, scale = 4 })
monitor:set_texture("cj_tv_screen", "lobby")
dlmp.set_screen_camera("lobby", { x = 1479, y = -1638, z = 28, look_x = 1479, look_y = -1618, look_z = 14 })
```

- `page` is an `.html` file of the resource's client files, and the page loads the rest of them as a view does: it
  runs on the resource's own origin, with no network and no file of another resource. It gets the client's interface
  theme (`darqlinemp.onTheme`) but no player input, the HUD or the voice state, and what it sends (`action`, `secure`)
  goes nowhere. `width` and `height` are the pixels it renders at, and what a surface stretches over its texture
  coordinates: a texture of 512 × 256 suits a face twice as wide as high.
- A screen goes wherever an image goes: `screen` in place of `image` in `[textures]`, and its name in place of an
  image's in `set_texture` of a vehicle, player, actor or object. Only the color changes, as for an image: the surface
  keeps its relief and shininess. A screen and an image of one resource cannot share a name.
- `dlmp.send_screen(screen, topic, data)` gives the page the latest snapshot of `topic`, which the page receives with
  `darqlinemp.on(topic, handler)`. Every player gets the same snapshots: a player who joins later gets the latest of
  each topic, and a snapshot that has not reached a player yet is replaced by a newer one of its topic. A screen holds
  up to 8 topics, each snapshot up to 16 KiB of JSON, as a view's; the snapshots last until the resource stops.
- `camera = true` in place of `page` makes a camera screen. A camera screen of a resource with no other client part
  needs no `[client] files`. `dlmp.set_screen_camera(screen, { x, y, z, look_x, look_y, look_z, fov?, virtual_world?,
  interior? })` places its camera: at `x, y, z`, looking at `look_x, look_y, look_z` (at least 0.01 m away), `fov`
  degrees wide (1..170, 70 by default), in `virtual_world` and `interior` (0 by default). Coordinates are within
  ±100 000 m. A camera screen shows nothing until its camera is placed; the camera stays until it is placed again or the
  resource stops. A script may move the camera every step: players get its latest place, a step later when the network
  is busy.
- The client renders nearby screens in order of distance, up to four pages and two cameras at once.
  Pages render at up to 30 frames per second. A single camera renders every frame. Two cameras alternate frames.
  A paused screen retains its last frame. Before the first frame, or if the client lacks a browser for a page,
  the surface keeps its original appearance.
- Each frame uses `width` × `height` × 4 bytes of the [image budget](#models). The client releases it 30 seconds
  after the last nearby surface using that screen leaves range.
- Each page requires a browser instance. Each camera renders another view of the scene at roughly the cost
  of the player's own view. Share one screen across surfaces that display the same content.
  The client does not send screen content to the server.

### Effects on surfaces

A resource can tint a surface, make it glow or draw it see-through, move or scale its texture, and draw an image over a
part of its texture, on every entity of a game model or on one entity ([ADR 0107](../adr/0107-surface-effects.md)). An effect draws over what the surface shows,
an image or a screen that a texture puts there included. The
[`model_showcase`](../../resources/model_showcase/README.md) resource shows each kind.

```toml
[effects.neon]                       # every fire hydrant of the game glows
model = 1211
texture = "firehydrant_yell"
glow = { color = [1.0, 0.2, 1.0], strength = 3.0 }

[effects.belt]                       # only where scripts put it
scroll = [0.0, 0.5]
uv_scale = 2.0

[effects.ghost]
tint = [0.6, 0.8, 1.0, 1.0]
opacity = 0.4

[images.logo]
file = "images/logo.png"

[effects.sticker]                    # the logo in the middle of the front of every Sprunk machine
model = 955
texture = "cj_sprunk_dirty"
overlay = { image = "logo", rect = [0.3, 0.4, 0.4, 0.2], tint = [0.5, 0.5, 0.5] }
```

```lua
local crate = dlmp.create_object({ model = 1271, x = 1875, y = -2458, z = 13 })
crate:set_effect("crate_b", "belt")                        -- this box alone
player:set_effect("bfori_clothes", "ghost")
dlmp.set_effect("neon", { glow = { strength = 0 } }, 2000) -- every hydrant dims over two seconds
dlmp.set_effect("ghost", { opacity = 1 }, 500)
```

| Property | Value | Default | The surface |
|---|---|---|---|
| `tint` | `[r, g, b, a]`: red, green and blue 0..10, alpha 0..1 | `[1, 1, 1, 1]` | draws its color times the tint; above 1 it brightens. The alpha multiplies the opacity of a see-through surface |
| `glow` | `{ color = [r, g, b], strength = s }`: color 0..1, strength 0..100 | color `[1, 1, 1]`, strength 1 | emits its own color times `color` and `strength`, day and night |
| `opacity` | 0..1 | 1 | draws see-through; 0 hides it |
| `scroll` | `[u, v]`, -100..100 | `[0, 0]` | moves its texture by that many widths and heights of it a second |
| `uv_scale` | 0.01..100 | 1 | repeats its texture that many times along each side |
| `uv_offset` | `[u, v]`, -100..100 | `[0, 0]` | shifts its texture by that share of its width and height |
| `overlay` | `{ image = name, rect = [x, y, width, height], tint = [r, g, b] }`: an image of `[images]`, the rectangle as shares of the texture's width and height, x and y 0..1, width and height above 0 up to 1, the tint 0..1 | `rect` `[0, 0, 1, 1]`, `tint` `[1, 1, 1]` | draws the image over the rectangle of its texture and its texture times `tint` around it; the texture shows through the image's clear pixels |

- An effect declares the properties it lists, at least one; the others keep their defaults. The client draws each effect
  with one material of the game, which the declared properties choose, so some properties do not go together: `scroll`
  draws with no `glow`, `opacity` or `uv_offset`, and the start refuses an effect that declares them together. `tint`
  goes with any property.
- `overlay` names an image of the resource's own `[images]`. The image stretches to `rect`, which starts at the texture's
  top left corner, and a part of it past the texture's edge is cut off; a texture that is not square needs a `rect` of
  different shares for a square image to stay square. The [Textures](../catalog/textures.md) catalog and
  [`dlmp.model_texture_size`](../../resources/.types/dlmp.lua#dlmp.model_texture_size) give a game texture's size:
  `cj_sprunk_dirty` above is 512 × 1024, so the square logo takes 0.4 of its width and 0.2 of its height. The overlay goes with any other property, which draws over it,
  and the resource's declaration fixes it: `dlmp.set_effect` does not change it. The client draws it once into a
  texture of the size of the texture under it, at most 2048 pixels a side, which counts toward its budget of loaded
  images and goes 30 seconds after no surface draws it; the surface shows its texture until the image has loaded.
  It draws over an image that a texture puts on the surface, but not over a [screen](#screens): a surface that shows
  a screen draws the effect without its overlay. A material that reads the alpha of its texture, such as the glass of
  a window, may lose that look under an overlay, since the image's opaque pixels are opaque there too.
- An effect of `tint` alone keeps the surface's own material. One of `glow`, `opacity`, `uv_scale` or `uv_offset` draws
  the surface with the game's emissive material, and one of `scroll` with the game's scrolling material of the map: the
  surface keeps its image, relief and color, but not the shading particular to its own material, such as a vehicle's
  paint or a ped's skin.
- `scroll` draws only on static meshes: objects, resource object models included, weapons and the map. The start
  refuses a scrolling effect on a vehicle or a skin model, and `set_effect` one on a vehicle, a player or an actor; a
  part of an object drawn as a skinned mesh, such as the broken pieces of a breakable prop, does not scroll. A surface
  that cannot scroll takes the next effect that covers it, as if the scrolling effect did not name it.
- `model` and `texture` name a texture of a game model as
  [Retexturing the game's models](#retexturing-the-games-models) does, variants included: every entity of the model
  draws the effect over that texture while the resource runs, whatever image draws there. `texture` without `model`
  covers every model and the map's buildings, and may be a [pattern](#texture-name-patterns). An effect without
  `texture` draws only where scripts put it, and setting `model` without `texture` prevents startup. `players` works as for a texture ([Looks for some players](#looks-for-some-players)).
- A pair of a model, or of no model, and a texture has one effect at a time: the start of a resource that declares an
  effect on a pair that an effect of a running resource draws on is refused, and the error names both; nor can one resource declare one
  pair twice. An image and an effect of the same texture may come from different resources. A number a running resource
  replaces takes no effect, and a number with an effect cannot be replaced.
- `Vehicle`, `Player`, `Actor` and `Object` take `set_effect(texture, effect)`: `texture` names a texture of the
  entity's model or a material of a resource model, as [`set_texture`](#textures-of-one-entity) does, but not
  `"paintjob"`; nil takes the effect off; `effects()` returns each texture name with its `"<resource>.<effect>"`. An
  entity's effect takes the place of its model's on those surfaces. An entity holds up to 16 effects. They go when its
  model changes, when it is destroyed and when the resource of the effect stops.
- A script names an effect of its own resource by its name, and one of another running resource as
  `"<resource>.<effect>"`.
- `dlmp.set_effect(effect, properties, duration_ms)` changes the properties that `properties` names for every player:
  each value it names moves from where it is to the new one over `duration_ms`, 0 by default and at most 600 000,
  except `scroll`, whose speed changes at once. A value it does not name keeps a change under way, so a glow can pulse
  while the effect fades. A `glow` table may name its `color` or its `strength` alone. A property the effect does not
  declare, a value out of its range, an unknown key and `overlay` fail. The values last until the next change or until the
  resource stops; a player who joins later draws what the others draw, and the rest of each change under way. Each
  call sends every player one message, so a fade or a pulse costs a message per change, not per frame.
- A slot that `Object:set_material` dressed keeps that look, and the merged scenery the game draws far away keeps its
  own. Effects change only what players see: a see-through wall still stops bullets and blocks sight, and nothing of
  an effect reaches the server's checks.

### Character animations

A resource ships blocks of character animations, plays their clips on players and actors as it plays the game's, and
makes one player or actor play its clip wherever the game would play one of its own
([ADR 0088](../adr/0088-resource-animations.md)):

```toml
[animations.dances]
file = "anim/dances.ifp"
```

```lua
player:apply_animation({ lib = "<this resource>.dances", name = "shuffle", looped = true })
actor:apply_animation({ lib = "<this resource>.dances", name = "wave" })
player:replace_animation("ped", "walk_civi", "<this resource>.dances/strut")  -- this player's walk only
player:replace_animation("ped", "IDLE_stance", "<this resource>.dances/sway")
print(player:replaced_animations()["ped/walk_civi"])                          --> "<this resource>.dances/strut"
player:restore_animation("ped", "walk_civi")                                  -- the game's walk again
player:restore_animation()                                                    -- every clip of the game back
```

- `file` is an IFP file of version ANP3 with compressed key frames, as SA mod tools write it and the game's own files
  are, up to 4 MiB. Each clip has a name of 1..23 printable ASCII characters without spaces, unique in the block (letter
  case ignored), and at most one sequence for each of the game's 32 ped bones, named by its bone number; a block holds up
  to 256 clips and a sequence up to 32,767 keyframes. If validation fails, the resource cannot start. The error identifies
  the clip. The block name inside the file is ignored.
- A script names a block `"<resource>.<block>"` in `lib`; a name without a dot is a block of the game. `apply_animation`
  fails for a block or a clip that no running resource has. A clip moves the bones it has sequences for, so a clip made
  on the game's ped skeleton plays on every skin, the ped models of resources included.
- `replace_animation(lib, name, with)` makes the player or actor play `with` wherever the game plays its clip `name` of
  block `lib` for it: idle, walk, run, fight and weapon clips the game picks from the ped's animation group. The game's
  decisions, blending and speed stay; a clip the script played with `apply_animation` is not replaced. Which clip the
  game plays depends on the skin: a skin's walk can be `walk_civi`, `WOMAN_walknorm`, `walk_gang1` and others. A clip
  that replaces a clip of part of the body (firing a weapon moves the arms and the torso) moves every bone it animates, so
  a clip for such a replacement should animate only those bones. A player or actor holds up to 24 replacements; a later
  call for the same game clip replaces the earlier one.
- Every player sees a player's or actor's clips and replacements, also when it streams in or joins later. A skin change
  keeps the replacements; a replacement goes when it is restored, the player leaves, the actor is removed or the resource
  that ships the clip stops.
- When the resource stops, the server stops every animation of its blocks on players and actors and takes its
  replacements off; players see the game's clips again. A player whose copy of the block has not loaded yet sees the
  game's clip, and a clip of the block played on it starts once the block loads; on a player that could not load it,
  the clip does nothing.

### Draw distance of a model

A script sets how far every player draws a model ([ADR 0085](../adr/0085-model-draw-distance.md)):

```lua
dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    dlmp.set_model_draw_distance(dlmp.get_model("gate"), 600) -- race gates seen from across the area
    dlmp.set_model_draw_distance(1225, 40)                    -- barrels drawn only up close
end)
```

- `model` is an object model of the game that `dlmp.create_object` takes, or the number of an object model of a
  running resource from `dlmp.get_model`; vehicle, ped and weapon models are refused. The distance is 1 to 750 m from
  the camera and means the same for every model, whatever the game's own value.
- Every object of the model draws while the camera is within the distance and not beyond it: the objects shown when
  the call is made and those shown later, scaled ones included, for every player and for those who join later. An
  object is drawn only while its `stream_distance` reaches it as well.
- The game's buildings and props of that number draw no further than the distance, and no further than the detailed
  map around the camera whatever the distance (about 160 to 320 m, by the player's draw distance setting); the merged
  scenery the game draws far away keeps the game's look, and so does a part of a building that the game draws at any
  distance or hands over to that scenery. To make a building visible from far away, place it as an object.
- A model replaced by a resource model ([Replacing the game's models](#replacing-the-games-models)) draws the
  replacement as far as its number's distance says.
- A model has one distance at a time, held by the resource that set it: that resource may set it again, and
  `dlmp.reset_model_draw_distance(model)` gives the model the game's distance back. Another resource's call for the
  model fails with an error that names the holder. The distance ends when its resource stops, and for a resource
  model also when the resource that declares the model stops. At most 1024 models have a distance at a time.
- Only the look changes: collision, streaming and every rule stay as they are, so an object beyond its draw distance
  still collides.

### Hours of a model

A script sets the hours of the day every player draws the objects of a timed model between
([ADR 0104](../adr/0104-hours-of-time-models.md)):

```lua
dlmp.set_model_hours(dlmp.get_model("lantern"), 0, 24) -- the lantern drawn all day
dlmp.set_model_hours(7943, 0, 24)                      -- a burger bar's neon placed as an object, lit by day
dlmp.reset_model_hours(7943)                           -- the neon's own hours again
```

- `model` is an object model of the game that the game draws only at some hours (lit windows, neon signs, night lamps
  and their daytime counterparts), or the number of a running resource's object model that declares `hours`; any other
  model is refused.
- `on` is a whole hour from 0 to 23 and `off` one from 0 to 24, different from `on`: the objects of the model are drawn
  while the player's clock is at or past `on` and before `off`, through midnight when `off` is smaller. `0, 24` draws
  them all day.
- Every object of the model follows the hours, the objects shown when the call is made and those shown later, for every
  player and for those who join later. The objects collide all day.
- The game's map buildings of that number do not follow the hours: the game draws its map's lit windows and signs by its
  own time of day. To show a lit sign by day, place it as an object.
- Several resources can set hours for the same model: each holds one value per model, and the hours set last apply.
  `dlmp.reset_model_hours(model)` or the stop of the resource takes its value away, and the hours set before apply
  again, or the model's own. The hours of a resource model also end when the resource that declares it stops. At most
  1024 values exist at a time across all models and resources.
- Only the look changes: collision, streaming and every rule stay as they are.

### Physical properties of a model

A script sets how the objects of a game model move, fall and take damage for every player
([ADR 0109](../adr/0109-physical-properties-of-game-object-models.md)):

```lua
for _, lamp in ipairs({ 1226, 1290, 1297 }) do
    dlmp.set_model_physics(lamp, { fixed = true })        -- street lamps that cars do not knock down
end
dlmp.set_model_physics(1220, { mass = 10, elasticity = 0.6 }) -- light, bouncy cardboard boxes
dlmp.reset_model_physics(1220)                             -- the game's boxes again
```

- `model` is an object model of the game that the game moves: lamp posts, traffic lights, fences, crates, barrels and
  other props of its map, 812 models in all. A model the game never moves (a building), vehicle, ped and weapon models,
  and resource models are refused.
- The properties, each optional; one left out keeps the game's value for the model:

  | Property | Range | Meaning |
  |---|---|---|
  | `mass` | 1 to 90000 | Mass in kilograms |
  | `turn_mass` | 0.001 to 1000000 | How hard the object is to turn |
  | `air_resistance` | 0 to 1 | The share of its speed the object keeps against the air at each step |
  | `elasticity` | 0 to 1 | How much the object bounces |
  | `submerged` | 1 to 1000 | The percentage of the object under water when it floats; above 100 it sinks |
  | `uproot_limit` | 0 to 100000 | How hard a hit must be to tear a post-like object (a lamp post, a traffic light) off its base |
  | `damage_multiplier` | 0 to 100 | How much damage a collision does to the object; 0 for none |
  | `fixed` | `true` or `false` | `true` keeps the object where it stands whatever hits it |

  An unknown property, a value of the wrong type or out of range, or `fixed` together with `mass` fails the call and
  changes nothing. With a new `mass` and no `submerged`, the object floats as deep as before.
- A model the game keeps in place has a mass and turn mass of 99999: it moves once it gets a `mass`, and turns once it
  gets a `turn_mass`. `fixed = false` changes nothing: such a model stays in place without a `mass`.
- A fixed object still takes the damage of a hit, and the game breaks a breakable one once it has taken enough; a
  `damage_multiplier` of 0 keeps it whole. A fixed street lamp that a car hits at 90 km/h stays standing with about
  94 % of its health.
- Every object of the model takes the properties, the objects of the map already in the world and those that appear
  later, for every player and for those who join later. Each player's game moves the map's objects on its own, as it
  does without a call: a crate pushed by one player is not pushed for the others.
- The objects a server places (`dlmp.create_object`, maps) stay fixed and protected whatever the properties.
- A game model replaced by a resource model ([Replacing the game's models](#replacing-the-games-models)) moves by its
  number's properties.
- Each resource can set one physics profile per model. The latest profile replaces the entire previous profile.
  Calling `dlmp.reset_model_physics(model)` or stopping the resource removes its profile and restores the previous
  one or the game's defaults. The server allows up to 1,024 profiles across all models and resources.

### Surface properties

A script can change [surface properties](../adr/0110-collision-surfaces-and-surface-properties.md)
for every player, including tire grip, bullet impacts and character movement.

```lua
dlmp.set_surface("tarmac", { adhesion = "wet", wet_grip = -1 })                  -- roads that lose all grip in the rain
dlmp.set_surface("wood_solid", { shoot_through = true, bullet_effect = "none" }) -- bullets pass wood without a mark
dlmp.reset_surface("tarmac")                                                     -- the game's roads again
```

- `surface` is the name of a surface in the [catalog of surfaces](../catalog/surfaces.md). An unknown name is refused.
- The properties, each optional; one left out keeps the game's value for the surface:

  | Property | Value | Meaning |
  |---|---|---|
  | `adhesion` | `rubber`, `hard`, `road`, `loose`, `sand` or `wet` | Friction against other surfaces, including tires. Cars accelerate more slowly and have less traction on `loose`, `sand` and `wet` |
  | `wet_grip` | −1 to 1, in steps of 0.01 | Change in tire grip at maximum rainfall. A value of −0.25 reduces grip by 25%, and −1 removes all grip |
  | `skidmarks` | `normal`, `mud` or `sand` | Marks left by tires |
  | `bullet_effect` | `none`, `sparks`, `sand`, `wood` or `dust` | Bullet impact effect. With `none`, bullets leave no holes or debris |
  | `shoot_through` | `true` or `false` | Bullets pass through it |
  | `see_through` | `true` or `false` | The camera passes through it |
  | `steep_slope` | `true` or `false` | Characters cannot jump up it |
  | `climbable` | `true` or `false` | Characters can climb onto it |

  The server rounds `wet_grip` to the nearest step. If a property is unknown or a value has the wrong type
  or falls outside the allowed range, the call fails without changing any properties.
- Changes affect every collision that uses the surface, including the game map, server objects and resource models.
  For custom behavior, choose a surface that the map rarely uses and specify it in `surfaces` or in
  the [model's collision file](#models).
- All players receive the settings. New players receive them before entering the world.
- Each resource can set one group of properties per surface. The latest group replaces the entire previous group.
  Calling `dlmp.reset_surface(surface)` or stopping the resource restores the previous settings or the game's defaults.
  The server allows up to 1,024 groups across all surfaces and resources.
- The server has no geometry of the world, and none of its own checks depends on surfaces.

## Settings

A resource declares the values an operator may change under `[settings]`, and the operator sets them in
[`server.toml`](../server/configuration.md) without touching the resource's files:

```toml
# resources/local_chat/resource.toml
[settings.say_distance]
type = "number"
default = 40
min = 1
max = 50
description = "How far a chat line carries, in meters. A whisper carries a quarter of it and a shout twice as far."
```

```toml
# server.toml
[resources.settings.local_chat]
say_distance = 30
```

The resource reads the value with [`dlmp.setting`](../../resources/.types/dlmp.lua#dlmp.setting), in load-time code
too:

```lua
local SAY_DISTANCE = dlmp.setting("say_distance")
```

- `type` is `boolean`, `integer`, `number` or `string`. A `number` setting reads as a Lua float and also takes an
  integer value; an `integer` setting reads as a Lua integer.
- `min` and `max`, both optional and inclusive, bound an `integer` or `number` setting.
- `description` tells the operator what the setting does.
- A setting without a value in `server.toml` takes its `default`.
- The resource fails to start if a setting is undeclared, has the wrong type or falls outside the allowed range.
  The error identifies the setting. For example,
  `settings: [resources.settings.local_chat] say_distance: must be 1..50, got 80`.
- The values stay the same while the resource runs. Every start, `resource reload` included, reads the resource's table
  of `server.toml` again, so the operator applies a change with `resource reload <name>`. A reload whose new values do
  not fit fails before the resource stops, and the resource keeps running with the values it had.
- A resource reads only its own settings and cannot change them. A value that has to change while the resource runs is
  the resource's own state, changed through its commands or exports.
- The [developer kit](../guides/testing.md) starts resources with their defaults.

[ADR 0130](../adr/0130-resource-settings.md) explains the design.

## Data files

A resource reads any file of its folder with [`dlmp.read_file`](../../resources/.types/dlmp.lua#dlmp.read_file), which
returns the whole file as a string. Data the resource ships, such as spawn points or a list of words, lives in a file
instead of a Lua table:

```json
[
  { "name": "Ganton", "x": 2495.5, "y": -1687.4, "z": 13.5 },
  { "name": "Ocean Docks", "x": 2770.1, "y": -2440.0, "z": 13.6 }
]
```

```lua
-- server.lua: read once at start, keep the table for the run.
local text = assert(dlmp.read_file("data/spawns.json"))
local SPAWNS = assert(dlmp.json.decode(text))

dlmp.add_command_handler("random_spawn", function(player)
    local spawn = SPAWNS[math.random(#SPAWNS)]
    player:teleport({ x = spawn.x, y = spawn.y, z = spawn.z })
    player:send_message("Welcome to " .. spawn.name)
    return true
end)
```

- The path is relative to the resource folder: segments of letters, digits, `_`, `-` and `.`, separated by `/`, none of
  them `.` or `..`. Absolute paths, drive letters and backslashes are refused.
- The file must be a regular file inside the folder after every link
  ([Files and network](errors-and-sandbox.md#files-and-network)).
- A file is at most 4 MiB, the most `dlmp.json.decode` reads.
- A missing file, a directory, a file over the limit or a path of another shape returns `nil, err`; the error names
  the path. A path that is not a string raises an error.
- The read is synchronous and spends the callback's [time limit](errors-and-sandbox.md#time-limit). Read data at
  start, in load-time code or `resource_start`, rather than in every event.
- `resource reload` reads the files again, so a changed file applies with a reload.
- A resource reads only its own folder and writes no files: data it writes goes to [storage](#storage), and maps to
  `dlmp.save_map`.

[ADR 0131](../adr/0131-resource-reads-its-own-files.md) explains the design.

## Storage

A resource with `[storage.migrations]` gets its own SQL namespace as `dlmp.db`; without the section `dlmp.db` is
`nil`. The server keeps every namespace in one backend, SQLite, PostgreSQL, MySQL or MariaDB, chosen in
[`server.toml`](../server/configuration.md#storage-on-postgresql); `dlmp.db.backend` names it, and the resource needs
migrations for it. The server applies the migrations before the resource's scripts run, and every request answers
in a later server step: through a callback, or as the result of an `_await` call inside a
[`dlmp.async`](../../resources/.types/dlmp.lua#dlmp.async) task. The model, the limits and the backend rules are in
[ADR 0054](../adr/0054-resource-storage.md), PostgreSQL's in [ADR 0069](../adr/0069-postgresql-storage.md), MySQL's and
MariaDB's in [ADR 0070](../adr/0070-mysql-mariadb-storage.md), the tasks in [ADR 0068](../adr/0068-lua-tasks.md).

## Lifecycle

### Start

1. The server reads and checks the manifest, the operator's values of its [settings](#settings), the scripts, the client
   files, the models and the migration files, and compiles the models.
2. Every dependency must be running.
3. With `[storage]`, the resource's namespace opens and its migrations run; the start waits until the queue of the
   resource's previous run is empty.
4. A fresh Lua VM gets the sandboxed standard library and the `dlmp` table.
5. The scripts run in manifest order as load-time code: they register handlers, commands, timers and console commands;
   reading or changing the game raises an error.
6. The exports are looked up.
7. The client files are announced to the players, then the models with the numbers they take.
8. `resource_start` is raised on the resource's `dlmp.resource_root`. Its handlers are the first place the resource may
   act on the game: create vehicles, set the spawn point, show widgets.

If startup fails, the server removes registrations, elements created by `resource_start` handlers and client files.
You cannot start a second copy of a running resource.

### Stop

1. The server raises `resource_stop` on `dlmp.resource_root`. It logs any handler errors and continues stopping the resource.
2. Stopping the [authentication resource](../adr/0052-auth-gate-preauth.md) disconnects all players and
   pending connections, except during server shutdown.
3. The server removes [everything the resource owns](elements.md#ownership), including elements created by
   `resource_stop` handlers. It removes objects that use the resource's models even if another resource created
   them. Players and actors revert to their base models or default clothing for the affected slots.
   The server then removes the resource's client files, models and clothing items.
4. The server unregisters event handlers, player and console commands, timers and exports. It cancels callbacks
   and tasks waiting for storage results. Queued writes still run.
5. The server discards the Lua VM, including its handles and modules.

### Reload

The server first reads the updated manifest, settings, scripts and client files. If it cannot prepare those files,
the current resource keeps running. After preparation succeeds, the server stops the resource and starts
a new instance in a fresh Lua VM. Only persistent storage survives. If the new instance fails to start,
the resource remains stopped.

To update model files without restarting the resource, see [Reloading models](#reloading-models).

### Server shutdown

The `shutdown` command, Ctrl-C and SIGTERM trigger an orderly shutdown. The server stops each resource before
its dependencies so that `resource_stop` handlers can still call them. Stopping the authentication resource
during shutdown skips the usual disconnect step. The server waits for all storage queues to drain before exiting.

### Startup list and console

The `startup` list under `[resources]` in `server.toml` contains resource directory names.
The default is `["accounts", "demo"]`. The demo uses accounts provided by `accounts`.
To override the list, set `DARQLINEMP_RESOURCES_STARTUP` to a comma-separated list of names.

The server starts dependencies first. If a listed resource is missing or fails to start, server startup fails.
Include the authentication resource in this list if you set `resource` under `[auth]`.
See [ADR 0050](../adr/0050-server-config-file.md) for configuration precedence.

Other installed resources start from the server console:

```text
resource list
resource start <name>
resource stop <name>
resource reload <name>
resource reload_models <name>
```

A failure there is logged and leaves the other resources running.
