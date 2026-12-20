use super::*;
use crate::protocol::{ACTOR_AIM_NONE, ACTOR_AIM_PLAYER, ACTOR_AIM_POINT, ANIM_FLAG_FREEZE, ANIM_FLAG_LOOP, NO_PLAYER};
use crate::reliable::MAX_PENDING_RELIABLE;
use crate::sdk::{ActorAimTarget, ActorParams, AnimationParams, MAX_ACTORS, MAX_SHOWN_ACTORS};

fn actor(pos: [f32; 3]) -> ActorParams {
    ActorParams {
        model: 28,
        variant: 1,
        pos,
        heading: 90.0,
        scope: WorldScope::default(),
        on_ground: false,
    }
}

fn looped() -> AnimationParams {
    AnimationParams {
        delta: 4.0,
        looped: true,
        lock_x: false,
        lock_y: false,
        freeze: false,
        time_ms: 0,
        interruptable: true,
        retain_state: false,
    }
}

fn sync_at(s: &mut Session, seq: u32, from: SocketAddr, pos: [f32; 3]) -> Vec<Send> {
    let frame = Frame { pos, ..test_frame() };
    s.handle(Inbound::PlayerSync { seq, frame }, from)
}

fn spawn_pos(s: &mut Session) -> [f32; 3] {
    s.api().spawn_point().pos
}

fn offset(pos: [f32; 3], dx: f32) -> [f32; 3] {
    [pos[0] + dx, pos[1], pos[2]]
}

// Actor shows (true) and hides (false) in `sends`, per recipient.
fn actor_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::ActorState { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

#[test]
fn an_actor_is_shown_by_distance_and_scope_and_hidden_on_removal() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, sends) = s.api().add_actor(actor(offset(at, 50.0))).expect("valid");
    assert_eq!(actor_edges(&sends), vec![(addr(1), true)]);
    sync_at(&mut s, 1, addr(1), offset(at, 500.0));
    assert_eq!(actor_edges(&s.tick()), vec![(addr(1), false)]);
    sync_at(&mut s, 2, addr(1), at);
    assert_eq!(actor_edges(&s.tick()), vec![(addr(1), true)]);
    let elsewhere = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(actor_edges(&elsewhere), vec![(addr(1), false)]);
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(actor_edges(&back), vec![(addr(1), true)]);
    assert_eq!(
        actor_edges(&s.api().remove_actor(id).expect("known")),
        vec![(addr(1), false)]
    );
    assert_eq!(s.api().remove_actor(id), Err(ApiError::ActorNotFound(id)));
}

#[test]
fn a_change_shows_the_actor_again_under_a_new_revision() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, sends) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    let rev_of = |sends: &[Send]| {
        sends
            .iter()
            .find_map(|send| match send.packet {
                Outbound::ActorState {
                    active: true,
                    rev,
                    anim_rev,
                    model,
                    heading,
                    ..
                } => Some((rev, anim_rev, model, heading)),
                _ => None,
            })
            .expect("shown")
    };
    let first = rev_of(&sends);
    let turned = rev_of(&s.api().set_actor_heading(id, 180.0).expect("in range"));
    assert_ne!(turned.0, first.0);
    assert_eq!((turned.1, turned.3), (first.1, 180.0));
    let dressed = rev_of(&s.api().set_actor_model(id, 29, 3).expect("a skin"));
    assert_eq!((dressed.1, dressed.2), (first.1, 29));
    let animated = rev_of(
        &s.api()
            .apply_actor_animation(id, "DEALER", "DEALER_IDLE", looped())
            .expect("valid"),
    );
    assert_ne!(animated.1, first.1);
    assert!(s.api().clear_actor_animations(id).expect("known").len() == 1);
    assert!(s.api().clear_actor_animations(id).expect("known").is_empty());
}

#[test]
fn a_late_joiner_gets_an_actor_with_its_animation_where_it_is_by_then() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    s.api()
        .apply_actor_animation(id, "DEALER", "DEALER_IDLE", looped())
        .expect("valid");
    s.advance(Duration::from_millis(1500));
    let mut joined = Vec::new();
    join(&mut s, addr(2));
    joined.extend(s.tick());
    // The join itself may already have streamed it: a change brings it to both again.
    joined.extend(s.api().set_actor_heading(id, 10.0).expect("in range"));
    let (lib, flags, elapsed_ms) = joined
        .iter()
        .find_map(|send| match send.packet {
            Outbound::ActorState {
                active: true,
                lib,
                flags,
                elapsed_ms,
                ..
            } if send.to[0] == addr(2) => Some((lib, flags, elapsed_ms)),
            _ => None,
        })
        .expect("shown to the newcomer");
    assert_eq!(&lib[..6], b"DEALER");
    assert_eq!(flags, ANIM_FLAG_LOOP);
    assert!(elapsed_ms >= 1500);
}

#[test]
fn a_timed_animation_that_ran_out_is_not_shown_and_a_frozen_one_is() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    let timed = AnimationParams {
        looped: false,
        time_ms: 1000,
        ..looped()
    };
    s.api()
        .apply_actor_animation(id, "DEALER", "DEALER_IDLE", timed)
        .expect("valid");
    s.advance(Duration::from_millis(1000));
    assert_eq!(s.api().actor_animation(id), Some(None));
    let shown = s.api().set_actor_heading(id, 10.0).expect("in range");
    assert!(shown.iter().any(|send| matches!(
        send.packet,
        Outbound::ActorState { active: true, lib, .. } if lib[0] == 0
    )));
    let frozen = AnimationParams { freeze: true, ..timed };
    s.api()
        .apply_actor_animation(id, "DEALER", "DEALER_IDLE", frozen)
        .expect("valid");
    s.advance(Duration::from_millis(5000));
    let shown = s.api().set_actor_heading(id, 20.0).expect("in range");
    assert!(shown.iter().any(|send| matches!(
        send.packet,
        Outbound::ActorState { active: true, lib, flags, .. } if lib[0] != 0 && flags & ANIM_FLAG_FREEZE != 0
    )));
}

#[test]
fn a_bad_actor_is_refused() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let bad_model = ActorParams {
        model: 411,
        ..actor(at)
    };
    assert_eq!(s.api().add_actor(bad_model), Err(ApiError::InvalidSkin(411)));
    let bad_pos = actor([f32::NAN, 0.0, 0.0]);
    assert_eq!(s.api().add_actor(bad_pos), Err(ApiError::InvalidPosition));
    let bad_heading = ActorParams {
        heading: 720.0,
        ..actor(at)
    };
    assert_eq!(
        s.api().add_actor(bad_heading),
        Err(ApiError::InvalidActorHeading(720.0))
    );
    let mut bad_interior = actor(at);
    bad_interior.scope.interior = -1;
    assert_eq!(s.api().add_actor(bad_interior), Err(ApiError::InvalidInterior(-1)));
    let (id, _) = s.api().add_actor(actor(at)).expect("valid");
    assert_eq!(s.api().set_actor_model(id, 411, 1), Err(ApiError::InvalidSkin(411)));
    assert_eq!(s.api().set_actor_model(id, 29, 0), Err(ApiError::InvalidVariant(0)));
    assert_eq!(
        s.api().set_actor_position(id, [f32::INFINITY, 0.0, 0.0]),
        Err(ApiError::InvalidPosition)
    );
    assert_eq!(
        s.api().apply_actor_animation(id, "", "DEALER_IDLE", looped()),
        Err(ApiError::InvalidAnimName)
    );
    assert_eq!(s.api().actor(id), Some(actor(at)));
}

#[test]
fn a_player_holds_the_nearest_actors_and_the_server_a_limited_number() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let mut shown = 0;
    for i in 0..MAX_ACTORS {
        let (_, sends) = s
            .api()
            .add_actor(actor(offset(at, 1.0 + i as f32 * 0.01)))
            .expect("room");
        shown += actor_edges(&sends).iter().filter(|(_, active)| *active).count();
        // The acks free the reliable queue for the next show.
        s.advance(Duration::from_millis(1));
    }
    assert_eq!(shown, MAX_SHOWN_ACTORS);
    assert_eq!(s.api().add_actor(actor(at)), Err(ApiError::TooManyActors));
}

// Each message in a step of its own, so each takes a bundle.
fn fill_queue_leaving(s: &mut Session, room: usize) {
    for _ in 0..MAX_PENDING_RELIABLE - room {
        s.api().send_message(PlayerId(0), "x").expect("room");
        s.seal_reliable();
    }
}

#[test]
fn a_crowded_queue_still_hides_an_actor_left_in_another_world() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let at = spawn_pos(&mut s);
    s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    fill_queue_leaving(&mut s, 10);
    let elsewhere = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(actor_edges(&elsewhere), vec![(addr(1), false)]);
}

#[test]
fn an_ended_animation_is_cleared_on_every_holder_and_by_an_explicit_clear() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    let timed = AnimationParams {
        looped: false,
        time_ms: 1000,
        ..looped()
    };
    s.api()
        .apply_actor_animation(id, "DEALER", "DEALER_IDLE", timed)
        .expect("valid");
    s.advance(Duration::from_millis(1000));
    // A holder that started the animation after a delayed show is shown the actor without it.
    let ended = s.tick();
    assert!(ended.iter().any(|send| matches!(
        send.packet,
        Outbound::ActorState { active: true, lib, .. } if send.to[0] == addr(1) && lib[0] == 0
    )));
    assert!(s.api().clear_actor_animations(id).expect("known").is_empty());

    s.api()
        .apply_actor_animation(id, "DEALER", "DEALER_IDLE", timed)
        .expect("valid");
    s.advance(Duration::from_millis(1000));
    // Before the tick: the clear still reaches the holders.
    let cleared = s.api().clear_actor_animations(id).expect("known");
    assert_eq!(actor_edges(&cleared), vec![(addr(1), true)]);
}

#[test]
fn a_teleport_hides_the_actors_away_from_its_destination_ahead_of_itself() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let at = spawn_pos(&mut s);
    s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    fill_queue_leaving(&mut s, 10);
    let sends = s.api().teleport(PlayerId(0), at, 0.0, 3).expect("room");
    let hide = sends
        .iter()
        .position(|send| matches!(send.packet, Outbound::ActorState { active: false, .. }))
        .expect("hidden");
    let teleport = sends
        .iter()
        .position(|send| matches!(send.packet, Outbound::TeleportPlayer { .. }))
        .expect("teleported");
    assert!(hide < teleport);
}

#[test]
fn a_crowded_queue_still_stops_an_animation_that_ended() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    let timed = AnimationParams {
        looped: false,
        time_ms: 1000,
        ..looped()
    };
    s.api()
        .apply_actor_animation(id, "DEALER", "DEALER_IDLE", timed)
        .expect("valid");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    fill_queue_leaving(&mut s, 10);
    s.advance(Duration::from_millis(1000));
    let ended = s.tick();
    assert!(ended.iter().any(|send| matches!(
        send.packet,
        Outbound::ActorState { active: true, lib, .. } if lib[0] == 0
    )));
    // A change that stops nothing still waits for room.
    let turned = s.api().set_actor_heading(id, 10.0).expect("in range");
    assert!(actor_edges(&turned).is_empty());
}

#[test]
fn a_nearer_show_waiting_for_room_does_not_hold_back_a_farther_stop() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (near, _) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    let (far, _) = s.api().add_actor(actor(offset(at, 10.0))).expect("valid");
    let timed = AnimationParams {
        looped: false,
        time_ms: 1000,
        ..looped()
    };
    s.api()
        .apply_actor_animation(far, "DEALER", "DEALER_IDLE", timed)
        .expect("valid");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    fill_queue_leaving(&mut s, 10);
    let turned = s.api().set_actor_heading(near, 10.0).expect("in range");
    assert!(actor_edges(&turned).is_empty());
    s.advance(Duration::from_millis(1000));
    let ended = s.tick();
    let stopped: Vec<u32> = ended
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::ActorState {
                active: true,
                actor_id,
                lib,
                ..
            } if lib[0] == 0 => Some(actor_id),
            _ => None,
        })
        .collect();
    assert_eq!(stopped, vec![far.0]);
}

// The weapon, aim and vehicle seat of the first actor show in `sends`.
fn shown_gear(sends: &[Send]) -> Option<(u8, u8, u32, u32, u8)> {
    sends.iter().find_map(|send| match send.packet {
        Outbound::ActorState {
            active: true,
            weapon,
            aim,
            aim_player,
            vehicle_id,
            seat,
            ..
        } => Some((weapon, aim, aim_player, vehicle_id, seat)),
        _ => None,
    })
}

fn police_car(s: &mut Session, pos: [f32; 3]) -> crate::sdk::VehicleId {
    let spec = crate::sdk::VehicleSpec {
        model: 596,
        pos,
        heading: 0.0,
        colors: [0, 0],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    s.api().add_vehicle(spec).expect("created").0
}

#[test]
fn an_actor_holds_a_weapon_from_the_list_and_aims_at_a_point() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    let armed = s.api().set_actor_weapon(id, 31).expect("a rifle");
    assert_eq!(shown_gear(&armed), Some((31, ACTOR_AIM_NONE, NO_PLAYER, 0, 0)));
    assert_eq!(s.api().set_actor_weapon(id, 34), Err(ApiError::InvalidWeapon(34)));
    assert_eq!(s.api().set_actor_weapon(id, 16), Err(ApiError::InvalidWeapon(16)));
    assert_eq!(s.api().actor_weapon(id), Some(31));
    let aimed = s
        .api()
        .set_actor_aim(id, Some(ActorAimTarget::Point(offset(at, 20.0))))
        .expect("in the world");
    assert_eq!(shown_gear(&aimed).map(|g| g.1), Some(ACTOR_AIM_POINT));
    assert_eq!(
        s.api().set_actor_aim(id, Some(ActorAimTarget::Point([1e6, 0.0, 0.0]))),
        Err(ApiError::InvalidPosition)
    );
    let lowered = s.api().set_actor_aim(id, None).expect("known");
    assert_eq!(shown_gear(&lowered).map(|g| g.1), Some(ACTOR_AIM_NONE));
    assert_eq!(s.api().actor_aim(id), Some(None));
}

#[test]
fn an_actor_stops_aiming_at_a_player_who_leaves() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    let aimed = s
        .api()
        .set_actor_aim(id, Some(ActorAimTarget::Player(PlayerId(1))))
        .expect("there");
    assert_eq!(shown_gear(&aimed).map(|g| (g.1, g.2)), Some((ACTOR_AIM_PLAYER, 1)));
    // The generation goes with the id: a newcomer given id 1 later is not the target.
    let generation = aimed.iter().find_map(|send| match send.packet {
        Outbound::ActorState { aim_player_token, .. } => Some(aim_player_token),
        _ => None,
    });
    assert_eq!(generation, s.player_token(1));
    assert_eq!(
        s.api().set_actor_aim(id, Some(ActorAimTarget::Player(PlayerId(9)))),
        Err(ApiError::PlayerNotFound(PlayerId(9)))
    );
    s.api().kick(PlayerId(1), "bye").expect("there");
    assert_eq!(s.api().actor_aim(id), Some(None));
    let resent: Vec<Send> = s.tick().into_iter().filter(|send| send.to[0] == addr(1)).collect();
    assert_eq!(shown_gear(&resent).map(|g| g.1), Some(ACTOR_AIM_NONE));
}

#[test]
fn an_actor_holds_its_seat_against_players_and_stands_again_when_the_vehicle_goes() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let car = police_car(&mut s, offset(at, 5.0));
    // Far from the player on its own, near it in the car.
    let (id, _) = s.api().add_actor(actor(offset(at, 500.0))).expect("valid");
    let seated = s.api().put_actor_in_vehicle(id, car, 0).expect("free");
    assert_eq!(shown_gear(&seated).map(|g| (g.3, g.4)), Some((car.0, 0)));
    assert_eq!(s.api().actor_vehicle(id), Some(Some((car, 0))));
    assert_eq!(
        s.api().put_player_in_vehicle(PlayerId(0), car, 0),
        Err(ApiError::VehicleSeatTaken(0))
    );
    let (other, _) = s.api().add_actor(actor(offset(at, 6.0))).expect("valid");
    assert_eq!(
        s.api().put_actor_in_vehicle(other, car, 0),
        Err(ApiError::VehicleSeatTaken(0))
    );
    assert_eq!(
        s.api().put_actor_in_vehicle(other, car, 4),
        Err(ApiError::InvalidVehicleSeat(4))
    );
    s.api().put_player_in_vehicle(PlayerId(0), car, 1).expect("free");
    assert_eq!(
        s.api().put_actor_in_vehicle(other, car, 1),
        Err(ApiError::VehicleSeatTaken(1))
    );
    // The seat holds through a respawn.
    s.api().respawn_vehicle(car).expect("known");
    assert_eq!(s.api().actor_vehicle(id), Some(Some((car, 0))));
    sync_at(&mut s, 1, addr(1), offset(at, 5.0));
    s.tick();
    // Removed with the car, it stands at its own place again: out of the player's range.
    let removed = s.api().remove_vehicle(car).expect("known");
    assert!(actor_edges(&removed).contains(&(addr(1), false)));
    assert_eq!(s.api().actor_vehicle(id), Some(None));
}

#[test]
fn an_actor_leaves_its_seat_and_a_player_takes_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let car = police_car(&mut s, offset(at, 5.0));
    let (id, _) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    s.api().put_actor_in_vehicle(id, car, 0).expect("free");
    assert!(s.api().put_actor_in_vehicle(id, car, 0).expect("its own").is_empty());
    let moved = s.api().put_actor_in_vehicle(id, car, 1).expect("free");
    assert_eq!(shown_gear(&moved).map(|g| (g.3, g.4)), Some((car.0, 1)));
    let stood = s.api().remove_actor_from_vehicle(id).expect("known");
    assert_eq!(shown_gear(&stood).map(|g| (g.3, g.4)), Some((0, 0)));
    s.api().put_player_in_vehicle(PlayerId(0), car, 1).expect("free again");
}

#[test]
fn a_crowded_queue_still_takes_an_actor_out_of_its_seat_ahead_of_the_player_given_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let car = police_car(&mut s, offset(at, 5.0));
    let (id, _) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    s.api().put_actor_in_vehicle(id, car, 0).expect("free");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    fill_queue_leaving(&mut s, 10);
    let stood = s.api().remove_actor_from_vehicle(id).expect("known");
    assert_eq!(shown_gear(&stood).map(|g| (g.3, g.4)), Some((0, 0)));
    s.api().put_player_in_vehicle(PlayerId(0), car, 0).expect("free again");
    // A change that moves it out of no seat still waits for room.
    let turned = s.api().set_actor_heading(id, 10.0).expect("in range");
    assert!(actor_edges(&turned).is_empty());
}

#[test]
fn an_actor_stands_on_the_ground_only_when_created_so() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let ground_of = |sends: &[Send]| {
        sends.iter().find_map(|send| match send.packet {
            Outbound::ActorState {
                active: true,
                on_ground,
                ..
            } => Some(on_ground),
            _ => None,
        })
    };
    let (exact, sends) = s.api().add_actor(actor(offset(at, 5.0))).expect("valid");
    assert_eq!(ground_of(&sends), Some(false));
    let grounded = ActorParams {
        on_ground: true,
        ..actor(offset(at, 6.0))
    };
    let (id, sends) = s.api().add_actor(grounded).expect("valid");
    assert_eq!(ground_of(&sends), Some(true));
    // A move keeps it, and the server keeps the height it was given.
    s.api().set_actor_position(id, offset(at, 7.0)).expect("in the world");
    let now = s.api().actor(id).expect("known");
    assert!(now.on_ground);
    assert_eq!(now.pos, offset(at, 7.0));
    assert!(!s.api().actor(exact).expect("known").on_ground);
}
