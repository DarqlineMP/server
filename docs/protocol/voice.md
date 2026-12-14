# Voice

Voice chat travels inside the player's [game connection](connection.md#transport): its voice frames carry Opus frames,
and two packets of the [reliable event lane](README.md#reliable-event-lane) tell the player whether it may transmit and
which channels it is in. The server relays each frame to the players who may hear it; it does not decode, mix or store
audio. The reasons for its shape are in [ADR 0051](../adr/0051-server-relayed-voice-chat.md) and
[ADR 0051](../adr/0051-server-relayed-voice-chat.md). Every multi-byte value is little-endian.

## The connection

- **Voice frames.** A voice frame is a frame of kind 3 of the game connection ([Session datagrams](connection.md#session-datagrams)):
  one datagram, sealed and replay-protected like a game packet, whose payload is one envelope below. There is no
  other connection, port, ticket or handshake for voice.
- **Who is in voice.** On a server that relays voice, `ServerHello` says so with `voice` 1. Every connection that joined
  is in voice: a connection in PreAuth sends and receives no voice frames. A server without voice chat sends `voice`
  0, ignores voice frames and sends none.
- **What a player is told.** A connection that joins voice gets its [`VoicePolicy`](#voicepolicy-0xa9) within a
  tenth of a second, and a new one on every change of `may_transmit`. Its channels come in [`VoiceChannels`](#voicechannels-0xaa) the
  same way: once it is in a channel, and on every change. A connection knows no channel until it is told one; a new
  connection learns its channels anew.

### VoicePolicy (0xA9)

Server → Client, on the reliable event lane.

```
[u8  packet_id = 0xA9]
[u32 event_id]
[u8  may_transmit]    // 1: the server takes this player's voice frames; 0: the game mode muted the player
[u8  occlusion]       // 0: off; 1..100: how strongly a voice behind an obstacle is muffled, in percent
```

`may_transmit` is the game mode's decision for this player and changes rarely; it does not follow the player's death
and respawn (see [Who may speak and who hears](#who-may-speak-and-who-hears)). Any other value than 0 or 1 makes the
packet malformed.

`occlusion` is the server's `[voice] occlusion_strength`, or 0 when `[voice] occlusion` is off; it is the same for
every player. It tells the client how to play voices nearby and changes nothing on the server: frames still reach every
player in range (see [Occlusion](#occlusion)). A value above 100 makes the packet malformed. Example:
[`voice_policy.bin`](../fixtures/protocol/voice_policy.bin).

### VoiceChannels (0xAA)

Server → Client, on the reliable event lane.

```
[u8  packet_id = 0xAA]
[u32 event_id]
[u8  count]                 // 0..8
count × {
  [u32 id]                  // the channel, never 0
  [u8  sound]               // 0 normal, 1 radio, 2 phone
  [u8  name_len]            // 1..32
  [u8  name[name_len]]      // UTF-8 without control characters
}
```

The channels the player is a member of now, in id order; an empty list: none. Each list replaces the one before. A
client shows the names when the player chooses the channel to talk into. A list with more than 8 channels, a repeated
id or an invalid name makes the packet malformed.

`sound` is how the client plays the frames it receives with this channel's id, chosen by the resource when it created
the channel. The client processes the decoded audio; the frames are the same for every sound.

- `0` normal: the voice as it was captured.
- `1` radio: a narrow band with light distortion and hiss, and a click when the speaker's transmission starts and when
  it ends. A frame lost within a transmission adds no click.
- `2` phone: a narrow band without noise or clicks.

A client plays a value it does not know as `0`. The player may turn the effects off; frames heard nearby (`channel` 0)
never get one, even from a member of a channel created with `nearby`. Example: [`voice_channels.bin`](../fixtures/protocol/voice_channels.bin).

## Voice frames

A voice frame holds one envelope, and an envelope is never split across frames.

**Codec.** Opus (RFC 6716), 48 kHz, mono, one frame of 20 ms per packet, at most 320 bytes. The server checks the
packet's first byte, which states the frame duration, the channel count and the number of frames (RFC 6716
section 3.1), and the packet's length. It reads nothing else of the audio.

### ClientVoice (0x01), Client → Server

```
[u8  type]         // 0x01
[u16 sequence]     // grows by one with every frame captured, also one the client could not send; wraps
[u32 timestamp]    // capture time of the frame's first sample, in 1/48000 s; wraps
[u8  flags]        // bit 0: the last frame of a transmission; the other bits are 0
[u32 channel]      // 0: the players nearby; otherwise one of the player's channels
[u8  opus[1..320]] // one Opus packet of the profile above
```

A client sends voice frames only while the player holds a push-to-talk key, and sets bit 0 of `flags` on the last
frame after the key is released. `channel` may change between frames of one transmission. Between transmissions `sequence` continues and `timestamp` jumps by the length of the
pause, and by at least one frame (960): a receiver that lost the last frame of a transmission finds the start of the
next one where `timestamp` leaves the grid of 960 per step of `sequence`.

The frames of a connection form a **stream** while they follow one another closely. When the server has taken no frame
of a connection for 2 seconds, the next frame starts the stream anew and its `sequence` and `timestamp` may have any
values. So a transmission after a pause of 2 seconds or more is taken whatever the pause did to the counters.

The server silently drops a voice frame that is not a `ClientVoice` (another type, unknown flags, or a payload that is
not an Opus packet of the profile), one that came before the connection joined, and a frame when:

- the connection may not transmit now, or may not transmit to `channel` (see
  [Who may speak and who hears](#who-may-speak-and-who-hears));
- `channel` is not 0 and names no channel the player is a member of, as the server's last routing pass saw it: a
  channel the player was just taken out of, one that was removed, or one it never was in;
- `sequence` is not after the last frame taken in the stream (a duplicate or a late frame; the comparison is in
  serial-number arithmetic, so the counter may wrap), or is more than 100 ahead of it;
- `timestamp` is before the last frame taken in the stream, advances by less than 960 for each step of `sequence`
  (frames may not overlap), or advances by more than that plus 96000 (2 seconds);
- the connection sends faster than real time: one frame per 20 ms, with room for 10 frames at once after a pause in
  delivery.

### ServerVoice (0x81), Server → Client

```
[u8  type]          // 0x81
[u32 player_id]     // the speaker
[u32 player_token]  // the generation of the speaker's game connection, as in ServerHello and the player packets
[u16 sequence]
[u32 timestamp]
[u8  flags]
[u32 channel]       // 0: the speaker is heard nearby; otherwise the channel the listener hears it in
[f32 distance]      // how far the speaker carries nearby now, in world units: finite, 1..300
[u8  opus[1..320]]
```

The server writes `player_id` and `player_token` itself from the speaker's game connection; the speaker has no field
for them. `sequence`, `timestamp`, `flags` and the Opus packet are the speaker's,
unchanged. `channel` is the listener's: the same frame reaches a member with the channel's id and a player in range
with 0. `distance` is the speaker's [distance](#who-may-speak-and-who-hears) at the routing pass that sent the frame;
a client drops a frame whose `distance` is out of its range.

A client plays a frame of `channel` 0 at the speaker's position, and only for a player it currently shows under that
`player_id` and `player_token`; it drops any other. A channel's member may be anywhere, so a client plays a frame of a
channel without a position, the same in both ears, under the identity the server gives it.

The game connection does not deliver a frame twice, but it may lose frames and deliver them out of order. A client
orders the frames of one speaker by `sequence`, conceals a missing frame with the Opus decoder and keeps its jitter buffer
bounded: a frame that arrives too late is dropped rather than played late. Within a stream the server relays no gap
wider than 100 frames or 2 seconds; across streams the counters are unrelated, so a client treats a wider gap as a new
stream and conceals nothing across it.

The server relays voice off its game loop and never waits for it: frames that wait for the relay have a queue of their
own, with a share per connection, and the copies are sent without waiting. Under overload the server loses voice
frames, not game packets: a frame past the relay's queue is dropped, and so is a copy the network does not take or
that would leave the game packets less than half of the server's send buffer. For 0.1 s after the server's socket
refused any datagram, no copy is sent. A listener's audio skips instead of running late.

The server picks a speaker's listeners when its transmission starts. Until it has, the first frames of the transmission
wait at the server, up to 0.32 s of them: the oldest is dropped past that, and so is a frame that waited longer.
Then they are relayed in order, and the frames after them as they come. A transmission that follows a pause of 0.3 s or
more starts anew in this sense.

## Who may speak and who hears

The server decides both from the game state it holds, when a player starts transmitting and then ten times a second
while it transmits:

- A player **may transmit** while it is alive in the world, on foot or in a vehicle, and the game mode has not muted it
  (`may_transmit`). A dead player, a player that has not spawned yet and a spectating player transmit nothing: their
  frames are dropped.
- A player **hears** a speaker when both are in the same virtual world and interior and the distance between them is at
  most the speaker's distance. A listener that hears a speaker keeps hearing it up to 1.1 × that distance, so a player
  standing on the boundary does not cut in and out. A dead player still hears from where its body lies; a player that
  has not spawned and a spectating player hear nothing.
- A speaker's **distance** is the server's `[voice] distance` unless a resource set one for the player
  (`dlmp.set_voice_distance`, 1..300): a whisper, a shout, a megaphone. It belongs to the game connection: it lasts
  through death and respawn, ends with the connection and is not given to a new connection with the same `player_id`.
  It returns to the server's value when the resource that set it last stops. A change takes effect at the next routing
  pass. How far the listener hears plays no part.
- A speaker never receives its own frames.

A resource may also put players into **channels**. A frame into a channel:

- reaches every other member, at any distance, in any world and interior and in any life state: a dead member, one that has not spawned yet and a spectating one hear their channels;
- is taken from a living member in the world. A channel created with `anyone_speaks` also takes the frames of a dead,
  not yet spawned or spectating member. A player the game mode muted transmits into no channel;
- also reaches the players in range of the speaker, as above, when the channel was created with `nearby` and the
  speaker may talk nearby. They hear it with `channel` 0; a member in range gets one copy, with the channel's id.

A change of membership, the removal of a channel and the end of a game connection take effect at the next routing
pass. A membership belongs to a game connection: a new connection that gets the same `player_id` is in no channel.

A player **is speaking** from the first of its frames the server accepts until 0.3 seconds pass without one, whether or
not anyone hears them. Resources read it with `Player:is_speaking()` and follow it with the `player_voice(player,
speaking)` event. Frames the server drops, such as those of a muted or dead player, do not count.

Positions are the ones the server already holds from the game protocol. Voice carries no position; a client places a
voice at the position it shows the speaker at.

## Occlusion

A client muffles a voice nearby while the speaker is hidden from the listener, at the strength `VoicePolicy` gives:
the voice loses its high frequencies and some of its level. Hearing is still the server's decision alone; occlusion
is how a client plays what it receives, so a client that ignores it hears every voice in range unmuffled.

- A speaker is hidden while a building or an object stands between the listener's camera and the speaker's head. A
  client looks again about ten times a second while the speaker's frames arrive, and changes its verdict only when two
  looks in a row agree, so a speaker on the edge of a corner does not flicker between the two.
- A speaker who sits in a closed car is muffled for anyone outside that car: a car or monster truck with doors and a
  roof. Bikes, quad bikes, boats, aircraft, cars without doors and convertibles shown without a roof leave a voice open.
- A voice glides between open and muffled over a fifth of a second, without a click. A voice that starts behind a wall
  starts muffled: a client looks as soon as a speaker's first frames arrive, also after a pause in them, and when they
  would start to play before it has looked, such as a burst after a network stall or a transmission of a single frame,
  it holds the first frame back until it has. The wait delays only the start of a transmission, by 80 ms at most; a
  client that stalls longer starts the voice open, and the voice then glides.
- Frames of a channel are never muffled.

## Player settings in the DarqlineMP client

None of these reach the server or a resource:

- **Push-to-talk** is a core key ([ADR 0037](../adr/0037-key-binding-layers.md)), `B` by default, for the players
  nearby. A second core key, `CapsLock` by default, talks into the player's chosen channel; it does nothing without a
  channel. A press picks its target once, when it begins and the previous transmission has ended; the channel key wins
  when both go down together. Pressing the other key while one is held does not move the transmission. Releasing the
  key that started it ends it, even while the other key is held; the other key then starts a transmission of its own.
  A transmission whose channel is taken away stops until the channel key is released. No captured audio reaches an
  audience the player did not choose. The microphone is open only while a key is held, voice chat is on and
  `may_transmit` is set.
- **The channel to talk into** is the first of the player's channels until the player chooses another, with a core key
  (`O` by default) that steps to the next channel or with the "Talk into channel" row of the Audio tab. A channel the
  player leaves is replaced by the first one left.
- **The transmit indicator** is a microphone that shows while frames are sent, and a struck-through one when a key
  is held but the game mode has muted the player. Next to it stands the name of the channel the frames go into; for a
  moment after the player chooses a channel, a dim microphone shows that channel's name. The server chooses only where it stands
  ([UiTheme](ui.md#uitheme-0x61)). Nothing hides it: not a theme, a resource view, the pause menu or the player's
  "hide the interface" key. A resource view's page receives the same state from the client (`darqlinemp.onVoice`) and
  may show it in its own design next to the client's indicator.
- **A speaker mark** stands on the nametag of a player whose voice is being played. It follows the audio, not the
  network: a player the listener muted, a player the game mode muted and a player out of hearing have no mark.
- The Audio tab of the pause menu has a switch for voice chat, the volume of other players' voices nearby, the volume
  of channels, the channel effects, the channel to talk into, the device voices play on and the microphone to use (the
  system's defaults unless chosen; an absent device is replaced by the default until it returns), noise suppression,
  the microphone's volume, and a volume for each player shown nearby and each player heard in a channel during the
  connection.
  - The channel effects, on by default, play each channel with its [`sound`](#voicechannels-0xaa). Turned off, every
    channel plays as `normal` from the next voice frame on.
  - Noise suppression, on by default, removes steady background sound such as a fan or keystrokes from the
    microphone and brings speech to an even loudness, so quiet and loud microphones sound alike. It runs on the
    speaker's client before the codec and adds 20 ms to the voice's delay; listeners and the server receive only the
    result.
  - The microphone volume is applied before the codec, up to four times, with a limiter that turns loud sounds down
    instead of letting them clip.
  - The microphone test plays the player's own microphone back through the codec, with a level meter, while its row
    is on the screen. It sends no frames. The push-to-talk keys do nothing while the pause menu is open, as every
    other key binding.
  - A player's volume lasts until that player leaves the server and is not saved; at 0 that player is muted, nearby
    and in channels. A player with a volume set keeps its row until that player leaves the server.
- Turning voice chat off keeps the frames coming; the client then neither captures nor plays.
- A voice nearby fades linearly with the distance between the two players' bodies, as the server measures it, to
  silence at the frame's `distance`, is panned by where the speaker stands relative to the camera and is muffled
  behind an obstacle or in a closed car while the server has [occlusion](#occlusion) on; a channel plays at the channel
  volume in both ears. The player's volume for the speaker applies to both. Voices are silent while the
  game window is in the background.

## Limits

| Limit | Value |
|---|---|
| Voice frames from one connection | 50 per second, 10 at once |
| Voice frames from one connection waiting for the relay | 16 |
| Voice frames waiting for the relay, all connections | 1024 |
| Gap inside a stream | 100 frames, 2 seconds |
| Opus packet | 320 bytes |
| Members of one channel | 128 |
| Channels of one player | 8 |
| Channel name | 1..32 bytes |
| A speaker's distance | 1..300 world units |
| Occlusion strength | 0 (off), 1..100 percent |

The server logs and reports only counts: frames, bytes and dropped frames
([performance report](../server/README.md#performance-report)). It never logs a frame's payload.
