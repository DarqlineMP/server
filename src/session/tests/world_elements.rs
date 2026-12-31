use super::*;
use crate::protocol::{BLIP_PULSE, BLIP_SHORT_RANGE, MAX_BLIP_SIZE, MIN_BLIP_SIZE};
use crate::protocol::{CHECKPOINT_AIR, CHECKPOINT_NORMAL, DIALOG_INPUT_LEN, DIALOG_MESSAGE};
use crate::protocol::{
    DIALOG_FORM_VALUES_LEN, FORM_FIELD_CHECKBOX, FORM_FIELD_NUMBER, FORM_FIELD_SELECT, FORM_FIELD_SLIDER,
    FORM_FIELD_TEXT,
};
use crate::protocol::{
    MAX_TABLE_CELL_LEN, MAX_TABLE_COLUMNS, MAX_TABLE_ROWS, TABLE_ALIGN_LEFT, TABLE_ALIGN_RIGHT, TABLE_COLUMN_TITLE_LEN,
};
use crate::protocol::{MENU_INPUT_BACK, MENU_INPUT_SELECT, MENU_NO_ITEM, ObjectMaterial};
use crate::protocol::{PedestrianLight, TrafficLight, TrafficLights};
use crate::protocol::{WORLD_MARKER_ARROW, WORLD_MARKER_CORONA, WORLD_MARKER_CYLINDER};
use crate::reliable::MAX_PENDING_RELIABLE;
use crate::sdk::{
    Attach, BlipParams, BuildingRemovalParams, CheckpointParams, DialogParams, GangZoneParams, LabelParams,
    MaterialLook, ObjectParams, ObjectParentId, SeaLevelParams, TableCell, TableColumn, TableParams,
    TrafficLightsSetting, WorldMarkerParams,
};

fn label(pos: [f32; 3]) -> LabelParams {
    LabelParams {
        text: "shop".into(),
        color: 0xFFFFFF,
        pos,
        draw_distance: 20.0,
        attach: Attach::None,
        viewer: None,
        scope: WorldScope::default(),
    }
}

fn blip(pos: [f32; 3]) -> BlipParams {
    BlipParams {
        sprite: 0,
        color: 0xFF0000,
        pos,
        attach: Attach::None,
        viewer: None,
        scope: WorldScope::default(),
        size: 1.0,
        pulse: false,
        short_range: false,
        draw_distance: None,
    }
}

fn zone() -> GangZoneParams {
    GangZoneParams {
        min: [100.0, 200.0],
        max: [300.0, 400.0],
        color: 0xFF0000,
        alpha: 0x80,
        visible: true,
        scope: WorldScope::default(),
    }
}

fn checkpoint(player: u32, kind: u8, pos: [f32; 3]) -> CheckpointParams {
    CheckpointParams {
        player: PlayerId(player),
        kind,
        pos,
        next: pos,
        radius: 3.0,
        color: 0xFF0000,
        scope: WorldScope::default(),
    }
}

// Label shows (true) and hides (false) in `sends`, per recipient.
fn label_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::Label3D { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

fn blip_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::Blip { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

fn zone_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::GangZone { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

fn removal(model: Option<u16>, radius: f32) -> BuildingRemovalParams {
    BuildingRemovalParams {
        model,
        pos: [2494.3, -1696.2, 17.1],
        radius,
        scope: WorldScope::default(),
    }
}

fn sea(level: f32, virtual_world: u32) -> SeaLevelParams {
    SeaLevelParams {
        level,
        scope: WorldScope {
            virtual_world,
            interior: 0,
            instance: 0,
        },
    }
}

fn sea_levels(sends: &[Send]) -> Vec<(SocketAddr, Option<f32>)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::WaterLevel { sea, .. } => Some((send.to[0], sea)),
            _ => None,
        })
        .collect()
}

fn removal_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::BuildingRemoval { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

fn checkpoint_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::Checkpoint { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

fn sync_at(s: &mut Session, seq: u32, from: SocketAddr, pos: [f32; 3]) -> Vec<Send> {
    let frame = Frame { pos, ..test_frame() };
    s.handle(Inbound::PlayerSync { seq, frame }, from)
}

fn crossings(s: &mut Session) -> Vec<(u32, bool)> {
    drain!(s, Checkpoint)
        .into_iter()
        .map(|e| (e.checkpoint.0, e.entered))
        .collect()
}

fn spawn_pos(s: &mut Session) -> [f32; 3] {
    s.api().spawn_point().pos
}

fn offset(pos: [f32; 3], dx: f32) -> [f32; 3] {
    [pos[0] + dx, pos[1], pos[2]]
}

#[test]
fn a_label_is_shown_in_its_scope_within_its_distance() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = spawn_pos(&mut s);
    let (_, sends) = s.api().add_label(label(at)).expect("valid");
    let mut shown = label_edges(&sends);
    shown.sort_by_key(|(a, _)| a.port());
    assert_eq!(shown, vec![(addr(1), true), (addr(2), true)]);

    let hidden = s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    assert_eq!(label_edges(&hidden), vec![(addr(2), false)], "another world hides it");
    let back = s.api().set_virtual_world(PlayerId(1), 0).expect("known");
    assert_eq!(label_edges(&back), vec![(addr(2), true)]);

    let far = s.api().teleport(PlayerId(1), offset(at, 21.0), 0.0, 0).expect("known");
    assert_eq!(label_edges(&far), vec![(addr(2), false)], "past the draw distance");
}

#[test]
fn a_label_with_a_viewer_reaches_only_it_and_dies_with_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = spawn_pos(&mut s);
    let (id, sends) = s
        .api()
        .add_label(LabelParams {
            viewer: Some(PlayerId(1)),
            ..label(at)
        })
        .expect("valid");
    assert_eq!(label_edges(&sends), vec![(addr(2), true)]);
    s.closed(addr(2));
    assert_eq!(
        s.api().remove_label(id),
        Err(ApiError::LabelNotFound(id)),
        "the id of a departed viewer names the next player"
    );
}

#[test]
fn a_label_on_a_player_skips_that_player_and_goes_with_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (id, sends) = s
        .api()
        .add_label(LabelParams {
            attach: Attach::Player(1),
            ..label([0.0, 0.0, 1.0])
        })
        .expect("valid");
    assert_eq!(label_edges(&sends), vec![(addr(1), true)]);
    s.closed(addr(2));
    assert_eq!(
        label_edges(&s.tick()),
        vec![(addr(1), false)],
        "hidden by the next reconcile"
    );
    assert_eq!(s.api().remove_label(id), Err(ApiError::LabelNotFound(id)));
}

#[test]
fn a_label_change_reaches_who_sees_it_and_a_bad_one_is_refused() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_label(label(at)).expect("valid");
    let sends = s.api().set_label_text(id, "closed").expect("valid");
    assert_eq!(label_edges(&sends), vec![(addr(1), true)]);
    let again = s.api().set_label_color(id, 0x00FF00).expect("valid");
    assert_eq!(label_edges(&again), vec![(addr(1), true)]);
    assert!(s.api().set_label_color(id, 0x0100_0000).is_err());
    assert!(s.api().set_label_text(id, "").is_err());
    assert!(
        s.api().set_label_text(id, &"x".repeat(256)).is_err(),
        "the field keeps its NUL"
    );
    assert!(s.api().set_label_position(id, [f32::NAN, 0.0, 0.0]).is_err());
    for bad in [
        LabelParams {
            draw_distance: 0.0,
            ..label(at)
        },
        LabelParams {
            draw_distance: 301.0,
            ..label(at)
        },
        LabelParams {
            color: 0x0100_0000,
            ..label(at)
        },
        LabelParams {
            pos: [f32::INFINITY, 0.0, 0.0],
            ..label(at)
        },
        LabelParams {
            attach: Attach::Player(9),
            ..label(at)
        },
        LabelParams {
            attach: Attach::Vehicle(9),
            ..label(at)
        },
        LabelParams {
            viewer: Some(PlayerId(9)),
            ..label(at)
        },
    ] {
        assert!(s.api().add_label(bad).is_err());
    }
}

#[test]
fn an_attached_label_is_measured_from_itself_and_a_vehicle_blip_starts_at_the_vehicle() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let far = offset(at, 25.0);
    let (vehicle, _) = s
        .api()
        .add_vehicle(crate::sdk::VehicleSpec {
            model: 411,
            pos: far,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid");
    let (_, sends) = s
        .api()
        .add_label(LabelParams {
            attach: Attach::Vehicle(vehicle.0),
            ..label([-10.0, 0.0, 0.0])
        })
        .expect("valid");
    assert_eq!(
        label_edges(&sends),
        vec![(addr(1), true)],
        "15 away, though the vehicle is 25"
    );

    let (_, sends) = s
        .api()
        .add_blip(BlipParams {
            attach: Attach::Vehicle(vehicle.0),
            ..blip([0.0; 3])
        })
        .expect("valid");
    let seeded = sends.iter().find_map(|send| match send.packet {
        Outbound::Blip { pos, active: true, .. } => Some(pos),
        _ => None,
    });
    assert_eq!(seeded, Some(far), "a viewer without the vehicle has this position");
    assert!(s.api().add_label(label([1e30, 0.0, 0.0])).is_err(), "past the world");
}

#[test]
fn a_label_on_a_vehicle_is_shown_only_while_the_vehicle_is_streamed() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (vehicle, _) = s
        .api()
        .add_vehicle(crate::sdk::VehicleSpec {
            model: 411,
            pos: offset(at, 250.0),
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid");
    let (_, sends) = s
        .api()
        .add_label(LabelParams {
            draw_distance: 300.0,
            attach: Attach::Vehicle(vehicle.0),
            ..label([0.0; 3])
        })
        .expect("valid");
    assert!(label_edges(&sends).is_empty(), "in its distance, past the stream");

    let near = s.api().teleport(PlayerId(0), offset(at, 60.0), 0.0, 0).expect("known");
    assert_eq!(label_edges(&near), vec![(addr(1), true)], "in the pass that streams it");
    let back = s.api().teleport(PlayerId(0), at, 0.0, 0).expect("known");
    assert_eq!(label_edges(&back), vec![(addr(1), false)]);
}

#[test]
fn a_blip_is_filtered_by_scope_not_distance_and_goes_with_its_vehicle() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (_, sends) = s.api().add_blip(blip([3000.0, 3000.0, 0.0])).expect("valid");
    assert_eq!(blip_edges(&sends).len(), 2, "shown at any distance");
    let hidden = s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    assert_eq!(blip_edges(&hidden), vec![(addr(2), false)]);

    let at = spawn_pos(&mut s);
    let (vehicle, _) = s
        .api()
        .add_vehicle(crate::sdk::VehicleSpec {
            model: 411,
            pos: at,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid");
    let (id, sends) = s
        .api()
        .add_blip(BlipParams {
            attach: Attach::Vehicle(vehicle.0),
            ..blip(at)
        })
        .expect("valid");
    assert_eq!(blip_edges(&sends), vec![(addr(1), true)], "the vehicle's scope");
    assert!(
        s.api()
            .add_blip(BlipParams {
                sprite: 5,
                attach: Attach::Vehicle(vehicle.0),
                ..blip(at)
            })
            .is_err(),
        "an entity blip has no icon"
    );
    let hides = s.api().remove_vehicle(vehicle).expect("known");
    assert_eq!(blip_edges(&hides), vec![(addr(1), false)]);
    assert_eq!(s.api().remove_blip(id), Err(ApiError::BlipNotFound(id)));
    assert!(s.api().add_blip(blip([1e30, 0.0, 0.0])).is_err());
    assert!(s.api().add_blip(BlipParams { sprite: 64, ..blip(at) }).is_err());
}

#[test]
fn a_blip_with_a_draw_distance_leaves_past_it_and_returns_inside_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = spawn_pos(&mut s);
    let (id, sends) = s
        .api()
        .add_blip(BlipParams {
            draw_distance: Some(50.0),
            ..blip(at)
        })
        .expect("valid");
    assert_eq!(blip_edges(&sends).len(), 2);

    let edge = s.api().teleport(PlayerId(1), offset(at, 55.0), 0.0, 0).expect("known");
    assert!(
        blip_edges(&edge).is_empty(),
        "a shown blip stays a little past its distance"
    );
    let far = s.api().teleport(PlayerId(1), offset(at, 61.0), 0.0, 0).expect("known");
    assert_eq!(
        blip_edges(&far),
        vec![(addr(2), false)],
        "past the distance and the margin"
    );
    let edge = s.api().teleport(PlayerId(1), offset(at, 55.0), 0.0, 0).expect("known");
    assert!(
        blip_edges(&edge).is_empty(),
        "a hidden blip comes back only within its distance"
    );
    let near = s.api().teleport(PlayerId(1), offset(at, 45.0), 0.0, 0).expect("known");
    assert_eq!(blip_edges(&near), vec![(addr(2), true)]);

    let far = s.api().teleport(PlayerId(1), offset(at, 500.0), 0.0, 0).expect("known");
    assert_eq!(blip_edges(&far), vec![(addr(2), false)]);
    let any = s.api().set_blip_draw_distance(id, None).expect("known");
    assert!(
        blip_edges(&any).contains(&(addr(2), true)),
        "no distance shows it anywhere"
    );
}

#[test]
fn a_blip_style_reaches_its_viewers_and_a_bad_one_is_refused() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_blip(blip(at)).expect("valid");
    let style = |sends: &[Send]| {
        sends.iter().find_map(|send| match send.packet {
            Outbound::Blip {
                active: true,
                size,
                flags,
                ..
            } => Some((size, flags)),
            _ => None,
        })
    };
    let sends = s.api().set_blip_size(id, 0.5).expect("valid");
    assert_eq!(style(&sends), Some((0.5, 0)));
    let sends = s.api().set_blip_pulse(id, true).expect("valid");
    assert_eq!(style(&sends), Some((0.5, BLIP_PULSE)));
    let sends = s.api().set_blip_short_range(id, true).expect("valid");
    assert_eq!(style(&sends), Some((0.5, BLIP_PULSE | BLIP_SHORT_RANGE)));

    for size in [0.0, MIN_BLIP_SIZE - 0.01, MAX_BLIP_SIZE + 0.01, f32::NAN, f32::INFINITY] {
        assert!(s.api().set_blip_size(id, size).is_err(), "size {size}");
        assert!(
            s.api().add_blip(BlipParams { size, ..blip(at) }).is_err(),
            "size {size}"
        );
    }
    for d in [0.0, -1.0, 20_001.0, f32::NAN, f32::INFINITY] {
        assert!(s.api().set_blip_draw_distance(id, Some(d)).is_err(), "distance {d}");
        assert!(
            s.api()
                .add_blip(BlipParams {
                    draw_distance: Some(d),
                    ..blip(at)
                })
                .is_err(),
            "distance {d}"
        );
    }
    let spec = s.api().blip_spec(id).expect("known");
    assert_eq!(
        (spec.size, spec.pulse, spec.short_range, spec.draw_distance),
        (0.5, true, true, None),
        "a refused change changes nothing"
    );
}

#[test]
fn a_blip_on_a_player_outside_the_stream_stands_at_its_position() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let far = [2500.0, 2500.0, 10.0];
    sync_at(&mut s, 1, addr(2), far);
    s.tick();
    let (_, sends) = s
        .api()
        .add_blip(BlipParams {
            attach: Attach::Player(1),
            ..blip([0.0; 3])
        })
        .expect("valid");
    let shown: Vec<_> = sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::Blip { pos, active: true, .. } => Some((send.to[0], pos)),
            _ => None,
        })
        .collect();
    assert_eq!(shown, vec![(addr(1), far)], "far away, at its place, and not to itself");
}

#[test]
fn a_blip_waits_for_its_players_spawn() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    ); // id 1, still before its spawn
    let (_, sends) = s
        .api()
        .add_blip(BlipParams {
            attach: Attach::Player(1),
            ..blip([0.0; 3])
        })
        .expect("valid");
    assert!(blip_edges(&sends).is_empty(), "no position to mark yet");
}

#[test]
fn a_viewer_before_its_spawn_gets_no_blip_on_a_player() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    ); // id 1, still before its spawn
    assert!(blip_edges(&sends).is_empty());
    let (_, sends) = s
        .api()
        .add_blip(BlipParams {
            attach: Attach::Player(0),
            ..blip([0.0; 3])
        })
        .expect("valid");
    assert!(
        blip_edges(&sends).is_empty(),
        "its position stays hidden from a client that never spawns"
    );

    let (_, sends) = s.api().add_blip(blip([100.0, 100.0, 10.0])).expect("valid");
    assert_eq!(
        blip_edges(&sends).len(),
        2,
        "a coordinate is the mode's own and not a player's"
    );
}

#[test]
fn a_blip_on_a_vehicle_outside_the_world_stays_where_the_client_accepts_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let (vehicle, _) = s
        .api()
        .add_vehicle(crate::sdk::VehicleSpec {
            model: 411,
            pos: [0.0, 0.0, 10.0],
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid");
    // No API puts it there; the blip must hold even so.
    s.set_vehicle_path_for_test(vehicle.0, &[(Duration::ZERO, [1e7, 0.0, 10.0], [0.0, 0.0, 0.0, 1.0])]);
    let at = [100.0, 100.0, 10.0];
    let (_, sends) = s
        .api()
        .add_blip(BlipParams {
            attach: Attach::Vehicle(vehicle.0),
            ..blip(at)
        })
        .expect("valid");
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::Blip { pos, active: true, .. } if pos == at))
    );
}

#[test]
fn a_blip_refresh_skips_a_position_outside_the_world() {
    let mut primitives = crate::world_elements::WorldElements::new(Instant::now());
    let spec = crate::world_elements::BlipSpec {
        sprite: 0,
        color: 0xFF0000,
        pos: [0.0; 3],
        attach: crate::world_elements::Attach::Player(0),
        viewer: None,
        scope: WorldScope::default(),
        size: 1.0,
        pulse: false,
        short_range: false,
        draw_distance: None,
    };
    let id = primitives.add_blip(spec, Instant::now()).expect("room");
    let mut entities = crate::world_elements::Entities::default();
    let later = Instant::now() + Duration::from_secs(5);

    entities.players.insert(0, ([1e7, 0.0, 0.0], WorldScope::default()));
    primitives.refresh_blips(&entities, later);
    assert_eq!(
        primitives.blip(id).unwrap().pos,
        [0.0; 3],
        "a client's decoder would refuse it"
    );

    entities.players.insert(0, ([100.0, 0.0, 0.0], WorldScope::default()));
    primitives.refresh_blips(&entities, later);
    assert_eq!(primitives.blip(id).unwrap().pos, [100.0, 0.0, 0.0]);
}

fn object(pos: [f32; 3]) -> ObjectParams {
    ObjectParams {
        model: 3095,
        pos,
        rot: [0.0; 3],
        stream_distance: 100.0,
        parent: None,
        viewer: None,
        scope: WorldScope::default(),
        scale: 1.0,
        collision: true,
    }
}

// Object shows (true) and hides (false) in `sends`, per recipient.
fn object_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::ObjectState { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

#[test]
fn an_object_is_shown_by_distance_and_scope_and_hidden_on_removal() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, sends) = s.api().add_object(object(offset(at, 50.0))).expect("valid");
    assert_eq!(object_edges(&sends), vec![(addr(1), true)]);
    sync_at(&mut s, 1, addr(1), offset(at, 500.0));
    assert_eq!(object_edges(&s.tick()), vec![(addr(1), false)]);
    sync_at(&mut s, 2, addr(1), at);
    assert_eq!(object_edges(&s.tick()), vec![(addr(1), true)]);
    let elsewhere = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(object_edges(&elsewhere), vec![(addr(1), false)]);
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(object_edges(&back), vec![(addr(1), true)]);
    assert_eq!(
        object_edges(&s.api().remove_object(id).expect("known")),
        vec![(addr(1), false)]
    );
    assert_eq!(s.api().remove_object(id), Err(ApiError::ObjectNotFound(id)));
}

#[test]
fn an_object_comes_back_into_view_with_its_material_look() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_object(object(offset(at, 50.0))).expect("valid");
    let look = MaterialLook {
        color: Some(0x336699),
        source: Some((1346, 2)),
    };
    s.api().set_object_material(id, 1, Some(look)).expect("valid");
    let worn = vec![ObjectMaterial {
        slot: 1,
        color: look.color,
        source: look.source,
    }];
    let shown = |sends: &[Send]| {
        sends.iter().find_map(|send| match &send.packet {
            Outbound::ObjectState {
                active: true,
                materials,
                ..
            } => Some(materials.clone()),
            _ => None,
        })
    };
    sync_at(&mut s, 1, addr(1), offset(at, 500.0));
    assert_eq!(object_edges(&s.tick()), vec![(addr(1), false)]);
    sync_at(&mut s, 2, addr(1), at);
    assert_eq!(shown(&s.tick()), Some(worn.clone()), "back in range");
    s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(shown(&back), Some(worn), "back in its scope");
}

#[test]
fn a_late_joiner_gets_an_object_with_the_rest_of_its_movement() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_object(object(offset(at, 10.0))).expect("valid");
    s.api()
        .move_object(id, offset(at, 20.0), None, 60_000)
        .expect("in range");
    let joined = {
        join(&mut s, addr(2));
        s.tick()
    };
    let show = joined
        .iter()
        .find_map(|send| match send.packet {
            Outbound::ObjectState {
                active: true,
                move_ms,
                to,
                ..
            } if send.to[0] == addr(2) => Some((move_ms, to)),
            _ => None,
        })
        .or_else(|| {
            // The join itself may already have streamed it: a change brings it to both again.
            let sends = s
                .api()
                .move_object(id, offset(at, 20.0), None, 60_000)
                .expect("in range");
            sends.iter().find_map(|send| match send.packet {
                Outbound::ObjectState {
                    active: true,
                    move_ms,
                    to,
                    ..
                } if send.to[0] == addr(2) => Some((move_ms, to)),
                _ => None,
            })
        })
        .expect("shown to the newcomer");
    assert!(show.0 > 0 && show.0 <= 60_000);
    assert_eq!(show.1, offset(at, 20.0));
}

#[test]
fn one_viewer_alone_sees_a_private_object_and_its_departure_takes_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = spawn_pos(&mut s);
    let (id, sends) = s
        .api()
        .add_object(ObjectParams {
            viewer: Some(PlayerId(1)),
            ..object(at)
        })
        .expect("valid");
    assert_eq!(object_edges(&sends), vec![(addr(2), true)]);
    s.closed(addr(9));
    assert!(s.api().object_exists(id), "another address's close changes nothing");
    s.api().kick(PlayerId(1), "bye").expect("known");
    assert!(!s.api().object_exists(id));
}

#[test]
fn an_attached_object_follows_its_parent_in_and_out_and_goes_with_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = spawn_pos(&mut s);
    let (root, _) = s.api().add_object(object(at)).expect("valid");
    let (worn, sends) = s
        .api()
        .add_object(ObjectParams {
            parent: Some(ObjectParentId::Player(PlayerId(1))),
            ..object([0.0, 0.0, 1.0])
        })
        .expect("valid");
    assert!(
        object_edges(&sends).contains(&(addr(2), true)),
        "the wearer sees its own"
    );
    let attached = sends.iter().find_map(|send| match send.packet {
        Outbound::ObjectState {
            attach_kind, attach_id, ..
        } => Some((attach_kind, attach_id)),
        _ => None,
    });
    assert_eq!(attached, Some((crate::protocol::ATTACH_PLAYER, 1)));
    // Another world takes the parent and what it wears out of the first player's view.
    let away = s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    let hides: Vec<_> = object_edges(&away)
        .into_iter()
        .filter(|e| *e == (addr(1), false))
        .collect();
    assert_eq!(hides.len(), 1);
    let back = s.api().set_virtual_world(PlayerId(1), 0).expect("known");
    assert!(object_edges(&back).contains(&(addr(1), true)));
    // A respawn keeps it: only the departure takes it.
    s.api()
        .attach_object(root, ObjectParentId::Object(worn), [0.0; 3], [0.0; 3])
        .expect("no cycle");
    s.api().kick(PlayerId(1), "bye").expect("known");
    assert!(!s.api().object_exists(worn));
    assert!(!s.api().object_exists(root), "down the whole chain");
}

#[test]
fn a_vehicle_removal_takes_what_it_carries() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (vehicle, _) = s
        .api()
        .add_vehicle(crate::sdk::VehicleSpec {
            model: 411,
            pos: at,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid");
    let (carried, _) = s
        .api()
        .add_object(ObjectParams {
            parent: Some(ObjectParentId::Vehicle(vehicle)),
            ..object([0.0, 0.0, 2.0])
        })
        .expect("valid");
    s.api().remove_vehicle(vehicle).expect("known");
    assert!(!s.api().object_exists(carried));
}

#[test]
fn a_bad_object_is_refused() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    for model in [0, 7, 411, 784] {
        assert!(
            s.api().add_object(ObjectParams { model, ..object(at) }).is_err(),
            "model {model}"
        );
    }
    for pos in [[f32::NAN, 0.0, 0.0], [f32::INFINITY, 0.0, 0.0], [1e7, 0.0, 0.0]] {
        assert_eq!(
            s.api().add_object(object(pos)).err(),
            Some(ApiError::InvalidPosition),
            "{pos:?}"
        );
    }
    for rot in [[f32::NAN, 0.0, 0.0], [1e6, 0.0, 0.0]] {
        assert!(
            s.api().add_object(ObjectParams { rot, ..object(at) }).is_err(),
            "{rot:?}"
        );
    }
    for stream_distance in [0.0, -1.0, f32::NAN, 1e6] {
        assert!(
            s.api()
                .add_object(ObjectParams {
                    stream_distance,
                    ..object(at)
                })
                .is_err(),
            "{stream_distance}"
        );
    }
    let parents = [
        ObjectParentId::Player(PlayerId(9)),
        ObjectParentId::Vehicle(VehicleId(9)),
        ObjectParentId::Object(ObjectId(9)),
    ];
    for parent in parents {
        assert!(
            s.api()
                .add_object(ObjectParams {
                    parent: Some(parent),
                    ..object(at)
                })
                .is_err(),
            "{parent:?}"
        );
    }
    assert!(
        s.api()
            .add_object(ObjectParams {
                parent: Some(ObjectParentId::Player(PlayerId(0))),
                ..object([1e5, 0.0, 0.0])
            })
            .is_err(),
        "an offset out of range"
    );
    assert!(
        s.api()
            .add_object(ObjectParams {
                viewer: Some(PlayerId(9)),
                ..object(at)
            })
            .is_err()
    );
}

#[test]
fn a_bad_object_command_changes_nothing() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_object(object(at)).expect("valid");
    let far = [at[0] + 3000.0, at[1], at[2]];
    assert!(s.api().move_object(id, far, None, 1000).is_err(), "too fast");
    assert!(s.api().move_object(id, offset(at, 1.0), None, 0).is_err(), "no time");
    assert!(
        s.api().move_object(id, offset(at, 1.0), None, u32::MAX).is_err(),
        "too long"
    );
    assert!(s.api().move_object(id, [f32::NAN, 0.0, 0.0], None, 1000).is_err());
    assert!(
        s.api()
            .move_object(id, offset(at, 1.0), Some([f32::NAN; 3]), 1000)
            .is_err()
    );
    assert!(s.api().set_object_position(id, [f32::INFINITY; 3]).is_err());
    assert!(s.api().set_object_rotation(id, [f32::NAN; 3]).is_err());
    assert_eq!(s.api().object_moving(id), Some(false));
    assert_eq!(s.api().object_pose(id).expect("there").0, at);
    let (child, _) = s
        .api()
        .add_object(ObjectParams {
            parent: Some(ObjectParentId::Object(id)),
            ..object([0.0; 3])
        })
        .expect("valid");
    assert_eq!(
        s.api().move_object(child, offset(at, 1.0), None, 1000),
        Err(ApiError::ObjectAttached(child))
    );
    assert!(
        s.api()
            .attach_object(id, ObjectParentId::Object(child), [0.0; 3], [0.0; 3])
            .is_err(),
        "a cycle"
    );
    assert!(s.api().detach_object(child).expect("known").0);
    assert!(!s.api().detach_object(child).expect("known").0);
}

#[test]
fn objects_reach_the_player_ahead_of_its_teleport() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let far = [at[0] + 1000.0, at[1], at[2]];
    s.api().add_object(object(far)).expect("valid");
    let sends = s.api().teleport(PlayerId(0), far, 0.0, 0).expect("known");
    let object_at = sends
        .iter()
        .position(|send| matches!(send.packet, Outbound::ObjectState { .. }));
    let teleport_at = sends
        .iter()
        .position(|send| matches!(send.packet, Outbound::TeleportPlayer { .. }));
    assert!(object_at.expect("streamed") < teleport_at.expect("teleported"));
}

fn grants(sends: &[Send]) -> usize {
    sends
        .iter()
        .filter(|send| {
            matches!(
                send.packet,
                Outbound::SpawnPlayer { .. } | Outbound::RespawnPlayer { .. }
            )
        })
        .count()
}

#[test]
fn a_connect_grant_waits_for_the_floor_and_a_retry_does_not_overtake_it() {
    let mut s = session();
    let sends = s.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(addr(1)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(1),
    );
    assert!(matches!(sends[0].packet, Outbound::ServerHello { .. }));
    let sp = s.api().spawn_point();
    s.api().add_object(object(sp.pos)).expect("valid");
    s.api()
        .spawn_player(PlayerId(0), sp, skin_for(0), variant_for(0))
        .expect("arm");
    let first = s.handle(Inbound::RequestSpawn, addr(1));
    assert!(!object_edges(&first).is_empty(), "the floor goes out");
    assert_eq!(grants(&first), 0);
    assert_eq!(grants(&s.handle(Inbound::RequestSpawn, addr(1))), 0);
    assert_eq!(grants(&s.tick()), 0);
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    assert_eq!(grants(&s.tick()), 1, "goes out by itself once the floor is acked");
    assert_eq!(grants(&s.tick()), 0, "once");
    assert_eq!(
        grants(&s.handle(Inbound::RequestSpawn, addr(1))),
        1,
        "a lost grant still heals"
    );
}

#[test]
fn a_respawn_grant_waits_for_the_floor_and_goes_without_objects_at_once() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    assert_eq!(grants(&s.handle(Inbound::RespawnRequest, addr(1))), 1);

    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(1),
    );
    let at = spawn_pos(&mut s);
    s.api().add_object(object(at)).expect("valid");
    kill_as_event(&mut s, addr(1), 2);
    s.advance(MIN_RESPAWN_TIME);
    assert_eq!(grants(&s.handle(Inbound::RespawnRequest, addr(1))), 0);
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    assert_eq!(grants(&s.tick()), 1);
}

// The places in the lane, as indexes into `sends`, of the object shows and of the teleport: events of one bundle share an
// event_id and keep their order.
fn landing_order(sends: &[Send]) -> (Vec<usize>, usize) {
    let mut shows = Vec::new();
    let mut teleport = None;
    for (at, send) in sends.iter().enumerate() {
        match send.packet {
            Outbound::ObjectState { active: true, .. } => shows.push(at),
            Outbound::TeleportPlayer { .. } => teleport = Some(at),
            _ => {}
        }
    }
    (shows, teleport.expect("teleported"))
}

// Each message in a step of its own, so each takes a bundle.
fn fill_queue_leaving(s: &mut Session, room: usize) {
    for _ in 0..MAX_PENDING_RELIABLE - room {
        s.api().send_message(PlayerId(0), "x").expect("room");
        s.seal_reliable();
    }
}

#[test]
fn a_crowded_queue_still_puts_the_floor_ahead_of_the_teleport() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let at = spawn_pos(&mut s);
    let far = [at[0] + 1000.0, at[1], at[2]];
    s.api().add_object(object(far)).expect("valid");
    fill_queue_leaving(&mut s, 20);
    let sends = s.api().teleport(PlayerId(0), far, 0.0, 0).expect("room for both");
    let (shows, teleport) = landing_order(&sends);
    assert_eq!(shows.len(), 1, "inside the reserve a regular pass would send none");
    assert!(shows[0] < teleport);
}

#[test]
fn a_teleport_with_no_room_for_its_floor_is_refused_and_changes_nothing() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let at = spawn_pos(&mut s);
    let far = [at[0] + 1000.0, at[1], at[2]];
    s.api().add_object(object(far)).expect("valid");
    fill_queue_leaving(&mut s, 1);
    assert!(s.api().teleport(PlayerId(0), far, 0.0, 0).is_err());
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let sends = s.api().teleport(PlayerId(0), far, 0.0, 0).expect("the queue is free");
    let (shows, teleport) = landing_order(&sends);
    assert!(shows.len() == 1 && shows[0] < teleport, "the refusal consumed nothing");
}

#[test]
fn a_landing_shows_the_floor_before_the_old_hides() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    for i in 0..50 {
        s.api().add_object(object(offset(at, i as f32 * 0.01))).expect("room");
    }
    s.tick();
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let far = [at[0] + 1000.0, at[1], at[2]];
    s.api().add_object(object(far)).expect("valid");
    fill_queue_leaving(&mut s, 10);
    let sends = s.api().teleport(PlayerId(0), far, 0.0, 0).expect("room");
    let (shows, teleport) = landing_order(&sends);
    assert!(shows.len() == 1 && shows[0] < teleport);
    let hides = object_edges(&sends).iter().filter(|(_, active)| !active).count();
    assert_eq!(hides, 0, "the hides wait outside the reserve");
}

#[test]
fn a_spawn_grant_waits_for_the_floor_of_its_point_and_not_for_another_object() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let at = spawn_pos(&mut s);
    let far = [at[0] + 1000.0, at[1], at[2]];
    let point = crate::spawn::SpawnPoint {
        pos: far,
        ..s.api().spawn_point()
    };
    kill(&mut s, addr(1));
    s.advance(Duration::from_secs(60));
    s.api().set_respawn(PlayerId(0), Duration::ZERO, point).expect("dead");
    let (_, sends) = s.api().add_object(object(at)).expect("valid");
    let other = sends
        .iter()
        .find_map(|send| match send.packet {
            Outbound::ObjectState { event_id, .. } => Some(event_id),
            _ => None,
        })
        .expect("shown where the player lies");
    while s.api().send_message(PlayerId(0), "x").is_ok() {}
    s.api().add_object(object(far)).expect("valid");
    assert_eq!(
        grants(&s.handle(Inbound::RespawnRequest, addr(1))),
        0,
        "no room for the floor"
    );
    // The other object acked: no room still, and the grant does not take that for its floor.
    s.handle(Inbound::ClientAck { ack: other }, addr(1));
    assert_eq!(grants(&s.tick()), 0);
    // Room now: the floor is queued in this tick, and the grant must not overtake it in the same tick.
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let tick = s.tick();
    assert!(object_edges(&tick).contains(&(addr(1), true)), "the floor goes out");
    assert_eq!(grants(&tick), 0);
    assert_eq!(grants(&s.tick()), 0, "not acked yet");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    assert_eq!(grants(&s.tick()), 1);
    assert_eq!(grants(&s.tick()), 0, "once");
}

#[test]
fn a_spawn_grant_with_no_room_for_its_floor_waits_for_a_retry() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let at = spawn_pos(&mut s);
    fill_queue_leaving(&mut s, 1);
    // Added with the queue full: nothing of it has gone out yet.
    s.api().add_object(object(at)).expect("valid");
    assert_eq!(
        grants(&s.handle(Inbound::RespawnRequest, addr(1))),
        0,
        "no floor, no grant"
    );
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let retry = s.handle(Inbound::RespawnRequest, addr(1));
    assert!(!object_edges(&retry).is_empty(), "the floor goes out now");
    assert_eq!(grants(&retry), 0, "ahead of the grant");
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    assert_eq!(grants(&s.tick()), 1);
}

#[test]
fn a_map_shown_at_once_leaves_queue_room_for_the_teleport() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let far = [at[0] + 1000.0, at[1], at[2]];
    for i in 0..600 {
        s.api().add_object(object(offset(far, i as f32 * 0.01))).expect("room");
    }
    let sends = s
        .api()
        .teleport(PlayerId(0), far, 0.0, 0)
        .expect("the queue keeps room for it");
    assert!(!object_edges(&sends).is_empty());
    assert!(s.reliable_room(0) > 0, "the shows leave the queue room");
}

#[test]
fn leaving_a_dense_map_leaves_queue_room_for_the_teleport() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    for i in 0..200 {
        s.api().add_object(object(offset(at, i as f32 * 0.01))).expect("room");
    }
    // The objects shown so far are acknowledged on no client here: the queue stays full of them.
    let far = [at[0] + 1000.0, at[1], at[2]];
    for _ in 0..3 {
        s.tick();
    }
    let sends = s
        .api()
        .teleport(PlayerId(0), far, 0.0, 0)
        .expect("the queue keeps room for it");
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::TeleportPlayer { .. }))
    );
}

#[test]
fn a_movement_ends_once_with_an_event_and_a_stop_with_none() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_object(object(at)).expect("valid");
    s.api().move_object(id, offset(at, 0.05), None, 1).expect("in range");
    s.advance(Duration::from_millis(5));
    s.tick();
    assert_eq!(drain!(s, ObjectMoveEnd), vec![id]);
    s.tick();
    assert!(drain!(s, ObjectMoveEnd).is_empty());
    assert_eq!(s.api().object_pose(id).expect("there").0, offset(at, 0.05));
    s.api().move_object(id, at, None, 1).expect("in range");
    assert!(s.api().stop_object(id).expect("known").0);
    s.advance(Duration::from_millis(5));
    s.tick();
    assert!(drain!(s, ObjectMoveEnd).is_empty());
}

#[test]
fn a_movement_end_goes_with_an_object_removed_before_the_resources_heard_of_it() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let (id, _) = s.api().add_object(object(at)).expect("valid");
    s.api().move_object(id, offset(at, 0.05), None, 1).expect("in range");
    s.advance(Duration::from_millis(5));
    s.tick();
    s.api().remove_object(id).expect("known");
    assert!(drain!(s, ObjectMoveEnd).is_empty());
}

#[test]
fn a_gang_zone_is_filtered_by_scope_not_distance() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (id, sends) = s.api().add_gang_zone(zone()).expect("valid");
    assert_eq!(zone_edges(&sends).len(), 2, "shown at any distance");
    let hidden = s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    assert_eq!(zone_edges(&hidden), vec![(addr(2), false)]);
    let back = s.api().set_virtual_world(PlayerId(1), 0).expect("known");
    assert_eq!(zone_edges(&back), vec![(addr(2), true)]);
    let hides = s.api().remove_gang_zone(id).expect("known");
    assert_eq!(zone_edges(&hides).len(), 2);
    assert_eq!(s.api().remove_gang_zone(id), Err(ApiError::GangZoneNotFound(id)));
}

#[test]
fn a_map_with_no_room_for_a_later_family_queues_nothing() {
    use crate::maps::{MapColshape, MapDocument, MapGangZone};
    use crate::sdk::ColshapeForm;
    let mut s = session();
    join(&mut s, addr(1));
    let form = ColshapeForm::Sphere {
        center: [0.0; 3],
        radius: 1.0,
    };
    let mut last = None;
    for _ in 0..crate::world_elements::MAX_ELEMENTS {
        last = Some(s.api().add_colshape(form.clone(), WorldScope::default()).expect("room"));
    }
    let document = MapDocument {
        gang_zones: vec![MapGangZone {
            id: "zone".into(),
            min: [100.0, 200.0],
            max: [300.0, 400.0],
            interior: 0,
            color: 0xFF0000,
            alpha: 0x80,
            attrs: Default::default(),
        }],
        colshapes: vec![MapColshape {
            id: "shape".into(),
            form,
            interior: 0,
            attrs: Default::default(),
        }],
        ..Default::default()
    };
    let queued = s.sent_events(&addr(1));
    assert_eq!(
        s.api()
            .load_map(&document, WorldScope::default(), crate::sdk::EffectOwner(1))
            .err(),
        Some(ApiError::TooManyPrimitives)
    );
    assert_eq!(s.sent_events(&addr(1)), queued, "no zone show waits to be resent");
    let (_, sends) = s.api().add_gang_zone(zone()).expect("the zones are untouched");
    assert_eq!(zone_edges(&sends).len(), 1);
    // The same map fits once there is room for its colshape too.
    s.api().remove_colshape(last.expect("added")).expect("known");
    let (loaded, sends) = s
        .api()
        .load_map(&document, WorldScope::default(), crate::sdk::EffectOwner(1))
        .expect("fits");
    assert_eq!((loaded.gang_zones.len(), loaded.colshapes.len()), (1, 1));
    assert_eq!(zone_edges(&sends).len(), 1);
}

#[test]
fn a_map_with_a_size_the_world_has_no_room_for_creates_nothing() {
    use crate::maps::{MapDocument, MapObject};
    let mut s = session();
    join(&mut s, addr(1));
    let mut last = None;
    for i in 0..crate::objects::MAX_OBJECT_SIZES {
        let params = ObjectParams {
            scale: 2.0 + i as f32 * 0.01,
            ..object([0.0; 3])
        };
        last = Some(s.api().add_object(params).expect("room").0);
    }
    let at = |x: f32, scale: f32| MapObject {
        id: format!("o{x}"),
        model: 3095.into(),
        pos: [x, 0.0, 3.0],
        rot: [0.0; 3],
        interior: 0,
        parent: None,
        stream_distance: 100.0,
        scale,
        materials: Vec::new(),
        collision: true,
        spawn: true,
    };
    let document = MapDocument {
        objects: vec![at(1.0, 1.0), at(2.0, 0.5)],
        ..Default::default()
    };
    assert_eq!(
        s.api()
            .load_map(&document, WorldScope::default(), crate::sdk::EffectOwner(1))
            .err(),
        Some(ApiError::TooManyPrimitives)
    );
    let placed = |s: &mut Session| {
        let api = s.api();
        (1..=1000)
            .filter(|&id| {
                api.object_pose(crate::sdk::ObjectId(id))
                    .is_some_and(|(pos, _)| pos[0] >= 1.0)
            })
            .count()
    };
    assert_eq!(placed(&mut s), 0, "not even the object of the usual size");
    s.api().remove_object(last.expect("added")).expect("known");
    let (loaded, _) = s
        .api()
        .load_map(&document, WorldScope::default(), crate::sdk::EffectOwner(1))
        .expect("fits");
    assert_eq!(loaded.objects.len(), 2);
    assert_eq!(placed(&mut s), 2);
}

#[test]
fn a_map_object_of_a_resource_model_loads_while_its_resource_runs() {
    use crate::client_files::ClientResource;
    use crate::maps::{MapDocument, MapModel, MapObject};
    use crate::resource_models::CompiledModel;
    let mut s = session();
    join(&mut s, addr(1));
    let object = |model: MapModel| MapObject {
        id: "ramp".into(),
        model,
        pos: [1.0, 0.0, 3.0],
        rot: [0.0; 3],
        interior: 0,
        parent: None,
        stream_distance: 100.0,
        scale: 1.0,
        materials: Vec::new(),
        collision: true,
        spawn: true,
    };
    let document = MapDocument {
        objects: vec![
            object(3095.into()),
            object(MapModel::Resource {
                resource: "props".into(),
                model: "ramp".into(),
            }),
        ],
        ..Default::default()
    };
    let load = |s: &mut Session| {
        s.api()
            .load_map(&document, WorldScope::default(), crate::sdk::EffectOwner(1))
    };
    assert_eq!(
        load(&mut s).err(),
        Some(ApiError::InvalidPrimitive(
            "a map object names a model of a resource that is not running"
        ))
    );
    assert!(
        !s.api().object_exists(crate::sdk::ObjectId(1)),
        "nothing of the map was made"
    );

    let compiled = CompiledModel {
        bytes: vec![0; 16],
        reach: 2.0,
        tuning: None,
        breakable: false,
        timed_or_moving: false,
        timed: false,
        material_names: Vec::new(),
        images: Vec::new(),
    };
    let ramp = crate::resource_models::DeclaredModel {
        name: "ramp".into(),
        base: 3095,
        replaces: None,
        chosen: false,
        compiled,
    };
    let run = ClientResource::with_models("props", 1, Vec::new(), vec![ramp], Vec::new(), Vec::new()).unwrap();
    s.api().add_client_resource(std::sync::Arc::new(run)).unwrap();
    let (loaded, _) = load(&mut s).expect("loads");
    let number = s.api().resource_model("props", "ramp").expect("running");
    assert_eq!(s.api().object_model(loaded.objects[1]), Some(number));
}

#[test]
fn a_gang_zone_change_reaches_who_sees_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (id, _) = s.api().add_gang_zone(zone()).expect("valid");

    let sends = s.api().set_gang_zone_flash(id, Some(0x00FF00)).expect("known");
    assert_eq!(zone_edges(&sends).len(), 2);
    assert!(sends.iter().all(|send| !matches!(
        send.packet,
        Outbound::GangZone {
            flashing: false,
            active: true,
            ..
        }
    )));
    assert!(sends.iter().any(|send| matches!(
        send.packet,
        Outbound::GangZone {
            flashing: true,
            flash_color: 0x00FF00,
            ..
        }
    )));
    let sends = s.api().set_gang_zone_flash(id, None).expect("known");
    assert!(sends.iter().any(|send| matches!(
        send.packet,
        Outbound::GangZone {
            flashing: false,
            active: true,
            ..
        }
    )));

    let sends = s.api().set_gang_zone_color(id, 0x0000FF, None).expect("known");
    assert!(sends.iter().any(|send| matches!(
        send.packet,
        Outbound::GangZone {
            color: 0x0000FF,
            alpha: 0x80,
            ..
        }
    )));
    let sends = s.api().set_gang_zone_color(id, 0x0000FF, Some(0x20)).expect("known");
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::GangZone { alpha: 0x20, .. }))
    );
    assert!(s.api().set_gang_zone_color(id, 0x100_0000, None).is_err());
    assert!(s.api().set_gang_zone_flash(id, Some(0x100_0000)).is_err());

    let rev = s.api().gang_zone_rev(id).expect("known");
    let sends = s
        .api()
        .set_gang_zone_area(id, [-50.0, -60.0], [70.0, 80.0])
        .expect("valid");
    assert_eq!(zone_edges(&sends).len(), 2);
    assert!(sends.iter().all(|send| matches!(
        send.packet,
        Outbound::GangZone {
            min: [-50.0, -60.0],
            max: [70.0, 80.0],
            ..
        }
    )));
    let rev = rev + 1;
    assert_eq!(s.api().gang_zone_rev(id), Some(rev));
    let sends = s
        .api()
        .set_gang_zone_area(id, [-50.0, -60.0], [70.0, 80.0])
        .expect("valid");
    assert!(sends.is_empty(), "the same rectangle again sends nothing");
    assert_eq!(s.api().gang_zone_rev(id), Some(rev));
    for (min, max) in [
        ([1.0, 1.0], [1.0, 2.0]),
        ([2.0, 1.0], [1.0, 2.0]),
        ([f32::NAN, 1.0], [2.0, 2.0]),
        ([0.0, 0.0], [f32::INFINITY, 1.0]),
        ([0.0, 0.0], [7000.0, 1.0]),
        ([-7000.0, 0.0], [1.0, 1.0]),
    ] {
        assert!(s.api().set_gang_zone_area(id, min, max).is_err(), "{min:?} {max:?}");
    }
    assert_eq!(s.api().gang_zone_rev(id), Some(rev), "no refusal changed it");
    assert!(
        s.api()
            .set_gang_zone_area(crate::sdk::GangZoneId(999_999), [0.0; 2], [1.0; 2])
            .is_err()
    );
}

#[test]
fn a_gang_zone_is_shown_and_hidden_per_player_or_for_all() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (id, sends) = s
        .api()
        .add_gang_zone(GangZoneParams {
            visible: false,
            ..zone()
        })
        .expect("valid");
    assert!(zone_edges(&sends).is_empty(), "created hidden");

    let only = s
        .api()
        .set_gang_zone_visible(id, Some(PlayerId(1)), true)
        .expect("known");
    assert_eq!(zone_edges(&only), vec![(addr(2), true)]);
    let all = s.api().set_gang_zone_visible(id, None, true).expect("known");
    assert_eq!(zone_edges(&all), vec![(addr(1), true)], "the other one has it already");
    let one_out = s
        .api()
        .set_gang_zone_visible(id, Some(PlayerId(0)), false)
        .expect("known");
    assert_eq!(zone_edges(&one_out), vec![(addr(1), false)]);
    let again = s
        .api()
        .set_gang_zone_visible(id, Some(PlayerId(0)), false)
        .expect("known");
    assert!(zone_edges(&again).is_empty(), "no change, no packet");
    let none = s.api().set_gang_zone_visible(id, None, false).expect("known");
    assert_eq!(zone_edges(&none), vec![(addr(2), false)]);
    assert_eq!(
        s.api().set_gang_zone_visible(id, Some(PlayerId(9)), true),
        Err(ApiError::PlayerNotFound(PlayerId(9)))
    );
}

#[test]
fn a_gang_zone_choice_does_not_pass_to_the_next_owner_of_a_player_id() {
    let mut s = session();
    join(&mut s, addr(1));
    let (id, _) = s
        .api()
        .add_gang_zone(GangZoneParams {
            visible: false,
            ..zone()
        })
        .expect("valid");
    let shown = s
        .api()
        .set_gang_zone_visible(id, Some(PlayerId(0)), true)
        .expect("known");
    assert_eq!(zone_edges(&shown), vec![(addr(1), true)]);

    s.closed(addr(1));
    join(&mut s, addr(2));
    let sends = s.api().set_gang_zone_color(id, 0x00FF00, None).expect("known");
    assert!(
        zone_edges(&sends).is_empty(),
        "the new player of id 0 was never shown it"
    );
}

#[test]
fn a_bad_gang_zone_is_refused() {
    let mut s = session();
    join(&mut s, addr(1));
    let bad = |min, max| GangZoneParams { min, max, ..zone() };
    for params in [
        bad([300.0, 200.0], [100.0, 400.0]),
        bad([100.0, 400.0], [300.0, 200.0]),
        bad([100.0, 200.0], [100.0, 400.0]),
        bad([f32::NAN, 200.0], [300.0, 400.0]),
        bad([100.0, 200.0], [f32::INFINITY, 400.0]),
        bad([100.0, 200.0], [1e30, 400.0]),
        GangZoneParams {
            color: 0x100_0000,
            ..zone()
        },
    ] {
        assert!(s.api().add_gang_zone(params).is_err(), "{params:?}");
    }
}

#[test]
fn a_building_removal_applies_to_its_scope_at_any_distance() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (id, sends) = s.api().add_building_removal(removal(Some(17697), 2.0)).expect("valid");
    assert_eq!(removal_edges(&sends).len(), 2, "applied at any distance");
    let hidden = s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    assert_eq!(
        removal_edges(&hidden),
        vec![(addr(2), false)],
        "another scope sees the original world"
    );
    let back = s.api().set_virtual_world(PlayerId(1), 0).expect("known");
    assert_eq!(removal_edges(&back), vec![(addr(2), true)]);
    let restored = s.api().remove_building_removal(id).expect("known");
    assert_eq!(removal_edges(&restored).len(), 2);
    assert_eq!(
        s.api().remove_building_removal(id),
        Err(ApiError::BuildingRemovalNotFound(id))
    );
}

#[test]
fn a_player_joining_later_gets_the_removals_of_its_scope() {
    let mut s = session();
    let (_, sends) = s.api().add_building_removal(removal(Some(17697), 2.0)).expect("valid");
    assert!(removal_edges(&sends).is_empty(), "nobody to apply it to");
    let elsewhere = BuildingRemovalParams {
        scope: WorldScope {
            virtual_world: 7,
            interior: 0,
            instance: 0,
        },
        ..removal(None, 50.0)
    };
    s.api().add_building_removal(elsewhere).expect("valid");
    join(&mut s, addr(1));
    // Moving to world 7 lifts the removal the join applied and applies the one of world 7.
    let moved = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(removal_edges(&moved), vec![(addr(1), false), (addr(1), true)]);
}

#[test]
fn a_teleport_brings_the_removals_of_its_destination_ahead_of_itself() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api().add_building_removal(removal(Some(17697), 2.0)).expect("valid");
    let inside = BuildingRemovalParams {
        scope: WorldScope {
            virtual_world: 0,
            interior: 3,
            instance: 0,
        },
        ..removal(None, 50.0)
    };
    s.api().add_building_removal(inside).expect("valid");
    let sends = s
        .api()
        .teleport_to_ground(PlayerId(0), [2494.3, -1696.2, 17.1], 0.0, 3)
        .expect("room");
    let teleport = sends
        .iter()
        .position(|send| matches!(send.packet, Outbound::TeleportPlayer { .. }))
        .expect("teleported");
    let ahead: Vec<bool> = sends[..teleport]
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::BuildingRemoval { active, .. } => Some(active),
            _ => None,
        })
        .collect();
    assert_eq!(
        ahead.len(),
        2,
        "the lift of the old one and the new one, ahead: {ahead:?}"
    );
    assert!(ahead.contains(&true) && ahead.contains(&false));
    assert!(
        removal_edges(&sends[teleport..]).is_empty(),
        "nothing left for the pass after it"
    );
}

#[test]
fn a_teleport_brings_every_removal_of_its_destination_ahead_of_itself() {
    let mut s = session();
    join(&mut s, addr(1));
    let land = [2494.3, -1696.2, 17.1];
    // More than the queue holds as one event a bundle: they share bundles.
    let count = 600;
    for i in 0..count {
        let a = i as f32;
        let inside = BuildingRemovalParams {
            pos: [land[0] + a * 0.1, land[1], land[2]],
            scope: WorldScope {
                virtual_world: 0,
                interior: 3,
                instance: 0,
            },
            ..removal(Some(17697), 2.0)
        };
        s.api().add_building_removal(inside).expect("valid");
    }
    let sends = s.api().teleport_to_ground(PlayerId(0), land, 0.0, 3).expect("room");
    let teleport = sends
        .iter()
        .position(|send| matches!(send.packet, Outbound::TeleportPlayer { .. }))
        .expect("teleported");
    assert_eq!(
        removal_edges(&sends[..teleport]).len(),
        count,
        "all ahead of the teleport"
    );
    assert!(removal_edges(&sends[teleport..]).is_empty());
}

#[test]
fn the_objects_of_a_landing_leave_room_for_its_removals() {
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let land = [2494.3, -1696.2, 17.1];
    let scope = WorldScope {
        virtual_world: 0,
        interior: 3,
        instance: 0,
    };
    let count = 600;
    for i in 0..count {
        let a = i as f32 * 0.1;
        let inside = BuildingRemovalParams {
            pos: [land[0] + a, land[1], land[2]],
            scope,
            ..removal(Some(17697), 2.0)
        };
        s.api().add_building_removal(inside).expect("valid");
        let obj = ObjectParams {
            scope,
            ..object([land[0], land[1] + a * 0.1, land[2]])
        };
        s.api().add_object(obj).expect("room");
    }
    // What the floor, the removals and the teleport need, and no more.
    fill_queue_leaving(&mut s, 49);
    let sends = s.api().teleport_to_ground(PlayerId(0), land, 0.0, 3).expect("room");
    let teleport = sends
        .iter()
        .position(|send| matches!(send.packet, Outbound::TeleportPlayer { .. }))
        .expect("teleported");
    assert_eq!(
        removal_edges(&sends[..teleport]).len(),
        count,
        "all ahead of the teleport"
    );
    assert!(
        sends[..teleport]
            .iter()
            .any(|send| matches!(send.packet, Outbound::ObjectState { active: true, .. })),
        "the floor too"
    );
}

#[test]
fn a_building_removal_carries_its_model_and_sphere() {
    let mut s = session();
    join(&mut s, addr(1));
    for (model, wire) in [(Some(17697), 17697), (None, crate::protocol::BUILDING_ANY_MODEL)] {
        let (id, sends) = s.api().add_building_removal(removal(model, 2.0)).expect("valid");
        let packet = sends
            .iter()
            .find_map(|send| match send.packet {
                Outbound::BuildingRemoval {
                    removal_id,
                    active,
                    model,
                    pos,
                    radius,
                    ..
                } => Some((removal_id, active, model, pos, radius)),
                _ => None,
            })
            .expect("shown");
        assert_eq!(packet, (id.0, true, wire, [2494.3, -1696.2, 17.1], 2.0));
    }
}

#[test]
fn a_bad_building_removal_is_refused() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = |pos| BuildingRemovalParams {
        pos,
        ..removal(Some(17697), 2.0)
    };
    for params in [
        removal(Some(411), 2.0),
        removal(Some(0), 2.0),
        removal(Some(17697), 0.0),
        removal(Some(17697), 1000.5),
        removal(Some(17697), f32::NAN),
        removal(None, 250.5),
        at([f32::NAN, 0.0, 0.0]),
        at([7000.0, 0.0, 0.0]),
    ] {
        assert!(s.api().add_building_removal(params).is_err(), "{params:?}");
    }
    for params in [removal(Some(17697), 1000.0), removal(None, 250.0)] {
        assert!(s.api().add_building_removal(params).is_ok(), "{params:?}");
    }
}

#[test]
fn the_server_holds_a_limited_number_of_building_removals() {
    let mut s = session();
    for _ in 0..crate::world_elements::MAX_BUILDING_REMOVALS {
        s.api().add_building_removal(removal(Some(17697), 2.0)).expect("room");
    }
    assert_eq!(
        s.api().add_building_removal(removal(Some(17697), 2.0)).err(),
        Some(ApiError::TooManyBuildingRemovals)
    );
}

#[test]
fn a_checkpoint_reaches_its_player_in_its_scope() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = spawn_pos(&mut s);
    let (id, sends) = s
        .api()
        .add_checkpoint(checkpoint(1, CHECKPOINT_NORMAL, at))
        .expect("valid");
    assert_eq!(checkpoint_edges(&sends), vec![(addr(2), true)], "only its player");
    let hidden = s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    assert_eq!(checkpoint_edges(&hidden), vec![(addr(2), false)]);
    let hides = s.api().remove_checkpoint(id).expect("known");
    assert!(checkpoint_edges(&hides).is_empty(), "already hidden");
    for _ in 0..16 {
        s.api()
            .add_checkpoint(checkpoint(0, CHECKPOINT_NORMAL, at))
            .expect("under the limit");
    }
    assert_eq!(
        s.api().add_checkpoint(checkpoint(0, CHECKPOINT_NORMAL, at)).err(),
        Some(ApiError::TooManyPrimitives)
    );
    assert!(s.api().add_checkpoint(checkpoint(9, CHECKPOINT_NORMAL, at)).is_err());
    assert!(s.api().add_checkpoint(checkpoint(1, 5, at)).is_err());
    assert!(
        s.api()
            .add_checkpoint(CheckpointParams {
                radius: f32::NAN,
                ..checkpoint(1, CHECKPOINT_NORMAL, at)
            })
            .is_err()
    );
}

#[test]
fn a_position_flood_cannot_flood_crossings() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let far = offset(at, 10.0);
    sync_at(&mut s, 1, addr(1), far);
    s.api()
        .add_checkpoint(checkpoint(0, CHECKPOINT_NORMAL, at))
        .expect("valid");
    for seq in 2..=500u32 {
        sync_at(&mut s, seq, addr(1), if seq % 2 == 0 { at } else { far });
    }
    let crossed = crossings(&mut s).len();
    assert!((20..=30).contains(&crossed), "the burst, not the flood: {crossed}");
}

#[test]
fn one_frame_cannot_spend_past_the_crossing_budget() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let far = offset(at, 10.0);
    sync_at(&mut s, 1, addr(1), far);
    for _ in 0..16 {
        s.api()
            .add_checkpoint(checkpoint(0, CHECKPOINT_NORMAL, at))
            .expect("valid");
    }
    sync_at(&mut s, 2, addr(1), at);
    assert_eq!(crossings(&mut s).len(), 16, "all of them fit the burst");
    sync_at(&mut s, 3, addr(1), far);
    let rest = crossings(&mut s).len();
    assert!((4..=5).contains(&rest), "what is left of the burst, not 16: {rest}");
}

#[test]
fn crossing_a_checkpoint_follows_the_server_position() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    let far = offset(at, 10.0);
    sync_at(&mut s, 1, addr(1), far);
    let (id, _) = s
        .api()
        .add_checkpoint(checkpoint(0, CHECKPOINT_NORMAL, at))
        .expect("valid");
    assert!(crossings(&mut s).is_empty(), "outside when created");

    sync_at(&mut s, 2, addr(1), offset(at, 1.0));
    assert_eq!(crossings(&mut s), vec![(id.0, true)]);
    assert_eq!(s.api().checkpoint_inside(id), Some(true));
    sync_at(&mut s, 3, addr(1), offset(at, 2.0));
    assert!(crossings(&mut s).is_empty(), "once per entry");

    sync_at(&mut s, 4, addr(1), [at[0], at[1], at[2] + 4.0]);
    assert!(crossings(&mut s).is_empty(), "a ground checkpoint is a tall cylinder");
    sync_at(&mut s, 5, addr(1), far);
    assert_eq!(crossings(&mut s), vec![(id.0, false)]);

    // Another scope is outside, without a frame of its own.
    sync_at(&mut s, 6, addr(1), at);
    crossings(&mut s);
    s.api().set_virtual_world(PlayerId(0), 3).expect("known");
    s.tick();
    assert_eq!(crossings(&mut s), vec![(id.0, false)]);
    sync_at(&mut s, 7, addr(1), at);
    assert!(crossings(&mut s).is_empty(), "not in that world");
}

#[test]
fn an_air_checkpoint_is_a_sphere_and_a_removed_one_is_silent() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    sync_at(&mut s, 1, addr(1), at);
    let (id, _) = s
        .api()
        .add_checkpoint(checkpoint(0, CHECKPOINT_AIR, at))
        .expect("valid");
    assert_eq!(crossings(&mut s), vec![(id.0, true)], "created around the player");
    sync_at(&mut s, 2, addr(1), [at[0], at[1], at[2] + 4.0]);
    assert_eq!(crossings(&mut s), vec![(id.0, false)], "past the radius upward");
    sync_at(&mut s, 3, addr(1), at);
    s.api().remove_checkpoint(id).expect("known");
    assert!(crossings(&mut s).is_empty(), "the entry went with it, no leave");
}

fn world_marker(kind: u8, pos: [f32; 3], viewer: Option<u32>) -> WorldMarkerParams {
    WorldMarkerParams {
        kind,
        pos,
        size: 2.0,
        color: 0xFFC000,
        alpha: 0xFF,
        target: pos,
        viewer: viewer.map(PlayerId),
        scope: WorldScope::default(),
    }
}

// World marker shows (true) and hides (false) in `sends`, per recipient.
fn world_marker_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::WorldMarker { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

fn marker_crossings(s: &mut Session) -> Vec<(u32, u32, bool)> {
    drain!(s, WorldMarker)
        .into_iter()
        .map(|e| (e.player.0, e.marker.0, e.entered))
        .collect()
}

#[test]
fn a_world_marker_reaches_everyone_in_its_scope_or_its_one_player() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = spawn_pos(&mut s);
    let (everyone, sends) = s
        .api()
        .add_world_marker(world_marker(WORLD_MARKER_CYLINDER, offset(at, 50.0), None))
        .expect("valid");
    let mut edges = world_marker_edges(&sends);
    edges.sort();
    assert_eq!(edges, vec![(addr(1), true), (addr(2), true)]);
    let (_, sends) = s
        .api()
        .add_world_marker(world_marker(WORLD_MARKER_ARROW, offset(at, 50.0), Some(1)))
        .expect("valid");
    assert_eq!(world_marker_edges(&sends), vec![(addr(2), true)], "only its player");
    let hidden = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(world_marker_edges(&hidden), vec![(addr(1), false)], "another scope");
    let hides = s.api().remove_world_marker(everyone).expect("known");
    assert_eq!(world_marker_edges(&hides), vec![(addr(2), false)]);
    assert_eq!(
        s.api().remove_world_marker(everyone),
        Err(ApiError::WorldMarkerNotFound(everyone))
    );

    let bad = [
        WorldMarkerParams {
            kind: WORLD_MARKER_CORONA + 1,
            ..world_marker(WORLD_MARKER_CYLINDER, at, None)
        },
        WorldMarkerParams {
            size: 0.0,
            ..world_marker(WORLD_MARKER_CYLINDER, at, None)
        },
        WorldMarkerParams {
            size: f32::NAN,
            ..world_marker(WORLD_MARKER_CYLINDER, at, None)
        },
        WorldMarkerParams {
            color: 0x100_0000,
            ..world_marker(WORLD_MARKER_CYLINDER, at, None)
        },
        world_marker(WORLD_MARKER_CYLINDER, [9000.0, 0.0, 0.0], None),
        world_marker(WORLD_MARKER_CYLINDER, at, Some(9)),
    ];
    for params in bad {
        assert!(s.api().add_world_marker(params).is_err(), "{params:?}");
    }
}

#[test]
fn any_player_crosses_a_world_marker_by_its_shape() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = spawn_pos(&mut s);
    let far = offset(at, 20.0);
    sync_at(&mut s, 1, addr(1), far);
    sync_at(&mut s, 1, addr(2), far);
    let (id, _) = s
        .api()
        .add_world_marker(world_marker(WORLD_MARKER_CYLINDER, at, None))
        .expect("valid");
    assert!(marker_crossings(&mut s).is_empty(), "outside when created");

    sync_at(&mut s, 2, addr(2), offset([at[0], at[1], at[2] + 1.0], 1.5));
    assert_eq!(marker_crossings(&mut s), vec![(1, id.0, true)], "within the tube");
    assert_eq!(s.api().world_marker_players(id), Some(vec![PlayerId(1)]));
    sync_at(&mut s, 3, addr(2), [at[0], at[1], at[2] - 0.5]);
    assert_eq!(marker_crossings(&mut s), vec![(1, id.0, false)], "below the base");
    sync_at(&mut s, 4, addr(2), [at[0], at[1], at[2] + 2.5]);
    assert!(marker_crossings(&mut s).is_empty(), "above the top");

    let (ball, _) = s
        .api()
        .add_world_marker(world_marker(WORLD_MARKER_ARROW, [at[0], at[1], at[2] + 2.5], None))
        .expect("valid");
    assert_eq!(
        marker_crossings(&mut s),
        vec![(1, ball.0, true)],
        "created around the player"
    );
    sync_at(&mut s, 5, addr(2), [at[0] + 1.5, at[1] + 1.5, at[2] + 2.5]);
    assert_eq!(
        marker_crossings(&mut s),
        vec![(1, ball.0, false)],
        "a sphere: the corner is out"
    );

    // Moving it onto a player checks again at once; removing it raises nothing.
    s.api().edit_world_marker(ball, |m| m.pos = far).expect("known");
    assert_eq!(marker_crossings(&mut s), vec![(0, ball.0, true)]);
    s.api().remove_world_marker(ball).expect("known");
    assert!(marker_crossings(&mut s).is_empty(), "no leave");
    assert_eq!(
        s.api().edit_world_marker(ball, |m| m.size = 3.0),
        Err(ApiError::WorldMarkerNotFound(ball))
    );
    assert!(s.api().edit_world_marker(id, |m| m.size = -1.0).is_err());
}

#[test]
fn a_world_marker_of_one_player_is_crossed_by_that_player_only() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let at = spawn_pos(&mut s);
    sync_at(&mut s, 1, addr(1), at);
    sync_at(&mut s, 1, addr(2), at);
    let (id, _) = s
        .api()
        .add_world_marker(world_marker(WORLD_MARKER_CORONA, at, Some(1)))
        .expect("valid");
    assert_eq!(marker_crossings(&mut s), vec![(1, id.0, true)]);
    s.api().kick(PlayerId(1), "bye").expect("known");
    assert!(s.api().world_marker(id).is_none(), "it goes with its player");
}

#[test]
fn a_viewer_is_shown_the_nearest_models_and_coronas_apart() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    sync_at(&mut s, 1, addr(1), at);
    let mut shown = 0;
    for i in 0..14 {
        let (_, sends) = s
            .api()
            .add_world_marker(world_marker(WORLD_MARKER_CYLINDER, offset(at, 10.0 + i as f32), None))
            .expect("valid");
        shown += world_marker_edges(&sends).iter().filter(|e| e.1).count();
    }
    assert_eq!(shown, 12, "the nearest 12 models");
    let (_, sends) = s
        .api()
        .add_world_marker(world_marker(WORLD_MARKER_CORONA, offset(at, 90.0), None))
        .expect("valid");
    assert_eq!(
        world_marker_edges(&sends),
        vec![(addr(1), true)],
        "a corona takes no model slot"
    );
    let (_, sends) = s
        .api()
        .add_world_marker(world_marker(WORLD_MARKER_ARROW, offset(at, 1.0), None))
        .expect("valid");
    let mut edges = world_marker_edges(&sends);
    edges.sort();
    assert_eq!(
        edges,
        vec![(addr(1), false), (addr(1), true)],
        "a nearer one takes the farthest's place"
    );
}

#[test]
fn a_model_turning_into_a_corona_frees_its_slot_before_the_next_model_is_shown() {
    let mut s = session();
    join(&mut s, addr(1));
    let at = spawn_pos(&mut s);
    sync_at(&mut s, 1, addr(1), at);
    let mut ids = Vec::new();
    for i in 0..13 {
        let (id, _) = s
            .api()
            .add_world_marker(world_marker(WORLD_MARKER_CYLINDER, offset(at, 10.0 + i as f32), None))
            .expect("valid");
        ids.push(id);
    }
    let sends = s
        .api()
        .edit_world_marker(ids[0], |m| m.kind = WORLD_MARKER_CORONA)
        .expect("known");
    let shows: Vec<(u32, u8)> = sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::WorldMarker {
                marker_id,
                kind,
                active: true,
                ..
            } => Some((marker_id, kind)),
            _ => None,
        })
        .collect();
    assert_eq!(
        shows,
        vec![(ids[0].0, WORLD_MARKER_CORONA), (ids[12].0, WORLD_MARKER_CYLINDER)],
        "the kind change goes first"
    );
}

fn dialog(kind: u8) -> DialogParams {
    DialogParams {
        kind,
        title: "Title".into(),
        body: "Body".into(),
        items: vec!["a".into(), "b".into()],
        button1: "OK".into(),
        button2: "Cancel".into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn answer(s: &mut Session, event_id: u32, from: SocketAddr, dialog: u32, button: u8, item: u16, text: &[u8]) {
    let mut field = [0u8; DIALOG_INPUT_LEN];
    field[..text.len()].copy_from_slice(text);
    let sends = s.handle(
        Inbound::DialogResponse {
            event_id,
            dialog_id: dialog,
            rev: 0,
            button,
            item,
            text: field,
        },
        from,
    );
    assert!(
        matches!(sends[0].packet, Outbound::ServerAck { .. }),
        "acked whatever it held: the lane must go on"
    );
}

fn table(rows: &[&str]) -> TableParams {
    TableParams {
        title: "Title".into(),
        button1: "OK".into(),
        button2: "Cancel".into(),
        columns: vec![TableColumn {
            title: "Name".into(),
            align: TABLE_ALIGN_LEFT,
        }],
        rows: rows
            .iter()
            .map(|text| {
                vec![TableCell {
                    text: (*text).into(),
                    color: None,
                }]
            })
            .collect(),
    }
}

fn passive_table(rows: &[&str]) -> TableParams {
    TableParams {
        button1: String::new(),
        button2: String::new(),
        ..table(rows)
    }
}

#[allow(clippy::too_many_arguments)]
fn answer_table(s: &mut Session, event_id: u32, dialog: u32, rev: u32, button: u8, item: u16) -> Vec<Send> {
    s.handle(
        Inbound::DialogResponse {
            event_id,
            dialog_id: dialog,
            rev,
            button,
            item,
            text: [0u8; DIALOG_INPUT_LEN],
        },
        addr(1),
    )
}

fn table_rows_sent(sends: &[Send]) -> Vec<(u32, u16, u8)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::DialogTableRows {
                rev,
                first_row,
                row_count,
                ..
            } => Some((rev, first_row, row_count)),
            _ => None,
        })
        .collect()
}

fn table_commit(sends: &[Send]) -> Option<(u32, u16, bool)> {
    sends.iter().find_map(|send| match send.packet {
        Outbound::DialogTable { rev, rows, passive, .. } => Some((rev, rows, passive)),
        _ => None,
    })
}

#[test]
fn a_table_goes_rows_first_and_an_update_sends_only_what_changed() {
    let mut s = session();
    let _ = join(&mut s, addr(1)).token;
    let (id, sends) = s
        .api()
        .show_table_dialog(PlayerId(0), table(&["a", "b", "c"]))
        .expect("valid");
    assert_eq!(table_rows_sent(&sends), vec![(1, 0, 3)]);
    assert_eq!(table_commit(&sends), Some((1, 3, false)));
    assert!(
        matches!(
            sends.last().map(|send| &send.packet),
            Some(Outbound::DialogTable { .. })
        ),
        "the commit comes after its rows"
    );

    let sends = s
        .api()
        .update_table_dialog(PlayerId(0), id, table(&["a", "x", "c"]))
        .expect("open");
    assert_eq!(table_rows_sent(&sends), vec![(2, 1, 1)], "only the changed row");
    assert_eq!(table_commit(&sends), Some((2, 3, false)));

    let sends = s
        .api()
        .update_table_dialog(PlayerId(0), id, table(&["a", "x", "c"]))
        .expect("open");
    assert!(sends.is_empty(), "the same content is no new version");

    let sends = s
        .api()
        .update_table_dialog(PlayerId(0), id, table(&["a"]))
        .expect("open");
    assert!(table_rows_sent(&sends).is_empty(), "a shorter table needs no row");
    assert_eq!(table_commit(&sends), Some((3, 1, false)));
}

#[test]
fn a_table_wider_than_a_packet_splits_at_rows() {
    let long = "x".repeat(MAX_TABLE_CELL_LEN);
    let rows: Vec<&str> = (0..MAX_TABLE_ROWS).map(|_| long.as_str()).collect();
    let mut s = session();
    let _ = join(&mut s, addr(1)).token;
    let (_, sends) = s.api().show_table_dialog(PlayerId(0), table(&rows)).expect("valid");
    let chunks = table_rows_sent(&sends);
    assert!(chunks.len() > 1);
    assert_eq!(
        chunks.iter().map(|&(_, _, count)| usize::from(count)).sum::<usize>(),
        MAX_TABLE_ROWS
    );
    for send in &sends {
        let bytes = send.packet.encode();
        assert_eq!(Outbound::decode(&bytes).as_ref(), Some(&send.packet), "decodes as sent");
    }
}

#[test]
fn the_largest_table_fits_an_idle_queue() {
    let cell = TableCell {
        text: "x".repeat(MAX_TABLE_CELL_LEN),
        color: Some(0x40FF80),
    };
    let params = TableParams {
        columns: vec![
            TableColumn {
                title: "c".into(),
                align: TABLE_ALIGN_LEFT,
            };
            MAX_TABLE_COLUMNS
        ],
        rows: vec![vec![cell; MAX_TABLE_COLUMNS]; MAX_TABLE_ROWS],
        ..table(&[])
    };
    let mut s = session();
    let _ = join(&mut s, addr(1)).token;
    let (_, sends) = s.api().show_table_dialog(PlayerId(0), params).expect("fits");
    assert_eq!(table_rows_sent(&sends).len(), MAX_TABLE_ROWS / 2);
    for send in &sends {
        assert_eq!(Outbound::decode(&send.packet.encode()).as_ref(), Some(&send.packet));
    }
}

#[test]
fn a_table_answer_is_checked_against_its_current_version() {
    let mut s = session();
    join(&mut s, addr(1));
    let (id, _) = s
        .api()
        .show_table_dialog(PlayerId(0), table(&["a", "b", "c"]))
        .expect("valid");
    let _ = s
        .api()
        .update_table_dialog(PlayerId(0), id, table(&["a", "b"]))
        .expect("open");

    answer_table(&mut s, 1, id.0, 1, 0, 0);
    assert!(drain!(s, DialogResponse).is_empty(), "an old version");
    assert!(
        s.api().dialog_is_open(PlayerId(0), id),
        "the table stays for another try"
    );
    answer_table(&mut s, 2, id.0, 2, 0, 2);
    assert!(drain!(s, DialogResponse).is_empty(), "past the rows of this version");
    answer_table(&mut s, 3, id.0, 2, 2, 0);
    assert!(drain!(s, DialogResponse).is_empty(), "no third button");
    answer_table(&mut s, 4, id.0, 2, 0, DIALOG_NO_ITEM);
    assert!(drain!(s, DialogResponse).is_empty(), "rows are there to choose");

    let sends = answer_table(&mut s, 5, id.0, 2, 1, 1);
    let got = drain!(s, DialogResponse);
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].button, got[0].item), (1, Some(1)));
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::DialogHide { dialog_id, .. } if dialog_id == id.0)),
        "an accepted answer closes the table on the client"
    );
    assert!(!s.api().dialog_is_open(PlayerId(0), id));
    assert_eq!(
        s.api().update_table_dialog(PlayerId(0), id, table(&["a"])).err(),
        Some(ApiError::NoOpenDialog(PlayerId(0)))
    );
}

#[test]
fn an_empty_table_is_answered_without_a_row() {
    let mut s = session();
    join(&mut s, addr(1));
    let (id, _) = s.api().show_table_dialog(PlayerId(0), table(&[])).expect("valid");
    answer_table(&mut s, 1, id.0, 1, 0, 0);
    assert!(drain!(s, DialogResponse).is_empty(), "no row to choose");
    answer_table(&mut s, 2, id.0, 1, 0, DIALOG_NO_ITEM);
    let got = drain!(s, DialogResponse);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].item, None);
}

#[test]
fn a_table_answer_takes_no_zero_version_foreign_table_replay_or_flood() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (id, _) = s
        .api()
        .show_table_dialog(PlayerId(0), table(&["a", "b"]))
        .expect("valid");

    answer_table(&mut s, 1, id.0, 0, 0, 0);
    assert!(drain!(s, DialogResponse).is_empty(), "a table has no version 0");

    let sends = s.handle(
        Inbound::DialogResponse {
            event_id: 1,
            dialog_id: id.0,
            rev: 1,
            button: 0,
            item: 0,
            text: [0u8; DIALOG_INPUT_LEN],
        },
        addr(2),
    );
    assert!(drain!(s, DialogResponse).is_empty(), "another player's table");
    assert!(
        !sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::DialogHide { .. }))
    );
    assert!(s.api().dialog_is_open(PlayerId(0), id));

    let sends = answer_table(&mut s, 2, id.0, 1, 0, 0);
    assert_eq!(drain!(s, DialogResponse).len(), 1);
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::DialogHide { .. }))
    );
    let sends = answer_table(&mut s, 3, id.0, 1, 0, 0);
    assert!(drain!(s, DialogResponse).is_empty(), "one answer per show");
    assert!(
        !sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::DialogHide { .. })),
        "a replay closes nothing again"
    );

    let (id, _) = s.api().show_table_dialog(PlayerId(0), table(&["a"])).expect("valid");
    for event_id in 4..204 {
        answer_table(&mut s, event_id, id.0, 9, 0, 0);
    }
    answer_table(&mut s, 204, id.0, 1, 0, 0);
    assert!(drain!(s, DialogResponse).is_empty(), "the flood spent the budget");
}

#[test]
fn another_kind_of_dialog_takes_no_table_version() {
    let mut s = session();
    join(&mut s, addr(1));
    let (list, _) = s.api().show_dialog(PlayerId(0), dialog(DIALOG_LIST)).expect("valid");
    answer_table(&mut s, 1, list.0, 1, 0, 0);
    assert!(drain!(s, DialogResponse).is_empty());
    assert_eq!(
        s.api().update_table_dialog(PlayerId(0), list, table(&["a"])).err(),
        Some(ApiError::NoOpenDialog(PlayerId(0)))
    );
}

#[test]
fn a_passive_table_lives_beside_the_dialog_and_takes_no_answer() {
    let mut s = session();
    join(&mut s, addr(1));
    let (open, _) = s.api().show_dialog(PlayerId(0), dialog(DIALOG_LIST)).expect("valid");
    let (passive, sends) = s
        .api()
        .show_passive_table(PlayerId(0), passive_table(&["a"]))
        .expect("valid");
    assert_eq!(table_commit(&sends), Some((1, 1, true)));
    assert!(s.api().dialog_is_open(PlayerId(0), open), "the waiting dialog stays");

    answer_table(&mut s, 1, passive.0, 1, 0, 0);
    assert!(drain!(s, DialogResponse).is_empty(), "nothing to answer");

    let sends = s
        .api()
        .update_passive_table(PlayerId(0), passive, passive_table(&["b"]))
        .expect("open");
    assert_eq!(table_commit(&sends), Some((2, 1, true)));

    let send = s.api().hide_passive_table(PlayerId(0)).expect("open");
    assert!(matches!(send.packet, Outbound::DialogHide { dialog_id, .. } if dialog_id == passive.0));
    assert!(
        s.api().dialog_is_open(PlayerId(0), open),
        "a hide of the table leaves the dialog"
    );
    assert_eq!(
        s.api().hide_passive_table(PlayerId(0)).err(),
        Some(ApiError::NoOpenDialog(PlayerId(0)))
    );
}

#[test]
fn a_table_is_refused_whole_when_the_queue_has_no_room() {
    let mut s = session();
    let _ = join(&mut s, addr(1)).token;
    let (shown, _) = s
        .api()
        .show_passive_table(PlayerId(0), passive_table(&["a"]))
        .expect("valid");
    for _ in 0..MAX_PENDING_RELIABLE {
        let _ = s.api().show_dialog(PlayerId(0), dialog(DIALOG_MESSAGE)).expect("valid");
    }
    assert_eq!(
        s.api().show_table_dialog(PlayerId(0), table(&["a"])).err(),
        Some(ApiError::ReliableQueueFull)
    );
    assert_eq!(
        s.api()
            .update_passive_table(PlayerId(0), shown, passive_table(&["b"]))
            .err(),
        Some(ApiError::ReliableQueueFull)
    );
    assert_eq!(
        s.api().passive_table_of(PlayerId(0)),
        Some(shown),
        "the shown one stays"
    );
}

#[test]
fn a_table_spec_is_validated() {
    let mut s = session();
    let _ = join(&mut s, addr(1)).token;
    let cell = |text: &str, color| TableCell {
        text: text.into(),
        color,
    };
    let long_cell = "x".repeat(MAX_TABLE_CELL_LEN + 1);
    let long_title = "x".repeat(TABLE_COLUMN_TITLE_LEN);
    let many_rows = vec!["a"; MAX_TABLE_ROWS + 1];
    let column = |title: &str, align| TableColumn {
        title: title.into(),
        align,
    };
    for bad in [
        TableParams {
            columns: vec![],
            ..table(&[])
        },
        TableParams {
            columns: vec![column("c", TABLE_ALIGN_LEFT); MAX_TABLE_COLUMNS + 1],
            ..table(&[])
        },
        TableParams {
            columns: vec![column(&long_title, TABLE_ALIGN_LEFT)],
            ..table(&[])
        },
        TableParams {
            columns: vec![column("a\nb", TABLE_ALIGN_LEFT)],
            ..table(&[])
        },
        TableParams {
            columns: vec![column("c", TABLE_ALIGN_RIGHT + 1)],
            ..table(&[])
        },
        TableParams {
            rows: vec![vec![]],
            ..table(&[])
        },
        TableParams {
            rows: vec![vec![cell("a", None), cell("b", None)]],
            ..table(&[])
        },
        TableParams {
            rows: vec![vec![cell(&long_cell, None)]],
            ..table(&[])
        },
        TableParams {
            rows: vec![vec![cell("a\nb", None)]],
            ..table(&[])
        },
        TableParams {
            rows: vec![vec![cell("a", Some(0x0100_0000))]],
            ..table(&[])
        },
        table(&many_rows),
        TableParams {
            button1: String::new(),
            ..table(&[])
        },
    ] {
        assert!(s.api().show_table_dialog(PlayerId(0), bad).is_err());
    }
    assert!(
        s.api().show_passive_table(PlayerId(0), table(&[])).is_err(),
        "a passive table has no buttons"
    );
    assert_eq!(
        s.api().show_table_dialog(PlayerId(9), table(&[])).err(),
        Some(ApiError::PlayerNotFound(PlayerId(9)))
    );
}

#[test]
fn a_dialog_answer_is_checked_against_the_open_dialog() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (list, _) = s.api().show_dialog(PlayerId(0), dialog(DIALOG_LIST)).expect("valid");

    answer(&mut s, 1, addr(2), list.0, 0, 0, b"");
    assert!(drain!(s, DialogResponse).is_empty(), "another player's dialog");
    answer(&mut s, 1, addr(1), list.0 + 1, 0, 0, b"");
    assert!(drain!(s, DialogResponse).is_empty(), "not the open one");
    answer(&mut s, 2, addr(1), list.0, 2, 0, b"");
    assert!(drain!(s, DialogResponse).is_empty(), "no third button");
    answer(&mut s, 3, addr(1), list.0, 0, 2, b"");
    assert!(drain!(s, DialogResponse).is_empty(), "item past the end");
    answer(&mut s, 4, addr(1), list.0, 0, 1, b"junk");
    assert!(drain!(s, DialogResponse).is_empty(), "a list has no text");
    assert!(
        s.api().dialog_is_open(PlayerId(0), list),
        "a refused answer leaves it open"
    );

    answer(&mut s, 5, addr(1), list.0, 1, 1, b"");
    let got = drain!(s, DialogResponse);
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].button, got[0].item, got[0].text.as_deref()), (1, Some(1), None));
    assert!(!s.api().dialog_is_open(PlayerId(0), list));

    answer(&mut s, 6, addr(1), list.0, 1, 1, b"");
    assert!(drain!(s, DialogResponse).is_empty(), "one answer per show");
}

#[test]
fn a_dialog_answer_text_must_be_utf8() {
    let mut s = session();
    join(&mut s, addr(1));
    let (input, _) = s.api().show_dialog(PlayerId(0), dialog(DIALOG_INPUT)).expect("valid");
    answer(&mut s, 1, addr(1), input.0, 0, DIALOG_NO_ITEM, &[0xFF; 255]);
    assert!(drain!(s, DialogResponse).is_empty());
    assert!(
        s.api().dialog_is_open(PlayerId(0), input),
        "a refused answer leaves it open"
    );
}

#[test]
fn a_dialog_answer_text_is_sanitized_and_bounded() {
    let mut s = session();
    join(&mut s, addr(1));
    let (input, _) = s.api().show_dialog(PlayerId(0), dialog(DIALOG_INPUT)).expect("valid");
    answer(&mut s, 1, addr(1), input.0, 0, 0, b"");
    assert!(drain!(s, DialogResponse).is_empty(), "an input has no item");
    answer(
        &mut s,
        2,
        addr(1),
        input.0,
        0,
        DIALOG_NO_ITEM,
        &[b'x'; DIALOG_INPUT_LEN],
    );
    assert!(drain!(s, DialogResponse).is_empty(), "a field with no NUL");
    answer(&mut s, 3, addr(1), input.0, 0, DIALOG_NO_ITEM, b"  hi\nthere\x1b ");
    let got = drain!(s, DialogResponse);
    assert_eq!(got[0].text.as_deref(), Some("hithere"));
    assert_eq!(got[0].item, None);

    let (message, _) = s.api().show_dialog(PlayerId(0), dialog(DIALOG_MESSAGE)).expect("valid");
    answer(&mut s, 4, addr(1), message.0, 0, 0, b"");
    assert!(drain!(s, DialogResponse).is_empty(), "a message has no item");
    answer(&mut s, 5, addr(1), message.0, 0, DIALOG_NO_ITEM, b"");
    assert_eq!(drain!(s, DialogResponse).len(), 1);
}

#[test]
fn a_replaced_dialog_is_dead_and_answers_are_rate_limited() {
    let mut s = session();
    join(&mut s, addr(1));
    let (first, _) = s.api().show_dialog(PlayerId(0), dialog(DIALOG_MESSAGE)).expect("valid");
    let (second, _) = s.api().show_dialog(PlayerId(0), dialog(DIALOG_MESSAGE)).expect("valid");
    assert_ne!(first, second);
    answer(&mut s, 1, addr(1), first.0, 0, DIALOG_NO_ITEM, b"");
    assert!(drain!(s, DialogResponse).is_empty(), "the replaced show");

    for event_id in 2..=200u32 {
        answer(&mut s, event_id, addr(1), first.0, 0, DIALOG_NO_ITEM, b"");
    }
    answer(&mut s, 201, addr(1), second.0, 0, DIALOG_NO_ITEM, b"");
    assert!(drain!(s, DialogResponse).is_empty(), "the flood spent the budget");

    assert!(s.api().hide_dialog(PlayerId(0)).is_ok());
    assert_eq!(
        s.api().hide_dialog(PlayerId(0)).err(),
        Some(ApiError::NoOpenDialog(PlayerId(0)))
    );
}

fn form_field(name: &str, kind: crate::sdk::FormFieldKind) -> crate::sdk::FormField {
    crate::sdk::FormField {
        name: name.into(),
        label: "Label".into(),
        kind,
    }
}

fn form() -> crate::sdk::FormParams {
    use crate::sdk::FormFieldKind as K;
    crate::sdk::FormParams {
        title: "Form".into(),
        button1: "OK".into(),
        button2: "Cancel".into(),
        fields: vec![
            form_field(
                "nick",
                K::Text {
                    value: "a".into(),
                    max_len: 4,
                },
            ),
            form_field(
                "x",
                K::Number {
                    min: -10.0,
                    max: 10.0,
                    step: 0.0,
                    value: 0.0,
                },
            ),
            form_field(
                "level",
                K::Slider {
                    min: 0.0,
                    max: 10.0,
                    step: 2.0,
                    value: 4.0,
                },
            ),
            form_field("on", K::Checkbox { value: true }),
            form_field(
                "team",
                K::Select {
                    options: vec!["a".into(), "b".into()],
                    value: 1,
                },
            ),
        ],
    }
}

// The answer to `form()`.
fn form_values(nick: &[u8], x: f64, level: f64, on: u8, team: u8) -> Vec<u8> {
    let mut v = vec![FORM_FIELD_TEXT, nick.len() as u8];
    v.extend_from_slice(nick);
    v.push(FORM_FIELD_NUMBER);
    v.extend_from_slice(&x.to_le_bytes());
    v.push(FORM_FIELD_SLIDER);
    v.extend_from_slice(&level.to_le_bytes());
    v.extend_from_slice(&[FORM_FIELD_CHECKBOX, on, FORM_FIELD_SELECT, team]);
    v
}

fn answer_form(s: &mut Session, event_id: u32, dialog: u32, button: u8, count: u8, values: &[u8]) {
    let mut field = [0u8; DIALOG_FORM_VALUES_LEN];
    field[..values.len()].copy_from_slice(values);
    let sends = s.handle(
        Inbound::DialogFormResponse {
            event_id,
            dialog_id: dialog,
            button,
            count,
            values: field,
        },
        addr(1),
    );
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::ServerAck { .. })),
        "an answer is acknowledged, taken or not"
    );
}

#[test]
fn a_form_answer_comes_typed_and_once() {
    use crate::sdk::FormValue;
    let mut s = session();
    join(&mut s, addr(1));
    let (id, _) = s.api().show_form(PlayerId(0), form()).expect("valid");
    let good = form_values(b"bob", 1.5, 6.0, 0, 1);
    answer_form(&mut s, 1, id.0, 0, 5, &good);
    let got = drain!(s, DialogResponse);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].button, 0);
    assert_eq!(
        got[0].values,
        Some(vec![
            ("nick".to_string(), FormValue::Text("bob".into())),
            ("x".to_string(), FormValue::Number(1.5)),
            ("level".to_string(), FormValue::Integer(6)),
            ("on".to_string(), FormValue::Checked(false)),
            ("team".to_string(), FormValue::Choice(1)),
        ])
    );
    assert!(!s.api().dialog_is_open(PlayerId(0), id), "the answer closed it");
    answer_form(&mut s, 2, id.0, 0, 5, &good);
    assert!(drain!(s, DialogResponse).is_empty(), "one answer per show");
}

// What a client sends for a slider of a step whose decimals run past the rounding, and -0 on a free number.
#[test]
fn a_form_takes_a_rounded_fine_step_and_never_gives_minus_zero() {
    use crate::sdk::FormFieldKind as K;
    use crate::sdk::FormValue;
    let mut s = session();
    join(&mut s, addr(1));
    let step = 1.0 / 7000.0;
    let mut params = form();
    params.fields = vec![
        form_field(
            "fine",
            K::Slider {
                min: 0.0,
                max: 1.0,
                step,
                value: 0.0,
            },
        ),
        form_field(
            "free",
            K::Number {
                min: -1.0,
                max: 1.0,
                step: 0.0,
                value: 0.0,
            },
        ),
    ];
    let (id, _) = s.api().show_form(PlayerId(0), params).expect("valid");
    let rounded = 0.000428571_f64; // 3 steps, to 9 decimals
    let mut values = vec![FORM_FIELD_SLIDER];
    values.extend_from_slice(&rounded.to_le_bytes());
    values.push(FORM_FIELD_NUMBER);
    values.extend_from_slice(&(-0.0_f64).to_le_bytes());
    answer_form(&mut s, 1, id.0, 0, 2, &values);
    let got = drain!(s, DialogResponse);
    assert_eq!(got.len(), 1, "an honest answer is taken");
    let values = got[0].values.as_ref().expect("values");
    assert_eq!(values[0].1, FormValue::Number(rounded));
    match values[1].1 {
        FormValue::Number(zero) => assert!(zero == 0.0 && zero.is_sign_positive()),
        ref other => panic!("{other:?}"),
    }
}

#[test]
fn a_form_answer_text_is_sanitized() {
    use crate::sdk::FormValue;
    let mut s = session();
    join(&mut s, addr(1));
    let (id, _) = s.api().show_form(PlayerId(0), form()).expect("valid");
    answer_form(&mut s, 1, id.0, 0, 5, &form_values(b"a\x07b", 0.0, 0.0, 1, 0));
    let got = drain!(s, DialogResponse);
    let values = got[0].values.as_ref().expect("values");
    assert_eq!(values[0].1, FormValue::Text("ab".into()));
}

#[test]
fn a_form_answer_outside_its_fields_is_dropped() {
    let good = form_values(b"bob", 1.5, 6.0, 0, 1);
    let mut extra = good.clone();
    extra.extend_from_slice(&[FORM_FIELD_CHECKBOX, 1]);
    let mut wrong_type = good.clone();
    wrong_type[0] = FORM_FIELD_NUMBER;
    let mut trailing = good.clone();
    trailing.push(1);
    let bad: [(&str, u8, Vec<u8>); 15] = [
        ("a field short", 4, good.clone()),
        ("an extra field", 6, extra),
        ("bytes past the fields", 5, trailing),
        ("a wrong type", 5, wrong_type),
        ("a text past its limit", 5, form_values(b"bobby", 1.5, 6.0, 0, 1)),
        ("a NUL in the text", 5, form_values(b"b\0b", 1.5, 6.0, 0, 1)),
        ("a text not UTF-8", 5, form_values(&[0xFF], 1.5, 6.0, 0, 1)),
        ("a number past the range", 5, form_values(b"bob", 10.5, 6.0, 0, 1)),
        ("NaN", 5, form_values(b"bob", f64::NAN, 6.0, 0, 1)),
        ("an infinity", 5, form_values(b"bob", f64::INFINITY, 6.0, 0, 1)),
        ("a slider past the range", 5, form_values(b"bob", 1.5, 12.0, 0, 1)),
        ("a slider off its step", 5, form_values(b"bob", 1.5, 5.0, 0, 1)),
        ("a checkbox not 0 or 1", 5, form_values(b"bob", 1.5, 6.0, 2, 1)),
        ("a choice past the options", 5, form_values(b"bob", 1.5, 6.0, 0, 2)),
        ("nothing at all", 0, Vec::new()),
    ];
    for (what, count, values) in &bad {
        // A session each, so no case dies of the flood limit instead of its own check.
        let mut s = session();
        join(&mut s, addr(1));
        let (id, _) = s.api().show_form(PlayerId(0), form()).expect("valid");
        answer_form(&mut s, 1, id.0, 0, *count, values);
        assert!(drain!(s, DialogResponse).is_empty(), "{what}");
        assert!(s.api().dialog_is_open(PlayerId(0), id), "{what} leaves the form open");
    }
}

#[test]
fn a_form_takes_only_its_own_answer_and_only_from_its_player() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (id, _) = s.api().show_form(PlayerId(0), form()).expect("valid");
    let good = form_values(b"bob", 1.5, 6.0, 0, 1);

    answer(&mut s, 1, addr(1), id.0, 0, DIALOG_NO_ITEM, b"");
    assert!(drain!(s, DialogResponse).is_empty(), "the plain answer has no values");
    answer_form(&mut s, 2, id.0 + 1, 0, 5, &good);
    assert!(drain!(s, DialogResponse).is_empty(), "not the open one");
    answer_form(&mut s, 3, id.0, 2, 5, &good);
    assert!(drain!(s, DialogResponse).is_empty(), "no third button");
    answer_form(&mut s, 4, id.0, 1, 5, &good);
    assert!(
        drain!(s, DialogResponse).is_empty(),
        "the second button carries no values"
    );
    let mut other = [0u8; DIALOG_FORM_VALUES_LEN];
    other[..good.len()].copy_from_slice(&good);
    s.handle(
        Inbound::DialogFormResponse {
            event_id: 1,
            dialog_id: id.0,
            button: 0,
            count: 5,
            values: other,
        },
        addr(2),
    );
    assert!(drain!(s, DialogResponse).is_empty(), "another player's form");
    assert!(s.api().dialog_is_open(PlayerId(0), id));

    answer_form(&mut s, 5, id.0, 1, 0, &[]);
    let got = drain!(s, DialogResponse);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].button, 1);
    assert_eq!(got[0].values, None);
    assert!(!s.api().dialog_is_open(PlayerId(0), id));
}

#[test]
fn a_form_answer_does_not_fit_another_dialog_and_a_replaced_form_is_dead() {
    let mut s = session();
    join(&mut s, addr(1));
    let good = form_values(b"bob", 1.5, 6.0, 0, 1);

    let (list, _) = s.api().show_dialog(PlayerId(0), dialog(DIALOG_LIST)).expect("valid");
    answer_form(&mut s, 1, list.0, 0, 5, &good);
    assert!(drain!(s, DialogResponse).is_empty(), "a list has no form");
    assert!(s.api().dialog_is_open(PlayerId(0), list));

    let (first, _) = s.api().show_form(PlayerId(0), form()).expect("valid");
    let (second, _) = s.api().show_table_dialog(PlayerId(0), table(&["a"])).expect("valid");
    answer_form(&mut s, 2, first.0, 0, 5, &good);
    assert!(drain!(s, DialogResponse).is_empty(), "the replaced form");
    answer_form(&mut s, 3, second.0, 0, 5, &good);
    assert!(drain!(s, DialogResponse).is_empty(), "the table that replaced it");

    let (hidden, _) = s.api().show_form(PlayerId(0), form()).expect("valid");
    assert!(s.api().hide_dialog(PlayerId(0)).is_ok());
    answer_form(&mut s, 4, hidden.0, 0, 5, &good);
    assert!(drain!(s, DialogResponse).is_empty(), "a hidden form");
}

#[test]
fn form_answers_are_rate_limited() {
    let mut s = session();
    join(&mut s, addr(1));
    let (id, _) = s.api().show_form(PlayerId(0), form()).expect("valid");
    for event_id in 1..=200u32 {
        answer_form(&mut s, event_id, id.0, 0, 0, &[]);
    }
    answer_form(&mut s, 201, id.0, 0, 5, &form_values(b"bob", 1.5, 6.0, 0, 1));
    assert!(drain!(s, DialogResponse).is_empty(), "the flood spent the budget");
}

#[test]
fn a_form_spec_is_validated() {
    use crate::sdk::FormFieldKind as K;
    let mut s = session();
    join(&mut s, addr(1));
    let number = |min: f64, max: f64, step: f64, value: f64| K::Number { min, max, step, value };
    let slider = |min: f64, max: f64, step: f64, value: f64| K::Slider { min, max, step, value };
    let text = |value: &str, max_len: usize| K::Text {
        value: value.into(),
        max_len,
    };
    let select = |options: Vec<String>, value: usize| K::Select { options, value };
    let bad_kinds = [
        number(5.0, 1.0, 0.0, 2.0),
        number(f64::NAN, 1.0, 0.0, 0.0),
        number(0.0, f64::INFINITY, 0.0, 0.0),
        number(0.0, 2e12, 0.0, 0.0),
        number(0.0, 10.0, -1.0, 0.0),
        number(0.0, 10.0, 11.0, 0.0),
        number(0.0, 10.0, 0.0, 11.0),
        number(0.0, 10.0, 0.0, f64::NAN),
        number(0.0, 10.0, 3.0, 2.0),
        number(0.0, 1e12, 1e-6, 0.0),
        number(0.0, 1.0, 1e-7, 0.0),
        slider(0.0, 10.0, 0.0, 0.0),
        text("", 0),
        text("", 256),
        text("toolong", 4),
        text("a\nb", 8),
        select(Vec::new(), 0),
        select(vec!["a".into()], 1),
        select(vec![String::new()], 0),
        select(vec!["a".into(); 33], 0),
        select(vec!["x".repeat(64)], 0),
    ];
    for kind in bad_kinds {
        let mut params = form();
        params.fields = vec![form_field("n", kind.clone())];
        assert!(s.api().show_form(PlayerId(0), params).is_err(), "{kind:?}");
    }

    let mut none = form();
    none.fields.clear();
    let mut too_many = form();
    too_many.fields = (0..17)
        .map(|i| form_field(&format!("f{i}"), K::Checkbox { value: false }))
        .collect();
    let mut same_name = form();
    same_name.fields[1].name = "nick".into();
    let mut no_name = form();
    no_name.fields[0].name = String::new();
    let mut no_label = form();
    no_label.fields[0].label = String::new();
    let mut no_button = form();
    no_button.button1 = String::new();
    let mut answer_too_long = form();
    answer_too_long.fields = (0..5).map(|i| form_field(&format!("f{i}"), text("", 255))).collect();
    let mut body_too_long = form();
    body_too_long.fields = (0..16)
        .map(|i| {
            let options = vec!["x".repeat(63); 32];
            form_field(&format!("f{i}"), select(options, 0))
        })
        .collect();
    for params in [
        none,
        too_many,
        same_name,
        no_name,
        no_label,
        no_button,
        answer_too_long,
        body_too_long,
    ] {
        assert!(s.api().show_form(PlayerId(0), params).is_err());
    }
    assert_eq!(
        s.api().show_form(PlayerId(9), form()).err(),
        Some(ApiError::PlayerNotFound(PlayerId(9)))
    );
    assert!(s.api().show_form(PlayerId(0), form()).is_ok());
}

fn menu_item(name: &str) -> crate::sdk::MenuItem {
    crate::sdk::MenuItem {
        name: name.into(),
        label: name.into(),
        value: String::new(),
        description: String::new(),
        disabled: false,
        submenu: None,
    }
}

// play, locked, cars -> {infernus, more -> {bullet}}
fn menu() -> crate::sdk::MenuParams {
    use crate::sdk::{MenuItem, MenuParams};
    let more = MenuItem {
        submenu: Some(MenuParams {
            title: "More".into(),
            items: vec![menu_item("bullet")],
        }),
        ..menu_item("more")
    };
    let cars = MenuItem {
        submenu: Some(MenuParams {
            title: "Cars".into(),
            items: vec![menu_item("infernus"), more],
        }),
        ..menu_item("cars")
    };
    let locked = MenuItem {
        disabled: true,
        ..menu_item("locked")
    };
    MenuParams {
        title: "Menu".into(),
        items: vec![menu_item("play"), locked, cars],
    }
}

// The level that last came on the screen in `sends`: its id, its selected item and whether it is nested.
fn shown_level(sends: &[Send]) -> Option<(u32, u16, bool)> {
    sends.iter().rev().find_map(|send| match send.packet {
        Outbound::MenuShow {
            menu_id,
            selected,
            nested,
            ..
        } => Some((menu_id, selected, nested)),
        _ => None,
    })
}

fn menu_input(s: &mut Session, event_id: u32, level: u32, action: u8, item: u16) -> Vec<Send> {
    let sends = s.handle(
        Inbound::MenuInput {
            event_id,
            menu_id: level,
            action,
            item,
        },
        addr(1),
    );
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::ServerAck { .. })),
        "an input is acknowledged, taken or not"
    );
    sends
}

// What a client does on receiving a level: a step waits for this.
fn ack_all(s: &mut Session, sends: &[Send]) {
    let ack = sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::MenuShow { event_id, .. } => Some(event_id),
            _ => None,
        })
        .max()
        .expect("a level");
    s.handle(Inbound::ClientAck { ack }, addr(1));
}

fn show_menu_level(s: &mut Session) -> (crate::sdk::MenuId, u32) {
    let (menu, sends) = s.api().show_menu(PlayerId(0), &menu()).expect("valid");
    let (level, selected, nested) = shown_level(&sends).expect("the root");
    assert_eq!((selected, nested), (0, false));
    (menu, level)
}

#[test]
fn a_menu_hover_comes_on_a_change_only_and_a_pick_needs_an_active_item() {
    let mut s = session();
    join(&mut s, addr(1));
    let (menu, level) = show_menu_level(&mut s);
    let event = |kind| MenuEvent {
        player: PlayerId(0),
        menu,
        kind,
    };

    menu_input(&mut s, 1, level, MENU_INPUT_HOVER, 0);
    assert_eq!(drain!(s, Menu), vec![event(MenuEventKind::Hover("play".into()))]);
    menu_input(&mut s, 2, level, MENU_INPUT_HOVER, 0);
    assert!(drain!(s, Menu).is_empty(), "the same item");
    menu_input(&mut s, 3, level, MENU_INPUT_HOVER, 1);
    assert_eq!(
        drain!(s, Menu),
        vec![event(MenuEventKind::Hover("locked".into()))],
        "an inactive item can be read"
    );

    menu_input(&mut s, 4, level, MENU_INPUT_SELECT, 1);
    assert!(drain!(s, Menu).is_empty(), "an inactive item");
    menu_input(&mut s, 5, level, MENU_INPUT_SELECT, 3);
    assert!(drain!(s, Menu).is_empty(), "past the items");
    menu_input(&mut s, 6, level, MENU_INPUT_HOVER, 3);
    assert!(drain!(s, Menu).is_empty(), "a hover past the items");
    menu_input(&mut s, 7, level, 3, 0);
    assert!(drain!(s, Menu).is_empty(), "an action there is not");
    menu_input(&mut s, 8, level + 1, MENU_INPUT_SELECT, 0);
    assert!(drain!(s, Menu).is_empty(), "not the level on the screen");

    menu_input(&mut s, 9, level, MENU_INPUT_SELECT, 0);
    assert_eq!(drain!(s, Menu), vec![event(MenuEventKind::Select("play".into()))]);
    assert!(s.api().menu_is_open(PlayerId(0), menu), "a pick leaves it to the mode");
}

#[test]
fn a_submenu_comes_from_the_server_and_back_returns_to_the_parent_item() {
    let mut s = session();
    join(&mut s, addr(1));
    let (menu, sends) = s.api().show_menu(PlayerId(0), &menu()).expect("valid");
    let (root, _, _) = shown_level(&sends).expect("the root");

    let refused = menu_input(&mut s, 1, root, MENU_INPUT_SELECT, 2);
    assert!(
        shown_level(&refused).is_none(),
        "the level on the screen is not acknowledged"
    );
    ack_all(&mut s, &sends);

    let sends = menu_input(&mut s, 2, root, MENU_INPUT_SELECT, 2);
    let (cars, selected, nested) = shown_level(&sends).expect("the submenu");
    assert_eq!((selected, nested), (0, true));
    ack_all(&mut s, &sends);
    assert!(drain!(s, Menu).is_empty(), "a step is no pick");

    menu_input(&mut s, 3, root, MENU_INPUT_SELECT, 0);
    assert!(drain!(s, Menu).is_empty(), "the level left behind");
    menu_input(&mut s, 4, cars, MENU_INPUT_HOVER, 0);
    assert_eq!(
        drain!(s, Menu)[0].kind,
        MenuEventKind::Hover("infernus".into()),
        "items are the level's own"
    );

    let sends = menu_input(&mut s, 5, cars, MENU_INPUT_SELECT, 1);
    let (more, _, _) = shown_level(&sends).expect("one level further");
    ack_all(&mut s, &sends);
    let sends = menu_input(&mut s, 6, more, MENU_INPUT_BACK, MENU_NO_ITEM);
    let (back_in_cars, selected, nested) = shown_level(&sends).expect("its parent");
    assert_eq!((selected, nested), (1, true));
    assert_ne!(back_in_cars, cars, "a new level: input to the old one matches nothing");
    ack_all(&mut s, &sends);

    menu_input(&mut s, 7, back_in_cars, MENU_INPUT_BACK, 0);
    assert!(s.api().menu_is_open(PlayerId(0), menu), "a step back names no item");
    let sends = menu_input(&mut s, 8, back_in_cars, MENU_INPUT_BACK, MENU_NO_ITEM);
    let (back_in_root, selected, nested) = shown_level(&sends).expect("the root");
    assert_eq!((selected, nested), (2, false));

    // Leaving needs no ack: it sends next to nothing, and a player must always be able to get out.
    let sends = menu_input(&mut s, 9, back_in_root, MENU_INPUT_BACK, MENU_NO_ITEM);
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::MenuHide { menu_id, .. } if menu_id == back_in_root)),
        "the server closes it on the client"
    );
    assert_eq!(
        drain!(s, Menu).last().map(|e| e.kind.clone()),
        Some(MenuEventKind::Close)
    );
    assert!(!s.api().menu_is_open(PlayerId(0), menu));
}

fn offer(duration_ms: u32) -> crate::sdk::OfferParams {
    crate::sdk::OfferParams {
        text: "Duel?".into(),
        duration_ms,
        ..Default::default()
    }
}

fn offer_response(s: &mut Session, event_id: u32, from: SocketAddr, offer_id: u32, accept: u8) {
    let sends = s.handle(
        Inbound::OfferResponse {
            event_id,
            offer_id,
            accept,
        },
        from,
    );
    assert!(
        sends
            .iter()
            .any(|send| matches!(send.packet, Outbound::ServerAck { .. })),
        "an answer is acknowledged, taken or not"
    );
}

#[test]
fn an_offer_takes_one_answer_from_its_player() {
    use crate::sdk::{OfferAnswer, OfferEvent};
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));

    offer_response(&mut s, 1, addr(1), 1, 1);
    assert!(drain!(s, Offer).is_empty(), "no offer at all");

    let (id, send) = s.api().show_offer(PlayerId(0), &offer(5000)).expect("valid");
    assert_eq!(send.to, vec![addr(1)], "to its player alone");
    let Outbound::OfferShow {
        remaining_ms, accept, ..
    } = send.packet
    else {
        panic!("{:?}", send.packet);
    };
    assert_eq!(remaining_ms, 5000);
    assert_eq!(&accept[..7], b"Accept\0", "the stock word");

    offer_response(&mut s, 1, addr(2), id.0, 1);
    assert!(drain!(s, Offer).is_empty(), "another player's offer");
    offer_response(&mut s, 2, addr(1), id.0 + 1, 1);
    assert!(drain!(s, Offer).is_empty(), "an offer that is not open");
    offer_response(&mut s, 3, addr(1), id.0, 2);
    assert!(drain!(s, Offer).is_empty(), "neither yes nor no");
    assert!(s.api().offer_is_open(PlayerId(0), id));

    offer_response(&mut s, 4, addr(1), id.0, 0);
    assert_eq!(
        drain!(s, Offer),
        vec![OfferEvent {
            player: PlayerId(0),
            offer: id,
            answer: OfferAnswer::Decline,
        }]
    );
    assert!(!s.api().offer_is_open(PlayerId(0), id));
    offer_response(&mut s, 5, addr(1), id.0, 1);
    assert!(drain!(s, Offer).is_empty(), "a second answer");
}

#[test]
fn an_ended_offer_waits_its_turn_and_goes_with_its_player() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (first, _) = s.api().show_offer(PlayerId(0), &offer(5000)).expect("valid");
    let (second, _) = s.api().show_offer(PlayerId(1), &offer(5000)).expect("valid");
    s.advance(Duration::from_secs(6));
    s.expire_offers();
    assert!(!s.api().offer_is_open(PlayerId(0), first));
    assert!(
        s.api().offer_is_pending(PlayerId(0), first),
        "its resource has yet to hear"
    );
    assert!(s.api().offer_is_pending(PlayerId(1), second));

    s.closed(addr(1));
    assert!(
        !s.api().offer_is_pending(PlayerId(0), first),
        "a departure ends it without a call"
    );
    let events = drain!(s, Offer);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].player, PlayerId(1));
    assert!(!s.api().offer_is_pending(PlayerId(1), second));
}

#[test]
fn a_second_offer_is_refused_until_the_first_ends() {
    let mut s = session();
    join(&mut s, addr(1));
    let (id, _) = s.api().show_offer(PlayerId(0), &offer(5000)).expect("valid");
    assert_eq!(
        s.api().show_offer(PlayerId(0), &offer(5000)).err(),
        Some(ApiError::OfferBusy(PlayerId(0)))
    );
    assert!(s.api().offer_is_open(PlayerId(0), id), "the first stays");
    offer_response(&mut s, 1, addr(1), id.0, 1);
    assert_eq!(drain!(s, Offer)[0].answer, crate::sdk::OfferAnswer::Accept);
    assert!(s.api().show_offer(PlayerId(0), &offer(5000)).is_ok());
}

#[test]
fn the_servers_clock_ends_an_offer_and_an_answer_after_it_is_dropped() {
    use crate::sdk::OfferAnswer;
    let mut s = session();
    join(&mut s, addr(1));
    let (id, _) = s.api().show_offer(PlayerId(0), &offer(5000)).expect("valid");

    assert!(s.expire_offers().is_empty(), "its time is not up");
    let later = s.now() + Duration::from_millis(5001);
    assert_eq!(
        s.accept_offer_response(addr(1), id.0, 1, later),
        Err(crate::dialogs::OfferResponseError::Expired),
        "the client's clock against the server's"
    );
    assert!(s.api().offer_is_open(PlayerId(0), id), "the tick ends it");

    s.set_now(later);
    let sends = s.expire_offers();
    assert!(
        matches!(sends[0].packet, Outbound::OfferHide { offer_id, .. } if offer_id == id.0),
        "{sends:?}"
    );
    assert_eq!(drain!(s, Offer)[0].answer, OfferAnswer::Timeout);
    s.set_now(later);
    assert!(s.expire_offers().is_empty(), "once");
    assert!(drain!(s, Offer).is_empty());

    offer_response(&mut s, 1, addr(1), id.0, 1);
    assert!(drain!(s, Offer).is_empty(), "an answer after the timeout");
}

#[test]
fn a_hidden_offer_and_a_departed_player_take_no_answer_and_no_timeout() {
    let mut s = session();
    join(&mut s, addr(1));
    let (id, _) = s.api().show_offer(PlayerId(0), &offer(5000)).expect("valid");
    assert!(matches!(
        s.api().hide_offer(PlayerId(0)).expect("open").packet,
        Outbound::OfferHide { offer_id, .. } if offer_id == id.0
    ));
    assert!(s.api().hide_offer_if_open(PlayerId(0), id).is_none());
    assert_eq!(
        s.api().hide_offer(PlayerId(0)).err(),
        Some(ApiError::NoOpenOffer(PlayerId(0)))
    );
    offer_response(&mut s, 1, addr(1), id.0, 1);
    assert!(drain!(s, Offer).is_empty(), "a hidden offer");

    s.api().show_offer(PlayerId(0), &offer(5000)).expect("valid");
    s.closed(addr(1));
    s.advance(Duration::from_secs(10));
    assert!(s.expire_offers().is_empty());
    assert!(drain!(s, Offer).is_empty(), "its player is gone");
}

#[test]
fn an_offer_is_validated_and_its_answers_are_limited() {
    let mut s = session();
    join(&mut s, addr(1));
    for params in [
        offer(999),
        offer(300_001),
        crate::sdk::OfferParams {
            text: String::new(),
            ..offer(5000)
        },
        crate::sdk::OfferParams {
            text: "x".repeat(256),
            ..offer(5000)
        },
        crate::sdk::OfferParams {
            accept: "x".repeat(32),
            ..offer(5000)
        },
    ] {
        assert!(s.api().show_offer(PlayerId(0), &params).is_err(), "{params:?}");
    }
    assert_eq!(
        s.api().show_offer(PlayerId(9), &offer(5000)).err(),
        Some(ApiError::PlayerNotFound(PlayerId(9)))
    );

    // Spent by junk too: a real answer behind a flood has to wait for the budget.
    let (id, _) = s.api().show_offer(PlayerId(0), &offer(5000)).expect("valid");
    for event_id in 1..=20u32 {
        offer_response(&mut s, event_id, addr(1), id.0 + 1, 1);
    }
    offer_response(&mut s, 21, addr(1), id.0, 1);
    assert!(drain!(s, Offer).is_empty(), "over the budget");
    assert!(s.api().offer_is_open(PlayerId(0), id));
}

fn marker(pos: [f32; 3]) -> crate::sdk::MarkerParams {
    crate::sdk::MarkerParams {
        icon: 0,
        color: None,
        text: "Go".into(),
        pos,
        attach: Attach::None,
        viewer: None,
        scope: crate::sdk::WorldScope::default(),
    }
}

fn marker_edges(sends: &[Send]) -> Vec<(SocketAddr, bool)> {
    sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::ObjectiveMarker { active, .. } => Some((send.to[0], active)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_marker_is_filtered_by_scope_not_distance() {
    let mut s = session();
    for n in 1..=2 {
        join(&mut s, addr(n));
    }
    let (id, sends) = s.api().add_marker(marker([3000.0, 3000.0, 0.0])).expect("valid");
    assert_eq!(marker_edges(&sends).len(), 2, "shown at any distance");

    let hidden = s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    assert_eq!(
        marker_edges(&hidden),
        vec![(addr(2), false)],
        "another world does not see it"
    );

    let edit = s.api().set_marker_text(id, "There").expect("known");
    assert_eq!(marker_edges(&edit), vec![(addr(1), true)], "only who sees it");

    let gone = s.api().remove_marker(id).expect("known");
    assert_eq!(marker_edges(&gone), vec![(addr(1), false)]);
    assert_eq!(s.api().remove_marker(id), Err(ApiError::MarkerNotFound(id)));
}

#[test]
fn a_marker_on_a_player_costs_nothing_to_a_viewer_who_has_that_player_streamed() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    join(&mut s, addr(3));
    let at = test_frame().pos;
    sync_pos(&mut s, 1, addr(2), at);
    sync_pos(&mut s, 1, addr(3), [at[0] + 1000.0, at[1], at[2]]);
    s.tick();
    let id = s
        .api()
        .add_marker(crate::sdk::MarkerParams {
            attach: Attach::Player(0),
            ..marker(at)
        })
        .expect("valid");
    s.tick();
    s.advance(Duration::from_millis(1100));
    sync_pos(&mut s, 1, addr(1), [at[0] + 20.0, at[1], at[2]]);
    let sends = s.tick();
    assert_eq!(
        marker_edges(&sends),
        vec![(addr(3), true)],
        "only who has no puppet to read"
    );
    // An edit is no position: it reaches both.
    let edit = s.api().set_marker_text(id.0, "There").expect("known");
    assert!(
        marker_edges(&edit).contains(&(addr(2), true)),
        "{:?}",
        marker_edges(&edit)
    );
}

#[test]
fn a_body_dashing_across_the_line_of_the_nearest_markers_does_not_swap_them() {
    let mut s = session();
    join(&mut s, addr(1));
    sync_pos(&mut s, 1, addr(1), [1.0, 0.0, 3.0]);
    for _ in 0..31 {
        s.api().add_marker(marker([0.0, 1.0, 3.0])).expect("valid");
    }
    s.api().add_marker(marker([100.0, 0.0, 3.0])).expect("valid");
    s.api().add_marker(marker([-100.0, 0.0, 3.0])).expect("valid");
    s.tick();
    // Just across the middle: the one shown stays.
    sync_pos(&mut s, 2, addr(1), [-1.0, 0.0, 3.0]);
    assert!(marker_edges(&s.tick()).is_empty());
    // Clearly nearer: now they swap.
    sync_pos(&mut s, 3, addr(1), [-60.0, 0.0, 3.0]);
    assert_eq!(marker_edges(&s.tick()).len(), 2);
}

#[test]
fn a_marker_for_one_player_or_on_one_goes_with_it() {
    let mut s = session();
    join(&mut s, addr(1));
    for n in 2..=3 {
        join(&mut s, addr(n));
    }
    let (_, sends) = s
        .api()
        .add_marker(crate::sdk::MarkerParams {
            viewer: Some(PlayerId(1)),
            ..marker([0.0; 3])
        })
        .expect("valid");
    assert_eq!(marker_edges(&sends), vec![(addr(2), true)], "its viewer alone");

    let (id, sends) = s
        .api()
        .add_marker(crate::sdk::MarkerParams {
            attach: Attach::Player(0),
            ..marker([0.0; 3])
        })
        .expect("valid");
    let mut edges = marker_edges(&sends);
    edges.sort_by_key(|(to, _)| to.port());
    assert_eq!(edges, vec![(addr(2), true), (addr(3), true)], "not on itself");

    s.closed(addr(1));
    let hides = marker_edges(&s.tick());
    assert_eq!(hides.len(), 2, "its target went: {hides:?}");
    assert!(hides.iter().all(|&(_, active)| !active));
    assert_eq!(s.api().remove_marker(id), Err(ApiError::MarkerNotFound(id)));
}

#[test]
fn a_marker_is_validated() {
    let mut s = session();
    join(&mut s, addr(1));
    assert!(s.api().add_marker(marker([1e30, 0.0, 0.0])).is_err());
    assert!(s.api().add_marker(marker([f32::NAN, 0.0, 0.0])).is_err());
    let bad = |edit: &dyn Fn(&mut crate::sdk::MarkerParams)| {
        let mut params = marker([0.0; 3]);
        edit(&mut params);
        params
    };
    assert!(
        s.api()
            .add_marker(bad(&|m| m.icon = crate::protocol::UI_ICONS.len() as u8))
            .is_err()
    );
    assert!(s.api().add_marker(bad(&|m| m.color = Some(0x0100_0000))).is_err());
    assert!(s.api().add_marker(bad(&|m| m.text = "x".repeat(64))).is_err());
    assert!(s.api().add_marker(bad(&|m| m.attach = Attach::Player(9))).is_err());
    assert!(s.api().add_marker(bad(&|m| m.viewer = Some(PlayerId(9)))).is_err());
    let (id, _) = s
        .api()
        .add_marker(crate::sdk::MarkerParams {
            viewer: Some(PlayerId(0)),
            ..marker([0.0; 3])
        })
        .expect("valid");
    assert!(s.api().set_marker_position(id, [1.0, 2.0, 3.0]).is_ok());
    assert!(s.api().set_marker_position(id, [f32::NAN, 2.0, 3.0]).is_err());
}

#[test]
fn gauges_and_speedometer_fields_are_validated_and_reach_a_newcomer() {
    use crate::sdk::{GaugeParams, HudOwner, HudTarget, SpeedometerParams};
    const OWNER: HudOwner = HudOwner(1);
    let gauge = |value: f64| GaugeParams {
        value,
        ..GaugeParams::default()
    };
    let mut s = session();
    join(&mut s, addr(1));
    let mut api = s.api();
    for value in [-0.01, 1.01, f64::NAN, f64::INFINITY] {
        assert!(
            api.set_gauge(HudTarget::Root, OWNER, 0, &gauge(value)).is_err(),
            "{value}"
        );
        let fuel = SpeedometerParams {
            fuel: Some(value),
            locked: None,
        };
        assert!(api.set_speedometer(HudTarget::Root, OWNER, fuel).is_err(), "{value}");
    }
    assert!(
        api.set_gauge(HudTarget::Root, OWNER, 6, &gauge(0.5)).is_err(),
        "no such slot"
    );
    let no_icon = GaugeParams {
        icon: Some(crate::protocol::UI_ICONS.len() as u8),
        ..gauge(0.5)
    };
    assert!(api.set_gauge(HudTarget::Root, OWNER, 0, &no_icon).is_err());
    assert!(api.set_gauge(HudTarget::Player(9), OWNER, 0, &gauge(0.5)).is_err());

    let sends = api.set_gauge(HudTarget::Root, OWNER, 2, &gauge(0.5)).expect("valid");
    assert!(matches!(
        sends[0].packet,
        Outbound::HudGauge {
            slot: 2,
            value: 500,
            icon: crate::protocol::UI_ICON_NONE,
            ..
        }
    ));
    api.set_speedometer(
        HudTarget::Root,
        OWNER,
        SpeedometerParams {
            fuel: Some(1.0),
            locked: Some(true),
        },
    )
    .expect("valid");

    let joined = s.client_hello(
        &crate::session::Hello {
            version: crate::protocol::PROTOCOL_VERSION,
            name: crate::test_support::name_field(&"n".repeat(crate::protocol::MAX_NAME_CHARS)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert!(
        joined
            .iter()
            .any(|send| send.to == vec![addr(2)] && matches!(send.packet, Outbound::HudGauge { slot: 2, .. })),
        "the newcomer gets the set"
    );
    assert!(joined.iter().any(|send| send.to == vec![addr(2)]
        && matches!(
            send.packet,
            Outbound::HudSpeedometer {
                fuel: 1000,
                lock: 2,
                ..
            }
        )));
}

#[test]
fn a_menu_takes_input_only_while_open_and_only_from_its_player() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));

    menu_input(&mut s, 1, 1, MENU_INPUT_SELECT, 0);
    assert!(drain!(s, Menu).is_empty(), "no menu at all");

    let (_, level) = show_menu_level(&mut s);
    s.handle(
        Inbound::MenuInput {
            event_id: 1,
            menu_id: level,
            action: MENU_INPUT_SELECT,
            item: 0,
        },
        addr(2),
    );
    assert!(drain!(s, Menu).is_empty(), "another player's menu");

    let (second, new_level) = show_menu_level(&mut s);
    menu_input(&mut s, 2, level, MENU_INPUT_SELECT, 0);
    assert!(drain!(s, Menu).is_empty(), "the replaced menu");

    assert!(s.api().hide_menu_if_open(PlayerId(0), second).is_some());
    assert!(s.api().hide_menu_if_open(PlayerId(0), second).is_none());
    assert_eq!(
        s.api().hide_menu(PlayerId(0)).err(),
        Some(ApiError::NoOpenMenu(PlayerId(0)))
    );
    menu_input(&mut s, 3, new_level, MENU_INPUT_SELECT, 0);
    assert!(drain!(s, Menu).is_empty(), "a hidden menu");
}

#[test]
fn menu_floods_are_limited_by_kind() {
    let mut s = session();
    join(&mut s, addr(1));
    let (_, level) = show_menu_level(&mut s);
    for event_id in 1..=200u32 {
        menu_input(&mut s, event_id, level, MENU_INPUT_HOVER, (event_id % 2) as u16);
    }
    let moves = drain!(s, Menu).len();
    assert!((20..=25).contains(&moves), "{moves} moves got through");

    menu_input(&mut s, 201, level, MENU_INPUT_SELECT, 0);
    assert_eq!(drain!(s, Menu).len(), 1, "a pick has its own budget");
    for event_id in 202..=400u32 {
        menu_input(&mut s, event_id, level, MENU_INPUT_SELECT, 0);
    }
    let picks = drain!(s, Menu).len();
    assert!((9..=14).contains(&picks), "{picks} picks got through");
}

#[test]
fn a_full_menu_level_fits_its_packets_and_a_client_not_acking_gets_no_second_level() {
    use crate::sdk::{MenuItem, MenuParams};
    let mut s = session();
    join(&mut s, addr(1));
    let full = |prefix: &str| -> Vec<MenuItem> {
        (0..256)
            .map(|i| MenuItem {
                label: "l".repeat(63),
                value: "v".repeat(31),
                description: "d".repeat(127),
                ..menu_item(&format!("{prefix}{i}"))
            })
            .collect()
    };
    let mut items = full("a");
    items[0].submenu = Some(MenuParams {
        title: "Sub".into(),
        items: full("b"),
    });
    let params = MenuParams {
        title: "Big".into(),
        items,
    };
    let (_, sends) = s.api().show_menu(PlayerId(0), &params).expect("valid");
    let mut seen = 0;
    for send in &sends {
        let decoded = Outbound::decode(&send.packet.encode()).expect("a packet the codec reads");
        if let Outbound::MenuItems { item_count, .. } = decoded {
            seen += usize::from(item_count);
        }
    }
    assert_eq!(seen, 256);
    let (root, _, _) = shown_level(&sends).expect("the root");

    for event_id in 1..=5u32 {
        let refused = menu_input(&mut s, event_id, root, MENU_INPUT_SELECT, 0);
        assert_eq!(
            refused.len(),
            1,
            "only the ack: no level goes out over an unacknowledged one"
        );
    }
    ack_all(&mut s, &sends);
    let sends = menu_input(&mut s, 6, root, MENU_INPUT_SELECT, 0);
    let (sub, _, _) = shown_level(&sends).expect("the ack lets the step through");
    let refused = menu_input(&mut s, 7, sub, MENU_INPUT_BACK, MENU_NO_ITEM);
    assert_eq!(refused.len(), 1, "a step back waits the same");
}

#[test]
fn a_menu_spec_is_validated() {
    use crate::sdk::{MenuItem, MenuParams};
    let mut s = session();
    join(&mut s, addr(1));
    let of = |items: Vec<MenuItem>| MenuParams {
        title: "t".into(),
        items,
    };
    let nest = |levels: usize| {
        let mut params = of(vec![menu_item("deep")]);
        for i in 0..levels {
            params = of(vec![MenuItem {
                submenu: Some(params),
                ..menu_item(&format!("n{i}"))
            }]);
        }
        params
    };
    let bad_item = |change: fn(&mut MenuItem)| {
        let mut item = menu_item("a");
        change(&mut item);
        of(vec![item])
    };
    let many = |count: usize| of((0..count).map(|i| menu_item(&format!("i{i}"))).collect());
    let mut two_line_title = many(1);
    two_line_title.title = "two\nlines".into();
    let bad = [
        of(Vec::new()),
        many(257),
        two_line_title,
        of(vec![menu_item("same"), menu_item("same")]),
        nest(4),
        bad_item(|i| i.name = String::new()),
        bad_item(|i| i.name = "x".repeat(64)),
        bad_item(|i| i.label = String::new()),
        bad_item(|i| i.label = "x".repeat(64)),
        bad_item(|i| i.label = "a\nb".into()),
        bad_item(|i| i.value = "x".repeat(32)),
        bad_item(|i| i.description = "x".repeat(128)),
        bad_item(|i| {
            i.submenu = Some(MenuParams {
                title: String::new(),
                items: Vec::new(),
            });
        }),
    ];
    for params in &bad {
        assert!(s.api().show_menu(PlayerId(0), params).is_err(), "{params:?}");
    }
    let wide = |prefix: &str| MenuItem {
        submenu: Some(of((0..256).map(|i| menu_item(&format!("{prefix}{i}"))).collect())),
        ..menu_item(prefix)
    };
    let too_big = of(["a", "b", "c", "d", "e"].map(wide).to_vec());
    assert_eq!(
        s.api().show_menu(PlayerId(0), &too_big).err(),
        Some(ApiError::InvalidMenu("a menu holds up to 1024 items"))
    );
    assert!(s.api().show_menu(PlayerId(0), &nest(3)).is_ok());
    assert_eq!(
        s.api().show_menu(PlayerId(9), &menu()).err(),
        Some(ApiError::PlayerNotFound(PlayerId(9)))
    );
}

#[test]
fn a_dialog_spec_is_validated() {
    let mut s = session();
    join(&mut s, addr(1));
    for bad in [
        DialogParams {
            kind: 3,
            ..dialog(DIALOG_MESSAGE)
        },
        DialogParams {
            button1: String::new(),
            ..dialog(DIALOG_MESSAGE)
        },
        DialogParams {
            title: "a\nb".into(),
            ..dialog(DIALOG_MESSAGE)
        },
        DialogParams {
            title: "x".repeat(64),
            ..dialog(DIALOG_MESSAGE)
        },
        DialogParams {
            button2: "x".repeat(32),
            ..dialog(DIALOG_MESSAGE)
        },
        DialogParams {
            body: "x".repeat(1024),
            ..dialog(DIALOG_MESSAGE)
        },
        DialogParams {
            items: Vec::new(),
            ..dialog(DIALOG_LIST)
        },
        DialogParams {
            items: vec!["a\nb".into()],
            ..dialog(DIALOG_LIST)
        },
        DialogParams {
            items: vec!["a".into(); 65],
            ..dialog(DIALOG_LIST)
        },
    ] {
        assert!(s.api().show_dialog(PlayerId(0), bad).is_err());
    }
    assert_eq!(
        s.api().show_dialog(PlayerId(9), dialog(DIALOG_MESSAGE)).err(),
        Some(ApiError::PlayerNotFound(PlayerId(9)))
    );
}

#[test]
fn a_sea_level_reaches_the_players_of_its_scope_and_goes_with_them() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    let (id, sends) = s.api().set_sea_level(sea(15.0, 0)).expect("valid");
    assert_eq!(sea_levels(&sends), vec![(addr(1), Some(15.0))], "only its scope");
    assert_eq!(s.api().sea_level(WorldScope::default()), Some(15.0));
    let left = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(sea_levels(&left), vec![(addr(1), None)], "the game's own sea elsewhere");
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(sea_levels(&back), vec![(addr(1), Some(15.0))]);
    let reset = s.api().reset_sea_level(id).expect("known");
    assert_eq!(sea_levels(&reset), vec![(addr(1), None)]);
    assert_eq!(s.api().reset_sea_level(id), Err(ApiError::SeaLevelNotFound(id)));
}

#[test]
fn a_player_joining_later_gets_the_sea_level_of_its_scope() {
    let mut s = session();
    s.api().set_sea_level(sea(-20.0, 0)).expect("valid");
    let mut sends = s.client_hello(&crate::test_support::hello_of(nm_at(addr(1))), addr(1));
    let sp = s.api().spawn_point();
    s.api()
        .spawn_player(PlayerId(0), sp, skin_for(0), variant_for(0))
        .expect("arm connect spawn");
    sends.extend(s.handle(Inbound::RequestSpawn, addr(1)));
    assert_eq!(sea_levels(&sends), vec![(addr(1), Some(-20.0))]);
}

#[test]
fn the_latest_sea_level_of_a_scope_wins_and_resetting_it_brings_back_the_one_before() {
    let mut s = session();
    join(&mut s, addr(1));
    let (first, _) = s.api().set_sea_level(sea(10.0, 0)).expect("valid");
    let (second, sends) = s.api().set_sea_level(sea(30.0, 0)).expect("valid");
    assert_eq!(sea_levels(&sends), vec![(addr(1), Some(30.0))]);
    let sends = s.api().reset_sea_level(second).expect("known");
    assert_eq!(sea_levels(&sends), vec![(addr(1), Some(10.0))]);
    let (_, sends) = s.api().set_sea_level(sea(5.0, 7)).expect("valid");
    assert!(sea_levels(&sends).is_empty(), "another scope");
    let sends = s.api().reset_sea_level(first).expect("known");
    assert_eq!(sea_levels(&sends), vec![(addr(1), None)]);
}

#[test]
fn every_sea_level_sent_has_an_event_id_of_its_own() {
    let mut s = session();
    join(&mut s, addr(1));
    // Two changes in one step: the client confirms a level by its event id.
    let (_, first) = s.api().set_sea_level(sea(10.0, 0)).expect("valid");
    let (_, second) = s.api().set_sea_level(sea(20.0, 0)).expect("valid");
    let id = |sends: &[Send]| {
        sends
            .iter()
            .find_map(|x| match x.packet {
                Outbound::WaterLevel { event_id, .. } => Some(event_id),
                _ => None,
            })
            .expect("sent")
    };
    assert_ne!(id(&first), id(&second));
}

#[test]
fn a_client_that_does_not_confirm_its_sea_levels_gets_no_more_past_a_bound() {
    let mut s = session();
    join(&mut s, addr(1));
    let mut sent = Vec::new();
    for i in 0..40 {
        let (_, sends) = s.api().set_sea_level(sea((i % 2) as f32, 0)).expect("valid");
        sent.extend(sends.iter().filter_map(|x| match x.packet {
            Outbound::WaterLevel { event_id, .. } => Some(event_id),
            _ => None,
        }));
    }
    assert_eq!(sent.len(), 32, "the rest wait for its word");
    s.api().set_sea_level(sea(7.0, 0)).expect("valid");
    // It applied the last one it got, right after its ack: once frames from under the earlier ones can no longer come,
    // the level the scope has now follows on its own.
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    let last = *sent.last().expect("sent");
    s.handle(
        Inbound::WaterApplied {
            event_id: 1,
            level_event: last,
        },
        addr(1),
    );
    assert!(
        sea_levels(&s.tick()).is_empty(),
        "a frame from under an earlier level may still come"
    );
    s.advance(Duration::from_secs(1));
    assert_eq!(sea_levels(&s.tick()), vec![(addr(1), Some(7.0))]);
}

#[test]
fn a_sea_level_out_of_range_is_refused() {
    let mut s = session();
    for level in [f32::NAN, f32::INFINITY, -100.5, 900.5] {
        assert!(
            matches!(s.api().set_sea_level(sea(level, 0)), Err(ApiError::InvalidPrimitive(_))),
            "{level}"
        );
    }
    assert!(s.api().set_sea_level(sea(-100.0, 0)).is_ok());
    assert!(s.api().set_sea_level(sea(900.0, 0)).is_ok());
}

#[test]
fn sea_levels_are_bounded() {
    let mut s = session();
    for _ in 0..crate::world_elements::MAX_SEA_LEVELS {
        s.api().set_sea_level(sea(1.0, 0)).expect("room");
    }
    assert_eq!(s.api().set_sea_level(sea(1.0, 0)), Err(ApiError::TooManySeaLevels));
}

// The `TrafficLights` in `sends`: recipient, lights and phase.
fn lights_sent(sends: &[Send]) -> Vec<(SocketAddr, TrafficLights, u16)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::TrafficLights { lights, phase_ms, .. } => Some((s.to[0], lights, phase_ms)),
            _ => None,
        })
        .collect()
}

// The `TrafficLights` a player who joins from `a` is sent.
fn lights_told_on_joining(s: &mut Session, a: SocketAddr) -> Vec<(SocketAddr, TrafficLights, u16)> {
    let mut sends = s.client_hello(&crate::test_support::hello_of(nm_at(a)), a);
    s.seal_reliable();
    let id = sends
        .iter()
        .find_map(|send| match send.packet {
            Outbound::ServerHello { id, .. } => Some(PlayerId(id)),
            _ => None,
        })
        .expect("admitted");
    let at = s.api().spawn_point();
    let slot = id.0 as usize;
    let spawn = s.api().spawn_player(id, at, skin_for(slot), variant_for(slot));
    spawn.expect("arm the spawn");
    sends.extend(s.handle(Inbound::RequestSpawn, a));
    sends.extend(s.tick());
    s.seal_reliable();
    lights_sent(&sends)
}

#[test]
fn a_joining_player_is_told_where_the_traffic_light_cycle_is() {
    let mut s = session();
    let first = lights_told_on_joining(&mut s, addr(1));
    assert_eq!(first.len(), 1);
    assert_eq!((first[0].0, first[0].1), (addr(1), TrafficLights::Cycle));
    s.advance(Duration::from_secs(5));
    let second = lights_told_on_joining(&mut s, addr(2));
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].2, first[0].2 + 5_000, "where the cycle is by then");
}

#[test]
fn traffic_lights_reach_their_scope_and_go_with_it() {
    let red = TrafficLightsSetting::Fixed {
        north_south: TrafficLight::Red,
        east_west: TrafficLight::Red,
    };
    let fixed = TrafficLights::Fixed {
        north_south: TrafficLight::Red,
        east_west: TrafficLight::Red,
        pedestrians: PedestrianLight::Walk,
    };
    let told = |sends: &[Send]| {
        lights_sent(sends)
            .into_iter()
            .map(|(to, l, _)| (to, l))
            .collect::<Vec<_>>()
    };
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    s.api().set_virtual_world(PlayerId(1), 7).expect("known");
    let (id, sends) = s.api().set_traffic_lights(red, WorldScope::default()).expect("room");
    assert_eq!(told(&sends), vec![(addr(1), fixed)], "only its scope");
    let left = s.api().set_virtual_world(PlayerId(0), 7).expect("known");
    assert_eq!(told(&left), vec![(addr(1), TrafficLights::Cycle)]);
    let back = s.api().set_virtual_world(PlayerId(0), 0).expect("known");
    assert_eq!(told(&back), vec![(addr(1), fixed)]);
    let sends = s.api().reset_traffic_lights(id).expect("known");
    assert_eq!(told(&sends), vec![(addr(1), TrafficLights::Cycle)]);
    assert_eq!(
        s.api().reset_traffic_lights(id),
        Err(ApiError::TrafficLightsNotFound(id))
    );
}

#[test]
fn traffic_lights_are_refused_past_their_number() {
    let mut s = session();
    let set = |s: &mut Session, virtual_world| {
        let scope = WorldScope {
            virtual_world,
            ..WorldScope::default()
        };
        s.api().set_traffic_lights(TrafficLightsSetting::Stopped, scope)
    };
    for i in 0..crate::world_elements::MAX_TRAFFIC_LIGHTS as u32 {
        set(&mut s, i).expect("room");
    }
    assert_eq!(set(&mut s, 9999).err(), Some(ApiError::TooManyTrafficLights));
}
