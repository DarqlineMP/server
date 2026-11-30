# Resources set the sea level per world scope

Status: Accepted (2026-11-29)

## Context

Gamemodes flood the city or drain the bay: a rising tide that drives players to the rooftops, a race across a dry
seabed. Water in the game is one table of heights that every client loads from the game's files. Both the water a
player sees and the water the game simulates read it every frame: where a body swims, drowns or floats, and where a
boat stays up. Moving those heights on one client and not on another would put two players of the same world in
different water. The server already uses the game's water heights to judge drowned vehicles and bodies hanging in the
air. Wire details are on the [world](../protocol/world.md#waterlevel-0xac) page.

## Decision

- **A sea level is a resource element in a world scope.** A resource sets one with `dlmp.set_sea_level`: a height and
  a virtual world and interior. Every client in that scope moves the game's sea within the map to the height. Clients
  in any other scope keep the game's own sea, so a change of scope changes the sea. A sea level belongs to the resource
  that set it, and the resource's stop removes it.
- **The latest level of a scope wins.** Levels in one scope do not add up. The one set last applies while it exists;
  resetting it with `dlmp.reset_sea_level` or stopping its resource brings back the level set before it, or the game's
  own sea.
- **Only the sea within the map moves.** The client moves the water at the sea's height inside the map's 6000 m square
  and leaves the rest alone:
  - The sea beyond the map's edge keeps the game's height, so a flooded map has a step there.
  - Lakes, rivers and pools above the sea keep their heights. The game hides about half of them and draws the visible
    water with separate meshes, so raising them would give water nobody sees.
  - Water inside interiors keeps its height.
- **The server's rules follow the level.** The server checks a reported drowning and a body that seems to hang in the
  air against the sea level of the body's scope, so a flood does not flag swimmers and a drained bay does not let a car
  drown on dry ground. The level applies only over the ground the game's sea polygons cover, which the server keeps as
  rectangles; a flood does not let a car drown on a street inland. A client has a level only once it arrives, so the
  server judges each player by the levels it sent that client: the last one the client is known to have, and every one
  sent since. Movement frames are not ordered, but a client applies a level at its next frame, so for movement a level
  the client acknowledged more than a second ago is known. A drowning report travels on the client's ordered reliable
  stream and may wait there behind an earlier event the client resends, for as long as the loss lasts. So the client
  confirms each level it applied with a packet on that same stream, and for reports a level is known once that
  confirmation arrives: every report sent under an earlier level arrives before it, however long the stream holds it.
  A level is sent under an event id of its own, so a confirmation names exactly one level. A change the server has not
  sent yet, such as a level set and reset in one callback, counts for nobody.
- **A client that never confirms keeps the earlier levels for its own reports.** No time limit would be safe: an honest
  report may wait on the stream for as long as the loss lasts. Such a client can report a drowning only where a level
  sent to it reached, and only for a vehicle it controls, which its frames can already wreck by lowering its health.
  At most 32 levels sent to a player wait for its confirmation. Past that the server sends that player no new level
  until it confirms one, and then sends the level its scope has at that moment: the client applies only the latest
  level anyway.
- **Limits.** A level is from −100 to 900 m; the game keeps water above 950 m for interiors. At most 256 sea levels
  exist at once. A change reaches a client as one reliable event, so a gradual flood is a timer that sets new levels.

## Consequences

- Everyone in a scope sees the same sea and meets it in the same place, with or without a boat.
- A flood covers only the ground under the game's sea polygons. On parts of the coast they reach some way inland, over
  beaches for example; past them the ground stays dry and the raised surface ends at the polygon's edge.
- A drained sea shows the seabed the game was built with, its plants and rocks included.
- A sea level does not move the server's own objects, vehicles or players.
