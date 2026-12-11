# Resources retexture the game's models: one image for one texture of one game model number

Status: Accepted (2026-12-03).

## Context

[ADR 0081](0081-replacing-game-models.md) lets a resource replace a game model with a model of its own: a new mesh, new
materials and, for an object, a new collision. Often a server wants less than that: the same bin with its own logo, a
car interior in another color, a skin's clothes in the server's colors, a shop sign with the server's name. Shipping a
whole model for that means rebuilding a mesh the game already has, and the replacement loses what only the game's model
has, such as a breakable object's pieces.

Every game model draws its materials from named textures, and many models share a texture: one texture of dirt is on
every car. The client can give one texture of one model number an image of the server's own on every entity of that
number: the map's buildings and props, objects placed by the server, weapons, vehicles of any color and peds of any
variant, including the ones that stand when the image arrives and the ones the game creates later. The other models that
share the texture keep it. It can also take the image away again. Some textures of peds come in variants: a ped's
clothes are drawn with one of several textures named after the base one.

## Decision

- **Declaration.** A resource declares a texture in `resource.toml`: a game model number, the name of a texture that
  model draws, and an image among the resource's client files. The name is the texture's name in the game without the
  `T_` prefix and the `_BC` suffix of the color map (`redallu` for `T_redallu_BC`). The texture takes effect when the
  resource starts and ends when it stops; which players see it meanwhile is decided as
  [ADR 0081](0081-replacing-game-models.md) says.
- **What changes.** Every entity of the number that draws the texture draws the image instead, on every client that
  shows and loaded it: the color of the surface is the image's, and the game's relief, shininess and the entity's color tint stay.
  A vehicle keeps its colors over the image, and a color change keeps the image. Only the color map is replaced.
- **Variants.** A name without a `_var<N>` suffix covers the base texture and all its variants, so a ped's clothes are
  retextured whatever variant a ped wears. A variant's own name covers only that variant and takes precedence over the
  base name.
- **Skins drawn by another model.** A story character's skin is drawn by the character's own model and a uniformed
  skin by the body model under the uniform; the number the resource names is the skin's. A story skin's texture reaches
  every entity wearing that skin. A uniformed skin's clothes and skin textures are drawn with the uniform painted over
  them: its texture reaches only the entities wearing that uniformed skin and its image takes the place of the uniform
  drawn there, while a texture of the body model's own number reaches only the entities wearing that model without a
  uniform.
- **One resource a texture.** A pair of a game model number and a texture name has at most one image at a time. The
  start of a resource that declares a pair another running resource declares is refused, and the error names both; a
  manifest that declares one pair twice does not start. Different textures of one model may come from different
  resources. Different patterns that match one texture are ordered as [ADR 0107](0107-surface-effects.md) says.
- **Not with a replacement.** A number replaced by a resource model ([ADR 0081](0081-replacing-game-models.md)) draws the
  replacement's mesh, which has none of the game's textures. The start of a resource that retextures a replaced number,
  or replaces a retextured one, is refused in either order, and so is a manifest that does both for one number.
- **What stays the game's.** The merged scenery the game draws far away keeps the game's look, as with replacements. A
  slot that a script dresses with `Object:set_material` draws what the script set: the script decides that object's look.
- **Images and budget.** An image follows the limits of a model's image and counts toward the image budget of loaded
  models ([ADR 0074](0074-resource-models.md)). A client loads it when an entity of its number is shown to it
  and unloads it when none has been for 30 seconds, as it does a model, so images of places the player left make room
  for the models of the place they are in. Until the image is loaded the entities draw the game's texture. The client
  draws it with mip levels, so it does not shimmer from afar.
- **Patterns and screens.** A texture name may be a pattern ([ADR 0107](0107-surface-effects.md)), and a screen may
  take the place of an image ([ADR 0108](0108-pages-and-cameras-on-surfaces.md)).
- **Authority.** A texture changes only the look: no rule, collision, hit check or entity state depends on it. A client
  that could not load the image draws the game's texture. A name the model does not draw changes nothing; the client
  logs it.
- **Wire.** The registry of resource models announces each texture with its game model number, name and image before
  any entity could show it. A client applies the texture once the image is ready, and a texture that arrives later than
  the entities changes them where they stand.

## Alternatives

- **Replace the texture itself.** One swap would change every model that uses the texture: every car for the dirt
  texture. It cannot be limited to the model the resource names, and the game streams its own textures' detail levels.
- **One image per texture for the whole game, as MTA's texture dictionaries do.** Simpler to declare, but a server could
  not change one model without changing the others that share its texture; naming the model keeps the effect where the
  author expects it.
- **Normal and material maps in the first version.** The game's relief and shininess suit most redrawn surfaces; more
  maps per texture mean more images in the budget and a format for each. They can be added to the declaration later.

## Consequences

- A server restyles the game's world without shipping meshes: a sign, a bin or a uniform is one image and three lines of
  manifest, and breakable objects break into pieces with the same image.
- A resource author needs the texture's name: the Studio lists the textures a game model draws.
- Two resources cannot both retexture the same texture of a model; a server combines such changes in one resource.
- MTA retextures models on each client with `engineImportTXD`, at any time and without the server knowing. Here the
  server declares textures per resource, and a script chooses which players see them
  ([ADR 0081](0081-replacing-game-models.md)).
