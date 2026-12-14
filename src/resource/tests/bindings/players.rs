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
