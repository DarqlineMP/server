# World

Server-owned world state shown to each client: pickups, time of day and weather, garage doors, 3D labels, checkpoints,
world markers, radar blips, gang zones, removals of the game's buildings, the sea level, the gravity, the special properties of a world, its flight ceilings, its traffic lights, draw distances, hours and physical properties of object models, the textures of
vehicles, players and actors, colshape outlines, objects, static actors, visual effects and map waypoints. All of it is server-authoritative; the client
reports only pickup touches, its map waypoint and the sea levels it applied. "World bounds" on this page means |x|, |y| ≤ 6650 and z from −200 to
4000.

Every Server → Client packet here travels on the [reliable event lane](README.md#reliable-event-lane): its `event_id`
is the position in the per-recipient stream, acknowledged with the shared
[ClientAck (0x0E)](connection.md#clientack-0x0e). The per-player primitives (Label3D, Checkpoint, WorldMarker, Blip, GangZone,
ColshapeShape, ObjectState, ActorState, EffectState) share one `active` contract: `active = 1` shows the primitive or replaces its shown state,
`active = 0` hides it and only the id matters. Scope (virtual world and interior) is never on the wire.

## Packets

### PickupSync (0x12)

```
[u8  packet_id = 0x12]
[u32 event_id]         // position in the per-recipient Server → Client reliable stream
[u32 pickup_id]        // server pickup id
[u8  active]           // 1 = show (all fields), 0 = remove (only pickup_id matters)
[u32 model]            // an object model from the server's model table, or one of the 50 weapon models (321..373)
[f32 x][f32 y][f32 z]  // world position: |x|, |y| ≤ 4095, z from −200 to 4000
[f32 scale]            // uniform scale 0.1..10; 1.0 = the model's own size
[u8  highlight]        // 1 = the pickup glows (default), 0 = glow off
[u32 rev]              // pose revision, grows with every move; the `rev` an EntityEdit of the pickup carries
```

Total: 35 bytes. Server → Client, reliable event lane, in the same stream as
[ChatMessage (0x08)](ui.md#chatmessage-0x08) and the other reliable packets. The server owns the set of pickups
(`dlmp.create_pickup`, `load_map`) and checks model, position and scale on creation and on every move
(`Pickup:set_position`).

The client drops the whole packet, without an ack, when `active` or `highlight` is neither 0 nor 1, or, with
`active = 1`, when the position or the scale is outside the ranges above. It checks model and position once more before
placing the pickup; it places pickups at a resolution of 1/8 m, which is why |x| and |y| stop at 4095. A show
(`active = 1`) of a pickup already shown to this client replaces it: the client places it anew at the new position or
with the new model. A move is sent as such a show with a new `rev`, as critical, to every client the pickup is shown
to. The correction after a refused edit ([EntityEdit](editor.md#entityedit-0x8d)) is critical as well. A client whose
copy missed a move or kept a refused pose while its removal was still waiting in the queue gets a show at the current
`rev` once the pickup is shown to it again.

**Streaming.** Per player: a pickup is shown while it is within the server's draw distance of the player, in the
player's scope (virtual world and interior) and visible to that player (the game mode can show a pickup to one player
only or hide it from some), and removed when it leaves that distance, turns inactive (waiting for its respawn), is
hidden from the player or is deleted. A new connection receives the visible pickups again.

**Touch and effect.** The pickup's type and reward are not on the wire: the client gives every pickup the same
behavior, applies no effect itself and only detects touches ([PickupTouch](#pickuptouch-0x13)). The touch policy
(`collectible` / `static`) and the respawn are server state. The effect and the decision to consume belong to the
gamemode ([ADR 0019](../adr/0019-pickup-interaction-handoff.md)): it receives `pickup_interact`, consumes the pickup
with `collect_pickup` and grants the effect with grant packets ([GiveWeapon (0x16)](combat.md#giveweapon-0x16),
[GiveHealth (0x17) / GiveArmor (0x18)](combat.md#givehealth-0x17--givearmor-0x18)). The client sees only the pickup
disappearing and the grant packet. `highlight = 0` turns off the pickup's glow.

Example: [`pickup_sync.bin`](../fixtures/protocol/pickup_sync.bin).

### PickupTouch (0x13)

```
[u8  packet_id = 0x13]
[u32 event_id]         // position in the client's Client → Server reliable stream (shared with ClientChat)
[u32 pickup_id]        // server id of the pickup the player touched
```

Total: 9 bytes. Client → Server, reliable event lane: the same Go-Back-N stream as
[ClientChat (0x07)](ui.md#clientchat-0x07), with a shared `event_id` sequence and
[ServerAck (0x0F)](connection.md#serverack-0x0f); the lane guarantees delivery. The client tests its local player
against the pickups the server showed it and sends the event on the outside → inside transition, then retries at a low
rate while the player stays inside the radius and the server has not removed the pickup; it never sends one per frame.

The server does not trust the client's position. It checks the reliable order, that the player is
spawned and alive, that the pickup exists and is active, that the player's last [PlayerSync](player.md#playersync-0x03)
position is within the touch radius, and that the pickup is currently streamed and visible to this player in their
scope: a touch of a pickup never shown to the player, already removed from their view or hidden from them is refused
even from a delayed packet. Touches are idempotent by `pickup_id`: a retransmission after the pickup was removed finds
nothing and does nothing.

An accepted touch never removes the pickup by itself; the server classifies it and hands the interaction to the
gamemode:

- **collectible:** the gamemode receives `PickupInteracted { player, pickup, behavior: Collectible, model }`. It either
  consumes the pickup (`collect_pickup` → `PickupSync active = 0`, plus a respawn if configured) and grants the effect
  (`GiveWeapon` / `GiveHealth` / `GiveArmor` on the collector's reliable event lane), or declines. Until the pickup is
  consumed the client keeps re-touching and the interaction fires again. A gamemode can thus refuse a health or armor
  pickup while the player's last known value is already at its maximum: nothing is consumed or granted, and the pickup
  is collected after the player takes damage.
- **static:** the server accepts the interaction without removing the pickup, once per entry per player: the
  per-pickup, per-player latch clears when the player's last known position leaves the radius. The gamemode receives
  `PickupInteracted { …, behavior: Static, model }`.

See [ADR 0019](../adr/0019-pickup-interaction-handoff.md).

Example: [`pickup_touch.bin`](../fixtures/protocol/pickup_touch.bin).

### SetTime (0x21)

```
[u8  packet_id = 0x21]
[u32 event_id]         // position in the per-recipient Server → Client reliable stream
[u8  hours]            // time of day, 0..=23
[u8  minutes]          // 0..=59
```

Total: 7 bytes. Server → Client, reliable event lane, to one player, in the same stream as
[SetWanted (0x11)](player.md#setwanted-0x11) and [SetSkin (0x20)](player.md#setskin-0x20). The client stops its clock at
this time and holds it there; the value overrides the time from [ServerHello (0x02)](connection.md#serverhello-0x02)
until the next `SetTime` or `RunClock` or the end of the connection.

`SetTime` carries either the player's own time of day or the frozen half of the global clock policy (see
[RunClock](#runclock-0x23)). The server keeps a player's own time until the gamemode resets it; until then the global
clock's `SetTime` and `RunClock`, resyncs included, skip that player. Freezing the global clock sends `SetTime` to every
other player, as critical, and a reset sends the global clock to the player: `SetTime` while it is frozen, `RunClock`
while it runs. Both the server and the client decoder reject hours outside `0..=23` and minutes outside `0..=59`.

Example: [`set_time.bin`](../fixtures/protocol/set_time.bin).

### SetWeather (0x22)

```
[u8  packet_id = 0x22]
[u32 event_id]         // position in the per-recipient Server → Client reliable stream
[u8  weather]          // weather id, 0..=22
```

Total: 6 bytes. Server → Client, reliable event lane, to one player, alongside `SetTime`. The client switches to
`weather` at once whenever the target changes and holds it. Both the server and the client decoder reject an id above
22: the client indexes its weather table by it, and `0..=22` is the complete set the game has.

`SetWeather` carries either the player's own weather or the world weather. The server keeps a player's own weather until
the gamemode resets it, which sends the world weather. A change of the world weather goes to every player without its
own, as critical, since no resync heals a lost one.

Example: [`set_weather.bin`](../fixtures/protocol/set_weather.bin).

### RunClock (0x23)

```
[u8  packet_id = 0x23]
[u32 event_id]         // position in the per-recipient Server → Client reliable stream
[u8  hours]            // authoritative time of day, 0..=23 (the phase on establish, the target on resync)
[u8  minutes]          // 0..=59
[u32 minute_ms]        // real milliseconds per game minute, 10..=3_600_000; 1000 is the game's own rate
```

Total: 11 bytes. Server → Client, reliable event lane, in the same stream as `SetTime` / `SetWanted`. It switches the
client to a free-running clock: the client stops holding the time, runs the clock at `minute_ms` per game minute from
`hours:minutes` and lets the sky change smoothly. The running clock is one global, server-owned policy, sent per
recipient without a time of its own (see [SetTime](#settime-0x21)). The server keeps the authoritative clock and sends
`RunClock` on connect (when the clock runs), on a change of mode or rate, as a periodic resync every 45 s, and to a player
whose own time is reset.

The client treats the first packet, and any packet with a different `minute_ms`, as a hard establish: it sets the rate
and jumps to the given time. Later packets are a resync: a small drift is corrected by briefly adjusting the clock's
rate, a large one (after a pause or a menu) by jumping to the given time.

Lanes: a mode change (run, freeze, the establish on connect) is critical and must arrive; the periodic resync is
droppable, since a lost snapshot is fixed by the next. A frozen clock has no resync, which is why the freeze
(`SetTime`) is critical. [SetTime](#settime-0x21) returns the clock to frozen at `HH:MM`. The server validates `0..=23`,
`0..=59` and `minute_ms` in `10..=3_600_000`; the client decoder does the same.

Real time has no packet of its own: it is `RunClock` with `minute_ms = 60000` (one real minute per game minute), with
`hours` and `minutes` taken from the server's wall clock at a fixed UTC offset; every resync carries the exact real
time.

Example: [`run_clock.bin`](../fixtures/protocol/run_clock.bin).

### GarageDoors (0x51)

```
[u8  packet_id = 0x51]
[u32 event_id]      // position in the per-recipient Server → Client reliable stream
[u64 open]          // bit id set = the door of game garage id is open; id 0..=49, bits 50..63 = 0
```

Total: 13 bytes. Server-wide doors of the game's garages; all are closed by default, and the gamemode opens and closes
them with `dlmp.set_garage_open`. The door of an open mod shop or Pay'n'Spray
([ADR 0140](../adr/0140-mod-shops-and-resprays.md)) is the server's own: it stays open and shuts while the garage works
on a vehicle. Garages have no function on the client: the server repairs, resprays and tunes, bombs and vehicle storage
do not work, and a door is only physics. The initial mask travels in
[ServerHello (0x02)](connection.md#serverhello-0x02), where the client sets the doors at once; this packet goes on an
actual change, to every connected client, as critical, and the door moves at the game's own speed and with its sound.
The client decoder rejects this packet (and `ServerHello`) with any bit at 50 or above.

Example: [`garage_doors.bin`](../fixtures/protocol/garage_doors.bin).

### Label3D (0x66)

A 3D text label shown to the recipient. Server → Client, reliable event lane, per player: `active = 1` on show and on
every change, `active = 0` on hide (only `label_id` matters). The server decides what is shown: the same scope, within
`draw_distance` of the label, and at most the 256 nearest. A label attached to a player is not shown to that player; a
label with a single viewer is shown only to that viewer. An attached label is shown only while its entity is streamed
to the recipient and is hidden after the entity is: the wire carries only its offset. The server reconciles on every
change of a label and once a second; the client itself hides a label farther than `draw_distance`.

```
[u8  packet_id = 0x66]
[u32 event_id]
[u32 label_id]         // monotonic, never reused (one counter shared with Blip, GangZone and Checkpoint)
[u8  active]
[u32 color]            // 0xRRGGBB
[f32 x, y, z]          // position; when attached, the offset from the entity
[f32 draw_distance]    // (0, 300]
[u8  attach_kind]      // 0 none, 1 player, 2 vehicle
[u32 attach_id]        // player_id or vehicle_id
[u8  text[256]]        // UTF-8, NUL-terminated; `\n` breaks the line
```

Total: 291 bytes. The decoder rejects `active` other than 0 / 1 and, with `active = 1`, a color, position, distance or
`attach_kind` out of range. A label attached to an entity the client is not shown is not drawn. Deleting the attached
entity or the label's viewer deletes the label.

Example: [`label_3d.bin`](../fixtures/protocol/label_3d.bin).

### Checkpoint (0x67)

The recipient's checkpoint. Server → Client, reliable event lane, per player, with the same `active` contract. Shown
while the player is in its scope; up to 16 per player.

```
[u8  packet_id = 0x67]
[u32 event_id]
[u32 checkpoint_id]
[u8  active]
[u8  kind]             // 0 normal, 1 race, 2 race_finish, 3 air, 4 air_finish
[f32 x, y, z]
[f32 next_x, y, z]     // where it points; equal to the position when there is no next point
[f32 radius]           // (0, 100]
[u32 color]            // 0xRRGGBB
```

Total: 43 bytes. The server computes entry and exit from the last accepted [PlayerSync](player.md#playersync-0x03)
position of a living, spawned player; the client reports nothing. A ground checkpoint is a cylinder: `radius`
horizontally and `max(radius, 5)` up and down; an air checkpoint is a sphere. Death and a change of scope count as an
exit. Lua events: `checkpoint_enter`, `checkpoint_leave`; deleting a checkpoint and the player leaving raise none.
Crossings are limited to 20 at once and 4 per second per connection: past that, the check waits for the next frame or
tick.

Example: [`checkpoint.bin`](../fixtures/protocol/checkpoint.bin).

### WorldMarker (0xBF)

A marker drawn in the world. Server → Client, reliable event lane, per player, with the same `active` contract. Shown
while the player is in its scope; a marker with a single viewer is shown only to that viewer. Of the cylinders, arrows
and rings the recipient gets the 12 nearest, of the coronas the 32 nearest.

```
[u8  packet_id = 0xBF]
[u32 event_id]
[u32 marker_id]        // one counter shared with Label3D, Blip, GangZone and Checkpoint
[u8  active]
[u8  kind]             // 0 cylinder, 1 arrow, 2 ring, 3 corona
[f32 x, y, z]          // within the world bounds
[f32 size]             // (0, 100], meters
[u32 color]            // 0xRRGGBB
[u8  alpha]
[f32 target_x, y, z]   // the point a ring faces; equal to the position: the ring faces east
```

Total: 44 bytes. The decoder rejects `active` other than 0 / 1 and, with `active = 1`, a kind, position, size or color
out of range or a target that is not finite.

- A cylinder stands on the ground or the water below its position; an arrow is a cone pointing down that sits on a
  surface within 1.5 m below its position, at half its size, and is not drawn within 1.6 m of the camera; a ring is upright; a corona is a glow at its position.
- The game draws cylinders, arrows and rings in 32 slots that the client's checkpoints share: a race checkpoint takes
  two slots, any other checkpoint one, the arrow of a vehicle objective one. A marker that finds no slot is not drawn
  until one frees up; coronas take no slot.

The server computes entry and exit from the last accepted [PlayerSync](player.md#playersync-0x03) position of a living,
spawned player in the marker's scope, and for a marker with a single viewer only of that player; the client reports
nothing. A cylinder is a tube of radius `size` from its position up to `size` above it; the other kinds are spheres of
radius `size`. Death and a change of scope count as an exit. Lua events: `world_marker_enter`, `world_marker_leave`;
deleting a marker and the player leaving raise none. Crossings share the checkpoints' limit of 20 at once and 4 per
second per connection.

Example: [`world_marker.bin`](../fixtures/protocol/world_marker.bin).

### Blip (0x68)

A marker on the radar and the map. Server → Client, reliable event lane, per player, with the same `active` contract.
Shown while the player is in the blip's scope (for an attached blip, the entity's scope) and, if the gamemode set a
`draw_distance`, within it (a shown blip is hidden 10 m past it); at most the 100 nearest. A blip attached to a player
is not shown to that player and waits until both that player and the recipient have spawned for the first time.

```
[u8  packet_id = 0x68]
[u32 event_id]
[u32 blip_id]
[u8  active]
[u8  sprite]           // icon 1..63, 0 = a dot in `color`; always 0 when attached
[u32 color]            // 0xRRGGBB
[f32 x, y, z]          // when attached, where the entity was by the server's data
[u8  attach_kind]      // 0 none, 1 player, 2 vehicle
[u32 attach_id]
[f32 size]             // multiplier of the normal dot or icon size, 0.25..4
[u8  flags]            // bit 0: pulses on the pause map; bit 1: short range, on the radar only within its range, on the map always
```

Total: 37 bytes. The decoder rejects `size` outside 0.25..4 (or not a number), unknown `flags` bits and, with
`active = 1`, a nonzero `sprite` on an attached blip; the radar never pulses. An attached blip follows its entity while
the entity is shown to the client. Otherwise it stands at `x, y, z`, updated at most once a second when the entity has
moved more than 5. Coordinates of every primitive are within world bounds: the decoder rejects others, so a blip on a
player outside the bounds stays at the last valid position.

Example: [`blip.bin`](../fixtures/protocol/blip.bin).

### GangZone (0x71)

A colored world rectangle on the radar and the map. Server → Client, reliable event lane, per player, with the same
`active` contract. Shown while the player is in the zone's scope and the zone is visible to them (to everyone or to
this player), with no distance limit; at most the 1024 nearest by center. A repeated show with the same `zone_id`
replaces the zone. A later `zone_id` is drawn over an earlier one.

```
[u8  packet_id = 0x71]
[u32 event_id]
[u32 zone_id]
[u8  active]
[u8  flashing]         // 0 or 1
[u32 color]            // 0xRRGGBB
[u8  alpha]            // 0..255
[u32 flash_color]      // 0xRRGGBB; used while flashing
[f32 min_x, min_y]
[f32 max_x, max_y]     // greater than min on both axes
[u32 rev]              // zone revision, grows with every change; the `rev` an EntityEdit of the zone carries
```

Total: 40 bytes. With `active = 1` the decoder rejects a color out of range, a degenerate rectangle and corners outside
world bounds. While `flashing`, the color moves smoothly from `color` to `flash_color` and back over 1024 ms with a
constant alpha; the client keeps the phase. A new connection receives its zones again; a show or hide set for a player
is discarded when the player leaves.

Example: [`gang_zone.bin`](../fixtures/protocol/gang_zone.bin).

### BuildingRemoval (0xAB)

A removal of the game's own buildings ([ADR 0071](../adr/0071-building-removal-by-world-scope.md)). Server → Client,
reliable event lane, per player, with the same `active` contract. Applied while the player is in the removal's scope,
with no distance limit; at most the 1024 nearest by center. A [TeleportPlayer](player.md#teleportplayer-0x15) is
preceded on the lane by every removal change of its destination, so a client that looks for the ground there already
has them; the teleport fails with a full queue if they do not fit. A removal added after the teleport can still take
away what a ground teleport stood the player on: a client that is still settling looks for the ground again.

```
[u8  packet_id = 0xAB]
[u32 event_id]
[u32 removal_id]
[u8  active]
[i32 model]            // 0..19999, or -1: every model
[f32 x, y, z]          // center of the sphere
[f32 radius]           // m: above 0, up to 1000; up to 250 with model -1
```

Total: 30 bytes. With `active = 1` the decoder rejects a model out of range, a non-finite value, a center outside world
bounds and a radius out of range. The client also ignores a model its game build does not place and any removal past
1024 active ones. A building matches when its model is `model` (any, for -1) and its origin lies
within the sphere. The client hides the look and the collision of every matching building while at least one active
removal covers it, including buildings the game creates again later, and brings back what no removal covers any more.
A new connection receives its removals again, and the client brings back every building when a connection ends.

Example: [`building_removal.bin`](../fixtures/protocol/building_removal.bin).

### WaterLevel (0xAC)

The sea level of the player's world scope ([ADR 0072](../adr/0072-sea-level-by-world-scope.md)). Server → Client,
reliable event lane, per player. Sent when the level of the player's scope changes and when the player moves to a scope
with another level. A new connection starts with the game's own sea and receives the level of its scope if one is set.

```
[u8  packet_id = 0xAC]
[u32 event_id]
[u8  set]              // 1: the sea is at `level`; 0: the game's own sea
[f32 level]            // m, -100..900; ignored with set = 0
```

Total: 10 bytes. No two WaterLevels share an `event_id`. At most 32 WaterLevels a client has not confirmed
with [WaterApplied](#waterapplied-0xad) are outstanding; a change past that waits, and the client then receives the
level its scope has at that moment. With `set = 1` the decoder rejects a non-finite level and a level out of range. The client moves every
vertex of the game's sea within the map, |x| and |y| under 3000, to `level`: what the player sees and where bodies swim
and float. The sea beyond the map's edge, lakes, rivers and pools above the sea and water inside interiors keep the
game's heights. With `set = 0`, and when a connection ends, the client gives the sea back its own heights. Once the
game holds the level, the client sends [WaterApplied](#waterapplied-0xad); a client that receives several levels before
its next frame applies only the last.

Example: [`water_level.bin`](../fixtures/protocol/water_level.bin).

### WaterApplied (0xAD)

The client applied the sea level of a [WaterLevel](#waterlevel-0xac). Client → Server, reliable event lane. It travels
on the same ordered stream as the client's reports, so every report the client sent under an earlier level reaches the
server before it.

```
[u8  packet_id = 0xAD]
[u32 event_id]         // position in the Client → Server reliable stream
[u32 level_event]      // event_id of the WaterLevel whose level the client applied
```

Total: 9 bytes. The level replaces every level sent before it. The server judges a vehicle drowning the client reports
against the last level the client applied this way and every level sent to it since, however late the report comes.
Movement is judged against the level the client acknowledged more than a second ago and every one sent since. Dropped silently (but acknowledged) when `level_event` names no level sent to this connection and not
applied yet. Never relayed to anyone.

Example: [`water_applied.bin`](../fixtures/protocol/water_applied.bin).

### WorldGravity (0xBD)

The gravity of the player's world scope ([ADR 0093](../adr/0093-world-gravity-by-world-scope.md)). Server → Client,
reliable event lane, per player. Sent when the gravity of the player's scope changes and when the player moves to a
scope with another gravity. A new connection starts with the game's gravity and receives the gravity of its scope if one
is set.

```
[u8  packet_id = 0xBD]
[u32 event_id]
[f32 gravity]          // units per step²; 0.008 = the game's; -0.1..0.1, finite, otherwise the packet fails decoding; < 0 pulls up
```

Total: 9 bytes. The client applies the gravity to every object and actor it steps and to every vehicle without its own
gravity ([`VehicleGravity`](vehicles.md#vehiclegravity-0xe1)), its copies of other players' vehicles included: each physics step the game pulls them by `gravity` instead of 0.008. An empty vehicle at rest, which
the game no longer steps, is woken when the gravity changes, and every frame while it is below 0. The client caps each
vehicle's speed just under 5 units per step and stops its climb 25 m below the top of the world, so its frames stay
within the bounds of [VehicleFrame](vehicles.md#vehicleframe-0x3a) under any gravity and after one is reset. A
WorldGravity waits while the player's body has no gravity of its own and 32 of its physics commands await their echo,
so the [SetGravity](player.md#setgravity-0x91) that follows it can go out with it. Player bodies keep the gravity
of [SetGravity](player.md#setgravity-0x91) and of `PlayerTraits.gravity`. When a connection ends, the client goes
back to the game's gravity. There is no confirmation packet: the server judges a vehicle's frames against the gravity
the client acknowledged more than a second ago and every one sent since. At most 32 WorldGravities the client has not
acknowledged for a second are outstanding; a change past that waits, and the client then receives the gravity its scope
has at that moment.

Example: [`world_gravity.bin`](../fixtures/protocol/world_gravity.bin).

### WorldProperties (0xDD)

The special properties of the player's world scope
([ADR 0137](../adr/0137-world-properties-by-world-scope.md)). Server → Client, reliable event lane, per player. Sent when
the properties of the player's scope change and when the player moves to a scope with others. A new connection starts
with none and receives those of its scope if any is on.

```
[u8  packet_id = 0xDD]
[u32 event_id]
[u8  properties]       // bit 0 cars on water, bit 1 flying cars, bit 2 high bunny hop, bit 3 high jump; others = decoding fails
```

Total: 6 bytes. The client applies the properties to every player and vehicle it steps, its copies of other players and
their vehicles included, and turns off those whose bit is 0. When a connection ends, it turns all of them off.

- **Cars on water.** A car keeps to the surface of the water and drives on it as on a road.
- **Flying cars.** A car with a driver moves by the flight model of a plane: the throttle gives thrust, and the driver's
  controls pitch, roll and yaw it. Its speed is held to 1.5 units per step (75 m/s).
- **High bunny hop.** The hop of a bicycle is five times as hard: up to 60 m/s off the ground.
- **High jump.** A player's jump is ten times as hard. Its first step moves up at about 1.2 units per step (60 m/s);
  from the second on, the game holds the climb to 0.25 units per step (12.5 m/s).

There is no confirmation packet: the server judges frames by every property in the sets the client may run, which are the
one it acknowledged more than a second ago and all sent since, and for 30 s after a property is gone. While a client may
run flying cars, a car may move and climb at 80 m/s, or at the limit of its handling if that is higher. With high
hops, a bicycle may climb at 20 m/s on average, or at the limit of its handling if that is higher, and at 62 m/s under a
gravity lighter than the game's. With high jumps, a player may climb at 12.5 m/s under such a gravity. At most 32
WorldProperties the client has not acknowledged for a second are outstanding; a change past that waits, and the client
then receives the set its scope has at that moment.

Example: [`world_properties.bin`](../fixtures/protocol/world_properties.bin).

### WorldCeilings (0xDE)

How high jetpacks and aircraft fly in the player's world scope
([ADR 0138](../adr/0138-flight-ceilings-by-world-scope.md)). Server → Client, reliable event lane, per player. Sent when
the ceilings of the player's scope change and when the player moves to a scope with others. A new connection starts with
the game's own and receives those of its scope if any is set.

```
[u8  packet_id = 0xDE]
[u32 event_id]
[u8  set]              // bit 0 jetpack, bit 1 aircraft; others = decoding fails
[f32 jetpack]          // meters above the ground, 0..=3000; 0 while its bit is 0
[f32 aircraft]         // height in the world, m, 0..=3000; 0 while its bit is 0
```

Total: 14 bytes. A ceiling whose bit is set and that is out of range or not a number fails decoding. One whose bit is 0
is the game's own: 100 m for a jetpack, 800 m for an aircraft, and bands of their own for remote-controlled aircraft.
The client applies the ceilings to every player and vehicle it steps, its copies of other players and their vehicles
included. When a connection ends, it goes back to the game's own.

- **Jetpack.** Above the ceiling the climb loses its thrust over 20 m. The ground is what lies under the client's camera,
  roofs and trees included. A jetpack that climbs without a pause swings up to about 25 m past the ceiling.
- **Aircraft.** The ceiling holds planes, helicopters, remote-controlled aircraft and the cars of a world of flying cars.
  Above it wings and rotors lose their lift with height, and the vehicle flies on by its inertia.

There is no confirmation packet: the server judges vehicle frames by the highest aircraft ceiling the client may run,
among the one it acknowledged more than a second ago and all sent since. It takes an aircraft up to 120 m past the
ceiling and a flying car up to 200 m, and cuts a height above that. A flight that is higher when it comes under the
ceiling keeps its height for 5 s and then falls at 10 m/s or faster. The check does not apply under a gravity lighter
than the game's, to a vehicle on a tow or a winch, in the water or frozen, nor below 540 m to one that has wheels on the
ground or does not move. The jetpack's ceiling is not checked. At most 32 WorldCeilings the client has not acknowledged
for a second are outstanding; a change past that waits, and the client then receives the ceilings its scope has at that
moment.

Examples: [`world_ceilings.bin`](../fixtures/protocol/world_ceilings.bin),
[`world_ceilings_aircraft.bin`](../fixtures/protocol/world_ceilings_aircraft.bin).

### WorldGameSpeed (0xDF)

How fast the game runs in the player's world scope ([ADR 0139](../adr/0139-game-speed-by-world-scope.md)). Server →
Client, reliable event lane, per player. Sent when the speed of the player's scope changes and when the player moves to
a scope with another one. A new connection starts at 1 and receives the speed of its scope if one is set.

```
[u8  packet_id = 0xDF]
[u32 event_id]
[f32 speed]            // seconds of game time per second; 1 = the game's own; 0.1..=3, otherwise the packet fails decoding
```

Total: 9 bytes. The client runs everything the game plays at this speed: physics, animations, weapons and effects, its
copies of other players and their vehicles included. It holds the speed over any change the game makes itself, at 1 too.
A frame advances the game by up to 60 ms times the speed (60 ms below 1). When a connection ends, the client goes back to
1.

Every speed in a frame stays per physics step of 20 ms of game time, so a body covers `speed` times that in real time.
Times the server sends stay in real time, among them the minute of `RunClock`, the moves of objects, the transitions of
`SetCamera` and the fire interval of a world weapon. Played times of animations (`elapsed_ms` of `ApplyAnimation` and
`ActorState`) and their durations are in game time.

There is no confirmation packet: the server judges what the client sends by the speeds it may run at, the one it
acknowledged more than a second ago and all sent since. At most 32 WorldGameSpeed the client has not acknowledged for a
second are outstanding; a change past that waits, and the client then receives the speed its scope has at that moment.

Example: [`world_game_speed.bin`](../fixtures/protocol/world_game_speed.bin).

### TrafficLights (0xE0)

What the traffic lights show in the player's world scope ([ADR 0142](../adr/0142-traffic-lights.md)). Server → Client,
reliable event lane, per player. Sent to every player as it joins, when the lights of its scope change and when it moves
to a scope with others.

```
[u8  packet_id = 0xE0]
[u32 event_id]
[u8  north_south]      // lights for traffic that drives north or south: 0 green, 1 yellow, 2 red, 3 off,
                       // 4 blinking yellow, 5 = the cycle
[u8  east_west]        // the same for traffic that drives east or west
[u8  pedestrians]      // 0 walk, 2 stop, 3 off, 5 = the cycle
[u16 phase_ms]         // how far the cycle was when the packet was made, 0..=32767
```

Total: 10 bytes. Another code, 5 in only some of the three fields, or a phase past the cycle fails decoding. The client
counts the phase on from the moment it receives the packet, in real time at any game speed, and starts over at 32768. While the
cycle runs or a way blinks, the server sends the packet again every 45 s, or as soon after that as the player's queue has
room, and the client takes the new phase.

| Phase, ms | North-south | East-west | Pedestrians |
|---|---|---|---|
| 0 | green | red | stop |
| 10000 | yellow | red | stop |
| 12000 | red | green | stop |
| 22000 | red | yellow | stop |
| 24000 | red | red | walk |
| 30768 | red | red | stop, blinking: dark for the first 300 ms of every 800 |

Blinking yellow is lit for the first 1024 ms of every 2048 ms of the phase. The stop signal of the `pedestrians` field does
not blink. A light that was knocked over is dark. Before the first packet and after the connection ends, the client shows
the game's own lights.

Examples: [`traffic_lights.bin`](../fixtures/protocol/traffic_lights.bin),
[`traffic_lights_fixed.bin`](../fixtures/protocol/traffic_lights_fixed.bin).

### ModelDrawDistances (0xB6)

Draw distances of object models ([ADR 0085](../adr/0085-model-draw-distance.md)). Server → Client, reliable event lane,
to every connection. Sent on each change, and after a connect, once the connection has the models of the running
resources ([ResourceModels](resources.md#resourcemodels-0xb4)) and before any object is shown to it, in parts of up to
128 entries while any model has a distance. A new connection starts with every model at the game's own distance.

```
[u8  packet_id = 0xB6]
[u32 event_id]
[u8  count]            // 1..128 entries
[768 entries]          // 128 × (u16 model, f32 meters), the first `count` used, the rest zero
```

Total: 774 bytes. `model` is 1..19999; `meters` is 1..750, or 0 for the game's own distance. The decoder rejects a
`count` out of range, a model or distance out of range, a non-finite distance and a non-zero byte after the last entry.
Each entry replaces what the client had for its model. The server keeps at most 1024 models with a distance, so a
newcomer gets at most 8 parts.

The client draws every entity of an object model with a distance, the objects the server shows and the game's own
buildings of that number, while the camera is within the distance and not beyond it, from its next frame; scaled
objects of the model follow it too. The game's buildings draw no further than the detailed map around the camera
whatever the distance; the merged meshes of the far map keep the game's look, and so does a part of a building the
game draws at any distance or hands over to the merged mesh of its area. A number that is not an object model
on the client, and a resource model that has not loaded yet, has no effect until it is one. A distance changes only
what is drawn: collision, streaming and every rule stay as they are. With 0, and when a connection ends, the client
gives the model the game's own distance back.

Example: [`model_draw_distances.bin`](../fixtures/protocol/model_draw_distances.bin).

### ModelHours (0xC2)

Hours of the day of timed object models ([ADR 0104](../adr/0104-hours-of-time-models.md)). Server → Client, reliable
event lane, to every connection. Sent when the hours in force for a model change, and after a connect, once the
connection has the models of the running resources ([ResourceModels](resources.md#resourcemodels-0xb4)) and before any
object is shown to it, in parts of up to 128 entries while any model has hours set. A new connection starts with every
model at its own hours.

```
[u8  packet_id = 0xC2]
[u32 event_id]
[u8  count]            // 1..128 entries
[512 entries]          // 128 × (u16 model, u8 on, u8 off), the first `count` used, the rest zero
```

Total: 518 bytes. `model` is 1..19999; `on` is 0..23 and `off` 0..24, different from `on`, or both are 0xFF for the
model's own hours. The decoder rejects a `count` out of range, a model or hours out of range, and a non-zero byte after
the last entry. Each entry replaces what the client had for its model. The server holds at most 1024 values over every
model and resource and sends one entry a model, so a newcomer gets at most 8 parts.

The client draws every object of a timed model with hours while the player's clock is at or past `on` and before `off`,
through midnight when `off` is smaller, the objects shown and those shown later, from a few frames after the packet.
The game's map buildings of the number do not follow the hours. A number that is not a timed object model on the
client, and a resource model that has not loaded yet, has no effect until it is one. Hours change only what is drawn:
collision, streaming and every rule stay as they are. With 0xFF, and when a connection ends, the client gives the model
its own hours back.

Example: [`model_hours.bin`](../fixtures/protocol/model_hours.bin).

### ModelPhysics (0xC8)

Physical properties of game object models ([ADR 0109](../adr/0109-physical-properties-of-game-object-models.md)).
Server → Client, reliable event lane, to every connection. Sent when the properties in force for a model change, and
after a connect, before any object is shown to it, in parts of up to 32 entries while any model has properties set. A
new connection starts with every model at the game's properties.

```
[u8  packet_id = 0xC8]
[u32 event_id]
[u8  count]            // 1..32 entries
[992 entries]          // 32 × (u16 model, u8 set, 7 × f32 value), the first `count` used, the rest zero
```

Total: 998 bytes. `model` is 1..19999. Bit `i` of `set` (0..6) says that value `i` is set; bit 7 is `fixed`. The values,
in order, with the range of a value that is set:

| # | Property | Range | Meaning |
|---|---|---|---|
| 0 | `mass` | 1..90000 | Mass, kg |
| 1 | `turn_mass` | 0.001..1000000 | How hard the object is to turn |
| 2 | `air_resistance` | 0..1 | The share of its speed the object keeps against the air at each step |
| 3 | `elasticity` | 0..1 | How much the object bounces |
| 4 | `submerged` | 1..1000 | The percentage of the object under water when it floats |
| 5 | `uproot_limit` | 0..100000 | How hard a hit must be to tear a post-like object off its base |
| 6 | `damage_multiplier` | 0..100 | How much damage a collision does to the object |

A value that is not set is zero. `fixed` keeps the objects where they stand whatever hits them and comes without
`mass`. `set = 0` gives the model the game's properties back. The decoder rejects a `count` out of range, a model out
of range, a set value out of its range or not finite, a value that is not set and not zero, `fixed` with `mass`, and a
non-zero byte after the last entry. Each entry replaces what the client had for its model. The server holds at most
1024 values over every model and resource and sends one entry a model, so a newcomer gets at most 26 parts.

A property that is not set keeps the game's value for the model. The client gives every object of the model the
properties: the objects of the game's map already in the world and those created later, from the frame after the
packet. When `mass` is set and `submerged` is not, the object floats as deep as with the game's values. The objects the
server places stay fixed and protected whatever the properties. A number that is not an object model with physical
properties on the client has no effect. With `set = 0`, and when a connection ends, the client gives the model the
game's properties back.

Example: [`model_physics.bin`](../fixtures/protocol/model_physics.bin).

### SurfaceProperties (0xC9)

Properties of the game's surfaces ([ADR 0110](../adr/0110-collision-surfaces-and-surface-properties.md)). Server →
Client, reliable event lane, to every connection. Sent when the properties in force for a surface change, and after a
connect, before the player enters the world, in parts of up to 64 entries while any surface has properties set. A new
connection starts with every surface at the game's properties.

```
[u8  packet_id = 0xC9]
[u32 event_id]
[u8  count]            // 1..64 entries
[448 entries]          // 64 × (u8 surface, u8 set, i8 wet_grip, u8 adhesion, u8 skidmarks, u8 bullet_effect,
                       //       u8 switches), the first `count` used, the rest zero
```

Total: 454 bytes. `surface` is 0..178, the number of the [catalog of surfaces](../catalog/surfaces.md). Bit `i` of `set`
says that property `i` is set:

| Bit | Property | Value | Meaning |
|---|---|---|---|
| 0 | `wet_grip` | −100..100 | How much the grip of tyres changes in full rain, in hundredths of it |
| 1 | `adhesion` | 0..5 | How it slides against other surfaces, tyres included: rubber, hard, road, loose, sand, wet |
| 2 | `skidmarks` | 0..2 | The marks tyres leave: normal, mud, sand |
| 3 | `bullet_effect` | 0..4 | What a bullet throws up where it hits: none, sparks, sand, wood, dust |
| 4 | `shoot_through` | bit 0 of `switches` | Bullets pass through it |
| 5 | `see_through` | bit 1 of `switches` | The camera passes through it |
| 6 | `steep_slope` | bit 2 of `switches` | Characters cannot jump up it |
| 7 | `climbable` | bit 3 of `switches` | Characters can climb onto it |

A value or switch that is not set is zero. `set = 0` gives the surface the game's properties back. The decoder rejects
a `count` out of range, a surface out of range, a value out of its range, a value or a switch that is not set and
not zero, and a non-zero byte after the last entry. Each entry replaces what the client had for its
surface. The server holds at most 1024 values over every surface and resource and sends one entry a surface, so a
newcomer gets at most 3 parts.

A property that is not set keeps the game's value for the surface. The client gives the surface the properties from the
frame after the packet, for every collision of it: the map's, the server's objects' and the resource models'. A bullet
with `bullet_effect` 0 leaves no hole or debris either. With `set = 0`, and when a connection ends, the client gives the
surface the game's properties back.

Example: [`surface_properties.bin`](../fixtures/protocol/surface_properties.bin).

### EntityTextures (0xB9)

The whole set of textures of one vehicle, player, actor or object ([ADR 0087](../adr/0087-entity-textures.md)). Server → Client,
reliable event lane. A client gets it once the entity is shown to it, after the entity's show, whenever the set it has
of that entity is not the current one: when the set changes while the entity is shown, and at the next show after it
changed while hidden. A client keeps the set of an entity while the entity is hidden from it, until another
EntityTextures of the entity replaces it; a player's set also goes when the player leaves. A player gets its own.

```
[u8  packet_id = 0xB9]
[u32 event_id]
[u8  kind]             // 0 vehicle, 1 player, 2 actor, 3 object
[u32 id]               // the vehicle, player, actor or object id
[u32 player_token]     // the player's connection generation; 0 for the other kinds
[u8  count]            // 0..16 entries; 0 clears the entity's textures
[1088 entries]         // 16 × 68 bytes, the first `count` used, the rest zero
```

Total: 1103 bytes. Entry: `[u16 image]` the number of an image ([ResourceImages](resources.md#resourceimages-0xba)) or a
screen ([ResourceScreens](resources.md#resourcescreens-0xc3)) of a running start, not 0; `[u8 target]`; `[u8 reserved = 0]`; `[u8 name[64]]`. `target` 0 names a texture of a game model: `name` is its
name or a pattern of names as [ResourceTextures](resources.md#resourcetextures-0xb5) gives it, `[a-z0-9_-]` with `*`
and `?` in a pattern, 1..63 bytes, NUL-padded, and a name without a `_var<N>` suffix also covers its variants. Of the
entries that name a surface's texture, the one named as the texture itself comes first, then the one named as the base
of its variant, then of the patterns that match it the one that sorts first. `target` 1 names a material of a resource model by its name
in the model file ([Material names](resources.md#material-names)): 1..63 bytes of UTF-8 without control characters,
NUL-padded. `target` 2, on a vehicle only, is the livery of its body; `name` is zero. The decoder rejects a `kind` above
3, a `player_token` other than 0 on a vehicle, an actor or an object, a player `id` of 1000 or more, a `count` above 16, an image
number 0, a target above 2, a non-zero `reserved`, a `name` its target does not take, a target twice and a non-zero byte
after the last entry.

A client draws each image on the entity's actor once the image has loaded, in place of what the entity's model draws
there: a name on the slots whose color is that texture, a material name on the material of that name in the resource
model the client draws the entity as (an entity of no resource model, and a model without such a material, ignore it), a
livery on the slots of the vehicle's first color, tinted by that color and following each change of it. Because a client
finds a material by its name in the model file it loaded, an entity texture stays on its material through a [reload of
the model](resources.md#resourcefiles-0x96) that moves the material to another slot. The surface keeps its relief and
shininess. An entity's texture takes precedence over a texture of its model
([ResourceTextures](resources.md#resourcetextures-0xb5)). An image number the client does not know, and one that did not
load, leaves that part of the entity in its model's look. A new actor of the entity (a stream-in, a skin change, a
vehicle created again) is dressed again. Textures change only what is drawn.

A number of a screen draws the screen's frame as an image once the screen has one; until then that part of the entity
keeps its model's look. An entity shown to the client asks for its screens at its distance from the camera, which
decides the screens it renders ([ResourceScreens](resources.md#resourcescreens-0xc3)). A slot of an object that its
[ObjectState](#objectstate-0x8a) material dresses keeps that material.

Examples: [`entity_textures.bin`](../fixtures/protocol/entity_textures.bin),
[`entity_textures_object.bin`](../fixtures/protocol/entity_textures_object.bin).

### EntityEffects (0xCD)

The whole set of effects of one vehicle, player, actor or object ([ADR 0107](../adr/0107-surface-effects.md)), as
[EntityTextures](#entitytextures-0xb9) is the set of its textures. Server → Client, reliable event lane. A client gets it
on the same terms as EntityTextures: once the entity is shown, whenever the set it has is not the current one; it keeps
the set while the entity is hidden from it, and a player's set goes when the player leaves. A player gets its own.

```
[u8  packet_id = 0xCD]
[u32 event_id]
[u8  kind]             // 0 vehicle, 1 player, 2 actor, 3 object
[u32 id]               // the vehicle, player, actor or object id
[u32 player_token]     // the player's connection generation; 0 for the other kinds
[u8  count]            // 0..16 entries; 0 clears the entity's effects
[1088 entries]         // 16 × 68 bytes, the first `count` used, the rest zero
```

Total: 1103 bytes. Entry: `[u16 effect]` the number of an effect of a running start
([ResourceEffects](resources.md#resourceeffects-0xcb)), not 0; `[u8 target]`; `[u8 reserved = 0]`; `[u8 name[64]]`.
`target` 0 names a texture of a game model and 1 a material of a resource model, as in EntityTextures. The decoder rejects
a `kind` above 3, a `player_token` other than 0 on a vehicle, an actor or an object, a player `id` of 1000 or more, a
`count` above 16, an effect number 0, a target above 1, a non-zero `reserved`, a `name` its target does not take, a
target twice and a non-zero byte after the last entry.

A client draws each effect over the surfaces of the entity's actor that the entry names, over its images, in place of
the effects of its model there, with the material its declared properties choose. An effect number the client does not
know leaves those surfaces with their own look; a scrolling effect leaves a skinned mesh with its own look. A new
actor of the entity is dressed again. Effects change only what is drawn.

Example: [`entity_effects.bin`](../fixtures/protocol/entity_effects.bin).

### AnimationReplacements (0xBC)

The whole set of clips of the game one player or actor plays a clip of a resource's animation block in place of
([ADR 0088](../adr/0088-resource-animations.md)). Server → Client, reliable event lane, critical. A client gets it once
the player or actor is shown to it, after its show, whenever the set it has is not the current one: when the set changes
while it is shown, and at the next show after it changed while hidden. A client keeps the set while the player or actor
is hidden from it, until another AnimationReplacements replaces it; a player's set also goes when the player leaves, an
actor's set is cleared when the actor is removed. A player gets its own.

```
[u8  packet_id = 0xBC]
[u32 event_id]
[u8  kind]             // 1 player, 2 actor
[u32 id]               // the player or actor id
[u32 player_token]     // the player's connection generation; 0 for an actor
[u8  count]            // 0..24 entries; 0 gives every clip of the game back
[1056 entries]         // 24 × 44 bytes, the first `count` used, the rest zero
```

Total: 1071 bytes. Entry: `[u8 lib[16]]` the game's animation block, printable ASCII without spaces or a dot, 1..15
bytes, NUL-padded; `[u8 name[24]]` the game's clip, printable ASCII without spaces, 1..23 bytes, NUL-padded; `[u16 block]`
the number of a block of a running start ([ResourceAnimations](resources.md#resourceanimations-0xbb)), not 0; `[u16 clip]`
the clip's index in that block's file, below 256. The decoder rejects a `kind` other than 1 or 2, a `player_token` other
than 0 on an actor, a player `id` of 1000 or more, a `count` above 24, a bad block or clip name, a block number 0, a clip
index of 256 or more, the same game clip twice (letter case ignored) and a non-zero byte after the last entry.

Wherever the game plays the clip `lib`/`name` for that player's or actor's ped from its animation group (idle, walk, run,
fight and weapon clips the game picks by itself), the client plays the block's clip instead, from the same share of its
length: a clip playing when the set arrives is swapped at once. Blending, speed and the game's decisions stay the
game's. A clip played by name ([ApplyAnimation](player.md#applyanimation-0x2b), an actor's animation) is not replaced.
The clip moves the bones it has sequences for. An entry whose block number the client does not know or has not loaded,
whose clip index is past the block's clips or whose game block the client does not have, leaves the game's clip. A new
ped of the player or actor (a stream-in, a skin change) gets the set again. Replacements change only what is drawn.

Example: [`animation_replacements.bin`](../fixtures/protocol/animation_replacements.bin).

### ColshapeShape (0x95)

The outline of a colshape: only its form; who is inside is known only to the server. Server → Client, reliable event
lane, per player, with the same `active` contract. Shown while the resource shows it to this player (`Colshape:show`,
to nobody by default) and the player is in the colshape's scope; at most the 256 nearest by the form's center. Shows
leave 32 slots of the send queue free; the rest follow in later passes. The client draws the outline only during an
edit session ([EditState](editor.md#editstate-0x8f)).

```
[u8  packet_id = 0x95]
[u32 event_id]
[u32 colshape_id]
[u8  active]
[u8  form]             // 0 sphere, 1 cylinder, 2 box (axis-aligned), 3 polygon
[f32 a_x, a_y, a_z]    // sphere: center; cylinder: center of the base; box: min; polygon: (0, 0, floor)
[f32 b_x, b_y, b_z]    // sphere: (radius, 0, 0); cylinder: (radius, height, 0); box: max; polygon: (0, 0, roof)
[u32 rev]              // form revision, grows with every change; the `rev` an EntityEdit of the colshape carries
[u16 points]           // polygon: its points in all, 3..256; otherwise 0
[u16 first]            // polygon: the index of this packet's first point; otherwise 0
[u8  count]            // polygon: points in this packet, 1..128; otherwise 0
count × {
  [f32 x, y]           // a point of the polygon, in its order
}
```

Total: 44 bytes plus 8 per point. A polygon is a prism: the simple polygon through its points on the ground plane, in
either winding, from the floor up to the roof. Its points go in parts of up to 128: the packets of one form follow each
other on the lane, each repeats the fields before `points`, and `first` goes on from where the previous packet ended
(0, then 128). The client takes the form when its last point arrives; a packet that does not go on from the previous
one of the same colshape and revision drops the parts gathered so far. The server queues all packets of a form or
none.

With `active = 1` the decoder rejects an unknown `form`, non-finite values, a radius or height not above 0 or above
12000, nonzero fields the form does not use, a box whose min is not below its max on any axis, `a` (for a box, also `b`)
outside world bounds, a polygon whose floor is not below its roof, `points`, `first` and `count` other than 0 on a form
that is not a polygon, a polygon's `points` outside 3..256, `count` outside 1..128 or past `points`, and a point outside
world bounds at the floor or the roof. That the points form a simple polygon is the server's check. A new connection
receives its outlines again; a show set for a player is discarded when the player leaves.

Examples: [`colshape_shape.bin`](../fixtures/protocol/colshape_shape.bin),
[`colshape_shape_polygon.bin`](../fixtures/protocol/colshape_shape_polygon.bin).

### ObjectState (0x8A)

Shows, changes and hides an object. Server → Client, reliable event lane, per player, with the same `active` contract.
An object is shown while the player is in its scope, within its stream distance of the player's stream center, and
among the 12000 nearest; a `viewer` limits it to one player. An attached object is shown together with its parent: the
parent is shown to this player (a player is always shown to themselves) and the player is in the parent's scope. A
chain counts against the limit as a whole, with its parent objects, or not at all. Shows leave 32 slots of the send
queue free; the nearest go first, the rest in following passes. Before a landing, shows also take those slots except
one kept for [TeleportPlayer (0x15)](player.md#teleportplayer-0x15), and go before hides, except that a client holding
12000 objects gets the hide of one it leaves behind before each new show; if there is no room for the
floor (up to 31 objects), the teleport is refused and changes nothing. A change of the parent's interior resends the
shown object with the new `interior`. A show of a shown object with another `model` is a model change
([ADR 0105](../adr/0105-changing-the-model-of-an-object-or-a-vehicle.md)): the recipient removes its copy and places the
new model where the object is, and the objects attached to it follow it.

```
[u8  packet_id = 0x8A]
[u32 event_id]
[u32 object_id]        // monotonic, never reused
[u8  active]
[u16 model]            // with active = 1, from the server's model table or a weapon model (321..373)
[f32 x, y, z]          // current pose; the offset from the parent when attached
[f32 rx, ry, rz]       // degrees, absolute value up to 3600; relative to the parent when attached
[i32 interior]         // 0..255: the interior of the object's scope or of its parent
[u8  attach_kind]      // 0 none, 1 player, 2 vehicle, 3 object
[u32 attach_id]        // player_id, vehicle_id or object_id; 0 when attach_kind is 0
[u32 move_ms]          // time left to the target, 0 = standing; up to 3600000
[f32 to_x, to_y, to_z] // movement target
[f32 to_rx, to_ry, to_rz]
[u32 rev]              // object revision; echoed by EntityEdit
[u8  bone]             // 0 = the body's root; 1..17 = a body bone of the player (only with attach_kind = 1)
[u8  broken]           // 0 intact, 1 broken; never on a bone
[u8  collision]        // 1 collides, 0 players, vehicles and shots pass through it; 0 with active = 0
[f32 scale]            // with active = 1, times the model's size: 0.1..10
[u32 pose_rev]         // changes when the gamemode places or moves the object anew
[u8  material_count]   // 0..16; 0 with active = 0
material_count × {
  [u8  slot]           // 0..15, ascending, each once
  [u8  flags]          // bit 0 color, bit 1 source; at least one
  [u32 color]          // 0xRRGGBB with bit 0; 0 without
  [u16 source_model]   // an object model 1..19999 with bit 1; 0 without
  [u8  source_slot]    // 0..15 with bit 1; 0 without
}
```

Total: 89 bytes plus 9 a material slot. With `active = 1` the decoder rejects `model`, `attach_kind`, `interior` and `move_ms` out of range,
non-finite values, a position or target outside world bounds, an offset above 1000 on any axis, movement of an
attached object, `bone` above 17, a nonzero `bone` not on a player, `broken` or `collision` other than 0 / 1, a broken
object on a bone, the satchel's model (363) on an object (`attach_kind = 3`), and `scale` out of 0.1..10. It rejects a material list that breaks any rule above, in any state. The client
checks the model against its own game build and does not create anything that is not an object model or a weapon
model. A weapon model has no collision: players, vehicles and shots pass through its object.
With `bone = 0` the offset is from the body's root. An object's rotation is `Rz(rz) Rx(rx) Ry(ry)`; the world pose of
an attached object is the parent's pose multiplied by its own (offset and rotation), and of a parent player only the
heading counts.

**Bones.** `bone` values:

| bone | body part | bone | body part |
|---|---|---|---|
| 1 | spine | 10 | right foot |
| 2 | head | 11 | right calf |
| 3 | left upper arm | 12 | left calf |
| 4 | right upper arm | 13 | left forearm |
| 5 | left hand | 14 | right forearm |
| 6 | right hand | 15 | left clavicle |
| 7 | left thigh | 16 | right clavicle |
| 8 | right thigh | 17 | neck |
| 9 | left foot | | |

Offset (meters) and rotation are in the bone's own frame. Every client holds the object on the bone of its own copy of
the player, so the object follows animation, death, respawn and skin changes. Only clients know the bone's pose: the
server treats the object as standing at the player's root (streaming, `detach`). An object on a bone carries no other
objects, there is no `attach_in_place` onto a bone, and an object on a bone has no collision.

**Breaking.** Only the gamemode breaks and restores an object (`Object:set_broken`), only for a model the game can break
(flag `b` of the server's model table, 299 models) or a resource model with a broken look
([ADR 0083](../adr/0083-breakable-timed-animated-resource-models.md)), and never on a bone; repeating the current
state sends nothing. A broken object of a resource model draws its broken look in place, without collision.
Shots, explosions and vehicles do not break the client's copies. A shown copy going from `broken` 0 → 1 breaks in front
of everyone, with the game's debris and without its explosion (the gamemode creates a barrel's explosion itself with
[CreateExplosion (0x5A)](combat.md#createexplosion-0x5a)); an object shown already broken appears at once without a
model or collision; 1 → 0 places the copy again intact, with its whole chain. A broken object stays an object: it moves,
carries others and streams like an intact one, but has no collision.

**Collision.** Only the gamemode turns an object's collision off and on (`Object:set_collision`, `collision` of
`dlmp.create_object` and of a map document); repeating the current state sends nothing. A copy with `collision = 0`
stands in the world without collision: players, vehicles and shots pass through it, nobody stands on it, and a place
or a movement into a player does not push the player out. A change applies to the shown copy in place, with what hangs
on it, and a player who arrives later gets the current state with the show. A broken object, an object on a bone and
an object of a weapon model have no collision whatever `collision` says. The server counts no shot at an object over
the time it had no collision ([WeaponShot (0x09)](combat.md#weaponshot-0x09)). The game drops a satchel stuck to an object without collision,
and a client would drop an object of the satchel's model the same way, so the server never hangs one on an object.

**Scale.** `scale` sizes the object about the model's origin, its look and its collision alike: players stand on it and
shots stop at it at that size, and the server checks a shot at the object within the model's reach times `scale`. Only
the gamemode sets it, for a model that can take another size (the server's model table marks the 219 that keep their
own: the models with a damaged look or a time of day; a resource model keeps its own too), never past the collision
sphere of the largest model at its own size (927.5 m), and at most 256 pairs of model and scale other than 1 are in the
world at once, so the client can hold a scaled copy of every one. A scaled copy shows none of the model's lights and
particles. Offsets of attached objects stay in meters of the parent's frame and do not scale with it; on a bone,
`scale` sizes the look alone, as the object has no collision there. A change of `scale` resends the object.

**Materials.** The model is drawn in material slots, one material each, numbered as the game's mesh numbers them (a
crate has one, a vending machine five). `materials` lists the slots this object wears differently, and every other
object of the model keeps the model's look. `color` tints the slot's material the way the game tints its own colored
materials: the texture is multiplied by it. `source_model` and `source_slot` put the material of that slot of another
object model on the slot whole (texture, relief and shine) over the slot's own shape; with both, the color tints that
material. A material of light (signs, screens) takes no color. A slot the model lacks, or a source slot the source model
lacks, keeps the model's look; so does a source model the client's build does not place as an object. Only the gamemode
sets them, and objects in the world wear the materials of at most 64 source models at once, so a client loads few of
them. A change resends the object, with every slot it wears.

**Movement and authority.** The server is the authority: copies never move or break by themselves, and the client never
reports on an object. Movement is uniform and linear in position and angles; the server computes the end itself
(`object_move_end`), and a repeated show carries the time left. The client runs the movement on its own clock from the
packet's arrival and meets the end in the same pose, so there is no packet for the end. A player standing on a moving
object is carried by their own client, and their frames carry that position. `pose_rev` changes with every place,
rotation, movement, stop, attach and detach the gamemode sets, and stays when the object is shown again for any other
reason (a look, a size, breaking, scope): the client carries its player along the gap between its own pose and the
shown one only while `pose_rev` stays, never across a place set anew. Only the last of several shows of an object
waiting for a frame may be applied, so the revision, not the movement's target, tells the two apart.

**Ordering around spawns.** The objects nearest the landing point go before
[TeleportPlayer (0x15)](player.md#teleportplayer-0x15) in the same queue.
[SpawnPlayer (0x2A)](player.md#spawnplayer-0x2a) and [RespawnPlayer (0x0D)](player.md#respawnplayer-0x0d) travel
outside that queue, so the server holds the grant until every object at the spawn point is queued and the client has
acknowledged those objects and every [ModelPhysics (0xC8)](#modelphysics-0xc8) and
[SurfaceProperties (0xC9)](#surfaceproperties-0xc9) queued by then, then sends it on its own. Properties queued later
do not hold the grant and may arrive after it. The client places everything it has received before the landing. When
the parent goes, the object is deleted with its whole chain; a player's death and respawn and a vehicle's respawn do
not detach. A new connection receives its objects again.

Example: [`object_state.bin`](../fixtures/protocol/object_state.bin).

### ActorState (0xA8)

Shows, changes and hides a static actor: a character that stands where the server places it, plays the animation the
server sets, and takes damage, dies and fires only as the server says ([ADR 0124](../adr/0124-actor-health-and-attacker-reported-hits.md)). Server → Client, reliable event lane, per player, with the same `active` contract. An
actor is shown while the player is spawned, in the actor's scope, within 150 units of the player's stream center, and
among the 100 nearest. Shows leave 32 slots of the send queue free; the nearest go first, the rest in following passes.
Hides do not wait for queue room, so an actor never stays behind in a world or interior the player has left; ahead of a
[TeleportPlayer (0x15)](player.md#teleportplayer-0x15), the actors the player would not hold at the destination are
hidden first on the same stream. Any change of the actor resends it with a new `rev`; a resend that stops the
receiver's animation, changes the actor's seat or takes a resource clothing item off it does not wait for queue room
either, so it reaches the receiver ahead of a [VehicleOccupancy](vehicles.md) that gives the seat to a player, and ahead
of the [ResourceRemove](resources.md#resourceremove-0x97) of the item's resource.

```
[u8  packet_id = 0xA8]
[u32 event_id]
[u32 actor_id]         // monotonic, never reused
[u8  active]
[u32 model]            // a skin, as in SetSkin
[u16 variant]          // appearance variation, >= 1
[f32 x, y, z]
[f32 heading]          // degrees, -360..360
[u32 rev]              // actor revision
[u32 anim_rev]         // changes when the animation is set or cleared
[u8[32] lib]           // animation library, NUL-padded ASCII; empty = no animation
[u8[32] name]          // animation name, NUL-padded ASCII
[f32 delta]            // blend-in rate, > 0 with an animation
[u8  flags]            // as in ApplyAnimation
[u32 time]             // ms, 0 = to the end, or forever when looped
[u32 elapsed_ms]       // how long the animation has played by now
[u8  weapon]           // weapon type in its hands, 0 = none
[u8  aim]              // 0 = none, 1 = the point aim_x..z, 2 = the player aim_player
[f32 aim_x, aim_y, aim_z]
[u32 aim_player]       // player id with aim = 2, 0xFFFFFFFF otherwise
[u32 aim_player_token] // connection generation of aim_player, 0 otherwise
[u32 vehicle_id]       // the server vehicle it sits in, 0 = it stands at x, y, z
[u8  seat]             // 0 = driver; 0 when it stands
[u8  on_ground]        // 1 = stands on the surface under x, y, z
[u16 clothes[17]]      // the actor's outfit, as in PlayerClothes
[u8  combat]           // bit 0 vulnerable, bit 1 dead, bit 2 firing
```

Total: 180 bytes. With `active = 1` the decoder rejects `variant` 0, a position outside world bounds, a non-finite or
out-of-range `heading`, a `combat` with a bit above 2, a `lib` without a `name` or the reverse, a name that fills its field, an animation whose
`delta` is not finite and positive, a `weapon` other than 0, 1..15 (melee) or 22..33 (hand guns up to the rifle), an
`aim` above 2, an aim point outside world bounds, a `seat` without a vehicle, an `on_ground` above 1 and a `clothes`
entry that [PlayerClothes](player.md#playerclothes-0xb7) rejects. The client checks `model` against its own skin table,
or takes it as a resource ped model ([Ped model files](resources.md#ped-model-files)), and creates nothing for a model
that is neither.

- `model` and `variant` follow [SetSkin (0x20)](player.md#setskin-0x20): the same pair gives the same look on every
  client. An actor of model 0 wears `clothes` as a player wears its [PlayerClothes](player.md#playerclothes-0xb7); a new
  actor is in the default outfit.
- The client restarts the animation only when `anim_rev` changes; a resend with the same `anim_rev` moves or restyles
  the actor and leaves the animation playing. `lib`, `name`, `delta`, `flags` and `time` have the meaning they have in
  [ApplyAnimation (0x2B)](player.md#applyanimation-0x2b). A receiver that is shown the actor later seeks the animation
  by `elapsed_ms`.
- A timed animation that does not freeze ends by itself after `time`. The server then sends the actor again without
  it, with a new `anim_rev`, so a receiver that started it late, after a delayed show, stops it too. Unknown animation
  names are a silent no-op on the client.
- The actor keeps its collision and does not move when pushed. A vehicle running into it changes nothing, and
  [WeaponShot](combat.md#weaponshot-0x09) reports no target for it.
- Without `vulnerable` a weapon hit, a blow, an explosion or a fire changes nothing and plays no reaction. A
  `vulnerable` actor plays the reaction on every copy, and the attacker reports its own hit
  ([ActorDamage](combat.md#actordamage-0xd1)); health and armor stay with the server and are not sent.
- With `dead` the actor plays the default death and lies where it fell, or slumps in its seat when it sits in a
  vehicle; a receiver that is first shown it dead shows it lying at once. It takes no hit, does not aim and does not fire. A resend without `dead` stands it up where it is,
  with its animation from the start.
- `z` is the height of the character's center, and the actor stands there. With `on_ground` a standing actor is put
  on the surface found from 2 units above that point down to 3 units below its feet, so a height taken a little off
  the ground still stands it on the ground; with no surface in that range, or before the collision there is loaded,
  it stays at `z`.
- The actor holds `weapon`. With an aim it raises the weapon toward the target and turns to face it; a player target
  is followed while that player, of the connection `aim_player_token` names, is shown to the receiver, and the weapon
  is lowered while the player is not. A newcomer given the id of a player who left is never the target. An actor in a
  vehicle does not aim.
- With `firing` an aiming actor that holds a hand gun (22..33) fires it at the weapon's own pace with unlimited rounds:
  each receiver fires its own copy of each shot, a ray from the muzzle to the target with a spread of up to 5 % of the
  distance, at the poor skill tier, and a player the ray hits reports the damage
  ([DamageReport](combat.md#damagereport-0x0b) with an actor attacker).
- With `vehicle_id` the actor sits in `seat` of that vehicle wherever the vehicle goes, and is shown by the vehicle's
  position and world instead of its own. The seat belongs to the actor: the server refuses it to players, including a
  jack (see [VehicleEnterRequest](vehicles.md)). Before the vehicle is shown to the receiver, and while its copy is
  made again after a respawn, the actor stands where it was. A seat the actor no longer has is left at once; the
  actor takes a new one only when nobody sits in it on the receiver. A vehicle in which an actor drives still goes to an
  unoccupied-vehicle syncer.

Example: [`actor_state.bin`](../fixtures/protocol/actor_state.bin).

### EffectState (0xAE)

Plays and stops a preset visual effect: smoke, a flare, dust or water at a point or on a player or vehicle. Server →
Client, reliable event lane, per player, with the same `active` contract. An effect is shown while the player is
spawned, in the effect's scope, within 200 units of the player's stream center, and among the 128 nearest; an effect
already shown counts as nearer (0.8 of its distance) and stays until 210 units, so a player among effects at about the
same distance does not stop and start them. An attached effect takes its entity's scope and distance and is shown only
while the entity is streamed to the recipient, or is the recipient itself. Hides do not wait for queue room; shows leave
32 slots of the send queue free, nearest first, the rest in following passes. An effect never changes: the server only
shows and hides it.

```
[u8  packet_id = 0xAE]
[u32 event_id]
[u32 effect_id]        // monotonic, never reused
[u8  active]
[u8  effect]           // 1 smoke, 2 smoke_small, 3 flare, 4 dust, 5 fountain, 6 hydrant
[f32 x, y, z]          // position; when attached, the offset from the entity's origin
[u8  attach_kind]      // 0 none, 1 player, 2 vehicle
[u32 attach_id]        // player_id or vehicle_id
[u32 remaining_ms]     // how long it plays from now, 1..3600000; 0 = until hidden
```

Total: 32 bytes. With `active = 1` the decoder rejects an `effect` outside 1..6, a non-finite position, a position
outside world bounds without an entity, an offset above 50 on any axis with one, an `attach_kind` above 2 and a
`remaining_ms` above 3600000.

- The effect is purely visual on the client: it causes no damage or fire, has no collision and stops no shot.
- The offset turns with the entity. The client plays the effect at the entity's current pose every frame; while the
  entity is not here, nothing plays, and the effect starts again once it is.
- The client stops a timed effect when `remaining_ms` has run out by its own clock, and the server hides it when its
  duration ends. A recipient shown the effect later gets what is left of it; an ended effect is never shown again.
- The server removes an effect when its duration ends, when the player it is on leaves, when the vehicle it is on is
  removed and when its resource stops. A new connection is shown the current effects again.
- The client plays at most 32 at once and drops a show past that.

Example: [`effect_state.bin`](../fixtures/protocol/effect_state.bin).

### WorldWeaponState (0xD5)

Shows, changes and hides a world weapon: a hitscan weapon that stands in the world on its own, with nobody holding it, aims
and fires as the server says ([ADR 0126](../adr/0126-projectiles-and-world-weapons-of-the-server.md)). Server → Client,
reliable event lane, per player, with the same `active` contract. A world weapon is shown while the player is spawned, in
its scope, within 350 units of the player's stream center (as far as the longest range a gamemode gives a weapon), and
among the 64 nearest. Hides do not wait for queue room, and neither does a change that stops it firing, so a copy never
keeps firing in a world the player left or after the gamemode stopped it; other shows and changes leave 32 slots of the
send queue free, nearest first, the rest in following passes. Any change resends it with a new `rev`.

```
[u8  packet_id = 0xD5]
[u32 event_id]
[u32 weapon_id]        // monotonic, never reused
[u8  active]
[u8  weapon]           // a hitscan weapon: 22..34 or 38
[f32 x, y, z]
[f32 rx, ry, rz]       // degrees, absolute value up to 3600, as an object's rotation
[u8  interior]         // the interior of its scope
[u32 rev]              // world weapon revision
[u8  aim]              // 0 none (along its rotation), 1 the point, 2 the player, 3 the vehicle
[f32 aim_x, aim_y, aim_z] // the point with aim = 1, zeros otherwise
[u32 aim_id]           // the player or vehicle with aim = 2 / 3, 0 otherwise
[u32 aim_token]        // the player's connection generation with aim = 2, the vehicle's life (0..255) with aim = 3, 0 otherwise
[u8  firing]           // 1: it fires at its pace
[u32 shots]            // single shots it fired so far
[u16 interval_ms]      // time between two shots while it fires, 15..60000
```

Total: 68 bytes. The decoder rejects an `aim` above 3, a field the aim does not use that is not zero, an aim point outside
world bounds, a vehicle life above 255 and an `active` or `firing` other than 0 / 1 in any state; with `active = 1` also a
`weapon` that is not a hitscan weapon, a non-finite position or one outside world bounds, a rotation that breaks the
object rule and an `interval_ms` out of range.

- The client shows the weapon's model as an object without collision: players, vehicles and shots pass through it. With
  no aim it turns by `rx, ry, rz` and fires along its forward axis, the +Y of `Rz(rz) Rx(rx) Ry(ry)`: `rz` turns it as a
  heading (0 north), `rx` tilts it up. With an aim it turns toward the point, toward the receiver's copy of the player of
  `aim_token` (the receiver itself included), or toward its copy of the vehicle of that life, and fires at it; while no
  such copy is here it fires along its rotation.
- While `firing`, each receiver fires its own copy at the weapon's pace, every `interval_ms`, with unlimited rounds: a ray
  from the model's muzzle along the line to the aim with a spread of up to 5 % of a unit direction, at the std skill tier
  (the game's own fire of a weapon nobody holds), with the game's muzzle flash, tracer, impact and fire sound. A player the
  ray hits reports the damage ([DamageReport](combat.md#damagereport-0x0b) with a world weapon attacker); a vehicle takes
  it as from any shot.
- `shots` counts the single shots the gamemode fired. A receiver fires one shot for each increase since it was first shown
  the weapon, toward the aim of the state that counted it, before it applies the next state; a receiver shown it later
  fires none of the earlier ones. It fires at most 8 in a frame and the rest in the next frames, still toward the aim of
  the state that counted them but from where the weapon stands then; of more than 64 waiting it fires the last 64, and a
  hide drops the ones still waiting.
- The server removes a world weapon when its resource stops; the aim at a player ends when that player leaves, at a
  vehicle when it is removed. A new connection is shown the current weapons again.

Example: [`world_weapon_state.bin`](../fixtures/protocol/world_weapon_state.bin).

### PlayerWaypoint (0x9D)

The waypoint on the player's map as the client has it now. Client → Server, reliable event lane. The client sends it on
every change: a click on the map, removal, removal by the game on arrival, a waypoint set by
[SetWaypoint](#setwaypoint-0x9e).

```
[u8  packet_id = 0x9D]
[u32 event_id]         // position in the Client → Server reliable stream
[u8  active]           // 1 = a waypoint at pos, 0 = no waypoint
[f32 x, y]             // meters; meaningful with active = 1
```

Total: 14 bytes. Dropped silently (but acknowledged) when the player is not spawned yet, `active` is neither 0 nor 1, a
coordinate is not a number or outside ±3000, or it repeats what the server already holds: a point within 1 m of the
held one, or "none" again. An accepted change raises `player_waypoint` within a per-connection limit of 5 at once and
2 per second; past it, the server still holds the new waypoint, and an event with the latest one fires when the limit
allows. Never relayed to anyone.

Example: [`player_waypoint.bin`](../fixtures/protocol/player_waypoint.bin).

### SetWaypoint (0x9E)

A waypoint the gamemode puts on the player's map. Server → Client, reliable event lane, to one player; it replaces the
player's waypoint, and `active = 0` removes it. The server holds it as the player's waypoint at once without raising
`player_waypoint`; the client's answering `PlayerWaypoint` is not a change. A `PlayerWaypoint` the client sent before it
set this waypoint may arrive after it: it raises `player_waypoint` with its own point, and the answer to `SetWaypoint`
raises another one with the new point.

```
[u8  packet_id = 0x9E]
[u32 event_id]
[u8  active]
[f32 x, y]             // meters, ±3000
```

Total: 14 bytes. The client rejects `active` other than 0 / 1 and a point outside ±3000, and sets the waypoint once the
player is spawned. The game does not accept every point; the following [PlayerWaypoint](#playerwaypoint-0x9d) reports
what was actually set.

Example: [`set_waypoint.bin`](../fixtures/protocol/set_waypoint.bin).
