//! The map editor and its Studio: the session, the scene list, the library, the inspector.

use super::*;
use crate::event::StudioValueArg;
use crate::protocol::{
    COLSHAPE_BOX, COLSHAPE_SPHERE, EDIT_COMMIT, EDIT_KIND_COLSHAPE, EDIT_KIND_GANG_ZONE, EDIT_KIND_OBJECT,
    EDIT_KIND_VEHICLE, EDIT_SELECT, STUDIO_ATTACH_TO, STUDIO_CATALOG_GAME, STUDIO_CATALOG_NONE, STUDIO_CATALOG_VEHICLE,
    STUDIO_FORM_ATTRS, STUDIO_FORM_DETACH, STUDIO_OPEN, STUDIO_PICKING, STUDIO_ROWS, STUDIO_SET_ATTR, STUDIO_SET_FIELD,
    STUDIO_SETTING, STUDIO_SOURCE_BUILDING, STUDIO_SOURCE_EFFECT, STUDIO_SOURCE_GAME, STUDIO_SOURCE_LOGIC,
    STUDIO_SOURCE_PICKUP, STUDIO_SOURCE_VEHICLE, STUDIO_UNSAVED, StudioFieldValue, StudioFormHead, StudioItem,
    StudioModels, StudioRow, StudioRowsHead, StudioState, StudioText, StudioValue,
};
use crate::test_support::Harness;

// The shipped editor over its own copy, with one player spawned; the token is that player's.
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
    for file in ["resource.toml", "server.lua"] {
        std::fs::copy(source.join(file), dir.join(file)).expect("fixture");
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

// `editor 0 <map>`: the session and its Studio open at once, unless a newer autosave asks first.
fn open_editor(h: &mut Harness, map: &str) -> Vec<crate::session::Send> {
    crate::event_dispatch::console_command(&mut h.session, &mut h.host, &format!("editor 0 {map}")).expect("held")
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

// A Studio action as the core passes it on to the session's resource.
fn studio_do(
    h: &mut Harness,
    action: &'static str,
    target: &str,
    key: &str,
    value: StudioValueArg,
) -> Vec<crate::session::Send> {
    studio_event(
        h,
        crate::event::StudioAction {
            action,
            target: target.into(),
            key: key.into(),
            value,
            models: Vec::new(),
            pos: [0.0; 3],
            rot: [0.0; 3],
        },
    )
}

fn studio_event(h: &mut Harness, action: crate::event::StudioAction) -> Vec<crate::session::Send> {
    host_dispatch(h, |h| {
        h.dispatch_studio_event(&crate::event::StudioEvent {
            player: PlayerId(0),
            action,
        })
    })
}

fn act(h: &mut Harness, action: &'static str) -> Vec<crate::session::Send> {
    studio_do(h, action, "", "", StudioValueArg::None)
}

fn on(h: &mut Harness, action: &'static str, id: &str) -> Vec<crate::session::Send> {
    studio_do(h, action, id, "", StudioValueArg::None)
}

// A library entry placed at the player's position.
fn place(h: &mut Harness, key: &str) -> Vec<crate::session::Send> {
    let pos = h.session.api().player(PlayerId(0)).expect("player").pos;
    studio_event(
        h,
        crate::event::StudioAction {
            action: "place",
            target: String::new(),
            key: key.into(),
            value: StudioValueArg::None,
            models: Vec::new(),
            pos: [pos[0] + 5.0, pos[1], pos[2]],
            rot: [0.0, 0.0, 90.0],
        },
    )
}

fn set_field(h: &mut Harness, id: &str, key: &str, value: StudioValueArg) -> Vec<crate::session::Send> {
    studio_do(h, "set_field", id, key, value)
}

fn state_of(sends: &[crate::session::Send]) -> Option<StudioState> {
    sends.iter().rev().find_map(|s| match &s.packet {
        Outbound::StudioState { state, .. } => Some((**state).clone()),
        _ => None,
    })
}

// The last whole form: its head and items, from its parts.
fn form_of(sends: &[crate::session::Send]) -> Option<(StudioFormHead, Vec<StudioItem>)> {
    let mut last = None;
    let mut items = Vec::new();
    for send in sends {
        if let Outbound::StudioForm { form, .. } = &send.packet {
            if form.part == 0 {
                items.clear();
            }
            items.extend(form.items.iter().cloned());
            if form.part + 1 == form.parts {
                last = Some((form.head.clone(), items.clone()));
            }
        }
    }
    last
}

fn rows_of(sends: &[crate::session::Send]) -> Option<(StudioRowsHead, Vec<StudioRow>)> {
    let mut last = None;
    let mut rows = Vec::new();
    for send in sends {
        if let Outbound::StudioRows { rows: part, .. } = &send.packet {
            if part.part == 0 {
                rows.clear();
            }
            rows.extend(part.rows.iter().cloned());
            if part.part + 1 == part.parts {
                last = Some((part.head.clone(), rows.clone()));
            }
        }
    }
    last
}

// The answer to the action: its key, whether it was applied, and the text. Notes are not answers.
fn answer_of(sends: &[crate::session::Send]) -> Option<(String, bool, String)> {
    sends.iter().rev().find_map(|s| match &s.packet {
        Outbound::StudioAnswer { key, ok, text, .. } if key != "note" => Some((key.clone(), *ok, text.clone())),
        _ => None,
    })
}

fn notes(sends: &[crate::session::Send]) -> Vec<String> {
    sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::StudioAnswer { key, text, .. } if key == "note" => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn field<'a>(items: &'a [StudioItem], key: &str) -> Option<&'a StudioFieldValue> {
    items.iter().find_map(|item| match item {
        StudioItem::Field { key: k, value, .. } if k == key => Some(value),
        _ => None,
    })
}

fn group_count(state: &StudioState, key: &str) -> u32 {
    state.groups.iter().find(|g| g.key == key).map_or(0, |g| g.count)
}

fn edit_active(sends: &[crate::session::Send]) -> Option<bool> {
    sends.iter().rev().find_map(|s| match s.packet {
        Outbound::EditState { active, .. } => Some(active),
        _ => None,
    })
}

#[test]
fn the_editor_opens_its_session_with_the_studio_at_once() {
    let (mut h, _, _) = map_editor_world("studio_start");
    let sends = open_editor(&mut h, "fresh");
    assert_eq!(edit_active(&sends), Some(true), "no page to wait for");
    let state = state_of(&sends).expect("the Studio opens");
    assert_eq!(state.flags & STUDIO_OPEN, STUDIO_OPEN);
    assert_eq!(
        (state.title.as_str(), state.rev, state.selected.as_str()),
        ("fresh", 1, "")
    );
    assert_eq!(
        state.sources,
        STUDIO_SOURCE_GAME
            | STUDIO_SOURCE_VEHICLE
            | STUDIO_SOURCE_PICKUP
            | STUDIO_SOURCE_LOGIC
            | STUDIO_SOURCE_EFFECT
            | STUDIO_SOURCE_BUILDING
            | crate::protocol::STUDIO_SOURCE_MODEL
    );
    assert_eq!(state.groups.len(), 12, "a group a kind");
    assert!(state.hint.contains("library"), "{}", state.hint);
    let (head, items) = form_of(&sends).expect("an empty inspector");
    assert!(head.id.is_empty() && items.is_empty());
    assert!(
        !sends.iter().any(|s| matches!(s.packet, Outbound::ViewOpen { .. })),
        "no page of the resource's own"
    );
}

#[test]
fn the_studio_proposes_and_the_session_decides() {
    let (mut h, dir, _) = map_editor_world("studio_actions");
    let [x, y, z] = h.session.api().player(PlayerId(0)).expect("player").pos;
    std::fs::write(
        dir.join("maps").join("one.toml"),
        format!("version = 1\n[[object]]\nid = \"o1\"\nmodel = 1238\npos = [{x}, {y}, {z}]\nrot = [0.0, 0.0, 0.0]\n"),
    )
    .expect("fixture");
    let sends = open_editor(&mut h, "one");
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

    studio_do(&mut h, "setting", "", "grid", StudioValueArg::Number(0.5));
    let sends = studio_do(&mut h, "setting", "", "angle", StudioValueArg::Number(5.0));
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::EditState { grid, angle, .. } if grid == 0.5 && angle == 5.0)),
        "the tool gets the steps"
    );
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("angle".into(), true)));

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
    let state = state_of(&sends).expect("the selection shows");
    assert_eq!(
        (state.rev, state.selected.as_str()),
        (1, "o1"),
        "a selection is no change"
    );
    let (head, items) = form_of(&sends).expect("its form");
    assert_eq!(
        (head.id.as_str(), head.catalog, head.model),
        ("o1", STUDIO_CATALOG_GAME, 1238)
    );
    assert_eq!(head.flags & STUDIO_FORM_ATTRS, 0, "an object has no attributes");
    assert!(matches!(
        field(&items, "x"),
        Some(StudioFieldValue::Number { axis: 1, min, .. }) if *min == -6000.0
    ));
    let sends = edit(2, EDIT_COMMIT, rev, [x + 2.0, y, z]);
    let state = state_of(&sends).expect("the move shows");
    assert_eq!((state.rev, state.undo), (2, 1));
    assert_ne!(state.flags & STUDIO_UNSAVED, 0);

    let state = state_of(&act(&mut h, "undo")).expect("the undo shows");
    assert_eq!((state.rev, state.undo, state.redo), (3, 0, 1));
    let sends = act(&mut h, "exit");
    assert!(
        sends.iter().any(|s| matches!(s.packet, Outbound::DialogShow { .. })),
        "a changed map asks first"
    );
    assert_ne!(player_world(&mut h.session), 0);
    let sends = act(&mut h, "save");
    assert_eq!(state_of(&sends).expect("saved").flags & STUDIO_UNSAVED, 0);
    assert!(
        notes(&sends).iter().any(|n| n.contains("saved one")),
        "{:?}",
        notes(&sends)
    );
    let sends = act(&mut h, "exit");
    assert_eq!(edit_active(&sends), Some(false), "a saved map ends at once");
    assert_eq!(player_world(&mut h.session), 0);
}

#[test]
fn a_resource_model_opens_places_and_saves_by_its_name() {
    let (mut h, dir, _) = map_editor_world("resource_model");
    let props = dir.parent().expect("tag").join("props");
    std::fs::create_dir_all(&props).expect("fixture");
    std::fs::write(
        props.join("resource.toml"),
        "name = \"props\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n[models.crate]\nmesh = \"crate.glb\"\nbase = 3095\n",
    )
    .expect("fixture");
    std::fs::write(props.join("s.lua"), "").expect("fixture");
    std::fs::write(props.join("crate.glb"), crate::resource_models::sample_glb()).expect("fixture");
    let props_id = h
        .run_in_dispatch(|h| h.start_resource_from_dir(&props))
        .0
        .expect("props starts");
    let number = h.session.api().resource_model("props", "crate").expect("running");

    let [x, y, z] = h.session.api().player(PlayerId(0)).expect("player").pos;
    std::fs::write(
        dir.join("maps").join("yard.toml"),
        format!(
            "version = 1\n[[object]]\nid = \"o1\"\nmodel = \"props/crate\"\npos = [{x}, {y}, {z}]\nrot = [0.0, 0.0, 0.0]\n\
             [[object]]\nid = \"o2\"\nmodel = 1238\nparent = \"o1\"\npos = [0.0, 0.0, 1.0]\nrot = [0.0, 0.0, 0.0]\n"
        ),
    )
    .expect("fixture");
    let sends = open_editor(&mut h, "yard");
    assert!(objects_shown(&sends).contains(&(number, true)), "shown by its number");
    let (_, rows) = rows_of(&studio_do(&mut h, "rows", "", "object", StudioValueArg::Integer(0))).expect("rows");
    let row = rows.iter().find(|r| r.id == "o1").expect("its row");
    assert_eq!(
        (row.catalog, row.model),
        (crate::protocol::STUDIO_CATALOG_MODEL, number)
    );

    let sends = place(&mut h, "model:props/crate");
    assert!(objects_shown(&sends).contains(&(number, true)), "{:?}", notes(&sends));
    assert!(
        answer_of(&place(&mut h, "model:props/none")).is_some_and(|a| !a.1),
        "an unknown model is refused"
    );

    // A resource model's number is valid for its run only: a map never holds it, so the game source refuses it.
    let game_key = format!("game:{number}");
    assert!(
        answer_of(&place(&mut h, &game_key)).is_some_and(|a| !a.1),
        "placed by number"
    );
    on(&mut h, "select", "o1");
    assert!(
        answer_of(&studio_do(&mut h, "replace", "o1", &game_key, StudioValueArg::None)).is_some_and(|a| !a.1),
        "replaced by number"
    );

    act(&mut h, "save");
    let text = std::fs::read_to_string(dir.join("maps").join("yard.toml")).expect("saved");
    assert_eq!(text.matches("model = \"props/crate\"").count(), 2, "{text}");

    // With its resource stopped, a replace cannot bring the entity back as it was: it is refused and the record stays.
    h.run_in_dispatch(|h| h.stop_resource(props_id)).0.expect("props stops");
    on(&mut h, "select", "o1");
    let sends = studio_do(&mut h, "replace", "o1", "game:1238", StudioValueArg::None);
    assert!(answer_of(&sends).is_some_and(|a| !a.1), "{:?}", notes(&sends));
    let rows = rows_of(&studio_do(&mut h, "rows", "", "object", StudioValueArg::Integer(0)))
        .expect("rows")
        .1;
    assert!(rows.iter().any(|r| r.id == "o1"), "the record stays");
    // What hangs on it is refused too: its new copy would hang on an object that went.
    on(&mut h, "select", "o2");
    let sends = studio_do(&mut h, "replace", "o2", "game:1237", StudioValueArg::None);
    assert!(answer_of(&sends).is_some_and(|a| !a.1), "{:?}", notes(&sends));
    let rows = rows_of(&studio_do(&mut h, "rows", "", "object", StudioValueArg::Integer(0)))
        .expect("rows")
        .1;
    assert!(rows.iter().any(|r| r.id == "o2"), "the attached record stays");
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
fn the_studio_scene_list_comes_in_bounded_pages() {
    let (mut h, dir, _) = map_editor_world("studio_tree");
    cones_map(&dir, "big", 2000);
    // A map at the objects' limit: about a second of its load in an unoptimized build, a fifth in a release one.
    let _limit = crate::resource::dispatch::test_time_limit(Duration::from_secs(10));
    let sends = open_editor(&mut h, "big");
    let state = state_of(&sends).expect("the session");
    assert_eq!((group_count(&state, "object"), group_count(&state, "blip")), (2000, 0));

    let mut page = |group: &str, page: i64, around: &str| {
        let sends = studio_do(&mut h, "rows", around, group, StudioValueArg::Integer(page));
        rows_of(&sends)
    };
    let (head, rows) = page("object", 0, "").expect("the first page");
    assert_eq!((head.total, head.page, rows.len()), (2000, 0, 50));
    assert_eq!(
        (
            rows[0].id.as_str(),
            rows[0].catalog,
            rows[0].model,
            rows[0].name.as_str()
        ),
        ("o1", STUDIO_CATALOG_GAME, 1238, ""),
        "the client names it by its model"
    );
    assert_eq!(
        (rows[1].id.as_str(), rows[1].depth),
        ("o2", 1),
        "the child right after its parent"
    );
    let (head, rows) = page("object", 99, "").expect("past the end");
    assert_eq!(head.page, 39);
    assert_eq!(rows.last().map(|r| r.id.as_str()), Some("o2000"));
    let (head, _) = page("", 0, "o1234").expect("the page of one");
    assert_eq!(
        (head.group.as_str(), head.page, head.around.as_str()),
        ("object", 24, "o1234")
    );
    assert!(page("nope", 0, "").is_none(), "no such group");
    assert!(page("", 0, "o9999").is_none(), "no such entity");

    let mut search = |text: &str, models: Vec<u16>| {
        let sends = studio_event(
            &mut h,
            crate::event::StudioAction {
                action: "search",
                target: String::new(),
                key: String::new(),
                value: StudioValueArg::Text(text.into()),
                models,
                pos: [0.0; 3],
                rot: [0.0; 3],
            },
        );
        rows_of(&sends)
    };
    let (head, rows) = search("O1999", vec![]).expect("by id");
    assert!(head.search && head.total == 1 && rows[0].id == "o1999");
    let (head, rows) = search("cone", vec![1238]).expect("by the models the client found by the name");
    assert_eq!((head.total, rows.len()), (2000, 50));
    let (head, _) = search("1238", vec![]).expect("by the model's number");
    assert_eq!(head.total, 2000);
    let (head, _) = search("cone", vec![]).expect("the name is the client's");
    assert_eq!(head.total, 0);
    assert!(search("  ", vec![]).is_none());
}

#[test]
fn a_new_entity_takes_no_id_a_building_removal_of_the_map_holds() {
    let (mut h, dir, _) = map_editor_world("studio_removal_ids");
    std::fs::write(
        dir.join("maps").join("lot.toml"),
        concat!(
            "version = 1
[[building_removal]]
id = \"o1\"
model = 17697
pos = [2494.3, -1696.2, 17.1]
radius = 2
",
            // A tail past what a number holds whole takes no part in the count.
            "[[building_removal]]
id = \"removal100000000000000000000\"
pos = [2494.3, -1696.2, 17.1]
radius = 2
",
        ),
    )
    .expect("fixture");
    open_editor(&mut h, "lot");
    let sends = place(&mut h, "game:1238");
    assert_eq!(state_of(&sends).expect("added").selected, "o2", "past the removal's id");
    crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor_end 0").expect("held");
    let draft = std::fs::read_to_string(dir.join("maps").join(".autosave").join("lot.toml")).expect("draft");
    let doc = crate::maps::parse_document(&draft.parse::<toml::Table>().expect("toml")).expect("the draft is valid");
    assert_eq!((doc.objects.len(), doc.building_removals.len()), (1, 2));
}

#[test]
fn a_saved_map_lists_every_kind_by_id() {
    let (mut h, dir, _) = map_editor_world("studio_save_order");
    let ids: Vec<String> = [7, 3, 11, 1, 9, 5, 12, 2, 8, 4, 10, 6]
        .iter()
        .map(|n| format!("{n:02}"))
        .collect();
    let mut text = String::from("version = 1\n");
    for id in &ids {
        text += &format!("[[effect]]\nid = \"e{id}\"\npreset = \"flare\"\npos = [2494.3, -1696.2, 17.1]\n");
        text += &format!(
            "[[building_removal]]\nid = \"r{id}\"\nmodel = 17697\npos = [2494.3, -1696.2, 17.1]\nradius = 2\n"
        );
    }
    std::fs::write(dir.join("maps").join("order.toml"), text).expect("fixture");
    open_editor(&mut h, "order");
    place(&mut h, "game:1238");
    act(&mut h, "save");
    let saved = std::fs::read_to_string(dir.join("maps").join("order.toml")).expect("saved");
    let doc = crate::maps::parse_document(&saved.parse::<toml::Table>().expect("toml")).expect("the map is valid");
    let effects: Vec<&str> = doc.effects.iter().map(|e| e.id.as_str()).collect();
    let removals: Vec<&str> = doc.building_removals.iter().map(|r| r.id.as_str()).collect();
    let (mut want_effects, mut want_removals) = (effects.clone(), removals.clone());
    want_effects.sort_unstable();
    want_removals.sort_unstable();
    assert_eq!((effects.len(), removals.len()), (12, 12));
    assert_eq!(effects, want_effects, "effects by id");
    assert_eq!(removals, want_removals, "building removals by id");
}

#[test]
fn a_new_entity_skips_an_id_the_map_holds_past_the_counted_ones() {
    let (mut h, dir, _) = map_editor_world("studio_removal_ids_wide");
    let removal = |id: &str| {
        format!("[[building_removal]]\nid = \"{id}\"\nmodel = 17697\npos = [2494.3, -1696.2, 17.1]\nradius = 2\n")
    };
    std::fs::write(
        dir.join("maps").join("wide.toml"),
        format!("version = 1\n{}{}", removal("o999999999"), removal("o1000000000")),
    )
    .expect("fixture");
    open_editor(&mut h, "wide");
    let sends = place(&mut h, "game:1238");
    assert_eq!(state_of(&sends).expect("added").selected, "o1000000001");
}

#[test]
fn the_studio_places_from_its_library_and_selects_from_its_list() {
    let (mut h, _, _) = map_editor_world("studio_add");
    open_editor(&mut h, "fresh");
    let sends = place(&mut h, "game:1238");
    let state = state_of(&sends).expect("added");
    assert_eq!(
        (state.rev, state.selected.as_str()),
        (2, "o1"),
        "a placement changes the document"
    );
    assert_eq!(answer_of(&sends), Some(("place".into(), true, "Placed o1".into())));
    let (at, turned) = h
        .session
        .api()
        .object_pose(crate::sdk::ObjectId(1))
        .expect("the object");
    let [x, _, _] = h.session.api().player(PlayerId(0)).expect("player").pos;
    assert_eq!((at[0], turned[2]), (x + 5.0, 90.0), "where the player proposed");

    let refused = |h: &mut Harness, key: &str| {
        let sends = place(h, key);
        let (answer_key, ok, why) = answer_of(&sends).expect("an answer");
        assert!(answer_key == "place" && !ok, "{key}: {why}");
        assert!(state_of(&sends).is_none(), "{key}: nothing changed");
        why
    };
    assert!(
        refused(&mut h, "game:2").contains("cannot add"),
        "the server knows no such object"
    );
    assert!(refused(&mut h, "vehicle:1238").contains("cannot add"), "not a vehicle");
    assert!(
        refused(&mut h, "logic:point.nope").contains("nothing of"),
        "no such point"
    );
    assert!(refused(&mut h, "effect:nope").contains("nothing of"), "no such preset");

    let vehicle = state_of(&place(&mut h, "vehicle:411")).expect("a vehicle").selected;
    for (key, group) in [
        ("pickup:1238", "pickup"),
        ("logic:point.spawn", "point"),
        ("logic:colshape.sphere", "colshape"),
        ("logic:label", "label"),
        ("logic:gang_zone", "gang_zone"),
        ("logic:checkpoint", "checkpoint"),
    ] {
        let state = state_of(&place(&mut h, key)).unwrap_or_else(|| panic!("{key} added"));
        assert_eq!(group_count(&state, group), 1, "{key}");
    }
    let (head, _) = form_of(&on(&mut h, "select", &vehicle)).expect("the vehicle's form");
    assert_eq!((head.catalog, head.model), (STUDIO_CATALOG_VEHICLE, 411));
    let sends = on(&mut h, "select", "o1");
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
    assert_eq!(state_of(&sends).expect("and the Studio").selected, "o1");
    assert!(state_of(&on(&mut h, "select", "x9")).is_none(), "no such entity");
}

#[test]
fn the_studio_replaces_a_model_where_the_entity_stands_in_one_step() {
    let (mut h, dir, _) = map_editor_world("studio_replace");
    cones_map(&dir, "three", 3);
    open_editor(&mut h, "three");
    on(&mut h, "select", "o1");
    let sends = studio_do(&mut h, "replace", "o1", "game:1237", StudioValueArg::None);
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("replace".into(), true)));
    let (head, _) = form_of(&sends).expect("the new model shows");
    assert_eq!((head.id.as_str(), head.model), ("o1", 1237));
    let (_, rows) = rows_of(&studio_do(&mut h, "rows", "", "object", StudioValueArg::Integer(0))).expect("a page");
    assert_eq!(
        (rows[1].id.as_str(), rows[1].depth),
        ("o2", 1),
        "what hung on it still does"
    );
    let sends = studio_do(&mut h, "replace", "o1", "vehicle:411", StudioValueArg::None);
    assert!(!answer_of(&sends).expect("refused").1, "another kind");
    let (head, _) = form_of(&act(&mut h, "undo")).expect("the undo shows");
    assert_eq!(head.model, 1238);
}

#[test]
fn a_library_key_past_any_model_is_refused_and_leaves_the_map_whole() {
    let (mut h, dir, _) = map_editor_world("studio_bad_model");
    cones_map(&dir, "three", 3);
    open_editor(&mut h, "three");
    for key in ["building:70000", "game:70000", "vehicle:-1", "pickup:1e9"] {
        let sends = place(&mut h, key);
        assert!(
            answer_of(&sends).is_some_and(|a| !a.1),
            "{key} is refused, not dropped halfway"
        );
        assert!(removals_shown(&sends).is_empty(), "{key} leaves no sphere behind");
    }
    on(&mut h, "select", "o1");
    let sends = studio_do(&mut h, "replace", "o1", "game:70000", StudioValueArg::None);
    assert!(answer_of(&sends).is_some_and(|a| !a.1), "refused");
    let (_, rows) = rows_of(&studio_do(&mut h, "rows", "", "object", StudioValueArg::Integer(0))).expect("a page");
    assert_eq!(rows.len(), 3, "the object and what hangs on it stay");
    let path = dir.join("maps").join("three.toml");
    let before = std::fs::read_to_string(&path).expect("the map");
    let sends = act(&mut h, "save");
    assert!(notes(&sends).iter().any(|n| n.contains("no unsaved changes")));
    assert_eq!(
        std::fs::read_to_string(&path).expect("the map"),
        before,
        "nothing new to write"
    );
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

#[test]
fn an_entity_with_more_attributes_than_a_form_holds_still_opens_and_keeps_them() {
    let (mut h, dir, _) = map_editor_world("studio_many_attrs");
    let mut text = String::from(
        "version = 1
[[point]]
id = \"p1\"
kind = \"spawn\"
pos = [1.0, 2.0, 3.0]
",
    );
    text += "[point.attrs]
";
    for i in 0..40 {
        text += &format!(
            "a{i:02} = {i}
"
        );
    }
    std::fs::write(dir.join("maps").join("many.toml"), text).expect("fixture");
    open_editor(&mut h, "many");
    let sends = on(&mut h, "select", "p1");
    let (head, items) = form_of(&sends).expect("the inspector opens");
    assert_eq!(head.id, "p1");
    let attrs = items
        .iter()
        .filter(|i| matches!(i, StudioItem::Attribute { .. }))
        .count();
    assert_eq!(attrs, crate::protocol::MAX_STUDIO_ATTRS);
    let sends = studio_do(&mut h, "set_attr", "p1", "a00", StudioValueArg::Text("edited".into()));
    assert_eq!(answer_of(&sends).map(|a| a.1), Some(true));
    act(&mut h, "save");
    let saved: toml::Table = std::fs::read_to_string(dir.join("maps").join("many.toml"))
        .expect("saved")
        .parse()
        .expect("toml");
    let kept = saved["point"].as_array().expect("points")[0]["attrs"]
        .as_table()
        .expect("attrs");
    assert_eq!(kept["a00"].as_str(), Some("edited"), "the map was written");
    assert_eq!(kept.len(), 40, "the ones past the form stay in the map");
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

    let sends = on(&mut h, "select", "p2");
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
    let (head, items) = form_of(&sends).expect("the point's");
    assert_eq!(
        (head.catalog, head.title.as_str()),
        (STUDIO_CATALOG_NONE, "Point vehicle_spawn")
    );
    assert!(
        items.iter().any(
            |i| matches!(i, StudioItem::Field { group, key, label, value: StudioFieldValue::Number { axis: 0, .. } }
            if group == "Rotation" && key == "rz" && label == "Heading")
        ),
        "a row of its own, not the Z of a triple: {items:?}"
    );
    for id in ["p1", "p2"] {
        on(&mut h, "select", id);
        let sends = set_field(&mut h, id, "rz", StudioValueArg::Number(180.0));
        assert_eq!(answer_of(&sends).map(|a| a.1), Some(true), "{id}");
        act(&mut h, "undo");
    }
    on(&mut h, "duplicate", "p2");
    act(&mut h, "undo");
    assert_eq!(
        h.session.api().vehicles().len() - vehicles_before,
        1,
        "a duplicate taken back leaves no vehicle"
    );

    act(&mut h, "save");
    let saved: toml::Table = std::fs::read_to_string(&path).expect("saved").parse().expect("toml");
    let points = saved["point"].as_array().expect("points");
    assert_eq!(points.len(), kinds.len());
    for (i, point) in points.iter().enumerate() {
        let heading = &point["heading"];
        let heading = heading.as_float().or(heading.as_integer().map(|v| v as f64));
        assert_eq!(point["kind"].as_str(), Some(kinds[i]));
        assert_eq!(heading, Some((i + 1) as f64 * 10.0), "the handle is not in the map");
        assert!(point.get("model").is_none() && point.get("rot").is_none());
    }
    assert!(saved.get("object").is_none() && saved.get("vehicle").is_none());

    let sends = act(&mut h, "exit");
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
    open_editor(&mut h, "mixed");
    on(&mut h, "select", "o1");
    let mut set = |key: &str, value: StudioValueArg| {
        let sends = set_field(&mut h, "o1", key, value);
        (
            answer_of(&sends).expect("an answer"),
            state_of(&sends).map(|s| s.rev),
            objects_shown(&sends),
        )
    };
    let (answer, revision, shown) = set("z", StudioValueArg::Number(50.0));
    assert_eq!((answer.0.as_str(), answer.1), ("z", true));
    assert_eq!(revision, Some(2), "an edit changes the document");
    assert!(!shown.is_empty(), "the object moves");
    for (key, value, why) in [
        ("z", StudioValueArg::Number(5000.0), "from -200 to 4000"),
        ("z", StudioValueArg::Text("5".into()), "a number"),
        ("color1", StudioValueArg::Integer(1), "it has no color1"),
    ] {
        let (answer, revision, _) = set(key, value);
        assert!(!answer.1 && answer.2.contains(why), "{answer:?}");
        assert_eq!(revision, None, "a refused edit changes nothing");
    }
    let (answer, revision, _) = set("z", StudioValueArg::Number(50.0));
    assert!(answer.1, "the same value");
    assert_eq!(revision, None, "and no change");
    let sends = set_field(&mut h, "v2", "color1", StudioValueArg::Integer(1));
    assert_eq!(answer_of(&sends).map(|a| a.2), Some("select it first".into()));

    on(&mut h, "select", "v2");
    let mut set = |key: &str, value: StudioValueArg| {
        let sends = set_field(&mut h, "v2", key, value);
        (
            answer_of(&sends).expect("an answer"),
            form_of(&sends).map(|(_, items)| items),
        )
    };
    let (answer, items) = set("color1", StudioValueArg::Integer(5));
    assert!(answer.1, "{answer:?}");
    assert!(matches!(
        field(&items.expect("the new value shows"), "color1"),
        Some(StudioFieldValue::Number { value, whole: true, .. }) if *value == 5.0
    ));
    for (key, value, why) in [
        ("color1", StudioValueArg::Number(1.5), "a whole number"),
        ("components", StudioValueArg::Text("a b".into()), "parts are ids"),
        ("siren", StudioValueArg::Text("loud".into()), "one of"),
        ("locked", StudioValueArg::Integer(1), "on or off"),
    ] {
        let (answer, items) = set(key, value);
        assert!(!answer.1 && answer.2.contains(why), "{answer:?}");
        assert!(items.is_none(), "{answer:?}: nothing changed");
    }
    let (answer, items) = set("siren", StudioValueArg::Text("yes".into()));
    assert!(answer.1, "{answer:?}");
    assert!(matches!(
        field(&items.expect("shows"), "siren"),
        Some(StudioFieldValue::Choice { value: 1, .. })
    ));
    let (answer, _) = set("locked", StudioValueArg::Toggle(true));
    assert!(answer.1, "{answer:?}");
    let (_, items) = form_of(&act(&mut h, "undo")).expect("the undo shows");
    assert!(matches!(field(&items, "locked"), Some(StudioFieldValue::Toggle(false))));
}

#[test]
fn the_studio_edits_attributes_and_acts_on_the_selection_only() {
    let (mut h, dir, _) = map_editor_world("studio_attrs");
    mixed_map(&mut h.session, &dir, "mixed");
    open_editor(&mut h, "mixed");
    on(&mut h, "select", "p3");
    let mut attr = |action: &'static str, id: &str, key: &str, value: Option<&str>| {
        let value = value.map_or(StudioValueArg::None, |v| StudioValueArg::Text(v.into()));
        let sends = studio_do(&mut h, action, id, key, value);
        (answer_of(&sends).expect("an answer"), form_of(&sends))
    };
    let (answer, form) = attr("set_attr", "p3", "team", Some("2"));
    assert_eq!((answer.0.as_str(), answer.1), ("attr:team", true));
    let (head, items) = form.expect("shows");
    assert_ne!(head.flags & STUDIO_FORM_ATTRS, 0);
    assert!(items.contains(&StudioItem::Attribute {
        key: "team".into(),
        value: "2".into()
    }));
    for (id, key, value, why) in [
        ("p3", "2team", "1", "a name is"),
        ("p3", "order", "  ", "a value"),
        ("o1", "team", "1", "has attributes"),
    ] {
        let (answer, form) = attr("set_attr", id, key, Some(value));
        assert!(!answer.1 && answer.2.contains(why) && form.is_none(), "{answer:?}");
    }
    let (answer, form) = attr("remove_attr", "p3", "team", None);
    assert!(answer.1, "{answer:?}");
    assert!(
        !form
            .expect("shows")
            .1
            .iter()
            .any(|i| matches!(i, StudioItem::Attribute { .. }))
    );

    assert!(
        state_of(&on(&mut h, "delete", "o1")).is_none(),
        "not the selection: nothing"
    );
    let state = state_of(&on(&mut h, "duplicate", "p3")).expect("a copy");
    assert_eq!((group_count(&state, "point"), state.selected.as_str()), (2, "p4"));
    let state = state_of(&on(&mut h, "delete", "p4")).expect("gone");
    assert_eq!((group_count(&state, "point"), state.selected.as_str()), (1, ""));

    on(&mut h, "select", "o1");
    let state = state_of(&on(&mut h, "attach_begin", "o1")).expect("the pick");
    assert_ne!(state.flags & STUDIO_PICKING, 0);
    let sends = act(&mut h, "attach_cancel");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::EditState { pick_parent: false, .. })),
        "the tool leaves the pick"
    );
    assert_eq!(state_of(&sends).expect("no pick").flags & STUDIO_PICKING, 0);

    let sends = studio_do(&mut h, "setting", "", "interior", StudioValueArg::Integer(3));
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("interior".into(), true)));
    assert_eq!(state_of(&sends).expect("the interior").interior, 3);
}

#[test]
fn the_studio_list_picks_a_parent_with_the_checks_of_the_world() {
    let (mut h, dir, _) = map_editor_world("studio_attach");
    cones_map(&dir, "three", 3);
    open_editor(&mut h, "three");
    on(&mut h, "select", "o1");
    let attach = |h: &mut Harness| {
        let state = state_of(&on(h, "attach_begin", "o1")).expect("the pick shows");
        assert_ne!(state.flags & STUDIO_PICKING, 0);
    };
    attach(&mut h);
    let (_, rows) = rows_of(&studio_do(&mut h, "rows", "", "object", StudioValueArg::Integer(0))).expect("a page");
    let off: Vec<(&str, bool)> = rows.iter().map(|r| (r.id.as_str(), r.off)).collect();
    assert_eq!(
        off,
        vec![("o1", true), ("o2", true), ("o3", false)],
        "itself and what hangs on it cannot carry it"
    );

    let sends = on(&mut h, "attach_to", "o2");
    assert!(
        notes(&sends).iter().any(|m| m.contains("cannot hang on itself")),
        "{:?}",
        notes(&sends)
    );
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::EditState { pick_parent: false, .. })),
        "the tool leaves the pick"
    );
    assert_eq!(
        state_of(&sends).expect("the end of the pick shows").flags & STUDIO_PICKING,
        0
    );
    assert!(state_of(&on(&mut h, "attach_to", "o3")).is_none(), "no pick, no attach");

    attach(&mut h);
    let sends = on(&mut h, "attach_to", "o3");
    let state = state_of(&sends).expect("attached");
    assert_eq!(state.rev, 2, "an attach changes the document");
    let (head, _) = form_of(&sends).expect("the form shows its parent");
    assert_eq!(head.parent, "o3");
    assert_ne!(head.flags & STUDIO_FORM_DETACH, 0);
}

#[test]
fn the_core_checks_a_studio_action_against_what_its_resource_sent() {
    let (mut h, dir, _) = map_editor_world("studio_core");
    mixed_map(&mut h.session, &dir, "mixed");
    open_editor(&mut h, "mixed");
    let form = form_of(&on(&mut h, "select", "o1")).expect("the object's form").0;
    let mut event_id = 0;
    let mut send = |h: &mut Harness, action: u8, rev: u32, target: &str, key: &str, value: StudioValue| {
        event_id += 1;
        let mut sends = h.session.handle(
            Inbound::StudioAction {
                event_id,
                action,
                rev,
                target: StudioText::new(target).expect("text"),
                key: StudioText::new(key).expect("text"),
                value,
                models: StudioModels::default(),
                pos: [0.0; 3],
                rot: [0.0; 3],
            },
            host_addr(1),
        );
        sends.extend(crate::event_dispatch::after_packet(&mut h.session, &mut h.host));
        sends
    };
    let sends = send(&mut h, STUDIO_SET_FIELD, form.rev, "o1", "z", StudioValue::Number(40.0));
    assert_eq!(
        answer_of(&sends).map(|a| (a.0, a.1)),
        Some(("z".into(), true)),
        "through to the resource"
    );
    let sends = send(&mut h, STUDIO_SET_FIELD, form.rev, "o1", "z", StudioValue::Number(41.0));
    assert_eq!(
        answer_of(&sends),
        Some(("z".into(), false, crate::roster::STUDIO_STALE.into())),
        "an edit made on the older form is the core's to refuse"
    );
    let rev = form.rev + 1;
    for (key, value) in [
        ("z", StudioValue::Number(9000.0)),
        ("z", StudioValue::Toggle(true)),
        ("nope", StudioValue::Number(1.0)),
    ] {
        let sends = send(&mut h, STUDIO_SET_FIELD, rev, "o1", key, value);
        assert!(
            answer_of(&sends).is_none() && state_of(&sends).is_none(),
            "{key}: dropped"
        );
    }
    let sends = send(&mut h, STUDIO_SET_FIELD, rev, "v2", "z", StudioValue::Number(1.0));
    assert!(answer_of(&sends).is_none(), "not the form's entity");
    let sends = send(&mut h, STUDIO_ROWS, 0, "", "player", StudioValue::Number(0.0));
    assert!(rows_of(&sends).is_none(), "no such group in the state");
    let sends = send(&mut h, STUDIO_ATTACH_TO, 0, "o3", "", StudioValue::None);
    assert!(state_of(&sends).is_none(), "no parent asked for");
    let sends = send(
        &mut h,
        STUDIO_SET_ATTR,
        0,
        "o1",
        "team",
        StudioValue::Text(StudioText::new("1").expect("text")),
    );
    assert!(answer_of(&sends).is_none(), "an object's form has no attributes");
    let sends = send(&mut h, STUDIO_SETTING, 0, "", "interior", StudioValue::Number(0.0));
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("interior".into(), true)));
    let sends = place(&mut h, "game:1238");
    assert_eq!(answer_of(&sends).map(|a| a.1), Some(true));
    let sends = act(&mut h, "save");
    assert!(
        notes(&sends).iter().any(|n| n.starts_with("saved")),
        "an interior from the wire saves: {:?}",
        notes(&sends)
    );
}

#[test]
fn an_edit_on_the_last_form_is_refused_when_the_next_form_did_not_go() {
    let (mut h, dir, _) = map_editor_world("studio_form_lost");
    cones_map(&dir, "lost", 3);
    open_editor(&mut h, "lost");
    let (form, _) = form_of(&on(&mut h, "select", "o3")).expect("its form");
    let mut filled = false;
    for level in (0..=crate::reliable::MAX_PENDING_RELIABLE).map(|i| (i % 2 + 1) as u8) {
        if h.session.api().set_wanted(PlayerId(0), level) == Err(crate::sdk::ApiError::ReliableQueueFull) {
            filled = true;
            break;
        }
        h.session.seal_reliable();
    }
    assert!(filled, "the player's reliable queue fills");
    // The slot fields now mean slot 2, and the form that says so cannot go.
    set_field(&mut h, "o3", "look_slot", StudioValueArg::Integer(2));
    let mut sends = h.session.handle(
        Inbound::StudioAction {
            event_id: 1,
            action: STUDIO_SET_FIELD,
            rev: form.rev,
            target: StudioText::new("o3").expect("text"),
            key: StudioText::new("slot_color").expect("text"),
            value: StudioValue::Number(f64::from(0xFF0000u32)),
            models: StudioModels::default(),
            pos: [0.0; 3],
            rot: [0.0; 3],
        },
        host_addr(1),
    );
    sends.extend(crate::event_dispatch::after_packet(&mut h.session, &mut h.host));
    let object = crate::sdk::ObjectId(3);
    for slot in [0, 2] {
        assert!(
            h.session.api().object_material(object, slot).flatten().is_none(),
            "slot {slot}: an edit made on the slot 0 form reaches no slot"
        );
    }
}

#[test]
fn the_studio_sizes_an_object_and_dresses_its_slots_and_the_map_keeps_them() {
    let (mut h, dir, _) = map_editor_world("studio_look");
    cones_map(&dir, "look", 3);
    open_editor(&mut h, "look");
    on(&mut h, "select", "o3");
    let object = crate::sdk::ObjectId(3);
    let sends = set_field(&mut h, "o3", "scale", StudioValueArg::Number(2.0));
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("scale".into(), true)));
    assert_eq!(h.session.api().object_scale(object), Some(2.0));
    let (before, _) = form_of(&sends).expect("its form");
    let (after, _) = form_of(&set_field(&mut h, "o3", "look_slot", StudioValueArg::Integer(2))).expect("its form");
    assert!(after.rev > before.rev, "an edit made for the last slot is stale");
    let sends = set_field(&mut h, "o3", "slot_color", StudioValueArg::Color(Some(0xFF0000)));
    assert_eq!(answer_of(&sends).map(|a| a.1), Some(true));
    let (_, items) = form_of(&sends).expect("the slot's look shows");
    assert!(matches!(
        field(&items, "slot_color"),
        Some(StudioFieldValue::Color {
            value: Some(0xFF0000),
            ..
        })
    ));
    assert!(matches!(field(&items, "look_slot"), Some(StudioFieldValue::Number { value, .. }) if *value == 2.0));
    let look = h.session.api().object_material(object, 2).flatten().expect("dressed");
    assert_eq!(look.color, Some(0xFF0000));
    let sends = set_field(&mut h, "o3", "scale", StudioValueArg::Number(9.9));
    assert!(
        answer_of(&sends).is_some(),
        "a size the server takes or refuses is answered"
    );

    act(&mut h, "undo");
    act(&mut h, "save");
    let saved = std::fs::read_to_string(dir.join("maps").join("look.toml")).expect("saved");
    let doc = crate::maps::parse_document(&saved.parse::<toml::Table>().expect("toml")).expect("valid");
    let o3 = doc.objects.iter().find(|o| o.id == "o3").expect("o3");
    assert_eq!(o3.scale, 2.0);
    assert_eq!(o3.materials.len(), 1);
    assert_eq!((o3.materials[0].slot, o3.materials[0].color), (2, Some(0xFF0000)));

    // A mode loads the map with them.
    let (loaded, _) = h
        .session
        .api()
        .load_map(&doc, crate::sdk::WorldScope::default(), crate::sdk::EffectOwner(1))
        .expect("fits");
    let loaded_o3 = loaded.objects[doc.objects.iter().position(|o| o.id == "o3").expect("o3")];
    assert_eq!(h.session.api().object_scale(loaded_o3), Some(2.0));
    assert_eq!(
        h.session
            .api()
            .object_material(loaded_o3, 2)
            .flatten()
            .and_then(|l| l.color),
        Some(0xFF0000)
    );

    // And the editor opens it as it was.
    act(&mut h, "exit");
    open_editor(&mut h, "look");
    let (head, items) = form_of(&on(&mut h, "select", "o3")).expect("its form");
    assert_eq!(head.id, "o3");
    assert!(matches!(field(&items, "scale"), Some(StudioFieldValue::Number { value, .. }) if *value == 2.0));
}

// The removals shown to the player in this sends: (removal id, active).
fn removals_shown(sends: &[crate::session::Send]) -> Vec<(u32, bool)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::BuildingRemoval { removal_id, active, .. } => Some((removal_id, active)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_studio_places_a_building_removal_that_acts_in_the_session_and_keeps_it_in_the_map() {
    let (mut h, dir, _) = map_editor_world("studio_removal");
    open_editor(&mut h, "lot");
    let sends = place(&mut h, "logic:building_removal");
    let state = state_of(&sends).expect("placed");
    assert_eq!(group_count(&state, "building_removal"), 1);
    let id = state.selected.clone();
    assert!(
        removals_shown(&sends).iter().any(|(_, active)| *active),
        "the buildings go at once"
    );
    let (head, items) = form_of(&sends).expect("its form");
    assert_eq!(head.title, "Building removal every building");
    assert!(matches!(field(&items, "radius"), Some(StudioFieldValue::Number { max, .. }) if *max == 250.0));
    let sends = set_field(&mut h, &id, "model", StudioValueArg::Integer(1238));
    assert_eq!(answer_of(&sends).map(|a| a.1), Some(true));
    let sends = set_field(&mut h, &id, "radius", StudioValueArg::Number(400.0));
    assert_eq!(
        answer_of(&sends).map(|a| a.1),
        Some(true),
        "a model's removal reaches 1000 m"
    );
    let sends = set_field(&mut h, &id, "model", StudioValueArg::Integer(0));
    assert!(
        answer_of(&sends).is_some_and(|a| !a.1 && a.2.contains("up to 250")),
        "every building within 250 m only"
    );
    act(&mut h, "save");
    let saved = std::fs::read_to_string(dir.join("maps").join("lot.toml")).expect("saved");
    let doc = crate::maps::parse_document(&saved.parse::<toml::Table>().expect("toml")).expect("valid");
    assert_eq!(doc.building_removals.len(), 1);
    assert_eq!(
        (doc.building_removals[0].model, doc.building_removals[0].radius),
        (Some(1238), 400.0)
    );
    let sends = act(&mut h, "exit");
    assert_eq!(edit_active(&sends), Some(false), "the session ends whole");
    assert!(
        removals_shown(&sends).iter().any(|(_, active)| !*active),
        "the buildings come back with the session"
    );
}

#[test]
fn a_building_picked_in_the_world_is_removed_alone() {
    let (mut h, dir, _) = map_editor_world("studio_building");
    open_editor(&mut h, "site");
    let sends = place(&mut h, "building:3600");
    let state = state_of(&sends).expect("placed");
    assert_eq!(group_count(&state, "building_removal"), 1);
    assert!(
        removals_shown(&sends).iter().any(|(_, active)| *active),
        "the building goes at once"
    );
    let sends = place(&mut h, "building:0");
    assert!(
        answer_of(&sends).is_some_and(|a| !a.1),
        "a picked building names its model"
    );
    act(&mut h, "save");
    let saved = std::fs::read_to_string(dir.join("maps").join("site.toml")).expect("saved");
    let doc = crate::maps::parse_document(&saved.parse::<toml::Table>().expect("toml")).expect("valid");
    assert_eq!(doc.building_removals.len(), 1);
    assert_eq!(
        (doc.building_removals[0].model, doc.building_removals[0].radius),
        (Some(3600), 1.0),
        "that model at that place only"
    );
}

fn effects_shown(sends: &[crate::session::Send]) -> Vec<(u32, bool)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::EffectState { effect_id, active, .. } => Some((effect_id, active)),
            _ => None,
        })
        .collect()
}

#[test]
fn another_resource_does_not_hear_a_studio_action_even_on_the_root() {
    let (mut h, dir, _) = map_editor_world("studio_private");
    let other = dir.parent().expect("tag dir").join("listener");
    std::fs::create_dir_all(&other).expect("fixture");
    std::fs::write(
        other.join("resource.toml"),
        "name = \"listener\"
type = \"gamemode\"

[server]
scripts = [\"s.lua\"]
",
    )
    .expect("fixture");
    std::fs::write(
        other.join("s.lua"),
        "heard = 0
dlmp.add_event_handler('studio_action', dlmp.root, function() heard = heard + 1 end)
",
    )
    .expect("fixture");
    let listener = h
        .run_in_dispatch(|h| h.start_resource_from_dir(&other))
        .0
        .expect("started");
    open_editor(&mut h, "private");
    let sends = place(&mut h, "game:1238");
    assert!(state_of(&sends).is_some(), "the session's resource got it");
    let heard = h
        .run_in_dispatch(|h| {
            h.vm_of(listener)
                .expect("vm")
                .load("return heard")
                .eval::<u32>()
                .expect("count")
        })
        .0;
    assert_eq!(heard, 0);
}

#[test]
fn an_undo_the_server_refuses_stays_to_be_tried_again() {
    let (mut h, dir, _) = map_editor_world("studio_undo_refused");
    cones_map(&dir, "sizes", 1);
    open_editor(&mut h, "sizes");
    on(&mut h, "select", "o1");
    let sends = set_field(&mut h, "o1", "scale", StudioValueArg::Number(2.0));
    assert_eq!(answer_of(&sends).map(|a| a.1), Some(true));
    let editor = h.host.resource_id("map_editor").expect("running");
    // Every other size the world can hold, then the one the object gives back.
    let fill = |h: &mut Harness, first: u32, count: u32| {
        let code = format!(
            "fillers = fillers or {{}}
            for i = {first}, {first} + {count} - 1 do
                local o = assert(dlmp.create_object({{ model = 1238, x = 0, y = 0, z = 3 }}))
                assert(o:set_scale(3 + i * 0.01))
                fillers[#fillers + 1] = o
            end"
        );
        h.run_in_dispatch(|h| h.vm_of(editor).expect("vm").load(code).exec().expect("filled"));
    };
    fill(&mut h, 0, crate::objects::MAX_OBJECT_SIZES as u32 - 1);
    let sends = set_field(&mut h, "o1", "scale", StudioValueArg::Number(1.0));
    assert_eq!(answer_of(&sends).map(|a| a.1), Some(true));
    fill(&mut h, 500, 1);
    let sends = act(&mut h, "undo");
    assert!(
        notes(&sends).iter().any(|n| n.starts_with("cannot undo")),
        "the player is told"
    );
    assert_eq!(h.session.api().object_scale(crate::sdk::ObjectId(1)), Some(1.0));
    h.run_in_dispatch(|h| {
        h.vm_of(editor)
            .expect("vm")
            .load("dlmp.destroy_object(table.remove(fillers))")
            .exec()
            .expect("a size freed")
    });
    let sends = act(&mut h, "undo");
    assert!(!notes(&sends).iter().any(|n| n.starts_with("cannot undo")));
    assert_eq!(
        h.session.api().object_scale(crate::sdk::ObjectId(1)),
        Some(2.0),
        "the step stayed to be undone"
    );
}

#[test]
fn an_undo_of_a_delete_brings_back_the_whole_tree_or_none_of_it() {
    let (mut h, dir, _) = map_editor_world("studio_undo_tree");
    cones_map(&dir, "tree", 2);
    open_editor(&mut h, "tree");
    on(&mut h, "select", "o2");
    let sends = set_field(&mut h, "o2", "scale", StudioValueArg::Number(2.0));
    assert_eq!(answer_of(&sends).map(|a| a.1), Some(true));
    on(&mut h, "select", "o1");
    on(&mut h, "delete", "o1");
    let editor = h.host.resource_id("map_editor").expect("running");
    // Every size the world can hold: the child's size has no room.
    let code = format!(
        "fillers = {{}}
        for i = 0, {} - 1 do
            local o = assert(dlmp.create_object({{ model = 1238, x = 0, y = 0, z = 3 }}))
            assert(o:set_scale(3 + i * 0.01))
            fillers[#fillers + 1] = o
        end",
        crate::objects::MAX_OBJECT_SIZES
    );
    h.run_in_dispatch(|h| h.vm_of(editor).expect("vm").load(code).exec().expect("filled"));
    // The objects at the root's place: a root left behind by a refused undo stays there.
    let roots = |h: &mut Harness| {
        let api = h.session.api();
        (1..=1000)
            .map(crate::sdk::ObjectId)
            .filter(|&o| api.object_pose(o).is_some_and(|(pos, _)| pos[0] == 1.0))
            .count()
    };
    let sends = act(&mut h, "undo");
    assert!(
        notes(&sends).iter().any(|n| n.starts_with("cannot undo")),
        "the player is told"
    );
    assert_eq!(roots(&mut h), 0, "the root goes back with the child it could not bring");
    h.run_in_dispatch(|h| {
        h.vm_of(editor)
            .expect("vm")
            .load("dlmp.destroy_object(table.remove(fillers))")
            .exec()
            .expect("a size freed")
    });
    let sends = act(&mut h, "undo");
    assert!(!notes(&sends).iter().any(|n| n.starts_with("cannot undo")));
    assert_eq!(roots(&mut h), 1, "one root, with its child");
    assert!(form_of(&on(&mut h, "select", "o2")).is_some(), "the child is back");
}

#[test]
fn an_effect_moves_at_the_resource_s_limit_of_effects() {
    let (mut h, _, _) = map_editor_world("studio_effect_limit");
    open_editor(&mut h, "full");
    let state = state_of(&place(&mut h, "effect:smoke")).expect("placed");
    let id = state.selected.clone();
    let editor = h.host.resource_id("map_editor").expect("running");
    let filled = h
        .run_in_dispatch(|h| {
            h.vm_of(editor)
                .expect("vm")
                .load(
                    "local n = 0
                    while dlmp.create_effect({ effect = 'smoke', x = 0, y = 0, z = 3 }) do n = n + 1 end
                    return n",
                )
                .eval::<u32>()
                .expect("filled")
        })
        .0;
    assert!(filled > 0, "the resource is at its limit now");
    let x = h.session.api().player(PlayerId(0)).expect("player").pos[0] + 3.0;
    let sends = set_field(&mut h, &id, "x", StudioValueArg::Number(f64::from(x)));
    assert_eq!(
        answer_of(&sends).map(|a| a.1),
        Some(true),
        "the old one makes room for the new one"
    );
    assert!(
        effects_shown(&sends).iter().any(|(_, active)| *active),
        "it plays at the new place"
    );
}

#[test]
fn the_studio_places_an_effect_that_plays_in_the_session_and_a_mode_loads_it() {
    let (mut h, dir, _) = map_editor_world("studio_effect");
    open_editor(&mut h, "fx");
    let sends = place(&mut h, "effect:smoke");
    let state = state_of(&sends).expect("placed");
    assert_eq!(group_count(&state, "effect"), 1);
    let id = state.selected.clone();
    assert!(
        effects_shown(&sends).iter().any(|(_, active)| *active),
        "it plays at once"
    );
    let (_, items) = form_of(&sends).expect("its form");
    assert!(
        matches!(field(&items, "preset"), Some(StudioFieldValue::Choice { options, value: 0 }) if options.len() == 6)
    );
    let sends = set_field(&mut h, &id, "preset", StudioValueArg::Text("fountain".into()));
    assert_eq!(answer_of(&sends).map(|a| a.1), Some(true));
    act(&mut h, "save");
    let saved = std::fs::read_to_string(dir.join("maps").join("fx.toml")).expect("saved");
    let doc = crate::maps::parse_document(&saved.parse::<toml::Table>().expect("toml")).expect("valid");
    assert_eq!(doc.effects.len(), 1);
    assert_eq!(doc.effects[0].kind, crate::effects::EffectKind::Fountain);
    let sends = act(&mut h, "exit");
    assert_eq!(edit_active(&sends), Some(false), "the session ends whole");
    assert!(
        effects_shown(&sends).iter().any(|(_, active)| !*active),
        "it stops with the session"
    );

    let (loaded, _) = h
        .session
        .api()
        .load_map(&doc, crate::sdk::WorldScope::default(), crate::sdk::EffectOwner(1))
        .expect("fits");
    assert_eq!(loaded.effects.len(), 1);
    assert!(
        h.session.api().effect(loaded.effects[0]).is_some(),
        "a mode's map plays it"
    );
}
