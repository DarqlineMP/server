//! `dlmp` bindings: player verbs, lookups, spawn point, name tags, chat bubbles and teams.

use mlua::IntoLuaMulti;

use super::*;
use crate::sdk::FindPlayerError;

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

    // dlmp.send_message(target, message) -> true | nil, err: a player is `Player:send_message`; a list of players or
    // dlmp.root takes the `send_chat` recipient rules.
    let ctx = dispatch.clone();
    dlmp.set(
        "send_message",
        lua.create_function(move |lua, (target, message): (Value, Value)| {
            if let Value::UserData(player) = &target
                && player.is::<LuaPlayer>()
            {
                return player.call_method::<MultiValue>("send_message", message);
            }
            let recipients = handles::chat_recipients(&target)
                .map_err(|_| mlua::Error::runtime("expected a player handle, a list of player handles or dlmp.root"))?;
            let runs = args::parse_message(&message)?;
            actions::act(lua, &ctx, |api| {
                api.send_message_to(&recipients, &args::message_runs(&runs))
            })?
            .into_lua_multi(lua)
        })?,
    )?;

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

    // dlmp.find_player(text?) -> player | nil, err: the player a command argument names by id or name; a missing
    // argument (nil) names nobody, like empty text, and an integer is always an id. Taken as a `Value` because mlua's
    // string conversion would turn any number, `1.5` or `-1` too, into name text.
    let ctx = dispatch.clone();
    dlmp.set(
        "find_player",
        lua.create_function(move |lua, text: Value| {
            let text = match text {
                Value::Nil => String::new(),
                Value::String(s) => s.to_str()?.to_string(),
                Value::Integer(id) if id >= 0 => id.to_string(),
                Value::Integer(id) => return fail(lua, &FindPlayerError::NoSuchId(id.to_string()).to_string()),
                other => {
                    return Err(mlua::Error::runtime(format!(
                        "expected a player id or name, got {}",
                        other.type_name()
                    )));
                }
            };
            match dispatch::read(&ctx, |api| api.find_player(&text))? {
                Ok(id) => Ok((
                    Value::UserData(lua.create_userdata(LuaPlayer::new(id, &ctx))?),
                    Value::Nil,
                )),
                Err(e) => fail(lua, &e.to_string()),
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
            let friendly_fire = crate::resource::args::opt_flag(&t, "friendly_fire")?;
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
