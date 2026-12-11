# A protocol envelope: revision check, stale-packet protection and strict decoding

Status: Accepted (2026-06-15); revised 2026-12-11: the per-packet session token gave way to the encrypted connection of
[ADR 0066](0066-encrypted-game-connection.md).

## Context

DarqlineMP speaks raw, fixed-layout UDP. Without an envelope around the packets, several classes of bugs are open
before any gameplay packet is written:

- an incompatible build connects and sends bytes the server tries to interpret;
- a client is known only by its address, so a stray or old datagram from that address passes as valid state;
- UDP reorders packets, so a late `PlayerSync` rolls a player back to an older snapshot;
- a delayed packet about a player who has left can bring that player back, and once the `player_id` is reused it can be
  mistaken for the new owner;
- a lazy decoder pads short packets with zeros and lets NaN or infinity reach the game.

Combat packets and everything after them rely on these being impossible, so the envelope comes first.

## Decision

- **The revision is checked in the handshake only.** `ClientHello` carries `protocol_version`, and the server compares
  it by strict equality. On a mismatch it closes the connection with the code `version` and sends no `ServerHello`
  (fail-closed). The client checks the revision in `ServerHello` as well. Packets after the handshake carry no version
  byte: both sides are already known to be compatible, and a per-packet byte would cost on every frame for nothing. See
  [Handshake](../protocol/connection.md#handshake).
- **A Client → Server packet belongs to its connection.** Every datagram is authenticated under the keys of one
  encrypted connection and accepted once ([ADR 0066](0066-encrypted-game-connection.md)), so a stray datagram, a
  replayed one or one of an earlier connection from the same address is dropped before it is decoded.
- **Server → Client packets about a player carry its generation (`player_token`).** The generation is unique for the
  lifetime of the server process and grows monotonically. A receiver keeps, per `player_id`, the live generation and a
  tombstone of the generation that has just left. A new generation means the id was reused (even if its `PlayerLeave`
  was lost); `PlayerLeave` removes only the matching generation; a straggler of a departed or older generation is
  dropped. The generation is public and authenticates nothing: it protects against stale packets and id reuse, not
  against spoofing.
- **Continuous state carries a sequence number.** The client numbers each `PlayerSync`; the server drops a frame that a
  newer one has overtaken and relays `seq` unchanged in `RemotePlayerSync`; a receiver applies a frame only if its `seq`
  is newer than the last one of the same generation. Discrete events do not use `seq`: their order comes from the
  [reliable event lane](0007-reliable-event-lane.md). The exact rules are in
  [Sequence and generation](../protocol/README.md#sequence-and-generation).
- **Decoding is strict on both sides.** A packet must be exactly as long as its layout, and a frame with any non-finite
  float is dropped. A malformed packet is dropped whole, never partially applied. See
  [Strict decoding](../protocol/README.md#strict-decoding).
- **The server's codec is canonical.** The wire layout lives in one place per implementation. The server's codec
  writes committed golden fixtures (`docs/fixtures/protocol/*.bin`); its tests check that encoding still produces those
  bytes and that decoding them yields the same values, and every other codec checks itself against the same files. A
  format change therefore cannot be blessed by two generators that agree with each other.
- **No backward compatibility.** A client of another revision is refused at the handshake; there is no negotiation of
  older formats.

## Consequences

- Gameplay packets are built on a transport that refuses incompatible builds, rejects stale and foreign datagrams and
  never applies a half-decoded packet.
- Every wire change bumps `PROTOCOL_VERSION`, and clients and servers must be upgraded together.
- Reliability is not part of the envelope: a lost packet is still lost. Events that must arrive use the reliable event
  lane, and death and respawn have their own life-state rules on top of the generation.

## Alternatives considered

- **A version byte on every packet.** It adds a byte to every frame, while compatibility is already settled by the
  handshake. Rejected.
- **Identifying a client by its address alone.** Any datagram from that address, including an old one, would pass as
  valid. Rejected.
- **A session token echoed in every Client → Server packet.** The first form of this envelope. Anyone on the path could
  read and replay the token, while the encrypted connection authenticates every packet. Rejected.
