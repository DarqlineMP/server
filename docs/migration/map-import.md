# Importing a mapping

The server converts a finished SA:MP or MTA mapping into a [map document](../scripting/maps.md): the objects and the
building removals become entries of `maps/<name>.toml` in a resource, which the Studio opens and `dlmp.load_map`
places. Everything the import cannot carry over is listed with its line and the reason; nothing is dropped without a
word.

```sh
darqlinemp-server import-map <file> <resource> <map> [--interior <0..255>]
```

Run it in the server folder. `<file>` is a Pawn source or an MTA `.map` file: a file that starts with `<` is read as
XML, anything else as Pawn. The map is written to `resources/<resource>/maps/<map>.toml`; the command refuses to replace
a map that exists, and writes nothing when no line of the file can be imported. To edit the result in the Studio, import into the `map_editor` resource and open the map there; when
it is done, copy the saved file into the `maps/` folder of your game mode.

```text
$ darqlinemp-server import-map ~/mappings/garage.pwn map_editor garage
Wrote map_editor/maps/garage.toml: 214 objects, 12 building removals.
226 entries are shown in every interior in the source; they are placed in interior 0 (set another with --interior).
226 entries are shown in every virtual world in the source; the map shows them in the one world that dlmp.load_map is given.

Not imported:
  the model is one of 18631..19999, which SA DE does not have (3): line 40, 41, 57
  materials and text on objects are not imported (4): line 12, 14, 16, 18
  SA DE has no object with this model number (SA Classic LOD and animation models have none) (1): line 251

Imported with changes:
  the draw distance is capped at 1500 m (2): line 33, 34
```

## What is imported

| Source | Map entry |
|---|---|
| `CreateObject(model, x, y, z, rx, ry, rz, drawdistance)` | `object`; a draw distance above 0 becomes `stream_distance`, up to 1500 m |
| `CreateDynamicObject(model, x, y, z, rx, ry, rz, worldid, interiorid, playerid, streamdistance, drawdistance, ...)` | `object`; `interiorid` is the interior, `streamdistance` the `stream_distance` (`drawdistance` when it is missing); named arguments (`.interiorid = 3`) work |
| `RemoveBuildingForPlayer(playerid, model, x, y, z, radius)` | `building_removal`; model `-1` removes every model, up to 250 m |
| `<object model posX posY posZ rotX rotY rotZ interior scale id>` | `object`; `id` becomes the entry's `name` in the Studio |
| `<removeWorldObject model posX posY posZ radius interior>` | `building_removal`; `lodModel` is not needed, since SA DE has no LOD models |

Positions and rotations are copied as they are: both sources turn an object about Z, then X, then Y, in degrees, the same
way a map does. The import names the entries `o1`, `o2`, ... and `r1`, `r2`, ...

The import reads the source; it does not run it. Every argument it uses has to be a number literal: a line whose model,
position or rotation is a variable or an expression is not imported, and an optional argument that is not a literal
counts as its default. A call ends at its `;` or, since Pawn makes semicolons optional, at the end of its line. A file
may start with a UTF-8 byte order mark. The report lists every source line of each reason.

## What is left out

| Source | Why |
|---|---|
| Models 18631 to 19999 | SA:MP added them; SA DE does not have them. Replace them with game models in the Studio, or with [models of a resource](../adr/0074-resource-models.md) |
| A model that is not a SA DE object | SA DE has no LOD models (`lod...`) and no animation models of SA Classic; the other numbers below 18631 are the same as in SA Classic |
| Materials and text on objects (`SetObjectMaterial`, `SetDynamicObjectMaterialText`, ...) | the map's `materials` take colors and slots of game models, not texture names |
| Vehicles, pickups, 3D text labels, other MTA elements | outside the import; place them in the Studio |
| Objects of one player (`CreatePlayerObject`), `CreateDynamicObjectEx`, attachments | outside the import |
| Every other call of a Pawn statement | not part of a mapping |
| Positions outside the world, an interior out of 0..255, more than 65536 objects or 256 building removals | the map format's limits |

Some parts of a line are dropped while the entry is kept, and the report lists them under "Imported with changes":

- **Virtual world.** A map has no world of its own: `dlmp.load_map(name, { virtual_world = n })` places all of it in
  one. A line with a world of its own other than 0 is listed; entries shown in every world (`CreateObject`,
  `RemoveBuildingForPlayer`, `worldid` `-1`, `dimension="-1"`, `removeWorldObject`) are counted in the summary. Split a
  mapping that uses several worlds into several maps.
- **Every interior.** `CreateObject`, `RemoveBuildingForPlayer`, `interiorid` `-1` and `interior="-1"` show the entry in
  every interior. A map entry belongs to one interior, so these go to interior 0, or to the one given by `--interior`
  when the whole mapping is an interior.
- **Player and streamer area** of `CreateDynamicObject`: the object is shown to everyone.
- **MTA attributes**: `alpha`, `doublesided` and a scale that differs by axis. A scale that the
  model does not allow is dropped as well. `collisions="false"` becomes `collision = false`.
