# Gamemodes read which wheels of a vehicle are on the ground

Status: Accepted (2026-12-04)

## Context

Drift, stunt and race gamemodes score what a car does on its wheels: a drift counts only while the car is on the road, a
jump scores its time in the air, a landing on all four wheels earns a bonus, a wheelie counts while the rear wheel alone
touches. The server knows a vehicle's position, rotation and velocity from the player who controls it, but it has no
collision world, so it cannot tell whether a wheel touches anything.

Only the controlling player's game knows this: its physics decides every step which wheels touch the ground, a ramp or
another vehicle. That player can lie, and its reading describes only the moment and the copy it came from.

## Decision

- **The controller reports, the server keeps the latest.** The player who drives the vehicle (or syncs it without a
  driver) sends which wheels its copy's last physics step found on the ground in every `VehicleFrame`. Four bits for a
  vehicle with four wheels (a helicopter's skids and a plane's landing gear count as such), two for a bike; boats and
  trains report none.
- **A reading goes with its motion.** The server keeps the wheels only from a frame whose position and velocity it took
  as they came. A frame the server corrected (world bounds, movement checks, towing and lifting links) or that a frozen
  vehicle sent says nothing about where the vehicle stands, so it leaves no reading.
- **Only a settled reading counts.** The sender marks the wheels as known only once its physics has found them in the
  vehicle's current life and transform (the game works out wheel contact from the step before, so this takes two steps). Before that they belong to the old pose: a car the gamemode just
  turned on its side would still show four wheels on the ground. A frame without the mark leaves no reading, however
  often the sender repeats it.
- **A reading belongs to its source.** The source is the sender's connection, its role (driver, or syncer), the
  vehicle's life and the gamemode's last transform. A reading holds for half a second and only while its source is
  current. A new driver or syncer, a paused driver, a respawn and a transform end it, and a driver who comes back starts
  a new one. A late frame of the previous driver is not accepted while another player controls the vehicle.
- **Lua reads, the gamemode decides.** `vehicle:wheels_on_ground()` returns one boolean per wheel, or `nil` without a
  reading that holds. Scoring is the gamemode's decision; the server attaches no meaning to the reading.
- **Other clients do not get it.** The relay carries no wheels: no client uses another's reading.

## Alternatives

- **Derive contact on the server.** It would need the game's collision of the whole map and the vehicle's suspension;
  the server has neither.
- **A Lua event on every change.** Exact, but a car on rough ground changes its contact many times a second, for every
  vehicle; a gamemode that needs edges polls the getter on a timer.
- **Keep the last reading until the next one.** Simpler, but a gamemode would score a jump from a driver who already
  left or a car the gamemode just moved.

## Consequences

- A gamemode tells driving on the ground, a lifted wheel, a jump and a landing apart, within the controller's frame rate
  (about 30 frames a second from a driver, 10 from a syncer while the vehicle moves).
- A hostile controller can report any contact for the vehicle it controls; like the rest of its frame, the reading must
  not grant anything beyond what that vehicle earns in the gamemode.
- A parked vehicle without a driver sends no frames, so it has no reading.
- After a gamemode transform or a respawn, a reading starts about two game frames later.
- While its driver is paused, the vehicle's reading is its syncer's, another player's: a gamemode that credits a driver
  should check that the driver is not paused.
