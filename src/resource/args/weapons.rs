//! Arguments of explosions, fire, projectiles and world weapons.

use mlua::{AnyUserData, Table};

use crate::resource::handles::{player_arg, vehicle_arg};
use crate::sdk::{
    DEFAULT_EXTINGUISH_RADIUS, DEFAULT_FIRE_SIZE, EffectScope, PlayerId, ProjectileSpec, WorldWeaponParams,
};

use super::{opt, parse_scope, req};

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

/// The options of an edit session: `grid`, `angle`, `pick` and `selected`, an object, vehicle, pickup, gang zone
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

/// A projectile request: what it is, its scope fields given and creator.
pub(crate) struct ProjectileArgs {
    pub spec: ProjectileSpec,
    pub scope: EffectScope,
    pub creator: Option<PlayerId>,
}

/// `{type, x, y, z, dx?, dy?, dz?, speed?, target?, creator?, virtual_world?, interior?}` -> ProjectileArgs; a direction
/// is all three of `dx, dy, dz` or none, `target` a vehicle.
pub(crate) fn parse_projectile(t: &Table) -> mlua::Result<ProjectileArgs> {
    let direction = match (
        t.get::<Option<f32>>("dx")?,
        t.get::<Option<f32>>("dy")?,
        t.get::<Option<f32>>("dz")?,
    ) {
        (Some(x), Some(y), Some(z)) => Some([x, y, z]),
        (None, None, None) => None,
        _ => {
            return Err(mlua::Error::RuntimeError(
                "a direction is all three of 'dx', 'dy' and 'dz'".into(),
            ));
        }
    };
    let target = match t.get::<Option<AnyUserData>>("target")? {
        Some(ud) => Some(vehicle_arg(&ud)?),
        None => None,
    };
    Ok(ProjectileArgs {
        spec: ProjectileSpec {
            weapon: req::<u32>(t, "type")?,
            pos: parse_effect_pos(t)?,
            direction,
            speed: t.get::<Option<f32>>("speed")?,
            target,
        },
        scope: parse_effect_scope(t)?,
        creator: parse_effect_creator(t)?,
    })
}

/// `{weapon, x, y, z, rx = 0, ry = 0, rz = 0, virtual_world = 0, interior = 0}` -> WorldWeaponParams.
pub(crate) fn parse_world_weapon(t: &Table) -> mlua::Result<WorldWeaponParams> {
    Ok(WorldWeaponParams {
        weapon: req::<u32>(t, "weapon")?,
        pos: parse_effect_pos(t)?,
        rot: [
            opt::<f32>(t, "rx", 0.0)?,
            opt::<f32>(t, "ry", 0.0)?,
            opt::<f32>(t, "rz", 0.0)?,
        ],
        scope: parse_scope(t)?,
    })
}

fn parse_effect_creator(t: &Table) -> mlua::Result<Option<PlayerId>> {
    match t.get::<Option<AnyUserData>>("creator")? {
        Some(ud) => Ok(Some(player_arg(&ud)?)),
        None => Ok(None),
    }
}
