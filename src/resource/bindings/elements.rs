//! `dlmp` bindings: labels, blips, markers, gang zones, checkpoints and colshapes.

use super::*;
use crate::sdk::WorldGravityId;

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
        "create_objective_marker",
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
        "destroy_objective_marker",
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

    // dlmp.remove_buildings({...}) -> removal | nil, err; dlmp.restore_buildings(removal) brings back what no other
    // removal covers. Owned like the rest: stop restores.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "remove_buildings",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_building_removal(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_building_removal(params)
                    .map(|(rid, v)| {
                        sends.extend(v);
                        rid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |rid| LuaBuildingRemoval { id: rid })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "restore_buildings",
        lua.create_function(move |lua, r: AnyUserData| {
            destroy_owned(lua, &ctx, &reg, handles::building_removal_arg(&r)?)
        })?,
    )?;

    // dlmp.set_sea_level({level, virtual_world?, interior?}) -> sea_level | nil, err; dlmp.reset_sea_level(sea_level)
    // gives the scope the level set before it, or the game's own. Owned like the rest: stop resets.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_sea_level",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_sea_level(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.set_sea_level(params)
                    .map(|(sid, v)| {
                        sends.extend(v);
                        sid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |sid| LuaSeaLevel { id: sid })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "reset_sea_level",
        lua.create_function(move |lua, s: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::sea_level_arg(&s)?))?,
    )?;

    // dlmp.set_world_gravity({gravity, virtual_world?, interior?}) -> world_gravity | nil, err;
    // dlmp.reset_world_gravity(world_gravity) gives the scope the gravity set before it, or the game's own. Owned like the
    // rest: stop resets. A resource holds one gravity per scope (ADR 0092): a new call gives its own a new value and
    // returns its handle.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_world_gravity",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_world_gravity(&t)?;
            let own: Vec<WorldGravityId> = reg
                .borrow()
                .owned
                .of(id)
                .into_iter()
                .filter_map(WorldGravityId::of)
                .collect();
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                let mine = own
                    .into_iter()
                    .find(|&g| api.world_gravity_scope(g) == Some(params.scope));
                let (gid, v) = match mine {
                    Some(g) => (g, api.replace_world_gravity(g, params.gravity)),
                    None => match api.set_world_gravity(params) {
                        Ok((g, v)) => (g, Ok(v)),
                        Err(e) => return Err(e.to_string()),
                    },
                };
                sends.extend(v.map_err(|e| e.to_string())?);
                Ok(gid)
            })?;
            created(lua, &reg, id, result, |gid| LuaWorldGravity { id: gid })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "reset_world_gravity",
        lua.create_function(move |lua, g: AnyUserData| {
            destroy_owned(lua, &ctx, &reg, handles::world_gravity_arg(&g)?)
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_world_marker",
        lua.create_function(move |lua, t: Table| {
            let params = args::parse_world_marker(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                api.add_world_marker(params)
                    .map(|(marker, v)| {
                        sends.extend(v);
                        marker
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |marker| LuaWorldMarker {
                id: marker,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_world_marker",
        lua.create_function(move |lua, m: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::world_marker_arg(&m)?))?,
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
