//! Vehicle models a resource ships (ADR 0079): a glTF binary whose nodes are the game's vehicle frames, with an optional
//! COL3 collision file and up to three paintjob images, checked against the limits and compiled at the resource's start
//! into a vehicle model file. The format of that file is in docs/protocol/resources.md §Vehicle model files.

use std::collections::HashMap;

use serde_json::Value;

use super::images::{ImageCompiler, ImageKind, ImageRef, MAX_MODEL_IMAGE_BYTES, checked_image_size, data_bytes};
use super::{
    Collision, CompiledModel, Glb, IDENTITY, ImageUse, MAX_COLLISION_FILE, MAX_IMAGES, MAX_LEVELS, MAX_MATERIALS,
    MAX_MESH_FILE, MAX_TRIANGLES, MAX_VERTICES, Matrix, NO_IMAGE, Sphere, Vertices, Writer, bad, box_radius,
    check_collision, determinant3, floats, index, level_count, level_distances, level_named, mul, node_matrix,
    parse_col3, to_game, transform,
};
use crate::protocol::MAX_CLIENT_FILE_SIZE;
use crate::vehicle_models::VehicleKind;
use crate::vehicle_tuning::ModelTuning;

/// Up to this many nodes, each a frame.
pub(crate) const MAX_FRAMES: usize = 128;
/// Every point lies within this many meters of the model's origin on each axis.
pub(crate) const MAX_EXTENT: f32 = 32.0;

/// Up to this many paintjobs, as the game's own vehicles have.
pub(crate) const MAX_PAINTJOBS: usize = 3;
/// Up to this many bytes of each paintjob image file.
pub(crate) const MAX_PAINTJOB_FILE: usize = 4 * 1024 * 1024;

const MAGIC: &[u8; 4] = b"DLMV";
const VERSION: u32 = 10;
/// A frame name with its terminating NUL.
const FRAME_NAME_LEN: usize = 24;
const NO_PARENT: u8 = 0xFF;
/// The game's surface of a car body, for the spheres built without a col file.
const SURFACE_CAR: u8 = 63;
/// The vehicle parts a hit on a sphere or box of the collision damages, by number, as the game's collision files mark
/// them; 0 is none, and the wheels (13..18) are the game's own.
pub(crate) const MAX_PIECE: u8 = 19;
const PIECES: [(&str, u8); 11] = [
    ("bonnet", 1),
    ("boot", 2),
    ("bump_front", 3),
    ("bump_rear", 4),
    ("door_lf", 5),
    ("door_rf", 6),
    ("door_lr", 7),
    ("door_rr", 8),
    ("wing_lf", 9),
    ("wing_rf", 10),
    ("windscreen", 19),
];

/// The piece a collision file gives, none for a number the game has no part for.
pub(crate) fn piece_or_none(piece: u8) -> u8 {
    if piece <= MAX_PIECE { piece } else { 0 }
}

/// The piece of the spheres built for the frame `name`: its part's, or none.
fn piece_of(name: &str) -> u8 {
    let part = name.strip_suffix("_ok").unwrap_or(name);
    PIECES.iter().find(|(p, _)| *p == part).map_or(0, |&(_, piece)| piece)
}
/// A vehicle collides with the world by its spheres (and its wheels), never by its boxes or triangles; the game tests
/// at most this many of them against another model at once.
const MAX_VEHICLE_SPHERES: usize = 128;
/// The spheres built without a col file: about as many as the game's own vehicles have.
const DEFAULT_SPHERES: usize = 64;
/// The least radius of a built sphere, raised while the parts would take more than `DEFAULT_SPHERES`.
const LEAST_RADIUS: f32 = 0.25;

/// The points every kind may have where the game draws the number plate's text (ADR 0079): `plate` reads to the rear,
/// `plate_front` to the front; the `_dam` ones belong on a part's damaged look.
const PLATES: [&str; 4] = ["plate", "plate_front", "plate_dam", "plate_front_dam"];
/// A plate point's scale sizes the plate's text; the game's own vehicles draw it at 1 to 1.2.
const PLATE_SCALE: std::ops::RangeInclusive<f32> = 0.1..=10.0;

/// The game's shared vehicle textures a material may draw by name (ADR 0079), numbered by their place here in the
/// model file.
pub(crate) const GAME_TEXTURES: [&str; 9] = [
    "vehiclegeneric256",
    "vehiclegrunge256",
    "vehiclelights128",
    "vehiclelightson128",
    "vehicletyres128",
    "vehicledash32",
    "vehiclesteering128",
    "vehiclepoldecals128",
    "vehiclescratch64",
];
/// The glb material property (in its `extras`) naming one of `GAME_TEXTURES`.
pub(crate) const GAME_TEXTURE_PROPERTY: &str = "game_texture";

/// The frames of a vehicle kind, after the game's frame table of that kind: `parts` carry geometry and move it with them;
/// `damageable` parts hang their geometry on an intact `<frame>_ok` and a damaged `<frame>_dam` child; `points` are places
/// without geometry; every model of the kind has the `required` ones. `chassis` is the body of every kind.
pub(crate) struct Frames {
    pub(crate) parts: &'static [&'static str],
    pub(crate) damageable: &'static [&'static str],
    pub(crate) points: &'static [&'static str],
    /// Points the base's tuning parts go on (ADR 0079).
    pub(crate) tuning: &'static [&'static str],
    pub(crate) required: &'static [&'static str],
}

const EXTRAS: [&str; 6] = ["extra1", "extra2", "extra3", "extra4", "extra5", "extra6"];
const WHEELS: [&str; 6] = ["wheel_lf", "wheel_rf", "wheel_lb", "wheel_rb", "wheel_lm", "wheel_rm"];
const BODY_PANELS: &[&str] = &[
    "door_lf",
    "door_rf",
    "door_lr",
    "door_rr",
    "bonnet",
    "boot",
    "bump_front",
    "bump_rear",
    "wing_lf",
    "wing_rf",
    "windscreen",
];
const DOORS: &[&str] = &["door_lf", "door_rf", "door_lr", "door_rr"];
const CAR_POINTS: &[&str] = &[
    "ped_frontseat",
    "ped_backseat",
    "headlights",
    "taillights",
    "headlights2",
    "taillights2",
    "exhaust",
    "engine",
    "petrolcap",
    "hookup",
    "ped_arm",
    "miscpos_a",
    "miscpos_b",
    "miscpos_c",
    "miscpos_d",
    "siren_l",
    "siren_r",
    "dashlight",
    "domelight",
    "driver_frontseat",
    "ped_hoodseat",
];
const BIKE_POINTS: &[&str] = &[
    "ped_frontseat",
    "ped_backseat",
    "headlights",
    "taillights",
    "headlights2",
    "taillights2",
    "exhaust",
    "engine",
    "petrolcap",
    "hookup",
    "bargrip",
    "miscpos_a",
    "miscpos_b",
    "siren_l",
    "siren_r",
    "dashlight",
    "driver_frontseat",
    "left_handle",
    "right_handle",
];
/// A helicopter's points: a car's and the lamps of aircraft.
const AIR_POINTS: &[&str] = &[
    "ped_frontseat",
    "ped_backseat",
    "headlights",
    "taillights",
    "headlights2",
    "taillights2",
    "exhaust",
    "engine",
    "petrolcap",
    "hookup",
    "ped_arm",
    "miscpos_a",
    "miscpos_b",
    "miscpos_c",
    "miscpos_d",
    "omni01",
    "omni02",
    "omni03",
    "omni04",
    "driver_frontseat",
];
/// The points a car's tuning parts go on.
const TUNING_POINTS: &[&str] = &[
    "ug_bonnet",
    "ug_bonnet_left",
    "ug_bonnet_right",
    "ug_spoiler",
    "ug_wing_left",
    "ug_wing_right",
    "ug_frontbullbar",
    "ug_backbullbar",
    "ug_lights",
    "ug_roof",
    "ug_nitro",
];
const CAR_REQUIRED: &[&str] = &["chassis", "wheel_lf", "wheel_rf", "wheel_lb", "wheel_rb"];

static CAR: Frames = Frames {
    parts: &[
        "chassis",
        WHEELS[0],
        WHEELS[1],
        WHEELS[2],
        WHEELS[3],
        WHEELS[4],
        WHEELS[5],
        "misc_a",
        "misc_b",
        "misc_c",
        "misc_d",
        "misc_e",
        EXTRAS[0],
        EXTRAS[1],
        EXTRAS[2],
        EXTRAS[3],
        EXTRAS[4],
        EXTRAS[5],
        "exhaust_ok",
    ],
    damageable: BODY_PANELS,
    points: CAR_POINTS,
    tuning: TUNING_POINTS,
    required: CAR_REQUIRED,
};
static MONSTER_TRUCK: Frames = Frames {
    parts: &[
        "chassis",
        WHEELS[0],
        WHEELS[1],
        WHEELS[2],
        WHEELS[3],
        WHEELS[4],
        WHEELS[5],
        "transmission_f",
        "transmission_r",
        "loadbay",
        "misc_a",
        EXTRAS[0],
        EXTRAS[1],
        EXTRAS[2],
        EXTRAS[3],
        EXTRAS[4],
        EXTRAS[5],
    ],
    damageable: BODY_PANELS,
    points: CAR_POINTS,
    tuning: &[],
    required: CAR_REQUIRED,
};
static QUAD: Frames = Frames {
    parts: &[
        "chassis",
        WHEELS[0],
        WHEELS[1],
        WHEELS[2],
        WHEELS[3],
        WHEELS[4],
        WHEELS[5],
        "body_front",
        "body_rear",
        "suspension_lf",
        "suspension_rf",
        "rear_axle",
        "handlebars",
        "misc_a",
        "misc_b",
        EXTRAS[0],
        EXTRAS[1],
        EXTRAS[2],
        EXTRAS[3],
        EXTRAS[4],
        EXTRAS[5],
    ],
    damageable: DOORS,
    points: CAR_POINTS,
    tuning: &[],
    required: CAR_REQUIRED,
};
static HELICOPTER: Frames = Frames {
    parts: &[
        "chassis",
        WHEELS[0],
        WHEELS[1],
        WHEELS[2],
        WHEELS[3],
        WHEELS[4],
        WHEELS[5],
        "static_rotor",
        "moving_rotor",
        "static_rotor2",
        "moving_rotor2",
        "rudder",
        "elevators",
        "misc_a",
        "misc_b",
        "misc_c",
        "misc_d",
        EXTRAS[0],
        EXTRAS[1],
        EXTRAS[2],
        EXTRAS[3],
        EXTRAS[4],
        EXTRAS[5],
    ],
    damageable: DOORS,
    points: AIR_POINTS,
    tuning: &[],
    required: &["chassis", "static_rotor", "moving_rotor"],
};
static PLANE: Frames = Frames {
    parts: &[
        "chassis",
        WHEELS[0],
        WHEELS[1],
        WHEELS[2],
        WHEELS[3],
        WHEELS[4],
        WHEELS[5],
        "static_prop",
        "moving_prop",
        "static_prop2",
        "moving_prop2",
        "rudder",
        "elevator_l",
        "elevator_r",
        "aileron_l",
        "aileron_r",
        "gear_l",
        "gear_r",
        "misc_a",
        "misc_b",
        EXTRAS[0],
        EXTRAS[1],
        EXTRAS[2],
        EXTRAS[3],
        EXTRAS[4],
        EXTRAS[5],
    ],
    damageable: DOORS,
    points: &[
        "ped_frontseat",
        "ped_backseat",
        "headlights",
        "taillights",
        "headlights2",
        "taillights2",
        "exhaust",
        "engine",
        "petrolcap",
        "aileron_pos",
        "elevator_pos",
        "rudder_pos",
        "wingtip_pos",
        "miscpos_a",
        "miscpos_b",
        "omni01",
        "omni02",
        "omni03",
        "omni04",
        "driver_frontseat",
    ],
    tuning: &[],
    required: &["chassis"],
};
static BOAT: Frames = Frames {
    parts: &[
        "chassis",
        "boat_moving",
        "boat_moving_hi",
        "boat_rudder_hi",
        "boat_flap_left",
        "boat_flap_right",
        "boat_rearflap_left",
        "boat_rearflap_right",
        "static_prop",
        "moving_prop",
        "static_prop2",
        "moving_prop2",
        "windscreen_hi_ok",
        EXTRAS[0],
        EXTRAS[1],
        EXTRAS[2],
        EXTRAS[3],
        EXTRAS[4],
        EXTRAS[5],
    ],
    damageable: &[],
    points: &[
        "ped_frontseat",
        "boat_lights",
        "omni01",
        "omni02",
        "omni03",
        "omni04",
        "driver_frontseat",
    ],
    tuning: &[],
    required: &["chassis"],
};
static TRAIN: Frames = Frames {
    parts: &[
        "chassis",
        "wheel_lf1",
        "wheel_lf2",
        "wheel_lf3",
        "wheel_rf1",
        "wheel_rf2",
        "wheel_rf3",
        "wheel_lb1",
        "wheel_lb2",
        "wheel_lb3",
        "wheel_rb1",
        "wheel_rb2",
        "wheel_rb3",
        "bogie_front",
        "bogie_rear",
    ],
    damageable: &["door_lf", "door_rf"],
    points: &[
        "ped_frontseat",
        "ped_backseat",
        "headlights",
        "taillights",
        "headlights2",
        "taillights2",
        "exhaust",
        "engine",
        "ped_left_entry",
        "ped_mid_entry",
        "ped_right_entry",
    ],
    tuning: &[],
    required: &["chassis"],
};
static BIKE: Frames = Frames {
    parts: &[
        "chassis",
        "forks_front",
        "forks_rear",
        "wheel_front",
        "wheel_rear",
        "mudguard",
        "handlebars",
        "misc_a",
        "misc_b",
        EXTRAS[0],
        EXTRAS[1],
        EXTRAS[2],
        EXTRAS[3],
        EXTRAS[4],
        EXTRAS[5],
    ],
    damageable: &[],
    points: BIKE_POINTS,
    tuning: &[],
    required: &[
        "chassis",
        "forks_front",
        "forks_rear",
        "handlebars",
        "wheel_front",
        "wheel_rear",
    ],
};
static BICYCLE: Frames = Frames {
    parts: &[
        "chassis",
        "forks_front",
        "forks_rear",
        "wheel_front",
        "wheel_rear",
        "handlebars",
        "chainset",
        "pedal_l",
        "pedal_r",
        EXTRAS[0],
        EXTRAS[1],
        EXTRAS[2],
        EXTRAS[3],
        EXTRAS[4],
        EXTRAS[5],
    ],
    damageable: &[],
    points: BIKE_POINTS,
    tuning: &[],
    required: &["chassis", "forks_front", "handlebars", "wheel_front", "wheel_rear"],
};
static TRAILER: Frames = Frames {
    parts: &[
        "chassis", WHEELS[0], WHEELS[1], WHEELS[2], WHEELS[3], WHEELS[4], WHEELS[5], "misc_a", "misc_b", "misc_c",
        EXTRAS[0], EXTRAS[1], EXTRAS[2], EXTRAS[3], EXTRAS[4], EXTRAS[5],
    ],
    damageable: BODY_PANELS,
    points: CAR_POINTS,
    tuning: &[],
    required: CAR_REQUIRED,
};

/// The frames a model on a base of `kind` names its nodes after.
pub(crate) fn frames(kind: VehicleKind) -> &'static Frames {
    match kind {
        VehicleKind::Car => &CAR,
        VehicleKind::MonsterTruck => &MONSTER_TRUCK,
        VehicleKind::Quad => &QUAD,
        VehicleKind::Helicopter => &HELICOPTER,
        VehicleKind::Plane => &PLANE,
        VehicleKind::Boat => &BOAT,
        VehicleKind::Train => &TRAIN,
        VehicleKind::Bike => &BIKE,
        VehicleKind::Bicycle => &BICYCLE,
        VehicleKind::Trailer => &TRAILER,
    }
}

/// The game material a glb material takes by a word in its name; any other takes the generic body material (0).
/// The generic body (0), the two paint colors (1, 2), a decal (10) and the light bar halves (12, 13) draw the glb
/// material's base color image where it has one; a decal draws translucent, over what is behind it (ADR 0079), and a
/// light bar half lights up with the siren (ADR 0079). `shatter` is the game's cracked window glass.
const ROLES: &[(&str, u8)] = &[
    ("color1", 1),
    ("color2", 2),
    ("glass", 3),
    ("light_fl", 4),
    ("light_fr", 5),
    ("light_rl", 6),
    ("light_rr", 7),
    ("chrome", 8),
    ("plateback", 9),
    ("decal", 10),
    ("shatter", 11),
    ("siren_l", SIREN_L),
    ("siren_r", SIREN_R),
];

struct Frame {
    name: String,
    parent: Option<u8>,
    pos: [f32; 3],
    /// A unit quaternion (x, y, z, w) in game axes: a plate point's turn, identity for every other frame.
    rotation: [f32; 4],
}

/// Drawn geometry: vertices, and triangles of a, b, c (counter-clockwise seen from outside), frame and material.
#[derive(Default)]
struct Mesh {
    vertices: Vertices,
    triangles: Vec<([u16; 3], u8, u8)>,
}

#[derive(Default)]
struct Vehicle {
    frames: Vec<Frame>,
    /// The full mesh.
    mesh: Mesh,
    /// What the glb's `lod1` .. `lod3` nodes draw, each on the frame it hangs on (ADR 0074).
    levels: Vec<Mesh>,
    /// The glb material of each material of the model, in model order (`None` for glTF's default).
    materials: Vec<Option<usize>>,
    /// The scale of the plate's text, width and height, when the model has plate points.
    plate_scale: Option<[f32; 2]>,
}

/// A material of a vehicle model: its role, the image or game texture (`GAME_TEXTURES`) it draws, and the color that
/// multiplies a generic body, decal or light bar material, with the decal's opacity.
struct LookMaterial {
    role: u8,
    image: Option<u8>,
    game_texture: Option<u8>,
    color: [f32; 3],
    alpha: u8,
}

/// How a vehicle model draws: its materials, its paintjobs (images) and the image files it names.
struct Look {
    materials: Vec<LookMaterial>,
    paintjobs: Vec<u8>,
    images: Vec<ImageRef>,
}

const DECAL: u8 = 10;
const SIREN_L: u8 = 12;
const SIREN_R: u8 = 13;
const IMAGE_ROLES: [u8; 6] = [0, 1, 2, DECAL, SIREN_L, SIREN_R];
/// The roles that draw the glb material's base color factor.
const COLOR_ROLES: [u8; 4] = [0, DECAL, SIREN_L, SIREN_R];

/// Whether `name` may be a frame of `f` under the frame `parent`; the frame is a point when it may not carry geometry.
fn frame_kind(f: &Frames, name: &str, parent: Option<&str>) -> Result<bool, String> {
    if PLATES.contains(&name) {
        return Ok(true);
    }
    if f.parts.contains(&name) || f.damageable.contains(&name) {
        return Ok(false);
    }
    if f.points.contains(&name) || f.tuning.contains(&name) {
        return Ok(true);
    }
    let stem = name.strip_suffix("_ok").or_else(|| name.strip_suffix("_dam"));
    match stem {
        Some(stem) if f.damageable.contains(&stem) => {
            if parent == Some(stem) {
                Ok(false)
            } else {
                Err(format!("node '{name}' must be a child of node '{stem}'"))
            }
        }
        _ => Err(format!("node '{name}' is not a frame of its base's kind of vehicle")),
    }
}

/// The game texture (its number in `GAME_TEXTURES`) a glb material names in its extras.
fn game_texture(material: &Value) -> Result<Option<u8>, String> {
    let Some(value) = material.get("extras").and_then(|e| e.get(GAME_TEXTURE_PROPERTY)) else {
        return Ok(None);
    };
    let name = value.as_str().unwrap_or_default();
    GAME_TEXTURES
        .iter()
        .position(|t| *t == name)
        // Below GAME_TEXTURES.len().
        .map(|i| Some(i as u8))
        .ok_or_else(|| {
            format!(
                "a glb material's {GAME_TEXTURE_PROPERTY} names '{name}', which is none of the game textures {}",
                GAME_TEXTURES.join(", ")
            )
        })
}

fn role(glb: &Glb, material: Option<usize>) -> Result<u8, String> {
    let Some(i) = material else {
        return Ok(0);
    };
    let name = glb
        .get("materials", i, "material")?
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(material_role(name))
}

/// The game material (`ROLES`) the glb material named `name` takes.
pub(crate) fn material_role(name: &str) -> u8 {
    let name = name.to_ascii_lowercase();
    ROLES
        .iter()
        .find(|(word, _)| name.contains(word))
        .map_or(0, |&(_, role)| role)
}

fn within_extent(p: [f32; 3]) -> bool {
    p.iter().all(|c| c.is_finite() && c.abs() <= MAX_EXTENT)
}

/// The unit quaternion (x, y, z, w) of the rotation whose matrix has the columns `x`, `y` and `z`.
fn quaternion(x: [f32; 3], y: [f32; 3], z: [f32; 3]) -> [f32; 4] {
    let trace = x[0] + y[1] + z[2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(y[2] - z[1]) / s, (z[0] - x[2]) / s, (x[1] - y[0]) / s, s / 4.0]
    } else if x[0] > y[1] && x[0] > z[2] {
        let s = (1.0 + x[0] - y[1] - z[2]).sqrt() * 2.0;
        [s / 4.0, (y[0] + x[1]) / s, (z[0] + x[2]) / s, (y[2] - z[1]) / s]
    } else if y[1] > z[2] {
        let s = (1.0 + y[1] - x[0] - z[2]).sqrt() * 2.0;
        [(y[0] + x[1]) / s, s / 4.0, (z[1] + y[2]) / s, (z[0] - x[2]) / s]
    } else {
        let s = (1.0 + z[2] - x[0] - y[1]).sqrt() * 2.0;
        [(z[0] + x[2]) / s, (z[1] + y[2]) / s, s / 4.0, (x[1] - y[0]) / s]
    };
    let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    q.map(|c| c / len)
}

/// The turn (a unit quaternion in game axes) and the text scale (width, height) of the plate point `name` that `world`
/// places: the node's X axis runs along the plate's text and its Y axis up it.
fn plate_place(name: &str, world: &Matrix) -> Result<([f32; 4], [f32; 2]), String> {
    let axis = |c: usize| [world[c * 4], world[c * 4 + 1], world[c * 4 + 2]];
    let scale = [0, 1, 2].map(|c| super::length(axis(c)));
    if determinant3(world) <= 0.0 || scale.iter().any(|s| !s.is_finite() || *s < 1e-6) {
        return Err(format!(
            "node '{name}' is mirrored or flattened: a plate point turns its plate and scales its text"
        ));
    }
    let text = [scale[0], scale[1]];
    if !text.iter().all(|s| PLATE_SCALE.contains(s)) {
        return Err(format!(
            "node '{name}' scales the plate's text by {} by {}, out of {}..{}",
            text[0],
            text[1],
            PLATE_SCALE.start(),
            PLATE_SCALE.end()
        ));
    }
    let [x, y, z] = [0, 1, 2].map(|c| axis(c).map(|v| v / scale[c]));
    // glTF's axes turn into the game's as points do (`to_game`), and so does the quaternion's axis.
    let q = quaternion(x, y, z);
    Ok(([q[0], -q[2], q[1], q[3]], text))
}

impl Glb<'_> {
    fn vehicle(&self, f: &Frames) -> Result<Vehicle, String> {
        let scene_index = index(&self.json, "scene").unwrap_or(0);
        let roots: Vec<usize> = self
            .get("scenes", scene_index, "scene")?
            .get("nodes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_u64().map(|i| i as usize)).collect())
            .unwrap_or_default();
        let mut v = Vehicle {
            levels: (0..MAX_LEVELS).map(|_| Mesh::default()).collect(),
            ..Vehicle::default()
        };
        // Whether each frame is a point, which carries no triangles.
        let mut points: Vec<bool> = Vec::new();
        let mut plate_scale: Option<(&str, [f32; 2])> = None;
        // Node, the world matrix of its parent, the frame of its parent. Children go after their parent, so a frame's
        // parent always comes first.
        let mut stack: Vec<(usize, Matrix, Option<u8>)> =
            roots.into_iter().rev().map(|n| (n, IDENTITY, None)).collect();
        while let Some((n, parent_world, parent)) = stack.pop() {
            let node = self.get("nodes", n, "node")?;
            if let Some(level) = level_named(node) {
                self.add_level(&mut v, &points, node, level, &parent_world, parent)?;
                continue;
            }
            if v.frames.len() == MAX_FRAMES {
                return Err(format!("the glb has over {MAX_FRAMES} nodes"));
            }
            let name = node
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("node {n} has no name: every node names a vehicle frame"))?;
            if v.frames.iter().any(|f| f.name == name) {
                return Err(format!("the glb has more than one node '{name}'"));
            }
            let parent_name = parent.map(|p| v.frames[usize::from(p)].name.as_str());
            let point = frame_kind(f, name, parent_name)?;
            let world = mul(&parent_world, &node_matrix(node)?);
            let mut rotation = [0.0, 0.0, 0.0, 1.0];
            if PLATES.contains(&name) {
                let (turn, scale) = plate_place(name, &world)?;
                rotation = turn;
                match plate_scale {
                    None => plate_scale = Some((name, scale)),
                    Some((other, s)) if (0..2).any(|k| (s[k] - scale[k]).abs() > 1e-3 * s[k]) => {
                        return Err(format!(
                            "plate points '{other}' and '{name}' scale the plate's text differently: every plate of a                              model has the same text"
                        ));
                    }
                    Some(_) => {}
                }
            }
            // Below MAX_FRAMES.
            let frame = v.frames.len() as u8;
            v.frames.push(Frame {
                name: name.to_string(),
                parent,
                pos: to_game(transform(&world, [0.0; 3])),
                rotation,
            });
            points.push(point);
            if let Some(mesh) = index(node, "mesh") {
                if point {
                    return Err(format!("node '{name}' is a point of the vehicle and carries no mesh"));
                }
                let mesh = self.get("meshes", mesh, "mesh")?;
                self.add_frame_mesh(&mut v.mesh, &mut v.materials, mesh, &world, frame)?;
            }
            let children: Vec<usize> = node
                .get("children")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|c| c.as_u64().map(|c| c as usize)).collect())
                .unwrap_or_default();
            stack.extend(children.into_iter().rev().map(|c| (c, world, Some(frame))));
        }
        if let Some(missing) = f.required.iter().find(|r| !v.frames.iter().any(|fr| fr.name == **r)) {
            return Err(format!("the glb has no node '{missing}'"));
        }
        // The game shows extra n only while the model has n extras: numbered without a gap, each one shows.
        let has = |name: &str| v.frames.iter().any(|fr| fr.name == name);
        if let Some(gap) = (1..EXTRAS.len()).find(|&i| has(EXTRAS[i]) && !has(EXTRAS[i - 1])) {
            return Err(format!(
                "node '{}' has no node '{}' before it: extras are numbered from extra1 without a gap",
                EXTRAS[gap],
                EXTRAS[gap - 1]
            ));
        }
        v.plate_scale = plate_scale.map(|(_, s)| s);
        if let Some(part) = v.frames.iter().find(|fr| {
            f.damageable.contains(&fr.name.as_str()) && !v.frames.iter().any(|o| o.name == format!("{}_ok", fr.name))
        }) {
            return Err(format!("node '{0}' has no child '{0}_ok'", part.name));
        }
        if v.mesh.triangles.is_empty() {
            return Err(bad("the glb has no triangles to draw"));
        }
        if !v
            .mesh
            .vertices
            .positions
            .iter()
            .chain(v.frames.iter().map(|f| &f.pos))
            .all(|p| within_extent(*p))
        {
            return Err(format!("the vehicle reaches past {MAX_EXTENT} m from its origin"));
        }
        for (i, level) in v.levels.iter().enumerate() {
            if !level.vertices.positions.iter().all(|p| within_extent(*p)) {
                return Err(format!(
                    "lod{} reaches past {MAX_EXTENT} m from the vehicle's origin",
                    i + 1
                ));
            }
        }
        Ok(v)
    }

    /// Adds `mesh`, which `world` places, to `out` as frame `frame`'s triangles in the model's `materials`.
    fn add_frame_mesh(
        &self,
        out: &mut Mesh,
        materials: &mut Vec<Option<usize>>,
        mesh: &Value,
        world: &Matrix,
        frame: u8,
    ) -> Result<(), String> {
        let mut triangles = Vec::new();
        self.add_mesh(mesh, world, &mut out.vertices, true, &mut triangles, |material| {
            let at = materials.iter().position(|m| *m == material).unwrap_or_else(|| {
                materials.push(material);
                materials.len() - 1
            });
            if materials.len() > MAX_MATERIALS {
                return Err(format!("the glb uses over {MAX_MATERIALS} materials"));
            }
            // Below MAX_MATERIALS.
            Ok(at as u8)
        })?;
        out.triangles
            .extend(triangles.into_iter().map(|(t, material)| (t, frame, material)));
        if out.triangles.len() > MAX_TRIANGLES {
            return Err(format!("the mesh has over {MAX_TRIANGLES} triangles"));
        }
        Ok(())
    }

    /// Adds the level of detail `level` of frame `parent`, the mesh of the `lod1` .. `lod3` node `node` under it:
    /// what the frame draws at that level (ADR 0074). A wheel draws its full mesh at every level, and a point has no
    /// mesh to make coarser.
    fn add_level(
        &self,
        v: &mut Vehicle,
        points: &[bool],
        node: &Value,
        level: u8,
        parent_world: &Matrix,
        parent: Option<u8>,
    ) -> Result<(), String> {
        let name = node.get("name").and_then(Value::as_str).unwrap_or_default();
        let Some(frame) = parent else {
            return Err(format!(
                "node '{name}' must hang on the frame whose mesh it draws at lod{level}"
            ));
        };
        let frame_name = &v.frames[usize::from(frame)].name;
        if points[usize::from(frame)] {
            return Err(format!(
                "node '{name}': '{frame_name}' is a point of the vehicle and has no mesh"
            ));
        }
        if frame_name.starts_with("wheel_") {
            return Err(format!(
                "node '{name}': wheels draw their full mesh at every level of detail"
            ));
        }
        if node
            .get("children")
            .and_then(Value::as_array)
            .is_some_and(|c| !c.is_empty())
        {
            return Err(format!("node '{name}' under '{frame_name}' has nodes under it"));
        }
        let mesh = index(node, "mesh").ok_or_else(|| format!("node '{name}' under '{frame_name}' has no mesh"))?;
        let at = usize::from(level) - 1;
        if v.levels[at].triangles.iter().any(|t| t.1 == frame) {
            return Err(format!("'{frame_name}' has more than one lod{level} node"));
        }
        let mesh = self.get("meshes", mesh, "mesh")?;
        let world = mul(parent_world, &node_matrix(node)?);
        self.add_frame_mesh(&mut v.levels[at], &mut v.materials, mesh, &world, frame)
            .map_err(|e| format!("lod{level}: {e}"))
    }

    /// The look of a vehicle drawn in the glb materials `used`, with `paintjobs` (PNG or JPEG files). Only the generic
    /// body, paint, decal and light bar materials take an image, drawn opaque but on a decal; every image counts once against the
    /// budget, which is checked by the image headers before any image is read. The images go to `compiler`.
    fn look(&self, used: &[Option<usize>], paintjobs: &[&[u8]], compiler: &mut ImageCompiler) -> Result<Look, String> {
        if paintjobs.len() > MAX_PAINTJOBS {
            return Err(format!("a vehicle model has up to {MAX_PAINTJOBS} paintjobs"));
        }
        let mut uses: Vec<ImageUse> = Vec::new();
        let mut materials = Vec::with_capacity(used.len());
        for &material in used {
            let mut m = LookMaterial {
                role: role(self, material)?,
                image: None,
                game_texture: None,
                color: [1.0; 3],
                alpha: u8::MAX,
            };
            if let Some(i) = material {
                let glb_material = self.get("materials", i, "material")?;
                let pbr = glb_material.get("pbrMetallicRoughness");
                if IMAGE_ROLES.contains(&m.role) {
                    let texture = pbr.and_then(|p| p.get("baseColorTexture"));
                    m.game_texture = game_texture(glb_material)?;
                    if m.game_texture.is_some() && texture.is_some() {
                        return Err(format!(
                            "glb material {i} draws both a base color image and a game texture: give it one of them"
                        ));
                    }
                    let kind = if m.role == DECAL {
                        ImageKind::Color
                    } else {
                        ImageKind::Opaque
                    };
                    m.image = self.texture(texture, kind, &mut uses)?;
                }
                if COLOR_ROLES.contains(&m.role) {
                    let color = floats(pbr.and_then(|p| p.get("baseColorFactor")), 4).unwrap_or(vec![1.0; 4]);
                    if color.iter().any(|c| !c.is_finite() || !(0.0..=1.0).contains(c)) {
                        return Err(bad("a glb material has a base color out of 0..1"));
                    }
                    m.color = [color[0], color[1], color[2]];
                    if m.role == DECAL {
                        // Within 0..1, so the product is within 0..255.
                        m.alpha = (color[3] * 255.0).round() as u8;
                    }
                }
            }
            materials.push(m);
        }
        // Taking a paintjob off puts one material back in every slot of the first color.
        let mut first_color = materials
            .iter()
            .filter(|m| m.role == 1)
            .map(|m| (m.image, m.game_texture));
        if !paintjobs.is_empty()
            && first_color
                .next()
                .is_some_and(|one| first_color.any(|other| other != one))
        {
            return Err(bad(
                "a vehicle model with paintjobs draws its first color with one image or none: when a paintjob comes \n                 off, every first color material takes the same image back",
            ));
        }
        if uses.len() + paintjobs.len() > MAX_IMAGES {
            return Err(format!("the vehicle model uses over {MAX_IMAGES} images"));
        }
        let what = |k: usize| format!("paintjob {k}");
        let mut bytes = 0u64;
        for image in &uses {
            let (_, w, h) = self.image_source(image.source)?;
            bytes += data_bytes(w, h);
        }
        for (k, paintjob) in paintjobs.iter().enumerate() {
            let (w, h) = checked_image_size(paintjob, &what(k))?;
            bytes += data_bytes(w, h);
        }
        if bytes > MAX_MODEL_IMAGE_BYTES {
            return Err(format!(
                "the vehicle model's images come to over {MAX_MODEL_IMAGE_BYTES} bytes of image data together"
            ));
        }
        let mut images = self.images(&uses, compiler)?;
        let mut own = Vec::with_capacity(paintjobs.len());
        for (k, paintjob) in paintjobs.iter().enumerate() {
            // Below MAX_IMAGES.
            own.push(images.len() as u8);
            images.push(compiler.compile_encoded(paintjob, ImageKind::Opaque, &what(k))?);
        }
        Ok(Look {
            materials,
            paintjobs: own,
            images,
        })
    }
}

/// The box around the triangles of each frame but the wheels and the damaged looks: the game places wheels by their
/// frames.
fn part_bounds(v: &Vehicle) -> Vec<([f32; 3], [f32; 3], u8)> {
    let mut bounds = Vec::new();
    for (i, frame) in v.frames.iter().enumerate() {
        if frame.name.starts_with("wheel_") || frame.name.ends_with("_dam") {
            continue;
        }
        let mut corners = v
            .mesh
            .triangles
            .iter()
            .filter(|t| usize::from(t.1) == i)
            .flat_map(|t| t.0)
            .map(|p| v.mesh.vertices.positions[usize::from(p)]);
        let Some(first) = corners.next() else {
            continue;
        };
        let (lo, hi) = corners.fold((first, first), |(lo, hi), p| {
            ([0, 1, 2].map(|k| lo[k].min(p[k])), [0, 1, 2].map(|k| hi[k].max(p[k])))
        });
        bounds.push((lo, hi, piece_of(&frame.name)));
    }
    bounds
}

/// Spheres of one radius, at least `least`, filling the box `min`..`max` flush with its faces, overlapping their
/// neighbors: the radius is half the box's thinnest side. Across a side thinner than a sphere they stand on the box's
/// bottom and stick out upward only, so a thin body never reaches below itself to the road its wheels hold it above.
fn fill(min: [f32; 3], max: [f32; 3], least: f32, piece: u8) -> Vec<Sphere> {
    let size = [0, 1, 2].map(|k| max[k] - min[k]);
    let radius = (size.iter().copied().fold(f32::MAX, f32::min) / 2.0).max(least);
    // Per axis: the centers from one face to the other, at most a diameter apart.
    let axis = |k: usize| -> Vec<f32> {
        let span = size[k] - 2.0 * radius;
        if span <= 0.0 {
            return vec![if k == 2 {
                min[k] + radius
            } else {
                (min[k] + max[k]) / 2.0
            }];
        }
        let steps = (span / (2.0 * radius)).ceil() as usize;
        (0..=steps)
            .map(|i| min[k] + radius + span * i as f32 / steps as f32)
            .collect()
    };
    let [xs, ys, zs] = [0, 1, 2].map(axis);
    let mut out = Vec::new();
    for &x in &xs {
        for &y in &ys {
            for &z in &zs {
                out.push(Sphere {
                    center: [x, y, z],
                    radius,
                    surface: SURFACE_CAR,
                    piece,
                });
            }
        }
    }
    out
}

/// The collision of a vehicle without a col file: spheres filling each part, larger while there would be more than
/// `DEFAULT_SPHERES`; a sphere of a thin part at the edge of the extent moves in to stay within it.
fn part_spheres(v: &Vehicle) -> Collision {
    let bounds = part_bounds(v);
    let mut least = LEAST_RADIUS;
    loop {
        let spheres: Vec<Sphere> = bounds
            .iter()
            .flat_map(|&(lo, hi, piece)| fill(lo, hi, least, piece))
            .map(|mut s| {
                let reach = MAX_EXTENT - s.radius;
                s.center = s.center.map(|c| c.clamp(-reach, reach));
                s
            })
            .collect();
        if spheres.len() <= DEFAULT_SPHERES || spheres.len() <= bounds.len() {
            return Collision {
                spheres,
                ..Collision::default()
            };
        }
        least *= 1.25;
    }
}

/// The levels of detail of `v`, finest first, each the whole vehicle: a frame draws its own mesh of the level, or what
/// it draws at the level before, its full mesh at the first (ADR 0074).
fn levels(v: &Vehicle) -> Result<Vec<Mesh>, String> {
    let mut out: Vec<Mesh> = Vec::new();
    let mut counts = Vec::new();
    for n in 0..MAX_LEVELS {
        if v.levels[n].triangles.is_empty() {
            counts.push(0);
            out.push(Mesh::default());
            continue;
        }
        let mut level = Mesh::default();
        for frame in 0..v.frames.len() {
            // Below MAX_FRAMES.
            let frame = frame as u8;
            let source = v.levels[..=n]
                .iter()
                .rev()
                .find(|l| l.triangles.iter().any(|t| t.1 == frame))
                .unwrap_or(&v.mesh);
            let mut at: HashMap<u16, u16> = HashMap::new();
            for &(t, f, material) in source.triangles.iter().filter(|t| t.1 == frame) {
                let mut corners = [0u16; 3];
                for (corner, i) in corners.iter_mut().zip(t) {
                    if let Some(&copied) = at.get(&i) {
                        *corner = copied;
                        continue;
                    }
                    let vertices = &mut level.vertices;
                    if vertices.positions.len() == MAX_VERTICES {
                        return Err(format!("lod{} has over {MAX_VERTICES} vertices", n + 1));
                    }
                    let from = usize::from(i);
                    vertices.positions.push(source.vertices.positions[from]);
                    vertices.uvs.push(source.vertices.uvs[from]);
                    vertices.normals.push(source.vertices.normals[from]);
                    vertices.tangents.push(source.vertices.tangents[from]);
                    // Below MAX_VERTICES.
                    *corner = (vertices.positions.len() - 1) as u16;
                    at.insert(i, *corner);
                }
                level.triangles.push((corners, f, material));
            }
        }
        if level.triangles.len() > MAX_TRIANGLES {
            return Err(format!("lod{} has over {MAX_TRIANGLES} triangles", n + 1));
        }
        counts.push(level.triangles.len());
        out.push(level);
    }
    out.truncate(level_count(v.mesh.triangles.len(), &counts)?);
    Ok(out)
}

/// Compiles `mesh` (glTF 2.0 binary of the frames of `kind`, its base's kind, with the base's `parts` among them), the
/// optional `collision` (COL3) and the `paintjobs` (PNG or JPEG images) into a vehicle model file; its images go to
/// `images`. Its levels of detail draw from `lod_distances`, one for each, or from distances derived from its size
/// (ADR 0074).
pub(crate) fn compile(
    mesh: &[u8],
    collision: Option<&[u8]>,
    paintjobs: &[&[u8]],
    kind: VehicleKind,
    parts: &[&str],
    lod_distances: Option<&[f32]>,
    images: &mut ImageCompiler,
) -> Result<CompiledModel, String> {
    if mesh.len() > MAX_MESH_FILE {
        return Err(format!("the mesh is over {MAX_MESH_FILE} bytes"));
    }
    let glb = Glb::parse(mesh)?;
    let vehicle = glb.vehicle(frames(kind))?;
    let look = glb.look(&vehicle.materials, paintjobs, images)?;
    if let Some(missing) = parts.iter().find(|p| !vehicle.frames.iter().any(|f| f.name == **p)) {
        return Err(bad(format!(
            "the base moves or uses its frame '{missing}': give the model a node of that name"
        )));
    }
    let collision = match collision {
        Some(bytes) => {
            if bytes.len() > MAX_COLLISION_FILE {
                return Err(format!("the collision file is over {MAX_COLLISION_FILE} bytes"));
            }
            parse_col3(bytes)?
        }
        None => part_spheres(&vehicle),
    };
    if collision.spheres.is_empty() {
        return Err(bad(
            "the vehicle collides with the world by the spheres of its collision, and it has none: give the              collision file spheres, or leave it out to have them built",
        ));
    }
    if collision.spheres.len() > MAX_VEHICLE_SPHERES {
        return Err(format!(
            "the collision has {} spheres, over the {MAX_VEHICLE_SPHERES} spheres a vehicle collides by",
            collision.spheres.len()
        ));
    }
    check_collision(&collision)?;
    let far = collision
        .spheres
        .iter()
        .any(|s| !within_extent([0, 1, 2].map(|k| s.center[k].abs() + s.radius)))
        || collision
            .boxes
            .iter()
            .any(|b| !within_extent(b.min) || !within_extent(b.max))
        || !collision.vertices.iter().all(|p| within_extent(*p));
    if far {
        return Err(format!("the collision reaches past {MAX_EXTENT} m from the origin"));
    }
    let levels = levels(&vehicle)?;
    // The intact look: every frame but the damaged looks of parts.
    let intact = vehicle
        .mesh
        .triangles
        .iter()
        .filter(|t| !vehicle.frames[usize::from(t.1)].name.ends_with("_dam"))
        .flat_map(|t| t.0)
        .map(|i| vehicle.mesh.vertices.positions[usize::from(i)]);
    let distances = level_distances(levels.len(), box_radius(intact), lod_distances)?;
    let material_names = glb.material_names(&vehicle.materials);
    let bytes = write(&vehicle, &look, &material_names, &collision, &levels, &distances);
    if bytes.len() > MAX_CLIENT_FILE_SIZE as usize {
        return Err(format!(
            "the vehicle model file comes to {} bytes, over the {MAX_CLIENT_FILE_SIZE} bytes of a client file: use \
             fewer vertices",
            bytes.len()
        ));
    }
    let reach = vehicle
        .mesh
        .vertices
        .positions
        .iter()
        .chain(&collision.vertices)
        .map(|p| super::length(*p))
        .fold(0.0, f32::max);
    let tuning = ModelTuning {
        // Below MAX_PAINTJOBS.
        paintjobs: look.paintjobs.len() as u8,
        frames: vehicle.frames.iter().map(|f| f.name.clone()).collect(),
    };
    Ok(CompiledModel {
        bytes,
        reach,
        tuning: Some(tuning),
        breakable: false,
        timed_or_moving: false,
        timed: false,
        material_names,
        images: look.images.iter().map(|i| i.sha256).collect(),
    })
}

/// The vertices and triangles sections of a vehicle model file, or of one of its levels of detail.
fn write_mesh(w: &mut Writer, m: &Mesh) {
    m.vertices.write(w);
    for (t, frame, material) in &m.triangles {
        t.iter().for_each(|&i| w.u16(i));
        w.u8(*frame);
        w.u8(*material);
    }
}

fn write(
    v: &Vehicle,
    look: &Look,
    material_names: &[Option<String>],
    c: &Collision,
    levels: &[Mesh],
    distances: &[f32],
) -> Vec<u8> {
    let mut w = Writer(Vec::new());
    w.0.extend_from_slice(MAGIC);
    w.u32(VERSION);
    // Counts fit: each was checked against its limit.
    w.u16(v.mesh.vertices.positions.len() as u16);
    w.u16(v.mesh.triangles.len() as u16);
    w.u8(v.frames.len() as u8);
    w.u8(look.materials.len() as u8);
    w.u16(c.spheres.len() as u16);
    w.u16(c.boxes.len() as u16);
    w.u16(c.vertices.len() as u16);
    w.u16(c.triangles.len() as u16);
    w.u8(look.images.len() as u8);
    w.u8(look.paintjobs.len() as u8);
    let plate_scale = v.plate_scale.unwrap_or([0.0; 2]);
    w.f32(plate_scale[0]);
    w.f32(plate_scale[1]);
    w.u8(levels.len() as u8);
    w.0.extend_from_slice(&[0; 3]);
    for f in &v.frames {
        let mut name = [0u8; FRAME_NAME_LEN];
        // Frame names are the short ASCII names above.
        name[..f.name.len()].copy_from_slice(f.name.as_bytes());
        w.0.extend_from_slice(&name);
        w.u8(f.parent.unwrap_or(NO_PARENT));
        w.0.extend_from_slice(&[0; 3]);
        w.vec3(f.pos);
        f.rotation.iter().for_each(|&c| w.f32(c));
    }
    write_mesh(&mut w, &v.mesh);
    for m in &look.materials {
        w.u8(m.role);
        w.u8(m.image.unwrap_or(NO_IMAGE));
        w.u8(m.game_texture.unwrap_or(NO_IMAGE));
        w.u8(m.alpha);
        m.color.iter().for_each(|&c| w.f32(c));
    }
    super::write_material_names(&mut w, material_names);
    w.0.extend_from_slice(&look.paintjobs);
    for image in &look.images {
        w.0.extend_from_slice(&image.sha256);
    }
    super::write_collision(&mut w, c, true);
    for (level, &distance) in levels.iter().zip(distances) {
        w.u16(level.vertices.positions.len() as u16);
        w.u16(level.triangles.len() as u16);
        w.f32(distance);
        write_mesh(&mut w, level);
    }
    w.0
}

#[cfg(test)]
mod tests {
    use super::super::tests::{VERTEX, col3, glb};
    use super::*;

    /// `super::compile` with images compiled and dropped.
    fn compile(
        mesh: &[u8],
        collision: Option<&[u8]>,
        paintjobs: &[&[u8]],
        kind: VehicleKind,
        parts: &[&str],
    ) -> Result<CompiledModel, String> {
        super::compile(
            mesh,
            collision,
            paintjobs,
            kind,
            parts,
            None,
            &mut ImageCompiler::default(),
        )
    }

    /// A box of 1 m as glb data: 8 corners, 12 triangles.
    fn box_bin() -> Vec<u8> {
        let mut bin = Vec::new();
        for i in 0..8 {
            let c = |bit: usize| if i >> bit & 1 == 1 { 0.5f32 } else { -0.5 };
            [c(0), c(1), c(2)]
                .iter()
                .for_each(|f| bin.extend_from_slice(&f.to_le_bytes()));
        }
        for i in [
            0u16, 1, 3, 0, 3, 2, 4, 6, 7, 4, 7, 5, 0, 4, 5, 0, 5, 1, 2, 3, 7, 2, 7, 6, 0, 2, 6, 0, 6, 4, 1, 5, 7, 1, 7,
            3,
        ] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        bin
    }

    /// A glb of `nodes` (JSON objects) sharing one box mesh with a material named `material`.
    fn car(nodes: &str, roots: &str, material: &str) -> Vec<u8> {
        car_in(nodes, roots, &format!(r#"{{"name":"{material}"}}"#))
    }

    /// A glb of `nodes` (JSON objects) sharing one box mesh with the material `material` (JSON).
    fn car_in(nodes: &str, roots: &str, material: &str) -> Vec<u8> {
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{roots}]}}],"nodes":[{nodes}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}}],
            "materials":[{material}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":36,"type":"SCALAR"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":96}},{{"buffer":0,"byteOffset":96,"byteLength":72}}],
            "buffers":[{{"byteLength":168}}]}}"#
        );
        glb(&json, &box_bin())
    }

    const WHEELS: &str = r#"{"name":"wheel_lf","mesh":0,"translation":[-1,0,1.5]},
        {"name":"wheel_rf","mesh":0,"translation":[1,0,1.5]},
        {"name":"wheel_lb","mesh":0,"translation":[-1,0,-1.5]},
        {"name":"wheel_rb","mesh":0,"translation":[1,0,-1.5]}"#;

    fn plain_car(material: &str) -> Vec<u8> {
        plain_car_in(&format!(r#"{{"name":"{material}"}}"#))
    }

    fn plain_car_in(material: &str) -> Vec<u8> {
        car_in(
            &format!(
                r#"{{"name":"chassis","mesh":0,"translation":[0,0.5,0],"children":[5]}},{WHEELS},
                {{"name":"ped_frontseat","translation":[0.4,0,0]}}"#
            ),
            "0,1,2,3,4",
            material,
        )
    }

    fn u16_at(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }

    fn f32_at(b: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    /// The sizes of the header, a frame and a material of a model file.
    const HEADER: usize = 36;
    const FRAME: usize = 56;
    const MATERIAL: usize = 16;

    /// Where the spheres of a model file start: after the header, frames, vertices, triangles, materials, paintjobs and
    /// image sizes.
    fn spheres_at(b: &[u8]) -> usize {
        HEADER
            + usize::from(b[12]) * FRAME
            + usize::from(u16_at(b, 8)) * VERTEX
            + usize::from(u16_at(b, 10)) * 8
            + usize::from(b[13]) * (MATERIAL + crate::protocol::TEXTURE_NAME_LEN)
            + usize::from(b[23])
            + usize::from(b[22]) * 32
    }

    #[test]
    fn a_car_compiles_to_frames_in_game_axes_with_triangles_bound_to_them() {
        let model = compile(&plain_car("Body_Color1"), None, &[], VehicleKind::Car, &[]).unwrap();
        let b = &model.bytes;
        assert_eq!(&b[..4], b"DLMV");
        assert_eq!(u16_at(b, 8), 5 * 8, "vertices");
        assert_eq!(u16_at(b, 10), 5 * 12, "triangles");
        assert_eq!(b[12], 6, "frames");
        assert_eq!(
            (u16_at(b, 14), u16_at(b, 16)),
            (1, 0),
            "a sphere in the chassis, none in the wheels"
        );
        // The seat (frame 1) hangs on the chassis (frame 0), before the next root.
        let frame = HEADER + FRAME;
        assert_eq!(&b[frame..frame + 14], b"ped_frontseat\0");
        assert_eq!(b[frame + 24], 0);
        // Frame 2 (wheel_lf) at glTF (-1, 0, 1.5): game (-1, -1.5, 0), no parent.
        let frame = HEADER + 2 * FRAME;
        assert_eq!(&b[frame..frame + 9], b"wheel_lf\0");
        assert_eq!(b[frame + 24], NO_PARENT);
        assert_eq!([0, 1, 2].map(|k| f32_at(b, frame + 28 + 4 * k)), [-1.0, -1.5, 0.0]);
        assert_eq!(
            [0, 1, 2, 3].map(|k| f32_at(b, frame + 40 + 4 * k)),
            [0.0, 0.0, 0.0, 1.0],
            "a frame that is not a plate point takes no turn"
        );
        assert_eq!([f32_at(b, 24), f32_at(b, 28)], [0.0, 0.0], "no plate");
        let triangles = HEADER + 6 * FRAME + 40 * VERTEX;
        assert_eq!(
            (b[triangles + 6], b[triangles + 7]),
            (0, 0),
            "the chassis in material 0"
        );
        assert_eq!(b[triangles + 12 * 8 + 6], 2, "then wheel_lf");
        assert_eq!(
            (b[13], b[22], b[23]),
            (1, 0, 0),
            "one material, no images, no paintjobs"
        );
        let materials = triangles + 60 * 8;
        assert_eq!(
            &b[materials..materials + 4],
            [1, NO_IMAGE, NO_IMAGE, 255],
            "color 1 without an image or a game texture"
        );
        assert_eq!([0, 1, 2].map(|k| f32_at(b, materials + 4 + 4 * k)), [1.0; 3]);
        assert_eq!(
            b.len(),
            materials + MATERIAL + crate::protocol::TEXTURE_NAME_LEN + 20,
            "then its name and the chassis sphere"
        );
        let tuning = model.tuning.unwrap();
        assert_eq!((tuning.paintjobs, tuning.frames.len()), (0, 6));
    }

    /// A car whose chassis draws in `material` (JSON) with the glb's only image, `image`.
    fn imaged_car(material: &str, image: &[u8]) -> Vec<u8> {
        let mut bin = box_bin();
        let at = bin.len();
        bin.extend_from_slice(image);
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1,2,3,4]}}],
            "nodes":[{{"name":"chassis","mesh":0}},{WHEELS}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}}],
            "materials":[{material}],
            "textures":[{{"source":0}}],"images":[{{"bufferView":2,"mimeType":"image/png"}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":36,"type":"SCALAR"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":96}},{{"buffer":0,"byteOffset":96,"byteLength":72}},
                           {{"buffer":0,"byteOffset":{at},"byteLength":{}}}],
            "buffers":[{{"byteLength":{}}}]}}"#,
            image.len(),
            bin.len()
        );
        glb(&json, &bin)
    }

    #[test]
    fn paint_and_body_materials_carry_their_images_and_the_model_its_paintjobs() {
        let image = super::super::images::encode_png(2, 2, &[200; 16]);
        let paint = r#"{"name":"Body_Color1","pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}"#;
        let stripes = super::super::images::encode_png(4, 2, &[90; 32]);
        let model = compile(
            &imaged_car(paint, &image),
            None,
            &[&stripes, &image],
            VehicleKind::Car,
            &[],
        )
        .unwrap();
        let b = &model.bytes;
        assert_eq!(
            (b[13], b[22], b[23]),
            (1, 3, 2),
            "a material, three images, two paintjobs"
        );
        let materials = HEADER + 5 * FRAME + 40 * VERTEX + 60 * 8;
        assert_eq!(
            &b[materials..materials + 4],
            [1, 0, NO_IMAGE, 255],
            "color 1 with image 0"
        );
        assert_eq!(
            &b[materials + MATERIAL + crate::protocol::TEXTURE_NAME_LEN
                ..materials + MATERIAL + crate::protocol::TEXTURE_NAME_LEN + 2],
            [1, 2],
            "after the material's name, the paintjobs are images 1 and 2"
        );
        let hashes = materials + MATERIAL + crate::protocol::TEXTURE_NAME_LEN + 2;
        let hash = |i: usize| &b[hashes + 32 * i..hashes + 32 * i + 32];
        assert_eq!(
            hash(0),
            hash(2),
            "the same pixels drawn the same way are one image file"
        );
        assert_ne!(hash(0), hash(1));
        assert_eq!(spheres_at(b), hashes + 3 * 32);
        let spheres = usize::from(u16_at(b, 14)) * 20;
        assert_eq!(
            b.len(),
            hashes + 3 * 32 + spheres,
            "the images are not in the model file"
        );
        assert_eq!(model.tuning.unwrap().paintjobs, 2);

        // Glass draws as the game's own: its image is not sent.
        let glass = r#"{"name":"glass","pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}"#;
        let b = compile(&imaged_car(glass, &image), None, &[], VehicleKind::Car, &[])
            .unwrap()
            .bytes;
        assert_eq!((b[13], b[22]), (1, 0));
        assert_eq!(&b[materials..materials + 4], [3, NO_IMAGE, NO_IMAGE, 255]);

        // A light bar half draws its image.
        let half = r#"{"name":"siren_r_sirens","pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}"#;
        let b = compile(&imaged_car(half, &image), None, &[], VehicleKind::Car, &[])
            .unwrap()
            .bytes;
        assert_eq!((b[13], b[22]), (1, 1));
        assert_eq!(&b[materials..materials + 4], [13, 0, NO_IMAGE, 255]);
    }

    #[test]
    fn a_material_draws_a_game_texture_by_name_and_the_body_its_color() {
        let body = r#"{"name":"grille","extras":{"game_texture":"vehiclegeneric256"},
            "pbrMetallicRoughness":{"baseColorFactor":[0.5,0.25,1,1]}}"#;
        let b = compile(&plain_car_in(body), None, &[], VehicleKind::Car, &[])
            .unwrap()
            .bytes;
        let materials = HEADER + 6 * FRAME + 40 * VERTEX + 60 * 8;
        assert_eq!(
            &b[materials..materials + 4],
            [0, NO_IMAGE, 0, 255],
            "the body draws game texture 0"
        );
        assert_eq!([0, 1, 2].map(|k| f32_at(&b, materials + 4 + 4 * k)), [0.5, 0.25, 1.0]);

        // A paint color draws a game texture too, but keeps the vehicle's color: the glb's is not sent.
        let paint = r#"{"name":"body_color1","extras":{"game_texture":"vehiclegrunge256"},
            "pbrMetallicRoughness":{"baseColorFactor":[0.5,0.5,0.5,1]}}"#;
        let b = compile(&plain_car_in(paint), None, &[], VehicleKind::Car, &[])
            .unwrap()
            .bytes;
        assert_eq!(&b[materials..materials + 4], [1, NO_IMAGE, 1, 255]);
        assert_eq!([0, 1, 2].map(|k| f32_at(&b, materials + 4 + 4 * k)), [1.0; 3]);

        // Glass and lamps draw as the game's own.
        let glass = r#"{"name":"glass","extras":{"game_texture":"vehiclegeneric256"}}"#;
        let b = compile(&plain_car_in(glass), None, &[], VehicleKind::Car, &[])
            .unwrap()
            .bytes;
        assert_eq!(&b[materials..materials + 4], [3, NO_IMAGE, NO_IMAGE, 255]);
        let shatter = r#"{"name":"shatter_vehicleshatter128"}"#;
        let b = compile(&plain_car_in(shatter), None, &[], VehicleKind::Car, &[])
            .unwrap()
            .bytes;
        assert_eq!(&b[materials..materials + 4], [11, NO_IMAGE, NO_IMAGE, 255]);

        // A decal draws its game texture translucent, in its color and with the opacity of its base color.
        let decal = r#"{"name":"decal_vehiclescratch64","extras":{"game_texture":"vehiclescratch64"},
            "alphaMode":"BLEND","pbrMetallicRoughness":{"baseColorFactor":[1,0.5,1,0.949]}}"#;
        let b = compile(&plain_car_in(decal), None, &[], VehicleKind::Car, &[])
            .unwrap()
            .bytes;
        assert_eq!(&b[materials..materials + 4], [10, NO_IMAGE, 8, 242]);
        assert_eq!([0, 1, 2].map(|k| f32_at(&b, materials + 4 + 4 * k)), [1.0, 0.5, 1.0]);

        // The halves of a light bar draw their game texture solid, in their color, whatever its alpha.
        for (name, role) in [("siren_l_vehiclelights128", 12), ("SIREN_R", 13)] {
            let half = format!(
                r#"{{"name":"{name}","extras":{{"game_texture":"vehiclelights128"}},
                "pbrMetallicRoughness":{{"baseColorFactor":[1,0.25,0,0.5]}}}}"#
            );
            let b = compile(&plain_car_in(&half), None, &[], VehicleKind::Car, &[])
                .unwrap()
                .bytes;
            assert_eq!(&b[materials..materials + 4], [role, NO_IMAGE, 2, 255], "{name}");
            assert_eq!([0, 1, 2].map(|k| f32_at(&b, materials + 4 + 4 * k)), [1.0, 0.25, 0.0]);
        }

        let unknown = r#"{"name":"grille","extras":{"game_texture":"carplate"}}"#;
        assert!(
            compile(&plain_car_in(unknown), None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("'carplate', which is none of the game textures vehiclegeneric256")
        );
        let image = super::super::images::encode_png(2, 2, &[200; 16]);
        let both = r#"{"name":"grille","extras":{"game_texture":"vehiclegeneric256"},
            "pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}"#;
        assert!(
            compile(&imaged_car(both, &image), None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("both a base color image and a game texture")
        );
    }

    #[test]
    fn plate_points_carry_their_turn_and_the_model_their_text_scale() {
        // The rear plate tilted back by 90 degrees about X, its text scaled 1.5 wide and 1.25 high; the front plate on
        // a damageable part, any kind of vehicle has them.
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let plated = car(
            &format!(
                r#"{{"name":"chassis","mesh":0,"children":[5,6]}},{WHEELS},
                {{"name":"plate","translation":[0,0.2,-2],"rotation":[{half},0,0,{half}],"scale":[1.5,1.25,1]}},
                {{"name":"bump_front","children":[7]}},
                {{"name":"bump_front_ok","mesh":0,"children":[8]}},
                {{"name":"plate_front","scale":[1.5,1.25,3]}}"#
            ),
            "0,1,2,3,4",
            "plateback",
        );
        let b = compile(&plated, None, &[], VehicleKind::Car, &[]).unwrap().bytes;
        let scale = [f32_at(&b, 24), f32_at(&b, 28)];
        assert!(
            (scale[0] - 1.5).abs() < 1e-6 && (scale[1] - 1.25).abs() < 1e-6,
            "the text scale {scale:?}"
        );
        // A frame's children follow it: the chassis, the plate, bump_front, bump_front_ok, plate_front, the wheels.
        let plate = HEADER + FRAME;
        assert_eq!(&b[plate..plate + 6], b"plate\0");
        // glTF's quarter turn about X is the game's too: its axis is X in both.
        let turn = [0, 1, 2, 3].map(|k| f32_at(&b, plate + 40 + 4 * k));
        assert!(
            turn.iter()
                .zip([half, 0.0, 0.0, half])
                .all(|(a, e)| (a - e).abs() < 1e-6),
            "{turn:?}"
        );
        let front = HEADER + 4 * FRAME;
        assert_eq!(&b[front..front + 12], b"plate_front\0");
        assert_eq!(b[front + 24], 3, "on bump_front_ok");
        let materials = HEADER + 9 * FRAME + 48 * VERTEX + 72 * 8;
        assert_eq!(b[materials], 9, "plateback");

        let uneven = plated_with(r#""scale":[1.5,1.25,1]"#, r#""scale":[1,1,1]"#);
        assert!(
            compile(&uneven, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("'plate' and 'plate_front' scale the plate's text differently")
        );
        let tiny = plated_with(r#""scale":[0.01,1,1]"#, r#""scale":[0.01,1,1]"#);
        assert!(
            compile(&tiny, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("scales the plate's text by 0.01 by 1, out of 0.1..10")
        );
        let mirrored = plated_with(r#""scale":[-1,1,1]"#, r#""scale":[1,1,1]"#);
        assert!(
            compile(&mirrored, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("'plate' is mirrored or flattened")
        );
        let with_mesh = plated_with(r#""mesh":0"#, r#""scale":[1,1,1]"#);
        assert!(
            compile(&with_mesh, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("'plate' is a point of the vehicle and carries no mesh")
        );
        let bike = car(
            r#"{"name":"chassis","mesh":0},{"name":"forks_front","mesh":0},{"name":"forks_rear","mesh":0},
            {"name":"handlebars","mesh":0},{"name":"wheel_front","mesh":0},{"name":"wheel_rear","mesh":0},
            {"name":"plate"}"#,
            "0,1,2,3,4,5,6",
            "",
        );
        assert!(compile(&bike, None, &[], VehicleKind::Bike, &[]).is_ok());
    }

    /// A car with the plate points `plate` and `plate_front`, each with its JSON properties.
    fn plated_with(rear: &str, front: &str) -> Vec<u8> {
        car(
            &format!(
                r#"{{"name":"chassis","mesh":0,"children":[5,6]}},{WHEELS},{{"name":"plate",{rear}}},
                {{"name":"plate_front",{front}}}"#
            ),
            "0,1,2,3,4",
            "",
        )
    }

    #[test]
    fn a_model_with_paintjobs_draws_its_first_color_with_one_image() {
        let image = super::super::images::encode_png(2, 2, &[200; 16]);
        // The chassis in an imaged first color, the wheels in a plain one.
        let mut bin = box_bin();
        let at = bin.len();
        bin.extend_from_slice(&image);
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1,2,3,4]}}],
            "nodes":[{{"name":"chassis","mesh":0}},{{"name":"wheel_lf","mesh":1}},{{"name":"wheel_rf","mesh":1}},
                     {{"name":"wheel_lb","mesh":1}},{{"name":"wheel_rb","mesh":1}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}},
                      {{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":1}}]}}],
            "materials":[{{"name":"body_color1","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}},
                         {{"name":"rim_color1"}}],
            "textures":[{{"source":0}}],"images":[{{"bufferView":2,"mimeType":"image/png"}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":36,"type":"SCALAR"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":96}},{{"buffer":0,"byteOffset":96,"byteLength":72}},
                           {{"buffer":0,"byteOffset":{at},"byteLength":{}}}],
            "buffers":[{{"byteLength":{}}}]}}"#,
            image.len(),
            bin.len()
        );
        let two = glb(&json, &bin);
        assert!(
            compile(&two, None, &[], VehicleKind::Car, &[]).is_ok(),
            "fine without paintjobs"
        );
        assert!(
            compile(&two, None, &[&image], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("first color with one image or none")
        );
    }

    #[test]
    fn paintjobs_past_three_or_that_are_not_images_within_the_limits_are_refused() {
        let image = super::super::images::encode_png(2, 2, &[200; 16]);
        let car = plain_car("color1");
        let four: [&[u8]; 4] = [&image, &image, &image, &image];
        assert!(
            compile(&car, None, &four, VehicleKind::Car, &[])
                .unwrap_err()
                .contains("up to 3 paintjobs")
        );
        assert!(
            compile(&car, None, &[b"GIF89a"], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("paintjob 0 is not a PNG or a JPEG")
        );
        let mut broken = image.clone();
        let end = broken.len() - 12;
        broken[end - 4] ^= 0xFF;
        assert!(
            compile(&car, None, &[&image, &broken], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("paintjob 1 is a broken PNG")
        );
        let mut huge = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        huge.extend_from_slice(&4096u32.to_be_bytes());
        huge.extend_from_slice(&16u32.to_be_bytes());
        assert!(
            compile(&car, None, &[&huge], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("over 2048 pixels on a side")
        );
    }

    #[test]
    fn a_car_has_the_points_and_the_exhaust_its_tuning_parts_go_on() {
        let tuned = car(
            &format!(
                r#"{{"name":"chassis","mesh":0,"children":[5,6]}},{WHEELS},{{"name":"ug_spoiler"}},
                {{"name":"exhaust_ok","mesh":0}}"#
            ),
            "0,1,2,3,4",
            "",
        );
        let frames = compile(&tuned, None, &[], VehicleKind::Car, &[])
            .unwrap()
            .tuning
            .unwrap()
            .frames;
        assert!(frames.iter().any(|f| f == "ug_spoiler") && frames.iter().any(|f| f == "exhaust_ok"));
        let with_mesh = car(
            &format!(r#"{{"name":"chassis","mesh":0,"children":[5]}},{WHEELS},{{"name":"ug_roof","mesh":0}}"#),
            "0,1,2,3,4",
            "",
        );
        assert!(
            compile(&with_mesh, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("carries no mesh")
        );
        // A bike takes no tuning parts.
        let bike = car(
            r#"{"name":"chassis","mesh":0},{"name":"forks_front","mesh":0},{"name":"forks_rear","mesh":0},
            {"name":"handlebars","mesh":0},{"name":"wheel_front","mesh":0},{"name":"wheel_rear","mesh":0},
            {"name":"ug_nitro"}"#,
            "0,1,2,3,4,5,6",
            "",
        );
        assert!(
            compile(&bike, None, &[], VehicleKind::Bike, &[])
                .unwrap_err()
                .contains("'ug_nitro' is not a frame")
        );
    }

    #[test]
    fn extras_are_numbered_without_a_gap() {
        let extras = |names: &[&str]| {
            let nodes: String = names.iter().map(|n| format!(r#",{{"name":"{n}","mesh":0}}"#)).collect();
            let roots: String = (0..names.len()).map(|i| format!(",{}", 5 + i)).collect();
            car(
                &format!(r#"{{"name":"chassis","mesh":0}},{WHEELS}{nodes}"#),
                &format!("0,1,2,3,4{roots}"),
                "",
            )
        };
        let gap = compile(&extras(&["extra1", "extra3"]), None, &[], VehicleKind::Car, &[]).unwrap_err();
        assert!(gap.contains("'extra3' has no node 'extra2'"), "{gap}");
        let model = compile(&extras(&["extra2", "extra1"]), None, &[], VehicleKind::Car, &[]).expect("two extras");
        assert_eq!(model.tuning.expect("a vehicle").extra_count(), 2);
    }

    #[test]
    fn an_unknown_misplaced_or_missing_frame_refuses_the_model() {
        let unknown = car(&format!(r#"{{"name":"Cube","mesh":0}},{WHEELS}"#), "0,1,2,3,4", "");
        assert!(
            compile(&unknown, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("'Cube' is not a frame of its base's kind of vehicle")
        );
        let loose = car(
            &format!(r#"{{"name":"chassis","mesh":0}},{WHEELS},{{"name":"door_lf_ok","mesh":0}}"#),
            "0,1,2,3,4,5",
            "",
        );
        assert!(
            compile(&loose, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("child of node 'door_lf'")
        );
        let damaged_only = car(
            &format!(
                r#"{{"name":"chassis","mesh":0}},{WHEELS},{{"name":"door_lf","children":[6]}},
                {{"name":"door_lf_dam","mesh":0}}"#
            ),
            "0,1,2,3,4,5",
            "",
        );
        assert!(
            compile(&damaged_only, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("'door_lf' has no child 'door_lf_ok'")
        );
        let no_wheel = car(r#"{"name":"chassis","mesh":0}"#, "0", "");
        assert!(
            compile(&no_wheel, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("no node 'wheel_lf'")
        );
        let seat_mesh = car(
            &format!(r#"{{"name":"chassis","mesh":0}},{WHEELS},{{"name":"engine","mesh":0}}"#),
            "0,1,2,3,4,5",
            "",
        );
        assert!(
            compile(&seat_mesh, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("carries no mesh")
        );
    }

    #[test]
    fn each_kind_takes_the_frames_of_its_base() {
        let bike = car(
            r#"{"name":"chassis","mesh":0},{"name":"forks_front","mesh":0},{"name":"forks_rear","mesh":0},
            {"name":"handlebars","mesh":0},{"name":"wheel_front","mesh":0},{"name":"wheel_rear","mesh":0},
            {"name":"bargrip"}"#,
            "0,1,2,3,4,5,6",
            "",
        );
        assert!(compile(&bike, None, &[], VehicleKind::Bike, &[]).is_ok());
        // A bike's frames are not a car's, and the other way round.
        assert!(
            compile(&bike, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("'forks_front' is not a frame")
        );
        assert!(
            compile(&plain_car(""), None, &[], VehicleKind::Bike, &[])
                .unwrap_err()
                .contains("'wheel_lf' is not a frame")
        );
        let heli = car(
            r#"{"name":"chassis","mesh":0},{"name":"static_rotor","mesh":0},{"name":"rudder","mesh":0}"#,
            "0,1,2",
            "",
        );
        assert!(
            compile(&heli, None, &[], VehicleKind::Helicopter, &[])
                .unwrap_err()
                .contains("no node 'moving_rotor'")
        );
        let boat = car(
            r#"{"name":"chassis","mesh":0},{"name":"moving_prop","mesh":0},{"name":"ped_frontseat"}"#,
            "0,1,2",
            "",
        );
        assert!(compile(&boat, None, &[], VehicleKind::Boat, &[]).is_ok());
    }

    #[test]
    fn a_sphere_carries_the_part_a_hit_on_it_damages() {
        let pieces = |b: &[u8]| -> Vec<u8> {
            let at = spheres_at(b);
            (0..usize::from(u16_at(b, 14))).map(|i| b[at + i * 20 + 17]).collect()
        };
        // Built from the parts: the body's sphere damages nothing, the intact door's damages the door.
        let door = car(
            &format!(
                r#"{{"name":"chassis","mesh":0}},{WHEELS},{{"name":"door_lf","children":[6]}},
                {{"name":"door_lf_ok","mesh":0}}"#
            ),
            "0,1,2,3,4,5",
            "body",
        );
        let b = compile(&door, None, &[], VehicleKind::Car, &[]).unwrap().bytes;
        assert_eq!(pieces(&b), [0, 5]);

        // From a col file: its pieces, none for a number the game has no part for.
        let mut col = super::super::tests::col3(&[([0.0, 0.0, 0.5], 0.5), ([0.0, 0.0, 1.0], 0.5)], &[]);
        let first: Vec<u8> = [0f32, 0.0, 0.5, 0.5].iter().flat_map(|f| f.to_le_bytes()).collect();
        let at = col.windows(16).position(|w| w == first).unwrap();
        col[at + 17] = 19;
        col[at + 20 + 17] = 200;
        let b = compile(&plain_car("body"), Some(&col), &[], VehicleKind::Car, &[])
            .unwrap()
            .bytes;
        assert_eq!(pieces(&b), [19, 0]);
    }

    /// A car of a box chassis, four box wheels and a box `misc_a`, with `levels` (JSON nodes from index 6) hanging as
    /// `chassis` and `misc_a` list them: mesh 1 is two triangles of the box, mesh 2 one.
    fn leveled_car(chassis: &str, misc: &str, levels: &str) -> Vec<u8> {
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1,2,3,4,5]}}],
            "nodes":[{{"name":"chassis","mesh":0,"translation":[0,0.5,0],"children":[{chassis}]}},{WHEELS},
                {{"name":"misc_a","mesh":0,"translation":[0,1,0],"children":[{misc}]}}{levels}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}},
                      {{"primitives":[{{"attributes":{{"POSITION":0}},"indices":2,"material":0}}]}},
                      {{"primitives":[{{"attributes":{{"POSITION":0}},"indices":3,"material":0}}]}}],
            "materials":[{{"name":"color1"}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":8,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":36,"type":"SCALAR"}},
                         {{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}},
                         {{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":96}},{{"buffer":0,"byteOffset":96,"byteLength":72}}],
            "buffers":[{{"byteLength":168}}]}}"#
        );
        glb(&json, &box_bin())
    }

    #[test]
    fn a_frame_draws_its_own_level_or_the_one_before_and_wheels_their_full_mesh() {
        let glb = leveled_car(
            "6",
            "7,8",
            r#",{"name":"lod1","mesh":1},{"name":"lod1.001","mesh":1},{"name":"lod2_misc","mesh":2}"#,
        );
        let model = super::compile(
            &glb,
            None,
            &[],
            VehicleKind::Car,
            &[],
            Some(&[15.0, 40.0]),
            &mut ImageCompiler::default(),
        )
        .unwrap();
        let b = &model.bytes;
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 10);
        assert_eq!((u16_at(b, 8), u16_at(b, 10)), (48, 72), "the full mesh: six boxes");
        assert_eq!(b[32], 2, "levels");
        // lod1: the chassis's and misc_a's two triangles (four corners each), the wheels in full.
        let lod1_size = 8 + 40 * VERTEX + 52 * 8;
        let lod1 = b.len() - lod1_size - (8 + 39 * VERTEX + 51 * 8);
        assert_eq!(
            (u16_at(b, lod1), u16_at(b, lod1 + 2), f32_at(b, lod1 + 4)),
            (40, 52, 15.0)
        );
        let frame_of = |level: usize, vertices: usize, t: usize| b[level + 8 + vertices * VERTEX + t * 8 + 6];
        assert_eq!(frame_of(lod1, 40, 0), 0, "the chassis first");
        assert_eq!(frame_of(lod1, 40, 2), 1, "then wheel_lf");
        assert_eq!(frame_of(lod1, 40, 50), 5, "misc_a last");
        // lod2: misc_a draws its own level, the chassis the one before.
        let lod2 = lod1 + lod1_size;
        assert_eq!(
            (u16_at(b, lod2), u16_at(b, lod2 + 2), f32_at(b, lod2 + 4)),
            (39, 51, 40.0)
        );
        assert_eq!(frame_of(lod2, 39, 1), 0);
        assert_eq!(frame_of(lod2, 39, 50), 5);
        assert_eq!(b.len(), lod2 + 8 + 39 * VERTEX + 51 * 8);
        // The collision and the reach are the full mesh's.
        let full = compile(&leveled_car("", "", ""), None, &[], VehicleKind::Car, &[]).unwrap();
        assert_eq!(model.reach, full.reach);
        assert_eq!(full.bytes[32], 0);
    }

    #[test]
    fn a_level_on_a_wheel_a_point_or_no_frame_or_not_coarser_refuses_the_model() {
        let refused = |glb: Vec<u8>, what: &str| {
            let err = compile(&glb, None, &[], VehicleKind::Car, &[]).unwrap_err();
            assert!(err.contains(what), "{err}");
        };
        refused(
            leveled_car("6", "", r#",{"name":"lod1","mesh":0}"#),
            "lod1 has 72 triangles, not fewer than the 72",
        );
        refused(
            leveled_car("6,7", "", r#",{"name":"lod1","mesh":1},{"name":"lod1.001","mesh":2}"#),
            "'chassis' has more than one lod1 node",
        );
        refused(leveled_car("6", "", r#",{"name":"lod2","mesh":1}"#), "lod2 needs lod1");
        refused(leveled_car("6", "", r#",{"name":"lod1"}"#), "has no mesh");
        let glb = car(
            &format!(r#"{{"name":"chassis","mesh":0}},{WHEELS},{{"name":"lod1","mesh":0}}"#),
            "0,1,2,3,4,5",
            "color1",
        );
        refused(glb, "must hang on the frame whose mesh it draws at lod1");
        let glb = car(
            &format!(
                r#"{{"name":"chassis","mesh":0,"children":[5]}},{WHEELS},{{"name":"ped_frontseat","children":[6]}},{{"name":"lod1","mesh":0}}"#
            ),
            "0,1,2,3,4",
            "color1",
        );
        refused(glb, "'ped_frontseat' is a point of the vehicle");
        let glb = car(
            r#"{"name":"chassis","mesh":0},{"name":"wheel_lf","mesh":0,"children":[5]},{"name":"wheel_rf","mesh":0},
            {"name":"wheel_lb","mesh":0},{"name":"wheel_rb","mesh":0},{"name":"lod1","mesh":0}"#,
            "0,1,2,3,4",
            "color1",
        );
        refused(glb, "wheels draw their full mesh at every level of detail");
    }

    #[test]
    fn a_damageable_part_hangs_its_looks_on_its_frame() {
        let glb = car(
            &format!(
                r#"{{"name":"chassis","mesh":0}},{WHEELS},{{"name":"door_lf","children":[6,7]}},
                {{"name":"door_lf_ok","mesh":0}},{{"name":"door_lf_dam","mesh":0}}"#
            ),
            "0,1,2,3,4,5",
            "glass",
        );
        let model = compile(&glb, None, &[], VehicleKind::Car, &[]).unwrap();
        assert_eq!(model.bytes[12], 8);
        assert_eq!(
            u16_at(&model.bytes, 14),
            2,
            "a sphere each in the chassis and the intact door, none in the damaged door"
        );
    }

    #[test]
    fn frames_within_the_triangle_limit_each_but_over_it_together_are_refused() {
        // One triangle repeated 13200 times on each of five frames: 66000 in all. The glb brings its normals and
        // tangents: MikkTSpace takes time with the square of the triangles around a vertex.
        let mut bin = Vec::new();
        [[0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
            .iter()
            .chain(&[[0f32, 0.0, 1.0]; 3])
            .flatten()
            .chain([[1f32, 0.0, 0.0, 1.0]; 3].iter().flatten())
            .for_each(|f| bin.extend_from_slice(&f.to_le_bytes()));
        for _ in 0..13200 {
            [0u16, 1, 2]
                .iter()
                .for_each(|i| bin.extend_from_slice(&i.to_le_bytes()));
        }
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1,2,3,4]}}],
            "nodes":[{{"name":"chassis","mesh":0}},{{"name":"wheel_lf","mesh":0}},{{"name":"wheel_rf","mesh":0}},
                     {{"name":"wheel_lb","mesh":0}},{{"name":"wheel_rb","mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TANGENT":2}},"indices":3}}]}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"}},
                         {{"bufferView":2,"componentType":5126,"count":3,"type":"VEC4"}},
                         {{"bufferView":3,"componentType":5123,"count":39600,"type":"SCALAR"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":36}},
                           {{"buffer":0,"byteOffset":72,"byteLength":48}},
                           {{"buffer":0,"byteOffset":120,"byteLength":79200}}],
            "buffers":[{{"byteLength":{}}}]}}"#,
            bin.len()
        );
        assert!(
            compile(&glb(&json, &bin), None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("over 65535 triangles")
        );
    }

    #[test]
    fn a_vehicle_past_its_extent_or_with_a_far_collision_is_refused() {
        let far = car(
            &format!(r#"{{"name":"chassis","mesh":0,"translation":[0,0,40]}},{WHEELS}"#),
            "0,1,2,3,4",
            "",
        );
        assert!(
            compile(&far, None, &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("32 m")
        );
        let col = col3(&[([0.0, 0.0, 30.0], 4.0)], &[]);
        assert!(
            compile(&plain_car(""), Some(&col), &[], VehicleKind::Car, &[])
                .unwrap_err()
                .contains("collision reaches")
        );
        let col = col3(&[([0.0, 0.0, 0.0], 2.0)], &[]);
        let model = compile(&plain_car(""), Some(&col), &[], VehicleKind::Car, &[]).unwrap();
        assert_eq!(
            (u16_at(&model.bytes, 14), u16_at(&model.bytes, 16)),
            (1, 0),
            "the col file's sphere only"
        );
    }

    #[test]
    fn a_vehicle_without_a_col_file_collides_by_spheres_that_fill_its_parts() {
        // glTF scale (2, 0.5, 4) is 2 m across, 4 m long and 0.5 m high in game axes.
        let long = car(
            &format!(r#"{{"name":"chassis","mesh":0,"translation":[0,0.5,0],"scale":[2,0.5,4]}},{WHEELS}"#),
            "0,1,2,3,4",
            "",
        );
        let model = compile(&long, None, &[], VehicleKind::Car, &[]).unwrap();
        let b = &model.bytes;
        let count = usize::from(u16_at(b, 14));
        assert_eq!((count, u16_at(b, 16)), (4 * 8, 0));
        let at = spheres_at(b);
        let spheres: Vec<([f32; 3], f32)> = (0..count)
            .map(|i| {
                let s = at + i * 20;
                ([0, 1, 2].map(|k| f32_at(b, s + 4 * k)), f32_at(b, s + 12))
            })
            .collect();
        let reach = |k: usize, sign: f32| spheres.iter().map(|(c, r)| sign * c[k] + r).fold(f32::MIN, f32::max);
        // Flush with the part on every side: x in -1..1, y in -2..2, z in 0.25..0.75.
        for (k, lo, hi) in [(0, -1.0, 1.0), (1, -2.0, 2.0), (2, 0.25, 0.75)] {
            assert!(
                (reach(k, -1.0) + lo).abs() < 1e-4 && (reach(k, 1.0) - hi).abs() < 1e-4,
                "axis {k}"
            );
        }
    }

    #[test]
    fn a_thin_body_s_spheres_stand_on_its_bottom() {
        // 0.1 m high, the least radius 0.25 m: the spheres stick out upward, never below 0.45 m.
        let thin = car(
            &format!(r#"{{"name":"chassis","mesh":0,"translation":[0,0.5,0],"scale":[1,0.1,1]}},{WHEELS}"#),
            "0,1,2,3,4",
            "",
        );
        let model = compile(&thin, None, &[], VehicleKind::Car, &[]).unwrap();
        let b = &model.bytes;
        let at = spheres_at(b);
        for i in 0..usize::from(u16_at(b, 14)) {
            let (z, r) = (f32_at(b, at + i * 20 + 8), f32_at(b, at + i * 20 + 12));
            assert!((z - r - 0.45).abs() < 1e-4, "sphere {i}: bottom at {}", z - r);
        }
    }

    #[test]
    fn a_thin_part_at_the_edge_of_the_extent_keeps_its_spheres_within_it() {
        // 0.1 m thin across x, its middle at x 31.9: a sphere of the least radius would reach 32.15 m.
        let edge = car(
            &format!(r#"{{"name":"chassis","mesh":0,"translation":[31.9,0.5,0],"scale":[0.1,1,1]}},{WHEELS}"#),
            "0,1,2,3,4",
            "",
        );
        let model = compile(&edge, None, &[], VehicleKind::Car, &[]).unwrap();
        assert!(u16_at(&model.bytes, 14) > 0);
        // Flat on the edge itself.
        let flat = car(
            &format!(r#"{{"name":"chassis","mesh":0,"translation":[32,0.5,0],"scale":[0,1,1]}},{WHEELS}"#),
            "0,1,2,3,4",
            "",
        );
        let model = compile(&flat, None, &[], VehicleKind::Car, &[]).unwrap();
        assert!(u16_at(&model.bytes, 14) > 0);
    }

    #[test]
    fn a_model_needs_the_parts_its_base_moves_or_uses() {
        let turret = ["misc_a", "misc_b", "misc_c"];
        let err = compile(&plain_car(""), None, &[], VehicleKind::Car, &turret).unwrap_err();
        assert!(err.contains("'misc_a'"), "{err}");
        let with = car(
            &format!(
                r#"{{"name":"chassis","mesh":0,"translation":[0,0.5,0]}},{WHEELS},{{"name":"misc_a","mesh":0}},
                {{"name":"misc_b"}},{{"name":"misc_c"}}"#
            ),
            "0,1,2,3,4,5,6,7",
            "",
        );
        assert!(compile(&with, None, &[], VehicleKind::Car, &turret).is_ok());
    }

    #[test]
    fn a_vehicle_col_file_needs_spheres_and_at_most_128() {
        let boxes = col3(&[], &[([-1.0, -2.0, 0.0], [1.0, 2.0, 1.0])]);
        let err = compile(&plain_car(""), Some(&boxes), &[], VehicleKind::Car, &[]).unwrap_err();
        assert!(err.contains("spheres"), "{err}");
        let many: Vec<([f32; 3], f32)> = (0..129).map(|i| ([0.0, i as f32 * 0.1, 0.5], 0.5)).collect();
        let err = compile(&plain_car(""), Some(&col3(&many, &[])), &[], VehicleKind::Car, &[]).unwrap_err();
        assert!(err.contains("128 spheres"), "{err}");
    }
}
