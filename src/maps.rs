//! Map documents: `maps/<name>.toml` in a resource's directory. A document is read and written as a whole and only by the
//! resource that holds it; this is no file API. See docs/adr/0043-edit-session-and-map-documents.md.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::colshapes::ColshapeForm;
use crate::effects::EffectKind;
use crate::object_models::{is_object_model, is_pickup_model, is_placeable_model, model_scalable, scale_fits};
use crate::objects::MAX_ATTACH_DEPTH;
use crate::objects::MAX_MATERIAL_SOURCES;
use crate::pickups::PickupBehavior;
use crate::protocol::{
    BUILDING_ANY_MODEL, SATCHEL_OBJECT_MODEL, building_removal_ok, gang_zone_area_ok, pickup_pos_in_world, pos_in_world,
};
use crate::protocol::{
    CHECKPOINT_AIR, CHECKPOINT_AIR_FINISH, CHECKPOINT_NORMAL, CHECKPOINT_RACE, CHECKPOINT_RACE_FINISH,
    COLSHAPE_MAX_SIZE, LABEL_TEXT_LEN, MARKER_TEXT_LEN, MAX_BLIP_SIZE, MAX_BLIP_SPRITE, MAX_CHECKPOINT_RADIUS,
    MAX_LABEL_DRAW_DISTANCE, MAX_OBJECT_MATERIAL_SLOT, MIN_BLIP_SIZE, ObjectMaterial, UI_COLOR_MAX, UI_ICONS,
    VEHICLE_MAX_COLOR, VEHICLE_PLATE_LEN, object_offset_ok, object_rotation_ok, object_scale_ok, plate_is_valid,
};
use crate::protocol::{VEHICLE_FULL_HEALTH, VEHICLE_MAX_HEALTH, vehicle_health_ok};
use crate::sdk::{
    BLIP_DRAW_DISTANCES, DEFAULT_GANG_ZONE_ALPHA, DEFAULT_LABEL_DRAW_DISTANCE, DEFAULT_OBJECT_STREAM_DISTANCE,
    MAX_OBJECT_STREAM_DISTANCE, PICKUP_SCALES,
};
use crate::text::sanitize_chat;
use crate::{vehicle_models, vehicle_tuning};

mod scenario;

pub use scenario::{Action, Compare, Condition, Motion, Scenario, Scope, Target, Trigger, VarValue, broken_rules};

pub const MAP_VERSION: i64 = 1;
/// The version of a document with a `scenario` section or a `spawn` field (ADR 0077).
pub const MAP_VERSION_SCENARIO: i64 = 2;
pub const MAX_MAP_OBJECTS: usize = crate::objects::MAX_OBJECTS;
pub const MAX_MAP_POINTS: usize = 512;
pub const MAX_MAP_VEHICLES: usize = 256;
pub const MAX_MAP_PICKUPS: usize = 256;
pub const MAX_MAP_LABELS: usize = 256;
pub const MAX_MAP_BLIPS: usize = 256;
pub const MAX_MAP_MARKERS: usize = 256;
pub const MAX_MAP_GANG_ZONES: usize = 256;
pub const MAX_MAP_BUILDING_REMOVALS: usize = 256;
pub const MAX_MAP_COLSHAPES: usize = 256;
pub const MAX_MAP_CHECKPOINTS: usize = 512;
/// A resource's limit of effects (`MAX_EFFECTS_PER_OWNER`).
pub const MAX_MAP_EFFECTS: usize = 1024;
/// A checkpoint's kinds by their wire value.
pub const CHECKPOINT_KINDS: [(&str, u8); 5] = [
    ("normal", CHECKPOINT_NORMAL),
    ("race", CHECKPOINT_RACE),
    ("race_finish", CHECKPOINT_RACE_FINISH),
    ("air", CHECKPOINT_AIR),
    ("air_finish", CHECKPOINT_AIR_FINISH),
];
const DEFAULT_CHECKPOINT_RADIUS: f32 = 3.0;
const DEFAULT_CHECKPOINT_COLOR: u32 = 0xFF_0000;
const WHITE: u32 = 0xFF_FFFF;
const MAX_RESPAWN_DELAY: i64 = crate::sdk::MAX_VEHICLE_RESPAWN_DELAY as i64;
// Far above what the entity limits produce: it only keeps a stray file out of memory.
const MAX_MAP_BYTES: u64 = 32 * 1024 * 1024;
const MAX_NAME_LEN: usize = 64;
const MAX_ID_LEN: usize = 64;
const MAX_KIND_LEN: usize = 32;
const MAX_INTERIOR: i64 = 255;
const MAPS_DIR: &str = "maps";
const AUTOSAVE_DIR: &str = ".autosave";

/// The model of a map object: one of the game's, or a model of a resource by name (ADR 0074), which `load_map` finds
/// among the running resources.
#[derive(Debug, Clone, PartialEq)]
pub enum MapModel {
    Game(u16),
    Resource { resource: String, model: String },
}

impl From<u16> for MapModel {
    fn from(model: u16) -> Self {
        MapModel::Game(model)
    }
}

/// `resource/model`: two names of `[a-z0-9_-]`, 1..31 bytes each.
fn resource_model_ref(text: &str) -> Option<MapModel> {
    let (resource, model) = text.split_once('/')?;
    (crate::protocol::resource_name_str_ok(resource) && crate::protocol::resource_name_str_ok(model)).then(|| {
        MapModel::Resource {
            resource: resource.to_string(),
            model: model.to_string(),
        }
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapObject {
    pub id: String,
    pub model: MapModel,
    pub pos: [f32; 3], // the offset when attached
    pub rot: [f32; 3],
    pub interior: i32,         // a parent's when attached
    pub parent: Option<usize>, // index in `MapDocument::objects`, always an earlier one
    pub stream_distance: f32,
    pub scale: f32,                     // times the model's size, as `Object:set_scale`
    pub materials: Vec<ObjectMaterial>, // by slot, each slot once, as `Object:set_material`
    pub collision: bool,                // as `Object:set_collision`
    pub spawn: bool,                    // false: it waits for `Map:spawn`
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapPoint {
    pub id: String,
    pub kind: String,
    pub pos: [f32; 3],
    pub heading: f32,
    pub interior: i32,
    pub attrs: toml::Table,
}

/// A vehicle as the map starts it. `attrs` are the mode's to read; the core applies the rest.
#[derive(Debug, Clone, PartialEq)]
pub struct MapVehicle {
    pub id: String,
    pub model: u16,
    pub pos: [f32; 3],
    pub rot: [f32; 3], // pitch, roll, heading, as `set_vehicle_rotation` takes them
    pub interior: i32,
    pub colors: [u8; 2],
    pub paintjob: Option<u8>,
    pub components: Vec<u16>,
    pub plate: Option<String>,
    pub locked: bool,
    pub siren: Option<bool>, // None: the model's own
    pub health: f32,
    pub frozen: bool,
    pub respawn_delay: u32, // seconds, 0 = none
    pub spawn: bool,        // false: it waits for `Map:spawn`
    pub attrs: toml::Table,
}

/// A pickup as the map starts it. Its effect is the mode's, found by `id` and `attrs`.
#[derive(Debug, Clone, PartialEq)]
pub struct MapPickup {
    pub id: String,
    pub model: u32,
    pub pos: [f32; 3],
    pub interior: i32,
    pub behavior: PickupBehavior,
    pub respawn_delay: u32, // seconds, 0 = none; a collectible's only
    pub scale: f32,
    pub highlight: bool,
    pub spawn: bool, // false: it waits for `Map:spawn`
    pub attrs: toml::Table,
}

/// A 3D text label on a coordinate, shown to everyone in the map's world.
#[derive(Debug, Clone, PartialEq)]
pub struct MapLabel {
    pub id: String,
    pub pos: [f32; 3],
    pub interior: i32,
    pub text: String,
    pub color: u32,
    pub draw_distance: f32,
    pub attrs: toml::Table,
}

/// A map blip on a coordinate; `icon` 0 is the colored dot. The rest as in `BlipParams`.
#[derive(Debug, Clone, PartialEq)]
pub struct MapBlip {
    pub id: String,
    pub pos: [f32; 3],
    pub interior: i32,
    pub icon: u8,
    pub color: u32,
    pub size: f32,
    pub pulse: bool,
    pub short_range: bool,
    pub draw_distance: Option<f32>,
    pub attrs: toml::Table,
}

/// An on-screen marker on a coordinate. `icon` indexes `UI_ICONS`; no `color` takes the theme's.
#[derive(Debug, Clone, PartialEq)]
pub struct MapMarker {
    pub id: String,
    pub pos: [f32; 3],
    pub interior: i32,
    pub icon: u8,
    pub text: String,
    pub color: Option<u32>,
    pub attrs: toml::Table,
}

/// A gang zone: a rectangle of the world on the radar and the map, with no height.
#[derive(Debug, Clone, PartialEq)]
pub struct MapGangZone {
    pub id: String,
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub interior: i32,
    pub color: u32,
    pub alpha: u8,
    pub attrs: toml::Table,
}

/// A removal of the game's buildings: those of `model` (every model when None) whose origin lies within `radius` of
/// `pos` (ADR 0071).
#[derive(Debug, Clone, PartialEq)]
pub struct MapBuildingRemoval {
    pub id: String,
    pub model: Option<u16>,
    pub pos: [f32; 3],
    pub radius: f32,
    pub interior: i32,
    pub attrs: toml::Table,
}

/// A preset effect that plays at its place until the map is unloaded.
#[derive(Debug, Clone, PartialEq)]
pub struct MapEffect {
    pub id: String,
    pub kind: EffectKind,
    pub pos: [f32; 3],
    pub interior: i32,
    pub attrs: toml::Table,
}

/// A colshape: a volume the server watches, seen by nobody.
#[derive(Debug, Clone, PartialEq)]
pub struct MapColshape {
    pub id: String,
    pub form: ColshapeForm,
    pub interior: i32,
    pub attrs: toml::Table,
}

/// A checkpoint as the mode hands it to a player: the map places none of its own. `next` names another checkpoint of the
/// map, where a race checkpoint points.
#[derive(Debug, Clone, PartialEq)]
pub struct MapCheckpoint {
    pub id: String,
    pub kind: u8,
    pub pos: [f32; 3],
    pub radius: f32,
    pub color: u32,
    pub next: Option<String>,
    pub interior: i32,
    pub attrs: toml::Table,
}

/// What a document places. Its other sections are the caller's: they stay in the table it was parsed from.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MapDocument {
    pub objects: Vec<MapObject>,
    pub points: Vec<MapPoint>,
    pub vehicles: Vec<MapVehicle>,
    pub pickups: Vec<MapPickup>,
    pub labels: Vec<MapLabel>,
    pub blips: Vec<MapBlip>,
    pub markers: Vec<MapMarker>,
    pub gang_zones: Vec<MapGangZone>,
    pub building_removals: Vec<MapBuildingRemoval>,
    pub colshapes: Vec<MapColshape>,
    pub checkpoints: Vec<MapCheckpoint>,
    pub effects: Vec<MapEffect>,
    pub scenario: Option<Scenario>,
}

impl MapDocument {
    /// The object `id` if it stands alone: neither attached nor carrying anything, so `Map:spawn` can make it again.
    pub fn spawnable_object(&self, id: &str) -> Option<&MapObject> {
        let at = self.objects.iter().position(|o| o.id == id)?;
        let object = &self.objects[at];
        let carries = self.objects.iter().any(|o| o.parent == Some(at));
        (object.parent.is_none() && !carries).then_some(object)
    }

    /// The document without what waits for `Map:spawn`: what `load_map` places.
    pub fn placed(&self) -> MapDocument {
        // A waiting object is neither attached nor a parent, so the parents' indices only shift past the removed ones.
        let mut index = Vec::with_capacity(self.objects.len());
        let mut kept = 0;
        for object in &self.objects {
            index.push(kept);
            kept += usize::from(object.spawn);
        }
        MapDocument {
            objects: self
                .objects
                .iter()
                .filter(|o| o.spawn)
                .map(|o| MapObject {
                    parent: o.parent.map(|at| index[at]),
                    ..o.clone()
                })
                .collect(),
            vehicles: self.vehicles.iter().filter(|v| v.spawn).cloned().collect(),
            pickups: self.pickups.iter().filter(|p| p.spawn).cloned().collect(),
            ..self.clone()
        }
    }
}

fn number(value: Option<&toml::Value>, what: &str) -> Result<f32, String> {
    let v = match value {
        Some(toml::Value::Float(v)) => *v as f32,
        Some(toml::Value::Integer(v)) => *v as f32,
        _ => return Err(format!("{what} must be a number")),
    };
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("{what} must be finite"))
    }
}

fn vec3(value: Option<&toml::Value>, what: &str) -> Result<[f32; 3], String> {
    match value.and_then(toml::Value::as_array).map(Vec::as_slice) {
        Some([x, y, z]) => Ok([number(Some(x), what)?, number(Some(y), what)?, number(Some(z), what)?]),
        _ => Err(format!("{what} must be three numbers")),
    }
}

fn vec2(value: Option<&toml::Value>, what: &str) -> Result<[f32; 2], String> {
    match value.and_then(toml::Value::as_array).map(Vec::as_slice) {
        Some([x, y]) => Ok([number(Some(x), what)?, number(Some(y), what)?]),
        _ => Err(format!("{what} must be two numbers")),
    }
}

fn text_id(entry: &toml::Table, what: &str) -> Result<String, String> {
    let id = entry
        .get("id")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("{what} has no id"))?;
    let valid = !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if valid {
        Ok(id.to_string())
    } else {
        Err(format!(
            "{what} id '{id}' must be 1..{MAX_ID_LEN} of letters, digits, - and _"
        ))
    }
}

fn interior(entry: &toml::Table, what: &str) -> Result<i32, String> {
    match entry.get("interior") {
        None => Ok(0),
        Some(toml::Value::Integer(v)) if (0..=MAX_INTERIOR).contains(v) => Ok(*v as i32),
        Some(_) => Err(format!("{what}: interior must be 0..{MAX_INTERIOR}")),
    }
}

fn flag(entry: &toml::Table, key: &str, what: &str) -> Result<Option<bool>, String> {
    match entry.get(key) {
        None => Ok(None),
        Some(toml::Value::Boolean(v)) => Ok(Some(*v)),
        Some(_) => Err(format!("{what}: {key} must be true or false")),
    }
}

fn attrs(entry: &toml::Table, what: &str) -> Result<toml::Table, String> {
    match entry.get("attrs") {
        None => Ok(toml::Table::new()),
        Some(toml::Value::Table(t)) => Ok(t.clone()),
        Some(_) => Err(format!("{what}: attrs must be a table")),
    }
}

fn entries<'a>(document: &'a toml::Table, key: &str, cap: usize) -> Result<Vec<&'a toml::Table>, String> {
    let list = match document.get(key) {
        None => return Ok(Vec::new()),
        // Lua cannot tell an emptied list from an empty table, so a resource saves one as the other.
        Some(toml::Value::Table(t)) if t.is_empty() => return Ok(Vec::new()),
        Some(toml::Value::Array(list)) => list,
        Some(_) => return Err(format!("{key} must be a list")),
    };
    if list.len() > cap {
        return Err(format!("{} {key} entries, the limit is {cap}", list.len()));
    }
    list.iter()
        .map(|v| v.as_table().ok_or_else(|| format!("each {key} must be a table")))
        .collect()
}

fn parse_object(entry: &toml::Table) -> Result<(MapObject, Option<String>), String> {
    let id = text_id(entry, "object")?;
    let what = format!("object '{id}'");
    let model = match entry.get("model") {
        Some(toml::Value::String(text)) => {
            resource_model_ref(text).ok_or_else(|| format!("{what}: a resource model is named 'resource/model'"))?
        }
        other => other
            .and_then(toml::Value::as_integer)
            .and_then(|m| u16::try_from(m).ok())
            .filter(|m| is_placeable_model(*m))
            .map(MapModel::Game)
            .ok_or_else(|| format!("{what}: not an object model"))?,
    };
    let pos = vec3(entry.get("pos"), &format!("{what}: pos"))?;
    let rot = vec3(entry.get("rot"), &format!("{what}: rot"))?;
    if !object_rotation_ok(rot) {
        return Err(format!("{what}: rot is out of range"));
    }
    let parent = match entry.get("parent") {
        None => None,
        Some(toml::Value::String(p)) => Some(p.clone()),
        Some(_) => return Err(format!("{what}: parent must be an object id")),
    };
    if parent.is_some() {
        if entry.contains_key("interior") {
            return Err(format!("{what}: an attached object takes its parent's interior"));
        }
        if !object_offset_ok(pos) {
            return Err(format!("{what}: the offset is out of range"));
        }
    } else if !pos_in_world(pos) {
        return Err(format!("{what}: pos is outside the world"));
    }
    let stream_distance = match entry.get("stream_distance") {
        None => DEFAULT_OBJECT_STREAM_DISTANCE,
        some => number(some, &format!("{what}: stream_distance"))?,
    };
    if stream_distance <= 0.0 || stream_distance > MAX_OBJECT_STREAM_DISTANCE {
        return Err(format!("{what}: stream_distance is out of range"));
    }
    let scale = match entry.get("scale") {
        None => 1.0,
        some => number(some, &format!("{what}: scale"))?,
    };
    if !object_scale_ok(scale) {
        return Err(format!("{what}: scale must be from 0.1 to 10"));
    }
    match &model {
        MapModel::Game(model) => {
            if scale != 1.0 && !model_scalable(*model) {
                return Err(format!("{what}: model {model} keeps its own size"));
            }
            if !scale_fits(*model, scale) {
                return Err(format!(
                    "{what}: at scale {scale} it would be larger than the largest model"
                ));
            }
        }
        MapModel::Resource { .. } if scale != 1.0 => {
            return Err(format!("{what}: a resource model keeps its own size"));
        }
        MapModel::Resource { .. } => {}
    }
    if parent.is_some() && model == MapModel::Game(SATCHEL_OBJECT_MODEL) {
        return Err(format!(
            "{what}: an object of the satchel's model ({SATCHEL_OBJECT_MODEL}) cannot hang on another object"
        ));
    }
    let materials = parse_materials(entry, &what)?;
    let collision = flag(entry, "collision", &what)?.unwrap_or(true);
    let spawn = flag(entry, "spawn", &what)?.unwrap_or(true);
    if !spawn && parent.is_some() {
        return Err(format!("{what}: an attached object cannot wait for Map:spawn"));
    }
    let object = MapObject {
        id,
        model,
        pos,
        rot,
        interior: interior(entry, &what)?,
        parent: None,
        stream_distance,
        scale,
        materials,
        collision,
        spawn,
    };
    Ok((object, parent))
}

/// `materials = [{ slot, color?, model?, model_slot? }]`: the looks of an object's slots, as `Object:set_material` takes
/// them.
fn parse_materials(entry: &toml::Table, what: &str) -> Result<Vec<ObjectMaterial>, String> {
    let Some(list) = entry.get("materials") else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or_else(|| format!("{what}: materials must be a list of tables"))?;
    let mut out: Vec<ObjectMaterial> = Vec::with_capacity(list.len());
    for item in list {
        let t = item
            .as_table()
            .ok_or_else(|| format!("{what}: materials must be a list of tables"))?;
        let small = |key: &str, max: u8| -> Result<Option<u8>, String> {
            match t.get(key) {
                None => Ok(None),
                Some(v) => v
                    .as_integer()
                    .and_then(|n| u8::try_from(n).ok())
                    .filter(|n| *n <= max)
                    .map(Some)
                    .ok_or_else(|| format!("{what}: a material's {key} must be within 0..{max}")),
            }
        };
        let slot =
            small("slot", MAX_OBJECT_MATERIAL_SLOT)?.ok_or_else(|| format!("{what}: a material needs its slot"))?;
        let color = match t.get("color") {
            None => None,
            Some(v) => Some(
                v.as_integer()
                    .and_then(|c| u32::try_from(c).ok())
                    .filter(|c| *c <= 0xFF_FFFF)
                    .ok_or_else(|| format!("{what}: a material's color must be 0xRRGGBB"))?,
            ),
        };
        let model = match t.get("model") {
            None => None,
            Some(v) => Some(
                v.as_integer()
                    .and_then(|m| u16::try_from(m).ok())
                    .filter(|m| is_object_model(*m))
                    .ok_or_else(|| format!("{what}: a material's model must be an object model"))?,
            ),
        };
        let model_slot = small("model_slot", MAX_OBJECT_MATERIAL_SLOT)?;
        if model_slot.is_some() && model.is_none() {
            return Err(format!("{what}: a material's model_slot needs its model"));
        }
        if color.is_none() && model.is_none() {
            return Err(format!("{what}: a material needs a color, a model or both"));
        }
        if out.iter().any(|m| m.slot == slot) {
            return Err(format!("{what}: material slot {slot} twice"));
        }
        out.push(ObjectMaterial {
            slot,
            color,
            source: model.map(|m| (m, model_slot.unwrap_or(0))),
        });
    }
    Ok(out)
}

fn parse_point(entry: &toml::Table) -> Result<MapPoint, String> {
    let id = text_id(entry, "point")?;
    let what = format!("point '{id}'");
    let kind = entry
        .get("kind")
        .and_then(toml::Value::as_str)
        .filter(|k| !k.is_empty() && k.len() <= MAX_KIND_LEN)
        .ok_or_else(|| format!("{what}: kind must be 1..{MAX_KIND_LEN} bytes"))?
        .to_string();
    let pos = vec3(entry.get("pos"), &format!("{what}: pos"))?;
    if !pos_in_world(pos) {
        return Err(format!("{what}: pos is outside the world"));
    }
    let heading = match entry.get("heading") {
        None => 0.0,
        some => number(some, &format!("{what}: heading"))?,
    };
    let attrs = attrs(entry, &what)?;
    Ok(MapPoint {
        id,
        kind,
        pos,
        heading,
        interior: interior(entry, &what)?,
        attrs,
    })
}

fn small_int(value: &toml::Value, max: i64, what: &str) -> Result<i64, String> {
    value
        .as_integer()
        .filter(|v| (0..=max).contains(v))
        .ok_or_else(|| format!("{what} must be 0..{max}"))
}

// Everything `load_map` applies is checked here, so that the vehicle comes out whole.
fn parse_vehicle(entry: &toml::Table) -> Result<MapVehicle, String> {
    let id = text_id(entry, "vehicle")?;
    let what = format!("vehicle '{id}'");
    let model = entry
        .get("model")
        .and_then(toml::Value::as_integer)
        .and_then(|m| u16::try_from(m).ok())
        .filter(|m| vehicle_models::is_spawnable(*m) && !vehicle_models::is_train(*m))
        .ok_or_else(|| format!("{what}: not a vehicle model a map places (trains are not)"))?;
    let pos = vec3(entry.get("pos"), &format!("{what}: pos"))?;
    if !pos_in_world(pos) {
        return Err(format!("{what}: pos is outside the world"));
    }
    let rot = match entry.get("rot") {
        None => [0.0; 3],
        some => vec3(some, &format!("{what}: rot"))?,
    };
    if !object_rotation_ok(rot) {
        return Err(format!("{what}: rot is out of range"));
    }
    let colors = match entry.get("colors").map(|v| v.as_array().map(Vec::as_slice)) {
        None => [0, 0],
        Some(Some([a, b])) => [
            small_int(a, i64::from(VEHICLE_MAX_COLOR), &format!("{what}: a color"))? as u8,
            small_int(b, i64::from(VEHICLE_MAX_COLOR), &format!("{what}: a color"))? as u8,
        ],
        Some(_) => return Err(format!("{what}: colors must be two color indices")),
    };
    let paintjob = match entry.get("paintjob") {
        None => None,
        Some(v) => {
            let count = vehicle_tuning::paintjobs(model);
            if count == 0 {
                return Err(format!("{what}: model {model} has no paintjob"));
            }
            Some(small_int(v, i64::from(count) - 1, &format!("{what}: paintjob"))? as u8)
        }
    };
    let components = match entry.get("components") {
        None => Vec::new(),
        Some(toml::Value::Array(list)) => {
            let mut slots = HashSet::new();
            let mut out = Vec::with_capacity(list.len());
            for value in list {
                let component = value
                    .as_integer()
                    .and_then(|c| u16::try_from(c).ok())
                    .filter(|c| vehicle_tuning::fits(model, *c))
                    .ok_or_else(|| format!("{what}: a component that does not fit model {model}"))?;
                let slot = vehicle_tuning::component_slot(component).expect("a fitting component has a slot");
                if !slots.insert(slot) {
                    return Err(format!("{what}: two components in one slot"));
                }
                out.push(component);
            }
            out
        }
        Some(_) => return Err(format!("{what}: components must be a list")),
    };
    let plate = match entry.get("plate") {
        None => None,
        Some(toml::Value::String(text)) if !text.is_empty() && text.len() <= VEHICLE_PLATE_LEN => {
            let mut padded = [b' '; VEHICLE_PLATE_LEN];
            padded[..text.len()].copy_from_slice(text.as_bytes());
            if !plate_is_valid(&padded) {
                return Err(format!("{what}: the plate has a character a plate cannot show"));
            }
            Some(text.clone())
        }
        Some(_) => return Err(format!("{what}: plate must be 1..{VEHICLE_PLATE_LEN} characters")),
    };
    let siren = flag(entry, "siren", &what)?;
    if siren == Some(true) && !vehicle_models::siren_capable(model) {
        return Err(format!("{what}: model {model} cannot have a siren"));
    }
    let health = match entry.get("health") {
        None => VEHICLE_FULL_HEALTH,
        some => number(some, &format!("{what}: health"))?,
    };
    if !vehicle_health_ok(health) {
        return Err(format!("{what}: health must be 0..{VEHICLE_MAX_HEALTH}"));
    }
    let respawn_delay = match entry.get("respawn_delay") {
        None => 0,
        Some(v) => small_int(v, MAX_RESPAWN_DELAY, &format!("{what}: respawn_delay"))? as u32,
    };
    Ok(MapVehicle {
        id,
        model,
        pos,
        rot,
        interior: interior(entry, &what)?,
        colors,
        paintjob,
        components,
        plate,
        locked: flag(entry, "locked", &what)?.unwrap_or(false),
        siren,
        health,
        frozen: flag(entry, "frozen", &what)?.unwrap_or(false),
        respawn_delay,
        spawn: flag(entry, "spawn", &what)?.unwrap_or(true),
        attrs: attrs(entry, &what)?,
    })
}

fn parse_pickup(entry: &toml::Table) -> Result<MapPickup, String> {
    let id = text_id(entry, "pickup")?;
    let what = format!("pickup '{id}'");
    let model = entry
        .get("model")
        .and_then(toml::Value::as_integer)
        .and_then(|m| u32::try_from(m).ok())
        .filter(|m| is_pickup_model(*m))
        .ok_or_else(|| format!("{what}: not a model a pickup shows"))?;
    let pos = vec3(entry.get("pos"), &format!("{what}: pos"))?;
    if !pickup_pos_in_world(pos) {
        return Err(format!("{what}: pos is outside the pickups' world"));
    }
    let behavior = match entry.get("behavior").map(toml::Value::as_str) {
        None | Some(Some("collectible")) => PickupBehavior::Collectible,
        Some(Some("static")) => PickupBehavior::Static,
        Some(_) => return Err(format!("{what}: behavior must be collectible or static")),
    };
    let respawn_delay = match entry.get("respawn_delay") {
        None => 0,
        Some(v) => small_int(v, MAX_RESPAWN_DELAY, &format!("{what}: respawn_delay"))? as u32,
    };
    if respawn_delay > 0 && behavior == PickupBehavior::Static {
        return Err(format!(
            "{what}: a static pickup is never collected, so it does not respawn"
        ));
    }
    let scale = match entry.get("scale") {
        None => 1.0,
        some => number(some, &format!("{what}: scale"))?,
    };
    if !PICKUP_SCALES.contains(&scale) {
        return Err(format!("{what}: scale must be 0.1..10"));
    }
    Ok(MapPickup {
        id,
        model,
        pos,
        interior: interior(entry, &what)?,
        behavior,
        respawn_delay,
        scale,
        highlight: flag(entry, "highlight", &what)?.unwrap_or(true),
        spawn: flag(entry, "spawn", &what)?.unwrap_or(true),
        attrs: attrs(entry, &what)?,
    })
}

fn color(entry: &toml::Table, what: &str) -> Result<Option<u32>, String> {
    match entry.get("color") {
        None => Ok(None),
        Some(v) => Ok(Some(
            small_int(v, i64::from(UI_COLOR_MAX), &format!("{what}: color"))? as u32
        )),
    }
}

fn world_pos(entry: &toml::Table, what: &str) -> Result<[f32; 3], String> {
    let pos = vec3(entry.get("pos"), &format!("{what}: pos"))?;
    if pos_in_world(pos) {
        Ok(pos)
    } else {
        Err(format!("{what}: pos is outside the world"))
    }
}

fn text<'a>(entry: &'a toml::Table, what: &str) -> Result<Option<&'a str>, String> {
    match entry.get("text") {
        None => Ok(None),
        Some(toml::Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("{what}: text must be text")),
    }
}

fn parse_label(entry: &toml::Table) -> Result<MapLabel, String> {
    let id = text_id(entry, "label")?;
    let what = format!("label '{id}'");
    let text = text(entry, &what)?
        .filter(|t| !t.is_empty() && t.len() < LABEL_TEXT_LEN && !t.contains('\0'))
        .ok_or_else(|| format!("{what}: text must be 1..{} bytes", LABEL_TEXT_LEN - 1))?
        .to_string();
    let draw_distance = match entry.get("draw_distance") {
        None => DEFAULT_LABEL_DRAW_DISTANCE,
        some => number(some, &format!("{what}: draw_distance"))?,
    };
    if !(draw_distance > 0.0 && draw_distance <= MAX_LABEL_DRAW_DISTANCE) {
        return Err(format!(
            "{what}: draw_distance must be over 0, up to {MAX_LABEL_DRAW_DISTANCE}"
        ));
    }
    Ok(MapLabel {
        pos: world_pos(entry, &what)?,
        interior: interior(entry, &what)?,
        text,
        color: color(entry, &what)?.unwrap_or(WHITE),
        draw_distance,
        attrs: attrs(entry, &what)?,
        id,
    })
}

fn parse_blip(entry: &toml::Table) -> Result<MapBlip, String> {
    let id = text_id(entry, "blip")?;
    let what = format!("blip '{id}'");
    let icon = match entry.get("icon") {
        None => 0,
        Some(v) => small_int(v, i64::from(MAX_BLIP_SPRITE), &format!("{what}: icon"))? as u8,
    };
    let size = match entry.get("size") {
        None => 1.0,
        some => number(some, &format!("{what}: size"))?,
    };
    if !(MIN_BLIP_SIZE..=MAX_BLIP_SIZE).contains(&size) {
        return Err(format!("{what}: size must be {MIN_BLIP_SIZE}..{MAX_BLIP_SIZE}"));
    }
    let draw_distance = match entry.get("draw_distance") {
        None => None,
        some => Some(number(some, &format!("{what}: draw_distance"))?),
    };
    if draw_distance.is_some_and(|d| !BLIP_DRAW_DISTANCES.contains(&d)) {
        return Err(format!(
            "{what}: draw_distance must be {}..{}",
            BLIP_DRAW_DISTANCES.start(),
            BLIP_DRAW_DISTANCES.end()
        ));
    }
    Ok(MapBlip {
        pos: world_pos(entry, &what)?,
        interior: interior(entry, &what)?,
        icon,
        color: color(entry, &what)?.unwrap_or(WHITE),
        size,
        pulse: flag(entry, "pulse", &what)?.unwrap_or(false),
        short_range: flag(entry, "short_range", &what)?.unwrap_or(false),
        draw_distance,
        attrs: attrs(entry, &what)?,
        id,
    })
}

// The text is kept as `add_marker` shows it: one line without control or format characters, trimmed.
fn parse_marker(entry: &toml::Table) -> Result<MapMarker, String> {
    let id = text_id(entry, "marker")?;
    let what = format!("marker '{id}'");
    let icon = match entry.get("icon") {
        None => 0,
        Some(v) => v
            .as_str()
            .and_then(|name| UI_ICONS.iter().position(|&icon| icon == name))
            .ok_or_else(|| format!("{what}: icon must be one of {}", UI_ICONS.join(", ")))? as u8,
    };
    let text = text(entry, &what)?.unwrap_or_default();
    if text.len() >= MARKER_TEXT_LEN {
        return Err(format!("{what}: text must be up to {} bytes", MARKER_TEXT_LEN - 1));
    }
    Ok(MapMarker {
        pos: world_pos(entry, &what)?,
        interior: interior(entry, &what)?,
        icon,
        text: sanitize_chat(text.as_bytes()).unwrap_or_default(),
        color: color(entry, &what)?,
        attrs: attrs(entry, &what)?,
        id,
    })
}

fn parse_gang_zone(entry: &toml::Table) -> Result<MapGangZone, String> {
    let id = text_id(entry, "gang zone")?;
    let what = format!("gang zone '{id}'");
    let min = vec2(entry.get("min"), &format!("{what}: min"))?;
    let max = vec2(entry.get("max"), &format!("{what}: max"))?;
    if !gang_zone_area_ok(min, max) {
        return Err(format!("{what}: min must be below max on both axes, both in the world"));
    }
    let alpha = match entry.get("alpha") {
        None => DEFAULT_GANG_ZONE_ALPHA,
        Some(v) => small_int(v, i64::from(u8::MAX), &format!("{what}: alpha"))? as u8,
    };
    Ok(MapGangZone {
        min,
        max,
        interior: interior(entry, &what)?,
        color: color(entry, &what)?.unwrap_or(WHITE),
        alpha,
        attrs: attrs(entry, &what)?,
        id,
    })
}

// `model` (none: every model), `pos` and `radius`, checked as `remove_buildings` checks them.
fn parse_effect(entry: &toml::Table) -> Result<MapEffect, String> {
    let id = text_id(entry, "effect")?;
    let what = format!("effect '{id}'");
    let kind = entry
        .get("preset")
        .and_then(toml::Value::as_str)
        .and_then(EffectKind::from_name)
        .ok_or_else(|| format!("{what}: no such preset"))?;
    let pos = vec3(entry.get("pos"), &format!("{what}: pos"))?;
    if !pos_in_world(pos) {
        return Err(format!("{what}: pos is outside the world"));
    }
    Ok(MapEffect {
        kind,
        pos,
        interior: interior(entry, &what)?,
        attrs: attrs(entry, &what)?,
        id,
    })
}

fn parse_building_removal(entry: &toml::Table) -> Result<MapBuildingRemoval, String> {
    let id = text_id(entry, "building removal")?;
    let what = format!("building removal '{id}'");
    let model = match entry.get("model") {
        None => None,
        Some(v) => Some(
            v.as_integer()
                .and_then(|m| u16::try_from(m).ok())
                .filter(|m| is_object_model(*m))
                .ok_or_else(|| format!("{what}: not a model of the game's map"))?,
        ),
    };
    let pos = vec3(entry.get("pos"), &format!("{what}: pos"))?;
    let radius = number(entry.get("radius"), &format!("{what}: radius"))?;
    if !building_removal_ok(model.map_or(BUILDING_ANY_MODEL, i32::from), pos, radius) {
        return Err(format!(
            "{what}: pos must be in the world and radius above 0, up to 1000 (250 without a model)"
        ));
    }
    Ok(MapBuildingRemoval {
        model,
        pos,
        radius,
        interior: interior(entry, &what)?,
        attrs: attrs(entry, &what)?,
        id,
    })
}

// `kind` and the fields of its form: `center` and `radius`, `base`, `radius` and `height`, or `min` and `max`.
fn parse_colshape(entry: &toml::Table) -> Result<MapColshape, String> {
    let id = text_id(entry, "colshape")?;
    let what = format!("colshape '{id}'");
    let point = |key: &str| vec3(entry.get(key), &format!("{what}: {key}"));
    let size = |key: &str| number(entry.get(key), &format!("{what}: {key}"));
    let form = match entry.get("kind").and_then(toml::Value::as_str) {
        Some("sphere") => ColshapeForm::Sphere {
            center: point("center")?,
            radius: size("radius")?,
        },
        Some("cylinder") => ColshapeForm::Cylinder {
            base: point("base")?,
            radius: size("radius")?,
            height: size("height")?,
        },
        Some("box") => ColshapeForm::Box {
            min: point("min")?,
            max: point("max")?,
        },
        _ => return Err(format!("{what}: kind must be sphere, cylinder or box")),
    };
    if !form.is_valid() {
        return Err(format!(
            "{what}: it must lie in the world, with sizes above 0 and up to {COLSHAPE_MAX_SIZE} m and min below max"
        ));
    }
    Ok(MapColshape {
        form,
        interior: interior(entry, &what)?,
        attrs: attrs(entry, &what)?,
        id,
    })
}

fn parse_checkpoint(entry: &toml::Table) -> Result<MapCheckpoint, String> {
    let id = text_id(entry, "checkpoint")?;
    let what = format!("checkpoint '{id}'");
    let kind = match entry.get("kind") {
        None => CHECKPOINT_NORMAL,
        Some(v) => v
            .as_str()
            .and_then(|name| CHECKPOINT_KINDS.iter().find(|(k, _)| *k == name))
            .map(|(_, kind)| *kind)
            .ok_or_else(|| format!("{what}: kind must be normal, race, race_finish, air or air_finish"))?,
    };
    let radius = match entry.get("radius") {
        None => DEFAULT_CHECKPOINT_RADIUS,
        some => number(some, &format!("{what}: radius"))?,
    };
    if !(radius > 0.0 && radius <= MAX_CHECKPOINT_RADIUS) {
        return Err(format!(
            "{what}: radius must be above 0 and up to {MAX_CHECKPOINT_RADIUS}"
        ));
    }
    let next = match entry.get("next") {
        None => None,
        Some(toml::Value::String(next)) if *next != id => Some(next.clone()),
        Some(_) => return Err(format!("{what}: next must be the id of another checkpoint")),
    };
    Ok(MapCheckpoint {
        kind,
        pos: world_pos(entry, &what)?,
        radius,
        color: color(entry, &what)?.unwrap_or(DEFAULT_CHECKPOINT_COLOR),
        next,
        interior: interior(entry, &what)?,
        attrs: attrs(entry, &what)?,
        id,
    })
}

// Parents ahead of children, whatever the file's order; a cycle or an over-long chain refuses the document.
fn order_by_parent(parsed: Vec<(MapObject, Option<String>)>) -> Result<Vec<MapObject>, String> {
    let index: HashMap<&str, usize> = parsed
        .iter()
        .enumerate()
        .map(|(i, (o, _))| (o.id.as_str(), i))
        .collect();
    let mut depths = Vec::with_capacity(parsed.len());
    for (object, parent) in &parsed {
        let mut depth = 0;
        let mut at = parent.as_deref();
        while let Some(name) = at {
            depth += 1;
            if depth > MAX_ATTACH_DEPTH {
                return Err(format!(
                    "object '{}': the attach chain is cyclic or longer than {MAX_ATTACH_DEPTH}",
                    object.id
                ));
            }
            let up = index
                .get(name)
                .ok_or_else(|| format!("object '{}': no parent '{name}' in the map", object.id))?;
            at = parsed[*up].1.as_deref();
        }
        depths.push(depth);
    }
    let mut order: Vec<usize> = (0..parsed.len()).collect();
    order.sort_by_key(|i| depths[*i]);
    let placed: HashMap<usize, usize> = order.iter().enumerate().map(|(to, from)| (*from, to)).collect();
    Ok(order
        .iter()
        .map(|from| {
            let (object, parent) = &parsed[*from];
            let parent_at = parent.as_deref().map(|name| placed[&index[name]]);
            MapObject {
                parent: parent_at,
                ..object.clone()
            }
        })
        .collect())
}

/// The models a document's objects wear the materials of fit what the world holds.
fn check_material_sources(objects: &[MapObject]) -> Result<(), String> {
    let mut sources: HashSet<u16> = HashSet::new();
    for object in objects {
        sources.extend(object.materials.iter().filter_map(|m| m.source.map(|(model, _)| model)));
    }
    if sources.len() > MAX_MATERIAL_SOURCES {
        return Err(format!(
            "objects wear the materials of {} models, the limit is {MAX_MATERIAL_SOURCES}",
            sources.len()
        ));
    }
    Ok(())
}

/// The families whose entries may wait for `Map:spawn`.
const SPAWNABLE: [&str; 3] = ["object", "vehicle", "pickup"];

/// The lowest version that describes the document: 2 once it has a `scenario` section or a `spawn` field.
pub fn required_version(document: &toml::Table) -> i64 {
    let spawn_field = SPAWNABLE.iter().any(|family| {
        document
            .get(*family)
            .and_then(toml::Value::as_array)
            .is_some_and(|list| {
                list.iter()
                    .any(|e| e.as_table().is_some_and(|e| e.contains_key("spawn")))
            })
    });
    if spawn_field || document.contains_key("scenario") {
        MAP_VERSION_SCENARIO
    } else {
        MAP_VERSION
    }
}

/// Checks the whole document, so that loading it cannot fail half way.
pub fn parse_document(document: &toml::Table) -> Result<MapDocument, String> {
    match document.get("version").and_then(toml::Value::as_integer) {
        Some(MAP_VERSION | MAP_VERSION_SCENARIO) => {}
        Some(other) => return Err(format!("map version {other} is not supported")),
        None => return Err("the map has no version".to_string()),
    }
    if document.get("version").and_then(toml::Value::as_integer) < Some(required_version(document)) {
        return Err(format!(
            "a map with a scenario or a spawn field is version {MAP_VERSION_SCENARIO}"
        ));
    }
    let scenario = document.get("scenario").map(scenario::parse_scenario).transpose()?;
    let objects = entries(document, "object", MAX_MAP_OBJECTS)?
        .into_iter()
        .map(parse_object)
        .collect::<Result<Vec<_>, _>>()?;
    let points = entries(document, "point", MAX_MAP_POINTS)?
        .into_iter()
        .map(parse_point)
        .collect::<Result<Vec<_>, _>>()?;
    let vehicles = entries(document, "vehicle", MAX_MAP_VEHICLES)?
        .into_iter()
        .map(parse_vehicle)
        .collect::<Result<Vec<_>, _>>()?;
    let pickups = entries(document, "pickup", MAX_MAP_PICKUPS)?
        .into_iter()
        .map(parse_pickup)
        .collect::<Result<Vec<_>, _>>()?;
    let labels = entries(document, "label", MAX_MAP_LABELS)?
        .into_iter()
        .map(parse_label)
        .collect::<Result<Vec<_>, _>>()?;
    let blips = entries(document, "blip", MAX_MAP_BLIPS)?
        .into_iter()
        .map(parse_blip)
        .collect::<Result<Vec<_>, _>>()?;
    let markers = entries(document, "marker", MAX_MAP_MARKERS)?
        .into_iter()
        .map(parse_marker)
        .collect::<Result<Vec<_>, _>>()?;
    let gang_zones = entries(document, "gang_zone", MAX_MAP_GANG_ZONES)?
        .into_iter()
        .map(parse_gang_zone)
        .collect::<Result<Vec<_>, _>>()?;
    let building_removals = entries(document, "building_removal", MAX_MAP_BUILDING_REMOVALS)?
        .into_iter()
        .map(parse_building_removal)
        .collect::<Result<Vec<_>, _>>()?;
    let colshapes = entries(document, "colshape", MAX_MAP_COLSHAPES)?
        .into_iter()
        .map(parse_colshape)
        .collect::<Result<Vec<_>, _>>()?;
    let checkpoints = entries(document, "checkpoint", MAX_MAP_CHECKPOINTS)?
        .into_iter()
        .map(parse_checkpoint)
        .collect::<Result<Vec<_>, _>>()?;
    let effects = entries(document, "effect", MAX_MAP_EFFECTS)?
        .into_iter()
        .map(parse_effect)
        .collect::<Result<Vec<_>, _>>()?;
    for checkpoint in &checkpoints {
        if let Some(next) = &checkpoint.next
            && !checkpoints.iter().any(|c| c.id == *next)
        {
            return Err(format!(
                "checkpoint '{}': no checkpoint '{next}' in the map",
                checkpoint.id
            ));
        }
    }
    let mut ids = HashSet::new();
    let all_ids = objects
        .iter()
        .map(|(o, _)| &o.id)
        .chain(points.iter().map(|p| &p.id))
        .chain(vehicles.iter().map(|v| &v.id))
        .chain(pickups.iter().map(|p| &p.id))
        .chain(labels.iter().map(|l| &l.id))
        .chain(blips.iter().map(|b| &b.id))
        .chain(markers.iter().map(|m| &m.id))
        .chain(gang_zones.iter().map(|z| &z.id))
        .chain(building_removals.iter().map(|r| &r.id))
        .chain(colshapes.iter().map(|c| &c.id))
        .chain(checkpoints.iter().map(|c| &c.id))
        .chain(effects.iter().map(|e| &e.id))
        .chain(scenario.iter().flat_map(|s| s.rules.iter().map(|r| &r.id)));
    for id in all_ids {
        if !ids.insert(id.as_str()) {
            return Err(format!("the id '{id}' is used twice"));
        }
    }
    let objects = order_by_parent(objects)?;
    check_material_sources(&objects)?;
    if let Some(parent) = objects.iter().filter_map(|o| o.parent).find(|&at| !objects[at].spawn) {
        return Err(format!(
            "object '{}': an object that carries others cannot wait for Map:spawn",
            objects[parent].id
        ));
    }
    Ok(MapDocument {
        objects,
        points,
        vehicles,
        pickups,
        labels,
        blips,
        markers,
        gang_zones,
        building_removals,
        colshapes,
        checkpoints,
        effects,
        scenario,
    })
}

fn checked_name(name: &str) -> Result<&str, String> {
    let valid = !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if valid {
        Ok(name)
    } else {
        Err(format!("the map name must be 1..{MAX_NAME_LEN} of a-z, 0-9, - and _"))
    }
}

// The maps folder relative to the resource folder.
fn folder(autosave: bool) -> PathBuf {
    let maps = PathBuf::from(MAPS_DIR);
    if autosave { maps.join(AUTOSAVE_DIR) } else { maps }
}

/// The document of the resource at `dir`, as written.
pub fn read_document(dir: &Path, name: &str, autosave: bool) -> Result<toml::Table, String> {
    use crate::resource::files::{self, Refusal};
    let name = checked_name(name)?;
    let missing_or = |e: Refusal| match e {
        Refusal::Unreadable(e) => format!("no map '{name}': {e}"),
        e => format!("cannot read the map '{name}': {e}"),
    };
    // The folder as well as the file: a map is the resource's only where its maps folder is.
    files::directory(dir, folder(autosave)).map_err(missing_or)?;
    let path = files::file(dir, folder(autosave).join(format!("{name}.toml"))).map_err(missing_or)?;
    let size = std::fs::metadata(&path)
        .map_err(|e| format!("no map '{name}': {e}"))?
        .len();
    if size > MAX_MAP_BYTES {
        return Err(format!("the map '{name}' is over {MAX_MAP_BYTES} bytes"));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read the map '{name}': {e}"))?;
    text.parse::<toml::Table>()
        .map_err(|e| format!("the map '{name}' is broken: {e}"))
}

/// Replaces the document whole: an interrupted write leaves the previous one. `document` must pass `parse_document`.
pub fn write_document(dir: &Path, name: &str, autosave: bool, document: &toml::Table) -> Result<(), String> {
    write(dir, name, autosave, document, true)
}

/// Writes the document `name` only when the resource has none of that name; a document saved meanwhile is kept.
pub fn write_new_document(dir: &Path, name: &str, document: &toml::Table) -> Result<(), String> {
    write(dir, name, false, document, false)
}

fn write(dir: &Path, name: &str, autosave: bool, document: &toml::Table, replace: bool) -> Result<(), String> {
    let name = checked_name(name)?;
    parse_document(document)?;
    let text = toml::to_string(document).map_err(|e| format!("cannot write the map '{name}': {e}"))?;
    if text.len() as u64 > MAX_MAP_BYTES {
        return Err(format!("the map '{name}' is over {MAX_MAP_BYTES} bytes"));
    }
    // Each level is checked before the next is made in it: a link out of the resource gets nothing created behind it.
    let levels: &[&str] = if autosave {
        &[MAPS_DIR, AUTOSAVE_DIR]
    } else {
        &[MAPS_DIR]
    };
    let mut relative = PathBuf::new();
    let mut folder = PathBuf::new();
    for level in levels {
        relative.push(level);
        match std::fs::create_dir(dir.join(&relative)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("cannot create the maps directory: {e}")),
        }
        folder = crate::resource::files::directory(dir, &relative)
            .map_err(|e| format!("cannot write the map '{name}': the maps directory: {e}"))?;
    }
    let target = folder.join(format!("{name}.toml"));
    // A new map takes a temporary name of its own process: neither a save of the same name in progress nor another
    // import can write into it.
    let temporary = if replace {
        folder.join(format!("{name}.toml.tmp"))
    } else {
        folder.join(format!("{name}.toml.{}.new", std::process::id()))
    };
    let written = (|| -> std::io::Result<()> {
        // A new file: a link left in its place would take the write out of the folder.
        let _ = std::fs::remove_file(&temporary);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(text.as_bytes())?;
        // On the disk before the name moves: a power cut must not leave the new name on empty contents.
        file.sync_all()?;
        drop(file);
        if replace {
            return crate::file_replace::replace(&temporary, &target, crate::file_replace::GAME_LOOP_WAIT);
        }
        // A link fails when the name exists, so a map saved after any earlier check survives.
        std::fs::hard_link(&temporary, &target)?;
        let _ = std::fs::remove_file(&temporary);
        Ok(())
    })();
    written.map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        if !replace && e.kind() == std::io::ErrorKind::AlreadyExists {
            return format!("the resource already has a map '{name}': pick another name or remove it");
        }
        format!("cannot write the map '{name}': {e}")
    })
}

/// The maps of the resource at `dir`, by name.
pub fn list_documents(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir.join(MAPS_DIR)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let stem = path.file_stem()?.to_str()?.to_string();
            (path.extension()?.to_str()? == "toml" && checked_name(&stem).is_ok()).then_some(stem)
        })
        .collect();
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> toml::Table {
        text.parse().expect("valid toml")
    }

    fn object(id: &str, extra: &str) -> String {
        format!("[[object]]\nid = \"{id}\"\nmodel = 3095\npos = [1.0, 2.0, 3.0]\nrot = [0.0, 0.0, 45.0]\n{extra}\n")
    }

    fn document(body: &str) -> toml::Table {
        table(&format!("version = 1\n{body}"))
    }

    #[test]
    fn an_object_names_a_resource_model_by_resource_and_model() {
        let with_model = |model: &str, extra: &str| {
            document(&object("o", extra).replace("model = 3095", &format!("model = {model}")))
        };
        let doc = parse_document(&with_model("\"props/ramp\"", "")).expect("valid");
        assert_eq!(
            doc.objects[0].model,
            MapModel::Resource {
                resource: "props".into(),
                model: "ramp".into()
            }
        );
        for bad in [
            "\"ramp\"",
            "\"Props/ramp\"",
            "\"props/\"",
            "\"props/ramp/x\"",
            "\"a/b c\"",
        ] {
            assert!(parse_document(&with_model(bad, "")).is_err(), "{bad}");
        }
        let err = parse_document(&with_model("\"props/ramp\"", "scale = 2.0")).unwrap_err();
        assert!(err.contains("keeps its own size"), "{err}");
    }

    #[test]
    fn an_effect_plays_a_preset_at_its_place() {
        let fx = |extra: &str| {
            format!(
                "[[effect]]
id = \"e1\"
{extra}
"
            )
        };
        let doc = parse_document(&document(&fx("preset = \"flare\"
pos = [1.0, 2.0, 3.0]
interior = 2")))
        .expect("valid");
        assert_eq!(
            (doc.effects[0].kind, doc.effects[0].pos, doc.effects[0].interior),
            (EffectKind::Flare, [1.0, 2.0, 3.0], 2)
        );
        for (name, extra) in [
            (
                "no such preset",
                "preset = \"fire\"
pos = [1.0, 2.0, 3.0]",
            ),
            ("no preset", "pos = [1.0, 2.0, 3.0]"),
            (
                "outside the world",
                "preset = \"smoke\"
pos = [9000.0, 2.0, 3.0]",
            ),
        ] {
            assert!(parse_document(&document(&fx(extra))).is_err(), "{name}");
        }
        let twice = format!(
            "{}{}",
            cone(""),
            "[[effect]]
id = \"o1\"
preset = \"dust\"
pos = [1.0, 2.0, 3.0]
"
        );
        assert!(parse_document(&document(&twice)).is_err(), "one id namespace");
    }

    fn cone(extra: &str) -> String {
        format!(
            "[[object]]
id = \"o1\"
model = 1238
pos = [1.0, 2.0, 3.0]
rot = [0.0, 0.0, 0.0]
{extra}
"
        )
    }

    #[test]
    fn an_object_keeps_its_collision_and_the_satchel_hangs_on_no_object() {
        let doc = parse_document(&document(&cone("collision = false"))).expect("valid");
        assert!(!doc.objects[0].collision);
        assert!(parse_document(&document(&cone(""))).expect("valid").objects[0].collision);
        let err = parse_document(&document(&cone("collision = 0"))).unwrap_err();
        assert!(err.contains("collision"), "{err}");
        let satchel = |extra: &str| object("b", extra).replace("model = 3095", "model = 363");
        let free = format!("{}{}", object("a", ""), satchel(""));
        parse_document(&document(&free)).expect("a free satchel");
        let hung = format!("{}{}", object("a", ""), satchel("parent = \"a\""));
        let err = parse_document(&document(&hung)).unwrap_err();
        assert!(err.contains("satchel"), "{err}");
    }

    #[test]
    fn an_object_keeps_its_size_and_the_looks_of_its_slots() {
        let doc = parse_document(&document(&cone(
            "scale = 2.5
materials = [{ slot = 0, color = 0xFF8000 }, { slot = 2, model = 1239, model_slot = 1 }]",
        )))
        .expect("valid");
        let object = &doc.objects[0];
        assert_eq!(object.scale, 2.5);
        assert_eq!(
            object.materials,
            vec![
                ObjectMaterial {
                    slot: 0,
                    color: Some(0xFF8000),
                    source: None
                },
                ObjectMaterial {
                    slot: 2,
                    color: None,
                    source: Some((1239, 1))
                },
            ]
        );
        let plain = parse_document(&document(&cone(""))).expect("valid");
        assert_eq!((plain.objects[0].scale, plain.objects[0].materials.len()), (1.0, 0));
        for (name, extra) in [
            ("too small", "scale = 0.05"),
            ("too large", "scale = 11.0"),
            ("not a number", "scale = \"big\""),
            ("slot past 15", "materials = [{ slot = 16, color = 1 }]"),
            ("no slot", "materials = [{ color = 1 }]"),
            ("color past RGB", "materials = [{ slot = 0, color = 0x1000000 }]"),
            ("a vehicle's material", "materials = [{ slot = 0, model = 411 }]"),
            (
                "model_slot alone",
                "materials = [{ slot = 0, color = 1, model_slot = 1 }]",
            ),
            ("neither part", "materials = [{ slot = 0 }]"),
            (
                "one slot twice",
                "materials = [{ slot = 1, color = 1 }, { slot = 1, color = 2 }]",
            ),
            ("not a list", "materials = 5"),
        ] {
            assert!(parse_document(&document(&cone(extra))).is_err(), "{name}");
        }
        let mut many = String::new();
        let sources = (1u16..).filter(|m| is_object_model(*m)).take(MAX_MATERIAL_SOURCES + 1);
        for (i, model) in sources.enumerate() {
            many += &format!(
                "[[object]]
id = \"o{i}\"
model = 1238
pos = [1.0, 2.0, 3.0]
rot = [0.0, 0.0, 0.0]
                 materials = [{{ slot = 0, model = {model} }}]
"
            );
        }
        let err = parse_document(&document(&many)).expect_err("past the world's sources");
        assert!(err.contains("materials of"), "{err}");
    }

    fn vehicle(id: &str, extra: &str) -> String {
        format!("[[vehicle]]\nid = \"{id}\"\nmodel = 562\npos = [1.0, 2.0, 3.0]\n{extra}\n")
    }

    #[test]
    fn a_vehicle_reads_with_its_defaults_and_its_settings() {
        let doc = parse_document(&document(&format!(
            "{}{}",
            vehicle("plain", ""),
            vehicle(
                "full",
                "rot = [5.0, -3.0, 90.0]\ninterior = 2\ncolors = [1, 126]\npaintjob = 2\ncomponents = [1010, 1034]\n\
                 plate = \"DLMP 01\"\nlocked = true\nsiren = false\nhealth = 650.5\nfrozen = true\nrespawn_delay = 30\n\
                 attrs = { team = 1 }"
            )
        )))
        .expect("valid");
        let plain = &doc.vehicles[0];
        assert_eq!(
            (plain.rot, plain.colors, plain.paintjob, plain.health),
            ([0.0; 3], [0, 0], None, 1000.0)
        );
        assert!(plain.components.is_empty() && !plain.locked && !plain.frozen && plain.siren.is_none());
        let full = &doc.vehicles[1];
        assert_eq!(
            (full.rot, full.interior, full.colors, full.paintjob),
            ([5.0, -3.0, 90.0], 2, [1, 126], Some(2))
        );
        assert_eq!(full.components, [1010, 1034]);
        assert_eq!(full.plate.as_deref(), Some("DLMP 01"));
        assert!(full.locked && full.frozen);
        assert_eq!((full.siren, full.health, full.respawn_delay), (Some(false), 650.5, 30));
        assert_eq!(full.attrs.get("team").and_then(toml::Value::as_integer), Some(1));
    }

    #[test]
    fn a_vehicle_that_would_not_come_out_whole_refuses_the_map() {
        let cases = [
            (
                "not a vehicle",
                "[[vehicle]]\nid = \"v\"\nmodel = 3095\npos = [1.0, 2.0, 3.0]\n".to_string(),
            ),
            (
                "a train",
                "[[vehicle]]\nid = \"v\"\nmodel = 537\npos = [1.0, 2.0, 3.0]\n".to_string(),
            ),
            ("no pos", "[[vehicle]]\nid = \"v\"\nmodel = 562\n".to_string()),
            (
                "outside the world",
                vehicle("v", "").replace("[1.0, 2.0, 3.0]", "[9000.0, 0.0, 3.0]"),
            ),
            ("rot NaN", vehicle("v", "rot = [nan, 0.0, 0.0]")),
            ("rot out of range", vehicle("v", "rot = [0.0, 9000.0, 0.0]")),
            ("a color", vehicle("v", "colors = [1, 128]")),
            ("one color", vehicle("v", "colors = [1]")),
            ("no such paintjob", vehicle("v", "paintjob = 3")),
            (
                "a model without paintjobs",
                vehicle("v", "paintjob = 0").replace("562", "411"),
            ),
            ("a part of another car", vehicle("v", "components = [1000]")),
            ("two in a slot", vehicle("v", "components = [1008, 1010]")),
            ("an empty plate", vehicle("v", "plate = \"\"")),
            ("a long plate", vehicle("v", "plate = \"123456789\"")),
            ("a plate character", vehicle("v", "plate = \"ab\\u0001\"")),
            (
                "a siren it cannot have",
                vehicle("v", "siren = true").replace("562", "473"),
            ),
            ("health over", vehicle("v", "health = 100001.0")),
            ("health below", vehicle("v", "health = -1.0")),
            ("a negative delay", vehicle("v", "respawn_delay = -1")),
            ("a delay too long", vehicle("v", "respawn_delay = 86401")),
            ("locked as text", vehicle("v", "locked = \"yes\"")),
            ("attrs as text", vehicle("v", "attrs = \"team\"")),
            (
                "an id taken by an object",
                format!("{}{}", object("v", ""), vehicle("v", "")),
            ),
        ];
        for (name, body) in cases {
            assert!(parse_document(&document(&body)).is_err(), "{name}");
        }
        let too_many: String = (0..=MAX_MAP_VEHICLES).map(|i| vehicle(&format!("v{i}"), "")).collect();
        assert!(parse_document(&document(&too_many)).is_err(), "over the limit");
    }

    fn pickup(id: &str, extra: &str) -> String {
        format!(
            "[[pickup]]
id = \"{id}\"
model = 1240
pos = [1.0, 2.0, 3.0]
{extra}
"
        )
    }

    #[test]
    fn a_pickup_reads_with_its_defaults_and_its_settings() {
        let doc = parse_document(&document(&format!(
            "{}{}",
            pickup("plain", ""),
            pickup(
                "full",
                "interior = 3
behavior = \"collectible\"
respawn_delay = 30
scale = 2.5
highlight = false
                 attrs = { effect = \"health\" }"
            )
            .replace("1240", "356")
        )))
        .expect("valid");
        let plain = &doc.pickups[0];
        assert_eq!(
            (
                plain.model,
                plain.interior,
                plain.behavior,
                plain.respawn_delay,
                plain.scale,
                plain.highlight
            ),
            (1240, 0, PickupBehavior::Collectible, 0, 1.0, true)
        );
        let full = &doc.pickups[1];
        assert_eq!(
            (
                full.model,
                full.interior,
                full.respawn_delay,
                full.scale,
                full.highlight
            ),
            (356, 3, 30, 2.5, false)
        );
        assert_eq!(full.attrs.get("effect").and_then(toml::Value::as_str), Some("health"));
        let lone = parse_document(&document(&pickup("info", "behavior = \"static\""))).expect("valid");
        assert_eq!(lone.pickups[0].behavior, PickupBehavior::Static);
    }

    #[test]
    fn a_pickup_that_would_not_come_out_whole_refuses_the_map() {
        let cases = [
            ("a vehicle", pickup("p", "").replace("1240", "411")),
            ("a gap among the weapons", pickup("p", "").replace("1240", "329")),
            ("no collision", pickup("p", "").replace("1240", "784")),
            (
                "no pos",
                "[[pickup]]
id = \"p\"
model = 1240
"
                .to_string(),
            ),
            (
                "past the i16 of the client",
                pickup("p", "").replace("[1.0, 2.0, 3.0]", "[4100.0, 0.0, 3.0]"),
            ),
            ("pos NaN", pickup("p", "").replace("[1.0, 2.0, 3.0]", "[nan, 0.0, 3.0]")),
            ("an unknown behavior", pickup("p", "behavior = \"once\"")),
            (
                "a static that respawns",
                pickup(
                    "p",
                    "behavior = \"static\"
respawn_delay = 5",
                ),
            ),
            ("a delay too long", pickup("p", "respawn_delay = 86401")),
            ("a scale too small", pickup("p", "scale = 0.05")),
            ("a scale too big", pickup("p", "scale = 11.0")),
            ("highlight as text", pickup("p", "highlight = \"no\"")),
            ("attrs as text", pickup("p", "attrs = \"x\"")),
            (
                "an id taken by a vehicle",
                format!("{}{}", vehicle("p", ""), pickup("p", "")),
            ),
        ];
        for (name, body) in cases {
            assert!(parse_document(&document(&body)).is_err(), "{name}");
        }
        let too_many: String = (0..=MAX_MAP_PICKUPS).map(|i| pickup(&format!("p{i}"), "")).collect();
        assert!(parse_document(&document(&too_many)).is_err(), "over the limit");
    }

    fn entry(section: &str, id: &str, extra: &str) -> String {
        format!("[[{section}]]\nid = \"{id}\"\npos = [1.0, 2.0, 3.0]\n{extra}\n")
    }

    #[test]
    fn labels_blips_and_markers_read_with_their_defaults_and_their_settings() {
        let body = [
            entry("label", "l1", "text = \"Shop\""),
            entry(
                "label",
                "l2",
                "text = \"Bank\\nopen\"\ncolor = 0xFF0000\ndraw_distance = 300\ninterior = 2\nattrs = { team = 1 }",
            ),
            entry("blip", "b1", ""),
            entry(
                "blip",
                "b2",
                "icon = 63\ncolor = 0x00FF00\nsize = 0.5\npulse = true\nshort_range = true\ndraw_distance = 150",
            ),
            entry("marker", "m1", ""),
            entry("marker", "m2", "icon = \"unlock\"\ntext = \" Ba\\nse \"\ncolor = 0"),
        ]
        .concat();
        let doc = parse_document(&document(&body)).expect("valid");
        let [plain, full] = &doc.labels[..] else {
            panic!("two labels")
        };
        assert_eq!(
            (plain.text.as_str(), plain.color, plain.draw_distance, plain.interior),
            ("Shop", WHITE, DEFAULT_LABEL_DRAW_DISTANCE, 0)
        );
        assert_eq!(
            (full.text.as_str(), full.color, full.draw_distance, full.interior),
            ("Bank\nopen", 0xFF0000, MAX_LABEL_DRAW_DISTANCE, 2)
        );
        assert_eq!(full.attrs.get("team").and_then(toml::Value::as_integer), Some(1));
        assert_eq!(
            doc.blips.iter().map(|b| (b.icon, b.color)).collect::<Vec<_>>(),
            [(0, WHITE), (MAX_BLIP_SPRITE, 0x00FF00)]
        );
        assert_eq!(
            doc.blips
                .iter()
                .map(|b| (b.size, b.pulse, b.short_range, b.draw_distance))
                .collect::<Vec<_>>(),
            [(1.0, false, false, None), (0.5, true, true, Some(150.0))]
        );
        assert_eq!(
            doc.markers
                .iter()
                .map(|m| (m.icon, m.text.as_str(), m.color))
                .collect::<Vec<_>>(),
            [(0, "", None), (UI_ICONS.len() as u8 - 1, "Base", Some(0))]
        );
        assert_eq!(doc.labels[0].pos, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_label_blip_or_marker_that_would_not_come_out_whole_refuses_the_map() {
        let long = "x".repeat(LABEL_TEXT_LEN);
        let long_marker = "x".repeat(MARKER_TEXT_LEN);
        let cases = [
            ("a label without text", entry("label", "e", "")),
            ("an empty label", entry("label", "e", "text = \"\"")),
            ("a label too long", entry("label", "e", &format!("text = \"{long}\""))),
            ("a label with NUL", entry("label", "e", "text = \"a\\u0000b\"")),
            ("label text as a number", entry("label", "e", "text = 5")),
            (
                "no draw distance",
                entry("label", "e", "text = \"a\"\ndraw_distance = 0"),
            ),
            ("too far", entry("label", "e", "text = \"a\"\ndraw_distance = 300.5")),
            (
                "a color past RGB",
                entry("label", "e", "text = \"a\"\ncolor = 0x1000000"),
            ),
            ("a negative color", entry("blip", "e", "color = -1")),
            ("a blip icon past 63", entry("blip", "e", "icon = 64")),
            ("a blip icon by name", entry("blip", "e", "icon = \"pin\"")),
            ("a blip too small", entry("blip", "e", "size = 0.2")),
            ("a blip too big", entry("blip", "e", "size = 4.5")),
            ("a blip pulse as a number", entry("blip", "e", "pulse = 1")),
            (
                "a blip short range as text",
                entry("blip", "e", "short_range = \"yes\""),
            ),
            ("a blip seen from nowhere", entry("blip", "e", "draw_distance = 0")),
            ("a blip seen too far", entry("blip", "e", "draw_distance = 20001")),
            ("an unknown marker icon", entry("marker", "e", "icon = \"cat\"")),
            ("a marker icon by number", entry("marker", "e", "icon = 1")),
            (
                "a marker too long",
                entry("marker", "e", &format!("text = \"{long_marker}\"")),
            ),
            ("no pos", "[[blip]]\nid = \"e\"\n".to_string()),
            (
                "outside the world",
                entry("marker", "e", "").replace("[1.0, 2.0, 3.0]", "[7000.0, 0.0, 3.0]"),
            ),
            (
                "pos NaN",
                entry("blip", "e", "").replace("[1.0, 2.0, 3.0]", "[nan, 0.0, 3.0]"),
            ),
            ("a bad interior", entry("blip", "e", "interior = 256")),
            ("attrs as text", entry("marker", "e", "attrs = \"x\"")),
            (
                "an id taken by a pickup",
                format!("{}{}", pickup("e", ""), entry("label", "e", "text = \"a\"")),
            ),
            (
                "an id taken by a blip",
                format!("{}{}", entry("blip", "e", ""), entry("marker", "e", "")),
            ),
        ];
        for (name, body) in cases {
            assert!(parse_document(&document(&body)).is_err(), "{name}");
        }
        for (section, limit) in [("blip", MAX_MAP_BLIPS), ("marker", MAX_MAP_MARKERS)] {
            let too_many: String = (0..=limit).map(|i| entry(section, &format!("e{i}"), "")).collect();
            assert!(
                parse_document(&document(&too_many)).is_err(),
                "over the {section} limit"
            );
        }
        let too_many: String = (0..=MAX_MAP_LABELS)
            .map(|i| entry("label", &format!("e{i}"), "text = \"a\""))
            .collect();
        assert!(parse_document(&document(&too_many)).is_err(), "over the label limit");
    }

    fn zone(id: &str, extra: &str) -> String {
        format!(
            "[[gang_zone]]
id = \"{id}\"
min = [-10.0, 20.0]
max = [30.0, 40.5]
{extra}
"
        )
    }

    #[test]
    fn gang_zones_read_with_their_defaults_and_their_settings() {
        let body = [
            zone("z1", ""),
            zone(
                "z2",
                "color = 0xFF40A0
alpha = 255
interior = 3
attrs = { team = 2 }",
            ),
        ]
        .concat();
        let doc = parse_document(&document(&body)).expect("valid");
        let [plain, full] = &doc.gang_zones[..] else {
            panic!("two zones")
        };
        assert_eq!(
            (plain.min, plain.max, plain.color, plain.alpha, plain.interior),
            ([-10.0, 20.0], [30.0, 40.5], WHITE, DEFAULT_GANG_ZONE_ALPHA, 0)
        );
        assert_eq!((full.color, full.alpha, full.interior), (0xFF40A0, 255, 3));
        assert_eq!(full.attrs.get("team").and_then(toml::Value::as_integer), Some(2));
    }

    fn removal(id: &str, extra: &str) -> String {
        format!(
            "[[building_removal]]
id = \"{id}\"
pos = [2494.3, -1696.2, 17.1]
{extra}
"
        )
    }

    #[test]
    fn building_removals_read_with_and_without_a_model() {
        let body = [
            removal("house", "model = 17697\nradius = 2"),
            removal("site", "radius = 250\ninterior = 3\nattrs = { note = \"lot\" }"),
        ]
        .concat();
        let doc = parse_document(&document(&body)).expect("valid");
        let [house, site] = &doc.building_removals[..] else {
            panic!("two removals")
        };
        assert_eq!(
            (house.model, house.pos, house.radius, house.interior),
            (Some(17697), [2494.3, -1696.2, 17.1], 2.0, 0)
        );
        assert_eq!((site.model, site.radius, site.interior), (None, 250.0, 3));
        assert_eq!(site.attrs.get("note").and_then(toml::Value::as_str), Some("lot"));
    }

    #[test]
    fn a_building_removal_the_server_would_refuse_refuses_the_map() {
        for extra in [
            "model = 411\nradius = 2",
            "model = -1\nradius = 2",
            "model = 17697",
            "model = 17697\nradius = 0",
            "model = 17697\nradius = 1001",
            "radius = 251",
        ] {
            assert!(parse_document(&document(&removal("r", extra))).is_err(), "{extra}");
        }
        let far = removal("r", "radius = 2").replace("2494.3", "7000.0");
        assert!(parse_document(&document(&far)).is_err(), "outside the world");
    }

    #[test]
    fn a_gang_zone_that_would_not_come_out_whole_refuses_the_map() {
        let corners = "min = [-10.0, 20.0]
max = [30.0, 40.5]";
        let with = |min: &str, max: &str| {
            zone("e", "").replace(
                corners,
                &format!(
                    "min = {min}
max = {max}"
                ),
            )
        };
        let cases = [
            (
                "no min",
                zone("e", "").replace(
                    "min = [-10.0, 20.0]
",
                    "",
                ),
            ),
            (
                "no max",
                zone("e", "").replace(
                    "max = [30.0, 40.5]
",
                    "",
                ),
            ),
            ("three numbers", with("[0.0, 0.0, 0.0]", "[1.0, 1.0]")),
            ("min as text", with("\"a\"", "[1.0, 1.0]")),
            ("min equal to max", with("[1.0, 1.0]", "[1.0, 2.0]")),
            ("min past max", with("[5.0, 1.0]", "[1.0, 2.0]")),
            ("outside the world", with("[0.0, 0.0]", "[7000.0, 1.0]")),
            ("NaN", with("[nan, 0.0]", "[1.0, 1.0]")),
            ("an alpha past 255", zone("e", "alpha = 256")),
            ("a negative alpha", zone("e", "alpha = -1")),
            ("a color past RGB", zone("e", "color = 0x1000000")),
            ("a bad interior", zone("e", "interior = 256")),
            ("attrs as text", zone("e", "attrs = \"x\"")),
            (
                "an id taken by a blip",
                format!("{}{}", entry("blip", "e", ""), zone("e", "")),
            ),
        ];
        for (name, body) in cases {
            assert!(parse_document(&document(&body)).is_err(), "{name}");
        }
        let too_many: String = (0..=MAX_MAP_GANG_ZONES).map(|i| zone(&format!("e{i}"), "")).collect();
        assert!(parse_document(&document(&too_many)).is_err(), "over the limit");
    }

    fn colshape(id: &str, form: &str) -> String {
        format!(
            "[[colshape]]
id = \"{id}\"
{form}
"
        )
    }

    const SPHERE: &str = "kind = \"sphere\"
center = [1.0, 2.0, 3.0]
radius = 4.0";

    #[test]
    fn colshapes_read_in_every_form() {
        let body = [
            colshape("s", SPHERE),
            colshape(
                "c",
                "kind = \"cylinder\"
base = [1.0, 2.0, 3.0]
radius = 4.0
height = 5.0
interior = 3
attrs = { trigger = \"gate\" }",
            ),
            colshape(
                "b",
                "kind = \"box\"
min = [1.0, 2.0, 3.0]
max = [4.0, 5.0, 6.0]",
            ),
        ]
        .concat();
        let doc = parse_document(&document(&body)).expect("valid");
        let forms: Vec<ColshapeForm> = doc.colshapes.iter().map(|c| c.form.clone()).collect();
        assert_eq!(
            forms,
            [
                ColshapeForm::Sphere {
                    center: [1.0, 2.0, 3.0],
                    radius: 4.0
                },
                ColshapeForm::Cylinder {
                    base: [1.0, 2.0, 3.0],
                    radius: 4.0,
                    height: 5.0
                },
                ColshapeForm::Box {
                    min: [1.0, 2.0, 3.0],
                    max: [4.0, 5.0, 6.0]
                },
            ]
        );
        assert_eq!((doc.colshapes[0].interior, doc.colshapes[1].interior), (0, 3));
        assert_eq!(
            doc.colshapes[1].attrs.get("trigger").and_then(toml::Value::as_str),
            Some("gate")
        );
    }

    #[test]
    fn a_colshape_that_would_not_come_out_whole_refuses_the_map() {
        let cases = [
            ("no kind", colshape("e", "center = [1.0, 2.0, 3.0]\nradius = 4.0")),
            ("an unknown kind", colshape("e", &SPHERE.replace("sphere", "cone"))),
            ("no radius", colshape("e", &SPHERE.replace("radius = 4.0", ""))),
            ("a radius of 0", colshape("e", &SPHERE.replace("4.0", "0.0"))),
            ("a negative radius", colshape("e", &SPHERE.replace("4.0", "-4.0"))),
            (
                "a radius past the limit",
                colshape("e", &SPHERE.replace("4.0", "20000.0")),
            ),
            ("NaN", colshape("e", &SPHERE.replace("4.0", "nan"))),
            (
                "outside the world",
                colshape("e", &SPHERE.replace("1.0, 2.0", "7000.0, 2.0")),
            ),
            (
                "a box's fields on a sphere",
                colshape("e", "kind = \"sphere\"\nmin = [1.0, 2.0, 3.0]\nmax = [4.0, 5.0, 6.0]"),
            ),
            (
                "min past max",
                colshape("e", "kind = \"box\"\nmin = [4.0, 2.0, 3.0]\nmax = [1.0, 5.0, 6.0]"),
            ),
            (
                "a cylinder with no height",
                colshape("e", "kind = \"cylinder\"\nbase = [1.0, 2.0, 3.0]\nradius = 4.0"),
            ),
            ("a bad interior", colshape("e", &format!("{SPHERE}\ninterior = 256"))),
            ("attrs as text", colshape("e", &format!("{SPHERE}\nattrs = \"x\""))),
            (
                "an id taken by a zone",
                format!("{}{}", zone("e", ""), colshape("e", SPHERE)),
            ),
        ];
        for (name, body) in cases {
            assert!(parse_document(&document(&body)).is_err(), "{name}");
        }
        let too_many: String = (0..=MAX_MAP_COLSHAPES)
            .map(|i| colshape(&format!("e{i}"), SPHERE))
            .collect();
        assert!(parse_document(&document(&too_many)).is_err(), "over the limit");
    }

    fn checkpoint(id: &str, extra: &str) -> String {
        format!(
            "[[checkpoint]]
id = \"{id}\"
pos = [1.0, 2.0, 3.0]
{extra}
"
        )
    }

    #[test]
    fn checkpoints_read_with_their_defaults_and_their_settings() {
        let body = [
            checkpoint("a", ""),
            checkpoint(
                "b",
                "kind = \"race_finish\"
radius = 8.5
color = 0x00FF00
next = \"a\"
interior = 3
attrs = { lap = 1 }",
            ),
        ]
        .concat();
        let doc = parse_document(&document(&body)).expect("valid");
        let [plain, full] = &doc.checkpoints[..] else {
            panic!("two checkpoints")
        };
        assert_eq!(
            (
                plain.kind,
                plain.pos,
                plain.radius,
                plain.color,
                plain.next.as_deref(),
                plain.interior
            ),
            (CHECKPOINT_NORMAL, [1.0, 2.0, 3.0], 3.0, 0xFF_0000, None, 0)
        );
        assert_eq!(
            (full.kind, full.radius, full.color, full.next.as_deref(), full.interior),
            (CHECKPOINT_RACE_FINISH, 8.5, 0x00FF00, Some("a"), 3)
        );
        assert_eq!(full.attrs.get("lap").and_then(toml::Value::as_integer), Some(1));
    }

    #[test]
    fn a_checkpoint_that_would_not_hand_out_whole_refuses_the_map() {
        let cases = [
            (
                "no pos",
                checkpoint("e", "").replace(
                    "pos = [1.0, 2.0, 3.0]
",
                    "",
                ),
            ),
            (
                "outside the world",
                checkpoint("e", "").replace("1.0, 2.0", "7000.0, 2.0"),
            ),
            ("an unknown kind", checkpoint("e", "kind = \"lap\"")),
            ("a radius of 0", checkpoint("e", "radius = 0.0")),
            ("a radius past 100", checkpoint("e", "radius = 101.0")),
            ("a NaN radius", checkpoint("e", "radius = nan")),
            ("a color past RGB", checkpoint("e", "color = 0x1000000")),
            ("next to itself", checkpoint("e", "next = \"e\"")),
            ("next to nothing", checkpoint("e", "next = \"x\"")),
            ("next as a number", checkpoint("e", "next = 1")),
            (
                "next to a colshape",
                format!("{}{}", colshape("x", SPHERE), checkpoint("e", "next = \"x\"")),
            ),
            (
                "an id taken by a zone",
                format!("{}{}", zone("e", ""), checkpoint("e", "")),
            ),
        ];
        for (name, body) in cases {
            assert!(parse_document(&document(&body)).is_err(), "{name}");
        }
        let too_many: String = (0..=MAX_MAP_CHECKPOINTS)
            .map(|i| checkpoint(&format!("e{i}"), ""))
            .collect();
        assert!(parse_document(&document(&too_many)).is_err(), "over the limit");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dlmp_maps_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("fixture");
        dir
    }

    #[test]
    fn parents_come_first_whatever_the_order_of_the_file() {
        let doc = parse_document(&document(&format!(
            "{}{}{}",
            object("c", "parent = \"b\""),
            object("b", "parent = \"a\""),
            object("a", "interior = 3")
        )))
        .expect("valid");
        let ids: Vec<&str> = doc.objects.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert_eq!(doc.objects[0].interior, 3);
        assert_eq!(doc.objects[1].parent, Some(0));
        assert_eq!(doc.objects[2].parent, Some(1));
    }

    #[test]
    fn a_broken_document_is_refused_with_its_reason() {
        let cases = [
            ("no version", table(&object("a", ""))),
            ("version", table(&format!("version = 3\n{}", object("a", "")))),
            (
                "model",
                document("[[object]]\nid = \"a\"\nmodel = 400\npos = [0, 0, 0]\nrot = [0, 0, 0]\n"),
            ),
            (
                "pos",
                document("[[object]]\nid = \"a\"\nmodel = 3095\npos = [0, 0]\nrot = [0, 0, 0]\n"),
            ),
            (
                "world",
                document("[[object]]\nid = \"a\"\nmodel = 3095\npos = [90000, 0, 0]\nrot = [0, 0, 0]\n"),
            ),
            (
                "nan",
                document("[[object]]\nid = \"a\"\nmodel = 3095\npos = [nan, 0, 0]\nrot = [0, 0, 0]\n"),
            ),
            (
                "rot",
                document("[[object]]\nid = \"a\"\nmodel = 3095\npos = [0, 0, 0]\nrot = [9000, 0, 0]\n"),
            ),
            (
                "id",
                document("[[object]]\nid = \"a b\"\nmodel = 3095\npos = [0, 0, 0]\nrot = [0, 0, 0]\n"),
            ),
            ("twice", document(&format!("{}{}", object("a", ""), object("a", "")))),
            ("no parent", document(&object("a", "parent = \"z\""))),
            (
                "cycle",
                document(&format!(
                    "{}{}",
                    object("a", "parent = \"b\""),
                    object("b", "parent = \"a\"")
                )),
            ),
            ("self", document(&object("a", "parent = \"a\""))),
            (
                "attached interior",
                document(&format!(
                    "{}{}",
                    object("a", ""),
                    object("b", "parent = \"a\"\ninterior = 1")
                )),
            ),
            ("interior", document(&object("a", "interior = 300"))),
            ("stream", document(&object("a", "stream_distance = -1.0"))),
            ("point kind", document("[[point]]\nid = \"p\"\npos = [0, 0, 0]\n")),
            (
                "point twice",
                document(&format!(
                    "{}[[point]]\nid = \"a\"\nkind = \"x\"\npos = [0, 0, 0]\n",
                    object("a", "")
                )),
            ),
            (
                "point attrs",
                document("[[point]]\nid = \"p\"\nkind = \"x\"\npos = [0, 0, 0]\nattrs = 1\n"),
            ),
        ];
        for (what, doc) in cases {
            assert!(parse_document(&doc).is_err(), "{what}");
        }
    }

    // The size and parse time of a map at its object limit: `cargo test --release --lib map_cost -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn map_cost() {
        // Every other object stands on the one before it, scaled.
        let body: String = (0..MAX_MAP_OBJECTS)
            .map(|i| {
                if i % 2 == 1 {
                    let extra = format!(
                        "scale = 1.5
stream_distance = 300.0
parent = \"o{}\"",
                        i - 1
                    );
                    object(&format!("o{i}"), &extra)
                } else {
                    object(&format!("o{i}"), "interior = 0")
                        .replace("[1.0, 2.0, 3.0]", "[1234.5678, -1876.25, 13.4219]")
                        .replace("[0.0, 0.0, 45.0]", "[0.0, 12.5, 245.75]")
                }
            })
            .collect();
        let text = format!(
            "version = 1
{body}"
        );
        let started = std::time::Instant::now();
        let doc = table(&text);
        let parsed = std::time::Instant::now();
        let map = parse_document(&doc).expect("valid");
        println!(
            "{} objects, {} bytes: toml {:?}, map {:?}",
            map.objects.len(),
            text.len(),
            parsed - started,
            parsed.elapsed()
        );
    }

    #[test]
    fn a_long_chain_and_too_many_entries_are_refused() {
        let mut body = object("o0", "");
        for i in 1..=MAX_ATTACH_DEPTH + 1 {
            body += &object(&format!("o{i}"), &format!("parent = \"o{}\"", i - 1));
        }
        assert!(parse_document(&document(&body)).is_err());

        let many: String = (0..=MAX_MAP_OBJECTS).map(|i| object(&format!("o{i}"), "")).collect();
        assert!(parse_document(&document(&many)).is_err());
        let many: String = (0..=MAX_MAP_POINTS)
            .map(|i| format!("[[point]]\nid = \"p{i}\"\nkind = \"x\"\npos = [0, 0, 0]\n"))
            .collect();
        assert!(parse_document(&document(&many)).is_err());
    }

    #[test]
    fn unknown_sections_survive_a_save() {
        let dir = scratch("unknown");
        let doc = document(&format!("{}[notes]\nsteps = [1, 2]\n", object("a", "")));
        write_document(&dir, "arena", false, &doc).expect("written");
        let back = read_document(&dir, "arena", false).expect("read");
        assert_eq!(back, doc);
        assert_eq!(list_documents(&dir), ["arena"]);
    }

    #[test]
    fn a_refused_or_interrupted_write_leaves_the_previous_map() {
        let dir = scratch("atomic");
        let good = document(&object("a", ""));
        write_document(&dir, "arena", false, &good).expect("written");
        assert!(write_document(&dir, "arena", false, &document(&object("a", "parent = \"z\""))).is_err());
        assert_eq!(read_document(&dir, "arena", false).expect("read"), good);

        // What a crash between the write and the rename leaves: a stray temporary file.
        std::fs::write(dir.join(MAPS_DIR).join("arena.toml.tmp"), "version = ").expect("fixture");
        assert_eq!(read_document(&dir, "arena", false).expect("read"), good);
        assert_eq!(list_documents(&dir), ["arena"]);
        let newer = document(&object("b", ""));
        write_document(&dir, "arena", false, &newer).expect("written over it");
        assert_eq!(read_document(&dir, "arena", false).expect("read"), newer);
    }

    #[cfg(unix)]
    #[test]
    fn a_map_file_or_its_temporary_behind_a_link_out_of_the_resource_is_not_followed() {
        use std::os::unix::fs::symlink;
        let dir = scratch("file_link");
        let outside = scratch("file_link_outside");
        std::fs::write(outside.join("secret.toml"), "version = 1\n").expect("fixture");
        std::fs::create_dir_all(dir.join(MAPS_DIR)).expect("fixture");
        symlink(outside.join("secret.toml"), dir.join(MAPS_DIR).join("leak.toml")).expect("link");
        let error = read_document(&dir, "leak", false).expect_err("not read");
        assert!(error.contains("outside the resource folder"), "{error}");

        // A temporary left as a link: the write replaces it, and the file it pointed to stays as it was.
        symlink(outside.join("secret.toml"), dir.join(MAPS_DIR).join("arena.toml.tmp")).expect("link");
        let doc = document(&object("a", ""));
        write_document(&dir, "arena", false, &doc).expect("written");
        assert_eq!(read_document(&dir, "arena", false).expect("read"), doc);
        assert_eq!(
            std::fs::read_to_string(outside.join("secret.toml")).expect("secret"),
            "version = 1\n"
        );

        // The maps folder as a link out, with a map that links back in: neither read nor written, and no autosave
        // folder is made behind the link.
        let other = scratch("file_link_other");
        let away = scratch("file_link_away");
        symlink(dir.join(MAPS_DIR).join("arena.toml"), away.join("back.toml")).expect("link");
        symlink(&away, other.join(MAPS_DIR)).expect("link");
        assert!(read_document(&other, "back", false).is_err());
        assert!(write_document(&other, "arena", true, &doc).is_err());
        assert!(!away.join(AUTOSAVE_DIR).exists());
    }

    #[test]
    fn an_autosave_stays_apart_from_the_map() {
        let dir = scratch("autosave");
        let main = document(&object("a", ""));
        let draft = document(&object("b", ""));
        write_document(&dir, "arena", false, &main).expect("written");
        write_document(&dir, "arena", true, &draft).expect("written");
        assert_eq!(read_document(&dir, "arena", false).expect("read"), main);
        assert_eq!(read_document(&dir, "arena", true).expect("read"), draft);
        assert_eq!(list_documents(&dir), ["arena"]);
    }

    #[test]
    fn a_name_cannot_leave_the_folder() {
        let dir = scratch("names");
        let doc = document(&object("a", ""));
        for name in ["", "../evil", "a/b", "a\\b", "A", "a.b", "con:", &"x".repeat(65)] {
            assert!(write_document(&dir, name, false, &doc).is_err(), "{name}");
            assert!(read_document(&dir, name, false).is_err(), "{name}");
        }
    }

    #[test]
    fn a_broken_file_reads_as_an_error() {
        let dir = scratch("broken");
        let folder = dir.join(MAPS_DIR);
        std::fs::create_dir_all(&folder).expect("fixture");
        std::fs::write(folder.join("arena.toml"), "version = ").expect("fixture");
        assert!(read_document(&dir, "arena", false).is_err());
        assert!(read_document(&dir, "missing", false).is_err());
    }

    #[test]
    fn a_scenario_survives_a_resave() {
        let dir = scratch("scenario");
        let doc = table(&format!(
            "version = 2\n{}[[scenario.var]]\nname = \"open\"\ntype = \"flag\"\n\
             [[scenario.rule]]\nid = \"r1\"\nwhen = {{ event = \"zone_enter\", entity = \"gone\" }}\n\
             do = [{{ action = \"move\", entity = \"a\", by = [0, 0, -6] }}, {{ action = \"set_var\", var = \"open\", value = true }}]\n",
            object("a", "")
        ));
        write_document(&dir, "heist", false, &doc).expect("written");
        let back = read_document(&dir, "heist", false).expect("read");
        assert_eq!(back, doc);
        assert_eq!(
            parse_document(&back)
                .expect("valid")
                .scenario
                .expect("kept")
                .rules
                .len(),
            1
        );
    }

    #[test]
    fn a_scenario_or_a_spawn_field_needs_version_two() {
        let scenario = "[scenario]\n";
        let waiting = object("a", "spawn = false");
        for body in [scenario, waiting.as_str()] {
            let one = document(body);
            assert_eq!(required_version(&one), MAP_VERSION_SCENARIO, "{body}");
            assert!(parse_document(&one).is_err(), "{body}");
            let two = table(&format!("version = 2\n{body}"));
            assert!(parse_document(&two).is_ok(), "{body}");
        }
        let plain = document(&object("a", ""));
        assert_eq!(required_version(&plain), MAP_VERSION);
        let two = table(&format!("version = 2\n{}", object("a", "")));
        assert!(parse_document(&two).is_ok(), "a server reads either version");
    }

    #[test]
    fn a_waiting_entity_stands_alone_and_load_map_leaves_it() {
        let v2 = |body: &str| table(&format!("version = 2\n{body}"));
        for body in [
            format!(
                "{}{}",
                object("base", "spawn = false"),
                object("child", "parent = \"base\"")
            ),
            format!(
                "{}{}",
                object("base", ""),
                object("child", "parent = \"base\"\nspawn = false")
            ),
            object("a", "spawn = 1"),
        ] {
            assert!(parse_document(&v2(&body)).is_err(), "{body}");
        }
        let body = format!(
            "{}{}{}[[vehicle]]\nid = \"car\"\nmodel = 562\npos = [1, 2, 3]\nspawn = false\n\
             [[vehicle]]\nid = \"van\"\nmodel = 482\npos = [1, 2, 3]\n\
             [[pickup]]\nid = \"hp\"\nmodel = 1240\npos = [1, 2, 3]\nspawn = false\n",
            object("wait", "spawn = false"),
            object("base", ""),
            object("child", "parent = \"base\""),
        );
        let doc = parse_document(&v2(&body)).expect("valid");
        assert!(doc.spawnable_object("wait").is_some());
        assert!(doc.spawnable_object("base").is_none(), "it carries the child");
        assert!(doc.spawnable_object("child").is_none(), "it is attached");
        let placed = doc.placed();
        let ids = |list: &[MapObject]| list.iter().map(|o| o.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&placed.objects), ["base", "child"]);
        assert_eq!(placed.objects[1].parent, Some(0), "the child still hangs on its base");
        assert_eq!(
            placed.vehicles.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(),
            ["van"]
        );
        assert!(placed.pickups.is_empty());
        assert_eq!(doc.objects.len(), 3, "the document keeps what waits");
    }
}
