# Resources ship models as glTF files the server compiles and numbers, and clients load them on demand

Status: Accepted (2026-11-30); revised 2026-12-29: a client tries a failed load again. Vehicle and ped models add their
own rules in [ADR 0079](0079-resource-vehicles.md) and [ADR 0080](0080-resource-peds.md).

## Context

A resource can place only the game's own object models. Maps, activities and props need models of their own: a ramp
that fits a track, a sign with a server's name, a building that the game does not have. The client can build a model at
runtime from a triangle mesh and a collision mesh and unload it again, without changing the game's files. What is left
to decide is the file format a resource author works with, who names the model in the game's model space, how the
files reach the client, what a model may cost, and what a model means for server authority.

The game's own model formats (DFF and TXD) are not an option: there are no free authoring tools that target them for
this game, and most DFF files in circulation are the game's own assets, which the platform does not distribute.

Further facts shaped the design:

- **Scale.** A map pack or a server with its own props needs hundreds or thousands of models. The game keeps 20 000
  model numbers; 4820 of them above 1000 have no model of the game and no model data, the same on every client of the
  supported build. Loading every announced model on every client costs memory and load time for models the player
  never sees, and a manifest of thousands of files sent as session packets would not fit a connection's reliable queue
  at join.
- **Images.** The game draws its own textures block-compressed (BC formats) with a full mip chain. An image drawn with
  one mip level at 4 bytes a pixel shimmers at a distance and fills memory: 256 MiB hold eight models with two
  2048 × 2048 images each. Building mips and compressing takes far more time than a client can spend while a model
  loads mid-game, and the result is the same for every client.
- **Iteration.** An author who edits a model wants to see it in the game without losing the scene they are building:
  a restart of the resource removes every object of its models and gives the models other numbers.
- **Detail at a distance.** A scene of 500 objects of a 65 000-triangle model took a frame more than twice as long as
  the empty scene on a development machine; coarser levels of the same model brought it back to within a tenth of a
  millisecond. The engine switches a mesh to a coarser level as it gets smaller on screen, and a mesh the client builds
  can carry such levels. The classic game's separate low-detail models do not exist in this version of the game.

## Decision

### Files

- **A model is a glTF 2.0 binary file (`.glb`):** geometry, texture coordinates and materials in one file, exported from
  Blender and most other tools without plugins. An object model may come with a `.col` file in the COL3 format, which
  describes collision as spheres, boxes and a triangle mesh. Without one, the collision is the glb's mesh named
  `collision`, and without that, the visible geometry itself.
- **Declaration.** A resource lists its models in `resource.toml`: a name, the glb file, the optional col file, and a
  game model the new model takes its behavior from (for an object, mass and other physical properties).
- **Compiled on the server.** The server parses every model's files when the resource starts, and a file that breaks a
  limit refuses the start, so a broken model fails once on the server rather than on every client. It compiles each
  model into one model file of a flat binary format: triangles, materials, image references and collision in game axes.
  Model files are client files of the resource ([ADR 0049](0049-resource-client-files-and-views.md)). The client never
  parses glTF or COL3, and it checks the model file again as hostile input: the file comes from the network.
- **Look.** Materials follow glTF's metallic-roughness model as far as the game's own materials can draw it: base
  color, metallic and roughness factors and their image, normal map, emission, and the opaque, mask and blend alpha
  modes. Occlusion images, texture transforms, texture coordinate sets other than the first, and other extensions are
  not drawn; emission is lit by the base color, masked and translucent materials draw both sides, and a translucent
  material that does not emit draws by its metallic and roughness factors without their image. The model file carries
  each vertex's normal and tangent: the glb's own, turned with their node; a vertex without a normal takes the normal of
  the faces around it, and a primitive without tangents takes MikkTSpace's, as Blender and the usual bakers compute
  them, so a normal map baked against them lights the model as it did there. The one exception is MikkTSpace's split of
  the triangles around a vertex whose tangents or bitangents point opposite ways: where more than 64 triangles around a
  vertex would share its tangent, the server skips that split, since its time grows with the square of the triangles,
  and such triangles there share one tangent. Model files carry the names of their materials.

### Images

- **The server compiles every image.** When a resource starts, the server decodes each image of a model, a retextured
  game model ([ADR 0082](0082-retexturing-game-models.md)) or an entity texture ([ADR 0087](0087-entity-textures.md))
  (PNG or JPEG), builds every mip level down to 1 × 1 and compresses each level: color images as BC7 in sRGB, data
  images (metallic, roughness and specular level) as BC7 in linear, normal maps as BC5. The server remakes the
  metallic-roughness image into the channel layout clients draw. A color image with no transparent pixel is compressed
  as opaque, and so is every image of a vehicle model but the image of a decal, which keeps its alpha
  ([ADR 0079](0079-resource-vehicles.md)). Color mips are averaged in linear light and weighted by alpha, so the color
  of a transparent pixel does not bleed into its neighbors; normal mips are renormalized. A side that is not a multiple
  of 4 is resampled up to the next one; texture coordinates do not change.
- **One image file per image.** Each compiled image is a client file of the resource of its own, in a flat binary
  format: the format, the color space, the size and every level. A model file names its images by the SHA-256 of their
  image files, which the client finds in the same start's manifest. Two uses of the same pixels are one file.
- **Shared by content.** A client loads an image file once, by its SHA-256, for every model of every kind, paintjob,
  retextured game model and entity texture that names it, whichever running resource it belongs to, and frees it with
  the last of them. An author declares nothing. An image file named with two uses that no compiled file can satisfy is
  refused for the model that named it second.
- **A cache on the server.** Compressing a 2048 × 2048 image takes 0.3 to 0.4 s on 16 cores and seconds on a small
  server, so the server keeps every compiled image in `cache/images/` next to `resources/`, by the hash of its decoded
  pixels and its kind, and a later start or a reload reuses it. Deleting the folder costs only time.

### Numbers and loading

- **Numbers.** The server gives each model, of every kind, a number among the 3739 free numbers listed in
  [Resource models](../protocol/resources.md#resourcemodels-0xb4); the free numbers 18919..19999 stay with clients for
  scaled copies of the game's models, and numbers below 1000 are left alone, since the game takes some of them while it
  runs. A client checks every announced number against the list. The server sends the registry of models (number,
  base model, model file), in parts of 128, after the resource's manifest and before any entity of that number. Lua
  code and map documents name a resource model by its name; the number is valid only for the current start of the
  resource and the current session. `dlmp.get_model_name(number)` gives the model and resource that hold a number.
- **The manifest goes over HTTP, its hash over the session.** `ResourceFiles` carries the number of files and the size
  and SHA-256 of the manifest; the client fetches the manifest from `GET /<resource>/manifest` like a client file and
  uses it only when its size and hash match and its entries keep the limits. The session still authenticates every
  byte the client uses, and one packet announces a resource whatever its size.
- **Models load on demand.** A client loads a model when an entity of it is shown to it or the Studio's library shows
  its card, and unloads it when neither has asked for it for 30 seconds. The images the client holds for loaded models
  of every kind, retextures and entity textures stay within 256 MiB of image data together, an image file counted once:
  a model past that waits while models nothing uses go, longest unused first, and its entities wait with it.

### Budgets

- **Per model, of every kind:** a glb of up to 32 MiB, with up to 65535 vertices and 65535 triangles (a model file
  numbers them in 16 bits), up to 64 materials and up to 32 images, each image up to 2048 pixels on a side and the
  images together up to 32 MiB of image data. A model file is a client file of up to 4 MiB, an image file up to 8 MiB,
  which a 2048 × 2048 image with all its mips fits. The extents and the collision of each kind are its own: an object
  model stays within 256 m of its origin on every axis, and its col file is up to 1 MiB with up to 65535 collision
  triangles within the same extents.
- **Per resource:** up to 1024 models and up to 4096 client files of 256 MiB together.
- **Per server:** up to 3739 resource models at once, and up to 64 running resources with client files, with up to
  16 384 files and 1 GiB together, as many manifests as a client holds. A start past any of these limits is refused.

### Lifetime and reload

- **A model lives as long as the start of its resource.** When the resource stops, the server removes every object of
  its models, whichever resource made it, and then the models; the client unloads them and frees their numbers.
  Objects of a resource model keep their size: the game cannot scale them. A new session, on this server or another,
  starts with no resource models.
- **A running start's models are reloaded in place.** A reload reads `resource.toml` and the files of the resource's
  models again and compiles them as a start does. A model whose model file now differs takes the place of the running
  one under the same number, with the same name, base and kind. Nothing else of the resource changes: its scripts,
  client files, textures, clothing items, images and animations wait for a restart. The server console
  (`resource reload_models <name>`), the developer tools and any resource through `dlmp.reload_models` can reload; the
  map editor offers it in the Studio's library. The files are read and compiled off the server's loop, so the answer
  comes later.
- **What a reload refuses.** A reload fails, and the running models stay, when a model is added or removed, when a
  model's base, `replaces` or `players` changes, when a model that could break no longer can or one that could not now
  can ([ADR 0083](0083-breakable-timed-animated-resource-models.md)), when a vehicle model's paintjobs or frames change,
  or when a file breaks a limit. Those take a restart.
- **A reload keeps the start.** It keeps the start and its generation and announces a new manifest of the same
  generation. Every file keeps its index: a model's file takes the new bytes in its place, and a new image takes the
  place of an image only models named before, or goes at the end. A client keeps using the start's files until every
  file of the new manifest has arrived, then takes them all at once; a model whose file changed loads again under its
  number, and what stands as it is made again where it stands: placed objects, vehicles and the players and actors
  wearing it. A vehicle the local player drives changes once they leave it. Objects of a reloaded model reach as far as
  the new model does for hit checks, and entity textures follow their material by name. A reload whose files do not
  arrive leaves the client with the files before it; anything that failed its hash while the files changed loads again
  once the new files are in.

### Levels of detail

- **Authors make the levels.** A glb may contain meshes named `lod1`, `lod2` and `lod3`, each a coarser version of what
  the model draws when intact, in the model's own materials and space; a name may go on after a dot or an underscore
  (`lod1.001`). Levels come in order: `lod2` needs `lod1`, and `lod3` needs `lod2`. A level has fewer triangles than
  the level before it and keeps the model's limits. In an object model the levels replace the still mesh only: its
  broken look, moving parts and pieces draw at full detail. Collision does not change. A ped model's levels are skinned
  to the same joints as the full mesh; a vehicle model's levels stand under the frames they belong to
  ([ADR 0079](0079-resource-vehicles.md)).
- **Distances.** A model may declare `lod_distances` in its `[models.<name>]` table, one distance in meters for each
  level, increasing, each from 1 to 750: level `n` draws from its distance on. Without them the server sets level `n`
  to `10 × r × 2^(n-1)` meters, where `r` is the radius of the sphere around the bounding box of the model's intact
  look. A distance holds at the game's normal view on foot whatever the player's draw distance setting and whatever
  the shape of the player's window; a narrower view, as when aiming, keeps a finer level farther out. The coarsest level
  draws up to the model's draw distance ([ADR 0085](0085-model-draw-distance.md)).

### Authority

- **A resource model is presentation and local collision on each client.** The server does not use it as geometry for
  hit checks, line of sight or movement. It reads only the model's reach, how far its geometry extends from an
  object's origin, which bounds the hits the server accepts on an object of the model. Images and levels of
  detail change only how a model looks. A client that could not load an object model does not create its objects: it
  does not draw them and does not collide with them. A client refuses a model whose model file or image file it cannot
  build or that breaks a rule.
- **A failed load is not final.** A full disk or a file another program holds passes, and a player should not have to
  rejoin for it. A client tries a model that failed to load again, at growing intervals, while an entity of it is shown;
  only a model or image file that breaks a rule waits for a reload. Until a try succeeds, a vehicle or a ped keeps
  showing its base, so a try that fails again changes nothing on the screen.

## Consequences

- Authors work in common tools, and a model works on every client the same way, with no step that depends on the game
  build: the client builds the engine mesh from the file when it loads the model.
- A model draws with the game's own material bases, so it lights, reflects and fogs like the game's objects, and its
  images have mips: far images do not shimmer. Ten models on one atlas take one atlas of video memory.
- A server can run thousands of models, and a player pays for the ones near them. An entity of a model that is not
  loaded yet appears a moment later than the others: a model loads in a few milliseconds a frame, one at a time. A
  scene whose shown models need more than 256 MiB of images shows some of them only when others go.
- Downloads are larger than the authors' PNG files: a 2048 × 2048 image is about 5.3 MiB. The client's cache keeps
  files by hash, so a rejoin does not download them again. The first start of a resource with many large images takes
  seconds longer; later starts read the server's cache. A JPEG's compression artifacts are compressed again.
- Model numbers lie inside the game's range, so a number alone does not say whether a model is the game's: resources
  ask `dlmp.get_model_name`. The number of a model can differ between two starts of a resource, so nothing outside the
  session may store it. A late joiner receives the registry of every running resource with its manifests.
- An author edits a model and sees it on every client in a few seconds, with the scene, the vehicles and the players
  where they were. Each reload adds the bytes of its new images to the start's files until a restart, and a reload that
  would pass the limits of a resource's client files is refused.
- Converted SA Classic models fit the budgets: a skin with 21 textures in 23 materials, a police car with about 40
  materials. A model of more than 65535 triangles must be reduced before import.
- Fields of detailed props, crowds of resource peds and traffic of resource vehicles cost what their visible detail
  needs. MTA's `setLowLODElement` pairs two elements on the client; here the levels belong to the model, so every
  object of it gets them ([migration](../migration/mta.md)).
- MTA replaces a model on each client from a client script (`engineReplaceModel`), so a script reloads it by loading the
  files again. Here the server compiles the files and tells every client ([migration](../migration/features.md)).

## Alternatives considered

- **The game's model formats.** See Context. Rejected.
- **Numbers past 20 000.** More numbers, at the cost of moving the game's model arrays and patching every place that
  bounds a model number; not needed for 3739 models. Rejected.
- **The manifest in more session packets, as the queue drains.** It keeps HTTP out of the trust chain, but needs a
  per-connection send state for every resource and still costs hundreds of packets per join. The hash in the session
  gives the same guarantee with one packet. Rejected.
- **Loading every model with a larger budget.** Memory and join time would grow with every model a server ships rather
  than with what a player sees. Rejected.
- **Mips built on the client from PNG images.** Downloads stay small, but every client spends the compression time and
  still holds 4 bytes a pixel, or builds uncompressed mips at load time. Rejected.
- **BC1 for opaque color.** Half the size of BC7, with visible color banding in gradients and blocks in detailed
  images. Rejected.
- **Images inside the model file, or image sets the author declares.** A shared image would be sent and held once per
  model, and every format change would be a new model format; sharing by content gives the saving of declared sets
  without a new kind of resource entry, across resources and between models, paintjobs and textures. Rejected.
- **A restart that keeps the scene, or a new generation for a reload.** Every resource that keeps a model number, the
  map editor among them, would need to learn the new one, or every part of the client that knows a start by its
  generation would move to the new one and an open view would lose its files. Rejected.
- **Reloading changes beyond the files.** A model's base or what it replaces touches what the server already decided
  for the entities standing; such changes are rare while a model is being made. Rejected.
- **Levels simplified by the server.** It needs a mesh simplification library the server does not have, and a
  simplified mesh looks worse than one an author made in a few clicks and checked before shipping. Rejected.
