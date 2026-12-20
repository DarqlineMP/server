# Objects and vehicles change their model in place

Status: Accepted (2026-12-06); revised 2026-12-17: a vehicle's landing gear and turret reset with its moving part

## Context

A player changes their model with `player:set_skin` and a static actor with `actor:set_model`, but the model of an
object or a vehicle could only be read. A gamemode that wanted another model had to remove the element and create a new
one. The new element had a new id, so every table, attachment and binding a script kept for the old one broke. A
vehicle also lost its occupants, its place on the road and its speed.

An object's model decides its size limits, whether it breaks and what its material slots are. A vehicle's model decides
much more: its seats, the parts and paintjobs it takes, its siren, its handling, its visible damage layout and whether
it tows, lifts or is driven remotely.

## Decision

- **Calls.** `Object:set_model(model)` and `dlmp.set_vehicle_model(vehicle, model)` give the element another model on every client.
  The element keeps its id and the handle a script holds. The model must be one the element could be created with: an
  object model of the game or of a running resource, or a spawnable vehicle model of the game or a resource vehicle
  model. Setting the current model changes nothing.
- **Object: kept.** Position, rotation and a movement in progress, world scope, stream distance, the player it is shown
  to, its parent and the objects attached to it, and its scale.
- **Object: reset.** A broken object comes back whole. Material slot looks are removed, because slot numbers belong to a
  model. The call is refused when the new model cannot take the object's scale: a resource model keeps its own size, and
  a game model must stay within the largest collision and the limit of models at other sizes. The gamemode resets the
  scale first.
- **Vehicle: kept.** Position, rotation, speeds, freeze, world scope, spawn point, colors, health, engine, lights, lock,
  doors, alarm, number plate, dirt, the handling properties set on the vehicle itself, its syncer and the occupants of
  the seats the new model has. The textures a script set on the vehicle are kept only while the model stays the same
  ([ADR 0087](0087-entity-textures.md)), so they end with the change, as they do with a skin change. A respawn keeps the
  new model.
- **Vehicle: reset.** Parts the new model does not take come off; the rest stay. The paintjob is removed, because
  paintjob numbers belong to a model. The taxi light goes off on a model that is not a taxi. The siren returns to the
  new model's own, and switches off if the new model has none. The moving part (ramp, blade, forks, boom) returns to
  rest, the landing gear goes down, the turret turns straight ahead, the searchlight goes off on any model but the police Maverick, and the nitro and hydraulics state goes with
  their parts. Visible damage stays when the new model is of the same kind (car, bike, boat, and so on) and is repaired
  otherwise, because each kind lays out its doors, panels and wheels differently. The handling profile of the new model
  ([ADR 0091](0091-model-handling-profiles.md)) replaces the old model's. The extras (the alternative parts a vehicle
  shows) are picked at random among the new model's, as for a new vehicle, because extras are numbered per model.
- **Vehicle: seats.** Occupants of seats the new model lacks are taken out, as `remove_player_from_vehicle` does, and
  static actors in those seats stand at their own place. A model without a driver's seat (a trailer, an RC model) takes
  everyone out. Nobody gets an event for it.
- **Vehicle: links.** A tow link ends when the new model cannot tow its trailer or be towed by its tractor. A winch comes
  off a vehicle that is no longer a helicopter, and the vehicle it carried falls; a carried vehicle the winch cannot lift
  falls. A remote driver lets go of a vehicle that is no longer an RC model.
- **Refused.** A wreck only respawns. A train keeps its model, and no vehicle becomes a train: a train is created on a
  track together with its carriages. A vehicle whose own handling properties would not hold on the new model's handling
  is refused, as a handling change is.
- **Clients.** An object shown with another model is placed anew where it is, and what hangs on it follows. A vehicle is
  shown again with the same life and the new model. Occupants the server took out leave the old copy by the usual exit.
  Once they are out and the new model is loaded, each client replaces its copy in one frame at the same place and
  speed, and seats the remaining occupants back in their seats without an exit or an entry. The tuning and handling of
  the new model follow the show.
- **Authority.** The server owns the model. Every rule the server applies to the element follows the new model from the
  call on, and the hit checks on an object reach by the new model only from the call on.

## Alternatives

- **Removing and creating the element again.** This is what a gamemode had to do before. It changes the id, breaks
  attachments and bindings, and throws the occupants out of a vehicle.
- **Keeping the whole tuning and the material looks.** Parts, paintjobs and material slots are numbered per model. On
  another model they would show the wrong part or slot, or be refused by every client.
- **Refusing a change that would drop occupants or links.** The gamemode would need to clear every seat and link first,
  then put the players back. The server already knows which seats and links the new model keeps.
- **Changing a vehicle's model in place on the client.** The game builds a vehicle's parts, wheels, seats and physics
  from its model when it creates the vehicle, so a copy is replaced instead.

## Consequences

- A gamemode upgrades a vehicle, turns a prop into its broken or lit variant, or swaps a placeholder for the real model
  without losing the element or its occupants.
- MTA's `setElementModel` on a vehicle behaves much the same: the client recreates the vehicle and keeps the occupants.
  Here the server decides what survives the change, and every client shows the same result.
