# A secret session token and a stateless return-address cookie

Status: Accepted (2026-11-02); the per-IP limits are server settings, and the values below are their defaults. The
return-address cookie, the per-packet `session_token` and the signed refusals are superseded by [ADR 0066](0066-encrypted-game-connection.md): a cookie
round before the handshake proves the return address, the connection authenticates every packet, and `session_token` remains only as the
control channel's secret
([configuration](../server/configuration.md))

## Context

A single sequential `u32` used to serve both as the authentication of Client → Server packets and as the player's
generation, which the server sends to everyone. Anyone who could spoof a source address could therefore act for another
session: a forged `ClientBye` disconnected the victim, and forged requests filled the victim's reliable lane with
refusals. Each `ClientHello` from a new address also took a slot and ran Lua on the server thread, so a flood of
spoofed addresses could occupy the server entirely.

This replaces the shared token of [ADR 0004](0004-protocol-v2-envelope.md) with two separate values.

## Decision

- **Two values.** `session_token` is a `u64` secret from the operating system's CSPRNG, sent only to the client's own
  address in `ServerHello`. `player_token` is the public `u32` generation that Server → Client packets carry. They have
  different types, so the server and its tests cannot mix them up.
- **A stateless cookie proves the return address.** The first answer to a `ClientHello` is
  `ConnectChallenge` (removed by [ADR 0066](0066-encrypted-game-connection.md)), no larger than the request, and the server
  stores nothing for it. A slot, the player's name and the `player_connecting` event come only after the client echoes
  the cookie. The cookie is SipHash-2-4 under a random per-process key over the address, the port and a 10-second time
  window, so it stays valid for one to two windows. See [Handshake](../protocol/connection.md#handshake).
- **Limits after the address is proven.** At most 5 connections per IP by default, and at most 5 attempts at once and
  then one per 2 s by default per IP that reach `player_connecting`; the operator sets the connection limit and the
  refill rate, and the burst of 5 is fixed. The table of tracked addresses
  is bounded. Only addresses that answered a cookie are tracked, so the bound applies to real addresses, not to a
  spoofed flood. Loopback is exempt, because bots and local clients run there, unless the operator sets
  `limit_local_connections` for a tunnel or a proxy on the same machine; the log says once that the exemption is in
  effect.
- **A repeated `ClientHello` returns the same session** and does not extend it.
- **The reliable lane cannot be held hostage.** A connection whose unacked events have waited 15 s without the acks
  moving is disconnected; a lossy link that drains slowly keeps moving and lives. Resends are limited to 32 per
  connection per wakeup, which must outrun the event rate because a lost event makes every later one due
  ([ADR 0007](0007-reliable-event-lane.md)).
- **Logging is rate-limited.** A warning about a sender passes a per-IP budget and a shared one; the shared budget holds
  against spoofed addresses, each of which would otherwise get a fresh per-IP budget. Suppressed warnings are counted
  and logged as one line per second.
- **Lua player handles are bound to their connection.** After `player_disconnect` a handle affects no one, even when a
  new player takes the same id. Every handle of a connection shares one liveness flag, so this check needs no extra
  lookup.

## Consequences

- Every Client → Server packet changed: `ClientHello` grew by the 8-byte cookie, and packets with a token grew by
  4 bytes.
- A handle of a player who left answers `nil, err`; a gamemode that relied on reusing handles must take the new one.
- Per-IP limits are by address: a NAT with more players behind it than the limit allows hits them, and the operator
  raises `[network] max_connections_per_ip` and `connection_attempts_per_minute` for such a setup.

## Alternatives considered

- **Signing or encrypting the traffic.** The session token is visible only on the path to the client, and the protocol
  does not protect against an observer on that path anyway. Signing every frame would cost on every packet without
  solving a problem the token leaves open. Rejected.
- **Server state for every `ClientHello` (a SYN queue).** A flood of spoofed addresses fills it by itself. Rejected.
- **A per-client cookie token with a timer.** The stateless cookie is simpler and gives an attacker no memory to fill.
  Rejected.
- **A fixed per-IP limit.** Rejected: a LAN event or a household behind one router needs more than the default, and
  the loopback exemption covers only local clients.
- **Checking the generation through the server facade inside a handle.** A handle already reads its id inside the
  facade access, and nested access is not allowed; a shared per-connection liveness flag needs none. Rejected.
