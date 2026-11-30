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
    LuaBlip, LuaBuildingRemoval, LuaCheckpoint, LuaColshape, LuaGangZone, LuaLabel, LuaMarker, LuaSeaLevel, blip_arg,
    building_removal_arg, checkpoint_arg, colshape_arg, gang_zone_arg, label_arg, marker_arg, sea_level_arg,
};
pub(crate) use players::{LuaPlayer, LuaTeam, PLAYER_TWINS, PlayerArg, player_arg, team_arg};
pub(crate) use server::{LuaAuthRequest, LuaPending};
pub(crate) use vehicles::{LuaVehicle, vehicle_arg};
pub(crate) use voice::{LuaVoiceChannel, voice_channel_arg};
pub(crate) use world::{
    LuaActor, LuaEffect, LuaObject, LuaPickup, actor_arg, effect_arg, object_arg, object_parent_arg, pickup_arg,
};
