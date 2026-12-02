//! `Map:start_scenario`: hands a loaded map's checked scenario to the executor, Lua that ships with the server and runs
//! in the loading resource's VM with the public `dlmp` API only (docs/adr/0077-map-scenarios-run-in-the-loading-resource.md).

use mlua::{AnyUserData, Function, Lua, Table, Value};

use crate::maps::{
    Action, Compare, Condition, MapDocument, MapModel, Motion, Scenario, Scope, Target, Trigger, VarValue, broken_rules,
};

const EXECUTOR: &str = include_str!("../scenario.lua");
const EXECUTOR_KEY: &str = "dlmp_scenario_executor";

/// The executor's module, loaded into the VM on first use.
fn executor(lua: &Lua) -> mlua::Result<Table> {
    if let Some(module) = lua.named_registry_value::<Option<Table>>(EXECUTOR_KEY)? {
        return Ok(module);
    }
    let module: Table = lua.load(EXECUTOR).set_name("=scenario").eval()?;
    lua.set_named_registry_value(EXECUTOR_KEY, &module)?;
    Ok(module)
}

/// Starts an instance from `data` (`scenario_to_lua`); the executor returns it, or nil and why.
pub(super) fn start(lua: &Lua, map: AnyUserData, data: Table, opts: Option<Table>) -> mlua::Result<(Value, Value)> {
    executor(lua)?.get::<Function>("start")?.call((map, data, opts))
}

/// Stops the map's running instance, if the executor was ever loaded and one runs.
pub(super) fn stop(lua: &Lua, map: &AnyUserData) -> mlua::Result<()> {
    match lua.named_registry_value::<Option<Table>>(EXECUTOR_KEY)? {
        Some(module) => module.get::<Function>("stop")?.call(map),
        None => Ok(()),
    }
}

fn scope(scope: Scope) -> &'static str {
    match scope {
        Scope::Shared => "shared",
        Scope::Player => "player",
    }
}

fn target(target: Target) -> &'static str {
    match target {
        Target::Player => "player",
        Target::All => "all",
    }
}

fn var_value(value: VarValue) -> Value {
    match value {
        VarValue::Flag(v) => Value::Boolean(v),
        VarValue::Int(v) => Value::Integer(v),
    }
}

fn vec3(lua: &Lua, v: [f32; 3]) -> mlua::Result<Table> {
    lua.create_sequence_from(v.iter().map(|&c| f64::from(c)))
}

fn block(lua: &Lua, kind_key: &str, kind: &str) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set(kind_key, kind)?;
    Ok(t)
}

fn trigger_to_lua(lua: &Lua, when: &Trigger) -> mlua::Result<Table> {
    let (event, key, value): (&str, &str, Option<&str>) = match when {
        Trigger::Start => ("start", "", None),
        Trigger::Join => ("join", "", None),
        Trigger::Leave => ("leave", "", None),
        Trigger::Death => ("death", "", None),
        Trigger::ZoneEnter(id) => ("zone_enter", "entity", id.as_deref()),
        Trigger::ZoneLeave(id) => ("zone_leave", "entity", id.as_deref()),
        Trigger::CheckpointEnter(id) => ("checkpoint_enter", "entity", id.as_deref()),
        Trigger::Pickup(id) => ("pickup", "entity", id.as_deref()),
        Trigger::VehicleEnter(id) => ("vehicle_enter", "entity", id.as_deref()),
        Trigger::VehicleExit(id) => ("vehicle_exit", "entity", id.as_deref()),
        Trigger::Timer(name) => ("timer", "timer", Some(name)),
        Trigger::Signal(name) => ("signal", "name", Some(name)),
        Trigger::MoveEnd(id) => ("move_end", "entity", id.as_deref()),
    };
    let t = block(lua, "event", event)?;
    if let Some(value) = value {
        t.set(key, value)?;
    }
    Ok(t)
}

fn condition_to_lua(lua: &Lua, condition: &Condition) -> mlua::Result<Table> {
    match condition {
        Condition::Var { var, op, value } => {
            let t = block(lua, "check", "var")?;
            t.set("var", var.as_str())?;
            let op = match op {
                Compare::Eq => "eq",
                Compare::Ne => "ne",
                Compare::Lt => "lt",
                Compare::Ge => "ge",
            };
            t.set("op", op)?;
            t.set("value", var_value(*value))?;
            Ok(t)
        }
        Condition::InVehicle(id) => {
            let t = block(lua, "check", "in_vehicle")?;
            t.set("entity", id.as_deref())?;
            Ok(t)
        }
    }
}

fn action_to_lua(lua: &Lua, action: &Action, document: &MapDocument) -> mlua::Result<Table> {
    let entity = |kind: &str, id: &Option<String>| -> mlua::Result<Table> {
        let t = block(lua, "action", kind)?;
        t.set("entity", id.as_deref())?;
        Ok(t)
    };
    Ok(match action {
        Action::Move {
            entity: id,
            motion,
            rot,
            ms,
        } => {
            let t = entity("move", id)?;
            match motion {
                Motion::By(by) => t.set("by", vec3(lua, *by)?)?,
                Motion::To(to) => t.set("to", vec3(lua, *to)?)?,
            }
            if let Some(rot) = rot {
                t.set("rot", vec3(lua, *rot)?)?;
            }
            t.set("ms", *ms)?;
            t
        }
        Action::Rotate { entity: id, rot, ms } => {
            let t = entity("rotate", id)?;
            t.set("rot", vec3(lua, *rot)?)?;
            t.set("ms", *ms)?;
            t
        }
        Action::Spawn(id) => entity("spawn", id)?,
        Action::Despawn(id) => entity("despawn", id)?,
        Action::GiveCheckpoint(id) => entity("give_checkpoint", id)?,
        Action::Teleport(id) => entity("teleport", id)?,
        Action::SetVar { var, value } => {
            let t = block(lua, "action", "set_var")?;
            t.set("var", var.as_str())?;
            t.set("value", var_value(*value))?;
            t
        }
        Action::AddVar { var, value } => {
            let t = block(lua, "action", "add_var")?;
            t.set("var", var.as_str())?;
            t.set("value", *value)?;
            t
        }
        Action::TimerStart { timer, seconds } => {
            let t = block(lua, "action", "timer_start")?;
            t.set("timer", timer.as_str())?;
            t.set("seconds", f64::from(*seconds))?;
            t
        }
        Action::TimerStop(timer) => {
            let t = block(lua, "action", "timer_stop")?;
            t.set("timer", timer.as_str())?;
            t
        }
        Action::Message {
            text,
            subtitle,
            seconds,
            to,
        } => {
            let t = block(lua, "action", "message")?;
            t.set("text", text.as_str())?;
            t.set("subtitle", subtitle.as_deref())?;
            t.set("seconds", f64::from(*seconds))?;
            t.set("to", target(*to))?;
            t
        }
        Action::GiveWeapon { weapon, ammo } => {
            let t = block(lua, "action", "give_weapon")?;
            t.set("weapon", *weapon)?;
            t.set("ammo", *ammo)?;
            t
        }
        Action::SetHealth(value) => {
            let t = block(lua, "action", "set_health")?;
            t.set("value", f64::from(*value))?;
            t
        }
        Action::AttachBone {
            entity: id,
            bone,
            offset,
            rot,
        } => {
            let t = entity("attach_bone", id)?;
            t.set("bone", bone.name())?;
            t.set("offset", vec3(lua, *offset)?)?;
            t.set("rot", vec3(lua, *rot)?)?;
            // Each player wears a copy of the map object's model: the rule names what it looks like.
            if let Some(object) = document.objects.iter().find(|o| id.as_deref() == Some(o.id.as_str())) {
                match &object.model {
                    MapModel::Game(model) => t.set("model", *model)?,
                    MapModel::Resource { resource, model } => {
                        t.set("model", model.as_str())?;
                        t.set("model_resource", resource.as_str())?;
                    }
                }
                t.set("scale", f64::from(object.scale))?;
            }
            t
        }
        Action::Success(to) => {
            let t = block(lua, "action", "success")?;
            t.set("to", target(*to))?;
            t
        }
        Action::Fail(to) => {
            let t = block(lua, "action", "fail")?;
            t.set("to", target(*to))?;
            t
        }
        Action::Signal(name) => {
            let t = block(lua, "action", "signal")?;
            t.set("name", name.as_str())?;
            t
        }
    })
}

/// The scenario as the executor reads it: every default filled in, and why each broken rule cannot run.
pub(super) fn scenario_to_lua(
    lua: &Lua,
    name: &str,
    scenario: &Scenario,
    document: &MapDocument,
) -> mlua::Result<Table> {
    let out = lua.create_table()?;
    out.set("name", name)?;
    let vars = lua.create_table()?;
    for var in &scenario.vars {
        let t = lua.create_table()?;
        t.set("name", var.name.as_str())?;
        t.set("scope", scope(var.scope))?;
        t.set("initial", var_value(var.initial))?;
        vars.push(t)?;
    }
    out.set("vars", vars)?;
    let timers = lua.create_table()?;
    for timer in &scenario.timers {
        let t = lua.create_table()?;
        t.set("name", timer.name.as_str())?;
        t.set("scope", scope(timer.scope))?;
        t.set("hud", timer.hud.as_deref())?;
        timers.push(t)?;
    }
    out.set("timers", timers)?;
    let broken = broken_rules(scenario, document);
    let rules = lua.create_table()?;
    for (at, rule) in scenario.rules.iter().enumerate() {
        let t = lua.create_table()?;
        t.set("id", rule.id.as_str())?;
        t.set("name", rule.name.as_str())?;
        t.set("enabled", rule.enabled)?;
        let why = broken.iter().find(|(i, _)| *i == at).map(|(_, why)| why.as_str());
        t.set("broken", why)?;
        t.set("when", trigger_to_lua(lua, &rule.when)?)?;
        for (key, list) in [("conditions", &rule.conditions), ("any", &rule.any)] {
            let conditions = lua.create_table()?;
            for condition in list {
                conditions.push(condition_to_lua(lua, condition)?)?;
            }
            t.set(key, conditions)?;
        }
        for (key, list) in [("actions", &rule.actions), ("otherwise", &rule.otherwise)] {
            let actions = lua.create_table()?;
            for action in list {
                actions.push(action_to_lua(lua, action, document)?)?;
            }
            t.set(key, actions)?;
        }
        rules.push(t)?;
    }
    out.set("rules", rules)?;
    Ok(out)
}
