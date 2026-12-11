//! Handles of labels, blips, objective markers, world markers, gang zones, building removals, checkpoints and colshapes.

use mlua::{AnyUserData, MetaMethod, Table, UserData, UserDataMethods, Value};

use crate::resource::actions;
use crate::resource::args;
use crate::resource::dispatch::{self, SharedDispatch};
use crate::sdk::{
    BlipId, BuildingRemovalId, CheckpointId, ColshapeId, GangZoneId, LabelId, MarkerId, SeaLevelId, WorldGravityId,
    WorldMarkerId, WorldMarkerParams,
};

use super::players::{LuaPlayer, player_arg};
use super::vehicles::LuaVehicle;

/// `label:id()`, `label:set_text(text)`, `label:set_color(rgb)`, `label:set_position(x, y, z)`; `nil, err` once gone.
pub(crate) struct LuaLabel {
    pub id: LabelId,
    pub ctx: SharedDispatch,
}

impl UserData for LuaLabel {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaLabel>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("label:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("set_text", |lua, this, text: String| {
            actions::act(lua, &this.ctx, |api| api.set_label_text(this.id, &text))
        });
        methods.add_method("set_color", |lua, this, color: u32| {
            actions::act(lua, &this.ctx, |api| api.set_label_color(this.id, color))
        });
        methods.add_method("set_position", |lua, this, (x, y, z): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_label_position(this.id, [x, y, z]))
        });
    }
}

/// `removal:id()`. Destroyed by `dlmp.restore_buildings`.
pub(crate) struct LuaBuildingRemoval {
    pub id: BuildingRemovalId,
}

impl UserData for LuaBuildingRemoval {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaBuildingRemoval>()
                .map(|o| o.id == this.id)
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("building_removal:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
    }
}

/// `blip:id()`, `blip:set_color(rgb)`, `blip:set_position(x, y, z)`, `blip:set_size(size)`, `blip:set_pulse(on)`,
/// `blip:set_short_range(on)`, `blip:set_draw_distance(meters?)`; `nil, err` once gone.
pub(crate) struct LuaBlip {
    pub id: BlipId,
    pub ctx: SharedDispatch,
}

impl UserData for LuaBlip {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaBlip>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("blip:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("set_color", |lua, this, color: u32| {
            actions::act(lua, &this.ctx, |api| api.set_blip_color(this.id, color))
        });
        methods.add_method("set_position", |lua, this, (x, y, z): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_blip_position(this.id, [x, y, z]))
        });
        methods.add_method("set_size", |lua, this, size: f32| {
            actions::act(lua, &this.ctx, |api| api.set_blip_size(this.id, size))
        });
        methods.add_method("set_pulse", |lua, this, pulse: bool| {
            actions::act(lua, &this.ctx, |api| api.set_blip_pulse(this.id, pulse))
        });
        methods.add_method("set_short_range", |lua, this, short_range: bool| {
            actions::act(lua, &this.ctx, |api| api.set_blip_short_range(this.id, short_range))
        });
        methods.add_method("set_draw_distance", |lua, this, draw_distance: Option<f32>| {
            actions::act(lua, &this.ctx, |api| api.set_blip_draw_distance(this.id, draw_distance))
        });
    }
}

/// `objective_marker:id()`, `:set_text(text)`, `:set_color(rgb?)`, `:set_position(x, y, z)`; `nil, err` once gone.
pub(crate) struct LuaMarker {
    pub id: MarkerId,
    pub ctx: SharedDispatch,
}

impl UserData for LuaMarker {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaMarker>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("objective_marker:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("set_text", |lua, this, text: String| {
            actions::act(lua, &this.ctx, |api| api.set_marker_text(this.id, &text))
        });
        methods.add_method("set_color", |lua, this, color: Option<u32>| {
            actions::act(lua, &this.ctx, |api| api.set_marker_color(this.id, color))
        });
        methods.add_method("set_position", |lua, this, (x, y, z): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_marker_position(this.id, [x, y, z]))
        });
    }
}

/// `zone:id()`, `zone:set_area(min_x, min_y, max_x, max_y)`, `zone:set_color(rgb, alpha?)`, `zone:flash(rgb)`,
/// `zone:stop_flash()`, `zone:show(player?)`, `zone:hide(player?)`; `nil, err` once gone.
pub(crate) struct LuaGangZone {
    pub id: GangZoneId,
    pub ctx: SharedDispatch,
}

impl LuaGangZone {
    pub(super) fn set_visible(
        &self,
        lua: &mlua::Lua,
        player: Option<AnyUserData>,
        visible: bool,
    ) -> mlua::Result<actions::LuaPair> {
        let player = player.map(|ud| player_arg(&ud)).transpose()?;
        actions::act(lua, &self.ctx, |api| {
            api.set_gang_zone_visible(self.id, player, visible)
        })
    }
}

impl UserData for LuaGangZone {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaGangZone>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("gang_zone:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method(
            "set_area",
            |lua, this, (min_x, min_y, max_x, max_y): (f32, f32, f32, f32)| {
                actions::act(lua, &this.ctx, |api| {
                    api.set_gang_zone_area(this.id, [min_x, min_y], [max_x, max_y])
                })
            },
        );
        methods.add_method("set_color", |lua, this, (color, alpha): (u32, Option<u8>)| {
            actions::act(lua, &this.ctx, |api| api.set_gang_zone_color(this.id, color, alpha))
        });
        methods.add_method("flash", |lua, this, color: u32| {
            actions::act(lua, &this.ctx, |api| api.set_gang_zone_flash(this.id, Some(color)))
        });
        methods.add_method("stop_flash", |lua, this, ()| {
            actions::act(lua, &this.ctx, |api| api.set_gang_zone_flash(this.id, None))
        });
        methods.add_method("show", |lua, this, player: Option<AnyUserData>| {
            this.set_visible(lua, player, true)
        });
        methods.add_method("hide", |lua, this, player: Option<AnyUserData>| {
            this.set_visible(lua, player, false)
        });
    }
}

/// `checkpoint:id()`, `checkpoint:is_inside()`, `checkpoint:player()`; reads are `nil, err` once gone.
pub(crate) struct LuaCheckpoint {
    pub id: CheckpointId,
    pub ctx: SharedDispatch,
}

impl UserData for LuaCheckpoint {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaCheckpoint>()
                .map(|o| o.id == this.id)
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("checkpoint:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("is_inside", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("checkpoint", this.id.0), |api| {
                api.checkpoint_inside(this.id)
            })
        });
        methods.add_method("player", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.checkpoint_player(this.id))? {
                Some(id) => Ok((
                    Value::UserData(lua.create_userdata(LuaPlayer::new(id, &this.ctx))?),
                    Value::Nil,
                )),
                None => actions::fail(lua, &format!("checkpoint {} not found", this.id.0)),
            }
        });
    }
}

/// `world_marker:id()`, `:kind()`, `:players()`, `:set_position(x, y, z)`, `:set_size(size)`, `:set_color(rgb, alpha?)`,
/// `:set_target(x, y, z)`; reads and writes are `nil, err` once gone.
pub(crate) struct LuaWorldMarker {
    pub id: WorldMarkerId,
    pub ctx: SharedDispatch,
}

impl LuaWorldMarker {
    fn edit(&self, lua: &mlua::Lua, edit: impl FnOnce(&mut WorldMarkerParams)) -> mlua::Result<(Value, Value)> {
        actions::act(lua, &self.ctx, |api| api.edit_world_marker(self.id, edit))
    }
}

impl UserData for LuaWorldMarker {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaWorldMarker>()
                .map(|o| o.id == this.id)
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("world_marker:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("kind", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.world_marker(this.id))? {
                Some(m) => Ok((
                    Value::String(lua.create_string(args::world_marker_kind_name(m.kind))?),
                    Value::Nil,
                )),
                None => actions::fail(lua, &format!("world marker {} not found", this.id.0)),
            }
        });
        methods.add_method("players", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.world_marker_players(this.id))? {
                Some(ids) => {
                    let t = lua.create_table()?;
                    for (i, id) in ids.into_iter().enumerate() {
                        t.set(i + 1, LuaPlayer::new(id, &this.ctx))?;
                    }
                    Ok((Value::Table(t), Value::Nil))
                }
                None => actions::fail(lua, &format!("world marker {} not found", this.id.0)),
            }
        });
        methods.add_method("set_position", |lua, this, (x, y, z): (f32, f32, f32)| {
            this.edit(lua, |m| m.pos = [x, y, z])
        });
        methods.add_method("set_size", |lua, this, size: f32| this.edit(lua, |m| m.size = size));
        methods.add_method("set_color", |lua, this, (color, alpha): (u32, Option<u8>)| {
            this.edit(lua, |m| {
                m.color = color;
                if let Some(alpha) = alpha {
                    m.alpha = alpha;
                }
            })
        });
        methods.add_method("set_target", |lua, this, (x, y, z): (f32, f32, f32)| {
            this.edit(lua, |m| m.target = [x, y, z])
        });
    }
}

/// `colshape:id()`, `colshape:players()`, `colshape:vehicles()`, `colshape:form()`, `colshape:set_form(form)`,
/// `colshape:show(player)`, `colshape:hide(player)`; reads and writes are `nil, err` once gone.
pub(crate) struct LuaColshape {
    pub id: ColshapeId,
    pub ctx: SharedDispatch,
}

impl UserData for LuaColshape {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaColshape>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("colshape:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("players", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.colshape_players(this.id))? {
                Some(ids) => {
                    let t = lua.create_table()?;
                    for (i, id) in ids.into_iter().enumerate() {
                        t.set(i + 1, LuaPlayer::new(id, &this.ctx))?;
                    }
                    Ok((Value::Table(t), Value::Nil))
                }
                None => actions::fail(lua, &format!("colshape {} not found", this.id.0)),
            }
        });
        methods.add_method("vehicles", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.colshape_vehicles(this.id))? {
                Some(ids) => {
                    let t = lua.create_table()?;
                    for (i, id) in ids.into_iter().enumerate() {
                        t.set(
                            i + 1,
                            LuaVehicle {
                                id,
                                ctx: this.ctx.clone(),
                            },
                        )?;
                    }
                    Ok((Value::Table(t), Value::Nil))
                }
                None => actions::fail(lua, &format!("colshape {} not found", this.id.0)),
            }
        });
        methods.add_method("form", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.colshape_form(this.id))? {
                Some(form) => Ok((Value::Table(args::colshape_form_table(lua, form)?), Value::Nil)),
                None => actions::fail(lua, &format!("colshape {} not found", this.id.0)),
            }
        });
        methods.add_method("set_form", |lua, this, t: Table| {
            let form = args::parse_colshape_form(&t)?;
            actions::act(lua, &this.ctx, |api| api.set_colshape_form(this.id, form))
        });
        for (name, visible) in [("show", true), ("hide", false)] {
            methods.add_method(name, move |lua, this, player: AnyUserData| {
                let player = player_arg(&player)?;
                actions::act(lua, &this.ctx, |api| api.set_colshape_visible(this.id, player, visible))
            });
        }
    }
}

pub(crate) fn label_arg(ud: &AnyUserData) -> mlua::Result<LabelId> {
    ud.borrow::<LuaLabel>()
        .map(|l| l.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a label handle".into()))
}

pub(crate) fn blip_arg(ud: &AnyUserData) -> mlua::Result<BlipId> {
    ud.borrow::<LuaBlip>()
        .map(|b| b.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a blip handle".into()))
}

pub(crate) fn marker_arg(ud: &AnyUserData) -> mlua::Result<MarkerId> {
    ud.borrow::<LuaMarker>()
        .map(|m| m.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a marker handle".into()))
}

pub(crate) fn gang_zone_arg(ud: &AnyUserData) -> mlua::Result<GangZoneId> {
    ud.borrow::<LuaGangZone>()
        .map(|z| z.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a gang zone handle".into()))
}

/// `sea_level:id()`. Destroyed by `dlmp.reset_sea_level`.
pub(crate) struct LuaSeaLevel {
    pub id: SeaLevelId,
}

impl UserData for LuaSeaLevel {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaSeaLevel>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("sea_level:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
    }
}

pub(crate) fn sea_level_arg(ud: &AnyUserData) -> mlua::Result<SeaLevelId> {
    ud.borrow::<LuaSeaLevel>()
        .map(|s| s.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a sea level handle".into()))
}

/// `world_gravity:id()`. Destroyed by `dlmp.reset_world_gravity`.
pub(crate) struct LuaWorldGravity {
    pub id: WorldGravityId,
}

impl UserData for LuaWorldGravity {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaWorldGravity>()
                .map(|o| o.id == this.id)
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("world_gravity:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
    }
}

pub(crate) fn world_gravity_arg(ud: &AnyUserData) -> mlua::Result<WorldGravityId> {
    ud.borrow::<LuaWorldGravity>()
        .map(|g| g.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a world gravity handle".into()))
}

pub(crate) fn building_removal_arg(ud: &AnyUserData) -> mlua::Result<BuildingRemovalId> {
    ud.borrow::<LuaBuildingRemoval>()
        .map(|r| r.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a building removal handle".into()))
}

pub(crate) fn world_marker_arg(ud: &AnyUserData) -> mlua::Result<WorldMarkerId> {
    ud.borrow::<LuaWorldMarker>()
        .map(|m| m.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a world marker handle".into()))
}

pub(crate) fn checkpoint_arg(ud: &AnyUserData) -> mlua::Result<CheckpointId> {
    ud.borrow::<LuaCheckpoint>()
        .map(|c| c.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a checkpoint handle".into()))
}

pub(crate) fn colshape_arg(ud: &AnyUserData) -> mlua::Result<ColshapeId> {
    ud.borrow::<LuaColshape>()
        .map(|c| c.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a colshape handle".into()))
}
