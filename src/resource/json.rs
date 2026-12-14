//! Lua plain data <-> JSON: `dlmp.json` and the view snapshots. Encoding is deterministic (object keys sorted) and
//! bounded: a value over the size or nesting cap, a non-finite number, a non-UTF-8 string, a mixed or holed list, a cycle
//! or a function / userdata fails. Decoding builds the Lua tables straight from the parser under the same caps.

use std::cell::RefCell;
use std::fmt::{self, Write};
use std::os::raw::c_void;

use mlua::{Lua, Table, Value};
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

use super::actions::{self, LuaPair};

/// Tables nested in one value, both ways.
pub(crate) const MAX_DEPTH: u32 = 32;
/// Bytes of JSON `dlmp.json` writes or reads: a whole `dlmp.http` response body decodes.
pub(crate) const MAX_JSON_LEN: usize = crate::fetch::MAX_RESPONSE_BODY;

/// Installs `dlmp.json.encode(value) -> text | nil, err` and `dlmp.json.decode(text) -> value, nil | nil, err`. Neither
/// reaches the session, so both work at load time.
pub(crate) fn install(lua: &Lua, dlmp: &Table) -> mlua::Result<()> {
    let json = lua.create_table()?;
    json.set(
        "encode",
        lua.create_function(|lua, value: Value| -> mlua::Result<LuaPair> {
            match encode(&value, MAX_JSON_LEN) {
                Ok(text) => Ok((Value::String(lua.create_string(&text)?), Value::Nil)),
                Err(e) => actions::fail(lua, &e),
            }
        })?,
    )?;
    json.set(
        "decode",
        // `Value`, not `LuaString`: that coerces a number to its text, and a non-string must raise.
        lua.create_function(|lua, text: Value| -> mlua::Result<LuaPair> {
            let Value::String(text) = text else {
                return Err(mlua::Error::RuntimeError(format!(
                    "dlmp.json.decode: text must be a string, not a {}",
                    text.type_name()
                )));
            };
            match decode(lua, &text.as_bytes(), MAX_JSON_LEN)? {
                Ok(value) => Ok((value, Value::Nil)),
                Err(e) => actions::fail(lua, &e),
            }
        })?,
    )?;
    dlmp.set("json", json)
}

/// Encodes `value` for a view, screen or HUD snapshot: a value that does not encode raises.
pub(crate) fn snapshot(value: &Value, limit: usize) -> mlua::Result<String> {
    encode(value, limit).map_err(|e| mlua::Error::RuntimeError(format!("view snapshot: {e}")))
}

/// Encodes `value`; `limit` caps the output length in bytes. The error says what in `value` does not encode.
pub(crate) fn encode(value: &Value, limit: usize) -> Result<String, String> {
    let mut out = String::new();
    write_value(&mut out, value, 0, &mut Vec::new(), limit, 0)?;
    Ok(out)
}

fn check_len(out: &str, limit: usize) -> Result<(), String> {
    if out.len() > limit {
        return Err(format!("over {limit} bytes of JSON"));
    }
    Ok(())
}

// `reserved` is a lower bound of what the enclosing tables still write after `value`: their keys are already copied
// out of Lua, so they count against `limit` before a nested table copies its own.
fn write_value(
    out: &mut String,
    value: &Value,
    depth: u32,
    seen: &mut Vec<*const c_void>,
    limit: usize,
    reserved: usize,
) -> Result<(), String> {
    match value {
        Value::Nil => out.push_str("null"),
        Value::Boolean(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Integer(i) => {
            let _ = write!(out, "{i}");
        }
        Value::Number(n) => {
            if !n.is_finite() {
                return Err("a number is NaN or infinite".into());
            }
            // An integral float prints as an integer, as JSON has one number type.
            if n.fract() == 0.0 && n.abs() < 1e15 {
                let _ = write!(out, "{}", *n as i64);
            } else {
                let _ = write!(out, "{n}");
            }
        }
        Value::String(s) => {
            let text = s.to_str().map_err(|_| "a string is not UTF-8")?;
            write_string(out, &text);
        }
        Value::Table(t) => {
            if depth >= MAX_DEPTH {
                return Err(format!("nests deeper than {MAX_DEPTH} tables"));
            }
            let ptr = value.to_pointer();
            if seen.contains(&ptr) {
                return Err("a table contains itself".into());
            }
            seen.push(ptr);
            write_table(out, t, depth, seen, limit, reserved)?;
            seen.pop();
        }
        _ => return Err(format!("a {} is not plain data", value.type_name())),
    }
    check_len(out, limit)
}

fn write_table(
    out: &mut String,
    t: &Table,
    depth: u32,
    seen: &mut Vec<*const c_void>,
    limit: usize,
    reserved: usize,
) -> Result<(), String> {
    // Only the keys are collected; each value is fetched when written. Holding a reference per value would run out of
    // mlua's reference slots on a list of about a million items.
    let mut ints: Vec<i64> = Vec::new();
    let mut strings: Vec<String> = Vec::new();
    // A lower bound of the output: an item takes at least two bytes and an entry its key plus four. The key is
    // counted before it is copied, so a table too large to fit is not collected whole first.
    let room = limit.saturating_sub(out.len()).saturating_sub(reserved);
    let mut least = 0usize;
    for pair in t.pairs::<Value, Value>() {
        let (k, _) = pair.map_err(|e| e.to_string())?;
        least = least.saturating_add(match &k {
            Value::String(s) => s.as_bytes().len().saturating_add(4),
            _ => 2,
        });
        if least > room {
            return Err(format!("over {limit} bytes of JSON"));
        }
        match k {
            Value::Integer(i) => ints.push(i),
            Value::String(s) => strings.push(s.to_str().map_err(|_| "a key is not UTF-8")?.to_string()),
            other => return Err(format!("a {} key", other.type_name())),
        }
    }
    if !ints.is_empty() && !strings.is_empty() {
        return Err("a table mixes list and named keys".into());
    }
    let field = |v: mlua::Result<Value>| v.map_err(|e| e.to_string());
    // An empty table is a list: an empty result set is the common case.
    if strings.is_empty() {
        ints.sort_unstable();
        if ints.iter().enumerate().any(|(n, i)| *i != n as i64 + 1) {
            return Err("a list has holes or does not start at 1".into());
        }
        out.push('[');
        for (n, i) in ints.iter().enumerate() {
            if n > 0 {
                out.push(',');
            }
            let after = reserved + (ints.len() - n - 1) * 2;
            write_value(out, &field(t.raw_get(*i))?, depth + 1, seen, limit, after)?;
        }
        out.push(']');
    } else {
        strings.sort_unstable();
        let mut after = reserved + strings.iter().map(|k| k.len() + 4).sum::<usize>();
        out.push('{');
        for (n, k) in strings.iter().enumerate() {
            after -= k.len() + 4;
            if n > 0 {
                out.push(',');
            }
            write_string(out, k);
            out.push(':');
            write_value(out, &field(t.raw_get(k.as_str()))?, depth + 1, seen, limit, after)?;
        }
        out.push('}');
    }
    Ok(())
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Escaped too: the page may put a string into a <script> or an attribute.
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Decodes `text` of at most `limit` bytes. The outer error is a Lua error to raise (the VM's memory limit); the inner
/// one says why `text` is not JSON this decoder takes.
pub(crate) fn decode(lua: &Lua, text: &[u8], limit: usize) -> mlua::Result<Result<Value, String>> {
    if text.len() > limit {
        return Ok(Err(format!("over {limit} bytes of JSON")));
    }
    let lua_error = RefCell::new(None);
    let mut parser = serde_json::Deserializer::from_slice(text);
    let parsed = LuaSeed {
        lua,
        depth: 0,
        lua_error: &lua_error,
    }
    .deserialize(&mut parser)
    .and_then(|value| parser.end().map(|()| value));
    match (parsed, lua_error.into_inner()) {
        (_, Some(e)) => Err(e),
        (Ok(value), None) => Ok(Ok(value)),
        (Err(e), None) => Ok(Err(e.to_string())),
    }
}

// Builds one Lua value from the parser. A Lua error is kept aside, so the caller raises it instead of reporting bad JSON.
#[derive(Clone, Copy)]
struct LuaSeed<'a> {
    lua: &'a Lua,
    depth: u32,
    lua_error: &'a RefCell<Option<mlua::Error>>,
}

impl LuaSeed<'_> {
    fn lua<T, E: de::Error>(&self, r: mlua::Result<T>) -> Result<T, E> {
        r.map_err(|e| {
            let msg = e.to_string();
            self.lua_error.borrow_mut().get_or_insert(e);
            E::custom(msg)
        })
    }

    fn nested<E: de::Error>(&self) -> Result<Self, E> {
        if self.depth >= MAX_DEPTH {
            return Err(E::custom(format!("nests deeper than {MAX_DEPTH} arrays and objects")));
        }
        Ok(Self {
            depth: self.depth + 1,
            ..*self
        })
    }
}

impl<'de> DeserializeSeed<'de> for LuaSeed<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for LuaSeed<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Nil)
    }

    fn visit_bool<E: de::Error>(self, b: bool) -> Result<Value, E> {
        Ok(Value::Boolean(b))
    }

    fn visit_i64<E: de::Error>(self, i: i64) -> Result<Value, E> {
        Ok(Value::Integer(i))
    }

    // Only a whole number above the integer range comes here; Lua has no wider integer.
    fn visit_u64<E: de::Error>(self, u: u64) -> Result<Value, E> {
        Ok(i64::try_from(u).map_or(Value::Number(u as f64), Value::Integer))
    }

    fn visit_f64<E: de::Error>(self, n: f64) -> Result<Value, E> {
        Ok(Value::Number(n))
    }

    fn visit_str<E: de::Error>(self, s: &str) -> Result<Value, E> {
        self.lua(self.lua.create_string(s)).map(Value::String)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let item = self.nested()?;
        let table = self.lua(self.lua.create_table())?;
        // By index, not by push: a null item leaves its hole and the items after it keep their positions.
        let mut index: i64 = 1;
        while let Some(value) = seq.next_element_seed(item)? {
            self.lua(table.raw_set(index, value))?;
            index += 1;
        }
        Ok(Value::Table(table))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let item = self.nested()?;
        let table = self.lua(self.lua.create_table())?;
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(item)?;
            let key = self.lua(self.lua.create_string(&key))?;
            self.lua(table.raw_set(key, value))?;
        }
        Ok(Value::Table(table))
    }
}
