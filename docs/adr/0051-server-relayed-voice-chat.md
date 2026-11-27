# Voice chat runs on its own encrypted channel, relayed by the game server

Status: Accepted (2026-11-06). Its transport is superseded by [ADR 0067](0067-voice-on-the-game-connection.md): voice
frames travel inside the encrypted game connection, without a QUIC connection, a voice ticket or a port of their own. The
relay, the authority, the channels and the codec stand. The wire is in [Voice](../protocol/voice.md).

## Context

Voice is a platform service, not a sound or audio stream that a game mode plays. Voice media needs low latency,
protection against eavesdropping on the path, backpressure independent of gameplay, and recipients chosen by the
server. None of the existing channels fits. Gameplay UDP is not encrypted, and its reliable lane retransmits and orders
events. The planned player-bound TLS control channel carries bounded requests and replies, not continuous media.

## Decision

- **A separate voice plane.** Each client opens one encrypted QUIC connection to the same game server process. Opus
  media travels as QUIC DATAGRAMs without transport retransmission; one reliable stream carries only the handshake,
  configuration and errors. Neither gameplay UDP nor the control channel carries media.
- **Bound to the game session.** After verifying the server identity, the client obtains a short-lived, single-use
  `voice_ticket` bound to the server identity, the current game session and its `player_token`
  ([ServerHello](../protocol/connection.md#serverhello-0x02)). The ticket is issued over the player-bound control
  channel, so voice depends on that channel. Disconnect, kick or reconnect revokes the old voice connection; a game
  session has at most one active voice connection.
- **Relayed, not mixed.** The server checks each envelope and forwards the original compressed Opus frame to the chosen
  recipients. It does not decode, mix or log media. In the outgoing envelope the server itself sets the speaker's id
  and `player_token`; the sender cannot choose them. Encryption is client-to-server, not end-to-end: the server can
  technically see the Opus payload, which is why there is no built-in recording and no Lua access to media.
- **Authority.** The client owns the input device, push-to-talk, local volume and per-player mute. The server owns the
  right to transmit and the choice of recipients, based on player lifecycle, world scope, position and the game mode's
  policy. Lua sets only long-lived policy: no Lua callback runs per media frame, and no resource builds a recipient list
  per frame.
- **First scope: proximity push-to-talk.** Living, spawned players the server allows may talk; only players in the same
  world and interior within a server-side radius hear them, with hysteresis at the edge so a listener on the boundary
  does not flicker in and out. The client fades and positions each speaker in 3D. Open mic, occlusion by walls,
  recording, transcription and media moderation APIs are outside this scope.
- **Channels: team and radio.** A channel is a server object a resource creates, with the players it adds; it goes
  away with that resource. A frame into a channel reaches every other member at any distance, in any world and
  interior, and the listener plays it without a position, at a volume of its own. The decisions:
  - *Who else hears.* By default only members. A channel created with `nearby` is also heard by the players in range
    of the speaker, as a voice nearby: a radio others overhear, while a team channel in a deathmatch stays secret
    from the enemy standing next to the speaker. A listener who is both a member and in range gets one copy, the
    channel's.
  - *Several channels.* A player hears every channel it is in and talks into one at a time: the client's second
    push-to-talk key talks into the channel the player chose, by a key that steps through its channels or in the
    settings. Each frame names its target, and the server checks the membership on every frame. A key per channel
    was rejected: it multiplies core keys and does not fit a player with many channels.
  - *The dead and spectators.* Every member hears its channels in any state. By default only a living member in the
    world speaks in a channel, as nearby, so a killed player cannot call out positions to the living. A channel
    created with `anyone_speaks` lets dead, not yet spawned and spectating members speak as well, for an
    administration channel. A game mode's mute holds in every channel.
  - *Limits.* A channel has at most 128 members and a player is in at most 8 channels; adding past either fails and
    leaves the membership as it was. The number of simultaneous speakers is not limited: a channel's egress is bounded
    by its members, and a listener that falls behind loses old frames in its send queue as it does nearby.
  - The client learns the names of its channels from the server so that it can show which one its key talks into.
    Membership changes reach the relay at the next routing pass; a membership belongs to a game connection, so a
    reused player id inherits none.
- **Codec.** Opus, mono, 48 kHz, with a base frame of 20 ms.
- **Player consent.** Neither the server nor a resource can open the microphone or start transmission. Push-to-talk is
  a core key binding ([ADR 0037](0037-key-binding-layers.md)). The client shows when the player is transmitting and lets
  the player choose devices, set the overall voice volume and mute individual players. Resource pages keep having no
  microphone access ([ADR 0049](0049-resource-client-files-and-views.md)).
- **The transmit indicator belongs to the client.** It is a small microphone. The server's theme chooses only its
  place, and a resource view's page learns the transmit state from the client so that it can present it in its own
  design as well. Neither removes the client's indicator: the client cannot verify what a page draws, so an indicator
  a page could switch off would let a server hide an open microphone.
- **Who is speaking.** A client marks a player on the nametag while that player's voice is being played, from its own
  audio. Resources learn it from the server: the `player_voice` event reports when a player starts and stops speaking,
  and `Player:is_speaking()` reads the current state. Both come from the frames the relay accepts, so they cannot be
  faked by a client that sends nothing or may not transmit, and they run once per transmission, never per frame. A
  resource uses them for a talking animation, an "on the air" list or moderation. The event carries no audio and says
  nothing about who hears the speaker.
- **Overload and untrusted input.** One Opus frame fits one datagram without fragmentation. The server validates the
  voice session and the generation of the game connection behind it, the sequence and timestamp, flags, size, the
  codec profile and the rate; stale, duplicate, oversized and flooding frames are dropped. Queues are bounded: when a receiver falls behind, old frames are
  lost instead of latency and memory growing. Discontinuous transmission, forward error correction and bitrate adapt to
  the measured state of the connection.

## Consequences

- Both ends use the same QUIC library, Quinn, with the TLS library and the key pinning of the
  [control channel](0062-secure-control-channel.md). A proof of concept confirmed ALPN, key pinning, bidirectional
  DATAGRAMs, behavior under loss and reconnect before the library was fixed. A QUIC stack that depends on the
  operating system's TLS was ruled out: it does not accept the Ed25519 certificate of the server identity.
- The voice wire gets a public specification of its own; the [protocol reference](../protocol/README.md) stays the
  format of gameplay UDP.
- The server publishes an immutable, latest-wins routing snapshot to the voice worker; I/O callbacks never enter Lua
  and never block the server tick. Channel membership is part of that snapshot: the relay checks a frame's channel
  against it, not against the game session. A radio or telephone sound for a channel and channels that span servers
  are not part of this decision.
- Metrics cover only the connection, bytes and packets, loss, late and dropped frames and latency; payload and decoded
  audio are never logged.
- The voice plane has a UDP port of its own, `[voice] port` in `server.toml`, and presents the certificate of the
  control channel.

## Alternatives considered

- **Gameplay UDP or its reliable lane.** No protection against an observer on the path; a shared queue and
  retransmission tie media to gameplay. Rejected.
- **The TLS control channel.** TCP brings head-of-line blocking and mixes bounded request/reply with continuous media.
  Rejected; the channel only issues the ticket.
- **Peer-to-peer mesh.** Exposes players' addresses, requires NAT traversal and multiplies the speaker's upload.
  Rejected.
- **Decoding and mixing on the server.** Costs CPU, removes per-speaker spatialization and mute, and widens the server's
  access to content. Rejected until a real consumer needs it.
- **An external voice service or a separate microservice.** Adds an account, a deployment and someone else's lifecycle.
  Rejected; voice lives as a separate module and listener in the same server process.
- **Full WebRTC with a selective forwarding unit.** Provides ready media mechanisms but brings ICE/STUN/TURN, SDP and a
  large stack without a browser or peer-to-peer consumer. Rejected for the first scope; a separate audio-processing
  module may come later for open mic.
