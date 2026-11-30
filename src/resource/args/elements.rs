//! Arguments of labels, blips, markers, gang zones, checkpoints and colshapes.

use mlua::{AnyUserData, Lua, Table};

use crate::protocol::{
    CHECKPOINT_AIR, CHECKPOINT_AIR_FINISH, CHECKPOINT_NORMAL, CHECKPOINT_RACE, CHECKPOINT_RACE_FINISH,
};
use crate::resource::handles::vehicle_arg;
use crate::sdk::{
    Attach, BlipParams, BuildingRemovalParams, CheckpointParams, ColshapeForm, DEFAULT_GANG_ZONE_ALPHA,
    DEFAULT_LABEL_DRAW_DISTANCE, GangZoneParams, LabelParams, MarkerParams, SeaLevelParams, WorldScope,
};

use super::{icon_by_name, opt, opt_player, parse_pos, parse_scope, req};

/// `{min_x, min_y, max_x, max_y, color = 0xFFFFFF, alpha = 128, visible = true, virtual_world?, interior?}`.
pub(crate) fn parse_gang_zone(t: &Table) -> mlua::Result<GangZoneParams> {
    Ok(GangZoneParams {
        min: [req::<f32>(t, "min_x")?, req::<f32>(t, "min_y")?],
        max: [req::<f32>(t, "max_x")?, req::<f32>(t, "max_y")?],
        color: opt::<u32>(t, "color", 0xFF_FFFF)?,
        alpha: opt::<u8>(t, "alpha", DEFAULT_GANG_ZONE_ALPHA)?,
        visible: opt::<bool>(t, "visible", true)?,
        scope: parse_scope(t)?,
    })
}

/// `{model?, x, y, z, radius, virtual_world?, interior?}`; no model removes every model in the sphere.
pub(crate) fn parse_building_removal(t: &Table) -> mlua::Result<BuildingRemovalParams> {
    Ok(BuildingRemovalParams {
        model: t.get::<Option<u16>>("model")?,
        pos: [req(t, "x")?, req(t, "y")?, req(t, "z")?],
        radius: req(t, "radius")?,
        scope: parse_scope(t)?,
    })
}

/// `{level, virtual_world?, interior?}`.
pub(crate) fn parse_sea_level(t: &Table) -> mlua::Result<SeaLevelParams> {
    Ok(SeaLevelParams {
        level: req(t, "level")?,
        scope: parse_scope(t)?,
    })
}

/// `{kind = "sphere", x, y, z, radius}`, `{kind = "cylinder", x, y, z, radius, height}` with `x, y, z` the center of its
/// base, or `{kind = "box", min_x, min_y, min_z, max_x, max_y, max_z}`; each also `virtual_world?, interior?`.
pub(crate) fn parse_colshape(t: &Table) -> mlua::Result<(ColshapeForm, WorldScope)> {
    Ok((parse_colshape_form(t)?, parse_scope(t)?))
}

/// The form of `parse_colshape`, without its world.
pub(crate) fn parse_colshape_form(t: &Table) -> mlua::Result<ColshapeForm> {
    let point = |x: &str, y: &str, z: &str| -> mlua::Result<[f32; 3]> { Ok([req(t, x)?, req(t, y)?, req(t, z)?]) };
    let form = match req::<String>(t, "kind")?.as_str() {
        "sphere" => ColshapeForm::Sphere {
            center: point("x", "y", "z")?,
            radius: req(t, "radius")?,
        },
        "cylinder" => ColshapeForm::Cylinder {
            base: point("x", "y", "z")?,
            radius: req(t, "radius")?,
            height: req(t, "height")?,
        },
        "box" => ColshapeForm::Box {
            min: point("min_x", "min_y", "min_z")?,
            max: point("max_x", "max_y", "max_z")?,
        },
        other => {
            return Err(mlua::Error::RuntimeError(format!(
                "unknown colshape kind '{other}' (sphere/cylinder/box)"
            )));
        }
    };
    Ok(form)
}

/// A form as `parse_colshape_form` reads it.
pub(crate) fn colshape_form_table(lua: &Lua, form: ColshapeForm) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let point = |t: &Table, keys: [&str; 3], v: [f32; 3]| -> mlua::Result<()> {
        for (key, v) in keys.into_iter().zip(v) {
            t.set(key, v)?;
        }
        Ok(())
    };
    match form {
        ColshapeForm::Sphere { center, radius } => {
            t.set("kind", "sphere")?;
            point(&t, ["x", "y", "z"], center)?;
            t.set("radius", radius)?;
        }
        ColshapeForm::Cylinder { base, radius, height } => {
            t.set("kind", "cylinder")?;
            point(&t, ["x", "y", "z"], base)?;
            t.set("radius", radius)?;
            t.set("height", height)?;
        }
        ColshapeForm::Box { min, max } => {
            t.set("kind", "box")?;
            point(&t, ["min_x", "min_y", "min_z"], min)?;
            point(&t, ["max_x", "max_y", "max_z"], max)?;
        }
    }
    Ok(t)
}

// `attach_player` or `attach_vehicle`, at most one.
fn parse_attach(t: &Table) -> mlua::Result<Attach> {
    let player = opt_player(t, "attach_player")?;
    let vehicle = t
        .get::<Option<AnyUserData>>("attach_vehicle")?
        .map(|ud| vehicle_arg(&ud))
        .transpose()?;
    match (player, vehicle) {
        (None, None) => Ok(Attach::None),
        (Some(p), None) => Ok(Attach::Player(p.0)),
        (None, Some(v)) => Ok(Attach::Vehicle(v.0)),
        (Some(_), Some(_)) => Err(mlua::Error::RuntimeError(
            "a primitive attaches to one entity: attach_player or attach_vehicle".into(),
        )),
    }
}

/// `{text, x, y, z, color = 0xFFFFFF, draw_distance = 20, attach_player?, attach_vehicle?, player?, virtual_world?,
/// interior?}`; `x, y, z` are the offset (default 0) when attached, `player` is the only viewer.
pub(crate) fn parse_label(t: &Table) -> mlua::Result<LabelParams> {
    let attach = parse_attach(t)?;
    Ok(LabelParams {
        text: req::<String>(t, "text")?,
        color: opt::<u32>(t, "color", 0xFF_FFFF)?,
        pos: parse_pos(t, attach)?,
        draw_distance: opt::<f32>(t, "draw_distance", DEFAULT_LABEL_DRAW_DISTANCE)?,
        attach,
        viewer: opt_player(t, "player")?,
        scope: parse_scope(t)?,
    })
}

/// `{x, y, z, color = 0xFFFFFF, icon = 0, size = 1, pulse = false, short_range = false, draw_distance?, attach_player?,
/// attach_vehicle?, player?, virtual_world?, interior?}`.
pub(crate) fn parse_blip(t: &Table) -> mlua::Result<BlipParams> {
    let attach = parse_attach(t)?;
    Ok(BlipParams {
        sprite: opt::<u8>(t, "icon", 0)?,
        color: opt::<u32>(t, "color", 0xFF_FFFF)?,
        pos: parse_pos(t, attach)?,
        attach,
        viewer: opt_player(t, "player")?,
        scope: parse_scope(t)?,
        size: opt::<f32>(t, "size", 1.0)?,
        pulse: opt::<bool>(t, "pulse", false)?,
        short_range: opt::<bool>(t, "short_range", false)?,
        draw_distance: t.get::<Option<f32>>("draw_distance")?,
    })
}

/// `{x, y, z | attach_player | attach_vehicle, icon = "pin", text = "", color?, player?, virtual_world?, interior?}`; `player`
/// shows it to that player alone.
pub(crate) fn parse_marker(t: &Table) -> mlua::Result<MarkerParams> {
    let attach = parse_attach(t)?;
    Ok(MarkerParams {
        icon: icon_by_name(&opt::<String>(t, "icon", "pin".into())?)?,
        color: t.get("color")?,
        text: opt::<String>(t, "text", String::new())?,
        pos: parse_pos(t, attach)?,
        attach,
        viewer: opt_player(t, "player")?,
        scope: parse_scope(t)?,
    })
}

/// `{player, x, y, z, kind = "normal"|"race"|"race_finish"|"air"|"air_finish", next_x?, next_y?, next_z?, radius = 3,
/// color = 0xFF0000, virtual_world?, interior?}`; without a next point the checkpoint points at itself.
pub(crate) fn parse_checkpoint(t: &Table) -> mlua::Result<CheckpointParams> {
    let kind = match opt::<String>(t, "kind", "normal".into())?.as_str() {
        "normal" => CHECKPOINT_NORMAL,
        "race" => CHECKPOINT_RACE,
        "race_finish" => CHECKPOINT_RACE_FINISH,
        "air" => CHECKPOINT_AIR,
        "air_finish" => CHECKPOINT_AIR_FINISH,
        other => {
            return Err(mlua::Error::RuntimeError(format!(
                "unknown checkpoint kind '{other}' (normal/race/race_finish/air/air_finish)"
            )));
        }
    };
    let player =
        opt_player(t, "player")?.ok_or_else(|| mlua::Error::RuntimeError("missing required field 'player'".into()))?;
    let pos = [req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?];
    Ok(CheckpointParams {
        player,
        kind,
        pos,
        next: [
            opt::<f32>(t, "next_x", pos[0])?,
            opt::<f32>(t, "next_y", pos[1])?,
            opt::<f32>(t, "next_z", pos[2])?,
        ],
        radius: opt::<f32>(t, "radius", 3.0)?,
        color: opt::<u32>(t, "color", 0xFF_0000)?,
        scope: parse_scope(t)?,
    })
}
