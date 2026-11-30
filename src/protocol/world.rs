//! World packets: time, weather, pickups, objects, actors, effects and world elements (docs/protocol/world.md).

use super::*;

/// `ColshapeShape.form`.
pub const COLSHAPE_SPHERE: u8 = 0;

pub const COLSHAPE_CYLINDER: u8 = 1;

pub const COLSHAPE_BOX: u8 = 2;

/// The largest radius and height of a colshape, m: twice the world's half extent.
pub const COLSHAPE_MAX_SIZE: f32 = 12_000.0;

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

const PKT_PLAYER_WAYPOINT: u8 = 0x9D;

const PKT_SET_WAYPOINT: u8 = 0x9E;

const PKT_ACTOR_STATE: u8 = 0xA8;

const PKT_EFFECT_STATE: u8 = 0xAE;

const PKT_LABEL_3D: u8 = 0x66;

const PKT_CHECKPOINT: u8 = 0x67;

const PKT_BLIP: u8 = 0x68;

const PKT_GANG_ZONE: u8 = 0x71;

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

/// `ObjectState` bounds: an offset from the parent, a rotation in degrees and a movement's time.
pub const MAX_OBJECT_OFFSET: f32 = 1000.0;

pub const MAX_OBJECT_ROTATION: f32 = 3600.0;

pub const MAX_OBJECT_MOVE_MS: u32 = 3_600_000;

/// `ObjectState.bone`: 0 is the player's root, 1..=MAX_OBJECT_BONE a body bone.
pub const MAX_OBJECT_BONE: u8 = 17;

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
/// box's min below its max, the fields a form does not use 0. Where it may stand is the server's own check.
pub fn colshape_shape_ok(form: u8, a: [f32; 3], b: [f32; 3]) -> bool {
    let size_ok = |v: f32| v > 0.0 && v <= COLSHAPE_MAX_SIZE;
    a.iter().chain(b.iter()).all(|v| v.is_finite())
        && match form {
            COLSHAPE_SPHERE => size_ok(b[0]) && b[1] == 0.0 && b[2] == 0.0,
            COLSHAPE_CYLINDER => size_ok(b[0]) && size_ok(b[1]) && b[2] == 0.0,
            COLSHAPE_BOX => (0..3).all(|i| a[i] < b[i]),
            _ => false,
        }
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

/// Weapons an actor holds: melee weapons and hand guns up to the rifle (no sniper rifle, heavy or thrown weapon, no
/// tool), all held and aimed the same way on every copy.
pub const fn is_actor_weapon(weapon: u8) -> bool {
    matches!(weapon, 1..=15 | 22..=33)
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

/// How far from the origin a position may be on x and y: past the map, within what every client can hold.
pub(crate) const WORLD_HALF_EXTENT: f32 = 6000.0;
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
            } => {
                let mut b = Writer::new(PKT_COLSHAPE_SHAPE);
                b.put(event_id);
                b.put(colshape_id);
                b.u8(u8::from(active));
                b.u8(form);
                b.vec3(&a);
                b.vec3(&far);
                b.put(rev);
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
                        || (vehicle_id == 0 && seat != 0))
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
                if active && !colshape_shape_ok(form, a, b) {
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
