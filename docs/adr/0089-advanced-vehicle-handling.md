# Gamemodes set a vehicle's drive type, suspension travel and steering flags

Status: Accepted (2026-12-04); extends the per-vehicle handling of `dlmp.set_vehicle_handling`

## Context

`dlmp.set_vehicle_handling` sets 21 properties of one vehicle (mass, traction, brakes, suspension force, engine and so
on) on every copy, on top of its model's values. Gamemodes for drifting, off-road and stunt servers also need the rest of
a car's character: which wheels drive it, how high it rides and how far its wheels travel, how the springs share the
load between the axles, how much the nose dips under braking, and whether the rear wheels steer. Until now the protocol
documented these as not settable.

Each of these properties can differ between two cars of the same model: changing one car leaves the others of its
model as they were, on every client that shows them.

## Decision

- **New properties.** `dlmp.set_vehicle_handling(vehicle, property, value)` and `vehicle:handling()` take seven more
  properties, with the same rules as the existing ones (every copy, on top of the model's values, `nil` reverts to the
  model's value, a respawn keeps them):

  | Property | Value | Meaning |
  |---|---|---|
  | `drive_type` | `"fwd"`, `"rwd"` or `"awd"` | The wheels the engine drives. |
  | `suspension_upper_limit` | -1 .. 1 (m) | How high above the wheel's rest position the wheel can rise. |
  | `suspension_lower_limit` | -1 .. 1 (m) | How far below its rest position the wheel can drop; with the upper limit, it sets the ride height and wheel travel. |
  | `suspension_front_rear_bias` | 0 .. 1 | The share of the spring force on the front axle; 0.5 is even. |
  | `suspension_anti_dive_multiplier` | 0 .. 10 | How much the body resists pitching under braking and acceleration. |
  | `steer_rear_wheels` | boolean | The rear wheels steer opposite to the front ones. |
  | `handbrake_rear_wheel_steer` | boolean | With the handbrake on, the rear wheels steer instead of locking. |

- **Constraints across properties.** The upper limit must stay above the lower limit by at least 0.01 m, counting the
  model's value for a limit that is not set. On a vehicle with either limit set, `suspension_force_level` must be at
  least 0.01. A call that would break either rule fails and changes nothing.
- **Cars only.** Drive type and suspension limits act on cars (including taxis, vans and trucks); on bikes, boats,
  aircraft, trains, trailers and monster trucks they are stored and sent but have no effect. The bias, anti-dive
  multiplier and the two steering flags act wherever the game's car physics reads them, which is cars only as well.
- **Parts keep their own state.** Hydraulics and nitro stay under the control of their components: the handling of a
  vehicle never adds or removes them. A car with hydraulics rides on the wheel lines its hydraulics move, which follow
  its suspension limits.
- **Wire.** `VehicleHandling` grows from 21 to 28 properties in the same order as the table; `drive_type` is 0 (front),
  1 (rear) or 2 (all), and the flags are 0 or 1. The client applies only values it accepts (range, integer, the
  upper / lower order) and drops a packet that breaks them.
- **Not settable.** Model flags (doors, bonnet, boot, seats, how peds get in) and the other handling flags stay with the
  model: they shape the vehicle when it is created, describe its parts or affect only computer-driven traffic.

## Alternatives

- **Suspension limits per model only.** Simpler, but it raises or lowers every car of the model at once, including
  cars the gamemode did not mean to change.
- **Per-model profiles only.** Covers "all Elegies drift", not "this one Elegy is a drift car". Profiles of models are
  planned separately on top of the per-vehicle properties.
- **Every handling flag as a property.** Most flags either do nothing in the target build, belong to installed parts or
  are fixed when the vehicle is created; exposing them would promise behavior the game does not have.

## Consequences

- A car can become front-, rear- or all-wheel drive, be raised or lowered and get rear-wheel steering for one player
  while other cars of its model stay as the game made them.
- The suspension force level can no longer be 0 together with a suspension limit: such a car would have no defined
  ride height.
- Gamemodes that use MTA's `setVehicleHandling` for `driveType`, the suspension limits, bias and anti-dive find the same
  properties here.
