# A resource callback's changes share one streaming pass

Status: Accepted (2026-11-10)

## Context

The server decides what each player is shown (players, vehicles, pickups, objects, labels, blips and the rest) in a
streaming pass over every connection ([ADR 0035](0035-player-streaming-by-world-scope.md)). Every change that can alter
that decision ran a full pass right away: a virtual world change, an entity created, moved, edited or destroyed, and
about fifty more.

A resource often makes many such changes in one callback. A match that starts moves a dozen players to its world and
creates their entities from one timer; a round that ends moves them back. Each change paid for a pass over all
players, so a callback with 135 changes ran 135 passes in a row. With 32 players a pass takes a fraction of a
millisecond, and such a callback held the server step for tens of milliseconds.

## Decision

- **Inside a resource callback, a change marks the streaming pass as wanted instead of running it.** Everything a
  dispatch runs (event handlers, timers, commands, exports) shares one deferred pass.
- **Every other action runs the deferred pass first**, so it sees and addresses exactly what each client is shown, as
  before. Only the actions that do not depend on the shown sets, and whose packets either travel with the next show or
  go to every client whatever it is shown, leave the pass deferred: creating and destroying entities, a player's world
  change, the world clock modes, and reads that do not consult the shown sets. A run of such actions, the
  common shape of a match start or end, costs one pass.
- **The pass left at the end of the callback runs after it**, and its packets follow the callback's own.
- **The packets of an early pass go before the packets of the action that ran it**, and they are sent even when that
  action fails.
- **Authoritative state is never deferred.** A spectate whose target left the spectator's world ends, and a vehicle held
  by a frozen driver is held or let go, at the change itself.
- **A world scope change hides the player from its observers at once.** Their copy drops the player's satchels with
  that stream-out, so the hide is not coalesced even when the callback brings the player back.
- **Packet handling and the periodic tick are unchanged**: each of them runs one pass.

## Consequences

- A callback that moves players between worlds and creates or destroys entities costs one pass for the whole run.
- An entity created and destroyed within such a run reaches no client.
- A new action is safe by default: unless it is marked as deferrable, it runs the pass first. Marking one requires that
  its result and packets do not depend on the shown sets and that every state it sets either travels with the next
  show or reaches every client regardless of it.
- `player_stream_in` and `player_stream_out` of deferred changes come after the other events of the callback that ran
  before the pass; the `player_stream_out` of a world scope change comes with the change.

## Alternatives considered

- **A pass per change limited to what the change touches.** Rejected: every kind of change would need its own partial
  pass, and each would have to reproduce the side work of the full one (seat holds, spectates, syncers, attached labels
  and blips) exactly.
- **Defer every action and run the pass only before the checks that read the shown sets.** Rejected: many actions
  address packets by the shown sets, and some of what they send (a vehicle's velocity, a warp into a seat) is not part
  of a show. Each would need a proof that it is safe, and a missed one would fail silently.
- **Defer the pass to the next tick.** Rejected: the shows would arrive up to a tick late, and changes made from packet
  handling would lose their order relative to their own packets.
