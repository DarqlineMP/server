//! Handles of labels, blips, objective markers, world markers, gang zones, building removals, checkpoints and colshapes.

use mlua::{AnyUserData, IntoLua, IntoLuaMulti, Lua, MetaMethod, MultiValue, Table, UserData, UserDataMethods, Value};

use crate::resource::actions;
use crate::resource::args;
use crate::resource::dispatch::{self, SharedDispatch};
use crate::sdk::{
    Attach, BlipId, BlipParams, BuildingRemovalId, CheckpointId, ColshapeId, GangZoneId, GangZoneView, LabelId,
    LabelParams, MarkerId, MarkerParams, PlayerId, SeaLevelId, TrafficLightsId, VehicleId, WorldCeilingsId,
    WorldGameSpeedId, WorldGravityId, WorldMarkerId, WorldMarkerParams, WorldPropertiesId,
};

use super::players::{LuaPlayer, player_arg};
use super::read_live;
use super::vehicles::LuaVehicle;

/// The handle of the player or vehicle a label, blip or objective marker follows; nil for one at a point.
struct AttachedTo(Attach, SharedDispatch);

impl IntoLua for AttachedTo {
    fn into_lua(self, lua: &Lua) -> mlua::Result<Value> {
        match self.0 {
            Attach::None => Ok(Value::Nil),
            Attach::Player(id) => LuaPlayer::new(PlayerId(id), &self.1).into_lua(lua),
            Attach::Vehicle(id) => LuaVehicle {
                id: VehicleId(id),
                ctx: self.1,
            }
            .into_lua(lua),
        }
    }
}

/// The point of a blip or objective marker, or `nil, err` for an attached one, which follows its entity.
fn point_of(lua: &Lua, (kind, attach, pos): (&str, Attach, [f32; 3])) -> mlua::Result<MultiValue> {
    if attach == Attach::None {
        (pos[0], pos[1], pos[2]).into_lua_multi(lua)
    } else {
        (Value::Nil, format!("an attached {kind} follows its entity")).into_lua_multi(lua)
    }
}

/// `label:id()`, `label:text()`, `label:color()`, `label:position()` (the offset when attached), `label:attached_to()`,
/// `label:set_text(text)`, `label:set_color(rgb)`, `label:set_position(x, y, z)`; `nil, err` once gone.
pub(crate) struct LuaLabel {
    pub id: LabelId,
    pub ctx: SharedDispatch,
}

impl LuaLabel {
    fn read<R: IntoLuaMulti>(&self, lua: &Lua, get: impl FnOnce(LabelParams) -> R) -> mlua::Result<MultiValue> {
        read_live(lua, &self.ctx, ("label", self.id.0), |api| api.label(self.id), get)
    }
}

impl UserData for LuaLabel {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaLabel>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("label:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("text", |lua, this, ()| this.read(lua, |l| l.text));
        methods.add_method("color", |lua, this, ()| this.read(lua, |l| l.color));
        methods.add_method("position", |lua, this, ()| {
            this.read(lua, |l| (l.pos[0], l.pos[1], l.pos[2]))
        });
        methods.add_method("attached_to", |lua, this, ()| {
            this.read(lua, |l| AttachedTo(l.attach, this.ctx.clone()))
        });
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

/// `blip:id()`, `blip:color()`, `blip:position()`, `blip:size()`, `blip:is_pulsing()`, `blip:is_short_range()`,
/// `blip:draw_distance()`, `blip:attached_to()`, `blip:set_color(rgb)`, `blip:set_position(x, y, z)`, `blip:set_size(size)`,
/// `blip:set_pulse(on)`, `blip:set_short_range(on)`, `blip:set_draw_distance(meters?)`; `nil, err` once gone.
pub(crate) struct LuaBlip {
    pub id: BlipId,
    pub ctx: SharedDispatch,
}

impl LuaBlip {
    fn read<R: IntoLuaMulti>(&self, lua: &Lua, get: impl FnOnce(BlipParams) -> R) -> mlua::Result<MultiValue> {
        read_live(lua, &self.ctx, ("blip", self.id.0), |api| api.blip(self.id), get)
    }
}

impl UserData for LuaBlip {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaBlip>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("blip:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("color", |lua, this, ()| this.read(lua, |b| b.color));
        methods.add_method("position", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.blip(this.id))? {
                Some(b) => point_of(lua, ("blip", b.attach, b.pos)),
                None => (Value::Nil, format!("blip {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("size", |lua, this, ()| this.read(lua, |b| b.size));
        methods.add_method("is_pulsing", |lua, this, ()| this.read(lua, |b| b.pulse));
        methods.add_method("is_short_range", |lua, this, ()| this.read(lua, |b| b.short_range));
        methods.add_method("draw_distance", |lua, this, ()| this.read(lua, |b| b.draw_distance));
        methods.add_method("attached_to", |lua, this, ()| {
            this.read(lua, |b| AttachedTo(b.attach, this.ctx.clone()))
        });
        methods.add_method("set_color", |lua, this, color: u32| {
            actions::act(lua, &this.ctx, |api| api.set_blip_color(this.id, color))
        });
        methods.add_method("set_position", |lua, this, (x, y, z): (f32, f32, f32)| {
            actions::act(lua, &this.ctx, |api| api.set_blip_position(this.id, [x, y, z]))
        });
        methods.add_method("set_size", |lua, this, size: f32| {
            actions::act(lua, &this.ctx, |api| api.set_blip_size(this.id, size))
        });
        methods.add_method("set_pulse", |lua, this, args::Flag(pulse): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_blip_pulse(this.id, pulse))
        });
        methods.add_method("set_short_range", |lua, this, args::Flag(short_range): args::Flag| {
            actions::act(lua, &this.ctx, |api| api.set_blip_short_range(this.id, short_range))
        });
        methods.add_method("set_draw_distance", |lua, this, draw_distance: Option<f32>| {
            actions::act(lua, &this.ctx, |api| api.set_blip_draw_distance(this.id, draw_distance))
        });
    }
}

/// `objective_marker:id()`, `:text()`, `:color()`, `:position()`, `:attached_to()`, `:set_text(text)`, `:set_color(rgb?)`,
/// `:set_position(x, y, z)`; `nil, err` once gone.
pub(crate) struct LuaMarker {
    pub id: MarkerId,
    pub ctx: SharedDispatch,
}

impl LuaMarker {
    fn read<R: IntoLuaMulti>(&self, lua: &Lua, get: impl FnOnce(MarkerParams) -> R) -> mlua::Result<MultiValue> {
        read_live(
            lua,
            &self.ctx,
            ("objective marker", self.id.0),
            |api| api.marker(self.id),
            get,
        )
    }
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
        methods.add_method("text", |lua, this, ()| this.read(lua, |m| m.text));
        methods.add_method("color", |lua, this, ()| this.read(lua, |m| m.color));
        methods.add_method("position", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.marker(this.id))? {
                Some(m) => point_of(lua, ("marker", m.attach, m.pos)),
                None => (Value::Nil, format!("objective marker {} not found", this.id.0)).into_lua_multi(lua),
            }
        });
        methods.add_method("attached_to", |lua, this, ()| {
            this.read(lua, |m| AttachedTo(m.attach, this.ctx.clone()))
        });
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

/// `zone:id()`, `zone:area()`, `zone:color()`, `zone:flash_color()`, `zone:is_shown_to(player)`,
/// `zone:set_area(min_x, min_y, max_x, max_y)`, `zone:set_color(rgb, alpha?)`, `zone:flash(rgb)`, `zone:stop_flash()`,
/// `zone:show(player?)`, `zone:hide(player?)`; `nil, err` once gone.
pub(crate) struct LuaGangZone {
    pub id: GangZoneId,
    pub ctx: SharedDispatch,
}

impl LuaGangZone {
    fn read<R: IntoLuaMulti>(&self, lua: &Lua, get: impl FnOnce(GangZoneView) -> R) -> mlua::Result<MultiValue> {
        read_live(
            lua,
            &self.ctx,
            ("gang zone", self.id.0),
            |api| api.gang_zone(self.id),
            get,
        )
    }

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
        methods.add_method("area", |lua, this, ()| {
            this.read(lua, |z| (z.min[0], z.min[1], z.max[0], z.max[1]))
        });
        methods.add_method("color", |lua, this, ()| this.read(lua, |z| (z.color, z.alpha)));
        methods.add_method("flash_color", |lua, this, ()| this.read(lua, |z| z.flash_color));
        methods.add_method("is_shown_to", |lua, this, player: AnyUserData| {
            let player = player_arg(&player)?;
            match dispatch::read(&this.ctx, |api| api.gang_zone_shown(this.id, player))? {
                Ok(shown) => shown.into_lua_multi(lua),
                Err(e) => (Value::Nil, e.to_string()).into_lua_multi(lua),
            }
        });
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

/// `world_marker:id()`, `:kind()`, `:players()`, `:position()`, `:size()`, `:color()`, `:target()`, `:set_position(x, y, z)`,
/// `:set_size(size)`, `:set_color(rgb, alpha?)`, `:set_target(x, y, z)`; reads and writes are `nil, err` once gone.
pub(crate) struct LuaWorldMarker {
    pub id: WorldMarkerId,
    pub ctx: SharedDispatch,
}

impl LuaWorldMarker {
    fn read<R: IntoLuaMulti>(&self, lua: &Lua, get: impl FnOnce(WorldMarkerParams) -> R) -> mlua::Result<MultiValue> {
        read_live(
            lua,
            &self.ctx,
            ("world marker", self.id.0),
            |api| api.world_marker(self.id),
            get,
        )
    }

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
        methods.add_method("position", |lua, this, ()| {
            this.read(lua, |m| (m.pos[0], m.pos[1], m.pos[2]))
        });
        methods.add_method("size", |lua, this, ()| this.read(lua, |m| m.size));
        methods.add_method("color", |lua, this, ()| this.read(lua, |m| (m.color, m.alpha)));
        methods.add_method("target", |lua, this, ()| {
            this.read(lua, |m| (m.target[0], m.target[1], m.target[2]))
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
                Some(form) => Ok((Value::Table(args::colshape_form_table(lua, &form)?), Value::Nil)),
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

/// `world_properties:id()`. Destroyed by `dlmp.reset_world_properties`.
pub(crate) struct LuaWorldProperties {
    pub id: WorldPropertiesId,
}

impl UserData for LuaWorldProperties {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaWorldProperties>()
                .map(|o| o.id == this.id)
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("world_properties:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
    }
}

pub(crate) fn world_properties_arg(ud: &AnyUserData) -> mlua::Result<WorldPropertiesId> {
    ud.borrow::<LuaWorldProperties>()
        .map(|p| p.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a world properties handle".into()))
}

/// `world_ceilings:id()`. Destroyed by `dlmp.reset_world_ceilings`.
pub(crate) struct LuaWorldCeilings {
    pub id: WorldCeilingsId,
}

impl UserData for LuaWorldCeilings {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaWorldCeilings>()
                .map(|o| o.id == this.id)
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("world_ceilings:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
    }
}

pub(crate) fn world_ceilings_arg(ud: &AnyUserData) -> mlua::Result<WorldCeilingsId> {
    ud.borrow::<LuaWorldCeilings>()
        .map(|c| c.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a world ceilings handle".into()))
}

/// `world_game_speed:id()`. Destroyed by `dlmp.reset_world_game_speed`.
pub(crate) struct LuaWorldGameSpeed {
    pub id: WorldGameSpeedId,
}

impl UserData for LuaWorldGameSpeed {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaWorldGameSpeed>()
                .map(|o| o.id == this.id)
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("world_game_speed:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
    }
}

pub(crate) fn world_game_speed_arg(ud: &AnyUserData) -> mlua::Result<WorldGameSpeedId> {
    ud.borrow::<LuaWorldGameSpeed>()
        .map(|g| g.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a world game speed handle".into()))
}

/// `traffic_lights:id()`. Destroyed by `dlmp.reset_traffic_lights`.
pub(crate) struct LuaTrafficLights {
    pub id: TrafficLightsId,
}

impl UserData for LuaTrafficLights {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other
                .borrow::<LuaTrafficLights>()
                .map(|o| o.id == this.id)
                .unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("traffic_lights:{}", this.id.0))
        });
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
    }
}

pub(crate) fn traffic_lights_arg(ud: &AnyUserData) -> mlua::Result<TrafficLightsId> {
    ud.borrow::<LuaTrafficLights>()
        .map(|l| l.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a traffic lights handle".into()))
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
