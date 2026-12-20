//! The server's text policy: what a chat line, a command, a nickname, a reject or kick reason and a password may
//! contain, applied wherever such text enters, whether from a client, a resource, a map or the config.

use crate::protocol::{CONNECT_REJECT_TEXT_LEN, MAX_NAME_CHARS, MAX_PASSWORD_BYTES, MIN_NAME_CHARS, NAME_LEN};

// Lossy view of a null-padded nickname field for logging.
pub(crate) fn name_str(name: &[u8; NAME_LEN]) -> String {
    let end = name.iter().position(|&b| b == 0).unwrap_or(NAME_LEN);
    String::from_utf8_lossy(&name[..end]).into_owned()
}

// Unicode format characters (category Cf): bidi overrides, zero-width joiners and the like, which make a line or a name
// render as something else than it is.
pub(crate) fn is_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

// The single chat and command policy, applied on accept before Lua or broadcast: lossy UTF-8 up to the NUL, control
// codes (C0/C1, DEL) and format characters stripped so embedded newlines or bidi overrides can't spoof lines, trimmed;
// None when nothing is left.
pub(crate) fn sanitize_chat(text: &[u8]) -> Option<String> {
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    let cleaned = strip_controls(&String::from_utf8_lossy(&text[..end]));
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// `text` without control codes (C0/C1 with NUL, DEL) and format characters: what a line of the chat may show.
pub(crate) fn strip_controls(text: &str) -> String {
    text.chars()
        .filter(|&c| !c.is_control() && !is_format_char(c))
        .collect()
}

// The nickname a ClientHello may carry and a rename may give: UTF-8 up to the NUL with only zeros after it, 3..=32
// characters (the field bounds the bytes), none of them control or format; words apart by one plain space, none at the
// ends, so two names that look alike are not two names.
pub(crate) fn valid_name(name: &[u8; NAME_LEN]) -> Option<String> {
    let end = name.iter().position(|&b| b == 0).unwrap_or(NAME_LEN);
    if name[end..].iter().any(|&b| b != 0) {
        return None;
    }
    let s = std::str::from_utf8(&name[..end]).ok()?;
    let printable = s
        .chars()
        .all(|c| !c.is_control() && !is_format_char(c) && (c == ' ' || !c.is_whitespace()));
    let spaced = s.trim() == s && !s.contains("  ");
    let chars = s.chars().count();
    (printable && spaced && (MIN_NAME_CHARS..=MAX_NAME_CHARS).contains(&chars)).then(|| s.to_string())
}

/// A server password the config, the console and Lua may set: 1..=64 bytes of UTF-8 without control characters.
pub fn password_ok(password: &str) -> bool {
    !password.is_empty() && password.len() <= MAX_PASSWORD_BYTES && !password.chars().any(char::is_control)
}

/// What makes two names the same name: case aside, and `_` standing for a space.
pub(crate) fn name_key(name: &str) -> String {
    name.to_lowercase().replace('_', " ")
}

// The gamemode's or a ban's reason a `ConnectReject` may carry: printable like a name, whole UTF-8, within the field.
pub(crate) fn reject_text(text: &str) -> Option<[u8; CONNECT_REJECT_TEXT_LEN]> {
    let printable = text.chars().all(|c| !c.is_control() && !is_format_char(c));
    if !printable || text.len() > CONNECT_REJECT_TEXT_LEN {
        return None;
    }
    let mut field = [0; CONNECT_REJECT_TEXT_LEN];
    field[..text.len()].copy_from_slice(text.as_bytes());
    Some(field)
}
