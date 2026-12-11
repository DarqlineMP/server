# A server-scoped device credential, proven in the handshake and kept by the launcher

Status: Accepted (2026-11-08); revised 2026-12-11: the proof signs the encrypted connection's binding
([ADR 0066](0066-encrypted-game-connection.md)), and the core also takes the credential as proof that a rejoin under a
held name is the same device ([ADR 0111](0111-rejoin-replaces-the-session-of-the-same-device.md)).

## Context

The auth resource of [ADR 0052](0052-auth-gate-preauth.md) needs to recognize the same device coming back to its
server, without a global account id that would let servers link a player across the network, and without trusting
anything the client merely claims. The private key behind such a credential must never enter the game process.

The launcher also needs to tell a login in progress from a session: reporting the player as connected as soon as
`ServerHello` arrives would claim a session before the auth resource has decided anything.

## Decision

- **The proof rides in `ClientHello`.** `credential_key` is an Ed25519 public key, and `credential_proof` is its
  signature over `"DarqlineMP credential\0"` ‖ `server_key` ‖ the connection's binding. The binding is the handshake
  hash of the encrypted game connection ([ADR 0066](0066-encrypted-game-connection.md)), so a proof means nothing on any
  other connection; the server key binds it to this server. All zeros means no credential. A proof that does not
  verify gets `ConnectReject` `invalid_credential`, or `name_taken` when its key is that of the
  [rejoin](../protocol/connection.md#rejoin) it claims to be. See [Handshake](../protocol/connection.md#handshake).
- **The credential is optional.** Without one, `pending:credential()` returns `nil` and the auth resource decides what
  that means. With one, the resource sees only an opaque `credential_id`, the hex SHA-256 of the key, and only through
  the pending handle. It is the same for one computer on one server and different on every other server.
- **The core uses it for one thing of its own.** A `ClientHello` that proves the same key as the holder of its name
  replaces that holder's session ([ADR 0111](0111-rejoin-replaces-the-session-of-the-same-device.md)).
- **The launcher holds the keys and signs.** The launcher (open source) keeps a separate random seed for each server
  key, encrypted for the current Windows user, and saves it before the first proof goes out. During the handshake the
  client asks the launcher for a proof of the connection's binding; the launcher signs for the server key of the
  connect request it issued itself, never for a key the client names, and limits how many proofs one game process can
  get. The client waits up to one second for the answer and connects without a credential if none comes. The game
  process never sees the private key.
- **Login is a visible stage.** `ServerHello.auth_pending` tells the client that the connection waits for the auth
  resource; acceptance arrives as [`AuthAccepted`](../protocol/connection.md#authaccepted-0xa1), a critical event on the
  reliable event lane, after the login screen events if there are any ([ADR 0055](0055-web-auth-assertion.md)). The
  client reports the stage to the launcher: "signing in" while it waits, "connected" only after `AuthAccepted`, and
  "rejected" when the login ends otherwise: "refused" with the server's reason after a refusal, a timeout or the auth
  resource stopping, "no answer" when the server goes silent.

## Consequences

- `ClientHello` carries the credential key and proof, and `ServerHello` the `auth_pending` flag (the sizes are in
  [Connection](../protocol/connection.md)). The launcher's channel to the client has a credential request and answer
  and the "signing in" stage.
- A server the player connected to on their own cannot use the player's credential at another server: every proof is
  signed for the key of the server that receives it, and for one connection to it.
- The [control channel](../protocol/control-channel.md) asks for a proof of the same credential over its own TLS
  connection ([ADR 0062](0062-secure-control-channel.md)).

## Alternatives considered

- **A separate challenge in PreAuth.** A new packet, single-use state on the server and one more round trip, while the
  connection's binding already is a challenge unique to the connection. Rejected.
- **One master secret with per-server seeds derived from it.** The file would not grow, but one server's credential
  could not be reset alone. Rejected.
- **Requiring a credential on servers with an auth resource.** Development clients that connect without the launcher
  could not join. Rejected.
- **Only relabeling the kick in the launcher.** Without a PreAuth flag and an acceptance signal the client cannot tell
  a login in progress from a session. Rejected.
