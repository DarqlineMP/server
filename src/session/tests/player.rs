use super::*;

#[test]
fn money_is_runtime_only_not_on_the_handshake() {
    // ADR 0022: money left ServerHello entirely -> runtime-only via SetMoney (a fresh connect is
    // 0, the native HUD default, so no baseline packet). The connect response carries no SetMoney; set_money emits
    // one at runtime, and the value still persists server-side across reconnect (stored in PlayerState).
    let mut s = session();
    let fresh = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert!(
        !fresh.iter().any(|sd| matches!(sd.packet, Outbound::SetMoney { .. })),
        "a fresh connect sends no money packet (HUD defaults to 0)"
    );

    // Runtime set_money emits a SetMoney to the owner; the stored value survives a reconnect (no re-sync packet).
    let set = s.api().set_money(PlayerId(0), 5000).expect("set money");
    assert!(
        matches!(set.packet, Outbound::SetMoney { .. }),
        "set_money delivers the runtime SetMoney"
    );
    let re = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert!(
        !re.iter().any(|sd| matches!(sd.packet, Outbound::SetMoney { .. })),
        "a reconnect carries no money baseline"
    );
    assert_eq!(
        s.api().player(PlayerId(0)).map(|p| p.money),
        Some(5000),
        "money persists server-side"
    );
}

// The wanted/pickup operator-action regression lives with the facade (`sdk` tests), which now owns those
// actions. Session keeps the inbound wire-decision tests below.

#[test]
fn hello_assigns_id_token_and_replies_to_sender() {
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
    // ServerHello first, then the newcomer's own server-assigned weapon skills and the traffic lights of its world.
    assert_eq!(sends.len(), 3);
    assert_eq!(sends[0].to, vec![addr(1)]);
    match sends[0].packet {
        // ServerHello is session-accept + server-domain config only. Spawn-info (spawn/skin/variant)
        // and money are no longer here — spawn-info rides SpawnPlayer (on RequestSpawn), money is runtime-only.
        Outbound::ServerHello {
            version,
            id,
            token,
            player_token,
            time_hours,
            time_minutes,
            weather,
            driveby_intervals,
            garage_doors,
            client_files_port,
            ..
        } => {
            assert_eq!(version, PROTOCOL_VERSION);
            assert_eq!(id, 0);
            assert_ne!(token, 0); // nonzero secret
            assert_eq!(player_token, 1); // the first generation
            assert_eq!(time_hours, 12); // default clock is frozen noon; ServerHello carries current()
            assert_eq!(time_minutes, 0);
            assert_eq!(weather, crate::roster::DEFAULT_WEATHER);
            assert_eq!(
                driveby_intervals,
                [crate::protocol::DRIVEBY_ON_FOOT; crate::protocol::DRIVEBY_WEAPON_COUNT]
            );
            assert_eq!(garage_doors, 0, "every garage shut by default");
            assert_eq!(client_files_port, crate::config::DEFAULT_GAME_PORT);
        }
        _ => panic!("expected ServerHello"),
    }
    assert_eq!(sends[1].to, vec![addr(1)]);
    assert!(
        matches!(sends[1].packet, Outbound::PlayerSkills { id: 0, event_id: 1, .. }),
        "newcomer gets its own PlayerSkills (id 0) on its fresh reliable stream (event_id 1)"
    );
}

#[test]
fn hello_announces_the_configured_client_files_port() {
    let mut s = session();
    s.set_client_files_port(30000);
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
    assert!(matches!(
        sends[0].packet,
        Outbound::ServerHello {
            client_files_port: 30000,
            ..
        }
    ));
}

#[test]
fn hello_wrong_version_is_rejected() {
    let mut s = session();
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION.wrapping_add(1),
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert!(sends.is_empty()); // no ServerHello -> client connect times out (fail-closed)
}

#[test]
fn sync_broadcasts_to_others_only_with_generation() {
    let mut s = session();
    let tok = join(&mut s, addr(1)).token; // id 0
    join(&mut s, addr(2)); // id 1
    let frame = test_frame();
    let sends = s.handle(Inbound::PlayerSync { seq: 7, frame }, addr(1));
    // The weapon part comes from the server store, where the frame's rifle is not.
    let relayed = Frame {
        weapon: 0,
        clip: 0,
        total: 0,
        ..frame
    };
    assert_eq!(
        sends,
        vec![Send {
            to: vec![addr(2)],
            packet: Outbound::RemotePlayerSync {
                id: 0,
                player_token: gen_of(tok),
                seq: 7,
                frame: relayed,
            },
        }]
    );
}

#[test]
fn fighting_style_reaches_observers_survives_respawn_and_resets_on_reconnect() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_fighting_style(PlayerId(0), 6).expect("kung fu");
    let sends = s.tick();
    assert_eq!(
        traits_to(&sends, addr(2), 0).map(|t| t.fight_style),
        Some(6),
        "observers get the change"
    );

    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    assert!(
        !s.handle(Inbound::RespawnRequest, addr(1)).is_empty(),
        "respawn granted"
    );
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().fighting_style,
        6,
        "kept across respawn"
    );

    s.closed(addr(1));
    join(&mut s, addr(3)); // reuses id 0
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().fighting_style,
        DEFAULT_FIGHTING_STYLE,
        "a fresh connection on a reused id starts on the default"
    );
}

#[test]
fn headless_reaches_observers_and_the_respawn_grant_clears_it() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let send = s.api().set_headless(PlayerId(0), true).expect("headless");
    assert_eq!(send.to, vec![addr(1)], "the owner gets SetHeadless");
    assert!(matches!(send.packet, Outbound::SetHeadless { headless: true, .. }));
    assert_eq!(
        traits_to(&s.tick(), addr(2), 0).map(|t| t.headless),
        Some(true),
        "observers get the change"
    );

    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let mut grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        grant
            .iter()
            .any(|sd| sd.to == vec![addr(1)] && matches!(sd.packet, Outbound::SetHeadless { headless: false, .. })),
        "the grant clears it on the owner through the reliable lane"
    );
    assert!(!s.api().player(PlayerId(0)).unwrap().headless, "the grant clears it");
    grant.extend(s.tick());
    assert_eq!(traits_to(&grant, addr(2), 0).map(|t| t.headless), Some(false));
}

#[test]
fn a_frozen_players_frames_carry_no_input_and_stay_within_reach() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().teleport(PlayerId(0), [10.0, 20.0, 30.0], 0.0, 0).expect("A");
    s.api().teleport(PlayerId(1), [10.0, 20.0, 30.0], 0.0, 0).expect("B");
    let frame = |pos: [f32; 3]| Frame {
        pos,
        keys: 0x1F,
        vel: [0.1; 3],
        ..test_frame()
    };
    frozen_relay(&mut s, 1, frame([10.0, 20.0, 30.0])).expect("relayed");
    let sends = s.api().set_frozen(PlayerId(0), true).expect("freeze");
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(1)], "only the owner hears of it");
    assert!(matches!(sends[0].packet, Outbound::SetFrozen { frozen: true, .. }));
    assert!(s.api().player(PlayerId(0)).unwrap().frozen);
    assert!(s.api().set_frozen(PlayerId(0), true).expect("no change").is_empty());

    // A slide within reach counts, without its input; a fall is free.
    let near = frozen_relay(&mut s, 2, frame([12.0, 20.0, 30.0])).expect("relayed");
    assert_eq!((near.pos, near.keys, near.vel), ([12.0, 20.0, 30.0], 0, [0.1; 3]));
    let fall = frozen_relay(&mut s, 3, frame([10.0, 20.0, -50.0])).expect("relayed");
    assert_eq!(fall.pos, [10.0, 20.0, -50.0]);

    // Walking away and climbing stop at the edge, without speed; the rest of the frame still counts.
    let far = frozen_relay(
        &mut s,
        4,
        Frame {
            hp: 55.0,
            ..frame([110.0, 20.0, 30.0])
        },
    )
    .expect("relayed");
    assert_eq!((far.pos, far.vel), ([10.0 + FROZEN_REACH, 20.0, 30.0], [0.0; 3]));
    assert_eq!(far.hp, 55.0);
    let up = frozen_relay(&mut s, 5, frame([10.0, 20.0, 300.0])).expect("relayed");
    assert_eq!(up.pos[2], 30.0 + FROZEN_RISE);

    // Steps do not walk it away: the reach is from where it stands, not from the last frame.
    frozen_relay(&mut s, 6, frame([10.0 + FROZEN_REACH, 20.0, 30.0])).expect("relayed");
    let step = frozen_relay(&mut s, 7, frame([10.0 + FROZEN_REACH + 1.0, 20.0, 30.0])).expect("relayed");
    assert_eq!(step.pos[0], 10.0 + FROZEN_REACH);

    // A teleport moves where it stands.
    s.api()
        .teleport(PlayerId(0), [500.0, 500.0, 10.0], 0.0, 0)
        .expect("teleport");
    s.api()
        .teleport(PlayerId(1), [500.0, 500.0, 10.0], 0.0, 0)
        .expect("the viewer comes along");
    let moved = frozen_relay(&mut s, 8, frame([500.0, 501.0, 10.0])).expect("relayed");
    assert_eq!(moved.pos, [500.0, 501.0, 10.0]);

    // Let go: its frames count again.
    s.api().set_frozen(PlayerId(0), false).expect("unfreeze");
    let free = frozen_relay(&mut s, 9, frame([900.0, 900.0, 10.0])).expect("relayed");
    assert_eq!((free.pos, free.keys), ([900.0, 900.0, 10.0], 0x1F));
}

#[test]
fn a_freeze_lasts_through_death_and_ends_with_the_respawn_grant_or_a_disconnect() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    kill(&mut s, addr(1));
    assert!(s.api().player(PlayerId(0)).unwrap().frozen, "death keeps it");
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        grant
            .iter()
            .any(|sd| sd.to == vec![addr(1)] && matches!(sd.packet, Outbound::SetFrozen { frozen: false, .. })),
        "the grant lets it go on the owner through the reliable lane"
    );
    assert!(!s.api().player(PlayerId(0)).unwrap().frozen);

    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    s.closed(addr(1));
    join(&mut s, addr(1)); // id 0 again
    assert!(
        !s.api().player(PlayerId(0)).unwrap().frozen,
        "not inherited by a reused id"
    );
}

fn camera_packets(sends: &[Send], to: SocketAddr) -> Vec<Outbound> {
    sends
        .iter()
        .filter(|sd| sd.to.contains(&to) && matches!(sd.packet, Outbound::SetCamera { .. }))
        .map(|sd| sd.packet.clone())
        .collect()
}

fn frozen_packets(sends: &[Send], to: SocketAddr) -> Vec<bool> {
    sends
        .iter()
        .filter(|sd| sd.to.contains(&to))
        .filter_map(|sd| match sd.packet {
            Outbound::SetFrozen { frozen, .. } => Some(frozen),
            _ => None,
        })
        .collect()
}

#[test]
fn a_camera_takes_the_controls_while_it_lasts_without_touching_the_modes_freeze() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let sends = s
        .api()
        .set_camera_fixed(PlayerId(0), [1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 1500)
        .expect("camera");
    assert!(matches!(
        camera_packets(&sends, addr(1))[..],
        [Outbound::SetCamera {
            mode: CAMERA_FIXED,
            transition_ms: 1500,
            target: None,
            ..
        }]
    ));
    assert_eq!(frozen_packets(&sends, addr(1)), vec![true]);
    assert!(!s.api().player(PlayerId(0)).unwrap().frozen, "not the mode's freeze");
    join(&mut s, addr(2)); // id 1, to relay to
    let moving = Frame {
        keys: 0x1F,
        ..test_frame()
    };
    let held = frozen_relay(&mut s, 2, moving).expect("relayed");
    assert_eq!(held.keys, 0, "its frames carry no input");

    // A second shot neither repeats the freeze nor is refused.
    let again = s
        .api()
        .set_camera_fixed(PlayerId(0), [1.0, 2.0, 3.0], [9.0, 9.0, 9.0], 0)
        .expect("camera");
    assert_eq!(camera_packets(&again, addr(1)).len(), 1);
    assert!(frozen_packets(&again, addr(1)).is_empty());

    // The mode's own freeze outlives the camera, and the camera outlives the mode's freeze.
    assert!(frozen_packets(&s.api().set_frozen(PlayerId(0), true).expect("freeze"), addr(1)).is_empty());
    assert!(frozen_packets(&s.api().reset_camera(PlayerId(0)).expect("reset"), addr(1)).is_empty());
    assert!(s.api().player(PlayerId(0)).unwrap().frozen);
    s.api()
        .set_camera_fixed(PlayerId(0), [1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 0)
        .expect("camera");
    assert!(frozen_packets(&s.api().set_frozen(PlayerId(0), false).expect("unfreeze"), addr(1)).is_empty());
    assert_eq!(
        frozen_packets(&s.api().reset_camera(PlayerId(0)).expect("reset"), addr(1)),
        vec![false],
        "the last reason gone, the controls return"
    );
}

#[test]
fn a_foreign_camera_never_runs_ahead_of_the_controls_taken_with_it() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let order = |sends: &[Send]| -> Vec<&'static str> {
        sends
            .iter()
            .filter_map(|sd| match sd.packet {
                Outbound::SetCamera { .. } => Some("camera"),
                Outbound::SetFrozen { .. } => Some("frozen"),
                _ => None,
            })
            .collect()
    };
    let on = s
        .api()
        .set_camera_fixed(PlayerId(0), [1.0; 3], [2.0; 3], 0)
        .expect("camera");
    assert_eq!(order(&on), vec!["frozen", "camera"]);
    let off = s.api().reset_camera(PlayerId(0)).expect("reset");
    assert_eq!(order(&off), vec!["camera", "frozen"]);
}

#[test]
fn a_camera_without_room_for_the_freeze_as_well_changes_nothing() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    s.fill_reliable_tx(0, 1); // the camera would fit, the freeze would not
    assert_eq!(
        s.api().set_camera_fixed(PlayerId(0), [1.0; 3], [2.0; 3], 0),
        Err(ApiError::ReliableQueueFull)
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().camera, CameraView::Own);
    assert!(frozen_packets(&s.tick(), addr(1)).is_empty());
}

#[test]
fn a_bad_camera_is_refused_and_changes_nothing() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let nan = [f32::NAN, 0.0, 0.0];
    let mut api = s.api();
    assert!(api.set_camera_fixed(PlayerId(0), nan, [0.0; 3], 0).is_err());
    assert!(api.set_camera_fixed(PlayerId(0), [0.0; 3], nan, 0).is_err());
    assert!(api.set_camera_fixed(PlayerId(0), [1.0; 3], [1.0; 3], 0).is_err());
    assert!(
        api.set_camera_fixed(PlayerId(0), [0.0; 3], [1e-30, 0.0, 0.0], 0)
            .is_err(),
        "as good as itself"
    );
    assert!(
        api.set_camera_fixed(PlayerId(0), [MAX_CAMERA_COORD + 1000.0, 0.0, 0.0], [0.0; 3], 0)
            .is_err()
    );
    assert!(
        api.set_camera_fixed(PlayerId(0), [0.0; 3], [0.0, 0.0, -MAX_CAMERA_COORD - 1000.0], 0)
            .is_err()
    );
    assert!(
        api.set_camera_fixed(PlayerId(0), [0.0; 3], [1.0; 3], MAX_CAMERA_TRANSITION_MS + 1)
            .is_err()
    );
    assert!(api.spectate(PlayerId(0), PlayerId(0), None, None).is_err(), "itself");
    assert!(api.spectate(PlayerId(0), PlayerId(7), None, None).is_err(), "nobody");
    assert!(api.set_camera_fixed(PlayerId(7), [0.0; 3], [1.0; 3], 0).is_err());
    assert_eq!(api.player(PlayerId(0)).unwrap().camera, CameraView::Own);
}

#[test]
fn a_target_must_be_spawned_in_the_spectators_world() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    ); // id 1, in PreSpawn
    assert!(matches!(sends[0].packet, Outbound::ServerHello { .. }));
    assert!(
        s.api().spectate(PlayerId(0), PlayerId(1), None, None).is_err(),
        "not spawned"
    );
    join(&mut s, addr(3)); // id 2
    s.api().set_virtual_world(PlayerId(2), 5).expect("world");
    assert!(
        s.api().spectate(PlayerId(0), PlayerId(2), None, None).is_err(),
        "other world"
    );
}

#[test]
fn a_spectate_names_only_declared_actions() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    assert!(
        s.api()
            .spectate(PlayerId(0), PlayerId(1), Some("next_one"), None)
            .is_err(),
        "no such action"
    );
    s.api().register_action("next_one", "Next", None).expect("declare");
    let chord = crate::input_actions::Chord {
        key: b'Z',
        mods: crate::protocol::MOD_CTRL,
    };
    s.api()
        .register_action("undo", "", Some(chord))
        .expect("a game key in a chord");
    assert_eq!(
        s.api().register_action("undo2", "", Some(chord)).map(|_| ()),
        Err(ApiError::ActionKeyTaken),
        "the same chord twice"
    );
    s.api()
        .register_action(
            "shifted",
            "",
            Some(crate::input_actions::Chord {
                key: b'Z',
                mods: crate::protocol::MOD_SHIFT,
            }),
        )
        .expect("another chord of the key");
    assert_eq!(
        s.api()
            .register_action("plain", "", Some(crate::input_actions::Chord::plain(b'Z')))
            .map(|_| ()),
        Err(ApiError::ActionKeyTaken),
        "the game's key stays the game's without a modifier"
    );
    let sends = s
        .api()
        .spectate(PlayerId(0), PlayerId(1), None, Some("next_one"))
        .expect("spectate");
    let [
        Outbound::SetCamera {
            mode,
            target,
            prev_action,
            next_action,
            ..
        },
    ] = camera_packets(&sends, addr(1))[..]
    else {
        panic!("expected one SetCamera");
    };
    assert_eq!(mode, CAMERA_SPECTATE);
    assert_eq!(target, Some((1, s.player_token(1).unwrap())));
    assert_eq!(prev_action, 0);
    assert_ne!(next_action, 0);
}

#[test]
fn a_spectate_ends_once_when_its_target_leaves_the_world_or_the_server() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectate");

    let moved = s.api().set_virtual_world(PlayerId(1), 5).expect("world");
    assert!(matches!(
        camera_packets(&moved, addr(1))[..],
        [Outbound::SetCamera { mode: CAMERA_OWN, .. }]
    ));
    assert_eq!(frozen_packets(&moved, addr(1)), vec![false]);
    assert_eq!(
        drain!(s, SpectateLoss),
        vec![SpectateLoss {
            player: PlayerId(0),
            target: Some(PlayerId(1).into()),
        }]
    );
    assert!(camera_packets(&s.tick(), addr(1)).is_empty(), "once");

    s.api().set_virtual_world(PlayerId(1), 0).expect("world");
    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectate");
    s.closed(addr(2));
    let gone = s.tick();
    assert!(matches!(
        camera_packets(&gone, addr(1))[..],
        [Outbound::SetCamera { mode: CAMERA_OWN, .. }]
    ));
    assert_eq!(
        drain!(s, SpectateLoss),
        vec![SpectateLoss {
            player: PlayerId(0),
            target: None,
        }]
    );
}

#[test]
fn a_reused_id_does_not_inherit_a_spectator() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectate");
    s.closed(addr(2));
    join(&mut s, addr(3)); // id 1 again
    s.tick();
    assert_eq!(s.api().player(PlayerId(0)).unwrap().camera, CameraView::Own);
}

#[test]
fn a_target_dying_and_respawning_keeps_its_spectator() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectate");
    kill(&mut s, addr(2));
    assert!(camera_packets(&s.tick(), addr(1)).is_empty());
    s.advance(MIN_RESPAWN_TIME);
    s.handle(Inbound::RespawnRequest, addr(2));
    assert!(camera_packets(&s.tick(), addr(1)).is_empty());
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().camera,
        CameraView::Spectate(PlayerId(1).into())
    );
}

#[test]
fn a_camera_lasts_through_death_and_ends_with_the_respawn_grant_or_a_disconnect() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    kill(&mut s, addr(1));
    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("a dead player watches");
    assert!(camera_packets(&s.tick(), addr(1)).is_empty());
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(matches!(
        camera_packets(&grant, addr(1))[..],
        [Outbound::SetCamera { mode: CAMERA_OWN, .. }]
    ));
    assert_eq!(frozen_packets(&grant, addr(1)), vec![false]);
    assert_eq!(s.api().player(PlayerId(0)).unwrap().camera, CameraView::Own);
    assert!(drain!(s, SpectateLoss).is_empty(), "the grant is not a lost target");

    s.api()
        .set_camera_fixed(PlayerId(0), [0.0; 3], [1.0; 3], 0)
        .expect("camera");
    s.closed(addr(1));
    join(&mut s, addr(1)); // id 0 again
    assert_eq!(s.api().player(PlayerId(0)).unwrap().camera, CameraView::Own);
}

#[test]
fn the_world_streams_around_the_camera_and_back_around_the_body() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let spec = |x: f32| crate::vehicles::VehicleSpec {
        model: 411,
        pos: [x, 0.0, 0.0],
        heading: 0.0,
        colors: [1, 1],
        clockwise: true,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    let (VehicleId(near_body), _) = s
        .api()
        .add_vehicle_scoped(spec(0.0), WorldScope::default())
        .expect("valid vehicle");
    let (VehicleId(far), _) = s
        .api()
        .add_vehicle_scoped(spec(3000.0), WorldScope::default())
        .expect("valid vehicle");
    sync_pos(&mut s, 2, addr(1), [0.0, 0.0, 0.0]);
    sync_pos(&mut s, 2, addr(2), [3000.0, 10.0, 0.0]);
    s.tick();
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)));
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)));

    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectate");
    assert!(
        s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)),
        "shown with the camera, at once"
    );
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)));

    s.api()
        .set_camera_fixed(PlayerId(0), [50.0, 0.0, 0.0], [0.0; 3], 0)
        .expect("camera");
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)));
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)));

    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectate");
    s.api().reset_camera(PlayerId(0)).expect("reset");
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)));
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)));
}

fn sedan_at(s: &mut Session, x: f32) -> u32 {
    let spec = crate::vehicles::VehicleSpec {
        model: 411,
        pos: [x, 0.0, 0.0],
        heading: 0.0,
        colors: [1, 1],
        clockwise: true,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    let (VehicleId(id), _) = s
        .api()
        .add_vehicle_scoped(spec, WorldScope::default())
        .expect("valid vehicle");
    id
}

#[test]
fn a_far_vehicle_is_spectated_with_its_world_and_its_driver() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let near_body = sedan_at(&mut s, 0.0);
    let target = sedan_at(&mut s, 3000.0);
    let near_target = sedan_at(&mut s, 3100.0);
    sync_pos(&mut s, 2, addr(1), [0.0, 0.0, 0.0]);
    sync_pos(&mut s, 2, addr(2), [0.0, 10.0, 0.0]);
    s.tick();
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(target)));

    let sends = s
        .api()
        .spectate(PlayerId(0), VehicleId(target), None, None)
        .expect("an empty vehicle out of the stream");
    assert!(matches!(
        camera_packets(&sends, addr(1))[..],
        [Outbound::SetCamera {
            mode: CAMERA_SPECTATE_VEHICLE,
            target: Some((id, 0)),
            ..
        }] if id == target
    ));
    assert_eq!(frozen_packets(&sends, addr(1)), vec![true]);
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().camera,
        CameraView::Spectate(VehicleId(target).into())
    );
    assert_eq!(
        s.api().player_life_state(PlayerId(0)),
        Some(PlayerLifeState::Spectating)
    );
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(target)));
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_target)));
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)));
    assert!(!s.api().is_player_streamed(PlayerId(0), PlayerId(1)));

    s.api()
        .put_player_in_vehicle(PlayerId(1), VehicleId(target), 0)
        .expect("seat");
    s.tick();
    assert!(
        s.api().is_player_streamed(PlayerId(0), PlayerId(1)),
        "its driver comes with it"
    );

    s.api().reset_camera(PlayerId(0)).expect("reset");
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(target)));
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)));
}

#[test]
fn a_vehicle_spectate_needs_the_vehicle_in_the_spectators_world() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let spec = crate::vehicles::VehicleSpec {
        model: 411,
        pos: [0.0; 3],
        heading: 0.0,
        colors: [1, 1],
        clockwise: true,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    let (elsewhere, _) = s
        .api()
        .add_vehicle_scoped(
            spec,
            WorldScope {
                virtual_world: 5,
                interior: 0,
                instance: 0,
            },
        )
        .expect("valid vehicle");
    assert!(
        s.api().spectate(PlayerId(0), elsewhere, None, None).is_err(),
        "other world"
    );
    assert!(
        s.api().spectate(PlayerId(0), VehicleId(99), None, None).is_err(),
        "no such vehicle"
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().camera, CameraView::Own);
}

#[test]
fn a_vehicle_spectate_lasts_through_a_respawn_and_ends_with_its_removal_or_another_world() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let target = sedan_at(&mut s, 500.0);
    s.api()
        .spectate(PlayerId(0), VehicleId(target), None, None)
        .expect("spectate");
    let respawn = s.api().respawn_vehicle(VehicleId(target)).expect("respawn");
    assert!(camera_packets(&respawn, addr(1)).is_empty());
    assert!(camera_packets(&s.tick(), addr(1)).is_empty());

    let moved = s.api().set_virtual_world(PlayerId(0), 5).expect("world");
    assert!(matches!(
        camera_packets(&moved, addr(1))[..],
        [Outbound::SetCamera { mode: CAMERA_OWN, .. }]
    ));
    assert_eq!(frozen_packets(&moved, addr(1)), vec![false]);
    assert_eq!(
        drain!(s, SpectateLoss),
        vec![SpectateLoss {
            player: PlayerId(0),
            target: Some(VehicleId(target).into()),
        }]
    );

    s.api().set_virtual_world(PlayerId(0), 0).expect("world");
    s.api()
        .spectate(PlayerId(0), VehicleId(target), None, None)
        .expect("spectate");
    let removed = s.api().remove_vehicle(VehicleId(target)).expect("remove");
    assert!(matches!(
        camera_packets(&removed, addr(1))[..],
        [Outbound::SetCamera { mode: CAMERA_OWN, .. }]
    ));
    assert_eq!(
        drain!(s, SpectateLoss),
        vec![SpectateLoss {
            player: PlayerId(0),
            target: None,
        }]
    );
    assert!(camera_packets(&s.tick(), addr(1)).is_empty(), "once");
}

// One vehicle at the origin, one at the end of the camera's way there.
fn camera_way_vehicles(s: &mut Session) -> (u32, u32) {
    let spec = |x: f32| crate::vehicles::VehicleSpec {
        model: 411,
        pos: [x, 0.0, 0.0],
        heading: 0.0,
        colors: [1, 1],
        clockwise: true,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    let (VehicleId(near_body), _) = s
        .api()
        .add_vehicle_scoped(spec(0.0), WorldScope::default())
        .expect("valid vehicle");
    let (VehicleId(far), _) = s
        .api()
        .add_vehicle_scoped(spec(3000.0), WorldScope::default())
        .expect("valid vehicle");
    (near_body, far)
}

#[test]
fn the_world_streams_along_the_way_of_a_camera_in_transition() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let (near_body, far) = camera_way_vehicles(&mut s);
    sync_pos(&mut s, 2, addr(1), [0.0, 0.0, 0.0]);
    s.tick();

    s.api()
        .set_camera_fixed(
            PlayerId(0),
            [3000.0, 5.0, 0.0],
            [3000.0, 0.0, 0.0],
            MAX_CAMERA_TRANSITION_MS,
        )
        .expect("camera");
    s.tick();
    assert!(
        s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)),
        "it has only just set off"
    );
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)));

    // Past its time, it has not set off until the client has the packet.
    s.api()
        .set_camera_fixed(PlayerId(0), [3000.0, 5.0, 0.0], [3000.0, 0.0, 0.0], 1)
        .expect("camera");
    s.advance(Duration::from_millis(5));
    s.tick();
    assert!(
        s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)),
        "not delivered yet"
    );
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)));

    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    s.tick();
    s.advance(Duration::from_millis(5));
    s.tick();
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)), "arrived");
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)));
}

#[test]
fn a_camera_in_transition_waits_out_a_client_that_stops_sending_frames() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let (near_body, _) = camera_way_vehicles(&mut s);
    sync_pos(&mut s, 2, addr(1), [0.0, 0.0, 0.0]);
    s.api()
        .set_camera_fixed(PlayerId(0), [3000.0, 5.0, 0.0], [3000.0, 0.0, 0.0], 2000)
        .expect("camera");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    // The server keeps ticking through the stall: past the frames' window the center must stand, not go on 438 m.
    let ticking = |s: &mut Session, ms: u64| {
        for _ in 0..ms / 25 {
            s.advance(Duration::from_millis(25));
            s.tick();
        }
    };
    ticking(&mut s, 500);
    assert!(
        s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)),
        "its game has stalled"
    );

    for seq in 3..7 {
        sync_pos(&mut s, seq, addr(1), [0.0, 0.0, 0.0]);
        ticking(&mut s, 100);
    }
    assert!(
        !s.api().is_vehicle_streamed(PlayerId(0), VehicleId(near_body)),
        "on its way again"
    );
}

#[test]
fn a_camera_in_transition_flies_on_under_the_pause_menu() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let (_, far) = camera_way_vehicles(&mut s);
    let paused = Frame {
        paused: true,
        pos: [0.0, 0.0, 0.0],
        ..test_frame()
    };
    s.handle(Inbound::PlayerSync { seq: 2, frame: paused }, addr(1));
    s.api()
        .set_camera_fixed(PlayerId(0), [3000.0, 5.0, 0.0], [3000.0, 0.0, 0.0], 1)
        .expect("camera");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    s.tick();
    s.advance(Duration::from_millis(5));
    s.tick();
    assert!(
        s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)),
        "the game clock runs under the menu"
    );
}

#[test]
fn a_camera_in_transition_set_before_the_spawn_sets_off_with_it() {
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
    assert!(matches!(sends[0].packet, Outbound::ServerHello { .. }));
    let (_, far) = camera_way_vehicles(&mut s);
    s.api()
        .set_camera_fixed(PlayerId(0), [3000.0, 5.0, 0.0], [3000.0, 0.0, 0.0], 1)
        .expect("camera");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    s.tick();
    s.advance(Duration::from_millis(5));
    s.tick();
    assert!(
        !s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)),
        "not in the world yet"
    );

    let spawn = s.api().spawn_point();
    s.api().spawn_player(PlayerId(0), spawn, 9, 1).expect("arm spawn");
    s.handle(Inbound::RequestSpawn, addr(1));
    s.tick();
    s.advance(Duration::from_millis(5));
    s.tick();
    assert!(
        !s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)),
        "granted, not there yet"
    );

    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    sync_pos(&mut s, 2, addr(1), [0.0, 0.0, 0.0]);
    s.tick();
    s.advance(Duration::from_millis(5));
    s.tick();
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(far)), "arrived");
}

#[test]
fn a_pickup_shown_to_the_camera_cannot_be_touched_from_afar() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1318,
            pos: [3000.0, 0.0, 0.0],
            behavior: PickupBehavior::Static,
            ..Default::default()
        })
        .expect("valid pickup");
    sync_pos(&mut s, 2, addr(1), [0.0, 0.0, 0.0]);
    s.api()
        .set_camera_fixed(PlayerId(0), [3000.0, 5.0, 0.0], [3000.0, 0.0, 0.0], 0)
        .expect("camera");
    assert!(
        s.api().is_pickup_streamed(PlayerId(0), PickupId(pid)),
        "the camera sees it"
    );
    s.handle(
        Inbound::PickupTouch {
            event_id: 1,
            pickup_id: pid,
        },
        addr(1),
    );
    assert!(drain!(s, PickupTouch).is_empty(), "the body is not there");
}

#[test]
fn a_player_frozen_before_its_spawn_stands_where_it_spawns() {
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
    let Outbound::ServerHello { id, .. } = sends[0].packet else {
        panic!("expected ServerHello");
    };
    join(&mut s, addr(2));
    assert!(
        !s.api()
            .set_frozen(PlayerId(id), true)
            .expect("valid in PreSpawn")
            .is_empty()
    );
    let sp = s.api().spawn_point();
    s.api()
        .spawn_player(PlayerId(id), sp, skin_for(id as usize), variant_for(id as usize))
        .expect("arm connect spawn");
    s.handle(Inbound::RequestSpawn, addr(1));
    assert!(s.api().player(PlayerId(id)).unwrap().frozen, "the spawn keeps it");
    let pos = s.api().player(PlayerId(id)).unwrap().pos;
    let far = [pos[0] + 100.0, pos[1], pos[2]];
    let frame = frozen_relay(
        &mut s,
        1,
        Frame {
            pos: far,
            ..test_frame()
        },
    )
    .expect("relayed");
    assert_eq!(frame.pos[0], pos[0] + FROZEN_REACH);
}

#[test]
fn a_frozen_player_cannot_shoot_or_ask_for_a_seat() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    assert!(!s.handle(shot(1, 24), addr(1)).is_empty(), "armed and accepted");
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    assert!(s.handle(shot(2, 24), addr(1)).is_empty(), "the shot is dropped");

    let vid = infernus_at_spawn(&mut s);
    let sends = request_enter(&mut s, addr(1), 1, vid, 0);
    assert!(
        sends.iter().any(|sd| matches!(
            sd.packet,
            Outbound::VehicleOccupancy {
                kind: crate::protocol::OCCUPANCY_DENY,
                ..
            }
        )),
        "its own request is denied"
    );
    assert!(drain!(s, VehicleEnter).is_empty());
    // The gamemode still seats it.
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("seat");
}

#[test]
fn a_frozen_player_cannot_throw_or_detonate() {
    let mut s = session();
    thrower_pair(&mut s);
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    let sends = s.handle(throw(1, 0.5), addr(1));
    assert_eq!(sends.len(), 1, "acked, not relayed");
    assert!(matches!(sends[0].packet, Outbound::ServerAck { ack: 1 }));

    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.handle(throw_satchel(1), addr(1));
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    let sends = detonate(&mut s, 2, addr(1), true);
    assert_eq!(sends.len(), 1, "acked only");
    assert!(matches!(sends[0].packet, Outbound::ServerAck { ack: 2 }));
}

#[test]
fn a_cuffed_player_cannot_shoot_drive_throw_detonate_or_stealth_kill() {
    let cuff = |s: &mut Session| {
        s.api()
            .set_special_action(PlayerId(0), SpecialAction::Cuffed)
            .expect("cuffed");
    };
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    assert!(!s.handle(shot(1, 24), addr(1)).is_empty(), "armed and accepted");
    cuff(&mut s);
    assert!(s.handle(shot(2, 24), addr(1)).is_empty(), "the shot is dropped");

    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let vid = infernus_at_spawn(&mut s);
    cuff(&mut s);
    let denied = |sends: &[Send]| {
        sends.iter().any(|sd| {
            matches!(
                sd.packet,
                Outbound::VehicleOccupancy {
                    kind: crate::protocol::OCCUPANCY_DENY,
                    ..
                }
            )
        })
    };
    assert!(denied(&request_enter(&mut s, addr(1), 1, vid, 0)), "not as the driver");
    assert!(drain!(s, VehicleEnter).is_empty());
    assert!(
        !denied(&request_enter(&mut s, addr(1), 2, vid, 1)),
        "as a passenger it asks"
    );
    assert_eq!(drain!(s, VehicleEnter).len(), 1);

    let mut s = session();
    thrower_pair(&mut s);
    cuff(&mut s);
    let sends = s.handle(throw(1, 0.5), addr(1));
    assert_eq!(sends.len(), 1, "acked, not relayed");

    let mut s = session();
    satchel_thrower_pair(&mut s);
    s.handle(throw_satchel(1), addr(1));
    cuff(&mut s);
    let sends = detonate(&mut s, 2, addr(1), true);
    assert_eq!(sends.len(), 1, "acked only");

    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    cuff(&mut s);
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert!(
        !sends
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RemoteStealthKill { .. })),
        "the request is refused"
    );
}

#[test]
fn a_cuffed_passenger_keeps_the_cuffs_and_a_driver_cannot_take_them() {
    let mut s = session();
    join(&mut s, addr(1));
    let vid = infernus_at_spawn(&mut s);
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 1)
        .expect("passenger");
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Cuffed)
        .expect("a passenger takes the cuffs");
    assert!(matches!(
        s.api().set_special_action(PlayerId(0), SpecialAction::Beer),
        Err(ApiError::PlayerInVehicle(_))
    ));
    assert!(
        matches!(
            s.api().put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0),
            Err(ApiError::PlayerCuffed(_))
        ),
        "nor does the gamemode seat it as the driver"
    );
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::None)
        .expect("uncuffed");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("driver");
    assert!(matches!(
        s.api().set_special_action(PlayerId(0), SpecialAction::Cuffed),
        Err(ApiError::PlayerInVehicle(_))
    ));
}

#[test]
fn busy_hands_neither_fire_nor_aim_and_relay_the_fists() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.place_for_test(&addr(2), test_frame().pos);
    s.api().give_weapon(PlayerId(0), 24, 100, true).expect("armed");
    let mut seq = 0;
    let mut relayed = |s: &mut Session| {
        seq += 1;
        let frame = Frame {
            keys: KEY_FIRE | KEY_AIM | 1,
            weapon: 24,
            ..test_frame()
        };
        s.handle(Inbound::PlayerSync { seq, frame }, addr(1))
            .iter()
            .find_map(|sd| match sd.packet {
                Outbound::RemotePlayerSync { frame, .. } => Some((frame.keys, frame.weapon)),
                _ => None,
            })
    };
    assert_eq!(relayed(&mut s), Some((KEY_FIRE | KEY_AIM | 1, 24)), "free hands fire");
    for action in [SpecialAction::Beer, SpecialAction::Cuffed, SpecialAction::Urinate] {
        s.api().set_special_action(PlayerId(0), action).expect("special action");
        assert_eq!(relayed(&mut s), Some((1, 0)), "{action:?}");
    }
}

#[test]
fn a_seat_ends_the_special_action_but_a_passenger_s_cuffs() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let vid = infernus_at_spawn(&mut s);
    let action = |s: &mut Session| s.api().player(PlayerId(0)).unwrap().special_action;
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Beer)
        .expect("beer");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 1)
        .expect("passenger");
    assert_eq!(
        action(&mut s),
        SpecialAction::None,
        "its client drops the bottle in the seat"
    );
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Cuffed)
        .expect("cuffed");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 1)
        .expect("passenger");
    assert_eq!(action(&mut s), SpecialAction::Cuffed);
}

#[test]
fn the_owner_cannot_take_its_cuffs_off() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.place_for_test(&addr(2), test_frame().pos);
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Cuffed)
        .expect("cuffed");
    let gone = Frame {
        special_action: SPECIAL_ACTION_NONE,
        special_rev: 1,
        ..test_frame()
    };
    assert_eq!(
        relayed_special(&mut s, 1, gone).map(|r| r.0),
        Some(crate::protocol::SPECIAL_ACTION_CUFFED)
    );
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().special_action,
        SpecialAction::Cuffed
    );
}

#[test]
fn a_frozen_driver_cannot_fire_the_vehicle_or_work_its_controls() {
    let mut s = session();
    let (_, _vic) = combat_pair(&mut s);
    let vid = armed_vehicle(&mut s, 425);
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    assert!(
        s.handle(vshot(1, vid, &[GUN_RAY]), addr(1)).is_empty(),
        "the volley is dropped"
    );
    s.handle(
        Inbound::VehicleControl {
            event_id: 1,
            vehicle_id: vid,
            control: crate::protocol::VEHICLE_CONTROL_LIGHTS,
            value: true,
        },
        addr(1),
    );
    assert!(drain!(s, VehicleControl).is_empty(), "the key is ignored");
}

#[test]
fn a_frozen_player_cannot_take_an_rc() {
    let (mut s, _, rc) = rc_setup(441);
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    remote_enter(&mut s, addr(1), 1, rc);
    assert!(drain!(s, RemoteEnter).is_empty());
}

#[test]
fn a_frozen_player_cannot_stealth_kill() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert!(
        !sends
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RemoteStealthKill { .. })),
        "the request is refused"
    );
}

#[test]
fn a_frozen_driver_holds_its_vehicle_until_let_go_or_gone() {
    use crate::protocol::VEHICLE_TRANSFORM_FROZEN;
    let frozen_flag = |sends: &[Send]| {
        sends.iter().find_map(|sd| match sd.packet {
            Outbound::VehicleTransform { flags, .. } => Some(flags & VEHICLE_TRANSFORM_FROZEN != 0),
            _ => None,
        })
    };
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 0);
    let held = |s: &mut Session| s.api().vehicle(VehicleId(vid)).unwrap().frozen;

    let sends = s.api().set_frozen(PlayerId(0), true).expect("freeze");
    assert_eq!(frozen_flag(&sends), Some(true), "the vehicle goes with its driver");
    assert!(held(&mut s));

    // The gamemode's own freeze is a second reason: neither ends the other.
    s.api().set_vehicle_frozen(VehicleId(vid), true).expect("mode freeze");
    let sends = s.api().set_frozen(PlayerId(0), false).expect("unfreeze");
    assert_eq!(frozen_flag(&sends), None, "the gamemode still holds it");
    assert!(held(&mut s));
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    let sends = s
        .api()
        .set_vehicle_frozen(VehicleId(vid), false)
        .expect("mode unfreeze");
    assert_eq!(frozen_flag(&sends), None, "its driver still holds it");
    assert!(held(&mut s));
    let sends = s.api().set_frozen(PlayerId(0), false).expect("unfreeze");
    assert_eq!(frozen_flag(&sends), Some(false));
    assert!(!held(&mut s));

    // A frozen player put at the wheel holds it; out of the seat it does not.
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    assert!(!held(&mut s), "on foot it holds nothing");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("seat");
    assert!(held(&mut s));
    s.api().remove_player_from_vehicle(PlayerId(0)).expect("out");
    assert!(!held(&mut s));

    // Nor does a driver that left the server.
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("seat");
    assert!(held(&mut s));
    s.closed(addr(1));
    s.tick();
    assert!(!held(&mut s));
}

#[test]
fn a_frozen_driver_hands_the_vehicle_to_a_syncer_and_its_frames_do_not_count() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    join(&mut s, addr(2)); // id 1, a bystander
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    sync_pos(&mut s, 2, addr(2), at);
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), None);

    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(1)));
    assert!(
        vehicle_frame(&mut s, addr(1), vid, driving_state(at)).is_empty(),
        "no input, parts or weapons of the frozen driver reach anyone"
    );
    let epoch = s.api().vehicle_epoch(VehicleId(vid));
    let sends = explode(&mut s, addr(1), 2, vid, epoch);
    assert!(
        !s.api().vehicle(VehicleId(vid)).unwrap().wrecked,
        "nor can it blow up: {}",
        sends.len()
    );

    s.api().set_frozen(PlayerId(0), false).expect("unfreeze");
    assert_eq!(
        s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0),
        None,
        "let go, it drives again"
    );
}

#[test]
fn a_late_or_repeated_camera_report_does_not_move_the_stream_center() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api().begin_edit(PlayerId(0), 1.0, 15.0, None).expect("session");
    let report = |s: &mut Session, seq: u32, x: f32| {
        s.handle(
            Inbound::EditCamera {
                seq,
                pos: [x, 0.0, 0.0],
                front: [1.0, 0.0, 0.0],
            },
            addr(1),
        );
        s.api().edit_camera(PlayerId(0)).map(|(pos, _)| pos[0])
    };
    assert_eq!(report(&mut s, 5, 1.0), Some(1.0));
    assert_eq!(report(&mut s, 4, 2.0), Some(1.0), "late");
    assert_eq!(report(&mut s, 5, 3.0), Some(1.0), "repeated");
    assert_eq!(report(&mut s, 6, 4.0), Some(4.0));

    s.api().end_edit(PlayerId(0));
    s.api().begin_edit(PlayerId(0), 1.0, 15.0, None).expect("session");
    assert_eq!(report(&mut s, 1, 5.0), Some(5.0), "a new session starts over");
    assert_eq!(report(&mut s, u32::MAX, 6.0), Some(5.0), "older across the wrap");

    s.api().end_edit(PlayerId(0));
    s.api().begin_edit(PlayerId(0), 1.0, 15.0, None).expect("session");
    assert_eq!(report(&mut s, u32::MAX, 7.0), Some(7.0));
    assert_eq!(report(&mut s, 0, 8.0), Some(8.0), "newer across the wrap");

    s.closed(addr(1));
    join(&mut s, addr(1));
    s.api().begin_edit(PlayerId(0), 1.0, 15.0, None).expect("session");
    s.handle(
        Inbound::EditCamera {
            seq: 0,
            pos: [9.0, 0.0, 0.0],
            front: [1.0, 0.0, 0.0],
        },
        addr(1),
    );
    assert_eq!(
        s.api().edit_camera(PlayerId(0)).map(|(pos, _)| pos[0]),
        Some(9.0),
        "a new connection starts over"
    );
}

#[test]
fn a_hidden_player_does_not_sync_a_vehicle() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let at = offset_from_spawn(&mut s, 1.0);
    sync_pos(&mut s, 2, addr(1), at);
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(0)));
    s.api().set_visible(PlayerId(0), false).expect("hide");
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), None);
    s.api().set_visible(PlayerId(0), true).expect("show");
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(0)));
}

#[test]
fn a_frozen_player_does_not_sync_a_vehicle() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, a passenger alone in the vehicle
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 1);
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)), Some(PlayerId(0)));
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), None);
    let far = offset_from_spawn(&mut s, 100.0);
    assert!(
        vehicle_frame(&mut s, addr(1), vid, driving_state(far)).is_empty(),
        "it cannot ride the vehicle away"
    );
    let pos = s.api().vehicle(VehicleId(vid)).unwrap().pos;
    assert_ne!(pos, far);

    // Nor one it got out of: VehicleExit stays open, the vehicle does not come with it.
    s.handle(
        Inbound::VehicleExit {
            event_id: 2,
            vehicle_id: vid,
        },
        addr(1),
    );
    s.tick();
    assert_eq!(s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0), None);
}

#[test]
fn a_frozen_train_driver_does_not_move_the_train() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver
    let pos = s.api().spawn_point().pos;
    let (VehicleId(train), _) = s
        .api()
        .add_vehicle_scoped(
            crate::vehicles::VehicleSpec {
                model: 538,
                pos,
                heading: 0.0,
                colors: [1, 1],
                clockwise: true,
                variant: None,
                dirt: None,
                damage_proof: false,
            },
            WorldScope::default(),
        )
        .expect("valid vehicle");
    s.tick();
    enter(&mut s, addr(1), 1, train, 0);
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    let far = offset_from_spawn(&mut s, 100.0);
    assert!(vehicle_frame(&mut s, addr(1), train, driving_state(far)).is_empty());
    assert_ne!(s.api().vehicle(VehicleId(train)).unwrap().pos, far);
}

#[test]
fn a_frozen_rc_pilot_loses_the_rc_frames() {
    let (mut s, _, rc) = rc_setup(441);
    s.api().set_remote_vehicle(PlayerId(0), VehicleId(rc)).expect("give");
    s.tick();
    let here = test_frame().pos;
    assert!(
        !vehicle_frame(&mut s, addr(1), rc, rc_state(here)).is_empty(),
        "drives it"
    );
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    assert!(
        vehicle_frame(&mut s, addr(1), rc, rc_state(here)).is_empty(),
        "no longer"
    );
}

#[test]
fn a_frozen_passenger_follows_its_vehicle_only() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the passenger
    join(&mut s, addr(2)); // id 1, the driver
    let vid = infernus_at_spawn(&mut s);
    enter(&mut s, addr(1), 1, vid, 1);
    enter(&mut s, addr(2), 1, vid, 0);
    s.api().set_frozen(PlayerId(0), true).expect("freeze");
    assert!(
        !s.api().vehicle(VehicleId(vid)).unwrap().frozen,
        "a passenger holds nothing"
    );
    let there = offset_from_spawn(&mut s, 50.0);
    vehicle_frame(&mut s, addr(2), vid, driving_state(there));
    let carried = frozen_relay(
        &mut s,
        1,
        Frame {
            pos: there,
            ..test_frame()
        },
    )
    .expect("relayed");
    assert_eq!(carried.pos, there, "carried along");
    let away = [there[0] + 500.0, there[1], there[2]];
    let frame = frozen_relay(
        &mut s,
        2,
        Frame {
            pos: away,
            ..test_frame()
        },
    )
    .expect("relayed");
    assert_eq!(frame.pos[0], there[0] + FROZEN_SEATED_REACH, "but not away from it");
}

#[test]
fn a_new_life_starts_unburnt_however_soon_after_the_last_fire_edge() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sync = |s: &mut Session, seq: u32, on_fire: bool| {
        s.handle(
            Inbound::PlayerSync {
                seq,
                frame: Frame {
                    on_fire,
                    ..test_frame()
                },
            },
            addr(1),
        )
        .iter()
        .find_map(|sd| match sd.packet {
            Outbound::RemotePlayerSync { frame, .. } => Some(frame.on_fire),
            _ => None,
        })
    };
    assert_eq!(sync(&mut s, 1, true), Some(true));
    // Killed and granted at once: no corpse frame in between, the fire edge is still fresh.
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    s.handle(Inbound::RespawnRequest, addr(1));
    assert_eq!(
        sync(&mut s, 2, false),
        Some(false),
        "the old life's fire is not relayed"
    );
}

#[test]
fn player_spawned_carries_the_dead_life_seq_watermark() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.handle(
        Inbound::PlayerSync {
            seq: 5,
            frame: test_frame(),
        },
        addr(1),
    );
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    let watermark = grant.iter().find_map(|sd| match sd.packet {
        Outbound::PlayerSpawned { sync_seq, .. } if sd.to == vec![addr(2)] => Some(sync_seq),
        _ => None,
    });
    assert_eq!(watermark, Some(5), "observers drop relayed frames up to the grant");
}

#[test]
fn a_respawn_after_an_ignite_puts_the_fire_out_through_the_reliable_lane() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let owes_put_out = |sends: &[Send]| {
        sends
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::SetOnFire { on_fire: false, .. }))
    };
    let respawn = |s: &mut Session, seq: u32| {
        kill_as_event(s, addr(1), seq);
        s.advance(MIN_RESPAWN_TIME);
        let grant = s.handle(Inbound::RespawnRequest, addr(1));
        s.handle(
            Inbound::PlayerSync {
                seq,
                frame: test_frame(),
            },
            addr(1),
        );
        assert!(
            grant
                .iter()
                .any(|sd| matches!(sd.packet, Outbound::RespawnPlayer { .. })),
            "respawn granted"
        );
        grant
    };
    s.api().set_on_fire(PlayerId(0), true).expect("ignite");
    assert!(
        owes_put_out(&respawn(&mut s, 1)),
        "a late ignite can't light the new life"
    );
    assert!(!owes_put_out(&respawn(&mut s, 2)), "no ignite this life: no barrier");
}

#[test]
fn on_fire_is_the_living_owner_observation_with_throttled_edges() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.place_for_test(&addr(2), test_frame().pos); // near enough for every frame
    let sync = |s: &mut Session, seq: u32, on_fire: bool| {
        s.handle(
            Inbound::PlayerSync {
                seq,
                frame: Frame {
                    on_fire,
                    ..test_frame()
                },
            },
            addr(1),
        )
        .iter()
        .find_map(|sd| match sd.packet {
            Outbound::RemotePlayerSync { frame, .. } => Some(frame.on_fire),
            _ => None,
        })
    };
    let gamemode_sees = |s: &mut Session| s.api().player(PlayerId(0)).unwrap().on_fire;

    assert_eq!(sync(&mut s, 1, true), Some(true));
    assert!(gamemode_sees(&mut s), "the gamemode reads the latest frame");
    // Flipping faster than the edge interval keeps the last accepted state, relay included.
    assert_eq!(sync(&mut s, 2, false), Some(true), "too soon after the last edge");
    assert!(gamemode_sees(&mut s));
    assert_eq!(sync(&mut s, 2, false), None, "a replayed seq is dropped");
    s.advance(FIRE_EDGE_INTERVAL);
    assert_eq!(sync(&mut s, 3, false), Some(false));
    assert!(!gamemode_sees(&mut s));

    // A corpse does not burn, whatever its frames claim.
    s.advance(FIRE_EDGE_INTERVAL);
    kill(&mut s, addr(1));
    assert!(
        sync(&mut s, 4, true) != Some(true),
        "a dead sender's fire is not relayed"
    );
    assert!(!gamemode_sees(&mut s));
}

/// The relayed frame's special action and jetpack controls, for one PlayerSync of player 0 from addr(1).
fn relayed_special(s: &mut Session, seq: u32, frame: Frame) -> Option<(u8, i8, f32)> {
    s.handle(Inbound::PlayerSync { seq, frame }, addr(1))
        .iter()
        .find_map(|sd| match sd.packet {
            Outbound::RemotePlayerSync { frame, .. } => {
                Some((frame.special_action, frame.jet_thrust, frame.jet_strafe))
            }
            _ => None,
        })
}

#[test]
fn only_the_owner_at_the_current_rev_ends_the_special_action() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.place_for_test(&addr(2), test_frame().pos); // near enough for every frame
    let gamemode_sees = |s: &mut Session| s.api().player(PlayerId(0)).unwrap().special_action;
    let jet = |rev: u16, action: u8| Frame {
        special_action: action,
        special_rev: rev,
        jet_thrust: 1,
        jet_strafe: 5.0,
        ..test_frame()
    };

    assert_eq!(
        relayed_special(&mut s, 1, jet(0, SPECIAL_ACTION_JETPACK)),
        Some((SPECIAL_ACTION_NONE, 0, 0.0)),
        "a frame can't give itself a jetpack; the controls ride only with one"
    );
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Jetpack)
        .expect("jetpack");
    assert_eq!(
        relayed_special(&mut s, 2, jet(0, SPECIAL_ACTION_NONE)),
        Some((SPECIAL_ACTION_JETPACK, 1, JET_STRAFE_MAX)),
        "a frame from before the set does not end it; the strafe is clamped"
    );
    assert_eq!(gamemode_sees(&mut s), SpecialAction::Jetpack);
    assert_eq!(
        relayed_special(&mut s, 3, jet(1, SPECIAL_ACTION_JETPACK)),
        Some((SPECIAL_ACTION_JETPACK, 1, JET_STRAFE_MAX))
    );
    assert_eq!(
        relayed_special(&mut s, 4, jet(1, SPECIAL_ACTION_NONE)),
        Some((SPECIAL_ACTION_NONE, 0, 0.0)),
        "the owner dropped it"
    );
    assert_eq!(gamemode_sees(&mut s), SpecialAction::None);
    assert_eq!(
        relayed_special(&mut s, 5, jet(1, SPECIAL_ACTION_JETPACK)),
        Some((SPECIAL_ACTION_NONE, 0, 0.0)),
        "and can't put it back on"
    );

    // Out of range: the whole frame is dropped.
    let bad_action = Frame {
        special_action: MAX_SPECIAL_ACTION + 1,
        ..test_frame()
    };
    assert_eq!(relayed_special(&mut s, 6, bad_action), None);
    let bad_thrust = Frame {
        jet_thrust: 2,
        ..test_frame()
    };
    assert_eq!(relayed_special(&mut s, 7, bad_thrust), None);
}

#[test]
fn item_uses_count_once_a_second_and_beer_and_wine_make_the_player_drunk() {
    use crate::protocol::{SPECIAL_ACTION_BEER, SPECIAL_ACTION_SPRUNK, SPECIAL_ACTION_WINE};
    use crate::roster::{BEER_DRUNK_PER_SIP, SPECIAL_USE_INTERVAL, WINE_DRUNK_PER_SIP};
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.place_for_test(&addr(2), test_frame().pos);
    let mut seq = 0;
    // The relayed uses and the drunk level the owner was sent, for one frame of player 0.
    let mut sync = |s: &mut Session, rev: u16, action: u8, uses: u8| {
        seq += 1;
        let out = s.handle(
            Inbound::PlayerSync {
                seq,
                frame: Frame {
                    special_action: action,
                    special_rev: rev,
                    special_uses: uses,
                    ..test_frame()
                },
            },
            addr(1),
        );
        let relayed = out.iter().find_map(|sd| match sd.packet {
            Outbound::RemotePlayerSync { frame, .. } => Some(frame.special_uses),
            _ => None,
        });
        let drunk = out.iter().find_map(|sd| match sd.packet {
            Outbound::SetDrunkLevel { level, .. } if sd.to.contains(&addr(1)) => Some(level),
            _ => None,
        });
        (relayed, drunk)
    };
    let drunk = |s: &mut Session| s.api().player(PlayerId(0)).unwrap().drunk_level;

    assert_eq!(
        sync(&mut s, 0, SPECIAL_ACTION_NONE, 3),
        (Some(0), None),
        "no item, no uses"
    );
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Beer)
        .expect("beer");
    assert_eq!(
        sync(&mut s, 0, SPECIAL_ACTION_BEER, 1),
        (Some(0), None),
        "a frame from before the set"
    );
    assert_eq!(
        sync(&mut s, 1, SPECIAL_ACTION_BEER, 1),
        (Some(1), Some(BEER_DRUNK_PER_SIP))
    );
    assert_eq!(
        sync(&mut s, 1, SPECIAL_ACTION_BEER, 2),
        (Some(1), None),
        "a second sip within the interval waits"
    );
    s.advance(SPECIAL_USE_INTERVAL);
    assert_eq!(
        sync(&mut s, 1, SPECIAL_ACTION_BEER, 4),
        (Some(4), Some(2 * BEER_DRUNK_PER_SIP)),
        "the waiting uses count as one"
    );
    assert_eq!(drunk(&mut s), 2 * BEER_DRUNK_PER_SIP);

    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Wine)
        .expect("wine");
    assert_eq!(
        sync(&mut s, 2, SPECIAL_ACTION_WINE, 1),
        (Some(1), Some(2 * BEER_DRUNK_PER_SIP + WINE_DRUNK_PER_SIP)),
        "the count restarts with the action"
    );
    s.advance(SPECIAL_USE_INTERVAL);
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Sprunk)
        .expect("sprunk");
    assert_eq!(
        sync(&mut s, 3, SPECIAL_ACTION_SPRUNK, 1),
        (Some(1), None),
        "Sprunk does not make one drunk"
    );
    s.advance(SPECIAL_USE_INTERVAL);
    assert_eq!(
        sync(&mut s, 3, SPECIAL_ACTION_BEER, 2),
        (Some(1), None),
        "a frame showing another item does not count"
    );
    s.api().set_drunk_level(PlayerId(0), 250).expect("drunk");
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Beer)
        .expect("beer");
    assert_eq!(
        sync(&mut s, 4, SPECIAL_ACTION_BEER, 1),
        (Some(1), Some(255)),
        "up to 255"
    );
    s.advance(SPECIAL_USE_INTERVAL);
    s.api().set_drunk_level(PlayerId(0), 0).expect("sober");
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Beer)
        .expect("beer again");
    assert_eq!(
        sync(&mut s, 5, SPECIAL_ACTION_BEER, 1),
        (Some(1), None),
        "the same action again keeps the count: no sip is counted twice"
    );
}

#[test]
fn a_frame_neither_claims_nor_swaps_hands_up_or_phone() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.place_for_test(&addr(2), test_frame().pos); // near enough for every frame
    let gamemode_sees = |s: &mut Session| s.api().player(PlayerId(0)).unwrap().special_action;
    let frame = |rev: u16, action: u8| Frame {
        special_action: action,
        special_rev: rev,
        jet_thrust: 1,
        jet_strafe: 2.0,
        ..test_frame()
    };

    for (seq, claim) in [(1, SPECIAL_ACTION_HANDS_UP), (2, MAX_SPECIAL_ACTION)] {
        assert_eq!(
            relayed_special(&mut s, seq, frame(0, claim)),
            Some((SPECIAL_ACTION_NONE, 0, 0.0)),
            "the top value is accepted, not granted"
        );
    }
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::HandsUp)
        .expect("hands up");
    assert_eq!(
        relayed_special(&mut s, 3, frame(1, SPECIAL_ACTION_PHONE)),
        Some((SPECIAL_ACTION_HANDS_UP, 0, 0.0)),
        "a claimed other action is not relayed, nor jetpack controls without a jetpack"
    );
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Phone)
        .expect("phone");
    assert_eq!(
        relayed_special(&mut s, 4, frame(1, SPECIAL_ACTION_NONE)),
        Some((SPECIAL_ACTION_PHONE, 0, 0.0)),
        "a none frame of the previous rev does not end the new action"
    );
    assert_eq!(gamemode_sees(&mut s), SpecialAction::Phone);
    assert_eq!(
        relayed_special(&mut s, 5, frame(2, SPECIAL_ACTION_NONE)),
        Some((SPECIAL_ACTION_NONE, 0, 0.0))
    );
    assert_eq!(gamemode_sees(&mut s), SpecialAction::None);
}

#[test]
fn a_frame_does_not_swap_one_dance_for_another() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.place_for_test(&addr(2), test_frame().pos); // near enough for every frame
    let frame = |rev: u16, action: u8| Frame {
        special_action: action,
        special_rev: rev,
        ..test_frame()
    };

    assert_eq!(
        relayed_special(&mut s, 1, frame(0, SPECIAL_ACTION_DANCE1)),
        Some((SPECIAL_ACTION_NONE, 0, 0.0)),
        "a claimed dance is not granted"
    );
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Dance1)
        .expect("dance");
    assert_eq!(
        relayed_special(&mut s, 2, frame(1, SPECIAL_ACTION_DANCE3)),
        Some((SPECIAL_ACTION_DANCE1, 0, 0.0)),
        "the relay carries the granted style"
    );
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().special_action,
        SpecialAction::Dance1
    );
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Dance3)
        .expect("another style");
    assert_eq!(
        relayed_special(&mut s, 3, frame(1, SPECIAL_ACTION_NONE)),
        Some((SPECIAL_ACTION_DANCE3, 0, 0.0)),
        "a none frame of the previous style's rev does not end the new one"
    );
    assert_eq!(
        relayed_special(&mut s, 4, frame(2, SPECIAL_ACTION_NONE)),
        Some((SPECIAL_ACTION_NONE, 0, 0.0)),
        "the owner's game may end it"
    );
}

#[test]
fn a_dead_frame_does_not_end_the_special_action_of_the_living() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Jetpack)
        .expect("jetpack");
    let corpse = Frame {
        alive: false,
        special_rev: 1,
        ..test_frame()
    };
    relayed_special(&mut s, 1, corpse);
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().special_action,
        SpecialAction::Jetpack,
        "only the living body reports its action gone"
    );
}

#[test]
fn a_jetpack_without_room_for_the_clear_and_the_set_changes_nothing() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    s.api()
        .apply_animation(PlayerId(0), "ped", "walk_civi", looped_anim())
        .expect("anim");
    s.fill_reliable_tx(0, 1); // the clear would fit, the set would not
    assert_eq!(
        s.api().set_special_action(PlayerId(0), SpecialAction::Jetpack),
        Err(crate::sdk::ApiError::ReliableQueueFull)
    );
    let view = s.api().player(PlayerId(0)).unwrap();
    assert!(view.animation.is_some(), "the animation keeps playing");
    assert_eq!(view.special_action, SpecialAction::None);
}

#[test]
fn death_ends_the_special_action_and_the_grant_owes_a_barrier() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let owes_barrier = |sends: &[Send]| {
        sends.iter().any(|sd| {
            sd.to == vec![addr(1)]
                && matches!(
                    sd.packet,
                    Outbound::SetSpecialAction {
                        action: SPECIAL_ACTION_NONE,
                        ..
                    }
                )
        })
    };
    s.api()
        .set_special_action(PlayerId(0), SpecialAction::Jetpack)
        .expect("jetpack");
    kill(&mut s, addr(1));
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().special_action,
        SpecialAction::None,
        "death ends it"
    );
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(owes_barrier(&grant), "a late set can't reach the new life");
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(1),
    );
    kill_as_event(&mut s, addr(1), 2);
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(!owes_barrier(&grant), "no set this life: no barrier");
}

#[test]
fn the_canopy_is_the_highest_parachute_stage() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let relayed_stage = |s: &mut Session, seq: u32, stage: u8| {
        s.handle(
            Inbound::PlayerSync {
                seq,
                frame: Frame {
                    parachute_stage: stage,
                    ..test_frame()
                },
            },
            addr(1),
        )
        .iter()
        .find_map(|sd| match sd.packet {
            Outbound::RemotePlayerSync { frame, .. } => Some(frame.parachute_stage),
            _ => None,
        })
    };
    assert_eq!(relayed_stage(&mut s, 1, 3), Some(3));
    assert_eq!(relayed_stage(&mut s, 2, 4), None, "beyond the canopy: dropped");
}

#[test]
fn sync_from_unknown_is_dropped() {
    let mut s = session();
    let sends = s.handle(
        Inbound::PlayerSync {
            seq: 0,
            frame: Frame::default(),
        },
        addr(9),
    );
    assert!(sends.is_empty());
}

#[test]
fn sync_from_an_address_without_a_session_is_dropped() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2)); // someone to broadcast to, so an accepted sync would be non-empty
    let sends = s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(9),
    );
    assert!(sends.is_empty());
}

#[test]
fn respawn_request_rejected_when_not_eligible() {
    let mut s = session();
    join(&mut s, addr(1));
    // Another address -> dropped.
    assert!(s.handle(Inbound::RespawnRequest, addr(9)).is_empty());
    // Living player (never reported dead) -> not eligible -> no grant.
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(1),
    );
    assert!(s.handle(Inbound::RespawnRequest, addr(1)).is_empty());
    // Just died (dead < MIN_RESPAWN_TIME) -> still not eligible (the timer keeps asking).
    kill(&mut s, addr(1));
    assert!(s.handle(Inbound::RespawnRequest, addr(1)).is_empty());
}

#[test]
fn connect_and_respawn_spawn_share_one_policy_source() {
    // Spawn selection is one server-domain policy, not two inlined constants. The connect spawn
    // (SpawnPlayer, on RequestSpawn), the respawn grant (RespawnPlayer) and the facade read must all be one point.
    let mut s = session();
    join(&mut s, addr(1));
    let policy = s.spawn.select();

    let spawn_sends = s.handle(Inbound::RequestSpawn, addr(1));
    let connect_spawn = match spawn_sends[0].packet {
        Outbound::SpawnPlayer { spawn, heading, .. } => (spawn, heading),
        _ => panic!("expected SpawnPlayer"),
    };
    assert_eq!(connect_spawn, (policy.pos, policy.wire_heading()));

    // Make the player eligible and request a respawn.
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    let respawn_spawn = match grant[0].packet {
        Outbound::RespawnPlayer { spawn, heading, .. } => (spawn, heading),
        _ => panic!("expected RespawnPlayer"),
    };
    assert_eq!(respawn_spawn, connect_spawn);
    // The facade reads the same policy point the wire delivers.
    assert_eq!(s.api().spawn_point(), policy);
}

#[test]
fn gamemode_spawn_override_reaches_connect_and_respawn() {
    // A gamemode override set through the facade is the one source both connect (ServerHello) and
    // respawn (RespawnPlayer) consult — not just the core default.
    let mut s = session();
    let over = crate::spawn::SpawnPoint {
        pos: [123.0, 456.0, 7.0],
        heading: 90.0,
        interior: 0,
    };
    assert_ne!(
        over.pos,
        s.api().spawn_point().pos,
        "override must differ from the core default"
    );
    s.api().set_spawn(over).expect("finite point");

    join(&mut s, addr(1));
    let connect_spawn = match s.handle(Inbound::RequestSpawn, addr(1))[0].packet {
        Outbound::SpawnPlayer { spawn, heading, .. } => (spawn, heading),
        _ => panic!("expected SpawnPlayer"),
    };
    assert_eq!(connect_spawn.0, over.pos, "connect delivers the override");
    assert!(
        (connect_spawn.1 - std::f32::consts::FRAC_PI_2).abs() < 1e-6,
        "the API's 90 degrees go out as pi/2 radians, got {}",
        connect_spawn.1
    );

    // Make the player eligible and request a respawn; it must carry the same override.
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let respawn_spawn = match s.handle(Inbound::RespawnRequest, addr(1))[0].packet {
        Outbound::RespawnPlayer { spawn, heading, .. } => (spawn, heading),
        _ => panic!("expected RespawnPlayer"),
    };
    assert_eq!(respawn_spawn, connect_spawn, "respawn delivers the same override");
}

#[test]
fn a_pause_edge_surfaces_once_and_the_relay_carries_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let _ = join(&mut s, addr(2)).token;
    s.api().teleport(PlayerId(0), test_frame().pos, 0.0, 0).expect("A");
    s.api().teleport(PlayerId(1), test_frame().pos, 0.0, 0).expect("B");
    let sync = |s: &mut Session, seq: u32, paused: bool| {
        s.handle(
            Inbound::PlayerSync {
                seq,
                frame: Frame { paused, ..test_frame() },
            },
            addr(1),
        )
    };

    sync(&mut s, 1, false);
    assert!(drain!(s, Pause).is_empty(), "not paused: no edge");

    let relay = sync(&mut s, 2, true);
    assert!(
        relay
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RemotePlayerSync { frame, .. } if frame.paused)),
        "the relay carries the pause"
    );
    assert_eq!(
        drain!(s, Pause),
        vec![PlayerPause {
            player: PlayerId(0),
            paused: true
        }]
    );
    assert!(s.api().player(PlayerId(0)).expect("player").paused);

    sync(&mut s, 3, true);
    assert!(drain!(s, Pause).is_empty(), "a paused heartbeat is no new edge");

    // Flickering the menu faster than the edge interval keeps the player paused, relay included.
    let relay = sync(&mut s, 4, false);
    assert!(drain!(s, Pause).is_empty(), "too soon after the last edge");
    assert!(
        relay
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RemotePlayerSync { frame, .. } if frame.paused))
    );
    s.advance(PAUSE_EDGE_INTERVAL);

    sync(&mut s, 5, false);
    assert_eq!(
        drain!(s, Pause),
        vec![PlayerPause {
            player: PlayerId(0),
            paused: false
        }]
    );
    assert!(!s.api().player(PlayerId(0)).expect("player").paused);
}

#[test]
fn spawn_surfaces_on_first_alive_sync_for_connect_and_respawn_not_on_hello_grant_or_resend() {
    // The spawn surfaces when the player is alive in the world: a new connect ped's first frame and a respawn's confirming
    // frame, never at Hello or the grant. The grant carries no ClearWeapons; re-sends and later frames surface nothing.
    let mut s = session();
    join(&mut s, addr(1));

    // The connect Hello alone surfaces NOTHING — the ped is not in the world yet.
    assert!(drain!(s, Spawn).is_empty(), "connect Hello surfaces no spawn");

    // The connect ped's first alive PlayerSync surfaces the spawn exactly once.
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(), // alive: true
        },
        addr(1),
    );
    assert_eq!(
        drain!(s, Spawn),
        vec![PlayerId(0)],
        "the connect ped materializing surfaces one spawn"
    );
    assert!(drain!(s, Spawn).is_empty(), "drained");

    // Respawn GRANT: RespawnPlayer only — no baseline ClearWeapons, and NO spawn surfaced yet (still a corpse).
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        grant
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RespawnPlayer { .. })),
        "a new respawn grants RespawnPlayer"
    );
    assert!(
        !grant
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::ClearWeapons { .. })),
        "the grant carries NO baseline clear (the client clears itself on revival)"
    );
    assert!(drain!(s, Spawn).is_empty(), "the grant alone does not surface a spawn");

    // A grant re-send while still respawning (no alive=true yet): re-grants but still surfaces nothing.
    let resend = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        resend
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RespawnPlayer { .. })),
        "a re-send re-sends the grant"
    );
    assert!(drain!(s, Spawn).is_empty(), "a re-send surfaces no spawn");

    // The CONFIRMING PlayerSync (the client revived and reports alive=true) surfaces the spawn exactly once.
    s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: test_frame(), // alive: true
        },
        addr(1),
    );
    assert_eq!(
        drain!(s, Spawn),
        vec![PlayerId(0)],
        "the confirmed respawn surfaces one spawn"
    );

    // A later alive frame is NOT a fresh spawn (the respawning flag cleared on the first confirm).
    s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: test_frame(),
        },
        addr(1),
    );
    assert!(drain!(s, Spawn).is_empty(), "a later alive frame does not re-surface");
}

#[test]
fn repeats_of_a_spawn_request_tell_the_viewers_nothing_and_regrant_at_a_limited_rate() {
    // A repeat while the connect grant is in flight sends the grant again: twice at once, then once a second. It changes
    // none of the player's traits, so the players it is shown to get no `PlayerTraits` from it.
    let mut s = session();
    let sp = s.api().spawn_point();
    join(&mut s, addr(0));
    sync_pos(&mut s, 1, addr(0), sp.pos);
    let newcomer = crate::test_support::connect(&mut s, addr(1));
    s.api()
        .spawn_player(newcomer.id, sp, skin_for(1), variant_for(1))
        .expect("arm connect spawn");
    let first = s.handle(Inbound::RequestSpawn, addr(1));
    assert!(matches!(first[0].packet, Outbound::SpawnPlayer { .. }), "the grant");
    assert_eq!(
        s.streamed_to(newcomer.id.0),
        vec![addr(0)],
        "shown to the player beside it"
    );
    s.seal_reliable();

    let grants = |sends: &[Send]| {
        sends
            .iter()
            .filter(|sd| matches!(sd.packet, Outbound::SpawnPlayer { .. }))
            .count()
    };
    let repeats: Vec<Send> = (0..10).flat_map(|_| s.handle(Inbound::RequestSpawn, addr(1))).collect();
    assert_eq!(grants(&repeats), 2, "a burst of two repeats");
    assert_eq!(traits_to(&repeats, addr(0), newcomer.id.0), None, "no traits changed");
    s.advance(Duration::from_secs(1));
    let later: Vec<Send> = (0..10).flat_map(|_| s.handle(Inbound::RequestSpawn, addr(1))).collect();
    assert_eq!(grants(&later), 1, "one repeat a second");
}

#[test]
fn request_spawn_grants_only_while_connect_spawn_is_pending() {
    // RequestSpawn re-grants SpawnPlayer while the connect spawn awaits its first alive confirmation, then drops (also
    // during death/respawn); before `spawn_player` arms it, it is a keepalive no-op. Manual handshake (the helper arms).
    let mut s = session();
    assert!(matches!(
        s.client_hello(
            &crate::session::Hello {
                version: PROTOCOL_VERSION,
                name: nm_at(addr(1)),
                binding: crate::test_support::TEST_BINDING,
                password_proof: [0; 32],
                credential: crate::protocol::HelloCredential::NONE,
            },
            addr(1),
        )[0]
        .packet,
        Outbound::ServerHello { .. }
    ));

    // Before the gamemode arms the spawn, RequestSpawn grants NOTHING — it is the PreSpawn keepalive
    // (validate refreshed liveness above, no SpawnPlayer). The player stays in PreSpawn until the gamemode arms it.
    assert!(
        s.handle(Inbound::RequestSpawn, addr(1)).is_empty(),
        "RequestSpawn before spawn_player is a keepalive no-op (no grant)"
    );

    // The gamemode spawns the player; now the client's pull grants.
    let sp = s.api().spawn_point();
    s.api()
        .spawn_player(PlayerId(0), sp, skin_for(0), variant_for(0))
        .expect("arm connect spawn");

    // PreSpawn: the first request grants; a retry (lost grant, still unconfirmed) re-grants the SAME spawn-action.
    assert!(
        matches!(
            s.handle(Inbound::RequestSpawn, addr(1))
                .first()
                .map(|sd| sd.packet.clone()),
            Some(Outbound::SpawnPlayer { .. })
        ),
        "a PreSpawn request grants SpawnPlayer"
    );
    assert!(
        matches!(
            s.handle(Inbound::RequestSpawn, addr(1))
                .first()
                .map(|sd| sd.packet.clone()),
            Some(Outbound::SpawnPlayer { .. })
        ),
        "a retry before confirmation re-grants (idempotent, covers a lost SpawnPlayer)"
    );

    // Confirm alive in-world -> consumes the pending edge; a later stray RequestSpawn is dropped (not a 2nd path).
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(), // alive: true
        },
        addr(1),
    );
    assert!(
        s.handle(Inbound::RequestSpawn, addr(1)).is_empty(),
        "after the connect spawn is confirmed, RequestSpawn is dropped"
    );

    // During death/respawn, RequestSpawn is dropped — that flow owns its own RespawnRequest/RespawnPlayer pair.
    kill(&mut s, addr(1));
    assert!(
        s.handle(Inbound::RequestSpawn, addr(1)).is_empty(),
        "while dead, RequestSpawn is dropped (RespawnRequest owns respawn)"
    );
}

#[test]
fn request_spawn_dropped_if_player_died_before_confirming_connect_spawn() {
    // A player can die (DeathReport commit) BEFORE its first alive PlayerSync, so spawn_pending is
    // still set and respawning is still false. The connect-spawn gate must also require `alive`, so RequestSpawn is
    // NOT re-granted to a server-dead player (respawn owns revival from here).
    let mut s = session();
    assert!(matches!(
        s.client_hello(
            &crate::session::Hello {
                version: PROTOCOL_VERSION,
                name: nm_at(addr(1)),
                binding: crate::test_support::TEST_BINDING,
                password_proof: [0; 32],
                credential: crate::protocol::HelloCredential::NONE,
            },
            addr(1),
        )[0]
        .packet,
        Outbound::ServerHello { .. }
    ));
    // Arm + grant the connect spawn (gamemode-gated), then die before ever confirming it with an alive
    // PlayerSync.
    let sp = s.api().spawn_point();
    s.api()
        .spawn_player(PlayerId(0), sp, skin_for(0), variant_for(0))
        .expect("arm connect spawn");
    assert!(
        !s.handle(Inbound::RequestSpawn, addr(1)).is_empty(),
        "PreSpawn request grants once armed"
    );
    kill(&mut s, addr(1)); // commits death (alive=true, not respawning) before any alive sync
    assert!(
        s.handle(Inbound::RequestSpawn, addr(1)).is_empty(),
        "a player that died before confirming its connect spawn does not get re-granted SpawnPlayer"
    );
}

#[test]
fn death_before_first_spawn_sync_then_stale_alive_frame_does_not_drain_spawn() {
    // A player dying before its first alive frame keeps spawn_pending set while server-dead: a stale or forged alive frame
    // must not surface a spawn, because the edge is gated on the server's `alive`.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, a relay recipient so the stale frame produces a RemotePlayerSync to inspect
    assert!(drain!(s, Spawn).is_empty(), "connect Hello surfaces no spawn");

    // Die before ever confirming the connect spawn (no alive PlayerSync yet): DeathReport commits the death.
    kill(&mut s, addr(1));

    // A stale/forged alive=true frame while the server holds the player DEAD: relay is stamped dead, and no spawn
    // surfaces even though spawn_pending was never consumed.
    let relay = s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(), // alive: true
        },
        addr(1),
    );
    if let Outbound::RemotePlayerSync { frame, .. } = relay[0].packet {
        assert!(
            !frame.alive,
            "the server stamps the relay dead despite the client's alive bit"
        );
    } else {
        panic!("expected RemotePlayerSync");
    }
    assert!(
        drain!(s, Spawn).is_empty(),
        "a stale alive frame on a server-dead player surfaces no spawn"
    );
}

#[test]
fn death_surfaces_to_gamemode_once_per_accepted_death() {
    // An accepted in-order DeathReport surfaces exactly one PlayerDeath to the gamemode; a duplicate
    // report (same event_id, re-acked but not re-committed) surfaces nothing more.
    let mut s = session();
    join(&mut s, addr(1)); // id 0

    kill(&mut s, addr(1));
    assert_eq!(
        drain!(s, Death),
        // No prior damage this life -> unattributed: killer None, weapon = the DeathReport pose (24), part 0.
        vec![PlayerDeath {
            player: PlayerId(0),
            killer: None,
            actor: None,
            world_weapon: None,
            weapon: 24,
            body_part: 0,
        }],
        "the committed death surfaces once"
    );

    // A retransmit of the SAME DeathReport is acked but does not re-commit (ADR 0017) -> no second event.
    kill(&mut s, addr(1));
    assert!(
        drain!(s, Death).is_empty(),
        "a duplicate DeathReport does not surface a second death"
    );
}

#[test]
fn an_unknown_death_pose_is_relayed_as_the_default_pose() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let wasted = |sends: &[Send]| {
        sends
            .iter()
            .find_map(|snd| match snd.packet {
                Outbound::PlayerWasted {
                    weapon,
                    anim_group,
                    anim,
                    ..
                } => Some((weapon, anim_group, anim)),
                _ => None,
            })
            .expect("PlayerWasted relayed")
    };
    let sends = s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 200,
            anim_group: 0xFFFF,
            anim: 0xFFFF,
        },
        addr(1),
    );
    assert_eq!(
        wasted(&sends),
        DEFAULT_DEATH_POSE,
        "a garbage pose never reaches the others"
    );
    assert_eq!(
        drain!(s, Death)[0].weapon,
        u32::from(DEFAULT_DEATH_POSE.0),
        "nor the gamemode"
    );

    // A known group with an anim outside it, and a known pose with a weapon past the means of death, too.
    for (i, (weapon, anim_group, anim)) in [(24, 87, 15), (55, 0, 15)].into_iter().enumerate() {
        let a = addr(3 + i as u16);
        join(&mut s, a);
        let sends = s.handle(
            Inbound::DeathReport {
                event_id: 1,
                weapon,
                anim_group,
                anim,
            },
            a,
        );
        assert_eq!(wasted(&sends), DEFAULT_DEATH_POSE);
    }

    // The poses the game does produce pass as they are: a knock-out, a melee combo hit, the stealth kill.
    for (i, pose) in [(31u8, 0u16, 26u16), (3, 34, 220), (4, 87, 352)]
        .into_iter()
        .enumerate()
    {
        let a = addr(10 + i as u16);
        join(&mut s, a);
        let sends = s.handle(
            Inbound::DeathReport {
                event_id: 1,
                weapon: pose.0,
                anim_group: pose.1,
                anim: pose.2,
            },
            a,
        );
        assert_eq!(wasted(&sends), pose);
    }
}

#[test]
fn gamemode_respawn_decision_overrides_delay_and_point() {
    // A per-death decision set through the facade overrides BOTH the core delay (MIN_RESPAWN_TIME) and
    // the global spawn point. A request before the decision's delay elapses is not eligible; after it, the grant
    // carries the decision's point, not the core SpawnPolicy point.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let core_point = s.api().spawn_point();
    let decided = crate::spawn::SpawnPoint {
        pos: [100.0, 200.0, 30.0],
        heading: 45.0,
        interior: 0,
    };
    assert_ne!(decided.pos, core_point.pos, "decision must differ from the core point");

    kill(&mut s, addr(1));
    s.api()
        .set_respawn(PlayerId(0), Duration::from_secs(10), decided)
        .expect("known id");

    // Dead longer than the core MIN_RESPAWN_TIME but SHORTER than the decision's 10s delay -> still not eligible
    // (the gamemode's longer "when" holds).
    s.advance(MIN_RESPAWN_TIME + Duration::from_secs(1));
    assert!(
        s.handle(Inbound::RespawnRequest, addr(1)).is_empty(),
        "the decision's longer delay is not yet satisfied"
    );

    // Past the decision's delay -> grant at the DECIDED point, not the core SpawnPolicy point.
    s.advance(Duration::from_secs(11));
    let respawn_spawn = match s.handle(Inbound::RespawnRequest, addr(1))[0].packet {
        Outbound::RespawnPlayer { spawn, heading, .. } => (spawn, heading),
        _ => panic!("expected RespawnPlayer"),
    };
    assert_eq!(
        respawn_spawn,
        (decided.pos, decided.wire_heading()),
        "the grant carries the gamemode's chosen point"
    );
}

#[test]
fn set_respawn_rejected_on_live_player_keeps_core_fallback() {
    // A respawn decision is a reaction to a death — set_respawn on a LIVE player is rejected
    // (PlayerNotDead), so no stale pre-death decision can exist. A later death with no reaction grants at the core
    // point/delay.
    use crate::sdk::ApiError;

    let mut s = session();
    join(&mut s, addr(1)); // id 0, alive
    let core_point = s.api().spawn_point();
    let attempted = crate::spawn::SpawnPoint {
        pos: [100.0, 200.0, 30.0],
        heading: 45.0,
        interior: 0,
    };
    assert_ne!(attempted.pos, core_point.pos);

    // Live player -> the decision is refused outright (not silently stored).
    assert_eq!(
        s.api().set_respawn(PlayerId(0), Duration::from_secs(1), attempted),
        Err(ApiError::PlayerNotDead(PlayerId(0)))
    );

    // The player dies; with no on_player_death reaction the grant falls back to the core point.
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let respawn_spawn = match s.handle(Inbound::RespawnRequest, addr(1))[0].packet {
        Outbound::RespawnPlayer { spawn, heading, .. } => (spawn, heading),
        _ => panic!("expected RespawnPlayer"),
    };
    assert_eq!(
        respawn_spawn,
        (core_point.pos, core_point.wire_heading()),
        "no decision was stored; the grant uses the core point"
    );
}

#[test]
fn respawn_decision_dropped_on_disconnect_no_stale_grant_on_id_reuse() {
    // A pending decision is per-player state dropped with the Client on bye/timeout/kick, so a
    // reused id does not inherit the previous owner's respawn point.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let stale = crate::spawn::SpawnPoint {
        pos: [100.0, 200.0, 30.0],
        heading: 45.0,
        interior: 0,
    };
    kill(&mut s, addr(1));
    s.api()
        .set_respawn(PlayerId(0), Duration::from_secs(1), stale)
        .expect("known id");

    // Player A leaves; its id 0 is freed.
    s.closed(addr(1));

    // A new player reuses id 0; its respawn must fall back to the CORE point, never A's stale decision.
    join(&mut s, addr(2)); // id 0 reused
    let core_point = s.api().spawn_point();
    kill(&mut s, addr(2));
    s.advance(MIN_RESPAWN_TIME);
    let respawn_spawn = match s.handle(Inbound::RespawnRequest, addr(2))[0].packet {
        Outbound::RespawnPlayer { spawn, heading, .. } => (spawn, heading),
        _ => panic!("expected RespawnPlayer"),
    };
    assert_eq!(
        respawn_spawn,
        (core_point.pos, core_point.wire_heading()),
        "the reused id respawns at the core point, not the prior owner's stale decision"
    );
    assert_ne!(respawn_spawn.0, stale.pos, "the stale decision did not carry over");
}

#[test]
fn respawning_window_resend_is_idempotent_same_point_no_duplicate_spawned() {
    // With a per-death point, a re-sent RespawnRequest in the respawning window re-sends the SAME grant
    // at the SAME stored point and does NOT re-broadcast PlayerSpawned (no new generation, no duplicate edge).
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the respawning player
    join(&mut s, addr(2)); // id 1, a recipient of the PlayerSpawned edge
    let decided = crate::spawn::SpawnPoint {
        pos: [100.0, 200.0, 30.0],
        heading: 45.0,
        interior: 0,
    };
    s.api()
        .teleport(PlayerId(1), decided.pos, 0.0, 0)
        .expect("at the point");
    kill(&mut s, addr(1));
    s.api()
        .set_respawn(PlayerId(0), Duration::from_secs(1), decided)
        .expect("known id");
    s.advance(Duration::from_secs(2));

    // First request: a NEW grant -> RespawnPlayer to the requester at the decided point AND a PlayerSpawned to the
    // other client.
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    let respawn_to = grant
        .iter()
        .find(|s| matches!(s.packet, Outbound::RespawnPlayer { .. }))
        .expect("requester gets RespawnPlayer");
    assert_eq!(respawn_to.to, vec![addr(1)]);
    assert!(
        matches!(respawn_to.packet, Outbound::RespawnPlayer { spawn, .. } if spawn == decided.pos),
        "the grant carries the decided point"
    );
    assert!(
        grant
            .iter()
            .any(|s| matches!(s.packet, Outbound::PlayerSpawned { heading, .. } if heading == decided.wire_heading())),
        "a new grant broadcasts the spawn edge with the wire heading"
    );

    // Second request (still respawning): re-send the SAME grant at the SAME point, NO new PlayerSpawned.
    let resend = s.handle(Inbound::RespawnRequest, addr(1));
    let respawn_to = resend
        .iter()
        .find(|s| matches!(s.packet, Outbound::RespawnPlayer { .. }))
        .expect("re-send still carries RespawnPlayer");
    assert!(
        matches!(respawn_to.packet, Outbound::RespawnPlayer { spawn, .. } if spawn == decided.pos),
        "the re-send carries the SAME stored point"
    );
    assert!(
        !resend
            .iter()
            .any(|s| matches!(s.packet, Outbound::PlayerSpawned { .. })),
        "a re-send in the respawning window does not duplicate PlayerSpawned"
    );
}
