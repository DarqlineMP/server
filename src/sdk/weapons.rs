//! Weapons and damage: inventory, skills, drive-by, damage rules, explosions and fire.

use crate::ids::{PlayerId, VehicleId};
use crate::protocol::pos_in_world;
use crate::protocol::{
    DRIVEBY_ON_FOOT, GAME_DAMAGE_MULTIPLIER, GLITCH_FAST_FIRE, GLITCH_QUICK_RELOAD, MAX_AREA, MAX_DRIVEBY_INTERVAL_MS,
    MAX_EXPLOSION_TYPE, MAX_PROJECTILE_SPEED, MAX_WEAPON_AMMO, MAX_WEAPON_SKILL, MAX_WEAPON_TYPE,
    MIN_DRIVEBY_INTERVAL_MS, WEAPON_PROPERTIES, WEAPON_ROCKET, WEAPON_ROCKET_HS, WEAPON_SKILL_COUNT,
    damage_multiplier_index, damage_multiplier_ok, extinguish_radius_ok, fire_size_ok, is_server_projectile_weapon,
    is_valid_weapon_type, weapon_has_properties,
};
use crate::roster::{DetonateError, EffectError, Grant, ProjectileLaunch, ReloadError, STEPS_PER_SECOND, WeaponAction};
use crate::send::Send;
use crate::weapons::{self, WeaponPropertyError};
use crate::world_scope::WorldScope;

use super::ServerApi;
use super::error::ApiError;
use super::lookup::{FindError, FindTarget, find_named};

/// The weapon glitches a gamemode allows or forbids, by the names it uses, each with its bit.
const GLITCH_NAMES: [(&str, u8); 2] = [("fast_fire", GLITCH_FAST_FIRE), ("quick_reload", GLITCH_QUICK_RELOAD)];

fn glitch_bit(name: &str) -> Result<u8, ApiError> {
    GLITCH_NAMES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|&(_, bit)| bit)
        .ok_or(ApiError::UnknownGlitch)
}

/// A weapon type as `weapon_info` describes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponInfo {
    pub name: &'static str,
    /// The inventory slot `give_weapon` puts it in; None for a type no player is given: the fist, a projectile, a
    /// cause of damage.
    pub slot: Option<usize>,
}

/// The name and slot of weapon type `weapon`: a weapon, the fist (0), a projectile of a weapon (19 ..= 21) or a cause
/// of damage that `player_damage` and `player_death` report (49 ..= 54); None for any other type.
pub fn weapon_info(weapon: u32) -> Option<WeaponInfo> {
    Some(WeaponInfo {
        name: weapons::name(weapon)?,
        slot: weapons::slot_for(weapon),
    })
}

/// The weapon a player can be given that a command argument names: digits alone are its type, other text a name
/// compared by its letters and digits without case, the whole name first, then, for text with a letter, the part of
/// exactly one name.
pub fn find_weapon(text: &str) -> Result<u32, FindError> {
    let givable = (0..=MAX_WEAPON_TYPE).filter(|&w| is_valid_weapon_type(w));
    find_named(
        FindTarget::Weapon,
        text,
        is_valid_weapon_type,
        givable.filter_map(|w| Some((w, weapons::name(w)?.to_string()))),
    )
}

/// Every weapon property a gamemode sets (`set_weapon_property`), in wire order.
pub fn weapon_property_names() -> &'static [&'static str] {
    &weapons::PROPERTY_NAMES
}

/// The index of weapon property `name` in `weapon_property_names`.
pub fn weapon_property_index(name: &str) -> Option<usize> {
    weapons::PROPERTY_NAMES.iter().position(|&p| p == name)
}

/// The world a gamemode explosion or fire is in: each field left out is the creator's, else the main world's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EffectScope {
    pub virtual_world: Option<u32>,
    pub interior: Option<i32>,
}

/// A projectile the gamemode launches (`create_projectile`): `direction` of any length, `speed` in m/s, a heat-seeking
/// rocket's `target`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectileSpec {
    pub weapon: u32,
    pub pos: [f32; 3],
    pub direction: Option<[f32; 3]>,
    pub speed: Option<f32>,
    pub target: Option<VehicleId>,
}

/// The fastest a projectile of `create_projectile` starts, m/s.
pub const MAX_PROJECTILE_START_SPEED: f32 = MAX_PROJECTILE_SPEED * STEPS_PER_SECOND;

/// The speed a projectile starts at when none is given, m/s: a rocket's and a heat-seeking rocket's launch speed in the
/// game; anything else is dropped.
pub const fn default_projectile_speed(weapon: u32) -> f32 {
    match weapon {
        WEAPON_ROCKET => 20.0,
        WEAPON_ROCKET_HS => 10.0,
        _ => 0.0,
    }
}

/// The direction a projectile without one takes: straight down, as a dropped one falls.
const DROP_DIRECTION: [f32; 3] = [0.0, 0.0, -1.0];

/// Fire size `create_fire` takes when none is given.
pub const DEFAULT_FIRE_SIZE: f32 = 1.8;
/// Radius `extinguish_fire` takes when none is given, meters.
pub const DEFAULT_EXTINGUISH_RADIUS: f32 = 1.0;

impl From<WorldScope> for EffectScope {
    fn from(scope: WorldScope) -> Self {
        Self {
            virtual_world: Some(scope.virtual_world),
            interior: Some(scope.interior),
        }
    }
}

// The sends of a gamemode explosion or fire, or why the roster refused its creator.
fn effect_sends(result: Result<Vec<Send>, EffectError>, creator: Option<PlayerId>) -> Result<Vec<Send>, ApiError> {
    result.map_err(|e| {
        let id = creator.expect("only a creator is refused");
        match e {
            EffectError::PlayerNotFound => ApiError::PlayerNotFound(id),
            EffectError::PlayerNotSpawned => ApiError::PlayerNotSpawned(id),
            EffectError::OtherWorld => ApiError::PlayerInOtherWorld(id),
        }
    })
}

impl ServerApi<'_> {
    /// Gives a weapon (validated id and ammo, allowed by the gamemode); `set_as_current` equips it (never the parachute). The
    /// server store commits it with the game's give semantics (ADR 0024).
    pub fn give_weapon(
        &mut self,
        id: PlayerId,
        weapon_type: u32,
        ammo: u32,
        set_as_current: bool,
    ) -> Result<Send, ApiError> {
        if is_valid_weapon_type(weapon_type) && !self.roster.weapon_allowed(weapon_type) {
            return Err(ApiError::WeaponNotAllowed(weapon_type));
        }
        self.grant(
            id,
            Grant::Weapon {
                weapon_type,
                ammo,
                set_as_current,
            },
        )
    }

    /// Removes one weapon (fists if held); the store mirrors it, and removing an absent weapon is a no-op on both sides.
    pub fn take_weapon(&mut self, id: PlayerId, weapon_type: u32) -> Result<Send, ApiError> {
        if !is_valid_weapon_type(weapon_type) {
            return Err(ApiError::InvalidWeapon(weapon_type));
        }
        self.weapon_action(id, WeaponAction::Take { weapon_type })
    }

    /// Sets a weapon's TOTAL ammo and optionally its clip (`None` keeps the client's clip <= total clamp). Validates the id,
    /// `ammo <= MAX_WEAPON_AMMO` and `clip <= ammo`; a weapon not held is a no-op on both sides.
    pub fn set_ammo(&mut self, id: PlayerId, weapon_type: u32, ammo: u32, clip: Option<u16>) -> Result<Send, ApiError> {
        if !is_valid_weapon_type(weapon_type) {
            return Err(ApiError::InvalidWeapon(weapon_type));
        }
        if ammo > MAX_WEAPON_AMMO {
            return Err(ApiError::InvalidAmmo(ammo));
        }
        if let Some(c) = clip
            && (c == crate::protocol::AMMO_CLIP_UNSET || u32::from(c) > ammo)
        {
            return Err(ApiError::InvalidClipAmmo(c));
        }
        self.weapon_action(
            id,
            WeaponAction::SetAmmo {
                weapon_type,
                ammo,
                clip,
            },
        )
    }

    /// Removes ALL of a player's weapons on its reliable lane: the recipient wipes its inventory and
    /// ends up unarmed. No validation needed (no payload).
    pub fn clear_weapons(&mut self, id: PlayerId) -> Result<Send, ApiError> {
        self.weapon_action(id, WeaponAction::Clear)
    }

    /// Holds a weapon by type if owned; 0 = fists (always allowed, unlike `give_weapon`).
    pub fn set_armed_weapon(&mut self, id: PlayerId, weapon_type: u32) -> Result<Send, ApiError> {
        if weapon_type != 0 && !is_valid_weapon_type(weapon_type) {
            return Err(ApiError::InvalidWeapon(weapon_type));
        }
        self.weapon_action(id, WeaponAction::SetArmed { weapon_type })
    }

    /// Makes a living player on foot reload the hitscan weapon it holds, with the game's reload animation and time.
    pub fn reload_weapon(&mut self, id: PlayerId) -> Result<Send, ApiError> {
        self.roster.reload_weapon(id.0).map_err(|e| match e {
            ReloadError::PlayerNotFound => ApiError::PlayerNotFound(id),
            ReloadError::PlayerNotSpawned => ApiError::PlayerNotSpawned(id),
            ReloadError::PlayerNotAlive => ApiError::PlayerNotAlive(id),
            ReloadError::PlayerInVehicle => ApiError::PlayerInVehicle(id),
            ReloadError::NothingToReload => ApiError::NothingToReload(id),
            ReloadError::QueueFull => ApiError::ReliableQueueFull,
        })
    }

    /// Sets one weapon-skill slot (`skill` 0..=10, `value` 0..=1000) and re-broadcasts the `PlayerSkills` snapshot to
    /// everyone. Stored across respawn, valid in PreSpawn or dead. Read back via `PlayerView.skills`.
    pub fn set_weapon_skill(&mut self, id: PlayerId, skill: u8, value: u16) -> Result<Vec<Send>, ApiError> {
        if usize::from(skill) >= WEAPON_SKILL_COUNT {
            return Err(ApiError::InvalidSkillIndex(skill));
        }
        if value > MAX_WEAPON_SKILL {
            return Err(ApiError::InvalidSkillValue(value));
        }
        if !self.roster.set_weapon_skill(id.0, usize::from(skill), value) {
            return Err(ApiError::PlayerNotFound(id));
        }
        Ok(self.roster.broadcast_skills(id.0))
    }

    /// Blows up the satchels a spawned player threw, on every copy, as its detonator would; the player keeps its
    /// detonator. Raises no `player_detonate_satchels`.
    pub fn detonate_satchels(&mut self, id: PlayerId) -> Result<Vec<Send>, ApiError> {
        match self.roster.detonate_satchels(id.0) {
            Ok(sends) => Ok(sends),
            Err(DetonateError::PlayerNotFound) => Err(ApiError::PlayerNotFound(id)),
            Err(DetonateError::PlayerNotSpawned) => Err(ApiError::PlayerNotSpawned(id)),
            Err(DetonateError::NoSatchels) => Err(ApiError::NoSatchels(id)),
        }
    }

    /// An explosion of the game's type `kind` (0..=`MAX_EXPLOSION_TYPE`) at `pos`: every spawned player in its scope
    /// blows it up natively, so it hurts players and vehicles there as the game's own would. `creator`, a spawned player
    /// in that scope, is credited with what it hurts. A `scope` field left out is the creator's, else the main world's.
    pub fn create_explosion(
        &mut self,
        pos: [f32; 3],
        kind: u8,
        scope: EffectScope,
        creator: Option<PlayerId>,
    ) -> Result<Vec<Send>, ApiError> {
        if !pos.iter().all(|v| v.is_finite()) || !pos_in_world(pos) {
            return Err(ApiError::InvalidExplosionPosition);
        }
        if kind > MAX_EXPLOSION_TYPE {
            return Err(ApiError::InvalidExplosionType(kind));
        }
        let scope = self.effect_scope(scope, creator)?;
        let result = self.roster.create_explosion(pos, kind, scope, creator.map(|id| id.0));
        effect_sends(result, creator)
    }

    /// A projectile of the game's type `spec.weapon` (`is_server_projectile_weapon`) launched from `spec.pos` along
    /// `spec.direction` at `spec.speed`: every spawned player in its scope creates it natively, so it flies, homes on a
    /// heat-seeking rocket's `target` and blows up as the game's own. `creator`, a spawned player in that scope, is
    /// credited with what it hurts. A rocket needs a direction; anything else without one drops straight down. A `scope`
    /// field left out is the creator's, else the main world's.
    pub fn create_projectile(
        &mut self,
        spec: ProjectileSpec,
        scope: EffectScope,
        creator: Option<PlayerId>,
    ) -> Result<Vec<Send>, ApiError> {
        let ProjectileSpec {
            weapon,
            pos,
            direction,
            speed,
            target,
        } = spec;
        if !is_server_projectile_weapon(weapon) {
            return Err(ApiError::InvalidProjectileType(weapon));
        }
        if !pos.iter().all(|v| v.is_finite()) || !pos_in_world(pos) {
            return Err(ApiError::InvalidProjectilePosition);
        }
        let rocket = matches!(weapon, WEAPON_ROCKET | WEAPON_ROCKET_HS);
        let direction = match direction {
            Some(d) => {
                let len = d.iter().map(|v| v * v).sum::<f32>().sqrt();
                if !len.is_finite() || len <= f32::EPSILON {
                    return Err(ApiError::InvalidProjectileDirection);
                }
                d.map(|v| v / len)
            }
            None if rocket => return Err(ApiError::InvalidProjectileDirection),
            None => DROP_DIRECTION,
        };
        let speed = speed.unwrap_or(default_projectile_speed(weapon));
        if !(0.0..=MAX_PROJECTILE_START_SPEED).contains(&speed) {
            return Err(ApiError::InvalidProjectileSpeed(speed));
        }
        let scope = self.effect_scope(scope, creator)?;
        let target = match target {
            None => None,
            Some(_) if weapon != WEAPON_ROCKET_HS => return Err(ApiError::ProjectileTargetNotHoming(weapon)),
            Some(id) => {
                let v = self.roster.vehicle(id.0).ok_or(ApiError::VehicleNotFound(id))?;
                if v.scope != scope {
                    return Err(ApiError::TargetInOtherWorld(id));
                }
                if v.wrecked {
                    return Err(ApiError::VehicleWrecked(id));
                }
                Some((id.0, v.epoch))
            }
        };
        let launch = ProjectileLaunch {
            weapon: weapon as u8,
            origin: pos,
            velocity: direction.map(|v| v * speed / STEPS_PER_SECOND),
            forward: if rocket { direction } else { [0.0; 3] },
            target,
        };
        let result = self.roster.create_projectile(launch, scope, creator.map(|id| id.0));
        effect_sends(result, creator)
    }

    /// A fire of strength `size` (`MIN_FIRE_SIZE..=MAX_FIRE_SIZE`; the larger, the bigger and the longer it burns) at
    /// `pos`: every spawned player in its scope lights it natively and burns it on its own, so it hurts players there as
    /// the game's own fire would; it does not spread. `creator`, a spawned player in that scope, is credited with what it
    /// burns. A `scope` field left out is the creator's, else the main world's.
    pub fn create_fire(
        &mut self,
        pos: [f32; 3],
        size: f32,
        scope: EffectScope,
        creator: Option<PlayerId>,
    ) -> Result<Vec<Send>, ApiError> {
        if !pos.iter().all(|v| v.is_finite()) || !pos_in_world(pos) {
            return Err(ApiError::InvalidFirePosition);
        }
        if !fire_size_ok(size) {
            return Err(ApiError::InvalidFireSize(size));
        }
        let scope = self.effect_scope(scope, creator)?;
        let result = self.roster.create_fire(pos, size, scope, creator.map(|id| id.0));
        effect_sends(result, creator)
    }

    /// Puts out, on every spawned player's copy in `scope` (a field left out is the main world's), the fires within
    /// `radius` meters (above 0, at most `MAX_EXTINGUISH_RADIUS`) of `pos`; a burning player keeps burning
    /// (`set_on_fire`).
    pub fn extinguish_fire(&mut self, pos: [f32; 3], radius: f32, scope: EffectScope) -> Result<Vec<Send>, ApiError> {
        if !pos.iter().all(|v| v.is_finite()) || !pos_in_world(pos) {
            return Err(ApiError::InvalidFirePosition);
        }
        if !extinguish_radius_ok(radius) {
            return Err(ApiError::InvalidExtinguishRadius(radius));
        }
        let scope = self.effect_scope(scope, None)?;
        Ok(self.roster.extinguish_fire(pos, radius, scope))
    }

    // The world of a gamemode explosion or fire: each field left out is `creator`'s, else the main world's.
    fn effect_scope(&self, scope: EffectScope, creator: Option<PlayerId>) -> Result<WorldScope, ApiError> {
        let base = match creator {
            Some(id) => {
                let view = self.player(id).ok_or(ApiError::PlayerNotFound(id))?;
                WorldScope {
                    virtual_world: view.virtual_world,
                    interior: view.interior,
                    instance: 0,
                }
            }
            None => WorldScope::default(),
        };
        let scope = WorldScope {
            virtual_world: scope.virtual_world.unwrap_or(base.virtual_world),
            interior: scope.interior.unwrap_or(base.interior),
            instance: 0,
        };
        if !(0..=MAX_AREA).contains(&scope.interior) {
            return Err(ApiError::InvalidInterior(scope.interior));
        }
        Ok(scope)
    }

    // Shared funnel for the inventory mutations (take/set-ammo/clear/set-armed): each verb validates its own
    // weapon/ammo range above, then enqueues the recipient-implicit packet. Private — callers use the named verbs.
    fn weapon_action(&mut self, id: PlayerId, action: WeaponAction) -> Result<Send, ApiError> {
        self.roster.weapon_action(id.0, action).map_err(ApiError::reliable(id))
    }

    /// Sets the drive-by fire interval of a drive-by weapon (ms between shots; `None` = its on-foot rate, the default) and
    /// sends it to every client. Server-wide like `set_vehicle_jacking`. Validated.
    pub fn set_driveby_interval(&mut self, weapon: u32, ms: Option<u32>) -> Result<Vec<Send>, ApiError> {
        if weapons::driveby_index(weapon).is_none() {
            return Err(ApiError::InvalidDriveByWeapon(weapon));
        }
        let ms = match ms {
            None => DRIVEBY_ON_FOOT,
            Some(ms) => u16::try_from(ms)
                .ok()
                .filter(|v| (MIN_DRIVEBY_INTERVAL_MS..=MAX_DRIVEBY_INTERVAL_MS).contains(v))
                .ok_or(ApiError::InvalidDriveByInterval(ms))?,
        };
        Ok(self.roster.set_driveby_interval(weapon, ms).into_iter().collect())
    }

    /// The mode's drive-by fire interval of `weapon` (ms), None for its on-foot rate or a weapon without drive-by.
    pub fn driveby_interval(&self, weapon: u32) -> Option<u32> {
        self.roster.driveby_interval(weapon).map(u32::from)
    }

    /// Sets the multiplier of the damage every player takes from class `weapon` (`DAMAGE_MULTIPLIER_WEAPONS`), 0 for none,
    /// or back to the game's own (None). Server-wide like `set_driveby_interval`; each victim's client scales the game's
    /// damage by it, and the server's floor of a melee and Predator gun hit with it.
    pub fn set_damage_multiplier(&mut self, weapon: u32, multiplier: Option<f32>) -> Result<Vec<Send>, ApiError> {
        if damage_multiplier_index(weapon).is_none() {
            return Err(ApiError::NoDamageMultiplier(weapon));
        }
        let multiplier = multiplier.unwrap_or(GAME_DAMAGE_MULTIPLIER);
        if !damage_multiplier_ok(multiplier) {
            return Err(ApiError::InvalidDamageMultiplier(multiplier));
        }
        Ok(self.roster.set_damage_multiplier(weapon, multiplier))
    }

    /// The multiplier of damage class `weapon` (1 = the game's own), None for a weapon without one.
    pub fn damage_multiplier(&self, weapon: u32) -> Option<f32> {
        self.roster.damage_multiplier(weapon)
    }

    /// Allows or forbids a weapon glitch (`GLITCH_NAMES`) server-wide; all are forbidden by default. Forbidden, each client
    /// holds its own player to the game's fire pace or clip, and the server refuses shots past that pace.
    pub fn set_glitch_allowed(&mut self, glitch: &str, allowed: bool) -> Result<Vec<Send>, ApiError> {
        Ok(self.roster.set_glitch_allowed(glitch_bit(glitch)?, allowed))
    }

    /// Whether the gamemode allows a weapon glitch (`GLITCH_NAMES`).
    pub fn glitch_allowed(&self, glitch: &str) -> Result<bool, ApiError> {
        Ok(self.roster.glitches() & glitch_bit(glitch)? != 0)
    }

    /// Allows or disallows a grantable weapon server-wide (all allowed by default). A disallowed weapon is taken from
    /// everyone who holds it, cannot be given, and every shot, throw and hit that names it is dropped.
    pub fn set_weapon_allowed(&mut self, weapon: u32, allowed: bool) -> Result<Vec<Send>, ApiError> {
        if !is_valid_weapon_type(weapon) {
            return Err(ApiError::InvalidWeapon(weapon));
        }
        Ok(self.roster.set_weapon_allowed(weapon, allowed))
    }

    /// Whether the gamemode allows `weapon` (any id outside the grantable ones reads as allowed).
    pub fn weapon_allowed(&self, weapon: u32) -> bool {
        self.roster.weapon_allowed(weapon)
    }

    /// Sets property `property` (an index into `weapon_property_names`) of hitscan `weapon` at skill tier `skill`
    /// (`WEAPON_SKILL_*`) to `value` within its range (a flag 1 or 0), or back to the game's own (None), on every client.
    /// Server-wide like `set_driveby_interval`; each fire loop must still start before it ends, heavy is set at the std
    /// tier only.
    pub fn set_weapon_property(
        &mut self,
        weapon: u32,
        skill: u8,
        property: usize,
        value: Option<f32>,
    ) -> Result<Vec<Send>, ApiError> {
        if !weapon_has_properties(weapon, skill) {
            return Err(ApiError::NoWeaponProperties(weapon, skill));
        }
        let name = *weapons::PROPERTY_NAMES
            .get(property)
            .ok_or(ApiError::UnknownWeaponProperty(property))?;
        self.roster
            .set_weapon_property(weapon, skill, property, value)
            .map_err(|e| match e {
                WeaponPropertyError::NoEntry => ApiError::NoWeaponProperties(weapon, skill),
                WeaponPropertyError::InvalidValue => {
                    ApiError::InvalidWeaponPropertyValue(name, value.unwrap_or(f32::NAN))
                }
                WeaponPropertyError::WrongTier => ApiError::WeaponPropertyStdOnly(name),
                WeaponPropertyError::LoopOrder => ApiError::WeaponFireLoopOrder(weapon, skill),
            })
    }

    /// Property `property` of hitscan `weapon` at skill tier `skill`: the gamemode's where set, else the game's own.
    pub fn weapon_property(&self, weapon: u32, skill: u8, property: usize) -> Result<f32, ApiError> {
        if property >= WEAPON_PROPERTIES {
            return Err(ApiError::UnknownWeaponProperty(property));
        }
        self.roster
            .weapon_properties(weapon, skill)
            .map(|values| values[property])
            .ok_or(ApiError::NoWeaponProperties(weapon, skill))
    }
}
