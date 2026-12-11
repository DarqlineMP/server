//! Fixed-point fields of the frames (`PlayerSync`, `RemotePlayerSync`, `VehicleFrame`, `RemoteVehicleFrame`): a value
//! travels as a whole number of steps of its field, rounded to the nearest step (half away from zero) and saturated to
//! the width of the field. A heading wraps instead. Every scale but the driving inputs' is a power of two, so the decoded
//! value is exact and encodes back to the same bytes. docs/protocol/README.md §Fixed-point fields.

/// Steps per meter of a position, in an i24: ±8192 m.
pub const POSITION_SCALE: f32 = 1024.0;
/// Steps per game unit per physics step of a velocity, in an i16: ±8.
pub const VELOCITY_SCALE: f32 = 4096.0;
/// Steps per 1 of a component of a unit vector or a quaternion, in an i16: -1..<1.
pub const UNIT_SCALE: f32 = 32768.0;
/// Steps per radian of a wheel or lean angle, per radian per step of a turn speed and per 1 of a flight control, in an
/// i16: ±2.
pub const RADIAN_SCALE: f32 = 16384.0;
/// Steps per radian of a jetpack or turret angle and per 1 of a jetpack strafe, in an i16: ±4.
pub const WIDE_SCALE: f32 = 8192.0;
/// Steps per point of health or armor, in a u16: 0..1024. A positive value never becomes 0.
pub const VITAL_SCALE: f32 = 64.0;
/// Steps per 1 of a steering or gas input, in an i8: -1..=1, and -128 steps decode to -1.008.
pub const INPUT_SCALE: f32 = 127.0;
/// Steps per 1 of a brake input, in a u8: exactly 0..=1.
pub const BRAKE_SCALE: f32 = 255.0;
/// Steps per 1 of a bicycle's pedal effort or hop charge, in a u16: 0..256.
pub const PEDAL_SCALE: f32 = 256.0;
/// Steps per 1 of a rotor speed, in a u16: 0..2.
pub const ROTOR_SCALE: f32 = 32768.0;
/// Steps per 1 of a winch rope, in a u16: 0..1.
pub const ROPE_SCALE: f32 = 65536.0;
/// A full turn of a heading in degrees; a heading travels as 1/65536 of a turn in 16 bits, decoded to -180..<180.
pub const TURN_DEGREES: f32 = 360.0;
/// A full turn of a heading in radians, decoded to -π..<π.
pub const TURN_RADIANS: f32 = std::f32::consts::TAU;

/// The range of an i24.
pub(super) const I24_MIN: i32 = -(1 << 23);
pub(super) const I24_MAX: i32 = (1 << 23) - 1;

/// `v` in steps of `1 / scale`, rounded half away from zero and saturated to `min..=max`; NaN is 0.
pub(super) fn steps(v: f32, scale: f32, min: i32, max: i32) -> i32 {
    let s = (v * scale).round();
    if s.is_nan() {
        0
    } else {
        s.clamp(min as f32, max as f32) as i32
    }
}

/// Health or armor in steps: a living body with a sliver of health must not read as 0.
pub(super) fn vital_steps(v: f32) -> u16 {
    let s = steps(v, VITAL_SCALE, 0, i32::from(u16::MAX)) as u16;
    if s == 0 && v > 0.0 { 1 } else { s }
}

/// A nitro level in steps of `UNIT_SCALE`: a burning level never becomes 0, which reads as refilling (the game lights
/// a charge at -0.000001).
pub(super) fn nitro_steps(v: f32) -> i16 {
    let s = steps(v, UNIT_SCALE, i16::MIN.into(), i16::MAX.into()) as i16;
    if s == 0 && v < 0.0 { -1 } else { s }
}

/// The bound a decoded value is held to for a value within `bound`: the step nearest it. Rounding is monotonic, so a
/// value within `bound` never decodes past it, even where `bound` falls between two steps.
pub(super) fn step_bound(bound: f32, scale: f32) -> f32 {
    (bound * scale).round() / scale
}

/// The bound a decoded 3-vector's length is held to for a vector within `bound`: rounding moves each component by at
/// most half a step.
pub(super) fn length_bound(bound: f32, scale: f32) -> f32 {
    bound + 3.0f32.sqrt() / (2.0 * scale)
}

/// A heading as 1/65536 of `full_turn`, wrapped into 16 bits; a non-finite heading is 0.
pub(super) fn turn_steps(v: f32, full_turn: f32) -> u16 {
    let s = (v * (65536.0 / full_turn)).round();
    if !s.is_finite() {
        return 0;
    }
    (s.clamp(-1.0e9, 1.0e9) as i64).rem_euclid(65536) as u16
}

/// The heading of `turn_steps`, in -full_turn/2..<full_turn/2.
pub(super) fn turn_value(q: u16, full_turn: f32) -> f32 {
    f32::from(q as i16) * (full_turn / 65536.0)
}
