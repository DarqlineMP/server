use super::*;

// --- server-authoritative pickup touch (collection) -------------------------------

#[test]
fn collectible_touch_surfaces_interaction_without_core_despawn() {
    // An accepted collectible touch does NOT despawn in the core — it surfaces a PickupInteracted for
    // the gamemode (which owns the consume decision). The handle reply is just the ack; the pickup stays active.
    let mut s = session();
    touch_player(&mut s);
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos: [1.0, 2.0, 3.0],
            ..Default::default()
        })
        .expect("valid pickup");
    let sends = touch(&mut s, 1, pid);
    assert_eq!(server_ack_to(&sends, addr(1)), Some(1));
    assert!(
        pickup_sync_to(&sends, addr(1), pid).is_none(),
        "the core does not despawn the collectible on touch"
    );
    assert_eq!(
        drain!(s, PickupTouch),
        vec![PickupInteracted {
            player: PlayerId(0),
            pickup: PickupId(pid),
            behavior: PickupBehavior::Collectible,
            model: 1240,
        }]
    );
}

#[test]
fn collectible_keeps_surfacing_until_consumed() {
    // Since the core does not consume on touch, a collectible keeps surfacing an interaction on every
    // accepted touch (the client retries while in range) until the gamemode consumes it via collect_pickup.
    let mut s = session();
    touch_player(&mut s);
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos: [1.0, 2.0, 3.0],
            ..Default::default()
        })
        .expect("valid pickup");
    touch(&mut s, 1, pid);
    assert_eq!(drain!(s, PickupTouch).len(), 1);
    // Not yet consumed -> a second touch (new event_id) surfaces again.
    touch(&mut s, 2, pid);
    assert_eq!(drain!(s, PickupTouch).len(), 1, "still active -> surfaces again");
    // The gamemode consumes it (no respawn -> gone for good); a later touch finds nothing.
    assert!(matches!(
        s.api().collect_pickup(PickupId(pid)).expect("active")[0].packet,
        Outbound::PickupSync { active: false, .. }
    ));
    let after = touch(&mut s, 3, pid);
    assert!(pickup_sync_to(&after, addr(1), pid).is_none());
    assert!(drain!(s, PickupTouch).is_empty(), "consumed -> no more interactions");
}

#[test]
fn pickup_touch_rejected_when_too_far() {
    let mut s = session();
    touch_player(&mut s);
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1212,
            pos: [100.0, 2.0, 3.0], // far from the player's synced position
            ..Default::default()
        })
        .expect("valid pickup");
    let sends = s.handle(
        Inbound::PickupTouch {
            event_id: 1,
            pickup_id: pid,
        },
        addr(1),
    );
    assert_eq!(server_ack_to(&sends, addr(1)), Some(1)); // still acked
    assert!(pickup_sync_to(&sends, addr(1), pid).is_none()); // but NOT removed (out of range)
    assert!(
        drain!(s, PickupTouch).is_empty(),
        "out-of-range touch surfaces no interaction"
    );
}

#[test]
fn pickup_touch_unknown_id_is_acked_noop() {
    let mut s = session();
    touch_player(&mut s);
    let sends = s.handle(
        Inbound::PickupTouch {
            event_id: 1,
            pickup_id: 999, // no such pickup
        },
        addr(1),
    );
    assert_eq!(server_ack_to(&sends, addr(1)), Some(1));
    assert_eq!(sends.len(), 1); // only the ack, nothing removed
}

#[test]
fn pickup_touch_from_an_address_without_a_session_dropped() {
    let mut s = session();
    touch_player(&mut s);
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1212,
            pos: [1.0, 2.0, 3.0],
            ..Default::default()
        })
        .expect("valid pickup");
    // Another address -> dropped entirely (no ack, no removal).
    assert!(
        s.handle(
            Inbound::PickupTouch {
                event_id: 1,
                pickup_id: pid,
            },
            addr(9),
        )
        .is_empty()
    );
}

// --- touch policy (collectible vs static) + respawn -------------------------------

#[test]
fn static_pickup_touch_accepted_without_despawn_surfaces_interaction() {
    // A static/permanent pickup: an in-range touch is accepted (acked) but the pickup is NOT removed — only a
    // (non-collected) PickupInteracted surfaces for the gamemode. It stays touchable.
    let mut s = session();
    touch_player(&mut s);
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1318,
            pos: [1.0, 2.0, 3.0],
            behavior: PickupBehavior::Static,
            ..Default::default()
        })
        .expect("valid pickup");
    let sends = touch(&mut s, 1, pid);
    assert_eq!(server_ack_to(&sends, addr(1)), Some(1)); // accepted/acked
    assert!(pickup_sync_to(&sends, addr(1), pid).is_none()); // but NOT despawned
    assert_eq!(sends.len(), 1); // only the ack — no removal/effect on the wire from the core
    assert_eq!(
        drain!(s, PickupTouch),
        vec![PickupInteracted {
            player: PlayerId(0),
            pickup: PickupId(pid),
            behavior: PickupBehavior::Static, // not a consumed collectible
            model: 1318,
        }]
    );
}

#[test]
fn static_pickup_interaction_is_enter_only() {
    // A static pickup emits exactly ONE interaction per entry: the player is latched inside on the first
    // in-range touch and stays latched across the client's retries; the latch clears only once the player's
    // last-known position leaves the radius (tick), so re-entering interacts again.
    let mut s = session();
    touch_player(&mut s); // id 0 at [1,2,3]
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1318,
            pos: [1.0, 2.0, 3.0],
            behavior: PickupBehavior::Static,
            ..Default::default()
        })
        .expect("valid pickup");
    // First touch latches the player inside.
    touch(&mut s, 1, pid);
    assert!(s.api().static_latched(PickupId(pid), PlayerId(0)));
    // A retry while still inside keeps the latch (no new interaction); the tick does not clear it.
    touch(&mut s, 2, pid);
    s.tick();
    assert!(
        s.api().static_latched(PickupId(pid), PlayerId(0)),
        "still inside -> stays latched"
    );
    // The player moves out of range (new PlayerSync position); the tick clears the latch.
    let mut far = test_frame();
    far.pos = [500.0, 2.0, 3.0];
    s.handle(Inbound::PlayerSync { seq: 2, frame: far }, addr(1));
    s.tick();
    assert!(
        !s.api().static_latched(PickupId(pid), PlayerId(0)),
        "left radius -> latch cleared"
    );
}

#[test]
fn static_latch_cleared_on_disconnect_so_reused_id_interacts() {
    // Player ids are reused: a departing player's static latch must clear immediately (not wait for the tick),
    // or a new owner of the same id could have its first interaction suppressed as "already inside".
    let mut s = session();
    touch_player(&mut s); // id 0 at [1,2,3]
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1318,
            pos: [1.0, 2.0, 3.0],
            behavior: PickupBehavior::Static,
            ..Default::default()
        })
        .expect("valid pickup");
    touch(&mut s, 1, pid);
    assert!(s.api().static_latched(PickupId(pid), PlayerId(0)));
    // A leaves (ClientBye frees id 0); its latch must be gone right away, before any tick.
    s.closed(addr(1));
    assert!(
        !s.api().static_latched(PickupId(pid), PlayerId(0)),
        "disconnect clears the latch immediately"
    );
    // A new client reuses id 0, syncs into range, gets the pickup streamed in (its join snapshot is at
    // the spawn, so the tick streams the pickup once its PlayerSync put it in range), and touches: its first
    // interaction is NOT suppressed.
    touch_player(&mut s); // re-registers addr(1) -> fresh id 0, new token, synced into range
    s.tick(); // stream the static pickup in to the reused id now that it is in range
    touch(&mut s, 1, pid);
    assert!(
        s.api().static_latched(PickupId(pid), PlayerId(0)),
        "reused id gets a fresh latch/interaction"
    );
}

#[test]
fn collectible_with_respawn_reappears_after_delay() {
    // A collectible with a respawn interval: consumed (via the gamemode path collect_pickup) -> despawn broadcast
    // (active=0); after the delay the periodic tick re-broadcasts a create (active=1) and it is collectible again.
    let mut s = session();
    touch_player(&mut s); // register addr(1) as a broadcast recipient
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1212,
            pos: [1.0, 2.0, 3.0],
            respawn: Some(Duration::from_secs(2)),
            ..Default::default()
        })
        .expect("valid pickup");
    // Consume: removal broadcast, and the pickup is no longer active.
    let collected = s.api().collect_pickup(PickupId(pid)).expect("active pickup");
    assert_eq!(pickup_sync_to(&collected, addr(1), pid), Some(false));
    // Not yet due -> the tick respawns nothing.
    assert!(
        s.tick()
            .iter()
            .all(|s| !matches!(s.packet, Outbound::PickupSync { .. }))
    );
    // Past the delay, the tick re-broadcasts the create (active=1).
    s.advance(Duration::from_secs(2));
    let respawn = s.tick();
    assert_eq!(pickup_sync_to(&respawn, addr(1), pid), Some(true)); // reappears for existing client
    // Collectible again: consuming it once more despawns it.
    let recollected = s.api().collect_pickup(PickupId(pid)).expect("active again");
    assert_eq!(pickup_sync_to(&recollected, addr(1), pid), Some(false));
}

#[test]
fn collected_pickup_not_replayed_to_newcomer_until_respawn() {
    // While collected/awaiting respawn the pickup does not exist on clients: a joining client must NOT receive
    // it; after it respawns, a newcomer gets it in the join replay (active=1).
    let mut s = session();
    touch_player(&mut s);
    // Place the pickup at the spawn so a newcomer (whose join snapshot is computed at its spawn) is in
    // stream range of it — the test asserts on the newcomer's join replay.
    let spawn = s.api().spawn_point().pos;
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1212,
            pos: spawn,
            respawn: Some(Duration::from_secs(2)),
            ..Default::default()
        })
        .expect("valid pickup");
    s.api().collect_pickup(PickupId(pid)).expect("active"); // consume (now inactive, awaiting respawn)
    // A newcomer's join replay must not include the collected pickup.
    let join = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert!(pickup_sync_to(&join, addr(2), pid).is_none());
    // After respawn, a fresh newcomer DOES get it (active=1 create) in its join replay.
    s.advance(Duration::from_secs(2));
    s.tick();
    let join2 = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(3)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(3),
    );
    assert_eq!(pickup_sync_to(&join2, addr(3), pid), Some(true));
}

// --- per-player pickup visibility / streaming -------------------------------------

#[test]
fn join_streams_only_in_range_pickups() {
    // A joining player receives a show only for the pickups within stream distance of where it materializes —
    // its spawn (seeded as its last-known position at join) — not the whole world's set.
    let mut s = session();
    let spawn = s.api().spawn_point().pos;
    let near_pos = [spawn[0] + 10.0, spawn[1], spawn[2]]; // within PICKUP_STREAM_DISTANCE of spawn
    let far_pos = [spawn[0] + 500.0, spawn[1], spawn[2]]; // well outside it
    let (PickupId(near), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos: near_pos,
            ..Default::default()
        })
        .expect("valid pickup");
    let (PickupId(far), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1242,
            pos: far_pos,
            ..Default::default()
        })
        .expect("valid pickup");

    let join = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert_eq!(
        pickup_sync_to(&join, addr(1), near),
        Some(true),
        "the in-range pickup streams in at join"
    );
    assert!(
        pickup_sync_to(&join, addr(1), far).is_none(),
        "the out-of-range pickup is not streamed at join"
    );
}

#[test]
fn pickup_streams_in_on_approach_and_out_on_leave() {
    // As a player moves, the periodic tick streams a pickup IN when it enters stream distance and OUT when it
    // leaves — per-player show/hide deltas, not a one-time broadcast.
    let mut s = session();
    join(&mut s, addr(1)); // id 0 at the default [0,0,0]
    let (pid, add) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos: [200.0, 0.0, 0.0],
            ..Default::default()
        })
        .expect("finite");
    assert!(
        pickup_sync_to(&add, addr(1), pid.0).is_none(),
        "out of range at add -> not streamed in"
    );

    // Enter stream distance; the tick streams it in.
    sync_pos(&mut s, 2, addr(1), [200.0, 0.0, 0.0]);
    assert_eq!(
        pickup_sync_to(&s.tick(), addr(1), pid.0),
        Some(true),
        "entering range streams the pickup in"
    );
    // A tick with no movement is idempotent (already streamed -> no resend).
    assert!(
        pickup_sync_to(&s.tick(), addr(1), pid.0).is_none(),
        "no visibility change -> no delta"
    );
    // Leave stream distance; the tick streams it out.
    sync_pos(&mut s, 3, addr(1), [0.0, 0.0, 0.0]);
    assert_eq!(
        pickup_sync_to(&s.tick(), addr(1), pid.0),
        Some(false),
        "leaving range streams the pickup out"
    );
}

#[test]
fn touch_rejected_until_pickup_streamed() {
    // A touch is accepted only for a pickup currently streamed to the player. A pickup that is active and within
    // touch range but has NOT yet been streamed in (no reconcile since the player approached) is rejected even
    // though proximity passes — a stale/hidden touch; once the tick streams it in, the touch is accepted.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos: [200.0, 0.0, 0.0],
            ..Default::default()
        })
        .expect("valid pickup");

    // Approach the pickup (within touch radius) but do not tick yet -> not streamed.
    sync_pos(&mut s, 2, addr(1), [200.0, 0.0, 0.0]);
    let rejected = touch(&mut s, 1, pid);
    assert_eq!(server_ack_to(&rejected, addr(1)), Some(1), "the touch is still acked");
    assert!(
        drain!(s, PickupTouch).is_empty(),
        "an un-streamed pickup cannot be touched"
    );

    // The tick streams it in; now the same player's touch is accepted.
    assert_eq!(pickup_sync_to(&s.tick(), addr(1), pid), Some(true));
    touch(&mut s, 2, pid);
    assert_eq!(
        drain!(s, PickupTouch).len(),
        1,
        "once streamed, the touch surfaces an interaction"
    );
}

// Sends an in-range PickupTouch from `a` for `pid` at reliable `event_id`.
fn touch_from(s: &mut Session, a: SocketAddr, event_id: u32, pid: u32) {
    s.handle(
        Inbound::PickupTouch {
            event_id,
            pickup_id: pid,
        },
        a,
    );
}

// Joins players 0 (addr 1) and 1 (addr 2) and moves both to `pos`.
fn two_players_at(s: &mut Session, pos: [f32; 3]) {
    join(s, addr(1));
    join(s, addr(2));
    sync_pos(s, 2, addr(1), pos);
    sync_pos(s, 2, addr(2), pos);
}

#[test]
fn a_pickup_for_one_player_streams_and_is_collected_only_by_it() {
    let mut s = session();
    let pos = [200.0, 0.0, 0.0];
    two_players_at(&mut s, pos);
    let (PickupId(pid), sends) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos,
            viewer: Some(PlayerId(1)),
            ..Default::default()
        })
        .expect("valid pickup");
    assert_eq!(
        pickup_sync_to(&sends, addr(2), pid),
        Some(true),
        "its player is shown it"
    );
    assert!(pickup_sync_to(&sends, addr(1), pid).is_none(), "nobody else is");
    assert!(pickup_sync_to(&s.tick(), addr(1), pid).is_none(), "nor by the tick");

    touch_from(&mut s, addr(1), 1, pid);
    assert!(
        drain!(s, PickupTouch).is_empty(),
        "a player the pickup is not shown to cannot collect it"
    );
    touch_from(&mut s, addr(2), 1, pid);
    let touches = drain!(s, PickupTouch);
    assert_eq!(touches.len(), 1);
    assert_eq!(touches[0].player, PlayerId(1));

    assert!(matches!(
        s.api().add_pickup(PickupSpec {
            model: 1240,
            pos,
            viewer: Some(PlayerId(7)),
            ..Default::default()
        }),
        Err(ApiError::PlayerNotFound(PlayerId(7)))
    ));
}

#[test]
fn a_hidden_pickup_is_not_streamed_or_collected_until_shown_again() {
    let mut s = session();
    let pos = [200.0, 0.0, 0.0];
    two_players_at(&mut s, pos);
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos,
            ..Default::default()
        })
        .expect("valid pickup");
    let id = PickupId(pid);

    let hidden = s
        .api()
        .set_pickup_visible(id, Some(PlayerId(0)), false)
        .expect("hidden");
    assert_eq!(
        pickup_sync_to(&hidden, addr(1), pid),
        Some(false),
        "streamed out of the hidden player"
    );
    assert!(
        pickup_sync_to(&hidden, addr(2), pid).is_none(),
        "the other player keeps it"
    );
    assert!(
        pickup_sync_to(&s.tick(), addr(1), pid).is_none(),
        "the tick does not bring it back"
    );
    touch_from(&mut s, addr(1), 1, pid);
    assert!(drain!(s, PickupTouch).is_empty(), "a hidden pickup cannot be collected");

    // Hidden from everyone and shown to one player, then shown to everyone, which drops the per-player choices.
    let none = s.api().set_pickup_visible(id, None, false).expect("hidden");
    assert_eq!(pickup_sync_to(&none, addr(2), pid), Some(false));
    let one = s.api().set_pickup_visible(id, Some(PlayerId(0)), true).expect("shown");
    assert_eq!(pickup_sync_to(&one, addr(1), pid), Some(true));
    assert!(pickup_sync_to(&one, addr(2), pid).is_none());
    let all = s.api().set_pickup_visible(id, None, true).expect("shown");
    assert_eq!(pickup_sync_to(&all, addr(2), pid), Some(true));
    touch_from(&mut s, addr(1), 2, pid);
    touch_from(&mut s, addr(2), 1, pid);
    assert_eq!(drain!(s, PickupTouch).len(), 2, "shown again, it is collected by both");

    assert!(matches!(
        s.api().set_pickup_visible(PickupId(pid + 1), None, false),
        Err(ApiError::PickupNotFound(_))
    ));
    assert!(matches!(
        s.api().set_pickup_visible(id, Some(PlayerId(7)), false),
        Err(ApiError::PlayerNotFound(PlayerId(7)))
    ));
}

#[test]
fn a_static_pickup_hidden_and_shown_again_counts_a_new_entry() {
    let mut s = session();
    touch_player(&mut s); // id 0 at [1, 2, 3]
    let (id, _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1239,
            pos: [1.0, 2.0, 3.0],
            behavior: PickupBehavior::Static,
            ..Default::default()
        })
        .expect("valid pickup");
    touch(&mut s, 1, id.0);
    touch(&mut s, 2, id.0);
    assert_eq!(drain!(s, PickupTouch).len(), 1, "once per entry");

    s.api()
        .set_pickup_visible(id, Some(PlayerId(0)), false)
        .expect("hidden");
    s.api().set_pickup_visible(id, None, true).expect("shown");
    touch(&mut s, 3, id.0);
    assert_eq!(
        drain!(s, PickupTouch).len(),
        1,
        "shown again to a player who stayed on it, the pickup is entered anew"
    );
}

#[test]
fn a_pickup_moved_while_its_hide_waits_for_room_is_shown_again_at_its_new_place() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let pos = [200.0, 0.0, 0.0];
    sync_pos(&mut s, 2, addr(1), pos);
    let (id, _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos,
            ..Default::default()
        })
        .expect("valid pickup");
    s.saturate_reliable_tx(0);
    s.api()
        .set_pickup_visible(id, Some(PlayerId(0)), false)
        .expect("hidden");
    assert!(s.api().is_pickup_streamed(PlayerId(0), id), "the hide found no room");
    let to = [202.0, 0.0, 0.0];
    let moved = s.api().set_pickup_position(id, to).expect("moved");
    assert!(
        pickup_sync_to(&moved, addr(1), id.0).is_none(),
        "a player it is hidden from is not sent the move"
    );

    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    assert!(s.api().is_pickup_streamed(PlayerId(0), id), "its copy is still there");
    let shown = s.api().set_pickup_visible(id, None, true).expect("shown");
    let at = shown.iter().find_map(|send| match send.packet {
        Outbound::PickupSync {
            pickup_id,
            active: true,
            pos,
            ..
        } if pickup_id == id.0 && send.to == [addr(1)] => Some(pos),
        _ => None,
    });
    assert_eq!(at, Some(to), "its copy is shown again where the pickup is now");
}

#[test]
fn a_pickup_for_one_player_refuses_a_choice_for_another() {
    let mut s = session();
    two_players_at(&mut s, [200.0, 0.0, 0.0]);
    let (id, _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos: [200.0, 0.0, 0.0],
            viewer: Some(PlayerId(1)),
            ..Default::default()
        })
        .expect("valid pickup");
    assert!(matches!(
        s.api().set_pickup_visible(id, Some(PlayerId(0)), true),
        Err(ApiError::InvalidPrimitive(_))
    ));
    let hidden = s
        .api()
        .set_pickup_visible(id, None, false)
        .expect("hidden from its player");
    assert_eq!(pickup_sync_to(&hidden, addr(2), id.0), Some(false));
    let shown = s
        .api()
        .set_pickup_visible(id, Some(PlayerId(1)), true)
        .expect("shown to its player");
    assert_eq!(pickup_sync_to(&shown, addr(2), id.0), Some(true));
    assert!(pickup_sync_to(&shown, addr(1), id.0).is_none());
}

#[test]
fn a_pickup_for_one_player_goes_with_it_and_so_do_its_choices() {
    let mut s = session();
    let pos = [200.0, 0.0, 0.0];
    two_players_at(&mut s, pos);
    let spec = PickupSpec {
        model: 1240,
        pos,
        ..Default::default()
    };
    let (own, _) = s
        .api()
        .add_pickup(PickupSpec {
            viewer: Some(PlayerId(1)),
            ..spec
        })
        .expect("valid pickup");
    let (open, _) = s.api().add_pickup(spec).expect("valid pickup");
    s.api()
        .set_pickup_visible(open, Some(PlayerId(1)), false)
        .expect("hidden");

    s.closed(addr(2));
    assert!(
        matches!(s.api().set_pickup_position(own, pos), Err(ApiError::PickupNotFound(_))),
        "removed with its player"
    );

    // A newcomer that takes id 1 neither gets the departed player's pickup nor inherits its hide.
    assert_eq!(join(&mut s, addr(3)).id, PlayerId(1));
    sync_pos(&mut s, 2, addr(3), pos);
    let sends = s.tick();
    assert_eq!(pickup_sync_to(&sends, addr(3), open.0), Some(true));
    assert!(pickup_sync_to(&sends, addr(3), own.0).is_none());
}

#[test]
fn streamed_state_does_not_survive_disconnect_on_id_reuse() {
    // The streamed-pickup set is per-player state dropped with the Client on disconnect, so a reused id starts
    // with an EMPTY streamed set and does not inherit the previous owner's visibility.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let (PickupId(pid), _) = s
        .api()
        .add_pickup(PickupSpec {
            model: 1240,
            pos: [200.0, 0.0, 0.0],
            ..Default::default()
        })
        .expect("valid pickup");

    // A moves into range and the tick streams the pickup to it.
    sync_pos(&mut s, 2, addr(1), [200.0, 0.0, 0.0]);
    s.tick();
    assert!(
        s.api().is_pickup_streamed(PlayerId(0), PickupId(pid)),
        "A has the pickup streamed"
    );

    // A leaves; id 0 frees with its streamed set.
    s.closed(addr(1));

    // B reuses id 0, joining at the default position (out of the pickup's range): it must NOT inherit A's entry.
    join(&mut s, addr(2)); // id 0 reused
    assert!(
        !s.api().is_pickup_streamed(PlayerId(0), PickupId(pid)),
        "the reused id starts with no streamed pickups"
    );
}

#[test]
fn vehicle_streams_with_player_movement_and_not_across_id_reuse() {
    // Vehicles follow the pickup streaming model with their own (larger) distance — the tick
    // shows a vehicle once the player is within 200 m and hides it once it leaves; a reused id inherits nothing.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let (VehicleId(vid), _) = s
        .api()
        .add_vehicle_scoped(
            crate::vehicles::VehicleSpec {
                model: 411,
                pos: [1000.0, 0.0, 0.0],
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
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)));

    // 150 m away: inside the vehicle stream distance (would be outside the 100 m pickup one).
    sync_pos(&mut s, 2, addr(1), [850.0, 0.0, 0.0]);
    s.tick();
    assert!(
        s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)),
        "in range -> streamed in"
    );

    // 300 m away: streamed out on the next tick.
    sync_pos(&mut s, 3, addr(1), [700.0, 0.0, 0.0]);
    s.tick();
    assert!(
        !s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)),
        "out of range -> streamed out"
    );

    // Back in range, then disconnect: the reused id starts with an empty streamed-vehicle set.
    sync_pos(&mut s, 4, addr(1), [1000.0, 0.0, 0.0]);
    s.tick();
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)));
    s.closed(addr(1));
    join(&mut s, addr(2)); // id 0 reused, joins at the default position (out of range)
    assert!(
        !s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)),
        "the reused id starts with no streamed vehicles"
    );
}
