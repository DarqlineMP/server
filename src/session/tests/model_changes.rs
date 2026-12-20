//! A vehicle's model changed in place (ADR 0105): what stays, what resets, who gets out and what every copy is told.

use super::*;
use crate::protocol::{OCCUPANCY_EXIT, TUNING_UNSET};
use crate::sdk::{HandlingProfile, VehicleDamage, VehicleId, Winch};

// A vehicle of `model` at the default spawn, streamed to every joined player.
fn vehicle_of_model(s: &mut Session, model: u16) -> VehicleId {
    let pos = s.api().spawn_point().pos;
    let (id, _) = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model,
            pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle");
    s.tick();
    id
}

// Where in `sends` each recipient got the show of `vid` with `model`, by recipient.
fn shows_of(sends: &[Send], vid: u32, model: u16) -> Vec<(SocketAddr, usize)> {
    let mut shows: Vec<_> = sends
        .iter()
        .enumerate()
        .filter(|(_, x)| {
            matches!(x.packet, Outbound::VehicleSync { vehicle_id, active: true, model: m, .. }
                if vehicle_id == vid && m == model)
        })
        .map(|(i, x)| (x.to[0], i))
        .collect();
    shows.sort_by_key(|(a, _)| a.port());
    shows
}

const SULTAN: u16 = 560;
const ELEGY: u16 = 562;
const NRG: u16 = 522;

#[test]
fn a_new_model_keeps_the_vehicle_and_its_seats_it_has_and_every_copy_shows_it_anew() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let car = vehicle_of_model(&mut s, SULTAN);
    s.api().put_player_in_vehicle(PlayerId(0), car, 0).expect("driver");
    s.api()
        .put_player_in_vehicle(PlayerId(1), car, 3)
        .expect("rear passenger");
    s.api().set_vehicle_colors(car, [6, 126]).expect("colors");
    s.api().set_vehicle_health(car, 700.0).expect("health");
    s.api().add_vehicle_component(car, 1010).expect("nitro fits a Sultan");
    s.api().set_vehicle_paintjob(car, Some(1)).expect("a Sultan paintjob");
    let damage = VehicleDamage {
        wheels: [1, 0, 0, 0],
        ..VehicleDamage::default()
    };
    s.api().set_vehicle_damage(car, damage).expect("damage");
    s.tick();

    let sends = s.api().set_vehicle_model(car, NRG).expect("a bike");
    let shows = shows_of(&sends, car.0, NRG);
    assert_eq!(
        shows.iter().map(|(a, _)| *a).collect::<Vec<_>>(),
        vec![addr(1), addr(2)]
    );
    assert!(
        sends
            .iter()
            .all(|x| !matches!(x.packet, Outbound::VehicleSync { active: true, epoch, .. } if epoch != 0)),
        "the same life"
    );
    // The passenger of a seat the bike lacks gets out before the show; the driver stays.
    let exit = sends
        .iter()
        .position(|x| {
            matches!(
                x.packet,
                Outbound::VehicleOccupancy {
                    player_id: 1,
                    seat: 3,
                    kind: OCCUPANCY_EXIT,
                    ..
                }
            ) && x.to[0] == addr(2)
        })
        .expect("the rear passenger gets out");
    assert!(exit < shows[1].1);
    assert_eq!(s.api().player_vehicle(PlayerId(0)), Some((car, 0)));
    assert_eq!(s.api().player_vehicle(PlayerId(1)), None);
    // The tuning follows each show, without the part the bike does not take or the paintjob.
    for (to, at) in &shows {
        let tuning = sends[at + 1..]
            .iter()
            .find_map(|x| match x.packet {
                Outbound::VehicleTuning {
                    vehicle_id,
                    components,
                    paintjob,
                    ..
                } if vehicle_id == car.0 && x.to[0] == *to => Some((components, paintjob)),
                _ => None,
            })
            .expect("tuning after the show");
        assert_eq!(tuning, ([0; crate::protocol::VEHICLE_COMPONENT_SLOTS], TUNING_UNSET));
    }
    let v = s.api().vehicle(car).expect("same id");
    assert_eq!(v.model, NRG);
    assert_eq!(v.colors, [6, 126]);
    assert_eq!(v.health, 700.0);
    assert_eq!(v.paintjob, None);
    assert_eq!(v.nitro, 0);
    assert_eq!(
        v.damage,
        VehicleDamage::default(),
        "a bike lays out its damage otherwise"
    );

    assert!(s.api().set_vehicle_model(car, NRG).expect("no change").is_empty());
}

#[test]
fn a_model_of_the_same_kind_keeps_its_damage_and_the_parts_that_fit() {
    let mut s = session();
    join(&mut s, addr(1));
    let car = vehicle_of_model(&mut s, SULTAN);
    s.api().add_vehicle_component(car, 1010).expect("nitro");
    let damage = VehicleDamage {
        doors: [2, 0, 0, 0, 0, 0],
        ..VehicleDamage::default()
    };
    s.api().set_vehicle_damage(car, damage).expect("damage");
    s.api().set_vehicle_model(car, ELEGY).expect("another car");
    let v = s.api().vehicle(car).expect("car");
    assert_eq!(v.damage, damage);
    assert_eq!(v.components[crate::vehicle_tuning::NITRO_KIND], 1010);
    assert!(v.nitro > 0);
}

#[test]
fn the_new_models_handling_profile_takes_over_and_reaches_every_copy() {
    let mut s = session();
    join(&mut s, addr(1));
    let car = vehicle_of_model(&mut s, SULTAN);
    let mut profile: HandlingProfile = Default::default();
    profile[crate::sdk::vehicle_handling_property("mass").expect("mass")] = Some(2500.0);
    s.api()
        .set_model_handling(SULTAN, profile, crate::sdk::HandlingOwner(1))
        .expect("profile");
    s.tick();
    let sends = s.api().set_vehicle_model(car, ELEGY).expect("another car");
    let handling = sends
        .iter()
        .find_map(|x| match x.packet {
            Outbound::VehicleHandling { vehicle_id, mask, .. } if vehicle_id == car.0 => Some(mask),
            _ => None,
        })
        .expect("the handling follows the show, the game's own included");
    assert_eq!(handling, 0, "the Elegy has no profile");
}

#[test]
fn trains_wrecks_and_models_no_vehicle_has_are_refused() {
    let mut s = session();
    join(&mut s, addr(1));
    let car = vehicle_of_model(&mut s, SULTAN);
    let train = vehicle_of_model(&mut s, 538);
    for model in [399, 612, 569] {
        assert_eq!(
            s.api().set_vehicle_model(car, model).map(|_| ()),
            Err(ApiError::InvalidVehicleModel(model))
        );
    }
    assert_eq!(
        s.api().set_vehicle_model(car, 537).map(|_| ()),
        Err(ApiError::VehicleTrainModel(car))
    );
    assert_eq!(
        s.api().set_vehicle_model(train, SULTAN).map(|_| ()),
        Err(ApiError::VehicleTrainModel(train))
    );
    assert_eq!(
        s.api().set_vehicle_model(VehicleId(999), SULTAN).map(|_| ()),
        Err(ApiError::VehicleNotFound(VehicleId(999)))
    );
    assert_eq!(s.api().vehicle(car).expect("car").model, SULTAN);

    // A wreck only respawns.
    enter(&mut s, addr(1), 1, car.0, 0);
    explode(&mut s, addr(1), 2, car.0, 0);
    assert_eq!(
        s.api().set_vehicle_model(car, ELEGY).map(|_| ()),
        Err(ApiError::VehicleWrecked(car))
    );
}

#[test]
fn links_the_new_model_cannot_keep_end() {
    let mut s = session();
    join(&mut s, addr(1));
    let truck = vehicle_of_model(&mut s, 403);
    let trailer = vehicle_of_model(&mut s, 435);
    s.api().attach_trailer(trailer, truck).expect("a semi tows a trailer");
    let heli = vehicle_of_model(&mut s, 487);
    s.api().set_vehicle_winch(heli, Some(Winch::Magnet)).expect("a winch");

    // Another semi keeps the trailer; a car does not tow one.
    s.api().set_vehicle_model(truck, 514).expect("another semi");
    assert_eq!(s.api().vehicle(trailer).expect("trailer").tractor, Some(truck));
    let sends = s.api().set_vehicle_model(truck, SULTAN).expect("a car");
    assert!(sends.iter().any(
        |x| matches!(x.packet, Outbound::VehicleTrailer { trailer_id, tractor: None, .. }
        if trailer_id == trailer.0)
    ));
    assert_eq!(s.api().vehicle(trailer).expect("trailer").tractor, None);

    // A winch stays on a helicopter and comes off anything else.
    s.api().set_vehicle_model(heli, 417).expect("another helicopter");
    assert_eq!(s.api().vehicle(heli).expect("heli").winch, Some(Winch::Magnet));
    s.api().set_vehicle_model(heli, 511).expect("a plane");
    assert_eq!(s.api().vehicle(heli).expect("plane").winch, None);
}
