//! Per-model vehicle data the server needs to validate vehicle requests.

use std::time::Duration;

use crate::weapons;

/// Marks a model the server does not spawn: train carriages, which come with their engine.
const NO: u8 = u8::MAX;
/// Marks a trailer: spawned, but it has no seats at all (not even a driver's).
const TR: u8 = u8::MAX - 1;

/// Passenger seats (excluding the driver) per vehicle model `400..=611`, measured on the target game build.
/// Indexed by `model - 400`.
const PASSENGER_SEATS: [u8; 212] = [
    3, 1, 1, 1, 3, 3, 0, 1, 1, 3, // 400
    1, 1, 1, 3, 1, 1, 3, 1, 3, 1, // 410
    3, 3, 1, 1, 1, 0, 3, 3, 3, 1, // 420
    0, 8, 0, 1, 1, TR, 1, 8, 3, 1, // 430
    3, 0, 1, 1, 1, 3, 0, 1, 0, 5, // 440
    TR, 1, 0, 0, 0, 1, 1, 1, 3, 3, // 450
    1, 1, 1, 1, 1, 1, 3, 3, 1, 1, // 460
    3, 1, 0, 0, 1, 1, 0, 1, 1, 3, // 470
    1, 0, 3, 2, 0, 0, 0, 3, 1, 1, // 480
    3, 1, 3, 0, 1, 1, 1, 3, 3, 1, // 490
    1, 1, 1, 1, 1, 1, 1, 3, 1, 0, // 500
    0, 1, 0, 0, 1, 1, 3, 1, 1, 0, // 510
    0, 1, 1, 1, 1, 1, 1, 1, 1, 3, // 520
    0, 0, 0, 1, 1, 1, 1, 5, 5, 0, // 530
    3, 1, 1, 1, 1, 1, 3, 3, 1, 1, // 540
    3, 3, 1, 0, 1, 1, 1, 1, 1, 1, // 550
    3, 3, 1, 1, 0, 1, 3, 3, 0, NO, // 560
    NO, 0, 0, 1, 0, 1, 1, 1, 1, 3, // 570
    3, 1, 3, 0, TR, 3, 1, 1, 1, 1, // 580
    NO, TR, 1, 1, 1, 0, 3, 3, 3, 1, // 590
    1, 1, 1, 1, 3, 1, TR, TR, TR, 3, // 600
    TR, TR, // 610
];

fn seat_entry(model: u16) -> Option<u8> {
    let idx = usize::from(model.checked_sub(400)?);
    PASSENGER_SEATS.get(idx).copied().filter(|&n| n != NO)
}

/// Whether the server spawns `model`: a vehicle model other than a train carriage.
pub(crate) fn is_spawnable(model: u16) -> bool {
    seat_entry(model).is_some()
}

/// Seats of a spawnable vehicle model, the driver's included: none for a trailer, an RC model (driven remotely) and a
/// non-vehicle. A train's seats are its engine's (the driver and its passengers) followed by `TRAIN_CARRIAGE_SEATS`
/// passenger seats per carriage, in train order.
pub(crate) fn seat_count(model: u16) -> usize {
    if is_rc(model) {
        return 0;
    }
    match seat_entry(model) {
        Some(TR) | None => 0,
        Some(passengers) => usize::from(passengers) + 1 + train_carriages(model) * TRAIN_CARRIAGE_SEATS,
    }
}

/// Passenger seats of each carriage of a train.
pub(crate) const TRAIN_CARRIAGE_SEATS: usize = 5;

/// Carriages a train engine pulls: three for the freight and passenger engines, none for the tram and any other model.
pub(crate) fn train_carriages(model: u16) -> usize {
    match model {
        537 | 538 => 3,
        _ => 0,
    }
}

/// The carriage (0 = the engine) whose seat is server seat `seat` of `model`: 0 for the engine's seats and any other
/// vehicle, the last carriage for a seat past the train's.
pub(crate) fn train_carriage_of_seat(model: u16, seat: u8) -> usize {
    let carriages = train_carriages(model);
    let engine_seats = seat_count(model) - carriages * TRAIN_CARRIAGE_SEATS;
    usize::from(seat)
        .checked_sub(engine_seats)
        .map_or(0, |s| (s / TRAIN_CARRIAGE_SEATS + 1).min(carriages))
}

/// Trailers: towed only, never driven.
pub(crate) fn is_trailer(model: u16) -> bool {
    seat_entry(model) == Some(TR)
}

/// Train engines: the freight (537) and passenger (538) engines, each spawned with three carriages, and the tram (449).
pub(crate) fn is_train(model: u16) -> bool {
    matches!(model, 449 | 537 | 538)
}

/// Motorbikes and bicycles.
pub(crate) fn is_bike(model: u16) -> bool {
    matches!(
        model,
        448 | 461 | 462 | 463 | 468 | 481 | 509 | 510 | 521 | 522 | 523 | 581 | 586
    )
}

/// Whether `model` is a bicycle: its rider pedals.
pub(crate) fn is_bicycle(model: u16) -> bool {
    matches!(model, 481 | 509 | 510)
}

/// Spawnable models of the car class (aircraft and the quad bike included): only they take part in a tow link, bikes,
/// boats and trains have none.
pub(crate) fn has_tow_link(model: u16) -> bool {
    is_spawnable(model) && !is_bike(model) && !is_boat(model) && !is_train(model)
}

const TOW_TRUCK: u16 = 525;
const TRACTOR: u16 = 531;
const FARM_TRAILER: u16 = 610;

/// Whether the game itself hitches `trailer` to `tractor` when they meet: the tow truck and the farm tractor take any
/// car that is not a trailer (the tractor also its farm trailer), the semi trucks any trailer, the utility van its
/// trailer, the baggage tug the baggage trailers and the stairs, a baggage trailer the next trailer.
pub(crate) fn tows(tractor: u16, trailer: u16) -> bool {
    let car = has_tow_link(trailer) && !is_trailer(trailer);
    match tractor {
        TOW_TRUCK => car,
        TRACTOR => car || trailer == FARM_TRAILER,
        403 | 514 | 515 | 606 | 607 => is_trailer(trailer),
        552 => trailer == 611,
        485 | 583 => matches!(trailer, 606..=608),
        _ => false,
    }
}

/// The small remote-controlled models (RC Bandit, Baron, Raider, Goblin, Tiger, Cam): a player drives one from where
/// the body stands, nobody sits in it.
pub(crate) fn is_rc(model: u16) -> bool {
    matches!(model, 441 | 464 | 465 | 501 | 564 | 594)
}

/// Planes and helicopters: the classes whose crash blows them up at once, without burning first.
pub(crate) fn is_aircraft(model: u16) -> bool {
    matches!(
        model,
        417 | 425
            | 447
            | 460
            | 464
            | 465
            | 469
            | 476
            | 487
            | 488
            | 497
            | 501
            | 511
            | 512
            | 513
            | 519
            | 520
            | 539
            | 548
            | 553
            | 563
            | 577
            | 592
            | 593
    )
}

/// Boats.
pub(crate) fn is_boat(model: u16) -> bool {
    matches!(model, 430 | 446 | 452 | 453 | 454 | 472 | 473 | 484 | 493 | 595)
}

/// Helicopters, the RC Raider and Goblin among them: the class whose winch the game runs.
pub(crate) fn is_helicopter(model: u16) -> bool {
    matches!(model, 417 | 425 | 447 | 465 | 469 | 487 | 488 | 497 | 501 | 548 | 563)
}

/// The police Maverick: the one helicopter whose pilot switches a searchlight.
pub(crate) const POLICE_MAVERICK: u16 = 497;

const QUAD: u16 = 471;
const DINGHY: u16 = 473;
const VORTEX: u16 = 539;

/// Whether a winch picks up `model`: the small magnet only the RC Tiger, the magnet a car, a monster truck or a
/// motorbike, and of the other classes only the Dinghy and the Vortex (the quad, bicycles, trailers, trains, other boats
/// and aircraft never).
pub(crate) fn liftable(model: u16, small_magnet: bool) -> bool {
    if small_magnet {
        return model == RC_TIGER;
    }
    let bicycle = matches!(model, 481 | 509 | 510);
    match model {
        DINGHY | VORTEX => true,
        _ => {
            is_spawnable(model)
                && !is_trailer(model)
                && !is_train(model)
                && !is_boat(model)
                && !is_aircraft(model)
                && !bicycle
                && model != QUAD
        }
    }
}

pub(crate) const RHINO: u16 = 432;
pub(crate) const RC_TIGER: u16 = 564;
pub(crate) const FIRETRUCK: u16 = 407;
pub(crate) const SWAT_VAN: u16 = 601;

/// The weapon a driver fires from the vehicle itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VehicleWeapon {
    /// Hitscan guns: the damage weapon id of a hit and the rays of one volley.
    Guns { weapon: u32, rays: u8 },
    /// The Rhino cannon: one aim ray, an explosion where it hits.
    Cannon,
}

/// A vehicle weapon and the bounds of a `VehicleShot` volley. Like `weapons::HitscanSpec`, sanity bounds, not game
/// values: the interval is half the game's, the range clears the longest legitimate ray.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VehicleWeaponSpec {
    pub weapon: VehicleWeapon,
    pub min_interval: Duration,
    pub range: f32,
}

impl VehicleWeaponSpec {
    /// The rays one volley carries.
    pub(crate) fn rays(&self) -> u8 {
        match self.weapon {
            VehicleWeapon::Guns { rays, .. } => rays,
            VehicleWeapon::Cannon => 1,
        }
    }
}

// Rays that end at the aim range of the weapon (the Predator's guns, the cannon), lengthened by the auto-aim's tilt.
const VEHICLE_AIM_RANGE: f32 = 90.0;

/// The weapon of a vehicle model its driver fires: the guns of the Hunter (minigun 38), Sea Sparrow and Rustler (M4
/// 31; the Rustler fires two at once), the Predator's pair (their hit is 52, the drive-by sub-machine gun), the Rhino
/// cannon; driven remotely, the RC Baron's gun (M4) and the RC Tiger's minigun (with its detonation off).
pub(crate) fn vehicle_weapon(model: u16) -> Option<VehicleWeaponSpec> {
    let gun_range = |weapon| weapons::hitscan_spec(weapon).map_or(0.0, |s| s.range);
    let (weapon, game_interval_ms, range) = match model {
        425 => (VehicleWeapon::Guns { weapon: 38, rays: 1 }, 60, gun_range(38)),
        447 | 464 => (VehicleWeapon::Guns { weapon: 31, rays: 1 }, 40, gun_range(31)),
        RC_TIGER => (VehicleWeapon::Guns { weapon: 38, rays: 1 }, 60, gun_range(38)),
        476 => (VehicleWeapon::Guns { weapon: 31, rays: 2 }, 80, gun_range(31)),
        430 => (VehicleWeapon::Guns { weapon: 52, rays: 2 }, 150, VEHICLE_AIM_RANGE),
        RHINO => (VehicleWeapon::Cannon, 800, VEHICLE_AIM_RANGE),
        _ => return None,
    };
    Some(VehicleWeaponSpec {
        weapon,
        min_interval: Duration::from_millis(game_interval_ms / 2),
        range,
    })
}

/// The tow truck's and farm tractor's boom: the game also moves it on a hitch made on its controller's copy, with
/// nobody at the wheel.
pub(crate) fn has_boom(model: u16) -> bool {
    matches!(model, TOW_TRUCK | TRACTOR)
}

/// How fast the game moves a part that carries collision, units per second: down (toward 0) and up. The Forklift lowers
/// its fork twice as fast as any part moves otherwise. None for a part without collision.
pub(crate) fn part_speed(model: u16) -> Option<(f32, f32)> {
    match model {
        530 => Some((1000.0, 500.0)),
        406 | 443 | 486 | 592 => Some((500.0, 500.0)),
        _ => None,
    }
}

/// Models with a turret the driver aims: the Rhino and the water cannons.
pub(crate) fn has_turret(model: u16) -> bool {
    matches!(model, RHINO | FIRETRUCK | SWAT_VAN)
}

/// Models with a water cannon.
pub(crate) fn has_water_cannon(model: u16) -> bool {
    matches!(model, FIRETRUCK | SWAT_VAN)
}

/// Models whose siren the driver switches with the horn: the Firetruck, Ambulance and Mr Whoopee, and the law
/// enforcement cars and motorbike (not the Rhino, nor the Predator boat, whose siren the game keeps silent).
pub(crate) fn has_siren(model: u16) -> bool {
    matches!(model, 407 | 416 | 423 | 427 | 433 | 490 | 523 | 528 | 596..=599 | 601)
}

/// Models a siren can be given to: the cars and bikes, and the Vortex. The game keeps a siren silent on boats, planes and
/// helicopters, trains, trailers and RC models, and their driver cannot switch one.
pub(crate) fn siren_capable(model: u16) -> bool {
    is_spawnable(model)
        && !is_boat(model)
        && !is_train(model)
        && !is_trailer(model)
        && !is_rc(model)
        && (!is_aircraft(model) || model == VORTEX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seat_table_covers_known_models() {
        assert_eq!(seat_count(400), 4); // landstalker
        assert_eq!(seat_count(411), 2); // infernus
        assert_eq!(seat_count(431), 9); // bus
        assert_eq!(seat_count(425), 1); // hunter
        assert!(is_spawnable(449) && is_train(449) && seat_count(449) == 6); // tram
        // The engine's six seats, then five per carriage.
        assert!(is_train(537) && is_train(538) && seat_count(537) == 21 && seat_count(538) == 21);
        let carriages: Vec<usize> = [0, 5, 6, 10, 11, 20]
            .map(|seat| train_carriage_of_seat(538, seat))
            .into();
        assert_eq!(carriages, [0, 0, 1, 1, 2, 3]);
        assert!(train_carriage_of_seat(449, 5) == 0 && train_carriage_of_seat(400, 3) == 0);
        assert!(!is_spawnable(569) && !is_spawnable(570) && !is_spawnable(590)); // carriages
        assert!(!is_train(400) && !is_train(570));
        assert!(is_spawnable(435) && is_trailer(435) && seat_count(435) == 0); // trailer
        assert!(!is_trailer(403));
        assert!(!is_spawnable(399) && !is_spawnable(612));
    }

    #[test]
    fn a_models_own_siren_is_one_it_can_have() {
        for model in 400..612 {
            assert!(!has_siren(model) || siren_capable(model), "model {model}");
        }
        assert!(siren_capable(457) && siren_capable(539) && siren_capable(510));
        assert!(!siren_capable(430) && !siren_capable(497) && !siren_capable(538) && !siren_capable(594));
    }

    #[test]
    fn tow_pairs_follow_the_game() {
        assert!(
            tows(525, 400) && tows(525, 425),
            "the tow truck takes any car, an aircraft too"
        );
        assert!(
            !tows(525, 435) && !tows(525, 522) && !tows(525, 446),
            "no trailer, bike or boat"
        );
        assert!(tows(531, 610) && tows(531, 400) && !tows(531, 435));
        assert!(tows(403, 435) && tows(514, 584) && tows(515, 450) && !tows(403, 400));
        assert!(tows(552, 611) && !tows(552, 435));
        assert!(tows(485, 606) && tows(606, 607) && tows(583, 608) && !tows(485, 435));
        assert!(!tows(591, 435), "a trailer tows only as a baggage trailer");
        assert!(!tows(400, 435), "a plain car hitches nothing by itself");
        assert!(has_tow_link(471) && !has_tow_link(522) && !has_tow_link(453) && !has_tow_link(537));
        assert!(!tows(525, 449), "the tow truck takes no train");
    }

    #[test]
    fn weapon_table_covers_the_armed_models() {
        let guns = |model| vehicle_weapon(model).map(|s| (s.weapon, s.rays()));
        assert_eq!(guns(425), Some((VehicleWeapon::Guns { weapon: 38, rays: 1 }, 1))); // hunter
        assert_eq!(guns(447), Some((VehicleWeapon::Guns { weapon: 31, rays: 1 }, 1))); // sea sparrow
        assert_eq!(guns(476), Some((VehicleWeapon::Guns { weapon: 31, rays: 2 }, 2))); // rustler
        assert_eq!(guns(430), Some((VehicleWeapon::Guns { weapon: 52, rays: 2 }, 2))); // predator
        assert_eq!(guns(RHINO), Some((VehicleWeapon::Cannon, 1)));
        assert_eq!(guns(520), None, "the hydra fires only ordnance");
        assert_eq!(guns(464), Some((VehicleWeapon::Guns { weapon: 31, rays: 1 }, 1))); // rc baron
        assert_eq!(guns(564), Some((VehicleWeapon::Guns { weapon: 38, rays: 1 }, 1))); // rc tiger
        assert_eq!(guns(441), None, "the rc bandit only blows up");
        assert!(vehicle_weapon(425).unwrap().range > 0.0);
        assert!(has_turret(FIRETRUCK) && has_water_cannon(SWAT_VAN) && !has_water_cannon(RHINO));
    }
}
