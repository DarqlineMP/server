//! `dlmp` bindings: the skin walking style helper.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    _id: ResourceId,
    _registries: &SharedRegistries,
    _dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.default_walking_style_for_skin(skin) -> style id (pure data helper,
    // the classic skin gait for set_walking_style)
    dlmp.set(
        "default_walking_style_for_skin",
        lua.create_function(|_, skin: u32| Ok(crate::sdk::default_walking_style_for_skin(skin)))?,
    )?;
    Ok(())
}
