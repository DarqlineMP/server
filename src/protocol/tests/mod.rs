use super::*;

mod codec;
mod golden;

#[test]
fn the_specification_names_the_current_protocol_version() {
    let spec = include_str!("../../../docs/protocol/README.md");
    assert!(
        spec.contains(&format!("`PROTOCOL_VERSION = {PROTOCOL_VERSION}`")),
        "docs/protocol/README.md names another PROTOCOL_VERSION than {PROTOCOL_VERSION}"
    );
}

// A fixed text field from the front of `bytes`, null-padded.
fn padded<const N: usize>(bytes: &[u8]) -> [u8; N] {
    let mut field = [0u8; N];
    let n = bytes.len().min(N);
    field[..n].copy_from_slice(&bytes[..n]);
    field
}

// Builds a NAME_LEN nickname field from a string (null-padded).
fn name(s: &str) -> [u8; NAME_LEN] {
    padded(s.as_bytes())
}

// Builds a CHAT_LEN text field from a string (null-padded).
fn chat(s: &str) -> [u8; CHAT_LEN] {
    padded(s.as_bytes())
}

// Builds a KICK_REASON_LEN reason field from a string (null-padded).
fn reason(s: &str) -> [u8; KICK_REASON_LEN] {
    padded(s.as_bytes())
}

// A tuned vehicle's parts: a spoiler, nitro and wheels in their kinds' slots.
fn tuned_components() -> [u16; VEHICLE_COMPONENT_SLOTS] {
    let mut c = [0; VEHICLE_COMPONENT_SLOTS];
    c[2] = 1000;
    c[8] = 1010;
    c[12] = 1080;
    c
}

// Every value sits on its fixed-point step, so the frame decodes back to itself.
fn frame() -> Frame {
    Frame {
        pos: [1.0, -2.0, 3.5],
        yaw: 135.0,
        keys: 0x0155,
        ducked: true,
        cam: [0.5, 0.25, -0.75],
        vel: [4.0, 5.0, 6.0],
        move_state: 6,
        on_ground: true,
        hp: 75.0,
        armor: 50.0,
        alive: false,
        weapon: 30,
        state: 2,
        clip: 24,
        total: 287,
        cam_yaw: std::f32::consts::FRAC_PI_2,
        weapon_rev: 5,
        parachute_stage: 1,
        paused: true,
        on_fire: true,
        special_action: SPECIAL_ACTION_JETPACK,
        special_rev: 3,
        jet_thrust: -1,
        jet_stop: true,
        jet_strafe: -0.5,
        jet_angle: 1.25,
        special_uses: 0,
        aim_target: 3,
        physics_rev: 9,
        carrier: None,
        vital_rev: 7,
        damage_seq: 11,
    }
}

// Mass 1500, ABS on, top speed 250, 4 gears, all-wheel drive, limits 0.3 / -0.2 and rear wheels steering set; the rest
// the model's own.
fn tuned_handling() -> (u32, [f32; HANDLING_PROPERTIES]) {
    let mut values = [0.0; HANDLING_PROPERTIES];
    let mut mask = 0;
    for (i, v) in [
        (0, 1500.0),
        (HANDLING_ABS, 1.0),
        (17, 250.0),
        (HANDLING_GEARS, 4.0),
        (HANDLING_DRIVE_TYPE, 2.0),
        (HANDLING_SUSPENSION_UPPER, 0.3),
        (HANDLING_SUSPENSION_LOWER, -0.2),
        (HANDLING_STEER_REAR_WHEELS, 1.0),
    ] {
        mask |= 1 << i;
        values[i] = v;
    }
    (mask, values)
}

// A text in its zero-padded field.
fn fixed<const N: usize>(text: &str) -> [u8; N] {
    let mut field = [0; N];
    field[..text.len()].copy_from_slice(text.as_bytes());
    field
}
