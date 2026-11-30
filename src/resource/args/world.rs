//! Arguments of pickups, objects, actors and effects.

use std::time::Duration;

use mlua::{AnyUserData, Table};

use crate::resource::handles::{object_parent_arg, player_arg, vehicle_arg};
use crate::sdk::{
    ActorParams, Attach, DEFAULT_OBJECT_STREAM_DISTANCE, EffectKind, EffectParams, MaterialLook, ObjectParams,
    ObjectParentId, PedBone, PickupBehavior, PickupSpec, WorldScope,
};

use super::{opt, opt_player, parse_scope, req};

/// A body bone by its resource name. An unknown one is a refusal (`nil, err`), not a Lua error.
pub(crate) fn bone_by_name(name: &str) -> Result<PedBone, String> {
    PedBone::from_name(name).ok_or_else(|| {
        let names: Vec<&str> = PedBone::ALL.iter().map(|b| b.name()).collect();
        format!("unknown bone '{name}' ({})", names.join("/"))
    })
}

/// `{model, x, y, z, scale = 1.0, highlight = true, behavior = "collectible"|"static", respawn_ms?, virtual_world?,
/// interior?}`; a scope field makes it a scoped pickup.
pub(crate) fn parse_pickup(t: &Table) -> mlua::Result<(PickupSpec, Option<WorldScope>)> {
    let behavior = match opt::<String>(t, "behavior", "collectible".into())?.as_str() {
        "collectible" => PickupBehavior::Collectible,
        "static" => PickupBehavior::Static,
        other => {
            return Err(mlua::Error::RuntimeError(format!(
                "unknown pickup behavior '{other}' (collectible/static)"
            )));
        }
    };
    let spec = PickupSpec {
        model: req::<u32>(t, "model")?,
        pos: [req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?],
        scale: opt::<f32>(t, "scale", 1.0)?,
        highlight: opt::<bool>(t, "highlight", true)?,
        behavior,
        respawn: t.get::<Option<u64>>("respawn_ms")?.map(Duration::from_millis),
    };
    let scoped = t.contains_key("virtual_world")? || t.contains_key("interior")?;
    let scope = if scoped {
        Some(WorldScope {
            virtual_world: opt::<u32>(t, "virtual_world", 0)?,
            interior: opt::<i32>(t, "interior", 0)?,
        })
    } else {
        None
    };
    Ok((spec, scope))
}

/// `{color?, model?, model_slot = 0}`: a color 0xRRGGBB, the material of slot `model_slot` of object model `model`, or
/// both. `model_slot` without `model` is a Lua error.
pub(crate) fn parse_material_look(t: &Table) -> mlua::Result<MaterialLook> {
    let model = t.get::<Option<u16>>("model")?;
    let model_slot = t.get::<Option<u8>>("model_slot")?;
    if model.is_none() && model_slot.is_some() {
        return Err(mlua::Error::RuntimeError("model_slot needs model".into()));
    }
    Ok(MaterialLook {
        color: t.get::<Option<u32>>("color")?,
        source: model.map(|m| (m, model_slot.unwrap_or(0))),
    })
}

/// `{model, variant = 1, x, y, z, heading = 0, on_ground = false, virtual_world?, interior?}`; `heading` is in degrees.
pub(crate) fn parse_actor(t: &Table) -> mlua::Result<ActorParams> {
    Ok(ActorParams {
        model: req::<u32>(t, "model")?,
        variant: opt::<u16>(t, "variant", 1)?,
        pos: [req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?],
        heading: opt::<f32>(t, "heading", 0.0)?,
        scope: parse_scope(t)?,
        on_ground: opt::<bool>(t, "on_ground", false)?,
    })
}

/// `{effect, x, y, z, attach_to?, duration_ms?, virtual_world?, interior?}`; `x, y, z` is the offset (default 0) from
/// `attach_to`, a player or vehicle. An unknown effect name is the inner `Err`, a refusal.
pub(crate) fn parse_effect(t: &Table) -> mlua::Result<Result<EffectParams, String>> {
    let name = req::<String>(t, "effect")?;
    let Some(kind) = EffectKind::from_name(&name) else {
        let names: Vec<&str> = EffectKind::ALL.iter().map(|k| k.name()).collect();
        return Ok(Err(format!("unknown effect '{name}' ({})", names.join("/"))));
    };
    let attach = match t.get::<Option<AnyUserData>>("attach_to")? {
        None => Attach::None,
        Some(ud) => match (player_arg(&ud), vehicle_arg(&ud)) {
            (Ok(p), _) => Attach::Player(p.0),
            (_, Ok(v)) => Attach::Vehicle(v.0),
            _ => {
                return Err(mlua::Error::RuntimeError(
                    "attach_to: expected a player or vehicle handle".into(),
                ));
            }
        },
    };
    Ok(Ok(EffectParams {
        kind,
        pos: super::parse_pos(t, attach)?,
        attach,
        duration_ms: t.get::<Option<u32>>("duration_ms")?,
        scope: parse_scope(t)?,
    }))
}

/// `{model, x, y, z, rx = 0, ry = 0, rz = 0, scale = 1, stream_distance = 300, attach_to?, bone?, player?, virtual_world?,
/// interior?}`;
/// `x, y, z` and the rotation are relative (position default 0) to `attach_to`, a player, vehicle or object, or to the
/// `bone` of an `attach_to` player; `player` is the only viewer. A bone that cannot be is the inner `Err`, a refusal.
pub(crate) fn parse_object(t: &Table) -> mlua::Result<Result<ObjectParams, String>> {
    let parent = t
        .get::<Option<AnyUserData>>("attach_to")?
        .map(|ud| object_parent_arg(&ud))
        .transpose()?;
    let parent = match (parent, t.get::<Option<String>>("bone")?) {
        (parent, None) => parent,
        (Some(ObjectParentId::Player(player)), Some(name)) => match bone_by_name(&name) {
            Ok(bone) => Some(ObjectParentId::PlayerBone(player, bone)),
            Err(msg) => return Ok(Err(msg)),
        },
        (_, Some(_)) => return Ok(Err("a bone needs attach_to a player".into())),
    };
    let pos = if parent.is_some() {
        [
            opt::<f32>(t, "x", 0.0)?,
            opt::<f32>(t, "y", 0.0)?,
            opt::<f32>(t, "z", 0.0)?,
        ]
    } else {
        [req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?]
    };
    Ok(Ok(ObjectParams {
        model: req::<u16>(t, "model")?,
        pos,
        rot: [
            opt::<f32>(t, "rx", 0.0)?,
            opt::<f32>(t, "ry", 0.0)?,
            opt::<f32>(t, "rz", 0.0)?,
        ],
        stream_distance: opt::<f32>(t, "stream_distance", DEFAULT_OBJECT_STREAM_DISTANCE)?,
        parent,
        viewer: opt_player(t, "player")?,
        scope: parse_scope(t)?,
        scale: opt::<f32>(t, "scale", 1.0)?,
    }))
}
