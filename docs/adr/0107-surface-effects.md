# Resources put effects and images on surfaces by texture name and pattern

Status: Accepted (2026-12-06); revised 2026-12-11: variants and screens under patterns, patterns on one entity,
and an overlay fixed by its declaration. Extends [ADR 0082](0082-retexturing-game-models.md) and
[ADR 0087](0087-entity-textures.md).

## Context

A resource can replace a texture of a game model with an image, on every entity of the model
([ADR 0082](0082-retexturing-game-models.md)) or on one entity ([ADR 0087](0087-entity-textures.md)). Game modes need
more than a still picture: a tinted or glowing car, a conveyor belt or a waterfall whose texture moves, a ghost that is
half transparent, a sticker or a logo on a wall that keeps the wall around it, one tint for every road of the map. MTA
gets these from HLSL shaders that a client script compiles and applies to the textures whose names match a pattern.

The game's build cannot compile shaders: it carries no shader compiler and no shader sources, and every surface draws
with a material that was compiled when the game was built. Those materials already have the properties these looks
need. Every surface multiplies its color by a tint. Other materials of the game glow, draw transparent, or move and
scale their texture coordinates, and the client can draw a surface with one of them while keeping the surface's own
textures. Not every material can draw every kind of mesh: the material that moves texture coordinates exists only for
static meshes, so it cannot draw a character or a vehicle body. The client can also draw an image over a texture of the
game into a new texture of the same size and draw the surface with that, so the image appears on the surface without
the game's pixels ever reaching a script.

The textures of the game are shared: every model that draws a texture draws it through one material of that texture's
name. An effect for every surface whose texture matches a pattern is therefore an effect per matching material, and the
client finds those materials by walking the loaded map, which takes too long for a single frame.

## Decision

- **Effects.** A resource declares effects in `resource.toml` as `[effects.<name>]`. An effect is a closed set of typed
  properties, each with a default:
  - `tint`: a color with alpha that multiplies the surface's color; every surface.
  - `glow`: a color and a strength; the surface emits its color times the glow, day and night.
  - `opacity`: 0 to 1; the surface draws transparent.
  - `scroll`: texture coordinates per second along U and V; static meshes only (objects, the map's buildings, models
    of resources).
  - `uv_scale` and `uv_offset`: the scale and offset of the texture coordinates.
  - `overlay`: an image of the resource (`[images]`, [ADR 0087](0087-entity-textures.md)), the rectangle of the texture
    it covers, as shares of the texture's width and height, and a tint of the texture under it. The image's alpha
    decides where the texture shows through. Its declaration fixes it: drawing it again over every texture it covers
    costs a frame's share for each, so a script does not change it.

  The client draws each effect with one material of the game, so a set of properties that no single material of the
  game draws, such as `scroll` with `glow`, refuses the start of the resource. The exact combinations and ranges are in
  the scripting reference.
- **Effects on game models.** An effect names its surfaces like an image of [ADR 0082](0082-retexturing-game-models.md):
  `model` and `texture` in the effect's declaration. Without `model`, the effect applies to every model of the game and
  to the map's buildings.
- **Effects on one entity.** `vehicle:set_effect(texture, effect)`, `player:set_effect`, `actor:set_effect` and
  `object:set_effect` give that entity the effect; nil takes it off, `:effects()` lists them. Names follow
  [ADR 0087](0087-entity-textures.md): a texture of a game model, or a material of a model of a resource. An entity holds
  up to 16 effects.
- **Changing an effect.** `dlmp.set_effect(effect, properties, duration_ms)` changes properties of a declared effect
  other than its overlay for every player, wherever it is drawn. The client moves from the old values to the new ones over `duration_ms`, so a fade
  or a pulse costs one message per change and not one per frame. The values hold until the next change or the stop of
  the resource; a player who connects later gets the current ones.
- **Texture name patterns.** A texture name in `[textures]`, in an effect, in `set_texture` and in `set_effect` may be a
  pattern: `*` matches any run of characters, `?` one character, and names are compared in lower case. A name or pattern
  is matched against the name of the game's texture a surface draws by default, so an image or a screen that a surface
  draws in its place does not change which names match it, and a surface that draws an image of a resource's model
  matches none. As a name without `_var<N>` covers the variants of a texture, a pattern matches a variant when it matches
  the variant's name or that base name. A texture of `[textures]` without `model` covers every model of the game and the
  map's buildings, as an effect does; it draws an image, not a screen, because a client chooses the screens it renders by
  how near the entities of their models stand. The client spreads the walk over frames within a budget, so a pattern
  that covers the whole map shows within seconds of a level loading, not in one frame.
- **Precedence.** One surface draws at most one image and one effect, and an effect applies over the image the surface
  draws. Among images and among effects, the one on the entity comes first, then one on the named model, then one
  without a model; an exact name comes before a pattern. An effect that a surface cannot draw, such as `scroll` on a
  character or a vehicle body, takes no part in the choice for that surface. Two declarations with the same model, or
  both without one, and the same name or pattern still refuse the start of the second resource, as
  [ADR 0082](0082-retexturing-game-models.md) says for images, and the same applies to effects. Two different patterns
  of the same rank may both match a surface: then the declaration of the resource that started later wins, and within
  one resource the declaration whose name sorts first wins, on every client. On one entity, of two patterns that match a
  surface, the one that sorts first wins.
- **Owner and lifetime.** As [ADR 0082](0082-retexturing-game-models.md) and [ADR 0087](0087-entity-textures.md): a
  declaration lives as long as its resource; an entity's effect until it is taken off, the entity goes, its model
  changes or the resource of the effect stops. `player:show_retexture` ([ADR 0081](0081-replacing-game-models.md))
  shows or hides an effect declared for a game model for one player, as it does an image. The image and the effect of
  one texture are one choice, which lasts while a running resource declares either of them.
- **Budget.** An overlay is a new texture of the size of the texture under it, at most 2048 pixels a side, four bytes
  per pixel, without mipmaps. It counts toward the image budget of loaded models
  ([ADR 0074](0074-resource-models.md)) and is released 30 seconds after no surface draws it. It is drawn over
  what the surface draws, an image in place of the game's texture included, but not over a screen
  ([ADR 0108](0108-pages-and-cameras-on-surfaces.md)): a screen changes every frame, and an overlay is drawn once, so a
  surface that shows a screen draws the effect without its overlay.
- **Authority.** An effect changes only the look: no rule, collision, hit check or visibility test depends on it. A
  transparent wall still blocks shots and sight. A client that cannot draw an effect draws the surface without it.

## Alternatives

- **Shaders written by resources.** The game build has no compiler and no way to add a material, and a shader of its
  own would need a second renderer next to the game's. A closed set of properties drawn by the game's own materials
  covers the common uses of MTA's shaders and works on every client the same way.
- **Effects only through Lua.** A mistyped property would fail in the middle of a round. Declared effects fail at the
  start; Lua changes their values.
- **Patterns resolved by the server from the texture catalog.** The catalog lists the names of game models, not of the
  map's buildings, and a pattern such as `*` would expand into thousands of declarations. The client matches the names
  it actually draws.
- **One image or effect per model and texture only.** An effect on every road or every window of the map would need a
  declaration per model.

## Consequences

- Tints, glows, moving and transparent surfaces, stickers and map-wide looks need no shader and no copy of a game
  texture.
- A moving texture works only on static meshes; a character or a vehicle body cannot scroll.
- The merged buildings the game draws far away keep their own look, as with images: an effect shows on a building from
  the distance its own model is drawn.
- A surface whose material reads the alpha of its texture (glass in a window) may lose that look under an overlay.
- MTA's `engineApplyShaderToWorldTexture` maps to an effect or image on a pattern; `dxSetShaderValue` to
  `dlmp.set_effect`.
