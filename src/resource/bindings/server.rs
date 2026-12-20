//! `dlmp` bindings: mode and map text, password, the world clock, the calendar, the player list scope and bans.

use super::*;
use crate::resource::calendar;
use crate::resource::registry::Registries;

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

    // dlmp.set_mode_text(text) / dlmp.set_map_text(text) -> true | nil, err, and dlmp.mode_text() / dlmp.map_text() ->
    // string: what the server list shows as the mode and the map; the last setter holds each until it sets "" or stops.
    // Not session actions, so a script may set them at load.
    install_query_text(lua, dlmp, id, registries, "mode", crate::protocol::MODE_TEXT_LEN, |r| {
        &mut r.mode_text
    })?;
    install_query_text(lua, dlmp, id, registries, "map", crate::protocol::MAP_TEXT_LEN, |r| {
        &mut r.map_text
    })?;

    // dlmp.server_name() -> string and dlmp.max_players() -> integer: the name and the slots from the server config, as
    // the server list shows them. Not session reads, so a script may read them at load.
    let reg = registries.clone();
    dlmp.set(
        "server_name",
        lua.create_function(move |_, ()| Ok(reg.borrow().server.name.clone()))?,
    )?;
    let reg = registries.clone();
    dlmp.set(
        "max_players",
        lua.create_function(move |_, ()| Ok(reg.borrow().server.max_players))?,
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

    // dlmp.clock_time() -> hour, minute: the world clock now, running or frozen
    let ctx = dispatch.clone();
    dlmp.set(
        "clock_time",
        lua.create_function(move |_, ()| dispatch::read(&ctx, |api| api.clock_time()))?,
    )?;

    // The world weather: every player's unless it has its own (ADR 0010).
    // dlmp.set_world_weather(weather) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_world_weather",
        lua.create_function(move |lua, weather: u8| {
            actions::act_deferred(lua, &ctx, |api| api.set_world_weather(weather))
        })?,
    )?;

    // dlmp.world_weather() -> integer
    let ctx = dispatch.clone();
    dlmp.set(
        "world_weather",
        lua.create_function(move |_, ()| dispatch::read(&ctx, |api| api.world_weather()))?,
    )?;

    // dlmp.unix_time() -> integer: the calendar of the current step in unix seconds (ADR 0046)
    let ctx = dispatch.clone();
    dlmp.set(
        "unix_time",
        lua.create_function(move |_, ()| dispatch::read(&ctx, |api| api.unix_now()))?,
    )?;

    // dlmp.date(unix?, utc_offset_min?) -> { year, month, day, hour, minute, second, weekday, yearday } | nil, err;
    // `unix` defaults to the step calendar.
    let ctx = dispatch.clone();
    dlmp.set(
        "date",
        lua.create_function(move |lua, (unix, utc_offset_min): (Option<i64>, Option<i64>)| {
            let unix = match unix {
                Some(unix) => unix,
                None => i64::try_from(dispatch::read(&ctx, |api| api.unix_now())?).unwrap_or(i64::MAX),
            };
            let date = match calendar::date(unix, utc_offset_min.unwrap_or(0)) {
                Ok(date) => date,
                Err(e) => return actions::fail(lua, &e),
            };
            let t = lua.create_table()?;
            t.set("year", date.year)?;
            t.set("month", date.month)?;
            t.set("day", date.day)?;
            t.set("hour", date.hour)?;
            t.set("minute", date.minute)?;
            t.set("second", date.second)?;
            t.set("weekday", date.weekday)?;
            t.set("yearday", date.yearday)?;
            Ok((Value::Table(t), Value::Nil))
        })?,
    )?;

    // dlmp.time(fields, utc_offset_min?) -> integer | nil, err
    dlmp.set(
        "time",
        lua.create_function(move |lua, (fields, utc_offset_min): (Table, Option<i64>)| {
            let unix = calendar_fields(&fields).and_then(|fields| calendar::time(&fields, utc_offset_min.unwrap_or(0)));
            match unix {
                Ok(unix) => Ok((Value::Integer(unix), Value::Nil)),
                Err(e) => actions::fail(lua, &e),
            }
        })?,
    )?;

    // dlmp.uptime_ms() -> integer: the time of the current step in milliseconds since the server started (ADR 0046)
    let ctx = dispatch.clone();
    dlmp.set(
        "uptime_ms",
        lua.create_function(move |_, ()| dispatch::read(&ctx, |api| api.uptime_ms()))?,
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

// The fields of `dlmp.time`: `year`, `month` and `day` are required, the time of day defaults to 00:00:00, and other
// keys (`weekday`, `yearday` of a `dlmp.date` table) are ignored.
fn calendar_fields(t: &Table) -> Result<calendar::Fields, String> {
    let field = |name: &str, required: bool| -> Result<i64, String> {
        match t.raw_get::<Value>(name).map_err(|e| e.to_string())? {
            Value::Integer(n) => Ok(n),
            // The bounds are powers of two, exact as f64; i64::MAX itself is not.
            Value::Number(n) if n.fract() == 0.0 && (-(2f64.powi(63))..2f64.powi(63)).contains(&n) => Ok(n as i64),
            Value::Nil if !required => Ok(0),
            Value::Nil => Err(format!("{name} is required")),
            _ => Err(format!("{name} is an integer")),
        }
    };
    Ok(calendar::Fields {
        year: field("year", true)?,
        month: field("month", true)?,
        day: field("day", true)?,
        hour: field("hour", false)?,
        minute: field("minute", false)?,
        second: field("second", false)?,
    })
}

// `dlmp.set_<what>_text` and `dlmp.<what>_text` over one text slot of the registries.
fn install_query_text(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    what: &'static str,
    limit: usize,
    slot: fn(&mut Registries) -> &mut Option<(ResourceId, String)>,
) -> mlua::Result<()> {
    let reg = registries.clone();
    dlmp.set(
        format!("set_{what}_text"),
        lua.create_function(move |lua, text: String| {
            if !crate::query::valid_text(&text, limit) {
                return actions::fail(
                    lua,
                    &format!("{what} text must be printable, without surrounding spaces and at most {limit} bytes"),
                );
            }
            *slot(&mut reg.borrow_mut()) = (!text.is_empty()).then_some((id, text));
            Ok((Value::Boolean(true), Value::Nil))
        })?,
    )?;
    let reg = registries.clone();
    dlmp.set(
        format!("{what}_text"),
        lua.create_function(move |_, ()| {
            Ok(slot(&mut reg.borrow_mut())
                .as_ref()
                .map(|(_, text)| text.clone())
                .unwrap_or_default())
        })?,
    )
}
