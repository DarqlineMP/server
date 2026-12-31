//! Admission of the combat packets: shots, projectiles, satchels, stealth kills and damage reports.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::Duration;

use tracing::{debug, info, warn};

use super::{Dropped, Handled};
use crate::damage_proof::DamageClass;
use crate::event::GameEvent;
use crate::event::{
    ActorDamage, ActorDeath, PlayerDamage, PlayerProjectileCreate, PlayerRemoteExit, PlayerWeaponFire,
    RemoteExitReason, SatchelDetonateRequest, ShotTarget, StealthKillRequest,
};
use crate::ids::{ActorId, ObjectId, PlayerId, VehicleId, WorldWeaponId};
use crate::protocol::{
    CONTROL_AIM, CONTROL_FIRE, CONTROL_VEHICLE_FIRE, DAMAGE_ATTACKER_ACTOR, DAMAGE_ATTACKER_WORLD_WEAPON,
    DamageReportBody, Inbound, MAX_PROJECTILE_SPEED, MAX_VEHICLE_SHOT_RAYS, MAX_VITAL_SET, NO_PLAYER, Outbound, Ray,
    Relation, ShotHit, ShotRewind, WEAPON_EXPLOSION, WEAPON_ROCKET, WEAPON_ROCKET_HS, is_area_damage_weapon,
    is_continuous_damage_weapon, is_hitscan_weapon, is_melee_weapon, is_projectile_weapon, is_vehicle_damage_weapon,
};
use crate::roster::{
    ActorDamageClaim, ActorDamageOutcome, DamageClaim, DamageOutcome, Flood, ProjectileRelay, STEPS_PER_SECOND,
    ShotInventoryGate,
};
use crate::session::{Send, Session};
use crate::vehicle_models::VehicleWeapon;
use crate::vitals::ReportVitals;
use crate::{vehicle_models, weapons};

// A seated player's shot starts within this distance of its vehicle's last frame: the seat is off its centre on a
// long vehicle, and a fast one outruns the frame. On foot the reach is the player's (`PlayerState::fire_reach`); the far
// end is bounded per weapon (`weapons::hitscan_spec().range`).
const SEATED_FIRE_REACH: f32 = 25.0;

// The highest body part a hit may name (the piece types run 0..=9, 0 = none).
pub(in crate::session) const MAX_BODY_PART: u32 = 9;

// How far a rocket's `forward` may be off unit length and still pass as sent.
const UNIT_FORWARD_SLACK: f64 = 1e-3;

// The same for aircraft ordnance against the vehicle: its pylons are off-centre and a fast aircraft outruns its last
// frame.
const MAX_ORDNANCE_ORIGIN_DIST: f32 = 50.0;

// The fastest a projectile leaves its thrower or launcher, on top of the speed of what fires it, per physics step: the
// game's thrown weapons and rockets all stay under this.
const PROJECTILE_LAUNCH_SPEED: f32 = 0.6;

// Coarse minimum interval between accepted throws: a grenade throw animation is ~1s, so this is a
// generous spam guard; ammo is the hard limiter. Dedup/order is the reliable rx stream's job (event_id).
pub(in crate::session) const MIN_THROW_INTERVAL: Duration = Duration::from_millis(300);

// A relayed shot to each relation group: a datagram of its own to each recipient that stands back for it, one to the rest.
fn relay_shot(
    groups: Vec<(Vec<SocketAddr>, Relation)>,
    rewinds: &HashMap<SocketAddr, ShotRewind>,
    packet: impl Fn(Relation, Option<ShotRewind>) -> Outbound,
) -> Vec<Send> {
    let mut sends = Vec::new();
    for (to, relation) in groups {
        let (rewound, plain): (Vec<SocketAddr>, Vec<SocketAddr>) =
            to.into_iter().partition(|addr| rewinds.contains_key(addr));
        sends.extend(
            rewound
                .into_iter()
                .map(|addr| Send::one(addr, packet(relation, rewinds.get(&addr).copied()))),
        );
        if !plain.is_empty() {
            sends.push(Send {
                to: plain,
                packet: packet(relation, None),
            });
        }
    }
    sends
}

// A projectile's `forward` as every receiver builds its matrix from it: only a rocket is oriented, along a unit vector,
// or zero (the receiver then flies it along its velocity) when the sent one has no direction.
pub(in crate::session) fn projectile_forward(weapon: u32, forward: [f32; 3]) -> [f32; 3] {
    if weapon != WEAPON_ROCKET && weapon != WEAPON_ROCKET_HS {
        return [0.0; 3];
    }
    let len = forward.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>().sqrt();
    if len < UNIT_FORWARD_SLACK {
        return [0.0; 3];
    }
    if (len - 1.0).abs() <= UNIT_FORWARD_SLACK {
        return forward;
    }
    forward.map(|v| (f64::from(v) / len) as f32)
}

impl Session {
    pub(super) fn weapon_shot(
        &mut self,
        from: SocketAddr,
        order: u32,
        weapon: u32,
        start: [f32; 3],
        end: [f32; 3],
        props_rev: u16,
        hit: ShotHit,
    ) -> Handled {
        let now = self.roster.now();
        // validate() finds the session and refreshes liveness; finite is already enforced by decode. All
        // shot validation (lifecycle/weapon/inventory/origin/range/rate) happens before we record +
        // relay the shot; an accepted shot is also surfaced to the gamemode as `PlayerWeaponFire`.
        let driveby_gate = self.roster.driveby_shot_gate(from, weapon);
        let seat = self.roster.seat_at(from);
        let driving_rc = self.roster.drives_rc(from);
        let allowed = self.roster.weapon_allowed(weapon);
        // The bounds of the weapon properties the shooter had applied when it fired.
        // One instant for both, so a grace edge cannot pass the shot on one table and floor it by another.
        let fired = now;
        let scales = self.roster.shot_scales(from, weapon, props_rev, fired);
        let on_foot_pace = scales.and_then(|(_, interval)| self.roster.shot_pace(from, weapon, props_rev, interval));
        let floor = self.roster.shot_damage_floor(from, weapon, props_rev, fired);
        let cap = self.roster.shot_loss_cap(from, weapon, props_rev, fired);
        let (sender_id, player_token) = {
            let Some(client) = self.roster.validate(from) else {
                return Err(Dropped::NoSession);
            };
            let sender_id = client.player.id;
            let player_token = client.conn.token();
            // Lifecycle gate: only a materialized, living player fires — a PreSpawn player
            // has no ped anywhere and a corpse cannot pull a trigger.
            if !client.player.is_spawned() || !client.player.is_alive() {
                return Err(Dropped::rejected("from a dead or pre-spawn player"));
            }
            if client.player.frozen {
                return Err(Dropped::ignored("from a frozen player"));
            }
            if client.player.cuffed() {
                return Err(Dropped::ignored("from a cuffed player"));
            }
            if client.player.control_disabled(CONTROL_FIRE) {
                return Err(Dropped::ignored("from a player whose fire is disabled"));
            }
            // A passenger fires only leaning out for a drive-by, which takes aim.
            if seat.is_some_and(|(_, _, seat)| seat != 0) && client.player.control_disabled(CONTROL_AIM) {
                return Err(Dropped::ignored("from a passenger whose aim is disabled"));
            }
            // A burning ped fires these without aiming, but `on_fire` is the sender's own claim: disabled aim refuses
            // them either way.
            if weapons::fires_only_aimed(weapon) && client.player.control_disabled(CONTROL_AIM) {
                return Err(Dropped::ignored(format!(
                    "weapon {weapon} from a player whose aim is disabled"
                )));
            }
            // The body of an RC's driver stands still with no hands free.
            if driving_rc {
                return Err(Dropped::ignored("from an RC's driver"));
            }
            // Weapon sanity: a WeaponShot represents a bullet ray, so only relay a hitscan/instant-hit
            // weapon; reject a spoofed/garbage type before relay. Every hitscan id has a spec entry
            // (asserted in weapons.rs tests).
            if !is_hitscan_weapon(weapon) {
                return Err(Dropped::rejected(format!("weapon {weapon} is not hitscan")));
            }
            let Some(spec) = weapons::hitscan_spec(weapon) else {
                return Ok(vec![]); // unreachable behind is_hitscan_weapon; fail closed rather than panic
            };
            if !allowed {
                return Err(Dropped::rejected(format!(
                    "weapon {weapon} is disallowed by the gamemode"
                )));
            }
            let Some((range_scale, interval_scale)) = scales else {
                return Err(Dropped::rejected(format!(
                    "weapon properties revision {props_rev} is not in force"
                )));
            };
            // Inventory gate (ADR 0024): the weapon must be held with ammo in the server store. Strict armed equality is not
            // required: the shot itself proves holding (closes the switch-and-fire race).
            match client.player.shot_inventory_gate(weapon) {
                ShotInventoryGate::NotHeld => {
                    return Err(Dropped::rejected(format!("weapon {weapon} is not in the inventory")));
                }
                ShotInventoryGate::NoAmmo => {
                    return Err(Dropped::rejected(format!("no ammo left for weapon {weapon}")));
                }
                ShotInventoryGate::Ok => {}
            }
            // A seated shooter fires only what its seat allows, from its vehicle; one on foot from near itself.
            let (pos, reach) = match seat {
                Some((model, vehicle_pos, seat)) => {
                    if !crate::roster::seat_fires(weapon, seat, model) {
                        return Err(Dropped::rejected(format!(
                            "weapon {weapon} does not fire from seat {seat} of model {model}"
                        )));
                    }
                    (vehicle_pos, SEATED_FIRE_REACH)
                }
                None => (client.player.last_pos(), client.player.fire_reach()),
            };
            let d2: f32 = (0..3).map(|i| (start[i] - pos[i]).powi(2)).sum();
            if d2 > reach * reach {
                return Err(Dropped::rejected("origin too far from the shooter"));
            }
            // Range sanity: per-weapon (conservative bounds — see weapons.rs), scaled by the gamemode's range of the
            // weapon at the shooter's tier; rejects a wildly long spoofed ray for the weapon class.
            let len2: f32 = (0..3).map(|i| (end[i] - start[i]).powi(2)).sum();
            let range = spec.range * range_scale;
            if len2 > range * range {
                return Err(Dropped::rejected(format!("ray too long for weapon {weapon}")));
            }
            // Fire-rate / monotonic-order guard + record (Phase A). Rejects duplicates, replays,
            // reorders and impossibly fast spam (per-weapon cadence); stores the shot
            // for the DamageReport correlation. A seated shooter fires at the mode's drive-by pace, slower or
            // faster than on foot.
            let min_interval = driveby_gate.unwrap_or_else(|| spec.scaled_interval(interval_scale));
            // The pace it holds on average.
            let pace = driveby_gate.map(|half| half * 2).or(on_foot_pace);
            let view_age = crate::roster::shot_view_age(client);
            if !client.player.accept_shot(
                order,
                weapon,
                (start, end),
                min_interval,
                pace,
                view_age,
                (floor, cap),
                now,
            ) {
                return Err(Dropped::rejected(format!(
                    "order {order} is stale, a duplicate or over the fire rate"
                )));
            }
            client.player.combat.note_shot_props_rev(props_rev);
            // Accepted: commit it onto the store — one ammo down, and the shot doubles as the armed
            // observation (ADR 0024).
            client.player.consume_shot_ammo(weapon);
            (sender_id, player_token)
        };
        self.roster.note_shot_vehicles(from, start, end);
        // Surface the accepted shot to the gamemode: exactly one event per relayed shot.
        // A shot from before a weapon properties change may rightly hurt less than they now say.
        let owes_damage = self.roster.weapon_properties_current(props_rev);
        let hit = match self.roster.checked_shot_hit(from, hit, end) {
            ShotHit::None => None,
            ShotHit::Player { id, .. } => {
                if owes_damage {
                    self.roster.note_hit(id, sender_id, weapon, (start, end));
                }
                Some(ShotTarget::Player(PlayerId(id)))
            }
            ShotHit::Vehicle { id, .. } => {
                if owes_damage {
                    self.roster.note_vehicle_hit(id, sender_id, weapon, (start, end));
                }
                Some(ShotTarget::Vehicle(VehicleId(id)))
            }
            ShotHit::Object { id } => Some(ShotTarget::Object(ObjectId(id))),
        };
        self.roster.push_event(GameEvent::WeaponFire(PlayerWeaponFire {
            player: PlayerId(sender_id),
            weapon,
            start,
            end,
            order,
            hit,
        }));
        debug!("[SHOT] from {from} id={sender_id} order={order} weapon={weapon}");
        // Relay verbatim to the players it is shown to, stamping the sender's id + generation and, to a recipient it
        // can matter to, where it stood at the moment the sender saw. The receiver replays the ray and computes its
        // own hit; no hit/damage is carried on the wire.
        let others = self.roster.streamed_to(sender_id);
        let rewinds = self.roster.shot_rewinds(from, &others, &[(start, end)]);
        Ok(relay_shot(
            self.roster.split_by_relation(sender_id, others),
            &rewinds,
            |relation, rewind| Outbound::RemoteWeaponShot {
                id: sender_id,
                player_token,
                order,
                weapon,
                start,
                end,
                props_rev,
                relation,
                rewind,
            },
        ))
    }

    pub(super) fn vehicle_shot(
        &mut self,
        from: SocketAddr,
        order: u32,
        vehicle_id: u32,
        count: u8,
        rays: [Ray; MAX_VEHICLE_SHOT_RAYS],
        props_rev: u16,
    ) -> Handled {
        let now = self.roster.now();
        // A volley of the guns or cannon of the vehicle the sender drives. Validated like a
        // WeaponShot, but backed by the vehicle model instead of the inventory.
        let driven = self.roster.driven_vehicle(from, vehicle_id);
        // The RC Tiger's fire key blows it up instead while its detonation is on.
        let detonates = self
            .roster
            .vehicle(vehicle_id)
            .is_some_and(|v| v.model == vehicle_models::RC_TIGER && v.rc_detonates());
        // A gun fires its weapon's range: the gamemode's change of that weapon, at the revision the driver had
        // applied, scales the ray bound.
        let gun = driven
            .and_then(|(model, _)| vehicle_models::vehicle_weapon(model))
            .and_then(|spec| match spec.weapon {
                VehicleWeapon::Guns { weapon, .. } => Some(weapon),
                VehicleWeapon::Cannon => None,
            });
        let fired = now;
        let range_scale = match gun {
            Some(weapon) => self.roster.vehicle_gun_range_scale(from, weapon, props_rev, fired),
            None => Some(1.0),
        };
        // The least loss a hit of its bullets takes, by the same revision.
        let gun_floor = gun.map(|weapon| (weapon, self.roster.vehicle_gun_damage_floor(weapon, props_rev, fired)));
        let Some(shooter) = self.roster.validate(from).map(|c| c.player.id) else {
            return Err(Dropped::NoSession);
        };
        // An RC its driver walked away from without its frames fires no further.
        if self.roster.remote_vehicle_of(shooter) == Some(vehicle_id)
            && let Some((driver, out)) = self.roster.release_remote_out_of_range(vehicle_id)
        {
            info!("[RC] player {driver} lost RC {vehicle_id}: out of range");
            self.roster.push_event(GameEvent::RemoteExit(PlayerRemoteExit {
                player: PlayerId(driver),
                vehicle: VehicleId(vehicle_id),
                reason: RemoteExitReason::Range,
            }));
            return Ok(out.into_iter().collect());
        }
        let (sender_id, player_token, spec) = {
            let Some(client) = self.roster.validate(from) else {
                return Err(Dropped::NoSession);
            };
            let sender_id = client.player.id;
            if !client.player.is_spawned() || !client.player.is_alive() {
                return Err(Dropped::rejected("from a dead or pre-spawn player"));
            }
            if client.player.frozen {
                return Err(Dropped::ignored("from a frozen player"));
            }
            if client.player.cuffed() {
                return Err(Dropped::rejected("from a cuffed player"));
            }
            if client.player.control_disabled(CONTROL_VEHICLE_FIRE) {
                return Err(Dropped::ignored("from a player whose vehicle fire is disabled"));
            }
            let Some((model, vehicle_pos)) = driven else {
                return Err(Dropped::rejected(format!(
                    "not from the driver of intact vehicle {vehicle_id}"
                )));
            };
            let Some(spec) = vehicle_models::vehicle_weapon(model) else {
                return Err(Dropped::rejected(format!("model {model} has no weapon")));
            };
            if count != spec.rays() {
                return Err(Dropped::rejected(format!("{count} rays for model {model}")));
            }
            if detonates {
                return Err(Dropped::rejected("from an RC Tiger with its detonation on"));
            }
            let used = &rays[..usize::from(count)];
            let near = |p: [f32; 3]| {
                (0..3).map(|i| (p[i] - vehicle_pos[i]).powi(2)).sum::<f32>() <= SEATED_FIRE_REACH * SEATED_FIRE_REACH
            };
            if !used.iter().all(|&(start, _)| near(start)) {
                return Err(Dropped::rejected("origin too far from the vehicle"));
            }
            let Some(range_scale) = range_scale else {
                return Err(Dropped::rejected(format!(
                    "weapon properties revision {props_rev} is not in force"
                )));
            };
            let range = spec.range * range_scale;
            let in_range =
                |(start, end): Ray| (0..3).map(|i| (end[i] - start[i]).powi(2)).sum::<f32>() <= range * range;
            if !used.iter().all(|&ray| in_range(ray)) {
                return Err(Dropped::rejected(format!(
                    "ray too long for the weapon of model {model}"
                )));
            }
            if !client
                .player
                .accept_vehicle_volley(order, gun_floor, used, spec.min_interval, now)
            {
                return Err(Dropped::rejected(format!(
                    "order {order} is stale, a duplicate or over the fire rate"
                )));
            }
            // A cannon reads no weapon properties: its revision is neither checked nor recorded.
            match spec.weapon {
                VehicleWeapon::Cannon => client.player.record_cannon_cause(rays[0], now),
                VehicleWeapon::Guns { .. } => client.player.combat.note_shot_props_rev(props_rev),
            }
            (sender_id, client.conn.token(), spec)
        };
        if matches!(spec.weapon, VehicleWeapon::Guns { .. }) {
            for &(start, end) in &rays[..usize::from(count)] {
                self.roster.note_shot_vehicles(from, start, end);
            }
        }
        debug!("[VEHSHOT] from {from} id={sender_id} order={order} vehicle={vehicle_id} rays={count}");
        let others = self.roster.streamed_to(sender_id);
        // The cannon's ray only says where its shell bursts: the blast reaches whoever is there now.
        let rewinds = match spec.weapon {
            VehicleWeapon::Guns { .. } => self.roster.shot_rewinds(from, &others, &rays[..usize::from(count)]),
            VehicleWeapon::Cannon => HashMap::new(),
        };
        Ok(relay_shot(
            self.roster.split_by_relation(sender_id, others),
            &rewinds,
            |relation, rewind| Outbound::RemoteVehicleShot {
                id: sender_id,
                player_token,
                order,
                vehicle_id,
                count,
                rays,
                props_rev,
                relation,
                rewind,
            },
        ))
    }

    pub(super) fn projectile_create(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        weapon: u32,
        origin: [f32; 3],
        velocity: [f32; 3],
        forward: [f32; 3],
        from_vehicle: bool,
        target: Option<(u32, u8)>,
        seen_event: u32,
    ) -> Handled {
        let now = self.roster.now();
        // A projectile (grenade 16 / teargas 17 / molotov 18 / rocket 19 / heat-seeking rocket 20 / satchel 39,
        // or an aircraft's rocket or flare) on the C->S reliable lane (same stream as ClientChat/Command/Death).
        // accept_projectile finds the session (refreshing liveness) and runs Go-Back-N.
        let Some(delivery) = self.roster.accept_projectile(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        // ALWAYS ack the sender's stream (re-acks a duplicate so a lost ack self-heals).
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver {
            return Ok(sends); // duplicate/gap: acked, nothing to relay
        }
        let sender_id = delivery.player_id;
        // The launcher (an aircraft the sender drives, else the sender) and the lock, looked up before the
        // sender is borrowed.
        let launcher = if from_vehicle {
            self.roster.ordnance_vehicle(sender_id, weapon)
        } else {
            None
        };
        let launcher_speed = launcher
            .and_then(|(vehicle, _)| self.roster.vehicle(vehicle.0))
            .map_or(0.0, |v| v.path_speed(now) / STEPS_PER_SECOND);
        let lock = target.and_then(|t| self.roster.lock_target(from, t));
        let seated = self.roster.seat_at(from).is_some();
        let driving_rc = self.roster.drives_rc(from);
        let disallowed = self.roster.disallowed_weapons();
        // Gameplay validation on the delivered throw (mirrors WeaponShot): lifecycle, weapon class,
        // inventory/ammo or the aircraft, origin proximity, finite/bounded velocity, the lock, coarse cadence. A
        // failed gate drops the throw (already acked) without relaying or consuming ammo.
        let accepted = 'gate: {
            let Some(client) = self.roster.validate(from) else {
                break 'gate false;
            };
            if !client.player.is_spawned() || !client.player.is_alive() {
                warn!(%from, id = sender_id, "ProjectileCreate from a dead or pre-spawn player - dropped");
                break 'gate false;
            }
            if client.player.frozen {
                debug!(%from, id = sender_id, "ProjectileCreate from a frozen player - dropped");
                break 'gate false;
            }
            if client.player.cuffed() {
                debug!(%from, id = sender_id, "ProjectileCreate from a cuffed player - dropped");
                break 'gate false;
            }
            // An aircraft's ordnance is the vehicle's fire; anything else is thrown or launched by the player's own hands.
            let control = if from_vehicle {
                CONTROL_VEHICLE_FIRE
            } else {
                CONTROL_FIRE
            };
            if client.player.control_disabled(control) {
                debug!(%from, id = sender_id, from_vehicle, "ProjectileCreate from a player whose fire is disabled - dropped");
                break 'gate false;
            }
            if seen_event > client.reliable.sent() {
                warn!(%from, id = sender_id, seen_event, "ProjectileCreate past the events sent to it - dropped");
                break 'gate false;
            }
            // Thrown before the client heard of its scope change: it belongs to the scope the player left.
            if client.player.combat.throw_predates_scope(seen_event) {
                warn!(%from, id = sender_id, seen_event, "ProjectileCreate from the scope the player left - dropped");
                break 'gate false;
            }
            // On foot the thrower must hold the weapon that fires this projectile with ammo in the store.
            // Thrown weapons ARE the projectile (16/17/18, satchel 39); a rocket (19 / 20) is spent from the
            // held launcher (35/36), so gate/consume run on the backing weapon. Aircraft ordnance is unlimited.
            let backing = client.player.projectile_backing_weapon(weapon);
            if !from_vehicle && !weapons::allowed_by(disallowed, backing) {
                warn!(%from, id = sender_id, weapon, "ProjectileCreate with a weapon the gamemode disallowed - dropped");
                break 'gate false;
            }
            // Burning or not, as for a sniper rifle shot.
            if !from_vehicle && weapons::fires_only_aimed(backing) && client.player.control_disabled(CONTROL_AIM) {
                debug!(%from, id = sender_id, weapon, "ProjectileCreate from a player whose aim is disabled - dropped");
                break 'gate false;
            }
            let (pos, max_dist) = if from_vehicle {
                let Some((_, vehicle_pos)) = launcher else {
                    warn!(%from, id = sender_id, weapon, "ProjectileCreate from a vehicle that does not launch it - dropped");
                    break 'gate false;
                };
                (vehicle_pos, MAX_ORDNANCE_ORIGIN_DIST)
            } else {
                // Nothing is thrown or launched from a seat but the aircraft's own ordnance, and an RC's driver
                // has no hands free.
                if seated || driving_rc {
                    warn!(%from, id = sender_id, weapon, "ProjectileCreate from a seat - dropped");
                    break 'gate false;
                }
                if !is_projectile_weapon(weapon) {
                    warn!(%from, id = sender_id, weapon, "ProjectileCreate with non-projectile weapon - dropped");
                    break 'gate false;
                }
                match client.player.shot_inventory_gate(backing) {
                    ShotInventoryGate::NotHeld => {
                        warn!(%from, id = sender_id, weapon, backing, "ProjectileCreate with weapon not in inventory - dropped");
                        break 'gate false;
                    }
                    ShotInventoryGate::NoAmmo => {
                        warn!(%from, id = sender_id, weapon, backing, "ProjectileCreate with no ammo left - dropped");
                        break 'gate false;
                    }
                    ShotInventoryGate::Ok => {}
                }
                (client.player.last_pos(), client.player.fire_reach())
            };
            // Origin sanity: the throw spawns at/just in front of the launcher (coarse, jitter-tolerant).
            let d2: f32 = (0..3).map(|i| (origin[i] - pos[i]).powi(2)).sum();
            if d2 > max_dist * max_dist {
                warn!(%from, id = sender_id, "ProjectileCreate origin too far from the launcher - dropped");
                break 'gate false;
            }
            // A heat-seeking rocket always flies at a vehicle it may lock onto; nothing else has a target.
            let lock_ok = if weapon == WEAPON_ROCKET_HS {
                lock.is_some()
            } else {
                target.is_none()
            };
            if !lock_ok {
                warn!(%from, id = sender_id, weapon, ?target, "ProjectileCreate with an invalid lock - dropped");
                break 'gate false;
            }
            // Velocity: what the game launches it at, on top of the speed of what fires it.
            let carrier_speed = if from_vehicle {
                launcher_speed
            } else {
                client.player.fire_speed() / crate::roster::STEPS_PER_SECOND
            };
            let most = (carrier_speed + PROJECTILE_LAUNCH_SPEED).min(MAX_PROJECTILE_SPEED);
            let speed2: f32 = velocity.iter().map(|v| v * v).sum();
            if speed2 > most * most {
                warn!(%from, id = sender_id, "ProjectileCreate velocity out of range - dropped");
                break 'gate false;
            }
            // Coarse cadence (spam guard; ammo is the hard limiter on foot; dedup is the reliable stream's
            // job). An aircraft fires its rockets in pairs.
            let cadence_ok = if from_vehicle {
                client.player.accept_ordnance(now)
            } else {
                client.player.accept_throw(MIN_THROW_INTERVAL, now)
            };
            if !cadence_ok {
                warn!(%from, id = sender_id, "ProjectileCreate rejected: throw cadence - dropped");
                break 'gate false;
            }
            // Accepted: one round down on the backing weapon (the throw doubles as the armed
            // observation, ADR 0024). For a rocket this decrements the launcher, not projectile 19.
            if !from_vehicle {
                client.player.consume_shot_ammo(backing);
            }
            // A satchel (39) persists in the world until detonated, so arm the detonate latch.
            // `SatchelDetonate` consumes it, so a (never-dropped) detonation broadcast only ever follows a
            // real thrown satchel. Other projectile families explode on their own — nothing to arm.
            if weapon == 39 {
                client.player.combat.arm_satchel(origin);
            }
            // Teargas and flares deal no damage; a satchel's cause is its detonation.
            match weapon {
                16 | 18 => client.player.record_area_cause(weapon, origin, now),
                WEAPON_ROCKET | WEAPON_ROCKET_HS => {
                    let launch_speed = if from_vehicle {
                        velocity.iter().map(|v| v * v).sum::<f32>().sqrt()
                    } else {
                        0.0
                    };
                    client
                        .player
                        .record_launch_cause(weapon, origin, launch_speed, lock, now);
                }
                _ => {}
            }
            true
        };
        if !accepted {
            // The thrower's game already holds a refused satchel, which nobody else has and no detonation reaches.
            if weapon == 39 && !from_vehicle {
                sends.extend(self.roster.destroy_own_satchels(sender_id, event_id, event_id));
            }
            return Ok(sends);
        }
        // Surface the accepted throw to the gamemode; `order` = reliable event id.
        self.roster
            .push_event(GameEvent::ProjectileCreate(PlayerProjectileCreate {
                player: PlayerId(sender_id),
                weapon,
                origin,
                order: event_id,
            }));
        let speed = velocity.iter().map(|v| v * v).sum::<f32>().sqrt();
        info!(
            "[PROJECTILE] from {from} id={sender_id} event={event_id} weapon={weapon} speed={speed:.3} from_vehicle={from_vehicle} target={target:?}"
        );
        // Relay to the players it is shown to; each spawns its own native projectile (creator = the sender's puppet or
        // its vehicle).
        let projectile = ProjectileRelay {
            weapon,
            origin,
            velocity,
            forward: projectile_forward(weapon, forward),
            launcher: launcher.map(|(vehicle, _)| vehicle),
            target: lock,
        };
        sends.extend(self.roster.broadcast_projectile(&delivery, from, projectile));
        Ok(sends)
    }

    pub(super) fn satchel_detonate(&mut self, from: SocketAddr, event_id: u32) -> Handled {
        let now = self.roster.now();
        // The sender pressed the detonator (weapon 40) and only asks: its satchels blow up, its own copy's too,
        // once the server let it (`resolve_satchel_detonation`). Same C->S reliable lane as ProjectileCreate;
        // accept_projectile finds the session and runs Go-Back-N (the mechanism is lane-generic).
        let Some(delivery) = self.roster.accept_projectile(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver {
            return Ok(sends); // duplicate/gap: acked, nothing to ask
        }
        let sender_id = delivery.player_id;
        let driving_rc = self.roster.drives_rc(from);
        let Some(client) = self.roster.validate(from) else {
            return Ok(sends);
        };
        if driving_rc {
            debug!(%from, id = sender_id, "SatchelDetonate from an RC's driver - dropped");
            return Ok(sends);
        }
        if !client.player.is_spawned() || !client.player.is_alive() {
            warn!(%from, id = sender_id, "SatchelDetonate from a dead or pre-spawn player - dropped");
            return Ok(sends);
        }
        if client.player.frozen {
            debug!(%from, id = sender_id, "SatchelDetonate from a frozen player - dropped");
            return Ok(sends);
        }
        if client.player.cuffed() {
            debug!(%from, id = sender_id, "SatchelDetonate from a cuffed player - dropped");
            return Ok(sends);
        }
        if client.player.control_disabled(CONTROL_FIRE) {
            debug!(%from, id = sender_id, "SatchelDetonate from a player whose fire is disabled - dropped");
            return Ok(sends);
        }
        // A request must follow a real thrown satchel (the latch an accepted throw armed), so a client without
        // one raises no event; a refused one keeps its satchels, hence the cadence.
        if !client.player.combat.has_satchel() {
            warn!(%from, id = sender_id, "SatchelDetonate with no live satchel - dropped");
            return Ok(sends);
        }
        if !client.player.combat.accept_detonate_request(now) {
            warn!(%from, id = sender_id, "SatchelDetonate rejected: request cadence - dropped");
            return Ok(sends);
        }
        debug!("[SATCHEL] detonate request from {from} id={sender_id} event={event_id}");
        self.roster
            .push_event(GameEvent::SatchelDetonation(SatchelDetonateRequest {
                player: PlayerId(sender_id),
            }));
        Ok(sends)
    }

    pub(super) fn stealth_kill_request(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        target_id: u32,
        target_token: u32,
    ) -> Handled {
        // The attacker only ASKED. Same C->S reliable lane as SatchelDetonate; the lane's
        // Go-Back-N gives replay/duplicate protection, and every gameplay rule is re-checked server-side
        // below. The attacker plays no presentation until the broadcast comes back.
        let Some(delivery) = self.roster.accept_projectile(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver {
            return Ok(sends); // duplicate/gap: acked, nothing to do
        }
        let attacker_id = delivery.player_id;
        let kill = match self.roster.accept_stealth_kill(attacker_id, target_id, target_token) {
            Ok(kill) => kill,
            Err(reason) => {
                warn!(
                    %from,
                    id = attacker_id,
                    target = target_id,
                    ?reason,
                    "StealthKillRequest rejected"
                );
                return Ok(sends);
            }
        };
        info!("[STEALTH] kill accepted from {from} id={attacker_id} victim={target_id} event={event_id}");
        self.roster.push_event(GameEvent::StealthKill(StealthKillRequest {
            attacker: PlayerId(kill.attacker_id),
            victim: PlayerId(kill.victim_id),
            victim_token: kill.victim_token,
        }));
        Ok(sends)
    }

    pub(super) fn lethal_damage_report(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        report: DamageReportBody,
    ) -> Handled {
        // The same lane as DeathReport (Go-Back-N is lane-generic), so this credit lands before the death commit.
        let Some(delivery) = self.roster.accept_projectile(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver {
            return Ok(sends);
        }
        if report.hp_after > 0.0 {
            warn!(%from, "LethalDamageReport that leaves the victim alive - dropped");
            return Ok(sends);
        }
        sends.extend(self.handle(Inbound::DamageReport(report), from));
        Ok(sends)
    }

    pub(super) fn damage_report(&mut self, from: SocketAddr, body: DamageReportBody) -> Handled {
        let now = self.roster.now();
        let DamageReportBody {
            damage_seq,
            attacker_id,
            attacker_token,
            shot_order,
            weapon,
            body_part,
            requested_damage: _,
            applied_hp_delta,
            applied_armor_delta,
            hp_after,
            armor_after,
            vital_rev,
            attacker_kind,
        } = body;
        let by_actor = attacker_kind == DAMAGE_ATTACKER_ACTOR;
        let by_world_weapon = attacker_kind == DAMAGE_ATTACKER_WORLD_WEAPON;
        // A shooter the server placed, not a player: an actor or a world weapon.
        let by_server = by_actor || by_world_weapon;
        // Victim-confirmed damage. Only the damaged player may report its OWN damage, so the
        // reporter `from` must be a known, token-valid client; that is the victim.
        let victim_id = {
            let Some(client) = self.roster.validate(from) else {
                return Err(Dropped::NoSession);
            };
            client.player.id
        };
        if !self.roster.vital_echo_valid(from, vital_rev) {
            return Err(Dropped::rejected(format!(
                "vital revision {vital_rev} of victim {victim_id} was never sent"
            )));
        }
        let prev_hp = hp_after - applied_hp_delta;
        let prev_armor = armor_after - applied_armor_delta;
        let loss = -(applied_hp_delta + applied_armor_delta);
        let environment = !by_server && attacker_id == NO_PLAYER;
        let report = ReportVitals {
            seq: damage_seq,
            before: (prev_hp, prev_armor),
            after: (hp_after, armor_after),
            rev: vital_rev,
            // The client sums fire, spray and environmental ticks; everything else it sends with the hit.
            at_once: !environment && !is_continuous_damage_weapon(weapon),
        };
        let melee =
            !by_server && !environment && (is_melee_weapon(weapon) || (is_hitscan_weapon(weapon) && shot_order == 0));
        let area = is_area_damage_weapon(weapon);
        let vehicle = is_vehicle_damage_weapon(weapon);
        let credited = 'credit: {
            // A report with no actual loss (0 or a heal) is not damage: drop it BEFORE attribution, or it would
            // stamp `last_damage` and make a no-op hit a future killer. Armor-absorbed hits still have a positive loss.
            if loss <= 0.0 {
                debug!(%from, victim = victim_id, "DamageReport with non-positive applied loss - dropped");
                break 'credit None;
            }
            // No hit takes more than a full health and armor.
            if loss > 2.0 * MAX_VITAL_SET {
                warn!(%from, victim = victim_id, loss, "DamageReport with a loss above full vitals - dropped");
                break 'credit None;
            }
            // The body part reaches the gamemode's events.
            if body_part > MAX_BODY_PART {
                warn!(%from, victim = victim_id, body_part, "DamageReport with an unknown body part - dropped");
                break 'credit None;
            }
            // Not a hack on its own either: a hit the client applied before it learned of its protection (ADR 0133).
            let class = if environment || by_server {
                DamageClass::Environment
            } else {
                DamageClass::Players
            };
            if self.roster.damage_proof_refuses(&from, class) {
                debug!(%from, victim = victim_id, attacker_id, weapon, "DamageReport dropped: the victim is protected");
                break 'credit None;
            }
            // Validate + attribute by class: hitscan correlates with the attacker's WeaponShot, melee (shot_order 0,
            // including gun-butt bashes) by proximity/inventory/cadence, explosion / fire by the attacker's accepted
            // cause; no attacker (`NO_PLAYER`) is environmental damage of a known cause. Rejects are logged loudly
            // with class-aware reasons (false rejects feel like bad hit registration).
            let claim = DamageClaim {
                seq: damage_seq,
                attacker_id,
                attacker_token,
                weapon,
                shot_order,
                body_part,
                lethal: hp_after <= 0.0,
            };
            let outcome = if by_actor {
                self.roster.report_damage_by_actor(from, claim)
            } else if by_world_weapon {
                self.roster.report_damage_by_world_weapon(from, claim)
            } else {
                self.roster.report_damage(from, claim)
            };
            match outcome {
                DamageOutcome::NoMatchingShot => {
                    let reason = if by_actor {
                        "the actor does not fire this weapon toward the victim, or is not shown to it"
                    } else if by_world_weapon {
                        "the world weapon is not of this weapon, does not fire toward the victim, or is not shown to it"
                    } else if environment {
                        "not an environmental cause (or a nonzero attacker token / shot order) or the victim is not alive"
                    } else if melee {
                        "melee cause invalid (out of reach / weapon not held / cadence / lifecycle)"
                    } else if area {
                        "no recent accepted throw, launch, detonation or held flamethrower / spray use near the victim"
                    } else if vehicle {
                        "the attacker does not drive a vehicle near the victim"
                    } else {
                        "no matching recent WeaponShot"
                    };
                    warn!(%from, victim = victim_id, attacker_id, weapon, shot_order, "DamageReport rejected: {reason}");
                    None
                }
                // Not a hack on its own: a client learns a team change a moment late.
                DamageOutcome::FriendlyFire => {
                    debug!(%from, victim = victim_id, attacker_id, weapon, "DamageReport dropped: friendly fire");
                    None
                }
                // Not a hack on its own: a client learns a ghost mode a moment late.
                DamageOutcome::Ghost => {
                    debug!(%from, victim = victim_id, attacker_id, weapon, "DamageReport dropped: they pass through each other");
                    None
                }
                DamageOutcome::Duplicate => {
                    debug!(%from, victim = victim_id, damage_seq, shot_order,
                           "DamageReport dropped: duplicate credit or stale seq");
                    None
                }
                DamageOutcome::Accepted { weapon, floor } => Some((weapon, floor)),
            }
        };
        // A credited report lowers the count at its place in the victim's order, no less than its hit's floor; any
        // report releases the frames that waited for it.
        // The victim's client scaled the hit by its class's multiplier, so the floor scales with it.
        let floor = credited.map_or(0.0, |(_, floor)| floor * self.roster.damage_floor_scale(from, weapon));
        self.roster.count_report(from, report, credited.is_some(), floor, now);
        let Some((credited, _)) = credited else {
            return Ok(vec![]);
        };
        // A blast or a ramming vehicle throws the body it hurt.
        if area || vehicle || weapon == WEAPON_EXPLOSION {
            self.roster.note_blow(from, now);
        }
        let kind = if by_actor {
            "actor"
        } else if by_world_weapon {
            "world weapon"
        } else if environment {
            "environment"
        } else if melee {
            "melee"
        } else if area {
            "area"
        } else if vehicle {
            "vehicle"
        } else {
            "shot"
        };
        debug!(
            "[HITREG] {kind}(att={attacker_id} tok={attacker_token:#x} order={shot_order} w={credited}) -> \
               damage(victim={victim_id} hp {prev_hp:.1}->{hp_after:.1} armor {prev_armor:.1}->{armor_after:.1}) \
               seq={damage_seq}"
        );
        // ADR 0029: surface the accepted damage to the resource host. The attacker is a validated current-generation
        // player (correlation required it) or none for environmental damage; `loss` is the total hp+armor loss (> 0,
        // gated above).
        self.roster.push_event(GameEvent::Damage(PlayerDamage {
            victim: PlayerId(victim_id),
            attacker: (!environment && !by_server).then_some(PlayerId(attacker_id)),
            actor: by_actor.then_some(ActorId(attacker_id)),
            world_weapon: by_world_weapon.then_some(WorldWeaponId(attacker_id)),
            weapon: credited,
            body_part,
            amount: loss,
        }));
        Ok(vec![])
    }

    /// A player's own hit on a vulnerable static actor: the roster checks it and takes the loss off the actor's health
    /// (ADR 0124); a hit that empties it kills the actor for everyone it is shown to.
    pub(super) fn actor_damage(&mut self, from: SocketAddr, claim: ActorDamageClaim) -> Handled {
        if !self.roster.allow(from, Flood::ActorHit) {
            return Err(Dropped::ignored("over the rate of actor hits"));
        }
        match self.roster.report_actor_damage(from, claim) {
            ActorDamageOutcome::Rejected(reason) => Err(Dropped::rejected(format!(
                "hit on actor {} (weapon {}, order {}): {reason}",
                claim.actor, claim.weapon, claim.shot_order
            ))),
            ActorDamageOutcome::Accepted {
                attacker,
                weapon,
                result,
            } => {
                debug!(
                    "[HITREG] actor {} hit by {attacker} w={weapon} loss={:.1} died={}",
                    claim.actor, result.loss, result.died
                );
                let actor = ActorId(claim.actor);
                self.roster.push_event(GameEvent::ActorDamage(ActorDamage {
                    actor,
                    attacker: PlayerId(attacker),
                    weapon,
                    body_part: claim.body_part,
                    amount: result.loss,
                }));
                if !result.died {
                    return Ok(vec![]);
                }
                self.roster.push_event(GameEvent::ActorDeath(ActorDeath {
                    actor,
                    killer: Some(PlayerId(attacker)),
                    weapon,
                    body_part: claim.body_part,
                }));
                Ok(self.roster.reconcile_streaming())
            }
        }
    }
}
