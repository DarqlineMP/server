# A vehicle may have its own gravity, a vector

Status: Accepted (2026-12-31)

## Context

Game modes let players drive where the game's gravity does not: up a wall, across a ceiling, around the inside of a
tube. MTA has `setVehicleGravity` for this. The world gravity of [ADR 0093](0093-world-gravity-by-world-scope.md) cannot
do it: it only pulls down or up, and it is the same for everything in a virtual world, while two cars in one tube need
different directions at the same moment.

As with the world's gravity, the client of the driver, or of the syncer when nobody drives, steps the vehicle, and every
other client moves its copy between frames with its own physics. The chase camera of the game also assumes that down is
the world's down, so without help it would show a car on a wall from the side.

Wire details are on the [vehicles](../protocol/vehicles.md#vehiclegravity-0xe1) page.

## Decision

- **The gravity is a state of the vehicle.** `dlmp.set_vehicle_gravity(vehicle, x, y, z)` sets the vector, and nil makes
  the vehicle follow the gravity of its world again. The server sends it to everyone the vehicle is shown to, and to
  whoever sees the vehicle later. A new driver or syncer, a respawn and a model change keep it. Unlike a world gravity it
  does not belong to a resource, like every other state of a vehicle.
- **It replaces the gravity of the world for that vehicle.** Everything else in the world, its driver's body after
  getting out included, falls as before.
- **The vector is in the units of the world's gravity and points where it pulls.** (0, 0, −0.008) is the game's own
  gravity. It is at most 0.1 long, the bound of a world gravity. MTA's vector is a multiple of the world's gravity; with
  absolute values a vehicle keeps its pull when the world around it changes, and one number means the same in every call.
- **Every copy falls by the vector.** Each client applies it in the physics step of its copy, whoever controls the
  vehicle, so a change of driver changes nothing in the motion.
- **What the game ties to the world's down follows the vector.** The chase camera turns so that the pull points down on
  the screen. It turns smoothly, so a game mode that follows a curved surface in steps does not shake the picture. A car
  burns when it lies on its roof as its own gravity has it, and the wreck of a vehicle that blows up hops against its
  gravity.
- **The world bounds hold.** The caps of ADR 0093 apply: 250 m/s, and no climb past the top of the world. A vehicle that
  falls sideways also stops at the sides of the world, 6650 m from its middle, so its frames stay valid.
- **The server checks a vehicle by its vector.** A pull straight down or up bounds the climb as a world gravity of that
  strength does. A pull with any sideways part lets the vehicle move in every direction as fast as its frames may carry:
  it falls sideways, and a curved wall turns that fall into a climb. Until a client has acknowledged a change for a second,
  its frames are judged by the freer of the gravities it may still use. The speed of a fall sideways may last 30 s after
  the vector is gone, as after a lowered top speed, and a climb 12.5 s, as in ADR 0093. A respawn ends both.
- **Trains have none.** A train is held to its track, and off it the server judges its slowdown by the gravity of its
  world.

## Alternatives

- **A direction only, with the strength of the world's gravity.** A low-gravity tube would need two calls that depend on
  each other, and a change of the world's gravity would change how a car sticks to its wall.
- **The client finds the surface under the wheels and sticks to it.** The game mode would lose control over where a car
  may drive, and the server would not know the direction it must judge the movement by.
- **Judging a sideways fall only along the vector.** It would be stricter, but the direction changes many times a second in
  a tube, and the frames that arrive late would be judged by the wrong one.

## Consequences

- A game mode keeps a car on a curved surface by setting the vector again as the surface turns. Every change is a
  reliable event to everyone who sees the vehicle, so ten changes a second for each car is a sensible limit.
- While a vehicle is pulled sideways, a hostile driver may move it at up to 250 m/s. The game mode allows this by
  choosing where to use such a gravity.
- Steering, tires and suspension work on a wall as on the ground, since the game computes them from the vehicle's own
  axes. Water and flight still go by the world's down.
