//! Damage, shots, hits and kills between players and vehicles: correlation, credit and the suspicion raised.

use super::*;

// Melee hit registration has no shot to correlate, so it checks reach and spam with COARSE, lag-tolerant bounds (not
// anti-cheat; a false reject feels broken):
// - MAX_MELEE_DIST: all close-combat reach is a few metres, plus margin for position lag; rejects cross-map claims;
// - MELEE_MIN_INTERVAL: well below any real cadence (incl. the chainsaw's damage ticks), only rejects absurd spam.
const MAX_MELEE_DIST: f32 = 6.0;
const MELEE_MIN_INTERVAL: Duration = Duration::from_millis(40);

// The aim target claim: how far from the camera ray the target may stand. Its frame's age widens the reach by its speed.
const SHOT_HIT_REACH: f32 = 10.0;
const SHOT_HIT_LAG: f32 = 0.5;
// How far a bullet may pass from the path its victim walked while the ray was on its way, and still have hit: the body's
// own reach past its center and the spread between its frames (the fastest body goes this long without one). The victim
// replays the ray on its own copy of the world, and the frames of that copy are what the path is.
const SHOT_VICTIM_REACH: f32 = 3.0;
pub(super) const SHOT_VICTIM_FRAME_AGE: f32 = 0.15;
// How far from the path of its target a shooter's claimed hit may end, over the time its view of the target was built.
const SHOT_CLAIM_REACH: f32 = 4.0;
const SHOT_CLAIM_VIEW_AGE: Duration = Duration::from_millis(500);
// The round trip of a client that has not been measured yet.
pub(super) const UNMEASURED_RTT: Duration = Duration::from_millis(200);
// The same from the center of the vehicle a recipient sits in: past the wingtips of all but the largest aircraft.
const VEHICLE_REWIND_REACH: f32 = 30.0;
// How long past its round trip a hit is judged against its victim's path, and how close to it the ray must pass to be sure
// of it: a bullet on the body's center line.
pub(super) const HIT_SETTLE_SLACK: Duration = Duration::from_millis(250);
const SURE_HIT_REACH: f32 = 1.2;
const PENDING_HITS_CAP: usize = 16;
// A round trip counts this much at most: a client must not put off its judgment by holding back its acks.
pub(super) const HIT_SETTLE_MAX_RTT: Duration = Duration::from_secs(1);
// A victim that sends no frames has its hits judged after this long all the same, against where it last was.
const QUIET_HIT_DEADLINE: Duration = Duration::from_secs(3);

// How close to a vehicle's center a ray must pass to be sure it hit the body.
const SURE_VEHICLE_HIT_REACH: f32 = 1.5;
// Vehicles the game itself keeps from bullet damage.
const BULLETPROOF_VEHICLES: [u16; 1] = [432];
// A seated victim's frame is its vehicle's, and the body sits anywhere in it.
pub(super) const SEATED_VICTIM_REACH: f32 = 5.0;
// A stealth kill's victim dies ~2 s after the actuation, up to ~10 s while the knife's anim block streams in.
const STEALTH_KILL_DEATH_DELAY: Duration = Duration::from_secs(10);
// How far from the end of a ray the center of the vehicle it claims to have hit may be: half the longest vehicle.
const SHOT_HIT_VEHICLE_REACH: f32 = 40.0;
// How far past an object's reach from its way a claimed hit may end: the rounding of the reach and of the ray's end.
const SHOT_HIT_OBJECT_SLACK: f32 = 0.5;
// The aim target claim of a frame: the camera sits up to this far behind the sender (a seated one further than one on
// foot), and the ray it casts ends no further than any weapon's. The target's reach from the ray is SHOT_HIT_REACH's.
const AIM_CAMERA_BACK: f32 = 25.0;
const AIM_RAY_LENGTH: f32 = 1100.0;

// The client sums fire and spray ticks into a report every 250 ms per attacker and weapon; a faster stream is spam,
// except the lethal tick, which is sent at once.
pub(super) const TICK_REPORT_MIN_INTERVAL: Duration = Duration::from_millis(200);

// Vehicle damage (49 / 50): the attacker drives a vehicle whose last accepted position is this close to the victim's.
// Covers a fast car's travel between frames on both ends and a rotor's reach from the helicopter's centre.
const VEHICLE_RAM_REACH: f32 = 25.0;
// How long a credited vehicle explosion names the killer of those inside: their death follows the relayed VehicleDeath
// by about one round trip. Bounded, as an occupant may have already got out and survive.
pub(crate) const VEHICLE_KILL_DEATH_WINDOW: Duration = Duration::from_secs(5);
// Stealth kill. Range and pose rules mirror what the game enforces on the attacker; the server re-checks them so a
// client can't just claim legality.
// - STEALTH_KILL_RANGE: the native reach, not padded: unlike melee, nothing downstream re-validates a stealth kill.
// - STEALTH_KILL_MIN_INTERVAL: above the ~2 s animation that occupies the attacker.
// - STEALTH_KILL_VICTIM_WINDOW: how long an accepted kill owns its victim (blocks a second kill, carries attribution).
//   Sized for the worst case (a client may wait several seconds for its animation block); erring long is nearly free:
//   a death releases it early and attribution is gated on the death pose, not this clock.
// - STEALTH_KILL_MOVE_STATE_RUN: move-state floor for "running"; at or above it the victim is not stealthable.
const STEALTH_KILL_RANGE: f32 = 2.5;
const STEALTH_KILL_MIN_INTERVAL: Duration = Duration::from_millis(2500);
pub(crate) const STEALTH_KILL_VICTIM_WINDOW: Duration = Duration::from_millis(14000);
const STEALTH_KILL_MOVE_STATE_RUN: u8 = 6;
const KNIFE_WEAPON: u32 = 4;
// The anim group a stealth-killed player dies in. Nothing else uses it, so a death in this group IS the stealth
// kill, which lets attribution be gated on the death itself. The pose WEAPON is deliberately not checked: it is what
// the killer holds when the blow lands seconds later, normally the knife, and requiring it could lose a real kill.
const STEALTH_KILL_ANIM_GROUP: u16 = 87;
// The pose of a stealth kill the server commits: the knife, the victim's death anim of the group.
const STEALTH_KILL_POSE: (u8, u16, u16) = (KNIFE_WEAPON as u8, STEALTH_KILL_ANIM_GROUP, 352);
// The body part a stealth kill is attributed to. The blow lands on the neck, and reporting the head keeps the
// gamemode-visible attribution in line with the classic multiplayer convention for this kill.
const STEALTH_KILL_BODY_PART: u32 = 9;

// A victim is taken as moving, out of a stealth kill's reach, only if its path shows it.
const STEALTH_MOVING_SPEED: f32 = 3.0;

/// Outcome of a victim's DamageReport: the cross-player coordinator returns it so the decision
/// layer can log accept/reject the same way it always has, without touching combat fields.
pub(crate) enum DamageOutcome {
    /// For area damage `weapon` is the matched cause's weapon, not the reported class. `floor` is the least the hit takes
    /// off the victim's count (0 for a hit whose size only the victim's game knows).
    Accepted {
        weapon: u32,
        floor: f32,
    },
    NoMatchingShot,
    /// The attacker shares the victim's damage group: no credit, not even as a killer.
    FriendlyFire,
    /// A ram, a run-over or a rotor's hit between bodies that pass through each other (ADR 0135).
    Ghost,
    Duplicate,
}

/// The attribution-relevant fields of a `DamageReport`, passed to `report_damage` as one value
/// to keep the coordinator signature small. The HP fields stay in `session`; only `lethal` reaches the roster.
#[derive(Clone, Copy)]
pub(crate) struct DamageClaim {
    pub(crate) seq: u32,
    pub(crate) attacker_id: u32,
    pub(crate) attacker_token: u32,
    pub(crate) weapon: u32,
    pub(crate) shot_order: u32,
    pub(crate) body_part: u32,
    /// The report leaves the victim at 0 HP.
    pub(crate) lethal: bool,
}

/// The most recent ACCEPTED damage on a victim (who, with what, where), read at the death commit for attribution.
/// Cleared on the respawn grant and with the `Client`. `attacker` is `(id, token)`, the token pinning the generation so
/// a departed/reused attacker resolves to no killer; `None` for environmental damage.
#[derive(Clone, Copy)]
pub(crate) struct LastDamage {
    pub(crate) attacker: Option<(u32, u32)>,
    /// The static actor whose shot it was; `attacker` is then `None`.
    pub(crate) actor: Option<u32>,
    /// The world weapon whose shot it was; `attacker` is then `None`.
    pub(crate) world_weapon: Option<u32>,
    pub(crate) weapon: u32,
    pub(crate) body_part: u32,
}

/// Death attribution at the `DeathReport` commit: killer (last damager this life, validated live), weapon, body part.
/// `killer = None` without damage this life or when the attacker left; `weapon` then falls back to the pose weapon and
/// `body_part` to 0.
#[derive(Clone, Copy)]
pub(crate) struct DeathContext {
    pub(crate) killer: Option<u32>,
    /// The static actor whose shot killed: `killer` is then `None`.
    pub(crate) actor: Option<u32>,
    /// The world weapon whose shot killed: `killer` is then `None`.
    pub(crate) world_weapon: Option<u32>,
    pub(crate) weapon: u32,
    pub(crate) body_part: u32,
}

/// Why a player's satchels could not be blown up.
pub(crate) enum DetonateError {
    PlayerNotFound,
    PlayerNotSpawned,
    NoSatchels,
}

/// Why the creator of a gamemode explosion, fire or projectile was refused.
pub(crate) enum EffectError {
    PlayerNotFound,
    PlayerNotSpawned,
    /// The creator is in another world scope than the explosion, fire or projectile.
    OtherWorld,
}

/// A projectile the gamemode launches, as the facade checked it: its velocity per physics step, a rocket's unit
/// orientation (zero for the rest) and a heat-seeking rocket's target vehicle (id, life).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ProjectileLaunch {
    pub(crate) weapon: u8,
    pub(crate) origin: [f32; 3],
    pub(crate) velocity: [f32; 3],
    pub(crate) forward: [f32; 3],
    pub(crate) target: Option<(u32, u8)>,
}

/// An ACCEPTED stealth kill: both parties resolved to id + generation, ready to broadcast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StealthKill {
    pub(crate) attacker_id: u32,
    pub(crate) attacker_token: u32,
    pub(crate) victim_id: u32,
    pub(crate) victim_token: u32,
}

// A death the server counted (the health count at 0, an accepted vehicle explosion or stealth kill), until the victim's
// `DeathReport` or the deadline.
#[derive(Debug, Clone, Copy)]
pub(super) struct Doom {
    pub(super) deadline: Instant,
    pub(super) pose: (u8, u16, u16),
    // For a death the client plays out first: when that ends, on the least reading of its game clock, and how long after
    // it the deadline comes.
    pub(super) plays: Option<(Instant, Duration)>,
}

/// A stealth kill accepted on a player who is not dead yet: who did it, and until when this record
/// owns them. Lives on the victim, not the attacker — both readers (the second-kill gate and the death
/// attribution) ask about the victim.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StealthPending {
    pub(super) until: Instant,
    pub(super) attacker_id: u32,
    pub(super) attacker_token: u32,
}

/// Why a stealth-kill request was refused — one variant per rule, so the log says which gate rejected it and the
/// tests can assert the specific reason instead of a bare bool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StealthKillReject {
    NoSuchAttacker,
    AttackerFrozen,
    AttackerCuffed,
    AttackerControlDisabled,
    NoSuchVictim,
    SelfTarget,
    AttackerNotLive,
    VictimNotLive,
    DifferentScope,
    WrongWeapon,
    OutOfRange,
    NotBehind,
    VictimMoving,
    VictimDucked,
    TooSoon,
    VictimAlreadyDoomed,
    FriendlyFire,
    VictimDamageProof,
}

/// Payload of an accepted projectile relay, separate from the sender identity
/// (`ProjectileDelivery`) and from the gamemode seam (`PlayerProjectileCreate`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ProjectileRelay {
    pub(crate) weapon: u32,
    pub(crate) origin: [f32; 3],
    pub(crate) velocity: [f32; 3],
    pub(crate) forward: [f32; 3],
    pub(crate) launcher: Option<(u32, u8)>,
    pub(crate) target: Option<(u32, u8)>,
}

impl Roster {
    // The named generation of the attacker shares the victim's damage group.
    pub(super) fn teammate_of_victim(&self, victim: &SocketAddr, attacker_id: u32, attacker_token: u32) -> bool {
        let Some(group) = self.clients.get(victim).map(|c| c.player.damage_group) else {
            return false;
        };
        self.clients
            .by_id(attacker_id)
            .is_some_and(|c| c.conn.token == attacker_token && same_damage_group(c.player.damage_group, group))
    }

    /// Cross-player damage coordinator: the named attacker (id + generation) must have a recent accepted shot explaining
    /// the report (weapon, window, and order when nonzero), so neither side can fake damage alone. The victim's guard credits
    /// each shot at most once. Attribution only; visible HP stays victim-reported. `victim` is token-validated by the caller.
    pub(crate) fn report_damage(&mut self, victim: SocketAddr, claim: DamageClaim) -> DamageOutcome {
        let DamageClaim {
            seq,
            attacker_id,
            attacker_token,
            weapon,
            shot_order,
            body_part,
            lethal,
        } = claim;
        // Reject self-attribution for both classes first: otherwise a victim's own recent shot would correlate and name it as
        // its killer.
        let Some((victim_id, victim_scope, victim_pos, victim_live)) = self.clients.get(&victim).map(|c| {
            (
                c.player.id,
                c.player.scope,
                c.player.last_pos,
                c.player.is_spawned() && c.player.is_alive(),
            )
        }) else {
            return DamageOutcome::Duplicate; // victim vanished — nothing to attribute
        };
        // A corpse or a player not yet in the world takes no damage; a lethal report precedes its death commit.
        if attacker_id == victim_id || !victim_live {
            return DamageOutcome::NoMatchingShot;
        }
        if attacker_id == NO_PLAYER {
            return self.report_environment_damage(victim, seq, attacker_token, weapon, shot_order, body_part, lethal);
        }
        if self.teammate_of_victim(&victim, attacker_id, attacker_token) {
            return DamageOutcome::FriendlyFire;
        }
        // Validate + attribute by weapon class. Melee has no `WeaponShot`, so it takes the
        // proximity/cadence path instead of shot correlation.
        if is_melee_weapon(weapon) {
            // Wire contract: a melee report carries `shot_order = 0` (there is no shot to name). Fail closed on a
            // nonzero order instead of silently ignoring it, so the packet semantics stay honest.
            if shot_order != 0 {
                return DamageOutcome::NoMatchingShot;
            }
            return self.report_melee_damage(victim, seq, attacker_id, attacker_token, weapon, body_part);
        }
        if is_area_damage_weapon(weapon) {
            if shot_order != 0 {
                return DamageOutcome::NoMatchingShot;
            }
            return self.report_area_damage(victim, seq, attacker_id, attacker_token, weapon, body_part, lethal);
        }
        if is_vehicle_damage_weapon(weapon) {
            if shot_order != 0 {
                return DamageOutcome::NoMatchingShot;
            }
            return self.report_vehicle_damage(victim, seq, attacker_id, attacker_token, weapon, body_part);
        }
        // Hitscan id with order 0 = a gun-butt bash under the firearm id (a real replayed bullet always has order >= 1):
        // validate it as melee, keeping the firearm id.
        if is_hitscan_weapon(weapon) && shot_order == 0 {
            return self.report_melee_damage(victim, seq, attacker_id, attacker_token, weapon, body_part);
        }
        // Any other bullet (a vehicle gun's) names its exact ray: order 0 would match every recent one and dodge the
        // per-shot credit guard.
        if shot_order == 0 {
            return DamageOutcome::NoMatchingShot;
        }
        let Some(floor) = self.correlate_shot(
            attacker_id,
            attacker_token,
            weapon,
            shot_order,
            victim_scope,
            victim_id,
            victim_pos,
        ) else {
            return DamageOutcome::NoMatchingShot;
        };
        let Some(c) = self.clients.get_mut(&victim) else {
            return DamageOutcome::Duplicate;
        };
        if c.player
            .accept_damage(seq, attacker_id, attacker_token, shot_order, self.now)
        {
            // Stamp the last damager for death attribution (only the winning, deduped report).
            c.player.record_damage(LastDamage {
                attacker: Some((attacker_id, attacker_token)),
                actor: None,
                world_weapon: None,
                weapon,
                body_part,
            });
            DamageOutcome::Accepted { weapon, floor }
        } else {
            DamageOutcome::Duplicate
        }
    }

    /// Death attribution for a committed death: the last damager this life, validated live by id + generation; no killer
    /// and its cause when environmental damage was the last; else no killer and the pose weapon. Read-only (the record is
    /// cleared by the respawn grant).
    ///
    /// An accepted stealth kill takes precedence only over a death whose pose is the stealth one: an accepted kill that never
    /// played leaves the victim free to die of something else, which must not be recorded as a knife kill. Matched on the
    /// anim GROUP alone (exclusive to this kill), not the pose weapon or anim id.
    pub(crate) fn death_context(&self, victim: SocketAddr, pose_weapon: u32, pose_anim_group: u16) -> DeathContext {
        let stealth_pose = pose_anim_group == STEALTH_KILL_ANIM_GROUP;
        if let Some(p) = self
            .clients
            .get(&victim)
            .filter(|_| stealth_pose)
            .and_then(|c| c.player.stealth_pending(self.now))
        {
            let live = self
                .clients
                .by_id(p.attacker_id)
                .is_some_and(|c| c.conn.token == p.attacker_token);
            if live && !self.teammate_of_victim(&victim, p.attacker_id, p.attacker_token) {
                return DeathContext {
                    killer: Some(p.attacker_id),
                    actor: None,
                    world_weapon: None,
                    weapon: KNIFE_WEAPON,
                    body_part: STEALTH_KILL_BODY_PART,
                };
            }
        }
        let victim_player = self.clients.get(&victim).map(|c| &c.player);
        let attribution = victim_player.and_then(|p| p.vehicle_kill(self.now).or(p.last_damage));
        if let Some(d) = attribution {
            // Environmental damage last (the killing blow names the killer): no killer, its cause is the weapon.
            let Some((attacker_id, attacker_token)) = d.attacker else {
                return DeathContext {
                    killer: None,
                    actor: d.actor,
                    world_weapon: d.world_weapon,
                    weapon: d.weapon,
                    body_part: d.body_part,
                };
            };
            let live = self
                .clients
                .by_id(attacker_id)
                .is_some_and(|c| c.conn.token == attacker_token);
            // Credited while they were enemies, then the team changed: a teammate is nobody's killer.
            if live && !self.teammate_of_victim(&victim, attacker_id, attacker_token) {
                return DeathContext {
                    killer: Some(attacker_id),
                    actor: None,
                    world_weapon: None,
                    weapon: d.weapon,
                    body_part: d.body_part,
                };
            }
        }
        DeathContext {
            killer: None,
            actor: None,
            world_weapon: None,
            weapon: pose_weapon,
            body_part: 0,
        }
    }

    // Contact-damage report (melee ids and gun-butts). The attacker must be a live current generation holding the weapon,
    // within reach and within cadence; the victim's seq dedups retransmits. Order: read-only attacker check -> victim
    // dedup + commit -> record the credited hit, so a rejected hit advances no state.
    pub(super) fn report_melee_damage(
        &mut self,
        victim: SocketAddr,
        seq: u32,
        attacker_id: u32,
        attacker_token: u32,
        weapon: u32,
        body_part: u32,
    ) -> DamageOutcome {
        // Victim must be materialized + alive (it ran the native hit); read its position for the reach test
        // before any mutable borrow.
        let Some(vc) = self.clients.get(&victim) else {
            return DamageOutcome::Duplicate;
        };
        // Self-attribution is already rejected by `report_damage` before this branch (fists 0 skip the inventory
        // gate and distance-to-self is 0, so it must not reach the reach test).
        if !(vc.player.is_spawned() && vc.player.is_alive()) {
            return DamageOutcome::NoMatchingShot;
        }
        let (victim_pos, victim_scope) = (vc.player.last_pos(), vc.player.scope);
        if !self.correlate_melee(attacker_id, attacker_token, weapon, false, victim_pos, victim_scope) {
            return DamageOutcome::NoMatchingShot;
        }
        // Idempotency (shot_order = 0 -> seq-only dedup); drops retransmits/stale seq.
        let Some(vc) = self.clients.get_mut(&victim) else {
            return DamageOutcome::Duplicate;
        };
        if !vc.player.accept_damage(seq, attacker_id, attacker_token, 0, self.now) {
            return DamageOutcome::Duplicate;
        }
        // Stamp the last damager for death attribution (only the winning, deduped report).
        vc.player.record_damage(LastDamage {
            attacker: Some((attacker_id, attacker_token)),
            actor: None,
            world_weapon: None,
            weapon,
            body_part,
        });
        // Credited: open the attacker's cadence window for the next hit.
        self.record_melee_hit(attacker_id);
        DamageOutcome::Accepted {
            weapon,
            floor: weapons::MELEE_DAMAGE_FLOOR,
        }
    }

    // A ram, run-over or rotor hit: credited to a live current generation that drives (seat 0) a vehicle that is not a
    // wreck, in the victim's scope, within VEHICLE_RAM_REACH of it. A passenger or an empty rolling vehicle names nobody.
    pub(super) fn report_vehicle_damage(
        &mut self,
        victim: SocketAddr,
        seq: u32,
        attacker_id: u32,
        attacker_token: u32,
        weapon: u32,
        body_part: u32,
    ) -> DamageOutcome {
        let Some(vc) = self.clients.get(&victim) else {
            return DamageOutcome::Duplicate;
        };
        if !(vc.player.is_spawned() && vc.player.is_alive()) {
            return DamageOutcome::NoMatchingShot;
        }
        let (victim_id, victim_pos, victim_scope) = (vc.player.id, vc.player.last_pos(), vc.player.scope);
        let now = self.now;
        let driver_live = self.clients.by_id(attacker_id).is_some_and(|c| {
            c.conn.token == attacker_token && c.player.is_spawned() && c.player.is_alive() && !c.player.frozen
        });
        let driven_near = self.vehicle_seat_of(attacker_id).is_some_and(|(vehicle_id, seat)| {
            seat == 0
                && self.vehicles.get(vehicle_id).is_some_and(|v| {
                    !v.wrecked
                        && v.scope == victim_scope
                        && (vehicle_models::is_helicopter(v.model) || v.moved_lately(now))
                        && (0..3).map(|i| (v.pos[i] - victim_pos[i]).powi(2)).sum::<f32>()
                            <= VEHICLE_RAM_REACH * VEHICLE_RAM_REACH
                })
        });
        if !(driver_live && driven_near) {
            return DamageOutcome::NoMatchingShot;
        }
        if self.passes_through(attacker_id, victim_id) {
            return DamageOutcome::Ghost;
        }
        let Some(vc) = self.clients.get_mut(&victim) else {
            return DamageOutcome::Duplicate;
        };
        if !vc.player.accept_damage(seq, attacker_id, attacker_token, 0, now) {
            return DamageOutcome::Duplicate;
        }
        vc.player.record_damage(LastDamage {
            attacker: Some((attacker_id, attacker_token)),
            actor: None,
            world_weapon: None,
            weapon,
            body_part,
        });
        DamageOutcome::Accepted { weapon, floor: 0.0 }
    }

    // Environmental damage names no attacker (`NO_PLAYER`, token 0, order 0) and a known cause. It credits nobody, so the
    // checks are the cause and the per-cause rate of the summed reports; the caller checked the victim alive.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn report_environment_damage(
        &mut self,
        victim: SocketAddr,
        seq: u32,
        attacker_token: u32,
        weapon: u32,
        shot_order: u32,
        body_part: u32,
        lethal: bool,
    ) -> DamageOutcome {
        if attacker_token != 0 || shot_order != 0 || !is_environment_damage_weapon(weapon) {
            return DamageOutcome::NoMatchingShot;
        }
        let Some(vc) = self.clients.get_mut(&victim) else {
            return DamageOutcome::Duplicate;
        };
        let player = &mut vc.player;
        let now = self.now;
        let cause = (NO_PLAYER, 0, weapon);
        let bypass = lethal && !player.lethal_tick_reported;
        let too_soon = !bypass
            && player.tick_credits.iter().any(|&(id, token, w, at)| {
                (id, token, w) == cause && now.saturating_duration_since(at) < TICK_REPORT_MIN_INTERVAL
            });
        if too_soon || !player.accept_damage(seq, NO_PLAYER, 0, 0, now) {
            return DamageOutcome::Duplicate;
        }
        player.tick_credits.retain(|&(id, token, w, at)| {
            (id, token, w) != cause && now.saturating_duration_since(at) < TICK_REPORT_MIN_INTERVAL
        });
        player.tick_credits.push((NO_PLAYER, 0, weapon, now));
        player.lethal_tick_reported |= lethal;
        // Not `record_damage`: a pending vehicle killer survives, since the blast of the vehicle it blew up may reach this
        // victim with an author its client cannot name.
        player.last_damage = Some(LastDamage {
            attacker: None,
            actor: None,
            world_weapon: None,
            weapon,
            body_part,
        });
        DamageOutcome::Accepted { weapon, floor: 0.0 }
    }

    // The attacker is not required alive: its grenade still flies after it dies.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn report_area_damage(
        &mut self,
        victim: SocketAddr,
        seq: u32,
        attacker_id: u32,
        attacker_token: u32,
        weapon: u32,
        body_part: u32,
        lethal: bool,
    ) -> DamageOutcome {
        let Some(vc) = self.clients.get(&victim) else {
            return DamageOutcome::Duplicate;
        };
        if !(vc.player.is_spawned() && vc.player.is_alive()) {
            return DamageOutcome::NoMatchingShot;
        }
        let victim_key = (vc.player.id, vc.conn.token);
        let victim_pos = vc.player.last_pos();
        let victim_scope = vc.player.scope;
        let now = self.now;
        let continuous = is_continuous_damage_weapon(weapon);
        let bypass = lethal && !vc.player.lethal_tick_reported;
        let too_soon = continuous
            && !bypass
            && vc.player.tick_credits.iter().any(|&(id, token, w, at)| {
                (id, token, w) == (attacker_id, attacker_token, weapon)
                    && now.saturating_duration_since(at) < TICK_REPORT_MIN_INTERVAL
            });
        if too_soon {
            return DamageOutcome::Duplicate;
        }
        let Some(index) = self
            .clients
            .by_id(attacker_id)
            .filter(|c| c.conn.token == attacker_token)
            .and_then(|c| {
                c.player.combat.area_cause(
                    weapon,
                    victim_key,
                    victim_pos,
                    victim_scope,
                    c.player.clock.least(now),
                    |(id, epoch)| self.vehicles.get(id).filter(|v| v.epoch == epoch).map(|v| v.pos),
                )
            })
        else {
            return DamageOutcome::NoMatchingShot;
        };
        let Some(vc) = self.clients.get_mut(&victim) else {
            return DamageOutcome::Duplicate;
        };
        if !vc.player.accept_damage(seq, attacker_id, attacker_token, 0, now) {
            return DamageOutcome::Duplicate;
        }
        if continuous {
            let credits = &mut vc.player.tick_credits;
            credits.retain(|&(id, token, w, at)| {
                (id, token, w) != (attacker_id, attacker_token, weapon)
                    && now.saturating_duration_since(at) < TICK_REPORT_MIN_INTERVAL
            });
            credits.push((attacker_id, attacker_token, weapon, now));
            vc.player.lethal_tick_reported |= lethal;
        }
        let Some(ac) = self
            .clients
            .by_id_mut(attacker_id)
            .filter(|c| c.conn.token == attacker_token)
        else {
            return DamageOutcome::Duplicate;
        };
        let cause_weapon = ac
            .player
            .combat
            .strike_area_cause(index, weapon, victim_key, ac.player.clock.least(now));
        let Some(vc) = self.clients.get_mut(&victim) else {
            return DamageOutcome::Duplicate;
        };
        vc.player.record_damage(LastDamage {
            attacker: Some((attacker_id, attacker_token)),
            actor: None,
            world_weapon: None,
            weapon: cause_weapon,
            body_part,
        });
        DamageOutcome::Accepted {
            weapon: cause_weapon,
            floor: 0.0,
        }
    }

    // Read-only contact check: attacker live (id + token), not cuffed, with its fire enabled, in the victim's scope,
    // holding the weapon (fists always), within MAX_MELEE_DIST, not inside the cadence window. The window is game time, or
    // real time for a blow `summed` by its client.
    pub(super) fn correlate_melee(
        &self,
        attacker_id: u32,
        attacker_token: u32,
        weapon: u32,
        summed: bool,
        victim_pos: [f32; 3],
        victim_scope: WorldScope,
    ) -> bool {
        let Some(c) = self.clients.by_id(attacker_id) else {
            return false;
        };
        if c.conn.token != attacker_token || c.player.scope != victim_scope {
            return false;
        }
        if !(c.player.is_spawned() && c.player.is_alive())
            || c.player.frozen
            || c.player.cuffed()
            || c.player.control_disabled(CONTROL_FIRE)
        {
            return false;
        }
        if weapon != 0 && c.player.held_slot(weapon).is_none() {
            return false;
        }
        if !c.player.melee_cadence_ok(MELEE_MIN_INTERVAL, summed, self.now) {
            return false;
        }
        let apos = c.player.last_pos();
        let d2: f32 = (0..3).map(|i| (apos[i] - victim_pos[i]).powi(2)).sum();
        d2 <= MAX_MELEE_DIST * MAX_MELEE_DIST
    }

    // Record the credited melee hit's time on the attacker, opening its cadence window. No-op if the
    // attacker vanished between correlate and here.
    pub(super) fn record_melee_hit(&mut self, attacker_id: u32) {
        if let Some(c) = self.clients.by_id_mut(attacker_id) {
            c.player.record_melee_hit(self.now);
        }
    }

    /// How far from a hitscan ray the player `victim_id` may have been: its vehicle's speed while seated, else its own.
    pub(super) fn hit_reach(&self, victim_id: u32) -> f32 {
        let (moved, seat_reach) = match self.vehicle_seat_of(victim_id) {
            Some((vehicle_id, _)) => (
                self.vehicles
                    .get(vehicle_id)
                    .map_or(0.0, |v| v.moved_in(SHOT_VICTIM_FRAME_AGE, self.now)),
                SEATED_VICTIM_REACH,
            ),
            None => (
                self.clients
                    .by_id(victim_id)
                    .map_or(0.0, |c| c.player.moved_in(SHOT_VICTIM_FRAME_AGE)),
                0.0,
            ),
        };
        SHOT_VICTIM_REACH + seat_reach + moved
    }

    // The least loss of the named attacker's (id + matching generation token) recent accepted shot, fired in the victim's
    // scope, whose ray passed the path the victim walked since the moment the shooter saw; None without one. Whether it
    // reached the body is the victim's own native trace: the server has no collision world.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn correlate_shot(
        &self,
        attacker_id: u32,
        attacker_token: u32,
        weapon: u32,
        shot_order: u32,
        victim_scope: WorldScope,
        victim_id: u32,
        victim_pos: [f32; 3],
    ) -> Option<f32> {
        let c = self.clients.by_id(attacker_id)?;
        if c.conn.token != attacker_token {
            return None;
        }
        let reach = self.hit_reach(victim_id);
        let victim = self.clients.by_id(victim_id);
        let now = self.now;
        c.player
            .combat
            .recent_shots()
            .iter()
            .rev()
            .find(|s| {
                s.scope == victim_scope
                    && s.weapon == weapon
                    && self.now.saturating_duration_since(s.time) <= SHOT_CORRELATION_WINDOW
                    && s.order == shot_order
                    && {
                        let end = extended_ray(s.start, s.end);
                        let seen = s.time.checked_sub(s.view_age).unwrap_or(s.time);
                        victim
                            .and_then(|v| v.player.history.distance_to_ray(s.start, end, seen, now))
                            .unwrap_or_else(|| dist2_to_segment(victim_pos, s.start, end).sqrt())
                            <= reach
                    }
            })
            .map(|s| s.floor)
    }

    /// Where the recipients the rays of the player at `shooter` can matter to stood at the moment it saw: each stands
    /// there for the rays, on foot or with the vehicle it sits in.
    pub(crate) fn shot_rewinds(
        &self,
        shooter: SocketAddr,
        recipients: &[SocketAddr],
        rays: &[Ray],
    ) -> HashMap<SocketAddr, ShotRewind> {
        let Some(c) = self.clients.get(&shooter) else {
            return HashMap::new();
        };
        let view_age = shot_view_age(c);
        let shooter_seat = self.vehicle_seat_of(c.player.id).map(|(vehicle, _)| vehicle);
        let now = self.now;
        let when = now.checked_sub(view_age).unwrap_or(now);
        recipients
            .iter()
            .filter_map(|addr| {
                let c = self.clients.get(addr)?;
                let rewind = match self.vehicle_seat_of(c.player.id) {
                    None => ShotRewind::Body(rewound_body(c, when, rays)?),
                    // A vehicle the shooter sits in carries its rays along with it.
                    Some((vehicle, _)) if Some(vehicle) != shooter_seat => self.rewound_vehicle(vehicle, when, rays)?,
                    Some(_) => return None,
                };
                Some((*addr, rewind))
            })
            .collect()
    }

    // Where vehicle `id` stood for rays aimed at `when`: only one they can matter to, where its frames are. A frozen
    // vehicle is held where it stands, a wreck is out of the game's rules.
    pub(super) fn rewound_vehicle(&self, id: u32, when: Instant, rays: &[Ray]) -> Option<ShotRewind> {
        let v = self.vehicles.get(id)?;
        if v.frozen || v.wrecked {
            return None;
        }
        let pose = self.vehicle_poses.get(&id)?.at(when)?;
        near_rays(pose.pos, rays, VEHICLE_REWIND_REACH).then_some(ShotRewind::Vehicle {
            id,
            epoch: v.epoch,
            pos: pose.pos,
            rot: pose.rot,
        })
    }

    /// The shot of `shooter` claims to have hit player `victim`: judged once the frames of when it reached it are in.
    pub(crate) fn note_hit(&mut self, victim: u32, shooter: u32, weapon: u32, ray: Ray) {
        let damage = self.shot_damage(shooter, weapon);
        let shooter_group = self.damage_group_of(shooter);
        let seated = self.vehicle_seat_of(victim).is_some();
        let view_age = self.clients.by_id(shooter).map_or(Duration::ZERO, shot_view_age);
        let Some(c) = self.clients.by_id_mut(victim) else {
            return;
        };
        // None hurts by the game's own rules: a seat shields its body, a teammate's bullet is refused, so is one its client
        // may still refuse as protected, a paused game feels nothing, a client not shown its shooter never gets the shot,
        // and one not at its position yet is not there to hit.
        if seated
            || !c.player.in_world()
            || c.player.mover.warping()
            || c.player.paused
            || !c.player.streamed_players.contains(shooter)
            || damage <= 0.0
            || same_damage_group(shooter_group, c.player.damage_group)
            || c.player.damage_proof.may_refuse(DamageClass::Players, self.now)
        {
            return;
        }
        // The oldest are the next to be judged: a fast weapon is sampled instead of never coming due.
        if c.player.pending_hits.len() == PENDING_HITS_CAP {
            return;
        }
        let now = self.now;
        let Some(rewound) = rewound_body(c, now.checked_sub(view_age).unwrap_or(now), &[ray]) else {
            return;
        };
        c.player.pending_hits.push_back(PendingHit {
            shooter,
            ray,
            damage,
            at: now,
            rewound,
        });
    }

    /// Judges the hits on player `id` whose moment has passed against where it stood for the ray: a ray through its body
    /// that did not hurt it counts against it.
    pub(crate) fn settle_hits(&mut self, id: u32, now: Instant) {
        let Some(c) = self.clients.by_id_mut(id) else {
            return;
        };
        if c.player.pending_hits.is_empty() {
            return;
        }
        // What already counted stays: pausing on and off must not wipe a body's record.
        if c.player.paused {
            c.player.pending_hits.clear();
            return;
        }
        let due = hit_wait(c);
        while let Some(hit) = c.player.pending_hits.front().copied() {
            let until = hit.at + due;
            if now < until {
                break;
            }
            c.player.pending_hits.pop_front();
            let end = extended_ray(hit.ray.0, hit.ray.1);
            if dist2_to_segment(hit.rewound, hit.ray.0, end) <= SURE_HIT_REACH * SURE_HIT_REACH {
                c.player.hit_ledger.hit(hit.shooter, hit.damage, Duration::ZERO, now);
            }
        }
        if let Some(unfelt) = c.player.hit_ledger.verdict(now) {
            self.suspect_unfelt(id, SuspicionClass::GodMode, unfelt, now);
        }
    }

    /// What frames do not bring in: the hits on bodies that stopped sending them and the vehicles' full ledgers.
    pub(crate) fn settle_quiet_hits(&mut self, now: Instant) {
        let quiet: Vec<u32> = self
            .clients
            .values()
            .filter(|c| {
                c.player
                    .pending_hits
                    .front()
                    .is_some_and(|hit| now.saturating_duration_since(hit.at) >= QUIET_HIT_DEADLINE)
            })
            .map(|c| c.player.id)
            .collect();
        for id in quiet {
            self.settle_hits(id, now);
        }
        for i in 0..self.vehicles.len() {
            let Some(unfelt) = self.vehicles[i].hit_ledger.verdict(now) else {
                continue;
            };
            let driver_inactive = self.driver_inactive(self.vehicles[i].id);
            let v = &self.vehicles[i];
            if let Some(controller) = controller_of(v, driver_inactive)
                && v.hit_owner == Some(controller)
                && !v.wrecked
            {
                self.suspect_unfelt(controller, SuspicionClass::VehicleGodMode, unfelt, now);
            }
        }
    }

    pub(super) fn shot_damage(&self, shooter: u32, weapon: u32) -> f32 {
        let tier = self
            .clients
            .by_id(shooter)
            .map_or(WEAPON_SKILL_STD, |c| c.player.weapon_tier(weapon));
        self.weapon_properties
            .get(weapon, tier)
            .map_or(0.0, |values| values[WEAPON_PROPERTY_DAMAGE])
    }

    /// The shot of `shooter` claims to have hit vehicle `id`: one its controller's copy should show lost health.
    pub(crate) fn note_vehicle_hit(&mut self, id: u32, shooter: u32, weapon: u32, ray: Ray) {
        let now = self.now;
        let driver_inactive = self.driver_inactive(id);
        let damage = self.shot_damage(shooter, weapon);
        let view_age = self.clients.by_id(shooter).map_or(Duration::ZERO, shot_view_age);
        let Some(v) = self.vehicles.get(id) else {
            return;
        };
        // Where the shooter saw it: where its controller's copy stood for the ray.
        let seen = self
            .vehicle_poses
            .get(&id)
            .and_then(|h| h.at(now.checked_sub(view_age).unwrap_or(now)))
            .map_or(v.pos, |pose| pose.pos);
        let end = extended_ray(ray.0, ray.1);
        if v.wrecked
            || v.frozen
            || damage <= 0.0
            || BULLETPROOF_VEHICLES.contains(&v.model)
            || vehicle_models::is_rc(v.model)
            || dist2_to_segment(seen, ray.0, end).sqrt() > SURE_VEHICLE_HIT_REACH
        {
            return;
        }
        let Some(controller) = controller_of(v, driver_inactive) else {
            return;
        };
        // A controller not shown the shooter never gets the shot, and a copy that may still hold the vehicle damage-proof
        // refuses it (ADR 0134).
        let Some(wait) = self
            .clients
            .by_id(controller)
            .filter(|c| {
                c.player.streamed_players.contains(shooter)
                    && !v.damage_proof
                    && !c.player.vehicle_proof_removals.may_refuse(id, now)
            })
            .map(hit_wait)
        else {
            return;
        };
        if let Some(v) = self.vehicles.get_mut(id) {
            if v.hit_owner != Some(controller) {
                v.hit_owner = Some(controller);
                v.hit_ledger.reset();
            }
            v.hit_ledger.hit(shooter, damage, wait, now);
        }
    }

    /// The living player the player aims at. Its latest frame named it; checked again as either may have died or frozen,
    /// the player lost its aim, the target left (its id may have a new occupant) or gone out of the stream since.
    pub(crate) fn player_aim_target(&self, id: u32) -> Option<u32> {
        let client = self.clients.by_id(id)?;
        let (target, token) = client.player.aim_target?;
        let shown = client.player.in_control()
            && !client.player.control_disabled(CONTROL_AIM)
            && client.player.streamed_players.contains(target);
        let alive = self
            .clients
            .by_id(target)
            .is_some_and(|c| c.conn.token == token && c.player.in_world());
        (shown && alive).then_some(target)
    }

    /// Takes the aim target `claim` of the player's accepted frame: a living player shown to it, near its camera ray.
    /// Anything else reads as none: the frame itself is good, and the claim only feeds a reader.
    pub(crate) fn update_aim_target(&mut self, id: u32, claim: u16) {
        let Some(client) = self.clients.by_id(id) else {
            return;
        };
        if claim == NO_AIM_TARGET && client.player.aim_target.is_none() {
            return;
        }
        let player = &client.player;
        let target = u32::from(claim);
        let aimable = claim != NO_AIM_TARGET
            && target != id
            && player.in_control()
            && !player.control_disabled(CONTROL_AIM)
            && player.streamed_players.contains(target);
        let checked = self
            .clients
            .by_id(target)
            .filter(|_| aimable)
            .filter(|t| {
                let (pos, cam) = (player.last_pos, player.last_cam);
                let along = |d: f32| [pos[0] + cam[0] * d, pos[1] + cam[1] * d, pos[2] + cam[2] * d];
                let reach = SHOT_HIT_REACH + t.player.moved_in(SHOT_HIT_LAG);
                t.player.in_world()
                    && dist2_to_segment(t.player.last_pos, along(-AIM_CAMERA_BACK), along(AIM_RAY_LENGTH))
                        <= reach * reach
            })
            .map(|t| (target, t.conn.token));
        if let Some(c) = self.clients.by_id_mut(id) {
            c.player.aim_target = checked;
        }
    }

    /// What an accepted shot of the player at `addr` hit, of what it claims: a living player shown to it near the end of
    /// the ray, a vehicle streamed to it, each of the generation the shooter saw, or an object shown to it within its
    /// reach of the end. Anything else reads as none: the shot itself passed its checks.
    pub(crate) fn checked_shot_hit(&self, addr: SocketAddr, hit: ShotHit, end: [f32; 3]) -> ShotHit {
        let Some(client) = self.clients.get(&addr) else {
            return ShotHit::None;
        };
        let dist2 = |a: [f32; 3]| (0..3).map(|i| (a[i] - end[i]).powi(2)).sum::<f32>();
        let now = self.now;
        let view = client.reliable.rtt().unwrap_or(UNMEASURED_RTT).min(HIT_SETTLE_MAX_RTT) + SHOT_CLAIM_VIEW_AGE;
        let from = now.checked_sub(view).unwrap_or(now);
        // Within `reach` of the end of the ray over `from..=until` of the player's way.
        let player_near = |id: u32, reach: f32, from: Instant, until: Instant| {
            self.clients.by_id(id).is_some_and(|t| {
                t.player.in_world()
                    && t.player
                        .history
                        .distance_to_ray(end, end, from, until)
                        .unwrap_or_else(|| dist2(t.player.last_pos).sqrt())
                        <= reach
            })
        };
        let vehicle_near = |id: u32, reach: f32| self.vehicles.get(id).is_some_and(|v| dist2(v.pos) <= reach * reach);
        // Within `reach` of the end of the ray over `from..=until` alone of a player's or vehicle's way: an object mark's
        // reach holds only there, as its size or parent changed at the ends.
        let player_way_near = |id: u32, reach: f32, from: Instant, until: Instant| {
            self.clients.by_id(id).is_some_and(|t| {
                t.player.in_world()
                    && t.player
                        .history
                        .distance_to_ray_within(end, end, from, until, t.player.last_pos)
                        .is_some_and(|d| d <= reach)
            })
        };
        let vehicle_way_near = |id: u32, reach: f32, from: Instant, until: Instant| {
            self.vehicles.get(id).is_some_and(|v| {
                self.vehicle_poses
                    .get(&id)
                    .map_or(Some(dist2(v.pos).sqrt()), |h| {
                        h.distance_to_ray_within(end, end, from, until, v.pos)
                    })
                    .is_some_and(|d| d <= reach)
            })
        };
        let checked = match hit {
            ShotHit::None => true,
            ShotHit::Player { id, token } => {
                id != client.player.id
                    && client.player.streamed_players.contains(id)
                    && self.clients.by_id(id).is_some_and(|c| c.conn.token == token)
                    && player_near(id, SHOT_CLAIM_REACH, from, now)
            }
            ShotHit::Vehicle { id, epoch } => {
                client.player.streamed_vehicles.contains(&id)
                    && self.vehicles.get(id).is_some_and(|v| v.epoch == epoch)
                    && vehicle_near(id, SHOT_HIT_VEHICLE_REACH)
            }
            ShotHit::Object { id } => {
                client.shown_objects.contains_key(&id)
                    && self
                        .objects
                        .shot_marks(id, from, now)
                        .into_iter()
                        .any(|(mark, reach)| match mark {
                            ShotMark::Path(way) => way
                                .iter()
                                .any(|&(a, b)| dist2_segments(a, b, end, end).sqrt() <= reach + SHOT_HIT_OBJECT_SLACK),
                            ShotMark::Player { id, from, until } => {
                                player_way_near(id, reach + SHOT_CLAIM_REACH, from, until)
                            }
                            ShotMark::Vehicle { id, from, until } => {
                                vehicle_way_near(id, reach + SHOT_HIT_VEHICLE_REACH, from, until)
                            }
                        })
            }
        };
        if checked { hit } else { ShotHit::None }
    }

    /// Checks a stealth-kill request against the server's own view of both players; nothing changes unless everything
    /// passes. On success claims the attacker's cadence (a refusal keeps it: each request costs a Lua dispatch) and returns
    /// the pair, for the `player_stealth_kill` handlers and `commit_stealth_kill`.
    pub(crate) fn accept_stealth_kill(
        &mut self,
        attacker_id: u32,
        victim_id: u32,
        victim_token: u32,
    ) -> Result<StealthKill, StealthKillReject> {
        let kill = self.check_stealth_kill(attacker_id, victim_id, victim_token)?;
        let attacker = self
            .clients
            .by_id_mut(attacker_id)
            .ok_or(StealthKillReject::NoSuchAttacker)?;
        if !attacker.player.stealth_cadence_ok(STEALTH_KILL_MIN_INTERVAL, self.now) {
            return Err(StealthKillReject::TooSoon);
        }
        attacker.player.record_stealth_kill(self.now);
        Ok(kill)
    }

    /// Reserves the victim of a kill its handlers let through, unless they changed what allowed it; the pair to broadcast.
    pub(crate) fn commit_stealth_kill(
        &mut self,
        attacker_id: u32,
        victim_id: u32,
        victim_token: u32,
    ) -> Result<StealthKill, StealthKillReject> {
        let kill = self.check_stealth_kill(attacker_id, victim_id, victim_token)?;
        if let Some(c) = self.clients.by_id_mut(victim_id) {
            // Owns the victim for the window: blocks a second kill, and carries the attribution the death
            // arriving ~2s later resolves through the ordinary `player_death` join.
            c.player
                .reserve_stealth_victim(STEALTH_KILL_VICTIM_WINDOW, attacker_id, kill.attacker_token, self.now);
            let wait = c.death_wait();
            c.player
                .doom_after(STEALTH_KILL_DEATH_DELAY, wait, STEALTH_KILL_POSE, self.now);
        }
        Ok(kill)
    }

    /// The gameplay rules of a stealth kill. Geometry mirrors the game: forward = (-sin yaw, cos yaw), attacker behind =
    /// dot(victim.pos - attacker.pos, victim.forward) > 0.
    pub(super) fn check_stealth_kill(
        &self,
        attacker_id: u32,
        victim_id: u32,
        victim_token: u32,
    ) -> Result<StealthKill, StealthKillReject> {
        if attacker_id == victim_id {
            return Err(StealthKillReject::SelfTarget);
        }
        let attacker = self
            .clients
            .by_id(attacker_id)
            .ok_or(StealthKillReject::NoSuchAttacker)?;
        if attacker.player.frozen || self.vehicles.remote_of(attacker_id).is_some() {
            return Err(StealthKillReject::AttackerFrozen);
        }
        if attacker.player.cuffed() {
            return Err(StealthKillReject::AttackerCuffed);
        }
        // The kill is a knife attack at an aimed-at victim.
        if attacker.player.control_disabled(CONTROL_FIRE | CONTROL_AIM) {
            return Err(StealthKillReject::AttackerControlDisabled);
        }
        let victim = self.clients.by_id(victim_id).ok_or(StealthKillReject::NoSuchVictim)?;
        // Generation check: a request that raced an id reuse must not land on the new occupant of that id.
        if victim.conn.token != victim_token {
            return Err(StealthKillReject::NoSuchVictim);
        }
        if !attacker.player.in_world() {
            return Err(StealthKillReject::AttackerNotLive);
        }
        if !victim.player.in_world() {
            return Err(StealthKillReject::VictimNotLive);
        }
        if attacker.player.scope != victim.player.scope {
            return Err(StealthKillReject::DifferentScope);
        }
        if same_damage_group(attacker.player.damage_group, victim.player.damage_group) {
            return Err(StealthKillReject::FriendlyFire);
        }
        if victim.player.damage_proof.refuses(DamageClass::Players) {
            return Err(StealthKillReject::VictimDamageProof);
        }
        // The knife must be the weapon actually in hand, not merely owned: the native path is a knife-only melee
        // branch, and `armed_weapon` is the server's own reconciled view of what the player holds.
        if attacker.player.armed_weapon() != KNIFE_WEAPON {
            return Err(StealthKillReject::WrongWeapon);
        }
        if victim.player.last_move_state() >= STEALTH_KILL_MOVE_STATE_RUN
            && (!victim.player.strict_checks || victim.player.last_speed >= STEALTH_MOVING_SPEED)
        {
            return Err(StealthKillReject::VictimMoving);
        }
        if victim.player.last_ducked() {
            return Err(StealthKillReject::VictimDucked);
        }
        let apos = attacker.player.last_pos();
        let vpos = victim.player.last_pos();
        let to_victim = [vpos[0] - apos[0], vpos[1] - apos[1], vpos[2] - apos[2]];
        let d2: f32 = to_victim.iter().map(|c| c * c).sum();
        if d2 > STEALTH_KILL_RANGE * STEALTH_KILL_RANGE {
            return Err(StealthKillReject::OutOfRange);
        }
        let yaw = victim.player.last_yaw().to_radians();
        let forward = [-yaw.sin(), yaw.cos()];
        if to_victim[0] * forward[0] + to_victim[1] * forward[1] <= 0.0 {
            return Err(StealthKillReject::NotBehind);
        }
        if victim.player.stealth_pending(self.now).is_some() {
            return Err(StealthKillReject::VictimAlreadyDoomed);
        }
        Ok(StealthKill {
            attacker_id,
            attacker_token: attacker.conn.token,
            victim_id,
            victim_token,
        })
    }

    /// `RemoteStealthKill` to both parties and every connection both are shown to (the attacker waits for it; the
    /// victim needs the killing half). Critical: a lost confirmation would leave a kill one client played and another
    /// didn't.
    pub(crate) fn broadcast_stealth_kill(&mut self, kill: &StealthKill) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::with_capacity(self.clients.len());
        for (&addr, c) in self.clients.iter_mut() {
            let party = c.player.id == kill.attacker_id || c.player.id == kill.victim_id;
            let shown_both = c.player.streamed_players.contains(kill.attacker_id)
                && c.player.streamed_players.contains(kill.victim_id);
            if !party && !shown_both {
                continue;
            }
            if let Some(pkt) = c
                .reliable
                .enqueue_critical(now, |event_id| Outbound::RemoteStealthKill {
                    attacker_id: kill.attacker_id,
                    attacker_token: kill.attacker_token,
                    victim_id: kill.victim_id,
                    victim_token: kill.victim_token,
                    event_id,
                })
            {
                out.push(Send::one(addr, pkt));
            }
        }
        out
    }

    /// Blows up a spawned player's live satchels: `DetonateSatchels` to the owner (those it threw up to its last handled
    /// C->S event), `RemoteSatchelDetonate` to every connection it is shown to; the detonation becomes the owner's cause.
    /// Critical: a lost detonation leaves a satchel that the next one would blow late.
    pub(crate) fn detonate_satchels(&mut self, id: u32) -> Result<Vec<Send>, DetonateError> {
        let now = self.now;
        let (&owner_addr, c) = self.clients.entry_by_id_mut(id).ok_or(DetonateError::PlayerNotFound)?;
        if !c.player.is_spawned() {
            return Err(DetonateError::PlayerNotSpawned);
        }
        if !c.player.combat.take_satchel_detonation() {
            return Err(DetonateError::NoSatchels);
        }
        // Each charge blows up where it was thrown, with what it rolled.
        for origin in c.player.combat.take_satchel_origins() {
            c.player.record_area_cause(SATCHEL_WEAPON, origin, now);
        }
        let token = c.conn.token;
        let (rev, group) = (self.damage_rev, c.player.damage_group);
        let through_event = c.reliable.delivered();
        let mut out = Vec::new();
        // `None` = that connection's critical queue overflowed (hard cap): a dead link the session prunes
        // (is_overflowed), so skip it.
        if let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| Outbound::DetonateSatchels {
            event_id,
            through_event,
        }) {
            out.push(Send::one(owner_addr, pkt));
        }
        for (&addr, c) in self.clients.iter_mut() {
            if addr == owner_addr || !c.player.streamed_players.contains(id) {
                continue;
            }
            let teammate = same_damage_group(group, c.player.damage_group);
            if let Some(pkt) = c
                .reliable
                .enqueue_critical(now, |event_id| Outbound::RemoteSatchelDetonate {
                    id,
                    player_token: token,
                    event_id,
                    relation: Relation { rev, teammate },
                })
            {
                out.push(Send::one(addr, pkt));
            }
        }
        Ok(out)
    }

    /// `DestroySatchels` to the owner for its satchels of C->S events `from_event..=through_event` (0..: all it holds).
    /// Critical: a satchel the server no longer holds could otherwise never go.
    pub(crate) fn destroy_own_satchels(&mut self, id: u32, from_event: u32, through_event: u32) -> Option<Send> {
        let now = self.now;
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::DestroySatchels {
            event_id,
            from_event,
            through_event,
        })?;
        Some(Send::one(addr, pkt))
    }

    /// A dead player's satchels go with it: observers drop them on `PlayerWasted`, the owner on `DestroySatchels` after
    /// any detonation granted before the death.
    pub(crate) fn end_satchels_for_death(&mut self, id: u32) -> Option<Send> {
        let c = self.clients.by_id_mut(id)?;
        if !c.player.combat.take_satchel_detonation() {
            return None;
        }
        let through_event = c.reliable.delivered();
        self.destroy_own_satchels(id, 0, through_event)
    }

    // A player leaving its world scope gets `ScopeChanged`: its copy drops what it had there (its satchels among the
    // projectiles; observers drop them with its puppet on stream-out), and it fences the player's throws still on the
    // way.
    pub(crate) fn fence_scope_change(&mut self, id: u32) -> Option<Send> {
        let now = self.now;
        // Its observers hide it now, even when a resource callback brings it back before the streaming pass
        // (ADR 0035): the stream-out is what drops its satchels there.
        for viewer_id in self.viewers.of_player(id).iter() {
            let Some(viewer) = self.clients.by_id_mut(viewer_id) else {
                continue;
            };
            self.viewers.hide_player(&mut viewer.player, id);
            viewer.player.owed_stream_outs.insert(id);
            self.events.push(
                now,
                GameEvent::PlayerStream(PlayerStreamChange {
                    player: PlayerId(id),
                    for_player: PlayerId(viewer_id),
                    shown: false,
                }),
            );
        }
        let (&addr, c) = self.clients.entry_by_id_mut(id)?;
        c.player.combat.drop_satchels();
        // Its shooters are gone from its copy with the world it left.
        c.player.pending_hits.clear();
        c.player.hit_ledger.reset();
        let mut fence = 0;
        let pkt = c.reliable.enqueue_critical(now, |event_id| {
            fence = event_id;
            Outbound::ScopeChanged { event_id }
        })?;
        c.player.combat.fence_throws(fence);
        Some(Send::one(addr, pkt))
    }

    // The (id, token) of `creator`, which must be a spawned player in `scope`: the gamemode's explosion or fire at `pos`
    // becomes its cause of `weapon` damage.
    pub(super) fn credit_effect(
        &mut self,
        creator: Option<u32>,
        scope: WorldScope,
        weapon: u32,
        pos: [f32; 3],
    ) -> Result<Option<(u32, u32)>, EffectError> {
        self.credit_creator(creator, scope, |player, now| player.record_area_cause(weapon, pos, now))
    }

    // The (id, token) of `creator`, which must be a spawned player in `scope`; `record` leaves the cause it gets.
    fn credit_creator(
        &mut self,
        creator: Option<u32>,
        scope: WorldScope,
        record: impl FnOnce(&mut PlayerState, Instant),
    ) -> Result<Option<(u32, u32)>, EffectError> {
        let Some(id) = creator else {
            return Ok(None);
        };
        let now = self.now;
        let c = self.clients.by_id_mut(id).ok_or(EffectError::PlayerNotFound)?;
        if !c.player.is_spawned() {
            return Err(EffectError::PlayerNotSpawned);
        }
        if c.player.scope != scope {
            return Err(EffectError::OtherWorld);
        }
        record(&mut c.player, now);
        Ok(Some((id, c.conn.token)))
    }

    // `packet(event_id)` to every spawned player in `scope` on the reliable lane; a recipient with a full queue misses it.
    // `packet` takes the event id and the recipient's damage group.
    pub(super) fn enqueue_to_scope(&mut self, scope: WorldScope, packet: impl Fn(u32, u32) -> Outbound) -> Vec<Send> {
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            if !c.player.is_spawned() || c.player.scope != scope {
                continue;
            }
            let group = c.player.damage_group;
            if let Some(pkt) = c.reliable.enqueue(now, |event_id| packet(event_id, group)) {
                out.push(Send::one(addr, pkt));
            }
        }
        out
    }

    /// `CreateExplosion` at `pos` to every spawned player in `scope`; a `creator` must be a spawned player there, and the
    /// explosion becomes its cause. A recipient with a full queue misses it.
    pub(crate) fn create_explosion(
        &mut self,
        pos: [f32; 3],
        kind: u8,
        scope: WorldScope,
        creator: Option<u32>,
    ) -> Result<Vec<Send>, EffectError> {
        let creator = self.credit_effect(creator, scope, WEAPON_EXPLOSION, pos)?;
        let (rev, group) = (self.damage_rev, self.creator_damage_group(creator));
        Ok(
            self.enqueue_to_scope(scope, |event_id, recipient| Outbound::CreateExplosion {
                event_id,
                pos,
                kind,
                creator,
                relation: Relation {
                    rev,
                    teammate: same_damage_group(group, recipient),
                },
            }),
        )
    }

    /// `CreateProjectile` of `launch` to every spawned player in `scope`; a `creator` must be a spawned player there, and a
    /// projectile that hurts becomes its cause. A recipient with a full queue misses it.
    pub(crate) fn create_projectile(
        &mut self,
        launch: ProjectileLaunch,
        scope: WorldScope,
        creator: Option<u32>,
    ) -> Result<Vec<Send>, EffectError> {
        let ProjectileLaunch {
            weapon,
            origin,
            velocity,
            forward,
            target,
        } = launch;
        let creator = self.credit_creator(creator, scope, |player, now| {
            if launch_hurts(u32::from(weapon)) {
                let speed = velocity.iter().map(|v| v * v).sum::<f32>().sqrt();
                player.record_launch_cause(u32::from(weapon), origin, speed, target, now);
            }
        })?;
        let (rev, group) = (self.damage_rev, self.creator_damage_group(creator));
        Ok(
            self.enqueue_to_scope(scope, |event_id, recipient| Outbound::CreateProjectile {
                event_id,
                weapon,
                origin,
                velocity,
                forward,
                creator,
                target,
                relation: Relation {
                    rev,
                    teammate: same_damage_group(group, recipient),
                },
            }),
        )
    }

    /// `CreateFire` at `pos` to every spawned player in `scope`; a `creator` must be a spawned player there, and the fire
    /// becomes its cause of fire damage. A recipient with a full queue misses it.
    pub(crate) fn create_fire(
        &mut self,
        pos: [f32; 3],
        size: f32,
        scope: WorldScope,
        creator: Option<u32>,
    ) -> Result<Vec<Send>, EffectError> {
        let creator = self.credit_effect(creator, scope, WEAPON_FLAMETHROWER, pos)?;
        let (rev, group) = (self.damage_rev, self.creator_damage_group(creator));
        Ok(
            self.enqueue_to_scope(scope, |event_id, recipient| Outbound::CreateFire {
                event_id,
                pos,
                size,
                creator,
                relation: Relation {
                    rev,
                    teammate: same_damage_group(group, recipient),
                },
            }),
        )
    }

    /// `ExtinguishFire` within `radius` of `pos` to every spawned player in `scope`. A recipient with a full queue misses
    /// it.
    pub(crate) fn extinguish_fire(&mut self, pos: [f32; 3], radius: f32, scope: WorldScope) -> Vec<Send> {
        self.enqueue_to_scope(scope, |event_id, _| Outbound::ExtinguishFire { event_id, pos, radius })
    }

    /// Records a suspicion the gamemode hears of, unless its class fired a moment ago.
    pub(crate) fn suspect(&mut self, id: u32, class: SuspicionClass, value: f32, limit: f32, now: Instant) {
        self.raise_suspicion(id, class, value, limit, 0, now);
    }

    pub(super) fn suspect_unfelt(&mut self, id: u32, class: SuspicionClass, unfelt: Unfelt, now: Instant) {
        self.raise_suspicion(
            id,
            class,
            unfelt.expected - unfelt.lost,
            unfelt.expected,
            unfelt.shooters,
            now,
        );
    }

    pub(super) fn raise_suspicion(
        &mut self,
        id: u32,
        class: SuspicionClass,
        value: f32,
        limit: f32,
        witnesses: u32,
        now: Instant,
    ) {
        let Some(c) = self.clients.by_id_mut(id) else {
            return;
        };
        if c.player.may_suspect(class, now) {
            warn!(id, class = class.name(), value, limit, "[SUSPECT]");
            self.events.push(
                self.now,
                GameEvent::Suspicion(PlayerSuspicion {
                    player: PlayerId(id),
                    class,
                    value,
                    limit,
                    witnesses,
                }),
            );
        }
    }

    /// Whether the player at `addr` drives an RC.
    pub(crate) fn drives_rc(&self, addr: SocketAddr) -> bool {
        self.clients
            .get(&addr)
            .is_some_and(|c| self.vehicles.remote_of(c.player.id).is_some())
    }

    /// A blast or a vehicle hit the player at `addr`.
    pub(crate) fn note_blow(&mut self, addr: SocketAddr, now: Instant) {
        if let Some(c) = self.clients.get_mut(&addr) {
            c.player.note_blow(now);
        }
    }
}
