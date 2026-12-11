# A rejoin that proves the same device credential replaces the lingering session

Status: Accepted (2026-12-08)

## Context

When a player's link drops, the client gives up after 15 seconds without a packet from the server, or the player
restarts the game. The server holds the old session until it has heard nothing for 15 seconds itself
([Disconnect](../protocol/connection.md#disconnect)), and until then the session keeps the player's name. A player who
connects again within that window gets [`ConnectReject`](../protocol/connection.md#connectreject-0x76) `name_taken`
and has to keep retrying. On an overloaded server the dropped players do this all at once: every refused attempt costs a
handshake, and the retries add load to a server that is already behind.

A name alone proves nothing, because any client can claim any name. If the server freed a name for whoever asked for
it, anyone could throw a player off the server by connecting under the player's name. The server needs proof that the
new connection belongs to the same player before it ends the old session.

## Decision

- **The proof is the device credential.** A `ClientHello` whose name is held by another connection, a player or one in
  PreAuth, is not refused with `name_taken` when the holder's `ClientHello` proved a
  [device credential](0053-server-scoped-credential-proof.md) and this `ClientHello` proves the same key for its own
  connection. Every other holder keeps the name: one that joined without a credential, or with a different key. A
  connection without a credential never replaces anybody. A proof of the holder's key that does not verify gets
  `name_taken` like any other key, so a refusal never tells whose key it is.
- **The old session ends, and the new one starts from scratch.** The new connection joins like any other: it gets the
  lowest free player id (often the number the old session freed), a new session token and generation, and goes through
  `player_connecting` and, on a server with an auth resource, PreAuth and the resource's decision. Nothing carries
  over from the old session. Resources that keep state for a player restore it as they do on any join.
- **The old session ends last.** It ends only after every check that can refuse the new connection before it: the
  ban, password, name, per-IP limit, free slot, attempt limit and credential checks, `player_connecting`, and the check
  for a running auth resource. A connection refused by any of them leaves the old session as it was. The per-IP limit
  and the free-slot check count the old session's connection and slot as already free, so a reconnect works on a full
  server and under a per-IP limit of one. While resources are behind on the [event stream](0048-game-event-stream.md),
  the old session stays and the new connection gets `name_taken`, because the old session's slot would not be free in
  time.
- **The departure handlers run before the new connection joins.** The checks run again after them, as they do after
  `player_connecting`. If a handler bans the address, changes the server password or lowers the slot limit, the new
  connection is refused, and the old session has already ended.
- **The old session leaves the way players leave.** A player goes through the one removal path
  ([ADR 0021](0021-single-player-removal-cleanup-seam.md)): the others get `PlayerLeave`, and resources get
  `player_disconnect(player, "replaced")` before the new connection's `player_connect`. A connection still in PreAuth
  ends with `player_auth_disconnect(pending, "replaced")` to the auth resource
  ([ADR 0052](0052-auth-gate-preauth.md)). The server closes the old connection with code `ended`.
- **The core decides before the auth resource does.** The credential is checked when the `ClientHello` arrives, before
  the new connection has a slot. The auth resource decides on the new connection only after the old session is gone,
  as it does for every connection.

## Consequences

- The wire format does not change. `ClientHello`, `ConnectReject` and the close codes keep their formats; the `ended`
  close code now also covers a replaced session.
- `player_disconnect` and `player_auth_disconnect` gain the reason `"replaced"`.
- A player who connects through the launcher gets back in at once after a dropped link. A development client that
  connects without the launcher has no credential and still waits for the old session to time out.
- Only the holder of the device key can end a session this way. The launcher keeps that key for one Windows user, and
  the game process never sees it; a captured `ClientHello` is useless, because its proof is bound to its own connection.
  Anyone who steals the key from the player's computer can end the player's session, but that same key would already
  let them sign in as the player on a server whose accounts are bound to the credential.
- The same player on another device under the same name still gets `name_taken` until the old session times out. A
  server that wants one session per account ends the older session itself when its auth resource accepts the new one.

## Alternatives considered

- **The same IP address.** Players behind one NAT share an address, and a reconnect after a lost link often comes from
  a new one (Wi-Fi to mobile data). Rejected.
- **Letting the auth resource decide.** A connection with a taken name would have to enter PreAuth while two
  connections hold the name, and every auth resource would have to get the check right. A careless resource would let
  anyone end a player's session by name. Rejected.
- **Resuming the old session on the new connection.** By the time the client connects again it has torn down its world
  and session, so there is nothing to resume on its side. The gamemode would also never learn that the player was gone.
  Rejected.
- **A shorter timeout.** Players would still be refused within the shorter window, and a short outage would drop
  players who could have stayed. Rejected.
