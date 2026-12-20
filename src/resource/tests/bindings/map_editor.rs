//! The map editor and its Studio: the session, the scene list, the library, the inspector.

use super::*;
use crate::event::StudioValueArg;
use crate::protocol::{
    COLSHAPE_BOX, COLSHAPE_SPHERE, EDIT_COMMIT, EDIT_KIND_COLSHAPE, EDIT_KIND_GANG_ZONE, EDIT_KIND_OBJECT,
    EDIT_KIND_VEHICLE, EDIT_SELECT, EditPoints, STUDIO_CATALOG_GAME, STUDIO_CATALOG_NONE, STUDIO_CATALOG_VEHICLE,
    STUDIO_FORM_ATTRS, STUDIO_FORM_DETACH, STUDIO_OPEN, STUDIO_PICK, STUDIO_PICKING, STUDIO_PLACE_AREA, STUDIO_ROWS,
    STUDIO_SELECT_GROUP, STUDIO_SET_ATTR, STUDIO_SET_FIELD, STUDIO_SETTING, STUDIO_SOURCE_BUILDING,
    STUDIO_SOURCE_EFFECT, STUDIO_SOURCE_GAME, STUDIO_SOURCE_LOGIC, STUDIO_SOURCE_PICKUP, STUDIO_SOURCE_VEHICLE,
    STUDIO_UNSAVED, StudioEntities, StudioFieldValue, StudioFormHead, StudioItem, StudioModels, StudioRow,
    StudioRowsHead, StudioState, StudioText, StudioValue,
};
use crate::test_support::Harness;

// A copy of the shipped editor of its own for test `tag`.
fn editor_copy(tag: &str) -> std::path::PathBuf {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("map_editor");
    let dir = std::env::temp_dir()
        .join(format!("dlmp_editor_{}", std::process::id()))
        .join(tag)
        .join("map_editor");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps").join(".autosave")).expect("fixture");
    for file in ["resource.toml", "server.lua", "scenario.lua"] {
        std::fs::copy(source.join(file), dir.join(file)).expect("fixture");
    }
    dir
}

// The shipped editor over its own copy, with one player spawned; the token is that player's.
fn map_editor_world(tag: &str) -> (Harness, std::path::PathBuf, u64) {
    let dir = editor_copy(tag);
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
                points: EditPoints::default(),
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
fn the_zone_map_draws_new_zones_and_sets_several_in_one_step() {
    let (mut h, dir, _) = map_editor_world("zone_map");
    std::fs::write(
        dir.join("maps").join("zones.toml"),
        "version = 1\n[[gang_zone]]\nid = \"z1\"\nmin = [10.0, 20.0]\nmax = [110.0, 70.0]\ncolor = 0xFF40A0\n\
         [[gang_zone]]\nid = \"z2\"\nmin = [200.0, 20.0]\nmax = [300.0, 70.0]\n",
    )
    .expect("fixture");
    // Zone id, min, max, color, alpha.
    type Shown = (u32, [f32; 2], [f32; 2], u32, u8);
    let shown = |sends: &[crate::session::Send]| -> Vec<Shown> {
        sends
            .iter()
            .filter_map(|send| match send.packet {
                Outbound::GangZone {
                    active: true,
                    zone_id,
                    min,
                    max,
                    color,
                    alpha,
                    ..
                } => Some((zone_id, min, max, color, alpha)),
                _ => None,
            })
            .collect()
    };
    let sends = open_editor(&mut h, "zones");
    let zones = shown(&sends);
    let id_at = |x: f32| zones.iter().find(|z| z.1[0] == x).expect("shown").0;
    let (z1, z2) = (id_at(10.0), id_at(200.0));
    let event_id = std::cell::Cell::new(0);
    let send = |h: &mut Harness,
                action: u8,
                rev: u32,
                target: &str,
                key: &str,
                value: StudioValue,
                ids: &[u32],
                area: [f32; 4]| {
        event_id.set(event_id.get() + 1);
        let mut sends = h.session.handle(
            Inbound::StudioAction {
                event_id: event_id.get(),
                action,
                rev,
                target: StudioText::new(target).expect("text"),
                key: StudioText::new(key).expect("text"),
                value,
                models: StudioModels::default(),
                entities: if ids.is_empty() {
                    StudioEntities::default()
                } else {
                    StudioEntities::new(EDIT_KIND_GANG_ZONE, ids).expect("entities")
                },
                pos: [area[0], area[1], 0.0],
                rot: [area[2], area[3], 0.0],
            },
            host_addr(1),
        );
        sends.extend(crate::event_dispatch::after_packet(&mut h.session, &mut h.host));
        sends
    };
    let colors = |sends: &[crate::session::Send]| {
        let mut out: Vec<(u32, u32)> = shown(sends).iter().map(|z| (z.0, z.3)).collect();
        out.sort();
        out
    };

    // A rule selected on the Logic tab gives way to the group.
    assert_eq!(answer_of(&place(&mut h, "logic:rule")).map(|a| a.1), Some(true));
    let sends = send(
        &mut h,
        STUDIO_SELECT_GROUP,
        0,
        "",
        "",
        StudioValue::None,
        &[z1, z2],
        [0.0; 4],
    );
    let (head, items) = form_of(&sends).expect("the group's form");
    assert_eq!(head.title, "2 gang zones");
    let group = head.id.clone();
    assert!(group.starts_with("group_"), "{group}");
    assert!(field(&items, "color").is_some() && field(&items, "alpha").is_some());
    assert!(
        field(&items, "name").is_none() && field(&items, "min_x").is_none(),
        "only what they share"
    );
    assert!(state_of(&sends).is_none_or(|s| s.selected.is_empty()), "no single row");
    assert!(
        items
            .iter()
            .any(|i| matches!(i, StudioItem::Note { text, .. } if text.starts_with("Color differs"))),
        "colors that differ are named"
    );
    let form_rev = head.rev;

    let green = StudioValue::Number(f64::from(0x00FF00u32));
    let sends = send(
        &mut h,
        STUDIO_SET_FIELD,
        form_rev,
        &group,
        "color",
        green,
        &[],
        [0.0; 4],
    );
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("color".into(), true)));
    assert_eq!(
        colors(&sends),
        [(z1, 0x00FF00), (z2, 0x00FF00)],
        "both change in place and keep their ids"
    );
    let state = state_of(&sends).expect("a state");

    let ballas = StudioValue::Text(StudioText::new("ballas").expect("text"));
    let sends = send(&mut h, STUDIO_SET_ATTR, 0, &group, "gang", ballas, &[], [0.0; 4]);
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("attr:gang".into(), true)));
    assert!(
        form_of(&sends)
            .expect("the form again")
            .1
            .contains(&StudioItem::Attribute {
                key: "gang".into(),
                value: "ballas".into()
            }),
        "an attribute all of them hold"
    );
    assert_eq!(state_of(&sends).expect("a state").undo, state.undo + 1, "one step");

    let sends = act(&mut h, "undo");
    assert!(
        !form_of(&sends)
            .expect("the form")
            .1
            .iter()
            .any(|i| matches!(i, StudioItem::Attribute { .. })),
        "one undo takes it from both"
    );
    let sends = act(&mut h, "undo");
    assert_eq!(
        colors(&sends),
        [(z1, 0xFF40A0), (z2, 0xFFFFFF)],
        "one undo takes both colors back"
    );
    let sends = act(&mut h, "redo");
    assert_eq!(colors(&sends), [(z1, 0x00FF00), (z2, 0x00FF00)]);
    act(&mut h, "redo");

    let sends = send(
        &mut h,
        STUDIO_SELECT_GROUP,
        0,
        "",
        "",
        StudioValue::None,
        &[z2, z1],
        [0.0; 4],
    );
    let again = form_of(&sends).expect("the group's form").0.id.clone();
    assert_ne!(again, group, "a new group, a new id");
    let grove = StudioValue::Text(StudioText::new("grove").expect("text"));
    let sends = send(&mut h, STUDIO_SET_ATTR, 0, &group, "gang", grove, &[], [0.0; 4]);
    assert!(
        answer_of(&sends).is_none(),
        "the form of the group before edits nothing"
    );
    event_id.set(event_id.get() + 1);
    let mut sends = h.session.handle(
        Inbound::EntityEdit {
            event_id: event_id.get(),
            action: EDIT_SELECT,
            kind: EDIT_KIND_GANG_ZONE,
            id: z1,
            rev: 0,
            pos: [0.0; 3],
            rot: [0.0; 3],
            points: EditPoints::default(),
        },
        host_addr(1),
    );
    sends.extend(crate::event_dispatch::after_packet(&mut h.session, &mut h.host));
    assert_eq!(
        form_of(&sends).expect("the zone's form").0.id,
        "z1",
        "a plain selection ends the group"
    );

    let sends = send(
        &mut h,
        STUDIO_SELECT_GROUP,
        0,
        "",
        "",
        StudioValue::None,
        &[z1, 9999],
        [0.0; 4],
    );
    assert_eq!(
        answer_of(&sends),
        Some(("select_group".into(), false, crate::roster::STUDIO_NOT_SHOWN.into())),
        "a zone not shown refuses it whole, and the core says so"
    );

    let sends = send(
        &mut h,
        STUDIO_PLACE_AREA,
        0,
        "",
        "logic:gang_zone",
        StudioValue::None,
        &[],
        [-100.0, -100.0, -50.0, -60.0],
    );
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("place_area".into(), true)));
    let new_zone = shown(&sends);
    assert!(
        new_zone
            .iter()
            .any(|z| z.1 == [-100.0, -100.0] && z.2 == [-50.0, -60.0]),
        "{new_zone:?}"
    );
    let new_id = state_of(&sends).expect("a state").selected;
    assert!(new_id.starts_with('z'), "the new zone is selected: {new_id}");

    assert!(notes(&act(&mut h, "save")).iter().any(|n| n.starts_with("saved")));
    let saved = std::fs::read_to_string(dir.join("maps").join("zones.toml")).expect("saved");
    let doc = crate::maps::parse_document(&saved.parse::<toml::Table>().expect("toml")).expect("valid");
    let zone = |id: &str| doc.gang_zones.iter().find(|z| z.id == id).expect("saved");
    for id in ["z1", "z2"] {
        assert_eq!(zone(id).color, 0x00FF00, "{saved}");
        assert_eq!(
            zone(id).attrs.get("gang").and_then(|v| v.as_str()),
            Some("ballas"),
            "{saved}"
        );
    }
    assert_eq!(
        (zone(&new_id).min, zone(&new_id).max),
        ([-100.0, -100.0], [-50.0, -60.0])
    );

    // A group that loses a zone to an undo takes a new id: the form before it edits nothing.
    let z3 = new_zone.iter().find(|z| z.1 == [-100.0, -100.0]).expect("shown").0;
    let sends = send(
        &mut h,
        STUDIO_SELECT_GROUP,
        0,
        "",
        "",
        StudioValue::None,
        &[z1, z2, z3],
        [0.0; 4],
    );
    let (head, _) = form_of(&sends).expect("the group's form");
    assert_eq!(head.title, "3 gang zones");
    let sends = act(&mut h, "undo");
    let (shrunk, _) = form_of(&sends).expect("the group's form again");
    assert_eq!(shrunk.title, "2 gang zones");
    assert_ne!(shrunk.id, head.id, "a group that lost a zone is another group");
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
                points: EditPoints::default(),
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
        (c1.id.as_str(), c1.form.clone()),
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
                points: EditPoints::default(),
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

// The editor where an auth resource names each player's account by its name and `builder` grants map_editor:edit, with
// player 0, `neo`, spawned.
fn editor_with_roles(tag: &str) -> Harness {
    use crate::roles::{RoleBook, RoleDef, RoleSet, RoleStore};
    let dir = editor_copy(tag);
    let mut h = Harness::new();
    h.session.set_auth(Some(Duration::from_secs(120)));
    h.host.set_auth_resource(Some("auth".into()));
    let builder = RoleDef {
        name: "builder".into(),
        rights: vec!["map_editor:edit".into()],
        ..RoleDef::default()
    };
    h.session.set_roles(RoleBook {
        set: RoleSet::resolve(vec![builder]).expect("roles"),
        store: RoleStore::in_memory(Some("auth".into())),
    });
    h.run_in_dispatch(|host| {
        start_probed(
            host,
            "auth",
            r#"dlmp.add_event_handler("player_auth", dlmp.root, function(p) assert(p:accept(p:name())) end)"#,
        )
    });
    h.run_in_dispatch(|host| host.start_resource_from_dir(&dir))
        .0
        .expect("started");
    super::super::auth_runtime::hello(&mut h, host_addr(1), "neo");
    spawn_player(&mut h.session, host_addr(1), 0);
    h
}

#[test]
fn edit_opens_a_session_of_one_s_own_by_right_and_the_session_lasts_while_the_right_does() {
    use crate::sdk::{Issuer, RoleChange, RoleTarget};
    let mut h = editor_with_roles("by_right");
    let neo = PlayerId(0);
    let command = |h: &mut Harness, line: &str| {
        let sends = host_dispatch(h, |host| {
            host.dispatch_command(neo, line);
        });
        crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
        sends
    };
    let role = |h: &mut Harness, change: RoleChange| {
        let target = RoleTarget::Account("neo".into());
        let result = h
            .session
            .api()
            .change_role(&Issuer::Console, &target, "builder", change, "");
        assert_eq!(result, Ok(()));
    };
    let grant = RoleChange::Add { seconds: None };

    let sends = command(&mut h, "edit work");
    assert_eq!(player_world(&mut h.session), 0, "no session without the right");
    assert!(
        sends
            .iter()
            .any(|s| matches!(&s.packet, Outbound::ServerMessage { text, .. }
            if String::from_utf8_lossy(&text[..]).contains("map_editor:edit"))),
        "the player hears which right it needs"
    );
    role(&mut h, grant);
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    command(&mut h, "edit work");
    assert_ne!(player_world(&mut h.session), 0, "the session is open");
    assert!(
        !objects_shown(&place(&mut h, "game:1238")).is_empty(),
        "an edit is made"
    );

    // The right goes, and the edit that comes before the editor hears of it is refused and ends the session.
    role(&mut h, RoleChange::Remove);
    let sends = place(&mut h, "game:1238");
    assert!(
        !objects_shown(&sends).iter().any(|&(_, active)| active),
        "nothing is placed"
    );
    assert_eq!(player_world(&mut h.session), 0, "the session ended");
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);

    // The change itself ends a session too.
    role(&mut h, grant);
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    command(&mut h, "edit work");
    assert_ne!(player_world(&mut h.session), 0, "a session again");
    role(&mut h, RoleChange::Remove);
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(player_world(&mut h.session), 0, "player_role_change ended the session");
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
            entities: Vec::new(),
            pos: [0.0; 3],
            rot: [0.0; 3],
        },
    )
}

fn studio_event(h: &mut Harness, action: crate::event::StudioAction) -> Vec<crate::session::Send> {
    let sends = host_dispatch(h, |h| {
        h.dispatch_studio_event(&crate::event::StudioEvent {
            player: PlayerId(0),
            action,
        })
    });
    // The client acknowledges what came: a long run of actions does not fill the reliable queue.
    if let Some(ack) = sends.iter().filter_map(|s| s.packet.event_id()).max() {
        h.session.handle(Inbound::ClientAck { ack }, host_addr(1));
    }
    sends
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
            entities: Vec::new(),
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

fn kind(name: &str) -> u8 {
    crate::protocol::STUDIO_KINDS
        .iter()
        .position(|k| *k == name)
        .expect("a kind") as u8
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
    assert_eq!(
        state.groups.len(),
        16,
        "a group a kind, the scenario's three and the last play's log after the entities"
    );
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
                points: EditPoints::default(),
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
        Some(StudioFieldValue::Number { axis: 1, min, .. }) if *min == -6650.0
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

#[test]
fn the_studio_reloads_a_resource_s_models_and_the_scene_stays() {
    let (mut h, dir, _) = map_editor_world("reload_models");
    let props = dir.parent().expect("tag").join("props");
    std::fs::create_dir_all(&props).expect("fixture");
    std::fs::write(
        props.join("resource.toml"),
        "name = \"props\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n[models.crate]\nmesh = \"crate.glb\"\nbase = 3095\n",
    )
    .expect("fixture");
    std::fs::write(props.join("s.lua"), "").expect("fixture");
    std::fs::write(props.join("crate.glb"), crate::resource_models::sample_glb()).expect("fixture");
    h.run_in_dispatch(|h| h.start_resource_from_dir(&props))
        .0
        .expect("props starts");
    let number = h.session.api().resource_model("props", "crate").expect("running");
    let [x, y, z] = h.session.api().player(PlayerId(0)).expect("player").pos;
    std::fs::write(
        dir.join("maps").join("yard.toml"),
        format!("version = 1\n[[object]]\nid = \"o1\"\nmodel = \"props/crate\"\npos = [{x}, {y}, {z}]\nrot = [0.0, 0.0, 0.0]\n"),
    )
    .expect("fixture");
    open_editor(&mut h, "yard");

    let sends = studio_do(&mut h, "reload_models", "", "props", StudioValueArg::None);
    assert!(answer_of(&sends).is_none(), "answered when the models are read");
    let asked = h.host.take_model_reloads();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, "props");
    std::fs::write(
        props.join("crate.glb"),
        crate::resource_models::textured_glb("Wood", &crate::resource_models::images::encode_png(1, 1, &[9; 4])),
    )
    .expect("edit");
    let prepared =
        ResourceHost::prepare_models(&props, &h.host.prepare_options(), &h.host.client_store()).expect("compiles");
    let (changed, sends) = h.run_in_dispatch(|h| h.reload_models_prepared("props", prepared));
    assert_eq!(changed.expect("reloads"), ["crate"]);
    assert!(
        !objects_shown(&sends).contains(&(number, false)),
        "the object of the model stays"
    );
    let sends = h
        .run_in_dispatch(|h| h.deliver_model_reload(asked[0].0, Ok(vec!["crate".to_string()])))
        .1;
    assert_eq!(
        answer_of(&sends),
        Some(("reload_models".into(), true, "reloaded crate".into()))
    );

    studio_do(&mut h, "reload_models", "", "props", StudioValueArg::None);
    let asked = h.host.take_model_reloads();
    let sends = h
        .run_in_dispatch(|h| h.deliver_model_reload(asked[0].0, Err("model 'crate': its base changed".into())))
        .1;
    assert_eq!(
        answer_of(&sends),
        Some(("reload_models".into(), false, "model 'crate': its base changed".into()))
    );
    assert_eq!(h.session.api().resource_model("props", "crate"), Some(number));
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
                entities: Vec::new(),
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
fn the_editor_keeps_what_waits_for_spawn_and_the_ids_of_the_scenario() {
    let (mut h, dir, _) = map_editor_world("studio_scenario_keep");
    std::fs::write(
        dir.join("maps").join("heist.toml"),
        "version = 2
[[object]]
id = \"o1\"
model = 1550
pos = [2494.3, -1696.2, 17.1]
rot = [0, 0, 0]
spawn = false
[[vehicle]]
id = \"v1\"
model = 562
pos = [2490.0, -1690.0, 17.1]
spawn = false
[[pickup]]
id = \"k1\"
model = 1240
pos = [2496.0, -1690.0, 17.1]
spawn = false
[[scenario.rule]]
id = \"o2\"
when = { event = \"zone_enter\", entity = \"gone\" }
",
    )
    .expect("fixture");
    open_editor(&mut h, "heist");
    let sends = place(&mut h, "game:1238");
    assert_eq!(state_of(&sends).expect("added").selected, "o3", "past the rule's id");
    // The map format refuses an attachment of an object that waits, so the Studio offers none.
    let (head, _) = form_of(&on(&mut h, "select", "o1")).expect("the form of the waiting object");
    assert_eq!(head.flags & crate::protocol::STUDIO_FORM_ATTACH, 0);
    on(&mut h, "select", "o3");
    state_of(&on(&mut h, "attach_begin", "o3")).expect("the pick shows");
    let sends = on(&mut h, "pick", "o1");
    assert!(
        notes(&sends).iter().any(|m| m.contains("waits for Map:spawn")),
        "{:?}",
        notes(&sends)
    );
    act(&mut h, "save");
    let saved: toml::Table = std::fs::read_to_string(dir.join("maps").join("heist.toml"))
        .expect("saved")
        .parse()
        .expect("toml");
    assert_eq!(saved.get("version"), Some(&toml::Value::Integer(2)));
    let doc = crate::maps::parse_document(&saved).expect("the map is valid");
    let waiting = doc.objects.iter().find(|o| o.id == "o1").expect("kept");
    assert!(!waiting.spawn && !doc.vehicles[0].spawn && !doc.pickups[0].spawn);
    assert_eq!(doc.scenario.expect("kept").rules[0].id, "o2");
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
    // Colshapes of every form share a group, and each row and form names its own form.
    let sends = place(&mut h, "logic:colshape.box");
    let state = state_of(&sends).expect("a box");
    let group = state.groups.iter().find(|g| g.key == "colshape").expect("the group");
    assert_eq!((group.kind, group.count), (0, 2));
    assert_eq!(form_of(&sends).expect("its form").0.kind, kind("colshape_box"));
    let (_, rows) =
        rows_of(&studio_do(&mut h, "rows", "", "colshape", StudioValueArg::Integer(0))).expect("the colshapes' rows");
    let kinds: Vec<u8> = rows.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [kind("colshape_sphere"), kind("colshape_box")]);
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
    let sends = act(&mut h, "pick_cancel");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::EditState { pick: false, .. })),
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

    let sends = on(&mut h, "pick", "o2");
    assert!(
        notes(&sends).iter().any(|m| m.contains("cannot hang on itself")),
        "{:?}",
        notes(&sends)
    );
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::EditState { pick: false, .. })),
        "the tool leaves the pick"
    );
    assert_eq!(
        state_of(&sends).expect("the end of the pick shows").flags & STUDIO_PICKING,
        0
    );
    assert!(state_of(&on(&mut h, "pick", "o3")).is_none(), "no pick, no attach");

    attach(&mut h);
    let sends = on(&mut h, "pick", "o3");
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
                entities: StudioEntities::default(),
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
    let sends = send(&mut h, STUDIO_PICK, 0, "o3", "", StudioValue::None);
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
            entities: StudioEntities::default(),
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
fn the_studio_sizes_an_object_turns_its_collision_and_dresses_its_slots_and_the_map_keeps_them() {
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
    let sends = set_field(&mut h, "o3", "collision", StudioValueArg::Toggle(false));
    assert_eq!(answer_of(&sends).map(|a| a.1), Some(true));
    assert_eq!(h.session.api().object_has_collision(object), Some(false));
    let (_, items) = form_of(&sends).expect("its form");
    assert!(matches!(
        field(&items, "collision"),
        Some(StudioFieldValue::Toggle(false))
    ));
    act(&mut h, "undo");
    assert_eq!(
        h.session.api().object_has_collision(object),
        Some(true),
        "undone in place"
    );
    act(&mut h, "redo");
    assert_eq!(h.session.api().object_has_collision(object), Some(false));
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
    assert!(!o3.collision);
    assert!(doc.objects.iter().filter(|o| o.id != "o3").all(|o| o.collision));

    // A mode loads the map with them.
    let (loaded, _) = h
        .session
        .api()
        .load_map(&doc, crate::sdk::WorldScope::default(), crate::sdk::EffectOwner(1))
        .expect("fits");
    let loaded_o3 = loaded.objects[doc.objects.iter().position(|o| o.id == "o3").expect("o3")];
    assert_eq!(h.session.api().object_scale(loaded_o3), Some(2.0));
    assert_eq!(h.session.api().object_has_collision(loaded_o3), Some(false));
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
    assert!(matches!(
        field(&items, "collision"),
        Some(StudioFieldValue::Toggle(false))
    ));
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
fn a_group_with_a_zone_of_another_resource_is_dropped_whole() {
    let (mut h, dir, _) = map_editor_world("studio_group_foreign");
    std::fs::write(
        dir.join("maps").join("zones.toml"),
        "version = 1\n[[gang_zone]]\nid = \"z1\"\nmin = [10.0, 20.0]\nmax = [110.0, 70.0]\n\
         [[gang_zone]]\nid = \"z2\"\nmin = [200.0, 20.0]\nmax = [300.0, 70.0]\n",
    )
    .expect("fixture");
    let other = dir.parent().expect("tag dir").join("zones_owner");
    std::fs::create_dir_all(&other).expect("fixture");
    std::fs::write(
        other.join("resource.toml"),
        "name = \"zones_owner\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n",
    )
    .expect("fixture");
    std::fs::write(
        other.join("s.lua"),
        "dlmp.add_event_handler('resource_start', dlmp.resource_root, function()\n\
         zone = dlmp.create_gang_zone({ min_x = 400, min_y = 0, max_x = 500, max_y = 100 })\n\
         end)\n",
    )
    .expect("fixture");
    let owner = h
        .run_in_dispatch(|h| h.start_resource_from_dir(&other))
        .0
        .expect("started");
    let foreign = h
        .run_in_dispatch(|h| {
            h.vm_of(owner)
                .expect("vm")
                .load("return zone:id()")
                .eval::<u32>()
                .expect("id")
        })
        .0;
    let sends = open_editor(&mut h, "zones");
    let mut ids: Vec<u32> = sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::GangZone {
                active: true, zone_id, ..
            } if zone_id != foreign => Some(zone_id),
            _ => None,
        })
        .collect();
    ids.sort();
    ids.dedup();
    let group = |h: &mut Harness, ids: &[u32]| {
        studio_event(
            h,
            crate::event::StudioAction {
                action: "select_group",
                target: String::new(),
                key: String::new(),
                value: StudioValueArg::None,
                models: Vec::new(),
                entities: ids
                    .iter()
                    .map(|id| crate::event::EditEntity::GangZone(crate::ids::GangZoneId(*id)))
                    .collect(),
                pos: [0.0; 3],
                rot: [0.0; 3],
            },
        )
    };
    let sends = group(&mut h, &[ids[0], foreign]);
    assert!(form_of(&sends).is_none(), "the session's resource never hears it");
    assert_eq!(
        answer_of(&sends),
        Some(("select_group".into(), false, "only zones of this map".into())),
        "the core refuses it, so the map ends its group"
    );
    let sends = group(&mut h, &ids);
    assert_eq!(form_of(&sends).expect("the group's form").0.title, "2 gang zones");
    // Another interior takes the zones off the map, and the group with them.
    let sends = studio_do(&mut h, "setting", "", "interior", StudioValueArg::Integer(3));
    assert_eq!(answer_of(&sends).map(|a| a.1), Some(true));
    assert!(
        form_of(&sends).expect("the form goes").0.id.is_empty(),
        "no zone of the group is on the map"
    );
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

// The value of a reference field: the id it names and the kind of what is there.
fn reference(items: &[StudioItem], key: &str) -> Option<(String, u8)> {
    match field(items, key) {
        Some(StudioFieldValue::Reference { kind, value, .. }) => Some((value.clone(), *kind)),
        _ => None,
    }
}

fn block_keys(items: &[StudioItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match item {
            StudioItem::Block { key, title, .. } => Some(format!("{key} {title}")),
            _ => None,
        })
        .collect()
}

#[test]
fn the_studio_builds_a_rule_with_the_mouse_and_the_map_keeps_it_whole() {
    let (mut h, dir, _) = map_editor_world("studio_rule");
    std::fs::write(
        dir.join("maps").join("yard.toml"),
        "version = 2
[[object]]
id = \"o1\"
model = 980
pos = [2494.0, -1690.0, 17.1]
rot = [0.0, 0.0, 0.0]
[[vehicle]]
id = \"v1\"
model = 562
pos = [2490.0, -1690.0, 17.1]
spawn = false
[[colshape]]
id = \"c1\"
kind = \"sphere\"
center = [2496.0, -1696.0, 17.1]
radius = 3
",
    )
    .expect("fixture");
    open_editor(&mut h, "yard");

    // A variable and a rule from the library, the rule selected on the Logic tab.
    let sends = place(&mut h, "logic:variable");
    assert_eq!(state_of(&sends).expect("added").selected, "var.var1");
    set_field(&mut h, "var.var1", "name", StudioValueArg::Text("gate_open".into()));
    let sends = place(&mut h, "logic:rule");
    let state = state_of(&sends).expect("added");
    let rule = state.selected.clone();
    assert!(rule.starts_with('r'), "{rule}");
    assert_eq!(
        state.groups.iter().find(|g| g.key == "rule").map(|g| (g.kind, g.count)),
        Some((kind("rule"), 1))
    );

    // When: the player enters the colshape, picked in the scene list.
    set_field(
        &mut h,
        &rule,
        "w_event",
        StudioValueArg::Text("Player enters a colshape".into()),
    );
    let sends = studio_do(&mut h, "pick_begin", &rule, "w_entity", StudioValueArg::None);
    assert!(state_of(&sends).expect("picking").flags & crate::protocol::STUDIO_PICKING != 0);
    let sends = on(&mut h, "pick", "c1");
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("w_entity".into(), true)));
    let (_, items) = form_of(&sends).expect("the rule");
    assert_eq!(
        reference(&items, "w_entity"),
        Some(("c1".into(), kind("colshape_sphere")))
    );

    // If the gate is shut; do: move the gate, spawn the car, then the order swapped.
    set_field(&mut h, &rule, "add_if", StudioValueArg::Text("A variable".into()));
    set_field(&mut h, &rule, "add_do", StudioValueArg::Text("Move an object".into()));
    studio_do(&mut h, "pick_begin", &rule, "d1_entity", StudioValueArg::None);
    on(&mut h, "pick", "o1");
    set_field(&mut h, &rule, "d1_z", StudioValueArg::Number(-6.0));
    set_field(&mut h, &rule, "add_do", StudioValueArg::Text("Spawn an entity".into()));
    studio_do(&mut h, "pick_begin", &rule, "d2_entity", StudioValueArg::None);
    let sends = on(&mut h, "pick", "c1");
    assert_eq!(
        answer_of(&sends).map(|a| (a.0, a.1)),
        Some(("d2_entity".into(), false)),
        "a colshape is no entity to spawn"
    );
    studio_do(&mut h, "pick_begin", &rule, "d2_entity", StudioValueArg::None);
    on(&mut h, "pick", "v1");
    let sends = studio_do(&mut h, "block", &rule, "d2", StudioValueArg::Text("up".into()));
    let (head, items) = form_of(&sends).expect("the rule");
    assert_eq!(head.kind, kind("rule"));
    assert_eq!(
        block_keys(&items),
        [
            "rule Rule 1 of 1",
            "w Player enters a colshape",
            "i1 A variable",
            "d1 Spawn an entity",
            "d2 Move an object"
        ]
    );
    let links: Vec<(u8, u8)> = items
        .iter()
        .filter_map(|item| match item {
            StudioItem::Link { kind, flags, .. } => Some((*kind, *flags)),
            _ => None,
        })
        .collect();
    assert_eq!(
        links,
        [
            (kind("colshape_sphere"), crate::protocol::STUDIO_LINK_FROM),
            (kind("vehicle"), crate::protocol::STUDIO_LINK_ON_DEMAND),
            (kind("object"), 0)
        ],
        "lines from the colshape to the car that waits and to the gate"
    );

    // The colshape goes: the rule is broken and the player is told; Undo brings both back.
    let (_, shape) = form_of(&on(&mut h, "select", "c1")).expect("the colshape");
    assert!(
        matches!(
            field(&shape, "used1"),
            Some(StudioFieldValue::Reference { value, flags, .. })
                if value == &rule && *flags == crate::protocol::STUDIO_REF_GO
        ),
        "the rule that names it is a click away"
    );
    let sends = on(&mut h, "delete", "c1");
    assert!(
        notes(&sends).iter().any(|n| n.contains(&rule) && n.contains("c1")),
        "{:?}",
        notes(&sends)
    );
    let page = |h: &mut Harness| {
        let sends = studio_do(h, "rows", "", "rule", StudioValueArg::Integer(0));
        rows_of(&sends).expect("the rules").1
    };
    assert!(page(&mut h)[0].broken);
    act(&mut h, "undo");
    assert!(!page(&mut h)[0].broken);

    // Saved and read back as built.
    act(&mut h, "save");
    let saved: toml::Table = std::fs::read_to_string(dir.join("maps").join("yard.toml"))
        .expect("saved")
        .parse()
        .expect("toml");
    let doc = crate::maps::parse_document(&saved).expect("valid");
    let scenario = doc.scenario.clone().expect("a scenario");
    assert_eq!(scenario.vars[0].name, "gate_open");
    let r = &scenario.rules[0];
    assert_eq!(r.when, crate::maps::Trigger::ZoneEnter(Some("c1".into())));
    assert_eq!(r.conditions.len(), 1);
    assert_eq!(r.actions[0], crate::maps::Action::Spawn(Some("v1".into())));
    assert_eq!(
        r.actions[1],
        crate::maps::Action::Move {
            entity: Some("o1".into()),
            motion: crate::maps::Motion::By([0.0, 0.0, -6.0]),
            rot: None,
            ms: 1000
        }
    );
    assert!(crate::maps::broken_rules(&scenario, &doc).is_empty());

    // Opened again, the rule's form is the one it was.
    crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor_end 0").expect("held");
    open_editor(&mut h, "yard");
    let (_, again) = form_of(&on(&mut h, "select", &rule)).expect("the rule again");
    assert_eq!(block_keys(&again), block_keys(&items));
}

#[test]
fn the_core_checks_a_block_and_a_pick_against_the_rule_s_last_form() {
    use crate::protocol::{STUDIO_BLOCK, STUDIO_PICK_BEGIN};
    let (mut h, _, _) = map_editor_world("studio_rule_core");
    open_editor(&mut h, "fresh");
    let rule = state_of(&place(&mut h, "logic:rule")).expect("added").selected;
    set_field(&mut h, &rule, "add_do", StudioValueArg::Text("Spawn an entity".into()));
    let form = form_of(&set_field(&mut h, &rule, "add_do", StudioValueArg::Text("Fail".into())))
        .expect("the rule")
        .0;
    let mut event_id = 0;
    let mut send = |h: &mut Harness, action: u8, rev: u32, key: &str, value: StudioValue| {
        event_id += 1;
        let mut sends = h.session.handle(
            Inbound::StudioAction {
                event_id,
                action,
                rev,
                target: StudioText::new(&rule).expect("text"),
                key: StudioText::new(key).expect("text"),
                value,
                models: StudioModels::default(),
                entities: StudioEntities::default(),
                pos: [0.0; 3],
                rot: [0.0; 3],
            },
            host_addr(1),
        );
        sends.extend(crate::event_dispatch::after_packet(&mut h.session, &mut h.host));
        sends
    };
    // The last action offers no move down, and a field is no block.
    for (key, op) in [("d2", 2.0), ("d1_entity", 0.0), ("d9", 0.0)] {
        let sends = send(&mut h, STUDIO_BLOCK, form.rev, key, StudioValue::Number(op));
        assert!(answer_of(&sends).is_none(), "{key} {op}: dropped by the core");
    }
    let sends = send(&mut h, STUDIO_BLOCK, form.rev, "d1", StudioValue::Number(2.0));
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("d1".into(), true)));
    let sends = send(&mut h, STUDIO_BLOCK, form.rev, "d1", StudioValue::Number(0.0));
    assert_eq!(
        answer_of(&sends),
        Some(("d1".into(), false, crate::roster::STUDIO_STALE.into())),
        "a block action on the older form is the core's to refuse"
    );
    // A pick begins for a reference of the last form only.
    let sends = send(&mut h, STUDIO_PICK_BEGIN, 0, "name", StudioValue::None);
    assert!(state_of(&sends).is_none(), "a text field is no reference");
    let sends = send(&mut h, STUDIO_PICK_BEGIN, 0, "d2_entity", StudioValue::None);
    assert!(state_of(&sends).expect("the pick shows").flags & STUDIO_PICKING != 0);
}

#[test]
fn a_rule_s_pick_ends_with_any_other_change_and_what_it_holds_stays_in_the_format() {
    let (mut h, dir, _) = map_editor_world("studio_rule_edges");
    open_editor(&mut h, "edges");
    // A copy of a variable with the longest name keeps within a name's length.
    place(&mut h, "logic:variable");
    let long = "a".repeat(32);
    set_field(&mut h, "var.var1", "name", StudioValueArg::Text(long.clone()));
    let copy = state_of(&on(&mut h, "duplicate", &format!("var.{long}")))
        .expect("copied")
        .selected;
    assert!(copy.len() <= "var.".len() + 32, "{copy}");

    let rule = state_of(&place(&mut h, "logic:rule")).expect("added").selected;
    set_field(&mut h, &rule, "add_do", StudioValueArg::Text("Spawn an entity".into()));
    set_field(&mut h, &rule, "add_do", StudioValueArg::Text("Move an object".into()));
    // The field a pick waits for is named by its place: a move of the blocks ends the pick.
    let sends = studio_do(&mut h, "pick_begin", &rule, "d1_entity", StudioValueArg::None);
    assert!(state_of(&sends).expect("picking").flags & STUDIO_PICKING != 0);
    let sends = studio_do(&mut h, "block", &rule, "d2", StudioValueArg::Text("up".into()));
    assert_eq!(state_of(&sends).expect("moved").flags & STUDIO_PICKING, 0);
    // An offset moves at most across the world; one past the world's top becomes a place within it.
    let sends = set_field(&mut h, &rule, "d1_z", StudioValueArg::Number(4200.0));
    let (_, items) = form_of(&sends).expect("the rule's form");
    assert!(matches!(
        field(&items, "d1_z"),
        Some(StudioFieldValue::Number { min, max, .. }) if *min == -4200.0 && *max == 4200.0
    ));
    set_field(&mut h, &rule, "d1_motion", StudioValueArg::Text("To".into()));
    act(&mut h, "save");
    let saved: toml::Table = std::fs::read_to_string(dir.join("maps").join("edges.toml"))
        .expect("saved")
        .parse()
        .expect("toml");
    let doc = crate::maps::parse_document(&saved).expect("a valid map");
    let scenario = doc.scenario.expect("a scenario");
    assert!(matches!(
        scenario.rules[0].actions[0],
        crate::maps::Action::Move {
            motion: crate::maps::Motion::To([_, _, z]),
            ..
        } if z == 4000.0
    ));
}

#[test]
fn a_rule_s_form_marks_blocks_that_cannot_run_and_a_vehicle_clears_back_to_any() {
    let (mut h, dir, _) = map_editor_world("studio_rule_review");
    std::fs::write(
        dir.join("maps").join("review.toml"),
        "version = 2
[[object]]
id = \"o1\"
model = 980
pos = [2494.0, -1690.0, 17.1]
rot = [0.0, 0.0, 0.0]
[[vehicle]]
id = \"v1\"
model = 562
pos = [2490.0, -1690.0, 17.1]
[[point]]
id = \"p1\"
kind = \"spawn\"
pos = [2490.0, -1695.0, 17.1]
",
    )
    .expect("fixture");
    open_editor(&mut h, "review");
    let rule = state_of(&place(&mut h, "logic:rule")).expect("added").selected;
    let notes_of = |items: &[StudioItem]| -> Vec<(String, bool)> {
        items
            .iter()
            .filter_map(|item| match item {
                StudioItem::Note { text, warning, .. } => Some((text.clone(), *warning)),
                _ => None,
            })
            .collect()
    };

    // A vehicle trigger names one, then any again.
    set_field(
        &mut h,
        &rule,
        "w_event",
        StudioValueArg::Text("Player gets in a vehicle".into()),
    );
    studio_do(&mut h, "pick_begin", &rule, "w_entity", StudioValueArg::None);
    let (_, items) = form_of(&on(&mut h, "pick", "v1")).expect("the rule");
    assert!(matches!(
        field(&items, "w_entity"),
        Some(StudioFieldValue::Reference { value, empty, .. }) if value == "v1" && empty == "Any vehicle"
    ));
    let sends = set_field(&mut h, &rule, "w_entity", StudioValueArg::None);
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("w_entity".into(), true)));
    let (_, items) = form_of(&sends).expect("the rule");
    assert_eq!(reference(&items, "w_entity"), Some((String::new(), 0)));

    // One movement that moves and turns, and a second one of the same object that replaces it.
    set_field(&mut h, &rule, "add_do", StudioValueArg::Text("Move an object".into()));
    studio_do(&mut h, "pick_begin", &rule, "d1_entity", StudioValueArg::None);
    on(&mut h, "pick", "o1");
    set_field(&mut h, &rule, "d1_turn", StudioValueArg::Text("To".into()));
    let (_, items) = form_of(&set_field(&mut h, &rule, "d1_rz", StudioValueArg::Number(90.0))).expect("the rule");
    assert!(
        notes_of(&items).iter().all(|(text, _)| !text.contains("replaces")),
        "one movement"
    );
    set_field(&mut h, &rule, "add_do", StudioValueArg::Text("Turn an object".into()));
    studio_do(&mut h, "pick_begin", &rule, "d2_entity", StudioValueArg::None);
    let (_, items) = form_of(&on(&mut h, "pick", "o1")).expect("the rule");
    assert!(notes_of(&items).contains(&(
        "This replaces the movement of action 1: a Move that turns too does both at once.".into(),
        true
    )));

    // At the start nobody takes part: a teleport there cannot run, and its block says so.
    set_field(
        &mut h,
        &rule,
        "w_event",
        StudioValueArg::Text("The scenario starts".into()),
    );
    set_field(
        &mut h,
        &rule,
        "add_do",
        StudioValueArg::Text("Teleport to a point".into()),
    );
    studio_do(&mut h, "pick_begin", &rule, "d3_entity", StudioValueArg::None);
    let (_, items) = form_of(&on(&mut h, "pick", "p1")).expect("the rule");
    let notes = notes_of(&items);
    assert!(notes.contains(&(
        "Off while teleport needs a player, and its trigger fires for nobody.".into(),
        true
    )));
    assert!(notes.contains(&("This needs a player, and the trigger fires for nobody.".into(), true)));
    // A signal may bring a player: the rule runs, and the form says when it would not.
    set_field(&mut h, &rule, "w_event", StudioValueArg::Text("A signal comes".into()));
    let (_, items) = form_of(&set_field(&mut h, &rule, "w_name", StudioValueArg::Text("go".into()))).expect("the rule");
    let notes = notes_of(&items);
    assert!(
        notes.iter().all(|(text, _)| !text.starts_with("Off while")),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|(text, _)| text.starts_with("A signal sent without a player"))
    );

    act(&mut h, "save");
    let saved: toml::Table = std::fs::read_to_string(dir.join("maps").join("review.toml"))
        .expect("saved")
        .parse()
        .expect("toml");
    let doc = crate::maps::parse_document(&saved).expect("a valid map");
    let scenario = doc.scenario.expect("a scenario");
    assert!(matches!(
        scenario.rules[0].actions[0],
        crate::maps::Action::Move {
            rot: Some([0.0, 0.0, 90.0]),
            ..
        }
    ));
}

// The author names an entity: the scene list, a rule's reference and the file say Yard; an attached object leads to what
// it hangs on.
#[test]
fn an_entity_takes_a_name_that_rules_and_the_list_show() {
    let (mut h, dir, _) = map_editor_world("studio_names");
    std::fs::write(
        dir.join("maps").join("named.toml"),
        "version = 2
[[object]]
id = \"o1\"
model = 980
pos = [2494.0, -1690.0, 17.1]
rot = [0.0, 0.0, 0.0]
name = true
[[object]]
id = \"o2\"
model = 1550
parent = \"o1\"
name = \"Bag\tside\"
pos = [0.0, 0.0, 1.0]
rot = [0.0, 0.0, 0.0]
[[colshape]]
id = \"c1\"
kind = \"sphere\"
center = [2496.0, -1696.0, 17.1]
radius = 3
[[scenario.rule]]
id = \"r1\"
when = { event = \"zone_enter\", entity = \"c1\" }
",
    )
    .expect("fixture");
    open_editor(&mut h, "named");
    // A name the core does not read may be anything in an older map: one that is no text is none.
    assert!(form_of(&on(&mut h, "select", "o1")).is_some());
    let (_, rows) = rows_of(&studio_do(&mut h, "rows", "", "object", StudioValueArg::Integer(0))).expect("a page");
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["", "Bagside"]);
    on(&mut h, "select", "c1");
    let sends = set_field(&mut h, "c1", "name", StudioValueArg::Text("Yard".into()));
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("name".into(), true)));
    let (_, rows) = rows_of(&studio_do(&mut h, "rows", "", "colshape", StudioValueArg::Integer(0))).expect("a page");
    assert_eq!(rows[0].name, "Yard");
    let (_, items) = form_of(&on(&mut h, "select", "r1")).expect("the rule");
    assert!(matches!(
        field(&items, "w_entity"),
        Some(StudioFieldValue::Reference { shown, .. }) if shown == "c1  Yard"
    ));
    act(&mut h, "save");
    let saved = std::fs::read_to_string(dir.join("maps").join("named.toml")).expect("saved");
    assert!(saved.contains("name = \"Yard\""), "{saved}");
    act(&mut h, "undo");
    let (_, rows) = rows_of(&studio_do(&mut h, "rows", "", "colshape", StudioValueArg::Integer(0))).expect("a page");
    assert_eq!(rows[0].name, "sphere", "undo takes the name back");

    let (_, items) = form_of(&on(&mut h, "select", "o2")).expect("the attached object");
    assert!(matches!(
        field(&items, "parent"),
        Some(StudioFieldValue::Reference { value, kind: 1, flags, .. })
            if value == "o1" && *flags == crate::protocol::STUDIO_REF_GO
    ));
}

// The rules of an event run in the document's order, which the arrows of a rule's form change, with Undo.
#[test]
fn a_rule_moves_up_and_down_among_the_rules() {
    let (mut h, _dir, _) = map_editor_world("studio_rule_order");
    open_editor(&mut h, "fresh");
    let first = state_of(&place(&mut h, "logic:rule")).expect("added").selected;
    let sends = place(&mut h, "logic:rule");
    let second = state_of(&sends).expect("added").selected;
    let order = |h: &mut Harness| -> Vec<String> {
        let (_, rows) = rows_of(&studio_do(h, "rows", "", "rule", StudioValueArg::Integer(0))).expect("a page");
        rows.into_iter().map(|r| r.id).collect()
    };
    let block = |items: &[StudioItem]| {
        items.iter().find_map(|item| match item {
            StudioItem::Block { key, title, flags, .. } if key == "rule" => Some((title.clone(), *flags)),
            _ => None,
        })
    };
    let (_, items) = form_of(&sends).expect("the rule");
    assert_eq!(
        block(&items),
        Some(("Rule 2 of 2".into(), crate::protocol::STUDIO_BLOCK_UP))
    );
    let sends = studio_do(&mut h, "block", &second, "rule", StudioValueArg::Text("up".into()));
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("rule".into(), true)));
    assert_eq!(order(&mut h), [second.clone(), first.clone()]);
    let sends = studio_do(&mut h, "block", &second, "rule", StudioValueArg::Text("up".into()));
    assert!(answer_of(&sends).is_some_and(|a| !a.1), "the first stays first");
    act(&mut h, "undo");
    assert_eq!(order(&mut h), [first, second]);
}

// A rule takes OR conditions and Else actions from its form, each list with its own blocks, moves and Undo, and the
// map saves them.
#[test]
fn a_rule_builds_or_conditions_and_an_else_branch() {
    let (mut h, dir, _) = map_editor_world("studio_branches");
    open_editor(&mut h, "fresh");
    place(&mut h, "logic:variable");
    let placed = place(&mut h, "logic:rule");
    let rule = state_of(&placed).expect("added").selected;
    let add = |h: &mut Harness, key: &str, what: &str| {
        let sends = set_field(h, &rule, key, StudioValueArg::Text(what.into()));
        assert_eq!(
            answer_of(&sends).map(|a| (a.0, a.1)),
            Some((key.into(), true)),
            "{key} {what}"
        );
        form_of(&sends).expect("the rule").1
    };
    let (_, items) = form_of(&placed).expect("the rule");
    assert!(field(&items, "add_any").is_some(), "an OR condition is offered");
    assert!(
        field(&items, "add_else").is_none(),
        "no condition: Else would never run"
    );

    add(&mut h, "add_if", "A variable");
    add(&mut h, "add_any", "Player is in a vehicle");
    let items = add(&mut h, "add_any", "A variable");
    add(&mut h, "add_do", "Show a message");
    add(&mut h, "add_else", "Show a message");
    let items_before = items;
    let items = add(&mut h, "add_else", "Send a signal");
    assert_eq!(
        block_keys(&items),
        [
            "rule Rule 1 of 1",
            "w A player joins",
            "i1 A variable",
            "a1 Player is in a vehicle",
            "a2 A variable",
            "d1 Show a message",
            "e1 Show a message",
            "e2 Send a signal",
        ]
    );
    assert!(items.iter().any(|item| matches!(
        item,
        StudioItem::Block { key, group, .. } if key == "a1" && group == "Any of"
    )));
    assert!(field(&items_before, "a2_var").is_some());
    let sends = set_field(&mut h, &rule, "e1_text", StudioValueArg::Text("Not yet".into()));
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("e1_text".into(), true)));

    // Else's blocks move among themselves, and Undo puts them back.
    let sends = studio_do(&mut h, "block", &rule, "e2", StudioValueArg::Text("up".into()));
    let (_, items) = form_of(&sends).expect("the rule");
    assert!(block_keys(&items).contains(&"e1 Send a signal".to_string()));
    act(&mut h, "undo");
    // The order of OR conditions decides which is checked first: their blocks move too.
    let sends = studio_do(&mut h, "block", &rule, "a2", StudioValueArg::Text("up".into()));
    let (_, items) = form_of(&sends).expect("the rule");
    assert!(block_keys(&items).contains(&"a1 A variable".to_string()));
    act(&mut h, "undo");
    let sends = studio_do(&mut h, "block", &rule, "a1", StudioValueArg::Text("remove".into()));
    let (_, items) = form_of(&sends).expect("the rule");
    assert!(block_keys(&items).contains(&"a1 A variable".to_string()));
    act(&mut h, "undo");

    act(&mut h, "save");
    let saved = std::fs::read_to_string(dir.join("maps").join("fresh.toml")).expect("saved");
    let table: toml::Table = saved.parse().expect("toml");
    let document = crate::maps::parse_document(&table).expect("the core reads it");
    let r = &document.scenario.expect("a scenario").rules[0];
    assert_eq!((r.conditions.len(), r.any.len()), (1, 2));
    assert_eq!(r.any[0], crate::maps::Condition::InVehicle(None));
    assert_eq!(r.actions.len(), 1);
    assert!(matches!(
        r.otherwise.as_slice(),
        [crate::maps::Action::Message { text, .. }, crate::maps::Action::Signal(_)] if text == "Not yet"
    ));
}

// A rule at the limits of every name and list opens whole, its notes and lines too: the form stays within its parts.
#[test]
fn a_rule_at_its_limits_opens_with_its_notes_and_lines() {
    let (mut h, dir, _) = map_editor_world("studio_rule_limits");
    let long = |prefix: &str, i: usize, len: usize| format!("{prefix}{i:02}{}", "x".repeat(len - prefix.len() - 2));
    let mut text = String::from("version = 2\n");
    for i in 0..32 {
        text += &format!(
            "[[object]]\nid = \"{}\"\nmodel = 1550\npos = [2490.0, {}.0, 17.1]\nrot = [0.0, 0.0, 0.0]\n",
            long("o", i, 64),
            -1690 + i as i32
        );
    }
    for i in 0..18 {
        text += &format!(
            "[[scenario.var]]\nname = \"{}\"\nscope = \"player\"\ntype = \"int\"\n",
            long("v", i, 32)
        );
    }
    let rule = long("r", 0, 64);
    text += &format!(
        "[[scenario.rule]]\nid = \"{rule}\"\nname = \"{}\"\nwhen = {{ event = \"start\" }}\n",
        "n".repeat(48)
    );
    // The groups with the longer titles take every block: OR conditions and Else actions.
    text += "any = [\n";
    for i in 0..8 {
        text += &format!(
            "  {{ check = \"var\", var = \"{}\", op = \"ge\", value = 1 }},\n",
            long("v", i, 32)
        );
    }
    text += "]\nelse = [\n";
    for i in 0..32 {
        text += &format!(
            "  {{ action = \"attach_bone\", entity = \"{}\", bone = \"left_forearm\", offset = [0.5, 0.5, 0.5], rot = [10.5, 10.5, 10.5] }},\n",
            long("o", i, 64)
        );
    }
    text += "]\n";
    std::fs::write(dir.join("maps").join("limits.toml"), text).expect("fixture");
    open_editor(&mut h, "limits");
    let sends = on(&mut h, "select", &rule);
    let (head, items) = form_of(&sends).expect("the rule opens");
    assert_eq!(head.id, rule);
    assert!(
        field(&items, "a8_var").is_some() && field(&items, "e32_entity").is_some(),
        "every block is there"
    );
    assert!(
        items.iter().any(|item| matches!(item, StudioItem::Note { .. }))
            && items.iter().any(|item| matches!(item, StudioItem::Link { .. })),
        "its notes and lines are there"
    );
}

// However many variables and timers, and however long their names, each is picked with the mouse from its row, which
// the search finds; a row the block cannot take is off.
#[test]
fn a_rule_picks_any_variable_or_timer_from_its_row() {
    let (mut h, dir, _) = map_editor_world("studio_logic_pick");
    let name = |prefix: &str, i: usize| format!("{prefix}{i:02}_{}", "n".repeat(28));
    let mut text = String::from("version = 2\n");
    for i in 0..64 {
        let kind = if i % 2 == 0 { "int" } else { "flag" };
        text += &format!("[[scenario.var]]\nname = \"{}\"\ntype = \"{kind}\"\n", name("v", i));
    }
    for i in 0..32 {
        text += &format!("[[scenario.timer]]\nname = \"{}\"\nscope = \"player\"\n", name("t", i));
    }
    text += "[[scenario.rule]]\nid = \"r1\"\nwhen = { event = \"join\" }\n";
    std::fs::write(dir.join("maps").join("many.toml"), text).expect("fixture");
    open_editor(&mut h, "many");
    on(&mut h, "select", "r1");
    set_field(&mut h, "r1", "add_do", StudioValueArg::Text("Add to a variable".into()));
    let (_, items) = form_of(&set_field(
        &mut h,
        "r1",
        "add_do",
        StudioValueArg::Text("Start a timer".into()),
    ))
    .expect("the rule");
    assert!(matches!(
        field(&items, "d1_var"),
        Some(StudioFieldValue::Reference { kind: k, value, flags, .. })
            if *k == kind("variable")
                && value == &format!("var.{}", name("v", 0))
                && *flags == crate::protocol::STUDIO_REF_LOGIC
    ));
    let search = |h: &mut Harness, text: &str| {
        rows_of(&studio_event(
            h,
            crate::event::StudioAction {
                action: "search",
                target: String::new(),
                key: String::new(),
                value: StudioValueArg::Text(text.into()),
                models: Vec::new(),
                entities: Vec::new(),
                pos: [0.0; 3],
                rot: [0.0; 3],
            },
        ))
        .expect("found")
        .1
    };

    // The last variable, a whole number: its row is on, a flag's is off, and the pick sets it.
    studio_do(&mut h, "pick_begin", "r1", "d1_var", StudioValueArg::None);
    let rows = search(&mut h, "v6");
    let off = |id: String| rows.iter().find(|r| r.id == id).map(|r| r.off);
    assert_eq!(off(format!("var.{}", name("v", 62))), Some(false));
    assert_eq!(off(format!("var.{}", name("v", 63))), Some(true), "a flag adds nothing");
    let row = rows
        .iter()
        .find(|r| r.id == format!("var.{}", name("v", 62)))
        .expect("v62");
    assert_eq!(
        row.name, "number, shared",
        "the type, beside the id that holds the name"
    );
    let sends = on(&mut h, "pick", &format!("var.{}", name("v", 62)));
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("d1_var".into(), true)));
    // A flag is refused, and so is an entity or a timer.
    studio_do(&mut h, "pick_begin", "r1", "d1_var", StudioValueArg::None);
    let sends = on(&mut h, "pick", &format!("var.{}", name("v", 63)));
    assert_eq!(
        answer_of(&sends),
        Some(("d1_var".into(), false, "it adds to a whole number variable".into()))
    );
    studio_do(&mut h, "pick_begin", "r1", "d2_timer", StudioValueArg::None);
    let sends = on(&mut h, "pick", &format!("var.{}", name("v", 0)));
    assert!(answer_of(&sends).is_some_and(|a| !a.1), "a variable is no timer");
    studio_do(&mut h, "pick_begin", "r1", "d2_timer", StudioValueArg::None);
    // Every name matches: the timers come first, ahead of a page of variables a timer field cannot take.
    let rows = search(&mut h, "nnnn");
    assert!(
        rows[..32].iter().all(|r| r.id.starts_with("timer.") && !r.off),
        "{rows:?}"
    );
    assert!(rows[32..].iter().all(|r| r.off));
    let sends = on(&mut h, "pick", &format!("timer.{}", name("t", 31)));
    let (_, items) = form_of(&sends).expect("the rule");
    assert_eq!(
        reference(&items, "d2_timer"),
        Some((format!("timer.{}", name("t", 31)), kind("timer")))
    );
    assert_eq!(
        reference(&items, "d1_var"),
        Some((format!("var.{}", name("v", 62)), kind("variable")))
    );
}

// The core takes no value for a reference only where the form offered to clear it.
#[test]
fn only_a_reference_that_may_name_nothing_takes_no_value() {
    let (mut h, _dir, _) = map_editor_world("studio_clear_ref");
    open_editor(&mut h, "fresh");
    let rule = state_of(&place(&mut h, "logic:rule")).expect("added").selected;
    set_field(
        &mut h,
        &rule,
        "w_event",
        StudioValueArg::Text("Player gets in a vehicle".into()),
    );
    let form = form_of(&set_field(
        &mut h,
        &rule,
        "add_do",
        StudioValueArg::Text("Spawn an entity".into()),
    ))
    .expect("the rule")
    .0;
    let mut event_id = 0;
    let mut send = |h: &mut Harness, key: &str| {
        event_id += 1;
        let mut sends = h.session.handle(
            Inbound::StudioAction {
                event_id,
                action: STUDIO_SET_FIELD,
                rev: form.rev,
                target: StudioText::new(&rule).expect("text"),
                key: StudioText::new(key).expect("text"),
                value: StudioValue::None,
                models: StudioModels::default(),
                entities: StudioEntities::default(),
                pos: [0.0; 3],
                rot: [0.0; 3],
            },
            host_addr(1),
        );
        sends.extend(crate::event_dispatch::after_packet(&mut h.session, &mut h.host));
        sends
    };
    assert!(
        answer_of(&send(&mut h, "d1_entity")).is_none(),
        "an entity to spawn is never none: dropped by the core"
    );
    assert_eq!(
        answer_of(&send(&mut h, "w_entity")).map(|a| (a.0, a.1)),
        Some(("w_entity".into(), true))
    );
}

// A map to play: a colshape ahead of the player whose entry spawns a car and ends with success, and a bag worn from the
// join on.
fn play_map(h: &mut Harness, dir: &std::path::Path, map: &str) -> [f32; 3] {
    let [x, y, z] = h.session.api().player(PlayerId(0)).expect("player").pos;
    let goal = [x, y + 20.0, z];
    std::fs::write(
        dir.join("maps").join(format!("{map}.toml")),
        format!(
            "version = 2
[[object]]
id = \"bag\"
model = 1210
pos = [{x}, {y}, {z}]
rot = [0.0, 0.0, 0.0]
spawn = false
[[vehicle]]
id = \"car\"
model = 562
pos = [{x}, {}, {z}]
spawn = false
[[colshape]]
id = \"goal\"
kind = \"sphere\"
center = [{}, {}, {}]
radius = 3
[[scenario.rule]]
id = \"r1\"
when = {{ event = \"zone_enter\", entity = \"goal\" }}
do = [{{ action = \"spawn\", entity = \"car\" }}, {{ action = \"success\" }}]
[[scenario.rule]]
id = \"r2\"
when = {{ event = \"join\" }}
do = [{{ action = \"attach_bone\", entity = \"bag\", bone = \"head\", offset = [0.0, -0.2, 0.0] }}]
",
            y + 10.0,
            goal[0],
            goal[1],
            goal[2]
        ),
    )
    .expect("fixture");
    goal
}

fn press(h: &mut Harness, name: &str) -> Vec<crate::session::Send> {
    host_dispatch(h, |h| {
        h.dispatch_player_action(&crate::sdk::PlayerActionInput {
            player: PlayerId(0),
            name: name.into(),
            pressed: true,
            from_client: true,
        })
    })
}

// The player's client reports it at `pos`; the crossings reach the resources.
fn walk(h: &mut Harness, seq: u32, pos: [f32; 3]) {
    let mut frame = crate::test_support::test_frame();
    frame.pos = pos;
    h.session.handle(Inbound::PlayerSync { seq, frame }, host_addr(1));
    h.session.tick();
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
}

fn worn(sends: &[crate::session::Send]) -> Vec<(bool, u8, [f32; 3])> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::ObjectState {
                model: 1210,
                active,
                bone,
                pos,
                ..
            } => Some((active, bone, pos)),
            _ => None,
        })
        .collect()
}

fn cars_in(h: &mut Harness, world: u32) -> usize {
    let api = h.session.api();
    api.vehicles()
        .into_iter()
        .filter(|&v| api.vehicle(v).is_some_and(|v| v.scope.virtual_world == world))
        .count()
}

#[test]
fn a_play_runs_a_copy_of_the_map_and_its_end_brings_the_session_back_as_it_was() {
    let (mut h, dir, _) = map_editor_world("studio_play");
    let goal = play_map(&mut h, &dir, "arena");
    let file = std::fs::read(dir.join("maps").join("arena.toml")).expect("fixture");
    open_editor(&mut h, "arena");
    assert_eq!(player_world(&mut h.session), 1_000_000);
    let body = h.session.api().player(PlayerId(0)).expect("player").pos;

    // The map as saved, in a world of its own; the joined player wears the bag at once.
    let sends = act(&mut h, "play");
    assert_eq!(player_world(&mut h.session), 2_000_000);
    assert!(!h.session.api().has_edit_session(PlayerId(0)));
    assert_eq!(edit_active(&sends), Some(false));
    assert!(worn(&sends).iter().any(|w| w.0 && w.1 != 0), "{:?}", worn(&sends));
    // A key of the editor does nothing to the map while it plays.
    press(&mut h, "editor_undo");
    assert!(!h.session.api().has_edit_session(PlayerId(0)));

    // The goal spawns the car and ends the play with success: the copy goes, the session and its Studio come back.
    walk(&mut h, 100, goal);
    assert_eq!(player_world(&mut h.session), 1_000_000);
    assert!(h.session.api().has_edit_session(PlayerId(0)));
    assert_eq!(
        h.session.api().player(PlayerId(0)).expect("player").pos,
        body,
        "the body is back where it stood"
    );
    assert_eq!(cars_in(&mut h, 2_000_000), 0);
    assert!(state_of(&on(&mut h, "select", "r1")).is_some_and(|s| s.flags & STUDIO_UNSAVED == 0));
    assert_eq!(std::fs::read(dir.join("maps").join("arena.toml")).expect("kept"), file);
    assert!(
        !dir.join("maps").join(".autosave").join("arena.toml").exists(),
        "nothing changed: no draft"
    );

    // A change plays from a draft; the key stops the play and the map's file stays as it was.
    set_field(&mut h, "r1", "name", StudioValueArg::Text("Goal".into()));
    walk(&mut h, 101, [goal[0], goal[1] - 20.0, goal[2]]);
    press(&mut h, "editor_play");
    assert_eq!(player_world(&mut h.session), 2_000_000);
    let draft = std::fs::read_to_string(dir.join("maps").join(".autosave").join("arena.toml")).expect("a draft");
    assert!(draft.contains("Goal"), "{draft}");
    let sends = press(&mut h, "editor_play");
    assert_eq!(player_world(&mut h.session), 1_000_000);
    assert!(h.session.api().has_edit_session(PlayerId(0)));
    assert!(
        state_of(&sends).is_some_and(|s| s.flags & STUDIO_UNSAVED != 0),
        "the change is still unsaved"
    );
    assert_eq!(std::fs::read(dir.join("maps").join("arena.toml")).expect("kept"), file);
}

// Play from the map's spawn point, start over, and come back to the camera the play began from; the run's log tells what
// each rule did and leads to it.
#[test]
fn a_play_starts_where_the_studio_says_starts_over_and_leaves_its_log() {
    let (mut h, dir, _) = map_editor_world("studio_play_log");
    let goal = play_map(&mut h, &dir, "logged");
    let path = dir.join("maps").join("logged.toml");
    let start = [goal[0] + 5.0, goal[1] - 15.0, goal[2]];
    let mut text = std::fs::read_to_string(&path).expect("fixture");
    text += &format!(
        "[[point]]\nid = \"p1\"\nkind = \"spawn\"\npos = [{}, {}, {}]\nheading = 90.0\n\
         [[scenario.var]]\nname = \"armed\"\ntype = \"flag\"\n\
         [[scenario.rule]]\nid = \"r3\"\nname = \"Armed only\"\nwhen = {{ event = \"join\" }}\n\
         if = [{{ check = \"var\", var = \"armed\", op = \"eq\", value = true }}]\ndo = [{{ action = \"fail\" }}]\n\
         [[scenario.rule]]\nid = \"r4\"\nname = \"Unarmed\"\nwhen = {{ event = \"join\" }}\n\
         if = [{{ check = \"var\", var = \"armed\", op = \"eq\", value = true }}]\n\
         else = [{{ action = \"signal\", name = \"unarmed\" }}]\n\
         [[scenario.rule]]\nid = \"r5\"\nname = \"Bag up\"\nwhen = {{ event = \"join\" }}\n\
         if = [{{ check = \"var\", var = \"armed\", op = \"eq\", value = true }}]\n\
         else = [{{ action = \"move\", entity = \"bag\", by = [0.0, 0.0, 1.0] }}]\n",
        start[0], start[1], start[2]
    );
    std::fs::write(&path, text).expect("fixture");
    open_editor(&mut h, "logged");
    let camera = [goal[0], goal[1] - 30.0, goal[2] + 12.0];
    h.session.handle(
        Inbound::EditCamera {
            seq: 1,
            pos: camera,
            front: [0.0, 1.0, 0.0],
        },
        host_addr(1),
    );
    let at_start = |h: &mut Harness| {
        let pos = h.session.api().player(PlayerId(0)).expect("player").pos;
        (pos[0] - start[0]).abs() < 0.01 && (pos[1] - start[1]).abs() < 0.01
    };

    let sends = studio_do(&mut h, "setting", "", "play_spawn", StudioValueArg::Toggle(true));
    assert!(state_of(&sends).is_some_and(|s| s.flags & crate::protocol::STUDIO_PLAY_SPAWN != 0));
    act(&mut h, "play");
    assert!(at_start(&mut h), "the play starts at the spawn point");
    walk(&mut h, 100, [start[0], start[1] + 3.0, start[2]]);
    press(&mut h, "editor_restart");
    assert_eq!(player_world(&mut h.session), 2_000_000, "still playing");
    assert!(at_start(&mut h), "it starts over where it began");

    // The goal ends the play: the camera comes back where it was.
    let sends = {
        h.session.tick();
        let mut frame = crate::test_support::test_frame();
        frame.pos = goal;
        let mut sends = h.session.handle(Inbound::PlayerSync { seq: 101, frame }, host_addr(1));
        h.session.tick();
        sends.extend(crate::event_dispatch::lifecycle(&mut h.session, &mut h.host));
        sends
    };
    let opened = sends.iter().find_map(|s| match s.packet {
        Outbound::EditState {
            active: true,
            camera: Some(camera),
            ..
        } => Some(camera),
        _ => None,
    });
    assert_eq!(opened, Some((camera, [0.0, 1.0, 0.0])));
    let shown = state_of(&sends).and_then(|s| s.groups.iter().find(|g| g.key == "log").map(|g| g.count));

    // The log of the last run: the failed condition, the worn bag, the success.
    let (_, rows) = rows_of(&studio_do(&mut h, "rows", "", "log", StudioValueArg::Integer(0))).expect("the log");
    assert_eq!(
        shown,
        Some(rows.len() as u32),
        "the Studio counts the firing that ended the play"
    );
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert!(names.contains(&"r3 Armed only: condition 1 did not hold"), "{names:?}");
    assert!(names.contains(&"r2 join: 1 action"), "{names:?}");
    assert!(names.contains(&"r4 Unarmed: else, 1 action"), "{names:?}");
    assert!(names.contains(&"r5 Bag up: else, action 1 failed"), "{names:?}");
    // The action's error is Else's: the condition only did not hold.
    let r5 = rows.iter().find(|r| r.name.starts_with("r5")).expect("r5");
    let (_, items) = form_of(&on(&mut h, "select", &r5.id)).expect("the entry");
    let notes: Vec<String> = items
        .iter()
        .filter_map(|item| match item {
            StudioItem::Note { group, text, .. } => Some(format!("{group}: {text}")),
            _ => None,
        })
        .collect();
    assert!(
        notes.contains(&"If: Condition 1 did not hold.".to_string()),
        "{notes:?}"
    );
    assert!(
        notes.iter().any(|n| n.starts_with("Else: Action 1 failed:")),
        "{notes:?}"
    );
    assert!(names.contains(&"r1 zone_enter: success"), "{names:?}");
    let r3 = rows.iter().find(|r| r.name.starts_with("r3")).expect("r3");
    let (head, items) = form_of(&on(&mut h, "select", &r3.id)).expect("the entry");
    assert_eq!(head.title, "Firing of r3");
    assert!(matches!(
        field(&items, "rule"),
        Some(StudioFieldValue::Reference { value, flags, .. })
            if value == "r3" && *flags == crate::protocol::STUDIO_REF_GO
    ));
    assert!(items.iter().any(|item| matches!(
        item,
        StudioItem::Note { text, warning: true, .. } if text == "Condition 1 did not hold."
    )));
    assert!(items.iter().any(|item| matches!(
        item,
        StudioItem::Note { text, .. } if text == "No action ran: the rule has nothing under Else."
    )));
    // Its rule is one click away.
    let (head, _) = form_of(&on(&mut h, "select", "r3")).expect("the rule");
    assert_eq!(head.id, "r3");
}

#[test]
fn the_bag_of_an_open_rule_sits_on_the_author_s_bone_and_follows_its_fields() {
    let (mut h, dir, _) = map_editor_world("studio_bone");
    play_map(&mut h, &dir, "worn");
    open_editor(&mut h, "worn");
    let sends = on(&mut h, "select", "r2");
    let shown = worn(&sends);
    assert_eq!(shown.len(), 1, "{shown:?}");
    let (active, bone, pos) = shown[0];
    assert!(active && bone != 0);
    assert_eq!(pos, [0.0, -0.2, 0.0]);
    assert!(state_of(&sends).is_some_and(|s| s.hint.contains("body")));

    let sends = set_field(&mut h, "r2", "d1_oy", StudioValueArg::Number(0.5));
    assert!(
        worn(&sends).iter().any(|w| w.0 && w.2 == [0.0, 0.5, 0.0]),
        "{:?}",
        worn(&sends)
    );
    // Another selection takes it off.
    let sends = on(&mut h, "select", "r1");
    assert!(worn(&sends).iter().all(|w| !w.0), "{:?}", worn(&sends));
}

// A firing runs Do or Else: the preview wears the objects of one branch, the one the author changed last.
#[test]
fn the_preview_wears_the_branch_the_author_changed_last() {
    let (mut h, dir, _) = map_editor_world("studio_bone_branch");
    play_map(&mut h, &dir, "branches");
    let path = dir.join("maps").join("branches.toml");
    let mut text = std::fs::read_to_string(&path).expect("fixture");
    text += "[[scenario.var]]\nname = \"armed\"\ntype = \"flag\"\n\
             [[scenario.rule]]\nid = \"r6\"\nwhen = { event = \"join\" }\n\
             if = [{ check = \"var\", var = \"armed\", op = \"eq\", value = true }]\n\
             do = [{ action = \"attach_bone\", entity = \"bag\", bone = \"head\", offset = [0.0, -0.2, 0.0] }]\n\
             else = [{ action = \"attach_bone\", entity = \"bag\", bone = \"head\", offset = [0.0, 0.7, 0.0] }]\n";
    std::fs::write(&path, text).expect("fixture");
    open_editor(&mut h, "branches");
    let shown = |sends: &[crate::session::Send]| -> Vec<[f32; 3]> {
        worn(sends).into_iter().filter(|w| w.0).map(|w| w.2).collect()
    };
    assert_eq!(shown(&on(&mut h, "select", "r6")), [[0.0, -0.2, 0.0]], "Do first");
    let sends = set_field(&mut h, "r6", "e1_oy", StudioValueArg::Number(0.9));
    assert_eq!(shown(&sends), [[0.0, 0.9, 0.0]], "the branch just changed, alone");
    let sends = set_field(&mut h, "r6", "d1_oy", StudioValueArg::Number(0.5));
    assert_eq!(shown(&sends), [[0.0, 0.5, 0.0]]);
}

// A variable picked again keeps the value its fields hold, and so does another of its type; a change of type starts from
// that type's default.
#[test]
fn a_variable_picked_again_keeps_the_value_of_its_condition_and_action() {
    let (mut h, dir, _) = map_editor_world("studio_var_repick");
    std::fs::write(
        dir.join("maps").join("laps.toml"),
        "version = 2\n\
         [[scenario.var]]\nname = \"laps\"\ntype = \"int\"\n\
         [[scenario.var]]\nname = \"best\"\ntype = \"int\"\n\
         [[scenario.var]]\nname = \"armed\"\ntype = \"flag\"\n\
         [[scenario.var]]\nname = \"alarm\"\ntype = \"flag\"\n\
         [[scenario.rule]]\nid = \"r1\"\nwhen = { event = \"join\" }\n\
         if = [{ check = \"var\", var = \"laps\", op = \"ge\", value = 5 }]\n\
         do = [{ action = \"add_var\", var = \"laps\", value = 12 }, \
         { action = \"set_var\", var = \"armed\", value = true }]\n",
    )
    .expect("fixture");
    open_editor(&mut h, "laps");
    on(&mut h, "select", "r1");
    let pick = |h: &mut Harness, key: &str, var: &str| {
        studio_do(h, "pick_begin", "r1", key, StudioValueArg::None);
        form_of(&on(h, "pick", &format!("var.{var}"))).expect("the rule").1
    };
    let number = |items: &[StudioItem], key: &str| match field(items, key) {
        Some(StudioFieldValue::Number { value, .. }) => Some(*value),
        _ => None,
    };
    let choice = |items: &[StudioItem], key: &str| match field(items, key) {
        Some(StudioFieldValue::Choice { options, value }) => Some(options[usize::from(*value)].clone()),
        _ => None,
    };

    // The same variable again changes nothing: no step of Undo, and the map stays saved.
    studio_do(&mut h, "pick_begin", "r1", "i1_var", StudioValueArg::None);
    let sends = on(&mut h, "pick", "var.laps");
    assert_eq!(answer_of(&sends).map(|a| (a.0, a.1)), Some(("i1_var".into(), true)));
    assert!(
        state_of(&sends).is_none_or(|s| s.undo == 0 && s.flags & STUDIO_UNSAVED == 0),
        "{:?}",
        state_of(&sends)
    );
    let items = pick(&mut h, "i1_var", "best");
    assert_eq!(choice(&items, "i1_op").as_deref(), Some("at least"));
    assert_eq!(number(&items, "i1_value"), Some(5.0), "another whole number");
    let items = pick(&mut h, "d1_var", "best");
    assert_eq!(number(&items, "d1_value"), Some(12.0));
    let items = pick(&mut h, "d2_var", "alarm");
    assert_eq!(choice(&items, "d2_value").as_deref(), Some("true"), "another flag");
    let items = pick(&mut h, "i1_var", "armed");
    assert_eq!(
        (
            choice(&items, "i1_op").as_deref(),
            choice(&items, "i1_value").as_deref()
        ),
        (Some("is"), Some("false")),
        "a flag holds no number"
    );
}

// A long run keeps its newest entries and how it ended; a first entry counts the ones that went.
#[test]
fn a_long_run_keeps_its_last_entries_and_its_end() {
    let (mut h, dir, _) = map_editor_world("studio_long_log");
    let goal = play_map(&mut h, &dir, "long");
    let path = dir.join("maps").join("long.toml");
    let start = [goal[0] + 5.0, goal[1] - 15.0, goal[2]];
    let ring = [start[0], start[1] + 6.0, start[2]];
    let mut text = std::fs::read_to_string(&path).expect("fixture");
    text += &format!(
        "[[point]]\nid = \"p1\"\nkind = \"spawn\"\npos = [{}, {}, {}]\nheading = 0.0\n\
         [[colshape]]\nid = \"ring\"\nkind = \"sphere\"\ncenter = [{}, {}, {}]\nradius = 2\n\
         [[scenario.rule]]\nid = \"r3\"\nwhen = {{ event = \"zone_enter\", entity = \"ring\" }}\n\
         do = [{{ action = \"signal\", name = \"in\" }}]\n\
         [[scenario.rule]]\nid = \"r4\"\nwhen = {{ event = \"zone_leave\", entity = \"ring\" }}\n\
         do = [{{ action = \"signal\", name = \"out\" }}]\n",
        start[0], start[1], start[2], ring[0], ring[1], ring[2]
    );
    std::fs::write(&path, text).expect("fixture");
    open_editor(&mut h, "long");
    studio_do(&mut h, "setting", "", "play_spawn", StudioValueArg::Toggle(true));
    act(&mut h, "play");
    let mut seq = 100;
    // A sync a tick, as a client sends them.
    for _ in 0..110 {
        for pos in [ring, start] {
            seq += 1;
            h.session.advance(std::time::Duration::from_millis(50));
            walk(&mut h, seq, pos);
        }
    }
    walk(&mut h, seq + 1, goal);
    h.session.tick();
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_ne!(player_world(&mut h.session), 2_000_000, "the goal ended the play");

    let page = |h: &mut Harness, n: i64| {
        rows_of(&studio_do(h, "rows", "", "log", StudioValueArg::Integer(n)))
            .expect("the log")
            .1
    };
    let first = page(&mut h, 0);
    assert!(first[0].name.ends_with(" earlier entries dropped"), "{:?}", first[0]);
    assert!(!first[0].broken, "a count, not a failure");
    let last = page(&mut h, 4);
    assert_eq!(last.len(), 1, "the count and 200 entries");
    assert!(
        last[0].name.starts_with("r1 "),
        "the firing that ended the run: {:?}",
        last[0]
    );
}

// The status line names the chat commands, which work whatever the keys; the prompt shows the key the player bound.
#[test]
fn a_play_stops_by_chat_whatever_the_keys() {
    let (mut h, dir, _) = map_editor_world("studio_play_stop");
    play_map(&mut h, &dir, "stops");
    open_editor(&mut h, "stops");
    assert!(
        !h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "stop")).0,
        "no play, nothing to stop"
    );
    let sends = act(&mut h, "play");
    assert_eq!(player_world(&mut h.session), 2_000_000);
    let status = sends.iter().find_map(|s| match &s.packet {
        Outbound::HudStatusLine { active: true, text, .. } => {
            Some(String::from_utf8_lossy(text).trim_end_matches('\0').to_string())
        }
        _ => None,
    });
    assert_eq!(status.as_deref(), Some("stops: /stop ends it, /restart starts over"));
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ActionPrompt { active: true, .. }))
    );

    let (consumed, _) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "restart"));
    assert!(consumed && player_world(&mut h.session) == 2_000_000, "started over");
    let (consumed, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "stop"));
    assert!(consumed);
    assert_ne!(player_world(&mut h.session), 2_000_000, "back in the editor");
    let hidden = |sends: &[crate::session::Send]| {
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ActionPrompt { active: false, .. }))
    };
    assert!(hidden(&sends));

    // The end of the session during a play takes the prompt down too.
    act(&mut h, "play");
    let sends = crate::event_dispatch::console_command(&mut h.session, &mut h.host, "editor_end 0").expect("held");
    assert!(hidden(&sends), "the session's end");
}

#[test]
fn the_inspector_makes_an_entity_wait_for_a_rule_and_undo_brings_it_back() {
    let (mut h, dir, _) = map_editor_world("studio_waits");
    play_map(&mut h, &dir, "waits");
    open_editor(&mut h, "waits");
    let appears = |items: &[StudioItem]| match field(items, "spawn") {
        Some(StudioFieldValue::Choice { options, value }) => Some(options[usize::from(*value)].clone()),
        _ => None,
    };
    let (_, items) = form_of(&on(&mut h, "select", "car")).expect("the car");
    assert_eq!(appears(&items).as_deref(), Some("by a rule"));
    let sends = set_field(&mut h, "car", "spawn", StudioValueArg::Text("at load".into()));
    assert_eq!(
        appears(&form_of(&sends).expect("the car").1).as_deref(),
        Some("at load")
    );
    act(&mut h, "save");
    let saved = std::fs::read_to_string(dir.join("maps").join("waits.toml")).expect("saved");
    let doc = crate::maps::parse_document(&saved.parse::<toml::Table>().expect("toml")).expect("valid");
    assert!(doc.vehicles.iter().all(|v| v.spawn), "{saved}");
    let sends = act(&mut h, "undo");
    assert_eq!(
        appears(&form_of(&sends).expect("the car").1).as_deref(),
        Some("by a rule")
    );
    // A colshape is never spawned: it has no such field.
    let (_, shape) = form_of(&on(&mut h, "select", "goal")).expect("the colshape");
    assert_eq!(appears(&shape), None);
}
