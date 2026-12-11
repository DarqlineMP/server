# Importing models

The server converts a model made for SA Classic, as SA:MP and MTA servers use them, into a
[resource model](../scripting/resources.md#models): a DFF file with the TXD files of its textures and the COL file of its
collision become a glb, a COL3 file and a `[models.<name>]` table in the resource's `resource.toml`. The import checks
the result as the resource's start checks it, and lists everything it could not carry over with the reason.

```sh
darqlinemp-server import-model <dff> <resource> <model> [--txd <file>]... [--col <file>] [--base <model>] [--replaces <model>] [--siren <texture>]...
```

Run it in the server folder. The command writes `resources/<resource>/models/<model>.glb` and, when the model has a
collision, `models/<model>.col`, and adds the model to `resources/<resource>/resource.toml`:

- `--txd` names a TXD file with the model's textures; repeat it for textures spread over several files. Without it, the
  TXD file of the DFF's name next to it is read, if there is one.
- `--col` names the COL file of the collision. Without it, the COL file of the DFF's name next to it is read, if there is
  one, and then the collision a vehicle's DFF carries inside itself.
- `--base` is the game model the model plays as: an object model it takes its physical properties from, a vehicle
  (400..611) or a skin (1..311). See [Models](../scripting/resources.md#models).
- `--replaces` makes the model stand in for a game model wherever the game shows it, as MTA's `engineReplaceModel`
  does ([Replacing the game's models](../scripting/resources.md#replacing-the-games-models)). A vehicle or a skin
  replaces its own base, so for them `--replaces` alone is enough. A train carriage (569, 570, 590) is only ever
  replaced, since the game creates it with its engine: give it `--replaces`.
- `--siren` names a texture a vehicle draws its light bar with, besides those the import finds by name (see
  [Vehicles](#vehicles)); repeat it for more. The number plate (`carplate`), its back (`carpback`) and cracked glass
  (`vehicleshatter128`) draw as the game's own, so `--siren` refuses them.

The command refuses to replace a file or a model the resource already has. It then checks the resource's models and
client files as a start does, so a model that conflicts with the rest of the resource, such as a second model that
replaces the same game model, is refused too. When the server would refuse the resource with the model, the command
prints why and leaves the resource as it was.

```text
$ darqlinemp-server import-model ~/mods/infernus.dff cars sports_car --replaces 411
Wrote cars/models/sports_car.glb, cars/models/sports_car.col: A vehicle model of 5120 triangles, 9 materials and 6 images.
Added to cars/resource.toml:

  [models.sports_car]
  mesh = "models/sports_car.glb"
  collision = "models/sports_car.col"
  base = 411
  replaces = 411

Read 7 textures of infernus.txd.
Read the collision of the DFF.

Not imported:
  textures that are in none of the TXD files read: the material is drawn without one (2): vehiclegeneric256, vehicletyres128
  low-detail parts (_vlo): SA DE draws a vehicle in full detail at every distance (1): chassis_vlo
  collision lines and disks: a vehicle's wheels hold it on the ground
```

Restart the resource, or reload its models with `resource reload_models <resource>`, to see the model in the game. To
change it afterwards, open the glb in Blender and keep the names of its nodes and materials (see
[Models](../scripting/resources.md#models)).

Convert only models you have the right to use and share: every player who joins downloads a resource's models. The
import reads the files you give it and nothing of the game's.

## What kind of model

The import reads what the DFF holds:

| The DFF has | The model is | `--base` |
|---|---|---|
| A skinned geometry | a [ped model](../scripting/resources.md#ped-models) | a skin, 1..311 |
| Frames of a vehicle (`chassis`, `chassis_dummy`, `wheel_..._dummy`, `ped_frontseat`) | a [vehicle model](../scripting/resources.md#vehicle-models) | a vehicle, 400..611 |
| Anything else | an object model | an object model, such as 3095 |

A base of another kind than the DFF's is refused.

## What is imported

### Objects

The game draws an object from one atomic of its DFF, in the atomic's own space, without the place of its frame. The
import does the same: the last atomic is the model, and the last atomic whose frame name ends in `_dam` is its damaged
look, the mesh named `broken` (see [Broken looks](../scripting/resources.md#broken-looks-hours-and-moving-parts)). A
model that replaces a game model has no broken look, so with `--replaces` the damaged atomic is left out.

### Vehicles

Each frame of the DFF becomes the node of the vehicle frame it names, without the `_dummy` suffix: `wheel_lf_dummy`
becomes `wheel_lf`, `door_lf_dummy` becomes `door_lf` with its children `door_lf_ok` and `door_lf_dam`. The geometry of a
frame that is not a vehicle frame, such as the atomic `chassis` under `chassis_dummy` or a wheel's atomic under its
dummy, is drawn with the nearest frame above it. Of two frames of one name the import takes the one the game finds
first: it searches the frames depth first, the children of a frame from the last one in the file.

The game draws every atomic of the DFF with the vehicle, so geometry outside every vehicle frame, such as a light bar on
the model's root frame or a boat's hull on a frame named after the model, is drawn with `chassis` in its place; a model
without a `chassis` frame gets one at its origin. Geometry of a frame named `..._dam` under a part that breaks is that
part's damaged look whatever the rest of its name; anywhere else it is left out, as the game never shows it. A frame without geometry more than 32 m from the model's origin, which some models
carry for a lamp or a part they lack, is left out when it is a point and placed on its parent when it is a part. A part
that the base's kind needs or the base moves, such as the Packer's `misc_a` and `misc_b`, and that the DFF lacks is added
without geometry on `chassis`: the game moves nothing there either.

Wheels follow the game's rules. The game turns each wheel itself, so only the place of a wheel frame counts, not its turn.
A wheel is modeled with its outer side to +X, and the glb keeps it so: SA DE turns the wheels of the left side half round
as it draws them, as SA Classic does. Every wheel frame without geometry of its own draws the one wheel of the file; a wheel with
geometry of its own keeps the place of the frames between it and its dummy. A part that breaks draws its `_ok` and `_dam`
geometry right on its dummy, without the places of the frames between, as the game does.

Extras are numbered again from `extra1` without a gap, in their order, and the report lists the ones it renamed: the
game shows extra *n* only while a model has *n* extras, so `extra4` of a file without `extra3` would never show.

Rotors and propellers follow SA DE. SA Classic draws the blades on `static_rotor`, `static_prop` and their `2` pairs
at rest and a translucent blur on `moving_rotor` and `moving_prop` as they spin; SA DE has no blur and spins the frames
of both. Where a pair has triangles on both frames, the import keeps the blades and leaves out the blur; a blur without
blades is kept. SA Classic sets the alpha of these frames as it draws them, so the import draws them solid whatever
their materials' alpha. Anywhere else, a material that is fully clear (alpha 0, in a geometry that takes its materials'
colors) is left out: the game draws nothing of it, and mods use it to hide parts such as a boat's outboard legs.

Materials take their role from the colors the game marks them with:

| Material color | Role |
|---|---|
| 60, 255, 0 | `color1`, the first paint color |
| 255, 0, 175 | `color2`, the second paint color |
| 255, 175, 0 / 0, 255, 200 / 185, 255, 0 / 255, 60, 0 | the front left, front right, rear left and rear right lamps |
| texture `vehicleshatter128`, the game's cracked window | `shatter`, SA DE's cracked glass |
| a texture with the word `elm` or a word beginning with `siren` in its name, or one `--siren` names | the light bar: `siren_l` and `siren_r` |
| any color with alpha below 255, in `vehiclegeneric256` or no texture | `glass` |
| any other color with alpha below 255; `vehiclepoldecals128`, `vehiclescratch64`; the triangles that show a texture's alpha (see below) | `decal`, drawn translucent |
| texture `carpback` | `plateback`, the back of the number plate |
| anything else | the body |

The glb names each material after its role and its texture (`color1_vehiclegrunge256`), so the server gives it the
same role. A texture whose name contains the word of another role, such as `color1_detail` on a second-color material,
is left out of the name (`color2`).

A body material keeps the material's color as its base color factor, which multiplies its texture as the game
multiplies them, written as the color's bytes over 255, as SA DE takes the colors of its own vehicles. Paint materials
take the vehicle's colors instead, and glass, cracked glass and lamps draw as the game's own. A decal keeps the material's color and
takes its alpha as its opacity. SA Classic blends a texture with alpha texel by texel, and mods often keep a lamp's glass
or a cutout in the same image as solid parts: the triangles of a body or paint material that cover texels with alpha of
240 or below become a decal in the texture's own colors, which the vehicle's paint does not tint, while its other
triangles keep the material's role and draw solid. Materials that draw alike are merged, to keep within the 64 a
vehicle model has.

Most vehicle mods draw lamps, grilles, tires and dashboards with the game's shared vehicle textures
(`vehiclegeneric256`, `vehiclelights128`, `vehicletyres128` and others), which they leave out of their TXD files. A body
or paint material in one of them that the TXD files given do not hold draws the game's own texture: the import names it
in the material's `extras` (see [Vehicle models](../scripting/resources.md#vehicle-models)) and lists it in the report.

The game draws the number plate's text on the quads in the `carplate` texture. The import leaves those quads out and puts
a plate point in the middle of each side's quads, turned and sized to them, under the part they belong to (`plate_dam`
and `plate_front_dam` on a damaged look); a side with only a plate back (`carpback`) gets its point on the back, where
SA DE's own vehicles draw their text. A fully clear plate back draws nothing and gets no point. The text is the
vehicle's plate (`dlmp.set_vehicle_plate`).

SA Classic marks no light bar: mods draw theirs in a texture of their own, such as `sirens` or `elm_64`, often with color
codes and a translucent cover. The import draws a light bar solid in its texture's own colors, whatever the material's
color and alpha, and splits it into a left (-X) and a right half by the side of the vehicle each triangle lies on: on a
base with a light bar the halves glow and flash in turn while the siren is on
([ADR 0079](../adr/0079-resource-vehicles.md)). A model without the points `siren_l` and `siren_r` gets
them 0.1 m above the middle of each half, where SA DE's own vehicles have them and the siren's rotating lamps shine. A
bar drawn in a texture shared with other parts, as SA Classic's own police cars draw theirs in their interior texture,
lights up with the whole texture: give such a bar a texture of its own first.

### Peds

Each frame of the DFF becomes a node; the frames of the game's 32 ped bones, found by their bone ids or names, take the bones'
names and are the skin's joints. Each vertex follows the bones the DFF gives it, with their weights. Every mesh draws
opaque, as every material of a ped model does, and a ped model has no collision file.

### Textures

Each texture a material names is looked up in the TXD files by name, in any case, and embedded in the glb as a PNG image
of its largest mipmap. The import reads the PC textures of SA Classic and its tools: DXT1, DXT3 and DXT5, 32-, 24- and
16-bit colors (8888, 888, 565, 1555, 555, 4444), 8-bit gray with and without alpha, and 256-color palettes. A texture
draws by the alpha of the texels that lie whole in each triangle: a triangle on solid texels (alpha above 240) draws
opaque, one on clear (below 16) and solid texels as a cutout (`MASK`), and one on partial alpha as translucent
(`BLEND`). The texels its edges cross, where mods often leave a border of alpha, count only for a triangle too thin to
hold a whole texel. A material
whose triangles draw differently becomes one glb material for each way.

The material's color tints the texture where the DFF asks for it, and materials draw matte: metallic 0, roughness 1.

### Collision

The import reads COL1, COL2, COL3 and COL4 models and writes the model's spheres, boxes and triangles as COL3. Of a COL
file with several models it takes the one named as the DFF file, or else the first. A
vehicle collides with the world by its spheres: a vehicle collision without spheres, or with more than 128, is left out,
and the server builds spheres from the vehicle's parts instead. A sphere of a radius below 0, which some editors
write, takes the size of its radius: the game tests a sphere against the world by its radius squared. A vehicle's
spheres and boxes keep the part of the vehicle they mark (the bonnet, a bumper, a door, the windscreen), which a crash
into them damages. A collision inside
a DFF that is not COLL, COL2 or COL3 data is none, as the game reads it.

### Damaged files

Many mods were saved by tools that leave files the game reads but a strict reader refuses. The import reads them as the
game does: bytes after the clump of a DFF or the dictionary of a TXD are ignored, a clump whose size does not match its
parts is read on to its extension, and texture coordinates that are not numbers become 0 (listed in the report).

## What is left out

| Source | Why |
|---|---|
| Vertex colors (prelighting, night colors) | SA DE lights a model itself |
| Reflection, specular and environment map effects | resource materials follow glTF's metallic-roughness model; set metallic and roughness in Blender |
| 2D effects (lights, particles), breakable glass data, animated texture coordinates | not part of a resource model |
| Texture coordinate sets after the first, morph targets after the first | a resource model draws one set and one shape |
| Textures in none of the TXD files given, other than the game's shared vehicle textures | the import reads only the files you give it; the material draws without an image, a vehicle body material in its plain color |
| Textures over 2048 pixels on a side, console textures, 16-color palettes | not read; the material draws without an image |
| Low-detail vehicle parts (`_vlo`) | SA DE draws a vehicle in full detail at every distance |
| The blur of a spinning rotor or propeller (`moving_*` beside blades on `static_*`) | SA DE spins the blades and draws no blur |
| Fully clear materials (alpha 0) | the game draws nothing of them |
| Frames that are no frame of the base's kind of vehicle | a vehicle model has only the frames of its kind |
| The third and fourth paint colors | drawn as the body: a resource vehicle has two colors |
| Collision lines and disks, the shadow mesh | a vehicle's wheels hold it on the ground |
| Atomics the game does not draw for an object | an object draws its last atomic and its last `_dam` one |
| What the IDE and IPL files say: draw distance, flags, time of day, placements | set them in `resource.toml` (`hours`), with `dlmp.set_model_draw_distance`, and in a [map](map-import.md) |
| A model's low-detail model, which the IPL pairs with it | a DFF imports as a model of its own; put coarser meshes in the glb as [levels of detail](../scripting/resources.md#levels-of-detail) |

The import reads PC files only: a DFF with geometry built for a console is refused.
