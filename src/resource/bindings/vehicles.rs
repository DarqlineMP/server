//! `dlmp` bindings: vehicles, trains, trailers, remote control and jacking.

use super::*;
use crate::sdk::check_respawn_delay;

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
        lua.create_function(move |lua, args::Flag(on): args::Flag| {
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

    // dlmp.create_vehicle({model, x, y, z, heading?, color1?, color2?, respawn_delay?, ...}) -> vehicle | nil, err
    // The creating resource becomes the vehicle's cleanup owner: stop removes it.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "create_vehicle",
        lua.create_function(move |lua, t: Table| {
            let (spec, scope, respawn_delay) = args::parse_vehicle(&t)?;
            let result = dispatch::access_deferred(&ctx, |api, sends| {
                check_respawn_delay(respawn_delay).map_err(|e| e.to_string())?;
                let created = match scope {
                    Some(s) => api.add_vehicle_scoped(spec, s),
                    None => api.add_vehicle(spec),
                };
                created
                    .and_then(|(vid, v)| {
                        sends.extend(v);
                        api.set_vehicle_respawn_delay(vid, respawn_delay).map(|()| vid)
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

    // dlmp.set_vehicle_respawn_delay(vehicle, seconds) -> true | nil, err  (0 = never)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_respawn_delay",
        lua.create_function(move |lua, (v, seconds): (AnyUserData, u32)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_respawn_delay(vid, seconds))
        })?,
    )?;

    // dlmp.set_vehicle_respawn_point(vehicle, x, y, z, heading = 0) -> true | nil, err  (degrees)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_respawn_point",
        lua.create_function(
            move |lua, (v, x, y, z, heading): (AnyUserData, f32, f32, f32, Option<f32>)| {
                let vid = handles::vehicle_arg(&v)?;
                actions::act(lua, &ctx, |api| {
                    api.set_vehicle_respawn_point(vid, [x, y, z], heading.unwrap_or(0.0))
                })
            },
        )?,
    )?;

    // dlmp.set_vehicle_frozen(vehicle, frozen) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_frozen",
        lua.create_function(move |lua, (v, args::Flag(frozen)): (AnyUserData, args::Flag)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_frozen(vid, frozen))
        })?,
    )?;

    // dlmp.set_vehicle_model(vehicle, model) -> true | nil, err  (same vehicle, ADR 0105)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_model",
        lua.create_function(move |lua, (v, model): (AnyUserData, u16)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_model(vid, model))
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

    // dlmp.set_vehicle_variant(vehicle, {extra?, extra?}) -> true | nil, err  (extras from 1, {} for none)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_variant",
        lua.create_function(move |lua, (v, extras): (AnyUserData, Vec<u8>)| {
            let vid = handles::vehicle_arg(&v)?;
            let variant = args::parse_variant(&extras)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_variant(vid, variant))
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
            lua.create_function(move |lua, (v, args::Flag(on)): (AnyUserData, args::Flag)| {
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
        lua.create_function(
            move |lua, (v, door, args::Flag(open)): (AnyUserData, String, args::Flag)| {
                let vid = handles::vehicle_arg(&v)?;
                let door = args::parse_vehicle_door(&door)?;
                actions::act(lua, &ctx, |api| {
                    api.set_vehicle_param(vid, VehicleParam::Door(door), open)
                })
            },
        )?,
    )?;

    // dlmp.set_vehicle_landing_gear_down(vehicle, down) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_landing_gear_down",
        lua.create_function(move |lua, (v, args::Flag(down)): (AnyUserData, args::Flag)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_landing_gear_down(vid, down))
        })?,
    )?;

    // dlmp.set_vehicle_turret(vehicle, yaw, pitch) -> true | nil, err  (degrees)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_turret",
        lua.create_function(move |lua, (v, yaw, pitch): (AnyUserData, f32, f32)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_turret(vid, yaw, pitch))
        })?,
    )?;

    // dlmp.set_vehicle_moving_part(vehicle, position) -> true | nil, err  (0 at rest ..= 1)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_moving_part",
        lua.create_function(move |lua, (v, position): (AnyUserData, f32)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_moving_part(vid, position))
        })?,
    )?;

    // dlmp.set_vehicle_has_siren(vehicle, has) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_has_siren",
        lua.create_function(move |lua, (v, args::Flag(has)): (AnyUserData, args::Flag)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_has_siren(vid, has))
        })?,
    )?;

    // dlmp.set_vehicle_damage_proof(vehicle, proof) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_damage_proof",
        lua.create_function(move |lua, (v, args::Flag(proof)): (AnyUserData, args::Flag)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_damage_proof(vid, proof))
        })?,
    )?;

    // dlmp.set_vehicle_gravity(vehicle, x, y, z) -> true | nil, err  (nil in place of the vector = its world's gravity)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_gravity",
        lua.create_function(
            move |lua, (v, x, y, z): (AnyUserData, Option<f32>, Option<f32>, Option<f32>)| {
                let vid = handles::vehicle_arg(&v)?;
                let gravity = match (x, y, z) {
                    (Some(x), Some(y), Some(z)) => Some([x, y, z]),
                    (None, None, None) => None,
                    _ => {
                        return Err(mlua::Error::RuntimeError(
                            "a vehicle's gravity is x, y and z, or nil for its world's".into(),
                        ));
                    }
                };
                actions::act(lua, &ctx, |api| api.set_vehicle_gravity(vid, gravity))
            },
        )?,
    )?;

    // dlmp.set_vehicle_locked_for(vehicle, player, locked) -> true | nil, err  (locked nil = the vehicle's own lock)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_locked_for",
        lua.create_function(
            move |lua, (v, p, locked): (AnyUserData, AnyUserData, Option<args::Flag>)| {
                let locked = locked.map(|args::Flag(on)| on);
                let vid = handles::vehicle_arg(&v)?;
                let pid = handles::player_arg(&p)?;
                actions::act(lua, &ctx, |api| {
                    let params = PlayerVehicleParams {
                        locked,
                        ..api.player_vehicle_params(vid, pid)
                    };
                    api.set_player_vehicle_params(vid, pid, params)
                })
            },
        )?,
    )?;

    // dlmp.set_vehicle_objective(vehicle, player, on) -> true | nil, err  (the marker over the vehicle, that player only)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_objective",
        lua.create_function(
            move |lua, (v, p, args::Flag(on)): (AnyUserData, AnyUserData, args::Flag)| {
                let vid = handles::vehicle_arg(&v)?;
                let pid = handles::player_arg(&p)?;
                actions::act(lua, &ctx, |api| {
                    let params = PlayerVehicleParams {
                        objective: on,
                        ..api.player_vehicle_params(vid, pid)
                    };
                    api.set_player_vehicle_params(vid, pid, params)
                })
            },
        )?,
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

    // dlmp.set_vehicle_dirt(vehicle, level) -> true | nil, err  (0..15)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_dirt",
        lua.create_function(move |lua, (v, level): (AnyUserData, u8)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_dirt(vid, level))
        })?,
    )?;

    // dlmp.set_vehicle_taxi_light(vehicle, on) -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_taxi_light",
        lua.create_function(move |lua, (v, args::Flag(on)): (AnyUserData, args::Flag)| {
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

    // dlmp.set_vehicle_nitro_mode(vehicle, "charges" | "hold") -> true | nil, err
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_nitro_mode",
        lua.create_function(move |lua, (v, mode): (AnyUserData, Value)| {
            let vid = handles::vehicle_arg(&v)?;
            let mode = match args::str_value(&mode).as_deref() {
                Some("charges") => crate::sdk::NitroMode::Charges,
                Some("hold") => crate::sdk::NitroMode::Hold,
                _ => return actions::fail(lua, "nitro mode takes \"charges\" or \"hold\""),
            };
            actions::act(lua, &ctx, |api| api.set_vehicle_nitro_mode(vid, mode))
        })?,
    )?;

    // dlmp.set_vehicle_handling(vehicle, property, value) -> true | nil, err  (value nil = the model's; abs and the
    // steering flags take a boolean, drive_type "fwd" / "rwd" / "awd", every other property a number);
    // dlmp.set_vehicle_handling(vehicle, profile) -> true | nil, err  (every property at once, the ones not in the table
    // back to the model's; nil = all of them)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_vehicle_handling",
        lua.create_function(move |lua, (v, property, value): (AnyUserData, Value, Value)| {
            let vid = handles::vehicle_arg(&v)?;
            match property {
                Value::String(name) => {
                    let name = name.to_str()?;
                    let Some(index) = crate::sdk::vehicle_handling_property(&name) else {
                        return actions::fail(lua, &format!("unknown handling property {:?}", &*name));
                    };
                    match handling_value(index, value) {
                        Ok(value) => actions::act(lua, &ctx, |api| api.set_vehicle_handling(vid, index, value)),
                        Err(e) => actions::fail(lua, &e),
                    }
                }
                Value::Table(t) => match handling_profile(&t) {
                    Ok(profile) => actions::act(lua, &ctx, |api| api.set_vehicle_handling_profile(vid, profile)),
                    Err(e) => actions::fail(lua, &e),
                },
                Value::Nil => actions::act(lua, &ctx, |api| {
                    api.set_vehicle_handling_profile(vid, crate::sdk::HandlingProfile::default())
                }),
                _ => Err(mlua::Error::RuntimeError(
                    "expected a handling property name, a profile table or nil".into(),
                )),
            }
        })?,
    )?;

    // dlmp.set_model_handling(model, profile) -> true | nil, err  (every vehicle of the model, in place of this
    // resource's earlier profile for it; the latest profile of a model applies); dlmp.reset_model_handling(model) -> true
    // (this resource's profile goes, the one set before applies again). A stop resets every profile the resource set.
    let ctx = dispatch.clone();
    let reg = registries.clone();
    dlmp.set(
        "set_model_handling",
        lua.create_function(move |lua, (model, t): (u16, Table)| {
            let profile = match handling_profile(&t) {
                Ok(profile) => profile,
                Err(e) => return actions::fail(lua, &e),
            };
            let owner = crate::sdk::HandlingOwner(id.0);
            let result = actions::act(lua, &ctx, |api| api.set_model_handling(model, profile, owner))?;
            if matches!(result.0, Value::Boolean(true)) {
                let mut reg = reg.borrow_mut();
                if !reg.handling_writers.contains(&id) {
                    reg.handling_writers.push(id);
                }
            }
            Ok(result)
        })?,
    )?;

    let ctx = dispatch.clone();
    dlmp.set(
        "reset_model_handling",
        lua.create_function(move |lua, model: u16| {
            let owner = crate::sdk::HandlingOwner(id.0);
            actions::act(lua, &ctx, |api| Ok(api.reset_model_handling(model, owner)))
        })?,
    )?;

    // dlmp.model_handling(model) -> handling | nil, err  (vehicle:handling() of a vehicle of the model with nothing set
    // on it: the model's latest profile over the game's values)
    let ctx = dispatch.clone();
    dlmp.set(
        "model_handling",
        lua.create_function(
            move |lua, model: u16| match dispatch::read(&ctx, |api| api.model_handling(model))? {
                Some(values) => Ok((Value::Table(handles::handling_table(lua, &values)?), Value::Nil)),
                None => actions::fail(lua, &format!("model {model} is not a vehicle model")),
            },
        )?,
    )?;

    // dlmp.vehicle_component_slot(component) -> slot | nil  (the part's kind, 0..16)
    dlmp.set(
        "vehicle_component_slot",
        lua.create_function(|_, component: u16| Ok(crate::sdk::vehicle_component_slot(component)))?,
    )?;

    // dlmp.vehicle_compatible_components(model) -> { component, ... }  (every part the model takes)
    let ctx = dispatch.clone();
    dlmp.set(
        "vehicle_compatible_components",
        lua.create_function(move |_, model: u16| {
            if !crate::protocol::resource_model_number_ok(model) {
                return Ok(crate::sdk::vehicle_compatible_components(model));
            }
            dispatch::read(&ctx, |api| api.vehicle_model_components(model))
        })?,
    )?;

    // dlmp.vehicle_paintjobs(model) -> count
    let ctx = dispatch.clone();
    dlmp.set(
        "vehicle_paintjobs",
        lua.create_function(move |_, model: u16| {
            if !crate::protocol::resource_model_number_ok(model) {
                return Ok(crate::sdk::vehicle_paintjobs(model));
            }
            dispatch::read(&ctx, |api| api.vehicle_model_paintjobs(model))
        })?,
    )?;

    // dlmp.vehicle_extras(model) -> count
    let ctx = dispatch.clone();
    dlmp.set(
        "vehicle_extras",
        lua.create_function(move |_, model: u16| dispatch::read(&ctx, |api| api.vehicle_model_extras(model)))?,
    )?;

    // dlmp.vehicle_model_info(model) -> { name, type, seats } | nil  (the models create_vehicle accepts). A resource
    // model exists only while its resource runs, so it is known inside a dispatch; while the scripts load only the game's
    // models are.
    let ctx = dispatch.clone();
    dlmp.set(
        "vehicle_model_info",
        lua.create_function(move |lua, model: i64| {
            let Ok(model) = u16::try_from(model) else {
                return Ok(None);
            };
            let info = if dispatch::in_dispatch(&ctx) {
                dispatch::read(&ctx, |api| api.vehicle_model_info(model))?
            } else {
                crate::sdk::game_vehicle_model_info(model)
            };
            let Some(info) = info else {
                return Ok(None);
            };
            let t = lua.create_table()?;
            t.set("name", info.name)?;
            t.set("type", vehicle_kind_name(info.kind))?;
            t.set("seats", info.seats)?;
            Ok(Some(t))
        })?,
    )?;

    // dlmp.find_vehicle_model(text?) -> model | nil, err  (a command argument: a model number or a name; the resource
    // models as for vehicle_model_info)
    let ctx = dispatch.clone();
    dlmp.set(
        "find_vehicle_model",
        lua.create_function(move |lua, text: Value| {
            find_by_name(lua, text, crate::sdk::FindTarget::VehicleModel, |text| {
                let found = if dispatch::in_dispatch(&ctx) {
                    dispatch::read(&ctx, |api| api.find_vehicle_model(text))?
                } else {
                    crate::sdk::find_game_vehicle_model(text)
                };
                Ok(found.map(u32::from))
            })
        })?,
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

    // dlmp.set_train_direction(train, clockwise) / dlmp.set_train_derailed(train, derailed) /
    // dlmp.set_train_derailable(train, derailable) -> true | nil, err
    type TrainSwitch = fn(&mut crate::sdk::ServerApi<'_>, crate::sdk::VehicleId, bool) -> Result<Vec<Send>, ApiError>;
    let switches: [(&str, TrainSwitch); 3] = [
        ("set_train_direction", |api, vid, on| api.set_train_direction(vid, on)),
        ("set_train_derailed", |api, vid, on| api.set_train_derailed(vid, on)),
        ("set_train_derailable", |api, vid, on| api.set_train_derailable(vid, on)),
    ];
    for (name, switch) in switches {
        let ctx = dispatch.clone();
        dlmp.set(
            name,
            lua.create_function(move |lua, (v, args::Flag(on)): (AnyUserData, args::Flag)| {
                let vid = handles::vehicle_arg(&v)?;
                actions::act(lua, &ctx, |api| switch(api, vid, on))
            })?,
        )?;
    }

    // dlmp.set_train_position(train, meters, track?) -> true | nil, err  (at rest; without a track, on the one it is
    // on)
    let ctx = dispatch.clone();
    dlmp.set(
        "set_train_position",
        lua.create_function(move |lua, (v, meters, track): (AnyUserData, f32, Option<u8>)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_train_position(vid, meters, track))
        })?,
    )?;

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
        lua.create_function(move |lua, (v, args::Flag(on)): (AnyUserData, args::Flag)| {
            let vid = handles::vehicle_arg(&v)?;
            actions::act(lua, &ctx, |api| api.set_vehicle_rc_detonation(vid, on))
        })?,
    )?;
    Ok(())
}

// The `type` of `dlmp.vehicle_model_info`.
fn vehicle_kind_name(kind: crate::sdk::VehicleKind) -> &'static str {
    use crate::sdk::VehicleKind;
    match kind {
        VehicleKind::Car => "car",
        VehicleKind::MonsterTruck => "monster_truck",
        VehicleKind::Quad => "quad",
        VehicleKind::Helicopter => "helicopter",
        VehicleKind::Plane => "plane",
        VehicleKind::Boat => "boat",
        VehicleKind::Train => "train",
        VehicleKind::Bike => "bike",
        VehicleKind::Bicycle => "bicycle",
        VehicleKind::Trailer => "trailer",
    }
}

// The value of handling property `index` from Lua: nil for the model's; abs and the steering flags take a boolean,
// drive_type "fwd" / "rwd" / "awd", every other property a number. The facade checks the range.
fn handling_value(index: usize, value: Value) -> Result<Option<f32>, String> {
    let name = crate::sdk::vehicle_handling_properties()[index];
    Ok(match crate::sdk::vehicle_handling_kind(index) {
        _ if value.is_nil() => None,
        crate::sdk::HandlingKind::Boolean => match value {
            Value::Boolean(on) => Some(if on { 1.0 } else { 0.0 }),
            _ => return Err(format!("{name} takes a boolean or nil")),
        },
        crate::sdk::HandlingKind::DriveType => {
            let drive =
                args::str_value(&value).and_then(|s| crate::sdk::VEHICLE_DRIVE_TYPES.iter().position(|&d| d == &*s));
            match drive {
                Some(drive) => Some(drive as f32),
                None => return Err("drive_type takes \"fwd\", \"rwd\", \"awd\" or nil".into()),
            }
        }
        crate::sdk::HandlingKind::Number => {
            let n = match value {
                Value::Integer(i) => i as f64,
                Value::Number(n) => n,
                _ => return Err(format!("{name} takes a number or nil")),
            };
            // In f64: rounded to f32 first, 1000.00001 or 4.00000001 would pass as 1000 or 4. The bounds are taken as
            // the decimals they were written as: 0.1f32 widened is 0.10000000149, above a Lua 0.1.
            let decimal = |b: f32| b.to_string().parse::<f64>().unwrap_or(f64::from(b));
            let (lo, hi) = crate::protocol::HANDLING_RANGES[index];
            if !(decimal(lo)..=decimal(hi)).contains(&n) || crate::protocol::handling_whole(index) && n.fract() != 0.0 {
                return Err(format!("handling {name} value {n} out of range"));
            }
            Some(n as f32)
        }
    })
}

// A handling profile from a table of property names and values: an unknown name or a value of the wrong kind refuses
// the whole table.
fn handling_profile(t: &Table) -> Result<crate::sdk::HandlingProfile, String> {
    let mut profile = crate::sdk::HandlingProfile::default();
    for pair in t.pairs::<Value, Value>() {
        let (key, value) = pair.map_err(|e| e.to_string())?;
        let Some(name) = args::str_value(&key) else {
            return Err("a handling profile is keyed by property names".into());
        };
        let Some(index) = crate::sdk::vehicle_handling_property(&name) else {
            return Err(format!("unknown handling property {:?}", &*name));
        };
        profile[index] = handling_value(index, value)?;
    }
    Ok(profile)
}
