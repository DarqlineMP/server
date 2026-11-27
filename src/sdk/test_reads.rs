//! Test-only read-backs of world state the gamemode has no getter for. The behavioral suite checks it through the facade,
//! so it does not depend on how the roster keeps that state.

use super::ServerApi;
use crate::ids::{BlipId, PickupId, PlayerId, VehicleId};
use crate::world_elements::BlipSpec;

impl ServerApi<'_> {
    /// The player the server chose to sync `vehicle` while nobody drives it; None while a player drives it, whose own
    /// frames move it.
    pub(crate) fn vehicle_syncer(&self, vehicle: VehicleId) -> Option<PlayerId> {
        self.roster.vehicle_syncer(vehicle.0).map(PlayerId)
    }

    /// Whether `viewer`'s client is shown `vehicle`.
    pub(crate) fn is_vehicle_streamed(&self, viewer: PlayerId, vehicle: VehicleId) -> bool {
        self.roster.is_vehicle_streamed(viewer.0, vehicle.0)
    }

    /// Whether `viewer`'s client is shown player `subject`.
    pub(crate) fn is_player_streamed(&self, viewer: PlayerId, subject: PlayerId) -> bool {
        self.roster.is_player_streamed(viewer.0, subject.0)
    }

    /// Whether `viewer`'s client is shown `pickup`.
    pub(crate) fn is_pickup_streamed(&self, viewer: PlayerId, pickup: PickupId) -> bool {
        self.roster.is_pickup_streamed(viewer.0, pickup.0)
    }

    /// Whether `player` is inside static `pickup` since it last entered it: it enters again only after it leaves.
    pub(crate) fn static_latched(&self, pickup: PickupId, player: PlayerId) -> bool {
        self.roster.static_latched(pickup.0, player.0)
    }

    /// What `blip` shows, as the gamemode last set it.
    pub(crate) fn blip_spec(&self, blip: BlipId) -> Option<BlipSpec> {
        self.roster.blip_spec(blip.0)
    }

    /// The revision of the weapon properties in force, which a shot names.
    pub(crate) fn weapon_properties_rev(&self) -> u16 {
        self.roster.weapon_properties_rev()
    }

    /// The life of `vehicle` a client report names: a report from an earlier life is dropped.
    pub(crate) fn vehicle_epoch(&self, vehicle: VehicleId) -> u8 {
        self.roster.vehicle(vehicle.0).expect("vehicle").epoch
    }

    /// The revision of the gamemode's latest damage set on `vehicle`, which a damage report from a copy that took it names.
    pub(crate) fn vehicle_damage_rev(&self, vehicle: VehicleId) -> u16 {
        self.roster.vehicle(vehicle.0).map_or(0, |v| v.damage_rev)
    }

    /// The serial of the last frame of `vehicle` the server relayed.
    pub(crate) fn vehicle_relay_seq(&self, vehicle: VehicleId) -> u32 {
        self.roster.vehicle(vehicle.0).expect("vehicle").relay_seq
    }

    /// Where the movable part of `vehicle` (a flap, a ladder, a hydraulic pose) is on the server.
    pub(crate) fn vehicle_part(&self, vehicle: VehicleId) -> u16 {
        self.roster.vehicle(vehicle.0).expect("vehicle").part
    }

    /// Whether `vehicle` died in water.
    pub(crate) fn vehicle_drowned(&self, vehicle: VehicleId) -> bool {
        self.roster.vehicle(vehicle.0).expect("vehicle").drowned
    }
}
