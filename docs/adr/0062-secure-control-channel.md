# A TLS control channel next to the game's UDP, pinned to the server identity

Status: Accepted (2026-11-16); since [ADR 0066](0066-encrypted-game-connection.md) the game connection is encrypted too: `ServerHello` carries no
signature, and the session secret no longer travels in clear

## Context

Game traffic is not encrypted, so nothing secret can travel in a game packet: not a password or a one-time code a
player types into a login form, and not an operator's console session. Web login
([ADR 0055](0055-web-auth-assertion.md)) solves the first for a server that runs its own HTTPS site, but a server that
keeps accounts locally would need a site and a certificate just to take a password. The operator console
([ADR 0026](0026-operator-control-plane-dispatcher.md)) had only its standard-input adapter. Voice chat
([ADR 0051](0051-server-relayed-voice-chat.md)) will need a place to hand out its tickets.

All three need the same thing: an encrypted, authenticated connection to this server, without a certificate authority,
that carries small requests and their answers.

## Decision

- **A separate TCP connection with standard TLS 1.3.** The game's UDP protocol is unchanged apart from announcing the
  port. The server uses a maintained TLS library and enables TLS 1.3 only; there is no plain-text mode, no fallback
  and no cryptography of the project's own. The wire is in [Secure control channel](../protocol/control-channel.md).
- **The certificate is the server identity.** The server presents a self-signed certificate over its Ed25519 identity
  key, the key the launcher already pins from the server list or remembers on first connect. A client completes the
  handshake only with the holder of the key it pinned. The channel therefore inherits the trust a player or an
  operator already has in the server, and adds no second key to manage.
- **`ServerHello` announces the port.** `control_port` is signed with the rest of `ServerHello`. By default it is the
  game port's number and shares the TCP listener of the client files: a TLS connection and an HTTP request differ in
  their first byte. An operator who opened one port number for UDP and TCP opens nothing new.
- **Two roles, one frame format.** A *player* channel is bound to a game connection: it presents that connection's
  player id and session secret inside TLS and, when the connection brought a credential
  ([ADR 0053](0053-server-scoped-credential-proof.md)), a signature by that credential over the TLS exporter value
  of this very connection. The signature of `ServerHello` covers the credential the connection holds, so a client
  that sent one never joins a connection that holds none or another, and never opens a channel where the server would
  ask for no proof. An *operator* channel presents an operator's name and token and depends on no game connection. A
  role reaches only its own consumer.
- **Requests are typed per consumer.** A request names a consumer, that consumer's schema version and a request id;
  the reply carries a status and the consumer's body. The first consumers are `auth` (a login request for the
  [auth resource](0052-auth-gate-preauth.md)) and `operator` (a console line). The channel is not a tunnel for
  resources: a new consumer gets its own schema, role and limits.
- **The channel session outlives the connection.** Request ids only grow within a session, and the server keeps the
  last replies. A request repeated after a reconnect gets the reply it missed and does not run twice. A player's
  session ends with its game connection, so an old channel can never speak for the connection that takes the same
  player id next.
- **TLS protects the connection, not the content.** After decryption the server checks the role, the consumer, the
  binding, the schema, the size and the rate of every request, and answers each exactly once. Requests before login
  have a hard cap per game connection, lower without a credential.
- **Only the auth resource's own page reaches it.** The client stamps an auth request with the id of the view the
  page runs in, and the server takes the request only if the auth resource has that view open on that connection.
  The page of another resource gets `forbidden`.
- **The server gives the auth resource its primitives.** Password hashes are Argon2id with a salt of their own,
  computed on a worker thread; one-time codes follow RFC 6238 and report their time step, so a resource can take
  each code once; `dlmp.seal` encrypts what the storage holds with a key kept in `server_secrets.key`. No resource
  writes cryptography in Lua.
- **The decisions take no I/O.** Connections only carry frames to the server loop; a plane inside the game session
  decides with the step time ([ADR 0046](0046-server-step-time.md)) and returns frames to write. An auth request
  reaches the auth resource through the event stream ([ADR 0048](0048-game-event-stream.md)), in order with the
  game's events.
- **The remote console is an adapter, not a second console.** An operator's line runs through the same function as a
  line typed on standard input and gets the same answer. Each operator has a list of command names it may run; a
  token is stored only as its SHA-256. Every remote line, run or refused, is written to the log with the operator and
  the address, and the text of `password set` is left out.

## Consequences

- The wire revision changes: `ServerHello` grows by `control_port` to 155 bytes, and its signature also covers the
  credential key the connection holds.
- The server depends on `rustls` with the `ring` provider (through `tokio-rustls`), on `rcgen` for the
  certificate, and on `argon2` and `ring` for the auth resource's primitives. The frames, the pinned TLS setup and a blocking client live in a small crate of their own,
  `darqlinemp-control`, which the game client links too.
- The identity key now also signs TLS handshakes. The messages are domain-separated: TLS signs under its own context
  string, the game protocol under `DarqlineMP ...\0` prefixes.
- A player connection without a credential (a development client started without the launcher) binds its channel by
  the session secret alone. That secret travels in clear over UDP, so for such a connection the channel is no
  stronger against an attacker on the network path than the game session itself. A connection with a credential is:
  the attacker cannot sign the exporter value.
- A resource console command answers a remote operator with what it printed; the console's own commands now return
  their answer as text, and the local console logs that text.
- A pinned key is now worth more, so replacing it must not strand the players who hold it. The server can rotate
  its identity: the old key signs the hand-over to the new one, the [server query](../protocol/connection.md#key-rotation)
  carries the statement, and a launcher that remembers the old key asks the player once whether to accept the new
  one. The channel itself is not involved: it only ever accepts the key it was given.

## Alternatives considered

- **Encrypting the game's UDP protocol.** A different project: it changes every packet and still needs a reliable
  request and reply layer on top. Rejected for this purpose.
- **A separate TLS key, signed by the identity key.** Needed only for a TLS library without Ed25519. It adds a
  delegation statement and its own verification code on the client. Rejected: the chosen library signs with Ed25519.
- **Raw public keys (RFC 7250) instead of a certificate.** The cleanest fit for a pinned key, but few TLS stacks
  outside this one support them, and a console client in another language should be able to connect. Rejected.
- **A port of its own by default.** Every host would have to open and publish one more port, and a forgotten one
  shows up only when a player tries to log in. Rejected in favor of sharing the listener; a separate port stays a
  setting.
- **An operator key pair instead of a token.** Nothing secret on the server, but every console client would need the
  exporter value and a signature. A random 256-bit token inside a pinned TLS connection is enough, and any client
  can send it. Rejected for now.
- **A classic remote console: one password in clear over TCP.** No confidentiality, no per-operator rights, no trail.
  Rejected.
