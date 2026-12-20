use super::*;

// --- RC -------------------------------------------------------------

// The (recipient, RC, detonation) of every VehicleRemote in `sends`.
fn remotes(sends: &[Send]) -> Vec<(SocketAddr, Option<u32>, bool)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::VehicleRemote {
                vehicle_id, detonation, ..
            } => Some((s.to[0], vehicle_id, detonation)),
            _ => None,
        })
        .collect()
}

fn remote_exit(s: &mut Session, a: SocketAddr, event_id: u32, vehicle_id: u32) -> Vec<Send> {
    s.handle(Inbound::VehicleRemoteExit { event_id, vehicle_id }, a)
}

#[test]
fn an_rc_is_driven_by_the_player_it_is_given_to() {
    let (mut s, _, rc) = rc_setup(441);
    // Only an RC model; and nobody sits in one.
    let car = add_rc(&mut s, 411);
    assert_eq!(
        s.api().set_remote_vehicle(PlayerId(0), VehicleId(car)),
        Err(ApiError::VehicleNotRc(VehicleId(car)))
    );
    assert_eq!(
        occupancy(&enter(&mut s, addr(2), 1, rc, 0)),
        vec![(addr(2), 1, 0, crate::protocol::OCCUPANCY_DENY)]
    );
    let sends = s
        .api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give the RC");
    assert_eq!(remotes(&sends), vec![(addr(1), Some(rc), true)]);
    assert_eq!(
        s.api().vehicle_syncer(VehicleId(rc)).map(|p| p.0),
        Some(0),
        "its driver syncs it"
    );
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), Some(VehicleId(rc)));
    assert_eq!(s.api().vehicle(VehicleId(rc)).unwrap().remote, Some(PlayerId(0)));
    // Nobody else takes it while it is driven.
    assert_eq!(
        s.api().set_remote_vehicle(PlayerId(1), VehicleId(rc)),
        Err(ApiError::VehicleRemoteTaken(VehicleId(rc)))
    );
    let mut pos = test_frame().pos;
    pos[0] += 8.0;
    assert!(!vehicle_frame(&mut s, addr(1), rc, rc_state(pos)).is_empty());
    assert!(
        vehicle_frame(&mut s, addr(2), rc, rc_state(pos)).is_empty(),
        "only its driver's frames count"
    );
}

#[test]
fn an_rc_is_given_only_to_a_living_player_on_foot_near_it() {
    let (mut s, _, rc) = rc_setup(464);
    let car = add_rc(&mut s, 411);
    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(car), 0)
        .expect("seat player 1");
    assert_eq!(
        s.api().set_remote_vehicle(PlayerId(1), VehicleId(rc)),
        Err(ApiError::PlayerInVehicle(PlayerId(1)))
    );
    kill(&mut s, addr(1));
    assert_eq!(
        s.api().set_remote_vehicle(PlayerId(0), VehicleId(rc)),
        Err(ApiError::PlayerNotAlive(PlayerId(0)))
    );
    s.api().set_rc_range(2.0).expect("a short range");
    s.api().remove_player_from_vehicle(PlayerId(1)).expect("on foot");
    let mut away = test_frame().pos;
    away[0] += 30.0;
    s.place_for_test(&addr(2), away);
    assert_eq!(
        s.api().set_remote_vehicle(PlayerId(1), VehicleId(rc)),
        Err(ApiError::VehicleTooFar(VehicleId(rc)))
    );
    assert!(matches!(
        s.api().set_rc_range(f32::NAN),
        Err(ApiError::InvalidRcRange(_))
    ));
    assert!(s.api().set_rc_range(500.0).is_err());
}

#[test]
fn an_rc_comes_back_on_its_exit_key_only_from_its_driver() {
    let (mut s, _, rc) = rc_setup(465);
    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give the RC");
    // Another player's exit, and an exit naming another vehicle, change nothing.
    assert!(remotes(&remote_exit(&mut s, addr(2), 1, rc)).is_empty());
    assert!(remotes(&remote_exit(&mut s, addr(1), 1, rc + 1)).is_empty());
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), Some(VehicleId(rc)));
    let sends = remote_exit(&mut s, addr(1), 2, rc);
    assert_eq!(remotes(&sends), vec![(addr(1), None, false)]);
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), None);
    assert_eq!(
        drain!(s, RemoteExit),
        vec![PlayerRemoteExit {
            player: PlayerId(0),
            vehicle: VehicleId(rc),
            reason: RemoteExitReason::Exit,
        }]
    );
    // A repeated exit is a no-op.
    assert!(remotes(&remote_exit(&mut s, addr(1), 3, rc)).is_empty());
    assert!(drain!(s, RemoteExit).is_empty());
}

#[test]
fn an_rc_is_taken_by_its_key_on_foot_within_reach_unless_refused() {
    let (mut s, _, rc) = rc_setup(441);
    // The key only asks: the RC is handed over once `player_remote_enter` let it.
    assert!(remotes(&remote_enter(&mut s, addr(1), 1, rc)).is_empty());
    let asked = drain!(s, RemoteEnter);
    assert_eq!(
        asked,
        vec![RemoteEnterRequest {
            player: PlayerId(0),
            vehicle: VehicleId(rc),
        }]
    );
    assert!(s.api().resolve_remote_enter(asked[0], false).is_empty());
    assert_eq!(
        s.api().remote_vehicle(PlayerId(0)),
        None,
        "a refused request changes nothing"
    );
    remote_enter(&mut s, addr(1), 2, rc);
    let asked = drain!(s, RemoteEnter)[0];
    assert_eq!(
        remotes(&s.api().resolve_remote_enter(asked, true)),
        vec![(addr(1), Some(rc), true)]
    );
    assert!(drain!(s, RemoteExit).is_empty());

    // Refused at once: driven by another, not an RC, locked, out of reach, another address, a dead player.
    remote_enter(&mut s, addr(2), 1, rc);
    let car = add_rc(&mut s, 411);
    remote_enter(&mut s, addr(2), 2, car);
    let locked = add_rc(&mut s, 564);
    s.api()
        .set_vehicle_param(VehicleId(locked), crate::sdk::VehicleParam::Locked, true)
        .expect("lock it");
    remote_enter(&mut s, addr(2), 3, locked);
    let mut pos = test_frame().pos;
    pos[0] += 20.0;
    let far = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 465,
            pos,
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
    remote_enter(&mut s, addr(2), 4, far);
    assert!(remote_enter(&mut s, addr(9), 5, locked + 1).is_empty());
    assert!(drain!(s, RemoteEnter).is_empty());
    assert_eq!(
        s.api().set_remote_vehicle(PlayerId(1), VehicleId(far)).map(|_| ()),
        Ok(()),
        "a gamemode hands over what the key does not reach"
    );

    // A request that held is checked again when it is resolved.
    let free = add_rc(&mut s, 501);
    s.api().remove_remote_vehicle(PlayerId(0)).expect("let go");
    remote_enter(&mut s, addr(1), 3, free);
    let asked = drain!(s, RemoteEnter)[0];
    s.handle(
        Inbound::DeathReport {
            event_id: 4,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    assert!(s.api().resolve_remote_enter(asked, true).is_empty());
    remote_enter(&mut s, addr(1), 5, free);
    assert!(drain!(s, RemoteEnter).is_empty(), "a dead player takes none");
}

#[test]
fn an_rc_driver_takes_no_rc_by_its_key() {
    let (mut s, _, rc) = rc_setup(441);
    let other = add_rc(&mut s, 501);
    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give the RC");
    // Neither its own RC again nor another in reach: the driver lets go first.
    remote_enter(&mut s, addr(1), 1, rc);
    remote_enter(&mut s, addr(1), 2, other);
    assert!(drain!(s, RemoteEnter).is_empty());

    // A request that held is refused once the player got an RC meanwhile.
    s.api().remove_remote_vehicle(PlayerId(0)).expect("let go");
    remote_enter(&mut s, addr(1), 3, other);
    let asked = drain!(s, RemoteEnter)[0];
    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give the RC");
    assert!(s.api().resolve_remote_enter(asked, true).is_empty());
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), Some(VehicleId(rc)));
    assert!(drain!(s, RemoteExit).is_empty(), "the driven RC is not let go");
}

// Player 0 driving an RC beyond the syncer distance, so letting it go also stops its driver syncing it, with `room`
// droppable events left on its stream; the RC.
fn far_rc_driver(room: usize) -> (Session, u32) {
    let (mut s, _, _) = rc_setup(441);
    let mut pos = test_frame().pos;
    pos[0] += 140.0;
    let rc = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 441,
            pos,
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
    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give the RC");
    assert_eq!(s.api().vehicle_syncer(VehicleId(rc)).map(|p| p.0), Some(0));
    s.fill_reliable_tx(0, room);
    (s, rc)
}

#[test]
fn an_interior_teleport_without_room_to_let_the_rc_go_changes_nothing() {
    let (mut s, rc) = far_rc_driver(1);
    let dest = s.api().spawn_point().pos;
    assert_eq!(
        s.api().teleport(PlayerId(0), dest, 0.0, 5),
        Err(crate::sdk::ApiError::ReliableQueueFull)
    );
    assert_eq!(
        s.api().remote_vehicle(PlayerId(0)),
        Some(VehicleId(rc)),
        "still driving"
    );
    assert_eq!(
        s.api().vehicle_syncer(VehicleId(rc)).map(|p| p.0),
        Some(0),
        "still syncing"
    );
}

#[test]
fn an_interior_teleport_lets_the_rc_go_before_and_its_syncer_after() {
    // Room for the release and the teleport: the syncer change takes none of it.
    let (mut s, rc) = far_rc_driver(2);
    let dest = s.api().spawn_point().pos;
    let sends = s.api().teleport(PlayerId(0), dest, 0.0, 5).expect("teleport");
    assert_eq!(remotes(&sends), vec![(addr(1), None, false)]);
    assert!(
        syncer_changes(&sends)
            .into_iter()
            .any(|change| change == (addr(1), rc, false))
    );
    // The sends to one player are in its stream order.
    let event_of = |want: &dyn Fn(&Outbound) -> bool| {
        sends
            .iter()
            .position(|snd| snd.to == vec![addr(1)] && want(&snd.packet))
    };
    let release = event_of(&|p| matches!(p, Outbound::VehicleRemote { .. })).expect("release");
    let teleport = event_of(&|p| matches!(p, Outbound::TeleportPlayer { .. })).expect("teleport");
    let syncer =
        event_of(&|p| matches!(p, Outbound::VehicleSyncer { vehicle_id, .. } if *vehicle_id == rc)).expect("syncer");
    assert!(release < teleport && teleport < syncer);
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), None);
}

#[test]
fn an_rc_comes_back_out_of_range_on_death_and_on_respawn() {
    let (mut s, _, rc) = rc_setup(501);
    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give the RC");
    let mut far = test_frame().pos;
    far[0] += s.api().rc_range() + 1.0;
    let sends = vehicle_frame(&mut s, addr(1), rc, rc_state(far));
    assert_eq!(remotes(&sends), vec![(addr(1), None, false)]);
    assert_eq!(drain!(s, RemoteExit)[0].reason, RemoteExitReason::Range);

    let rc = add_rc(&mut s, 564);
    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give another");
    let sends = s.api().respawn_vehicle(VehicleId(rc)).expect("respawn it");
    assert_eq!(remotes(&sends), vec![(addr(1), None, false)]);
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), None);

    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give it again");
    kill(&mut s, addr(1));
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), None, "a dead player drives no RC");
    assert!(
        drain!(s, RemoteExit).is_empty(),
        "the core's own releases raise no event"
    );
}

#[test]
fn an_rc_detonation_is_its_drivers_kill_at_once() {
    let (mut s, toks, rc) = rc_setup(441);
    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give the RC");
    // Not burning at all, and the reporter names itself: still accepted, credited to the driver.
    let sends = s.handle(
        Inbound::VehicleExplode {
            event_id: 1,
            vehicle_id: rc,
            epoch: 0,
            cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
            attacker: Some((0, gen_of(toks[0]))),
        },
        addr(1),
    );
    assert!(!vehicle_deaths(&sends).is_empty());
    assert_eq!(remotes(&sends), vec![(addr(1), None, false)]);
    assert_eq!(drain!(s, VehicleDeath)[0].killer, Some(PlayerId(0)));

    // With detonation off the same report is an unburned car's: refused.
    let rc = add_rc(&mut s, 564);
    s.api()
        .set_vehicle_rc_detonation(VehicleId(rc), false)
        .expect("detonation off");
    let sends = s.api().set_remote_vehicle(PlayerId(0), VehicleId(rc)).expect("give it");
    assert_eq!(remotes(&sends), vec![(addr(1), Some(rc), false)]);
    let sends = s.handle(
        Inbound::VehicleExplode {
            event_id: 2,
            vehicle_id: rc,
            epoch: 0,
            cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
            attacker: Some((0, gen_of(toks[0]))),
        },
        addr(1),
    );
    assert!(vehicle_deaths(&sends).is_empty());
    // Turning it back on reaches the driver at once.
    let sends = s
        .api()
        .set_vehicle_rc_detonation(VehicleId(rc), true)
        .expect("detonation on");
    assert_eq!(remotes(&sends), vec![(addr(1), Some(rc), true)]);
    // Only an RC has the setting; another player cannot blow it up as its "driver".
    let car = add_rc(&mut s, 411);
    assert!(s.api().set_vehicle_rc_detonation(VehicleId(car), true).is_err());
    let sends = s.handle(
        Inbound::VehicleExplode {
            event_id: 1,
            vehicle_id: rc,
            epoch: 0,
            cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
            attacker: Some((1, gen_of(toks[1]))),
        },
        addr(2),
    );
    assert!(vehicle_deaths(&sends).is_empty());
}

#[test]
fn a_damage_proof_rc_does_not_detonate_and_a_refused_detonation_hands_it_back() {
    let (mut s, toks, rc) = rc_setup(441);
    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give the RC");
    // Its driver's game stops detonating it with the flag; a detonation made before the flag arrived is refused, and
    // the same packet gives the RC back.
    let sends = s
        .api()
        .set_vehicle_damage_proof(VehicleId(rc), true)
        .expect("damage-proof");
    assert_eq!(remotes(&sends), vec![(addr(1), Some(rc), false)]);
    let sends = s.handle(
        Inbound::VehicleExplode {
            event_id: 1,
            vehicle_id: rc,
            epoch: 0,
            cause: crate::protocol::VEHICLE_DEATH_EXPLODED,
            attacker: Some((0, gen_of(toks[0]))),
        },
        addr(1),
    );
    assert!(vehicle_deaths(&sends).is_empty());
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), Some(VehicleId(rc)));

    // The gamemode's setting shows nothing while the flag holds, and comes back with its removal.
    for on in [false, true] {
        let sends = s
            .api()
            .set_vehicle_rc_detonation(VehicleId(rc), on)
            .expect("detonation");
        assert!(remotes(&sends).is_empty());
    }
    let sends = s
        .api()
        .set_vehicle_damage_proof(VehicleId(rc), false)
        .expect("not damage-proof");
    assert_eq!(remotes(&sends), vec![(addr(1), Some(rc), true)]);

    // Given while damage-proof, it comes without detonation; with detonation off, the flag sends nothing more.
    s.api().remove_remote_vehicle(PlayerId(0)).expect("release");
    s.api()
        .set_vehicle_damage_proof(VehicleId(rc), true)
        .expect("damage-proof");
    let sends = s
        .api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give it again");
    assert_eq!(remotes(&sends), vec![(addr(1), Some(rc), false)]);
    s.api()
        .set_vehicle_rc_detonation(VehicleId(rc), false)
        .expect("detonation off");
    let sends = s
        .api()
        .set_vehicle_damage_proof(VehicleId(rc), false)
        .expect("not damage-proof");
    assert!(remotes(&sends).is_empty());
}

#[test]
fn a_cuffed_player_drives_no_rc() {
    let (mut s, _, rc) = rc_setup(441);
    let cuffs = |s: &mut Session, action| {
        s.api().set_special_action(PlayerId(0), action).expect("special action");
    };
    cuffs(&mut s, SpecialAction::Cuffed);
    assert_eq!(
        s.api().set_remote_vehicle(PlayerId(0), VehicleId(rc)).map(|_| ()),
        Err(ApiError::PlayerCuffed(PlayerId(0)))
    );
    remote_enter(&mut s, addr(1), 1, rc);
    assert!(drain!(s, RemoteEnter).is_empty(), "nor by its key");

    // A request that held is refused once the player got cuffed meanwhile.
    cuffs(&mut s, SpecialAction::None);
    remote_enter(&mut s, addr(1), 2, rc);
    let asked = drain!(s, RemoteEnter)[0];
    cuffs(&mut s, SpecialAction::Cuffed);
    assert!(s.api().resolve_remote_enter(asked, true).is_empty());
    assert_eq!(s.api().remote_vehicle(PlayerId(0)), None);

    // An RC driver is not cuffed until the gamemode takes the RC back.
    cuffs(&mut s, SpecialAction::None);
    s.api()
        .set_remote_vehicle(PlayerId(0), VehicleId(rc))
        .expect("give the RC");
    assert_eq!(
        s.api()
            .set_special_action(PlayerId(0), SpecialAction::Cuffed)
            .map(|_| ()),
        Err(ApiError::PlayerDrivesRemote(PlayerId(0)))
    );
}
