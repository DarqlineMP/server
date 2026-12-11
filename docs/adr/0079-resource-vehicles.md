# Resources ship vehicle models as glTF scenes of named frames on a game vehicle base

Status: Accepted (2026-12-02); revised 2026-12-11: the game's shared textures, number plates, decals and light
bars. What vehicle models share with every resource model is in [ADR 0074](0074-resource-models.md).

## Context

Vehicles are the other half of what servers want to add next to object models: a car that fits a server's style, a
vehicle for an activity, a replacement look for a game car. A vehicle is more than a mesh. The game moves its wheels,
swings its doors and bonnet, breaks off its panels, seats peds at fixed points and lights its lamps, and it finds every
one of those places by the name of a frame in the model. Physics, handling, sounds and the rules of a vehicle kind
(car, bike, boat, plane) belong to the game's own vehicle models.

The client can build the game's own vehicle asset at runtime from triangles bound to named frames, give it a model
number of its own and collision from a COL3 file, and unload it again, without changing the game's files.

Vehicle models made for SA Classic, which authors convert with `import-model`, draw much of their look with what every
copy of the game has and they leave out of their files: textures the game shares between all its vehicles (lamps with
`vehiclelights128`, grilles and engine parts with `vehiclegeneric256`, tires with `vehicletyres128`), a number plate the
game fills itself (`carpback` with the design of the vehicle's city, `carplate` with the text), translucent stickers and
scratches, and light bars. SA DE keeps the shared textures under the same names and layouts, switches the plate's back
between city designs, draws the plate's text at points of the model, draws stickers and scratches with a translucent
decal material, and lights the light bars of its own emergency vehicles with the siren, as two halves that flash in
turn.

## Decision

- **Files.** A vehicle model is a glb whose nodes are named after the classic frames of its base's kind. A car's frames
  are `chassis`, `wheel_lf`, `wheel_rf`, `wheel_lb`, `wheel_rb`, `door_lf`, `door_rf`, `door_lr`, `door_rr`, `bonnet`,
  `boot`, `bump_front`, `bump_rear`, `wing_lf`, `wing_rf`, `windscreen`, and the points `ped_frontseat`,
  `ped_backseat`, `headlights`, `taillights`, `exhaust`, `engine` and `petrolcap`; other kinds name their own moving
  parts the same way, such as a bike's forks and handlebars or a helicopter's rotors, and the
  [specification](../protocol/resources.md#vehicle-model-files) lists the frames of each kind. The triangles of a node
  move with its frame: a wheel turns and steers, a door opens, a rotor spins. A part that can be damaged has an intact
  child `<frame>_ok` and may have a damaged child `<frame>_dam`. Collision is an optional `.col` file (COL3) with 1 to
  128 spheres, since the game collides a vehicle with the world by its spheres and wheels only; without one, the server
  fills the parts other than the wheels with spheres. Each sphere and box carries the part of the vehicle that a hit on
  it damages, as the game's collision files mark it, so a crash damages the bumper, door or windscreen it hits.
- **Materials.** A material takes one of the game's vehicle materials by a word in its name: `color1` and `color2` take
  the vehicle's colors, `glass` the window glass, `shatter` the cracked window glass, `light_fl`, `light_fr`,
  `light_rl` and `light_rr` the lamps, `chrome` chrome, `plateback` the plate's back, which the game switches to the
  design of the vehicle's city, and any other the generic body material. A paint or generic body material may carry a
  base color image or name one of nine shared vehicle textures of the game in its glb `extras` (`game_texture`); the
  server accepts only names from that list and sends the texture's number, and a client draws it with the game's own
  material of that texture. On a paint material the vehicle's color multiplies the image, so its white areas take the
  paint the server gives; a generic body material draws its base color factor times its image or game texture.
- **Decals.** A material may take the role `decal`: it draws its image or game texture, or its color alone, translucent
  over what is behind it, multiplied by its base color factor, with the factor's alpha times the image's alpha as its
  opacity. A decal does not light up.
- **Light bars.** A material may take the role `siren_l` or `siren_r`: the left (-X) or right half of a light bar. It
  draws its image or game texture solid, multiplied by its base color factor; while the vehicle's siren lights are on,
  the client draws the half glowing and flashing in those colors, the right half in turn with the left. The game turns
  the siren lights on only on bases with a light bar: 407, 416, 427, 490, 523 and 596 to 599. The points `siren_l` and
  `siren_r` place the rotating lamps of the siren.
- **Plate text.** Nodes `plate`, `plate_front`, `plate_dam` and `plate_front_dam` are points of every vehicle kind where
  the game draws the plate text that the server sets (`dlmp.set_vehicle_plate`). Unlike other frames they keep their
  node's rotation, which tilts the text, and their scale sizes the text: one scale for every plate of a model.
- **Base vehicle.** Each vehicle model names a game vehicle model of any kind as its base: a car, a monster truck, a
  quad, a bike, a bicycle, a boat, a helicopter, a plane, a train, a trailer or a remote-controlled model; a train
  carriage, which the game creates only with its engine, is a base only of a model that replaces it
  ([ADR 0081](0081-replacing-game-models.md)). The vehicle takes from its base everything but its look and collision:
  kind, seats, handling, mass, health, damage rules, sounds, radio, the physics of its broken-off parts, and the
  features the game ties to the numbers of its own vehicle models, such as a siren, a turret, a weapon, a tow boom, a
  moving part, a trailer hitch or a taxi light. The model carries every `misc_*` frame of its kind that its base's own
  model has, since the game moves those parts or fires and tows from them. Clients give a vehicle under a resource
  model's number every feature of its base, so the server's checks of the base hold for it.
- **Paintjobs.** A vehicle model may list up to three paintjob images of its own, numbered from 0 in that order, which
  count among its images. A paintjob covers the first paint color, as the game's own paintjobs do; the second color
  keeps its paint, and taking the paintjob off gives the vehicle its colors back. The base's paintjobs do not apply,
  since their images fit the base's own surface. The game takes a paintjob off by putting one material back on every
  surface of the first color, so a model with paintjobs draws its first color with one image or none.
- **Tuning parts.** A vehicle model takes the tuning parts of its base's list. A part mounted on a socket sits on the
  model's tuning point of that name (`ug_spoiler`, `ug_roof`, `ug_nitro`, `ug_wing_left`, `ug_wing_right`, `ug_bonnet`
  and the others of the kind); a part that replaces a frame, such as a bumper, an exhaust or the wheels, takes that
  frame's place. Nitro, hydraulics and the stereo change how the vehicle drives and sounds rather than how it looks,
  and the wheels and the `misc_*` parts replace frames every such model has, so they need nothing of the model. Part
  geometry is the game's and is built around the base's frames, so the model's tuning points and replaced frames stand
  where the base's do relative to the part.
- **Levels of detail.** A vehicle model's level `n` is made of meshes named `lodN` placed under the frame nodes they
  stand for, including frames that move, such as doors; a frame without one draws at that level what it draws at the
  level before, its full mesh at the first, and wheels always draw their full mesh.
- **Compilation.** The server refuses a start that names an unknown frame and compiles each vehicle into a vehicle model
  file: frames, triangles bound to frames, material roles, game textures, colors and opacity, the plate scale and
  collision, in game axes.
- **Budgets.** Those of every resource model ([ADR 0074](0074-resource-models.md)), with up to 128 nodes, extents within
  32 m of the model's origin and a col file of up to 1 MiB.
- **Authority.** The server treats a resource vehicle as its base for every gameplay rule: seat count, entry, health,
  damage, handling limits and every check it already makes for that base, with two exceptions that follow the model: a
  paintjob number must be one of the model's own paintjobs, and a tuning part also needs the model's tuning point or
  frame it goes on. The model changes the look and each client's local collision only. A client that could not load the
  model shows the base vehicle instead, so the vehicle exists and plays the same for everyone.
- **Lifetime.** When the resource stops, the server removes every vehicle of its models first, whichever resource
  created them, and then the models.
- **Import.** `import-model` names a game texture for every shared texture the given TXD files do not hold; puts plate
  points on the `carplate` quads of a model (on its `carpback` quads where a side has none) without drawing those quads
  and gives `carpback` materials the plate back role; makes a material a decal where SA Classic blends it and it is no
  window (a color with alpha below 255 in a texture other than `vehiclegeneric256` and `vehicleshatter128`, and the
  decal textures `vehiclepoldecals128` and `vehiclescratch64`), and of a texture with alpha only the triangles that
  cover texels with alpha of 240 or below; and takes a material as a light bar when a word of its texture's name is
  `elm` or begins with `siren`, or when `--siren <texture>` names it, splitting its triangles into the two halves by the
  side of the vehicle they lie on and adding the points `siren_l` and `siren_r` 0.1 m above the middle of each half when
  the model has none.

## Consequences

- Authors model vehicles in common tools with the frame names the game's vehicle modding has always used, and the game
  animates, damages and lights the result like its own vehicles. Any vehicle the game has can be restyled: a server's
  own police car keeps its siren, a helicopter its rotors and a tractor its hitch.
- Colors, dirt, lamps and glass come from the game's own vehicle materials, so a resource vehicle paints with the
  colors the server gives it. Converted SA Classic vehicles draw their lamps, grilles, tires, plates, lettering, badges,
  scratches and light bars as in SA Classic, and nothing of the game is in the resource or on the wire.
- A material that samples a tiny spot of a shared texture as a flat color draws what SA DE's version of the texture has
  at that spot, which can differ from SA Classic. Environment reflections of classic materials are not carried.
- Mods often keep a lamp's glass, a cutout or a texture's edge with alpha in the same image as solid parts: those parts
  draw solid as in SA Classic, and a material with both kinds of triangles becomes two glb materials. The triangles of
  a paint material that show its texture's alpha draw as a decal in the texture's own colors, without the paint.
- A light bar on a base without one stays unlit, drawn solid. A bar a mod draws in a shared interior texture is found
  only with `--siren`, and then the whole texture lights up; such a bar is best split into a texture of its own.
- A resource vehicle's paintjobs and tuning points are the author's: a server sets the same paintjob numbers and parts
  as on game vehicles, and the model decides which of them it carries and where they sit.
- A model's look and its base's handling are separate choices: a very different shape on a small car's handling drives
  like that car. Wheels and seats sit where the model's frames put them, and peds enter through the base vehicle's doors
  and seats.
