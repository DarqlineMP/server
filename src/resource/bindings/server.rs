//! `dlmp` bindings: mode text, password, the world clock, the player list scope and bans.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    let ctx = dispatch.clone();
    dlmp.set(
        "ban_ip",
        lua.create_function(
            move |lua, (ip, reason, seconds): (String, Option<String>, Option<u64>)| {
                let ip = args::ip_arg(&ip)?;
                let reason = reason.unwrap_or_default();
                actions::act(lua, &ctx, |api| {
                    api.ban_ip(ip, &reason, seconds.map(Duration::from_secs))
                })
            },
        )?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "unban_ip",
        lua.create_function(move |lua, ip: String| {
            let ip = args::ip_arg(&ip)?;
            actions::act(lua, &ctx, |api| api.unban_ip(ip))
        })?,
    )?;

    // dlmp.bans() -> { { ip, reason, seconds_left }, ... }; `seconds_left` nil for a permanent ban.
    let ctx = dispatch.clone();
    dlmp.set(
        "bans",
        lua.create_function(move |lua, ()| {
            let bans = dispatch::read(&ctx, |api| api.bans())?;
            let t = lua.create_table()?;
            for (i, ban) in bans.iter().enumerate() {
                let entry = lua.create_table()?;
                entry.set("ip", ban.ip.to_string())?;
                entry.set("reason", ban.reason.as_str())?;
                entry.set("seconds_left", ban.seconds_left)?;
                t.set(i + 1, entry)?;
            }
            Ok(t)
        })?,
    )?;

    // dlmp.set_mode_text(text) -> true | nil, err / dlmp.mode_text() -> string. What the server list shows as the mode;
    // the last setter holds it until it sets "" or stops. Not a session action, so a script may set it at load.
    let reg = registries.clone();
    dlmp.set(
        "set_mode_text",
        lua.create_function(move |lua, text: String| {
            if !crate::query::valid_mode_text(&text) {
                return actions::fail(
                    lua,
                    &format!(
                        "mode text must be printable, without surrounding spaces and at most {} bytes",
                        crate::protocol::MODE_TEXT_LEN
                    ),
                );
            }
            reg.borrow_mut().mode_text = (!text.is_empty()).then_some((id, text));
            Ok((Value::Boolean(true), Value::Nil))
        })?,
    )?;

    let reg = registries.clone();
    dlmp.set(
        "mode_text",
        lua.create_function(move |_, ()| {
            Ok(reg
                .borrow()
                .mode_text
                .as_ref()
                .map(|(_, text)| text.clone())
                .unwrap_or_default())
        })?,
    )?;

    // dlmp.set_server_password(text | nil) -> true | nil, err: what a new connection must prove it knows; nil or "" lets
    // everyone in. The password is never readable back from Lua.
    let ctx = dispatch.clone();
    dlmp.set(
        "set_server_password",
        lua.create_function(move |lua, password: Option<String>| {
            actions::act(lua, &ctx, |api| api.set_server_password(password.as_deref()))
        })?,
    )?;

    // The world clock: one time of day for every player (ADR 0010).
    // dlmp.run_clock(hour, minute, minute_ms?) -> true | nil, err; `minute_ms` defaults to the game's own pace.
    let ctx = dispatch.clone();
    dlmp.set(
        "run_clock",
        lua.create_function(move |lua, (hour, minute, minute_ms): (u8, u8, Option<u32>)| {
            let minute_ms = minute_ms.unwrap_or(crate::protocol::DEFAULT_MINUTE_MS);
            actions::act_deferred(lua, &ctx, |api| api.run_clock(hour, minute, minute_ms))
        })?,
    )?;

    // dlmp.freeze_clock(hour, minute) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "freeze_clock",
        lua.create_function(move |lua, (hour, minute): (u8, u8)| {
            actions::act_deferred(lua, &ctx, |api| api.freeze_clock(hour, minute))
        })?,
    )?;

    // dlmp.realtime_clock(utc_offset_min) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "realtime_clock",
        lua.create_function(move |lua, utc_offset_min: i32| {
            actions::act_deferred(lua, &ctx, |api| api.realtime_clock(utc_offset_min))
        })?,
    )?;

    // dlmp.set_player_list_scope("all" | "world" | "stream") -> true | nil, err / dlmp.player_list_scope() -> string
    // (server-wide, "all" by default)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_player_list_scope",
        lua.create_function(move |lua, scope: String| {
            let scope = match scope.as_str() {
                "all" => PlayerListScope::All,
                "world" => PlayerListScope::World,
                "stream" => PlayerListScope::Stream,
                _ => return Err(mlua::Error::runtime(format!("unknown player list scope: {scope}"))),
            };
            actions::act(lua, &ctx, |api| Ok(api.set_player_list_scope(scope)))
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "player_list_scope",
        lua.create_function(move |_, ()| {
            dispatch::read(&ctx, |api| match api.player_list_scope() {
                PlayerListScope::All => "all",
                PlayerListScope::World => "world",
                PlayerListScope::Stream => "stream",
            })
        })?,
    )?;
    Ok(())
}
