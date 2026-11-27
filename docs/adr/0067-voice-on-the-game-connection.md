# Voice travels inside the encrypted game connection

Status: Accepted (2026-11-26). Supersedes the transport of [ADR 0051](0051-server-relayed-voice-chat.md): its QUIC
connection, voice ticket and UDP port. The relay, the authority, the channels and the codec of ADR 0051 stay. The wire
is in [Voice](../protocol/voice.md).

## Context

Voice ran on a QUIC connection of its own, opened with a ticket from the control channel, on a UDP port next to the
game port. QUIC is recognizable on the path, and networks that filter it cut voice off while the game keeps running:
the game connection moved to an encrypted UDP protocol without a fingerprint for that reason
([ADR 0066](0066-encrypted-game-connection.md)). Voice needs the same protection, and it already has everything it
needs from the game connection: an authenticated server, encryption, replay protection and a binding to the player.

## Decision

- **A frame kind of the game connection.** A voice frame is one datagram of the player's game connection, with a frame
  kind of its own, under the same keys and on the same port. There is no second connection, port, ticket or
  handshake. The envelopes keep their fields: a client sends its Opus packet with its counters and target, and the
  server relays it with the speaker's identity and distance.
- **Every player is in voice.** On a server that relays voice, every connection that joined, past PreAuth, may send
  and receive voice frames. A client with voice chat turned off receives frames and does not play them, as before.
- **Policy and channels are game packets.** `ServerHello` says whether the server relays voice. Whether the player may
  transmit and the list of its channels reach the client as packets on the reliable event lane, ordered with the rest
  of the game state, whenever they change.
- **Voice has a queue of its own.** The thread that reads the game socket passes voice frames to a relay thread
  through a bounded queue, with a share per connection, and never waits for it. The relay checks each frame, follows
  the routes of the last routing pass, seals one copy per listener and sends without waiting. Under overload voice
  frames are lost first: they never take a place in the server loop's queue, and a copy is dropped when the socket
  cannot take it or when the socket's send buffer is half full, the other half being kept for game packets. Windows
  cannot measure the send buffer, so there a game packet the socket refuses waits for room, up to 5 ms per send, and
  voice sends nothing for 100 ms after any refusal: the room that frees goes to the game packets.
- **A malformed voice frame is dropped.** It used to end the voice connection; ending the game connection for it would
  cost the player the session, and the frame could only harm its own sender.

## Consequences

- The server listens on one UDP port, and voice is as hard to tell apart on the path as the rest of the game.
- QUIC leaves both ends. The control channel loses its voice consumer, and `[voice] port` leaves the config.
- Voice frames get the game connection's replay window, and their cost on the wire is the game connection's 25 bytes
  per datagram.
- Voice frames and game packets share the socket in both directions. The relay keeps its own queue and counters, and
  the performance report keeps a voice line of its own.
- The routes name listeners by their game connection. A connection that ends stops receiving voice at once, and a new
  connection from the same address receives none until a routing pass names it.

## Alternatives considered

- **Keep QUIC, on the game port or another one.** It stays recognizable and filtered. Rejected.
- **Voice on the reliable event lane.** Retransmission and ordering delay audio behind lost packets. Rejected.
- **A second encrypted connection for voice.** A second handshake and a second flow buy nothing the game connection
  does not already give. Rejected.
- **Relaying in the server loop.** It ties every voice frame to the loop's step and its queue. Rejected.
