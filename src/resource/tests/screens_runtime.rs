//! Screens (ADR 0108): declared in the manifest, checked at start, announced after the manifest with numbers among the
//! images, shown by textures of game models and of entities, the latest snapshots of pages sent to every client and the
//! cameras to the clients of their scope.

use std::path::PathBuf;

use super::super::ResourceId;
use crate::protocol::{
    ENTITY_OBJECT, Inbound, Outbound, RESOURCE_SCREEN_ENTRY_LEN, SCREEN_CAMERA, SCREEN_PAGE, TEXTURE_SCREEN,
    padded_text, resource_texture_entries,
};
use crate::roster::screens::SCREEN_QUEUE_RESERVE;
use crate::session::Send;
use crate::test_support::{Harness, addr, connect, deliver_departures, hello_of, join, nm_at};

// The sends of a newcomer's handshake at `a`: what it gets of the running resources.
fn newcomer(h: &mut Harness, a: std::net::SocketAddr) -> Vec<Send> {
    deliver_departures(&mut h.session);
    h.session.client_hello(&hello_of(nm_at(a)), a)
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&vec![128; (w * h * 4) as usize]).unwrap();
    writer.finish().unwrap();
    out
}

// Tests run at once: each takes a folder of its own by `tag`.
fn fixture(tag: &str, name: &str, manifest: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("dlmp_screens_{}_{tag}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("ui")).expect("fixture");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n{manifest}"),
    )
    .expect("fixture");
    std::fs::write(dir.join("s.lua"), "").expect("fixture");
    std::fs::write(dir.join("ui/board.html"), b"<html></html>").expect("fixture");
    std::fs::write(dir.join("ui/board.js"), b"1").expect("fixture");
    std::fs::write(dir.join("livery.png"), png(4, 4)).expect("fixture");
    dir
}

const BOARD: &str = r#"
[client]
files = ["ui/"]

[screens.board]
page = "ui/board.html"
width = 512
height = 256
"#;

const CAMERA: &str = r#"
[screens.lobby]
camera = true
width = 256
height = 128
"#;

fn start(h: &mut Harness, tag: &str, manifest: &str) -> (ResourceId, Vec<Send>) {
    let dir = fixture(tag, "arena", manifest);
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    (id.expect("starts"), sends)
}

fn eval(h: &mut Harness, id: ResourceId, code: &str) -> (String, Vec<Send>) {
    h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
}

// The screens ResourceScreens announced among `sends`: (number, width, height, page), no page for a camera.
fn screens_announced(sends: &[Send]) -> Vec<(u16, u16, u16, Option<String>)> {
    sends
        .iter()
        .flat_map(|s| match &s.packet {
            Outbound::ResourceScreens { count, entries, .. } => entries
                [..usize::from(*count) * RESOURCE_SCREEN_ENTRY_LEN]
                .chunks(RESOURCE_SCREEN_ENTRY_LEN)
                .map(|e| {
                    let page = match e[6] {
                        SCREEN_PAGE => Some(padded_text(&e[7..]).expect("a page").to_string()),
                        SCREEN_CAMERA => None,
                        other => panic!("source {other}"),
                    };
                    (
                        u16::from_le_bytes([e[0], e[1]]),
                        u16::from_le_bytes([e[2], e[3]]),
                        u16::from_le_bytes([e[4], e[5]]),
                        page,
                    )
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

// The cameras of `sends`: (to, screen, the position of a placed camera, none for one taken back).
fn cameras(sends: &[Send]) -> Vec<(std::net::SocketAddr, u16, Option<[f32; 3]>)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::ScreenCamera {
                screen, active, pos, ..
            } => Some((s.to[0], screen, active.then_some(pos))),
            _ => None,
        })
        .collect()
}

// The whole snapshots of `sends` by recipient: (to, screen, topic, json), each snapshot's parts joined.
fn snapshots(sends: &[Send]) -> Vec<(std::net::SocketAddr, u16, String, String)> {
    let mut out: Vec<(std::net::SocketAddr, u16, String, String)> = Vec::new();
    for s in sends {
        if let Outbound::ScreenData {
            screen,
            topic,
            part,
            len,
            data,
            ..
        } = &s.packet
        {
            let text = std::str::from_utf8(&data[..usize::from(*len)])
                .expect("utf-8")
                .to_string();
            let topic = padded_text(topic).expect("a topic").to_string();
            if *part == 0 {
                out.push((s.to[0], *screen, topic, text));
            } else {
                out.last_mut().expect("the first part").3.push_str(&text);
            }
        }
    }
    out
}

#[test]
fn a_screen_reaches_clients_right_after_the_manifest_with_a_number_of_its_own() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let manifest = format!("{BOARD}\n[images.police]\nfile = \"livery.png\"\n");
    let (_, sends) = start(&mut h, "announce", &manifest);
    let at = |pred: fn(&Outbound) -> bool| sends.iter().position(|s| pred(&s.packet)).expect("sent");
    let files = at(|p| matches!(p, Outbound::ResourceFiles { .. }));
    let screens = at(|p| matches!(p, Outbound::ResourceScreens { .. }));
    let images = at(|p| matches!(p, Outbound::ResourceImages { .. }));
    assert!(files < screens && screens < images, "the screens follow the manifest");
    let announced = screens_announced(&sends);
    assert_eq!(announced.len(), 1);
    let (number, width, height, page) = &announced[0];
    assert_eq!((*width, *height, page.as_deref()), (512, 256, Some("ui/board.html")));
    assert_ne!(*number, 0);
    let image = sends
        .iter()
        .find_map(|s| match &s.packet {
            Outbound::ResourceImages { entries, .. } => Some(u16::from_le_bytes([entries[0], entries[1]])),
            _ => None,
        })
        .expect("an image");
    assert_ne!(image, *number, "a screen and an image hold different numbers");

    // A newcomer gets the screens as well.
    let sends = newcomer(&mut h, addr(2));
    assert_eq!(screens_announced(&sends), announced);
}

#[test]
fn a_screen_that_breaks_the_rules_refuses_the_start() {
    let screen = |body: &str| format!("[client]\nfiles = [\"ui/\"]\n\n[screens.board]\n{body}\n");
    let cases = [
        (
            "upper",
            "[client]\nfiles = [\"ui/\"]\n[screens.Board]\npage = \"ui/board.html\"\nwidth = 8\nheight = 8\n"
                .to_string(),
            "screen 'Board' needs a name of [a-z0-9_-]",
        ),
        (
            "script",
            screen("page = \"ui/board.js\"\nwidth = 8\nheight = 8"),
            "page 'ui/board.js' must be an .html client file",
        ),
        (
            "missing",
            screen("page = \"ui/none.html\"\nwidth = 8\nheight = 8"),
            "page 'ui/none.html' is not one of the resource's client files",
        ),
        (
            "nofiles",
            "[screens.board]\npage = \"ui/board.html\"\nwidth = 8\nheight = 8\n".to_string(),
            "page 'ui/board.html' is not one of the resource's client files",
        ),
        (
            "zero",
            screen("page = \"ui/board.html\"\nwidth = 0\nheight = 8"),
            "width 0 must be 1..1024 pixels",
        ),
        (
            "tall",
            screen("page = \"ui/board.html\"\nwidth = 8\nheight = 1025"),
            "height 1025 must be 1..1024 pixels",
        ),
        (
            "camera",
            screen("page = \"ui/board.html\"\nwidth = 8\nheight = 8\ncamera = true"),
            "screen 'board' needs either a page or camera = true",
        ),
        (
            "nosource",
            screen("width = 8\nheight = 8"),
            "screen 'board' needs either a page or camera = true",
        ),
        (
            "nocamera",
            screen("camera = false\nwidth = 8\nheight = 8"),
            "screen 'board' needs either a page or camera = true",
        ),
        (
            "shared",
            format!(
                "{}[images.board]\nfile = \"livery.png\"\n",
                screen("page = \"ui/board.html\"\nwidth = 8\nheight = 8")
            ),
            "screen 'board' has the name of an image of the resource",
        ),
        (
            "both",
            format!(
                "{}[textures.tv]\nmodel = 1225\ntexture = \"redallu\"\nimage = \"livery.png\"\nscreen = \"board\"\n",
                screen("page = \"ui/board.html\"\nwidth = 8\nheight = 8")
            ),
            "texture 'tv' needs either an image or a screen",
        ),
        (
            "neither",
            "[textures.tv]\nmodel = 1225\ntexture = \"redallu\"\n".to_string(),
            "texture 'tv' needs either an image or a screen",
        ),
        (
            "unknown",
            "[textures.tv]\nmodel = 1225\ntexture = \"redallu\"\nscreen = \"board\"\n".to_string(),
            "texture 'tv': 'board' is no screen of the resource's [screens]",
        ),
    ];
    for (name, manifest, expected) in cases {
        let mut h = Harness::new();
        let dir = fixture(name, name, &manifest);
        let err = h
            .run_in_dispatch(|h| h.start_resource_from_dir(&dir))
            .0
            .expect_err(name)
            .to_string();
        assert!(err.contains(expected), "{name}: {err}");
    }
}

#[test]
fn a_texture_of_a_game_model_names_its_screen() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let manifest = format!("{BOARD}\n[textures.tv]\nmodel = 1225\ntexture = \"redallu\"\nscreen = \"board\"\n");
    let (_, sends) = start(&mut h, "texture", &manifest);
    let entries = sends
        .iter()
        .find_map(|s| match &s.packet {
            Outbound::ResourceTextures { count, entries, .. } => resource_texture_entries(*count, &entries[..]),
            _ => None,
        })
        .expect("textures");
    assert_eq!(entries, vec![(1225, TEXTURE_SCREEN, "redallu".to_string())]);
}

#[test]
fn every_client_gets_the_latest_snapshot_of_each_topic_once() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    connect(&mut h.session, addr(2));
    let (id, sends) = start(&mut h, "latest", BOARD);
    let number = screens_announced(&sends)[0].0;

    let (out, sends) = eval(
        &mut h,
        id,
        r#"local ok, err = dlmp.send_screen("board", "scores", { leader = "Ann", laps = 3 }) return tostring(ok or err)"#,
    );
    assert_eq!(out, "true");
    let json = r#"{"laps":3,"leader":"Ann"}"#.to_string();
    let mut got = snapshots(&sends);
    got.sort();
    assert_eq!(
        got,
        vec![
            (addr(1), number, "scores".into(), json.clone()),
            (addr(2), number, "scores".into(), json)
        ]
    );

    // A second topic goes alone, and a newer snapshot of the first replaces it.
    let (_, sends) = eval(
        &mut h,
        id,
        r#"dlmp.send_screen("board", "clock", { left = 30 }) dlmp.send_screen("board", "scores", { leader = "Bo" }) return "" "#,
    );
    let topics: Vec<String> = snapshots(&sends)
        .into_iter()
        .filter(|s| s.0 == addr(1))
        .map(|s| s.2)
        .collect();
    assert_eq!(topics, ["clock", "scores"]);

    // A newcomer gets the latest of each topic after the screens, and the others get nothing again.
    let sends = newcomer(&mut h, addr(3));
    let screens = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::ResourceScreens { .. }))
        .expect("screens");
    let first_data = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::ScreenData { .. }))
        .expect("data");
    assert!(screens < first_data);
    let mut got: Vec<(String, String)> = snapshots(&sends).into_iter().map(|s| (s.2, s.3)).collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("clock".to_string(), r#"{"left":30}"#.to_string()),
            ("scores".to_string(), r#"{"leader":"Bo"}"#.to_string())
        ]
    );
    let again = h.session.tick();
    assert!(snapshots(&again).is_empty(), "every client has the latest");
}

#[test]
fn a_topic_that_changes_every_time_does_not_hold_back_another() {
    let mut h = Harness::new();
    let peer = connect(&mut h.session, addr(1));
    let (id, _) = start(&mut h, "fair", BOARD);
    // Room for one snapshot at a time; "a_fast" comes first by name and changes every time.
    let room_for = |h: &mut Harness, snapshots: usize| {
        h.session.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        h.session.fill_reliable_tx(peer.id.0, SCREEN_QUEUE_RESERVE + snapshots);
    };
    room_for(&mut h, 0);
    let (_, sends) = eval(
        &mut h,
        id,
        r#"dlmp.send_screen("board", "b_slow", { v = 1 }) dlmp.send_screen("board", "a_fast", { n = 1 }) return "" "#,
    );
    assert!(snapshots(&sends).is_empty(), "no room");

    let mut got = Vec::new();
    for n in 2..=3 {
        room_for(&mut h, 1);
        let (_, sends) = eval(
            &mut h,
            id,
            &format!(r#"dlmp.send_screen("board", "a_fast", {{ n = {n} }}) return "" "#),
        );
        got.extend(snapshots(&sends).into_iter().map(|s| (s.2, s.3)));
    }
    assert_eq!(
        got,
        vec![
            ("b_slow".to_string(), r#"{"v":1}"#.to_string()),
            ("a_fast".to_string(), r#"{"n":3}"#.to_string())
        ]
    );
}

#[test]
fn a_snapshot_for_a_screen_the_resource_lacks_or_past_the_limits_is_refused() {
    let mut h = Harness::new();
    let (id, _) = start(&mut h, "limits", BOARD);
    let (out, _) = eval(
        &mut h,
        id,
        r#"
        local results = {}
        local function try(...)
            local ok, err = dlmp.send_screen(...)
            results[#results + 1] = tostring(ok or err)
        end
        try("tv", "scores", {})
        try("board", "Bad-Topic", {})
        for i = 1, 8 do try("board", "t" .. i, {}) end
        try("board", "t9", {})
        try("board", "t1", { again = true })
        return table.concat(results, "|")
        "#,
    );
    let results: Vec<&str> = out.split('|').collect();
    assert!(results[0].contains("no screen of that name"), "{out}");
    assert!(results[1].contains("a topic is [a-z0-9_]"), "{out}");
    assert!(results[2..10].iter().all(|r| *r == "true"), "{out}");
    assert!(results[10].contains("at most 8 topics"), "{out}");
    assert_eq!(results[11], "true", "a topic it holds takes a newer snapshot");
    let (out, _) = eval(
        &mut h,
        id,
        r#"local ok, err = pcall(dlmp.send_screen, "board", "big", { text = string.rep("x", 17000) }) return tostring(ok) .. " " .. tostring(err)"#,
    );
    assert!(out.starts_with("false"), "{out}");
}

#[test]
fn an_object_shows_a_screen() {
    let mut h = Harness::new();
    join(&mut h.session, addr(1));
    let (id, sends) = start(&mut h, "object", BOARD);
    let number = screens_announced(&sends)[0].0;
    let (out, mut sends) = eval(
        &mut h,
        id,
        r#"
        local p = dlmp.get_player(0)
        local x, y, z = p:position()
        tv = dlmp.create_object({ model = 1225, x = x + 3, y = y, z = z })
        local ok, err = tv:set_texture("redallu", "board")
        local textures = tv:textures()
        return tostring(ok or err) .. " " .. tostring(textures.redallu)
        "#,
    );
    assert_eq!(out, "true arena.board");
    sends.extend(h.session.tick());
    let set = sends
        .iter()
        .find_map(|s| match &s.packet {
            Outbound::EntityTextures {
                kind: ENTITY_OBJECT,
                count: 1,
                entries,
                ..
            } => Some(u16::from_le_bytes([entries[0], entries[1]])),
            _ => None,
        })
        .expect("the object's set");
    assert_eq!(set, number);
    let (out, _) = eval(
        &mut h,
        id,
        r#"local ok, err = tv:set_texture("redallu", "nothing") return tostring(ok or err)"#,
    );
    assert!(out.contains("no image or screen of that name"), "{out}");
}

#[test]
fn a_stop_takes_the_snapshots_of_its_screens_along() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (id, _) = start(&mut h, "stop", BOARD);
    eval(
        &mut h,
        id,
        r#"dlmp.send_screen("board", "scores", { leader = "Ann" }) return "" "#,
    );
    let (stopped, _) = h.run_in_dispatch(|h| h.stop_resource(id));
    stopped.expect("stops");
    assert!(snapshots(&newcomer(&mut h, addr(2))).is_empty());
    assert!(snapshots(&h.session.tick()).is_empty());
}

#[test]
fn a_camera_screen_is_announced_without_a_page_and_sends_no_camera_until_placed() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (id, sends) = start(&mut h, "camera", CAMERA);
    let announced = screens_announced(&sends);
    assert_eq!(announced.len(), 1);
    assert_eq!(
        (announced[0].1, announced[0].2, announced[0].3.clone()),
        (256, 128, None)
    );
    assert!(
        !sends.iter().any(|s| matches!(s.packet, Outbound::ResourceFiles { .. })),
        "a run of cameras alone has no files"
    );
    assert!(cameras(&sends).is_empty());
    assert!(cameras(&h.session.tick()).is_empty());
    let (out, _) = eval(
        &mut h,
        id,
        r#"local ok, err = dlmp.send_screen("lobby", "scores", {}) return tostring(ok or err)"#,
    );
    assert!(
        out.contains("a page screen takes snapshots and a camera screen a camera"),
        "{out}"
    );
}

#[test]
fn a_camera_reaches_the_players_of_its_scope_and_follows_them() {
    let mut h = Harness::new();
    join(&mut h.session, addr(1));
    join(&mut h.session, addr(2));
    let (id, sends) = start(&mut h, "scope", CAMERA);
    let number = screens_announced(&sends)[0].0;
    let at = [100.0, 200.0, 30.0];

    // Only the player in the camera's scope gets it; placing it where it stands sends nothing.
    let (out, sends) = eval(
        &mut h,
        id,
        r#"
        dlmp.get_player(1):set_virtual_world(5)
        local cam = { x = 100, y = 200, z = 30, look_x = 110, look_y = 200, look_z = 28 }
        local ok, err = dlmp.set_screen_camera("lobby", cam)
        local again = dlmp.set_screen_camera("lobby", cam)
        return tostring(ok or err) .. " " .. tostring(again)
        "#,
    );
    assert_eq!(out, "true true");
    assert_eq!(cameras(&sends), vec![(addr(1), number, Some(at))]);

    // Moved to another world: its old players lose it, the new ones get it.
    let (_, sends) = eval(
        &mut h,
        id,
        r#"dlmp.set_screen_camera("lobby", { x = 100, y = 200, z = 30, look_x = 0, look_y = 0, look_z = 0, fov = 40, virtual_world = 5 }) return "" "#,
    );
    let mut got = cameras(&sends);
    got.sort_by_key(|c| c.0);
    assert_eq!(got, vec![(addr(1), number, None), (addr(2), number, Some(at))]);
    let fov = sends
        .iter()
        .find_map(|s| match s.packet {
            Outbound::ScreenCamera { active: true, fov, .. } => Some(fov),
            _ => None,
        })
        .expect("placed");
    assert_eq!(fov, 40.0);

    // A player who changes world gets the cameras of the new one with the next step and loses those of the old.
    eval(
        &mut h,
        id,
        r#"dlmp.get_player(0):set_virtual_world(5) dlmp.get_player(1):set_virtual_world(0) return "" "#,
    );
    let mut got = cameras(&h.session.tick());
    got.sort_by_key(|c| c.0);
    assert_eq!(got, vec![(addr(1), number, Some(at)), (addr(2), number, None)]);
    assert!(cameras(&h.session.tick()).is_empty(), "every client has its cameras");

    // A newcomer of the main world gets none; one of the camera's world gets it after the screens.
    assert!(cameras(&newcomer(&mut h, addr(3))).is_empty());
}

#[test]
fn a_player_back_in_a_scope_before_a_whole_pass_gets_its_cameras_again() {
    let mut h = Harness::new();
    let peer = join(&mut h.session, addr(1));
    let manifest = format!("{CAMERA}\n[screens.street]\ncamera = true\nwidth = 128\nheight = 64\n");
    let (id, sends) = start(&mut h, "comeback", &manifest);
    let announced = screens_announced(&sends);
    let lobby = announced[0].0;
    let (_, sends) = eval(
        &mut h,
        id,
        r#"
        dlmp.set_screen_camera("lobby", { x = 1, y = 2, z = 3, look_x = 1, look_y = 5, look_z = 3 })
        dlmp.set_screen_camera("street", { x = 4, y = 5, z = 6, look_x = 4, look_y = 9, look_z = 6, virtual_world = 5 })
        return ""
        "#,
    );
    assert_eq!(cameras(&sends), vec![(addr(1), lobby, Some([1.0, 2.0, 3.0]))]);

    // On the way to world 5 the lane takes the withdrawal of the lobby camera, not the street camera.
    eval(&mut h, id, r#"dlmp.get_player(0):set_virtual_world(5) return "" "#);
    h.session.fill_reliable_tx(peer.id.0, SCREEN_QUEUE_RESERVE + 1);
    assert_eq!(cameras(&h.session.tick()), vec![(addr(1), lobby, None)]);

    // Back in the main world before the street camera left: the lobby camera comes back.
    h.session.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    eval(&mut h, id, r#"dlmp.get_player(0):set_virtual_world(0) return "" "#);
    assert_eq!(
        cameras(&h.session.tick()),
        vec![(addr(1), lobby, Some([1.0, 2.0, 3.0]))]
    );
}

#[test]
fn a_page_that_keeps_changing_does_not_hold_back_a_camera() {
    let mut h = Harness::new();
    let peer = join(&mut h.session, addr(1));
    let (id, sends) = start(&mut h, "busy", &format!("{BOARD}{CAMERA}"));
    let lobby = screens_announced(&sends)
        .iter()
        .find(|s| s.3.is_none())
        .expect("the camera screen")
        .0;
    eval(
        &mut h,
        id,
        r#"dlmp.set_screen_camera("lobby", { x = 1, y = 2, z = 3, look_x = 1, look_y = 5, look_z = 3 }) return "" "#,
    );
    eval(&mut h, id, r#"dlmp.get_player(0):set_virtual_world(5) return "" "#);

    // Each snapshot finds room for one packet over the reserve: the withdrawal takes it first.
    let mut got = Vec::new();
    for n in 1..=2 {
        h.session.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        h.session.fill_reliable_tx(peer.id.0, SCREEN_QUEUE_RESERVE + 1);
        let (_, sends) = eval(
            &mut h,
            id,
            &format!(r#"dlmp.send_screen("board", "scores", {{ n = {n} }}) return "" "#),
        );
        got.extend(cameras(&sends));
        got.extend(cameras(&h.session.tick()));
    }
    assert_eq!(got, vec![(addr(1), lobby, None)]);
}

#[test]
fn a_camera_that_moves_every_time_does_not_hold_back_a_snapshot() {
    let mut h = Harness::new();
    let peer = join(&mut h.session, addr(1));
    let (id, sends) = start(&mut h, "moving", &format!("{BOARD}{CAMERA}"));
    let announced = screens_announced(&sends);
    let lobby = announced.iter().find(|s| s.3.is_none()).expect("the camera screen").0;
    let board = announced.iter().find(|s| s.3.is_some()).expect("the page screen").0;
    let room_for = |h: &mut Harness, packets: usize| {
        h.session.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
        h.session.fill_reliable_tx(peer.id.0, SCREEN_QUEUE_RESERVE + packets);
    };
    room_for(&mut h, 0);
    let (_, sends) = eval(
        &mut h,
        id,
        r#"dlmp.send_screen("board", "scores", { n = 1 }) return "" "#,
    );
    assert!(snapshots(&sends).is_empty(), "no room");

    // Room for one packet each time the camera moves: the snapshot waited longer.
    let mut got = Vec::new();
    for x in 1..=2 {
        room_for(&mut h, 1);
        let (_, sends) = eval(
            &mut h,
            id,
            &format!(
                r#"dlmp.set_screen_camera("lobby", {{ x = {x}, y = 2, z = 3, look_x = 1, look_y = 5, look_z = 3 }}) return "" "#
            ),
        );
        got.push((snapshots(&sends), cameras(&sends)));
    }
    assert_eq!(
        got,
        vec![
            (
                vec![(addr(1), board, "scores".to_string(), r#"{"n":1}"#.to_string())],
                vec![]
            ),
            (vec![], vec![(addr(1), lobby, Some([2.0, 2.0, 3.0]))]),
        ]
    );
}

#[test]
fn a_newcomer_gets_the_camera_of_its_scope_after_the_screens() {
    let mut h = Harness::new();
    let (id, _) = start(&mut h, "newcomer", CAMERA);
    eval(
        &mut h,
        id,
        r#"dlmp.set_screen_camera("lobby", { x = 1, y = 2, z = 3, look_x = 1, look_y = 5, look_z = 3 }) return "" "#,
    );
    let sends = newcomer(&mut h, addr(1));
    let screens = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::ResourceScreens { .. }))
        .expect("screens");
    let camera = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::ScreenCamera { .. }))
        .expect("camera");
    assert!(screens < camera);
    assert_eq!(cameras(&sends)[0].2, Some([1.0, 2.0, 3.0]));
}

#[test]
fn a_camera_for_a_page_or_past_the_limits_is_refused() {
    let mut h = Harness::new();
    let (id, _) = start(&mut h, "camlimits", &format!("{BOARD}{CAMERA}"));
    let (out, _) = eval(
        &mut h,
        id,
        r#"
        local results = {}
        local function try(screen, cam)
            local base = { x = 0, y = 0, z = 10, look_x = 0, look_y = 10, look_z = 10 }
            for k, v in pairs(cam) do base[k] = v end
            local ok, err = dlmp.set_screen_camera(screen, base)
            results[#results + 1] = tostring(ok or err)
        end
        try("nothing", {})
        try("board", {})
        try("lobby", { fov = 0.5 })
        try("lobby", { fov = 171 })
        try("lobby", { look_x = 0, look_y = 0, look_z = 10 })
        try("lobby", { x = 1e9 })
        try("lobby", { interior = 256 })
        try("lobby", { fov = 170, interior = 255, virtual_world = 4000000000 })
        return table.concat(results, "|")
        "#,
    );
    let results: Vec<&str> = out.split('|').collect();
    assert!(results[0].contains("no screen of that name"), "{out}");
    assert!(
        results[1].contains("a page screen takes snapshots and a camera screen a camera"),
        "{out}"
    );
    assert!(results[2].contains("fov is 1 to 170 degrees"), "{out}");
    assert!(results[3].contains("fov is 1 to 170 degrees"), "{out}");
    assert!(results[4].contains("looks at its own position"), "{out}");
    assert!(results[5] != "true", "{out}");
    assert!(results[6].contains("interior 256"), "{out}");
    assert_eq!(results[7], "true", "{out}");
    let (out, _) = eval(
        &mut h,
        id,
        r#"local ok, err = pcall(dlmp.set_screen_camera, "lobby", { x = 0, y = 0, z = 0 }) return tostring(ok) .. " " .. tostring(err)"#,
    );
    assert!(out.starts_with("false") && out.contains("look_x"), "{out}");
}

#[test]
fn a_stop_takes_the_cameras_of_its_screens_along() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (id, _) = start(&mut h, "camstop", CAMERA);
    let (_, sends) = eval(
        &mut h,
        id,
        r#"dlmp.set_screen_camera("lobby", { x = 1, y = 2, z = 3, look_x = 1, look_y = 5, look_z = 3 }) return "" "#,
    );
    assert_eq!(cameras(&sends).len(), 1);
    let (stopped, _) = h.run_in_dispatch(|h| h.stop_resource(id));
    stopped.expect("stops");
    assert!(cameras(&newcomer(&mut h, addr(2))).is_empty());
    assert!(cameras(&h.session.tick()).is_empty());
}
