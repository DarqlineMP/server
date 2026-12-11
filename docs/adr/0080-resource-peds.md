# Resources ship ped models as skinned glTF meshes on a game skin base

Status: Accepted (2026-12-02); revised 2026-12-07: weapon sockets. What ped models share with every resource model
is in [ADR 0074](0074-resource-models.md).

## Context

Servers want skins of their own: a uniform for a faction, a character for a story mode, a mascot. A ped is a mesh
bound to a skeleton. The game animates that skeleton: walking, aiming, falling and every other move turn the same named
bones on every ped, and the body parts a shot can hit follow those bones. Everything else about a ped comes from its
game model: the voice, the walking style, the gender and the ped's stats.

The client can build the game's own ped asset at runtime from a skinned mesh whose bones carry the game's bone names,
give it a model number of its own, and unload it again, without changing the game's files. The game animates such a
mesh like its own peds, finds the hit body parts on it, and takes the bone positions from the mesh, so a taller or
shorter body works. What is left to decide is the file a resource author works with, what a ped model takes from the
game, and what it means for server authority.

## Decision

- **Files.** A ped model is a glTF 2.0 binary file (`.glb`) with a skin. The skin's joints are named after the game's
  ped bones: `Root`, `Pelvis`, `Spine`, `Spine1`, `Neck`, `Head`, `Jaw`, `L_Brow`, `R_Brow`, `Bip01_L_Clavicle`,
  `L_UpperArm`, `L_ForeArm`, `L_Hand`, `L_Finger`, `L_Finger01`, `Bip01_R_Clavicle`, `R_UpperArm`, `R_ForeArm`,
  `R_Hand`, `R_Finger`, `R_Finger01`, `L_breast`, `R_breast`, `Belly`, `L_Thigh`, `L_Calf`, `L_Foot`, `L_Toe0`,
  `R_Thigh`, `R_Calf`, `R_Foot` and `R_Toe0`, with the game's parent of each; a name may use spaces for underscores.
  The game turns each bone in its own axes, so each joint keeps the axes of the game's bone, and the model is rigged
  on the game's ped skeleton as skins of the game have always been; the joint positions set the body's proportions. A
  vertex follows up to four joints. Materials draw as glTF's metallic-roughness model, as for object models, on the
  game's character materials, opaque and without emission: a material with `skin` in its name takes the game's skin
  shading, any other the clothing shading. A ped model has no collision file: a ped collides with the world as its
  base does.
- **Weapon sockets.** A node named `<model>_socket` right under the `R_Hand` joint, where `<model>` is the model of
  a weapon of the game (`micro_uzi_socket`, `colt45_socket`), seats that weapon in the hand: the ped holds it at the
  node's place and turn, as the game's own skins hold weapons on sockets of their skeletons. The author places the
  socket by eye in a modeling tool, and the glb stays the one file of the model. A weapon without a socket sits where
  the client fits the grip of the model's hand, as for the game's skins without one. Clothing items have no sockets.
- **Base skin.** Each ped model names a game skin as its base. The ped takes from its base everything but its look and
  proportions: voice, walking style, gender and the ped's stats. The base is a plain ped skin: not the player
  character (skin 0), whose clothes are built from parts, and not a story character or a dressed skin, whose look the
  game puts together from other models.
- **Declaration and compilation.** A resource lists its ped models in `resource.toml` with a name, the glb and the
  base. The server parses them when the resource starts, refuses a start that breaks a limit, misses a bone, names an
  unknown joint or gives a joint the wrong parent, and compiles each into a ped model file: joints, skinned vertices,
  triangles, materials and image references, in game axes, as [ADR 0074](0074-resource-models.md) describes.
- **Numbers.** Ped models take numbers from the same free pool as object and vehicle models
  ([ADR 0074](0074-resource-models.md)), and the registry announces each with its base before any player or
  actor wears it. Lua code names a ped model by its name and gives its number to `player:set_skin` or to an actor; the
  number is valid for the current start of the resource and the current session only. A ped model has no appearance
  variations: the variant of `set_skin` is ignored for it.
- **Authority.** The server owns which skin each player and actor wears and treats a ped model as its base for every
  rule that depends on the skin. The model changes the look and, on each client, where on the body a shot lands. The
  victim's client finds the body part a relayed shot hits on its own body and reports the damage
  ([combat](../protocol/combat.md)); the server checks that report as it checks any, and does not use the model's
  geometry for hits, line of sight or movement checks. Clients that loaded the model use the same file, so the shooter
  aims at the body the victim is hit on. A client that could not load the model shows the base instead, so the ped
  exists and plays the same for everyone; a victim whose own client shows the base is hit on the base's body, and the
  server does not reconcile that with what shooters saw.
- **Lifetime.** A ped model lives as long as the start of its resource. When the resource stops, every player and actor
  wearing one of its models changes to the model's base, whichever resource set the skin, and then the models go;
  clients unload them and free their numbers.
- **Budgets.** Those of every resource model ([ADR 0074](0074-resource-models.md)), with every point and joint within
  2 m of the model's origin on each axis.

## Consequences

- Authors rig skins in common tools on the bone names the game's ped modding has always used, and the game animates
  them like its own peds, weapons in hand and all. A skin whose hand differs much from the game's places its weapons
  exactly with sockets.
- A model's look and its base's character are separate choices: a skin can sound and walk like any plain game ped.
- A body much larger than its base still collides with the world as the base: its head can pass through low ceilings.
  Shots hit the body parts the model's skeleton puts them on.
- The player character's clothing and the game's appearance variations are not part of a ped model. A ped model draws
  coarser meshes at a distance when its author provides them, skinned to the same joints
  ([ADR 0074](0074-resource-models.md)).
- MTA allocates a ped model only on the client, with game defaults for the voice and the walking style; here the server
  numbers the model and the base gives those defaults. See [migration](../migration/features.md).
- The engine asset of a ped is built on the client when it loads the model, so the same model file works on every
  client without a build step that depends on the game.
