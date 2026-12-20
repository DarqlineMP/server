//! Roles and rights in Lua (ADR 0132): `dlmp.issuer()`, `dlmp.roles()`, `dlmp.role_assignments()`, `dlmp.audit()`, the
//! `audit` entry, and the checks the player and issuer handles share. Rights apply to people: no function here changes a
//! role without an issuer.

use mlua::{AnyUserData, IntoLua, Lua, MetaMethod, Table, UserData, UserDataMethods, Value};

use crate::resource::ResourceId;
use crate::resource::actions::{self, LuaPair, fail, ok_true};
use crate::resource::dispatch::{self, SharedDispatch};
use crate::resource::handles::{LuaPlayer, PlayerArg, player_arg};
use crate::resource::json;
use crate::resource::registry::{IssuerBinding, SharedRegistries};
use crate::roles::{ISSUER_LIFETIME, MAX_AUDIT_DATA, Right, RoleError, account_key_ok, parse_right, right_name_ok};
use crate::sdk::{AuditEntry, Issuer, RoleChange, RoleTarget};

/// What the role checks of a VM read: the running resources' declared rights.
struct RoleScope {
    registries: SharedRegistries,
}

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    name: &str,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    lua.set_app_data(RoleScope {
        registries: registries.clone(),
    });

    // dlmp.issuer(): the person behind the request this resource handles now, in its handler and the tasks the handler
    // started, for ISSUER_LIFETIME after the request and while the person is there; nil elsewhere.
    let reg = registries.clone();
    let ctx = dispatch.clone();
    dlmp.set(
        "issuer",
        lua.create_function(move |lua, ()| {
            let binding = match &reg.borrow().issuer_binding {
                Some((resource, binding)) if *resource == id => binding.clone(),
                _ => return Ok(Value::Nil),
            };
            if !fresh(&ctx, &binding) || !dispatch::read(&ctx, |api| api.issuer_present(&binding.issuer))? {
                return Ok(Value::Nil);
            }
            LuaIssuer {
                resource: id,
                binding,
                registries: reg.clone(),
                ctx: ctx.clone(),
            }
            .into_lua(lua)
        })?,
    )?;

    // dlmp.roles(): the role definitions, with the rights, grants and `confirm` that `includes` adds.
    let ctx = dispatch.clone();
    dlmp.set(
        "roles",
        lua.create_function(move |lua, ()| {
            let roles = dispatch::read(&ctx, |api| api.role_definitions())?;
            let list = lua.create_table()?;
            for role in roles {
                let t = lua.create_table()?;
                t.set("name", role.name)?;
                t.set("rank", role.rank)?;
                t.set("rights", lua.create_sequence_from(role.rights)?)?;
                t.set("grants", lua.create_sequence_from(role.grants)?)?;
                t.set("confirm", role.confirm)?;
                list.push(t)?;
            }
            Ok(list)
        })?,
    )?;

    // dlmp.role_assignments([account]): who holds which role, offline accounts included, with the end, who gave it, when
    // and why.
    let ctx = dispatch.clone();
    dlmp.set(
        "role_assignments",
        lua.create_function(move |lua, account: Option<String>| {
            if let Some(key) = &account
                && !account_key_ok(key)
            {
                return Err(mlua::Error::RuntimeError(format!("'{key}' is not an account key")));
            }
            let assignments = dispatch::read(&ctx, |api| api.role_assignments(account.as_deref()))?;
            let list = lua.create_table()?;
            for a in assignments {
                let t = lua.create_table()?;
                t.set("account", a.account)?;
                t.set("role", a.role)?;
                t.set("ends_at", a.ends_at)?;
                t.set("given_by", a.given_by)?;
                t.set("given_at", a.given_at)?;
                t.set("reason", a.reason)?;
                list.push(t)?;
            }
            Ok(list)
        })?,
    )?;

    // dlmp.audit(action, { issuer?, target?, reason?, data? }) -> true | nil, err: the entry "<resource>:<action>" in the
    // name of a working issuer, or of this resource without one.
    let ctx = dispatch.clone();
    let resource = name.to_string();
    dlmp.set(
        "audit",
        lua.create_function(move |lua, (action, opts): (String, Option<Table>)| -> mlua::Result<LuaPair> {
            if !right_name_ok(&action) {
                return Err(mlua::Error::RuntimeError(format!(
                    "'{action}': an audit action is named [a-z0-9_], 1..32 bytes; the entry names it \"{resource}:<action>\""
                )));
            }
            let opts = match opts {
                Some(t) => t,
                None => lua.create_table()?,
            };
            let issuer = match opts.get::<Value>("issuer")? {
                Value::Nil => None,
                Value::UserData(ud) => Some(issuer_arg(&ud)?),
                other => {
                    return Err(mlua::Error::RuntimeError(format!(
                        "opts.issuer must be an issuer, not a {}",
                        other.type_name()
                    )));
                }
            };
            let target = match opts.get::<Value>("target")? {
                Value::Nil => None,
                target => Some(role_target(&target)?),
            };
            let reason = match reason_arg(Some(&opts))? {
                Ok(reason) => reason,
                Err(e) => return fail(lua, &e.to_string()),
            };
            let data = match opts.get::<Value>("data")? {
                Value::Nil => None,
                data => match json::encode(&data, MAX_AUDIT_DATA) {
                    Ok(text) => Some(text),
                    Err(e) => return fail(lua, &format!("data: {e}")),
                },
            };
            let result = dispatch::access_deferred(&ctx, |api, _| {
                api.audit_resource(&resource, &action, issuer.as_ref(), target.as_ref(), &reason, data)
            })?;
            match result {
                Ok(()) => Ok(ok_true()),
                Err(e) => fail(lua, &e.to_string()),
            }
        })?,
    )?;
    Ok(())
}

/// The entry `audit` passes, as plain data: `time`, `action`, `issuer` (`kind`, `name`, `account`, `id`), `target`
/// (`account`, `name`, `id`), `reason`, and `role`, `ends_at`, `before` and `after` for a role change or `data` for a
/// resource's entry.
pub(crate) fn audit_table(lua: &Lua, entry: &AuditEntry) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("time", entry.time)?;
    t.set("action", entry.action.as_str())?;
    let issuer = lua.create_table()?;
    issuer.set("kind", entry.issuer.kind)?;
    issuer.set("name", entry.issuer.name.as_str())?;
    issuer.set("account", entry.issuer.account.as_deref())?;
    issuer.set("id", entry.issuer.player.map(|p| p.0))?;
    t.set("issuer", issuer)?;
    if let Some(target) = &entry.target {
        let tt = lua.create_table()?;
        tt.set("account", target.account.as_deref())?;
        tt.set("name", target.name.as_deref())?;
        tt.set("id", target.player.map(|p| p.0))?;
        t.set("target", tt)?;
    }
    t.set("reason", entry.reason.as_str())?;
    if let Some(role) = &entry.role {
        t.set("role", role.role.as_str())?;
        t.set("ends_at", role.ends_at)?;
        t.set(
            "before",
            lua.create_sequence_from(role.before.iter().map(String::as_str))?,
        )?;
        t.set(
            "after",
            lua.create_sequence_from(role.after.iter().map(String::as_str))?,
        )?;
    }
    if let Some(data) = &entry.data
        && let Ok(value) = json::decode(lua, data.as_bytes(), MAX_AUDIT_DATA)?
    {
        t.set("data", value)?;
    }
    Ok(t)
}

// The issuer an argument names; it must still work.
fn issuer_arg(ud: &AnyUserData) -> mlua::Result<Issuer> {
    let issuer = ud
        .borrow::<LuaIssuer>()
        .map_err(|_| mlua::Error::RuntimeError("expected an issuer from dlmp.issuer()".into()))?;
    issuer.live().cloned()
}

// `opts.reason`, empty when left out. Text that is not UTF-8 is an invalid reason, refused as one that is too long is.
fn reason_arg(opts: Option<&Table>) -> mlua::Result<Result<String, RoleError>> {
    let reason = match opts {
        Some(opts) => opts.get::<Option<mlua::LuaString>>("reason")?,
        None => None,
    };
    Ok(match reason {
        None => Ok(String::new()),
        Some(text) => text
            .to_str()
            .map(|text| text.to_string())
            .map_err(|_| RoleError::InvalidReason),
    })
}

// The `seconds` and `reason` of `add_role` and `remove_role`; `seconds` only with `timed`.
fn role_opts(opts: Option<&Table>, timed: bool) -> mlua::Result<(Option<u64>, Result<String, RoleError>)> {
    let Some(opts) = opts else {
        return Ok((None, Ok(String::new())));
    };
    let seconds = match opts.get::<Option<i64>>("seconds")? {
        None => None,
        Some(_) if !timed => {
            return Err(mlua::Error::RuntimeError("remove_role takes no seconds".into()));
        }
        Some(s) if s > 0 => Some(s as u64),
        Some(s) => {
            return Err(mlua::Error::RuntimeError(format!(
                "opts.seconds is a positive number of seconds, not {s}; leave it out to give the role for good"
            )));
        }
    };
    Ok((seconds, reason_arg(Some(opts))?))
}

// Whether the request of `binding` is still within ISSUER_LIFETIME at the current step.
fn fresh(ctx: &SharedDispatch, binding: &IssuerBinding) -> bool {
    ctx.borrow()
        .now
        .is_some_and(|now| now.saturating_duration_since(binding.at) <= ISSUER_LIFETIME)
}

/// Checks a right a resource asks about: a malformed name, an unknown right of the server and a right a running resource
/// does not declare raise an error; for a resource that is not running only the form counts.
pub(crate) fn check_right(lua: &Lua, right: &str) -> mlua::Result<()> {
    let parsed = parse_right(right).map_err(mlua::Error::RuntimeError)?;
    if let Right::Resource { resource, right: own } = parsed {
        let declared = lua
            .app_data_ref::<RoleScope>()
            .and_then(|scope| scope.registries.borrow().declares_right(resource, own));
        if declared == Some(false) {
            return Err(mlua::Error::RuntimeError(format!(
                "'{right}': the running resource '{resource}' does not declare the right '{own}' in [server] rights"
            )));
        }
    }
    Ok(())
}

/// The target of `outranks`: a player handle or an account key.
pub(crate) fn role_target(target: &Value) -> mlua::Result<RoleTarget> {
    match target {
        Value::UserData(ud) => Ok(RoleTarget::Player(player_arg(ud)?)),
        Value::String(key) => {
            let key = key.to_str()?.to_string();
            if !account_key_ok(&key) {
                return Err(mlua::Error::RuntimeError(format!("'{key}' is not an account key")));
            }
            Ok(RoleTarget::Account(key))
        }
        _ => Err(mlua::Error::RuntimeError(
            "expected a player handle or an account key".into(),
        )),
    }
}

/// The issuer of one request (ADR 0132 §Issuers). It works only while its resource handles that request, for at most
/// ISSUER_LIFETIME: kept anywhere else, every method raises an error.
pub(crate) struct LuaIssuer {
    resource: ResourceId,
    binding: IssuerBinding,
    registries: SharedRegistries,
    ctx: SharedDispatch,
}

impl LuaIssuer {
    fn live(&self) -> mlua::Result<&Issuer> {
        let current = matches!(
            &self.registries.borrow().issuer_binding,
            Some((resource, b)) if *resource == self.resource && b.serial == self.binding.serial
        );
        if !current || !fresh(&self.ctx, &self.binding) {
            return Err(mlua::Error::RuntimeError(
                "the issuer's request is over: an issuer works only in the handler of its request and the tasks it \
                 started, for 60 seconds"
                    .into(),
            ));
        }
        let issuer = &self.binding.issuer;
        if !dispatch::read(&self.ctx, |api| api.issuer_present(issuer))? {
            return Err(mlua::Error::RuntimeError("the issuer's player left".into()));
        }
        Ok(issuer)
    }

    // Gives or takes away a role in the issuer's name: `true`, or `nil, err` for a refused change.
    fn change_role(
        &self,
        lua: &Lua,
        target: &Value,
        role: &str,
        change: RoleChange,
        reason: Result<String, RoleError>,
    ) -> mlua::Result<LuaPair> {
        let issuer = self.live()?;
        let target = role_target(target)?;
        let reason = match reason {
            Ok(reason) => reason,
            Err(e) => return fail(lua, &e.to_string()),
        };
        let result = dispatch::access_deferred(&self.ctx, |api, _| {
            api.change_role(issuer, &target, role, change, &reason)
        })?;
        match result {
            Ok(()) => Ok(ok_true()),
            Err(e) => fail(lua, &e.to_string()),
        }
    }
}

impl UserData for LuaIssuer {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("issuer:{}", this.binding.issuer.kind()))
        });
        methods.add_method("kind", |_, this, ()| Ok(this.live()?.kind()));
        methods.add_method("name", |_, this, ()| {
            let issuer = this.live()?;
            dispatch::read(&this.ctx, |api| api.issuer_name(issuer))
        });
        methods.add_method("player", |lua, this, ()| match this.live()? {
            Issuer::Player { id, .. } => PlayerArg(LuaPlayer::new(*id, &this.ctx)).into_lua(lua),
            Issuer::Console | Issuer::Operator { .. } => Ok(Value::Nil),
        });
        methods.add_method("account", |_, this, ()| {
            let issuer = this.live()?;
            dispatch::read(&this.ctx, |api| api.issuer_account(issuer))
        });
        methods.add_method("has_right", |lua, this, right: String| {
            let issuer = this.live()?;
            check_right(lua, &right)?;
            let authority = dispatch::read(&this.ctx, |api| api.issuer_authority(issuer))?;
            authority
                .map(|a| a.has_right(&right))
                .map_err(|e| mlua::Error::RuntimeError(e.to_string()))
        });
        methods.add_method("outranks", |lua, this, target: Value| -> mlua::Result<LuaPair> {
            let issuer = this.live()?;
            let target = role_target(&target)?;
            let answer = dispatch::read(&this.ctx, |api| {
                let authority = api.issuer_authority(issuer)?;
                Ok::<_, crate::roles::RoleError>(authority.outranks(api.target_rank(&target)?))
            })?;
            match answer {
                Ok(outranks) => Ok((Value::Boolean(outranks), Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        });
        methods.add_method("grantable_roles", |lua, this, ()| {
            let issuer = this.live()?;
            let roles = dispatch::read(&this.ctx, |api| api.grantable_roles(issuer))?
                .map_err(|e| mlua::Error::RuntimeError(e.to_string()))?;
            lua.create_sequence_from(roles)
        });
        methods.add_method(
            "add_role",
            |lua, this, (target, role, opts): (Value, String, Option<Table>)| {
                let (seconds, reason) = role_opts(opts.as_ref(), true)?;
                this.change_role(lua, &target, &role, RoleChange::Add { seconds }, reason)
            },
        );
        methods.add_method(
            "remove_role",
            |lua, this, (target, role, opts): (Value, String, Option<Table>)| {
                let (_, reason) = role_opts(opts.as_ref(), false)?;
                this.change_role(lua, &target, &role, RoleChange::Remove, reason)
            },
        );
    }
}
