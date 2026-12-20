//! Models of resource runs (ADR 0074): their numbers, their announcement after the manifest, and objects of them.

use std::sync::Arc;

use super::*;
use crate::client_files::ClientResource;
use crate::protocol::{
    MAX_CLIENT_FILES, MAX_RESOURCE_MODELS, MAX_RUNNING_CLIENT_FILES, MAX_RUNNING_CLIENT_RESOURCES,
    RESOURCE_MODEL_ENTRY_LEN, RESOURCE_MODEL_NUMBERS, RESOURCE_MODELS_PER_PACKET,
};
use crate::resource_models::images::test_image;
use crate::resource_models::{CompiledModel, DeclaredModel};
use crate::sdk::{ObjectParams, WorldScope};
use crate::test_support::{addr, connect, join, session};
use crate::vehicle_tuning::ModelTuning;

// The first number resource models take.
const FIRST: u16 = RESOURCE_MODEL_NUMBERS[0].0;

fn run(name: &str, generation: u32, models: usize) -> Arc<ClientResource> {
    let files = vec![("index.html".to_string(), b"<html></html>".to_vec())];
    let models = (0..models)
        .map(|i| {
            let compiled = CompiledModel {
                bytes: vec![i as u8; 16],
                reach: 3.0,
                tuning: None,
                breakable: false,
                timed_or_moving: false,
                timed: false,
                material_names: Vec::new(),
                images: Vec::new(),
            };
            DeclaredModel {
                name: format!("m{i}"),
                base: 3095,
                replaces: None,
                chosen: false,
                compiled,
            }
        })
        .collect();
    Arc::new(ClientResource::with_models(name, generation, files, models, Vec::new(), Vec::new()).unwrap())
}

// Every number resource models take, in order.
fn numbers() -> Vec<u16> {
    RESOURCE_MODEL_NUMBERS
        .iter()
        .flat_map(|&(first, last)| first..=last)
        .collect()
}

fn object(model: u16, scale: f32) -> ObjectParams {
    ObjectParams {
        model,
        pos: [0.0, 0.0, 10.0],
        rot: [0.0; 3],
        stream_distance: 100.0,
        parent: None,
        viewer: None,
        scope: WorldScope::default(),
        scale,
        collision: true,
    }
}

// (number, base, file) of each model.
type Entries = Vec<(u16, u16, u16)>;

// Where each ResourceModels stands among `sends`, with its total, first and entries.
fn models_sent(sends: &[crate::send::Send]) -> Vec<(usize, u16, u16, Entries)> {
    sends
        .iter()
        .enumerate()
        .filter_map(|(at, x)| match &x.packet {
            Outbound::ResourceModels {
                total,
                first,
                count,
                entries,
                ..
            } => Some((
                at,
                *total,
                *first,
                entries
                    .chunks(RESOURCE_MODEL_ENTRY_LEN)
                    .take(usize::from(*count))
                    .map(|e| {
                        (
                            u16::from_le_bytes([e[0], e[1]]),
                            u16::from_le_bytes([e[2], e[3]]),
                            u16::from_le_bytes([e[4], e[5]]),
                        )
                    })
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_run_s_models_take_numbers_and_follow_its_manifest_now_and_for_a_newcomer() {
    let mut s = session();
    connect(&mut s, addr(1));
    let sends = s.api().add_client_resource(run("props", 1, 2)).unwrap();
    let sent = models_sent(&sends);
    let manifest_at = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::ResourceFiles { .. }))
        .unwrap();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].0 > manifest_at, "the models come after the manifest");
    assert_eq!((sent[0].1, sent[0].2), (2, 0));
    // index.html is file 0; the model files follow it.
    assert_eq!(sent[0].3, vec![(FIRST, 3095, 1), (FIRST + 1, 3095, 2)]);
    assert_eq!(s.api().resource_model("props", "m1"), Some(FIRST + 1));
    assert_eq!(s.api().resource_model("props", "m9"), None);

    let newcomer = s.client_hello(
        &crate::session::Hello {
            version: crate::protocol::PROTOCOL_VERSION,
            name: crate::test_support::nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert_eq!(models_sent(&newcomer).len(), 1);
}

#[test]
fn an_object_of_a_resource_model_keeps_its_size_and_goes_with_the_model() {
    let mut s = session();
    connect(&mut s, addr(1));
    s.api().add_client_resource(run("props", 1, 1)).unwrap();
    let model = FIRST;
    assert!(
        s.api().add_object(object(model, 2.0)).is_err(),
        "a resource model is not scaled"
    );
    let (id, _) = s.api().add_object(object(model, 1.0)).unwrap();
    let (other, _) = s.api().add_object(object(1225, 1.0)).unwrap();

    let sends = s.api().remove_client_resource("props");
    assert!(!s.api().object_exists(id));
    assert!(s.api().object_exists(other));
    assert!(
        sends
            .iter()
            .any(|x| matches!(x.packet, Outbound::ResourceRemove { .. }))
    );
    assert!(s.api().add_object(object(model, 1.0)).is_err());
    assert_eq!(s.api().resource_model("props", "m0"), None);
}

#[test]
fn a_run_of_many_models_goes_in_parts_over_the_ranges_of_numbers() {
    let mut s = session();
    connect(&mut s, addr(1));
    let count = RESOURCE_MODELS_PER_PACKET + 2;
    let sends = s.api().add_client_resource(run("props", 1, count)).unwrap();
    let sent = models_sent(&sends);
    let parts: Vec<_> = sent
        .iter()
        .map(|(_, total, first, e)| (*total, *first, e.len()))
        .collect();
    let per = RESOURCE_MODELS_PER_PACKET as u16;
    assert_eq!(parts, vec![(per + 2, 0, RESOURCE_MODELS_PER_PACKET), (per + 2, per, 2)]);
    let taken: Vec<u16> = sent.iter().flat_map(|(_, _, _, e)| e.iter().map(|m| m.0)).collect();
    assert_eq!(taken, numbers()[..count]);
    assert!(
        taken.windows(2).any(|w| w[1] != w[0] + 1),
        "the numbers go on in the next range"
    );
}

#[test]
fn the_numbers_run_out_and_come_back_with_a_stopped_run() {
    let mut s = session();
    let all = numbers().len();
    let mut left = all;
    let mut i = 0;
    while left > 0 {
        let models = left.min(MAX_RESOURCE_MODELS);
        s.api()
            .add_client_resource(run(&format!("r{i}"), i as u32 + 1, models))
            .unwrap();
        left -= models;
        i += 1;
    }
    assert!(s.api().add_client_resource(run("late", 99, 1)).is_err());
    assert_eq!(s.api().resource_model("late", "m0"), None);
    s.api().remove_client_resource("r0");
    s.api().add_client_resource(run("late", 99, 1)).unwrap();
    assert_eq!(s.api().resource_model("late", "m0"), Some(FIRST));
    assert_eq!(s.api().resource_model("r1", "m0"), Some(numbers()[MAX_RESOURCE_MODELS]));
}

#[test]
fn a_new_run_of_the_same_name_retires_the_old_one_first() {
    let mut s = session();
    connect(&mut s, addr(1));
    s.api().add_client_resource(run("props", 1, 1)).unwrap();
    let (id, _) = s.api().add_object(object(FIRST, 1.0)).unwrap();
    let sends = s.api().add_client_resource(run("props", 2, 1)).unwrap();
    assert!(!s.api().object_exists(id), "the old run's object goes with it");
    let removed = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::ResourceRemove { generation: 1, .. }))
        .expect("the old run is withdrawn");
    let announced = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::ResourceModels { generation: 2, .. }))
        .expect("the new run is announced");
    assert!(removed < announced);
}

#[test]
fn a_new_run_of_the_same_resource_takes_its_numbers_again() {
    let mut s = session();
    s.api().add_client_resource(run("props", 1, 2)).unwrap();
    s.api().add_client_resource(run("props", 2, 2)).unwrap();
    assert_eq!(s.api().resource_model("props", "m1"), Some(FIRST + 1));
}

#[test]
fn the_client_files_of_the_running_resources_stay_within_the_server_s_limit() {
    let full = |name: &str, generation: u32| {
        let files = (0..MAX_CLIENT_FILES).map(|i| (format!("f{i}.js"), vec![1])).collect();
        Arc::new(ClientResource::from_files(name, generation, files).unwrap())
    };
    let runs = MAX_RUNNING_CLIENT_FILES / MAX_CLIENT_FILES;
    let mut s = session();
    for i in 0..runs {
        s.api()
            .add_client_resource(full(&format!("r{i}"), i as u32 + 1))
            .unwrap();
    }
    let err = s.api().add_client_resource(run("late", 99, 0)).unwrap_err();
    assert!(format!("{err:?}").contains("client file limit"), "{err:?}");
    // A new run of the same name counts once.
    s.api().add_client_resource(full("r0", 100)).unwrap();
    s.api().remove_client_resource("r0");
    s.api().add_client_resource(run("late", 101, 0)).unwrap();
}

#[test]
fn the_server_runs_no_more_resources_with_client_files_than_a_client_holds() {
    let mut s = session();
    for i in 0..MAX_RUNNING_CLIENT_RESOURCES {
        s.api()
            .add_client_resource(run(&format!("r{i}"), i as u32 + 1, 0))
            .unwrap();
    }
    let err = s.api().add_client_resource(run("late", 99, 0)).unwrap_err();
    assert!(format!("{err:?}").contains("as a client holds"), "{err:?}");
    // A new run of the same name counts once.
    s.api().add_client_resource(run("r0", 100, 0)).unwrap();
    s.api().remove_client_resource("r0");
    s.api().add_client_resource(run("late", 101, 0)).unwrap();
}

fn vehicle_run(name: &str, base: u16) -> Arc<ClientResource> {
    tuned_vehicle_run(name, base, ModelTuning::default())
}

fn tuned_vehicle_run(name: &str, base: u16, tuning: ModelTuning) -> Arc<ClientResource> {
    let compiled = CompiledModel {
        bytes: vec![1; 16],
        reach: 3.0,
        tuning: Some(tuning),
        breakable: false,
        timed_or_moving: false,
        timed: false,
        material_names: Vec::new(),
        images: Vec::new(),
    };
    let models = vec![DeclaredModel {
        name: "car".to_string(),
        base,
        replaces: None,
        chosen: false,
        compiled,
    }];
    Arc::new(ClientResource::with_models(name, 1, Vec::new(), models, Vec::new(), Vec::new()).unwrap())
}

fn vehicle_spec(model: u16, pos: [f32; 3]) -> crate::sdk::VehicleSpec {
    crate::sdk::VehicleSpec {
        model,
        pos,
        heading: 0.0,
        colors: [3, 1],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    }
}

#[test]
fn a_resource_vehicle_model_has_its_manifest_name_and_the_kind_and_seats_of_its_base() {
    use crate::sdk::{FindError, FindTarget, VehicleKind};
    let mut s = session();
    s.api().add_client_resource(vehicle_run("cars", 522)).unwrap();
    let info = s.api().vehicle_model_info(FIRST).expect("a vehicle model");
    assert_eq!(
        (info.name.as_str(), info.kind, info.seats),
        ("car", VehicleKind::Bike, 2)
    );
    assert_eq!(s.api().find_vehicle_model("CAR"), Ok(FIRST));
    assert_eq!(s.api().find_vehicle_model(&FIRST.to_string()), Ok(FIRST));

    s.api().add_client_resource(vehicle_run("more", 451)).unwrap();
    let second = s.api().resource_model("more", "car").expect("numbered");
    assert_eq!(
        s.api().find_vehicle_model("car"),
        Err(FindError::Ambiguous {
            target: FindTarget::VehicleModel,
            text: "car".into(),
            matches: vec![(u32::from(FIRST), "car".into()), (u32::from(second), "car".into())],
        }),
        "two resources' models of the same name"
    );

    s.api().remove_client_resource("cars");
    assert_eq!(s.api().vehicle_model_info(FIRST), None, "gone with its resource");
    assert_eq!(s.api().find_vehicle_model("car"), Ok(second));
    assert_eq!(
        s.api().find_vehicle_model(&FIRST.to_string()),
        Err(FindError::NoSuchNumber(FindTarget::VehicleModel, FIRST.to_string()))
    );
}

#[test]
fn a_resource_vehicle_shows_its_number_plays_as_its_base_and_goes_with_its_model() {
    let mut s = session();
    let peer = join(&mut s, addr(1));
    let sp = s.api().spawn_point();
    let sends = s.api().add_client_resource(vehicle_run("cars", 451)).unwrap();
    assert_eq!(models_sent(&sends)[0].3, vec![(FIRST, 451, 0)]);
    assert!(
        s.api().add_object(object(FIRST, 1.0)).is_err(),
        "a vehicle model is not an object model"
    );
    let (id, sends) = s.api().add_vehicle(vehicle_spec(FIRST, sp.pos)).unwrap();
    let shown = sends.iter().find_map(|x| match x.packet {
        Outbound::VehicleSync {
            model, active: true, ..
        } => Some(model),
        _ => None,
    });
    assert_eq!(shown, Some(FIRST), "clients draw the resource model");
    assert_eq!(s.api().vehicle(id).unwrap().model, FIRST);
    // The Turismo seats a driver and one passenger.
    assert!(s.api().put_player_in_vehicle(peer.id, id, 1).is_ok());
    assert!(s.api().put_player_in_vehicle(peer.id, id, 2).is_err());

    let sends = s.api().remove_client_resource("cars");
    assert!(s.api().vehicle(id).is_none(), "its vehicles go before the model");
    let hidden = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::VehicleSync { active: false, .. }));
    let removed = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::ResourceRemove { .. }));
    assert!(hidden.is_some() && hidden < removed);
    assert!(
        s.api().add_vehicle(vehicle_spec(FIRST, sp.pos)).is_err(),
        "no model holds the number now"
    );
}

#[test]
fn a_resource_vehicle_takes_its_own_paintjobs_and_the_parts_of_its_base_it_has_points_for() {
    let mut s = session();
    let sp = s.api().spawn_point();
    let tuning = ModelTuning {
        paintjobs: 1,
        frames: vec!["chassis".into(), "ug_spoiler".into()],
    };
    // On the Elegy, which has three paintjobs and takes the 1146 spoiler and the 1036 side skirts.
    s.api()
        .add_client_resource(tuned_vehicle_run("cars", 562, tuning))
        .unwrap();
    let (id, _) = s.api().add_vehicle(vehicle_spec(FIRST, sp.pos)).unwrap();
    assert!(s.api().set_vehicle_paintjob(id, Some(0)).is_ok());
    assert!(
        s.api().set_vehicle_paintjob(id, Some(1)).is_err(),
        "the model's own paintjobs, not the base's"
    );
    assert!(s.api().set_vehicle_paintjob(id, None).is_ok());
    assert!(s.api().add_vehicle_component(id, 1146).is_ok(), "on its ug_spoiler");
    assert!(
        s.api().add_vehicle_component(id, 1036).is_err(),
        "no ug_wing_left or ug_wing_right"
    );
    assert!(s.api().add_vehicle_component(id, 1010).is_ok(), "nitro needs no point");
    assert_eq!(s.api().vehicle_model_paintjobs(FIRST), 1);
    let parts = s.api().vehicle_model_components(FIRST);
    assert!(parts.contains(&1146) && parts.contains(&1010) && !parts.contains(&1036));
    assert_eq!(s.api().vehicle_model_paintjobs(562), 3, "a game model keeps its own");
}

#[test]
fn a_resource_ped_is_worn_as_a_skin_and_its_wearers_take_its_base_when_it_goes() {
    let mut s = session();
    let peer = join(&mut s, addr(1));
    let sp = s.api().spawn_point();
    let sends = s.api().add_client_resource(vehicle_run("peds", 22)).unwrap();
    assert_eq!(models_sent(&sends)[0].3, vec![(FIRST, 22, 0)]);
    assert!(
        s.api().add_object(object(FIRST, 1.0)).is_err(),
        "a ped model is not an object model"
    );
    assert!(s.api().add_vehicle(vehicle_spec(FIRST, sp.pos)).is_err());
    let worn = s.api().set_skin(peer.id, u32::from(FIRST), 3).unwrap();
    assert!(matches!(worn.packet, Outbound::SetSkin { model, .. } if model == u32::from(FIRST)));
    assert_eq!(s.api().player(peer.id).unwrap().skin, u32::from(FIRST));
    let params = crate::sdk::ActorParams {
        model: u32::from(FIRST),
        variant: 1,
        pos: sp.pos,
        heading: 0.0,
        scope: WorldScope::default(),
        on_ground: false,
    };
    let (actor, _) = s.api().add_actor(params).unwrap();

    let sends = s.api().remove_client_resource("peds");
    let rebased = sends.iter().position(|x| {
        matches!(
            x.packet,
            Outbound::SetSkin {
                model: 22,
                variant: 3,
                ..
            }
        )
    });
    let removed = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::ResourceRemove { .. }));
    assert!(
        rebased.is_some() && rebased < removed,
        "the wearer takes the base before the model goes"
    );
    assert_eq!(s.api().player(peer.id).unwrap().skin, 22);
    assert_eq!(s.api().actor(actor).unwrap().model, 22);
    assert!(
        s.api().set_skin(peer.id, u32::from(FIRST), 1).is_err(),
        "no model holds the number now"
    );
}

#[test]
fn an_object_or_vehicle_model_is_no_skin() {
    let mut s = session();
    let peer = join(&mut s, addr(1));
    s.api().add_client_resource(vehicle_run("cars", 451)).unwrap();
    assert!(s.api().set_skin(peer.id, u32::from(FIRST), 1).is_err());
}

// A run of `textures` (model, texture) and, when `replaces`, one model that replaces that game model.
fn textured(name: &str, textures: &[(u16, &str)], replaces: Option<u16>) -> Arc<ClientResource> {
    use crate::resource_models::DeclaredTexture;
    let models = replaces
        .map(|number| DeclaredModel {
            name: "m".into(),
            base: 3095,
            replaces: Some(number),
            chosen: false,
            compiled: CompiledModel {
                bytes: vec![1; 16],
                reach: 3.0,
                tuning: None,
                breakable: false,
                timed_or_moving: false,
                timed: false,
                material_names: Vec::new(),
                images: Vec::new(),
            },
        })
        .into_iter()
        .collect();
    let textures: Vec<DeclaredTexture> = textures
        .iter()
        .enumerate()
        .map(|(i, &(model, texture))| DeclaredTexture {
            name: format!("t{i}"),
            model,
            texture: texture.into(),
            draws: crate::resource_models::TextureDraws::Image(test_image(i as u8).0),
            chosen: false,
        })
        .collect();
    let files = (0..textures.len()).map(|i| test_image(i as u8).1).collect();
    Arc::new(ClientResource::with_models(name, 1, Vec::new(), models, textures, files).unwrap())
}

// (model, file, texture) of each texture.
type TextureEntries = Vec<(u16, u16, String)>;

// Where each ResourceTextures stands among `sends`, with its entries.
fn textures_sent(sends: &[crate::send::Send]) -> Vec<(usize, TextureEntries)> {
    sends
        .iter()
        .enumerate()
        .filter_map(|(at, x)| match &x.packet {
            Outbound::ResourceTextures { count, entries, .. } => Some((
                at,
                crate::protocol::resource_texture_entries(*count, &entries[..]).expect("entries"),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_run_s_textures_follow_its_models_now_and_for_a_newcomer() {
    let mut s = session();
    connect(&mut s, addr(1));
    let res = textured("city", &[(1225, "redallu"), (492, "sabre92interior128")], Some(1308));
    assert_eq!(
        res.files[1].path,
        crate::client_files::image_file_path(&test_image(0).0.sha256)
    );
    let sends = s.api().add_client_resource(res).unwrap();
    let sent = textures_sent(&sends);
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0].0 > models_sent(&sends)[0].0,
        "the textures come after the models"
    );
    // The model file is file 0; the images follow it.
    assert_eq!(
        sent[0].1,
        vec![
            (1225, 1, "redallu".to_string()),
            (492, 2, "sabre92interior128".to_string())
        ]
    );

    let newcomer = s.client_hello(
        &crate::session::Hello {
            version: crate::protocol::PROTOCOL_VERSION,
            name: crate::test_support::nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert_eq!(textures_sent(&newcomer).len(), 1);
}

#[test]
fn a_run_of_many_textures_goes_in_parts_as_full_as_their_names_let_them() {
    let mut s = session();
    connect(&mut s, addr(1));
    let parts = |s: &mut crate::session::Session, run: &str, names: &[String]| {
        let pairs: Vec<(u16, &str)> = names.iter().map(|n| (1225, n.as_str())).collect();
        let sends = s.api().add_client_resource(textured(run, &pairs, None)).unwrap();
        textures_sent(&sends)
    };
    // The longest names: 16 fill a part.
    let long: Vec<String> = (0..18).map(|i| format!("{i:02}{}", "x".repeat(61))).collect();
    let sent = parts(&mut s, "city", &long);
    assert_eq!(sent.iter().map(|(_, e)| e.len()).collect::<Vec<_>>(), [16, 2]);
    assert_eq!(
        sent[1].1,
        vec![(1225, 16, long[16].clone()), (1225, 17, long[17].clone())]
    );
    // Usual names: a hundred take one part.
    let short: Vec<String> = (0..100).map(|i| format!("tex{i}")).collect();
    let sent = parts(&mut s, "town", &short);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.len(), 100);
}

#[test]
fn a_texture_of_a_game_model_has_one_resource_and_no_replacement_beside_it() {
    let mut s = session();
    connect(&mut s, addr(1));
    s.api()
        .add_client_resource(textured("city", &[(1225, "redallu")], Some(1308)))
        .unwrap();

    let same = textured("town", &[(1225, "redallu")], None);
    let why = s.api().retexture_conflict(&same).expect("the same pair");
    assert!(
        why.contains("which texture 't0' of the running resource 'city' retextures"),
        "{why}"
    );
    assert!(s.api().add_client_resource(same).is_err());

    let replaced = textured("town", &[(1308, "telgrphpole02")], None);
    let why = s.api().retexture_conflict(&replaced).expect("a replaced number");
    assert!(
        why.contains("which model 'm' of the running resource 'city' replaces"),
        "{why}"
    );

    let replacing = textured("town", &[], Some(1225));
    let why = s.api().retexture_conflict(&replacing).expect("a retextured number");
    assert!(
        why.contains("model 'm' of 'town' replaces game model 1225, which texture 't0' of the running resource 'city'"),
        "{why}"
    );

    // Another texture of the model is another resource's to take, and the run itself starts again.
    let other = textured("town", &[(1225, "redallu_var1")], None);
    assert!(s.api().retexture_conflict(&other).is_none());
    s.api().add_client_resource(other).unwrap();
    let again = textured("city", &[(1225, "redallu")], Some(1308));
    assert!(s.api().retexture_conflict(&again).is_none());
}

#[test]
fn the_textures_of_the_running_resources_stay_within_the_server_s_limit() {
    use crate::protocol::{MAX_RESOURCE_TEXTURES, MAX_RUNNING_RESOURCE_TEXTURES};
    let names: Vec<String> = (0..MAX_RESOURCE_TEXTURES).map(|i| format!("tex{i}")).collect();
    let full = |name: &str, model: u16| {
        let pairs: Vec<(u16, &str)> = names.iter().map(|n| (model, n.as_str())).collect();
        textured(name, &pairs, None)
    };
    let runs = MAX_RUNNING_RESOURCE_TEXTURES / MAX_RESOURCE_TEXTURES;
    let mut s = session();
    for i in 0..runs {
        s.api()
            .add_client_resource(full(&format!("r{i}"), 1000 + i as u16))
            .unwrap();
    }
    let err = s
        .api()
        .add_client_resource(textured("late", &[(1225, "redallu")], None))
        .unwrap_err();
    assert!(format!("{err:?}").contains("texture limit"), "{err:?}");
    // A new run of the same name counts once.
    s.api().add_client_resource(full("r0", 1000)).unwrap();
    s.api().remove_client_resource("r0");
    s.api()
        .add_client_resource(textured("late", &[(1225, "redallu")], None))
        .unwrap();

    // A newcomer gets every part of them.
    let newcomer = s.client_hello(
        &crate::session::Hello {
            version: crate::protocol::PROTOCOL_VERSION,
            name: crate::test_support::nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    let sent: usize = textures_sent(&newcomer).iter().map(|(_, e)| e.len()).sum();
    assert_eq!(sent, MAX_RUNNING_RESOURCE_TEXTURES - MAX_RESOURCE_TEXTURES + 1);
}
