//! Arguments of dialogs, forms, tables, menus, offers and moves to another server.

use mlua::{Lua, Table, Value};

use crate::protocol::{
    DIALOG_INPUT, DIALOG_LIST, DIALOG_MESSAGE, MAX_FORM_NUMBER, TABLE_ALIGN_CENTER, TABLE_ALIGN_LEFT, TABLE_ALIGN_RIGHT,
};
use crate::sdk::{
    DialogParams, FormField, FormFieldKind, FormParams, FormValue, MAX_MENU_DEPTH, MAX_MENU_TREE_ITEMS, MenuItem,
    MenuParams, OfferParams, RedirectParams, TableCell, TableColumn, TableParams,
};

use super::{opt, req};

/// `{title = "", text, accept = "Accept", decline = "Decline", duration_ms}`.
pub(crate) fn parse_offer(t: &Table) -> mlua::Result<OfferParams> {
    Ok(OfferParams {
        title: opt::<String>(t, "title", String::new())?,
        text: t.get("text")?,
        accept: opt::<String>(t, "accept", String::new())?,
        decline: opt::<String>(t, "decline", String::new())?,
        duration_ms: t.get("duration_ms")?,
    })
}

/// `{host = "", port, password = ""}`.
pub(crate) fn parse_redirect(t: &Table) -> mlua::Result<RedirectParams> {
    Ok(RedirectParams {
        host: opt::<String>(t, "host", String::new())?,
        port: req(t, "port")?,
        password: opt::<String>(t, "password", String::new())?,
    })
}

/// What `dlmp.show_dialog` was asked to show.
pub(crate) enum DialogSpec {
    Plain(DialogParams),
    Table(TableParams),
    Form(FormParams),
}

pub(crate) fn parse_dialog_spec(t: &Table) -> mlua::Result<DialogSpec> {
    Ok(match t.get::<Option<String>>("kind")?.as_deref() {
        Some("table") => DialogSpec::Table(parse_table(t, false)?),
        Some("form") => DialogSpec::Form(parse_form(t)?),
        _ => DialogSpec::Plain(parse_dialog(t)?),
    })
}

// What a text field holds with no `max_length`.
const FORM_TEXT_DEFAULT_LEN: usize = 64;

/// `{kind = "form", title = "", button1 = "OK", button2 = "", fields = {...}}`. See `parse_form_field`.
fn parse_form(t: &Table) -> mlua::Result<FormParams> {
    let mut fields = Vec::new();
    if let Some(list) = t.get::<Option<Table>>("fields")? {
        for field in list.sequence_values::<Table>() {
            fields.push(parse_form_field(&field?)?);
        }
    }
    Ok(FormParams {
        title: opt::<String>(t, "title", String::new())?,
        button1: opt::<String>(t, "button1", "OK".into())?,
        button2: opt::<String>(t, "button2", String::new())?,
        fields,
    })
}

/// `{name, label, type = "text"|"number"|"slider"|"checkbox"|"select", value?, ...}`: text takes `max_length`, a number
/// `min`, `max`, `step`, a slider must have all three, a select takes `options` and a 1-based `value`.
fn parse_form_field(t: &Table) -> mlua::Result<FormField> {
    let kind_name = req::<String>(t, "type")?;
    let number = |default_min: f64, default_max: f64| -> mlua::Result<(f64, f64, f64, f64)> {
        let min = opt::<f64>(t, "min", default_min)?;
        let max = opt::<f64>(t, "max", default_max)?;
        let start = if (min..=max).contains(&0.0) { 0.0 } else { min };
        Ok((min, max, opt::<f64>(t, "step", 0.0)?, opt::<f64>(t, "value", start)?))
    };
    let kind = match kind_name.as_str() {
        "text" => FormFieldKind::Text {
            value: opt::<String>(t, "value", String::new())?,
            max_len: opt::<usize>(t, "max_length", FORM_TEXT_DEFAULT_LEN)?,
        },
        "number" => {
            let (min, max, step, value) = number(-MAX_FORM_NUMBER, MAX_FORM_NUMBER)?;
            FormFieldKind::Number { min, max, step, value }
        }
        "slider" => {
            let (min, max, step, value) = number(req::<f64>(t, "min")?, req::<f64>(t, "max")?)?;
            FormFieldKind::Slider { min, max, step, value }
        }
        "checkbox" => FormFieldKind::Checkbox {
            value: super::opt_flag(t, "value")?.unwrap_or(false),
        },
        "select" => FormFieldKind::Select {
            options: req::<Vec<String>>(t, "options")?,
            value: opt::<usize>(t, "value", 1)?
                .checked_sub(1)
                .ok_or_else(|| mlua::Error::runtime("a select's value counts from 1"))?,
        },
        other => {
            return Err(mlua::Error::RuntimeError(format!(
                "unknown form field type '{other}' (text/number/slider/checkbox/select)"
            )));
        }
    };
    Ok(FormField {
        name: req::<String>(t, "name")?,
        label: req::<String>(t, "label")?,
        kind,
    })
}

/// The values of a form's answer as the callback gets them: by field name, a select's choice 1-based.
pub(crate) fn form_values_table(lua: &Lua, values: &[(String, FormValue)]) -> mlua::Result<Table> {
    let table = lua.create_table_with_capacity(0, values.len())?;
    for (name, value) in values {
        match value {
            FormValue::Text(text) => table.set(name.as_str(), text.as_str())?,
            FormValue::Number(number) => table.set(name.as_str(), *number)?,
            FormValue::Integer(number) => table.set(name.as_str(), *number)?,
            FormValue::Checked(on) => table.set(name.as_str(), *on)?,
            FormValue::Choice(index) => table.set(name.as_str(), u32::from(*index) + 1)?,
        }
    }
    Ok(table)
}

/// `{kind = "message"|"list"|"input", title = "", text = "", items?, button1 = "OK", button2 = ""}`.
fn parse_dialog(t: &Table) -> mlua::Result<DialogParams> {
    let kind = match opt::<String>(t, "kind", "message".into())?.as_str() {
        "message" => DIALOG_MESSAGE,
        "list" => DIALOG_LIST,
        "input" => DIALOG_INPUT,
        other => {
            return Err(mlua::Error::RuntimeError(format!(
                "unknown dialog kind '{other}' (message/list/input/table/form)"
            )));
        }
    };
    Ok(DialogParams {
        kind,
        title: opt::<String>(t, "title", String::new())?,
        body: opt::<String>(t, "text", String::new())?,
        items: opt::<Vec<String>>(t, "items", Vec::new())?,
        button1: opt::<String>(t, "button1", "OK".into())?,
        button2: opt::<String>(t, "button2", String::new())?,
    })
}

/// `{title = "", items = {{name, label, value = "", description = "", disabled = false, items = {...}, title = label}}}`.
/// An item's `items` make it a submenu, with its `title`. The depth and the budget stop a table that holds itself before
/// the walk runs away.
pub(crate) fn parse_menu(t: &Table) -> mlua::Result<MenuParams> {
    let mut budget = MAX_MENU_TREE_ITEMS;
    parse_menu_level(t, opt::<String>(t, "title", String::new())?, 1, &mut budget)
}

fn parse_menu_level(t: &Table, title: String, depth: usize, budget: &mut usize) -> mlua::Result<MenuParams> {
    if depth > MAX_MENU_DEPTH {
        return Err(mlua::Error::runtime("a menu goes down 4 levels at most"));
    }
    let mut items = Vec::new();
    if let Some(list) = t.get::<Option<Table>>("items")? {
        for item in list.sequence_values::<Table>() {
            let item = item?;
            *budget = budget
                .checked_sub(1)
                .ok_or_else(|| mlua::Error::runtime("a menu holds up to 1024 items"))?;
            let label = opt::<String>(&item, "label", String::new())?;
            let submenu = if item.contains_key("items")? {
                let sub_title = opt::<String>(&item, "title", label.clone())?;
                Some(parse_menu_level(&item, sub_title, depth + 1, budget)?)
            } else {
                None
            };
            items.push(MenuItem {
                name: opt::<String>(&item, "name", String::new())?,
                label,
                value: opt::<String>(&item, "value", String::new())?,
                description: opt::<String>(&item, "description", String::new())?,
                disabled: super::opt_flag(&item, "disabled")?.unwrap_or(false),
                submenu,
            });
        }
    }
    Ok(MenuParams { title, items })
}

/// `{title = "", button1 = "OK", button2 = "", columns = {...}, rows = {...}}`. A column is a title or
/// `{title, align = "left"|"center"|"right"}`; a row is a list of cells, each a string, a number or `{text, color}`.
/// A `passive` table takes no buttons.
pub(crate) fn parse_table(t: &Table, passive: bool) -> mlua::Result<TableParams> {
    let mut columns = Vec::new();
    if let Some(list) = t.get::<Option<Table>>("columns")? {
        for column in list.sequence_values::<Value>() {
            columns.push(parse_table_column(&column?)?);
        }
    }
    let mut rows = Vec::new();
    if let Some(list) = t.get::<Option<Table>>("rows")? {
        for row in list.sequence_values::<Table>() {
            let mut cells = Vec::new();
            for cell in row?.sequence_values::<Value>() {
                cells.push(parse_table_cell(&cell?)?);
            }
            rows.push(cells);
        }
    }
    let (button1, button2) = if passive {
        (String::new(), String::new())
    } else {
        (
            opt::<String>(t, "button1", "OK".into())?,
            opt::<String>(t, "button2", String::new())?,
        )
    };
    Ok(TableParams {
        title: opt::<String>(t, "title", String::new())?,
        button1,
        button2,
        columns,
        rows,
    })
}

fn parse_table_column(column: &Value) -> mlua::Result<TableColumn> {
    match column {
        Value::String(title) => Ok(TableColumn {
            title: title.to_str()?.to_string(),
            align: TABLE_ALIGN_LEFT,
        }),
        Value::Table(spec) => {
            let align = match opt::<String>(spec, "align", "left".into())?.as_str() {
                "left" => TABLE_ALIGN_LEFT,
                "center" => TABLE_ALIGN_CENTER,
                "right" => TABLE_ALIGN_RIGHT,
                other => {
                    return Err(mlua::Error::RuntimeError(format!(
                        "unknown column align '{other}' (left/center/right)"
                    )));
                }
            };
            Ok(TableColumn {
                title: opt::<String>(spec, "title", String::new())?,
                align,
            })
        }
        _ => Err(mlua::Error::runtime("a column is a title or {title, align}")),
    }
}

fn parse_table_cell(cell: &Value) -> mlua::Result<TableCell> {
    let plain = |text: String| TableCell { text, color: None };
    match cell {
        Value::String(text) => Ok(plain(text.to_str()?.to_string())),
        Value::Integer(number) => Ok(plain(number.to_string())),
        Value::Number(number) => Ok(plain(number.to_string())),
        Value::Table(spec) => Ok(TableCell {
            text: opt::<String>(spec, "text", String::new())?,
            color: spec.get::<Option<u32>>("color")?,
        }),
        _ => Err(mlua::Error::runtime("a cell is a string, a number or {text, color}")),
    }
}
