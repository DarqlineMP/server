use super::*;
use crate::event::ColshapeEntity;
use crate::ids::ColshapeId;
use crate::sdk::ColshapeForm;

fn around(center: [f32; 3]) -> ColshapeForm {
    ColshapeForm::Sphere { center, radius: 5.0 }
}

fn add(s: &mut Session, form: ColshapeForm) -> ColshapeId {
    s.api().add_colshape(form, WorldScope::default()).expect("valid")
}

fn crossings(s: &mut Session) -> Vec<(u32, ColshapeEntity, bool)> {
    drain!(s, Colshape)
        .into_iter()
        .map(|e| (e.colshape.0, e.entity, e.entered))
        .collect()
}

fn crossed_by(s: &mut Session, entity: ColshapeEntity) -> Vec<(u32, bool)> {
    crossings(s)
        .into_iter()
        .filter(|c| c.1 == entity)
        .map(|c| (c.0, c.2))
        .collect()
}

fn inside(s: &mut Session, id: ColshapeId) -> Vec<u32> {
    let players = s.api().colshape_players(id).expect("known");
    players.into_iter().map(|p| p.0).collect()
}

const PLAYER: ColshapeEntity = ColshapeEntity::Player(PlayerId(0));

#[test]
fn every_form_gives_one_event_per_crossing_of_a_player() {
    let forms = |at: [f32; 3]| {
        [
            (around(at), [at[0], at[1], at[2] + 4.0], [at[0], at[1], at[2] + 6.0]),
            (
                ColshapeForm::Cylinder {
                    base: at,
                    radius: 5.0,
                    height: 20.0,
                },
                [at[0], at[1], at[2] + 19.0],
                [at[0], at[1], at[2] - 1.0],
            ),
            (
                ColshapeForm::Box {
                    min: at,
                    max: [at[0] + 10.0, at[1] + 10.0, at[2] + 10.0],
                },
                [at[0] + 9.0, at[1] + 9.0, at[2] + 9.0],
                [at[0] + 11.0, at[1], at[2]],
            ),
        ]
    };
    let probe = session().api().spawn_point().pos;
    for (form, within, out) in forms(probe) {
        let mut s = session();
        join(&mut s, addr(1));
        sync_pos(&mut s, 1, addr(1), out);
        let id = add(&mut s, form);
        assert!(crossings(&mut s).is_empty(), "outside when created: {form:?}");

        sync_pos(&mut s, 2, addr(1), within);
        assert_eq!(crossings(&mut s), vec![(id.0, PLAYER, true)], "{form:?}");
        assert_eq!(inside(&mut s, id), vec![0]);
        sync_pos(&mut s, 3, addr(1), within);
        s.tick();
        assert!(crossings(&mut s).is_empty(), "once per entry: {form:?}");

        sync_pos(&mut s, 4, addr(1), out);
        assert_eq!(crossings(&mut s), vec![(id.0, PLAYER, false)], "{form:?}");
        assert!(inside(&mut s, id).is_empty());
        s.tick();
        assert!(crossings(&mut s).is_empty(), "once per exit: {form:?}");
    }
}

#[test]
fn a_frozen_body_crosses_no_colshape_by_what_its_frames_may_still_do() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    sync_pos(&mut s, 1, addr(1), at);
    s.api().set_frozen(PlayerId(0), true).expect("known");
    let below = [at[0], at[1], at[2] - 50.0];
    add(&mut s, around(below));
    drain!(s, Colshape);
    sync_pos(&mut s, 2, addr(1), below);
    assert!(crossings(&mut s).is_empty(), "it stands where it was frozen");
}

#[test]
fn a_colshape_counts_only_in_its_scope_and_a_change_of_world_needs_no_frame() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    sync_pos(&mut s, 1, addr(1), at);
    let elsewhere = WorldScope {
        virtual_world: 3,
        interior: 0,
    };
    let id = s.api().add_colshape(around(at), elsewhere).expect("valid");
    assert!(crossings(&mut s).is_empty(), "the right place in another world");

    s.api().set_virtual_world(PlayerId(0), 3).expect("known");
    s.tick();
    assert_eq!(crossings(&mut s), vec![(id.0, PLAYER, true)]);
    s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    s.tick();
    assert_eq!(crossings(&mut s), vec![(id.0, PLAYER, false)]);
}

#[test]
fn a_death_inside_is_one_leave_and_a_corpse_enters_nothing() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    sync_pos(&mut s, 1, addr(1), at);
    let id = add(&mut s, around(at));
    let far = add(&mut s, around([at[0] + 100.0, at[1], at[2]]));
    assert_eq!(crossings(&mut s), vec![(id.0, PLAYER, true)]);

    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    s.tick();
    assert_eq!(crossings(&mut s), vec![(id.0, PLAYER, false)]);
    s.tick();
    assert!(crossings(&mut s).is_empty(), "one leave");

    // A hostile client still claims to be alive and standing in the other one.
    sync_pos(&mut s, 2, addr(1), [at[0] + 100.0, at[1], at[2]]);
    s.tick();
    assert!(crossings(&mut s).is_empty(), "the dead are outside everything");
    assert!(inside(&mut s, far).is_empty());
}

#[test]
fn a_player_before_its_spawn_is_outside() {
    let mut s = session();
    let at = s.api().spawn_point().pos;
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert!(matches!(sends[0].packet, Outbound::ServerHello { .. }));
    let id = add(&mut s, around(at));
    s.tick();
    assert!(crossings(&mut s).is_empty());
    assert!(inside(&mut s, id).is_empty());
}

#[test]
fn a_departure_is_silent_and_a_reused_id_inherits_nothing() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    sync_pos(&mut s, 1, addr(1), [at[0] + 50.0, at[1], at[2]]);
    let id = add(&mut s, around(at));
    sync_pos(&mut s, 2, addr(1), at);
    assert_eq!(inside(&mut s, id), vec![0]);

    s.api().kick(PlayerId(0), "bye").expect("known");
    assert!(crossings(&mut s).is_empty(), "its queued enter went with it, no leave");
    assert!(inside(&mut s, id).is_empty());

    join(&mut s, addr(2));
    sync_pos(&mut s, 1, addr(2), at);
    assert_eq!(
        crossings(&mut s),
        vec![(id.0, PLAYER, true)],
        "the next player of the id enters on its own"
    );
}

#[test]
fn a_vehicle_crosses_by_its_frames_and_a_wreck_is_outside_until_its_respawn() {
    let mut s = session();
    join(&mut s, addr(2));
    let at = s.api().spawn_point().pos;
    let vid = infernus_at(&mut s, at);
    let car = ColshapeEntity::Vehicle(VehicleId(vid));
    sync_pos(&mut s, 1, addr(2), [at[0] + 2.0, at[1], at[2]]);
    enter(&mut s, addr(2), 1, vid, 0);

    let id = add(&mut s, around(at));
    assert_eq!(
        crossed_by(&mut s, car),
        vec![(id.0, true)],
        "created around it, without a frame"
    );
    let vehicles = s.api().colshape_vehicles(id).expect("known");
    assert_eq!(vehicles, vec![VehicleId(vid)]);

    vehicle_frame(&mut s, addr(2), vid, driving_state([at[0] + 50.0, at[1], at[2]]));
    assert_eq!(crossed_by(&mut s, car), vec![(id.0, false)]);
    vehicle_frame(&mut s, addr(2), vid, driving_state(at));
    assert_eq!(crossed_by(&mut s, car), vec![(id.0, true)]);
    vehicle_frame(&mut s, addr(2), vid, driving_state(at));
    assert!(crossed_by(&mut s, car).is_empty(), "once per entry");

    explode_by(&mut s, vid, crate::protocol::VEHICLE_DEATH_EXPLODED, None);
    s.tick();
    assert_eq!(crossed_by(&mut s, car), vec![(id.0, false)]);
    s.tick();
    assert!(crossed_by(&mut s, car).is_empty(), "one leave");

    s.api().respawn_vehicle(VehicleId(vid)).expect("known");
    s.tick();
    assert_eq!(crossed_by(&mut s, car), vec![(id.0, true)], "back at its spawn, inside");

    s.api().remove_vehicle(VehicleId(vid)).expect("known");
    s.tick();
    assert!(crossed_by(&mut s, car).is_empty(), "a removal is silent");
    assert!(s.api().colshape_vehicles(id).expect("known").is_empty());
}

#[test]
fn a_vehicle_in_another_world_is_outside() {
    let mut s = session();
    let at = s.api().spawn_point().pos;
    let spec = crate::sdk::VehicleSpec {
        model: 411,
        pos: at,
        heading: 0.0,
        colors: [1, 1],
        clockwise: false,
        variant: None,
        dirt: None,
    };
    let elsewhere = WorldScope {
        virtual_world: 3,
        interior: 0,
    };
    s.api().add_vehicle_scoped(spec, elsewhere).expect("valid");
    let id = add(&mut s, around(at));
    s.tick();
    assert!(crossings(&mut s).is_empty());
    assert!(s.api().colshape_vehicles(id).expect("known").is_empty());
}

#[test]
fn a_crossing_burst_is_bounded_and_who_is_inside_stays_true() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    let far = [at[0] + 100.0, at[1], at[2]];
    sync_pos(&mut s, 1, addr(1), far);
    let ids: Vec<ColshapeId> = (0..100).map(|_| add(&mut s, around(at))).collect();

    sync_pos(&mut s, 2, addr(1), at);
    let burst = crossings(&mut s).len();
    assert!((64..=66).contains(&burst), "the burst, not all 100: {burst}");
    for &id in &ids {
        assert_eq!(inside(&mut s, id), vec![0], "inside, told or not");
    }
}

#[test]
fn a_frame_flood_does_not_get_a_scan_per_frame() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    let far = [at[0] + 100.0, at[1], at[2]];
    sync_pos(&mut s, 1, addr(1), far);
    let id = add(&mut s, around(at));
    // At the client's own frame rate, so every frame gets past the frame budget and asks for a scan.
    for seq in 2..=200 {
        s.advance(Duration::from_millis(16));
        sync_pos(&mut s, seq, addr(1), far);
    }
    // Well within the frame budget, with no scan earned since the last frame.
    s.advance(Duration::from_millis(1));
    sync_pos(&mut s, 201, addr(1), at);
    assert!(crossings(&mut s).is_empty(), "the flood spent the scans");
    assert!(inside(&mut s, id).is_empty());
    s.tick();
    assert_eq!(crossings(&mut s), vec![(id.0, PLAYER, true)], "the tick still finds it");
}

#[test]
fn a_connection_has_one_crossing_budget_with_the_vehicles_it_controls() {
    let mut s = session();
    join(&mut s, addr(2));
    let at = s.api().spawn_point().pos;
    let far = [at[0] + 100.0, at[1], at[2]];
    let vid = infernus_at(&mut s, far);
    sync_pos(&mut s, 1, addr(2), [far[0] + 2.0, far[1], far[2]]);
    enter(&mut s, addr(2), 1, vid, 0);
    let ids: Vec<ColshapeId> = (0..100).map(|_| add(&mut s, around(at))).collect();

    sync_pos(&mut s, 2, addr(2), at);
    assert!(crossings(&mut s).len() >= 64, "its player spends the burst");
    vehicle_frame(&mut s, addr(2), vid, driving_state(at));
    let car = crossed_by(&mut s, ColshapeEntity::Vehicle(VehicleId(vid))).len();
    assert!(car <= 2, "nothing left for the vehicle: {car}");
    for &id in &ids {
        let vehicles = s.api().colshape_vehicles(id).expect("known");
        assert_eq!(vehicles, vec![VehicleId(vid)], "inside, told or not");
    }
}

#[test]
fn a_syncer_over_a_paused_driver_pays_for_the_crossings_of_the_vehicle() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let at = s.api().spawn_point().pos;
    let far = [at[0] + 100.0, at[1], at[2]];
    let vid = infernus_at(&mut s, far);
    sync_pos(&mut s, 1, addr(2), [far[0] + 2.0, far[1], far[2]]);
    sync_pos(&mut s, 1, addr(1), [far[0] + 3.0, far[1], far[2]]);
    enter(&mut s, addr(2), 1, vid, 0);
    s.tick();
    let paused = Frame {
        pos: [far[0] + 2.0, far[1], far[2]],
        paused: true,
        ..test_frame()
    };
    s.handle(Inbound::PlayerSync { seq: 2, frame: paused }, addr(2));
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), Some(0));

    for _ in 0..100 {
        add(&mut s, around(at));
    }
    sync_pos(&mut s, 2, addr(1), at);
    assert!(crossings(&mut s).len() >= 64, "the syncer's player spends the burst");
    vehicle_frame(&mut s, addr(1), vid, driving_state(at));
    let car = crossed_by(&mut s, ColshapeEntity::Vehicle(VehicleId(vid))).len();
    assert!(car <= 2, "not on the paused driver's budget: {car}");
}

#[test]
fn a_removed_colshape_is_silent_and_gone() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    sync_pos(&mut s, 1, addr(1), at);
    let queued = add(&mut s, around(at));
    s.api().remove_colshape(queued).expect("known");
    assert!(crossings(&mut s).is_empty(), "its queued enter went with it");

    let id = add(&mut s, around(at));
    crossings(&mut s);
    s.api().remove_colshape(id).expect("known");
    s.tick();
    assert!(crossings(&mut s).is_empty(), "no leave");
    assert!(s.api().colshape_players(id).is_none());
    assert!(s.api().remove_colshape(id).is_err());
}

#[test]
fn a_new_form_checks_who_is_inside_at_once_and_the_same_one_sends_nothing() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = s.api().spawn_point().pos;
    sync_pos(&mut s, 1, addr(1), at);
    let away = around([at[0] + 100.0, at[1], at[2]]);
    let id = add(&mut s, away);
    assert!(crossings(&mut s).is_empty());

    s.api().set_colshape_form(id, around(at)).expect("valid");
    assert_eq!(crossings(&mut s), vec![(id.0, PLAYER, true)], "no frame needed");
    assert_eq!(inside(&mut s, id), vec![0]);
    assert_eq!(s.api().colshape_rev(id), Some(2));
    assert_eq!(s.api().colshape_form(id), Some(around(at)));
    assert_eq!(
        s.api().set_colshape_form(id, around(at)),
        Ok(Vec::new()),
        "the same form"
    );
    assert_eq!(s.api().colshape_rev(id), Some(2));

    let tall = ColshapeForm::Cylinder {
        base: [at[0], at[1], at[2] + 50.0],
        radius: 5.0,
        height: 5.0,
    };
    s.api().set_colshape_form(id, tall).expect("another kind");
    assert_eq!(crossings(&mut s), vec![(id.0, PLAYER, false)]);

    let flat = ColshapeForm::Box {
        min: at,
        max: [at[0] + 1.0, at[1], at[2] + 1.0],
    };
    assert!(s.api().set_colshape_form(id, flat).is_err(), "no volume");
    assert_eq!(s.api().colshape_form(id), Some(tall));
    s.api().remove_colshape(id).expect("known");
    assert_eq!(
        s.api().set_colshape_form(id, around(at)),
        Err(ApiError::ColshapeNotFound(id))
    );
}

#[test]
fn an_outline_goes_only_to_the_player_it_is_shown_to() {
    let mut s = session();
    join(&mut s, addr(1));
    let _two = join(&mut s, addr(2)).token;
    let at = s.api().spawn_point().pos;
    sync_pos(&mut s, 1, addr(1), at);
    let id = add(&mut s, around(at));
    assert!(
        !s.tick()
            .iter()
            .any(|send| matches!(send.packet, Outbound::ColshapeShape { .. })),
        "nobody by default"
    );
    let shown = s.api().set_colshape_visible(id, PlayerId(0), true).expect("known");
    let to: Vec<SocketAddr> = shown
        .iter()
        .filter(|send| matches!(send.packet, Outbound::ColshapeShape { active: true, .. }))
        .flat_map(|send| send.to.clone())
        .collect();
    assert_eq!(to, [addr(1)]);
    assert_eq!(
        s.api().set_colshape_visible(id, PlayerId(9), true),
        Err(ApiError::PlayerNotFound(PlayerId(9)))
    );
    let gone = s.api().remove_colshape(id).expect("known");
    assert!(
        gone.iter()
            .any(|send| matches!(send.packet, Outbound::ColshapeShape { active: false, .. }) && send.to == [addr(1)]),
        "a shown outline is hidden at once"
    );
    assert_eq!(
        s.api().set_colshape_visible(id, PlayerId(0), true),
        Err(ApiError::ColshapeNotFound(id))
    );
}

#[test]
fn an_invalid_form_is_refused() {
    let mut s = session();
    let flat = ColshapeForm::Box {
        min: [0.0; 3],
        max: [1.0, 0.0, 1.0],
    };
    assert!(s.api().add_colshape(flat, WorldScope::default()).is_err());
    let nan = ColshapeForm::Sphere {
        center: [0.0; 3],
        radius: f32::NAN,
    };
    assert!(s.api().add_colshape(nan, WorldScope::default()).is_err());
}
