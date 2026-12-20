use super::*;

const DELAY: u32 = 60;

// Moves the step time on by `secs`, a second and a tick at a time, with the player's link kept alive; returns the
// vehicles the core respawned meanwhile.
fn wait(s: &mut Session, secs: u64) -> Vec<VehicleId> {
    for _ in 0..secs {
        s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        s.advance(Duration::from_secs(1));
        s.tick();
    }
    s.tick();
    drain!(s, VehicleRespawn)
}

// A player (id 0) at the spawn and an Infernus there with the test's respawn delay.
fn idle_car(s: &mut Session) -> VehicleId {
    join(s, addr(1));
    let car = VehicleId(infernus_at_spawn(s));
    s.api().set_vehicle_respawn_delay(car, DELAY).expect("delay");
    car
}

fn ride(s: &mut Session, car: VehicleId) {
    s.api().put_player_in_vehicle(PlayerId(0), car, 0).expect("seat");
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
}

#[test]
fn an_abandoned_vehicle_respawns_after_its_delay_and_an_untouched_one_never() {
    let mut s = session();
    let car = idle_car(&mut s);
    let spawn = s.api().spawn_point().pos;

    // Nobody has used it: a respawn would change nothing, so no count runs.
    assert_eq!(s.api().vehicle(car).unwrap().respawn_in, None);
    assert!(wait(&mut s, u64::from(DELAY) * 3).is_empty());

    // Driven off and left: the count runs from the exit.
    s.api().put_player_in_vehicle(PlayerId(0), car, 0).expect("seat");
    assert_eq!(s.api().vehicle(car).unwrap().respawn_in, None, "no count while in use");
    let away = [spawn[0] + 30.0, spawn[1], spawn[2]];
    s.api().set_vehicle_position(car, away).expect("move");
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    assert_eq!(
        s.api().vehicle(car).unwrap().respawn_in,
        Some(Duration::from_secs(u64::from(DELAY)))
    );
    assert!(wait(&mut s, u64::from(DELAY) - 1).is_empty());
    assert_eq!(s.api().vehicle(car).unwrap().respawn_in, Some(Duration::from_secs(1)));
    assert_eq!(wait(&mut s, 1), vec![car]);
    let view = s.api().vehicle(car).unwrap();
    assert_eq!(view.pos, spawn);
    assert_eq!(view.respawn_in, None, "the new life is untouched");
    assert_eq!(view.respawn_delay, DELAY, "the delay outlives the respawn");
    assert!(wait(&mut s, u64::from(DELAY) * 3).is_empty());
}

#[test]
fn getting_in_stops_the_count_and_leaving_starts_it_over() {
    let mut s = session();
    let car = idle_car(&mut s);
    ride(&mut s, car);
    assert!(wait(&mut s, 50).is_empty());

    // A passenger counts as a user like a driver does.
    s.api().put_player_in_vehicle(PlayerId(0), car, 1).expect("passenger");
    assert!(wait(&mut s, u64::from(DELAY) * 2).is_empty());
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    assert!(wait(&mut s, u64::from(DELAY) - 1).is_empty());
    assert_eq!(wait(&mut s, 1), vec![car]);
}

#[test]
fn a_respawn_goes_to_the_respawn_point_set_last() {
    let mut s = session();
    let car = idle_car(&mut s);
    let spawn = s.api().spawn_point().pos;
    let point = [spawn[0] + 50.0, spawn[1] - 20.0, spawn[2]];

    s.api().set_vehicle_respawn_point(car, point, 180.0).expect("point");
    let view = s.api().vehicle(car).unwrap();
    assert_eq!(
        (view.pos, view.respawn_pos, view.respawn_heading),
        (spawn, point, 180.0)
    );

    ride(&mut s, car);
    assert_eq!(wait(&mut s, u64::from(DELAY)), vec![car]);
    let view = s.api().vehicle(car).unwrap();
    assert_eq!((view.pos, view.heading), (point, 180.0));

    // So does one the gamemode asks for.
    let other = [spawn[0] - 40.0, spawn[1], spawn[2]];
    s.api().set_vehicle_respawn_point(car, other, 90.0).expect("point");
    s.api().respawn_vehicle(car).expect("respawn");
    assert_eq!(s.api().vehicle(car).unwrap().pos, other);
}

#[test]
fn a_wreck_nobody_sits_in_respawns_after_its_delay() {
    let mut s = session();
    let car = idle_car(&mut s);
    // The player near the car syncs it and reports its explosion.
    s.tick();
    explode(&mut s, addr(1), 1, car.0, 0);
    assert!(s.api().vehicle(car).unwrap().wrecked);
    assert!(wait(&mut s, u64::from(DELAY) - 1).is_empty());
    assert_eq!(wait(&mut s, 1), vec![car]);
    assert!(!s.api().vehicle(car).unwrap().wrecked);
}

#[test]
fn a_towed_vehicle_is_in_use_until_unhitched() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    let tractor = VehicleId(vehicle_of(&mut s, 403, at));
    let by = offset_from_spawn(&mut s, 10.0);
    let trailer = VehicleId(vehicle_of(&mut s, 435, by));
    s.api().set_vehicle_respawn_delay(trailer, DELAY).expect("delay");

    s.api().attach_trailer(trailer, tractor).expect("hitch");
    assert!(wait(&mut s, u64::from(DELAY) * 2).is_empty());
    s.api().detach_trailer(trailer).expect("unhitch");
    assert_eq!(wait(&mut s, u64::from(DELAY)), vec![trailer]);
}

#[test]
fn a_new_delay_keeps_the_count_and_zero_stops_it() {
    let mut s = session();
    let car = idle_car(&mut s);
    assert_eq!(
        s.api()
            .set_vehicle_respawn_delay(car, crate::sdk::MAX_VEHICLE_RESPAWN_DELAY + 1),
        Err(ApiError::InvalidRespawnDelay(crate::sdk::MAX_VEHICLE_RESPAWN_DELAY + 1))
    );
    assert_eq!(
        s.api().set_vehicle_respawn_point(car, [f32::NAN, 0.0, 0.0], 0.0),
        Err(ApiError::InvalidPosition)
    );
    assert_eq!(
        s.api().set_vehicle_respawn_delay(VehicleId(999), DELAY),
        Err(ApiError::VehicleNotFound(VehicleId(999)))
    );

    ride(&mut s, car);
    assert!(wait(&mut s, 40).is_empty());
    // Longer: counted from the same exit.
    s.api().set_vehicle_respawn_delay(car, 100).expect("delay");
    assert!(wait(&mut s, 59).is_empty());
    // Off: nothing comes due, and back on the count still runs from the exit.
    s.api().set_vehicle_respawn_delay(car, 0).expect("off");
    assert_eq!(s.api().vehicle(car).unwrap().respawn_in, None);
    assert!(wait(&mut s, 10).is_empty());
    s.api().set_vehicle_respawn_delay(car, 90).expect("on");
    assert_eq!(wait(&mut s, 0), vec![car], "90 s since the exit have passed");
}

#[test]
fn a_seated_actor_keeps_the_vehicle_in_use() {
    let mut s = session();
    let car = idle_car(&mut s);
    let spawn = s.api().spawn_point().pos;
    let params = crate::sdk::ActorParams {
        model: 28,
        variant: 1,
        pos: spawn,
        heading: 0.0,
        scope: WorldScope::default(),
        on_ground: false,
    };
    let (driver, _) = s.api().add_actor(params).expect("actor");
    let (passenger, _) = s.api().add_actor(params).expect("actor");

    // An actor left at the wheel when the player gets out holds the count off.
    s.api().put_player_in_vehicle(PlayerId(0), car, 1).expect("seat");
    s.api().put_actor_in_vehicle(driver, car, 0).expect("actor seat");
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    assert_eq!(s.api().vehicle(car).unwrap().respawn_in, None);
    assert!(wait(&mut s, u64::from(DELAY) * 2).is_empty());

    // The last actor leaving starts it, whether it stands up or is removed.
    s.api().put_actor_in_vehicle(passenger, car, 1).expect("actor seat");
    s.api().remove_actor_from_vehicle(driver).expect("stand up");
    assert!(wait(&mut s, u64::from(DELAY) * 2).is_empty());
    s.api().remove_actor(passenger).expect("remove");
    assert!(wait(&mut s, u64::from(DELAY) - 1).is_empty());

    // An actor seated during the count stops it, and a respawn keeps it aboard and in use.
    s.api().put_actor_in_vehicle(driver, car, 0).expect("actor seat");
    assert!(wait(&mut s, u64::from(DELAY) * 2).is_empty());
    s.api().respawn_vehicle(car).expect("respawn");
    assert_eq!(
        wait(&mut s, u64::from(DELAY) * 2),
        vec![car],
        "only the gamemode's respawn"
    );
    s.api().remove_actor_from_vehicle(driver).expect("stand up");
    assert_eq!(wait(&mut s, u64::from(DELAY)), vec![car]);
}
