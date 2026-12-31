# Jetpack and aircraft altitude limits for each world

Status: Accepted (2026-12-22)

## Context

The game lets a jetpack climb to about 100 m above the ground and an aircraft to a height of 800 m. MTA game modes move
both limits: a dogfight over a low city, a jetpack race between the roofs, a stunt world above the clouds. Both are soft:
past its ceiling a body loses lift, flies on by its inertia and sinks back. The client steps every body it shows, its
copies of other players and their vehicles included. Wire details are on the
[world](../protocol/world.md#worldceilings-0xde) page.

## Decision

- **Each resource can define one pair of ceilings per world and interior.** `dlmp.set_world_ceilings`
  accepts a virtual world, an interior and two optional limits. The `jetpack` limit measures meters above
  ground. The `aircraft` limit uses world altitude. An omitted limit defaults to the game's own value.
  As with [world properties](0137-world-properties-by-world-scope.md), stopping the resource removes
  its settings. The most recent pair applies as a unit ([ADR 0092](0092-values-several-resources-set.md)).
- **Clients apply both limits to all local simulations in scope**, including vehicles controlled by other players.
- **The aircraft limit covers planes, helicopters, remote-controlled aircraft and flying cars.** The game
  normally gives remote-controlled aircraft a lower ceiling with a gap for high-altitude interiors.
  A resource can specify the interior directly, so its ceiling needs no gap.
- **The server enforces the highest applicable ceiling.** It considers the last ceiling acknowledged
  more than a second ago and all values sent since then. It clamps altitude to the maximum the game
  can reach and flags `vehicle_ceiling` if a vehicle continues flying 30 m above that limit.
  - At the maximum climb rate of 75 m/s, aircraft exceeded the ceiling by up to 101 m in testing.
    Flying cars exceeded it by up to 180 m. The server allows 120 m and 200 m respectively.
  - Lowering a ceiling, moving a vehicle or switching worlds can leave a vehicle above the new limit.
    The server allows up to 200 m of additional climb for five seconds, then lowers the bound at 10 m/s.
    The slowest aircraft tested descended at 15 m/s under full throttle. A vehicle hovering at its original
    altitude reaches the descending bound after about 25 seconds.
  - When the game mode sets velocity with `dlmp.set_vehicle_velocity`, the server accounts for the height
    the vehicle can reach under gravity.
- **The jetpack's ceiling is not checked.** It counts from the ground, and the server has no map of heights.
- **Limits.** A ceiling is from 0 to 3000 m, which leaves room below the top of the world for what flies past it. At most
  256 sets exist at once.

## Alternatives

- **An element per ceiling**, so that sets of two resources add up. A resource could then not give a world the game's own
  ceiling back while another one holds its own.
- **A ceiling per player or per vehicle.** A copy would fly by the rules of whoever watches it.
- **A hard ceiling** that stops a body at the exact height. The game has none, and one of our own would have to be
  applied to every body at every client at the same moment to keep the copies together.
- **The game's ceiling checked where no resource sets one.** It protects nothing a game mode asked for, and the rules for
  remote-controlled aircraft would have to be repeated on the server.

## Consequences

- A game mode that must keep aircraft out of a height sets the ceiling lower than that height: a fast climb goes past it.
- The ground can be higher than a ceiling. Below 540 m, the height of the highest mountain, the server does not judge a
  vehicle that reports wheels on the ground or does not move, so a modified client can hover there above the ceiling.
  Higher up nothing but flight keeps a vehicle in the air, and a game mode that builds an airfield there needs a ceiling
  above it.
- The sea a resource raises can be higher than a ceiling too, and what floats or sinks in it does not fall as a flight
  does. The server does not judge a vehicle in the water, at any height.
- Under a gravity lighter than the game's nothing brings a flight down, so the server does not check the ceiling there.
