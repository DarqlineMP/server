//! Event dispatch: handles across events, refusable events, kicks inside handlers and streaming within one callback.

use super::*;
use crate::test_support::Harness;

#[test]
fn a_suspicion_reaches_the_mode_which_may_kick() {
    let mut h = Harness::new();
    h.session.enable_strict_checks();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_suspicion", dlmp.root, function(player, class, value, limit)
                probe(class .. " " .. tostring(value > limit))
                player:kick("cheating")
            end)
            "#,
    );
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let spawn = h.session.api().spawn_point().pos;
    for (seq, pos) in [(1, spawn), (2, [spawn[0] + 1000.0, spawn[1], spawn[2]])] {
        h.session.handle(
            Inbound::PlayerSync {
                seq,
                frame: crate::protocol::Frame {
                    pos,
                    ..Default::default()
                },
            },
            host_addr(1),
        );
    }
    let _ = crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    assert!(log.borrow().iter().any(|l| l == "teleport true"), "{:?}", log.borrow());
    assert!(h.session.api().player(PlayerId(0)).is_none(), "kicked");
}

#[test]
fn stream_events_name_the_player_and_its_viewer_and_a_kicking_handler_ends_the_rest() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_stream_out", dlmp.root, function(player, for_player)
                probe("out " .. player:id() .. " for " .. for_player:id())
                player:kick("bye")
            end)
            dlmp.add_event_handler("player_stream_in", dlmp.root, function(player, for_player)
                probe("in " .. player:id() .. " for " .. for_player:id())
            end)
            "#,
    );
    for (n, id) in [(1, 0), (2, 1)] {
        connect(&mut h.session, host_addr(n));
        spawn_player(&mut h.session, host_addr(n), id);
    }
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    {
        let mut log = log.borrow_mut();
        log.sort();
        assert_eq!(*log, vec!["in 0 for 1", "in 1 for 0"]);
        log.clear();
    }

    // Both hides name a player the first handler kicks: one event goes out, the other names who has left.
    h.session.api().set_virtual_world(PlayerId(1), 1).expect("world");
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(log.borrow().len(), 1, "{:?}", log.borrow());
}

#[test]
fn a_connections_handle_is_one_object_across_events_and_a_new_connection_gets_another() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local seen = {}
            local function note(kind, player)
                local before = seen[player:id()]
                if before ~= nil then
                    probe(kind .. " " .. player:id() .. " same=" .. tostring(rawequal(before, player))
                        .. " eq=" .. tostring(before == player))
                end
                seen[player:id()] = player
            end
            dlmp.add_event_handler("player_stream_in", dlmp.root, function(player, for_player)
                note("in", player)
                note("in-viewer", for_player)
            end)
            dlmp.add_event_handler("player_stream_out", dlmp.root, function(player, for_player)
                note("out", player)
            end)
            "#,
    );
    for (n, id) in [(1, 0), (2, 1)] {
        connect(&mut h.session, host_addr(n));
        spawn_player(&mut h.session, host_addr(n), id);
    }
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    h.session.api().set_virtual_world(PlayerId(1), 1).expect("world");
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    {
        let mut log = log.borrow_mut();
        assert!(!log.is_empty());
        assert!(log.iter().all(|l| l.ends_with("same=true eq=true")), "{log:?}");
        log.clear();
    }

    // The id goes to a new connection: its handle is a new object, unequal to the one that left.
    h.session.api().kick(PlayerId(1), "bye").expect("kick");
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    connect(&mut h.session, host_addr(3));
    spawn_player(&mut h.session, host_addr(3), 1);
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    let log = log.borrow();
    let first = log
        .iter()
        .find(|l| l.contains(" 1 same="))
        .expect("the new connection in an event");
    assert!(first.ends_with(" 1 same=false eq=false"), "{log:?}");
}

#[test]
fn a_kick_in_a_key_handler_ends_the_events_of_that_frame() {
    use crate::protocol::{Frame, Inbound};
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_key_change", dlmp.root, function(player, key)
                probe(key)
                player:kick("bye")
            end)
            "#,
    );
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    h.session.handle(
        Inbound::PlayerSync {
            seq: 100,
            frame: Frame {
                keys: 0x0081,
                ..Default::default()
            },
        },
        host_addr(1),
    );
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    assert_eq!(*log.borrow(), vec!["forward"]);
}

#[test]
fn player_weapon_fire_carries_the_end_of_the_ray_and_the_hit() {
    use crate::sdk::PlayerWeaponFire;
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_weapon_fire", dlmp.root, function(player, weapon, x, y, z, hit, hit_vehicle)
                probe(string.format("%d %d %.0f %.0f %.0f %s %s", player:id(), weapon, x, y, z,
                    tostring(hit), tostring(hit_vehicle)))
            end)
            "#,
    );
    for (n, id) in [(1, 0), (2, 1)] {
        connect(&mut h.session, host_addr(n));
        spawn_player(&mut h.session, host_addr(n), id);
    }
    let fire = |hit| PlayerWeaponFire {
        player: PlayerId(0),
        weapon: 24,
        start: [0.0; 3],
        end: [5.0, 6.0, 7.0],
        order: 1,
        hit,
    };
    h.run_in_dispatch(|h| {
        h.dispatch_player_weapon_fire(&fire(None));
        h.dispatch_player_weapon_fire(&fire(Some(crate::sdk::ShotTarget::Player(PlayerId(1)))));
        h.dispatch_player_weapon_fire(&fire(Some(crate::sdk::ShotTarget::Vehicle(crate::sdk::VehicleId(4)))));
    });
    assert_eq!(
        *log.borrow(),
        vec![
            "0 24 5 6 7 nil nil",
            "0 24 5 6 7 player:1 nil",
            "0 24 5 6 7 nil vehicle:4",
        ]
    );
}

#[test]
fn player_weapon_fire_names_an_object_only_to_the_resource_that_owns_it() {
    use crate::sdk::{PlayerWeaponFire, ShotTarget};
    let mut h = Harness::new();
    let script = r#"
            dlmp.add_event_handler("player_weapon_fire", dlmp.root, function(player, weapon, x, y, z, hp, hv, hit_object)
                probe(tostring(hit_object))
            end)
        "#;
    let (owner, owner_log) = start_with_probe(&mut h, "owner", script);
    let (_other, other_log) = start_with_probe(&mut h, "other", script);
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let params = crate::sdk::ObjectParams {
        model: 1225,
        pos: [5.0, 6.0, 7.0],
        rot: [0.0; 3],
        stream_distance: 100.0,
        parent: None,
        viewer: None,
        scope: crate::sdk::WorldScope::default(),
        scale: 1.0,
        collision: true,
    };
    let object = h.session.api().add_object(params).expect("valid").0;
    h.host.registries.borrow_mut().owned.own(owner, object);
    let fire = PlayerWeaponFire {
        player: PlayerId(0),
        weapon: 24,
        start: [0.0; 3],
        end: [5.0, 6.0, 7.0],
        order: 1,
        hit: Some(ShotTarget::Object(object)),
    };
    h.run_in_dispatch(|h| h.dispatch_player_weapon_fire(&fire));
    assert_eq!(*owner_log.borrow(), vec![format!("object:{}", object.0)]);
    assert_eq!(*other_log.borrow(), vec!["nil"]);
}

#[test]
fn a_stealth_kill_handler_refuses_and_nothing_is_broadcast() {
    use crate::protocol::{Frame, Inbound, Outbound};
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_stealth_kill", dlmp.root, function(player, victim)
                probe(player:id() .. " kills " .. victim:id())
                return false
            end)
            "#,
    );
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let victim = connect(&mut h.session, host_addr(2)).token;
    spawn_player(&mut h.session, host_addr(2), 1);
    let frame = |pos: [f32; 3]| Frame {
        pos,
        move_state: 1,
        ..Default::default()
    };
    h.session.handle(
        Inbound::PlayerSync {
            seq: 100,
            frame: frame([0.0, -1.0, 0.0]),
        },
        host_addr(1),
    );
    h.session.handle(
        Inbound::PlayerSync {
            seq: 100,
            frame: frame([0.0, 0.0, 0.0]),
        },
        host_addr(2),
    );
    h.session.api().give_weapon(PlayerId(0), 4, 1, true).expect("knife");
    h.session.handle(
        Inbound::StealthKillRequest {
            event_id: 1,
            target_id: 1,
            target_token: crate::roster::gen_of(victim),
        },
        host_addr(1),
    );
    let sends = crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    assert_eq!(*log.borrow(), vec!["0 kills 1"]);
    assert!(
        !sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::RemoteStealthKill { .. })),
        "refused"
    );
}

// One streaming pass per dispatch: what a callback undoes before it returns never reaches a client.
#[test]
fn a_callback_streams_once_after_its_last_change() {
    let mut h = Harness::new();
    for (n, id) in [(1, 0), (2, 1)] {
        connect(&mut h.session, host_addr(n));
        spawn_player(&mut h.session, host_addr(n), id);
    }
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local other = dlmp.get_player(1)
                local x, y, z = other:position()
                probe("away " .. tostring(other:set_virtual_world(7)))
                local label = assert(dlmp.create_label({ text = "brief", x = x, y = y, z = z }))
                probe("back " .. tostring(other:set_virtual_world(0)))
                probe("gone " .. tostring(dlmp.destroy_label(label)))
            end)
            "#,
    );
    let base = h.session.now();
    let sends = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["away true", "back true", "gone true"]);
    assert!(
        !sends.iter().any(|s| matches!(s.packet, Outbound::Label3D { .. })),
        "the label never reached a pass"
    );
    // A scope change still hides the player from its observers: their copy drops its satchels on that stream-out.
    let hides: Vec<_> = sends
        .iter()
        .filter(|s| matches!(s.packet, Outbound::PlayerStreamOut { id: 1, .. }))
        .map(|s| s.to.clone())
        .collect();
    assert_eq!(hides, vec![vec![host_addr(1)]]);
}

#[test]
fn a_vehicle_removed_by_an_earlier_respawn_handler_of_the_batch_is_not_reported() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local cars = {}
            dlmp.add_event_handler("vehicle_respawn", dlmp.resource_root, function(vehicle)
                probe("respawn " .. vehicle:id())
                if vehicle:id() == cars[1]:id() then
                    assert(dlmp.destroy_vehicle(cars[2]))
                end
            end)
            dlmp.set_timer(50, 1, function()
                for i = 1, 2 do
                    cars[i] = assert(dlmp.create_vehicle({ model = 411, x = 10.0 * i, y = 20.0, z = 3.0 }))
                end
                assert(dlmp.respawn_vehicle(cars[1]))
                assert(dlmp.respawn_vehicle(cars[2]))
            end)
            "#,
    );
    h.session.advance(Duration::from_millis(60));
    crate::event_dispatch::after_timers(&mut h.session, &mut h.host);
    assert_eq!(*log.borrow(), vec!["respawn 1"]);
}

// --- element lifecycle contract: drop of a removed source, ownership as cleanup only, player id reuse ---

#[test]
fn an_event_of_a_vehicle_removed_earlier_in_the_pass_is_dropped() {
    // A handler destroys vehicle 1: its later events of the same pass reach no handler (a refusable one counts as
    // refused); vehicle 2 still reports to the creating resource's resource_root.
    use crate::sdk::{VehicleControlRequest, VehicleDamageChange, VehicleDeath, VehicleDeathCause, VehicleId};
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("vehicle_damage", dlmp.resource_root, function(vehicle)
                probe("damage " .. vehicle:id())
                assert(dlmp.destroy_vehicle(vehicle) == true)
            end)
            dlmp.add_event_handler("vehicle_death", dlmp.resource_root, function(vehicle)
                probe("death " .. vehicle:id())
            end)
            dlmp.add_event_handler("vehicle_control", dlmp.root, function(vehicle)
                probe("control " .. vehicle:id())
            end)
            dlmp.set_timer(50, 1, function()
                assert(dlmp.create_vehicle({ model = 411, x = 0.0, y = 0.0, z = 3.0 }))
                assert(dlmp.create_vehicle({ model = 411, x = 9.0, y = 0.0, z = 3.0 }))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    let death = |id| VehicleDeath {
        vehicle: VehicleId(id),
        cause: VehicleDeathCause::Exploded,
        killer: None,
    };
    let control = |id| VehicleControlRequest {
        vehicle: VehicleId(id),
        player: PlayerId(0),
        param: crate::sdk::VehicleParam::Engine,
        on: true,
    };
    let (refused, _sends) = h.run_in_dispatch(|h| {
        h.dispatch_vehicle_damage(&VehicleDamageChange {
            vehicle: VehicleId(1),
            player: PlayerId(0),
        });
        h.dispatch_vehicle_death(&death(1));
        let gone = h.dispatch_vehicle_control(&control(1));
        h.dispatch_vehicle_death(&death(2));
        (gone, h.dispatch_vehicle_control(&control(2)))
    });
    assert_eq!(refused, (true, false));
    assert_eq!(*log.borrow(), vec!["damage 1", "death 2", "control 2"]);
}

#[test]
fn handles_every_callback_leaves_behind_keep_the_vm_heap_bounded() {
    // Each callback leaves its `dlmp.source` handle behind, garbage with a finalizer: at Lua's default pause such
    // garbage grows the heap without bound (ADR 0122).
    let mut h = Harness::new();
    let (id, _log) = start_with_probe(
        &mut h,
        "t",
        r#"dlmp.add_event_handler("player_stream_in", dlmp.root, function() end)"#,
    );
    for (n, pid) in [(1, 0), (2, 1)] {
        connect(&mut h.session, host_addr(n));
        spawn_player(&mut h.session, host_addr(n), pid);
    }
    let (live, _) = h.host.live_lua();
    h.run_in_dispatch(|host| {
        for _ in 0..40_000 {
            host.dispatch_player_stream(
                "player_stream_in",
                crate::event::PlayerStreamChange {
                    player: PlayerId(0),
                    for_player: PlayerId(1),
                    shown: true,
                },
            );
        }
    });
    let held = h.host.vm_of(id).expect("vm").used_memory();
    assert!(held < 4 * live, "{held} bytes held, {live} live");
}

#[test]
fn actor_events_and_an_actors_shot_reach_only_the_resource_that_owns_the_actor() {
    use crate::event::{ActorDamage, ActorDeath, PlayerDamage};
    let mut h = Harness::new();
    let script = r#"
            dlmp.add_event_handler("actor_damage", dlmp.resource_root, function(actor, attacker, weapon, part, amount)
                probe("damage " .. tostring(actor) .. " " .. attacker:id() .. " " .. weapon .. " " .. amount)
            end)
            dlmp.add_event_handler("actor_death", dlmp.resource_root, function(actor, killer, weapon)
                probe("death " .. tostring(actor) .. " " .. tostring(killer) .. " " .. weapon)
            end)
            dlmp.add_event_handler("player_damage", dlmp.root, function(victim, attacker, weapon, part, amount, actor)
                probe("shot " .. tostring(attacker) .. " " .. tostring(actor))
            end)
        "#;
    let (owner, owner_log) = start_with_probe(&mut h, "owner", script);
    let (_other, other_log) = start_with_probe(&mut h, "other", script);
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let params = crate::sdk::ActorParams {
        model: 28,
        variant: 1,
        pos: [5.0, 6.0, 7.0],
        heading: 0.0,
        scope: crate::sdk::WorldScope::default(),
        on_ground: false,
    };
    let actor = h.session.api().add_actor(params).expect("valid").0;
    h.host.registries.borrow_mut().owned.own(owner, actor);
    h.run_in_dispatch(|h| {
        h.dispatch_actor_damage(&ActorDamage {
            actor,
            attacker: PlayerId(0),
            weapon: 24,
            body_part: 3,
            amount: 23.5,
        });
        h.dispatch_actor_death(&ActorDeath {
            actor,
            killer: None,
            weapon: 24,
            body_part: 3,
        });
        h.dispatch_player_damage(&PlayerDamage {
            victim: PlayerId(0),
            attacker: None,
            actor: Some(actor),
            world_weapon: None,
            weapon: 24,
            body_part: 3,
            amount: 10.0,
        });
    });
    let a = format!("actor:{}", actor.0);
    assert_eq!(
        *owner_log.borrow(),
        vec![
            format!("damage {a} 0 24 23.5"),
            format!("death {a} nil 24"),
            format!("shot nil {a}"),
        ]
    );
    assert_eq!(*other_log.borrow(), vec!["shot nil nil"]);
}
