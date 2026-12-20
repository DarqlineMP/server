use super::*;

// --- disconnect/cleanup: id-reuse and stale-state regressions (ADR 0021). ---------------

#[test]
fn a_voice_channel_membership_ends_with_its_game_connection_on_a_server_without_voice() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let channel = s
        .api()
        .add_voice_channel("Team", false, false, crate::sdk::ChannelSound::Normal)
        .expect("valid");
    s.api().add_voice_channel_player(channel, PlayerId(0)).expect("room");
    s.closed(addr(1));
    join(&mut s, addr(2)); // id 0 reused
    s.voice_pass();
    let members = &s.voice.plane.channel(channel.0).expect("there").members;
    assert!(members.is_empty(), "the slot went with the connection: {members:?}");
    assert_eq!(s.api().voice_channel_players(channel), Some(vec![]));
}

#[test]
fn static_latch_does_not_survive_disconnect_on_id_reuse() {
    // A static pickup's enter-latch is per-player state freed with the Client on removal, so a reused id gets a
    // FRESH interaction rather than being suppressed as "already inside" by the previous owner's latch.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    // A static pickup at the spawn — the player's last-known position is seeded there at join, so the
    // pickup is in touch range and streamed to it (the touch passes the proximity AND streamed gates).
    let spawn = s.api().spawn_point().pos;
    let (pickup, _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1318,
            pos: spawn,
            behavior: PickupBehavior::Static,
            ..Default::default()
        })
        .expect("valid pickup");

    // First entry latches the player inside and surfaces one interaction; a re-touch while latched surfaces none.
    s.handle(
        Inbound::PickupTouch {
            event_id: 1,
            pickup_id: pickup.0,
        },
        addr(1),
    );
    assert_eq!(drain!(s, PickupTouch).len(), 1, "first entry surfaces one interaction");
    s.handle(
        Inbound::PickupTouch {
            event_id: 2,
            pickup_id: pickup.0,
        },
        addr(1),
    );
    assert!(
        drain!(s, PickupTouch).is_empty(),
        "a re-touch while latched is suppressed"
    );

    // Player A leaves; its id 0 and its static latch are freed through the removal seam.
    s.closed(addr(1));

    // A new player reuses id 0; touching the SAME static pickup surfaces a fresh interaction, not A's latch.
    join(&mut s, addr(2)); // id 0 reused
    s.handle(
        Inbound::PickupTouch {
            event_id: 1,
            pickup_id: pickup.0,
        },
        addr(2),
    );
    assert_eq!(
        drain!(s, PickupTouch).len(),
        1,
        "the reused id is not suppressed by the previous owner's latch"
    );
}

#[test]
fn timeout_prune_routes_through_the_removal_seam() {
    // Bulk timeout prune shares the single removal seam, so it frees the id slot AND the static latch (not just
    // the by_addr entry) — the same cleanup as bye/kick.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    // At the spawn (seeded as the player's last-known position at join) so the touch is in range and
    // the pickup is streamed to the player.
    let spawn = s.api().spawn_point().pos;
    let (pickup, _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1318,
            pos: spawn,
            behavior: PickupBehavior::Static,
            ..Default::default()
        })
        .expect("valid pickup");
    s.handle(
        Inbound::PickupTouch {
            event_id: 1,
            pickup_id: pickup.0,
        },
        addr(1),
    );
    assert!(
        s.api().static_latched(PickupId(pickup.0), PlayerId(0)),
        "the touch latched the player inside"
    );

    // Time the client out; prune removes it through the seam, freeing the latch and the id slot.
    s.advance(Duration::from_secs(30));
    s.tick();
    assert!(
        !s.api().static_latched(PickupId(pickup.0), PlayerId(0)),
        "prune freed the static latch via the removal seam"
    );

    // Once the departure reached the resources the id slot is free: a new player reuses id 0.
    deliver_departures(&mut s);
    let hello_sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert!(
        matches!(hello_sends[0].packet, Outbound::ServerHello { id: 0, .. }),
        "the freed id 0 is reused"
    );
}

#[test]
fn in_flight_respawn_grant_does_not_survive_disconnect_on_id_reuse() {
    // The in-flight respawn grant state (respawning + granted_spawn) lives in PlayerState, dropped with the
    // Client. A reused id starts alive and not-respawning, so a stray RespawnRequest does not re-send a grant.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    // Grant a respawn -> A is now in the respawning window (granted, awaiting its alive=true confirmation).
    assert!(
        !s.handle(Inbound::RespawnRequest, addr(1)).is_empty(),
        "the eligible dead player gets a grant"
    );

    // A leaves mid-respawn; id 0 frees with its respawning/granted_spawn state.
    s.closed(addr(1));

    // A new player reuses id 0. It is alive and not respawning: a RespawnRequest must NOT re-send a grant (no
    // inherited respawning window), proving the in-flight grant did not carry over.
    join(&mut s, addr(2)); // id 0 reused
    assert!(
        s.handle(Inbound::RespawnRequest, addr(2)).is_empty(),
        "the reused id has no inherited in-flight grant -> no respawn re-send"
    );
}

#[test]
fn stale_combat_credit_is_rejected_after_id_reuse() {
    // A departed attacker's recorded shot does not carry to a reused id: a DamageReport naming the OLD generation
    // token of a now-reused id fails correlation (token mismatch), so it credits nothing.
    let mut s = session();
    let tok_a = join(&mut s, addr(1)).token; // id 0, the attacker
    join(&mut s, addr(2)); // id 1, the victim

    // Sync the attacker to the origin first (as a real client does before firing); its last-known position is
    // seeded to the spawn at join, so without this sync the shot origin would fail the origin-distance gate.
    sync_pos(&mut s, 1, addr(1), [0.0, 0.0, 0.0]);
    // The victim stands where the shot goes.
    sync_pos(&mut s, 1, addr(2), [10.0, 0.0, 0.0]);
    // A shot must be backed by the server-owned inventory — arm the attacker.
    s.api().give_weapon(PlayerId(0), 24, 100, true).expect("arm attacker");
    // The attacker fires an accepted hitscan shot (origin near its last-known [0,0,0], in range).
    s.handle(
        Inbound::WeaponShot {
            order: 1,
            weapon: 24, // hitscan (deagle)
            start: [0.0, 0.0, 0.0],
            end: [10.0, 0.0, 0.0],
            props_rev: 0,
            hit: ShotHit::None,
        },
        addr(1),
    );
    // A correlated DamageReport from the victim is accepted -> its last_damage_seq advances (baseline).
    let report = |s: &mut Session, seq: u32, atk_tok: u32| {
        s.handle(
            Inbound::DamageReport(DamageReportBody {
                damage_seq: seq,
                attacker_id: 0,
                attacker_token: atk_tok,
                shot_order: 1,
                weapon: 24,
                body_part: 0,
                requested_damage: 10.0,
                applied_hp_delta: -10.0,
                applied_armor_delta: 0.0,
                hp_after: 90.0,
                armor_after: 0.0,
                vital_rev: 0,
                attacker_kind: 0,
            }),
            addr(2),
        );
    };
    report(&mut s, 10, gen_of(tok_a));
    assert_eq!(s.last_damage_seq(&addr(2)), 10, "the correlated report is credited");

    // The attacker leaves; a new player reuses id 0 with a fresh generation token.
    s.closed(addr(1));
    let tok_w = join(&mut s, addr(3)).token; // id 0 reused
    assert_ne!(tok_w, tok_a, "the reused id has a new generation token");

    // A late DamageReport still naming id 0 with the OLD token must NOT credit: the reused player neither matches
    // the stale token nor has any recorded shot. The victim's last_damage_seq stays put.
    report(&mut s, 11, gen_of(tok_a));
    assert_eq!(
        s.last_damage_seq(&addr(2)),
        10,
        "a stale-generation credit is rejected; no new seq committed"
    );
}

#[test]
fn reliable_stream_resets_on_id_reuse() {
    // The per-connection ReliableEndpoint is owned by the Client and replaced on a fresh register, so a reused id
    // starts a brand-new rx stream at event_id 1 — it does not inherit the previous owner's rx watermark.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    // Advance A's C->S reliable rx stream to event 2 (drained, so nothing lingers into the reuse).
    send_chat(&mut s, 1, addr(1), chat_text("a1"));
    send_chat(&mut s, 2, addr(1), chat_text("a2"));
    // A leaves; id 0 frees with its endpoint.
    s.closed(addr(1));

    // B reuses id 0. Its first reliable event is event_id 1 again: on a fresh stream it is the next in order
    // (delivered, ack=1); had the stale stream carried over it would be a duplicate (ack=2, not delivered).
    join(&mut s, addr(2)); // id 0 reused
    let sends = send_chat(&mut s, 1, addr(2), chat_text("b1"));
    assert_eq!(
        server_ack_to(&sends, addr(2)),
        Some(1),
        "fresh stream acks event 1, not an inherited watermark"
    );
    assert!(
        chat_to(&sends, addr(2)).is_some(),
        "the reused id's first reliable event is delivered (in order on a fresh stream)"
    );
}

#[test]
fn server_owns_life_state_no_self_respawn() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, alive
    join(&mut s, addr(2)); // a recipient so the relay is non-empty
    // The relay carries the server's life state, not the frame's.
    let sends = s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(1),
    );
    match sends.as_slice() {
        [
            Send {
                packet: Outbound::RemotePlayerSync { frame, .. },
                ..
            },
        ] => {
            assert!(frame.alive);
        }
        _ => panic!("expected one RemotePlayerSync"),
    }
    // Death commits via the reliable DeathReport (ADR 0017), not the frame alive bit; a later self-revive
    // (alive=true) WITHOUT a grant stays DEAD on relay.
    s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    let sends = s.handle(
        Inbound::PlayerSync {
            seq: 3,
            frame: test_frame(),
        },
        addr(1),
    );
    match sends.as_slice() {
        [
            Send {
                packet: Outbound::RemotePlayerSync { frame, .. },
                ..
            },
        ] => {
            assert!(!frame.alive); // ungated revival rejected -> still dead
        }
        _ => panic!("expected one RemotePlayerSync"),
    }
}

#[test]
fn a_teleport_waits_out_the_death_until_the_respawn_is_confirmed() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let to = [1960.0, -2470.0, 13.6];
    assert!(s.api().teleport(PlayerId(0), to, 0.0, 0).is_ok());
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));

    // Its client would end the death to move the corpse: neither form reaches a dead player.
    kill(&mut s, addr(1));
    let dead = Err(ApiError::PlayerNotAlive(PlayerId(0)));
    assert_eq!(s.api().teleport(PlayerId(0), to, 0.0, 0), dead);
    assert_eq!(s.api().teleport_to_ground(PlayerId(0), to, 0.0, 0), dead);

    // Granted but unconfirmed, the client may not have the grant yet.
    s.advance(MIN_RESPAWN_TIME);
    assert!(
        s.handle(Inbound::RespawnRequest, addr(1))
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RespawnPlayer { .. }))
    );
    assert_eq!(s.api().teleport(PlayerId(0), to, 0.0, 0), dead);

    s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: test_frame(),
        },
        addr(1),
    );
    assert!(s.api().teleport(PlayerId(0), to, 0.0, 0).is_ok());
}

#[test]
fn a_respawn_waits_for_the_ack_of_a_teleport_that_left_before_the_death() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    s.api()
        .teleport(PlayerId(0), [1960.0, -2470.0, 13.6], 0.0, 0)
        .expect("alive");
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let granted = |sends: &[Send]| {
        sends
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::RespawnPlayer { .. }))
    };
    // The dead client drops the teleport once it has it; on its way at the grant, it would move the respawned player.
    assert!(!granted(&s.handle(Inbound::RespawnRequest, addr(1))));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    assert!(granted(&s.handle(Inbound::RespawnRequest, addr(1))));
}

#[test]
fn respawning_window_holds_dead_generation_until_confirmed() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // a recipient so the relay is non-empty
    // Die (victim-authoritative DeathReport), then wait out the respawn time.
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    // Grant: server moves to a new generation (epoch 1) but marks `respawning` until the client confirms.
    // The requester gets RespawnPlayer; the OTHER client gets the symmetric PlayerSpawned lifecycle edge
    // (ADR 0017) at the same spawn point — its puppet recreates off that.
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    let respawn_to = grant
        .iter()
        .find(|s| matches!(s.packet, Outbound::RespawnPlayer { .. }))
        .expect("requester gets RespawnPlayer");
    assert_eq!(respawn_to.to, vec![addr(1)]);
    let spawned_to = grant
        .iter()
        .find(|s| matches!(s.packet, Outbound::PlayerSpawned { .. }))
        .expect("other client gets PlayerSpawned");
    assert_eq!(spawned_to.to, vec![addr(2)]);
    // A still-in-flight corpse frame (alive=false) must relay the dead life, NOT the granted new one — otherwise the
    // remote recreates the puppet early on the corpse's pos/hp.
    let mut corpse = test_frame();
    corpse.alive = false;
    let sends = s.handle(Inbound::PlayerSync { seq: 2, frame: corpse }, addr(1));
    match sends.as_slice() {
        [
            Send {
                packet: Outbound::RemotePlayerSync { frame, .. },
                ..
            },
        ] => {
            assert!(!frame.alive); // still dead until confirmed
        }
        _ => panic!("expected one RemotePlayerSync"),
    }
    // The first confirming alive=true commits the new generation (epoch 1) and ends the respawning window.
    let sends = s.handle(
        Inbound::PlayerSync {
            seq: 3,
            frame: test_frame(),
        },
        addr(1),
    );
    match sends.as_slice() {
        [
            Send {
                packet: Outbound::RemotePlayerSync { frame, .. },
                ..
            },
        ] => {
            assert!(frame.alive); // the new life committed on confirmation
        }
        _ => panic!("expected one RemotePlayerSync"),
    }
}

#[test]
fn a_death_reported_before_the_first_frame_of_the_respawn_ends_that_life() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // sees the deaths
    let wasted = |sends: &[Send]| {
        sends
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::PlayerWasted { .. }) && sd.to == vec![addr(2)])
    };
    let life_of = |sends: &[Send]| {
        sends.iter().find_map(|sd| match sd.packet {
            Outbound::RespawnPlayer { life, .. } => Some(life),
            _ => None,
        })
    };
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let first = life_of(&s.handle(Inbound::RespawnRequest, addr(1))).expect("granted");
    // A repeated grant names the same life: a client that already started it drops the repeat.
    assert_eq!(life_of(&s.handle(Inbound::RespawnRequest, addr(1))), Some(first));

    // Killed on the spawn point before any frame of the new life arrived: its client applied the grant.
    let report = Inbound::DeathReport {
        event_id: 2,
        weapon: 51,
        anim_group: 0,
        anim: 24,
    };
    assert!(wasted(&s.handle(report, addr(1))));
    // A request now asks for the respawn from this death, not for the grant again.
    assert_eq!(life_of(&s.handle(Inbound::RespawnRequest, addr(1))), None);
    s.advance(MIN_RESPAWN_TIME);
    let grant = s.handle(Inbound::RespawnRequest, addr(1));
    assert_eq!(life_of(&grant), Some(first.wrapping_add(1)));
    assert!(
        grant
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::PlayerSpawned { .. }) && sd.to == vec![addr(2)])
    );
}

// The weapon-skill array sent to `a` for subject `subject_id` (None if none), from a batch of Sends.
fn skills_to(sends: &[Send], a: SocketAddr, subject_id: u32) -> Option<[u16; crate::protocol::WEAPON_SKILL_COUNT]> {
    sends.iter().find_map(|s| match s.packet {
        Outbound::PlayerSkills { id, skills, .. } if id == subject_id && s.to == vec![a] => Some(skills),
        _ => None,
    })
}

#[test]
fn join_publishes_server_skills_to_everyone() {
    // Every player's skill snapshot reaches all peers and the newcomer learns the existing players (values are the neutral
    // floor).
    let mut s = session();
    let h0 = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1), // id 0,
    );
    assert!(
        skills_to(&h0, addr(1), 0)
            .expect("newcomer gets own skills")
            .iter()
            .all(|&v| v == 0)
    );

    let h1 = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2), // id 1,
    );
    // id 1's join: id 1's skills go to BOTH; id 0's also go to the newcomer.
    assert!(
        skills_to(&h1, addr(1), 1)
            .expect("existing player learns newcomer skills")
            .iter()
            .all(|&v| v == 0)
    );
    assert!(
        skills_to(&h1, addr(2), 1)
            .expect("newcomer gets own skills")
            .iter()
            .all(|&v| v == 0)
    );
    assert!(
        skills_to(&h1, addr(2), 0)
            .expect("newcomer learns existing player skills")
            .iter()
            .all(|&v| v == 0)
    );
}

#[test]
fn chat_acks_sender_and_broadcasts_reliably_to_all() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let text = chat_text("hi");
    let sends = send_chat(&mut s, 1, addr(1), text);
    // Sender is acked (cumulative ack now 1).
    assert_eq!(server_ack_to(&sends, addr(1)), Some(1));
    // Reliably delivered to both (sender included), each in the next bundle of its own stream: the first's carries its
    // join push (bundle 1) and the second player's show and list row (bundle 2); the second's carries its join push
    // with the first player's show and row (bundle 1).
    let expect = |id, event_id| {
        Some(Outbound::ChatMessage {
            id,
            event_id,
            name: nm_at(addr(1)),
            color: PLAYER_COLOR_DEFAULT,
            text: Box::new(text),
        })
    };
    assert_eq!(chat_to(&sends, addr(1)), expect(0, 3));
    assert_eq!(chat_to(&sends, addr(2)), expect(0, 2));
}

#[test]
fn chat_sanitizes_control_codes_lossy_utf8_and_drops_empty() {
    // The single accept-time chat policy. Control codes (BEL/LF/DEL) are stripped so a line can't
    // spoof extra chat rows; surrounding whitespace is trimmed; invalid UTF-8 decodes lossily (replacement
    // char, not a drop); a line that sanitizes to empty produces no event but is still acked (lane intact).
    let mut s = session();
    join(&mut s, addr(1)); // id 0

    let mut raw = [0u8; CHAT_LEN];
    let dirty = b"  he\x07llo\n \x7f "; // leading/trailing ws + BEL + LF + DEL
    raw[..dirty.len()].copy_from_slice(dirty);
    let acked = s.handle(Inbound::ClientChat { event_id: 1, text: raw }, addr(1));
    assert_eq!(server_ack_to(&acked, addr(1)), Some(1), "the sender is still acked");
    assert_eq!(
        drain!(s, Chat),
        vec![PlayerChat {
            id: PlayerId(0),
            text: "hello".to_string(),
        }],
        "control codes stripped, ends trimmed"
    );

    // Invalid UTF-8 byte becomes U+FFFD (kept — not control), not a dropped message.
    let mut bad = [0u8; CHAT_LEN];
    bad[..3].copy_from_slice(&[b'a', 0xFF, b'b']);
    s.handle(Inbound::ClientChat { event_id: 2, text: bad }, addr(1));
    assert_eq!(
        drain!(s, Chat),
        vec![PlayerChat {
            id: PlayerId(0),
            text: "a\u{fffd}b".to_string(),
        }],
        "invalid UTF-8 decodes lossily"
    );

    // A control/whitespace-only line sanitizes to empty: dropped (no event), but still acked.
    let mut blank = [0u8; CHAT_LEN];
    blank[..4].copy_from_slice(b" \t\n ");
    let acked_blank = s.handle(
        Inbound::ClientChat {
            event_id: 3,
            text: blank,
        },
        addr(1),
    );
    assert_eq!(
        server_ack_to(&acked_blank, addr(1)),
        Some(3),
        "an empty-after-sanitize line is still acked"
    );
    assert!(drain!(s, Chat).is_empty(), "empty-after-sanitize produces no event");
}

#[test]
fn client_command_is_acked_queued_and_not_broadcast() {
    // A ClientCommand acks the sender's reliable stream like chat, but is NEVER broadcast — it is
    // queued for the gamemode with the text verbatim (the leading `/` was stripped client-side).
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, a would-be chat recipient
    let sends = s.handle(
        Inbound::ClientCommand {
            event_id: 1,
            text: chat_text("where"),
        },
        addr(1),
    );
    // Sender is acked (cumulative ack now 1) ...
    assert_eq!(server_ack_to(&sends, addr(1)), Some(1));
    // ... but NOTHING is broadcast as chat (not to the sender, not to anyone else).
    assert!(chat_to(&sends, addr(1)).is_none());
    assert!(chat_to(&sends, addr(2)).is_none());
    // The command is queued for the gamemode.
    assert_eq!(
        drain!(s, Command),
        vec![PlayerCommand {
            id: PlayerId(0),
            text: "where".to_string(),
        }]
    );
    // Drained: a second drain is empty.
    assert!(drain!(s, Command).is_empty());
}

#[test]
fn client_command_from_an_address_without_a_session_is_dropped() {
    // No ack, no broadcast, and no queued command.
    let mut s = session();
    join(&mut s, addr(1));
    let sends = s.handle(
        Inbound::ClientCommand {
            event_id: 1,
            text: chat_text("where"),
        },
        addr(9),
    );
    assert!(sends.is_empty());
    assert!(drain!(s, Command).is_empty());
}

#[test]
fn chat_reliable_orders_dedupes_and_holds_ack_on_gap() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // recipient
    let text = chat_text("x");
    // In-order event 1 -> ack 1, broadcast happens.
    let s1 = send_chat(&mut s, 1, addr(1), text);
    assert_eq!(server_ack_to(&s1, addr(1)), Some(1));
    assert!(chat_to(&s1, addr(2)).is_some());
    // A duplicate of event 1 -> re-acked (1), NOT re-broadcast.
    let dup = send_chat(&mut s, 1, addr(1), text);
    assert_eq!(server_ack_to(&dup, addr(1)), Some(1));
    assert!(chat_to(&dup, addr(2)).is_none());
    // A future gap (event 3, with 2 lost) -> ack stays 1, no broadcast.
    let gap = send_chat(&mut s, 3, addr(1), text);
    assert_eq!(server_ack_to(&gap, addr(1)), Some(1));
    assert!(chat_to(&gap, addr(2)).is_none());
    // The resent event 2 fills the gap -> ack 2, broadcast resumes.
    let fill = send_chat(&mut s, 2, addr(1), text);
    assert_eq!(server_ack_to(&fill, addr(1)), Some(2));
    assert!(chat_to(&fill, addr(2)).is_some());
}

#[test]
fn client_ack_drains_server_resends() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, recipient
    // id 0 sends a chat: it is enqueued on every recipient's reliable tx stream.
    send_chat(&mut s, 1, addr(1), chat_text("y"));
    // addr(2)'s S->C stream now holds its join PlayerSkills, id 0's show and list row (ev1..ev4) AND the ChatMessage
    // (ev5); acking the full stream (cumulative ack covers everything <= ack) drains the tx queue. (Timing is covered
    // at the endpoint level; here we drive the ack path.)
    s.handle(Inbound::ClientAck { ack: 5 }, addr(2));
    // Its tx stream is now empty: even far past the RTO, nothing is resent to addr(2).
    s.advance(RELIABLE_RTO_MIN + Duration::from_millis(10));
    let resends = s.reliable_tick();
    assert!(
        !resends.iter().any(|s| s.to == vec![addr(2)]),
        "acked recipient must have no resends"
    );
}

#[test]
fn reliable_resends_unacked_after_rto() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2)); // recipient that never acks
    send_chat(&mut s, 1, addr(1), chat_text("z"));
    s.advance(RELIABLE_RTO_MIN + Duration::from_millis(10));
    let resends = s.reliable_tick();
    // The never-acked recipient addr(2) gets the ChatMessage resent (its event_id trails the join
    // PlayerSkills on the same multiplexed stream; presence is what matters here).
    assert!(
        resends
            .iter()
            .any(|s| s.to == vec![addr(2)] && matches!(s.packet, Outbound::ChatMessage { .. }))
    );
}

#[test]
fn state_lane_not_blocked_by_pending_reliable() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    // Leave a chat unacked on the reliable lane (pending resends outstanding).
    send_chat(&mut s, 1, addr(1), chat_text("pending"));
    // A PlayerSync from id 1 still relays IMMEDIATELY (unreliable state lane is independent).
    let sends = s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(2),
    );
    assert!(
        sends
            .iter()
            .any(|s| s.to == vec![addr(1)] && matches!(s.packet, Outbound::RemotePlayerSync { id: 1, .. }))
    );
}

#[test]
fn reconnect_resets_reliable_stream() {
    // A reconnecting client (fresh connection, reused id) starts a clean reliable stream at
    // event_id 1 — no per-event generation tag needed (ADR 0007).
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    // Advance its incoming stream to event 2 (drained each time, so nothing lingers into the reconnect).
    send_chat(&mut s, 1, addr(1), chat_text("a"));
    send_chat(&mut s, 2, addr(1), chat_text("b"));
    s.closed(addr(1)); // leaves, frees id 0
    join(&mut s, addr(7)); // reconnect from a new address, reuses id 0
    // The new connection's rx stream is fresh: event_id 1 delivers + acks 1 (not treated as a stale dup).
    let sends = send_chat(&mut s, 1, addr(7), chat_text("fresh"));
    assert_eq!(server_ack_to(&sends, addr(7)), Some(1));
    // The fresh S->C stream started clean: event_id 1 is the reconnector's join PlayerSkills, so the chat
    // lands at event_id 2 — NOT continuing the old connection's stream (which had reached ev3).
    assert_eq!(
        chat_to(&sends, addr(7)),
        Some(Outbound::ChatMessage {
            id: 0,
            event_id: 2,
            name: nm_at(addr(7)),
            color: PLAYER_COLOR_DEFAULT,
            text: Box::new(chat_text("fresh")),
        })
    );
}

// --- observe-only lifecycle events (ADR 0048) ---------------------------------------

#[test]
fn connect_emits_player_connected_once() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, new registration
    assert_eq!(
        drain!(s, Lifecycle),
        vec![ServerEvent::PlayerConnected {
            id: PlayerId(0),
            name: nm_at(addr(1)),
            skin: skin_for(0),
        }]
    );
    // drain emptied the buffer.
    assert!(drain!(s, Lifecycle).is_empty());
    // The act-on-it connect (on_player_connect) surfaces once for the same new registration, then drains.
    assert_eq!(
        drain!(s, Connect),
        vec![PlayerId(0)],
        "one connect surfaced for the gamemode"
    );
    assert!(drain!(s, Connect).is_empty());
    // A re-Hello (connect retry / lost ServerHello) must NOT re-emit a connect event. A raw ClientHello here (not
    // the full join().token helper, which would re-arm the spawn on an already-spawned player).
    s.client_hello(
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
        drain!(s, Lifecycle).is_empty(),
        "re-Hello must not re-emit PlayerConnected"
    );
    assert!(drain!(s, Connect).is_empty(), "re-Hello must not re-surface a connect");
}

#[test]
fn rejected_connect_emits_no_event() {
    let mut s = session();
    // Wrong version -> no registration -> no lifecycle event.
    s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION.wrapping_add(1),
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert!(drain!(s, Lifecycle).is_empty());
}

#[test]
fn bye_emits_player_disconnected_quit() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let _ = drain!(s, Lifecycle); // clear the connect event
    s.closed(addr(1));
    assert_eq!(
        drain!(s, Lifecycle),
        vec![ServerEvent::PlayerDisconnected {
            id: PlayerId(0),
            reason: DisconnectReason::Quit,
        }]
    );
}

#[test]
fn a_close_of_another_address_emits_no_event() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let _ = drain!(s, Lifecycle); // clear the connect event
    // It removes nothing, so it emits nothing.
    s.closed(addr(9));
    assert!(drain!(s, Lifecycle).is_empty());
}

#[test]
fn timeout_emits_player_disconnected() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let _ = drain!(s, Lifecycle); // clear the connect event
    // Past the liveness timeout, the next tick prunes it.
    s.advance(Duration::from_secs(30));
    let _ = s.tick();
    assert_eq!(
        drain!(s, Lifecycle),
        vec![ServerEvent::PlayerDisconnected {
            id: PlayerId(0),
            reason: DisconnectReason::Timeout,
        }]
    );
}

#[test]
fn reliable_critical_overflow_disconnects_the_peer() {
    // A peer that stops acking a NEVER-DROPPED (critical) lane overflows the endpoint's
    // hard cap; the tick tears it down. CLIENT_TIMEOUT alone would miss this — the peer stays "live" as long as
    // other inbound packets refresh liveness, so only the queue bound catches it.
    use crate::reliable::RELIABLE_HARD_CAP;
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let _ = drain!(s, Lifecycle); // clear the connect event
    // Flood the client's own reliable tx stream with never-acked criticals — a global clock freeze is critical
    // and ungated, so repeated calls pile up SetTime edges. The client never ClientAcks, so nothing drains and
    // the endpoint passes RELIABLE_HARD_CAP. Each freeze is a step of its own, so each takes a bundle.
    for _ in 0..RELIABLE_HARD_CAP + 2 {
        let _ = s.api().freeze_clock(9, 15);
        s.seal_reliable();
    }
    let _ = s.tick();
    assert_eq!(
        drain!(s, Lifecycle),
        vec![ServerEvent::PlayerDisconnected {
            id: PlayerId(0),
            reason: DisconnectReason::Overflow,
        }]
    );
}

#[test]
fn bye_removes_and_announces_leave_with_generation() {
    let mut s = session();
    let tok = join(&mut s, addr(1)).token; // id 0
    join(&mut s, addr(2)); // id 1
    let sends = s.closed(addr(1));
    assert_eq!(
        sends,
        vec![Send {
            to: vec![addr(2)],
            packet: Outbound::PlayerLeave {
                id: 0,
                player_token: gen_of(tok)
            },
        }]
    );
}

#[test]
fn a_close_of_another_address_ends_nothing() {
    let mut s = session();
    let tok = join(&mut s, addr(1)).token; // id 0
    join(&mut s, addr(2)); // id 1
    // The close of a connection without a session removes nobody.
    assert!(s.closed(addr(9)).is_empty());
    assert_eq!(s.api().players().len(), 2);
    // The player's own close still works afterwards.
    let sends = s.closed(addr(1));
    assert_eq!(
        sends[0].packet,
        Outbound::PlayerLeave {
            id: 0,
            player_token: gen_of(tok)
        }
    );
}

#[test]
fn a_departed_id_stays_taken_until_its_disconnect_was_taken() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    s.api().kick(PlayerId(0), "bye").expect("there");
    let hello = |s: &mut Session, a: SocketAddr| match s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(a),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        a,
    )[0]
    .packet
    {
        Outbound::ServerHello { id, .. } => id,
        ref p => panic!("expected ServerHello, got {p:?}"),
    };
    assert_eq!(
        hello(&mut s, addr(2)),
        1,
        "the resources have not heard of the departure yet"
    );
    assert_eq!(
        drain!(s, Lifecycle),
        vec![
            ServerEvent::PlayerConnected {
                id: PlayerId(0),
                name: nm_at(addr(1)),
                skin: skin_for(0),
            },
            ServerEvent::PlayerDisconnected {
                id: PlayerId(0),
                reason: DisconnectReason::Kicked,
            },
            ServerEvent::PlayerConnected {
                id: PlayerId(1),
                name: nm_at(addr(2)),
                skin: skin_for(1),
            },
        ]
    );
    assert_eq!(hello(&mut s, addr(3)), 0, "taken, the departure frees the id");
}

#[test]
fn freed_id_is_reused_with_fresh_token() {
    let mut s = session();
    let tok0 = join(&mut s, addr(1)).token; // id 0
    s.closed(addr(1)); // frees 0
    let new = join(&mut s, addr(3));
    assert_eq!(new.id, PlayerId(0));
    let tok1 = new.token;
    // The reused id got a different generation than the original owner.
    assert_ne!(tok1, tok0);
}

#[test]
fn reconnect_after_leave_gets_new_generation() {
    // regression: a client that leaves and reconnects from a fresh address reusing the same id must
    // get a NEW generation token, and its old generation's stale packet must be dropped.
    let mut s = session();
    let tok0 = join(&mut s, addr(1)).token; // id 0, generation tok0
    join(&mut s, addr(2)); // a recipient so an accepted relay is non-empty
    s.closed(addr(1)); // leaves, frees id 0
    let tok1 = join(&mut s, addr(7)).token; // reconnect from a new address, reuses id 0
    assert_ne!(tok1, tok0); // fresh generation
    // The new connection is authoritative; a sync on the new token relays under id 0 with the new gen.
    match s
        .handle(
            Inbound::PlayerSync {
                seq: 1,
                frame: test_frame(),
            },
            addr(7),
        )
        .as_slice()
    {
        [
            Send {
                packet: Outbound::RemotePlayerSync { id, player_token, .. },
                ..
            },
        ] => {
            assert_eq!(*id, 0);
            assert_eq!(*player_token, gen_of(tok1));
        }
        _ => panic!("expected one RemotePlayerSync"),
    }
    // The departed address with the old token is gone: its stale packet is dropped (connection unknown).
    assert!(
        s.handle(
            Inbound::PlayerSync {
                seq: 9,
                frame: test_frame()
            },
            addr(1)
        )
        .is_empty()
    );
}

// Run: cargo test --release --lib streaming_cost_at_full_server -- --ignored --nocapture
#[test]
#[ignore = "a measurement, prints timings"]
fn streaming_cost_at_full_server() {
    fn ms(since: Instant) -> f64 {
        since.elapsed().as_secs_f64() * 1000.0
    }
    // Acks everything until no show is left waiting for queue room, as connected clients would.
    fn settle(s: &mut Session, players: &[(SocketAddr, u64)]) {
        loop {
            for &(a, _) in players {
                s.handle(Inbound::ClientAck { ack: u32::MAX }, a);
            }
            if s.reconcile_streaming().is_empty() {
                return;
            }
        }
    }
    fn idle_ms(s: &mut Session) -> f64 {
        let t = Instant::now();
        let sends = s.reconcile_streaming();
        assert!(sends.is_empty(), "the world is settled");
        ms(t)
    }
    // A 3.2 km square, 100 m between neighbours: everyone has someone and something within stream distance.
    fn scattered(i: u32) -> [f32; 3] {
        [(i % 32) as f32 * 100.0 - 1600.0, (i / 32) as f32 * 100.0 - 1600.0, 10.0]
    }

    fn sync_at(s: &mut Session, player: (SocketAddr, u64), index: usize, seq: u32) {
        let frame = Frame {
            pos: scattered(index as u32),
            ..test_frame()
        };
        let (a, _) = player;
        s.handle(Inbound::PlayerSync { seq, frame }, a);
    }

    for entities in [0, 200] {
        println!("--- {entities} vehicles and {entities} pickups");
        let mut s = session();
        for i in 0..entities {
            let mut api = s.api();
            api.add_vehicle(crate::sdk::VehicleSpec {
                model: 411,
                pos: scattered(i * 5),
                heading: 0.0,
                colors: [0, 0],
                clockwise: true,
                variant: None,
                dirt: None,
                damage_proof: false,
            })
            .expect("vehicle");
            api.add_pickup(PickupSpec {
                model: 1212,
                pos: scattered(i * 5 + 2),
                ..Default::default()
            })
            .expect("pickup");
        }

        let mut players = Vec::new();
        for i in 0..MAX_PLAYERS {
            if (i + 1) % 50 == 0 {
                settle(&mut s, &players);
            }
            let t = Instant::now();
            let a = addr(1000 + i as u16);
            let token = join(&mut s, a).token;
            if (i + 1) % 250 == 0 {
                println!("join #{}: {:.2} ms", i + 1, ms(t));
            }
            players.push((a, token));
            sync_at(&mut s, (a, token), i, 1); // leaves the spawn point, fires the spawn edge
        }
        settle(&mut s, &players);
        for id in 0..MAX_PLAYERS as u32 {
            assert!(!s.streamed_to(id).is_empty(), "shown to its neighbours");
        }
        println!("idle reconcile: {:.2} ms", idle_ms(&mut s));

        let t = Instant::now();
        for (i, &player) in players.iter().enumerate() {
            sync_at(&mut s, player, i, 2);
        }
        println!("PlayerSync round: {:.2} ms", ms(t));
    }
}

#[test]
fn server_full_rejects() {
    let mut s = session();
    // Slots only: a full join per slot takes over a minute in debug, and the reject needs just the cap.
    for n in 0..MAX_PLAYERS as u16 {
        s.register(addr(1000 + n), nm_at(addr(1000 + n))).expect("a free slot");
    }
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(9999)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(9999),
    );
    assert_eq!(sends, vec![connect_reject(addr(9999), ConnectRefusal::ServerFull)]);
    // A full-server reject registers no player, so it emits no lifecycle event.
    assert!(drain!(s, Lifecycle).is_empty());
}

#[test]
fn max_players_caps_new_connections_and_keeps_ids_below_it() {
    let mut s = session();
    s.set_max_players(2);
    let first = crate::test_support::connect(&mut s, addr(1000));
    let second = crate::test_support::connect(&mut s, addr(1001));
    assert_eq!((first.id.0, second.id.0), (0, 1));
    let hello = crate::session::Hello {
        version: PROTOCOL_VERSION,
        name: nm_at(addr(1002)),
        binding: crate::test_support::TEST_BINDING,
        password_proof: [0; 32],
        credential: crate::protocol::HelloCredential::NONE,
    };
    let sends = s.client_hello(&hello, addr(1002));
    assert_eq!(sends, vec![connect_reject(addr(1002), ConnectRefusal::ServerFull)]);
    // A lower cap keeps the connections that hold slots above it, and a freed slot below it is reused.
    s.set_max_players(1);
    s.closed(addr(1000));
    assert_eq!(crate::test_support::connect(&mut s, addr(1002)).id.0, 0);
    assert!(s.is_registered(addr(1001)));
}

#[test]
fn a_refused_name_gets_its_reason_no_slot_and_can_try_again() {
    let mut s = session();
    let hello_named = |name: &[u8]| {
        let mut field = [0; NAME_LEN];
        field[..name.len()].copy_from_slice(name);
        crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: field,
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        }
    };
    assert!(matches!(
        s.client_hello(&hello_named(b"neo"), addr(1))[0].packet,
        Outbound::ServerHello { id: 0, .. }
    ));
    let _ = drain!(s, Lifecycle);
    let _ = drain!(s, Connect);

    let chars_33 = format!("{}ab", "Я".repeat(31)); // 33 characters in the 64 bytes
    // A name cut inside a character: a lead byte with no continuation before the NUL.
    let cut = "Иван".as_bytes()[..7].to_vec();
    for name in [
        &b"ab"[..],
        b" neo2",
        b"neo\x07two",
        b"\xFF\xFE\xFD",
        "neo\u{200B}two".as_bytes(),
        "Иван  Иванов".as_bytes(),
        "Иван\u{A0}Иванов".as_bytes(),
        "Иван\u{3000}Иванов".as_bytes(),
        chars_33.as_bytes(),
        &cut,
    ] {
        assert_eq!(
            s.client_hello(&hello_named(name), addr(2)),
            vec![connect_reject(addr(2), ConnectRefusal::InvalidName)],
            "{name:?}"
        );
    }
    assert_eq!(
        s.client_hello(&hello_named(b"NEO"), addr(2)),
        vec![connect_reject(addr(2), ConnectRefusal::NameTaken)]
    );
    assert!(matches!(
        s.client_hello(&hello_named("Иван_Иванов".as_bytes()), addr(3))[0].packet,
        Outbound::ServerHello { .. }
    ));
    assert_eq!(
        s.client_hello(&hello_named("иван_иванов".as_bytes()), addr(4)),
        vec![connect_reject(addr(4), ConnectRefusal::NameTaken)],
        "the case of Cyrillic letters too"
    );
    assert_eq!(
        s.client_hello(&hello_named("Иван Иванов".as_bytes()), addr(4)),
        vec![connect_reject(addr(4), ConnectRefusal::NameTaken)],
        "a space and `_` are one name"
    );
    assert!(matches!(
        s.client_hello(&hello_named("Я".repeat(32).as_bytes()), addr(5))[0].packet,
        Outbound::ServerHello { .. }
    ));
    assert!(matches!(
        s.client_hello(&hello_named("Александр Смирнов".as_bytes()), addr(6))[0].packet,
        Outbound::ServerHello { .. }
    ));
    let _ = drain!(s, Lifecycle);
    let _ = drain!(s, Connect);
    assert!(!s.is_registered(addr(2)), "no slot");
    assert!(drain!(s, Lifecycle).is_empty() && drain!(s, Connect).is_empty());

    // Nothing stays of the refusals: the same address joins like a new one, on the next free id.
    assert!(matches!(
        s.client_hello(&hello_named(b"trinity"), addr(2))[0].packet,
        Outbound::ServerHello { id: 4, .. }
    ));
    assert_eq!(drain!(s, Connect), vec![PlayerId(4)]);
}

#[test]
fn a_foreign_version_stays_unanswered() {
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
    assert!(sends.is_empty());
    assert!(!s.is_registered(addr(1)));
}

#[test]
fn a_respawn_request_flood_resends_the_grant_at_the_client_retry_rate() {
    let mut s = session();
    join(&mut s, addr(1));
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let grants = |sends: Vec<Send>| recipients(&sends, |p| matches!(p, Outbound::RespawnPlayer { .. })).len();
    assert_eq!(grants(s.handle(Inbound::RespawnRequest, addr(1))), 1, "the grant");
    let resent: usize = (0..50)
        .map(|_| grants(s.handle(Inbound::RespawnRequest, addr(1))))
        .sum();
    assert_eq!(resent, 2, "the burst, not a send per request");
    s.advance(Duration::from_millis(500));
    assert_eq!(
        grants(s.handle(Inbound::RespawnRequest, addr(1))),
        0,
        "not before the retry interval"
    );
    s.advance(Duration::from_millis(500));
    assert_eq!(grants(s.handle(Inbound::RespawnRequest, addr(1))), 1, "a second later");
}
