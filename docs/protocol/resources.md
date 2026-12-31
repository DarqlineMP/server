# Resource files and views

Resources ship client files (HTML, scripts, styles, images, fonts, glTF models, audio) that the client downloads over HTTP and checks
against a manifest received in the game session, and open views: pages built from those files that receive JSON
snapshots from the resource and send named actions back. The design is in
[ADR 0049](../adr/0049-resource-client-files-and-views.md). Screens are pages of the same files that surfaces in the
world show in place of a texture ([ADR 0108](../adr/0108-pages-and-cameras-on-surfaces.md)): see
[ResourceScreens](#resourcescreens-0xc3).

## Resource client files

A resource declares the files of its views in `resource.toml` as the list `[client].files`. A path is segments of
`[a-z0-9_.-]` joined by `/`, 1..95 bytes, with no empty, `.` or `..` segment; the extension is one of `html`, `js`,
`css`, `json`, `png`, `jpg`, `webp`, `svg`, `woff2`, `ttf`, `glb`, `model`, `ifp`, `image`, or of an audio file: `mp3`,
`aac`, `m4a`, `wav`, `flac`, `wma`. A resource has up to 4096 files, each up to 4 MiB (an `image` file up to 8 MiB, an
audio file up to 16 MiB) and all together up to 256 MiB; up to 64 running resources have client files, with up to 16 384 files and
1 GiB together; the resource name is `[a-z0-9_-]`, 1..31 bytes. A violation refuses the resource's start. The server
reads and hashes the files when the resource starts; every start of a resource gets a `generation`, a counter
shared by the whole server process, and a reload gets a new one. A reload of the start's models
([ADR 0074](../adr/0074-resource-models.md)) keeps the generation and gives it a new manifest: see
[ResourceFiles](#resourcefiles-0x96).

An entry of `[client].files` that ends in `/` (`"ui/"`) is a folder: the server replaces it with every file under it,
at any depth, when the resource starts. The files of a folder follow the rules above, and one that breaks them refuses
the start; so does a folder with no files, and a file that is listed twice, by name or through a folder. The manifest
a client receives lists files only.

**HTTP.** The server serves the files over HTTP/1.1 on TCP port `client_files_port` from
[ServerHello (0x02)](connection.md#serverhello-0x02) (server configuration; by default the same number as the game
port), at the game server's address. A server that cannot listen on that TCP port does not start.

`GET /<resource>/manifest` returns the manifest of the running start of the resource: one 132-byte entry per file, in
the order of the start's files, `[u8 path[96]]` NUL-terminated, `[u32 size]`, `[u8 sha256[32]]`, with `Content-Type:
application/octet-stream`. No client file has this path, which has no extension.

`GET /<resource>/<path>` returns exactly the bytes whose hash the manifest declares: `200` with `Content-Type` by
extension, `Content-Length`, `Accept-Ranges: bytes`, `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`,
`Connection: close`. One request per connection. An unknown resource or path and a target with a query get `404`, a
method other than `GET` gets `405`, and a request that cannot be parsed (including a version other than `HTTP/1.1` or
`HTTP/1.0`) gets `400`.

| extension | `Content-Type` |
|---|---|
| `html` | `text/html; charset=utf-8` |
| `js` | `text/javascript; charset=utf-8` |
| `css` | `text/css; charset=utf-8` |
| `json` | `application/json` |
| `png` | `image/png` |
| `jpg` | `image/jpeg` |
| `webp` | `image/webp` |
| `svg` | `image/svg+xml` |
| `woff2` | `font/woff2` |
| `ttf` | `font/ttf` |
| `glb` | `model/gltf-binary` |
| `model` | `application/octet-stream` |
| `ifp` | `application/octet-stream` |
| `image` | `application/octet-stream` |
| `mp3` | `audio/mpeg` |
| `aac` | `audio/aac` |
| `m4a` | `audio/mp4` |
| `wav` | `audio/wav` |
| `flac` | `audio/flac` |
| `wma` | `audio/x-ms-wma` |

- `Range` is accepted only as a single header of the form `bytes=N-` with `N` below the file size: the answer is `206`
  with `Content-Range: bytes N-<size-1>/<size>` and the bytes from `N`. Any other `Range` (beyond the size, with an end
  of range, several ranges, garbage, a repeated header) gets `416` with `Content-Range: bytes */<size>`.
- Limits (an IPv6 address counts as its /64):
  - The request head is at most 4 KiB and must arrive within 3 s. At most 1024 connections wait for their head at once,
    8 per address; a connection past that is closed without an answer. On a port shared with the
    [control channel](control-channel.md), these count from the connection's first byte, which has its own limits there.
  - Once its head is in, a request is served in one of 256 slots, at most 4 per address. An address opens at most 64 new
    connections at once and then 64 per second. A request over the slots or over its address's rate gets `503` with
    `Retry-After: 2`; until that answer is written, the connection keeps its place among those waiting. An address
    over its rate gets at most 16 such answers at once and then 4 per second; a connection past them is closed without
    an answer. The server counts the rates of up to 4096 addresses; while that table is full, a new address is not
    limited by rate.
  - A peer that does not read 16 KiB of the response for 10 s is cut off, and the whole response must finish within
    10 s plus its length at 64 KiB/s. A response that does not finish costs its address the time it held the slot,
    less its bytes at 64 KiB/s and never less than a stall, at 16 new connections a second: an address that stalls its
    downloads is not admitted for as long as it held the slots.

**Downloads.** The client trusts only what the game session announces: it fetches the manifest first and uses it only
when its size and SHA-256 are the announced ones, its entries are the announced count and keep the rules of a resource
(paths, sizes, no path twice), and it checks the size and SHA-256 of every file before using it; the HTTP source is
untrusted. A manifest that breaks a rule fails the resource start with reason `integrity`. The client:

- takes the download endpoint only from an accepted `ServerHello`: the IP is the game session's address, the port is
  `client_files_port`; it downloads nothing before that or after the session ends, and a new connection replaces the
  endpoint entirely;
- holds at most 64 manifests at once, whole, announced or refused, with at most 16 384 file entries among them,
  counted from the announce: a new manifest past either limit is dropped and the ones held stay; a manifest whose
  files would take the distinct files of the whole manifests past 1 GiB is refused with reason `download`; a refused
  manifest keeps only its status and gives up its place to a new one; the end of the session frees them all;
- caches files and manifests by hash, separately for each server identity key, within 2 GiB for all servers: a file
  another server sent is downloaded again; downloads up to 2 files at once, a manifest before any file, then first
  from the resource start with fewer downloads left; one hash is one download;
- streams a file into `<hash>.part` with an incremental SHA-256 and renames it to `<hash>` only after the hash matches;
  an interrupted download resumes with `Range: bytes=<received>-`, including in a later session;
- accepts `200` only with a `Content-Length` (when present) equal to the manifest size, and `206` only in answer to its
  own `Range` with a `Content-Range` from its offset to the manifest size; a byte past the size breaks the download;
- times out on lack of progress (connect 5 s, receive 15 s), not on the total response time;
- retries a transient failure (no connection, a broken connection, a timeout, any status other than `200`, `206`,
  `503`) with exponential backoff of 1..30 s plus jitter, and a `503` after its `Retry-After` (up to 60 s) plus jitter
  of up to the same amount; meanwhile the resource start stays `Pending`;
- marks the resource start `Failed` with reason `download` after 8 consecutive failures without a new byte, after
  10 min of `503` without progress, or on a full disk or a failed cache write; with reason `integrity` on a size or hash
  mismatch of a file downloaded from the start;
- fetches a resource start that failed with reason `download` again every 60 s while the session lasts, from its
  manifest on; the start stays `Failed` until all of its files are here, and then its files are used as if it had not
  failed;
- aborts a download at once (by closing the HTTP request) at the end of the session, on a new endpoint, on a new
  `generation` and on the removal of the resource.

## Model files

A resource's object models ([ADR 0074](../adr/0074-resource-models.md)) reach clients as client files of the resource:
the server compiles each model when the resource starts and adds its model file to the manifest at
`_models/<model name>.model`. [ResourceModels (0xB4)](#resourcemodels-0xb4) tells which file is which model.

A client loads a model when an object of it is shown to it, and unloads it when no object has stood as it for 30 s.
A model names its images by the SHA-256 of their [image files](#image-files), which are client files of the same start.
The images of the models a client holds loaded, of every kind (object, [vehicle](#vehicle-model-files) and
[ped](#ped-model-files) models), and the images of [textures](#resourcetextures-0xb5) and
[entity textures](#resourceimages-0xba) stay within 268 435 456 bytes of image data together, an image file counting
its size less its 20-byte header, and once however many of them name it: a model that does not fit waits until models
of any kind that nothing uses go, longest unused first, and its objects, vehicles or peds wait with it. A client loads
an image file once, by its SHA-256, for every model, texture and entity texture of any start that names it, and lets it
go with the last of them.

A client tries a model of any kind, a clothing item, a texture or an entity texture that failed to load again 2 s later,
doubling the wait after each failure in a row up to 60 s, while something shown uses it. A model or image file that
breaks a rule below is not tried again until a [reload](#resourcefiles-0x96) replaces it.

A model file is little-endian, in game axes (Z up) and meters. Header, 36 bytes:

```
[u8  magic[4] = "DLMM"]
[u32 version = 9]
[u16 vertices]           // 1..65535
[u16 triangles]          // 1..65535
[u8  materials]          // 1..64
[u8  images]             // 0..32
[u16 spheres]            // 0..1024
[u16 boxes]              // 0..1024
[u16 collision_vertices] // 0..65535
[u16 collision_triangles]// 0..65535
[u8  hour_on]            // 0..23, and hour_off another hour; both 0xFF: drawn all day
[u8  hour_off]
[u8  parts]              // 0..16 moving parts
[u8  pieces]             // 0..32 pieces
[u16 keys]               // 0..4096 keys of all parts; 0 without parts
[f32 seconds]            // the parts' loop, (0, 600]; 0 without parts
[u8  levels]             // 0..3 levels of detail
[u8  reserved[3] = 0]
```

Then, in this order and with no padding:

| Section | Entry | Bytes |
|---|---|---|
| vertices | `f32 x, y, z, u, v` (`v = 0` is the top row of an image), then the vertex's [frame](#vertex-frames) | 34 |
| triangles | `u16 a, b, c` (counter-clockwise seen from outside), `u8 material`, `u8 group` | 8 |
| materials | see [Materials](#materials) | 48 |
| material names | `u8 name[64]`, in material order: see [Material names](#material-names) | 64 |
| images | `u8 sha256[32]`: the image file the model's image is | 32 |
| spheres | `f32 x, y, z, radius`, `u8 surface`, `u8 0[3]` | 20 |
| boxes | `f32 min x, y, z, max x, y, z`, `u8 surface`, `u8 0[3]` | 28 |
| collision vertices | `f32 x, y, z` | 12 |
| collision triangles | `u16 a, b, c` (clockwise seen from outside, as in COL files: the face's normal is (c − a) × (b − a)), `u8 surface`, `u8 0` | 8 |
| parts | see [Moving parts](#moving-parts) | 92 |
| keys | see [Moving parts](#moving-parts) | 24 |
| pieces | `f32 rotation[4]` (unit quaternion x, y, z, w), `f32 translation[3]`: where the piece's own space stands on the model | 28 |
| levels | see [Levels of detail](#levels-of-detail) | |

The file ends with the last level, or the last piece without levels, and is up to 4 MiB, like any client file: a model whose file would be larger
refuses the resource's start. Every point, sphere and box lies within 255.99 m of the origin on each axis, a
sphere's radius is 0 or more, and `surface` is a surface of the game, 0..178 (the
[catalog of surfaces](../catalog/surfaces.md) numbers them). Each way materials sample a glb image is an image of its own, of the kind
its use needs: color (`base_image`, `emissive_image`) or data (`packed_image`) or a normal map (`normal_image`). The
images of one model have up to 33 554 432 bytes of image data together. The client refuses a model file that breaks
any rule above or indexes past a section, or whose image is not in the start's manifest or breaks a rule of an image
file, and then does not create objects of that model.

A triangle's `group` says which look draws it ([ADR 0083](../adr/0083-breakable-timed-animated-resource-models.md)):
0 the intact model, 1..`parts` the moving part of that number, whose vertices stand in the part's own space, and
`0xFF` the broken look, drawn instead of the rest once the object is broken, and `0x80` + i the piece i
([ADR 0083](../adr/0083-breakable-timed-animated-resource-models.md)), whose vertices stand in the piece's own space and which is
drawn only while it flies after the object breaks. The intact model has triangles of group 0, and every part and every
piece has triangles. A client draws a model with hours only while its game clock is at or past `hour_on` and
before `hour_off`, wrapping through midnight; its objects collide all day.

### Levels of detail

A level of detail ([ADR 0074](../adr/0074-resource-models.md)) is a coarser mesh of the intact look,
group 0, in the model's space and materials, which a client draws in its place from a distance on. Levels follow the
pieces, finest first, each laid out as:

```
[u16 vertices]           // 1..65535
[u16 triangles]          // 1..65535
[f32 distance]           // meters from which the level draws: above the previous level's, or above 0 for the first
```

then its vertices and triangles, as in the model's own sections: a vertex is 34 bytes with its
[frame](#vertex-frames), and a triangle is `u16 a, b, c`, `u8 material`, `u8 group = 0`, indexing the level's own
vertices and the model's materials. A level's points follow the rules of the model's points.

A client draws the level whose distance the camera is past, for an object at its size and the game's camera on foot,
whatever the player's draw distance setting; a narrower view, such as aiming, keeps a finer level farther out. The
broken look, the moving parts and the pieces draw at full detail. The client refuses a file whose level breaks a rule
above. [Vehicle](#vehicle-model-files) and [ped](#ped-model-files) model files carry levels the same way, in their own
layouts.

### Vertex frames

Each vertex of an object, vehicle or ped model file carries its unit normal and its tangent, which a normal map is
drawn against, as seven `i16` snorm values (value / 32767):

```
[i16 normal[3]]   // x, y, z: unit length
[i16 tangent[3]]  // x, y, z: unit length, square to the normal
[i16 sign]        // 32767 or -32767
```

The bitangent is `cross(normal, tangent) * sign / 32767` and runs toward the top row of an image, as +Y of a glTF normal
map. The server takes the glb's `NORMAL` and `TANGENT`, turned with their node; a vertex whose normal is missing or no
direction takes the area-weighted normal of the triangles around it. The primitives of a mesh without tangents, or
without normals, take MikkTSpace tangents computed over all of them together, as Blender bakes a mesh across its
materials, in the mesh's own space before its node's transform (a ped's in its rest pose) and with `1 - v` (texture
coordinates with V up, as Blender bakes against). MikkTSpace splits apart the triangles around a vertex whose tangents
or bitangents point opposite ways to within 32-bit float rounding; where more than 64 triangles around a vertex would
share its tangent, the server does not, since that split takes time with the square of the triangles, and such
triangles there share one tangent. A vertex whose corners take different tangents is written once for each.
The client refuses a file with a normal or tangent whose squared length is 0.001 or more from 1, a tangent whose dot
product with the normal is 0.001 or more from 0, or a sign of another value, and draws the frames as they are.

### Moving parts

A part, 92 bytes:

```
[f32 parent[12]]      // columns x, y, z and translation: where the part's pose stands on the model
[f32 translation[3]]  // the part's pose where no key sets the channel
[f32 rotation[4]]     // unit quaternion x, y, z, w
[f32 scale[3]]
[u16 first_key]       // the part's keys follow the previous part's
[u16 key_count]       // 1..keys
```

A key, 24 bytes:

```
[f32 time]            // seconds into the loop, 0..seconds
[u8  channel]         // 0 translation, 1 rotation, 2 scale
[u8  step]            // 0 linear (a rotation by slerp), 1 held until the next key
[u16 reserved = 0]
[f32 value[4]]        // a translation or a scale (the fourth 0), or a unit quaternion x, y, z, w
```

A part's keys are sorted by channel, then by time. At a time of the loop a part stands at `parent` times its
translation, rotation and scale; each channel takes the value its keys give around that time, the first key's before
the first and the last key's after the last. Translations and scales stay within 255.99 m. Each client plays the loop
from when it shows the object.

### Materials

A material follows the glTF 2.0 metallic-roughness model:

```
[f32 base_color[4]]   // linear RGBA, 0..1
[f32 metallic]        // 0..1
[f32 roughness]       // 0..1
[f32 emissive[3]]     // linear RGB, 0..1000
[f32 alpha_cutoff]    // 0..1, used by mode 1
[u8  mode]            // 0 opaque, 1 mask (cut out below alpha_cutoff), 2 blend (translucent)
[u8  flags]           // bit 0: double-sided; other bits 0
[u8  base_image]      // index into the images, 0xFF: none
[u8  packed_image]
[u8  normal_image]
[u8  emissive_image]
[u8  reserved[2] = 0]
```

| Image | Meaning |
|---|---|
| `base_image` | Color (sRGB) and alpha, times `base_color` |
| `packed_image` | Linear data: metallic in red and roughness in green, times `metallic` and `roughness`; specular level in blue, where 255 is the level of a glTF dielectric; alpha unused |
| `normal_image` | Tangent-space normal map, linear, with +X along +U and +Y toward the top row of the image, as in glTF |
| `emissive_image` | Emission color (sRGB), times `emissive` |

A material without a packed image draws with the factors alone, and so does a translucent material that does not
emit; the server sends it no packed image. A material in mode 1 with `alpha_cutoff` 0 draws as an opaque one. A client
draws emission lit by the base color, draws masked and translucent materials from both sides, and draws an opaque
emissive material from the front only. A normal image is drawn against the [vertex frames](#vertex-frames).

### Material names

Every model file, object, [vehicle](#vehicle-model-files) and [ped](#ped-model-files), names its materials after them,
in material order: `u8 name[64]`, the glb material's name, 1..63 bytes of UTF-8 without control characters,
NUL-padded; all zeros for a material without a name or with one that breaks this rule. An
[entity texture](world.md#entitytextures-0xb9) names a material by it. The client refuses a file whose name breaks the
rule.

## Image files

Every image of a model, a [texture](#resourcetextures-0xb5) and an [entity texture](#resourceimages-0xba) reaches
clients as an image file ([ADR 0074](../adr/0074-resource-models.md)), a client file of the start at
`_images/<SHA-256 of the file in hex>.image`. The server compiles it from the author's PNG or JPEG when the resource
starts: it decodes the image (a PNG of 16 bits a channel comes down to 8), resamples a side that is not a multiple of 4
up to the next one, builds every mip level down to 1 x 1, averaging color in linear light weighted by alpha and
renormalizing normals, and compresses each level. The same pixels compiled the same way are one file, whichever PNG or
JPEG and whichever models they came from; a color image without a transparent pixel is the file of an opaque one. A
file is up to 8 MiB.

The file is little-endian. Header, 20 bytes:

```
[u8  magic[4] = "DLMI"]
[u32 version = 1]
[u8  format]             // 1 BC7, 2 BC5
[u8  flags]              // bit 0: sRGB color (BC7 only); other bits 0
[u8  mips]               // floor(log2(max(width, height))) + 1: every level down to 1 x 1
[u8  reserved = 0]
[u16 width]              // 4..2048, a multiple of 4
[u16 height]             // 4..2048, a multiple of 4
[u8  reserved[4] = 0]
```

Then the levels from the largest: level i is `max(1, width >> i)` by `max(1, height >> i)` pixels in blocks of 4 x 4
pixels and 16 bytes, `ceil(w / 4) * ceil(h / 4)` blocks row after row, a block past the edge holding the edge's pixels
again. The file ends with the last level.

| Use | `format` | `flags` |
|---|---|---|
| Color: `base_image`, `emissive_image`, a texture, an entity texture, a vehicle model's image and paintjob | 1 (BC7) | 1 |
| Data: `packed_image` | 1 (BC7) | 0 |
| Normal map: `normal_image`, X in red and Y in green | 2 (BC5) | 0 |

The color images of vehicle and ped models are opaque: the server drops their alpha. The client refuses an image
file that breaks a rule above or whose format and flags are not the ones the table gives for the way it is named, and a
model whose material samples one image two ways; what then draws in its place is given where the file is named.

## Vehicle model files

A resource's vehicle models ([ADR 0079](../adr/0079-resource-vehicles.md)) reach clients the same way, at the same path
`_models/<model name>.model`: a model whose base in [ResourceModels (0xB4)](#resourcemodels-0xb4) is a vehicle model of
the game is a vehicle model. A client loads one when a vehicle of it is shown and creates the vehicle once the
resource's files have arrived and the model's images fit the budget of [Model files](#model-files); when the file did
not arrive or breaks a rule below, the client shows the base in its place, until a later try loads the model. The
vehicle plays as its base everywhere: seats, handling, health, damage and sounds are the base's. A model whose base is a
train carriage (569, 570, 590) replaces it: a client refuses one that does not, and creates the carriages of a
[train](vehicles.md) as the model once it has loaded.

The file is little-endian, in game axes (Z up) and meters. Header, 36 bytes:

```
[u8  magic[4] = "DLMV"]
[u32 version = 10]
[u16 vertices]           // 1..65535
[u16 triangles]          // 1..65535
[u8  frames]             // 1..128
[u8  materials]          // 1..64
[u16 spheres]            // 1..128
[u16 boxes]              // 0..1024
[u16 collision_vertices] // 0..65535
[u16 collision_triangles]// 0..65535
[u8  images]             // 0..32
[u8  paintjobs]          // 0..3
[f32 plate_scale[2]]     // the number plate's text, width and height: 0.1..10 with a plate point, 0 without
[u8  levels]             // 0..3 levels of detail
[u8  reserved[3] = 0]
```

A vehicle collides with the world by its spheres, so a vehicle model file has at least one; its boxes and triangles
only stop what hits it.

Then, in this order and with no padding:

| Section | Entry | Bytes |
|---|---|---|
| frames | `u8 name[24]` (NUL-terminated), `u8 parent` (an earlier frame, `0xFF`: none), `u8 0[3]`, `f32 x, y, z` (where the frame stands on the model), `f32 x, y, z, w` (its turn on the model, a unit quaternion: identity but for a plate point) | 56 |
| vertices | `f32 x, y, z, u, v` (`v = 0` is the top row of an image), then the vertex's [frame](#vertex-frames) | 34 |
| triangles | `u16 a, b, c` (counter-clockwise seen from outside), `u8 frame`, `u8 material` | 8 |
| materials | `u8 role`, `u8 image` (index into the images, `0xFF`: none), `u8 game_texture` (see below, `0xFF`: none), `u8 alpha` (the opacity of a role 10 material, 0..255; 255 for the others), `f32 r, g, b` (the color of a role 0 or 10 material, linear, 0..1; 1 for the others) | 16 |
| material names | `u8 name[64]`, in material order: see [Material names](#material-names) | 64 |
| paintjobs | `u8 image`, in paintjob order | 1 |
| images | `u8 sha256[32]`: the [image file](#image-files) the model's image is | 32 |
| spheres | `f32 x, y, z, radius`, `u8 surface`, `u8 piece`, `u8 0[2]` | 20 |
| boxes | `f32 min_x, min_y, min_z, max_x, max_y, max_z`, `u8 surface`, `u8 piece`, `u8 0[2]` | 28 |
| collision vertices, collision triangles | as in a [model file](#model-files) | |
| levels | see below | |

`piece` is the part of the vehicle a hit on the sphere or box damages, as the game's collision files mark it: 0 none, 1
bonnet, 2 boot, 3 front bumper, 4 rear bumper, 5 front left door, 6 front right door, 7 rear left door, 8 rear right door,
9 front left wing, 10 front right wing, 11..18 the game's other parts and wheels, 19 the windscreen. The client refuses a
file with a `piece` above 19 or a `surface` above 178.

A frame name is one of the frames of the kind of the model's base: a part, which carries triangles and moves them
(`chassis`, the body, is a part of every kind); a damageable part, whose triangles hang on its children `<part>_ok`
(intact) and `<part>_dam` (damaged); or a point, which no triangle names. Each name appears once, the kind's required
frames are there, and a damageable part has its `_ok` child. A triangle moves with its frame: a wheel turns and steers,
a door opens, a rotor spins, a damaged look shows when the part breaks.

| Kind (bases) | Required | Other parts | Damageable parts | Points |
|---|---|---|---|---|
| Car (cars, the RC Bandit, Tiger and Cam) | `chassis`, `wheel_lf`, `wheel_rf`, `wheel_lb`, `wheel_rb` | `wheel_lm`, `wheel_rm`, `misc_a` … `misc_e`, `extra1` … `extra6`, `exhaust_ok` | `door_lf`, `door_rf`, `door_lr`, `door_rr`, `bonnet`, `boot`, `bump_front`, `bump_rear`, `wing_lf`, `wing_rf`, `windscreen` | car points and tuning points |
| Monster truck (444, 556, 557, 573, 406) | as a car | `wheel_lm`, `wheel_rm`, `transmission_f`, `transmission_r`, `loadbay`, `misc_a`, extras | as a car | car points |
| Quad (471) | as a car | `wheel_lm`, `wheel_rm`, `body_front`, `body_rear`, `suspension_lf`, `suspension_rf`, `rear_axle`, `handlebars`, `misc_a`, `misc_b`, extras | the four doors | car points |
| Helicopter (helicopters, the RC Raider and Goblin) | `chassis`, `static_rotor`, `moving_rotor` | the six wheels, `static_rotor2`, `moving_rotor2`, `rudder`, `elevators`, `misc_a` … `misc_d`, extras | the four doors | `ped_frontseat`, `ped_backseat`, `headlights`, `taillights`, `headlights2`, `taillights2`, `exhaust`, `engine`, `petrolcap`, `hookup`, `ped_arm`, `miscpos_a` … `miscpos_d`, `omni01` … `omni04`, `driver_frontseat` |
| Plane (planes, the Vortex, the RC Baron) | `chassis` | the six wheels, `static_prop`, `moving_prop`, `static_prop2`, `moving_prop2`, `rudder`, `elevator_l`, `elevator_r`, `aileron_l`, `aileron_r`, `gear_l`, `gear_r`, `misc_a`, `misc_b`, extras | the four doors | `ped_frontseat`, `ped_backseat`, `headlights`, `taillights`, `headlights2`, `taillights2`, `exhaust`, `engine`, `petrolcap`, `aileron_pos`, `elevator_pos`, `rudder_pos`, `wingtip_pos`, `miscpos_a`, `miscpos_b`, `omni01` … `omni04`, `driver_frontseat` |
| Boat | `chassis` | `boat_moving`, `boat_moving_hi`, `boat_rudder_hi`, `boat_flap_left`, `boat_flap_right`, `boat_rearflap_left`, `boat_rearflap_right`, `static_prop`, `moving_prop`, `static_prop2`, `moving_prop2`, `windscreen_hi_ok`, extras | — | `ped_frontseat`, `boat_lights`, `omni01` … `omni04`, `driver_frontseat` |
| Train (engines) | `chassis` | `wheel_lf1` … `wheel_lf3`, `wheel_rf1` … `wheel_rf3`, `wheel_lb1` … `wheel_lb3`, `wheel_rb1` … `wheel_rb3`, `bogie_front`, `bogie_rear` | `door_lf`, `door_rf` | `ped_frontseat`, `ped_backseat`, `headlights`, `taillights`, `headlights2`, `taillights2`, `exhaust`, `engine`, `ped_left_entry`, `ped_mid_entry`, `ped_right_entry` |
| Bike | `chassis`, `forks_front`, `forks_rear`, `handlebars`, `wheel_front`, `wheel_rear` | `mudguard`, `misc_a`, `misc_b`, extras | — | bike points |
| Bicycle | `chassis`, `forks_front`, `handlebars`, `wheel_front`, `wheel_rear` | `forks_rear`, `chainset`, `pedal_l`, `pedal_r`, extras | — | bike points |
| Trailer | as a car | `wheel_lm`, `wheel_rm`, `misc_a` … `misc_c`, extras | as a car | car points |

Car points are `ped_frontseat`, `ped_backseat`, `headlights`, `taillights`, `headlights2`, `taillights2`, `exhaust`,
`engine`, `petrolcap`, `hookup`, `ped_arm`, `miscpos_a` … `miscpos_d`, `siren_l`, `siren_r`, `dashlight`, `domelight`,
`driver_frontseat` and `ped_hoodseat`; bike points are `ped_frontseat`, `ped_backseat`, `headlights`, `taillights`,
`headlights2`, `taillights2`, `exhaust`, `engine`, `petrolcap`, `hookup`, `bargrip`, `miscpos_a`, `miscpos_b`,
`siren_l`, `siren_r`, `dashlight`, `driver_frontseat`, `left_handle` and `right_handle`. Tuning points are where a
car's tuning parts go: `ug_bonnet`, `ug_bonnet_left`, `ug_bonnet_right`, `ug_spoiler`, `ug_wing_left`, `ug_wing_right`,
`ug_frontbullbar`, `ug_backbullbar`, `ug_lights`, `ug_roof` and `ug_nitro`. The kind of each base is the game's own;
the server knows it for every vehicle model `400..611`. The extras `extra1` … `extra6` are the model's alternative parts
([`VehicleSync`](vehicles.md#vehiclesync-0x36) §Extras), numbered from `extra1` without a gap: the game shows extra *n*
only while a model has *n* extras.

Every kind may also have the plate points `plate` and `plate_front`, where the game draws the vehicle's number plate text
reading to the rear and to the front, and `plate_dam` and `plate_front_dam`, which belong on the damaged look of a part.
A plate point's turn tilts its text: with none, the text of `plate` stands upright reading along +X and faces -Y, and
the text of `plate_front` faces +Y. `plate_scale` sizes the text of every plate of the model: at 1 it is 0.2625 m wide
and 0.0558 m high, as the game draws 8 characters.

| `role` | Drawn as |
|---|---|
| 0 | the generic body material |
| 1, 2 | the vehicle's first and second color |
| 3 | window glass |
| 4, 5, 6, 7 | the front left, front right, rear left and rear right lamp |
| 8 | chrome |
| 9 | the back of the number plate, which shows the design of the plate's city |
| 10 | a decal: translucent over what is behind it, with the opacity `alpha` times the alpha of its image |
| 11 | cracked window glass |
| 12, 13 | the left (-X) and right half of a light bar: solid, and while the vehicle's siren lights are on glowing and flashing in its image's colors, the right half in turn with the left |

A material of role 0, 1, 2, 10, 12 or 13 may name an image or one of the game's shared vehicle textures, not both: the
material draws it in place of the game material's own, on a role 0, 10, 12 or 13 material multiplied by its color and
on the paint colors by the vehicle's color. A role 0, 10, 12 or 13 material without either draws its color alone. A material of another role
names neither.

| `game_texture` | Texture |
|---|---|
| 0 | `vehiclegeneric256` |
| 1 | `vehiclegrunge256` |
| 2 | `vehiclelights128` |
| 3 | `vehiclelightson128` |
| 4 | `vehicletyres128` |
| 5 | `vehicledash32` |
| 6 | `vehiclesteering128` |
| 7 | `vehiclepoldecals128` |
| 8 | `vehiclescratch64` |

A role 0 material in a game texture draws with the game's own material of that texture, which gives it the game's
relief, metal and roughness; the game's material of the texture in the material's color, where the game has one. A paintjob is an image that
covers every material of role 1 while the vehicle carries it, as the game's paintjobs do; the materials of role 1 of a
model with paintjobs name the same image and game texture, or none. Every image is an opaque color image but the image of a decal, which keeps its alpha, and the images of one model
have up to 33 554 432 bytes of image data together.

A level of detail ([ADR 0074](../adr/0074-resource-models.md)) is the whole vehicle again, coarser,
which a client draws in place of the full mesh from a distance on, as in a [model file](#levels-of-detail): each level
is `[u16 vertices]`, `[u16 triangles]` (1..65535 each) and `[f32 distance]` (above the previous level's, or above 0),
then its vertices and triangles laid out as the file's own, on the file's frames and in its materials. A triangle of a
level names a frame that is not a point. A part, its damaged look and the wheels move, open and break at every level as
they do at full detail.

Every point, frame, sphere and box lies within 32 m of the origin on each axis. The file ends with the last level, or
the collision without levels, and is up to 4 MiB, like any client file. The client refuses a file that breaks any rule
above, indexes past a section or names an image file that is not in the start's manifest or breaks a rule of an image
file; it checks the frame names against the frames of all kinds together and requires `chassis`, while the server checks
them against the base's kind.

## Ped model files

A resource's ped models ([ADR 0080](../adr/0080-resource-peds.md)) reach clients the same way, at the same path
`_models/<model name>.model`: a model whose base in [ResourceModels (0xB4)](#resourcemodels-0xb4) is a skin of the game
(1..311) is a ped model. A client loads one when a player or an actor wearing it is shown and the model's images fit the
budget of [Model files](#model-files); until then the ped keeps the look it had. When the file did not arrive or breaks a rule below, the client dresses the ped in the base. The ped plays
as its base everywhere: voice, walking style, gender and stats are the base's.

The file is little-endian, in game axes (Z up) and meters. Header, 24 bytes:

```
[u8  magic[4] = "DLMS"]
[u32 version = 7]
[u16 vertices]           // 1..65535
[u16 triangles]          // 1..65535
[u8  bones = 32]
[u8  materials]          // 1..64
[u8  images]             // 0..32
[u8  sockets]            // 0..42
[u8  levels]             // 0..3 levels of detail
[u8  reserved[7] = 0]
```

Then, in this order and with no padding:

| Section | Entry | Bytes |
|---|---|---|
| bones | `f32 x, y, z` (where the bone stands on its parent, in the parent's axes), `f32 x, y, z, w` (its turn on the parent, a unit quaternion) | 28 |
| sockets | `u16 model`, `f32 x, y, z` (where the model sits on `R_Hand`, in its axes), `f32 x, y, z, w` (its turn on `R_Hand`, a unit quaternion) | 30 |
| vertices | `f32 x, y, z`, `f32 u, v` (`v = 0` is the top row of an image), the vertex's [frame](#vertex-frames) in the rest pose, `u8 bone[4]`, `u8 weight[4]` (summing to 255) | 42 |
| triangles | `u16 a, b, c` (counter-clockwise seen from outside), `u8 material`, `u8 0` | 8 |
| materials | as in a [model file](#materials); `flags` bit 1: the game's skin shading instead of the clothing shading | 48 |
| material names | `u8 name[64]`, in material order: see [Material names](#material-names) | 64 |
| images | `u8 sha256[32]`: the [image file](#image-files) the model's image is | 32 |
| levels | see below | |

The bones are the game's ped bones in this order, each under the one in brackets: `Root`, `Pelvis` (`Root`), `Spine`
(`Pelvis`), `Spine1` (`Spine`), `Neck` (`Spine1`), `Head` (`Neck`), `Jaw`, `L_Brow`, `R_Brow` (`Head`),
`Bip01_L_Clavicle` (`Neck`), `L_UpperArm`, `L_ForeArm`, `L_Hand`, `L_Finger`, `L_Finger01` (each under the one
before), `Bip01_R_Clavicle` (`Neck`), `R_UpperArm`, `R_ForeArm`, `R_Hand`, `R_Finger`, `R_Finger01` (each under the one
before), `L_breast`, `R_breast` (`Spine1`), `Belly` (`Spine`), `L_Thigh` (`Pelvis`), `L_Calf`, `L_Foot`, `L_Toe0`
(each under the one before), `R_Thigh` (`Pelvis`), `R_Calf`, `R_Foot`, `R_Toe0` (each under the one before). The bones
pose the model at rest; a vertex follows the bones it names by their weights, and a weight of 0 names no bone. A socket
seats the model of a weapon in the right hand: while the ped holds that weapon, its model sits at the socket's pose on
`R_Hand`. `model` is the model of one of the game's weapons 1 to 45 (321..326, 331, 333..339, 341..344, 346..353,
355..369 or 372), each in at most one socket; a clothing item's file has no sockets. Every point, and every socket's
place on `R_Hand`, lies within 2 m of the origin on each axis, and images keep the rules of a model file. The client
draws every material opaque and does not draw emission.

A level of detail ([ADR 0074](../adr/0074-resource-models.md)) is a coarser mesh of the ped on the same
bones and in its materials, which a client draws in place of the full mesh from a distance on, as in a
[model file](#levels-of-detail): each level is `[u16 vertices]`, `[u16 triangles]` (1..65535 each) and
`[f32 distance]` (above the previous level's, or above 0), then its vertices and triangles laid out as the file's own. The ped animates, holds
its weapons and takes hits on its body parts by its bones at every level. A clothing item's file has no levels. The file
ends with the last level, or the last image without levels, and is up to 4 MiB, like any client file. The client refuses
a file that breaks any rule above or indexes past a section, or whose image is not in the start's manifest or breaks a
rule of an image file.

## Clothing item files

A resource's clothing items of the player character ([ADR 0086](../adr/0086-cj-clothing.md)) reach clients the same
way, at `_clothes/<item name>.model`, in the [ped model file](#ped-model-files) format: a mesh skinned to the game's ped
bones. [ResourceClothes (0xB8)](#resourceclothes-0xb8) tells which file is which item and the body slot it is worn on.
A client loads an item when a player or an actor shown to it is to wear it, within the budget of
[Model files](#model-files), and unloads it when no player or actor has worn it for 30 s, or with the run's
[ResourceRemove](#resourceremove-0x97). The item replaces the
mesh of its body slot. Until it has loaded, and when its file did not arrive or breaks a rule, the slot shows its item
of the default outfit ([PlayerClothes](player.md#playerclothes-0xb7)).

## Animation block files

A resource's animation blocks ([ADR 0088](../adr/0088-resource-animations.md)) reach clients the same way, at
`_animations/<block name>.ifp`: the IFP file of version ANP3 as `resource.toml` gives it, checked by the server when the
resource starts. [ResourceAnimations (0xBB)](#resourceanimations-0xbb) tells which file is which block. A client loads
every block of a run once the run's files have arrived and checks the file before it does; a block whose file did not
arrive or breaks a rule plays nothing on that client. A client tries a block whose file did not arrive or was not read
again, at the intervals of [Model files](#model-files); animations of it wait until it loads. The client numbers the
clips of a block in the order of the file, as [AnimationReplacements](world.md#animationreplacements-0xbc) names them.
The run's [ResourceRemove](#resourceremove-0x97) unloads the blocks: the players and actors that play their clips get
the game's clips back. A later block of up to as many clips takes the room of one that went, as the client's tables of
blocks and clips are shared with the game's and never shrink.

## Packets

### ResourceFiles (0x96)

The manifest of client files of one resource start, by its hash. Server → Client, reliable event lane, critical. A new
connection receives one for every running resource with client files right after
[ServerHello (0x02)](connection.md#serverhello-0x02); everyone else receives it when the resource starts. A new
`generation` of the same name replaces the manifest. A start whose client part is camera screens alone
([ResourceScreens](#resourcescreens-0xc3)) has no files and no ResourceFiles.

```
[u8  packet_id = 0x96]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u16 files]            // 1..4096 files in the manifest
[u32 size]             // bytes of the manifest: files * 132
[u8  sha256[32]]       // of the manifest
```

Total: 79 bytes. The client fetches the manifest from `GET /<name>/manifest`
([Resource client files](#resource-client-files)) and uses it only when it matches `size` and `sha256` and holds
`files` entries. The decoder rejects a bad name, `files` outside 1..4096 and a `size` other than `files * 132`.

A ResourceFiles of the same `name` and `generation` as the running start, with another `size` or `sha256`, is a
reload of the start's models ([ADR 0074](../adr/0074-resource-models.md)). Every file of the manifest before
it keeps its index in the new one, and so does its path, but for an image file that only the start's models named:
the file of a model holds the reloaded model, an image file takes the place of one no model names any more or goes at
the end. Nothing else of the start is announced again: its [ResourceScreens](#resourcescreens-0xc3),
[ResourceModels](#resourcemodels-0xb4), [ResourceTextures](#resourcetextures-0xb5),
[ResourceClothes](#resourceclothes-0xb8), [ResourceImages](#resourceimages-0xba) and
[ResourceAnimations](#resourceanimations-0xbb) name the same entries of the new manifest. The client fetches the new manifest and its files while it keeps reading the start's files from the
manifest before, and takes the new files all at once when every one of them has arrived. Then a model of the start
whose file changed loads again under its number, and what stands as it is made again where it stands once it has
loaded: objects of the model, vehicles of it, which one the local player sits in only after they leave it, and the
players and actors wearing it. What had failed to load, a model, a texture of a game model, an image of entity
textures or an animation block, is tried again. A new manifest that is
refused, or whose files fail, leaves the client with the files before it.

Example: [`resource_files.bin`](../fixtures/protocol/resource_files.bin).

### ResourceModels (0xB4)

The models of start `generation` of resource `name`. Server → Client, reliable event lane, critical. It follows the
start's [ResourceFiles](#resourcefiles-0x96) on the same lane, now and for a new connection, and comes before any
object of its models. The start's [ResourceRemove](#resourceremove-0x97) withdraws the models; the server removes every
object and vehicle of them first and dresses every player and actor wearing one of its ped models in the model's base.

```
[u8  packet_id = 0xB4]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u16 total]            // 1..1024 models of the start
[u16 first]            // index of the first model in this part
[u8  count]            // 1..128, first + count <= total
[u8  entries[1024]]    // count entries of 8 bytes, the rest zeros
```

Total: 1070 bytes. Entry: `[u16 model]` the model number; `[u16 base]` the game object model it behaves as, for a
vehicle model the game vehicle model (400..611) it plays as, for a ped model the game skin (1..311) it plays as;
`[u16 file]` the index of its model file in the start's manifest, below 4096: a [model file](#model-files) for an
object model, a [vehicle model file](#vehicle-model-files) for a vehicle model, a [ped model file](#ped-model-files) for
a ped model; `[u16 replaces]` the game model it replaces ([ADR 0081](../adr/0081-replacing-game-models.md)), 0 for
none: a game object or weapon model for an object model, its base for a vehicle or ped model. Parts follow each other in
order of `first` on the lane; the models are announced once all `total` have arrived, and a part out of order drops
them. The decoder rejects a bad name, `total` outside 1..1024, `count` outside 1..128, `first + count` past `total`, a
number not listed below, a file index of 4096 or more, a `replaces` that is one of the numbers below and a nonzero
tail. A model number is the server's for the start only; the next start of the resource can give its models other
numbers.

While the start runs, a client that its [ResourceLooks](#resourcelooks-0xc1) shows a replacement draws every entity of
the replaced game model as the model once the model's file has loaded:
the entities standing then and those that appear later, the map's buildings, placed objects, pickups and weapons in a
hand included. An object of a replaced model, placed or of the map, collides by the model's collision; a weapon has no
collision. A vehicle of the replaced base is created as the vehicle model where it stands; one the local player sits in
changes once they leave it, as when the replacement goes. A player or an actor wearing the replaced skin wears the ped
model. A client whose model file did not arrive or broke a rule shows the game model. A replacement that the start's
ResourceLooks stops showing, and the start's [ResourceRemove](#resourceremove-0x97), give every entity the game model
back. A client ignores a `replaces` of a model
of another kind and of a number a model of a running start replaces already.

Model numbers resource models take, 3739 in all, numbers no model of the game holds:

```
1194..1206, 1326, 1573, 1699, 2883..2884, 3136..3166, 3176..3177, 3179..3186, 3188..3192, 3194..3213, 3215..3220,
3222..3240, 3245, 3247..3248, 3251, 3254, 3266, 3348..3349, 3416, 3429, 3610..3611, 3784, 3870..3871, 3883, 3889,
3974, 4542..4549, 4763..4805, 5085, 5090..5104, 5376..5389, 5683..5702, 6011..6034, 6254, 6258..6279, 6348,
6526..6862, 7393..7414, 7974..7977, 9194..9204, 9268, 9479..9481, 10311..10314, 10745..10749, 11418..11419,
11682..12799, 13564..13589, 13668..13671, 13891..14382, 14529, 14555, 14557, 14644..14649, 14658..14659,
14696..14698, 14729..14734, 14766..14769, 14857, 14884, 14899, 14904..15024, 15065..15999, 16791..16999,
17475..17499, 17975, 17977, 17979..17999, 18037, 18103, 18106..18108, 18110..18111, 18113..18199
```

Example: [`resource_models.bin`](../fixtures/protocol/resource_models.bin).

### ResourceTextures (0xB5)

The textures of the game's models that start `generation` of resource `name` retextures
([ADR 0082](../adr/0082-retexturing-game-models.md)). Server → Client, reliable event lane, critical. It follows the
start's [ResourceModels](#resourcemodels-0xb4) on the same lane, or its [ResourceFiles](#resourcefiles-0x96) for a
start without models, now and for a new connection. The start's [ResourceRemove](#resourceremove-0x97) withdraws the
textures. The running starts retexture up to 2048 textures together: a start past it is refused.

```
[u8  packet_id = 0xB5]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u16 total]            // 1..1024 textures of the start
[u16 first]            // index of the first texture in this part
[u8  count]            // 1.., first + count <= total
[u8  entries[1088]]    // count entries back to back, zeros after them
```

Total: 1134 bytes. Entry: `[u16 model]` the game model, a number below 20000 that is not one of the resource model
numbers of [ResourceModels](#resourcemodels-0xb4), or 0 for every model of the game and every building of the map;
`[u16 file]` the index of its image in the start's manifest, below 4096: a color [image file](#image-files), or
`0x8000 + i`: screen `i` of the start's [ResourceScreens](#resourcescreens-0xc3), `i` below 32; `[u8 len]` and `len`
bytes, the name of the game texture, `[a-z0-9_-]`, or a pattern of names that adds `*` and `?`, 1..63 bytes. A part
holds as many entries as fit in `entries`: 16 of the longest names, about 50 of the usual ones. Parts
follow each other in order of `first` on the lane; the textures are announced once all `total` have arrived, and a part
out of order drops them. The decoder rejects a bad name, `total` outside 1..1024, `count` 0, `first + count` past
`total`, entries that run past `entries`, a bad model number, file index, screen index or texture name, and a nonzero
byte after the last entry.

While the start runs, a client that its [ResourceLooks](#resourcelooks-0xc1) shows a texture draws the image in place of
the texture on every entity of the game model that shows it as its color, once the image has loaded: the entities standing then and those that appear later. A texture name without
a `_var<N>` suffix also stands for the variants `<name>_var<N>` of the texture. A pattern matches a name in which `*`
stands for any run of characters and `?` for one, and matches a variant when it matches the variant's name or its base
`<name>`. A name or a pattern is matched against the name of the game's texture a surface draws by default: an image or
a screen in its place does not change it, and a surface that draws no texture of the game (an image of a resource
model) matches none. A client loads an image when an entity of its model stands in a level it has loaded, and unloads it
when none has for 30 s; the image of a texture of every model loads at once and stays while the start runs. Until it
has loaded, and when it did not arrive or broke a rule, the entities draw the game's texture. A client gives the map's
buildings their textures within a share of each frame, so a texture of every model reaches the whole map within
seconds of a level loading.

A surface draws one texture, the first of these that covers it: a texture of its model, then a texture of every model;
within each, one named as the texture itself, then one named as the base of its variant, then a pattern. Of two
patterns that cover a surface alike, the one of the start of the higher `generation` wins, and within a start the one
announced first.

A texture of a screen draws the screen's frame in place of the texture once the screen has one, and the entities of its
model ask for the screen while one stands in a level the client has loaded
([ResourceScreens](#resourcescreens-0xc3)); a screen the client does not know, and a screen of model 0, leave the
game's texture. A client ignores a pair of a model and a texture a running start retextures already. A texture that the
start's ResourceLooks stops showing, and the start's [ResourceRemove](#resourceremove-0x97), give every entity the game's
texture back.

Example: [`resource_textures.bin`](../fixtures/protocol/resource_textures.bin).

### ResourceLooks (0xC1)

Which replacements, textures and effects of game models of start `generation` of resource `name` this player sees
([ADR 0081](../adr/0081-replacing-game-models.md)). Server → Client, reliable event lane, critical. The
server sends it for a start that replaces, retextures or puts an effect on a game model, after the start's
[ResourceEffects](#resourceeffects-0xcb) or the last part before it, now and for a new connection, and again whenever
the set for this player changes.

```
[u8  packet_id = 0xC1]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u8  models[128]]      // bit i: the player sees the replacement of model i of the start's ResourceModels
[u8  textures[128]]    // bit i: the player sees texture i of the start's ResourceTextures
[u8  effects[32]]      // bit i: the player sees effect i of the start's ResourceEffects on its game model
```

Total: 329 bytes. Bit `i` is bit `i % 8` of byte `i / 8`. The decoder rejects a bad name. A client shows none of the
start's replacements, textures and effects of game models until the first ResourceLooks of the start arrives; each one
replaces the set before it. A client ignores a bit of a model that replaces nothing, of an effect of no game model, of
an entry the start did not announce and a ResourceLooks of a start it does not know. A replacement or a texture that
turns on changes the entities where they stand once it has loaded, an effect as soon as it turns on, and one that turns
off gives them the game's model, texture or look back as soon as it turns off; a client spreads a change of many
surfaces, as a declaration of every model makes, over the frames of a few seconds, and does not load a replacement or a
texture it does not show. The server shows or hides the texture and the effect of one game model's texture together.

Example: [`resource_looks.bin`](../fixtures/protocol/resource_looks.bin).

### ResourceClothes (0xB8)

The clothing items of start `generation` of resource `name` ([ADR 0086](../adr/0086-cj-clothing.md)). Server → Client,
reliable event lane, critical. It follows the start's [ResourceTextures](#resourcetextures-0xb5), or the last of
[ResourceModels](#resourcemodels-0xb4) and [ResourceFiles](#resourcefiles-0x96) it has, on the same lane, now and for a
new connection, and comes before any [PlayerClothes](player.md#playerclothes-0xb7) or
[ActorState](world.md#actorstate-0xa8) with one of its items. The start's [ResourceRemove](#resourceremove-0x97)
withdraws the items; the server first gives every player and actor wearing one the default of its slot.

```
[u8  packet_id = 0xB8]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u16 total]            // 1..1024 items of the start
[u16 first]            // index of the first item in this part
[u8  count]            // 1..128, first + count <= total
[u8  entries[768]]     // count entries of 6 bytes, the rest zeros
```

Total: 814 bytes. Entry: `[u16 item]` the item number, 1024..2047; `[u8 slot]` its body slot, 0..16 in the order of
PlayerClothes; `[u8 0]`; `[u16 file]` the index of its [clothing item file](#clothing-item-files) in the start's
manifest, below 4096. Parts follow each other in order of `first` on the lane; the items are announced once all `total`
have arrived, and a part out of order drops them. The decoder rejects a bad name, `total` outside 1..1024, `count`
outside 1..128, `first + count` past `total`, a bad item number, slot, reserved byte or file index, and a nonzero tail.
An item number is the server's for the start only; the running starts hold up to 1024 items together.

Example: [`resource_clothes.bin`](../fixtures/protocol/resource_clothes.bin).

### ResourceImages (0xBA)

The images of entity textures of start `generation` of resource `name` ([ADR 0087](../adr/0087-entity-textures.md)).
Server → Client, reliable event lane, critical. It follows the start's [ResourceClothes](#resourceclothes-0xb8), or
the last of the start's other parts it has, on the same lane, now and for a new connection, and comes before any
[EntityTextures](world.md#entitytextures-0xb9) that names one of its images. The start's
[ResourceRemove](#resourceremove-0x97) withdraws the images; the server takes every texture showing one of them off its
entity and sends the entity's new set by the next stream pass.

```
[u8  packet_id = 0xBA]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u16 total]            // 1..1024 images of the start
[u16 first]            // index of the first image in this part
[u16 count]            // 1..256, first + count <= total
[u8  entries[1024]]    // count entries of 4 bytes, the rest zeros
```

Total: 1071 bytes. Entry: `[u16 image]` the image number, not 0; `[u16 file]` the index of the image in the start's
manifest, below 4096: a color [image file](#image-files). Parts follow each other in
order of `first` on the lane; the images are announced once all `total` have arrived, and a part out of order drops
them. The decoder rejects a bad name, `total` outside 1..1024, `count` outside 1..256, `first + count` past `total`, an
image number 0, a file index of 4096 or more and a nonzero tail. The running starts hold up to 4096 images and
[screens](#resourcescreens-0xc3) together. The server numbers images and screens 1..65535 in turn from one counter and
gives a number again only once the numbers have gone round and the image or screen that held it has gone, so a set
naming an image of a stopped start draws no other start's image by it.

A client loads an image when an entity shown to it uses it and unloads it when none has for 30 s; until it has loaded,
and when it did not arrive or broke a rule, the entity draws its model's look.

Example: [`resource_images.bin`](../fixtures/protocol/resource_images.bin).

### ResourceScreens (0xC3)

The screens of start `generation` of resource `name` ([ADR 0108](../adr/0108-pages-and-cameras-on-surfaces.md)): pages
of the start's client files and views of cameras the start places, which surfaces show in place of a texture. Server →
Client, reliable event lane, critical. It follows the start's [ResourceFiles](#resourcefiles-0x96), when the start has
files, on the same lane, now and for a new connection, and comes before the start's other parts, its
[ScreenData](#screendata-0xc4), its [ScreenCamera](#screencamera-0xca) and any
[EntityTextures](world.md#entitytextures-0xb9) that names one of its screens. The start's
[ResourceRemove](#resourceremove-0x97) withdraws the screens.

```
[u8  packet_id = 0xC3]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u8  total]            // 1..32 screens of the start
[u8  first]            // index of the first screen in this part
[u8  count]            // 1..10, first + count <= total
[u8  entries[1030]]    // count entries of 103 bytes, the rest zeros
```

Total: 1074 bytes. Entry: `[u16 screen]` the screen's number, not 0, from the numbers of
[ResourceImages](#resourceimages-0xba); `[u16 width]` and `[u16 height]`, 1..1024 pixels; `[u8 source]` 0 a page, 1 a
camera; `[u8 page[96]]` an `.html` path of the start's manifest, NUL-terminated, for a page, and zeros for a camera.
Parts follow each other in order of `first` on the lane; the screens are announced once all `total` have arrived, and a
part out of order drops them. Screen `i` is entry `i` of the parts together. The decoder rejects a bad name, `total`
outside 1..32, `count` outside 1..10, `first + count` past `total`, a screen number 0, a size outside 1..1024, a source
other than 0 and 1, a page that is not an `.html` client path, a camera with a page, a screen number twice in a part and
a nonzero tail. A client ignores a screen whose number a running start holds already.

A surface shows a screen where a [texture of a game model](#resourcetextures-0xb5) or an
[entity texture](world.md#entitytextures-0xb9) names it. A client renders a screen only while a surface that shows it
stands near the player (an entity shown to it, an entity of a game model in a level it has loaded): up to four pages and
two cameras at once, the nearest first; it chooses them again at most twice a second. A camera renders as
[ScreenCamera](#screencamera-0xca) describes. A page renders at `width` × `height`
pixels in a browser of its own: on the start's origin, as a [view](#viewopen-0x98) does, with the client's UI theme and
the latest snapshot of each topic of its screen ([ScreenData](#screendata-0xc4)), and without player input; what it
would send goes nowhere. It draws up to 30 frames a second into a texture of the screen's size, four bytes a pixel
without mipmaps, which counts toward the image budget of loaded models; the surfaces draw its frames in place of their
texture, as they draw an image, from the first frame on. A screen whose page stops rendering keeps its last frame; the
frame goes 30 s after no surface asked for the screen, and the surfaces show their own look until it renders again. A
page that fails to load, a screen whose files did not arrive and a client without a browser leave the surfaces with
their own look.

Example: [`resource_screens.bin`](../fixtures/protocol/resource_screens.bin).

### ScreenData (0xC4)

A part of the JSON snapshot of topic `topic` for screen `screen`. Server → Client, reliable event lane, droppable: the
server queues either all parts of a snapshot or none, and sends a client the latest snapshot of each topic it does not
have yet once its lane has room, the longest-waiting first, so a newer snapshot replaces one that has not left and a
topic that changes often does not hold back the others.

```
[u8  packet_id = 0xC4]
[u32 event_id]
[u16 screen]           // the screen's number of ResourceScreens
[u8  topic[32]]        // [a-z0-9_], 1..31 bytes, NUL-terminated
[u8  part]             // 0..parts-1, parts arrive in order
[u8  parts]            // 1..16
[u16 len]              // bytes of data, 0..1024
[u8  data[1024]]       // the rest zeros
```

Total: 1067 bytes. A snapshot is UTF-8 JSON of up to 16 KiB, with object keys sorted and an empty table as `[]`, as a
view's. A screen holds up to 8 topics, and a new connection gets the latest snapshot of each after the screens. The
client assembles the parts of one topic and screen in order; a part out of order drops the snapshot. The page receives
the latest complete snapshot of each topic, those that arrived before it loaded included, with revision 0, and again
after every load. The decoder rejects a screen number 0, a bad topic, `parts` outside 1..16, `part` past `parts`, `len`
over 1024 and a nonzero byte after `len`.

Example: [`screen_data.bin`](../fixtures/protocol/screen_data.bin).

### ScreenCamera (0xCA)

The camera of camera screen `screen`, or its withdrawal, for a player in the camera's world scope. Server → Client,
reliable event lane, droppable: the server keeps the latest camera of each camera screen with its world scope and gives
each client the camera of every screen in the client's scope whenever that client does not have its latest place and
the lane has room, and withdraws a camera the client has as the camera or the client leaves the scope. A client never
holds the cameras of two scopes: the withdrawals come first, ahead of [ScreenData](#screendata-0xc4) as well. The
cameras given and the snapshots share the lane's room, the longest-waiting change first, so a camera or a page that
changes often does not hold back the other. A new connection gets the cameras of its scope after the screens, and a
change of scope sends the change at the next step.

```
[u8  packet_id = 0xCA]
[u32 event_id]
[u16 screen]           // the screen's number of ResourceScreens
[u8  active]           // 1 the camera, 0 its withdrawal
[f32 x, y, z]          // the camera's position
[f32 look_x, look_y, look_z] // the point it looks at, at least 0.01 m away
[f32 fov]              // horizontal field of view in degrees, 1..170
```

Total: 36 bytes. Coordinates are within ±100 000 m. With `active = 0` every field after it is zero. The decoder rejects a
screen number 0, `active` other than 0 / 1 and, with `active = 1`, a coordinate that is not finite or past the limit, a
look point within 0.01 m of the position and a `fov` outside 1..170; with `active = 0`, a nonzero field after it. A
client ignores the camera of a page screen and of a number it does not know.

A client renders a camera screen from its camera into a texture of the screen's size, four bytes a pixel without
mipmaps, which counts toward the image budget of loaded models; the surfaces draw it from the camera's first render on.
The view is the scene the client has loaded, after its tone curve, without the HUD. Of the camera screens whose
surfaces stand near the player and whose camera the client has, the two nearest render: one every frame, two by turns,
every other frame each. A camera that stops rendering keeps its last view; a withdrawn camera drops its view at once, and
the surfaces show their own look until the client has the camera again and it renders.

Example: [`screen_camera.bin`](../fixtures/protocol/screen_camera.bin).

### ResourceHud (0xCF)

The HUD page of start `generation` of resource `name` ([ADR 0123](../adr/0123-resource-hud-pages.md)): a page of the
start's client files that every player's client keeps over the game while the start runs. Server → Client, reliable
event lane, critical. It follows the start's [ResourceFiles](#resourcefiles-0x96) on the same lane, now and for a new
connection, and comes before the start's [HudData](#huddata-0xd0). The start's [ResourceRemove](#resourceremove-0x97)
withdraws the page. A connection waiting for sign-in gets none.

```
[u8  packet_id = 0xCF]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u8  page[96]]         // an .html path of the start's manifest, NUL-terminated
[u8  flags]            // bit 0: the page draws the chat in place of the client's; other bits zero
```

Total: 138 bytes. The decoder rejects a bad name, a page that is not an `.html` client path and an unknown flag. A new
`ResourceHud` of the same resource replaces its page.

The client loads the page in a browser of its own, on the start's origin as a [view](#viewopen-0x98) does, once the
start's files are verified, at the size of the game's window, and draws its frames over the game with their
transparency: over the world and its labels, under the client's own HUD widgets and chat, views, dialogs and menus,
unless a [ViewOpen](#viewopen-0x98) that gives it the input raises it. The
pages of several resources stack in the order of their `ResourceHud`, the earliest at the bottom; a client shows at most
4. The page takes no input, and nothing it would send reaches the server, unless a [ViewOpen](#viewopen-0x98) makes it
the recipient's view. It gets the client's UI theme, voice transmit state and HUD readout as a view does, and the latest
snapshot of each topic of its [HudData](#huddata-0xd0) with revision 0, those that arrived before it loaded included,
and again after every load. The client hides the page, and the page stops painting, while the pause menu is open, while
the player hides the interface and while the client's HUD widgets are off. A page that fails to load, a start whose files did not arrive and a client without a browser show
nothing.

With bit 0 of `flags`, once the page has loaded, the client stops drawing its own chat and hands the page every chat
line it gets ([ChatMessage](ui.md#chatmessage-0x08), [ServerMessage](ui.md#servermessage-0x1a) and its own lines),
those it keeps included. The chat key then opens the page's chat input instead of the client's: the page has the
keyboard and the game no input until the page or Esc closes it, and a line the page sends meanwhile goes as
[ClientChat](ui.md#clientchat-0x07), or as [ClientCommand](ui.md#clientcommand-0x19) when it starts with `/`, as the
client's own input sends it. A page that fails gives the client its chat back.

Example: [`resource_hud.bin`](../fixtures/protocol/resource_hud.bin).

### HudData (0xD0)

A part of the JSON snapshot of topic `topic` for the HUD page of resource `name`. Server → Client, reliable event lane,
droppable: the server queues either all parts of a snapshot or none, and sends a client the latest snapshot of each
topic it does not have yet once its lane has room, the longest-waiting first, so a newer snapshot replaces one that has
not left and a topic that changes often does not hold back the others.

```
[u8  packet_id = 0xD0]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u8  topic[32]]        // [a-z0-9_], 1..31 bytes, NUL-terminated
[u8  part]             // 0..parts-1, parts arrive in order
[u8  parts]            // 1..16
[u16 len]              // bytes of data, 0..1024
[u8  data[1024]]       // the rest zeros
```

Total: 1097 bytes. A snapshot is UTF-8 JSON of up to 16 KiB, with object keys sorted and an empty table as `[]`, as a
view's. The server keeps the latest snapshot of up to 8 topics for all players, which a new connection gets after the
page, and of up to 8 topics of each player's own; for one player the newer of the two of a topic is the one sent. The
client assembles the parts of one snapshot in order; a part out of order drops the snapshot, and a 17th topic of a page
is dropped. The decoder rejects a bad name, a bad topic, `parts` outside 1..16, `part` past `parts`, `len` over 1024
and a nonzero byte after `len`.

Example: [`hud_data.bin`](../fixtures/protocol/hud_data.bin).

### ResourceEffects (0xCB)

The effects of start `generation` of resource `name` ([ADR 0107](../adr/0107-surface-effects.md)): tints, glows,
opacity, moving texture coordinates and images over a part of a texture that surfaces draw over their look. Server → Client, reliable event lane,
critical. It follows the start's other parts on the same lane, now and for a new connection, and comes before the
start's [ResourceLooks](#resourcelooks-0xc1), any [EffectValues](#effectvalues-0xcc) of its effects and any
[EntityEffects](world.md#entityeffects-0xcd) that names one of them. The start's [ResourceRemove](#resourceremove-0x97)
withdraws the effects. The running starts declare up to 1024 effects together: a start past it is refused.

```
[u8  packet_id = 0xCB]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u16 total]            // 1..256 effects of the start
[u16 first]            // index of the first effect in this part
[u8  count]            // 1.., first + count <= total
[u8  entries[1088]]    // count entries back to back, zeros after them
```

Total: 1134 bytes. Entry: `[u16 effect]` the effect's number, not 0; `[u16 model]` the game model whose texture draws
the effect on every entity of it, a number below 20000 that is not one of the resource model numbers of
[ResourceModels](#resourcemodels-0xb4), or 0 for every model of the game and every building of the map, or for an
effect of no game model; `[u8 properties]` the properties the effect declares; `[values]` 56 bytes, the effect's values
as the moves of [EffectValues](#effectvalues-0xcc) have reached them when the part leaves, the declared ones before any
change; `[overlay]` 30 bytes, only when `properties` has `overlay`; `[u8 len]` and `len` bytes, the name of the game
texture or a pattern of names, as [ResourceTextures](#resourcetextures-0xb5) gives it, or 0 bytes with model 0 for an
effect of no game model. A part holds as many entries as fit in `entries`: 8 with the longest names, 7 with an overlay as
well, 17 without a name or an overlay. Parts follow each other in order of `first` on the lane; the effects are announced
once all `total` have arrived, and a part out of order drops them. Effect `i` of the start is entry `i` of the parts
together.

`properties` holds bit 0 `tint`, 1 `glow`, 2 `opacity`, 3 `scroll`, 4 `uv_scale`, 5 `uv_offset`, 6 `overlay`; at least
one bit is set, and `scroll` comes with none of `glow`, `opacity` and `uv_offset`. `values` is 14 little-endian `f32`:

| Offset | Field | Range | Default |
|---|---|---|---|
| 0 | `tint` red, green, blue, alpha | 0..10, alpha 0..1 | 1, 1, 1, 1 |
| 16 | `glow` red, green, blue | 0..1 | 1, 1, 1 |
| 28 | glow strength | 0..100 | 1 |
| 32 | `opacity` | 0..1 | 1 |
| 36 | `scroll` along U, V, texture coordinates per second | -100..100 | 0, 0 |
| 44 | `uv_scale` | 0.01..100 | 1 |
| 48 | `uv_offset` along U, V | -100..100 | 0, 0 |

A value of a property the effect does not declare is its default and draws nothing. `overlay` is the image a surface
draws over a part of its texture; no EffectValues changes it:

| Offset | Field | Range |
|---|---|---|
| 0 | `u16` image, a number of the start's [ResourceImages](#resourceimages-0xba) | not 0 |
| 2 | `f32` x, y, width and height: the rectangle of the texture the image covers, as shares of the texture's width and height from its top left corner | x and y 0..1, width and height above 0 up to 1 |
| 18 | `f32` red, green and blue: the tint of the texture around the image | 0..1 |

The decoder rejects a bad name,
`total` outside 1..256, `count` 0, `first + count` past `total`, entries that run past `entries`, an effect number 0
or twice in a part, a bad model number or texture name, no texture with a model other than 0, properties
outside the rules above, a value that is not finite or outside its range, an overlay of image 0, and a nonzero byte
after the last entry. The
server numbers effects 1..65535 in turn and gives a number again only once the numbers have gone round and the effect
that held it has gone. A client ignores an effect whose number a running start holds already.

A client draws an effect on a surface with one material of the game the declared properties choose, with the
textures and color of what the surface draws there, an image or a screen in place of the game's texture included:
`tint` alone keeps the surface's own material and multiplies its color; `glow`, `opacity`, `uv_scale` or `uv_offset`
draw with the game's emissive material, translucent with `opacity`, which emits the surface's color times `glow` and
its strength; `scroll` draws with the game's scrolling environment material, on static meshes only. `overlay` draws the
image, stretched to the rectangle and cut off at the texture's edge, over the texture the surface draws, an image in
place of the game's texture included, and that texture times the tint around it, into a texture of the same size (at
most 2048 pixels a side, 4 bytes a pixel, counted toward the client's budget of loaded images); the image's alpha
decides where the texture shows through. A client loads the image while a surface draws the effect, as it loads one
for an entity's texture; the surface draws its texture until the image has loaded and the overlay is made, and a
surface that draws a screen draws the effect without its overlay. An overlay no surface drew for 30 s goes. While the start
runs, a client that its ResourceLooks shows an effect of a game model draws it over the texture `name` of that model,
its variants included, on every entity of the model: the entities standing then and those that appear later. Names,
patterns, every model and which of several covers a surface follow [ResourceTextures](#resourcetextures-0xb5), apart
from the textures: a surface draws one texture and one effect. An entity's own effect
([EntityEffects](world.md#entityeffects-0xcd)) takes the place of its model's. An effect a surface cannot draw
(`scroll` on a skinned mesh) takes no part in the choice for that surface. A slot of an object that its
[ObjectState](world.md#objectstate-0x8a) material dresses and the merged scenery the game draws far away keep their
look. A client ignores a pair of a model and a
texture an effect of a running start draws on already. The start's ResourceRemove gives every surface its look back.

Example: [`resource_effects.bin`](../fixtures/protocol/resource_effects.bin).

### EffectValues (0xCC)

Where the values of effect `effect` are and where they move. Server → Client, reliable event lane, droppable. Each
value moves on its own: a change by a script moves the values it names from where they are, and the others keep their
moves. The server keeps each effect's moves and sends a client the effect's values once its lane has room, the
longest-waiting change first, so a newer change replaces one that has not left. The packet carries the values as the
moves have reached them when it leaves, so a client that gets it late draws what the others draw. A new connection gets
the values of each effect a script changed after the start's [ResourceEffects](#resourceeffects-0xcb).

```
[u8  packet_id = 0xCC]
[u32 event_id]
[u16 effect]           // the effect's number of ResourceEffects
[values from]          // 56 bytes, as in ResourceEffects: the values the surfaces draw now
[values to]            // 56 bytes: the values they move to
[u32 duration_ms[7]]   // 0..600000 each: what is left of the move of tint, glow, glow_strength, opacity, scroll,
                       // uv_scale and uv_offset
[u32 move[7]]          // the change that started each move, in the same order; 0 for a value no change moved
```

Total: 175 bytes. The server numbers changes in turn, so one `move` names one move of one value. The decoder rejects
an effect number 0, a value that is not finite or outside its range and a `duration_ms` past 600000. A client ignores
the values of a number it does not know. A value whose `move` is the one the client already follows keeps its own
progress, so a packet that comes late does not set back a move under way. Any other value draws its `from` at once and
moves from there to `to` over its `duration_ms`; the scroll speed takes its value in `to` at once.

Example: [`effect_values.bin`](../fixtures/protocol/effect_values.bin).

### ResourceAnimations (0xBB)

The animation blocks of start `generation` of resource `name` ([ADR 0088](../adr/0088-resource-animations.md)). Server →
Client, reliable event lane, critical. It follows the start's [ResourceImages](#resourceimages-0xba), or the last of the
start's other parts it has, on the same lane, now and for a new connection, and comes before any
[AnimationReplacements](world.md#animationreplacements-0xbc) that names one of its blocks. The start's
[ResourceRemove](#resourceremove-0x97) withdraws the blocks; the server first stops every animation of their clips on
players and actors and takes every replacement by one of them off.

```
[u8  packet_id = 0xBB]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u8  count]            // 1..16 blocks of the start
[u8  entries[576]]     // 16 entries of 36 bytes, the first `count` used, the rest zeros
```

Total: 618 bytes. Entry: `[u16 block]` the block number, not 0; `[u16 file]` the index of its
[animation block file](#animation-block-files) in the start's manifest, below 4096; `[u8 name[32]]` the block's name,
`[a-z0-9_-]`, NUL-padded, such that `<resource>.<block>` takes at most 31 bytes. An animation's library names the block
as `<resource>.<block>` ([ApplyAnimation](player.md#applyanimation-0x2b), [ActorState](world.md#actorstate-0xa8)). The
decoder rejects a bad name, `count` outside 1..16, a block number 0, a file index of 4096 or more, a bad block name or
one that makes the library longer than 31 bytes, a number or name twice and a nonzero tail. The running starts hold up
to 16 blocks and 512 clips together. The server numbers blocks 1..65535 in turn and gives a number again only once the
numbers have gone round and the block that held it has gone, so a replacement naming a block of a stopped start plays no
other start's block by it.

Example: [`resource_animations.bin`](../fixtures/protocol/resource_animations.bin).

### ResourceRemove (0x97)

The start `generation` of resource `name` has stopped: its manifest, its screens with their snapshots and cameras, its
HUD page with its snapshots and an open view of this resource are dropped. Server → Client, reliable event lane, critical, to everyone.

```
[u8  packet_id = 0x97]
[u32 event_id]
[u8  name[32]]
[u32 generation]
```

Total: 41 bytes.

Example: [`resource_remove.bin`](../fixtures/protocol/resource_remove.bin).

### ViewOpen (0x98)

Opens the recipient's view: page `entry` from the client files of start `generation` of resource `name`. One view per
connection; a new one replaces the open one. Server → Client, reliable event lane, critical; allowed in any connection
state, including PreSpawn. The manifest of that start arrives earlier on the same lane.

```
[u8  packet_id = 0x98]
[u32 event_id]
[u32 view_id]          // shared counter, never repeats
[u8  name[32]]
[u32 generation]
[u8  entry[96]]        // an .html path from the manifest, NUL-terminated
[u8  input]            // 0 display only, 1 all input, 2 page rectangles
[u8  flags]            // bit 0: the view is the start's HUD page; bit 1: drawn where a view is; other bits zero
[u8  origins[256]]     // auth sites of the sign-in screen separated by \n, NUL-terminated; empty for any other view
```

Total: 399 bytes. The page opens only from files checked against the manifest. A view runs on an origin of its own
resource; requests outside it and to the external network are blocked. A page plays no sound: it gets no audio file of
the manifest, and the browser's output is muted. A resource plays its audio files as audio streams
([AudioStreamPlay](player.md#audiostreamplay-0xa5), [SoundState](player.md#soundstate-0xc0)), under the player's stream
settings.

With bit 0 of `flags` ([ADR 0123](../adr/0123-resource-hud-pages.md)), `entry` names the start's HUD page from its
[ResourceHud](#resourcehud-0xcf), and the view opens no page of its own: the HUD page the client keeps takes the input
by `input`, the view's snapshots and actions, and the client answers with [ViewStatus](#viewstatus-0x9b) once that
page has loaded, at once when it has. The page learns that it has the focus, and starts its revision at 0; snapshots
of [HudData](#huddata-0xd0) do not change the revision its actions carry. Without bit 1 the page keeps its place among
the HUD pages; with bit 1 the client draws it where it draws a view, over the other HUD pages, its own HUD widgets,
notifications and chat, for as long as the view is open. Either way the page stays visible while the player hides the
interface or the HUD widgets are off. When the view closes, the page goes back to its place without input. The decoder
rejects an unknown flag, bit 1 without bit 0 and a HUD page with origins.

The exception is the sign-in screen ([ADR 0055](../adr/0055-web-auth-assertion.md)): a view opened to a connection in
PreAuth carries up to 4 origins from `[[auth.providers]]`. An origin is `https://<host>[:port]` with a lowercase DNS
name under a top-level domain (not an IP literal, not a single label, not `.localhost`), or `http://` on `127.0.0.1` or
`localhost`; a default port is not written; at most 63 bytes. The client lets the page make only non-navigation
requests to them (the page's CSP `connect-src` allows them), and only while it waits for sign-in: origins of a view
opened after [AuthAccepted (0xA1)](connection.md#authaccepted-0xa1) are refused, and after `AuthAccepted` new requests
and connections to them are canceled. The client makes these requests itself: as the page asked, with the CORS
preflight a browser makes and without cookies. It cancels a request past 16 at once or 4 per second after that (a
preflight counts as a request), past 16 under way at once, or still unanswered after 30 s; fails a request whose body
is over 64 KiB, whose answer redirects or is over 1 MiB, or whose `https://` site resolves to an address that is not
public (private, loopback, link-local and the like), connecting only to an address it checked; and opens no WebSocket or WebTransport connection to the sites. The
client accepts an `http://` origin only when the server itself is on loopback. The decoder
rejects a field with any other origin, an extra `\n` or more than 4 lines.

Input:

- `1`: mouse and keyboard belong to the view while it is open and visible, but for Esc, which opens the client's
  pause menu, and Alt+F4, which reaches the game.
- `2`: cursor mode. The mouse does not control the camera or weapons; over the rectangles the page declared it belongs
  to the view, outside them to nobody, and in an edit session ([EditState](editor.md#editstate-0x8f)) to the editor's
  tool. The keyboard belongs to the game, and to the view while an input field of the page has focus; Esc removes the
  focus.

An open pause menu hides the view and releases input. The client answers the load with
[ViewStatus](#viewstatus-0x9b).

Example: [`view_open.bin`](../fixtures/protocol/view_open.bin).

### ViewClose (0x99)

Closes view `view_id` if it is open. Server → Client, reliable event lane, critical.

```
[u8  packet_id = 0x99]
[u32 event_id]
[u32 view_id]
```

Total: 9 bytes.

Example: [`view_close.bin`](../fixtures/protocol/view_close.bin).

### ViewData (0x9A)

A part of the JSON snapshot of topic `topic` for the open view at revision `revision`. Server → Client, reliable event
lane, droppable: the server queues either all parts of a snapshot or none.

```
[u8  packet_id = 0x9A]
[u32 event_id]
[u32 view_id]
[u32 revision]         // the view's revision after this snapshot
[u8  topic[32]]        // [a-z0-9_], 1..31 bytes, NUL-terminated
[u8  part]             // 0..parts-1, parts arrive in order
[u8  parts]            // 1..16
[u16 len]              // bytes of data, 0..1024
[u8  data[1024]]       // the rest zeros
```

Total: 1073 bytes. A snapshot is UTF-8 JSON of up to 16 KiB, with object keys sorted and an empty table as `[]`. The
client assembles the parts of one topic, view and revision in order; a part out of order resets the assembly. The page
receives the latest complete snapshot of each topic, including those that arrived before it loaded. Only the resource
raises the view's revision, and never lowers it.

Example: [`view_data.bin`](../fixtures/protocol/view_data.bin).

### ViewStatus (0x9B)

The client's report on a view. Client → Server, reliable event lane.

```
[u8  packet_id = 0x9B]
[u32 event_id]
[u32 view_id]
[u8  status]           // 0 page loaded; failure: 1 download, 2 integrity, 3 no browser in this client build, 4 page
```

Total: 10 bytes. The client sends a failure after it has already closed the view; the server closes it and tells the
resource the reason. Dropped silently (but acknowledged): the view is not open on this connection, a repeated load, an
unknown `status`, past the limit shared with [ViewAction](#viewaction-0x9c).

Example: [`view_status.bin`](../fixtures/protocol/view_status.bin).

### ViewAction (0x9C)

An action of the open view's page. Client → Server, reliable event lane.

```
[u8  packet_id = 0x9C]
[u32 event_id]
[u32 view_id]
[u32 revision]         // revision of the last snapshot the page received
[u8  action[32]]       // action name, NUL-terminated
[u8  count]            // 0..16 fields
[u8  fields[1024]]     // count fields back to back, the rest zeros
```

Total: 1070 bytes. A field is `[u8 name_len]` 1..31, the name `[a-z0-9_]`, `[u8 type]`, then the value: `0` boolean —
`[u8]` 0 or 1; `1` number — `[f64]`; `2` string — `[u8 len]` and UTF-8.

Dropped silently (but acknowledged): the view is not open on this connection or its page has not loaded yet, the action
is not in the resource's allowlist, `revision` is not the view's current revision, a field is undeclared or repeated, a
type is wrong, a number is NaN, infinite, out of range or has a fractional part where an integer is declared, a string
is longer than its limit, not UTF-8 or contains a control or format (Cf) character, a required field is missing, the
fields do not match `count` or are followed by nonzero bytes, or the per-connection limit of 20 at once and 10 per
second is exceeded (rejected actions and `ViewStatus` spend it as well). An accepted action goes to the resource that
opened the view, with its fields by name.

Example: [`view_action.bin`](../fixtures/protocol/view_action.bin).
