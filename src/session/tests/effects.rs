use super::*;
use crate::protocol::{ATTACH_NONE, ATTACH_PLAYER, MAX_EFFECT_DURATION_MS, MAX_EFFECT_OFFSET};
use crate::sdk::{
    Attach, EffectKind, EffectLimit, EffectOwner, EffectParams, MAX_EFFECTS, MAX_EFFECTS_PER_ENTITY,
    MAX_EFFECTS_PER_OWNER, MAX_SHOWN_EFFECTS,
};
use crate::test_support::{connect, join_on_foot};

const OWNER: EffectOwner = EffectOwner(1);

fn effect(pos: [f32; 3]) -> EffectParams {
    EffectParams {
        kind: EffectKind::Smoke,
        pos,
        attach: Attach::None,
        duration_ms: None,
        scope: WorldScope::default(),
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

// Effect shows (true) and hides (false) in `sends`, per recipient.
fn effect_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::EffectState { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

// The shown effect's (preset, pos, attach kind, attach id, remaining ms) for `to`.
fn shown_to(sends: &[Send], to: SocketAddr) -> Option<(u8, [f32; 3], u8, u32, u32)> {
    sends.iter().find_map(|send| match send.packet {
        Outbound::EffectState {
            active: true,
            effect,
            pos,
            attach_kind,
            attach_id,
            remaining_ms,
            ..
        } if send.to[0] == to => Some((effect, pos, attach_kind, attach_id, remaining_ms)),
        _ => None,
    })
}

// `join`, keeping what the spawn streams to the newcomer.
fn join_sends(s: &mut Session, a: SocketAddr) -> Vec<Send> {
    let peer = connect(s, a);
    let sp = s.api().spawn_point();
    s.api().spawn_player(peer.id, sp, 0, 1).expect("arm connect spawn");
    let mut sends = s.handle(Inbound::RequestSpawn, a);
    sends.extend(s.tick());
    sends
}

#[test]
fn an_effect_is_played_by_distance_and_scope_and_hidden_on_removal() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, sends) = s.api().add_effect(OWNER, effect(offset(at, 50.0))).expect("valid");
    assert_eq!(
        shown_to(&sends, addr(1)),
        Some((1, offset(at, 50.0), ATTACH_NONE, 0, 0))
    );
    sync_at(&mut s, 1, addr(1), offset(at, 500.0));
    assert_eq!(effect_edges(&s.tick()), vec![(addr(1), false)]);
    sync_at(&mut s, 2, addr(1), at);
    assert_eq!(effect_edges(&s.tick()), vec![(addr(1), true)]);
    let elsewhere = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(effect_edges(&elsewhere), vec![(addr(1), false)]);
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(effect_edges(&back), vec![(addr(1), true)]);
    let inside = EffectParams {
        scope: WorldScope {
            virtual_world: 0,
            interior: 3,
            instance: 0,
        },
        ..effect(at)
    };
    let (_, sends) = s.api().add_effect(OWNER, inside).expect("valid");
    assert!(effect_edges(&sends).is_empty(), "another interior is another scope");
    assert_eq!(
        effect_edges(&s.api().remove_effect(id).expect("known")),
        vec![(addr(1), false)]
    );
    assert_eq!(s.api().remove_effect(id), Err(ApiError::EffectNotFound(id)));
    assert!(s.api().effect(id).is_none());
}

#[test]
fn a_timed_effect_reaches_a_late_joiner_with_what_is_left_and_never_after_it_ends() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let timed = EffectParams {
        duration_ms: Some(10_000),
        ..effect(offset(at, 5.0))
    };
    let (id, sends) = s.api().add_effect(OWNER, timed).expect("valid");
    assert_eq!(shown_to(&sends, addr(1)).map(|e| e.4), Some(10_000));
    s.advance(Duration::from_millis(4_000));
    assert_eq!(s.api().effect(id).and_then(|e| e.duration_ms), Some(6_000));
    let late = join_sends(&mut s, addr(2));
    assert_eq!(shown_to(&late, addr(2)).map(|e| e.4), Some(6_000));
    s.advance(Duration::from_millis(6_000));
    let mut ended = effect_edges(&s.tick());
    ended.sort();
    assert_eq!(ended, vec![(addr(1), false), (addr(2), false)]);
    assert!(s.api().effect(id).is_none());
    assert_eq!(s.api().remove_effect(id), Err(ApiError::EffectNotFound(id)));
    let later = join_sends(&mut s, addr(3));
    assert!(effect_edges(&later).is_empty(), "an ended effect is never played again");
}

#[test]
fn an_effect_on_a_player_plays_for_it_and_its_watchers_and_goes_with_it() {
    let mut s = session();
    join_on_foot(&mut s, addr(1));
    join_on_foot(&mut s, addr(2));
    s.tick();
    let on_player = EffectParams {
        kind: EffectKind::Flare,
        pos: [0.0, 0.0, 1.0],
        attach: Attach::Player(0),
        ..effect([0.0; 3])
    };
    let (id, sends) = s.api().add_effect(OWNER, on_player).expect("valid");
    for to in [addr(1), addr(2)] {
        assert_eq!(shown_to(&sends, to), Some((3, [0.0, 0.0, 1.0], ATTACH_PLAYER, 0, 0)));
    }
    let mut gone = s.api().kick(PlayerId(0), "bye").expect("known");
    gone.extend(s.tick());
    assert!(effect_edges(&gone).contains(&(addr(2), false)));
    assert!(s.api().effect(id).is_none());
}

#[test]
fn an_effect_on_a_vehicle_goes_with_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let spec = crate::sdk::VehicleSpec {
        model: 596,
        pos: offset(at, 5.0),
        heading: 0.0,
        colors: [0, 0],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    let (car, _) = s.api().add_vehicle(spec).expect("created");
    s.tick();
    let on_car = EffectParams {
        attach: Attach::Vehicle(car.0),
        pos: [0.0, 2.0, 0.5],
        ..effect([0.0; 3])
    };
    let (id, sends) = s.api().add_effect(OWNER, on_car).expect("valid");
    assert!(shown_to(&sends, addr(1)).is_some());
    let removed = s.api().remove_vehicle(car).expect("known");
    assert!(effect_edges(&removed).contains(&(addr(1), false)));
    assert!(s.api().effect(id).is_none());
}

#[test]
fn an_effect_is_refused_out_of_range_on_a_missing_entity_and_past_the_limits() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let api_err = |s: &mut Session, p: EffectParams| s.api().add_effect(OWNER, p).err();
    assert_eq!(
        api_err(&mut s, effect([7000.0, 0.0, 0.0])),
        Some(ApiError::InvalidPosition)
    );
    assert_eq!(
        api_err(&mut s, effect([f32::NAN, 0.0, 0.0])),
        Some(ApiError::InvalidPosition)
    );
    let far = EffectParams {
        attach: Attach::Player(0),
        pos: [0.0, 0.0, MAX_EFFECT_OFFSET + 1.0],
        ..effect([0.0; 3])
    };
    assert!(matches!(api_err(&mut s, far), Some(ApiError::InvalidEffect(_))));
    for duration in [0, MAX_EFFECT_DURATION_MS + 1] {
        let bad = EffectParams {
            duration_ms: Some(duration),
            ..effect(at)
        };
        assert!(matches!(api_err(&mut s, bad), Some(ApiError::InvalidEffect(_))));
    }
    let nobody = EffectParams {
        attach: Attach::Player(9),
        ..effect([0.0; 3])
    };
    assert_eq!(api_err(&mut s, nobody), Some(ApiError::PlayerNotFound(PlayerId(9))));
    let on_player = EffectParams {
        attach: Attach::Player(0),
        ..effect([0.0; 3])
    };
    for _ in 0..MAX_EFFECTS_PER_ENTITY {
        s.api().add_effect(OWNER, on_player).expect("room on the player");
    }
    assert_eq!(
        api_err(&mut s, on_player),
        Some(ApiError::TooManyEffects(EffectLimit::Entity))
    );
    for _ in MAX_EFFECTS_PER_ENTITY..MAX_EFFECTS_PER_OWNER {
        s.api().add_effect(OWNER, effect(at)).expect("room of the resource");
    }
    assert_eq!(
        api_err(&mut s, effect(at)),
        Some(ApiError::TooManyEffects(EffectLimit::Owner))
    );
    s.api()
        .add_effect(EffectOwner(2), effect(at))
        .expect("another resource has room");
    let owners = (MAX_EFFECTS / MAX_EFFECTS_PER_OWNER) as u32;
    for owner in 2..=owners {
        let held = if owner == 2 { 1 } else { 0 };
        for _ in held..MAX_EFFECTS_PER_OWNER {
            s.api()
                .add_effect(EffectOwner(owner), effect(at))
                .expect("room on the server");
        }
    }
    assert_eq!(
        s.api().add_effect(EffectOwner(owners + 1), effect(at)).err(),
        Some(ApiError::TooManyEffects(EffectLimit::Server))
    );
}

#[test]
fn a_player_plays_only_the_nearest_effects_and_a_stop_takes_its_resource_s_ones() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let mut sends = Vec::new();
    for i in 0..=MAX_SHOWN_EFFECTS {
        let (_, v) = s.api().add_effect(OWNER, effect(offset(at, i as f32))).expect("valid");
        sends.extend(v);
    }
    let (other, v) = s.api().add_effect(EffectOwner(2), effect(at)).expect("valid");
    sends.extend(v);
    let edges = effect_edges(&sends);
    let shows = edges.iter().filter(|&&(_, on)| on).count();
    assert_eq!(
        shows - (edges.len() - shows),
        MAX_SHOWN_EFFECTS,
        "the nearest stay played"
    );
    let stopped = s.api().remove_effects_of(OWNER);
    let hides = effect_edges(&stopped).iter().filter(|&&(_, on)| !on).count();
    assert_eq!(
        hides,
        MAX_SHOWN_EFFECTS - 1,
        "every shown effect of the stopped resource"
    );
    assert!(s.api().effect(other).is_some());
}

#[test]
fn a_viewer_among_effects_at_one_distance_keeps_playing_the_same_ones_as_it_sways() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let ring = MAX_SHOWN_EFFECTS + 8;
    for i in 0..ring {
        let a = std::f32::consts::TAU * i as f32 / ring as f32;
        let pos = [at[0] + 15.0 * a.cos(), at[1] + 15.0 * a.sin(), at[2]];
        s.api().add_effect(OWNER, effect(pos)).expect("valid");
    }
    s.tick();
    for (seq, dx) in [(1, 0.3), (2, -0.3), (3, 0.6), (4, -0.6)] {
        sync_at(&mut s, seq, addr(1), offset(at, dx));
        assert!(effect_edges(&s.tick()).is_empty(), "swaying {dx} m changes nothing");
    }
    // Far enough, the nearest ones take over.
    sync_at(&mut s, 5, addr(1), offset(at, 12.0));
    assert!(!effect_edges(&s.tick()).is_empty());
}
