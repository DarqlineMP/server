# Gamemodes give a vehicle model a handling profile and set a vehicle's handling at once

Status: Accepted (2026-12-04); builds on the per-vehicle handling of [ADR 0089](0089-advanced-vehicle-handling.md)

## Context

`dlmp.set_vehicle_handling(vehicle, property, value)` changes one property of one vehicle. A drift server wants every
Elegy to drift, with the cars that already exist, the ones created later and the ones a respawn brings back. With
per-vehicle calls only, the gamemode has to track every vehicle of the model and repeat a dozen calls for each one. A
tuning editor applies a whole set of values at a time, and a partly applied set leaves a car that matches neither the
old setup nor the new one.

Several resources may want different handling for the same model at the same time, for example a freeroam map and a
race that runs on top of it. When the race stops, the freeroam setup has to come back without the freeroam resource
setting it again.

## Decision

- **A profile is a table of properties.** It names some of the properties of `dlmp.set_vehicle_handling` with values in
  the same types and ranges, for example `{ traction_multiplier = 0.7, drive_type = "rwd" }`. The server checks the
  whole table before it changes anything: an unknown property, a value of the wrong type or out of range, or a broken
  suspension refuses the whole profile.
- **A profile for a model.** `dlmp.set_model_handling(model, profile)` applies to every vehicle of a game vehicle
  model (400 to 611): the existing ones and the ones created later, on every copy, after a respawn and for players who
  join later. Properties the profile leaves out keep the game's values. `dlmp.model_handling(model)` reads the result.
- **The vehicle takes precedence.** A property set on a vehicle overrides the model's profile. Setting it back to `nil`
  returns it to the profile's value, or to the game's if the profile does not set it.
- **A profile for one vehicle.** `dlmp.set_vehicle_handling(vehicle, profile)` sets all of the vehicle's own properties
  in one step: the properties in the table take its values, and the rest return to the model's. `nil` returns them all.
  Like the per-property call, this state belongs to the vehicle and stays after the resource that set it stops.
- **The latest model profile applies.** Each running resource holds at most one profile per model, and a new call
  replaces its own. When several resources hold profiles for one model, the one set last applies; profiles do not merge.
  `dlmp.reset_model_handling(model)` or the resource's stop removes its profile, and the most recent remaining profile
  applies again, or the game's values if none remains.
- **Suspension over every fallback.** The suspension rule of ADR 0089 (upper limit at least 0.01 above the lower one,
  suspension force at least 0.01 with a limit set) applies to the merged values of each vehicle. A model profile must
  satisfy it on the model and on every vehicle of the model with that vehicle's own properties on top. A vehicle's own
  properties must satisfy it on top of the game's values and on top of every profile held for its model. A reset or a
  stop can expose any of those profiles, and neither can fail, so the check happens when the value is set.
- **Limit.** At most 1024 model profiles exist at a time across all models and resources.
- **A lower top speed takes time.** When a handling change of either kind lowers a vehicle's `max_velocity`, the
  server's movement check keeps the previous top speed for 30 seconds: a car already driving faster needs time to slow
  down, and the change needs time to reach its driver. A change that does not lower the top speed leaves that window as
  it is, and a respawn ends it.
- **Wire.** Nothing changes on the wire. The server merges the two layers and sends `VehicleHandling` with each property
  set by either one; a profile change sends it to the observers of every vehicle of the model whose result changed. All
  profile changes made in one resource callback reach each observer as one `VehicleHandling` per vehicle, with the
  result after the callback. A vehicle that the same callback brings into an observer's view also gets its handling
  with the show, so that observer may receive it twice.

## Alternatives

- **Profiles as named server objects that resources share.** A table already names its properties, and a resource that
  wants to reuse a profile keeps it in a Lua variable or in its storage. A shared registry would add lookups and
  ownership rules without giving a gamemode anything new.
- **One resource per model, other resources refused** (as with model draw distances). A race on top of a freeroam map
  could not change the handling of the map's cars, and the race's stop would leave the model with the game's values
  rather than the map's.
- **Merging the profiles of several resources property by property.** The result would depend on which resource set
  which property in which order, and a stop would bring back a mixture nobody configured.
- **Checking the suspension only against the profile that applies now.** A later reset or stop could then expose a
  profile under which a vehicle's own limits break the rule, and the server could neither refuse the stop nor send a
  handling the client rejects.

## Consequences

- One call gives every vehicle of a model a new character, and a single vehicle can still be tuned apart from the rest.
- An editor can apply a full set of values to a vehicle and undo it with another full set, without intermediate states.
- A vehicle's own suspension limits can be refused because of a profile that does not apply now but may apply later.
- `dlmp.set_vehicle_handling(vehicle, property, nil)` now returns the property to the model's profile rather than
  always to the game's value.
