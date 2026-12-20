//! `dlmp` bindings: the lists of the entities the calling resource made, one function per kind.

use super::*;
use crate::sdk::{
    ActorId, BlipId, BuildingRemovalId, CheckpointId, ColshapeId, GangZoneId, LabelId, MarkerId, ObjectId, PickupId,
    SoundId, TeamId, VoiceChannelId, WorldMarkerId, WorldWeaponId,
};

/// Where a list is installed: the calling resource and the host wiring its function reads.
type At<'a> = (ResourceId, &'a SharedRegistries, &'a SharedDispatch);

/// `dlmp.<name>()`: the calling resource's live entities of one kind, oldest first. An owner record outlives an entity
/// that went with its player, parent or entity, so `live` keeps the ids the facade still finds.
fn install_list<T: OwnedKind + 'static, H: mlua::UserData + 'static>(
    lua: &Lua,
    dlmp: &Table,
    name: &str,
    (owner, registries, dispatch): At<'_>,
    live: impl Fn(&ServerApi<'_>, Vec<T>) -> Vec<T> + 'static,
    handle: fn(T, SharedDispatch) -> H,
) -> mlua::Result<()> {
    let reg = registries.clone();
    let ctx = dispatch.clone();
    dlmp.set(
        name,
        lua.create_function(move |lua, ()| {
            let owned = reg.borrow().owned.ids_of::<T>(owner);
            let live = dispatch::read(&ctx, |api| live(api, owned))?;
            lua.create_sequence_from(live.into_iter().map(|e| handle(e, ctx.clone())))
        })?,
    )
}

/// Confirms each id with a lookup of its own, for a kind whose family stays small enough to scan once per id.
fn each<T: Copy>(alive: fn(&ServerApi<'_>, T) -> bool) -> impl Fn(&ServerApi<'_>, Vec<T>) -> Vec<T> {
    move |api, ids| ids.into_iter().filter(|&e| alive(api, e)).collect()
}

pub(super) fn install(
    lua: &Lua,
    dlmp: &Table,
    id: ResourceId,
    registries: &SharedRegistries,
    dispatch: &SharedDispatch,
) -> mlua::Result<()> {
    let at: At<'_> = (id, registries, dispatch);
    install_list(
        lua,
        dlmp,
        "objects",
        at,
        each(|api, e: ObjectId| api.object_exists(e)),
        |id, ctx| LuaObject { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "actors",
        at,
        each(|api, e: ActorId| api.actor(e).is_some()),
        |id, ctx| LuaActor { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "pickups",
        at,
        each(|api, e: PickupId| api.pickup(e).is_some()),
        |id, ctx| LuaPickup { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "labels",
        at,
        each(|api, e: LabelId| api.label(e).is_some()),
        |id, ctx| LuaLabel { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "blips",
        at,
        each(|api, e: BlipId| api.blip(e).is_some()),
        |id, ctx| LuaBlip { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "objective_markers",
        at,
        each(|api, e: MarkerId| api.marker(e).is_some()),
        |id, ctx| LuaMarker { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "world_markers",
        at,
        each(|api, e: WorldMarkerId| api.world_marker(e).is_some()),
        |id, ctx| LuaWorldMarker { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "gang_zones",
        at,
        each(|api, e: GangZoneId| api.gang_zone(e).is_some()),
        |id, ctx| LuaGangZone { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "checkpoints",
        at,
        |api, ids: Vec<CheckpointId>| api.live_checkpoints(ids),
        |id, ctx| LuaCheckpoint { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "colshapes",
        at,
        each(|api, e: ColshapeId| api.colshape_exists(e)),
        |id, ctx| LuaColshape { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "weapons",
        at,
        each(|api, e: WorldWeaponId| api.world_weapon(e).is_some()),
        |id, ctx| LuaWorldWeapon { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "sounds",
        at,
        each(|api, e: SoundId| api.sound(e).is_some()),
        |id, ctx| LuaSound { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "teams",
        at,
        each(|api, e: TeamId| api.team(e).is_some()),
        |id, ctx| LuaTeam { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "voice_channels",
        at,
        each(|api, e: VoiceChannelId| api.voice_channel(e).is_some()),
        |id, ctx| LuaVoiceChannel { id, ctx },
    )?;
    install_list(
        lua,
        dlmp,
        "building_removals",
        at,
        each(|api, e: BuildingRemovalId| api.building_removal_exists(e)),
        |id, _| LuaBuildingRemoval { id },
    )?;

    // Effects hold no owner record: one may end by itself any time, so the facade lists them by owner.
    let ctx = dispatch.clone();
    dlmp.set(
        "effects",
        lua.create_function(move |lua, ()| {
            let live = dispatch::read(&ctx, |api| api.effects_of(EffectOwner(id.0)))?;
            lua.create_sequence_from(live.into_iter().map(|id| LuaEffect { id, ctx: ctx.clone() }))
        })?,
    )?;
    Ok(())
}
