use super::*;

// --- world/interior scope filtering on top of distance streaming --------------------

#[test]
fn join_streams_only_same_scope_pickups() {
    // A pickup in another virtual world or interior is NOT streamed to a default-scope newcomer even at the SAME
    // coordinates: scope filters on top of distance.
    let mut s = session();
    let spawn = s.api().spawn_point().pos; // the newcomer's join snapshot is computed here
    let (PickupId(main_p), _) = s
        .api()
        .add_pickup_scoped(
            PickupSpec {
                model: 1240,
                pos: spawn,
                ..Default::default()
            },
            WorldScope::default(),
        )
        .expect("valid pickup");
    let (PickupId(vw_p), _) = s
        .api()
        .add_pickup_scoped(
            PickupSpec {
                model: 1242,
                pos: spawn, // same coords, different virtual world
                ..Default::default()
            },
            WorldScope {
                virtual_world: 1,
                interior: 0,
                instance: 0,
            },
        )
        .expect("valid pickup");
    let (PickupId(int_p), _) = s
        .api()
        .add_pickup_scoped(
            PickupSpec {
                model: 1318,
                pos: spawn, // same coords, different interior
                behavior: PickupBehavior::Static,
                ..Default::default()
            },
            WorldScope {
                virtual_world: 0,
                interior: 5,
                instance: 0,
            },
        )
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
        pickup_sync_to(&join, addr(1), main_p),
        Some(true),
        "the same-scope pickup streams in"
    );
    assert!(
        pickup_sync_to(&join, addr(1), vw_p).is_none(),
        "a pickup in another virtual world is not streamed despite identical coords"
    );
    assert!(
        pickup_sync_to(&join, addr(1), int_p).is_none(),
        "a pickup in another interior is not streamed despite identical coords"
    );
}

#[test]
fn interior_teleport_changes_scope_and_streams_hide_and_show() {
    // Teleporting into an interior updates the player's server scope: the old main-world pickup streams OUT and the
    // interior pickup at the destination streams IN, in the teleport response itself (position seeded to dest).
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let origin = [0.0, 0.0, 0.0];
    sync_pos(&mut s, 2, addr(1), origin);
    let (PickupId(main_p), _) = s
        .api()
        .add_pickup_scoped(
            PickupSpec {
                model: 1240,
                pos: origin,
                ..Default::default()
            },
            WorldScope::default(),
        )
        .expect("valid pickup");
    let dest = [300.0, 0.0, 0.0]; // far from origin
    let (PickupId(int_p), _) = s
        .api()
        .add_pickup_scoped(
            PickupSpec {
                model: 1242,
                pos: dest,
                ..Default::default()
            },
            WorldScope {
                virtual_world: 0,
                interior: 5,
                instance: 0,
            },
        )
        .expect("valid pickup");
    // In the main world at the origin: only the main-world pickup is streamed.
    assert!(
        s.api().is_pickup_streamed(PlayerId(0), PickupId(main_p)),
        "main-world pickup streamed at origin"
    );
    assert!(
        !s.api().is_pickup_streamed(PlayerId(0), PickupId(int_p)),
        "the interior pickup is neither in scope nor in range yet"
    );

    // Teleport into interior 5 at the destination.
    let tp = s.api().teleport(PlayerId(0), dest, 0.0, 5).expect("finite");
    assert_eq!(
        pickup_sync_to(&tp, addr(1), main_p),
        Some(false),
        "the old main-world pickup streams out on the interior change"
    );
    assert_eq!(
        pickup_sync_to(&tp, addr(1), int_p),
        Some(true),
        "the matching interior pickup streams in at the seeded destination"
    );
}

#[test]
fn foreign_scope_touch_rejected_then_accepted_after_entering_world() {
    // A touch on an active, in-range pickup from another virtual world is rejected via the streamed gate (it was
    // never streamed). Once the player enters that world, the pickup streams in and the touch is accepted.
    let mut s = session();
    join(&mut s, addr(1)); // id 0, virtual world 0
    let spot = [200.0, 0.0, 0.0];
    sync_pos(&mut s, 2, addr(1), spot); // in touch range of a pickup at `spot`
    let (PickupId(vw_p), _) = s
        .api()
        .add_pickup_scoped(
            PickupSpec {
                model: 1240,
                pos: spot,
                ..Default::default()
            },
            WorldScope {
                virtual_world: 1,
                interior: 0,
                instance: 0,
            },
        )
        .expect("valid pickup");
    assert!(
        !s.api().is_pickup_streamed(PlayerId(0), PickupId(vw_p)),
        "a foreign-world pickup is not streamed even in range"
    );

    let rejected = touch(&mut s, 1, vw_p);
    assert_eq!(server_ack_to(&rejected, addr(1)), Some(1), "the touch is still acked");
    assert!(
        drain!(s, PickupTouch).is_empty(),
        "a foreign-scope touch is rejected by the streamed gate"
    );

    // Enter virtual world 1: the pickup streams in, and now the touch is accepted.
    let deltas = s.api().set_virtual_world(PlayerId(0), 1).expect("known id");
    assert_eq!(
        pickup_sync_to(&deltas, addr(1), vw_p),
        Some(true),
        "entering the world streams the pickup in"
    );
    touch(&mut s, 2, vw_p);
    assert_eq!(
        drain!(s, PickupTouch).len(),
        1,
        "once in scope and streamed, the touch surfaces an interaction"
    );
}

#[test]
fn foreign_scope_touch_rejected_even_with_stale_streamed_entry() {
    // The streamed-set is only updated on a successful reliable enqueue, so a scope change whose stream-out hits a
    // FULL reliable queue leaves the now-foreign pickup lingering in `streamed`. The touch gate must still reject
    // it: it re-checks the LIVE scope, not just the (stale) streamed-set membership.
    let mut s = session();
    join(&mut s, addr(1)); // id 0, virtual world 0
    let spot = [200.0, 0.0, 0.0];
    sync_pos(&mut s, 2, addr(1), spot);
    let (PickupId(pid), _) = s
        .api()
        .add_pickup_scoped(
            PickupSpec {
                model: 1240,
                pos: spot,
                ..Default::default()
            },
            WorldScope::default(),
        )
        .expect("valid pickup");
    assert!(
        s.api().is_pickup_streamed(PlayerId(0), PickupId(pid)),
        "same-scope pickup streamed in range"
    );

    // Move it to another world with a hide that found no room: the stale streamed entry survives.
    let _ = s.api().set_virtual_world(PlayerId(0), 1).expect("known id");
    s.keep_pickup_streamed(0, pid);

    // The touch must STILL be rejected — the live scope no longer matches even though the cache lags.
    let rejected = touch(&mut s, 1, pid);
    assert_eq!(server_ack_to(&rejected, addr(1)), Some(1), "the touch is still acked");
    assert!(
        drain!(s, PickupTouch).is_empty(),
        "a foreign-scope touch is rejected by the live scope gate despite the stale streamed entry"
    );
}

#[test]
fn scope_does_not_survive_disconnect_on_id_reuse() {
    // The world scope is per-player state dropped with the Client on disconnect, so a reused id starts in the
    // default (main-world) scope and does not inherit the previous owner's world.
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let spot = [200.0, 0.0, 0.0];
    sync_pos(&mut s, 2, addr(1), spot);
    let (PickupId(vw_p), _) = s
        .api()
        .add_pickup_scoped(
            PickupSpec {
                model: 1240,
                pos: spot,
                ..Default::default()
            },
            WorldScope {
                virtual_world: 1,
                interior: 0,
                instance: 0,
            },
        )
        .expect("valid pickup");
    let (PickupId(def_p), _) = s
        .api()
        .add_pickup_scoped(
            PickupSpec {
                model: 1242,
                pos: spot,
                ..Default::default()
            },
            WorldScope::default(),
        )
        .expect("valid pickup");

    // A enters world 1: the world-1 pickup is streamed, the main-world one is not.
    s.api().set_virtual_world(PlayerId(0), 1).expect("known id");
    assert!(s.api().is_pickup_streamed(PlayerId(0), PickupId(vw_p)));
    assert!(!s.api().is_pickup_streamed(PlayerId(0), PickupId(def_p)));

    // A leaves; id 0 frees with its scope.
    s.closed(addr(1));

    // B reuses id 0 in the default scope; syncing into range streams the MAIN-world pickup, never A's world-1 one.
    join(&mut s, addr(2)); // id 0 reused
    sync_pos(&mut s, 1, addr(2), spot);
    s.tick();
    assert!(
        s.api().is_pickup_streamed(PlayerId(0), PickupId(def_p)),
        "the reused id sees the main-world pickup (default scope)"
    );
    assert!(
        !s.api().is_pickup_streamed(PlayerId(0), PickupId(vw_p)),
        "the reused id did not inherit the previous owner's virtual world"
    );
}

// --- player streaming by world scope -------------------------------------------------

#[test]
fn a_nametag_change_goes_to_the_viewers_it_changes_for() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    join(&mut s, addr(3)); // id 2
    let (a, c) = (PlayerId(0), PlayerId(2));

    let sends = s.api().set_nametag_visible(a, false).expect("known");
    assert_eq!(nametags(&sends), vec![(addr(2), 0, false), (addr(3), 0, false)]);
    assert!(
        s.api().set_nametag_visible(a, false).expect("known").is_empty(),
        "no change"
    );

    let sends = s.api().set_nametag_visible_for(a, c, Some(true)).expect("known");
    assert_eq!(nametags(&sends), vec![(addr(3), 0, true)], "the one viewer");
    assert_eq!(s.api().nametag_visible_for(a, c), Ok(true));
    assert_eq!(s.api().nametag_visible_for(a, PlayerId(1)), Ok(false));
    let sends = s.api().set_nametag_visible(a, true).expect("known");
    assert_eq!(nametags(&sends), vec![(addr(2), 0, true)], "C sees it either way");
    let sends = s.api().set_nametag_visible_for(a, c, Some(false)).expect("known");
    assert_eq!(nametags(&sends), vec![(addr(3), 0, false)]);
    let sends = s.api().set_nametag_visible_for(a, c, None).expect("known");
    assert_eq!(nametags(&sends), vec![(addr(3), 0, true)], "back to the common say");

    let sends = s.api().set_nametag_text(a, Some("Boss")).expect("valid");
    assert_eq!(nametags(&sends).len(), 2);
    assert_eq!(&s.api().player(a).expect("known").nametag_text[..5], b"Boss\0");
    let sends = s.api().set_nametag_distance(a, 20.0).expect("valid");
    assert!(
        sends
            .iter()
            .all(|snd| matches!(snd.packet, Outbound::PlayerNametag { distance: 20.0, .. }))
    );
}

#[test]
fn nametag_values_are_checked_before_they_are_stored() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let a = PlayerId(0);
    for bad in [0.0, -1.0, 300.5, f32::NAN, f32::INFINITY] {
        assert!(s.api().set_nametag_distance(a, bad).is_err(), "{bad}");
    }
    assert_eq!(s.api().player(a).expect("known").nametag_distance, 70.0);
    assert!(s.api().set_nametag_text(a, Some("")).is_err());
    assert!(
        s.api().set_nametag_text(a, Some("\u{7}\n")).is_err(),
        "nothing printable left"
    );
    assert!(s.api().set_nametag_text(a, Some(&"x".repeat(64))).is_err());
    assert!(s.api().set_nametag_text(a, Some(&"x".repeat(63))).is_ok());
    let nobody = PlayerId(9);
    assert_eq!(
        s.api().set_nametag_visible(nobody, false),
        Err(crate::sdk::ApiError::PlayerNotFound(nobody))
    );
    assert_eq!(
        s.api().set_nametag_visible_for(a, nobody, Some(false)),
        Err(crate::sdk::ApiError::PlayerNotFound(nobody))
    );
    assert_eq!(
        s.api().nametag_visible_for(nobody, a),
        Err(crate::sdk::ApiError::PlayerNotFound(nobody))
    );
}

#[test]
fn a_show_carries_the_nametag_set_while_hidden() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_virtual_world(PlayerId(1), 1).expect("move B away");
    let sends = s
        .api()
        .set_nametag_visible_for(PlayerId(0), PlayerId(1), Some(false))
        .expect("known");
    assert!(nametags(&sends).is_empty(), "not shown to B now");
    let sends = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    let shows = nametags(&sends);
    assert!(shows.contains(&(addr(2), 0, false)), "B's own say: {shows:?}");
    assert!(
        shows.contains(&(addr(1), 1, true)),
        "the default state goes too: {shows:?}"
    );
}

#[test]
fn a_nametag_change_past_a_full_queue_is_kept_and_sent_later() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.fill_reliable_tx(1, 0);
    let sends = s.api().set_nametag_visible(PlayerId(0), false).expect("stored anyway");
    assert!(nametags(&sends).is_empty());
    assert!(!s.api().player(PlayerId(0)).expect("known").nametag_visible);
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(2));
    assert_eq!(nametags(&s.tick()), vec![(addr(2), 0, false)]);
    assert!(nametags(&s.tick()).is_empty(), "owed once");
}

#[test]
fn a_nametag_does_not_outlive_either_player() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_nametag_visible(PlayerId(1), false).expect("known");
    s.api().set_nametag_text(PlayerId(1), Some("Boss")).expect("valid");
    s.api()
        .set_nametag_visible_for(PlayerId(0), PlayerId(1), Some(false))
        .expect("known");

    s.closed(addr(2));
    join(&mut s, addr(3)); // the reused id 1
    assert_eq!(
        s.api().nametag_visible_for(PlayerId(0), PlayerId(1)),
        Ok(true),
        "as a viewer"
    );
    let view = s.api().player(PlayerId(1)).expect("known");
    assert!(view.nametag_visible, "as a subject");
    assert_eq!(view.nametag_text[0], 0);

    s.closed(addr(1));
    assert_eq!(
        s.api().nametag_visible_for(PlayerId(1), PlayerId(0)),
        Err(crate::sdk::ApiError::PlayerNotFound(PlayerId(0)))
    );
}

// --- player streaming by distance --------------------------------------------------------

fn shown_to(sends: &[Send], id: u32) -> Vec<SocketAddr> {
    recipients(sends, |p| matches!(p, Outbound::PlayerSkills { id: i, .. } if *i == id))
}

#[test]
fn a_player_shows_inside_the_radius_and_hides_past_the_margin_without_flicker() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, stands at the spawn
    join(&mut s, addr(2)); // id 1
    let at = |s: &mut Session, dx: f32| offset_from_spawn(s, dx);

    let edge = at(&mut s, 440.0);
    assert!(
        hidden_to(&walk(&mut s, addr(2), 1, edge), 1).is_empty(),
        "inside the margin"
    );
    let far = at(&mut s, 470.0);
    let sends = walk(&mut s, addr(2), 2, far);
    assert_eq!(hidden_to(&sends, 1), vec![addr(1)], "past the margin");
    assert_eq!(hidden_to(&sends, 0), vec![addr(2)], "both ways");

    let sync = s.handle(
        Inbound::PlayerSync {
            seq: 3,
            frame: Frame {
                pos: far,
                ..test_frame()
            },
        },
        addr(2),
    );
    assert!(
        recipients(&sync, |p| matches!(p, Outbound::RemotePlayerSync { .. })).is_empty(),
        "no frames while hidden"
    );

    let edge = at(&mut s, 440.0);
    assert!(
        shown_to(&walk(&mut s, addr(2), 4, edge), 1).is_empty(),
        "the margin does not show"
    );
    let near = at(&mut s, 400.0);
    let sends = walk(&mut s, addr(2), 5, near);
    assert_eq!(shown_to(&sends, 1), vec![addr(1)], "inside the radius");
    assert_eq!(shown_to(&sends, 0), vec![addr(2)]);

    for (seq, dx) in [(6, 430.0), (7, 410.0), (8, 450.0), (9, 415.0)] {
        let pos = at(&mut s, dx);
        let sends = walk(&mut s, addr(2), seq, pos);
        assert!(
            hidden_to(&sends, 1).is_empty() && shown_to(&sends, 1).is_empty(),
            "no flicker at {dx}"
        );
    }
}

#[test]
fn a_show_carries_the_traits_set_while_the_player_was_hidden_and_goes_first() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, stands at the spawn
    join(&mut s, addr(2)); // id 1
    let home = offset_from_spawn(&mut s, 0.0);
    let far = offset_from_spawn(&mut s, 470.0);
    let near = offset_from_spawn(&mut s, 400.0);
    assert_eq!(hidden_to(&walk(&mut s, addr(2), 1, far), 0), vec![addr(2)]);

    s.api().set_skin(PlayerId(0), 28, 3).expect("skin");
    s.api().set_walking_style(PlayerId(0), 127).expect("blind man");
    s.api().set_gravity(PlayerId(0), Some(0.004)).expect("gravity");
    let echo = Frame {
        pos: home,
        physics_rev: 1,
        ..test_frame()
    };
    let sends = sync_and_tick(&mut s, addr(1), 1, echo);
    assert_eq!(
        traits_to(&sends, addr(2), 0),
        None,
        "nothing goes to a player it is hidden from"
    );

    let traits = PlayerTraits {
        skin: 28,
        variant: 3,
        walk_style: 127,
        fight_style: DEFAULT_FIGHTING_STYLE,
        headless: false,
        damage_group: 0,
        gravity: 0.004,
        damage_proof: 0,
        ghost: 0,
    };
    for seq in [2, 4] {
        let sends = walk(&mut s, addr(2), seq, near);
        assert_eq!(shown_to(&sends, 0), vec![addr(2)]);
        assert_eq!(traits_to(&sends, addr(2), 0), Some(traits), "the show is a snapshot");
        let first = sends
            .iter()
            .filter(|sd| sd.to.contains(&addr(2)))
            .find_map(|sd| match sd.packet {
                Outbound::PlayerTraits { id: 0, .. } => Some("traits"),
                Outbound::PlayerSkills { id: 0, .. } => Some("skills"),
                _ => None,
            });
        assert_eq!(first, Some("traits"), "the copy is built on them");
        assert_eq!(hidden_to(&walk(&mut s, addr(2), seq + 1, far), 0), vec![addr(2)]);
    }
}

#[test]
fn the_stream_radius_covers_the_longest_shot() {
    use crate::roster::PLAYER_STREAM_DISTANCE;
    let longest = (0..=64)
        .filter_map(crate::weapons::hitscan_spec)
        .map(|w| w.range)
        .fold(0.0, f32::max);
    assert!(PLAYER_STREAM_DISTANCE >= longest);
}

#[test]
fn a_frame_with_a_nan_position_moves_nobody_out_of_the_stream() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sends = walk(&mut s, addr(2), 1, [f32::NAN, 0.0, 0.0]);
    assert!(hidden_to(&sends, 1).is_empty());
    assert!(s.api().is_player_streamed(PlayerId(0), PlayerId(1)));
}

#[test]
fn a_seated_player_follows_its_vehicle_not_its_own_distance() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the viewer at the spawn
    join(&mut s, addr(2)); // id 1
    let far = offset_from_spawn(&mut s, 300.0);
    let vid = infernus_at(&mut s, far);
    walk(&mut s, addr(2), 1, far);
    assert!(
        s.api().is_player_streamed(PlayerId(0), PlayerId(1)),
        "on foot 300 m away"
    );

    let seated = enter(&mut s, addr(2), 1, vid, 0);
    assert_eq!(
        hidden_to(&seated, 1),
        vec![addr(1)],
        "its vehicle is past the vehicle radius"
    );
    assert!(
        s.api().is_player_streamed(PlayerId(1), PlayerId(0)),
        "the driver still sees the viewer"
    );

    // The vehicle comes into range: it and its driver show in one pass, the driver first.
    let near = offset_from_spawn(&mut s, 100.0);
    let moved = s.api().set_vehicle_position(VehicleId(vid), near).expect("move");
    let order: Vec<&Outbound> = moved
        .iter()
        .filter(|snd| snd.to == vec![addr(1)])
        .map(|snd| &snd.packet)
        .collect();
    let driver = order
        .iter()
        .position(|p| matches!(p, Outbound::PlayerSkills { id: 1, .. }));
    let seat = order
        .iter()
        .position(|p| matches!(p, Outbound::VehicleOccupancy { player_id: 1, .. }));
    assert!(driver.is_some() && seat.is_some() && driver < seat, "{order:?}");
}

// A's view of B, seated in `vid`: is B shown, is the vehicle streamed, in step or not.
fn seated_view(s: &mut Session, vid: u32) -> (bool, bool) {
    (
        s.api().is_player_streamed(PlayerId(0), PlayerId(1)),
        s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)),
    )
}

fn packets_to_a(sends: &[Send]) -> Vec<&Outbound> {
    sends
        .iter()
        .filter(|snd| snd.to == vec![addr(1)])
        .map(|snd| &snd.packet)
        .collect()
}

#[test]
fn a_seated_player_and_its_vehicle_show_together_or_not_at_all() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the viewer at the spawn
    join(&mut s, addr(2)); // id 1
    let far = offset_from_spawn(&mut s, 300.0);
    let vid = infernus_at(&mut s, far);
    walk(&mut s, addr(2), 1, far);
    enter(&mut s, addr(2), 1, vid, 0);
    assert_eq!(seated_view(&mut s, vid), (false, false));
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    drain!(s, PlayerStream);

    // The player's snapshot (2) fits, the vehicle after it would not.
    s.fill_reliable_tx(0, 2);
    let near = offset_from_spawn(&mut s, 100.0);
    let sends = s.api().set_vehicle_position(VehicleId(vid), near).expect("move");
    assert_eq!(seated_view(&mut s, vid), (false, false), "neither alone");
    assert!(packets_to_a(&sends).is_empty(), "{:?}", packets_to_a(&sends));
    assert!(drain!(s, PlayerStream).iter().all(|c| c.for_player != PlayerId(0)));

    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    let tick = s.tick();
    assert_eq!(seated_view(&mut s, vid), (true, true));
    let order = packets_to_a(&tick);
    let driver = order
        .iter()
        .position(|p| matches!(p, Outbound::PlayerSkills { id: 1, .. }));
    let vehicle = order
        .iter()
        .position(|p| matches!(p, Outbound::VehicleSync { active: true, .. }));
    assert!(driver.is_some() && vehicle.is_some() && driver < vehicle, "{order:?}");
    assert_eq!(
        drain!(s, PlayerStream)
            .iter()
            .filter(|c| c.for_player == PlayerId(0))
            .count(),
        1
    );
}

#[test]
fn a_seated_player_and_its_vehicle_hide_together_or_not_at_all() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the viewer at the spawn
    join(&mut s, addr(2)); // id 1
    let near = offset_from_spawn(&mut s, 100.0);
    let vid = infernus_at(&mut s, near);
    walk(&mut s, addr(2), 1, near);
    enter(&mut s, addr(2), 1, vid, 0);
    assert_eq!(seated_view(&mut s, vid), (true, true));
    drain!(s, PlayerStream);

    // The hide of the player (1) fits, the vehicle's after it would not: no packet yet, but the relays stop now.
    s.fill_reliable_tx(0, 1);
    let far = offset_from_spawn(&mut s, 300.0);
    let sends = s.api().set_vehicle_position(VehicleId(vid), far).expect("move");
    assert_eq!(seated_view(&mut s, vid), (false, false), "out of the stream at once");
    assert!(hidden_to(&sends, 1).is_empty(), "the batch does not fit");
    assert_eq!(
        drain!(s, PlayerStream)
            .iter()
            .filter(|c| c.for_player == PlayerId(0))
            .count(),
        1,
        "the event goes with the decision"
    );
    let sync = s.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: Frame {
                pos: far,
                ..test_frame()
            },
        },
        addr(2),
    );
    assert!(
        !sync.iter().any(|snd| snd.to == vec![addr(1)]),
        "no relay reaches the viewer past the radius"
    );

    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    let tick = s.tick();
    let order = packets_to_a(&tick);
    let driver = order
        .iter()
        .position(|p| matches!(p, Outbound::PlayerStreamOut { id: 1, .. }));
    let vehicle = order
        .iter()
        .position(|p| matches!(p, Outbound::VehicleSync { active: false, .. }));
    assert!(driver.is_some() && vehicle.is_some() && driver < vehicle, "{order:?}");
    assert!(drain!(s, PlayerStream).iter().all(|c| c.for_player != PlayerId(0)));
    assert!(packets_to_a(&s.tick()).is_empty(), "the batch goes once");
}

#[test]
fn an_owed_occupied_hide_goes_before_the_next_show() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the viewer at the spawn
    join(&mut s, addr(2)); // id 1
    let near = offset_from_spawn(&mut s, 100.0);
    let vid = infernus_at(&mut s, near);
    walk(&mut s, addr(2), 1, near);
    enter(&mut s, addr(2), 1, vid, 0);
    s.saturate_reliable_tx(0);
    let far = offset_from_spawn(&mut s, 300.0);
    s.api().set_vehicle_position(VehicleId(vid), far).expect("move away");
    s.api().set_vehicle_position(VehicleId(vid), near).expect("back");
    assert_eq!(seated_view(&mut s, vid), (false, false), "the show waits for the hide");

    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    let tick = s.tick();
    assert_eq!(seated_view(&mut s, vid), (true, true));
    let order = packets_to_a(&tick);
    let at = |want: fn(&Outbound) -> bool| order.iter().position(|p| want(p)).expect("sent");
    let hide = at(|p| matches!(p, Outbound::PlayerStreamOut { id: 1, .. }));
    let vehicle_hide = at(|p| matches!(p, Outbound::VehicleSync { active: false, .. }));
    let show = at(|p| matches!(p, Outbound::PlayerSkills { id: 1, .. }));
    let vehicle_show = at(|p| matches!(p, Outbound::VehicleSync { active: true, .. }));
    assert!(
        hide < vehicle_hide && vehicle_hide < show && show < vehicle_show,
        "{order:?}"
    );
}

#[test]
fn an_owed_occupied_hide_does_not_outlive_its_player_on_a_reused_id() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the viewer at the spawn
    join(&mut s, addr(2)); // id 1
    let near = offset_from_spawn(&mut s, 100.0);
    let vid = infernus_at(&mut s, near);
    walk(&mut s, addr(2), 1, near);
    enter(&mut s, addr(2), 1, vid, 0);
    s.saturate_reliable_tx(0);
    let far = offset_from_spawn(&mut s, 300.0);
    s.api().set_vehicle_position(VehicleId(vid), far).expect("move away");
    s.closed(addr(2));
    join(&mut s, addr(3)); // id 1 again

    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    let tick = s.tick();
    assert!(
        hidden_to(&tick, 1).iter().all(|&a| a != addr(1)),
        "the new owner is not hidden"
    );
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)));
}

#[test]
fn a_show_of_one_vehicle_does_not_take_the_room_of_the_hide_of_another() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the viewer
    join(&mut s, addr(2)); // id 1
    join(&mut s, addr(3)); // id 2
    let here = offset_from_spawn(&mut s, 0.0);
    let there = offset_from_spawn(&mut s, 400.0);
    let left_behind = infernus_at(&mut s, here); // the lower id: the pass reaches it first
    let ahead = infernus_at(&mut s, there);
    walk(&mut s, addr(2), 1, here);
    enter(&mut s, addr(2), 1, left_behind, 0);
    walk(&mut s, addr(3), 1, there);
    enter(&mut s, addr(3), 1, ahead, 0);
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));

    // Room for the hide (2) or the show (3), not both: the hide goes.
    s.fill_reliable_tx(0, 3);
    let tick = walk(&mut s, addr(1), 1, there);
    assert_eq!(hidden_to(&tick, 1), vec![addr(1)]);
    assert!(
        !s.api().is_vehicle_streamed(PlayerId(0), VehicleId(ahead)),
        "the show waits"
    );
    assert!(!s.api().is_player_streamed(PlayerId(0), PlayerId(2)));
}

#[test]
fn other_streams_do_not_take_the_room_of_a_seated_players_show() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the viewer at the spawn
    join(&mut s, addr(2)); // id 1
    let far = offset_from_spawn(&mut s, 300.0);
    let empty = infernus_at(&mut s, far); // the lower id: it would come first in one queue by id
    let seated = infernus_at(&mut s, far);
    walk(&mut s, addr(2), 1, far);
    enter(&mut s, addr(2), 1, seated, 0);
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));

    // A walks to them with room for the seated pair alone, counted as a bundle per event: the player's snapshot (4) and
    // its vehicle (1). The empty one comes first by id and must not take that room.
    s.fill_reliable_tx(0, 5);
    walk(&mut s, addr(1), 1, far);
    assert_eq!(seated_view(&mut s, seated), (true, true));
    assert!(
        s.api().is_vehicle_streamed(PlayerId(0), VehicleId(empty)),
        "the pair took one bundle: the empty one fits after it"
    );
}

#[test]
fn a_stream_out_names_the_last_shot_before_the_next_show() {
    let mut s = session();
    let (_, _) = combat_pair(&mut s);
    s.handle(shot(5, 24), addr(1));
    let sends = s.api().set_virtual_world(PlayerId(0), 1).expect("away");
    assert!(sends.iter().any(|snd| snd.to == vec![addr(2)]
        && matches!(
            snd.packet,
            Outbound::PlayerStreamOut {
                id: 0,
                last_shot_order: 5,
                ..
            }
        )));

    // A death resets the shot guard, not what the hide names: the client's marks live on too. The respawn at the spawn
    // point takes it out of B's range.
    s.api().set_virtual_world(PlayerId(0), 0).expect("back");
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let sends = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(sends.iter().any(|snd| snd.to == vec![addr(2)]
        && matches!(
            snd.packet,
            Outbound::PlayerStreamOut {
                id: 0,
                last_shot_order: 5,
                ..
            }
        )));
}

#[test]
fn a_range_the_gamemode_set_lengthens_the_player_stream() {
    use crate::protocol::{WEAPON_PROPERTY_RANGE, WEAPON_SKILL_STD};
    let mut s = session();
    join(&mut s, addr(1)); // id 0, at the spawn
    join(&mut s, addr(2)); // id 1
    let far = offset_from_spawn(&mut s, 800.0);
    walk(&mut s, addr(2), 1, far);
    assert!(!s.api().is_player_streamed(PlayerId(0), PlayerId(1)));

    // An M4 at 300 m rays 900 m.
    s.api()
        .set_weapon_property(31, WEAPON_SKILL_STD, WEAPON_PROPERTY_RANGE, Some(300.0))
        .expect("range");
    s.tick();
    assert!(
        s.api().is_player_streamed(PlayerId(0), PlayerId(1)),
        "a shot from there has to reach it"
    );

    s.api()
        .set_weapon_property(31, WEAPON_SKILL_STD, WEAPON_PROPERTY_RANGE, None)
        .expect("back");
    s.tick();
    assert!(!s.api().is_player_streamed(PlayerId(0), PlayerId(1)));
}

#[test]
fn a_spectated_player_is_shown_at_any_distance() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let far = offset_from_spawn(&mut s, 2000.0);
    let vid = infernus_at(&mut s, far);
    walk(&mut s, addr(2), 1, far);
    assert!(!s.api().is_player_streamed(PlayerId(0), PlayerId(1)));
    let sends = s
        .api()
        .spectate(PlayerId(0), PlayerId(1), None, None)
        .expect("spectate");
    assert_eq!(shown_to(&sends, 1), vec![addr(1)]);

    // The stream follows the camera: whoever stands at the body drops out, whoever stands at the target shows.
    join(&mut s, addr(3)); // id 2, at the spawn
    s.tick();
    assert!(!s.api().is_player_streamed(PlayerId(0), PlayerId(2)));
    s.api().teleport(PlayerId(2), far, 0.0, 0).expect("C");
    assert!(s.api().is_player_streamed(PlayerId(0), PlayerId(2)));

    // Seated, the target stays shown whatever its vehicle does.
    enter(&mut s, addr(2), 2, vid, 0);
    s.tick();
    assert!(s.api().is_player_streamed(PlayerId(0), PlayerId(1)));
}

#[test]
fn a_hide_that_did_not_fit_goes_out_before_the_next_show() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let far = offset_from_spawn(&mut s, 1000.0);
    let spawn = offset_from_spawn(&mut s, 0.0);
    s.handle(
        Inbound::PlayerSync {
            seq: 7,
            frame: Frame {
                pos: far,
                ..test_frame()
            },
        },
        addr(2),
    );
    s.saturate_reliable_tx(0);
    let tick = s.tick();
    assert!(hidden_to(&tick, 1).iter().all(|&a| a != addr(1)), "does not fit");

    // Back in range with the queue still full: neither goes.
    s.handle(
        Inbound::PlayerSync {
            seq: 8,
            frame: Frame {
                pos: spawn,
                ..test_frame()
            },
        },
        addr(2),
    );
    let tick = s.tick();
    assert!(hidden_to(&tick, 1).iter().all(|&a| a != addr(1)));
    assert!(
        shown_to(&tick, 1).iter().all(|&a| a != addr(1)),
        "the show waits for the hide"
    );

    // Room again: the hide first, then the show, in the lane.
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    let tick = s.tick();
    let order: Vec<&Outbound> = tick
        .iter()
        .filter(|snd| snd.to == vec![addr(1)])
        .map(|snd| &snd.packet)
        .collect();
    let hide = order
        .iter()
        .position(|p| matches!(p, Outbound::PlayerStreamOut { id: 1, last_seq: 8, .. }));
    let show = order
        .iter()
        .position(|p| matches!(p, Outbound::PlayerSkills { id: 1, .. }));
    assert!(hide.is_some() && show.is_some() && hide < show, "{order:?}");
}

#[test]
fn a_death_while_hidden_reaches_the_viewer_as_a_fresh_show() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the viewer
    join(&mut s, addr(2)); // id 1
    let far = offset_from_spawn(&mut s, 1000.0);
    walk(&mut s, addr(1), 1, far);
    assert!(!s.api().is_player_streamed(PlayerId(0), PlayerId(1)));

    let wasted = s.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(2),
    );
    assert!(
        recipients(&wasted, |p| matches!(p, Outbound::PlayerWasted { .. })).is_empty(),
        "the edge goes only to who sees it"
    );

    // A walks back: B shows, and its frame says it is dead (the client builds a corpse, no pose is owed).
    let spawn = offset_from_spawn(&mut s, 0.0);
    assert_eq!(shown_to(&walk(&mut s, addr(1), 2, spawn), 1), vec![addr(1)]);
    let sync = s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: Frame {
                pos: spawn,
                ..test_frame()
            },
        },
        addr(2),
    );
    assert!(
        sync.iter().any(|snd| snd.to == vec![addr(1)]
            && matches!(snd.packet, Outbound::RemotePlayerSync { frame, .. } if !frame.alive)),
        "the relayed frame carries the death"
    );
}

#[test]
fn a_disconnect_leaves_no_stream_change_and_a_reused_id_starts_afresh() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    drain!(s, PlayerStream);
    let far = offset_from_spawn(&mut s, 1000.0);
    walk(&mut s, addr(2), 1, far);
    s.closed(addr(2));
    assert!(drain!(s, PlayerStream).is_empty(), "the hide died with the player");

    join(&mut s, addr(3)); // id 1 again, at the spawn
    let changes = drain!(s, PlayerStream);
    assert_eq!(changes.iter().filter(|c| c.shown && c.player == PlayerId(1)).count(), 1);
    assert_eq!(changes.iter().filter(|c| !c.shown).count(), 0);
}

#[test]
fn a_reused_id_takes_no_place_among_the_viewers_of_its_old_owner() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let far = offset_from_spawn(&mut s, 1000.0);
    walk(&mut s, addr(1), 1, far);
    walk(&mut s, addr(2), 1, far);
    let vid = infernus_at(&mut s, far);
    s.tick();
    assert_eq!(s.streamed_to(0), vec![addr(2)]);
    assert!(s.api().is_vehicle_streamed(PlayerId(1), VehicleId(vid)));
    s.closed(addr(2));

    crate::test_support::connect(&mut s, addr(3)); // id 1 again, at the spawn
    s.tick();
    assert!(!s.api().is_vehicle_streamed(PlayerId(1), VehicleId(vid)));
    assert!(s.streamed_to(0).is_empty());
    let sync = walk(&mut s, addr(1), 2, far);
    assert!(recipients(&sync, |p| matches!(p, Outbound::RemotePlayerSync { .. })).is_empty());
    let frame = vehicle_frame(&mut s, addr(1), vid, driving_state(far));
    assert_eq!(s.api().vehicle(VehicleId(vid)).unwrap().pos, far, "the frame was taken");
    assert!(recipients(&frame, |p| matches!(p, Outbound::RemoteVehicleFrame { .. })).is_empty());
}

#[test]
fn one_stream_change_per_transition() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    drain!(s, PlayerStream);
    let change = |player: u32, for_player: u32, shown: bool| PlayerStreamChange {
        player: PlayerId(player),
        for_player: PlayerId(for_player),
        shown,
    };
    let far = offset_from_spawn(&mut s, 1000.0);
    walk(&mut s, addr(2), 1, far);
    let mut changes = drain!(s, PlayerStream);
    changes.sort_by_key(|c| c.player.0);
    assert_eq!(changes, vec![change(0, 1, false), change(1, 0, false)]);

    s.tick();
    s.tick();
    assert!(drain!(s, PlayerStream).is_empty());

    // A show that does not fit is no change yet.
    let near = offset_from_spawn(&mut s, 10.0);
    s.saturate_reliable_tx(0);
    walk(&mut s, addr(2), 2, near);
    assert_eq!(drain!(s, PlayerStream), vec![change(0, 1, true)]);
    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    s.tick();
    assert_eq!(drain!(s, PlayerStream), vec![change(1, 0, true)]);
}

#[test]
fn a_player_in_another_world_does_not_sync_a_vehicle_still_streamed_to_it() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let vid = infernus_at_spawn(&mut s);
    s.tick();
    enter(&mut s, addr(1), 1, vid, 0);
    // The vehicle's hide finds no room, so it stays in A's streamed set after A leaves its world.
    s.api().set_virtual_world(PlayerId(0), 1).expect("move A");
    s.keep_vehicle_streamed(0, vid);
    s.saturate_reliable_tx(0);
    s.tick();
    assert!(
        s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)),
        "the hide is still pending"
    );
    assert_eq!(
        s.api().vehicle_syncer(VehicleId(vid)).map(|p| p.0),
        None,
        "A does not become its syncer"
    );
}

#[test]
fn a_shot_is_credited_only_in_the_world_it_was_fired_in() {
    let mut s = session();
    let (atk, _) = combat_pair(&mut s);
    s.api()
        .set_virtual_world(PlayerId(0), 1)
        .expect("move the attacker away");
    s.handle(shot(1, 24), addr(1));
    s.api()
        .set_virtual_world(PlayerId(0), 0)
        .expect("and back before the report");
    s.handle(report(1, 0, gen_of(atk), 1, 24), addr(2));
    assert_eq!(s.last_damage_seq(&addr(2)), 0, "the shot came from world 1");
}

#[test]
fn a_respawn_returns_the_player_from_an_interior_to_the_main_world() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, outside in world 3
    s.api().set_virtual_world(PlayerId(1), 3).expect("B in world 3");
    let pos = s.api().spawn_point().pos;
    s.api().teleport(PlayerId(0), pos, 0.0, 4).expect("into the interior");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1)); // a respawn waits for the teleport's ack
    s.api().set_virtual_world(PlayerId(0), 3).expect("own world");
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let sends = s.handle(Inbound::RespawnRequest, addr(1));
    let a = s.api().player(PlayerId(0)).expect("A");
    assert_eq!((a.virtual_world, a.interior), (3, 0), "outdoors, same world");
    assert!(
        sends
            .iter()
            .any(|snd| snd.to == vec![addr(2)] && matches!(snd.packet, Outbound::PlayerSkills { id: 0, .. })),
        "B is shown A again"
    );
    assert_eq!(
        recipients(&sends, |p| matches!(p, Outbound::PlayerSpawned { id: 0, .. })),
        vec![addr(2)],
        "and gets the spawn edge after the show"
    );
}

#[test]
fn a_respawn_into_another_interior_signals_the_scope_change_once() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, in the main world
    kill(&mut s, addr(1));
    let indoor = crate::spawn::SpawnPoint {
        pos: [-27.3, -29.3, 1003.5],
        heading: 0.0,
        interior: 4,
    };
    s.api()
        .set_respawn(PlayerId(0), MIN_RESPAWN_TIME, indoor)
        .expect("decide");
    s.advance(MIN_RESPAWN_TIME);
    let scope_changed = |p: &Outbound| matches!(p, Outbound::ScopeChanged { .. });
    let granted = s.handle(Inbound::RespawnRequest, addr(1));
    assert_eq!(recipients(&granted, scope_changed), vec![addr(1)]);
    // The first grant was lost: its re-send moves the player nowhere new.
    let again = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        again
            .iter()
            .any(|snd| matches!(snd.packet, Outbound::RespawnPlayer { area: 4, .. }))
    );
    assert!(recipients(&again, scope_changed).is_empty());

    // A respawn in the interior it died in changes no scope.
    let mut s = session();
    join(&mut s, addr(1));
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let same = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        same.iter()
            .any(|snd| matches!(snd.packet, Outbound::RespawnPlayer { .. }))
    );
    assert!(recipients(&same, scope_changed).is_empty());
}

#[test]
fn a_respawn_at_an_interior_point_enters_that_interior() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, respawns indoors
    join(&mut s, addr(2)); // id 1, stays outside
    join(&mut s, addr(3)); // id 2, already in interior 4
    let indoor = crate::spawn::SpawnPoint {
        pos: [-27.3, -29.3, 1003.5],
        heading: 0.0,
        interior: 4,
    };
    s.api().teleport(PlayerId(2), indoor.pos, 0.0, 4).expect("C indoors");
    kill(&mut s, addr(1));
    s.api()
        .set_respawn(PlayerId(0), MIN_RESPAWN_TIME, indoor)
        .expect("decide");
    s.advance(MIN_RESPAWN_TIME);
    let sends = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        sends.iter().any(|snd| snd.to == vec![addr(1)]
            && matches!(snd.packet, Outbound::RespawnPlayer { area: 4, spawn, .. } if spawn == indoor.pos)),
        "the grant carries the interior"
    );
    assert_eq!(s.api().player(PlayerId(0)).expect("A").interior, 4);
    assert_eq!(
        recipients(&sends, |p| matches!(p, Outbound::PlayerStreamOut { id: 0, .. })),
        vec![addr(2)],
        "the street stops seeing A"
    );
    assert_eq!(
        recipients(&sends, |p| matches!(p, Outbound::PlayerSpawned { id: 0, .. })),
        vec![addr(3)],
        "only the interior gets the spawn edge"
    );

    // The next death without an interior in the decision brings A back outside.
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: Frame {
                pos: indoor.pos,
                ..test_frame()
            },
        },
        addr(1),
    );
    s.handle(
        Inbound::DeathReport {
            event_id: 2,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        addr(1),
    );
    s.advance(MIN_RESPAWN_TIME);
    let sends = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(
        sends
            .iter()
            .any(|snd| matches!(snd.packet, Outbound::RespawnPlayer { area: 0, .. }))
    );
    assert_eq!(s.api().player(PlayerId(0)).expect("A").interior, 0);
}

#[test]
fn a_connect_spawn_at_an_interior_point_enters_that_interior() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, outside
    join(&mut s, addr(2)); // id 1, in interior 4
    let indoor = crate::spawn::SpawnPoint {
        pos: [-27.3, -29.3, 1003.5],
        heading: 0.0,
        interior: 4,
    };
    s.api().teleport(PlayerId(1), indoor.pos, 0.0, 4).expect("B indoors");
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
    assert!(matches!(sends[0].packet, Outbound::ServerHello { .. }));
    s.api().spawn_player(PlayerId(2), indoor, 9, 1).expect("arm indoors");
    assert_eq!(
        s.api().player(PlayerId(2)).expect("C").interior,
        0,
        "arming moves nobody"
    );
    let sends = s.handle(Inbound::RequestSpawn, addr(3));
    assert!(matches!(
        sends[0].packet,
        Outbound::SpawnPlayer { area: 4, spawn, .. } if spawn == indoor.pos
    ));
    assert_eq!(s.api().player(PlayerId(2)).expect("C").interior, 4);
    assert!(
        sends
            .iter()
            .any(|snd| snd.to == vec![addr(3)] && matches!(snd.packet, Outbound::PlayerSkills { id: 1, .. })),
        "C is shown the interior's player"
    );
    assert!(
        sends
            .iter()
            .any(|snd| snd.to == vec![addr(3)] && matches!(snd.packet, Outbound::PlayerStreamOut { id: 0, .. })),
        "and stops seeing the street"
    );
}

#[test]
fn a_nearer_occupied_vehicle_at_the_cap_waits_for_the_farthest_to_go() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the viewer, at the spawn
    let spawn = s.api().spawn_point().pos;
    let car = |dx: f32| crate::sdk::VehicleSpec {
        model: 411,
        pos: [spawn[0] + dx, spawn[1], spawn[2]],
        heading: 0.0,
        colors: [1, 1],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    // As many as a client holds, the farthest last.
    let ids: Vec<VehicleId> = (0..1000)
        .map(|i| s.api().add_vehicle(car(20.0 + i as f32 * 0.1)).expect("room").0)
        .collect();
    let held = |s: &mut Session, ids: &[VehicleId]| {
        ids.iter()
            .filter(|&&id| s.api().is_vehicle_streamed(PlayerId(0), id))
            .count()
    };
    for _ in 0..20 {
        s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        s.advance(Duration::from_secs(1));
        s.tick();
    }
    assert_eq!(held(&mut s, &ids), 1000);

    // Another player sits in a car out of range, which then comes nearer than all of them.
    join(&mut s, addr(2)); // id 1
    let near = s.api().add_vehicle(car(-800.0)).expect("room").0;
    s.api().put_player_in_vehicle(PlayerId(1), near, 0).expect("seated");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let mut sends = s.api().set_vehicle_position(near, car(5.0).pos).expect("there");
    s.advance(Duration::from_secs(1));
    sends.extend(s.tick());
    let edges: Vec<(u32, bool)> = sends
        .iter()
        .filter(|send| send.to == vec![addr(1)])
        .filter_map(|send| match send.packet {
            Outbound::VehicleSync { vehicle_id, active, .. } => Some((vehicle_id, active)),
            _ => None,
        })
        .collect();
    let farthest = ids[999].0;
    let hide = edges.iter().position(|&e| e == (farthest, false));
    let show = edges.iter().position(|&e| e == (near.0, true));
    assert!(
        hide.is_some() && show.is_some() && hide < show,
        "the farthest goes before the nearer one comes: {edges:?}"
    );
    let mut all = ids.clone();
    all.push(near);
    assert_eq!(held(&mut s, &all), 1000, "never past the cap");
}

#[test]
fn a_respawn_that_does_not_fit_hides_the_old_life_later() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, at the spawn
    let spawn_point = offset_from_spawn(&mut s, 800.0);
    let near = offset_from_spawn(&mut s, 5.0);
    let vid = infernus_at(&mut s, spawn_point);
    s.api().set_vehicle_position(VehicleId(vid), near).expect("there");
    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)));

    // Its new life is at its spawn point, out of range, and the queue has no room for it.
    s.saturate_reliable_tx(0);
    s.api().respawn_vehicle(VehicleId(vid)).expect("respawned");
    assert!(
        s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)),
        "the client still holds the old life"
    );

    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    s.advance(Duration::from_secs(1));
    let sends = s.tick();
    assert!(sends.iter().any(|send| send.to == vec![addr(1)]
        && matches!(
            send.packet,
            Outbound::VehicleSync {
                vehicle_id,
                active: false,
                ..
            } if vehicle_id == vid
        )));
    assert!(!s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)));
}

// --- the cap on shown players and the frame pace ------------------------------------------

// Everyone's reliable lane is clear, and the streams caught up.
fn settle(s: &mut Session, count: u16) {
    for _ in 0..3 {
        for n in 1..=count {
            s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(n));
        }
        s.tick();
    }
}

// Joins `count` players: id 0 stands at the spawn, each next one `step` m farther along x.
fn row_of_players(s: &mut Session, count: u16, step: f32) {
    for n in 1..=count {
        join(s, addr(n));
        s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(n));
    }
    for n in 2..=count {
        let pos = offset_from_spawn(s, step * f32::from(n - 1));
        sync_pos(s, 1, addr(n), pos);
    }
    settle(s, count);
}

fn shows(s: &mut Session, viewer: u32, subject: u32) -> bool {
    s.api().is_player_streamed(PlayerId(viewer), PlayerId(subject))
}

// Player `a` stands at `pos`, its camera looking at `at`.
fn sync_looking(s: &mut Session, seq: u32, a: SocketAddr, pos: [f32; 3], at: [f32; 3]) {
    let to: [f32; 3] = std::array::from_fn(|i| at[i] - pos[i]);
    let length = to.iter().map(|v| v * v).sum::<f32>().sqrt();
    let frame = Frame {
        pos,
        cam: to.map(|v| v / length),
        ..test_frame()
    };
    s.handle(Inbound::PlayerSync { seq, frame }, a);
}

#[test]
fn past_the_cap_a_viewer_is_shown_the_nearest_players_and_a_shown_one_keeps_its_place() {
    use crate::roster::MAX_SHOWN_PLAYERS;
    let count = MAX_SHOWN_PLAYERS as u16 + 2;
    let step = 2.0;
    let mut s = session();
    row_of_players(&mut s, count, step);
    let last = u32::from(count) - 1;
    assert!(
        (1..last).all(|id| shows(&mut s, 0, id)),
        "the nearest {MAX_SHOWN_PLAYERS}"
    );
    assert!(!shows(&mut s, 0, last), "the farthest is past the cap");

    // A little nearer than the farthest shown one is not enough to take its place.
    let farthest = (last - 1) as f32 * step;
    let pos = offset_from_spawn(&mut s, farthest - 10.0);
    sync_pos(&mut s, 2, addr(count), pos);
    settle(&mut s, count);
    assert!(!shows(&mut s, 0, last) && shows(&mut s, 0, last - 1));

    // Clearly nearer, it is shown and the farthest is hidden.
    let pos = offset_from_spawn(&mut s, farthest * 0.7);
    sync_pos(&mut s, 3, addr(count), pos);
    settle(&mut s, count);
    assert!(shows(&mut s, 0, last) && !shows(&mut s, 0, last - 1));
    assert_eq!((1..=last).filter(|&id| shows(&mut s, 0, id)).count(), MAX_SHOWN_PLAYERS);
}

#[test]
fn a_spectate_target_and_the_occupants_of_a_shown_vehicle_stay_shown_past_the_cap() {
    use crate::roster::MAX_SHOWN_PLAYERS;
    let crowd = MAX_SHOWN_PLAYERS as u16 + 2;
    let mut s = session();
    // The crowd all at the spawn: equally near, the lower ids first.
    row_of_players(&mut s, crowd, 0.0);
    let (target, driver) = (u32::from(crowd), u32::from(crowd) + 1);
    join(&mut s, addr(crowd + 1));
    join(&mut s, addr(crowd + 2));
    let spawn = s.api().spawn_point().pos;
    sync_pos(&mut s, 1, addr(crowd + 1), spawn);
    let near = offset_from_spawn(&mut s, 150.0);
    let vid = infernus_at(&mut s, near);
    sync_pos(&mut s, 1, addr(crowd + 2), near);
    enter(&mut s, addr(crowd + 2), 1, vid, 0);
    s.api()
        .spectate(PlayerId(0), PlayerId(target), None, None)
        .expect("spectate");
    settle(&mut s, crowd + 2);

    assert!(s.api().is_vehicle_streamed(PlayerId(0), VehicleId(vid)));
    assert!(shows(&mut s, 0, target), "the target, last of the crowd");
    assert!(
        shows(&mut s, 0, driver),
        "the driver of a shown vehicle, behind the crowd"
    );
    let others = MAX_SHOWN_PLAYERS as u32 - 2;
    assert!((1..=others).all(|id| shows(&mut s, 0, id)), "the rest of the cap");
    assert!(!(others + 1..target).any(|id| shows(&mut s, 0, id)));
}

#[test]
fn a_viewer_far_from_a_subject_gets_its_frames_five_times_a_second_and_every_edge() {
    use crate::roster::{FRAME_NEAR_DISTANCE, PACED_FRAME_INTERVAL};
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the subject at the spawn
    join(&mut s, addr(2)); // id 1, near it, looking at it
    join(&mut s, addr(3)); // id 2, far from it
    let spawn = s.api().spawn_point().pos;
    sync_pos(&mut s, 1, addr(1), spawn);
    let near = offset_from_spawn(&mut s, FRAME_NEAR_DISTANCE - 10.0);
    sync_looking(&mut s, 1, addr(2), near, spawn);
    let far = offset_from_spawn(&mut s, FRAME_NEAR_DISTANCE + 50.0);
    sync_pos(&mut s, 1, addr(3), far);
    settle(&mut s, 3);
    assert!(shows(&mut s, 2, 0));

    let frame = |keys: u32| Frame {
        pos: spawn,
        keys,
        ..test_frame()
    };
    let relayed = |sends: &[Send]| recipients(sends, |p| matches!(p, Outbound::RemotePlayerSync { id: 0, .. }));
    let mut got = (0, 0);
    let step = Duration::from_millis(50);
    for seq in 2..22u32 {
        s.advance(step);
        let to = relayed(&s.handle(
            Inbound::PlayerSync {
                seq,
                frame: frame(0x0011),
            },
            addr(1),
        ));
        got.0 += usize::from(to.contains(&addr(2)));
        got.1 += usize::from(to.contains(&addr(3)));
    }
    let per_second = (Duration::from_secs(1).as_millis() / PACED_FRAME_INTERVAL.as_millis()) as usize;
    assert_eq!(got, (20, per_second), "every frame near, five a second far");

    // A key change is an edge: it reaches the far viewer at once, and the pace starts over from it.
    s.advance(step);
    let to = relayed(&s.handle(
        Inbound::PlayerSync {
            seq: 22,
            frame: frame(0x0013),
        },
        addr(1),
    ));
    assert_eq!(to, vec![addr(2), addr(3)]);
    s.advance(step);
    let to = relayed(&s.handle(
        Inbound::PlayerSync {
            seq: 23,
            frame: frame(0x0013),
        },
        addr(1),
    ));
    assert_eq!(to, vec![addr(2)]);

    // Shown again, the far viewer gets the next frame at once.
    s.api().set_virtual_world(PlayerId(2), 1).expect("away");
    s.api().set_virtual_world(PlayerId(2), 0).expect("back");
    settle(&mut s, 3);
    assert!(shows(&mut s, 2, 0));
    s.advance(step);
    let to = relayed(&s.handle(
        Inbound::PlayerSync {
            seq: 24,
            frame: frame(0x0013),
        },
        addr(1),
    ));
    assert_eq!(to, vec![addr(2), addr(3)]);
}

#[test]
fn a_viewer_far_from_a_vehicle_or_whose_camera_does_not_show_it_gets_its_frames_five_times_a_second() {
    use crate::roster::{FRAME_NEAR_DISTANCE, PACED_FRAME_INTERVAL};
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the driver at the spawn
    join(&mut s, addr(2)); // id 1, near it, looking at it
    join(&mut s, addr(3)); // id 2, far from it, within the vehicle stream
    join(&mut s, addr(4)); // id 3, near it, looking away
    let vid = infernus_at_spawn(&mut s);
    let spawn = s.api().spawn_point().pos;
    let near = offset_from_spawn(&mut s, FRAME_NEAR_DISTANCE - 10.0);
    let away = offset_from_spawn(&mut s, 2.0 * FRAME_NEAR_DISTANCE);
    sync_looking(&mut s, 1, addr(2), near, spawn);
    let far = offset_from_spawn(&mut s, FRAME_NEAR_DISTANCE + 50.0);
    sync_pos(&mut s, 1, addr(3), far);
    sync_looking(&mut s, 1, addr(4), near, away);
    settle(&mut s, 4);
    enter(&mut s, addr(1), 1, vid, 0);
    assert!(s.api().is_vehicle_streamed(PlayerId(2), VehicleId(vid)));

    let st = driving_state(spawn);
    let mut got = [0; 3];
    for _ in 0..30 {
        s.advance(Duration::from_millis(33));
        let to = recipients(&vehicle_frame(&mut s, addr(1), vid, st), |p| {
            matches!(p, Outbound::RemoteVehicleFrame { .. })
        });
        for (n, got) in (2..).zip(got.iter_mut()) {
            *got += usize::from(to.contains(&addr(n)));
        }
    }
    let per_second = (Duration::from_secs(1).as_millis() / PACED_FRAME_INTERVAL.as_millis()) as usize;
    assert_eq!(got, [30, per_second, per_second]);
}

#[test]
fn a_viewer_whose_camera_does_not_show_a_subject_gets_its_frames_five_times_a_second_and_the_next_one_on_a_turn() {
    use crate::roster::PACED_FRAME_INTERVAL;
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the subject at the spawn
    join(&mut s, addr(2)); // id 1, 30 m from it, looking at it
    join(&mut s, addr(3)); // id 2, 30 m from it, looking away
    join(&mut s, addr(4)); // id 3, 3 m from it, looking away: its camera behind its body shows the subject
    let spawn = s.api().spawn_point().pos;
    sync_pos(&mut s, 1, addr(1), spawn);
    let (aside, close, ahead) = (
        offset_from_spawn(&mut s, 30.0),
        offset_from_spawn(&mut s, 3.0),
        offset_from_spawn(&mut s, 60.0),
    );
    sync_looking(&mut s, 1, addr(2), aside, spawn);
    sync_looking(&mut s, 1, addr(3), aside, ahead);
    sync_looking(&mut s, 1, addr(4), close, ahead);
    settle(&mut s, 4);

    let mut seq = 1;
    let mut relayed = |s: &mut Session| {
        seq += 1;
        let frame = Frame {
            pos: spawn,
            ..test_frame()
        };
        let sends = s.handle(Inbound::PlayerSync { seq, frame }, addr(1));
        recipients(&sends, |p| matches!(p, Outbound::RemotePlayerSync { id: 0, .. }))
    };
    let step = Duration::from_millis(50);
    let mut got = [0; 3];
    for _ in 0..20 {
        s.advance(step);
        let to = relayed(&mut s);
        for (n, got) in (2..).zip(got.iter_mut()) {
            *got += usize::from(to.contains(&addr(n)));
        }
    }
    let per_second = (Duration::from_secs(1).as_millis() / PACED_FRAME_INTERVAL.as_millis()) as usize;
    assert_eq!(
        got,
        [20, per_second, 20],
        "every frame in view, five a second out of it"
    );

    // Turned to the subject, the viewer gets its next frame at once.
    s.advance(PACED_FRAME_INTERVAL);
    assert!(relayed(&mut s).contains(&addr(3)));
    s.advance(step);
    assert!(!relayed(&mut s).contains(&addr(3)), "paced");
    sync_looking(&mut s, 2, addr(3), aside, spawn);
    s.advance(step);
    assert!(relayed(&mut s).contains(&addr(3)), "in view");
}

#[test]
fn a_viewer_that_drives_an_rc_gets_every_frame_of_what_the_camera_behind_the_rc_shows() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the subject
    join(&mut s, addr(2)); // id 1, at the spawn, looking away from the subject
    let spawn = s.api().spawn_point().pos;
    let (subject, rc_pos, behind) = (
        offset_from_spawn(&mut s, 50.0),
        offset_from_spawn(&mut s, 60.0),
        offset_from_spawn(&mut s, -10.0),
    );
    sync_pos(&mut s, 1, addr(1), subject);
    sync_looking(&mut s, 1, addr(2), spawn, behind);
    let rc = vehicle_of(&mut s, 441, rc_pos);
    settle(&mut s, 2);

    let mut seq = 1;
    let mut relayed = |s: &mut Session| {
        seq += 1;
        s.advance(Duration::from_millis(50));
        let frame = Frame {
            pos: subject,
            ..test_frame()
        };
        let sends = s.handle(Inbound::PlayerSync { seq, frame }, addr(1));
        recipients(&sends, |p| matches!(p, Outbound::RemotePlayerSync { id: 0, .. })).contains(&addr(2))
    };
    assert!(relayed(&mut s));
    assert!(
        !relayed(&mut s),
        "paced: the camera behind the body does not show the subject"
    );
    // The same camera front behind the RC, which faces the body past the subject, shows it.
    s.api()
        .set_remote_vehicle(PlayerId(1), VehicleId(rc))
        .expect("give the RC");
    assert!(relayed(&mut s));
    assert!(relayed(&mut s), "in view");
}

#[test]
fn a_respawning_viewer_gets_frames_by_distance_alone_until_its_new_life_tells_where_its_camera_looks() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the subject 30 m behind the spawn
    join(&mut s, addr(2)); // id 1, at the spawn, looking away from the subject
    let spawn = s.api().spawn_point().pos;
    let (subject, ahead) = (offset_from_spawn(&mut s, -30.0), offset_from_spawn(&mut s, 60.0));
    sync_pos(&mut s, 1, addr(1), subject);
    sync_looking(&mut s, 1, addr(2), spawn, ahead);
    settle(&mut s, 2);

    let mut seq = 1;
    let mut relayed = |s: &mut Session| {
        seq += 1;
        s.advance(Duration::from_millis(50));
        let frame = Frame {
            pos: subject,
            ..test_frame()
        };
        let sends = s.handle(Inbound::PlayerSync { seq, frame }, addr(1));
        recipients(&sends, |p| matches!(p, Outbound::RemotePlayerSync { id: 0, .. })).contains(&addr(2))
    };
    assert!(relayed(&mut s));
    assert!(!relayed(&mut s), "paced");
    kill(&mut s, addr(2));
    s.advance(MIN_RESPAWN_TIME);
    s.handle(Inbound::RespawnRequest, addr(2));
    // Granted, the respawn is not on its screen yet: the death camera still shows the subject.
    assert!(relayed(&mut s));
    assert!(relayed(&mut s), "respawning");
    sync_looking(&mut s, 2, addr(2), spawn, ahead);
    assert!(relayed(&mut s));
    assert!(!relayed(&mut s), "paced again in the new life");
}
