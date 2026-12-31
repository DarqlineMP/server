//! Arguments of vehicles: specs, damage, doors and winches.

use mlua::{Lua, Table};

use crate::sdk::{VehicleDamage, VehicleDoor, VehicleSpec, VehicleVariant, Winch, WorldScope};

use super::{opt, req};

/// create_vehicle options: `{model, x, y, z, heading = 0, color1 = 0, color2 = 0, clockwise = true, variant?, dirt?,
/// damage_proof = false, respawn_delay = 0, virtual_world?, interior?}`. `heading` is in degrees, `respawn_delay` in seconds; a scope field
/// makes it a scoped vehicle.
pub(crate) fn parse_vehicle(t: &Table) -> mlua::Result<(VehicleSpec, Option<WorldScope>, u32)> {
    let spec = VehicleSpec {
        model: req::<u16>(t, "model")?,
        pos: [req::<f32>(t, "x")?, req::<f32>(t, "y")?, req::<f32>(t, "z")?],
        heading: opt::<f32>(t, "heading", 0.0)?,
        colors: [opt::<u8>(t, "color1", 0)?, opt::<u8>(t, "color2", 0)?],
        clockwise: super::opt_flag(t, "clockwise")?.unwrap_or(true),
        variant: t
            .get::<Option<Vec<u8>>>("variant")?
            .map(|extras| parse_variant(&extras))
            .transpose()?,
        dirt: t.get::<Option<u8>>("dirt")?,
        damage_proof: super::opt_flag(t, "damage_proof")?.unwrap_or(false),
    };
    let scoped = t.contains_key("virtual_world")? || t.contains_key("interior")?;
    let scope = if scoped {
        Some(WorldScope {
            virtual_world: opt::<u32>(t, "virtual_world", 0)?,
            interior: opt::<i32>(t, "interior", 0)?,
            instance: 0,
        })
    } else {
        None
    };
    Ok((spec, scope, opt::<u32>(t, "respawn_delay", 0)?))
}

/// A variant as Lua gives it: the numbers of at most two extras, 1 for `extra1`; an empty list shows none. Whether the
/// model has them is the facade's check.
pub(crate) fn parse_variant(extras: &[u8]) -> mlua::Result<VehicleVariant> {
    if extras.len() > 2 {
        return Err(mlua::Error::RuntimeError("a vehicle shows at most two extras".into()));
    }
    let mut variant = [None; 2];
    for (slot, &extra) in variant.iter_mut().zip(extras) {
        if extra == 0 {
            return Err(mlua::Error::RuntimeError("extras are numbered from 1".into()));
        }
        *slot = Some(extra - 1);
    }
    Ok(variant)
}

/// set_vehicle_damage_status table: `{panels = {7}, doors = {6}, lights = {4}, wheels = {4}}`, each
/// list exactly that long; a missing list is all intact. Ranges are checked by the facade.
pub(crate) fn parse_vehicle_damage(t: &Table) -> mlua::Result<VehicleDamage> {
    fn list<const N: usize>(t: &Table, key: &str) -> mlua::Result<[u8; N]> {
        let Some(values) = t.get::<Option<Vec<u8>>>(key)? else {
            return Ok([0; N]);
        };
        values
            .try_into()
            .map_err(|v: Vec<u8>| mlua::Error::RuntimeError(format!("'{key}' must list {N} values, got {}", v.len())))
    }
    Ok(VehicleDamage {
        panels: list(t, "panels")?,
        doors: list(t, "doors")?,
        lights: list(t, "lights")?,
        wheels: list(t, "wheels")?,
    })
}

/// The Lua names of the vehicle doors, in `VehicleDoor` order.
pub(crate) const VEHICLE_DOORS: [(&str, VehicleDoor); 6] = [
    ("bonnet", VehicleDoor::Bonnet),
    ("boot", VehicleDoor::Boot),
    ("front_left", VehicleDoor::FrontLeft),
    ("front_right", VehicleDoor::FrontRight),
    ("rear_left", VehicleDoor::RearLeft),
    ("rear_right", VehicleDoor::RearRight),
];

/// A door name of `VEHICLE_DOORS`; anything else is a Lua error.
pub(crate) fn parse_vehicle_door(name: &str) -> mlua::Result<VehicleDoor> {
    VEHICLE_DOORS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, d)| *d)
        .ok_or_else(|| {
            mlua::Error::RuntimeError(format!(
                "unknown door '{name}' (bonnet/boot/front_left/front_right/rear_left/rear_right)"
            ))
        })
}

/// The Lua names of the winches.
const WINCHES: [(&str, Winch); 2] = [("magnet", Winch::Magnet), ("small_magnet", Winch::SmallMagnet)];

/// A winch name of `WINCHES`; anything else is a Lua error.
pub(crate) fn parse_winch(name: &str) -> mlua::Result<Winch> {
    WINCHES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, w)| *w)
        .ok_or_else(|| mlua::Error::RuntimeError(format!("unknown winch '{name}' (magnet/small_magnet)")))
}

/// The Lua name of a winch.
pub(crate) fn winch_name(winch: Winch) -> &'static str {
    WINCHES.iter().find(|(_, w)| *w == winch).map_or("", |(n, _)| n)
}

/// A vehicle damage status as the Lua table `parse_vehicle_damage` reads.
pub(crate) fn vehicle_damage_table(lua: &Lua, d: &VehicleDamage) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("panels", d.panels.to_vec())?;
    t.set("doors", d.doors.to_vec())?;
    t.set("lights", d.lights.to_vec())?;
    t.set("wheels", d.wheels.to_vec())?;
    Ok(t)
}
