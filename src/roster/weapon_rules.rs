//! Weapon policy of the gamemode: allowed weapons, weapon properties, damage multipliers and drive-by pace.

use super::*;
use crate::protocol::{DAMAGE_MULTIPLIER_COUNT, GAME_DAMAGE_MULTIPLIER, GLITCH_FAST_FIRE, WEAPON_PROPERTY_CLIP};

// How long a shot fired at a replaced weapon properties revision is still checked by it: the change reaches and applies
// on every connected client well within this, and a shot in flight lands within it. Past it the shot is dropped.
pub(crate) const WEAPON_PROPERTY_REV_GRACE: Duration = Duration::from_secs(5);

// Most replaced revisions kept; a burst of changes past it drops the oldest early.
pub(super) const MAX_WEAPON_PROPERTY_HISTORY: usize = 1024;

// How long after fast fire was forbidden a shot may still come at its pace: fired before the client heard of it.
pub(crate) const GLITCH_CHANGE_GRACE: Duration = Duration::from_secs(5);

/// Why a forced reload was refused.
pub(crate) enum ReloadError {
    PlayerNotFound,
    PlayerNotSpawned,
    PlayerNotAlive,
    PlayerInVehicle,
    /// The held weapon takes no reload, its clip is full or it has no ammo outside it.
    NothingToReload,
    QueueFull,
}

impl Roster {
    /// The weapon glitches the gamemode allows (`GLITCH_*` bits), none by default.
    pub(crate) fn glitches(&self) -> u8 {
        self.glitches
    }

    /// Allows or forbids `glitch` (one `GLITCH_*` bit) and tells everyone; no change sends nothing.
    pub(crate) fn set_glitch_allowed(&mut self, glitch: u8, allowed: bool) -> Vec<Send> {
        let next = if allowed {
            self.glitches | glitch
        } else {
            self.glitches & !glitch
        };
        if next == self.glitches {
            return Vec::new();
        }
        self.glitches = next;
        if glitch == GLITCH_FAST_FIRE {
            self.fast_fire_forbidden_at = (!allowed).then_some(self.now);
        }
        let now = self.now;
        self.clients
            .iter_mut()
            .filter_map(|(&addr, c)| {
                // Critical: a client that missed it fires at a pace the server refuses.
                let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::WeaponGlitches {
                    event_id,
                    allowed: next,
                })?;
                Some(Send::one(addr, pkt))
            })
            .collect()
    }

    /// `WeaponGlitches` for one player after its connect, None while every glitch is forbidden: a fresh connection starts
    /// there.
    pub(crate) fn send_connect_glitches(&mut self, id: u32) -> Option<Send> {
        let (now, allowed) = (self.now, self.glitches);
        if allowed == 0 {
            return None;
        }
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let pkt = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::WeaponGlitches { event_id, allowed })?;
        Some(Send::one(addr, pkt))
    }

    /// Whether a shot arriving now may have been fired with fast fire allowed.
    fn fast_fire_admitted(&self) -> bool {
        self.glitches & GLITCH_FAST_FIRE != 0
            || self
                .fast_fire_forbidden_at
                .is_some_and(|at| self.now.duration_since(at) < GLITCH_CHANGE_GRACE)
    }

    /// The time between two shots of `weapon` at the on-foot pace that the player at `addr` holds on average, fired at weapon
    /// properties revision `rev`: the game's own as the mode changed it (`interval_scale`), or with fast
    /// fire that of a cut fire animation. None for a weapon without properties.
    pub(crate) fn shot_pace(&self, addr: SocketAddr, weapon: u32, rev: u16, interval_scale: f32) -> Option<Duration> {
        let shooter = &self.clients.get(&addr)?.player;
        let tier = shooter.weapon_tier(weapon);
        let whole = weapons::game_fire_interval(weapon, tier)?.mul_f32(interval_scale);
        // A crouch cuts the animation of a shooter on foot only.
        if !self.fast_fire_admitted() || self.vehicle_seat_of(shooter.id).is_some() {
            return Some(whole);
        }
        let cut = self
            .weapon_properties_at(rev, self.now)
            .and_then(|table| table.cut_fire_interval(weapon, tier));
        Some(cut.map_or(whole, |cut| cut.min(whole)))
    }

    /// Makes a player on foot reload the weapon it holds: `ReloadWeapon` to its client, whose frames then show the reload.
    pub(crate) fn reload_weapon(&mut self, id: u32) -> Result<Send, ReloadError> {
        let now = self.now;
        let seated = self.vehicle_seat_of(id).is_some();
        let (&addr, c) = self.clients.entry_by_id_mut(id).ok_or(ReloadError::PlayerNotFound)?;
        if !c.player.is_spawned() {
            return Err(ReloadError::PlayerNotSpawned);
        }
        if !c.player.is_alive() {
            return Err(ReloadError::PlayerNotAlive);
        }
        if seated {
            return Err(ReloadError::PlayerInVehicle);
        }
        let weapon = c.player.armed_weapon;
        let clip = self
            .weapon_properties
            .get(weapon, c.player.weapon_tier(weapon))
            .map_or(0, |values| values[WEAPON_PROPERTY_CLIP] as u32);
        if c.player
            .held_slot(weapon)
            .is_none_or(|w| w.clip_ammo >= clip.min(w.total_ammo))
        {
            return Err(ReloadError::NothingToReload);
        }
        c.reliable
            .enqueue(now, |event_id| Outbound::ReloadWeapon {
                event_id,
                weapon_type: weapon,
            })
            .map(|pkt| Send::one(addr, pkt))
            .ok_or(ReloadError::QueueFull)
    }

    /// Whether the gamemode allows `weapon` (every weapon by default).
    pub(crate) fn weapon_allowed(&self, weapon: u32) -> bool {
        weapons::allowed_by(self.disallowed_weapons, weapon)
    }

    /// The weapons the gamemode disallowed, bit per weapon id (`weapons::allowed_by`).
    pub(crate) fn disallowed_weapons(&self) -> u64 {
        self.disallowed_weapons
    }

    /// Allows or disallows a grantable weapon (validated by the caller). Disallowing takes it from everyone who holds it.
    pub(crate) fn set_weapon_allowed(&mut self, weapon: u32, allowed: bool) -> Vec<Send> {
        if allowed {
            self.disallowed_weapons &= !(1 << weapon);
            return Vec::new();
        }
        self.disallowed_weapons |= 1 << weapon;
        let now = self.now;
        self.clients
            .iter_mut()
            .filter(|(_, c)| c.player.held_slot(weapon).is_some())
            .filter_map(|(&addr, c)| {
                // Critical, store after enqueue as every weapon mutation: a dropped take would leave the client holding
                // a weapon the server no longer accepts.
                let rev = c.player.next_weapon_rev();
                let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::TakeWeapon {
                    event_id,
                    weapon_type: weapon,
                    rev,
                })?;
                c.player.apply_take_weapon(weapon, rev);
                Some(Send::one(addr, pkt))
            })
            .collect()
    }

    /// The gamemode's multiplier of damage class `weapon`, None for a weapon without one.
    pub(crate) fn damage_multiplier(&self, weapon: u32) -> Option<f32> {
        self.damage_multipliers.get(weapon)
    }

    /// Sets the multiplier of damage class `weapon` (validated by the caller) and sends the table to everyone; an unchanged
    /// value sends nothing.
    pub(crate) fn set_damage_multiplier(&mut self, weapon: u32, value: f32) -> Vec<Send> {
        let before = self.damage_multipliers.values();
        if self.damage_multipliers.set(weapon, value) != Some(true) {
            return Vec::new();
        }
        let ids: Vec<u32> = self.clients.values().map(|c| c.player.id).collect();
        ids.into_iter()
            .filter_map(|id| self.send_damage_multipliers(id, before))
            .collect()
    }

    /// `DamageMultipliers` for one player whose client had `before`. Critical: without it the victim's client keeps
    /// scaling by the previous table.
    fn send_damage_multipliers(&mut self, id: u32, before: [f32; DAMAGE_MULTIPLIER_COUNT]) -> Option<Send> {
        let multipliers = self.damage_multipliers.values();
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let mut sent = None;
        let pkt = c.reliable.enqueue_critical(now, |event_id| {
            sent = Some(event_id);
            Outbound::DamageMultipliers { event_id, multipliers }
        })?;
        if let Some(event) = sent {
            c.player.multiplier_delivery.sent(event, before, now);
        }
        Some(Send::one(addr, pkt))
    }

    /// `DamageMultipliers` for one player after its connect, None while every class takes the game's own damage: a fresh
    /// connection starts there.
    pub(crate) fn send_connect_damage_multipliers(&mut self, id: u32) -> Option<Send> {
        self.damage_multipliers
            .any_set()
            .then(|| self.send_damage_multipliers(id, [GAME_DAMAGE_MULTIPLIER; DAMAGE_MULTIPLIER_COUNT]))
            .flatten()
    }

    /// What the floor of a credited hit of damage class `weapon` on the player at `victim` is scaled by: the class's
    /// multiplier, or a lower one its client may still apply (`DamageMultiplierDelivery`).
    pub(crate) fn damage_floor_scale(&self, victim: SocketAddr, weapon: u32) -> f32 {
        self.clients.get(&victim).map_or(GAME_DAMAGE_MULTIPLIER, |c| {
            c.player
                .multiplier_delivery
                .floor_scale(&self.damage_multipliers, weapon, self.now)
        })
    }

    /// The properties of `weapon` at skill tier `skill`: the gamemode's where set, else the game's own.
    pub(crate) fn weapon_properties(&self, weapon: u32, skill: u8) -> Option<[f32; WEAPON_PROPERTIES]> {
        self.weapon_properties.get(weapon, skill)
    }

    /// Sets property `index` of `weapon` at `skill` (None: back to the game's own) under a new revision and sends the
    /// entry to everyone.
    pub(crate) fn set_weapon_property(
        &mut self,
        weapon: u32,
        skill: u8,
        index: usize,
        value: Option<f32>,
    ) -> Result<Vec<Send>, WeaponPropertyError> {
        let replaced = self.weapon_properties.clone();
        self.weapon_properties.set(weapon, skill, index, value)?;
        let now = self.now;
        self.weapon_properties_history
            .push_back((self.weapon_properties_rev, replaced, now));
        while self.weapon_properties_history.len() > MAX_WEAPON_PROPERTY_HISTORY
            || self
                .weapon_properties_history
                .front()
                .is_some_and(|(_, _, at)| now.duration_since(*at) >= WEAPON_PROPERTY_REV_GRACE)
        {
            self.weapon_properties_history.pop_front();
        }
        self.weapon_properties_rev = self.weapon_properties_rev.wrapping_add(1);
        let rev = self.weapon_properties_rev;
        let (mask, values) = self.weapon_properties.entry(weapon, skill);
        Ok(self
            .clients
            .iter_mut()
            .filter_map(|(&addr, c)| {
                // Critical: a dropped change leaves the client's weapon off the server's for the rest of the session.
                let pkt = c.reliable.enqueue_critical(now, |event_id| {
                    weapon_properties_event(event_id, weapon, skill, mask, values, rev, 0)
                })?;
                Some(Send::one(addr, pkt))
            })
            .collect())
    }

    /// Moves the weapon properties revision to `rev` (for the wrap test).
    #[cfg(test)]
    pub(crate) fn force_weapon_properties_rev(&mut self, rev: u16) {
        self.weapon_properties_rev = rev;
    }

    /// The current weapon properties revision.
    #[cfg(test)]
    pub(crate) fn weapon_properties_rev(&self) -> u16 {
        self.weapon_properties_rev
    }

    /// `WeaponProperties` for one player after its connect: every entry with any property set, all at the current
    /// revision. With none set but a revision past 0, one entry at the game's own carries the revision to echo.
    pub(crate) fn send_weapon_properties(&mut self, id: u32) -> Vec<Send> {
        const REVISION_CARRIER: (u32, u8) = (22, WEAPON_SKILL_STD);
        let rev = self.weapon_properties_rev;
        let mut entries: Vec<_> = self.weapon_properties.set_entries().collect();
        if entries.is_empty() && rev != 0 {
            let (weapon, skill) = REVISION_CARRIER;
            entries.push((weapon, skill, 0, [0.0; WEAPON_PROPERTIES]));
        }
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let now = self.now;
        let count = entries.len();
        entries
            .into_iter()
            .enumerate()
            .filter_map(|(i, (weapon, skill, mask, values))| {
                // The client takes the revision as whole only with its last entry. At most one per entry, so it fits.
                let following = (count - 1 - i) as u8;
                let pkt = c.reliable.enqueue_critical(now, |event_id| {
                    weapon_properties_event(event_id, weapon, skill, mask, values, rev, following)
                })?;
                Some(Send::one(addr, pkt))
            })
            .collect()
    }

    /// The weapon properties in force at revision `rev`: the current ones, or ones a later change replaced less than
    /// `WEAPON_PROPERTY_REV_GRACE` before `now`; None for any other revision.
    pub(super) fn weapon_properties_at(&self, rev: u16, now: Instant) -> Option<&WeaponPropertyTable> {
        if rev == self.weapon_properties_rev {
            return Some(&self.weapon_properties);
        }
        self.weapon_properties_history
            .iter()
            .rev()
            .find(|(r, _, at)| *r == rev && now.duration_since(*at) < WEAPON_PROPERTY_REV_GRACE)
            .map(|(_, table, _)| table)
    }

    /// Whether weapon properties at revision `rev` are the ones a hit's damage is known from.
    pub(crate) fn weapon_properties_current(&self, rev: u16) -> bool {
        self.weapon_properties_rev == rev
    }

    /// Whether a shot of the player at `addr` may echo revision `rev`: not one older than the revision of its last accepted
    /// shot while that one is still in force (once it is not, every revision in force is newer). Age from the current
    /// revision orders them across the u16 wrap: the revisions in force span far less than half of it.
    pub(super) fn props_rev_admitted(&self, addr: SocketAddr, rev: u16, now: Instant) -> bool {
        let age = |r: u16| self.weapon_properties_rev.wrapping_sub(r);
        self.clients
            .get(&addr)
            .and_then(|c| c.player.combat.shot_props_rev())
            .filter(|&last| self.weapon_properties_at(last, now).is_some())
            .is_none_or(|last| age(rev) <= age(last))
    }

    /// How the weapon properties at revision `rev` scale the shot bounds of the player at `addr` firing `weapon` at its
    /// skill tier (either tier across a skill change): `(range, interval)` multipliers of the game's own; None for a
    /// revision not in force (`now`) or older than the player's last shot's.
    pub(crate) fn shot_scales(&self, addr: SocketAddr, weapon: u32, rev: u16, now: Instant) -> Option<(f32, f32)> {
        if !self.props_rev_admitted(addr, rev, now) {
            return None;
        }
        let table = self.weapon_properties_at(rev, now)?;
        let (tier, previous) = self
            .clients
            .get(&addr)
            .map_or((WEAPON_SKILL_STD, None), |c| c.player.weapon_tiers(weapon, now));
        let scales = |tier| (table.range_scale(weapon, tier), table.interval_scale(weapon, tier));
        let (range, interval) = scales(tier);
        // Across a skill change the looser bounds of the two tiers.
        Some(previous.map_or((range, interval), |p| {
            let (p_range, p_interval) = scales(p);
            (range.max(p_range), interval.min(p_interval))
        }))
    }

    /// The least loss a hit of `weapon` the player at `addr` fires at weapon properties revision `rev` takes off a player:
    /// one bullet of the weapon's damage at the weaker of the tiers it may have fired at (`weapon_tiers`); 0 for a
    /// revision not in force (`now`). See docs/protocol/combat.md §Health accounting and death.
    pub(crate) fn shot_damage_floor(&self, addr: SocketAddr, weapon: u32, rev: u16, now: Instant) -> f32 {
        let Some(table) = self.weapon_properties_at(rev, now) else {
            return 0.0;
        };
        let (tier, previous) = self
            .clients
            .get(&addr)
            .map_or((WEAPON_SKILL_STD, None), |c| c.player.weapon_tiers(weapon, now));
        let damage = |tier| {
            table
                .get(weapon, tier)
                .map_or(0.0, |values| values[WEAPON_PROPERTY_DAMAGE])
        };
        let damage = previous.map_or(damage(tier), |p| damage(tier).min(damage(p)));
        weapons::bullet_damage_floor(damage)
    }

    /// The most a bullet of `weapon` the player at `addr` fired at weapon properties revision `rev` takes off an actor: one
    /// bullet of the weapon's damage at the stronger of the tiers it may have fired at; 0 for a revision not in force.
    pub(crate) fn shot_loss_cap(&self, addr: SocketAddr, weapon: u32, rev: u16, now: Instant) -> f32 {
        let Some(table) = self.weapon_properties_at(rev, now) else {
            return 0.0;
        };
        let (tier, previous) = self
            .clients
            .get(&addr)
            .map_or((WEAPON_SKILL_STD, None), |c| c.player.weapon_tiers(weapon, now));
        let damage = |tier| {
            table
                .get(weapon, tier)
                .map_or(0.0, |values| values[WEAPON_PROPERTY_DAMAGE])
        };
        weapons::bullet_loss_cap(previous.map_or(damage(tier), |p| damage(tier).max(damage(p))))
    }

    /// The least loss a bullet of vehicle gun `weapon` fired at weapon properties revision `rev` takes off a player; 0 for a
    /// revision not in force (`now`).
    pub(crate) fn vehicle_gun_damage_floor(&self, weapon: u32, rev: u16, now: Instant) -> f32 {
        self.weapon_properties_at(rev, now).map_or(0.0, |table| {
            weapons::bullet_damage_floor(weapons::vehicle_gun_damage(weapon, table))
        })
    }

    /// How the weapon properties at revision `rev` scale the ray bound of a vehicle gun of the player at `addr` firing
    /// `weapon` (at the standard tier); None for a revision not in force (`now`) or older than the player's last shot's.
    pub(crate) fn vehicle_gun_range_scale(&self, addr: SocketAddr, weapon: u32, rev: u16, now: Instant) -> Option<f32> {
        if !self.props_rev_admitted(addr, rev, now) {
            return None;
        }
        self.weapon_properties_at(rev, now)
            .map(|table| table.range_scale(weapon, WEAPON_SKILL_STD))
    }

    /// The shot cadence floor of a seated shooter at `addr` firing `weapon`: half the mode's drive-by interval (arrival
    /// jitter), above or below the on-foot bound; None on foot, at the on-foot rate or for a weapon without drive-by.
    pub(crate) fn driveby_shot_gate(&self, addr: SocketAddr, weapon: u32) -> Option<Duration> {
        let id = self.clients.get(&addr)?.player.id;
        self.vehicle_seat_of(id)?;
        self.driveby_interval(weapon)
            .map(|ms| Duration::from_millis(u64::from(ms / 2)))
    }
}
