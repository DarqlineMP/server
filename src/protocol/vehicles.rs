//! Vehicle packets: sync, occupancy, damage, trailers, winches, trains and remote control (docs/protocol/vehicles.md).

use super::*;

/// The vehicle model ids a vehicle packet carries: the game's vehicle range. Trains in it are not spawnable
/// (`vehicle_models`), so the facade rejects them before the wire.
pub const MIN_VEHICLE_MODEL: u16 = 400;
pub const MAX_VEHICLE_MODEL: u16 = 611;

/// `VehicleState.flags` bit: the handbrake is on.
pub const VEHICLE_FLAG_HANDBRAKE: u8 = 0x01;

/// `VehicleState.flags` bits: the horn sounds / the siren is on.
pub const VEHICLE_FLAG_HORN: u8 = 0x02;

pub const VEHICLE_FLAG_SIREN: u8 = 0x04;

/// `VehicleState.flags` bit: the bicycle rider's bunny hop has taken off.
pub const VEHICLE_FLAG_HOP_JUMP: u8 = 0x08;

/// `VehicleState.flags` bit: the water cannon of a Firetruck / SWAT van sprays.
pub const VEHICLE_FLAG_WATER_CANNON: u8 = 0x10;

/// `VehicleState.flags` bit: the train is off its rails.
pub const VEHICLE_FLAG_DERAILED: u8 = 0x20;

/// `VehicleState.flags` bit: the police Maverick's searchlight is on.
pub const VEHICLE_FLAG_SEARCHLIGHT: u8 = 0x40;

/// `VehicleState.flags` bit, `RemoteVehicleFrame` only: the vehicle is frozen and has not moved, so the frame carries no
/// pose, velocities or driving inputs for the recipient to apply.
pub const VEHICLE_FLAG_HELD: u8 = 0x80;

/// `VehicleState.gear` (also in `VehicleSync` and `VehicleMovingParts`): the bit set while the landing gear is up or
/// going up, and the bits of how far up it is, 0 down ..= `VEHICLE_GEAR_POSITION` up.
pub const VEHICLE_GEAR_UP: u8 = 0x80;

pub const VEHICLE_GEAR_POSITION: u8 = 0x7F;

/// `TrainState.flags` bits: the train faces along its track (clockwise), is off its rails, the packet sets its speed,
/// and the game does not derail it.
pub const TRAIN_STATE_CLOCKWISE: u8 = 0x01;

pub const TRAIN_STATE_DERAILED: u8 = 0x02;

pub const TRAIN_STATE_SPEED: u8 = 0x04;

pub const TRAIN_STATE_NO_DERAIL: u8 = 0x08;

/// `VehicleSync.params` / `VehicleParams.params` bits. The lock and the objective marker are the recipient's own.
pub const VEHICLE_PARAM_ENGINE: u16 = 0x01;

pub const VEHICLE_PARAM_LIGHTS: u16 = 0x02;

pub const VEHICLE_PARAM_LOCKED: u16 = 0x04;

/// `VehicleSync.params` / `VehicleParams.params` bits of a helicopter's winch: a magnet, a small magnet (at most one).
pub const VEHICLE_PARAM_MAGNET: u16 = 0x08;

pub const VEHICLE_PARAM_SMALL_MAGNET: u16 = 0x10;

pub const VEHICLE_PARAM_ALARM: u16 = 0x20;

pub const VEHICLE_PARAM_SIREN: u16 = 0x40;

pub const VEHICLE_PARAM_OBJECTIVE: u16 = 0x80;

/// The vehicle has a siren the driver switches with the horn (its model's own, or one the gamemode gave it).
pub const VEHICLE_PARAM_HAS_SIREN: u16 = 0x100;

/// The vehicle is damage-proof: every copy holds it whole (ADR 0134).
pub const VEHICLE_PARAM_DAMAGE_PROOF: u16 = 0x200;

/// Doors in the `doors` bit masks (bit = index): bonnet, boot, front-left, front-right, rear-left, rear-right.
pub const VEHICLE_DOOR_COUNT: u8 = 6;

/// The highest vehicle color index (the game reads seven bits of it).
pub const VEHICLE_MAX_COLOR: u8 = 127;

/// The highest index of a vehicle model's extras (the game has six at most), and `VehicleSync.variant`'s "none".
pub const VEHICLE_MAX_EXTRA: u8 = 5;

pub const VEHICLE_NO_EXTRA: u8 = 0xFF;

/// `VehicleTransform.flags` bits: the fields it sets (position, rotation, move speed, turn speed), the vehicle is
/// frozen (always with position and rotation, where it is held), a train's place on its track (`rail`, `track`), and the
/// interior it is in from now on with everyone aboard (`interior`, always with a position).
pub const VEHICLE_TRANSFORM_POS: u8 = 0x01;

pub const VEHICLE_TRANSFORM_ROT: u8 = 0x02;

pub const VEHICLE_TRANSFORM_MOVE: u8 = 0x04;

pub const VEHICLE_TRANSFORM_TURN: u8 = 0x08;

pub const VEHICLE_TRANSFORM_FROZEN: u8 = 0x10;

pub const VEHICLE_TRANSFORM_RAIL: u8 = 0x20;

pub const VEHICLE_TRANSFORM_INTERIOR: u8 = 0x40;

/// `VehicleTuning`: one part per kind (index = kind, 0 = none), part ids, the plate length, "not set" for the
/// paintjob, the most paintjobs a model has and the taxi light bit; and the highest dirt level (`VehicleSync`,
/// `VehicleDirt`).
pub const VEHICLE_COMPONENT_SLOTS: usize = 17;

pub const MIN_VEHICLE_COMPONENT: u16 = 1000;

pub const MAX_VEHICLE_COMPONENT: u16 = 1193;

pub const VEHICLE_PLATE_LEN: usize = 8;

pub const TUNING_UNSET: u8 = 0xFF;

pub const MAX_VEHICLE_DIRT: u8 = 15;

pub const MAX_VEHICLE_PAINTJOBS: u8 = 8;

pub const VEHICLE_TUNING_TAXI_LIGHT: u8 = 0x01;
/// The nitro burns while its pilot holds the Nitro key, without charges (otherwise it burns charge by charge).
pub const VEHICLE_TUNING_NITRO_HOLD: u8 = 0x02;

/// The most nitro charges a vehicle holds (the biggest part comes with 10).
pub const MAX_VEHICLE_NITRO: u8 = 100;

/// `VehicleState.hydraulics`: the highest value (fully raised) and the furthest pose axis.
pub const VEHICLE_MAX_HYDRAULICS: u16 = 504;

pub const VEHICLE_MAX_HYDRAULIC_AXIS: i16 = 128;

/// `VehicleState.flags`: the bits a frame defines; the server clears the rest before the relay.
pub const VEHICLE_FLAGS_MASK: u8 = VEHICLE_FLAG_HANDBRAKE
    | VEHICLE_FLAG_HORN
    | VEHICLE_FLAG_SIREN
    | VEHICLE_FLAG_HOP_JUMP
    | VEHICLE_FLAG_WATER_CANNON
    | VEHICLE_FLAG_DERAILED
    | VEHICLE_FLAG_SEARCHLIGHT;

/// `VehicleState`: the coarse bounds of a driver's frame (game units and radians per physics step for the speeds). A
/// frame outside them comes from a broken or hostile sender and is dropped.
pub const VEHICLE_MAX_MOVE_SPEED: f32 = 5.0;
pub const VEHICLE_MAX_TURN_SPEED: f32 = 1.0;
pub const VEHICLE_ROT_NORM_TOLERANCE: f32 = 0.1;
pub const VEHICLE_MAX_STEER_ANGLE: f32 = std::f32::consts::FRAC_PI_2;
pub const VEHICLE_MAX_LEAN_ANGLE: f32 = std::f32::consts::FRAC_PI_2;
pub const VEHICLE_MAX_PEDAL: f32 = 100.0;
pub const VEHICLE_MAX_HOP: f32 = 25.0;
/// Flight controls run -1..1 in normal flight and past 1 on a damaged helicopter.
pub const VEHICLE_MAX_FLIGHT_CONTROL: f32 = 2.0;
pub const VEHICLE_MAX_ROTOR: f32 = 2.0;
/// The furthest the moving part of any model goes: the tow truck's fully lowered boom.
pub const VEHICLE_MAX_PART: u16 = 20000;

/// How far the moving part of `model` goes: the boom of the tow truck (525) and the farm tractor (531)
/// `VEHICLE_MAX_PART`, the Hydra's (520) nozzle 5000, the Dumper's bed, Packer's ramp, Dozer's blade, Forklift's fork and
/// Andromada's cargo door 2500, nothing elsewhere.
pub fn vehicle_max_part(model: u16) -> u16 {
    match model {
        525 | 531 => VEHICLE_MAX_PART,
        520 => 5000,
        406 | 443 | 486 | 530 | 592 => 2500,
        _ => 0,
    }
}
/// A turret's yaw wraps to -pi..pi, its pitch stays within a quarter turn.
pub const VEHICLE_MAX_TURRET_YAW: f32 = std::f32::consts::PI + 0.01;
pub const VEHICLE_MAX_TURRET_PITCH: f32 = std::f32::consts::FRAC_PI_2;
/// A train's rail distance (meters; the tracks are far shorter), its speed along the track (units per step, past any
/// speed a track keeps a train on) and how many tracks there are.
pub const VEHICLE_MAX_RAIL: f32 = 100_000.0;
pub const TRAIN_MAX_SPEED: f32 = 4.0;
pub const TRAIN_TRACKS: u8 = 4;
/// `VehicleState.hydraulics` besides `VEHICLE_MAX_HYDRAULICS`: off, switched on and running down, posed (..= 60), raised
/// (500 ..=).
pub const HYDRAULICS_POSED: u16 = 60;
pub const HYDRAULICS_RAISED: u16 = 500;

/// `VehicleHealth.health` and `VehicleState.health`: the highest health (also the most a gamemode sets), and the health
/// of a fresh or respawned vehicle (the game's own full health).
pub const VEHICLE_MAX_HEALTH: f32 = 100_000.0;
pub const VEHICLE_FULL_HEALTH: f32 = 1000.0;

/// `VehicleDamageStatus`: 7 panels of 4 bits each, the door and wheel states, and the broken-light bits (four lights,
/// each 0 intact or 1 smashed in its 2-bit field). A door state below missing: bit 0 = standing open, bit 1 = bashed.
pub const VEHICLE_PANELS: u32 = 7;
pub const VEHICLE_MAX_PANEL_STATE: u32 = 3;
pub const VEHICLE_MAX_DOOR_STATE: u8 = 4;
pub const VEHICLE_DOOR_OPEN: u8 = 1;
pub const VEHICLE_MAX_WHEEL_STATE: u8 = 2;
pub const VEHICLE_LIGHTS_MASK: u32 = 0x55;

/// `VehicleState.wheels`: one bit per wheel on the ground, bit i = wheel i in `VehicleDamageStatus.wheels` order (cars
/// front-left, rear-left, front-right, rear-right; bikes front, rear), and the bit that says the sender's physics found the
/// wheels in the vehicle's current life and transform (without it the wheels say nothing).
pub const VEHICLE_WHEELS_MASK: u8 = 0x0F;
pub const VEHICLE_WHEELS_KNOWN: u8 = 0x80;

/// Whether a health a gamemode or a map sets is in range.
pub fn vehicle_health_ok(health: f32) -> bool {
    health.is_finite() && (0.0..=VEHICLE_MAX_HEALTH).contains(&health)
}

/// Whether a decoded driver state is inside the coarse bounds (finite floats are guaranteed by the codec). A bound that
/// falls between two fixed-point steps holds at the step nearest it, so a state within the bounds passes after the trip.
pub fn vehicle_state_ok(s: &VehicleState) -> bool {
    let len = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let in_unit = |x: f32| (-1.01..=1.01).contains(&x);
    pos_in_world(s.pos)
        && (len(&s.rot) - 1.0).abs() <= VEHICLE_ROT_NORM_TOLERANCE
        && len(&s.move_speed) <= fixed::length_bound(VEHICLE_MAX_MOVE_SPEED, VELOCITY_SCALE)
        && len(&s.turn_speed) <= fixed::length_bound(VEHICLE_MAX_TURN_SPEED, RADIAN_SCALE)
        && in_unit(s.raw_steer)
        && s.steer.abs() <= fixed::step_bound(VEHICLE_MAX_STEER_ANGLE, RADIAN_SCALE)
        && in_unit(s.gas)
        && (0.0..=1.01).contains(&s.brake)
        && s.health.abs() <= VEHICLE_MAX_HEALTH
        && in_unit(s.lean)
        && s.lean_angle.abs() <= fixed::step_bound(VEHICLE_MAX_LEAN_ANGLE, RADIAN_SCALE)
        && (0.0..=VEHICLE_MAX_PEDAL).contains(&s.pedal)
        && (0.0..=VEHICLE_MAX_HOP).contains(&s.hop)
        && [s.yaw, s.pitch, s.roll, s.throttle]
            .iter()
            .all(|x| x.abs() <= VEHICLE_MAX_FLIGHT_CONTROL)
        && (0.0..=VEHICLE_MAX_ROTOR).contains(&s.rotor)
        && s.part <= VEHICLE_MAX_PART
        && s.turret_yaw.abs() <= VEHICLE_MAX_TURRET_YAW
        && s.turret_pitch.abs() <= fixed::step_bound(VEHICLE_MAX_TURRET_PITCH, WIDE_SCALE)
        && (0.0..=VEHICLE_MAX_RAIL).contains(&s.rail)
        && s.rail_speed.abs() <= TRAIN_MAX_SPEED
        && s.track < TRAIN_TRACKS
        && (0.0..=1.0).contains(&s.rope)
        && in_unit(s.nitro)
        && (s.hydraulics <= HYDRAULICS_POSED || (HYDRAULICS_RAISED..=VEHICLE_MAX_HYDRAULICS).contains(&s.hydraulics))
        && s.hydraulic_axes
            .iter()
            .all(|a| a.unsigned_abs() <= VEHICLE_MAX_HYDRAULIC_AXIS.unsigned_abs())
        && s.wheels & !(VEHICLE_WHEELS_MASK | VEHICLE_WHEELS_KNOWN) == 0
}

/// Whether the panel, door and wheel states of a damage status are in their ranges. The light bits are not checked:
/// whoever stores a status masks them with `VEHICLE_LIGHTS_MASK`.
pub(crate) fn damage_status_ok(s: &VehicleDamageStatus) -> bool {
    (0..VEHICLE_PANELS).all(|i| (s.panels >> (4 * i)) & 0xF <= VEHICLE_MAX_PANEL_STATE)
        && s.panels >> (4 * VEHICLE_PANELS) == 0
        && s.doors.iter().all(|&d| d <= VEHICLE_MAX_DOOR_STATE)
        && s.wheels.iter().all(|&w| w <= VEHICLE_MAX_WHEEL_STATE)
}

/// `VehicleHandling`: how many properties a gamemode sets (wire order in `vehicle_handling::PROPERTIES`), each one's
/// allowed range in HANDLING.CFG units, the ones that take whole numbers only (ABS, gears, drive type, the two steering
/// flags), and the smallest spring length (upper limit - lower limit, m) and suspension force of a vehicle with a
/// suspension limit set.
pub const HANDLING_PROPERTIES: usize = 28;

pub const HANDLING_RANGES: [(f32, f32); HANDLING_PROPERTIES] = [
    (1.0, 100_000.0),    // mass
    (1.0, 10_000_000.0), // turn mass
    (0.0, 200.0),        // drag
    (-10.0, 10.0),       // center of mass x
    (-10.0, 10.0),       // center of mass y
    (-10.0, 10.0),       // center of mass z
    (-100.0, 100.0),     // traction multiplier
    (0.0, 100.0),        // traction loss
    (0.0, 1.0),          // traction bias
    (0.0, 1000.0),       // brake deceleration
    (0.0, 1.0),          // brake bias
    (0.0, 1.0),          // ABS
    (0.0, 360.0),        // steering lock
    (0.0, 100.0),        // suspension force
    (0.0, 100.0),        // suspension damping
    (0.0, 600.0),        // suspension high-speed damping
    (0.0, 10.0),         // collision damage multiplier
    (0.1, 1000.0),       // top speed
    (0.0, 1000.0),       // engine acceleration
    (0.01, 1000.0),      // engine inertia
    (1.0, 5.0),          // gears
    (0.0, 2.0),          // drive type: front, rear, all
    (-1.0, 1.0),         // suspension upper limit
    (-1.0, 1.0),         // suspension lower limit
    (0.0, 1.0),          // suspension front / rear bias
    (0.0, 10.0),         // anti-dive multiplier
    (0.0, 1.0),          // rear wheels steer
    (0.0, 1.0),          // handbrake steers the rear wheels
];

pub const HANDLING_ABS: usize = 11;

pub const HANDLING_SUSPENSION_FORCE: usize = 13;

pub const HANDLING_GEARS: usize = 20;

pub const HANDLING_DRIVE_TYPE: usize = 21;

pub const HANDLING_SUSPENSION_UPPER: usize = 22;

pub const HANDLING_SUSPENSION_LOWER: usize = 23;

pub const HANDLING_STEER_REAR_WHEELS: usize = 26;

pub const HANDLING_HANDBRAKE_REAR_WHEEL_STEER: usize = 27;

pub const HANDLING_MIN_SPRING: f32 = 0.01;

pub const HANDLING_MIN_SUSPENSION_FORCE: f32 = 0.01;

/// Whether `value` may be set as handling property `index`.
pub fn handling_value_ok(index: usize, value: f32) -> bool {
    let Some(&(lo, hi)) = HANDLING_RANGES.get(index) else {
        return false;
    };
    (lo..=hi).contains(&value) && (!handling_whole(index) || value.fract() == 0.0)
}

/// Whether handling property `index` takes whole numbers only.
pub fn handling_whole(index: usize) -> bool {
    matches!(
        index,
        HANDLING_ABS
            | HANDLING_GEARS
            | HANDLING_DRIVE_TYPE
            | HANDLING_STEER_REAR_WHEELS
            | HANDLING_HANDBRAKE_REAR_WHEEL_STEER
    )
}

/// Whether the suspension of handling `values` holds: with a suspension limit set (`set_limit`), the upper limit stays
/// at least `HANDLING_MIN_SPRING` above the lower one and the suspension force is at least
/// `HANDLING_MIN_SUSPENSION_FORCE`.
pub fn handling_suspension_ok(values: &[f32; HANDLING_PROPERTIES], set_limit: bool) -> bool {
    !set_limit
        || (values[HANDLING_SUSPENSION_UPPER] - values[HANDLING_SUSPENSION_LOWER] >= HANDLING_MIN_SPRING
            && values[HANDLING_SUSPENSION_FORCE] >= HANDLING_MIN_SUSPENSION_FORCE)
}

/// Whether `plate` is unset (all zero) or 8 characters of A-Z, 0-9 and space.
pub fn plate_is_valid(plate: &[u8; VEHICLE_PLATE_LEN]) -> bool {
    plate.iter().all(|&c| c == 0)
        || plate
            .iter()
            .all(|&c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b' ')
}

/// `VehicleControl.control`: what a driver asks to switch.
pub const VEHICLE_CONTROL_ENGINE: u8 = 0;

pub const VEHICLE_CONTROL_LIGHTS: u8 = 1;

pub const VEHICLE_CONTROL_LOCK: u8 = 2;

/// `VehicleSync` flags bit: the shown vehicle is a wreck.
const VEHICLE_SYNC_FLAG_WRECKED: u8 = 0x01;

const VEHICLE_SYNC_FLAG_DROWNED: u8 = 0x02;

/// `VehicleSync` flags bits of a train: it faces along its track (clockwise), it is off its rails.
const VEHICLE_SYNC_FLAG_TRAIN_CLOCKWISE: u8 = 0x04;

const VEHICLE_SYNC_FLAG_TRAIN_DERAILED: u8 = 0x08;

/// `VehicleSync` flags bit: the position is the vehicle's origin as play left it, not its spawn point.
const VEHICLE_SYNC_FLAG_MOVED: u8 = 0x10;

/// `VehicleSync` flags bit of a train: the game does not derail it.
const VEHICLE_SYNC_FLAG_TRAIN_NO_DERAIL: u8 = 0x20;

/// `VehicleExplode.cause` / `VehicleDeath.cause`: the vehicle blew up, or it sank and drowned.
pub const VEHICLE_DEATH_EXPLODED: u8 = 0;

pub const VEHICLE_DEATH_DROWNED: u8 = 1;

/// `VehicleOccupancy.kind`: `Enter` = player-initiated (receivers play the native entry where they can), `Warp` =
/// instant server put, `Exit` frees the seat, `Deny` goes only to the refused requester, `Jacked` frees a jacked driver's
/// seat (receivers leave it to the jacker's native entry to drag the driver out).
pub const OCCUPANCY_EXIT: u8 = 0;

pub const OCCUPANCY_ENTER: u8 = 1;

pub const OCCUPANCY_WARP: u8 = 2;

pub const OCCUPANCY_DENY: u8 = 3;

pub const OCCUPANCY_JACKED: u8 = 4;

const PKT_VEHICLE_SYNC: u8 = 0x36;

const PKT_VEHICLE_ENTER: u8 = 0x37;

const PKT_VEHICLE_EXIT: u8 = 0x38;

const PKT_VEHICLE_OCCUPANCY: u8 = 0x39;

const PKT_VEHICLE_FRAME: u8 = 0x3A;

const PKT_REMOTE_VEHICLE_FRAME: u8 = 0x3B;

const PKT_VEHICLE_SYNCER: u8 = 0x3C;

const PKT_VEHICLE_EXPLODE: u8 = 0x3D;

const PKT_VEHICLE_DEATH: u8 = 0x3E;

const PKT_VEHICLE_DAMAGE: u8 = 0x3F;

const PKT_REMOTE_VEHICLE_DAMAGE: u8 = 0x40;

const PKT_VEHICLE_HEALTH: u8 = 0x41;

const PKT_VEHICLE_PARAMS: u8 = 0x42;

const PKT_VEHICLE_CONTROL: u8 = 0x43;

const PKT_VEHICLE_SHOT: u8 = 0x47;

const PKT_REMOTE_VEHICLE_SHOT: u8 = 0x48;

const PKT_VEHICLE_TOW: u8 = 0x49;

const PKT_VEHICLE_TRAILER: u8 = 0x4A;

const PKT_TRAIN_STATE: u8 = 0x4B;

const PKT_VEHICLE_REMOTE: u8 = 0x4C;

const PKT_VEHICLE_REMOTE_EXIT: u8 = 0x4D;

const PKT_VEHICLE_REMOTE_ENTER: u8 = 0x4E;

const PKT_VEHICLE_WINCH: u8 = 0x4F;

const PKT_VEHICLE_LIFT: u8 = 0x50;

const PKT_VEHICLE_TUNING: u8 = 0x52;

const PKT_VEHICLE_HANDLING: u8 = 0x53;

const PKT_VEHICLE_TRANSFORM: u8 = 0x54;

const PKT_VEHICLE_COLORS: u8 = 0x55;

const PKT_VEHICLE_DIRT: u8 = 0xCE;

const PKT_VEHICLE_GHOST: u8 = 0xDA;
const PKT_VEHICLE_GRAVITY: u8 = 0xE1;

const PKT_VEHICLE_MOVING_PARTS: u8 = 0xD6;

/// A shot ray: start and end.
pub type Ray = ([f32; 3], [f32; 3]);

/// Rays one `VehicleShot` carries at most: the guns of a Rustler or a Predator fire a pair.
pub const MAX_VEHICLE_SHOT_RAYS: usize = 2;

/// Reads `count` (u8) and the ray slots of a vehicle shot. `None` for a count outside `1..=MAX_VEHICLE_SHOT_RAYS`, a
/// non-finite used ray or a non-zero unused slot.
fn read_rays(r: &mut Reader) -> Option<(u8, [Ray; MAX_VEHICLE_SHOT_RAYS])> {
    let count = r.u8()?;
    if count == 0 || usize::from(count) > MAX_VEHICLE_SHOT_RAYS {
        return None;
    }
    let mut rays = [([0.0; 3], [0.0; 3]); MAX_VEHICLE_SHOT_RAYS];
    for (i, ray) in rays.iter_mut().enumerate() {
        *ray = (r.vec3()?, r.vec3()?);
        let mut values = ray.0.iter().chain(ray.1.iter());
        let ok = if i < usize::from(count) {
            values.all(|v| v.is_finite())
        } else {
            values.all(|&v| v.to_bits() == 0)
        };
        if !ok {
            return None;
        }
    }
    Some((count, rays))
}

/// Appends `count` and the ray slots of a vehicle shot.
fn write_rays(b: &mut Writer, count: u8, rays: &[Ray; MAX_VEHICLE_SHOT_RAYS]) {
    b.u8(count);
    for (start, end) in rays {
        b.vec3(start);
        b.vec3(end);
    }
}

/// Appends a turret's yaw and pitch as `VehicleState` carries them.
fn write_turret(b: &mut Writer, [yaw, pitch]: [f32; 2]) {
    b.fixed_i16(yaw, WIDE_SCALE);
    b.fixed_i16(pitch, WIDE_SCALE);
}

/// Reads a turret's yaw and pitch, `None` outside the bounds of `vehicle_state_ok`.
fn read_turret(r: &mut Reader) -> Option<[f32; 2]> {
    let (yaw, pitch) = (r.fixed_i16(WIDE_SCALE)?, r.fixed_i16(WIDE_SCALE)?);
    (yaw.abs() <= VEHICLE_MAX_TURRET_YAW && pitch.abs() <= fixed::step_bound(VEHICLE_MAX_TURRET_PITCH, WIDE_SCALE))
        .then_some([yaw, pitch])
}

/// High-frequency vehicle state from its controller: position, rotation quaternion `[x, y, z, w]`, move/turn speed
/// (units per physics step), driving outputs (steer -1..1, wheel angle rad, gas -1..1 (negative = reverse), brake 0..1,
/// `flags`), health and life `epoch`, door open ratios 0..=255, bike leans, bicycle pedal effort (> 5 = sprint) and hop
/// charge (0..=25), aircraft controls (-1..1), rotor speed, the moving `part` (the Hydra nozzle, 0 forward ..= 5000
/// down; the tow truck's and farm tractor's boom, 0 ..= 20000 lowered; the Dumper's bed, Packer's ramp, Dozer's blade,
/// Forklift's fork and Andromada's cargo door, 0 at rest ..= 2500 fully moved), the landing `gear` (`VEHICLE_GEAR_UP`,
/// `VEHICLE_GEAR_POSITION`), the turret of a Rhino, Firetruck or SWAT van (yaw and pitch, radians, relative to the
/// vehicle), a train's place on its track
/// (`rail` distance in meters, `rail_speed` along the track in units per step, `track` 0..=3), the `rope` of a
/// helicopter's winch (the game's rope length, 0.01 ..= 0.84 deployed), the `nitro` level (1 ready, -1..0 burning, 0..1
/// refilling) and the `hydraulics` (0 off, 20..=59 on, 60 posed, 500..=504 raised) with the pose axes (-128..=128
/// left-right and up-down, 0 while the pose control is off). Fields of other classes are 0 (the nitro level 1) and do
/// not travel. Only `VehicleFrame` carries the controller's echoes: `health_rev`, `siren_rev`, `pose_rev`, `gear_rev`,
/// `turret_rev` and `part_rev`, the last gamemode health set, siren switch, transform, landing gear, turret and moving
/// part command its copy took, and the `wheels` on the ground (`VEHICLE_WHEELS_MASK`, `VEHICLE_WHEELS_KNOWN`); a decoded
/// `RemoteVehicleFrame` has them 0. Relayed with the server's health, nitro and
/// hydraulics. The wire is fixed point (`fixed`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VehicleState {
    pub pos: [f32; 3],
    pub rot: [f32; 4],
    pub move_speed: [f32; 3],
    pub turn_speed: [f32; 3],
    pub raw_steer: f32,
    pub steer: f32,
    pub gas: f32,
    pub brake: f32,
    pub flags: u8,
    pub health: f32,
    pub epoch: u8,
    pub doors: [u8; 6],
    pub lean: f32,
    pub lean_angle: f32,
    pub pedal: f32,
    pub hop: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub throttle: f32,
    pub rotor: f32,
    pub part: u16,
    pub gear: u8,
    pub health_rev: u16,
    pub turret_yaw: f32,
    pub turret_pitch: f32,
    pub rail: f32,
    pub rail_speed: f32,
    pub track: u8,
    pub rope: f32,
    pub siren_rev: u16,
    pub nitro: f32,
    pub hydraulics: u16,
    pub hydraulic_axes: [i16; 2],
    pub pose_rev: u16,
    pub gear_rev: u16,
    pub turret_rev: u16,
    pub part_rev: u16,
    pub wheels: u8,
}

/// `VehicleState` blocks: bit i of the mask says block i follows the core, in this order. A block travels only while a
/// field of it is not at its default (0; the nitro level 1).
const BLOCK_DOORS: u16 = 1 << 0;
const BLOCK_BIKE: u16 = 1 << 1;
const BLOCK_PEDAL: u16 = 1 << 2;
const BLOCK_FLIGHT: u16 = 1 << 3;
const BLOCK_PART: u16 = 1 << 4;
const BLOCK_TURRET: u16 = 1 << 5;
const BLOCK_TRAIN: u16 = 1 << 6;
const BLOCK_ROPE: u16 = 1 << 7;
const BLOCK_NITRO: u16 = 1 << 8;
const BLOCK_HYDRAULICS: u16 = 1 << 9;
const BLOCKS: u16 = 0x03FF;

/// The nitro level of a vehicle without the nitro block: ready, or no nitro.
const NITRO_READY: f32 = 1.0;

impl VehicleState {
    /// Wire size of the core, the part every frame carries.
    pub const CORE_SIZE: usize = 9 + 8 + 6 + 6 + 1 + 2 + 1 + 1 + 1 + 4 + 1 + 2;
    /// Wire size of the controller's echoes, which only `VehicleFrame` carries.
    pub const ECHO_SIZE: usize = 2 + 2 + 2 + 2 + 2 + 2 + 1;

    /// The blocks that travel with this state.
    fn blocks(&self) -> u16 {
        let any = |values: &[f32]| values.iter().any(|&v| v != 0.0);
        [
            (self.doors != [0; 6], BLOCK_DOORS),
            (any(&[self.lean, self.lean_angle]), BLOCK_BIKE),
            (any(&[self.pedal, self.hop]), BLOCK_PEDAL),
            (
                any(&[self.yaw, self.pitch, self.roll, self.throttle, self.rotor]) || self.gear != 0,
                BLOCK_FLIGHT,
            ),
            (self.part != 0, BLOCK_PART),
            (any(&[self.turret_yaw, self.turret_pitch]), BLOCK_TURRET),
            (any(&[self.rail, self.rail_speed]) || self.track != 0, BLOCK_TRAIN),
            (self.rope != 0.0, BLOCK_ROPE),
            (self.nitro != NITRO_READY, BLOCK_NITRO),
            (self.hydraulics != 0 || self.hydraulic_axes != [0; 2], BLOCK_HYDRAULICS),
        ]
        .into_iter()
        .fold(0, |acc, (set, bit)| if set { acc | bit } else { acc })
    }

    /// Appends the core and the blocks (field order = wire order), the part both directions carry.
    pub(super) fn encode_into(&self, b: &mut Writer) {
        b.position(&self.pos);
        for v in self.rot {
            b.fixed_i16(v, UNIT_SCALE);
        }
        for v in self.move_speed {
            b.fixed_i16(v, VELOCITY_SCALE);
        }
        for v in self.turn_speed {
            b.fixed_i16(v, RADIAN_SCALE);
        }
        b.fixed_i8(self.raw_steer, INPUT_SCALE);
        b.fixed_i16(self.steer, RADIAN_SCALE);
        b.fixed_i8(self.gas, INPUT_SCALE);
        b.fixed_u8(self.brake, BRAKE_SCALE);
        b.u8(self.flags);
        b.put(self.health);
        b.u8(self.epoch);
        let blocks = self.blocks();
        b.put(blocks);
        if blocks & BLOCK_DOORS != 0 {
            b.bytes(&self.doors);
        }
        if blocks & BLOCK_BIKE != 0 {
            b.fixed_i16(self.lean, UNIT_SCALE);
            b.fixed_i16(self.lean_angle, RADIAN_SCALE);
        }
        if blocks & BLOCK_PEDAL != 0 {
            b.fixed_u16(self.pedal, PEDAL_SCALE);
            b.fixed_u16(self.hop, PEDAL_SCALE);
        }
        if blocks & BLOCK_FLIGHT != 0 {
            for v in [self.yaw, self.pitch, self.roll, self.throttle] {
                b.fixed_i16(v, RADIAN_SCALE);
            }
            b.fixed_u16(self.rotor, ROTOR_SCALE);
            b.u8(self.gear);
        }
        if blocks & BLOCK_PART != 0 {
            b.put(self.part);
        }
        if blocks & BLOCK_TURRET != 0 {
            b.fixed_i16(self.turret_yaw, WIDE_SCALE);
            b.fixed_i16(self.turret_pitch, WIDE_SCALE);
        }
        if blocks & BLOCK_TRAIN != 0 {
            b.put(self.rail);
            b.fixed_i16(self.rail_speed, VELOCITY_SCALE);
            b.u8(self.track);
        }
        if blocks & BLOCK_ROPE != 0 {
            b.fixed_u16(self.rope, ROPE_SCALE);
        }
        if blocks & BLOCK_NITRO != 0 {
            b.put(fixed::nitro_steps(self.nitro));
        }
        if blocks & BLOCK_HYDRAULICS != 0 {
            b.put(self.hydraulics);
            for a in self.hydraulic_axes {
                b.put(a);
            }
        }
    }

    /// Appends the controller's echoes: the revisions its copy took and the wheels on the ground.
    pub(super) fn encode_echo(&self, b: &mut Writer) {
        b.put(self.health_rev);
        b.put(self.siren_rev);
        b.put(self.pose_rev);
        b.put(self.gear_rev);
        b.put(self.turret_rev);
        b.put(self.part_rev);
        b.u8(self.wheels);
    }

    /// Reads the core and the blocks; the echoes are 0. `None` for a non-finite `health` or `rail` or a mask bit outside
    /// `BLOCKS`.
    pub(super) fn read(r: &mut Reader) -> Option<VehicleState> {
        let pos = r.position()?;
        let rot = [
            r.fixed_i16(UNIT_SCALE)?,
            r.fixed_i16(UNIT_SCALE)?,
            r.fixed_i16(UNIT_SCALE)?,
            r.fixed_i16(UNIT_SCALE)?,
        ];
        let move_speed = [
            r.fixed_i16(VELOCITY_SCALE)?,
            r.fixed_i16(VELOCITY_SCALE)?,
            r.fixed_i16(VELOCITY_SCALE)?,
        ];
        let turn_speed = [
            r.fixed_i16(RADIAN_SCALE)?,
            r.fixed_i16(RADIAN_SCALE)?,
            r.fixed_i16(RADIAN_SCALE)?,
        ];
        let mut s = VehicleState {
            pos,
            rot,
            move_speed,
            turn_speed,
            raw_steer: r.fixed_i8(INPUT_SCALE)?,
            steer: r.fixed_i16(RADIAN_SCALE)?,
            gas: r.fixed_i8(INPUT_SCALE)?,
            brake: r.fixed_u8(BRAKE_SCALE)?,
            flags: r.u8()?,
            health: r.f32().filter(|v| v.is_finite())?,
            epoch: r.u8()?,
            doors: [0; 6],
            lean: 0.0,
            lean_angle: 0.0,
            pedal: 0.0,
            hop: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            throttle: 0.0,
            rotor: 0.0,
            part: 0,
            gear: 0,
            health_rev: 0,
            turret_yaw: 0.0,
            turret_pitch: 0.0,
            rail: 0.0,
            rail_speed: 0.0,
            track: 0,
            rope: 0.0,
            siren_rev: 0,
            nitro: NITRO_READY,
            hydraulics: 0,
            hydraulic_axes: [0; 2],
            pose_rev: 0,
            gear_rev: 0,
            turret_rev: 0,
            part_rev: 0,
            wheels: 0,
        };
        let blocks = r.u16()?;
        if blocks & !BLOCKS != 0 {
            return None;
        }
        if blocks & BLOCK_DOORS != 0 {
            s.doors = r.array()?;
        }
        if blocks & BLOCK_BIKE != 0 {
            s.lean = r.fixed_i16(UNIT_SCALE)?;
            s.lean_angle = r.fixed_i16(RADIAN_SCALE)?;
        }
        if blocks & BLOCK_PEDAL != 0 {
            s.pedal = r.fixed_u16(PEDAL_SCALE)?;
            s.hop = r.fixed_u16(PEDAL_SCALE)?;
        }
        if blocks & BLOCK_FLIGHT != 0 {
            s.yaw = r.fixed_i16(RADIAN_SCALE)?;
            s.pitch = r.fixed_i16(RADIAN_SCALE)?;
            s.roll = r.fixed_i16(RADIAN_SCALE)?;
            s.throttle = r.fixed_i16(RADIAN_SCALE)?;
            s.rotor = r.fixed_u16(ROTOR_SCALE)?;
            s.gear = r.u8()?;
        }
        if blocks & BLOCK_PART != 0 {
            s.part = r.u16()?;
        }
        if blocks & BLOCK_TURRET != 0 {
            s.turret_yaw = r.fixed_i16(WIDE_SCALE)?;
            s.turret_pitch = r.fixed_i16(WIDE_SCALE)?;
        }
        if blocks & BLOCK_TRAIN != 0 {
            s.rail = r.f32().filter(|v| v.is_finite())?;
            s.rail_speed = r.fixed_i16(VELOCITY_SCALE)?;
            s.track = r.u8()?;
        }
        if blocks & BLOCK_ROPE != 0 {
            s.rope = r.fixed_u16(ROPE_SCALE)?;
        }
        if blocks & BLOCK_NITRO != 0 {
            s.nitro = r.fixed_i16(UNIT_SCALE)?;
        }
        if blocks & BLOCK_HYDRAULICS != 0 {
            s.hydraulics = r.u16()?;
            s.hydraulic_axes = [r.u16()? as i16, r.u16()? as i16];
        }
        Some(s)
    }

    /// Reads the controller's echoes into the state.
    pub(super) fn read_echo(mut self, r: &mut Reader) -> Option<VehicleState> {
        self.health_rev = r.u16()?;
        self.siren_rev = r.u16()?;
        self.pose_rev = r.u16()?;
        self.gear_rev = r.u16()?;
        self.turret_rev = r.u16()?;
        self.part_rev = r.u16()?;
        self.wheels = r.u8()?;
        Some(self)
    }
}

/// Visible vehicle damage as the controlling player reports it: panels (4 bits each, 0..=3), doors (0..=4), light
/// bits, wheels (0..=2). Relayed verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VehicleDamageStatus {
    pub panels: u32,
    pub doors: [u8; 6],
    pub lights: u32,
    pub wheels: [u8; 4],
}

impl VehicleDamageStatus {
    /// Wire size in bytes.
    pub const SIZE: usize = 4 + 6 + 4 + 4;

    pub(super) fn encode_into(&self, b: &mut Writer) {
        b.put(self.panels);
        b.bytes(&self.doors);
        b.put(self.lights);
        b.bytes(&self.wheels);
    }

    pub(super) fn read(r: &mut Reader) -> Option<VehicleDamageStatus> {
        Some(VehicleDamageStatus {
            panels: r.u32()?,
            doors: r.array()?,
            lights: r.u32()?,
            wheels: r.array()?,
        })
    }
}

impl Inbound {
    pub(super) fn decode_vehicles(id: u8, payload: &[u8]) -> Option<Inbound> {
        match id {
            PKT_VEHICLE_SHOT => {
                let mut r = Reader::new(payload);
                let order = r.u32()?;
                let vehicle_id = r.u32()?;
                let (count, rays) = read_rays(&mut r)?;
                let props_rev = r.u16()?;
                let packet = Inbound::VehicleShot {
                    order,
                    vehicle_id,
                    count,
                    rays,
                    props_rev,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_ENTER => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let seat = r.u8()?;
                let packet = Inbound::VehicleEnter {
                    event_id,
                    vehicle_id,
                    seat,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_FRAME => {
                let mut r = Reader::new(payload);
                let seq = r.u32()?;
                let vehicle_id = r.u32()?;
                let state = VehicleState::read(&mut r)?.read_echo(&mut r)?;
                let packet = Inbound::VehicleFrame { seq, vehicle_id, state };
                r.finish(packet)
            }
            PKT_VEHICLE_EXIT => {
                let mut r = Reader::new(payload);
                let packet = Inbound::VehicleExit {
                    event_id: r.u32()?,
                    vehicle_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_EXPLODE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let epoch = r.u8()?;
                let cause = r.u8()?;
                let attacker = r.player_ref()?;
                let packet = Inbound::VehicleExplode {
                    event_id,
                    vehicle_id,
                    epoch,
                    cause,
                    attacker,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_DAMAGE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let epoch = r.u8()?;
                let status = VehicleDamageStatus::read(&mut r)?;
                let damage_rev = r.u16()?;
                let packet = Inbound::VehicleDamage {
                    event_id,
                    vehicle_id,
                    epoch,
                    status,
                    damage_rev,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_CONTROL => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let control = r.u8()?;
                let value = r.bool()?;
                let packet = Inbound::VehicleControl {
                    event_id,
                    vehicle_id,
                    control,
                    value,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_TOW => {
                let mut r = Reader::new(payload);
                let packet = Inbound::VehicleTow {
                    event_id: r.u32()?,
                    trailer: r.vehicle_ref()??, // a trailer is always named
                    tractor: r.vehicle_ref()?,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_WINCH => {
                let mut r = Reader::new(payload);
                let packet = Inbound::VehicleWinch {
                    event_id: r.u32()?,
                    vehicle: r.vehicle_ref()??, // the carried vehicle is always named
                    heli: r.vehicle_ref()?,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_REMOTE_EXIT => {
                let mut r = Reader::new(payload);
                let packet = Inbound::VehicleRemoteExit {
                    event_id: r.u32()?,
                    vehicle_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_REMOTE_ENTER => {
                let mut r = Reader::new(payload);
                let packet = Inbound::VehicleRemoteEnter {
                    event_id: r.u32()?,
                    vehicle_id: r.u32()?,
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
    pub(super) fn encode_vehicles(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Inbound::VehicleShot {
                order,
                vehicle_id,
                count,
                rays,
                props_rev,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_SHOT);
                b.put(order);
                b.put(vehicle_id);
                write_rays(&mut b, count, &rays);
                b.put(props_rev);
                b.finish()
            }
            Inbound::VehicleEnter {
                event_id,
                vehicle_id,
                seat,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_ENTER);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(seat);
                b.finish()
            }
            Inbound::VehicleExit { event_id, vehicle_id } => {
                let mut b = Writer::new(PKT_VEHICLE_EXIT);
                b.put(event_id);
                b.put(vehicle_id);
                b.finish()
            }
            Inbound::VehicleFrame { seq, vehicle_id, state } => {
                let mut b = Writer::new(PKT_VEHICLE_FRAME);
                b.put(seq);
                b.put(vehicle_id);
                state.encode_into(&mut b);
                state.encode_echo(&mut b);
                b.finish()
            }
            Inbound::VehicleExplode {
                event_id,
                vehicle_id,
                epoch,
                cause,
                attacker,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_EXPLODE);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(epoch);
                b.u8(cause);
                put_player_ref(&mut b, attacker);
                b.finish()
            }
            Inbound::VehicleDamage {
                event_id,
                vehicle_id,
                epoch,
                status,
                damage_rev,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_DAMAGE);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(epoch);
                status.encode_into(&mut b);
                b.put(damage_rev);
                b.finish()
            }
            Inbound::VehicleControl {
                event_id,
                vehicle_id,
                control,
                value,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_CONTROL);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(control);
                b.u8(u8::from(value));
                b.finish()
            }
            Inbound::VehicleTow {
                event_id,
                trailer,
                tractor,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_TOW);
                b.put(event_id);
                put_vehicle_ref(&mut b, Some(trailer));
                put_vehicle_ref(&mut b, tractor);
                b.finish()
            }
            Inbound::VehicleWinch {
                event_id,
                vehicle,
                heli,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_WINCH);
                b.put(event_id);
                put_vehicle_ref(&mut b, Some(vehicle));
                put_vehicle_ref(&mut b, heli);
                b.finish()
            }
            Inbound::VehicleRemoteExit { event_id, vehicle_id } => {
                let mut b = Writer::new(PKT_VEHICLE_REMOTE_EXIT);
                b.put(event_id);
                b.put(vehicle_id);
                b.finish()
            }
            Inbound::VehicleRemoteEnter { event_id, vehicle_id } => {
                let mut b = Writer::new(PKT_VEHICLE_REMOTE_ENTER);
                b.put(event_id);
                b.put(vehicle_id);
                b.finish()
            }
            _ => return None,
        })
    }
}

impl Outbound {
    pub(super) fn encode_vehicles(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Outbound::RemoteVehicleShot {
                id,
                player_token,
                order,
                vehicle_id,
                count,
                rays,
                props_rev,
                relation,
                rewind,
            } => {
                let mut b = Writer::new(PKT_REMOTE_VEHICLE_SHOT);
                b.put(id);
                b.put(player_token);
                b.put(order);
                b.put(vehicle_id);
                write_rays(&mut b, count, &rays);
                b.put(props_rev);
                wr_relation(&mut b, &relation);
                wr_shot_rewind(&mut b, rewind.as_ref());
                b.finish()
            }
            Outbound::VehicleSync {
                event_id,
                vehicle_id,
                active,
                model,
                pos,
                moved,
                heading,
                colors,
                health,
                wrecked,
                drowned,
                epoch,
                damage,
                params,
                doors,
                relay_seq,
                health_rev,
                damage_rev,
                tractor,
                lifter,
                train_clockwise,
                train_derailed,
                train_derailable,
                part,
                gear,
                turret,
                siren_rev,
                pose_rev,
                gear_rev,
                turret_rev,
                part_rev,
                variant,
                dirt,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_SYNC);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(active as u8);
                b.put(model);
                b.vec3(&pos);
                b.put(heading);
                b.bytes(&colors);
                b.put(health);
                b.u8(if wrecked { VEHICLE_SYNC_FLAG_WRECKED } else { 0 }
                    | if drowned { VEHICLE_SYNC_FLAG_DROWNED } else { 0 }
                    | if train_clockwise {
                        VEHICLE_SYNC_FLAG_TRAIN_CLOCKWISE
                    } else {
                        0
                    }
                    | if train_derailed {
                        VEHICLE_SYNC_FLAG_TRAIN_DERAILED
                    } else {
                        0
                    }
                    | if moved { VEHICLE_SYNC_FLAG_MOVED } else { 0 }
                    | if train_derailable {
                        0
                    } else {
                        VEHICLE_SYNC_FLAG_TRAIN_NO_DERAIL
                    });
                b.u8(epoch);
                damage.encode_into(&mut b);
                b.put(params);
                b.u8(doors);
                b.put(relay_seq);
                b.put(health_rev);
                b.put(damage_rev);
                b.put(tractor.unwrap_or(NO_VEHICLE));
                b.put(lifter.unwrap_or(NO_VEHICLE));
                b.put(part);
                b.u8(gear);
                write_turret(&mut b, turret);
                b.put(siren_rev);
                b.put(pose_rev);
                b.put(gear_rev);
                b.put(turret_rev);
                b.put(part_rev);
                for extra in variant {
                    b.u8(extra.unwrap_or(VEHICLE_NO_EXTRA));
                }
                b.u8(dirt);
                b.finish()
            }
            Outbound::VehicleOccupancy {
                event_id,
                vehicle_id,
                player_id,
                player_token,
                seat,
                kind,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_OCCUPANCY);
                b.put(event_id);
                b.put(vehicle_id);
                b.put(player_id);
                b.put(player_token);
                b.u8(seat);
                b.u8(kind);
                b.finish()
            }
            Outbound::RemoteVehicleFrame {
                source_id,
                source_token,
                seq,
                vehicle_id,
                state,
            } => {
                let mut b = Writer::new(PKT_REMOTE_VEHICLE_FRAME);
                b.put(source_id);
                b.put(source_token);
                b.put(seq);
                b.put(vehicle_id);
                state.encode_into(&mut b);
                b.finish()
            }
            Outbound::VehicleSyncer {
                event_id,
                vehicle_id,
                active,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_SYNCER);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(u8::from(active));
                b.finish()
            }
            Outbound::VehicleDeath {
                event_id,
                vehicle_id,
                epoch,
                cause,
                killer,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_DEATH);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(epoch);
                b.u8(cause);
                put_player_ref(&mut b, killer);
                b.finish()
            }
            Outbound::RemoteVehicleDamage {
                event_id,
                vehicle_id,
                epoch,
                status,
                damage_rev,
            } => {
                let mut b = Writer::new(PKT_REMOTE_VEHICLE_DAMAGE);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(epoch);
                status.encode_into(&mut b);
                b.put(damage_rev);
                b.finish()
            }
            Outbound::VehicleHealth {
                event_id,
                vehicle_id,
                epoch,
                health,
                health_rev,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_HEALTH);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(epoch);
                b.put(health);
                b.put(health_rev);
                b.finish()
            }
            Outbound::VehicleTrailer {
                event_id,
                trailer_id,
                tractor,
                place,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_TRAILER);
                b.put(event_id);
                b.put(trailer_id);
                b.put(tractor.unwrap_or(NO_VEHICLE));
                b.u8(u8::from(place));
                b.finish()
            }
            Outbound::VehicleLift {
                event_id,
                vehicle_id,
                heli,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_LIFT);
                b.put(event_id);
                b.put(vehicle_id);
                b.put(heli.unwrap_or(NO_VEHICLE));
                b.finish()
            }
            Outbound::TrainState {
                event_id,
                vehicle_id,
                clockwise,
                derailed,
                derailable,
                speed,
            } => {
                let mut b = Writer::new(PKT_TRAIN_STATE);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(if clockwise { TRAIN_STATE_CLOCKWISE } else { 0 }
                    | if derailed { TRAIN_STATE_DERAILED } else { 0 }
                    | if speed.is_some() { TRAIN_STATE_SPEED } else { 0 }
                    | if derailable { 0 } else { TRAIN_STATE_NO_DERAIL });
                b.put(speed.unwrap_or(0.0));
                b.finish()
            }
            Outbound::VehicleRemote {
                event_id,
                vehicle_id,
                detonation,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_REMOTE);
                b.put(event_id);
                b.put(vehicle_id.unwrap_or(NO_VEHICLE));
                b.u8(u8::from(detonation));
                b.finish()
            }
            Outbound::VehicleParams {
                event_id,
                vehicle_id,
                params,
                doors,
                doors_set,
                siren_rev,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_PARAMS);
                b.put(event_id);
                b.put(vehicle_id);
                b.put(params);
                b.u8(doors);
                b.u8(doors_set);
                b.put(siren_rev);
                b.finish()
            }
            Outbound::VehicleMovingParts {
                event_id,
                vehicle_id,
                relay_seq,
                gear,
                turret,
                part,
                gear_rev,
                turret_rev,
                part_rev,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_MOVING_PARTS);
                b.put(event_id);
                b.put(vehicle_id);
                b.put(relay_seq);
                b.u8(gear);
                write_turret(&mut b, turret);
                b.put(part);
                b.put(gear_rev);
                b.put(turret_rev);
                b.put(part_rev);
                b.finish()
            }
            Outbound::VehicleTuning {
                event_id,
                vehicle_id,
                components,
                paintjob,
                plate,
                flags,
                nitro,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_TUNING);
                b.put(event_id);
                b.put(vehicle_id);
                for c in components {
                    b.put(c);
                }
                b.u8(paintjob);
                b.bytes(&plate);
                b.u8(flags);
                b.u8(nitro);
                b.finish()
            }
            Outbound::VehicleHandling {
                event_id,
                vehicle_id,
                mask,
                values,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_HANDLING);
                b.put(event_id);
                b.put(vehicle_id);
                b.put(mask);
                for v in values {
                    b.put(v);
                }
                b.finish()
            }
            Outbound::VehicleTransform {
                event_id,
                vehicle_id,
                epoch,
                relay_seq,
                pose_rev,
                flags,
                pos,
                rot,
                move_speed,
                turn_speed,
                rail,
                track,
                interior,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_TRANSFORM);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(epoch);
                b.put(relay_seq);
                b.put(pose_rev);
                b.u8(flags);
                b.vec3(&pos);
                for v in rot {
                    b.put(v);
                }
                b.vec3(&move_speed);
                b.vec3(&turn_speed);
                b.put(rail);
                b.u8(track);
                b.put(interior);
                b.finish()
            }
            Outbound::VehicleColors {
                event_id,
                vehicle_id,
                colors,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_COLORS);
                b.put(event_id);
                b.put(vehicle_id);
                b.bytes(&colors);
                b.finish()
            }
            Outbound::VehicleDirt {
                event_id,
                vehicle_id,
                dirt,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_DIRT);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(dirt);
                b.finish()
            }
            Outbound::VehicleGravity {
                event_id,
                vehicle_id,
                gravity,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_GRAVITY);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(gravity.is_some() as u8);
                for axis in gravity.unwrap_or_default() {
                    b.put(axis);
                }
                b.finish()
            }
            Outbound::VehicleGhost {
                event_id,
                vehicle_id,
                ghost,
            } => {
                let mut b = Writer::new(PKT_VEHICLE_GHOST);
                b.put(event_id);
                b.put(vehicle_id);
                b.u8(ghost.is_some() as u8);
                b.put(ghost.unwrap_or(GHOST_NONE));
                b.finish()
            }
            _ => return None,
        })
    }
    pub(super) fn decode_vehicles(id: u8, payload: &[u8]) -> Option<Outbound> {
        match id {
            PKT_REMOTE_VEHICLE_SHOT => {
                let mut r = Reader::new(payload);
                let (id, player_token, order, vehicle_id) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
                let (count, rays) = read_rays(&mut r)?;
                let packet = Outbound::RemoteVehicleShot {
                    id,
                    player_token,
                    order,
                    vehicle_id,
                    count,
                    rays,
                    props_rev: r.u16()?,
                    relation: r.relation()?,
                    rewind: r.shot_rewind()?,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_SYNC => {
                let mut r = Reader::new(payload);
                let (event_id, vehicle_id, active, model) = (r.u32()?, r.u32()?, r.bool()?, r.u16()?);
                let pos = r.vec3()?;
                let heading = r.f32()?;
                let colors = [r.u8()?, r.u8()?];
                let health = r.f32()?;
                if !pos.iter().all(|v| v.is_finite()) || !heading.is_finite() || !health.is_finite() {
                    return None; // reject NaN/Inf vehicle position, heading or health
                }
                let flags = r.u8()?;
                let packet = Outbound::VehicleSync {
                    event_id,
                    vehicle_id,
                    active,
                    model,
                    pos,
                    moved: flags & VEHICLE_SYNC_FLAG_MOVED != 0,
                    heading,
                    colors,
                    health,
                    wrecked: flags & VEHICLE_SYNC_FLAG_WRECKED != 0,
                    drowned: flags & VEHICLE_SYNC_FLAG_DROWNED != 0,
                    epoch: r.u8()?,
                    damage: VehicleDamageStatus::read(&mut r)?,
                    params: r.u16()?,
                    doors: r.u8()?,
                    relay_seq: r.u32()?,
                    health_rev: r.u16()?,
                    damage_rev: r.u16()?,
                    tractor: r.vehicle_id()?,
                    lifter: r.vehicle_id()?,
                    train_clockwise: flags & VEHICLE_SYNC_FLAG_TRAIN_CLOCKWISE != 0,
                    train_derailed: flags & VEHICLE_SYNC_FLAG_TRAIN_DERAILED != 0,
                    train_derailable: flags & VEHICLE_SYNC_FLAG_TRAIN_NO_DERAIL == 0,
                    part: r.u16().filter(|&p| p <= VEHICLE_MAX_PART)?,
                    gear: r.u8()?,
                    turret: read_turret(&mut r)?,
                    siren_rev: r.u16()?,
                    pose_rev: r.u16()?,
                    gear_rev: r.u16()?,
                    turret_rev: r.u16()?,
                    part_rev: r.u16()?,
                    variant: [r.extra()?, r.extra()?],
                    dirt: r.u8().filter(|&d| d <= MAX_VEHICLE_DIRT)?,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_OCCUPANCY => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let player_id = r.u32()?;
                let player_token = r.u32()?;
                let seat = r.u8()?;
                let kind = r.u8()?;
                if kind > OCCUPANCY_JACKED {
                    return None; // unknown occupancy kind
                }
                let packet = Outbound::VehicleOccupancy {
                    event_id,
                    vehicle_id,
                    player_id,
                    player_token,
                    seat,
                    kind,
                };
                r.finish(packet)
            }
            PKT_REMOTE_VEHICLE_FRAME => {
                let mut r = Reader::new(payload);
                let source_id = r.u32()?;
                let source_token = r.u32()?;
                let seq = r.u32()?;
                let vehicle_id = r.u32()?;
                let state = VehicleState::read(&mut r)?;
                let packet = Outbound::RemoteVehicleFrame {
                    source_id,
                    source_token,
                    seq,
                    vehicle_id,
                    state,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_SYNCER => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let active = r.bool()?;
                let packet = Outbound::VehicleSyncer {
                    event_id,
                    vehicle_id,
                    active,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_DEATH => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let epoch = r.u8()?;
                let cause = r.u8()?;
                let killer = r.player_ref()?;
                let packet = Outbound::VehicleDeath {
                    event_id,
                    vehicle_id,
                    epoch,
                    cause,
                    killer,
                };
                r.finish(packet)
            }
            PKT_REMOTE_VEHICLE_DAMAGE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let epoch = r.u8()?;
                let status = VehicleDamageStatus::read(&mut r)?;
                let damage_rev = r.u16()?;
                let packet = Outbound::RemoteVehicleDamage {
                    event_id,
                    vehicle_id,
                    epoch,
                    status,
                    damage_rev,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_HEALTH => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let epoch = r.u8()?;
                let health = r.f32()?;
                let health_rev = r.u16()?;
                let packet = Outbound::VehicleHealth {
                    event_id,
                    vehicle_id,
                    epoch,
                    health,
                    health_rev,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_TRAILER => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let trailer_id = r.u32()?;
                let tractor = r.vehicle_id()?;
                let place = match r.u8()? {
                    0 => false,
                    1 if tractor.is_some() => true,
                    _ => return None, // only a hitch is placed
                };
                let packet = Outbound::VehicleTrailer {
                    event_id,
                    trailer_id,
                    tractor,
                    place,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_LIFT => {
                let mut r = Reader::new(payload);
                let packet = Outbound::VehicleLift {
                    event_id: r.u32()?,
                    vehicle_id: r.u32()?,
                    heli: r.vehicle_id()?,
                };
                r.finish(packet)
            }
            PKT_TRAIN_STATE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let flags = r.u8()?;
                let speed = r.f32()?;
                let known = TRAIN_STATE_CLOCKWISE | TRAIN_STATE_DERAILED | TRAIN_STATE_SPEED | TRAIN_STATE_NO_DERAIL;
                if flags & !known != 0 || !speed.is_finite() || (flags & TRAIN_STATE_SPEED == 0 && speed != 0.0) {
                    return None; // unknown bits, NaN/Inf, or a speed that is not set
                }
                let packet = Outbound::TrainState {
                    event_id,
                    vehicle_id,
                    clockwise: flags & TRAIN_STATE_CLOCKWISE != 0,
                    derailed: flags & TRAIN_STATE_DERAILED != 0,
                    derailable: flags & TRAIN_STATE_NO_DERAIL == 0,
                    speed: (flags & TRAIN_STATE_SPEED != 0).then_some(speed),
                };
                r.finish(packet)
            }
            PKT_VEHICLE_REMOTE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.vehicle_id()?;
                let detonation = match r.u8()? {
                    0 => false,
                    1 if vehicle_id.is_some() => true,
                    _ => return None, // a release carries no detonation
                };
                let packet = Outbound::VehicleRemote {
                    event_id,
                    vehicle_id,
                    detonation,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_PARAMS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let params = r.u16()?;
                let doors = r.u8()?;
                let doors_set = r.u8()?;
                let siren_rev = r.u16()?;
                let packet = Outbound::VehicleParams {
                    event_id,
                    vehicle_id,
                    params,
                    doors,
                    doors_set,
                    siren_rev,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_MOVING_PARTS => {
                let mut r = Reader::new(payload);
                let packet = Outbound::VehicleMovingParts {
                    event_id: r.u32()?,
                    vehicle_id: r.u32()?,
                    relay_seq: r.u32()?,
                    gear: r.u8()?,
                    turret: read_turret(&mut r)?,
                    part: r.u16().filter(|&p| p <= VEHICLE_MAX_PART)?,
                    gear_rev: r.u16()?,
                    turret_rev: r.u16()?,
                    part_rev: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_TUNING => {
                let mut r = Reader::new(payload);
                let (event_id, vehicle_id) = (r.u32()?, r.u32()?);
                let mut components = [0u16; VEHICLE_COMPONENT_SLOTS];
                for c in &mut components {
                    *c = r.u16()?;
                    if *c != 0 && !(MIN_VEHICLE_COMPONENT..=MAX_VEHICLE_COMPONENT).contains(c) {
                        return None;
                    }
                }
                let paintjob = r.u8()?;
                let plate: [u8; VEHICLE_PLATE_LEN] = r.array()?;
                let (flags, nitro) = (r.u8()?, r.u8()?);
                if (paintjob != TUNING_UNSET && paintjob >= MAX_VEHICLE_PAINTJOBS)
                    || !plate_is_valid(&plate)
                    || flags & !(VEHICLE_TUNING_TAXI_LIGHT | VEHICLE_TUNING_NITRO_HOLD) != 0
                    || nitro > MAX_VEHICLE_NITRO
                {
                    return None;
                }
                r.finish(Outbound::VehicleTuning {
                    event_id,
                    vehicle_id,
                    components,
                    paintjob,
                    plate,
                    flags,
                    nitro,
                })
            }
            PKT_VEHICLE_HANDLING => {
                let mut r = Reader::new(payload);
                let (event_id, vehicle_id) = (r.u32()?, r.u32()?);
                let mask = r.u32()?;
                if mask >> HANDLING_PROPERTIES != 0 {
                    return None;
                }
                let mut values = [0.0f32; HANDLING_PROPERTIES];
                for (i, v) in values.iter_mut().enumerate() {
                    *v = r.f32()?;
                    let set = mask & (1 << i) != 0;
                    if (set && !handling_value_ok(i, *v)) || (!set && *v != 0.0) {
                        return None;
                    }
                }
                // The checks a recipient makes without the model's values: both limits, or the force with a limit.
                let has = |i: usize| mask & (1 << i) != 0;
                let limit = has(HANDLING_SUSPENSION_UPPER) || has(HANDLING_SUSPENSION_LOWER);
                if (has(HANDLING_SUSPENSION_UPPER)
                    && has(HANDLING_SUSPENSION_LOWER)
                    && values[HANDLING_SUSPENSION_UPPER] - values[HANDLING_SUSPENSION_LOWER] < HANDLING_MIN_SPRING)
                    || (limit
                        && has(HANDLING_SUSPENSION_FORCE)
                        && values[HANDLING_SUSPENSION_FORCE] < HANDLING_MIN_SUSPENSION_FORCE)
                {
                    return None;
                }
                r.finish(Outbound::VehicleHandling {
                    event_id,
                    vehicle_id,
                    mask,
                    values,
                })
            }
            PKT_VEHICLE_TRANSFORM => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let epoch = r.u8()?;
                let relay_seq = r.u32()?;
                let pose_rev = r.u16()?;
                let flags = r.u8()?;
                let pos = r.vec3()?;
                let rot = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
                let move_speed = r.vec3()?;
                let turn_speed = r.vec3()?;
                let rail = r.f32()?;
                let track = r.u8()?;
                let interior = r.i32()?;
                let moves_interior = flags & VEHICLE_TRANSFORM_INTERIOR != 0;
                if moves_interior && flags & VEHICLE_TRANSFORM_POS == 0
                    || !(0..=if moves_interior { MAX_AREA } else { 0 }).contains(&interior)
                {
                    return None;
                }
                let fields = VEHICLE_TRANSFORM_POS
                    | VEHICLE_TRANSFORM_ROT
                    | VEHICLE_TRANSFORM_MOVE
                    | VEHICLE_TRANSFORM_TURN
                    | VEHICLE_TRANSFORM_RAIL
                    | VEHICLE_TRANSFORM_INTERIOR;
                if flags & !(fields | VEHICLE_TRANSFORM_FROZEN) != 0 {
                    return None;
                }
                if !pos
                    .iter()
                    .chain(&rot)
                    .chain(&move_speed)
                    .chain(&turn_speed)
                    .chain(std::iter::once(&rail))
                    .all(|v| v.is_finite())
                {
                    return None;
                }
                let packet = Outbound::VehicleTransform {
                    event_id,
                    vehicle_id,
                    epoch,
                    relay_seq,
                    pose_rev,
                    flags,
                    pos,
                    rot,
                    move_speed,
                    turn_speed,
                    rail,
                    track,
                    interior,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_COLORS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let colors = [r.u8()?, r.u8()?];
                if colors.iter().any(|&c| c > VEHICLE_MAX_COLOR) {
                    return None;
                }
                let packet = Outbound::VehicleColors {
                    event_id,
                    vehicle_id,
                    colors,
                };
                r.finish(packet)
            }
            PKT_VEHICLE_GHOST => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let ghost = match (r.bool()?, r.u32()?) {
                    (true, ghost) => Some(ghost),
                    (false, GHOST_NONE) => None,
                    (false, _) => return None,
                };
                r.finish(Outbound::VehicleGhost {
                    event_id,
                    vehicle_id,
                    ghost,
                })
            }
            PKT_VEHICLE_GRAVITY => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let set = r.u8()?;
                let gravity = [r.f32()?, r.f32()?, r.f32()?];
                if set > 1 || !gravity_vector_ok(gravity) || (set == 0 && gravity != [0.0; 3]) {
                    return None;
                }
                r.finish(Outbound::VehicleGravity {
                    event_id,
                    vehicle_id,
                    gravity: (set == 1).then_some(gravity),
                })
            }
            PKT_VEHICLE_DIRT => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let vehicle_id = r.u32()?;
                let dirt = r.u8()?;
                if dirt > MAX_VEHICLE_DIRT {
                    return None;
                }
                r.finish(Outbound::VehicleDirt {
                    event_id,
                    vehicle_id,
                    dirt,
                })
            }
            _ => None,
        }
    }
}
