# Independent gravity settings for each world

Status: Accepted (2026-12-04), revised 2026-12-31: a vehicle may have its own gravity

## Context

Game modes change gravity for a whole place: a low-gravity stunt park where cars fly off ramps, a floating arena. Until
now a game mode could set gravity only for a player's own body (`player:set_gravity`); vehicles, objects and actors kept
the game's gravity.

The game steps the physics of every simulated thing on the client. A vehicle runs on the client of its driver, or of
its syncer when nobody drives it, and every other client keeps its copy moving between frames with its own physics. If
the vehicle took the gravity of whoever controls it, it would fall differently each time the controller changed: when
the driver gets out, the syncer moves to another player or a tractor tows the vehicle away. The copies would also
disagree with the controller between frames. Wire details are on the [world](../protocol/world.md#worldgravity-0xbd)
page.

## Decision

- **A world gravity is a resource element in a world scope**, like a sea level ([ADR 0072](0072-sea-level-by-world-scope.md)).
  A resource sets one with `dlmp.set_world_gravity`: a value and a virtual world and interior. It belongs to the
  resource that set it, and the resource's stop removes it. As [ADR 0092](0092-values-several-resources-set.md) states
  for values set by calls, a resource holds one gravity per scope, and a new call gives its own a new value and returns
  the same handle. The latest gravity set for a scope applies. Resetting it with `dlmp.reset_world_gravity` or stopping its resource brings back the one
  set before it, or the game's own gravity.
- **Everything a client simulates in that scope falls with it.** Every client in the scope applies the scope's gravity
  to the vehicles, objects and actors it steps, the copies of other players' vehicles included. A vehicle falls the same
  way whoever drives or syncs it, and a change of driver, syncer or tractor changes nothing. A vehicle with its own
  gravity ([ADR 0143](0143-vehicle-gravity.md)) falls by that one instead.
- **A player's own gravity overrides the world's for its body.** `player:set_gravity` keeps its meaning: it sets the
  body's gravity, and nil makes the body follow the gravity of whatever world it is in. The server sends each player
  the gravity its body falls by, its own or the world gravity that client was sent, and relays that value with the
  player's frames, so every copy of the body falls the same way. A new world gravity waits for a client whose body
  follows it but cannot take a new gravity yet (its physics commands await their echo), so the body and the vehicles
  around it never run on two. The world's gravity does not reach a body that has its own, and a body's gravity does
  not reach the vehicle it drives.
- **Vehicles stay within what their frames may carry.** A vehicle's frames carry at most 250 m/s and a position below
  4000 m. Under a strong gravity a vehicle could fall or rise faster than that, and one pulled up would leave the
  world, and it keeps that speed after the gravity is reset. So each client caps a vehicle's speed at that bound and
  stops its climb a little below 4000 m. Under the game's gravity alone no vehicle reaches either bound.
- **The server's movement checks follow the gravity.** A body is checked against the gravity its client confirmed for
  it, as before. A vehicle is checked against the lightest world gravity its controller's client may run: the last one
  it acknowledged more than a second ago and every one sent to it since. Under a gravity lighter than the game's, a
  vehicle may climb as fast as its top speed, since a jump keeps its climb for longer; under a gravity that pulls up,
  as fast as its frames may carry. A climb outlasts the gravity that built it, so a light gravity keeps bounding the
  check for 12.5 s after it, the time the game's gravity takes to stop the fastest climb; a respawn ends that.
- **Limits.** A gravity is from −0.1 to 0.1 in the game's units; 0.008 is the game's own. At most 256 world gravities
  exist at once. A client applies the latest gravity of its scope; the server sends no more than 32 changes that the
  client has not acknowledged for a second, and then the gravity its scope has at that moment.

## Alternatives

- **The gravity of the vehicle's controller.** It needs no new state, but a vehicle would change its arc in the air
  whenever another player took it over, and a tractor would pull its trailer with its own gravity.
- **Only a gravity per vehicle.** It keeps a vehicle's fall independent of its controller, but a game mode would have to set
  every vehicle and object of a low-gravity area one by one, and objects would still fall with the game's gravity.

## Consequences

- Every player in a scope sees the same vehicles, objects and actors fall the same way.
- The game stops simulating an empty vehicle that stands still. Clients wake such vehicles when the gravity of their
  world changes, so a vehicle left floating in zero gravity falls once the gravity returns. Under a gravity that pulls
  up, parked vehicles rise.
- A game mode makes a low-gravity area by setting the world's gravity once; players' bodies follow it unless the game mode
  gave them their own.
- A thrown satchel charge or molotov flies farther under a light gravity, but the server accepts its damage only within
  the same reach of the throw as before: 60 m for a satchel blast, 80 m for fire. Damage past that reach is not
  accepted.
