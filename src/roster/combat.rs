//! The combat state of one player: the shots, throws, aircraft launches and satchels the server accepted from it,
//! with the order, cadence and pace guards they pass and the causes they leave for the damage correlation.

use super::*;

// Window within which a victim's DamageReport must correlate with the attacker's WeaponShot. The fire-rate guard is
// per weapon (`weapons::hitscan_spec`, lenient: a false reject feels like broken hit registration).
pub(super) const SHOT_CORRELATION_WINDOW: Duration = Duration::from_millis(500);
// Accepted shot rays kept for that correlation: a minigun or a vehicle's guns fire many within the window, and a
// victim's report names any of them.
const RECENT_SHOTS_CAP: usize = 32;
// Shots credited to one victim within the correlation window: more than this many hits in it is a flood, not fire.
pub(super) const CREDITED_SHOTS_CAP: usize = 64;

// Area-damage cause bounds, coarse and lag-tolerant:
// - grenade: 2 s fuse; rocket: 3 s fuse; reach = flight plus the blast; a rocket fired from a moving vehicle also flies
//   its launch speed for the fuse;
// - heat-seeking rocket: 10 s fuse; it also explodes near the vehicle it locked onto, wherever that flew;
// - satchel: the cause is the detonation, the blast follows at once; no reach, a charge may ride a vehicle anywhere;
// - fire: from a molotov, a flamethrower or a rocket's blast; it spreads for up to a minute, then the ~5 s a lit victim
//   burns; reach includes the spread and how far a burning victim runs.
const GRENADE_WINDOW: Duration = Duration::from_secs(3);
const GRENADE_REACH: f32 = 60.0;
const ROCKET_WINDOW: Duration = Duration::from_secs(4);
const ROCKET_REACH: f32 = 120.0;
const ROCKET_HS_WINDOW: Duration = Duration::from_secs(11);
// A projectile launched faster than a throw (a rocket from a moving vehicle, one of the gamemode's) also flies its launch
// speed for this long: a rocket's fuse, longer than a grenade's.
const LAUNCH_FLIGHT_SECS: f32 = 3.0;
// A freefall bomb has no fuse: it blows up where it lands, falling from up to the world's ceiling; the cause is the column
// below its launch, as wide as a grenade's reach plus its launch speed's flight.
const BOMB_WINDOW: Duration = Duration::from_secs(30);

const DETONATION_WINDOW: Duration = Duration::from_secs(1);
// A detonator press asks the server at most this often: a refused request keeps its satchels, so a
// client could otherwise flood the refusable event.
const DETONATE_REQUEST_INTERVAL: Duration = Duration::from_secs(1);
const FIRE_WINDOW: Duration = Duration::from_secs(65);
const FIRE_REACH: f32 = 80.0;
// One blast hits a victim up to twice (observed) within a second; after either the cause is spent for that victim.
const BLAST_HIT_WINDOW: Duration = Duration::from_secs(1);
const BLAST_HITS_PER_VICTIM: u8 = 2;
// Spray hits only while it is sprayed; reach = spray range plus lag.
const SPRAY_WINDOW: Duration = Duration::from_secs(2);
const SPRAY_REACH: f32 = 15.0;

// A held flamethrower, spraycan or extinguisher adds a cause sample each time it moves this far, so fire left behind
// stays in reach; well inside each reach.
const FLAME_SAMPLE_SPACING: f32 = 20.0;
const SPRAY_SAMPLE_SPACING: f32 = 5.0;
const AREA_CAUSES_CAP: usize = 32;
// Aircraft ordnance: a rocket pair every 500 ms and a flare every 2 s at most; twice that, lag-tolerant.
const ORDNANCE_WINDOW: Duration = Duration::from_secs(1);
const ORDNANCE_PER_WINDOW: usize = 10;
const GRENADE_WEAPON: u32 = 16;
const MOLOTOV_WEAPON: u32 = 18;
const ROCKET_WEAPON: u32 = 19;
pub(super) const SATCHEL_WEAPON: u32 = 39;

/// Whether a projectile of `weapon` hurts, so its launch is a cause: teargas and the flare do not.
pub(super) const fn launch_hurts(weapon: u32) -> bool {
    matches!(
        weapon,
        GRENADE_WEAPON | MOLOTOV_WEAPON | ROCKET_WEAPON | WEAPON_ROCKET_HS | WEAPON_FREEFALL_BOMB
    )
}
// Vehicle kill: the controlling copy names its last damager, credited when an accepted action of that player explains
// the explosion. A car below 250 health burns ~5 s before it blows and a fire on it burns longer; a cause that leaves
// fire (molotov, flamethrower, rocket, vehicle explosion) also sets alight a car that reaches its fire within the fire
// window. A shot counts for a vehicle whose centre its ray passes this close to. The vehicle's own blast and fire become
// the killer's cause; the blast reaches the copies that blow up on the relayed death, like a satchel detonation.
const VEHICLE_KILL_WINDOW: Duration = Duration::from_secs(20);
const VEHICLE_FIRE_KILL_WINDOW: Duration = Duration::from_secs(FIRE_WINDOW.as_secs() + VEHICLE_KILL_WINDOW.as_secs());
pub(super) const VEHICLE_HIT_RADIUS: f32 = 8.0;
const VEHICLE_HITS_CAP: usize = 16;
const VEHICLE_BLAST_REACH: f32 = 30.0;

// Fire held to the game's pace on average: a shot at the game's interval is never refused (a frame boundary can only
// lengthen it), the burst covers jitter. A cheat's rate of fire gets to the game's and no further.
const FIRE_PACE_MARGIN: f32 = 0.9;
const FIRE_PACE_BURST: f32 = 3.0;
const MIN_FIRE_PACE: f32 = 0.001;
// Debt a shot of another weapon may start on, s: a real switch cuts a slow weapon's loop short, and a rotation of weapons
// still pays for every shot.
const FIRE_SWITCH_ROOM: f32 = 1.0;
const VOLLEY_PACE_KEY: u32 = u32::MAX;

// A blast reaches this far from where a satchel was thrown, with what it rolls.
const SATCHEL_REACH: f32 = 60.0;
// The game's whole projectile pool: a live charge always has its origin here.
const MAX_TRACKED_SATCHELS: usize = 32;

// One accepted shot ray (a WeaponShot, or one ray of a vehicle's guns) — kept per player for the DamageReport
// correlation. The lag-comp ray-vs-capsule test (Phase C) will extend this.
#[derive(Clone, Copy)]
pub(super) struct ShotRecord {
    pub(super) order: u32,
    pub(super) weapon: u32,
    pub(super) start: [f32; 3],
    pub(super) end: [f32; 3],
    pub(super) time: Instant,
    // How long before `time` the world it was aimed at stood; a recipient was told the same.
    pub(super) view_age: Duration,
    pub(super) scope: WorldScope, // where it was fired: a report is credited only in that scope
    // The least a hit of it takes off a player (`weapons::bullet_damage_floor`), by the properties it was fired with.
    pub(super) floor: f32,
    // The most a hit of it takes off an actor (`weapons::bullet_loss_cap`), at the stronger tier it may have fired at.
    pub(super) cap: f32,
}

pub(super) struct AreaCause {
    weapon: u32,
    origin: [f32; 3],
    // Extra flight of a projectile launched faster than a throw.
    reach_bonus: f32,
    // A freefall bomb's: the cause reaches the column below `origin`, whatever the height.
    column: bool,
    // The end of a cannon shot's aim ray: its shell explodes on the segment from `origin`.
    aim_end: Option<[f32; 3]>,
    // The vehicle (id, life) a heat-seeking rocket locked onto.
    target: Option<(u32, u8)>,
    scope: WorldScope,
    at: Instant,
    // (victim id, victim token, first hit, credited hits) for an explosion cause.
    struck: Vec<(u32, u32, Instant, u8)>,
}

impl AreaCause {
    // Whether `pos` lies within `reach` of the launch (plus its bonus), of the aim ray, of the column below a bomb's launch
    // or of the locked vehicle, last seen at `target_pos`.
    fn reaches(&self, pos: [f32; 3], reach: f32, target_pos: Option<[f32; 3]>) -> bool {
        let within = |from: [f32; 3], r: f32| (0..3).map(|i| (from[i] - pos[i]).powi(2)).sum::<f32>() <= r * r;
        if let Some(end) = self.aim_end {
            return dist2_to_segment(pos, self.origin, end) <= reach * reach;
        }
        if self.column {
            let r = reach + self.reach_bonus;
            let flat = (0..2).map(|i| (self.origin[i] - pos[i]).powi(2)).sum::<f32>();
            return flat <= r * r && pos[2] <= self.origin[2] + reach;
        }
        within(self.origin, reach + self.reach_bonus) || target_pos.is_some_and(|t| within(t, reach))
    }
}

#[derive(Default)]
pub(crate) struct CombatState {
    // How far its fire is ahead of the pace of what it fired (`VOLLEY_PACE_KEY`: its vehicle's guns).
    fire_pace: Option<FirePace>,
    // Where it threw the satchels still out.
    satchel_origins: Vec<[f32; 3]>,
    // Accepted shot rays within the correlation window, oldest first, at most RECENT_SHOTS_CAP.
    recent_shots: VecDeque<ShotRecord>,
    last_shot_order: Option<u32>, // order of the last accepted shot or vehicle ray: the monotonic guard
    // The same, kept across lives like the client's marks: a `PlayerStreamOut` names the last shot before the next show.
    relayed_shot_order: u32,
    // Weapon properties revision of the last accepted shot or gun volley. A client applies revisions in order and fires
    // in order, so a later shot never echoes an older one (`Roster::props_rev_admitted`); kept for the connection.
    shot_props_rev: Option<u16>,
    last_hand_shot: Option<Instant>,      // the WeaponShot cadence guard
    last_vehicle_volley: Option<Instant>, // the VehicleShot cadence guard
    last_throw: Option<Instant>,          // most recent accepted ProjectileCreate time — coarse throw cadence
    // Accepted aircraft launches within the last ORDNANCE_WINDOW.
    ordnance_launches: VecDeque<Instant>,
    // True once an accepted ProjectileCreate(39) armed ≥1 live satchel; a detonation consumes it (blows
    // ALL). Gates SatchelDetonate so a live client with no thrown satchel cannot drive the never-dropped critical
    // relay — ties the broadcast to real satchel activity, not just a cadence timer.
    has_active_satchel: bool,
    last_detonate_request: Option<Instant>, // the SatchelDetonate request cadence guard
    // S->C event of the `ScopeChanged` sent at the last scope change: a throw whose sender had not received it is from
    // the scope the player left.
    throw_fence: u32,
    // Kept across this player's death: its grenade still kills after it dies.
    area_causes: VecDeque<AreaCause>,
    // (vehicle_id, epoch, at) of each vehicle an accepted shot passed by; kept across death like the causes.
    vehicle_hits: VecDeque<(u32, u8, Instant)>,
}

impl CombatState {
    pub(super) fn recent_shots(&self) -> &VecDeque<ShotRecord> {
        &self.recent_shots
    }

    /// The order of the last shot or vehicle ray relayed from this connection, kept across lives.
    pub(super) fn relayed_shot_order(&self) -> u32 {
        self.relayed_shot_order
    }

    pub(super) fn shot_props_rev(&self) -> Option<u16> {
        self.shot_props_rev
    }

    /// Takes where the satchels still out were thrown: they blow up there.
    pub(super) fn take_satchel_origins(&mut self) -> Vec<[f32; 3]> {
        std::mem::take(&mut self.satchel_origins)
    }

    /// Forgets the satchels still out: they stayed in the scope the player left.
    pub(super) fn drop_satchels(&mut self) {
        self.has_active_satchel = false;
        self.satchel_origins.clear();
    }

    /// Fences off the throws sent before the S->C event `fence` reached the client.
    pub(super) fn fence_throws(&mut self, fence: u32) {
        self.throw_fence = fence;
    }

    #[cfg(test)]
    pub(super) fn satchel_count(&self) -> usize {
        self.satchel_origins.len()
    }

    /// Forgets what the last life fired, threw and launched; the shot order relayed, the properties revision, the
    /// scope fence, the area causes and the vehicles shot at stay: a grenade still kills after its thrower died.
    pub(super) fn start_life(&mut self) {
        self.recent_shots.clear();
        self.fire_pace = None;
        self.satchel_origins.clear();
        self.last_shot_order = None;
        self.last_hand_shot = None;
        self.last_vehicle_volley = None;
        self.last_throw = None;
        self.ordnance_launches.clear();
        self.has_active_satchel = false;
    }

    /// Rate/order guard: accept only a strictly newer order not impossibly fast for the weapon (`min_interval`, a lenient
    /// spam guard), then store it, with the least loss its hit takes (`floor`), for the next guard and DamageReport
    /// correlation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn accept_shot(
        &mut self,
        strict: bool,
        scope: WorldScope,
        order: u32,
        weapon: u32,
        ray: Ray,
        min_interval: Duration,
        pace: Option<Duration>,
        view_age: Duration,
        (floor, cap): (f32, f32),
        Moment { real, game, .. }: Moment,
    ) -> bool {
        if self.last_shot_order.is_some_and(|o| order <= o)
            || self
                .last_hand_shot
                .is_some_and(|t| game.saturating_duration_since(t) < min_interval)
        {
            return false;
        }
        if strict
            && let Some(pace) = pace
            && !self.spend_fire_pace(weapon, pace, game)
        {
            return false;
        }
        self.last_shot_order = Some(order);
        self.relayed_shot_order = order;
        self.last_hand_shot = Some(game);
        self.record_shot(ShotRecord {
            order,
            weapon,
            start: ray.0,
            end: ray.1,
            time: real,
            view_age,
            scope,
            floor,
            cap,
        });
        true
    }

    // One shot of `weapon` against one clock for all its fire: rotating weapons does not add their paces up.
    pub(super) fn spend_fire_pace(&mut self, weapon: u32, pace: Duration, now: Instant) -> bool {
        let cost = (pace.as_secs_f32() * FIRE_PACE_MARGIN).max(MIN_FIRE_PACE);
        let f = self.fire_pace.get_or_insert(FirePace {
            debt: 0.0,
            at: now,
            weapon,
        });
        f.debt = (f.debt - now.saturating_duration_since(f.at).as_secs_f32()).max(0.0);
        f.at = now;
        let burst = (FIRE_PACE_BURST - 1.0) * cost;
        let room = if f.weapon == weapon {
            burst
        } else {
            burst.max(FIRE_SWITCH_ROOM)
        };
        if f.debt > room {
            return false;
        }
        f.debt += cost;
        f.weapon = weapon;
        true
    }

    /// Records the weapon properties revision of an accepted shot or gun volley.
    pub(crate) fn note_shot_props_rev(&mut self, rev: u16) {
        self.shot_props_rev = Some(rev);
    }

    /// The same guard for a vehicle volley: its rays take the orders `order..order + rays.len()` in the shot order space,
    /// its cadence is its own. The rays of guns (`gun_weapon`, their hit's weapon id and the least loss a hit takes) are
    /// stored for the correlation; a cannon's ray is not a bullet.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn accept_vehicle_volley(
        &mut self,
        strict: bool,
        scope: WorldScope,
        order: u32,
        gun_weapon: Option<(u32, f32)>,
        rays: &[Ray],
        min_interval: Duration,
        Moment { real, game, .. }: Moment,
    ) -> bool {
        let Some(last) = u32::try_from(rays.len().saturating_sub(1))
            .ok()
            .and_then(|n| order.checked_add(n))
        else {
            return false;
        };
        if self.last_shot_order.is_some_and(|o| order <= o)
            || self
                .last_vehicle_volley
                .is_some_and(|t| game.saturating_duration_since(t) < min_interval)
        {
            return false;
        }
        // `min_interval` is half the game's: that much a jitter may bring two volleys closer, not all of them.
        if strict && !self.spend_fire_pace(VOLLEY_PACE_KEY, min_interval * 2, game) {
            return false;
        }
        self.last_shot_order = Some(last);
        self.relayed_shot_order = last;
        self.last_vehicle_volley = Some(game);
        if let Some((weapon, floor)) = gun_weapon {
            for (k, ray) in (0u32..).zip(rays) {
                // A volley's recipient does not stand back.
                self.record_shot(ShotRecord {
                    order: order + k,
                    weapon,
                    start: ray.0,
                    end: ray.1,
                    time: real,
                    view_age: Duration::ZERO,
                    scope,
                    floor,
                    cap: floor + 2.0 * weapons::FLOOR_MARGIN,
                });
            }
        }
        true
    }

    pub(super) fn record_shot(&mut self, shot: ShotRecord) {
        if self.recent_shots.len() == RECENT_SHOTS_CAP {
            self.recent_shots.pop_front();
        }
        self.recent_shots.push_back(shot);
    }

    // Coarse throw-cadence guard for `ProjectileCreate`: rejects a throw that arrives faster than
    // `min_interval` after the last accepted one (spam guard; ammo is the hard limiter). Dedup/order is handled
    // by the reliable rx stream (event_id), so this is rate-only. Records the accept time on success.
    pub(crate) fn accept_throw(&mut self, min_interval: Duration, now: Instant) -> bool {
        if let Some(t) = self.last_throw
            && now.saturating_duration_since(t) < min_interval
        {
            return false;
        }
        self.last_throw = Some(now);
        true
    }

    // Coarse cadence of aircraft ordnance: rejects a launch beyond ORDNANCE_PER_WINDOW in ORDNANCE_WINDOW. Records it on
    // success.
    pub(crate) fn accept_ordnance(&mut self, now: Instant) -> bool {
        while self
            .ordnance_launches
            .front()
            .is_some_and(|&t| now.saturating_duration_since(t) >= ORDNANCE_WINDOW)
        {
            self.ordnance_launches.pop_front();
        }
        if self.ordnance_launches.len() >= ORDNANCE_PER_WINDOW {
            return false;
        }
        self.ordnance_launches.push_back(now);
        true
    }

    /// Arm the satchel latch — the player threw ≥1 live satchel (an accepted `ProjectileCreate` for
    /// weapon 39). Consumed by `take_satchel_detonation`, so a detonation broadcast is only ever produced after a
    /// real throw.
    pub(crate) fn arm_satchel(&mut self, origin: [f32; 3]) {
        if self.satchel_origins.len() == MAX_TRACKED_SATCHELS {
            self.satchel_origins.remove(0);
        }
        self.satchel_origins.push(origin);
        self.has_active_satchel = true;
    }

    /// Consumes the satchel-armed latch: true (and clears it) only with a live satchel thrown. A detonation blows all of
    /// them, so one detonate per throw batch; a client with no satchel can't drive the never-dropped relay.
    pub(crate) fn take_satchel_detonation(&mut self) -> bool {
        std::mem::take(&mut self.has_active_satchel)
    }

    /// Whether a throw whose sender had received S->C events up to `seen_event` predates the last scope change.
    pub(crate) fn throw_predates_scope(&self, seen_event: u32) -> bool {
        seen_event < self.throw_fence
    }

    /// Whether a thrown satchel is still live (the latch `take_satchel_detonation` consumes).
    pub(crate) fn has_satchel(&self) -> bool {
        self.has_active_satchel
    }

    /// A detonator request within `DETONATE_REQUEST_INTERVAL` of the previous one is spam; claims the window otherwise.
    pub(crate) fn accept_detonate_request(&mut self, now: Instant) -> bool {
        if self
            .last_detonate_request
            .is_some_and(|t| now.saturating_duration_since(t) < DETONATE_REQUEST_INTERVAL)
        {
            return false;
        }
        self.last_detonate_request = Some(now);
        true
    }

    pub(crate) fn record_area_cause(&mut self, scope: WorldScope, weapon: u32, origin: [f32; 3], now: Instant) {
        let spacing = if weapon == WEAPON_FLAMETHROWER {
            FLAME_SAMPLE_SPACING
        } else {
            SPRAY_SAMPLE_SPACING
        };
        if is_continuous_damage_weapon(weapon)
            && let Some(c) = self.area_causes.iter_mut().rev().find(|c| {
                c.weapon == weapon
                    && c.scope == scope
                    && (0..3).map(|i| (c.origin[i] - origin[i]).powi(2)).sum::<f32>() <= spacing * spacing
            })
        {
            c.at = now;
            return;
        }
        self.push_area_cause(AreaCause {
            weapon,
            origin,
            reach_bonus: 0.0,
            column: false,
            target: None,
            aim_end: None,
            scope,
            at: now,
            struck: Vec::new(),
        });
    }

    /// A projectile launched faster than a throw: a rocket from a vehicle, any projectile of the gamemode. `launch_speed`
    /// is its move speed per physics step (0 for a rocket on foot), `target` the vehicle a heat-seeking rocket homes on.
    pub(crate) fn record_launch_cause(
        &mut self,
        scope: WorldScope,
        weapon: u32,
        origin: [f32; 3],
        launch_speed: f32,
        target: Option<(u32, u8)>,
        now: Instant,
    ) {
        self.push_area_cause(AreaCause {
            weapon,
            origin,
            reach_bonus: launch_speed * STEPS_PER_SECOND * LAUNCH_FLIGHT_SECS,
            column: weapon == WEAPON_FREEFALL_BOMB,
            target,
            aim_end: None,
            scope,
            at: now,
            struck: Vec::new(),
        });
    }

    /// A Rhino cannon shot along `ray`: its shell explodes on the ray.
    pub(crate) fn record_cannon_cause(&mut self, scope: WorldScope, ray: Ray, now: Instant) {
        self.push_area_cause(AreaCause {
            weapon: WEAPON_EXPLOSION,
            origin: ray.0,
            reach_bonus: 0.0,
            column: false,
            target: None,
            aim_end: Some(ray.1),
            scope,
            at: now,
            struck: Vec::new(),
        });
    }

    pub(super) fn push_area_cause(&mut self, cause: AreaCause) {
        if self.area_causes.len() == AREA_CAUSES_CAP {
            self.area_causes.pop_front();
        }
        self.area_causes.push_back(cause);
    }

    // Whether an accepted action of this player explains vehicle `vehicle_id` (life `epoch`, at `pos`) blowing up now: a
    // shot that passed by it, a cause whose reach covers it, or a heat-seeking rocket locked onto it.
    pub(super) fn explains_vehicle_explosion(
        &self,
        vehicle_id: u32,
        epoch: u8,
        pos: [f32; 3],
        scope: WorldScope,
        burning: bool,
        now: Instant,
    ) -> bool {
        let within = |at: Instant, window: Duration| now.saturating_duration_since(at) <= window;
        let shot = self
            .vehicle_hits
            .iter()
            .any(|&(id, e, at)| (id, e) == (vehicle_id, epoch) && within(at, VEHICLE_KILL_WINDOW));
        shot || self.area_causes.iter().any(|c| {
            let (window, reach) = match c.weapon {
                GRENADE_WEAPON => (VEHICLE_KILL_WINDOW, Some(GRENADE_REACH)),
                WEAPON_FREEFALL_BOMB => (BOMB_WINDOW + VEHICLE_KILL_WINDOW, Some(GRENADE_REACH)),
                SATCHEL_WEAPON => (VEHICLE_KILL_WINDOW, Some(SATCHEL_REACH)),
                ROCKET_WEAPON | WEAPON_ROCKET_HS => (VEHICLE_FIRE_KILL_WINDOW, Some(ROCKET_REACH + FIRE_REACH)),
                MOLOTOV_WEAPON | WEAPON_FLAMETHROWER => (VEHICLE_FIRE_KILL_WINDOW, Some(FIRE_REACH)),
                // Its fire takes a vehicle that burns; one that does not is the blast's alone, or an aircraft whose
                // controller wants it gone could name anyone who blew anything up nearby this past minute.
                WEAPON_EXPLOSION if burning => (VEHICLE_FIRE_KILL_WINDOW, Some(FIRE_REACH)),
                WEAPON_EXPLOSION => (DETONATION_WINDOW, Some(VEHICLE_BLAST_REACH)),
                _ => return false,
            };
            let locked = c.target == Some((vehicle_id, epoch));
            c.scope == scope && within(c.at, window) && (locked || reach.is_none_or(|r| c.reaches(pos, r, None)))
        })
    }

    // Index of the newest cause that explains `damage_weapon` on `victim`; an explosion whose hits on this victim are over
    // is spent. `vehicle_pos` finds where a locked vehicle (id, life) is now.
    pub(super) fn area_cause(
        &self,
        damage_weapon: u32,
        victim: (u32, u32),
        victim_pos: [f32; 3],
        victim_scope: WorldScope,
        now: Instant,
        vehicle_pos: impl Fn((u32, u8)) -> Option<[f32; 3]>,
    ) -> Option<usize> {
        self.area_causes
            .iter()
            .enumerate()
            .rev()
            .find(|(_, c)| {
                let (window, reach) = match (damage_weapon, c.weapon) {
                    (WEAPON_EXPLOSION, GRENADE_WEAPON) => (GRENADE_WINDOW, Some(GRENADE_REACH)),
                    (WEAPON_EXPLOSION, ROCKET_WEAPON) => (ROCKET_WINDOW, Some(ROCKET_REACH)),
                    (WEAPON_EXPLOSION, WEAPON_ROCKET_HS) => (ROCKET_HS_WINDOW, Some(ROCKET_REACH)),
                    (WEAPON_EXPLOSION, WEAPON_FREEFALL_BOMB) => (BOMB_WINDOW, Some(GRENADE_REACH)),
                    (WEAPON_EXPLOSION, SATCHEL_WEAPON) => (DETONATION_WINDOW, Some(SATCHEL_REACH)),
                    (WEAPON_EXPLOSION, WEAPON_EXPLOSION) => (DETONATION_WINDOW, Some(VEHICLE_BLAST_REACH)),
                    (
                        WEAPON_FLAMETHROWER,
                        MOLOTOV_WEAPON | WEAPON_FLAMETHROWER | ROCKET_WEAPON | WEAPON_ROCKET_HS | WEAPON_EXPLOSION,
                    ) => (FIRE_WINDOW, Some(FIRE_REACH)),
                    (WEAPON_SPRAYCAN, WEAPON_SPRAYCAN) | (WEAPON_EXTINGUISHER, WEAPON_EXTINGUISHER) => {
                        (SPRAY_WINDOW, Some(SPRAY_REACH))
                    }
                    _ => return false,
                };
                let near = reach.is_none_or(|r| c.reaches(victim_pos, r, c.target.and_then(&vehicle_pos)));
                let unspent = damage_weapon != WEAPON_EXPLOSION
                    || c.struck.iter().find(|s| (s.0, s.1) == victim).is_none_or(|s| {
                        s.3 < BLAST_HITS_PER_VICTIM && now.saturating_duration_since(s.2) <= BLAST_HIT_WINDOW
                    });
                c.scope == victim_scope && now.saturating_duration_since(c.at) <= window && near && unspent
            })
            .map(|(i, _)| i)
    }

    // Credits cause `index` to `victim`: an explosion counts its hits on it. Returns the cause's weapon.
    pub(super) fn strike_area_cause(
        &mut self,
        index: usize,
        damage_weapon: u32,
        victim: (u32, u32),
        now: Instant,
    ) -> u32 {
        let c = &mut self.area_causes[index];
        if damage_weapon == WEAPON_EXPLOSION {
            match c.struck.iter_mut().find(|s| (s.0, s.1) == victim) {
                Some(s) => s.3 += 1,
                None => c.struck.push((victim.0, victim.1, now, 1)),
            }
        }
        c.weapon
    }

    pub(crate) fn record_vehicle_hit(&mut self, vehicle_id: u32, epoch: u8, now: Instant) {
        if let Some(h) = self.vehicle_hits.iter_mut().find(|h| (h.0, h.1) == (vehicle_id, epoch)) {
            h.2 = now;
            return;
        }
        if self.vehicle_hits.len() == VEHICLE_HITS_CAP {
            self.vehicle_hits.pop_front();
        }
        self.vehicle_hits.push_back((vehicle_id, epoch, now));
    }
}
