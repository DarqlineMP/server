# The player character wears clothing items by body slot, from the game's catalog and from resources

Status: Accepted (2026-12-03); implemented the same day, with the catalog of 327 game items

## Context

The player character (skin 0) is the only skin of the game built from parts. Its look is a set of clothing items, one
per body slot: a top, a haircut, trousers, shoes, nine tattoos, a necklace, a watch, glasses and a hat. The game ships a
catalog of these items, the same names its clothing shops have always sold, and builds the character from whichever
items it is told to wear. Until now the server never told it anything: a player on skin 0 appeared in underwear for
everyone, because the game's story is what normally dresses the character and multiplayer does not run it.

Each item is a mesh on the character's skeleton, optionally with one of several looks of that mesh: `tshirt` in white,
in black or with a print. The game names an item after its look (`tshirtwhite`), and the name almost always identifies
the mesh and the slot; a few looks, such as the bandana masks, serve two slots. A skeletal mesh on the game's ped
skeleton, of another game skin or built from a resource's file the way a ped model is ([ADR 0080](0080-resource-peds.md)),
follows the character's animation with its own materials when the client puts it on a body slot, so resources can add
items of their own.

Gamemodes need two things from this: a dressed character by default, and control over what each player and actor wears,
so they can build clothing shops, saved outfits, uniforms and rewards.

## Decision

- **Slots.** Seventeen body slots: `torso`, `hair`, `legs`, `shoes`, `tattoo_left_upper_arm`, `tattoo_left_lower_arm`,
  `tattoo_right_upper_arm`, `tattoo_right_lower_arm`, `tattoo_back`, `tattoo_left_chest`, `tattoo_right_chest`,
  `tattoo_stomach`, `tattoo_lower_back`, `necklace`, `watch`, `glasses` and `hat`. A slot holds one item or none.
- **Game items.** An item of the game is named by its look, as the game names it: `vest`, `tshirtwhite`, `jeansdenim`,
  `cowboyboot2`, `cowboy`. The server's catalog lists every item, its slot and its mesh, and is published with the
  server documentation. Each name in the catalog is unique: a look the game uses in two slots has a name per slot. The
  bare body is an item too: `player_torso`, `player_legs` and `foot`.
- **Default outfit.** A player or an actor wears `vest` (the white vest), `player_face` (the default haircut),
  `jeansdenim` and `sneakerbincblk`, and nothing in the other slots, until a resource changes it.
- **Resource items.** A resource declares clothing items in `resource.toml`, each with a name, a slot and a skinned
  glb rigged on the game's ped skeleton under the rules and limits of a ped model ([ADR 0080](0080-resource-peds.md)).
  Lua names a resource item `<resource>.<item>`, so it never collides with a game item or with another resource's
  item. An item in the `torso`, `hair`, `legs` or `shoes` slot replaces that part of the body, as the game's items do,
  and draws the skin it covers.
- **Lua.** `player:wear_clothes(item)` puts an item on in its slot, replacing what the slot held.
  `player:remove_clothes(slot)` gives the slot its default: the default outfit's item for `torso`, `hair`, `legs` and
  `shoes`, nothing for the others. `player:clothes()` returns the outfit as a table of slot to item. Actors have the
  same three methods. An unknown item or slot is an error.
- **Authority.** The server owns each outfit. Any running resource may change it, and the last change wins, as with a
  skin. Clients are told the item of each slot and build the look; a client checks every item against its own copy of
  the catalog and the announced resource items before using it, and shows the slot's default for one it cannot use.
- **Skin changes.** The outfit belongs to the player or the actor, not to the skin: it stays while another skin is worn
  and shows again when the skin is 0. Death, respawn and streaming keep it.
- **Resource lifetime.** A resource item exists while its resource runs. When the resource stops, every player and actor
  wearing one of its items gets the default of that item's slot, whichever resource put the item on, and clients unload
  the item.
- **What it changes.** Clothing changes only the look. Hit detection, collision and the server's rules work the same for
  every outfit.

## Alternatives

- **A texture, a model and a slot per call, as other platforms take them.** Two of the three are implied by the item's
  name in the game's own catalog, and passing them separately invites pairs the game never made. One name per item is
  shorter and cannot be wrong in that way.
- **Returning the game item a resource item covered when the resource stops.** It would keep a second item per slot on
  the server for a case that only arises when a resource stops mid-session. The slot's default is predictable and
  matches what `remove_clothes` does.
- **Resetting the outfit when the skin changes.** Gamemodes that switch players to a uniform skin for a round and back
  would have to store and restore every outfit themselves.
- **Clothing as a property of the skin.** Only skin 0 is built from parts; every other skin, including resource ped
  models, has one fixed mesh and its variations.

## Consequences

- A player on skin 0 is dressed for everyone from the moment it appears.
- Clothing shops, wardrobes and saved outfits are gamemode code on top of three calls; storing an outfit is storing a
  table of names.
- The body shape the game derives from fat and muscle is not part of an outfit; every skin-0 player has the default
  build.
- A client rebuilds a character whenever an item changes and whenever the character appears, which costs a few
  milliseconds at most.
