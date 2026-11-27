//! `dlmp` bindings: player verbs, lookups, spawn point, name tags, chat bubbles and teams.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // Player verbs: `dlmp.<verb>(player, ...)` is the handle's own method (`PLAYER_TWINS`).
    for (name, method) in PLAYER_TWINS {
        dlmp.set(
            name,
            lua.create_function(move |_, (p, args): (AnyUserData, MultiValue)| {
                handles::player_arg(&p)?;
                p.call_method::<MultiValue>(method, args)
            })?,
        )?;
    }

    // dlmp.players() -> array of player handles
    let ctx = dispatch.clone();
    dlmp.set(
        "players",
        lua.create_function(move |lua, ()| {
            let views = dispatch::read(&ctx, |api| api.players())?;
            let t = lua.create_table()?;
            for (i, view) in views.iter().enumerate() {
                t.set(i + 1, LuaPlayer::new(view.id, &ctx))?;
            }
            Ok(t)
        })?,
    )?;

    // dlmp.get_player(id) -> player | nil (an absent player is not an error)
    let ctx = dispatch.clone();
    dlmp.set(
        "get_player",
        lua.create_function(move |lua, id: u32| {
            let found = dispatch::read(&ctx, |api| api.player(PlayerId(id)).is_some())?;
            if found {
                Ok(Value::UserData(
                    lua.create_userdata(LuaPlayer::new(PlayerId(id), &ctx))?,
                ))
            } else {
                Ok(Value::Nil)
            }
        })?,
    )?;

    // dlmp.set_spawn_point({x, y, z, heading, interior}) — the gamemode spawn override
    let ctx = dispatch.clone();
    dlmp.set(
        "set_spawn_point",
        lua.create_function(move |lua, t: Table| {
            let point = args::parse_point(&t)?;
            actions::act(lua, &ctx, |api| api.set_spawn(point))
        })?,
    )?;

    // dlmp.create_team({ name, color?, friendly_fire? }) -> team | nil, err. White and friendly fire on by default.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_team",
        lua.create_function(move |lua, t: Table| {
            let name: String = t.get("name")?;
            let color: Option<u32> = t.get("color")?;
            let friendly_fire: Option<bool> = t.get("friendly_fire")?;
            let result = dispatch::read(&ctx, |api| {
                api.add_team(&name, color.unwrap_or(0xFF_FFFF), friendly_fire.unwrap_or(true))
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |tid| LuaTeam {
                id: tid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_team",
        lua.create_function(move |lua, t: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::team_arg(&t)?))?,
    )?;
    Ok(())
}
