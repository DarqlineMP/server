//! The vehicle handle.

use mlua::{AnyUserData, MetaMethod, MultiValue, UserData, UserDataMethods, Value};

use crate::resource::actions;
use crate::resource::args;
use crate::resource::dispatch::{self, SharedDispatch};
use crate::sdk::{TrainView, VehicleId, VehicleView};

use super::players::{LuaPlayer, player_arg};

/// A server-owned vehicle. Reads return the server's spawn state at call time; a removed
/// vehicle yields `nil, err`.
pub(crate) struct LuaVehicle {
    pub id: VehicleId,
    pub ctx: SharedDispatch,
}

impl LuaVehicle {
    // A read that names another vehicle: its handle, nil for none, or nil, err when this vehicle is gone.
    fn vehicle_or_none(&self, lua: &mlua::Lua, found: Option<Option<VehicleId>>) -> mlua::Result<(Value, Value)> {
        match found {
            Some(Some(id)) => Ok((
                Value::UserData(lua.create_userdata(LuaVehicle {
                    id,
                    ctx: self.ctx.clone(),
                })?),
                Value::Nil,
            )),
            Some(None) => Ok((Value::Nil, Value::Nil)),
            None => actions::fail(lua, &format!("vehicle {} not found", self.id.0)),
        }
    }
}

impl UserData for LuaVehicle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaVehicle>().map(|o| o.id == this.id).unwrap_or(false))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| Ok(format!("vehicle:{}", this.id.0)));
        methods.add_method("id", |_, this, ()| Ok(this.id.0));
        methods.add_method("model", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                api.vehicle(this.id).map(|v| v.model)
            })
        });
        // Three values each, or nil, err when the vehicle is gone: position; pitch, roll and heading in degrees; velocity
        // (m/s) and turn velocity (rad/s).
        for (name, read) in [
            ("position", (|v: &VehicleView| v.pos) as fn(&VehicleView) -> [f32; 3]),
            ("rotation", |v: &VehicleView| v.rotation),
            ("velocity", |v: &VehicleView| v.velocity),
            ("turn_velocity", |v: &VehicleView| v.turn_velocity),
        ] {
            methods.add_method(name, move |lua, this, ()| {
                match dispatch::read(&this.ctx, |api| api.vehicle(this.id))? {
                    Some(v) => Ok(MultiValue::from_vec(
                        read(&v).iter().map(|&x| Value::Number(x.into())).collect(),
                    )),
                    None => {
                        let (a, b) = actions::fail(lua, &format!("vehicle {} not found", this.id.0))?;
                        Ok(MultiValue::from_vec(vec![a, b]))
                    }
                }
            });
        }
        methods.add_method("heading", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                api.vehicle(this.id).map(|v| v.heading)
            })
        });
        // Who sits in `seat` (0 = driver): a player handle, nil for an empty seat, or nil, err when the vehicle is gone.
        // The player driving this RC remotely: a player handle, nil for none, or nil, err when the vehicle is gone.
        methods.add_method("remote_controller", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.vehicle(this.id))? {
                Some(v) => match v.remote {
                    Some(pid) => Ok((
                        Value::UserData(lua.create_userdata(LuaPlayer::new(pid, &this.ctx))?),
                        Value::Nil,
                    )),
                    None => Ok((Value::Nil, Value::Nil)),
                },
                None => actions::fail(lua, &format!("vehicle {} not found", this.id.0)),
            }
        });
        // The last player at its wheel: a player handle, nil once that player left, or nil, err when the vehicle is gone.
        methods.add_method("last_driver", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.vehicle(this.id))? {
                Some(v) => match v.last_driver {
                    Some(pid) => Ok((
                        Value::UserData(lua.create_userdata(LuaPlayer::new(pid, &this.ctx))?),
                        Value::Nil,
                    )),
                    None => Ok((Value::Nil, Value::Nil)),
                },
                None => actions::fail(lua, &format!("vehicle {} not found", this.id.0)),
            }
        });
        methods.add_method("occupant_count", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                api.vehicle(this.id).map(|v| Value::Integer(v.occupant_count as i64))
            })
        });
        methods.add_method("occupant", |lua, this, seat: u8| {
            let found = dispatch::read(&this.ctx, |api| {
                api.vehicle(this.id).map(|_| api.vehicle_occupant(this.id, seat))
            })?;
            match found {
                Some(Some(pid)) => Ok((
                    Value::UserData(lua.create_userdata(LuaPlayer::new(pid, &this.ctx))?),
                    Value::Nil,
                )),
                Some(None) => Ok((Value::Nil, Value::Nil)),
                None => actions::fail(lua, &format!("vehicle {} not found", this.id.0)),
            }
        });
        // Color indices: color1, color2 (two values), or nil, err when the vehicle is gone.
        methods.add_method("colors", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.vehicle(this.id))? {
                Some(v) => Ok((Value::Integer(v.colors[0].into()), Value::Integer(v.colors[1].into()))),
                None => actions::fail(lua, &format!("vehicle {} not found", this.id.0)),
            }
        });
        // Health as its controlling player reports it (0 once it blew up).
        methods.add_method("health", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                api.vehicle(this.id).map(|v| v.health)
            })
        });
        // True once it blew up, until it is respawned.
        methods.add_method("is_wrecked", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                api.vehicle(this.id).map(|v| v.wrecked)
            })
        });
        // The server-owned params - engine and lights on, doors locked, alarm sounding, siren on or present.
        for (name, read) in [
            ("engine", (|v: &VehicleView| v.engine) as fn(&VehicleView) -> bool),
            ("lights", |v: &VehicleView| v.lights),
            ("is_locked", |v: &VehicleView| v.locked),
            ("rc_detonation", |v: &VehicleView| v.rc_detonation),
            ("alarm", |v: &VehicleView| v.alarm),
            ("siren", |v: &VehicleView| v.siren),
            ("has_siren", |v: &VehicleView| v.has_siren),
            ("is_frozen", |v: &VehicleView| v.frozen),
        ] {
            methods.add_method(name, move |lua, this, ()| {
                actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                    api.vehicle(this.id).map(|v| read(&v))
                })
            });
        }
        // Tuning: the parts it carries (by kind), paintjob, plate and dirt (nil when the game's own), taxi light.
        methods.add_method("components", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.vehicle(this.id))? {
                Some(v) => {
                    let list: Vec<u16> = v.components.iter().copied().filter(|&c| c != 0).collect();
                    Ok((Value::Table(lua.create_sequence_from(list)?), Value::Nil))
                }
                None => actions::fail(lua, &format!("vehicle {} not found", this.id.0)),
            }
        });
        methods.add_method("paintjob", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                api.vehicle(this.id)
                    .map(|v| v.paintjob.map_or(Value::Nil, |p| Value::Integer(p.into())))
            })
        });
        methods.add_method("plate", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.vehicle(this.id))? {
                Some(v) => match v.plate {
                    Some(p) => Ok((
                        Value::String(lua.create_string(String::from_utf8_lossy(&p).trim_end())?),
                        Value::Nil,
                    )),
                    None => Ok((Value::Nil, Value::Nil)),
                },
                None => actions::fail(lua, &format!("vehicle {} not found", this.id.0)),
            }
        });
        methods.add_method("dirt", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                api.vehicle(this.id)
                    .map(|v| v.dirt.map_or(Value::Nil, |d| Value::Integer(d.into())))
            })
        });
        methods.add_method("nitro_charges", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                api.vehicle(this.id).map(|v| v.nitro)
            })
        });
        methods.add_method("handling", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.vehicle(this.id))? {
                Some(v) => {
                    let t = lua.create_table()?;
                    for (i, (&name, &value)) in crate::sdk::vehicle_handling_properties()
                        .iter()
                        .zip(v.handling.iter())
                        .enumerate()
                    {
                        match i {
                            crate::protocol::HANDLING_ABS => t.set(name, value != 0.0)?,
                            crate::protocol::HANDLING_GEARS => t.set(name, value as i64)?,
                            _ => t.set(name, value)?,
                        }
                    }
                    Ok((Value::Table(t), Value::Nil))
                }
                None => actions::fail(lua, &format!("vehicle {} not found", this.id.0)),
            }
        });
        methods.add_method("taxi_light", |lua, this, ()| {
            actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                api.vehicle(this.id).map(|v| v.taxi_light)
            })
        });
        methods.add_method("door", |lua, this, door: String| {
            let door = args::parse_vehicle_door(&door)?;
            actions::read_or_gone(lua, &this.ctx, ("vehicle", this.id.0), |api| {
                api.vehicle(this.id).map(|v| v.doors_open[door as usize])
            })
        });
        // Whether it is locked to one player (that player's own lock if set, else the vehicle's), and whether that player
        // sees its objective marker.
        methods.add_method("is_locked_for", |lua, this, p: AnyUserData| {
            let pid = player_arg(&p)?;
            match dispatch::read(&this.ctx, |api| api.vehicle_locked_for(this.id, pid))? {
                Ok(locked) => Ok((Value::Boolean(locked), Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        });
        methods.add_method("objective", |lua, this, p: AnyUserData| {
            let pid = player_arg(&p)?;
            match dispatch::read(&this.ctx, |api| api.vehicle_objective(this.id, pid))? {
                Ok(on) => Ok((Value::Boolean(on), Value::Nil)),
                Err(e) => actions::fail(lua, &e.to_string()),
            }
        });
        // The vehicle it tows / the vehicle towing it: a vehicle handle, nil for none, or nil, err when it is gone.
        methods.add_method("trailer", |lua, this, ()| {
            let found = dispatch::read(&this.ctx, |api| {
                api.vehicle(this.id).map(|_| api.vehicle_trailer(this.id))
            })?;
            this.vehicle_or_none(lua, found)
        });
        methods.add_method("tractor", |lua, this, ()| {
            let found = dispatch::read(&this.ctx, |api| api.vehicle(this.id).map(|v| v.tractor))?;
            this.vehicle_or_none(lua, found)
        });
        // The vehicle its winch carries / the helicopter carrying it: as `trailer` / `tractor`.
        methods.add_method("cargo", |lua, this, ()| {
            let found = dispatch::read(&this.ctx, |api| {
                api.vehicle(this.id).map(|_| api.vehicle_cargo(this.id))
            })?;
            this.vehicle_or_none(lua, found)
        });
        methods.add_method("lifter", |lua, this, ()| {
            let found = dispatch::read(&this.ctx, |api| api.vehicle(this.id).map(|v| v.lifter))?;
            this.vehicle_or_none(lua, found)
        });
        // Its winch: "magnet", "small_magnet", nil for none, or nil, err when it is gone.
        methods.add_method("winch", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.vehicle(this.id))? {
                Some(v) => {
                    let winch = match v.winch {
                        Some(w) => Value::String(lua.create_string(args::winch_name(w))?),
                        None => Value::Nil,
                    };
                    Ok((winch, Value::Nil))
                }
                None => actions::fail(lua, &format!("vehicle {} not found", this.id.0)),
            }
        });
        // A train's speed (km/h where it faces, negative = backing), whether it faces along its track and whether it is
        // off its rails; nil, err for another vehicle.
        for (name, read) in [
            (
                "train_speed",
                (|t: &TrainView| Value::Number(f64::from(t.speed_kmh))) as fn(&TrainView) -> Value,
            ),
            ("train_clockwise", |t: &TrainView| Value::Boolean(t.clockwise)),
            ("is_derailed", |t: &TrainView| Value::Boolean(t.derailed)),
        ] {
            methods.add_method(name, move |lua, this, ()| {
                match dispatch::read(&this.ctx, |api| api.vehicle(this.id))? {
                    Some(VehicleView { train: Some(t), .. }) => Ok((read(&t), Value::Nil)),
                    Some(_) => actions::fail(lua, &format!("vehicle {} is not a train", this.id.0)),
                    None => actions::fail(lua, &format!("vehicle {} not found", this.id.0)),
                }
            });
        }
        // The visible damage {panels, doors, lights, wheels} as its controlling player reports it.
        methods.add_method("damage_status", |lua, this, ()| {
            match dispatch::read(&this.ctx, |api| api.vehicle(this.id))? {
                Some(v) => Ok((Value::Table(args::vehicle_damage_table(lua, &v.damage)?), Value::Nil)),
                None => actions::fail(lua, &format!("vehicle {} not found", this.id.0)),
            }
        });
    }
}

/// Extracts the `VehicleId` out of a vehicle handle argument.
pub(crate) fn vehicle_arg(ud: &AnyUserData) -> mlua::Result<VehicleId> {
    ud.borrow::<LuaVehicle>()
        .map(|v| v.id)
        .map_err(|_| mlua::Error::RuntimeError("expected a vehicle handle".into()))
}
