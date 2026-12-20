# Login is decided in PreAuth by one auth resource named in the config

Status: Accepted (2026-11-08); revised 2026-12-18: a waiting connection also ends when a rejoin of the same device
replaces it ([ADR 0111](0111-rejoin-replaces-the-session-of-the-same-device.md)), and the auth resource names the
player's account and confirms the roles that wait for it ([ADR 0132](0132-player-roles-and-rights.md))

## Context

How players log in (as guests, by device only, with a password and a second factor, against a whitelist or an external
service) is a decision of each server, not of the platform. The synchronous `player_connecting` event, which runs before
a slot is allocated ([ADR 0038](0038-refusable-events-fail-closed.md)), cannot carry it: a login decision may wait for
the player to fill in a form in game or for an external service to answer, and an in-game form needs a live session.
Meanwhile, gameplay resources must not see a player whose login is not decided.

## Decision

- **PreAuth comes after `ServerHello`.** The connection holds a slot and a session token; it counts toward
  `max_players` and the per-IP limit. `player_connecting` stays where it is, before the slot, for cheap synchronous
  refusals (name, lists). Everything a join does today (the connect events, broadcasts, streaming) happens at the
  moment the connection is accepted.
- **One auth resource, named in `server.toml`.** `[auth] resource` names it; without the key every player is a guest and
  joins at once. A name that is not in `[resources] startup` stops the server from starting. A resource never declares
  itself the auth resource.
- **A separate pending handle.** The event `player_auth(pending)` reaches only the auth resource's VM. `pending` is its
  own type with a narrow surface (id, name, IP, `accept`, `reject`, and what later login features add to it), not a
  `player`. A handler that decides nothing defers the decision; a handler error refuses the connection. Other resources
  learn about the player only from the normal `player_connect` after the accept.
- **The auth resource hears every end it did not decide.** When a waiting connection leaves, goes silent, runs out of
  time, falls under a ban, is refused after its `player_auth` handler failed or is replaced by a rejoin of the same
  device, the auth resource alone gets `player_auth_disconnect(pending, reason)` and can drop what it keeps for that
  connection (timers, an open login screen, tickets). Its own accept or reject, and its own stop, raise
  nothing.
- **Fail-closed.** A decision must come within `[auth] timeout_seconds`. While the auth resource is not running, a new
  connection gets [`ConnectReject`](../protocol/connection.md#connectreject-0x76) `auth_unavailable`; stopping or
  reloading the resource disconnects both the waiting connections and the accepted players, since nothing vouches for
  them any more. A connection refused in PreAuth gets [`KickNotify`](../protocol/connection.md#kicknotify-0x14), and no
  `player_disconnect` is raised: for the other resources the player never existed.
- **Input in PreAuth is a whitelist.** Only connection-level packets are taken (a repeated `ClientHello`, acks, pongs,
  `ClientBye`, and `RequestSpawn` as a keepalive that is never granted), plus what the login screen needs
  ([ADR 0055](0055-web-auth-assertion.md)). Everything else is dropped before it can observe any state. The full list
  is in [ServerHello](../protocol/connection.md#serverhello-0x02), §PreAuth.

## Consequences

- The wire gains the `ConnectReject` reason 9, `auth_unavailable`, and the `auth_pending` flag in `ServerHello`.
- The console `players` command lists waiting connections marked `pre-auth`; the player count in the
  [server query](../protocol/connection.md#server-query) counts taken slots, waiting ones included.
- The pending handle grows only with the login features that need it (the credential of
  [ADR 0053](0053-server-scoped-credential-proof.md), the login screen and web login of
  [ADR 0055](0055-web-auth-assertion.md), the account and the confirmation of roles in
  [ADR 0132](0132-player-roles-and-rights.md)).

## Alternatives considered

- **Waiting before `ServerHello`.** Without a session there is no in-game login screen and no keepalive, and the
  handshake would need a pending state of its own. Rejected.
- **Replacing `player_connecting` with the auth gate.** Cheap synchronous refusals (name, lists) would lose their place
  before the slot. Rejected.
- **A flag in `resource.toml`.** Starting any resource would change the login policy, and "named but not running" could
  not be expressed. Rejected.
- **A normal `player` handle with a filter.** Every one of dozens of gameplay calls and `spawn_player` would need a
  gate. Rejected.
- **Deciding through the handler's return value.** A second path to the same result next to a later `accept` or
  `reject`. Rejected.
- **A timeout fixed in the core, or left to the resource.** A host with an external second factor could not raise the
  former; a bug in the resource would hold a slot forever with the latter. Rejected.
- **Refusing without an auth resource through the `gamemode` reason with a text.** A core condition would pose as a
  gamemode decision. Rejected.
