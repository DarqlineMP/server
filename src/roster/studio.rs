//! The Studio of an edit session: what its resource last sent it, and the check of its player's actions against that.
//! See docs/protocol/editor.md §The Studio.

use super::*;
use crate::event::{EditEntity, StudioAction, StudioValueArg};
use crate::protocol::{
    MAX_STUDIO_ATTRS, STUDIO_ACTION_KEY_LEN, STUDIO_ACTIONS, STUDIO_ANSWER_KEY_LEN, STUDIO_ANSWER_TEXT_LEN,
    STUDIO_ATTACH_BEGIN, STUDIO_BLOCK, STUDIO_BLOCK_OPS, STUDIO_DELETE, STUDIO_DETACH, STUDIO_DUPLICATE,
    STUDIO_FORM_ATTACH, STUDIO_FORM_ATTRS, STUDIO_FORM_DELETE, STUDIO_FORM_DETACH, STUDIO_FORM_DUPLICATE,
    STUDIO_FORM_REPLACE, STUDIO_ID_LEN, STUDIO_OPEN, STUDIO_PICK, STUDIO_PICK_BEGIN, STUDIO_PICK_CANCEL,
    STUDIO_PICKING, STUDIO_PLACE, STUDIO_PLACE_AREA, STUDIO_REF_GO, STUDIO_RELOAD_MODELS, STUDIO_REMOVE_ATTR,
    STUDIO_REPLACE, STUDIO_ROWS, STUDIO_SELECT_GROUP, STUDIO_SET_ATTR, STUDIO_SET_FIELD, STUDIO_SETTING,
    STUDIO_SOURCE_MODEL, StudioEntities, StudioFieldValue, StudioFormHead, StudioItem, StudioModels, StudioRow,
    StudioRowsHead, StudioRowsPart, StudioState, StudioText, StudioValue, studio_catalog_source, studio_text_ok,
};

/// What the core answers a field edit made on an older form with.
pub(crate) const STUDIO_STALE: &str = "the map changed meanwhile; try again";

/// What the core answers a `select_group` naming a zone the player is not shown with: the client's tool pairs every
/// group it proposes with one answer.
pub(crate) const STUDIO_NOT_SHOWN: &str = "a zone is not on your map";

/// What a field takes, as its form said. A pick sets a reference; here it takes only none, where it may be cleared.
#[derive(Debug, Clone, PartialEq)]
enum FieldCheck {
    Number { min: f64, max: f64, whole: bool },
    Toggle,
    Text { max_len: u8 },
    Color { allow_none: bool },
    Choice(Vec<String>),
    Reference { clearable: bool, pickable: bool },
}

#[derive(Debug, Clone, PartialEq)]
struct FormCheck {
    rev: u32,
    id: String,
    flags: u8,
    fields: Vec<(String, FieldCheck)>,
    attrs: Vec<String>,
    blocks: Vec<(String, u8)>,
}

/// The open Studio of a player's edit session.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct StudioCheck {
    sources: u8,
    picking: bool,
    groups: Vec<String>,
    rows_serial: u16,
    form_serial: u16,
    form: Option<FormCheck>,
}

/// Why the Studio was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StudioError {
    PlayerNotFound,
    NoSession,
    NotOpen,
    Invalid,
    QueueFull,
}

/// A `StudioAction` as it came, already of a valid shape (the decoder's `studio_action_shape_ok`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct StudioActionIn {
    pub(crate) action: u8,
    pub(crate) rev: u32,
    pub(crate) target: StudioText<STUDIO_ID_LEN>,
    pub(crate) key: StudioText<STUDIO_ACTION_KEY_LEN>,
    pub(crate) value: StudioValue,
    pub(crate) models: StudioModels,
    pub(crate) entities: StudioEntities,
    pub(crate) pos: [f32; 3],
    pub(crate) rot: [f32; 3],
}

fn field_check(value: &StudioFieldValue) -> FieldCheck {
    match value {
        StudioFieldValue::Number { min, max, whole, .. } => FieldCheck::Number {
            min: *min,
            max: *max,
            whole: *whole,
        },
        StudioFieldValue::Toggle(_) => FieldCheck::Toggle,
        StudioFieldValue::Text { max_len, .. } => FieldCheck::Text { max_len: *max_len },
        StudioFieldValue::Color { allow_none, .. } => FieldCheck::Color {
            allow_none: *allow_none,
        },
        StudioFieldValue::Choice { options, .. } | StudioFieldValue::Add { options } => {
            FieldCheck::Choice(options.clone())
        }
        StudioFieldValue::Reference { empty, flags, .. } => FieldCheck::Reference {
            clearable: !empty.is_empty(),
            pickable: flags & STUDIO_REF_GO == 0,
        },
    }
}

/// The value a field takes from the wire, or None when it does not take this one.
fn field_value(check: &FieldCheck, value: &StudioValue) -> Option<StudioValueArg> {
    match (check, value) {
        (FieldCheck::Number { min, max, whole }, StudioValue::Number(n)) => {
            if !(n.is_finite() && *min <= *n && *n <= *max) {
                return None;
            }
            if *whole {
                (n.fract() == 0.0).then_some(StudioValueArg::Integer(*n as i64))
            } else {
                Some(StudioValueArg::Number(*n))
            }
        }
        (FieldCheck::Toggle, StudioValue::Toggle(on)) => Some(StudioValueArg::Toggle(*on)),
        (FieldCheck::Text { max_len }, StudioValue::Text(text)) => studio_text_ok(text.as_str(), usize::from(*max_len))
            .then(|| StudioValueArg::Text(text.as_str().to_string())),
        (FieldCheck::Color { .. }, StudioValue::Number(n)) => (n.fract() == 0.0
            && (0.0..=f64::from(0xFF_FFFFu32)).contains(n))
        .then_some(StudioValueArg::Color(Some(*n as u32))),
        (FieldCheck::Color { allow_none: true }, StudioValue::None) => Some(StudioValueArg::Color(None)),
        (FieldCheck::Reference { clearable: true, .. }, StudioValue::None) => Some(StudioValueArg::None),
        (FieldCheck::Choice(options), StudioValue::Text(text)) => options
            .iter()
            .any(|o| o == text.as_str())
            .then(|| StudioValueArg::Text(text.as_str().to_string())),
        _ => None,
    }
}

impl StudioCheck {
    /// The input an action proposes, or None when the Studio refuses it: see the table of docs/protocol/editor.md
    /// §StudioAction. `Err` holds a field key a stale edit is answered for.
    fn check(&self, a: &StudioActionIn) -> Result<Option<StudioAction>, String> {
        let target = a.target.as_str();
        let key = a.key.as_str();
        let form = self.form.as_ref();
        let on_form = |flag: u8| form.is_some_and(|f| f.id == target && (flag == 0 || f.flags & flag != 0));
        let mut value = match a.value {
            StudioValue::None => StudioValueArg::None,
            StudioValue::Number(n) => StudioValueArg::Number(n),
            StudioValue::Toggle(on) => StudioValueArg::Toggle(on),
            StudioValue::Text(text) => StudioValueArg::Text(text.as_str().to_string()),
        };
        let ok = match a.action {
            STUDIO_SETTING if key == "interior" => {
                if let StudioValueArg::Number(interior) = value {
                    value = StudioValueArg::Integer(interior as i64);
                }
                true
            }
            STUDIO_ROWS => {
                if let StudioValueArg::Number(page) = value {
                    value = StudioValueArg::Integer(page as i64);
                }
                self.groups.iter().any(|g| g == key)
            }
            STUDIO_SET_FIELD => {
                let Some(form) = form.filter(|f| f.id == target) else {
                    return Ok(None);
                };
                let Some((_, check)) = form.fields.iter().find(|(k, _)| k == key) else {
                    return Ok(None);
                };
                if a.rev != form.rev {
                    return Err(key.to_string());
                }
                match field_value(check, &a.value) {
                    Some(typed) => {
                        value = typed;
                        true
                    }
                    None => false,
                }
            }
            STUDIO_SET_ATTR => {
                on_form(STUDIO_FORM_ATTRS)
                    && form.is_some_and(|f| f.attrs.iter().any(|k| k == key) || f.attrs.len() < MAX_STUDIO_ATTRS)
            }
            STUDIO_REMOVE_ATTR => on_form(STUDIO_FORM_ATTRS) && form.is_some_and(|f| f.attrs.iter().any(|k| k == key)),
            STUDIO_DUPLICATE => on_form(STUDIO_FORM_DUPLICATE),
            STUDIO_DELETE => on_form(STUDIO_FORM_DELETE),
            STUDIO_ATTACH_BEGIN => on_form(STUDIO_FORM_ATTACH),
            STUDIO_DETACH => on_form(STUDIO_FORM_DETACH),
            STUDIO_PICK | STUDIO_PICK_CANCEL => self.picking,
            STUDIO_PICK_BEGIN => form.is_some_and(|f| {
                f.id == target
                    && f.fields
                        .iter()
                        .any(|(k, c)| k == key && matches!(c, FieldCheck::Reference { pickable: true, .. }))
            }),
            STUDIO_BLOCK => {
                let Some(form) = form.filter(|f| f.id == target) else {
                    return Ok(None);
                };
                let Some(&(_, flags)) = form.blocks.iter().find(|(k, _)| k == key) else {
                    return Ok(None);
                };
                if a.rev != form.rev {
                    return Err(key.to_string());
                }
                // The decoder took 0, 1 or 2: remove, up, down, each offered by one bit.
                let op = match a.value {
                    StudioValue::Number(op) => op as usize,
                    _ => return Ok(None),
                };
                value = StudioValueArg::Text(STUDIO_BLOCK_OPS[op].to_string());
                flags & (1 << op) != 0
            }
            STUDIO_PLACE | STUDIO_PLACE_AREA => studio_catalog_source(key).is_some_and(|s| self.sources & s != 0),
            // The roster checks its entities: it knows what is shown to whom.
            STUDIO_SELECT_GROUP => true,
            STUDIO_REPLACE => {
                on_form(STUDIO_FORM_REPLACE) && studio_catalog_source(key).is_some_and(|s| self.sources & s != 0)
            }
            STUDIO_RELOAD_MODELS => self.sources & STUDIO_SOURCE_MODEL != 0,
            _ => true,
        };
        Ok(ok.then(|| StudioAction {
            action: STUDIO_ACTIONS[usize::from(a.action)],
            target: target.to_string(),
            key: key.to_string(),
            value,
            models: a.models.as_slice().to_vec(),
            entities: Vec::new(),
            pos: a.pos,
            rot: a.rot,
        }))
    }
}

impl Roster {
    /// The client of player `id` with an edit session, its address with it.
    fn studio_client(&mut self, id: u32) -> Result<(SocketAddr, &mut Client), StudioError> {
        let (&addr, c) = self.clients.entry_by_id_mut(id).ok_or(StudioError::PlayerNotFound)?;
        if c.player.edit.is_none() {
            return Err(StudioError::NoSession);
        }
        Ok((addr, c))
    }

    /// Opens, updates or (with `STUDIO_OPEN` off) closes the Studio of player `id`'s edit session. A closed Studio drops
    /// what its rows and form were.
    pub(crate) fn studio_state(&mut self, id: u32, state: StudioState) -> Result<Vec<Send>, StudioError> {
        if !state.is_valid() {
            return Err(StudioError::Invalid);
        }
        let now = self.now;
        let (addr, c) = self.studio_client(id)?;
        let open = state.flags & STUDIO_OPEN != 0;
        let check = StudioCheck {
            sources: state.sources,
            picking: state.flags & STUDIO_PICKING != 0,
            groups: state.groups.iter().map(|g| g.key.clone()).collect(),
            ..c.player.studio.as_deref().cloned().unwrap_or_default()
        };
        let packet = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::StudioState {
                event_id,
                state: Box::new(state.clone()),
            })
            .ok_or(StudioError::QueueFull)?;
        c.player.studio = open.then(|| Box::new(check));
        Ok(vec![Send::one(addr, packet)])
    }

    pub(crate) fn studio_groups(&self, id: u32) -> Vec<String> {
        self.clients
            .by_id(id)
            .and_then(|c| c.player.studio.as_deref())
            .map(|s| s.groups.clone())
            .unwrap_or_default()
    }

    fn open_studio(&mut self, id: u32) -> Result<(SocketAddr, &mut Client), StudioError> {
        let (addr, c) = self.studio_client(id)?;
        if c.player.studio.is_none() {
            return Err(StudioError::NotOpen);
        }
        Ok((addr, c))
    }

    /// Sends a page of the scene list. Its rows' groups are indexes into the groups of the last state.
    pub(crate) fn studio_rows(
        &mut self,
        id: u32,
        head: StudioRowsHead,
        rows: Vec<StudioRow>,
    ) -> Result<Vec<Send>, StudioError> {
        let now = self.now;
        let (addr, c) = self.open_studio(id)?;
        let check = c.player.studio.as_deref_mut().ok_or(StudioError::NotOpen)?;
        let groups = check.groups.len();
        if rows.iter().any(|r| usize::from(r.group) >= groups) || (!head.search && !check.groups.contains(&head.group))
        {
            return Err(StudioError::Invalid);
        }
        let serial = check.rows_serial.wrapping_add(1);
        let parts: Vec<StudioRowsPart> = head.parts(serial, &rows).ok_or(StudioError::Invalid)?;
        if c.reliable.droppable_room() < parts.len() {
            return Err(StudioError::QueueFull);
        }
        check.rows_serial = serial;
        let mut out = Vec::with_capacity(parts.len());
        for part in parts {
            let packet = c
                .reliable
                .enqueue(now, |event_id| Outbound::StudioRows {
                    event_id,
                    rows: Box::new(part.clone()),
                })
                .ok_or(StudioError::QueueFull)?;
            out.push(Send::one(addr, packet));
        }
        Ok(out)
    }

    /// Sends the inspector's form; an empty id clears it. Actions are checked against the last one sent. A form that
    /// does not go drops the last one too: the resource has moved on, so no action on the older form is taken.
    pub(crate) fn studio_form(
        &mut self,
        id: u32,
        head: StudioFormHead,
        items: Vec<StudioItem>,
    ) -> Result<Vec<Send>, StudioError> {
        let now = self.now;
        let (addr, c) = self.open_studio(id)?;
        let check = c.player.studio.as_deref_mut().ok_or(StudioError::NotOpen)?;
        let serial = check.form_serial.wrapping_add(1);
        let parts = match head.parts(serial, &items) {
            Some(parts) if c.reliable.droppable_room() >= parts.len() => parts,
            parts => {
                check.form = None;
                return Err(if parts.is_none() {
                    StudioError::Invalid
                } else {
                    StudioError::QueueFull
                });
            }
        };
        check.form_serial = serial;
        check.form = (!head.id.is_empty()).then(|| FormCheck {
            rev: head.rev,
            id: head.id.clone(),
            flags: head.flags,
            fields: items
                .iter()
                .filter_map(|item| match item {
                    StudioItem::Field { key, value, .. } => Some((key.clone(), field_check(value))),
                    _ => None,
                })
                .collect(),
            attrs: items
                .iter()
                .filter_map(|item| match item {
                    StudioItem::Attribute { key, .. } => Some(key.clone()),
                    _ => None,
                })
                .collect(),
            blocks: items
                .iter()
                .filter_map(|item| match item {
                    StudioItem::Block { key, flags, .. } => Some((key.clone(), *flags)),
                    _ => None,
                })
                .collect(),
        });
        let mut out = Vec::with_capacity(parts.len());
        for part in parts {
            let packet = c
                .reliable
                .enqueue(now, |event_id| Outbound::StudioForm {
                    event_id,
                    form: Box::new(part.clone()),
                })
                .ok_or(StudioError::QueueFull)?;
            out.push(Send::one(addr, packet));
        }
        Ok(out)
    }

    /// Answers an action: `key` names what it answers, `text` why it was refused or what was done.
    pub(crate) fn studio_answer(&mut self, id: u32, key: &str, ok: bool, text: &str) -> Result<Vec<Send>, StudioError> {
        if key.is_empty()
            || !studio_text_ok(key, STUDIO_ANSWER_KEY_LEN)
            || !studio_text_ok(text, STUDIO_ANSWER_TEXT_LEN)
        {
            return Err(StudioError::Invalid);
        }
        let now = self.now;
        let (addr, c) = self.open_studio(id)?;
        let packet = c
            .reliable
            .enqueue(now, |event_id| Outbound::StudioAnswer {
                event_id,
                key: key.to_string(),
                ok,
                text: text.to_string(),
            })
            .ok_or(StudioError::QueueFull)?;
        Ok(vec![Send::one(addr, packet)])
    }

    /// A `StudioAction` of the connection at `addr`: the proposal of its player if the Studio takes it, and what a stale
    /// field edit is answered with.
    pub(crate) fn accept_studio_action(
        &mut self,
        addr: SocketAddr,
        action: StudioActionIn,
    ) -> (Option<(u32, StudioAction)>, Vec<Send>) {
        let now = self.now;
        let Some(c) = self.clients.get_mut(&addr) else {
            return (None, Vec::new());
        };
        let player = c.player.id;
        let Some(check) = c.player.studio.as_deref().filter(|_| c.player.edit.is_some()) else {
            return (None, Vec::new());
        };
        match check.check(&action) {
            Ok(Some(mut input)) if action.action == STUDIO_SELECT_GROUP => {
                // Every zone shown to this player, so visible to it and in its scope, as an EntityEdit selection.
                let scope = c.player.scope;
                for &id in action.entities.as_slice() {
                    // The shown set first: it is a lookup, the world's zones a scan.
                    let shown = c.shown_elements.has_gang_zone(id)
                        && self
                            .world_elements
                            .gang_zone_for(id, player)
                            .is_some_and(|(spec, _)| spec.scope == scope);
                    if !shown {
                        let packet = c.reliable.enqueue(now, |event_id| Outbound::StudioAnswer {
                            event_id,
                            key: STUDIO_ACTIONS[usize::from(STUDIO_SELECT_GROUP)].to_string(),
                            ok: false,
                            text: STUDIO_NOT_SHOWN.to_string(),
                        });
                        return (None, packet.map(|packet| Send::one(addr, packet)).into_iter().collect());
                    }
                    input.entities.push(EditEntity::GangZone(crate::ids::GangZoneId(id)));
                }
                (Some((player, input)), Vec::new())
            }
            Ok(input) => (input.map(|input| (player, input)), Vec::new()),
            Err(key) => {
                let packet = c.reliable.enqueue(now, |event_id| Outbound::StudioAnswer {
                    event_id,
                    key: key.clone(),
                    ok: false,
                    text: STUDIO_STALE.to_string(),
                });
                (None, packet.map(|packet| Send::one(addr, packet)).into_iter().collect())
            }
        }
    }
}
