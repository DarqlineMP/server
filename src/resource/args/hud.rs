//! Arguments of the HUD and the UI theme.

use mlua::{AnyUserData, Lua, Table, Value};

use crate::protocol::{
    GAME_HUD_ARMOR, GAME_HUD_BREATH, GAME_HUD_CLOCK, GAME_HUD_HEALTH, GAME_HUD_MONEY, GAME_HUD_RADAR, GAME_HUD_RADIO,
    GAME_HUD_VEHICLE_NAME, GAME_HUD_WANTED, GAME_HUD_WEAPON, GAME_HUD_ZONE_NAME, HUD_STYLE_BOARD, HUD_STYLE_CHIP,
    HUD_STYLE_RAIL, SPEED_UNIT_KMH, SPEED_UNIT_MPH, UI_FONT_MONO, UI_FONT_SANS, UI_LABEL_LEN, UI_WIDGET_ANNOUNCEMENT,
    UI_WIDGET_CHAT, UI_WIDGET_CORNER_LABEL, UI_WIDGET_COUNTDOWN, UI_WIDGET_GAUGES, UI_WIDGET_KILL_FEED,
    UI_WIDGET_NAMETAGS, UI_WIDGET_PLAYER_LIST, UI_WIDGET_SPEEDOMETER, UI_WIDGET_STATUS, UiTheme, VOICE_PLACE_BOTTOM,
    VOICE_PLACE_BOTTOM_LEFT, VOICE_PLACE_BOTTOM_RIGHT, VOICE_PLACE_TOP,
};
use crate::resource::elements::{ElementId, LuaElement};
use crate::resource::handles::{LuaPlayer, player_arg};
use crate::sdk::{
    AnnouncementParams, GaugeParams, HudTarget, NotificationParams, PlayerId, ProgressParams, SpeedometerParams,
    StatusLineParams,
};

use super::{icon_by_name, opt, opt_player, str_value};

fn hud_style_name(style: u8) -> &'static str {
    match style {
        HUD_STYLE_CHIP => "chip",
        HUD_STYLE_BOARD => "board",
        _ => "rail",
    }
}

/// Overlays the fields of `t` on `theme`. An unknown field or a wrong type is a Lua error; ranges are the facade's.
pub(crate) fn parse_ui_theme(t: &Table, mut theme: UiTheme) -> mlua::Result<UiTheme> {
    for pair in t.pairs::<String, Value>() {
        let (key, value) = pair?;
        let bad = || mlua::Error::runtime(format!("bad value for UI theme field {key:?}"));
        let number = || match value {
            Value::Integer(n) => Ok(n as f64),
            Value::Number(n) => Ok(n),
            _ => Err(bad()),
        };
        let byte = || {
            let n = number()?;
            (n.fract() == 0.0 && (0.0..=255.0).contains(&n))
                .then_some(n as u8)
                .ok_or_else(bad)
        };
        let color = || {
            let n = number()?;
            (n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&n))
                .then_some(n as u32)
                .ok_or_else(bad)
        };
        let label = || -> mlua::Result<[u8; UI_LABEL_LEN]> {
            let text = str_value(&value).ok_or_else(bad)?;
            let mut field = [0; UI_LABEL_LEN];
            field
                .get_mut(..text.len())
                .filter(|_| text.len() < UI_LABEL_LEN && !text.contains('\0'))
                .ok_or_else(bad)?
                .copy_from_slice(text.as_bytes());
            Ok(field)
        };
        let widget = |bit: u16, theme: &mut UiTheme| -> mlua::Result<()> {
            let shown = value.as_boolean().ok_or_else(bad)?;
            theme.widgets = if shown {
                theme.widgets | bit
            } else {
                theme.widgets & !bit
            };
            Ok(())
        };
        let style = || match str_value(&value).as_deref() {
            Some("rail") => Ok(HUD_STYLE_RAIL),
            Some("chip") => Ok(HUD_STYLE_CHIP),
            Some("board") => Ok(HUD_STYLE_BOARD),
            _ => Err(bad()),
        };
        let named = |names: &[&str]| {
            let found = names.iter().position(|&n| Some(n) == str_value(&value).as_deref());
            found.map(|at| at as u8).ok_or_else(bad)
        };
        match key.as_str() {
            "show_chat" => widget(UI_WIDGET_CHAT, &mut theme)?,
            "show_nametags" => widget(UI_WIDGET_NAMETAGS, &mut theme)?,
            "show_corner_label" => widget(UI_WIDGET_CORNER_LABEL, &mut theme)?,
            "show_player_list" => widget(UI_WIDGET_PLAYER_LIST, &mut theme)?,
            "show_player_list_ping" => theme.player_list_ping = u8::from(value.as_boolean().ok_or_else(bad)?),
            "show_announcement" => widget(UI_WIDGET_ANNOUNCEMENT, &mut theme)?,
            "show_countdown" => widget(UI_WIDGET_COUNTDOWN, &mut theme)?,
            "show_status" => widget(UI_WIDGET_STATUS, &mut theme)?,
            "show_kill_feed" => widget(UI_WIDGET_KILL_FEED, &mut theme)?,
            "show_gauges" => widget(UI_WIDGET_GAUGES, &mut theme)?,
            "show_speedometer" => widget(UI_WIDGET_SPEEDOMETER, &mut theme)?,
            "game_hud" => {
                let components = value.as_table().ok_or_else(bad)?;
                for pair in components.pairs::<String, Value>() {
                    let (name, mode) = pair.map_err(|_| bad())?;
                    let bit = game_hud_component(&name)?;
                    // true shows the component as it was drawn last; a mode shows it that way.
                    let (shown, core) = match (mode.as_boolean(), str_value(&mode).as_deref()) {
                        (Some(shown), _) => (shown, None),
                        (_, Some("game")) => (true, Some(false)),
                        (_, Some("core")) => (true, Some(true)),
                        _ => return Err(bad()),
                    };
                    theme.game_hud = if shown {
                        theme.game_hud | bit
                    } else {
                        theme.game_hud & !bit
                    };
                    match core {
                        Some(true) => theme.game_hud_core |= bit,
                        Some(false) => theme.game_hud_core &= !bit,
                        None => {}
                    }
                }
            }
            "game_hud_place" => {
                let components = value.as_table().ok_or_else(bad)?;
                for pair in components.pairs::<String, String>() {
                    let (name, place) = pair.map_err(|_| bad())?;
                    let at = game_hud_component(&name)?.trailing_zeros() as usize;
                    let found = HUD_PLACE_NAMES.iter().position(|&n| n == place);
                    theme.game_hud_place[at] = found.ok_or_else(bad)? as u8;
                }
            }
            "game_hud_scale" => {
                let components = value.as_table().ok_or_else(bad)?;
                for pair in components.pairs::<String, f64>() {
                    let (name, scale) = pair.map_err(|_| bad())?;
                    let at = game_hud_component(&name)?.trailing_zeros() as usize;
                    // A value out of the byte's range stays out of the theme's: the facade refuses it.
                    theme.game_hud_scale[at] = (scale * 100.0).round().clamp(0.0, 255.0) as u8;
                }
            }
            "speed_unit" => {
                theme.speed_unit = match str_value(&value).as_deref() {
                    Some("kmh") => SPEED_UNIT_KMH,
                    Some("mph") => SPEED_UNIT_MPH,
                    _ => return Err(bad()),
                }
            }
            "label" => theme.label = label()?,
            "label_accent" => theme.label_accent = label()?,
            "label_note" => theme.label_note = label()?,
            "style_kill_feed" => theme.style_kill_feed = style()?,
            "style_status" => theme.style_status = style()?,
            "style_countdown" => theme.style_countdown = style()?,
            "style_game_hud" => theme.style_game_hud = style()?,
            "voice_place" => {
                theme.voice_place = match str_value(&value).as_deref() {
                    Some("bottom") => VOICE_PLACE_BOTTOM,
                    Some("top") => VOICE_PLACE_TOP,
                    Some("bottom_left") => VOICE_PLACE_BOTTOM_LEFT,
                    Some("bottom_right") => VOICE_PLACE_BOTTOM_RIGHT,
                    _ => return Err(bad()),
                }
            }
            "font" => {
                theme.font = match str_value(&value).as_deref() {
                    Some("sans") => UI_FONT_SANS,
                    Some("mono") => UI_FONT_MONO,
                    _ => return Err(bad()),
                }
            }
            "font_size" => theme.font_size = byte()?,
            "chat_rows" => theme.chat_rows = byte()?,
            "chat_width" => theme.chat_width = number()? as f32,
            "opacity" => theme.opacity = number()? as f32,
            "glow" => theme.glow = number()? as f32,
            "color_text" => theme.color_text = color()?,
            "color_name" => theme.color_name = color()?,
            "color_time" => theme.color_time = color()?,
            "color_line" => theme.color_line = color()?,
            "color_accent" => theme.color_accent = color()?,
            "color_panel" => theme.color_panel = color()?,
            "color_icon" => theme.color_icon = color()?,
            "color_health" => theme.color_health = color()?,
            "color_armor" => theme.color_armor = color()?,
            "color_breath" => theme.color_breath = color()?,
            "color_money" => theme.color_money = color()?,
            "radar_shape" => theme.radar_shape = named(&RADAR_SHAPE_NAMES)?,
            "hud_show" => theme.hud_show = named(&HUD_SHOW_NAMES)?,
            "hud_arrangement" => theme.hud_arrangement = named(&HUD_ARRANGEMENT_NAMES)?,
            "radar_zoom" => {
                // Out of range before rounding, so 2.004 is refused too: 0 stays out of the theme's range, and the
                // facade refuses it.
                let zoom = number()?;
                theme.radar_zoom = if (0.5..=2.0).contains(&zoom) {
                    (zoom * 100.0).round() as u8
                } else {
                    0
                };
            }
            "radar_zoom_out" => theme.radar_zoom_out = u8::from(value.as_boolean().ok_or_else(bad)?),
            "radar_rotation" => theme.radar_rotation = named(&RADAR_ROTATION_NAMES)?,
            "radar_frame" => theme.radar_frame = byte()?,
            "radar_frame_gradient" => theme.radar_frame_gradient = named(&RADAR_GRADIENT_NAMES)?,
            "color_radar_frame" => theme.color_radar_frame = color()?,
            "color_radar_frame_end" => theme.color_radar_frame_end = color()?,
            "font_money" => theme.font_money = named(&MONEY_FONT_NAMES)?,
            _ => return Err(mlua::Error::runtime(format!("unknown UI theme field {key:?}"))),
        }
    }
    Ok(theme)
}

/// The names of the game HUD components, as `dlmp.set_game_hud_visible` and the theme's `game_hud` take them.
pub(crate) const GAME_HUD_NAMES: [(&str, u16); 11] = [
    ("radar", GAME_HUD_RADAR),
    ("health", GAME_HUD_HEALTH),
    ("armor", GAME_HUD_ARMOR),
    ("breath", GAME_HUD_BREATH),
    ("money", GAME_HUD_MONEY),
    ("weapon", GAME_HUD_WEAPON),
    ("wanted", GAME_HUD_WANTED),
    ("zone_name", GAME_HUD_ZONE_NAME),
    ("vehicle_name", GAME_HUD_VEHICLE_NAME),
    ("clock", GAME_HUD_CLOCK),
    ("radio", GAME_HUD_RADIO),
];

/// How the radar's frame runs between its colors by `RADAR_GRADIENT_*`, as the theme's `radar_frame_gradient` takes it.
const RADAR_GRADIENT_NAMES: [&str; 5] = ["none", "vertical", "horizontal", "diagonal", "around"];

/// The radar's shapes by `RADAR_SHAPE_*`, as the theme's `radar_shape` takes them.
const RADAR_SHAPE_NAMES: [&str; 4] = ["circle", "square", "rect_bevel", "rect_round"];

/// When the game HUD's components show by `HUD_SHOW_*`, as the theme's `hud_show` takes it.
const HUD_SHOW_NAMES: [&str; 2] = ["always", "context"];

/// How they stand at home by `HUD_ARRANGEMENT_*`, as the theme's `hud_arrangement` takes it.
const HUD_ARRANGEMENT_NAMES: [&str; 2] = ["game", "column"];

/// How the radar turns by `RADAR_ROTATION_*`, as the theme's `radar_rotation` takes it.
const RADAR_ROTATION_NAMES: [&str; 2] = ["camera", "north"];

/// The faces of the money by `MONEY_FONT_*`, as the theme's `font_money` takes them.
const MONEY_FONT_NAMES: [&str; 5] = ["strong", "text", "mono", "oxanium", "teko"];

/// The places of the game HUD components by `HUD_PLACE_*`, as the theme's `game_hud_place` takes them.
const HUD_PLACE_NAMES: [&str; 6] = [
    "top_left",
    "top_center",
    "top_right",
    "bottom_left",
    "bottom_center",
    "bottom_right",
];

pub(crate) fn game_hud_component(name: &str) -> mlua::Result<u16> {
    let found = GAME_HUD_NAMES.iter().find(|(n, _)| *n == name);
    found
        .map(|&(_, bit)| bit)
        .ok_or_else(|| mlua::Error::runtime(format!("unknown game HUD component '{name}'")))
}

/// The theme as `dlmp.ui_theme()` shows it, with the field names `parse_ui_theme` takes.
pub(crate) fn ui_theme_table(lua: &Lua, theme: UiTheme) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("show_chat", theme.widgets & UI_WIDGET_CHAT != 0)?;
    t.set("show_nametags", theme.widgets & UI_WIDGET_NAMETAGS != 0)?;
    t.set("show_corner_label", theme.widgets & UI_WIDGET_CORNER_LABEL != 0)?;
    t.set("show_player_list", theme.widgets & UI_WIDGET_PLAYER_LIST != 0)?;
    t.set("show_player_list_ping", theme.player_list_ping != 0)?;
    t.set("show_announcement", theme.widgets & UI_WIDGET_ANNOUNCEMENT != 0)?;
    t.set("show_countdown", theme.widgets & UI_WIDGET_COUNTDOWN != 0)?;
    t.set("show_status", theme.widgets & UI_WIDGET_STATUS != 0)?;
    t.set("show_kill_feed", theme.widgets & UI_WIDGET_KILL_FEED != 0)?;
    t.set("show_gauges", theme.widgets & UI_WIDGET_GAUGES != 0)?;
    t.set("show_speedometer", theme.widgets & UI_WIDGET_SPEEDOMETER != 0)?;
    let game_hud = lua.create_table()?;
    for (name, bit) in GAME_HUD_NAMES {
        if theme.game_hud & bit == 0 {
            game_hud.set(name, false)?;
        } else {
            game_hud.set(name, if theme.game_hud_core & bit != 0 { "core" } else { "game" })?;
        }
    }
    t.set("game_hud", game_hud)?;
    let places = lua.create_table()?;
    let scales = lua.create_table()?;
    for (name, bit) in GAME_HUD_NAMES {
        let at = bit.trailing_zeros() as usize;
        places.set(name, HUD_PLACE_NAMES[usize::from(theme.game_hud_place[at])])?;
        scales.set(name, f64::from(theme.game_hud_scale[at]) / 100.0)?;
    }
    t.set("game_hud_place", places)?;
    t.set("game_hud_scale", scales)?;
    t.set(
        "speed_unit",
        if theme.speed_unit == SPEED_UNIT_MPH {
            "mph"
        } else {
            "kmh"
        },
    )?;
    let text = |field: &[u8; UI_LABEL_LEN]| {
        let len = field.iter().position(|&b| b == 0).unwrap_or(UI_LABEL_LEN);
        lua.create_string(&field[..len])
    };
    t.set("label", text(&theme.label)?)?;
    t.set("label_accent", text(&theme.label_accent)?)?;
    t.set("label_note", text(&theme.label_note)?)?;
    t.set("style_kill_feed", hud_style_name(theme.style_kill_feed))?;
    t.set("style_status", hud_style_name(theme.style_status))?;
    t.set("style_countdown", hud_style_name(theme.style_countdown))?;
    t.set("style_game_hud", hud_style_name(theme.style_game_hud))?;
    t.set(
        "voice_place",
        match theme.voice_place {
            VOICE_PLACE_TOP => "top",
            VOICE_PLACE_BOTTOM_LEFT => "bottom_left",
            VOICE_PLACE_BOTTOM_RIGHT => "bottom_right",
            _ => "bottom",
        },
    )?;
    t.set("font", if theme.font == UI_FONT_MONO { "mono" } else { "sans" })?;
    t.set("font_size", theme.font_size)?;
    t.set("chat_rows", theme.chat_rows)?;
    t.set("chat_width", theme.chat_width)?;
    t.set("opacity", theme.opacity)?;
    t.set("glow", theme.glow)?;
    t.set("color_text", theme.color_text)?;
    t.set("color_name", theme.color_name)?;
    t.set("color_time", theme.color_time)?;
    t.set("color_line", theme.color_line)?;
    t.set("color_accent", theme.color_accent)?;
    t.set("color_panel", theme.color_panel)?;
    t.set("color_icon", theme.color_icon)?;
    t.set("color_health", theme.color_health)?;
    t.set("color_armor", theme.color_armor)?;
    t.set("color_breath", theme.color_breath)?;
    t.set("color_money", theme.color_money)?;
    t.set("radar_shape", RADAR_SHAPE_NAMES[usize::from(theme.radar_shape)])?;
    t.set("hud_show", HUD_SHOW_NAMES[usize::from(theme.hud_show)])?;
    t.set(
        "hud_arrangement",
        HUD_ARRANGEMENT_NAMES[usize::from(theme.hud_arrangement)],
    )?;
    t.set("radar_zoom", f64::from(theme.radar_zoom) / 100.0)?;
    t.set("radar_zoom_out", theme.radar_zoom_out != 0)?;
    t.set(
        "radar_rotation",
        RADAR_ROTATION_NAMES[usize::from(theme.radar_rotation)],
    )?;
    t.set("radar_frame", theme.radar_frame)?;
    t.set(
        "radar_frame_gradient",
        RADAR_GRADIENT_NAMES[usize::from(theme.radar_frame_gradient)],
    )?;
    t.set("color_radar_frame", theme.color_radar_frame)?;
    t.set("color_radar_frame_end", theme.color_radar_frame_end)?;
    t.set("font_money", MONEY_FONT_NAMES[usize::from(theme.font_money)])?;
    Ok(t)
}

/// `{icon?, label = "", value, color?}`; `value` is a share, 0..1.
pub(crate) fn parse_gauge(t: &Table) -> mlua::Result<GaugeParams> {
    Ok(GaugeParams {
        icon: t
            .get::<Option<String>>("icon")?
            .map(|name| icon_by_name(&name))
            .transpose()?,
        label: opt::<String>(t, "label", String::new())?,
        value: t.get("value")?,
        color: t.get("color")?,
    })
}

/// `{fuel?, locked?}`; `fuel` is a share, 0..1.
pub(crate) fn parse_speedometer(t: &Table) -> mlua::Result<SpeedometerParams> {
    Ok(SpeedometerParams {
        fuel: t.get("fuel")?,
        locked: t.get("locked")?,
    })
}

/// `{title, subtitle?, color?, duration_ms}`.
pub(crate) fn parse_announcement(t: &Table) -> mlua::Result<AnnouncementParams> {
    Ok(AnnouncementParams {
        title: t.get("title")?,
        subtitle: opt(t, "subtitle", String::new())?,
        color: t.get("color")?,
        duration_ms: t.get("duration_ms")?,
    })
}

/// `{label?, text, color?}`.
pub(crate) fn parse_status_line(t: &Table) -> mlua::Result<StatusLineParams> {
    Ok(StatusLineParams {
        label: opt(t, "label", String::new())?,
        text: t.get("text")?,
        color: t.get("color")?,
    })
}

// The time a notification stays when the script does not say.
const NOTIFICATION_DEFAULT_MS: u32 = 5000;

/// `{value, to?, duration_ms?, label?, color?}`; `to` and `duration_ms` go together.
pub(crate) fn parse_progress(t: &Table) -> mlua::Result<ProgressParams> {
    let to: Option<f64> = t.get("to")?;
    let duration_ms: Option<u32> = t.get("duration_ms")?;
    let run = match (to, duration_ms) {
        (Some(to), Some(duration_ms)) => Some((to, duration_ms)),
        (None, None) => None,
        _ => {
            return Err(mlua::Error::runtime(
                "progress needs both to and duration_ms, or neither",
            ));
        }
    };
    Ok(ProgressParams {
        value: t.get("value")?,
        run,
        label: opt(t, "label", String::new())?,
        color: t.get("color")?,
    })
}

/// `{text, color?, duration_ms?}`.
pub(crate) fn parse_notification(t: &Table) -> mlua::Result<NotificationParams> {
    Ok(NotificationParams {
        text: t.get("text")?,
        color: t.get("color")?,
        duration_ms: opt(t, "duration_ms", NOTIFICATION_DEFAULT_MS)?,
    })
}

/// The target of a HUD write: `dlmp.root` or a player handle; anything else is a Lua error.
pub(crate) fn hud_target(target: &Value) -> mlua::Result<HudTarget> {
    if let Value::UserData(ud) = target {
        if let Ok(player) = ud.borrow::<LuaPlayer>() {
            return Ok(HudTarget::Player(player.id().0));
        }
        if ud.borrow::<LuaElement>().is_ok_and(|e| e.0 == ElementId::Root) {
            return Ok(HudTarget::Root);
        }
    }
    Err(mlua::Error::runtime("expected a player handle or dlmp.root"))
}

/// `{killer?, victim, cause}`; `cause` is a byte, what the client knows it by.
pub(crate) fn parse_kill_feed(t: &Table) -> mlua::Result<(Option<PlayerId>, PlayerId, u8)> {
    let victim = t
        .get::<AnyUserData>("victim")
        .map_err(|_| mlua::Error::runtime("kill feed entry needs a victim"))?;
    Ok((opt_player(t, "killer")?, player_arg(&victim)?, t.get("cause")?))
}
