//! Lua argument parsers: read Lua tables and values into the SDK's parameter types, one file per domain of the
//! facade. Malformed arguments are Lua errors; value ranges stay with `ServerApi`.

mod body;
mod camera;
mod dialogs;
mod editing;
mod elements;
mod hud;
mod players;
mod server;
mod vehicles;
mod weapons;
mod world;

use mlua::{AnyUserData, BorrowedStr, Table, Value};

use crate::protocol::UI_ICONS;
use crate::resource::handles::player_arg;
use crate::sdk::{Attach, PlayerId, WorldScope};
use crate::spawn::SpawnPoint;

pub(crate) use body::{
    parse_animation, parse_player_stat, parse_sound, parse_sound_place, parse_sound_pos, parse_special_action,
    parse_stream_source, player_stat, special_action_name, world_bounds,
};
pub(crate) use camera::{parse_screen_camera, spectate_actions};
pub(crate) use dialogs::{
    DialogSpec, form_values_table, parse_dialog_spec, parse_menu, parse_offer, parse_redirect, parse_table,
};
pub(crate) use editing::{parse_edit, parse_studio_form, parse_studio_rows, parse_studio_state};
pub(crate) use elements::{
    colshape_form_table, parse_blip, parse_building_removal, parse_checkpoint, parse_colshape, parse_colshape_form,
    parse_gang_zone, parse_label, parse_marker, parse_sea_level, parse_traffic_lights, parse_world_ceilings,
    parse_world_game_speed, parse_world_gravity, parse_world_marker, parse_world_properties, traffic_lights_table,
    world_marker_kind_name,
};
pub(crate) use hud::{
    game_hud_component, hud_target, parse_announcement, parse_gauge, parse_kill_feed, parse_notification,
    parse_progress, parse_speedometer, parse_status_line, parse_ui_theme, ui_theme_table,
};
pub(crate) use players::{
    damage_proof_class, ghost_mode, ghost_value, life_state_name, message_runs, parse_message, parse_spawn,
    parse_teleport, player_controls, player_name,
};
pub(crate) use server::ip_arg;
pub(crate) use vehicles::{
    parse_variant, parse_vehicle, parse_vehicle_damage, parse_vehicle_door, parse_winch, vehicle_damage_table,
    winch_name,
};
pub(crate) use weapons::{parse_explosion, parse_extinguish, parse_fire, parse_projectile, parse_world_weapon};
pub(crate) use world::{
    bone_by_name, parse_actor, parse_effect, parse_effect_patch, parse_material_look, parse_near_scope, parse_object,
    parse_pickup,
};

/// Lossy view of a NUL-padded fixed-width string field (animation lib/name readback).
pub(crate) fn str_field(f: &[u8]) -> String {
    let end = f.iter().position(|&b| b == 0).unwrap_or(f.len());
    String::from_utf8_lossy(&f[..end]).into_owned()
}

/// The text of a Lua string value; `None` for any other value and for a string that is not UTF-8.
pub(crate) fn str_value(value: &Value) -> Option<BorrowedStr> {
    value.as_string().and_then(|s| s.to_str().ok())
}

// --- table-argument parsers (missing required fields raise Lua errors) ---

pub(crate) fn req<V: mlua::FromLua>(t: &Table, key: &str) -> mlua::Result<V> {
    t.get::<Option<V>>(key)?
        .ok_or_else(|| mlua::Error::RuntimeError(format!("missing required field '{key}'")))
}

pub(crate) fn opt<V: mlua::FromLua>(t: &Table, key: &str, default: V) -> mlua::Result<V> {
    Ok(t.get::<Option<V>>(key)?.unwrap_or(default))
}

/// A boolean argument: nil is false, and any other type raises. `bool` of mlua takes everything but nil and false for true,
/// `0` and `"false"` too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Flag(pub(crate) bool);

impl mlua::FromLua for Flag {
    fn from_lua(value: mlua::Value, _: &mlua::Lua) -> mlua::Result<Self> {
        match value {
            mlua::Value::Nil => Ok(Flag(false)),
            mlua::Value::Boolean(on) => Ok(Flag(on)),
            other => Err(mlua::Error::RuntimeError(format!(
                "expected a boolean, got {}",
                other.type_name()
            ))),
        }
    }
}

/// A boolean field, None when it is absent.
pub(crate) fn opt_flag(t: &Table, key: &str) -> mlua::Result<Option<bool>> {
    let value = t.get::<Option<Flag>>(key);
    let value = value.map_err(|_| mlua::Error::RuntimeError(format!("field '{key}' must be a boolean")))?;
    Ok(value.map(|Flag(on)| on))
}

/// `{x, y, z, heading = 0, interior = 0}` (heading in degrees) -> SpawnPoint. Used by set_spawn_point, set_respawn,
/// teleport and the spawn_player override.
pub(crate) fn parse_point(t: &Table) -> mlua::Result<SpawnPoint> {
    Ok(SpawnPoint {
        pos: [req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?],
        heading: opt::<f32>(t, "heading", 0.0)?,
        interior: opt::<i32>(t, "interior", 0)?,
    })
}

pub(crate) fn parse_scope(t: &Table) -> mlua::Result<WorldScope> {
    Ok(WorldScope {
        virtual_world: opt::<u32>(t, "virtual_world", 0)?,
        interior: opt::<i32>(t, "interior", 0)?,
        instance: 0,
    })
}

// The position, required unless the primitive is attached (where it is the offset).
pub(crate) fn parse_pos(t: &Table, attach: Attach) -> mlua::Result<[f32; 3]> {
    if attach == Attach::None {
        return Ok([req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?]);
    }
    Ok([
        opt::<f32>(t, "x", 0.0)?,
        opt::<f32>(t, "y", 0.0)?,
        opt::<f32>(t, "z", 0.0)?,
    ])
}

// A built-in icon by its name.
pub(crate) fn icon_by_name(name: &str) -> mlua::Result<u8> {
    UI_ICONS
        .iter()
        .position(|&icon| icon == name)
        .map(|at| at as u8) // < UI_ICONS.len()
        .ok_or_else(|| mlua::Error::runtime(format!("unknown icon {name:?}")))
}

fn opt_player(t: &Table, key: &str) -> mlua::Result<Option<PlayerId>> {
    t.get::<Option<AnyUserData>>(key)?.map(|ud| player_arg(&ud)).transpose()
}
