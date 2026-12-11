# Resources set how far a model draws, for every player

Status: Accepted (2026-12-03); the limit of 1024 models added with the implementation (2026-12-03); one holder kept as the exception to [ADR 0092](0092-values-several-resources-set.md) (2026-12-04)

## Context

Each object model of the game has a draw distance of its own: a barrel shows up about 90 m away, a fence or a jet door
somewhat further. A server that builds with objects often needs more. A ramp, a race checkpoint gate or a landmark
placed by a map should be seen from far away, while a field of small props would cost less if it drew only up close. A
resource model takes the draw distance of the game model it is based on, which rarely suits it.

The client can change the distance at which every entity of an object model draws, in both directions, from the next
frame and without recreating the entities: the objects a server places and the game's own map buildings of that number.
The two kinds differ in one way. An object stays in the world as long as the server shows it, so its model's draw
distance is the whole story. A map building exists only while the client has the detailed map around the camera, about
160 to 320 m depending on the player's draw distance setting; further away the game draws the area from prebuilt merged
meshes that keep the game's look. A building can therefore draw closer than the game's distance, but not further than
the detailed map reaches.

An object already has a `stream_distance`: how far from a player it is shown at all. That is per object and decides
what the client knows about; the model's draw distance decides what it draws.

## Decision

- **Call.** `dlmp.set_model_draw_distance(model, meters)` sets the draw distance of an object model: a game object
  model number, as `dlmp.create_object` takes, or the number of a resource object model from `dlmp.get_model`. Vehicle,
  ped and weapon models are refused. `dlmp.reset_model_draw_distance(model)` gives the model its own distance back.
- **Range.** 1 to 750 m. The distance is measured from the camera to the entity and means the same for every model,
  whatever the game's own value.
- **What changes.** Every object of the model draws while the camera is within the distance and does not draw beyond
  it, the objects present when the call is made and the ones shown later. An object is drawn only while both its
  `stream_distance` and its model's draw distance reach it. The game's map buildings of the number draw no further than
  the distance, and no further than the detailed map whatever the distance; the merged meshes of the far map keep the
  game's look. A part of a building that the game draws at any distance, or that hands over to the merged mesh of its
  area, keeps the game's distance.
- **One resource a model.** A model has at most one draw distance at a time. The resource that set it may set it again
  or reset it; a call from another running resource for the same model fails, and the error names the resource that
  holds it. The setting ends when its resource stops, and a resource model's setting also ends when the resource that
  declares the model stops.
- **Limit.** At most 1024 models have a draw distance at a time, so a player who joins gets them all in a few packets;
  a call for another model past that fails.
- **Every player.** The distance is the server's, not a player's preference: every player sees the same, and a player
  who joins later gets the distances in force before any object could show.
- **Replaced models.** A game model number replaced by a resource model ([ADR 0081](0081-replacing-game-models.md))
  draws the replacement as far as its number's distance says.
- **Authority.** A draw distance changes only the look. Collision, hit checks, streaming of entities to players and every
  rule stay as they are: an object beyond its draw distance still collides.

## Alternatives

- **A distance per object.** The server already decides per object whether a player has it, with `stream_distance`.
  The draw distance of the game's own buildings exists only per model, and a per-model value is what other platforms
  expose, so one per model keeps both kinds of entity under the same rule.
- **The latest call wins, or the smallest value wins.** Either lets two resources undo each other without noticing. One
  holder per model matches retextures ([ADR 0082](0082-retexturing-game-models.md)) and gives the author a clear error.
- **Up to 1500 m, the largest `stream_distance`.** Past about 750 m the client would have to create the drawn entities
  itself instead of the game. The range can grow if servers need it.
- **A field in `resource.toml`.** A manifest suits a model the resource declares, but a script also needs to change the
  game's models and to change a distance while it runs, such as making a race's gates visible only during the race.

## Consequences

- A map maker makes a landmark visible across the area, or trims a field of props, with one call per model.
- The game's buildings cannot be pushed past the detailed map: a server that needs a building seen from far away places
  it as an object of its own.
- MTA's `engineSetModelLODDistance` changes a model on one client, at any time and without the server knowing. Here the
  server sets it for everyone, and stopping the resource takes it back. SA:MP and open.mp take a draw distance per object
  in `CreateObject`; in DarqlineMP that is `stream_distance`.
