//! `dlmp.base64_encode`, `dlmp.base64_decode`, `dlmp.url_encode`, `dlmp.sha256` and `dlmp.hmac_sha256`: what an HTTP
//! client builds requests and reads responses with. Each reads at most `MAX_INPUT_LEN` bytes once, so the time is linear
//! in the input.

use hmac::{Hmac, Mac};
use mlua::{Lua, Table, Value};
use sha2::{Digest, Sha256};

use super::actions::{self, LuaPair};

/// Bytes one argument may have: a whole `dlmp.http` response body goes through.
pub(crate) const MAX_INPUT_LEN: usize = crate::fetch::MAX_RESPONSE_BODY;

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL_SAFE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Installs the functions on `dlmp`. None reaches the session, so all work at load time.
pub(crate) fn install(lua: &Lua, dlmp: &Table) -> mlua::Result<()> {
    // dlmp.base64_encode(bytes, url?) -> text | nil, err
    dlmp.set(
        "base64_encode",
        lua.create_function(|lua, (bytes, url): (Value, Value)| -> mlua::Result<LuaPair> {
            let bytes = string_arg("dlmp.base64_encode", "bytes", &bytes)?;
            let url = flag_arg("dlmp.base64_encode", "url", &url)?;
            let bytes = bytes.as_bytes();
            if let Err(e) = within_limit("the input", &bytes) {
                return actions::fail(lua, &e);
            }
            Ok((
                Value::String(lua.create_string(base64_encode(&bytes, url))?),
                Value::Nil,
            ))
        })?,
    )?;

    // dlmp.base64_decode(text, url?) -> bytes | nil, err
    dlmp.set(
        "base64_decode",
        lua.create_function(|lua, (text, url): (Value, Value)| -> mlua::Result<LuaPair> {
            let text = string_arg("dlmp.base64_decode", "text", &text)?;
            let url = flag_arg("dlmp.base64_decode", "url", &url)?;
            let text = text.as_bytes();
            match within_limit("the text", &text).and_then(|()| base64_decode(&text, url)) {
                Ok(bytes) => Ok((Value::String(lua.create_string(bytes)?), Value::Nil)),
                Err(e) => actions::fail(lua, &e),
            }
        })?,
    )?;

    // dlmp.url_encode(text) -> text | nil, err
    dlmp.set(
        "url_encode",
        lua.create_function(|lua, text: Value| -> mlua::Result<LuaPair> {
            let text = string_arg("dlmp.url_encode", "text", &text)?;
            let text = text.as_bytes();
            if let Err(e) = within_limit("the text", &text) {
                return actions::fail(lua, &e);
            }
            Ok((Value::String(lua.create_string(url_encode(&text))?), Value::Nil))
        })?,
    )?;

    // dlmp.sha256(bytes, raw?) -> hex | 32 bytes | nil, err
    dlmp.set(
        "sha256",
        lua.create_function(|lua, (bytes, raw): (Value, Value)| -> mlua::Result<LuaPair> {
            let bytes = string_arg("dlmp.sha256", "bytes", &bytes)?;
            let raw = flag_arg("dlmp.sha256", "raw", &raw)?;
            let bytes = bytes.as_bytes();
            if let Err(e) = within_limit("the input", &bytes) {
                return actions::fail(lua, &e);
            }
            digest(lua, &Sha256::digest(&bytes), raw)
        })?,
    )?;

    // dlmp.hmac_sha256(key, bytes, raw?) -> hex | 32 bytes | nil, err
    dlmp.set(
        "hmac_sha256",
        lua.create_function(
            |lua, (key, bytes, raw): (Value, Value, Value)| -> mlua::Result<LuaPair> {
                let key = string_arg("dlmp.hmac_sha256", "key", &key)?;
                let bytes = string_arg("dlmp.hmac_sha256", "bytes", &bytes)?;
                let raw = flag_arg("dlmp.hmac_sha256", "raw", &raw)?;
                let (key, bytes) = (key.as_bytes(), bytes.as_bytes());
                if let Err(e) = within_limit("the key", &key).and_then(|()| within_limit("the input", &bytes)) {
                    return actions::fail(lua, &e);
                }
                // HMAC takes a key of any length; the error type exists for MACs that do not.
                let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(&key) else {
                    return actions::fail(lua, "the key is not usable for HMAC");
                };
                mac.update(&bytes);
                digest(lua, &mac.finalize().into_bytes(), raw)
            },
        )?,
    )?;
    Ok(())
}

// A strict string argument: `LuaString` would coerce a number to its text, and a non-string must raise.
fn string_arg(function: &str, name: &str, value: &Value) -> mlua::Result<mlua::LuaString> {
    match value {
        Value::String(s) => Ok(s.clone()),
        other => Err(mlua::Error::RuntimeError(format!(
            "{function}: {name} must be a string, not {}",
            a(other.type_name())
        ))),
    }
}

// An optional boolean: `bool` would take any value as true.
fn flag_arg(function: &str, name: &str, value: &Value) -> mlua::Result<bool> {
    match value {
        Value::Nil => Ok(false),
        Value::Boolean(b) => Ok(*b),
        other => Err(mlua::Error::RuntimeError(format!(
            "{function}: {name} must be a boolean, not {}",
            a(other.type_name())
        ))),
    }
}

// "nil", "an integer", "a table".
fn a(type_name: &str) -> String {
    match type_name {
        "nil" => type_name.to_string(),
        _ if type_name.starts_with(['a', 'e', 'i', 'o', 'u']) => format!("an {type_name}"),
        _ => format!("a {type_name}"),
    }
}

fn within_limit(what: &str, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_INPUT_LEN {
        return Err(format!("{what} is over {} MiB", MAX_INPUT_LEN / (1024 * 1024)));
    }
    Ok(())
}

fn digest(lua: &Lua, hash: &[u8], raw: bool) -> mlua::Result<LuaPair> {
    let text = if raw {
        lua.create_string(hash)?
    } else {
        lua.create_string(hex(hash))?
    };
    Ok((Value::String(text), Value::Nil))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    out
}

/// RFC 4648 §4 with `=` padding, or §5 (URL-safe) without it.
pub(crate) fn base64_encode(bytes: &[u8], url: bool) -> String {
    let alphabet = if url { URL_SAFE } else { STANDARD };
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (u32::from(b) << (16 - 8 * i)));
        // A chunk of k bytes carries k + 1 characters of data.
        for i in 0..=chunk.len() {
            out.push(char::from(alphabet[((n >> (18 - 6 * i)) & 0x3f) as usize]));
        }
        if !url {
            for _ in chunk.len()..3 {
                out.push('=');
            }
        }
    }
    out
}

/// The inverse of `base64_encode` in the same mode, strictly: the other alphabet, whitespace, missing or extra
/// padding and bits set past the last byte are errors, so every byte string has one text.
pub(crate) fn base64_decode(text: &[u8], url: bool) -> Result<Vec<u8>, String> {
    let data = if url {
        if text.len() % 4 == 1 {
            return Err("the base64 text ends in a lone character".into());
        }
        text
    } else {
        if !text.len().is_multiple_of(4) {
            return Err("standard base64 is padded with '=' to a multiple of 4 characters".into());
        }
        let padding = text.iter().rev().take_while(|&&c| c == b'=').count();
        if padding > 2 {
            return Err("the base64 text has more than two '='".into());
        }
        &text[..text.len() - padding]
    };
    let mut out = Vec::with_capacity(data.len() / 4 * 3 + 2);
    for (index, chunk) in data.chunks(4).enumerate() {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            let Some(value) = sextet(c, url) else {
                let at = index * 4 + i + 1;
                return Err(if c == b'=' && url {
                    format!("'=' at byte {at}: URL-safe base64 has no padding")
                } else {
                    format!("invalid base64 character at byte {at}")
                });
            };
            n |= u32::from(value) << (18 - 6 * i);
        }
        let bytes = chunk.len() - 1;
        if n & (0x00ff_ffff >> (8 * bytes)) != 0 {
            return Err("the base64 text has bits set past its last byte".into());
        }
        out.extend_from_slice(&n.to_be_bytes()[1..=bytes]);
    }
    Ok(out)
}

fn sextet(c: u8, url: bool) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' if !url => Some(62),
        b'/' if !url => Some(63),
        b'-' if url => Some(62),
        b'_' if url => Some(63),
        _ => None,
    }
}

/// RFC 3986 percent-encoding of one query or path component: the unreserved characters stay, every other byte is
/// `%XX` with uppercase hex, so `/`, `?`, `&`, `=`, `+` and space are all encoded.
pub(crate) fn url_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(char::from(DIGITS[usize::from(b >> 4)]));
            out.push(char::from(DIGITS[usize::from(b & 0x0f)]));
        }
    }
    out
}
