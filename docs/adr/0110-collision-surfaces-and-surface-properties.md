# Resource models give their collision surfaces, and resources set surface properties for every player

Status: Accepted (2026-12-08); tyre grip and stairs are not surface properties: SA DE does not read the first, and
the effect of the second is not confirmed

## Context

Every triangle, sphere and box of a collision has a surface of the game: tarmac, short lush grass, wooden planks, glass,
179 in all. The surface decides how tyres grip and how much less they grip in the rain, which marks the tyres leave,
which effect a bullet makes where it hits, whether bullets and the camera pass through, whether a character can jump up
a steep slope or climb over it. The game holds the properties of each surface once for the whole world and reads them as
it plays, so a change applies at once to every collision of that surface, the map's and the models' alike. The set of
surfaces is fixed: a new one cannot be added.

A resource model collides by a COL file or by triangles of its glb ([Models](../scripting/resources.md#models)). A COL
file names a surface for each triangle, sphere and box. Triangles from a glb all get the default surface, so a ramp of
wood sounds and shoots like concrete.

## Decision

- **Surfaces of a glb collision.** `surfaces` in `[models.<name>]` maps names of the glb's materials to names of
  surfaces. The collision triangles taken from the glb, from the mesh named `collision` or from the drawn triangles,
  get the surface of their material; a material not in the map gets the default surface. A name of a material that
  the glb does not have or of a surface that does not exist refuses the start. A COL file keeps the surfaces it
  names, and the key next to one refuses the start. The key is for object models; vehicles keep the game's surface of
  a car body.
- **Names.** Surfaces are named in lower case after the game's own names (`tarmac`, `grass_short_lush`,
  `wood_solid`, `glass`); the catalog of surfaces lists all of them with what each does in the game.
- **Surface properties.** `dlmp.set_surface(surface, properties)` gives a surface other properties for every player,
  and `dlmp.reset_surface(surface)` gives it the game's back. The properties are:
  - `adhesion`, how it slides against other surfaces, tyres included: `rubber`, `hard`, `road`, `loose`, `sand` or
    `wet`;
  - `wet_grip`, how much of the grip of tyres the rain takes away or adds;
  - `skidmarks`, the marks tyres leave: `normal`, `mud` or `sand`;
  - `bullet_effect`, what a bullet throws up where it hits: `none`, `sparks`, `sand`, `wood` or `dust`;
  - `shoot_through`, whether bullets pass through it;
  - `see_through`, whether the camera passes through it;
  - `steep_slope`, whether characters cannot jump up it;
  - `climbable`, whether characters can climb onto it.

  A property left out keeps the game's value. The hole and debris a bullet leaves follow the surface itself, whatever
  its properties, but with `bullet_effect` set to `none` a bullet leaves no hole and no debris either.
- **What changes.** Every collision of the surface for every player: the map's, the server's objects', the resource
  models', from the moment the call reaches a player.
- **Several resources.** The latest call applies ([ADR 0092](0092-values-several-resources-set.md)): each resource holds
  at most one value per surface, a reset or the stop of the resource removes it, and the most recent remaining value
  applies again, or the game's own. Values do not merge property by property.
- **Every player.** A player who joins later gets the properties before entering the world.
- **Authority.** Surfaces change play: how vehicles drive, what shots hit, how characters move. The server decides them
  for everyone. The server has no geometry of the world and none of its checks depends on surfaces; a client checks
  each value it receives before it applies it.

## Alternatives

- **New surfaces.** The game's set of surfaces is fixed. A resource that needs a surface of its own takes one the map
  hardly uses and sets its properties.
- **Properties per model.** The game holds properties per surface, not per model. A model chooses surfaces for its
  collision, and a surface carries the properties.
- **Surfaces in the glb itself, as custom properties of a material.** Most exporters can write them, but an author
  would have to export the model again to change a surface, and the manifest already names everything else a model
  draws and collides with.
- **Tyre grip of a surface.** The game's data gives every surface a tyre grip, but SA DE never reads it: tyres grip
  by the adhesion of the surface and lose grip in the rain by its wet grip.
- **Other properties of the game's surfaces** (stairs, wheel spray and dust, footsteps, sounds, plants growing on it).
  They are not offered until their effect in SA DE is confirmed.

## Consequences

- A wooden ramp from a glb throws wood chips when shot, and a chain-link fence lets bullets through, without a COL file.
- A server makes ice from a surface of its choice or lets bullets pass a kind of fence everywhere with one call.
- A change to a surface reaches the whole map: an author who wants a surface for their own models only picks one the
  map hardly uses.
- MTA's `engineSetSurfaceProperties` changes a surface on one client. Here the server sets it for everyone, and
  stopping the resource takes it back.
