# A vehicle's spawn height is the bottom of its collision

Status: Accepted (2026-12-05); revised 2026-12-06: a frozen copy is held where and as it stands on its wheels, and
the relay of a frozen vehicle that has not moved carries no pose.

## Context

`dlmp.create_vehicle` takes a point `x, y, z`. The client creates the vehicle the way the game's own scripts do: the
game raises it by the distance from its origin down to the bottom of its collision, then sets a vehicle on wheels on
the nearest ground within 5 m above or below. A trailer is not set on the ground, so it stands where its
collision bottom is and falls onto its wheels. The same height therefore suits every model, including a resource model
whose wheels hang far below its origin.

The server streams a vehicle with its current position, though. Once a player has driven or pushed the vehicle, or the
gamemode has moved it, that position is the vehicle's origin, not its spawn point. A client that streamed such a
vehicle in raised it again: a car landed back on the ground, but a trailer or a boat fell from up to 2 m every time it
came into range.

Treating `z` as the origin everywhere was the alternative. It would make the gamemode know how far each model's bottom
lies below its origin, which differs between models and between a resource model and its base, and it would break
coordinates carried over from SA:MP scripts.

## Decision

- `z` in `dlmp.create_vehicle` is the height of the bottom of the vehicle's collision, usually the ground level. A
  respawn returns the vehicle to that spawn point.
- `Vehicle:position()` and `dlmp.set_vehicle_position` use the vehicle's origin.
- A `VehicleSync` show marks a vehicle that a frame or a transform has placed since its spawn or respawn (`flags` bit4,
  `moved`). Without the bit, the recipient places the vehicle as a spawn point; with it, the recipient puts the
  vehicle's origin at the shown position exactly.
- A `VehicleTransform` of a vehicle that has not moved carries no position, a freeze and the editor's restored pose
  included: each copy keeps the vehicle where its show placed it, and a frame of the frozen vehicle does not mark it as
  moved.
- Such a packet carries a rotation only when the gamemode set one. The server's rotation of a vehicle that has not
  moved is level at its heading, while the game stands each copy on the ground, tilted on a slope; a freeze at the
  server's rotation would level the copy, sinking one axle into the ground and lifting the other. Carrying only the
  heading was the alternative; it was rejected because a copy cannot turn to a new heading on a slope without placing
  itself on the ground again, and `set_vehicle_rotation` has to keep setting the exact rotation it is given.
- A copy that such a freeze finds before it stands on its wheels (the game had no ground under it yet, or it is coming
  down onto them) falls straight down and is held where it lands. Without a rotation in the packet it turns freely as
  it lands, so it comes to stand on its wheels on a slope; with one it falls at that rotation.
- The relay of a frame of a frozen vehicle that has not moved is marked held: it carries no pose or driving inputs for
  the recipient to apply. Relaying the spawn point as the pose would let a copy whose freeze was lost and resent put the
  vehicle's origin at the spawn point and hold it sunk into the ground. Taking the controller's position as the origin
  was the alternative; it was rejected because the controller's copy may still be in the air when it is frozen, and
  the server would then hold every copy there.

## Consequences

- A vehicle stands on its wheels at a spawn height near the ground whatever its model, and it keeps its height when it
  is streamed in again.
- `Vehicle:position()` returns the spawn point until the vehicle first moves.
- `Vehicle:rotation()` returns the level rotation at the heading, or the rotation last set by `set_vehicle_rotation`,
  until the vehicle first moves, whatever the slope.
- `PROTOCOL_VERSION` goes to 215, to 216 with the held relay, and to 218 when a freeze no longer needs a rotation.
