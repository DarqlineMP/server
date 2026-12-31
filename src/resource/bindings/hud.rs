//! `dlmp` bindings: HUD widgets and the UI theme.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.set_ui_theme({field=value, ...}) -> true | nil, err / dlmp.reset_ui_theme() -> true | nil, err /
    // dlmp.ui_theme() -> table. The setter holds the theme until it resets it or stops; another resource is refused meanwhile.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_ui_theme",
        lua.create_function(move |lua, t: Table| {
            if reg.borrow().ui_theme_owner.is_some_and(|owner| owner != id) {
                return actions::fail(lua, "the UI theme is held by another resource");
            }
            let current = dispatch::read(&ctx, |api| api.ui_theme())?;
            let theme = args::parse_ui_theme(&t, current)?;
            let result = actions::act(lua, &ctx, |api| api.set_ui_theme(theme))?;
            if matches!(result.0, Value::Boolean(true)) {
                reg.borrow_mut().ui_theme_owner = Some(id);
            }
            Ok(result)
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "reset_ui_theme",
        lua.create_function(move |lua, ()| {
            if reg.borrow().ui_theme_owner.is_some_and(|owner| owner != id) {
                return actions::fail(lua, "the UI theme is held by another resource");
            }
            let result = actions::act(lua, &ctx, |api| api.set_ui_theme(crate::protocol::UiTheme::default()))?;
            reg.borrow_mut().ui_theme_owner = None;
            Ok(result)
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "ui_theme",
        lua.create_function(move |lua, ()| {
            let theme = dispatch::read(&ctx, |api| api.ui_theme())?;
            args::ui_theme_table(lua, theme)
        })?,
    )?;

    // HUD widgets: the target is a player or dlmp.root.
    // dlmp.show_announcement(target, {title, subtitle?, color?, duration_ms}) -> true | nil, err
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "show_announcement",
        lua.create_function(move |lua, (target, t): (Value, Table)| {
            let target = args::hud_target(&target)?;
            let params = args::parse_announcement(&t)?;
            hud_write(lua, &ctx, &reg, id, |api, owner| {
                api.show_announcement(target, owner, &params)
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "hide_announcement",
        lua.create_function(move |lua, target: Value| {
            let target = args::hud_target(&target)?;
            actions::act(lua, &ctx, |api| api.hide_announcement(target))
        })?,
    )?;

    // dlmp.show_countdown(target, {duration_ms, label?}) -> true | nil, err. Zero is no event: the gamemode keeps the time.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "show_countdown",
        lua.create_function(move |lua, (target, t): (Value, Table)| {
            let target = args::hud_target(&target)?;
            let duration_ms: u32 = t.get("duration_ms")?;
            let label: Option<String> = t.get("label")?;
            let label = label.unwrap_or_default();
            hud_write(lua, &ctx, &reg, id, |api, owner| {
                api.show_countdown(target, owner, duration_ms, &label)
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "hide_countdown",
        lua.create_function(move |lua, target: Value| {
            let target = args::hud_target(&target)?;
            actions::act(lua, &ctx, |api| api.hide_countdown(target))
        })?,
    )?;

    // dlmp.set_status_line(target, slot, {label?, text, color?}) / dlmp.clear_status_line(target, slot) -> true | nil, err; slot 1..8.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_status_line",
        lua.create_function(move |lua, (target, slot, t): (Value, u8, Table)| {
            let target = args::hud_target(&target)?;
            let params = args::parse_status_line(&t)?;
            hud_write(lua, &ctx, &reg, id, |api, owner| {
                api.set_status_line(target, owner, slot.wrapping_sub(1), &params)
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "clear_status_line",
        lua.create_function(move |lua, (target, slot): (Value, u8)| {
            let target = args::hud_target(&target)?;
            actions::act(lua, &ctx, |api| api.clear_status_line(target, slot.wrapping_sub(1)))
        })?,
    )?;

    // dlmp.set_gauge(target, slot, {icon?, label?, value, color?}) / dlmp.clear_gauge(target, slot) -> true | nil, err; slot 1..6.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_gauge",
        lua.create_function(move |lua, (target, slot, t): (Value, u8, Table)| {
            let target = args::hud_target(&target)?;
            let params = args::parse_gauge(&t)?;
            hud_write(lua, &ctx, &reg, id, |api, owner| {
                api.set_gauge(target, owner, slot.wrapping_sub(1), &params)
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "clear_gauge",
        lua.create_function(move |lua, (target, slot): (Value, u8)| {
            let target = args::hud_target(&target)?;
            actions::act(lua, &ctx, |api| api.clear_gauge(target, slot.wrapping_sub(1)))
        })?,
    )?;

    // dlmp.set_speedometer(target, {fuel?, locked?}) / dlmp.clear_speedometer(target) -> true | nil, err
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_speedometer",
        lua.create_function(move |lua, (target, t): (Value, Table)| {
            let target = args::hud_target(&target)?;
            let params = args::parse_speedometer(&t)?;
            hud_write(lua, &ctx, &reg, id, |api, owner| {
                api.set_speedometer(target, owner, params)
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "clear_speedometer",
        lua.create_function(move |lua, target: Value| {
            let target = args::hud_target(&target)?;
            actions::act(lua, &ctx, |api| api.clear_speedometer(target))
        })?,
    )?;

    // dlmp.set_game_hud_visible(target, component, visible) -> true | nil, err /
    // dlmp.game_hud_visible(target, component) -> boolean
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_game_hud_visible",
        lua.create_function(
            move |lua, (target, component, args::Flag(visible)): (Value, String, args::Flag)| {
                let target = args::hud_target(&target)?;
                let bit = args::game_hud_component(&component)?;
                hud_write(lua, &ctx, &reg, id, |api, owner| {
                    api.set_game_hud_visible(target, owner, bit, visible)
                })
            },
        )?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "game_hud_visible",
        lua.create_function(move |_, (target, component): (Value, String)| {
            let target = args::hud_target(&target)?;
            let bit = args::game_hud_component(&component)?;
            let hidden = dispatch::read(&ctx, |api| api.game_hud_hidden(target))?;
            hidden.map(|mask| mask & bit == 0).map_err(mlua::Error::runtime)
        })?,
    )?;

    // dlmp.add_kill_feed(target, {killer?, victim, cause}) / dlmp.clear_kill_feed(target) -> true | nil, err
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "add_kill_feed",
        lua.create_function(move |lua, (target, t): (Value, Table)| {
            let target = args::hud_target(&target)?;
            let (killer, victim, cause) = args::parse_kill_feed(&t)?;
            hud_write(lua, &ctx, &reg, id, |api, owner| {
                api.add_kill_feed(target, owner, killer, victim, cause)
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "clear_kill_feed",
        lua.create_function(move |lua, target: Value| {
            let target = args::hud_target(&target)?;
            actions::act(lua, &ctx, |api| api.clear_kill_feed(target))
        })?,
    )?;

    // dlmp.show_progress(target, {value, to?, duration_ms?, label?, color?}) / dlmp.hide_progress(target) -> true | nil, err
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "show_progress",
        lua.create_function(move |lua, (target, t): (Value, Table)| {
            let target = args::hud_target(&target)?;
            let params = args::parse_progress(&t)?;
            hud_write(lua, &ctx, &reg, id, |api, owner| {
                api.show_progress(target, owner, &params)
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "hide_progress",
        lua.create_function(move |lua, target: Value| {
            let target = args::hud_target(&target)?;
            actions::act(lua, &ctx, |api| api.hide_progress(target))
        })?,
    )?;

    // dlmp.add_notification(target, {text, color?, duration_ms?}) / dlmp.clear_notifications(target) -> true | nil, err
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "add_notification",
        lua.create_function(move |lua, (target, t): (Value, Table)| {
            let target = args::hud_target(&target)?;
            let params = args::parse_notification(&t)?;
            hud_write(lua, &ctx, &reg, id, |api, owner| {
                api.add_notification(target, owner, &params)
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "clear_notifications",
        lua.create_function(move |lua, target: Value| {
            let target = args::hud_target(&target)?;
            actions::act(lua, &ctx, |api| api.clear_notifications(target))
        })?,
    )?;
    Ok(())
}
