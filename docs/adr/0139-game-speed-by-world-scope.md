# Resources set the game speed per world scope

Status: Accepted (2026-12-22)

## Context

MTA game modes slow the game down for a duel in slow motion or speed it up for a race. The game has one speed for
everything it plays: physics, animations, weapons, effects. The client steps every body it shows, its copies of other
players and their vehicles included, and the speeds in the frames it sends are per physics step. The server measures
movement and fire in real time. Wire details are on the [world](../protocol/world.md#worldgamespeed-0xdf) page.

## Decision

- **A game speed is a resource element in a world scope**, like a world gravity
  ([ADR 0093](0093-world-gravity-by-world-scope.md)). `dlmp.set_world_game_speed` takes a speed, a virtual world and an
  interior; 1 is the game's own speed. The speed belongs to its resource, and the resource's stop removes it. As
  [ADR 0092](0092-values-several-resources-set.md) states for values set by calls, a resource holds one speed per scope
  and the latest one set applies.
- **Every client in the scope runs its whole game at that speed**, so a copy moves as its owner does. Clients also hold
  the game's own speed where no resource sets one: the game slows down by itself on a stunt jump, which would leave one
  client behind the others.
- **Speeds in the API and on the wire stay in game time.** A car that claims 40 m/s in a world at speed 2 covers 80 m in
  a second. `dlmp.set_velocity` and `dlmp.set_vehicle_velocity` take speeds in game time too, and a throw reaches as far
  at any game speed.
- **What the server times stays in real time**: the world clock, timers, moving objects, world weapons, camera
  transitions, respawns. Each client keeps its world clock at the server's pace at any game speed.
- **The server measures what the game times on a game clock.** The limits themselves do not change: a sprint is as fast
  in game time as ever. Each player and each vehicle has a clock that runs at the speeds its client may be running at,
  the one it acknowledged more than a second ago and all sent since. The clock keeps two readings:
  - a check that asks whether enough time has passed uses the most game time that may have: movement, fire pace, the
    burning of a vehicle before it blows up, the refill of nitro;
  - a check that asks whether too much has passed uses the least: hanging in the air, the time a grenade or a fire
    explains damage, the fall to a lowered aircraft ceiling, the end of an animation.

  A change of speed or a move between worlds therefore flags nobody. What the network times, such as a round trip, the
  match of a shot with its damage or the wait for a teleport to land, stays in real time.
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
- **Server timers and moving objects at the game speed.** A gamemode counts a round in real seconds, and it sets the
  duration of an object's move itself. It can divide the duration by the speed where it wants the object to keep up.

## Consequences

- Frames come at the same real rate at every speed, so at speed 2 a copy is as far behind its owner, in meters, as that
  of a vehicle twice as fast.
- A gamemode that measures a velocity over real time gets the value the API reports times the game speed.
- The server's checks are laxer by the ratio of the two speeds for about a second after a change, while a client may
  still run at either.
