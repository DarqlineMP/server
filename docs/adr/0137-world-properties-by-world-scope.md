# Resources set the special properties of a world

Status: Accepted (2026-12-22); revised 2026-12-31: a hop throws a bicycle across a slope, and trailers do not fly

## Context

Stunt and fun servers of MTA turn cars into planes, let them drive on water and make players and bicycles jump high. The
game has these four behaviors built in, each behind a switch that its physics reads while it steps a body. The client
steps every body it shows: its own player, the vehicle it drives, and the copies of everyone else's between their
frames. Wire details are on the [world](../protocol/world.md#worldproperties-0xdd) page.

## Decision

- **The special properties are a resource element in a world scope**, as a gravity is
  ([ADR 0093](0093-world-gravity-by-world-scope.md)). `dlmp.set_world_properties` takes a virtual world, an interior and
  the properties to turn on there: `cars_on_water`, `flying_cars`, `high_bunny_hop` and `high_jump`. Every property the
  call does not name is off. The set belongs to its resource, and the resource's stop removes it.
- **A set applies whole.** As [ADR 0092](0092-values-several-resources-set.md) states for values set by calls, a resource
  holds one set per scope and the latest set applies. A race that starts over a fun map turns its properties off with an
  empty set, and its stop brings them back.
- **Every client in the scope applies them to everything it steps.** A copy of a flying car flies too, so it follows its
  driver between frames, and a change of driver changes nothing. A client drops the properties when it leaves the scope
  or its connection ends.
- **The server's movement checks follow the properties** a client may run: those it acknowledged more than a second ago
  and every set sent to it since. The bounds come from what the game does:
  - a flying car is held by the game to 75 m/s in any direction, whatever its handling. The server lets a car fly at
    80 m/s, or at its own top speed if that is higher, and climb as fast. A trailer does not fly;
  - a high jump rises 4.7 m, which fits in the limits that players have anyway. Under a gravity lighter than the game's
    it goes on at 12.5 m/s, the most the game lets a body climb after the first step of a jump, so the server then lets a
    player climb that fast;
  - the hardest high hop rises 68 m, whatever the top speed of the bicycle. The server lets a bicycle climb at 20 m/s on
    average even if its handling makes it slower, which covers that hop. Under a gravity lighter than the game's the hop
    keeps the speed it left the ground with, and the limit is 62 m/s. The hop goes along the bicycle's own up, so on a
    slope it also throws the bicycle across, and the server lets it go at 35 m/s that way;
  - a car on water drives no faster than on land.
- **A motion outlasts the property that started it.** These bounds hold for 30 s after the property is gone; a respawn
  of the vehicle ends them.
- **Limits.** At most 256 sets exist at once.

## Alternatives

- **A property per player or per vehicle.** The switches act on everything a client steps, so a copy would move by the
  rules of whoever watches it, not of whoever drives it.
- **One element per property**, so that sets of several resources add up. A resource could then not turn off what
  another one turned on, and a race over a fun map needs exactly that.
- **No movement checks for cars in such a world.** Everyone in a stunt world could then teleport a car.

## Consequences

- A gamemode turns a whole world into a stunt park with one call. It cannot give the properties to one player; it moves
  that player to a virtual world of its own.
- In a world of flying cars the 75 m/s cap holds on the ground too. No car of the game reaches it there, but one that a
  gamemode gave a faster handling does.
- A fall from a high jump hurts as any fall from that height does, unless the gamemode protects the player
  ([ADR 0133](0133-damage-protection-of-players.md)).
- How hard a bicycle hops also depends on the cycling skill and the body of the player, which the client holds and the
  server does not. The bounds allow for the best values.
