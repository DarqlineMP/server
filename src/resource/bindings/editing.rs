//! `dlmp` bindings: map documents (`dlmp.read_map`, `save_map`, `list_maps`, `load_map` and the `Map` handle) and
//! edit sessions.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use mlua::{AnyUserData, IntoLuaMulti, Lua, MultiValue, Table, UserData, UserDataMethods, Value};

use crate::maps::{self, CHECKPOINT_KINDS, MapCheckpoint, MapDocument, MapObject, MapPickup, MapPoint, MapVehicle};
use crate::sdk::{
    BlipId, BuildingRemovalId, CheckpointId, CheckpointParams, ColshapeId, EffectId, GangZoneId, LabelId, MarkerId,
    ObjectId, PickupId, VehicleId, WorldScope,
};

use crate::resource::ResourceId;
use crate::resource::actions::{self, fail};
use crate::resource::args;
use crate::resource::dispatch::{self, SharedDispatch};
use crate::resource::handles;
use crate::resource::handles::{
    LuaBlip, LuaBuildingRemoval, LuaCheckpoint, LuaColshape, LuaEffect, LuaGangZone, LuaLabel, LuaMarker, LuaObject,
    LuaPickup, LuaVehicle,
};
use crate::resource::ownership::Owned;
use crate::resource::registry::SharedRegistries;

use super::scenario;

// Well past what a valid document nests: only stops a table that contains itself.
const MAX_DEPTH: u32 = 16;
// An empty list and an empty table are the same to Lua: this tells them apart on the way back to the file.
const EMPTY_ARRAY_MARK: &str = "__dlmp_empty_array";

fn toml_to_lua(lua: &Lua, value: &toml::Value) -> mlua::Result<Value> {
    Ok(match value {
        toml::Value::String(s) => Value::String(lua.create_string(s)?),
        toml::Value::Integer(v) => Value::Integer(*v),
        toml::Value::Float(v) => Value::Number(*v),
        toml::Value::Boolean(v) => Value::Boolean(*v),
        toml::Value::Datetime(v) => Value::String(lua.create_string(v.to_string())?),
        toml::Value::Array(list) => {
            let t = lua.create_table()?;
            for (i, item) in list.iter().enumerate() {
                t.raw_set(i + 1, toml_to_lua(lua, item)?)?;
            }
            if list.is_empty() {
                let mark = lua.create_table()?;
                mark.raw_set(EMPTY_ARRAY_MARK, true)?;
                t.set_metatable(Some(mark))?;
            }
            Value::Table(t)
        }
        toml::Value::Table(table) => Value::Table(table_to_lua(lua, table)?),
    })
}

fn table_to_lua(lua: &Lua, table: &toml::Table) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    for (key, value) in table {
        t.raw_set(key.as_str(), toml_to_lua(lua, value)?)?;
    }
    Ok(t)
}

fn lua_to_toml(value: Value, depth: u32) -> Result<toml::Value, String> {
    if depth > MAX_DEPTH {
        return Err("the document nests too deep".to_string());
    }
    match value {
        Value::Boolean(v) => Ok(toml::Value::Boolean(v)),
        Value::Integer(v) => Ok(toml::Value::Integer(v)),
        Value::Number(v) if v.is_finite() => Ok(toml::Value::Float(v)),
        Value::Number(_) => Err("the document holds a number that is not finite".to_string()),
        Value::String(s) => s
            .to_str()
            .map(|s| toml::Value::String(s.to_string()))
            .map_err(|_| "the document holds text that is not UTF-8".to_string()),
        Value::Table(t) => {
            let len = t.raw_len();
            let pairs = t
                .pairs::<Value, Value>()
                .collect::<mlua::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?;
            let marked = t
                .metatable()
                .is_some_and(|mark| mark.raw_get::<bool>(EMPTY_ARRAY_MARK).unwrap_or(false));
            if pairs.is_empty() && marked {
                return Ok(toml::Value::Array(Vec::new()));
            }
            if len > 0 && pairs.len() == len {
                let mut list = Vec::with_capacity(len);
                for i in 1..=len {
                    let item = t.raw_get::<Value>(i).map_err(|e| e.to_string())?;
                    list.push(lua_to_toml(item, depth + 1)?);
                }
                return Ok(toml::Value::Array(list));
            }
            let mut table = toml::Table::new();
            for (key, item) in pairs {
                let Value::String(key) = key else {
                    return Err("a table of the document mixes list items and names".to_string());
                };
                let key = key
                    .to_str()
                    .map_err(|_| "the document holds a name that is not UTF-8".to_string())?
                    .to_string();
                table.insert(key, lua_to_toml(item, depth + 1)?);
            }
            Ok(toml::Value::Table(table))
        }
        other => Err(format!("the document cannot hold a {}", other.type_name())),
    }
}

fn point_to_lua(lua: &Lua, point: &MapPoint) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("id", point.id.as_str())?;
    t.set("kind", point.kind.as_str())?;
    t.set("x", point.pos[0])?;
    t.set("y", point.pos[1])?;
    t.set("z", point.pos[2])?;
    t.set("heading", point.heading)?;
    t.set("interior", point.interior)?;
    t.set("attrs", table_to_lua(lua, &point.attrs)?)?;
    Ok(t)
}

fn checkpoint_to_lua(lua: &Lua, c: &MapCheckpoint) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("id", c.id.as_str())?;
    let kind = CHECKPOINT_KINDS
        .iter()
        .find(|(_, k)| *k == c.kind)
        .map_or("normal", |(name, _)| name);
    t.set("kind", kind)?;
    t.set("x", c.pos[0])?;
    t.set("y", c.pos[1])?;
    t.set("z", c.pos[2])?;
    t.set("radius", c.radius)?;
    t.set("color", c.color)?;
    t.set("next", c.next.as_deref())?;
    t.set("interior", c.interior)?;
    t.set("attrs", table_to_lua(lua, &c.attrs)?)?;
    Ok(t)
}

// A loaded vehicle with what the document leaves to the mode.
struct MapVehicleEntry {
    id: String,
    vehicle: VehicleId,
    respawn_delay: u32,
    attrs: toml::Table,
}

// A loaded pickup, label, blip, marker or gang zone with what the document leaves to the mode.
struct MapEntry<Id> {
    id: String,
    handle: Id,
    attrs: toml::Table,
}

type MapEntries<Id> = Rc<RefCell<Vec<MapEntry<Id>>>>;

fn map_entries<Id: Copy>(names: impl Iterator<Item = (String, toml::Table)>, ids: &[Id]) -> MapEntries<Id> {
    let list = names
        .zip(ids.iter().copied())
        .map(|((id, attrs), handle)| MapEntry { id, handle, attrs })
        .collect();
    Rc::new(RefCell::new(list))
}

/// A loaded map: what it placed by the document's ids and its points as data.
struct LuaMap {
    objects: Rc<RefCell<Vec<(String, ObjectId)>>>,
    vehicles: Rc<RefCell<Vec<MapVehicleEntry>>>,
    pickups: MapEntries<PickupId>,
    labels: MapEntries<LabelId>,
    blips: MapEntries<BlipId>,
    markers: MapEntries<MarkerId>,
    gang_zones: MapEntries<GangZoneId>,
    building_removals: MapEntries<BuildingRemovalId>,
    colshapes: MapEntries<ColshapeId>,
    effects: MapEntries<EffectId>,
    // The whole document, what waits for `spawn` included: points and checkpoints are read from it, and `spawn` makes
    // its objects, vehicles and pickups again.
    document: MapDocument,
    name: String,
    // Handed out by `give_checkpoint`: `unload` takes them along.
    given: Rc<RefCell<Vec<CheckpointId>>>,
    virtual_world: u32,
    resource: ResourceId,
    registries: SharedRegistries,
    ctx: SharedDispatch,
}

// `Map:<one>(id)`, the handle the document names `id` or nil, and `Map:<all>()`, `{ id, <one> = handle, attrs }` of each.
fn add_entry_methods<M, Id, H>(
    methods: &mut M,
    one: &'static str,
    all: &'static str,
    list: fn(&LuaMap) -> &MapEntries<Id>,
    handle: fn(Id, SharedDispatch) -> H,
) where
    M: UserDataMethods<LuaMap>,
    Id: Copy + 'static,
    H: UserData + 'static,
{
    methods.add_method(one, move |lua, this, id: String| -> mlua::Result<Value> {
        let found = list(this)
            .borrow()
            .iter()
            .find(|entry| entry.id == id)
            .map(|e| e.handle);
        match found {
            Some(found) => Ok(Value::UserData(lua.create_userdata(handle(found, this.ctx.clone()))?)),
            None => Ok(Value::Nil),
        }
    });
    methods.add_method(all, move |lua, this, ()| {
        let out = lua.create_table()?;
        for loaded in list(this).borrow().iter() {
            let entry = lua.create_table()?;
            entry.raw_set("id", loaded.id.as_str())?;
            entry.raw_set(one, handle(loaded.handle, this.ctx.clone()))?;
            entry.raw_set("attrs", table_to_lua(lua, &loaded.attrs)?)?;
            out.raw_set(out.raw_len() + 1, entry)?;
        }
        Ok(out)
    });
}

fn drain<Id>(list: &MapEntries<Id>) -> Vec<Id> {
    list.borrow_mut().drain(..).map(|entry| entry.handle).collect()
}

impl UserData for LuaMap {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("points", |lua, this, kind: Option<String>| {
            let list = lua.create_table()?;
            for point in this
                .document
                .points
                .iter()
                .filter(|p| kind.as_deref().is_none_or(|k| p.kind == k))
            {
                list.raw_set(list.raw_len() + 1, point_to_lua(lua, point)?)?;
            }
            Ok(list)
        });
        methods.add_method("checkpoints", |lua, this, ()| {
            let list = lua.create_table()?;
            for c in &this.document.checkpoints {
                list.raw_set(list.raw_len() + 1, checkpoint_to_lua(lua, c)?)?;
            }
            Ok(list)
        });
        methods.add_method("checkpoint", |lua, this, id: String| -> mlua::Result<Value> {
            match this.document.checkpoints.iter().find(|c| c.id == id) {
                Some(c) => Ok(Value::Table(checkpoint_to_lua(lua, c)?)),
                None => Ok(Value::Nil),
            }
        });
        // The player's checkpoint by the template `id`, in the map's world: a race one points at its `next`.
        methods.add_method(
            "give_checkpoint",
            |lua, this, (id, player): (String, mlua::AnyUserData)| -> mlua::Result<(Value, Value)> {
                let player = handles::player_arg(&player)?;
                let Some(c) = this.document.checkpoints.iter().find(|c| c.id == id) else {
                    return fail(lua, &format!("no checkpoint '{id}' in the map"));
                };
                let next = c
                    .next
                    .as_ref()
                    .and_then(|next| this.document.checkpoints.iter().find(|n| n.id == *next))
                    .map_or(c.pos, |n| n.pos);
                let params = CheckpointParams {
                    player,
                    kind: c.kind,
                    pos: c.pos,
                    next,
                    radius: c.radius,
                    color: c.color,
                    scope: WorldScope {
                        virtual_world: this.virtual_world,
                        interior: c.interior,
                    },
                };
                let made = dispatch::access(&this.ctx, |api, sends| {
                    api.add_checkpoint(params)
                        .map(|(cid, v)| {
                            sends.extend(v);
                            cid
                        })
                        .map_err(|e| e.to_string())
                })?;
                match made {
                    Ok(cid) => {
                        this.registries.borrow_mut().owned.own(this.resource, cid);
                        this.given.borrow_mut().push(cid);
                        let handle = LuaCheckpoint {
                            id: cid,
                            ctx: this.ctx.clone(),
                        };
                        Ok((Value::UserData(lua.create_userdata(handle)?), Value::Nil))
                    }
                    Err(why) => fail(lua, &why),
                }
            },
        );
        methods.add_method("object", |lua, this, id: String| -> mlua::Result<Value> {
            let found = this
                .objects
                .borrow()
                .iter()
                .find(|(name, _)| *name == id)
                .map(|(_, o)| *o);
            match found {
                Some(object) => Ok(Value::UserData(lua.create_userdata(LuaObject {
                    id: object,
                    ctx: this.ctx.clone(),
                })?)),
                None => Ok(Value::Nil),
            }
        });
        methods.add_method("vehicle", |lua, this, id: String| -> mlua::Result<Value> {
            let found = this
                .vehicles
                .borrow()
                .iter()
                .find(|entry| entry.id == id)
                .map(|entry| entry.vehicle);
            match found {
                Some(vehicle) => Ok(Value::UserData(lua.create_userdata(LuaVehicle {
                    id: vehicle,
                    ctx: this.ctx.clone(),
                })?)),
                None => Ok(Value::Nil),
            }
        });
        methods.add_method("vehicles", |lua, this, ()| {
            let list = lua.create_table()?;
            for loaded in this.vehicles.borrow().iter() {
                let entry = lua.create_table()?;
                entry.raw_set("id", loaded.id.as_str())?;
                entry.raw_set(
                    "vehicle",
                    LuaVehicle {
                        id: loaded.vehicle,
                        ctx: this.ctx.clone(),
                    },
                )?;
                entry.raw_set("respawn_delay", loaded.respawn_delay)?;
                entry.raw_set("attrs", table_to_lua(lua, &loaded.attrs)?)?;
                list.raw_set(list.raw_len() + 1, entry)?;
            }
            Ok(list)
        });
        add_entry_methods(
            methods,
            "pickup",
            "pickups",
            |m| &m.pickups,
            |id, ctx| LuaPickup { id, ctx },
        );
        add_entry_methods(
            methods,
            "label",
            "labels",
            |m| &m.labels,
            |id, ctx| LuaLabel { id, ctx },
        );
        add_entry_methods(methods, "blip", "blips", |m| &m.blips, |id, ctx| LuaBlip { id, ctx });
        add_entry_methods(
            methods,
            "effect",
            "effects",
            |m| &m.effects,
            |id, ctx| LuaEffect { id, ctx },
        );
        add_entry_methods(
            methods,
            "marker",
            "markers",
            |m| &m.markers,
            |id, ctx| LuaMarker { id, ctx },
        );
        add_entry_methods(
            methods,
            "gang_zone",
            "gang_zones",
            |m| &m.gang_zones,
            |id, ctx| LuaGangZone { id, ctx },
        );
        add_entry_methods(
            methods,
            "building_removal",
            "building_removals",
            |m| &m.building_removals,
            |id, _| LuaBuildingRemoval { id },
        );
        add_entry_methods(
            methods,
            "colshape",
            "colshapes",
            |m| &m.colshapes,
            |id, ctx| LuaColshape { id, ctx },
        );
        // A standalone object, a vehicle or a pickup of the document, made anew in its document state. A live one is
        // removed first, so its handles go stale (ADR 0077).
        methods.add_method("spawn", |lua, this, id: String| -> mlua::Result<(Value, Value)> {
            let Some(kind) = this.spawnable(&id) else {
                return fail(lua, &not_spawnable(&id));
            };
            if this.carries(&id)? {
                return fail(lua, &carries(&id));
            }
            this.despawn(&id)?;
            let world = this.virtual_world;
            let made = dispatch::access(&this.ctx, |api, sends| {
                let made = match kind {
                    Spawnable::Object(o) => api.spawn_map_object(o, world).map(|(e, v)| (Owned::from(e), v)),
                    Spawnable::Vehicle(v) => api.spawn_map_vehicle(v, world).map(|(e, v)| (Owned::from(e), v)),
                    Spawnable::Pickup(p) => api.spawn_map_pickup(p, world).map(|(e, v)| (Owned::from(e), v)),
                };
                made.map(|(entity, v)| {
                    sends.extend(v);
                    entity
                })
                .map_err(|e| e.to_string())
            })?;
            let entity = match made {
                Ok(entity) => entity,
                Err(why) => return fail(lua, &why),
            };
            this.registries.borrow_mut().owned.own(this.resource, entity);
            let ctx = this.ctx.clone();
            let handle = match (kind, entity) {
                (Spawnable::Object(_), Owned::Object(object)) => {
                    this.objects.borrow_mut().push((id, object));
                    lua.create_userdata(LuaObject { id: object, ctx })?
                }
                (Spawnable::Vehicle(v), Owned::Vehicle(vehicle)) => {
                    this.vehicles.borrow_mut().push(MapVehicleEntry {
                        id,
                        vehicle,
                        respawn_delay: v.respawn_delay,
                        attrs: v.attrs.clone(),
                    });
                    lua.create_userdata(LuaVehicle { id: vehicle, ctx })?
                }
                (Spawnable::Pickup(p), Owned::Pickup(pickup)) => {
                    this.pickups.borrow_mut().push(MapEntry {
                        id,
                        handle: pickup,
                        attrs: p.attrs.clone(),
                    });
                    lua.create_userdata(LuaPickup { id: pickup, ctx })?
                }
                _ => unreachable!("each spawn makes its own family"),
            };
            Ok((Value::UserData(handle), Value::Nil))
        });
        methods.add_method("despawn", |lua, this, id: String| -> mlua::Result<(Value, Value)> {
            if this.spawnable(&id).is_none() {
                return fail(lua, &not_spawnable(&id));
            }
            if this.carries(&id)? {
                return fail(lua, &carries(&id));
            }
            this.despawn(&id)?;
            Ok((Value::Boolean(true), Value::Nil))
        });
        // It runs in this VM through the public API only (ADR 0077); the executor keeps one instance per map.
        methods.add_function(
            "start_scenario",
            |lua, (map, opts): (AnyUserData, Option<Table>)| -> mlua::Result<(Value, Value)> {
                let this = map.borrow::<LuaMap>()?;
                let Some(scenario) = &this.document.scenario else {
                    return fail(lua, &format!("the map '{}' has no scenario", this.name));
                };
                let data = scenario::scenario_to_lua(lua, &this.name, scenario, &this.document)?;
                drop(this);
                scenario::start(lua, map, data, opts)
            },
        );
        // What the resource has already destroyed is skipped, and a second call does nothing.
        methods.add_function("unload", |lua, map: AnyUserData| {
            scenario::stop(lua, &map)?;
            let this = map.borrow::<LuaMap>()?;
            let gone_objects: Vec<ObjectId> = this.objects.borrow_mut().drain(..).map(|(_, o)| o).collect();
            let gone_vehicles: Vec<VehicleId> = this
                .vehicles
                .borrow_mut()
                .drain(..)
                .map(|entry| entry.vehicle)
                .collect();
            let gone_pickups = drain(&this.pickups);
            let gone_labels = drain(&this.labels);
            let gone_blips = drain(&this.blips);
            let gone_markers = drain(&this.markers);
            let gone_zones = drain(&this.gang_zones);
            let gone_removals = drain(&this.building_removals);
            let gone_colshapes = drain(&this.colshapes);
            let gone_checkpoints: Vec<CheckpointId> = this.given.borrow_mut().drain(..).collect();
            // Effects are their owner's, not in the registry: they go by themselves.
            let gone_effects = drain(&this.effects);
            dispatch::access(&this.ctx, |api, sends| {
                for &effect in &gone_effects {
                    if let Ok(v) = api.remove_effect(effect) {
                        sends.extend(v);
                    }
                }
            })?;
            // Objects in reverse load order: a child goes before the object it hangs on.
            let gone: Vec<Owned> = (gone_checkpoints.iter().map(|&e| e.into()))
                .chain(gone_colshapes.iter().map(|&e| e.into()))
                .chain(gone_removals.iter().map(|&e| e.into()))
                .chain(gone_zones.iter().map(|&e| e.into()))
                .chain(gone_markers.iter().map(|&e| e.into()))
                .chain(gone_blips.iter().map(|&e| e.into()))
                .chain(gone_labels.iter().map(|&e| e.into()))
                .chain(gone_pickups.iter().map(|&e| e.into()))
                .chain(gone_vehicles.iter().map(|&e| e.into()))
                .chain(gone_objects.iter().rev().map(|&e| e.into()))
                .collect();
            dispatch::access(&this.ctx, |api, sends| {
                for entity in &gone {
                    if let Ok(v) = entity.remove(api) {
                        sends.extend(v);
                    }
                }
            })?;
            let mut reg = this.registries.borrow_mut();
            for &entity in &gone {
                reg.owned.release(entity);
            }
            Ok(())
        });
    }
}

/// A document entity `Map:spawn` can make again.
#[derive(Clone, Copy)]
enum Spawnable<'a> {
    Object(&'a MapObject),
    Vehicle(&'a MapVehicle),
    Pickup(&'a MapPickup),
}

fn not_spawnable(id: &str) -> String {
    format!("the map has no standalone object, vehicle or pickup '{id}'")
}

fn carries(id: &str) -> String {
    format!("objects hang on the map's object '{id}': detach them first")
}

impl LuaMap {
    // Whether the live object of the document id carries objects attached since the load: removing it would take
    // them along.
    fn carries(&self, id: &str) -> mlua::Result<bool> {
        let Some(object) = self
            .objects
            .borrow()
            .iter()
            .find(|(name, _)| name == id)
            .map(|(_, o)| *o)
        else {
            return Ok(false);
        };
        dispatch::read(&self.ctx, |api| api.object_carries(object))
    }

    fn spawnable(&self, id: &str) -> Option<Spawnable<'_>> {
        let doc = &self.document;
        doc.spawnable_object(id)
            .map(Spawnable::Object)
            .or_else(|| doc.vehicles.iter().find(|v| v.id == id).map(Spawnable::Vehicle))
            .or_else(|| doc.pickups.iter().find(|p| p.id == id).map(Spawnable::Pickup))
    }

    // Removes the live entity of the document id, if any; one the resource already destroyed is only forgotten.
    fn despawn(&self, id: &str) -> mlua::Result<()> {
        let live: Option<Owned> = {
            let mut objects = self.objects.borrow_mut();
            let mut vehicles = self.vehicles.borrow_mut();
            let mut pickups = self.pickups.borrow_mut();
            if let Some(at) = objects.iter().position(|(name, _)| name == id) {
                Some(objects.remove(at).1.into())
            } else if let Some(at) = vehicles.iter().position(|e| e.id == id) {
                Some(vehicles.remove(at).vehicle.into())
            } else {
                pickups
                    .iter()
                    .position(|e| e.id == id)
                    .map(|at| pickups.remove(at).handle.into())
            }
        };
        let Some(entity) = live else {
            return Ok(());
        };
        dispatch::access(&self.ctx, |api, sends| {
            if let Ok(v) = entity.remove(api) {
                sends.extend(v);
            }
        })?;
        self.registries.borrow_mut().owned.release(entity);
        Ok(())
    }
}

fn autosave_opt(opts: Option<Table>) -> mlua::Result<bool> {
    Ok(opts
        .map(|t| t.get::<Option<bool>>("autosave"))
        .transpose()?
        .flatten()
        .unwrap_or(false))
}

fn no_directory() -> String {
    "this resource has no directory for maps".to_string()
}

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    dir: Option<PathBuf>,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    let root = dir.clone();
    dlmp.set(
        "list_maps",
        lua.create_function(move |lua, ()| {
            let list = lua.create_table()?;
            if let Some(root) = &root {
                for (i, name) in maps::list_documents(root).into_iter().enumerate() {
                    list.raw_set(i + 1, name)?;
                }
            }
            Ok(list)
        })?,
    )?;

    let root = dir.clone();
    dlmp.set(
        "read_map",
        lua.create_function(
            move |lua, (name, opts): (String, Option<Table>)| -> mlua::Result<MultiValue> {
                let autosave = autosave_opt(opts)?;
                let document = root
                    .as_deref()
                    .ok_or_else(no_directory)
                    .and_then(|root| maps::read_document(root, &name, autosave))
                    .and_then(|document| maps::parse_document(&document).map(|_| document));
                match document {
                    Ok(document) => (table_to_lua(lua, &document)?, Value::Nil).into_lua_multi(lua),
                    Err(why) => fail(lua, &why)?.into_lua_multi(lua),
                }
            },
        )?,
    )?;

    let root = dir.clone();
    let ctx = dispatch.clone();
    dlmp.set(
        "save_map",
        lua.create_function(move |lua, (name, document, opts): (String, Table, Option<Table>)| {
            let autosave = autosave_opt(opts)?;
            let now = dispatch::read(&ctx, |api| api.unix_now())?;
            let written = root.as_deref().ok_or_else(no_directory).and_then(|root| {
                let toml::Value::Table(mut table) = lua_to_toml(Value::Table(document), 0)? else {
                    return Err("the document must be a table of named sections".to_string());
                };
                table.insert("saved_at".to_string(), toml::Value::Integer(now as i64));
                let version = maps::required_version(&table);
                table.insert("version".to_string(), toml::Value::Integer(version));
                maps::write_document(root, &name, autosave, &table)
            });
            match written {
                Ok(()) => Ok((Value::Boolean(true), Value::Nil)),
                Err(why) => fail(lua, &why),
            }
        })?,
    )?;

    let root = dir;
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "load_map",
        lua.create_function(
            move |lua, (name, opts): (String, Option<Table>)| -> mlua::Result<(Value, Value)> {
                let virtual_world = opts
                    .as_ref()
                    .map(|t| t.get::<Option<u32>>("virtual_world"))
                    .transpose()?
                    .flatten()
                    .unwrap_or(0);
                let autosave = autosave_opt(opts)?;
                let whole = root
                    .as_deref()
                    .ok_or_else(no_directory)
                    .and_then(|root| maps::read_document(root, &name, autosave))
                    .and_then(|table| maps::parse_document(&table));
                let whole = match whole {
                    Ok(document) => document,
                    Err(why) => return fail(lua, &why),
                };
                let document = whole.placed();
                let scope = WorldScope {
                    virtual_world,
                    interior: 0,
                };
                let loaded = dispatch::access(&ctx, |api, sends| {
                    api.load_map(&document, scope, crate::sdk::EffectOwner(id.0))
                        .map(|(loaded, v)| {
                            sends.extend(v);
                            loaded
                        })
                        .map_err(|e| e.to_string())
                })?;
                let loaded = match loaded {
                    Ok(loaded) => loaded,
                    Err(why) => return fail(lua, &why),
                };
                let mut reg_mut = reg.borrow_mut();
                reg_mut.owned.own_all(id, &loaded.objects);
                reg_mut.owned.own_all(id, &loaded.vehicles);
                reg_mut.owned.own_all(id, &loaded.pickups);
                reg_mut.owned.own_all(id, &loaded.labels);
                reg_mut.owned.own_all(id, &loaded.blips);
                reg_mut.owned.own_all(id, &loaded.markers);
                reg_mut.owned.own_all(id, &loaded.gang_zones);
                reg_mut.owned.own_all(id, &loaded.building_removals);
                reg_mut.owned.own_all(id, &loaded.colshapes);
                // A stop removes the effects of the resources listed here, as for `dlmp.create_effect`.
                if !loaded.effects.is_empty() && !reg_mut.effect_owners.contains(&id) {
                    reg_mut.effect_owners.push(id);
                }
                drop(reg_mut);
                let objects = document
                    .objects
                    .iter()
                    .map(|o| o.id.clone())
                    .zip(loaded.objects.iter().copied())
                    .collect();
                let vehicles = document
                    .vehicles
                    .iter()
                    .zip(loaded.vehicles.iter().copied())
                    .map(|(v, vehicle)| MapVehicleEntry {
                        id: v.id.clone(),
                        vehicle,
                        respawn_delay: v.respawn_delay,
                        attrs: v.attrs.clone(),
                    })
                    .collect();
                let named = |id: &String, attrs: &toml::Table| (id.clone(), attrs.clone());
                let map = LuaMap {
                    objects: Rc::new(RefCell::new(objects)),
                    vehicles: Rc::new(RefCell::new(vehicles)),
                    pickups: map_entries(document.pickups.iter().map(|p| named(&p.id, &p.attrs)), &loaded.pickups),
                    labels: map_entries(document.labels.iter().map(|l| named(&l.id, &l.attrs)), &loaded.labels),
                    blips: map_entries(document.blips.iter().map(|b| named(&b.id, &b.attrs)), &loaded.blips),
                    markers: map_entries(document.markers.iter().map(|m| named(&m.id, &m.attrs)), &loaded.markers),
                    gang_zones: map_entries(
                        document.gang_zones.iter().map(|z| named(&z.id, &z.attrs)),
                        &loaded.gang_zones,
                    ),
                    building_removals: map_entries(
                        document.building_removals.iter().map(|r| named(&r.id, &r.attrs)),
                        &loaded.building_removals,
                    ),
                    colshapes: map_entries(
                        document.colshapes.iter().map(|c| named(&c.id, &c.attrs)),
                        &loaded.colshapes,
                    ),
                    effects: map_entries(document.effects.iter().map(|e| named(&e.id, &e.attrs)), &loaded.effects),
                    document: whole,
                    name: name.clone(),
                    given: Rc::new(RefCell::new(Vec::new())),
                    virtual_world,
                    resource: id,
                    registries: reg.clone(),
                    ctx: ctx.clone(),
                };
                Ok((Value::UserData(lua.create_userdata(map)?), Value::Nil))
            },
        )?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "begin_edit",
        lua.create_function(move |lua, (p, opts): (AnyUserData, Option<Table>)| {
            let player = handles::player_arg(&p)?;
            let params = args::parse_edit(opts)?;
            let result = actions::act(lua, &ctx, |api| {
                api.begin_edit(
                    player,
                    params.grid.unwrap_or(0.0),
                    params.angle.unwrap_or(0.0),
                    params.camera,
                )
            })?;
            if matches!(result.0, Value::Boolean(true)) {
                let mut reg = reg.borrow_mut();
                reg.edit_sessions.retain(|(_, session)| *session != player);
                reg.edit_sessions.push((id, player));
            }
            Ok(result)
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "end_edit",
        lua.create_function(move |lua, p: AnyUserData| {
            let player = handles::player_arg(&p)?;
            if !reg.borrow().edit_sessions.contains(&(id, player)) {
                return fail(lua, "this resource holds no session of the player");
            }
            reg.borrow_mut().edit_sessions.retain(|(_, session)| *session != player);
            actions::act(lua, &ctx, |api| Ok(api.end_edit(player)))
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "update_edit",
        lua.create_function(move |lua, (p, opts): (AnyUserData, Table)| {
            let player = handles::player_arg(&p)?;
            if !reg.borrow().edit_sessions.contains(&(id, player)) {
                return fail(lua, "this resource holds no session of the player");
            }
            let params = args::parse_edit(Some(opts))?;
            actions::act(lua, &ctx, |api| api.update_edit(player, params))
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "studio_state",
        lua.create_function(move |lua, (p, state): (AnyUserData, Option<Table>)| {
            let player = handles::player_arg(&p)?;
            if !reg.borrow().edit_sessions.contains(&(id, player)) {
                return fail(lua, "this resource holds no session of the player");
            }
            let state = args::parse_studio_state(state)?;
            actions::act(lua, &ctx, |api| api.studio_state(player, state))
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "studio_rows",
        lua.create_function(move |lua, (p, page): (AnyUserData, Table)| {
            let player = handles::player_arg(&p)?;
            if !reg.borrow().edit_sessions.contains(&(id, player)) {
                return fail(lua, "this resource holds no session of the player");
            }
            let (head, keyed) = args::parse_studio_rows(page)?;
            let groups = dispatch::read(&ctx, |api| api.studio_groups(player))?;
            let mut rows = Vec::with_capacity(keyed.len());
            for (group, mut row) in keyed {
                let Some(at) = groups.iter().position(|g| *g == group) else {
                    return fail(lua, &format!("studio_rows: no group '{group}' in the Studio's state"));
                };
                row.group = u8::try_from(at).unwrap_or(u8::MAX);
                rows.push(row);
            }
            actions::act(lua, &ctx, |api| api.studio_rows(player, head, rows))
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "studio_form",
        lua.create_function(move |lua, (p, form): (AnyUserData, Option<Table>)| {
            let player = handles::player_arg(&p)?;
            if !reg.borrow().edit_sessions.contains(&(id, player)) {
                return fail(lua, "this resource holds no session of the player");
            }
            let (head, items) = args::parse_studio_form(form)?;
            actions::act(lua, &ctx, |api| api.studio_form(player, head, items))
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "studio_answer",
        lua.create_function(
            move |lua, (p, key, ok, text): (AnyUserData, String, bool, Option<String>)| {
                let player = handles::player_arg(&p)?;
                if !reg.borrow().edit_sessions.contains(&(id, player)) {
                    return fail(lua, "this resource holds no session of the player");
                }
                let text = text.unwrap_or_default();
                actions::act(lua, &ctx, |api| api.studio_answer(player, &key, ok, &text))
            },
        )?,
    )?;
    Ok(())
}
