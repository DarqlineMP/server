//! Arguments of cameras: spectate actions and the cameras of screens.

use mlua::Table;

use super::{opt, parse_scope, req};
use crate::protocol::DEFAULT_SCREEN_CAMERA_FOV;
use crate::sdk::ScreenCamera;

/// The `{ prev = name, next = name }` options of a spectate.
pub(crate) fn spectate_actions(opts: Option<Table>) -> mlua::Result<(Option<String>, Option<String>)> {
    match opts {
        Some(t) => Ok((t.get("prev")?, t.get("next")?)),
        None => Ok((None, None)),
    }
}

/// `{x, y, z, look_x, look_y, look_z, fov = DEFAULT_SCREEN_CAMERA_FOV, virtual_world = 0, interior = 0}` -> ScreenCamera.
pub(crate) fn parse_screen_camera(t: &Table) -> mlua::Result<ScreenCamera> {
    Ok(ScreenCamera {
        pos: [req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?],
        look_at: [
            req::<f32>(t, "look_x")?,
            req::<f32>(t, "look_y")?,
            req::<f32>(t, "look_z")?,
        ],
        fov: opt::<f32>(t, "fov", DEFAULT_SCREEN_CAMERA_FOV)?,
        scope: parse_scope(t)?,
    })
}
