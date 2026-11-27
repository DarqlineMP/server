//! The HUD widgets a gamemode drives: announcement, countdown, status lines, kill feed, progress bar, notifications,
//! action prompt, and which components of the game's own HUD a player does not see. A connection holds one state per widget; a write to the root overwrites it everywhere and stays for
//! newcomers, a write to a player lasts until the next write to the root. The client only shows them and keeps the time.
//! See docs/protocol/ui.md §HudAnnouncement, §HudProgress, §HudNotificationAdd, §ActionPrompt.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::protocol::{
    ACTION_PROMPT_TEXT_LEN, GAME_HUD_ALL, HUD_ANNOUNCEMENT_SUBTITLE_LEN, HUD_ANNOUNCEMENT_TITLE_LEN,
    HUD_COUNTDOWN_LABEL_LEN, HUD_GAUGE_LABEL_LEN, HUD_GAUGE_SLOTS, HUD_KILL_FEED_ENTRIES, HUD_KILL_FEED_SHOW_MS,
    HUD_NOTIFICATION_ENTRIES, HUD_NOTIFICATION_TEXT_LEN, HUD_PROGRESS_LABEL_LEN, HUD_SPEEDOMETER_NO_FUEL,
    HUD_SPEEDOMETER_NO_LOCK, HUD_STATUS_LABEL_LEN, HUD_STATUS_SLOTS, HUD_STATUS_TEXT_LEN, NAME_LEN, Outbound,
};

const KILL_FEED_SHOW: Duration = Duration::from_millis(HUD_KILL_FEED_SHOW_MS as u64);

/// Who a HUD write goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudTarget {
    Root,
    Player(u32),
}

/// The resource that last wrote an entry; only its stop takes the entry down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudOwner(pub u32);

pub(crate) type AnnouncementTitle = [u8; HUD_ANNOUNCEMENT_TITLE_LEN];
pub(crate) type AnnouncementSubtitle = [u8; HUD_ANNOUNCEMENT_SUBTITLE_LEN];
pub(crate) type CountdownLabel = [u8; HUD_COUNTDOWN_LABEL_LEN];
pub(crate) type StatusLabel = [u8; HUD_STATUS_LABEL_LEN];
pub(crate) type StatusText = [u8; HUD_STATUS_TEXT_LEN];
pub(crate) type ActionPromptText = [u8; ACTION_PROMPT_TEXT_LEN];
pub(crate) type ProgressLabel = [u8; HUD_PROGRESS_LABEL_LEN];
pub(crate) type NotificationText = [u8; HUD_NOTIFICATION_TEXT_LEN];
pub(crate) type GaugeLabel = [u8; HUD_GAUGE_LABEL_LEN];

#[derive(Debug, Clone)]
struct Announcement {
    owner: HudOwner,
    until: Instant,
    color: u32,
    title: AnnouncementTitle,
    subtitle: AnnouncementSubtitle,
}

#[derive(Debug, Clone)]
struct Countdown {
    owner: HudOwner,
    until: Instant,
    total_ms: u32,
    label: CountdownLabel,
}

#[derive(Debug, Clone)]
struct StatusLine {
    owner: HudOwner,
    color: u32,
    label: StatusLabel,
    text: StatusText,
}

#[derive(Debug, Clone)]
struct KillFeedEntry {
    owner: HudOwner,
    at: Instant,
    killer: [u8; NAME_LEN],
    victim: [u8; NAME_LEN],
    cause: u8,
    colors: KillFeedColors,
}

/// What a gauge shows: its icon, its value in steps of `HUD_PROGRESS_FULL`, its color and its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GaugeLook {
    pub icon: u8,
    pub value: u16,
    pub color: u32,
    pub label: GaugeLabel,
}

#[derive(Debug, Clone)]
struct Gauge {
    owner: HudOwner,
    look: GaugeLook,
}

#[derive(Debug, Clone)]
struct Speedometer {
    owner: HudOwner,
    fuel: u16,
    lock: u8,
}

#[derive(Debug, Clone)]
struct ActionPrompt {
    owner: HudOwner,
    action_id: u32,
    text: ActionPromptText,
}

#[derive(Debug, Clone)]
struct Progress {
    owner: HudOwner,
    from: u16,
    to: u16,
    start: Instant,
    duration_ms: u32,
    color: u32,
    label: ProgressLabel,
}

impl Progress {
    // The bar where it stands now and the time left to `to`.
    fn now(&self, now: Instant) -> (u16, u32) {
        let elapsed = now.saturating_duration_since(self.start).as_millis();
        let total = u128::from(self.duration_ms);
        if elapsed >= total {
            return (self.to, 0);
        }
        let (from, to) = (i128::from(self.from), i128::from(self.to));
        let value = from + (to - from) * elapsed as i128 / total as i128;
        (value as u16, (total - elapsed) as u32) // between two u16 values; < duration_ms
    }
}

#[derive(Debug, Clone)]
struct Notification {
    owner: HudOwner,
    at: Instant,
    duration_ms: u32,
    color: u32,
    text: NotificationText,
}

impl Notification {
    fn over(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at).as_millis() >= u128::from(self.duration_ms)
    }
}

/// Where a progress bar starts, where it runs and how long that takes in ms; 0 ms stands still.
pub(crate) type ProgressCourse = (u16, u16, u32);

/// The killer's and the victim's colors in a feed row.
pub(crate) type KillFeedColors = (u32, u32);

/// A HUD change on its way to one connection, before the reliable lane gives it its event id.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum HudPacket {
    Announcement {
        active: bool,
        remaining_ms: u32,
        color: u32,
        title: AnnouncementTitle,
        subtitle: AnnouncementSubtitle,
    },
    Countdown {
        active: bool,
        remaining_ms: u32,
        total_ms: u32,
        label: CountdownLabel,
    },
    StatusLine {
        slot: u8,
        active: bool,
        color: u32,
        label: StatusLabel,
        text: StatusText,
    },
    KillFeedAdd {
        age_ms: u32,
        killer: [u8; NAME_LEN],
        victim: [u8; NAME_LEN],
        cause: u8,
        colors: KillFeedColors,
    },
    KillFeedClear,
    Progress {
        active: bool,
        from: u16,
        to: u16,
        remaining_ms: u32,
        color: u32,
        label: ProgressLabel,
    },
    NotificationAdd {
        age_ms: u32,
        duration_ms: u32,
        color: u32,
        text: NotificationText,
    },
    NotificationClear,
    ActionPrompt {
        active: bool,
        action_id: u32,
        text: ActionPromptText,
    },
    Gauge {
        slot: u8,
        active: bool,
        look: GaugeLook,
    },
    Speedometer {
        fuel: u16,
        lock: u8,
    },
    GameHud {
        hidden: u16,
    },
}

impl HudPacket {
    /// A lost new row of a feed or of notifications harms nothing and a flood of them must not end the connection;
    /// anything else lost would leave the widget off the server's state for the rest of the session. A rebuild of
    /// either is critical as a whole.
    pub(crate) fn is_critical(&self) -> bool {
        !matches!(self, HudPacket::KillFeedAdd { .. } | HudPacket::NotificationAdd { .. })
    }

    /// The clear that opens a rebuild: the rows after it stand for entries their owners still hold.
    pub(crate) fn opens_rebuild(&self) -> bool {
        matches!(self, HudPacket::KillFeedClear | HudPacket::NotificationClear)
    }

    pub(crate) fn outbound(self, event_id: u32) -> Outbound {
        match self {
            HudPacket::Announcement {
                active,
                remaining_ms,
                color,
                title,
                subtitle,
            } => Outbound::HudAnnouncement {
                event_id,
                active,
                remaining_ms,
                color,
                title,
                subtitle,
            },
            HudPacket::Countdown {
                active,
                remaining_ms,
                total_ms,
                label,
            } => Outbound::HudCountdown {
                event_id,
                active,
                remaining_ms,
                total_ms,
                label,
            },
            HudPacket::StatusLine {
                slot,
                active,
                color,
                label,
                text,
            } => Outbound::HudStatusLine {
                event_id,
                slot,
                active,
                color,
                label,
                text,
            },
            HudPacket::KillFeedAdd {
                age_ms,
                killer,
                victim,
                cause,
                colors: (killer_color, victim_color),
            } => Outbound::HudKillFeedAdd {
                event_id,
                age_ms,
                killer,
                victim,
                cause,
                killer_color,
                victim_color,
            },
            HudPacket::KillFeedClear => Outbound::HudKillFeedClear { event_id },
            HudPacket::Progress {
                active,
                from,
                to,
                remaining_ms,
                color,
                label,
            } => Outbound::HudProgress {
                event_id,
                active,
                from,
                to,
                remaining_ms,
                color,
                label,
            },
            HudPacket::NotificationAdd {
                age_ms,
                duration_ms,
                color,
                text,
            } => Outbound::HudNotificationAdd {
                event_id,
                age_ms,
                duration_ms,
                color,
                text,
            },
            HudPacket::NotificationClear => Outbound::HudNotificationClear { event_id },
            HudPacket::ActionPrompt {
                active,
                action_id,
                text,
            } => Outbound::ActionPrompt {
                event_id,
                active,
                action_id,
                text,
            },
            HudPacket::Gauge { slot, active, look } => Outbound::HudGauge {
                event_id,
                slot,
                active,
                icon: look.icon,
                value: look.value,
                color: look.color,
                label: look.label,
            },
            HudPacket::Speedometer { fuel, lock } => Outbound::HudSpeedometer { event_id, fuel, lock },
            HudPacket::GameHud { hidden } => Outbound::GameHud { event_id, hidden },
        }
    }
}

// Whole milliseconds left, at least 1 while any time is left: 0 on the wire would mean nothing to show.
fn remaining_ms(until: Instant, now: Instant) -> Option<u32> {
    let left = until.checked_duration_since(now).filter(|d| !d.is_zero())?;
    Some((left.as_millis().min(u128::from(u32::MAX)) as u32).max(1))
}

const NO_ANNOUNCEMENT: HudPacket = HudPacket::Announcement {
    active: false,
    remaining_ms: 0,
    color: 0,
    title: [0; HUD_ANNOUNCEMENT_TITLE_LEN],
    subtitle: [0; HUD_ANNOUNCEMENT_SUBTITLE_LEN],
};
const NO_COUNTDOWN: HudPacket = HudPacket::Countdown {
    active: false,
    remaining_ms: 0,
    total_ms: 0,
    label: [0; HUD_COUNTDOWN_LABEL_LEN],
};
const NO_PROGRESS: HudPacket = HudPacket::Progress {
    active: false,
    from: 0,
    to: 0,
    remaining_ms: 0,
    color: 0,
    label: [0; HUD_PROGRESS_LABEL_LEN],
};
const NO_ACTION_PROMPT: HudPacket = HudPacket::ActionPrompt {
    active: false,
    action_id: 0,
    text: [0; ACTION_PROMPT_TEXT_LEN],
};

const NO_SPEEDOMETER: HudPacket = HudPacket::Speedometer {
    fuel: HUD_SPEEDOMETER_NO_FUEL,
    lock: HUD_SPEEDOMETER_NO_LOCK,
};

fn no_gauge(slot: u8) -> HudPacket {
    HudPacket::Gauge {
        slot,
        active: false,
        look: GaugeLook {
            icon: 0,
            value: 0,
            color: 0,
            label: [0; HUD_GAUGE_LABEL_LEN],
        },
    }
}

fn no_status_line(slot: u8) -> HudPacket {
    HudPacket::StatusLine {
        slot,
        active: false,
        color: 0,
        label: [0; HUD_STATUS_LABEL_LEN],
        text: [0; HUD_STATUS_TEXT_LEN],
    }
}

const GAME_HUD_COMPONENTS: usize = GAME_HUD_ALL.count_ones() as usize;

/// One connection's widgets, or those of the root.
#[derive(Debug, Clone, Default)]
pub(crate) struct HudState {
    announcement: Option<Announcement>,
    countdown: Option<Countdown>,
    status: [Option<StatusLine>; HUD_STATUS_SLOTS],
    kill_feed: VecDeque<KillFeedEntry>,
    progress: Option<Progress>,
    notifications: VecDeque<Notification>,
    gauges: [Option<Gauge>; HUD_GAUGE_SLOTS],
    speedometer: Option<Speedometer>,
    // Who hid each component of the game's HUD, by its bit number; `None` is shown.
    game_hud_hidden: [Option<HudOwner>; GAME_HUD_COMPONENTS],
    // One player's only: never in the root, so no snapshot carries it.
    action_prompt: Option<ActionPrompt>,
}

impl HudState {
    pub(crate) fn show_announcement(
        &mut self,
        owner: HudOwner,
        duration: Duration,
        color: u32,
        title: AnnouncementTitle,
        subtitle: AnnouncementSubtitle,
        now: Instant,
    ) -> Vec<HudPacket> {
        let entry = Announcement {
            owner,
            until: now + duration,
            color,
            title,
            subtitle,
        };
        let packet = Self::announcement_packet(&entry, now);
        self.announcement = Some(entry);
        packet.into_iter().collect()
    }

    /// Nothing to send for an announcement already over: the client hid it by itself.
    pub(crate) fn hide_announcement(&mut self, now: Instant) -> Vec<HudPacket> {
        let shown = self.announcement.take().is_some_and(|a| a.until > now);
        shown.then_some(NO_ANNOUNCEMENT).into_iter().collect()
    }

    pub(crate) fn show_countdown(
        &mut self,
        owner: HudOwner,
        duration_ms: u32,
        label: CountdownLabel,
        now: Instant,
    ) -> Vec<HudPacket> {
        let entry = Countdown {
            owner,
            until: now + Duration::from_millis(u64::from(duration_ms)),
            total_ms: duration_ms,
            label,
        };
        let packet = Self::countdown_packet(&entry, now);
        self.countdown = Some(entry);
        packet.into_iter().collect()
    }

    pub(crate) fn hide_countdown(&mut self, now: Instant) -> Vec<HudPacket> {
        let shown = self.countdown.take().is_some_and(|c| c.until > now);
        shown.then_some(NO_COUNTDOWN).into_iter().collect()
    }

    /// The same text and color send nothing, so a script may rewrite a line every tick; the writer still takes it over.
    pub(crate) fn set_status_line(
        &mut self,
        owner: HudOwner,
        slot: u8,
        color: u32,
        label: StatusLabel,
        text: StatusText,
    ) -> Vec<HudPacket> {
        let line = &mut self.status[usize::from(slot)];
        let unchanged = line
            .as_ref()
            .is_some_and(|l| l.color == color && l.label == label && l.text == text);
        *line = Some(StatusLine {
            owner,
            color,
            label,
            text,
        });
        if unchanged {
            return Vec::new();
        }
        vec![HudPacket::StatusLine {
            slot,
            active: true,
            color,
            label,
            text,
        }]
    }

    pub(crate) fn clear_status_line(&mut self, slot: u8) -> Vec<HudPacket> {
        let shown = self.status[usize::from(slot)].take().is_some();
        shown.then(|| no_status_line(slot)).into_iter().collect()
    }

    pub(crate) fn add_kill_feed(
        &mut self,
        owner: HudOwner,
        killer: [u8; NAME_LEN],
        victim: [u8; NAME_LEN],
        cause: u8,
        colors: KillFeedColors,
        now: Instant,
    ) -> Vec<HudPacket> {
        if self.kill_feed.len() == HUD_KILL_FEED_ENTRIES {
            self.kill_feed.pop_front();
        }
        let entry = KillFeedEntry {
            owner,
            at: now,
            killer,
            victim,
            cause,
            colors,
        };
        let packet = Self::kill_feed_packet(&entry, now);
        self.kill_feed.push_back(entry);
        packet.into_iter().collect()
    }

    pub(crate) fn clear_kill_feed(&mut self) -> Vec<HudPacket> {
        if self.kill_feed.is_empty() {
            return Vec::new();
        }
        self.kill_feed.clear();
        vec![HudPacket::KillFeedClear]
    }

    /// A bar standing still with the same look sends nothing, so a script may repeat it every tick; the writer still
    /// takes it over. A moving one restarts from `from`: that is what was asked.
    pub(crate) fn show_progress(
        &mut self,
        owner: HudOwner,
        (from, to, duration_ms): ProgressCourse,
        color: u32,
        label: ProgressLabel,
        now: Instant,
    ) -> Vec<HudPacket> {
        let unchanged = duration_ms == 0
            && self
                .progress
                .as_ref()
                .is_some_and(|p| p.now(now) == (from, 0) && p.to == to && p.color == color && p.label == label);
        let entry = Progress {
            owner,
            from,
            to,
            start: now,
            duration_ms,
            color,
            label,
        };
        let packet = Self::progress_packet(&entry, now);
        self.progress = Some(entry);
        if unchanged {
            return Vec::new();
        }
        vec![packet]
    }

    pub(crate) fn hide_progress(&mut self) -> Vec<HudPacket> {
        let shown = self.progress.take().is_some();
        shown.then_some(NO_PROGRESS).into_iter().collect()
    }

    /// What ran out frees its place first: only a row still showing is pushed out by the new one.
    pub(crate) fn add_notification(
        &mut self,
        owner: HudOwner,
        duration_ms: u32,
        color: u32,
        text: NotificationText,
        now: Instant,
    ) -> Vec<HudPacket> {
        self.notifications.retain(|n| !n.over(now));
        if self.notifications.len() == HUD_NOTIFICATION_ENTRIES {
            self.notifications.pop_front();
        }
        let entry = Notification {
            owner,
            at: now,
            duration_ms,
            color,
            text,
        };
        let packet = Self::notification_packet(&entry, now);
        self.notifications.push_back(entry);
        packet.into_iter().collect()
    }

    /// Sent even when all of them are over here: a row still resending on the lane would otherwise arrive after this
    /// and show for its whole time.
    pub(crate) fn clear_notifications(&mut self) -> Vec<HudPacket> {
        if self.notifications.is_empty() {
            return Vec::new();
        }
        self.notifications.clear();
        vec![HudPacket::NotificationClear]
    }

    /// The same look sends nothing, so a script may rewrite a gauge every tick; the writer still takes it over.
    pub(crate) fn set_gauge(&mut self, owner: HudOwner, slot: u8, look: GaugeLook) -> Vec<HudPacket> {
        let gauge = &mut self.gauges[usize::from(slot)];
        let unchanged = gauge.as_ref().is_some_and(|g| g.look == look);
        *gauge = Some(Gauge { owner, look });
        if unchanged {
            return Vec::new();
        }
        vec![HudPacket::Gauge {
            slot,
            active: true,
            look,
        }]
    }

    pub(crate) fn clear_gauge(&mut self, slot: u8) -> Vec<HudPacket> {
        let shown = self.gauges[usize::from(slot)].take().is_some();
        shown.then(|| no_gauge(slot)).into_iter().collect()
    }

    /// The same fields send nothing, as for a gauge.
    pub(crate) fn set_speedometer(&mut self, owner: HudOwner, fuel: u16, lock: u8) -> Vec<HudPacket> {
        let unchanged = self
            .speedometer
            .as_ref()
            .is_some_and(|s| s.fuel == fuel && s.lock == lock);
        self.speedometer = Some(Speedometer { owner, fuel, lock });
        if unchanged {
            return Vec::new();
        }
        vec![HudPacket::Speedometer { fuel, lock }]
    }

    pub(crate) fn clear_speedometer(&mut self) -> Vec<HudPacket> {
        let shown = self.speedometer.take().is_some();
        shown.then_some(NO_SPEEDOMETER).into_iter().collect()
    }

    /// Hides or shows the components in `components` (`GAME_HUD_*` bits). The same state sends nothing; a hidden
    /// component changes hands to `owner` either way.
    pub(crate) fn set_game_hud(&mut self, owner: HudOwner, components: u16, visible: bool) -> Vec<HudPacket> {
        let before = self.game_hud_hidden();
        for (bit, entry) in self.game_hud_hidden.iter_mut().enumerate() {
            if components & (1 << bit) != 0 {
                *entry = (!visible).then_some(owner);
            }
        }
        self.game_hud_packet(before)
    }

    /// The components hidden here, as `GAME_HUD_*` bits.
    pub(crate) fn game_hud_hidden(&self) -> u16 {
        let bits = self.game_hud_hidden.iter().enumerate();
        bits.filter(|(_, owner)| owner.is_some())
            .fold(0, |mask, (bit, _)| mask | 1 << bit)
    }

    fn game_hud_packet(&self, before: u16) -> Vec<HudPacket> {
        let hidden = self.game_hud_hidden();
        (hidden != before)
            .then_some(HudPacket::GameHud { hidden })
            .into_iter()
            .collect()
    }

    /// The same action and text send nothing, so a script may repeat it every tick; the writer still takes it over.
    pub(crate) fn show_action_prompt(
        &mut self,
        owner: HudOwner,
        action_id: u32,
        text: ActionPromptText,
    ) -> Vec<HudPacket> {
        let unchanged = self
            .action_prompt
            .as_ref()
            .is_some_and(|p| p.action_id == action_id && p.text == text);
        self.action_prompt = Some(ActionPrompt { owner, action_id, text });
        if unchanged {
            return Vec::new();
        }
        vec![HudPacket::ActionPrompt {
            active: true,
            action_id,
            text,
        }]
    }

    pub(crate) fn hide_action_prompt(&mut self) -> Vec<HudPacket> {
        let shown = self.action_prompt.take().is_some();
        shown.then_some(NO_ACTION_PROMPT).into_iter().collect()
    }

    /// A prompt without its action promises a key that does nothing.
    pub(crate) fn hide_action_prompt_of(&mut self, action_id: u32) -> Vec<HudPacket> {
        if self.action_prompt.as_ref().is_some_and(|p| p.action_id == action_id) {
            return self.hide_action_prompt();
        }
        Vec::new()
    }

    /// Everything a newcomer has to get. What already ran out is dropped, not sent.
    pub(crate) fn snapshot(&self, now: Instant) -> Vec<HudPacket> {
        let mut packets = Vec::new();
        packets.extend(
            self.announcement
                .as_ref()
                .and_then(|a| Self::announcement_packet(a, now)),
        );
        packets.extend(self.countdown.as_ref().and_then(|c| Self::countdown_packet(c, now)));
        for (slot, line) in self.status.iter().enumerate() {
            if let Some(line) = line {
                packets.push(HudPacket::StatusLine {
                    slot: slot as u8, // < HUD_STATUS_SLOTS
                    active: true,
                    color: line.color,
                    label: line.label,
                    text: line.text,
                });
            }
        }
        packets.extend(self.kill_feed.iter().filter_map(|e| Self::kill_feed_packet(e, now)));
        packets.extend(self.progress.as_ref().map(|p| Self::progress_packet(p, now)));
        packets.extend(
            self.notifications
                .iter()
                .filter_map(|n| Self::notification_packet(n, now)),
        );
        for (slot, gauge) in self.gauges.iter().enumerate() {
            if let Some(gauge) = gauge {
                packets.push(HudPacket::Gauge {
                    slot: slot as u8, // < HUD_GAUGE_SLOTS
                    active: true,
                    look: gauge.look,
                });
            }
        }
        packets.extend(self.speedometer.as_ref().map(|s| HudPacket::Speedometer {
            fuel: s.fuel,
            lock: s.lock,
        }));
        packets.extend(self.game_hud_packet(0));
        packets
    }

    /// Takes down what `owner` wrote and is still its own. The wire has no way to remove one row of a feed or of
    /// notifications, so a partial removal clears them and adds the rest back with their ages.
    pub(crate) fn remove_owner(&mut self, owner: HudOwner, now: Instant) -> Vec<HudPacket> {
        let mut packets = Vec::new();
        if self.announcement.as_ref().is_some_and(|a| a.owner == owner) {
            packets.extend(self.hide_announcement(now));
        }
        if self.countdown.as_ref().is_some_and(|c| c.owner == owner) {
            packets.extend(self.hide_countdown(now));
        }
        for slot in 0..HUD_STATUS_SLOTS {
            if self.status[slot].as_ref().is_some_and(|l| l.owner == owner) {
                packets.extend(self.clear_status_line(slot as u8)); // < HUD_STATUS_SLOTS
            }
        }
        if self.kill_feed.iter().any(|e| e.owner == owner) {
            self.kill_feed.retain(|e| e.owner != owner);
            packets.push(HudPacket::KillFeedClear);
            packets.extend(self.kill_feed.iter().filter_map(|e| Self::kill_feed_packet(e, now)));
        }
        if self.progress.as_ref().is_some_and(|p| p.owner == owner) {
            packets.extend(self.hide_progress());
        }
        if self.notifications.iter().any(|n| n.owner == owner) {
            self.notifications.retain(|n| n.owner != owner);
            packets.push(HudPacket::NotificationClear);
            packets.extend(
                self.notifications
                    .iter()
                    .filter_map(|n| Self::notification_packet(n, now)),
            );
        }
        if self.action_prompt.as_ref().is_some_and(|p| p.owner == owner) {
            packets.extend(self.hide_action_prompt());
        }
        for slot in 0..HUD_GAUGE_SLOTS {
            if self.gauges[slot].as_ref().is_some_and(|g| g.owner == owner) {
                packets.extend(self.clear_gauge(slot as u8)); // < HUD_GAUGE_SLOTS
            }
        }
        if self.speedometer.as_ref().is_some_and(|s| s.owner == owner) {
            packets.extend(self.clear_speedometer());
        }
        let before = self.game_hud_hidden();
        for entry in &mut self.game_hud_hidden {
            if *entry == Some(owner) {
                *entry = None;
            }
        }
        packets.extend(self.game_hud_packet(before));
        packets
    }

    fn announcement_packet(a: &Announcement, now: Instant) -> Option<HudPacket> {
        Some(HudPacket::Announcement {
            active: true,
            remaining_ms: remaining_ms(a.until, now)?,
            color: a.color,
            title: a.title,
            subtitle: a.subtitle,
        })
    }

    fn countdown_packet(c: &Countdown, now: Instant) -> Option<HudPacket> {
        Some(HudPacket::Countdown {
            active: true,
            remaining_ms: remaining_ms(c.until, now)?,
            total_ms: c.total_ms,
            label: c.label,
        })
    }

    fn progress_packet(p: &Progress, now: Instant) -> HudPacket {
        let (from, remaining_ms) = p.now(now);
        HudPacket::Progress {
            active: true,
            from,
            to: p.to,
            remaining_ms,
            color: p.color,
            label: p.label,
        }
    }

    fn notification_packet(n: &Notification, now: Instant) -> Option<HudPacket> {
        (!n.over(now)).then_some(HudPacket::NotificationAdd {
            age_ms: now.saturating_duration_since(n.at).as_millis() as u32, // < duration_ms
            duration_ms: n.duration_ms,
            color: n.color,
            text: n.text,
        })
    }

    fn kill_feed_packet(e: &KillFeedEntry, now: Instant) -> Option<HudPacket> {
        let age = now.saturating_duration_since(e.at);
        (age < KILL_FEED_SHOW).then_some(HudPacket::KillFeedAdd {
            age_ms: age.as_millis() as u32, // < KILL_FEED_SHOW
            killer: e.killer,
            victim: e.victim,
            cause: e.cause,
            colors: e.colors,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: HudOwner = HudOwner(1);
    const B: HudOwner = HudOwner(2);

    fn field<const N: usize>(s: &str) -> [u8; N] {
        let mut f = [0u8; N];
        f[..s.len()].copy_from_slice(s.as_bytes());
        f
    }

    fn entry(s: &mut HudState, owner: HudOwner, victim: &str, now: Instant) -> Vec<HudPacket> {
        s.add_kill_feed(owner, field("killer"), field(victim), 24, (1, 2), now)
    }

    fn feed_victims(packets: &[HudPacket]) -> Vec<[u8; NAME_LEN]> {
        packets
            .iter()
            .filter_map(|p| match p {
                HudPacket::KillFeedAdd { victim, .. } => Some(*victim),
                _ => None,
            })
            .collect()
    }

    fn gauge(value: u16) -> GaugeLook {
        GaugeLook {
            icon: 1,
            value,
            color: 2,
            label: field("fuel"),
        }
    }

    #[test]
    fn an_unchanged_gauge_sends_nothing_but_changes_hands_and_goes_with_its_owner() {
        let (mut s, now) = (HudState::default(), Instant::now());
        assert_eq!(s.set_gauge(A, 2, gauge(500)).len(), 1);
        assert!(s.set_gauge(B, 2, gauge(500)).is_empty(), "same look");
        assert_eq!(s.set_gauge(B, 2, gauge(400)).len(), 1);
        assert!(s.remove_owner(A, now).is_empty(), "B took it over");
        assert_eq!(s.snapshot(now).len(), 1, "a newcomer gets the set");
        assert_eq!(s.remove_owner(B, now), vec![no_gauge(2)]);
        assert!(s.clear_gauge(2).is_empty(), "nothing left to clear");
        assert!(s.snapshot(now).is_empty());
    }

    #[test]
    fn the_speedometer_fields_reach_a_newcomer_and_go_with_their_owner() {
        let (mut s, now) = (HudState::default(), Instant::now());
        assert_eq!(
            s.set_speedometer(A, 300, 2),
            vec![HudPacket::Speedometer { fuel: 300, lock: 2 }]
        );
        assert!(s.set_speedometer(B, 300, 2).is_empty());
        assert_eq!(s.snapshot(now), vec![HudPacket::Speedometer { fuel: 300, lock: 2 }]);
        assert!(s.remove_owner(A, now).is_empty());
        assert_eq!(s.remove_owner(B, now), vec![NO_SPEEDOMETER]);
        assert!(s.clear_speedometer().is_empty());
    }

    #[test]
    fn hidden_game_hud_components_reach_a_newcomer_and_come_back_with_their_owner() {
        use crate::protocol::{GAME_HUD_MONEY, GAME_HUD_RADAR, GAME_HUD_WEAPON};
        let (mut s, now) = (HudState::default(), Instant::now());
        assert!(s.set_game_hud(A, GAME_HUD_RADAR, true).is_empty(), "shown already");
        assert_eq!(
            s.set_game_hud(A, GAME_HUD_RADAR | GAME_HUD_MONEY, false),
            vec![HudPacket::GameHud {
                hidden: GAME_HUD_RADAR | GAME_HUD_MONEY
            }]
        );
        assert!(
            s.set_game_hud(B, GAME_HUD_MONEY, false).is_empty(),
            "changes hands only"
        );
        assert_eq!(
            s.set_game_hud(B, GAME_HUD_WEAPON, false),
            vec![HudPacket::GameHud {
                hidden: GAME_HUD_RADAR | GAME_HUD_MONEY | GAME_HUD_WEAPON
            }]
        );
        assert_eq!(
            s.snapshot(now).last(),
            Some(&HudPacket::GameHud {
                hidden: s.game_hud_hidden()
            })
        );
        assert_eq!(
            s.remove_owner(B, now),
            vec![HudPacket::GameHud { hidden: GAME_HUD_RADAR }]
        );
        assert_eq!(
            s.set_game_hud(B, GAME_HUD_RADAR, true),
            vec![HudPacket::GameHud { hidden: 0 }]
        );
        assert!(s.snapshot(now).is_empty());
    }

    #[test]
    fn a_new_announcement_replaces_the_last_as_one_title_and_subtitle() {
        let (mut s, now) = (HudState::default(), Instant::now());
        s.show_announcement(A, Duration::from_secs(5), 1, field("old"), field("old sub"), now);
        let sent = s.show_announcement(A, Duration::from_secs(3), 2, field("new"), [0; 128], now);
        assert_eq!(
            sent,
            vec![HudPacket::Announcement {
                active: true,
                remaining_ms: 3000,
                color: 2,
                title: field("new"),
                subtitle: [0; 128],
            }]
        );
        assert_eq!(s.snapshot(now), sent, "the subtitle of the old one is gone with it");
    }

    #[test]
    fn a_snapshot_carries_what_is_left_and_drops_what_ran_out() {
        let (mut s, now) = (HudState::default(), Instant::now());
        s.show_announcement(A, Duration::from_secs(4), 1, field("t"), [0; 128], now);
        s.show_countdown(A, 60_000, field("round"), now);
        let later = now + Duration::from_secs(1);
        let packets = s.snapshot(later);
        assert!(matches!(packets[0], HudPacket::Announcement { remaining_ms: 3000, .. }));
        assert!(matches!(
            packets[1],
            HudPacket::Countdown {
                remaining_ms: 59_000,
                total_ms: 60_000,
                ..
            }
        ));
        let after_all = now + Duration::from_secs(61);
        assert!(s.snapshot(after_all).is_empty());
        assert!(s.hide_countdown(after_all).is_empty(), "the client already hid it");
    }

    #[test]
    fn the_feed_keeps_the_last_five_in_order_and_ages_out_of_a_snapshot() {
        let (mut s, now) = (HudState::default(), Instant::now());
        for victim in ["a", "b", "c", "d", "e", "f"] {
            entry(&mut s, A, victim, now);
        }
        let victims = feed_victims(&s.snapshot(now));
        let want: Vec<[u8; NAME_LEN]> = ["b", "c", "d", "e", "f"].iter().map(|v| field(v)).collect();
        assert_eq!(victims, want);
        let aged = s.snapshot(now + Duration::from_secs(10));
        assert!(matches!(aged[0], HudPacket::KillFeedAdd { age_ms: 10_000, .. }));
        assert!(s.snapshot(now + KILL_FEED_SHOW).is_empty());
    }

    #[test]
    fn a_feed_row_keeps_its_colors_in_a_snapshot_and_a_rebuild() {
        let (mut s, now) = (HudState::default(), Instant::now());
        s.add_kill_feed(A, field("k"), field("gone"), 24, (5, 6), now);
        s.add_kill_feed(B, field("k"), field("stays"), 24, (7, 8), now);
        let colors = |packets: &[HudPacket]| {
            packets
                .iter()
                .filter_map(|p| match p {
                    HudPacket::KillFeedAdd { colors, .. } => Some(*colors),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(colors(&s.snapshot(now)), vec![(5, 6), (7, 8)]);
        assert_eq!(colors(&s.remove_owner(A, now)), vec![(7, 8)]);
    }

    #[test]
    fn a_feed_entry_without_a_killer_keeps_an_empty_name() {
        let (mut s, now) = (HudState::default(), Instant::now());
        let sent = s.add_kill_feed(A, [0; NAME_LEN], field("v"), 54, (1, 2), now);
        assert!(matches!(
            sent[0],
            HudPacket::KillFeedAdd {
                killer: [0, ..],
                cause: 54,
                ..
            }
        ));
        assert!(!sent[0].is_critical(), "a feed row may be dropped under load");
        assert!(HudPacket::KillFeedClear.is_critical());
    }

    #[test]
    fn an_unchanged_status_line_sends_nothing_but_changes_hands() {
        let (mut s, now) = (HudState::default(), Instant::now());
        assert_eq!(s.set_status_line(A, 3, 1, field("score"), field("3 : 2")).len(), 1);
        assert!(s.set_status_line(B, 3, 1, field("score"), field("3 : 2")).is_empty());
        assert!(s.remove_owner(A, now).is_empty(), "no longer the owner's line");
        assert_eq!(s.remove_owner(B, now), vec![no_status_line(3)]);
        assert!(s.clear_status_line(3).is_empty(), "nothing left to clear");
    }

    #[test]
    fn a_stop_takes_down_only_the_entries_still_owned() {
        let (mut s, now) = (HudState::default(), Instant::now());
        s.show_announcement(A, Duration::from_secs(5), 1, field("a"), [0; 128], now);
        s.show_countdown(A, 5_000, [0; 64], now);
        s.show_countdown(B, 5_000, [0; 64], now);
        s.set_status_line(A, 0, 1, [0; 32], field("a"));
        s.set_status_line(B, 1, 1, [0; 32], field("b"));
        let packets = s.remove_owner(A, now);
        assert_eq!(packets, vec![NO_ANNOUNCEMENT, no_status_line(0)]);
        let left = s.snapshot(now);
        assert_eq!(left.len(), 2, "the countdown and the line of B stay: {left:?}");
    }

    #[test]
    fn a_stop_clears_the_feed_and_adds_back_the_rows_of_others() {
        let (mut s, now) = (HudState::default(), Instant::now());
        entry(&mut s, A, "a", now);
        entry(&mut s, B, "b", now);
        entry(&mut s, A, "c", now);
        let later = now + Duration::from_secs(2);
        let packets = s.remove_owner(A, later);
        assert_eq!(packets[0], HudPacket::KillFeedClear);
        assert_eq!(feed_victims(&packets), vec![field::<NAME_LEN>("b")]);
        assert!(matches!(packets[1], HudPacket::KillFeedAdd { age_ms: 2000, .. }));
        assert!(s.remove_owner(A, later).is_empty(), "nothing of A is left");
    }

    #[test]
    fn an_unchanged_action_prompt_sends_nothing_but_changes_hands() {
        let (mut s, now) = (HudState::default(), Instant::now());
        let sent = s.show_action_prompt(A, 9, field("Sit"));
        assert_eq!(
            sent,
            vec![HudPacket::ActionPrompt {
                active: true,
                action_id: 9,
                text: field("Sit"),
            }]
        );
        assert!(s.show_action_prompt(B, 9, field("Sit")).is_empty());
        assert!(s.remove_owner(A, now).is_empty(), "no longer the owner's prompt");
        assert_eq!(s.remove_owner(B, now), vec![NO_ACTION_PROMPT]);
        assert!(s.hide_action_prompt().is_empty(), "nothing left to hide");
    }

    #[test]
    fn a_new_action_prompt_replaces_the_last_in_its_one_slot() {
        let mut s = HudState::default();
        s.show_action_prompt(A, 9, field("Sit"));
        assert_eq!(s.show_action_prompt(A, 9, field("Stand")).len(), 1, "new text");
        assert_eq!(s.show_action_prompt(A, 8, field("Stand")).len(), 1, "new action");
        assert_eq!(s.hide_action_prompt(), vec![NO_ACTION_PROMPT]);
    }

    #[test]
    fn taking_an_action_back_hides_only_a_prompt_of_that_action() {
        let mut s = HudState::default();
        s.show_action_prompt(A, 9, field("Sit"));
        assert!(s.hide_action_prompt_of(8).is_empty());
        assert_eq!(s.hide_action_prompt_of(9), vec![NO_ACTION_PROMPT]);
        assert!(s.hide_action_prompt_of(9).is_empty());
    }

    fn progress(s: &mut HudState, owner: HudOwner, from: u16, to: u16, ms: u32, now: Instant) -> Vec<HudPacket> {
        s.show_progress(owner, (from, to, ms), 1, field("B"), now)
    }

    fn notify(s: &mut HudState, owner: HudOwner, text: &str, ms: u32, now: Instant) -> Vec<HudPacket> {
        s.add_notification(owner, ms, 1, field(text), now)
    }

    fn notification_texts(packets: &[HudPacket]) -> Vec<NotificationText> {
        packets
            .iter()
            .filter_map(|p| match p {
                HudPacket::NotificationAdd { text, .. } => Some(*text),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_moving_bar_is_one_packet_and_a_snapshot_carries_where_it_stands() {
        let (mut s, now) = (HudState::default(), Instant::now());
        let sent = progress(&mut s, A, 200, 1000, 4000, now);
        assert_eq!(sent.len(), 1);
        assert!(matches!(
            sent[0],
            HudPacket::Progress {
                active: true,
                from: 200,
                to: 1000,
                remaining_ms: 4000,
                ..
            }
        ));
        assert!(matches!(
            s.snapshot(now + Duration::from_secs(1))[0],
            HudPacket::Progress {
                from: 400,
                to: 1000,
                remaining_ms: 3000,
                ..
            }
        ));
        assert!(
            matches!(
                s.snapshot(now + Duration::from_secs(9))[0],
                HudPacket::Progress {
                    from: 1000,
                    to: 1000,
                    remaining_ms: 0,
                    ..
                }
            ),
            "it stays at its end: only the gamemode knows what comes next"
        );
    }

    #[test]
    fn a_bar_can_run_back_down() {
        let (mut s, now) = (HudState::default(), Instant::now());
        progress(&mut s, A, 800, 200, 3000, now);
        assert!(matches!(
            s.snapshot(now + Duration::from_secs(1))[0],
            HudPacket::Progress { from: 600, .. }
        ));
    }

    #[test]
    fn a_bar_repeated_standing_still_sends_nothing_but_changes_hands() {
        let (mut s, now) = (HudState::default(), Instant::now());
        assert_eq!(progress(&mut s, A, 500, 500, 0, now).len(), 1);
        assert!(progress(&mut s, B, 500, 500, 0, now).is_empty());
        assert_eq!(progress(&mut s, B, 600, 600, 0, now).len(), 1, "new value");
        assert_eq!(
            s.show_progress(B, (600, 600, 0), 2, field("B"), now).len(),
            1,
            "new color"
        );
        assert!(s.remove_owner(A, now).is_empty(), "no longer the owner's bar");
        assert_eq!(s.remove_owner(B, now), vec![NO_PROGRESS]);
        assert!(s.hide_progress().is_empty(), "nothing left to hide");

        progress(&mut s, A, 0, 1000, 1000, now);
        let later = now + Duration::from_secs(5);
        assert!(
            progress(&mut s, A, 1000, 1000, 0, later).is_empty(),
            "a bar that ran to its end already shows that"
        );
        assert_eq!(
            progress(&mut s, A, 0, 1000, 1000, later).len(),
            1,
            "a moving one restarts each time"
        );
    }

    #[test]
    fn notifications_keep_the_last_four_and_what_is_over_frees_its_place() {
        let (mut s, now) = (HudState::default(), Instant::now());
        for text in ["a", "b", "c", "d", "e"] {
            notify(&mut s, A, text, 5000, now);
        }
        let want: Vec<NotificationText> = ["b", "c", "d", "e"].iter().map(|t| field(t)).collect();
        assert_eq!(notification_texts(&s.snapshot(now)), want);

        let (mut s, now) = (HudState::default(), Instant::now());
        notify(&mut s, A, "long", 20_000, now);
        for text in ["a", "b", "c"] {
            notify(&mut s, A, text, 1000, now);
        }
        let later = now + Duration::from_secs(2);
        notify(&mut s, A, "new", 1000, later);
        let want: Vec<NotificationText> = ["long", "new"].iter().map(|t| field(t)).collect();
        assert_eq!(notification_texts(&s.snapshot(later)), want, "the long one stays");
    }

    #[test]
    fn a_snapshot_of_notifications_carries_their_age_and_drops_what_is_over() {
        let (mut s, now) = (HudState::default(), Instant::now());
        let sent = notify(&mut s, A, "a", 5000, now);
        assert!(!sent[0].is_critical(), "a new row may be dropped under load");
        assert!(HudPacket::NotificationClear.is_critical());
        let later = now + Duration::from_secs(2);
        assert!(matches!(
            s.snapshot(later)[0],
            HudPacket::NotificationAdd {
                age_ms: 2000,
                duration_ms: 5000,
                ..
            }
        ));
        let over = now + Duration::from_secs(5);
        assert!(s.snapshot(over).is_empty());
        assert_eq!(
            s.clear_notifications(),
            vec![HudPacket::NotificationClear],
            "over here, yet it may still be resending on the lane"
        );
        assert!(s.clear_notifications().is_empty(), "nothing left to clear");
    }

    #[test]
    fn a_stop_clears_notifications_and_adds_back_the_rows_of_others() {
        let (mut s, now) = (HudState::default(), Instant::now());
        notify(&mut s, A, "a", 5000, now);
        notify(&mut s, B, "b", 5000, now);
        let later = now + Duration::from_secs(1);
        let packets = s.remove_owner(A, later);
        assert_eq!(packets[0], HudPacket::NotificationClear);
        assert_eq!(
            notification_texts(&packets),
            vec![field::<HUD_NOTIFICATION_TEXT_LEN>("b")]
        );
        assert!(matches!(packets[1], HudPacket::NotificationAdd { age_ms: 1000, .. }));
        assert!(s.remove_owner(A, later).is_empty(), "nothing of A is left");

        let over = now + Duration::from_secs(9);
        assert_eq!(
            s.remove_owner(B, over),
            vec![HudPacket::NotificationClear],
            "over here, yet it may still be resending on the lane"
        );
    }

    #[test]
    fn hiding_what_is_not_shown_sends_nothing() {
        let (mut s, now) = (HudState::default(), Instant::now());
        assert!(s.hide_announcement(now).is_empty());
        assert!(s.hide_countdown(now).is_empty());
        assert!(s.clear_kill_feed().is_empty());
        assert!(s.hide_progress().is_empty());
        assert!(s.clear_notifications().is_empty());
    }
}
