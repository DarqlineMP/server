//! `dlmp.http`: HTTPS requests of the resource (ADR 0076). A call starts its request and returns at once; the response
//! reaches the callback, or resumes the task of `request_await` (ADR 0068), in a later step through
//! `ResourceHost::deliver_http`. A stop aborts the resource's requests.

use crate::fetch::{MAX_HEADER_LEN, MAX_HEADERS, MAX_PENDING, MAX_REQUEST_BODY, MAX_URL_LEN, Request, Response};
use crate::resource::registry::HttpCall;

use super::*;

const UNAVAILABLE: &str = "this server makes no HTTP requests";
const FIELDS: [&str; 5] = ["url", "method", "headers", "body", "timeout"];

pub(super) fn install(lua: &Lua, dlmp: &Table, owner: &tasks::Owner, awaiting: &Function) -> mlua::Result<()> {
    let http = lua.create_table()?;
    let o = owner.clone();
    http.set(
        "request",
        lua.create_function(move |lua, (request, callback): (Table, Option<Function>)| {
            match submit(&o, request_of(&request)?, callback) {
                Ok(_) => Ok(ok_true()),
                Err(e) => fail(lua, &e),
            }
        })?,
    )?;
    // A task suspends on the ticket the submit returns (ADR 0068).
    let o = owner.clone();
    let submit_awaited = lua.create_function(move |lua, request: Table| {
        let request = request_of(&request)?;
        // A task past its deadline starts nothing more; it fails here, where its stack still shows why, also when the
        // deadline passed while the request was being built.
        if o.watchdog.expired() {
            return Err(mlua::Error::RuntimeError(dispatch::TIME_LIMIT_ERROR.into()));
        }
        match submit(&o, request, None) {
            Ok(ticket) => Ok((Value::Integer(ticket as i64), Value::Nil)),
            Err(e) => fail(lua, &e),
        }
    })?;
    http.set(
        "request_await",
        awaiting.call::<Function>(("dlmp.http.request_await", submit_awaited))?,
    )?;
    dlmp.set("http", http)
}

// The request table `{url, method?, headers?, body?, timeout?}`; anything malformed raises. Sizes are checked before a
// string is copied out of Lua: one long string held by many fields would otherwise be copied past the VM's memory limit.
fn request_of(t: &Table) -> mlua::Result<Request> {
    let raise = |m: String| mlua::Error::RuntimeError(m);
    for pair in t.pairs::<Value, Value>() {
        let (key, _) = pair?;
        let known = match &key {
            Value::String(s) => FIELDS.iter().any(|f| s.as_bytes() == f.as_bytes()),
            _ => false,
        };
        if !known {
            return Err(raise(format!(
                "unknown request field {}; a request has url, method, headers, body and timeout",
                key.to_string().unwrap_or_else(|_| key.type_name().to_string())
            )));
        }
    }
    let url = match t.raw_get::<Value>("url")? {
        Value::String(s) if s.as_bytes().len() > MAX_URL_LEN => {
            return Err(raise(format!("the URL is over {MAX_URL_LEN} bytes")));
        }
        Value::String(s) => s.to_str()?.to_string(),
        _ => return Err(raise("the request needs a url string".into())),
    };
    let method = match t.raw_get::<Value>("method")? {
        Value::Nil => "GET".to_string(),
        Value::String(s) => s.to_str()?.to_string(),
        _ => return Err(raise("method must be a string".into())),
    };
    let mut headers = Vec::new();
    match t.raw_get::<Value>("headers")? {
        Value::Nil => {}
        Value::Table(list) => {
            for pair in list.pairs::<Value, Value>() {
                let (Value::String(name), Value::String(value)) = pair? else {
                    return Err(raise("headers maps names to string values".into()));
                };
                if headers.len() == MAX_HEADERS {
                    return Err(raise(format!("a request takes at most {MAX_HEADERS} headers")));
                }
                if name.as_bytes().len() + value.as_bytes().len() > MAX_HEADER_LEN {
                    return Err(raise(format!("a header is over {MAX_HEADER_LEN} bytes")));
                }
                headers.push((name.to_str()?.to_string(), value.to_str()?.to_string()));
            }
        }
        _ => return Err(raise("headers must be a table".into())),
    }
    let body = match t.raw_get::<Value>("body")? {
        Value::Nil => Vec::new(),
        Value::String(s) if s.as_bytes().len() > MAX_REQUEST_BODY => {
            return Err(raise(format!("the body is over {} KiB", MAX_REQUEST_BODY / 1024)));
        }
        Value::String(s) => s.as_bytes().to_vec(),
        _ => return Err(raise("body must be a string".into())),
    };
    let timeout = match t.raw_get::<Value>("timeout")? {
        Value::Nil => None,
        Value::Integer(i) => Some(i as f64),
        Value::Number(n) => Some(n),
        _ => return Err(raise("timeout must be a number of seconds".into())),
    };
    Request::new(&method, &url, headers, body, timeout).map_err(raise)
}

// Starts `request` for `callback`, None for a task's request or one nobody waits for; its ticket, or why not.
fn submit(owner: &tasks::Owner, request: Request, callback: Option<Function>) -> Result<u64, String> {
    let mut reg = owner.registries.borrow_mut();
    let Some(fetcher) = reg.http.clone() else {
        return Err(UNAVAILABLE.into());
    };
    if reg.http_calls.iter().filter(|c| c.resource == owner.resource).count() >= MAX_PENDING {
        return Err(format!("{MAX_PENDING} HTTP requests are already waiting"));
    }
    reg.next_ticket += 1;
    let ticket = reg.next_ticket;
    let host = request.host_text();
    let abort = fetcher.submit(ticket, request);
    reg.http_calls.push(HttpCall {
        ticket,
        resource: owner.resource,
        resource_name: owner.name.clone(),
        host,
        callback,
        abort,
    });
    Ok(ticket)
}

/// The callback arguments of an answer: `{status, headers, body}`, or `nil, err`.
pub(crate) fn reply_args(lua: &Lua, result: Result<Response, String>) -> mlua::Result<MultiValue> {
    let response = match result {
        Ok(response) => response,
        Err(e) => {
            return Ok(MultiValue::from_vec(vec![
                Value::Nil,
                Value::String(lua.create_string(e)?),
            ]));
        }
    };
    let headers = lua.create_table_with_capacity(0, response.headers.len())?;
    for (name, value) in response.headers {
        headers.raw_set(name, lua.create_string(value)?)?;
    }
    let t = lua.create_table_with_capacity(0, 3)?;
    t.raw_set("status", response.status)?;
    t.raw_set("headers", headers)?;
    t.raw_set("body", lua.create_string(response.body)?)?;
    Ok(MultiValue::from_vec(vec![Value::Table(t)]))
}
