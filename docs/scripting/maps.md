# Maps and scenarios

Studio saves each map in the resource directory as `maps/<name>.toml`. A game mode can load the map
into a virtual world. The server validates the document whenever it reads, saves or loads it.

See the [API reference](../../resources/.types/dlmp.lua) for `dlmp.list_maps`, `dlmp.read_map`, `dlmp.save_map`,
`dlmp.load_map`, the `Map` handle and the `Scenario` it starts. [ADR 0043](../adr/0043-edit-session-and-map-documents.md)
describes the document format. [ADR 0077](../adr/0077-map-scenarios-run-in-the-loading-resource.md) explains
how scenarios run.

## The document

- The lists `object`, `vehicle`, `pickup`, `point`, `label`, `blip`, `marker`, `gang_zone`, `building_removal`,
  `colshape`, `checkpoint` and `effect` hold the map's entities. Every entry has an `id` of 1 to 64 letters, digits,
  `-` and `_`, unique in the document; rules of the scenario share these ids. An entry may have a `name`, the label the
  Studio shows for it in the scene list, the references and the lines (Yard rather than `c2`); the core ignores it.
- `scenario` holds the map's logic (below). Any other section is kept as it is, so a tool can store its own data.
- `version` is 1, or 2 when the document has a `scenario` section or a `spawn` field. `save_map` writes the lowest
  version that fits; a server that does not know version 2 refuses such a map instead of loading part of it.
- `save_map` replaces the whole file or nothing. With `autosave = true` it writes a draft next to the map, which
  `read_map` and `load_map` read only when asked with `autosave = true`.

`darqlinemp-server check-map <resource> [map]`, run in the server folder, checks a resource's maps without the game: the
checks of a save and a load, then what each document names by id, its scenario's rules and its objects' resource models.

## Entities that wait

An object, a vehicle or a pickup with `spawn = false` is checked with the map but not created by `load_map`; the Studio
sets it with the inspector's Appears field ([Scenarios without code](../guides/scenarios.md)).
`map:spawn(id)` creates it in its document state in the map's world, and `map:despawn(id)` removes it. `spawn` works on
any object, vehicle or pickup of the map: a live one is removed first and made again, so its old handles stop working.
An object that the document attaches or hangs others on cannot wait and cannot be spawned alone; an object that a
resource attached others to after the load is refused by both until they are detached, since removing it would take
them along. An empty Lua table saved where the format expects a list counts as an empty list.

```lua
local map = assert(dlmp.load_map("heist", { virtual_world = 10 }))
local car = assert(map:spawn("getaway"))  -- the vehicle marked spawn = false
map:despawn("getaway")
```

## The scenario section

A scenario declares variables and timers and lists rules. A rule has one trigger (`when`), conditions that must all
hold (`if`), alternatives of which at least one must hold as well (`any`), the actions that run in order when the
conditions hold (`do`) and those that run instead when they do not (`else`). The player who enters a zone or picks up an item triggers the corresponding rule.
Triggers such as `start`, shared timers and `move_end` have no associated player. Signals can also omit the player.

```toml
[[scenario.var]]
name = "gate_open"
type = "flag"

[[scenario.timer]]
name = "escape"
scope = "player"
hud = "Escape"

[[scenario.rule]]
id = "r1"
name = "Gate opens"
when = { event = "zone_enter", entity = "yard" }
if = [{ check = "var", var = "gate_open", op = "eq", value = false }]
do = [
  { action = "set_var", var = "gate_open", value = true },
  { action = "move", entity = "gate", by = [0.0, 0.0, -6.0], ms = 2000 },
  { action = "spawn", entity = "getaway" },
  { action = "timer_start", timer = "escape", seconds = 60 },
]

[[scenario.rule]]
id = "r2"
name = "Bag at the drop"
when = { event = "zone_enter", entity = "drop" }
any = [
  { check = "in_vehicle", entity = "getaway" },
  { check = "var", var = "gate_open", op = "eq", value = true },
]
do = [{ action = "success" }]
else = [{ action = "message", text = "Bring the getaway car" }]
```

### Variables and timers

| Key | Variable (`[[scenario.var]]`) | Timer (`[[scenario.timer]]`) |
|---|---|---|
| `name` | 1 to 32 of `a-z`, `0-9` and `_`; a variable and a timer cannot share a name | the same |
| `scope` | `"shared"` (default): one for the instance; `"player"`: one for each participant, reset when the player leaves | the same |
| `type` | `"flag"` or `"int"` | — |
| `initial` | `false` or `0` by default | — |
| `hud` | — | a countdown label of up to 63 bytes on the HUD of the timer's players; without it, no countdown |

### Rules

| Key | Value |
|---|---|
| `id` | a document id |
| `name` | up to 48 bytes, one line |
| `enabled` | `false` keeps the rule but never fires it; `true` by default |
| `when` | one trigger |
| `if` | conditions that must all hold |
| `any` | conditions of which at least one must hold as well; none: no such requirement |
| `do` | actions that run when the conditions hold |
| `else` | actions that run when they do not |

A rule holds up to 8 conditions in `if` and `any` together and up to 32 actions in `do` and `else` together. `if` is
checked first, in order, and the first condition that does not hold decides; then `any`, until one holds. A condition
that fails with an error ends the firing: neither `do` nor `else` runs. An action of `do` that fails does not start
`else`.

| Trigger (`event`) | Keys | Fires when |
|---|---|---|
| `start` | | the instance starts |
| `join`, `leave` | | a player joins or leaves the instance |
| `zone_enter`, `zone_leave` | `entity`: a colshape | the player enters or leaves it |
| `checkpoint_enter` | `entity`: a checkpoint | the player enters the checkpoint the scenario gave them |
| `pickup` | `entity`: a pickup | the player picks it up |
| `vehicle_enter`, `vehicle_exit` | `entity`: a vehicle, or none for any | the player gets in or out |
| `death` | | the player dies |
| `timer` | `timer` | the timer runs out |
| `signal` | `name` | the game mode or an action sends the signal |
| `move_end` | `entity`: an object | the object ends a movement (`object_move_end`) |

| Condition (`check`) | Keys | Holds when |
|---|---|---|
| `var` | `var`, `op` (`eq`, `ne`, `lt`, `ge`), `value` | the variable compares so; `lt` and `ge` take whole numbers |
| `in_vehicle` | `entity`: a vehicle, or none for any | the player sits in it |

| Action | Keys |
|---|---|
| `move` | `entity`: an object; `by` or `to`: three numbers; `rot`: degrees to turn to in the same movement, the rotation kept without it; `ms`: 1 to 3600000, 1000 by default |
| `rotate` | `entity`: an object; `rot`: degrees; `ms` |
| `spawn`, `despawn` | `entity`: an object, a vehicle or a pickup, as `map:spawn` and `map:despawn` |
| `set_var` | `var`, `value` of the variable's type |
| `add_var` | `var` of type `int`, `value`: a whole number |
| `timer_start` | `timer`, `seconds`: 0.05 to 86400 |
| `timer_stop` | `timer` |
| `message` | `text`: 1 to 63 bytes; `subtitle`: up to 127; `seconds`: 0.5 to 300, 3 by default; `to`: `"player"` (default) or `"all"` |
| `give_checkpoint` | `entity`: a checkpoint of the map |
| `teleport` | `entity`: a point of the map |
| `give_weapon` | `weapon`: a weapon a player can hold; `ammo`: 0 to 65535 |
| `set_health` | `value`: 0 to 200 |
| `attach_bone` | `entity`: an object, worn by the player; `bone`: a `PedBone`; `offset`, `rot` |
| `success`, `fail` | `to`: `"player"` (default) ends the player's part, `"all"` ends the instance |
| `signal` | `name`: sent to the game mode and to the scenario's own `signal` rules |

Texts are one line without control characters. A key that a block does not take, an unknown trigger, condition or
action, a value out of its range and a list over its limit make the whole document invalid. A scenario holds up to 256
rules, 64 variables and 32 timers.

What a rule names is not checked against the document: an entity that is missing or of another family, a block that
leaves out its `entity` while its author has not picked one, an undeclared variable or timer, or a variable of another
type leave the map valid, so it can be saved while its author fixes the rule. Such a rule does not run. Only
`vehicle_enter`, `vehicle_exit` and `in_vehicle` read a missing `entity` as any vehicle.

A rule is disabled if its trigger can never supply the player required by one of its blocks.
This applies to `start`, shared timers and `move_end`. Blocks that require a player include `in_vehicle`,
player-specific variables and timers, `message`, `success` and `fail` targeting a single player,
`give_checkpoint`, `teleport`, `give_weapon`, `set_health` and `attach_bone`.
A `signal` trigger can supply a player, so the rule remains enabled. A player-specific block fails only
for the current invocation if the signal omits the player.

An object runs one movement at a time, so a later `move` or `rotate` of the same object in a rule replaces the earlier
one at once. A `move` with `rot` moves and turns together; a `move_end` rule starts what comes after a movement.

## Running a scenario

The game mode that loaded the map runs its scenario. The scenario runs in that resource, through the same `dlmp` API
the resource has, and can do nothing the resource could not do itself.

```lua
local map = assert(dlmp.load_map("heist", { virtual_world = 10 }))
local scenario = assert(map:start_scenario({
    on_end = function(outcome, player)
        -- "success" or "fail"; player is nil when the whole scenario ended
    end,
    on_signal = function(name, player) end,
    on_error = function(text) end,
}))
scenario:join(player)
scenario:signal("open_vault", player)
```

- `start` rules fire when the scenario starts. The rules of a player fire only while the game mode keeps the player in
  the scenario, from `scenario:join(player)` until `scenario:leave(player)` or the player leaves the server.
- A `"player"` variable or timer has its own value for each participant and starts over when the player joins again.
  A `"shared"` one is one for the scenario.
- For a single player, `success` or `fail` ends participation immediately and skips `leave` rules.
  The server removes the player's timers, countdowns, worn objects and checkpoints, then calls
  `on_end(outcome, player)`. A signal without a player causes that invocation to fail.
  With `to = "all"`, the scenario ends for everyone and calls `on_end(outcome, nil)`.
  The game mode handles rewards, scores and subsequent actions.
- A player's HUD shows one countdown, the timer that started last there. A shared timer's countdown also appears for a
  player who joins while it runs. The game mode's `dlmp.show_countdown` uses the same place: it replaces the
  scenario's countdown, and the scenario hides whatever is there when its timer stops or the player's part ends.
- `signal` actions reach `on_signal` and the scenario's own `signal` rules; `scenario:signal` sends the game mode's.
  Each sending runs the rules of its name once, so two rules that send one signal run its rules twice. A signal sent
  again while its own rules still run is a loop: the repeat is dropped and reported once. One event, with everything
  its rules and the game mode's answers raise, sends at most 64 signals; the rest are dropped, reported once, and
  `scenario:signal` returns nil and why. If `on_signal` ends the sender's part or begins a new one, the signal reaches
  no rules and the sending rule stops.
- `attach_bone` gives each player a copy of the named object's model; it goes when the player leaves.
- A rule that names something the map lacks is off for the whole run. An action that fails ends that firing of its
  rule; the next firing tries again. Both are written to the server log and passed to `on_error`; the resource keeps
  running.
- `on_trace`, for an editor or a test, hears each firing once it is over: the rule, its event and player, the
  condition that did not hold, whether `do` or `else` ran and how many of its actions, the error and the outcome. A report that belongs to no firing, such
  as a dropped signal or a rule that is off, comes as an entry of its own, with the rule's id when it is about one. The Studio's Last run log is built from it.
- One scenario runs per loaded map. `map:unload()` and `scenario:stop()` end it without firing `leave` rules; the map's
  entities stay as they are until the map is unloaded.
