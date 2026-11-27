//! The modal UI state of a connection: the dialog it may answer, the tables, menu and offer on its screen and the
//! fields of an open form. See docs/protocol/ui.md §Dialog.

use std::time::Instant;

use crate::protocol::{
    DIALOG_BODY_LEN, DIALOG_BUTTON_LEN, DIALOG_FORM, DIALOG_INPUT, DIALOG_LIST, DIALOG_NO_ITEM, DIALOG_TABLE,
    DIALOG_TITLE_LEN, FormAnswerValue, MAX_TABLE_COLUMNS, TABLE_COLUMN_TITLE_LEN, TABLE_ROWS_BODY_LEN,
    form_number_on_grid, read_form_answer,
};

/// The open modal dialog of one connection: what its answer may contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OpenDialog {
    pub id: u32,
    pub kind: u8,
    pub items: u16,
    pub has_button2: bool,
    pub rev: u32, // of a table; 0 for the other kinds
}

/// The content of a table, in wire form. A row is its encoded cells, so a changed row shows as different bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TableContent {
    pub title: [u8; DIALOG_TITLE_LEN],
    pub button1: [u8; DIALOG_BUTTON_LEN],
    pub button2: [u8; DIALOG_BUTTON_LEN],
    pub columns: u8,
    pub align: [u8; MAX_TABLE_COLUMNS],
    pub column_titles: [[u8; TABLE_COLUMN_TITLE_LEN]; MAX_TABLE_COLUMNS],
    pub rows: Vec<Vec<u8>>,
}

/// A table on a connection's screen: what the next update is compared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShownTable {
    pub id: u32,
    pub rev: u32,
    pub content: TableContent,
}

/// One `DialogTableRows` to send.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TableRowChunk {
    pub first_row: u16,
    pub row_count: u8,
    pub body: [u8; TABLE_ROWS_BODY_LEN],
}

/// The rows of `new` that differ from `old`, packed in order. A chunk holds consecutive rows only.
pub(crate) fn table_row_chunks(old: &[Vec<u8>], new: &[Vec<u8>]) -> Vec<TableRowChunk> {
    let mut chunks: Vec<TableRowChunk> = Vec::new();
    let mut used = 0;
    let mut next_row = None;
    for (index, row) in new.iter().enumerate() {
        if old.get(index) == Some(row) {
            continue;
        }
        let fits = chunks.last().is_some_and(|c| {
            next_row == Some(index) && used + row.len() <= TABLE_ROWS_BODY_LEN && c.row_count < u8::MAX
        });
        if !fits {
            chunks.push(TableRowChunk {
                first_row: index as u16, // < MAX_TABLE_ROWS
                row_count: 0,
                body: [0; TABLE_ROWS_BODY_LEN],
            });
            used = 0;
        }
        if let Some(chunk) = chunks.last_mut() {
            chunk.body[used..used + row.len()].copy_from_slice(row);
            chunk.row_count += 1;
        }
        used += row.len();
        next_row = Some(index + 1);
    }
    chunks
}

/// One level of a menu: its title, its items in wire form, and what the server alone knows of each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuLevel {
    pub title: [u8; DIALOG_TITLE_LEN],
    pub wire: Vec<Vec<u8>>,
    pub entries: Vec<MenuEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MenuEntry {
    pub name: String,
    pub disabled: bool,
    pub submenu: Option<MenuLevel>,
}

/// The open menu of one connection. The whole tree stays here: the client only ever has the level on its screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpenMenu {
    /// The handle of this show; a step between levels keeps it.
    pub id: u32,
    /// What an input must name: every level put on the screen gets a new one, so input to a level gone matches nothing.
    pub level_id: u32,
    /// The event that brought this level: a step waits for its ack, so a client that stops acking gets one level, not a
    /// queue of them to resend.
    pub level_event: u32,
    pub root: MenuLevel,
    /// The item taken at each level on the way down.
    pub path: Vec<u16>,
    pub hovered: Option<u16>,
}

impl OpenMenu {
    pub(crate) fn level(&self) -> &MenuLevel {
        let mut level = &self.root;
        for &item in &self.path {
            match level.entries[usize::from(item)].submenu.as_ref() {
                Some(sub) => level = sub,
                None => break, // the path only goes through submenus
            }
        }
        level
    }
}

/// The open offer of one connection: the server's clock decides when it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OpenOffer {
    pub id: u32,
    pub until: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferAnswer {
    Accept,
    Decline,
    Timeout,
}

/// Why an offer was not put on a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OfferShowError {
    NoPlayer,
    Busy,
    QueueFull,
}

/// Why an `OfferResponse` was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OfferResponseError {
    NotOpen,
    Expired,
    Value,
}

/// What an accepted `MenuInput` means to the resource that showed the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MenuOutcome {
    Hover(String),
    Select(String),
    /// A step between levels: the resource hears of it through the hover that follows.
    Moved,
    Closed,
}

/// Why a `MenuInput` was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuInputError {
    NotOpen,
    Action,
    Item,
    Disabled,
    SameItem,
    /// The level on the screen is not acknowledged yet.
    Unacked,
    QueueFull,
}

/// What one field of an open form accepts. `tag` of a number is the type of its field: number or slider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum FormRule {
    Text { max_len: usize },
    Number { tag: u8, min: f64, max: f64, step: f64 },
    Checkbox,
    Select { options: u8 },
}

/// A form ready to show: its wire form and the rule and name of every field, in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FormContent {
    pub title: [u8; DIALOG_TITLE_LEN],
    pub button1: [u8; DIALOG_BUTTON_LEN],
    pub button2: [u8; DIALOG_BUTTON_LEN],
    pub body: [u8; DIALOG_BODY_LEN],
    pub fields: Vec<(String, FormRule)>,
}

/// The accepted values of a form, by field name, in field order.
pub type FormAnswer = Vec<(String, FormValue)>;

/// One accepted value of a form, typed by its field.
#[derive(Debug, Clone, PartialEq)]
pub enum FormValue {
    Text(String),
    Number(f64),
    Integer(i64),
    Checked(bool),
    /// 0-based index of the option.
    Choice(u16),
}

/// The value of a number field as a script gets it: an integer when the whole grid is whole numbers. Never -0: a client
/// may send it, and `1 / x` in a script would see the sign.
pub(crate) fn form_number_value(value: f64, min: f64, step: f64) -> FormValue {
    if step >= 1.0 && step.fract() == 0.0 && min.fract() == 0.0 {
        FormValue::Integer(value as i64) // whole and within the bounds of a form
    } else if value == 0.0 {
        FormValue::Number(0.0)
    } else {
        FormValue::Number(value)
    }
}

/// Why a `DialogResponse` or a `DialogFormResponse` was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DialogResponseError {
    NotOpen,
    Kind,
    StaleTable,
    Button,
    Item,
    Text,
    Value,
}

/// Checks the `count` values of a form's answer against its fields: exactly one per field, in order, each within its
/// rule. Text is checked here and sanitized by the caller.
pub(crate) fn parse_form_values(
    fields: &[(String, FormRule)],
    count: u8,
    values: &[u8],
) -> Result<FormAnswer, DialogResponseError> {
    use DialogResponseError::Value;
    if usize::from(count) != fields.len() {
        return Err(Value);
    }
    let answer = read_form_answer(values, count).ok_or(Value)?;
    let mut out = Vec::with_capacity(fields.len());
    for ((name, rule), value) in fields.iter().zip(answer) {
        let value = match (*rule, value) {
            (FormRule::Text { max_len }, FormAnswerValue::Text(text)) if text.len() <= max_len => {
                FormValue::Text(text.to_string())
            }
            // NaN fails the range; an infinity is out of it.
            (
                FormRule::Number {
                    tag: want,
                    min,
                    max,
                    step,
                },
                FormAnswerValue::Number { tag, value },
            ) if tag == want && value >= min && value <= max => {
                form_number_value(form_number_on_grid(value, min, max, step).ok_or(Value)?, min, step)
            }
            (FormRule::Checkbox, FormAnswerValue::Checkbox(on)) => FormValue::Checked(on),
            (FormRule::Select { options }, FormAnswerValue::Select(choice)) if choice < options => {
                FormValue::Choice(u16::from(choice))
            }
            _ => return Err(Value),
        };
        out.push((name.clone(), value));
    }
    Ok(out)
}

impl OpenDialog {
    /// Checks an answer against the dialog; `text_len` is the raw length of its text field up to the NUL. A full field
    /// has no NUL and is refused: the client always leaves one. A form takes only its own packet.
    pub(crate) fn check(&self, rev: u32, button: u8, item: u16, text_len: usize) -> Result<(), DialogResponseError> {
        if self.kind == DIALOG_FORM {
            return Err(DialogResponseError::Kind);
        }
        if rev != self.rev {
            return Err(DialogResponseError::StaleTable);
        }
        if button > u8::from(self.has_button2) {
            return Err(DialogResponseError::Button);
        }
        let item_ok = match self.kind {
            DIALOG_LIST => item < self.items,
            DIALOG_TABLE if self.items > 0 => item < self.items,
            _ => item == DIALOG_NO_ITEM,
        };
        if !item_ok {
            return Err(DialogResponseError::Item);
        }
        if self.kind != DIALOG_INPUT && text_len != 0 {
            return Err(DialogResponseError::Text);
        }
        Ok(())
    }
}
