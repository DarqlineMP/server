# Resources remove the game's buildings by model and sphere, per world scope

Status: Accepted (2026-11-29)

## Context

Maps often need the game's own buildings out of the way: a house where an arena stands, a fence across a new road,
street furniture in a parking lot. The buildings are not server entities: every client loads them from the game's
files and streams them in and out as the camera moves, so they have no ids the server could name, and a client creates
the same building again each time it comes back into range. The server has no geometry of the game's world at all.
Wire details are on the [world](../protocol/world.md#buildingremoval-0xab) page.

## Decision

- **A removal is a resource element in a world scope.** A resource creates a removal with
  `dlmp.remove_buildings`: a model and a sphere (center and radius), in a virtual world and interior. A player sees the
  game's world without the matching buildings while they are in that scope; a player in any other scope sees the
  original world. Changing scope therefore puts buildings back or takes them away. A removal belongs to the resource
  that created it and is gone when the resource stops.
- **Buildings are named by model and position, not by id.** A building matches when its model is the removal's model
  and its origin lies within the sphere. One record per model, as in the map files of the game: a building's
  low-detail model is a separate model and needs its own record. A removal without a model matches every building in
  its sphere, which clears a site with one record; its radius is limited to 250 m so that one record cannot empty a
  district.
- **Removals add up.** A building stays removed while any removal shown to the player covers it, whichever resource
  owns it; destroying one removal brings back only what no other removal still covers.
- **The client applies, the server only decides who sees what.** The client hides the building's look and its
  collision, and does it again whenever the game creates the building anew as the player moves. Nothing a client
  reports depends on it, and the server's own checks do not use the game's geometry, so a removal changes no server
  rule.
- **Limits.** At most 1024 removals exist at once, and a player is shown the 1024 nearest of their scope. A radius is
  above 0 and up to 1000 m, the center within world bounds, the model one that `create_object` accepts.

## Consequences

- A removed building is gone for everyone in the scope at once, collision included, so players of one scope agree on
  where they can walk and shoot.
- The game draws distant parts of the world from prebuilt simplified meshes. A removed building is still visible in
  them from roughly 0.5 km away and farther; up close it is gone.
- A removal does not touch the server's own objects, vehicles or players, even inside its sphere.
- A building that the game builds over several models (a house and its separate entrance, for example) needs a record
  for each model, or a removal without a model.
