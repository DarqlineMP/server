//! Dialogs, tables, forms, menus, offers and resource views.

use std::collections::HashSet;
use std::sync::Arc;

use crate::client_files::ClientResource;
use crate::dialogs::{FormContent, FormRule, MenuEntry, MenuLevel, OfferShowError, TableContent};
use crate::ids::{DialogId, MenuId, OfferId, PlayerId, ViewId};
use crate::protocol::{
    DIALOG_BODY_LEN, DIALOG_BUTTON_LEN, DIALOG_FORM_VALUES_LEN, DIALOG_INPUT, DIALOG_LIST, DIALOG_TITLE_LEN,
    FORM_FIELD_NUMBER, FORM_FIELD_SLIDER, FORM_MIN_STEP, FormFieldBody, MAX_DIALOG_ITEMS, MAX_FORM_FIELDS,
    MAX_FORM_LABEL_LEN, MAX_FORM_NUMBER, MAX_FORM_OPTIONS, MAX_FORM_TEXT_LEN, MAX_MENU_DESCRIPTION_LEN, MAX_MENU_ITEMS,
    MAX_MENU_LABEL_LEN, MAX_MENU_VALUE_LEN, MAX_TABLE_CELL_LEN, MAX_TABLE_COLUMNS, MAX_TABLE_ROWS, MENU_ITEM_DISABLED,
    MENU_ITEM_SUBMENU, OFFER_DURATION_MAX_MS, OFFER_DURATION_MIN_MS, TABLE_ALIGN_LEFT, TABLE_ALIGN_RIGHT,
    TABLE_COLUMN_TITLE_LEN, form_number_on_grid, put_form_field, put_menu_item, put_table_cell,
};
use crate::roster::{OfferContent, TableUpdateError, ViewError};
use crate::send::Send;
use crate::views::ViewParams;

use super::error::ApiError;
use super::hud::hud_text;
use super::{ServerApi, has_control, text_field};

/// A modal dialog to show. A list's items are `items`; `body` is the text of the other kinds. An empty `button2` = none.
#[derive(Debug, Clone)]
pub struct DialogParams {
    pub kind: u8,
    pub title: String,
    pub body: String,
    pub items: Vec<String>,
    pub button1: String,
    pub button2: String,
}

/// One column of a table: its heading and how its cells align.
#[derive(Debug, Clone)]
pub struct TableColumn {
    pub title: String,
    pub align: u8,
}

/// One cell of a table; no color = the theme's text color.
#[derive(Debug, Clone)]
pub struct TableCell {
    pub text: String,
    pub color: Option<u32>,
}

/// The content of a table. Every row has one cell per column. A passive table has no buttons; a dialog needs `button1`.
#[derive(Debug, Clone)]
pub struct TableParams {
    pub title: String,
    pub button1: String,
    pub button2: String,
    pub columns: Vec<TableColumn>,
    pub rows: Vec<Vec<TableCell>>,
}

/// What one field of a form asks for, with its starting value. `step` 0 on a number = any value in range.
#[derive(Debug, Clone)]
pub enum FormFieldKind {
    Text { value: String, max_len: usize },
    Number { min: f64, max: f64, step: f64, value: f64 },
    Slider { min: f64, max: f64, step: f64, value: f64 },
    Checkbox { value: bool },
    Select { options: Vec<String>, value: usize },
}

/// One field of a form. `name` keys its value in the answer and stays on the server.
#[derive(Debug, Clone)]
pub struct FormField {
    pub name: String,
    pub label: String,
    pub kind: FormFieldKind,
}

/// A form to show: several fields in one window. An empty `button2` = none.
#[derive(Debug, Clone)]
pub struct FormParams {
    pub title: String,
    pub button1: String,
    pub button2: String,
    pub fields: Vec<FormField>,
}

/// A level of a menu to show.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuParams {
    pub title: String,
    pub items: Vec<MenuItem>,
}

/// An item of a menu. `name` is what the resource hears; it stays on the server. An item with a `submenu` opens it instead
/// of being picked.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    pub name: String,
    pub label: String,
    pub value: String,
    pub description: String,
    pub disabled: bool,
    pub submenu: Option<MenuParams>,
}

/// A card to answer in time. Empty `accept` and `decline` take the stock words.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OfferParams {
    pub title: String,
    pub text: String,
    pub accept: String,
    pub decline: String,
    pub duration_ms: u32,
}

/// Levels a menu goes down, root included.
pub const MAX_MENU_DEPTH: usize = 4;
/// Items of a whole menu: its tree stays on the server for as long as the player keeps it open.
pub const MAX_MENU_TREE_ITEMS: usize = 1024;

// The range, grid and start of a number field or slider. A step of at least 1e-6 and 1e-9 of the largest bound keeps an
// answer's rounding within what the grid check tolerates.
fn form_number_rule(tag: u8, min: f64, max: f64, step: f64, value: f64) -> Result<FormRule, ApiError> {
    let in_bounds = |v: f64| v.is_finite() && v.abs() <= MAX_FORM_NUMBER;
    if !in_bounds(min) || !in_bounds(max) || min >= max {
        return Err(ApiError::InvalidDialog("a number field needs min < max, within 1e12"));
    }
    if !step.is_finite() || step < 0.0 || step > max - min {
        return Err(ApiError::InvalidDialog(
            "a step is positive and no wider than the range",
        ));
    }
    if tag == FORM_FIELD_SLIDER && step == 0.0 {
        return Err(ApiError::InvalidDialog("a slider needs a step"));
    }
    if step != 0.0 && step < FORM_MIN_STEP.max(min.abs().max(max.abs()) * 1e-9) {
        return Err(ApiError::InvalidDialog("a step is too fine for its range"));
    }
    if !(value >= min && value <= max) || form_number_on_grid(value, min, max, step).is_none() {
        return Err(ApiError::InvalidDialog("a field's value is outside its range or step"));
    }
    Ok(FormRule::Number { tag, min, max, step })
}

fn form_content(params: &FormParams) -> Result<FormContent, ApiError> {
    if !(1..=MAX_FORM_FIELDS).contains(&params.fields.len()) {
        return Err(ApiError::InvalidDialog("a form holds 1..=16 fields"));
    }
    if params.button1.is_empty() {
        return Err(ApiError::InvalidDialog("the first button needs a label"));
    }
    if has_control(&params.title) || has_control(&params.button1) || has_control(&params.button2) {
        return Err(ApiError::InvalidDialog("a title or button label is one line of text"));
    }
    let one_line = |text: &str| !text.is_empty() && text.len() <= MAX_FORM_LABEL_LEN && !has_control(text);
    let mut body = Vec::new();
    let mut fields: Vec<(String, FormRule)> = Vec::with_capacity(params.fields.len());
    // Tag and value of every field at its longest: the answer has to fit its packet.
    let mut answer_len = 0;
    for field in &params.fields {
        if !one_line(&field.name) || fields.iter().any(|(name, _)| *name == field.name) {
            return Err(ApiError::InvalidDialog(
                "a field needs a unique name, one line of up to 63 bytes",
            ));
        }
        if !one_line(&field.label) {
            return Err(ApiError::InvalidDialog("a field label is one line of 1..=63 bytes"));
        }
        let (rule, wire) = match &field.kind {
            FormFieldKind::Text { value, max_len } => {
                if !(1..=MAX_FORM_TEXT_LEN).contains(max_len) {
                    return Err(ApiError::InvalidDialog("a text field's length limit is 1..=255 bytes"));
                }
                if value.len() > *max_len || has_control(value) {
                    return Err(ApiError::InvalidDialog(
                        "a text field's value is one line within its limit",
                    ));
                }
                (
                    FormRule::Text { max_len: *max_len },
                    FormFieldBody::Text {
                        max_len: *max_len as u8, // <= MAX_FORM_TEXT_LEN
                        value,
                    },
                )
            }
            FormFieldKind::Number { min, max, step, value } | FormFieldKind::Slider { min, max, step, value } => {
                let tag = if matches!(field.kind, FormFieldKind::Slider { .. }) {
                    FORM_FIELD_SLIDER
                } else {
                    FORM_FIELD_NUMBER
                };
                (
                    form_number_rule(tag, *min, *max, *step, *value)?,
                    FormFieldBody::Number {
                        tag,
                        min: *min,
                        max: *max,
                        step: *step,
                        value: *value,
                    },
                )
            }
            FormFieldKind::Checkbox { value } => (FormRule::Checkbox, FormFieldBody::Checkbox { value: *value }),
            FormFieldKind::Select { options, value } => {
                if options.is_empty() || options.len() > MAX_FORM_OPTIONS {
                    return Err(ApiError::InvalidDialog("a select holds 1..=32 options"));
                }
                if !options.iter().all(|option| one_line(option)) {
                    return Err(ApiError::InvalidDialog("an option is one line of 1..=63 bytes"));
                }
                if *value >= options.len() {
                    return Err(ApiError::InvalidDialog("a select's value is past its options"));
                }
                let count = options.len() as u8; // <= MAX_FORM_OPTIONS
                (
                    FormRule::Select { options: count },
                    FormFieldBody::Select {
                        options,
                        value: *value as u8, // < the option count
                    },
                )
            }
        };
        put_form_field(&mut body, &field.label, &wire);
        answer_len += wire.answer_len();
        fields.push((field.name.clone(), rule));
    }
    if answer_len > DIALOG_FORM_VALUES_LEN {
        return Err(ApiError::InvalidDialog(
            "the values of a form can take up to 1024 bytes",
        ));
    }
    if body.len() > DIALOG_BODY_LEN {
        return Err(ApiError::InvalidDialog("a form takes up to 1024 bytes"));
    }
    let mut wire_body = [0u8; DIALOG_BODY_LEN];
    wire_body[..body.len()].copy_from_slice(&body);
    Ok(FormContent {
        title: text_field::<DIALOG_TITLE_LEN>(&params.title).ok_or(ApiError::InvalidDialog("title too long"))?,
        button1: text_field::<DIALOG_BUTTON_LEN>(&params.button1)
            .ok_or(ApiError::InvalidDialog("button label too long"))?,
        button2: text_field::<DIALOG_BUTTON_LEN>(&params.button2)
            .ok_or(ApiError::InvalidDialog("button label too long"))?,
        body: wire_body,
        fields,
    })
}

// `passive`: a table with no buttons, for a dialog the first button is required.
fn table_content(params: &TableParams, passive: bool) -> Result<TableContent, ApiError> {
    let columns = params.columns.len();
    if !(1..=MAX_TABLE_COLUMNS).contains(&columns) {
        return Err(ApiError::InvalidDialog("a table holds 1..=8 columns"));
    }
    if params.rows.len() > MAX_TABLE_ROWS {
        return Err(ApiError::InvalidDialog("a table holds up to 256 rows"));
    }
    if passive && !(params.button1.is_empty() && params.button2.is_empty()) {
        return Err(ApiError::InvalidDialog("a passive table has no buttons"));
    }
    if !passive && params.button1.is_empty() {
        return Err(ApiError::InvalidDialog("the first button needs a label"));
    }
    if has_control(&params.title) || has_control(&params.button1) || has_control(&params.button2) {
        return Err(ApiError::InvalidDialog("a title or button label is one line of text"));
    }
    let mut align = [TABLE_ALIGN_LEFT; MAX_TABLE_COLUMNS];
    let mut column_titles = [[0u8; TABLE_COLUMN_TITLE_LEN]; MAX_TABLE_COLUMNS];
    for (index, column) in params.columns.iter().enumerate() {
        if column.align > TABLE_ALIGN_RIGHT {
            return Err(ApiError::InvalidDialog("unknown column alignment"));
        }
        if has_control(&column.title) {
            return Err(ApiError::InvalidDialog("a column title is one line of text"));
        }
        align[index] = column.align;
        column_titles[index] = text_field::<TABLE_COLUMN_TITLE_LEN>(&column.title)
            .ok_or(ApiError::InvalidDialog("column title too long"))?;
    }
    let mut rows = Vec::with_capacity(params.rows.len());
    for row in &params.rows {
        if row.len() != columns {
            return Err(ApiError::InvalidDialog("a row needs one cell per column"));
        }
        let mut encoded = Vec::new();
        for cell in row {
            if cell.text.len() > MAX_TABLE_CELL_LEN {
                return Err(ApiError::InvalidDialog("cell text too long"));
            }
            if has_control(&cell.text) {
                return Err(ApiError::InvalidDialog("a cell is one line of text"));
            }
            if cell.color.is_some_and(|rgb| rgb > 0xFF_FFFF) {
                return Err(ApiError::InvalidDialog("a cell color is 0xRRGGBB"));
            }
            put_table_cell(&mut encoded, &cell.text, cell.color);
        }
        rows.push(encoded);
    }
    Ok(TableContent {
        title: text_field::<DIALOG_TITLE_LEN>(&params.title).ok_or(ApiError::InvalidDialog("title too long"))?,
        button1: text_field::<DIALOG_BUTTON_LEN>(&params.button1)
            .ok_or(ApiError::InvalidDialog("button label too long"))?,
        button2: text_field::<DIALOG_BUTTON_LEN>(&params.button2)
            .ok_or(ApiError::InvalidDialog("button label too long"))?,
        columns: columns as u8, // <= MAX_TABLE_COLUMNS
        align,
        column_titles,
        rows,
    })
}

fn menu_level(params: &MenuParams, depth: usize, names: &mut HashSet<String>) -> Result<MenuLevel, ApiError> {
    if depth > MAX_MENU_DEPTH {
        return Err(ApiError::InvalidMenu("a menu goes down 4 levels at most"));
    }
    if params.items.is_empty() || params.items.len() > MAX_MENU_ITEMS {
        return Err(ApiError::InvalidMenu("a level holds 1..=256 items"));
    }
    if params.title.chars().any(char::is_control) {
        return Err(ApiError::InvalidMenu("a title is one line of text"));
    }
    let title = text_field::<DIALOG_TITLE_LEN>(&params.title).ok_or(ApiError::InvalidMenu("title too long"))?;
    let one_line = |text: &str, max: usize| text.len() <= max && !text.chars().any(char::is_control);
    let mut wire = Vec::with_capacity(params.items.len());
    let mut entries = Vec::with_capacity(params.items.len());
    for item in &params.items {
        if item.name.is_empty() || !one_line(&item.name, MAX_MENU_LABEL_LEN) {
            return Err(ApiError::InvalidMenu("an item's name is one line of 1..=63 bytes"));
        }
        if !names.insert(item.name.clone()) {
            return Err(ApiError::InvalidMenu("an item's name is unique in its menu"));
        }
        if names.len() > MAX_MENU_TREE_ITEMS {
            return Err(ApiError::InvalidMenu("a menu holds up to 1024 items"));
        }
        if item.label.is_empty() || !one_line(&item.label, MAX_MENU_LABEL_LEN) {
            return Err(ApiError::InvalidMenu("an item's label is one line of 1..=63 bytes"));
        }
        if !one_line(&item.value, MAX_MENU_VALUE_LEN) {
            return Err(ApiError::InvalidMenu("an item's value is one line of up to 31 bytes"));
        }
        if !one_line(&item.description, MAX_MENU_DESCRIPTION_LEN) {
            return Err(ApiError::InvalidMenu(
                "an item's description is one line of up to 127 bytes",
            ));
        }
        let disabled = if item.disabled { MENU_ITEM_DISABLED } else { 0 };
        let submenu = if item.submenu.is_some() { MENU_ITEM_SUBMENU } else { 0 };
        let mut bytes = Vec::new();
        put_menu_item(
            &mut bytes,
            disabled | submenu,
            &item.label,
            &item.value,
            &item.description,
        );
        wire.push(bytes);
        entries.push(MenuEntry {
            name: item.name.clone(),
            disabled: item.disabled,
            submenu: item
                .submenu
                .as_ref()
                .map(|sub| menu_level(sub, depth + 1, names))
                .transpose()?,
        });
    }
    Ok(MenuLevel { title, wire, entries })
}

fn table_update_sends(id: PlayerId, update: Result<Vec<Send>, TableUpdateError>) -> Result<Vec<Send>, ApiError> {
    match update {
        Ok(sends) => Ok(sends),
        Err(TableUpdateError::NotOpen) => Err(ApiError::NoOpenDialog(id)),
        Err(TableUpdateError::QueueFull) => Err(ApiError::ReliableQueueFull),
    }
}

fn view_error(e: ViewError, id: PlayerId) -> ApiError {
    match e {
        ViewError::PlayerNotFound => ApiError::PlayerNotFound(id),
        ViewError::QueueFull => ApiError::ReliableQueueFull,
        ViewError::NotOpen => ApiError::NoOpenView(id),
        ViewError::StaleRevision(current) => ApiError::StaleViewRevision(current),
        ViewError::TooLarge => ApiError::ViewSnapshotTooLarge,
        ViewError::NoClientFiles => ApiError::NoClientFiles,
        ViewError::NoEntry => ApiError::NoClientFile,
        ViewError::NoHudPage => ApiError::Hud(crate::roster::HudError::NoHudPage),
        ViewError::BadTopic => ApiError::InvalidView("a topic is [a-z0-9_], 1..31 bytes"),
    }
}

impl ServerApi<'_> {
    /// Opens a modal dialog on a player's client, replacing the open one: that one's answer is no longer accepted.
    pub fn show_dialog(&mut self, id: PlayerId, params: DialogParams) -> Result<(DialogId, Send), ApiError> {
        if params.kind > DIALOG_INPUT {
            return Err(ApiError::InvalidDialog("unknown kind"));
        }
        let (body, items) = if params.kind == DIALOG_LIST {
            if params.items.is_empty() || params.items.len() > MAX_DIALOG_ITEMS {
                return Err(ApiError::InvalidDialog("a list holds 1..=64 items"));
            }
            if params.items.iter().any(|item| item.is_empty() || has_control(item)) {
                return Err(ApiError::InvalidDialog("a list item is one line of text"));
            }
            (params.items.join("\n"), params.items.len() as u16) // <= MAX_DIALOG_ITEMS
        } else {
            (params.body, 0)
        };
        if params.button1.is_empty() {
            return Err(ApiError::InvalidDialog("the first button needs a label"));
        }
        if has_control(&params.title) || has_control(&params.button1) || has_control(&params.button2) {
            return Err(ApiError::InvalidDialog("a title or button label is one line of text"));
        }
        let title = text_field::<DIALOG_TITLE_LEN>(&params.title).ok_or(ApiError::InvalidDialog("title too long"))?;
        let button1 =
            text_field::<DIALOG_BUTTON_LEN>(&params.button1).ok_or(ApiError::InvalidDialog("button label too long"))?;
        let button2 =
            text_field::<DIALOG_BUTTON_LEN>(&params.button2).ok_or(ApiError::InvalidDialog("button label too long"))?;
        let body = text_field::<DIALOG_BODY_LEN>(&body).ok_or(ApiError::InvalidDialog("text too long"))?;
        let exists = self.roster.player_exists(id.0);
        match self
            .roster
            .show_dialog(id.0, params.kind, items, title, button1, button2, body)
        {
            Some((dialog, send)) => Ok((DialogId(dialog), send)),
            None if exists => Err(ApiError::ReliableQueueFull),
            None => Err(ApiError::PlayerNotFound(id)),
        }
    }

    /// Opens a form as a modal dialog on a player's client, replacing the open dialog. Its answer is checked against
    /// `params` field by field.
    pub fn show_form(&mut self, id: PlayerId, params: FormParams) -> Result<(DialogId, Send), ApiError> {
        let content = form_content(&params)?;
        let exists = self.roster.player_exists(id.0);
        match self.roster.show_form(id.0, content) {
            Some((dialog, send)) => Ok((DialogId(dialog), send)),
            None if exists => Err(ApiError::ReliableQueueFull),
            None => Err(ApiError::PlayerNotFound(id)),
        }
    }

    /// Opens a table as a modal dialog on a player's client, replacing the open dialog.
    pub fn show_table_dialog(&mut self, id: PlayerId, params: TableParams) -> Result<(DialogId, Vec<Send>), ApiError> {
        let content = table_content(&params, false)?;
        let exists = self.roster.player_exists(id.0);
        match self.roster.show_table_dialog(id.0, content) {
            Some((dialog, sends)) => Ok((DialogId(dialog), sends)),
            None if exists => Err(ApiError::ReliableQueueFull),
            None => Err(ApiError::PlayerNotFound(id)),
        }
    }

    /// New content for an open table dialog; the player's choice and scroll stay. An answer to the old version is no
    /// longer accepted; the same content is no new version and sends nothing.
    pub fn update_table_dialog(
        &mut self,
        id: PlayerId,
        dialog: DialogId,
        params: TableParams,
    ) -> Result<Vec<Send>, ApiError> {
        let content = table_content(&params, false)?;
        table_update_sends(id, self.roster.update_table_dialog(id.0, dialog.0, content))
    }

    /// Shows a passive table: no buttons, answer or input capture, independent of the modal dialog. Replaces the passive
    /// table on the screen.
    pub fn show_passive_table(&mut self, id: PlayerId, params: TableParams) -> Result<(DialogId, Vec<Send>), ApiError> {
        let content = table_content(&params, true)?;
        let exists = self.roster.player_exists(id.0);
        match self.roster.show_passive_table(id.0, content) {
            Some((dialog, sends)) => Ok((DialogId(dialog), sends)),
            None if exists => Err(ApiError::ReliableQueueFull),
            None => Err(ApiError::PlayerNotFound(id)),
        }
    }

    /// New content for a passive table on the screen.
    pub fn update_passive_table(
        &mut self,
        id: PlayerId,
        dialog: DialogId,
        params: TableParams,
    ) -> Result<Vec<Send>, ApiError> {
        let content = table_content(&params, true)?;
        table_update_sends(id, self.roster.update_passive_table(id.0, dialog.0, content))
    }

    /// Takes the player's passive table off the screen, whichever it is.
    pub fn hide_passive_table(&mut self, id: PlayerId) -> Result<Send, ApiError> {
        match self.roster.hide_passive_table(id.0, None) {
            Some(send) => Ok(send),
            None => Err(ApiError::NoOpenDialog(id)),
        }
    }

    /// Takes the passive table `dialog` off the screen if it is still there; `None` otherwise.
    pub fn hide_passive_table_if_open(&mut self, id: PlayerId, dialog: DialogId) -> Option<Send> {
        self.roster.hide_passive_table(id.0, Some(dialog.0))
    }

    /// The player's passive table on the screen, if any.
    pub fn passive_table_of(&self, id: PlayerId) -> Option<DialogId> {
        self.roster.passive_table_of(id.0).map(DialogId)
    }

    /// Puts a menu on a player's screen, replacing the open one. It takes no input from the game: the player keeps moving.
    pub fn show_menu(&mut self, id: PlayerId, params: &MenuParams) -> Result<(MenuId, Vec<Send>), ApiError> {
        let root = menu_level(params, 1, &mut HashSet::new())?;
        let exists = self.roster.player_exists(id.0);
        match self.roster.show_menu(id.0, root) {
            Some((menu, sends)) => Ok((MenuId(menu), sends)),
            None if exists => Err(ApiError::ReliableQueueFull),
            None => Err(ApiError::PlayerNotFound(id)),
        }
    }

    /// Closes the player's open menu, whichever it is.
    pub fn hide_menu(&mut self, id: PlayerId) -> Result<Send, ApiError> {
        match self.roster.hide_menu(id.0, None) {
            Some(send) => Ok(send),
            None => Err(ApiError::NoOpenMenu(id)),
        }
    }

    /// Closes `menu` if it is still the open one of the player; `None` otherwise.
    pub fn hide_menu_if_open(&mut self, id: PlayerId, menu: MenuId) -> Option<Send> {
        self.roster.hide_menu(id.0, Some(menu.0))
    }

    /// Whether `menu` is still the open one of the player.
    pub fn menu_is_open(&self, id: PlayerId, menu: MenuId) -> bool {
        self.roster.menu_is_open(id.0, menu.0)
    }

    /// Puts an offer on a player's screen. One at a time: a player with one open refuses the next, and the mode decides
    /// what that means. See docs/protocol/ui.md §OfferShow.
    pub fn show_offer(&mut self, id: PlayerId, params: &OfferParams) -> Result<(OfferId, Send), ApiError> {
        if !(OFFER_DURATION_MIN_MS..=OFFER_DURATION_MAX_MS).contains(&params.duration_ms) {
            return Err(ApiError::InvalidOffer("a duration is 1000..=300000 ms"));
        }
        let word = |given: &str, stock: &str| hud_text(if given.is_empty() { stock } else { given });
        let too_long = |_| ApiError::InvalidOffer("text too long");
        let content = OfferContent {
            title: hud_text(&params.title).map_err(too_long)?,
            text: hud_text(&params.text).map_err(too_long)?,
            accept: word(&params.accept, "Accept").map_err(too_long)?,
            decline: word(&params.decline, "Decline").map_err(too_long)?,
        };
        if content.text[0] == 0 || content.accept[0] == 0 || content.decline[0] == 0 {
            return Err(ApiError::InvalidOffer("an offer needs its text and both answers"));
        }
        match self.roster.show_offer(id.0, params.duration_ms, content) {
            Ok((offer, send)) => Ok((OfferId(offer), send)),
            Err(OfferShowError::NoPlayer) => Err(ApiError::PlayerNotFound(id)),
            Err(OfferShowError::Busy) => Err(ApiError::OfferBusy(id)),
            Err(OfferShowError::QueueFull) => Err(ApiError::ReliableQueueFull),
        }
    }

    /// Takes down the player's open offer, whichever it is.
    pub fn hide_offer(&mut self, id: PlayerId) -> Result<Send, ApiError> {
        match self.roster.hide_offer(id.0, None) {
            Some(send) => Ok(send),
            None => Err(ApiError::NoOpenOffer(id)),
        }
    }

    /// Takes down `offer` if it is still the open one of the player; `None` otherwise.
    pub fn hide_offer_if_open(&mut self, id: PlayerId, offer: OfferId) -> Option<Send> {
        self.roster.hide_offer(id.0, Some(offer.0))
    }

    /// Whether `offer` is still the open one of the player.
    pub fn offer_is_open(&self, id: PlayerId, offer: OfferId) -> bool {
        self.roster.offer_is_open(id.0, offer.0)
    }

    /// Whether `offer` is open or ended with its resource yet to hear of it.
    pub fn offer_is_pending(&self, id: PlayerId, offer: OfferId) -> bool {
        self.roster.offer_is_pending(id.0, offer.0)
    }

    /// Closes the player's open dialog, whichever it is.
    pub fn hide_dialog(&mut self, id: PlayerId) -> Result<Send, ApiError> {
        match self.roster.hide_dialog(id.0, None) {
            Some(send) => Ok(send),
            None => Err(ApiError::NoOpenDialog(id)),
        }
    }

    /// Closes `dialog` if it is still the open one of the player; `None` otherwise.
    pub fn hide_dialog_if_open(&mut self, id: PlayerId, dialog: DialogId) -> Option<Send> {
        self.roster.hide_dialog(id.0, Some(dialog.0))
    }

    /// Whether `dialog` is still the open one of the player.
    pub fn dialog_is_open(&self, id: PlayerId, dialog: DialogId) -> bool {
        self.roster.dialog_is_open(id.0, dialog.0)
    }

    /// Announces a resource run's client files and models to every client; newcomers get them on connect. A run of the
    /// same name is replaced. Refused when the models of the running resources leave too few model numbers, their client
    /// files too little of the server's limits, or one of them replaces a game model a model of the run replaces (see
    /// `replaced_already`) or retextures or replaces what the run retextures or replaces (see `retexture_conflict`).
    pub fn add_client_resource(&mut self, res: Arc<ClientResource>) -> Result<Vec<Send>, ApiError> {
        self.roster
            .resource_models_fit(&res)
            .map_err(ApiError::InvalidPrimitive)?;
        // A run of the same name goes as a stopped one would: its objects, then its files and models.
        let mut out = self.remove_client_resource(&res.name);
        out.extend(self.roster.add_client_resource(res).expect("checked to fit"));
        Ok(out)
    }

    /// Puts `res`, a running resource's client files with its models compiled again (ADR 0074), in place of the running
    /// ones and announces the renewed manifest; model numbers, objects, vehicles and wearers stay, and clients change the
    /// look of what stands. An entity texture names a material of a model by its name, so it stays on that material.
    pub fn reload_client_resource(&mut self, res: Arc<ClientResource>) -> Result<Vec<Send>, ApiError> {
        self.roster
            .reload_client_resource(res)
            .map_err(ApiError::InvalidPrimitive)
    }

    /// Takes a resource's client files and models back: the objects and vehicles of its models go first and the players
    /// and actors wearing its ped models change to their bases, whichever resource made or dressed them, and the draw
    /// distances of its models end, then its open views close with the files.
    pub fn remove_client_resource(&mut self, name: &str) -> Vec<Send> {
        let mut out = Vec::new();
        self.roster.rebase_armed_spawns(name);
        let (players, actors) = self.roster.wearers_of_resource_peds(name);
        for (id, base) in players {
            let variant = self.roster.player_summary(id).map_or(1, |p| p.variant.max(1));
            out.extend(self.roster.set_skin_critical(id, u32::from(base), variant));
        }
        for (id, base) in actors {
            out.extend(
                self.roster
                    .edit_actor(id, |spec| spec.model = u32::from(base))
                    .unwrap_or_default(),
            );
        }
        // Its clothing items come off, whichever resource put them on (ADR 0086).
        let (players, actors) = self.roster.wearers_of_resource_items(name);
        for (id, outfit) in players {
            out.extend(self.roster.set_clothes_critical(id, outfit));
        }
        for (id, outfit) in actors {
            out.extend(
                self.roster
                    .edit_actor(id, |spec| spec.clothes = outfit)
                    .unwrap_or_default(),
            );
        }
        out.extend(self.roster.resend_outfits_with_items_critical(name));
        for id in self.roster.objects_of_resource_models(name) {
            out.extend(self.roster.remove_object(id).unwrap_or_default());
        }
        for id in self.roster.vehicles_of_resource_models(name) {
            out.extend(self.roster.remove_vehicle(id).unwrap_or_default());
        }
        // A draw distance of one of its models ends with the model, whichever resource set it (ADR 0085).
        let numbers = self.roster.resource_model_numbers(name);
        out.extend(self.roster.reset_model_draw_distances(&numbers));
        // So do its hours (ADR 0104).
        out.extend(self.roster.drop_model_hours(&numbers));
        out.extend(self.roster.remove_client_resource(name));
        out
    }

    /// A game model that a model of `res` replaces and a model of another running resource replaces too (ADR 0081): the
    /// number, the name of the model of `res`, and the resource and model that replace it already.
    pub fn replaced_already(&self, res: &ClientResource) -> Option<(u16, String, String, String)> {
        self.roster.replaced_already(res)
    }

    /// Why `res` cannot run beside the running resources' textures and replacements (ADR 0082), naming both; None when
    /// it can.
    pub fn retexture_conflict(&self, res: &ClientResource) -> Option<String> {
        self.roster.retexture_conflict(res)
    }

    /// The model number that model `model` of the running resource `resource` holds (ADR 0074).
    pub fn resource_model(&self, resource: &str, model: &str) -> Option<u16> {
        self.roster.resource_model(resource, model)
    }

    /// The (resource, model) names of the running resource model that holds `number`.
    pub fn resource_model_name(&self, number: u16) -> Option<(String, String)> {
        self.roster.resource_model_name(number)
    }

    /// Opens a resource view on a player's client, replacing the open one, whose resource then gets `ViewClosed`
    /// (`replaced`).
    pub fn open_view(&mut self, id: PlayerId, params: ViewParams) -> Result<(ViewId, Vec<Send>), ApiError> {
        params
            .check()
            .map_err(|_| ApiError::InvalidView("parameters out of their rules"))?;
        match self.roster.open_view(id.0, &params) {
            Ok((view, sends)) => Ok((ViewId(view), sends)),
            Err(e) => Err(view_error(e, id)),
        }
    }

    /// Closes `view` if it is still the player's open one; `None` otherwise.
    pub fn close_view(&mut self, id: PlayerId, view: ViewId) -> Option<Send> {
        self.roster.close_view(id.0, Some(view.0))
    }

    /// Whether `view` is still the open one of the player.
    pub fn view_is_open(&self, id: PlayerId, view: ViewId) -> bool {
        self.roster.view_is_open(id.0, view.0)
    }

    /// Sends a JSON snapshot of `topic` to an open view. `revision`, if given, becomes the view's: not below the current
    /// one, and the next actions must carry it.
    pub fn send_view(
        &mut self,
        id: PlayerId,
        view: ViewId,
        topic: &str,
        json: &str,
        revision: Option<u32>,
    ) -> Result<Vec<Send>, ApiError> {
        self.roster
            .send_view_data(id.0, view.0, topic, json, revision)
            .map_err(|e| view_error(e, id))
    }
}
