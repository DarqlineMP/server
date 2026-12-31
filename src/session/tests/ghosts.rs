use super::towing::{magnet_rig, semi_rig};
use super::*;
use crate::sdk::GhostMode;

fn ghost(s: &mut Session, id: u32, mode: GhostMode) -> Vec<Send> {
    s.api().set_ghost(PlayerId(id), mode).expect("ghost mode")
}

// The `VehicleGhost` packets of `vehicle`: to whom, and the mode.
fn vehicle_modes(sends: &[Send], vehicle: u32) -> Vec<(SocketAddr, Option<u32>)> {
    sends
        .iter()
        .filter_map(|sd| match sd.packet {
            Outbound::VehicleGhost { vehicle_id, ghost, .. } if vehicle_id == vehicle => Some((sd.to[0], ghost)),
            _ => None,
        })
        .collect()
}

// Whether a ram of player 0's car on player 1 is credited with these modes.
fn ram_credited(attacker: GhostMode, victim: GhostMode, weapon: u32) -> bool {
    let mut s = session();
    let (atk, _) = ram_pair(&mut s, [8.0, 2.0, 3.0], [5.0, 2.0, 3.0], Some(0));
    ghost(&mut s, 0, attacker);
    ghost(&mut s, 1, victim);
    s.handle(report(1, 0, gen_of(atk), 0, weapon), addr(2));
    let credited = !drain!(s, Damage).is_empty();
    assert_eq!(s.last_damage_seq(&addr(2)) == 1, credited);
    credited
}

#[test]
fn a_ram_between_players_who_pass_through_each_other_credits_nothing() {
    use GhostMode::{Everyone, Group, Off};
    for weapon in [49, 50] {
        assert!(ram_credited(Off, Off, weapon));
        assert!(!ram_credited(Everyone, Off, weapon), "a ghost rams nobody");
        assert!(!ram_credited(Off, Everyone, weapon), "nobody rams a ghost");
        assert!(!ram_credited(Group(3), Group(3), weapon), "one group");
        assert!(ram_credited(Group(3), Group(4), weapon), "two groups");
        assert!(ram_credited(Group(3), Off, weapon), "a group is solid for the rest");
        assert!(!ram_credited(Group(3), Everyone, weapon));
    }
}

#[test]
fn a_ghost_is_still_shot_and_its_ram_counts_again_once_it_is_solid() {
    let mut s = session();
    let (atk, _) = ram_pair(&mut s, [8.0, 2.0, 3.0], [5.0, 2.0, 3.0], Some(0));
    ghost(&mut s, 1, GhostMode::Everyone);
    s.handle(report(1, 0, gen_of(atk), 0, 49), addr(2));
    assert!(drain!(s, Damage).is_empty());
    assert_eq!(s.death_context(addr(2), 0, 0).killer, None, "it names no killer");
    ghost(&mut s, 1, GhostMode::Off);
    s.handle(report(2, 0, gen_of(atk), 0, 49), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1, "solid at once for the server");

    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    ghost(&mut s, 0, GhostMode::Everyone);
    ghost(&mut s, 1, GhostMode::Everyone);
    s.handle(shot(1, 24), addr(1));
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1, "a ghost mode is no damage protection");
}

#[test]
fn a_seated_victim_takes_the_mode_of_whoever_drives_it() {
    let credited = |driver: GhostMode, passenger: GhostMode| {
        let mut s = session();
        let (atk, _) = ram_pair(&mut s, [8.0, 2.0, 3.0], [5.0, 2.0, 3.0], Some(0));
        join(&mut s, addr(3));
        let car = vehicle_of(&mut s, 411, [8.0, 2.0, 3.0]);
        s.tick();
        s.api()
            .put_player_in_vehicle(PlayerId(2), VehicleId(car), 0)
            .expect("driver");
        s.api()
            .put_player_in_vehicle(PlayerId(1), VehicleId(car), 1)
            .expect("passenger");
        ghost(&mut s, 2, driver);
        ghost(&mut s, 1, passenger);
        s.handle(report(1, 0, gen_of(atk), 0, 49), addr(2));
        !drain!(s, Damage).is_empty()
    };
    assert!(credited(GhostMode::Off, GhostMode::Everyone), "its car is solid");
    assert!(!credited(GhostMode::Everyone, GhostMode::Off), "its car is a ghost");
}

#[test]
fn the_owner_learns_its_mode_and_its_viewers_get_it_in_the_traits() {
    let mut s = session();
    combat_pair(&mut s);
    s.tick();
    let sends = ghost(&mut s, 0, GhostMode::Group(7));
    assert!(
        matches!(&sends[..], [sd] if sd.to[..] == [addr(1)] && matches!(sd.packet, Outbound::SetGhost { ghost: 7, .. })),
        "{sends:?}"
    );
    assert!(ghost(&mut s, 0, GhostMode::Group(7)).is_empty(), "no change");
    let traits = s.tick().iter().find_map(|sd| match sd.packet {
        Outbound::PlayerTraits { id: 0, traits, .. } if sd.to.contains(&addr(2)) => Some(traits.ghost),
        _ => None,
    });
    assert_eq!(traits, Some(7));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().ghost, GhostMode::Group(7));
    for group in [0, u32::MAX] {
        assert_eq!(
            s.api().set_ghost(PlayerId(0), GhostMode::Group(group)).map(|_| ()),
            Err(ApiError::InvalidGhostGroup(group))
        );
    }
}

#[test]
fn a_mode_outlives_death_and_ends_with_the_connection() {
    let mut s = session();
    let (_, victim) = combat_pair(&mut s);
    ghost(&mut s, 1, GhostMode::Everyone);
    s.api().set_health(PlayerId(1), 0.0).expect("kill");
    s.advance(Duration::from_secs(5));
    s.commit_due_deaths();
    assert_eq!(s.api().player(PlayerId(1)).unwrap().ghost, GhostMode::Everyone);
    s.api().kick(PlayerId(1), "").expect("kick");
    deliver_departures(&mut s);
    let again = join(&mut s, addr(2));
    assert_ne!(gen_of(again.token), gen_of(victim));
    assert_eq!(s.api().player(PlayerId(1)).unwrap().ghost, GhostMode::Off);
}

#[test]
fn a_vehicle_takes_the_mode_of_its_driver_and_loses_it_with_the_driver() {
    let mut s = session();
    combat_pair(&mut s);
    let car = vehicle_of(&mut s, 411, test_frame().pos);
    s.tick();
    let sends = enter(&mut s, addr(1), 1, car, 0);
    assert_eq!(
        vehicle_modes(&sends, car),
        vec![(addr(1), Some(0)), (addr(2), Some(0))],
        "driven, solid"
    );
    let sends = ghost(&mut s, 0, GhostMode::Everyone);
    assert_eq!(
        vehicle_modes(&sends, car),
        vec![(addr(1), Some(u32::MAX)), (addr(2), Some(u32::MAX))]
    );
    // A later viewer gets it with the show.
    let late = join(&mut s, addr(3));
    assert_ne!(late.token, 0);
    let sends = s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    let modes = vehicle_modes(&sends, car);
    assert!(
        modes.contains(&(addr(1), None)) && modes.contains(&(addr(2), None)),
        "{modes:?}"
    );
}

#[test]
fn an_rc_takes_the_mode_of_the_player_who_drives_it() {
    let (mut s, _, rc) = rc_setup(441);
    ghost(&mut s, 0, GhostMode::Everyone);
    let sends = s.api().set_remote_vehicle(PlayerId(0), VehicleId(rc)).expect("give");
    assert_eq!(
        vehicle_modes(&sends, rc),
        vec![(addr(1), Some(u32::MAX)), (addr(2), Some(u32::MAX))]
    );
    let sends = s.api().remove_remote_vehicle(PlayerId(0)).expect("take back");
    assert_eq!(vehicle_modes(&sends, rc), vec![(addr(1), None), (addr(2), None)]);
}

#[test]
fn a_show_of_a_driven_vehicle_carries_its_mode_and_of_an_empty_one_nothing() {
    let mut s = session();
    combat_pair(&mut s);
    let car = vehicle_of(&mut s, 411, test_frame().pos);
    let empty = vehicle_of(&mut s, 411, test_frame().pos);
    s.tick();
    enter(&mut s, addr(1), 1, car, 0);
    ghost(&mut s, 0, GhostMode::Group(9));
    s.api().set_virtual_world(PlayerId(1), 5).expect("away");
    s.tick();
    let mut sends = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    sends.extend(s.tick());
    let to_viewer = |v: u32| -> Vec<Option<u32>> {
        vehicle_modes(&sends, v)
            .into_iter()
            .filter(|(to, _)| *to == addr(2))
            .map(|(_, ghost)| ghost)
            .collect()
    };
    assert_eq!(to_viewer(car), vec![Some(9)]);
    assert!(to_viewer(empty).is_empty());
}

#[test]
fn a_trailer_and_a_magnets_cargo_take_the_mode_of_the_driver_and_the_pilot() {
    let mut s = session();
    let (_, _, tractor, trailer) = semi_rig(&mut s);
    ghost(&mut s, 0, GhostMode::Everyone);
    let mut sends = s
        .api()
        .attach_trailer(VehicleId(trailer), VehicleId(tractor))
        .expect("hitch");
    sends.extend(s.tick());
    assert_eq!(
        vehicle_modes(&sends, trailer),
        vec![(addr(1), Some(u32::MAX)), (addr(2), Some(u32::MAX))]
    );
    let mut sends = s.api().detach_trailer(VehicleId(trailer)).expect("unhitch");
    sends.extend(s.tick());
    assert_eq!(
        vehicle_modes(&sends, trailer),
        vec![(addr(1), None), (addr(2), None)],
        "nobody moves it"
    );

    let mut s = session();
    let (_, _, heli, car) = magnet_rig(&mut s);
    ghost(&mut s, 0, GhostMode::Group(2));
    assert!(vehicle_modes(&s.tick(), car).is_empty(), "it stands on the ground");
    winch(&mut s, addr(1), 2, (car, 0), Some((heli, 0)));
    let pickup = drain!(s, WinchLift).pop().expect("the pickup");
    let mut sends = s.api().resolve_winch_lift(pickup, true);
    sends.extend(s.tick());
    assert_eq!(vehicle_modes(&sends, car), vec![(addr(1), Some(2)), (addr(2), Some(2))]);
}

#[test]
fn a_respawned_vehicle_nobody_moves_is_shown_without_the_mode_of_its_last_life() {
    let (mut s, _, rc) = rc_setup(441);
    ghost(&mut s, 0, GhostMode::Everyone);
    s.api().set_remote_vehicle(PlayerId(0), VehicleId(rc)).expect("give");
    let sends = s.api().respawn_vehicle(VehicleId(rc)).expect("respawn");
    assert_eq!(vehicle_modes(&sends, rc), vec![], "an RC");
    assert!(vehicle_modes(&s.tick(), rc).is_empty());

    let mut s = session();
    let (_, _, tractor, trailer) = semi_rig(&mut s);
    ghost(&mut s, 0, GhostMode::Everyone);
    s.api()
        .attach_trailer(VehicleId(trailer), VehicleId(tractor))
        .expect("hitch");
    s.tick();
    let sends = s.api().respawn_vehicle(VehicleId(trailer)).expect("respawn");
    assert_eq!(vehicle_modes(&sends, trailer), vec![], "a trailer");
    assert!(vehicle_modes(&s.tick(), trailer).is_empty());
}
