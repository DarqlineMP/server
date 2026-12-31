use super::*;
use crate::protocol::{KEEPALIVE_NO_RTT, MAX_NAME_CHARS};

// --- rename ------------------------------------------------------------------------------------

fn name_rows(sends: &[Send], id: u32) -> Vec<(SocketAddr, [u8; NAME_LEN])> {
    let mut rows: Vec<_> = sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::PlayerListEntry {
                id: of,
                listed: true,
                name,
                ..
            } if of == id => Some((snd.to[0], name)),
            _ => None,
        })
        .collect();
    rows.sort();
    rows
}

// The (recipient, name) of the nametags about `id` among the sends.
fn nametag_names(sends: &[Send], id: u32) -> Vec<(SocketAddr, [u8; NAME_LEN])> {
    let mut tags: Vec<_> = sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::PlayerNametag { id: of, name, .. } if of == id => Some((snd.to[0], name)),
            _ => None,
        })
        .collect();
    tags.sort();
    tags
}

#[test]
fn a_rename_reaches_the_players_own_row_those_with_its_row_and_its_viewers_nametag() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let new = name_field("Александр_Смирнов");
    let sends = s.api().set_player_name(PlayerId(0), "Александр_Смирнов").expect("free");
    assert_eq!(name_rows(&sends, 0), vec![(addr(1), new), (addr(2), new)]);
    assert_eq!(
        nametag_names(&sends, 0),
        vec![(addr(2), new)],
        "a player has no nametag of itself"
    );
    assert_eq!(s.api().player(PlayerId(0)).expect("known").name, new);
    assert!(
        s.api()
            .set_player_name(PlayerId(0), "Александр_Смирнов")
            .expect("own")
            .is_empty(),
        "no change, no packet"
    );

    // The relayed frame carries no name: the nametag of the show and of each rename does.
    let relays = s.handle(
        Inbound::PlayerSync {
            seq: 7,
            frame: test_frame(),
        },
        addr(1),
    );
    assert!(
        relays
            .iter()
            .any(|snd| matches!(snd.packet, Outbound::RemotePlayerSync { id: 0, .. })),
        "{relays:?}"
    );
}

#[test]
fn a_new_viewer_gets_the_name_in_the_shows_nametag() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_virtual_world(PlayerId(1), 1).expect("move the viewer away");
    s.api().set_player_name(PlayerId(0), "Иван_Иванов").expect("free");
    let sends = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    assert_eq!(nametag_names(&sends, 0), vec![(addr(2), name_field("Иван_Иванов"))]);
}

#[test]
fn a_rename_is_refused_for_a_bad_or_taken_name_and_changes_nothing() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_player_name(PlayerId(1), "Taken").expect("free");
    let before = s.api().player(PlayerId(0)).expect("known").name;

    let long = "x".repeat(NAME_LEN + 1);
    let chars_33 = "Я".repeat(MAX_NAME_CHARS + 1);
    let bytes_65 = format!("{}xy", "€".repeat(21)); // 23 characters, 63 + 2 bytes
    for bad in [
        "",
        "ab",
        "Яб",
        chars_33.as_str(),
        bytes_65.as_str(),
        " neo2",
        "neo2 ",
        "neo  two",
        "neo\u{A0}two",
        "neo\u{7}two",
        "neo\u{200B}two",
        "neo\0two",
        long.as_str(),
    ] {
        assert!(
            matches!(
                s.api().set_player_name(PlayerId(0), bad),
                Err(crate::sdk::ApiError::InvalidPlayerName(_))
            ),
            "{bad:?}"
        );
    }
    assert_eq!(
        s.api().set_player_name(PlayerId(0), "tAKEN"),
        Err(crate::sdk::ApiError::PlayerNameTaken)
    );
    assert_eq!(s.api().player(PlayerId(0)).expect("known").name, before);
    assert_eq!(
        s.api().set_player_name(PlayerId(9), "Free1"),
        Err(crate::sdk::ApiError::PlayerNotFound(PlayerId(9)))
    );
    assert!(
        s.api().set_player_name(PlayerId(1), "TAKEN").is_ok(),
        "its own, in another case"
    );
    assert!(
        s.api()
            .set_player_name(PlayerId(0), &"Я".repeat(MAX_NAME_CHARS))
            .is_ok(),
        "32 Cyrillic letters fill the whole field"
    );
}

#[test]
fn a_rename_frees_the_old_name_and_takes_the_new() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let old = nm_at(addr(1));
    s.api().set_player_name(PlayerId(0), "Renamed").expect("free");

    let joining = |name| crate::test_support::hello_of(name);
    assert_eq!(
        s.client_hello(&joining(name_field("RENAMED")), addr(2)),
        vec![connect_reject(addr(2), ConnectRefusal::NameTaken)]
    );
    assert!(matches!(
        s.client_hello(&joining(old), addr(2))[0].packet,
        Outbound::ServerHello { .. }
    ));
}

#[test]
fn a_rename_past_a_full_queue_is_kept_and_its_row_sent_later() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.tick();
    s.fill_reliable_tx(1, 0);
    let new = name_field("Renamed");
    let sends = s.api().set_player_name(PlayerId(0), "Renamed").expect("stored anyway");
    assert_eq!(
        name_rows(&sends, 0),
        vec![(addr(1), new)],
        "only the player itself has room"
    );
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(2));
    assert_eq!(name_rows(&s.tick(), 0), vec![(addr(2), new)]);
    assert!(name_rows(&s.tick(), 0).is_empty(), "owed once");
}

// --- chat bubble -------------------------------------------------------------------------------

// The (recipient, subject, time_ms) of the chat bubbles among the sends.
fn bubbles(sends: &[Send]) -> Vec<(SocketAddr, u32, u32)> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::PlayerChatBubble { id, time_ms, .. } => Some((snd.to[0], id, time_ms)),
            _ => None,
        })
        .collect();
    out.sort();
    out
}

#[test]
fn a_chat_bubble_goes_to_the_viewers_and_comes_down() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    join(&mut s, addr(3)); // id 2
    let sends = s
        .api()
        .set_chat_bubble(PlayerId(0), "  hi\n there ", 5000, Some(0xFF8000), Some(20.0))
        .expect("valid");
    assert_eq!(sends.len(), 2, "not to the player itself: {sends:?}");
    for snd in &sends {
        assert_ne!(snd.to[0], addr(1));
        let Outbound::PlayerChatBubble {
            id,
            time_ms,
            distance,
            color,
            ref text,
            ..
        } = snd.packet
        else {
            panic!("{snd:?}");
        };
        assert_eq!((id, color, distance), (0, 0xFF8000, 20.0));
        assert!(time_ms > 4000 && time_ms <= 5000, "{time_ms}");
        assert_eq!(&text[..10], b"hi there\0\0");
    }

    let down = s.api().clear_chat_bubble(PlayerId(0)).expect("known");
    assert_eq!(bubbles(&down), vec![(addr(2), 0, 0), (addr(3), 0, 0)]);
    assert!(
        s.api().clear_chat_bubble(PlayerId(0)).expect("known").is_empty(),
        "already down"
    );
}

#[test]
fn chat_bubble_values_are_checked_before_they_are_stored() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let a = PlayerId(0);
    let long = "x".repeat(crate::protocol::CHAT_BUBBLE_TEXT_LEN);
    let cases = [
        ("", 1000, None, None),
        ("\u{7}\n", 1000, None, None),
        (long.as_str(), 1000, None, None),
        ("hi", 0, None, None),
        ("hi", crate::protocol::CHAT_BUBBLE_MAX_MS + 1, None, None),
        ("hi", 1000, Some(0x0100_0000), None),
        ("hi", 1000, None, Some(0.0)),
        ("hi", 1000, None, Some(-1.0)),
        ("hi", 1000, None, Some(300.5)),
        ("hi", 1000, None, Some(f32::NAN)),
        ("hi", 1000, None, Some(f32::INFINITY)),
    ];
    for (text, time_ms, color, distance) in cases {
        assert!(
            matches!(
                s.api().set_chat_bubble(a, text, time_ms, color, distance),
                Err(crate::sdk::ApiError::InvalidChatBubble(_))
            ),
            "{text:?} {time_ms} {color:?} {distance:?}"
        );
    }
    assert!(
        s.api().clear_chat_bubble(a).expect("known").is_empty(),
        "nothing stored"
    );
    assert!(s.api().set_chat_bubble(a, &"x".repeat(255), 1000, None, None).is_ok());
    assert_eq!(
        s.api().set_chat_bubble(PlayerId(9), "hi", 1000, None, None),
        Err(crate::sdk::ApiError::PlayerNotFound(PlayerId(9)))
    );
}

#[test]
fn a_show_carries_a_live_chat_bubble_for_the_time_left_and_not_an_expired_one() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_virtual_world(PlayerId(1), 1).expect("move B away");
    let sends = s
        .api()
        .set_chat_bubble(PlayerId(0), "hi", 5000, None, None)
        .expect("valid");
    assert!(bubbles(&sends).is_empty(), "not shown to B now");
    let shows = bubbles(&s.api().set_virtual_world(PlayerId(1), 0).expect("back"));
    assert_eq!(shows.len(), 1, "{shows:?}");
    assert_eq!((shows[0].0, shows[0].1), (addr(2), 0));
    assert!(shows[0].2 > 4000 && shows[0].2 <= 5000, "{shows:?}");

    s.api().set_virtual_world(PlayerId(1), 1).expect("away again");
    s.api()
        .set_chat_bubble(PlayerId(0), "hi", 1, None, None)
        .expect("valid");
    s.advance(Duration::from_millis(5));
    let shows = bubbles(&s.api().set_virtual_world(PlayerId(1), 0).expect("back"));
    assert!(shows.is_empty(), "{shows:?}");
    assert!(
        s.api().clear_chat_bubble(PlayerId(0)).expect("known").is_empty(),
        "already over"
    );
}

#[test]
fn a_chat_bubble_past_a_full_queue_is_sent_later_as_it_stands_then() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.fill_reliable_tx(1, 0);
    let sends = s
        .api()
        .set_chat_bubble(PlayerId(0), "hi", 5000, None, None)
        .expect("stored");
    assert!(bubbles(&sends).is_empty());
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(2));
    let later = bubbles(&s.tick());
    assert_eq!(later.len(), 1, "{later:?}");
    assert!(later[0].2 > 0);
    assert!(bubbles(&s.tick()).is_empty(), "owed once");

    s.fill_reliable_tx(1, 0);
    assert!(bubbles(&s.api().clear_chat_bubble(PlayerId(0)).expect("known")).is_empty());
    s.handle(Inbound::ClientAck { ack: 20_000 }, addr(2));
    assert_eq!(bubbles(&s.tick()), vec![(addr(2), 0, 0)], "the takedown too");
}

#[test]
fn a_chat_bubble_is_gone_with_its_player() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api()
        .set_chat_bubble(PlayerId(1), "hi", 5000, None, None)
        .expect("valid");
    s.closed(addr(2));
    deliver_departures(&mut s);
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(3)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(3),
    ); // the reused id 1
    assert!(bubbles(&sends).is_empty());
    assert!(
        s.api().clear_chat_bubble(PlayerId(1)).expect("known").is_empty(),
        "no bubble to take down"
    );
}

#[test]
fn a_hidden_player_is_streamed_to_nobody_and_shown_again_on_its_word() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    sync_pos(&mut s, 2, addr(1), [0.0, 0.0, 0.0]);
    sync_pos(&mut s, 2, addr(2), [5.0, 0.0, 0.0]);
    s.tick();
    assert!(s.api().is_player_streamed(PlayerId(1), PlayerId(0)));

    let sends = s.api().set_visible(PlayerId(0), false).expect("hide");
    assert!(
        recipients(&sends, |p| matches!(p, Outbound::PlayerStreamOut { id: 0, .. }))
            .iter()
            .all(|to| *to != addr(1)),
        "nothing goes to the player itself"
    );
    assert_eq!(
        recipients(&sends, |p| matches!(p, Outbound::PlayerStreamOut { id: 0, .. })),
        vec![addr(2)],
        "the other drops it at once"
    );
    assert!(!s.api().is_player_streamed(PlayerId(1), PlayerId(0)));
    assert!(
        s.api().is_player_streamed(PlayerId(0), PlayerId(1)),
        "a hidden player still sees the others"
    );
    assert!(!s.api().player(PlayerId(0)).expect("there").visible);

    sync_pos(&mut s, 3, addr(1), [6.0, 0.0, 0.0]);
    let later = s.tick();
    assert!(
        recipients(&later, |p| matches!(p, Outbound::RemotePlayerSync { id: 0, .. })).is_empty(),
        "its frames reach nobody"
    );
    assert!(
        s.api().set_visible(PlayerId(0), false).expect("again").is_empty(),
        "no packet for no change"
    );

    s.api().set_visible(PlayerId(0), true).expect("show");
    assert!(
        s.api().is_player_streamed(PlayerId(1), PlayerId(0)),
        "shown again at once"
    );
    assert_eq!(
        s.api().set_visible(PlayerId(9), false),
        Err(ApiError::PlayerNotFound(PlayerId(9)))
    );
}

#[test]
fn a_hidden_player_takes_no_seat_and_a_seated_one_cannot_hide() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    sync_pos(&mut s, 2, addr(1), [0.0, 0.0, 0.0]);
    let spec = crate::vehicles::VehicleSpec {
        model: 411,
        pos: [2.0, 0.0, 0.0],
        heading: 0.0,
        colors: [1, 1],
        clockwise: true,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    let (VehicleId(vehicle), _) = s
        .api()
        .add_vehicle_scoped(spec, WorldScope::default())
        .expect("valid vehicle");
    s.tick();
    s.api().set_visible(PlayerId(0), false).expect("hide");
    assert_eq!(
        s.api()
            .put_player_in_vehicle(PlayerId(0), VehicleId(vehicle), 0)
            .map(|_| ()),
        Err(ApiError::PlayerHidden(PlayerId(0)))
    );
    s.api().set_visible(PlayerId(0), true).expect("show");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vehicle), 0)
        .expect("seated");
    assert_eq!(
        s.api().set_visible(PlayerId(0), false).map(|_| ()),
        Err(ApiError::PlayerInVehicle(PlayerId(0)))
    );
}

#[test]
fn spectating_a_player_ends_when_it_hides() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    sync_pos(&mut s, 2, addr(1), [0.0, 0.0, 0.0]);
    sync_pos(&mut s, 2, addr(2), [5.0, 0.0, 0.0]);
    s.tick();
    s.api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectate");
    s.api().set_visible(PlayerId(1), false).expect("hide");
    s.tick();
    assert!(!s.api().is_player_streamed(PlayerId(0), PlayerId(1)));
    assert_eq!(
        drain!(s, SpectateLoss),
        vec![SpectateLoss {
            player: PlayerId(0),
            target: Some(PlayerId(1).into()),
        }]
    );
}

#[test]
fn an_edit_session_hides_the_player_for_its_length_without_the_gamemodes_word() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    sync_pos(&mut s, 2, addr(1), [0.0, 0.0, 0.0]);
    sync_pos(&mut s, 2, addr(2), [5.0, 0.0, 0.0]);
    s.tick();
    s.api().begin_edit(PlayerId(0), 1.0, 15.0, None).expect("session");
    assert!(
        !s.api().is_player_streamed(PlayerId(1), PlayerId(0)),
        "out of the other's stream"
    );
    assert!(
        s.api().player(PlayerId(0)).expect("there").visible,
        "the gamemode said nothing"
    );
    s.api().end_edit(PlayerId(0));
    assert!(
        s.api().is_player_streamed(PlayerId(1), PlayerId(0)),
        "back with the body"
    );
}

#[test]
fn a_world_change_streams_players_out_both_ways_after_the_last_relayed_frame() {
    let mut s = session();
    let tok_a = join(&mut s, addr(1)).token; // id 0
    let tok_b = join(&mut s, addr(2)).token; // id 1
    s.handle(
        Inbound::PlayerSync {
            seq: 5,
            frame: test_frame(),
        },
        addr(1),
    );
    let sends = s.api().set_virtual_world(PlayerId(0), 1).expect("move A");
    let mut outs: Vec<(SocketAddr, u32, u32, u32)> = sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::PlayerStreamOut {
                id,
                player_token,
                last_seq,
                ..
            } => Some((snd.to[0], id, player_token, last_seq)),
            _ => None,
        })
        .collect();
    outs.sort();
    assert_eq!(
        outs,
        vec![(addr(1), 1, gen_of(tok_b), 0), (addr(2), 0, gen_of(tok_a), 5)],
        "each side drops the other; B's watermark is A's last relayed frame"
    );
    let again = s.api().set_virtual_world(PlayerId(0), 1).expect("same world");
    assert!(
        recipients(&again, |p| matches!(p, Outbound::PlayerStreamOut { .. })).is_empty(),
        "an unchanged world streams nothing"
    );
}

#[test]
fn frames_shots_projectiles_and_satchels_stay_in_their_world() {
    let mut s = session();
    satchel_thrower_pair(&mut s); // id 0 at addr 1, id 1 at addr 2
    join(&mut s, addr(3)); // id 2, stays with the attacker
    s.api().teleport(PlayerId(2), test_frame().pos, 0.0, 0).expect("id 2");
    s.api().set_virtual_world(PlayerId(1), 1).expect("move id 1 away");
    let is_relay = |p: &Outbound| {
        matches!(
            p,
            Outbound::RemotePlayerSync { .. }
                | Outbound::RemoteWeaponShot { .. }
                | Outbound::RemoteProjectileCreate { .. }
                | Outbound::RemoteSatchelDetonate { .. }
        )
    };
    let mut sends = s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: test_frame(),
        },
        addr(1),
    );
    sends.extend(s.handle(shot(1, 24), addr(1)));
    sends.extend(s.handle(throw_satchel(1), addr(1)));
    sends.extend(detonate(&mut s, 2, addr(1), true));
    assert_eq!(
        recipients(&sends, is_relay),
        vec![addr(3); 4],
        "every relay reaches only the attacker's world"
    );
    // The gamemode still sees the accepted actions.
    assert_eq!(drain!(s, WeaponFire).len(), 1);
    assert_eq!(drain!(s, ProjectileCreate).len(), 1);
}

#[test]
fn deaths_respawns_skills_and_animations_stay_in_their_world() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_virtual_world(PlayerId(1), 1).expect("move B away");
    let lifecycle = |p: &Outbound| {
        matches!(
            p,
            Outbound::PlayerWasted { .. }
                | Outbound::PlayerSpawned { .. }
                | Outbound::PlayerSkills { .. }
                | Outbound::ApplyAnimation { .. }
        )
    };
    let mut sends = s.api().set_weapon_skill(PlayerId(1), 2, 500).expect("skill");
    sends.extend(
        s.api()
            .apply_animation(PlayerId(1), "DANCING", "dnce_m_a", looped_anim())
            .expect("anim"),
    );
    sends.extend(s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(2),
    ));
    s.advance(MIN_RESPAWN_TIME);
    sends.extend(s.handle(Inbound::RespawnRequest, addr(2)));
    assert!(
        sends
            .iter()
            .any(|snd| matches!(snd.packet, Outbound::RespawnPlayer { .. })),
        "the respawn was granted"
    );
    assert!(
        !recipients(&sends, lifecycle).contains(&addr(1)),
        "nothing about B reaches the other world"
    );
}

#[test]
fn a_return_to_the_shared_world_shows_the_player_with_its_state() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_virtual_world(PlayerId(1), 1).expect("move B away");
    s.api().set_weapon_skill(PlayerId(1), 2, 500).expect("skill");
    s.api()
        .apply_animation(PlayerId(1), "DANCING", "dnce_m_a", looped_anim())
        .expect("anim");
    let sends = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    let skills: Vec<(SocketAddr, u32, u16)> = sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::PlayerSkills { id, skills, .. } => Some((snd.to[0], id, skills[2])),
            _ => None,
        })
        .collect();
    assert!(skills.contains(&(addr(1), 1, 500)), "A gets B's current skills");
    assert!(skills.iter().any(|&(to, id, _)| to == addr(2) && id == 0), "B gets A's");
    assert_eq!(
        recipients(&sends, |p| matches!(p, Outbound::ApplyAnimation { id: 1, .. })),
        vec![addr(1)],
        "A gets B's current animation"
    );
    // Relays resume.
    let sync = s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: test_frame(),
        },
        addr(1),
    );
    assert_eq!(
        recipients(&sync, |p| matches!(p, Outbound::RemotePlayerSync { .. })),
        vec![addr(2)]
    );
}

#[test]
fn a_stealth_kill_reaches_only_the_world_of_its_parties() {
    let mut s = session();
    let (_, vic) = stealth_pair(&mut s);
    join(&mut s, addr(3)); // id 2
    s.api()
        .set_virtual_world(PlayerId(2), 1)
        .expect("move the observer away");
    let sends = handle_stealth(&mut s, stealth_request(1, 1, gen_of(vic)), addr(1));
    assert_eq!(
        recipients(&sends, |p| matches!(p, Outbound::RemoteStealthKill { .. })),
        vec![addr(1), addr(2)]
    );
}

#[test]
fn hitscan_and_melee_from_another_world_are_not_credited() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    sync_victim_close(&mut s);
    arm_melee(&mut s, 4);
    s.api()
        .set_virtual_world(PlayerId(0), 1)
        .expect("move the attacker away");
    s.handle(shot(1, 24), addr(1));
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    s.handle(report(2, 0, gen_of(atk), 0, 4), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 0, "neither report is credited");
    assert!(drain!(s, Damage).is_empty());
}

#[test]
fn a_seated_player_leaves_its_vehicle_on_a_world_or_interior_change() {
    use crate::protocol::OCCUPANCY_EXIT;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    let sends = s.api().set_virtual_world(PlayerId(0), 1).expect("move A");
    assert_eq!(occupancy(&sends), vec![(addr(1), 0, 0, OCCUPANCY_EXIT)]);
    assert_eq!(s.api().player_vehicle(PlayerId(0)), None);
    // The ex-driver no longer controls the vehicle, whatever its client keeps sending.
    let before = s.api().vehicle(VehicleId(vid)).unwrap().pos;
    let mut moved = before;
    moved[0] += 10.0;
    let frame = vehicle_frame(&mut s, addr(1), vid, driving_state(moved));
    assert!(frame.is_empty());
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, before);
    // No server put across worlds either.
    assert_eq!(
        s.api().put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0),
        Err(crate::sdk::ApiError::VehicleInOtherWorld(VehicleId(vid)))
    );
    // Back in the vehicle's world: a teleport into an interior takes it out too.
    s.api().set_virtual_world(PlayerId(0), 0).expect("back");
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("put back");
    let pos = s.api().spawn_point().pos;
    let sends = s.api().teleport(PlayerId(0), pos, 0.0, 5).expect("teleport");
    assert_eq!(occupancy(&sends), vec![(addr(1), 0, 0, OCCUPANCY_EXIT)]);
    assert_eq!(s.api().player_vehicle(PlayerId(0)), None);
    // The exit precedes the teleport on the player's stream: the client leaves the seat, then moves. The sends to one
    // player are in its stream order.
    let event_of = |want: fn(&Outbound) -> bool| {
        sends
            .iter()
            .position(|snd| snd.to == vec![addr(1)] && want(&snd.packet))
    };
    let exit = event_of(|p| matches!(p, Outbound::VehicleOccupancy { .. })).expect("exit");
    let teleport = event_of(|p| matches!(p, Outbound::TeleportPlayer { .. })).expect("teleport");
    assert!(exit < teleport);
}

#[test]
fn a_teleport_within_the_interior_leaves_the_vehicle_where_it_is() {
    use crate::protocol::OCCUPANCY_EXIT;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    let before = s.api().vehicle(VehicleId(vid)).unwrap().pos;
    let to = [before[0] + 100.0, before[1], before[2]];
    let sends = s.api().teleport(PlayerId(0), to, 0.0, 0).expect("teleport");
    assert_eq!(s.api().player_vehicle(PlayerId(0)), None);
    let at = |want: fn(&Outbound) -> bool| sends.iter().position(|snd| want(&snd.packet));
    let exit = at(|p| {
        matches!(
            p,
            Outbound::VehicleOccupancy {
                kind: OCCUPANCY_EXIT,
                ..
            }
        )
    });
    let teleport = at(|p| matches!(p, Outbound::TeleportPlayer { .. }));
    assert!(exit.expect("exit") < teleport.expect("teleport"));
    let landed = Frame {
        pos: to,
        ..test_frame()
    };
    send_frame(&mut s, addr(1), 2, landed);
    assert_eq!(s.api().player(PlayerId(0)).unwrap().pos, to);
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, before);
}

#[test]
fn a_seated_teleport_without_room_for_exit_and_teleport_changes_nothing() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    s.fill_reliable_tx(0, 1);
    let pos = s.api().spawn_point().pos;
    for interior in [0, 5] {
        assert_eq!(
            s.api().teleport(PlayerId(0), pos, 0.0, interior),
            Err(crate::sdk::ApiError::ReliableQueueFull)
        );
        assert_eq!(
            s.api().player_vehicle(PlayerId(0)),
            Some((VehicleId(vid), 0)),
            "still seated"
        );
    }
}

#[test]
fn a_stream_in_snapshot_goes_whole_or_not_at_all() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_virtual_world(PlayerId(1), 1).expect("move B away");
    s.api()
        .apply_animation(PlayerId(1), "DANCING", "dnce_m_a", looped_anim())
        .expect("anim");
    s.fill_reliable_tx(0, 1); // skills fit, the animation would not
    let sends = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    assert!(
        !sends
            .iter()
            .any(|snd| snd.to == vec![addr(1)] && matches!(snd.packet, Outbound::PlayerSkills { id: 1, .. })),
        "no partial snapshot"
    );
    let pos = s.api().spawn_point().pos;
    let sync = s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: Frame {
                pos,
                keys: 0, // a movement key would cancel B's animation
                ..test_frame()
            },
        },
        addr(2),
    );
    assert!(
        recipients(&sync, |p| matches!(p, Outbound::RemotePlayerSync { .. })).is_empty(),
        "B is not shown to A yet"
    );
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    let tick = s.tick();
    let to_a = |want: fn(&Outbound) -> bool| tick.iter().any(|snd| snd.to == vec![addr(1)] && want(&snd.packet));
    assert!(to_a(|p| matches!(p, Outbound::PlayerSkills { id: 1, .. })));
    assert!(to_a(|p| matches!(p, Outbound::ApplyAnimation { id: 1, .. })));
}

#[test]
fn a_reused_id_is_streamed_afresh() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.closed(addr(2));
    deliver_departures(&mut s);
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(3)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(3),
    );
    let tok_c = match sends[0].packet {
        Outbound::ServerHello { id: 1, token, .. } => token,
        ref p => panic!("expected ServerHello for id 1, got {p:?}"),
    };
    assert_eq!(
        recipients(&sends, |p| matches!(
            p,
            Outbound::PlayerSkills { id: 1, player_token, .. } if *player_token == gen_of(tok_c)
        )),
        vec![addr(1), addr(3)],
        "the reused id streams in to A with the new generation"
    );
    let sends = s.api().set_virtual_world(PlayerId(1), 1).expect("move C");
    assert_eq!(
        recipients(&sends, |p| matches!(
            p,
            Outbound::PlayerStreamOut { id: 1, player_token, .. } if *player_token == gen_of(tok_c)
        )),
        vec![addr(1)]
    );
}

#[test]
fn a_full_queue_delays_the_stream_out_but_not_the_isolation() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.saturate_reliable_tx(0);
    let sends = s.api().set_virtual_world(PlayerId(1), 1).expect("move B away");
    assert_eq!(
        recipients(&sends, |p| matches!(p, Outbound::PlayerStreamOut { .. })),
        vec![addr(2)],
        "only B's hide of A fits; A's hide of B does not"
    );
    let sync = s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(2),
    );
    assert!(
        recipients(&sync, |p| matches!(p, Outbound::RemotePlayerSync { .. })).is_empty(),
        "B's frames stop reaching A anyway"
    );
    // Once A acks, the next reconcile delivers the owed hide past B's last frame.
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    let tick = s.tick();
    assert!(tick.iter().any(
        |snd| snd.to == vec![addr(1)] && matches!(snd.packet, Outbound::PlayerStreamOut { id: 1, last_seq: 1, .. })
    ));
    assert!(
        !s.tick()
            .iter()
            .any(|snd| matches!(snd.packet, Outbound::PlayerStreamOut { .. })),
        "the hide goes out once"
    );
}

// --- player list ---------------------------------------------------------------------------

// The (recipient, id, listed, name) rows among the sends.
fn list_rows(sends: &[Send]) -> Vec<(SocketAddr, u32, bool, [u8; NAME_LEN])> {
    let mut rows: Vec<_> = sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::PlayerListEntry { id, listed, name, .. } => Some((snd.to[0], id, listed, name)),
            _ => None,
        })
        .collect();
    rows.sort();
    rows
}

fn far_frame() -> Frame {
    Frame {
        pos: [3000.0, 3000.0, 10.0],
        ..test_frame()
    }
}

#[test]
fn everyone_is_listed_by_default_past_the_stream_and_in_any_world() {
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
    );
    assert_eq!(
        list_rows(&sends),
        vec![(addr(1), 1, true, nm_at(addr(2))), (addr(2), 0, true, nm_at(addr(1)))],
        "each gets the other's row at the join, already before a spawn, and no row of itself"
    );

    let sends = s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    assert!(list_rows(&sends).is_empty(), "another world stays listed");
}

#[test]
fn a_player_past_the_stream_stays_on_the_default_list() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let far = s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: far_frame(),
        },
        addr(2),
    );
    let tick = s.tick();
    assert_eq!(hidden_to(&tick, 1), vec![addr(1)], "hidden from A");
    assert!(
        list_rows(&far).is_empty() && list_rows(&tick).is_empty(),
        "and still listed"
    );
}

#[test]
fn a_leaver_goes_off_the_list_and_a_reused_id_comes_back_with_its_name() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.closed(addr(2));
    assert_eq!(
        list_rows(&s.tick()),
        vec![(addr(1), 1, false, [0; NAME_LEN])],
        "the next reconcile takes the row away"
    );
    assert!(list_rows(&s.tick()).is_empty(), "once");

    join(&mut s, addr(3)); // id 1 again
    s.closed(addr(3));
    deliver_departures(&mut s);
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(4)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(4),
    );
    let to_a: Vec<_> = list_rows(&sends).into_iter().filter(|r| r.0 == addr(1)).collect();
    assert_eq!(to_a.len(), 2, "the old owner's removal, then the new row");
    assert!(
        sends.iter().position(|snd| matches!(
            snd.packet,
            Outbound::PlayerListEntry { id: 1, listed: false, .. } if snd.to == vec![addr(1)]
        )) < sends.iter().position(|snd| matches!(
            snd.packet,
            Outbound::PlayerListEntry { id: 1, listed: true, .. } if snd.to == vec![addr(1)]
        )),
        "the removal goes first"
    );
    assert!(
        to_a.contains(&(addr(1), 1, true, nm_at(addr(4)))),
        "the new owner's name"
    );
}

#[test]
fn the_world_scope_lists_the_viewers_world_in_any_interior() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    let sends = s.api().set_player_list_scope(crate::sdk::PlayerListScope::World);
    assert_eq!(
        list_rows(&sends),
        vec![(addr(1), 1, false, [0; NAME_LEN]), (addr(2), 0, false, [0; NAME_LEN])],
        "the scope applies at once, both ways"
    );

    let sends = s.api().set_virtual_world(PlayerId(1), 0).expect("known");
    assert_eq!(
        list_rows(&sends),
        vec![(addr(1), 1, true, nm_at(addr(2))), (addr(2), 0, true, nm_at(addr(1)))],
        "the same world lists them again"
    );

    let sp = s.api().spawn_point().pos;
    let sends = s.api().teleport(PlayerId(1), sp, 0.0, 3).expect("into an interior");
    let rows = list_rows(&sends);
    assert!(
        rows.is_empty(),
        "an interior does not take a player off the list: {rows:?}"
    );
    assert_eq!(s.api().player_list_scope(), crate::sdk::PlayerListScope::World);
}

// The (recipient, rows) of the ping packets among the sends.
fn list_pings(sends: &[Send]) -> Vec<(SocketAddr, Vec<(u32, u16)>)> {
    let mut pings: Vec<_> = sends
        .iter()
        .filter_map(|snd| match &snd.packet {
            Outbound::PlayerListPing { rows } => Some((snd.to[0], rows.clone())),
            _ => None,
        })
        .collect();
    pings.sort();
    pings
}

// Tells the server how many rows of other players the list of `from` shows, its `event_id`-th event on the lane.
fn show_list(s: &mut Session, from: SocketAddr, event_id: u32, rows: u16) -> Vec<Send> {
    let sends = s.handle(Inbound::PlayerListShown { event_id, rows }, from);
    assert_eq!(
        server_ack_to(&sends, from),
        Some(event_id),
        "acknowledged, taken or not"
    );
    sends
}

#[test]
fn the_keepalive_brings_each_open_list_the_ping_of_the_rows_it_shows() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    join(&mut s, addr(3)); // id 2, not measured yet
    s.set_rtt_for_test(&addr(1), std::time::Duration::from_millis(35));
    s.set_rtt_for_test(&addr(2), std::time::Duration::from_millis(80));
    assert_eq!(s.api().player_ping(PlayerId(1)), Some(80));
    assert!(
        list_pings(&s.keepalive()).is_empty(),
        "a list starts closed and gets no pings"
    );

    s.api().set_virtual_world(PlayerId(2), 7).expect("known");
    s.api().set_player_list_scope(crate::sdk::PlayerListScope::World);
    show_list(&mut s, addr(1), 1, 5);
    show_list(&mut s, addr(2), 1, 5);
    show_list(&mut s, addr(3), 1, 5);
    assert_eq!(
        list_pings(&s.keepalive()),
        vec![(addr(1), vec![(1, 80)]), (addr(2), vec![(0, 35)])],
        "the rows of each list with player_ping's value, no own row, nothing for an empty list"
    );

    s.api().set_player_list_scope(crate::sdk::PlayerListScope::All);
    show_list(&mut s, addr(3), 2, 0);
    assert_eq!(
        list_pings(&s.keepalive()),
        vec![
            (addr(1), vec![(1, 80), (2, KEEPALIVE_NO_RTT)]),
            (addr(2), vec![(0, 35), (2, KEEPALIVE_NO_RTT)]),
        ],
        "a player with no round trip yet goes as not measured; a closed list gets nothing"
    );

    show_list(&mut s, addr(1), 2, 1);
    show_list(&mut s, addr(2), 2, 0);
    assert_eq!(
        list_pings(&s.keepalive()),
        vec![(addr(1), vec![(1, 80)])],
        "only the first rows by id the list shows"
    );
}

#[test]
fn a_list_showing_more_rows_than_a_datagram_holds_gets_one_datagram() {
    let mut s = session();
    let max = crate::protocol::PLAYER_LIST_PING_MAX_ROWS;
    for i in 0..=max as u16 + 5 {
        join(&mut s, addr(1 + i)); // id i
    }
    // The rows past half the queue come with later reconciles.
    for _ in 0..3 {
        s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
        s.tick();
    }
    show_list(&mut s, addr(1), 1, crate::roster::MAX_PLAYERS as u16 - 1);
    let pings = list_pings(&s.keepalive());
    assert_eq!(pings.len(), 1, "one packet, to the open list only");
    let (to, rows) = &pings[0];
    assert_eq!(*to, addr(1));
    assert_eq!(
        rows.iter().map(|r| r.0).collect::<Vec<_>>(),
        (1..=max as u32).collect::<Vec<_>>(),
        "the first rows by id that fit one datagram"
    );
}

#[test]
fn opening_and_closing_the_list_often_sends_no_more_pings() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let mut event_id = 0;
    let mut toggle = |s: &mut Session, rows: u16| {
        event_id += 1;
        let sends = show_list(s, addr(1), event_id, rows);
        assert!(list_pings(&sends).is_empty(), "the list's state sends no pings itself");
    };
    for _ in 0..50 {
        toggle(&mut s, 1);
        toggle(&mut s, 0);
    }
    assert!(
        list_pings(&s.keepalive()).is_empty(),
        "closed at the keepalive: nothing"
    );
    for _ in 0..50 {
        toggle(&mut s, 0);
        toggle(&mut s, 1);
    }
    assert_eq!(
        list_pings(&s.keepalive()),
        vec![(addr(1), vec![(1, KEEPALIVE_NO_RTT)])],
        "open at the keepalive: one packet a second"
    );
}

#[test]
fn a_list_with_more_rows_than_other_players_can_fill_is_dropped() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    show_list(&mut s, addr(1), 1, 1);
    show_list(&mut s, addr(1), 2, crate::roster::MAX_PLAYERS as u16);
    show_list(&mut s, addr(1), 3, u16::MAX);
    assert_eq!(
        list_pings(&s.keepalive()),
        vec![(addr(1), vec![(1, KEEPALIVE_NO_RTT)])],
        "the list keeps the rows it showed"
    );
}

// --- player color ----------------------------------------------------------------------------

// The (recipient, color) of the nametags and of the list rows about `id` among the sends.
type ColorSends = Vec<(SocketAddr, u32)>;

fn color_sends(sends: &[Send], id: u32) -> (ColorSends, ColorSends) {
    let mut tags = Vec::new();
    let mut rows = Vec::new();
    for snd in sends {
        match snd.packet {
            Outbound::PlayerNametag { id: of, color, .. } if of == id => tags.push((snd.to[0], color)),
            Outbound::PlayerListEntry { id: of, color, .. } if of == id => rows.push((snd.to[0], color)),
            _ => {}
        }
    }
    tags.sort();
    rows.sort();
    (tags, rows)
}

#[test]
fn a_color_reaches_the_viewers_nametag_and_row_and_the_players_own_row() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sends = s.api().set_player_color(PlayerId(0), Some(0xFF8000)).expect("known");
    let (tags, rows) = color_sends(&sends, 0);
    assert_eq!(tags, vec![(addr(2), 0xFF8000)], "a player has no nametag of itself");
    assert_eq!(rows, vec![(addr(1), 0xFF8000), (addr(2), 0xFF8000)]);
    assert_eq!(s.api().player(PlayerId(0)).unwrap().color, Some(0xFF8000));

    let again = s.api().set_player_color(PlayerId(0), Some(0xFF8000)).expect("known");
    assert!(again.is_empty(), "no change, no packet");
}

#[test]
fn the_modes_color_beats_the_team_and_nil_returns_to_it() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let team = s.api().add_team("red", 0xFF0000, true).expect("valid");

    let joined = s.api().set_player_team(PlayerId(0), Some(team)).expect("known");
    assert_eq!(
        color_sends(&joined, 0).1,
        vec![(addr(1), 0xFF0000), (addr(2), 0xFF0000)]
    );

    let recolored = s.api().set_team_color(team, 0xFF00FF).expect("known");
    assert_eq!(color_sends(&recolored, 0).0, vec![(addr(2), 0xFF00FF)]);

    s.api().set_player_color(PlayerId(0), Some(0x00FF00)).expect("known");
    assert!(
        s.api().set_team_color(team, 0x0000FF).expect("known").is_empty(),
        "the mode's color stands over a team change"
    );
    let back = s.api().set_player_color(PlayerId(0), None).expect("known");
    assert_eq!(color_sends(&back, 0).0, vec![(addr(2), 0x0000FF)]);

    let left = s.api().remove_team(team).expect("known");
    assert_eq!(color_sends(&left, 0).0, vec![(addr(2), PLAYER_COLOR_DEFAULT)]);
    assert_eq!(s.api().player(PlayerId(0)).unwrap().color, None, "the theme's");
}

#[test]
fn a_bad_color_or_player_is_refused_and_changes_nothing() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    assert!(matches!(
        s.api().set_player_color(PlayerId(0), Some(0x100_0000)),
        Err(ApiError::InvalidNametag(_))
    ));
    assert!(matches!(
        s.api().set_player_color(PlayerId(42), Some(0xFF0000)),
        Err(ApiError::PlayerNotFound(_))
    ));
    assert_eq!(s.api().player(PlayerId(0)).unwrap().color, None);
}

#[test]
fn a_new_show_and_row_carry_the_color_and_it_goes_with_a_disconnect() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    s.api().set_player_color(PlayerId(0), Some(0x123456)).expect("known");
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert_eq!(
        color_sends(&sends, 0).1,
        vec![(addr(2), 0x123456)],
        "the joiner's row of it"
    );

    s.closed(addr(1));
    join(&mut s, addr(3)); // id 0 again
    assert_eq!(
        s.api().player(PlayerId(0)).unwrap().color,
        None,
        "a reused id does not inherit it"
    );
}

#[test]
fn a_full_queue_delays_the_color_until_a_reconcile() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.saturate_reliable_tx(1);
    let sends = s
        .api()
        .set_player_color(PlayerId(0), Some(0xABCDEF))
        .expect("the state lands");
    let (tags, rows) = color_sends(&sends, 0);
    assert!(tags.is_empty(), "the viewer's queue is full");
    assert_eq!(rows, vec![(addr(1), 0xABCDEF)], "only the player's own row went");

    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(2));
    let (tags, rows) = color_sends(&s.tick(), 0);
    assert_eq!(tags, vec![(addr(2), 0xABCDEF)]);
    assert_eq!(rows, vec![(addr(2), 0xABCDEF)]);
    assert_eq!(color_sends(&s.tick(), 0), (vec![], vec![]), "once");
}

#[test]
fn the_stream_scope_follows_the_players_shown() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sends = s.api().set_player_list_scope(crate::sdk::PlayerListScope::Stream);
    assert!(list_rows(&sends).is_empty(), "both are shown and listed");

    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: far_frame(),
        },
        addr(2),
    );
    assert_eq!(
        list_rows(&s.tick()),
        vec![(addr(1), 1, false, [0; NAME_LEN]), (addr(2), 0, false, [0; NAME_LEN])],
        "off the list in the pass that hides them"
    );
}

#[test]
fn a_full_queue_delays_the_rows_and_leaves_room_for_the_rest() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    s.saturate_reliable_tx(0);
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert_eq!(
        list_rows(&sends),
        vec![(addr(2), 0, true, nm_at(addr(1)))],
        "no room for B's row at A"
    );
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    assert_eq!(
        list_rows(&s.tick()),
        vec![(addr(1), 1, true, nm_at(addr(2)))],
        "the next reconcile delivers it"
    );
    assert!(list_rows(&s.tick()).is_empty(), "once");
}

#[test]
fn a_row_keeps_half_the_queue_free() {
    let mut s = session();
    const OTHERS: usize = crate::reliable::MAX_PENDING_RELIABLE;
    let half = crate::reliable::MAX_PENDING_RELIABLE / 2;
    let rows_to_a = |sends: &[Send]| list_rows(sends).into_iter().filter(|r| r.0 == addr(1)).count();
    s.api().set_player_list_scope(crate::sdk::PlayerListScope::World);
    join(&mut s, addr(1)); // id 0
    s.api().set_virtual_world(PlayerId(0), 9).expect("alone in its world");
    for i in 0..OTHERS as u16 {
        join(&mut s, addr(2 + i));
    }
    let ack = |s: &mut Session| {
        s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    };
    ack(&mut s);
    // Two bundles above the half: the rows fill them and stop.
    s.fill_reliable_tx(0, half + 2);

    let sends = s.api().set_player_list_scope(crate::sdk::PlayerListScope::All);
    let first = rows_to_a(&sends);
    assert!(first > 0 && first < OTHERS);
    assert_eq!(s.reliable_room(0), half, "the other half stays free");
    assert_eq!(rows_to_a(&s.tick()), 0, "and nothing was acked yet");
    ack(&mut s);
    assert_eq!(
        rows_to_a(&s.tick()),
        OTHERS - first,
        "the rest come with a later reconcile"
    );
}
