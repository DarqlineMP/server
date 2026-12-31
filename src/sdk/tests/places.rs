use super::*;
use crate::protocol::Frame;

// Where the queries look from; whole meters, so the distances below are exact.
const CENTER: [f32; 3] = [100.0, 200.0, 10.0];
// `CENTER` as a query point.
const POINT: [f64; 3] = [100.0, 200.0, 10.0];
const MAIN: WorldScope = WorldScope {
    virtual_world: 0,
    interior: 0,
    instance: 0,
};

// Spawns player `n` at `pos` in `interior` with its first frame there, then moves it to virtual world `world`.
fn place(s: &mut Session, n: u16, pos: [f32; 3], interior: i32, world: u32) -> PlayerId {
    let a = addr(n);
    let id = connect(s, a).id;
    let at = SpawnPoint {
        pos,
        heading: 0.0,
        interior,
    };
    s.api().spawn_player(id, at, 9, 1).expect("arm spawn");
    s.handle(Inbound::RequestSpawn, a);
    let frame = Frame {
        pos,
        ..Default::default()
    };
    s.handle(Inbound::PlayerSync { seq: 1, frame }, a);
    if world != 0 {
        s.api().set_virtual_world(id, world).expect("connected");
    }
    id
}

fn vehicle(s: &mut Session, pos: [f32; 3], scope: WorldScope) -> VehicleId {
    s.api()
        .add_vehicle_scoped(vehicle_at(pos), scope)
        .expect("valid vehicle")
        .0
}

fn players(s: &mut Session, radius: f64, scope: NearScope) -> Result<Vec<PlayerId>, ApiError> {
    s.api().players_near(POINT, radius, scope)
}

#[test]
fn players_near_a_point_are_the_spawned_ones_of_the_scope_within_the_radius_nearest_first() {
    let mut s = session();
    let at_edge = place(&mut s, 1, [140.0, 200.0, 10.0], 0, 0);
    let near = place(&mut s, 2, [103.0, 204.0, 10.0], 0, 0);
    let here = place(&mut s, 3, CENTER, 0, 0);
    let above = place(&mut s, 4, [100.0, 200.0, 50.5], 0, 0);
    let other_world = place(&mut s, 5, [101.0, 200.0, 10.0], 0, 7);
    let other_interior = place(&mut s, 6, [101.0, 200.0, 10.0], 3, 0);
    let waiting = connect(&mut s, addr(7)).id;

    assert_eq!(
        players(&mut s, 40.0, NearScope::Given(MAIN)),
        Ok(vec![here, near, at_edge]),
        "the radius is included; the height counts; the other world, the other interior and the waiting player stay out"
    );
    assert_eq!(players(&mut s, 39.99, NearScope::Given(MAIN)), Ok(vec![here, near]));
    assert_eq!(
        players(&mut s, 40.5, NearScope::Given(MAIN)),
        Ok(vec![here, near, at_edge, above])
    );
    let world_7 = WorldScope {
        virtual_world: 7,
        interior: 0,
        instance: 0,
    };
    assert_eq!(players(&mut s, 40.0, NearScope::Given(world_7)), Ok(vec![other_world]));
    assert_eq!(
        players(&mut s, 40.0, NearScope::Of(WorldEntity::Player(other_interior))),
        Ok(vec![other_interior])
    );
    assert_eq!(
        players(&mut s, 40.0, NearScope::Of(WorldEntity::Player(waiting))),
        Err(ApiError::PlayerNotSpawned(waiting)),
        "a player before its first spawn is in no world"
    );

    s.closed(addr(2));
    assert_eq!(players(&mut s, 40.0, NearScope::Given(MAIN)), Ok(vec![here, at_edge]));
    assert_eq!(
        players(&mut s, 40.0, NearScope::Of(WorldEntity::Player(near))),
        Err(ApiError::PlayerNotFound(near))
    );
}

#[test]
fn the_radius_edge_holds_without_f32_rounding_and_at_any_magnitude() {
    let mut s = session();
    let at_edge = place(&mut s, 1, [140.0, 200.0, 10.0], 0, 0);
    let origin = place(&mut s, 2, [0.0, 0.0, 0.0], 0, 0);
    let api = s.api();
    let near = |point: [f64; 3], radius: f64| api.players_near(point, radius, NearScope::Given(MAIN));

    assert_eq!(near(POINT, 40.0), Ok(vec![at_edge]));
    assert_eq!(near(POINT, 39.999_999), Ok(vec![]), "39.999999 as f32 is 40");
    let off_axis = [100.0, 200.0 + 2f64.powi(-21), 10.0];
    assert_eq!(
        api.distance_to_point(WorldEntity::Player(at_edge), off_axis),
        Ok(40.0),
        "the root rounds down to the radius"
    );
    assert_eq!(
        near(off_axis, 40.0),
        Ok(vec![]),
        "while the squared distance is past it"
    );
    assert_eq!(near(POINT, -40.0), Ok(vec![]));
    assert_eq!(near([0.0; 3], 0.0), Ok(vec![origin]));
    assert_eq!(
        near([1e-200, 0.0, 0.0], 0.0),
        Ok(vec![]),
        "a square would underflow to 0"
    );
    assert_eq!(near([1e200, 0.0, 0.0], 1e199), Ok(vec![]), "a square would overflow");
    assert_eq!(near([1e200, 0.0, 0.0], 1e201), Ok(vec![at_edge, origin]));
}

#[test]
fn vehicles_near_a_point_are_those_of_the_scope_within_the_radius_nearest_first() {
    let mut s = session();
    let at_edge = vehicle(&mut s, [100.0, 240.0, 10.0], MAIN);
    let near = vehicle(&mut s, [130.0, 200.0, 10.0], MAIN);
    let here = vehicle(&mut s, CENTER, MAIN);
    let other_world = vehicle(
        &mut s,
        CENTER,
        WorldScope {
            virtual_world: 7,
            interior: 0,
            instance: 0,
        },
    );
    let inside = place(&mut s, 1, [101.0, 200.0, 10.0], 3, 0);
    let other_interior = vehicle(
        &mut s,
        CENTER,
        WorldScope {
            virtual_world: 0,
            interior: 3,
            instance: 0,
        },
    );

    let mut api = s.api();
    assert_eq!(
        api.vehicles_near(POINT, 40.0, NearScope::Given(MAIN)),
        Ok(vec![here, near, at_edge])
    );
    assert_eq!(
        api.vehicles_near(POINT, 39.99, NearScope::Given(MAIN)),
        Ok(vec![here, near])
    );
    assert_eq!(
        api.vehicles_near(POINT, 40.0, NearScope::Of(WorldEntity::Vehicle(other_world))),
        Ok(vec![other_world])
    );
    assert_eq!(
        api.vehicles_near(POINT, 40.0, NearScope::Of(WorldEntity::Player(inside))),
        Ok(vec![other_interior])
    );

    api.remove_vehicle(near).expect("exists");
    assert_eq!(
        api.vehicles_near(POINT, 40.0, NearScope::Given(MAIN)),
        Ok(vec![here, at_edge])
    );
    assert_eq!(
        api.vehicles_near(POINT, 40.0, NearScope::Of(WorldEntity::Vehicle(near))),
        Err(ApiError::VehicleNotFound(near))
    );
}

#[test]
fn a_distance_joins_entities_of_one_scope_and_reaches_a_point_from_any() {
    let mut s = session();
    let here = place(&mut s, 1, CENTER, 0, 0);
    let near = place(&mut s, 2, [103.0, 204.0, 10.0], 0, 0);
    let other_world = place(&mut s, 3, [101.0, 200.0, 10.0], 0, 7);
    let other_interior = place(&mut s, 4, [101.0, 200.0, 10.0], 3, 0);
    let waiting = connect(&mut s, addr(5)).id;
    let car = vehicle(&mut s, [130.0, 200.0, 10.0], MAIN);
    let (here, near, car) = (
        WorldEntity::Player(here),
        WorldEntity::Player(near),
        WorldEntity::Vehicle(car),
    );

    let api = s.api();
    assert_eq!(api.distance_between(here, near), Ok(5.0));
    assert_eq!(api.distance_between(car, here), Ok(30.0));
    assert_eq!(
        api.distance_to_point(WorldEntity::Player(other_world), POINT),
        Ok(1.0),
        "a point belongs to no world"
    );
    let apart = api.distance_between(here, WorldEntity::Player(other_world));
    assert_eq!(
        apart,
        Err(ApiError::EntitiesApart(here, WorldEntity::Player(other_world)))
    );
    assert_eq!(
        apart.unwrap_err().to_string(),
        "player id 0 and player id 2 are in different virtual worlds or interiors"
    );
    assert_eq!(
        api.distance_between(car, WorldEntity::Player(other_interior)),
        Err(ApiError::EntitiesApart(car, WorldEntity::Player(other_interior)))
    );
    assert_eq!(
        api.distance_between(car, WorldEntity::Player(waiting)),
        Err(ApiError::PlayerNotSpawned(waiting))
    );
    assert_eq!(
        api.distance_to_point(WorldEntity::Player(waiting), POINT),
        Err(ApiError::PlayerNotSpawned(waiting))
    );
    let gone = WorldEntity::Vehicle(VehicleId(99));
    assert_eq!(
        api.distance_to_point(gone, POINT),
        Err(ApiError::VehicleNotFound(VehicleId(99)))
    );
}
