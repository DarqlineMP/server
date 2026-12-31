//! Arguments of edit sessions.

use mlua::{Table, Value};

use crate::protocol::{
    MAX_STUDIO_GROUPS, MAX_STUDIO_ITEMS, MAX_STUDIO_ROW_DEPTH, MAX_STUDIO_ROWS, STUDIO_ATTR_KEY_LEN,
    STUDIO_ATTR_VALUE_LEN, STUDIO_BLOCK_DOWN, STUDIO_BLOCK_REMOVE, STUDIO_BLOCK_UP, STUDIO_CATALOG_GAME,
    STUDIO_CATALOG_MODEL, STUDIO_CATALOG_NONE, STUDIO_CATALOG_PICKUP, STUDIO_CATALOG_VEHICLE, STUDIO_FORM_ATTACH,
    STUDIO_FORM_ATTRS, STUDIO_FORM_DELETE, STUDIO_FORM_DETACH, STUDIO_FORM_DUPLICATE, STUDIO_FORM_REPLACE,
    STUDIO_FORM_TITLE_LEN, STUDIO_HINT_LEN, STUDIO_ID_LEN, STUDIO_KEY_LEN, STUDIO_KINDS, STUDIO_LABEL_LEN,
    STUDIO_LINK_FROM, STUDIO_LINK_ON_DEMAND, STUDIO_NOTE_LEN, STUDIO_OPEN, STUDIO_PICKING, STUDIO_PLAY_SPAWN,
    STUDIO_REF_GO, STUDIO_REF_LOGIC, STUDIO_ROW_NAME_LEN, STUDIO_SEARCH_LEN, STUDIO_SOURCE_BUILDING,
    STUDIO_SOURCE_EFFECT, STUDIO_SOURCE_GAME, STUDIO_SOURCE_LOGIC, STUDIO_SOURCE_MODEL, STUDIO_SOURCE_PICKUP,
    STUDIO_SOURCE_VEHICLE, STUDIO_TEXT_LEN, STUDIO_TITLE_LEN, STUDIO_UNSAVED, StudioFieldValue, StudioFormHead,
    StudioGroup, StudioItem, StudioRow, StudioRowsHead, StudioState, studio_id_ok, studio_items_ok, studio_key_ok,
    studio_text_ok,
};
use crate::resource::handles::{colshape_arg, gang_zone_arg, object_arg, pickup_arg, vehicle_arg};
use crate::sdk::{EditEntity, EditParams};

const SELECTED_KINDS: &str = "selected must be an object, vehicle, pickup, gang zone or colshape handle, or false";

pub(crate) fn parse_edit(opts: Option<Table>) -> mlua::Result<EditParams> {
    let Some(t) = opts else {
        return Ok(EditParams::default());
    };
    let selected = match t.get::<Value>("selected")? {
        Value::Nil => None,
        Value::Boolean(false) => Some(None),
        Value::UserData(entity) => {
            let picked = vehicle_arg(&entity)
                .map(EditEntity::Vehicle)
                .or_else(|_| pickup_arg(&entity).map(EditEntity::Pickup))
                .or_else(|_| gang_zone_arg(&entity).map(EditEntity::GangZone))
                .or_else(|_| colshape_arg(&entity).map(EditEntity::Colshape))
                .or_else(|_| object_arg(&entity).map(EditEntity::Object))
                .map_err(|_| mlua::Error::RuntimeError(SELECTED_KINDS.into()))?;
            Some(Some(picked))
        }
        _ => {
            return Err(mlua::Error::RuntimeError(SELECTED_KINDS.into()));
        }
    };
    let camera = match t.get::<Option<Table>>("camera")? {
        None => None,
        Some(c) => Some((
            [c.get("x")?, c.get("y")?, c.get("z")?],
            [c.get("front_x")?, c.get("front_y")?, c.get("front_z")?],
        )),
    };
    Ok(EditParams {
        grid: t.get("grid")?,
        angle: t.get("angle")?,
        pick: t.get("pick")?,
        selected,
        camera,
    })
}

/// A text field of a Studio table: `name` up to `max` bytes, empty when absent.
fn studio_text(t: &Table, what: &str, name: &str, max: usize) -> mlua::Result<String> {
    let text: Option<String> = t.get(name)?;
    let text = text.unwrap_or_default();
    if !studio_text_ok(&text, max) {
        return Err(mlua::Error::RuntimeError(format!(
            "{what}: {name} is text up to {max} bytes without control characters"
        )));
    }
    Ok(text)
}

fn studio_bad(what: &str, why: &str) -> mlua::Error {
    mlua::Error::RuntimeError(format!("{what}: {why}"))
}

/// A kind by its name (`STUDIO_KINDS`); none when absent.
fn studio_kind(t: &Table, what: &str) -> mlua::Result<u8> {
    let Some(name) = t.get::<Option<String>>("kind")? else {
        return Ok(0);
    };
    match STUDIO_KINDS.iter().skip(1).position(|k| *k == name) {
        Some(at) => Ok(at as u8 + 1),
        None => Err(studio_bad(
            what,
            "a kind is object, vehicle, pickup, point, label, blip, marker, gang_zone, colshape_box, \
             colshape_sphere, colshape_cylinder, checkpoint, building_removal, effect, rule, variable or timer",
        )),
    }
}

/// Whether the flag `name` is set in `t`.
fn studio_flag(t: &Table, name: &str, flag: u8) -> mlua::Result<u8> {
    Ok(if super::opt_flag(t, name)?.unwrap_or(false) {
        flag
    } else {
        0
    })
}

fn studio_key(t: &Table, what: &str) -> mlua::Result<String> {
    let key = studio_text(t, what, "key", STUDIO_KEY_LEN)?;
    if !studio_key_ok(&key) {
        return Err(studio_bad(what, "a field's key is 1 to 16 of a-z, 0-9 and _"));
    }
    Ok(key)
}

/// What a row's or a form's model is: its catalog by name and the number.
fn studio_catalog(t: &Table, what: &str) -> mlua::Result<(u8, u16)> {
    let catalog: Option<String> = t.get("catalog")?;
    let model: Option<u16> = t.get("model")?;
    let catalog = match catalog.as_deref() {
        None => STUDIO_CATALOG_NONE,
        Some("game") => STUDIO_CATALOG_GAME,
        Some("vehicle") => STUDIO_CATALOG_VEHICLE,
        Some("pickup") => STUDIO_CATALOG_PICKUP,
        Some("model") => STUDIO_CATALOG_MODEL,
        Some(_) => {
            return Err(studio_bad(
                what,
                "catalog is \"game\", \"vehicle\", \"pickup\" or \"model\"",
            ));
        }
    };
    match (catalog, model) {
        (STUDIO_CATALOG_NONE, Some(_)) => Err(studio_bad(what, "a model needs its catalog")),
        (STUDIO_CATALOG_NONE, None) => Ok((catalog, 0)),
        (_, Some(model)) => Ok((catalog, model)),
        (_, None) => Err(studio_bad(what, "a catalog needs its model")),
    }
}

/// `dlmp.studio_state(player, state|nil)`: nil closes the Studio.
pub(crate) fn parse_studio_state(state: Option<Table>) -> mlua::Result<StudioState> {
    const WHAT: &str = "studio_state";
    let Some(t) = state else {
        return Ok(StudioState::default());
    };
    let mut flags = STUDIO_OPEN;
    if super::opt_flag(&t, "unsaved")?.unwrap_or(false) {
        flags |= STUDIO_UNSAVED;
    }
    if super::opt_flag(&t, "picking")?.unwrap_or(false) {
        flags |= STUDIO_PICKING;
    }
    if super::opt_flag(&t, "play_spawn")?.unwrap_or(false) {
        flags |= STUDIO_PLAY_SPAWN;
    }
    let mut sources = 0;
    if let Some(list) = t.get::<Option<Table>>("sources")? {
        for name in list.sequence_values::<String>() {
            sources |= match name?.as_str() {
                "game" => STUDIO_SOURCE_GAME,
                "vehicle" => STUDIO_SOURCE_VEHICLE,
                "pickup" => STUDIO_SOURCE_PICKUP,
                "logic" => STUDIO_SOURCE_LOGIC,
                "effect" => STUDIO_SOURCE_EFFECT,
                "building" => STUDIO_SOURCE_BUILDING,
                "model" => STUDIO_SOURCE_MODEL,
                _ => {
                    return Err(studio_bad(
                        WHAT,
                        "a source is game, vehicle, pickup, logic, effect, building or model",
                    ));
                }
            };
        }
    }
    let mut groups = Vec::new();
    if let Some(list) = t.get::<Option<Table>>("groups")? {
        for group in list.sequence_values::<Table>() {
            let group = group?;
            let key = studio_text(&group, WHAT, "key", STUDIO_KEY_LEN)?;
            if !studio_key_ok(&key) {
                return Err(studio_bad(WHAT, "a group's key is 1 to 16 of a-z, 0-9 and _"));
            }
            groups.push(StudioGroup {
                key,
                label: studio_text(&group, WHAT, "label", STUDIO_LABEL_LEN)?,
                kind: studio_kind(&group, WHAT)?,
                count: group.get::<Option<u32>>("count")?.unwrap_or(0),
            });
        }
    }
    if groups.len() > MAX_STUDIO_GROUPS {
        return Err(studio_bad(WHAT, "up to 16 groups"));
    }
    let selected = studio_text(&t, WHAT, "selected", STUDIO_ID_LEN)?;
    if !selected.is_empty() && !studio_id_ok(&selected) {
        return Err(studio_bad(WHAT, "an id is 1 to 64 of A-Z, a-z, 0-9, _, . and -"));
    }
    let state = StudioState {
        flags,
        rev: t.get::<Option<u32>>("rev")?.unwrap_or(0),
        title: studio_text(&t, WHAT, "title", STUDIO_TITLE_LEN)?,
        undo: t.get::<Option<u16>>("undo")?.unwrap_or(0),
        redo: t.get::<Option<u16>>("redo")?.unwrap_or(0),
        interior: t.get::<Option<u8>>("interior")?.unwrap_or(0),
        selected,
        hint: studio_text(&t, WHAT, "hint", STUDIO_HINT_LEN)?,
        sources,
        groups,
    };
    if !state.is_valid() {
        return Err(studio_bad(WHAT, "two groups have one key"));
    }
    Ok(state)
}

/// `dlmp.studio_rows(player, page)`: the head and the rows, each with the key of its group.
pub(crate) fn parse_studio_rows(t: Table) -> mlua::Result<(StudioRowsHead, Vec<(String, StudioRow)>)> {
    const WHAT: &str = "studio_rows";
    let search: Option<String> = t.get("search")?;
    let head = StudioRowsHead {
        search: search.is_some(),
        group: studio_text(&t, WHAT, "group", STUDIO_KEY_LEN)?,
        text: studio_text(&t, WHAT, "search", STUDIO_SEARCH_LEN)?,
        page: t.get::<Option<u16>>("page")?.unwrap_or(0),
        total: t.get::<Option<u32>>("total")?.unwrap_or(0),
        around: studio_text(&t, WHAT, "around", STUDIO_ID_LEN)?,
    };
    let mut rows = Vec::new();
    if let Some(list) = t.get::<Option<Table>>("rows")? {
        for row in list.sequence_values::<Table>() {
            let row = row?;
            let (catalog, model) = studio_catalog(&row, WHAT)?;
            let id = studio_text(&row, WHAT, "id", STUDIO_ID_LEN)?;
            if !studio_id_ok(&id) {
                return Err(studio_bad(WHAT, "a row's id is 1 to 64 of A-Z, a-z, 0-9, _, . and -"));
            }
            let depth = row.get::<Option<u8>>("depth")?.unwrap_or(0);
            if depth > MAX_STUDIO_ROW_DEPTH {
                return Err(studio_bad(WHAT, "a row's depth is up to 64"));
            }
            let group = studio_text(&row, WHAT, "group", STUDIO_KEY_LEN)?;
            rows.push((
                group,
                StudioRow {
                    id,
                    group: 0,
                    kind: studio_kind(&row, WHAT)?,
                    catalog,
                    model,
                    name: studio_text(&row, WHAT, "name", STUDIO_ROW_NAME_LEN)?,
                    depth,
                    off: super::opt_flag(&row, "off")?.unwrap_or(false),
                    broken: super::opt_flag(&row, "broken")?.unwrap_or(false),
                },
            ));
        }
    }
    if rows.len() > MAX_STUDIO_ROWS {
        return Err(studio_bad(WHAT, "up to 50 rows a page"));
    }
    Ok((head, rows))
}

fn studio_field(f: &Table) -> mlua::Result<StudioItem> {
    const WHAT: &str = "studio_form";
    let kind: String = f.get("type")?;
    match kind.as_str() {
        "block" => {
            return Ok(StudioItem::Block {
                group: studio_text(f, WHAT, "group", STUDIO_LABEL_LEN)?,
                key: studio_key(f, WHAT)?,
                title: studio_text(f, WHAT, "title", STUDIO_LABEL_LEN)?,
                flags: studio_flag(f, "remove", STUDIO_BLOCK_REMOVE)?
                    | studio_flag(f, "up", STUDIO_BLOCK_UP)?
                    | studio_flag(f, "down", STUDIO_BLOCK_DOWN)?,
            });
        }
        "note" => {
            return Ok(StudioItem::Note {
                group: studio_text(f, WHAT, "group", STUDIO_LABEL_LEN)?,
                warning: super::opt_flag(f, "warning")?.unwrap_or(false),
                text: studio_text(f, WHAT, "text", STUDIO_NOTE_LEN)?,
            });
        }
        "link" => {
            let pos: [f32; 3] = f.get("pos")?;
            return Ok(StudioItem::Link {
                kind: studio_kind(f, WHAT)?,
                flags: studio_flag(f, "from", STUDIO_LINK_FROM)? | studio_flag(f, "on_demand", STUDIO_LINK_ON_DEMAND)?,
                pos,
                name: studio_text(f, WHAT, "name", STUDIO_ROW_NAME_LEN)?,
            });
        }
        _ => {}
    }
    let key = studio_key(f, WHAT)?;
    let value = match kind.as_str() {
        "number" => StudioFieldValue::Number {
            value: f.get("value")?,
            min: f.get("min")?,
            max: f.get("max")?,
            whole: super::opt_flag(f, "whole")?.unwrap_or(false),
            axis: match f.get::<Option<String>>("axis")?.as_deref() {
                None => 0,
                Some("x") => 1,
                Some("y") => 2,
                Some("z") => 3,
                Some(_) => return Err(studio_bad(WHAT, "a field's axis is \"x\", \"y\" or \"z\"")),
            },
        },
        "toggle" => StudioFieldValue::Toggle(super::opt_flag(f, "value")?.unwrap_or(false)),
        "text" => StudioFieldValue::Text {
            max_len: f.get("max_len")?,
            value: studio_text(f, WHAT, "value", STUDIO_TEXT_LEN)?,
        },
        "color" => StudioFieldValue::Color {
            allow_none: super::opt_flag(f, "none")?.unwrap_or(false),
            value: f.get("value")?,
        },
        "choice" => {
            let options: Vec<String> = f.get("options")?;
            let value: String = f.get("value")?;
            let Some(at) = options.iter().position(|o| *o == value) else {
                return Err(studio_bad(WHAT, "a choice's value is one of its options"));
            };
            StudioFieldValue::Choice {
                options,
                value: u8::try_from(at).unwrap_or(u8::MAX),
            }
        }
        "reference" => StudioFieldValue::Reference {
            kind: studio_kind(f, WHAT)?,
            value: studio_text(f, WHAT, "value", STUDIO_ID_LEN)?,
            shown: studio_text(f, WHAT, "shown", STUDIO_ROW_NAME_LEN)?,
            empty: studio_text(f, WHAT, "empty", STUDIO_ROW_NAME_LEN)?,
            flags: studio_flag(f, "logic", STUDIO_REF_LOGIC)? | studio_flag(f, "go", STUDIO_REF_GO)?,
        },
        "add" => StudioFieldValue::Add {
            options: f.get("options")?,
        },
        _ => {
            return Err(studio_bad(
                WHAT,
                "a field's type is number, toggle, text, color, choice, reference, add, block, note or link",
            ));
        }
    };
    Ok(StudioItem::Field {
        group: studio_text(f, WHAT, "group", STUDIO_LABEL_LEN)?,
        key,
        label: studio_text(f, WHAT, "label", STUDIO_LABEL_LEN)?,
        value,
    })
}

/// `dlmp.studio_form(player, form|nil)`: nil clears the inspector.
pub(crate) fn parse_studio_form(form: Option<Table>) -> mlua::Result<(StudioFormHead, Vec<StudioItem>)> {
    const WHAT: &str = "studio_form";
    let Some(t) = form else {
        return Ok((StudioFormHead::default(), Vec::new()));
    };
    let id = studio_text(&t, WHAT, "id", STUDIO_ID_LEN)?;
    if !studio_id_ok(&id) {
        return Err(studio_bad(WHAT, "id is 1 to 64 of A-Z, a-z, 0-9, _, . and -"));
    }
    let parent = studio_text(&t, WHAT, "parent", STUDIO_ID_LEN)?;
    if !parent.is_empty() && !studio_id_ok(&parent) {
        return Err(studio_bad(WHAT, "parent is an id"));
    }
    let (catalog, model) = studio_catalog(&t, WHAT)?;
    let mut flags = 0;
    for (name, flag) in [
        ("attributes", STUDIO_FORM_ATTRS),
        ("duplicate", STUDIO_FORM_DUPLICATE),
        ("delete", STUDIO_FORM_DELETE),
        ("attach", STUDIO_FORM_ATTACH),
        ("detach", STUDIO_FORM_DETACH),
        ("replace", STUDIO_FORM_REPLACE),
    ] {
        if super::opt_flag(&t, name)?.unwrap_or(false) {
            flags |= flag;
        }
    }
    let head = StudioFormHead {
        rev: t.get::<Option<u32>>("rev")?.unwrap_or(0),
        id,
        title: studio_text(&t, WHAT, "title", STUDIO_FORM_TITLE_LEN)?,
        catalog,
        model,
        kind: studio_kind(&t, WHAT)?,
        parent,
        flags,
    };
    let mut items = Vec::new();
    if let Some(list) = t.get::<Option<Table>>("fields")? {
        for field in list.sequence_values::<Table>() {
            items.push(studio_field(&field?)?);
        }
    }
    if let Some(list) = t.get::<Option<Table>>("attrs")? {
        for attr in list.sequence_values::<Table>() {
            let attr = attr?;
            items.push(StudioItem::Attribute {
                key: studio_text(&attr, WHAT, "key", STUDIO_ATTR_KEY_LEN)?,
                value: studio_text(&attr, WHAT, "value", STUDIO_ATTR_VALUE_LEN)?,
            });
        }
    }
    if items.len() > MAX_STUDIO_ITEMS {
        return Err(studio_bad(WHAT, "up to 512 fields and attributes together"));
    }
    if !studio_items_ok(&head, &items) {
        return Err(studio_bad(
            WHAT,
            "a field breaks its limits (a number in min..max, a choice or an add of 1..32 options, a text within \
             max_len 1..255, a color 0..0xFFFFFF or none where allowed, a reference's value an id and its kind 0 \
             without one, a note of 1..160 bytes, a link within the world), a key repeats, or an attribute's key or \
             value is malformed",
        ));
    }
    Ok((head, items))
}
