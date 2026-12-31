# Resources ship character animations and replace the game's on one player or actor

Status: Accepted (2026-12-04); revised 2026-12-29: a client tries a block whose file was not there again

## Context

Gamemodes play the game's animations by block and name with `apply_animation`. They also need movement the game does
not have: a dance of their own, a gesture for a role, a seated pose for a prop, a walk or an idle that marks a character.
MTA covers this with `engineLoadIFP`, which loads a block of clips on each client, and `engineReplaceAnimation`, which
makes one ped play a loaded clip wherever the game would play one of its own.

The game keeps its animations in IFP files of version ANP3: each block holds clips, each clip a sequence of key frames
per bone, and each sequence names its bone by the number the game gives the bones of every ped. The client can add a
block of that format beside the game's blocks, play its clips by name through the path `apply_animation` already uses
and remove it again. Because sequences name bones by number, a clip plays on every ped: the game's skins, the player
character and the ped models of resources ([ADR 0080](0080-resource-peds.md)) alike.

The game decides by itself when a ped walks, runs, idles, punches or reloads, and picks the clip from the ped's
animation group. The client can make one ped play another clip in place of one of these without changing what the
game decides, and give the game's clip back later on the same ped.

The client's tables of animation blocks and clips have a fixed size shared with the game's own blocks, and the game
does not shrink them. A client reuses the room of a removed block for a later one of the same size or smaller.

## Decision

- **Files.** A resource declares animation blocks in `resource.toml` as `[animations.<name>]` with an IFP file of
  version ANP3 whose key frames are compressed, as the game's own files are. The server checks each file when the
  resource starts and refuses the start when one breaks a rule: clip names unique within the block (letter case
  ignored) and of 1..23 printable ASCII characters without spaces, as animation names are; every sequence on a bone of
  the game's ped skeleton, each bone once per clip; sizes and counts within the limits below. Each block becomes a client file of the resource. The block name inside
  the file is ignored; the declared name is the one Lua uses.
- **Naming.** In `apply_animation`, `lib = "<resource>.<block>"` names a block of a running resource; a name without a
  dot is a block of the game, as before. `name` is the clip.
- **Playing.** `player:apply_animation` and `actor:apply_animation` play a clip of a resource exactly as they play a game
  clip: the same options, interruption rules, progress, speed and late-join replay.
- **Replacing.** `player:replace_animation(lib, name, with)` and `actor:replace_animation(lib, name, with)` make that
  one ped play the clip `with` (`"<resource>.<block>/<clip>"`) wherever the game plays its clip `lib`/`name` for it:
  idle, walk, run, fight and weapon clips the game picks from the ped's animation group. `restore_animation(lib, name)`
  gives the game's clip back, `restore_animation()` all of them, and `:replaced_animations()` lists them. A clip the
  game plays by name, such as one `apply_animation` started, is not replaced. A replacing clip moves the bones it has
  sequences for; for a game clip that moves part of the body, such as firing a weapon, it should animate only those
  bones. A ped holds up to 24 replacements, so that its whole set travels in one packet.
- **Owner and lifetime.** Any running resource may replace a clip of any player or actor, and the last call wins. A
  replacement lasts until it is restored, the ped is destroyed or the resource that ships the clip stops; a skin change
  keeps it.
- **Limits.** A running server holds up to 16 animation blocks and 512 clips across its resources; a block holds up to
  256 clips, a clip one sequence for each of the skeleton's 32 bones at most, a sequence up to 32 767 key frames, and a
  file is at most 4 MiB.
- **Clients.** A client loads every animation block of a running resource once the resource's files have arrived and
  unloads it when the resource stops. Until a block is loaded, its clips play nothing on that client and replacements
  that use it show the game's clip. A client whose copy of the file is missing or cannot be read tries again at growing
  intervals, and an animation of the block that is still playing starts once the block loads. A client that refuses the
  file, or has no room left for the block, stays without it until a reload of the resource's models.
  Late joiners and players a ped streams in to receive the ped's replacements with its other state.
- **Resource stop.** The server stops every animation of the resource's blocks on players and actors and removes the
  replacements that use them; each client gives the game's clips back and unloads the block once no ped plays its clips.
- **Authority.** The server decides which clip a player or actor plays and which clips are replaced. A clip is
  presentation, as a game clip is: its root motion moves a ped only where `apply_animation`'s lock options already let a
  game clip move it.

## Alternatives

- **glTF animations.** Authors of SA mods have tools that write IFP files, and the client loads them with the game's
  own reader. A glTF importer can convert to the same block later without changing this contract.
- **A bare block name for the calling resource.** The game registers some block names only while it runs, so the server
  could not tell every collision at start. A dot never appears in a game block name.
- **Replacing a clip for every ped.** One player's walk or one guard's idle is the case gamemodes ask for; a resource
  that wants a clip on every character can replace it on each.
- **Loading a block when a ped first plays it.** Blocks are small, and loading at the resource's start lets every clip
  start on the frame the server asks for it.

## Consequences

- Dances, gestures, poses, walks and idles of a gamemode's own play on every player, actor and resource skin, seen alike
  by every player.
- A replacing clip is drawn on the bones it animates; one made for a full body overrides a partial game clip on every
  bone.
- Restarting resources reuses the clients' room for blocks of the same size; a server that keeps growing its blocks
  across restarts can fill a client's tables until it reconnects, and the client then plays nothing for the new block.
- MTA loads IFP files and replaces clips per client from client scripts; here the server ships the files and sets
  replacements, so every player sees the same animation.
