//! Entities a resource created (`dlmp.create_*`, a loaded map). The creating resource is their cleanup owner: its stop
//! removes the ones still alive, and their events are parented to its resource_root. A record is dropped by any
//! `dlmp.destroy_*` of the entity, whatever the facade answers: its only refusal is an entity already gone, and ids are
//! never reused, so a record never names someone else's entity.

use std::collections::HashMap;

use crate::event::EditEntity;
use crate::sdk::{
    ActorId, ApiError, BlipId, BuildingRemovalId, CheckpointId, ColshapeId, GangZoneId, LabelId, MarkerId, ObjectId,
    PickupId, SeaLevelId, ServerApi, SoundId, TeamId, TrafficLightsId, VehicleId, VoiceChannelId, WorldCeilingsId,
    WorldGameSpeedId, WorldGravityId, WorldMarkerId, WorldPropertiesId, WorldWeaponId,
};
use crate::session::Send;

use super::ResourceId;

/// One entry per kind: the variant, its id and the facade call that removes it.
macro_rules! owned_kinds {
    ($($kind:ident($id:ty) => $remove:ident),* $(,)?) => {
        /// An entity a resource owns.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub(crate) enum Owned {
            $($kind($id)),*
        }

        $(
            impl From<$id> for Owned {
                fn from(id: $id) -> Self {
                    Owned::$kind(id)
                }
            }

            impl OwnedKind for $id {
                fn of(entity: Owned) -> Option<Self> {
                    match entity {
                        Owned::$kind(id) => Some(id),
                        _ => None,
                    }
                }
            }
        )*

        impl Owned {
            /// Removes the entity through the facade.
            pub(crate) fn remove(self, api: &mut ServerApi<'_>) -> Result<Vec<Send>, ApiError> {
                match self {
                    $(Owned::$kind(id) => api.$remove(id).map(Removed::sends)),*
                }
            }
        }
    };
}

owned_kinds! {
    Pickup(PickupId) => remove_pickup,
    Vehicle(VehicleId) => remove_vehicle,
    Label(LabelId) => remove_label,
    Blip(BlipId) => remove_blip,
    Marker(MarkerId) => remove_marker,
    GangZone(GangZoneId) => remove_gang_zone,
    BuildingRemoval(BuildingRemovalId) => remove_building_removal,
    SeaLevel(SeaLevelId) => reset_sea_level,
    WorldGravity(WorldGravityId) => reset_world_gravity,
    WorldProperties(WorldPropertiesId) => reset_world_properties,
    WorldCeilings(WorldCeilingsId) => reset_world_ceilings,
    WorldGameSpeed(WorldGameSpeedId) => reset_world_game_speed,
    TrafficLights(TrafficLightsId) => reset_traffic_lights,
    Checkpoint(CheckpointId) => remove_checkpoint,
    WorldMarker(WorldMarkerId) => remove_world_marker,
    Colshape(ColshapeId) => remove_colshape,
    Object(ObjectId) => remove_object,
    Actor(ActorId) => remove_actor,
    WorldWeapon(WorldWeaponId) => remove_world_weapon,
    Sound(SoundId) => remove_sound,
    Team(TeamId) => remove_team,
    VoiceChannel(VoiceChannelId) => remove_voice_channel,
}

/// The id type of one kind of owned entity.
pub(crate) trait OwnedKind: Copy + Into<Owned> {
    fn of(entity: Owned) -> Option<Self>;
}

/// What a facade removal returns on success, as the packets it sends.
trait Removed {
    fn sends(self) -> Vec<Send>;
}

impl Removed for Vec<Send> {
    fn sends(self) -> Vec<Send> {
        self
    }
}

impl Removed for () {
    fn sends(self) -> Vec<Send> {
        Vec::new()
    }
}

impl Owned {
    /// Whether `dlmp.destroy_*` may leave the streaming pass deferred: the removal's packets do not depend on what
    /// clients are shown (`dispatch::access_deferred`).
    pub(crate) fn defers_streaming(self) -> bool {
        !matches!(self, Owned::Team(_) | Owned::VoiceChannel(_))
    }
}

impl From<EditEntity> for Owned {
    fn from(entity: EditEntity) -> Self {
        match entity {
            EditEntity::Object(id) => id.into(),
            EditEntity::Vehicle(id) => id.into(),
            EditEntity::Pickup(id) => id.into(),
            EditEntity::GangZone(id) => id.into(),
            EditEntity::Colshape(id) => id.into(),
        }
    }
}

/// Owner records by entity: event sources and destroys look one up on the server loop, so a lookup does not scan the
/// records of other entities. The sequence keeps creation order for a stop.
#[derive(Default)]
pub(crate) struct Ownership {
    records: HashMap<Owned, (ResourceId, u64)>,
    next: u64,
}

impl Ownership {
    pub(crate) fn own(&mut self, owner: ResourceId, entity: impl Into<Owned>) {
        self.records.insert(entity.into(), (owner, self.next));
        self.next += 1;
    }

    pub(crate) fn own_all<T: OwnedKind>(&mut self, owner: ResourceId, entities: &[T]) {
        for &entity in entities {
            self.own(owner, entity);
        }
    }

    /// Drops the entity's record, whoever owns it.
    pub(crate) fn release(&mut self, entity: impl Into<Owned>) {
        self.records.remove(&entity.into());
    }

    pub(crate) fn release_all(&mut self, owner: ResourceId) {
        self.records.retain(|_, &mut (r, _)| r != owner);
    }

    pub(crate) fn owner_of(&self, entity: impl Into<Owned>) -> Option<ResourceId> {
        self.records.get(&entity.into()).map(|&(r, _)| r)
    }

    pub(crate) fn owns(&self, owner: ResourceId, entity: impl Into<Owned>) -> bool {
        self.owner_of(entity) == Some(owner)
    }

    pub(crate) fn holds_any(&self, owner: ResourceId) -> bool {
        self.records.values().any(|&(r, _)| r == owner)
    }

    /// Every resource's entities of one kind, in creation order.
    #[cfg(test)]
    pub(crate) fn every<T: OwnedKind>(&self) -> Vec<T> {
        self.in_order(|_| true).into_iter().filter_map(T::of).collect()
    }

    /// The resource's entities, in creation order.
    pub(crate) fn of(&self, owner: ResourceId) -> Vec<Owned> {
        self.in_order(|r| r == owner)
    }

    /// The resource's entities of one kind, in creation order.
    pub(crate) fn ids_of<T: OwnedKind>(&self, owner: ResourceId) -> Vec<T> {
        self.of(owner).into_iter().filter_map(T::of).collect()
    }

    fn in_order(&self, owner: impl Fn(ResourceId) -> bool) -> Vec<Owned> {
        let mut found: Vec<(u64, Owned)> = self
            .records
            .iter()
            .filter(|&(_, &(r, _))| owner(r))
            .map(|(&e, &(_, seq))| (seq, e))
            .collect();
        found.sort_unstable_by_key(|&(seq, _)| seq);
        found.into_iter().map(|(_, e)| e).collect()
    }
}
