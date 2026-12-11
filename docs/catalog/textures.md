# Textures

The textures each game model draws, by the names a resource retextures them with: `texture` of
[`[textures]`](../scripting/resources.md#retexturing-the-games-models) in `resource.toml` and of
[`Vehicle:set_texture`](../../resources/.types/dlmp.lua#Vehicle:set_texture),
[`Player:set_texture`](../../resources/.types/dlmp.lua#Player:set_texture) and
[`Actor:set_texture`](../../resources/.types/dlmp.lua#Actor:set_texture). A script gets the same list from
[`dlmp.model_textures`](../../resources/.types/dlmp.lua#dlmp.model_textures). A [pattern](../scripting/resources.md#texture-name-patterns)
such as `cardbox*` names every texture of the list it matches.

The list holds every model a resource may retexture: the object and weapon models `dlmp.create_object` takes, the
vehicles and the skins but 0. A name is the game's texture name without `T_` and `_BC`; a base name stands for its
`_var<N>` variants, which peds wear in turns. A model's names are those of its own mesh and those the map's props and
buildings of that model draw, which may use meshes of their own. A model listed with none draws no texture of a name,
or the game draws nothing for it: some ground pieces, rocks and vehicle parts of the game have no look anywhere. A story character's skin lists the character's textures, and a uniformed skin
those of the body under its uniform: an image on its clothes or skin texture replaces the uniform drawn there. Click a texture to copy its name.

Each texture shows its width and height in pixels, which
[`dlmp.model_texture_size`](../../resources/.types/dlmp.lua#dlmp.model_texture_size) also returns. The `rect` of an
effect's [`overlay`](../scripting/resources.md#effects-on-surfaces) is in shares of them: on `cj_sprunk_dirty` of
the Sprunk machine, 512 × 1024, a square image takes a width share twice its height share, and `mule92adverts256` of
the Mule, 1024 × 512, holds four adverts of 512 × 256 in two rows. A few textures of the game share a name at
different sizes, so a model lists the size of the one it draws; where a model's own mesh and a building of it on the
map draw two of them, the size is that of the mesh.

<TextureList />
