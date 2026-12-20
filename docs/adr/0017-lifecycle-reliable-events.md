# Death and respawn: server-owned life state plus reliable lifecycle events

Status: Accepted (2026-06-25); revised 2026-12-19: the frame carries `alive` only, and the server keeps the life
generation ([ADR 0117](0117-lean-frames.md)); no teleport reaches a player from its death until its respawn is
confirmed; a death reported before the first frame of the respawned life ends that life.

## Context

A player's life has two sides. One is state: is the player alive, and which life (generation) is it on. A late joiner
or a recipient that starts streaming a player needs this state at any moment. The other side is edges: the moment of a
death, with the pose the victim died in, and the moment of a respawn. Edges are events; a recipient that misses one
cannot reconstruct it from later state.

The continuous player frame ([PlayerSync](../protocol/player.md#playersync-0x03),
[RemotePlayerSync](../protocol/player.md#remoteplayersync-0x04)) is unreliable and loss-tolerant: a later frame replaces
an earlier one. Carrying death and respawn as bits latched in that frame makes the edges implicit and leaves no room for
event data. The death pose is such data: if a receiver only sees health drop to zero, the game on that receiver picks
its own death animation (for example a fall), and the corpse lies differently on every screen. With the reliable event
lane ([ADR 0007](0007-reliable-event-lane.md)) the edges can be events.

Who decides is the other question. A client that could declare itself alive again through its own frame could skip any
respawn rule. A death, on the other hand, is first seen by the victim's own game.

## Decision

### Life state is the server's

- The server keeps each player's life state: `alive`, the life generation, and whether a granted respawn is still
  unconfirmed. It stamps `alive` into every relayed frame; the value the client put there is not relayed. A client
  cannot fake a revival through `PlayerSync`.
- While the server holds a player alive, the relayed health is never lethal: a frame with `hp <= 0` is relayed with
  `hp = 1`, so a receiver never sees a living player at zero health without a death event.
- The frame keeps `alive` as state (for a late show and to stop replaying input on a corpse); it triggers neither a
  death nor a respawn on the receiver.

### Death is reported by the victim and committed once

- The dying client sends [DeathReport](../protocol/player.md#deathreport-0x1b) on its reliable stream with the means of
  death and the death animation. The server replaces a pose the game cannot produce with the default one.
- The server commits the death once per life, only for a spawned, living player. A report that arrives while a
  granted respawn is still unconfirmed comes from the new life: the client asks for a respawn only after the server
  has acked the report of the death before, so it applied the grant and died again before a frame of the new life
  arrived. The report ends that life, which raises no `player_spawn`. A death the server has already committed from
  its own health ledger
  ([ADR 0045](0045-server-vital-ledger.md), [Health accounting and death](../protocol/combat.md#health-accounting-and-death))
  is not committed again by a late report. A frame with `alive = 0` never commits a death.
- On a fresh commit the server sends [PlayerWasted](../protocol/player.md#playerwasted-0x1c) with the pose to the
  players the victim is shown to (not to the victim, which already played its death) and raises the Lua event
  `player_death` ([ADR 0029](0029-damage-event-and-death-attribution.md)).

### Respawn is requested by the client and granted by the server

- A dead client repeats [RespawnRequest](../protocol/player.md#respawnrequest-0x0c) on a timer. A timer, not a key: the
  request is idempotent, repeating it is safe, and the server decides the moment anyway. The client starts only once
  the server has acked its `DeathReport`. The server therefore has the report of a death before it grants the respawn
  that ends it, so a report that arrives while that grant is unconfirmed can only come from the new life.
- The server grants it when its policy allows: the gamemode's per-death decision or the core defaults
  ([ADR 0020](0020-gamemode-respawn-policy-decision.md), [ADR 0012](0012-server-owned-spawn-policy.md)). The grant
  starts a new generation, resets combat correlation so a shot or credit of the previous life cannot carry over, and
  sends [RespawnPlayer](../protocol/player.md#respawnplayer-0x0d) with the point to the respawning player. Until its
  first living frame confirms the new life, a repeated request gets the same grant again (a lost `RespawnPlayer`
  heals itself) without a new generation.
- The client stays dead until it applies the grant. The grant names the life it starts, and a repeated grant names the
  same one: the client applies a grant only for a life newer than the last one it started, so a repeat that arrives
  after the new life has already died cannot end the next death. From a death the server counts until that first
  living frame, the server refuses to teleport the player: the client can move a dead player only by ending its death,
  and the grant places the player anyway. A teleport sent before the server learned of the death reaches a dead
  client, which drops it; the grant waits until every teleport is acked, so none arrives after the respawn.
- On the same grant the server sends [PlayerSpawned](../protocol/player.md#playerspawned-0x1d) to the players the
  subject is shown to. Receivers rebuild the subject's copy at the point instead of reviving the corpse in place:
  the result is always a clean copy, at the cost of a short blink.
- The Lua event `player_spawn` is raised on the first living frame of the new life, as after the connect spawn. A life
  whose death is reported before such a frame arrives raises none.

### The edges are never lost and never misapplied

- `PlayerWasted` and `PlayerSpawned` are critical events: they are never dropped when a recipient's reliable queue is
  full. A recipient that overflows the hard cap is disconnected instead
  ([Disconnect](../protocol/connection.md#disconnect)).
- Each edge carries the subject's generation (`player_token`); a receiver applies it only to that generation, so an
  edge of a departed player never hits a new player with the reused id.
- The reliable lane is ordered, so a death always arrives before the following respawn; no extra counter is needed to
  order them. `PlayerSpawned` carries `sync_seq`, the barrier that drops late frames of the previous life.
- A recipient that does not see the subject (streaming, [ADR 0035](0035-player-streaming-by-world-scope.md)) gets no
  edges; its next show builds the copy from the current state.

## Consequences

- Continuous state and lifecycle edges are separate: the frame carries what is true now, the reliable lane carries what
  happened, and the server owns both.
- Lifecycle edges and chat share one ordered reliable stream per connection; there is still a single stream, not one
  per event type.
- The death commit and the respawn grant are the natural points for gamemode events; `player_death` and `player_spawn`
  are raised there.
- The life generation is not on the frame ([ADR 0117](0117-lean-frames.md)): the edges are events, and no receiver
  needs it there.

## Alternatives considered

- **Keep death and respawn as latched bits in the frame and add the pose to the frame.** Atomic with the edge and free
  of races, but it keeps lifecycle as a client-latched bit and mixes event data into continuous state. Rejected once a
  reliable lane existed.
- **Death as a reliable event, respawn still on the frame's generation edge.** Rejected: an asymmetry that needs a
  cross-channel binding by generation. Both edges on the lane remove it.
- **Commit the death from the frame as well as from the report.** Rejected: two commit paths race; if the frame came
  first, the pose broadcast would be suppressed as a duplicate.
- **Revive the remote copy in place.** Rejected: it would have to reproduce the game's own recovery on every receiver;
  rebuilding the copy reuses the normal create and remove path and is deterministic.
- **Let the client decide its respawn and only validate the generation.** Rejected: a client could raise its own
  generation and skip every respawn rule.
