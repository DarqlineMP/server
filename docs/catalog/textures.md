# Textures

Find a model and click a texture to copy its name. Use the name as `texture` in
[`[textures]`](../scripting/resources.md#retexturing-the-games-models) in `resource.toml` or pass it to
[`Vehicle:set_texture`](../../resources/.types/dlmp.lua#Vehicle:set_texture),
[`Player:set_texture`](../../resources/.types/dlmp.lua#Player:set_texture) or
[`Actor:set_texture`](../../resources/.types/dlmp.lua#Actor:set_texture).
[`dlmp.model_textures`](../../resources/.types/dlmp.lua#dlmp.model_textures) returns the same list.
Use a [pattern](../scripting/resources.md#texture-name-patterns) such as `cardbox*` to select multiple textures.

The catalog covers vehicles, all skins except skin 0, and the object and weapon models accepted by
`dlmp.create_object`. Texture names omit the game's `T_` prefix and `_BC` suffix.
The base name also covers the `_var<N>` variants that pedestrians use.

- A model lists textures from its own mesh and any alternate meshes used by props and buildings on the map.
- An empty list means the model has no named textures or no visible geometry. This applies to some terrain,
  rocks and vehicle parts.
- Story characters use their own textures. Uniformed characters list textures for the body under the uniform.
  Replacing a clothing or skin texture can also replace the uniform drawn on it.

Each entry shows the width and height in pixels. You can also query
[`dlmp.model_texture_size`](../../resources/.types/dlmp.lua#dlmp.model_texture_size).
When several textures share a name, the catalog shows the dimensions used by that model.
If the model's mesh and a building use different sizes, the model's mesh takes precedence.

The `rect` field of an [`overlay`](../scripting/resources.md#effects-on-surfaces) uses fractions of the texture's
width and height. On the Sprunk machine's 512 × 1024 texture (`cj_sprunk_dirty`), a square overlay needs a width
fraction twice its height fraction. The Mule's 1024 × 512 texture (`mule92adverts256`) fits four 512 × 256 ads
in two rows.

<TextureList />
