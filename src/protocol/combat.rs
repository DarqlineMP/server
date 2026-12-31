//! Combat packets: shots, projectiles, damage and deaths (docs/protocol/combat.md).

use super::*;

const PKT_WEAPON_SHOT: u8 = 0x09;

const PKT_REMOTE_WEAPON_SHOT: u8 = 0x0A;

const PKT_DAMAGE_REPORT: u8 = 0x0B;

const PKT_GIVE_WEAPON: u8 = 0x16;

const PKT_GIVE_HEALTH: u8 = 0x17;

const PKT_GIVE_ARMOR: u8 = 0x18;

const PKT_SET_HEALTH: u8 = 0x1E;

const PKT_SET_ARMOR: u8 = 0x1F;

const PKT_TAKE_WEAPON: u8 = 0x24;

const PKT_SET_WEAPON_AMMO: u8 = 0x25;

const PKT_CLEAR_WEAPONS: u8 = 0x26;

const PKT_SET_ARMED_WEAPON: u8 = 0x27;

const PKT_PROJECTILE_CREATE: u8 = 0x30;

const PKT_REMOTE_PROJECTILE_CREATE: u8 = 0x31;

const PKT_SATCHEL_DETONATE: u8 = 0x32;

const PKT_REMOTE_SATCHEL_DETONATE: u8 = 0x33;

const PKT_STEALTH_KILL_REQUEST: u8 = 0x34;

const PKT_REMOTE_STEALTH_KILL: u8 = 0x35;

const PKT_LETHAL_DAMAGE_REPORT: u8 = 0x44;

const PKT_ACTOR_DAMAGE: u8 = 0xD1;

const PKT_DRIVEBY_INTERVALS: u8 = 0x46;

const PKT_DAMAGE_MULTIPLIERS: u8 = 0xA0;

const PKT_WEAPON_GLITCHES: u8 = 0xDB;

const PKT_RELOAD_WEAPON: u8 = 0xDC;

const PKT_CREATE_EXPLOSION: u8 = 0x5A;

const PKT_CREATE_PROJECTILE: u8 = 0xD4;

const PKT_DETONATE_SATCHELS: u8 = 0x5B;

const PKT_DESTROY_SATCHELS: u8 = 0x5C;

const PKT_CREATE_FIRE: u8 = 0x5E;

const PKT_EXTINGUISH_FIRE: u8 = 0x5F;

const PKT_WEAPON_PROPERTIES: u8 = 0x60;

/// `WeaponProperties`: the skill tiers, how many properties a gamemode sets (wire order: damage, range, accuracy, clip,
/// fire loop start / end / fire time, crouched fire loop start / end / fire time, move speed, anim breakout time, then
/// the flags move and aim, move and fire, heavy), each one's allowed range,
/// the ones that take whole numbers only (damage, clip, the flags) and the one set only at the std tier (heavy).
pub const WEAPON_SKILL_POOR: u8 = 0;

pub const WEAPON_SKILL_STD: u8 = 1;

pub const WEAPON_SKILL_PRO: u8 = 2;

pub const WEAPON_PROPERTIES: usize = 15;

/// The fastest aimed move anim a gamemode sets: the strafe stays within the on-foot speed bound.
pub const WEAPON_MOVE_SPEED_MAX: f32 = 2.0;

pub const WEAPON_PROPERTY_RANGES: [(f32, f32); WEAPON_PROPERTIES] = [
    (0.0, 1000.0),                // damage per hit
    (1.0, 350.0),                 // range, m
    (0.01, 100.0),                // accuracy
    (1.0, 1000.0),                // clip
    (0.0, 5.0),                   // fire loop start, s
    (0.0, 5.0),                   // fire loop end, s
    (0.0, 2.0),                   // fire time, s
    (0.0, 5.0),                   // crouched fire loop start, s
    (0.0, 5.0),                   // crouched fire loop end, s
    (0.0, 2.0),                   // crouched fire time, s
    (0.0, WEAPON_MOVE_SPEED_MAX), // move speed
    (0.0, 5.0),                   // anim breakout time, s
    (0.0, 1.0),                   // move and aim
    (0.0, 1.0),                   // move and fire
    (0.0, 1.0),                   // heavy
];

pub const WEAPON_PROPERTY_DAMAGE: usize = 0;

pub const WEAPON_PROPERTY_RANGE: usize = 1;

pub const WEAPON_PROPERTY_CLIP: usize = 3;

/// The first property of each fire loop (start, then end and fire time).
pub const WEAPON_PROPERTY_LOOPS: [usize; 2] = [4, 7];

/// The first flag property (1 set, 0 clear); the flags run to the end of the list.
pub const WEAPON_PROPERTY_FIRST_FLAG: usize = 12;

pub const WEAPON_PROPERTY_HEAVY: usize = 14;

/// Whether `value` may be set as weapon property `index`.
pub fn weapon_property_value_ok(index: usize, value: f32) -> bool {
    let Some(&(lo, hi)) = WEAPON_PROPERTY_RANGES.get(index) else {
        return false;
    };
    let whole = matches!(index, WEAPON_PROPERTY_DAMAGE | WEAPON_PROPERTY_CLIP) || index >= WEAPON_PROPERTY_FIRST_FLAG;
    (lo..=hi).contains(&value) && (!whole || value.fract() == 0.0)
}

/// Whether property `index` may be set at skill tier `skill`: the game reads heavy from the std entry only.
pub fn weapon_property_tier_ok(index: usize, skill: u8) -> bool {
    index != WEAPON_PROPERTY_HEAVY || skill == WEAPON_SKILL_STD
}

/// Whether a gamemode sets properties of `weapon` at skill tier `skill`: the hitscan weapons, the poor and pro tiers only
/// for 22..=32 (the weapons with skill tiers).
/// How many (weapon, tier) entries carry weapon properties: std of every hitscan weapon, poor and pro of 22..=32.
pub const WEAPON_PROPERTY_ENTRIES: u8 = 36;

pub fn weapon_has_properties(weapon: u32, skill: u8) -> bool {
    is_hitscan_weapon(weapon)
        && (skill == WEAPON_SKILL_STD || (skill <= WEAPON_SKILL_PRO && (22..=32).contains(&weapon)))
}

/// Whether both ends of every fire loop `mask` sets are set in order (start before end).
fn weapon_loops_ok(mask: u16, values: &[f32; WEAPON_PROPERTIES]) -> bool {
    WEAPON_PROPERTY_LOOPS.iter().all(|&start| {
        let both = 3u16 << start;
        mask & both != both || values[start] < values[start + 1]
    })
}

/// Explosion types (`CreateExplosion.kind`): the game's own, 0 grenade .. 12 the smallest.
pub const MAX_EXPLOSION_TYPE: u8 = 12;

/// Fire size (`CreateFire.size`): the game's fire strength, 1 the smallest; a fire the game merges grows up to 3.
pub const MIN_FIRE_SIZE: f32 = 1.0;

pub const MAX_FIRE_SIZE: f32 = 3.0;

/// Largest radius `ExtinguishFire` puts fires out in, meters.
pub const MAX_EXTINGUISH_RADIUS: f32 = 100.0;

/// Whether `size` is a fire size the wire carries.
pub fn fire_size_ok(size: f32) -> bool {
    (MIN_FIRE_SIZE..=MAX_FIRE_SIZE).contains(&size)
}

/// Whether `radius` is an extinguish radius the wire carries.
pub fn extinguish_radius_ok(radius: f32) -> bool {
    radius > 0.0 && radius <= MAX_EXTINGUISH_RADIUS
}

/// Highest weapon id (0 unarmed ..= 46 parachute). Invalid ids are rejected so a bogus id never reaches the client's
/// weapon table.
pub const MAX_WEAPON_TYPE: u32 = 46;

/// Grantable weapon ids: 1..=MAX_WEAPON_TYPE except 19/20/21 (vehicle/aircraft weapons a ped cannot hold).
pub const fn is_valid_weapon_type(weapon: u32) -> bool {
    weapon >= 1 && weapon <= MAX_WEAPON_TYPE && !matches!(weapon, 19..=21)
}

/// Grant ammo bound = u16::MAX because `Frame.total` is u16: a larger total could not round-trip through the owner's
/// frame echo, and the downward-only merge would read the clamp as spend.
pub const MAX_WEAPON_AMMO: u32 = u16::MAX as u32;

/// Health/armor reward bound: a sanity bound, not the gameplay cap (the per-grant `max` is the real clamp).
pub const MAX_VITAL_REWARD: f32 = 200.0;

/// Absolute SetHealth/SetArmor bound. Unlike a reward, 0 is valid (kill / strip). Rejected before relay outside
/// 0..=MAX_VITAL_SET; the client clamps to the same range.
pub const MAX_VITAL_SET: f32 = 200.0;

/// Money bounds: a product sanity bound (money is a plain i32), keeping `give_money`'s saturating add well inside i32.
/// `set_money` rejects out of range; `give_money` clamps the result.
pub const MAX_MONEY: i32 = 999_999_999;

pub const MIN_MONEY: i32 = -999_999_999;

/// Number of weapon-skill slots in a `PlayerSkills` snapshot, one per weapon skill; several weapon types can share one. Values are the 0..1000
/// skill scale (u16). Mirrored by the C++ codec.
pub const WEAPON_SKILL_COUNT: usize = 11;

/// Top of the 0..1000 weapon-skill scale: the facade rejects a `set_weapon_skill` value
/// above it. The engine derives the POOR/STD/PRO tier from this scale.
pub const MAX_WEAPON_SKILL: u16 = 1000;

/// `DriveByIntervals` covers the drive-by weapons `DRIVEBY_FIRST_WEAPON..` (pistols through the country rifle), one
/// interval each. Mirrored by the C++ codec.
pub const DRIVEBY_FIRST_WEAPON: u32 = 22;

/// Drive-by fire interval bounds, ms: a product bound that keeps a shot at most every other frame at 60 fps and the
/// shot cadence gate above the proven 15 ms floor. Rejected by the facade and by the C++ decode. `DRIVEBY_ON_FOOT`
/// instead = the weapon's on-foot rate at the shooter's skill, which the client reads from the game.
pub const DRIVEBY_ON_FOOT: u16 = 0;

pub const MIN_DRIVEBY_INTERVAL_MS: u16 = 30;

pub const MAX_DRIVEBY_INTERVAL_MS: u16 = 5000;

/// `WeaponGlitches.allowed`: the shot after one whose fire animation a crouch cut comes sooner than the weapon's pace.
pub const GLITCH_FAST_FIRE: u8 = 1 << 0;
/// `WeaponGlitches.allowed`: switching to a weapon fills its clip.
pub const GLITCH_QUICK_RELOAD: u8 = 1 << 1;
/// Every glitch a gamemode allows or forbids.
pub const GLITCHES: u8 = GLITCH_FAST_FIRE | GLITCH_QUICK_RELOAD;

/// `DamageMultipliers` covers these damage classes, one multiplier each in this order: melee (fists, melee weapons,
/// gifts, the parachute), fire 37, spray 41 and 42, explosion 51 and the Predator's guns 52. Mirrored by the C++ codec.
pub const DAMAGE_MULTIPLIER_WEAPONS: [u32; DAMAGE_MULTIPLIER_COUNT] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 46, 37, 41, 42, 51, 52,
];

pub const DAMAGE_MULTIPLIER_COUNT: usize = 22;

/// The game's own damage of a class.
pub const GAME_DAMAGE_MULTIPLIER: f32 = 1.0;

/// Product bound of a damage multiplier, rejected by the facade and by the C++ decode.
pub const MAX_DAMAGE_MULTIPLIER: f32 = 10.0;

/// The slot of damage class `weapon` in `DAMAGE_MULTIPLIER_WEAPONS`, None for a weapon without a multiplier.
pub fn damage_multiplier_index(weapon: u32) -> Option<usize> {
    DAMAGE_MULTIPLIER_WEAPONS.iter().position(|&w| w == weapon)
}

/// Whether `value` is a damage multiplier the wire carries (NaN is not).
pub fn damage_multiplier_ok(value: f32) -> bool {
    (0.0..=MAX_DAMAGE_MULTIPLIER).contains(&value)
}

/// What a `WeaponShot` ray ended on, as the shooter's game saw it: a claim the server checks against its own positions.
/// `None` is the world or nothing. The generation keeps a late shot off a later occupant of the id or a later life of the
/// vehicle; object ids are not reused, so an object has none. Wire: kind(u8: 0 none, 1 player, 2 vehicle, 3 object) id(u32)
/// generation(u32: player token or vehicle epoch), 0 for none and an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotHit {
    None,
    Player { id: u32, token: u32 },
    Vehicle { id: u32, epoch: u8 },
    Object { id: u32 },
}

impl ShotHit {
    pub(super) fn write(self, b: &mut Writer) {
        let (kind, id, generation) = match self {
            ShotHit::None => (0u8, 0, 0),
            ShotHit::Player { id, token } => (1, id, token),
            ShotHit::Vehicle { id, epoch } => (2, id, u32::from(epoch)),
            ShotHit::Object { id } => (3, id, 0),
        };
        b.u8(kind);
        b.put(id);
        b.put(generation);
    }

    pub(super) fn read(kind: u8, id: u32, generation: u32) -> Option<ShotHit> {
        match (kind, id, generation) {
            (0, 0, 0) => Some(ShotHit::None),
            (1, id, token) => Some(ShotHit::Player { id, token }),
            (2, id, epoch) => Some(ShotHit::Vehicle {
                id,
                epoch: u8::try_from(epoch).ok()?,
            }),
            (3, id, 0) => Some(ShotHit::Object { id }),
            _ => None,
        }
    }
}

/// Hitscan weapons eligible for `WeaponShot` (22..=34 and the minigun 38); anything else is rejected before relay.
pub const fn is_hitscan_weapon(weapon: u32) -> bool {
    matches!(weapon, 22..=34 | 38)
}

/// Contact-damage weapons: 0 fists, 1 knuckles, 2..=9 melee, 10..=15 gifts, 46 parachute bash. Their damage is
/// reported with `shot_order = 0` and validated by proximity/inventory/cadence instead of shot correlation. A firearm
/// gun-butt also uses that path but is not in this set. Excluded: 40..=45 equipment. Mirrors the client set; disjoint from
/// hitscan.
pub const fn is_melee_weapon(weapon: u32) -> bool {
    matches!(weapon, 0..=15 | 46)
}

/// `Frame.keys` bit 7: Fire held.
pub const KEY_FIRE: u32 = 0x0080;

/// `Frame.keys` bit 8: Aim held.
pub const KEY_AIM: u32 = 0x0100;

/// Damage class of fire (a burning ped, molotov or flamethrower flames) - also the flamethrower's own id.
pub const WEAPON_FLAMETHROWER: u32 = 37;

/// Damage class of an explosion (grenade, rocket, satchel).
pub const WEAPON_EXPLOSION: u32 = 51;

pub const WEAPON_SPRAYCAN: u32 = 41;

pub const WEAPON_EXTINGUISHER: u32 = 42;

/// Reported with `shot_order = 0`, credited to the attacker's accepted throw, launch, detonation, or a held flamethrower,
/// spraycan or extinguisher firing. Mirrors the client set.
pub const fn is_area_damage_weapon(weapon: u32) -> bool {
    matches!(
        weapon,
        WEAPON_FLAMETHROWER | WEAPON_SPRAYCAN | WEAPON_EXTINGUISHER | WEAPON_EXPLOSION
    )
}

/// Damage class of a vehicle ramming or running over a ped.
pub const WEAPON_RAMMED_BY_VEHICLE: u32 = 49;

/// Damage class of a vehicle running over a ped or of helicopter rotor blades.
pub const WEAPON_RUN_OVER_BY_VEHICLE: u32 = 50;

/// Reported with `shot_order = 0` and the vehicle's driver as the attacker, credited while that player drives a vehicle
/// near the victim. Mirrors the client set.
pub const fn is_vehicle_damage_weapon(weapon: u32) -> bool {
    matches!(weapon, WEAPON_RAMMED_BY_VEHICLE | WEAPON_RUN_OVER_BY_VEHICLE)
}

/// Damage class of drowning.
pub const WEAPON_DROWNING: u32 = 53;

/// Damage class of a fall.
pub const WEAPON_FALL: u32 = 54;

/// The `DamageReport` attacker of damage no player dealt (environmental damage), with `attacker_token = 0`.
pub const NO_PLAYER: u32 = u32::MAX;

/// Causes of environmental damage: drowning and falls, and fire, explosions and vehicles no player is credited with (the
/// victim's own included). The client sums each per cause, the server rate-limits it. Mirrors the client set.
pub const fn is_environment_damage_weapon(weapon: u32) -> bool {
    matches!(
        weapon,
        WEAPON_FLAMETHROWER
            | WEAPON_EXPLOSION
            | WEAPON_RAMMED_BY_VEHICLE
            | WEAPON_RUN_OVER_BY_VEHICLE
            | WEAPON_DROWNING
            | WEAPON_FALL
    )
}

/// Damage that hits every frame (fire, spray): the client sums it per attacker and weapon, the server rate-limits it.
pub const fn is_continuous_damage_weapon(weapon: u32) -> bool {
    matches!(weapon, WEAPON_FLAMETHROWER | WEAPON_SPRAYCAN | WEAPON_EXTINGUISHER)
}

/// Projectile weapons a player throws or fires on foot: grenade 16, teargas 17, molotov 18, rocket 19, heat-seeking
/// rocket 20, satchel 39. Each receiver spawns its own copy and damage stays victim-confirmed. The wire carries the
/// projectile type (19 / 20), not the launcher; the server resolves the backing launcher for the ammo gate. The satchel
/// waits for `SatchelDetonate`.
pub const fn is_projectile_weapon(weapon: u32) -> bool {
    matches!(weapon, 16..=20 | 39)
}

pub const WEAPON_ROCKET: u32 = 19;

pub const WEAPON_ROCKET_HS: u32 = 20;

pub const WEAPON_FREEFALL_BOMB: u32 = 21;

pub const WEAPON_FLARE: u32 = 58;

/// Projectiles a gamemode launches (`CreateProjectile.weapon`): grenade 16, teargas 17, molotov 18, rocket 19,
/// heat-seeking rocket 20, freefall bomb 21 and flare 58. A satchel is not one: only its thrower's detonator sets it off.
pub const fn is_server_projectile_weapon(weapon: u32) -> bool {
    matches!(weapon, 16..=21 | WEAPON_FLARE)
}

/// The fastest a projectile starts, world units per physics step: a player's throw or launch stays under it too.
pub const MAX_PROJECTILE_SPEED: f32 = 5.0;

/// Whether `v` is a projectile's starting velocity the wire carries: finite and at most `MAX_PROJECTILE_SPEED`.
pub fn projectile_velocity_ok(v: [f32; 3]) -> bool {
    v.iter().all(|c| c.is_finite()) && v.iter().map(|c| c * c).sum::<f32>() <= MAX_PROJECTILE_SPEED.powi(2)
}

/// Whether `v` is a projectile's orientation the wire carries: zero, or of unit length.
pub fn projectile_forward_ok(v: [f32; 3]) -> bool {
    let len2 = v.iter().map(|c| c * c).sum::<f32>();
    v.iter().all(|c| c.is_finite()) && (len2 == 0.0 || (len2 - 1.0).abs() <= 1.0e-3)
}

pub const MODEL_HUNTER: u16 = 425;

pub const MODEL_HYDRA: u16 = 520;

/// Ordnance the driver of an armed aircraft launches: rockets from the Hunter and the Hydra, heat-seeking rockets and
/// flares from the Hydra. Unlimited, as in the game.
pub const fn is_vehicle_ordnance(model: u16, weapon: u32) -> bool {
    matches!(
        (model, weapon),
        (MODEL_HUNTER, WEAPON_ROCKET) | (MODEL_HYDRA, WEAPON_ROCKET | WEAPON_ROCKET_HS | WEAPON_FLARE)
    )
}

/// Death pose substituted for one outside `is_death_pose`: the game's default knock-out, unarmed. Mirrored by the C++
/// codec.
pub const DEFAULT_DEATH_POSE: (u8, u16, u16) = (0, 0, 15);

/// The (weapon, anim group, anim) of a death the game produces: the weapon is a means of death (0..=54), the pose one the
/// game picks for a death or the stealth kill. Every receiver plays it on the dead player, and a pose the game does not
/// have breaks the receiver. Mirrored by the C++ codec.
pub const fn is_death_pose(weapon: u8, anim_group: u16, anim: u16) -> bool {
    weapon <= 54
        && match anim_group {
            // Knock-outs 15..=27, floor hits 36 / 39, drowning 140, death in a vehicle 191.
            0 => matches!(anim, 15..=20 | 22..=27 | 36 | 39 | 140 | 191),
            // Melee combo groups: the attacker's combo hit 1..=3.
            33..=43 => matches!(anim, 219..=221),
            // The stealth kill's victim.
            87 => anim == 352,
            _ => false,
        }
}

/// `DamageReport.attacker_kind`: `attacker_id` names a player (or nobody, `NO_PLAYER`), a static actor or a world weapon.
pub const DAMAGE_ATTACKER_PLAYER: u8 = 0;

pub const DAMAGE_ATTACKER_ACTOR: u8 = 1;

pub const DAMAGE_ATTACKER_WORLD_WEAPON: u8 = 2;

/// A victim's damage report (`DamageReport`, `LethalDamageReport`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageReportBody {
    pub damage_seq: u32,
    pub attacker_id: u32,
    pub attacker_token: u32,
    pub shot_order: u32,
    pub weapon: u32,
    pub body_part: u32,
    pub requested_damage: f32,
    pub applied_hp_delta: f32,
    pub applied_armor_delta: f32,
    pub hp_after: f32,
    pub armor_after: f32,
    // The client's last health / armor command revision when it took the hit (`Frame::vital_rev`).
    pub vital_rev: u16,
    // `DAMAGE_ATTACKER_ACTOR` / `DAMAGE_ATTACKER_WORLD_WEAPON`: `attacker_id` is an actor's or a world weapon's id,
    // `attacker_token` and `shot_order` are 0.
    pub attacker_kind: u8,
}

impl DamageReportBody {
    // `None` for non-finite numbers.
    pub(super) fn read(r: &mut Reader) -> Option<Self> {
        let body = Self {
            damage_seq: r.u32()?,
            attacker_id: r.u32()?,
            attacker_token: r.u32()?,
            shot_order: r.u32()?,
            weapon: r.u32()?,
            body_part: r.u32()?,
            requested_damage: r.f32()?,
            applied_hp_delta: r.f32()?,
            applied_armor_delta: r.f32()?,
            hp_after: r.f32()?,
            armor_after: r.f32()?,
            vital_rev: r.u16()?,
            attacker_kind: r.u8()?,
        };
        let attacker_ok = match body.attacker_kind {
            DAMAGE_ATTACKER_PLAYER => true,
            DAMAGE_ATTACKER_ACTOR | DAMAGE_ATTACKER_WORLD_WEAPON => {
                body.attacker_id != NO_PLAYER && body.attacker_token == 0 && body.shot_order == 0
            }
            _ => false,
        };
        if !attacker_ok {
            return None;
        }
        [
            body.requested_damage,
            body.applied_hp_delta,
            body.applied_armor_delta,
            body.hp_after,
            body.armor_after,
        ]
        .iter()
        .all(|v| v.is_finite())
        .then_some(body)
    }

    fn encode(&self, b: &mut Writer) {
        for v in [
            self.damage_seq,
            self.attacker_id,
            self.attacker_token,
            self.shot_order,
            self.weapon,
            self.body_part,
        ] {
            b.put(v);
        }
        for v in [
            self.requested_damage,
            self.applied_hp_delta,
            self.applied_armor_delta,
            self.hp_after,
            self.armor_after,
        ] {
            b.put(v);
        }
        b.put(self.vital_rev);
        b.u8(self.attacker_kind);
    }
}

impl Inbound {
    pub(super) fn decode_combat(id: u8, payload: &[u8]) -> Option<Inbound> {
        match id {
            PKT_WEAPON_SHOT => {
                let mut r = Reader::new(payload);
                let order = r.u32()?;
                let weapon = r.u32()?;
                let start = r.vec3()?;
                let end = r.vec3()?;
                let props_rev = r.u16()?;
                let hit = ShotHit::read(r.u8()?, r.u32()?, r.u32()?)?;
                if !start.iter().chain(end.iter()).all(|v| v.is_finite()) {
                    return None; // reject NaN/Inf ray
                }
                let packet = Inbound::WeaponShot {
                    order,
                    weapon,
                    start,
                    end,
                    props_rev,
                    hit,
                };
                r.finish(packet)
            }
            PKT_DAMAGE_REPORT => {
                let mut r = Reader::new(payload);
                let packet = Inbound::DamageReport(DamageReportBody::read(&mut r)?);
                r.finish(packet)
            }
            PKT_LETHAL_DAMAGE_REPORT => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let report = DamageReportBody::read(&mut r)?;
                r.finish(Inbound::LethalDamageReport { event_id, report })
            }
            PKT_ACTOR_DAMAGE => {
                let mut r = Reader::new(payload);
                let actor_id = r.u32()?;
                let shot_order = r.u32()?;
                let weapon = r.u8()?;
                let body_part = r.u8()?;
                let amount = r.f32()?;
                if !amount.is_finite() {
                    return None;
                }
                r.finish(Inbound::ActorDamage {
                    actor_id,
                    shot_order,
                    weapon,
                    body_part,
                    amount,
                })
            }
            PKT_PROJECTILE_CREATE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let weapon = r.u32()?;
                let origin = r.vec3()?;
                let velocity = r.vec3()?;
                let forward = r.vec3()?;
                let from_vehicle = r.flag()?;
                let target = r.vehicle_ref()?;
                let seen_event = r.u32()?;
                if !origin.iter().all(|v| v.is_finite())
                    || !velocity.iter().all(|v| v.is_finite())
                    || !forward.iter().all(|v| v.is_finite())
                {
                    return None; // reject NaN/Inf origin, velocity or forward
                }
                let packet = Inbound::ProjectileCreate {
                    event_id,
                    seen_event,
                    weapon,
                    origin,
                    velocity,
                    forward,
                    from_vehicle,
                    target,
                };
                r.finish(packet)
            }
            PKT_SATCHEL_DETONATE => {
                let mut r = Reader::new(payload);
                let packet = Inbound::SatchelDetonate { event_id: r.u32()? };
                r.finish(packet)
            }
            PKT_STEALTH_KILL_REQUEST => {
                let mut r = Reader::new(payload);
                let packet = Inbound::StealthKillRequest {
                    event_id: r.u32()?,
                    target_id: r.u32()?,
                    target_token: r.u32()?,
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
    pub(super) fn encode_combat(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Inbound::WeaponShot {
                order,
                weapon,
                start,
                end,
                props_rev,
                hit,
            } => {
                let mut b = Writer::new(PKT_WEAPON_SHOT);
                b.put(order);
                b.put(weapon);
                b.vec3(&start);
                b.vec3(&end);
                b.put(props_rev);
                hit.write(&mut b);
                b.finish()
            }
            Inbound::DamageReport(report) => {
                let mut b = Writer::new(PKT_DAMAGE_REPORT);
                report.encode(&mut b);
                b.finish()
            }
            Inbound::LethalDamageReport { event_id, report } => {
                let mut b = Writer::new(PKT_LETHAL_DAMAGE_REPORT);
                b.put(event_id);
                report.encode(&mut b);
                b.finish()
            }
            Inbound::ActorDamage {
                actor_id,
                shot_order,
                weapon,
                body_part,
                amount,
            } => {
                let mut b = Writer::new(PKT_ACTOR_DAMAGE);
                b.put(actor_id);
                b.put(shot_order);
                b.u8(weapon);
                b.u8(body_part);
                b.put(amount);
                b.finish()
            }
            Inbound::ProjectileCreate {
                event_id,
                seen_event,
                weapon,
                origin,
                velocity,
                forward,
                from_vehicle,
                target,
            } => {
                let mut b = Writer::new(PKT_PROJECTILE_CREATE);
                b.put(event_id);
                b.put(weapon);
                b.vec3(&origin);
                b.vec3(&velocity);
                b.vec3(&forward);
                b.u8(u8::from(from_vehicle));
                put_vehicle_ref(&mut b, target);
                b.put(seen_event);
                b.finish()
            }
            Inbound::SatchelDetonate { event_id } => {
                let mut b = Writer::new(PKT_SATCHEL_DETONATE);
                b.put(event_id);
                b.finish()
            }
            Inbound::StealthKillRequest {
                event_id,
                target_id,
                target_token,
            } => {
                let mut b = Writer::new(PKT_STEALTH_KILL_REQUEST);
                b.put(event_id);
                b.put(target_id);
                b.put(target_token);
                b.finish()
            }
            _ => return None,
        })
    }
}

impl Outbound {
    pub(super) fn encode_combat(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Outbound::RemoteWeaponShot {
                id,
                player_token,
                order,
                weapon,
                start,
                end,
                props_rev,
                relation,
                rewind,
            } => {
                let mut b = Writer::new(PKT_REMOTE_WEAPON_SHOT);
                b.put(id);
                b.put(player_token);
                b.put(order);
                b.put(weapon);
                b.vec3(&start);
                b.vec3(&end);
                b.put(props_rev);
                wr_relation(&mut b, &relation);
                wr_shot_rewind(&mut b, rewind.as_ref());
                b.finish()
            }
            Outbound::RemoteProjectileCreate {
                id,
                player_token,
                event_id,
                weapon,
                origin,
                velocity,
                forward,
                launcher,
                target,
                relation,
            } => {
                let mut b = Writer::new(PKT_REMOTE_PROJECTILE_CREATE);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                b.put(weapon);
                b.vec3(&origin);
                b.vec3(&velocity);
                b.vec3(&forward);
                put_vehicle_ref(&mut b, launcher);
                put_vehicle_ref(&mut b, target);
                wr_relation(&mut b, &relation);
                b.finish()
            }
            Outbound::RemoteSatchelDetonate {
                id,
                player_token,
                event_id,
                relation,
            } => {
                let mut b = Writer::new(PKT_REMOTE_SATCHEL_DETONATE);
                b.put(id);
                b.put(player_token);
                b.put(event_id);
                wr_relation(&mut b, &relation);
                b.finish()
            }
            Outbound::RemoteStealthKill {
                attacker_id,
                attacker_token,
                victim_id,
                victim_token,
                event_id,
            } => {
                let mut b = Writer::new(PKT_REMOTE_STEALTH_KILL);
                b.put(attacker_id);
                b.put(attacker_token);
                b.put(victim_id);
                b.put(victim_token);
                b.put(event_id);
                b.finish()
            }
            Outbound::GiveWeapon {
                event_id,
                weapon_type,
                ammo,
                set_as_current,
                rev,
            } => {
                let mut b = Writer::new(PKT_GIVE_WEAPON);
                b.put(event_id);
                b.put(weapon_type);
                b.put(ammo);
                b.u8(set_as_current as u8);
                b.put(rev);
                b.finish()
            }
            Outbound::GiveHealth {
                event_id,
                amount,
                max,
                rev,
            } => {
                let mut b = Writer::new(PKT_GIVE_HEALTH);
                b.put(event_id);
                b.put(amount);
                b.put(max);
                b.put(rev);
                b.finish()
            }
            Outbound::GiveArmor {
                event_id,
                amount,
                max,
                rev,
            } => {
                let mut b = Writer::new(PKT_GIVE_ARMOR);
                b.put(event_id);
                b.put(amount);
                b.put(max);
                b.put(rev);
                b.finish()
            }
            Outbound::SetHealth { event_id, value, rev } => {
                let mut b = Writer::new(PKT_SET_HEALTH);
                b.put(event_id);
                b.put(value);
                b.put(rev);
                b.finish()
            }
            Outbound::SetArmor { event_id, value, rev } => {
                let mut b = Writer::new(PKT_SET_ARMOR);
                b.put(event_id);
                b.put(value);
                b.put(rev);
                b.finish()
            }
            Outbound::DriveByIntervals { event_id, intervals } => {
                let mut b = Writer::new(PKT_DRIVEBY_INTERVALS);
                b.put(event_id);
                for i in intervals {
                    b.put(i);
                }
                b.finish()
            }
            Outbound::DamageMultipliers { event_id, multipliers } => {
                let mut b = Writer::new(PKT_DAMAGE_MULTIPLIERS);
                b.put(event_id);
                for m in multipliers {
                    b.put(m);
                }
                b.finish()
            }
            Outbound::TakeWeapon {
                event_id,
                weapon_type,
                rev,
            } => {
                let mut b = Writer::new(PKT_TAKE_WEAPON);
                b.put(event_id);
                b.put(weapon_type);
                b.put(rev);
                b.finish()
            }
            Outbound::SetWeaponAmmo {
                event_id,
                weapon_type,
                ammo,
                clip,
                rev,
            } => {
                let mut b = Writer::new(PKT_SET_WEAPON_AMMO);
                b.put(event_id);
                b.put(weapon_type);
                b.put(ammo);
                b.put(clip);
                b.put(rev);
                b.finish()
            }
            Outbound::ClearWeapons { event_id, rev } => {
                let mut b = Writer::new(PKT_CLEAR_WEAPONS);
                b.put(event_id);
                b.put(rev);
                b.finish()
            }
            Outbound::SetArmedWeapon {
                event_id,
                weapon_type,
                rev,
            } => {
                let mut b = Writer::new(PKT_SET_ARMED_WEAPON);
                b.put(event_id);
                b.put(weapon_type);
                b.put(rev);
                b.finish()
            }
            Outbound::WeaponGlitches { event_id, allowed } => {
                let mut b = Writer::new(PKT_WEAPON_GLITCHES);
                b.put(event_id);
                b.put(allowed);
                b.finish()
            }
            Outbound::ReloadWeapon { event_id, weapon_type } => {
                let mut b = Writer::new(PKT_RELOAD_WEAPON);
                b.put(event_id);
                b.put(weapon_type);
                b.finish()
            }
            Outbound::CreateExplosion {
                event_id,
                pos,
                kind,
                creator,
                relation,
            } => {
                let mut b = Writer::new(PKT_CREATE_EXPLOSION);
                b.put(event_id);
                b.vec3(&pos);
                b.u8(kind);
                put_player_ref(&mut b, creator);
                wr_relation(&mut b, &relation);
                b.finish()
            }
            Outbound::CreateProjectile {
                event_id,
                weapon,
                origin,
                velocity,
                forward,
                creator,
                target,
                relation,
            } => {
                let mut b = Writer::new(PKT_CREATE_PROJECTILE);
                b.put(event_id);
                b.u8(weapon);
                b.vec3(&origin);
                b.vec3(&velocity);
                b.vec3(&forward);
                put_player_ref(&mut b, creator);
                put_vehicle_ref(&mut b, target);
                wr_relation(&mut b, &relation);
                b.finish()
            }
            Outbound::DetonateSatchels {
                event_id,
                through_event,
            } => {
                let mut b = Writer::new(PKT_DETONATE_SATCHELS);
                b.put(event_id);
                b.put(through_event);
                b.finish()
            }
            Outbound::DestroySatchels {
                event_id,
                from_event,
                through_event,
            } => {
                let mut b = Writer::new(PKT_DESTROY_SATCHELS);
                b.put(event_id);
                b.put(from_event);
                b.put(through_event);
                b.finish()
            }
            Outbound::CreateFire {
                event_id,
                pos,
                size,
                creator,
                relation,
            } => {
                let mut b = Writer::new(PKT_CREATE_FIRE);
                b.put(event_id);
                b.vec3(&pos);
                b.put(size);
                put_player_ref(&mut b, creator);
                wr_relation(&mut b, &relation);
                b.finish()
            }
            Outbound::ExtinguishFire { event_id, pos, radius } => {
                let mut b = Writer::new(PKT_EXTINGUISH_FIRE);
                b.put(event_id);
                b.vec3(&pos);
                b.put(radius);
                b.finish()
            }
            Outbound::WeaponProperties {
                event_id,
                weapon,
                skill,
                mask,
                values,
                rev,
                following,
            } => {
                let mut b = Writer::new(PKT_WEAPON_PROPERTIES);
                b.put(event_id);
                b.u8(weapon);
                b.u8(skill);
                b.put(mask);
                for v in values {
                    b.put(v);
                }
                b.put(rev);
                b.u8(following);
                b.finish()
            }
            _ => return None,
        })
    }
    pub(super) fn decode_combat(id: u8, payload: &[u8]) -> Option<Outbound> {
        match id {
            PKT_REMOTE_WEAPON_SHOT => {
                let mut r = Reader::new(payload);
                let id = r.u32()?;
                let player_token = r.u32()?;
                let order = r.u32()?;
                let weapon = r.u32()?;
                let start = r.vec3()?;
                let end = r.vec3()?;
                let props_rev = r.u16()?;
                let relation = r.relation()?;
                let rewind = r.shot_rewind()?;
                if !start.iter().chain(end.iter()).all(|v| v.is_finite()) {
                    return None;
                }
                let packet = Outbound::RemoteWeaponShot {
                    id,
                    player_token,
                    order,
                    weapon,
                    start,
                    end,
                    props_rev,
                    relation,
                    rewind,
                };
                r.finish(packet)
            }
            PKT_REMOTE_PROJECTILE_CREATE => {
                let mut r = Reader::new(payload);
                let id = r.u32()?;
                let player_token = r.u32()?;
                let event_id = r.u32()?;
                let weapon = r.u32()?;
                let origin = r.vec3()?;
                let velocity = r.vec3()?;
                let forward = r.vec3()?;
                let launcher = r.vehicle_ref()?;
                let target = r.vehicle_ref()?;
                let relation = r.relation()?;
                if !origin.iter().all(|v| v.is_finite())
                    || !velocity.iter().all(|v| v.is_finite())
                    || !forward.iter().all(|v| v.is_finite())
                {
                    return None;
                }
                let packet = Outbound::RemoteProjectileCreate {
                    id,
                    player_token,
                    event_id,
                    weapon,
                    origin,
                    velocity,
                    forward,
                    launcher,
                    target,
                    relation,
                };
                r.finish(packet)
            }
            PKT_REMOTE_SATCHEL_DETONATE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::RemoteSatchelDetonate {
                    id: r.u32()?,
                    player_token: r.u32()?,
                    event_id: r.u32()?,
                    relation: r.relation()?,
                };
                r.finish(packet)
            }
            PKT_REMOTE_STEALTH_KILL => {
                let mut r = Reader::new(payload);
                let packet = Outbound::RemoteStealthKill {
                    attacker_id: r.u32()?,
                    attacker_token: r.u32()?,
                    victim_id: r.u32()?,
                    victim_token: r.u32()?,
                    event_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_GIVE_WEAPON => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let weapon_type = r.u32()?;
                let ammo = r.u32()?;
                let set_as_current = r.bool()?;
                let rev = r.u16()?;
                let packet = Outbound::GiveWeapon {
                    event_id,
                    weapon_type,
                    ammo,
                    set_as_current,
                    rev,
                };
                r.finish(packet)
            }
            PKT_GIVE_HEALTH | PKT_GIVE_ARMOR => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let (amount, max) = (r.f32()?, r.f32()?);
                if !amount.is_finite() || !max.is_finite() {
                    return None; // reject NaN/Inf reward
                }
                let rev = r.u16()?;
                r.finish(if id == PKT_GIVE_HEALTH {
                    Outbound::GiveHealth {
                        event_id,
                        amount,
                        max,
                        rev,
                    }
                } else {
                    Outbound::GiveArmor {
                        event_id,
                        amount,
                        max,
                        rev,
                    }
                })
            }
            PKT_SET_HEALTH | PKT_SET_ARMOR => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let value = r.f32()?;
                if !value.is_finite() {
                    return None; // reject NaN/Inf set value
                }
                let rev = r.u16()?;
                r.finish(if id == PKT_SET_HEALTH {
                    Outbound::SetHealth { event_id, value, rev }
                } else {
                    Outbound::SetArmor { event_id, value, rev }
                })
            }
            PKT_DRIVEBY_INTERVALS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let mut intervals = [0u16; DRIVEBY_WEAPON_COUNT];
                for v in &mut intervals {
                    *v = r.u16()?;
                }
                r.finish(Outbound::DriveByIntervals { event_id, intervals })
            }
            PKT_DAMAGE_MULTIPLIERS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let mut multipliers = [0.0f32; DAMAGE_MULTIPLIER_COUNT];
                for m in &mut multipliers {
                    *m = r.f32()?;
                    if !damage_multiplier_ok(*m) {
                        return None;
                    }
                }
                r.finish(Outbound::DamageMultipliers { event_id, multipliers })
            }
            PKT_TAKE_WEAPON => {
                let mut r = Reader::new(payload);
                let packet = Outbound::TakeWeapon {
                    event_id: r.u32()?,
                    weapon_type: r.u32()?,
                    rev: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_SET_WEAPON_AMMO => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetWeaponAmmo {
                    event_id: r.u32()?,
                    weapon_type: r.u32()?,
                    ammo: r.u32()?,
                    clip: r.u16()?,
                    rev: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_CLEAR_WEAPONS => {
                let mut r = Reader::new(payload);
                let packet = Outbound::ClearWeapons {
                    event_id: r.u32()?,
                    rev: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_SET_ARMED_WEAPON => {
                let mut r = Reader::new(payload);
                let packet = Outbound::SetArmedWeapon {
                    event_id: r.u32()?,
                    weapon_type: r.u32()?,
                    rev: r.u16()?,
                };
                r.finish(packet)
            }
            PKT_WEAPON_GLITCHES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let allowed = r.u8().filter(|a| a & !GLITCHES == 0)?;
                r.finish(Outbound::WeaponGlitches { event_id, allowed })
            }
            PKT_RELOAD_WEAPON => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let weapon_type = r.u32().filter(|&w| is_hitscan_weapon(w))?;
                r.finish(Outbound::ReloadWeapon { event_id, weapon_type })
            }
            PKT_CREATE_EXPLOSION => {
                let mut r = Reader::new(payload);
                let packet = Outbound::CreateExplosion {
                    event_id: r.u32()?,
                    pos: r
                        .vec3()
                        .filter(|&p| p.iter().all(|v| v.is_finite()) && pos_in_world(p))?,
                    kind: r.u8().filter(|&k| k <= MAX_EXPLOSION_TYPE)?,
                    creator: r.player_ref()?,
                    relation: r.relation()?,
                };
                r.finish(packet)
            }
            PKT_CREATE_PROJECTILE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let weapon = r.u8()?;
                let origin = r.vec3()?;
                let velocity = r.vec3()?;
                let forward = r.vec3()?;
                let creator = r.player_ref()?;
                let target = r.vehicle_ref()?;
                let relation = r.relation()?;
                let rocket = matches!(u32::from(weapon), WEAPON_ROCKET | WEAPON_ROCKET_HS);
                let forward_ok = projectile_forward_ok(forward) && (rocket || forward == [0.0; 3]);
                if !is_server_projectile_weapon(u32::from(weapon))
                    || !origin.iter().all(|v| v.is_finite())
                    || !pos_in_world(origin)
                    || !projectile_velocity_ok(velocity)
                    || !forward_ok
                    || (target.is_some() && u32::from(weapon) != WEAPON_ROCKET_HS)
                {
                    return None;
                }
                let packet = Outbound::CreateProjectile {
                    event_id,
                    weapon,
                    origin,
                    velocity,
                    forward,
                    creator,
                    target,
                    relation,
                };
                r.finish(packet)
            }
            PKT_DETONATE_SATCHELS => {
                let mut r = Reader::new(payload);
                let packet = Outbound::DetonateSatchels {
                    event_id: r.u32()?,
                    through_event: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_DESTROY_SATCHELS => {
                let mut r = Reader::new(payload);
                let packet = Outbound::DestroySatchels {
                    event_id: r.u32()?,
                    from_event: r.u32()?,
                    through_event: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_CREATE_FIRE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let pos = r.vec3()?;
                let size = r.f32()?;
                let creator = r.player_ref()?;
                let relation = r.relation()?;
                if !pos.iter().all(|v| v.is_finite()) || !pos_in_world(pos) || !fire_size_ok(size) {
                    return None;
                }
                let packet = Outbound::CreateFire {
                    event_id,
                    pos,
                    size,
                    creator,
                    relation,
                };
                r.finish(packet)
            }
            PKT_EXTINGUISH_FIRE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let pos = r.vec3()?;
                let radius = r.f32()?;
                if !pos.iter().all(|v| v.is_finite()) || !pos_in_world(pos) || !extinguish_radius_ok(radius) {
                    return None;
                }
                let packet = Outbound::ExtinguishFire { event_id, pos, radius };
                r.finish(packet)
            }
            PKT_WEAPON_PROPERTIES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let (weapon, skill) = (r.u8()?, r.u8()?);
                let mask = r.u16()?;
                if !weapon_has_properties(u32::from(weapon), skill) || usize::from(mask) >> WEAPON_PROPERTIES != 0 {
                    return None;
                }
                let mut values = [0.0f32; WEAPON_PROPERTIES];
                for (i, v) in values.iter_mut().enumerate() {
                    *v = r.f32()?;
                    let set = mask & (1 << i) != 0;
                    if (set && (!weapon_property_value_ok(i, *v) || !weapon_property_tier_ok(i, skill)))
                        || (!set && *v != 0.0)
                    {
                        return None;
                    }
                }
                if !weapon_loops_ok(mask, &values) {
                    return None;
                }
                let rev = r.u16()?;
                let following = r.u8()?;
                if following >= WEAPON_PROPERTY_ENTRIES {
                    return None;
                }
                r.finish(Outbound::WeaponProperties {
                    event_id,
                    weapon,
                    skill,
                    mask,
                    values,
                    rev,
                    following,
                })
            }
            _ => None,
        }
    }
}
