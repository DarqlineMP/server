//! HUD bindings: widgets, game HUD components and the UI theme.

use super::*;
use crate::test_support::Harness;

#[test]
fn a_theme_names_the_place_of_the_voice_indicator() {
    use crate::protocol::VOICE_PLACE_BOTTOM_RIGHT;

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            function take()
                return dlmp.set_ui_theme({ voice_place = "bottom_right" })
            end
            function unknown_place()
                return (pcall(dlmp.set_ui_theme, { voice_place = "middle" }))
            end
            function read_back()
                return dlmp.ui_theme().voice_place
            end
        "#;
    let id = h.run_in_dispatch(|h| start_probed(h, "v", script)).0.0;
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<mlua::Value>().expect("eval"))
            .0
    };
    assert_eq!(
        eval(&mut h, "return read_back()")
            .as_string()
            .and_then(|s| s.to_str().ok())
            .as_deref(),
        Some("bottom")
    );
    assert_eq!(eval(&mut h, "return take()"), mlua::Value::Boolean(true));
    let theme = h.session.api().ui_theme();
    assert_eq!(theme.voice_place, VOICE_PLACE_BOTTOM_RIGHT);
    assert_eq!(
        eval(&mut h, "return read_back()")
            .as_string()
            .and_then(|s| s.to_str().ok())
            .as_deref(),
        Some("bottom_right")
    );
    assert_eq!(eval(&mut h, "return unknown_place()"), mlua::Value::Boolean(false));
}

#[test]
fn a_corner_label_takes_its_length_and_goes_with_the_stop() {
    use crate::protocol::{Outbound, UI_LABEL_LEN, UI_WIDGET_SPEEDOMETER, UiTheme};

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            function take()
                return dlmp.set_ui_theme({
                    label = "Вайс", label_accent = "City", label_note = "RP", show_speedometer = true, speed_unit = "mph",
                })
            end
            function too_long()
                return (pcall(dlmp.set_ui_theme, { label = string.rep("x", 32) }))
            end
            function with_nul()
                return (pcall(dlmp.set_ui_theme, { label = "a\0b" }))
            end
            function with_break()
                return dlmp.set_ui_theme({ label = "a\nb" })
            end
            function read_back()
                local t = dlmp.ui_theme()
                return t.label .. "/" .. t.label_accent .. "/" .. t.label_note .. "/" .. t.speed_unit
            end
        "#;
    let id = h.run_in_dispatch(|h| start_probed(h, "l", script)).0.0;
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code)
                .eval::<(Option<bool>, Option<String>)>()
                .expect("eval")
        })
    };
    let ((ok, _), sends) = eval(&mut h, "return take()");
    assert_eq!(ok, Some(true));
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::UiTheme { .. })));
    let theme = h.session.api().ui_theme();
    assert_eq!(&theme.label[.."Вайс".len()], "Вайс".as_bytes());
    assert_eq!(theme.label[UI_LABEL_LEN - 1], 0);
    assert_ne!(theme.widgets & UI_WIDGET_SPEEDOMETER, 0);
    assert_eq!(
        UiTheme::default().widgets & UI_WIDGET_SPEEDOMETER,
        0,
        "off unless asked"
    );

    assert_eq!(eval(&mut h, "return too_long()").0.0, Some(false));
    assert_eq!(eval(&mut h, "return with_nul()").0.0, Some(false));
    let ((refused, err), _) = eval(&mut h, "return with_break()");
    assert_eq!(refused, None, "a line break is nil, err");
    assert!(err.is_some());
    {
        let back = h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load("return read_back()")
                .eval::<String>()
                .expect("eval")
        });
        assert_eq!(back.0, "Вайс/City/RP/mph");
    }

    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert_eq!(
        h.session.api().ui_theme(),
        UiTheme::default(),
        "the stock look comes back"
    );
}

#[test]
fn the_game_zone_name_is_shown_until_a_theme_hides_it() {
    use crate::protocol::{GAME_HUD_CLOCK, GAME_HUD_VEHICLE_NAME, GAME_HUD_ZONE_NAME, UiTheme};

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            function hide_zone()
                return dlmp.set_ui_theme({ game_hud = { zone_name = false } })
            end
            function read_back()
                return dlmp.ui_theme().game_hud.zone_name
            end
            function not_boolean()
                return (pcall(dlmp.set_ui_theme, { game_hud = { zone_name = 1 } }))
            end
            function modes()
                assert(dlmp.set_ui_theme({ game_hud = { health = "core", clock = "core", zone_name = "game", money = "game" } }))
                local hud = dlmp.ui_theme().game_hud
                assert(hud.health == "core" and hud.clock == "core" and hud.zone_name == "game" and hud.money == "game")
                assert(dlmp.set_ui_theme({ game_hud = { health = false } }))
                assert(dlmp.ui_theme().game_hud.health == false)
                assert(dlmp.set_ui_theme({ game_hud = { health = true } }))
                assert(dlmp.ui_theme().game_hud.health == "core", "shown again the way it was drawn")
                assert(dlmp.set_ui_theme({
                    game_hud = { radar = "core" },
                    radar_shape = "square",
                    radar_frame = 8,
                    radar_frame_gradient = "around",
                    color_radar_frame = 0x112233,
                    color_radar_frame_end = 0x445566,
                }))
                local radar = dlmp.ui_theme()
                assert(radar.game_hud.radar == "core" and radar.radar_shape == "square" and radar.radar_frame == 8)
                assert(radar.radar_frame_gradient == "around" and radar.color_radar_frame_end == 0x445566)
                assert(not dlmp.set_ui_theme({ radar_frame = 9 }), "out of range")
                assert(not pcall(dlmp.set_ui_theme, { radar_shape = "star" }))
                assert(not pcall(dlmp.set_ui_theme, { radar_frame_gradient = "radial" }))
                assert(not pcall(dlmp.set_ui_theme, { game_hud = { health = "off" } }))
                assert(dlmp.ui_theme().game_hud_place.radar == "bottom_left")
                assert(dlmp.ui_theme().game_hud_scale.radar == 1)
                assert(dlmp.set_ui_theme({
                    game_hud_place = { radar = "top_right", health = "bottom_center" },
                    game_hud_scale = { radar = 1.5, money = 0.75 },
                }))
                local theme = dlmp.ui_theme()
                assert(theme.game_hud_place.radar == "top_right" and theme.game_hud_place.health == "bottom_center")
                assert(theme.game_hud_place.money == "top_right", "only the named components change")
                assert(theme.game_hud_scale.radar == 1.5 and theme.game_hud_scale.money == 0.75)
                assert(not dlmp.set_ui_theme({ game_hud_scale = { radar = 1.6 } }), "out of range")
                assert(not dlmp.set_ui_theme({ game_hud_scale = { radar = 0.7 } }), "out of range")
                assert(not pcall(dlmp.set_ui_theme, { game_hud_place = { radar = "middle" } }))
                assert(not pcall(dlmp.set_ui_theme, { game_hud_place = { map = "top_left" } }))
                assert(dlmp.ui_theme().game_hud_scale.radar == 1.5, "a refused theme changes nothing")
                local radio = dlmp.ui_theme()
                assert(radio.game_hud.radio == "core" and radio.game_hud_place.radio == "bottom_left")
                assert(dlmp.set_ui_theme({ game_hud = { radio = "game" }, game_hud_place = { radio = "top_center" } }))
                radio = dlmp.ui_theme()
                assert(radio.game_hud.radio == "game" and radio.game_hud_place.radio == "top_center")
                assert(dlmp.ui_theme().font_money == "strong")
                assert(dlmp.set_ui_theme({ font_money = "oxanium" }))
                assert(dlmp.ui_theme().font_money == "oxanium")
                assert(not pcall(dlmp.set_ui_theme, { font_money = "pricedown" }))
                local stock = dlmp.ui_theme()
                assert(stock.hud_show == "context" and stock.hud_arrangement == "column")
                assert(stock.radar_shape == "square", "set above")
                assert(dlmp.set_ui_theme({ hud_show = "always", hud_arrangement = "game", radar_shape = "rect_round" }))
                local shown = dlmp.ui_theme()
                assert(shown.hud_show == "always" and shown.hud_arrangement == "game" and shown.radar_shape == "rect_round")
                assert(dlmp.set_ui_theme({ radar_shape = "rect_bevel" }))
                assert(dlmp.ui_theme().radar_shape == "rect_bevel")
                assert(not pcall(dlmp.set_ui_theme, { hud_show = "never" }))
                assert(not pcall(dlmp.set_ui_theme, { hud_arrangement = "row" }))
                local radar = dlmp.ui_theme()
                assert(radar.radar_zoom == 1 and radar.radar_zoom_out == true and radar.radar_rotation == "camera")
                assert(dlmp.set_ui_theme({ radar_zoom = 1.5, radar_zoom_out = false, radar_rotation = "north" }))
                radar = dlmp.ui_theme()
                assert(radar.radar_zoom == 1.5 and radar.radar_zoom_out == false and radar.radar_rotation == "north")
                assert(not dlmp.set_ui_theme({ radar_zoom = 2.1 }), "out of range")
                assert(not dlmp.set_ui_theme({ radar_zoom = 0.4 }), "out of range")
                assert(not dlmp.set_ui_theme({ radar_zoom = 2.004 }), "out of range before rounding")
                assert(not dlmp.set_ui_theme({ radar_zoom = 0.499 }), "out of range before rounding")
                assert(not pcall(dlmp.set_ui_theme, { radar_zoom_out = "yes" }))
                assert(not pcall(dlmp.set_ui_theme, { radar_rotation = "player" }))
                assert(dlmp.ui_theme().show_player_list_ping == true)
                assert(dlmp.set_ui_theme({ show_player_list_ping = false }))
                assert(dlmp.ui_theme().show_player_list_ping == false)
                assert(not pcall(dlmp.set_ui_theme, { show_player_list_ping = 1 }))
                return true
            end
        "#;
    let id = h.run_in_dispatch(|h| start_probed(h, "n", script)).0.0;
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<mlua::Value>().expect("eval"))
            .0
    };
    let stock = UiTheme::default().game_hud;
    assert_ne!(stock & GAME_HUD_ZONE_NAME, 0, "on by default");
    assert_ne!(
        stock & crate::protocol::GAME_HUD_RADIO,
        0,
        "the radio station is on by default"
    );
    assert_eq!(stock & GAME_HUD_VEHICLE_NAME, 0, "off by default");
    assert_ne!(
        stock & GAME_HUD_CLOCK,
        0,
        "the clock stands in the radar's corner by default"
    );

    assert!(matches!(eval(&mut h, "return hide_zone()"), mlua::Value::Boolean(true)));
    let shown = h.session.api().ui_theme().game_hud;
    assert_eq!(shown & GAME_HUD_ZONE_NAME, 0);
    assert_eq!(shown | GAME_HUD_ZONE_NAME, stock, "only the named component moves");
    assert!(matches!(
        eval(&mut h, "return read_back()"),
        mlua::Value::Boolean(false)
    ));
    assert!(matches!(eval(&mut h, "return modes()"), mlua::Value::Boolean(true)));
    let theme = h.session.api().ui_theme();
    assert_eq!(
        theme.game_hud_core,
        crate::protocol::GAME_HUD_ALL
            & !(GAME_HUD_ZONE_NAME | crate::protocol::GAME_HUD_MONEY | crate::protocol::GAME_HUD_RADIO),
        "the built-in UI draws a component until a theme gives it to the game"
    );
    assert_ne!(theme.game_hud & GAME_HUD_CLOCK, 0, "a mode shows the component");
    assert!(matches!(
        eval(&mut h, "return not_boolean()"),
        mlua::Value::Boolean(false)
    ));
}

#[test]
fn markers_gauges_and_speedometer_fields_go_with_the_stop() {
    use crate::protocol::{HUD_SPEEDOMETER_NO_FUEL, HUD_SPEEDOMETER_NO_LOCK, Outbound};

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            function setup()
                local who = dlmp.get_player(0)
                marker = assert(dlmp.create_objective_marker({ x = 100, y = 200, z = 10, icon = "flag", text = "Base", color = 0xFF0000 }))
                assert(marker:set_text("Home"))
                assert(marker:set_position(101, 200, 10))
                assert(dlmp.set_gauge(dlmp.root, 1, { icon = "fuel", label = "Fuel", value = 0.5 }))
                assert(dlmp.set_gauge(who, 2, { value = 1 }))
                assert(dlmp.set_speedometer(who, { fuel = 0.25, locked = true }))
                assert(dlmp.clear_gauge(who, 2))
                return true
            end
            function bad_icon()
                return (pcall(dlmp.create_objective_marker, { x = 0, y = 0, z = 0, icon = "nope" }))
            end
            function bad_value()
                return dlmp.set_gauge(dlmp.root, 1, { value = 2 })
            end
        "#;
    let id = h.run_in_dispatch(|h| start_probed(h, "w", script)).0.0;
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code)
                .eval::<(Option<bool>, Option<String>)>()
                .expect("eval")
        })
    };
    let ((ok, _), sends) = eval(&mut h, "return setup()");
    assert_eq!(ok, Some(true));
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ObjectiveMarker { active: true, .. }))
    );
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::HudSpeedometer { lock: 2, .. }))
    );
    assert_eq!(eval(&mut h, "return bad_icon()").0.0, Some(false), "a Lua error");
    assert_eq!(eval(&mut h, "return bad_value()").0.0, None, "nil, err");

    let sends = h.run_in_dispatch(|h| h.stop_resource(id)).1;
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ObjectiveMarker { active: false, .. }))
    );
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::HudGauge {
            active: false,
            slot: 0,
            ..
        }
    )));
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::HudSpeedometer {
            fuel: HUD_SPEEDOMETER_NO_FUEL,
            lock: HUD_SPEEDOMETER_NO_LOCK,
            ..
        }
    )));
}

#[test]
fn game_hud_components_hide_per_target_read_back_and_return_with_the_stop() {
    use crate::protocol::{GAME_HUD_MONEY, GAME_HUD_RADAR, Outbound};

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    connect(&mut h.session, host_addr(2));
    let script = r#"
            function setup()
                local who = dlmp.get_player(0)
                assert(dlmp.set_game_hud_visible(dlmp.root, "radar", false))
                assert(dlmp.set_game_hud_visible(who, "radar", true))
                assert(dlmp.set_game_hud_visible(who, "money", false))
                return true
            end
            function read_back()
                local a, b = dlmp.get_player(0), dlmp.get_player(1)
                return dlmp.game_hud_visible(a, "radar") and not dlmp.game_hud_visible(a, "money")
                    and not dlmp.game_hud_visible(b, "radar") and dlmp.game_hud_visible(b, "money")
                    and not dlmp.game_hud_visible(dlmp.root, "radar")
            end
            function unknown()
                return (pcall(dlmp.set_game_hud_visible, dlmp.root, "minimap", false))
            end
        "#;
    let id = h.run_in_dispatch(|h| start_probed(h, "g", script)).0.0;
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code)
                .eval::<Option<bool>>()
                .expect("eval")
        })
    };
    let hidden = |sends: &[crate::session::Send]| -> Vec<u16> {
        let masks = sends.iter().filter_map(|s| match s.packet {
            Outbound::GameHud { hidden, .. } => Some(hidden),
            _ => None,
        });
        masks.collect()
    };
    let (ok, sends) = eval(&mut h, "return setup()");
    assert_eq!(ok, Some(true));
    assert_eq!(
        hidden(&sends),
        vec![GAME_HUD_RADAR, GAME_HUD_RADAR, 0, GAME_HUD_MONEY],
        "the root to both, then the one player twice"
    );
    assert_eq!(eval(&mut h, "return read_back()").0, Some(true));
    assert_eq!(eval(&mut h, "return unknown()").0, Some(false), "a Lua error");

    // A newcomer gets what the root hides.
    let newcomer = connect(&mut h.session, host_addr(3));
    assert_eq!(
        h.session
            .api()
            .game_hud_hidden(crate::sdk::HudTarget::Player(newcomer.id.0)),
        Ok(GAME_HUD_RADAR)
    );

    let sends = h.run_in_dispatch(|h| h.stop_resource(id)).1;
    assert_eq!(
        hidden(&sends).iter().filter(|&&mask| mask == 0).count(),
        3,
        "back for everyone"
    );
    assert_eq!(h.session.api().game_hud_hidden(crate::sdk::HudTarget::Root), Ok(0));
}

#[test]
fn hud_goes_to_the_target_and_a_stop_takes_down_only_what_is_still_owned() {
    use crate::protocol::{HUD_STYLE_BOARD, Outbound};
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    connect(&mut h.session, host_addr(2));
    let first = 0;
    let mut start = |name: &str, script: &str| h.run_in_dispatch(|h| start_probed(h, name, script)).0.0;
    let a = start(
        "a",
        r#"
            local function me(id) return dlmp.get_player(id) end
            function announce() return dlmp.show_announcement(dlmp.root, { title = " Round\n ", duration_ms = 4000 }) end
            function personal(id) return dlmp.show_countdown(me(id), { duration_ms = 9000, label = "you" }) end
            function line(slot) return dlmp.set_status_line(dlmp.root, slot, { label = "score", text = "3 : 2" }) end
            function feed(id) return dlmp.add_kill_feed(dlmp.root, { victim = me(id), cause = 54 }) end
            function too_long() return dlmp.show_announcement(dlmp.root, { title = string.rep("x", 64), duration_ms = 1 }) end
            function no_title() return dlmp.show_announcement(dlmp.root, { title = "  ", duration_ms = 1 }) end
            function no_time() return dlmp.show_countdown(dlmp.root, { duration_ms = 0 }) end
            function bad_target() return (pcall(dlmp.hide_countdown, dlmp.resource_root)) end
            function no_slot() return dlmp.set_status_line(dlmp.root, 9, { text = "x" }) end
            function bad_color() return dlmp.set_status_line(dlmp.root, 1, { text = "x", color = 0xFFFFFFFF }) end
            function bad_cause(id) return (pcall(dlmp.add_kill_feed, dlmp.root, { victim = me(id), cause = 256 })) end
            function style() return dlmp.set_ui_theme({ style_status = "board", color_icon = 0x102030, color_health = 0x405060 }) end
            function bad_style() return (pcall(dlmp.set_ui_theme, { style_status = "neon" })) end
            "#,
    );
    let b = start(
        "b",
        r#"
            function line(slot) return dlmp.set_status_line(dlmp.root, slot, { label = "score", text = "4 : 2" }) end
            "#,
    );
    let call = |h: &mut Harness, id: crate::resource::ResourceId, code: String| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code.as_str())
                .eval::<(Option<bool>, Option<String>)>()
                .expect("eval")
        })
    };

    let ((ok, _), sends) = call(&mut h, a, "return announce()".into());
    assert_eq!(ok, Some(true));
    assert_eq!(sends.len(), 2, "the root goes to both");
    let Outbound::HudAnnouncement { title, .. } = sends[0].packet else {
        panic!("{:?}", sends[0].packet);
    };
    assert_eq!(&title[..6], b"Round\0", "sanitized like chat");

    let code = format!("return personal({first})");
    let ((ok, _), sends) = call(&mut h, a, code);
    assert_eq!(ok, Some(true));
    assert_eq!(sends.len(), 1, "a player only");
    assert_eq!(sends[0].to, vec![host_addr(1)]);

    for refused in ["too_long", "no_title", "no_time", "no_slot", "bad_color"] {
        let ((ok, err), sends) = call(&mut h, a, format!("return {refused}()"));
        assert_eq!(ok, None, "{refused} is nil, err");
        assert!(err.is_some(), "{refused}");
        assert!(sends.is_empty(), "{refused}");
    }
    for lua_error in [
        "return bad_target()".to_string(),
        format!("return bad_cause({first})"),
        "return bad_style()".to_string(),
    ] {
        let ((ok, _), _) = call(&mut h, a, lua_error.clone());
        assert_eq!(ok, Some(false), "{lua_error} raises");
    }

    let ((ok, _), _) = call(&mut h, a, "return style()".into());
    assert_eq!(ok, Some(true));
    let theme = h.session.api().ui_theme();
    assert_eq!((theme.style_status, theme.color_icon), (HUD_STYLE_BOARD, 0x102030));
    assert_eq!(theme.color_health, 0x405060);

    call(&mut h, a, "return line(1)".into());
    call(&mut h, a, "return line(2)".into());
    call(&mut h, a, format!("return feed({first})"));
    let (_, sends) = call(&mut h, b, "return line(1)".into());
    assert_eq!(sends.len(), 2, "another resource takes the line over");

    let count =
        |sends: &[crate::session::Send], f: fn(&Outbound) -> bool| sends.iter().filter(|s| f(&s.packet)).count();
    let stop = |h: &mut Harness, id: crate::resource::ResourceId| h.run_in_dispatch(|h| h.stop_resource(id)).1;
    let sends = stop(&mut h, a);
    let cleared = |p: &Outbound| matches!(p, Outbound::HudStatusLine { active: false, slot, .. } if *slot == 1);
    let kept = |p: &Outbound| matches!(p, Outbound::HudStatusLine { active: false, slot, .. } if *slot == 0);
    assert_eq!(count(&sends, cleared), 2, "its own line goes from both");
    assert_eq!(count(&sends, kept), 0, "the line taken over stays");
    assert_eq!(
        count(&sends, |p| matches!(p, Outbound::HudAnnouncement { active: false, .. })),
        2
    );
    assert_eq!(
        count(&sends, |p| matches!(p, Outbound::HudCountdown { active: false, .. })),
        1,
        "the personal countdown"
    );
    assert_eq!(count(&sends, |p| matches!(p, Outbound::HudKillFeedClear { .. })), 2);

    let sends = stop(&mut h, b);
    assert_eq!(count(&sends, kept), 2, "the new owner's stop takes it");
}

#[test]
fn a_progress_bar_and_notifications_go_to_the_target_and_with_their_writer() {
    use crate::protocol::Outbound;
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    connect(&mut h.session, host_addr(2));
    let id = {
        h.run_in_dispatch(|h| {
                start_probed(h,
                    "a",
                    r#"
                    function run() return dlmp.show_progress(dlmp.root, { value = 0.25, to = 1, duration_ms = 3000, label = " B\n" }) end
                    function stand(id) return dlmp.show_progress(dlmp.get_player(id), { value = 0.5 }) end
                    function hide() return dlmp.hide_progress(dlmp.root) end
                    function notify() return dlmp.add_notification(dlmp.root, { text = " B taken\n" }) end
                    function clear() return dlmp.clear_notifications(dlmp.root) end
                    function high() return dlmp.show_progress(dlmp.root, { value = 1.5 }) end
                    function nan() return dlmp.show_progress(dlmp.root, { value = 0 / 0 }) end
                    function far() return dlmp.show_progress(dlmp.root, { value = 0, to = 2, duration_ms = 1 }) end
                    function no_time() return dlmp.show_progress(dlmp.root, { value = 0, to = 1, duration_ms = 0 }) end
                    function too_long() return dlmp.show_progress(dlmp.root, { value = 0, to = 1, duration_ms = 3600001 }) end
                    function no_text() return dlmp.add_notification(dlmp.root, { text = " " }) end
                    function long_text() return dlmp.add_notification(dlmp.root, { text = string.rep("x", 96) }) end
                    function brief() return dlmp.add_notification(dlmp.root, { text = "x", duration_ms = 0 }) end
                    function lingering() return dlmp.add_notification(dlmp.root, { text = "x", duration_ms = 30001 }) end
                    function half() return (pcall(dlmp.show_progress, dlmp.root, { value = 0, to = 1 })) end
                    function no_value() return (pcall(dlmp.show_progress, dlmp.root, {})) end
                    "#,
                )
            })
            .0
            .0
    };
    let call = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code)
                .eval::<(Option<bool>, Option<String>)>()
                .expect("eval")
        })
    };

    let ((ok, _), sends) = call(&mut h, "return run()");
    assert_eq!(ok, Some(true));
    assert_eq!(sends.len(), 2, "the root goes to both");
    let Outbound::HudProgress {
        from,
        to,
        remaining_ms,
        label,
        ..
    } = sends[0].packet
    else {
        panic!("{:?}", sends[0].packet);
    };
    assert_eq!((from, to, remaining_ms), (250, 1000, 3000));
    assert_eq!(&label[..2], b"B\0", "sanitized like chat");

    let ((ok, _), sends) = call(&mut h, "return stand(0)");
    assert_eq!(ok, Some(true));
    assert_eq!(sends.len(), 1, "a player only");
    assert_eq!(sends[0].to, vec![host_addr(1)]);
    assert!(matches!(
        sends[0].packet,
        Outbound::HudProgress {
            from: 500,
            to: 500,
            remaining_ms: 0,
            ..
        }
    ));
    let (_, sends) = call(&mut h, "return stand(0)");
    assert!(sends.is_empty(), "standing still and unchanged");

    for refused in [
        "high",
        "nan",
        "far",
        "no_time",
        "too_long",
        "no_text",
        "long_text",
        "brief",
        "lingering",
    ] {
        let ((ok, err), sends) = call(&mut h, &format!("return {refused}()"));
        assert_eq!(ok, None, "{refused} is nil, err");
        assert!(err.is_some(), "{refused}");
        assert!(sends.is_empty(), "{refused}");
    }
    for lua_error in ["half", "no_value"] {
        let ((ok, _), _) = call(&mut h, &format!("return {lua_error}()"));
        assert_eq!(ok, Some(false), "{lua_error} raises");
    }

    let ((ok, _), sends) = call(&mut h, "return notify()");
    assert_eq!(ok, Some(true));
    assert_eq!(sends.len(), 2);
    let Outbound::HudNotificationAdd {
        age_ms,
        duration_ms,
        text,
        ..
    } = sends[0].packet
    else {
        panic!("{:?}", sends[0].packet);
    };
    assert_eq!((age_ms, duration_ms), (0, 5000), "the default time");
    assert_eq!(&text[..8], b"B taken\0", "sanitized like chat");
    let (_, sends) = call(&mut h, "return clear()");
    assert_eq!(sends.len(), 2);
    call(&mut h, "return notify()");

    let sends = h.run_in_dispatch(|h| h.stop_resource(id)).1;
    let count = |f: fn(&Outbound) -> bool| sends.iter().filter(|s| f(&s.packet)).count();
    assert_eq!(count(|p| matches!(p, Outbound::HudProgress { active: false, .. })), 2);
    assert_eq!(count(|p| matches!(p, Outbound::HudNotificationClear { .. })), 2);
}

#[test]
fn ui_theme_belongs_to_its_setter_until_reset_or_stop() {
    use crate::protocol::{Outbound, UI_FONT_MONO, UI_WIDGET_CORNER_LABEL, UiTheme};
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let mut start = |name: &str, script: &str| h.run_in_dispatch(|h| start_probed(h, name, script)).0.0;
    let owner = start(
        "owner",
        r#"
            function take() return dlmp.set_ui_theme({ chat_rows = 5, show_corner_label = false, font = "mono" }) end
            function clear() return dlmp.reset_ui_theme() end
            function bad_range() return dlmp.set_ui_theme({ chat_rows = 99 }) end
            function unknown_field() return (pcall(dlmp.set_ui_theme, { chat_rowz = 5 })) end
            "#,
    );
    let other = start(
        "other",
        r#"
            function take() return dlmp.set_ui_theme({ chat_rows = 7 }) end
            function clear() return dlmp.reset_ui_theme() end
            "#,
    );
    let call = |h: &mut Harness, id: crate::resource::ResourceId, f: &str| {
        let code = format!("return {f}()");
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code.as_str())
                .eval::<(Option<bool>, Option<String>)>()
                .expect("eval")
        })
    };
    let default = UiTheme::default();

    let (result, sends) = call(&mut h, owner, "take");
    assert_eq!(result.0, Some(true));
    assert_eq!(sends.len(), 1, "the theme goes to the connected player");
    let theme = h.session.api().ui_theme();
    assert_eq!((theme.chat_rows, theme.font), (5, UI_FONT_MONO));
    assert_eq!(theme.widgets & UI_WIDGET_CORNER_LABEL, 0);
    assert_eq!(
        theme.color_text, default.color_text,
        "the other fields keep their values"
    );

    let (result, sends) = call(&mut h, owner, "bad_range");
    assert_eq!(result.0, None, "a value out of range is nil, err");
    assert!(sends.is_empty());
    let (result, _) = call(&mut h, owner, "unknown_field");
    assert_eq!(result.0, Some(false), "an unknown field is a Lua error");

    for f in ["take", "clear"] {
        let (result, sends) = call(&mut h, other, f);
        assert_eq!(
            result.0, None,
            "{f}: another resource is refused while the owner holds the theme"
        );
        assert!(result.1.expect("err").contains("another resource"));
        assert!(sends.is_empty());
    }
    assert_eq!(h.session.api().ui_theme().chat_rows, 5);

    // The owner's reset frees the theme for anyone.
    let (result, sends) = call(&mut h, owner, "clear");
    assert_eq!(result.0, Some(true));
    assert!(matches!(sends[0].packet, Outbound::UiTheme { theme, .. } if theme == default));
    assert_eq!(call(&mut h, other, "take").0.0, Some(true));

    // A stop of a resource that does not hold the theme leaves it; the holder's stop puts the default back to everyone.
    let (stopped, sends) = h.run_in_dispatch(|h| h.stop_resource(owner));
    stopped.expect("stop");
    assert!(sends.is_empty());
    assert_eq!(h.session.api().ui_theme().chat_rows, 7);
    assert!(
        h.host.stop_resource(other).is_err(),
        "undoing the theme needs a dispatch context"
    );
    let (stopped, sends) = h.run_in_dispatch(|h| h.stop_resource(other));
    stopped.expect("stop");
    assert!(matches!(sends[0].packet, Outbound::UiTheme { theme, .. } if theme == default));
    assert_eq!(h.session.api().ui_theme(), default);
}
