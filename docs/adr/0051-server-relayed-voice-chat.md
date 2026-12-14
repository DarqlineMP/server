# Voice chat travels inside the game connection, relayed by the game server

Status: Accepted (2026-11-06); revised 2026-12-13: voice travels inside the game connection, routes name listeners
only for speakers, a channel has a radio or telephone sound, and the listener's client muffles a voice behind an
obstacle. The wire is in [Voice](../protocol/voice.md).

## Context

Voice is a platform service, not a sound or audio stream that a game mode plays. Voice media needs low latency,
protection against eavesdropping on the path, backpressure independent of gameplay, and recipients chosen by the
server. The reliable event lane retransmits and orders events, which delays audio behind lost packets, and the TLS
control channel carries bounded requests and replies over TCP, not continuous media.

Voice first ran on a QUIC connection of its own. QUIC is recognizable on the path, and networks that filter it cut
voice off while the game kept running. The encrypted game connection ([ADR 0066](0066-encrypted-game-connection.md))
already gives voice an authenticated server, encryption, replay protection and a binding to the player, without a
fingerprint.

## Decision

### Transport

- **A frame kind of the game connection.** A voice frame is one datagram of the player's game connection, with a frame
  kind of its own, under the same keys and on the same port. There is no second connection, port, ticket or
  handshake. A client sends its Opus packet with its counters and target, and the server relays it with the speaker's
  identity and distance.
- **Every player is in voice.** On a server that relays voice, every connection that joined, past PreAuth, may send
  and receive voice frames. A client with voice chat turned off receives frames and does not play them.
- **Policy and channels are game packets.** `ServerHello` says whether the server relays voice. Whether the player may
  transmit and the list of its channels reach the client as packets on the reliable event lane, ordered with the rest
  of the game state, whenever they change.
- **Voice has a queue of its own.** The thread that reads the game socket passes voice frames to a relay thread
  through a bounded queue, with a share per connection, and never waits for it. The relay checks each frame, follows
  the routes the server gave it, seals one copy per listener and sends without waiting. Under overload voice frames are
  lost first: they never take a place in the server loop's queue, and a copy is dropped when the socket cannot take it
  or when the socket's send buffer is half full, the other half being kept for game packets. Windows cannot measure the
  send buffer, so there a game packet the socket refuses waits for room, up to 5 ms per send, and voice sends nothing
  for 100 ms after any refusal: the room that frees goes to the game packets.
- **A malformed voice frame is dropped.** Ending the game connection for it would cost the player the session, and the
  frame could only harm its own sender.

### Relay and authority

- **Relayed, not mixed.** The server checks each frame and forwards the original compressed Opus frame to the chosen
  recipients. It does not decode, mix or log media. In the outgoing frame the server itself sets the speaker's id and
  `player_token`; the sender cannot choose them. Encryption is client-to-server, not end-to-end: the server can
  technically see the Opus payload, which is why there is no built-in recording and no Lua access to media.
- **Authority.** The client owns the input device, push-to-talk, local volume and per-player mute. The server owns the
  right to transmit and the choice of recipients, based on player lifecycle, world scope, position and the game mode's
  policy. Lua sets only long-lived policy: no Lua callback runs per media frame, and no resource builds a recipient list
  per frame.
- **First scope: proximity push-to-talk.** Living, spawned players the server allows may talk; only players in the same
  world and interior within a server-side radius hear them, with hysteresis at the edge so a listener on the boundary
  does not flicker in and out. The client fades and positions each speaker in 3D and muffles it behind obstacles
  (below). Open mic, recording, transcription and media moderation APIs are outside this scope.
- **Channels: team and radio.** A channel is a server object a resource creates, with the players it adds; it goes
  away with that resource. A frame into a channel reaches every other member at any distance, in any world and
  interior, and the listener plays it without a position, at a volume of its own. The decisions:
  - *Who else hears.* By default only members. A channel created with `nearby` is also heard by the players in range
    of the speaker, as a voice nearby: a radio others overhear, while a team channel in a deathmatch stays secret
    from the enemy standing next to the speaker. A listener who is both a member and in range gets one copy, the
    channel's.
  - *Several channels.* A player hears every channel it is in and talks into one at a time: the client's second
    push-to-talk key talks into the channel the player chose, by a key that steps through its channels or in the
    settings. Each frame names its target, and the relay checks the membership on every frame. A key per channel
    was rejected: it multiplies core keys and does not fit a player with many channels.
  - *The dead and spectators.* Every member hears its channels in any state. By default only a living member in the
    world speaks in a channel, as nearby, so a killed player cannot call out positions to the living. A channel
    created with `anyone_speaks` lets dead, not yet spawned and spectating members speak as well, for an
    administration channel. A game mode's mute holds in every channel.
  - *Limits.* A channel has at most 128 members and a player is in at most 8 channels; adding past either fails and
    leaves the membership as it was. The number of simultaneous speakers is not limited: a channel's egress is bounded
    by its members, and a listener that falls behind loses old frames in its send queue as it does nearby.
  - The client learns the names of its channels from the server so that it can show which one its key talks into. A
    membership belongs to a game connection, so a reused player id inherits none.
  - *Sound.* A resource chooses how a channel sounds when it creates it: normal, a radio (a narrow band, light
    distortion, hiss, and a click when a transmission starts and ends) or a telephone (a narrow band only). The server
    tells the sound with the channel's name and still never decodes a frame; the listener's client processes the
    decoded audio with sounds of its own, and plays a value it does not know as normal. Resources choose from this
    closed set and pass no filter parameters or sound files: a filter a server could tune would be one more input to
    validate on every client for little gain. The voice of the same speaker heard nearby has no effect, and a player
    can turn the effects off.
- **Codec.** Opus, mono, 48 kHz, with a base frame of 20 ms.
- **Untrusted input.** One Opus frame fits one datagram. The relay validates the sequence and timestamp, flags, size,
  the codec profile and the rate; stale, duplicate, oversized and flooding frames are dropped. Queues are bounded: when
  a receiver falls behind, old frames are lost instead of latency and memory growing. Discontinuous transmission,
  forward error correction and bitrate adapt to the measured state of the connection.

### Routes

The relay forwards a frame by the speaker's route: whether it may transmit, and whom its frames reach nearby and in
each of its channels. With push-to-talk few players speak at once, so routes are built for speakers only.

- **Every connection that may transmit keeps a route; only a speaker's route names listeners.** A route without
  listeners says who the speaker is and that it may transmit. The server gives it when the player joins voice and
  takes it away when the player leaves or is muted. Policy and channel lists are told only to the players whose policy
  or channels changed. A pass with no speaker reads no player. The routes name listeners by their game connection, so
  a connection that ends stops receiving voice at once.
- **A speaker's listeners come from a grid.** While a player speaks, each pass puts the players who hear into a grid of
  square cells per world and interior, built from their positions at that moment, and looks for the speaker's listeners
  only in the cells around it. The members of its channels come from an index of each player's channels. The grid is
  not kept up to date between passes, for the same reason as the streaming grid
  ([ADR 0035](0035-player-streaming-by-world-scope.md)).
- **The first frames of a transmission wait for the speaker's listeners.** A frame on a route without listeners passes
  the stream checks and waits in the relay, which asks the server loop for the speaker's listeners. The loop answers in
  its next step with a pass for the waiting speakers alone, and the relay then sends the waiting frames in order. Up to
  16 frames (320 ms) wait per speaker; past that, the oldest is dropped, and a frame that waited longer than 320 ms is
  dropped instead of sent. Each speaker has room of its own. The relay asks for a speaker at most once per 100 ms while
  its frames wait. Every change of the routes reaches the waiting frames before the relay takes its next frame.
- **A waiting frame is not speech yet.** The relay checks a waiting frame against the listeners when they arrive. A
  frame the speaker may not send, such as one to the players nearby from a dead player, is dropped then.
- **A speaker keeps its listeners while it speaks.** The periodic pass every 100 ms picks every speaker's listeners
  again as the players move. Once the relay has taken or held no frame of a speaker for 300 ms, its route loses its
  listeners, and its next transmission waits for them again.
- **A pass for waiting speakers costs in proportion to them.** It reads only the speakers the relay asked for since the
  last pass and the speakers whose channels changed, and only the periodic pass ends the speech of those whose frames
  stopped. A pass that tells players of a change of their channels also picks again the listeners of the speakers whose
  routes the change touches, so nobody is told of a change the routes do not follow yet. It reuses the places the last
  pass took when they are younger than the periodic pass's period. The asks of all clients together add at most one
  placement of the players per 100 ms to those of the periodic pass.

### Player consent and presentation

- **Neither the server nor a resource can open the microphone or start transmission.** Push-to-talk is a core key
  binding ([ADR 0037](0037-key-binding-layers.md)). The client shows when the player is transmitting and lets the player
  choose devices, set the overall voice volume and mute individual players. Resource pages keep having no microphone
  access ([ADR 0049](0049-resource-client-files-and-views.md)).
- **The transmit indicator belongs to the client.** It is a small microphone. The server's theme chooses only its
  place, and a resource view's page learns the transmit state from the client so that it can present it in its own
  design as well. Neither removes the client's indicator: the client cannot verify what a page draws, so an indicator
  a page could switch off would let a server hide an open microphone.
- **Who is speaking.** A client marks a player on the nametag while that player's voice is being played, from its own
  audio. Resources learn it from the server: the `player_voice` event reports when a player starts and stops speaking,
  and `Player:is_speaking()` reads the current state. Both count only the frames the relay accepts from a speaker that
  may transmit on the frame's channel, whether or not anyone hears them, so they cannot be faked by a client that
  sends nothing or may not transmit, and they run once per transmission, never per frame. The event carries no audio
  and says nothing about who hears the speaker.
- **Occlusion is presentation, not hearing.** The server turns muffling behind walls and in closed cars on or off and
  sets its strength for everyone; the listener's client decides from what it shows whether a speaker is hidden, by
  casting a ray from its camera to the speaker's head and by the speaker's seat in a closed car. The server keeps
  sending frames to everyone in range, as before. Deciding on the server would need the world's collision there, which
  the server does not hold, and would gain nothing a listener could not undo by turning its volume up: the frames a
  player receives are those it may hear in any case, so a client that skips the muffling only hears them clearly.

## Consequences

- The server listens on one UDP port, and voice is as hard to tell apart on the path as the rest of the game. Voice
  frames get the game connection's replay window and its 25 bytes per datagram.
- Voice frames and game packets share the socket in both directions. The relay keeps its own queue and counters; the
  performance report has a voice line and a `voice` step kind of its own.
- With nobody speaking, voice costs the server loop nothing per player. Measured alone, with a thousand players spread
  over the map, a pass takes 33 ns with nobody speaking, about 20 µs with 10 speakers and 34 µs with 200, against
  2.7 ms for a pass that rebuilt every player's route.
- The first frames of each transmission reach the listeners after the server loop's next step instead of at once. A
  player who joins after the places were taken hears a new speaker from the next periodic pass, within 100 ms.
- The relay keeps the routes as a table it changes in place; the routes it holds are as current as the last change the
  loop handed it.
- Metrics cover only bytes and packets, loss, late and dropped frames and latency; payload and decoded audio are never
  logged. Channels that span servers are not part of this decision.

## Alternatives considered

- **The reliable event lane.** Retransmission and ordering delay audio behind lost packets. Rejected.
- **The TLS control channel.** TCP brings head-of-line blocking and mixes bounded request and reply with continuous
  media. Rejected.
- **A QUIC connection of its own, on the game port or another one.** The first form of this decision. It stays
  recognizable and filtered, and needs a second handshake and a ticket. Rejected.
- **Relaying in the server loop.** It ties every voice frame to the loop's step and its queue. Rejected.
- **Rebuilding every player's route each pass, with or without a grid.** Without one, the pass grew with the square of
  the player count; with one, it still reads every player ten times a second when nobody speaks. Rejected.
- **Routing only speakers and dropping the first frames of a transmission.** Every transmission would lose its first 20
  to 100 ms, more under load. Rejected.
- **Letting the relay pick listeners from positions the loop publishes.** The loop would still publish every player's
  position ten times a second, and the policy that decides who hears whom would live in two threads. Rejected.
- **Peer-to-peer mesh.** Exposes players' addresses, requires NAT traversal and multiplies the speaker's upload.
  Rejected.
- **Decoding and mixing on the server.** Costs CPU, removes per-speaker spatialization and mute, and widens the server's
  access to content. Rejected until a real consumer needs it.
- **An external voice service or a separate microservice.** Adds an account, a deployment and someone else's lifecycle.
  Rejected; voice is a module of the same server process.
- **Full WebRTC with a selective forwarding unit.** Provides ready media mechanisms but brings ICE/STUN/TURN, SDP and a
  large stack without a browser or peer-to-peer consumer. Rejected for the first scope; a separate audio-processing
  module may come later for open mic.
