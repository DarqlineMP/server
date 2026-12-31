//! `dlmp` bindings: input actions and action prompts.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.register_action(name, description, default_key?) -> true | nil, err / dlmp.unregister_action(name) -> true | nil, err.
    // The declaring resource owns the action until it takes it back or stops. The stock key of a platform action goes only
    // to the resource that holds that action's key.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "register_action",
        lua.create_function(move |lua, (name, description, key): (String, String, Option<String>)| {
            let default_key = match key.as_deref() {
                None => None,
                Some(key) => match crate::input_actions::chord_by_name(key) {
                    Some(k) => Some(k),
                    None => return actions::fail(lua, "unknown key name"),
                },
            };
            if let Some(freed) = default_key.and_then(PlatformAction::with_stock_key)
                && reg.borrow().platform_key_held_by_other(id, freed)
            {
                return actions::fail(lua, &crate::sdk::ApiError::ActionKeyTaken.to_string());
            }
            let result = actions::act(lua, &ctx, |api| api.register_action(&name, &description, default_key))?;
            if matches!(result.0, Value::Boolean(true)) {
                reg.borrow_mut().owned_actions.push((id, name));
            }
            Ok(result)
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "unregister_action",
        lua.create_function(move |lua, name: String| {
            if !reg.borrow().owned_actions.iter().any(|(r, n)| *r == id && *n == name) {
                return actions::fail(lua, "the resource did not declare that action");
            }
            let result = actions::act(lua, &ctx, |api| api.unregister_action(&name))?;
            reg.borrow_mut()
                .owned_actions
                .retain(|(r, n)| !(*r == id && *n == name));
            Ok(result)
        })?,
    )?;

    // dlmp.set_platform_action_key(action, key | false) -> true | nil, err / dlmp.reset_platform_action_key(action) ->
    // true | nil, err. The setter holds the action's key until it resets it or stops; another resource is refused meanwhile.
    // The stock key does not come back while an action of the holder has it.
    let platform_action = |name: &str| {
        PlatformAction::by_name(name).ok_or_else(|| mlua::Error::runtime(format!("unknown platform action: {name}")))
    };
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_platform_action_key",
        lua.create_function(move |lua, (name, key): (String, Value)| {
            let action = platform_action(&name)?;
            if reg.borrow().platform_key_held_by_other(id, action) {
                return actions::fail(lua, "that action's key is held by another resource");
            }
            let key = match key {
                Value::Boolean(false) => None,
                Value::String(key) => match crate::input_actions::key_by_name(&key.to_str()?) {
                    Some(k) => Some(k),
                    None => return actions::fail(lua, "unknown key name"),
                },
                other => {
                    return Err(mlua::Error::runtime(format!(
                        "key must be a key name or false, got {}",
                        other.type_name()
                    )));
                }
            };
            let result = actions::act(lua, &ctx, |api| api.set_platform_action_key(action, key))?;
            if matches!(result.0, Value::Boolean(true)) {
                let mut reg = reg.borrow_mut();
                if !reg.owned_platform_keys.iter().any(|(r, a)| *r == id && *a == action) {
                    reg.owned_platform_keys.push((id, action));
                }
            }
            Ok(result)
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "reset_platform_action_key",
        lua.create_function(move |lua, name: String| {
            let action = platform_action(&name)?;
            if reg.borrow().platform_key_held_by_other(id, action) {
                return actions::fail(lua, "that action's key is held by another resource");
            }
            let result = actions::act(lua, &ctx, |api| api.reset_platform_action_key(action))?;
            if matches!(result.0, Value::Boolean(true)) {
                reg.borrow_mut()
                    .owned_platform_keys
                    .retain(|(r, a)| !(*r == id && *a == action));
            }
            Ok(result)
        })?,
    )?;

    // dlmp.show_action_prompt(player, action, text) / dlmp.hide_action_prompt(player[, action]) -> true | nil, err
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "show_action_prompt",
        lua.create_function(move |lua, (p, action, text): (AnyUserData, String, String)| {
            let player = handles::player_arg(&p)?;
            hud_write(lua, &ctx, &reg, id, |api, owner| {
                api.show_action_prompt(player, owner, &action, &text)
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "hide_action_prompt",
        lua.create_function(move |lua, (p, action): (AnyUserData, Option<String>)| {
            let player = handles::player_arg(&p)?;
            actions::act(lua, &ctx, |api| api.hide_action_prompt(player, action.as_deref()))
        })?,
    )?;
    Ok(())
}
