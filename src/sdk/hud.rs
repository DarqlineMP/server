//! The HUD: announcements, countdowns, status lines, gauges, the speedometer, the kill feed, progress, notifications and the UI theme.

use std::time::{Duration, Instant};

use crate::hud::{GaugeLook, HudOwner, HudPacket, HudState, HudTarget};
use crate::ids::PlayerId;
use crate::protocol::{
    GAME_HUD_ALL, HUD_ANNOUNCEMENT_MAX_MS, HUD_COLOR_THEME, HUD_COUNTDOWN_MAX_MS, HUD_GAUGE_SLOTS,
    HUD_NOTIFICATION_MAX_MS, HUD_PROGRESS_FULL, HUD_PROGRESS_MAX_MS, HUD_SPEEDOMETER_LOCKED, HUD_SPEEDOMETER_NO_FUEL,
    HUD_SPEEDOMETER_NO_LOCK, HUD_SPEEDOMETER_UNLOCKED, HUD_STATUS_SLOTS, NAME_LEN, PLAYER_COLOR_DEFAULT, UI_COLOR_MAX,
    UI_ICON_NONE, UI_ICONS, UiTheme,
};
use crate::send::Send;

use super::error::ApiError;
use super::{ServerApi, text_field};

/// What `ServerApi::show_announcement` shows. An empty subtitle is none; no color takes the theme's.
#[derive(Debug, Clone, Default)]
pub struct AnnouncementParams {
    pub title: String,
    pub subtitle: String,
    pub color: Option<u32>,
    pub duration_ms: u32,
}

/// The bar of `ServerApi::show_progress`: where it stands (0..=1) and, if it moves, where to and in how many ms.
#[derive(Debug, Clone, Default)]
pub struct ProgressParams {
    pub value: f64,
    pub run: Option<(f64, u32)>,
    pub label: String,
    pub color: Option<u32>,
}

/// One row of `ServerApi::add_notification`; no color takes the theme's.
#[derive(Debug, Clone, Default)]
pub struct NotificationParams {
    pub text: String,
    pub color: Option<u32>,
    pub duration_ms: u32,
}

/// One gauge of `ServerApi::set_gauge`; no color takes the theme's.
#[derive(Debug, Clone, Default)]
pub struct GaugeParams {
    /// Indexes `UI_ICONS`; none draws no icon.
    pub icon: Option<u8>,
    pub label: String,
    /// A share of the gauge, 0..=1.
    pub value: f64,
    pub color: Option<u32>,
}

/// The mode's fields of the speedometer: the fuel share 0..=1, and whether the vehicle is locked.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SpeedometerParams {
    pub fuel: Option<f64>,
    pub locked: Option<bool>,
}

/// One status line of `ServerApi::set_status_line`: a label and its value; no color takes the theme's.
#[derive(Debug, Clone, Default)]
pub struct StatusLineParams {
    pub label: String,
    pub text: String,
    pub color: Option<u32>,
}

// HUD text goes through the chat policy: one line, no control or format characters. Empty when nothing is left.
pub(super) fn hud_text<const N: usize>(text: &str) -> Result<[u8; N], ApiError> {
    let clean = crate::text::sanitize_chat(text.as_bytes()).unwrap_or_default();
    text_field(&clean).ok_or(ApiError::InvalidHud("text too long"))
}

// No color takes the theme's; a script cannot name that value itself.
pub(super) fn hud_color(color: Option<u32>) -> Result<u32, ApiError> {
    match color {
        None => Ok(HUD_COLOR_THEME),
        Some(c) if c <= UI_COLOR_MAX => Ok(c),
        Some(_) => Err(ApiError::InvalidHud("color out of range")),
    }
}

// A share of the bar as the wire's whole steps.
fn progress_value(value: f64) -> Result<u16, ApiError> {
    if !(0.0..=1.0).contains(&value) {
        return Err(ApiError::InvalidHud("progress value out of range"));
    }
    Ok((value * f64::from(HUD_PROGRESS_FULL)).round() as u16)
}

fn hud_slot(slot: u8) -> Result<u8, ApiError> {
    if usize::from(slot) < HUD_STATUS_SLOTS {
        Ok(slot)
    } else {
        Err(ApiError::InvalidHud("no such status line"))
    }
}

fn gauge_slot(slot: u8) -> Result<u8, ApiError> {
    if usize::from(slot) < HUD_GAUGE_SLOTS {
        Ok(slot)
    } else {
        Err(ApiError::InvalidHud("no such gauge"))
    }
}

fn icon_wire(icon: Option<u8>) -> Result<u8, ApiError> {
    match icon {
        None => Ok(UI_ICON_NONE),
        Some(i) if usize::from(i) < UI_ICONS.len() => Ok(i),
        Some(_) => Err(ApiError::InvalidHud("no such icon")),
    }
}

impl ServerApi<'_> {
    pub(super) fn write_hud(
        &mut self,
        target: HudTarget,
        write: impl Fn(&mut HudState, Instant) -> Vec<HudPacket>,
    ) -> Result<Vec<Send>, ApiError> {
        match self.roster.write_hud(target, write) {
            Some(sends) => Ok(sends),
            None => match target {
                HudTarget::Player(id) => Err(ApiError::PlayerNotFound(PlayerId(id))),
                HudTarget::Root => Ok(Vec::new()),
            },
        }
    }

    /// Shows the centered title and subtitle, replacing the last; the client hides it after `duration_ms`.
    pub fn show_announcement(
        &mut self,
        target: HudTarget,
        owner: HudOwner,
        params: &AnnouncementParams,
    ) -> Result<Vec<Send>, ApiError> {
        if params.duration_ms == 0 || params.duration_ms > HUD_ANNOUNCEMENT_MAX_MS {
            return Err(ApiError::InvalidHud("announcement duration out of range"));
        }
        let title = hud_text(&params.title)?;
        if title[0] == 0 {
            return Err(ApiError::InvalidHud("empty title"));
        }
        let subtitle = hud_text(&params.subtitle)?;
        let color = hud_color(params.color)?;
        let duration = Duration::from_millis(u64::from(params.duration_ms));
        self.write_hud(target, |state, now| {
            state.show_announcement(owner, duration, color, title, subtitle, now)
        })
    }

    pub fn hide_announcement(&mut self, target: HudTarget) -> Result<Vec<Send>, ApiError> {
        self.write_hud(target, |state, now| state.hide_announcement(now))
    }

    /// Starts the countdown, replacing the last. Reaching zero only hides it: what that means is the gamemode's.
    pub fn show_countdown(
        &mut self,
        target: HudTarget,
        owner: HudOwner,
        duration_ms: u32,
        label: &str,
    ) -> Result<Vec<Send>, ApiError> {
        if duration_ms == 0 || duration_ms > HUD_COUNTDOWN_MAX_MS {
            return Err(ApiError::InvalidHud("countdown duration out of range"));
        }
        let label = hud_text(label)?;
        self.write_hud(target, |state, now| {
            state.show_countdown(owner, duration_ms, label, now)
        })
    }

    pub fn hide_countdown(&mut self, target: HudTarget) -> Result<Vec<Send>, ApiError> {
        self.write_hud(target, |state, now| state.hide_countdown(now))
    }

    /// Writes status line `slot` (0-based). The same text and color send nothing.
    pub fn set_status_line(
        &mut self,
        target: HudTarget,
        owner: HudOwner,
        slot: u8,
        params: &StatusLineParams,
    ) -> Result<Vec<Send>, ApiError> {
        let slot = hud_slot(slot)?;
        let label = hud_text(&params.label)?;
        let text = hud_text(&params.text)?;
        if text[0] == 0 {
            return Err(ApiError::InvalidHud("empty status line"));
        }
        let color = hud_color(params.color)?;
        self.write_hud(target, |state, _| {
            state.set_status_line(owner, slot, color, label, text)
        })
    }

    /// Writes one gauge; `slot` is its place in the block, top first.
    pub fn set_gauge(
        &mut self,
        target: HudTarget,
        owner: HudOwner,
        slot: u8,
        params: &GaugeParams,
    ) -> Result<Vec<Send>, ApiError> {
        let slot = gauge_slot(slot)?;
        let look = GaugeLook {
            icon: icon_wire(params.icon)?,
            value: progress_value(params.value)?,
            color: hud_color(params.color)?,
            label: hud_text(&params.label)?,
        };
        self.write_hud(target, |state, _| state.set_gauge(owner, slot, look))
    }

    pub fn clear_gauge(&mut self, target: HudTarget, slot: u8) -> Result<Vec<Send>, ApiError> {
        let slot = gauge_slot(slot)?;
        self.write_hud(target, |state, _| state.clear_gauge(slot))
    }

    /// Sets the mode's fields of the speedometer. Whether it shows at all is the theme's.
    pub fn set_speedometer(
        &mut self,
        target: HudTarget,
        owner: HudOwner,
        params: SpeedometerParams,
    ) -> Result<Vec<Send>, ApiError> {
        let fuel = params.fuel.map_or(Ok(HUD_SPEEDOMETER_NO_FUEL), progress_value)?;
        let lock = match params.locked {
            None => HUD_SPEEDOMETER_NO_LOCK,
            Some(false) => HUD_SPEEDOMETER_UNLOCKED,
            Some(true) => HUD_SPEEDOMETER_LOCKED,
        };
        self.write_hud(target, |state, _| state.set_speedometer(owner, fuel, lock))
    }

    pub fn clear_speedometer(&mut self, target: HudTarget) -> Result<Vec<Send>, ApiError> {
        self.write_hud(target, |state, _| state.clear_speedometer())
    }

    /// Hides or shows components of the game's own HUD (`GAME_HUD_*` bits) for the target. A component is on the
    /// screen only while the theme shows it too.
    pub fn set_game_hud_visible(
        &mut self,
        target: HudTarget,
        owner: HudOwner,
        components: u16,
        visible: bool,
    ) -> Result<Vec<Send>, ApiError> {
        if components == 0 || components & !GAME_HUD_ALL != 0 {
            return Err(ApiError::InvalidHud("no such game HUD component"));
        }
        self.write_hud(target, |state, _| state.set_game_hud(owner, components, visible))
    }

    /// The components of the game's own HUD hidden for the target, as `GAME_HUD_*` bits; the theme is not counted.
    pub fn game_hud_hidden(&self, target: HudTarget) -> Result<u16, ApiError> {
        match (self.roster.game_hud_hidden(target), target) {
            (Some(hidden), _) => Ok(hidden),
            (None, HudTarget::Player(id)) => Err(ApiError::PlayerNotFound(PlayerId(id))),
            (None, HudTarget::Root) => Ok(0),
        }
    }

    pub fn clear_status_line(&mut self, target: HudTarget, slot: u8) -> Result<Vec<Send>, ApiError> {
        let slot = hud_slot(slot)?;
        self.write_hud(target, |state, _| state.clear_status_line(slot))
    }

    /// Adds a kill feed row. The nicks and colors are taken now: the row outlives the players in it.
    pub fn add_kill_feed(
        &mut self,
        target: HudTarget,
        owner: HudOwner,
        killer: Option<PlayerId>,
        victim: PlayerId,
        cause: u8,
    ) -> Result<Vec<Send>, ApiError> {
        let tag_of = |id: PlayerId| {
            self.roster
                .player_summary(id.0)
                .map(|s| (s.name, s.nametag.color))
                .ok_or(ApiError::PlayerNotFound(id))
        };
        let (victim, victim_color) = tag_of(victim)?;
        let (killer, killer_color) = killer.map_or(Ok(([0; NAME_LEN], PLAYER_COLOR_DEFAULT)), tag_of)?;
        self.write_hud(target, |state, now| {
            state.add_kill_feed(owner, killer, victim, cause, (killer_color, victim_color), now)
        })
    }

    pub fn clear_kill_feed(&mut self, target: HudTarget) -> Result<Vec<Send>, ApiError> {
        self.write_hud(target, |state, _| state.clear_kill_feed())
    }

    /// Shows the progress bar, replacing the last. `to` and `duration_ms` run it there on the client with no further
    /// packet; it stays at the end until the gamemode decides what that means.
    pub fn show_progress(
        &mut self,
        target: HudTarget,
        owner: HudOwner,
        params: &ProgressParams,
    ) -> Result<Vec<Send>, ApiError> {
        let from = progress_value(params.value)?;
        let (to, duration_ms) = match params.run {
            Some((to, duration_ms)) => {
                if duration_ms == 0 || duration_ms > HUD_PROGRESS_MAX_MS {
                    return Err(ApiError::InvalidHud("progress duration out of range"));
                }
                (progress_value(to)?, duration_ms)
            }
            None => (from, 0),
        };
        let label = hud_text(&params.label)?;
        let color = hud_color(params.color)?;
        self.write_hud(target, |state, now| {
            state.show_progress(owner, (from, to, duration_ms), color, label, now)
        })
    }

    pub fn hide_progress(&mut self, target: HudTarget) -> Result<Vec<Send>, ApiError> {
        self.write_hud(target, |state, _| state.hide_progress())
    }

    /// Adds a notification; the client takes it down after `duration_ms`.
    pub fn add_notification(
        &mut self,
        target: HudTarget,
        owner: HudOwner,
        params: &NotificationParams,
    ) -> Result<Vec<Send>, ApiError> {
        if params.duration_ms == 0 || params.duration_ms > HUD_NOTIFICATION_MAX_MS {
            return Err(ApiError::InvalidHud("notification duration out of range"));
        }
        let text = hud_text(&params.text)?;
        if text[0] == 0 {
            return Err(ApiError::InvalidHud("empty notification"));
        }
        let color = hud_color(params.color)?;
        self.write_hud(target, |state, now| {
            state.add_notification(owner, params.duration_ms, color, text, now)
        })
    }

    pub fn clear_notifications(&mut self, target: HudTarget) -> Result<Vec<Send>, ApiError> {
        self.write_hud(target, |state, _| state.clear_notifications())
    }

    /// Takes down the HUD entries `owner` still holds.
    pub fn remove_hud_owner(&mut self, owner: HudOwner) -> Vec<Send> {
        self.roster.remove_hud_owner(owner)
    }

    /// Replaces the built-in UI theme on every client; a newcomer gets it on connect.
    pub fn set_ui_theme(&mut self, theme: UiTheme) -> Result<Vec<Send>, ApiError> {
        if !theme.is_valid() {
            return Err(ApiError::InvalidUiTheme);
        }
        Ok(self.roster.set_ui_theme(theme))
    }

    /// The current built-in UI theme.
    pub fn ui_theme(&self) -> UiTheme {
        self.roster.ui_theme()
    }
}
