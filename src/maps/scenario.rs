//! The `scenario` section of a map document: declared variables and timers and the rules a scenario instance runs.
//! The shape, the vocabulary and the limits are checked with the document. What a rule names (entities, variables,
//! timers) is not: `broken_rules` resolves it when an instance starts, so a map stays savable while a rule names
//! something that is gone. See docs/adr/0077-map-scenarios-run-in-the-loading-resource.md.

use std::collections::HashSet;

use crate::objects::PedBone;
use crate::protocol::{
    MAX_VITAL_SET, MAX_WEAPON_AMMO, is_valid_weapon_type, object_offset_ok, object_rotation_ok, pos_in_world,
};

use super::{MapDocument, number, text_id, vec3};

pub const MAX_RULES: usize = 256;
pub const MAX_VARS: usize = 64;
pub const MAX_TIMERS: usize = 32;
/// Of a rule's `if` and `any` together.
pub const MAX_CONDITIONS: usize = 8;
/// Of a rule's `do` and `else` together.
pub const MAX_ACTIONS: usize = 32;
const MAX_NAME_LEN: usize = 32;
const MAX_RULE_NAME_LEN: usize = 48;
const MAX_HUD_LEN: usize = 63;
const MAX_MESSAGE_LEN: usize = 63;
const MAX_SUBTITLE_LEN: usize = 127;
const MAX_MOVE_MS: i64 = 3_600_000;
const MIN_TIMER_SECONDS: f32 = 0.05;
const MAX_TIMER_SECONDS: f32 = 86_400.0;
const MIN_MESSAGE_SECONDS: f32 = 0.5;
const MAX_MESSAGE_SECONDS: f32 = 300.0;
const DEFAULT_MESSAGE_SECONDS: f32 = 3.0;

/// Whose a variable or a timer is: one for the instance, or one for each participant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Shared,
    Player,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarValue {
    Flag(bool),
    Int(i64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioVar {
    pub name: String,
    pub scope: Scope,
    /// Also the variable's type.
    pub initial: VarValue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioTimer {
    pub name: String,
    pub scope: Scope,
    /// The countdown label on the HUD of the timer's players; None shows no countdown.
    pub hud: Option<String>,
}

/// A document id a block names. `None` until its author picks one: the map stays valid and the rule stays off.
pub type EntityRef = Option<String>;

/// What fires a rule. An entity is a document id; `None` for a vehicle means any vehicle.
#[derive(Debug, Clone, PartialEq)]
pub enum Trigger {
    Start,
    Join,
    Leave,
    ZoneEnter(EntityRef),
    ZoneLeave(EntityRef),
    CheckpointEnter(EntityRef),
    Pickup(EntityRef),
    VehicleEnter(Option<String>),
    VehicleExit(Option<String>),
    Death,
    Timer(String),
    Signal(String),
    /// An object of the map ends a movement; it fires for nobody.
    MoveEnd(EntityRef),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    Eq,
    Ne,
    Lt,
    Ge,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Var { var: String, op: Compare, value: VarValue },
    InVehicle(Option<String>),
}

/// Whom an action addresses: the player the rule fired for, or every participant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Player,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Motion {
    By([f32; 3]),
    To([f32; 3]),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// `rot` turns the object to it within the same movement; None keeps its rotation.
    Move {
        entity: EntityRef,
        motion: Motion,
        rot: Option<[f32; 3]>,
        ms: u32,
    },
    Rotate {
        entity: EntityRef,
        rot: [f32; 3],
        ms: u32,
    },
    Spawn(EntityRef),
    Despawn(EntityRef),
    SetVar {
        var: String,
        value: VarValue,
    },
    AddVar {
        var: String,
        value: i64,
    },
    TimerStart {
        timer: String,
        seconds: f32,
    },
    TimerStop(String),
    Message {
        text: String,
        subtitle: Option<String>,
        seconds: f32,
        to: Target,
    },
    GiveCheckpoint(EntityRef),
    Teleport(EntityRef),
    GiveWeapon {
        weapon: u32,
        ammo: u32,
    },
    SetHealth(f32),
    AttachBone {
        entity: EntityRef,
        bone: PedBone,
        offset: [f32; 3],
        rot: [f32; 3],
    },
    Success(Target),
    Fail(Target),
    Signal(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub when: Trigger,
    /// Each must hold.
    pub conditions: Vec<Condition>,
    /// When there are any, one of them must hold too.
    pub any: Vec<Condition>,
    /// What runs when the conditions hold.
    pub actions: Vec<Action>,
    /// What runs when they do not: the document's `else`.
    pub otherwise: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scenario {
    pub vars: Vec<ScenarioVar>,
    pub timers: Vec<ScenarioTimer>,
    pub rules: Vec<ScenarioRule>,
}

// Every key of a block is known: a misspelled one would otherwise be dropped without a word.
fn only(table: &toml::Table, keys: &[&str], what: &str) -> Result<(), String> {
    match table.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(key) => Err(format!("{what}: unknown key '{key}'")),
        None => Ok(()),
    }
}

fn list<'a>(table: &'a toml::Table, key: &str, cap: usize, what: &str) -> Result<Vec<&'a toml::Table>, String> {
    let items = match table.get(key) {
        None => return Ok(Vec::new()),
        // Lua cannot tell an emptied list from an empty table, so a resource saves one as the other.
        Some(toml::Value::Table(t)) if t.is_empty() => return Ok(Vec::new()),
        Some(toml::Value::Array(items)) => items,
        Some(_) => return Err(format!("{what}: {key} must be a list")),
    };
    if items.len() > cap {
        return Err(format!("{what}: {} {key} entries, the limit is {cap}", items.len()));
    }
    items
        .iter()
        .map(|v| {
            v.as_table()
                .ok_or_else(|| format!("{what}: each {key} must be a table"))
        })
        .collect()
}

fn name(table: &toml::Table, key: &str, what: &str) -> Result<String, String> {
    let text = table
        .get(key)
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("{what}: {key} must be a name"))?;
    let valid = !text.is_empty()
        && text.len() <= MAX_NAME_LEN
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if valid {
        Ok(text.to_string())
    } else {
        Err(format!(
            "{what}: {key} '{text}' must be 1..{MAX_NAME_LEN} of a-z, 0-9 and _"
        ))
    }
}

// One line of printable text; `required` refuses an empty one.
fn line(table: &toml::Table, key: &str, max: usize, required: bool, what: &str) -> Result<Option<String>, String> {
    let text = match table.get(key) {
        None if !required => return Ok(None),
        None => return Err(format!("{what}: {key} is missing")),
        Some(value) => value.as_str().ok_or_else(|| format!("{what}: {key} must be text"))?,
    };
    if text.is_empty() && required {
        return Err(format!("{what}: {key} is empty"));
    }
    if text.len() > max || text.chars().any(char::is_control) {
        return Err(format!("{what}: {key} must be one line of up to {max} bytes"));
    }
    Ok((!text.is_empty()).then(|| text.to_string()))
}

// A document id, or none when the block names nothing yet; the entity behind it is resolved later.
fn entity(table: &toml::Table, what: &str) -> Result<EntityRef, String> {
    let Some(value) = table.get("entity") else {
        return Ok(None);
    };
    let mut probe = toml::Table::new();
    probe.insert("id".to_string(), value.clone());
    text_id(&probe, &format!("{what}: entity")).map(Some)
}

fn scope(table: &toml::Table, what: &str) -> Result<Scope, String> {
    match table.get("scope").and_then(toml::Value::as_str) {
        None if !table.contains_key("scope") => Ok(Scope::Shared),
        Some("shared") => Ok(Scope::Shared),
        Some("player") => Ok(Scope::Player),
        _ => Err(format!("{what}: scope must be \"shared\" or \"player\"")),
    }
}

fn target(table: &toml::Table, what: &str) -> Result<Target, String> {
    match table.get("to").and_then(toml::Value::as_str) {
        None if !table.contains_key("to") => Ok(Target::Player),
        Some("player") => Ok(Target::Player),
        Some("all") => Ok(Target::All),
        _ => Err(format!("{what}: to must be \"player\" or \"all\"")),
    }
}

fn var_value(value: Option<&toml::Value>, what: &str) -> Result<VarValue, String> {
    match value {
        Some(toml::Value::Boolean(v)) => Ok(VarValue::Flag(*v)),
        Some(toml::Value::Integer(v)) => Ok(VarValue::Int(*v)),
        _ => Err(format!("{what}: value must be true, false or a whole number")),
    }
}

fn whole(table: &toml::Table, key: &str, range: std::ops::RangeInclusive<i64>, what: &str) -> Result<i64, String> {
    match table.get(key).and_then(toml::Value::as_integer) {
        Some(v) if range.contains(&v) => Ok(v),
        _ => Err(format!(
            "{what}: {key} must be a whole number {}..{}",
            range.start(),
            range.end()
        )),
    }
}

fn seconds(
    table: &toml::Table,
    key: &str,
    min: f32,
    max: f32,
    default: Option<f32>,
    what: &str,
) -> Result<f32, String> {
    let value = match (table.get(key), default) {
        (None, Some(default)) => default,
        (value, _) => number(value, &format!("{what}: {key}"))?,
    };
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(format!("{what}: {key} must be {min}..{max} seconds"))
    }
}

fn parse_var(entry: &toml::Table) -> Result<ScenarioVar, String> {
    only(entry, &["name", "scope", "type", "initial"], "scenario var")?;
    let name = name(entry, "name", "scenario var")?;
    let what = format!("scenario var '{name}'");
    let initial = match (entry.get("type").and_then(toml::Value::as_str), entry.get("initial")) {
        (Some("flag"), None) => VarValue::Flag(false),
        (Some("int"), None) => VarValue::Int(0),
        (Some("flag"), Some(toml::Value::Boolean(v))) => VarValue::Flag(*v),
        (Some("int"), Some(toml::Value::Integer(v))) => VarValue::Int(*v),
        (Some("flag" | "int"), Some(_)) => return Err(format!("{what}: initial does not fit its type")),
        _ => return Err(format!("{what}: type must be \"flag\" or \"int\"")),
    };
    Ok(ScenarioVar {
        scope: scope(entry, &what)?,
        name,
        initial,
    })
}

fn parse_timer(entry: &toml::Table) -> Result<ScenarioTimer, String> {
    only(entry, &["name", "scope", "hud"], "scenario timer")?;
    let name = name(entry, "name", "scenario timer")?;
    let what = format!("scenario timer '{name}'");
    Ok(ScenarioTimer {
        scope: scope(entry, &what)?,
        hud: line(entry, "hud", MAX_HUD_LEN, false, &what)?,
        name,
    })
}

fn parse_trigger(when: &toml::Table, what: &str) -> Result<Trigger, String> {
    let event = when
        .get("event")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("{what}: when has no event"))?;
    let what = format!("{what}: when {event}");
    let keys: &[&str] = match event {
        "start" | "join" | "leave" | "death" => &["event"],
        "timer" => &["event", "timer"],
        "signal" => &["event", "name"],
        _ => &["event", "entity"],
    };
    only(when, keys, &what)?;
    Ok(match event {
        "start" => Trigger::Start,
        "join" => Trigger::Join,
        "leave" => Trigger::Leave,
        "death" => Trigger::Death,
        "zone_enter" => Trigger::ZoneEnter(entity(when, &what)?),
        "zone_leave" => Trigger::ZoneLeave(entity(when, &what)?),
        "checkpoint_enter" => Trigger::CheckpointEnter(entity(when, &what)?),
        "pickup" => Trigger::Pickup(entity(when, &what)?),
        "vehicle_enter" => Trigger::VehicleEnter(entity(when, &what)?),
        "vehicle_exit" => Trigger::VehicleExit(entity(when, &what)?),
        "timer" => Trigger::Timer(name(when, "timer", &what)?),
        "signal" => Trigger::Signal(name(when, "name", &what)?),
        "move_end" => Trigger::MoveEnd(entity(when, &what)?),
        _ => return Err(format!("{what}: unknown event")),
    })
}

fn parse_condition(entry: &toml::Table, what: &str) -> Result<Condition, String> {
    let check = entry
        .get("check")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("{what}: a condition has no check"))?;
    let what = format!("{what}: if {check}");
    match check {
        "var" => {
            only(entry, &["check", "var", "op", "value"], &what)?;
            let op = match entry.get("op").and_then(toml::Value::as_str) {
                Some("eq") => Compare::Eq,
                Some("ne") => Compare::Ne,
                Some("lt") => Compare::Lt,
                Some("ge") => Compare::Ge,
                _ => return Err(format!("{what}: op must be eq, ne, lt or ge")),
            };
            let value = var_value(entry.get("value"), &what)?;
            if matches!(op, Compare::Lt | Compare::Ge) && !matches!(value, VarValue::Int(_)) {
                return Err(format!("{what}: lt and ge compare whole numbers"));
            }
            Ok(Condition::Var {
                var: name(entry, "var", &what)?,
                op,
                value,
            })
        }
        "in_vehicle" => {
            only(entry, &["check", "entity"], &what)?;
            Ok(Condition::InVehicle(entity(entry, &what)?))
        }
        _ => Err(format!("{what}: unknown check")),
    }
}

fn ms(entry: &toml::Table, what: &str) -> Result<u32, String> {
    match entry.get("ms") {
        None => Ok(1000),
        Some(_) => Ok(whole(entry, "ms", 1..=MAX_MOVE_MS, what)? as u32),
    }
}

fn rotation(entry: &toml::Table, key: &str, what: &str) -> Result<[f32; 3], String> {
    let rot = match entry.get(key) {
        None => [0.0; 3],
        some => vec3(some, &format!("{what}: {key}"))?,
    };
    if object_rotation_ok(rot) {
        Ok(rot)
    } else {
        Err(format!("{what}: {key} is out of range"))
    }
}

fn parse_action(entry: &toml::Table, what: &str) -> Result<Action, String> {
    let action = entry
        .get("action")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("{what}: an action has no name"))?;
    let what = format!("{what}: do {action}");
    let keys: &[&str] = match action {
        "move" => &["action", "entity", "by", "to", "rot", "ms"],
        "rotate" => &["action", "entity", "rot", "ms"],
        "spawn" | "despawn" | "give_checkpoint" | "teleport" => &["action", "entity"],
        "set_var" | "add_var" => &["action", "var", "value"],
        "timer_start" => &["action", "timer", "seconds"],
        "timer_stop" => &["action", "timer"],
        "message" => &["action", "text", "subtitle", "seconds", "to"],
        "give_weapon" => &["action", "weapon", "ammo"],
        "set_health" => &["action", "value"],
        "attach_bone" => &["action", "entity", "bone", "offset", "rot"],
        "success" | "fail" => &["action", "to"],
        "signal" => &["action", "name"],
        _ => return Err(format!("{what}: unknown action")),
    };
    only(entry, keys, &what)?;
    Ok(match action {
        "move" => {
            let motion = match (entry.get("by"), entry.get("to")) {
                (Some(by), None) => Motion::By(vec3(Some(by), &format!("{what}: by"))?),
                (None, Some(to)) => {
                    let to = vec3(Some(to), &format!("{what}: to"))?;
                    if !pos_in_world(to) {
                        return Err(format!("{what}: to is outside the world"));
                    }
                    Motion::To(to)
                }
                _ => return Err(format!("{what}: give exactly one of by and to")),
            };
            Action::Move {
                entity: entity(entry, &what)?,
                motion,
                rot: match entry.get("rot") {
                    None => None,
                    Some(_) => Some(rotation(entry, "rot", &what)?),
                },
                ms: ms(entry, &what)?,
            }
        }
        "rotate" => Action::Rotate {
            entity: entity(entry, &what)?,
            rot: rotation(entry, "rot", &what)?,
            ms: ms(entry, &what)?,
        },
        "spawn" => Action::Spawn(entity(entry, &what)?),
        "despawn" => Action::Despawn(entity(entry, &what)?),
        "give_checkpoint" => Action::GiveCheckpoint(entity(entry, &what)?),
        "teleport" => Action::Teleport(entity(entry, &what)?),
        "set_var" => Action::SetVar {
            var: name(entry, "var", &what)?,
            value: var_value(entry.get("value"), &what)?,
        },
        "add_var" => Action::AddVar {
            var: name(entry, "var", &what)?,
            value: match entry.get("value") {
                Some(toml::Value::Integer(v)) => *v,
                _ => return Err(format!("{what}: value must be a whole number")),
            },
        },
        "timer_start" => Action::TimerStart {
            timer: name(entry, "timer", &what)?,
            seconds: seconds(entry, "seconds", MIN_TIMER_SECONDS, MAX_TIMER_SECONDS, None, &what)?,
        },
        "timer_stop" => Action::TimerStop(name(entry, "timer", &what)?),
        "message" => Action::Message {
            text: line(entry, "text", MAX_MESSAGE_LEN, true, &what)?.unwrap_or_default(),
            subtitle: line(entry, "subtitle", MAX_SUBTITLE_LEN, false, &what)?,
            seconds: seconds(
                entry,
                "seconds",
                MIN_MESSAGE_SECONDS,
                MAX_MESSAGE_SECONDS,
                Some(DEFAULT_MESSAGE_SECONDS),
                &what,
            )?,
            to: target(entry, &what)?,
        },
        "give_weapon" => {
            let weapon = whole(entry, "weapon", 1..=i64::from(u8::MAX), &what)? as u32;
            if !is_valid_weapon_type(weapon) {
                return Err(format!("{what}: weapon {weapon} cannot be given"));
            }
            Action::GiveWeapon {
                weapon,
                ammo: whole(entry, "ammo", 0..=i64::from(MAX_WEAPON_AMMO), &what)? as u32,
            }
        }
        "set_health" => {
            let value = number(entry.get("value"), &format!("{what}: value"))?;
            if !(0.0..=MAX_VITAL_SET).contains(&value) {
                return Err(format!("{what}: value must be 0..{MAX_VITAL_SET}"));
            }
            Action::SetHealth(value)
        }
        "attach_bone" => {
            let bone = entry
                .get("bone")
                .and_then(toml::Value::as_str)
                .and_then(PedBone::from_name)
                .ok_or_else(|| format!("{what}: bone must name a bone of the body"))?;
            let offset = match entry.get("offset") {
                None => [0.0; 3],
                some => vec3(some, &format!("{what}: offset"))?,
            };
            if !object_offset_ok(offset) {
                return Err(format!("{what}: offset is out of range"));
            }
            Action::AttachBone {
                entity: entity(entry, &what)?,
                bone,
                offset,
                rot: rotation(entry, "rot", &what)?,
            }
        }
        "success" => Action::Success(target(entry, &what)?),
        "fail" => Action::Fail(target(entry, &what)?),
        "signal" => Action::Signal(name(entry, "name", &what)?),
        _ => unreachable!("the keys above list every action"),
    })
}

fn parse_rule(entry: &toml::Table) -> Result<ScenarioRule, String> {
    only(
        entry,
        &["id", "name", "enabled", "when", "if", "any", "do", "else"],
        "scenario rule",
    )?;
    let id = text_id(entry, "scenario rule")?;
    let what = format!("rule '{id}'");
    let when = entry
        .get("when")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| format!("{what}: when must be a table"))?;
    let conditions = |key: &str| {
        list(entry, key, MAX_CONDITIONS, &what)?
            .into_iter()
            .map(|c| parse_condition(c, &what))
            .collect::<Result<Vec<_>, _>>()
    };
    let (all, any) = (conditions("if")?, conditions("any")?);
    if all.len() + any.len() > MAX_CONDITIONS {
        return Err(format!(
            "{what}: {} conditions in if and any, the limit is {MAX_CONDITIONS}",
            all.len() + any.len()
        ));
    }
    let actions = |key: &str| {
        list(entry, key, MAX_ACTIONS, &what)?
            .into_iter()
            .map(|a| parse_action(a, &what))
            .collect::<Result<Vec<_>, _>>()
    };
    let (then, otherwise) = (actions("do")?, actions("else")?);
    if then.len() + otherwise.len() > MAX_ACTIONS {
        return Err(format!(
            "{what}: {} actions in do and else, the limit is {MAX_ACTIONS}",
            then.len() + otherwise.len()
        ));
    }
    let enabled = match entry.get("enabled") {
        None => true,
        Some(toml::Value::Boolean(v)) => *v,
        Some(_) => return Err(format!("{what}: enabled must be true or false")),
    };
    Ok(ScenarioRule {
        name: line(entry, "name", MAX_RULE_NAME_LEN, false, &what)?.unwrap_or_default(),
        when: parse_trigger(when, &what)?,
        id,
        enabled,
        conditions: all,
        any,
        actions: then,
        otherwise,
    })
}

/// The section as a scenario, or why it is not one. Rule ids share the document's ids: the caller checks them.
pub(super) fn parse_scenario(section: &toml::Value) -> Result<Scenario, String> {
    let section = section
        .as_table()
        .ok_or_else(|| "scenario must be a table".to_string())?;
    only(section, &["var", "timer", "rule"], "scenario")?;
    let vars = list(section, "var", MAX_VARS, "scenario")?
        .into_iter()
        .map(parse_var)
        .collect::<Result<Vec<_>, _>>()?;
    let timers = list(section, "timer", MAX_TIMERS, "scenario")?
        .into_iter()
        .map(parse_timer)
        .collect::<Result<Vec<_>, _>>()?;
    let rules = list(section, "rule", MAX_RULES, "scenario")?
        .into_iter()
        .map(parse_rule)
        .collect::<Result<Vec<_>, _>>()?;
    // One namespace for both, so a picker in the editor never shows two things under one name.
    let mut names = HashSet::new();
    for name in vars.iter().map(|v| &v.name).chain(timers.iter().map(|t| &t.name)) {
        if !names.insert(name.as_str()) {
            return Err(format!("scenario: the name '{name}' is declared twice"));
        }
    }
    Ok(Scenario { vars, timers, rules })
}

/// The family a rule needs an entity of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Colshape,
    Checkpoint,
    Pickup,
    Vehicle,
    Object,
    Point,
    // An object, a vehicle or a pickup that stands alone: `Map:spawn` makes it again.
    Spawnable,
}

impl Family {
    fn name(self) -> &'static str {
        match self {
            Family::Colshape => "colshape",
            Family::Checkpoint => "checkpoint",
            Family::Pickup => "pickup",
            Family::Vehicle => "vehicle",
            Family::Object => "object",
            Family::Point => "point",
            Family::Spawnable => "object, vehicle or pickup",
        }
    }

    fn holds(self, document: &MapDocument, id: &str) -> bool {
        let object = || document.objects.iter().any(|o| o.id == id);
        match self {
            Family::Colshape => document.colshapes.iter().any(|c| c.id == id),
            Family::Checkpoint => document.checkpoints.iter().any(|c| c.id == id),
            Family::Pickup => document.pickups.iter().any(|p| p.id == id),
            Family::Vehicle => document.vehicles.iter().any(|v| v.id == id),
            Family::Object => object(),
            Family::Point => document.points.iter().any(|p| p.id == id),
            Family::Spawnable => {
                document.spawnable_object(id).is_some()
                    || Family::Vehicle.holds(document, id)
                    || Family::Pickup.holds(document, id)
            }
        }
    }
}

/// What the scenario names, checked against the document: why each rule cannot run, by its index. A rule here is off
/// for the whole instance; the rest run.
pub fn broken_rules(scenario: &Scenario, document: &MapDocument) -> Vec<(usize, String)> {
    let var = |name: &str| scenario.vars.iter().find(|v| v.name == name);
    let timer_known = |name: &str| scenario.timers.iter().any(|t| t.name == name);
    let entity = |family: Family, id: &EntityRef| -> Result<(), String> {
        match id {
            None => Err(format!("it names no {} yet", family.name())),
            Some(id) if family.holds(document, id) => Ok(()),
            Some(id) => Err(format!("the map has no {} '{id}'", family.name())),
        }
    };
    let timer = |name: &str| -> Result<(), String> {
        if timer_known(name) {
            Ok(())
        } else {
            Err(format!("no timer '{name}'"))
        }
    };
    let var_fits = |name: &str, value: Option<VarValue>, int_only: bool| -> Result<(), String> {
        let Some(declared) = var(name) else {
            return Err(format!("no variable '{name}'"));
        };
        let int = matches!(declared.initial, VarValue::Int(_));
        let fits = match value {
            Some(VarValue::Int(_)) => int,
            Some(VarValue::Flag(_)) => !int,
            None => true,
        } && (!int_only || int);
        if fits {
            Ok(())
        } else {
            Err(format!("variable '{name}' holds another type"))
        }
    };
    let personal_var = |name: &str| var(name).is_some_and(|v| v.scope == Scope::Player);
    let personal_timer = |name: &str| {
        scenario
            .timers
            .iter()
            .any(|t| t.name == name && t.scope == Scope::Player)
    };
    let check_rule = |rule: &ScenarioRule| -> Result<(), String> {
        match &rule.when {
            Trigger::ZoneEnter(id) | Trigger::ZoneLeave(id) => entity(Family::Colshape, id)?,
            Trigger::CheckpointEnter(id) => entity(Family::Checkpoint, id)?,
            Trigger::Pickup(id) => entity(Family::Pickup, id)?,
            Trigger::VehicleEnter(id @ Some(_)) | Trigger::VehicleExit(id @ Some(_)) => entity(Family::Vehicle, id)?,
            Trigger::Timer(name) => timer(name)?,
            Trigger::MoveEnd(id) => entity(Family::Object, id)?,
            _ => {}
        }
        // A block that acts on the rule's player fails at every firing of a trigger that has none.
        let nobody = match &rule.when {
            Trigger::Start | Trigger::MoveEnd(_) => true,
            Trigger::Timer(name) => !personal_timer(name),
            _ => false,
        };
        let player = |needs: bool, what: &str| -> Result<(), String> {
            if nobody && needs {
                Err(format!("{what} needs a player, and its trigger fires for nobody"))
            } else {
                Ok(())
            }
        };
        for condition in rule.conditions.iter().chain(&rule.any) {
            match condition {
                Condition::Var { var, op, value } => {
                    var_fits(var, Some(*value), matches!(op, Compare::Lt | Compare::Ge))?;
                    player(personal_var(var), &format!("variable '{var}'"))?;
                }
                Condition::InVehicle(id) => {
                    if id.is_some() {
                        entity(Family::Vehicle, id)?;
                    }
                    player(true, "in_vehicle")?;
                }
            }
        }
        for action in rule.actions.iter().chain(&rule.otherwise) {
            match action {
                Action::Move { entity: id, .. } | Action::Rotate { entity: id, .. } => entity(Family::Object, id)?,
                Action::AttachBone { entity: id, .. } => {
                    entity(Family::Object, id)?;
                    player(true, "attach_bone")?;
                }
                Action::Spawn(id) | Action::Despawn(id) => entity(Family::Spawnable, id)?,
                Action::GiveCheckpoint(id) => {
                    entity(Family::Checkpoint, id)?;
                    player(true, "give_checkpoint")?;
                }
                Action::Teleport(id) => {
                    entity(Family::Point, id)?;
                    player(true, "teleport")?;
                }
                Action::SetVar { var, value } => {
                    var_fits(var, Some(*value), false)?;
                    player(personal_var(var), &format!("variable '{var}'"))?;
                }
                Action::AddVar { var, .. } => {
                    var_fits(var, None, true)?;
                    player(personal_var(var), &format!("variable '{var}'"))?;
                }
                Action::TimerStart { timer: name, .. } | Action::TimerStop(name) => {
                    timer(name)?;
                    player(personal_timer(name), &format!("timer '{name}'"))?;
                }
                Action::Message { to, .. } => player(*to == Target::Player, "message")?,
                Action::GiveWeapon { .. } => player(true, "give_weapon")?,
                Action::SetHealth(_) => player(true, "set_health")?,
                Action::Success(to) => player(*to == Target::Player, "success")?,
                Action::Fail(to) => player(*to == Target::Player, "fail")?,
                Action::Signal(_) => {}
            }
        }
        Ok(())
    };
    scenario
        .rules
        .iter()
        .enumerate()
        .filter_map(|(at, rule)| check_rule(rule).err().map(|why| (at, why)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::parse_document;

    const EXAMPLE: &str = r#"
version = 2

[[object]]
id = "gate"
model = 980
pos = [366.0, -2045.0, 9.5]
rot = [0.0, 0.0, 0.0]

[[scenario.var]]
name = "gate_open"
type = "flag"

[[scenario.var]]
name = "laps"
scope = "player"
type = "int"
initial = 3

[[scenario.timer]]
name = "escape"
scope = "player"
hud = "Escape"

[[scenario.rule]]
id = "r1"
name = "Gate opens"
when = { event = "zone_enter", entity = "yard" }
if = [
  { check = "var", var = "gate_open", op = "eq", value = false },
  { check = "var", var = "laps", op = "ge", value = 1 },
  { check = "in_vehicle" },
]
do = [
  { action = "move", entity = "gate", by = [0, 0, -6], rot = [0, 0, 45], ms = 2000 },
  { action = "rotate", entity = "gate", rot = [0, 0, 90] },
  { action = "spawn", entity = "car" },
  { action = "despawn", entity = "car" },
  { action = "set_var", var = "gate_open", value = true },
  { action = "add_var", var = "laps", value = -1 },
  { action = "timer_start", timer = "escape", seconds = 60 },
  { action = "timer_stop", timer = "escape" },
  { action = "message", text = "Grab a car", subtitle = "Stay inside", to = "all" },
  { action = "give_checkpoint", entity = "goal" },
  { action = "teleport", entity = "start" },
  { action = "give_weapon", weapon = 22, ammo = 50 },
  { action = "set_health", value = 100 },
  { action = "attach_bone", entity = "bag", bone = "spine", offset = [0, -0.25, 0] },
  { action = "signal", name = "loot" },
  { action = "success" },
  { action = "fail", to = "all" },
]

[[scenario.rule]]
id = "r2"
enabled = false
when = { event = "timer", timer = "escape" }

[[scenario.rule]]
id = "r3"
when = { event = "vehicle_enter" }

[[scenario.rule]]
id = "r4"
when = { event = "move_end", entity = "gate" }

[[scenario.rule]]
id = "r5"
when = { event = "death" }
if = [{ check = "var", var = "laps", op = "ge", value = 1 }]
any = [{ check = "in_vehicle" }, { check = "var", var = "gate_open", op = "eq", value = true }]
do = [{ action = "add_var", var = "laps", value = -1 }]
else = [{ action = "fail" }]
"#;

    fn scenario(text: &str) -> Result<Scenario, String> {
        let table: toml::Table = text.parse().map_err(|e| format!("toml: {e}"))?;
        parse_document(&table).map(|d| d.scenario.expect("a scenario"))
    }

    #[test]
    fn a_scenario_reads_every_block_with_its_defaults() {
        // `yard`, `car`, `goal`, `start` and `bag` are not in the map: what a rule names is resolved when it runs.
        let s = scenario(EXAMPLE).expect("valid");
        assert_eq!(s.vars[0].scope, Scope::Shared);
        assert_eq!(s.vars[0].initial, VarValue::Flag(false));
        assert_eq!((s.vars[1].scope, s.vars[1].initial), (Scope::Player, VarValue::Int(3)));
        assert_eq!(s.timers[0].hud.as_deref(), Some("Escape"));
        let r1 = &s.rules[0];
        assert_eq!((r1.name.as_str(), r1.enabled), ("Gate opens", true));
        assert_eq!(r1.when, Trigger::ZoneEnter(Some("yard".into())));
        assert_eq!(r1.conditions[2], Condition::InVehicle(None));
        assert_eq!(r1.actions.len(), 17);
        assert_eq!(
            r1.actions[0],
            Action::Move {
                entity: Some("gate".into()),
                motion: Motion::By([0.0, 0.0, -6.0]),
                rot: Some([0.0, 0.0, 45.0]),
                ms: 2000
            }
        );
        assert!(
            matches!(r1.actions[1], Action::Rotate { ms: 1000, .. }),
            "a default time"
        );
        assert!(matches!(
            &r1.actions[8],
            Action::Message { seconds, to: Target::All, .. } if *seconds == 3.0
        ));
        assert!(matches!(
            r1.actions[13],
            Action::AttachBone {
                bone: PedBone::Spine,
                rot: [0.0, 0.0, 0.0],
                ..
            }
        ));
        assert_eq!(r1.actions[15], Action::Success(Target::Player));
        assert!(!s.rules[1].enabled);
        assert!(s.rules[1].actions.is_empty());
        assert_eq!(s.rules[2].when, Trigger::VehicleEnter(None));
        assert_eq!(s.rules[3].when, Trigger::MoveEnd(Some("gate".into())));
        let r5 = &s.rules[4];
        assert_eq!((r5.conditions.len(), r5.any.len()), (1, 2));
        assert_eq!(r5.any[0], Condition::InVehicle(None));
        assert_eq!(r5.otherwise, vec![Action::Fail(Target::Player)]);
        assert!(r1.any.is_empty() && r1.otherwise.is_empty(), "both are optional");
    }

    #[test]
    fn a_block_that_acts_on_the_player_breaks_a_rule_whose_trigger_fires_for_nobody() {
        let map = |when: &str, block: &str| {
            format!(
                "{EXAMPLE}\n[[scenario.var]]\nname = \"score\"\ntype = \"int\"\n\n\
                 [[scenario.timer]]\nname = \"round\"\n\n\
                 [[scenario.rule]]\nid = \"x\"\nwhen = {when}\n{block}\n"
            )
        };
        let why = |when: &str, block: &str| {
            let table: toml::Table = map(when, block).parse().expect("toml");
            let document = parse_document(&table).expect("valid");
            let broken = broken_rules(document.scenario.as_ref().expect("a scenario"), &document);
            broken.into_iter().find(|(at, _)| *at == 5).map(|(_, why)| why)
        };
        let start = r#"{ event = "start" }"#;
        let nobody = |what: &str| Some(format!("{what} needs a player, and its trigger fires for nobody"));
        assert_eq!(
            why(start, r#"do = [{ action = "teleport", entity = "start" }]"#),
            Some("the map has no point 'start'".into()),
            "the entity is checked first"
        );
        let cases = [
            (r#"do = [{ action = "message", text = "Hi" }]"#, nobody("message")),
            (r#"do = [{ action = "message", text = "Hi", to = "all" }]"#, None),
            (r#"do = [{ action = "success" }]"#, nobody("success")),
            (r#"do = [{ action = "fail", to = "all" }]"#, None),
            (
                r#"do = [{ action = "give_weapon", weapon = 22, ammo = 1 }]"#,
                nobody("give_weapon"),
            ),
            (r#"do = [{ action = "set_health", value = 50 }]"#, nobody("set_health")),
            (
                r#"do = [{ action = "add_var", var = "laps", value = 1 }]"#,
                nobody("variable 'laps'"),
            ),
            (r#"do = [{ action = "add_var", var = "score", value = 1 }]"#, None),
            (
                r#"do = [{ action = "timer_start", timer = "escape", seconds = 5 }]"#,
                nobody("timer 'escape'"),
            ),
            (
                r#"do = [{ action = "timer_start", timer = "round", seconds = 5 }]"#,
                None,
            ),
            (r#"if = [{ check = "in_vehicle" }]"#, nobody("in_vehicle")),
            (r#"any = [{ check = "in_vehicle" }]"#, nobody("in_vehicle")),
            (
                r#"else = [{ action = "set_health", value = 50 }]"#,
                nobody("set_health"),
            ),
            (
                r#"else = [{ action = "teleport", entity = "start" }]"#,
                Some("the map has no point 'start'".into()),
            ),
            (
                r#"if = [{ check = "var", var = "laps", op = "ge", value = 1 }]"#,
                nobody("variable 'laps'"),
            ),
            (
                r#"do = [{ action = "move", entity = "gate", by = [0, 0, 1] }, { action = "signal", name = "go" }]"#,
                None,
            ),
        ];
        for (block, expected) in cases {
            assert_eq!(why(start, block), expected, "{block}");
        }
        // The same blocks under other triggers: a shared timer and a moved object fire for nobody too, while a
        // player's timer and a signal may carry a player.
        assert_eq!(
            why(
                r#"{ event = "timer", timer = "round" }"#,
                r#"do = [{ action = "success" }]"#
            ),
            nobody("success")
        );
        assert_eq!(
            why(
                r#"{ event = "move_end", entity = "gate" }"#,
                r#"do = [{ action = "success" }]"#
            ),
            nobody("success")
        );
        assert_eq!(
            why(
                r#"{ event = "timer", timer = "escape" }"#,
                r#"do = [{ action = "success" }]"#
            ),
            None
        );
        assert_eq!(
            why(
                r#"{ event = "signal", name = "go" }"#,
                r#"do = [{ action = "success" }]"#
            ),
            None
        );
    }

    #[test]
    fn a_block_that_names_nothing_yet_keeps_the_map_and_its_rule_stays_off() {
        let text = EXAMPLE
            .replace(
                r#"when = { event = "zone_enter", entity = "yard" }"#,
                r#"when = { event = "zone_enter" }"#,
            )
            .replace(r#"{ action = "spawn", entity = "car" },"#, r#"{ action = "spawn" },"#);
        let table: toml::Table = text.parse().expect("toml");
        let document = parse_document(&table).expect("valid");
        let s = document.scenario.as_ref().expect("a scenario");
        assert_eq!(s.rules[0].when, Trigger::ZoneEnter(None));
        assert_eq!(s.rules[0].actions[2], Action::Spawn(None));
        let broken = broken_rules(s, &document);
        assert_eq!(broken, vec![(0, "it names no colshape yet".to_string())]);
    }

    #[test]
    fn a_scenario_that_breaks_its_format_refuses_the_map() {
        let rule = |body: &str| EXAMPLE.replace(r#"when = { event = "vehicle_enter" }"#, body);
        let first_action = |action: &str| {
            EXAMPLE.replace(
                r#"{ action = "move", entity = "gate", by = [0, 0, -6], rot = [0, 0, 45], ms = 2000 },"#,
                &format!("{action},"),
            )
        };
        let mut cases = vec![
            (
                "unknown section key",
                EXAMPLE.replace(
                    "[[scenario.var]]\nname = \"laps\"",
                    "[[scenario.flag]]\nname = \"laps\"",
                ),
            ),
            ("unknown event", rule(r#"when = { event = "jump" }"#)),
            ("no when", rule("")),
            ("extra key", rule(r#"when = { event = "death", entity = "x" }"#)),
            ("bad entity id", rule(r#"when = { event = "pickup", entity = "a b" }"#)),
            ("bad signal name", rule(r#"when = { event = "signal", name = "Loot" }"#)),
            (
                "unknown op",
                rule(
                    "when = { event = \"death\" }\nif = [{ check = \"var\", var = \"laps\", op = \"gt\", value = 1 }]",
                ),
            ),
            (
                "lt on a flag",
                rule(
                    "when = { event = \"death\" }\nif = [{ check = \"var\", var = \"gate_open\", op = \"lt\", value = true }]",
                ),
            ),
            (
                "unknown check",
                rule("when = { event = \"death\" }\nif = [{ check = \"alive\" }]"),
            ),
            (
                "by and to",
                first_action(r#"{ action = "move", entity = "gate", by = [0, 0, 1], to = [0, 0, 1] }"#),
            ),
            (
                "neither by nor to",
                first_action(r#"{ action = "move", entity = "gate" }"#),
            ),
            (
                "move time",
                first_action(r#"{ action = "move", entity = "gate", by = [0, 0, 1], ms = 0 }"#),
            ),
            ("unknown action", first_action(r#"{ action = "explode" }"#)),
            (
                "vehicle weapon",
                first_action(r#"{ action = "give_weapon", weapon = 20, ammo = 1 }"#),
            ),
            ("health", first_action(r#"{ action = "set_health", value = 500 }"#)),
            (
                "bone",
                first_action(r#"{ action = "attach_bone", entity = "bag", bone = "tail" }"#),
            ),
            (
                "offset",
                first_action(r#"{ action = "attach_bone", entity = "bag", bone = "head", offset = [0, 0, 1001] }"#),
            ),
            ("empty message", first_action(r#"{ action = "message", text = "" }"#)),
            (
                "long message",
                first_action(&format!(r#"{{ action = "message", text = "{}" }}"#, "x".repeat(64))),
            ),
            ("two lines", first_action(r#"{ action = "message", text = "a\nb" }"#)),
            (
                "message time",
                first_action(r#"{ action = "message", text = "a", seconds = 0 }"#),
            ),
            ("target", first_action(r#"{ action = "fail", to = "team" }"#)),
            (
                "timer time",
                first_action(r#"{ action = "timer_start", timer = "escape", seconds = 0 }"#),
            ),
            (
                "add a flag",
                first_action(r#"{ action = "add_var", var = "laps", value = true }"#),
            ),
            (
                "var value",
                first_action(r#"{ action = "set_var", var = "laps", value = 1.5 }"#),
            ),
            ("initial type", EXAMPLE.replace("initial = 3", "initial = true")),
            ("var type", EXAMPLE.replace("type = \"int\"", "type = \"text\"")),
            (
                "scope",
                EXAMPLE.replace("scope = \"player\"\ntype", "scope = \"team\"\ntype"),
            ),
            ("name twice", EXAMPLE.replace("name = \"escape\"", "name = \"laps\"")),
            ("rule id of an entity", EXAMPLE.replace("id = \"r3\"", "id = \"gate\"")),
            ("rule id twice", EXAMPLE.replace("id = \"r3\"", "id = \"r1\"")),
            ("enabled", EXAMPLE.replace("enabled = false", "enabled = 0")),
            ("long rule name", EXAMPLE.replace("Gate opens", &"x".repeat(49))),
        ];
        let actions = vec![r#"{ action = "success" }"#; MAX_ACTIONS + 1].join(", ");
        cases.push((
            "too many actions",
            rule(&format!("when = {{ event = \"death\" }}\ndo = [{actions}]")),
        ));
        let rules: String = (0..=MAX_RULES)
            .map(|i| format!("\n[[scenario.rule]]\nid = \"x{i}\"\nwhen = {{ event = \"death\" }}\n"))
            .collect();
        cases.push(("too many rules", format!("{EXAMPLE}{rules}")));
        let declared = |table: &str, cap: usize, extra: &str| -> String {
            (0..=cap)
                .map(|i| format!("\n[[scenario.{table}]]\nname = \"n{i}\"\n{extra}"))
                .collect()
        };
        cases.push((
            "too many vars",
            format!("{EXAMPLE}{}", declared("var", MAX_VARS, "type = \"flag\"\n")),
        ));
        cases.push((
            "too many timers",
            format!("{EXAMPLE}{}", declared("timer", MAX_TIMERS, "")),
        ));
        let conditions = [r#"{ check = "in_vehicle" }"#; MAX_CONDITIONS + 1].join(", ");
        cases.push((
            "too many conditions",
            rule(&format!("when = {{ event = \"death\" }}\nif = [{conditions}]")),
        ));
        let half = [r#"{ check = "in_vehicle" }"#; MAX_CONDITIONS / 2].join(", ");
        cases.push((
            "too many conditions in if and any",
            rule(&format!(
                "when = {{ event = \"death\" }}\nif = [{half}, {half}]\nany = [{{ check = \"in_vehicle\" }}]"
            )),
        ));
        let half = vec![r#"{ action = "success" }"#; MAX_ACTIONS / 2].join(", ");
        cases.push((
            "too many actions in do and else",
            rule(&format!(
                "when = {{ event = \"death\" }}\ndo = [{half}]\nelse = [{half}, {{ action = \"fail\" }}]"
            )),
        ));
        cases.push((
            "unknown check in any",
            rule("when = { event = \"death\" }\nany = [{ check = \"alive\" }]"),
        ));
        cases.push((
            "unknown action in else",
            rule("when = { event = \"death\" }\nelse = [{ action = \"explode\" }]"),
        ));
        cases.push(("else not a list", rule("when = { event = \"death\" }\nelse = 1")));
        cases.push((
            "move with a turn out of range",
            first_action(r#"{ action = "move", entity = "gate", by = [0, 0, 1], rot = [0, 0, 3601] }"#),
        ));
        cases.push((
            "move_end without an object's id",
            rule(r#"when = { event = "move_end", name = "gate" }"#),
        ));
        cases.push((
            "move to outside the world",
            first_action(r#"{ action = "move", entity = "gate", to = [6651, 0, 0] }"#),
        ));
        cases.push(("section not a table", "version = 2\nscenario = 5\n".to_string()));
        cases.push(("rule not a table", "version = 2\n[scenario]\nrule = [1]\n".to_string()));
        cases.push(("rules not a list", "version = 2\n[scenario]\nrule = 1\n".to_string()));
        for (what, text) in cases {
            assert!(text != EXAMPLE, "{what}: the case changes nothing");
            assert!(scenario(&text).is_err(), "{what}");
        }
    }

    #[test]
    fn an_empty_table_stands_for_an_empty_list() {
        // What Lua saves after the last rule of a list is removed.
        let s = scenario("version = 2\n[scenario]\nrule = {}\nvar = {}\n").expect("valid");
        assert!(s.rules.is_empty() && s.vars.is_empty());
        assert!(
            scenario("version = 2\n[scenario]\nrule = { a = 1 }\n").is_err(),
            "a table with entries is not a list"
        );
    }
}
