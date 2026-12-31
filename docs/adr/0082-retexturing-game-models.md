# Replacing individual textures on game models

Status: Accepted (2026-12-03).

## Context

A [model replacement](0081-replacing-game-models.md) supplies a new mesh and materials and can change an
object's collision geometry. A shop sign with a new name or a car with a different interior color only
needs a texture change. Rebuilding the entire model could also lose features such as the fragments
of a breakable object.

Different models can share a named texture. For example, every car uses the same dirt texture.
The client can replace a texture for one model ID while leaving other models unchanged. This works
for buildings, props, server-created objects, weapons, all vehicle colors and all ped variants.
It applies to existing instances and those created later. The client can restore the original image
at any time. Some ped materials use several clothing textures named after a common base texture.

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
- **One resource per texture.** A model ID and texture name identify a single image. If two resources
  declare the same pair, the second fails to start and the error names both resources. A duplicate
  declaration in one manifest also prevents startup. Different resources can override different textures
  on the same model. [ADR 0107](0107-surface-effects.md) defines the order for overlapping patterns.
- **Model replacements and texture overrides are mutually exclusive.** A
  [replacement mesh](0081-replacing-game-models.md) does not use the original textures. A resource fails
  to start if it declares both operations for one model ID or conflicts with another running resource,
  regardless of startup order.
- **Distant scenery and scripted materials.** Merged scenery in the distance retains its original appearance.
  A script that calls `Object:set_material` overrides the corresponding slot on that object.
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
