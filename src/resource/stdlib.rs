//! Replaces the functions of Lua's `string` and `table` libraries whose loops run in C, where the VM's instruction hook
//! never fires, with versions the resource time limit stops (stdlib.lua). Pattern matching runs in `patterns`.

use std::ffi::c_int;

use mlua::{Function, Lua, MultiValue, String as LuaString, Value, ffi};

use super::dispatch::{self, Watchdog};
use super::patterns::{self, Capture, Found, Stop};

/// Installs the replacements into the `string` and `table` libraries of a resource VM, before its scripts run.
pub(crate) fn install(lua: &Lua, watchdog: &Watchdog) -> mlua::Result<()> {
    let wd = watchdog.clone();
    // `find_core(s, p, init, plain)`: `string.find` from the 1-based `init` (at most `#s + 1`).
    let find_core = lua.create_function(move |lua, (s, p, init, plain): (LuaString, LuaString, usize, bool)| {
        let (s, p) = (s.as_bytes(), p.as_bytes());
        let expired = || wd.expired();
        let init = init - 1;
        if plain || patterns::is_plain(&p) {
            return match patterns::find_plain(&s, &p, init, &expired) {
                Ok(Some(at)) => Ok(MultiValue::from_vec(vec![
                    Value::Integer(at as i64 + 1),
                    Value::Integer((at + p.len()) as i64),
                ])),
                Ok(None) => Ok(MultiValue::from_vec(vec![Value::Nil])),
                Err(stop) => stopped(lua, stop),
            };
        }
        match patterns::find(&s, &p, init, true, None, &expired) {
            Ok(found) => answer(lua, &s, found, true),
            Err(stop) => stopped(lua, stop),
        }
    })?;
    let wd = watchdog.clone();
    // `match_core(s, p, init, anchor, last, strict)`: the first match from the 1-based `init`, skipping one that ends at
    // `last`; `strict` turns an unfinished capture into an error, otherwise it comes back as `false`.
    let match_core = lua.create_function(
        move |lua, (s, p, init, anchor, last, strict): (LuaString, LuaString, usize, bool, Option<usize>, bool)| {
            let (s, p) = (s.as_bytes(), p.as_bytes());
            let expired = || wd.expired();
            match patterns::find(&s, &p, init - 1, anchor, last, &expired) {
                Ok(found) => answer(lua, &s, found, strict),
                Err(stop) => stopped(lua, stop),
            }
        },
    )?;
    // `arg_message(level, arg, name, problem)`: luaL_argerror's message for the library function running at stack
    // `level`, named as its caller called it; `name` (such as `string.find`) when the call gives no name.
    let arg_message = lua.create_function(|lua, (level, arg, name, problem): (usize, i64, String, String)| {
        let Some(names) = lua.inspect_stack(level).map(|frame| {
            let names = frame.names();
            (names.name.map(|n| n.into_owned()), names.name_what)
        }) else {
            return Ok(format!("bad argument #{arg} ({problem})"));
        };
        let (called, what) = names;
        let mut arg = arg;
        if what == Some("method") {
            arg -= 1;
            if arg == 0 {
                let called = called.as_deref().unwrap_or("?");
                return Ok(format!("calling '{called}' on bad self ({problem})"));
            }
        }
        Ok(format!(
            "bad argument #{arg} to '{}' ({problem})",
            called.unwrap_or(name)
        ))
    })?;
    // `raw_metafield(v, key)`: a field of the metatable of a table or userdata, past any `__metatable`.
    let raw_metafield = lua.create_function(|_, (v, key): (Value, LuaString)| {
        let key = key.to_str()?;
        Ok(match v {
            Value::Table(t) => t.metatable().map_or(Ok(Value::Nil), |mt| mt.raw_get::<Value>(&*key))?,
            Value::UserData(ud) => ud
                .metatable()
                .and_then(|mt| mt.get::<Value>(&*key))
                .unwrap_or(Value::Nil),
            _ => Value::Nil,
        })
    })?;
    // `noyield(body)`: a C closure that calls the Lua `body` the way Lua calls its own C library functions.
    let noyield = lua.create_function(|lua, body: Function| {
        // SAFETY: pushes one C closure over `body`, the one value exec_raw put on the stack.
        unsafe { lua.exec_raw::<Function>(body, |state| ffi::lua_pushcclosure(state, call_body, 1)) }
    })?;
    lua.load(include_str!("stdlib.lua")).set_name("=stdlib").call::<()>((
        find_core,
        match_core,
        arg_message,
        raw_metafield,
        noyield,
    ))
}

/// Calls the Lua body in upvalue 1 with the arguments and returns all it returns. `lua_call` takes no continuation, so
/// code under it cannot yield, as under Lua's own C functions; an error longjmps through this frame unchanged.
unsafe extern "C-unwind" fn call_body(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: `state` is the running Lua state; a C function gets LUA_MINSTACK free slots, and this frame holds nothing
    // to drop when an error jumps over it.
    unsafe {
        let nargs = ffi::lua_gettop(state);
        ffi::lua_pushvalue(state, ffi::lua_upvalueindex(1));
        ffi::lua_insert(state, 1);
        ffi::lua_call(state, nargs, ffi::LUA_MULTRET);
        ffi::lua_gettop(state)
    }
}

/// `nil` for no match, otherwise the 1-based start and end of the match, then its captures.
fn answer(lua: &Lua, s: &[u8], found: Option<Found>, strict: bool) -> mlua::Result<MultiValue> {
    let Some(found) = found else {
        return Ok(MultiValue::from_vec(vec![Value::Nil]));
    };
    let mut values = Vec::with_capacity(2 + found.captures.len());
    values.push(Value::Integer(found.start as i64 + 1));
    values.push(Value::Integer(found.end as i64));
    for capture in found.captures {
        values.push(match capture {
            Capture::Text(start, end) => Value::String(lua.create_string(&s[start..end])?),
            Capture::Position(at) => Value::Integer(at as i64),
            Capture::Unfinished if strict => return stopped(lua, Stop::Pattern("unfinished capture".into())),
            Capture::Unfinished => Value::Boolean(false),
        });
    }
    Ok(MultiValue::from_vec(values))
}

/// A pattern error comes back as `false, message` for stdlib.lua to raise at its caller; the time limit raises the
/// same error as the instruction hook.
fn stopped(lua: &Lua, stop: Stop) -> mlua::Result<MultiValue> {
    match stop {
        Stop::Pattern(message) => Ok(MultiValue::from_vec(vec![
            Value::Boolean(false),
            Value::String(lua.create_string(&message)?),
        ])),
        Stop::Expired => Err(mlua::Error::RuntimeError(dispatch::TIME_LIMIT_ERROR.into())),
    }
}
