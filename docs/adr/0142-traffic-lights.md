# The server runs the traffic lights

Status: Accepted (2026-12-30)

## Context

The game takes the phase of its traffic lights from its own timer, which starts with the game. Players at one crossing
therefore saw different lights, and no game mode could build a rule on them. MTA game modes read and set the lights,
lock them for a parade or switch them to blinking yellow at night. There is no computer-driven traffic in multiplayer,
so only players look at the lights. Wire details are on the [world](../protocol/world.md#trafficlights-0xe0) page.

## Decision

- **One cycle for the whole server.** It starts with the server and runs on real time, in every virtual world and at any
  game speed. It keeps the game's own times: north and south go first, then east and west, then pedestrians, about 33
  seconds in all. Moving to another world does not change the phase.
- **The lights of a world scope are a resource element**, like its gravity
  ([ADR 0093](0093-world-gravity-by-world-scope.md)). `dlmp.set_traffic_lights` either names what the lights of each way
  show or stops the cycle at the lights it shows at that moment, those for pedestrians included. The setting belongs to its resource, and the resource's
  stop removes it. As [ADR 0092](0092-values-several-resources-set.md) states for values set by calls, a resource holds
  one setting per scope and the latest one applies. Without any the cycle runs.
- **The two ways are set apart from each other**, each to green, yellow, red, off or blinking yellow, so a main road can
  blink while a side street stays red. The server derives the pedestrian lights from them: people walk while both ways
  are red, and their lights are off where a way is off or blinks.
- **The client only shows the lights.** It gets the setting and the phase of the cycle when it joins or its scope's
  lights change, and counts on from there with its own clock. A packet may wait in a queue, most of all while a player joins,
  so the server repeats the phase every 45 seconds, or once a full queue has room again.
- **A game mode reads what the lights show** with `dlmp.traffic_lights`, computed for the current server step. That is
  enough to catch a driver who runs a red light.
- **Limits.** At most 256 settings exist at once.

## Alternatives

- **A packet at every change of light.** The clients would need no clock, but every player would get six packets per
  cycle for lights it mostly does not see, and a delayed packet would show as a late light all the same.
- **MTA's ten numbered states.** They cover fewer combinations, have no blinking yellow, and mean nothing without a
  table.
- **A cycle per scope, or one that goes on from where it was stopped.** Each scope would need a phase of its own. The
  gain is a smooth restart, which nobody looks for at a crossing.
- **Lights per crossing.** The game has no list of crossings, only separate lights that belong to one of two ways.

## Consequences

- Players see a light change together, up to the difference in their network delay.
- When a stopped cycle runs again, the lights jump to where the server's cycle is by then.
- A light that a player knocked over goes dark on that player's client only, as before.
