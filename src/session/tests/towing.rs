use super::*;

// --- tow links ---------------------------------------------------------------------

// The (recipient, trailer, tractor, place) of every VehicleTrailer in `sends`, sorted by recipient.
fn trailer_links(sends: &[Send]) -> Vec<(SocketAddr, u32, Option<u32>, bool)> {
    let mut links: Vec<_> = sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::VehicleTrailer {
                trailer_id,
                tractor,
                place,
                ..
            } => Some((s.to[0], trailer_id, tractor, place)),
            _ => None,
        })
        .collect();
    links.sort_by_key(|l| l.0.port());
    links
}

// A (id 0) drives a Linerunner at the spawn with a semi trailer 10 away; B (id 1) stands by the trailer and syncs
// it. Returns (A's token, B's token, tractor, trailer); A's enter is event 1.
pub(super) fn semi_rig(s: &mut Session) -> (u64, u64, u32, u32) {
    let tok_a = join(s, addr(1)).token;
    let tok_b = join(s, addr(2)).token;
    // B moves first: the syncer is picked as the trailer appears.
    let by_trailer = offset_from_spawn(s, 12.0);
    sync_pos(s, 2, addr(2), by_trailer);
    let at = s.api().spawn_point().pos;
    let tractor = vehicle_of(s, 403, at);
    let at = offset_from_spawn(s, 10.0);
    let trailer = vehicle_of(s, 435, at);
    s.tick();
    enter(s, addr(1), 1, tractor, 0);
    (tok_a, tok_b, tractor, trailer)
}

#[test]
fn a_tractor_driver_hitches_a_trailer_that_it_then_syncs_and_unhitches_it() {
    let mut s = session();
    let (_, _, tractor, trailer) = semi_rig(&mut s);

    // The hitch waits for trailer_attach; nothing changes before it is resolved.
    tow(&mut s, addr(1), 2, (trailer, 0), Some((tractor, 0)));
    assert_eq!(s.api().vehicle(VehicleId(trailer)).unwrap().tractor.map(|t| t.0), None);
    let hitches = drain!(s, TrailerHitch);
    assert_eq!(hitches.len(), 1);
    assert_eq!(
        (hitches[0].trailer.0, hitches[0].tractor.0, hitches[0].player.0),
        (trailer, tractor, 0)
    );

    // Applied: everyone streamed learns the link, and the trailer goes to the tractor's driver.
    let sends = s.api().resolve_trailer_hitch(hitches[0], true);
    assert_eq!(
        trailer_links(&sends),
        vec![
            (addr(1), trailer, Some(tractor), false),
            (addr(2), trailer, Some(tractor), false)
        ]
    );
    assert_eq!(
        syncer_changes(&sends),
        vec![(addr(2), trailer, false), (addr(1), trailer, true)]
    );
    assert_eq!(
        s.api().vehicle(VehicleId(trailer)).unwrap().tractor.map(|t| t.0),
        Some(tractor)
    );
    assert_eq!(s.api().vehicle_syncer(VehicleId(trailer)), Some(PlayerId(0)));
    assert_eq!(s.api().vehicle_trailer(VehicleId(tractor)), Some(VehicleId(trailer)));
    // The driver's trailer frames go out; B, streamed the trailer again, is shown it hitched.
    let at = offset_from_spawn(&mut s, 10.0);
    assert_eq!(vehicle_frame(&mut s, addr(1), trailer, driving_state(at)).len(), 1);
    let away = offset_from_spawn(&mut s, 500.0);
    sync_pos(&mut s, 3, addr(2), away);
    s.tick();
    sync_pos(&mut s, 4, addr(2), at);
    let shown = s.tick().iter().any(|x| {
        matches!(x.packet, Outbound::VehicleSync { vehicle_id, active: true, tractor: t, .. }
                if vehicle_id == trailer && x.to == vec![addr(2)] && t == Some(tractor))
    });
    assert!(shown);

    // The same hitch again is no change and raises nothing.
    tow(&mut s, addr(1), 3, (trailer, 0), Some((tractor, 0)));
    assert!(drain!(s, TrailerHitch).is_empty());

    // The unhitch is taken at once and reaches everyone, trailer_detach follows.
    let sends = tow(&mut s, addr(1), 4, (trailer, 0), None);
    assert_eq!(
        trailer_links(&sends),
        vec![(addr(1), trailer, None, false), (addr(2), trailer, None, false)]
    );
    assert_eq!(s.api().vehicle(VehicleId(trailer)).unwrap().tractor.map(|t| t.0), None);
    assert_eq!(drain!(s, TrailerUnhitch).len(), 1);
    // Unhitching again is no change.
    assert!(trailer_links(&tow(&mut s, addr(1), 5, (trailer, 0), None)).is_empty());
    assert!(drain!(s, TrailerUnhitch).is_empty());
}

#[test]
fn a_refused_hitch_changes_nothing_and_puts_the_reporters_copy_back() {
    let mut s = session();
    let (_, _, tractor, trailer) = semi_rig(&mut s);
    let back = |sends: &[Send], a: SocketAddr| trailer_links(sends) == vec![(a, trailer, None, false)];

    // B does not control the tractor.
    assert!(back(
        &tow(&mut s, addr(2), 1, (trailer, 0), Some((tractor, 0))),
        addr(2)
    ));
    // A reports another life of the trailer.
    assert!(back(
        &tow(&mut s, addr(1), 2, (trailer, 1), Some((tractor, 0))),
        addr(1)
    ));
    // A Linerunner does not tow a car.
    let at = offset_from_spawn(&mut s, 8.0);
    let car = infernus_at(&mut s, at);
    s.tick();
    let sends = tow(&mut s, addr(1), 3, (car, 0), Some((tractor, 0)));
    assert_eq!(trailer_links(&sends), vec![(addr(1), car, None, false)]);
    // A trailer far from the tractor.
    let at = offset_from_spawn(&mut s, 60.0);
    let far = vehicle_of(&mut s, 450, at);
    s.tick();
    let sends = tow(&mut s, addr(1), 4, (far, 0), Some((tractor, 0)));
    assert_eq!(trailer_links(&sends), vec![(addr(1), far, None, false)]);
    assert!(drain!(s, TrailerHitch).is_empty());

    // A handler refuses: only A's copy is put back.
    tow(&mut s, addr(1), 5, (trailer, 0), Some((tractor, 0)));
    let hitch = drain!(s, TrailerHitch)[0];
    assert!(back(&s.api().resolve_trailer_hitch(hitch, false), addr(1)));
    assert_eq!(s.api().vehicle(VehicleId(trailer)).unwrap().tractor.map(|t| t.0), None);

    // A trailer with a driver is not towed.
    let at = offset_from_spawn(&mut s, -6.0);
    let truck = vehicle_of(&mut s, 525, at);
    s.tick();
    enter(&mut s, addr(2), 2, car, 0);
    enter(&mut s, addr(1), 6, truck, 0);
    let sends = tow(&mut s, addr(1), 7, (car, 0), Some((truck, 0)));
    assert_eq!(trailer_links(&sends), vec![(addr(1), car, None, false)]);
    assert!(drain!(s, TrailerHitch).is_empty());
}

#[test]
fn a_dead_or_flooding_reporter_hitches_nothing() {
    let mut s = session();
    let (_, _, tractor, trailer) = semi_rig(&mut s);
    // A burst of vehicle requests spends the flood budget: the hitch after it is acked but dropped.
    for event_id in 2..40 {
        s.handle(
            Inbound::VehicleControl {
                event_id,
                vehicle_id: tractor,
                control: crate::protocol::VEHICLE_CONTROL_LIGHTS,
                value: event_id % 2 == 0,
            },
            addr(1),
        );
    }
    let sends = tow(&mut s, addr(1), 40, (trailer, 0), Some((tractor, 0)));
    assert!(drain!(s, TrailerHitch).is_empty());
    assert_eq!(
        trailer_links(&sends),
        vec![(addr(1), trailer, None, false)],
        "its copy is put back"
    );

    // A driver who died is no controller.
    let mut s = session();
    let (_, _, tractor, trailer) = semi_rig(&mut s);
    s.handle(
        Inbound::DeathReport {
            event_id: 2,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    tow(&mut s, addr(1), 3, (trailer, 0), Some((tractor, 0)));
    assert!(drain!(s, TrailerHitch).is_empty());

    // A driver moved to another world hitches nothing there.
    let mut s = session();
    let (_, _, tractor, trailer) = semi_rig(&mut s);
    s.api().set_virtual_world(PlayerId(0), 5).expect("world");
    tow(&mut s, addr(1), 2, (trailer, 0), Some((tractor, 0)));
    assert!(drain!(s, TrailerHitch).is_empty());
    assert_eq!(s.api().vehicle(VehicleId(trailer)).unwrap().tractor.map(|t| t.0), None);
}

#[test]
fn only_the_tractors_living_controller_unhitches_the_trailer_of_this_life() {
    let mut s = session();
    let (_, _, tractor, trailer) = semi_rig(&mut s);
    s.api()
        .attach_trailer(VehicleId(trailer), VehicleId(tractor))
        .expect("hitch");
    let kept = |sends: &[Send], a: SocketAddr| trailer_links(sends) == vec![(a, trailer, Some(tractor), false)];

    // B does not control the tractor; A names another life of the trailer.
    assert!(kept(&tow(&mut s, addr(2), 1, (trailer, 0), None), addr(2)));
    assert!(kept(&tow(&mut s, addr(1), 2, (trailer, 1), None), addr(1)));
    // A driver who died unhitches nothing.
    s.handle(
        Inbound::DeathReport {
            event_id: 3,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    tow(&mut s, addr(1), 4, (trailer, 0), None);
    assert_eq!(
        s.api().vehicle(VehicleId(trailer)).unwrap().tractor.map(|t| t.0),
        Some(tractor)
    );
    assert!(drain!(s, TrailerUnhitch).is_empty());
}

#[test]
fn taking_the_wheel_a_wreck_a_respawn_and_a_removal_unhitch() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    let truck = vehicle_of(&mut s, 525, at);
    let at = offset_from_spawn(&mut s, 6.0);
    let car = infernus_at(&mut s, at);
    s.tick();
    let hitch = |s: &mut Session| {
        let sends = s.api().attach_trailer(VehicleId(car), VehicleId(truck)).expect("hitch");
        assert!(
            sends
                .iter()
                .any(|x| matches!(x.packet, Outbound::VehicleTrailer { place: true, .. }))
        );
    };
    let unhitched = |sends: &[Send]| trailer_links(sends) == vec![(addr(1), car, None, false)];

    hitch(&mut s);
    assert!(
        unhitched(&enter(&mut s, addr(1), 1, car, 0)),
        "the driver seat unhitches"
    );
    assert_eq!(s.api().vehicle(VehicleId(car)).unwrap().tractor.map(|t| t.0), None);
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: car,
        },
        addr(1),
    );

    hitch(&mut s);
    assert!(unhitched(&s.api().respawn_vehicle(VehicleId(truck)).expect("respawn")));

    hitch(&mut s);
    s.burn_vehicle_for_test(car);
    s.advance(VEHICLE_MIN_BURN);
    assert!(unhitched(&explode(&mut s, addr(1), 3, car, 0)), "a wreck is unhitched");
    s.api().respawn_vehicle(VehicleId(car)).expect("respawn");

    hitch(&mut s);
    let sends = s.api().remove_vehicle(VehicleId(truck)).expect("remove");
    assert!(unhitched(&sends));
    assert_eq!(s.api().vehicle(VehicleId(car)).unwrap().tractor, None);
}

#[test]
fn the_gamemode_hitches_only_pairs_the_game_holds() {
    use crate::sdk::ApiError::{VehicleCannotTow, VehicleNotTowed, VehicleTooFarToTow, VehicleTowBusy};
    let mut s = session();
    let pos = s.api().spawn_point().pos;
    let [a, b, c, d, e, f] = [525u16; 6].map(|m| VehicleId(vehicle_of(&mut s, m, pos)));
    let [car, other_car, semi, trailer, boat, bike] =
        [411u16, 411, 403, 435, 453, 522].map(|m| VehicleId(vehicle_of(&mut s, m, pos)));
    let far = VehicleId(vehicle_of(&mut s, 411, [pos[0] + 30.0, pos[1], pos[2]]));
    assert_eq!(s.api().attach_trailer(boat, a), Err(VehicleCannotTow(boat, a)));
    assert_eq!(s.api().attach_trailer(bike, a), Err(VehicleCannotTow(bike, a)));
    assert_eq!(
        s.api().attach_trailer(other_car, car),
        Err(VehicleCannotTow(other_car, car)),
        "a car tows nothing"
    );
    assert_eq!(
        s.api().attach_trailer(trailer, a),
        Err(VehicleCannotTow(trailer, a)),
        "a tow truck takes no trailer"
    );
    assert_eq!(
        s.api().attach_trailer(car, semi),
        Err(VehicleCannotTow(car, semi)),
        "a semi takes only a trailer"
    );
    assert_eq!(s.api().attach_trailer(a, a), Err(VehicleCannotTow(a, a)));
    assert_eq!(s.api().attach_trailer(far, a), Err(VehicleTooFarToTow(far, a)));
    assert_eq!(s.api().detach_trailer(a), Err(VehicleNotTowed(a)));
    s.api().attach_trailer(trailer, semi).expect("a trailer on a semi");
    s.api().attach_trailer(car, f).expect("a car on a tow truck");

    s.api().attach_trailer(b, a).expect("b on a");
    assert_eq!(
        s.api().attach_trailer(b, a),
        Ok(Vec::new()),
        "the same hitch is a no-op"
    );
    assert_eq!(s.api().attach_trailer(c, a), Err(VehicleTowBusy(c, a)));
    assert_eq!(s.api().attach_trailer(b, c), Err(VehicleTowBusy(b, c)));
    s.api().attach_trailer(c, b).expect("c on b");
    assert_eq!(s.api().attach_trailer(a, c), Err(VehicleCannotTow(a, c)), "no loop");
    s.api().attach_trailer(d, c).expect("d on c");
    s.api().attach_trailer(e, d).expect("a chain of four links");
    assert_eq!(s.api().attach_trailer(f, e), Err(VehicleCannotTow(f, e)), "five links");
    s.api().detach_trailer(b).expect("b off");
    assert_eq!(s.api().vehicle(b).unwrap().tractor, None);
    assert_eq!(s.api().vehicle(c).unwrap().tractor, Some(b));
}

// --- winch -------------------------------------------------------------------------

// The (recipient, vehicle, heli) of every VehicleLift in `sends`, sorted by recipient.
fn lifts(sends: &[Send]) -> Vec<(SocketAddr, u32, Option<u32>)> {
    let mut lifts: Vec<_> = sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::VehicleLift { vehicle_id, heli, .. } => Some((s.to[0], vehicle_id, heli)),
            _ => None,
        })
        .collect();
    lifts.sort_by_key(|l| l.0.port());
    lifts
}

// A (id 0) pilots a Leviathan with a magnet at the spawn with an Infernus 10 away; B (id 1) stands by the car and
// syncs it. Returns (A's token, B's token, heli, car); A's enter is event 1.
pub(super) fn magnet_rig(s: &mut Session) -> (u64, u64, u32, u32) {
    let tok_a = join(s, addr(1)).token;
    let tok_b = join(s, addr(2)).token;
    // B moves first: the syncer is picked as the car appears.
    let by_car = offset_from_spawn(s, 12.0);
    sync_pos(s, 2, addr(2), by_car);
    let at = s.api().spawn_point().pos;
    let heli = vehicle_of(s, 417, at);
    let at = offset_from_spawn(s, 10.0);
    let car = infernus_at(s, at);
    s.tick();
    s.api()
        .set_vehicle_winch(VehicleId(heli), Some(crate::sdk::Winch::Magnet))
        .expect("winch");
    enter(s, addr(1), 1, heli, 0);
    (tok_a, tok_b, heli, car)
}

#[test]
fn a_pilot_picks_a_car_up_that_it_then_syncs_and_lets_go() {
    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);

    // The pickup waits for winch_attach; nothing changes before it is resolved.
    winch(&mut s, addr(1), 2, (car, 0), Some((heli, 0)));
    assert_eq!(s.api().vehicle(VehicleId(car)).unwrap().lifter.map(|t| t.0), None);
    let pickups = drain!(s, WinchLift);
    assert_eq!(pickups.len(), 1);
    assert_eq!(
        (pickups[0].vehicle.0, pickups[0].heli.0, pickups[0].player.0),
        (car, heli, 0)
    );

    // Applied: everyone streamed learns it, and the car goes to the pilot.
    let sends = s.api().resolve_winch_lift(pickups[0], true);
    assert_eq!(
        lifts(&sends),
        vec![(addr(1), car, Some(heli)), (addr(2), car, Some(heli))]
    );
    assert_eq!(
        syncer_changes(&sends),
        vec![(addr(2), car, false), (addr(1), car, true)]
    );
    assert_eq!(s.api().vehicle_cargo(VehicleId(heli)), Some(VehicleId(car)));
    assert_eq!(s.api().vehicle(VehicleId(car)).unwrap().lifter, Some(VehicleId(heli)));
    // B, streamed the car again, is shown it carried.
    let at = offset_from_spawn(&mut s, 12.0);
    let away = offset_from_spawn(&mut s, 500.0);
    sync_pos(&mut s, 3, addr(2), away);
    s.tick();
    sync_pos(&mut s, 4, addr(2), at);
    let shown = s.tick().iter().any(|x| {
        matches!(x.packet, Outbound::VehicleSync { vehicle_id, active: true, lifter: l, .. }
                if vehicle_id == car && x.to == vec![addr(2)] && l == Some(heli))
    });
    assert!(shown);

    // The same pickup again is no change and raises nothing.
    winch(&mut s, addr(1), 3, (car, 0), Some((heli, 0)));
    assert!(drain!(s, WinchLift).is_empty());

    // Letting go is taken at once and reaches everyone, winch_detach follows.
    let sends = winch(&mut s, addr(1), 4, (car, 0), None);
    assert_eq!(lifts(&sends), vec![(addr(1), car, None), (addr(2), car, None)]);
    assert_eq!(s.api().vehicle(VehicleId(car)).unwrap().lifter.map(|t| t.0), None);
    assert_eq!(drain!(s, WinchRelease).len(), 1);
    assert!(lifts(&winch(&mut s, addr(1), 5, (car, 0), None)).is_empty());
    assert!(drain!(s, WinchRelease).is_empty());
}

#[test]
fn a_refused_pickup_changes_nothing_and_puts_the_reporters_copy_back() {
    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);
    let back = |sends: &[Send], a: SocketAddr, v: u32| lifts(sends) == vec![(a, v, None)];

    // B does not control the helicopter; A reports another life of the car.
    assert!(back(
        &winch(&mut s, addr(2), 1, (car, 0), Some((heli, 0))),
        addr(2),
        car
    ));
    assert!(back(
        &winch(&mut s, addr(1), 2, (car, 1), Some((heli, 0))),
        addr(1),
        car
    ));
    // A boat, a car far away.
    let at = offset_from_spawn(&mut s, 8.0);
    let boat = vehicle_of(&mut s, 453, at);
    let at = offset_from_spawn(&mut s, 60.0);
    let far = infernus_at(&mut s, at);
    s.tick();
    assert!(back(
        &winch(&mut s, addr(1), 3, (boat, 0), Some((heli, 0))),
        addr(1),
        boat
    ));
    assert!(back(
        &winch(&mut s, addr(1), 4, (far, 0), Some((heli, 0))),
        addr(1),
        far
    ));
    // The small magnet lifts only the RC Tiger.
    s.api()
        .set_vehicle_winch(VehicleId(heli), Some(crate::sdk::Winch::SmallMagnet))
        .expect("small magnet");
    assert!(back(
        &winch(&mut s, addr(1), 5, (car, 0), Some((heli, 0))),
        addr(1),
        car
    ));
    let at = offset_from_spawn(&mut s, 6.0);
    let tiger = vehicle_of(&mut s, 564, at);
    s.tick();
    winch(&mut s, addr(1), 6, (tiger, 0), Some((heli, 0)));
    let pickup = drain!(s, WinchLift);
    assert_eq!(pickup.len(), 1, "the RC Tiger hangs on the small magnet");

    // A handler refuses: only A's copy is put back.
    assert!(back(&s.api().resolve_winch_lift(pickup[0], false), addr(1), tiger));
    assert_eq!(s.api().vehicle(VehicleId(tiger)).unwrap().lifter.map(|t| t.0), None);

    // Without a winch nothing is picked up; a driven car neither.
    s.api().set_vehicle_winch(VehicleId(heli), None).expect("no winch");
    assert!(back(
        &winch(&mut s, addr(1), 7, (tiger, 0), Some((heli, 0))),
        addr(1),
        tiger
    ));
    s.api()
        .set_vehicle_winch(VehicleId(heli), Some(crate::sdk::Winch::Magnet))
        .expect("magnet");
    enter(&mut s, addr(2), 2, car, 0);
    assert!(back(
        &winch(&mut s, addr(1), 8, (car, 0), Some((heli, 0))),
        addr(1),
        car
    ));
    assert!(drain!(s, WinchLift).is_empty());
}

#[test]
fn an_occupied_stale_or_self_pickup_is_refused_and_a_passenger_drops_the_cargo() {
    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);
    let back = |sends: &[Send], a: SocketAddr, v: u32| lifts(sends) == vec![(a, v, None)];

    // Another life of the helicopter; the helicopter itself.
    assert!(back(
        &winch(&mut s, addr(1), 2, (car, 0), Some((heli, 1))),
        addr(1),
        car
    ));
    assert!(back(
        &winch(&mut s, addr(1), 3, (heli, 0), Some((heli, 0))),
        addr(1),
        heli
    ));
    // A car with only a passenger in it: the pilot would sync it.
    enter(&mut s, addr(2), 1, car, 1);
    assert!(back(
        &winch(&mut s, addr(1), 4, (car, 0), Some((heli, 0))),
        addr(1),
        car
    ));
    assert!(drain!(s, WinchLift).is_empty());
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: car,
        },
        addr(2),
    );

    // Carried, then a passenger gets in: the winch lets go of it.
    winch(&mut s, addr(1), 5, (car, 0), Some((heli, 0)));
    let pickup = drain!(s, WinchLift);
    assert_eq!(pickup.len(), 1);
    s.api().resolve_winch_lift(pickup[0], true);
    assert_eq!(s.api().vehicle(VehicleId(car)).unwrap().lifter.map(|t| t.0), Some(heli));
    let sends = enter(&mut s, addr(2), 3, car, 1);
    assert_eq!(s.api().vehicle(VehicleId(car)).unwrap().lifter.map(|t| t.0), None);
    assert_eq!(lifts(&sends), vec![(addr(1), car, None), (addr(2), car, None)]);
}

#[test]
fn a_dead_or_flooding_pilot_picks_nothing_up() {
    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);
    for event_id in 2..40 {
        s.handle(
            Inbound::VehicleControl {
                event_id,
                vehicle_id: heli,
                control: crate::protocol::VEHICLE_CONTROL_LIGHTS,
                value: event_id % 2 == 0,
            },
            addr(1),
        );
    }
    let sends = winch(&mut s, addr(1), 40, (car, 0), Some((heli, 0)));
    assert!(drain!(s, WinchLift).is_empty());
    assert_eq!(lifts(&sends), vec![(addr(1), car, None)], "its copy is put back");

    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);
    s.handle(
        Inbound::DeathReport {
            event_id: 2,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    winch(&mut s, addr(1), 3, (car, 0), Some((heli, 0)));
    assert!(drain!(s, WinchLift).is_empty());

    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);
    s.api().set_virtual_world(PlayerId(0), 5).expect("world");
    winch(&mut s, addr(1), 2, (car, 0), Some((heli, 0)));
    assert!(drain!(s, WinchLift).is_empty());
}

#[test]
fn only_the_helicopters_living_controller_lets_go() {
    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);
    winch(&mut s, addr(1), 2, (car, 0), Some((heli, 0)));
    let pickup = drain!(s, WinchLift)[0];
    s.api().resolve_winch_lift(pickup, true);
    let kept = |sends: &[Send], a: SocketAddr| lifts(sends) == vec![(a, car, Some(heli))];

    assert!(kept(&winch(&mut s, addr(2), 1, (car, 0), None), addr(2)));
    assert!(kept(&winch(&mut s, addr(1), 3, (car, 1), None), addr(1)));
    s.handle(
        Inbound::DeathReport {
            event_id: 4,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    winch(&mut s, addr(1), 5, (car, 0), None);
    assert_eq!(s.api().vehicle(VehicleId(car)).unwrap().lifter.map(|t| t.0), Some(heli));
    assert!(drain!(s, WinchRelease).is_empty());
}

#[test]
fn the_wheel_a_wreck_a_respawn_a_removal_and_the_winch_let_go() {
    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);
    let next = std::cell::Cell::new(1);
    let event = || {
        next.set(next.get() + 1);
        next.get()
    };
    let lift = |s: &mut Session| {
        let epoch = s.api().vehicle_epoch(VehicleId(car));
        winch(s, addr(1), event(), (car, epoch), Some((heli, 0)));
        let pickup = drain!(s, WinchLift);
        assert_eq!(pickup.len(), 1);
        s.api().resolve_winch_lift(pickup[0], true);
    };
    let dropped = |sends: &[Send]| lifts(sends).iter().any(|l| l.1 == car && l.2.is_none());

    lift(&mut s);
    assert!(dropped(&enter(&mut s, addr(2), 1, car, 0)), "the driver seat lets go");
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: car,
        },
        addr(2),
    );

    lift(&mut s);
    assert!(dropped(
        &s.api()
            .set_vehicle_winch(VehicleId(heli), Some(crate::sdk::Winch::SmallMagnet))
            .expect("swap")
    ));
    s.api()
        .set_vehicle_winch(VehicleId(heli), Some(crate::sdk::Winch::Magnet))
        .expect("magnet");

    lift(&mut s);
    assert!(dropped(&s.api().respawn_vehicle(VehicleId(car)).expect("respawn")));

    lift(&mut s);
    s.burn_vehicle_for_test(car);
    s.advance(VEHICLE_MIN_BURN);
    assert!(dropped(&explode(&mut s, addr(1), event(), car, 1)), "a wreck falls");
    s.api().respawn_vehicle(VehicleId(car)).expect("respawn");

    lift(&mut s);
    assert!(dropped(&s.api().remove_vehicle(VehicleId(heli)).expect("remove")));
    assert_eq!(s.api().vehicle(VehicleId(car)).unwrap().lifter, None);
}

#[test]
fn a_respawn_takes_the_winch_off_and_only_a_helicopter_has_one() {
    use crate::sdk::{ApiError, Winch};
    let mut s = session();
    let pos = s.api().spawn_point().pos;
    let heli = VehicleId(vehicle_of(&mut s, 548, pos));
    let car = VehicleId(vehicle_of(&mut s, 411, pos));
    assert_eq!(
        s.api().set_vehicle_winch(car, Some(Winch::Magnet)),
        Err(ApiError::VehicleNotHelicopter(car))
    );
    s.api().set_vehicle_winch(heli, Some(Winch::Magnet)).expect("winch");
    assert_eq!(
        s.api().set_vehicle_winch(heli, Some(Winch::Magnet)),
        Ok(Vec::new()),
        "no change"
    );
    assert_eq!(s.api().vehicle(heli).unwrap().winch, Some(Winch::Magnet));
    s.api().respawn_vehicle(heli).expect("respawn");
    assert_eq!(s.api().vehicle(heli).unwrap().winch, None);
}

#[test]
fn a_tow_link_and_a_winch_never_share_a_vehicle() {
    use crate::sdk::ApiError;
    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);
    let at = offset_from_spawn(&mut s, 6.0);
    let truck = vehicle_of(&mut s, 525, at);
    s.tick();
    s.lift(car, heli);
    assert_eq!(
        s.api().attach_trailer(VehicleId(car), VehicleId(truck)),
        Err(ApiError::VehicleTowBusy(VehicleId(car), VehicleId(truck)))
    );
    s.unlift(car);
    s.api().attach_trailer(VehicleId(car), VehicleId(truck)).expect("hitch");
    let sends = winch(&mut s, addr(1), 2, (car, 0), Some((heli, 0)));
    assert_eq!(
        lifts(&sends),
        vec![(addr(1), car, None)],
        "a towed car is not picked up"
    );
    assert!(drain!(s, WinchLift).is_empty());
}

#[test]
fn a_frozen_vehicle_takes_no_hitch_or_winch() {
    use crate::sdk::ApiError;
    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);
    let at = offset_from_spawn(&mut s, 6.0);
    let truck = vehicle_of(&mut s, 525, at);
    s.tick();
    s.api().set_vehicle_frozen(VehicleId(car), true).expect("freeze");
    let sends = winch(&mut s, addr(1), 2, (car, 0), Some((heli, 0)));
    assert_eq!(
        lifts(&sends),
        vec![(addr(1), car, None)],
        "a frozen car is not picked up"
    );
    assert_eq!(
        s.api().attach_trailer(VehicleId(car), VehicleId(truck)),
        Err(ApiError::VehicleFrozen(VehicleId(car)))
    );
    s.api().set_vehicle_frozen(VehicleId(car), false).expect("unfreeze");
    s.api()
        .set_vehicle_frozen(VehicleId(truck), true)
        .expect("freeze the truck");
    assert_eq!(
        s.api().attach_trailer(VehicleId(car), VehicleId(truck)),
        Err(ApiError::VehicleFrozen(VehicleId(truck)))
    );
    s.api()
        .set_vehicle_frozen(VehicleId(heli), true)
        .expect("freeze the helicopter");
    let sends = winch(&mut s, addr(1), 3, (car, 0), Some((heli, 0)));
    assert_eq!(
        lifts(&sends),
        vec![(addr(1), car, None)],
        "a frozen helicopter picks up nothing"
    );
    assert!(drain!(s, WinchLift).is_empty());
}

#[test]
fn a_frame_carries_the_rope_of_a_winch_and_the_police_maverick_searchlight() {
    use crate::protocol::VEHICLE_FLAG_SEARCHLIGHT;
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = s.api().spawn_point().pos;
    let police = vehicle_of(&mut s, 497, at);
    let leviathan = vehicle_of(&mut s, 417, at);
    s.tick();
    let relayed = |s: &mut Session, vid: u32| {
        let mut state = driving_state(at);
        state.flags = VEHICLE_FLAG_SEARCHLIGHT;
        state.rope = 0.9;
        relayed_states(&vehicle_frame(s, addr(1), vid, state))[0]
    };

    enter(&mut s, addr(1), 1, police, 0);
    let st = relayed(&mut s, police);
    assert_eq!(
        (st.flags & VEHICLE_FLAG_SEARCHLIGHT, st.rope),
        (VEHICLE_FLAG_SEARCHLIGHT, 0.0)
    );
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: police,
        },
        addr(1),
    );

    enter(&mut s, addr(1), 3, leviathan, 0);
    s.api()
        .set_vehicle_winch(VehicleId(leviathan), Some(crate::sdk::Winch::Magnet))
        .expect("winch");
    let st = relayed(&mut s, leviathan);
    assert_eq!(
        st.flags & VEHICLE_FLAG_SEARCHLIGHT,
        0,
        "only the police Maverick has a searchlight"
    );
    assert_eq!(st.rope, 0.84, "clamped to the game's range");
    for rope in [-0.1, 1.5] {
        let mut state = driving_state(at);
        state.rope = rope;
        assert!(
            vehicle_frame(&mut s, addr(1), leviathan, state).is_empty(),
            "a rope outside 0..=1 drops the frame"
        );
    }
}

#[test]
fn only_the_pilot_switches_the_searchlight() {
    use crate::protocol::VEHICLE_FLAG_SEARCHLIGHT;
    let mut s = session();
    let tok_a = join(&mut s, addr(1)).token; // id 0, the pilot
    let tok_b = join(&mut s, addr(2)).token; // id 1, a bystander
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), at);
    let police = vehicle_of(&mut s, 497, at);
    s.tick();
    enter(&mut s, addr(1), 1, police, 0);
    let light = |s: &mut Session, a: SocketAddr, on: bool| {
        let mut state = driving_state(at);
        state.flags = if on { VEHICLE_FLAG_SEARCHLIGHT } else { 0 };
        relayed_states(&vehicle_frame(s, a, police, state))[0].flags & VEHICLE_FLAG_SEARCHLIGHT != 0
    };
    assert!(light(&mut s, addr(1), true));

    // Paused: the bystander syncs, but the light stays as the pilot left it.
    let mut f = test_frame();
    f.pos = at;
    f.paused = true;
    s.handle(Inbound::PlayerSync { seq: 3, frame: f }, addr(1));
    assert_eq!(s.api().vehicle_syncer(VehicleId(police)), Some(PlayerId(1)));
    assert!(light(&mut s, addr(2), false), "the syncer cannot switch it off");

    // Empty: no light, whatever the syncer sends.
    s.advance(PAUSE_EDGE_INTERVAL);
    f.paused = false;
    s.handle(Inbound::PlayerSync { seq: 4, frame: f }, addr(1));
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: police,
        },
        addr(1),
    );
    let syncer = s
        .api()
        .vehicle_syncer(VehicleId(police))
        .map(|p| p.0)
        .expect("a syncer");
    let (_, a) = if syncer == 0 {
        (tok_a, addr(1))
    } else {
        (tok_b, addr(2))
    };
    assert!(!light(&mut s, a, true), "an empty helicopter has no light");
}

// The killer every VehicleDeath in `sends` carries.
fn death_killers(sends: &[Send]) -> Vec<Option<(u32, u32)>> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::VehicleDeath { killer, .. } => Some(killer),
            _ => None,
        })
        .collect()
}

#[test]
fn a_ram_by_a_driver_near_the_victim_is_credited_and_names_the_killer() {
    let mut s = session();
    let (atk, _) = ram_pair(&mut s, [8.0, 2.0, 3.0], [5.0, 2.0, 3.0], Some(0));
    s.handle(report(1, 0, gen_of(atk), 0, 49), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 1, "a ram by the driver is credited");
    let damages = drain!(s, Damage);
    assert_eq!(damages.len(), 1);
    assert_eq!(damages[0].attacker, Some(PlayerId(0)));
    assert_eq!(damages[0].weapon, 49);
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 49,
            anim_group: 0,
            anim: 15,
        },
        addr(2),
    );
    let death = drain!(s, Death).pop().expect("the victim's death");
    assert_eq!(death.killer, Some(PlayerId(0)));
    assert_eq!(death.weapon, 49);
}

#[test]
fn a_frozen_driver_is_not_credited_with_a_ram() {
    let mut s = session();
    let (atk, _) = ram_pair(&mut s, [8.0, 2.0, 3.0], [5.0, 2.0, 3.0], Some(0));
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    s.handle(report(1, 0, gen_of(atk), 0, 49), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 0, "its held vehicle rams nobody");
}

#[test]
fn vehicle_damage_needs_a_live_driver_of_a_vehicle_near_the_victim() {
    let credited = |victim_pos: [f32; 3], seat: Option<u8>, token_ok: bool, weapon: u32| {
        let mut s = session();
        let (atk, _) = ram_pair(&mut s, victim_pos, [5.0, 2.0, 3.0], seat);
        let token = if token_ok { atk } else { atk ^ 1 };
        s.handle(report(1, 0, gen_of(token), 0, weapon), addr(2));
        s.last_damage_seq(&addr(2)) == 1
    };
    assert!(
        credited([8.0, 2.0, 3.0], Some(0), true, 50),
        "rotor blades of a driven vehicle"
    );
    assert!(!credited([8.0, 2.0, 3.0], None, true, 49), "the attacker is on foot");
    assert!(
        !credited([8.0, 2.0, 3.0], Some(1), true, 49),
        "a passenger names nobody"
    );
    assert!(
        !credited([80.0, 2.0, 3.0], Some(0), true, 49),
        "the vehicle is far from the victim"
    );
    assert!(
        !credited([8.0, 2.0, 3.0], Some(0), false, 49),
        "another generation of that id"
    );
}

#[test]
fn a_shot_vehicle_credits_its_explosion_and_the_deaths_inside_to_the_shooter() {
    let mut s = session();
    let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
    s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
    let sends = explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
        Some((0, gen_of(atk))),
    );
    let killers = death_killers(&sends);
    assert_eq!(killers.len(), 2, "both streamed players learn the death");
    assert!(killers.iter().all(|k| *k == Some((0, gen_of(atk)))));
    assert_eq!(drain!(s, VehicleDeath)[0].killer, Some(PlayerId(0)));
    let death = driver_dies(&mut s);
    assert_eq!(death.killer, Some(PlayerId(0)));
    assert_eq!(death.weapon, 51);
}

#[test]
fn a_vehicle_kill_names_the_killer_of_an_occupant_only_for_a_short_window() {
    let mut s = session();
    let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
    s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
    explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
        Some((0, gen_of(atk))),
    );
    // It got out before the explosion reached it and lived on: a later death is not the vehicle killer's.
    s.advance(VEHICLE_KILL_DEATH_WINDOW);
    assert_eq!(driver_dies(&mut s).killer, None);
}

#[test]
fn environmental_damage_keeps_the_vehicle_killer_of_an_occupant() {
    let mut s = session();
    let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
    s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
    explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
        Some((0, gen_of(atk))),
    );
    // The blast reaches the occupant with an author its client cannot name.
    s.handle(env_report(1, 51), addr(2));
    assert_eq!(drain!(s, Damage)[0].attacker, None);
    assert_eq!(driver_dies(&mut s).killer, Some(PlayerId(0)));
}

#[test]
fn an_occupant_that_got_out_before_the_explosion_does_not_inherit_the_vehicle_killer() {
    let mut s = session();
    let (_, _, vid) = vehicle_kill_pair(&mut s, 31);
    s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: vid,
        },
        addr(2),
    );
    s.burn_vehicle_for_test(vid);
    s.advance(VEHICLE_MIN_BURN);
    s.handle(
        Inbound::VehicleExplode {
            event_id: 2,
            vehicle_id: vid,
            epoch: 0,
            cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
            attacker: None,
        },
        addr(1),
    );
    s.advance(Duration::from_secs(5));
    assert!(s.commit_due_deaths().is_empty(), "not inside");
    let death = s.handle(
        Inbound::DeathReport {
            event_id: 3,
            weapon: 54,
            anim_group: 0,
            anim: 15,
        },
        addr(2),
    );
    assert!(!death.is_empty());
    assert_eq!(drain!(s, Death).pop().expect("its death").killer, None);
}

#[test]
fn a_later_accepted_damage_replaces_a_pending_vehicle_kill() {
    let mut s = session();
    let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
    s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
    explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
        Some((0, gen_of(atk))),
    );
    // Shot again after getting out: the death is that hit's (31), not the vehicle kill's (51).
    s.advance(crate::weapons::hitscan_spec(31).unwrap().min_interval + Duration::from_millis(5));
    s.handle(m4_shot(2, [18.0, 2.0, 3.0]), addr(1));
    s.handle(report(1, 0, gen_of(atk), 2, 31), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 1, "the hit is accepted");
    let death = driver_dies(&mut s);
    assert_eq!(death.killer, Some(PlayerId(0)));
    assert_eq!(death.weapon, 31);
}

#[test]
fn a_vehicle_kill_needs_an_accepted_action_of_the_named_player_near_it() {
    let named = |shoot: Option<[f32; 3]>, token_ok: bool| {
        let mut s = session();
        let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
        if let Some(end) = shoot {
            s.handle(m4_shot(1, end), addr(1));
        }
        let token = if token_ok { atk } else { atk ^ 1 };
        let sends = explode_by(
            &mut s,
            vid,
            crate::protocol::VEHICLE_DEATH_EXPLODED,
            Some((0, gen_of(token))),
        );
        let killer = death_killers(&sends)[0];
        (killer, driver_dies(&mut s).killer)
    };
    assert_eq!(named(None, true), (None, None), "no action of the named player");
    assert_eq!(
        named(Some([1.0, -17.0, 3.0]), true),
        (None, None),
        "a shot that passed far from the car"
    );
    assert_eq!(
        named(Some([20.0, 2.5, 3.0]), false),
        (None, None),
        "another generation of that id"
    );
    assert!(named(Some([20.0, 2.5, 3.0]), true).0.is_some());
}

#[test]
fn a_rocket_launched_within_reach_explains_the_vehicle_explosion() {
    let mut s = session();
    let (atk, _, vid) = vehicle_kill_pair(&mut s, 35);
    s.handle(launch(1, 19, [1.0, 2.0, 3.0]), addr(1));
    let sends = explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
        Some((0, gen_of(atk))),
    );
    assert_eq!(death_killers(&sends)[0], Some((0, gen_of(atk))));
}

// Streamed to the shooter at test_frame, beyond a rocket's reach from it.
const LOCK_CAR_POS: [f32; 3] = [181.0, 2.0, 3.0];

// The attacker (id 0) with the heat-seek launcher and the victim (id 1, addr 2) driving a car at LOCK_CAR_POS (its
// enter is event 1), streamed to both. Returns (attacker token, victim token, vehicle).
fn lock_pair(s: &mut Session) -> (u64, u64, u32) {
    let (atk, vic) = combat_pair(s);
    s.api()
        .give_weapon(PlayerId(0), 36, 5, false)
        .expect("give heat-seek launcher");
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: Frame {
                pos: LOCK_CAR_POS,
                ..test_frame()
            },
        },
        addr(2),
    );
    let vid = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos: LOCK_CAR_POS,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    enter(s, addr(2), 1, vid, 0);
    s.tick();
    (atk, vic, vid)
}

fn rocket_at(event_id: u32, weapon: u32, from_vehicle: bool, target: Option<(u32, u8)>) -> Inbound {
    Inbound::ProjectileCreate {
        event_id,
        seen_event: 0,
        weapon,
        origin: [1.0, 2.0, 3.0],
        velocity: [0.2, 0.0, 0.0],
        forward: [1.0, 0.0, 0.0],
        from_vehicle,
        target,
    }
}

#[test]
fn a_heat_seeking_rocket_is_relayed_only_with_a_lock_onto_a_streamed_vehicle() {
    let mut s = session();
    let (_, _vic, vid) = lock_pair(&mut s);
    for (event_id, weapon, target) in [
        (1, 20, None),
        (2, 19, Some((vid, 0))),
        (3, 20, Some((vid + 100, 0))),
        (4, 20, Some((vid, 1))),
    ] {
        let sends = s.handle(rocket_at(event_id, weapon, false, target), addr(1));
        assert_eq!(sends.len(), 1, "weapon {weapon} target {target:?}: ServerAck only");
    }
    let sends = s.handle(rocket_at(5, 20, false, Some((vid, 0))), addr(1));
    assert_eq!(sends.len(), 2, "ServerAck + RemoteProjectileCreate");
    assert!(matches!(
        sends[1].packet,
        Outbound::RemoteProjectileCreate {
            weapon: 20,
            launcher: None,
            target: Some(t),
            ..
        } if t == (vid, 0)
    ));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().weapon(36).unwrap().total_ammo, 4);
}

#[test]
fn a_heat_seeking_rocket_explains_a_blast_near_its_locked_vehicle() {
    let credited = |weapon: u32| {
        let mut s = session();
        let (atk, _, vid) = lock_pair(&mut s);
        let target = (weapon == 20).then_some((vid, 0));
        s.handle(rocket_at(1, weapon, false, target), addr(1));
        area_report(&mut s, gen_of(atk), 1, 51)
    };
    assert!(credited(20), "the blast at the locked car");
    assert!(!credited(19), "a plain rocket does not fly that far");
}

#[test]
fn a_heat_seeking_rocket_explains_its_locked_vehicle_blowing_up() {
    let mut s = session();
    let (atk, _, vid) = lock_pair(&mut s);
    s.handle(rocket_at(1, 20, false, Some((vid, 0))), addr(1));
    let sends = explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
        Some((0, gen_of(atk))),
    );
    assert_eq!(death_killers(&sends)[0], Some((0, gen_of(atk))));
}

#[test]
fn aircraft_ordnance_is_relayed_for_the_driver_of_the_aircraft_that_launches_it() {
    let relayed = |model: u16, seat: u8, weapon: u32| {
        let mut s = session();
        aircraft_pair(&mut s, model, seat);
        let sends = s.handle(rocket_at(2, weapon, true, None), addr(1));
        sends
            .iter()
            .any(|x| matches!(x.packet, Outbound::RemoteProjectileCreate { launcher: Some(_), .. }))
    };
    assert!(relayed(425, 0, 19), "Hunter rocket");
    assert!(relayed(520, 0, 19), "Hydra rocket");
    assert!(relayed(520, 0, 58), "Hydra flare");
    assert!(!relayed(425, 0, 58), "the Hunter has no flares");
    assert!(!relayed(411, 0, 19), "an unarmed car");
    assert!(!relayed(520, 1, 19), "a passenger does not fire the aircraft's weapons");
    assert!(!relayed(520, 0, 20), "a heat-seeking rocket needs a lock");
}

#[test]
fn aircraft_ordnance_names_its_aircraft_and_the_locks_life() {
    let mut s = session();
    let (_, _vic, target) = lock_pair(&mut s);
    let hydra = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 520,
            pos: test_frame().pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    enter(&mut s, addr(1), 1, hydra, 0);
    let sends = s.handle(rocket_at(2, 20, true, Some((target, 0))), addr(1));
    assert!(
        sends.iter().any(|x| matches!(
            x.packet,
            Outbound::RemoteProjectileCreate {
                launcher: Some(l),
                target: Some(t),
                ..
            } if l == (hydra, 0) && t == (target, 0)
        )),
        "relayed with the aircraft and the target, each with its life"
    );
}

#[test]
fn aircraft_ordnance_is_rate_limited() {
    let mut s = session();
    aircraft_pair(&mut s, 520, 0);
    let accepted = (2..14)
        .filter(|&event_id| s.handle(rocket_at(event_id, 19, true, None), addr(1)).len() > 1)
        .count();
    assert_eq!(accepted, 10, "two launches a second over the game's top rate, no more");
}

#[test]
fn a_vehicle_rocket_reaches_as_far_as_its_launch_speed_carries_it() {
    let credited = |speed: f32| {
        let mut s = session();
        let (atk, _, _) = lock_pair(&mut s);
        let hydra = s
            .api()
            .add_vehicle(crate::vehicles::VehicleSpec {
                model: 520,
                pos: test_frame().pos,
                heading: 0.0,
                colors: [1, 1],
                clockwise: true,
                variant: None,
                dirt: None,
                damage_proof: false,
            })
            .expect("valid vehicle")
            .0
            .0;
        enter(&mut s, addr(1), 1, hydra, 0);
        let mut flying = driving_state(test_frame().pos);
        flying.move_speed = [speed, 0.0, 0.0];
        vehicle_frame(&mut s, addr(1), hydra, flying);
        s.drive_vehicle_for_test(hydra, speed * STEPS_PER_SECOND);
        s.handle(
            Inbound::ProjectileCreate {
                event_id: 2,
                seen_event: 0,
                weapon: 19,
                origin: [1.0, 2.0, 3.0],
                velocity: [speed, 0.0, 0.0],
                forward: [1.0, 0.0, 0.0],
                from_vehicle: true,
                target: None,
            },
            addr(1),
        );
        area_report(&mut s, gen_of(atk), 1, 51)
    };
    assert!(credited(1.0), "a fast aircraft's rocket");
    assert!(!credited(0.1), "a hovering aircraft's rocket");
}

#[test]
fn a_vehicle_set_alight_by_the_fire_of_a_credited_explosion_is_the_same_killers() {
    let second = |after: Duration| {
        let mut s = session();
        let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
        s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
        explode_by(
            &mut s,
            vid,
            crate::protocol::VEHICLE_DEATH_EXPLODED,
            Some((0, gen_of(atk))),
        );
        // A respawned car (a new life, so the shot no longer counts) burns in the wreck's fire and blows.
        s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
        enter(&mut s, addr(2), 3, vid, 0);
        s.advance(after);
        s.burn_vehicle_for_test(vid);
        s.advance(VEHICLE_MIN_BURN);
        let sends = s.handle(
            Inbound::VehicleExplode {
                event_id: 4,
                vehicle_id: vid,
                epoch: 1,
                cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
                attacker: Some((0, gen_of(atk))),
            },
            addr(2),
        );
        death_killers(&sends)[0].map(|(id, _)| id)
    };
    assert_eq!(second(Duration::from_secs(30)), Some(0), "within the fire window");
    assert_eq!(second(Duration::from_secs(90)), None, "the fire is out");
}

#[test]
fn a_drowned_vehicle_has_no_killer() {
    let mut s = session();
    let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
    s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
    let sends = explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_DROWNED,
        Some((0, gen_of(atk))),
    );
    assert_eq!(death_killers(&sends)[0], None);
    assert_eq!(drain!(s, VehicleDeath)[0].killer, None);
}

#[test]
fn the_blast_of_a_credited_vehicle_explosion_is_the_killers_cause() {
    let blast = |credited: bool| {
        let mut s = session();
        let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
        join(&mut s, addr(3)); // id 2, a bystander at test_frame, within the blast reach
        s.handle(
            Inbound::PlayerSync {
                seq: 1,
                frame: test_frame(),
            },
            addr(3),
        );
        s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
        let attacker = credited.then_some((0, gen_of(atk)));
        explode_by(&mut s, vid, crate::protocol::VEHICLE_DEATH_EXPLODED, attacker);
        drain!(s, Damage);
        s.handle(report(1, 0, gen_of(atk), 0, 51), addr(3));
        drain!(s, Damage)
    };
    let damages = blast(true);
    assert_eq!(damages.len(), 1);
    assert_eq!(damages[0].attacker, Some(PlayerId(0)));
    assert_eq!(damages[0].weapon, 51);
    assert!(blast(false).is_empty(), "no credited explosion, no cause");
}
