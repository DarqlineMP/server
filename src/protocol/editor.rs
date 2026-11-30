//! Editor packets: edit sessions and entity edits (docs/protocol/editor.md).

use super::*;

/// `EntityEdit.action`.
pub const EDIT_SELECT: u8 = 0;

pub const EDIT_DESELECT: u8 = 1;

pub const EDIT_COMMIT: u8 = 2;

pub const EDIT_PICK_PARENT: u8 = 3;

/// `EntityEdit.kind`, `EditState.selected_kind`.
pub const EDIT_KIND_OBJECT: u8 = 0;

pub const EDIT_KIND_VEHICLE: u8 = 1;

pub const EDIT_KIND_PICKUP: u8 = 2;

pub const EDIT_KIND_GANG_ZONE: u8 = 3;

pub const EDIT_KIND_COLSHAPE: u8 = 4;

const PKT_ENTITY_EDIT: u8 = 0x8D;

const PKT_EDIT_CAMERA: u8 = 0x8E;

const PKT_EDIT_STATE: u8 = 0x8F;

/// A rotation of an object in range.
/// A session's snap: a grid step in meters and an angle step in degrees, 0 = none.
pub fn edit_snap_ok(grid: f32, angle: f32) -> bool {
    (0.0..=1000.0).contains(&grid) && (0.0..=360.0).contains(&angle)
}

pub fn edit_kind_ok(kind: u8) -> bool {
    matches!(
        kind,
        EDIT_KIND_OBJECT | EDIT_KIND_VEHICLE | EDIT_KIND_PICKUP | EDIT_KIND_GANG_ZONE | EDIT_KIND_COLSHAPE
    )
}

impl Inbound {
    pub(super) fn decode_editor(id: u8, payload: &[u8]) -> Option<Inbound> {
        match id {
            PKT_ENTITY_EDIT => {
                let mut r = Reader::new(payload);
                let packet = Inbound::EntityEdit {
                    event_id: r.u32()?,
                    action: r.u8()?,
                    kind: r.u8()?,
                    id: r.u32()?,
                    rev: r.u32()?,
                    pos: r.vec3()?,
                    rot: r.vec3()?,
                };
                r.finish(packet)
            }
            PKT_EDIT_CAMERA => {
                let mut r = Reader::new(payload);
                let packet = Inbound::EditCamera {
                    seq: r.u32()?,
                    pos: r.vec3()?,
                    front: r.vec3()?,
                };
                r.finish(packet)
            }
            PKT_STUDIO_ACTION => Self::decode_studio(payload),
            _ => None,
        }
    }
    pub(super) fn encode_editor(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Inbound::EntityEdit {
                event_id,
                action,
                kind,
                id,
                rev,
                pos,
                rot,
            } => {
                let mut b = Writer::new(PKT_ENTITY_EDIT);
                b.put(event_id);
                b.u8(action);
                b.u8(kind);
                b.put(id);
                b.put(rev);
                for v in pos.iter().chain(rot.iter()) {
                    b.put(v);
                }
                b.finish()
            }
            Inbound::EditCamera { seq, pos, front } => {
                let mut b = Writer::new(PKT_EDIT_CAMERA);
                b.put(seq);
                for v in pos.iter().chain(front.iter()) {
                    b.put(v);
                }
                b.finish()
            }
            _ => return self.encode_studio(),
        })
    }
}

impl Outbound {
    pub(super) fn encode_editor(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Outbound::EditState {
                event_id,
                active,
                grid,
                angle,
                pick_parent,
                selected_kind,
                selected,
            } => {
                let mut b = Writer::new(PKT_EDIT_STATE);
                b.put(event_id);
                b.u8(u8::from(active));
                b.put(grid);
                b.put(angle);
                b.u8(u8::from(pick_parent));
                b.u8(selected_kind);
                b.put(selected);
                b.finish()
            }
            _ => return self.encode_studio(),
        })
    }
    pub(super) fn decode_editor(id: u8, payload: &[u8]) -> Option<Outbound> {
        match id {
            PKT_EDIT_STATE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let active = r.flag()?;
                let grid = r.f32()?;
                let angle = r.f32()?;
                let pick_parent = r.flag()?;
                let selected_kind = r.u8()?;
                let selected = r.u32()?;
                if !edit_snap_ok(grid, angle) || !edit_kind_ok(selected_kind) {
                    return None;
                }
                let packet = Outbound::EditState {
                    event_id,
                    active,
                    grid,
                    angle,
                    pick_parent,
                    selected_kind,
                    selected,
                };
                r.finish(packet)
            }
            _ => Self::decode_studio(id, payload),
        }
    }
}

// The Studio (docs/protocol/editor.md §The Studio) ------------------------------------------------------------------

const PKT_STUDIO_STATE: u8 = 0xAF;

const PKT_STUDIO_ROWS: u8 = 0xB0;

const PKT_STUDIO_FORM: u8 = 0xB1;

const PKT_STUDIO_ANSWER: u8 = 0xB2;

const PKT_STUDIO_ACTION: u8 = 0xB3;

/// Bytes of a row id.
pub const STUDIO_ID_LEN: usize = 64;

/// Bytes of a group key and of a field key.
pub const STUDIO_KEY_LEN: usize = 16;

pub const STUDIO_TITLE_LEN: usize = 64;

pub const STUDIO_HINT_LEN: usize = 160;

/// Bytes of a group's label, a field's group and label, and a choice's option.
pub const STUDIO_LABEL_LEN: usize = 32;

pub const STUDIO_ROW_NAME_LEN: usize = 48;

pub const STUDIO_FORM_TITLE_LEN: usize = 48;

pub const STUDIO_SEARCH_LEN: usize = 32;

pub const STUDIO_ATTR_KEY_LEN: usize = 32;

pub const STUDIO_ATTR_VALUE_LEN: usize = 64;

pub const STUDIO_ANSWER_KEY_LEN: usize = 40;

pub const STUDIO_ANSWER_TEXT_LEN: usize = 160;

/// Bytes of a `StudioAction.key`: a catalog key is the longest.
pub const STUDIO_ACTION_KEY_LEN: usize = 64;

pub const STUDIO_TEXT_LEN: usize = 255;

pub const MAX_STUDIO_GROUPS: usize = 16;

pub const MAX_STUDIO_ROWS: usize = 50;

pub const MAX_STUDIO_ROW_DEPTH: u8 = 64;

pub const MAX_STUDIO_ITEMS: usize = 64;

pub const MAX_STUDIO_OPTIONS: usize = 32;

/// Attributes of one form, a new one counted.
pub const MAX_STUDIO_ATTRS: usize = 32;

pub const MAX_STUDIO_SEARCH_MODELS: usize = 64;

pub const MAX_STUDIO_ROWS_PARTS: u8 = 8;

pub const MAX_STUDIO_FORM_PARTS: u8 = 16;

/// The most bytes a part of a message in parts takes, its header included: with the bundle's framing it fits a datagram.
pub const STUDIO_PART_LEN: usize = 1000;

/// `StudioState.flags`.
pub const STUDIO_OPEN: u8 = 1;

pub const STUDIO_UNSAVED: u8 = 2;

pub const STUDIO_PICKING: u8 = 4;

/// `StudioState.sources` and the source of a catalog key.
pub const STUDIO_SOURCE_GAME: u8 = 1;

pub const STUDIO_SOURCE_VEHICLE: u8 = 2;

pub const STUDIO_SOURCE_PICKUP: u8 = 4;

pub const STUDIO_SOURCE_LOGIC: u8 = 8;

pub const STUDIO_SOURCE_EFFECT: u8 = 16;

pub const STUDIO_SOURCE_BUILDING: u8 = 32;

/// A model a resource ships (ADR 0074), named `model:<resource>/<model>`.
pub const STUDIO_SOURCE_MODEL: u8 = 64;

const STUDIO_SOURCES: u8 = 127;

/// `StudioRow.catalog` and `StudioForm.catalog`: what its model number is.
pub const STUDIO_CATALOG_NONE: u8 = 0;

pub const STUDIO_CATALOG_GAME: u8 = 1;

pub const STUDIO_CATALOG_VEHICLE: u8 = 2;

pub const STUDIO_CATALOG_PICKUP: u8 = 3;

/// A resource model by its number.
pub const STUDIO_CATALOG_MODEL: u8 = 4;

/// `StudioForm.form_flags`.
pub const STUDIO_FORM_ATTRS: u8 = 1;

pub const STUDIO_FORM_DUPLICATE: u8 = 2;

pub const STUDIO_FORM_DELETE: u8 = 4;

pub const STUDIO_FORM_ATTACH: u8 = 8;

pub const STUDIO_FORM_DETACH: u8 = 16;

pub const STUDIO_FORM_REPLACE: u8 = 32;

const STUDIO_FORM_FLAGS: u8 = 63;

const STUDIO_ITEM_NUMBER: u8 = 1;

const STUDIO_ITEM_TOGGLE: u8 = 2;

const STUDIO_ITEM_TEXT: u8 = 3;

const STUDIO_ITEM_COLOR: u8 = 4;

const STUDIO_ITEM_CHOICE: u8 = 5;

const STUDIO_ITEM_ATTRIBUTE: u8 = 6;

/// `StudioAction.action`, in the order of the specification's table.
pub const STUDIO_ACTIONS: [&str; 19] = [
    "undo",
    "redo",
    "save",
    "exit",
    "select",
    "rows",
    "search",
    "set_field",
    "set_attr",
    "remove_attr",
    "duplicate",
    "delete",
    "attach_begin",
    "attach_to",
    "attach_cancel",
    "detach",
    "place",
    "replace",
    "setting",
];

pub const STUDIO_SELECT: u8 = 4;

pub const STUDIO_ROWS: u8 = 5;

pub const STUDIO_SEARCH: u8 = 6;

pub const STUDIO_SET_FIELD: u8 = 7;

pub const STUDIO_SET_ATTR: u8 = 8;

pub const STUDIO_REMOVE_ATTR: u8 = 9;

pub const STUDIO_DUPLICATE: u8 = 10;

pub const STUDIO_DELETE: u8 = 11;

pub const STUDIO_ATTACH_BEGIN: u8 = 12;

pub const STUDIO_ATTACH_TO: u8 = 13;

pub const STUDIO_ATTACH_CANCEL: u8 = 14;

pub const STUDIO_DETACH: u8 = 15;

pub const STUDIO_PLACE: u8 = 16;

pub const STUDIO_REPLACE: u8 = 17;

pub const STUDIO_SETTING: u8 = 18;

/// The longest page a `rows` action asks for.
pub const MAX_STUDIO_PAGE: f64 = 10000.0;

/// A `str8` text: UTF-8 without NUL or control characters (C0, DEL, C1), up to `max` bytes.
pub fn studio_text_ok(text: &str, max: usize) -> bool {
    text.len() <= max && !text.chars().any(char::is_control)
}

/// An id: 1 to 64 bytes of `A-Z a-z 0-9 _ . -`, as a map document's ids.
pub fn studio_id_ok(id: &str) -> bool {
    (1..=STUDIO_ID_LEN).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// A group key or a field key: 1 to 16 bytes of `a-z 0-9 _`.
pub fn studio_key_ok(key: &str) -> bool {
    (1..=STUDIO_KEY_LEN).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// An attribute's key: 1 to 32 bytes of `A-Z a-z 0-9 _`, not a digit first.
pub fn studio_attr_key_ok(key: &str) -> bool {
    (1..=STUDIO_ATTR_KEY_LEN).contains(&key.len())
        && !key.as_bytes()[0].is_ascii_digit()
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The source bit of a catalog key `source:name`; None when it is not one.
pub fn studio_catalog_source(key: &str) -> Option<u8> {
    if !(3..=STUDIO_ACTION_KEY_LEN).contains(&key.len()) {
        return None;
    }
    let (source, name) = key.split_once(':')?;
    let name_ok = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'/' | b'-'));
    if !name_ok {
        return None;
    }
    match source {
        "game" => Some(STUDIO_SOURCE_GAME),
        "vehicle" => Some(STUDIO_SOURCE_VEHICLE),
        "pickup" => Some(STUDIO_SOURCE_PICKUP),
        "logic" => Some(STUDIO_SOURCE_LOGIC),
        "effect" => Some(STUDIO_SOURCE_EFFECT),
        "building" => Some(STUDIO_SOURCE_BUILDING),
        "model" => Some(STUDIO_SOURCE_MODEL),
        _ => None,
    }
}

/// A group of the scene list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioGroup {
    pub key: String,
    pub label: String,
    pub count: u32,
}

/// The fields of a `StudioState`; closed is `StudioState::default()`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StudioState {
    pub flags: u8,
    pub rev: u32,
    pub title: String,
    pub undo: u16,
    pub redo: u16,
    pub interior: u8,
    pub selected: String,
    pub hint: String,
    pub sources: u8,
    pub groups: Vec<StudioGroup>,
}

impl StudioState {
    /// Whether it can go on the wire: every limit of `StudioState`.
    pub fn is_valid(&self) -> bool {
        if self.flags & STUDIO_OPEN == 0 {
            return *self == StudioState::default();
        }
        let groups_ok = self.groups.len() <= MAX_STUDIO_GROUPS
            && self.groups.iter().enumerate().all(|(i, g)| {
                studio_key_ok(&g.key)
                    && studio_text_ok(&g.label, STUDIO_LABEL_LEN)
                    && !self.groups[..i].iter().any(|other| other.key == g.key)
            });
        self.flags & !(STUDIO_OPEN | STUDIO_UNSAVED | STUDIO_PICKING) == 0
            && self.sources & !STUDIO_SOURCES == 0
            && studio_text_ok(&self.title, STUDIO_TITLE_LEN)
            && (self.selected.is_empty() || studio_id_ok(&self.selected))
            && studio_text_ok(&self.hint, STUDIO_HINT_LEN)
            && groups_ok
    }
}

/// A row of the scene list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioRow {
    pub id: String,
    pub group: u8,
    pub catalog: u8,
    pub model: u16,
    pub name: String,
    pub depth: u8,
    pub off: bool,
}

impl StudioRow {
    fn is_valid(&self) -> bool {
        studio_id_ok(&self.id)
            && self.catalog <= STUDIO_CATALOG_MODEL
            && (self.catalog != STUDIO_CATALOG_NONE || self.model == 0)
            && studio_text_ok(&self.name, STUDIO_ROW_NAME_LEN)
            && self.depth <= MAX_STUDIO_ROW_DEPTH
    }

    fn put(&self, b: &mut Writer) {
        put_str8(b, &self.id);
        b.u8(self.group);
        b.u8(self.catalog);
        b.put(self.model);
        put_str8(b, &self.name);
        b.u8(self.depth);
        b.u8(u8::from(self.off));
    }

    fn read(r: &mut Reader) -> Option<Self> {
        let row = StudioRow {
            id: read_str8(r, STUDIO_ID_LEN)?,
            group: r.u8()?,
            catalog: r.u8()?,
            model: r.u16()?,
            name: read_str8(r, STUDIO_ROW_NAME_LEN)?,
            depth: r.u8()?,
            off: match r.u8()? {
                0 => false,
                1 => true,
                _ => return None,
            },
        };
        row.is_valid().then_some(row)
    }
}

/// The header every part of a `StudioRows` repeats.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StudioRowsHead {
    pub search: bool,
    pub group: String,
    pub text: String,
    pub page: u16,
    pub total: u32,
    pub around: String,
}

impl StudioRowsHead {
    fn is_valid(&self) -> bool {
        let group_ok = if self.search {
            self.group.is_empty() && self.page == 0
        } else {
            studio_key_ok(&self.group) && self.text.is_empty()
        };
        group_ok
            && studio_text_ok(&self.text, STUDIO_SEARCH_LEN)
            && (self.around.is_empty() || studio_id_ok(&self.around))
    }
}

/// One part of a `StudioRows`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioRowsPart {
    pub serial: u16,
    pub part: u8,
    pub parts: u8,
    pub head: StudioRowsHead,
    pub rows: Vec<StudioRow>,
}

/// A typed field of the inspector.
#[derive(Debug, Clone, PartialEq)]
pub enum StudioFieldValue {
    Number {
        value: f64,
        min: f64,
        max: f64,
        whole: bool,
        axis: u8, // 0 none, 1 x, 2 y, 3 z
    },
    Toggle(bool),
    Text {
        max_len: u8,
        value: String,
    },
    Color {
        allow_none: bool,
        value: Option<u32>, // 0xRRGGBB
    },
    Choice {
        options: Vec<String>,
        value: u8,
    },
}

/// An item of the inspector: a field or an attribute.
#[derive(Debug, Clone, PartialEq)]
pub enum StudioItem {
    Field {
        group: String,
        key: String,
        label: String,
        value: StudioFieldValue,
    },
    Attribute {
        key: String,
        value: String,
    },
}

impl StudioItem {
    fn is_valid(&self) -> bool {
        match self {
            StudioItem::Attribute { key, value } => {
                studio_attr_key_ok(key) && !value.is_empty() && studio_text_ok(value, STUDIO_ATTR_VALUE_LEN)
            }
            StudioItem::Field {
                group,
                key,
                label,
                value,
            } => {
                studio_text_ok(group, STUDIO_LABEL_LEN)
                    && studio_key_ok(key)
                    && studio_text_ok(label, STUDIO_LABEL_LEN)
                    && match value {
                        StudioFieldValue::Number {
                            value, min, max, axis, ..
                        } => {
                            [value, min, max].iter().all(|v| v.is_finite())
                                && min <= value
                                && value <= max
                                && *axis <= 3
                        }
                        StudioFieldValue::Toggle(_) => true,
                        StudioFieldValue::Text { max_len, value } => {
                            *max_len >= 1 && studio_text_ok(value, usize::from(*max_len))
                        }
                        StudioFieldValue::Color { allow_none, value } => match value {
                            Some(rgb) => *rgb <= 0xFF_FFFF,
                            None => *allow_none,
                        },
                        StudioFieldValue::Choice { options, value } => {
                            (1..=MAX_STUDIO_OPTIONS).contains(&options.len())
                                && usize::from(*value) < options.len()
                                && options
                                    .iter()
                                    .all(|o| !o.is_empty() && studio_text_ok(o, STUDIO_LABEL_LEN))
                        }
                    }
            }
        }
    }

    fn put(&self, b: &mut Writer) {
        let (group, key, label, value) = match self {
            StudioItem::Attribute { key, value } => {
                b.u8(STUDIO_ITEM_ATTRIBUTE);
                put_str8(b, key);
                put_str8(b, value);
                return;
            }
            StudioItem::Field {
                group,
                key,
                label,
                value,
            } => (group, key, label, value),
        };
        b.u8(match value {
            StudioFieldValue::Number { .. } => STUDIO_ITEM_NUMBER,
            StudioFieldValue::Toggle(_) => STUDIO_ITEM_TOGGLE,
            StudioFieldValue::Text { .. } => STUDIO_ITEM_TEXT,
            StudioFieldValue::Color { .. } => STUDIO_ITEM_COLOR,
            StudioFieldValue::Choice { .. } => STUDIO_ITEM_CHOICE,
        });
        put_str8(b, group);
        put_str8(b, key);
        put_str8(b, label);
        match value {
            StudioFieldValue::Number {
                value,
                min,
                max,
                whole,
                axis,
            } => {
                b.u8(u8::from(*whole) | (axis << 1));
                b.put(*value);
                b.put(*min);
                b.put(*max);
            }
            StudioFieldValue::Toggle(on) => b.u8(u8::from(*on)),
            StudioFieldValue::Text { max_len, value } => {
                b.u8(*max_len);
                put_str8(b, value);
            }
            StudioFieldValue::Color { allow_none, value } => {
                b.u8(u8::from(*allow_none) | if value.is_none() { 2 } else { 0 });
                b.u24(value.unwrap_or(0));
            }
            StudioFieldValue::Choice { options, value } => {
                b.u8(options.len() as u8);
                b.u8(*value);
                for option in options {
                    put_str8(b, option);
                }
            }
        }
    }

    fn read(r: &mut Reader) -> Option<Self> {
        let tag = r.u8()?;
        if tag == STUDIO_ITEM_ATTRIBUTE {
            let item = StudioItem::Attribute {
                key: read_str8(r, STUDIO_ATTR_KEY_LEN)?,
                value: read_str8(r, STUDIO_ATTR_VALUE_LEN)?,
            };
            return item.is_valid().then_some(item);
        }
        let group = read_str8(r, STUDIO_LABEL_LEN)?;
        let key = read_str8(r, STUDIO_KEY_LEN)?;
        let label = read_str8(r, STUDIO_LABEL_LEN)?;
        let value = match tag {
            STUDIO_ITEM_NUMBER => {
                let flags = r.u8()?;
                if flags & !7 != 0 {
                    return None;
                }
                StudioFieldValue::Number {
                    whole: flags & 1 != 0,
                    axis: flags >> 1,
                    value: f64::from_le_bytes(r.array()?),
                    min: f64::from_le_bytes(r.array()?),
                    max: f64::from_le_bytes(r.array()?),
                }
            }
            STUDIO_ITEM_TOGGLE => StudioFieldValue::Toggle(r.flag()?),
            STUDIO_ITEM_TEXT => StudioFieldValue::Text {
                max_len: r.u8()?,
                value: read_str8(r, STUDIO_TEXT_LEN)?,
            },
            STUDIO_ITEM_COLOR => {
                let flags = r.u8()?;
                let rgb = u32::from_le_bytes([r.u8()?, r.u8()?, r.u8()?, 0]);
                if flags & !3 != 0 || (flags & 2 != 0 && rgb != 0) {
                    return None;
                }
                StudioFieldValue::Color {
                    allow_none: flags & 1 != 0,
                    value: (flags & 2 == 0).then_some(rgb),
                }
            }
            STUDIO_ITEM_CHOICE => {
                let count = r.u8()?;
                let value = r.u8()?;
                let mut options = Vec::with_capacity(usize::from(count));
                for _ in 0..count {
                    options.push(read_str8(r, STUDIO_LABEL_LEN)?);
                }
                StudioFieldValue::Choice { options, value }
            }
            _ => return None,
        };
        let item = StudioItem::Field {
            group,
            key,
            label,
            value,
        };
        item.is_valid().then_some(item)
    }

    /// The key it answers to: a field's key, an attribute's `attr:<key>`.
    pub fn key(&self) -> &str {
        match self {
            StudioItem::Field { key, .. } | StudioItem::Attribute { key, .. } => key,
        }
    }
}

/// The header every part of a `StudioForm` repeats.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StudioFormHead {
    pub rev: u32,
    pub id: String,
    pub title: String,
    pub catalog: u8,
    pub model: u16,
    pub parent: String,
    pub flags: u8,
}

impl StudioFormHead {
    fn is_valid(&self) -> bool {
        (self.id.is_empty() || studio_id_ok(&self.id))
            && studio_text_ok(&self.title, STUDIO_FORM_TITLE_LEN)
            && self.catalog <= STUDIO_CATALOG_MODEL
            && (self.catalog != STUDIO_CATALOG_NONE || self.model == 0)
            && (self.parent.is_empty() || studio_id_ok(&self.parent))
            && self.flags & !STUDIO_FORM_FLAGS == 0
            && (!self.id.is_empty()
                || (self.title.is_empty() && self.model == 0 && self.parent.is_empty() && self.flags == 0))
    }
}

/// One part of a `StudioForm`.
#[derive(Debug, Clone, PartialEq)]
pub struct StudioFormPart {
    pub serial: u16,
    pub part: u8,
    pub parts: u8,
    pub head: StudioFormHead,
    pub items: Vec<StudioItem>,
}

/// Whether the items of a whole form can go on the wire: each valid, no key twice, within the counts.
pub fn studio_items_ok(head: &StudioFormHead, items: &[StudioItem]) -> bool {
    let attrs = items
        .iter()
        .filter(|i| matches!(i, StudioItem::Attribute { .. }))
        .count();
    head.is_valid()
        && items.len() <= MAX_STUDIO_ITEMS
        && attrs <= MAX_STUDIO_ATTRS
        && (items.is_empty() || !head.id.is_empty())
        && items.iter().enumerate().all(|(i, item)| {
            item.is_valid()
                && !items[..i].iter().any(|other| {
                    std::mem::discriminant(other) == std::mem::discriminant(item) && other.key() == item.key()
                })
        })
}

/// Splits a message into parts of at most `STUDIO_PART_LEN` bytes each, `head_len` bytes of header in each, in order.
/// None when one item alone does not fit a part or the parts would be more than `max_parts`.
fn split_parts<T>(items: &[T], head_len: usize, max_parts: u8, len_of: impl Fn(&T) -> usize) -> Option<Vec<&[T]>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut len = head_len;
    for (i, item) in items.iter().enumerate() {
        let item_len = len_of(item);
        if head_len + item_len > STUDIO_PART_LEN {
            return None;
        }
        if len + item_len > STUDIO_PART_LEN {
            out.push(&items[start..i]);
            start = i;
            len = head_len;
        }
        len += item_len;
    }
    out.push(&items[start..]);
    (out.len() <= usize::from(max_parts)).then_some(out)
}

impl StudioRowsHead {
    fn put(&self, b: &mut Writer) {
        b.u8(u8::from(self.search));
        put_str8(b, &self.group);
        put_str8(b, &self.text);
        b.put(self.page);
        b.put(self.total);
        put_str8(b, &self.around);
    }

    fn read(r: &mut Reader) -> Option<Self> {
        let head = StudioRowsHead {
            search: r.flag()?,
            group: read_str8(r, STUDIO_KEY_LEN)?,
            text: read_str8(r, STUDIO_SEARCH_LEN)?,
            page: r.u16()?,
            total: r.u32()?,
            around: read_str8(r, STUDIO_ID_LEN)?,
        };
        head.is_valid().then_some(head)
    }

    /// The parts of a page: None when a row or the page is invalid, or it does not fit `MAX_STUDIO_ROWS_PARTS` parts.
    pub fn parts(&self, serial: u16, rows: &[StudioRow]) -> Option<Vec<StudioRowsPart>> {
        if !self.is_valid() || rows.len() > MAX_STUDIO_ROWS || !rows.iter().all(StudioRow::is_valid) {
            return None;
        }
        let head_len = {
            let mut b = Writer::new(PKT_STUDIO_ROWS);
            self.put(&mut b);
            b.finish().len() + 4 + 4 + 1
        };
        let chunks = split_parts(rows, head_len, MAX_STUDIO_ROWS_PARTS, |row| {
            let mut b = Writer::default();
            row.put(&mut b);
            b.finish().len()
        })?;
        let parts = chunks.len() as u8;
        Some(
            chunks
                .into_iter()
                .enumerate()
                .map(|(i, chunk)| StudioRowsPart {
                    serial,
                    part: i as u8,
                    parts,
                    head: self.clone(),
                    rows: chunk.to_vec(),
                })
                .collect(),
        )
    }
}

impl StudioFormHead {
    fn put(&self, b: &mut Writer) {
        b.put(self.rev);
        put_str8(b, &self.id);
        put_str8(b, &self.title);
        b.u8(self.catalog);
        b.put(self.model);
        put_str8(b, &self.parent);
        b.u8(self.flags);
    }

    fn read(r: &mut Reader) -> Option<Self> {
        let head = StudioFormHead {
            rev: r.u32()?,
            id: read_str8(r, STUDIO_ID_LEN)?,
            title: read_str8(r, STUDIO_FORM_TITLE_LEN)?,
            catalog: r.u8()?,
            model: r.u16()?,
            parent: read_str8(r, STUDIO_ID_LEN)?,
            flags: r.u8()?,
        };
        head.is_valid().then_some(head)
    }

    /// The parts of a form: None when it is invalid (`studio_items_ok`) or does not fit `MAX_STUDIO_FORM_PARTS` parts.
    pub fn parts(&self, serial: u16, items: &[StudioItem]) -> Option<Vec<StudioFormPart>> {
        if !studio_items_ok(self, items) {
            return None;
        }
        let head_len = {
            let mut b = Writer::new(PKT_STUDIO_FORM);
            self.put(&mut b);
            b.finish().len() + 4 + 4 + 1
        };
        let chunks = split_parts(items, head_len, MAX_STUDIO_FORM_PARTS, |item| {
            let mut b = Writer::default();
            item.put(&mut b);
            b.finish().len()
        })?;
        let parts = chunks.len() as u8;
        Some(
            chunks
                .into_iter()
                .enumerate()
                .map(|(i, chunk)| StudioFormPart {
                    serial,
                    part: i as u8,
                    parts,
                    head: self.clone(),
                    items: chunk.to_vec(),
                })
                .collect(),
        )
    }
}

/// A text of a `StudioAction` held in place, so `Inbound` stays `Copy`: `len` bytes of valid `str8` text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StudioText<const N: usize> {
    len: u8,
    bytes: [u8; N],
}

impl<const N: usize> Default for StudioText<N> {
    fn default() -> Self {
        Self { len: 0, bytes: [0; N] }
    }
}

impl<const N: usize> StudioText<N> {
    /// None when the text does not fit or is not a `str8` text.
    pub fn new(text: &str) -> Option<Self> {
        if !studio_text_ok(text, N.min(255)) {
            return None;
        }
        let mut out = Self::default();
        out.bytes[..text.len()].copy_from_slice(text.as_bytes());
        out.len = text.len() as u8;
        Some(out)
    }

    pub fn as_str(&self) -> &str {
        // Only `new` and the decoder fill it, both from checked UTF-8.
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// `StudioAction`'s value. Its text is held in place: `Inbound` is `Copy`, and a view's action is larger still.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StudioValue {
    None,
    Number(f64),
    Toggle(bool),
    Text(StudioText<STUDIO_TEXT_LEN>),
}

/// The models of a `search` action, held in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StudioModels {
    count: u8,
    ids: [u16; MAX_STUDIO_SEARCH_MODELS],
}

impl Default for StudioModels {
    fn default() -> Self {
        Self {
            count: 0,
            ids: [0; MAX_STUDIO_SEARCH_MODELS],
        }
    }
}

impl StudioModels {
    /// None past `MAX_STUDIO_SEARCH_MODELS`.
    pub fn new(ids: &[u16]) -> Option<Self> {
        if ids.len() > MAX_STUDIO_SEARCH_MODELS {
            return None;
        }
        let mut out = Self::default();
        out.ids[..ids.len()].copy_from_slice(ids);
        out.count = ids.len() as u8;
        Some(out)
    }

    pub fn as_slice(&self) -> &[u16] {
        &self.ids[..usize::from(self.count)]
    }
}

/// Whether an action uses exactly the fields it is sent with (docs/protocol/editor.md §StudioAction): the others empty.
#[allow(clippy::too_many_arguments)]
fn studio_action_shape_ok(
    action: u8,
    rev: u32,
    target: &str,
    key: &str,
    value: &StudioValue,
    models: &StudioModels,
    pos: [f32; 3],
    rot: [f32; 3],
) -> bool {
    let no_target = target.is_empty();
    let row = studio_id_ok(target);
    let none = matches!(value, StudioValue::None);
    let pose_zero = pos == [0.0; 3] && rot == [0.0; 3];
    let no_models = models.count == 0;
    let simple = |target_ok: bool| target_ok && key.is_empty() && none && rev == 0;
    pose_zero_unless(action, pose_zero)
        && (action == STUDIO_SEARCH || no_models)
        && match action {
            0..=3 | STUDIO_ATTACH_CANCEL => simple(no_target),
            STUDIO_SELECT | STUDIO_DUPLICATE | STUDIO_DELETE | STUDIO_ATTACH_BEGIN | STUDIO_ATTACH_TO
            | STUDIO_DETACH => simple(row),
            STUDIO_ROWS => {
                (no_target || row)
                    && studio_key_ok(key)
                    && rev == 0
                    && matches!(value, StudioValue::Number(page) if page.fract() == 0.0 && (0.0..=MAX_STUDIO_PAGE).contains(page))
            }
            STUDIO_SEARCH => {
                no_target
                    && key.is_empty()
                    && rev == 0
                    && matches!(value, StudioValue::Text(text) if text.as_str().len() <= STUDIO_SEARCH_LEN)
            }
            STUDIO_SET_FIELD => {
                row && studio_key_ok(key)
                    && match value {
                        StudioValue::Number(n) => n.is_finite(),
                        _ => true,
                    }
            }
            STUDIO_SET_ATTR => {
                row && studio_attr_key_ok(key)
                    && rev == 0
                    && matches!(value, StudioValue::Text(text) if !text.is_empty() && text.as_str().len() <= STUDIO_ATTR_VALUE_LEN)
            }
            STUDIO_REMOVE_ATTR => row && studio_attr_key_ok(key) && rev == 0 && none,
            STUDIO_PLACE => {
                no_target
                    && studio_catalog_source(key).is_some()
                    && none
                    && rev == 0
                    && pos.iter().chain(rot.iter()).all(|v| v.is_finite())
                    && pos_in_world(pos)
                    && rot.iter().all(|v| v.abs() <= 3600.0)
            }
            STUDIO_REPLACE => row && studio_catalog_source(key).is_some() && none && rev == 0,
            STUDIO_SETTING => {
                no_target
                    && rev == 0
                    && match (key, value) {
                        ("grid", StudioValue::Number(v)) => (0.0..=1000.0).contains(v),
                        ("angle", StudioValue::Number(v)) => (0.0..=360.0).contains(v),
                        ("interior", StudioValue::Number(v)) => v.fract() == 0.0 && (0.0..=255.0).contains(v),
                        _ => false,
                    }
            }
            _ => false,
        }
}

/// Only `place` carries a pose.
fn pose_zero_unless(action: u8, pose_zero: bool) -> bool {
    action == STUDIO_PLACE || pose_zero
}

fn put_str8(b: &mut Writer, text: &str) {
    b.u8(text.len() as u8);
    b.bytes(text.as_bytes());
}

/// A `str8` of up to `max` bytes: UTF-8 without NUL or control characters.
fn read_str8(r: &mut Reader, max: usize) -> Option<String> {
    let len = usize::from(r.u8()?);
    if len > max {
        return None;
    }
    let text = std::str::from_utf8(r.take(len)?).ok()?;
    studio_text_ok(text, max).then(|| text.to_string())
}

fn read_parts(r: &mut Reader, max_parts: u8) -> Option<(u16, u8, u8)> {
    let serial = r.u16()?;
    let part = r.u8()?;
    let parts = r.u8()?;
    (parts >= 1 && parts <= max_parts && part < parts).then_some((serial, part, parts))
}

fn studio_state_put(b: &mut Writer, s: &StudioState) {
    b.u8(s.flags);
    b.put(s.rev);
    put_str8(b, &s.title);
    b.put(s.undo);
    b.put(s.redo);
    b.u8(s.interior);
    put_str8(b, &s.selected);
    put_str8(b, &s.hint);
    b.u8(s.sources);
    b.u8(s.groups.len() as u8);
    for g in &s.groups {
        put_str8(b, &g.key);
        put_str8(b, &g.label);
        b.put(g.count);
    }
}

fn studio_state_read(r: &mut Reader) -> Option<StudioState> {
    let mut s = StudioState {
        flags: r.u8()?,
        rev: r.u32()?,
        title: read_str8(r, STUDIO_TITLE_LEN)?,
        undo: r.u16()?,
        redo: r.u16()?,
        interior: r.u8()?,
        selected: read_str8(r, STUDIO_ID_LEN)?,
        hint: read_str8(r, STUDIO_HINT_LEN)?,
        sources: r.u8()?,
        groups: Vec::new(),
    };
    let count = r.u8()?;
    if usize::from(count) > MAX_STUDIO_GROUPS {
        return None;
    }
    for _ in 0..count {
        s.groups.push(StudioGroup {
            key: read_str8(r, STUDIO_KEY_LEN)?,
            label: read_str8(r, STUDIO_LABEL_LEN)?,
            count: r.u32()?,
        });
    }
    s.is_valid().then_some(s)
}

impl Inbound {
    pub(super) fn decode_studio(payload: &[u8]) -> Option<Inbound> {
        let mut r = Reader::new(payload);
        let event_id = r.u32()?;
        let action = r.u8()?;
        let rev = r.u32()?;
        let target = StudioText::new(&read_str8(&mut r, STUDIO_ID_LEN)?)?;
        let key = StudioText::new(&read_str8(&mut r, STUDIO_ACTION_KEY_LEN)?)?;
        let value = match r.u8()? {
            0 => StudioValue::None,
            1 => StudioValue::Number(f64::from_le_bytes(r.array()?)),
            2 => StudioValue::Toggle(r.flag()?),
            3 => StudioValue::Text(StudioText::new(&read_str8(&mut r, STUDIO_TEXT_LEN)?)?),
            _ => return None,
        };
        let count = usize::from(r.u8()?);
        if count > MAX_STUDIO_SEARCH_MODELS {
            return None;
        }
        let mut ids = Vec::with_capacity(count);
        for _ in 0..count {
            ids.push(r.u16()?);
        }
        let models = StudioModels::new(&ids)?;
        let pos = r.vec3()?;
        let rot = r.vec3()?;
        if !studio_action_shape_ok(action, rev, target.as_str(), key.as_str(), &value, &models, pos, rot) {
            return None;
        }
        r.finish(Inbound::StudioAction {
            event_id,
            action,
            rev,
            target,
            key,
            value,
            models,
            pos,
            rot,
        })
    }

    pub(super) fn encode_studio(&self) -> Option<Vec<u8>> {
        let Inbound::StudioAction {
            event_id,
            action,
            rev,
            ref target,
            ref key,
            ref value,
            ref models,
            pos,
            rot,
        } = *self
        else {
            return None;
        };
        let mut b = Writer::new(PKT_STUDIO_ACTION);
        b.put(event_id);
        b.u8(action);
        b.put(rev);
        put_str8(&mut b, target.as_str());
        put_str8(&mut b, key.as_str());
        match value {
            StudioValue::None => b.u8(0),
            StudioValue::Number(n) => {
                b.u8(1);
                b.put(*n);
            }
            StudioValue::Toggle(on) => {
                b.u8(2);
                b.u8(u8::from(*on));
            }
            StudioValue::Text(text) => {
                b.u8(3);
                put_str8(&mut b, text.as_str());
            }
        }
        b.u8(models.count);
        for id in models.as_slice() {
            b.put(*id);
        }
        b.vec3(&pos);
        b.vec3(&rot);
        Some(b.finish())
    }
}

impl Outbound {
    pub(super) fn encode_studio(&self) -> Option<Vec<u8>> {
        Some(match self {
            Outbound::StudioState { event_id, state } => {
                let mut b = Writer::new(PKT_STUDIO_STATE);
                b.put(*event_id);
                studio_state_put(&mut b, state);
                b.finish()
            }
            Outbound::StudioRows { event_id, rows } => {
                let mut b = Writer::new(PKT_STUDIO_ROWS);
                b.put(*event_id);
                b.put(rows.serial);
                b.u8(rows.part);
                b.u8(rows.parts);
                rows.head.put(&mut b);
                b.u8(rows.rows.len() as u8);
                for row in &rows.rows {
                    row.put(&mut b);
                }
                b.finish()
            }
            Outbound::StudioForm { event_id, form } => {
                let mut b = Writer::new(PKT_STUDIO_FORM);
                b.put(*event_id);
                b.put(form.serial);
                b.u8(form.part);
                b.u8(form.parts);
                form.head.put(&mut b);
                b.u8(form.items.len() as u8);
                for item in &form.items {
                    item.put(&mut b);
                }
                b.finish()
            }
            Outbound::StudioAnswer {
                event_id,
                key,
                ok,
                text,
            } => {
                let mut b = Writer::new(PKT_STUDIO_ANSWER);
                b.put(*event_id);
                put_str8(&mut b, key);
                b.u8(u8::from(*ok));
                put_str8(&mut b, text);
                b.finish()
            }
            _ => return None,
        })
    }

    pub(super) fn decode_studio(id: u8, payload: &[u8]) -> Option<Outbound> {
        let mut r = Reader::new(payload);
        let event_id = r.u32()?;
        match id {
            PKT_STUDIO_STATE => {
                let state = studio_state_read(&mut r)?;
                r.finish(Outbound::StudioState {
                    event_id,
                    state: Box::new(state),
                })
            }
            PKT_STUDIO_ROWS => {
                let (serial, part, parts) = read_parts(&mut r, MAX_STUDIO_ROWS_PARTS)?;
                let head = StudioRowsHead::read(&mut r)?;
                let count = usize::from(r.u8()?);
                if count > MAX_STUDIO_ROWS {
                    return None;
                }
                let mut rows = Vec::with_capacity(count);
                for _ in 0..count {
                    rows.push(StudioRow::read(&mut r)?);
                }
                r.finish(Outbound::StudioRows {
                    event_id,
                    rows: Box::new(StudioRowsPart {
                        serial,
                        part,
                        parts,
                        head,
                        rows,
                    }),
                })
            }
            PKT_STUDIO_FORM => {
                let (serial, part, parts) = read_parts(&mut r, MAX_STUDIO_FORM_PARTS)?;
                let head = StudioFormHead::read(&mut r)?;
                let count = usize::from(r.u8()?);
                if count > MAX_STUDIO_ITEMS {
                    return None;
                }
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(StudioItem::read(&mut r)?);
                }
                if !studio_items_ok(&head, &items) {
                    return None;
                }
                r.finish(Outbound::StudioForm {
                    event_id,
                    form: Box::new(StudioFormPart {
                        serial,
                        part,
                        parts,
                        head,
                        items,
                    }),
                })
            }
            PKT_STUDIO_ANSWER => {
                let key = read_str8(&mut r, STUDIO_ANSWER_KEY_LEN)?;
                let ok = r.flag()?;
                let text = read_str8(&mut r, STUDIO_ANSWER_TEXT_LEN)?;
                if key.is_empty() {
                    return None;
                }
                r.finish(Outbound::StudioAnswer {
                    event_id,
                    key,
                    ok,
                    text,
                })
            }
            _ => None,
        }
    }
}
