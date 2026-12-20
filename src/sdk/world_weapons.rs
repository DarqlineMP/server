//! World weapons: hitscan weapons that stand in the world on their own, aim and fire with nobody holding them. See
//! docs/protocol/world.md §WorldWeaponState.

use crate::ids::{PlayerId, VehicleId, WorldWeaponId};
use crate::protocol::{
    MAX_AREA, MAX_WORLD_WEAPON_INTERVAL_MS, MIN_WORLD_WEAPON_INTERVAL_MS, WEAPON_SKILL_STD, is_hitscan_weapon,
    object_rotation_ok, pos_in_world,
};
use crate::send::Send;
use crate::weapons;
use crate::world_scope::WorldScope;
use crate::world_weapons::{WorldWeaponSpec, WorldWeaponTarget};

use super::ServerApi;
use super::error::ApiError;

pub use crate::world_weapons::{MAX_SHOWN_WORLD_WEAPONS, MAX_WORLD_WEAPONS, WORLD_WEAPON_STREAM_DISTANCE};

/// A world weapon as the gamemode places it: a hitscan weapon at `pos`, turned by `rot` (degrees, as an object), in
/// `scope`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldWeaponParams {
    pub weapon: u32,
    pub pos: [f32; 3],
    pub rot: [f32; 3],
    pub scope: WorldScope,
}

/// What a world weapon aims at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WorldWeaponAimTarget {
    Point([f32; 3]),
    Player(PlayerId),
    Vehicle(VehicleId),
}

/// A world weapon as it is: where it stands, what it aims at, whether it fires and how fast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldWeaponView {
    pub weapon: u32,
    pub pos: [f32; 3],
    pub rot: [f32; 3],
    pub scope: WorldScope,
    pub aim: Option<WorldWeaponAimTarget>,
    pub firing: bool,
    /// Time between two shots while it fires, ms.
    pub interval_ms: u32,
}

/// The time a world weapon of `weapon` leaves between two shots unless the gamemode sets one: the game's own at the std
/// tier, ms.
pub fn default_world_weapon_interval(weapon: u32) -> u32 {
    weapons::game_fire_interval(weapon, WEAPON_SKILL_STD).map_or(u32::from(MAX_WORLD_WEAPON_INTERVAL_MS), |i| {
        (i.as_millis() as u32).clamp(
            u32::from(MIN_WORLD_WEAPON_INTERVAL_MS),
            u32::from(MAX_WORLD_WEAPON_INTERVAL_MS),
        )
    })
}

fn interval_ok(ms: u32) -> bool {
    (u32::from(MIN_WORLD_WEAPON_INTERVAL_MS)..=u32::from(MAX_WORLD_WEAPON_INTERVAL_MS)).contains(&ms)
}

impl ServerApi<'_> {
    fn check_world_weapon(params: &WorldWeaponParams) -> Result<(), ApiError> {
        if !is_hitscan_weapon(params.weapon) {
            return Err(ApiError::InvalidWorldWeapon(params.weapon));
        }
        if !params.pos.iter().all(|v| v.is_finite()) || !pos_in_world(params.pos) {
            return Err(ApiError::InvalidWorldWeaponPosition);
        }
        if !object_rotation_ok(params.rot) {
            return Err(ApiError::InvalidWorldWeaponRotation);
        }
        if !(0..=MAX_AREA).contains(&params.scope.interior) {
            return Err(ApiError::InvalidInterior(params.scope.interior));
        }
        Ok(())
    }

    /// Stands a world weapon in the world: it aims nowhere and does not fire until told, and fires at the game's own pace
    /// for the weapon. It is shown to players of its scope within `WORLD_WEAPON_STREAM_DISTANCE`, the nearest
    /// `MAX_SHOWN_WORLD_WEAPONS` of them at once; each of them fires its own copy, and the player a shot hits confirms the
    /// damage. Refused for a weapon that fires no bullet, a pose out of range or past `MAX_WORLD_WEAPONS`.
    pub fn add_world_weapon(&mut self, params: WorldWeaponParams) -> Result<(WorldWeaponId, Vec<Send>), ApiError> {
        Self::check_world_weapon(&params)?;
        let spec = WorldWeaponSpec {
            weapon: params.weapon as u8,
            pos: params.pos,
            rot: params.rot,
            scope: params.scope,
            aim: None,
            firing: false,
            interval_ms: default_world_weapon_interval(params.weapon) as u16,
        };
        let (id, sends) = self
            .roster
            .add_world_weapon(spec)
            .ok_or(ApiError::TooManyWorldWeapons)?;
        Ok((WorldWeaponId(id), sends))
    }

    pub fn remove_world_weapon(&mut self, id: WorldWeaponId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .remove_world_weapon(id.0)
            .ok_or(ApiError::WorldWeaponNotFound(id))
    }

    pub fn world_weapon(&self, id: WorldWeaponId) -> Option<WorldWeaponView> {
        self.roster.world_weapon_spec(id.0).map(|spec| WorldWeaponView {
            weapon: u32::from(spec.weapon),
            pos: spec.pos,
            rot: spec.rot,
            scope: spec.scope,
            aim: spec.aim.map(|aim| match aim {
                WorldWeaponTarget::Point(p) => WorldWeaponAimTarget::Point(p),
                WorldWeaponTarget::Player { id, .. } => WorldWeaponAimTarget::Player(PlayerId(id)),
                WorldWeaponTarget::Vehicle { id, .. } => WorldWeaponAimTarget::Vehicle(VehicleId(id)),
            }),
            firing: spec.firing,
            interval_ms: u32::from(spec.interval_ms),
        })
    }

    // Applies `change` to the world weapon after checking where it leaves it; a change that changes nothing sends nothing.
    fn edit_world_weapon(
        &mut self,
        id: WorldWeaponId,
        change: impl Fn(&mut WorldWeaponSpec),
    ) -> Result<Vec<Send>, ApiError> {
        let mut spec = self
            .roster
            .world_weapon_spec(id.0)
            .ok_or(ApiError::WorldWeaponNotFound(id))?;
        let before = spec;
        change(&mut spec);
        if spec == before {
            return Ok(Vec::new());
        }
        Self::check_world_weapon(&WorldWeaponParams {
            weapon: u32::from(spec.weapon),
            pos: spec.pos,
            rot: spec.rot,
            scope: spec.scope,
        })?;
        self.roster
            .edit_world_weapon(id.0, |s| *s = spec)
            .ok_or(ApiError::WorldWeaponNotFound(id))
    }

    pub fn set_world_weapon_position(&mut self, id: WorldWeaponId, pos: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        self.edit_world_weapon(id, |w| w.pos = pos)
    }

    /// Turns the weapon (degrees, as an object): with no aim it fires along its forward axis.
    pub fn set_world_weapon_rotation(&mut self, id: WorldWeaponId, rot: [f32; 3]) -> Result<Vec<Send>, ApiError> {
        self.edit_world_weapon(id, |w| w.rot = rot)
    }

    /// Aims the weapon at `target`, or along its rotation with `None`. A player or vehicle target is followed as it moves;
    /// the aim ends when that player leaves or the vehicle is removed.
    pub fn set_world_weapon_aim(
        &mut self,
        id: WorldWeaponId,
        target: Option<WorldWeaponAimTarget>,
    ) -> Result<Vec<Send>, ApiError> {
        let aim = match target {
            None => None,
            Some(WorldWeaponAimTarget::Point(p)) if p.iter().all(|v| v.is_finite()) && pos_in_world(p) => {
                Some(WorldWeaponTarget::Point(p))
            }
            Some(WorldWeaponAimTarget::Point(_)) => return Err(ApiError::InvalidPosition),
            // The connection's generation: a client never follows a newcomer that took the id over.
            Some(WorldWeaponAimTarget::Player(player)) => match self.roster.player_token(player.0) {
                Some(token) => Some(WorldWeaponTarget::Player { id: player.0, token }),
                None => return Err(ApiError::PlayerNotFound(player)),
            },
            // The vehicle's life: a client never aims at the copy of a respawn.
            Some(WorldWeaponAimTarget::Vehicle(vehicle)) => match self.roster.vehicle(vehicle.0) {
                Some(v) => Some(WorldWeaponTarget::Vehicle {
                    id: vehicle.0,
                    epoch: v.epoch,
                }),
                None => return Err(ApiError::VehicleNotFound(vehicle)),
            },
        };
        self.edit_world_weapon(id, |w| w.aim = aim)
    }

    /// Makes the weapon fire at its pace on every copy, unlimited, or stop.
    pub fn set_world_weapon_firing(&mut self, id: WorldWeaponId, firing: bool) -> Result<Vec<Send>, ApiError> {
        self.edit_world_weapon(id, |w| w.firing = firing)
    }

    /// Fires one shot on every copy, whether or not it fires at its pace.
    pub fn fire_world_weapon(&mut self, id: WorldWeaponId) -> Result<Vec<Send>, ApiError> {
        self.roster
            .fire_world_weapon(id.0)
            .ok_or(ApiError::WorldWeaponNotFound(id))
    }

    /// Sets the time between two shots while it fires, ms (`MIN_WORLD_WEAPON_INTERVAL_MS..=MAX_WORLD_WEAPON_INTERVAL_MS`),
    /// or the game's own for the weapon with `None`.
    pub fn set_world_weapon_interval(&mut self, id: WorldWeaponId, ms: Option<u32>) -> Result<Vec<Send>, ApiError> {
        let weapon = self
            .roster
            .world_weapon_spec(id.0)
            .ok_or(ApiError::WorldWeaponNotFound(id))?
            .weapon;
        let ms = ms.unwrap_or_else(|| default_world_weapon_interval(u32::from(weapon)));
        if !interval_ok(ms) {
            return Err(ApiError::InvalidWorldWeaponInterval(ms));
        }
        self.edit_world_weapon(id, |w| w.interval_ms = ms as u16)
    }
}
