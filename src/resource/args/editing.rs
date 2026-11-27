//! Arguments of edit sessions.

use mlua::{Table, Value};

use crate::resource::handles::{colshape_arg, gang_zone_arg, object_arg, pickup_arg, vehicle_arg};
use crate::sdk::{EditEntity, EditParams};

const SELECTED_KINDS: &str = "selected must be an object, vehicle, pickup, gang zone or colshape handle, or false";

pub(crate) fn parse_edit(opts: Option<Table>) -> mlua::Result<EditParams> {
    let Some(t) = opts else {
        return Ok(EditParams::default());
    };
    let selected = match t.get::<Value>("selected")? {
        Value::Nil => None,
        Value::Boolean(false) => Some(None),
        Value::UserData(entity) => {
            let picked = vehicle_arg(&entity)
                .map(EditEntity::Vehicle)
                .or_else(|_| pickup_arg(&entity).map(EditEntity::Pickup))
                .or_else(|_| gang_zone_arg(&entity).map(EditEntity::GangZone))
                .or_else(|_| colshape_arg(&entity).map(EditEntity::Colshape))
                .or_else(|_| object_arg(&entity).map(EditEntity::Object))
                .map_err(|_| mlua::Error::RuntimeError(SELECTED_KINDS.into()))?;
            Some(Some(picked))
        }
        _ => {
            return Err(mlua::Error::RuntimeError(SELECTED_KINDS.into()));
        }
    };
    Ok(EditParams {
        grid: t.get("grid")?,
        angle: t.get("angle")?,
        pick_parent: t.get("pick_parent")?,
        selected,
    })
}
