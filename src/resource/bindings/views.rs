//! `dlmp` bindings: resource views. A view is a page of this resource's client files on one player's client; the resource
//! sends it snapshots and hears its declared actions.

use mlua::{MetaMethod, UserData, UserDataMethods};

use super::*;
use crate::resource::json;
use crate::resource::registry::ViewEntry;
use crate::sdk::{HudLayer, ViewAction, ViewField, ViewFieldKind, ViewId, ViewInput, ViewPage, ViewParams};
use crate::views::{MAX_VIEW_NUMBER, MAX_VIEW_SNAPSHOT_LEN};

/// `view:id()`, `view:player()`, `view:is_open()`, `view:send(topic, data, revision?)`, `view:close()`. The calls of a
/// view that closed are `nil, err`.
pub(crate) struct LuaView {
    pub player: PlayerId,
    pub view: ViewId,
    pub ctx: SharedDispatch,
    pub registries: SharedRegistries,
}

impl UserData for LuaView {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaView>().map(|o| o.view == this.view).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("view:{}", this.view.0)));
        methods.add_method("id", |_, this, ()| Ok(this.view.0));
        // Nil while the view's connection still waits in PreAuth: it is no player yet.
        methods.add_method("player", |_, this, ()| {
            let joined = dispatch::read(&this.ctx, |api| api.player(this.player).is_some())?;
            Ok(joined.then(|| LuaPlayer::new(this.player, &this.ctx)))
        });
        methods.add_method("is_open", |_, this, ()| {
            dispatch::read(&this.ctx, |api| api.view_is_open(this.player, this.view))
        });
        methods.add_method(
            "send",
            |lua, this, (topic, data, revision): (String, Value, Option<u32>)| {
                let encoded = json::snapshot(&data, MAX_VIEW_SNAPSHOT_LEN)?;
                actions::act(lua, &this.ctx, |api| {
                    api.send_view(this.player, this.view, &topic, &encoded, revision)
                })
            },
        );
        methods.add_method("close", |lua, this, ()| {
            let closed = dispatch::access(&this.ctx, |api, sends| {
                api.close_view(this.player, this.view).map(|s| sends.push(s)).is_some()
            })?;
            this.registries.borrow_mut().views.retain(|v| v.view != this.view);
            if closed {
                Ok(actions::ok_true())
            } else {
                actions::fail(lua, &format!("view {} is not open", this.view.0))
            }
        });
    }
}

fn number_bound(t: &Table, key: &str, default: f64) -> mlua::Result<f64> {
    Ok(t.get::<Option<f64>>(key)?.unwrap_or(default))
}

// A field rule: a type name, or `{type = ..., optional?, min?, max?, max_len?}`.
fn parse_field(name: String, rule: Value) -> mlua::Result<ViewField> {
    let (kind_name, table) = match rule {
        Value::String(s) => (s.to_str()?.to_string(), None),
        Value::Table(t) => (t.get::<String>("type")?, Some(t)),
        _ => {
            return Err(mlua::Error::RuntimeError(format!(
                "field '{name}' needs a type name or a rule table"
            )));
        }
    };
    let optional = match &table {
        Some(t) => crate::resource::args::opt_flag(t, "optional")?.unwrap_or(false),
        None => false,
    };
    let kind = match kind_name.as_str() {
        "boolean" => ViewFieldKind::Boolean,
        "number" | "integer" => {
            let (min, max) = match &table {
                Some(t) => (
                    number_bound(t, "min", -MAX_VIEW_NUMBER)?,
                    number_bound(t, "max", MAX_VIEW_NUMBER)?,
                ),
                None => (-MAX_VIEW_NUMBER, MAX_VIEW_NUMBER),
            };
            ViewFieldKind::Number {
                min,
                max,
                integer: kind_name == "integer",
            }
        }
        "string" => ViewFieldKind::String {
            max_len: match &table {
                Some(t) => t
                    .get::<Option<usize>>("max_len")?
                    .unwrap_or(crate::protocol::MAX_VIEW_TEXT_LEN),
                None => crate::protocol::MAX_VIEW_TEXT_LEN,
            },
        },
        other => {
            return Err(mlua::Error::RuntimeError(format!(
                "field '{name}' has an unknown type '{other}' (boolean, number, integer, string)"
            )));
        }
    };
    Ok(ViewField { name, kind, optional })
}

// `{entry, input?, actions?}`, or `{input?, actions?, layer?}` for the HUD page; the resource is the caller.
fn parse_view(resource: &str, t: &Table, hud: bool) -> mlua::Result<ViewParams> {
    let input = match t.get::<Option<String>>("input")?.as_deref() {
        None | Some("full") => ViewInput::Full,
        Some("regions") => ViewInput::Regions,
        Some("none") => ViewInput::None,
        Some(other) => {
            return Err(mlua::Error::RuntimeError(format!(
                "view input '{other}' is not one of full, regions, none"
            )));
        }
    };
    let mut actions = Vec::new();
    if let Some(list) = t.get::<Option<Table>>("actions")? {
        for pair in list.pairs::<String, Option<Table>>() {
            let (name, fields) = pair?;
            let mut parsed = Vec::new();
            if let Some(fields) = fields {
                for field in fields.pairs::<String, Value>() {
                    let (field, rule) = field?;
                    parsed.push(parse_field(field, rule)?);
                }
            }
            parsed.sort_by(|a, b| a.name.cmp(&b.name));
            actions.push(ViewAction { name, fields: parsed });
        }
    }
    actions.sort_by(|a, b| a.name.cmp(&b.name));
    let page = if hud {
        if t.contains_key("entry")? {
            return Err(mlua::Error::RuntimeError(
                "focus_hud gives the input to the resource's HUD page and takes no entry".into(),
            ));
        }
        ViewPage::Hud(match t.get::<Option<String>>("layer")?.as_deref() {
            None | Some("hud") => HudLayer::Hud,
            Some("view") => HudLayer::View,
            Some(other) => {
                return Err(mlua::Error::RuntimeError(format!(
                    "HUD page layer '{other}' is not one of hud, view"
                )));
            }
        })
    } else {
        if t.contains_key("layer")? {
            return Err(mlua::Error::RuntimeError(
                "open_view takes no layer: only focus_hud chooses where its page is drawn".into(),
            ));
        }
        ViewPage::Entry(t.get::<String>("entry")?)
    };
    let params = ViewParams {
        resource: resource.to_string(),
        page,
        input,
        actions,
    };
    params.check().map_err(mlua::Error::RuntimeError)?;
    Ok(params)
}

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    name: &str,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.send_screen(screen, topic, data) -> true | nil, err (ADR 0108): the latest snapshot of `topic` for screen
    // `screen` of this resource, which every player's page of the screen gets.
    let ctx = dispatch.clone();
    let resource = name.to_string();
    dlmp.set(
        "send_screen",
        lua.create_function(move |lua, (screen, topic, data): (String, String, Value)| {
            let encoded = json::snapshot(&data, MAX_VIEW_SNAPSHOT_LEN)?;
            actions::act(lua, &ctx, |api| api.send_screen(&resource, &screen, &topic, &encoded))
        })?,
    )?;

    // dlmp.send_hud([player,] topic, data) -> true | nil, err (ADR 0123): the latest snapshot of `topic` for this
    // resource's HUD page, which every player's page gets, or only `player`'s.
    let ctx = dispatch.clone();
    let resource = name.to_string();
    dlmp.set(
        "send_hud",
        lua.create_function(move |lua, (first, second, third): (Value, Value, Value)| {
            let (player, topic, data) = match first {
                Value::UserData(p) => (Some(handles::player_arg(&p)?), second, third),
                topic => (None, topic, second),
            };
            let topic: String = lua.unpack(topic)?;
            let encoded = json::snapshot(&data, MAX_VIEW_SNAPSHOT_LEN)?;
            actions::act(lua, &ctx, |api| api.send_hud(&resource, player, &topic, &encoded))
        })?,
    )?;

    // dlmp.set_effect(effect, properties [, duration_ms]) -> true | nil, err (ADR 0107): changes the properties
    // `properties` names of effect `effect` (`<resource>.<effect>`, or one of this resource's) for every player, who see
    // the surfaces move to the new values over `duration_ms`.
    let ctx = dispatch.clone();
    let resource = name.to_string();
    dlmp.set(
        "set_effect",
        lua.create_function(move |lua, (effect, t, duration_ms): (String, Table, Option<u32>)| {
            let patch = args::parse_effect_patch(&t)?;
            actions::act(lua, &ctx, |api| {
                api.set_effect(&effect, &resource, &patch, duration_ms.unwrap_or(0))
            })
        })?,
    )?;

    // dlmp.set_screen_camera(screen, {x, y, z, look_x, look_y, look_z, fov?, virtual_world?, interior?}) -> true | nil,
    // err (ADR 0108): places the camera of camera screen `screen` of this resource for the players of its scope.
    let ctx = dispatch.clone();
    let resource = name.to_string();
    dlmp.set(
        "set_screen_camera",
        lua.create_function(move |lua, (screen, t): (String, Table)| {
            let camera = args::parse_screen_camera(&t)?;
            actions::act(lua, &ctx, |api| api.set_screen_camera(&resource, &screen, camera))
        })?,
    )?;

    // dlmp.open_view(player, {entry, input?, actions?}, {on_ready?, on_action?, on_close?}) -> view | nil, err. Replaces
    // the player's open view; a replaced or failed view gets on_close(view, reason), one closed by `view:close()`, a
    // stop or a departure calls back no more.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    let resource = name.to_string();
    dlmp.set(
        "open_view",
        lua.create_function(move |lua, (p, t, callbacks): (AnyUserData, Table, Option<Table>)| {
            let player = handles::player_arg(&p)?;
            open_view(
                lua,
                &ViewOwner { id, name: &resource },
                player,
                (&t, false),
                callbacks,
                &ctx,
                &reg,
            )
        })?,
    )?;

    // dlmp.focus_hud(player, {input?, actions?, layer?}, {on_ready?, on_action?, on_close?}) -> view | nil, err (ADR
    // 0123): the player's view becomes this resource's HUD page, which takes the input as a view does, in its place or
    // where a view is drawn; closing the view leaves the page without input in its place.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    let resource = name.to_string();
    dlmp.set(
        "focus_hud",
        lua.create_function(
            move |lua, (p, t, callbacks): (AnyUserData, Option<Table>, Option<Table>)| {
                let player = handles::player_arg(&p)?;
                let t = match t {
                    Some(t) => t,
                    None => lua.create_table()?,
                };
                open_view(
                    lua,
                    &ViewOwner { id, name: &resource },
                    player,
                    (&t, true),
                    callbacks,
                    &ctx,
                    &reg,
                )
            },
        )?,
    )?;
    Ok(())
}

/// The resource a view belongs to.
pub(crate) struct ViewOwner<'a> {
    pub id: ResourceId,
    pub name: &'a str,
}

/// Opens a view of `owner` on the client of `player`, a player or a connection in PreAuth (`pending:open_view`), by
/// the table `t`; on the owner's HUD page when `hud` is set.
pub(crate) fn open_view(
    lua: &Lua,
    owner: &ViewOwner<'_>,
    player: PlayerId,
    (t, hud): (&Table, bool),
    callbacks: Option<Table>,
    ctx: &SharedDispatch,
    reg: &SharedRegistries,
) -> mlua::Result<actions::LuaPair> {
    let params = parse_view(owner.name, t, hud)?;
    let callback =
        |name: &str| -> mlua::Result<Option<Function>> { callbacks.as_ref().map_or(Ok(None), |c| c.get(name)) };
    let (on_ready, on_action, on_close) = (callback("on_ready")?, callback("on_action")?, callback("on_close")?);
    let result = dispatch::access(ctx, |api, sends| {
        // Before the open: the view it replaces is still open, so its entry stays for its `replaced` close; the entries of
        // views closed by a departure go.
        reg.borrow_mut().views.retain(|v| api.view_is_open(v.player, v.view));
        api.open_view(player, params)
            .map(|(view, packets)| {
                sends.extend(packets);
                view
            })
            .map_err(|e| e.to_string())
    })?;
    match result {
        Ok(view) => {
            let handle = lua.create_userdata(LuaView {
                player,
                view,
                ctx: ctx.clone(),
                registries: reg.clone(),
            })?;
            reg.borrow_mut().views.push(ViewEntry {
                resource: owner.id,
                player,
                view,
                handle: handle.clone(),
                on_ready,
                on_action,
                on_close,
            });
            Ok((Value::UserData(handle), Value::Nil))
        }
        Err(msg) => fail(lua, &msg),
    }
}
