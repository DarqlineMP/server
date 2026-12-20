# A damage-proof vehicle takes no damage on any copy, and the server takes no loss from it

Status: Accepted (2026-12-19)

## Context

A gamemode needs vehicles that cannot be destroyed: cars on show, vehicles of an event, a race in which the cars stay
whole. A very large health (`set_vehicle_health` takes up to 100000) does not give that: a car still bursts its tyres,
dents and loses its parts, and every hit still takes health, so a car on its roof or under fire long enough still burns
and blows up.

Only the copy of the player who controls a vehicle (its driver, or its syncer) computes its damage, fire and explosion.
The server takes the health from that player's frames, and only when it is lower; the visible damage from its damage
reports, and only when it grows; the explosion from its report, once the server's own view of the vehicle allows it
([`VehicleExplode`](../protocol/vehicles.md#vehicleexplode-0x3d)). The other copies follow the server.

## Decision

### One flag, not classes

A vehicle is damage-proof or not. Unlike the protection of a player ([ADR 0133](0133-damage-protection-of-players.md)),
there are no classes of damage: a frame carries only the vehicle's health and a damage report only its status, so the
server cannot tell who or what took the health of a vehicle, and a class it cannot check would rest on the controlling
client alone.

### Every copy refuses

Every copy of a damage-proof vehicle holds the game's own invulnerability of the vehicle, not only the controlling one,
so a copy that becomes the controlling one is already protected. On that copy:

- nothing takes health: bullets, blows, ramming, crashes, falls, lying on its roof, fire and explosions;
- no new visible damage: no dents, lost doors, panels or wheels, broken lights or cracked windscreen;
- the tyres do not burst;
- it does not catch fire, and it does not blow up, an RC's detonation included.

The controlling copy follows the server's damage status like the others and sends no damage reports. An RC does not
detonate while it is damage-proof: the server tells its driver that detonation is off, so the fire key and an RC
Bandit's crash do nothing and the RC Tiger fires its minigun instead. The gamemode's detonation setting applies again
once the flag is removed.

Not covered:

- sinking: a vehicle in deep water still drowns, and its drowning is still its death;
- the push of a ram or a blast;
- its occupants, whose protection is their own (ADR 0133).

### The server takes no loss

While a vehicle is damage-proof, the server:

- keeps its health: a frame with a lower health does not lower it, and everyone else still gets the server's health in
  the relay;
- drops its damage reports;
- refuses its explosion; its drowning is accepted as before.

The server judges a report by the flag it holds when the report arrives. Turning the flag on therefore also puts every
copy at the server's health and damage status, with new health and damage revisions: damage the controlling copy took
before it learned of the flag shows nowhere, and its frames of the old health are dropped. A health that burned below 0
becomes 0. An RC detonation made before the driver's client learned of the flag is refused, and the detonation change
that comes with the flag hands the RC back to its driver. A vehicle that is already
burning (health below 250) when the flag comes on goes on burning without blowing up, until the gamemode raises its
health.

The `vehicle_god_mode` detector does not count a bullet into a damage-proof vehicle, nor, after a removal, a bullet that
reaches the controlling client before 2 s past its acknowledgement of the removal.

### Commands still apply

The flag covers damage, not the gamemode's commands: `set_vehicle_health` and `set_vehicle_damage_status` set any value
they take. A health below 250 makes a damage-proof vehicle burn without blowing up.

### Lifetime and interface

- The flag is a state of the vehicle: a respawn and a model change keep it. Like any other change, it is not set on a
  wreck.
- Wire: a bit of `params` in [`VehicleParams`](../protocol/vehicles.md#vehicleparams-0x42) and
  [`VehicleSync`](../protocol/vehicles.md#vehiclesync-0x36); both travel on the reliable lane, so a copy gets the flag
  before the health and damage status that come with it.
- Lua: `damage_proof` in `dlmp.create_vehicle`, `dlmp.set_vehicle_damage_proof(vehicle, proof)` and
  `vehicle:is_damage_proof()`.

## Consequences

- A gamemode can keep a vehicle whole without watching it: no health to restore, no wreck to respawn.
- A hostile controlling client cannot damage a damage-proof vehicle for everyone: the server takes neither its lower
  health, nor its damage, nor its explosion.
- The rider of a damage-proof motorbike, bicycle or quad bike is not thrown off in a crash: the game decides that as part
  of the vehicle's damage.
- A vehicle whose flag came on while it burned needs its health raised to stop burning.

## Alternatives considered

- **A health above 1000.** It does not stop tyres, visible damage or lost parts, and a vehicle that loses health long
  enough still burns and blows up.
- **Classes of damage, as for players.** The server cannot check them from what a vehicle's frames and reports carry.
- **Only the controlling copy holds the flag.** A copy that takes control would be unprotected until it heard of the
  flag again, and the other copies would take local damage between two checks against the server's status.
- **Separate flags for health, visible damage and tyres.** No use case needs a vehicle that cannot lose health but can
  lose its tyres, and every flag is one more rule for the gamemode to keep consistent.
