//! `dlmp` bindings: weapons, drive-by, damage rules, explosions and fire.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    _id: ResourceId,
    _registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.weapon_info(weapon) -> { name, slot? } | nil  (weapons, the fist, projectiles and causes of damage)
    dlmp.set(
        "weapon_info",
        lua.create_function(|lua, weapon: i64| {
            let Some(info) = u32::try_from(weapon).ok().and_then(crate::sdk::weapon_info) else {
                return Ok(None);
            };
            let t = lua.create_table()?;
            t.set("name", info.name)?;
            t.set("slot", info.slot)?;
            Ok(Some(t))
        })?,
    )?;

    // dlmp.find_weapon(text?) -> weapon | nil, err  (a command argument: a weapon type or a name)
    dlmp.set(
        "find_weapon",
        lua.create_function(|lua, text: Value| {
            find_by_name(lua, text, crate::sdk::FindTarget::Weapon, |text| {
                Ok(crate::sdk::find_weapon(text))
            })
        })?,
    )?;

    // dlmp.set_driveby_interval(weapon, ms|nil) -> true | nil, err / dlmp.driveby_interval(weapon) -> ms | nil
    // (server-wide; nil restores the on-foot default)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_driveby_interval",
        lua.create_function(move |lua, (weapon, ms): (u32, Option<u32>)| {
            actions::act(lua, &ctx, |api| api.set_driveby_interval(weapon, ms))
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "driveby_interval",
        lua.create_function(move |_, weapon: u32| dispatch::read(&ctx, |api| api.driveby_interval(weapon)))?,
    )?;

    // dlmp.set_weapon_property(weapon, skill, property, value|nil) -> true | nil, err / dlmp.weapon_property(weapon, skill,
    // property) -> number | boolean | nil, err  (server-wide; skill "poor" | "std" | "pro", nil = "std"; a flag takes a
    // boolean, any other property a number; value nil = the game's own)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_weapon_property",
        lua.create_function(
            move |lua, (weapon, skill, property, value): (u32, Option<String>, String, Value)| {
                let Some(skill) = weapon_skill_arg(skill.as_deref()) else {
                    return actions::fail(lua, "skill must be \"poor\", \"std\" or \"pro\"");
                };
                let Some(index) = crate::sdk::weapon_property_index(&property) else {
                    return actions::fail(lua, &format!("unknown weapon property {property:?}"));
                };
                let flag = index >= WEAPON_PROPERTY_FIRST_FLAG;
                let value = match value {
                    Value::Nil => None,
                    Value::Boolean(on) if flag => Some(if on { 1.0 } else { 0.0 }),
                    Value::Integer(n) if !flag => Some(n as f32),
                    Value::Number(n) if !flag => Some(n as f32),
                    _ => {
                        let expected = if flag { "a boolean" } else { "a number" };
                        return Err(mlua::Error::runtime(format!(
                            "weapon property {property:?} takes {expected} or nil"
                        )));
                    }
                };
                actions::act(lua, &ctx, |api| api.set_weapon_property(weapon, skill, index, value))
            },
        )?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "weapon_property",
        lua.create_function(move |lua, (weapon, skill, property): (u32, Option<String>, String)| {
            let Some(skill) = weapon_skill_arg(skill.as_deref()) else {
                return actions::fail(lua, "skill must be \"poor\", \"std\" or \"pro\"");
            };
            let Some(index) = crate::sdk::weapon_property_index(&property) else {
                return actions::fail(lua, &format!("unknown weapon property {property:?}"));
            };
            match dispatch::read(&ctx, |api| api.weapon_property(weapon, skill, index))? {
                Ok(v) if index >= WEAPON_PROPERTY_FIRST_FLAG => Ok((Value::Boolean(v != 0.0), Value::Nil)),
                Ok(v) => Ok((Value::Number(f64::from(v)), Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        })?,
    )?;

    // dlmp.set_damage_multiplier(weapon, multiplier|nil) -> true | nil, err / dlmp.damage_multiplier(weapon) -> number |
    // nil  (server-wide; nil restores the game's own damage)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_damage_multiplier",
        lua.create_function(move |lua, (weapon, multiplier): (u32, Option<f32>)| {
            actions::act(lua, &ctx, |api| api.set_damage_multiplier(weapon, multiplier))
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "damage_multiplier",
        lua.create_function(move |_, weapon: u32| dispatch::read(&ctx, |api| api.damage_multiplier(weapon)))?,
    )?;

    // dlmp.set_glitch_allowed(glitch, allowed) -> true | nil, err / dlmp.is_glitch_allowed(glitch) -> bool | nil, err
    // (server-wide; glitch "fast_fire" | "quick_reload")
    let ctx = dispatch.clone();
    dlmp.set(
        "set_glitch_allowed",
        lua.create_function(move |lua, (glitch, args::Flag(allowed)): (String, args::Flag)| {
            actions::act(lua, &ctx, |api| api.set_glitch_allowed(&glitch, allowed))
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "is_glitch_allowed",
        lua.create_function(move |lua, glitch: String| {
            match dispatch::read(&ctx, |api| api.glitch_allowed(&glitch))? {
                Ok(allowed) => Ok((Value::Boolean(allowed), Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        })?,
    )?;

    // dlmp.set_weapon_allowed(weapon, allowed) -> true | nil, err / dlmp.is_weapon_allowed(weapon) -> bool  (server-wide;
    // disallowing takes the weapon from everyone)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_weapon_allowed",
        lua.create_function(move |lua, (weapon, args::Flag(allowed)): (u32, args::Flag)| {
            actions::act(lua, &ctx, |api| api.set_weapon_allowed(weapon, allowed))
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "is_weapon_allowed",
        lua.create_function(move |_, weapon: u32| dispatch::read(&ctx, |api| api.weapon_allowed(weapon)))?,
    )?;

    // dlmp.create_explosion({x, y, z, type, creator?, virtual_world?, interior?}) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "create_explosion",
        lua.create_function(move |lua, t: Table| {
            let args = args::parse_explosion(&t)?;
            actions::act(lua, &ctx, |api| {
                api.create_explosion(args.pos, args.kind, args.scope, args.creator)
            })
        })?,
    )?;

    // dlmp.create_projectile({type, x, y, z, dx?, dy?, dz?, speed?, target?, creator?, virtual_world?, interior?})
    //     -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "create_projectile",
        lua.create_function(move |lua, t: Table| {
            let args = args::parse_projectile(&t)?;
            actions::act(lua, &ctx, |api| {
                api.create_projectile(args.spec, args.scope, args.creator)
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "detonate_satchels",
        lua.create_function(move |lua, p: AnyUserData| {
            let id = handles::player_arg(&p)?;
            actions::act(lua, &ctx, |api| api.detonate_satchels(id))
        })?,
    )?;

    // dlmp.create_fire({x, y, z, size?, creator?, virtual_world?, interior?}) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "create_fire",
        lua.create_function(move |lua, t: Table| {
            let args = args::parse_fire(&t)?;
            actions::act(lua, &ctx, |api| {
                api.create_fire(args.pos, args.size, args.scope, args.creator)
            })
        })?,
    )?;

    // dlmp.extinguish_fire({x, y, z, radius?, virtual_world?, interior?}) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "extinguish_fire",
        lua.create_function(move |lua, t: Table| {
            let (pos, radius, scope) = args::parse_extinguish(&t)?;
            actions::act(lua, &ctx, |api| api.extinguish_fire(pos, radius, scope))
        })?,
    )?;
    Ok(())
}
