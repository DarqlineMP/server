//! The player and team handles, and the player verbs `dlmp.<verb>(player, ...)` forwards to.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use mlua::{AnyUserData, IntoLua, IntoLuaMulti, Lua, MetaMethod, MultiValue, Table, UserData, UserDataMethods, Value};

use crate::protocol::{DEFAULT_AUDIO_STREAM_DISTANCE, NO_PLAYER};
use crate::resource::actions::{self, LuaPair};
use crate::resource::args;
use crate::resource::dispatch::{self, SharedDispatch};
use crate::resource::elements::{ElementId, LuaElement};
use crate::roster::EntityKey;
use crate::sdk::{
    CameraView, ChatRecipients, PLAYER_KEY_NAMES, PlayerCarrier, PlayerId, PlayerView, SpectateTarget, TeamId,
    WorldEntity,
};

use super::vehicles::{LuaVehicle, vehicle_arg};
use super::world::LuaObject;

/// The player verbs that are also `dlmp` functions taking the player first, as (`dlmp` name, `Player` method): the method
/// is the one implementation, the function forwards to it.
pub(crate) const PLAYER_TWINS: [(&str, &str); 60] = [
    ("add_armor", "add_armor"),
    ("add_health", "add_health"),
    ("apply_animation", "apply_animation"),
    ("ban_player", "ban"),
    ("clear_animations", "clear_animations"),
    ("clear_chat_bubble", "clear_chat_bubble"),
    ("clear_weapons", "clear_weapons"),
    ("clear_world_bounds", "clear_world_bounds"),
    ("give_money", "give_money"),
    ("give_weapon", "give_weapon"),
    ("kick_player", "kick"),
    ("play_audio_stream", "play_audio_stream"),
    ("play_sound", "play_sound"),
    ("reload_weapon", "reload_weapon"),
    ("reset_camera", "reset_camera"),
    ("reset_time", "reset_time"),
    ("reset_weather", "reset_weather"),
    ("send_chat", "send_chat"),
    ("set_ammo", "set_ammo"),
    ("set_animation_progress", "set_animation_progress"),
    ("set_animation_speed", "set_animation_speed"),
    ("set_armed_weapon", "set_armed_weapon"),
    ("set_armor", "set_armor"),
    ("set_camera", "set_camera"),
    ("set_chat_bubble", "set_chat_bubble"),
    ("set_control_enabled", "set_control_enabled"),
    ("set_damage_proof", "set_damage_proof"),
    ("set_drunk_level", "set_drunk_level"),
    ("set_fighting_style", "set_fighting_style"),
    ("set_frozen", "set_frozen"),
    ("set_ghost", "set_ghost"),
    ("set_gravity", "set_gravity"),
    ("set_headless", "set_headless"),
    ("set_health", "set_health"),
    ("set_money", "set_money"),
    ("set_nametag_distance", "set_nametag_distance"),
    ("set_nametag_text", "set_nametag_text"),
    ("set_nametag_visible", "set_nametag_visible"),
    ("set_nametag_visible_for", "set_nametag_visible_for"),
    ("set_on_fire", "set_on_fire"),
    ("set_player_color", "set_color"),
    ("set_player_name", "set_name"),
    ("set_respawn", "set_respawn"),
    ("set_skin", "set_skin"),
    ("set_special_action", "set_special_action"),
    ("set_stat", "set_stat"),
    ("set_time", "set_time"),
    ("set_velocity", "set_velocity"),
    ("set_virtual_world", "set_virtual_world"),
    ("set_voice_muted", "set_voice_muted"),
    ("set_walking_style", "set_walking_style"),
    ("set_wanted", "set_wanted"),
    ("set_weapon_skill", "set_weapon_skill"),
    ("set_weather", "set_weather"),
    ("set_world_bounds", "set_world_bounds"),
    ("spawn_player", "spawn"),
    ("spectate", "spectate"),
    ("stop_audio_stream", "stop_audio_stream"),
    ("take_weapon", "take_weapon"),
    ("teleport", "teleport"),
];

pub(crate) struct LuaPlayer {
    id: PlayerId,
    // Shared by every handle of this connection; goes false when the host tells resources it left.
    life: Rc<Cell<bool>>,
    pub ctx: SharedDispatch,
}

impl LuaPlayer {
    /// A handle of the player `id` is now. Only outside a facade access: it reads the facade itself.
    pub(crate) fn new(id: PlayerId, ctx: &SharedDispatch) -> Self {
        let known = ctx.borrow().player_lives.get(&id.0).cloned();
        let life = known.unwrap_or_else(|| {
            // Nobody there (say, a killer who left): a handle of a past player, never of the id's next one.
            let connected = matches!(dispatch::read(ctx, |api| api.player(id).is_some()), Ok(true));
            let life = Rc::new(Cell::new(connected));
            if connected {
                ctx.borrow_mut().player_lives.insert(id.0, life.clone());
            }
            life
        });
        Self {
            id,
            life,
            ctx: ctx.clone(),
        }
    }

    /// The id to act on: `NO_PLAYER` once this connection has left, which the facade reports like any absent player, so
    /// an id reused by a newcomer is out of the handle's reach.
    pub(crate) fn id(&self) -> PlayerId {
        if self.life.get() { self.id } else { PlayerId(NO_PLAYER) }
    }
}

/// A player handle as an event argument: the VM's handle of that connection if it made one before, so an event made of
/// players it already passed makes no new userdata. A connection's handles are equal anyway (`__eq`).
pub(crate) struct PlayerArg(pub(crate) LuaPlayer);

/// The handle each VM made last for each player id.
#[derive(Default)]
struct PlayerHandles(RefCell<HashMap<u32, AnyUserData>>);

impl IntoLua for PlayerArg {
    fn into_lua(self, lua: &Lua) -> mlua::Result<Value> {
        if lua.app_data_ref::<PlayerHandles>().is_none() {
            lua.set_app_data(PlayerHandles::default());
        }
        let Some(handles) = lua.app_data_ref::<PlayerHandles>() else {
            return self.0.into_lua(lua);
        };
        let id = self.0.id.0;
        let cached = handles.0.borrow().get(&id).cloned();
        if let Some(handle) = cached
            && handle
                .borrow::<LuaPlayer>()
                .is_ok_and(|h| Rc::ptr_eq(&h.life, &self.0.life))
        {
            return Ok(Value::UserData(handle));
        }
        let handle = lua.create_userdata(self.0)?;
        handles.0.borrow_mut().insert(id, handle.clone());
        Ok(Value::UserData(handle))
    }
}

impl UserData for LuaPlayer {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaPlayer>()
                .map(|o| Rc::ptr_eq(&o.life, &this.life))
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("player:{}", this.id.0)));

        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("name", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), args::player_name)
        });
        methods.add_method("is_alive", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.alive)
        });
        methods.add_method("is_spawned", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.spawned)
        });
        methods.add_method("is_paused", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.paused)
        });
        methods.add_method("idle_ms", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| {
                u64::try_from(v.idle.as_millis()).unwrap_or(u64::MAX)
            })
        });
        methods.add_method("health", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.health)
        });
        methods.add_method("armor", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.armor)
        });
        methods.add_method("money", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.money)
        });
        methods.add_method("heading", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.heading)
        });
        methods.add_method("wanted", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.wanted)
        });
        methods.add_method("virtual_world", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.virtual_world)
        });
        methods.add_method("interior", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.interior)
        });
        methods.add_method("walking_style", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.walking_style)
        });
        methods.add_method("fighting_style", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.fighting_style)
        });
        methods.add_method("is_headless", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.headless)
        });
        methods.add_method("is_visible", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.visible)
        });
        methods.add_method("is_frozen", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.frozen)
        });
        methods.add_method("is_damage_proof", |lua, this, class: String| {
            let class = args::damage_proof_class(&class)?;
            actions::read_view(lua, &this.ctx, this.id(), |v| v.damage_proof & class == class)
        });
        methods.add_method("ghost", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| args::ghost_value(v.ghost))
        });
        methods.add_method("is_control_enabled", |lua, this, control: String| {
            let controls = args::player_controls(&control)?;
            actions::read_view(lua, &this.ctx, this.id(), |v| v.disabled_controls & controls == 0)
        });
        methods.add_method("is_voice_muted", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("player", this.id().0), |api| {
                api.voice_muted(this.id())
            })
        });
        methods.add_method("get_voice_distance", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("player", this.id().0), |api| {
                api.voice_distance(this.id())
            })
        });
        methods.add_method("is_speaking", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("player", this.id().0), |api| {
                api.voice_speaking(this.id())
            })
        });
        methods.add_method("is_nametag_visible", |lua, this, viewer: Option<AnyUserData>| {
            let Some(viewer) = viewer else {
                return actions::read_view(lua, &this.ctx, this.id(), |v| v.nametag_visible);
            };
            let viewer = player_arg(&viewer)?;
            match dispatch::read(&this.ctx, |api| api.nametag_visible_for(this.id(), viewer))? {
                Ok(shown) => Ok((Value::Boolean(shown), Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        });
        methods.add_method(
            "show_replacement",
            |lua, this, (model, args::Flag(shown)): (u32, args::Flag)| {
                actions::act_deferred(lua, &this.ctx, |api| api.show_replacement(this.id(), model, shown))
            },
        );
        methods.add_method("is_replacement_shown", |lua, this, model: u32| {
            match dispatch::read(&this.ctx, |api| api.replacement_shown(this.id(), model))? {
                Ok(shown) => Ok((Value::Boolean(shown), Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        });
        methods.add_method(
            "show_retexture",
            |lua, this, (model, texture, args::Flag(shown)): (Option<u32>, String, args::Flag)| {
                actions::act_deferred(lua, &this.ctx, |api| {
                    api.show_retexture(this.id(), model, &texture, shown)
                })
            },
        );
        methods.add_method(
            "is_retexture_shown",
            |lua, this, (model, texture): (Option<u32>, String)| match dispatch::read(&this.ctx, |api| {
                api.retexture_shown(this.id(), model, &texture)
            })? {
                Ok(shown) => Ok((Value::Boolean(shown), Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            },
        );
        methods.add_method("nametag_text", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| {
                (v.nametag_text[0] != 0).then(|| args::str_field(&v.nametag_text))
            })
        });
        methods.add_method("nametag_distance", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.nametag_distance)
        });
        methods.add_method("color", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.color)
        });
        methods.add_method("camera_mode", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| match v.camera {
                CameraView::Own => "own".to_string(),
                CameraView::Fixed { .. } => "fixed".to_string(),
                CameraView::Spectate(_) => "spectate".to_string(),
                CameraView::Free => "free".to_string(),
            })
        });
        // The mod shop its vehicle is in, by name; nil outside one.
        methods.add_method("mod_shop", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| {
                api.player(this.id()).map(|_| api.player_mod_shop(this.id()))
            })? {
                Some(shop) => Ok((shop.into_lua(lua)?, Value::Nil)),
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        methods.add_method("spectate_target", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.player(this.id()).map(|v| v.camera))? {
                Some(CameraView::Spectate(SpectateTarget::Player(id))) => Ok((
                    Value::UserData(lua.create_userdata(LuaPlayer::new(id, &this.ctx))?),
                    Value::Nil,
                )),
                Some(CameraView::Spectate(SpectateTarget::Vehicle(id))) => Ok((
                    Value::UserData(lua.create_userdata(LuaVehicle {
                        id,
                        ctx: this.ctx.clone(),
                    })?),
                    Value::Nil,
                )),
                Some(_) => Ok((Value::Nil, Value::Nil)),
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        methods.add_method("edit_camera", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.edit_camera(this.id()))? {
                Some((pos, front)) => (pos[0], pos[1], pos[2], front[0], front[1], front[2]).into_lua_multi(lua),
                None => Value::Nil.into_lua_multi(lua),
            }
        });
        methods.add_method("team", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.player(this.id()).map(|v| v.team))? {
                Some(Some(id)) => Ok((
                    Value::UserData(lua.create_userdata(LuaTeam {
                        id,
                        ctx: this.ctx.clone(),
                    })?),
                    Value::Nil,
                )),
                Some(None) => Ok((Value::Nil, Value::Nil)),
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        methods.add_method("is_on_fire", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.on_fire)
        });
        methods.add_method("special_action", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| {
                args::special_action_name(v.special_action)
            })
        });
        methods.add_method("gravity", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.gravity)
        });
        methods.add_method("drunk_level", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.drunk_level)
        });
        methods.add_method("stat", |lua, this, name: String| {
            let stat = args::parse_player_stat(&name)?;
            actions::read_view(lua, &this.ctx, this.id(), |v| args::player_stat(v, stat))
        });
        // Corners as four return values (min_x, min_y, max_x, max_y), nil for the whole world (or nil, err on a gone
        // player).
        methods.add_method("world_bounds", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.player(this.id()))? {
                Some(view) => Ok(match view.world_bounds {
                    Some((min, max)) => MultiValue::from_vec(
                        [min[0], min[1], max[0], max[1]]
                            .iter()
                            .map(|&x| Value::Number(x.into()))
                            .collect(),
                    ),
                    None => MultiValue::from_vec(vec![Value::Nil]),
                }),
                None => {
                    let (v, e) = actions::fail(lua, &format!("player {} not found", this.id.0))?;
                    Ok(MultiValue::from_vec(vec![v, e]))
                }
            }
        });
        // Model and variant as two return values (or nil, err on a gone player).
        methods.add_method("skin", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.player(this.id()))? {
                Some(view) => Ok(MultiValue::from_vec(vec![
                    Value::Integer(view.skin.into()),
                    Value::Integer(view.variant.into()),
                ])),
                None => {
                    let (v, e) = actions::fail(lua, &format!("player {} not found", this.id.0))?;
                    Ok(MultiValue::from_vec(vec![v, e]))
                }
            }
        });
        // The vehicle and seat this player occupies: vehicle, seat; nil when on foot; nil, err when the
        // player is gone.
        methods.add_method("vehicle", |lua, this, ()| {
            let found = dispatch::read(&this.ctx, |api| {
                api.player(this.id()).map(|_| api.player_vehicle(this.id()))
            })?;
            match found {
                Some(Some((vid, seat))) => Ok((
                    Value::UserData(lua.create_userdata(LuaVehicle {
                        id: vid,
                        ctx: this.ctx.clone(),
                    })?),
                    Value::Integer(seat.into()),
                )),
                Some(None) => Ok((Value::Nil, Value::Nil)),
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        // The RC this player drives remotely: a vehicle handle, nil for none, or nil, err when the player is gone.
        methods.add_method("remote_vehicle", |lua, this, ()| {
            let found = dispatch::read(&this.ctx, |api| {
                api.player(this.id()).map(|_| api.remote_vehicle(this.id()))
            })?;
            match found {
                Some(Some(vid)) => Ok((
                    Value::UserData(lua.create_userdata(LuaVehicle {
                        id: vid,
                        ctx: this.ctx.clone(),
                    })?),
                    Value::Nil,
                )),
                Some(None) => Ok((Value::Nil, Value::Nil)),
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        // Held-weapon readback (/mystats): a table {weapon, slot,
        // clip, total} or nil when unarmed. A gone player is nil, err.
        methods.add_method("armed", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.player(this.id()))? {
                Some(view) => match view.armed() {
                    Some(w) => {
                        let t = lua.create_table()?;
                        t.set("weapon", w.weapon_type)?;
                        t.set("slot", view.armed_slot().unwrap_or(0))?;
                        t.set("clip", w.clip_ammo)?;
                        t.set("total", w.total_ammo)?;
                        Ok((Value::Table(t), Value::Nil))
                    }
                    None => Ok((Value::Nil, Value::Nil)),
                },
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        // `{weapon, slot, clip, total}` when the player holds the type; nil for an empty slot or a slotless type.
        methods.add_method("weapon", |lua, this, weapon_type: u32| {
            match dispatch::read(&this.ctx, |api| api.player(this.id()))? {
                Some(view) => match view.weapon(weapon_type) {
                    Some(w) => {
                        let t = lua.create_table()?;
                        t.set("weapon", w.weapon_type)?;
                        t.set("slot", view.weapon_slot(weapon_type).unwrap_or(0))?;
                        t.set("clip", w.clip_ammo)?;
                        t.set("total", w.total_ammo)?;
                        Ok((Value::Table(t), Value::Nil))
                    }
                    None => Ok((Value::Nil, Value::Nil)),
                },
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        // Stored skills keyed by the same 0..=10 index `set_weapon_skill` takes.
        methods.add_method("skills", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.player(this.id()))? {
                Some(view) => {
                    let t = lua.create_table()?;
                    for (i, level) in view.skills.iter().enumerate() {
                        t.set(i, *level)?;
                    }
                    Ok((Value::Table(t), Value::Nil))
                }
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        // Stored current-animation readback : a table or
        // nil when nothing is playing. A gone player is nil, err.
        methods.add_method("animation", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.player(this.id()))? {
                Some(view) => match view.animation {
                    Some(a) => {
                        let t = lua.create_table()?;
                        t.set("lib", args::str_field(&a.lib))?;
                        t.set("name", args::str_field(&a.name))?;
                        t.set("time_ms", a.params.time_ms)?;
                        t.set("looped", a.params.looped)?;
                        t.set("freeze", a.params.freeze)?;
                        t.set("interruptable", a.params.interruptable)?;
                        t.set("retain_state", a.params.retain_state)?;
                        t.set("speed", a.speed)?;
                        t.set("progress", a.progress)?;
                        Ok((Value::Table(t), Value::Nil))
                    }
                    None => Ok((Value::Nil, Value::Nil)),
                },
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        // Vectors read as three return values (or nil, err on a gone player).
        for (name, read) in [
            ("position", (|v: &PlayerView| v.pos) as fn(&PlayerView) -> [f32; 3]),
            ("velocity", |v: &PlayerView| v.velocity),
            ("camera_front", |v: &PlayerView| v.camera_front),
        ] {
            methods.add_method(name, move |lua, this, ()| {
                match dispatch::read(&this.ctx, |api| api.player(this.id()))? {
                    Some(view) => Ok(MultiValue::from_vec(
                        read(&view).iter().map(|&x| Value::Number(x.into())).collect(),
                    )),
                    None => {
                        let (v, e) = actions::fail(lua, &format!("player {} not found", this.id.0))?;
                        Ok(MultiValue::from_vec(vec![v, e]))
                    }
                }
            });
        }
        methods.add_method("distance_to", |lua, this, to: (Value, Option<f64>, Option<f64>)| {
            super::distance_to(lua, &this.ctx, WorldEntity::Player(this.id()), to)
        });
        methods.add_method("is_ducked", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.ducked)
        });
        methods.add_method("is_on_ground", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| v.on_ground)
        });
        methods.add_method("keys", |lua, this, ()| {
            actions::read_view(lua, &this.ctx, this.id(), |v| {
                PLAYER_KEY_NAMES
                    .iter()
                    .enumerate()
                    .filter(|(bit, _)| v.keys & (1 << bit) != 0)
                    .map(|(_, key)| *key)
                    .collect::<Vec<_>>()
            })
        });
        methods.add_method("state", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.player_life_state(this.id()))? {
                Some(state) => Ok((args::life_state_name(state).into_lua(lua)?, Value::Nil)),
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        // Roles and rights (ADR 0132): answered from the roles that act in the session at the call; a resource asks at
        // every action and keeps no copy.
        methods.add_method("has_right", |lua, this, right: String| -> mlua::Result<LuaPair> {
            crate::resource::bindings::roles::check_right(lua, &right)?;
            match dispatch::read(&this.ctx, |api| api.player_authority(this.id()))? {
                Ok(authority) => Ok((Value::Boolean(authority.has_right(&right)), Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        });
        methods.add_method("outranks", |lua, this, target: Value| -> mlua::Result<LuaPair> {
            let target = crate::resource::bindings::roles::role_target(&target)?;
            let answer = dispatch::read(&this.ctx, |api| {
                let authority = api.player_authority(this.id()).map_err(|e| e.to_string())?;
                let rank = api.target_rank(&target).map_err(|e| e.to_string())?;
                Ok::<_, String>(authority.outranks(rank))
            })?;
            match answer {
                Ok(outranks) => Ok((Value::Boolean(outranks), Value::Nil)),
                Err(e) => actions::fail(lua, &e),
            }
        });
        // The rank that acts in the session: 0 without a role with a rank, or before the auth resource confirms one
        // with `confirm`.
        methods.add_method("rank", |lua, this, ()| -> mlua::Result<LuaPair> {
            match dispatch::read(&this.ctx, |api| api.player_authority(this.id()))? {
                Ok(authority) => Ok((authority.rank().into_lua(lua)?, Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        });
        methods.add_method("roles", |lua, this, ()| -> mlua::Result<LuaPair> {
            match dispatch::read(&this.ctx, |api| api.player_roles(this.id()))? {
                Ok(roles) => Ok((Value::Table(lua.create_sequence_from(roles)?), Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        });
        // The account key the auth resource named; nil without an err for a guest.
        methods.add_method("account", |lua, this, ()| -> mlua::Result<LuaPair> {
            match dispatch::read(&this.ctx, |api| api.player_account(this.id()))? {
                Ok(account) => Ok((account.into_lua(lua)?, Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        });
        // Only the auth resource confirms a session; its roles with `confirm` act from then on.
        methods.add_method("confirm_roles", |lua, this, ()| {
            let caller = crate::resource::this_resource_name(lua)?;
            let auth = dispatch::read(&this.ctx, |api| api.role_auth_resource().map(str::to_string))?;
            if auth.as_deref() != Some(caller.as_str()) {
                return Err(mlua::Error::RuntimeError(
                    "only the auth resource confirms the roles of a session".into(),
                ));
            }
            actions::act(lua, &this.ctx, |api| api.confirm_player_roles(this.id()))
        });
        methods.add_method("ip", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.player_ip(this.id()))? {
                Some(ip) => Ok((ip.to_string().into_lua(lua)?, Value::Nil)),
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        // Nil without an err: no sample yet, or nobody aimed at.
        methods.add_method("ping", |lua, this, ()| {
            let found = dispatch::read(&this.ctx, |api| {
                api.player(this.id()).map(|_| api.player_ping(this.id()))
            })?;
            match found {
                Some(ping) => Ok((ping.into_lua(lua)?, Value::Nil)),
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });
        methods.add_method("target", |lua, this, ()| {
            // The target counts only while shown to the player: the access runs the deferred streaming pass first.
            let found = dispatch::access(&this.ctx, |api, _| {
                api.player(this.id()).map(|_| api.player_aim_target(this.id()))
            })?;
            match found {
                Some(target) => {
                    let handle = target.map(|id| LuaPlayer::new(id, &this.ctx));
                    Ok((handle.into_lua(lua)?, Value::Nil))
                }
                None => actions::fail(lua, &format!("player {} not found", this.id.0)),
            }
        });

        // What the player stands on: the vehicle or object, the offset in its axes and the carriage; nil when nothing, or
        // nil, err when the player is gone.
        methods.add_method("carrier", |lua, this, ()| {
            let found = dispatch::read(&this.ctx, |api| {
                api.player(this.id()).map(|_| api.player_carrier(this.id()))
            })?;
            let (handle, offset, carriage) = match found {
                Some(Some(PlayerCarrier::Vehicle {
                    vehicle,
                    carriage,
                    offset,
                })) => {
                    let handle = lua.create_userdata(LuaVehicle {
                        id: vehicle,
                        ctx: this.ctx.clone(),
                    })?;
                    (handle, offset, carriage)
                }
                Some(Some(PlayerCarrier::Object { object, offset })) => {
                    let handle = lua.create_userdata(LuaObject {
                        id: object,
                        ctx: this.ctx.clone(),
                    })?;
                    (handle, offset, 0)
                }
                Some(None) => return Value::Nil.into_lua_multi(lua),
                None => return actions::fail(lua, &format!("player {} not found", this.id.0))?.into_lua_multi(lua),
            };
            (
                Value::UserData(handle),
                offset[0],
                offset[1],
                offset[2],
                i64::from(carriage),
            )
                .into_lua_multi(lua)
        });

        // Thin sugar over the same facade paths as the flat dlmp.* verbs.
        methods.add_method("send_message", |lua, this, message: Value| {
            let runs = args::parse_message(&message)?;
            actions::act(lua, &this.ctx, |api| {
                api.send_message_segments(this.id(), &args::message_runs(&runs))
            })
        });
        methods.add_method("send_chat", |lua, this, (recipients, text): (Value, String)| {
            let recipients = chat_recipients(&recipients)?;
            actions::act(lua, &this.ctx, |api| api.send_chat(this.id(), &recipients, &text))
        });
        methods.add_method(
            "give_weapon",
            |lua, this, (weapon, ammo, set_current): (u32, u32, Option<args::Flag>)| {
                let set_current = set_current.map(|args::Flag(on)| on);
                actions::act(lua, &this.ctx, |api| {
                    api.give_weapon(this.id(), weapon, ammo, set_current.unwrap_or(false))
                })
            },
        );
        methods.add_method("set_health", |lua, this, value: f32| {
            actions::act(lua, &this.ctx, |api| api.set_health(this.id(), value))
        });
        methods.add_method("set_armor", |lua, this, value: f32| {
            actions::act(lua, &this.ctx, |api| api.set_armor(this.id(), value))
        });
        methods.add_method("add_health", |lua, this, (amount, max): (f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.add_health(this.id(), amount, max))
        });
        methods.add_method("add_armor", |lua, this, (amount, max): (f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.add_armor(this.id(), amount, max))
        });
        methods.add_method("spawn", |lua, this, t: Table| {
            let args = args::parse_spawn(&t)?;
            actions::act(lua, &this.ctx, |api| {
                let point = args.point.unwrap_or_else(|| api.spawn_point());
                api.spawn_player(this.id(), point, args.skin, args.variant)
            })
        });
        methods.add_method("set_respawn", |lua, this, t: Table| {
            let delay: u64 = t
                .get::<Option<u64>>("delay_ms")?
                .ok_or_else(|| mlua::Error::RuntimeError("missing required field 'delay_ms'".into()))?;
            let point = args::parse_point(&t)?;
            actions::act(lua, &this.ctx, |api| {
                api.set_respawn(this.id(), Duration::from_millis(delay), point)
            })
        });
        methods.add_method("set_skin", |lua, this, (model, variant): (u32, u16)| {
            actions::act(lua, &this.ctx, |api| api.set_skin(this.id(), model, variant))
        });
        methods.add_method("kick", |lua, this, reason: Option<String>| {
            let reason = reason.unwrap_or_default();
            actions::act(lua, &this.ctx, |api| api.kick(this.id(), &reason))
        });
        methods.add_method("ban", |lua, this, (reason, seconds): (Option<String>, Option<u64>)| {
            let reason = reason.unwrap_or_default();
            actions::act(lua, &this.ctx, |api| {
                api.ban_player(this.id(), &reason, seconds.map(Duration::from_secs))
            })
        });
        methods.add_method("set_wanted", |lua, this, level: u8| {
            actions::act(lua, &this.ctx, |api| api.set_wanted(this.id(), level))
        });
        methods.add_method("take_weapon", |lua, this, weapon: u32| {
            actions::act(lua, &this.ctx, |api| api.take_weapon(this.id(), weapon))
        });
        methods.add_method(
            "set_ammo",
            |lua, this, (weapon, ammo, clip): (u32, u32, Option<u16>)| {
                actions::act(lua, &this.ctx, |api| api.set_ammo(this.id(), weapon, ammo, clip))
            },
        );
        methods.add_method("clear_weapons", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.clear_weapons(this.id()))
        });
        methods.add_method("set_armed_weapon", |lua, this, weapon: u32| {
            actions::act(lua, &this.ctx, |api| api.set_armed_weapon(this.id(), weapon))
        });
        methods.add_method("reload_weapon", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.reload_weapon(this.id()))
        });
        methods.add_method("set_weapon_skill", |lua, this, (skill, value): (u8, u16)| {
            actions::act(lua, &this.ctx, |api| api.set_weapon_skill(this.id(), skill, value))
        });
        methods.add_method("teleport", |lua, this, t: Table| {
            let (point, ground) = args::parse_teleport(&t)?;
            actions::act(lua, &this.ctx, |api| {
                if ground {
                    api.teleport_to_ground(this.id(), point.pos, point.heading, point.interior)
                } else {
                    api.teleport(this.id(), point.pos, point.heading, point.interior)
                }
            })
        });
        methods.add_method("waypoint", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.waypoint(this.id()))? {
                Ok(Some([x, y])) => (x, y).into_lua_multi(lua),
                Ok(None) => Value::Nil.into_lua_multi(lua),
                Err(e) => (Value::Nil, e.to_string()).into_lua_multi(lua),
            }
        });
        methods.add_method("set_waypoint", |lua, this, (x, y): (f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_waypoint(this.id(), Some([x, y])))
        });
        methods.add_method("clear_waypoint", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.set_waypoint(this.id(), None))
        });
        methods.add_method("set_virtual_world", |lua, this, vw: u32| {
            actions::act_deferred(lua, &this.ctx, |api| api.set_virtual_world(this.id(), vw))
        });
        methods.add_method("set_time", |lua, this, (h, m): (u8, u8)| {
            actions::act(lua, &this.ctx, |api| api.set_time(this.id(), h, m))
        });
        methods.add_method("set_weather", |lua, this, w: u8| {
            actions::act(lua, &this.ctx, |api| api.set_weather(this.id(), w))
        });
        methods.add_method("reset_time", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.reset_time(this.id()))
        });
        methods.add_method("reset_weather", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.reset_weather(this.id()))
        });
        // The hour and minute the player sees, or nil, err for a gone player.
        methods.add_method("time", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.player_time(this.id()))? {
                Some((hour, minute)) => (hour, minute).into_lua_multi(lua),
                None => actions::fail(lua, &format!("player {} not found", this.id.0))?.into_lua_multi(lua),
            }
        });
        methods.add_method("weather", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("player", this.id.0), |api| {
                api.player_weather(this.id())
            })
        });
        methods.add_method("set_money", |lua, this, amount: i32| {
            actions::act(lua, &this.ctx, |api| api.set_money(this.id(), amount))
        });
        methods.add_method("give_money", |lua, this, delta: i32| {
            actions::act(lua, &this.ctx, |api| api.give_money(this.id(), delta))
        });
        methods.add_method("apply_animation", |lua, this, t: Table| {
            let (lib, name, params) = args::parse_animation(&t)?;
            actions::act(lua, &this.ctx, |api| {
                api.apply_animation(this.id(), &lib, &name, params)
            })
        });
        methods.add_method("clear_animations", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.clear_animations(this.id()))
        });
        methods.add_method("set_animation_progress", |lua, this, progress: f32| {
            actions::act(lua, &this.ctx, |api| api.set_animation_progress(this.id(), progress))
        });
        methods.add_method("set_animation_speed", |lua, this, speed: f32| {
            actions::act(lua, &this.ctx, |api| api.set_animation_speed(this.id(), speed))
        });
        methods.add_method("set_walking_style", |lua, this, style: u8| {
            actions::act(lua, &this.ctx, |api| api.set_walking_style(this.id(), style))
        });
        methods.add_method("set_fighting_style", |lua, this, style: u8| {
            actions::act(lua, &this.ctx, |api| api.set_fighting_style(this.id(), style))
        });
        methods.add_method("wear_clothes", |lua, this, item: String| {
            actions::act(lua, &this.ctx, |api| api.wear_clothes(this.id(), &item))
        });
        methods.add_method("remove_clothes", |lua, this, slot: String| {
            actions::act(lua, &this.ctx, |api| api.remove_clothes(this.id(), &slot))
        });
        methods.add_method(
            "set_texture",
            |lua, this, (texture, image): (String, Option<String>)| {
                super::set_entity_texture(lua, &this.ctx, EntityKey::Player(this.id().0), texture, image)
            },
        );
        methods.add_method("replace_animation", |lua, this, args: (String, String, String)| {
            super::replace_animation(lua, &this.ctx, EntityKey::Player(this.id().0), args)
        });
        methods.add_method(
            "restore_animation",
            |lua, this, args: (Option<String>, Option<String>)| {
                super::restore_animation(lua, &this.ctx, EntityKey::Player(this.id().0), args)
            },
        );
        methods.add_method("replaced_animations", |lua, this, ()| {
            super::replaced_animations(
                lua,
                &this.ctx,
                EntityKey::Player(this.id().0),
                &format!("player {}", this.id().0),
            )
        });
        methods.add_method("textures", |lua, this, ()| {
            super::entity_textures(
                lua,
                &this.ctx,
                EntityKey::Player(this.id().0),
                &format!("player {}", this.id().0),
            )
        });
        methods.add_method(
            "set_effect",
            |lua, this, (texture, effect): (String, Option<String>)| {
                super::set_entity_effect(lua, &this.ctx, EntityKey::Player(this.id().0), texture, effect)
            },
        );
        methods.add_method("effects", |lua, this, ()| {
            super::entity_effects(
                lua,
                &this.ctx,
                EntityKey::Player(this.id().0),
                &format!("player {}", this.id().0),
            )
        });
        methods.add_method("clothes", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.clothes(this.id()))? {
                Some(items) => {
                    let t = lua.create_table()?;
                    for (slot, item) in items {
                        t.set(slot, item)?;
                    }
                    Ok((Value::Table(t), Value::Nil))
                }
                None => actions::fail(lua, &format!("player {} not found", this.id().0)),
            }
        });
        methods.add_method("set_headless", |lua, this, args::Flag(headless): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_headless(this.id(), headless))
        });
        methods.add_method("set_ghost", |lua, this, ghost: Value| {
            let ghost = args::ghost_mode(ghost, lua)?;
            actions::act(lua, &this.ctx, |api| api.set_ghost(this.id(), ghost))
        });
        methods.add_method(
            "set_damage_proof",
            |lua, this, (class, args::Flag(proof)): (String, args::Flag)| {
                let class = args::damage_proof_class(&class)?;
                actions::act(lua, &this.ctx, |api| api.set_damage_proof(this.id(), class, proof))
            },
        );
        methods.add_method(
            "set_control_enabled",
            |lua, this, (control, args::Flag(enabled)): (String, args::Flag)| {
                let controls = args::player_controls(&control)?;
                actions::act(lua, &this.ctx, |api| {
                    api.set_controls_enabled(this.id(), controls, enabled)
                })
            },
        );
        methods.add_method("set_visible", |lua, this, args::Flag(visible): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_visible(this.id(), visible))
        });
        methods.add_method("set_nametag_visible", |lua, this, args::Flag(visible): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_nametag_visible(this.id(), visible))
        });
        methods.add_method(
            "set_nametag_visible_for",
            |lua, this, (viewer, visible): (AnyUserData, Option<args::Flag>)| {
                let visible = visible.map(|args::Flag(on)| on);
                let viewer = player_arg(&viewer)?;
                actions::act(lua, &this.ctx, |api| {
                    api.set_nametag_visible_for(this.id(), viewer, visible)
                })
            },
        );
        methods.add_method("set_nametag_text", |lua, this, text: Option<String>| {
            actions::act(lua, &this.ctx, |api| api.set_nametag_text(this.id(), text.as_deref()))
        });
        methods.add_method("set_nametag_distance", |lua, this, distance: f32| {
            actions::act(lua, &this.ctx, |api| api.set_nametag_distance(this.id(), distance))
        });
        methods.add_method("set_color", |lua, this, color: Option<u32>| {
            actions::act(lua, &this.ctx, |api| api.set_player_color(this.id(), color))
        });
        methods.add_method("set_name", |lua, this, name: String| {
            actions::act(lua, &this.ctx, |api| api.set_player_name(this.id(), &name))
        });
        methods.add_method(
            "set_chat_bubble",
            |lua, this, (text, time_ms, color, distance): (String, u32, Option<u32>, Option<f32>)| {
                actions::act(lua, &this.ctx, |api| {
                    api.set_chat_bubble(this.id(), &text, time_ms, color, distance)
                })
            },
        );
        methods.add_method("clear_chat_bubble", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.clear_chat_bubble(this.id()))
        });
        methods.add_method("set_frozen", |lua, this, args::Flag(frozen): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_frozen(this.id(), frozen))
        });
        methods.add_method("set_voice_muted", |lua, this, args::Flag(muted): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_voice_muted(this.id(), muted))
        });
        methods.add_method(
            "set_camera",
            |lua, this, (x, y, z, lx, ly, lz, ms): (f32, f32, f32, f32, f32, f32, Option<u32>)| {
                actions::act(lua, &this.ctx, |api| {
                    api.set_camera_fixed(this.id(), [x, y, z], [lx, ly, lz], ms.unwrap_or(0))
                })
            },
        );
        methods.add_method("spectate", |lua, this, (target, opts): (AnyUserData, Option<Table>)| {
            let target = match (player_arg(&target), vehicle_arg(&target)) {
                (Ok(p), _) => SpectateTarget::Player(p),
                (_, Ok(v)) => SpectateTarget::Vehicle(v),
                _ => {
                    return Err(mlua::Error::RuntimeError("expected a player or vehicle handle".into()));
                }
            };
            let (prev, next) = args::spectate_actions(opts)?;
            actions::act(lua, &this.ctx, |api| {
                api.spectate(this.id(), target, prev.as_deref(), next.as_deref())
            })
        });
        methods.add_method("reset_camera", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.reset_camera(this.id()))
        });
        methods.add_method("set_team", |lua, this, team: Option<AnyUserData>| {
            let team = team.map(|ud| team_arg(&ud)).transpose()?;
            actions::act(lua, &this.ctx, |api| api.set_player_team(this.id(), team))
        });
        methods.add_method("set_on_fire", |lua, this, args::Flag(on_fire): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_on_fire(this.id(), on_fire))
        });
        methods.add_method("set_special_action", |lua, this, action: String| {
            let action = args::parse_special_action(&action)?;
            actions::act(lua, &this.ctx, |api| api.set_special_action(this.id(), action))
        });
        methods.add_method("set_velocity", |lua, this, (x, y, z): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_player_velocity(this.id(), [x, y, z]))
        });
        methods.add_method("set_gravity", |lua, this, gravity: Option<f32>| {
            actions::act(lua, &this.ctx, |api| api.set_gravity(this.id(), gravity))
        });
        methods.add_method("set_drunk_level", |lua, this, level: u8| {
            actions::act(lua, &this.ctx, |api| api.set_drunk_level(this.id(), level))
        });
        methods.add_method(
            "play_sound",
            |lua, this, (sound, at, y, z): (u16, Value, Option<f32>, Option<f32>)| {
                let place = args::parse_sound_place(at, y, z)?;
                actions::act(lua, &this.ctx, |api| api.play_sound(this.id(), sound, place))
            },
        );
        methods.add_method(
            "play_audio_stream",
            |lua, this, (source, opts): (String, Option<Table>)| {
                let source = args::parse_stream_source(lua, source)?;
                let (volume, at) = match &opts {
                    Some(t) => {
                        let pos = args::parse_sound_pos(t.get("x")?, t.get("y")?, t.get("z")?)?;
                        let distance: Option<f32> = t.get("distance")?;
                        if pos.is_none() && distance.is_some() {
                            return Err(mlua::Error::RuntimeError(
                                "'distance' needs a position: x, y and z".into(),
                            ));
                        }
                        let at = pos.map(|p| (p, distance.unwrap_or(DEFAULT_AUDIO_STREAM_DISTANCE)));
                        (args::opt::<f32>(t, "volume", 1.0)?, at)
                    }
                    None => (1.0, None),
                };
                actions::act(lua, &this.ctx, |api| {
                    api.play_audio_stream(this.id(), &source, volume, at)
                })
            },
        );
        methods.add_method("stop_audio_stream", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.stop_audio_stream(this.id()))
        });
        methods.add_method("set_stat", |lua, this, (name, value): (String, u16)| {
            let stat = args::parse_player_stat(&name)?;
            actions::act(lua, &this.ctx, |api| api.set_player_stat(this.id(), stat, value))
        });
        methods.add_method(
            "set_world_bounds",
            |lua, this, (min_x, min_y, max_x, max_y): (f32, f32, f32, f32)| {
                let bounds = args::world_bounds(min_x, min_y, max_x, max_y);
                actions::act(lua, &this.ctx, |api| api.set_world_bounds(this.id(), Some(bounds)))
            },
        );
        methods.add_method("clear_world_bounds", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.set_world_bounds(this.id(), None))
        });
    }
}

/// `team:id()`, its name, color, friendly fire and members; reads and writes are `nil, err` once gone.
pub(crate) struct LuaTeam {
    pub id: TeamId,
    pub ctx: SharedDispatch,
}

impl LuaTeam {
    pub(super) fn read<T: mlua::IntoLua>(
        &self,
        lua: &mlua::Lua,
        field: impl FnOnce(crate::sdk::TeamView) -> T,
    ) -> mlua::Result<actions::LuaPair> {
        match dispatch::read(&self.ctx, |api| api.team(self.id))? {
            Some(team) => Ok((field(team).into_lua(lua)?, Value::Nil)),
            None => actions::fail(lua, &format!("team {} not found", self.id.0)),
        }
    }
}

impl UserData for LuaTeam {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaTeam>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("team:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("name", |lua, this, ()| this.read(lua, |t| t.name));
        methods.add_method("color", |lua, this, ()| this.read(lua, |t| t.color));
        methods.add_method("friendly_fire", |lua, this, ()| this.read(lua, |t| t.friendly_fire));
        methods.add_method("set_name", |lua, this, name: String| {
            actions::act(lua, &this.ctx, |api| api.set_team_name(this.id, &name))
        });
        methods.add_method("set_color", |lua, this, color: u32| {
            actions::act(lua, &this.ctx, |api| api.set_team_color(this.id, color))
        });
        methods.add_method(
            "set_friendly_fire",
            |lua, this, args::Flag(friendly_fire): args::Flag| {
                actions::act(lua, &this.ctx, |api| api.set_team_friendly_fire(this.id, friendly_fire))
            },
        );
        methods.add_method("players", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.team_players(this.id))? {
                Some(ids) => {
                    let t = lua.create_table()?;
                    for (i, id) in ids.into_iter().enumerate() {
                        t.set(i + 1, LuaPlayer::new(id, &this.ctx))?;
                    }
                    Ok((Value::Table(t), Value::Nil))
                }
                None => actions::fail(lua, &format!("team {} not found", this.id.0)),
            }
        });
    }
}

// --- handle arguments: the id a handle argument names, or a Lua error for anything else ---

/// Extracts the `PlayerId` out of a player handle argument.
pub(crate) fn player_arg(ud: &AnyUserData) -> mlua::Result<PlayerId> {
    ud.borrow::<LuaPlayer>()
        .map(|p| p.id())
        .map_err(|_| mlua::Error::RuntimeError("expected a player handle".into()))
}

pub(crate) fn team_arg(ud: &AnyUserData) -> mlua::Result<TeamId> {
    ud.borrow::<LuaTeam>()
        .map(|t| t.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a team handle".into()))
}

/// The recipients of a chat line: `dlmp.root` or a list of player handles; anything else is a Lua error.
pub(crate) fn chat_recipients(recipients: &Value) -> mlua::Result<ChatRecipients> {
    match recipients {
        Value::Table(list) => list
            .sequence_values::<AnyUserData>()
            .map(|player| player_arg(&player?))
            .collect::<mlua::Result<_>>()
            .map(ChatRecipients::Players),
        Value::UserData(ud) if ud.borrow::<LuaElement>().is_ok_and(|e| e.0 == ElementId::Root) => {
            Ok(ChatRecipients::Everyone)
        }
        _ => Err(mlua::Error::runtime("expected a list of player handles or dlmp.root")),
    }
}
