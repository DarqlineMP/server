//! Facade-verb plumbing shared by `dlmp.*` functions and handle methods: everything goes through `dispatch::access`;
//! `ServerApi` validates, `Send`s land in the dispatch context, `ApiError` maps to `nil, err`. Malformed arguments are Lua
//! errors.

use mlua::{Lua, Value};

use crate::sdk::{ApiError, PlayerId, PlayerView, ServerApi};
use crate::session::Send;

use super::dispatch::{self, SharedDispatch};

pub(crate) type LuaPair = (Value, Value);

pub(crate) fn ok_true() -> LuaPair {
    (Value::Boolean(true), Value::Nil)
}

pub(crate) fn fail(lua: &Lua, msg: &str) -> mlua::Result<LuaPair> {
    Ok((Value::Nil, Value::String(lua.create_string(msg)?)))
}

fn err_str(e: ApiError) -> String {
    e.to_string()
}

/// What a facade action hands back to send: one packet, several or none.
pub(crate) trait IntoSends {
    fn into_sends(self, sends: &mut Vec<Send>);
}

impl IntoSends for Send {
    fn into_sends(self, sends: &mut Vec<Send>) {
        sends.push(self);
    }
}

impl IntoSends for Vec<Send> {
    fn into_sends(self, sends: &mut Vec<Send>) {
        sends.extend(self);
    }
}

impl IntoSends for () {
    fn into_sends(self, _: &mut Vec<Send>) {}
}

/// Runs one facade action: `Ok` becomes `true` and its packets go out, an `ApiError` message becomes `nil, err`.
pub(crate) fn act<S: IntoSends>(
    lua: &Lua,
    ctx: &SharedDispatch,
    f: impl FnOnce(&mut ServerApi<'_>) -> Result<S, ApiError>,
) -> mlua::Result<LuaPair> {
    answer(
        lua,
        dispatch::access(ctx, |api, sends| f(api).map(|s| s.into_sends(sends)))?,
    )
}

/// `act` for an action whose result and packets do not depend on what clients are shown: it leaves the streaming pass
/// deferred to the end of the callback (`dispatch::access_deferred`).
pub(crate) fn act_deferred<S: IntoSends>(
    lua: &Lua,
    ctx: &SharedDispatch,
    f: impl FnOnce(&mut ServerApi<'_>) -> Result<S, ApiError>,
) -> mlua::Result<LuaPair> {
    answer(
        lua,
        dispatch::access_deferred(ctx, |api, sends| f(api).map(|s| s.into_sends(sends)))?,
    )
}

fn answer(lua: &Lua, result: Result<(), ApiError>) -> mlua::Result<LuaPair> {
    match result {
        Ok(()) => Ok(ok_true()),
        Err(e) => fail(lua, &err_str(e)),
    }
}

/// Reads through the facade: what `f` found, or `nil, "<kind> <id> not found"` when it found nothing.
pub(crate) fn read_or_gone<R: mlua::IntoLua>(
    lua: &Lua,
    ctx: &SharedDispatch,
    (kind, id): (&str, u32),
    f: impl FnOnce(&mut ServerApi<'_>) -> Option<R>,
) -> mlua::Result<LuaPair> {
    match dispatch::read(ctx, f)? {
        Some(value) => Ok((value.into_lua(lua)?, Value::Nil)),
        None => fail(lua, &format!("{kind} {id} not found")),
    }
}

/// Reads one player's view: the mapped value on success, `nil, err` when the player is gone.
pub(crate) fn read_view<R: mlua::IntoLua>(
    lua: &Lua,
    ctx: &SharedDispatch,
    id: PlayerId,
    f: impl FnOnce(&PlayerView) -> R,
) -> mlua::Result<LuaPair> {
    match dispatch::read(ctx, |api| api.player(id))? {
        Some(view) => Ok((f(&view).into_lua(lua)?, Value::Nil)),
        None => fail(lua, &format!("player {} not found", id.0)),
    }
}
