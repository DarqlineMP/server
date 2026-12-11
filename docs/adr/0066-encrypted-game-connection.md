# The game connection is an encrypted UDP protocol without a fingerprint

Status: Accepted (2026-11-26); revised 2026-12-11: AES-256-GCM and an AES packet number mask. The wire is in
[Connection](../protocol/connection.md).

## Context

Game packets traveled as plain UDP datagrams. Their only protection was the `session_token` they echoed, a secret that
anyone on the path could read and replay. Such an observer could act for the player: send their chat, their shots,
their view actions and their auth assertion, or end their session. They could also read everything the server sent,
and they could guess the server password offline from a captured `ClientHello`. Signatures on `ServerHello` and
`ConnectReject` proved who answered, but nothing after the handshake was authenticated.

The game needs integrity, confidentiality and replay protection in both directions. It must keep the semantics of the
two kinds of traffic it carries: fast frames that are useless once a newer one exists, and reliable events with their
own acknowledgements and resends ([ADR 0007](0007-reliable-event-lane.md)).

A large part of the players are behind national filtering that classifies traffic by protocol. Standard secure
transports are easy to recognize there. A QUIC v1 Initial packet is encrypted with a published key, so any middlebox
can decrypt it and read the server name. DTLS and WireGuard carry fixed header bytes and fixed message sizes. Traffic
that is recognized can be slowed down or dropped for everyone, and players then need a VPN to play at all. The game
connection must not be recognizable as a known protocol.

On a busy server, sealing datagrams is a large part of the CPU time: in profiles of 150 to 600 players on 4 vCPUs it
took 21 to 45 % of it, and the share grows as more players see each other. One seal, measured on one core of the
official server's VPS (a 4-vCPU KVM guest of a Haswell-class CPU with AES-NI and AVX2) and of a desktop Zen 5 CPU, for
game payloads of 64, 200 and 1175 bytes:

| Seal of one datagram | VPS | Zen 5 |
|---|---|---|
| ChaCha20-Poly1305 in portable Rust, BLAKE2s mask | 2.74 / 3.11 / 4.59 µs | 1.36 / 1.57 / 2.12 µs |
| ChaCha20-Poly1305 from ring, BLAKE2s mask | 0.79 / 0.99 / 1.78 µs | 0.31 / 0.35 / 0.67 µs |
| ChaCha20-Poly1305 from ring, AES-256 block mask | 0.35 / 0.55 / 1.55 µs | 0.18 / 0.23 / 0.52 µs |
| AES-256-GCM from ring, AES-256 block mask | 0.32 / 0.45 / 0.96 µs | 0.10 / 0.13 / 0.22 µs |

## Decision

- **A Noise handshake on the game's UDP port.** A client and the server run the Noise pattern NN
  (`Noise_NN_25519_AESGCM_BLAKE2s`) through a maintained implementation of the Noise framework, which takes its AEADs
  from ring. As Noise defines for AESGCM, the nonce is 32 zero bits followed by the packet number in big-endian order.
  Both sides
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
  random lengths. After the handshake, a datagram is a masked 8-byte packet number followed by the AES-256-GCM
  ciphertext of the Noise session. The mask is the first 8 bytes of the AES-256 encryption of a 16-byte sample under
  the sender's mask key, as in QUIC's header protection
  ([RFC 9001 §5.4.3](https://www.rfc-editor.org/rfc/rfc9001.html#section-5.4.3)). The sample is the first 16 bytes
  after the packet number: the encrypted frame, followed by the start of its tag when the frame is shorter than 16
  bytes. The server sends the 32-byte mask keys inside the encrypted handshake. The pre-handshake seal and the mask are
  not security mechanisms: they only make every byte look random to a middlebox that does not know the server.
- **A key seals at most 2^28 datagrams.** For packets of at most 2^11 bytes, RFC 9001 Appendix B.1.1 bounds the
  confidentiality of AES-GCM at 2^28 packets per key, and neither end sends a datagram over 1200 bytes. The count is of
  seals, including datagrams the socket failed to send. A side refuses to seal past 2^28, and it closes the connection
  once it has sealed 2^28 − 2^16 datagrams, which leaves room for the close and its repeats. The player then joins
  again: at 100 datagrams a second this happens after 31 days of one connection, at 1000 after 3 days.
- **Packet numbers reject replays.** Each direction numbers its datagrams from zero, and the number is the AEAD nonce.
  A receiver accepts a number once, inside a window of the last 1024 numbers, and only after its datagram
  authenticates. A modified datagram fails authentication.
- **One connection carries every kind of traffic.** After the handshake, the first plaintext byte of a datagram names
  its frame: the hello, one game packet, the close, a voice frame ([ADR 0051](0051-server-relayed-voice-chat.md)), or
  several game packets the server packs at its frames flush
  ([ADR 0112](0112-overload-sheds-frames-not-players.md)). The client sends `ClientHello` as its first frame and
  repeats it until the server answers. The server hands the first copy to the session and answers repeats with the same
  `ServerHello`. Packet layouts are unchanged, except that the `session_token` field is gone
  from every Client → Server packet: the connection authenticates the sender. Fast frames stay unreliable and carry
  their sequence numbers. The reliable event lane keeps its own `event_id`, acknowledgements, bundles and
  retransmission timeout.
- **Every packet fits one datagram on any path.** A datagram carries at most 1200 bytes of UDP payload, which every
  path that games use takes without fragmentation. After the packet number, the frame byte and the authentication tag,
  a game packet takes up to 1175 bytes, and reliable bundles are capped there.
- **The connection is the session.** The close frame ends the session at once; there is no bye packet. It carries an
  application close code, and a refusal or a kick also carries its `ConnectReject` or `KickNotify`. These packets carry
  no signature, because the handshake already proved the server. A version mismatch closes the connection without
  a `ServerHello`. For a short time after the server closes a connection, it answers every datagram it accepts on that
  connection, except a close, with its close again, so one lost close does not leave the client waiting for its
  timeout. A server that is stopping does not wait out that time. A client that closes sends up to three copies of its
  close at once instead: its socket ends with the connection, so nothing is left to answer later. Both ends still end
  a session after 15 seconds without a game packet.
- **The server names a connection by its address.** The server holds at most one connection per address: a handshake
  from an address that already has one is ignored until that connection ends. The listener also caps the connections
  it holds in total and per IP, handshaking ones included; loopback has no per-IP cap unless `limit_local_connections`
  is set. The session's limits on
  connections per IP, connection attempts and password attempts apply as well.
- **`session_token` is the control channel's secret.** `ServerHello` carries it encrypted, and the
  [control channel](../protocol/control-channel.md) presents it to bind itself to the game connection. Without a
  credential, the binding is as strong as the game connection itself.
- **No plain mode.** Neither end speaks the plain protocol, and nothing falls back to it. A plain `ClientHello` gets no
  answer, so an old client times out. Only the [server query](../protocol/connection.md#server-query) stays a plain,
  signed UDP exchange on the game port. Its format is frozen and the launcher sends it before it trusts any key. The
  server tells it apart by its first byte and the magic `DQRY`.

## Consequences

- Game packets carry no session token of their own, `ClientHello` carries no cookie or nonce, and `ServerHello` and
  `ConnectReject` carry no key or signature: the handshake proves the server, and the connection authenticates every
  packet. The client's identity is proven only by its credential in `ClientHello`, when it has one
  ([ADR 0053](0053-server-scoped-credential-proof.md)).
- Each game datagram costs 25 bytes: the packet number, the frame byte and the tag. The server pays for one AEAD
  operation per datagram in each direction and for two key agreements and a signature per handshake. A join takes
  three round trips before `ServerHello`: the cookie, the handshake and the hello.
- The protocol is a composition of standard parts: the Noise framework defines the key schedule, and the primitives
  are X25519, AES-256-GCM, BLAKE2s, Ed25519, and XChaCha20-Poly1305 for the handshake datagrams; the packet number
  mask is QUIC's header protection over AES. It introduces no primitive and no key derivation of its own, as
  [ADR 0062](0062-secure-control-channel.md) requires.
- With AES-256-GCM from ring and the AES block mask, a seal costs 79 to 88 % less on the VPS and 90 to 93 % less on the
  desktop CPU than with the portable ChaCha20-Poly1305 and a BLAKE2s mask, and opening gains as much. The `aes` crate
  computes the mask block, because ring exposes single AES blocks only as QUIC's 5-byte mask. On a CPU without AES
  instructions, ring falls back to a constant-time software AES; a client opens at most a few hundred datagrams a
  second, so the cost stays small there.
- Neither end opens a datagram over 1200 bytes, so AES-GCM withstands 2^57 forgery attempts per key (RFC 9001 §6.6 and
  Appendix B.1.2). Neither end counts the datagrams that fail to open: at a million forged datagrams a second, 2^57
  attempts take more than 4000 years.
- The server query keeps its plain magic and stays recognizable. It is sent by the launcher once per server, not
  during play.
- Voice travels in this connection as a frame kind of its own ([ADR 0051](0051-server-relayed-voice-chat.md)). The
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
- **ChaCha20-Poly1305 with a BLAKE2s mask.** The first form of this protocol. With ring's ChaCha20-Poly1305 a seal
  costs 61 to 78 % less than with the portable backend, but the BLAKE2s mask (two compressions, 410 ns on the VPS
  against 17 ns for one AES block) then remains up to half of it. With the AES mask it has no per-key limit, but on the
  VPS a seal still costs 8 % more than AES-256-GCM at 64 bytes and 62 % more at 1175 bytes. Rejected.
- **QUIC's ChaCha20 header protection as the mask.** One ChaCha20 block costs 180 ns on the VPS, ten times one AES
  block. Rejected.
- **A 5-byte packet number masked by ring's QUIC header protection.** It would save the `aes` crate and 3 bytes a
  datagram, but it changes the datagram layout and the replay window for no gain in speed. Rejected.
- **Rekeying instead of closing near the 2^28 limit.** Both ends would have to agree on the datagram at which the key
  changes while datagrams arrive out of order, for a reconnect that comes after days. Rejected.
