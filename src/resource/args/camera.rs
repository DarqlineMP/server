//! Arguments of the camera: spectate actions.

use mlua::Table;

/// The `{ prev = name, next = name }` options of a spectate.
pub(crate) fn spectate_actions(opts: Option<Table>) -> mlua::Result<(Option<String>, Option<String>)> {
    match opts {
        Some(t) => Ok((t.get("prev")?, t.get("next")?)),
        None => Ok((None, None)),
    }
}
