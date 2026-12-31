//! World packets: time, weather, pickups, objects, actors, effects and world elements (docs/protocol/world.md).

use super::*;

/// `ColshapeShape.form`.
pub const COLSHAPE_SPHERE: u8 = 0;

pub const COLSHAPE_CYLINDER: u8 = 1;

pub const COLSHAPE_BOX: u8 = 2;

pub const COLSHAPE_POLYGON: u8 = 3;

/// The largest radius and height of a colshape, m: twice the world's half extent.
pub const COLSHAPE_MAX_SIZE: f32 = 12_000.0;

/// The most points a polygon colshape has.
pub const COLSHAPE_MAX_POINTS: usize = 256;

/// The most points of a polygon one `ColshapeShape` or `EntityEdit` carries: a longer list goes in parts.
pub const COLSHAPE_PART_POINTS: usize = 128;

/// `BuildingRemoval.model` of a removal that matches every model in its sphere.
pub const BUILDING_ANY_MODEL: i32 = -1;

/// Model ids a building may have: the game's model table.
pub const MAX_BUILDING_MODEL: i32 = 19_999;

/// The largest radius of a building removal, m.
pub const MAX_BUILDING_REMOVAL_RADIUS: f32 = 1000.0;

/// The largest radius of a removal of every model, m: one record must not empty a district.
pub const MAX_ANY_MODEL_REMOVAL_RADIUS: f32 = 250.0;

/// The lowest sea level a resource may set, m.
pub const MIN_SEA_LEVEL: f32 = -100.0;

/// The highest sea level a resource may set, m: the game keeps the water of interiors, above 950, apart from the sea.
pub const MAX_SEA_LEVEL: f32 = 900.0;

/// The shortest draw distance a resource may give a model, m.
pub const MIN_MODEL_DRAW_DISTANCE: f32 = 1.0;

/// The longest draw distance a resource may give a model, m.
pub const MAX_MODEL_DRAW_DISTANCE: f32 = 750.0;

/// `ModelDrawDistances` distance of a model that draws as far as the game's own value says.
pub const GAME_DRAW_DISTANCE: f32 = 0.0;

/// Models with a draw distance at a time: their `ModelDrawDistances` parts fit the reliable lane of a newcomer.
pub const MAX_MODEL_DRAW_DISTANCES: usize = 1024;

/// One `ModelDrawDistances` entry: the model and its distance.
pub const MODEL_DRAW_DISTANCE_ENTRY_LEN: usize = 2 + 4;

pub const MODEL_DRAW_DISTANCES_PER_PACKET: usize = 128;

pub const MODEL_DRAW_DISTANCES_BODY_LEN: usize = MODEL_DRAW_DISTANCES_PER_PACKET * MODEL_DRAW_DISTANCE_ENTRY_LEN;

/// The last hour of the day a timed model may come on at.
pub const MAX_MODEL_HOUR_ON: u8 = 23;

/// The last hour of the day a timed model may go off at: 24 is the end of the day.
pub const MAX_MODEL_HOUR_OFF: u8 = 24;

/// `ModelHours` hours, both of them, of a model that keeps its own.
pub const GAME_MODEL_HOURS: u8 = 0xFF;

/// Hours a resource set at a time, over every model and resource: the `ModelHours` parts of the models they cover fit
/// the reliable lane of a newcomer.
pub const MAX_MODEL_HOURS: usize = 1024;

/// One `ModelHours` entry: the model and its hours on and off.
pub const MODEL_HOURS_ENTRY_LEN: usize = 2 + 1 + 1;

pub const MODEL_HOURS_PER_PACKET: usize = 128;

pub const MODEL_HOURS_BODY_LEN: usize = MODEL_HOURS_PER_PACKET * MODEL_HOURS_ENTRY_LEN;

/// The physical properties of a game object model a resource may set (ADR 0109), in their wire order, each with its
/// range: mass (kg), turn mass, air resistance (the share of speed kept each step), elasticity, submerged (the percentage
/// under water when it floats), uproot limit, damage multiplier.
pub const MODEL_PHYSICS_PROPERTIES: [(&str, std::ops::RangeInclusive<f32>); MODEL_PHYSICS_VALUES] = [
    ("mass", 1.0..=90_000.0),
    ("turn_mass", 0.001..=1_000_000.0),
    ("air_resistance", 0.0..=1.0),
    ("elasticity", 0.0..=1.0),
    ("submerged", 1.0..=1000.0),
    ("uproot_limit", 0.0..=100_000.0),
    ("damage_multiplier", 0.0..=100.0),
];

/// The numeric properties of `ModelPhysics`; the index of `mass` among them is `MODEL_PHYSICS_MASS`.
pub const MODEL_PHYSICS_VALUES: usize = 7;

pub const MODEL_PHYSICS_MASS: usize = 0;

/// The `ModelPhysics` bit of `fixed` among the bits of the values set.
pub const MODEL_PHYSICS_FIXED: u8 = 0x80;

/// Physical properties resources set at a time, over every model and resource: the `ModelPhysics` parts of the models
/// they cover fit the reliable lane of a newcomer.
pub const MAX_MODEL_PHYSICS: usize = 1024;

/// One `ModelPhysics` entry: the model, the bits of the properties set and a value for each.
pub const MODEL_PHYSICS_ENTRY_LEN: usize = 2 + 1 + MODEL_PHYSICS_VALUES * 4;

pub const MODEL_PHYSICS_PER_PACKET: usize = 32;

pub const MODEL_PHYSICS_BODY_LEN: usize = MODEL_PHYSICS_PER_PACKET * MODEL_PHYSICS_ENTRY_LEN;

/// Physical properties a resource gives a game object model (ADR 0109). A property left out keeps the game's value; the
/// default keeps every one.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ModelPhysics {
    /// The values of `MODEL_PHYSICS_PROPERTIES`, in its order.
    pub values: [Option<f32>; MODEL_PHYSICS_VALUES],
    /// The objects stay where they stand whatever hits them; such a model takes no mass.
    pub fixed: bool,
}

impl ModelPhysics {
    /// The first property out of its range, by name with its value.
    pub fn out_of_range(&self) -> Option<(&'static str, f32)> {
        self.values
            .iter()
            .zip(MODEL_PHYSICS_PROPERTIES.iter())
            .find_map(|(value, (name, range))| value.filter(|v| !range.contains(v)).map(|v| (*name, v)))
    }

    /// Whether the model is fixed and has a mass too, which a fixed model does not take.
    pub fn fixed_with_mass(&self) -> bool {
        self.fixed && self.values[MODEL_PHYSICS_MASS].is_some()
    }

    fn bits(&self) -> u8 {
        let set = self
            .values
            .iter()
            .enumerate()
            .filter(|(_, v)| v.is_some())
            .fold(0u8, |bits, (i, _)| bits | 1 << i);
        if self.fixed { set | MODEL_PHYSICS_FIXED } else { set }
    }
}

/// The largest change of a surface's tyre grip in full rain, in hundredths either way.
pub const MAX_SURFACE_WET_GRIP: i8 = 100;

/// `adhesion` of `SurfaceProperties`, by index: how the surface slides against others, tyres included.
pub const SURFACE_ADHESIONS: [&str; 6] = ["rubber", "hard", "road", "loose", "sand", "wet"];

/// `skidmarks` of `SurfaceProperties`, by index: the marks tyres leave.
pub const SURFACE_SKIDMARKS: [&str; 3] = ["normal", "mud", "sand"];

/// `bullet_effect` of `SurfaceProperties`, by index: what a bullet throws up where it hits; `none` leaves no hole or
/// debris either.
pub const SURFACE_BULLET_EFFECTS: [&str; 5] = ["none", "sparks", "sand", "wood", "dust"];

/// The switches of `SurfaceProperties`, in their order there and in the `SurfaceProperties` bits after the four values.
pub const SURFACE_SWITCHES: [&str; SURFACE_SWITCH_COUNT] = ["shoot_through", "see_through", "steep_slope", "climbable"];

pub const SURFACE_SWITCH_COUNT: usize = 4;

// The bits of `SurfaceProperties.set`: the four values, then the switches.
const SURFACE_SET_WET_GRIP: u8 = 1 << 0;
const SURFACE_SET_ADHESION: u8 = 1 << 1;
const SURFACE_SET_SKIDMARKS: u8 = 1 << 2;
const SURFACE_SET_BULLET_EFFECT: u8 = 1 << 3;
const SURFACE_SET_FIRST_SWITCH: usize = 4;

/// Surface properties resources set at a time, over every surface and resource.
pub const MAX_SURFACE_PROPERTIES: usize = 1024;

/// One `SurfaceProperties` entry: the surface, the bits of the properties set, wet grip, adhesion, skidmarks, bullet
/// effect and the switches.
pub const SURFACE_PROPERTIES_ENTRY_LEN: usize = 1 + 1 + 5;

/// Entries of a `SurfaceProperties` part: every surface of the game fits three.
pub const SURFACE_PROPERTIES_PER_PACKET: usize = 64;

pub const SURFACE_PROPERTIES_BODY_LEN: usize = SURFACE_PROPERTIES_PER_PACKET * SURFACE_PROPERTIES_ENTRY_LEN;

/// Properties a resource gives a game surface (ADR 0110), in the units of the wire. A property left out keeps the game's
/// value; the default keeps every one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SurfaceProperties {
    /// How much the tyre grip changes in full rain, in hundredths: within `MAX_SURFACE_WET_GRIP` either way.
    pub wet_grip: Option<i8>,
    /// An index of `SURFACE_ADHESIONS`.
    pub adhesion: Option<u8>,
    /// An index of `SURFACE_SKIDMARKS`.
    pub skidmarks: Option<u8>,
    /// An index of `SURFACE_BULLET_EFFECTS`.
    pub bullet_effect: Option<u8>,
    /// The values of `SURFACE_SWITCHES`, in its order.
    pub switches: [Option<bool>; SURFACE_SWITCH_COUNT],
}

impl SurfaceProperties {
    /// Whether every value set is one the game takes.
    pub fn in_range(&self) -> bool {
        self.wet_grip
            .is_none_or(|g| g.unsigned_abs() <= MAX_SURFACE_WET_GRIP.unsigned_abs())
            && self.adhesion.is_none_or(|a| usize::from(a) < SURFACE_ADHESIONS.len())
            && self.skidmarks.is_none_or(|s| usize::from(s) < SURFACE_SKIDMARKS.len())
            && self
                .bullet_effect
                .is_none_or(|b| usize::from(b) < SURFACE_BULLET_EFFECTS.len())
    }

    fn set_bits(&self) -> u8 {
        let values = [
            (self.wet_grip.is_some(), SURFACE_SET_WET_GRIP),
            (self.adhesion.is_some(), SURFACE_SET_ADHESION),
            (self.skidmarks.is_some(), SURFACE_SET_SKIDMARKS),
            (self.bullet_effect.is_some(), SURFACE_SET_BULLET_EFFECT),
        ];
        let set = values
            .iter()
            .filter(|(set, _)| *set)
            .fold(0, |bits, (_, bit)| bits | bit);
        self.switches
            .iter()
            .enumerate()
            .filter(|(_, s)| s.is_some())
            .fold(set, |bits, (i, _)| bits | 1 << (SURFACE_SET_FIRST_SWITCH + i))
    }

    // One entry after its surface byte, or None when it is not one the server writes: a value out of range, a value or
    // a switch of a property left out that is not zero, a bit past the switches.
    fn read(e: &[u8]) -> Option<SurfaceProperties> {
        let set = e[0];
        let switches_byte = e[5];
        if switches_byte >> SURFACE_SWITCH_COUNT != 0 {
            return None;
        }
        let mut switches = [None; SURFACE_SWITCH_COUNT];
        for (i, switch) in switches.iter_mut().enumerate() {
            let on = switches_byte & 1 << i != 0;
            if set & 1 << (SURFACE_SET_FIRST_SWITCH + i) != 0 {
                *switch = Some(on);
            } else if on {
                return None;
            }
        }
        let bytes = [
            (SURFACE_SET_WET_GRIP, e[1]),
            (SURFACE_SET_ADHESION, e[2]),
            (SURFACE_SET_SKIDMARKS, e[3]),
            (SURFACE_SET_BULLET_EFFECT, e[4]),
        ];
        if bytes.iter().any(|&(bit, byte)| set & bit == 0 && byte != 0) {
            return None;
        }
        let value = |bit: u8, byte: u8| (set & bit != 0).then_some(byte);
        let properties = SurfaceProperties {
            wet_grip: value(SURFACE_SET_WET_GRIP, e[1]).map(|b| b as i8),
            adhesion: value(SURFACE_SET_ADHESION, e[2]),
            skidmarks: value(SURFACE_SET_SKIDMARKS, e[3]),
            bullet_effect: value(SURFACE_SET_BULLET_EFFECT, e[4]),
            switches,
        };
        properties.in_range().then_some(properties)
    }
}

/// Writes one `SurfaceProperties` entry; the default `properties` give the surface the game's back.
pub fn put_surface_properties_entry(out: &mut Vec<u8>, surface: u8, properties: &SurfaceProperties) {
    out.push(surface);
    out.push(properties.set_bits());
    out.push(properties.wet_grip.unwrap_or(0) as u8);
    out.push(properties.adhesion.unwrap_or(0));
    out.push(properties.skidmarks.unwrap_or(0));
    out.push(properties.bullet_effect.unwrap_or(0));
    let switches = properties
        .switches
        .iter()
        .enumerate()
        .filter(|(_, s)| **s == Some(true))
        .fold(0u8, |bits, (i, _)| bits | 1 << i);
    out.push(switches);
}

/// The entries of a `SurfaceProperties` body the decoder accepted, as (surface, properties).
pub fn surface_properties_entries(
    count: u8,
    entries: &[u8; SURFACE_PROPERTIES_BODY_LEN],
) -> Vec<(u8, SurfaceProperties)> {
    entries[..usize::from(count) * SURFACE_PROPERTIES_ENTRY_LEN]
        .chunks(SURFACE_PROPERTIES_ENTRY_LEN)
        .filter_map(|e| SurfaceProperties::read(&e[1..]).map(|p| (e[0], p)))
        .collect()
}

/// `EntityTextures.kind`.
pub const ENTITY_VEHICLE: u8 = 0;

pub const ENTITY_PLAYER: u8 = 1;

pub const ENTITY_ACTOR: u8 = 2;

pub const ENTITY_OBJECT: u8 = 3;

/// Textures one vehicle, player, actor or object holds at most (ADR 0087).
pub const MAX_ENTITY_TEXTURES: usize = 16;

/// Effects one vehicle, player, actor or object holds at most (ADR 0107).
pub const MAX_ENTITY_EFFECTS: usize = 16;

/// `EntityTextures` entry target: a texture of a game model by its name.
pub const TEXTURE_TARGET_NAME: u8 = 0;

/// A material of a resource model, by its name.
pub const TEXTURE_TARGET_MATERIAL: u8 = 1;

/// The livery of a vehicle's body.
pub const TEXTURE_TARGET_PAINTJOB: u8 = 2;

/// Material slots a resource model has at most.
pub const MAX_MODEL_MATERIALS: u8 = 8;

/// One `EntityTextures` entry: the image number, the target, a reserved byte and the texture or material name.
pub const ENTITY_TEXTURE_ENTRY_LEN: usize = 4 + TEXTURE_NAME_LEN;

pub const ENTITY_TEXTURES_BODY_LEN: usize = MAX_ENTITY_TEXTURES * ENTITY_TEXTURE_ENTRY_LEN;

/// Clips of the game one player or actor plays a resource's clip in place of at most (ADR 0088).
pub const MAX_ANIMATION_REPLACEMENTS: usize = 24;

/// Bytes of a game animation block name, NUL-padded: the game keeps block names in 16 bytes.
pub const GAME_ANIM_BLOCK_LEN: usize = 16;

/// Bytes of a clip name, NUL-padded: an IFP file keeps clip names in 24 bytes.
pub const GAME_ANIM_CLIP_LEN: usize = 24;

/// One `AnimationReplacements` entry: the game's block and clip, the block number and the clip's index in that block.
pub const ANIMATION_REPLACEMENT_ENTRY_LEN: usize = GAME_ANIM_BLOCK_LEN + GAME_ANIM_CLIP_LEN + 4;

pub const ANIMATION_REPLACEMENTS_BODY_LEN: usize = MAX_ANIMATION_REPLACEMENTS * ANIMATION_REPLACEMENT_ENTRY_LEN;

const PKT_PICKUP_SYNC: u8 = 0x12;

const PKT_PICKUP_TOUCH: u8 = 0x13;

const PKT_SET_TIME: u8 = 0x21;

const PKT_SET_WEATHER: u8 = 0x22;

const PKT_RUN_CLOCK: u8 = 0x23;

const PKT_GARAGE_DOORS: u8 = 0x51;

const PKT_OBJECT_STATE: u8 = 0x8A;

const PKT_COLSHAPE_SHAPE: u8 = 0x95;

const PKT_BUILDING_REMOVAL: u8 = 0xAB;

const PKT_WATER_LEVEL: u8 = 0xAC;
const PKT_WATER_APPLIED: u8 = 0xAD;

const PKT_WORLD_GRAVITY: u8 = 0xBD;

const PKT_WORLD_PROPERTIES: u8 = 0xDD;

/// `WorldProperties.properties`: cars drive on water.
pub const WORLD_PROPERTY_CARS_ON_WATER: u8 = 1 << 0;
/// `WorldProperties.properties`: a car with a driver flies like a plane.
pub const WORLD_PROPERTY_FLYING_CARS: u8 = 1 << 1;
/// `WorldProperties.properties`: a bicycle hops five times as hard.
pub const WORLD_PROPERTY_HIGH_BUNNY_HOP: u8 = 1 << 2;
/// `WorldProperties.properties`: a player on foot jumps as fast as the game lets a body climb.
pub const WORLD_PROPERTY_HIGH_JUMP: u8 = 1 << 3;
/// Every world property.
pub const WORLD_PROPERTIES: u8 = WORLD_PROPERTY_CARS_ON_WATER
    | WORLD_PROPERTY_FLYING_CARS
    | WORLD_PROPERTY_HIGH_BUNNY_HOP
    | WORLD_PROPERTY_HIGH_JUMP;

const PKT_WORLD_CEILINGS: u8 = 0xDE;

/// `WorldCeilings.set`: the packet carries a jetpack ceiling.
const CEILING_JETPACK: u8 = 1 << 0;
/// `WorldCeilings.set`: the packet carries an aircraft ceiling.
const CEILING_AIRCRAFT: u8 = 1 << 1;
/// The highest flight ceiling, m: far enough below the top of the world for what flies on past it.
pub const MAX_CEILING: f32 = 3000.0;

/// How high the jetpacks and the aircraft of a world scope fly, each None for the game's own ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Ceilings {
    /// Meters above the ground.
    pub jetpack: Option<f32>,
    /// The height in the world, m.
    pub aircraft: Option<f32>,
}

/// Whether every ceiling set is one the client applies.
pub fn ceilings_ok(c: &Ceilings) -> bool {
    [c.jetpack, c.aircraft]
        .into_iter()
        .flatten()
        .all(|m| (0.0..=MAX_CEILING).contains(&m))
}

const PKT_WORLD_GAME_SPEED: u8 = 0xDF;

/// The game's own speed: a second of game time a second.
pub const GAME_SPEED: f32 = 1.0;
/// The slowest and the fastest game a world scope may have. At the fastest a client at 50 FPS takes the longest step the
/// game takes at 17 FPS.
pub const MIN_GAME_SPEED: f32 = 0.1;
pub const MAX_GAME_SPEED: f32 = 3.0;

/// Whether `speed` is one the client applies.
pub fn game_speed_ok(speed: f32) -> bool {
    (MIN_GAME_SPEED..=MAX_GAME_SPEED).contains(&speed)
}

const PKT_TRAFFIC_LIGHTS: u8 = 0xE0;

/// The traffic light cycle, ms: a phase is below it.
pub const TRAFFIC_CYCLE_MS: u16 = 32_768;

// In all three fields: the lights show the cycle at the packet's phase.
const TRAFFIC_LIGHT_CYCLE: u8 = 5;

/// What the traffic lights for one way show. The discriminants are the wire codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TrafficLight {
    Green = 0,
    Yellow = 1,
    Red = 2,
    Off = 3,
    BlinkingYellow = 4,
}

impl TrafficLight {
    fn from_wire(code: u8) -> Option<Self> {
        [Self::Green, Self::Yellow, Self::Red, Self::Off, Self::BlinkingYellow]
            .into_iter()
            .find(|&l| l as u8 == code)
    }
}

/// What the pedestrian lights show. The discriminants are the wire codes, those of `TrafficLight` for green, red and off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PedestrianLight {
    Walk = 0,
    Stop = 2,
    Off = 3,
}

impl PedestrianLight {
    fn from_wire(code: u8) -> Option<Self> {
        [Self::Walk, Self::Stop, Self::Off]
            .into_iter()
            .find(|&l| l as u8 == code)
    }
}

/// How the traffic lights of a world scope work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrafficLights {
    /// The server's cycle, the same in every scope.
    Cycle,
    /// The same lights until they are set again.
    Fixed {
        north_south: TrafficLight,
        east_west: TrafficLight,
        pedestrians: PedestrianLight,
    },
}

const PKT_MODEL_DRAW_DISTANCES: u8 = 0xB6;

const PKT_MODEL_HOURS: u8 = 0xC2;

const PKT_MODEL_PHYSICS: u8 = 0xC8;

const PKT_SURFACE_PROPERTIES: u8 = 0xC9;

const PKT_ENTITY_TEXTURES: u8 = 0xB9;

const PKT_ENTITY_EFFECTS: u8 = 0xCD;

const PKT_ANIMATION_REPLACEMENTS: u8 = 0xBC;

const PKT_PLAYER_WAYPOINT: u8 = 0x9D;

const PKT_SET_WAYPOINT: u8 = 0x9E;

const PKT_ACTOR_STATE: u8 = 0xA8;

const PKT_EFFECT_STATE: u8 = 0xAE;

const PKT_WORLD_WEAPON_STATE: u8 = 0xD5;

const PKT_LABEL_3D: u8 = 0x66;

const PKT_CHECKPOINT: u8 = 0x67;

const PKT_BLIP: u8 = 0x68;

const PKT_GANG_ZONE: u8 = 0x71;

const PKT_WORLD_MARKER: u8 = 0xBF;

/// Highest weather id: the weather type runs 0..=22 and the client indexes its timecycle table by it, so a higher id
/// would read out of bounds. Rejected before relay.
pub const MAX_WEATHER: u8 = 22;

/// Bounds for an absolute `SetTime`: SA DE's clock is `hours 0..=23`, `minutes 0..=59`. The native clock
/// setter normalizes rollover, but the facade keeps a clean contract and rejects out-of-range before relay.
pub const MAX_TIME_HOURS: u8 = 23;

pub const MAX_TIME_MINUTES: u8 = 59;

/// Game-minute duration bounds for the running clock, real ms. 1000 = the classic rate (a 24-real-minute day); the
/// bounds keep the clock from spinning absurdly fast or stalling. Rejected before relay.
pub const DEFAULT_MINUTE_MS: u32 = 1000;

pub const MIN_MINUTE_MS: u32 = 10;

pub const MAX_MINUTE_MS: u32 = 3_600_000;

/// Native garage slots: a garage id is `0..GARAGE_COUNT`, bit `id` of a garage door mask. Mirrored by the C++ codec,
/// whose decode rejects a mask with a bit at or above it.
pub const GARAGE_COUNT: u32 = 50;

/// `SetWeaponAmmo.clip` sentinel: "clip not specified" — the client then only keeps its own
/// `clip <= total` clamp. An explicit clip must stay below it (facade-validated).
pub const AMMO_CLIP_UNSET: u16 = 0xFFFF;

/// Fixed sizes of the gamemode primitive text fields, zero-padded.
pub const LABEL_TEXT_LEN: usize = 256;

/// What a label or blip follows.
pub const ATTACH_NONE: u8 = 0;

pub const ATTACH_PLAYER: u8 = 1;

/// An object may also follow an object.
pub const ATTACH_OBJECT: u8 = 3;

/// A sound may also follow an actor.
pub const ATTACH_ACTOR: u8 = 4;

/// `ObjectState` bounds: an offset from the parent, a rotation in degrees and a movement's time.
pub const MAX_OBJECT_OFFSET: f32 = 1000.0;

pub const MAX_OBJECT_ROTATION: f32 = 3600.0;

pub const MAX_OBJECT_MOVE_MS: u32 = 3_600_000;

/// `ObjectState.bone`: 0 is the player's root, 1..=MAX_OBJECT_BONE a body bone.
pub const MAX_OBJECT_BONE: u8 = 17;

/// The satchel charge's model. The game drops a satchel stuck to an object without collision, and a client drops an
/// object of this model from a parent object the same way: one hangs on no object.
pub const SATCHEL_OBJECT_MODEL: u16 = 363;

/// `ObjectState.scale` bounds, times the model's size.
pub const MIN_OBJECT_SCALE: f32 = 0.1;

pub const MAX_OBJECT_SCALE: f32 = 10.0;

/// The largest collision sphere an `ObjectState` model reaches at its `scale`, meters: that of the largest object model at
/// its own size, which every client places.
pub const MAX_OBJECT_RADIUS: f32 = 927.5;

pub fn object_scale_ok(scale: f32) -> bool {
    (MIN_OBJECT_SCALE..=MAX_OBJECT_SCALE).contains(&scale)
}

/// The most material slots an `ObjectState` changes.
pub const MAX_OBJECT_MATERIALS: usize = 16;

/// The highest material slot of a model an `ObjectState` names.
pub const MAX_OBJECT_MATERIAL_SLOT: u8 = 15;

/// Model ids an object or its material source may have: the game's model table.
pub const MAX_OBJECT_MODEL: u16 = 19_999;

/// `ObjectMaterial` flags on the wire: which of its parts it has.
const OBJECT_MATERIAL_COLOR: u8 = 1;
const OBJECT_MATERIAL_SOURCE: u8 = 2;

/// A material slot an object wears differently from its model: a color over the slot's material, the material of a
/// slot of another model, or both, the color then over that material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectMaterial {
    pub slot: u8,
    pub color: Option<u32>,        // 0xRRGGBB
    pub source: Option<(u16, u8)>, // a model and its slot
}

impl ObjectMaterial {
    pub fn is_valid(&self) -> bool {
        self.slot <= MAX_OBJECT_MATERIAL_SLOT
            && (self.color.is_some() || self.source.is_some())
            && self.color.is_none_or(|c| c <= 0xFF_FFFF)
            && self
                .source
                .is_none_or(|(model, slot)| (1..=MAX_OBJECT_MODEL).contains(&model) && slot <= MAX_OBJECT_MATERIAL_SLOT)
    }
}

/// Whether `materials` can go on the wire: valid, at most `MAX_OBJECT_MATERIALS`, by ascending slot without repeats.
pub fn object_materials_ok(materials: &[ObjectMaterial]) -> bool {
    materials.len() <= MAX_OBJECT_MATERIALS
        && materials.iter().all(ObjectMaterial::is_valid)
        && materials.windows(2).all(|w| w[0].slot < w[1].slot)
}

pub const MAX_LABEL_DRAW_DISTANCE: f32 = 300.0;

pub const MAX_CHECKPOINT_RADIUS: f32 = 100.0;

pub const CHECKPOINT_NORMAL: u8 = 0;

pub const CHECKPOINT_RACE: u8 = 1;

pub const CHECKPOINT_RACE_FINISH: u8 = 2;

pub const CHECKPOINT_AIR: u8 = 3;

pub const CHECKPOINT_AIR_FINISH: u8 = 4;

/// `WorldMarker.kind`: a cylinder standing on the ground or the water.
pub const WORLD_MARKER_CYLINDER: u8 = 0;

/// `WorldMarker.kind`: a cone pointing down, set on a surface within 1.5 m below it.
pub const WORLD_MARKER_ARROW: u8 = 1;

/// `WorldMarker.kind`: a ring facing its target.
pub const WORLD_MARKER_RING: u8 = 2;

/// `WorldMarker.kind`: a glow.
pub const WORLD_MARKER_CORONA: u8 = 3;

pub const MAX_WORLD_MARKER_SIZE: f32 = 100.0;

/// Highest radar icon; 0 is the plain colored dot.
pub const MAX_BLIP_SPRITE: u8 = 63;

/// A map waypoint stays within this many meters of the world's center on both axes.
pub const MAX_WAYPOINT_COORD: f32 = 3000.0;

/// Bounds of a blip's size, a multiplier of the native size of its dot or icon.
pub const MIN_BLIP_SIZE: f32 = 0.25;

pub const MAX_BLIP_SIZE: f32 = 4.0;

/// `Blip.flags`: pulses on the pause map.
pub const BLIP_PULSE: u8 = 1;

/// `Blip.flags`: on the radar only within its view, always on the map.
pub const BLIP_SHORT_RANGE: u8 = 2;

/// Whether a label's fields are drawable: bounds both ends of the wire share.
pub fn label_ok(color: u32, pos: [f32; 3], draw_distance: f32, attach_kind: u8) -> bool {
    color <= UI_COLOR_MAX
        && pos.iter().all(|v| v.is_finite())
        && draw_distance > 0.0
        && draw_distance <= MAX_LABEL_DRAW_DISTANCE
        && attach_kind <= ATTACH_VEHICLE
}

/// Whether a checkpoint's fields are drawable.
pub fn checkpoint_ok(kind: u8, pos: [f32; 3], next: [f32; 3], radius: f32, color: u32) -> bool {
    kind <= CHECKPOINT_AIR_FINISH
        && pos.iter().chain(next.iter()).all(|v| v.is_finite())
        && radius > 0.0
        && radius <= MAX_CHECKPOINT_RADIUS
        && color <= UI_COLOR_MAX
}

/// Whether a world marker's fields are drawable.
pub fn world_marker_ok(kind: u8, pos: [f32; 3], size: f32, color: u32, target: [f32; 3]) -> bool {
    kind <= WORLD_MARKER_CORONA
        && pos.iter().chain(target.iter()).all(|v| v.is_finite())
        && pos_in_world(pos)
        && size > 0.0
        && size <= MAX_WORLD_MARKER_SIZE
        && color <= UI_COLOR_MAX
}

/// Whether a blip's fields are drawable. Only a blip on a coordinate has an icon.
pub fn blip_ok(sprite: u8, color: u32, pos: [f32; 3], attach_kind: u8, size: f32, flags: u8) -> bool {
    sprite <= MAX_BLIP_SPRITE
        && (MIN_BLIP_SIZE..=MAX_BLIP_SIZE).contains(&size)
        && flags & !(BLIP_PULSE | BLIP_SHORT_RANGE) == 0
        && color <= UI_COLOR_MAX
        && pos.iter().all(|v| v.is_finite())
        && attach_kind <= ATTACH_VEHICLE
        && (attach_kind == ATTACH_NONE || sprite == 0)
}

/// Whether a waypoint is on the map: finite and within `MAX_WAYPOINT_COORD` on both axes.
pub fn waypoint_ok(pos: [f32; 2]) -> bool {
    pos.iter().all(|v| v.abs() <= MAX_WAYPOINT_COORD)
}

/// Whether a gang zone's fields are drawable: a rectangle with an area, the colors in range. World bounds are the
/// caller's, as for every primitive.
pub fn gang_zone_ok(min: [f32; 2], max: [f32; 2], color: u32, flash_color: u32) -> bool {
    min.iter().chain(max.iter()).all(|v| v.is_finite())
        && min[0] < max[0]
        && min[1] < max[1]
        && color <= UI_COLOR_MAX
        && flash_color <= UI_COLOR_MAX
}

/// A colshape's form in `ColshapeShape` terms: finite, a known form, its sizes above 0 and up to `COLSHAPE_MAX_SIZE`, a
/// box's min below its max, a polygon's floor (`a`) below its roof (`b`), the fields a form does not use 0. A polygon's
/// points are `colshape_points_ok`'s. Where it may stand is the server's own check.
pub fn colshape_shape_ok(form: u8, a: [f32; 3], b: [f32; 3]) -> bool {
    let size_ok = |v: f32| v > 0.0 && v <= COLSHAPE_MAX_SIZE;
    a.iter().chain(b.iter()).all(|v| v.is_finite())
        && match form {
            COLSHAPE_SPHERE => size_ok(b[0]) && b[1] == 0.0 && b[2] == 0.0,
            COLSHAPE_CYLINDER => size_ok(b[0]) && size_ok(b[1]) && b[2] == 0.0,
            COLSHAPE_BOX => (0..3).all(|i| a[i] < b[i]),
            COLSHAPE_POLYGON => a[0] == 0.0 && a[1] == 0.0 && b[0] == 0.0 && b[1] == 0.0 && a[2] < b[2],
            _ => false,
        }
}

/// Whether a part of `count` points from `first` fits a list of `points`: none of the three without points, else 3 to
/// `COLSHAPE_MAX_POINTS` in all and 1 to `COLSHAPE_PART_POINTS` in the part, within the list.
pub fn colshape_points_ok(points: u16, first: u16, count: usize) -> bool {
    let (points, first) = (usize::from(points), usize::from(first));
    if points == 0 {
        return first == 0 && count == 0;
    }
    (3..=COLSHAPE_MAX_POINTS).contains(&points)
        && (1..=COLSHAPE_PART_POINTS).contains(&count)
        && first + count <= points
}

/// Whether a building removal is applicable: a model id of the game or `BUILDING_ANY_MODEL`, a finite center within
/// the world and a radius above 0 and up to the limit of its kind.
pub fn building_removal_ok(model: i32, pos: [f32; 3], radius: f32) -> bool {
    let limit = if model == BUILDING_ANY_MODEL {
        MAX_ANY_MODEL_REMOVAL_RADIUS
    } else {
        MAX_BUILDING_REMOVAL_RADIUS
    };
    (model == BUILDING_ANY_MODEL || (0..=MAX_BUILDING_MODEL).contains(&model))
        && pos.iter().all(|v| v.is_finite())
        && pos_in_world(pos)
        && radius > 0.0
        && radius <= limit
}

/// Whether a sea level is one a resource may set.
pub fn sea_level_ok(level: f32) -> bool {
    level.is_finite() && (MIN_SEA_LEVEL..=MAX_SEA_LEVEL).contains(&level)
}

/// Whether hours are ones a resource may give a timed model: on 0..=23, off 0..=24, not the same.
pub fn model_hours_ok(on: u8, off: u8) -> bool {
    on <= MAX_MODEL_HOUR_ON && off <= MAX_MODEL_HOUR_OFF && on != off
}

/// Whether a draw distance is one a resource may give a model.
pub fn model_draw_distance_ok(meters: f32) -> bool {
    meters.is_finite() && (MIN_MODEL_DRAW_DISTANCE..=MAX_MODEL_DRAW_DISTANCE).contains(&meters)
}

/// Writes one `EntityTextures` entry: `name` for `TEXTURE_TARGET_NAME` and `TEXTURE_TARGET_MATERIAL`, empty otherwise.
pub fn put_entity_texture_entry(out: &mut Vec<u8>, image: u16, target: u8, name: &str) {
    out.extend_from_slice(&image.to_le_bytes());
    out.push(target);
    out.push(0);
    let mut field = [0u8; TEXTURE_NAME_LEN];
    field[..name.len()].copy_from_slice(name.as_bytes());
    out.extend_from_slice(&field);
}

// An entity of `kind` and `count` entries, each with an image number and a target that names what it needs (a texture
// name, a material name or nothing), no target twice, and nothing after the last.
fn entity_textures_ok(kind: u8, count: u8, entries: &[u8; ENTITY_TEXTURES_BODY_LEN]) -> bool {
    let count = usize::from(count);
    if kind > ENTITY_OBJECT || count > MAX_ENTITY_TEXTURES {
        return false;
    }
    let (used, tail) = entries.split_at(count * ENTITY_TEXTURE_ENTRY_LEN);
    let entry_ok = |e: &[u8]| {
        let name: &[u8; TEXTURE_NAME_LEN] = e[4..].try_into().expect("entry length");
        let blank = name.iter().all(|&b| b == 0);
        resource_image_number_ok(u16::from_le_bytes([e[0], e[1]]))
            && match e[2] {
                TEXTURE_TARGET_NAME => e[3] == 0 && padded_text(name).is_some_and(texture_pattern_str_ok),
                TEXTURE_TARGET_MATERIAL => e[3] == 0 && padded_text(name).is_some_and(material_name_str_ok),
                TEXTURE_TARGET_PAINTJOB => kind == ENTITY_VEHICLE && e[3] == 0 && blank,
                _ => false,
            }
    };
    let targets: Vec<&[u8]> = used.chunks(ENTITY_TEXTURE_ENTRY_LEN).map(|e| &e[2..]).collect();
    tail.iter().all(|&b| b == 0)
        && used.chunks(ENTITY_TEXTURE_ENTRY_LEN).all(entry_ok)
        && targets.iter().enumerate().all(|(i, t)| !targets[..i].contains(t))
}

// An entity of `kind` and `count` effects, each with an effect number and a texture name or a material name, no target
// twice, and nothing after the last.
fn entity_effects_ok(kind: u8, count: u8, entries: &[u8; ENTITY_TEXTURES_BODY_LEN]) -> bool {
    let count = usize::from(count);
    if kind > ENTITY_OBJECT || count > MAX_ENTITY_EFFECTS {
        return false;
    }
    let (used, tail) = entries.split_at(count * ENTITY_TEXTURE_ENTRY_LEN);
    let entry_ok = |e: &[u8]| {
        let name: &[u8; TEXTURE_NAME_LEN] = e[4..].try_into().expect("entry length");
        u16::from_le_bytes([e[0], e[1]]) != 0
            && e[3] == 0
            && match e[2] {
                TEXTURE_TARGET_NAME => padded_text(name).is_some_and(texture_pattern_str_ok),
                TEXTURE_TARGET_MATERIAL => padded_text(name).is_some_and(material_name_str_ok),
                _ => false,
            }
    };
    let targets: Vec<&[u8]> = used.chunks(ENTITY_TEXTURE_ENTRY_LEN).map(|e| &e[2..]).collect();
    tail.iter().all(|&b| b == 0)
        && used.chunks(ENTITY_TEXTURE_ENTRY_LEN).all(entry_ok)
        && targets.iter().enumerate().all(|(i, t)| !targets[..i].contains(t))
}

/// A block name of the game's animations as a replacement names it: printable ASCII without spaces or a dot (a dot names a
/// resource's block), 1..15 bytes.
pub fn game_anim_block_str_ok(name: &str) -> bool {
    (1..GAME_ANIM_BLOCK_LEN).contains(&name.len()) && name.bytes().all(|b| (0x21..=0x7E).contains(&b) && b != b'.')
}

/// A clip name: printable ASCII without spaces, 1..23 bytes.
pub fn game_anim_clip_str_ok(name: &str) -> bool {
    (1..GAME_ANIM_CLIP_LEN).contains(&name.len()) && name.bytes().all(|b| (0x21..=0x7E).contains(&b))
}

/// Writes one `AnimationReplacements` entry; the names are checked by the caller.
pub fn put_animation_replacement_entry(out: &mut Vec<u8>, lib: &str, name: &str, block: u16, clip: u16) {
    let mut lib_field = [0u8; GAME_ANIM_BLOCK_LEN];
    lib_field[..lib.len()].copy_from_slice(lib.as_bytes());
    let mut name_field = [0u8; GAME_ANIM_CLIP_LEN];
    name_field[..name.len()].copy_from_slice(name.as_bytes());
    out.extend_from_slice(&lib_field);
    out.extend_from_slice(&name_field);
    out.extend_from_slice(&block.to_le_bytes());
    out.extend_from_slice(&clip.to_le_bytes());
}

// A player or an actor and `count` entries, each with a game block and clip, a block number and a clip index, no game
// clip twice (letter case ignored), and nothing after the last.
fn animation_replacements_ok(kind: u8, count: u8, entries: &[u8; ANIMATION_REPLACEMENTS_BODY_LEN]) -> bool {
    let count = usize::from(count);
    if !matches!(kind, ENTITY_PLAYER | ENTITY_ACTOR) || count > MAX_ANIMATION_REPLACEMENTS {
        return false;
    }
    let (used, tail) = entries.split_at(count * ANIMATION_REPLACEMENT_ENTRY_LEN);
    let mut clips: Vec<(String, String)> = Vec::with_capacity(count);
    for e in used.chunks(ANIMATION_REPLACEMENT_ENTRY_LEN) {
        let (lib, rest) = e.split_at(GAME_ANIM_BLOCK_LEN);
        let (name, numbers) = rest.split_at(GAME_ANIM_CLIP_LEN);
        let (Some(lib), Some(name)) = (
            padded_text(lib).filter(|l| game_anim_block_str_ok(l)),
            padded_text(name).filter(|n| game_anim_clip_str_ok(n)),
        ) else {
            return false;
        };
        let block = u16::from_le_bytes([numbers[0], numbers[1]]);
        let clip = u16::from_le_bytes([numbers[2], numbers[3]]);
        let key = (lib.to_ascii_lowercase(), name.to_ascii_lowercase());
        if block == 0 || usize::from(clip) >= MAX_ANIMATION_BLOCK_CLIPS || clips.contains(&key) {
            return false;
        }
        clips.push(key);
    }
    tail.iter().all(|&b| b == 0)
}

/// Writes one `ModelDrawDistances` entry; `meters` is `GAME_DRAW_DISTANCE` for the game's own.
pub fn put_model_draw_distance_entry(out: &mut Vec<u8>, model: u16, meters: f32) {
    out.extend_from_slice(&model.to_le_bytes());
    out.extend_from_slice(&meters.to_le_bytes());
}

// `count` entries, each of a model of the game's table with the game's distance or one a resource may set, and nothing
// after the last.
fn model_draw_distances_ok(count: u8, entries: &[u8; MODEL_DRAW_DISTANCES_BODY_LEN]) -> bool {
    let count = usize::from(count);
    if !(1..=MODEL_DRAW_DISTANCES_PER_PACKET).contains(&count) {
        return false;
    }
    let (used, tail) = entries.split_at(count * MODEL_DRAW_DISTANCE_ENTRY_LEN);
    tail.iter().all(|&b| b == 0)
        && used.chunks(MODEL_DRAW_DISTANCE_ENTRY_LEN).all(|e| {
            let model = i32::from(u16::from_le_bytes([e[0], e[1]]));
            let meters = f32::from_le_bytes([e[2], e[3], e[4], e[5]]);
            (1..=MAX_BUILDING_MODEL).contains(&model)
                && (meters.to_bits() == GAME_DRAW_DISTANCE.to_bits() || model_draw_distance_ok(meters))
        })
}

/// Writes one `ModelHours` entry; `on` and `off` are both `GAME_MODEL_HOURS` for the model's own.
pub fn put_model_hours_entry(out: &mut Vec<u8>, model: u16, on: u8, off: u8) {
    out.extend_from_slice(&model.to_le_bytes());
    out.push(on);
    out.push(off);
}

// `count` entries, each of a model of the game's table with its own hours or hours a resource may set, and nothing
// after the last.
fn model_hours_entries_ok(count: u8, entries: &[u8; MODEL_HOURS_BODY_LEN]) -> bool {
    let count = usize::from(count);
    if !(1..=MODEL_HOURS_PER_PACKET).contains(&count) {
        return false;
    }
    let (used, tail) = entries.split_at(count * MODEL_HOURS_ENTRY_LEN);
    tail.iter().all(|&b| b == 0)
        && used.chunks(MODEL_HOURS_ENTRY_LEN).all(|e| {
            let model = i32::from(u16::from_le_bytes([e[0], e[1]]));
            let (on, off) = (e[2], e[3]);
            (1..=MAX_BUILDING_MODEL).contains(&model)
                && ((on, off) == (GAME_MODEL_HOURS, GAME_MODEL_HOURS) || model_hours_ok(on, off))
        })
}

/// Writes one `ModelPhysics` entry; the default `physics` gives the model the game's properties back.
pub fn put_model_physics_entry(out: &mut Vec<u8>, model: u16, physics: &ModelPhysics) {
    out.extend_from_slice(&model.to_le_bytes());
    out.push(physics.bits());
    for value in physics.values {
        out.extend_from_slice(&value.unwrap_or(0.0).to_le_bytes());
    }
}

// `count` entries, each of a model of the game's table with properties a resource may set, zero for a property left
// out, and nothing after the last.
fn model_physics_entries_ok(count: u8, entries: &[u8; MODEL_PHYSICS_BODY_LEN]) -> bool {
    let count = usize::from(count);
    if !(1..=MODEL_PHYSICS_PER_PACKET).contains(&count) {
        return false;
    }
    let (used, tail) = entries.split_at(count * MODEL_PHYSICS_ENTRY_LEN);
    tail.iter().all(|&b| b == 0)
        && used.chunks(MODEL_PHYSICS_ENTRY_LEN).all(|e| {
            let model = i32::from(u16::from_le_bytes([e[0], e[1]]));
            let bits = e[2];
            let mut physics = ModelPhysics {
                fixed: bits & MODEL_PHYSICS_FIXED != 0,
                ..ModelPhysics::default()
            };
            let mut zero_unset = true;
            for (i, raw) in e[3..].chunks(4).enumerate() {
                let value = f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                if bits & 1 << i != 0 {
                    physics.values[i] = Some(value);
                } else {
                    zero_unset &= value.to_bits() == 0;
                }
            }
            (1..=MAX_BUILDING_MODEL).contains(&model)
                && zero_unset
                && physics.out_of_range().is_none()
                && !physics.fixed_with_mass()
        })
}

// `count` entries, each of a surface of the game with properties it takes, and nothing after the last.
fn surface_properties_entries_ok(count: u8, entries: &[u8; SURFACE_PROPERTIES_BODY_LEN]) -> bool {
    let used = usize::from(count);
    (1..=SURFACE_PROPERTIES_PER_PACKET).contains(&used)
        && entries[used * SURFACE_PROPERTIES_ENTRY_LEN..].iter().all(|&b| b == 0)
        && surface_properties_entries(count, entries)
            .iter()
            .filter(|(surface, _)| crate::surfaces::surface_ok(*surface))
            .count()
            == used
}

pub fn object_rotation_ok(rot: [f32; 3]) -> bool {
    rot.iter().all(|v| v.is_finite() && v.abs() <= MAX_OBJECT_ROTATION)
}

/// `ActorState.heading` bound, in degrees.
pub const MAX_ACTOR_HEADING: f32 = 360.0;

pub fn actor_heading_ok(heading: f32) -> bool {
    heading.is_finite() && heading.abs() <= MAX_ACTOR_HEADING
}

/// `ActorState.aim`: what the actor aims at.
pub const ACTOR_AIM_NONE: u8 = 0;

pub const ACTOR_AIM_POINT: u8 = 1;

pub const ACTOR_AIM_PLAYER: u8 = 2;

/// `ActorState.combat` bits: the actor takes damage, lies dead, fires its weapon at its aim target.
pub const ACTOR_VULNERABLE: u8 = 1;

pub const ACTOR_DEAD: u8 = 2;

pub const ACTOR_FIRING: u8 = 4;

const ACTOR_COMBAT_BITS: u8 = ACTOR_VULNERABLE | ACTOR_DEAD | ACTOR_FIRING;

/// Weapons an actor holds: melee weapons and hand guns up to the rifle (no sniper rifle, heavy or thrown weapon, no
/// tool), all held and aimed the same way on every copy.
pub const fn is_actor_weapon(weapon: u8) -> bool {
    matches!(weapon, 1..=15 | 22..=33)
}

/// `WorldWeaponState.aim`: what a world weapon aims at.
pub const WORLD_WEAPON_AIM_NONE: u8 = 0;

pub const WORLD_WEAPON_AIM_POINT: u8 = 1;

pub const WORLD_WEAPON_AIM_PLAYER: u8 = 2;

pub const WORLD_WEAPON_AIM_VEHICLE: u8 = 3;

/// `WorldWeaponState.interval_ms` bounds: the time between two shots while it fires; the minigun's is 18 ms.
pub const MIN_WORLD_WEAPON_INTERVAL_MS: u16 = 15;

pub const MAX_WORLD_WEAPON_INTERVAL_MS: u16 = 60_000;

/// What a world weapon aims at: along its own rotation, at a point, at player `id` of connection generation `token`, or
/// at vehicle `id` of life `epoch`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WorldWeaponAim {
    None,
    Point([f32; 3]),
    Player { id: u32, token: u32 },
    Vehicle { id: u32, epoch: u8 },
}

impl WorldWeaponAim {
    // `[u8 aim][f32 x, y, z][u32 id][u32 token]`; the fields an aim does not use are zero.
    fn put(self, b: &mut Writer) {
        let (kind, pos, id, token) = match self {
            WorldWeaponAim::None => (WORLD_WEAPON_AIM_NONE, [0.0; 3], 0, 0),
            WorldWeaponAim::Point(p) => (WORLD_WEAPON_AIM_POINT, p, 0, 0),
            WorldWeaponAim::Player { id, token } => (WORLD_WEAPON_AIM_PLAYER, [0.0; 3], id, token),
            WorldWeaponAim::Vehicle { id, epoch } => (WORLD_WEAPON_AIM_VEHICLE, [0.0; 3], id, u32::from(epoch)),
        };
        b.u8(kind);
        b.vec3(&pos);
        b.put(id);
        b.put(token);
    }

    // `None` for an unknown aim, a point outside the world, a vehicle life above 255 or a field the aim does not use
    // that is not zero.
    fn read(r: &mut Reader) -> Option<Self> {
        let kind = r.u8()?;
        let pos = r.vec3()?;
        let (id, token) = (r.u32()?, r.u32()?);
        let no_pos = pos == [0.0; 3];
        match kind {
            WORLD_WEAPON_AIM_NONE if no_pos && id == 0 && token == 0 => Some(WorldWeaponAim::None),
            WORLD_WEAPON_AIM_POINT
                if pos.iter().all(|v| v.is_finite()) && pos_in_world(pos) && id == 0 && token == 0 =>
            {
                Some(WorldWeaponAim::Point(pos))
            }
            WORLD_WEAPON_AIM_PLAYER if no_pos => Some(WorldWeaponAim::Player { id, token }),
            WORLD_WEAPON_AIM_VEHICLE if no_pos => Some(WorldWeaponAim::Vehicle {
                id,
                epoch: u8::try_from(token).ok()?,
            }),
            _ => None,
        }
    }
}

/// Whether a world weapon's fields are playable: a hitscan weapon, a position within the world, a rotation in range and a
/// fire interval in range.
pub fn world_weapon_ok(weapon: u8, pos: [f32; 3], rot: [f32; 3], interval_ms: u16) -> bool {
    is_hitscan_weapon(u32::from(weapon))
        && pos.iter().all(|v| v.is_finite())
        && pos_in_world(pos)
        && object_rotation_ok(rot)
        && (MIN_WORLD_WEAPON_INTERVAL_MS..=MAX_WORLD_WEAPON_INTERVAL_MS).contains(&interval_ms)
}

/// `EffectState.effect`: the highest preset id; presets run 1..=`MAX_EFFECT`.
pub const MAX_EFFECT: u8 = 6;

/// How far from its entity an attached effect may stand on each axis, m.
pub const MAX_EFFECT_OFFSET: f32 = 50.0;

/// The longest duration an effect may have, ms.
pub const MAX_EFFECT_DURATION_MS: u32 = 3_600_000;

/// Whether an effect's fields are playable: a known preset, a position within the world or an offset in range when
/// attached, a known attach kind and a duration in range (0 = until hidden).
pub fn effect_ok(effect: u8, pos: [f32; 3], attach_kind: u8, remaining_ms: u32) -> bool {
    (1..=MAX_EFFECT).contains(&effect)
        && pos.iter().all(|v| v.is_finite())
        && match attach_kind {
            ATTACH_NONE => pos_in_world(pos),
            ATTACH_PLAYER | ATTACH_VEHICLE => pos.iter().all(|v| v.abs() <= MAX_EFFECT_OFFSET),
            _ => false,
        }
        && remaining_ms <= MAX_EFFECT_DURATION_MS
}

/// An offset from an object's parent in range.
pub fn object_offset_ok(pos: [f32; 3]) -> bool {
    pos.iter().all(|v| v.is_finite() && v.abs() <= MAX_OBJECT_OFFSET)
}

// The extent of the world as every side checks it: where a frame, an entity or a camera may report or be placed.
// The gamemode's input (`ServerApi`), the map loader, the codec and the roster all ask here.

/// How far from the origin a position may be on x and y, past the map's edge.
pub(crate) const WORLD_HALF_EXTENT: f32 = 6650.0;
/// The lowest z a position may have.
pub(crate) const WORLD_MIN_Z: f32 = -200.0;
/// The highest z a position may have.
pub(crate) const WORLD_MAX_Z: f32 = 4000.0;
// A pickup's place goes to the client in 1/8 m steps of an i16 per axis.
const PICKUP_WORLD_HALF_EXTENT: f32 = 4095.0;

/// Whether `pos` is within the world: where an entity may be placed or a frame may report.
pub(crate) fn pos_in_world(pos: [f32; 3]) -> bool {
    pos[0].abs() <= WORLD_HALF_EXTENT
        && pos[1].abs() <= WORLD_HALF_EXTENT
        && (WORLD_MIN_Z..=WORLD_MAX_Z).contains(&pos[2])
}

/// Whether a pickup can stand at `pos`.
pub(crate) fn pickup_pos_in_world(pos: [f32; 3]) -> bool {
    pos[0].abs() <= PICKUP_WORLD_HALF_EXTENT
        && pos[1].abs() <= PICKUP_WORLD_HALF_EXTENT
        && (WORLD_MIN_Z..=WORLD_MAX_Z).contains(&pos[2])
}

/// Whether a gang zone may cover `min`..`max`: a rectangle with both corners in the world.
pub(crate) fn gang_zone_area_ok(min: [f32; 2], max: [f32; 2]) -> bool {
    gang_zone_ok(min, max, 0, 0) && pos_in_world([min[0], min[1], 0.0]) && pos_in_world([max[0], max[1], 0.0])
}

impl Inbound {
    pub(super) fn decode_world(id: u8, payload: &[u8]) -> Option<Inbound> {
        match id {
            PKT_PICKUP_TOUCH => {
                let mut r = Reader::new(payload);
                let packet = Inbound::PickupTouch {
                    event_id: r.u32()?,
                    pickup_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_PLAYER_WAYPOINT => {
                let mut r = Reader::new(payload);
                let packet = Inbound::PlayerWaypoint {
                    event_id: r.u32()?,
                    active: r.u8()?,
                    pos: [r.f32()?, r.f32()?],
                };
                r.finish(packet)
            }
            PKT_WATER_APPLIED => {
                let mut r = Reader::new(payload);
                let packet = Inbound::WaterApplied {
                    event_id: r.u32()?,
                    level_event: r.u32()?,
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
    pub(super) fn encode_world(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Inbound::PickupTouch { event_id, pickup_id } => {
                let mut b = Writer::new(PKT_PICKUP_TOUCH);
                b.put(event_id);
                b.put(pickup_id);
                b.finish()
            }
            Inbound::PlayerWaypoint { event_id, active, pos } => {
                let mut b = Writer::new(PKT_PLAYER_WAYPOINT);
                b.put(event_id);
                b.u8(active);
                b.put(pos[0]);
                b.put(pos[1]);
                b.finish()
            }
            Inbound::WaterApplied { event_id, level_event } => {
                let mut b = Writer::new(PKT_WATER_APPLIED);
                b.put(event_id);
                b.put(level_event);
                b.finish()
            }
            _ => return None,
        })
    }
}

impl Outbound {
    pub(super) fn encode_world(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Outbound::PickupSync {
                event_id,
                pickup_id,
                active,
                model,
                pos,
                scale,
                highlight,
                rev,
            } => {
                let mut b = Writer::new(PKT_PICKUP_SYNC);
                b.put(event_id);
                b.put(pickup_id);
                b.u8(active as u8);
                b.put(model);
                b.vec3(&pos);
                b.put(scale);
                b.u8(highlight as u8);
                b.put(rev);
                b.finish()
            }
            Outbound::SetWaypoint { event_id, active, pos } => {
                let mut b = Writer::new(PKT_SET_WAYPOINT);
                b.put(event_id);
                b.u8(u8::from(active));
                b.put(pos[0]);
                b.put(pos[1]);
                b.finish()
            }
            Outbound::Label3D {
                event_id,
                label_id,
                active,
                color,
                pos,
                draw_distance,
                attach_kind,
                attach_id,
                ref text,
            } => {
                let mut b = Writer::new(PKT_LABEL_3D);
                b.put(event_id);
                b.put(label_id);
                b.u8(u8::from(active));
                b.put(color);
                b.vec3(&pos);
                b.put(draw_distance);
                b.u8(attach_kind);
                b.put(attach_id);
                b.bytes(&text[..]);
                b.finish()
            }
            Outbound::Checkpoint {
                event_id,
                checkpoint_id,
                active,
                kind,
                pos,
                next,
                radius,
                color,
            } => {
                let mut b = Writer::new(PKT_CHECKPOINT);
                b.put(event_id);
                b.put(checkpoint_id);
                b.u8(u8::from(active));
                b.u8(kind);
                b.vec3(&pos);
                b.vec3(&next);
                b.put(radius);
                b.put(color);
                b.finish()
            }
            Outbound::WorldMarker {
                event_id,
                marker_id,
                active,
                kind,
                pos,
                size,
                color,
                alpha,
                target,
            } => {
                let mut b = Writer::new(PKT_WORLD_MARKER);
                b.put(event_id);
                b.put(marker_id);
                b.u8(u8::from(active));
                b.u8(kind);
                b.vec3(&pos);
                b.put(size);
                b.put(color);
                b.u8(alpha);
                b.vec3(&target);
                b.finish()
            }
            Outbound::Blip {
                event_id,
                blip_id,
                active,
                sprite,
                color,
                pos,
                attach_kind,
                attach_id,
                size,
                flags,
            } => {
                let mut b = Writer::new(PKT_BLIP);
                b.put(event_id);
                b.put(blip_id);
                b.u8(u8::from(active));
                b.u8(sprite);
                b.put(color);
                b.vec3(&pos);
                b.u8(attach_kind);
                b.put(attach_id);
                b.put(size);
                b.u8(flags);
                b.finish()
            }
            Outbound::GangZone {
                event_id,
                zone_id,
                active,
                flashing,
                color,
                alpha,
                flash_color,
                min,
                max,
                rev,
            } => {
                let mut b = Writer::new(PKT_GANG_ZONE);
                b.put(event_id);
                b.put(zone_id);
                b.u8(u8::from(active));
                b.u8(u8::from(flashing));
                b.put(color);
                b.u8(alpha);
                b.put(flash_color);
                for v in min.iter().chain(max.iter()) {
                    b.put(v);
                }
                b.put(rev);
                b.finish()
            }
            Outbound::ColshapeShape {
                event_id,
                colshape_id,
                active,
                form,
                a,
                b: far,
                rev,
                points,
                first,
                ref part,
            } => {
                let mut b = Writer::new(PKT_COLSHAPE_SHAPE);
                b.put(event_id);
                b.put(colshape_id);
                b.u8(u8::from(active));
                b.u8(form);
                b.vec3(&a);
                b.vec3(&far);
                b.put(rev);
                b.put(points);
                b.put(first);
                let count = u8::try_from(part.len()).unwrap_or(u8::MAX);
                b.u8(count);
                for point in &part[..usize::from(count)] {
                    b.put(point[0]);
                    b.put(point[1]);
                }
                b.finish()
            }
            Outbound::BuildingRemoval {
                event_id,
                removal_id,
                active,
                model,
                pos,
                radius,
            } => {
                let mut b = Writer::new(PKT_BUILDING_REMOVAL);
                b.put(event_id);
                b.put(removal_id);
                b.u8(u8::from(active));
                b.put(model);
                b.vec3(&pos);
                b.put(radius);
                b.finish()
            }
            Outbound::WaterLevel { event_id, sea } => {
                let mut b = Writer::new(PKT_WATER_LEVEL);
                b.put(event_id);
                b.u8(u8::from(sea.is_some()));
                b.put(sea.unwrap_or(0.0));
                b.finish()
            }
            Outbound::WorldGravity { event_id, gravity } => {
                let mut b = Writer::new(PKT_WORLD_GRAVITY);
                b.put(event_id);
                b.put(gravity);
                b.finish()
            }
            Outbound::WorldProperties { event_id, properties } => {
                let mut b = Writer::new(PKT_WORLD_PROPERTIES);
                b.put(event_id);
                b.put(properties);
                b.finish()
            }
            Outbound::WorldCeilings { event_id, ceilings } => {
                let bit = |c: Option<f32>, bit: u8| if c.is_some() { bit } else { 0 };
                let mut b = Writer::new(PKT_WORLD_CEILINGS);
                b.put(event_id);
                b.u8(bit(ceilings.jetpack, CEILING_JETPACK) | bit(ceilings.aircraft, CEILING_AIRCRAFT));
                b.put(ceilings.jetpack.unwrap_or(0.0));
                b.put(ceilings.aircraft.unwrap_or(0.0));
                b.finish()
            }
            Outbound::WorldGameSpeed { event_id, speed } => {
                let mut b = Writer::new(PKT_WORLD_GAME_SPEED);
                b.put(event_id);
                b.put(speed);
                b.finish()
            }
            Outbound::TrafficLights {
                event_id,
                lights,
                phase_ms,
            } => {
                let codes = match lights {
                    TrafficLights::Cycle => [TRAFFIC_LIGHT_CYCLE; 3],
                    TrafficLights::Fixed {
                        north_south,
                        east_west,
                        pedestrians,
                    } => [north_south as u8, east_west as u8, pedestrians as u8],
                };
                let mut b = Writer::new(PKT_TRAFFIC_LIGHTS);
                b.put(event_id);
                for code in codes {
                    b.u8(code);
                }
                b.put(phase_ms);
                b.finish()
            }
            Outbound::EntityTextures {
                event_id,
                kind,
                id,
                player_token,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_ENTITY_TEXTURES);
                b.put(event_id);
                b.u8(kind);
                b.put(id);
                b.put(player_token);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::EntityEffects {
                event_id,
                kind,
                id,
                player_token,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_ENTITY_EFFECTS);
                b.put(event_id);
                b.u8(kind);
                b.put(id);
                b.put(player_token);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::AnimationReplacements {
                event_id,
                kind,
                id,
                player_token,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_ANIMATION_REPLACEMENTS);
                b.put(event_id);
                b.u8(kind);
                b.put(id);
                b.put(player_token);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ModelDrawDistances {
                event_id,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_MODEL_DRAW_DISTANCES);
                b.put(event_id);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ModelHours {
                event_id,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_MODEL_HOURS);
                b.put(event_id);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ModelPhysics {
                event_id,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_MODEL_PHYSICS);
                b.put(event_id);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::SurfaceProperties {
                event_id,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_SURFACE_PROPERTIES);
                b.put(event_id);
                b.u8(count);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ObjectState {
                event_id,
                object_id,
                active,
                model,
                pos,
                rot,
                interior,
                attach_kind,
                attach_id,
                move_ms,
                to,
                rot_to,
                rev,
                bone,
                broken,
                collision,
                scale,
                pose_rev,
                ref materials,
            } => {
                let mut b = Writer::new(PKT_OBJECT_STATE);
                b.put(event_id);
                b.put(object_id);
                b.u8(u8::from(active));
                b.put(model);
                for v in pos.iter().chain(rot.iter()) {
                    b.put(v);
                }
                b.put(interior);
                b.u8(attach_kind);
                b.put(attach_id);
                b.put(move_ms);
                for v in to.iter().chain(rot_to.iter()) {
                    b.put(v);
                }
                b.put(rev);
                b.u8(bone);
                b.u8(u8::from(broken));
                b.u8(u8::from(collision));
                b.put(scale);
                b.put(pose_rev);
                b.u8(materials.len() as u8);
                for m in materials {
                    let flags = if m.color.is_some() { OBJECT_MATERIAL_COLOR } else { 0 }
                        | if m.source.is_some() { OBJECT_MATERIAL_SOURCE } else { 0 };
                    let (model, slot) = m.source.unwrap_or((0, 0));
                    b.u8(m.slot);
                    b.u8(flags);
                    b.put(m.color.unwrap_or(0));
                    b.put(model);
                    b.u8(slot);
                }
                b.finish()
            }
            Outbound::ActorState {
                event_id,
                actor_id,
                active,
                model,
                variant,
                pos,
                heading,
                rev,
                anim_rev,
                lib,
                name,
                delta,
                flags,
                time,
                elapsed_ms,
                weapon,
                aim,
                aim_pos,
                aim_player,
                aim_player_token,
                vehicle_id,
                seat,
                on_ground,
                clothes,
                combat,
            } => {
                let mut b = Writer::new(PKT_ACTOR_STATE);
                b.put(event_id);
                b.put(actor_id);
                b.u8(u8::from(active));
                b.put(model);
                b.put(variant);
                for v in pos {
                    b.put(v);
                }
                b.put(heading);
                b.put(rev);
                b.put(anim_rev);
                b.bytes(&lib);
                b.bytes(&name);
                b.put(delta);
                b.u8(flags);
                b.put(time);
                b.put(elapsed_ms);
                b.u8(weapon);
                b.u8(aim);
                for v in aim_pos {
                    b.put(v);
                }
                b.put(aim_player);
                b.put(aim_player_token);
                b.put(vehicle_id);
                b.u8(seat);
                b.u8(u8::from(on_ground));
                for item in clothes {
                    b.put(item);
                }
                b.u8(combat);
                b.finish()
            }
            Outbound::EffectState {
                event_id,
                effect_id,
                active,
                effect,
                pos,
                attach_kind,
                attach_id,
                remaining_ms,
            } => {
                let mut b = Writer::new(PKT_EFFECT_STATE);
                b.put(event_id);
                b.put(effect_id);
                b.u8(u8::from(active));
                b.u8(effect);
                for v in pos {
                    b.put(v);
                }
                b.u8(attach_kind);
                b.put(attach_id);
                b.put(remaining_ms);
                b.finish()
            }
            Outbound::WorldWeaponState {
                event_id,
                weapon_id,
                active,
                weapon,
                pos,
                rot,
                interior,
                rev,
                aim,
                firing,
                shots,
                interval_ms,
            } => {
                let mut b = Writer::new(PKT_WORLD_WEAPON_STATE);
                b.put(event_id);
                b.put(weapon_id);
                b.u8(u8::from(active));
                b.u8(weapon);
                b.vec3(&pos);
                b.vec3(&rot);
                b.u8(interior);
                b.put(rev);
                aim.put(&mut b);
                b.u8(u8::from(firing));
                b.put(shots);
                b.put(interval_ms);
                b.finish()
            }
            Outbound::SetTime {
                event_id,
                hours,
                minutes,
            } => {
                let mut b = Writer::new(PKT_SET_TIME);
                b.put(event_id);
                b.u8(hours);
                b.u8(minutes);
                b.finish()
            }
            Outbound::SetWeather { event_id, weather } => {
                let mut b = Writer::new(PKT_SET_WEATHER);
                b.put(event_id);
                b.u8(weather);
                b.finish()
            }
            Outbound::RunClock {
                event_id,
                hours,
                minutes,
                minute_ms,
            } => {
                let mut b = Writer::new(PKT_RUN_CLOCK);
                b.put(event_id);
                b.u8(hours);
                b.u8(minutes);
                b.put(minute_ms);
                b.finish()
            }
            Outbound::GarageDoors { event_id, open } => {
                let mut b = Writer::new(PKT_GARAGE_DOORS);
                b.put(event_id);
                b.put(open);
                b.finish()
            }
            _ => return None,
        })
    }
    pub(super) fn decode_world(id: u8, payload: &[u8]) -> Option<Outbound> {
        match id {
            PKT_PICKUP_SYNC => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let pickup_id = r.u32()?;
                let active = r.bool()?;
                let model = r.u32()?;
                let pos = r.vec3()?;
                let scale = r.f32()?;
                let highlight = r.bool()?;
                let rev = r.u32()?;
                if !pos.iter().all(|v| v.is_finite()) || !scale.is_finite() {
                    return None; // reject NaN/Inf pickup position or scale
                }
                let packet = Outbound::PickupSync {
                    event_id,
                    pickup_id,
                    active,
                    model,
                    pos,
                    scale,
                    highlight,
                    rev,
                };
                r.finish(packet)
            }
            PKT_SET_WAYPOINT => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let active = r.flag()?;
                let pos = [r.f32()?, r.f32()?];
                if active && !waypoint_ok(pos) {
                    return None;
                }
                let packet = Outbound::SetWaypoint { event_id, active, pos };
                r.finish(packet)
            }
            PKT_LABEL_3D => {
                let mut r = Reader::new(payload);
                let (event_id, label_id) = (r.u32()?, r.u32()?);
                let active = r.flag()?;
                let color = r.u32()?;
                let pos = r.vec3()?;
                let draw_distance = r.f32()?;
                let attach_kind = r.u8()?;
                if active && !label_ok(color, pos, draw_distance, attach_kind) {
                    return None;
                }
                let packet = Outbound::Label3D {
                    event_id,
                    label_id,
                    active,
                    color,
                    pos,
                    draw_distance,
                    attach_kind,
                    attach_id: r.u32()?,
                    text: Box::new(r.array()?),
                };
                r.finish(packet)
            }
            PKT_CHECKPOINT => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let checkpoint_id = r.u32()?;
                let active = r.flag()?;
                let kind = r.u8()?;
                let pos = r.vec3()?;
                let next = r.vec3()?;
                let radius = r.f32()?;
                let color = r.u32()?;
                if active && !checkpoint_ok(kind, pos, next, radius, color) {
                    return None;
                }
                let packet = Outbound::Checkpoint {
                    event_id,
                    checkpoint_id,
                    active,
                    kind,
                    pos,
                    next,
                    radius,
                    color,
                };
                r.finish(packet)
            }
            PKT_WORLD_MARKER => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let marker_id = r.u32()?;
                let active = r.flag()?;
                let kind = r.u8()?;
                let pos = r.vec3()?;
                let size = r.f32()?;
                let color = r.u32()?;
                let alpha = r.u8()?;
                let target = r.vec3()?;
                if active && !world_marker_ok(kind, pos, size, color, target) {
                    return None;
                }
                let packet = Outbound::WorldMarker {
                    event_id,
                    marker_id,
                    active,
                    kind,
                    pos,
                    size,
                    color,
                    alpha,
                    target,
                };
                r.finish(packet)
            }
            PKT_BLIP => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let blip_id = r.u32()?;
                let active = r.flag()?;
                let sprite = r.u8()?;
                let color = r.u32()?;
                let pos = r.vec3()?;
                let attach_kind = r.u8()?;
                let attach_id = r.u32()?;
                let size = r.f32()?;
                let flags = r.u8()?;
                if active && !blip_ok(sprite, color, pos, attach_kind, size, flags) {
                    return None;
                }
                let packet = Outbound::Blip {
                    event_id,
                    blip_id,
                    active,
                    sprite,
                    color,
                    pos,
                    attach_kind,
                    attach_id,
                    size,
                    flags,
                };
                r.finish(packet)
            }
            PKT_OBJECT_STATE => {
                let mut r = Reader::new(payload);
                let (event_id, object_id) = (r.u32()?, r.u32()?);
                let active = r.flag()?;
                let model = r.u16()?;
                let (pos, rot) = (r.vec3()?, r.vec3()?);
                let interior = r.i32()?;
                let attach_kind = r.u8()?;
                let attach_id = r.u32()?;
                let move_ms = r.u32()?;
                let (to, rot_to) = (r.vec3()?, r.vec3()?);
                let rev = r.u32()?;
                let bone = r.u8()?;
                let broken = r.flag()?;
                let collision = r.flag()?;
                let scale = r.f32()?;
                let pose_rev = r.u32()?;
                let count = usize::from(r.u8()?);
                if count > MAX_OBJECT_MATERIALS {
                    return None;
                }
                let mut materials = Vec::with_capacity(count);
                for _ in 0..count {
                    let (slot, flags) = (r.u8()?, r.u8()?);
                    let (color, model, source_slot) = (r.u32()?, r.u16()?, r.u8()?);
                    // Absent parts are zero, so one look has one encoding.
                    if flags & !(OBJECT_MATERIAL_COLOR | OBJECT_MATERIAL_SOURCE) != 0
                        || (flags & OBJECT_MATERIAL_COLOR == 0 && color != 0)
                        || (flags & OBJECT_MATERIAL_SOURCE == 0 && (model != 0 || source_slot != 0))
                    {
                        return None;
                    }
                    materials.push(ObjectMaterial {
                        slot,
                        color: (flags & OBJECT_MATERIAL_COLOR != 0).then_some(color),
                        source: (flags & OBJECT_MATERIAL_SOURCE != 0).then_some((model, source_slot)),
                    });
                }
                if !object_materials_ok(&materials) || (!active && !materials.is_empty()) {
                    return None;
                }
                if active
                    && (attach_kind > ATTACH_OBJECT
                        || (attach_kind == ATTACH_OBJECT && model == SATCHEL_OBJECT_MODEL)
                        || bone > MAX_OBJECT_BONE
                        || !object_scale_ok(scale)
                        || (bone != 0 && attach_kind != ATTACH_PLAYER)
                        || move_ms > MAX_OBJECT_MOVE_MS
                        || !object_rotation_ok(rot)
                        || !object_rotation_ok(rot_to)
                        || pos.iter().chain(to.iter()).any(|v| !v.is_finite()))
                {
                    return None;
                }
                r.finish(Outbound::ObjectState {
                    event_id,
                    object_id,
                    active,
                    model,
                    pos,
                    rot,
                    interior,
                    attach_kind,
                    attach_id,
                    move_ms,
                    to,
                    rot_to,
                    rev,
                    bone,
                    broken,
                    collision,
                    scale,
                    pose_rev,
                    materials,
                })
            }
            PKT_ACTOR_STATE => {
                let mut r = Reader::new(payload);
                let (event_id, actor_id) = (r.u32()?, r.u32()?);
                let active = r.flag()?;
                let model = r.u32()?;
                let variant = r.u16()?;
                let pos = r.vec3()?;
                let heading = r.f32()?;
                let (rev, anim_rev) = (r.u32()?, r.u32()?);
                let (lib, name) = (r.anim_name()?, r.anim_name()?);
                let delta = r.f32()?;
                let flags = r.u8()?;
                let (time, elapsed_ms) = (r.u32()?, r.u32()?);
                let (weapon, aim) = (r.u8()?, r.u8()?);
                let aim_pos = r.vec3()?;
                let (aim_player, aim_player_token, vehicle_id) = (r.u32()?, r.u32()?, r.u32()?);
                let seat = r.u8()?;
                let on_ground = r.flag()?;
                let mut clothes = [0u16; CLOTHING_SLOTS];
                for item in &mut clothes {
                    *item = r.u16()?;
                }
                let combat = r.u8()?;
                let animated = lib[0] != 0;
                if active
                    && (variant == 0
                        || pos.iter().any(|v| !v.is_finite())
                        || !actor_heading_ok(heading)
                        || animated != (name[0] != 0)
                        || (animated && !(delta.is_finite() && delta > 0.0))
                        || (weapon != 0 && !is_actor_weapon(weapon))
                        || aim > ACTOR_AIM_PLAYER
                        || aim_pos.iter().any(|v| !v.is_finite())
                        || (vehicle_id == 0 && seat != 0)
                        || !outfit_ok(&clothes)
                        || combat & !ACTOR_COMBAT_BITS != 0)
                {
                    return None;
                }
                r.finish(Outbound::ActorState {
                    event_id,
                    actor_id,
                    active,
                    model,
                    variant,
                    pos,
                    heading,
                    rev,
                    anim_rev,
                    lib,
                    name,
                    delta,
                    flags,
                    time,
                    elapsed_ms,
                    weapon,
                    aim,
                    aim_pos,
                    aim_player,
                    aim_player_token,
                    vehicle_id,
                    seat,
                    on_ground,
                    clothes,
                    combat,
                })
            }
            PKT_EFFECT_STATE => {
                let mut r = Reader::new(payload);
                let (event_id, effect_id) = (r.u32()?, r.u32()?);
                let active = r.flag()?;
                let effect = r.u8()?;
                let pos = r.vec3()?;
                let attach_kind = r.u8()?;
                let (attach_id, remaining_ms) = (r.u32()?, r.u32()?);
                if active && !effect_ok(effect, pos, attach_kind, remaining_ms) {
                    return None;
                }
                r.finish(Outbound::EffectState {
                    event_id,
                    effect_id,
                    active,
                    effect,
                    pos,
                    attach_kind,
                    attach_id,
                    remaining_ms,
                })
            }
            PKT_WORLD_WEAPON_STATE => {
                let mut r = Reader::new(payload);
                let (event_id, weapon_id) = (r.u32()?, r.u32()?);
                let active = r.flag()?;
                let weapon = r.u8()?;
                let pos = r.vec3()?;
                let rot = r.vec3()?;
                let interior = r.u8()?;
                let rev = r.u32()?;
                let aim = WorldWeaponAim::read(&mut r)?;
                let firing = r.flag()?;
                let shots = r.u32()?;
                let interval_ms = r.u16()?;
                if active && !world_weapon_ok(weapon, pos, rot, interval_ms) {
                    return None;
                }
                r.finish(Outbound::WorldWeaponState {
                    event_id,
                    weapon_id,
                    active,
                    weapon,
                    pos,
                    rot,
                    interior,
                    rev,
                    aim,
                    firing,
                    shots,
                    interval_ms,
                })
            }
            PKT_GANG_ZONE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let zone_id = r.u32()?;
                let active = r.flag()?;
                let flashing = r.flag()?;
                let color = r.u32()?;
                let alpha = r.u8()?;
                let flash_color = r.u32()?;
                let min = [r.f32()?, r.f32()?];
                let max = [r.f32()?, r.f32()?];
                let rev = r.u32()?;
                if active && !gang_zone_ok(min, max, color, flash_color) {
                    return None;
                }
                let packet = Outbound::GangZone {
                    event_id,
                    zone_id,
                    active,
                    flashing,
                    color,
                    alpha,
                    flash_color,
                    min,
                    max,
                    rev,
                };
                r.finish(packet)
            }
            PKT_COLSHAPE_SHAPE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let colshape_id = r.u32()?;
                let active = r.flag()?;
                let form = r.u8()?;
                let a = [r.f32()?, r.f32()?, r.f32()?];
                let b = [r.f32()?, r.f32()?, r.f32()?];
                let rev = r.u32()?;
                let points = r.u16()?;
                let first = r.u16()?;
                let count = r.u8()?;
                let part = (0..count)
                    .map(|_| Some([r.f32()?, r.f32()?]))
                    .collect::<Option<Vec<[f32; 2]>>>()?;
                let polygon = active && form == COLSHAPE_POLYGON;
                let in_world = |p: &[f32; 2]| pos_in_world([p[0], p[1], a[2]]) && pos_in_world([p[0], p[1], b[2]]);
                let shape_ok = !active || colshape_shape_ok(form, a, b);
                let points_ok = if polygon {
                    points > 0 && colshape_points_ok(points, first, part.len()) && part.iter().all(in_world)
                } else {
                    points == 0 && first == 0 && part.is_empty()
                };
                if !shape_ok || !points_ok {
                    return None;
                }
                let packet = Outbound::ColshapeShape {
                    event_id,
                    colshape_id,
                    active,
                    form,
                    a,
                    b,
                    rev,
                    points,
                    first,
                    part,
                };
                r.finish(packet)
            }
            PKT_BUILDING_REMOVAL => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let removal_id = r.u32()?;
                let active = r.flag()?;
                let model = r.i32()?;
                let pos = [r.f32()?, r.f32()?, r.f32()?];
                let radius = r.f32()?;
                if active && !building_removal_ok(model, pos, radius) {
                    return None;
                }
                let packet = Outbound::BuildingRemoval {
                    event_id,
                    removal_id,
                    active,
                    model,
                    pos,
                    radius,
                };
                r.finish(packet)
            }
            PKT_WATER_LEVEL => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let set = r.flag()?;
                let level = r.f32()?;
                if set && !sea_level_ok(level) {
                    return None;
                }
                r.finish(Outbound::WaterLevel {
                    event_id,
                    sea: set.then_some(level),
                })
            }
            PKT_WORLD_GRAVITY => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let gravity = r.f32().filter(|&g| gravity_ok(g))?;
                r.finish(Outbound::WorldGravity { event_id, gravity })
            }
            PKT_WORLD_PROPERTIES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let properties = r.u8().filter(|p| p & !WORLD_PROPERTIES == 0)?;
                r.finish(Outbound::WorldProperties { event_id, properties })
            }
            PKT_WORLD_CEILINGS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let set = r.u8().filter(|s| s & !(CEILING_JETPACK | CEILING_AIRCRAFT) == 0)?;
                let (jetpack, aircraft) = (r.f32()?, r.f32()?);
                let ceilings = Ceilings {
                    jetpack: (set & CEILING_JETPACK != 0).then_some(jetpack),
                    aircraft: (set & CEILING_AIRCRAFT != 0).then_some(aircraft),
                };
                if !ceilings_ok(&ceilings) {
                    return None;
                }
                r.finish(Outbound::WorldCeilings { event_id, ceilings })
            }
            PKT_WORLD_GAME_SPEED => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let speed = r.f32().filter(|&s| game_speed_ok(s))?;
                r.finish(Outbound::WorldGameSpeed { event_id, speed })
            }
            PKT_TRAFFIC_LIGHTS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let lights = match [r.u8()?, r.u8()?, r.u8()?] {
                    [TRAFFIC_LIGHT_CYCLE, TRAFFIC_LIGHT_CYCLE, TRAFFIC_LIGHT_CYCLE] => TrafficLights::Cycle,
                    [north_south, east_west, pedestrians] => TrafficLights::Fixed {
                        north_south: TrafficLight::from_wire(north_south)?,
                        east_west: TrafficLight::from_wire(east_west)?,
                        pedestrians: PedestrianLight::from_wire(pedestrians)?,
                    },
                };
                let phase_ms = r.u16().filter(|&p| p < TRAFFIC_CYCLE_MS)?;
                r.finish(Outbound::TrafficLights {
                    event_id,
                    lights,
                    phase_ms,
                })
            }
            PKT_ENTITY_TEXTURES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let kind = r.u8()?;
                let id = r.u32()?;
                let player_token = r.u32()?;
                let count = r.u8()?;
                let entries: [u8; ENTITY_TEXTURES_BODY_LEN] = r.array()?;
                if !entity_textures_ok(kind, count, &entries) || (kind != ENTITY_PLAYER && player_token != 0) {
                    return None;
                }
                r.finish(Outbound::EntityTextures {
                    event_id,
                    kind,
                    id,
                    player_token,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_ENTITY_EFFECTS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let kind = r.u8()?;
                let id = r.u32()?;
                let player_token = r.u32()?;
                let count = r.u8()?;
                let entries: [u8; ENTITY_TEXTURES_BODY_LEN] = r.array()?;
                if !entity_effects_ok(kind, count, &entries) || (kind != ENTITY_PLAYER && player_token != 0) {
                    return None;
                }
                r.finish(Outbound::EntityEffects {
                    event_id,
                    kind,
                    id,
                    player_token,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_ANIMATION_REPLACEMENTS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let kind = r.u8()?;
                let id = r.u32()?;
                let player_token = r.u32()?;
                let count = r.u8()?;
                let entries: [u8; ANIMATION_REPLACEMENTS_BODY_LEN] = r.array()?;
                if !animation_replacements_ok(kind, count, &entries) || (kind != ENTITY_PLAYER && player_token != 0) {
                    return None;
                }
                r.finish(Outbound::AnimationReplacements {
                    event_id,
                    kind,
                    id,
                    player_token,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_MODEL_DRAW_DISTANCES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let count = r.u8()?;
                let entries: [u8; MODEL_DRAW_DISTANCES_BODY_LEN] = r.array()?;
                if !model_draw_distances_ok(count, &entries) {
                    return None;
                }
                r.finish(Outbound::ModelDrawDistances {
                    event_id,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_MODEL_HOURS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let count = r.u8()?;
                let entries: [u8; MODEL_HOURS_BODY_LEN] = r.array()?;
                if !model_hours_entries_ok(count, &entries) {
                    return None;
                }
                r.finish(Outbound::ModelHours {
                    event_id,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_MODEL_PHYSICS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let count = r.u8()?;
                let entries: [u8; MODEL_PHYSICS_BODY_LEN] = r.array()?;
                if !model_physics_entries_ok(count, &entries) {
                    return None;
                }
                r.finish(Outbound::ModelPhysics {
                    event_id,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_SURFACE_PROPERTIES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let count = r.u8()?;
                let entries: [u8; SURFACE_PROPERTIES_BODY_LEN] = r.array()?;
                if !surface_properties_entries_ok(count, &entries) {
                    return None;
                }
                r.finish(Outbound::SurfaceProperties {
                    event_id,
                    count,
                    entries: Box::new(entries),
                })
            }
            PKT_SET_TIME => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let hours = r.u8()?;
                let minutes = r.u8()?;
                let packet = Outbound::SetTime {
                    event_id,
                    hours,
                    minutes,
                };
                r.finish(packet)
            }
            PKT_SET_WEATHER => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let weather = r.u8()?;
                let packet = Outbound::SetWeather { event_id, weather };
                r.finish(packet)
            }
            PKT_RUN_CLOCK => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let hours = r.u8()?;
                let minutes = r.u8()?;
                let minute_ms = r.u32()?;
                let packet = Outbound::RunClock {
                    event_id,
                    hours,
                    minutes,
                    minute_ms,
                };
                r.finish(packet)
            }
            PKT_GARAGE_DOORS => {
                let mut r = Reader::new(payload);
                let packet = Outbound::GarageDoors {
                    event_id: r.u32()?,
                    open: r.u64()?,
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
}
