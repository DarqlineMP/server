# A secret session token, a public generation and per-address limits

Status: Accepted (2026-11-02); revised 2026-12-11: the return-address cookie, the per-packet `session_token` and the
signed refusals gave way to the encrypted connection of [ADR 0066](0066-encrypted-game-connection.md).

## Context

A single sequential `u32` used to serve both as the authentication of Client → Server packets and as the player's
generation, which the server sends to everyone. Anyone who could spoof a source address could therefore act for another
session: a forged disconnect ended the victim's session, and forged requests filled the victim's reliable lane with
refusals. Each `ClientHello` from a new address also took a slot and ran Lua on the server thread, so a flood of
spoofed addresses could occupy the server entirely.

## Decision

- **Two values.** `session_token` is a `u64` secret from the operating system's CSPRNG. `ServerHello` carries it
  inside the encrypted connection, and the [control channel](../protocol/control-channel.md) presents it to bind itself
  to that connection. `player_token` is the public `u32` generation that Server → Client packets carry
  ([ADR 0004](0004-protocol-v2-envelope.md)). They have different types, so the server and its tests cannot mix them
  up.
- **Limits apply after the address is proven.** The return-address cookie of the game connection
  ([ADR 0066](0066-encrypted-game-connection.md)) comes before any slot, name or `player_connecting` event. Then each IP
  may hold a limited number of connections and start new ones at a limited rate; the operator sets both
  (`[network] max_connections_per_ip` and `connection_attempts_per_minute`, defaults in
  [configuration](../server/configuration.md)). The table of tracked addresses is bounded, and only proven addresses are
  tracked, so the bound applies to real addresses, not to a spoofed flood. Loopback is exempt, because bots and local
  clients run there, unless the operator sets `limit_local_connections` for a tunnel or a proxy on the same machine;
  the log says once that the exemption is in effect.
- **A repeated `ClientHello` returns the same session** and does not extend it.
- **Logging is rate-limited.** A warning about a sender passes a per-IP budget and a shared one; the shared budget holds
  against spoofed addresses, each of which would otherwise get a fresh per-IP budget. Suppressed warnings are counted
  and logged as one line per second.
- **Lua player handles are bound to their connection.** After `player_disconnect` a handle affects no one, even when a
  new player takes the same id. Every handle of a connection shares one liveness flag, so this check needs no extra
  lookup.

A reliable lane that stops moving ends its connection ([ADR 0007](0007-reliable-event-lane.md)), so forged or lost acks
cannot hold the server's queue for a session.

## Consequences

- A handle of a player who left answers `nil, err`; a gamemode that relied on reusing handles must take the new one.
- Per-IP limits are by address: a NAT with more players behind it than the limit allows hits them, and the operator
  raises the limits for such a setup.

## Alternatives considered

- **Server state for every `ClientHello` (a SYN queue).** A flood of spoofed addresses fills it by itself. Rejected.
- **A fixed per-IP limit.** A LAN event or a household behind one router needs more than the default, and the loopback
  exemption covers only local clients. Rejected.
- **Checking the generation through the server facade inside a handle.** A handle already reads its id inside the
  facade access, and nested access is not allowed; a shared per-connection liveness flag needs none. Rejected.
