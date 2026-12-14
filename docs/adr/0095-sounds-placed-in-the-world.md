# Sounds placed in the world are elements, and a game sound can follow an entity

Status: Accepted (2026-12-04); revised 2026-12-13: a sound plays a URL or an audio file of its resource, and a file
needs no consent.

## Context

Gamemodes coming from MTA attach sounds to elements: a radio playing from a car, a boombox carried by a player, music
coming from a building. Everyone near the source hears it, and the sound moves with the source. The platform had only
per-player commands: `player:play_sound` plays one of the game's sounds at a point or in the interface, and
`player:play_audio_stream` plays one stream per player at a point or everywhere. A command is stored nowhere, so the
server cannot remove the sound when its entity or its resource goes, and a resource would have to send the command to
every player who comes near and stop it for every player who leaves.

An audio stream costs its client a connection to the stream's host, a decoder and a thread, and that connection shows
the host the player's IP address. A client therefore cannot play an unbounded number of them, and the player still
decides which hosts may be contacted.

The game's own world sounds can be tied to a ped, vehicle or object: the game then moves the sound with the entity every
frame and stops it when the entity is deleted.

## Decision

- **A sound is a new element family**, created with `dlmp.create_sound` and removed with `dlmp.destroy_sound`, by its
  owner's stop, with the entity it is on, or with the only player who hears it. It plays an audio stream at a volume
  and is heard up to a distance of at most 500 m. The stream comes from a URL or from an audio file among the client
  files of the resource that creates the sound ([ADR 0049](0049-resource-client-files-and-views.md)); a resource names
  no file of another. The same two sources serve `player:play_audio_stream`. It stands at a point of a world scope or at an offset from a
  player, vehicle, object or actor, and then takes that entity's scope. A sound never changes; a resource destroys it
  and creates another.
- **The server decides who hears a sound.** A player hears the 4 nearest sounds of its scope within their distance, and a
  sound on an entity only while that entity is streamed to it, through the
  [`SoundState`](../protocol/player.md#soundstate-0xc0) packet. A sound that leaves a player's earshot stops on its
  client and starts again from where its host is when it comes back. The server holds 1024 sounds, 4 on one entity.
- **The client places the sound** on its copy of the entity every frame and only plays it. The command stream of
  `player:play_audio_stream` keeps its own slot beside the 4.
- **The player's consent covers placed sounds** the same way as the command stream: the client asks about each host
  of a URL once a session, at most three hosts a session, and plays nothing from a host the player has not allowed. A
  file needs no consent: it comes from the server the player is connected to, which already knows the player's address,
  and no third party learns of it. The setting that turns streams off silences files too.
- **`player:play_sound` takes an entity in place of a point.** Only the world sounds of the catalog can follow an entity;
  the game carries such a sound with the entity, and the client plays nothing when the entity is not streamed to it.
  Interface sounds and music tracks are refused.

## Consequences

- MTA scripts that attach `playSound3D` to an element map to `dlmp.create_sound` with `attach_to`
  ([From MTA](../migration/mta.md)). A sound that only some players hear needs one sound per player.
- A created sound is not always heard: the player may have turned streams off or not allowed the host, or the
  resource's files may still be downloading. The server is not told.
- A gamemode that ships its music as files plays it to every player at once, with no question first, but every player
  downloads it on connect, within the limits of client files.
- A sound on an entity that a client has not yet created is silent there until the entity appears.
- Pause, seek and a change of volume have no counterpart yet.
