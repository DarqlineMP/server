//! Opaque `player` / `vehicle` / `pickup` userdata carrying only the id and the dispatch context: every read/action goes
//! through the facade at call time, so a held handle never returns stale data (a gone element yields `nil, err`).
//! Vehicle and pickup ids are never reused; a player id is, so a player handle remembers its connection and can no
//! longer act on any player once that player has left.

mod elements;
mod players;
mod server;
mod vehicles;
mod voice;
mod world;

pub(crate) use elements::{
    LuaBlip, LuaBuildingRemoval, LuaCheckpoint, LuaColshape, LuaGangZone, LuaLabel, LuaMarker, LuaSeaLevel,
    LuaWorldGravity, LuaWorldMarker, blip_arg, building_removal_arg, checkpoint_arg, colshape_arg, gang_zone_arg,
    label_arg, marker_arg, sea_level_arg, world_gravity_arg, world_marker_arg,
};
pub(crate) use players::{LuaPlayer, LuaTeam, PLAYER_TWINS, PlayerArg, player_arg, team_arg};
pub(crate) use server::{LuaAuthRequest, LuaPending};
pub(crate) use vehicles::{LuaVehicle, handling_table, vehicle_arg};
pub(crate) use voice::{LuaVoiceChannel, voice_channel_arg};
pub(crate) use world::{
    LuaActor, LuaEffect, LuaObject, LuaPickup, LuaSound, actor_arg, effect_arg, object_arg, object_parent_arg,
    pickup_arg, sound_arg, sound_entity_arg,
};

use mlua::{Lua, Value};

use crate::resource::actions;
use crate::resource::dispatch::{self, SharedDispatch};
use crate::roster::EntityKey;

/// `entity:set_texture(texture, image | nil)` of a vehicle, player, actor or object (ADR 0087): a bare name is an image
/// or a screen (ADR 0108) of the calling resource.
fn set_entity_texture(
    lua: &Lua,
    ctx: &SharedDispatch,
    key: EntityKey,
    texture: String,
    image: Option<String>,
) -> mlua::Result<actions::LuaPair> {
    let caller = crate::resource::this_resource_name(lua)?;
    actions::act(lua, ctx, |api| {
        api.set_entity_texture(key, &texture, image.as_deref(), &caller)
    })
}

/// `entity:textures()`: texture name to `<resource>.<image>`, or nil, err once the entity is gone.
fn entity_textures(lua: &Lua, ctx: &SharedDispatch, key: EntityKey, what: &str) -> mlua::Result<actions::LuaPair> {
    match dispatch::read(ctx, |api| api.entity_texture_names(key))? {
        Some(textures) => {
            let t = lua.create_table()?;
            for (texture, image) in textures {
                t.set(texture, image)?;
            }
            Ok((Value::Table(t), Value::Nil))
        }
        None => actions::fail(lua, &format!("{what} not found")),
    }
}

/// `entity:set_effect(texture, effect | nil)` of a vehicle, player, actor or object (ADR 0107): a bare name is an effect
/// of the calling resource.
fn set_entity_effect(
    lua: &Lua,
    ctx: &SharedDispatch,
    key: EntityKey,
    texture: String,
    effect: Option<String>,
) -> mlua::Result<actions::LuaPair> {
    let caller = crate::resource::this_resource_name(lua)?;
    actions::act(lua, ctx, |api| {
        api.set_entity_effect(key, &texture, effect.as_deref(), &caller)
    })
}

/// `entity:effects()`: texture name to `<resource>.<effect>`, or nil, err once the entity is gone.
fn entity_effects(lua: &Lua, ctx: &SharedDispatch, key: EntityKey, what: &str) -> mlua::Result<actions::LuaPair> {
    match dispatch::read(ctx, |api| api.entity_effect_names(key))? {
        Some(effects) => {
            let t = lua.create_table()?;
            for (texture, effect) in effects {
                t.set(texture, effect)?;
            }
            Ok((Value::Table(t), Value::Nil))
        }
        None => actions::fail(lua, &format!("{what} not found")),
    }
}

/// `entity:replace_animation(lib, name, with)` of a player or actor (ADR 0088).
fn replace_animation(
    lua: &Lua,
    ctx: &SharedDispatch,
    key: EntityKey,
    (lib, name, with): (String, String, String),
) -> mlua::Result<actions::LuaPair> {
    actions::act(lua, ctx, |api| api.replace_animation(key, &lib, &name, &with))
}

/// `entity:restore_animation(lib, name)`, or `entity:restore_animation()` for every replaced clip.
fn restore_animation(
    lua: &Lua,
    ctx: &SharedDispatch,
    key: EntityKey,
    (lib, name): (Option<String>, Option<String>),
) -> mlua::Result<actions::LuaPair> {
    let clip = match (&lib, &name) {
        (Some(lib), Some(name)) => Some((lib.as_str(), name.as_str())),
        (None, None) => None,
        _ => {
            return actions::fail(
                lua,
                "restore_animation takes a block and a clip of the game, or nothing",
            );
        }
    };
    actions::act(lua, ctx, |api| api.restore_animation(key, clip))
}

/// `entity:replaced_animations()`: `<lib>/<name>` to `<resource>.<block>/<clip>`, or nil, err once it is gone.
fn replaced_animations(lua: &Lua, ctx: &SharedDispatch, key: EntityKey, what: &str) -> mlua::Result<actions::LuaPair> {
    match dispatch::read(ctx, |api| api.replaced_animations(key))? {
        Some(replaced) => {
            let t = lua.create_table()?;
            for (clip, with) in replaced {
                t.set(clip, with)?;
            }
            Ok((Value::Table(t), Value::Nil))
        }
        None => actions::fail(lua, &format!("{what} not found")),
    }
}
