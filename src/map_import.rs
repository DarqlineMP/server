//! Converts a finished mapping into a map document (`maps/<name>.toml`): the object and building-removal lines of Pawn
//! sources and the `object` and `removeWorldObject` elements of XML `.map` files. Whatever cannot be carried over is
//! reported with its line and the reason. See docs/migration/map-import.md.

use std::path::Path;

use crate::maps::{self, MAX_MAP_BUILDING_REMOVALS, MAX_MAP_OBJECTS};
use crate::object_models::{is_object_model, is_placeable_model, model_scalable, scale_fits};
use crate::protocol::{BUILDING_ANY_MODEL, MAX_OBJECT_ROTATION, building_removal_ok, object_scale_ok, pos_in_world};
use crate::sdk::MAX_OBJECT_STREAM_DISTANCE;

mod map_xml;
mod pawn;

#[cfg(test)]
mod tests;

/// The model numbers other platforms added on top of the game's; SA DE has none of them.
const ADDED_MODELS: std::ops::RangeInclusive<i64> = 18_631..=19_999;
const MAX_NAME_LEN: usize = 48;

/// An object as the source places it.
#[derive(Debug, Clone, PartialEq)]
struct SourceObject {
    line: usize,
    model: i64,
    pos: [f64; 3],
    rot: [f64; 3],
    interior: Option<i64>, // None: shown in every interior
    every_world: bool,
    stream_distance: Option<f64>,
    scale: f64,
    collision: bool,
    name: Option<String>,
}

/// A removal of the game's buildings as the source writes it.
#[derive(Debug, Clone, PartialEq)]
struct SourceRemoval {
    line: usize,
    model: Option<i64>, // None: every model
    pos: [f64; 3],
    radius: f64,
    interior: Option<i64>, // None: in every interior
    every_world: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Entry {
    Object(SourceObject),
    Removal(SourceRemoval),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    /// The line is not in the map.
    Skipped,
    /// The line is in the map without part of what it says.
    Changed,
}

/// One reason and the source lines it applies to.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub kind: NoteKind,
    pub reason: String,
    pub lines: Vec<usize>,
}

/// What an import placed and what it left out.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Report {
    pub objects: usize,
    pub removals: usize,
    /// Entries the source shows in every interior; they are placed in the interior the import was given, 0 by default.
    pub every_interior: usize,
    /// Entries the source shows in every virtual world; a map is loaded into the one world `dlmp.load_map` is given.
    pub every_world: usize,
    pub notes: Vec<Note>,
}

impl Report {
    fn note(&mut self, kind: NoteKind, reason: impl Into<String>, line: usize) {
        let reason = reason.into();
        match self.notes.iter_mut().find(|n| n.kind == kind && n.reason == reason) {
            Some(note) => note.lines.push(line),
            None => self.notes.push(Note {
                kind,
                reason,
                lines: vec![line],
            }),
        }
    }

    fn skip(&mut self, reason: impl Into<String>, line: usize) {
        self.note(NoteKind::Skipped, reason, line);
    }

    fn change(&mut self, reason: impl Into<String>, line: usize) {
        self.note(NoteKind::Changed, reason, line);
    }
}

/// Converts `text`, an XML `.map` file when it starts with `<` and Pawn source otherwise, into a map document. Entries the
/// source shows in every interior go to `interior` (0 when None). Fails only when the source cannot be read as its format.
pub fn convert(text: &str, interior: Option<i64>) -> Result<(toml::Table, Report), String> {
    let mut report = Report::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let entries = if text.trim_start().starts_with('<') {
        map_xml::parse(text, &mut report)?
    } else {
        pawn::parse(text, &mut report)
    };
    let document = build(&entries, interior.unwrap_or(0), &mut report);
    report.notes.sort_by_key(|n| (n.kind == NoteKind::Changed, n.lines[0]));
    Ok((document, report))
}

/// Why an import wrote no map.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportError {
    pub message: String,
    /// What the source gave, once it was read: with nothing to import, the lines left out and why.
    pub report: Option<Report>,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Converts `text` (see `convert`) and writes it as the map `name` of the resource at `resource_dir`. Refuses to replace
/// a map that exists, and writes nothing when no line of the source could be imported.
pub fn import(resource_dir: &Path, name: &str, text: &str, interior: Option<i64>) -> Result<Report, ImportError> {
    let (document, report) = convert(text, interior).map_err(|message| ImportError { message, report: None })?;
    if report.objects == 0 && report.removals == 0 {
        return Err(ImportError {
            message: "nothing to import: no line of the file is an object or a building removal that can be \
                      imported, so no map was written"
                .to_owned(),
            report: Some(report),
        });
    }
    match maps::write_new_document(resource_dir, name, &document) {
        Ok(()) => Ok(report),
        Err(message) => Err(ImportError {
            message,
            report: Some(report),
        }),
    }
}

fn build(entries: &[Entry], every_interior: i64, report: &mut Report) -> toml::Table {
    let mut objects = Vec::new();
    let mut removals = Vec::new();
    for entry in entries {
        match entry {
            Entry::Object(object) => {
                if objects.len() == MAX_MAP_OBJECTS {
                    report.skip(
                        format!("over the map's limit of {MAX_MAP_OBJECTS} objects"),
                        object.line,
                    );
                } else if let Some(table) = object_entry(object, objects.len() + 1, every_interior, report) {
                    objects.push(toml::Value::Table(table));
                }
            }
            Entry::Removal(removal) => {
                if removals.len() == MAX_MAP_BUILDING_REMOVALS {
                    report.skip(
                        format!("over the map's limit of {MAX_MAP_BUILDING_REMOVALS} building removals"),
                        removal.line,
                    );
                } else if let Some(table) = removal_entry(removal, removals.len() + 1, every_interior, report) {
                    removals.push(toml::Value::Table(table));
                }
            }
        }
    }
    report.objects = objects.len();
    report.removals = removals.len();
    let mut document = toml::Table::new();
    document.insert("version".into(), maps::MAP_VERSION.into());
    if !objects.is_empty() {
        document.insert("object".into(), toml::Value::Array(objects));
    }
    if !removals.is_empty() {
        document.insert("building_removal".into(), toml::Value::Array(removals));
    }
    document
}

/// The game's object model `model`, or why it is not one.
fn game_model(model: i64) -> Result<u16, &'static str> {
    if ADDED_MODELS.contains(&model) {
        return Err("the model is one of 18631..19999, which SA DE does not have");
    }
    u16::try_from(model)
        .ok()
        .filter(|m| is_placeable_model(*m))
        .ok_or("SA DE has no object with this model number (SA Classic LOD and animation models have none)")
}

fn in_world(pos: [f64; 3]) -> bool {
    pos_in_world(pos.map(|v| v as f32))
}

fn interior_of(interior: Option<i64>, every_interior: i64, report: &mut Report) -> Option<i64> {
    match interior {
        None => {
            report.every_interior += 1;
            Some(every_interior)
        }
        Some(i) if (0..=255).contains(&i) => Some(i),
        Some(_) => None,
    }
}

fn vec3(v: [f64; 3]) -> toml::Value {
    toml::Value::Array(v.iter().map(|x| toml::Value::Float(*x)).collect())
}

fn object_entry(o: &SourceObject, n: usize, every_interior: i64, report: &mut Report) -> Option<toml::Table> {
    let model = match game_model(o.model) {
        Ok(model) => model,
        Err(reason) => {
            report.skip(reason, o.line);
            return None;
        }
    };
    if !in_world(o.pos) {
        report.skip("the position is outside the world", o.line);
        return None;
    }
    // Both sources turn an object as the map format does: about Z, then X, then Y, in degrees.
    let rot = o.rot.map(|v| {
        if v.abs() <= f64::from(MAX_OBJECT_ROTATION) {
            v
        } else {
            v.rem_euclid(360.0)
        }
    });
    let Some(interior) = interior_of(o.interior, every_interior, report) else {
        report.skip("the interior is out of 0..255", o.line);
        return None;
    };
    let mut entry = toml::Table::new();
    report.every_world += usize::from(o.every_world);
    entry.insert("id".into(), format!("o{n}").into());
    if let Some(name) = &o.name {
        entry.insert("name".into(), name.clone().into());
    }
    entry.insert("model".into(), i64::from(model).into());
    entry.insert("pos".into(), vec3(o.pos));
    entry.insert("rot".into(), vec3(rot));
    if interior != 0 {
        entry.insert("interior".into(), interior.into());
    }
    if let Some(distance) = o.stream_distance.filter(|d| *d > 0.0) {
        let cap = f64::from(MAX_OBJECT_STREAM_DISTANCE);
        if distance > cap {
            report.change(format!("the draw distance is capped at {cap} m"), o.line);
        }
        entry.insert("stream_distance".into(), distance.min(cap).into());
    }
    if o.scale != 1.0 {
        let scale = o.scale as f32;
        if object_scale_ok(scale) && model_scalable(model) && scale_fits(model, scale) {
            entry.insert("scale".into(), o.scale.into());
        } else {
            report.change(
                "the scale is not kept: the model keeps its size, or the scale is out of 0.1..10 or too large for it",
                o.line,
            );
        }
    }
    if !o.collision {
        entry.insert("collision".into(), false.into());
    }
    Some(entry)
}

fn removal_entry(r: &SourceRemoval, n: usize, every_interior: i64, report: &mut Report) -> Option<toml::Table> {
    let model = match r.model {
        None => None,
        Some(model) => match game_model(model) {
            Ok(model) if is_object_model(model) => Some(model),
            Ok(_) => {
                report.skip("a weapon model is not a building of the game's map", r.line);
                return None;
            }
            Err(reason) => {
                report.skip(reason, r.line);
                return None;
            }
        },
    };
    let pos = r.pos.map(|v| v as f32);
    if !building_removal_ok(model.map_or(BUILDING_ANY_MODEL, i32::from), pos, r.radius as f32) {
        report.skip(
            "the position is outside the world, or the radius is not above 0 and up to 1000 (250 for every model)",
            r.line,
        );
        return None;
    }
    let Some(interior) = interior_of(r.interior, every_interior, report) else {
        report.skip("the interior is out of 0..255", r.line);
        return None;
    };
    let mut entry = toml::Table::new();
    report.every_world += usize::from(r.every_world);
    entry.insert("id".into(), format!("r{n}").into());
    if let Some(model) = model {
        entry.insert("model".into(), i64::from(model).into());
    }
    entry.insert("pos".into(), vec3(r.pos));
    entry.insert("radius".into(), r.radius.into());
    if interior != 0 {
        entry.insert("interior".into(), interior.into());
    }
    Some(entry)
}

/// A number literal of either format: decimal or float, or `0x` hex. Never NaN or infinite.
fn number(text: &str) -> Option<f64> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(&text)),
    };
    let value = if let Some(hex) = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()? as f64
    } else {
        let plain = !digits.is_empty()
            && digits.starts_with(|c: char| c.is_ascii_digit() || c == '.')
            && digits
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '-' | '+'));
        if !plain {
            return None;
        }
        digits.parse::<f64>().ok()?
    };
    let value = if negative { -value } else { value };
    value.is_finite().then_some(value)
}

/// A whole number literal.
fn integer(text: &str) -> Option<i64> {
    number(text)
        .filter(|v| v.fract() == 0.0 && v.abs() < 1e15)
        .map(|v| v as i64)
}

/// A label for the Studio: one line, at most `MAX_NAME_LEN` bytes.
fn label(text: &str) -> Option<String> {
    let mut out = String::new();
    for c in text.chars().filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > MAX_NAME_LEN {
            break;
        }
        out.push(c);
    }
    let out = out.trim().to_string();
    (!out.is_empty()).then_some(out)
}
