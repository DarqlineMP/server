//! Player bindings: lookups, readers, actions, messages, chat, spawn and teams.

use super::*;
use crate::test_support::Harness;

#[test]
fn player_readers_read_the_frame_from_lua() {
    use crate::protocol::{Frame, Inbound};
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_key_change", dlmp.root, function(player, key, pressed)
                probe("key " .. player:id() .. " " .. key .. " " .. tostring(pressed))
            end)
            dlmp.add_event_handler("player_state_change", dlmp.root, function(player, state, previous)
                local vx = player:velocity()
                local _, cy = player:camera_front()
                probe(string.format("state %s<-%s vx=%.0f cy=%.1f ducked=%s ground=%s keys=%s ping=%s target=%s now=%s",
                    state, previous, vx, cy, tostring(player:is_ducked()), tostring(player:is_on_ground()),
                    table.concat(player:keys(), ","), tostring(player:ping()), tostring(player:target()),
                    player:state()))
            end)
            "#,
    );
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    log.borrow_mut().clear();
    h.session.advance(Duration::from_millis(60));
    h.session.handle(
        Inbound::PlayerSync {
            seq: 100,
            frame: Frame {
                vel: [1.0, 0.0, 0.0],
                cam: [0.0, 1.0, 0.0],
                ducked: true,
                on_ground: false,
                keys: 0x0081 | 1 << 14,
                ..Default::default()
            },
        },
        host_addr(1),
    );
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    assert_eq!(
        *log.borrow(),
        vec![
            "key 0 forward true",
            "key 0 fire true",
            "key 0 handbrake true",
            "state on_foot<-pre_spawn vx=50 cy=1.0 ducked=true ground=false keys=forward,fire,handbrake ping=nil \
                 target=nil now=on_foot",
        ]
    );
    log.borrow_mut().clear();
    h.session.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 54,
            anim_group: crate::protocol::DEFAULT_DEATH_POSE.1,
            anim: crate::protocol::DEFAULT_DEATH_POSE.2,
        },
        host_addr(1),
    );
    h.session.advance(Duration::from_millis(60));
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    let log = log.borrow();
    assert_eq!(log.len(), 4, "{log:?}");
    assert_eq!(
        log[..3],
        ["key 0 forward false", "key 0 fire false", "key 0 handbrake false"],
        "the death lets the keys go"
    );
    assert!(log[3].starts_with("state dead<-on_foot"), "{log:?}");
}

#[test]
fn idle_ms_reads_the_time_since_the_players_input_changed() {
    use crate::protocol::{Frame, Inbound};
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(1500, 1, function()
                local ms = dlmp.get_player(0):idle_ms()
                probe(math.type(ms) .. " " .. ms)
            end)
            "#,
    );
    let base = h.session.now();
    // The first frame confirms the spawn, the second is measured against, the third presses a key.
    for (seq, keys) in [(1, 0), (2, 0), (3, 0x0001)] {
        h.session.advance(Duration::from_millis(250));
        h.session.handle(
            Inbound::PlayerSync {
                seq,
                frame: Frame {
                    keys,
                    ..Default::default()
                },
            },
            host_addr(1),
        );
    }
    let _sends = h.tick_timers(base + Duration::from_millis(1500));
    assert_eq!(*log.borrow(), vec!["integer 750"]);
}

#[test]
fn a_team_belongs_to_its_resource_and_a_stop_leaves_its_members_teamless() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (id, _log) = {
        h.run_in_dispatch(|h| {
            start_probed(
                h,
                "teams",
                r#"
                    function make()
                        team = assert(dlmp.create_team({ name = "Red", color = 0xE04040, friendly_fire = false }))
                        plain = assert(dlmp.create_team({ name = "Plain" }))
                        return true
                    end
                    function defaults()
                        return plain:color() == 0xFFFFFF and plain:friendly_fire() == true and team:name() == "Red"
                    end
                    function bad_spec() return (pcall(dlmp.create_team, {})) end
                    function bad_name()
                        local t, err = dlmp.create_team({ name = "" })
                        return t == nil and err ~= nil
                    end
                    function bad_handle() return (pcall(dlmp.destroy_team, dlmp.get_player(0))) end
                    function join()
                        local p = dlmp.get_player(0)
                        local no_team, no_err = p:team()
                        assert(no_team == nil and no_err == nil)
                        assert(p:set_team(team))
                        local members = team:players()
                        return p:team() == team and #members == 1 and members[1] == p
                    end
                    function leave()
                        local p = dlmp.get_player(0)
                        assert(p:set_team(nil))
                        return p:team() == nil and #team:players() == 0
                    end
                    function edit()
                        assert(team:set_name("Blue"))
                        assert(team:set_color(0x4070E0))
                        assert(team:set_friendly_fire(true))
                        assert(team:set_friendly_fire(false))
                        return team:name() == "Blue" and team:color() == 0x4070E0 and team:friendly_fire() == false
                    end
                    function bad_color()
                        local ok, err = team:set_color(0x1000000)
                        return ok == nil and err ~= nil
                    end
                    function destroy_plain()
                        local ok = dlmp.destroy_team(plain)
                        local again, err = dlmp.destroy_team(plain)
                        local name, name_err = plain:name()
                        return ok == true and again == nil and err ~= nil and name == nil and name_err ~= nil
                    end
                    "#,
            )
        })
        .0
    };
    let call = |h: &mut Harness, f: &str| -> bool {
        let code = format!("return {f}()");
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code.as_str())
                .eval::<bool>()
                .expect("eval")
        })
        .0
    };

    assert!(call(&mut h, "make"));
    assert!(call(&mut h, "defaults"));
    assert!(!call(&mut h, "bad_spec"), "no name is a Lua error");
    assert!(call(&mut h, "bad_name"), "a bad name is nil, err");
    assert!(!call(&mut h, "bad_handle"), "another family's handle is a Lua error");
    assert!(call(&mut h, "join"));
    assert!(call(&mut h, "leave"));
    assert!(call(&mut h, "edit"));
    assert!(call(&mut h, "bad_color"));
    assert!(call(&mut h, "destroy_plain"));
    assert!(call(&mut h, "join"));
    let team = h.session.api().player(PlayerId(0)).unwrap().team.expect("a member");

    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert!(h.session.api().team(team).is_none());
    assert_eq!(h.session.api().player(PlayerId(0)).unwrap().team, None);
    assert!(
        h.host
            .registries
            .borrow()
            .owned
            .every::<crate::sdk::TeamId>()
            .is_empty()
    );
}

#[test]
fn send_message_takes_a_string_or_colored_runs() {
    use crate::protocol::{CHAT_COLOR_DEFAULT, ChatSegment, Outbound};
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                probe(tostring(p:send_message({ { text = "[team] ", color = 0x60A0FF }, { text = "go" } })))
                probe(tostring(dlmp.send_message(p, { { text = "x", color = 0x1000000 } })))
                probe(tostring(pcall(p.send_message, p, 5)))
                probe(tostring(pcall(p.send_message, p, { { color = 1 } })))
            end)
            "#,
    );
    let sends = h.tick_timers(h.session.now() + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["true", "nil", "false", "false"]);
    assert_eq!(sends.len(), 1);
    match sends[0].packet {
        Outbound::ServerMessage {
            ref text,
            segment_count,
            segments,
            ..
        } => {
            assert_eq!(&text[..9], b"[team] go");
            assert_eq!(segment_count, 2);
            assert_eq!(
                segments[0],
                ChatSegment {
                    end: 7,
                    color: 0x60A0FF
                }
            );
            assert_eq!(
                segments[1],
                ChatSegment {
                    end: 9,
                    color: CHAT_COLOR_DEFAULT
                }
            );
        }
        ref other => panic!("expected ServerMessage, got {other:?}"),
    }
}

#[test]
fn dlmp_send_message_takes_a_player_a_list_or_root_and_skips_a_listed_player_who_left() {
    use crate::protocol::Outbound;
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    connect(&mut h.session, host_addr(2));
    connect(&mut h.session, host_addr(3));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local gone
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p)
                gone = p
            end)
            dlmp.set_timer(50, 1, function()
                local a, b = dlmp.get_player(0), dlmp.get_player(1)
                probe(tostring(dlmp.send_message({ b, gone, b }, "list")))
                probe(tostring(dlmp.send_message(dlmp.root, { { text = "ro", color = 0xFF0000 }, { text = "ot" } })))
                probe(tostring(dlmp.send_message(a, "one")))
                probe(select(2, dlmp.send_message(gone, "x")))
                probe(tostring((dlmp.send_message({ a }, { { text = "x", color = 0x1000000 } }))))
                probe(tostring(pcall(dlmp.send_message, dlmp.resource_root, "x")))
                probe(tostring(pcall(dlmp.send_message, { 1 }, "x")))
                probe(tostring(pcall(dlmp.send_message, 1, "x")))
                probe(tostring(pcall(dlmp.send_message, dlmp.root, 5)))
            end)
            "#,
    );
    h.session.closed(host_addr(3));
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    let sends = h.tick_timers(h.session.now() + Duration::from_millis(60));
    assert_eq!(
        *log.borrow(),
        vec![
            "true",
            "true",
            "true",
            "no such player id 4294967295",
            "nil",
            "false",
            "false",
            "false",
            "false"
        ]
    );
    let lines_to = |a: SocketAddr| {
        sends
            .iter()
            .filter(|s| s.to == vec![a])
            .filter_map(|s| match s.packet {
                Outbound::ServerMessage { ref text, .. } => {
                    Some(String::from_utf8_lossy(&text[..]).trim_end_matches('\0').to_string())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(lines_to(host_addr(1)), vec!["root", "one"]);
    assert_eq!(
        lines_to(host_addr(2)),
        vec!["list", "root"],
        "one line for a player listed twice"
    );
    assert!(lines_to(host_addr(3)).is_empty());
}

#[test]
fn send_chat_takes_a_player_list_or_root_and_rejects_anything_else() {
    use crate::protocol::Outbound;
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    connect(&mut h.session, host_addr(2));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local a, b = dlmp.get_player(0), dlmp.get_player(1)
                probe(tostring(a:send_chat({ b }, "to b")))
                probe(tostring(dlmp.send_chat(a, dlmp.root, "to all")))
                probe(select(2, a:send_chat({ b }, " \n ")))
                probe(tostring(pcall(a.send_chat, a, b, "x")))
                probe(tostring(pcall(a.send_chat, a, { 1 }, "x")))
                probe(tostring(pcall(a.send_chat, a, dlmp.resource_root, "x")))
                probe(tostring(pcall(dlmp.send_chat, 1, dlmp.root, "x")))
            end)
            "#,
    );
    let sends = h.tick_timers(h.session.now() + Duration::from_millis(60));
    assert_eq!(
        *log.borrow(),
        vec!["true", "true", "chat line is empty", "false", "false", "false", "false"]
    );
    let chat_to = |a: SocketAddr| {
        sends
            .iter()
            .filter(|s| s.to == vec![a] && matches!(s.packet, Outbound::ChatMessage { id: 0, .. }))
            .count()
    };
    assert_eq!(chat_to(host_addr(1)), 1, "root only");
    assert_eq!(chat_to(host_addr(2)), 2, "the list and root");
}

// A read that depends on what the player is shown runs the deferred pass first: after its own world change, the player
// aims at nobody in the world it left.
#[test]
fn the_aim_target_is_read_after_a_world_change_in_the_same_callback() {
    use crate::protocol::{Frame, Inbound};
    let mut h = Harness::new();
    let mut tokens = Vec::new();
    for (n, id) in [(1, 0), (2, 1)] {
        let token = connect(&mut h.session, host_addr(n)).token;
        spawn_player(&mut h.session, host_addr(n), id);
        tokens.push(token);
    }
    let at = h.session.api().spawn_point().pos;
    let frame = |pos: [f32; 3], aim_target: u16| Frame {
        pos,
        cam: [1.0, 0.0, 0.0],
        on_ground: true,
        hp: 100.0,
        alive: true,
        aim_target,
        ..Default::default()
    };
    h.session.advance(Duration::from_millis(60));
    h.session.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: frame([at[0] + 4.0, at[1], at[2]], crate::protocol::NO_AIM_TARGET),
        },
        host_addr(2),
    );
    h.session.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: frame(at, 1),
        },
        host_addr(1),
    );
    assert_eq!(h.session.api().player_aim_target(PlayerId(0)), Some(PlayerId(1)));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local sp = dlmp.get_player(0)
                assert(sp:set_virtual_world(7))
                probe("target " .. tostring(sp:target()))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["target nil"]);
}

#[test]
fn partial_spawn_position_is_a_lua_error() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                local ok = pcall(dlmp.spawn_player, p, { skin = 9, y = 1.0, z = 2.0 })
                probe("partial " .. tostring(ok))
                local ok2 = pcall(dlmp.spawn_player, p, { skin = 9, heading = 90.0 })
                probe("heading-only " .. tostring(ok2))
                probe("full " .. tostring(dlmp.spawn_player(p, { skin = 9, x = 1.0, y = 2.0, z = 3.0 })))
            end)
            "#,
    );
    let base = h.session.now();
    let _ = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["partial false", "heading-only false", "full true"]);
}

#[test]
fn lookups_reads_and_send_message_flow_through_the_facade() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local players = dlmp.players()
                probe("count " .. #players)
                local p = dlmp.get_player(0)
                probe("p " .. tostring(p ~= nil))
                probe("eq " .. tostring(p == players[1]))
                probe("name " .. p:name())
                probe("spawned " .. tostring(p:is_spawned()))
                probe("alive " .. tostring(p:is_alive()))
                local x, y, z = p:position()
                probe("pos " .. type(x) .. type(y) .. type(z))
                probe("missing " .. tostring(dlmp.get_player(9)))
                probe("msg1 " .. tostring(p:send_message("hello from lua")))
                probe("msg2 " .. tostring(dlmp.send_message(p, "flat hello")))
                -- PreSpawn subject: the animation gate rejects (no ped exists anywhere).
                local ok, err = dlmp.apply_animation(p, { lib = "DANCING", name = "DAN_Down_A" })
                probe("anim " .. tostring(ok) .. "/" .. tostring(err ~= nil))
            end)
            "#,
    );

    let base = h.session.now();
    let sends = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(
        *log.borrow(),
        vec![
            "count 1",
            "p true",
            "eq true",
            "name p127.0.0.1:5555",
            "spawned false",
            // A fresh connect is alive by default server-side (death flips it).
            "alive true",
            "pos numbernumbernumber",
            "missing nil",
            "msg1 true",
            "msg2 true",
            "anim nil/true"
        ]
    );
    let messages = sends
        .iter()
        .filter(|s| matches!(s.packet, Outbound::ServerMessage { .. }))
        .count();
    assert_eq!(messages, 2, "both message paths delivered a ServerMessage send");

    // The dispatch context is fully torn down: sends were drained and the
    // facade pointer is gone.
    let leftovers = h.tick_timers(base + Duration::from_millis(200));
    assert!(leftovers.is_empty());
}

#[test]
fn find_player_takes_an_id_a_whole_name_or_the_part_of_one_name() {
    use crate::test_support::{connect_as, name_field};
    let mut h = Harness::new();
    for (n, name) in [(1, "John_Doe"), (2, "Johnny"), (3, "Bob"), (4, "1234"), (5, "Bobby")] {
        connect_as(&mut h.session, host_addr(n), name_field(name));
    }
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local function find(text)
                local player, err = dlmp.find_player(text)
                probe(string.format("[%s] %s", tostring(text), player and player:name() or err))
            end
            dlmp.set_timer(50, 1, function()
                for _, text in ipairs({ "2", 2, "1", "1234", "3", "john doe", "john_d", "JOHNNY", "bob", "doe", "BBY",
                    "bo", "john", "nobody", "  ", -1 }) do
                    find(text)
                end
                find(nil)
                probe("[1.5] raises " .. tostring(not pcall(dlmp.find_player, 1.5)))
            end)
            dlmp.set_timer(150, 1, function()
                for _, text in ipairs({ "4", "bobby", "bo" }) do
                    find(text)
                end
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    h.session.closed(host_addr(5));
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    h.tick_timers(base + Duration::from_millis(160));
    assert_eq!(
        *log.borrow(),
        vec![
            "[2] Bob",
            "[2] Bob",
            "[1] Johnny",
            "[1234] no such player id 1234",
            "[3] 1234",
            "[john doe] John_Doe",
            "[john_d] John_Doe",
            "[JOHNNY] Johnny",
            "[bob] Bob",
            "[doe] John_Doe",
            "[BBY] Bobby",
            "[bo] 'bo' matches 2 players: Bob (2), Bobby (4)",
            "[john] 'john' matches 2 players: John_Doe (0), Johnny (1)",
            "[nobody] no player name matches 'nobody'",
            "[  ] no player id or name given",
            "[-1] no such player id -1",
            "[nil] no player id or name given",
            "[1.5] raises true",
            "[4] no such player id 4",
            "[bobby] no player name matches 'bobby'",
            "[bo] Bob",
        ]
    );
}

#[test]
fn find_player_names_the_first_candidates_of_many_and_counts_the_rest() {
    use crate::test_support::{connect_as, name_field};
    let mut h = Harness::new();
    for n in 1..=7 {
        connect_as(&mut h.session, host_addr(n), name_field(&format!("Racer{n}")));
    }
    let err = h.session.api().find_player("racer").expect_err("ambiguous");
    assert_eq!(
        err.to_string(),
        "'racer' matches 7 players: Racer1 (0), Racer2 (1), Racer3 (2), Racer4 (3), Racer5 (4) and 2 more"
    );
}

#[test]
fn player_actions_map_success_and_api_errors() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                assert(dlmp.give_weapon(p, 24, 100, true) == true)
                local ok, err = dlmp.give_weapon(p, 9999, 1)
                assert(ok == nil and err ~= nil)
                assert(dlmp.set_money(p, 5000) == true)
                assert(dlmp.give_money(p, -500) == true)
                local ok2, err2 = dlmp.set_wanted(p, 9)
                assert(ok2 == nil and err2 ~= nil)
                assert(dlmp.teleport(p, { x = 100.0, y = 200.0, z = 10.0, heading = 90.0 }) == true)
                local ok3, err3 = dlmp.set_time(p, 25, 0)
                assert(ok3 == nil and err3 ~= nil)
                assert(dlmp.set_walking_style(p, 0) == true)
                assert(dlmp.set_fighting_style(p, 5) == true)
                local ok6, err6 = dlmp.set_fighting_style(p, 8) -- a melee-weapon combo set, not a style
                assert(ok6 == nil and err6 ~= nil)
                -- Spawned + alive (a fresh connect is alive by default): the full
                -- animation path works, including progress/speed on the stored state.
                assert(dlmp.apply_animation(p, { lib = "DANCING", name = "DAN_Down_A" }) == true)
                assert(dlmp.set_animation_progress(p, 0.5) == true)
                assert(dlmp.set_animation_speed(p, 2.0) == true)
                assert(dlmp.clear_animations(p) == true)
                local ok4, err4 = dlmp.set_animation_progress(p, 0.5)
                assert(ok4 == nil and err4 ~= nil) -- nothing playing anymore
                -- Already spawned: the PreSpawn seam rejects a re-spawn.
                local ok5, err5 = dlmp.spawn_player(p, { skin = 9 })
                assert(ok5 == nil and err5 ~= nil)
                probe("done")
            end)
            "#,
    );

    let base = h.session.now();
    let _sends = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["done"]);
    // Rust-side readback: the money mutations really landed on the facade store.
    assert_eq!(h.session.api().player(PlayerId(0)).expect("player").money, 4500);
    assert_eq!(h.session.api().player(PlayerId(0)).expect("player").fighting_style, 5);
}

#[test]
fn damage_proof_is_set_per_class_and_read_back() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                assert(p:is_damage_proof("players") == false)
                assert(p:set_damage_proof("players", true) == true)
                assert(p:is_damage_proof("players") and not p:is_damage_proof("all"))
                assert(dlmp.set_damage_proof(p, "environment", true) == true)
                assert(p:is_damage_proof("all"))
                assert(p:set_damage_proof("all", false) == true)
                assert(not p:is_damage_proof("players") and not p:is_damage_proof("environment"))
                local ok = pcall(p.set_damage_proof, p, "bullets", true)
                assert(not ok, "an unknown class raises")
                probe("done")
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["done"]);
    assert_eq!(h.session.api().player(PlayerId(0)).expect("player").damage_proof, 0);
}

#[test]
fn a_ghost_mode_is_set_for_everyone_or_a_group_and_read_back() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                assert(p:ghost() == false)
                assert(p:set_ghost(true) == true)
                assert(p:ghost() == true)
                assert(dlmp.set_ghost(p, 12) == true)
                assert(p:ghost() == 12)
                local ok, err = p:set_ghost(0)
                assert(ok == nil and err:find("ghost group 0 out of range", 1, true), err)
                for _, wrong in ipairs({ "race", "12", -1, 1.5, {} }) do
                    assert(not pcall(p.set_ghost, p, wrong), "a wrong value raises")
                end
                assert(not pcall(p.set_ghost, p), "nil raises")
                assert(p:ghost() == 12)
                assert(p:set_ghost(false) == true)
                assert(p:ghost() == false)
                probe("done")
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["done"]);
}

#[test]
fn controls_are_disabled_one_by_one_and_read_back() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                assert(p:is_control_enabled("fire") and p:is_control_enabled("all"))
                assert(p:set_control_enabled("fire", false) == true)
                assert(not p:is_control_enabled("fire") and p:is_control_enabled("aim"))
                assert(not p:is_control_enabled("all"))
                assert(dlmp.set_control_enabled(p, "enter_exit", false) == true)
                assert(not p:is_control_enabled("enter_exit"))
                assert(p:set_control_enabled("all", false) == true)
                assert(not p:is_control_enabled("vehicle_fire"))
                assert(p:set_control_enabled("fire", true) == true)
                assert(p:is_control_enabled("fire") and not p:is_control_enabled("sprint"))
                local ok = pcall(p.set_control_enabled, p, "walk", false)
                assert(not ok, "an unknown control raises")
                probe("done")
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["done"]);
    assert_eq!(
        h.session.api().player(PlayerId(0)).expect("player").disabled_controls,
        crate::protocol::CONTROLS_ALL & !crate::protocol::CONTROL_FIRE
    );
}

#[test]
fn player_state_readers_and_kick() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    connect(&mut h.session, host_addr(2)); // id 1, kicked below
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                assert(p:set_wanted(3) == true)
                assert(p:set_fighting_style(16) == true)
                assert(dlmp.set_virtual_world(p, 4) == true)
                assert(dlmp.teleport(p, { x = 1.0, y = 2.0, z = 3.0, interior = 5 }) == true)
                local model, variant = p:skin()
                probe(string.format("%d %d %d %d %d %d %d %g", model, variant, p:wanted(), p:virtual_world(),
                    p:interior(), p:walking_style(), p:fighting_style(), p:heading()))
                assert(dlmp.get_player(1):kick("bye") == true)
                probe(tostring(dlmp.get_player(1)))
                local ok, err = dlmp.kick_player(p, string.rep("x", 1000))
                assert(ok == nil and err ~= nil)
            end)
            "#,
    );
    let base = h.session.now();
    let sends = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["9 1 3 4 5 0 16 0", "nil"]);
    assert!(
        sends
            .iter()
            .any(|s| s.to == vec![host_addr(2)] && matches!(s.packet, Outbound::KickNotify { .. })),
        "the kicked player is told why"
    );
}

#[test]
fn set_spawn_point_binding_overrides_the_policy() {
    let mut h = Harness::new();
    let script = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                assert(dlmp.set_spawn_point({ x = 111.0, y = 222.0, z = 33.0, heading = 180.0, interior = 4 }) == true)
                local ok, err = dlmp.set_spawn_point({ x = 1.0, y = 2.0, z = 3.0, interior = 256 })
                assert(ok == nil and err:find("interior 256"), err)
            end)
        "#;
    let (result, _sends) =
        h.run_in_dispatch(|h| h.start_resource("t", vec![("server.lua".into(), script.into())], |_| {}));
    result.expect("start");
    let sp = h.session.api().spawn_point();
    assert_eq!(sp.pos, [111.0, 222.0, 33.0]);
    assert_eq!(sp.heading, 180.0);
    assert_eq!(sp.interior, 4, "a rejected point keeps the last one");
}

#[test]
fn clothes_bindings_wear_remove_and_read_by_slot_name() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                assert(p:clothes().torso == "vest")
                assert(p:wear_clothes("tshirtwhite") == true)
                assert(p:wear_clothes("cowboy") == true)
                local ok, err = p:wear_clothes("no_such_look")
                assert(ok == nil and err:find("no clothing item"), err)
                local ok2, err2 = p:remove_clothes("feet")
                assert(ok2 == nil and err2:find("no body slot"), err2)
                local c = p:clothes()
                probe(c.torso .. " " .. c.hat .. " " .. c.shoes)
                assert(p:remove_clothes("hat") == true)
                assert(p:remove_clothes("torso") == true)
                c = p:clothes()
                probe(tostring(c.hat) .. " " .. c.torso)
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["tshirtwhite cowboy sneakerbincblk", "nil vest"]);
}

#[test]
fn texture_bindings_set_take_off_and_read_an_entity_s_textures() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (image, file) = crate::resource_models::images::test_image(7);
    let images = crate::resource_models::DeclaredImage {
        name: "red".to_string(),
        image,
    };
    let parts = crate::client_files::DeclaredParts {
        images: vec![images],
        image_files: vec![file],
        ..Default::default()
    };
    let run = crate::client_files::ClientResource::with_parts("t", 1, Vec::new(), parts).unwrap();
    h.session
        .api()
        .add_client_resource(std::sync::Arc::new(run))
        .expect("fits");
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                assert(p:set_texture("bfori_clothes", "red") == true)
                local ok, err = p:set_texture("bfori_clothes", "blue")
                assert(ok == nil and err:find("no image or screen of that name"), err)
                local ok2, err2 = p:set_texture("paintjob", "red")
                assert(ok2 == nil and err2:find("only a vehicle"), err2)
                probe(p:textures().bfori_clothes)
                assert(p:set_texture("bfori_clothes", nil) == true)
                probe(tostring(next(p:textures())))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["t.red", "nil"]);
}

#[test]
fn animation_bindings_replace_restore_and_list_a_player_s_clips() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let block = crate::resource_animations::DeclaredBlock {
        name: "walks".to_string(),
        bytes: vec![7; 16],
        clips: vec!["strut".to_string()],
    };
    let parts = crate::client_files::DeclaredParts {
        animations: vec![block],
        ..Default::default()
    };
    let run = crate::client_files::ClientResource::with_parts("t", 1, Vec::new(), parts).unwrap();
    h.session
        .api()
        .add_client_resource(std::sync::Arc::new(run))
        .expect("fits");
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                assert(p:replace_animation("ped", "walk_civi", "t.walks/strut") == true)
                local ok, err = p:replace_animation("ped", "walk_civi", "t.walks/none")
                assert(ok == nil and err:find("no clip of that name"), err)
                local ok2, err2 = p:restore_animation("ped")
                assert(ok2 == nil and err2:find("a block and a clip"), err2)
                probe(p:replaced_animations()["ped/walk_civi"])
                assert(p:restore_animation() == true)
                probe(tostring(next(p:replaced_animations())))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["t.walks/strut", "nil"]);
}

#[test]
fn the_carrier_reads_the_vehicle_a_player_stands_on_and_nil_off_it() {
    use crate::protocol::{Carrier, CarrierKind, Frame, Inbound};
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let at = h.session.api().spawn_point().pos;
    let (vehicle, _) = h
        .session
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos: at,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("vehicle");
    // Another player at the wheel: a player rides no vehicle it moves itself without a driver.
    connect(&mut h.session, host_addr(2));
    spawn_player(&mut h.session, host_addr(2), 1);
    h.session
        .api()
        .put_player_in_vehicle(PlayerId(1), vehicle, 0)
        .expect("driver");
    h.session.tick();
    // At heading 0 the vehicle's axes are the world's: the roof spot is its position plus the offset.
    let roof = [0.5, -1.0, 1.25];
    let frame = |carrier: Option<Carrier>| Frame {
        pos: [at[0] + roof[0], at[1] + roof[1], at[2] + roof[2]],
        on_ground: true,
        hp: 100.0,
        alive: true,
        carrier,
        ..Default::default()
    };
    let on_roof = Carrier {
        kind: CarrierKind::Vehicle { carriage: 0 },
        id: vehicle.0,
        offset: roof,
    };
    h.session.advance(Duration::from_millis(60));
    h.session.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: frame(Some(on_roof)),
        },
        host_addr(1),
    );
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local function read()
                local carrier, x, y, z, carriage = dlmp.get_player(0):carrier()
                if carrier == nil then
                    probe("none " .. tostring(x))
                else
                    probe(string.format("vehicle %d %.2f %.2f %.2f %d", carrier:id(), x, y, z, carriage))
                end
            end
            dlmp.set_timer(50, 1, read)
            dlmp.set_timer(150, 1, read)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    h.session.advance(Duration::from_millis(60));
    h.session.handle(
        Inbound::PlayerSync {
            seq: 2,
            frame: frame(None),
        },
        host_addr(1),
    );
    h.tick_timers(base + Duration::from_millis(160));
    assert_eq!(
        *log.borrow(),
        vec![
            format!("vehicle {} 0.50 -1.00 1.25 0", vehicle.0),
            "none nil".to_string()
        ]
    );
}
