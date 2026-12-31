# Independent game speeds for each world

Status: Accepted (2026-12-22)

## Context

Game modes may slow down a duel or speed up a race. Each client simulates physics, animation, weapons
and effects at one speed, including the movement of other players and vehicles. If clients in the same
world run at different speeds, their simulations drift apart. The server must also account for game
speed when checking movement and firing rates. See [WorldGameSpeed](../protocol/world.md#worldgamespeed-0xdf).

## Decision

- **Each resource can set one speed per virtual world and interior.** `dlmp.set_world_game_speed` takes
  a speed, a virtual world and an interior. A speed of 1 is normal. As with
  [gravity](0093-world-gravity-by-world-scope.md), the [most recent setting](0092-values-several-resources-set.md)
  applies. Stopping a resource removes its settings.
- **All clients in scope use the same speed.** When no resource specifies a speed, clients enforce 1.
  Otherwise, a local effect such as slow motion during a stunt jump could leave one player behind.
- **API and network velocities use game time.** At speed 2, a car traveling at 40 m/s covers 80 m in
  one real second. `dlmp.set_velocity` and `dlmp.set_vehicle_velocity` also use game time, so changing
  game speed does not affect how far a launched object travels.
- **Server scheduling uses real time.** The world clock, timers, scripted object movements, world weapon
  firing intervals, camera transitions and respawns keep their usual pace. Clients synchronize their
  world clocks with the server.
- **Game time drives gameplay checks.** Speed changes affect elapsed game time. For example, a sprint
  covers the same distance per second of game time at any speed setting. Each player and vehicle has a
  clock that accounts for the last speed acknowledged more than one second ago and all speeds sent
  since then. The server tracks two bounds on elapsed game time.
  - Checks for a minimum elapsed time use the upper bound. These include movement, firing rate,
    vehicle burn time before an explosion and nitro recharge.
  - Checks for a maximum elapsed time use the lower bound. Examples include time spent airborne,
    the window for attributing damage to a grenade or fire, descent after a ceiling change and animation duration.

  Changing game speed or moving between worlds does not trigger a false alarm. The server uses real time
  for round trips, matching shots to damage reports and waiting for teleport confirmation.
- **Limits.** A game speed is from 0.1 to 3. At most 256 exist at once.

## The range

The game takes at most 60 ms of game time per frame, so at speed 2 a client below 33 FPS would fall behind the others.
Clients raise that bound with the speed, which leaves the same lowest frame rate at every speed, about 17 FPS. The price is
longer physics steps. At 30 FPS and speed 3, five thirds of the longest step the game takes by itself, cars and
motorcycles stayed stable and as fast in game time as at speed 2. At 17 FPS and speed 3 a car reached a little over half
of that, so faster games are not offered.

Below 0.1 a frame carries less than 2 ms of game time, and a fight of a minute takes ten.

## Alternatives

- **A game speed per player.** Its copies would run at the speed of whoever watches it and drift away from it between
  frames.
- **Limits multiplied by the speed at each check.** It gives the same result at a steady speed. A duration that spans a
  change of speed would be judged by one of the two alone, and an honest jump could be flagged.
- **The game's own bound on a frame.** Players at 30 FPS would drive 10% slower than the others in a race at speed 2.
- **Server timers and moving objects at the game speed.** A game mode counts a round in real seconds, and it sets the
  duration of an object's move itself. It can divide the duration by the speed where it wants the object to keep up.

## Consequences

- Frames come at the same real rate at every speed, so at speed 2 a copy is as far behind its owner, in meters, as that
  of a vehicle twice as fast.
- A game mode that measures a velocity over real time gets the value the API reports times the game speed.
- The server's checks are laxer by the ratio of the two speeds for about a second after a change, while a client may
  still run at either.
