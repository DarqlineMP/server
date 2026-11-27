//! `dlmp` bindings: labels, blips, markers, gang zones, checkpoints and colshapes.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.create_label / create_blip / create_gang_zone / create_checkpoint({...}) -> handle | nil, err. The creating resource becomes the
    // cleanup owner: stop removes it.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_label",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_label(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_label(params)
                    .map(|(lid, v)| {
                        sends.extend(v);
                        lid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |lid| LuaLabel {
                id: lid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_label",
        lua.create_function(move |lua, l: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::label_arg(&l)?))?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_blip",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_blip(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_blip(params)
                    .map(|(bid, v)| {
                        sends.extend(v);
                        bid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |bid| LuaBlip {
                id: bid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_blip",
        lua.create_function(move |lua, b: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::blip_arg(&b)?))?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_marker",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_marker(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_marker(params)
                    .map(|(marker, v)| {
                        sends.extend(v);
                        marker
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |marker| LuaMarker {
                id: marker,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_marker",
        lua.create_function(move |lua, m: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::marker_arg(&m)?))?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_gang_zone",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_gang_zone(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_gang_zone(params)
                    .map(|(zid, v)| {
                        sends.extend(v);
                        zid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |zid| LuaGangZone {
                id: zid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_gang_zone",
        lua.create_function(move |lua, z: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::gang_zone_arg(&z)?))?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_checkpoint",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_checkpoint(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_checkpoint(params)
                    .map(|(cid, v)| {
                        sends.extend(v);
                        cid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |cid| LuaCheckpoint {
                id: cid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_checkpoint",
        lua.create_function(move |lua, c: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::checkpoint_arg(&c)?))?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_colshape",
        lua.create_function(move |lua, t: Table| {
            let (form, scope) = args::parse_colshape(&t)?;
            let result = dispatch::read(&ctx, |api| api.add_colshape(form, scope).map_err(|e| e.to_string()))?;
            created(lua, &reg, id, result, |cid| LuaColshape {
                id: cid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_colshape",
        lua.create_function(move |lua, c: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::colshape_arg(&c)?))?,
    )?;
    Ok(())
}
