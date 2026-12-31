//! Weapon data: the classic slot layout plus per-weapon validation bounds for the store and `WeaponShot` gates. A ray's
//! length and the floor between two shots are product bounds that clear the legitimate maximum widely; the pace held on
//! average is the game's own (`game_fire_interval`). Clips are the standard-skill sizes; a pro akimbo clip differs only until the first frame
//! reconciles it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::protocol::{
    DAMAGE_MULTIPLIER_COUNT, DRIVEBY_FIRST_WEAPON, DRIVEBY_WEAPON_COUNT, GAME_DAMAGE_MULTIPLIER, WEAPON_PROPERTIES,
    WEAPON_PROPERTY_CLIP, WEAPON_PROPERTY_DAMAGE, WEAPON_PROPERTY_LOOPS, WEAPON_PROPERTY_RANGE, WEAPON_SKILL_POOR,
    WEAPON_SKILL_PRO, WEAPON_SKILL_STD, damage_multiplier_index, weapon_has_properties, weapon_property_tier_ok,
    weapon_property_value_ok,
};

/// The classic 13 weapon slots of a player inventory.
pub const WEAPON_SLOT_COUNT: usize = 13;

/// One stored weapon slot: the server's mirror of the client's inventory entry. `total_ammo` includes the clip, as the
/// frame's `total` does; a give replaces the slot's weapon and adds its ammo to what the slot carries
/// (`apply_give_weapon`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponSlot {
    pub weapon_type: u32,
    pub total_ammo: u32,
    pub clip_ammo: u32,
}

/// Validation bounds for one hitscan weapon (the `WeaponShot`-eligible set).
pub(crate) struct HitscanSpec {
    /// Max accepted ray length (metres). Conservative: above the longest legitimate resolved ray for the weapon (3 times
    /// its game range), well below an absurd spoofed one. Never above the global 400 m cap.
    pub range: f32,
    /// Min accepted interval between two shots. Conservative: at or below every plausible legitimate
    /// minimum (automatics keep the global 15 ms floor), so it only rejects absurd spam.
    pub min_interval: Duration,
}

impl HitscanSpec {
    /// The cadence floor with the gamemode's fire loop scale applied, never below `MIN_SHOT_INTERVAL`: a mode loop close to
    /// zero would otherwise lift the per-connection shot limit.
    pub(crate) fn scaled_interval(&self, interval_scale: f32) -> Duration {
        self.min_interval.mul_f32(interval_scale).max(MIN_SHOT_INTERVAL)
    }
}

const RIFLE_FIRE_INTERVAL: Duration = Duration::from_millis(1100);
const MINIGUN_FIRE_INTERVAL: Duration = Duration::from_millis(18);

/// The global cadence floor: no hitscan shot is accepted faster, whatever the gamemode's fire loop.
pub(crate) const MIN_SHOT_INTERVAL: Duration = Duration::from_millis(15);

/// The classic slot a weapon type lives in, `None` for a type with no infantry slot (0 unarmed, the
/// 19..=21 vehicle-weapon gap, out-of-range ids). One weapon per slot; a give into an occupied slot
/// replaces it (the recipient-side give semantics the store mirrors).
pub(crate) const fn slot_for(weapon: u32) -> Option<usize> {
    Some(match weapon {
        1 => 0,            // brass knuckles (fists share slot 0 but type 0 is "no weapon", not stored)
        2..=9 => 1,        // melee
        10..=15 => 10,     // gifts
        16..=18 => 8,      // thrown (grenade / teargas / molotov)
        22..=24 => 2,      // pistols
        25..=27 => 3,      // shotguns
        28 | 29 | 32 => 4, // sub-machine guns
        30 | 31 => 5,      // assault rifles
        33 | 34 => 6,      // rifles (country / sniper)
        35..=38 => 7,      // heavy (RPGs / flamethrower / minigun)
        39 => 8,           // satchel charges share the thrown slot
        40 => 12,          // detonator
        41..=43 => 9,      // spraycan / extinguisher / camera
        44..=46 => 11,     // goggles / parachute
        _ => return None,
    })
}

/// The name players know each weapon type by: the weapons (0 the fist), the projectiles of a weapon (19 rocket,
/// 20 heat-seeking rocket, 21 freefall bomb) and the causes of damage without a weapon that `player_damage` and
/// `player_death` report. The weapon catalog of the SDK docs shows the same names (a test compares them).
const NAMES: [(u32, &str); 52] = [
    (0, "Fist"),
    (1, "Brass Knuckles"),
    (2, "Golf Club"),
    (3, "Nite Stick"),
    (4, "Knife"),
    (5, "Baseball Bat"),
    (6, "Shovel"),
    (7, "Pool Cue"),
    (8, "Katana"),
    (9, "Chainsaw"),
    (10, "Purple Dildo"),
    (11, "Dildo"),
    (12, "Vibrator"),
    (13, "Silver Vibrator"),
    (14, "Flowers"),
    (15, "Cane"),
    (16, "Grenade"),
    (17, "Teargas"),
    (18, "Molotov Cocktail"),
    (19, "Rocket"),
    (20, "Heat-Seeking Rocket"),
    (21, "Freefall Bomb"),
    (22, "Colt 45"),
    (23, "Silenced Pistol"),
    (24, "Desert Eagle"),
    (25, "Shotgun"),
    (26, "Sawn-off Shotgun"),
    (27, "Combat Shotgun"),
    (28, "UZI"),
    (29, "MP5"),
    (30, "AK47"),
    (31, "M4"),
    (32, "TEC9"),
    (33, "Rifle"),
    (34, "Sniper Rifle"),
    (35, "Rocket Launcher"),
    (36, "Heat Seeker"),
    (37, "Flamethrower"),
    (38, "Minigun"),
    (39, "Satchel Explosives"),
    (40, "Detonator"),
    (41, "Spray Can"),
    (42, "Fire Extinguisher"),
    (43, "Camera"),
    (44, "Night Vision Goggles"),
    (45, "Thermal Goggles"),
    (46, "Parachute"),
    (49, "Rammed by Vehicle"),
    (50, "Run Over by Vehicle"),
    (51, "Explosion"),
    (53, "Drowning"),
    (54, "Fall"),
];

/// The name of weapon type `weapon`; None for a type no weapon or cause of damage has.
pub(crate) fn name(weapon: u32) -> Option<&'static str> {
    NAMES.iter().find(|&&(w, _)| w == weapon).map(|&(_, name)| name)
}

/// The weapons the game fires only from their aiming view (the sniper rifle and both rocket launchers), unless the player
/// burns.
pub(crate) fn fires_only_aimed(weapon: u32) -> bool {
    matches!(weapon, 34..=36)
}

/// Whether a slot pools ammo across the weapons that share it (native shared-ammo slots): the shotguns
/// (3), sub-machine guns (4) and assault rifles (5). Giving a different weapon into one of these carries
/// the displaced weapon's total over instead of dropping it (the game's own give semantics, ADR 0024).
pub(crate) const fn slot_shares_ammo(slot: usize) -> bool {
    matches!(slot, 3..=5)
}

/// Classic standard-skill clip size (0 = the weapon has no clip). Used only to seed the store's
/// `clip_ammo` on a give; the live value converges from the owner's `Frame`.
pub(crate) const fn clip_size_for(weapon: u32) -> u32 {
    match weapon {
        22 | 23 => 17,
        24 | 27 => 7,
        25 | 33 | 34 | 35 | 36 | 39 => 1,
        26 => 2,
        28 | 32 => 50,
        29 | 30 => 30,
        31 => 50,
        37 | 38 | 41 | 42 | 43 => 500,
        16..=18 => 1, // thrown: one in hand
        _ => 0,       // melee / gifts / goggles / parachute / detonator: no ammo
    }
}

/// Validation bounds for a hitscan weapon, `None` for a non-hitscan type (those never pass the
/// `is_hitscan_weapon` gate anyway).
pub(crate) const fn hitscan_spec(weapon: u32) -> Option<HitscanSpec> {
    let (range, interval_ms) = match weapon {
        22 => (150.0, 60),  // colt45 (akimbo taps)
        23 => (150.0, 80),  // silenced
        24 => (150.0, 100), // deagle
        25 => (150.0, 250), // shotgun
        26 => (150.0, 60),  // sawed-off (akimbo, both barrels)
        27 => (150.0, 120), // combat shotgun
        28 => (150.0, 15),  // uzi (automatic: keep the proven global bound)
        29 => (150.0, 15),  // mp5
        30 => (250.0, 15),  // ak-47
        31 => (300.0, 15),  // m4
        32 => (150.0, 15),  // tec-9
        33 => (400.0, 250), // country rifle (the longest legitimate scoped rays)
        34 => (400.0, 250), // sniper (the longest legitimate scoped rays)
        38 => (250.0, 15),  // minigun
        _ => return None,
    };
    Some(HitscanSpec {
        range,
        min_interval: Duration::from_millis(interval_ms),
    })
}

/// The game's own properties of each hitscan weapon at each skill tier, in `WeaponProperties` order (damage, range, accuracy,
/// clip, fire loop start / end / fire time, crouched fire loop start / end / fire time, move speed, anim breakout time,
/// the flags move and aim, move and fire, heavy), and the weapon skill the tier needs: the values SA DE loads from its
/// weapon data.
#[rustfmt::skip]
const GAME_PROPERTIES: [(u32, u8, [f32; WEAPON_PROPERTIES], u16); 36] = [
    (22, 0, [25.0, 30.0, 0.75, 17.0, 0.20000002, 0.554, 0.20000002, 0.20000002, 0.514, 0.20000002, 1.0, 3.3000002, 1.0, 1.0, 0.0], 0),
    (22, 1, [25.0, 35.0, 1.0, 17.0, 0.20000002, 0.494, 0.20000002, 0.20000002, 0.494, 0.20000002, 1.0, 3.3000002, 1.0, 1.0, 0.0], 40),
    (22, 2, [25.0, 35.0, 1.25, 34.0, 0.20000002, 0.594, 0.20000002, 0.20000002, 0.554, 0.20000002, 1.0, 3.3000002, 1.0, 1.0, 0.0], 999),
    (23, 0, [40.0, 30.0, 1.0, 17.0, 0.20000002, 0.654, 0.20000002, 0.20000002, 0.654, 0.20000002, 1.0, 1.3333334, 0.0, 0.0, 0.0], 0),
    (23, 1, [40.0, 35.0, 1.25, 17.0, 0.20000002, 0.594, 0.20000002, 0.20000002, 0.594, 0.20000002, 1.2, 1.3333334, 1.0, 0.0, 0.0], 500),
    (23, 2, [40.0, 35.0, 1.5, 17.0, 0.20000002, 0.554, 0.20000002, 0.20000002, 0.554, 0.20000002, 1.5, 1.3333334, 1.0, 1.0, 0.0], 999),
    (24, 0, [70.0, 30.0, 0.75, 7.0, 0.23333335, 1.1873333, 0.26666668, 0.20000002, 0.99399996, 0.23333335, 1.0, 1.3333334, 0.0, 0.0, 0.0], 0),
    (24, 1, [140.0, 35.0, 1.0, 7.0, 0.20000002, 0.99399996, 0.23333335, 0.20000002, 0.91400003, 0.23333335, 1.2, 1.3333334, 1.0, 0.0, 0.0], 200),
    (24, 2, [140.0, 35.0, 1.25, 7.0, 0.20000002, 0.91400003, 0.23333335, 0.20000002, 0.91400003, 0.23333335, 1.5, 1.3333334, 1.0, 1.0, 0.0], 999),
    (25, 0, [10.0, 40.0, 1.0, 1.0, 0.20000002, 1.314, 0.23333335, 0.20000002, 1.314, 0.23333335, 1.0, 0.9333334, 0.0, 0.0, 0.0], 0),
    (25, 1, [10.0, 40.0, 1.2, 1.0, 0.20000002, 1.254, 0.23333335, 0.20000002, 1.314, 0.23333335, 1.1, 0.6666667, 1.0, 0.0, 0.0], 200),
    (25, 2, [10.0, 40.0, 1.4, 1.0, 0.20000002, 1.254, 0.23333335, 0.20000002, 1.314, 0.23333335, 1.3, 0.8333334, 1.0, 1.0, 0.0], 999),
    (26, 0, [10.0, 30.0, 0.7, 2.0, 0.20000002, 0.494, 0.20000002, 0.20000002, 0.494, 0.20000002, 1.0, 1.0, 1.0, 1.0, 0.0], 0),
    (26, 1, [10.0, 35.0, 0.8, 2.0, 0.20000002, 0.494, 0.20000002, 0.20000002, 0.494, 0.20000002, 1.1, 1.0, 1.0, 1.0, 0.0], 200),
    (26, 2, [10.0, 35.0, 0.9, 4.0, 0.20000002, 0.494, 0.20000002, 0.20000002, 0.494, 0.20000002, 1.3, 1.0, 1.0, 1.0, 0.0], 999),
    (27, 0, [15.0, 40.0, 1.4, 7.0, 0.20000002, 0.594, 0.23333335, 0.20000002, 0.594, 0.23333335, 1.0, 1.1666667, 0.0, 0.0, 0.0], 0),
    (27, 1, [15.0, 40.0, 1.8, 7.0, 0.20000002, 0.514, 0.23333335, 0.20000002, 0.514, 0.23333335, 1.0, 1.1666667, 1.0, 0.0, 0.0], 200),
    (27, 2, [15.0, 40.0, 2.0, 7.0, 0.20000002, 0.514, 0.23333335, 0.20000002, 0.514, 0.23333335, 1.2, 1.1666667, 1.0, 1.0, 0.0], 999),
    (28, 0, [20.0, 30.0, 0.75, 50.0, 0.20000002, 0.314, 0.20000002, 0.20000002, 0.314, 0.20000002, 1.0, 3.3000002, 1.0, 0.0, 0.0], 0),
    (28, 1, [20.0, 35.0, 1.05, 50.0, 0.20000002, 0.314, 0.20000002, 0.20000002, 0.314, 0.20000002, 1.0, 3.3000002, 1.0, 1.0, 0.0], 50),
    (28, 2, [20.0, 35.0, 1.1, 100.0, 0.20000002, 0.314, 0.20000002, 0.20000002, 0.314, 0.20000002, 1.0, 3.3000002, 1.0, 1.0, 0.0], 999),
    (29, 0, [25.0, 40.0, 0.75, 30.0, 0.20000002, 0.29400003, 0.23333335, 0.20000002, 0.29400003, 0.20000002, 1.1, 1.0, 0.0, 0.0, 0.0], 0),
    (29, 1, [25.0, 45.0, 1.0, 30.0, 0.20000002, 0.29400003, 0.23333335, 0.20000002, 0.29400003, 0.20000002, 1.3, 1.0, 1.0, 0.0, 0.0], 250),
    (29, 2, [25.0, 45.0, 1.2, 30.0, 0.20000002, 0.29400003, 0.23333335, 0.20000002, 0.29400003, 0.20000002, 1.5, 1.0, 1.0, 1.0, 0.0], 999),
    (30, 0, [30.0, 70.0, 0.4, 30.0, 0.20000002, 0.314, 0.23333335, 0.20000002, 0.314, 0.23333335, 0.9, 3.3000002, 0.0, 0.0, 0.0], 0),
    (30, 1, [30.0, 70.0, 0.5, 30.0, 0.20000002, 0.314, 0.23333335, 0.20000002, 0.314, 0.23333335, 1.0, 3.3000002, 1.0, 0.0, 0.0], 200),
    (30, 2, [30.0, 70.0, 0.6, 30.0, 0.20000002, 0.314, 0.23333335, 0.20000002, 0.314, 0.23333335, 1.1, 3.3000002, 1.0, 1.0, 0.0], 999),
    (31, 0, [30.0, 90.0, 0.45, 50.0, 0.20000002, 0.314, 0.23333335, 0.20000002, 0.314, 0.23333335, 0.9, 3.3000002, 0.0, 0.0, 0.0], 0),
    (31, 1, [30.0, 90.0, 0.65, 50.0, 0.20000002, 0.314, 0.23333335, 0.20000002, 0.314, 0.23333335, 1.0, 3.3000002, 1.0, 0.0, 0.0], 200),
    (31, 2, [30.0, 90.0, 0.8, 50.0, 0.20000002, 0.314, 0.23333335, 0.20000002, 0.314, 0.23333335, 1.1, 3.3000002, 1.0, 1.0, 0.0], 999),
    (32, 0, [20.0, 30.0, 0.75, 50.0, 0.36666667, 0.48066667, 0.40000004, 0.20000002, 0.35400003, 0.23333335, 1.0, 3.3000002, 1.0, 0.0, 0.0], 0),
    (32, 1, [20.0, 35.0, 1.05, 50.0, 0.36666667, 0.48066667, 0.40000004, 0.20000002, 0.35400003, 0.23333335, 1.0, 3.3000002, 1.0, 1.0, 0.0], 50),
    (32, 2, [20.0, 35.0, 1.1, 100.0, 0.36666667, 0.48066667, 0.40000004, 0.20000002, 0.35400003, 0.23333335, 1.0, 3.3000002, 1.0, 1.0, 0.0], 999),
    (33, 1, [75.0, 100.0, 1.0, 1.0, 0.20000002, 0.554, 0.23333335, 0.20000002, 0.554, 0.23333335, 1.2, 3.3000002, 0.0, 0.0, 0.0], 300),
    (34, 1, [125.0, 100.0, 1.0, 1.0, 0.20000002, 0.554, 0.23333335, 0.20000002, 0.554, 0.23333335, 1.0, 3.3000002, 1.0, 0.0, 0.0], 300),
    (38, 1, [140.0, 75.0, 1.0, 500.0, 0.36666667, 0.38066667, 0.36666667, 0.36666667, 0.38066667, 0.36666667, 1.0, 1.1666667, 1.0, 1.0, 1.0], 0),
];

/// The name of each weapon property a gamemode sets, in `WeaponProperties` order.
pub(crate) const PROPERTY_NAMES: [&str; WEAPON_PROPERTIES] = [
    "damage",
    "range",
    "accuracy",
    "clip",
    "fire_loop_start",
    "fire_loop_end",
    "fire_time",
    "crouch_fire_loop_start",
    "crouch_fire_loop_end",
    "crouch_fire_time",
    "move_speed",
    "anim_breakout_time",
    "move_and_aim",
    "move_and_fire",
    "heavy",
];

/// The game's own properties of `weapon` at skill tier `skill`, None without such an entry (`weapon_has_properties`).
pub(crate) fn game_properties(weapon: u32, skill: u8) -> Option<[f32; WEAPON_PROPERTIES]> {
    GAME_PROPERTIES
        .iter()
        .find(|(w, s, _, _)| *w == weapon && *s == skill)
        .map(|(_, _, values, _)| *values)
}

fn required_skill(weapon: u32, skill: u8) -> u16 {
    GAME_PROPERTIES
        .iter()
        .find(|(w, s, _, _)| *w == weapon && *s == skill)
        .map_or(0, |(_, _, _, required)| *required)
}

/// The `PlayerSkills` slot whose value picks the tier of `weapon`, None for a weapon without one.
pub(crate) const fn skill_slot(weapon: u32) -> Option<usize> {
    Some(match weapon {
        22..=31 => (weapon - 22) as usize,
        32 => 6,       // the Tec-9 shares the Uzi's (machine pistol) skill
        33 | 34 => 10, // rifle
        _ => return None,
    })
}

/// The skill tier a player with weapon skill `skill` fires `weapon` at, as the game picks it: pro from the pro tier's
/// required skill, std from the std tier's, poor below; std for a weapon without tiers.
pub(crate) fn skill_tier(weapon: u32, skill: u16) -> u8 {
    if !weapon_has_properties(weapon, WEAPON_SKILL_PRO) {
        WEAPON_SKILL_STD
    } else if skill >= required_skill(weapon, WEAPON_SKILL_PRO) {
        WEAPON_SKILL_PRO
    } else if skill >= required_skill(weapon, WEAPON_SKILL_STD) {
        WEAPON_SKILL_STD
    } else {
        WEAPON_SKILL_POOR
    }
}

/// The shorter of the two fire loops of a property set (s): the fastest the weapon fires.
fn fire_loop(values: &[f32; WEAPON_PROPERTIES]) -> f32 {
    WEAPON_PROPERTY_LOOPS
        .iter()
        .map(|&start| values[start + 1] - values[start])
        .fold(f32::INFINITY, f32::min)
}

/// The time between two shots of `weapon` at skill tier `skill` as the game fires it, None for a weapon without
/// properties: one shot a fire loop, at the pro tier of a two-handed weapon one from each hand. A rifle reloads its one
/// round between shots, past its loop; the minigun fires a shot every physics step or so, past its near-zero loop.
pub(crate) fn game_fire_interval(weapon: u32, skill: u8) -> Option<Duration> {
    let values = game_properties(weapon, skill)?;
    let per_loop = if skill == WEAPON_SKILL_PRO && matches!(weapon, 22 | 26 | 28 | 32) {
        2.0
    } else {
        1.0
    };
    let interval = Duration::from_secs_f32(fire_loop(&values) / per_loop);
    Some(match weapon {
        33 | 34 => interval.max(RIFLE_FIRE_INTERVAL),
        38 => interval.max(MINIGUN_FIRE_INTERVAL),
        _ => interval,
    })
}

/// Why a weapon property was not set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum WeaponPropertyError {
    /// No properties for this weapon at this tier (`weapon_has_properties`).
    NoEntry,
    /// The value is outside the property's range (`WEAPON_PROPERTY_RANGES`).
    InvalidValue,
    /// The property is not set at this tier (`weapon_property_tier_ok`).
    WrongTier,
    /// A fire loop would end before it starts.
    LoopOrder,
}

/// The weapon properties a gamemode set, server-wide: per hitscan weapon and skill tier, the properties it set (`mask`)
/// over the game's own. Every client writes them into its weapon table; the shot checks scale with them.
#[derive(Debug, Default, Clone)]
pub(crate) struct WeaponPropertyTable {
    set: BTreeMap<(u32, u8), (u16, [f32; WEAPON_PROPERTIES])>,
}

impl WeaponPropertyTable {
    /// The shortest time between two shots of `weapon` at `skill` when the shooter cuts the fire animation short: the next
    /// one starts over and fires at its fire time. None for a weapon whose clip holds one round: its reload keeps the pace.
    pub(crate) fn cut_fire_interval(&self, weapon: u32, skill: u8) -> Option<Duration> {
        let values = self.get(weapon, skill)?;
        (values[WEAPON_PROPERTY_CLIP] > 1.0).then(|| {
            let fire_time = WEAPON_PROPERTY_LOOPS
                .iter()
                .map(|&start| values[start + 2])
                .fold(f32::INFINITY, f32::min);
            Duration::from_secs_f32(fire_time.max(0.0))
        })
    }

    /// The properties of `weapon` at `skill`: the gamemode's where set, else the game's own.
    pub(crate) fn get(&self, weapon: u32, skill: u8) -> Option<[f32; WEAPON_PROPERTIES]> {
        let game = game_properties(weapon, skill)?;
        let (mask, set) = self.entry(weapon, skill);
        Some(merged(game, mask, &set))
    }

    /// The set part of an entry as the wire carries it: the mask and the set values (0 where unset).
    pub(crate) fn entry(&self, weapon: u32, skill: u8) -> (u16, [f32; WEAPON_PROPERTIES]) {
        self.set
            .get(&(weapon, skill))
            .copied()
            .unwrap_or((0, [0.0; WEAPON_PROPERTIES]))
    }

    /// Every entry with any property set: `(weapon, skill, mask, values)`.
    pub(crate) fn set_entries(&self) -> impl Iterator<Item = (u32, u8, u16, [f32; WEAPON_PROPERTIES])> + '_ {
        self.set
            .iter()
            .map(|(&(weapon, skill), &(mask, values))| (weapon, skill, mask, values))
    }

    /// Sets property `index` of `weapon` at `skill` to `value`, or back to the game's own (None). Each fire loop must
    /// still start before it ends with the other values in force.
    pub(crate) fn set(
        &mut self,
        weapon: u32,
        skill: u8,
        index: usize,
        value: Option<f32>,
    ) -> Result<(), WeaponPropertyError> {
        let game = game_properties(weapon, skill).ok_or(WeaponPropertyError::NoEntry)?;
        if index >= WEAPON_PROPERTIES || value.is_some_and(|v| !weapon_property_value_ok(index, v)) {
            return Err(WeaponPropertyError::InvalidValue);
        }
        if !weapon_property_tier_ok(index, skill) {
            return Err(WeaponPropertyError::WrongTier);
        }
        let (mut mask, mut values) = self.entry(weapon, skill);
        mask = match value {
            Some(_) => mask | 1 << index,
            None => mask & !(1 << index),
        };
        values[index] = value.unwrap_or(0.0);
        let effective = merged(game, mask, &values);
        if WEAPON_PROPERTY_LOOPS
            .iter()
            .any(|&start| effective[start] >= effective[start + 1])
        {
            return Err(WeaponPropertyError::LoopOrder);
        }
        if mask == 0 {
            self.set.remove(&(weapon, skill));
        } else {
            self.set.insert((weapon, skill), (mask, values));
        }
        Ok(())
    }

    /// The longest ray a range the gamemode set gives a shooter (3 times the range), 0 with none set.
    pub(crate) fn longest_mode_ray(&self) -> f32 {
        self.set
            .values()
            .filter(|(mask, _)| mask & 1 << WEAPON_PROPERTY_RANGE != 0)
            .map(|(_, values)| values[WEAPON_PROPERTY_RANGE] * 3.0)
            .fold(0.0, f32::max)
    }

    /// How much the gamemode lengthened the rays of `weapon` at `skill` against the game's own (1 when unset or for a
    /// weapon without properties): the server's ray bound scales by it.
    pub(crate) fn range_scale(&self, weapon: u32, skill: u8) -> f32 {
        const SNIPER: u32 = 34;
        let scale = match (self.get(weapon, skill), game_properties(weapon, skill)) {
            (Some(now), Some(game)) => now[WEAPON_PROPERTY_RANGE] / game[WEAPON_PROPERTY_RANGE],
            _ => 1.0,
        };
        // A scoped sniper shot does not take its length from the range, so a shorter range never tightens the bound.
        if weapon == SNIPER { scale.max(1.0) } else { scale }
    }

    /// How much the gamemode slowed the fire of `weapon` at `skill` against the game's own (by its shorter fire loop; 1
    /// when unset): the server's cadence floor scales by it.
    pub(crate) fn interval_scale(&self, weapon: u32, skill: u8) -> f32 {
        match (self.get(weapon, skill), game_properties(weapon, skill)) {
            (Some(now), Some(game)) => fire_loop(&now) / fire_loop(&game),
            _ => 1.0,
        }
    }

    /// The clip of `weapon` at `skill`: the gamemode's or the game's own for a weapon with properties, else the standard
    /// clip (`clip_size_for`).
    pub(crate) fn clip(&self, weapon: u32, skill: u8) -> u32 {
        // Clip values are whole numbers within 1..=1000 (`weapon_property_value_ok`).
        self.get(weapon, skill)
            .map_or(clip_size_for(weapon), |v| v[WEAPON_PROPERTY_CLIP] as u32)
    }
}

/// `game` with the properties `mask` names taken from `set`.
fn merged(mut game: [f32; WEAPON_PROPERTIES], mask: u16, set: &[f32; WEAPON_PROPERTIES]) -> [f32; WEAPON_PROPERTIES] {
    for (i, v) in game.iter_mut().enumerate() {
        if mask & (1 << i) != 0 {
            *v = set[i];
        }
    }
    game
}

// What a hit on a player keeps of its damage in the game's response to it.
const PLAYER_DAMAGE_SHARE: f32 = 0.33;
// Taken off every floor: the loss the client works out from its own floats may come a hair under the game's.
pub(crate) const FLOOR_MARGIN: f32 = 0.01;
// The weakest blow: the weakest move of the standard combo, which every melee weapon, fist and gun-butt falls back to
// while its own animations stream, at the weakest strength the game scales a blow by (no fat, no muscle); the game
// truncates the blow to a whole number.
const WEAKEST_MOVE: f32 = 5.0;
const WEAKEST_STRENGTH: f32 = 0.822_368_4;
/// The least a credited melee hit (any melee weapon, fists or a gun-butt) takes off a player.
pub(crate) const MELEE_DAMAGE_FLOOR: f32 =
    (WEAKEST_MOVE * WEAKEST_STRENGTH) as i32 as f32 * PLAYER_DAMAGE_SHARE - FLOOR_MARGIN;
/// The weapon id a Predator's gun hits with; it deals a fixed damage, not the weapon table's.
const PREDATOR_GUN_WEAPON: u32 = 52;
const PREDATOR_GUN_DAMAGE: f32 = 15.0;

/// The least a credited bullet of `damage` takes off a player: one bullet, or one pellet of a shotgun.
pub(crate) fn bullet_damage_floor(damage: f32) -> f32 {
    (damage * PLAYER_DAMAGE_SHARE - FLOOR_MARGIN).max(0.0)
}

/// The most a bullet of `damage` takes off a player-ped such as an actor: one bullet, or one pellet of a shotgun.
pub(crate) fn bullet_loss_cap(damage: f32) -> f32 {
    damage * PLAYER_DAMAGE_SHARE + FLOOR_MARGIN
}

/// The most one blow of `weapon` takes off a player-ped such as an actor, from an attacker of fighting style `style`:
/// the strongest move of the combos the blow can come from, at the strongest strength the game scales a blow by. Fists,
/// knuckles and gun butts strike in the attacker's style; every weapon falls back to the standard combo while its own
/// animations stream.
pub(crate) fn blow_loss_cap(weapon: u32, style: u8) -> f32 {
    // The strongest move of each combo of `melee.dat`, from the standard combo 4 on.
    const COMBO_MAX_MOVE: [f32; 13] = [
        25.0, 25.0, 25.0, 200.0, 25.0, 25.0, 25.0, 25.0, 100.0, 25.0, 25.0, 20.0, 10.0,
    ];
    const STANDARD_COMBO: usize = 4;
    const STRONGEST_BLOW: f32 = 2.0;
    let combo = match weapon {
        2 | 3 | 5..=7 => 8,
        4 | 11 | 13 => 9,
        8 | 15 => 11,
        9 => 12,
        10 | 12 => 13,
        14 => 14,
        _ => usize::from(style),
    };
    let strongest = |combo: usize| {
        combo
            .checked_sub(STANDARD_COMBO)
            .and_then(|i| COMBO_MAX_MOVE.get(i))
            .copied()
            .unwrap_or(0.0)
    };
    strongest(combo).max(strongest(STANDARD_COMBO)) * STRONGEST_BLOW * PLAYER_DAMAGE_SHARE + FLOOR_MARGIN
}

/// The damage of a bullet a vehicle's gun `weapon` fires with the properties `table`: a vehicle fires at the standard
/// tier.
pub(crate) fn vehicle_gun_damage(weapon: u32, table: &WeaponPropertyTable) -> f32 {
    if weapon == PREDATOR_GUN_WEAPON {
        return PREDATOR_GUN_DAMAGE;
    }
    table
        .get(weapon, WEAPON_SKILL_STD)
        .map_or(0.0, |values| values[WEAPON_PROPERTY_DAMAGE])
}

/// Whether `weapon` is allowed by a set of disallowed weapons (bit per weapon id).
pub(crate) const fn allowed_by(disallowed: u64, weapon: u32) -> bool {
    weapon >= u64::BITS || disallowed & (1 << weapon) == 0
}

/// How long after its client acked a damage multiplier table a hit's floor still takes the lowest value the client may
/// have dealt it at: the client applies a table on receipt, and a hit taken before that reaches the server within this.
pub(crate) const DAMAGE_MULTIPLIER_ACK_GRACE: Duration = Duration::from_secs(2);

/// The gamemode's multiplier of the damage a player takes from each class of `DAMAGE_MULTIPLIER_WEAPONS`; the victim's
/// client applies it to the game's damage before the hit lands. See docs/protocol/combat.md §DamageMultipliers.
#[derive(Debug, Clone)]
pub(crate) struct DamageMultiplierTable {
    values: [f32; DAMAGE_MULTIPLIER_COUNT],
}

impl Default for DamageMultiplierTable {
    fn default() -> Self {
        Self {
            values: [GAME_DAMAGE_MULTIPLIER; DAMAGE_MULTIPLIER_COUNT],
        }
    }
}

impl DamageMultiplierTable {
    /// Every class's multiplier in wire order.
    pub(crate) fn values(&self) -> [f32; DAMAGE_MULTIPLIER_COUNT] {
        self.values
    }

    /// Whether any class is off the game's own damage.
    pub(crate) fn any_set(&self) -> bool {
        self.values.iter().any(|&m| m != GAME_DAMAGE_MULTIPLIER)
    }

    /// The multiplier of damage class `weapon`, None for a weapon without one.
    pub(crate) fn get(&self, weapon: u32) -> Option<f32> {
        damage_multiplier_index(weapon).map(|i| self.values[i])
    }

    /// Sets the multiplier of damage class `weapon` (validated by the caller): whether it changed, None for a weapon
    /// without one.
    pub(crate) fn set(&mut self, weapon: u32, value: f32) -> Option<bool> {
        let i = damage_multiplier_index(weapon)?;
        let changed = self.values[i] != value;
        self.values[i] = value;
        Some(changed)
    }
}

/// One connection's delivery of the damage multipliers: until its client surely applies the newest table sent to it, a
/// hit may have been dealt at any table sent since the last settled one, or at the one it had before.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DamageMultiplierDelivery {
    pending: Option<PendingMultipliers>,
}

#[derive(Debug, Clone, Copy)]
struct PendingMultipliers {
    event: u32,
    // Per class, the lowest multiplier the client may still deal a hit at.
    lowest: [f32; DAMAGE_MULTIPLIER_COUNT],
    acked: Option<Instant>,
}

impl PendingMultipliers {
    fn live(&self, now: Instant) -> bool {
        self.acked
            .is_none_or(|t| now.saturating_duration_since(t) < DAMAGE_MULTIPLIER_ACK_GRACE)
    }
}

impl DamageMultiplierDelivery {
    /// Notes table event `event` sent at `now` to a client that had `before` (the table sent last, or the game's own on a
    /// fresh connection).
    pub(crate) fn sent(&mut self, event: u32, before: [f32; DAMAGE_MULTIPLIER_COUNT], now: Instant) {
        let mut lowest = before;
        if let Some(p) = self.pending.filter(|p| p.live(now)) {
            for (low, prev) in lowest.iter_mut().zip(p.lowest) {
                *low = low.min(prev);
            }
        }
        self.pending = Some(PendingMultipliers {
            event,
            lowest,
            acked: None,
        });
    }

    /// Notes when the client acked the newest table: `DAMAGE_MULTIPLIER_ACK_GRACE` runs from there. One never acked stalls
    /// the lane, which drops the connection.
    pub(crate) fn note_acks(&mut self, acked: impl Fn(u32) -> bool, now: Instant) {
        if let Some(p) = self.pending.as_mut().filter(|p| p.acked.is_none() && acked(p.event)) {
            p.acked = Some(now);
        }
    }

    /// What the floor of a hit of damage class `weapon` on this client, credited at `now`, is scaled by: the class's
    /// multiplier in `current`, or a lower one the client may still apply; 1 for a weapon without one.
    pub(crate) fn floor_scale(&self, current: &DamageMultiplierTable, weapon: u32, now: Instant) -> f32 {
        let Some(i) = damage_multiplier_index(weapon) else {
            return GAME_DAMAGE_MULTIPLIER;
        };
        match self.pending.filter(|p| p.live(now)) {
            Some(p) => current.values[i].min(p.lowest[i]),
            None => current.values[i],
        }
    }
}

/// The weapons a driver fires from its seat: the sub-machine guns (Uzi, MP5, Tec-9).
pub(crate) const fn is_driver_driveby_weapon(weapon: u32) -> bool {
    matches!(weapon, 28 | 29 | 32)
}

/// The index of a drive-by weapon in the drive-by interval table, `None` for any other type.
pub(crate) fn driveby_index(weapon: u32) -> Option<usize> {
    let i = usize::try_from(weapon.checked_sub(DRIVEBY_FIRST_WEAPON)?).ok()?;
    (i < DRIVEBY_WEAPON_COUNT).then_some(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_weapon_type_has_one_name() {
        assert!(NAMES.windows(2).all(|w| w[0].0 < w[1].0), "ascending, each type once");
        assert!(NAMES.iter().all(|(_, name)| !name.is_empty()));
    }

    #[test]
    fn a_damage_multiplier_floor_takes_the_lowest_value_until_the_client_surely_has_the_table() {
        let t0 = Instant::now();
        let mut table = DamageMultiplierTable::default();
        let mut delivery = DamageMultiplierDelivery::default();
        assert_eq!(delivery.floor_scale(&table, 8, t0), 1.0);
        assert_eq!(
            delivery.floor_scale(&table, 24, t0),
            1.0,
            "a weapon without a multiplier"
        );
        assert_eq!(table.set(24, 2.0), None);
        assert_eq!(table.set(8, 1.0), Some(false), "unchanged");
        assert!(!table.any_set());
        // 1 -> 0.5 -> 3, both tables unacked: the floor takes 0.5 however long the lane holds them.
        let before = table.values();
        assert_eq!(table.set(8, 0.5), Some(true));
        delivery.sent(1, before, t0);
        let before = table.values();
        assert_eq!(table.set(8, 3.0), Some(true));
        delivery.sent(2, before, t0);
        let late = t0 + Duration::from_secs(14);
        assert_eq!(delivery.floor_scale(&table, 8, late), 0.5);
        // Acking the first table settles nothing: the newest is still on its way.
        delivery.note_acks(|e| e == 1, late);
        assert_eq!(delivery.floor_scale(&table, 8, late + DAMAGE_MULTIPLIER_ACK_GRACE), 0.5);
        // The newest acked: the grace for hits dealt before it, then the current value.
        delivery.note_acks(|e| e <= 2, late);
        assert_eq!(
            delivery.floor_scale(&table, 8, late + DAMAGE_MULTIPLIER_ACK_GRACE / 2),
            0.5
        );
        let settled = late + DAMAGE_MULTIPLIER_ACK_GRACE;
        assert_eq!(delivery.floor_scale(&table, 8, settled), 3.0);
        // A table sent after the last settled one remembers only what that client had.
        let before = table.values();
        table.set(8, 4.0);
        delivery.sent(3, before, settled);
        assert_eq!(delivery.floor_scale(&table, 8, settled), 3.0);
        assert!(table.any_set());
    }
    use crate::protocol::{is_hitscan_weapon, is_valid_weapon_type};

    #[test]
    fn driveby_table_covers_the_passenger_weapons() {
        for w in 0..=64u32 {
            assert_eq!(
                driveby_index(w).is_some(),
                (22..=33).contains(&w),
                "drive-by index of weapon {w}"
            );
        }
    }

    #[test]
    fn every_grantable_weapon_has_a_slot() {
        // The store mirrors the native inventory, so every id the facade can grant must map to a slot;
        // the ungrantable set (0, 19..=21, out-of-range) must not.
        for w in 0..=64u32 {
            assert_eq!(
                slot_for(w).is_some(),
                is_valid_weapon_type(w),
                "slot/grantable mismatch for weapon {w}"
            );
            if let Some(s) = slot_for(w) {
                assert!(s < WEAPON_SLOT_COUNT, "slot out of range for weapon {w}");
            }
        }
    }

    #[test]
    fn the_game_properties_cover_every_entry_and_are_settable() {
        use crate::protocol::{WEAPON_SKILL_POOR, weapon_property_value_ok};
        for w in 0..=64u32 {
            for skill in [WEAPON_SKILL_POOR, WEAPON_SKILL_STD, WEAPON_SKILL_PRO] {
                let game = game_properties(w, skill);
                assert_eq!(
                    game.is_some(),
                    weapon_has_properties(w, skill),
                    "entry of weapon {w} at {skill}"
                );
                let Some(game) = game else { continue };
                for (i, v) in game.iter().enumerate() {
                    assert!(
                        weapon_property_value_ok(i, *v),
                        "game value {i} of weapon {w} at {skill} out of range"
                    );
                }
                assert!(fire_loop(&game) > 0.0, "fire loop of weapon {w} at {skill}");
            }
        }
        // The standard clip agrees with the store's seed.
        for w in [22u32, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 38] {
            assert_eq!(
                game_properties(w, WEAPON_SKILL_STD).unwrap()[WEAPON_PROPERTY_CLIP] as u32,
                clip_size_for(w)
            );
        }
    }

    #[test]
    fn the_skill_tier_follows_the_game_thresholds() {
        use crate::protocol::WEAPON_SKILL_POOR;
        // Pistol: std from 40, pro from 999; the Tec-9 shares the Uzi's skill slot; the rifles have no tiers.
        assert_eq!(skill_tier(22, 39), WEAPON_SKILL_POOR);
        assert_eq!(skill_tier(22, 40), WEAPON_SKILL_STD);
        assert_eq!(skill_tier(22, 998), WEAPON_SKILL_STD);
        assert_eq!(skill_tier(22, 999), WEAPON_SKILL_PRO);
        assert_eq!(skill_tier(34, 0), WEAPON_SKILL_STD);
        assert_eq!(skill_slot(32), skill_slot(28));
        assert_eq!(skill_slot(33), Some(10));
        assert_eq!(skill_slot(38), None);
    }

    #[test]
    fn the_property_table_sets_over_the_game_values() {
        let mut t = WeaponPropertyTable::default();
        assert_eq!(t.get(24, WEAPON_SKILL_STD), game_properties(24, WEAPON_SKILL_STD));
        assert_eq!(t.set(24, WEAPON_SKILL_STD, WEAPON_PROPERTY_RANGE, Some(70.0)), Ok(()));
        assert_eq!(t.get(24, WEAPON_SKILL_STD).unwrap()[WEAPON_PROPERTY_RANGE], 70.0);
        assert!((t.range_scale(24, WEAPON_SKILL_STD) - 2.0).abs() < 1e-6);
        assert_eq!(
            t.range_scale(24, WEAPON_SKILL_PRO),
            1.0,
            "another tier keeps the game's own"
        );
        assert_eq!(t.entry(24, WEAPON_SKILL_STD).0, 1 << WEAPON_PROPERTY_RANGE);
        // A loop end before its start is refused and changes nothing.
        assert_eq!(
            t.set(24, WEAPON_SKILL_STD, 5, Some(0.1)),
            Err(WeaponPropertyError::LoopOrder)
        );
        assert_eq!(t.entry(24, WEAPON_SKILL_STD).0, 1 << WEAPON_PROPERTY_RANGE);
        assert_eq!(
            t.set(24, WEAPON_SKILL_STD, 0, Some(0.5)),
            Err(WeaponPropertyError::InvalidValue)
        );
        assert_eq!(
            t.set(16, WEAPON_SKILL_STD, 0, Some(10.0)),
            Err(WeaponPropertyError::NoEntry)
        );
        // A flag takes 0 or 1; heavy only at the std tier, where the game reads it.
        use crate::protocol::WEAPON_PROPERTY_HEAVY;
        const MOVE_AND_FIRE: usize = 13;
        assert_eq!(game_properties(24, WEAPON_SKILL_STD).unwrap()[MOVE_AND_FIRE], 0.0);
        assert_eq!(t.set(24, WEAPON_SKILL_STD, MOVE_AND_FIRE, Some(1.0)), Ok(()));
        assert_eq!(t.get(24, WEAPON_SKILL_STD).unwrap()[MOVE_AND_FIRE], 1.0);
        assert_eq!(t.set(24, WEAPON_SKILL_STD, MOVE_AND_FIRE, None), Ok(()));
        assert_eq!(
            t.set(24, WEAPON_SKILL_STD, MOVE_AND_FIRE, Some(0.5)),
            Err(WeaponPropertyError::InvalidValue)
        );
        assert_eq!(
            t.set(24, WEAPON_SKILL_PRO, WEAPON_PROPERTY_HEAVY, Some(1.0)),
            Err(WeaponPropertyError::WrongTier)
        );
        assert_eq!(t.set(24, WEAPON_SKILL_STD, WEAPON_PROPERTY_HEAVY, Some(1.0)), Ok(()));
        assert_eq!(t.set(24, WEAPON_SKILL_STD, WEAPON_PROPERTY_HEAVY, None), Ok(()));
        // The anim breakout time takes seconds, fractions included, up to 5.
        const ANIM_BREAKOUT_TIME: usize = 11;
        assert_eq!(PROPERTY_NAMES[ANIM_BREAKOUT_TIME], "anim_breakout_time");
        assert_eq!(
            game_properties(24, WEAPON_SKILL_STD).unwrap()[ANIM_BREAKOUT_TIME],
            1.3333334
        );
        // The game loads it as whole frames times f32 1/30: a literal one f32 step off would differ from the client's.
        for (weapon, skill, values, _) in GAME_PROPERTIES {
            let breakout = values[ANIM_BREAKOUT_TIME];
            let frames = (breakout * 30.0).round();
            assert_eq!(breakout, frames * (1.0f32 / 30.0), "weapon {weapon} skill {skill}");
        }
        assert_eq!(t.set(24, WEAPON_SKILL_STD, ANIM_BREAKOUT_TIME, Some(0.25)), Ok(()));
        assert_eq!(t.get(24, WEAPON_SKILL_STD).unwrap()[ANIM_BREAKOUT_TIME], 0.25);
        assert_eq!(
            t.set(24, WEAPON_SKILL_STD, ANIM_BREAKOUT_TIME, Some(5.5)),
            Err(WeaponPropertyError::InvalidValue)
        );
        assert_eq!(t.set(24, WEAPON_SKILL_STD, ANIM_BREAKOUT_TIME, None), Ok(()));
        // Both loops twice as long: the cadence floor doubles.
        let game = game_properties(24, WEAPON_SKILL_STD).unwrap();
        for start in WEAPON_PROPERTY_LOOPS {
            let end = game[start] + 2.0 * (game[start + 1] - game[start]);
            assert_eq!(t.set(24, WEAPON_SKILL_STD, start + 1, Some(end)), Ok(()));
        }
        assert!((t.interval_scale(24, WEAPON_SKILL_STD) - 2.0).abs() < 1e-3);
        // The clip seeds the store at the player's tier.
        assert_eq!(t.clip(22, WEAPON_SKILL_PRO), 34);
        assert_eq!(t.clip(16, WEAPON_SKILL_STD), 1);
        // Unset everything: the entry goes.
        for i in 0..WEAPON_PROPERTIES {
            assert_eq!(t.set(24, WEAPON_SKILL_STD, i, None), Ok(()));
        }
        assert_eq!(t.set_entries().count(), 0);
        assert!(allowed_by(0, 24) && !allowed_by(1 << 24, 24) && allowed_by(u64::MAX, 64));
    }

    #[test]
    fn the_fire_interval_is_what_the_game_was_measured_firing() {
        let ms = |w, skill| game_fire_interval(w, skill).unwrap().as_secs_f32() * 1000.0;
        // Measured in game at the pro tier: every shot at or past this.
        for (weapon, tier, fired) in [
            (23, WEAPON_SKILL_PRO, 356.0),
            (24, WEAPON_SKILL_PRO, 718.0),
            (25, WEAPON_SKILL_PRO, 1056.0),
            (26, WEAPON_SKILL_PRO, 150.0),
            (27, WEAPON_SKILL_PRO, 318.0),
            (28, WEAPON_SKILL_PRO, 56.0),
            (29, WEAPON_SKILL_PRO, 100.0),
            (30, WEAPON_SKILL_PRO, 113.0),
            (31, WEAPON_SKILL_PRO, 118.0),
            (32, WEAPON_SKILL_PRO, 56.0),
            (33, WEAPON_SKILL_STD, 1100.0),
            (34, WEAPON_SKILL_STD, 1100.0),
            (38, WEAPON_SKILL_STD, 18.0),
        ] {
            assert!(
                ms(weapon, tier) <= fired + 1.0,
                "weapon {weapon}: {} ms",
                ms(weapon, tier)
            );
        }
    }

    #[test]
    fn no_floor_is_above_what_the_game_takes_off_a_player() {
        // The game keeps 0.33 of a bullet's whole damage; the client's own subtraction may come a hair short of it.
        for (weapon, skill, values, _) in GAME_PROPERTIES {
            let native = values[WEAPON_PROPERTY_DAMAGE] * PLAYER_DAMAGE_SHARE;
            let floor = bullet_damage_floor(values[WEAPON_PROPERTY_DAMAGE]);
            assert!(
                floor < native && floor > native - 0.02,
                "weapon {weapon} at {skill}: {floor} of {native}"
            );
        }
        // Measured in game: a pro deagle 46.2, a shotgun pellet 3.3, a SPAS pellet 4.95, the weakest blows 1.32.
        assert!((bullet_damage_floor(140.0) - 46.19).abs() < 1e-3);
        assert!((bullet_damage_floor(10.0) - 3.29).abs() < 1e-3);
        assert!((bullet_damage_floor(15.0) - 4.94).abs() < 1e-3);
        const { assert!(MELEE_DAMAGE_FLOOR > 1.3 && MELEE_DAMAGE_FLOOR < 1.32) };
        assert_eq!(bullet_damage_floor(0.0), 0.0);
    }

    #[test]
    fn a_vehicle_gun_fires_at_the_standard_tier_and_the_predator_its_own() {
        let mut t = WeaponPropertyTable::default();
        assert_eq!(vehicle_gun_damage(38, &t), 140.0);
        assert_eq!(vehicle_gun_damage(31, &t), 30.0);
        assert_eq!(vehicle_gun_damage(PREDATOR_GUN_WEAPON, &t), PREDATOR_GUN_DAMAGE);
        assert_eq!(t.set(31, WEAPON_SKILL_STD, WEAPON_PROPERTY_DAMAGE, Some(60.0)), Ok(()));
        assert_eq!(t.set(31, WEAPON_SKILL_PRO, WEAPON_PROPERTY_DAMAGE, Some(5.0)), Ok(()));
        assert_eq!(vehicle_gun_damage(31, &t), 60.0, "the standard tier's");
    }

    #[test]
    fn every_hitscan_weapon_has_a_spec() {
        // The shot gates index the spec for exactly the hitscan set — a hitscan weapon without bounds
        // would panic-or-skip validation; a non-hitscan one never reaches it.
        for w in 0..=64u32 {
            assert_eq!(
                hitscan_spec(w).is_some(),
                is_hitscan_weapon(w),
                "spec/hitscan mismatch for weapon {w}"
            );
        }
        // A shooter's ray is 3 times the game range: a shorter bound would drop its shots, hits included.
        for (weapon, _, values, _) in GAME_PROPERTIES {
            let ray = values[WEAPON_PROPERTY_RANGE] * 3.0;
            assert!(
                hitscan_spec(weapon).unwrap().range >= ray,
                "weapon {weapon} rays {ray} m"
            );
        }
        // Conservative-bounds sanity: nothing past the global limits.
        for w in [22u32, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 38] {
            let spec = hitscan_spec(w).unwrap();
            assert!(spec.range <= 400.0, "range above the global cap ({w})");
            assert!(
                spec.min_interval >= MIN_SHOT_INTERVAL,
                "cadence looser than the proven global bound ({w})"
            );
        }
    }
}
