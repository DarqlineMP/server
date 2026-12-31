# model_showcase

This resource demonstrates custom objects, vehicles and character models. Visit the exhibits to compare
collision meshes, moving parts, breakable objects, levels of detail, lighting and texture effects.
You can also change an object's physical properties or appearance for everyone or for a single player.

[`source/build_models.py`](source/build_models.py) generates the models, collision files and images.
Use it as a starting point for your own assets. See [Models](../../docs/scripting/resources.md#models)
for the file requirements.

## Running it

```text
resource start model_showcase
```

Run the command above in the server console, then join the game and type `/showcase` to visit the exhibits
at Los Santos airport in world 0. The resource runs alongside your game mode. If you also run `sandbox`,
you can use `/time` and `/tp` to explore. To start the showcase automatically, add `"model_showcase"` to
the `startup` list under `[resources]` in `server.toml`.

| Command | Effect |
|---|---|
| `/showcase` | Teleports you to the entrance. |
| `/windmill` | Breaks or restores the windmill. |
| `/lantern` | Toggles the lantern between all-day visibility and its usual hours (20:00–06:00) for everyone. |
| `/classic` | Switches between the original barrels and hydrants and their custom versions for you alone. |
| `/lamps` | Toggles whether vehicles can knock down streetlights for everyone. |
| `/planks` | Toggles whether bullets pass through all `wood_solid` surfaces without leaving marks, including the target wall. |
| `/fade` | Changes the effects for everyone over two seconds. Hydrants stop glowing, transparent boxes become opaque, blue boxes turn red and the pulse brightens. Run it again to reverse the transition. |
| `/crate` | Cycles the last gun crate through the pulse, transparency, fast belt and original belt effects. |
| `/dusk` | Dims or restores the map lighting for you alone. |

Run `darqlinemp-server test model_showcase` from the server directory to compile and validate all models
and run the tests in `tests/` without launching the game.

## What each exhibit shows

| Exhibit | Files | Shows | Rules |
|---|---|---|---|
| Ramp | `models/ramp.glb`, `models/ramp.col` | The COL3 file defines collision for the deck. Players and vehicles can pass through the rails. | [Models](../../docs/scripting/resources.md#models) |
| Windmill | `models/windmill.glb` | An animation in the GLB file spins the blades. Run `/windmill` to see pieces fly off and leave a stump. The server sets the model's draw distance to 600 m. | [Broken looks, hours and moving parts](../../docs/scripting/resources.md#broken-looks-hours-and-moving-parts), [Draw distance of a model](../../docs/scripting/resources.md#draw-distance-of-a-model) |
| Lantern | `models/lantern.glb` | `hours = [20, 6]`: drawn from 20:00 to 06:00 of each player's clock, with an emissive glass. `/lantern` sets its hours to the whole day with `dlmp.set_model_hours`, or gives them back. | [Broken looks, hours and moving parts](../../docs/scripting/resources.md#broken-looks-hours-and-moving-parts), [Hours of a model](../../docs/scripting/resources.md#hours-of-a-model) |
| Globe | `models/globe.glb` | `lod_distances = [20.0, 40.0, 80.0]` switches to simpler meshes (`lod1`, `lod2`, `lod3`) at 20, 40 and 80 m. Look west from the entrance. The four globes at 12, 30, 55 and 100 m use different colors to distinguish the full mesh and three detail levels. In production, use consistent materials across levels. | [Levels of detail](../../docs/scripting/resources.md#levels-of-detail) |
| Drum | `models/drum.glb` | `replaces = 1225`: replaces all explosive barrels, including those placed by scripts, with drums. They still explode. | [Replacing the game's models](../../docs/scripting/resources.md#replacing-the-games-models) |
| Target | `models/target.glb` | The wooden wall and chain-link fence use their visible meshes for collision. `surfaces` gives the material `planks` the game's surface `wood_solid` and `chain_link` the surface `metal_chain_fence`: bullets pass the fence and throw wood chips from the wall. | [Models](../../docs/scripting/resources.md#models), [Surfaces](../../docs/catalog/surfaces.md) |
| Roadster | `models/roadster.glb`, `models/roadster_stripes.png` | Two cars use model 451 as their base. One uses the server's colors and the other has a custom paint job. The chassis loses the interior and grille at 25 m and the lights at 50 m (`lod_distances = [25.0, 50.0]`). Doors, hood, trunk and wheels retain their full meshes and normal behavior. | [Vehicle models](../../docs/scripting/resources.md#vehicle-models), [Levels of detail](../../docs/scripting/resources.md#levels-of-detail) |
| Courier | `models/courier.glb`, `images/red_jacket.png` | The courier uses skin 22 as its base. The `micro_uzi_socket` node under the right hand positions the weapon. `Actor:set_texture` replaces one courier's `jacket` material with `red_jacket`. The server derives detail thresholds from the model size. At about 11 m, `lod1` omits fingers, toes and the cap. At about 22 m, `lod2` uses eleven boxes. | [Ped models](../../docs/scripting/resources.md#ped-models), [Textures of one entity](../../docs/scripting/resources.md#textures-of-one-entity), [Levels of detail](../../docs/scripting/resources.md#levels-of-detail) |
| Hydrants | `textures/hydrant.png` | All yellow hydrants (model 1211) use the new image in place of `firehydrant_yell`. The `hydrant_glow` effect adds a glow. | [Retexturing the game's models](../../docs/scripting/resources.md#retexturing-the-games-models), [Effects on surfaces](../../docs/scripting/resources.md#effects-on-surfaces) |
| Effects | `[effects]` in [`resource.toml`](resource.toml) | East of the entrance, `scroll` animates the planks on gun crates (1271). Both cardboard boxes use `cardboxes_128`, but `tint` colors model 1220 blue and `opacity` makes 1221 transparent. `/crate` uses `set_effect` to override the last crate's default effect. The courier's red jacket glows. `/fade` calls `dlmp.set_effect` for all players. | [Effects on surfaces](../../docs/scripting/resources.md#effects-on-surfaces) |
| Stickers | `images/sticker.png`, `images/advert_stickers.png`, `[effects.sprunk_sticker]`, `[effects.van_sticker]` | `overlay` places a tinted image over part of the original texture, which remains visible through transparent pixels. Vending machines (955) display a centered sticker. `Vehicle:set_effect` adds stickers to the van east of the crates. Its four ads share a texture in a 2×2 grid, so each quadrant needs its own sticker. | [Effects on surfaces](../../docs/scripting/resources.md#effects-on-surfaces) |
| Parcels and dusk | `textures/parcels.png`, `[effects.dusk]` | `[textures.parcels]` matches `cardbox*` across all models. Boxes display yellow and black stripes under the effects on models 1220 and 1221. `/dusk` applies the `*` tint to the map for selected players (`players = "chosen"`, `player:show_retexture(nil, "*", shown)`). Model-specific effects such as the hydrant glow take precedence. | [Texture name patterns](../../docs/scripting/resources.md#texture-name-patterns) |
| `/classic` | [`server.lua`](server.lua) | `player:show_replacement` and `player:show_retexture` toggle the custom drums and hydrants for the player who entered the command. Other players see no change. | [Looks for some players](../../docs/scripting/resources.md#looks-for-some-players) |
| `/lamps` | [`server.lua`](server.lua) | `dlmp.set_model_physics` sets `fixed` on streetlights 1226, 1290 and 1297 so vehicles cannot knock them down. Run `/lamps` again to restore the defaults with `dlmp.reset_model_physics`. | [Physical properties of a model](../../docs/scripting/resources.md#physical-properties-of-a-model) |
| `/planks` | [`server.lua`](server.lua) | `dlmp.set_surface` enables `shoot_through` and sets `bullet_effect` to `none` on `wood_solid`. Bullets pass through every surface of this type without leaving chips or holes. Run `/planks` again to call `dlmp.reset_surface` and restore the defaults. | [Surface properties](../../docs/scripting/resources.md#surface-properties) |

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

Choose **File > Import > glTF 2.0** and open the GLB file. After editing, use **File > Export > glTF 2.0**
and select **glTF Binary** with **+Y Up** enabled. Overwrite the original file. Preserve node and material names
because the server uses them to identify model parts.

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
