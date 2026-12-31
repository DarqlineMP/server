//! `dlmp` bindings: voice channels and hearing distance.

use crate::sdk::ChannelSound;

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.create_voice_channel({ name, nearby?, anyone_speaks?, sound? }) -> channel | nil, err. Both flags off and the
    // sound normal by default.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_voice_channel",
        lua.create_function(move |lua, t: Table| {
            let name: String = t.get("name")?;
            let nearby = crate::resource::args::opt_flag(&t, "nearby")?;
            let anyone_speaks = crate::resource::args::opt_flag(&t, "anyone_speaks")?;
            let sound = match t.get::<Option<String>>("sound")?.as_deref() {
                None | Some("normal") => ChannelSound::Normal,
                Some("radio") => ChannelSound::Radio,
                Some("phone") => ChannelSound::Phone,
                Some(other) => {
                    return Err(mlua::Error::RuntimeError(format!(
                        "voice channel sound '{other}' is not one of normal, radio, phone"
                    )));
                }
            };
            let result = dispatch::read(&ctx, |api| {
                api.add_voice_channel(&name, nearby.unwrap_or(false), anyone_speaks.unwrap_or(false), sound)
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |cid| LuaVoiceChannel {
                id: cid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_voice_channel",
        lua.create_function(move |lua, c: AnyUserData| {
            destroy_owned(lua, &ctx, &reg, handles::voice_channel_arg(&c)?)
        })?,
    )?;

    // dlmp.set_voice_distance(player, distance?) -> true | nil, err. Nil puts the server's default back; this
    // resource's stop does too, for the players whose distance it set last.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_voice_distance",
        lua.create_function(move |lua, (p, distance): (AnyUserData, Option<f32>)| {
            let player = handles::player_arg(&p)?;
            let owner = crate::voice::DistanceOwner(id.0);
            let result = actions::act(lua, &ctx, |api| api.set_voice_distance(player, distance, owner))?;
            if distance.is_some() && matches!(result.0, Value::Boolean(true)) {
                let mut reg = reg.borrow_mut();
                if !reg.voice_distance_writers.contains(&id) {
                    reg.voice_distance_writers.push(id);
                }
            }
            Ok(result)
        })?,
    )?;
    Ok(())
}
