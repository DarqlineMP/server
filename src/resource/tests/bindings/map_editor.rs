//! The map editor studio: its session, tree, catalog, inspector and menu key.

use super::*;
use crate::protocol::{
    COLSHAPE_BOX, COLSHAPE_SPHERE, EDIT_COMMIT, EDIT_KIND_COLSHAPE, EDIT_KIND_GANG_ZONE, EDIT_KIND_OBJECT,
    EDIT_KIND_VEHICLE, EDIT_SELECT,
};
use crate::test_support::Harness;

// The shipped editor over its own copy, with one player spawned.
// The editor running on a spawned player 0; the token is that player's.
fn map_editor_world(tag: &str) -> (Harness, std::path::PathBuf, u64) {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("map_editor");
    let dir = std::env::temp_dir()
        .join(format!("dlmp_editor_{}", std::process::id()))
        .join(tag)
        .join("map_editor");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps").join(".autosave")).expect("fixture");
    for file in [
        "resource.toml",
        "server.lua",
        "catalog.lua",
        "vehicles.lua",
        "pickups.lua",
    ] {
        std::fs::copy(source.join(file), dir.join(file)).expect("fixture");
    }
    for sub in ["ui", "ui/fonts"] {
        std::fs::create_dir_all(dir.join(sub)).expect("fixture");
        for entry in std::fs::read_dir(source.join(sub)).expect("fixture") {
            let path = entry.expect("fixture").path();
            if path.is_file() {
                std::fs::copy(&path, dir.join(sub).join(path.file_name().expect("named"))).expect("fixture");
            }
        }
    }
    let mut h = Harness::new();
    let token = connect(&mut h.session, host_addr(1)).token;
    spawn_player(&mut h.session, host_addr(1), 0);
    h.run_in_dispatch(|h| h.start_resource_from_dir(&dir))
        .0
        .expect("started");
    (h, dir, token)
}

fn player_world(session: &mut Session) -> i32 {
    session.api().player(PlayerId(0)).expect("player").virtual_world as i32
}

// The Studio view the editor opened for player 0, from the sends of its command.
fn studio_of(sends: &[crate::session::Send]) -> Option<crate::sdk::ViewId> {
    sends.iter().find_map(|s| match s.packet {
        Outbound::ViewOpen { view_id, .. } => Some(crate::sdk::ViewId(view_id)),
        _ => None,
    })
}

// `editor 0 <map>`, then the player's client reports the Studio loaded: the session starts only then.
fn open_editor(h: &mut Harness, map: &str) -> Vec<crate::session::Send> {
    let mut sends =
        crate::event_dispatch::console_command(&mut h.session, &mut h.host, &format!("editor 0 {map}")).expect("held");
    let view = studio_of(&sends).expect("the Studio opens first");
    let ((), ready) = h.run_in_dispatch(|h| {
        h.dispatch_view_ready(&crate::event::ViewReady {
            player: PlayerId(0),
            view,
        })
    });
    sends.extend(ready);
    sends
}

#[test]
fn the_editor_leaves_a_map_that_does_not_hold_up_as_it_is_and_no_session_behind() {
    let (mut h, dir, _) = map_editor_world("refuse");
    for (i, text) in [
        "version = 1\nobject = \"bad\"\n",
        "version = 1\nobject = 5\n",
        "version = 1\n[[object]]\nid = \"a\"\nmodel = 1238\npos = [1.0]\nrot = [0.0, 0.0, 0.0]\n",
        "object = []\n",
        "version = ",
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.join("maps").join("bad.toml");
        std::fs::write(&path, text).expect("fixture");
        crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor 0 bad").expect("held");
        assert_eq!(player_world(&mut h.session), 0, "case {i}");
        assert_eq!(std::fs::read_to_string(&path).expect("there"), text, "case {i}");
    }
    crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor 0 other").expect("held");
    assert_ne!(
        player_world(&mut h.session),
        0,
        "neither the player nor the map stayed taken"
    );
}

#[test]
fn the_editor_shows_the_pickups_of_a_map_and_takes_them_at_the_end() {
    let (mut h, dir, _) = map_editor_world("pickups");
    std::fs::write(
        dir.join("maps").join("hp.toml"),
        "version = 1\n[[pickup]]\nid = \"k1\"\nmodel = 356\npos = [1.0, 2.0, 3.0]\nbehavior = \"static\"\n\
             scale = 2.0\n",
    )
    .expect("fixture");
    open_editor(&mut h, "hp");
    assert_ne!(player_world(&mut h.session), 0, "the session is open");
    let shown = crate::sdk::PickupId(1);
    assert_eq!(
        h.session.api().pickup_pose_rev(shown),
        Some(0),
        "its copy stands in the session's world"
    );
    crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor_end 0").expect("held");
    assert_eq!(h.session.api().pickup_pose_rev(shown), None, "the end takes the copy");
}

#[test]
fn the_editor_shows_the_labels_blips_and_markers_of_a_map_and_takes_them_at_the_end() {
    let (mut h, dir, _) = map_editor_world("marks");
    let [x, y, z] = h.session.api().player(PlayerId(0)).expect("player").pos;
    std::fs::write(
        dir.join("maps").join("marks.toml"),
        format!(
            "version = 1\n\
                 [[label]]\nid = \"l1\"\npos = [{x}, {y}, {z}]\ntext = \"Shop\"\n\
                 [[blip]]\nid = \"b1\"\npos = [{x}, {y}, {z}]\nicon = 5\n\
                 [[marker]]\nid = \"m1\"\npos = [{x}, {y}, {z}]\nicon = \"flag\"\ntext = \" Go\\u0085\\tal\"\n"
        ),
    )
    .expect("fixture");
    let shown = |sends: &[crate::session::Send], active: bool| {
        let mut seen = (Vec::new(), Vec::new(), Vec::new());
        for send in sends {
            match &send.packet {
                Outbound::Label3D { active: a, text, .. } if *a == active => {
                    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
                    seen.0.push(String::from_utf8_lossy(&text[..end]).into_owned());
                }
                Outbound::Blip { active: a, sprite, .. } if *a == active => seen.1.push(*sprite),
                Outbound::ObjectiveMarker { active: a, icon, .. } if *a == active => seen.2.push(*icon),
                _ => {}
            }
        }
        seen.0.sort();
        seen
    };
    let sends = open_editor(&mut h, "marks");
    assert_ne!(player_world(&mut h.session), 0, "the session is open");
    let (labels, blips, markers) = shown(&sends, true);
    assert_eq!(labels, ["Shop", "blip\nb1"], "the label and the blip's name");
    assert_eq!((blips, markers), (vec![5], vec![2]), "the blip and the flag marker");
    let sends = crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor_end 0").expect("held");
    let (labels, blips, markers) = shown(&sends, false);
    assert_eq!(
        (labels.len(), blips.len(), markers.len()),
        (2, 1, 1),
        "the end takes them"
    );
}

#[test]
fn the_editor_shows_the_gang_zones_of_a_map_to_its_player_and_takes_them_at_the_end() {
    let (mut h, dir, _) = map_editor_world("zones");
    std::fs::write(
        dir.join("maps").join("zones.toml"),
        "version = 1\n[[gang_zone]]\nid = \"z1\"\nmin = [10.0, 20.0]\nmax = [110.0, 70.0]\ncolor = 0xFF40A0\n",
    )
    .expect("fixture");
    let zones = |sends: &[crate::session::Send], active: bool| -> Vec<([f32; 2], [f32; 2], u32)> {
        sends
            .iter()
            .filter_map(|send| match send.packet {
                Outbound::GangZone {
                    active: a,
                    min,
                    max,
                    color,
                    ..
                } if a == active => Some((min, max, color)),
                _ => None,
            })
            .collect()
    };
    let sends = open_editor(&mut h, "zones");
    assert_ne!(player_world(&mut h.session), 0, "the session is open");
    assert_eq!(zones(&sends, true), [([10.0, 20.0], [110.0, 70.0], 0xFF40A0)]);
    let (zone, rev) = sends
        .iter()
        .find_map(|send| match send.packet {
            Outbound::GangZone { zone_id, rev, .. } => Some((zone_id, rev)),
            _ => None,
        })
        .expect("shown");
    let mut edit = |event_id: u32, action: u8, rev: u32, min: [f32; 3], max: [f32; 3]| {
        let mut sends = h.session.handle(
            Inbound::EntityEdit {
                event_id,
                action,
                kind: EDIT_KIND_GANG_ZONE,
                id: zone,
                rev,
                pos: min,
                rot: max,
            },
            host_addr(1),
        );
        sends.extend(crate::event_dispatch::after_packet(&mut h.session, &mut h.host));
        sends
    };
    edit(1, EDIT_SELECT, 0, [0.0; 3], [0.0; 3]);
    let sends = edit(2, EDIT_COMMIT, rev, [-50.0, -40.0, 0.0], [60.0, 30.0, 0.0]);
    assert_eq!(
        zones(&sends, true),
        [([-50.0, -40.0], [60.0, 30.0], 0xFF40A0)],
        "the editor applies the corners"
    );
    let sends = crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor_end 0").expect("held");
    assert_eq!(zones(&sends, false).len(), 1, "the end takes it");
    let draft = std::fs::read_to_string(dir.join("maps").join(".autosave").join("zones.toml")).expect("draft");
    let doc = crate::maps::parse_document(&draft.parse::<toml::Table>().expect("toml")).expect("valid");
    let [z1] = &doc.gang_zones[..] else {
        panic!("one zone: {draft}")
    };
    assert_eq!(
        (z1.id.as_str(), z1.min, z1.max, z1.color, z1.alpha),
        ("z1", [-50.0, -40.0], [60.0, 30.0], 0xFF40A0, 128),
        "the draft keeps it"
    );
}

#[test]
fn the_editor_shows_the_colshapes_of_a_map_to_its_player_and_takes_them_at_the_end() {
    let (mut h, dir, _) = map_editor_world("shapes");
    std::fs::write(
        dir.join("maps").join("shapes.toml"),
        "version = 1
[[colshape]]
id = \"c1\"
kind = \"box\"
min = [10.0, 20.0, 5.0]
             max = [14.0, 24.0, 9.0]
attrs = { trigger = \"gate\" }
",
    )
    .expect("fixture");
    let shapes = |sends: &[crate::session::Send], active: bool| -> Vec<(u8, [f32; 3], [f32; 3])> {
        sends
            .iter()
            .filter_map(|send| match send.packet {
                Outbound::ColshapeShape {
                    active: on, form, a, b, ..
                } if on == active => Some((form, a, b)),
                _ => None,
            })
            .collect()
    };
    let sends = open_editor(&mut h, "shapes");
    assert_eq!(
        shapes(&sends, true),
        [(COLSHAPE_BOX, [10.0, 20.0, 5.0], [14.0, 24.0, 9.0])],
        "its outline goes to the editor"
    );
    let (shape, rev) = sends
        .iter()
        .find_map(|send| match send.packet {
            Outbound::ColshapeShape { colshape_id, rev, .. } => Some((colshape_id, rev)),
            _ => None,
        })
        .expect("shown");
    let mut edit = |event_id: u32, action: u8, rev: u32, a: [f32; 3], b: [f32; 3]| {
        let mut sends = h.session.handle(
            Inbound::EntityEdit {
                event_id,
                action,
                kind: EDIT_KIND_COLSHAPE,
                id: shape,
                rev,
                pos: a,
                rot: b,
            },
            host_addr(1),
        );
        sends.extend(crate::event_dispatch::after_packet(&mut h.session, &mut h.host));
        sends
    };
    edit(1, EDIT_SELECT, 0, [0.0; 3], [0.0; 3]);
    let sends = edit(2, EDIT_COMMIT, rev, [10.0, 20.0, 5.0], [18.0, 24.0, 12.0]);
    assert_eq!(
        shapes(&sends, true),
        [(COLSHAPE_BOX, [10.0, 20.0, 5.0], [18.0, 24.0, 12.0])],
        "the editor applies the form"
    );
    let sends = crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor_end 0").expect("held");
    assert_eq!(shapes(&sends, false).len(), 1, "the end takes it");
    let draft = std::fs::read_to_string(dir.join("maps").join(".autosave").join("shapes.toml")).expect("draft");
    let doc = crate::maps::parse_document(&draft.parse::<toml::Table>().expect("toml")).expect("valid");
    let [c1] = &doc.colshapes[..] else {
        panic!("one colshape: {draft}")
    };
    assert_eq!(
        (c1.id.as_str(), c1.form),
        (
            "c1",
            crate::sdk::ColshapeForm::Box {
                min: [10.0, 20.0, 5.0],
                max: [18.0, 24.0, 12.0]
            }
        ),
        "the draft keeps it"
    );
    assert_eq!(c1.attrs.get("trigger").and_then(toml::Value::as_str), Some("gate"));
}

#[test]
fn the_editor_shows_the_checkpoints_of_a_map_by_a_handle_and_keeps_their_radius_in_range() {
    let (mut h, dir, _) = map_editor_world("laps");
    std::fs::write(
        dir.join("maps").join("laps.toml"),
        "version = 1\n[[checkpoint]]\nid = \"r1\"\nkind = \"race\"\npos = [10.0, 20.0, 5.0]\nradius = 4.0\n\
             next = \"r2\"\n[[checkpoint]]\nid = \"r2\"\npos = [40.0, 20.0, 5.0]\n",
    )
    .expect("fixture");
    let sends = open_editor(&mut h, "laps");
    let natives: Vec<([f32; 3], [f32; 3])> = sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::Checkpoint {
                active: true,
                pos,
                next,
                ..
            } => Some((pos, next)),
            _ => None,
        })
        .collect();
    assert!(
        natives.contains(&([10.0, 20.0, 5.0], [40.0, 20.0, 5.0])),
        "the real one, pointing at its next: {natives:?}"
    );
    let handle = sends
        .iter()
        .find_map(|send| match send.packet {
            Outbound::ColshapeShape {
                colshape_id,
                rev,
                form: COLSHAPE_SPHERE,
                a: [10.0, 20.0, 5.0],
                b: [4.0, 0.0, 0.0],
                ..
            } => Some((colshape_id, rev)),
            _ => None,
        })
        .expect("its handle is outlined to the editor");
    let mut edit = |event_id: u32, action: u8, rev: u32, a: [f32; 3], b: [f32; 3]| {
        let mut sends = h.session.handle(
            Inbound::EntityEdit {
                event_id,
                action,
                kind: EDIT_KIND_COLSHAPE,
                id: handle.0,
                rev,
                pos: a,
                rot: b,
            },
            host_addr(1),
        );
        sends.extend(crate::event_dispatch::after_packet(&mut h.session, &mut h.host));
        sends
    };
    edit(1, EDIT_SELECT, 0, [0.0; 3], [0.0; 3]);
    edit(2, EDIT_COMMIT, handle.1, [12.0, 22.0, 6.0], [150.0, 0.0, 0.0]);
    let sends = crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor_end 0").expect("held");
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::Checkpoint { active: false, .. })),
        "the end takes the real ones"
    );
    let draft = std::fs::read_to_string(dir.join("maps").join(".autosave").join("laps.toml")).expect("draft");
    let doc = crate::maps::parse_document(&draft.parse::<toml::Table>().expect("toml")).expect("valid");
    let r1 = doc.checkpoints.iter().find(|c| c.id == "r1").expect("kept");
    assert_eq!(
        (r1.pos, r1.radius, r1.next.as_deref(), r1.kind),
        ([12.0, 22.0, 6.0], 100.0, Some("r2"), crate::protocol::CHECKPOINT_RACE),
        "moved, its radius held at 100"
    );
}

#[test]
fn the_end_of_a_session_closes_the_question_of_its_draft() {
    let (mut h, dir, _) = map_editor_world("draft");
    std::fs::write(
        dir.join("maps").join(".autosave").join("work.toml"),
        "version = 1\nsaved_at = 5\n",
    )
    .expect("fixture");
    let sends = open_editor(&mut h, "work");
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::DialogShow { .. })));
    let sends = crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor_end 0").expect("held");
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::DialogHide { .. })));
    assert_eq!(player_world(&mut h.session), 0);
}

fn host_dispatch(h: &mut Harness, f: impl FnOnce(&ResourceHost)) -> Vec<crate::session::Send> {
    h.run_in_dispatch(|h| f(h)).1
}

fn studio_action(
    h: &mut Harness,
    view: crate::sdk::ViewId,
    action: &str,
    args: Vec<(&str, f64)>,
) -> Vec<crate::session::Send> {
    let args = args
        .into_iter()
        .map(|(name, value)| (name, crate::sdk::ViewValue::Number(value)))
        .collect();
    studio_call(h, view, action, args)
}

fn studio_call(
    h: &mut Harness,
    view: crate::sdk::ViewId,
    action: &str,
    args: Vec<(&str, crate::sdk::ViewValue)>,
) -> Vec<crate::session::Send> {
    let args = args
        .into_iter()
        .map(|(name, value)| (name.to_string(), value))
        .collect();
    host_dispatch(h, |h| {
        h.dispatch_view_action(&crate::event::ViewActionEvent {
            player: PlayerId(0),
            view,
            action: action.into(),
            args,
            revision: 0,
        })
    })
}

// The last whole snapshot of the Studio's session: its revision and JSON.
fn studio_state(sends: &[crate::session::Send]) -> Option<(u32, String)> {
    studio_snapshot(sends, "session")
}

fn studio_snapshot(sends: &[crate::session::Send], name: &str) -> Option<(u32, String)> {
    let mut prefix = name.as_bytes().to_vec();
    prefix.push(0);
    let mut last = None;
    let mut bytes = Vec::new();
    for send in sends {
        if let Outbound::ViewData {
            revision,
            topic,
            part,
            parts,
            len,
            data,
            ..
        } = &send.packet
        {
            if !topic.starts_with(&prefix) {
                continue;
            }
            if *part == 0 {
                bytes.clear();
            }
            bytes.extend_from_slice(&data[..usize::from(*len)]);
            if part + 1 == *parts {
                last = Some((*revision, String::from_utf8(bytes.clone()).expect("UTF-8")));
            }
        }
    }
    last
}

fn messages(sends: &[crate::session::Send]) -> Vec<String> {
    sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::ServerMessage { text, .. } => {
                let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
                Some(String::from_utf8_lossy(&text[..end]).into_owned())
            }
            _ => None,
        })
        .collect()
}

fn edit_active(sends: &[crate::session::Send]) -> Option<bool> {
    sends.iter().rev().find_map(|s| match s.packet {
        Outbound::EditState { active, .. } => Some(active),
        _ => None,
    })
}

#[test]
fn the_editor_starts_its_session_once_the_studio_has_loaded() {
    let (mut h, _, _) = map_editor_world("studio_start");
    let sends = crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor 0 fresh").expect("held");
    assert!(
        sends.iter().any(|s| matches!(
            s.packet,
            Outbound::ViewOpen {
                input: crate::protocol::VIEW_INPUT_REGIONS,
                ..
            }
        )),
        "the Studio opens in regions"
    );
    assert_eq!(edit_active(&sends), None, "no session before the page is up");
    let view = studio_of(&sends).expect("opened");
    let sends = host_dispatch(&mut h, |h| {
        h.dispatch_view_ready(&crate::event::ViewReady {
            player: PlayerId(0),
            view,
        })
    });
    assert_eq!(edit_active(&sends), Some(true), "the page up, the session starts");
    let (revision, json) = studio_state(&sends).expect("the page gets the session");
    assert_eq!(revision, 1, "the loaded document");
    assert!(
        json.contains(r#""map":"fresh""#) && json.contains(r#""started":true"#),
        "{json}"
    );
    assert!(json.contains(r#""selected":false"#), "{json}");
    assert!(
        !sends
            .iter()
            .any(|s| matches!(&s.packet, Outbound::ViewData { topic, .. } if topic.starts_with(b"theme\0"))),
        "the client gives the page the theme, not the resource"
    );
}

#[test]
fn a_client_without_a_browser_gets_no_editor_session() {
    let (mut h, _, _) = map_editor_world("studio_nocef");
    let sends = crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor 0 fresh").expect("held");
    let view = studio_of(&sends).expect("opened");
    let sends = host_dispatch(&mut h, |h| {
        h.dispatch_view_closed(&crate::event::ViewClosed {
            player: PlayerId(0),
            view,
            reason: crate::sdk::ViewCloseReason::Unavailable,
        })
    });
    assert!(
        messages(&sends)
            .iter()
            .any(|m| m.contains("needs the full client build")),
        "{:?}",
        messages(&sends)
    );
    assert_eq!(edit_active(&sends), None);
    assert_eq!(player_world(&mut h.session), 0, "the player is back");
    let sends = crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor 0 fresh").expect("held");
    assert!(studio_of(&sends).is_some(), "the map is not left locked");
}

#[test]
fn the_studio_proposes_and_the_session_decides() {
    let (mut h, dir, _) = map_editor_world("studio_actions");
    let [x, y, z] = h.session.api().player(PlayerId(0)).expect("player").pos;
    std::fs::write(
        dir.join("maps").join("one.toml"),
        format!(
            "version = 1
[[object]]
id = \"o1\"
model = 1238
pos = [{x}, {y}, {z}]
rot = [0.0, 0.0, 0.0]
"
        ),
    )
    .expect("fixture");
    let sends = open_editor(&mut h, "one");
    let view = studio_of(&sends).expect("opened");
    let (object, rev) = sends
        .iter()
        .find_map(|s| match s.packet {
            Outbound::ObjectState {
                object_id,
                rev,
                active: true,
                ..
            } => Some((object_id, rev)),
            _ => None,
        })
        .expect("shown");

    let sends = studio_action(&mut h, view, "set_snap", vec![("grid", 0.5), ("angle", 5.0)]);
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::EditState { grid, angle, .. } if grid == 0.5 && angle == 5.0)),
        "the tool gets the steps"
    );
    let (revision, json) = studio_state(&sends).expect("and the page");
    assert_eq!(revision, 1, "a step is no change of the document");
    assert!(json.contains(r#""grid":0.5"#), "{json}");

    let mut edit = |event_id: u32, action: u8, rev: u32, pos: [f32; 3]| {
        let mut sends = h.session.handle(
            Inbound::EntityEdit {
                event_id,
                action,
                kind: EDIT_KIND_OBJECT,
                id: object,
                rev,
                pos,
                rot: [0.0; 3],
            },
            host_addr(1),
        );
        sends.extend(crate::event_dispatch::after_packet(&mut h.session, &mut h.host));
        sends
    };
    let sends = edit(1, EDIT_SELECT, 0, [0.0; 3]);
    let (revision, json) = studio_state(&sends).expect("the selection shows");
    assert_eq!(revision, 1, "a selection is no change of the document");
    assert!(
        json.contains(r#""id":"o1""#) && json.contains(r#""kind":"object""#),
        "{json}"
    );
    let sends = edit(2, EDIT_COMMIT, rev, [x + 2.0, y, z]);
    let (revision, json) = studio_state(&sends).expect("the move shows");
    assert_eq!(revision, 2, "a move from the world changes the document");
    assert!(
        json.contains(r#""undo":1"#) && json.contains(r#""dirty":true"#),
        "{json}"
    );

    let sends = studio_action(&mut h, view, "undo", vec![]);
    let (revision, json) = studio_state(&sends).expect("the undo shows");
    assert_eq!(revision, 3);
    assert!(json.contains(r#""undo":0"#) && json.contains(r#""redo":1"#), "{json}");
    let sends = studio_action(&mut h, view, "end", vec![]);
    assert!(
        sends.iter().any(|s| matches!(s.packet, Outbound::DialogShow { .. })),
        "a changed map asks first"
    );
    assert_ne!(player_world(&mut h.session), 0);
    let sends = studio_action(&mut h, view, "save", vec![]);
    let (_, json) = studio_state(&sends).expect("the save shows");
    assert!(json.contains(r#""dirty":false"#), "{json}");
    let sends = studio_action(&mut h, view, "end", vec![]);
    assert_eq!(edit_active(&sends), Some(false), "a saved map ends at once");
    assert!(
        sends.iter().any(|s| matches!(s.packet, Outbound::ViewClose { .. })),
        "and takes the Studio"
    );
    assert_eq!(player_world(&mut h.session), 0);
}

#[test]
fn a_studio_another_view_replaced_comes_back_with_the_menu_key() {
    let (mut h, _, _) = map_editor_world("studio_replaced");
    let sends = open_editor(&mut h, "fresh");
    let view = studio_of(&sends).expect("opened");
    let sends = host_dispatch(&mut h, |h| {
        h.dispatch_view_closed(&crate::event::ViewClosed {
            player: PlayerId(0),
            view,
            reason: crate::sdk::ViewCloseReason::Replaced,
        })
    });
    assert!(
        messages(&sends).iter().any(|m| m.contains("F2 opens it again")),
        "{:?}",
        messages(&sends)
    );
    assert_eq!(edit_active(&sends), None, "the session goes on");
    assert_ne!(player_world(&mut h.session), 0);
    let sends = host_dispatch(&mut h, |h| {
        h.dispatch_player_action(&crate::sdk::PlayerActionInput {
            player: PlayerId(0),
            name: "editor_menu".into(),
            pressed: true,
        })
    });
    let again = studio_of(&sends).expect("F2 opens it again");
    assert_ne!(again, view);
    // Sent at the open: the client hands the page what came before it loaded.
    let (revision, json) = studio_state(&sends).expect("the new page gets the session");
    assert_eq!(revision, 1);
    assert!(json.contains(r#""started":true"#), "{json}");
    let sends = host_dispatch(&mut h, |h| {
        h.dispatch_view_ready(&crate::event::ViewReady {
            player: PlayerId(0),
            view: again,
        })
    });
    assert_eq!(edit_active(&sends), None, "the session was not started twice");
}

// `n` traffic cones, the second hanging on the first.
fn cones_map(dir: &std::path::Path, map: &str, n: usize) {
    let mut text = String::from("version = 1\n");
    for i in 1..=n {
        text += &format!(
            "[[object]]\nid = \"o{i}\"\nmodel = 1238\npos = [{}.0, 0.0, 3.0]\nrot = [0.0, 0.0, 0.0]\n",
            i % 1000
        );
        if i == 2 {
            text += "parent = \"o1\"\n";
        }
    }
    std::fs::write(dir.join("maps").join(format!("{map}.toml")), text).expect("fixture");
}

fn text(value: &str) -> crate::sdk::ViewValue {
    crate::sdk::ViewValue::String(value.into())
}

fn number(value: f64) -> crate::sdk::ViewValue {
    crate::sdk::ViewValue::Number(value)
}

// The free camera where the player stands, looking along x: what is added goes ahead of it.
fn report_camera(h: &mut Harness) {
    let pos = h.session.api().player(PlayerId(0)).expect("player").pos;
    h.session.handle(
        Inbound::EditCamera {
            seq: 1,
            pos,
            front: [1.0, 0.0, 0.0],
        },
        host_addr(1),
    );
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
}

fn objects_shown(sends: &[crate::session::Send]) -> Vec<(u16, bool)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::ObjectState { model, active, .. } => Some((model, active)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_studio_tree_comes_in_bounded_pages() {
    let (mut h, dir, _) = map_editor_world("studio_tree");
    cones_map(&dir, "big", 2000);
    // A map at the objects' limit: about a second of its load in an unoptimized build, a fifth in a release one.
    let _limit = crate::resource::dispatch::test_time_limit(Duration::from_secs(10));
    let sends = open_editor(&mut h, "big");
    let view = studio_of(&sends).expect("opened");
    let (_, json) = studio_state(&sends).expect("the session");
    assert!(
        json.contains(r#""groups":{"blip":0"#) && json.contains(r#""object":2000"#),
        "{json}"
    );

    let mut page = |args: Vec<(&str, crate::sdk::ViewValue)>| {
        let sends = studio_call(&mut h, view, "tree_page", args);
        studio_snapshot(&sends, "tree").map(|(_, json)| {
            assert!(json.len() <= 16 * 1024, "a page is {} bytes", json.len());
            json
        })
    };
    let json = page(vec![("group", text("object")), ("page", number(0.0))]).expect("the first page");
    assert!(
        json.contains(r#""total":2000"#) && json.contains(r#""page":0"#),
        "{json}"
    );
    assert_eq!(json.matches(r#""kind":"object""#).count(), 50);
    assert!(
        json.contains(r#"{"id":"o1","kind":"object","name":"trafficcone"},{"depth":1,"id":"o2""#),
        "the child right after its parent: {json}"
    );
    let json = page(vec![("group", text("object")), ("page", number(99.0))]).expect("past the end");
    assert!(
        json.contains(r#""page":39"#) && json.contains(r#""id":"o2000""#),
        "the last page: {json}"
    );
    let json = page(vec![("around", text("o1234"))]).expect("the page of one");
    assert!(
        json.contains(r#""around":"o1234""#) && json.contains(r#""group":"object""#) && json.contains(r#""page":24"#),
        "{json}"
    );
    assert!(page(vec![("group", text("nope"))]).is_none(), "no such group");
    assert!(page(vec![("around", text("o9999"))]).is_none(), "no such entity");
    assert!(page(vec![]).is_none(), "neither");

    let mut search = |what: &str| {
        let sends = studio_call(&mut h, view, "tree_search", vec![("text", text(what))]);
        studio_snapshot(&sends, "tree").map(|(_, json)| json)
    };
    let json = search("O1999").expect("by id");
    assert!(
        json.contains(r#""total":1"#) && json.contains(r#""id":"o1999""#),
        "{json}"
    );
    let json = search("cone").expect("by name");
    assert!(json.contains(r#""total":2000"#) && json.len() <= 16 * 1024, "{json}");
    assert_eq!(json.matches(r#""kind":"object""#).count(), 50, "a page of them");
    assert!(search("  ").is_none());
}

#[test]
fn the_studio_adds_from_its_catalog_and_selects_from_its_tree() {
    let (mut h, _, _) = map_editor_world("studio_add");
    let sends = open_editor(&mut h, "fresh");
    let view = studio_of(&sends).expect("opened");
    report_camera(&mut h);
    let mut add = |args: Vec<(&str, crate::sdk::ViewValue)>| {
        let sends = studio_call(&mut h, view, "add", args);
        studio_state(&sends)
    };
    let (revision, json) = add(vec![("kind", text("object")), ("model", number(1238.0))]).expect("added");
    assert_eq!(revision, 2, "an add changes the document");
    assert!(
        json.contains(r#""selected":{"id":"o1","kind":"object","name":"trafficcone","parent":false}"#),
        "the new one is selected: {json}"
    );
    assert!(
        add(vec![("kind", text("object")), ("model", number(2.0))]).is_none(),
        "not in the catalog"
    );
    assert!(add(vec![("kind", text("object"))]).is_none(), "no model");
    assert!(
        add(vec![("kind", text("vehicle")), ("model", number(1238.0))]).is_none(),
        "not a vehicle"
    );
    let (_, json) = add(vec![("kind", text("vehicle")), ("model", number(411.0))]).expect("a vehicle");
    assert!(json.contains(r#""vehicle":1"#), "{json}");
    let (_, json) = add(vec![("kind", text("pickup")), ("model", number(1238.0))]).expect("any object model");
    assert!(json.contains(r#""pickup":1"#), "{json}");
    assert!(
        add(vec![("kind", text("point")), ("form", text("nope"))]).is_none(),
        "no such point"
    );
    let (_, json) = add(vec![("kind", text("point")), ("form", text("spawn"))]).expect("a point");
    assert!(json.contains(r#""point":1"#), "{json}");
    let (_, json) = add(vec![("kind", text("colshape")), ("form", text("sphere"))]).expect("a colshape");
    assert!(json.contains(r#""colshape":1"#), "{json}");
    let (_, json) = add(vec![("kind", text("label"))]).expect("a label");
    assert!(json.contains(r#""label":1"#) && json.contains(r#""count":6"#), "{json}");
    assert!(add(vec![("kind", text("player"))]).is_none(), "no such kind");

    let sends = studio_call(&mut h, view, "select", vec![("id", text("o1"))]);
    assert!(
        sends.iter().any(|s| matches!(
            s.packet,
            Outbound::EditState {
                selected_kind: EDIT_KIND_OBJECT,
                ..
            }
        )),
        "the tool gets the selection"
    );
    let (revision, json) = studio_state(&sends).expect("and the page");
    assert_eq!(revision, 7, "a selection is no change of the document");
    assert!(json.contains(r#""selected":{"id":"o1""#), "{json}");
    let sends = studio_call(&mut h, view, "select", vec![("id", text("x9"))]);
    assert!(studio_state(&sends).is_none(), "no such entity");
}

#[test]
fn the_studio_previews_what_is_hovered_in_its_catalog() {
    let (mut h, _, _) = map_editor_world("studio_hover");
    let sends = open_editor(&mut h, "fresh");
    let view = studio_of(&sends).expect("opened");
    report_camera(&mut h);
    let cone = vec![("kind", text("object")), ("model", number(1238.0))];
    let sends = studio_call(&mut h, view, "catalog_hover", cone.clone());
    let shown = objects_shown(&sends);
    assert!(
        !shown.is_empty() && shown.iter().all(|&s| s == (1238, true)),
        "the preview: {shown:?}"
    );
    let sends = studio_call(&mut h, view, "catalog_hover", cone);
    assert!(objects_shown(&sends).is_empty(), "the same one stays");
    let sends = studio_call(
        &mut h,
        view,
        "catalog_hover",
        vec![("kind", text("point")), ("model", number(1238.0))],
    );
    assert!(objects_shown(&sends).is_empty(), "a point has no preview");
    let sends = studio_call(&mut h, view, "catalog_leave", vec![]);
    assert_eq!(objects_shown(&sends), vec![(0, false)], "gone with the list");
    let sends = studio_call(
        &mut h,
        view,
        "catalog_hover",
        vec![("kind", text("object")), ("model", number(2.0))],
    );
    assert!(objects_shown(&sends).is_empty(), "not in the catalog");
}

fn press_menu_key(h: &mut Harness) -> Vec<crate::session::Send> {
    host_dispatch(h, |h| {
        h.dispatch_player_action(&crate::sdk::PlayerActionInput {
            player: PlayerId(0),
            name: "editor_menu".into(),
            pressed: true,
        })
    })
}

#[test]
fn the_menu_key_hides_and_shows_the_studio_and_no_old_menu_is_left() {
    let (mut h, _, _) = map_editor_world("studio_hidden");
    open_editor(&mut h, "fresh");
    let sends = press_menu_key(&mut h);
    assert!(
        !sends.iter().any(|s| matches!(s.packet, Outbound::MenuShow { .. })),
        "no menu of the editor's own"
    );
    let (revision, json) = studio_state(&sends).expect("hidden");
    assert!(json.contains(r#""studio_hidden":true"#), "{json}");
    assert_eq!(revision, 1, "hiding is no change of the document");
    let sends = press_menu_key(&mut h);
    let (_, json) = studio_state(&sends).expect("shown");
    assert!(json.contains(r#""studio_hidden":false"#), "{json}");
}

// An object, a vehicle and a spawn point where the player stands.
fn mixed_map(session: &mut Session, dir: &std::path::Path, map: &str) {
    let [x, y, z] = session.api().player(PlayerId(0)).expect("player").pos;
    std::fs::write(
        dir.join("maps").join(format!("{map}.toml")),
        format!(
            "version = 1
[[object]]
id = \"o1\"
model = 1238
pos = [{x}, {y}, {z}]
rot = [0.0, 0.0, 0.0]
[[vehicle]]
id = \"v2\"
model = 411
pos = [{x}, {y}, {z}]
[[point]]
id = \"p3\"
kind = \"spawn\"
pos = [{x}, {y}, {z}]
"
        ),
    )
    .expect("fixture");
}

// The answer to the last edit: its field and why it was refused, if it was.
fn studio_answer(sends: &[crate::session::Send]) -> Option<String> {
    studio_snapshot(sends, "result").map(|(_, json)| json)
}

#[test]
fn the_editor_shows_a_point_by_its_kind_and_keeps_its_heading_only() {
    let (mut h, dir, _) = map_editor_world("point_previews");
    let [x, y, z] = h.session.api().player(PlayerId(0)).expect("player").pos;
    let kinds = ["spawn", "vehicle_spawn", "checkpoint", "zone"];
    let mut map = String::from("version = 1\n");
    for (i, kind) in kinds.iter().enumerate() {
        let n = i + 1;
        map += &format!("[[point]]\nid = \"p{n}\"\nkind = \"{kind}\"\npos = [{x:?}, {y:?}, {z:?}]\nheading = {n}0.0\n");
    }
    let path = dir.join("maps").join("points.toml");
    std::fs::write(&path, map).expect("fixture");
    let vehicles_before = h.session.api().vehicles().len();
    let sends = open_editor(&mut h, "points");
    let view = studio_of(&sends).expect("opened");
    assert_eq!(
        objects_shown(&sends)
            .iter()
            .filter(|shown| **shown == (1318, true))
            .count(),
        4,
        "an arrow for a checkpoint and a zone point, and two for a spawn: its handle and its facing"
    );
    assert_eq!(
        h.session.api().vehicles().len() - vehicles_before,
        1,
        "a vehicle spawn point is a vehicle"
    );

    let sends = studio_call(&mut h, view, "select", vec![("id", text("p2"))]);
    assert!(
        sends.iter().any(|s| matches!(
            s.packet,
            Outbound::EditState {
                selected_kind: EDIT_KIND_VEHICLE,
                ..
            }
        )),
        "the tool selects the vehicle"
    );
    let (_, json) = studio_snapshot(&sends, "inspector").expect("the point's");
    assert!(
        json.contains(r#"{"group":"Rotation","label":"Heading""#),
        "a row of its own, not the Z of a triple: {json}"
    );
    for id in ["p1", "p2"] {
        studio_call(&mut h, view, "select", vec![("id", text(id))]);
        let sends = studio_call(
            &mut h,
            view,
            "set_field",
            vec![("id", text(id)), ("field", text("rz")), ("number", number(180.0))],
        );
        let answer = studio_answer(&sends).expect("an answer");
        assert!(answer.contains(r#""error":false"#), "{id}: {answer}");
        studio_action(&mut h, view, "undo", vec![]);
    }
    studio_action(&mut h, view, "duplicate", vec![]);
    studio_action(&mut h, view, "undo", vec![]);
    assert_eq!(
        h.session.api().vehicles().len() - vehicles_before,
        1,
        "a duplicate taken back leaves no vehicle"
    );

    studio_action(&mut h, view, "save", vec![]);
    let saved: toml::Table = std::fs::read_to_string(&path).expect("saved").parse().expect("toml");
    let points = saved["point"].as_array().expect("points");
    assert_eq!(points.len(), kinds.len());
    for (i, point) in points.iter().enumerate() {
        let heading = &point["heading"];
        let heading = heading.as_float().or(heading.as_integer().map(|v| v as f64));
        assert_eq!(point["kind"].as_str(), Some(kinds[i]));
        assert_eq!(heading, Some((i + 1) as f64 * 10.0), "the preview is not in the map");
        assert!(point.get("model").is_none() && point.get("rot").is_none());
    }
    assert!(saved.get("object").is_none() && saved.get("vehicle").is_none());

    let sends = studio_action(&mut h, view, "end", vec![]);
    assert_eq!(edit_active(&sends), Some(false));
    assert_eq!(
        h.session.api().vehicles().len(),
        vehicles_before,
        "the session takes its vehicles"
    );
}

#[test]
fn the_studio_inspector_edits_one_field_through_the_checks_of_the_forms() {
    let (mut h, dir, _) = map_editor_world("studio_inspector");
    mixed_map(&mut h.session, &dir, "mixed");
    let sends = open_editor(&mut h, "mixed");
    let view = studio_of(&sends).expect("opened");
    let (_, json) = studio_snapshot(&sends, "inspector").expect("the inspector");
    assert_eq!(json, r#"{"id":false}"#, "nothing selected");

    let sends = studio_call(&mut h, view, "select", vec![("id", text("o1"))]);
    let (_, json) = studio_snapshot(&sends, "inspector").expect("the object's");
    assert!(
        json.contains(r#""attrs":false"#)
            && json.contains(r#""axis":"x","group":"Position","label":"X","max":6000,"min":-6000,"name":"x""#)
            && json.contains(r#""name":"rz""#),
        "{json}"
    );
    let mut set = |args: Vec<(&str, crate::sdk::ViewValue)>| {
        let sends = studio_call(&mut h, view, "set_field", args);
        (
            studio_answer(&sends).expect("an answer"),
            studio_state(&sends).map(|(revision, _)| revision),
            objects_shown(&sends),
        )
    };
    let (answer, revision, shown) = set(vec![("id", text("o1")), ("field", text("z")), ("number", number(50.0))]);
    assert!(
        answer.contains(r#""error":false"#) && answer.contains(r#""field":"z""#),
        "{answer}"
    );
    assert_eq!(revision, Some(2), "an edit changes the document");
    assert!(!shown.is_empty(), "the object moves");
    for (args, why) in [
        (
            vec![("id", text("o1")), ("field", text("z")), ("number", number(5000.0))],
            "from -200 to 4000",
        ),
        (
            vec![("id", text("o1")), ("field", text("z")), ("text", text("5"))],
            "a number",
        ),
        (
            vec![("id", text("o1")), ("field", text("color1")), ("number", number(1.0))],
            "it has no color1",
        ),
        (
            vec![("id", text("v2")), ("field", text("color1")), ("number", number(1.0))],
            "select it first",
        ),
    ] {
        let (answer, revision, _) = set(args);
        assert!(answer.contains(why), "{answer}");
        assert_eq!(revision, None, "a refused edit changes nothing");
    }
    let (answer, revision, _) = set(vec![("id", text("o1")), ("field", text("z")), ("number", number(50.0))]);
    assert!(answer.contains(r#""error":false"#), "the same value: {answer}");
    assert_eq!(revision, None, "and no change");

    studio_call(&mut h, view, "select", vec![("id", text("v2"))]);
    let mut set = |args: Vec<(&str, crate::sdk::ViewValue)>| {
        let sends = studio_call(&mut h, view, "set_field", args);
        (
            studio_answer(&sends).expect("an answer"),
            studio_snapshot(&sends, "inspector").map(|(_, json)| json),
        )
    };
    let (answer, inspector) = set(vec![
        ("id", text("v2")),
        ("field", text("color1")),
        ("number", number(5.0)),
    ]);
    assert!(answer.contains(r#""error":false"#), "{answer}");
    assert!(
        inspector
            .expect("the new value shows")
            .contains(r#""name":"color1","type":"number","value":5"#),
        "the canonical value"
    );
    for (args, why) in [
        (
            vec![("id", text("v2")), ("field", text("color1")), ("number", number(1.5))],
            "a whole number",
        ),
        (
            vec![("id", text("v2")), ("field", text("components")), ("text", text("a b"))],
            "parts are ids",
        ),
        (
            vec![("id", text("v2")), ("field", text("siren")), ("text", text("loud"))],
            "one of",
        ),
        (
            vec![("id", text("v2")), ("field", text("locked")), ("number", number(1.0))],
            "on or off",
        ),
    ] {
        let (answer, inspector) = set(args);
        assert!(answer.contains(why), "{answer}");
        assert!(inspector.is_none(), "{answer}: nothing changed");
    }
    let (answer, inspector) = set(vec![
        ("id", text("v2")),
        ("field", text("siren")),
        ("text", text("yes")),
    ]);
    assert!(answer.contains(r#""error":false"#), "{answer}");
    assert!(inspector.expect("shows").contains(r#""name":"siren","options""#));
    let (answer, _) = set(vec![
        ("id", text("v2")),
        ("field", text("locked")),
        ("flag", crate::sdk::ViewValue::Boolean(true)),
    ]);
    assert!(answer.contains(r#""error":false"#), "{answer}");

    let sends = studio_call(&mut h, view, "undo", vec![]);
    let (_, json) = studio_snapshot(&sends, "inspector").expect("the undo shows");
    assert!(
        json.contains(r#""name":"locked","type":"flag","value":false"#),
        "{json}"
    );
}

#[test]
fn the_studio_edits_attributes_and_acts_on_the_selection_only() {
    let (mut h, dir, _) = map_editor_world("studio_attrs");
    mixed_map(&mut h.session, &dir, "mixed");
    let sends = open_editor(&mut h, "mixed");
    let view = studio_of(&sends).expect("opened");
    studio_call(&mut h, view, "select", vec![("id", text("p3"))]);
    let mut attr = |action: &str, args: Vec<(&str, crate::sdk::ViewValue)>| {
        let sends = studio_call(&mut h, view, action, args);
        (
            studio_answer(&sends).expect("an answer"),
            studio_snapshot(&sends, "inspector").map(|(_, json)| json),
        )
    };
    let (answer, inspector) = attr(
        "set_attr",
        vec![("id", text("p3")), ("key", text("team")), ("value", text("2"))],
    );
    assert!(
        answer.contains(r#""error":false"#) && answer.contains(r#""field":"attr:team""#),
        "{answer}"
    );
    assert!(inspector.expect("shows").contains(r#""attrs":[["team","2"]]"#));
    for (args, why) in [
        (
            vec![("id", text("p3")), ("key", text("2team")), ("value", text("1"))],
            "a name is",
        ),
        (
            vec![("id", text("p3")), ("key", text("order")), ("value", text("  "))],
            "a value",
        ),
        (
            vec![("id", text("o1")), ("key", text("team")), ("value", text("1"))],
            "has attributes",
        ),
    ] {
        let (answer, inspector) = attr("set_attr", args);
        assert!(answer.contains(why) && inspector.is_none(), "{answer}");
    }
    let (answer, inspector) = attr("remove_attr", vec![("id", text("p3")), ("key", text("team"))]);
    assert!(answer.contains(r#""error":false"#), "{answer}");
    assert!(inspector.expect("shows").contains(r#""attrs":[]"#));

    let sends = studio_call(&mut h, view, "delete", vec![("id", text("o1"))]);
    assert!(studio_state(&sends).is_none(), "not the selection: nothing");
    let sends = studio_call(&mut h, view, "duplicate", vec![("id", text("p3"))]);
    let (_, json) = studio_state(&sends).expect("a copy");
    assert!(
        json.contains(r#""point":2"#) && json.contains(r#""selected":{"id":"p4""#),
        "{json}"
    );
    let sends = studio_call(&mut h, view, "delete", vec![("id", text("p4"))]);
    let (_, json) = studio_state(&sends).expect("gone");
    assert!(
        json.contains(r#""point":1"#) && json.contains(r#""selected":false"#),
        "{json}"
    );

    studio_call(&mut h, view, "select", vec![("id", text("o1"))]);
    let sends = studio_call(&mut h, view, "attach_begin", vec![("id", text("o1"))]);
    let (_, json) = studio_state(&sends).expect("the pick");
    assert!(json.contains(r#""pick_parent":true"#), "{json}");
    let sends = studio_call(&mut h, view, "attach_cancel", vec![]);
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::EditState { pick_parent: false, .. })),
        "the tool leaves the pick"
    );
    let (_, json) = studio_state(&sends).expect("no pick");
    assert!(json.contains(r#""pick_parent":false"#), "{json}");

    let sends = studio_call(&mut h, view, "set_interior", vec![("interior", number(3.0))]);
    assert!(studio_answer(&sends).expect("an answer").contains(r#""error":false"#));
    let (_, json) = studio_state(&sends).expect("the interior");
    assert!(json.contains(r#""interior":3"#), "{json}");
}

#[test]
fn the_studio_tree_picks_a_parent_with_the_checks_of_the_world() {
    let (mut h, dir, _) = map_editor_world("studio_attach");
    cones_map(&dir, "three", 3);
    let sends = open_editor(&mut h, "three");
    let view = studio_of(&sends).expect("opened");
    studio_call(&mut h, view, "select", vec![("id", text("o1"))]);
    let attach = |h: &mut Harness| {
        let sends = studio_call(h, view, "attach_begin", vec![("id", text("o1"))]);
        let (_, json) = studio_state(&sends).expect("the pick shows");
        assert!(json.contains(r#""pick_parent":true"#), "{json}");
    };
    attach(&mut h);
    let sends = studio_call(&mut h, view, "tree_page", vec![("group", text("object"))]);
    let (_, json) = studio_snapshot(&sends, "tree").expect("a page");
    assert!(json.contains(r#""picking":true"#), "{json}");
    assert!(
        json.contains(r#"{"id":"o1","kind":"object","name":"trafficcone","off":true}"#)
            && json.contains(r#"{"depth":1,"id":"o2","kind":"object","name":"trafficcone","off":true}"#)
            && json.contains(r#"{"id":"o3","kind":"object","name":"trafficcone"}"#),
        "itself and what hangs on it cannot carry it: {json}"
    );

    let sends = studio_call(&mut h, view, "attach_to", vec![("id", text("o2"))]);
    assert!(
        messages(&sends).iter().any(|m| m.contains("cannot hang on itself")),
        "{:?}",
        messages(&sends)
    );
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::EditState { pick_parent: false, .. })),
        "the tool leaves the pick"
    );
    let (_, json) = studio_state(&sends).expect("the end of the pick shows");
    assert!(
        json.contains(r#""pick_parent":false"#) && json.contains(r#""parent":false"#),
        "{json}"
    );
    let sends = studio_call(&mut h, view, "attach_to", vec![("id", text("o3"))]);
    assert!(studio_state(&sends).is_none(), "no pick, no attach");

    attach(&mut h);
    let sends = studio_call(&mut h, view, "attach_to", vec![("id", text("o3"))]);
    let (revision, json) = studio_state(&sends).expect("attached");
    assert_eq!(revision, 2, "an attach changes the document");
    assert!(
        json.contains(r#""selected":{"id":"o1","kind":"object","name":"trafficcone","parent":"o3"}"#)
            && json.contains(r#""pick_parent":false"#),
        "{json}"
    );
}
