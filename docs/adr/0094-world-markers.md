# World markers are their own element, apart from checkpoints and objective markers

Status: Accepted (2026-12-04)

## Context

Gamemodes coming from MTA place markers in the world: a cylinder at a mission start, an arrow over a door, a ring to fly
through, a glowing corona. Everyone in a world sees them, or one player does, and walking into one starts something.

The platform already had two things called markers. A checkpoint is the race gate of one player, at most 16 per player,
with a next point to aim at. The on-screen objective marker, then created with `dlmp.create_marker`, is an icon and a text
drawn over the world at any distance. Neither fits: a checkpoint has one player and a race shape, an objective marker
has no place in the world to enter. The name `create_marker` also no longer said which of the markers it made.

The game draws cylinders, arrows and rings from a small pool it shares with the client's checkpoints, and coronas with
a separate mechanism. A client therefore cannot draw an unbounded number of them.

## Decision

- **A world marker is a new element family**, created with `dlmp.create_world_marker` and removed with
  `dlmp.destroy_world_marker`, by its owner's stop, or with the only player who sees it. Its kind is `cylinder`,
  `arrow`, `ring` or `corona`; it has a position, a size in meters, a color with alpha, and, for a ring, a point it faces.
  Without a `player` it belongs to a world scope, with one it is that player's only.
- **The objective marker is renamed** to `dlmp.create_objective_marker`, `dlmp.destroy_objective_marker` and the
  `ObjectiveMarker` handle. The old names are removed without an alias. The `marker` section of map documents and the
  Studio kind keep their names: they still mean objective markers.
- **The server decides who is inside**, as for checkpoints and colshapes: from the last accepted position of a living,
  spawned player in the marker's scope, and for a marker of one player only from that player. A cylinder is a tube of
  radius `size` from its position up to `size` above it; the other kinds are spheres of radius `size`, as in MTA.
  Crossings raise `world_marker_enter` and `world_marker_leave` at the marker and share the checkpoints' rate limit. The
  client reports nothing.
- **The server shows each player the 12 nearest cylinders, arrows and rings and the 32 nearest coronas**, through the
  [`WorldMarker`](../protocol/world.md#worldmarker-0xbf) packet. The 12 leave room in the game's pool for the player's
  checkpoints; coronas take none of it.

## Consequences

- MTA scripts map `createMarker` of the four kinds and `onMarkerHit` / `onMarkerLeave` of players directly
  ([From MTA](../migration/mta.md)). Hits by vehicles and other elements have no counterpart: a colshape covers them.
- A marker past the shown limits, or one that finds the client's pool full of checkpoints, is not drawn but still
  raises its events: authority does not depend on what a client draws.
- Resources and documents that called `dlmp.create_marker` must use the new name.
