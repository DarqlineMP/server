# Resources replace the game's models with their own, for every player or the players a script chooses

Status: Accepted (2026-12-03); revised 2026-12-11: a replacement, and a texture of
[ADR 0082](0082-retexturing-game-models.md), is shown to every player or to the players a script chooses.

## Context

A resource can add models under numbers of their own ([ADR 0074](0074-resource-models.md)), and every object, vehicle
and ped of such a model is one the resource placed. Servers also want to change what the game already shows: a city
block with buildings of the server's own style, a bin or a street lamp redrawn, a weapon with a new look, a game car or
skin swapped for a custom one wherever it appears. The map places thousands of buildings and props that no resource
created, and those entities exist before any resource runs.

The client can give every entity of a game model number another model's mesh and collision: the map's buildings and
street furniture, objects placed by the server, pickups and weapons in hand, including the entities that already stand
when the replacement arrives and those the game streams in later. It can also take the replacement away again, and the
game's own model returns. A vehicle or a ped already shows a resource model by being created as that model, which keeps
every feature of its game base.

Servers also want a look that only some players see: detailed cars for those who ask for them, light models for a
player on a weak computer, a uniform or a map style only inside one game mode. The choice belongs to the gamemode, which
keeps a player's settings and knows the mode they are in, and a client that does not show a replacement should not
spend memory on it.

## Decision

- **Declaration.** A model in `resource.toml` may name the game model it replaces: `replaces = <number>`. The
  replacement is a resource model like any other, with its own number, file and limits; `replaces` makes every entity
  of the game number draw as it while the resource runs and the player sees it.
- **What replaces what.** An object model replaces a game object model that a resource could place, including the map's
  buildings and props of those numbers, or a weapon model. A vehicle model replaces the game vehicle it is built on: its
  `replaces` equals its `base` ([ADR 0079](0079-resource-vehicles.md)). A train carriage, which the game creates only
  with its engine, is a base only of a model that replaces it, and the carriages of every train draw as that model. A
  ped model likewise replaces its base skin ([ADR 0080](0080-resource-peds.md)). The server refuses a start that
  replaces a number of another kind or a number the game does not have. A replacement has no broken look, pieces,
  hours or moving parts ([ADR 0083](0083-breakable-timed-animated-resource-models.md)): it draws the game's entities,
  which the game breaks, times and animates by its own rules.
- **One replacement a number.** A game model number has at most one replacement at a time. The start of a resource
  that replaces a number another running resource replaces is refused, and the error names both
  ([ADR 0092](0092-values-several-resources-set.md)).
- **Who sees it.** A replacement, and a texture under `[textures]` ([ADR 0082](0082-retexturing-game-models.md)), takes
  `players = "all"`, the default, or `players = "chosen"`. With `"all"` every player sees it until a script hides it
  from them; with `"chosen"` nobody does until a script shows it to them. `players` on a model that replaces nothing
  refuses the start. `Player:show_replacement(model, shown)` and `Player:show_retexture(model, texture, shown)` show or
  hide one for one player, and `Player:is_replacement_shown` and `Player:is_retexture_shown` read the result. A call
  names the game model, and the texture's name, because each has one holder among the running resources, so any
  resource may call it; a call fails when no running resource declares what it names. A choice is the player's state:
  the last call applies, and it lasts until the player leaves or the declaring resource stops. It does not depend on the
  player's virtual world or interior.
- **What changes.** Every entity of the number draws the replacement's mesh and materials on every client that shows
  it and loaded it: the entities standing when the replacement arrives and the ones the game streams in or creates
  later. An object collides by the replacement's collision on each client, as a resource model does. A weapon in a
  hand, on the ground or placed as an object draws the replacement and has no collision, as the game's weapons do. A
  vehicle draws, frames and collides as its replacement. A ped draws as its replacement. When the resource stops or the
  player's choice hides it, every entity shows the game's model again, changed where it stands.
- **What stays the game's.** Everything but the look and the local collision follows the game number: an object's mass,
  how it breaks and what its broken pieces look like, a weapon's behavior and its icon on the HUD, a vehicle's handling,
  sound and features, a ped's voice and walking style. The merged scenery the game draws far away is part of the map's
  baked art and keeps the game's look; a replacement shows within the distance the map draws single buildings.
- **Authority.** The server does not change any rule for a replaced number: Lua sees the game number, entities keep it,
  and line-of-sight and movement checks keep using what they used before. The one exception is the hit check on a
  placed object: while a replacement runs, the server checks a hit that a client reports on an object of the replaced
  number against the larger of the game model's reach and the replacement's reach, times the object's scale. The reach
  is only an upper bound on where a hit can land, so the larger one is right for a client that shows either model. The
  server keeps no geometry of the map's buildings, so their replacement changes nothing there. A client that could not
  load the replacement shows the game's model and collides with it.
- **Wire.** The registry of resource models announces with each model the game number it replaces, before any entity
  could show it. For every run that replaces or retextures, the server sends each player one bit for each of the run's
  replacements and textures, after the run's textures and again whenever a choice changes it. A client shows nothing of
  a run's replacements and textures until it has those bits, and applies a replacement once its model is loaded. A
  hidden replacement or texture is not loaded and takes no part of the image budget; the run's client files still
  download as one set ([ADR 0049](0049-resource-client-files-and-views.md)).

## Consequences

- A server reshapes the game's world without placing anything: a building replaced once is replaced wherever the map
  puts it, and nothing has to follow the map's streaming. It offers detailed or light models as a setting and gives a
  mode its own look without a resource per mode.
- A replacement collides only on clients, but a hit anywhere on a much larger replacement still counts as a hit on the
  object. A much smaller one leaves the game model's reach in place, so the server accepts hits in the empty space
  around it that the game's model would have filled.
- Players who see different replacements with different collisions see different shapes of the world: one may stand
  on or shoot through something another does not see. No rule of the server depends on a client's collision. A server
  that needs one shape for everyone keeps such replacements for every player or gives them the game model's shape.
- A vehicle that a player sits in when its replacement arrives or goes changes for that player once they leave it;
  everyone else sees it change at once, where it stands and as frozen as it was.
- Breakable objects break into the game's pieces, and the far scenery and the HUD's weapon icons keep the game's art.
- A client downloads the files of hidden replacements with their resource and keeps them in its cache.
- MTA replaces models on each client with `engineReplaceModel` and `engineReplaceCOL`, at any time and without the
  server knowing. Here the server declares replacements per resource, and a script chooses which players see them. See
  [migration](../migration/features.md).

## Alternatives considered

- **Replacements that stack, with an order between resources.** Every author would have to learn the order. Rejected.
- **One choice for a whole resource.** A resource as a pack that a player takes or leaves is simpler to call, but a
  player could not pick single cars without a resource for each. Rejected.
- **A world scope in the declaration.** The client would switch looks as the player changes worlds by itself, at the
  cost of more state on the server and the client; a gamemode does the same with two calls. Rejected.
- **The game's collision for a replacement some players see.** A vehicle's collision is part of its model, and an
  object whose mesh differs from the game's still looks unlike what it collides as. Rejected.
- **Downloading only the files of what a player sees.** A run's files are one manifest that a client fetches whole, and
  its views and models rely on the run being ready as a set. Rejected.
