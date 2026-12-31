//! `dlmp.hash_password`, `dlmp.verify_password`, `dlmp.verify_legacy_password`, `dlmp.totp_secret`, `dlmp.totp_verify`,
//! `dlmp.seal`, `dlmp.unseal` and `dlmp.random_token`: what a resource that keeps logins needs, so no cryptography is
//! written in Lua. A password job runs on the server's password worker and answers through a callback.

use mlua::{Function, IntoLua, Lua, Table, Value};

use crate::resource::ResourceId;
use crate::resource::actions::{self, fail, ok_true};
use crate::resource::args::req;
use crate::resource::dispatch::{self, SharedDispatch};
use crate::resource::registry::{SecretCall, SharedRegistries};
use crate::secrets::{
    self, LegacyDigest, LegacyHash, MAX_LEGACY_SALT_LEN, MAX_PASSWORD_LEN, MAX_SEALED_TEXT_LEN, MAX_TOKEN_BYTES,
};

/// Password jobs one resource may have waiting.
const MAX_PENDING: usize = 64;
/// Password jobs the auth requests of one address may have waiting: a few addresses cannot fill the worker's queue
/// and keep the other players from signing in.
const MAX_PENDING_PER_ADDRESS: usize = 2;
const UNAVAILABLE: &str = "this server has no secrets key";

// Queues one password job of `resource` and keeps its callback for the answer.
fn submit(
    lua: &Lua,
    registries: &SharedRegistries,
    resource: ResourceId,
    callback: Function,
    queue: impl FnOnce(&secrets::Secrets, u64) -> bool,
) -> mlua::Result<actions::LuaPair> {
    let mut reg = registries.borrow_mut();
    let Some(secrets) = reg.secrets.clone() else {
        return fail(lua, UNAVAILABLE);
    };
    if reg.secret_calls.iter().filter(|c| c.resource == resource).count() >= MAX_PENDING {
        return fail(lua, &format!("{MAX_PENDING} password requests are already waiting"));
    }
    let address = reg.auth_address;
    if address.is_some() && reg.secret_calls.iter().filter(|c| c.address == address).count() >= MAX_PENDING_PER_ADDRESS
    {
        return fail(lua, "this address has too many password requests waiting");
    }
    reg.next_secret_ticket += 1;
    let ticket = reg.next_secret_ticket;
    if !queue(&secrets, ticket) {
        return fail(lua, "the server has too many password requests waiting");
    }
    reg.secret_calls.push(SecretCall {
        ticket,
        resource,
        callback,
        address,
    });
    Ok(ok_true())
}

fn password_ok(password: &mlua::LuaString) -> Option<String> {
    let text = password.to_str().ok()?;
    (1..=MAX_PASSWORD_LEN).contains(&text.len()).then(|| text.to_string())
}

// The stored hash `t` describes. A scheme it does not name, or a salt for a hash that holds its own, is a Lua error.
fn legacy_hash(t: &Table) -> mlua::Result<LegacyHash> {
    let scheme: String = req(t, "scheme")?;
    // Bytes that are not UTF-8 are not of any scheme's form either: they never match, like any other malformed hash.
    let hash: mlua::LuaString = req(t, "hash")?;
    let hash = String::from_utf8_lossy(&hash.as_bytes()).into_owned();
    let salt: Option<mlua::LuaString> = t.get("salt")?;
    let salt_first = crate::resource::args::opt_flag(t, "salt_first")?;
    let algorithm = match scheme.as_str() {
        "bcrypt" if salt.is_some() || salt_first.is_some() => {
            return Err(mlua::Error::runtime("a bcrypt hash holds its own salt"));
        }
        "bcrypt" => return Ok(LegacyHash::Bcrypt(hash)),
        "whirlpool" => LegacyDigest::Whirlpool,
        "sha256" => LegacyDigest::Sha256,
        "md5" => LegacyDigest::Md5,
        other => return Err(mlua::Error::runtime(format!("unknown password scheme {other:?}"))),
    };
    if salt_first.is_some() && salt.is_none() {
        return Err(mlua::Error::runtime("salt_first needs a salt"));
    }
    Ok(LegacyHash::Digest {
        algorithm,
        hex: hash,
        salt: salt.map(|salt| salt.as_bytes().to_vec()).unwrap_or_default(),
        salt_first: salt_first.unwrap_or(false),
    })
}

pub(crate) fn install(
    lua: &Lua,
    dlmp: &Table,
    resource: ResourceId,
    name: &str,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    const BAD_PASSWORD: &str = "a password is 1..256 bytes of text";

    // dlmp.hash_password(password, fn(hash)): the Argon2id hash to store, or nil when it could not be made.
    let reg = registries.clone();
    dlmp.set(
        "hash_password",
        lua.create_function(move |lua, (password, callback): (mlua::LuaString, Function)| {
            let Some(password) = password_ok(&password) else {
                return fail(lua, BAD_PASSWORD);
            };
            submit(lua, &reg, resource, callback, |s, ticket| s.hash(ticket, password))
        })?,
    )?;

    // dlmp.verify_password(password, hash, fn(matches)): whether `password` is the one `hash` was made of.
    let reg = registries.clone();
    dlmp.set(
        "verify_password",
        lua.create_function(
            move |lua, (password, hash, callback): (mlua::LuaString, String, Function)| {
                let Some(password) = password_ok(&password) else {
                    return fail(lua, BAD_PASSWORD);
                };
                submit(lua, &reg, resource, callback, |s, ticket| {
                    s.verify(ticket, password, hash)
                })
            },
        )?,
    )?;

    // dlmp.verify_legacy_password(password, legacy, fn(matches)): whether `password` is the one another server's stored
    // hash was made of. The password is bytes, not text: an old server hashed the bytes of its own code page.
    let reg = registries.clone();
    dlmp.set(
        "verify_legacy_password",
        lua.create_function(
            move |lua, (password, legacy, callback): (mlua::LuaString, Table, Function)| {
                let hash = legacy_hash(&legacy)?;
                let password = password.as_bytes().to_vec();
                if !(1..=MAX_PASSWORD_LEN).contains(&password.len()) {
                    return fail(lua, "a password is 1..256 bytes");
                }
                if let LegacyHash::Digest { salt, .. } = &hash
                    && salt.len() > MAX_LEGACY_SALT_LEN
                {
                    return fail(lua, "a salt is at most 256 bytes");
                }
                submit(lua, &reg, resource, callback, |s, ticket| {
                    s.verify_legacy(ticket, password, hash)
                })
            },
        )?,
    )?;

    // dlmp.totp_secret(): a new secret for an authenticator app, in Base32.
    dlmp.set(
        "totp_secret",
        lua.create_function(|lua, ()| match secrets::totp_secret() {
            Some(secret) => Ok((secret.into_lua(lua)?, Value::Nil)),
            None => fail(lua, "no OS randomness"),
        })?,
    )?;

    // dlmp.totp_verify(secret, code, after_step): the 30-second step `code` belongs to, or nil. Pass the step of the
    // last accepted code as `after_step`, and a code is taken once.
    let ctx = dispatch.clone();
    dlmp.set(
        "totp_verify",
        lua.create_function(move |_, (secret, code, after_step): (String, String, Option<u64>)| {
            let now = dispatch::read(&ctx, |api| api.unix_now())?;
            Ok(secrets::totp_verify(&secret, &code, now, after_step))
        })?,
    )?;

    // dlmp.seal(text): `text` encrypted with the server's secrets key for this resource alone, as a string to store.
    let reg = registries.clone();
    let scope = name.to_string();
    dlmp.set(
        "seal",
        lua.create_function(move |lua, text: mlua::LuaString| {
            let Some(secrets) = reg.borrow().secrets.clone() else {
                return fail(lua, UNAVAILABLE);
            };
            let bytes = text.as_bytes();
            if bytes.len() > MAX_SEALED_TEXT_LEN {
                return fail(lua, "the text is at most 4096 bytes");
            }
            match secrets.seal(&scope, &bytes) {
                Some(sealed) => Ok((sealed.into_lua(lua)?, Value::Nil)),
                None => fail(lua, "no OS randomness"),
            }
        })?,
    )?;

    // dlmp.unseal(sealed): what `dlmp.seal` of this resource encrypted on this server, or nil.
    let reg = registries.clone();
    let scope = name.to_string();
    dlmp.set(
        "unseal",
        lua.create_function(move |lua, sealed: String| {
            let secrets = reg.borrow().secrets.clone();
            match secrets.and_then(|s| s.open(&scope, &sealed)) {
                Some(text) => Ok(Value::String(lua.create_string(&text)?)),
                None => Ok(Value::Nil),
            }
        })?,
    )?;

    // dlmp.random_token(bytes): that many random bytes as hex, 16 by default.
    dlmp.set(
        "random_token",
        lua.create_function(|lua, bytes: Option<usize>| {
            let bytes = bytes.unwrap_or(16);
            if !(1..=MAX_TOKEN_BYTES).contains(&bytes) {
                return fail(lua, "a token is 1..64 bytes");
            }
            match secrets::random_token(bytes) {
                Some(token) => Ok((token.into_lua(lua)?, Value::Nil)),
                None => fail(lua, "no OS randomness"),
            }
        })?,
    )?;
    Ok(())
}
