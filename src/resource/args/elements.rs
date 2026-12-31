//! Arguments of labels, blips, objective markers, world markers, gang zones, checkpoints and colshapes.

use mlua::{AnyUserData, Lua, Table, Value};

use crate::protocol::{
    CHECKPOINT_AIR, CHECKPOINT_AIR_FINISH, CHECKPOINT_NORMAL, CHECKPOINT_RACE, CHECKPOINT_RACE_FINISH, Ceilings,
    WORLD_MARKER_ARROW, WORLD_MARKER_CORONA, WORLD_MARKER_CYLINDER, WORLD_MARKER_RING, WORLD_PROPERTY_CARS_ON_WATER,
    WORLD_PROPERTY_FLYING_CARS, WORLD_PROPERTY_HIGH_BUNNY_HOP, WORLD_PROPERTY_HIGH_JUMP,
};
use crate::resource::handles::vehicle_arg;
use crate::sdk::{
    Attach, BlipParams, BuildingRemovalParams, CheckpointParams, ColshapeForm, DEFAULT_GANG_ZONE_ALPHA,
    DEFAULT_LABEL_DRAW_DISTANCE, GangZoneParams, LabelParams, MAX_POLYGON_POINTS, MarkerParams, PedestrianLight,
    SeaLevelParams, TrafficLight, TrafficLightsSetting, TrafficLightsView, WorldCeilingsParams, WorldGameSpeedParams,
    WorldGravityParams, WorldMarkerParams, WorldPropertiesParams, WorldScope,
};

use super::{icon_by_name, opt, opt_player, parse_pos, parse_scope, req};

/// `{min_x, min_y, max_x, max_y, color = 0xFFFFFF, alpha = 128, visible = true, virtual_world?, interior?}`.
pub(crate) fn parse_gang_zone(t: &Table) -> mlua::Result<GangZoneParams> {
    Ok(GangZoneParams {
        min: [req::<f32>(t, "min_x")?, req::<f32>(t, "min_y")?],
        max: [req::<f32>(t, "max_x")?, req::<f32>(t, "max_y")?],
        color: opt::<u32>(t, "color", 0xFF_FFFF)?,
        alpha: opt::<u8>(t, "alpha", DEFAULT_GANG_ZONE_ALPHA)?,
        visible: super::opt_flag(t, "visible")?.unwrap_or(true),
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

/// `{gravity, virtual_world?, interior?}`.
pub(crate) fn parse_world_gravity(t: &Table) -> mlua::Result<WorldGravityParams> {
    Ok(WorldGravityParams {
        gravity: req(t, "gravity")?,
        scope: parse_scope(t)?,
    })
}

/// `{cars_on_water = false, flying_cars = false, high_bunny_hop = false, high_jump = false, virtual_world?, interior?}`.
pub(crate) fn parse_world_properties(t: &Table) -> mlua::Result<WorldPropertiesParams> {
    let mut properties = 0;
    for (name, bit) in [
        ("cars_on_water", WORLD_PROPERTY_CARS_ON_WATER),
        ("flying_cars", WORLD_PROPERTY_FLYING_CARS),
        ("high_bunny_hop", WORLD_PROPERTY_HIGH_BUNNY_HOP),
        ("high_jump", WORLD_PROPERTY_HIGH_JUMP),
    ] {
        if super::opt_flag(t, name)?.unwrap_or(false) {
            properties |= bit;
        }
    }
    Ok(WorldPropertiesParams {
        properties,
        scope: parse_scope(t)?,
    })
}

/// `{jetpack?, aircraft?, virtual_world?, interior?}`.
pub(crate) fn parse_world_ceilings(t: &Table) -> mlua::Result<WorldCeilingsParams> {
    Ok(WorldCeilingsParams {
        ceilings: Ceilings {
            jetpack: opt(t, "jetpack", None)?,
            aircraft: opt(t, "aircraft", None)?,
        },
        scope: parse_scope(t)?,
    })
}

/// `{speed, virtual_world?, interior?}`.
pub(crate) fn parse_world_game_speed(t: &Table) -> mlua::Result<WorldGameSpeedParams> {
    Ok(WorldGameSpeedParams {
        speed: req(t, "speed")?,
        scope: parse_scope(t)?,
    })
}

const TRAFFIC_LIGHTS: [(&str, TrafficLight); 5] = [
    ("green", TrafficLight::Green),
    ("yellow", TrafficLight::Yellow),
    ("red", TrafficLight::Red),
    ("off", TrafficLight::Off),
    ("blinking_yellow", TrafficLight::BlinkingYellow),
];

/// `{cycle}` or `{north_south, east_west}`, each also `virtual_world?, interior?`.
pub(crate) fn parse_traffic_lights(t: &Table) -> mlua::Result<(TrafficLightsSetting, WorldScope)> {
    let light = |key: &str| -> mlua::Result<Option<TrafficLight>> {
        opt::<Option<String>>(t, key, None)?
            .map(|name| {
                TRAFFIC_LIGHTS
                    .into_iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, l)| l)
                    .ok_or_else(|| {
                        mlua::Error::RuntimeError(format!(
                            "field '{key}': '{name}' is not one of green, yellow, red, off, blinking_yellow"
                        ))
                    })
            })
            .transpose()
    };
    let setting = match (super::opt_flag(t, "cycle")?, light("north_south")?, light("east_west")?) {
        (Some(true), None, None) => TrafficLightsSetting::Cycle,
        (Some(false), None, None) => TrafficLightsSetting::Stopped,
        (None, Some(north_south), Some(east_west)) => TrafficLightsSetting::Fixed { north_south, east_west },
        _ => {
            return Err(mlua::Error::RuntimeError(
                "traffic lights take either 'cycle' or both 'north_south' and 'east_west'".into(),
            ));
        }
    };
    Ok((setting, parse_scope(t)?))
}

pub(crate) fn traffic_lights_table(lua: &Lua, view: &TrafficLightsView) -> mlua::Result<Table> {
    let name = |light| TRAFFIC_LIGHTS.into_iter().find(|(_, l)| *l == light).map(|(n, _)| n);
    let t = lua.create_table()?;
    t.set("north_south", name(view.north_south))?;
    t.set("east_west", name(view.east_west))?;
    t.set(
        "pedestrians",
        match view.pedestrians {
            PedestrianLight::Walk => "walk",
            PedestrianLight::Stop => "stop",
            PedestrianLight::Off => "off",
        },
    )?;
    t.set("cycle", view.cycle)?;
    Ok(t)
}

/// `{kind = "sphere", x, y, z, radius}`, `{kind = "cylinder", x, y, z, radius, height}` with `x, y, z` the center of its
/// base, `{kind = "box", min_x, min_y, min_z, max_x, max_y, max_z}` or `{kind = "polygon", points = {{x, y}, ...}, min_z,
/// max_z}` with named `x` and `y`; each also `virtual_world?, interior?`.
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
        "polygon" => ColshapeForm::Polygon {
            points: parse_polygon_points(&req(t, "points")?)?,
            min_z: req(t, "min_z")?,
            max_z: req(t, "max_z")?,
        },
        other => {
            return Err(mlua::Error::RuntimeError(format!(
                "unknown colshape kind '{other}' (sphere/cylinder/box/polygon)"
            )));
        }
    };
    Ok(form)
}

// Stops one past the limit: `ColshapeForm::is_valid` refuses that many without the rest being read. A hole or another
// key fails: reading up to the first nil would quietly drop the points after it.
fn parse_polygon_points(points: &Table) -> mlua::Result<Vec<[f32; 2]>> {
    let mut out = Vec::new();
    for point in points.sequence_values::<Table>().take(MAX_POLYGON_POINTS + 1) {
        let point = point?;
        out.push([req(&point, "x")?, req(&point, "y")?]);
    }
    if out.len() <= MAX_POLYGON_POINTS && points.pairs::<Value, Value>().take(out.len() + 1).count() > out.len() {
        return Err(mlua::Error::RuntimeError(
            "colshape points must be a list without holes or other keys".into(),
        ));
    }
    Ok(out)
}

/// A form as `parse_colshape_form` reads it.
pub(crate) fn colshape_form_table(lua: &Lua, form: &ColshapeForm) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let point = |t: &Table, keys: [&str; 3], v: [f32; 3]| -> mlua::Result<()> {
        for (key, v) in keys.into_iter().zip(v) {
            t.set(key, v)?;
        }
        Ok(())
    };
    match *form {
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
        ColshapeForm::Polygon {
            ref points,
            min_z,
            max_z,
        } => {
            t.set("kind", "polygon")?;
            let list = lua.create_table_with_capacity(points.len(), 0)?;
            for p in points {
                let entry = lua.create_table_with_capacity(0, 2)?;
                entry.set("x", p[0])?;
                entry.set("y", p[1])?;
                list.raw_push(entry)?;
            }
            t.set("points", list)?;
            t.set("min_z", min_z)?;
            t.set("max_z", max_z)?;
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
        pulse: super::opt_flag(t, "pulse")?.unwrap_or(false),
        short_range: super::opt_flag(t, "short_range")?.unwrap_or(false),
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

/// The game's own mission marker: a cylinder this see-through.
const DEFAULT_CYLINDER_ALPHA: u8 = 85;

/// A world marker kind by its Lua name.
pub(crate) fn world_marker_kind(name: &str) -> mlua::Result<u8> {
    match name {
        "cylinder" => Ok(WORLD_MARKER_CYLINDER),
        "arrow" => Ok(WORLD_MARKER_ARROW),
        "ring" => Ok(WORLD_MARKER_RING),
        "corona" => Ok(WORLD_MARKER_CORONA),
        other => Err(mlua::Error::RuntimeError(format!(
            "unknown world marker kind '{other}' (cylinder/arrow/ring/corona)"
        ))),
    }
}

/// The Lua name of a world marker kind.
pub(crate) fn world_marker_kind_name(kind: u8) -> &'static str {
    match kind {
        WORLD_MARKER_ARROW => "arrow",
        WORLD_MARKER_RING => "ring",
        WORLD_MARKER_CORONA => "corona",
        _ => "cylinder",
    }
}

/// `{x, y, z, kind = "cylinder"|"arrow"|"ring"|"corona", size = 1, color = 0xFFC000, alpha?, target_x?, target_y?,
/// target_z?, player?, virtual_world?, interior?}`; a cylinder's alpha defaults to 85, the rest to 255; a ring faces its
/// target, east without one.
pub(crate) fn parse_world_marker(t: &Table) -> mlua::Result<WorldMarkerParams> {
    let kind = world_marker_kind(&opt::<String>(t, "kind", "cylinder".into())?)?;
    let pos = [req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?];
    let default_alpha = if kind == WORLD_MARKER_CYLINDER {
        DEFAULT_CYLINDER_ALPHA
    } else {
        u8::MAX
    };
    Ok(WorldMarkerParams {
        kind,
        pos,
        size: opt::<f32>(t, "size", 1.0)?,
        color: opt::<u32>(t, "color", 0xFF_C000)?,
        alpha: opt::<u8>(t, "alpha", default_alpha)?,
        target: [
            opt::<f32>(t, "target_x", pos[0])?,
            opt::<f32>(t, "target_y", pos[1])?,
            opt::<f32>(t, "target_z", pos[2])?,
        ],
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
