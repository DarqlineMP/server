//! Lua plain data -> JSON for view snapshots. Deterministic (object keys sorted) and bounded: a value over the size cap
//! or nesting cap, a non-finite number, a non-UTF-8 string, a mixed table or a function / userdata is a Lua error.

use std::fmt::Write;
use std::os::raw::c_void;

use mlua::{Table, Value};

const MAX_DEPTH: u32 = 32;

/// Encodes `value`; `limit` caps the output length in bytes.
pub(crate) fn encode(value: &Value, limit: usize) -> mlua::Result<String> {
    let mut out = String::new();
    write_value(&mut out, value, 0, &mut Vec::new(), limit)?;
    Ok(out)
}

fn error(msg: impl Into<String>) -> mlua::Error {
    mlua::Error::RuntimeError(format!("view snapshot: {}", msg.into()))
}

fn check_len(out: &str, limit: usize) -> mlua::Result<()> {
    if out.len() > limit {
        return Err(error(format!("over {limit} bytes of JSON")));
    }
    Ok(())
}

fn write_value(
    out: &mut String,
    value: &Value,
    depth: u32,
    seen: &mut Vec<*const c_void>,
    limit: usize,
) -> mlua::Result<()> {
    match value {
        Value::Nil => out.push_str("null"),
        Value::Boolean(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Integer(i) => {
            let _ = write!(out, "{i}");
        }
        Value::Number(n) => {
            if !n.is_finite() {
                return Err(error("a number is NaN or infinite"));
            }
            // An integral float prints as an integer, as JSON has one number type.
            if n.fract() == 0.0 && n.abs() < 1e15 {
                let _ = write!(out, "{}", *n as i64);
            } else {
                let _ = write!(out, "{n}");
            }
        }
        Value::String(s) => {
            let text = s.to_str().map_err(|_| error("a string is not UTF-8"))?;
            write_string(out, &text);
        }
        Value::Table(t) => {
            if depth >= MAX_DEPTH {
                return Err(error(format!("nests deeper than {MAX_DEPTH} tables")));
            }
            let ptr = value.to_pointer();
            if seen.contains(&ptr) {
                return Err(error("a table contains itself"));
            }
            seen.push(ptr);
            write_table(out, t, depth, seen, limit)?;
            seen.pop();
        }
        _ => return Err(error(format!("a {} is not plain data", value.type_name()))),
    }
    check_len(out, limit)
}

fn write_table(
    out: &mut String,
    t: &Table,
    depth: u32,
    seen: &mut Vec<*const c_void>,
    limit: usize,
) -> mlua::Result<()> {
    let mut ints: Vec<(i64, Value)> = Vec::new();
    let mut strings: Vec<(String, Value)> = Vec::new();
    for pair in t.pairs::<Value, Value>() {
        let (k, v) = pair?;
        match k {
            Value::Integer(i) => ints.push((i, v)),
            Value::String(s) => strings.push((s.to_str().map_err(|_| error("a key is not UTF-8"))?.to_string(), v)),
            other => return Err(error(format!("a {} key", other.type_name()))),
        }
    }
    if !ints.is_empty() && !strings.is_empty() {
        return Err(error("a table mixes list and named keys"));
    }
    // An empty table is a list: an empty result set is the common case.
    if strings.is_empty() {
        ints.sort_by_key(|(i, _)| *i);
        if ints.iter().enumerate().any(|(n, (i, _))| *i != n as i64 + 1) {
            return Err(error("a list has holes or does not start at 1"));
        }
        out.push('[');
        for (n, (_, v)) in ints.iter().enumerate() {
            if n > 0 {
                out.push(',');
            }
            write_value(out, v, depth + 1, seen, limit)?;
        }
        out.push(']');
    } else {
        strings.sort_by(|a, b| a.0.cmp(&b.0));
        out.push('{');
        for (n, (k, v)) in strings.iter().enumerate() {
            if n > 0 {
                out.push(',');
            }
            write_string(out, k);
            out.push(':');
            write_value(out, v, depth + 1, seen, limit)?;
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
