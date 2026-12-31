//! Handles of pickups, objects, actors, world weapons, effects and sounds.

use mlua::{AnyUserData, IntoLua, IntoLuaMulti, Lua, MetaMethod, MultiValue, Table, UserData, UserDataMethods, Value};

use crate::resource::actions;
use crate::resource::args;
use crate::resource::dispatch::{self, SharedDispatch};
use crate::roster::EntityKey;
use crate::sdk::{
    ActorAimTarget, ActorId, EffectId, ObjectAttachment, ObjectId, ObjectMovement, ObjectParentId, PickupId,
    SoundEntity, SoundId, StreamSource, WorldWeaponAimTarget, WorldWeaponId,
};

use super::players::{LuaPlayer, player_arg};
use super::vehicles::{LuaVehicle, vehicle_arg};

/// `pickup:id()`, `pickup:position()`, `pickup:is_shown_to(player)`, `pickup:set_position(x, y, z)`,
/// `pickup:show(player?)`, `pickup:hide(player?)`; `nil, err` once gone.
pub(crate) struct LuaPickup {
    pub id: PickupId,
    pub ctx: SharedDispatch,
}

impl UserData for LuaPickup {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaPickup>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("pickup:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("position", |lua, this, ()| {
            super::read_live(
                lua,
                &this.ctx,
                ("pickup", this.id.0),
                |api| api.pickup(this.id),
                |p| (p.pos[0], p.pos[1], p.pos[2]),
            )
        });
        methods.add_method("is_shown_to", |lua, this, player: AnyUserData| {
            let player = player_arg(&player)?;
            match dispatch::read(&this.ctx, |api| api.pickup_shown(this.id, player))? {
                Ok(shown) => shown.into_lua_multi(lua),
                Err(e) => (Value::Nil, e.to_string()).into_lua_multi(lua),
            }
        });
        methods.add_method("set_position", |lua, this, (x, y, z): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_pickup_position(this.id, [x, y, z]))
        });
        for (name, visible) in [("show", true), ("hide", false)] {
            methods.add_method(name, move |lua, this, player: Option<AnyUserData>| {
                let player = player.map(|ud| player_arg(&ud)).transpose()?;
                actions::act(lua, &this.ctx, |api| api.set_pickup_visible(this.id, player, visible))
            });
        }
    }
}

/// `object:id()`, `object:model()`, `object:position()`, `object:rotation()`, `object:is_moving()`, `object:movement()`,
/// `object:attachment()`,
/// `object:set_position(x, y, z)`, `object:set_rotation(rx, ry, rz)`, `object:move(x, y, z, duration_ms, rx?, ry?, rz?)`, `object:stop()`,
/// `object:attach(parent, x?, y?, z?, rx?, ry?, rz?)`, `object:detach()`; reads and actions are `nil, err` once gone.
/// The position and rotation are relative to the parent while attached.
pub(crate) struct LuaObject {
    pub id: ObjectId,
    pub ctx: SharedDispatch,
}

type ObjectMoveArgs = (f32, f32, f32, u32, Option<f32>, Option<f32>, Option<f32>);
type ObjectBoneArgs = (
    AnyUserData,
    String,
    Option<f32>,
    Option<f32>,
    Option<f32>,
    Option<f32>,
    Option<f32>,
    Option<f32>,
);
type ObjectAttachArgs = (
    AnyUserData,
    Option<f32>,
    Option<f32>,
    Option<f32>,
    Option<f32>,
    Option<f32>,
    Option<f32>,
);

impl UserData for LuaObject {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaObject>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("object:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("model", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.object_model(this.id))? {
                Some(model) => model.into_lua_multi(lua),
                None => (Value::Nil, format!("object {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("set_model", |lua, this, model: u16| {
            actions::act(lua, &this.ctx, |api| {
                api.set_object_model(this.id, model).map(|(_, v)| v)
            })
        });
        methods.add_method("position", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.object_pose(this.id))? {
                Some((pos, _)) => (pos[0], pos[1], pos[2]).into_lua_multi(lua),
                None => (Value::Nil, format!("object {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("rotation", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.object_pose(this.id))? {
                Some((_, rot)) => (rot[0], rot[1], rot[2]).into_lua_multi(lua),
                None => (Value::Nil, format!("object {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("is_moving", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.object_moving(this.id))? {
                Some(moving) => moving.into_lua_multi(lua),
                None => (Value::Nil, format!("object {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("movement", |lua, this, ()| {
            super::read_live(
                lua,
                &this.ctx,
                ("object", this.id.0),
                |api| api.object_movement(this.id),
                |m| m.map(MovementTable),
            )
        });
        methods.add_method("attachment", |lua, this, ()| {
            super::read_live(
                lua,
                &this.ctx,
                ("object", this.id.0),
                |api| api.object_attachment(this.id),
                |a| a.map(|a| AttachmentTable(a, this.ctx.clone())),
            )
        });
        methods.add_method("is_broken", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.object_broken(this.id))? {
                Some(broken) => broken.into_lua_multi(lua),
                None => (Value::Nil, format!("object {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("set_broken", |lua, this, args::Flag(on): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_object_broken(this.id, on).map(|(_, v)| v))
        });
        methods.add_method("has_collision", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.object_has_collision(this.id))? {
                Some(on) => on.into_lua_multi(lua),
                None => (Value::Nil, format!("object {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("set_collision", |lua, this, args::Flag(on): args::Flag| {
            actions::act(lua, &this.ctx, |api| {
                api.set_object_collision(this.id, on).map(|(_, v)| v)
            })
        });
        methods.add_method("scale", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.object_scale(this.id))? {
                Some(scale) => scale.into_lua_multi(lua),
                None => (Value::Nil, format!("object {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("set_scale", |lua, this, scale: f32| {
            actions::act(lua, &this.ctx, |api| {
                api.set_object_scale(this.id, scale).map(|(_, v)| v)
            })
        });
        methods.add_method("material", |lua, this, slot: u8| {
            match dispatch::read(&this.ctx, |api| api.object_material(this.id, slot))? {
                Some(Some(look)) => {
                    let t = lua.create_table()?;
                    t.set("color", look.color)?;
                    if let Some((model, model_slot)) = look.source {
                        t.set("model", model)?;
                        t.set("model_slot", model_slot)?;
                    }
                    t.into_lua_multi(lua)
                }
                Some(None) => Value::Nil.into_lua_multi(lua),
                None => (Value::Nil, format!("object {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("set_material", |lua, this, (slot, look): (u8, Option<Table>)| {
            let look = look.as_ref().map(args::parse_material_look).transpose()?;
            actions::act(lua, &this.ctx, |api| {
                api.set_object_material(this.id, slot, look).map(|(_, v)| v)
            })
        });
        methods.add_method(
            "set_texture",
            |lua, this, (texture, image): (String, Option<String>)| {
                super::set_entity_texture(lua, &this.ctx, EntityKey::Object(this.id.0), texture, image)
            },
        );
        methods.add_method("textures", |lua, this, ()| {
            super::entity_textures(
                lua,
                &this.ctx,
                EntityKey::Object(this.id.0),
                &format!("object {}", this.id.0),
            )
        });
        methods.add_method(
            "set_effect",
            |lua, this, (texture, effect): (String, Option<String>)| {
                super::set_entity_effect(lua, &this.ctx, EntityKey::Object(this.id.0), texture, effect)
            },
        );
        methods.add_method("effects", |lua, this, ()| {
            super::entity_effects(
                lua,
                &this.ctx,
                EntityKey::Object(this.id.0),
                &format!("object {}", this.id.0),
            )
        });
        methods.add_method("set_position", |lua, this, (x, y, z): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_object_position(this.id, [x, y, z]))
        });
        methods.add_method("set_rotation", |lua, this, (x, y, z): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_object_rotation(this.id, [x, y, z]))
        });
        methods.add_method("move", |lua, this, (x, y, z, ms, rx, ry, rz): ObjectMoveArgs| {
            let rot = match (rx, ry, rz) {
                (None, None, None) => None,
                _ => Some([rx.unwrap_or(0.0), ry.unwrap_or(0.0), rz.unwrap_or(0.0)]),
            };
            actions::act(lua, &this.ctx, |api| api.move_object(this.id, [x, y, z], rot, ms))
        });
        methods.add_method("stop", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.stop_object(this.id).map(|(_, v)| v))
        });
        methods.add_method(
            "attach",
            |lua, this, (parent, x, y, z, rx, ry, rz): ObjectAttachArgs| {
                let parent = object_parent_arg(&parent)?;
                let offset = [x.unwrap_or(0.0), y.unwrap_or(0.0), z.unwrap_or(0.0)];
                let rot = [rx.unwrap_or(0.0), ry.unwrap_or(0.0), rz.unwrap_or(0.0)];
                actions::act(lua, &this.ctx, |api| api.attach_object(this.id, parent, offset, rot))
            },
        );
        methods.add_method(
            "attach_bone",
            |lua, this, (player, bone, x, y, z, rx, ry, rz): ObjectBoneArgs| {
                let player = player_arg(&player)?;
                let bone = match args::bone_by_name(&bone) {
                    Ok(bone) => bone,
                    Err(msg) => return actions::fail(lua, &msg),
                };
                let offset = [x.unwrap_or(0.0), y.unwrap_or(0.0), z.unwrap_or(0.0)];
                let rot = [rx.unwrap_or(0.0), ry.unwrap_or(0.0), rz.unwrap_or(0.0)];
                actions::act(lua, &this.ctx, |api| {
                    api.attach_object(this.id, ObjectParentId::PlayerBone(player, bone), offset, rot)
                })
            },
        );
        methods.add_method("attach_in_place", |lua, this, parent: AnyUserData| {
            let parent = object_parent_arg(&parent)?;
            actions::act(lua, &this.ctx, |api| api.attach_object_in_place(this.id, parent))
        });
        methods.add_method("detach", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.detach_object(this.id).map(|(_, v)| v))
        });
    }
}

/// `object:movement()`: `{ x, y, z, rx, ry, rz, speed }`, where the movement ends and its speed in m/s.
struct MovementTable(ObjectMovement);

impl IntoLua for MovementTable {
    fn into_lua(self, lua: &Lua) -> mlua::Result<Value> {
        let ObjectMovement {
            target,
            rotation,
            speed,
        } = self.0;
        let t = lua.create_table()?;
        for (key, value) in ["x", "y", "z"].into_iter().zip(target) {
            t.set(key, value)?;
        }
        for (key, value) in ["rx", "ry", "rz"].into_iter().zip(rotation) {
            t.set(key, value)?;
        }
        t.set("speed", speed)?;
        Ok(Value::Table(t))
    }
}

/// `object:attachment()`: `{ parent, bone?, x, y, z, rx, ry, rz }`, the offset and rotation relative to the parent or bone.
struct AttachmentTable(ObjectAttachment, SharedDispatch);

impl IntoLua for AttachmentTable {
    fn into_lua(self, lua: &Lua) -> mlua::Result<Value> {
        let AttachmentTable(
            ObjectAttachment {
                parent,
                offset,
                rotation,
            },
            ctx,
        ) = self;
        let t = lua.create_table()?;
        match parent {
            ObjectParentId::Player(id) => t.set("parent", LuaPlayer::new(id, &ctx))?,
            ObjectParentId::PlayerBone(id, bone) => {
                t.set("parent", LuaPlayer::new(id, &ctx))?;
                t.set("bone", bone.name())?;
            }
            ObjectParentId::Vehicle(id) => t.set("parent", LuaVehicle { id, ctx })?,
            ObjectParentId::Object(id) => t.set("parent", LuaObject { id, ctx })?,
        }
        for (key, value) in ["x", "y", "z"].into_iter().zip(offset) {
            t.set(key, value)?;
        }
        for (key, value) in ["rx", "ry", "rz"].into_iter().zip(rotation) {
            t.set(key, value)?;
        }
        Ok(Value::Table(t))
    }
}

/// Extracts the `PickupId` out of a pickup handle argument.
pub(crate) fn pickup_arg(ud: &AnyUserData) -> mlua::Result<PickupId> {
    ud.borrow::<LuaPickup>()
        .map(|p| p.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a pickup handle".into()))
}

/// `actor:id()`, `actor:model()`, `actor:position()`, `actor:heading()`, `actor:animation()`,
/// `actor:set_model(model, variant = 1)`,
/// `actor:set_position(x, y, z)`, `actor:set_heading(degrees)`, `actor:apply_animation(spec)`,
/// `actor:clear_animations()`; reads and actions are `nil, err` once gone.
pub(crate) struct LuaActor {
    pub id: ActorId,
    pub ctx: SharedDispatch,
}

impl UserData for LuaActor {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaActor>().map(|a| a.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("actor:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("model", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor(this.id))? {
                Some(actor) => (actor.model, actor.variant).into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("position", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor(this.id))? {
                Some(actor) => (actor.pos[0], actor.pos[1], actor.pos[2]).into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("heading", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor(this.id))? {
                Some(actor) => actor.heading.into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("animation", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor_animation(this.id))? {
                Some(Some(a)) => {
                    let t = lua.create_table()?;
                    t.set("lib", args::str_field(&a.lib))?;
                    t.set("name", args::str_field(&a.name))?;
                    t.set("time_ms", a.params.time_ms)?;
                    t.set("looped", a.params.looped)?;
                    t.set("freeze", a.params.freeze)?;
                    Ok((Value::Table(t), Value::Nil))
                }
                Some(None) => Ok((Value::Nil, Value::Nil)),
                None => actions::fail(lua, &format!("actor {} not found", this.id.0)),
            }
        });
        methods.add_method("set_model", |lua, this, (model, variant): (u32, Option<u16>)| {
            actions::act(lua, &this.ctx, |api| {
                api.set_actor_model(this.id, model, variant.unwrap_or(1))
            })
        });
        methods.add_method("set_position", |lua, this, (x, y, z): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_actor_position(this.id, [x, y, z]))
        });
        methods.add_method("set_heading", |lua, this, heading: f32| {
            actions::act(lua, &this.ctx, |api| api.set_actor_heading(this.id, heading))
        });
        methods.add_method("apply_animation", |lua, this, t: Table| {
            let (lib, name, params) = args::parse_animation(&t)?;
            actions::act(lua, &this.ctx, |api| {
                api.apply_actor_animation(this.id, &lib, &name, params)
            })
        });
        methods.add_method("clear_animations", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.clear_actor_animations(this.id))
        });
        methods.add_method("health", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor_vitals(this.id))? {
                Some(v) => v.health.into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("armor", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor_vitals(this.id))? {
                Some(v) => v.armor.into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("is_dead", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor_vitals(this.id))? {
                Some(v) => v.dead.into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("set_health", |lua, this, health: f32| {
            actions::act(lua, &this.ctx, |api| api.set_actor_health(this.id, health))
        });
        methods.add_method("set_armor", |lua, this, armor: f32| {
            actions::act(lua, &this.ctx, |api| api.set_actor_armor(this.id, armor))
        });
        methods.add_method("respawn", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.respawn_actor(this.id))
        });
        methods.add_method("is_vulnerable", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor_combat(this.id))? {
                Some((vulnerable, _)) => vulnerable.into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("set_vulnerable", |lua, this, args::Flag(vulnerable): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_actor_vulnerable(this.id, vulnerable))
        });
        methods.add_method("is_firing", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor_combat(this.id))? {
                Some((_, firing)) => firing.into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("set_firing", |lua, this, args::Flag(firing): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_actor_firing(this.id, firing))
        });
        methods.add_method("weapon", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor_weapon(this.id))? {
                Some(weapon) => weapon.into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("set_weapon", |lua, this, weapon: u8| {
            actions::act(lua, &this.ctx, |api| api.set_actor_weapon(this.id, weapon))
        });
        methods.add_method("wear_clothes", |lua, this, item: String| {
            actions::act(lua, &this.ctx, |api| api.wear_actor_clothes(this.id, &item))
        });
        methods.add_method("remove_clothes", |lua, this, slot: String| {
            actions::act(lua, &this.ctx, |api| api.remove_actor_clothes(this.id, &slot))
        });
        methods.add_method(
            "set_texture",
            |lua, this, (texture, image): (String, Option<String>)| {
                super::set_entity_texture(lua, &this.ctx, EntityKey::Actor(this.id.0), texture, image)
            },
        );
        methods.add_method("replace_animation", |lua, this, args: (String, String, String)| {
            super::replace_animation(lua, &this.ctx, EntityKey::Actor(this.id.0), args)
        });
        methods.add_method(
            "restore_animation",
            |lua, this, args: (Option<String>, Option<String>)| {
                super::restore_animation(lua, &this.ctx, EntityKey::Actor(this.id.0), args)
            },
        );
        methods.add_method("replaced_animations", |lua, this, ()| {
            super::replaced_animations(
                lua,
                &this.ctx,
                EntityKey::Actor(this.id.0),
                &format!("actor {}", this.id.0),
            )
        });
        methods.add_method("textures", |lua, this, ()| {
            super::entity_textures(
                lua,
                &this.ctx,
                EntityKey::Actor(this.id.0),
                &format!("actor {}", this.id.0),
            )
        });
        methods.add_method(
            "set_effect",
            |lua, this, (texture, effect): (String, Option<String>)| {
                super::set_entity_effect(lua, &this.ctx, EntityKey::Actor(this.id.0), texture, effect)
            },
        );
        methods.add_method("effects", |lua, this, ()| {
            super::entity_effects(
                lua,
                &this.ctx,
                EntityKey::Actor(this.id.0),
                &format!("actor {}", this.id.0),
            )
        });
        methods.add_method("clothes", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor_clothes(this.id))? {
                Some(items) => {
                    let t = lua.create_table()?;
                    for (slot, item) in items {
                        t.set(slot, item)?;
                    }
                    (Value::Table(t), Value::Nil).into_lua_multi(lua)
                }
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        // aim_at(player) or aim_at(x, y, z).
        methods.add_method("aim_at", |lua, this, args: MultiValue| {
            let target = match args.front() {
                Some(Value::UserData(ud)) => ActorAimTarget::Player(player_arg(ud)?),
                _ => {
                    let (x, y, z): (f32, f32, f32) = mlua::FromLuaMulti::from_lua_multi(args, lua)?;
                    ActorAimTarget::Point([x, y, z])
                }
            };
            actions::act(lua, &this.ctx, |api| api.set_actor_aim(this.id, Some(target)))
        });
        methods.add_method("stop_aiming", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.set_actor_aim(this.id, None))
        });
        // A player handle, or x, y, z; nil for none; nil, err when the actor is gone.
        methods.add_method("aim_target", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor_aim(this.id))? {
                Some(Some(ActorAimTarget::Player(player))) => {
                    Value::UserData(lua.create_userdata(LuaPlayer::new(player, &this.ctx))?).into_lua_multi(lua)
                }
                Some(Some(ActorAimTarget::Point(p))) => (p[0], p[1], p[2]).into_lua_multi(lua),
                Some(None) => Value::Nil.into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method(
            "put_in_vehicle",
            |lua, this, (vehicle, seat): (AnyUserData, Option<u8>)| {
                let vehicle = vehicle_arg(&vehicle)?;
                actions::act(lua, &this.ctx, |api| {
                    api.put_actor_in_vehicle(this.id, vehicle, seat.unwrap_or(0))
                })
            },
        );
        methods.add_method("remove_from_vehicle", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.remove_actor_from_vehicle(this.id))
        });
        // The vehicle and seat it sits in: vehicle, seat; nil in none; nil, err when the actor is gone.
        methods.add_method("vehicle", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.actor_vehicle(this.id))? {
                Some(Some((vehicle, seat))) => (
                    Value::UserData(lua.create_userdata(LuaVehicle {
                        id: vehicle,
                        ctx: this.ctx.clone(),
                    })?),
                    Value::Integer(seat.into()),
                )
                    .into_lua_multi(lua),
                Some(None) => Value::Nil.into_lua_multi(lua),
                None => (Value::Nil, format!("actor {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
    }
}

/// `effect:id()`, `effect:name()`, `effect:position()` (the offset when attached), `effect:remaining_ms()` (nil for an
/// effect without a duration); reads are `nil, err` once it is gone.
pub(crate) struct LuaEffect {
    pub id: EffectId,
    pub ctx: SharedDispatch,
}

impl UserData for LuaEffect {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaEffect>().map(|e| e.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("effect:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("name", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.effect(this.id))? {
                Some(effect) => effect.kind.name().into_lua_multi(lua),
                None => (Value::Nil, format!("effect {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("position", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.effect(this.id))? {
                Some(effect) => (effect.pos[0], effect.pos[1], effect.pos[2]).into_lua_multi(lua),
                None => (Value::Nil, format!("effect {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("remaining_ms", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.effect(this.id))? {
                Some(effect) => effect.duration_ms.into_lua_multi(lua),
                None => (Value::Nil, format!("effect {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
    }
}

/// `sound:id()`, `sound:url()` / `sound:file()` (nil for the other source), `sound:volume()`, `sound:distance()`, `sound:position()` (the offset when attached),
/// `sound:attached_to()` (nil for a sound at a point); reads are `nil, err` once it is gone, also with its entity.
pub(crate) struct LuaSound {
    pub id: SoundId,
    pub ctx: SharedDispatch,
}

impl LuaSound {
    fn read<R: IntoLuaMulti>(
        &self,
        lua: &mlua::Lua,
        get: impl FnOnce(crate::sdk::SoundParams) -> R,
    ) -> mlua::Result<MultiValue> {
        match dispatch::read(&self.ctx, |api| api.sound(self.id))? {
            Some(sound) => get(sound).into_lua_multi(lua),
            None => (Value::Nil, format!("sound {} not found", self.id.0)).into_lua_multi(lua),
        }
    }
}

impl UserData for LuaSound {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaSound>().map(|s| s.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("sound:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("url", |lua, this, ()| {
            this.read(lua, |s| match s.source {
                StreamSource::Url(url) => Some(url),
                StreamSource::File { .. } => None,
            })
        });
        methods.add_method("file", |lua, this, ()| {
            this.read(lua, |s| match s.source {
                StreamSource::File { path, .. } => Some(path),
                StreamSource::Url(_) => None,
            })
        });
        methods.add_method("volume", |lua, this, ()| this.read(lua, |s| s.volume));
        methods.add_method("distance", |lua, this, ()| this.read(lua, |s| s.distance));
        methods.add_method("position", |lua, this, ()| {
            this.read(lua, |s| (s.pos[0], s.pos[1], s.pos[2]))
        });
        methods.add_method("attached_to", |lua, this, ()| {
            let Some(sound) = dispatch::read(&this.ctx, |api| api.sound(this.id))? else {
                return (Value::Nil, format!("sound {} not found", this.id.0)).into_lua_multi(lua);
            };
            let ctx = this.ctx.clone();
            match sound.attach {
                None => Value::Nil.into_lua_multi(lua),
                Some(SoundEntity::Player(id)) => LuaPlayer::new(crate::sdk::PlayerId(id), &ctx).into_lua_multi(lua),
                Some(SoundEntity::Vehicle(id)) => LuaVehicle {
                    id: crate::sdk::VehicleId(id),
                    ctx,
                }
                .into_lua_multi(lua),
                Some(SoundEntity::Object(id)) => LuaObject { id: ObjectId(id), ctx }.into_lua_multi(lua),
                Some(SoundEntity::Actor(id)) => LuaActor { id: ActorId(id), ctx }.into_lua_multi(lua),
            }
        });
    }
}

pub(crate) fn sound_arg(ud: &AnyUserData) -> mlua::Result<SoundId> {
    ud.borrow::<LuaSound>()
        .map(|s| s.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a sound handle".into()))
}

/// A player, vehicle, object or actor a sound follows.
pub(crate) fn sound_entity_arg(ud: &AnyUserData) -> mlua::Result<SoundEntity> {
    if let Ok(p) = player_arg(ud) {
        return Ok(SoundEntity::Player(p.0));
    }
    if let Ok(v) = vehicle_arg(ud) {
        return Ok(SoundEntity::Vehicle(v.0));
    }
    if let Ok(o) = object_arg(ud) {
        return Ok(SoundEntity::Object(o.0));
    }
    actor_arg(ud)
        .map(|a| SoundEntity::Actor(a.0))
        .map_err(|_| mlua::Error::RuntimeError("expected a player, vehicle, object or actor handle".into()))
}

pub(crate) fn effect_arg(ud: &AnyUserData) -> mlua::Result<EffectId> {
    ud.borrow::<LuaEffect>()
        .map(|e| e.id)
        .map_err(|_| mlua::Error::RuntimeError("expected an effect handle".into()))
}

/// `weapon:id()`, `weapon:weapon()`, `weapon:position()`, `weapon:rotation()`, `weapon:set_position(x, y, z)`,
/// `weapon:set_rotation(rx, ry, rz)`, `weapon:aim_at(player | vehicle | x, y, z)`, `weapon:stop_aiming()`,
/// `weapon:aim_target()`, `weapon:set_firing(on)`, `weapon:is_firing()`, `weapon:fire()`, `weapon:fire_interval()`,
/// `weapon:set_fire_interval(ms | nil)`; reads and actions are `nil, err` once gone.
pub(crate) struct LuaWorldWeapon {
    pub id: WorldWeaponId,
    pub ctx: SharedDispatch,
}

impl LuaWorldWeapon {
    fn gone(&self, lua: &mlua::Lua) -> mlua::Result<MultiValue> {
        (Value::Nil, format!("weapon {} not found", self.id.0)).into_lua_multi(lua)
    }
}

impl UserData for LuaWorldWeapon {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaWorldWeapon>()
                .map(|w| w.id == this.id)
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("weapon:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("weapon", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.world_weapon(this.id))? {
                Some(w) => w.weapon.into_lua_multi(lua),
                None => this.gone(lua),
            }
        });
        methods.add_method("position", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.world_weapon(this.id))? {
                Some(w) => (w.pos[0], w.pos[1], w.pos[2]).into_lua_multi(lua),
                None => this.gone(lua),
            }
        });
        methods.add_method("rotation", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.world_weapon(this.id))? {
                Some(w) => (w.rot[0], w.rot[1], w.rot[2]).into_lua_multi(lua),
                None => this.gone(lua),
            }
        });
        methods.add_method("set_position", |lua, this, (x, y, z): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_world_weapon_position(this.id, [x, y, z]))
        });
        methods.add_method("set_rotation", |lua, this, (rx, ry, rz): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| {
                api.set_world_weapon_rotation(this.id, [rx, ry, rz])
            })
        });
        // aim_at(player), aim_at(vehicle) or aim_at(x, y, z).
        methods.add_method("aim_at", |lua, this, args: MultiValue| {
            let target = match args.front() {
                Some(Value::UserData(ud)) => match (player_arg(ud), vehicle_arg(ud)) {
                    (Ok(player), _) => WorldWeaponAimTarget::Player(player),
                    (_, Ok(vehicle)) => WorldWeaponAimTarget::Vehicle(vehicle),
                    _ => {
                        return Err(mlua::Error::RuntimeError(
                            "expected a player, a vehicle or x, y, z".into(),
                        ));
                    }
                },
                _ => {
                    let (x, y, z): (f32, f32, f32) = mlua::FromLuaMulti::from_lua_multi(args, lua)?;
                    WorldWeaponAimTarget::Point([x, y, z])
                }
            };
            actions::act(lua, &this.ctx, |api| api.set_world_weapon_aim(this.id, Some(target)))
        });
        methods.add_method("stop_aiming", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.set_world_weapon_aim(this.id, None))
        });
        // A player or vehicle handle, or x, y, z; nil for none; nil, err when the weapon is gone.
        methods.add_method("aim_target", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.world_weapon(this.id))? {
                Some(w) => match w.aim {
                    Some(WorldWeaponAimTarget::Player(player)) => {
                        Value::UserData(lua.create_userdata(LuaPlayer::new(player, &this.ctx))?).into_lua_multi(lua)
                    }
                    Some(WorldWeaponAimTarget::Vehicle(vehicle)) => {
                        Value::UserData(lua.create_userdata(LuaVehicle {
                            id: vehicle,
                            ctx: this.ctx.clone(),
                        })?)
                        .into_lua_multi(lua)
                    }
                    Some(WorldWeaponAimTarget::Point(p)) => (p[0], p[1], p[2]).into_lua_multi(lua),
                    None => Value::Nil.into_lua_multi(lua),
                },
                None => this.gone(lua),
            }
        });
        methods.add_method("set_firing", |lua, this, args::Flag(firing): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_world_weapon_firing(this.id, firing))
        });
        methods.add_method("is_firing", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.world_weapon(this.id))? {
                Some(w) => w.firing.into_lua_multi(lua),
                None => this.gone(lua),
            }
        });
        methods.add_method("fire", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.fire_world_weapon(this.id))
        });
        methods.add_method("fire_interval", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.world_weapon(this.id))? {
                Some(w) => w.interval_ms.into_lua_multi(lua),
                None => this.gone(lua),
            }
        });
        methods.add_method("set_fire_interval", |lua, this, ms: Option<u32>| {
            actions::act(lua, &this.ctx, |api| api.set_world_weapon_interval(this.id, ms))
        });
    }
}

pub(crate) fn world_weapon_arg(ud: &AnyUserData) -> mlua::Result<WorldWeaponId> {
    ud.borrow::<LuaWorldWeapon>()
        .map(|w| w.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a weapon handle".into()))
}

pub(crate) fn actor_arg(ud: &AnyUserData) -> mlua::Result<ActorId> {
    ud.borrow::<LuaActor>()
        .map(|a| a.id)
        .map_err(|_| mlua::Error::RuntimeError("expected an actor handle".into()))
}

pub(crate) fn object_arg(ud: &AnyUserData) -> mlua::Result<ObjectId> {
    ud.borrow::<LuaObject>()
        .map(|o| o.id)
        .map_err(|_| mlua::Error::RuntimeError("expected an object handle".into()))
}

/// A player, vehicle or object handle as what an object follows.
pub(crate) fn object_parent_arg(ud: &AnyUserData) -> mlua::Result<ObjectParentId> {
    if let Ok(p) = player_arg(ud) {
        return Ok(ObjectParentId::Player(p));
    }
    if let Ok(v) = vehicle_arg(ud) {
        return Ok(ObjectParentId::Vehicle(v));
    }
    object_arg(ud)
        .map(ObjectParentId::Object)
        .map_err(|_| mlua::Error::RuntimeError("expected a player, vehicle or object handle".into()))
}
