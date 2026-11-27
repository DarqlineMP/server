//! Arguments of explosions and fire.

use mlua::{AnyUserData, Table};

use crate::resource::handles::player_arg;
use crate::sdk::{DEFAULT_EXTINGUISH_RADIUS, DEFAULT_FIRE_SIZE, EffectScope, PlayerId};

use super::{opt, req};

/// `{x, y, z, radius = DEFAULT_EXTINGUISH_RADIUS, virtual_world?, interior?}` -> (pos, radius, scope).
pub(crate) fn parse_extinguish(t: &Table) -> mlua::Result<([f32; 3], f32, EffectScope)> {
    Ok((
        parse_effect_pos(t)?,
        opt::<f32>(t, "radius", DEFAULT_EXTINGUISH_RADIUS)?,
        parse_effect_scope(t)?,
    ))
}

pub(crate) fn parse_effect_pos(t: &Table) -> mlua::Result<[f32; 3]> {
    Ok([req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?])
}

pub(crate) fn parse_effect_scope(t: &Table) -> mlua::Result<EffectScope> {
    Ok(EffectScope {
        virtual_world: t.get::<Option<u32>>("virtual_world")?,
        interior: t.get::<Option<i32>>("interior")?,
    })
}

/// The options of an edit session: `grid`, `angle`, `pick_parent` and `selected`, an object, vehicle, pickup, gang zone
/// or colshape, or `false` for none.
/// An explosion request: position, game type, scope fields given and creator.
pub(crate) struct ExplosionArgs {
    pub pos: [f32; 3],
    pub kind: u8,
    pub scope: EffectScope,
    pub creator: Option<PlayerId>,
}

/// A fire request: position, size, scope fields given and creator.
pub(crate) struct FireArgs {
    pub pos: [f32; 3],
    pub size: f32,
    pub scope: EffectScope,
    pub creator: Option<PlayerId>,
}

/// `{x, y, z, type, creator?, virtual_world?, interior?}` -> ExplosionArgs.
pub(crate) fn parse_explosion(t: &Table) -> mlua::Result<ExplosionArgs> {
    Ok(ExplosionArgs {
        pos: parse_effect_pos(t)?,
        kind: req::<u8>(t, "type")?,
        scope: parse_effect_scope(t)?,
        creator: parse_effect_creator(t)?,
    })
}

/// `{x, y, z, size = DEFAULT_FIRE_SIZE, creator?, virtual_world?, interior?}` -> FireArgs.
pub(crate) fn parse_fire(t: &Table) -> mlua::Result<FireArgs> {
    Ok(FireArgs {
        pos: parse_effect_pos(t)?,
        size: opt::<f32>(t, "size", DEFAULT_FIRE_SIZE)?,
        scope: parse_effect_scope(t)?,
        creator: parse_effect_creator(t)?,
    })
}

fn parse_effect_creator(t: &Table) -> mlua::Result<Option<PlayerId>> {
    match t.get::<Option<AnyUserData>>("creator")? {
        Some(ud) => Ok(Some(player_arg(&ud)?)),
        None => Ok(None),
    }
}
