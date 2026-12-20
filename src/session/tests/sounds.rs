use super::*;
use crate::protocol::{ATTACH_ACTOR, ATTACH_NONE, ATTACH_OBJECT, ATTACH_PLAYER, ATTACH_VEHICLE, MAX_SOUND_OFFSET};
use crate::sdk::{
    ActorParams, MAX_SHOWN_SOUNDS, MAX_SOUNDS_PER_ENTITY, ObjectParams, SoundEntity, SoundLimit, SoundParams,
    SoundPlace, StreamSource, VehicleSpec,
};
use crate::test_support::join_on_foot;

const URL: &str = "https://radio.example.com/live.mp3";

fn sound(pos: [f32; 3]) -> SoundParams {
    SoundParams {
        source: StreamSource::Url(URL.into()),
        volume: 0.5,
        distance: 50.0,
        pos,
        attach: None,
        scope: WorldScope::default(),
        viewer: None,
    }
}

fn on(entity: SoundEntity) -> SoundParams {
    SoundParams {
        attach: Some(entity),
        pos: [0.0, 0.0, 1.0],
        ..sound([0.0; 3])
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

// Sound shows (true) and hides (false) in `sends`, per recipient.
fn sound_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::SoundState { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

// The shown sound's (pos, distance, attach kind, attach id) for `to`.
fn shown_to(sends: &[Send], to: SocketAddr) -> Option<([f32; 3], f32, u8, u32)> {
    sends.iter().find_map(|send| match send.packet {
        Outbound::SoundState {
            active: true,
            pos,
            distance,
            attach_kind,
            attach_id,
            ..
        } if send.to[0] == to => Some((pos, distance, attach_kind, attach_id)),
        _ => None,
    })
}

fn car_spec(pos: [f32; 3]) -> VehicleSpec {
    VehicleSpec {
        model: 596,
        pos,
        heading: 0.0,
        colors: [0, 0],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    }
}

fn car_at(s: &mut Session, pos: [f32; 3]) -> VehicleId {
    s.api().add_vehicle(car_spec(pos)).expect("created").0
}

fn object_at(pos: [f32; 3]) -> ObjectParams {
    ObjectParams {
        model: 3095,
        pos,
        rot: [0.0; 3],
        stream_distance: 100.0,
        parent: None,
        viewer: None,
        scope: WorldScope::default(),
        scale: 1.0,
        collision: true,
    }
}

fn actor_at(pos: [f32; 3]) -> ActorParams {
    ActorParams {
        model: 28,
        variant: 1,
        pos,
        heading: 0.0,
        scope: WorldScope::default(),
        on_ground: false,
    }
}

#[test]
fn a_sound_at_a_point_is_heard_within_its_distance_and_scope_and_hidden_on_removal() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, sends) = s.api().add_sound(sound(offset(at, 40.0))).expect("valid");
    assert_eq!(
        shown_to(&sends, addr(1)),
        Some((offset(at, 40.0), 50.0, ATTACH_NONE, 0))
    );
    // Past its distance, and past the slack a played one keeps.
    sync_at(&mut s, 1, addr(1), offset(at, -15.0));
    assert!(sound_edges(&s.tick()).is_empty(), "within the distance and its slack");
    sync_at(&mut s, 2, addr(1), offset(at, -25.0));
    assert_eq!(sound_edges(&s.tick()), vec![(addr(1), false)]);
    sync_at(&mut s, 3, addr(1), offset(at, -5.0));
    assert_eq!(sound_edges(&s.tick()), vec![(addr(1), true)]);
    let elsewhere = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(sound_edges(&elsewhere), vec![(addr(1), false)]);
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(sound_edges(&back), vec![(addr(1), true)]);
    assert_eq!(
        sound_edges(&s.api().remove_sound(id).expect("known")),
        vec![(addr(1), false)]
    );
    assert_eq!(s.api().remove_sound(id), Err(ApiError::SoundNotFound(id)));
    assert!(s.api().sound(id).is_none());
}

#[test]
fn a_sound_on_a_vehicle_plays_for_everyone_it_is_streamed_to_and_goes_with_it() {
    let mut s = session();
    join_on_foot(&mut s, addr(1));
    join_on_foot(&mut s, addr(2));
    let at = test_frame().pos;
    let car = car_at(&mut s, offset(at, 5.0));
    s.tick();
    let (id, sends) = s.api().add_sound(on(SoundEntity::Vehicle(car.0))).expect("valid");
    for to in [addr(1), addr(2)] {
        assert_eq!(
            shown_to(&sends, to),
            Some(([0.0, 0.0, 1.0], 50.0, ATTACH_VEHICLE, car.0))
        );
    }
    assert_eq!(
        s.api().sound(id).and_then(|p| p.attach),
        Some(SoundEntity::Vehicle(car.0))
    );
    // Out of the vehicle's stream: silent; back in: heard again.
    sync_at(&mut s, 2, addr(1), offset(at, 2000.0));
    assert!(sound_edges(&s.tick()).contains(&(addr(1), false)));
    sync_at(&mut s, 3, addr(1), at);
    let mut back = s.tick();
    back.extend(s.tick());
    assert!(sound_edges(&back).contains(&(addr(1), true)));
    let removed = s.api().remove_vehicle(car).expect("known");
    let mut hides = sound_edges(&removed);
    hides.sort();
    assert_eq!(hides, vec![(addr(1), false), (addr(2), false)]);
    assert!(s.api().sound(id).is_none());
    assert_eq!(s.api().remove_sound(id), Err(ApiError::SoundNotFound(id)));
}

#[test]
fn a_sound_on_an_object_or_an_actor_plays_while_it_is_shown_and_goes_with_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (object, _) = s.api().add_object(object_at(offset(at, 5.0))).expect("valid");
    let (actor, _) = s.api().add_actor(actor_at(offset(at, -5.0))).expect("valid");
    let (on_object, sends) = s.api().add_sound(on(SoundEntity::Object(object.0))).expect("valid");
    assert_eq!(
        shown_to(&sends, addr(1)).map(|v| (v.2, v.3)),
        Some((ATTACH_OBJECT, object.0))
    );
    let (on_actor, sends) = s.api().add_sound(on(SoundEntity::Actor(actor.0))).expect("valid");
    assert_eq!(
        shown_to(&sends, addr(1)).map(|v| (v.2, v.3)),
        Some((ATTACH_ACTOR, actor.0))
    );
    assert_eq!(
        sound_edges(&s.api().remove_object(object).expect("known")),
        vec![(addr(1), false)]
    );
    assert!(s.api().sound(on_object).is_none());
    assert_eq!(
        sound_edges(&s.api().remove_actor(actor).expect("known")),
        vec![(addr(1), false)]
    );
    assert!(s.api().sound(on_actor).is_none());
}

#[test]
fn a_sound_on_a_player_or_for_one_player_goes_when_that_player_leaves() {
    let mut s = session();
    join_on_foot(&mut s, addr(1));
    join_on_foot(&mut s, addr(2));
    s.tick();
    let (carried, sends) = s.api().add_sound(on(SoundEntity::Player(0))).expect("valid");
    for to in [addr(1), addr(2)] {
        assert_eq!(shown_to(&sends, to).map(|v| (v.2, v.3)), Some((ATTACH_PLAYER, 0)));
    }
    let at = test_frame().pos;
    let private = SoundParams {
        viewer: Some(PlayerId(1)),
        ..sound(at)
    };
    let (heard_by_one, sends) = s.api().add_sound(private).expect("valid");
    assert_eq!(sound_edges(&sends), vec![(addr(2), true)], "only its viewer");
    let mut gone = s.api().kick(PlayerId(0), "bye").expect("known");
    gone.extend(s.tick());
    assert!(sound_edges(&gone).contains(&(addr(2), false)));
    assert!(s.api().sound(carried).is_none());
    assert!(s.api().sound(heard_by_one).is_some());
    let mut gone = s.api().kick(PlayerId(1), "bye").expect("known");
    gone.extend(s.tick());
    assert!(s.api().sound(heard_by_one).is_none());
}

#[test]
fn a_player_hears_only_the_nearest_sounds() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let mut sends = Vec::new();
    for i in 0..=MAX_SHOWN_SOUNDS {
        let (_, v) = s.api().add_sound(sound(offset(at, i as f32 * 2.0))).expect("valid");
        sends.extend(v);
    }
    let edges = sound_edges(&sends);
    let shows = edges.iter().filter(|&&(_, on)| on).count();
    assert_eq!(
        shows - (edges.len() - shows),
        MAX_SHOWN_SOUNDS,
        "the nearest stay played"
    );
}

#[test]
fn a_sound_is_refused_out_of_range_on_a_missing_entity_and_past_the_entity_limit() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let api_err = |s: &mut Session, p: SoundParams| s.api().add_sound(p).err();
    let bad_url = SoundParams {
        source: StreamSource::Url("http://192.168.1.1/a.mp3".into()),
        ..sound(at)
    };
    assert!(matches!(
        api_err(&mut s, bad_url),
        Some(ApiError::InvalidAudioStream(_))
    ));
    for volume in [-0.1, 1.1] {
        let bad = SoundParams { volume, ..sound(at) };
        assert!(matches!(api_err(&mut s, bad), Some(ApiError::InvalidAudioStream(_))));
    }
    for distance in [0.0, 500.5] {
        let bad = SoundParams { distance, ..sound(at) };
        assert!(matches!(api_err(&mut s, bad), Some(ApiError::InvalidAudioStream(_))));
    }
    assert_eq!(
        api_err(&mut s, sound([7000.0, 0.0, 0.0])),
        Some(ApiError::InvalidSoundPosition)
    );
    let far = SoundParams {
        pos: [0.0, 0.0, MAX_SOUND_OFFSET + 1.0],
        ..on(SoundEntity::Player(0))
    };
    assert!(matches!(api_err(&mut s, far), Some(ApiError::InvalidAudioStream(_))));
    assert_eq!(
        api_err(&mut s, on(SoundEntity::Vehicle(99))),
        Some(ApiError::VehicleNotFound(VehicleId(99)))
    );
    assert_eq!(
        api_err(&mut s, on(SoundEntity::Object(99))),
        Some(ApiError::ObjectNotFound(crate::sdk::ObjectId(99)))
    );
    assert_eq!(
        api_err(&mut s, on(SoundEntity::Actor(99))),
        Some(ApiError::ActorNotFound(crate::sdk::ActorId(99)))
    );
    let for_nobody = SoundParams {
        viewer: Some(PlayerId(9)),
        ..sound(at)
    };
    assert_eq!(api_err(&mut s, for_nobody), Some(ApiError::PlayerNotFound(PlayerId(9))));
    for _ in 0..MAX_SOUNDS_PER_ENTITY {
        s.api()
            .add_sound(on(SoundEntity::Player(0)))
            .expect("room on the player");
    }
    assert_eq!(
        api_err(&mut s, on(SoundEntity::Player(0))),
        Some(ApiError::TooManySounds(SoundLimit::Entity))
    );
}

#[test]
fn a_game_sound_follows_an_entity_only_as_a_world_sound_of_one_that_exists() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let car = car_at(&mut s, offset(at, 5.0));
    let send = s
        .api()
        .play_sound(PlayerId(0), 1130, SoundPlace::Entity(SoundEntity::Vehicle(car.0)))
        .expect("a world sound");
    assert!(matches!(
        send.packet,
        Outbound::PlaySound {
            sound: 1130,
            pos: None,
            attach_kind: ATTACH_VEHICLE,
            attach_id,
            ..
        } if attach_id == car.0
    ));
    assert_eq!(
        s.api()
            .play_sound(PlayerId(0), 1057, SoundPlace::Entity(SoundEntity::Vehicle(car.0)))
            .err(),
        Some(ApiError::SoundNotInWorld(1057))
    );
    assert_eq!(
        s.api()
            .play_sound(PlayerId(0), 1130, SoundPlace::Entity(SoundEntity::Vehicle(99)))
            .err(),
        Some(ApiError::VehicleNotFound(VehicleId(99)))
    );
}

#[test]
fn a_sound_on_an_entity_is_where_its_offset_turned_with_the_entity_puts_it() {
    let mut s = session();
    join_on_foot(&mut s, addr(1));
    let at = test_frame().pos;
    // 25 m east of the player: facing north, 20 m ahead is about 32 m away; facing west, 5 m away.
    let north = car_at(&mut s, offset(at, 25.0));
    let west = s
        .api()
        .add_vehicle(VehicleSpec {
            heading: 90.0,
            ..car_spec(offset(at, 25.0))
        })
        .expect("created")
        .0;
    s.tick();
    let ahead = |car: VehicleId| SoundParams {
        distance: 10.0,
        pos: [0.0, 20.0, 0.0],
        ..on(SoundEntity::Vehicle(car.0))
    };
    let (_, sends) = s.api().add_sound(ahead(north)).expect("valid");
    assert!(
        sound_edges(&sends).is_empty(),
        "about 32 m from a sound heard up to 10 m"
    );
    let (_, sends) = s.api().add_sound(ahead(west)).expect("valid");
    assert_eq!(sound_edges(&sends), vec![(addr(1), true)]);
}
