# Resolving cancelable requests through the server facade

Status: Accepted (2026-11-26)

## Context

A refusable event ([ADR 0038](0038-refusable-events-fail-closed.md)) holds a player's request until the game mode's
handlers have run: an entry into a vehicle, a jack, a hitch, a winch pickup, an RC takeover, a satchel detonation, a
stealth kill. After the handlers, the server carries out an allowed request if its rules still hold. For a refused one,
it changes nothing or puts the reporter's copy back to the server's state. These resolutions lived on `Session`, the
wire plane, next to decoding and admission. [ADR 0009](0009-server-domain-facade-shape.md) keeps inbound decisions out
of the facade, and a resolution looks like one: it rechecks a client's request.

## Decision

- **The resolutions are `pub(crate)` methods of `ServerApi` (`src/sdk/requests.rs`).** The event dispatch calls them
  through `Session::api()` once the handlers of the request's event have run. Lua does not see them.
- **What decides is the game mode's verdict, not the packet.** The packet was decoded, admitted and checked when it
  arrived; the request then waits in the event stream. What happens next follows from the handlers' answer, so it
  belongs where the game mode's decisions take effect. The recheck only confirms that the world still allows what the
  game mode allowed (a respawn, a departure or a switched-off rule may have come in between).
- **`Session` keeps decoding, admission and delivery.** The inbound decisions of ADR 0009 are the ones made on the
  packet itself; a resolution is not one of them.

## Consequences

- `Session` does not change the world on the game mode's behalf; the dispatch, the facade's verbs and the resolutions
  reach the roster through the same door.
- A resolution can use the facade's own verbs (the satchel detonation does), so the rule of an action lives in one place.
- Tests call the resolutions through `session.api()`, as the dispatch does.

## Alternatives considered

- **Methods of `Roster`.** The roster holds the rules (`check_*`, seating, hitching, lifting), but it would grow by six
  more entry points, and the dispatch would need a way to reach a roster that `Session` keeps private.
- **Leaving them on `Session`.** The wire plane would keep deciding what a game mode's answer does, which is the coupling
  this change removes.
