use super::*;
use crate::protocol::{DAMAGE_PROOF_ALL, DAMAGE_PROOF_ENVIRONMENT, DAMAGE_PROOF_PLAYERS};

// Protects player `id` from `classes`, or takes the protection off.
fn proof(s: &mut Session, id: u32, classes: u8, on: bool) -> Vec<Send> {
    s.api().set_damage_proof(PlayerId(id), classes, on).expect("protection")
}

fn health_of(s: &mut Session, id: u32) -> f32 {
    s.api().player(PlayerId(id)).expect("connected").health
}

// The damage protection the observer at addr(2)'s next `PlayerTraits` of player 0 carries, None when none goes out.
fn traits_proof(s: &mut Session) -> Option<u8> {
    s.tick().iter().find_map(|sd| match sd.packet {
        Outbound::PlayerTraits { id: 0, traits, .. } if sd.to.contains(&addr(2)) => Some(traits.damage_proof),
        _ => None,
    })
}

#[test]
fn a_report_of_a_class_the_victim_is_protected_from_credits_nothing() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    proof(&mut s, 1, DAMAGE_PROOF_PLAYERS, true);
    s.handle(shot(1, 24), addr(1));
    let before = health_of(&mut s, 1);
    assert!(s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2)).is_empty());
    assert!(drain!(s, Damage).is_empty(), "no player_damage");
    assert_eq!(s.last_damage_seq(&addr(2)), 0, "a refused report advances nothing");
    assert_eq!(health_of(&mut s, 1), before, "the ledger keeps its health");
    assert_eq!(s.death_context(addr(2), 0, 0).killer, None);

    s.handle(env_report(2, 54), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1, "a fall is not another player's damage");
}

#[test]
fn environment_protection_covers_falls_drowning_and_fire_with_no_player_but_not_players() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    proof(&mut s, 1, DAMAGE_PROOF_ENVIRONMENT, true);
    for (seq, cause) in [(1, 54), (2, 53), (3, 37), (4, 51)] {
        s.advance(Duration::from_millis(250));
        s.handle(env_report(seq, cause), addr(2));
        assert!(drain!(s, Damage).is_empty(), "cause {cause}");
    }
    s.handle(shot(1, 24), addr(1));
    s.handle(report(5, 0, gen_of(atk), 1, 24), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1);
}

#[test]
fn all_refuses_both_classes_and_taking_one_off_lets_it_through_again() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    proof(&mut s, 1, DAMAGE_PROOF_ALL, true);
    s.handle(env_report(1, 54), addr(2));
    s.handle(shot(1, 24), addr(1));
    s.handle(report(2, 0, gen_of(atk), 1, 24), addr(2));
    assert!(drain!(s, Damage).is_empty());

    proof(&mut s, 1, DAMAGE_PROOF_PLAYERS, false);
    assert_eq!(
        s.api().player(PlayerId(1)).unwrap().damage_proof,
        DAMAGE_PROOF_ENVIRONMENT
    );
    s.advance(shot_gap());
    s.handle(shot(2, 24), addr(1));
    s.handle(report(3, 0, gen_of(atk), 2, 24), addr(2));
    assert_eq!(drain!(s, Damage).len(), 1, "removed at once for the server");
    s.advance(Duration::from_millis(250));
    s.handle(env_report(4, 54), addr(2));
    assert!(drain!(s, Damage).is_empty(), "the other class stays");
}

#[test]
fn a_hit_in_flight_when_protection_comes_is_discarded_and_its_frame_lowers_health_unattributed() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.handle(shot(1, 24), addr(1));
    let before = health_of(&mut s, 1);
    // The victim's game applied the hit before the protection reached it; its report and frame arrive after.
    proof(&mut s, 1, DAMAGE_PROOF_PLAYERS, true);
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    assert!(drain!(s, Damage).is_empty());
    sync(
        &mut s,
        addr(2),
        1,
        Frame {
            hp: before - 25.0,
            damage_seq: 1,
            ..test_frame()
        },
    );
    s.advance(crate::vitals::REPORT_WAIT);
    s.commit_due_deaths();
    assert_eq!(health_of(&mut s, 1), before - 25.0, "the frame shows the loss");
    assert!(drain!(s, Damage).is_empty());
    assert_eq!(s.death_context(addr(2), 0, 0).killer, None, "nobody is credited");
}

#[test]
fn a_stealth_kill_on_a_player_protected_from_players_is_rejected() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    proof(&mut s, 1, DAMAGE_PROOF_PLAYERS, true);
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_rejected(&sends, addr(1), 1);
    proof(&mut s, 1, DAMAGE_PROOF_PLAYERS, false);
    proof(&mut s, 1, DAMAGE_PROOF_ENVIRONMENT, true);
    let sends = handle_stealth(&mut s, stealth_request(2, 1, gen_of(vic)), addr(1));
    assert!(
        sends
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RemoteStealthKill { .. })),
        "a stealth kill is another player's damage"
    );
}

#[test]
fn an_occupant_protected_from_the_explosions_class_is_neither_counted_dead_nor_given_its_killer() {
    let mut s = session();
    let (atk, _, vid) = vehicle_kill_pair(&mut s, 31);
    proof(&mut s, 1, DAMAGE_PROOF_PLAYERS, true);
    s.handle(m4_shot(1, [20.0, 2.5, 3.0]), addr(1));
    explode_by(
        &mut s,
        vid,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
        Some((0, gen_of(atk))),
    );
    assert_eq!(
        drain!(s, VehicleDeath)[0].killer,
        Some(PlayerId(0)),
        "the vehicle is not protected"
    );
    s.advance(Duration::from_secs(5));
    assert!(s.commit_due_deaths().is_empty());
    assert_eq!(s.death_context(addr(2), 0, 0).killer, None);
}

#[test]
fn a_vehicle_explosion_with_no_killer_is_the_environments() {
    for (classes, dies) in [(DAMAGE_PROOF_PLAYERS, true), (DAMAGE_PROOF_ENVIRONMENT, false)] {
        let mut s = session();
        let (_, _, vid) = vehicle_kill_pair(&mut s, 31);
        proof(&mut s, 1, classes, true);
        explode_by(&mut s, vid, crate::protocol::VEHICLE_DEATH_EXPLODED, None);
        s.advance(Duration::from_secs(5));
        assert_eq!(!s.commit_due_deaths().is_empty(), dies, "classes {classes}");
    }
}

#[test]
fn bullets_through_a_protected_body_are_not_unfelt_until_the_removal_settles() {
    let hits = |s: &mut Session| {
        for _ in 0..8 {
            s.note_hit(1, 0, 30, ([100.0, 90.0, 20.0], [100.0, 100.0, 20.0]));
        }
        s.settle_hits(1, s.now() + Duration::from_secs(1));
        suspicions(s)
    };
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 3, frame_at(ORIGIN));
    proof(&mut s, 1, DAMAGE_PROOF_PLAYERS, true);
    assert!(hits(&mut s).is_empty(), "protected");

    proof(&mut s, 1, DAMAGE_PROOF_PLAYERS, false);
    assert!(hits(&mut s).is_empty(), "its client may not have the removal yet");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(2));
    s.advance(crate::damage_proof::DAMAGE_PROOF_ACK_GRACE / 2);
    assert!(hits(&mut s).is_empty(), "a hit already on its way");
    s.advance(crate::damage_proof::DAMAGE_PROOF_ACK_GRACE);
    assert_eq!(hits(&mut s), vec![(1, "god_mode")]);
}

#[test]
fn bullets_noted_before_the_protection_comes_are_not_unfelt() {
    let (mut s, _, _) = strict_pair(ORIGIN);
    send_frame(&mut s, addr(1), 1, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 2, frame_at(ORIGIN));
    send_frame(&mut s, addr(2), 3, frame_at(ORIGIN));
    for _ in 0..8 {
        s.note_hit(1, 0, 30, ([100.0, 90.0, 20.0], [100.0, 100.0, 20.0]));
    }
    proof(&mut s, 1, DAMAGE_PROOF_PLAYERS, true);
    s.settle_hits(1, s.now() + Duration::from_secs(1));
    assert!(suspicions(&mut s).is_empty(), "its client may refuse them");
}

#[test]
fn a_vehicle_death_reaches_an_observer_after_the_changed_traits_of_its_occupants() {
    let mut s = session();
    let (_, _, vid) = vehicle_kill_pair(&mut s, 31);
    s.tick();
    proof(&mut s, 1, DAMAGE_PROOF_ENVIRONMENT, true);
    let sends = explode_by(&mut s, vid, crate::protocol::VEHICLE_DEATH_EXPLODED, None);
    let to_observer: Vec<&Outbound> = sends
        .iter()
        .filter(|sd| sd.to.contains(&addr(1)))
        .map(|sd| &sd.packet)
        .collect();
    let traits = to_observer.iter().position(|p| {
        matches!(p, Outbound::PlayerTraits { id: 1, traits, .. } if traits.damage_proof == DAMAGE_PROOF_ENVIRONMENT)
    });
    let death = to_observer
        .iter()
        .position(|p| matches!(p, Outbound::VehicleDeath { .. }));
    assert!(traits.is_some() && traits < death, "{to_observer:?}");
}

#[test]
fn the_owner_gets_its_classes_once_and_the_observers_get_them_in_its_traits() {
    let mut s = session();
    combat_pair(&mut s);
    s.tick();
    let sends = proof(&mut s, 0, DAMAGE_PROOF_ALL, true);
    assert!(matches!(
        sends.as_slice(),
        [sd] if sd.to == vec![addr(1)] && matches!(sd.packet, Outbound::SetDamageProof { classes: DAMAGE_PROOF_ALL, .. })
    ));
    assert_eq!(traits_proof(&mut s), Some(DAMAGE_PROOF_ALL));
    assert!(
        proof(&mut s, 0, DAMAGE_PROOF_PLAYERS, true).is_empty(),
        "no change, no packet"
    );
    assert_eq!(traits_proof(&mut s), None);
    proof(&mut s, 0, DAMAGE_PROOF_ALL, false);
    assert_eq!(traits_proof(&mut s), Some(0));
}

#[test]
fn protection_survives_death_and_respawn() {
    let mut s = session();
    combat_pair(&mut s);
    proof(&mut s, 1, DAMAGE_PROOF_PLAYERS, true);
    kill(&mut s, addr(2));
    s.advance(MIN_RESPAWN_TIME);
    assert!(
        !s.handle(Inbound::RespawnRequest, addr(2)).is_empty(),
        "respawn granted"
    );
    assert_eq!(s.api().player(PlayerId(1)).unwrap().damage_proof, DAMAGE_PROOF_PLAYERS);
}

#[test]
fn a_set_naming_no_class_or_an_unknown_one_is_refused() {
    let mut s = session();
    combat_pair(&mut s);
    for classes in [0, 0x04] {
        assert!(matches!(
            s.api().set_damage_proof(PlayerId(1), classes, true),
            Err(crate::sdk::ApiError::InvalidDamageProofClasses(c)) if c == classes
        ));
    }
}
