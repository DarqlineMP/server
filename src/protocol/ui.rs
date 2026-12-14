//! UI packets: chat, dialogs, menus, offers, HUD, theme and input actions (docs/protocol/ui.md).

use super::*;

const PKT_CLIENT_CHAT: u8 = 0x07;

const PKT_CHAT_MESSAGE: u8 = 0x08;

const PKT_CLIENT_COMMAND: u8 = 0x19;

const PKT_SERVER_MESSAGE: u8 = 0x1A;

const PKT_PLAYER_NAMETAG: u8 = 0x74;

const PKT_PLAYER_LIST_ENTRY: u8 = 0x75;

const PKT_PLAYER_LIST_PING: u8 = 0xBE;

const PKT_PLAYER_LIST_SHOWN: u8 = 0xC6;

const PKT_DIALOG_TABLE_ROWS: u8 = 0x77;

const PKT_DIALOG_TABLE: u8 = 0x78;

const PKT_ACTION_PROMPT: u8 = 0x79;

const PKT_HUD_PROGRESS: u8 = 0x7A;

const PKT_HUD_NOTIFICATION_ADD: u8 = 0x7B;

const PKT_HUD_NOTIFICATION_CLEAR: u8 = 0x7C;

const PKT_DIALOG_FORM: u8 = 0x7D;

const PKT_DIALOG_FORM_RESPONSE: u8 = 0x7E;

const PKT_MENU_ITEMS: u8 = 0x7F;

const PKT_MENU_SHOW: u8 = 0x80;

const PKT_MENU_HIDE: u8 = 0x81;

const PKT_MENU_INPUT: u8 = 0x82;

const PKT_OFFER_SHOW: u8 = 0x83;

const PKT_OFFER_HIDE: u8 = 0x84;

const PKT_OFFER_RESPONSE: u8 = 0x85;

const PKT_OBJECTIVE_MARKER: u8 = 0x86;

const PKT_HUD_GAUGE: u8 = 0x87;

const PKT_HUD_SPEEDOMETER: u8 = 0x88;

const PKT_PLAYER_CHAT_BUBBLE: u8 = 0x89;

const PKT_GAME_HUD: u8 = 0xA7;

const PKT_UI_THEME: u8 = 0x61;

pub(super) const PKT_PLATFORM_KEYS: u8 = 0x62;

const PKT_ACTION_DECLARE: u8 = 0x63;

const PKT_ACTION_REMOVE: u8 = 0x64;

pub(super) const PKT_ACTION_INPUT: u8 = 0x65;

const PKT_DIALOG_SHOW: u8 = 0x69;

const PKT_DIALOG_HIDE: u8 = 0x6A;

const PKT_DIALOG_RESPONSE: u8 = 0x6B;

const PKT_HUD_ANNOUNCEMENT: u8 = 0x6C;

const PKT_HUD_COUNTDOWN: u8 = 0x6D;

const PKT_HUD_STATUS_LINE: u8 = 0x6E;

const PKT_HUD_KILL_FEED_ADD: u8 = 0x6F;

const PKT_HUD_KILL_FEED_CLEAR: u8 = 0x70;

/// Colored runs one `ServerMessage` line can carry.
pub const CHAT_SEGMENTS: usize = 16;

/// `ChatSegment.color` of a run in the theme's text color; any other value is 0xRRGGBB.
pub const CHAT_COLOR_DEFAULT: u32 = 0x0100_0000;

/// A player's color on the wire when it has none: the client draws the theme's text color.
pub const PLAYER_COLOR_DEFAULT: u32 = CHAT_COLOR_DEFAULT;

/// Most rows of one `PlayerListPing`: as many as fit one game datagram after the id and count.
pub const PLAYER_LIST_PING_MAX_ROWS: usize = (RELIABLE_BUNDLE_MAX_LEN - 2) / 6;

/// One colored run of a `ServerMessage`: it ends at byte `end` of the text and starts where the previous one ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChatSegment {
    pub end: u16,
    pub color: u32,
}

/// Whether `segments` split `text` exactly: rising ends on UTF-8 boundaries, the last at the end of the text, valid colors.
pub fn chat_segments_ok(text: &[u8; CHAT_LEN], segments: &[ChatSegment]) -> bool {
    let len = text.iter().position(|&b| b == 0).unwrap_or(CHAT_LEN);
    let boundary = |at: usize| at == len || (at < len && text[at] & 0xC0 != 0x80);
    let mut prev = 0;
    for s in segments {
        let end = usize::from(s.end);
        let color_ok = s.color <= UI_COLOR_MAX || s.color == CHAT_COLOR_DEFAULT;
        if end <= prev || end > len || !boundary(end) || !color_ok {
            return false;
        }
        prev = end;
    }
    segments.is_empty() || prev == len
}

/// Largest 0xRRGGBB value.
pub const UI_COLOR_MAX: u32 = 0x00FF_FFFF;

/// Platform actions on the wire, in `PlatformKeys.keys` order.
pub const PLATFORM_ACTIONS: usize = 3;

pub const UI_WIDGET_CHAT: u16 = 1 << 0;

pub const UI_WIDGET_NAMETAGS: u16 = 1 << 1;

pub const UI_WIDGET_CORNER_LABEL: u16 = 1 << 2;

pub const UI_WIDGET_PLAYER_LIST: u16 = 1 << 3;

pub const UI_WIDGET_ANNOUNCEMENT: u16 = 1 << 4;

pub const UI_WIDGET_COUNTDOWN: u16 = 1 << 5;

pub const UI_WIDGET_STATUS: u16 = 1 << 6;

pub const UI_WIDGET_KILL_FEED: u16 = 1 << 7;

/// Off by default: a mode that has its own speedometer does not get a second one.
pub const UI_WIDGET_SPEEDOMETER: u16 = 1 << 9;

/// The components of the game's own HUD, as bits of `UiTheme.game_hud` (shown) and `GameHud.hidden`.
pub const GAME_HUD_RADAR: u16 = 1 << 0;

pub const GAME_HUD_HEALTH: u16 = 1 << 1;

pub const GAME_HUD_ARMOR: u16 = 1 << 2;

pub const GAME_HUD_BREATH: u16 = 1 << 3;

pub const GAME_HUD_MONEY: u16 = 1 << 4;

/// The weapon icon with its ammo.
pub const GAME_HUD_WEAPON: u16 = 1 << 5;

pub const GAME_HUD_WANTED: u16 = 1 << 6;

/// The name of the area the player enters.
pub const GAME_HUD_ZONE_NAME: u16 = 1 << 7;

/// The game clock.
pub const GAME_HUD_CLOCK: u16 = 1 << 9;

/// The name of the radio station the player tunes to in a vehicle.
pub const GAME_HUD_RADIO: u16 = 1 << 10;

pub const GAME_HUD_ALL: u16 = (GAME_HUD_RADIO << 1) - 1;

/// The shape of the radar the built-in UI draws. The rectangles are wider than high, with a 45-degree corner at the
/// top right or with rounded corners.
pub const RADAR_SHAPE_CIRCLE: u8 = 0;

pub const RADAR_SHAPE_SQUARE: u8 = 1;

/// When the health, armor, breath, money and weapon of the game's HUD show: always, or on demand.
pub const HUD_SHOW_ALWAYS: u8 = 0;

/// How the components of the game's HUD stand in their own places: as the game arranges them, or in one column on the
/// right with the clock in the radar's corner.
pub const HUD_ARRANGEMENT_GAME: u8 = 0;

pub const RADAR_GRADIENT_VERTICAL: u8 = 1;

pub const RADAR_GRADIENT_HORIZONTAL: u8 = 2;

pub const RADAR_GRADIENT_DIAGONAL: u8 = 3;

pub const MONEY_FONT_TEXT: u8 = 1;

pub const MONEY_FONT_MONO: u8 = 2;

pub const MONEY_FONT_OXANIUM: u8 = 3;

/// How many components the game's own HUD has: the length of `UiTheme.game_hud_place` and `game_hud_scale`, which
/// take a component at the number of its `GAME_HUD_*` bit.
pub const GAME_HUD_COMPONENTS: usize = 11;

/// Where a component of the game's own HUD stands.
pub const HUD_PLACE_TOP_LEFT: u8 = 0;

pub const HUD_PLACE_TOP_CENTER: u8 = 1;

pub const HUD_PLACE_BOTTOM_CENTER: u8 = 4;

pub const VOICE_PLACE_TOP: u8 = 1;

pub const VOICE_PLACE_BOTTOM_LEFT: u8 = 2;

/// Bytes of the corner label's texts, with the NUL that ends them in their fields.
pub const UI_LABEL_LEN: usize = 32;

// `active` of a HUD packet; anything but 0 or 1 is malformed.
fn rd_active(byte: u8) -> Option<bool> {
    (byte <= 1).then_some(byte == 1)
}

// `color` of a HUD text: 0xRRGGBB or the theme's.
fn hud_color_ok(color: u32) -> bool {
    color <= UI_COLOR_MAX || color == HUD_COLOR_THEME
}

/// Fixed sizes of the `ActionDeclare` text fields, zero-padded.
pub const ACTION_NAME_LEN: usize = 32;

pub const ACTION_DESCRIPTION_LEN: usize = 64;

/// Fixed size of the `PlayerNametag` text, zero-padded and NUL-terminated; empty shows the player's name.
pub const NAMETAG_TEXT_LEN: usize = 64;

/// Fixed size of the `PlayerChatBubble` text, zero-padded and NUL-terminated.
pub const CHAT_BUBBLE_TEXT_LEN: usize = 256;

pub const DIALOG_TITLE_LEN: usize = 64;

pub const DIALOG_BUTTON_LEN: usize = 32;

pub const DIALOG_BODY_LEN: usize = 1024;

pub const DIALOG_INPUT_LEN: usize = 256;

/// Fixed sizes of the HUD text fields, zero-padded and NUL-terminated.
pub const HUD_ANNOUNCEMENT_TITLE_LEN: usize = 64;

pub const HUD_ANNOUNCEMENT_SUBTITLE_LEN: usize = 128;

pub const HUD_COUNTDOWN_LABEL_LEN: usize = 64;

pub const HUD_STATUS_LABEL_LEN: usize = 32;

pub const HUD_STATUS_TEXT_LEN: usize = 64;

pub const HUD_STATUS_SLOTS: usize = 8;

pub const ACTION_PROMPT_TEXT_LEN: usize = 64;

pub const HUD_PROGRESS_LABEL_LEN: usize = 64;

/// A full progress bar on the wire.
pub const HUD_PROGRESS_FULL: u16 = 1000;

pub const HUD_PROGRESS_MAX_MS: u32 = 3_600_000;

pub const HUD_NOTIFICATION_TEXT_LEN: usize = 96;

pub const HUD_NOTIFICATION_ENTRIES: usize = 4;

pub const HUD_NOTIFICATION_MAX_MS: u32 = 30_000;

pub const HUD_KILL_FEED_ENTRIES: usize = 5;

/// How long a client shows a feed row.
pub const HUD_KILL_FEED_SHOW_MS: u32 = 15_000;

/// `color` of a HUD text that takes the color of the theme.
pub const HUD_COLOR_THEME: u32 = u32::MAX;

/// The longest a script can show an announcement and run a countdown.
pub const HUD_ANNOUNCEMENT_MAX_MS: u32 = 300_000;

pub const HUD_COUNTDOWN_MAX_MS: u32 = 86_400_000;

pub const NAMETAG_DEFAULT_DISTANCE: f32 = 70.0;

pub const MAX_NAMETAG_DISTANCE: f32 = 300.0;

pub const CHAT_BUBBLE_MAX_MS: u32 = 3_600_000;

pub const DIALOG_MESSAGE: u8 = 0;

pub const DIALOG_LIST: u8 = 1;

pub const DIALOG_INPUT: u8 = 2;

/// Only in the server's record of an open dialog: a table travels in its own packets.
pub const DIALOG_TABLE: u8 = 3;

/// Only in the server's record of an open dialog: a form travels in its own packet.
pub const DIALOG_FORM: u8 = 4;

/// `DialogResponse.item` of a dialog without a row to choose.
pub const DIALOG_NO_ITEM: u16 = 0xFFFF;

/// Items a list dialog may have; they travel in the body, one per line.
pub const MAX_DIALOG_ITEMS: usize = 64;

pub const MAX_TABLE_COLUMNS: usize = 8;

pub const MAX_TABLE_ROWS: usize = 256;

pub const TABLE_COLUMN_TITLE_LEN: usize = 32;

/// Bytes of one cell's text.
pub const MAX_TABLE_CELL_LEN: usize = 63;

/// Two rows of the longest cells, so the largest table takes half the droppable queue and always fits an idle one.
pub const TABLE_ROWS_BODY_LEN: usize = 2 * MAX_TABLE_COLUMNS * (4 + MAX_TABLE_CELL_LEN);

pub const TABLE_ALIGN_LEFT: u8 = 0;

pub const TABLE_ALIGN_CENTER: u8 = 1;

pub const TABLE_ALIGN_RIGHT: u8 = 2;

/// The type of a form field and the tag of its value in an answer.
pub const FORM_FIELD_TEXT: u8 = 0;

pub const FORM_FIELD_NUMBER: u8 = 1;

pub const FORM_FIELD_SLIDER: u8 = 2;

pub const FORM_FIELD_CHECKBOX: u8 = 3;

pub const FORM_FIELD_SELECT: u8 = 4;

pub const MAX_FORM_FIELDS: usize = 16;

/// Bytes of a field's label or of one option of a select.
pub const MAX_FORM_LABEL_LEN: usize = 63;

pub const MAX_FORM_OPTIONS: usize = 32;

/// Bytes of a text field's value.
pub const MAX_FORM_TEXT_LEN: usize = 255;

/// Bounds of a number field or a slider, each way.
pub const MAX_FORM_NUMBER: f64 = 1e12;

pub const DIALOG_FORM_VALUES_LEN: usize = 1024;

pub const MAX_MENU_ITEMS: usize = 256;

/// Bytes of an item's label, of the value on its right and of its description.
pub const MAX_MENU_LABEL_LEN: usize = 63;

pub const MAX_MENU_VALUE_LEN: usize = 31;

pub const MAX_MENU_DESCRIPTION_LEN: usize = 127;

pub const MENU_ITEM_DISABLED: u8 = 1;

pub const MENU_ITEM_SUBMENU: u8 = 2;

pub const MENU_INPUT_HOVER: u8 = 0;

pub const MENU_INPUT_SELECT: u8 = 1;

pub const MENU_INPUT_BACK: u8 = 2;

/// `MenuInput.item` of a step back: it names no item.
pub const MENU_NO_ITEM: u16 = 0xFFFF;

pub const OFFER_TEXT_LEN: usize = 256;

pub const OFFER_DURATION_MIN_MS: u32 = 1000;

pub const OFFER_DURATION_MAX_MS: u32 = 300_000;

pub const MARKER_TEXT_LEN: usize = 64;

pub const HUD_GAUGE_SLOTS: usize = 6;

pub const HUD_GAUGE_LABEL_LEN: usize = 32;

/// `HudSpeedometer.fuel` without a value.
pub const HUD_SPEEDOMETER_NO_FUEL: u16 = 0xFFFF;

/// `HudSpeedometer.lock`.
pub const HUD_SPEEDOMETER_NO_LOCK: u8 = 0;

pub const HUD_SPEEDOMETER_UNLOCKED: u8 = 1;

pub const HUD_SPEEDOMETER_LOCKED: u8 = 2;

/// The built-in icons of markers and gauges, in wire order.
pub const UI_ICONS: [&str; 18] = [
    "pin", "target", "flag", "star", "skull", "person", "car", "house", "money", "heart", "shield", "food", "water",
    "energy", "fuel", "warning", "lock", "unlock",
];

/// `HudGauge.icon` without an icon.
pub const UI_ICON_NONE: u8 = 0xFF;

// The first byte of a cell: its text length, plus this flag when an RGB color follows.
const TABLE_CELL_COLORED: u8 = 0x80;

/// Appends one cell of a `DialogTableRows` body. The caller checked the length and the color.
pub fn put_table_cell(out: &mut Vec<u8>, text: &str, color: Option<u32>) {
    // Appends to the caller's buffer in place.
    let mut w = Writer(std::mem::take(out));
    match color {
        Some(rgb) => {
            w.u8(text.len() as u8 | TABLE_CELL_COLORED);
            w.u24(rgb);
        }
        None => w.u8(text.len() as u8),
    }
    w.bytes(text.as_bytes());
    *out = w.finish();
}

// Exactly `rows * columns` well-formed cells, then only padding.
fn table_body_ok(body: &[u8], rows: usize, columns: usize) -> bool {
    let mut at = 0;
    for _ in 0..rows * columns {
        let Some(&head) = body.get(at) else {
            return false;
        };
        let len = usize::from(head & !TABLE_CELL_COLORED);
        let text_at = at + 1 + if head & TABLE_CELL_COLORED != 0 { 3 } else { 0 };
        if len > MAX_TABLE_CELL_LEN || text_at + len > body.len() {
            return false;
        }
        at = text_at + len;
    }
    body[at..].iter().all(|&b| b == 0)
}

/// Appends one item of a `MenuItems` body. The caller checked the lengths.
pub fn put_menu_item(out: &mut Vec<u8>, flags: u8, label: &str, value: &str, description: &str) {
    // Appends to the caller's buffer in place.
    let mut w = Writer(std::mem::take(out));
    w.u8(flags);
    for text in [label, value, description] {
        w.u8(text.len() as u8);
        w.bytes(text.as_bytes());
    }
    *out = w.finish();
}

// Exactly `items` well-formed items, then only padding.
fn menu_body_ok(body: &[u8], items: usize) -> bool {
    let mut at = 0;
    for _ in 0..items {
        let Some(&flags) = body.get(at) else {
            return false;
        };
        if flags & !(MENU_ITEM_DISABLED | MENU_ITEM_SUBMENU) != 0 {
            return false;
        }
        at += 1;
        for (index, limit) in [MAX_MENU_LABEL_LEN, MAX_MENU_VALUE_LEN, MAX_MENU_DESCRIPTION_LEN]
            .into_iter()
            .enumerate()
        {
            let Some(&len) = body.get(at) else {
                return false;
            };
            let len = usize::from(len);
            if len > limit || (index == 0 && len == 0) || at + 1 + len > body.len() {
                return false;
            }
            at += 1 + len;
        }
    }
    body[at..].iter().all(|&b| b == 0)
}

/// How far `k` in `min + k * step` may stand off a whole number: covers the 9-decimal rounding of a fractional step and
/// float error. Holds because a step is at least `FORM_MIN_STEP` and 1e-9 of the larger bound.
pub const FORM_STEP_TOLERANCE: f64 = 1e-3;

/// The finest step of a number field or a slider.
pub const FORM_MIN_STEP: f64 = 1e-6;

/// `value` on the grid of `step` from `min`, or None when it is off the grid. A step of 0 means no grid. A fractional
/// step's result is cut to 9 decimals, so 3 steps of 0.1 give 0.3.
pub fn form_number_on_grid(value: f64, min: f64, max: f64, step: f64) -> Option<f64> {
    if step == 0.0 {
        return Some(value);
    }
    let steps = (value - min) / step;
    let whole = steps.round();
    if (steps - whole).abs() > FORM_STEP_TOLERANCE {
        return None;
    }
    let exact = min + whole * step;
    let on_grid = if step.fract() == 0.0 {
        exact
    } else {
        (exact * 1e9).round() / 1e9
    };
    Some(on_grid.clamp(min, max))
}

/// One field of a `DialogForm` body. `tag` of a number is `FORM_FIELD_NUMBER` or `FORM_FIELD_SLIDER`.
#[derive(Debug, Clone, Copy)]
pub enum FormFieldBody<'a> {
    Text {
        max_len: u8,
        value: &'a str,
    },
    Number {
        tag: u8,
        min: f64,
        max: f64,
        step: f64,
        value: f64,
    },
    Checkbox {
        value: bool,
    },
    Select {
        options: &'a [String],
        value: u8,
    },
}

impl FormFieldBody<'_> {
    /// The most bytes the field's value takes in a `DialogFormResponse`.
    pub fn answer_len(&self) -> usize {
        match self {
            FormFieldBody::Text { max_len, .. } => 2 + usize::from(*max_len),
            FormFieldBody::Number { .. } => 1 + 8,
            FormFieldBody::Checkbox { .. } | FormFieldBody::Select { .. } => 2,
        }
    }
}

/// Appends one field of a `DialogForm` body. The caller checked the lengths, counts and ranges.
pub fn put_form_field(out: &mut Vec<u8>, label: &str, field: &FormFieldBody) {
    // Appends to the caller's buffer in place.
    let mut w = Writer(std::mem::take(out));
    let text = |w: &mut Writer, text: &str| {
        w.u8(text.len() as u8);
        w.bytes(text.as_bytes());
    };
    let tag = match field {
        FormFieldBody::Text { .. } => FORM_FIELD_TEXT,
        FormFieldBody::Number { tag, .. } => *tag,
        FormFieldBody::Checkbox { .. } => FORM_FIELD_CHECKBOX,
        FormFieldBody::Select { .. } => FORM_FIELD_SELECT,
    };
    w.u8(tag);
    text(&mut w, label);
    match field {
        FormFieldBody::Text { max_len, value } => {
            w.u8(*max_len);
            text(&mut w, value);
        }
        FormFieldBody::Number {
            min, max, step, value, ..
        } => {
            for number in [min, max, step, value] {
                w.put(*number);
            }
        }
        FormFieldBody::Checkbox { value } => w.u8(u8::from(*value)),
        FormFieldBody::Select { options, value } => {
            w.u8(options.len() as u8);
            w.u8(*value);
            for option in *options {
                text(&mut w, option);
            }
        }
    }
    *out = w.finish();
}

/// One value of a `DialogFormResponse`, as its tag says. `tag` of a number is `FORM_FIELD_NUMBER` or
/// `FORM_FIELD_SLIDER`; a number may be NaN, which no range takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FormAnswerValue<'a> {
    Text(&'a str),
    Number { tag: u8, value: f64 },
    Checkbox(bool),
    Select(u8),
}

/// The `count` tagged values of a `DialogFormResponse`, then only padding. None when a value runs past the buffer, a tag
/// is unknown, a text holds NUL or is not UTF-8, a checkbox is other than 0 or 1, or a non-zero byte follows the last
/// value. Which values the open form takes and their limits are the form's.
pub fn read_form_answer(values: &[u8], count: u8) -> Option<Vec<FormAnswerValue<'_>>> {
    let mut r = Reader::new(values);
    let mut out = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let value = match r.u8()? {
            FORM_FIELD_TEXT => {
                let len = r.u8()?;
                let text = r.take(usize::from(len))?;
                if text.contains(&0) {
                    return None;
                }
                FormAnswerValue::Text(std::str::from_utf8(text).ok()?)
            }
            tag @ (FORM_FIELD_NUMBER | FORM_FIELD_SLIDER) => FormAnswerValue::Number {
                tag,
                value: f64::from_le_bytes(r.array()?),
            },
            FORM_FIELD_CHECKBOX => FormAnswerValue::Checkbox(match r.u8()? {
                0 => false,
                1 => true,
                _ => return None,
            }),
            FORM_FIELD_SELECT => FormAnswerValue::Select(r.u8()?),
            _ => return None,
        };
        out.push(value);
    }
    r.rest().iter().all(|&b| b == 0).then_some(out)
}

/// Whether a marker's fields are drawable.
pub fn marker_ok(icon: u8, color: u32, pos: [f32; 3], attach_kind: u8) -> bool {
    usize::from(icon) < UI_ICONS.len()
        && hud_color_ok(color)
        && pos.iter().all(|v| v.is_finite())
        && attach_kind <= ATTACH_VEHICLE
}

/// Whether a player's color is one the client draws.
pub fn player_color_ok(color: u32) -> bool {
    color <= UI_COLOR_MAX || color == PLAYER_COLOR_DEFAULT
}

/// Whether a nametag draw distance is drawable.
pub fn nametag_distance_ok(distance: f32) -> bool {
    distance > 0.0 && distance <= MAX_NAMETAG_DISTANCE
}

// Key codes of input actions: Windows virtual-key codes, mouse buttons included (§ActionDeclare). A code outside this list
// or Esc is never bindable; modifiers go with a real key only.
pub(crate) const KEY_BACKSPACE: u8 = 0x08;
pub(crate) const KEY_TAB: u8 = 0x09;
pub(crate) const KEY_ENTER: u8 = 0x0D;
pub(crate) const KEY_CAPSLOCK: u8 = 0x14;
pub(crate) const KEY_SPACE: u8 = 0x20;
pub(crate) const KEY_LEFT: u8 = 0x25;
pub(crate) const KEY_DOWN: u8 = 0x28;
pub(crate) const KEY_F1: u8 = 0x70;
pub(crate) const KEY_F2: u8 = 0x71;
pub(crate) const KEY_F5: u8 = 0x74;
pub(crate) const KEY_F7: u8 = 0x76;
pub(crate) const KEY_F8: u8 = 0x77;
pub(crate) const KEY_F11: u8 = 0x7A;
pub(crate) const KEY_F12: u8 = 0x7B;
pub(crate) const KEY_LEFT_SHIFT: u8 = 0xA0;
pub(crate) const KEY_LEFT_CTRL: u8 = 0xA2;
pub(crate) const KEY_LEFT_ALT: u8 = 0xA4;
pub(crate) const KEY_MOUSE_LEFT: u8 = 0x01;
pub(crate) const KEY_MOUSE_RIGHT: u8 = 0x02;
pub(crate) const KEY_MOUSE_MIDDLE: u8 = 0x04;

pub(crate) const NAMED_KEYS: [(&str, u8); 52] = [
    ("Backspace", KEY_BACKSPACE),
    ("Tab", KEY_TAB),
    ("Enter", KEY_ENTER),
    ("CapsLock", KEY_CAPSLOCK),
    ("Space", KEY_SPACE),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", KEY_LEFT),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", KEY_DOWN),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("LeftShift", KEY_LEFT_SHIFT),
    ("LeftCtrl", KEY_LEFT_CTRL),
    ("LeftAlt", KEY_LEFT_ALT),
    ("RightShift", 0xA1),
    ("RightCtrl", 0xA3),
    ("RightAlt", 0xA5),
    ("Numpad0", 0x60),
    ("Numpad1", 0x61),
    ("Numpad2", 0x62),
    ("Numpad3", 0x63),
    ("Numpad4", 0x64),
    ("Numpad5", 0x65),
    ("Numpad6", 0x66),
    ("Numpad7", 0x67),
    ("Numpad8", 0x68),
    ("Numpad9", 0x69),
    ("NumpadMultiply", 0x6A),
    ("NumpadAdd", 0x6B),
    ("NumpadSubtract", 0x6D),
    ("NumpadDecimal", 0x6E),
    ("NumpadDivide", 0x6F),
    // The punctuation keys by their place on a US keyboard, whatever a layout prints on them.
    ("Semicolon", 0xBA),
    ("Equals", 0xBB),
    ("Comma", 0xBC),
    ("Minus", 0xBD),
    ("Period", 0xBE),
    ("Slash", 0xBF),
    ("Backquote", 0xC0),
    ("LeftBracket", 0xDB),
    ("Backslash", 0xDC),
    ("RightBracket", 0xDD),
    ("Apostrophe", 0xDE),
    ("MouseLeft", KEY_MOUSE_LEFT),
    ("MouseRight", KEY_MOUSE_RIGHT),
    ("MouseMiddle", KEY_MOUSE_MIDDLE),
    ("MouseX1", 0x05),
    ("MouseX2", 0x06),
];

/// A key code the wire may carry: the Windows virtual-key code of a bindable key. Esc is nobody's.
pub fn key_is_bindable(key: u8) -> bool {
    key.is_ascii_uppercase()
        || key.is_ascii_digit()
        || (KEY_F1..=KEY_F12).contains(&key)
        || NAMED_KEYS.iter().any(|&(_, k)| k == key)
}

pub(crate) const MOD_CTRL: u8 = 1;
pub(crate) const MOD_SHIFT: u8 = 2;
pub(crate) const MOD_ALT: u8 = 4;

/// Modifiers the wire may carry with a key: they go with a real key, not with none or with a modifier.
pub fn mods_fit_key(key: u8, mods: u8) -> bool {
    mods == 0 || (mods <= (MOD_CTRL | MOD_SHIFT | MOD_ALT) && key != 0 && !(KEY_LEFT_SHIFT..=0xA5).contains(&key))
}

impl Inbound {
    pub(super) fn decode_ui(id: u8, payload: &[u8]) -> Option<Inbound> {
        match id {
            PKT_CLIENT_CHAT => {
                let mut r = Reader::new(payload);
                let packet = Inbound::ClientChat {
                    event_id: r.u32()?,
                    text: r.chat()?,
                };
                r.finish(packet)
            }
            PKT_CLIENT_COMMAND => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let text = r.chat()?;
                let packet = Inbound::ClientCommand { event_id, text };
                r.finish(packet)
            }
            PKT_DIALOG_RESPONSE => {
                let mut r = Reader::new(payload);
                let packet = Inbound::DialogResponse {
                    event_id: r.u32()?,
                    dialog_id: r.u32()?,
                    rev: r.u32()?,
                    button: r.u8()?,
                    item: r.u16()?,
                    text: r.array()?,
                };
                r.finish(packet)
            }
            PKT_DIALOG_FORM_RESPONSE => {
                let mut r = Reader::new(payload);
                let packet = Inbound::DialogFormResponse {
                    event_id: r.u32()?,
                    dialog_id: r.u32()?,
                    button: r.u8()?,
                    count: r.u8()?,
                    values: r.array()?,
                };
                r.finish(packet)
            }
            PKT_OFFER_RESPONSE => {
                let mut r = Reader::new(payload);
                let packet = Inbound::OfferResponse {
                    event_id: r.u32()?,
                    offer_id: r.u32()?,
                    accept: r.u8()?,
                };
                r.finish(packet)
            }
            PKT_MENU_INPUT => {
                let mut r = Reader::new(payload);
                let packet = Inbound::MenuInput {
                    event_id: r.u32()?,
                    menu_id: r.u32()?,
                    action: r.u8()?,
                    item: u16::from_le_bytes([r.u8()?, r.u8()?]),
                };
                r.finish(packet)
            }
            PKT_PLAYER_LIST_SHOWN => {
                let mut r = Reader::new(payload);
                let packet = Inbound::PlayerListShown {
                    event_id: r.u32()?,
                    rows: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_ACTION_INPUT => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let action_id = r.u32()?;
                let pressed = match r.u8()? {
                    0 => false,
                    1 => true,
                    _ => return None,
                };
                let packet = Inbound::ActionInput {
                    event_id,
                    action_id,
                    pressed,
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
    pub(super) fn encode_ui(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Inbound::ClientChat { event_id, text } => {
                let mut b = Writer::new(PKT_CLIENT_CHAT);
                b.put(event_id);
                b.bytes(&text);
                b.finish()
            }
            Inbound::ActionInput {
                event_id,
                action_id,
                pressed,
            } => {
                let mut b = Writer::new(PKT_ACTION_INPUT);
                b.put(event_id);
                b.put(action_id);
                b.u8(u8::from(pressed));
                b.finish()
            }
            Inbound::DialogResponse {
                event_id,
                dialog_id,
                rev,
                button,
                item,
                text,
            } => {
                let mut b = Writer::new(PKT_DIALOG_RESPONSE);
                b.put(event_id);
                b.put(dialog_id);
                b.put(rev);
                b.u8(button);
                b.put(item);
                b.bytes(&text);
                b.finish()
            }
            Inbound::DialogFormResponse {
                event_id,
                dialog_id,
                button,
                count,
                values,
            } => {
                let mut b = Writer::new(PKT_DIALOG_FORM_RESPONSE);
                b.put(event_id);
                b.put(dialog_id);
                b.u8(button);
                b.u8(count);
                b.bytes(&values);
                b.finish()
            }
            Inbound::MenuInput {
                event_id,
                menu_id,
                action,
                item,
            } => {
                let mut b = Writer::new(PKT_MENU_INPUT);
                b.put(event_id);
                b.put(menu_id);
                b.u8(action);
                b.put(item);
                b.finish()
            }
            Inbound::OfferResponse {
                event_id,
                offer_id,
                accept,
            } => {
                let mut b = Writer::new(PKT_OFFER_RESPONSE);
                b.put(event_id);
                b.put(offer_id);
                b.u8(accept);
                b.finish()
            }
            Inbound::PlayerListShown { event_id, rows } => {
                let mut b = Writer::new(PKT_PLAYER_LIST_SHOWN);
                b.put(event_id);
                b.put(rows);
                b.finish()
            }
            Inbound::ClientCommand { event_id, text } => {
                let mut b = Writer::new(PKT_CLIENT_COMMAND);
                b.put(event_id);
                b.bytes(&text);
                b.finish()
            }
            _ => return None,
        })
    }
}

impl Outbound {
    pub(super) fn encode_ui(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Outbound::ChatMessage {
                id,
                event_id,
                name,
                color,
                ref text,
            } => {
                let mut b = Writer::new(PKT_CHAT_MESSAGE);
                b.put(id);
                b.put(event_id);
                b.bytes(&name);
                b.put(color);
                b.bytes(&text[..]);
                b.finish()
            }
            Outbound::ServerMessage {
                event_id,
                ref text,
                segment_count,
                segments,
            } => {
                let mut b = Writer::new(PKT_SERVER_MESSAGE);
                b.put(event_id);
                b.bytes(&text[..]);
                b.u8(segment_count);
                for s in segments {
                    b.put(s.end);
                    b.put(s.color);
                }
                b.finish()
            }
            Outbound::UiTheme { event_id, theme } => {
                let mut b = Writer::new(PKT_UI_THEME);
                b.put(event_id);
                b.put(theme.widgets);
                b.put(theme.game_hud);
                b.put(theme.game_hud_core);
                b.bytes(&[
                    theme.font,
                    theme.font_size,
                    theme.chat_rows,
                    theme.style_kill_feed,
                    theme.style_status,
                    theme.style_countdown,
                    theme.style_game_hud,
                    theme.speed_unit,
                    theme.voice_place,
                ]);
                for v in [theme.chat_width, theme.opacity, theme.glow] {
                    b.put(v);
                }
                for c in [
                    theme.color_text,
                    theme.color_name,
                    theme.color_time,
                    theme.color_line,
                    theme.color_accent,
                    theme.color_panel,
                    theme.color_icon,
                    theme.color_health,
                    theme.color_armor,
                    theme.color_breath,
                    theme.color_money,
                ] {
                    b.put(c);
                }
                b.bytes(&theme.game_hud_place);
                b.bytes(&theme.game_hud_scale);
                b.bytes(&[theme.radar_shape, theme.radar_frame, theme.radar_frame_gradient]);
                b.put(theme.color_radar_frame);
                b.put(theme.color_radar_frame_end);
                b.bytes(&[
                    theme.font_money,
                    theme.hud_show,
                    theme.hud_arrangement,
                    theme.radar_zoom,
                    theme.radar_zoom_out,
                    theme.radar_rotation,
                    theme.player_list_ping,
                ]);
                for field in [&theme.label, &theme.label_accent, &theme.label_note] {
                    let len = field.iter().position(|&c| c == 0).unwrap_or(UI_LABEL_LEN);
                    b.u8(len as u8); // < UI_LABEL_LEN: the facade checked
                    b.bytes(&field[..len]);
                }
                b.finish()
            }
            Outbound::PlatformKeys { event_id, keys } => {
                let mut b = Writer::new(PKT_PLATFORM_KEYS);
                b.put(event_id);
                b.bytes(&keys);
                b.finish()
            }
            Outbound::ActionDeclare {
                event_id,
                action_id,
                default_key,
                default_mods,
                name,
                description,
            } => {
                let mut b = Writer::new(PKT_ACTION_DECLARE);
                b.put(event_id);
                b.put(action_id);
                b.u8(default_key);
                b.u8(default_mods);
                b.bytes(&name);
                b.bytes(&description);
                b.finish()
            }
            Outbound::ActionRemove { event_id, action_id } => {
                let mut b = Writer::new(PKT_ACTION_REMOVE);
                b.put(event_id);
                b.put(action_id);
                b.finish()
            }
            Outbound::DialogShow {
                event_id,
                dialog_id,
                kind,
                title,
                button1,
                button2,
                ref body,
            } => {
                let mut b = Writer::new(PKT_DIALOG_SHOW);
                b.put(event_id);
                b.put(dialog_id);
                b.u8(kind);
                b.bytes(&title);
                b.bytes(&button1);
                b.bytes(&button2);
                b.bytes(&body[..]);
                b.finish()
            }
            Outbound::DialogForm {
                event_id,
                dialog_id,
                count,
                title,
                button1,
                button2,
                ref body,
            } => {
                let mut b = Writer::new(PKT_DIALOG_FORM);
                b.put(event_id);
                b.put(dialog_id);
                b.u8(count);
                b.bytes(&title);
                b.bytes(&button1);
                b.bytes(&button2);
                b.bytes(&body[..]);
                b.finish()
            }
            Outbound::DialogHide { event_id, dialog_id } => {
                let mut b = Writer::new(PKT_DIALOG_HIDE);
                b.put(event_id);
                b.put(dialog_id);
                b.finish()
            }
            Outbound::MenuItems {
                event_id,
                menu_id,
                first_item,
                item_count,
                ref body,
            } => {
                let mut b = Writer::new(PKT_MENU_ITEMS);
                b.put(event_id);
                b.put(menu_id);
                b.put(first_item);
                b.u8(item_count);
                b.bytes(&body[..]);
                b.finish()
            }
            Outbound::MenuShow {
                event_id,
                menu_id,
                items,
                selected,
                nested,
                title,
            } => {
                let mut b = Writer::new(PKT_MENU_SHOW);
                b.put(event_id);
                b.put(menu_id);
                b.put(items);
                b.put(selected);
                b.u8(nested as u8);
                b.bytes(&title);
                b.finish()
            }
            Outbound::MenuHide { event_id, menu_id } => {
                let mut b = Writer::new(PKT_MENU_HIDE);
                b.put(event_id);
                b.put(menu_id);
                b.finish()
            }
            Outbound::OfferShow {
                event_id,
                offer_id,
                remaining_ms,
                title,
                ref text,
                accept,
                decline,
            } => {
                let mut b = Writer::new(PKT_OFFER_SHOW);
                b.put(event_id);
                b.put(offer_id);
                b.put(remaining_ms);
                b.bytes(&title);
                b.bytes(&text[..]);
                b.bytes(&accept);
                b.bytes(&decline);
                b.finish()
            }
            Outbound::OfferHide { event_id, offer_id } => {
                let mut b = Writer::new(PKT_OFFER_HIDE);
                b.put(event_id);
                b.put(offer_id);
                b.finish()
            }
            Outbound::ObjectiveMarker {
                event_id,
                marker_id,
                active,
                icon,
                color,
                pos,
                attach_kind,
                attach_id,
                text,
            } => {
                let mut b = Writer::new(PKT_OBJECTIVE_MARKER);
                b.put(event_id);
                b.put(marker_id);
                b.u8(u8::from(active));
                b.u8(icon);
                b.put(color);
                b.vec3(&pos);
                b.u8(attach_kind);
                b.put(attach_id);
                b.bytes(&text);
                b.finish()
            }
            Outbound::HudGauge {
                event_id,
                slot,
                active,
                icon,
                value,
                color,
                label,
            } => {
                let mut b = Writer::new(PKT_HUD_GAUGE);
                b.put(event_id);
                b.u8(slot);
                b.u8(u8::from(active));
                b.u8(icon);
                b.put(value);
                b.put(color);
                b.bytes(&label);
                b.finish()
            }
            Outbound::HudSpeedometer { event_id, fuel, lock } => {
                let mut b = Writer::new(PKT_HUD_SPEEDOMETER);
                b.put(event_id);
                b.put(fuel);
                b.u8(lock);
                b.finish()
            }
            Outbound::GameHud { event_id, hidden } => {
                let mut b = Writer::new(PKT_GAME_HUD);
                b.put(event_id);
                b.put(hidden);
                b.finish()
            }
            Outbound::DialogTableRows {
                event_id,
                dialog_id,
                rev,
                first_row,
                row_count,
                columns,
                ref body,
            } => {
                let mut b = Writer::new(PKT_DIALOG_TABLE_ROWS);
                b.put(event_id);
                b.put(dialog_id);
                b.put(rev);
                b.put(first_row);
                b.u8(row_count);
                b.u8(columns);
                b.bytes(&body[..]);
                b.finish()
            }
            Outbound::DialogTable {
                event_id,
                dialog_id,
                rev,
                passive,
                columns,
                rows,
                title,
                button1,
                button2,
                align,
                ref column_titles,
            } => {
                let mut b = Writer::new(PKT_DIALOG_TABLE);
                b.put(event_id);
                b.put(dialog_id);
                b.put(rev);
                b.u8(passive as u8);
                b.u8(columns);
                b.put(rows);
                b.bytes(&title);
                b.bytes(&button1);
                b.bytes(&button2);
                b.bytes(&align);
                for column_title in column_titles.iter() {
                    b.bytes(column_title);
                }
                b.finish()
            }
            Outbound::HudAnnouncement {
                event_id,
                active,
                remaining_ms,
                color,
                title,
                subtitle,
            } => {
                let mut b = Writer::new(PKT_HUD_ANNOUNCEMENT);
                b.put(event_id);
                b.u8(u8::from(active));
                b.put(remaining_ms);
                b.put(color);
                b.bytes(&title);
                b.bytes(&subtitle);
                b.finish()
            }
            Outbound::HudCountdown {
                event_id,
                active,
                remaining_ms,
                total_ms,
                label,
            } => {
                let mut b = Writer::new(PKT_HUD_COUNTDOWN);
                b.put(event_id);
                b.u8(u8::from(active));
                b.put(remaining_ms);
                b.put(total_ms);
                b.bytes(&label);
                b.finish()
            }
            Outbound::HudStatusLine {
                event_id,
                slot,
                active,
                color,
                label,
                text,
            } => {
                let mut b = Writer::new(PKT_HUD_STATUS_LINE);
                b.put(event_id);
                b.u8(slot);
                b.u8(u8::from(active));
                b.put(color);
                b.bytes(&label);
                b.bytes(&text);
                b.finish()
            }
            Outbound::HudKillFeedAdd {
                event_id,
                age_ms,
                killer,
                victim,
                cause,
                killer_color,
                victim_color,
            } => {
                let mut b = Writer::new(PKT_HUD_KILL_FEED_ADD);
                b.put(event_id);
                b.put(age_ms);
                b.bytes(&killer);
                b.bytes(&victim);
                b.u8(cause);
                b.put(killer_color);
                b.put(victim_color);
                b.finish()
            }
            Outbound::HudKillFeedClear { event_id } => {
                let mut b = Writer::new(PKT_HUD_KILL_FEED_CLEAR);
                b.put(event_id);
                b.finish()
            }
            Outbound::HudProgress {
                event_id,
                active,
                from,
                to,
                remaining_ms,
                color,
                label,
            } => {
                let mut b = Writer::new(PKT_HUD_PROGRESS);
                b.put(event_id);
                b.u8(u8::from(active));
                b.put(from);
                b.put(to);
                b.put(remaining_ms);
                b.put(color);
                b.bytes(&label);
                b.finish()
            }
            Outbound::HudNotificationAdd {
                event_id,
                age_ms,
                duration_ms,
                color,
                text,
            } => {
                let mut b = Writer::new(PKT_HUD_NOTIFICATION_ADD);
                b.put(event_id);
                b.put(age_ms);
                b.put(duration_ms);
                b.put(color);
                b.bytes(&text);
                b.finish()
            }
            Outbound::HudNotificationClear { event_id } => {
                let mut b = Writer::new(PKT_HUD_NOTIFICATION_CLEAR);
                b.put(event_id);
                b.finish()
            }
            Outbound::ActionPrompt {
                event_id,
                active,
                action_id,
                text,
            } => {
                let mut b = Writer::new(PKT_ACTION_PROMPT);
                b.put(event_id);
                b.u8(u8::from(active));
                b.put(action_id);
                b.bytes(&text);
                b.finish()
            }
            Outbound::PlayerNametag {
                id,
                player_token,
                event_id,
                shown,
                distance,
                text,
                color,
                name,
            } => {
                let mut b = Writer::new(PKT_PLAYER_NAMETAG);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                b.u8(shown as u8);
                b.put(distance);
                b.bytes(&text);
                b.put(color);
                b.bytes(&name);
                b.finish()
            }
            Outbound::PlayerChatBubble {
                id,
                player_token,
                event_id,
                time_ms,
                distance,
                color,
                ref text,
            } => {
                let mut b = Writer::new(PKT_PLAYER_CHAT_BUBBLE);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                b.put(time_ms);
                b.put(distance);
                b.put(color);
                b.bytes(&text[..]);
                b.finish()
            }
            Outbound::PlayerListEntry {
                id,
                event_id,
                listed,
                name,
                color,
            } => {
                let mut b = Writer::new(PKT_PLAYER_LIST_ENTRY);
                b.put(id);
                b.put(event_id);
                b.u8(listed as u8);
                b.bytes(&name);
                b.put(color);
                b.finish()
            }
            Outbound::PlayerListPing { ref rows } => {
                let mut b = Writer::new(PKT_PLAYER_LIST_PING);
                b.u8(rows.len() as u8); // 1..=PLAYER_LIST_PING_MAX_ROWS: the roster splits
                for &(id, ms) in rows {
                    b.put(id);
                    b.put(ms);
                }
                b.finish()
            }
            _ => return None,
        })
    }
    pub(super) fn decode_ui(id: u8, payload: &[u8]) -> Option<Outbound> {
        match id {
            PKT_CHAT_MESSAGE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::ChatMessage {
                    id: r.u32()?,
                    event_id: r.u32()?,
                    name: r.name()?,
                    color: r.u32().filter(|&c| player_color_ok(c))?,
                    text: Box::new(r.chat()?),
                };
                r.finish(packet)
            }
            PKT_SERVER_MESSAGE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let text = r.chat()?;
                let segment_count = r.u8()?;
                if usize::from(segment_count) > CHAT_SEGMENTS {
                    return None;
                }
                let mut segments = [ChatSegment::default(); CHAT_SEGMENTS];
                for s in &mut segments {
                    *s = ChatSegment {
                        end: r.u16()?,
                        color: r.u32()?,
                    };
                }
                if !chat_segments_ok(&text, &segments[..usize::from(segment_count)]) {
                    return None;
                }
                r.finish(Outbound::ServerMessage {
                    event_id,
                    text: Box::new(text),
                    segment_count,
                    segments,
                })
            }
            PKT_UI_THEME => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let mut theme = UiTheme {
                    widgets: r.u16()?,
                    game_hud: r.u16()?,
                    game_hud_core: r.u16()?,
                    game_hud_place: [0; GAME_HUD_COMPONENTS],
                    game_hud_scale: [0; GAME_HUD_COMPONENTS],
                    radar_shape: 0,
                    radar_frame: 0,
                    radar_frame_gradient: 0,
                    color_radar_frame: 0,
                    color_radar_frame_end: 0,
                    font_money: 0,
                    hud_show: 0,
                    hud_arrangement: 0,
                    radar_zoom: 0,
                    radar_zoom_out: 0,
                    radar_rotation: 0,
                    player_list_ping: 0,
                    font: r.u8()?,
                    font_size: r.u8()?,
                    chat_rows: r.u8()?,
                    style_kill_feed: r.u8()?,
                    style_status: r.u8()?,
                    style_countdown: r.u8()?,
                    style_game_hud: r.u8()?,
                    speed_unit: r.u8()?,
                    voice_place: r.u8()?,
                    chat_width: r.f32()?,
                    opacity: r.f32()?,
                    glow: r.f32()?,
                    color_text: r.u32()?,
                    color_name: r.u32()?,
                    color_time: r.u32()?,
                    color_line: r.u32()?,
                    color_accent: r.u32()?,
                    color_panel: r.u32()?,
                    color_icon: r.u32()?,
                    color_health: r.u32()?,
                    color_armor: r.u32()?,
                    color_breath: r.u32()?,
                    color_money: r.u32()?,
                    label: [0; UI_LABEL_LEN],
                    label_accent: [0; UI_LABEL_LEN],
                    label_note: [0; UI_LABEL_LEN],
                };
                for place in &mut theme.game_hud_place {
                    *place = r.u8()?;
                }
                for scale in &mut theme.game_hud_scale {
                    *scale = r.u8()?;
                }
                theme.radar_shape = r.u8()?;
                theme.radar_frame = r.u8()?;
                theme.radar_frame_gradient = r.u8()?;
                theme.color_radar_frame = r.u32()?;
                theme.color_radar_frame_end = r.u32()?;
                theme.font_money = r.u8()?;
                theme.hud_show = r.u8()?;
                theme.hud_arrangement = r.u8()?;
                theme.radar_zoom = r.u8()?;
                theme.radar_zoom_out = r.u8()?;
                theme.radar_rotation = r.u8()?;
                theme.player_list_ping = r.u8()?;
                // The labels go as a length byte and that many bytes each.
                let mut text = || -> Option<[u8; UI_LABEL_LEN]> {
                    let len = usize::from(r.u8()?);
                    if len >= UI_LABEL_LEN {
                        return None;
                    }
                    let mut field = [0; UI_LABEL_LEN];
                    field[..len].copy_from_slice(r.take(len)?);
                    Some(field)
                };
                (theme.label, theme.label_accent, theme.label_note) = (text()?, text()?, text()?);
                if !theme.is_valid() {
                    return None;
                }
                r.finish(Outbound::UiTheme { event_id, theme })
            }
            PKT_PLATFORM_KEYS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let keys: [u8; PLATFORM_ACTIONS] = r.array()?;
                if !keys.iter().all(|&k| k == 0 || key_is_bindable(k)) {
                    return None;
                }
                r.finish(Outbound::PlatformKeys { event_id, keys })
            }
            PKT_ACTION_DECLARE => {
                let mut r = Reader::new(payload);
                let (event_id, action_id) = (r.u32()?, r.u32()?);
                let default_key = r.u8()?;
                if default_key != 0 && !key_is_bindable(default_key) {
                    return None;
                }
                let default_mods = r.u8()?;
                if !mods_fit_key(default_key, default_mods) {
                    return None;
                }
                let packet = Outbound::ActionDeclare {
                    event_id,
                    action_id,
                    default_key,
                    default_mods,
                    name: r.array()?,
                    description: r.array()?,
                };
                r.finish(packet)
            }
            PKT_ACTION_REMOVE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::ActionRemove {
                    event_id: r.u32()?,
                    action_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_DIALOG_SHOW => {
                let mut r = Reader::new(payload);
                let (event_id, dialog_id) = (r.u32()?, r.u32()?);
                let kind = r.u8()?;
                if kind > DIALOG_INPUT {
                    return None;
                }
                let packet = Outbound::DialogShow {
                    event_id,
                    dialog_id,
                    kind,
                    title: r.array()?,
                    button1: r.array()?,
                    button2: r.array()?,
                    body: Box::new(r.array()?),
                };
                r.finish(packet)
            }
            PKT_DIALOG_FORM => {
                let mut r = Reader::new(payload);
                let packet = Outbound::DialogForm {
                    event_id: r.u32()?,
                    dialog_id: r.u32()?,
                    count: r.u8()?,
                    title: r.array()?,
                    button1: r.array()?,
                    button2: r.array()?,
                    body: Box::new(r.array()?),
                };
                r.finish(packet)
            }
            PKT_DIALOG_HIDE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::DialogHide {
                    event_id: r.u32()?,
                    dialog_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_MENU_ITEMS => {
                let mut r = Reader::new(payload);
                let (event_id, menu_id) = (r.u32()?, r.u32()?);
                let first_item = r.u16()?;
                let item_count = r.u8()?;
                let body = r.rest();
                if item_count == 0
                    || usize::from(first_item) + usize::from(item_count) > MAX_MENU_ITEMS
                    || !menu_body_ok(body, usize::from(item_count))
                {
                    return None;
                }
                r.finish(Outbound::MenuItems {
                    event_id,
                    menu_id,
                    first_item,
                    item_count,
                    body: Box::new(body.try_into().ok()?),
                })
            }
            PKT_MENU_SHOW => {
                let mut r = Reader::new(payload);
                let (event_id, menu_id) = (r.u32()?, r.u32()?);
                let (items, selected) = (r.u16()?, r.u16()?);
                let nested = r.u8()?;
                if items == 0 || usize::from(items) > MAX_MENU_ITEMS || selected >= items || nested > 1 {
                    return None;
                }
                let packet = Outbound::MenuShow {
                    event_id,
                    menu_id,
                    items,
                    selected,
                    nested: nested != 0,
                    title: r.array()?,
                };
                r.finish(packet)
            }
            PKT_MENU_HIDE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::MenuHide {
                    event_id: r.u32()?,
                    menu_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_OFFER_SHOW => {
                let mut r = Reader::new(payload);
                let (event_id, offer_id) = (r.u32()?, r.u32()?);
                let remaining_ms = r.u32()?;
                let title = r.array()?;
                let text: [u8; OFFER_TEXT_LEN] = r.array()?;
                let accept: [u8; DIALOG_BUTTON_LEN] = r.array()?;
                let decline: [u8; DIALOG_BUTTON_LEN] = r.array()?;
                if remaining_ms == 0
                    || remaining_ms > OFFER_DURATION_MAX_MS
                    || text[0] == 0
                    || accept[0] == 0
                    || decline[0] == 0
                {
                    return None;
                }
                r.finish(Outbound::OfferShow {
                    event_id,
                    offer_id,
                    remaining_ms,
                    title,
                    text: Box::new(text),
                    accept,
                    decline,
                })
            }
            PKT_OFFER_HIDE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::OfferHide {
                    event_id: r.u32()?,
                    offer_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_OBJECTIVE_MARKER => {
                let mut r = Reader::new(payload);
                let (event_id, marker_id) = (r.u32()?, r.u32()?);
                let active = r.flag()?;
                let icon = r.u8()?;
                let color = r.u32()?;
                let pos = r.vec3()?;
                let attach_kind = r.u8()?;
                if active && !marker_ok(icon, color, pos, attach_kind) {
                    return None;
                }
                let packet = Outbound::ObjectiveMarker {
                    event_id,
                    marker_id,
                    active,
                    icon,
                    color,
                    pos,
                    attach_kind,
                    attach_id: r.u32()?,
                    text: r.array()?,
                };
                r.finish(packet)
            }
            PKT_HUD_GAUGE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let slot = r.u8()?;
                let active = rd_active(r.u8()?)?;
                let icon = r.u8()?;
                let value = r.u16()?;
                let color = r.u32()?;
                let icon_ok = icon == UI_ICON_NONE || usize::from(icon) < UI_ICONS.len();
                if usize::from(slot) >= HUD_GAUGE_SLOTS
                    || (active && (!icon_ok || value > HUD_PROGRESS_FULL || !hud_color_ok(color)))
                {
                    return None;
                }
                let packet = Outbound::HudGauge {
                    event_id,
                    slot,
                    active,
                    icon,
                    value,
                    color,
                    label: r.array()?,
                };
                r.finish(packet)
            }
            PKT_HUD_SPEEDOMETER => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let fuel = u16::from_le_bytes([r.u8()?, r.u8()?]);
                let lock = r.u8()?;
                if (fuel > HUD_PROGRESS_FULL && fuel != HUD_SPEEDOMETER_NO_FUEL) || lock > HUD_SPEEDOMETER_LOCKED {
                    return None;
                }
                let packet = Outbound::HudSpeedometer { event_id, fuel, lock };
                r.finish(packet)
            }
            PKT_GAME_HUD => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let hidden = r.u16()?;
                if hidden & !GAME_HUD_ALL != 0 {
                    return None;
                }
                r.finish(Outbound::GameHud { event_id, hidden })
            }
            PKT_DIALOG_TABLE_ROWS => {
                let mut r = Reader::new(payload);
                let (event_id, dialog_id, rev) = (r.u32()?, r.u32()?, r.u32()?);
                let first_row = r.u16()?;
                let row_count = r.u8()?;
                let columns = r.u8()?;
                let body = r.rest();
                if row_count == 0
                    || usize::from(first_row) + usize::from(row_count) > MAX_TABLE_ROWS
                    || !(1..=MAX_TABLE_COLUMNS).contains(&usize::from(columns))
                    || !table_body_ok(body, usize::from(row_count), usize::from(columns))
                {
                    return None;
                }
                r.finish(Outbound::DialogTableRows {
                    event_id,
                    dialog_id,
                    rev,
                    first_row,
                    row_count,
                    columns,
                    body: Box::new(body.try_into().ok()?),
                })
            }
            PKT_DIALOG_TABLE => {
                let mut r = Reader::new(payload);
                let (event_id, dialog_id, rev) = (r.u32()?, r.u32()?, r.u32()?);
                let passive = r.flag()?;
                let columns = r.u8()?;
                let rows = r.u16()?;
                let title = r.array()?;
                let button1: [u8; DIALOG_BUTTON_LEN] = r.array()?;
                let button2: [u8; DIALOG_BUTTON_LEN] = r.array()?;
                let align: [u8; MAX_TABLE_COLUMNS] = r.array()?;
                let buttons_ok = if passive {
                    button1[0] == 0 && button2[0] == 0
                } else {
                    button1[0] != 0
                };
                if !buttons_ok
                    || !(1..=MAX_TABLE_COLUMNS).contains(&usize::from(columns))
                    || usize::from(rows) > MAX_TABLE_ROWS
                    || align.iter().any(|&a| a > TABLE_ALIGN_RIGHT)
                {
                    return None;
                }
                let mut column_titles = [[0u8; TABLE_COLUMN_TITLE_LEN]; MAX_TABLE_COLUMNS];
                for title in &mut column_titles {
                    *title = r.array()?;
                }
                r.finish(Outbound::DialogTable {
                    event_id,
                    dialog_id,
                    rev,
                    passive,
                    columns,
                    rows,
                    title,
                    button1,
                    button2,
                    align,
                    column_titles: Box::new(column_titles),
                })
            }
            PKT_HUD_ANNOUNCEMENT => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let active = rd_active(r.u8()?)?;
                let remaining_ms = r.u32()?;
                let color = r.u32()?;
                let title: [u8; HUD_ANNOUNCEMENT_TITLE_LEN] = r.array()?;
                if active && (remaining_ms == 0 || !hud_color_ok(color) || title[0] == 0) {
                    return None;
                }
                let packet = Outbound::HudAnnouncement {
                    event_id,
                    active,
                    remaining_ms,
                    color,
                    title,
                    subtitle: r.array()?,
                };
                r.finish(packet)
            }
            PKT_HUD_COUNTDOWN => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let active = rd_active(r.u8()?)?;
                let (remaining_ms, total_ms) = (r.u32()?, r.u32()?);
                if active && (remaining_ms == 0 || remaining_ms > total_ms) {
                    return None;
                }
                let packet = Outbound::HudCountdown {
                    event_id,
                    active,
                    remaining_ms,
                    total_ms,
                    label: r.array()?,
                };
                r.finish(packet)
            }
            PKT_HUD_STATUS_LINE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let slot = r.u8()?;
                let active = rd_active(r.u8()?)?;
                let color = r.u32()?;
                let label = r.array()?;
                let text: [u8; HUD_STATUS_TEXT_LEN] = r.array()?;
                if usize::from(slot) >= HUD_STATUS_SLOTS || (active && (!hud_color_ok(color) || text[0] == 0)) {
                    return None;
                }
                r.finish(Outbound::HudStatusLine {
                    event_id,
                    slot,
                    active,
                    color,
                    label,
                    text,
                })
            }
            PKT_HUD_KILL_FEED_ADD => {
                let mut r = Reader::new(payload);
                let (event_id, age_ms) = (r.u32()?, r.u32()?);
                let killer = r.name()?;
                let victim = r.name()?;
                let cause = r.u8()?;
                let (killer_color, victim_color) = (r.u32()?, r.u32()?);
                if victim[0] == 0 || !player_color_ok(killer_color) || !player_color_ok(victim_color) {
                    return None;
                }
                r.finish(Outbound::HudKillFeedAdd {
                    event_id,
                    age_ms,
                    killer,
                    victim,
                    cause,
                    killer_color,
                    victim_color,
                })
            }
            PKT_HUD_KILL_FEED_CLEAR => {
                let mut r = Reader::new(payload);
                let packet = Outbound::HudKillFeedClear { event_id: r.u32()? };
                r.finish(packet)
            }
            PKT_HUD_PROGRESS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let active = rd_active(r.u8()?)?;
                let (from, to) = (r.u16()?, r.u16()?);
                let remaining_ms = r.u32()?;
                let color = r.u32()?;
                let timing_ok = remaining_ms <= HUD_PROGRESS_MAX_MS && (remaining_ms != 0 || from == to);
                if active && (from > HUD_PROGRESS_FULL || to > HUD_PROGRESS_FULL || !timing_ok || !hud_color_ok(color))
                {
                    return None;
                }
                let packet = Outbound::HudProgress {
                    event_id,
                    active,
                    from,
                    to,
                    remaining_ms,
                    color,
                    label: r.array()?,
                };
                r.finish(packet)
            }
            PKT_HUD_NOTIFICATION_ADD => {
                let mut r = Reader::new(payload);
                let (event_id, age_ms, duration_ms, color) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
                let text: [u8; HUD_NOTIFICATION_TEXT_LEN] = r.array()?;
                if duration_ms == 0
                    || duration_ms > HUD_NOTIFICATION_MAX_MS
                    || age_ms >= duration_ms
                    || !hud_color_ok(color)
                    || text[0] == 0
                {
                    return None;
                }
                r.finish(Outbound::HudNotificationAdd {
                    event_id,
                    age_ms,
                    duration_ms,
                    color,
                    text,
                })
            }
            PKT_HUD_NOTIFICATION_CLEAR => {
                let mut r = Reader::new(payload);
                let packet = Outbound::HudNotificationClear { event_id: r.u32()? };
                r.finish(packet)
            }
            PKT_ACTION_PROMPT => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let active = rd_active(r.u8()?)?;
                let action_id = r.u32()?;
                let text: [u8; ACTION_PROMPT_TEXT_LEN] = r.array()?;
                if active && (action_id == 0 || text[0] == 0) {
                    return None;
                }
                r.finish(Outbound::ActionPrompt {
                    event_id,
                    active,
                    action_id,
                    text,
                })
            }
            PKT_PLAYER_NAMETAG => {
                let mut r = Reader::new(payload);
                let packet = Outbound::PlayerNametag {
                    id: r.u32()?,
                    player_token: r.u32()?,
                    event_id: r.u32()?,
                    shown: r.bool()?,
                    distance: r.f32().filter(|&d| nametag_distance_ok(d))?,
                    text: r.array()?,
                    color: r.u32().filter(|&c| player_color_ok(c))?,
                    name: r.name()?,
                };
                r.finish(packet)
            }
            PKT_PLAYER_CHAT_BUBBLE => {
                let mut r = Reader::new(payload);
                let (id, player_token, event_id) = (r.u32()?, r.u32()?, r.u32()?);
                let time_ms = r.u32()?;
                let distance = r.f32()?;
                let color = r.u32()?;
                if time_ms > CHAT_BUBBLE_MAX_MS || !nametag_distance_ok(distance) || !player_color_ok(color) {
                    return None;
                }
                let packet = Outbound::PlayerChatBubble {
                    id,
                    player_token,
                    event_id,
                    time_ms,
                    distance,
                    color,
                    text: Box::new(r.array()?),
                };
                r.finish(packet)
            }
            PKT_PLAYER_LIST_ENTRY => {
                let mut r = Reader::new(payload);
                let packet = Outbound::PlayerListEntry {
                    id: r.u32()?,
                    event_id: r.u32()?,
                    listed: r.bool()?,
                    name: r.name()?,
                    color: r.u32().filter(|&c| player_color_ok(c))?,
                };
                r.finish(packet)
            }
            PKT_PLAYER_LIST_PING => {
                let mut r = Reader::new(payload);
                let count = usize::from(r.u8()?);
                if !(1..=PLAYER_LIST_PING_MAX_ROWS).contains(&count) {
                    return None;
                }
                let rows = (0..count).map(|_| Some((r.u32()?, r.u16()?))).collect::<Option<_>>()?;
                r.finish(Outbound::PlayerListPing { rows })
            }
            _ => None,
        }
    }
}
