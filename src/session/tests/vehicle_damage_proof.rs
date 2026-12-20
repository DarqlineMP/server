use super::*;
use crate::protocol::VEHICLE_PARAM_DAMAGE_PROOF;
use crate::sdk::{ApiError, VehicleDamage};

fn proof(s: &mut Session, vid: u32, on: bool) -> Vec<Send> {
    s.api()
        .set_vehicle_damage_proof(VehicleId(vid), on)
        .expect("damage-proofing")
}

fn health_of(s: &mut Session, vid: u32) -> f32 {
    s.api().vehicle(VehicleId(vid)).expect("vehicle").health
}

// The (recipient, damage-proof) of every VehicleParams in `sends`.
fn proof_params(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleParams { params, .. } => Some((x.to[0], params & VEHICLE_PARAM_DAMAGE_PROOF != 0)),
            _ => None,
        })
        .collect();
    out.sort_by_key(|p| p.0);
    out
}

// The (recipient, health, revision) of every VehicleHealth in `sends`.
fn health_sets(sends: &[Send]) -> Vec<(SocketAddr, f32, u16)> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleHealth { health, health_rev, .. } => Some((x.to[0], health, health_rev)),
            _ => None,
        })
        .collect();
    out.sort_by_key(|p| p.0);
    out
}

// The (recipient, status, revision) of every RemoteVehicleDamage in `sends`.
fn damage_sets(sends: &[Send]) -> Vec<(SocketAddr, VehicleDamageStatus, u16)> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::RemoteVehicleDamage { status, damage_rev, .. } => Some((x.to[0], status, damage_rev)),
            _ => None,
        })
        .collect();
    out.sort_by_key(|p| p.0);
    out
}

// Whether a show of `vid` to `to` in `sends` carries the flag; None without a show.
fn shown_proof(sends: &[Send], to: SocketAddr, vid: u32) -> Option<bool> {
    sends.iter().find_map(|x| match x.packet {
        Outbound::VehicleSync {
            vehicle_id,
            active: true,
            params,
            ..
        } if vehicle_id == vid && x.to[0] == to => Some(params & VEHICLE_PARAM_DAMAGE_PROOF != 0),
        _ => None,
    })
}

const DENTED: VehicleDamageStatus = VehicleDamageStatus {
    panels: 0x0000_0012,
    doors: [0, 2, 0, 0, 0, 0],
    lights: 0x01,
    wheels: [1, 0, 0, 0],
};

#[test]
fn a_damage_proof_vehicle_takes_no_loss_from_frames_reports_or_explosions() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    proof(&mut s, vid, true);
    assert!(s.api().vehicle(VehicleId(vid)).unwrap().damage_proof);

    // A frame with less health lowers nothing, and the others get the server's health.
    let mut st = driving_state(s.api().spawn_point().pos);
    st.health_rev = 1; // the copy took the health that came with the flag
    st.health = 300.0;
    let sends = vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(health_of(&mut s, vid), 1000.0);
    assert_eq!(relayed_states(&sends)[0].health, 1000.0);

    // A damage report is dropped.
    let sends = damage(&mut s, addr(1), 2, vid, 0, DENTED);
    assert!(damage_sets(&sends).is_empty());
    assert_eq!(
        s.api().vehicle(VehicleId(vid)).unwrap().damage,
        VehicleDamage::default()
    );
    assert!(drain!(s, VehicleDamage).is_empty());

    // Burning by the gamemode's health, it never blows up; it still drowns (see the drowning tests: the flag is not
    // judged there).
    s.api().set_vehicle_health(VehicleId(vid), 200.0).expect("set");
    assert!(vehicle_deaths(&explode(&mut s, addr(1), 3, vid, 0)).is_empty());
    assert!(drain!(s, VehicleDeath).is_empty());
    assert!(!s.api().vehicle(VehicleId(vid)).unwrap().wrecked);

    // Taken off, the same reports count again.
    proof(&mut s, vid, false);
    st.health_rev = 2; // the flag's health and the gamemode's
    st.health = 150.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(health_of(&mut s, vid), 150.0);
    assert_eq!(damage_sets(&damage(&mut s, addr(1), 4, vid, 0, DENTED)).len(), 1);
    assert_eq!(vehicle_deaths(&explode(&mut s, addr(1), 5, vid, 0)).len(), 2);
}

#[test]
fn turning_damage_proofing_on_puts_every_copy_at_the_servers_health_and_damage() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, an observer
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let mut st = driving_state(s.api().spawn_point().pos);
    st.health = 700.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    damage(&mut s, addr(1), 2, vid, 0, DENTED);

    // The flag goes out first, then the health and damage the server holds, to its controller too, with new revisions.
    let sends = proof(&mut s, vid, true);
    assert_eq!(proof_params(&sends), vec![(addr(1), true), (addr(2), true)]);
    assert_eq!(health_sets(&sends), vec![(addr(1), 700.0, 1), (addr(2), 700.0, 1)]);
    assert_eq!(damage_sets(&sends), vec![(addr(1), DENTED, 1), (addr(2), DENTED, 1)]);
    let order: Vec<_> = sends
        .iter()
        .filter(|x| x.to[0] == addr(1))
        .filter_map(|x| match x.packet {
            Outbound::VehicleParams { .. } => Some("params"),
            Outbound::VehicleHealth { .. } => Some("health"),
            Outbound::RemoteVehicleDamage { .. } => Some("damage"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["params", "health", "damage"]);

    // What the driver's copy lost before it took them stays lost nowhere; a second switch on sends nothing.
    st.health = 400.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(health_of(&mut s, vid), 700.0);
    assert!(proof(&mut s, vid, true).is_empty());

    // Off: the flag alone.
    let sends = proof(&mut s, vid, false);
    assert_eq!(proof_params(&sends), vec![(addr(1), false), (addr(2), false)]);
    assert!(health_sets(&sends).is_empty() && damage_sets(&sends).is_empty());
}

#[test]
fn a_health_burned_below_zero_comes_back_as_zero_with_the_flag() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let mut st = driving_state(s.api().spawn_point().pos);
    st.health = -120.0;
    vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(health_of(&mut s, vid), -120.0);

    // `VehicleHealth` carries no health below 0: the copies take 0, and the vehicle burns on.
    let sends = proof(&mut s, vid, true);
    assert_eq!(health_sets(&sends), vec![(addr(1), 0.0, 1)]);
    assert_eq!(health_of(&mut s, vid), 0.0);
    assert!(!s.api().vehicle(VehicleId(vid)).unwrap().wrecked);
}

#[test]
fn a_new_syncer_and_a_respawn_keep_the_flag() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, the passenger who syncs it once the driver is out
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    enter(&mut s, addr(2), 1, vid, 1);
    proof(&mut s, vid, true);
    let changes = syncer_changes(&s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: vid,
        },
        addr(1),
    ));
    assert_eq!(changes, vec![(addr(2), vid, true)]);

    // The new syncer's frames and reports lower nothing either.
    let mut st = driving_state(s.api().spawn_point().pos);
    st.health_rev = 1;
    st.health = 100.0;
    vehicle_frame(&mut s, addr(2), vid, st);
    assert_eq!(health_of(&mut s, vid), 1000.0);
    assert!(damage_sets(&damage(&mut s, addr(2), 2, vid, 0, DENTED)).is_empty());

    // A respawn keeps it, and its show carries it.
    let sends = s.api().respawn_vehicle(VehicleId(vid)).expect("respawn");
    assert_eq!(shown_proof(&sends, addr(2), vid), Some(true));
    assert!(s.api().vehicle(VehicleId(vid)).unwrap().damage_proof);
}

#[test]
fn a_vehicle_created_damage_proof_is_shown_so_and_takes_no_change_as_a_wreck() {
    let mut s = session();
    join(&mut s, addr(1));
    let pos = s.api().spawn_point().pos;
    let (car, sends) = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: true,
        })
        .expect("valid vehicle");
    assert_eq!(shown_proof(&sends, addr(1), car.0), Some(true));

    let wreck = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, wreck, 0);
    assert_eq!(vehicle_deaths(&explode(&mut s, addr(1), 2, wreck, 0)).len(), 1);
    assert_eq!(
        s.api().set_vehicle_damage_proof(VehicleId(wreck), true),
        Err(ApiError::VehicleWrecked(VehicleId(wreck)))
    );
}
