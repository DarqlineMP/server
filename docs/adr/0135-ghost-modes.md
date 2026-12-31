# Players and the vehicles they move pass through each other by a ghost mode the server sets

Status: Accepted (2026-12-22)

## Context

Players and their vehicles always collide. A race cannot start its cars from one point or keep a slow driver from
blocking the others, a derby lobby lets players push each other around, and a player who has just spawned can be rammed
before they look around. A gamemode needs to switch the collision between players off and on again, while the world, the
objects and parked vehicles stay solid.

Every client steps its own copies of the players and vehicles near it, and each client decides alone whether two of
them collide. A pair that is solid on one client and not on another drifts apart, so all clients have to follow one
answer. A ram is also reported by its victim ([ADR 0029](0029-damage-event-and-death-attribution.md)), so the server
needs the same answer to refuse a report of a hit that cannot happen.

## Decision

### Modes

A player has one ghost mode:

- **off**: the player collides with everyone. This is the default.
- **everyone**: the player passes through every other player.
- **a group**, a number the gamemode chooses: the player passes through the players of the same group.

Two bodies pass through each other when either has the mode "everyone" or both have the same group. A body is a player
on foot or a vehicle that a player moves.

### A vehicle takes the mode of the player who moves it

The mover is the driver, or the player who drives an RC remotely. A towed vehicle takes the mode of whoever moves its
tractor, a vehicle on a winch that of the helicopter's pilot, and the carriages of a train belong to its engine. A
passenger's own mode does not matter while seated: the body others meet is the vehicle.

A vehicle that nobody moves has no mode. It is an obstacle like a wall, solid even for a player who passes through
everyone.

### The server names the mode of each body

The owner receives its mode in [`SetGhost`](../protocol/player.md#setghost-0xd9), and the players it is shown to receive
it in [`PlayerTraits`](../protocol/player.md#playertraits-0xc7). A vehicle's mode is a packet of its own,
[`VehicleGhost`](../protocol/vehicles.md#vehicleghost-0xda): a client may be shown a vehicle without its driver, and it
does not know who drives an RC. All of them travel on the reliable lane.

A client skips the collision of a pair among all the bodies it steps, including two copies of other players. Only the
collision is skipped. A ghost is still visible, can be shot, hit and blown up, and can be entered as a passenger.

A mode can end while two bodies are inside each other, as at the end of a stacked race start. The game would push them out
at once and leave one car on the roof of the other. So a pair that overlaps when it stops passing through stays that way
until the two are apart, and then turns solid. Bodies that are apart turn solid at once. Each client decides this by its
own copies; the server is not involved.

### The server credits no ram between them

A report of a ram, a run-over or a rotor hit between bodies that pass through each other is discarded: no
`player_damage`, no last damage, no killer. The victim's client refuses a rotor hit itself, because rotor blades hurt by
their reach and not by a collision. The server judges a report by the modes it holds when the report arrives, as it does
for teams ([ADR 0039](0039-friendly-fire-damage-group.md)).

### Lifetime and interface

- The mode is a state of the player, like its team: it survives death and respawn and ends with the connection.
- Lua: `player:set_ghost(true | false | group)` sets it, `player:ghost()` reads it. The last value set applies, whichever
  resource set it ([ADR 0092](0092-values-several-resources-set.md): state of an entity).

## Consequences

- Wire: `SetGhost`, `VehicleGhost` and a mode in `PlayerTraits`. `VehicleGhost` is sent for every driven vehicle, also
  for one whose driver has no ghost mode: a client has to tell a driven vehicle, which a ghost passes through, from a
  parked one, which it does not.
- For one network delay after a change, clients can disagree about a pair. A ram in that moment is felt by the victim;
  the server discards its report if it already holds the ghost mode.
- Groups are numbers shared by all resources. Two resources that use the same number at the same place let their players
  pass through each other; a virtual world of their own keeps them apart.
- The mode is visible to everyone the player is shown to.
- A hostile client can ignore the mode and keep colliding, or pass through players without one. It moves only its own
  body and vehicle by that, within the limits of movement checks, and gains no credited damage.

## Alternatives considered

- **Pairs of elements**, as MTA's `setElementCollidableWith` sets. The state grows with the square of the players, and
  every newcomer needs its pairs set. The modes above cover races, lobbies and spawn protection with one value per
  player.
- **A mode of the vehicle that the gamemode sets.** The gamemode would have to follow every change of seat. A driver who
  changes cars in a race would turn solid until a handler ran.
- **The client works out a vehicle's mode from its driver.** It fails for an RC, whose driver the client does not know,
  and for a vehicle whose driver is not shown to it.
- **A ghost passes through parked vehicles too.** A vehicle left on the track would stop being an obstacle only for some
  players, and a player could walk into a parked car and get stuck in it when the mode ends.
- **Using teams.** Racers of one race are opponents, not a team, and a team also decides about bullets.
- **Solid at once, even for overlapping bodies.** Tried in the game: one car jumped a meter up and stayed tilted on the
  other's roof.
- **Turning the collision of a body off completely.** The player would fall through the world.
