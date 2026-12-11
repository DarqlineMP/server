# model_showcase

A resource that ships one example of each kind of model a resource can bring: an object with its own collision file, an
object that breaks, throws pieces and moves a part, an object drawn only at night, an object with levels of detail, a
vehicle with a paintjob, a skin on the game's ped bones, a replacement and a retexture of game models, a texture of one entity, a draw distance, the
hours of a model, the physical properties of the game's models, the surfaces of a collision and their properties, and
effects on the surfaces of game models and of one entity, an image over a part of a game texture, and an image and an
effect by a texture name pattern. Every
model, collision file and image is made by [`source/build_models.py`](source/build_models.py), so the resource is also a starting point for models
of your own. The rules every model follows are in [Resources § Models](../../docs/scripting/resources.md#models).

## Running it

```text
resource start model_showcase
```

The resource places its exhibits at the Los Santos airport in world 0 and runs next to any game mode; with `sandbox`,
`/time` and `/tp` help to look around. It can also go in `[resources] startup` of `server.toml`.

| Command | Does |
|---|---|
| `/showcase` | Brings you to the entrance of the showcase. |
| `/windmill` | Breaks the windmill, or stands it again. |
| `/lantern` | Shows the lantern all day for every player, or from 20:00 to 06:00 again. |
| `/classic` | Shows you alone the game's barrels and hydrants, or the drums and checked hydrants again. |
| `/lamps` | Fixes the game's street lamps for every player, so cars no longer knock them down, or gives them the game's properties again. |
| `/planks` | Lets bullets pass the game's surface `wood_solid` without a mark for every player, the target's wall included, or gives it the game's properties again. |
| `/fade` | Moves the effects over two seconds for every player: the hydrants stop glowing, the see-through boxes turn solid, the blue boxes red and the pulse flares; again brings them back. |
| `/crate` | Puts the next effect on the last gun box of the row: the pulse, the see-through effect, the fast belt, then its model's belt again. |
| `/dusk` | Dims the whole map for you alone, or gives it the game's light again. |

`darqlinemp-server test model_showcase` starts the resource without the game, which compiles and checks every model,
and runs the tests in `tests/`.

## What each exhibit shows

| Exhibit | Files | Shows | Rules |
|---|---|---|---|
| Ramp | `models/ramp.glb`, `models/ramp.col` | An object that collides by a COL3 file: the deck holds players and cars, the drawn rails do not collide. | [Models](../../docs/scripting/resources.md#models) |
| Windmill | `models/windmill.glb` | The blades turn by the glb's animation; `/windmill` shows the broken look (a stump) and the pieces that fly off. The server sets the model's draw distance to 600 m. | [Broken looks, hours and moving parts](../../docs/scripting/resources.md#broken-looks-hours-and-moving-parts), [Draw distance of a model](../../docs/scripting/resources.md#draw-distance-of-a-model) |
| Lantern | `models/lantern.glb` | `hours = [20, 6]`: drawn from 20:00 to 06:00 of each player's clock, with an emissive glass. `/lantern` sets its hours to the whole day with `dlmp.set_model_hours`, or gives them back. | [Broken looks, hours and moving parts](../../docs/scripting/resources.md#broken-looks-hours-and-moving-parts), [Hours of a model](../../docs/scripting/resources.md#hours-of-a-model) |
| Globe | `models/globe.glb` | A sphere with the levels of detail `lod1`, `lod2` and `lod3`, coarser spheres that `lod_distances = [20.0, 40.0, 80.0]` draws from 20, 40 and 80 m. Each level here has a color of its own to show where it starts: from the entrance, the globes 12, 30, 55 and 100 m to the west show the full sphere and each level in turn. A real model's levels keep its materials. | [Levels of detail](../../docs/scripting/resources.md#levels-of-detail) |
| Drum | `models/drum.glb` | `replaces = 1225`: every explosive barrel of the game, the map's and the ones scripts place, draws as the drum and still explodes as the barrel. | [Replacing the game's models](../../docs/scripting/resources.md#replacing-the-games-models) |
| Target | `models/target.glb` | A wooden wall behind a chain-link fence that collide by their drawn triangles. `surfaces` gives the material `planks` the game's surface `wood_solid` and `chain_link` the surface `metal_chain_fence`: bullets pass the fence and throw wood chips from the wall. | [Models](../../docs/scripting/resources.md#models), [Surfaces](../../docs/catalog/surfaces.md) |
| Roadster | `models/roadster.glb`, `models/roadster_stripes.png` | A vehicle that plays as car 451: one in its server colors, one with its paintjob. Its chassis has two levels of detail, from 25 m without its interior and grille and from 50 m without its lamps too (`lod_distances = [25.0, 50.0]`); the doors, bonnet, boot and wheels draw in full and keep opening and breaking. | [Vehicle models](../../docs/scripting/resources.md#vehicle-models), [Levels of detail](../../docs/scripting/resources.md#levels-of-detail) |
| Courier | `models/courier.glb`, `images/red_jacket.png` | A skin on the game's ped bones that plays as skin 22, holding the micro uzi on its `micro_uzi_socket` under the right hand. One courier wears `red_jacket` in place of its `jacket` material (`Actor:set_texture`). Two levels of detail, `lod1` without fingers, toes and cap and `lod2` of eleven boxes, draw from the distances the server derives from its size, about 11 and 22 m. | [Ped models](../../docs/scripting/resources.md#ped-models), [Textures of one entity](../../docs/scripting/resources.md#textures-of-one-entity), [Levels of detail](../../docs/scripting/resources.md#levels-of-detail) |
| Hydrants | `textures/hydrant.png` | Every yellow fire hydrant of the game (model 1211) draws the image in place of its texture `firehydrant_yell`, and the effect `hydrant_glow` makes the image glow. | [Retexturing the game's models](../../docs/scripting/resources.md#retexturing-the-games-models), [Effects on surfaces](../../docs/scripting/resources.md#effects-on-surfaces) |
| Effects | `[effects]` in [`resource.toml`](resource.toml) | East of the entrance: the gun boxes (model 1271) move their planks like a conveyor belt (`scroll`), the cardboard boxes 1220 are tinted blue (`tint`) and the boxes 1221 are see-through (`opacity`), though both models draw the texture `cardboxes_128`. The last gun box takes the effects `/crate` gives it in place of its model's (`set_effect`), and the courier in the red jacket glows over its image. `/fade` changes the values with `dlmp.set_effect` for every player. | [Effects on surfaces](../../docs/scripting/resources.md#effects-on-surfaces) |
| Stickers | `images/sticker.png`, `images/advert_stickers.png`, `[effects.sprunk_sticker]`, `[effects.van_sticker]` | An effect's `overlay` draws an image over a part of a texture of the game, and the texture shows around it and through its clear pixels, tinted: every Sprunk machine of the game (model 955) wears the sticker in the middle of its front, and the van east of the gun boxes over its advert (`Vehicle:set_effect`). The van's texture holds four adverts, two by two, so its image has a sticker in the middle of each quarter. | [Effects on surfaces](../../docs/scripting/resources.md#effects-on-surfaces) |
| Parcels and dusk | `textures/parcels.png`, `[effects.dusk]` | `[textures.parcels]` has no `model` and the pattern `cardbox*`: every cardboard box of the game draws the yellow and black stripes, and the effects of the boxes 1220 and 1221 draw over them. The effect `dusk` tints every surface of the map with the pattern `*` for the players `/dusk` shows it to (`players = "chosen"`, `player:show_retexture(nil, "*", shown)`); the effects of one model, such as the hydrants' glow, keep their surfaces. | [Texture name patterns](../../docs/scripting/resources.md#texture-name-patterns) |
| `/classic` | [`server.lua`](server.lua) | The drum and the hydrants are shown to every player until a script hides them from one: `/classic` hides both from the player who types it, or shows them again, with `player:show_replacement` and `player:show_retexture`. | [Looks for some players](../../docs/scripting/resources.md#looks-for-some-players) |
| `/lamps` | [`server.lua`](server.lua) | The game's street lamps (models 1226, 1290 and 1297) get `fixed` from `dlmp.set_model_physics` for every player, so cars no longer knock them down. `/lamps` again gives them the game's properties back with `dlmp.reset_model_physics`. | [Physical properties of a model](../../docs/scripting/resources.md#physical-properties-of-a-model) |
| `/planks` | [`server.lua`](server.lua) | `dlmp.set_surface` gives the game's surface `wood_solid`, which the target's wall collides by, `shoot_through` and the `bullet_effect` `none` for every player: bullets pass the wall without chips or holes, and so they pass every solid wooden thing of the map. `/planks` again gives the surface the game's properties back with `dlmp.reset_surface`. | [Surface properties](../../docs/scripting/resources.md#surface-properties) |

The map, [`maps/showcase.toml`](maps/showcase.toml), places the objects. A map cannot hold a vehicle or an actor of a
resource model, so it marks their places with points (`roadster`, `courier`) and [`server.lua`](server.lua) creates them
there.

## Rebuilding the models

`source/build_models.py` builds each model from boxes, wedges and cylinders and writes every file of `models/`,
`textures/` and `images/`. It needs Python 3.10 or later and nothing else:

```text
python source/build_models.py
```

Change a size, a color or an image in the script, run it, and restart the resource (`resource reload model_showcase`).

## Editing a model in Blender

Import a glb with File > Import > glTF 2.0, change it, and export it over the same file with File > Export > glTF 2.0,
format glTF Binary, with +Y Up on (the default). The server reads the names of nodes and materials, so keep them:

- **Ramp.** Blender does not write COL3 files. To change the ramp's size, change `RAMP_WIDTH`, `RAMP_LENGTH` and
  `RAMP_HEIGHT` in the script, which writes the glb and the collision file together. A ramp reshaped in Blender needs
  its collision in the glb instead: delete `collision` from `resource.toml` and add a mesh named `collision`.
- **Target.** Keep the material names `planks` and `chain_link`: `surfaces` in `resource.toml` names them.
- **Windmill.** `tower` stands still and collides. `blades` is the moving part: keep it a child of `tower` and keep its
  rotation keys as the glb's only animation, with linear interpolation. Everything under `broken` is the broken look, and each
  child of `pieces` is one piece; model a piece along its own axes, since it collides as the box around it.
- **Globe.** The nodes `lod1`, `lod2` and `lod3` are the levels of detail: keep their names, keep each with fewer
  triangles than the one before it, and keep them where the full sphere stands. Blender's Decimate modifier makes a
  level from a copy of the full mesh.
- **Roadster.** Each node is a frame of the car: `chassis`, the wheels at their hubs, the doors, bonnet, boot and
  bumpers at their hinges with their looks on `<part>_ok`, and the empty places (`ped_frontseat`, `headlights`, ...).
  The words `color1`, `color2`, `glass`, `chrome` and `light_fl` ... `light_rr` in material names choose the game's
  vehicle materials. The paintjob image is drawn on the body's texture coordinates. The nodes `lod1` and `lod2` under
  `chassis` are its levels of detail; a level of another frame goes right under that frame's node.
- **Courier.** The armature's 32 bones are the game's ped bones in their rest pose, and the game turns each bone in its
  own axes: change the mesh and its weights, not the bones. Blender's importer may turn bones for display (its Bone Dir
  option), so check the exported skin in the game. A material with `skin` in its name gets the game's skin shading.
  The empty `micro_uzi_socket`, parented to the `R_Hand` bone, places the micro uzi in the hand: move or turn it to
  change the grip, or add an empty named after another weapon model, such as `colt45_socket`. The meshes `lod1` and
  `lod2` are its levels of detail on the same skin: weight them to the same bones as the full mesh.

## License

The models, images, scripts and map of this resource are under the MIT license in
[`resources/LICENSE`](../LICENSE). None of them is made from the game's files; the script's bone table is the rest pose
of the game's ped skeleton, which every skin is rigged on.
