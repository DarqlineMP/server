//! A vehicle's dirt level: the server's from creation, the same on every copy.

use super::*;
use crate::protocol::MAX_VEHICLE_DIRT;
use crate::sdk::VehicleId;
use crate::vehicles::VehicleSpec;

const MULE: u16 = 414;
const SULTAN: u16 = 560;

fn mule(s: &mut Session, dirt: Option<u8>) -> Result<(VehicleId, Vec<Send>), ApiError> {
    let pos = s.api().spawn_point().pos;
    s.api().add_vehicle(VehicleSpec {
        model: MULE,
        pos,
        heading: 0.0,
        colors: [1, 1],
        clockwise: true,
        variant: None,
        dirt,
        damage_proof: false,
    })
}

// The dirt of the show of `vehicle` that `to` gets in `sends`.
fn shown_dirt(sends: &[Send], to: SocketAddr, vehicle: VehicleId) -> Option<u8> {
    sends
        .iter()
        .filter(|x| x.to.contains(&to))
        .find_map(|x| match x.packet {
            Outbound::VehicleSync {
                vehicle_id,
                active: true,
                dirt,
                ..
            } if vehicle_id == vehicle.0 => Some(dirt),
            _ => None,
        })
}

#[test]
fn a_new_vehicle_shows_one_dirt_level_to_everyone_a_late_one_too() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (van, sends) = mule(&mut s, None).expect("a Mule");
    let dirt = s.api().vehicle(van).expect("van").dirt;
    assert_eq!(shown_dirt(&sends, addr(1), van), Some(dirt));
    assert_eq!(shown_dirt(&sends, addr(2), van), Some(dirt));

    let sends = s.client_hello(&crate::test_support::hello_of(nm_at(addr(3))), addr(3));
    assert_eq!(shown_dirt(&sends, addr(3), van), Some(dirt));
}

#[test]
fn a_random_dirt_level_is_one_the_game_gives_a_new_vehicle() {
    let mut s = session();
    for _ in 0..64 {
        let (van, _) = mule(&mut s, None).expect("a Mule");
        let dirt = s.api().vehicle(van).expect("van").dirt;
        assert!(dirt < MAX_VEHICLE_DIRT, "{dirt}");
        s.api().remove_vehicle(van).expect("gone");
    }
}

#[test]
fn the_gamemode_gives_a_dirt_level_within_the_levels() {
    let mut s = session();
    assert_eq!(
        mule(&mut s, Some(MAX_VEHICLE_DIRT + 1)).map(|_| ()),
        Err(ApiError::InvalidVehicleDirt(MAX_VEHICLE_DIRT + 1))
    );
    let (van, _) = mule(&mut s, Some(MAX_VEHICLE_DIRT)).expect("the dirtiest");
    assert_eq!(s.api().vehicle(van).expect("van").dirt, MAX_VEHICLE_DIRT);
}

#[test]
fn a_set_dirt_level_reaches_every_copy_and_outlives_a_respawn_and_a_model_change() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (van, _) = mule(&mut s, Some(3)).expect("a Mule");
    s.tick();

    let sends = s.api().set_vehicle_dirt(van, 12).expect("dirtier");
    let mut to: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleDirt { vehicle_id, dirt, .. } if vehicle_id == van.0 => Some((x.to[0], dirt)),
            _ => None,
        })
        .collect();
    to.sort_by_key(|t| t.0);
    assert_eq!(to, vec![(addr(1), 12), (addr(2), 12)]);
    assert!(s.api().set_vehicle_dirt(van, 12).expect("the same").is_empty());

    let sends = s.api().respawn_vehicle(van).expect("respawn");
    assert_eq!(shown_dirt(&sends, addr(2), van), Some(12));
    let sends = s.api().set_vehicle_model(van, SULTAN).expect("another model");
    assert_eq!(shown_dirt(&sends, addr(1), van), Some(12));
    assert_eq!(s.api().vehicle(van).expect("van").dirt, 12);

    enter(&mut s, addr(1), 1, van.0, 0);
    explode(&mut s, addr(1), 2, van.0, 1); // the respawn's life
    assert_eq!(
        s.api().set_vehicle_dirt(van, 0).map(|_| ()),
        Err(ApiError::VehicleWrecked(van))
    );
}
