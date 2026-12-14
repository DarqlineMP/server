//! The voice channel handle.

use mlua::{AnyUserData, MetaMethod, UserData, UserDataMethods, Value};

use crate::resource::actions;
use crate::resource::dispatch::{self, SharedDispatch};
use crate::sdk::{ChannelSound, VoiceChannelId};

use super::players::{LuaPlayer, player_arg};

/// `channel:id()`, its name, policy and members, `channel:add_player(player)`, `channel:remove_player(player)`; reads
/// and actions are `nil, err` once gone.
pub(crate) struct LuaVoiceChannel {
    pub id: VoiceChannelId,
    pub ctx: SharedDispatch,
}

impl LuaVoiceChannel {
    pub(super) fn read<T: mlua::IntoLua>(
        &self,
        lua: &mlua::Lua,
        field: impl FnOnce(crate::sdk::VoiceChannelView) -> T,
    ) -> mlua::Result<actions::LuaPair> {
        match dispatch::read(&self.ctx, |api| api.voice_channel(self.id))? {
            Some(channel) => Ok((field(channel).into_lua(lua)?, Value::Nil)),
            None => actions::fail(lua, &format!("voice channel {} not found", self.id.0)),
        }
    }
}

impl UserData for LuaVoiceChannel {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaVoiceChannel>()
                .map(|o| o.id == this.id)
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("voice_channel:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("name", |lua, this, ()| this.read(lua, |c| c.name));
        methods.add_method("nearby", |lua, this, ()| this.read(lua, |c| c.nearby));
        methods.add_method("anyone_speaks", |lua, this, ()| this.read(lua, |c| c.anyone_speaks));
        methods.add_method("sound", |lua, this, ()| {
            this.read(lua, |c| match c.sound {
                ChannelSound::Normal => "normal",
                ChannelSound::Radio => "radio",
                ChannelSound::Phone => "phone",
            })
        });
        methods.add_method("add_player", |lua, this, player: AnyUserData| {
            let player = player_arg(&player)?;
            actions::act(lua, &this.ctx, |api| api.add_voice_channel_player(this.id, player))
        });
        methods.add_method("remove_player", |lua, this, player: AnyUserData| {
            let player = player_arg(&player)?;
            actions::act(lua, &this.ctx, |api| api.remove_voice_channel_player(this.id, player))
        });
        methods.add_method("players", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.voice_channel_players(this.id))? {
                Some(ids) => {
                    let t = lua.create_table()?;
                    for (i, id) in ids.into_iter().enumerate() {
                        t.set(i + 1, LuaPlayer::new(id, &this.ctx))?;
                    }
                    Ok((Value::Table(t), Value::Nil))
                }
                None => actions::fail(lua, &format!("voice channel {} not found", this.id.0)),
            }
        });
    }
}

pub(crate) fn voice_channel_arg(ud: &AnyUserData) -> mlua::Result<VoiceChannelId> {
    ud.borrow::<LuaVoiceChannel>()
        .map(|c| c.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a voice channel handle".into()))
}
