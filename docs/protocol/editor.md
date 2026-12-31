# Map editing

A resource can start an editing session to give a player a free camera and a selection tool for moving
objects, vehicles, pickups, gang zones and colshapes. The client proposes changes. The server validates
each proposal, and the resource decides whether to apply it.
See [ADR 0043](../adr/0043-edit-session-and-map-documents.md) for design decisions and limits.

## Packets

### EntityEdit (0x8D)

A player's proposal in an edit session. Client → Server, reliable event lane. A resource opens the session with
`dlmp.begin_edit`: the camera flies free and the player's controls are off. The session ends with `dlmp.end_edit`, the
resource stopping, the player disconnecting or the player's death (event `edit_end`).

```
[u8  packet_id = 0x8D]
[u32 event_id]         // position in the Client → Server reliable stream
[u8  action]           // 0 select, 1 deselect, 2 edit, 3 pick
[u8  kind]             // 0 object, 1 vehicle, 2 pickup, 3 gang zone, 4 colshape
[u32 id]               // the entity of this kind; 0 on deselect
[u32 rev]              // edit: object — the revision from the last ObjectState, vehicle — pose_rev from the last
                       // VehicleTransform, pickup — rev from the last PickupSync, zone — rev from the last GangZone,
                       // colshape — rev from the last ColshapeShape; otherwise 0
[f32 x, y, z]          // edit: object — as in ObjectState (the offset from the parent when attached), vehicle and
                       // pickup — world position, zone — the min corner (x, y) and 0, colshape — `a` of its form;
                       // otherwise zeros
[f32 rx, ry, rz]       // object — as in ObjectState; vehicle — pitch, roll, heading in degrees, as
                       // `dlmp.set_vehicle_rotation`; pickup — zeros; zone — the max corner (x, y) and 0; colshape — `b`
[u16 points]           // edit of a polygon colshape: its points in all, 3..256; otherwise 0
[u16 first]            // the index of this packet's first point; otherwise 0
[u8  count]            // points in this packet, 1..128; otherwise 0
count × {
  [f32 x, y]           // a point of the polygon, in its order
}
```

Total: 44 bytes plus 8 per point. The decoder rejects `points` on any edit but a colshape's commit, `first` or `count`
other than 0 without `points`, `points` outside 3..256, and `count` outside 1..128 or past `points`. Dropped silently (but acknowledged) when there is no
session, `kind` is unknown, the entity is not shown to this player or not in their scope, `action` is unknown, the edit
is of an entity that is not selected or is not at its current revision, values are not finite, the position is outside
the world, an offset is above 1000 on any axis, a rotation's absolute value is above 3600, a pick the resource did not
ask for, or the per-connection limit of 20 at once and 10 per second is exceeded; rejected proposals spend the limit as
well. An entity of another resource is refused the same way.

Which entities can be edited:

- **Vehicle:** the vehicle must be unoccupied. Trains, wrecks, remotely controlled vehicles,
  towed vehicles and vehicles suspended from a winch cannot be edited.
- **Pickup:** the server must be streaming the pickup to the player. The server rejects nonzero rotation
  or a position outside the [pickup bounds](world.md#pickupsync-0x12).
- **Gang zone:** shown to this player (visible to them and in their scope). An edit is refused with a nonzero third
  coordinate on either corner, with min not below max on any axis and with a corner outside world bounds
  (|x|, |y| ≤ 6650).
- **Colshape:** its outline is shown to this player ([ColshapeShape](world.md#colshapeshape-0x95)). An edit is read in
  the terms of its current form (an edit does not change the kind of form) and is refused by the same rules as the
  `ColshapeShape` decoder and those of `dlmp.create_colshape`. A polygon's edit carries all its points, as many as the
  player gives it: points may be added and removed. They go in parts as in `ColshapeShape`: each packet repeats the
  fields before `points`, and the server takes the edit at its last point. A packet that does not go on from the
  previous one of the same edit is refused together with the parts before it, and a packet over the limit drops them
  too; a packet with `first = 0` starts a new edit. An edit of another form that carries points, or a polygon's edit
  without them, is refused at its first packet.

After a refused selection the client receives [EditState](#editstate-0x8f) with the previous selection. The client
keeps the proposed pose of its copy until the next state of the entity:

- **object:** [ObjectState (0x8A)](world.md#objectstate-0x8a); the server sends it for every edit, accepted or refused:
  with a new revision when the resource applied it, with the previous one when not;
- **vehicle:** [VehicleTransform (0x54)](vehicles.md#vehicletransform-0x54); on a refused or unapplied edit the server
  sends the previous pose with the previous `pose_rev` only to the proposer and only if the vehicle is streamed to them;
  other copies and the revision do not change;
- **pickup:** [PickupSync (0x12)](world.md#pickupsync-0x12) the same way: the previous pose with the previous `rev`, only
  to the proposer;
- **zone:** [GangZone (0x71)](world.md#gangzone-0x71) with the previous `rev`, only to the proposer and only if it is
  still shown to them, on the next streaming pass (not a separate pass for each refusal);
- **colshape:** [ColshapeShape (0x95)](world.md#colshapeshape-0x95), the same as a zone.

The selection is visible only to this player; other players' copies show only the pose the server applied.

The session's resource applies an edit: `entity_edit(player, entity, x, y, z, rx, ry, rz)`, then `set_position` and
`set_rotation` of an object, `dlmp.set_vehicle_position` and `dlmp.set_vehicle_rotation` of a vehicle,
`Pickup:set_position` of a pickup; for a zone `entity_edit(player, zone, min_x, min_y, max_x, max_y)` and
`GangZone:set_area`; for a colshape `entity_edit(player, colshape, form)` with a form table as in
`dlmp.create_colshape`, and `Colshape:set_form`. A selection raises `entity_select(player, entity|nil, mode)`, with
`mode` `"select"` or `"pick"`: a pick names an entity for the resource (a parent to attach to, what a reference field
names) and leaves the selection as it was.

Examples: [`entity_edit.bin`](../fixtures/protocol/entity_edit.bin),
[`entity_edit_polygon.bin`](../fixtures/protocol/entity_edit_polygon.bin).

### EditCamera (0x8E)

Where the session camera is. Client → Server, unreliable, latest wins: sent on a move or turn, at most 5 times a
second, and once a second while the camera stays put, only in an open session.

```
[u8  packet_id = 0x8E]
[u32 seq]                       // grows from report to report, wrapping through 0
[f32 x, y, z]
[f32 front_x, front_y, front_z] // view direction; the server normalizes it
```

Total: 29 bytes. Dropped when there is no session, past the limit of 10 at once and 6 per second, when the position is
not finite or above 100000 in absolute value on any axis, when the direction is not finite or shorter than 0.5, or when
`seq` is not newer than the last accepted one (newer means `seq - last`, taken as a signed 32-bit value, is positive;
every session starts over). The value is this player's stream center and readable by the gamemode; it is not
authority.

Example: [`edit_camera.bin`](../fixtures/protocol/edit_camera.bin).

### EditState (0x8F)

The state of the recipient's edit session. Server → Client, reliable event lane, sent on every change of its fields;
critical on open and close. A fresh connection has no session.

```
[u8  packet_id = 0x8F]
[u32 event_id]
[u8  active]           // 1 open, 0 closed; with 0 the other fields are zeros
[f32 grid]             // grid step, meters, 0..1000; 0 = no grid
[f32 angle]            // angle step, degrees, 0..360; 0 = no step
[u8  pick]             // 1: the client sends the next click on an entity as a pick
[u8  selected_kind]    // kind of the selected entity, as EntityEdit.kind
[u32 selected]         // its id, 0 = none
[u8  camera]           // 1: the session's camera starts at the pose below; only on a state with active 1
[f32 x, y, z]          // where the camera starts; zeros with camera 0
[f32 front_x, front_y, front_z]  // the direction it looks along, at least 0.5 long; zeros with camera 0
```

Total: 45 bytes. The decoder rejects steps out of range, non-finite values, an unknown `selected_kind`, `active`, `pick`
or `camera` other than 0 / 1, a camera on a closing state and a camera pose of a state without one. Without a
camera the client starts the session's camera where the player looks; a camera's pose outside the bounds of
[EditCamera](#editcamera-0x8e) is ignored. The steps are only a hint for the tool: an edit is checked by the rules of
[EntityEdit](#entityedit-0x8d), not against the grid.

Example: [`edit_state.bin`](../fixtures/protocol/edit_state.bin).

## The Studio

The Studio is the editing workspace the client draws in its own interface: the library of what can be placed, the
scene list, the inspector, the toolbar and the hints. The session's resource drives it with the messages below and
receives the player's actions; the client draws only what the resource sent and proposes. Decisions are in
[ADR 0073](../adr/0073-native-studio-driven-by-the-editing-resource.md).

Common encodings:

- `str8`: `[u8 len][len bytes of UTF-8]`, no NUL and no control characters (C0, DEL, C1); each field states its most
  bytes. An **id** is 1 to 64 bytes of `A-Z a-z 0-9 _ . -`, as the ids of a map document; a **group key** 1 to 16
  bytes of `a-z 0-9 _`.
- A **catalog key** names an entry of the Studio's library: `source:name`, 3 to 64 bytes, the source one of the names
  below and the name 1 or more bytes of `A-Z a-z 0-9 _ . / -`. The sources: `game` (an object model of the game, the
  name its number), `vehicle` (a vehicle model), `pickup` (a pickup model), `logic` (an entity of a map document:
  `point.spawn`, `point.vehicle_spawn`, `point.checkpoint`, `point.zone`, `label`, `blip`, `marker`, `gang_zone`,
  `colshape.box`, `colshape.sphere`, `colshape.cylinder`, `checkpoint`, `building_removal`), `effect` (a preset
  effect by its name), `building` (a building of the game's map the player picked in the world, the name its
  model number; placed at the building's origin, it removes that building) and `model` (an object model of a running
  resource, the name `<resource>/<model>`, as [ResourceModels](resources.md#resourcemodels-0xb4) loads it). The client lists only the models the installed game can draw.
- A **kind** says what a scene group, a row, a form or a reference is, and the client draws it by its kind: its icon
  and color, fixed by the client like the gizmo's axes, and the tab of the scene list it is on. 0 none, 1 object,
  2 vehicle, 3 pickup, 4 point, 5 label, 6 blip, 7 marker, 8 gang zone, 9 box colshape, 10 sphere colshape,
  11 cylinder colshape, 12 checkpoint, 13 building removal, 14 effect on the Entities tab; 15 rule, 16 variable,
  17 timer on the Logic tab. A group whose rows differ in kind, such as colshapes of several forms, has kind 0 and its
  rows name their own.
- A message too long for one packet goes in **parts**: `[u16 serial][u8 part][u8 parts]` at the start of each, `part`
  below `parts`. The client keeps the parts of the newest serial and shows the message once it has all of them; the
  parts of an older serial are dropped. Serials grow by one per message of that kind, wrapping through 0.

### StudioState (0xAF)

Opens, updates and closes the recipient's Studio. Server → Client, reliable event lane, critical. Sent only within an
edit session; the end of the session closes the Studio too.

```
[u8  packet_id = 0xAF]
[u32 event_id]
[u8  flags]            // bit 0 open (0: closed, every other field zero or empty), bit 1 unsaved changes,
                       // bit 2 a pick is under way: the next click on a row or an entity is a pick,
                       // bit 3 Play starts at the map's first spawn point instead of below the camera
[u32 rev]              // the document's revision: a field edit carries the one its form had
[str8 title]           // the document's name, up to 64 bytes
[u16 undo]             // steps that can be undone
[u16 redo]
[u8  interior]         // the interior the session shows
[str8 selected]        // the selected scene row's id, empty for none
[str8 hint]            // what to do next, up to 160 bytes
[u8  sources]          // the library sources the resource takes: bit 0 game, 1 vehicle, 2 pickup, 3 logic, 4 effect,
                       // 5 building, 6 model
[u8  group_count]      // up to 16
group_count × {
  [str8 key]           // group key
  [str8 label]         // up to 32 bytes
  [u8  kind]           // what its rows are
  [u32 count]          // rows in the group
}
```

The decoder rejects unknown flag or source bits, a closed state with any field set, a malformed `str8`, an id or key
out of its alphabet, an unknown kind and two groups with one key.

Example: [`studio_state.bin`](../fixtures/protocol/studio_state.bin).

### StudioRows (0xB0)

A page of the scene list: the rows of one group, or what a search found. Server → Client, reliable event lane, in
parts; every part repeats the header.

```
[u8  packet_id = 0xB0]
[u32 event_id]
[u16 serial][u8 part][u8 parts]  // parts: 1 to 8
[u8  flags]            // bit 0 a search result
[str8 group]           // its group key; empty for a search
[str8 search]          // the search text, up to 32 bytes; empty unless a search
[u16 page]             // of the group, from 0; 0 for a search
[u32 total]            // rows of the group, or found
[str8 around]          // the id the client scrolls to, empty for none
[u8  row_count]        // in this part, up to 50 in all parts together
row_count × {
  [str8 id]
  [u8  group]          // index of its group in the last StudioState
  [u8  kind]           // its own kind; 0: its group's
  [u8  catalog]        // 0 none, 1 game, 2 vehicle, 3 pickup, 4 model (a resource model's number): what `model` is
  [u16 model]          // 0 with catalog 0
  [str8 name]          // up to 48 bytes; empty: the client names it by its model; a variable's or a timer's row
                       // (by its group's kind) shows it beside the id, which holds the name
  [u8  depth]          // 0 to 64: levels it hangs under another row
  [u8  row_flags]      // bit 0 off: it cannot be picked now (a parent that cannot carry the attached);
                       // bit 1 broken: it names what the document lacks (a rule that stays off)
}
```

Example: [`studio_rows.bin`](../fixtures/protocol/studio_rows.bin).

### StudioForm (0xB1)

The inspector: the selected scene row's typed fields and attributes. Server → Client, reliable event lane, in parts;
every part repeats the header, the items follow in order across the parts.

```
[u8  packet_id = 0xB1]
[u32 event_id]
[u16 serial][u8 part][u8 parts]  // parts: 1 to 48
[u32 rev]              // the document's revision the form shows
[str8 id]              // the row it edits; empty: nothing is selected and no item follows
[str8 title]           // up to 48 bytes; empty: the client names it by its model
[u8  catalog][u16 model]  // as a row's
[u8  kind]             // what it edits
[str8 parent]          // the id of the row it hangs on, empty for none
[u8  form_flags]       // bit 0 it has attributes, bit 1 duplicate, bit 2 delete, bit 3 attach, bit 4 detach,
                       // bit 5 replace model: the actions the resource offers
[u8  item_count]       // in this part, up to 255, and up to 512 in all parts together
item_count × {
  [u8  tag]
  tag 1..5, 7, 8, a field: [str8 group][str8 key][str8 label]  // group and label up to 32 bytes, key a group key
  tag 1 number:  [u8 number_flags][f64 value][f64 min][f64 max]
                 // bit 0 whole, bits 1-2 the axis it shows as (0 none, 1 x, 2 y, 3 z); finite, min <= value <= max
  tag 2 toggle:  [u8 value]                  // 0 / 1
  tag 3 text:    [u8 max_len][str8 value]    // max_len 1..255, the value within it
  tag 4 color:   [u8 color_flags][u24 rgb]   // bit 0 none is allowed, bit 1 it is none now (rgb 0)
  tag 5 choice:  [u8 count][u8 value][count × str8 option]  // 1..32 options of 1..32 bytes, value below count
  tag 6 attribute: [str8 key][str8 value]    // key 1..32 bytes of A-Z a-z 0-9 _, not a digit first;
                                             // value 1..64 bytes
  tag 7 reference: [u8 kind][str8 value][str8 shown][str8 empty][u8 ref_flags]
                 // value: the id of the row it names, empty for none; kind: that row's, 0 when the document lacks
                 // it (or for none); shown: its name, up to 48 bytes, empty with kind 0; empty: up to 48 bytes, what
                 // naming none means, shown for none; when given, the reference may be cleared; ref_flags: bit 0 its
                 // pick takes a row of the Logic tab (a variable or a timer), bit 1 it only leads to the row it names:
                 // a click selects that row, no pick begins (value set, empty empty)
  tag 8 add:     [u8 count][count × str8 option]  // 1..32 options of 1..32 bytes: what can be added here
  tag 9 block:   [str8 group][str8 key][str8 title][u8 block_flags]
                 // title up to 32 bytes; bit 0 remove, bit 1 up, bit 2 down: the actions the resource offers
  tag 10 note:   [str8 group][u8 note_flags][str8 text]  // bit 0 a warning; text 1..160 bytes
  tag 11 link:   [u8 kind][u8 link_flags][f32 x, y, z][str8 name]
                 // a place in the world the form names; bit 0 the source the lines start from, bit 1 waits for
                 // `Map:spawn`; name up to 48 bytes
}
```

Items keep their order, across the parts too. A block holds the fields that follow it in its group, up to the next
block, add, note or group. The client draws a line from each link with bit 0 to every other link; a form without one
draws none. The decoder rejects a key of a field, a block or an attribute that repeats, an item with an empty `id`, an
unknown tag, kind or bit, a link outside the world and a value out of its limits.

Example: [`studio_form.bin`](../fixtures/protocol/studio_form.bin).

### StudioAnswer (0xB2)

The resource's answer to an action, after the messages the action changed. Server → Client, reliable event lane.

```
[u8  packet_id = 0xB2]
[u32 event_id]
[str8 key]             // what it answers: a field key, `attr:<key>`, an action's name (`place`, `save`, ...),
                       // up to 40 bytes
[u8  ok]               // 1 applied, 0 refused
[str8 text]            // why it was refused, or a note of what was done; up to 160 bytes, may be empty
```

The core answers a field edit or a block action made on an older form itself, and the resource never sees it: `ok` 0
and the text `the map changed meanwhile; try again`.

Example: [`studio_answer.bin`](../fixtures/protocol/studio_answer.bin).

### StudioAction (0xB3)

A player's action in the Studio. Client → Server, reliable event lane.

```
[u8  packet_id = 0xB3]
[u32 event_id]
[u8  action]
[u32 rev]              // set_field and block: the form's `rev`; otherwise 0
[str8 target]          // a row id, as the action says; otherwise empty
[str8 key]             // as the action says, up to 64 bytes; otherwise empty
[u8  value_kind]       // 0 none, 1 number, 2 toggle, 3 text
  1: [f64 number]  2: [u8 0/1]  3: [str8 text]   // text up to 255 bytes
[u8  model_count]      // search only, up to 64; otherwise 0
model_count × [u16 model]
[u8  entity_kind]      // select_group: an EntityEdit.kind; otherwise 0
[u8  entity_count]     // select_group only, 1 to 128, each id once and not 0; otherwise 0
entity_count × [u32 id]
[f32 x, y, z][f32 rx, ry, rz]  // place: the pose; place_area: the min corner (x, y, 0) and the max corner
                               // (rx, ry, 0); otherwise zeros
```

| `action` | Name | Target | Key | Value | Checked by the core |
|---|---|---|---|---|---|
| 0 | `undo` | — | — | none | |
| 1 | `redo` | — | — | none | |
| 2 | `save` | — | — | none | |
| 3 | `exit` | — | — | none | |
| 4 | `select` | row id | — | none | |
| 5 | `rows` | row id or empty (`around`) | group key | number: page | the group is in the last StudioState; page whole, 0..10000 |
| 6 | `search` | — | — | text, up to 32 bytes | the models: library entries whose names match the text, as the client found them |
| 7 | `set_field` | the form's id | a field key | as the field's type | the form is the last StudioForm and `rev` its own; number finite, whole when the field is, within its limits; toggle; text within `max_len`; color: a whole number 0..0xFFFFFF, or none where allowed; choice and add: text, one of its options; a reference is set by a pick, and here takes only none, which clears it, when its form gave it `empty` |
| 8 | `set_attr` | the form's id | attribute key | text, 1..64 bytes | the form has attributes; at most 32 of them, counting a new one |
| 9 | `remove_attr` | the form's id | attribute key | none | the form holds that attribute |
| 10 | `duplicate` | the form's id | — | none | the form offers it |
| 11 | `delete` | the form's id | — | none | the form offers it |
| 12 | `attach_begin` | the form's id | — | none | the form offers attach |
| 13 | `pick` | row id | — | none | a pick is under way |
| 14 | `pick_cancel` | — | — | none | a pick is under way |
| 15 | `detach` | the form's id | — | none | the form offers detach |
| 16 | `place` | — | catalog key | none | the source is one the state takes; the position in the world, a rotation's absolute value up to 3600 |
| 17 | `replace` | the form's id | catalog key | none | the form offers replace; the source is one the state takes |
| 18 | `setting` | — | `grid`, `angle`, `interior` or `play_spawn` | number, or a toggle for `play_spawn` | grid 0..1000, angle 0..360, interior whole 0..255 |
| 19 | `pick_begin` | the form's id | a reference's key | none | the form has that reference, and it is not one that only leads to its row |
| 20 | `block` | the form's id | a block's key | number: 0 remove, 1 up, 2 down | the form is the last StudioForm and `rev` its own; the block offers it |
| 21 | `play` | — | — | none | |
| 22 | `reload_models` | — | a resource name, `[a-z0-9_-]`, 1..31 bytes | none | the state takes the `model` source |
| 23 | `place_area` | — | catalog key | none | the source is one the state takes; min below max on both axes, both corners within world bounds (\|x\|, \|y\| ≤ 6650) |
| 24 | `select_group` | — | — | none | entity kind 3 (gang zone); every zone is shown to this player, as an `EntityEdit` selection |

A color set to none is sent as value kind 0. Dropped silently (but acknowledged) when there is no edit session or no
open Studio, the action is unknown, a field is set that the action does not use, a text is malformed, a check above
fails, or the per-connection limit of 30 at once and 20 per second is exceeded; rejected actions spend the limit as
well. "The last StudioForm" is the last one the resource sent: when a form fails to go (the reliable queue is
full), the core drops the one before it as well, and every action on a form is dropped until the next form goes.

The session's resource, and no other, gets `studio_action(player, name, args)` with what the action carries: `args.id`
(the target), `args.key`, `args.value` (a number, a boolean, a string, or nil for a color set to none), `args.page`,
`args.around`, `args.text`, `args.models` (a list), `args.x`, `args.y`, `args.z`, `args.rx`, `args.ry`, `args.rz`
(`place`), `args.min_x`, `args.min_y`, `args.max_x`, `args.max_y` (`place_area`) and `args.entities`, a list of entity
handles (`select_group`). A `select_group` that names a zone not shown to the player, or an entity of another
resource, is refused whole: the resource does not hear it and the core answers with `StudioAnswer` `select_group`,
`ok` 0. A `select_group` from an open Studio within the rate limit thus gets exactly one answer, in order, from the core
or from the resource. The editor's zone
map sends `place_area` for a zone drawn on the empty map and `select_group` for zones selected together; a resource may
answer the latter with one form for all of them, whose field and attribute edits then apply to each.
A `block` action's `args.value` is `"remove"`, `"up"` or `"down"`. A `reload_models` action asks for a reload of the
models of the resource `args.key` names ([ADR 0074](../adr/0074-resource-models.md)); the session's resource
decides whether the server reads them (`dlmp.reload_models`).

Example: [`studio_action.bin`](../fixtures/protocol/studio_action.bin).
