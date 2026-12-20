//! `dlmp.setting`: the values the resource's settings took at its start (ADR 0130).

use std::collections::BTreeMap;

use mlua::{IntoLua, Lua, Table};

use super::super::settings::Value;

impl IntoLua for Value {
    fn into_lua(self, lua: &Lua) -> mlua::Result<mlua::Value> {
        match self {
            Value::Boolean(b) => Ok(mlua::Value::Boolean(b)),
            Value::Integer(i) => Ok(mlua::Value::Integer(i)),
            Value::Number(n) => Ok(mlua::Value::Number(n)),
            Value::String(s) => s.into_lua(lua),
        }
    }
}

pub(super) fn install(lua: &Lua, dlmp: &Table, name: &str, settings: BTreeMap<String, Value>) -> mlua::Result<()> {
    // dlmp.setting(name) -> boolean | integer | number | string; a name the resource does not declare raises an error.
    // A read without the facade, so load-time code may call it.
    let resource = name.to_string();
    dlmp.set(
        "setting",
        lua.create_function(move |lua, key: String| match settings.get(&key) {
            Some(value) => value.clone().into_lua(lua),
            None => Err(mlua::Error::runtime(format!(
                "resource '{resource}' declares no setting '{key}'"
            ))),
        })?,
    )
}
