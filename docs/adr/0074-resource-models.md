# Resources ship object models as glTF meshes with optional COL3 collision, numbered by the server

Status: Accepted (2026-11-30; materials widened to the metallic-roughness model the same day; the model file kept
within the client file limit the same day); amended 2026-11-30 by
[ADR 0075](0075-resource-models-at-scale.md): numbers among the game's free ones, models loaded on demand

## Context

A resource can place only the game's own object models. Maps, activities and props need models of their own: a ramp
that fits a track, a sign with a server's name, a building that the game does not have. The client can build an object
model at runtime from a triangle mesh and a collision mesh and unload it again, without changing the game's files. What
is left to decide is the file format a resource author works with, who names the model in the game's model space, how
the files reach the client, what a model may cost, and what a model means for server authority.

The game's own model formats (DFF and TXD) are not an option: there are no free authoring tools that target them for
this game, and most DFF files in circulation are the game's own assets, which the platform does not distribute.

## Decision

- **Files.** A model is a glTF 2.0 binary file (`.glb`): geometry, texture coordinates and materials in one file,
  exported from Blender and most other tools without plugins. A model may come with a `.col` file in the COL3 format,
  which describes collision as spheres, boxes and a triangle mesh. Without one, the collision is the glb's mesh named
  `collision`, and without that, the visible geometry itself.
- **Declaration.** A resource lists its models in `resource.toml`: a name, the glb file, the optional col file, and a
  game object model the new model takes its behavior from (mass, surface flags).
- **Compiled on the server.** The server parses every model's files when the resource starts, and a file that breaks a
  limit refuses the start, so a broken model fails once on the server rather than on every client. It compiles each
  model into one model file of a flat binary format: triangles, materials, images and collision in game axes. Model
  files are client files of the resource ([ADR 0049](0049-resource-client-files-and-views.md)): hashed at start, served
  over HTTP, cached by hash and checked by the client against the manifest. The client never parses glTF or COL3, and it
  checks the limits of the model file again: the file comes from the network.
- **Numbers.** The server gives each model a number the game does not use
  ([ADR 0075](0075-resource-models-at-scale.md)) and sends the registry of models (number, base model, model file) to
  every client after the resource's manifest and before any object of that number. Lua code and map documents
  name a resource model by its name; the number is valid only for the current start of the resource and the current
  session.
- **Lifetime.** A model lives as long as the start of its resource. When the resource stops, the server removes every
  object of its models, whichever resource made it, and then the models; the client unloads them and frees their
  numbers. Objects of a resource model keep their size: the game cannot break or scale them. A new session, on this
  server or another, starts with no resource models.
- **Authority.** A resource model is presentation and local collision on each client. The server does not use it as
  geometry for hit checks, line of sight or movement; server-side checks keep using what they used before. A client
  that could not load a model does not create its objects: it does not draw them and does not collide with them.
- **Look.** Materials follow glTF's metallic-roughness model as far as the game's own materials can draw it: base
  color, metallic and roughness factors and their image, normal map, emission, and the opaque, mask and blend alpha
  modes. The server remakes the metallic-roughness image into the channel layout clients draw and reads every PNG
  whole, so a broken image refuses the start, and sends 16-bit PNG images at 8 bits a channel. Occlusion images,
  texture transforms, texture coordinate sets other than the first, and other extensions are not drawn; emission is lit
  by the base color, masked and translucent materials draw both sides, and a translucent material that does not emit
  draws by its metallic and roughness factors without their image. Clients derive vertex normals and tangents from the
  geometry and texture coordinates rather than reading the glb's, so a normal map baked against other tangents can light
  a little differently.
- **Budgets.** Per model: a glb of up to 4 MiB with up to 65535 vertices and 65535 triangles, extents within 256 m of
  the model's origin on every axis, up to 8 materials, and up to 16 images embedded in the file (PNG or JPEG, no
  external URIs; the metallic-roughness image PNG only), each up to 2048 pixels on a side and 8 388 608 pixels together,
  an image counting once for each way it is sampled, as color and as data;
  a col file of up to 1 MiB with up to 65535 collision triangles within the same extents. Clients hold an image as 4
  bytes a pixel without mipmaps, so a model comes to at most 32 MiB. The model file the server compiles is a client file
  of the resource and keeps the client file limits: a model whose file would exceed 4 MiB refuses the start, since the
  file stores every vertex in 20 bytes, repeats the mesh as collision when there is no col file, and may write images
  again. How many models a server runs and how clients hold their images is in
  [ADR 0075](0075-resource-models-at-scale.md).

## Consequences

- Authors work in common tools, and a model works on every client the same way, with no step that depends on the game
  build: the client builds the engine mesh from the file when it loads the model.
- A model draws with the game's own material bases, so it lights, reflects and fogs like the game's objects. Images
  have no mipmaps: a detailed image shimmers at a distance. Models of vehicles and peds, level of detail and draw
  distance are separate steps.
- A late joiner receives the registry of every running resource with its manifests, so it sees the same objects.
- The number of a model can differ between two starts of a resource, so nothing outside the session may store it.
