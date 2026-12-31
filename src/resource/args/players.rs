//! Arguments of player actions: messages, teleports, spawns and player readbacks.

use mlua::{FromLua, Lua, Table, Value};

use crate::protocol::{
    CONTROL_AIM, CONTROL_CROUCH, CONTROL_ENTER_EXIT, CONTROL_FIRE, CONTROL_JUMP, CONTROL_SPRINT, CONTROL_VEHICLE_FIRE,
    CONTROL_WEAPON_SWITCH, CONTROLS_ALL,
};
use crate::protocol::{DAMAGE_PROOF_ALL, DAMAGE_PROOF_ENVIRONMENT, DAMAGE_PROOF_PLAYERS};
use crate::sdk::{GhostMode, PlayerLifeState, PlayerView};
use crate::spawn::SpawnPoint;

use super::{opt, parse_point, req};

/// A `send_message` argument: a string, or a list of `{text=..., color=0xRRGGBB|nil}` runs.
pub(crate) fn parse_message(message: &Value) -> mlua::Result<Vec<(String, Option<u32>)>> {
    match message {
        Value::String(s) => Ok(vec![(s.to_str()?.to_string(), None)]),
        Value::Table(list) => list
            .sequence_values::<Table>()
            .map(|run| {
                let run = run?;
                Ok((run.get::<String>("text")?, run.get::<Option<u32>>("color")?))
            })
            .collect(),
        other => Err(mlua::Error::runtime(format!(
            "message must be a string or a list of segments, got {}",
            other.type_name()
        ))),
    }
}

/// Borrows parsed runs for `ServerApi::send_message_segments`.
pub(crate) fn message_runs(runs: &[(String, Option<u32>)]) -> Vec<(&str, Option<u32>)> {
    runs.iter().map(|(text, color)| (text.as_str(), *color)).collect()
}

/// A `Player:set_ghost` argument: `true` passes through everyone, `false` through nobody, a number is a group.
pub(crate) fn ghost_mode(value: Value, lua: &Lua) -> mlua::Result<GhostMode> {
    Ok(match value {
        Value::Boolean(true) => GhostMode::Everyone,
        Value::Boolean(false) => GhostMode::Off,
        group @ (Value::Integer(_) | Value::Number(_)) => GhostMode::Group(u32::from_lua(group, lua)?),
        other => {
            return Err(mlua::Error::runtime(format!(
                "ghost must be a boolean or a group number, got {}",
                other.type_name()
            )));
        }
    })
}

/// The value `Player:ghost` returns for a mode, as `ghost_mode` reads it.
pub(crate) fn ghost_value(ghost: GhostMode) -> Value {
    match ghost {
        GhostMode::Off => Value::Boolean(false),
        GhostMode::Everyone => Value::Boolean(true),
        GhostMode::Group(group) => Value::Integer(i64::from(group)),
    }
}

/// The damage protection classes a `DamageProofClass` name stands for; an unknown name raises a Lua error.
pub(crate) fn damage_proof_class(name: &str) -> mlua::Result<u8> {
    match name {
        "players" => Ok(DAMAGE_PROOF_PLAYERS),
        "environment" => Ok(DAMAGE_PROOF_ENVIRONMENT),
        "all" => Ok(DAMAGE_PROOF_ALL),
        _ => Err(mlua::Error::runtime(format!(
            "unknown damage protection class '{name}'"
        ))),
    }
}

/// The controls a `PlayerControl` name stands for; an unknown name raises a Lua error.
pub(crate) fn player_controls(name: &str) -> mlua::Result<u16> {
    match name {
        "fire" => Ok(CONTROL_FIRE),
        "aim" => Ok(CONTROL_AIM),
        "weapon_switch" => Ok(CONTROL_WEAPON_SWITCH),
        "enter_exit" => Ok(CONTROL_ENTER_EXIT),
        "sprint" => Ok(CONTROL_SPRINT),
        "jump" => Ok(CONTROL_JUMP),
        "crouch" => Ok(CONTROL_CROUCH),
        "vehicle_fire" => Ok(CONTROL_VEHICLE_FIRE),
        "all" => Ok(CONTROLS_ALL),
        _ => Err(mlua::Error::runtime(format!("unknown player control '{name}'"))),
    }
}

pub(crate) fn player_name(view: &PlayerView) -> String {
    String::from_utf8_lossy(&view.name).trim_end_matches('\0').to_string()
}

/// `Player:teleport` args: a point, and `ground` to stand the player on the ground under x, y; `z` is then optional and
/// only guesses the height (default 0).
pub(crate) fn parse_teleport(t: &Table) -> mlua::Result<(SpawnPoint, bool)> {
    let ground = super::opt_flag(t, "ground")?.unwrap_or(false);
    let z = if ground {
        opt::<f32>(t, "z", 0.0)?
    } else {
        req::<f32>(t, "z")?
    };
    Ok((
        SpawnPoint {
            pos: [req::<f32>(t, "x")?, req::<f32>(t, "y")?, z],
            heading: opt::<f32>(t, "heading", 0.0)?,
            interior: opt::<i32>(t, "interior", 0)?,
        },
        ground,
    ))
}

/// spawn_player options: `{skin, variant = 1, x?, y?, z?, heading?, interior?}`; omitted
/// coordinates fall back to the server spawn policy at call time.
pub(crate) struct SpawnArgs {
    pub skin: u32,
    pub variant: u16,
    pub point: Option<SpawnPoint>,
}

pub(crate) fn parse_spawn(t: &Table) -> mlua::Result<SpawnArgs> {
    // A partial position is a script bug, not "use the default": any of x/y/z/heading/interior requires the full x/y/z.
    let mut any_position = false;
    for key in ["x", "y", "z", "heading", "interior"] {
        any_position |= t.contains_key(key)?;
    }
    let point = if any_position { Some(parse_point(t)?) } else { None };
    Ok(SpawnArgs {
        skin: req::<u32>(t, "skin")?,
        variant: opt::<u16>(t, "variant", 1)?,
        point,
    })
}

/// The Lua name of a special action.
pub(crate) fn life_state_name(state: PlayerLifeState) -> &'static str {
    match state {
        PlayerLifeState::PreSpawn => "pre_spawn",
        PlayerLifeState::OnFoot => "on_foot",
        PlayerLifeState::Driver => "driver",
        PlayerLifeState::Passenger => "passenger",
        PlayerLifeState::Dead => "dead",
        PlayerLifeState::Spectating => "spectating",
    }
}
