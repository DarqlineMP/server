//! Cross-VM value marshalling for resource exports.
//!
//! Lua values belong to the VM that made them and cannot be handed to another
//! VM directly. An export call therefore copies its arguments out of the caller
//! VM into an owned, VM-agnostic intermediate and rebuilds them in the callee VM
//! (and the return values back again).
//!
//! Only plain data crosses: nil, boolean, integer, number, string and nested
//! tables of the same. Functions, userdata, threads and cyclic tables are
//! rejected with a Lua error — they have no meaning in another VM.
//!
//! The copy lives outside every VM's memory limit, and a table that several
//! fields share is copied once per field, so a copy is bounded by its size.

use std::os::raw::c_void;

use mlua::{Lua, MultiValue, Value};

/// Table nesting cap while marshalling. Deep enough for real payloads, shallow
/// enough to bound the copy; a struct that hits it is almost certainly cyclic.
const MAX_DEPTH: u32 = 16;

/// The most one copy of values may weigh, counted as `VALUE_COST` bytes per value and key plus the bytes of every string:
/// well inside the 256 MiB of the VM that rebuilds it.
pub(crate) const MAX_COPY_BYTES: usize = 64 * 1024 * 1024;
const VALUE_COST: usize = 16;

/// A Lua value copied out of its VM: plain data only.
#[derive(Debug, Clone)]
pub(crate) enum Owned {
    Nil,
    Bool(bool),
    Int(i64),
    Num(f64),
    /// Lua strings are byte strings, not necessarily UTF-8.
    Str(Vec<u8>),
    /// Key/value pairs in iteration order; keys are scalars (Bool/Int/Num/Str).
    Table(Vec<(Owned, Owned)>),
}

/// Copies a whole argument/return list out of its source VM.
pub(crate) fn to_owned_multi(values: MultiValue) -> mlua::Result<Vec<Owned>> {
    let mut left = MAX_COPY_BYTES;
    values
        .into_iter()
        .map(|v| to_owned(&v, 0, &mut Vec::new(), &mut left))
        .collect()
}

/// Rebuilds an owned list inside `lua`.
/// What `values` weighed as they were copied, by the measure of `MAX_COPY_BYTES`.
pub(crate) fn weight(values: &[Owned]) -> usize {
    fn one(value: &Owned) -> usize {
        VALUE_COST
            + match value {
                Owned::Str(bytes) => bytes.len(),
                Owned::Table(pairs) => pairs.iter().map(|(k, v)| one(k) + one(v)).sum(),
                _ => 0,
            }
    }
    values.iter().map(one).sum()
}

pub(crate) fn into_multi(lua: &Lua, owned: &[Owned]) -> mlua::Result<MultiValue> {
    owned.iter().map(|o| into_value(lua, o)).collect()
}

fn to_owned(value: &Value, depth: u32, seen: &mut Vec<*const c_void>, left: &mut usize) -> mlua::Result<Owned> {
    let weight = VALUE_COST
        + match value {
            Value::String(s) => s.as_bytes().len(),
            _ => 0,
        };
    *left = left.checked_sub(weight).ok_or_else(|| {
        mlua::Error::RuntimeError(format!(
            "export value weighs more than {} MiB once copied (a table shared by several fields is copied for each)",
            MAX_COPY_BYTES / (1024 * 1024)
        ))
    })?;
    match value {
        Value::Nil => Ok(Owned::Nil),
        Value::Boolean(b) => Ok(Owned::Bool(*b)),
        Value::Integer(i) => Ok(Owned::Int(*i)),
        Value::Number(n) => Ok(Owned::Num(*n)),
        Value::String(s) => Ok(Owned::Str(s.as_bytes().to_vec())),
        Value::Table(t) => {
            if depth >= MAX_DEPTH {
                return Err(mlua::Error::RuntimeError(format!(
                    "export value nests deeper than {MAX_DEPTH} table levels"
                )));
            }
            let ptr = value.to_pointer();
            if seen.contains(&ptr) {
                return Err(mlua::Error::RuntimeError("export value contains a cyclic table".into()));
            }
            seen.push(ptr);
            let mut pairs = Vec::new();
            for kv in t.clone().pairs::<Value, Value>() {
                let (k, v) = kv?;
                let key = to_owned(&k, depth + 1, seen, left)?;
                if !is_scalar_key(&key) {
                    return Err(mlua::Error::RuntimeError(
                        "export table keys must be scalars (boolean/number/string)".into(),
                    ));
                }
                pairs.push((key, to_owned(&v, depth + 1, seen, left)?));
            }
            seen.pop();
            Ok(Owned::Table(pairs))
        }
        other => Err(mlua::Error::RuntimeError(format!(
            "export values must be plain data; got {}",
            other.type_name()
        ))),
    }
}

fn into_value(lua: &Lua, owned: &Owned) -> mlua::Result<Value> {
    match owned {
        Owned::Nil => Ok(Value::Nil),
        Owned::Bool(b) => Ok(Value::Boolean(*b)),
        Owned::Int(i) => Ok(Value::Integer(*i)),
        Owned::Num(n) => Ok(Value::Number(*n)),
        Owned::Str(bytes) => Ok(Value::String(lua.create_string(bytes)?)),
        Owned::Table(pairs) => {
            let t = lua.create_table()?;
            for (k, v) in pairs {
                t.set(into_value(lua, k)?, into_value(lua, v)?)?;
            }
            Ok(Value::Table(t))
        }
    }
}

fn is_scalar_key(key: &Owned) -> bool {
    matches!(key, Owned::Bool(_) | Owned::Int(_) | Owned::Num(_) | Owned::Str(_))
}
