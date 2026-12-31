//! Damage between players and static actors: a player's own hit on a vulnerable actor, which the server checks and takes
//! off the actor's health, and an actor's shot at a player, which the victim confirms. See ADR 0124.

use super::*;
use crate::actors::{ActorAim, ActorHitResult, ActorLastDamage, HitCreditKey};
use crate::protocol::{MAX_VITAL_SET, WEAPON_SKILL_POOR};

// The highest body part a hit may name (the piece types run 0..=9, 0 = none).
const MAX_BODY_PART: u32 = 9;

// How far from an accepted ray a standing actor may be: it does not move, so only the capsule and the ray's lag count.
const ACTOR_SHOT_REACH: f32 = 3.0;
// The pellets one shotgun shot traces at most, each a hit of its own.
pub(super) const SHOTGUN_PELLETS: u32 = 15;
// Blows of one attacker on one actor with one weapon count at most once in this game time: a swing takes longer. A
// chainsaw's continuous damage is summed by its client over the same time, but a real one.
const BLOW_INTERVAL: Duration = Duration::from_millis(200);
const CHAINSAW_WEAPON: u32 = 9;
// One explosion takes at most full health and armor twice, as a player's report.
const BLAST_LOSS_CAP: f32 = 2.0 * MAX_VITAL_SET;
// One credited tick of fire or spray: the attacker sums its ticks for TICK_REPORT_MIN_INTERVAL.
const TICK_LOSS_CAP: f32 = 25.0;
// Taken on top of every cap: the attacker's loss is its own floats.
const LOSS_CAP_MARGIN: f32 = 0.01;
// A shot of an actor or a world weapon at a player: how far off the line from the shooter to its target the victim may
// stand, on top of the ray's lag; the client fires along the line with this much spread (radians, as a slope).
const SERVER_FIRE_REACH: f32 = 3.0;
const SERVER_FIRE_SPREAD: f32 = 0.1;
// How long the victim's way counts for such a shot: no shooter RTT to wait for, only the victim's report delay.
const SERVER_FIRE_WAY_AGE: Duration = Duration::from_millis(500);
// Reports of one such shooter's shots at one victim count as one shot within this share of its fire interval.
pub(super) const SERVER_SHOT_WINDOW_SHARE: f32 = 0.5;
// The order an actor's shots at a player take in its credits; a player's shot order never reaches it.
const ACTOR_FIRE_ORDER: u32 = u32::MAX;

/// The fields of an `ActorDamage` the roster checks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ActorDamageClaim {
    pub(crate) actor: u32,
    pub(crate) shot_order: u32,
    pub(crate) weapon: u32,
    pub(crate) body_part: u32,
    pub(crate) amount: f32,
}

/// What became of a player's hit on an actor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ActorDamageOutcome {
    /// `weapon` is the cause the server credited: a fire's or explosion's own weapon for area damage.
    Accepted {
        attacker: u32,
        weapon: u32,
        result: ActorHitResult,
    },
    Rejected(&'static str),
}

impl Roster {
    /// Credits the hit the player at `from` claims on an actor: shown to it, vulnerable and alive, in its scope, and
    /// explained by the attacker's own accepted shot, a blow within reach or its accepted area cause near the actor. The
    /// loss is the claim, capped by what the cause can take; the actor dies at 0 health.
    pub(crate) fn report_actor_damage(&mut self, from: SocketAddr, claim: ActorDamageClaim) -> ActorDamageOutcome {
        use ActorDamageOutcome::Rejected;
        let ActorDamageClaim {
            actor,
            shot_order,
            weapon,
            body_part,
            amount,
        } = claim;
        let Some(c) = self.clients.get(&from) else {
            return Rejected("no session");
        };
        if !(c.player.is_spawned() && c.player.is_alive()) {
            return Rejected("the attacker is not alive");
        }
        if !c.shown_actors.contains_key(&actor) {
            return Rejected("the actor is not shown to the attacker");
        }
        let (attacker_id, attacker_token, attacker_scope) = (c.player.id, c.conn.token, c.player.scope);
        let (Some(spec), Some(life)) = (self.actors.spec(actor), self.actors.life(actor)) else {
            return Rejected("no such actor");
        };
        if !spec.vulnerable {
            return Rejected("the actor is invulnerable");
        }
        if life.dead {
            return Rejected("the actor is dead");
        }
        if body_part > MAX_BODY_PART || amount <= 0.0 {
            return Rejected("unknown body part or no loss");
        }
        let Some((pos, scope)) = self.actor_place(actor) else {
            return Rejected("no such actor");
        };
        if scope != attacker_scope {
            return Rejected("the actor is in another world");
        }
        let now = self.now;
        let attacker = (attacker_id, attacker_token);
        let GameSpeed { fastest, .. } = self
            .clients
            .get(&from)
            .map_or_else(GameSpeed::default, |c| c.player.clock.speed());
        let (cap, credited_weapon) = if is_melee_weapon(weapon) || (is_hitscan_weapon(weapon) && shot_order == 0) {
            if is_melee_weapon(weapon) && shot_order != 0 {
                return Rejected("a blow names a shot");
            }
            let summed = weapon == CHAINSAW_WEAPON;
            if !self.correlate_melee(attacker_id, attacker_token, weapon, summed, pos, scope) {
                return Rejected("out of reach, weapon not held or over the blow cadence");
            }
            let key = HitCreditKey {
                attacker,
                weapon,
                order: 0,
            };
            let taken = if summed {
                self.actors.take_credit(actor, key, 1, BLOW_INTERVAL, now)
            } else {
                let swung = self.clients.get(&from).map_or(now, |c| c.player.clock.most(now));
                self.actors.take_blow(actor, key, BLOW_INTERVAL, swung, now)
            };
            if !taken {
                return Rejected("a blow came too soon after the last one");
            }
            self.record_melee_hit(attacker_id);
            let style = self.clients.get(&from).map_or(0, |c| c.player.fight_style);
            (weapons::blow_loss_cap(weapon, style), weapon)
        } else if is_hitscan_weapon(weapon) {
            let Some(cap) = self.correlate_actor_shot(from, actor, weapon, shot_order, pos, scope) else {
                return Rejected("no matching recent shot of the attacker near the actor");
            };
            let pellets = if matches!(weapon, 25..=27) { SHOTGUN_PELLETS } else { 1 };
            let key = HitCreditKey {
                attacker,
                weapon,
                order: shot_order,
            };
            // One shot's pellets hit actors that many times in all, whichever actors they hit.
            if self.actors.credited(key, now) >= pellets
                || !self
                    .actors
                    .take_credit(actor, key, pellets, SHOT_CORRELATION_WINDOW, now)
            {
                return Rejected("the shot already hit as many times as it has pellets");
            }
            (cap, weapon)
        } else if is_area_damage_weapon(weapon) {
            if shot_order != 0 {
                return Rejected("area damage names a shot");
            }
            let key = (actor, 0);
            let vehicles = &self.vehicles;
            let Some(index) = self.clients.get(&from).and_then(|c| {
                c.player
                    .combat
                    .area_cause(weapon, key, pos, scope, c.player.clock.least(now), |(id, epoch)| {
                        vehicles.get(id).filter(|v| v.epoch == epoch).map(|v| v.pos)
                    })
            }) else {
                return Rejected("no recent accepted cause of the attacker near the actor");
            };
            let continuous = is_continuous_damage_weapon(weapon);
            if continuous
                && !self.actors.take_credit(
                    actor,
                    HitCreditKey {
                        attacker,
                        weapon,
                        order: 0,
                    },
                    1,
                    TICK_REPORT_MIN_INTERVAL,
                    now,
                )
            {
                return Rejected("a tick of the cause came too soon");
            }
            let Some(ac) = self.clients.get_mut(&from) else {
                return Rejected("no session");
            };
            let cause = ac
                .player
                .combat
                .strike_area_cause(index, weapon, key, ac.player.clock.least(now));
            // A tick is summed in real time: a faster game burns more in it.
            let cap = if continuous {
                TICK_LOSS_CAP * fastest.max(GAME_SPEED)
            } else {
                BLAST_LOSS_CAP
            };
            (cap, cause)
        } else {
            return Rejected("not a cause that hurts an actor");
        };
        let last = ActorLastDamage {
            attacker,
            weapon: credited_weapon,
            body_part,
        };
        match self.actors.hurt(actor, amount.min(cap + LOSS_CAP_MARGIN), last) {
            Some(result) => ActorDamageOutcome::Accepted {
                attacker: attacker_id,
                weapon: credited_weapon,
                result,
            },
            None => Rejected("the actor is dead"),
        }
    }

    /// Where actor `id` is now: with the vehicle it sits in, or at its own place.
    pub(crate) fn actor_place(&self, id: u32) -> Option<([f32; 3], WorldScope)> {
        self.actors
            .place_with(id, |vehicle| self.vehicles.get(vehicle).map(|v| (v.pos, v.scope)))
    }

    // The loss cap of the attacker's recent accepted shot `order` of `weapon` whose ray, extended by its slack, passed
    // the actor; None without one. A seated actor moves with its vehicle.
    fn correlate_actor_shot(
        &self,
        from: SocketAddr,
        actor: u32,
        weapon: u32,
        order: u32,
        pos: [f32; 3],
        scope: WorldScope,
    ) -> Option<f32> {
        let c = self.clients.get(&from)?;
        let moved = self
            .actors
            .spec(actor)
            .and_then(|s| s.seat)
            .and_then(|s| self.vehicles.get(s.vehicle))
            .map(|v| v.moved_in(SHOT_VICTIM_FRAME_AGE, self.now));
        let reach = ACTOR_SHOT_REACH + moved.map_or(0.0, |moved| SEATED_VICTIM_REACH + moved);
        let shot = c.player.combat.recent_shots().iter().rev().find(|s| {
            s.order == order
                && s.weapon == weapon
                && s.scope == scope
                && self.now.saturating_duration_since(s.time) <= SHOT_CORRELATION_WINDOW
                && dist2_to_segment(pos, s.start, extended_ray(s.start, s.end)).sqrt() <= reach
        })?;
        Some(shot.cap)
    }

    /// How far a shot of `weapon` that a server shooter fires at skill tier `skill` may reach, by the weapon properties.
    pub(super) fn server_fire_range(&self, weapon: u32, skill: u8) -> Option<f32> {
        weapons::hitscan_spec(weapon).map(|s| s.range * self.weapon_properties.range_scale(weapon, skill))
    }

    /// Whether the player at `victim` stood near the line a server shooter at `pos` fires along toward `target`, extended
    /// to `range`, in the last `SERVER_FIRE_WAY_AGE`: within its lag and its spread. An actor's shots and a world weapon's
    /// alike.
    pub(super) fn on_fire_line(&self, victim: SocketAddr, pos: [f32; 3], target: [f32; 3], range: f32) -> bool {
        let dir = [0, 1, 2].map(|i| target[i] - pos[i]);
        let len = dir.iter().map(|v| v * v).sum::<f32>().sqrt();
        if len < f32::EPSILON {
            return false;
        }
        let far = [0, 1, 2].map(|i| pos[i] + dir[i] / len * range);
        let now = self.now;
        let from = now.checked_sub(SERVER_FIRE_WAY_AGE).unwrap_or(now);
        let Some(vc) = self.clients.get(&victim) else {
            return false;
        };
        let victim_pos = vc.player.last_pos();
        let off_line = vc
            .player
            .history
            .distance_to_ray(pos, far, from, now)
            .unwrap_or_else(|| dist2_to_segment(victim_pos, pos, far).sqrt());
        let distance = (0..3).map(|i| (victim_pos[i] - pos[i]).powi(2)).sum::<f32>().sqrt();
        let reach = SERVER_FIRE_REACH + vc.player.moved_in(SHOT_VICTIM_FRAME_AGE) + distance * SERVER_FIRE_SPREAD;
        off_line <= reach
    }

    /// Credits damage the player at `victim` reports from actor `claim.attacker_id`'s shot: the actor is alive, firing a
    /// hand gun of the reported weapon from where it stands, shown to the victim in its scope, and the victim stood near
    /// the line from the actor to its target within the weapon's reach. Reports of one shot count up to its pellets.
    pub(crate) fn report_damage_by_actor(&mut self, victim: SocketAddr, claim: DamageClaim) -> DamageOutcome {
        let DamageClaim {
            seq,
            attacker_id: actor,
            weapon,
            body_part,
            ..
        } = claim;
        let Some(vc) = self.clients.get(&victim) else {
            return DamageOutcome::Duplicate;
        };
        // A stale or repeated report must not take the credit of the actor's shot window from the next real one.
        if seq <= vc.player.last_damage_seq {
            return DamageOutcome::Duplicate;
        }
        if !(vc.player.is_spawned() && vc.player.is_alive()) || !vc.shown_actors.contains_key(&actor) {
            return DamageOutcome::NoMatchingShot;
        }
        let (victim_id, victim_token, victim_scope) = (vc.player.id, vc.conn.token, vc.player.scope);
        let (Some(spec), Some(life), Some((pos, scope))) = (
            self.actors.spec(actor),
            self.actors.life(actor),
            self.actor_place(actor),
        ) else {
            return DamageOutcome::NoMatchingShot;
        };
        let hand_gun = is_hitscan_weapon(weapon) && u32::from(spec.weapon) == weapon;
        if life.dead || !spec.firing || spec.seat.is_some() || !hand_gun || scope != victim_scope {
            return DamageOutcome::NoMatchingShot;
        }
        let target = match spec.aim {
            Some(ActorAim::Point(p)) => p,
            Some(ActorAim::Player { id, token }) => match self.clients.by_id(id).filter(|c| c.conn.token == token) {
                Some(c) => c.player.last_pos,
                None => return DamageOutcome::NoMatchingShot,
            },
            None => return DamageOutcome::NoMatchingShot,
        };
        // Every client fires an actor's gun at the poor tier (skill 0), so its shots read alike everywhere.
        let Some(range) = self.server_fire_range(weapon, WEAPON_SKILL_POOR) else {
            return DamageOutcome::NoMatchingShot;
        };
        if !self.on_fire_line(victim, pos, target, range) {
            return DamageOutcome::NoMatchingShot;
        }
        let now = self.now;
        let victim_speed = self
            .clients
            .get(&victim)
            .map_or_else(GameSpeed::default, |c| c.player.clock.speed());
        let window = weapons::game_fire_interval(weapon, WEAPON_SKILL_POOR).map_or(SHOT_CORRELATION_WINDOW, |i| {
            i.mul_f32(SERVER_SHOT_WINDOW_SHARE / victim_speed.fastest)
        });
        let pellets = if matches!(weapon, 25..=27) { SHOTGUN_PELLETS } else { 1 };
        let key = HitCreditKey {
            attacker: (victim_id, victim_token),
            weapon,
            order: ACTOR_FIRE_ORDER,
        };
        if !self.actors.take_credit(actor, key, pellets, window, now) {
            return DamageOutcome::Duplicate;
        }
        let Some(vc) = self.clients.get_mut(&victim) else {
            return DamageOutcome::Duplicate;
        };
        if !vc.player.accept_damage(seq, actor, 0, 0, now) {
            return DamageOutcome::Duplicate;
        }
        // Not `record_damage`: a pending vehicle killer survives, as with environmental damage, so a victim cannot hand
        // that kill to an actor whose line of fire passes it.
        vc.player.last_damage = Some(LastDamage {
            attacker: None,
            actor: Some(actor),
            world_weapon: None,
            weapon,
            body_part,
        });
        let damage = self
            .weapon_properties
            .get(weapon, WEAPON_SKILL_POOR)
            .map_or(0.0, |values| values[WEAPON_PROPERTY_DAMAGE]);
        DamageOutcome::Accepted {
            weapon,
            floor: weapons::bullet_damage_floor(damage),
        }
    }
}
