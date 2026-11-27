# Gamemode code acts through a flat, id-based server facade

Status: Accepted (2026-06-24); a player verb need not have a `dlmp` function, and one that has forwards to the method

## Context

The server core has two parts that gamemode code must not touch directly. `Session` is the wire plane: it decodes
incoming packets, makes the decisions they call for and returns the packets to send. `Roster` holds the world state
(connections, players, pickups, vehicles) and is private to the crate. Operator console commands and Lua resources still
need to act on that state in domain terms: list players, set a wanted level, create a pickup, kick someone.

`Session` already carried a few such actions, so it was tempting to declare it the facade. Doing so would bind Lua to
the wire plane, and the line between "what the network asked for" and "what the gamemode decided" would disappear. This
builds on the reliable event lane of [ADR 0007](0007-reliable-event-lane.md), which carries most of the facade's
packets.

## Decision

- **The facade is its own type, `ServerApi` (`src/sdk/`).** It borrows the roster and the server-owned policies
  (spawn, clock, bans) for one batch of actions; `Session::api()` hands it out. Actions initiated by the gamemode live
  only on the facade. `Session` keeps its inbound decisions and does not route them through the facade, because they
  are not gamemode actions. The roster stays crate-private, so `ServerApi` is the only public way to change the world.
  What a refusable request comes to after the gamemode's handlers is resolved on the facade as well
  ([ADR 0064](0064-refusable-request-resolution-on-the-facade.md)).
- **The shape is flat and id-based.** Functions take typed ids (`PlayerId`, `PickupId`, `VehicleId`, ...):
  `players()`, `player(id)`, `set_wanted(id, level)`, `kick(id, reason)`. A typed id is the handle; no object holds a
  borrow of the roster. This binds trivially to Lua and keeps batch operations and listings free of borrow conflicts.
- **Lua handles carry only an id.** The resource runtime wraps ids in opaque handles (`Player`, `Vehicle`, `Pickup`,
  ...). Every read or action through a handle goes through the facade at call time, so a held handle never returns
  stale data, and an element that is gone yields `nil, err`. Player ids are reused, so a player handle also remembers its
  connection and can no longer act on any player once that player has left. A player verb is a method
  (`player:kick(reason)`). A verb that is also a function taking the player first (`dlmp.kick_player(player, reason)`)
  forwards to that method, so the method is the one implementation; not every verb has such a function. Lua reaches
  the facade only while the host runs a dispatch (an event, a command, a timer, a resource start or stop).
- **The facade owns no sockets.** An action returns `Send` values (recipients plus packet); the caller delivers them
  after the borrow ends. Events an action raises (a kick's `player_disconnect`) go into the server's event stream
  ([ADR 0048](0048-game-event-stream.md)).
- **Errors are typed.** `ApiError` names what was refused (`PlayerNotFound`, `InvalidReason`, `ReliableQueueFull`, ...)
  and implements `Display`. Variants are added with the operations that need them. The console prints the message; Lua
  receives it as `nil, err`. Value validation lives in the facade, not in the parsers of its callers, so every caller
  gets the same checks.
- **Kick is a server-side primitive with a best-effort notice.** `kick` removes the player by id the way a quit or a
  timeout does (the slot and its state are released and `player_disconnect` is raised), sends the kicked client one
  unreliable [`KickNotify`](../protocol/connection.md#kicknotify-0x14) with the reason, and sends `PlayerLeave` to
  everyone else. A reason over 64 bytes is refused with `InvalidReason` rather than silently truncated.

## Consequences

- Operator commands and Lua resources share one set of actions and one set of checks.
- A new gameplay capability is a facade method plus its Lua binding; neither the wire plane nor the roster is exposed.
- A lost `KickNotify` costs nothing but the message: the kicked client ends the session on server silence.

## Alternatives considered

- **`Session` as the facade.** Rejected: Lua would bind to the wire plane.
- **A facade that holds `&mut Session` and reaches the roster through it.** Rejected: an extra layer of indirection with
  no benefit.
- **Handle objects that borrow the roster.** Rejected: a borrowing handle conflicts with batch operations and listings,
  with no gain on the current surface.
- **Reliable delivery of the kick notice.** Rejected: resending requires keeping the connection alive in a lingering
  "being kicked" state; the client's server-silence timeout already covers a lost datagram.
- **Truncating an over-long kick reason.** Rejected: an explicit error is better for a control surface than a silently
  changed message.
