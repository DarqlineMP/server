//! `dlmp` bindings: vehicles, trains, trailers, remote control and jacking.

use super::*;

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    // dlmp.set_rc_range(meters) -> true | nil, err / dlmp.rc_range() -> meters  (server-wide)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_rc_range",
        lua.create_function(move |lua, meters: f32| actions::act(lua, &ctx, |api| api.set_rc_range(meters)))?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "rc_range",
        lua.create_function(move |_, ()| dispatch::read(&ctx, |api| api.rc_range()))?,
    )?;

    // dlmp.set_vehicle_jacking(on) / dlmp.vehicle_jacking() -> bool  (server-wide, on by default)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_jacking",
        lua.create_function(move |lua, on: bool| {
            actions::act(lua, &ctx, |api| {
                api.set_vehicle_jacking(on);
                Ok(())
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "vehicle_jacking",
        lua.create_function(move |_, ()| dispatch::read(&ctx, |api| api.vehicle_jacking()))?,
    )?;

    // dlmp.create_vehicle({model, x, y, z, heading?, color1?, color2?, ...}) -> vehicle | nil, err
    // The creating resource becomes the vehicle's cleanup owner: stop removes it.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_vehicle",
        lua.create_function(move |lua, t: Table| {
            let (spec, scope) = args::parse_vehicle(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                let created = match scope {
                    Some(s) => api.add_vehicle_scoped(spec, s),
                    None => api.add_vehicle(spec),
                };
                created
                    .map(|(vid, v)| {
                        sends.extend(v);
                        vid
                    })
                    .map_err(|e| e.to_string())
            })?;
            created(lua, &reg, id, result, |vid| LuaVehicle {
                id: vid,
                ctx: ctx.clone(),
            })
        })?,
    )?;

    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "destroy_vehicle",
        lua.create_function(move |lua, v: AnyUserData| destroy_owned(lua, &ctx, &reg, handles::vehicle_arg(&v)?))?,
    )?;

    // dlmp.respawn_vehicle(vehicle) -> true | nil, err  (back to its spawn point as a new life)
    let ctx = dispatch.clone();
    dlmp.set(
        "respawn_vehicle",
        lua.create_function(move |lua, v: AnyUserData| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.respawn_vehicle(vid))
        })?,
    )?;

    // dlmp.vehicles() -> {vehicle, ...}  (every vehicle, of any resource)
    let ctx = dispatch.clone();
    dlmp.set(
        "vehicles",
        lua.create_function(move |lua, ()| {
            let ids = dispatch::read(&ctx, |api| api.vehicles())?;
            let t = lua.create_table()?;
            for (i, id) in ids.into_iter().enumerate() {
                t.set(i + 1, LuaVehicle { id, ctx: ctx.clone() })?;
            }
            Ok(t)
        })?,
    )?;

    // dlmp.set_vehicle_position / set_vehicle_velocity / set_vehicle_turn_velocity(vehicle, x, y, z) -> true | nil, err
    // (velocity in m/s, turn velocity in rad/s)
    for name in [
        "set_vehicle_position",
        "set_vehicle_velocity",
        "set_vehicle_turn_velocity",
    ] {
        let ctx = dispatch.clone();
        dlmp.set(
            name,
            lua.create_function(move |lua, (v, x, y, z): (AnyUserData, f32, f32, f32)| {
                let vid = handles::vehicle_arg(&v)?;
                actions::act(lua, &ctx, |api| match name {
                    "set_vehicle_position" => api.set_vehicle_position(vid, [x, y, z]),
                    "set_vehicle_velocity" => api.set_vehicle_velocity(vid, [x, y, z]),
                    _ => api.set_vehicle_turn_velocity(vid, [x, y, z]),
                })
            })?,
        )?;
    }

    // dlmp.set_vehicle_rotation(vehicle, pitch, roll, heading) -> true | nil, err  (degrees)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_rotation",
        lua.create_function(move |lua, (v, pitch, roll, heading): (AnyUserData, f32, f32, f32)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_rotation(vid, pitch, roll, heading))
        })?,
    )?;

    // dlmp.set_vehicle_frozen(vehicle, frozen) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_frozen",
        lua.create_function(move |lua, (v, frozen): (AnyUserData, bool)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_frozen(vid, frozen))
        })?,
    )?;

    // dlmp.set_vehicle_colors(vehicle, color1, color2) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_colors",
        lua.create_function(move |lua, (v, color1, color2): (AnyUserData, u8, u8)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_colors(vid, [color1, color2]))
        })?,
    )?;

    // dlmp.set_vehicle_health(vehicle, health) -> true | nil, err (every copy takes it)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_health",
        lua.create_function(move |lua, (v, health): (AnyUserData, f32)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_health(vid, health))
        })?,
    )?;

    // dlmp.set_vehicle_damage_status(vehicle, {panels?, doors?, lights?, wheels?}) -> true | nil, err  (a missing
    // list = intact)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_damage_status",
        lua.create_function(move |lua, (v, t): (AnyUserData, Table)| {
            let vid = handles::vehicle_arg(&v)?;
            let damage = args::parse_vehicle_damage(&t)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_damage(vid, damage))
        })?,
    )?;

    // dlmp.set_vehicle_engine / set_vehicle_lights / set_vehicle_locked / set_vehicle_alarm / set_vehicle_siren(vehicle,
    // on) -> true | nil, err
    for (name, param) in [
        ("set_vehicle_engine", VehicleParam::Engine),
        ("set_vehicle_lights", VehicleParam::Lights),
        ("set_vehicle_locked", VehicleParam::Locked),
        ("set_vehicle_alarm", VehicleParam::Alarm),
        ("set_vehicle_siren", VehicleParam::Siren),
    ] {
        let ctx = dispatch.clone();
        dlmp.set(
            name,
            lua.create_function(move |lua, (v, on): (AnyUserData, bool)| {
                let vid = handles::vehicle_arg(&v)?;
                actions::act(lua, &ctx, |api| api.set_vehicle_param(vid, param, on))
            })?,
        )?;
    }

    // dlmp.set_vehicle_winch(heli, winch) -> true | nil, err  (winch: "magnet", "small_magnet", nil = none)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_winch",
        lua.create_function(move |lua, (v, winch): (AnyUserData, Option<String>)| {
            let vid = handles::vehicle_arg(&v)?;
            let winch = winch.as_deref().map(args::parse_winch).transpose()?;
            actions::act(lua, &ctx, |api| api.set_vehicle_winch(vid, winch))
        })?,
    )?;

    // dlmp.set_vehicle_door(vehicle, door, open) -> true | nil, err  (door: "bonnet", "boot", "front_left",
    // "front_right", "rear_left", "rear_right")
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_door",
        lua.create_function(move |lua, (v, door, open): (AnyUserData, String, bool)| {
            let vid = handles::vehicle_arg(&v)?;
            let door = args::parse_vehicle_door(&door)?;
            actions::act(lua, &ctx, |api| {
                api.set_vehicle_param(vid, VehicleParam::Door(door), open)
            })
        })?,
    )?;

    // dlmp.set_vehicle_has_siren(vehicle, has) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_has_siren",
        lua.create_function(move |lua, (v, has): (AnyUserData, bool)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_has_siren(vid, has))
        })?,
    )?;

    // dlmp.set_vehicle_locked_for(vehicle, player, locked) -> true | nil, err  (locked nil = the vehicle's own lock)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_locked_for",
        lua.create_function(move |lua, (v, p, locked): (AnyUserData, AnyUserData, Option<bool>)| {
            let vid = handles::vehicle_arg(&v)?;
            let pid = handles::player_arg(&p)?;
            actions::act(lua, &ctx, |api| {
                let params = PlayerVehicleParams {
                    locked,
                    ..api.player_vehicle_params(vid, pid)
                };
                api.set_player_vehicle_params(vid, pid, params)
            })
        })?,
    )?;

    // dlmp.set_vehicle_objective(vehicle, player, on) -> true | nil, err  (the marker over the vehicle, that player only)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_objective",
        lua.create_function(move |lua, (v, p, on): (AnyUserData, AnyUserData, bool)| {
            let vid = handles::vehicle_arg(&v)?;
            let pid = handles::player_arg(&p)?;
            actions::act(lua, &ctx, |api| {
                let params = PlayerVehicleParams {
                    objective: on,
                    ..api.player_vehicle_params(vid, pid)
                };
                api.set_player_vehicle_params(vid, pid, params)
            })
        })?,
    )?;

    // dlmp.add_vehicle_component / remove_vehicle_component(vehicle, component) -> true | nil, err
    for (name, add) in [("add_vehicle_component", true), ("remove_vehicle_component", false)] {
        let ctx = dispatch.clone();
        dlmp.set(
            name,
            lua.create_function(move |lua, (v, component): (AnyUserData, u16)| {
                let vid = handles::vehicle_arg(&v)?;
                actions::act(lua, &ctx, |api| {
                    if add {
                        api.add_vehicle_component(vid, component)
                    } else {
                        api.remove_vehicle_component(vid, component)
                    }
                })
            })?,
        )?;
    }

    // dlmp.set_vehicle_paintjob(vehicle, paintjob) -> true | nil, err  (paintjob nil = plain colors)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_paintjob",
        lua.create_function(move |lua, (v, paintjob): (AnyUserData, Option<u8>)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_paintjob(vid, paintjob))
        })?,
    )?;

    // dlmp.set_vehicle_plate(vehicle, text) -> true | nil, err  (up to 8 of A-Z, 0-9, space; lowercase is raised;
    // nil = a random plate of the game's own)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_plate",
        lua.create_function(move |lua, (v, text): (AnyUserData, Option<String>)| {
            let vid = handles::vehicle_arg(&v)?;
            let text = text.map(|t| t.to_ascii_uppercase());
            actions::act(lua, &ctx, |api| api.set_vehicle_plate(vid, text.as_deref()))
        })?,
    )?;

    // dlmp.set_vehicle_dirt(vehicle, level) -> true | nil, err  (0..15; nil = stop setting it)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_dirt",
        lua.create_function(move |lua, (v, level): (AnyUserData, Option<u8>)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_dirt(vid, level))
        })?,
    )?;

    // dlmp.set_vehicle_taxi_light(vehicle, on) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_taxi_light",
        lua.create_function(move |lua, (v, on): (AnyUserData, bool)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_taxi_light(vid, on))
        })?,
    )?;

    // dlmp.set_vehicle_nitro_charges(vehicle, charges) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_nitro_charges",
        lua.create_function(move |lua, (v, charges): (AnyUserData, u8)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_nitro_charges(vid, charges))
        })?,
    )?;

    // dlmp.set_vehicle_handling(vehicle, property, value) -> true | nil, err  (value nil = the model's own; abs takes a
    // boolean, every other property a number)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_handling",
        lua.create_function(move |lua, (v, property, value): (AnyUserData, String, Value)| {
            let vid = handles::vehicle_arg(&v)?;
            let Some(index) = crate::sdk::vehicle_handling_property(&property) else {
                return actions::fail(lua, &format!("unknown handling property {property:?}"));
            };
            let abs = index == crate::protocol::HANDLING_ABS;
            let value = match value {
                Value::Nil => None,
                Value::Boolean(on) if abs => Some(if on { 1.0 } else { 0.0 }),
                Value::Integer(i) if !abs => Some(i as f32),
                Value::Number(n) if !abs => Some(n as f32),
                _ if abs => return actions::fail(lua, "abs takes a boolean or nil"),
                _ => return actions::fail(lua, &format!("{property} takes a number or nil")),
            };
            actions::act(lua, &ctx, |api| api.set_vehicle_handling(vid, index, value))
        })?,
    )?;

    // dlmp.vehicle_component_slot(component) -> slot | nil  (the part's kind, 0..16)
    dlmp.set(
        "vehicle_component_slot",
        lua.create_function(|_, component: u16| Ok(crate::sdk::vehicle_component_slot(component)))?,
    )?;

    // dlmp.vehicle_compatible_components(model) -> { component, ... }  (every part the model takes)
    dlmp.set(
        "vehicle_compatible_components",
        lua.create_function(|_, model: u16| Ok(crate::sdk::vehicle_compatible_components(model)))?,
    )?;

    // dlmp.vehicle_paintjobs(model) -> count
    dlmp.set(
        "vehicle_paintjobs",
        lua.create_function(|_, model: u16| Ok(crate::sdk::vehicle_paintjobs(model)))?,
    )?;

    // dlmp.repair_vehicle(vehicle) -> true | nil, err  (full health, no damage)
    let ctx = dispatch.clone();
    dlmp.set(
        "repair_vehicle",
        lua.create_function(move |lua, v: AnyUserData| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.repair_vehicle(vid))
        })?,
    )?;

    // dlmp.put_player_in_vehicle(player, vehicle, seat = 0) -> true | nil, err  (seat 0 = driver)
    let ctx = dispatch.clone();
    dlmp.set(
        "put_player_in_vehicle",
        lua.create_function(move |lua, (p, v, seat): (AnyUserData, AnyUserData, Option<u8>)| {
            let pid = handles::player_arg(&p)?;
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.put_player_in_vehicle(pid, vid, seat.unwrap_or(0)))
        })?,
    )?;

    // dlmp.remove_player_from_vehicle(player) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "remove_player_from_vehicle",
        lua.create_function(move |lua, p: AnyUserData| {
            let pid = handles::player_arg(&p)?;
            actions::act(lua, &ctx, |api| api.remove_player_from_vehicle(pid))
        })?,
    )?;

    // dlmp.attach_trailer(trailer, tractor) -> true | nil, err  (every copy is put at the tow bar)
    let ctx = dispatch.clone();
    dlmp.set(
        "attach_trailer",
        lua.create_function(move |lua, (trailer, tractor): (AnyUserData, AnyUserData)| {
            let trailer = handles::vehicle_arg(&trailer)?;
            let tractor = handles::vehicle_arg(&tractor)?;
            actions::act(lua, &ctx, |api| api.attach_trailer(trailer, tractor))
        })?,
    )?;

    // dlmp.set_train_speed(train, kmh) -> true | nil, err  (where it faces; negative = backing)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_train_speed",
        lua.create_function(move |lua, (v, kmh): (AnyUserData, f32)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_train_speed(vid, kmh))
        })?,
    )?;

    // dlmp.set_train_direction(train, clockwise) / dlmp.set_train_derailed(train, derailed) -> true | nil, err
    for (name, derail) in [("set_train_direction", false), ("set_train_derailed", true)] {
        let ctx = dispatch.clone();
        dlmp.set(
            name,
            lua.create_function(move |lua, (v, on): (AnyUserData, bool)| {
                let vid = handles::vehicle_arg(&v)?;
                actions::act(lua, &ctx, |api| {
                    if derail {
                        api.set_train_derailed(vid, on)
                    } else {
                        api.set_train_direction(vid, on)
                    }
                })
            })?,
        )?;
    }

    // dlmp.detach_trailer(trailer) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "detach_trailer",
        lua.create_function(move |lua, trailer: AnyUserData| {
            let trailer = handles::vehicle_arg(&trailer)?;
            actions::act(lua, &ctx, |api| api.detach_trailer(trailer))
        })?,
    )?;

    // dlmp.set_remote_vehicle(player, rc) / dlmp.remove_remote_vehicle(player) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_remote_vehicle",
        lua.create_function(move |lua, (p, v): (AnyUserData, AnyUserData)| {
            let pid = handles::player_arg(&p)?;
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_remote_vehicle(pid, vid))
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "remove_remote_vehicle",
        lua.create_function(move |lua, p: AnyUserData| {
            let pid = handles::player_arg(&p)?;
            actions::act(lua, &ctx, |api| api.remove_remote_vehicle(pid))
        })?,
    )?;

    // dlmp.set_vehicle_rc_detonation(rc, on) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_rc_detonation",
        lua.create_function(move |lua, (v, on): (AnyUserData, bool)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_rc_detonation(vid, on))
        })?,
    )?;
    Ok(())
}
