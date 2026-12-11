# Resource object models break into a look of their own and pieces, show by the hour and move their parts

Status: Accepted (2026-12-03); revised 2026-12-11: broken objects throw pieces. Builds on the object models of
[ADR 0074](0074-resource-models.md).

## Context

The game's own object models come in more kinds than a plain mesh. A barrier or a tree has a damaged look that replaces
it once it breaks; lit windows and night props are drawn only between two hours of the day; windmills, oil pumps and
doors move parts of themselves. A resource model ([ADR 0074](0074-resource-models.md)) is a single still mesh: the game
cannot break its objects, and they look the same at noon and at midnight. Maps that want a breakable fence, a sign that
lights at night or a turning fan of their own have no way to say so.

The client can give a resource model each of these behaviors with the game's own machinery or next to it. It can draw
a second mesh in place of the first when an object breaks, and keep its collision off as the game does for a broken
object. It can mark a model as one of the game's timed models, so the game itself creates and removes the model's
objects as the clock passes the model's hours. It can attach moving parts to an object's engine actor and move them
every frame.

When the game breaks a fence or a pallet of its own, boards fly apart, bounce off each other, fall to the ground and
disappear a few seconds later, with engine assets made for each such model. The client can build a physics body for any
mesh it makes at runtime, the box around the mesh, and pieces built that way fly, collide with each other and land on a
floor that the client places on the ground, without any asset shipped with the game.

What is left to decide is how an author declares these, how pieces fly when the gamemode breaks an object without a
point or direction of impact, what the server controls, and what it may cost.

## Decision

- **Broken look.** A glb may contain a mesh named `broken`: it is not drawn while the object is intact and is drawn
  instead of the rest of the model once the object breaks. As with the game's objects, only the gamemode breaks an
  object and restores it (`Object:set_broken`); shots, explosions and vehicles do not. A model with a broken look, or
  with pieces, can be broken; any other model cannot. A
  broken object of a resource model has no collision, like any broken object, and the server's hit checks treat it so.
- **Hours.** A model may declare `hours = [on, off]` in its `[models.<name>]` table, two whole hours from 0 to 23 that
  differ. Each client draws the model's objects while its game clock is at or past `on` and before `off`, wrapping
  through midnight when `off` is smaller; the game creates and removes them as the clock moves. An object keeps its
  collision all day, as the game's own timed models do: a gamemode that wants an object gone by day removes it. The
  clock is the one the server sets for each player. A resource may change the hours while it runs
  ([ADR 0104](0104-hours-of-time-models.md)).
- **Moving parts.** A glb may carry animations: the first one plays in a loop on every object of the model. Each node
  that it moves, with the nodes under it, becomes a part that is drawn apart from the rest and moves by the
  animation's translation, rotation and scale keys, sampled linearly or by steps; cubic spline keys refuse the start.
  Parts are drawn only: the model collides by its collision file or collision mesh as before, and a moving part
  collides with nothing. Each client plays the loop from the moment it shows the object, so two players can see a
  part at different points of the loop. A broken object draws its broken look without parts.
- **Pieces.** A glb may contain a node named `pieces`: each node directly under it, with the nodes under that, is one
  piece. Pieces are drawn only while they fly; the broken look stays as the still remains of the object, and a model
  with pieces and no broken look draws nothing once they are gone. When an object breaks in front of a player, that
  player's client starts each piece where it stands on the intact model and throws it outward from the middle of the
  pieces and upward at a fixed speed, with a spin. Pieces collide with each other and with a hidden floor on the
  ground under them, each as the box around its triangles; they collide with nothing else, and nothing collides with
  them: not players, vehicles, bullets or the map. They disappear about five seconds after the break, and restoring
  the object removes them at once. A player who sees the object only after it broke sees the broken look without
  pieces. A piece has no animation and lies outside the broken look and the moving parts.
- **What stands still.** The game draws an object by a mesh that stands still, so a model draws some triangles outside
  the broken mesh and the moving parts, and those are what collide when the model has no collision file or mesh. A
  moving node lies under no other moving node and outside the broken mesh, and has a translation, rotation and scale
  rather than a matrix.
- **Replacements.** A model that replaces a game model ([ADR 0081](0081-replacing-game-models.md)) has no broken look,
  pieces, hours or moving parts: it draws the game's entities, which the game breaks, times and animates by its own
  rules.
- **Budgets.** Up to 16 moving nodes and 4096 keys in all, an animation of up to 600 seconds, and up to 32 pieces; the
  broken mesh, the parts and the pieces count toward the model's vertices, triangles and materials as any other mesh of
  the glb.
- **Compiled on the server.** The server checks all of this when the resource starts and writes the broken mesh, the
  pieces, the hours, the parts and the animation into the model file; the client checks the model file again.

## Consequences

- Authors keep working in one glb exported from common tools: a broken look is a mesh in the same file, a part is an
  animated node, and hours are one line of the manifest.
- Breaking stays the gamemode's decision on every model, so a resource model breaks in front of every player at once
  and a late joiner sees it broken.
- Parts and pieces are not synchronized between players and never block anything: two players see pieces land in
  different places, and a gameplay mechanism (a gate, a lift) is still an object that the gamemode moves.
- The flight of pieces is the same for every break, since the gamemode breaks an object without saying where it was
  hit. A long thin piece is best modeled along an axis, since it collides as its box.
- Hours change only what is drawn, so the server's view of the world does not depend on any player's clock.
