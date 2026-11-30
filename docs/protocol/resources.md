# Resource files and views

Resources ship client files (HTML, scripts, styles, images, fonts, glTF models) that the client downloads over HTTP and checks
against a manifest received in the game session, and open views: pages built from those files that receive JSON
snapshots from the resource and send named actions back. The design is in
[ADR 0049](../adr/0049-resource-client-files-and-views.md).

## Resource client files

A resource declares the files of its views in `resource.toml` as the list `[client].files`. A path is segments of
`[a-z0-9_.-]` joined by `/`, 1..95 bytes, with no empty, `.` or `..` segment; the extension is one of `html`, `js`,
`css`, `json`, `png`, `jpg`, `webp`, `svg`, `woff2`, `ttf`, `glb`, `model`. A resource has up to 2048 files, each up
to 4 MiB and all together up to 256 MiB; up to 64 running resources have client files, with up to 16 384 files and
1 GiB together; the resource name is `[a-z0-9_-]`, 1..31 bytes. A violation refuses the resource's start. The server
reads and hashes the files when the resource starts; every start of a resource gets a `generation`, a counter
shared by the whole server process, and a reload gets a new one.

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
- aborts a download at once (by closing the HTTP request) at the end of the session, on a new endpoint, on a new
  `generation` and on the removal of the resource.

## Model files

A resource's object models ([ADR 0074](../adr/0074-resource-models.md)) reach clients as client files of the resource:
the server compiles each model when the resource starts and adds its model file to the manifest at
`_models/<model name>.model`. [ResourceModels (0xB4)](#resourcemodels-0xb4) tells which file is which model.

A client loads a model when an object of it is shown to it, and unloads it when no object has stood as it for 30 s.
The images of the models a client holds loaded stay within 67 108 864 pixels together, an image counting as below: a
model that does not fit waits until models no object uses go, longest unused first, and its objects wait with it.

A model file is little-endian, in game axes (Z up) and meters. Header, 24 bytes:

```
[u8  magic[4] = "DLMM"]
[u32 version = 2]
[u16 vertices]           // 1..65535
[u16 triangles]          // 1..65535
[u8  materials]          // 1..8
[u8  images]             // 0..16
[u16 spheres]            // 0..1024
[u16 boxes]              // 0..1024
[u16 collision_vertices] // 0..65535
[u16 collision_triangles]// 0..65535
[u16 reserved = 0]
```

Then, in this order and with no padding:

| Section | Entry | Bytes |
|---|---|---|
| vertices | `f32 x, y, z, u, v`; `v = 0` is the top row of an image | 20 |
| triangles | `u16 a, b, c` (counter-clockwise seen from outside), `u8 material`, `u8 0` | 8 |
| materials | see [Materials](#materials) | 48 |
| image sizes | `u32 bytes` | 4 |
| spheres | `f32 x, y, z, radius`, `u8 surface`, `u8 0[3]` | 20 |
| boxes | `f32 min x, y, z, max x, y, z`, `u8 surface`, `u8 0[3]` | 28 |
| collision vertices | `f32 x, y, z` | 12 |
| collision triangles | `u16 a, b, c`, `u8 surface`, `u8 0` | 8 |
| images | the PNG or JPEG bytes of each image, in order | |

The file ends with the last image and is up to 4 MiB, like any client file: a model whose file would be larger
refuses the resource's start. Every point, sphere and box lies within 255.99 m of the origin on each axis, and
`surface` is a surface type of the game. Each image is up to 2048 pixels on a side, and a PNG has at most 8 bits a
channel. The images of one model have up to 8 388 608 pixels together, an image counting once for each way materials
sample it: as color (`base_image`, `emissive_image`) and as data (`packed_image`, `normal_image`). The client refuses a model file that breaks any rule above or indexes past a section,
and then does not create objects of that model.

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
emissive material from the front only. Vertex normals and tangents come from the geometry and the texture coordinates.

## Packets

### ResourceFiles (0x96)

The manifest of client files of one resource start, by its hash. Server → Client, reliable event lane, critical. A new
connection receives one for every running resource with client files right after
[ServerHello (0x02)](connection.md#serverhello-0x02); everyone else receives it when the resource starts. A new
`generation` of the same name replaces the manifest.

```
[u8  packet_id = 0x96]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u16 files]            // 1..2048 files in the manifest
[u32 size]             // bytes of the manifest: files * 132
[u8  sha256[32]]       // of the manifest
```

Total: 79 bytes. The client fetches the manifest from `GET /<name>/manifest`
([Resource client files](#resource-client-files)) and uses it only when it matches `size` and `sha256` and holds
`files` entries. The decoder rejects a bad name, `files` outside 1..2048 and a `size` other than `files * 132`.

Example: [`resource_files.bin`](../fixtures/protocol/resource_files.bin).

### ResourceModels (0xB4)

The object models of start `generation` of resource `name`. Server → Client, reliable event lane, critical. It follows
the start's [ResourceFiles](#resourcefiles-0x96) on the same lane, now and for a new connection, and comes before any
object of its models. The start's [ResourceRemove](#resourceremove-0x97) withdraws the models; the server removes every
object of them first.

```
[u8  packet_id = 0xB4]
[u32 event_id]
[u8  name[32]]         // resource name, NUL-terminated
[u32 generation]
[u16 total]            // 1..1024 models of the start
[u16 first]            // index of the first model in this part
[u8  count]            // 1..128, first + count <= total
[u8  entries[768]]     // count entries of 6 bytes, the rest zeros
```

Total: 814 bytes. Entry: `[u16 model]` the model number; `[u16 base]` the game object model it behaves as; `[u16 file]`
the index of its model file in the start's manifest, below 2048. Parts follow each other in order of `first` on the
lane; the models are announced once all `total` have arrived, and a part out of order drops them. The decoder rejects a
bad name, `total` outside 1..1024, `count` outside 1..128, `first + count` past `total`, a number not listed below, a
file index of 2048 or more and a nonzero tail. A model number is the server's for the start only; the next start of the
resource can give its models other numbers.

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

### ResourceRemove (0x97)

The start `generation` of resource `name` has stopped: its manifest and an open view of this resource are dropped.
Server → Client, reliable event lane, critical, to everyone.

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
[u8  origins[256]]     // auth sites of the sign-in screen separated by \n, NUL-terminated; empty for any other view
```

Total: 398 bytes. The page opens only from files checked against the manifest. A view runs on an origin of its own
resource; requests outside it and to the external network are blocked.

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
