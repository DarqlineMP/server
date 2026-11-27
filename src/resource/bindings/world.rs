//! `dlmp` bindings: garages, pickups, objects and actors.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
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
    Ok(())
}
