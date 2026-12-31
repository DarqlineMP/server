//! A player is shown the nearest vehicles and pickups up to what the game's pools hold, the vehicles it sits in first.

use super::super::streaming::{fill_pickup_grid, fill_vehicle_grid, shown_pickups, shown_vehicles};
use super::super::*;
use crate::grid::Grid;

const INFERNUS: u16 = 411;

#[test]
fn a_player_is_shown_the_nearest_vehicles_up_to_the_pool_and_its_own_first() {
    let mut r = Roster::new(Instant::now());
    let car = |x: f32| VehicleSpec {
        model: INFERNUS,
        pos: [x, 0.0, 3.0],
        heading: 0.0,
        colors: [1, 1],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    // One more than a client holds within the stream distance, the farthest last.
    let near: Vec<u32> = (0..=1000)
        .map(|i| r.add_vehicle(car(i as f32 * 0.1), WorldScope::default()).0)
        .collect();
    let (own, _) = r.add_vehicle(car(3000.0), WorldScope::default());
    let me = 7;
    r.vehicles.set_occupant(own, 0, Some(me), r.now);
    let mut grid = Grid::new(250.0);
    fill_vehicle_grid(&mut grid, &r.vehicles);
    let mut candidates = Vec::new();

    let shown = shown_vehicles(
        &r.vehicles,
        &grid,
        me,
        WorldScope::default(),
        [0.0, 0.0, 3.0],
        None,
        &mut candidates,
    );
    assert_eq!(shown.ids.len(), 1000);
    let order: Vec<u32> = shown.order.iter().map(|&i| r.vehicles[i].id).collect();
    assert_eq!(order[0], own, "its own shows first");
    assert_eq!(order[1..], near[..999], "then the nearest first");
    assert!(shown.contains(&own), "the vehicle it sits in, however far");
    assert!(shown.contains(&near[0]));
    assert!(
        !shown.contains(&near[999]) && !shown.contains(&near[1000]),
        "the farthest wait"
    );

    let elsewhere = WorldScope {
        virtual_world: 1,
        interior: 0,
        instance: 0,
    };
    assert_eq!(
        shown_vehicles(
            &r.vehicles,
            &grid,
            me,
            elsewhere,
            [0.0, 0.0, 3.0],
            None,
            &mut candidates
        )
        .ids,
        [own].into(),
        "only its own in another world"
    );
}

#[test]
fn a_player_is_shown_the_nearest_pickups_up_to_the_pickup_array() {
    let mut r = Roster::new(Instant::now());
    let ids: Vec<u32> = (0..=620)
        .map(|i| {
            let spec = PickupSpec {
                model: 1240,
                pos: [i as f32 * 0.1, 0.0, 3.0],
                ..Default::default()
            };
            r.add_pickup_scoped(spec, WorldScope::default()).0
        })
        .collect();
    let mut grid = Grid::new(250.0);
    fill_pickup_grid(&mut grid, &r.pickups);
    let shown = shown_pickups(
        &r.pickups,
        &grid,
        0,
        WorldScope::default(),
        [0.0, 0.0, 3.0],
        &mut Vec::new(),
    );
    assert_eq!(shown.len(), 620);
    assert_eq!(shown[0].1.0, ids[0], "nearest first");
    assert!(shown.iter().all(|(_, (id, _))| *id != ids[620]), "the farthest waits");
}
