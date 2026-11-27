//! `dlmp.db`: the resource's storage namespace (ADR 0054). A call queues its request and returns at once; the answer
//! reaches the callback in a later step through `ResourceHost::deliver_storage`. Present only with `[storage]`.

use crate::resource::registry::StorageCall;
use crate::storage::{
    MAX_BATCH, MAX_PARAMS, MAX_PENDING, MAX_SQL_LEN, MAX_VALUE_LEN, Namespace, Reply, Request, Statement,
    Value as DbValue,
};

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    name: &str,
    namespace: Rc<Namespace>,
    registries: &SharedRegistries,
) -> mlua::Result<()> {
    let db = lua.create_table()?;

    let (ns, reg, res_name) = (namespace.clone(), registries.clone(), name.to_string());
    db.set(
        "query",
        lua.create_function(move |lua, (sql, a, b): (String, Value, Value)| {
            let (params, callback) = params_and_callback(a, b)?;
            let callback =
                callback.ok_or_else(|| mlua::Error::RuntimeError("dlmp.db.query needs a callback".into()))?;
            let request = Request::Query(statement(sql, params)?);
            submit(lua, &ns, &reg, id, &res_name, request, Some(callback))
        })?,
    )?;

    let (ns, reg, res_name) = (namespace.clone(), registries.clone(), name.to_string());
    db.set(
        "exec",
        lua.create_function(move |lua, (sql, a, b): (String, Value, Value)| {
            let (params, callback) = params_and_callback(a, b)?;
            let request = Request::Exec(statement(sql, params)?);
            submit(lua, &ns, &reg, id, &res_name, request, callback)
        })?,
    )?;

    let (ns, reg, res_name) = (namespace, registries.clone(), name.to_string());
    db.set(
        "transaction",
        lua.create_function(move |lua, (statements, callback): (Table, Option<Function>)| {
            let count = statements.raw_len();
            if count == 0 || count > MAX_BATCH {
                return Err(mlua::Error::RuntimeError(format!(
                    "a transaction takes 1..{MAX_BATCH} statements, not {count}"
                )));
            }
            let mut batch = Vec::with_capacity(count);
            for i in 1..=count {
                let entry: Table = statements.raw_get(i).map_err(|_| {
                    mlua::Error::RuntimeError(format!("transaction statement {i} must be a {{sql, params?}} table"))
                })?;
                let sql: String = entry.raw_get(1).map_err(|_| {
                    mlua::Error::RuntimeError(format!("transaction statement {i} needs its SQL string first"))
                })?;
                batch.push(statement(sql, entry.raw_get::<Option<Table>>(2)?)?);
            }
            submit(lua, &ns, &reg, id, &res_name, Request::Transaction(batch), callback)
        })?,
    )?;

    dlmp.set("db", db)
}

// `(params?, callback?)`: the parameter table may be left out before the callback.
fn params_and_callback(a: Value, b: Value) -> mlua::Result<(Option<Table>, Option<Function>)> {
    let bad = || mlua::Error::RuntimeError("expected (sql, params?, callback?)".into());
    match (a, b) {
        (Value::Function(f), Value::Nil) => Ok((None, Some(f))),
        (Value::Table(t), Value::Function(f)) => Ok((Some(t), Some(f))),
        (Value::Table(t), Value::Nil) => Ok((Some(t), None)),
        (Value::Nil, Value::Function(f)) => Ok((None, Some(f))),
        (Value::Nil, Value::Nil) => Ok((None, None)),
        _ => Err(bad()),
    }
}

// The parameters are positions 1..n, where `n` is the table's `n` field (`table.pack`) or its highest index, so a nil
// in the middle is NULL.
fn statement(sql: String, params: Option<Table>) -> mlua::Result<Statement> {
    if sql.len() > MAX_SQL_LEN {
        return Err(mlua::Error::RuntimeError(format!("SQL is over {MAX_SQL_LEN} bytes")));
    }
    let Some(params) = params else {
        return Ok(Statement {
            sql,
            params: Vec::new(),
        });
    };
    let mut highest = 0i64;
    let mut declared = None;
    for pair in params.clone().pairs::<Value, Value>() {
        match pair?.0 {
            Value::Integer(i) if i >= 1 => highest = highest.max(i),
            Value::String(s) if s.as_bytes() == b"n" => {
                declared = Some(
                    params
                        .raw_get::<i64>("n")
                        .map_err(|_| mlua::Error::RuntimeError("params.n must be an integer".into()))?,
                );
            }
            _ => {
                return Err(mlua::Error::RuntimeError(
                    "params is a list: keys 1..n and an optional n".into(),
                ));
            }
        }
    }
    let n = declared.unwrap_or(highest);
    if n < highest || n < 0 || n as usize > MAX_PARAMS {
        return Err(mlua::Error::RuntimeError(format!(
            "params.n must cover the list and be at most {MAX_PARAMS}"
        )));
    }
    let mut values = Vec::with_capacity(n as usize);
    for i in 1..=n {
        values.push(value(params.raw_get(i)?, i)?);
    }
    Ok(Statement { sql, params: values })
}

fn value(v: Value, position: i64) -> mlua::Result<DbValue> {
    Ok(match v {
        Value::Nil => DbValue::Null,
        Value::Boolean(b) => DbValue::Bool(b),
        Value::Integer(i) => DbValue::Int(i),
        Value::Number(n) => DbValue::Real(n),
        Value::String(s) => {
            if s.as_bytes().len() > MAX_VALUE_LEN {
                return Err(mlua::Error::RuntimeError(format!(
                    "parameter {position} is over {MAX_VALUE_LEN} bytes"
                )));
            }
            let text = s
                .to_str()
                .map_err(|_| mlua::Error::RuntimeError(format!("parameter {position} is not UTF-8 text")))?;
            DbValue::Text(text.to_string())
        }
        other => {
            return Err(mlua::Error::RuntimeError(format!(
                "parameter {position} must be nil, a boolean, a number or a string, not {}",
                other.type_name()
            )));
        }
    })
}

fn submit(
    lua: &Lua,
    namespace: &Namespace,
    registries: &SharedRegistries,
    resource: ResourceId,
    resource_name: &str,
    request: Request,
    callback: Option<Function>,
) -> mlua::Result<actions::LuaPair> {
    let ticket = {
        let mut reg = registries.borrow_mut();
        let pending = reg.storage_calls.iter().filter(|c| c.resource == resource).count();
        if pending >= MAX_PENDING {
            return fail(lua, &format!("{MAX_PENDING} storage requests are already waiting"));
        }
        reg.next_storage_ticket += 1;
        reg.next_storage_ticket
    };
    if let Err(e) = namespace.submit(ticket, request) {
        return fail(lua, e);
    }
    registries.borrow_mut().storage_calls.push(StorageCall {
        ticket,
        resource,
        resource_name: resource_name.to_string(),
        callback,
    });
    Ok(ok_true())
}

/// The callback arguments of `reply`: rows as a list of `{column = value}`, a change count, `true`, or `nil, err`.
pub(crate) fn reply_args(lua: &Lua, reply: Reply) -> mlua::Result<MultiValue> {
    let first = match reply {
        Reply::Rows(rows) => {
            let list = lua.create_table_with_capacity(rows.rows.len(), 0)?;
            for row in rows.rows {
                let t = lua.create_table_with_capacity(0, rows.columns.len())?;
                for (column, v) in rows.columns.iter().zip(row) {
                    t.raw_set(column.as_str(), lua_value(lua, v)?)?;
                }
                list.raw_push(t)?;
            }
            Value::Table(list)
        }
        Reply::Changes(n) => Value::Integer(n as i64),
        Reply::Committed => Value::Boolean(true),
        Reply::Failed(e) => {
            return Ok(MultiValue::from_vec(vec![
                Value::Nil,
                Value::String(lua.create_string(e)?),
            ]));
        }
    };
    Ok(MultiValue::from_vec(vec![first]))
}

fn lua_value(lua: &Lua, v: DbValue) -> mlua::Result<Value> {
    Ok(match v {
        DbValue::Null => Value::Nil,
        DbValue::Bool(b) => Value::Boolean(b),
        DbValue::Int(i) => Value::Integer(i),
        DbValue::Real(r) => Value::Number(r),
        DbValue::Text(s) => Value::String(lua.create_string(s)?),
        DbValue::Blob(b) => Value::String(lua.create_string(b)?),
    })
}
