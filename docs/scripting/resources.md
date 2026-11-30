# Resources

A resource is a folder of Lua scripts and data that the server runs as one unit: a game mode, a library other resources
call, an auth resource that decides who gets in. Each running resource has its own Lua VM, its own registrations
(event handlers, commands, timers, exports) and owns what it creates. Starting, stopping and reloading a resource is
always all of it at once.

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

`resource.toml` is strict: an unknown key or section, a wrong type or a broken rule refuses the resource's start.

| Key | Type | Required | Rules |
|---|---|---|---|
| `name` | string | yes | Not empty, equal to the directory name. A resource with `[client]` files, `[models]` or `[storage]` needs a name of `[a-z0-9_-]`, 1..31 bytes. |
| `type` | string | yes | `"gamemode"` or `"library"`. The runtime treats both alike; the type tells a reader what the resource is for. |
| `[server] scripts` | array of strings | yes, not empty | Paths relative to the resource folder, with no absolute part, `.` or `..`. They run in this order in the resource's VM, sharing its globals. |
| `[server] exports` | array of strings | no | Names of global functions other resources may call (see [Calling other resources](#calling-other-resources)). Not empty, no duplicates. Each must name a function once the scripts have run, or the start fails. |
| `[server] dependencies` | array of strings | no | Resources that must be running before this one starts. Not empty, no duplicates, not the resource itself. |
| `[client] files` | array of strings | no | Files the resource's views load on clients, and folders (`"ui/"`) of such files; see [Client files and views](#client-files-and-views). |
| `[models.<name>]` `mesh`, `collision`, `base` | string, string, integer | no; `mesh` and `base` in each model | Object models the resource ships; see [Models](#models). Up to 1024 models, each named `[a-z0-9_-]`, 1..31 bytes, with the resource's name and the model's together up to 57 bytes; paths as for scripts. |
| `[storage.migrations] sqlite`, `postgres`, `mysql`, `mariadb` | array of strings | with `[storage]`, at least one | Migration files of the resource's storage for each backend it supports, applied in order. Not empty, no duplicates, relative paths as for scripts. `mysql` and `mariadb` may list the same files. A resource without a list for the server's backend does not start. |

## Dependencies and start order

A dependency is a start-order contract, not a runtime lock:

- A resource starts only while every resource in its `dependencies` is running; otherwise the start fails and says
  which dependency is missing.
- The startup list is ordered so that dependencies start first; resources with no order between them keep the order of
  the list. A dependency that is not itself in the startup list, or a cycle, stops the server before anything starts.
- A dependency may be stopped or reloaded while its dependents run; the server logs a warning. Calls into it raise an
  error until it runs again.
- `dlmp.import` works only for declared dependencies, so the manifest names every resource a resource calls.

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
- `dlmp.import(name)` raises an error unless `name` is in the caller's `[server] dependencies`. It returns a proxy whose
  functions are looked up by name on each call, so the proxy keeps working across a reload of the callee.
- A call into a resource that is not running, a name it does not export, or an error inside the callee raises an error
  at the call site; catch it with `pcall` where the caller can go on without the answer.
- Arguments and results are copied between the VMs. Only plain data crosses: `nil`, booleans, numbers, strings and
  tables of these, nested at most 16 levels deep. Functions, handles and cyclic tables raise an error, so pass a
  player's `id()`, not the player.
- The callee runs with its own time limit, and `dlmp.this_resource` names the callee while it runs. Calls nested more
  than 16 deep raise an error.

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

## Client files and views

A resource can show web pages on players' screens as views. The server keeps all authority: a page shows what the
resource sends and proposes the actions the resource declared ([ADR 0049](../adr/0049-resource-client-files-and-views.md)).

- `[client] files` lists every file a page may load; a client downloads exactly these. Paths, extensions and size
  limits are in [Resource client files](../protocol/resources.md#resource-client-files). A path or limit violation,
  or a file behind a link out of the resource folder ([Files and network](errors-and-sandbox.md#files-and-network)),
  refuses the start.
- An entry that ends in `/`, such as `"ui/"`, is a folder: every file under it is a client file. The same rules apply
  to each of them, so a file with another extension or an uppercase letter in its name refuses the start and the error
  names it. Keep only what the page loads in such a folder.
- The server reads and hashes the files when the resource starts and serves that snapshot until the resource stops,
  even if the files on disk change. Every start, a reload included, announces a new generation of the files to the
  players.
- `dlmp.open_view` opens a view for one player; the stop of the resource closes its views and withdraws its files.

[Building views](../guides/views.md) covers the page's side: its API, TypeScript and frameworks, and how to develop a
page in a browser.

## Models

A resource can ship object models of its own ([ADR 0074](../adr/0074-resource-models.md)):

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
  and tangents are worked out from the geometry and the texture coordinates, not read from the file.
- `collision` is a COL3 file with spheres, boxes and a triangle mesh; only its first model is read, and lines and disks
  are refused. Without it, the mesh named `collision` in the glb is the collision and is not drawn; without that, the
  drawn triangles collide.
- `base` is an object model of the game that the model takes its mass and surface behavior from. It must be a plain one:
  the game does not break it, and it has no damaged look and no time of day.
- Limits: a glb of up to 4 MiB with up to 65535 vertices, 65535 triangles, 8 materials and 16 images (PNG or JPEG
  inside the file, the metallic-roughness image a PNG, up to 2048 pixels on a side and 8 388 608 pixels together, an
  image used both as a color and as a normal or metallic-roughness map counting twice); a
  collision file of up to 1 MiB, up to 65535 triangles, 1024 spheres and 1024 boxes; every point within 255.99 m of the
  model's origin on each axis. A file that breaks a limit, or a PNG that does not read whole, refuses the start.
- The server compiles each model into a model file that clients download with the resource's client files; it counts
  toward their limits and, like any client file, is up to 4 MiB. The model file can outgrow the glb: it stores 20 bytes
  a vertex and, without a collision file, the mesh a second time as collision. A model whose file would pass 4 MiB
  refuses the start with its name; use fewer vertices or smaller images. See
  [Model files](../protocol/resources.md#model-files).
- `dlmp.get_model("ramp")` gives the model's number for `dlmp.create_object`; `dlmp.get_model("ramp", "other")` gives
  a model of another running resource. The number holds while the resource runs and can change with its next start:
  keep the name. `dlmp.get_model_name(number)` gives the model and resource names back, and nil for a model of the
  game. Objects of a resource model keep their size.
- At most 3739 resource models run on a server at once; a start past that is refused
  ([ADR 0075](../adr/0075-resource-models-at-scale.md)).
- A player loads a model when an object of it is shown to them and unloads it some time after the last one goes. The
  images of the models a player holds stay within 67 108 864 pixels (256 MiB): in a scene whose shown models need more,
  some objects appear only once others leave. Keep large images for models that are few or far apart.
- When the resource stops, every object of its models goes, whichever resource made it.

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

1. The server reads and checks the manifest, the scripts, the client files, the models and the migration files, and
   compiles the models.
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

If any step fails, the start is refused and everything it made is taken back: registrations, the elements its
`resource_start` handlers created, its client files. A name that is already running cannot start a second time.

### Stop

1. `resource_stop` is raised on the resource's `dlmp.resource_root`. An error in a handler is logged; the stop goes on.
2. When the resource is the server's auth resource, every player and every waiting connection is disconnected: with it
   gone, nobody vouches for them ([ADR 0052](../adr/0052-auth-gate-preauth.md)).
3. Everything the resource owns is removed, including what its `resource_stop` handlers created; see
   [Elements](elements.md#ownership). Then the objects of its models go, whichever resource made them, and its client
   files and models are withdrawn.
4. Its event handlers, commands, console commands, timers and exports are revoked. Callbacks and tasks still waiting for
   storage answers are dropped and never run again; the writes already queued still run.
5. The VM is dropped, and with it every handle and module the resource held.

### Reload

A reload is a stop followed by a fresh start from disk: the manifest, the scripts and the client files are read again,
and the new run is a new resource with a new VM. Nothing carries over except what the resource wrote to its storage. If
the new start fails, the resource stays stopped.

### Server shutdown

The console `shutdown`, Ctrl-C and SIGTERM stop every resource with its `resource_stop`, each one after the resources
that depend on it, so a `resource_stop` handler can still call its dependencies. The auth resource's stop disconnects
nobody here. The server then waits until every storage queue is empty and exits.

### Startup list and console

`[resources] startup` in `server.toml` names the resources that start with the server, by directory name (default
`["accounts", "demo"]`: the demo keeps its records by the accounts of `accounts`; the environment variable `DARQLINEMP_RESOURCES_STARTUP` takes a comma-separated list instead). They start in
dependency order, and one that is missing or fails to start stops the server. The `[auth] resource`, when set, must be
in this list. The file and its overrides are described in [ADR 0050](../adr/0050-server-config-file.md).

Other installed resources start from the server console:

```text
resource list
resource start <name>
resource stop <name>
resource reload <name>
```

A failure there is logged and leaves the other resources running.
