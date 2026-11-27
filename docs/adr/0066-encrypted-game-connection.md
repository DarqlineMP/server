# The game connection is an encrypted UDP protocol without a fingerprint

Status: Accepted (2026-11-26). Supersedes the return-address cookie, the per-packet `session_token` and the signed
handshake answers of [ADR 0042](0042-session-secret-and-return-address-cookie.md),
[ADR 0004](0004-protocol-v2-envelope.md) and [ADR 0053](0053-server-scoped-credential-proof.md); the wire is in
[Connection](../protocol/connection.md).

## Context

Game packets traveled as plain UDP datagrams. Their only protection was the `session_token` they echoed, a secret that
anyone on the path could read and replay. Such an observer could act for the player: send their chat, their shots,
their view actions and their auth assertion, or end their session. They could also read everything the server sent,
and they could guess the server password offline from a captured `ClientHello`. Signatures on `ServerHello` and
`ConnectReject` proved who answered, but nothing after the handshake was authenticated.

The game needs integrity, confidentiality and replay protection in both directions. It must keep the semantics of the
two kinds of traffic it carries: fast frames that are useless once a newer one exists, and reliable events with their
own acknowledgements and resends ([ADR 0007](0007-reliable-event-lane.md), [ADR 0057](0057-reliable-bundles.md) to
[ADR 0060](0060-backoff-for-a-silent-peer.md)).

A large part of the players are behind national filtering that classifies traffic by protocol. Standard secure
transports are easy to recognize there. A QUIC v1 Initial packet is encrypted with a published key, so any middlebox
can decrypt it and read the server name. DTLS and WireGuard carry fixed header bytes and fixed message sizes. Traffic
that is recognized can be slowed down or dropped for everyone, and players then need a VPN to play at all. The game
connection must not be recognizable as a known protocol.

## Decision

- **A Noise handshake on the game's UDP port.** A client and the server run the Noise pattern NN
  (`Noise_NN_25519_ChaChaPoly_BLAKE2s`) through a maintained implementation of the Noise framework. Both sides
  contribute a fresh ephemeral key, so every connection has new keys and its traffic keeps forward secrecy. There is
  no session resumption and no early data, so nothing a client sends can be replayed into a new connection.
- **The server signs the handshake.** With its answer the server sends an Ed25519 signature by its identity key over
  the handshake hash. The client checks it against the key it pinned for this server and sends nothing before the
  check passes. The identity key signs only, as it does for the server query. The handshake hash covers both
  ephemeral keys, so a relay that substitutes its own key gets a hash the server never signed.
- **The proofs sign the connection.** The handshake hash is the connection's 32-byte binding. The credential proof
  ([ADR 0053](0053-server-scoped-credential-proof.md)) signs it instead of a cookie and a nonce. The server password
  proof is an HMAC over it. Neither proof means anything on another connection. Both travel encrypted, so the password
  can no longer be guessed offline from captured traffic.
- **The address is proven before any key work.** A client first asks for a cookie: a MAC by a rotating server secret
  over the client's address. Only a handshake that brings a valid cookie gets the server's Diffie-Hellman and its
  signature. No answer is longer than the datagram it answers, so the port cannot amplify a forged sender's traffic.
- **No datagram has a fixed byte.** Before the handshake completes, each datagram is sealed with XChaCha20-Poly1305
  under a key derived from the server's public identity key and a random nonce. The handshake datagrams are padded to
  random lengths. After the handshake, a datagram is a masked 8-byte packet number followed by the ChaCha20-Poly1305
  ciphertext of the Noise session. The mask is derived from the ciphertext under a key that the server sends inside
  the encrypted handshake, as QUIC protects its headers. The pre-handshake seal and the mask are not security
  mechanisms: they only make every byte look random to a middlebox that does not know the server.
- **Packet numbers reject replays.** Each direction numbers its datagrams from zero, and the number is the AEAD nonce.
  A receiver accepts a number once, inside a window of the last 1024 numbers, and only after its datagram
  authenticates. A modified datagram fails authentication.
- **One connection carries three frames.** After the handshake, the first plaintext byte of a datagram names its frame:
  the hello, a game packet, or the close. The client sends `ClientHello` as its first frame and repeats it until the
  server answers. The server hands the first copy to the session and answers repeats with the same `ServerHello`.
  Every later game packet is one datagram. Packet layouts are unchanged, except that the `session_token` field is gone
  from every Client → Server packet: the connection authenticates the sender. Fast frames stay unreliable and carry
  their sequence numbers. The reliable event lane keeps its own `event_id`, acknowledgements, bundles and
  retransmission timeout.
- **Every packet fits one datagram on any path.** A datagram carries at most 1200 bytes of UDP payload, which every
  path that games use takes without fragmentation. After the packet number, the frame byte and the authentication tag,
  a game packet takes up to 1175 bytes, and reliable bundles are capped there.
- **The connection is the session.** The close frame ends the session at once and replaces `ClientBye`. It carries an
  application close code, and a refusal or a kick also carries its `ConnectReject` or `KickNotify`. These packets lose
  their signatures, because the handshake already proved the server. A version mismatch closes the connection without
  a `ServerHello`. A side that closed a connection answers the next datagrams of that connection with the close again
  for a short time, so one lost close does not leave the peer waiting for its timeout. Both ends still end a session
  after 15 seconds without a game packet.
- **The server names a connection by its address.** The server holds at most one connection per address: a handshake
  from an address that already has one is ignored until that connection ends. The listener also caps the connections
  it holds in total and per IP, handshaking ones included; loopback has no per-IP cap unless `limit_local_connections`
  is set. The session's limits on
  connections per IP, connection attempts and password attempts stay as they are.
- **`session_token` becomes the control channel's secret.** `ServerHello` still carries it, now encrypted, and the
  [control channel](../protocol/control-channel.md) still presents it to bind itself to the game connection. Without a
  credential, the binding is now as strong as the game connection itself.
- **No plain mode.** Neither end speaks the plain protocol, and nothing falls back to it. A plain `ClientHello` gets no
  answer, so an old client times out. Only the [server query](../protocol/connection.md#server-query) stays a plain,
  signed UDP exchange on the game port. Its format is frozen and the launcher sends it before it trusts any key. The
  server tells it apart by its first byte and the magic `DQRY`.

## Consequences

- The wire revision changes. Every Client → Server packet is 8 bytes shorter. `ConnectChallenge` and `ClientBye` are
  removed. `ClientHello` loses its cookie and nonce, and `ServerHello` and `ConnectReject` lose their key and
  signature.
- Each game datagram costs 25 bytes: the packet number, the frame byte and the tag. The server pays for one AEAD
  operation per datagram in each direction and for two key agreements and a signature per handshake. A join takes
  three round trips before `ServerHello`: the cookie, the handshake and the hello.
- The protocol is a composition of standard parts: the Noise framework defines the key schedule, and the primitives
  are X25519, ChaCha20-Poly1305, BLAKE2s and Ed25519. It introduces no primitive and no key derivation of its own, as
  [ADR 0062](0062-secure-control-channel.md) requires.
- The server query keeps its plain magic and stays recognizable. It is sent by the launcher once per server, not
  during play.
- Voice moved into this connection as a frame kind of its own ([ADR 0067](0067-voice-on-the-game-connection.md)). The
  control channel stays on TLS over TCP.
- The launcher signs the connection's binding for the credential proof, as it already does for the control channel.
- The client's transport lives in the client's Rust library, next to the control channel.
- An attacker on the path can still drop or delay packets. They can no longer read, forge, modify or replay them.
- A NAT that moves a player to another port mid-session ends the connection; the player reconnects, as with any change
  of address before.

## Alternatives considered

- **QUIC.** It brings all of this in one standard library, but its Initial packets announce the protocol and the
  server name to any middlebox that reads them, and networks that filter it are common among the players. Wrapping
  QUIC in an obfuscation layer hides its bytes but not its handshake sizes and timing. Rejected.
- **DTLS 1.3.** Its record headers and handshake are as recognizable as QUIC's, and the TLS library the project uses
  has no DTLS. Rejected.
- **WireGuard's protocol as it is.** Its messages start with fixed type bytes and have fixed sizes, and filters
  recognize it by them. This protocol keeps WireGuard's shape (Noise, cookies, a replay window) without its fixed
  bytes. Rejected as is.
- **Noise NK with the identity key converted to X25519.** One message shorter in effect, but it uses the signing key
  for Diffie-Hellman, which the key's library advises against. Rejected.
- **TLS over TCP for the game.** One lost segment holds every later frame behind it, which a game cannot afford, and
  long TCP connections to foreign hosts are slowed down in the same networks. Rejected.
- **Keeping `session_token` in every packet.** Redundant once the connection authenticates every packet, and 8 bytes on
  every Client → Server packet. Rejected.
