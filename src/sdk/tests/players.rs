use super::*;

#[test]
fn players_lists_and_looks_up_by_id() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1
    let api = s.api();

    let mut ids: Vec<u32> = api.players().iter().map(|p| p.id.0).collect();
    ids.sort();
    assert_eq!(ids, vec![0, 1]);

    let v = api.player(PlayerId(0)).expect("id 0 is connected");
    assert_eq!(v.id, PlayerId(0));
    assert_eq!(v.name, nm_at(addr(1)));
    assert!(v.alive); // a fresh player is alive
    assert!(api.player(PlayerId(5)).is_none(), "unknown id looks up to None");
}

#[test]
fn spawn_point_reads_the_server_owned_policy() {
    // The spawn the facade exposes is the same point the handshake delivers (one policy source).
    let mut s = session();
    let hello = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert!(matches!(hello[0].packet, Outbound::ServerHello { .. }));
    // The connect spawn rides SpawnPlayer (on RequestSpawn), not the handshake. It is
    // gamemode-gated, so arm it via the facade `spawn_player` (at the policy point) before the pull grants.
    let sp = s.api().spawn_point();
    s.api().spawn_player(PlayerId(0), sp, 9, 1).expect("arm connect spawn");
    let spawn_sends = s.handle(Inbound::RequestSpawn, addr(1));
    let spawn_player = match spawn_sends[0].packet {
        Outbound::SpawnPlayer {
            spawn, heading, area, ..
        } => SpawnPoint {
            pos: spawn,
            heading: heading.to_degrees(),
            interior: area,
        },
        _ => panic!("expected SpawnPlayer"),
    };
    assert_eq!(s.api().spawn_point(), spawn_player);
}

#[test]
fn set_spawn_overrides_the_read_and_clear_restores_the_default() {
    // The gamemode-facing setter moves the spawn the facade reads; clearing it restores the
    // server-core default. Pure policy config — no player is needed and no Send is produced.
    let mut s = session();
    let core_default = s.api().spawn_point();

    let over = SpawnPoint {
        pos: [10.0, 20.0, 30.0],
        heading: 0.5,
        interior: 0,
    };
    s.api().set_spawn(over).expect("finite point");
    assert_eq!(s.api().spawn_point(), over);
    assert_ne!(
        s.api().spawn_point(),
        core_default,
        "override moved spawn off the core default"
    );

    s.api().clear_spawn();
    assert_eq!(s.api().spawn_point(), core_default, "clear restored the core default");
}

#[test]
fn set_spawn_rejects_non_finite_without_changing_the_override() {
    // A non-finite point is rejected (same contract as teleport/add_pickup) and leaves the spawn untouched.
    let mut s = session();
    let before = s.api().spawn_point();
    assert_eq!(
        s.api().set_spawn(SpawnPoint {
            pos: [f32::NAN, 0.0, 0.0],
            heading: 0.0,
            interior: 0,
        }),
        Err(ApiError::InvalidPosition)
    );
    assert_eq!(
        s.api().set_spawn(SpawnPoint {
            pos: [1.0, 2.0, 3.0],
            heading: 0.0,
            interior: MAX_AREA + 1,
        }),
        Err(ApiError::InvalidInterior(MAX_AREA + 1))
    );
    assert_eq!(
        s.api().spawn_point(),
        before,
        "a rejected set leaves the spawn unchanged"
    );
}

#[test]
fn spawn_player_arms_validates_and_is_prespawn_only() {
    // spawn_player arms the spawn info in PreSpawn with set_skin/set_spawn validation, produces no Send, and is rejected
    // once spawned.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0, in PreSpawn (the sdk connect().token does not spawn)
    let sp = s.api().spawn_point();

    // Validation mirrors set_skin/set_spawn (7777 is outside the catalog; CJ 0 is a valid skin).
    assert_eq!(
        s.api().spawn_player(PlayerId(0), sp, 7777, 1),
        Err(ApiError::InvalidSkin(7777))
    );
    assert_eq!(
        s.api().spawn_player(PlayerId(0), sp, 9, 0),
        Err(ApiError::InvalidVariant(0))
    );
    assert_eq!(
        s.api().spawn_player(
            PlayerId(0),
            SpawnPoint {
                pos: [f32::INFINITY, 0.0, 0.0],
                heading: 0.0,
                interior: 0,
            },
            9,
            1
        ),
        Err(ApiError::InvalidPosition)
    );
    assert_eq!(
        s.api()
            .spawn_player(PlayerId(0), SpawnPoint { interior: -1, ..sp }, 9, 1),
        Err(ApiError::InvalidInterior(-1))
    );
    assert_eq!(
        s.api().spawn_player(PlayerId(42), sp, 9, 1),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );

    // A valid arm succeeds in PreSpawn (no Send — the grant is pulled by RequestSpawn).
    assert_eq!(s.api().spawn_player(PlayerId(0), sp, 9, 1), Ok(()));

    // Pull the grant + confirm the spawn -> the player leaves PreSpawn; spawn_player is then rejected.
    s.handle(Inbound::RequestSpawn, addr(1));
    assert_eq!(
        s.api().spawn_player(PlayerId(0), sp, 9, 1),
        Err(ApiError::PlayerAlreadySpawned(PlayerId(0)))
    );
}

#[test]
fn send_message_targets_the_owner_and_rejects_unknown() {
    // Single-recipient server message — a server line on the player's own reliable lane. event_id 2
    // follows the join PlayerSkills push at event_id 1.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0

    let send = s.api().send_message(PlayerId(0), "hi there").expect("known id");
    assert_eq!(send.to, vec![addr(1)]);
    match send.packet {
        Outbound::ServerMessage { event_id, text, .. } => {
            assert_eq!(event_id, 2);
            assert_eq!(&text[..8], b"hi there");
            assert!(text[8..].iter().all(|&b| b == 0), "text is null-padded");
        }
        other => panic!("expected ServerMessage, got {other:?}"),
    }

    assert_eq!(
        s.api().send_message(PlayerId(9), "x"),
        Err(ApiError::PlayerNotFound(PlayerId(9)))
    );
}

#[test]
fn send_chat_reaches_only_the_chosen_recipients_under_the_senders_name() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1
    connect(&mut s, addr(3)); // id 2

    // A duplicate gets one line, a player who is not connected none; the sender only if chosen.
    let to = ChatRecipients::Players(vec![PlayerId(2), PlayerId(2), PlayerId(9)]);
    let sends = s.api().send_chat(PlayerId(0), &to, "team line").expect("known sender");
    let lines = chat_lines(&sends);
    assert_eq!(lines.len(), 1);
    let (recipient, sender, name, text) = lines[0];
    assert_eq!((recipient, sender), (addr(3), 0));
    assert_eq!(name, nm_at(addr(1)), "the sender's name, not a server line");
    assert_eq!(&text[..9], b"team line");

    let sends = s
        .api()
        .send_chat(PlayerId(1), &ChatRecipients::Everyone, "all")
        .expect("known");
    let recipients: Vec<_> = chat_lines(&sends).iter().map(|line| line.0).collect();
    assert_eq!(recipients, vec![addr(1), addr(2), addr(3)]);

    let nobody = ChatRecipients::Players(vec![]);
    assert_eq!(s.api().send_chat(PlayerId(0), &nobody, "x"), Ok(vec![]));
}

#[test]
fn a_chat_line_carries_the_senders_color_of_the_moment() {
    let color_of_line = |sends: &[Send]| match sends[0].packet {
        Outbound::ChatMessage { color, .. } => color,
        ref other => panic!("expected ChatMessage, got {other:?}"),
    };
    let mut s = session();
    connect(&mut s, addr(1));
    let to = ChatRecipients::Everyone;

    let sends = s.api().send_chat(PlayerId(0), &to, "x").expect("known");
    assert_eq!(
        color_of_line(&sends),
        PLAYER_COLOR_DEFAULT,
        "none set: the client draws the theme's"
    );

    let team = s.api().add_team("red", 0xFF0000, true).expect("valid");
    s.api().set_player_team(PlayerId(0), Some(team)).expect("known");
    let sends = s.api().send_chat(PlayerId(0), &to, "x").expect("known");
    assert_eq!(color_of_line(&sends), 0xFF0000, "the team's");

    s.api().set_player_color(PlayerId(0), Some(0x00FF00)).expect("known");
    let sends = s.api().send_chat(PlayerId(0), &to, "x").expect("known");
    assert_eq!(color_of_line(&sends), 0x00FF00, "the mode's own wins");
}

#[test]
fn send_chat_applies_the_chat_policy() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    let to = ChatRecipients::Players(vec![PlayerId(0)]);

    let sends = s
        .api()
        .send_chat(PlayerId(0), &to, " a\nb\u{202e}\x07c ")
        .expect("valid");
    let text = chat_lines(&sends)[0].3;
    assert_eq!(&text[..3], b"abc", "a resource cannot forge extra rows or reorder text");
    assert!(text[3..].iter().all(|&b| b == 0));

    // Over the field: cut on a char boundary, the last two-byte char does not fit.
    let long = format!("{}я", "x".repeat(CHAT_LEN - 1));
    let sends = s.api().send_chat(PlayerId(0), &to, &long).expect("valid");
    let text = chat_lines(&sends)[0].3;
    assert_eq!(&text[CHAT_LEN - 2..], b"x\0");

    assert_eq!(
        s.api().send_chat(PlayerId(0), &to, " \n\x07 "),
        Err(ApiError::EmptyChatLine)
    );
}

#[test]
fn send_chat_from_a_player_who_left_is_refused() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    assert_eq!(
        s.api().send_chat(PlayerId(9), &ChatRecipients::Everyone, "x"),
        Err(ApiError::PlayerNotFound(PlayerId(9)))
    );
    assert_eq!(
        s.api().broadcast_chat(PlayerId(9), "x"),
        vec![],
        "the default broadcast drops it silently"
    );
}

#[test]
fn send_message_segments_build_validated_runs() {
    let mut s = session();
    connect(&mut s, addr(1));
    let segments_of = |send: Send| match send.packet {
        Outbound::ServerMessage {
            text,
            segment_count,
            segments,
            ..
        } => (text, segment_count, segments),
        other => panic!("expected ServerMessage, got {other:?}"),
    };

    let send = s
        .api()
        .send_message_segments(
            PlayerId(0),
            &[("red ", Some(0xFF0000)), ("", Some(0x00FF00)), ("plain", None)],
        )
        .expect("valid");
    let (text, count, segments) = segments_of(send);
    assert_eq!(&text[..9], b"red plain");
    assert_eq!(count, 2, "the empty run does not count");
    assert_eq!(
        segments[0],
        ChatSegment {
            end: 4,
            color: 0xFF0000
        }
    );
    assert_eq!(
        segments[1],
        ChatSegment {
            end: 9,
            color: CHAT_COLOR_DEFAULT
        }
    );

    let (_, count, _) = segments_of(s.api().send_message(PlayerId(0), "plain").expect("valid"));
    assert_eq!(count, 0, "a line without colors carries no segments");

    // A run cut in the middle of a char ends on the boundary before it; the runs past the cut are gone.
    let long = "\u{44F}".repeat(CHAT_LEN / 2 + 1);
    let send = s
        .api()
        .send_message_segments(PlayerId(0), &[("x", Some(1)), (&long, Some(2)), ("gone", Some(3))])
        .expect("truncated");
    let (text, count, segments) = segments_of(send);
    assert_eq!(count, 2);
    assert_eq!(usize::from(segments[1].end), CHAT_LEN - 1);
    assert!(crate::protocol::chat_segments_ok(&text, &segments[..2]));

    let many: Vec<(&str, Option<u32>)> = vec![("x", None); CHAT_SEGMENTS + 1];
    assert_eq!(
        s.api().send_message_segments(PlayerId(0), &many),
        Err(ApiError::TooManyChatSegments(CHAT_SEGMENTS + 1))
    );
    assert_eq!(
        s.api().send_message_segments(PlayerId(0), &[("x", Some(0x0100_0000))]),
        Err(ApiError::InvalidUiColor(0x0100_0000))
    );

    // A NUL would end the text before the runs do, which the client refuses and never acknowledges; a newline or a bidi
    // override would fake a line. They go, as from a chat line, and the runs split what is left.
    let send = s
        .api()
        .send_message_segments(
            PlayerId(0),
            &[("a\0b", Some(1)), ("\n\u{202E}", Some(2)), ("c\td", None)],
        )
        .expect("valid");
    let (text, count, segments) = segments_of(send);
    assert_eq!(&text[..5], b"abcd\0");
    assert_eq!(count, 2, "the run of control characters alone is gone");
    assert_eq!((segments[0].end, segments[1].end), (2, 4));
    assert!(crate::protocol::chat_segments_ok(&text, &segments[..2]));
}

#[test]
fn send_message_to_reaches_root_or_the_listed_players_who_are_still_here() {
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    connect(&mut s, addr(2)); // id 1
    connect(&mut s, addr(3)); // id 2
    s.closed(addr(2));
    let lines = |sends: &[Send]| {
        let mut lines: Vec<_> = sends
            .iter()
            .map(|send| match send.packet {
                Outbound::ServerMessage { ref text, .. } => (send.to.clone(), text[..3].to_vec()),
                ref other => panic!("expected ServerMessage, got {other:?}"),
            })
            .collect();
        lines.sort();
        lines
    };

    // A player who left gets nothing, a duplicate one line.
    let to = ChatRecipients::Players(vec![PlayerId(1), PlayerId(2), PlayerId(2)]);
    let sends = s.api().send_message_to(&to, &[("one", None)]).expect("valid line");
    assert_eq!(lines(&sends), vec![(vec![addr(3)], b"one".to_vec())]);

    let sends = s
        .api()
        .send_message_to(&ChatRecipients::Everyone, &[("al", Some(0xFF0000)), ("l", None)])
        .expect("valid line");
    assert_eq!(
        lines(&sends),
        vec![(vec![addr(1)], b"all".to_vec()), (vec![addr(3)], b"all".to_vec())]
    );

    // A full queue skips only that recipient.
    s.saturate_reliable_tx(0);
    let sends = s
        .api()
        .send_message_to(&ChatRecipients::Everyone, &[("all", None)])
        .expect("valid line");
    assert_eq!(lines(&sends), vec![(vec![addr(3)], b"all".to_vec())]);

    let nobody = ChatRecipients::Players(vec![]);
    assert_eq!(s.api().send_message_to(&nobody, &[("x", None)]), Ok(vec![]));
    assert_eq!(
        s.api()
            .send_message_to(&ChatRecipients::Everyone, &[("x", Some(0x0100_0000))]),
        Err(ApiError::InvalidUiColor(0x0100_0000)),
        "an invalid line fails before any recipient"
    );
}

#[test]
fn set_wanted_validates_and_targets_the_owner() {
    // regression, now owned by the facade: the action sets a player's own wanted level on its reliable
    // stream. event_id 1 was already used by the join PlayerSkills push, so the first SetWanted is event_id 2.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0

    let send = s.api().set_wanted(PlayerId(0), 4).expect("valid set");
    assert_eq!(send.to, vec![addr(1)]);
    assert_eq!(send.packet, Outbound::SetWanted { event_id: 2, level: 4 });
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().wanted,
        4,
        "the server keeps the level"
    );

    let send = s.api().set_wanted(PlayerId(0), 0).expect("valid clear");
    assert_eq!(send.packet, Outbound::SetWanted { event_id: 2, level: 0 });

    // Out-of-range level and unknown id are typed errors (no panic, no send).
    assert_eq!(s.api().set_wanted(PlayerId(0), 7), Err(ApiError::InvalidWantedLevel(7)));
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().wanted,
        0,
        "a refused level is not stored"
    );
    assert_eq!(
        s.api().set_wanted(PlayerId(42), 3),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn set_money_validates_targets_owner_and_persists() {
    // Set_money is an absolute owner-write that the SERVER keeps (unlike set_wanted). event_id 1 was the
    // join PlayerSkills push, so the first SetMoney is event_id 2.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0

    let send = s.api().set_money(PlayerId(0), 5000).expect("valid set");
    assert_eq!(send.to, vec![addr(1)]);
    assert_eq!(
        send.packet,
        Outbound::SetMoney {
            event_id: 2,
            amount: 5000
        }
    );
    // Stored: the facade reads it back (persists; not a latest-relayed value).
    assert_eq!(s.api().player(PlayerId(0)).unwrap().money, 5000);

    // give_money is relative over the stored balance, clamped into range.
    let send = s.api().give_money(PlayerId(0), -2000).expect("valid give");
    assert_eq!(
        send.packet,
        Outbound::SetMoney {
            event_id: 2,
            amount: 3000
        }
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().money, 3000);

    // give_money saturates/clamps into MIN_MONEY..=MAX_MONEY instead of wrapping.
    let send = s.api().give_money(PlayerId(0), i32::MAX).expect("clamped give");
    assert_eq!(
        send.packet,
        Outbound::SetMoney {
            event_id: 2,
            amount: MAX_MONEY
        }
    );

    // Out-of-range absolute set and unknown id are typed errors (no panic, no send).
    assert_eq!(
        s.api().set_money(PlayerId(0), MAX_MONEY + 1),
        Err(ApiError::InvalidMoney(MAX_MONEY + 1))
    );
    assert_eq!(
        s.api().set_money(PlayerId(42), 1),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
    assert_eq!(
        s.api().give_money(PlayerId(42), 1),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn teleport_validates_position_and_targets_the_owner() {
    // Recipient-implicit teleport on the player's own reliable lane. event_id 1 is the join
    // PlayerSkills push, so the first teleport is event_id 2.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0

    // Teleport now also reconciles the player's streamed set (interior scope = area). With no pickups
    // the reconcile is empty, so the Sends are the TeleportPlayer to the owner and, for the new interior, the
    // ScopeChanged after it.
    let sends = s
        .api()
        .teleport(PlayerId(0), [1.5, -2.5, 3.5], 1.25, 18)
        .expect("finite");
    assert_eq!(sends.len(), 2);
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert_eq!(sends[1].packet, Outbound::ScopeChanged { event_id: 2 });
    assert_eq!(
        sends[0].packet,
        Outbound::TeleportPlayer {
            event_id: 2,
            pos: [1.5, -2.5, 3.5],
            heading: 1.25,
            area: 18,
            ground: false,
            camera_behind: false,
        }
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().interior, 18);

    // Non-finite position and unknown id are typed errors (no panic, no send).
    assert_eq!(
        s.api().teleport(PlayerId(0), [f32::NAN, 0.0, 0.0], 0.0, 0),
        Err(ApiError::InvalidPosition)
    );
    assert_eq!(
        s.api().teleport(PlayerId(0), [0.0, 0.0, 0.0], 0.0, -1),
        Err(ApiError::InvalidInterior(-1))
    );
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().interior,
        18,
        "a rejected teleport keeps the scope"
    );
    assert_eq!(
        s.api().teleport(PlayerId(42), [0.0, 0.0, 0.0], 0.0, 0),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn set_respawn_requires_dead_player_validates_and_targets_the_owner() {
    // set_respawn is valid only while dead (PlayerNotDead on a live player), produces no Send; a non-finite point is
    // InvalidPosition, an unknown id PlayerNotFound.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0, alive
    let sp = s.api().spawn_point();
    s.api().spawn_player(PlayerId(0), sp, 9, 1).expect("arm spawn");
    s.handle(Inbound::RequestSpawn, addr(1)); // only a spawned player dies

    let point = SpawnPoint {
        pos: [1.0, 2.0, 3.0],
        heading: 0.5,
        interior: 0,
    };
    // Live player -> rejected.
    assert_eq!(
        s.api().set_respawn(PlayerId(0), Duration::from_secs(5), point),
        Err(ApiError::PlayerNotDead(PlayerId(0)))
    );

    // Commit a death (the SOLE death-commit path), then it is accepted with no Send.
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    assert_eq!(s.api().set_respawn(PlayerId(0), Duration::from_secs(5), point), Ok(()));

    // Non-finite point is rejected before the roster (finite gate first).
    assert_eq!(
        s.api().set_respawn(
            PlayerId(0),
            Duration::from_secs(5),
            SpawnPoint {
                pos: [f32::NAN, 0.0, 0.0],
                heading: 0.0,
                interior: 0,
            }
        ),
        Err(ApiError::InvalidPosition)
    );
    assert_eq!(
        s.api().set_respawn(
            PlayerId(0),
            Duration::from_secs(5),
            SpawnPoint {
                interior: MAX_AREA + 1,
                ..point
            }
        ),
        Err(ApiError::InvalidInterior(MAX_AREA + 1))
    );
    // Unknown id is PlayerNotFound (looked up before the dead/alive gate).
    assert_eq!(
        s.api().set_respawn(PlayerId(42), Duration::from_secs(5), point),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn set_health_and_armor_validate_range_and_target_the_owner() {
    // Absolute owner-write of the recipient's own vital on its reliable lane, each at the next vital revision. `0` is a
    // VALID value (kill/strip) — unlike the additive reward.
    let mut s = session();
    live(&mut s, addr(1)); // id 0

    let vital = |send: &Send| match send.packet {
        Outbound::SetHealth { value, rev, .. } => ("health", value, rev),
        Outbound::SetArmor { value, rev, .. } => ("armor", value, rev),
        ref p => panic!("not a vital set: {p:?}"),
    };
    let send = s.api().set_health(PlayerId(0), 50.0).expect("valid set");
    assert_eq!(send.to, vec![addr(1)]);
    assert_eq!(vital(&send), ("health", 50.0, 1));
    let send = s.api().set_armor(PlayerId(0), 100.0).expect("valid set");
    assert_eq!(vital(&send), ("armor", 100.0, 2));
    assert_eq!(
        s.api().player(PlayerId(0)).map(|p| (p.health, p.armor)),
        Some((50.0, 100.0))
    );

    // Non-finite, negative, over-cap and unknown id are typed errors (no panic, no send). NaN compares unequal
    // to itself, so match the variant rather than `assert_eq!`.
    assert!(matches!(
        s.api().set_health(PlayerId(0), f32::NAN),
        Err(ApiError::InvalidVital(v)) if v.is_nan()
    ));
    assert_eq!(s.api().set_health(PlayerId(0), -1.0), Err(ApiError::InvalidVital(-1.0)));
    assert_eq!(
        s.api().set_armor(PlayerId(0), MAX_VITAL_SET + 1.0),
        Err(ApiError::InvalidVital(MAX_VITAL_SET + 1.0))
    );
    assert_eq!(
        s.api().set_health(PlayerId(42), 50.0),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );

    // 0 is accepted and counts the player dead: nothing heals it back until its death is in.
    let send = s.api().set_health(PlayerId(0), 0.0).expect("zero is valid");
    assert_eq!(vital(&send), ("health", 0.0, 3));
    assert_eq!(
        s.api().set_health(PlayerId(0), 100.0),
        Err(ApiError::PlayerNotAlive(PlayerId(0)))
    );
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 0,
            anim_group: 0,
            anim: 15,
        },
        addr(1),
    );
    assert_eq!(
        s.api().set_armor(PlayerId(0), 50.0),
        Err(ApiError::PlayerNotAlive(PlayerId(0)))
    );
}

#[test]
fn vital_commands_wait_for_the_first_frame_of_a_life() {
    let mut s = session();
    connect(&mut s, addr(1));
    assert_eq!(
        s.api().set_health(PlayerId(0), 50.0),
        Err(ApiError::PlayerNotAlive(PlayerId(0))),
        "PreSpawn"
    );
    let sp = s.api().spawn_point();
    s.api().spawn_player(PlayerId(0), sp, 9, 1).expect("arm spawn");
    s.handle(Inbound::RequestSpawn, addr(1));
    assert_eq!(
        s.api().add_health(PlayerId(0), 10.0, 100.0),
        Err(ApiError::PlayerNotAlive(PlayerId(0))),
        "granted, not yet in the world"
    );
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: crate::protocol::Frame {
                hp: 100.0,
                ..Default::default()
            },
        },
        addr(1),
    );
    assert!(s.api().add_health(PlayerId(0), 10.0, 100.0).is_ok());
}

#[test]
fn set_skin_validates_model_and_targets_the_owner() {
    // Appearance owner-write on the recipient's own reliable lane. event_id 2 follows the join
    // PlayerSkills push at event_id 1. The model is validated against the allowed catalog; variant is opaque.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0, default skin 9

    let send = s.api().set_skin(PlayerId(0), 9, 12345).expect("allowed model");
    assert_eq!(send.to, vec![addr(1)]);
    assert_eq!(
        send.packet,
        Outbound::SetSkin {
            event_id: 2,
            model: 9,
            variant: 12345,
        }
    );
    // The new appearance is now the server-stored state, so the player's view reports it (others read it from
    // the next PlayerTraits, which carry the stored skin+variant).
    let v = s.api().player(PlayerId(0)).expect("player exists");
    assert_eq!((v.skin, v.variant), (9, 12345));

    // A model outside the catalog is a typed error (no send, state unchanged).
    assert_eq!(s.api().set_skin(PlayerId(0), 7777, 1), Err(ApiError::InvalidSkin(7777)));
    // variant 0 is rejected (it cannot be synced deterministically): no send, state unchanged.
    assert_eq!(s.api().set_skin(PlayerId(0), 9, 0), Err(ApiError::InvalidVariant(0)));
    assert_eq!(
        (
            s.api().player(PlayerId(0)).unwrap().skin,
            s.api().player(PlayerId(0)).unwrap().variant
        ),
        (9, 12345)
    );
    // Unknown player id.
    assert_eq!(
        s.api().set_skin(PlayerId(42), 9, 1),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn set_skin_accepts_validated_special_ids() {
    // A validated special id (269) is accepted like a normal skin; one without a mesh (5) is rejected.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0

    let send = s.api().set_skin(PlayerId(0), 269, 3).expect("validated special skin");
    assert_eq!(
        send.packet,
        Outbound::SetSkin {
            event_id: 2,
            model: 269,
            variant: 3,
        }
    );
    assert_eq!(s.api().player(PlayerId(0)).unwrap().skin, 269);

    // A character whose mesh has another name is accepted under its id; so is a dressed skin.
    assert!(s.api().set_skin(PlayerId(0), 271, 1).is_ok());
    assert!(s.api().set_skin(PlayerId(0), 306, 1).is_ok());
    assert_eq!(s.api().set_skin(PlayerId(0), 5, 1), Err(ApiError::InvalidSkin(5)));
    // No character has a second id.
    assert_eq!(s.api().set_skin(PlayerId(0), 300, 1), Err(ApiError::InvalidSkin(300)));
    // The variant>=1 rule still applies to special skins.
    assert_eq!(s.api().set_skin(PlayerId(0), 269, 0), Err(ApiError::InvalidVariant(0)));
}

#[test]
fn set_virtual_world_targets_owner_and_rejects_unknown() {
    // Setting a player's virtual world is server-side scope; the owner gets only ScopeChanged. With no pickups it
    // produces no stream deltas, and an unknown id is PlayerNotFound.
    let mut s = session();
    connect(&mut s, addr(1)); // id 0
    let sends = s.api().set_virtual_world(PlayerId(0), 3).expect("known");
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].to, vec![addr(1)]);
    assert!(matches!(sends[0].packet, Outbound::ScopeChanged { .. }));
    assert_eq!(s.api().set_virtual_world(PlayerId(0), 3), Ok(vec![]), "the same world");
    assert_eq!(s.api().player(PlayerId(0)).unwrap().virtual_world, 3);
    assert_eq!(
        s.api().set_virtual_world(PlayerId(42), 1),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}

#[test]
fn add_health_and_armor_validate_and_target_the_owner() {
    // The named ADDITIVE vital verbs (the demo's health/armor pickup effect) reuse the GiveHealth/
    // GiveArmor packets on the player's own reliable lane. event_id 2 follows the join PlayerSkills push.
    let mut s = session();
    live(&mut s, addr(1)); // id 0

    let send = s.api().add_health(PlayerId(0), 25.0, 100.0).expect("valid add");
    assert_eq!(send.to, vec![addr(1)]);
    assert!(matches!(
        send.packet,
        Outbound::GiveHealth { amount, max, rev: 1, .. } if amount == 25.0 && max == 100.0
    ));

    let send = s.api().add_armor(PlayerId(0), 50.0, 100.0).expect("valid add");
    assert!(matches!(
        send.packet,
        Outbound::GiveArmor { amount, max, rev: 2, .. } if amount == 50.0 && max == 100.0
    ));
    assert_eq!(
        s.api().player(PlayerId(0)).map(|p| (p.health, p.armor)),
        Some((100.0, 50.0))
    );

    // A non-positive amount and unknown id are typed errors (no panic, no send) — the reward sanity gate.
    assert_eq!(
        s.api().add_health(PlayerId(0), 0.0, 100.0),
        Err(ApiError::InvalidRewardAmount(0.0))
    );
    assert_eq!(
        s.api().add_armor(PlayerId(42), 25.0, 100.0),
        Err(ApiError::PlayerNotFound(PlayerId(42)))
    );
}
