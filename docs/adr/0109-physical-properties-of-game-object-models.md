# Resources set the physical properties of the game's object models, for every player

Status: Accepted (2026-12-08)

## Context

The game moves some objects of its map by itself: a car knocks a lamp post over, a fence breaks, a blast throws a crate.
How such an object moves comes from a record of its model: its mass and turn mass, how much speed it keeps against the
air, how it bounces, how deep it floats, how hard a hit must be to uproot it from its base, and how much damage a
collision does to it. The game shares one record between many models and keeps all of them in a table that it fills
almost completely, so a model cannot get a record of its own there. The client can still give a model a record that it
holds itself.

The objects a server places do not move by themselves: the server fixes them in place and protects them, and only the
server breaks them. A model's physical properties therefore matter for the movable objects of the game's map, which
every client moves on its own, as it does today. Servers ask for lamp posts that cars cannot knock down, crates that
fly further, fences that do not break.

## Decision

- **Call.** `dlmp.set_model_physics(model, properties)` gives an object model of the game physical properties of its
  own, and `dlmp.reset_model_physics(model)` gives it the game's back. The model is a game object model that the game
  moves, that is, one that has a physical record in the game. A model the game never moves (a building's model),
  vehicle, ped and weapon models, and resource models are refused: the objects of a resource model are always placed by
  the server.
- **Properties.** A table of:
  - `mass`, in kilograms;
  - `turn_mass`, how hard the object is to turn;
  - `air_resistance`, the share of its speed the object keeps against the air at each step, from 0 to 1;
  - `elasticity`, how much it bounces, from 0;
  - `submerged`, the percentage of the object that is under water when it floats; above 100 it sinks;
  - `uproot_limit`, how hard a hit must be to tear a post-like object off its base;
  - `damage_multiplier`, how much damage a collision does to the object, 0 for none;
  - `fixed`, true to keep the object where it stands whatever hits it.

  A property left out keeps the game's value for the model. Ranges and the refusals of out-of-range values are part of
  the implementation and the scripting documentation.
- **What changes.** The objects of the model that the game creates from then on, and those already in the world. The
  objects the server places stay fixed and protected whatever the model's properties.
- **Several resources.** The latest call applies ([ADR 0092](0092-values-several-resources-set.md)): each resource holds
  at most one value per model, a reset or the stop of the resource removes it, and the most recent remaining value
  applies again, or the game's own. Values do not merge property by property.
- **Every player.** The properties are the server's: every player gets the same, and a player who joins later gets them
  before any object could show.
- **Replaced models.** A game model number replaced by a resource model ([ADR 0081](0081-replacing-game-models.md)) moves
  by its number's properties.
- **Authority.** The server decides the properties; each client moves the map's movable objects by itself, as before.
  The server keeps no state of the map's movable objects, and none of its checks depends on them.

## Alternatives

- **Groups, as in the game's table.** A model would pick a group and a script would change a group's values. Each group
  is shared by up to dozens of models, so a change reaches models the author did not mean, and no free group is left
  for a model that needs its own values. A model that should behave like another one gets the same effect with that
  model's values.
- **Properties for resource models.** Their objects are always placed by the server, fixed and protected, so nothing
  would use them. They can come when the server places objects that move.
- **A field in `resource.toml`.** The models are the game's, and a script needs to change them while it runs, such as
  during a race only.

## Consequences

- A server keeps lamp posts standing or makes crates lighter for everyone with one call per model.
- The map's movable objects still move separately on each client: a crate pushed on one client is not pushed on the
  others.
- MTA's `engineSetModelPhysicalPropertiesGroup` and `engineSetObjectGroupPhysicalProperty` change groups on one client.
  Here the server sets a model's own values for everyone, and stopping the resource takes them back.
