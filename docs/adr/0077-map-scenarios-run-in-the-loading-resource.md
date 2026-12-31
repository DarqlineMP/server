# Map scenarios run in the resource that loads the map

Status: Accepted (2026-12-01); clarified 2026-12-01: a rule has OR conditions (Any) and an Else branch

## Context

Map authors want gameplay logic without writing code: a gate opens when a player steps into a yard, cars appear, a
countdown starts, and leaving the area fails the attempt. The logic belongs to the map, because it names the map's
entities, and it has to keep working when the map is edited and saved again.

Maps are documents that the core validates and a resource loads into a virtual world; the loading resource owns what
the map creates ([ADR 0043](0043-edit-session-and-map-documents.md)). Resources are isolated from each other:
exports copy plain data and never pass handles ([ADR 0025](0025-resource-exports-and-reload.md)), a resource cannot look
up another resource's elements by id, and resources have no events of their own to send each other. Where the logic
runs therefore decides what it can reach.

## Decision

- **The scenario is part of the map document.** A `scenario` section declares variables and timers and lists rules.
  A rule has one trigger (When), conditions that must all hold (If), alternatives of which one must hold as well (Any),
  actions run in order when the conditions hold (Do) and others when they do not (Else), and names entities by their
  document ids. The core validates the section together with the rest of the document on save, read and load:
  its shape, the known triggers, conditions and actions, the types of their values and the limits. A rule that names an
  entity the document no longer has is not a document error, so a map stays savable while its author fixes the rule.
- **It runs in the resource that loaded the map.** `map:start_scenario(opts)` starts a scenario instance in the calling
  resource. The executor is Lua that ships with the server and runs in that resource's virtual machine. It uses only the
  public `dlmp` API and can do nothing the resource could not do itself. The entities, their events and the game mode's
  callbacks all live in one virtual machine.
- **The game mode decides who takes part.** It adds and removes players with `join` and `leave`; a player who
  disconnects leaves. Events of other players do not trigger rules. A variable or a timer is either shared by the
  instance or kept per participant and reset when the participant leaves.
- **Outcomes end participation, and the game mode decides what follows.** A success or failure for one player removes
  that player from the instance and calls `on_end(outcome, player)`; for everyone it ends the instance and calls
  `on_end(outcome, nil)`. Named signals go both ways: `on_signal` receives the scenario's signals and `signal` sends the
  game mode's. Rewards, scores and restarts stay with the game mode.
- **Signals cannot run away.** Each sending runs the rules of its name once. A signal sent again while its own rules
  still run is a loop and is dropped; one outside event, with everything its rules and the game mode's answers raise,
  sends a bounded number of signals. A signal belongs to the part of the player that sent it: if `on_signal` ends that
  part or begins a new one, the signal reaches no rules. A loop is reported once per signal name and an exhausted budget
  once per event, like any other rule error.
- **Player-specific blocks require a compatible trigger.** If the trigger can never supply a player
  (scenario start, a shared timer or the end of an object's movement), the server disables rules that
  require one, just as it disables rules that reference missing entities.
- **A broken rule does not stop the scenario.** A rule that names a missing entity is turned off when the instance
  starts, with one log line. An action that fails ends that firing of its rule with a log line, and the next firing
  tries again. Neither stops the instance or the resource.
- **Entities can wait for a rule.** An object, a vehicle or a pickup marked `spawn = false` is validated with the map but
  not created by `load_map`. `Map:spawn(id)` creates it in its document state; a live one is removed first, so the
  entity starts over. `Map:despawn(id)` removes it, and a document id has at most one live entity. Rules and game modes
  use the same two methods.
- **A document says when it needs these features.** A map with a `scenario` section or a `spawn` field is format
  version 2, and `save_map` writes the lowest version that describes the document. The server reads both versions; a
  server that knows only version 1 refuses such a map instead of placing entities that should wait and dropping the
  logic.

## Consequences

- A game mode gets a map's logic with a few lines: load the map, start the scenario, add the players, handle `on_end`.
- The editor can play a scenario through the same API: it loads the map as edited (the draft, or the saved file when
  nothing changed) into its own virtual world, with the author as the only participant, so a test run never changes
  the entities being edited. `load_map` reads the draft when asked with `autosave = true` (ADR 0043).
- Each new trigger, condition or action is a change to the map format and to the executor, made when a real activity
  needs it. Every block maps to an existing SDK call.
- The executor is limited by what the public API offers. Logic the vocabulary cannot express is written in Lua by the
  game mode, which can exchange signals with the scenario.
- A scenario cannot act on entities of another map or another resource.

## Alternatives considered

- **A separate scenario resource.** It cannot reach entities that another resource loaded or call back into the game
  mode. Making it work would need a lookup of other resources' elements by id and events between resources, and the
  map's entities would no longer belong to the game mode.
- **An executor written in Rust in the core.** It would be faster and stricter, but logic that can be written with the
  public API would move into the core and grow it with every new block, and a scenario could do things a resource
  cannot.
- **A Lua file copied into each game mode with the map.** No core change, but copies drift apart, and nobody would own
  the format of the section.
- **Validation only in the executor.** The format would live in one place, but `save_map` would accept a broken scenario
  and the map format would stop being one contract of the core.
- **Hiding entities in an unused virtual world instead of `spawn = false`.** A hidden vehicle stays in the world, can be
  taken from there, and returning it to its pose needs its own code.
- **Keeping format version 1.** Older servers ignore unknown fields, so they would place the waiting entities and skip
  the logic without a word.
