//! Resource-owned views: a page of a resource's client files on one player's client, the actions it may send and how the
//! server reads them. The page only shows snapshots and proposes actions; the resource decides. See
//! docs/protocol/resources.md §ViewOpen, §ViewAction.

use std::sync::Arc;

use crate::protocol::{
    MAX_VIEW_FIELDS, MAX_VIEW_TEXT_LEN, VIEW_INPUT_FULL, VIEW_INPUT_NONE, VIEW_INPUT_REGIONS, ViewFieldValue,
    client_path_str_ok, read_view_fields, view_name_str_ok,
};
use crate::text::is_format_char;

/// Actions one view may declare.
pub const MAX_VIEW_ACTIONS: usize = 64;
/// Bound of a number field each way; within it every integer is exact in an f64.
pub const MAX_VIEW_NUMBER: f64 = 9_007_199_254_740_991.0;
/// JSON bytes of one snapshot.
pub const MAX_VIEW_SNAPSHOT_LEN: usize = crate::protocol::VIEW_DATA_LEN * crate::protocol::MAX_VIEW_DATA_PARTS;

/// What input the view takes. See docs/protocol/resources.md §ViewOpen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewInput {
    None,
    Full,
    Regions,
}

impl ViewInput {
    pub fn wire(self) -> u8 {
        match self {
            ViewInput::None => VIEW_INPUT_NONE,
            ViewInput::Full => VIEW_INPUT_FULL,
            ViewInput::Regions => VIEW_INPUT_REGIONS,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ViewFieldKind {
    Boolean,
    /// Finite, within `min..=max`; an integer one has no fraction.
    Number {
        min: f64,
        max: f64,
        integer: bool,
    },
    /// UTF-8 without control characters, at most `max_len` bytes.
    String {
        max_len: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViewField {
    pub name: String,
    pub kind: ViewFieldKind,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViewAction {
    pub name: String,
    pub fields: Vec<ViewField>,
}

/// The page a view shows.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewPage {
    /// A page of the resource's client files, opened for the view.
    Entry(String),
    /// The resource's HUD page, which every player's client has loaded already, given the input (ADR 0123), drawn on
    /// `HudLayer` while it has it.
    Hud(HudLayer),
}

/// Where a HUD page with the input is drawn (ADR 0123).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudLayer {
    /// In its place among the HUD pages, under the client's HUD widgets and chat.
    Hud,
    /// Where a view is drawn, over the client's HUD widgets and chat.
    View,
}

/// What a resource opens: a page, the input it takes and its action allowlist.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewParams {
    pub resource: String,
    pub page: ViewPage,
    pub input: ViewInput,
    pub actions: Vec<ViewAction>,
}

impl ViewParams {
    /// Checks everything that does not depend on the server's state; `Err` names the first problem.
    pub fn check(&self) -> Result<(), String> {
        if let ViewPage::Entry(entry) = &self.page
            && (!client_path_str_ok(entry) || !entry.ends_with(".html"))
        {
            return Err(format!("view entry '{entry}' must be an .html client file path"));
        }
        if self.actions.len() > MAX_VIEW_ACTIONS {
            return Err(format!("a view declares at most {MAX_VIEW_ACTIONS} actions"));
        }
        for (i, action) in self.actions.iter().enumerate() {
            if !view_name_str_ok(&action.name) {
                return Err(format!("action name '{}' must be [a-z0-9_], 1..31 bytes", action.name));
            }
            if self.actions[..i].iter().any(|a| a.name == action.name) {
                return Err(format!("action '{}' is declared more than once", action.name));
            }
            if action.fields.len() > MAX_VIEW_FIELDS {
                return Err(format!(
                    "action '{}' has more than {MAX_VIEW_FIELDS} fields",
                    action.name
                ));
            }
            for (j, field) in action.fields.iter().enumerate() {
                if !view_name_str_ok(&field.name) {
                    return Err(format!("field name '{}' must be [a-z0-9_], 1..31 bytes", field.name));
                }
                if action.fields[..j].iter().any(|f| f.name == field.name) {
                    return Err(format!("field '{}' of '{}' is declared twice", field.name, action.name));
                }
                match field.kind {
                    ViewFieldKind::Boolean => {}
                    ViewFieldKind::Number { min, max, integer } => {
                        let bounded = |v: f64| v.is_finite() && v.abs() <= MAX_VIEW_NUMBER;
                        if !bounded(min) || !bounded(max) || min > max {
                            return Err(format!(
                                "field '{}' needs finite bounds within {MAX_VIEW_NUMBER} each way, min <= max",
                                field.name
                            ));
                        }
                        if integer && (min.ceil() > max.floor()) {
                            return Err(format!("integer field '{}' has no integer in its bounds", field.name));
                        }
                    }
                    ViewFieldKind::String { max_len } => {
                        if max_len > MAX_VIEW_TEXT_LEN {
                            return Err(format!(
                                "string field '{}' takes at most {MAX_VIEW_TEXT_LEN} bytes",
                                field.name
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// One value of an accepted action.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewValue {
    Boolean(bool),
    Number(f64),
    String(String),
}

/// Why an action's fields were refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewFieldsError {
    /// Bytes that do not form `count` fields or break the wire rules of a field, or non-zero padding.
    Malformed,
    /// A name the action does not declare, or one sent twice.
    UnknownField,
    /// A tag that is not the field's type.
    Type,
    /// NaN, out of range, a fraction in an integer, a string too long, not UTF-8 or with a control character.
    Value,
    /// A field that is not optional is missing.
    Missing,
}

/// Reads `count` fields of `bytes` by `action`'s schema; the result is in the order they came.
pub fn read_fields(action: &ViewAction, count: u8, bytes: &[u8]) -> Result<Vec<(String, ViewValue)>, ViewFieldsError> {
    let fields = read_view_fields(bytes, count).ok_or(ViewFieldsError::Malformed)?;
    let mut out: Vec<(String, ViewValue)> = Vec::with_capacity(fields.len());
    for (name, value) in fields {
        let field = action
            .fields
            .iter()
            .find(|f| f.name == name)
            .ok_or(ViewFieldsError::UnknownField)?;
        if out.iter().any(|(n, _)| n == name) {
            return Err(ViewFieldsError::UnknownField);
        }
        let value = match (&field.kind, value) {
            (ViewFieldKind::Boolean, ViewFieldValue::Boolean(b)) => ViewValue::Boolean(b),
            (&ViewFieldKind::Number { min, max, integer }, ViewFieldValue::Number(v)) => {
                if v < min || v > max || (integer && v.fract() != 0.0) {
                    return Err(ViewFieldsError::Value);
                }
                // -0 reads as 0: a page cannot make the two differ for the resource.
                ViewValue::Number(if v == 0.0 { 0.0 } else { v })
            }
            (&ViewFieldKind::String { max_len }, ViewFieldValue::String(text)) => {
                if text.len() > max_len || text.chars().any(|c| c.is_control() || is_format_char(c)) {
                    return Err(ViewFieldsError::Value);
                }
                ViewValue::String(text.to_string())
            }
            _ => return Err(ViewFieldsError::Type),
        };
        out.push((name.to_string(), value));
    }
    if action
        .fields
        .iter()
        .any(|f| !f.optional && !out.iter().any(|(n, _)| *n == f.name))
    {
        return Err(ViewFieldsError::Missing);
    }
    Ok(out)
}

/// Appends one field as `read_fields` reads it (tests write actions with it).
#[cfg(test)]
pub fn put_field(out: &mut Vec<u8>, name: &str, value: &ViewValue) {
    let value = match value {
        ViewValue::Boolean(b) => ViewFieldValue::Boolean(*b),
        ViewValue::Number(v) => ViewFieldValue::Number(*v),
        ViewValue::String(s) => ViewFieldValue::String(s),
    };
    crate::protocol::put_view_field(out, name, value);
}

/// Why a view closed without its resource closing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewCloseReason {
    /// Another view was opened for the player.
    Replaced,
    /// The client could not fetch a file.
    Download,
    /// A file did not match its announced size or hash.
    Integrity,
    /// The client has no browser in its build.
    Unavailable,
    /// The page failed to load or its renderer died.
    Page,
}

impl ViewCloseReason {
    pub fn as_str(self) -> &'static str {
        match self {
            ViewCloseReason::Replaced => "replaced",
            ViewCloseReason::Download => "download",
            ViewCloseReason::Integrity => "integrity",
            ViewCloseReason::Unavailable => "unavailable",
            ViewCloseReason::Page => "page",
        }
    }
}

/// An open view as the server keeps it for its connection.
#[derive(Debug, Clone)]
pub(crate) struct OpenView {
    pub(crate) id: u32,
    pub(crate) resource: String,
    pub(crate) actions: Arc<Vec<ViewAction>>,
    /// The revision of the last snapshot sent; an action must carry it.
    pub(crate) revision: u32,
    /// Whether the client reported the page loaded; actions are accepted only then.
    pub(crate) ready: bool,
}
