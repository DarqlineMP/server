//! `dlmp` bindings: the skin walking style helper.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    _id: ResourceId,
    _registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.default_walking_style_for_skin(skin) -> style id (the classic skin gait for set_walking_style; a resource
    // ped model takes its base's)
    let ctx = dispatch.clone();
    dlmp.set(
        "default_walking_style_for_skin",
        lua.create_function(move |_, skin: u32| {
            Ok(crate::sdk::default_walking_style_for_skin(rules_skin(&ctx, skin)?))
        })?,
    )?;
    Ok(())
}

/// The game skin whose rules `skin` takes: a resource ped model takes its base's. A resource model number exists only
/// while its resource runs, so it is looked up inside a dispatch; any other number, and any number while the scripts
/// load, is taken as it is.
fn rules_skin(ctx: &SharedDispatch, skin: u32) -> mlua::Result<u32> {
    if !u16::try_from(skin).is_ok_and(crate::protocol::resource_model_number_ok) || !dispatch::in_dispatch(ctx) {
        return Ok(skin);
    }
    dispatch::read(ctx, |api| api.ped_rules_skin(skin))
}
