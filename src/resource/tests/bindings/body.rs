//! Body bindings: physics, readers and sounds.

use super::*;
use crate::test_support::Harness;

#[test]
fn body_physics_actions_and_readers() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                assert(p:set_velocity(0, 5, 10) == true)
                local ok, err = dlmp.set_velocity(p, 0, 0, 1000)
                assert(ok == nil and err ~= nil)
                assert(p:set_gravity(0.004) == true)
                local ok2, err2 = dlmp.set_gravity(p, 1)
                assert(ok2 == nil and err2 ~= nil)
                assert(dlmp.set_drunk_level(p, 120) == true)
                assert(p:set_stat("stamina", 300) == true)
                assert(dlmp.set_stat(p, "lung_capacity", 0) == true)
                local ok3, err3 = p:set_stat("stamina", 1001)
                assert(ok3 == nil and err3 ~= nil)
                assert(not pcall(p.set_stat, p, "fat", 1), "an unknown stat is a Lua error")
                assert(p:set_world_bounds(-10, -20, 30, 40) == true)
                local ok4, err4 = dlmp.set_world_bounds(p, 10, 0, 0, 10)
                assert(ok4 == nil and err4 ~= nil)
                local x0, y0, x1, y1 = p:world_bounds()
                probe(string.format("%g %d %d %d %g %g %g %g", p:gravity(), p:drunk_level(), p:stat("stamina"),
                    p:stat("lung_capacity"), x0, y0, x1, y1))
                assert(dlmp.clear_world_bounds(p) == true)
                assert(p:world_bounds() == nil)
                assert(p:set_gravity() == true)
                probe(string.format("%g", p:gravity()))
            end)
            "#,
    );

    let base = h.session.now();
    let _sends = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["0.004 120 300 0 -10 -20 30 40", "0.008"]);
}

#[test]
fn sounds_and_audio_streams_go_to_the_player_alone() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    connect(&mut h.session, host_addr(2));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                assert(p:play_sound(1057) == true)
                assert(dlmp.play_sound(p, 1130, 10, 20, 30) == true)
                local ok, err = p:play_sound(1000)
                assert(ok == nil and err:find("1000"))
                local ok2, err2 = p:play_sound(1057, 1e9, 0, 0)
                assert(ok2 == nil and err2 ~= nil)
                assert(not pcall(p.play_sound, p, 1057, 1, 2), "a position takes all three")
                assert(p:play_sound(1130, p) == true)
                local ok6, err6 = p:play_sound(1057, p)
                assert(ok6 == nil and err6:find("entity"))
                assert(not pcall(p.play_sound, p, 1130, p, 1, 2), "an entity takes no y or z")

                assert(p:play_audio_stream("https://radio.example.com/live.mp3") == true)
                assert(dlmp.play_audio_stream(p, "http://93.184.216.34:8000/a",
                    { volume = 0.25, x = 1, y = 2, z = 3 }) == true)
                assert(p:play_audio_stream("https://radio.example.com/b",
                    { x = 1, y = 2, z = 3, distance = 120 }) == true)
                for _, url in ipairs({ "file:///C:/a.mp3", "http://192.168.0.1/a.mp3", "http://localhost/a.mp3" }) do
                    local ok3, err3 = p:play_audio_stream(url)
                    assert(ok3 == nil and err3:find("url"), url)
                end
                local ok4, err4 = p:play_audio_stream("https://radio.example.com/b", { volume = 2 })
                assert(ok4 == nil and err4:find("volume"))
                local ok5, err5 = p:play_audio_stream("https://radio.example.com/b",
                    { x = 1, y = 2, z = 3, distance = 0 })
                assert(ok5 == nil and err5:find("distance"))
                assert(not pcall(p.play_audio_stream, p, "https://radio.example.com/b", { distance = 10 }))
                assert(dlmp.stop_audio_stream(p) == true)
                probe("done")
            end)
            "#,
    );

    let base = h.session.now();
    let sends = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["done"]);
    assert!(sends.iter().all(|s| s.to == vec![host_addr(1)]), "only its own client");
    let audio: Vec<String> = sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::PlaySound {
                sound,
                pos,
                attach_kind,
                attach_id,
                ..
            } => Some(format!("sound {sound} {pos:?} {attach_kind}:{attach_id}")),
            Outbound::AudioStreamPlay {
                volume,
                at,
                source: crate::protocol::AudioSource::Url(url),
                ..
            } => Some(format!(
                "stream {} {volume} {at:?}",
                crate::protocol::padded_text(&url[..]).expect("a url")
            )),
            Outbound::AudioStreamStop { .. } => Some("stop".into()),
            _ => None,
        })
        .collect();
    assert_eq!(
        audio,
        [
            "sound 1057 None 0:0",
            "sound 1130 Some([10.0, 20.0, 30.0]) 0:0",
            "sound 1130 None 1:0",
            "stream https://radio.example.com/live.mp3 1 None",
            "stream http://93.184.216.34:8000/a 0.25 Some(([1.0, 2.0, 3.0], 50.0))",
            "stream https://radio.example.com/b 1 Some(([1.0, 2.0, 3.0], 120.0))",
            "stop",
        ]
    );
}

#[test]
fn an_audio_file_of_the_calling_resource_plays_in_place_of_a_url() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (id, _sends) = h.run_in_dispatch(|host| {
        host.start_resource_with_files(
            "menu",
            vec![("server.lua".into(), String::new())],
            vec![
                ("index.html".into(), b"<html></html>".to_vec()),
                ("music/theme.mp3".into(), vec![0xFF; 64]),
            ],
            |_| {},
        )
        .expect("a resource with an audio file starts")
    });
    let generation = h.host.client_store().read().unwrap()["menu"].generation;
    let (result, sends) = h.run_in_dispatch(|host| {
        host.vm_of(id)
            .expect("vm")
            .load(
                r#"
                local p = dlmp.get_player(0)
                assert(p:play_audio_stream("music/theme.mp3", { volume = 0.5 }) == true)
                local ok, err = p:play_audio_stream("music/none.mp3")
                assert(ok == nil and err:find("file"), err)
                local ok2, err2 = dlmp.play_audio_stream(p, "index.html")
                assert(ok2 == nil and err2:find("file"), err2)
                local s = assert(dlmp.create_sound({ file = "music/theme.mp3", attach_to = p }))
                assert(s:file() == "music/theme.mp3" and s:url() == nil)
                local u = assert(dlmp.create_sound({ url = "https://radio.example.com/a.mp3", x = 0, y = 0, z = 3 }))
                assert(u:url() == "https://radio.example.com/a.mp3" and u:file() == nil)
                local ok3, err3 = dlmp.create_sound({ file = "music/none.mp3", attach_to = p })
                assert(ok3 == nil and err3:find("file"), err3)
                assert(not pcall(dlmp.create_sound, { url = "https://radio.example.com/a.mp3",
                    file = "music/theme.mp3", attach_to = p }), "one source")
                assert(not pcall(dlmp.create_sound, { attach_to = p }), "a source")
                return "done"
                "#,
            )
            .eval::<String>()
            .expect("eval")
    });
    assert_eq!(result, "done");
    let plays: Vec<_> = sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::AudioStreamPlay { source, volume, .. } => Some((source.clone(), *volume)),
            _ => None,
        })
        .collect();
    let theme = crate::protocol::AudioSource::file("menu", generation, "music/theme.mp3").unwrap();
    assert_eq!(plays, [(theme, 0.5)]);
}

#[test]
fn a_resource_plays_no_audio_file_of_another() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    h.run_in_dispatch(|host| {
        host.start_resource_with_files(
            "menu",
            vec![("server.lua".into(), String::new())],
            vec![("music/theme.mp3".into(), vec![0xFF; 64])],
            |_| {},
        )
        .expect("starts")
    });
    let (_id, log) = start_with_probe(
        &mut h,
        "other",
        r#"
            dlmp.set_timer(50, 1, function()
                local ok, err = dlmp.get_player(0):play_audio_stream("music/theme.mp3")
                probe(tostring(ok) .. " " .. tostring(err ~= nil))
            end)
        "#,
    );
    let base = h.session.now();
    let _sends = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["nil true"]);
}
