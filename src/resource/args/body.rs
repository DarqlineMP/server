//! Arguments of the body: animations, special actions, stats, world bounds and sounds.

use mlua::{AnyUserData, Lua, Table, Value};

use crate::protocol::DEFAULT_AUDIO_STREAM_DISTANCE;
use crate::resource::handles::sound_entity_arg;
use crate::resource::this_resource_name;
use crate::sdk::{
    AnimationParams, PlayerStat, PlayerView, SoundParams, SoundPlace, SpecialAction, StreamSource, WorldBounds,
};

use super::{opt, opt_player, parse_scope, req};

/// `play_sound(sound, x, y, z)`, `play_sound(sound, entity)` or `play_sound(sound)`: a point, a player, vehicle, object
/// or actor, or no place.
pub(crate) fn parse_sound_place(at: Value, y: Option<f32>, z: Option<f32>) -> mlua::Result<SoundPlace> {
    match at {
        Value::UserData(ud) if y.is_none() && z.is_none() => Ok(SoundPlace::Entity(sound_entity_arg(&ud)?)),
        Value::UserData(_) => Err(mlua::Error::RuntimeError("an entity takes no y or z".into())),
        Value::Nil => Ok(parse_sound_pos(None, y, z)?.map_or(SoundPlace::Interface, SoundPlace::Point)),
        Value::Integer(x) => {
            Ok(parse_sound_pos(Some(x as f32), y, z)?.map_or(SoundPlace::Interface, SoundPlace::Point))
        }
        Value::Number(x) => Ok(parse_sound_pos(Some(x as f32), y, z)?.map_or(SoundPlace::Interface, SoundPlace::Point)),
        _ => Err(mlua::Error::RuntimeError(
            "expected x, y and z or a player, vehicle, object or actor handle".into(),
        )),
    }
}

/// `play_audio_stream(source)`: a URL, which has a scheme, or the path of an audio file among the calling resource's
/// client files, which never has one.
pub(crate) fn parse_stream_source(lua: &Lua, source: String) -> mlua::Result<StreamSource> {
    if source.contains("://") {
        return Ok(StreamSource::Url(source));
    }
    Ok(StreamSource::File {
        resource: this_resource_name(lua)?,
        path: source,
    })
}

/// `{url | file, volume = 1, distance = 50, x, y, z, attach_to?, player?, virtual_world?, interior?}`; `file` is the
/// path of an audio file among the calling resource's client files; `x, y, z` is the offset (default 0) from
/// `attach_to`, a player, vehicle, object or actor; `player` is the only one who hears it.
pub(crate) fn parse_sound(lua: &Lua, t: &Table) -> mlua::Result<SoundParams> {
    let source = match (t.get::<Option<String>>("url")?, t.get::<Option<String>>("file")?) {
        (Some(url), None) => StreamSource::Url(url),
        (None, Some(path)) => StreamSource::File {
            resource: this_resource_name(lua)?,
            path,
        },
        _ => {
            return Err(mlua::Error::RuntimeError(
                "a sound takes one of 'url' and 'file'".into(),
            ));
        }
    };
    let attach = t
        .get::<Option<AnyUserData>>("attach_to")?
        .map(|ud| sound_entity_arg(&ud))
        .transpose()?;
    let pos = if attach.is_some() {
        [
            opt::<f32>(t, "x", 0.0)?,
            opt::<f32>(t, "y", 0.0)?,
            opt::<f32>(t, "z", 0.0)?,
        ]
    } else {
        [req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?]
    };
    Ok(SoundParams {
        source,
        volume: opt::<f32>(t, "volume", 1.0)?,
        distance: opt::<f32>(t, "distance", DEFAULT_AUDIO_STREAM_DISTANCE)?,
        pos,
        attach,
        scope: parse_scope(t)?,
        viewer: opt_player(t, "player")?,
    })
}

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
            looped: super::opt_flag(t, "looped")?.unwrap_or(true),
            lock_x: super::opt_flag(t, "lock_x")?.unwrap_or(false),
            lock_y: super::opt_flag(t, "lock_y")?.unwrap_or(false),
            freeze: super::opt_flag(t, "freeze")?.unwrap_or(false),
            time_ms: opt::<u32>(t, "time_ms", 0)?,
            interruptable: super::opt_flag(t, "interruptable")?.unwrap_or(true),
            retain_state: super::opt_flag(t, "retain_state")?.unwrap_or(false),
        },
    ))
}

/// The Lua names of the special actions.
const SPECIAL_ACTIONS: [(&str, SpecialAction); 15] = [
    ("none", SpecialAction::None),
    ("jetpack", SpecialAction::Jetpack),
    ("hands_up", SpecialAction::HandsUp),
    ("phone", SpecialAction::Phone),
    ("dance1", SpecialAction::Dance1),
    ("dance2", SpecialAction::Dance2),
    ("dance3", SpecialAction::Dance3),
    ("dance4", SpecialAction::Dance4),
    ("carry", SpecialAction::Carry),
    ("beer", SpecialAction::Beer),
    ("smoke", SpecialAction::Smoke),
    ("wine", SpecialAction::Wine),
    ("sprunk", SpecialAction::Sprunk),
    ("cuffed", SpecialAction::Cuffed),
    ("urinate", SpecialAction::Urinate),
];

/// A special action name of `SPECIAL_ACTIONS`; anything else is a Lua error.
pub(crate) fn parse_special_action(name: &str) -> mlua::Result<SpecialAction> {
    SPECIAL_ACTIONS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, a)| *a)
        .ok_or_else(|| {
            mlua::Error::RuntimeError(format!(
                "unknown special action '{name}' (none/jetpack/hands_up/phone/dance1..dance4/carry/beer/smoke/wine/sprunk/\
                 cuffed/urinate)"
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
