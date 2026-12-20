//! A world weapon's shot at a player, which the victim confirms: every client fires its own copy of the weapon, and the
//! server checks the victim stood near its line of fire while it fired. See ADR 0126.

use super::*;
use crate::protocol::WEAPON_SKILL_STD;
use crate::world_weapons::{FireLine, WorldWeaponTarget, forward_of};

impl Roster {
    /// Credits damage the player at `victim` reports from world weapon `claim.attacker_id`'s shot: the weapon is of the
    /// reported weapon, shown to the victim in its scope, fires or fired a moment ago, and the victim stood near the line
    /// from it toward its aim, or along its rotation without one, within the weapon's reach: the line it holds, or one it
    /// fired along before a move or aim change a moment ago. Reports of one shot count up to its pellets.
    pub(crate) fn report_damage_by_world_weapon(&mut self, victim: SocketAddr, claim: DamageClaim) -> DamageOutcome {
        let DamageClaim {
            seq,
            attacker_id: id,
            weapon,
            body_part,
            ..
        } = claim;
        let now = self.now;
        let Some(vc) = self.clients.get(&victim) else {
            return DamageOutcome::Duplicate;
        };
        // A stale or repeated report must not take the credit of the weapon's shot window from the next real one.
        if seq <= vc.player.last_damage_seq {
            return DamageOutcome::Duplicate;
        }
        if !(vc.player.is_spawned() && vc.player.is_alive()) || !vc.shown_world_weapons.contains_key(&id) {
            return DamageOutcome::NoMatchingShot;
        }
        let (victim_id, victim_token, victim_scope) = (vc.player.id, vc.conn.token, vc.player.scope);
        let Some(spec) = self.world_weapons.spec(id) else {
            return DamageOutcome::NoMatchingShot;
        };
        if u32::from(spec.weapon) != weapon || spec.scope != victim_scope || !self.world_weapons.may_have_fired(id, now)
        {
            return DamageOutcome::NoMatchingShot;
        }
        let Some(range) = self.server_fire_range(weapon, WEAPON_SKILL_STD) else {
            return DamageOutcome::NoMatchingShot;
        };
        // The victim's copy aims at a player of the aim's connection, or a vehicle of its life, only when it is shown
        // that player or vehicle; otherwise it fires along its rotation.
        let target_of = |line: &FireLine| {
            let along = || {
                let fwd = forward_of(line.rot);
                [0, 1, 2].map(|i| line.pos[i] + fwd[i] * range)
            };
            match line.aim {
                None => along(),
                Some(WorldWeaponTarget::Point(p)) => p,
                Some(WorldWeaponTarget::Player { id, token }) => self
                    .clients
                    .by_id(id)
                    .filter(|c| c.conn.token == token && clients::shows(vc, id))
                    .map_or_else(along, |c| c.player.last_pos),
                Some(WorldWeaponTarget::Vehicle { id, epoch }) => self
                    .vehicles
                    .get(id)
                    .filter(|v| v.epoch == epoch && vc.player.streamed_vehicles.contains(&id))
                    .map_or_else(along, |v| v.pos),
            }
        };
        // A copy fires along a line until the move or aim change that ends it reaches it.
        let on_line = self
            .world_weapons
            .fire_lines(id, now)
            .iter()
            .any(|line| self.on_fire_line(victim, line.pos, target_of(line), range));
        if !on_line {
            return DamageOutcome::NoMatchingShot;
        }
        let window = Duration::from_millis(u64::from(spec.interval_ms)).mul_f32(SERVER_SHOT_WINDOW_SHARE);
        let pellets = if matches!(weapon, 25..=27) { SHOTGUN_PELLETS } else { 1 };
        if !self
            .world_weapons
            .take_credit(id, (victim_id, victim_token), pellets, window, now)
        {
            return DamageOutcome::Duplicate;
        }
        let Some(vc) = self.clients.get_mut(&victim) else {
            return DamageOutcome::Duplicate;
        };
        if !vc.player.accept_damage(seq, id, 0, 0, now) {
            return DamageOutcome::Duplicate;
        }
        // Not `record_damage`: a pending vehicle killer survives, as with environmental damage, so a victim cannot hand
        // that kill to a world weapon whose line of fire passes it.
        vc.player.last_damage = Some(LastDamage {
            attacker: None,
            actor: None,
            world_weapon: Some(id),
            weapon,
            body_part,
        });
        // A world weapon fires as the game fires a weapon nobody holds: at the std tier.
        let damage = self
            .weapon_properties
            .get(weapon, WEAPON_SKILL_STD)
            .map_or(0.0, |values| values[WEAPON_PROPERTY_DAMAGE]);
        DamageOutcome::Accepted {
            weapon,
            floor: weapons::bullet_damage_floor(damage),
        }
    }
}
