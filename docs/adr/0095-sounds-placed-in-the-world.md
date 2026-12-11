# Sounds placed in the world are elements, and a game sound can follow an entity

Status: Accepted (2026-12-04)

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
  owner's stop, with the entity it is on, or with the only player who hears it. It plays an audio stream from a URL at a
  volume and is heard up to a distance of at most 500 m. It stands at a point of a world scope or at an offset from a
  player, vehicle, object or actor, and then takes that entity's scope. A sound never changes; a resource destroys it
  and creates another.
- **The server decides who hears a sound.** A player hears the 4 nearest sounds of its scope within their distance, and a
  sound on an entity only while that entity is streamed to it, through the
  [`SoundState`](../protocol/player.md#soundstate-0xc0) packet. A sound that leaves a player's earshot stops on its
  client and starts again from where its host is when it comes back. The server holds 1024 sounds, 4 on one entity.
- **The client places the sound** on its copy of the entity every frame and only plays it. The command stream of
  `player:play_audio_stream` keeps its own slot beside the 4.
- **The player's consent covers placed sounds** the same way as the command stream: the client asks about each host
  once a session, at most three hosts a session, and plays nothing from a host the player has not allowed.
- **`player:play_sound` takes an entity in place of a point.** Only the world sounds of the catalog can follow an entity;
  the game carries such a sound with the entity, and the client plays nothing when the entity is not streamed to it.
  Interface sounds and music tracks are refused.

## Consequences

- MTA scripts that attach `playSound3D` to an element map to `dlmp.create_sound` with `attach_to`
  ([From MTA](../migration/mta.md)). A sound that only some players hear needs one sound per player.
- A created sound is not always heard: the player may have turned streams off or not allowed the host. The server is not
  told.
- A sound on an entity that a client has not yet created is silent there until the entity appears.
- Pause, seek and a change of volume have no counterpart yet.
