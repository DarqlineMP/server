//! Arguments of the body: animations, special actions, stats, world bounds and sound positions.

use mlua::Table;

use crate::sdk::{AnimationParams, PlayerStat, PlayerView, SpecialAction, WorldBounds};

use super::{opt, req};

/// The point of a sound: all of `x, y, z` or none of them.
pub(crate) fn parse_sound_pos(x: Option<f32>, y: Option<f32>, z: Option<f32>) -> mlua::Result<Option<[f32; 3]>> {
    match (x, y, z) {
        (Some(x), Some(y), Some(z)) => Ok(Some([x, y, z])),
        (None, None, None) => Ok(None),
        _ => Err(mlua::Error::RuntimeError("a position takes all of x, y and z".into())),
    }
}

/// apply_animation options (mirrors the facade `AnimationParams` exactly; the
/// association speed is a separate `set_animation_speed` action, per facade).
pub(crate) fn parse_animation(t: &Table) -> mlua::Result<(String, String, AnimationParams)> {
    Ok((
        req::<String>(t, "lib")?,
        req::<String>(t, "name")?,
        AnimationParams {
            delta: opt::<f32>(t, "delta", 1.0)?,
            looped: opt::<bool>(t, "looped", true)?,
            lock_x: opt::<bool>(t, "lock_x", false)?,
            lock_y: opt::<bool>(t, "lock_y", false)?,
            freeze: opt::<bool>(t, "freeze", false)?,
            time_ms: opt::<u32>(t, "time_ms", 0)?,
            interruptable: opt::<bool>(t, "interruptable", true)?,
            retain_state: opt::<bool>(t, "retain_state", false)?,
        },
    ))
}

/// The Lua names of the special actions.
const SPECIAL_ACTIONS: [(&str, SpecialAction); 9] = [
    ("none", SpecialAction::None),
    ("jetpack", SpecialAction::Jetpack),
    ("hands_up", SpecialAction::HandsUp),
    ("phone", SpecialAction::Phone),
    ("dance1", SpecialAction::Dance1),
    ("dance2", SpecialAction::Dance2),
    ("dance3", SpecialAction::Dance3),
    ("dance4", SpecialAction::Dance4),
    ("carry", SpecialAction::Carry),
];

/// A special action name of `SPECIAL_ACTIONS`; anything else is a Lua error.
pub(crate) fn parse_special_action(name: &str) -> mlua::Result<SpecialAction> {
    SPECIAL_ACTIONS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, a)| *a)
        .ok_or_else(|| {
            mlua::Error::RuntimeError(format!(
                "unknown special action '{name}' (none/jetpack/hands_up/phone/dance1..dance4/carry)"
            ))
        })
}

const PLAYER_STATS: [(&str, PlayerStat); 2] = [
    ("stamina", PlayerStat::Stamina),
    ("lung_capacity", PlayerStat::LungCapacity),
];

pub(crate) fn parse_player_stat(name: &str) -> mlua::Result<PlayerStat> {
    PLAYER_STATS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, s)| *s)
        .ok_or_else(|| mlua::Error::RuntimeError(format!("unknown stat '{name}' (stamina/lung_capacity)")))
}

/// A stat's value in a player view.
pub(crate) fn player_stat(view: &PlayerView, stat: PlayerStat) -> u16 {
    match stat {
        PlayerStat::Stamina => view.stamina,
        PlayerStat::LungCapacity => view.lung_capacity,
    }
}

/// World bounds from Lua corners: `min_x, min_y, max_x, max_y`.
pub(crate) fn world_bounds(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> WorldBounds {
    ([min_x, min_y], [max_x, max_y])
}

pub(crate) fn special_action_name(action: SpecialAction) -> &'static str {
    SPECIAL_ACTIONS
        .iter()
        .find(|(_, a)| *a == action)
        .map_or("", |(n, _)| n)
}
