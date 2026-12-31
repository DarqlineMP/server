//! Handles of the pre-auth stage: a pending connection and an auth request (ADR 0052).

use mlua::{AnyUserData, IntoLua, MetaMethod, Table, UserData, UserDataMethods, Value};

use crate::resource::dispatch::{self, SharedDispatch};
use crate::resource::registry::{SharedRegistries, WebAuthEntry};
use crate::resource::{ResourceId, actions};
use crate::sdk::PlayerId;

use super::players::{LuaPlayer, PlayerArg};

/// A connection waiting for the auth resource's decision (ADR 0052): only the auth resource gets one, in `player_auth`. Not a
/// player: it reads only what the connection brought and does nothing but decide. It remembers the connection, so once
/// that is decided or gone the handle can no longer act on any player, whoever takes the id next.
pub(crate) struct LuaPending {
    id: PlayerId,
    token: u32,
    ctx: SharedDispatch,
    // The auth resource: its views and web auth callbacks are its own.
    resource: ResourceId,
    resource_name: String,
    registries: SharedRegistries,
}

impl LuaPending {
    pub(crate) fn new(
        id: PlayerId,
        token: u32,
        ctx: &SharedDispatch,
        resource: ResourceId,
        resource_name: &str,
        registries: &SharedRegistries,
    ) -> Self {
        Self {
            id,
            token,
            ctx: ctx.clone(),
            resource,
            resource_name: resource_name.to_string(),
            registries: registries.clone(),
        }
    }

    // After a decision the resource's tasks go on without signing the connection in (ADR 0068).
    fn decided(&self, answer: &actions::LuaPair) {
        if !answer.0.is_nil() {
            crate::resource::tasks::decided(&self.registries, (self.id, self.token));
        }
    }

    pub(super) fn read<R: IntoLua>(
        &self,
        lua: &mlua::Lua,
        f: impl FnOnce(crate::sdk::PendingPlayerView) -> R,
    ) -> mlua::Result<actions::LuaPair> {
        match dispatch::read(&self.ctx, |api| api.pending_player(self.id, self.token))? {
            Some(view) => Ok((f(view).into_lua(lua)?, Value::Nil)),
            None => actions::fail(
                lua,
                &format!("no connection waits for login as player id {}", self.id.0),
            ),
        }
    }
}

impl UserData for LuaPending {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaPending>()
                .map(|o| (o.id, o.token) == (this.id, this.token))
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("pending:{}", this.id.0)));
        // The id the player gets once accepted: its `player_connect` handle has the same.
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("name", |lua, this, ()| this.read(lua, |v| v.name));
        methods.add_method("ip", |lua, this, ()| this.read(lua, |v| v.ip.to_string()));
        // The opaque server-scoped credential id, nil without one: the pending handle is the only place it shows.
        methods.add_method("credential", |lua, this, ()| this.read(lua, |v| v.credential));
        // `accept(account)`: the player's account key (ADR 0132), a guest without one.
        methods.add_method("accept", |lua, this, account: Option<String>| {
            let answer = actions::act_deferred(lua, &this.ctx, |api| {
                api.accept_pending(this.id, this.token, account.as_deref())
            })?;
            this.decided(&answer);
            Ok(answer)
        });
        // The session's roles with `confirm` act from the accept on; confirming again changes nothing.
        methods.add_method("confirm_roles", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.confirm_pending_roles(this.id, this.token))
        });
        methods.add_method("reject", |lua, this, reason: Option<String>| {
            let reason = reason.unwrap_or_default();
            let answer = actions::act(lua, &this.ctx, |api| api.reject_pending(this.id, this.token, &reason))?;
            this.decided(&answer);
            Ok(answer)
        });
        // The auth resource's own screen while the connection waits (ADR 0055): as `dlmp.open_view`, and the page may
        // `fetch` the configured auth sites until the accept.
        methods.add_method("open_view", |lua, this, (t, callbacks): (Table, Option<Table>)| {
            let waits = dispatch::read(&this.ctx, |api| api.pending_player(this.id, this.token).is_some())?;
            if !waits {
                return actions::fail(
                    lua,
                    &format!("no connection waits for login as player id {}", this.id.0),
                );
            }
            let owner = crate::resource::bindings::ViewOwner {
                id: this.resource,
                name: &this.resource_name,
            };
            crate::resource::bindings::open_view(
                lua,
                &owner,
                this.id,
                (&t, false),
                callbacks,
                &this.ctx,
                &this.registries,
            )
        });
        // `{ticket, origin}`: a one-time ticket for the auth site `provider` and where that site is; the assertion that
        // spends the ticket calls `on_identity(provider, subject)` or `on_identity(nil, reason)`. A new ticket replaces
        // the last one and its callback.
        methods.add_method(
            "web_auth",
            |lua, this, (provider, on_identity): (String, mlua::Function)| {
                let ticket = dispatch::read(&this.ctx, |api| api.issue_web_ticket(this.id, this.token, &provider))?;
                match ticket {
                    Ok((ticket, origin)) => {
                        let mut reg = this.registries.borrow_mut();
                        reg.web_auth.retain(|w| w.player != this.id);
                        reg.web_auth.push(WebAuthEntry {
                            resource: this.resource,
                            player: this.id,
                            token: this.token,
                            callback: on_identity,
                        });
                        drop(reg);
                        let grant = lua.create_table()?;
                        grant.set("ticket", ticket)?;
                        grant.set("origin", origin)?;
                        Ok((Value::Table(grant), Value::Nil))
                    }
                    Err(e) => actions::fail(lua, &e.to_string()),
                }
            },
        );
    }
}

/// One request the auth resource got over the secure control channel. It is answered once; after the reply, a cancel
/// or the time limit the handle only reports that.
pub(crate) struct LuaAuthRequest {
    id: PlayerId,
    token: u32,
    request_id: u32,
    action: String,
    fields: Vec<String>,
    ctx: SharedDispatch,
    // The auth resource, for the pending handle of the connection that asked.
    resource: ResourceId,
    resource_name: String,
    registries: SharedRegistries,
}

impl LuaAuthRequest {
    pub(crate) fn new(
        event: &crate::event::AuthRequestEvent,
        ctx: &SharedDispatch,
        resource: ResourceId,
        resource_name: &str,
        registries: &SharedRegistries,
    ) -> Self {
        Self {
            id: event.id,
            token: event.token,
            request_id: event.request_id,
            action: event.action.clone(),
            fields: event.fields.clone(),
            ctx: ctx.clone(),
            resource,
            resource_name: resource_name.to_string(),
            registries: registries.clone(),
        }
    }

    // Whether the connection that asked is still there, and if so whether it still waits for login.
    fn waits(&self) -> mlua::Result<Option<bool>> {
        dispatch::read(&self.ctx, |api| api.connection_stage(self.id, self.token))
    }
}

impl UserData for LuaAuthRequest {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("auth_request:{}", this.action))
        });
        methods.add_method("action", |_, this, ()| Ok(this.action.clone()));
        // The text fields in the order the page sent them. They may hold a password: never log them.
        methods.add_method("fields", |lua, this, ()| {
            lua.create_sequence_from(this.fields.iter().map(String::as_str))
        });
        // The connection that asked while it waits for login; nil once it is a player or gone.
        methods.add_method("pending", |lua, this, ()| match this.waits()? {
            Some(true) => LuaPending::new(
                this.id,
                this.token,
                &this.ctx,
                this.resource,
                &this.resource_name,
                &this.registries,
            )
            .into_lua(lua),
            _ => Ok(Value::Nil),
        });
        // The player that asked; nil while the connection waits for login and once it is gone.
        methods.add_method("player", |lua, this, ()| match this.waits()? {
            Some(false) => PlayerArg(LuaPlayer::new(this.id, &this.ctx)).into_lua(lua),
            _ => Ok(Value::Nil),
        });
        // `reply(ok, fields)`: whether the request was taken and up to 8 strings for the page.
        methods.add_method(
            "reply",
            |lua, this, (crate::resource::args::Flag(ok), fields): (crate::resource::args::Flag, Option<Vec<String>>)| {
                let fields = fields.unwrap_or_default();
                actions::act(lua, &this.ctx, |api| {
                    api.reply_auth_request(this.id, this.token, this.request_id, ok, fields)
                })
            },
        );
    }
}
