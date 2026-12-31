# Resources set how high jetpacks and aircraft fly per world scope

Status: Accepted (2026-12-22)

## Context

The game lets a jetpack climb to about 100 m above the ground and an aircraft to a height of 800 m. MTA game modes move
both limits: a dogfight over a low city, a jetpack race between the roofs, a stunt world above the clouds. Both are soft:
past its ceiling a body loses lift, flies on by its inertia and sinks back. The client steps every body it shows, its
copies of other players and their vehicles included. Wire details are on the
[world](../protocol/world.md#worldceilings-0xde) page.

## Decision

- **The two ceilings are one resource element in a world scope**, as the special properties are
  ([ADR 0137](0137-world-properties-by-world-scope.md)). `dlmp.set_world_ceilings` takes a virtual world, an interior,
  `jetpack` in meters above the ground and `aircraft` as a height in the world. A ceiling the call does not name is the
  game's own. The set belongs to its resource, and the resource's stop removes it. As
  [ADR 0092](0092-values-several-resources-set.md) states for values set by calls, a resource holds one set per scope
  and the latest set applies whole.
- **Every client in the scope applies them to everything it steps**, so a copy flies as its pilot does, whoever controls
  it.
- **An aircraft ceiling holds for everything that flies**: planes, helicopters, remote-controlled aircraft and the
  flying cars of ADR 0137. The game gives remote-controlled aircraft lower ceilings of its own, with a gap for the
  interiors it keeps high in the sky; a scope names its interior, so a ceiling set for it needs no gap.
- **The server holds aircraft to the ceiling** a client may run: the highest among the one it acknowledged more than a
  second ago and all sent since. It cuts a height off where the game would not let a flight get, and raises the
  `vehicle_ceiling` suspicion for one that goes on 30 m above that:
  - climbing at 75 m/s, the most the game allows, an aircraft flew up to 101 m past its ceiling and a flying car up to
    180 m. The server allows 120 m and 200 m;
  - a flight that is higher when it comes under a ceiling, because the ceiling was lowered, the vehicle was moved or its
    pilot changed worlds, may climb on by 200 m for 5 s, as it may have been climbing at full speed, and then that
    bound falls at 10 m/s. The slowest aircraft measured sinks at 15 m/s under full throttle. A modified client that
    hovers instead is cut down once the bound reaches it, some 25 s after the ceiling came;
  - a gamemode's own throw (`dlmp.set_vehicle_velocity`) carries a vehicle as high as gravity lets it.
- **The jetpack's ceiling is not checked.** It counts from the ground, and the server has no map of heights.
- **Limits.** A ceiling is from 0 to 3000 m, which leaves room below the top of the world for what flies past it. At most
  256 sets exist at once.

## Alternatives

- **An element per ceiling**, so that sets of two resources add up. A resource could then not give a world the game's own
  ceiling back while another one holds its own.
- **A ceiling per player or per vehicle.** A copy would fly by the rules of whoever watches it.
- **A hard ceiling** that stops a body at the exact height. The game has none, and one of our own would have to be
  applied to every body at every client at the same moment to keep the copies together.
- **The game's ceiling checked where no resource sets one.** It protects nothing a gamemode asked for, and the rules for
  remote-controlled aircraft would have to be repeated on the server.

## Consequences

- A gamemode that must keep aircraft out of a height sets the ceiling lower than that height: a fast climb goes past it.
- The ground can be higher than a ceiling. Below 540 m, the height of the highest mountain, the server does not judge a
  vehicle that reports wheels on the ground or does not move, so a modified client can hover there above the ceiling.
  Higher up nothing but flight keeps a vehicle in the air, and a gamemode that builds an airfield there needs a ceiling
  above it.
- The sea a resource raises can be higher than a ceiling too, and what floats or sinks in it does not fall as a flight
  does. The server does not judge a vehicle in the water, at any height.
- Under a gravity lighter than the game's nothing brings a flight down, so the server does not check the ceiling there.
