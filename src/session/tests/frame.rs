use super::*;

// --- readers and events from the frame ---------------------------------------------------

// `Frame::state` of a reloading weapon.
const WEAPON_STATE_RELOADING: u8 = 2;

// Past the interval after a change of three keys, the most these tests make at once between gaps.
const KEY_GAP: Duration = Duration::from_millis(160);

fn shot_hitting(order: u32, end: [f32; 3], hit: ShotHit) -> Inbound {
    Inbound::WeaponShot {
        order,
        weapon: 24,
        start: [1.0, 2.0, 3.0],
        end,
        props_rev: 0,
        hit,
    }
}

// One pass interval on, so the pass runs.
fn player_changes(s: &mut Session) -> (Vec<PlayerStateChange>, Vec<PlayerInteriorChange>) {
    s.advance(PLAYER_CHANGES_INTERVAL);
    taken_player_changes(s)
}

// What the pass found, as `event_dispatch` takes it.
fn taken_player_changes(s: &mut Session) -> (Vec<PlayerStateChange>, Vec<PlayerInteriorChange>) {
    s.observe_player_changes();
    (drain!(s, StateChange), drain!(s, InteriorChange))
}

fn states_of(changes: (Vec<PlayerStateChange>, Vec<PlayerInteriorChange>)) -> Vec<(u32, PlayerLifeState)> {
    changes.0.iter().map(|c| (c.player.0, c.current)).collect()
}

#[test]
fn readers_take_the_frame_of_a_living_player() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.advance(KEY_GAP); // the frame of the pair took the key budget
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            vel: [1.0, 0.0, 0.0],
            ducked: true,
            on_ground: false,
            cam: [0.0, 3.0, 4.0],
            keys: 0x0081,
            ..test_frame()
        },
    );
    let v = s.api().player(PlayerId(0)).expect("connected");
    assert_eq!(v.velocity, [STEPS_PER_SECOND, 0.0, 0.0], "m/s");
    assert!(v.ducked);
    assert!(!v.on_ground);
    assert_eq!(v.camera_front, [0.0, 0.6, 0.8], "unit length");
    assert_eq!(v.keys, 0x0081);
}

#[test]
fn readers_bound_what_a_hostile_frame_claims() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.advance(KEY_GAP); // the frame of the pair took the key budget
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            vel: [1e6, 0.0, 0.0],
            cam: [0.0, 3.0, 4.0],
            keys: 0xFFFC_0001,
            ..test_frame()
        },
    );
    let sends = s.handle(
        Inbound::PlayerSync {
            seq: 3,
            frame: Frame {
                vel: [1e6, 0.0, 0.0],
                cam: [0.0; 3],
                keys: 0xFFFC_0001,
                ..test_frame()
            },
        },
        addr(1),
    );
    let relayed = sends.iter().find_map(|sd| match &sd.packet {
        Outbound::RemotePlayerSync { frame, .. } => Some(frame.keys),
        _ => None,
    });
    assert_eq!(relayed, Some(0x0001), "the relay carries only the bits with a meaning");
    let v = s.api().player(PlayerId(0)).expect("connected");
    assert_eq!(
        v.velocity,
        [5.0 * STEPS_PER_SECOND, 0.0, 0.0],
        "the fastest a vehicle goes"
    );
    assert_eq!(v.camera_front, [0.0, 0.6, 0.8], "a zero camera keeps the last one");
    assert_eq!(v.keys, 0x0001, "only the bits with a meaning");
}

#[test]
fn vehicle_keys_reach_the_key_change_in_its_limits() {
    // enter_exit, handbrake, horn and nitro
    const KEYS: u32 = 1 << 10 | 1 << 14 | 1 << 15 | 1 << 17;
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let held = test_frame().keys;
    drain!(s, KeyChange);
    s.advance(KEY_GAP);
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            keys: held | KEYS,
            ..test_frame()
        },
    );
    assert_eq!(
        drain!(s, KeyChange),
        vec![PlayerKeyChange {
            player: PlayerId(0),
            previous: held,
            current: held | KEYS,
        }]
    );
    assert_eq!(s.api().player(PlayerId(0)).expect("connected").keys, held | KEYS);
    // Four keys took 200 ms: a release inside it waits for a frame past it.
    s.advance(Duration::from_millis(150));
    sync(&mut s, addr(1), 3, test_frame());
    assert!(drain!(s, KeyChange).is_empty(), "inside the interval of the change");
    s.advance(Duration::from_millis(60));
    sync(&mut s, addr(1), 4, test_frame());
    assert_eq!(
        drain!(s, KeyChange),
        vec![PlayerKeyChange {
            player: PlayerId(0),
            previous: held | KEYS,
            current: held,
        }]
    );
}

#[test]
fn a_corpse_frame_moves_no_reader_and_lets_the_keys_go() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.advance(KEY_GAP); // the frame of the pair took the key budget
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            keys: 0x0080,
            ..test_frame()
        },
    );
    drain!(s, KeyChange);
    s.advance(KEY_GAP);
    sync(
        &mut s,
        addr(1),
        3,
        Frame {
            alive: false,
            keys: 0x0080,
            vel: [1.0, 0.0, 0.0],
            ..test_frame()
        },
    );
    let v = s.api().player(PlayerId(0)).expect("connected");
    assert_eq!(v.keys, 0);
    assert_ne!(v.velocity, [STEPS_PER_SECOND, 0.0, 0.0]);
    assert_eq!(
        drain!(s, KeyChange),
        vec![PlayerKeyChange {
            player: PlayerId(0),
            previous: 0x0080,
            current: 0,
        }]
    );
}

#[test]
fn a_key_change_surfaces_once_per_transition() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.advance(KEY_GAP); // the frame of the pair took the key budget
    let keys = |keys| Frame { keys, ..test_frame() };
    sync(&mut s, addr(1), 2, keys(0x0020));
    drain!(s, KeyChange);
    s.advance(KEY_GAP);
    sync(&mut s, addr(1), 3, keys(0x0021));
    assert_eq!(
        drain!(s, KeyChange),
        vec![PlayerKeyChange {
            player: PlayerId(0),
            previous: 0x0020,
            current: 0x0021,
        }]
    );
    s.advance(KEY_GAP);
    sync(&mut s, addr(1), 4, keys(0x0021));
    assert!(drain!(s, KeyChange).is_empty(), "no change");
}

#[test]
fn key_spam_is_bounded_and_the_last_state_still_arrives() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let keys = |keys| Frame { keys, ..test_frame() };
    drain!(s, KeyChange);
    s.advance(KEY_GAP);
    let start = s.now();
    for seq in 2..202u32 {
        sync(&mut s, addr(1), seq, keys(if seq % 2 == 0 { 0x0020 } else { 0 }));
    }
    let budget = s.now().duration_since(start).as_millis() as usize / 50 + 1;
    let spam = drain!(s, KeyChange);
    assert!(spam.len() <= budget, "{} changes, budget {budget}", spam.len());
    // What the interval held back comes with the frames past it, so a released key does not stay down.
    s.advance(KEY_GAP);
    sync(&mut s, addr(1), 300, keys(0));
    s.advance(KEY_GAP);
    sync(&mut s, addr(1), 301, keys(0));
    assert_eq!(s.api().player(PlayerId(0)).expect("connected").keys, 0);
}

#[test]
fn a_tap_inside_the_key_interval_arrives_late_as_a_press_and_a_release() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let keys = |keys| Frame { keys, ..test_frame() };
    s.advance(KEY_GAP);
    sync(&mut s, addr(1), 2, keys(0));
    drain!(s, KeyChange);
    sync(&mut s, addr(1), 3, keys(0x0020));
    sync(&mut s, addr(1), 4, keys(0));
    assert!(drain!(s, KeyChange).is_empty(), "held back by the interval");
    s.advance(KEY_GAP);
    sync(&mut s, addr(1), 5, keys(0));
    s.advance(KEY_GAP);
    sync(&mut s, addr(1), 6, keys(0));
    let change = |previous, current| PlayerKeyChange {
        player: PlayerId(0),
        previous,
        current,
    };
    assert_eq!(drain!(s, KeyChange), vec![change(0, 0x0020), change(0x0020, 0)]);
}

#[test]
fn a_held_back_tap_does_not_outlive_a_pause() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let keys = |keys| Frame { keys, ..test_frame() };
    s.advance(KEY_GAP);
    sync(&mut s, addr(1), 2, keys(0));
    drain!(s, KeyChange);
    sync(&mut s, addr(1), 3, keys(0x0020));
    let paused = Frame {
        paused: true,
        ..keys(0)
    };
    sync(&mut s, addr(1), 4, paused);
    s.advance(KEY_GAP);
    sync(&mut s, addr(1), 5, paused);
    assert!(drain!(s, KeyChange).is_empty());
}

// The attacker holding 24 at `state`, echoing the inventory revision its `give_weapon` left.
fn weapon_frame(state: u8) -> Frame {
    Frame {
        weapon: 24,
        state,
        clip: 7,
        total: 100,
        weapon_rev: 1,
        ..test_frame()
    }
}

#[test]
fn a_reload_surfaces_once_per_start() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    sync(&mut s, addr(1), 2, weapon_frame(0));
    assert!(drain!(s, WeaponReload).is_empty());
    sync(&mut s, addr(1), 3, weapon_frame(WEAPON_STATE_RELOADING));
    assert_eq!(
        drain!(s, WeaponReload),
        vec![PlayerWeaponReload {
            player: PlayerId(0),
            weapon: 24,
        }]
    );
    sync(&mut s, addr(1), 4, weapon_frame(WEAPON_STATE_RELOADING));
    assert!(drain!(s, WeaponReload).is_empty(), "the same reload");
    sync(&mut s, addr(1), 5, weapon_frame(0));
    s.advance(Duration::from_millis(260));
    sync(&mut s, addr(1), 6, weapon_frame(WEAPON_STATE_RELOADING));
    assert_eq!(drain!(s, WeaponReload).len(), 1, "the next one");
}

#[test]
fn reload_flips_are_bounded() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    for seq in 2..102u32 {
        let state = if seq % 2 == 0 { WEAPON_STATE_RELOADING } else { 0 };
        sync(&mut s, addr(1), seq, weapon_frame(state));
    }
    assert_eq!(drain!(s, WeaponReload).len(), 1);
}

#[test]
fn a_reload_needs_the_held_clip_weapon_of_this_life_and_revision() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let reloading = weapon_frame(WEAPON_STATE_RELOADING);
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            weapon: 28,
            ..reloading
        },
    );
    assert!(drain!(s, WeaponReload).is_empty(), "not the weapon it holds");
    sync(
        &mut s,
        addr(1),
        3,
        Frame {
            weapon_rev: 0,
            ..reloading
        },
    );
    assert!(drain!(s, WeaponReload).is_empty(), "a frame from before the give");
    sync(
        &mut s,
        addr(1),
        4,
        Frame {
            alive: false,
            ..reloading
        },
    );
    assert!(drain!(s, WeaponReload).is_empty(), "a corpse");
}

#[test]
fn a_reload_counts_for_any_ranged_weapon_but_not_melee() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.api().give_weapon(PlayerId(0), 35, 5, true).expect("rocket launcher");
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            weapon: 35,
            weapon_rev: 2,
            ..weapon_frame(WEAPON_STATE_RELOADING)
        },
    );
    assert_eq!(drain!(s, WeaponReload).len(), 1, "not a hitscan weapon, still a reload");
    s.api().give_weapon(PlayerId(0), 4, 1, true).expect("knife");
    s.advance(Duration::from_millis(260));
    sync(
        &mut s,
        addr(1),
        3,
        Frame {
            weapon: 4,
            weapon_rev: 3,
            ..weapon_frame(WEAPON_STATE_RELOADING)
        },
    );
    assert!(drain!(s, WeaponReload).is_empty(), "a knife has nothing to reload");
}

#[test]
fn a_spectator_stays_spectating_through_its_death() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    player_changes(&mut s);
    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectating");
    assert_eq!(
        states_of(player_changes(&mut s)),
        vec![(0, PlayerLifeState::Spectating)]
    );
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 54,
            anim_group: DEFAULT_DEATH_POSE.1,
            anim: DEFAULT_DEATH_POSE.2,
        },
        addr(1),
    );
    assert!(states_of(player_changes(&mut s)).is_empty());
    assert_eq!(
        s.api().player_life_state(PlayerId(0)),
        Some(PlayerLifeState::Spectating)
    );
    s.api().reset_camera(PlayerId(0)).expect("own camera");
    assert_eq!(states_of(player_changes(&mut s)), vec![(0, PlayerLifeState::Dead)]);
}

#[test]
fn the_life_state_follows_spawn_seat_camera_and_death() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    assert_eq!(s.api().player_life_state(PlayerId(0)), Some(PlayerLifeState::PreSpawn));
    assert!(
        states_of(player_changes(&mut s)).is_empty(),
        "the grant alone changes nothing"
    );

    sync(&mut s, addr(1), 1, test_frame());
    sync(&mut s, addr(2), 1, test_frame());
    let mut started = states_of(player_changes(&mut s));
    started.sort_by_key(|c| c.0);
    assert_eq!(
        started,
        vec![(0, PlayerLifeState::OnFoot), (1, PlayerLifeState::OnFoot)]
    );
    assert!(states_of(player_changes(&mut s)).is_empty(), "one event per transition");

    let spec = crate::sdk::VehicleSpec {
        model: 411,
        pos: [1.0, 2.0, 3.0],
        heading: 0.0,
        colors: [0, 0],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    let (vehicle, _) = s.api().add_vehicle(spec).expect("created");
    s.api().put_player_in_vehicle(PlayerId(0), vehicle, 0).expect("seated");
    assert_eq!(states_of(player_changes(&mut s)), vec![(0, PlayerLifeState::Driver)]);
    s.api().put_player_in_vehicle(PlayerId(0), vehicle, 1).expect("seated");
    assert_eq!(states_of(player_changes(&mut s)), vec![(0, PlayerLifeState::Passenger)]);
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    assert_eq!(states_of(player_changes(&mut s)), vec![(0, PlayerLifeState::OnFoot)]);

    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectating");
    assert_eq!(
        states_of(player_changes(&mut s)),
        vec![(0, PlayerLifeState::Spectating)]
    );
    s.api().reset_camera(PlayerId(0)).expect("own camera");
    assert_eq!(states_of(player_changes(&mut s)), vec![(0, PlayerLifeState::OnFoot)]);

    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 54,
            anim_group: DEFAULT_DEATH_POSE.1,
            anim: DEFAULT_DEATH_POSE.2,
        },
        addr(1),
    );
    assert_eq!(states_of(player_changes(&mut s)), vec![(0, PlayerLifeState::Dead)]);
}

#[test]
fn a_change_and_its_reversal_within_a_pass_raise_nothing() {
    let mut s = session();
    let (_atk, _vic) = combat_pair(&mut s);
    player_changes(&mut s);
    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectating");
    s.advance(Duration::from_millis(1));
    assert!(taken_player_changes(&mut s).0.is_empty(), "the pass waits its interval");
    s.api().reset_camera(PlayerId(0)).expect("own camera");
    assert!(states_of(player_changes(&mut s)).is_empty());
}

#[test]
fn an_interior_change_surfaces_once() {
    let mut s = session();
    let (_atk, _vic) = combat_pair(&mut s);
    player_changes(&mut s);
    s.api().teleport(PlayerId(0), [1.0, 2.0, 3.0], 0.0, 5).expect("known");
    assert_eq!(
        player_changes(&mut s).1,
        vec![PlayerInteriorChange {
            player: PlayerId(0),
            previous: 0,
            current: 5,
        }]
    );
    assert!(player_changes(&mut s).1.is_empty(), "one event");
    s.api().teleport(PlayerId(0), [9.0, 2.0, 3.0], 0.0, 5).expect("known");
    assert!(player_changes(&mut s).1.is_empty(), "the same interior");
}

#[test]
fn ping_comes_from_acks_of_the_reliable_lane() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    assert_eq!(s.api().player_ping(PlayerId(0)), None, "no ack yet");
    s.api().set_wanted(PlayerId(0), 1).expect("delivered");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    assert!(s.api().player_ping(PlayerId(0)).is_some());
}

#[test]
fn an_ack_from_another_address_samples_no_ping() {
    let mut s = session();
    combat_pair(&mut s);
    s.api().set_wanted(PlayerId(0), 1).expect("delivered");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(9));
    assert_eq!(s.api().player_ping(PlayerId(0)), None);
}

#[test]
fn a_shot_names_what_it_hit_when_the_server_agrees() {
    let mut s = session();
    let (_, vic) = combat_pair(&mut s);
    let spec = crate::sdk::VehicleSpec {
        model: 411,
        pos: [1.0, 2.0, 3.0],
        heading: 0.0,
        colors: [0, 0],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    let (vehicle, _) = s.api().add_vehicle(spec).expect("created");
    s.tick();
    let end = [3.0, 2.0, 3.0];
    s.handle(
        shot_hitting(
            1,
            end,
            ShotHit::Player {
                id: 1,
                token: gen_of(vic),
            },
        ),
        addr(1),
    );
    assert_eq!(
        drain!(s, WeaponFire)[0].hit,
        Some(ShotTarget::Player(PlayerId(1))),
        "the victim stands within reach of the end"
    );
    s.advance(shot_gap());
    s.handle(
        shot_hitting(
            2,
            end,
            ShotHit::Vehicle {
                id: vehicle.0,
                epoch: 0,
            },
        ),
        addr(1),
    );
    assert_eq!(drain!(s, WeaponFire)[0].hit, Some(ShotTarget::Vehicle(vehicle)));
}

#[test]
fn a_false_hit_claim_keeps_the_shot_and_drops_the_claim() {
    let mut s = session();
    let (atk, vic) = combat_pair(&mut s);
    let (near_vehicle, _) = s
        .api()
        .add_vehicle(crate::sdk::VehicleSpec {
            model: 411,
            pos: [10.0, 2.0, 3.0],
            heading: 0.0,
            colors: [0, 0],
            clockwise: false,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("created");
    let (far_vehicle, _) = s
        .api()
        .add_vehicle(crate::sdk::VehicleSpec {
            model: 411,
            pos: [150.0, 2.0, 3.0],
            heading: 0.0,
            colors: [0, 0],
            clockwise: false,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("created");
    s.tick();
    let end = [10.0, 2.0, 3.0];
    for (order, hit) in [
        (
            1,
            ShotHit::Player {
                id: 0,
                token: gen_of(atk),
            },
        ), // itself
        (
            2,
            ShotHit::Player {
                id: 999,
                token: gen_of(vic),
            },
        ), // nobody
        (
            3,
            ShotHit::Player {
                id: 1,
                token: gen_of(vic).wrapping_add(1),
            },
        ), // an earlier occupant of the id
        (4, ShotHit::Vehicle { id: 4242, epoch: 0 }), // no such vehicle
        (
            5,
            ShotHit::Vehicle {
                id: far_vehicle.0,
                epoch: 0,
            },
        ), // nowhere near the ray's end
        (
            6,
            ShotHit::Vehicle {
                id: near_vehicle.0,
                epoch: 1,
            },
        ), // another life of it
    ] {
        s.advance(shot_gap());
        s.handle(shot_hitting(order, end, hit), addr(1));
        let fires = drain!(s, WeaponFire);
        assert_eq!(fires.len(), 1, "{hit:?}: the shot still counts");
        assert_eq!(fires[0].hit, None, "{hit:?}");
    }
}

// A barrel (reach 1.1 m) for the object hit tests, in the shooters' world unless told otherwise.
fn barrel(pos: [f32; 3]) -> crate::sdk::ObjectParams {
    crate::sdk::ObjectParams {
        model: 1225,
        pos,
        rot: [0.0; 3],
        stream_distance: 100.0,
        parent: None,
        viewer: None,
        scope: crate::sdk::WorldScope::default(),
        scale: 1.0,
        collision: true,
    }
}

// What the gamemode hears of one shot of the attacker ending at `end` that claims `object`.
fn object_claim(s: &mut Session, order: u32, end: [f32; 3], object: u32) -> Option<ShotTarget> {
    s.advance(shot_gap());
    s.handle(shot_hitting(order, end, ShotHit::Object { id: object }), addr(1));
    let fires = drain!(s, WeaponFire);
    assert_eq!(fires.len(), 1, "the shot counts whatever it claims");
    fires[0].hit
}

#[test]
fn a_shot_names_an_object_shown_to_the_shooter_within_its_reach() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let (target, _) = s.api().add_object(barrel([10.0, 2.0, 3.0])).expect("valid");
    assert_eq!(
        object_claim(&mut s, 1, [10.0, 2.9, 3.5], target.0),
        Some(ShotTarget::Object(target)),
        "on its side"
    );
    assert_eq!(
        object_claim(&mut s, 2, [10.0, 4.0, 3.0], target.0),
        None,
        "two meters off"
    );
    assert_eq!(object_claim(&mut s, 3, [10.0, 2.0, 3.0], 4242), None, "no such object");
}

#[test]
fn a_shot_at_a_replaced_object_reaches_as_far_as_its_replacement() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let (target, _) = s.api().add_object(barrel([10.0, 2.0, 3.0])).expect("valid");
    let compiled = crate::resource_models::CompiledModel {
        bytes: vec![1; 16],
        reach: 3.0,
        tuning: None,
        breakable: false,
        timed_or_moving: false,
        timed: false,
        material_names: Vec::new(),
        images: Vec::new(),
    };
    let model = crate::resource_models::DeclaredModel {
        name: "tank".to_string(),
        base: 3095,
        replaces: Some(1225),
        chosen: false,
        compiled,
    };
    let run =
        crate::client_files::ClientResource::with_models("city", 1, Vec::new(), vec![model], Vec::new(), Vec::new())
            .expect("valid");
    s.api().add_client_resource(std::sync::Arc::new(run)).expect("fits");
    // 2.5 m off: past the barrel's 1.1 m, within the replacement's 3 m.
    assert_eq!(
        object_claim(&mut s, 1, [10.0, 4.5, 3.0], target.0),
        Some(ShotTarget::Object(target)),
        "on the replacement's edge"
    );
    assert_eq!(
        object_claim(&mut s, 2, [10.0, 6.0, 3.0], target.0),
        None,
        "past the replacement"
    );
    s.api().remove_client_resource("city");
    assert_eq!(
        object_claim(&mut s, 3, [10.0, 4.5, 3.0], target.0),
        None,
        "the game's model again"
    );
}

#[test]
fn a_broken_object_takes_a_claim_only_from_before_it_broke() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let (target, _) = s.api().add_object(barrel([10.0, 2.0, 3.0])).expect("valid");
    s.api().set_object_broken(target, true).expect("breakable");
    assert_eq!(
        object_claim(&mut s, 1, [10.0, 2.9, 3.5], target.0),
        Some(ShotTarget::Object(target)),
        "fired before the shooter saw it break"
    );
    // Past the shooter's view: its copy holds the barrel without collision.
    s.advance(Duration::from_millis(700));
    assert_eq!(object_claim(&mut s, 2, [10.0, 2.9, 3.5], target.0), None);
    s.api().set_object_broken(target, false).expect("breakable");
    assert_eq!(
        object_claim(&mut s, 3, [10.0, 2.9, 3.5], target.0),
        Some(ShotTarget::Object(target)),
        "whole again"
    );
}

#[test]
fn an_object_claim_needs_the_object_shown_to_the_shooter() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let elsewhere = crate::sdk::WorldScope {
        virtual_world: 7,
        interior: 0,
        instance: 0,
    };
    let (other_world, _) = s
        .api()
        .add_object(crate::sdk::ObjectParams {
            scope: elsewhere,
            ..barrel([10.0, 2.0, 3.0])
        })
        .expect("valid");
    let (beyond_stream, _) = s
        .api()
        .add_object(crate::sdk::ObjectParams {
            stream_distance: 5.0,
            ..barrel([14.0, 2.0, 3.0])
        })
        .expect("valid");
    let (private, _) = s
        .api()
        .add_object(crate::sdk::ObjectParams {
            viewer: Some(PlayerId(1)),
            ..barrel([12.0, 2.0, 3.0])
        })
        .expect("valid");
    assert_eq!(
        object_claim(&mut s, 1, [10.0, 2.0, 3.0], other_world.0),
        None,
        "another world"
    );
    assert_eq!(
        object_claim(&mut s, 2, [14.0, 2.0, 3.0], beyond_stream.0),
        None,
        "not streamed"
    );
    assert_eq!(
        object_claim(&mut s, 3, [12.0, 2.0, 3.0], private.0),
        None,
        "shown to another"
    );
}

#[test]
fn an_object_claim_follows_its_parent_and_never_holds_on_a_bone() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    // The victim stands at [1, 2, 3].
    let (worn, _) = s
        .api()
        .add_object(crate::sdk::ObjectParams {
            parent: Some(crate::sdk::ObjectParentId::Player(PlayerId(1))),
            ..barrel([0.0, 0.0, 2.0])
        })
        .expect("valid");
    let (on_bone, _) = s
        .api()
        .add_object(crate::sdk::ObjectParams {
            parent: Some(crate::sdk::ObjectParentId::PlayerBone(
                PlayerId(1),
                crate::sdk::PedBone::Head,
            )),
            ..barrel([0.0, 0.0, 0.0])
        })
        .expect("valid");
    assert_eq!(
        object_claim(&mut s, 1, [1.0, 2.0, 5.0], worn.0),
        Some(ShotTarget::Object(worn)),
        "over the wearer"
    );
    assert_eq!(
        object_claim(&mut s, 2, [1.0, 20.0, 5.0], worn.0),
        None,
        "far from the wearer"
    );
    assert_eq!(
        object_claim(&mut s, 3, [1.0, 2.0, 3.6], on_bone.0),
        None,
        "a bone holds it without collision"
    );
}

#[test]
fn an_object_on_a_vehicle_reaches_by_a_former_size_only_where_the_vehicle_was() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let (a, b) = ([10.0, 2.0, 3.0], [70.0, 2.0, 3.0]);
    let (vehicle, _) = s
        .api()
        .add_vehicle(crate::sdk::VehicleSpec {
            model: 411,
            pos: a,
            heading: 0.0,
            colors: [0, 0],
            clockwise: false,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("created");
    // A pad of reach 6.4 m, 64 m at ten times its size.
    let (pad, _) = s
        .api()
        .add_object(crate::sdk::ObjectParams {
            model: 3095,
            parent: Some(crate::sdk::ObjectParentId::Vehicle(vehicle)),
            ..barrel([0.0; 3])
        })
        .expect("valid");
    s.api().set_object_scale(pad, 10.0).expect("scalable");
    s.tick();
    s.advance(Duration::from_millis(100));
    s.api().set_object_scale(pad, 1.0).expect("scalable");
    // Driven from `a` to `b` between two of its frames, and shrunk halfway, at [40, 2, 3].
    s.advance(Duration::from_millis(100));
    let level = [0.0, 0.0, 0.0, 1.0];
    s.set_vehicle_path_for_test(
        vehicle.0,
        &[(Duration::from_millis(200), a, level), (Duration::ZERO, b, level)],
    );
    s.tick();
    assert_eq!(
        object_claim(&mut s, 1, [10.0, 102.0, 3.0], pad.0),
        Some(ShotTarget::Object(pad)),
        "within the large size around where it stood large"
    );
    assert_eq!(
        object_claim(&mut s, 2, [150.0, 2.0, 3.0], pad.0),
        None,
        "the large size never went past where it shrank"
    );
}

#[test]
fn an_object_on_a_vehicle_reaches_by_a_former_size_nowhere_after_a_teleport() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let (vehicle, _) = s
        .api()
        .add_vehicle(crate::sdk::VehicleSpec {
            model: 411,
            pos: [10.0, 2.0, 3.0],
            heading: 0.0,
            colors: [0, 0],
            clockwise: false,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("created");
    // A pad of reach 6.4 m, 64 m at ten times its size.
    let (pad, _) = s
        .api()
        .add_object(crate::sdk::ObjectParams {
            model: 3095,
            parent: Some(crate::sdk::ObjectParentId::Vehicle(vehicle)),
            ..barrel([0.0; 3])
        })
        .expect("valid");
    s.api().set_object_scale(pad, 10.0).expect("scalable");
    s.tick();
    s.advance(Duration::from_millis(100));
    s.api().set_object_scale(pad, 1.0).expect("scalable");
    s.advance(Duration::from_millis(100));
    s.api().set_vehicle_position(vehicle, [70.0, 2.0, 3.0]).expect("moved");
    s.tick();
    assert_eq!(
        object_claim(&mut s, 1, [120.0, 2.0, 3.0], pad.0),
        None,
        "the large size shrank before the vehicle got there"
    );
    assert_eq!(
        object_claim(&mut s, 2, [110.0, 2.0, 3.0], pad.0),
        Some(ShotTarget::Object(pad)),
        "within the small size there"
    );
}

#[test]
fn a_moving_object_counts_along_the_way_the_shooter_saw() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let (target, _) = s.api().add_object(barrel([10.0, 2.0, 3.0])).expect("valid");
    s.api()
        .move_object(target, [10.0, 40.0, 3.0], None, 1000)
        .expect("moves");
    s.advance(Duration::from_millis(200));
    // Where it stood at the start of the move, within the shooter's view of it.
    assert_eq!(
        object_claim(&mut s, 1, [10.0, 2.0, 3.0], target.0),
        Some(ShotTarget::Object(target))
    );
    assert_eq!(
        object_claim(&mut s, 2, [10.0, 40.0, 3.0], target.0),
        None,
        "not there yet"
    );
}

#[test]
fn a_hit_claim_needs_a_living_shown_player_near_the_end_of_the_ray() {
    let mut s = session();
    let (_, vic) = combat_pair(&mut s);
    // Out of reach of the ray's end.
    s.advance(shot_gap());
    s.handle(
        shot_hitting(
            1,
            [40.0, 2.0, 3.0],
            ShotHit::Player {
                id: 1,
                token: gen_of(vic),
            },
        ),
        addr(1),
    );
    assert_eq!(drain!(s, WeaponFire)[0].hit, None, "too far");
    // In another world, so not shown.
    s.api().set_virtual_world(PlayerId(1), 7).expect("world");
    s.advance(shot_gap());
    s.handle(
        shot_hitting(
            2,
            [10.0, 2.0, 3.0],
            ShotHit::Player {
                id: 1,
                token: gen_of(vic),
            },
        ),
        addr(1),
    );
    assert_eq!(drain!(s, WeaponFire)[0].hit, None, "other scope");
    s.api().set_virtual_world(PlayerId(1), 0).expect("world");
    // Dead.
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 54,
            anim_group: DEFAULT_DEATH_POSE.1,
            anim: DEFAULT_DEATH_POSE.2,
        },
        addr(2),
    );
    s.advance(shot_gap());
    s.handle(
        shot_hitting(
            3,
            [10.0, 2.0, 3.0],
            ShotHit::Player {
                id: 1,
                token: gen_of(vic),
            },
        ),
        addr(1),
    );
    assert_eq!(drain!(s, WeaponFire)[0].hit, None, "dead");
}

fn aiming_at(target: u16) -> Frame {
    Frame {
        aim_target: target,
        cam: [1.0, 0.0, 0.0],
        ..test_frame()
    }
}

#[test]
fn the_aim_target_is_a_shown_living_player_on_the_camera_ray() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    sync(
        &mut s,
        addr(2),
        1,
        Frame {
            pos: [30.0, 2.0, 3.0],
            ..test_frame()
        },
    );
    sync(&mut s, addr(1), 2, aiming_at(1));
    assert_eq!(s.api().player_aim_target(PlayerId(0)), Some(PlayerId(1)));
    sync(&mut s, addr(1), 3, aiming_at(NO_AIM_TARGET));
    assert_eq!(s.api().player_aim_target(PlayerId(0)), None, "stopped aiming");
}

#[test]
fn a_false_aim_claim_reads_as_none() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    sync(&mut s, addr(1), 2, aiming_at(0));
    assert_eq!(s.api().player_aim_target(PlayerId(0)), None, "itself");
    sync(&mut s, addr(1), 3, aiming_at(999));
    assert_eq!(s.api().player_aim_target(PlayerId(0)), None, "nobody");
    sync(
        &mut s,
        addr(2),
        1,
        Frame {
            pos: [1.0, 80.0, 3.0],
            ..test_frame()
        },
    );
    sync(&mut s, addr(1), 4, aiming_at(1));
    assert_eq!(s.api().player_aim_target(PlayerId(0)), None, "off the ray");
}

#[test]
fn the_aim_target_goes_with_its_death_scope_and_the_aimers_freeze() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    sync(&mut s, addr(1), 2, aiming_at(1));
    s.api().set_virtual_world(PlayerId(1), 7).expect("world");
    assert_eq!(
        s.api().player_aim_target(PlayerId(0)),
        None,
        "out of the stream, read at once"
    );
    s.api().set_virtual_world(PlayerId(1), 0).expect("world");
    assert_eq!(s.api().player_aim_target(PlayerId(0)), Some(PlayerId(1)));
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 54,
            anim_group: DEFAULT_DEATH_POSE.1,
            anim: DEFAULT_DEATH_POSE.2,
        },
        addr(2),
    );
    assert_eq!(s.api().player_aim_target(PlayerId(0)), None, "dead");
    s.api().set_frozen(PlayerId(0), true).expect("frozen");
    sync(&mut s, addr(1), 3, aiming_at(1));
    assert_eq!(s.api().player_aim_target(PlayerId(0)), None, "frozen");
}

#[test]
fn a_later_occupant_of_the_id_is_not_the_aim_target() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    sync(&mut s, addr(1), 2, aiming_at(1));
    assert_eq!(s.api().player_aim_target(PlayerId(0)), Some(PlayerId(1)));
    s.closed(addr(2));
    join(&mut s, addr(3));
    sync(&mut s, addr(3), 1, test_frame());
    assert_eq!(
        s.api().player(PlayerId(1)).map(|p| p.id),
        Some(PlayerId(1)),
        "the id went to the newcomer"
    );
    assert_eq!(
        s.api().player_aim_target(PlayerId(0)),
        None,
        "before the aimer's next frame"
    );
}

#[test]
fn the_aimers_own_death_freeze_and_pause_end_its_target_at_once() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    sync(&mut s, addr(1), 2, aiming_at(1));
    s.api().set_frozen(PlayerId(0), true).expect("frozen");
    assert_eq!(s.api().player_aim_target(PlayerId(0)), None, "frozen, no frame since");
    s.api().set_frozen(PlayerId(0), false).expect("thawed");
    assert_eq!(
        s.api().player_aim_target(PlayerId(0)),
        None,
        "a thaw brings nothing back"
    );
    sync(&mut s, addr(1), 3, aiming_at(1));
    assert_eq!(
        s.api().player_aim_target(PlayerId(0)),
        Some(PlayerId(1)),
        "a fresh frame does"
    );
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 54,
            anim_group: DEFAULT_DEATH_POSE.1,
            anim: DEFAULT_DEATH_POSE.2,
        },
        addr(1),
    );
    assert_eq!(s.api().player_aim_target(PlayerId(0)), None, "dead, no frame since");
}

#[test]
fn a_chord_flood_is_bounded_per_key() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    drain!(s, KeyChange);
    s.advance(KEY_GAP);
    let start = s.now();
    for seq in 2..202u32 {
        let keys = if seq % 2 == 0 { FRAME_KEYS } else { 0 };
        sync(&mut s, addr(1), seq, Frame { keys, ..test_frame() });
    }
    let budget = s.now().duration_since(start).as_millis() as u32 / 50 + FRAME_KEYS.count_ones();
    let dispatches: u32 = drain!(s, KeyChange)
        .iter()
        .map(|c| (c.previous ^ c.current).count_ones())
        .sum();
    assert!(dispatches <= budget, "{dispatches} key events, budget {budget}");
}

#[test]
fn squares_that_overflow_keep_the_last_velocity_and_camera() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            vel: [1.0, 0.0, 0.0],
            cam: [0.0, 1.0, 0.0],
            ..test_frame()
        },
    );
    sync(
        &mut s,
        addr(1),
        3,
        Frame {
            vel: [3e19, 0.0, 0.0],
            cam: [3e19, 0.0, 0.0],
            ..test_frame()
        },
    );
    let v = s.api().player(PlayerId(0)).expect("connected");
    assert_eq!(v.velocity, [STEPS_PER_SECOND, 0.0, 0.0]);
    assert_eq!(v.camera_front, [0.0, 1.0, 0.0]);
}

#[test]
fn a_stealth_kill_needs_a_victim_whose_spawn_is_confirmed() {
    let mut s = session();
    join(&mut s, addr(1));
    let vic = join(&mut s, addr(2)).token; // granted, its first frame still owed
    sync(&mut s, addr(1), 1, stealth_frame([0.0, -1.0, 0.0], 0.0));
    s.api().give_weapon(PlayerId(0), 4, 1, true).expect("arm the knife");
    s.handle(stealth_request(1, 1, gen_of(vic)), addr(1));
    assert!(drain!(s, StealthKill).is_empty());
}

#[test]
fn a_paused_player_holds_no_keys_whatever_its_frames_say() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.advance(KEY_GAP);
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            keys: 0x0080,
            ..test_frame()
        },
    );
    drain!(s, KeyChange);
    // The pause edge lets go at once, within the key interval, whatever the hostile frame claims.
    sync(
        &mut s,
        addr(1),
        3,
        Frame {
            paused: true,
            keys: 0x0080,
            ..test_frame()
        },
    );
    assert_eq!(
        drain!(s, KeyChange),
        vec![PlayerKeyChange {
            player: PlayerId(0),
            previous: 0x0080,
            current: 0,
        }]
    );
    assert_eq!(s.api().player(PlayerId(0)).expect("connected").keys, 0);
    s.advance(KEY_GAP);
    sync(
        &mut s,
        addr(1),
        4,
        Frame {
            paused: true,
            keys: 0x0001,
            ..test_frame()
        },
    );
    assert!(drain!(s, KeyChange).is_empty(), "no key goes down during the pause");
}

#[test]
fn a_freeze_lets_the_keys_go_once_and_a_thaw_brings_nothing_back() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.advance(KEY_GAP);
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            keys: 0x0080,
            ..test_frame()
        },
    );
    drain!(s, KeyChange);
    s.api().set_frozen(PlayerId(0), true).expect("frozen");
    assert_eq!(s.api().player(PlayerId(0)).expect("connected").keys, 0, "frozen");
    s.api().set_frozen(PlayerId(0), false).expect("thawed");
    assert_eq!(
        s.api().player(PlayerId(0)).expect("connected").keys,
        0,
        "thawed, no frame since"
    );
    player_changes(&mut s);
    let release = PlayerKeyChange {
        player: PlayerId(0),
        previous: 0x0080,
        current: 0,
    };
    assert_eq!(drain!(s, KeyChange), vec![release], "the pass carries it");
    player_changes(&mut s);
    assert!(drain!(s, KeyChange).is_empty(), "once");
}

#[test]
fn a_death_lets_the_keys_go_and_the_release_precedes_a_fresh_press() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.advance(KEY_GAP);
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            keys: 0x0080,
            ..test_frame()
        },
    );
    drain!(s, KeyChange);
    s.api().set_frozen(PlayerId(0), true).expect("frozen");
    s.api().set_frozen(PlayerId(0), false).expect("thawed");
    s.advance(KEY_GAP);
    sync(
        &mut s,
        addr(1),
        3,
        Frame {
            keys: 0x0080,
            ..test_frame()
        },
    );
    let changes: Vec<(u32, u32)> = drain!(s, KeyChange).iter().map(|c| (c.previous, c.current)).collect();
    assert_eq!(changes, vec![(0x0080, 0), (0, 0x0080)]);
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 54,
            anim_group: DEFAULT_DEATH_POSE.1,
            anim: DEFAULT_DEATH_POSE.2,
        },
        addr(1),
    );
    assert_eq!(s.api().player(PlayerId(0)).expect("connected").keys, 0, "dead");
}

#[test]
fn a_paused_frame_fires_nothing_and_relays_no_keys() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.api().give_weapon(PlayerId(0), 37, 500, true).expect("flamethrower");
    let total = |s: &mut Session| s.api().player(PlayerId(0)).unwrap().weapon(37).unwrap().total_ammo;
    let firing = |paused| Frame {
        paused,
        weapon: 37,
        keys: KEY_FIRE,
        ..test_frame()
    };
    let start = total(&mut s);
    let sends = s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: firing(true),
        },
        addr(1),
    );
    let relayed = sends.iter().find_map(|sd| match &sd.packet {
        Outbound::RemotePlayerSync { frame, .. } => Some(frame.keys),
        _ => None,
    });
    assert_eq!(relayed, Some(0));
    s.advance(Duration::from_millis(300));
    sync(&mut s, addr(1), 3, firing(true));
    assert_eq!(total(&mut s), start, "no ammo spent under the menu");
}

#[test]
fn a_reload_under_the_menu_raises_nothing_then_or_after() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    let reloading = weapon_frame(WEAPON_STATE_RELOADING);
    sync(
        &mut s,
        addr(1),
        2,
        Frame {
            paused: true,
            ..reloading
        },
    );
    assert!(drain!(s, WeaponReload).is_empty(), "paused");
    s.advance(Duration::from_millis(1010)); // past the pause edge limit
    sync(&mut s, addr(1), 3, reloading);
    assert!(drain!(s, WeaponReload).is_empty(), "the same reload, resumed");
}

#[test]
fn the_aim_target_is_not_relayed() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let sends = s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: aiming_at(1),
        },
        addr(1),
    );
    let relayed = sends
        .iter()
        .find_map(|sd| match &sd.packet {
            Outbound::RemotePlayerSync { frame, .. } => Some(frame.aim_target),
            _ => None,
        })
        .expect("relayed");
    assert_eq!(relayed, NO_AIM_TARGET);
}

#[test]
fn a_refused_stealth_kill_changes_nothing_but_the_cadence() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    let sends = s.handle(stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_rejected(&sends, addr(1), 1);
    let kills = drain!(s, StealthKill);
    assert_eq!(kills.len(), 1);
    assert!(s.api().resolve_stealth_kill(kills[0], false).is_empty());
    assert!(drain!(s, StealthKill).is_empty());
    // No victim reservation: a kill by another attacker would go through. The attacker's own next ask is too soon, so
    // a client cannot flood the refusable event.
    s.handle(stealth_request(2, 1, gen_of(vic)), addr(1));
    assert!(drain!(s, StealthKill).is_empty(), "within the cadence");
}

#[test]
fn an_allowed_stealth_kill_whose_rules_stopped_holding_is_dropped() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    s.handle(stealth_request(1, 1, gen_of(vic)), addr(1));
    let kills = drain!(s, StealthKill);
    // A handler moved the victim to another world and still let the kill through.
    s.api().set_virtual_world(PlayerId(1), 7).expect("world");
    assert!(s.api().resolve_stealth_kill(kills[0], true).is_empty());
}

// --- inbound authority audit -----------------------------------------------

#[test]
fn a_driver_cannot_lock_its_vehicle_and_an_unchanged_param_is_not_resent() {
    use crate::protocol::{VEHICLE_CONTROL_LIGHTS, VEHICLE_CONTROL_LOCK};
    use crate::sdk::VehicleParam;
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2));
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let control = |s: &mut Session, event_id: u32, control: u8| {
        s.handle(
            Inbound::VehicleControl {
                event_id,
                vehicle_id: vid,
                control,
                value: true,
            },
            addr(1),
        );
        drain!(s, VehicleControl)
    };
    assert!(
        control(&mut s, 2, VEHICLE_CONTROL_LOCK).is_empty(),
        "the lock is the gamemode's"
    );
    assert_eq!(control(&mut s, 3, VEHICLE_CONTROL_LIGHTS).len(), 1);
    let first = s
        .api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Lights, true)
        .unwrap();
    assert!(!first.is_empty());
    let again = s
        .api()
        .set_vehicle_param(VehicleId(vid), VehicleParam::Lights, true)
        .unwrap();
    assert!(again.is_empty(), "lights already on: nothing to tell anyone");
}

#[test]
fn a_player_gets_into_a_vehicle_only_from_beside_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let vid = infernus_at_spawn(&mut s);
    let far = offset_from_spawn(&mut s, 40.0);
    sync_pos(&mut s, 2, addr(1), far);
    let sends = enter(&mut s, addr(1), 1, vid, 0);
    assert!(occupancy(&sends).iter().all(|o| o.3 != OCCUPANCY_ENTER), "40 m away");
    let near = offset_from_spawn(&mut s, 3.0);
    sync_pos(&mut s, 3, addr(1), near);
    let sends = enter(&mut s, addr(1), 2, vid, 0);
    assert!(occupancy(&sends).contains(&(addr(1), 0, 0, OCCUPANCY_ENTER)));
}

#[test]
fn a_frame_beyond_full_vitals_reads_back_and_relays_capped() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let sends = s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: Frame {
                hp: 1.0e9,
                armor: -50.0,
                ..test_frame()
            },
        },
        addr(1),
    );
    let view = s.api().player(PlayerId(0)).unwrap();
    assert_eq!((view.health, view.armor), (MAX_VITAL_SET, 0.0));
    let relayed = relayed_frame(&sends);
    assert_eq!((relayed.hp, relayed.armor), (MAX_VITAL_SET, 0.0));
}

#[test]
fn no_death_or_respawn_before_the_connect_spawn() {
    let mut s = session();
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
    let Outbound::ServerHello { .. } = sends[0].packet else {
        panic!("expected ServerHello");
    };
    join(&mut s, addr(2));
    let sends = s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    assert!(
        !sends
            .iter()
            .any(|snd| matches!(snd.packet, Outbound::PlayerWasted { .. }))
    );
    assert!(drain!(s, Death).is_empty());
    s.advance(MIN_RESPAWN_TIME);
    assert!(s.handle(Inbound::RespawnRequest, addr(1)).is_empty());
}

#[test]
fn a_dead_player_neither_moves_nor_touches_nor_syncs() {
    let mut s = session();
    touch_player(&mut s); // id 0 at [1,2,3]
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos: [1.0, 2.0, 3.0],
            ..PickupSpec::default()
        })
        .expect("valid pickup");
    s.tick();
    kill(&mut s, addr(1));
    // The corpse claims another place in its frame: the server keeps where the player died.
    s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: Frame {
                alive: false,
                pos: [500.0, 500.0, 10.0],
                ..test_frame()
            },
        },
        addr(1),
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, [1.0, 2.0, 3.0]);
    touch(&mut s, 2, pid);
    assert!(drain!(s, PickupTouch).is_empty(), "a corpse picks nothing up");

    // Nor does a dead player sync a vehicle by it.
    let vid = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos: [3.0, 2.0, 3.0],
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
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), None);
}

#[test]
fn a_connect_needs_a_clean_unique_name() {
    let mut s = session();
    let hello_as = |s: &mut Session, a: SocketAddr, name: &[u8]| {
        let mut n = [0u8; NAME_LEN];
        n[..name.len()].copy_from_slice(name);
        s.client_hello(
            &crate::session::Hello {
                version: PROTOCOL_VERSION,
                name: n,
                binding: crate::test_support::TEST_BINDING,
                password_proof: [0; 32],
                credential: crate::protocol::HelloCredential::NONE,
            },
            a,
        )
        .iter()
        .any(|send| matches!(send.packet, Outbound::ServerHello { .. }))
    };
    assert!(!hello_as(&mut s, addr(1), b"ab"), "too short");
    assert!(!hello_as(&mut s, addr(1), b"bad\nname"), "a control character");
    assert!(
        !hello_as(&mut s, addr(1), "ad\u{202E}min".as_bytes()),
        "a bidi override"
    );
    assert!(!hello_as(&mut s, addr(1), b"ok\0hidden"), "bytes after the NUL");
    assert!(!hello_as(&mut s, addr(1), b" padded"), "surrounding whitespace");
    assert!(!hello_as(&mut s, addr(1), &[0xFF, 0xFE, 0x41]), "not UTF-8");
    assert!(hello_as(&mut s, addr(1), "Игрок_1".as_bytes()));
    assert!(
        !hello_as(&mut s, addr(2), "игрок_1".as_bytes()),
        "taken, whatever the case"
    );
    let view = s.api().player(PlayerId(0)).unwrap();
    assert_eq!(&view.name[.."Игрок_1".len()], "Игрок_1".as_bytes());
}

#[test]
fn commands_and_chat_are_cleaned_and_flood_is_capped() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(
        Inbound::ClientCommand {
            event_id: 1,
            text: chat_text("kick\n[SERVER] fake\u{200B}line"),
        },
        addr(1),
    );
    assert_eq!(drain!(s, Command)[0].text, "kick[SERVER] fakeline");
    s.handle(
        Inbound::ClientCommand {
            event_id: 2,
            text: chat_text(" \u{202E} "),
        },
        addr(1),
    );
    assert!(drain!(s, Command).is_empty(), "nothing left once cleaned");

    let lines = (3..20)
        .filter(|&event_id| chat_to(&send_chat(&mut s, event_id, addr(1), chat_text("spam")), addr(1)).is_some())
        .count();
    assert!((5..=6).contains(&lines), "a burst passes, a flood does not: {lines}");
}

#[test]
fn a_frame_outside_the_world_is_dropped_and_vehicle_flags_are_masked() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    for (seq, frame) in [
        (
            1,
            Frame {
                pos: [1.0e7, 0.0, 0.0],
                ..test_frame()
            },
        ),
        (
            2,
            Frame {
                parachute_stage: 9,
                ..test_frame()
            },
        ),
    ] {
        assert!(s.handle(Inbound::PlayerSync { seq, frame }, addr(1)).is_empty());
    }

    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let mut st = driving_state(s.api().spawn_point().pos);
    st.flags = 0xF1;
    let sends = vehicle_frame(&mut s, addr(1), vid, st);
    assert_eq!(relayed_states(&sends)[0].flags, 0x01);
}

// The relays of id 0's frames in `sends`.
fn frame_relays(sends: &[Send]) -> usize {
    recipients(sends, |p| matches!(p, Outbound::RemotePlayerSync { id: 0, .. })).len()
}

#[test]
fn a_loop_behind_relays_each_viewer_one_in_its_share_of_the_frames_and_every_edge() {
    let mut s = session();
    let at = [0.0, 0.0, 10.0];
    for n in 1..=5 {
        join(&mut s, addr(n));
        s.place_for_test(&addr(n), at);
    }
    for n in 1..=5 {
        send_frame(&mut s, addr(n), 1, frame_at(at));
    }
    s.tick();
    s.set_frame_share(2);
    let mut got: HashMap<SocketAddr, usize> = HashMap::new();
    for seq in 2..=11 {
        s.advance(Duration::from_millis(100));
        let sends = send_frame(&mut s, addr(1), seq, frame_at(at));
        for to in recipients(&sends, |p| matches!(p, Outbound::RemotePlayerSync { id: 0, .. })) {
            *got.entry(to).or_default() += 1;
        }
    }
    assert_eq!(got.len(), 4, "{got:?}");
    assert!(
        got.values().all(|&n| n == 5),
        "half of the frames for each viewer: {got:?}"
    );
    // A change of a key only the server reads stays in the share, and the relay leaves that key out.
    let horn = Frame {
        keys: frame_at(at).keys | 1 << 15,
        ..frame_at(at)
    };
    let mut relays = Vec::new();
    for (seq, frame) in [(12, horn), (13, frame_at(at))] {
        s.advance(Duration::from_millis(100));
        relays.extend(send_frame(&mut s, addr(1), seq, frame));
    }
    assert_eq!(frame_relays(&relays), 4, "one of the two frames for each viewer");
    assert!(relays.iter().all(|send| match send.packet {
        Outbound::RemotePlayerSync { frame, .. } => frame.keys == frame_at(at).keys,
        _ => true,
    }));
    // A frame that changes what a viewer replays as an edge reaches every viewer.
    s.advance(Duration::from_millis(100));
    let pressed = Frame {
        keys: 1,
        ..frame_at(at)
    };
    assert_eq!(frame_relays(&send_frame(&mut s, addr(1), 14, pressed)), 4);
    s.set_frame_share(1);
    s.advance(Duration::from_millis(100));
    assert_eq!(frame_relays(&send_frame(&mut s, addr(1), 15, pressed)), 4);
}

#[test]
fn a_frame_flood_is_cut_to_the_client_rate_ahead_of_the_movement_check_and_the_relay() {
    let at = [0.0, 0.0, 10.0];
    let (mut s, _, _) = strict_pair(at);
    let relayed: usize = (1..=200u32)
        .map(|seq| frame_relays(&send_frame(&mut s, addr(1), seq, frame_at(at))))
        .sum();
    assert_eq!(relayed, 32, "half a second of frames at 16 ms, not the flood");

    // Past the budget a frame reaches nothing: a jump across the map is neither relayed, nor taken, nor flagged.
    let far = [at[0] + 500.0, at[1], at[2]];
    assert_eq!(frame_relays(&send_frame(&mut s, addr(1), 201, frame_at(far))), 0);
    assert_eq!(s.api().player(PlayerId(0)).expect("joined").pos, at);
    assert!(suspicions(&mut s).is_empty());

    s.advance(Duration::from_millis(100));
    assert_eq!(
        frame_relays(&send_frame(&mut s, addr(1), 202, frame_at(at))),
        1,
        "the budget refills"
    );
}

#[test]
fn frames_at_the_client_rate_all_pass() {
    let at = [0.0, 0.0, 10.0];
    let (mut s, _, _) = strict_pair(at);
    for seq in 1..=300u32 {
        s.advance(Duration::from_millis(16));
        assert_eq!(
            frame_relays(&send_frame(&mut s, addr(1), seq, frame_at(at))),
            1,
            "frame {seq}"
        );
    }
}
