# Vehicles

Server-owned vehicles: streaming, seats, the driving and syncing of vehicle state, weapons, towing, the helicopter winch,
trains, remote-controlled vehicles, destruction and damage, and the gamemode's commands for health, parameters, tuning,
handling, transform and colors. The server owns every vehicle's existence and life; the controlling player (the driver,
or for a vehicle without a driver its syncer) reports its motion, damage and destruction, and the server checks, stores
and relays them.

## Packets

### VehicleSync (0x36)

```
[u8  packet_id = 0x36]
[u32 event_id]          // position in the per-recipient Server → Client reliable stream
[u32 vehicle_id]        // the server's vehicle id
[u8  active]            // 1 = show (all fields apply), 0 = hide (only vehicle_id matters)
[u16 model]             // vehicle model, 400..=611, or a resource vehicle model (see below)
[f32 x][f32 y][f32 z]   // world position: the spawn point, or the vehicle's origin with flags bit4
[f32 heading]           // spawn heading, degrees
[u8  color1][u8 color2] // primary / secondary color index, 0..=127
[f32 health]            // vehicle health
[u8  flags]             // bit0 = wrecked, bit1 = drowned (only with bit0); trains: bit2 = faces along the track
                        // (clockwise), bit3 = derailed, bit5 = the game does not derail it; bit4 = moved
[u8  epoch]             // the vehicle's generation (life)
[VehicleDamageStatus damage] // 18 bytes, see VehicleDamage
[u16 params]            // bit0 engine, bit1 lights, bit2 locked, bit3 magnet, bit4 small magnet, bit5..9 as in
                        // VehicleParams
[u8  doors]             // doors open by the last command: bit = bonnet, boot, LF, RF, LR, RR
[u32 relay_seq]         // the vehicle's relay serial at the time of the show; 0 on a hide
[u16 health_rev]        // revision of the last gamemode health command the show includes
[u16 damage_rev]        // the same for the damage command
[u32 tractor_id]        // the vehicle towing this one; 0xFFFFFFFF = not hitched
[u32 lifter_id]         // the helicopter whose winch carries this one; 0xFFFFFFFF = none
[u16 part]              // the moving part at relay_seq, as VehicleState.part; 0 on a hide
[u8  gear]              // the landing gear, as VehicleState.gear; 0 on a hide
[i16 turret_yaw]        // the turret, as VehicleState.turret_yaw and turret_pitch; 0 on a hide
[i16 turret_pitch]
[u16 siren_rev]         // revision of the last gamemode siren switch, as VehicleParams.siren_rev
[u16 pose_rev]          // revision of the last gamemode transform, as VehicleTransform.pose_rev
[u16 gear_rev]          // revisions of the last gamemode landing gear, turret and moving part commands, as
[u16 turret_rev]        // VehicleMovingParts carries them
[u16 part_rev]
[u8  extra1][u8 extra2] // the extras it shows, 0..=5, 0xFF = none
[u8  dirt]              // dirt level, 0 (clean) ..= 15
```

Total: 93 bytes. **Authority:** the server owns a vehicle's existence, model, spawn position, heading, colors, extras, dirt
level and world scope. The gamemode creates and destroys vehicles (`dlmp.create_vehicle` / `destroy_vehicle`); a resource is the
cleanup owner of its vehicles, and stopping it removes them. A `model` outside 400..=611 is a resource vehicle model
announced in [ResourceModels (0xB4)](resources.md#resourcemodels-0xb4) before the show; the server applies every rule
of its base to the vehicle, and a client that has not loaded the model shows the base instead
([Vehicle model files](resources.md#vehicle-model-files)). The packet rides the same reliable stream as
[`PickupSync`](world.md#pickupsync-0x12) (its own `event_id`, the shared
[`ClientAck`](connection.md#clientack-0x0e)); a hide carries zeroed placeholder fields.

**Streaming.** As with pickups, the server keeps a per-player streamed set. A vehicle is shown when it comes within 200 m
of the player's stream center (its last known position, or its camera's, see [SetCamera](player.md#setcamera-0x73))
while both share `virtual_world` and `interior` (the scope is not sent on the wire), and hidden when it leaves that
distance, the scope changes or it is removed. A vehicle the player's camera follows (`SetCamera mode = 4`) is shown at
any distance within the scope. A player is shown at most 1000 vehicles: the ones it sits in and the one its camera
follows, then the nearest. Hides go out before shows, so a client never holds more than 1000; vehicles
with someone in them show first, then the rest, each nearest first. On connect the client gets the vehicles
visible from its spawn point, then deltas every tick. The client mirrors the set: it creates a vehicle on a show and
removes it on a hide; a vehicle the local player sits in is removed only after the player has left it. A packet of the
wrong length or with NaN/Inf in the position, heading or health is dropped.

**Life.** A show carries the vehicle's current life: `health` (the last value accepted from the controlling player, 0 for
a wreck), the wrecked flag and `epoch`. A wreck appears as a burnt-out hulk at once, without fire or an explosion. A
show whose `epoch` differs from the recipient's existing copy is a respawn: the client removes the old vehicle (after
the local player has left it) and creates the new one. A respawn (`dlmp.respawn_vehicle`, or the server's own once the
vehicle has stood idle for its respawn delay) sends such a show to everyone the vehicle is streamed to, after a
`VehicleOccupancy` `exit` for everyone who sat in it. A recipient whose queue has
no room keeps the old life until a later pass shows the new one or hides it. A show also carries the
damage: the vehicle appears dented, without parts flying off; a respawn clears the damage.

**Model.** A show of the same `epoch` whose `model` differs from the recipient's copy is a model change
([ADR 0105](../adr/0105-changing-the-model-of-an-object-or-a-vehicle.md)). Before the show, the server sends a
`VehicleOccupancy` `exit` for every occupied seat the new model lacks. Once the new model is loaded and everyone those
exits took out has left the old copy, the recipient replaces its copy in one frame at the copy's current position,
rotation and speeds, and seats everyone still in it back in the same seat of the new one, without an exit or an entry. A model change raises `pose_rev`, so frames the
old copy sent are dropped. The show is followed by [`VehicleTuning`](#vehicletuning-0x52) and
[`VehicleHandling`](#vehiclehandling-0x53) even when the vehicle has neither, in place of those the recipient held for the
old model. A recipient whose queue has no room keeps the old copy until a later pass shows the new one or hides it; that
show is followed by both packets too.

**Extras.** A vehicle model has up to six extras, alternative parts of its body (a van's signs and roof racks, a
golf cart's bags): the frames `extra1` .. `extra6` of its mesh, numbered from 0 in that order. A vehicle shows at most
two of them, and every copy shows the same two. The server picks them when the vehicle is created, as the game picks them
for a model in dry weather, unless the gamemode gives them (`dlmp.create_vehicle`, `dlmp.set_vehicle_variant`); a
respawn keeps them, and a model change picks them anew for the new model. The client decoder rejects an extra above 5
other than 0xFF, and the recipient leaves out an extra its copy's model lacks. A show of the same `epoch` and `model`
whose extras differ from the recipient's copy replaces the copy in place, as a model change does, and is followed by
[`VehicleTuning`](#vehicletuning-0x52) and [`VehicleHandling`](#vehiclehandling-0x53) the same way.

**Dirt.** Every copy of a vehicle shows the same dirt level. The server picks it when the vehicle is created, at random
from 0 to 14 as the game does, unless the gamemode gives it (`dlmp.create_vehicle`); the gamemode changes it with
[`VehicleDirt`](#vehicledirt-0xce). A respawn and a model change keep it. The recipient holds the level on its copy,
on every car of a train: driving through dirt, water or rain, which changes the level in the game, does not change it.
The client decoder rejects a level above 15.

**Revisions.** `relay_seq` is the vehicle's serial (see [`RemoteVehicleFrame`](#remotevehicleframe-0x3b)) at which the
show was assembled; a respawn does not reset it. The recipient raises the vehicle's mark to it: a `RemoteVehicleFrame`
whose serial is not newer than the show (already cached or delayed in the network) is not applied over the shown state;
a frame newer than the show that arrived before it stays. A copy created from a show counts as having taken its
`health_rev` and `damage_rev` (see [`VehicleHealth`](#vehiclehealth-0x41),
[`RemoteVehicleDamage`](#remotevehicledamage-0x40)), its `pose_rev` (see
[`VehicleTransform`](#vehicletransform-0x54)) and its `gear_rev`, `turret_rev` and `part_rev` (see
[`VehicleMovingParts`](#vehiclemovingparts-0xd6)); a copy kept across a hide and a show takes the new `pose_rev`, and a
command whose revision differs from the one it took.

**Attached state.**

- `tractor_id` (see [`VehicleTrailer`](#vehicletrailer-0x4a)): the recipient hitches the copies as soon as it has both.
- `lifter_id` (see [`VehicleLift`](#vehiclelift-0x50)): the recipient hangs the copy on the magnet of the helicopter's
  copy as soon as it has both and the helicopter has lowered its rope.
- `part` (see [`VehicleFrame`](#vehicleframe-0x3a)) is the last moving-part position the server accepted or a command
  set; a respawn resets it. The recipient sets it on the copy once per show (later frames move the part) and the part's
  collision as soon as the copy can take it.
- `gear` and the turret (see [`VehicleFrame`](#vehicleframe-0x3a)) are the last landing gear and turret the server
  accepted or a command set; a respawn and a model change put the gear down and the turret straight ahead. A new copy
  takes the turret, and the gear at its position, going on toward up or down as bit7 says.
- `params` carries the recipient's own lock and objective marker (see [`VehicleParams`](#vehicleparams-0x42)).
- **Position.** Without `moved` (bit4) the vehicle has not moved since its spawn or respawn, and `x, y, z` is its spawn
  point: the recipient puts the lowest point of the vehicle's collision at `z`, and a vehicle on wheels other than a
  trailer then stands on the nearest ground within 5 m above or below that point. With `moved` (set once a frame of the
  unfrozen vehicle or a [`VehicleTransform`](#vehicletransform-0x54) position has placed it), `x, y, z` is the vehicle's
  origin and the recipient puts it there exactly. A train ignores the bit.
- A show places the vehicle level at `heading`; any other rotation (on its roof, on a slope) and the pose of a frozen
  vehicle come in the [`VehicleTransform`](#vehicletransform-0x54) that follows.
- A show of a vehicle with tuning (including a respawn's) is followed by [`VehicleTuning`](#vehicletuning-0x52), and of
  one with gamemode handling by [`VehicleHandling`](#vehiclehandling-0x53).
- `color1` / `color2` are the colors the gamemode last set ([`VehicleColors`](#vehiclecolors-0x55)).

**Trains.** A locomotive model stands for a whole train: 537 is a freight train with three 569 flatcars, 538 a passenger
train with three 570 carriages, 449 a tram without carriages; the carriage models (569, 570, 590) are never spawned on
their own. The recipient creates the train on the track nearest to `x, y, z`, the locomotive at the nearest point of
that track, without a driver or passengers. A train ignores `heading`; it faces along the track or against it
(`flags` bit2). A derailed train (bit3) is created on the track and derails at once. A train with bit5 takes every curve
on its rails at any speed (see [`TrainState`](#trainstate-0x4b)). When the server knows the place of a train on its
rails, the show is followed, critical, by a [`VehicleTransform`](#vehicletransform-0x54) that puts the train exactly
there. The server treats a train as one vehicle: seats, frames, streaming and hiding belong to the locomotive. Seats: 0 is the driver, 1..5 the locomotive's
passengers, then 5 passenger seats per carriage in order (537 and 538 have 21 seats, 449 has 6). Each recipient's
carriages follow the locomotive on their own.

Example: [`vehicle_sync.bin`](../fixtures/protocol/vehicle_sync.bin).

### VehicleEnter (0x37)

```
[u8  packet_id = 0x37]
[u32 event_id]         // position in the Client → Server reliable stream (shared with ClientChat, PickupTouch)
[u32 vehicle_id]       // the server's vehicle id
[u8  seat]             // 0 = driver, 1.. = passenger seat
```

Total: 10 bytes. A seat request. The server accepts it if all of these hold:

- the vehicle is streamed to the sender and is now in the sender's virtual world and interior (the streamed set may lag
  behind a scope change);
- the sender is alive, spawned and not frozen ([`SetFrozen`](player.md#setfrozen-0x72)), and has enter / exit
  ([SetDisabledControls](player.md#setdisabledcontrols-0xd8));
- a cuffed sender ([special action](player.md#playersync-0x03) 13) asks for a passenger seat only: the driver's seat, a
  jack included, is denied;
- the sender's last position is within 15 m of the vehicle's server position (a train carriage's seat: plus 25 m for
  every carriage up to and including the seat's);
- the seat exists on the model (the server holds a per-model seat table; the RC models 441, 464, 465, 501, 564 and 594
  have no seats and are driven without boarding, see [`VehicleRemote`](#vehicleremote-0x4c)) and is free;
- the sender does not sit in another vehicle;
- a train is not derailed (the game does not seat anyone in a derailed train; `dlmp.put_player_in_vehicle` does);
- the vehicle is not wrecked (see [`VehicleExplode`](#vehicleexplode-0x3d)) and not locked for the sender. The lock is the
  sender's own if the gamemode set one (`dlmp.set_vehicle_locked_for`), otherwise the vehicle's.

The answer is a [`VehicleOccupancy`](#vehicleoccupancy-0x39): `enter` to everyone the vehicle is streamed to, or `deny`
to the sender only. A request that passes the checks waits for the resource event
`vehicle_start_enter(vehicle, player, seat, jacked)`: `false` from a handler is a `deny`; otherwise the server checks
everything again and seats the player (a seat taken in the meantime, a respawn of the vehicle, jacking switched off or
the player's enter / exit disabled is a `deny`). An accepted entry raises `player_enter_vehicle(player, vehicle, seat)` for resources.

**Jacking.** `seat = 0` of a vehicle another player drives is a jack request. If jacking is off
(`dlmp.set_vehicle_jacking(false)`) or a check fails, the answer is an immediate `deny`. Otherwise the answer waits for the
resource events `vehicle_start_enter` (`jacked` = the driver) and `vehicle_jack(vehicle, jacker, victim)`: `false` from
any handler is a `deny`; otherwise the previous driver gets `VehicleOccupancy` `jacked`, then the sender's `enter` goes
to everyone the vehicle is streamed to. A driver who has changed by then is a `deny`; a seat that has become free is a
plain `enter`. On a `deny` of a jack the client seats its player as a passenger at the nearest free door.

Example: [`vehicle_enter.bin`](../fixtures/protocol/vehicle_enter.bin).

### VehicleExit (0x38)

```
[u8  packet_id = 0x38]
[u32 event_id]         // position in the Client → Server reliable stream
[u32 vehicle_id]
```

Total: 9 bytes. The sender left the vehicle or cancelled its entry. It counts only if the sender sits in exactly
`vehicle_id`; otherwise (a duplicate, or the seat was already freed by a death, the server or a refusal) it is a no-op.
Freeing the seat sends `VehicleOccupancy` `exit` and raises `player_exit_vehicle(player, vehicle, seat)`.

Example: [`vehicle_exit.bin`](../fixtures/protocol/vehicle_exit.bin).

### VehicleOccupancy (0x39)

```
[u8  packet_id = 0x39]
[u32 event_id]         // position in the per-recipient Server → Client reliable stream
[u32 vehicle_id]
[u32 player_id]        // whose seat changed
[u32 player_token]     // that player's generation (the recipient ignores a different generation of the id)
[u8  seat]             // 0 = driver, 1.. = passenger
[u8  kind]             // 0 exit, 1 enter, 2 warp, 3 deny, 4 jacked; any other value drops the packet
```

Total: 19 bytes. **Authority: the server.**

| `kind` | Meaning |
|---|---|
| 0 `exit` | The seat is free: exit, cancelled entry, death, `remove_player_from_vehicle`. |
| 1 `enter` | Entry on the player's request. Recipients play the full entry animation if the remote player is near the vehicle. |
| 2 `warp` | Instant seating by the server: `dlmp.put_player_in_vehicle`, and the snapshot of occupied seats when the vehicle is shown to a new recipient. |
| 3 `deny` | Refusal; only to the requester. |
| 4 `jacked` | The driver's seat went to a jacker. Recipients do not unseat the driver themselves: the jacker's entry animation (its `enter` follows) pulls the driver out. If the pull-out has not started within 8 s, the client replaces it with an exit. A driver who was still walking to the door at `jacked` abandons the entry and does not ask for the seat again. |

A vehicle is always streamed to its occupants, and an occupant is always in the vehicle's world scope (see
[Player streaming](player.md#player-streaming)). While a vehicle is hidden from a recipient, its seat changes do not
reach that recipient; so on a hide (`VehicleSync` `active = 0`) the client forgets every seat in that vehicle, and the
next show sends whoever sits in it then. A disconnect frees the seat without a broadcast
([`PlayerLeave`](connection.md#playerleave-0x06) closes it).

**Delivery is critical:** nothing repeats a seat change or the seat snapshot after a show, so these events are never
dropped when the recipient's queue is full; an overflow of the lane disconnects the client (see
[Disconnect](connection.md#disconnect)). `VehicleDeath`, `VehicleSyncer`, `RemoteVehicleDamage`, `VehicleHealth` and
`VehicleParams` are delivered the same way. The show and hide of a vehicle (`VehicleSync`) are droppable: the streaming
reconciliation repeats them. The vehicle's motion travels in [`VehicleFrame`](#vehicleframe-0x3a) /
[`RemoteVehicleFrame`](#remotevehicleframe-0x3b), from the driver or, without a driver, from the syncer
([`VehicleSyncer`](#vehiclesyncer-0x3c)).

Example: [`vehicle_occupancy.bin`](../fixtures/protocol/vehicle_occupancy.bin).

### VehicleFrame (0x3A)

```
[u8  packet_id = 0x3A]
[u32 seq]              // the sender's monotonic vehicle frame counter (its own, not shared with PlayerSync)
[u32 vehicle_id]
[VehicleState state]   // 42 bytes and its blocks, below
[u16 health_rev]       // ─┐ echoes: revision of the last gamemode health command the sender's copy took
[u16 siren_rev]        //  │ revision of the last gamemode siren switch the sender's copy took
[u16 pose_rev]         //  │ revision of the last gamemode transform the sender's copy took
[u16 gear_rev]         //  │ revisions of the last gamemode landing gear, turret and moving part commands the
[u16 turret_rev]       //  │ sender's copy took (VehicleMovingParts)
[u16 part_rev]         //  │
[u8  wheels]           // ─┘ wheels on the ground, bit i = wheel i in VehicleDamageStatus.wheels order: front-left,
                       //    rear-left, front-right, rear-right; a bike's bit0 front, bit1 rear; bit7 known: the
                       //    sender's physics found the wheels in the current epoch and pose_rev; bits 4..6 are 0
```

Example: [`vehicle_frame.bin`](../fixtures/protocol/vehicle_frame.bin).

#### VehicleState

The core, then the blocks the mask names, in the order below. Numbers are [fixed point](README.md#fixed-point-fields).
The sender writes a block while a field of it is not at its default: 0, and 1 for `nitro`. A missing block reads as its
defaults.

```
[i24 pos[3]]           // world position, 1/1024 m
[i16 rot[4]]           // rotation, unit quaternion x, y, z, w (axes: x right, y forward, z up), 1/32768
[i16 move_speed[3]]    // velocity, game units per physics step, 1/4096
[i16 turn_speed[3]]    // angular velocity, radians per physics step, 1/16384
[i8  raw_steer]        // steering input -1..=1 (-128 = -1.008), 1/127
[i16 steer]            // steering angle of the wheels, radians, 1/16384
[i8  gas]              // -1..=1 (-128 = -1.008), negative = reverse, 1/127
[u8  brake]            // 0..1, 1/255
[u8  flags]            // bit0 handbrake, bit1 horn, bit2 siren, bit3 bicycle hop took off, bit4 water cannon of a
                       // Firetruck / SWAT sprays, bit5 train derailed, bit6 police Maverick (497) searchlight on;
                       // bit7 held (RemoteVehicleFrame only)
[f32 health]           // vehicle health at the sender
[u8  epoch]            // the vehicle generation the state belongs to
[u16 blocks]           // bit i: block i follows; bits 10..15 are 0
                       // 0 doors:
[u8  doors[6]]         //   how far each door is open: bonnet, boot, LF, RF, LR, RR; 0 closed ..= 255 open
                       // 1 bike:
[i16 lean]             //   bike or quad rider's lean: -1 forward ..= 1 back, 1/32768
[i16 lean_angle]       //   bike's sideways tilt, radians, 1/16384
                       // 2 pedal:
[u16 pedal]            //   bicycle rider's pedalling effort: above 5 sprints, 0 coasts, 1/256
[u16 hop]              //   bicycle bunny hop charge: 0 none ..= 25 full crouch, 1/256
                       // 3 flight:
[i16 yaw]              //   helicopter / plane flight controls, -1..1, 1/16384: yaw,
[i16 pitch]            //   pitch,
[i16 roll]             //   roll,
[i16 throttle]         //   throttle
[u16 rotor]            //   helicopter rotor / plane propeller speed, 1/32768
[u8  gear]             //   plane landing gear: bits 0..6 how far up it is, 0 down ..= 127 up; bit7 set while it is up
                       //   or going up
                       // 4 part:
[u16 part]             //   moving part: Hydra 520 thrust nozzle 0 forward ..= 5000 down; tow truck 525 and tractor 531
                       //   boom 0 raised ..= 20000 lowered; Dumper 406 bed, Packer 443 ramp, Dozer 486 blade,
                       //   Forklift 530 forks, Andromada 592 cargo door 0 at rest ..= 2500
                       // 5 turret:
[i16 turret_yaw]       //   Rhino / Firetruck / SWAT turret: yaw relative to the vehicle, radians, -π..π (0 forward),
[i16 turret_pitch]     //   and pitch, radians, |·| ≤ π/2; 1/8192
                       // 6 train:
[f32 rail]             //   train on rails: the locomotive's distance along the track, meters from the track start
[i16 rail_speed]       //   speed along the track, units per physics step, + = distance grows, 1/4096
[u8  track]            //   track 0..=3
                       // 7 rope:
[u16 rope]             //   helicopter winch rope, how far it is wound in: 0.01 lowered ..= 0.84 raised, 1/65536
                       // 8 nitro:
[i16 nitro]            //   nitro level: 1 ready, -1..0 burning, 0..1 refilling, 1/32768; 1 without nitro
                       // 9 hydraulics:
[u16 hydraulics]       //   hydraulics: 0 off, 20..=59 on, 60 posed, 500..=504 raised
[i16 hydraulic_lr]     //   hydraulics pose axes -128..=128: left-right,
[i16 hydraulic_ud]     //   front-back; 0 while the pose control is off
```

Total: 64 bytes for a car (`VehicleState` 42, the echoes 13), up to 112 with every block. **The vehicle's state from
its driver or syncer.** Unreliable, like
[`PlayerSync`](player.md#playersync-0x03). The driver sends it at a fixed rate (~30 Hz) while it sits at the wheel of a
server-owned vehicle. The syncer of a vehicle without a driver sends its frames every ~100 ms while it moves, its health
changes or a door or its landing gear moves, for another ~300 ms after that, and right after it is made the syncer.

**Acceptance.** The server accepts a frame only if all of these hold:

- the sender is the player the server holds in seat 0 of this vehicle or, while seat 0 is empty or its player is paused,
  the vehicle's syncer; the syncer must be alive;
- `epoch` is the vehicle's current one;
- `pose_rev` equals the current transform revision ([`VehicleTransform`](#vehicletransform-0x54)), so a frame sent before
  a gamemode command does not undo it;
- `seq` is newer than the last frame accepted for this vehicle from the same connection. `seq` is one cyclic u32 counter
  over all of the sender's vehicles, compared by serial number arithmetic (newer if ahead by less than 2^31). The mark is
  kept per connection and vehicle and survives a change of controller, so neither a frame of another vehicle nor a
  delayed frame from an earlier period of control rolls the server state back;
- the state is within coarse bounds:

| Field | Bound |
|---|---|
| `pos` | inside the world: \|x\|, \|y\| ≤ 6650, z in −200..=4000 |
| `rot` | \|norm − 1\| ≤ 0.1 |
| `move_speed` | length ≤ 5 units per step |
| `turn_speed` | length ≤ 1 radian per step |
| `raw_steer`, `gas` | −1.01..=1.01 |
| `steer` | \|·\| ≤ π/2 |
| `brake` | 0..=1.01 |
| `health` | \|·\| ≤ 100000 |
| `lean` | −1.01..=1.01 |
| `lean_angle` | \|·\| ≤ π/2 |
| `pedal` | 0..=100 |
| `hop` | 0..=25 |
| `yaw`, `pitch`, `roll`, `throttle` | \|·\| ≤ 2 |
| `rotor` | 0..=2 |
| `turret_yaw` | \|·\| ≤ π + 0.01 |
| `turret_pitch` | \|·\| ≤ π/2 |
| `part` | ≤ 20000 |
| `rail` | 0..=100000 |
| `rail_speed` | \|·\| ≤ 4 |
| `track` | ≤ 3 |
| `rope` | 0..=1 |
| `nitro` | \|·\| ≤ 1.01 |
| `hydraulics` | 0..=60 or 500..=504 |
| `hydraulic_lr`, `hydraulic_ud` | \|·\| ≤ 128 |
| `wheels` | bits 4..6 clear |

A non-finite `health` or `rail`, or a `blocks` bit past bit9, fails the decode. The bounds apply to the decoded
[fixed-point](README.md#fixed-point-fields) values: a bound between two steps (`steer`, `lean_angle`, `turret_pitch`)
holds at the step nearest it, and the length of `move_speed` and `turn_speed` may exceed its bound by half a step per
component, so a value within its bound still passes after rounding. The client clamps these fields into their bounds
before sending and before applying another client's frame. A rejected frame is dropped silently.

**What an accepted frame changes.** It updates the vehicle's server position, rotation and velocities, which drive
streaming, a show to a new recipient and Lua `vehicle:position()` / `heading()` / `rotation()` / `velocity()` /
`turn_velocity()`. A frozen vehicle's frame does not change them: the relay carries the frozen position and rotation and
zero velocities. A frozen vehicle that has not moved has no origin on the server yet, so its relay sets `flags` bit7
(held) instead, with the driving inputs zeroed (`raw_steer`, `steer`, `gas`, `brake`, the handbrake and hop bits, `lean`,
`lean_angle`, `pedal`, `hop` and the flight controls); see [`RemoteVehicleFrame`](#remotevehicleframe-0x3b). A frame only lowers the vehicle's health (`vehicle:health()`), only while the vehicle is neither
wrecked nor damage-proof ([`VehicleParams`](#vehicleparams-0x42) bit9), and only if its `health_rev` equals the server's
current revision: a frame sent before a gamemode command does not undo it, and a frame cannot repair the vehicle.

**Wheels on the ground.** A wheel is on the ground when the sender's physics found it touching something in its last
step (a helicopter's skids and a plane's landing gear count as wheels). The server keeps `wheels` of a vehicle that has
wheels (not a boat or a train), with bits past its wheel count cleared, only if it took the frame's position and
velocity as they came: a frame of a frozen vehicle, or one the world bounds, the movement check or a towing or lifting
link moved, leaves no reading, and neither does a frame without the known bit: the sender's copy took it before its
physics found the wheels in the vehicle's current life and pose, so they may be those of the pose before a gamemode
transform. The source of a reading is the sender's connection, its role (pilot: seat 0, not paused; or syncer, the RC
driver among them), the `epoch` and the `pose_rev`. A reading holds for 0.5 s and only while its source is the vehicle's
current one: a new driver or syncer, a paused driver, a respawn and a gamemode transform end it at once, and a source
that controls the vehicle again starts anew. A late frame of the old driver is not accepted while another player
controls the vehicle. Lua reads it as `vehicle:wheels_on_ground()`. The relay does not carry `wheels`.

**Field rules.** The server rewrites fields before the relay:

- `flags` bits outside the defined ones are cleared. The water cannon bit is cleared on a model without a water cannon
  (other than Firetruck 407 and SWAT 601) and in the frame of a sender without vehicle fire
  ([SetDisabledControls](player.md#setdisabledcontrols-0xd8)).
- The turret is zeroed on a model without a turret (other than Rhino 432 and those two). On those three the server keeps
  the turret of a frame from its live pilot (seat 0, not paused) whose `turret_rev` equals the current turret revision
  ([`VehicleMovingParts`](#vehiclemovingparts-0xd6)); otherwise, a syncer's frame among them, the frame carries the
  server's turret (the game does not turn a turret without a driver).
- `gear` is 0 on a model whose landing gear does not retract (any model but the Rustler 476, Shamal 519, Hydra 520,
  Nevada 553, AT-400 577 and Andromada 592). On those six the server keeps the gear of a frame from its live pilot
  whose `gear_rev` equals the current landing gear revision; of such a frame from the syncer it keeps only how far up
  the gear is (bits 0..6), and bit7 stays the server's: without a pilot only a command moves the gear. Otherwise the
  frame carries the server's gear.
- `part` is clamped per model: Hydra ≤ 5000; tow truck and tractor ≤ 20000; Dumper, Packer, Dozer, Forklift and
  Andromada ≤ 2500; every other model 0. Only a live pilot (seat 0, not paused) moves the part; the boom of the tow truck
  and the tractor moves for any controlling player (the game also sets it on a hitch without a driver). A frame moves it
  only with a `part_rev` equal to the current moving part revision. Otherwise the frame carries the server's part. The server moves the part of Dumper, Packer, Dozer and Andromada toward the pilot's
  value at no more than 500 per second, and the Forklift's forks at 500 up and 1000 down (the game's rates), with half a
  second of margin; a part that lags behind catches up with the pilot's value in later frames, the syncer's included.
  The server keeps the part it relayed, and a `VehicleSync` show carries it.
- The searchlight bit is cleared on a model other than 497. Only a live pilot (seat 0, not paused) switches it; a
  syncer's frame carries the server's value: the last of a paused pilot, off without a pilot.
- `rope` is 0 on a vehicle without a winch, otherwise clamped to at most 0.84.
- On a model that is not a train, `rail`, `rail_speed`, `track` and the derailed bit are zeroed. A frame of a train on
  its rails is dropped unless its position lies within 25 m of where the track puts the locomotive for `rail` on
  `track` (the server holds the game's track geometry), or the frame derails the train by the rules below: a derailed
  bit the server refuses does not free the position from the track. On a train the server takes the speed
  from the frame while the train is on its rails, and its place on the track (`rail`, `track`) from a frame without the
  derailed bit whose position it took as sent; when the server held the position, the relay carries the server's
  place. The derailed bit derails the train only if the frame is from the driver (not from the
  syncer of an empty train, and not while the driver is paused), the train has gone at least 40 m/s within the last 10 s
  (the game derails only a driven train faster than 50 m/s on a curve), the gamemode lets the train derail
  (`dlmp.set_train_derailable`), and the gamemode has not put the train back on its rails since the last frame without
  the bit. The server measures that speed over 3 s of accepted places on the track, counting only the distance the
  accepted positions confirm, or takes the one the gamemode last set; the `rail_speed` a frame claims does not count. A
  frame cannot put a train back on its rails. The relay carries the server's derailed bit.
- Nobody drives a derailed train: it only coasts. The server holds its position to the speed it left the rails at, which
  runs out as the air and the ground slow the train and grows only with the height it falls or when a train on its rails
  or a moving object shoves it along. The limit applies from the frame that derails it.
- After the gamemode sets a train's place on its track ([`VehicleTransform`](#vehicletransform-0x54) bit5), the server
  holds the train at the point of that place, as for a teleported player: frames elsewhere carry it there, until one
  within 25 m of it (or 30 s) ends the hold.

**Siren.** Only a live pilot switches the siren bit (bit2), and only on a vehicle that has a siren (`VehicleParams`
bit8); on a vehicle without one the bit is cleared, and a syncer's frame carries the server's value. A gamemode command
(`dlmp.set_vehicle_siren`, `set_vehicle_has_siren`) raises the siren revision (`VehicleParams.siren_rev`; a `VehicleSync`
show carries the same). The pilot's bit counts only if the frame's `siren_rev` equals the current revision, so a frame
sent before the command does not undo it, whatever it shows. A pilot switches the siren at most 4 times a second across
all its vehicles (2 at once); a switch past that is taken by the next frame once the limit allows. The command is a
switch, not a ban: a copy that took it switches the siren on its own afterward; the ban is
`dlmp.set_vehicle_has_siren(false)`.

**Nitro and hydraulics.** They belong to a vehicle with that tuning part ([`VehicleTuning`](#vehicletuning-0x52)); for
any other vehicle the server sets `nitro` to 1 and zeroes the hydraulics. Only a live pilot (seat 0, not paused) of a
vehicle that is not wrecked lights the nitro: a frame that turns to burning (`nitro` < 0) spends a server charge
(`VehicleTuning.nitro`). Without charges, or earlier than 18 s after the previous charge burnt out (the game lights only
a full tank, which refills in 20 s at the fastest), a burning frame is not accepted, and the relay carries the previous
level. A charge burns for at most 25 s (the game burns it for 20 s); after that the server counts it as burnt out. When
the last charge burns out the server removes the nitro (`VehicleTuning` without it). Every spent charge and the removal
go to everyone the vehicle is streamed to as `VehicleTuning`, the driver included. Held nitro (`VehicleTuning` bit1)
spends no charge and has neither the refill wait nor the longest burn: the server takes the live pilot's level as it is,
and relays a burning frame of anyone else as 1. It counts as burning only under a live pilot, and a new driver starts
with the nitro out. After a switch back to charges, a frame that burns on lights a charge. Only a live pilot of a
vehicle that is not wrecked moves the hydraulics; a syncer's frame carries the server state with zero axes. The relay
carries `nitro` clamped to ±1.

**Rate limits.** The server accepts from one connection, on average, at most 31 frames a second of a vehicle it drives
(as driver or RC driver) and 10.5 a second of a vehicle it syncs, and at most 115 a second for all vehicles together (one
driven and eight synced), each with half a second of burst; it drops the rest. The client sends frames of at most eight
synced vehicles every 100 ms, however many it syncs, the longest-waiting first.

### RemoteVehicleFrame (0x3B)

```
[u8  packet_id = 0x3B]
[u32 source_id]        // the sender: the player in seat 0, or the syncer of a vehicle without a driver
[u32 source_token]     // its generation (the recipient ignores a different generation of the id)
[u32 seq]              // the vehicle's relay serial: +1 for every frame the server accepts, cyclic
[u32 vehicle_id]
[VehicleState state]   // as in VehicleFrame; health, nitro and hydraulics are the server's
```

Total: 59 bytes for a car, up to 107 with every block; no echoes. The relay of an accepted `VehicleFrame` to everyone
the vehicle is streamed to, except the sender;
a recipient farther than 100 m from the vehicle gets at most one every 200 ms ([Player
streaming](player.md#player-streaming)).
**Held (`flags` bit7).** The vehicle is frozen and has not moved: `pos` is its spawn point and the velocities are zero.
The recipient applies neither the position, the rotation, the velocities nor a bike's `lean_angle`, so its copy stays
where it placed the vehicle, also while the [`VehicleTransform`](#vehicletransform-0x54) that freezes it is still on its
way; the rest of the frame applies as usual.
`seq` is not the
sender's seq but the vehicle's serial on the server: it grows with every accepted frame, whoever controls the vehicle,
so it gives one order across a change of controller (the senders' counters are unrelated). The recipient keeps the last
frame per vehicle and drops a frame that is not newer by serial number arithmetic (newer if ahead by less than 2^31); a
frame of a different `epoch` than its copy is not applied. A frame is applied as follows:

- **A vehicle driven by this sender's remote player on the recipient:** the velocities once per new frame, then the
  position and rotation converge smoothly to the received ones, and the driver's steering, gas, brake and handbrake drive
  the vehicle instead of local input. A driver silent for more than ~0.75 s stops driving the vehicle. This covers cars,
  motorbikes and bicycles (a bike also takes the rider's lean, and the copy's tilt is set to the received one; a bicycle
  takes the rider's pedalling, sprint and hop: the rider's pose, crouch and jump follow `pedal` / `hop`, the motion follows
  the frames); quad bikes (with the rider's `lean` like a bike, the tilt built from the steering), boats, helicopters and
  planes (the pilot's flight controls instead of local input; the copy's rotor / propeller, landing gear and nozzle are
  set to the received values). The recipient's local keys do not act on this vehicle.
- **A vehicle without a driver that the recipient does not sync itself:** the same velocities and smooth convergence,
  without driving inputs. A frame older than ~0.75 s is not applied; the vehicle's own physics keeps running between
  frames.
- **Health:** a vehicle the recipient does not control (neither drives nor syncs) keeps the `health` of the last frame
  for as long as needed while it is not wrecked: smoke and fire look the same for everyone, and local hits do not
  accumulate.
- **Doors:** in both cases the doors converge smoothly to the received open share within the same convergence window.
- **Tow truck and tractor boom:** both copies (driven or without a driver) set the received position on every new frame;
  the height of the hook a towed vehicle hangs on depends on it.
- **Moving part of Dumper, Packer, Dozer, Forklift and Andromada:** likewise on every new frame, together with its
  collision; between frames the part stands still, and the local part key does not act on the remote driver's vehicle.
- **Turret and water cannon:** on a vehicle driven by the remote player the turret stands at the received position (the
  local camera and keys do not turn it), and the water cannon sprays while the frame carries its bit; without a fresh
  frame from the driver the spray stops and the turret stays.
- **Winch rope:** both copies set the received length on every new frame, and local keys do not change it; where the
  load hangs depends on it. **Searchlight:** the remote pilot's copy switches it by the bit and points it where the pilot's
  does (a point in front of and below the helicopter by its pose).
- **Nitro and hydraulics:** the remote driver's copy burns nitro by the received level (it never lights a charge itself);
  the copy's hydraulics are on, raise and lower by the received state, and the pose follows the received axes.
- **Train on rails:** the copy takes the track and the speed along it and converges its distance along the track to the
  received one within the same window (farther than 50 m or on another track, at once); the game builds the carriages'
  pose from the distance. The copy's speed is held below the derail threshold and the remainder moves the distance:
  only the controlling player's copy derails. A derailed train converges by position, like a car.

Example: [`remote_vehicle_frame.bin`](../fixtures/protocol/remote_vehicle_frame.bin).

### VehicleShot (0x47)

```
[u8  packet_id = 0x47]
[u32 order]            // number of the first ray; the salvo's rays take order..order+count-1 in the counter shared with WeaponShot
[u32 vehicle_id]       // the vehicle the sender drives
[u8  count]            // rays in the salvo, 1..=2
[f32 rays[2][6]]       // start_xyz, end_xyz of each ray; an unused slot is zeros
[u16 props_rev]        // as in WeaponShot
```

Total: 60 bytes. **A salvo of the driver's vehicle weapon.** Unreliable, like
[`WeaponShot`](combat.md#weaponshot-0x09). The sender sends the rays its game computed for one salvo: machine guns send
the bullet rays, the Rhino cannon sends the aim ray the shell explodes on. The model defines the weapon:

| Model | Weapon | Rays | Hit weapon id | Game interval |
|---|---|---|---|---|
| Hunter 425 | machine gun | 1 | 38 | 60 ms |
| Sea Sparrow 447 | machine gun | 1 | 31 | 40 ms |
| Rustler 476 | twin machine guns | 2 | 31 | 80 ms |
| Predator 430 | twin machine guns | 2 | 52 | 150 ms |
| Rhino 432 | cannon | 1 | 51 (explosion) | 800 ms |
| RC Baron 464 | machine gun | 1 | 31 | 40 ms |
| RC Tiger 564 | minigun | 1 | 38 | 60 ms |

The server accepts a salvo if all of these hold:

- the sender is the spawned, live, uncuffed driver (seat 0) of this vehicle and the vehicle is not wrecked; for an RC,
  the player who drives it ([`VehicleRemote`](#vehicleremote-0x4c)); for RC Tiger, only while its `detonation` is 0;
- the sender has vehicle fire ([SetDisabledControls](player.md#setdisabledcontrols-0xd8));
- the model has a weapon and `count` equals its ray count;
- every ray starts within 25 of the vehicle by its last accepted frame;
- every ray's length is within the weapon's limit: machine guns as a `WeaponShot` of their hit weapon at the std skill
  tier with the gamemode's range; Predator and the cannon 90;
- `order` is greater than the sender's last accepted number;
- at least half the model's game interval has passed since the previous salvo.

A refusal is a drop plus a warning. Strict decoding drops `count` outside 1..=2, NaN/Inf in a used ray and a non-zero
unused slot. Machine-gun rays are remembered to correlate a [`DamageReport`](combat.md#damagereport-0x0b) with the hit
weapon from the table, and count as a shot passing by vehicles (attribution of
[`VehicleExplode`](#vehicleexplode-0x3d)); the cannon's ray becomes the cause of the explosion (see
[`DamageReport`](combat.md#damagereport-0x0b)). An accepted salvo is relayed as `RemoteVehicleShot` to those the shooter
is shown to (see [Player streaming](player.md#player-streaming)).

Example: [`vehicle_shot.bin`](../fixtures/protocol/vehicle_shot.bin).

### RemoteVehicleShot (0x48)

```
[u8  packet_id = 0x48]
[u32 id]               // the shooter
[u32 player_token]     // its generation
[u32 order]            // from VehicleShot
[u32 vehicle_id]
[u8  count]
[f32 rays[2][6]]
[u16 props_rev]        // from VehicleShot; for the cannon the server does not check it and the recipient does not read it
[u32 relation_rev]     // see Damage groups and relations
[u8  teammate]
[ShotRewind rewind]    // 34 bytes, see RemoteWeaponShot; for machine-gun rays; always rewound = 0 for the cannon
```

Total: 107 bytes. `relation_rev` / `teammate`: see [Damage groups and relations](combat.md#damage-groups-and-relations);
`rewind`: see [`RemoteWeaponShot`](combat.md#remoteweaponshot-0x0a). The recipient replays a machine-gun salvo with the
weapon properties table of its `props_rev`, like a `RemoteWeaponShot`. It applies the salvo only for the shooter's
current generation and discards stale ones by `order` together with `RemoteWeaponShot` (the counter is shared; an
accepted salvo moves the mark to its last ray). A salvo that arrives before the shooter, the vehicle or the shooter's
seat is shown waits for them; one older than ~0.5 s is not applied. The recipient checks the salvo against its own copy
of the vehicle: a model with a weapon, `count` equal to its ray count, every ray starting within 40 of the copy, the
length within the weapon's limit; otherwise it drops the salvo. If the shooter's remote player drives the recipient's
copy of `vehicle_id`, that copy fires the salvo along the received rays: machine guns as bullets with tracers, muzzle
flash and sound, the cannon as a shot and an explosion on the ray. For the time of the salvo's traces the recipient
stands by `rewind`, as with `RemoteWeaponShot`. The victim's game computes the damage; the hit names the shooter and the
ray number (`DamageReport`).

Example: [`remote_vehicle_shot.bin`](../fixtures/protocol/remote_vehicle_shot.bin).

### VehicleTow (0x49)

```
[u8  packet_id = 0x49]
[u32 event_id]         // position in the Client → Server reliable stream
[u32 trailer_id]       // the trailer (or towed vehicle); 0xFFFFFFFF is invalid
[u8  trailer_epoch]
[u32 tractor_id]       // the towing vehicle; 0xFFFFFFFF = unhitch
[u8  tractor_epoch]    // 0 on unhitch
```

Total: 15 bytes. **Hitching.** The game hitches and unhitches on the copy of the controlling player of the tractor (the
driver, or without a driver its syncer): a tow truck lowers its boom onto a vehicle, a tractor backs up to a trailer, a
hitch that is stretched or turned over breaks. The client sends `VehicleTow` for each such change once the game has made
it on its copy (a change the game refuses sends nothing; a hitch it cannot report it undoes at once). On the other copies
the game does not change the hitch; the server holds them. There is no unhitch key.

- **Hitch:** the server accepts it from a live, spawned player who controls the tractor, if both vehicles of these epochs
  are intact, streamed to the player and in the player's virtual world and interior; the trailer has no driver, does not
  hang on anything, the tractor tows nothing, the chain has no loop and at most 4 links; the game hitches the pair itself
  (tow truck 525: any vehicle except a trailer, a motorbike and a boat; tractor 531: the same and trailer 610; semis 403,
  514, 515 and trailers 606, 607: trailers; 552: 611; 485, 583: 606..608); and the server positions are within 25 m.
  Then the resource event `trailer_attach(trailer, tractor, player)`: `false` from a handler refuses; otherwise the
  server checks again and hitches.
- **Unhitch:** accepted from the player who controls the trailer's current tractor, for the trailer's epoch; raises
  `trailer_detach(trailer, tractor, player)`.
- Repeating the same hitch or unhitch changes nothing and raises no events. On a refusal, an unknown epoch, or a drop by
  the vehicle event rate limit (shared with `VehicleEnter`, see [`VehicleControl`](#vehiclecontrol-0x43)) the sender gets
  a `VehicleTrailer` with the server's hitch, and its copy returns to it.

A gamemode hitch (`dlmp.attach_trailer`) is checked the same way except for the player: the same model pairs (the game
holds no other hitch) and the same 25 m.

The controlling player of the tractor drives the hitched trailer: the server makes it the trailer's syncer
([`VehicleSyncer`](#vehiclesyncer-0x3c)), and it sends the trailer's frames only while its copy of the trailer hangs on
exactly the server's hitch (or on nothing, if there is no hitch). A hitch the game does not make on its copy it unhitches
(`VehicleTow` without a tractor, event `trailer_detach`). The server unhitches a vehicle itself, without resource events,
when a driver gets into it, when the trailer or the tractor is wrecked, and on their respawn and removal. A frozen vehicle
([`VehicleTransform`](#vehicletransform-0x54)) is never hitched, as trailer or as tractor.

Example: [`vehicle_tow.bin`](../fixtures/protocol/vehicle_tow.bin).

### VehicleTrailer (0x4A)

```
[u8  packet_id = 0x4A]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 trailer_id]
[u32 tractor_id]       // 0xFFFFFFFF = hitched to nothing
[u8  place]            // 1 = the gamemode hitched it: the trailer is placed at the tractor's hook; only with a tractor_id
```

Total: 14 bytes. The trailer's current hitch, sent to everyone the trailer is streamed to on every change (critical, like
`VehicleOccupancy`), and to the sole sender of a refused `VehicleTow`. The recipient brings its copy to it as soon as it
has both vehicles and holds it there: a break the game makes on a copy without control of the tractor is not let
through, and a removed hitch is restored (at most once per 0.5 s). `place = 1` (`dlmp.attach_trailer`) puts the trailer
at the hook with the tractor's heading, and the boom of the tow truck and the tractor at 10000; otherwise the hitch pulls
the trailer from where it stands. The copy of the tractor's controlling player always puts the trailer at the hook when
it brings it to the hitch: its pose of the trailer is the source of frames, and a pose the game cannot hold on a hitch
would break the hitch at once. `place` without a tractor or `place` > 1 drops the packet.

Example: [`vehicle_trailer.bin`](../fixtures/protocol/vehicle_trailer.bin).

### VehicleWinch (0x4F)

```
[u8  packet_id = 0x4F]
[u32 event_id]         // position in the Client → Server reliable stream
[u32 vehicle_id]       // the load; 0xFFFFFFFF is invalid
[u8  vehicle_epoch]
[u32 heli_id]          // the helicopter whose magnet picked it up; 0xFFFFFFFF = released
[u8  heli_epoch]       // 0 on release
```

Total: 15 bytes. **Winch.** The gamemode gives a helicopter a winch (`dlmp.set_vehicle_winch`, a bit in
[`VehicleParams`](#vehicleparams-0x42)); the rope hangs on every copy. The pilot lowers and raises the rope with the
game's keys, the magnet at its end picks up the vehicle it touches, and the pilot releases it with the drop key. Only the
copy of the helicopter's controlling player (the pilot, without a pilot its syncer; keys only for the pilot) picks up and
releases. The client sends `VehicleWinch` for each change once the game has made it on its copy (a vehicle that is not
the server's, a vehicle with people in it, or something that is not a vehicle it releases at once); on other copies the
magnet picks up nothing and local keys do not reach the rope.

- **Pick-up:** the server accepts it from a live, spawned player who controls the helicopter, if both vehicles of these
  epochs are intact, streamed to the player and in the player's virtual world and interior; the helicopter has a winch
  whose magnet takes this model (magnet: cars, monster trucks, motorbikes, Dinghy 473 and Vortex 539, but not the quad
  bike, bicycles, trailers, trains, other boats or aircraft; small magnet: only RC Tiger 564); nobody sits in the load (in
  any seat) and nobody drives it remotely; neither the load nor the helicopter is in a hitch; the helicopter carries
  nothing; the load does not hang on another helicopter; and the server positions are within 30 m. Then the resource
  event `winch_attach(vehicle, heli, player)`: `false` from a handler refuses; otherwise the server checks again and hangs
  the load.
- **Release:** accepted from the player who controls the load's current helicopter, for the load's epoch; raises
  `winch_detach(vehicle, heli, player)`.
- Repeating the same changes nothing and raises no events. On a refusal, an unknown epoch, or a drop by the vehicle event
  rate limit (shared with `VehicleEnter`) the sender gets a `VehicleLift` with the server state, and its copy returns to it.

The controlling player of the helicopter drives the load: the server makes it the load's syncer
([`VehicleSyncer`](#vehiclesyncer-0x3c)), and it sends the load's frames only while its copy of the load hangs on exactly
the server's helicopter (or on nothing). The server releases the load itself, without resource events, when a player gets
into it (any seat) or someone takes it remotely, when the load or the helicopter is wrecked, on their respawn and
removal, and when the winch is removed or changed. A frozen vehicle ([`VehicleTransform`](#vehicletransform-0x54)) is
never picked up, as load or as helicopter.

Example: [`vehicle_winch.bin`](../fixtures/protocol/vehicle_winch.bin).

### VehicleLift (0x50)

```
[u8  packet_id = 0x50]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 vehicle_id]       // the load
[u32 heli_id]          // the helicopter whose winch carries it; 0xFFFFFFFF = none
```

Total: 13 bytes. The load's current winch, sent to everyone the vehicle is streamed to on every change (critical, like
`VehicleOccupancy`), and to the sole sender of a refused `VehicleWinch`. The recipient hangs its copy on the magnet of the
helicopter's copy as soon as it has both and the helicopter has lowered its rope, and holds it there: a release the game
makes on a copy without control of the helicopter is not let through (the load is hung back at most once per 0.5 s), and
the magnet releases anything the server did not hang on the rope.

Example: [`vehicle_lift.bin`](../fixtures/protocol/vehicle_lift.bin).

### TrainState (0x4B)

```
[u8  packet_id = 0x4B]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 vehicle_id]       // the locomotive
[u8  flags]            // bit0 = faces along the track (clockwise), bit1 = derailed, bit2 = the packet sets the speed,
                       // bit3 = the game does not derail it
[f32 speed]            // speed along the track, units per step, + = distance grows; only with bit2, otherwise 0
```

Total: 14 bytes. **A train's direction, derailment and derail protection; authority: the server.** Sent to everyone the
train is streamed to (critical, like `VehicleOccupancy`) on every change: a derailment the controlling player reported
(see [`VehicleFrame`](#vehicleframe-0x3a)), and the gamemode commands `dlmp.set_train_direction` / `set_train_derailed`
/ `set_train_speed` / `set_train_derailable`. The recipient holds its copy at the server's direction and derailment. A
reversal turns every carriage around (the carriages keep their places on the track, and the reversed locomotive pushes
them); a derailment releases every carriage into physics; a return puts the locomotive, stationary, at the nearest point
of its track. The driver's copy keeps its own derailment until it is confirmed and returns to the rails only on the
server's return. With bit3 every copy takes every curve on its rails at any speed, and a driver's copy that derailed
before it took bit3 returns to the rails, since the server refuses that derailment; the gamemode's derailment (bit1)
still applies. A respawn keeps bit3. Every copy of the same generation, including one created later, takes the speed
(bit2) once, and the controlling player's frames continue from it; a train without a driver brakes to a stop, as an
empty train does in the game. Unknown bits, NaN/Inf, `|speed|` > 4, and a speed without bit2 drop the packet.

Example: [`train_state.bin`](../fixtures/protocol/train_state.bin).

### VehicleRemote (0x4C)

```
[u8  packet_id = 0x4C]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 vehicle_id]       // the RC the recipient now drives; 0xFFFFFFFF = none any more
[u8  detonation]       // 1 = the fire key and an RC Bandit crash blow it up; 0 with 0xFFFFFFFF
```

Total: 10 bytes. **Remote-controlled vehicles.** Sent only to the player concerned (the packet names no player), critical.
The gamemode gives a player an RC model (`dlmp.set_remote_vehicle`): the client takes its copy under remote control (the
camera and keys drive the RC; the body stands still with neutral input in `PlayerSync`), and the server makes the player
the RC's syncer (see [`VehicleSyncer`](#vehiclesyncer-0x3c); frames as in [`VehicleFrame`](#vehicleframe-0x3a)). An RC
has no driver: to observers it is an ordinary vehicle without a driver. The packet comes again when `detonation` changes,
and with `0xFFFFFFFF` when the RC is released: an exit by key ([`VehicleRemoteExit`](#vehicleremoteexit-0x4d)), the RC
farther than `dlmp.rc_range()` from the body by the RC's frame (150 m by default, at most 180), death, a world scope
change, getting into a vehicle, the RC's explosion, respawn or removal, or `dlmp.remove_remote_vehicle`. The RC's engine
is an ordinary parameter (see [`VehicleParams`](#vehicleparams-0x42)) that the gamemode switches on: an RC has no seated
driver to send `VehicleControl`. `detonation` is the gamemode's setting, and 0 while the RC is damage-proof
([`VehicleParams`](#vehicleparams-0x42) bit9). Detonation: see [`VehicleExplode`](#vehicleexplode-0x3d). A client that
has blown up an RC does not take it again until the next `VehicleRemote`: a detonation under a `detonation` value the
server has already changed is refused, and the packet with the new value returns the RC. `detonation` above 1, or
non-zero with `0xFFFFFFFF`, drops the packet.

Example: [`vehicle_remote.bin`](../fixtures/protocol/vehicle_remote.bin).

### VehicleRemoteExit (0x4D)

```
[u8  packet_id = 0x4D]
[u32 event_id]         // position in the Client → Server reliable stream
[u32 vehicle_id]       // the RC the sender drives
```

Total: 9 bytes. **Leaving an RC.** The F key while the player drives an RC. The server releases the RC
(`VehicleRemote` with `0xFFFFFFFF`) only if the sender drives exactly this RC; the rate limit is shared with
`VehicleEnter`. Resources get `player_remote_exit(player, vehicle, "exit")` (`"range"` when the RC is released by
distance). Another player's RC or a repeated exit is a no-op with a [`ServerAck`](connection.md#serverack-0x0f).

Example: [`vehicle_remote_exit.bin`](../fixtures/protocol/vehicle_remote_exit.bin).

### VehicleRemoteEnter (0x4E)

```
[u8  packet_id = 0x4E]
[u32 event_id]         // position in the Client → Server reliable stream
[u32 vehicle_id]       // an RC near the sender
```

Total: 9 bytes. **Taking an RC by key.** The F key on foot near an RC: nobody boards an RC, so this is how a player
takes it again after an exit. The server checks the same as for a gamemode grant ([`VehicleRemote`](#vehicleremote-0x4c):
alive, on foot, not cuffed, the same world scope, the RC streamed, not wrecked, nobody driving it), plus the RC's lock, that the
sender drives no RC (exit first), that the sender is not frozen and has enter / exit
([SetDisabledControls](player.md#setdisabledcontrols-0xd8)), and that the RC is within 10 m of the sender's position;
the rate limit is shared with `VehicleEnter`. A request that passes goes to resources as
`player_remote_enter(player, vehicle)`: `false` from a handler refuses; otherwise the server checks again and grants the
RC (`VehicleRemote`). A refusal is only a `ServerAck`; there is no other answer.

Example: [`vehicle_remote_enter.bin`](../fixtures/protocol/vehicle_remote_enter.bin).

### VehicleSyncer (0x3C)

```
[u8  packet_id = 0x3C]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 vehicle_id]
[u8  active]           // 1 = start syncing, 0 = stop
```

Total: 10 bytes. **The syncer of a vehicle without a driver.** Sent only to the syncer itself. The server keeps at most
one syncer per vehicle without a driver, chosen in this order:

1. a hitched vehicle ([`VehicleTrailer`](#vehicletrailer-0x4a)): the player who controls its tractor (the driver or the
   tractor's syncer), if the vehicle is streamed to that player; its passengers do not sync it. Likewise a winch load
   ([`VehicleLift`](#vehiclelift-0x50)): the player who controls the helicopter;
2. a vehicle with a passenger: the first passenger;
3. otherwise the previous syncer, while the vehicle is streamed to it and it is closer than 130 m;
4. otherwise the nearest spawned player the vehicle is streamed to, within 130 m; if there is none, the vehicle has no
   syncer.

A vehicle with a driver has no syncer: the driver sends its frames. A driver who is paused (`paused` in its
[`PlayerSync`](player.md#playersync-0x03)) or frozen ([`SetFrozen`](player.md#setfrozen-0x72)) does not count: the vehicle
gets a syncer by the rules above, and after the pause the driver takes the vehicle over from wherever the syncer brought
it. A paused or frozen player is never a syncer. The choice is recomputed on every streaming update (the server's
periodic tick and any change of seats). A change of syncer sends `active = 0` to the previous one and `active = 1` to the
new one, and raises the resource event `vehicle_syncer(vehicle, syncer, previous)` (`nil` = no syncer / the previous one
left), once per vehicle per handled packet or tick: changes within one pass collapse, and a return to the previous syncer
is not reported.

Example: [`vehicle_syncer.bin`](../fixtures/protocol/vehicle_syncer.bin).

### VehicleExplode (0x3D)

```
[u8  packet_id = 0x3D]
[u32 event_id]         // position in the Client → Server reliable stream
[u32 vehicle_id]
[u8  epoch]            // the vehicle generation that blew up
[u8  cause]            // 0 exploded, 1 drowned
[u8  has_attacker]     // 1 = an attacker follows, 0 = none (the fields are zero)
[u32 attacker_id]      // the player the copy holds as the last to damage it
[u32 attacker_token]   // its generation
```

Total: 20 bytes. **A vehicle's explosion.** The client blows up a server-owned vehicle only on
[`VehicleDeath`](#vehicledeath-0x3e); until then every copy holds off the explosion and keeps burning. The controlling
player (the driver, without a driver the syncer) sends `VehicleExplode` when its copy should blow up (burning, a crash, a
bomb) and repeats it at most once a second until the death is confirmed: an explosion refused at first (an instant one
from ramming) is accepted after the burning.

The server accepts the first explosion of the current `epoch` from a live player who controls the vehicle now, if the
server's health of the vehicle allows it: the vehicle has been burning (health below 250) for at least 4 s, or, for a
plane or helicopter, it burns and either moved faster than 0.2 per step in its last frame or the explosion has a credited
killer (below). A train neither explodes nor drowns: its `VehicleExplode` is refused. A damage-proof vehicle
([`VehicleParams`](#vehicleparams-0x42) bit9) does not explode: its explosion is refused, an RC's detonation too, and its
drowning is accepted. The vehicle then becomes a wreck
(health 0); entering it is refused (`VehicleOccupancy` `deny`; `dlmp.put_player_in_vehicle` returns an error); resources
get `vehicle_death(vehicle, cause, killer)` (`cause` is `"explosion"` or `"water"`, `killer` a player or `nil`). Another
player's, a repeated or a stale explosion is dropped silently. The occupants die in their own clients
([`DeathReport`](player.md#deathreport-0x1b) as usual), except those protected from the explosion's class, which survive
it ([Damage protection](combat.md#damage-protection)).

**RC detonation.** An RC explosion from the player who drives it ([`VehicleRemote`](#vehicleremote-0x4c)) with detonation
on is accepted at once, without burning, and credited to that player (`killer` is the sender; the attacker in the packet
does not matter); the RC is released. A player without vehicle fire
([SetDisabledControls](player.md#setdisabledcontrols-0xd8)) detonates only an RC Bandit, which a crash also blows up;
any other RC of theirs explodes by the usual rules.

**The vehicle's killer.** The attacker is whoever the game recorded as the last to damage the copy, if that is a player:
a shot, an explosion or fire; if it is a vehicle, its driver (an aircraft rocket, ramming). Damage from the world gives no
attacker. Ramming alone is never the cause. The server credits the attacker with an explosion (`cause = 0`) only if it is
not the sender itself and the same player of the same generation in the same scope explains the explosion with an
accepted action:

| Action | Window before the explosion | Distance from the vehicle |
|---|---|---|
| [`WeaponShot`](combat.md#weaponshot-0x09) whose ray passed within 8 of the center of the vehicle of this `epoch` | 20 s | — |
| [`ProjectileCreate`](combat.md#projectilecreate-0x30) 16 (grenade), [`SatchelDetonate`](combat.md#satcheldetonate-0x32) | 20 s | 60 / — |
| `ProjectileCreate` 18 (molotov), flamethrower, a credited explosion of another vehicle, [`CreateExplosion`](combat.md#createexplosion-0x5a) with this creator | 85 s | 80 |
| `ProjectileCreate` 19 / 20 (rocket) | 85 s | 200 (fired from a vehicle: plus the rocket's flight path, see `ProjectileCreate`); a rocket 20 at any distance for its target vehicle of this `epoch` |
| [`CreateProjectile`](combat.md#createprojectile-0xd4) with this creator: 16, 18, 19 / 20 as the rows above | as above | as above, plus its flight |
| `CreateProjectile` 21 (freefall bomb) with this creator | 50 s | 60 across, plus its flight, at any height below its start |

The windows with fire cover the fire the cause leaves behind (65 s) and the burning of a vehicle it set alight. A
credited killer goes into `VehicleDeath` and `vehicle_death(vehicle, cause, killer)`. Everyone alive in the vehicle gets
that killer for 5 s: a `DeathReport` in that window raises `player_death` with this killer and weapon 51, unless another
accepted damage or that player's `VehicleExit` came first (a dead client sends no exit). The vehicle's explosion and fire
become the killer's cause for [`DamageReport`](combat.md#damagereport-0x0b) 51 / 37. Explosion damage occurs for everyone,
the controlling player included, only after the accepted explosion: the copies blow up on `VehicleDeath`. An uncredited
attacker means no killer. The server respawns a wreck nobody sits in only after its respawn delay
(`dlmp.set_vehicle_respawn_delay`); otherwise that is the gamemode's choice (`dlmp.respawn_vehicle`).
Covered: cars (including the quad bike), motorbikes, boats, helicopters and planes.

**Drowning (`cause = 1`).** The controlling player sends it when its copy has sunk so far that the engine dies and the
occupants drown, and has stayed so for more than 1.5 s of game time (a short dip is not a death). The server accepts it like an
explosion (once per `epoch`; an unknown cause is dropped): the vehicle becomes a wreck, but its health stays at the last
reported value; resources get `vehicle_death(vehicle, "water", nil)`. The server does not unseat the occupants; they get
out and drown as usual.

Example: [`vehicle_explode.bin`](../fixtures/protocol/vehicle_explode.bin).

### VehicleDeath (0x3E)

```
[u8  packet_id = 0x3E]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 vehicle_id]
[u8  epoch]
[u8  cause]            // as in VehicleExplode
[u8  has_killer]       // 1 = a killer follows, 0 = none (the fields are zero)
[u32 killer_id]        // the killer the server credited
[u32 killer_token]
```

Total: 20 bytes. An accepted `VehicleExplode`, sent to everyone the vehicle is streamed to, the sender included. The
recipient blows up its copy of this `epoch` (fire, explosion, death of the occupants) if it is not yet wrecked; a copy of
another `epoch` is left alone. It spares the occupants protected from the explosion's class by the protection it held
when the packet arrived; the server sends the changed [`PlayerTraits`](player.md#playertraits-0xc7) of the occupants
shown to the recipient before it ([Damage protection](combat.md#damage-protection)). The killer becomes the author of
this explosion and fire on the recipient, so their damage arrives in `DamageReport` with that killer. A drowned vehicle
(`cause = 1`) is left alone: it stays as it is and never explodes for anyone; a show of such a vehicle (`VehicleSync`
bit1) creates it looking intact, not as a silent hulk.

Example: [`vehicle_death.bin`](../fixtures/protocol/vehicle_death.bin).

### VehicleDamage (0x3F)

```
[u8  packet_id = 0x3F]
[u32 event_id]         // position in the Client → Server reliable stream
[u32 vehicle_id]
[u8  epoch]            // the vehicle generation
[VehicleDamageStatus status]
[u16 damage_rev]       // revision of the last gamemode damage command the copy took
```

Example: [`vehicle_damage.bin`](../fixtures/protocol/vehicle_damage.bin).

#### VehicleDamageStatus

```
[u32 panels]           // 4 bits per panel, nibble i = panel i: 0 LF fender, 1 RF, 2 LR, 3 RR, 4 windscreen,
                       // 5 front bumper, 6 rear bumper; each 0..3; bits 28..31 are 0
[u8  doors[6]]         // bonnet, boot, LF, RF, LR, RR; 0 intact, 2 damaged, 4 missing
[u32 lights]           // broken light bits: 2 bits per light, 1 = broken (mask 0x55)
[u8  wheels[4]]        // 0 intact, 1 burst, 2 fallen off
```

Total: 30 bytes (the status is 18). Whether a door is open is not damage: it is the open share in `VehicleState`, so a
door in the status is only 0, 2 or 4 (the server accepts ≤ 4 and clears the open bit 1 in a report).

**The vehicle's damage.** The controlling player (the driver, without a driver the syncer) sends it when its copy's status
changes, at most ~10 times a second (the latest wins). The server accepts a status of the current `epoch` from a live
player who controls the vehicle now, while the vehicle is neither wrecked nor damage-proof, if the values are in range (seven panels each
≤ 3 with the top nibble clear, doors ≤ 4, wheels ≤ 2) and `damage_rev` equals the server's current revision; otherwise
it drops the report silently. A report only adds damage: the server takes the per-component maximum with the stored
status (lights: the union within the mask); only the gamemode and a respawn repair. The stored status (shown to late
joiners, cleared by a respawn) goes to the others as `RemoteVehicleDamage`, only if it changed. Covered: cars (and the
quad bike, monster trucks) and motorbikes. A motorbike's status is its wheels only: `wheels[0]` front and `wheels[1]` rear
(0 intact, 1 burst), the rest zero. Bicycles, boats and aircraft have no status.

### RemoteVehicleDamage (0x40)

```
[u8  packet_id = 0x40]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 vehicle_id]
[u8  epoch]
[VehicleDamageStatus status]
[u16 damage_rev]       // revision of the last gamemode damage command
```

Total: 30 bytes. An accepted `VehicleDamage`, sent to everyone the vehicle is streamed to except the sender. A recipient
that does not control the vehicle brings its copy of this `epoch` to the status: parts coming off now fly off, parts lost
earlier do not; where the status is less damaged than the copy, the copy is repaired first. A copy the recipient does not
control is checked against the last status once a second, so its local damage does not stay. The windscreen (panel 4) is
drawn cracked at 1 or 2 and knocked out at 3.

A status the gamemode sets (`set_vehicle_damage_status` / `repair_vehicle`, and the stored one when it makes the vehicle
damage-proof) goes to everyone the vehicle is streamed to,
**including** the controlling player, with a new `damage_rev` (the relay of a report does not change the revision). The
controlling player brings its copy to it (with parts flying off) and from then on sends `VehicleDamage` with that
revision; the server drops its report sent before the command.

Example: [`remote_vehicle_damage.bin`](../fixtures/protocol/remote_vehicle_damage.bin).

### VehicleHealth (0x41)

```
[u8  packet_id = 0x41]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 vehicle_id]
[u8  epoch]            // the vehicle generation
[f32 health]           // 0 ..= 100000; 1000 is full
[u16 health_rev]       // the new health command revision
```

Total: 16 bytes. **The vehicle's health from the gamemode.** The server sends it to everyone the vehicle is streamed to,
including the controlling player, when the gamemode sets the health (`set_vehicle_health`, `repair_vehicle`) or makes the
vehicle damage-proof (with the health the server holds, 0 if it is below); never for a wreck. Every recipient sets this health on its copy of this `epoch` (below 250 the vehicle burns and blows up as usual, at
the controlling player). A non-controlling recipient holds it until a frame with a new health arrives. A copy that set
this health echoes `health_rev` in `VehicleState` from that moment; a frame with an older health revision does not change
the health. Revisions are `u16`: a copy lags behind by fewer than 512 commands (beyond that the reliable lane disconnects
it), so an equality check never mistakes an old revision after a wrap. A `VehicleSync` show after the command carries the
new health and revision.

Example: [`vehicle_health.bin`](../fixtures/protocol/vehicle_health.bin).

### VehicleParams (0x42)

```
[u8  packet_id = 0x42]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 vehicle_id]
[u16 params]           // bit0 engine, bit1 lights, bit2 locked for the recipient, bit3 magnet, bit4 small magnet
                       // (the helicopter's winch, at most one of the two), bit5 alarm, bit6 siren, bit7 objective marker
                       // for the recipient, bit8 has a siren, bit9 damage-proof
[u8  doors]            // doors open by the last command (bit = bonnet, boot, LF, RF, LR, RR)
[u8  doors_set]        // doors this command opened or closed
[u16 siren_rev]        // revision of the last gamemode siren switch; the driver's copy echoes it in its frames
```

Total: 15 bytes. **Vehicle parameters; authority: the server.** They change by a gamemode command
(`dlmp.set_vehicle_engine`, `set_vehicle_lights`, `set_vehicle_locked`, `set_vehicle_door`, the helicopter winch
`set_vehicle_winch`, `set_vehicle_alarm`, `set_vehicle_siren`, `set_vehicle_has_siren`, `set_vehicle_damage_proof`,
`set_vehicle_locked_for`, `set_vehicle_objective`) or by a driver's `VehicleControl` the gamemode lets through. The server sends the packet to
everyone the vehicle is streamed to when a parameter changes (a door command always); a parameter of one player goes to
that player only. `params` and `doors` are the full state, and a `VehicleSync` show carries the same. The lock (bit2) is
the recipient's own if the gamemode set one, otherwise the vehicle's; the objective marker (bit7) is only the recipient's
own.

**Defaults.** Everything is off, the doors are closed, the vehicle is unlocked; a siren exists on models that have one
(Firetruck 407, Ambulance 416, Mr Whoopee 423, 427, 433, 490, 523, 528, 596..599, 601; not Rhino 432 and not the
Predator boat 430). A siren can be given only to cars, motorbikes, bicycles and Vortex 539; on boats, aircraft, trains,
trailers and RCs it is mute. The core never starts an engine on its own. A respawn is a new life with default parameters:
the engine, lights, alarm and siren are off, the doors closed, and the lock, the winch and the per-player parameters are
removed (a gamemode that needs a permanent lock or winch sets them after `dlmp.respawn_vehicle`); a given or removed
siren (bit8) and damage-proofing (bit9, off unless the vehicle was created with it) stay. A player leaving also removes that player's parameters.

The recipient:

- holds its copy's engine equal to `params` every frame (the game starts it itself when a driver gets in); without the
  engine the vehicle does not move, and a sinking vehicle's engine does not start;
- sets the lights, the lock and the winch on a change (the lights shine only with the engine running, as the game draws
  them); a removed or changed winch takes the rope and hook away and releases the load, and the helicopter lowers a new
  rope on its next step;
- opens or closes the doors in `doors_set` once (on a show, the open ones from `doors`); afterwards a door lives as usual
  (swings, closes when someone gets in), and its open share travels in `VehicleState`;
- keeps the alarm sounding while bit5 is set (the horn sounds intermittently, the lights flash only with the engine
  running), and a cleared bit silences it; it is heard on cars and motorbikes;
- sets the siren (bit6) and its presence (bit8) on a change: a vehicle with a given siren switches it on with a short
  press of the driver's horn and sounds without flashing lights; a vehicle whose siren was removed only sounds its horn;
- sets the objective marker (bit7), an arrow above the vehicle without a radar icon, on a change;
- holds its copy damage-proof (bit9) every frame, except a wreck the server confirmed.

**Damage-proofing (bit9).** Every copy of a damage-proof vehicle, not only the controlling player's, keeps it whole: no
health lost to bullets, blows, ramming, crashes, falls, lying on its roof, fire or explosions; no new visible damage
(a cracked windscreen included); no burst tyres; no fire and no explosion. It still drowns in deep water, a ram or a blast
still pushes it, and the rider of a motorbike, bicycle or quad bike is not thrown off in a crash. The server takes no
loss from it: a frame does not lower its health ([`VehicleFrame`](#vehicleframe-0x3a)), a
[`VehicleDamage`](#vehicledamage-0x3f) is dropped and an explosion is refused ([`VehicleExplode`](#vehicleexplode-0x3d)).
Turning it on is followed, on the same lane, by a [`VehicleHealth`](#vehiclehealth-0x41) and a
[`RemoteVehicleDamage`](#remotevehicledamage-0x40) with the health (0 if it is below) and status the server holds and new
revisions, to everyone the vehicle is streamed to, the controlling player included: damage the controlling copy took
before it held the flag goes back, and its frames of the old health are dropped. The controlling player sends no
`VehicleDamage` for a damage-proof vehicle and keeps its copy at the server's status, as the other copies do. An RC's
driver gets [`VehicleRemote`](#vehicleremote-0x4c) with `detonation` 0 while the RC is damage-proof. A vehicle already
burning (health below 250) burns on without exploding until the gamemode raises its health. A wreck takes no change of
the flag. See [ADR 0134](../adr/0134-damage-proof-vehicles.md).

The server does not seat a player in a locked vehicle on a `VehicleEnter` (`VehicleOccupancy` `deny`), and the clients
show the attempt to open a locked door; `dlmp.put_player_in_vehicle` does not check the lock; getting out is always
possible.

Example: [`vehicle_params.bin`](../fixtures/protocol/vehicle_params.bin).

### VehicleMovingParts (0xD6)

```
[u8  packet_id = 0xD6]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 vehicle_id]
[u32 relay_seq]        // the vehicle's relay serial at the time of the command (see RemoteVehicleFrame)
[u8  gear]             // landing gear, as VehicleState.gear
[i16 turret_yaw]       // turret, as VehicleState.turret_yaw and turret_pitch
[i16 turret_pitch]
[u16 part]             // moving part, as VehicleState.part
[u16 gear_rev]         // revision of the last gamemode landing gear command
[u16 turret_rev]       // revision of the last gamemode turret command
[u16 part_rev]         // revision of the last gamemode moving part command
```

Total: 26 bytes. **The gamemode's landing gear, turret and moving part commands; authority: the controlling player,
with the server's command on top.** A command (`dlmp.set_vehicle_landing_gear_down`, `set_vehicle_turret`,
`set_vehicle_moving_part`) raises the revision of what it moves, and the server sends the packet with the full state it
holds to everyone the vehicle is streamed to, its controller included. A command that changes nothing sends nothing; a
wreck takes none.

- **Landing gear:** only on a plane whose gear retracts (Rustler 476, Shamal 519, Hydra 520, Nevada 553, AT-400 577,
  Andromada 592), with or without a pilot. The command sets or clears bit7 and keeps the position the server holds.
- **Turret:** Rhino 432, Firetruck 407 and SWAT 601, only with seat 0 empty (no player or actor in it): a driver's aim
  turns the turret back on its next step. The yaw is within −π..π, the pitch within ±π/2.
- **Moving part:** the models `VehicleState.part` lists, only with seat 0 empty; the part goes to `part` at once, past
  the pace the server allows a pilot's input.

A respawn puts the gear down, the turret straight ahead and the part at rest, and keeps the revisions. A model change
resets them too and raises the revision of each one the old model has, so a copy of the old model still waiting for the
new one resets them as after a command. A `RemoteVehicleFrame` whose serial is not newer than `relay_seq` (cached or
delayed in the network) does not set the part over the command; unlike a show, the packet carries no pose, so such a
frame still moves the copy and does not raise the vehicle's mark. The recipient takes each command once, when its
revision differs from the one its copy took:

- the landing gear goes on from where it stands toward up or down as bit7 says, as the gear key moves it (the whole way
  in 1 s); the position bits are not applied;
- the turret takes the yaw and pitch, also on a copy whose remote driver is still getting out;
- the part takes `part`, with its collision, unless a `RemoteVehicleFrame` newer than `relay_seq` has already arrived
  (it carries the part the server holds since); the controller's own copy always takes it.

The controller echoes the revisions in its [`VehicleFrame`](#vehicleframe-0x3a), and the server takes the gear, turret or
part of a frame only with the current revision, so a frame sent before a command does not undo it. The client decoder
rejects a `part` above 20000 and a turret outside the bounds of `VehicleState`.

Example: [`vehicle_moving_parts.bin`](../fixtures/protocol/vehicle_moving_parts.bin).

### VehicleControl (0x43)

```
[u8  packet_id = 0x43]
[u32 event_id]         // position in the Client → Server reliable stream
[u32 vehicle_id]
[u8  control]          // 0 engine, 1 lights, 2 lock
[u8  value]            // 1 on / lock, 0 off / unlock
```

Total: 11 bytes. **The driver's keys.** The server accepts only the engine and the lights, from the player in seat 0 of
this vehicle who is not frozen, while the vehicle is not wrecked (`control = 2` is dropped: only the gamemode locks a
vehicle), and raises the resource event `vehicle_control(vehicle, player, control, on)` (`control` is `"engine"` or
`"lights"`). If no handler returns `false`, the server applies the request as a gamemode command (`VehicleParams` to
everyone); otherwise nothing changes. Everything else is dropped silently. A lock also holds the driver who locked it in,
so only the gamemode sets it (`dlmp.set_vehicle_locked`).

**Vehicle event rate limit.** `VehicleEnter`, `VehicleExit`, `VehicleControl`, `VehicleDamage`, `VehicleTow`,
`VehicleWinch`, `VehicleRemoteExit` and `VehicleRemoteEnter` of one connection share one limit: at most 30 at once and 15
a second. An event past it is acknowledged but dropped.

Example: [`vehicle_control.bin`](../fixtures/protocol/vehicle_control.bin).

### VehicleTuning (0x52)

```
[u8  packet_id = 0x52]
[u32 event_id]          // position in the per-recipient Server → Client reliable stream
[u32 vehicle_id]
[u16 components[17]]    // the part of each kind (index = kind, 0..16), 0 = none; part id 1000..=1193
[u8  paintjob]          // 0..=7, 0xFF = plain colors
[u8  plate[8]]          // A-Z, 0-9, space; all 0 = the game's plate (random on each copy)
[u8  flags]             // bit0 taxi light, bit1 held nitro
[u8  nitro]             // nitro charges left, 0..=100; 0 without nitro
```

Total: 54 bytes. **Vehicle tuning; authority: the server.** The gamemode sets it (`dlmp.add_vehicle_component`,
`remove_vehicle_component`, `set_vehicle_paintjob`, `set_vehicle_plate`, `set_vehicle_taxi_light`,
`set_vehicle_nitro_charges`, `set_vehicle_nitro_mode`); the client only applies it. Nitro charges: a part is installed
full (1008: 5, 1009: 2, 1010: 10, and full again when installed again), a respawn refills them, removal zeroes them; the
pilot's burning spends them ([`VehicleFrame`](#vehicleframe-0x3a)). Held nitro (bit1) burns while the pilot holds the
Nitro key, goes out on release and spends no charges; the bit is the vehicle's setting, sent with or without the part,
and a respawn and a model change keep it. The packet is the whole state; the server sends it, critical, to everyone
the vehicle is streamed to on a change, and after every `VehicleSync` show (including a respawn's) of a vehicle with
non-empty tuning. A respawn keeps the tuning.

Part kinds, as the game numbers them: 0 hood, 1 vents, 2 spoiler, 3 side skirts, 4 front bull bar, 5 rear bull bar,
6 lamps, 7 roof, 8 nitro, 9 hydraulics, 10 stereo, 11 unused, 12 wheels, 13 exhaust, 14 front bumper, 15 rear bumper,
16 misc. The server refuses a part the model does not take by the game's data (`carmods`): the model's class is car,
monster truck or quad bike; the part is in the model's own list (or is the pair of one); wheels, nitro, hydraulics and
stereo fit every such model. A paintjob must be below the model's paintjob count; the taxi light only fits 420 and 438.
A resource vehicle model takes its base's parts where it has the frames they go on: the tuning point of the part's kind
(both `ug_bonnet_left` and `ug_bonnet_right` for vents, both `ug_wing_left` and `ug_wing_right` for side skirts) or the
frame it replaces (`exhaust_ok`, `bump_front`, `bump_rear`); nitro, hydraulics, the stereo, wheels and misc parts need
none. Its paintjob count is its own ([Vehicle model files](resources.md#vehicle-model-files)).
The client decoder rejects a packet with a part id out of range, a paintjob ≥ 8 (other than 0xFF), a plate character
outside the set or a partly set plate, an unknown flag, or more than 100 charges.

The recipient brings every copy of the vehicle to the packet, including one created later (after streaming or a
respawn), and a vehicle without tuning to the empty state: parts missing from the packet are removed (including the
hydraulics the game gives lowriders on its own when it creates them). A part is loaded before it is installed; a part
that does not fit the model by the client's data or sits in the wrong kind is skipped. The nitro charges are set right
after the parts, once per packet: between packets the driver's copy spends them itself, as the game does. Held nitro
never runs out on any copy; the local driver's copy lights it while the Nitro key is held, keeps it burning as long as
the key stays down, and puts it out on release, so the next press lights it at once. A copy with no driver or with a
paused one puts held nitro out, whatever part is still loading. The paintjob, plate and taxi light are set after the
parts; a removed plate becomes a new random one. A copy keeps its colors
under a paintjob and shows them again when the paintjob is removed. Hiding a vehicle forgets its tuning (the next show sends it again).

Example: [`vehicle_tuning.bin`](../fixtures/protocol/vehicle_tuning.bin).

### VehicleHandling (0x53)

```
[u8  packet_id = 0x53]
[u32 event_id]          // position in the per-recipient Server → Client reliable stream
[u32 vehicle_id]
[u32 mask]              // bit i = property i is set by the gamemode; bits 28..31 are 0
[f32 values[28]]        // the value of a set property (HANDLING.CFG units), 0 for one not set
```

Total: 125 bytes. **Vehicle handling; authority: the server.** The gamemode sets it on the vehicle
(`dlmp.set_vehicle_handling`) and on its model (`dlmp.set_model_handling`); the server merges the two, the vehicle's
properties over its model's profile, and sends the result, so a property counts as set when either sets it. The client
only applies it. The packet is the whole state; the server sends it, critical, to everyone the vehicle is streamed
to on a change (a model profile changes every vehicle of the model that it reaches), and after every `VehicleSync` show
(including a respawn's) of a vehicle with at least one property set. A respawn keeps the handling.

| i | Property | Range | i | Property | Range |
|---|---|---|---|---|---|
| 0 | `mass`, kg | 1..=100000 | 14 | `suspension_damping` | 0..=100 |
| 1 | `turn_mass` | 1..=10000000 | 15 | `suspension_high_speed_damping` | 0..=600 |
| 2 | `drag_coeff` | 0..=200 | 16 | `collision_damage_multiplier` | 0..=10 |
| 3–5 | `center_of_mass_x` / `_y` / `_z`, m | −10..=10 | 17 | `max_velocity`, km/h | 0.1..=1000 |
| 6 | `traction_multiplier` | −100..=100 | 18 | `engine_acceleration` | 0..=1000 |
| 7 | `traction_loss` | 0..=100 | 19 | `engine_inertia` | 0.01..=1000 |
| 8 | `traction_bias` | 0..=1 | 20 | `number_of_gears` | 1..=5, integer |
| 9 | `brake_deceleration` | 0..=1000 | 21 | `drive_type`: 0 front, 1 rear, 2 all wheels | 0..=2, integer |
| 10 | `brake_bias` | 0..=1 | 22 | `suspension_upper_limit`, m | −1..=1 |
| 11 | `abs` | 0 or 1 | 23 | `suspension_lower_limit`, m | −1..=1 |
| 12 | `steering_lock`, degrees | 0..=360 | 24 | `suspension_front_rear_bias` | 0..=1 |
| 13 | `suspension_force_level` | 0..=100 | 25 | `suspension_anti_dive_multiplier` | 0..=10 |
| | | | 26 | `steer_rear_wheels` | 0 or 1 |
| | | | 27 | `handbrake_rear_wheel_steer` | 0 or 1 |

**Suspension.** With a suspension limit set (bit 22 or 23), the upper limit is at least 0.01 above the lower one and the
suspension force is at least 0.01, counting the model's value for a property not set; the server refuses a change that
would break this.

The client decoder rejects a packet with a property bit ≥ 28, a set property's value out of range (or NaN), a fractional
ABS, gear count, drive type or flag, a non-zero value of a property that is not set, both limits set less than 0.01
apart, or the suspension force set below 0.01 together with a limit. Model flags and the other handling flags are not
settable by the gamemode.

The recipient applies the set properties on top of the model's values from `HANDLING.CFG` to every copy of the vehicle,
including one created later (after streaming or a respawn); a vehicle without set properties drives with the model's
values. Properties 21..=27 act on cars only (automobiles, including taxis, vans and trucks); the other vehicles keep
their model's values there. A change of a car's suspension limits moves the wheels of that copy only, not of other
vehicles of its model; a car with hydraulics recomputes its hydraulic poses from the new limits. A recipient that finds
the suspension broken with the model's values (a limit sent alone) keeps the vehicle's previous handling. Hiding a
vehicle forgets its handling.

Example: [`vehicle_handling.bin`](../fixtures/protocol/vehicle_handling.bin).

### VehicleTransform (0x54)

```
[u8  packet_id = 0x54]
[u32 event_id]          // position in the per-recipient Server → Client reliable stream
[u32 vehicle_id]
[u8  epoch]             // the vehicle generation
[u32 relay_seq]         // the vehicle's relay serial at the time of the command (see RemoteVehicleFrame)
[u16 pose_rev]          // the new transform revision
[u8  flags]             // bit0 position, bit1 rotation, bit2 velocity, bit3 angular velocity; bit4 frozen;
                        // bit5 a train's place on its track; bit6 the interior; bit 7 is 0
[f32 pos[3]]            // world position
[f32 rot[4]]            // unit quaternion x, y, z, w, as VehicleState.rot
[f32 move_speed[3]]     // velocity, game units per physics step
[f32 turn_speed[3]]     // angular velocity, radians per physics step
[f32 rail]              // bit5: distance along the track, meters from the track start, as VehicleState.rail
[u8  track]             // bit5: the track, 0..=3
[i32 interior]          // bit6: the interior the vehicle is in from now on, 0..=255
```

Total: 78 bytes. **Position, rotation, velocities and freezing of a vehicle, and a train's place on its track, by the
gamemode.** The controlling player
drives the vehicle's position and velocities; a gamemode command (`dlmp.set_vehicle_position` /
`set_vehicle_rotation` / `set_vehicle_velocity` / `set_vehicle_turn_velocity` / `set_vehicle_frozen`) is the server's,
with a revision. The server sends the packet, critical, to everyone the vehicle is streamed to, the controlling player
included; fields not set in `flags` are zero. The fields apply to the copy of this `epoch` once: a position teleports the
vehicle, which stops there (velocities 0); a rotation keeps the velocities. A copy that took the packet echoes
`pose_rev` in `VehicleState` from that moment; the server drops a frame with an older revision (as with `health_rev`;
the revisions are `u16`). The recipient raises the vehicle's mark to `relay_seq`, as with a `VehicleSync` show: a frame
sent before the command is not applied over it; if a frame newer than the command arrived before it, the pose and
velocities from the packet are not applied, since that frame already carries them. A copy not yet created takes the
packet as soon as it appears.

**Freezing (bit4).** Every copy holds the vehicle at the received `pos` / `rot` with zero velocities every frame and
before every physics step: neither the driver nor a push moves it. The server keeps its own pose in the frames of a
frozen vehicle (see [`VehicleFrame`](#vehicleframe-0x3a)). A freezing packet carries the server's position and rotation
once the vehicle has moved (the `moved` bit of [`VehicleSync`](#vehiclesync-0x36)); before that, only a rotation the
gamemode set.

**A vehicle that has not moved.** Until a frame of the unfrozen vehicle or a gamemode position places it, the server
holds a spawn point, not the vehicle's origin, and a level rotation at its heading, not the tilt of the ground under
each copy. So no packet for the vehicle carries bit0, and only a rotation the gamemode set (`set_vehicle_rotation`, a
pose committed in the [editor](editor.md)) carries bit1, including a freeze and the editor's restored pose. A copy that
is not held keeps its position and rotation; a copy that the packet freezes is held where and as it stands on its
wheels, or at the packet's rotation with bit1; a copy already held stays at its hold and drops a pose proposed on it in
the editor. A copy that does not stand yet (just created, the ground under it not loaded yet, or coming down onto its
wheels) falls straight down until it stands, then is held there: without bit1 it turns freely as it lands, so it comes
to stand on its wheels on a slope, and is held at the rotation it stands at; with bit1 it is held at that rotation as it
falls. A vehicle without wheels is held where it is. A frame of a frozen vehicle does not count as a move, and its relay carries no pose
(held, see [`RemoteVehicleFrame`](#remotevehicleframe-0x3b)).

Unfreezing is a packet without bit4 and fields. A gamemode position or rotation also moves a frozen vehicle
(a packet with bit4); velocities are not set on it. A respawn keeps the freeze; a `VehicleSync` show of a frozen vehicle
(including a respawn's) is followed, critical, by this packet with the current revision, and likewise with the rotation
bit when the server's rotation of the vehicle is not level at its heading (a show does not restore velocities). A frozen
vehicle is never taken by a hitch ([`VehicleTow`](#vehicletow-0x49), `dlmp.attach_trailer`) or a winch
([`VehicleWinch`](#vehiclewinch-0x4f)), including as a tractor or a helicopter.

**A train's place on its track (bit5).** A train takes no other field: `dlmp.set_train_position` puts it at rest `rail`
meters along `track` (the server wraps a distance past the track's end around it), every carriage behind it, on every
copy of this `epoch`, the controlling player's included, with the revision and `relay_seq` rules above; a copy still off
its rails goes back on them first. The server moves the train itself to where the track puts the locomotive: its
position, its occupants and its streaming follow in the same response. A copy
sends no frame of the train until its next step has placed the train there, so the first frame with the new revision
carries the new position (see [`VehicleFrame`](#vehicleframe-0x3a)). The packet also follows a show of a train whose
place the server knows (see [`VehicleSync`](#vehiclesync-0x36)). The gamemode command is refused for a derailed train,
and without a track before any copy has reported the one the train is on.

**Another interior (bit6, always with bit0).** The server moves a vehicle into another interior with everyone aboard when
it enters or leaves a mod shop. Only the occupants get this bit: the recipient sets its own area to `interior`, loads the
world around `pos` and moves its copy there with itself in it. An occupant still on its way into its seat is seated at
once, and one the server took out of the vehicle before the copy moved is put at `pos` on foot. The move replaces a
[`TeleportPlayer`](player.md#teleportplayer-0x15) received earlier and not applied yet, and a later one replaces the
move. To every other client the vehicle and its occupants leave one world scope and appear in the other through the
usual shows and hides, and [`ScopeChanged`](player.md#scopechanged-0x5d) follows this packet for each occupant.

**Server checks.** The position is inside the world (as in `VehicleFrame`), the velocity ≤ 200 m/s, the angular velocity
≤ 25 rad/s (on the wire per step, divided by 50), all finite; the vehicle is not a train and not a wreck. A train's
place: 0 ≤ `rail` ≤ 100000, finite, `track` ≤ 3. A new
position, rotation or freeze first releases the vehicle from any hitch and winch (both ends, `VehicleTrailer` /
`VehicleLift`); a new position carries the occupants along (their server position is the vehicle's until their next
frame), and streaming follows it in the same response. The client decoder rejects an unknown bit, NaN/Inf, a set field outside the vehicle frame bounds (position inside the world,
|rotation norm − 1| ≤ 0.1, velocity ≤ 5, angular velocity ≤ 1 per step, `rail` 0..=100000, `track` ≤ 3, `interior` 0..=255), an interior
without a position, and a non-zero field that is not set.

Examples: [`vehicle_transform.bin`](../fixtures/protocol/vehicle_transform.bin),
[`vehicle_transform_rail.bin`](../fixtures/protocol/vehicle_transform_rail.bin),
[`vehicle_transform_interior.bin`](../fixtures/protocol/vehicle_transform_interior.bin).

### VehicleColors (0x55)

```
[u8  packet_id = 0x55]
[u32 event_id]          // position in the per-recipient Server → Client reliable stream
[u32 vehicle_id]
[u8  color1][u8 color2] // primary / secondary color index, 0..=127
```

Total: 11 bytes. **Repainting a vehicle by the gamemode.** The server sends it to everyone the vehicle is streamed to when
the gamemode changes the colors (`dlmp.set_vehicle_colors`); only for a vehicle that is not wrecked, and not without a
change. Every recipient repaints its copy and reapplies the paintjob, if there is one
([`VehicleTuning`](#vehicletuning-0x52)). A respawn keeps the colors; a `VehicleSync` show carries the current ones. The
client decoder rejects a color above 127.

Example: [`vehicle_colors.bin`](../fixtures/protocol/vehicle_colors.bin).

### VehicleDirt (0xCE)

```
[u8  packet_id = 0xCE]
[u32 event_id]          // position in the per-recipient Server → Client reliable stream
[u32 vehicle_id]
[u8  dirt]              // dirt level, 0 (clean) ..= 15
```

Total: 10 bytes. **The gamemode set a vehicle's dirt level** (`dlmp.set_vehicle_dirt`). The server sends it to everyone
the vehicle is streamed to; only for a vehicle that is not wrecked, and not without a change. Every recipient holds the
new level on its copy, as it holds the level of the show ([`VehicleSync`](#vehiclesync-0x36)). The client decoder rejects
a level above 15.

Example: [`vehicle_dirt.bin`](../fixtures/protocol/vehicle_dirt.bin).

### VehicleGravity (0xE1)

```
[u8  packet_id = 0xE1]
[u32 event_id]          // position in the per-recipient Server → Client reliable stream
[u32 vehicle_id]
[u8  set]               // 1 = the vehicle has its own gravity; 0 = it follows the gravity of its world
[f32 x, y, z]           // where it pulls, units per step²; length ≤ 0.1; 0, 0, 0 when set = 0
```

Total: 22 bytes. **The gravity a vehicle falls by** ([ADR 0143](../adr/0143-vehicle-gravity.md)), set by the gamemode
(`dlmp.set_vehicle_gravity`). (0, 0, −0.008) is the game's own gravity. The server sends the packet to everyone the
vehicle is streamed to when the gravity changes, and after a show of a vehicle that has its own, a wreck included; a show
without one leaves the copy with the gravity of its world ([`WorldGravity`](world.md#worldgravity-0xbd)). A respawn and a
model change keep it. The gravity of a wreck does not change, and a train has none.

Every recipient, the controlling one included, pulls its copy by the vector in each physics step instead of the world's
gravity. An empty vehicle at rest is woken when the vector changes, and every frame while the vector points anywhere but
down. The recipient caps the vehicle's speed and height as under a world gravity, and stops a move outward 25 m before
the sides of the world. The chase camera turns until the pull points down on the screen, a car takes damage from lying on
its roof as the vector has it, and the hop of an exploding vehicle goes against the vector. The client decoder rejects a
vector that is not finite or is longer than 0.1, a `set` above 1 and a vector with `set = 0`.

There is no confirmation packet: the server judges the controller's frames by the vector, and by the earlier ones until
the controller has acknowledged the newest for a second.

Examples: [`vehicle_gravity.bin`](../fixtures/protocol/vehicle_gravity.bin),
[`vehicle_gravity_world.bin`](../fixtures/protocol/vehicle_gravity_world.bin).

### VehicleGhost (0xDA)

```
[u8  packet_id = 0xDA]
[u32 event_id]         // position in the Server → Client reliable stream
[u32 vehicle_id]
[u8  moved]            // 1 = a player moves the vehicle, 0 = nobody does
[u32 ghost]            // the mover's mode, as SetGhost.ghost; 0 with moved = 0
```

Total: 14 bytes. **Whom the vehicle passes through** ([ADR 0135](../adr/0135-ghost-modes.md)). A vehicle takes the mode of
the player who moves it: its driver or, for an RC, whoever drives it remotely; a towed vehicle takes the mode of its
tractor's mover, and one on a winch that of the helicopter's. The server sends the packet to everyone the vehicle is
streamed to when the value changes, and after every show of a vehicle somebody moves. A show and a hide reset the
recipient's value to `moved = 0`. Delivery is critical, as for [`VehicleOccupancy`](#vehicleoccupancy-0x39).

A vehicle with `moved = 0` is solid for everyone. One with `moved = 1` and `ghost = 0` is solid except for bodies with the
mode `0xFFFFFFFF`. Which bodies pass through each other: [SetGhost](player.md#setghost-0xd9). A train's carriages follow
the engine's value. The client drops a packet with `moved` above 1, or with `moved = 0` and a non-zero `ghost`.

Example: [`vehicle_ghost.bin`](../fixtures/protocol/vehicle_ghost.bin).
