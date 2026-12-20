//! `dlmp` bindings: zone names, distances and nearby queries, garages, pickups, objects, actors, effects and sounds.

use mlua::IntoLuaMulti;

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.zone_name(x, y, z) -> district, city | nil: the game's names for the place at a position, from the server's
    // own table of the game's zones.
    dlmp.set(
        "zone_name",
        lua.create_function(
            |lua, (x, y, z): (f64, f64, f64)| match crate::zones::zone_name(x, y, z) {
                Some(names) => names.into_lua_multi(lua),
                None => Value::Nil.into_lua_multi(lua),
            },
        )?,
    )?;

    // dlmp.distance(x1, y1, z1, x2, y2, z2) / dlmp.distance_2d(x1, y1, x2, y2) -> meters between two points.
    dlmp.set(
        "distance",
        lua.create_function(|_, (x1, y1, z1, x2, y2, z2): (f64, f64, f64, f64, f64, f64)| {
            Ok((x2 - x1).hypot(y2 - y1).hypot(z2 - z1))
        })?,
    )?;
    dlmp.set(
        "distance_2d",
        lua.create_function(|_, (x1, y1, x2, y2): (f64, f64, f64, f64)| Ok((x2 - x1).hypot(y2 - y1)))?,
    )?;

    // dlmp.players_near / dlmp.vehicles_near(x, y, z, radius, scope) -> handles, nearest first | nil, err when the
    // scope's entity is gone or has not spawned. A missing scope raises (`parse_near_scope`).
    let ctx = dispatch.clone();
    dlmp.set(
        "players_near",
        lua.create_function(move |lua, (x, y, z, radius, scope): (f64, f64, f64, f64, Value)| {
            let scope = args::parse_near_scope(&scope)?;
            match dispatch::read(&ctx, |api| api.players_near([x, y, z], radius, scope))? {
                Ok(ids) => {
                    let t = lua.create_table()?;
                    for (i, id) in ids.into_iter().enumerate() {
                        t.set(i + 1, LuaPlayer::new(id, &ctx))?;
                    }
                    Ok((Value::Table(t), Value::Nil))
                }
                Err(e) => fail(lua, &e.to_string()),
            }
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "vehicles_near",
        lua.create_function(move |lua, (x, y, z, radius, scope): (f64, f64, f64, f64, Value)| {
            let scope = args::parse_near_scope(&scope)?;
            match dispatch::read(&ctx, |api| api.vehicles_near([x, y, z], radius, scope))? {
                Ok(ids) => {
                    let t = lua.create_table()?;
                    for (i, id) in ids.into_iter().enumerate() {
                        t.set(i + 1, LuaVehicle { id, ctx: ctx.clone() })?;
                    }
                    Ok((Value::Table(t), Value::Nil))
                }
                Err(e) => fail(lua, &e.to_string()),
            }
        })?,
    )?;

    // dlmp.set_garage_open(id, open) -> true | nil, err / dlmp.is_garage_open(id) -> bool | nil (server-wide doors)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_garage_open",
        lua.create_function(move |lua, (id, open): (u32, bool)| {
            actions::act(lua, &ctx, |api| api.set_garage_open(id, open))
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "is_garage_open",
        lua.create_function(move |_, id: u32| dispatch::read(&ctx, |api| api.garage_open(id)))?,
    )?;

    // dlmp.create_pickup({model, x, y, z, ...}) -> pickup | nil, err
    // The creating resource becomes the pickup's cleanup owner: stop removes it.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_pickup",
        lua.create_function(move |lua, t: Table| {
            let (spec, scope) = args::parse_pickup(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                let created = match scope {
                    Some(s) => api.add_pickup_scoped(spec, s),
                    None => api.add_pickup(spec),
                };
                created
                    .map(|(pid, v)| {
                        sends.extend(v);
                        pid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |pid| LuaPickup {
                id: pid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "collect_pickup",
        lua.create_function(move |lua, p: AnyUserData| {
            let id = handles::pickup_arg(&p)?;
            actions::act(lua, &ctx, |api| api.collect_pickup(id))
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_pickup",
        lua.create_function(move |lua, p: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::pickup_arg(&p)?))?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_object",
        lua.create_function(move |lua, t: Table| {
            let params = match args::parse_object(&t)? {
                Ok(params) => params,
                Err(msg) => return fail(lua, &msg),
            };
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_object(params)
                    .map(|(oid, v)| {
                        sends.extend(v);
                        oid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |oid| LuaObject {
                id: oid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_object",
        lua.create_function(move |lua, o: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::object_arg(&o)?))?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_actor",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_actor(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_actor(params)
                    .map(|(aid, v)| {
                        sends.extend(v);
                        aid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |aid| LuaActor {
                id: aid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_actor",
        lua.create_function(move |lua, a: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::actor_arg(&a)?))?,
    )?;

    // dlmp.create_weapon({weapon, x, y, z, rx?, ry?, rz?, virtual_world?, interior?}) -> weapon | nil, err
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_weapon",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_world_weapon(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_world_weapon(params)
                    .map(|(wid, v)| {
                        sends.extend(v);
                        wid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |wid| LuaWorldWeapon {
                id: wid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_weapon",
        lua.create_function(move |lua, w: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::world_weapon_arg(&w)?))?,
    )?;

    // dlmp.create_effect({effect, x, y, z, attach_to?, duration_ms?, ...}) -> effect | nil, err
    // The resource's stop removes its effects; they hold no owner record, as one may end by itself any time.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_effect",
        lua.create_function(move |lua, t: Table| {
            let params = match args::parse_effect(&t)? {
                Ok(params) => params,
                Err(msg) => return fail(lua, &msg),
            };
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_effect(EffectOwner(id.0), params)
                    .map(|(eid, v)| {
                        sends.extend(v);
                        eid
                    })
                    .map_err(|e| e.to_string())
            })?;
            match result {
                Ok(eid) => {
                    let mut registries = reg.borrow_mut();
                    if !registries.effect_owners.contains(&id) {
                        registries.effect_owners.push(id);
                    }
                    drop(registries);
                    let handle = LuaEffect {
                        id: eid,
                        ctx: ctx.clone(),
                    };
                    Ok((Value::UserData(lua.create_userdata(handle)?), Value::Nil))
                }
                Err(msg) => fail(lua, &msg),
            }
        })?,
    )?;

    // dlmp.create_sound({url | file, x, y, z, attach_to?, volume?, distance?, player?, ...}) -> sound | nil, err
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_sound",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_sound(lua, &t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_sound(params)
                    .map(|(sid, v)| {
                        sends.extend(v);
                        sid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |sid| LuaSound {
                id: sid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_sound",
        lua.create_function(move |lua, s: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::sound_arg(&s)?))?,
    )?;

    // dlmp.destroy_effect(effect) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "destroy_effect",
        lua.create_function(move |lua, e: AnyUserData| {
            let eid = handles::effect_arg(&e)?;
            actions::act_deferred(lua, &ctx, |api| api.remove_effect(eid))
        })?,
    )?;
    Ok(())
}
