//! `dlmp` bindings: dialogs, tables, menus, offers and moves to another server.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.show_dialog(player, {...}, callback) -> true | nil, err. callback(player, button, item, text, values) gets one
    // answer; a dialog replaced, hidden or left behind by a departure never calls back.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "show_dialog",
        lua.create_function(move |lua, (p, t, func): (AnyUserData, Table, Function)| {
            let player = handles::player_arg(&p)?;
            let spec = args::parse_dialog_spec(&t)?;
            let result = dispatch::access(&ctx, |api, sends| {
                let shown = match spec {
                    args::DialogSpec::Table(table) => api.show_table_dialog(player, table).map(|(dialog, packets)| {
                        sends.extend(packets);
                        dialog
                    }),
                    args::DialogSpec::Plain(params) => api.show_dialog(player, params).map(|(dialog, send)| {
                        sends.push(send);
                        dialog
                    }),
                    args::DialogSpec::Form(form) => api.show_form(player, form).map(|(dialog, send)| {
                        sends.push(send);
                        dialog
                    }),
                };
                // Done before the new entry: a replaced dialog is closed by now and so is one of a departed player.
                reg.borrow_mut()
                    .dialogs
                    .retain(|d| api.dialog_is_open(d.player, d.dialog));
                shown.map_err(|e| e.to_string())
            })?;
            match result {
                Ok(dialog) => {
                    reg.borrow_mut().dialogs.push(DialogEntry {
                        resource: id,
                        player,
                        dialog,
                        func,
                    });
                    Ok((Value::Boolean(true), Value::Nil))
                }
                Err(msg) => fail(lua, &msg),
            }
        })?,
    )?;

    // dlmp.update_dialog(player, {...}) -> true | nil, err. New content for the table dialog this resource has open.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "update_dialog",
        lua.create_function(move |lua, (p, t): (AnyUserData, Table)| {
            let player = handles::player_arg(&p)?;
            let params = args::parse_table(&t, false)?;
            let own = reg
                .borrow()
                .dialogs
                .iter()
                .rev()
                .find(|d| d.resource == id && d.player == player)
                .map(|d| d.dialog);
            actions::act(lua, &ctx, |api| {
                let dialog = own.ok_or(ApiError::NoOpenDialog(player))?;
                api.update_table_dialog(player, dialog, params)
            })
        })?,
    )?;

    // dlmp.show_table(player, {...}) -> true | nil, err. A passive table: no buttons, answer or input capture.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "show_table",
        lua.create_function(move |lua, (p, t): (AnyUserData, Table)| {
            let player = handles::player_arg(&p)?;
            let params = args::parse_table(&t, true)?;
            let reg = reg.clone();
            actions::act(lua, &ctx, move |api| {
                let (table, packets) = api.show_passive_table(player, params)?;
                let mut reg = reg.borrow_mut();
                reg.passive_tables
                    .retain(|&(_, who, shown)| api.passive_table_of(who) == Some(shown));
                reg.passive_tables.push((id, player, table));
                Ok(packets)
            })
        })?,
    )?;

    // dlmp.update_table(player, {...}) -> true | nil, err. New content for the passive table this resource has up.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "update_table",
        lua.create_function(move |lua, (p, t): (AnyUserData, Table)| {
            let player = handles::player_arg(&p)?;
            let params = args::parse_table(&t, true)?;
            let own = reg
                .borrow()
                .passive_tables
                .iter()
                .rev()
                .find(|&&(resource, who, _)| resource == id && who == player)
                .map(|&(_, _, table)| table);
            actions::act(lua, &ctx, |api| {
                let table = own.ok_or(ApiError::NoOpenDialog(player))?;
                api.update_passive_table(player, table, params)
            })
        })?,
    )?;

    // dlmp.hide_table(player) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "hide_table",
        lua.create_function(move |lua, p: AnyUserData| {
            let player = handles::player_arg(&p)?;
            actions::act(lua, &ctx, |api| api.hide_passive_table(player))
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "hide_dialog",
        lua.create_function(move |lua, p: AnyUserData| {
            let player = handles::player_arg(&p)?;
            actions::act(lua, &ctx, |api| api.hide_dialog(player))
        })?,
    )?;

    // dlmp.show_menu(player, {...}, {on_hover?, on_select?, on_close?}) -> true | nil, err. A menu replaced, hidden or left
    // behind by a departure calls back no more; on_close is the player leaving its root.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "show_menu",
        lua.create_function(move |lua, (p, t, callbacks): (AnyUserData, Table, Option<Table>)| {
            let player = handles::player_arg(&p)?;
            let params = args::parse_menu(&t)?;
            let callback =
                |name: &str| -> mlua::Result<Option<Function>> { callbacks.as_ref().map_or(Ok(None), |c| c.get(name)) };
            let (on_hover, on_select, on_close) =
                (callback("on_hover")?, callback("on_select")?, callback("on_close")?);
            let result = dispatch::access(&ctx, |api, sends| {
                let shown = api.show_menu(player, &params).map(|(menu, packets)| {
                    sends.extend(packets);
                    menu
                });
                // Done before the new entry: a replaced menu is closed by now and so is one of a departed player.
                reg.borrow_mut().menus.retain(|m| api.menu_is_open(m.player, m.menu));
                shown.map_err(|e| e.to_string())
            })?;
            match result {
                Ok(menu) => {
                    reg.borrow_mut().menus.push(MenuEntry {
                        resource: id,
                        player,
                        menu,
                        on_hover,
                        on_select,
                        on_close,
                    });
                    Ok((Value::Boolean(true), Value::Nil))
                }
                Err(msg) => fail(lua, &msg),
            }
        })?,
    )?;

    // dlmp.hide_menu(player) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "hide_menu",
        lua.create_function(move |lua, p: AnyUserData| {
            let player = handles::player_arg(&p)?;
            actions::act(lua, &ctx, |api| api.hide_menu(player))
        })?,
    )?;

    // dlmp.show_offer(player, {text, title?, accept?, decline?, duration_ms}, on_answer?) -> true | nil, err. A player with an
    // open offer refuses the next. on_answer(player, "accept"|"decline"|"timeout") comes once; an offer hidden, or left
    // behind by a departure, calls back no more.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "show_offer",
        lua.create_function(move |lua, (p, t, on_answer): (AnyUserData, Table, Option<Function>)| {
            let player = handles::player_arg(&p)?;
            let params = args::parse_offer(&t)?;
            let result = dispatch::access(&ctx, |api, sends| {
                let shown = api.show_offer(player, &params).map(|(offer, send)| {
                    sends.push(send);
                    offer
                });
                reg.borrow_mut()
                    .offers
                    .retain(|o| api.offer_is_pending(o.player, o.offer));
                shown.map_err(|e| e.to_string())
            })?;
            match result {
                Ok(offer) => {
                    reg.borrow_mut().offers.push(OfferEntry {
                        resource: id,
                        player,
                        offer,
                        on_answer,
                    });
                    Ok((Value::Boolean(true), Value::Nil))
                }
                Err(msg) => fail(lua, &msg),
            }
        })?,
    )?;

    // dlmp.hide_offer(player) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "hide_offer",
        lua.create_function(move |lua, p: AnyUserData| {
            let player = handles::player_arg(&p)?;
            actions::act(lua, &ctx, |api| api.hide_offer(player))
        })?,
    )?;

    // dlmp.redirect_player(player, {host?, port, password?}, on_answer?) -> true | nil, err (ADR 0125). A new move
    // replaces the open one. on_answer(player, "accept"|"decline") comes once; a move replaced, or left behind by a
    // departure or a stop, calls back no more.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "redirect_player",
        lua.create_function(move |lua, (p, t, on_answer): (AnyUserData, Table, Option<Function>)| {
            let player = handles::player_arg(&p)?;
            let params = args::parse_redirect(&t)?;
            let result = dispatch::access(&ctx, |api, sends| {
                let offered = api.redirect_player(player, &params).map(|(redirect, send)| {
                    sends.push(send);
                    redirect
                });
                // Done after the new move: the one it replaced is no longer pending.
                reg.borrow_mut()
                    .redirects
                    .retain(|r| api.redirect_is_pending(r.player, r.redirect));
                offered.map_err(|e| e.to_string())
            })?;
            match result {
                Ok(redirect) => {
                    reg.borrow_mut().redirects.push(RedirectEntry {
                        resource: id,
                        player,
                        redirect,
                        on_answer,
                    });
                    Ok((Value::Boolean(true), Value::Nil))
                }
                Err(msg) => fail(lua, &msg),
            }
        })?,
    )?;
    Ok(())
}
