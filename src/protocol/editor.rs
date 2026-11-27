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
            _ => return None,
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
            _ => return None,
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
            _ => None,
        }
    }
}
