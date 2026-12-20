//! Textures of one entity (ADR 0087): the images of a resource run, a set told to every client the entity is shown to,
//! a show, a removal, a model change, a resource stop and the names a texture takes; effects (ADR 0107) where they end
//! as textures do.

use std::sync::Arc;

use super::*;
use crate::client_files::{ClientEffect, ClientResource, DeclaredParts};
use crate::protocol::{
    EFFECT_OPACITY, ENTITY_ACTOR, ENTITY_OBJECT, ENTITY_PLAYER, ENTITY_TEXTURE_ENTRY_LEN, ENTITY_VEHICLE, EffectValues,
    MAX_ENTITY_TEXTURES, RESOURCE_IMAGE_ENTRY_LEN, TEXTURE_TARGET_MATERIAL, TEXTURE_TARGET_NAME,
    TEXTURE_TARGET_PAINTJOB,
};
use crate::resource_models::images::test_image;
use crate::resource_models::{CompiledModel, DeclaredImage, DeclaredModel};
use crate::roster::EntityKey;
use crate::sdk::{ActorParams, ApiError, ObjectParams, VehicleId, VehicleSpec};
use crate::test_support::connect;
use crate::vehicle_tuning::ModelTuning;

fn images_run(name: &str, images: &[&str]) -> Arc<ClientResource> {
    let images = images
        .iter()
        .map(|&image| DeclaredImage {
            name: image.to_string(),
            image: test_image(7).0,
        })
        .collect();
    Arc::new(
        ClientResource::with_parts(
            name,
            1,
            Vec::new(),
            DeclaredParts {
                images,
                image_files: vec![test_image(7).1],
                ..Default::default()
            },
        )
        .unwrap(),
    )
}

// A run with image `red` and effect `ghost`, which only scripts put on entities.
fn looks_run(name: &str) -> Arc<ClientResource> {
    let ghost = ClientEffect {
        name: "ghost".to_string(),
        properties: EFFECT_OPACITY,
        values: EffectValues {
            opacity: 0.4,
            ..Default::default()
        },
        target: None,
        chosen: false,
        overlay: None,
    };
    Arc::new(
        ClientResource::with_parts(
            name,
            1,
            Vec::new(),
            DeclaredParts {
                images: vec![DeclaredImage {
                    name: "red".to_string(),
                    image: test_image(7).0,
                }],
                image_files: vec![test_image(7).1],
                effects: vec![ghost],
                ..Default::default()
            },
        )
        .unwrap(),
    )
}

fn car(s: &mut Session, model: u16) -> VehicleId {
    let pos = s.api().spawn_point().pos;
    let spec = VehicleSpec {
        model,
        pos: [pos[0] + 4.0, pos[1], pos[2]],
        heading: 0.0,
        colors: [1, 1],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    s.api().add_vehicle(spec).expect("created").0
}

// The sets of entity (kind, id) among `sends`, by recipient: (image, target, slot, name) each.
type Entry = (u16, u8, u8, String);
fn sets_sent(sends: &[Send], kind: u8, id: u32) -> Vec<(SocketAddr, Vec<Entry>)> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|snd| match &snd.packet {
            Outbound::EntityTextures {
                kind: k,
                id: of,
                count,
                entries,
                ..
            } if *k == kind && *of == id => {
                let entries = entries[..usize::from(*count) * ENTITY_TEXTURE_ENTRY_LEN]
                    .chunks(ENTITY_TEXTURE_ENTRY_LEN)
                    .map(|e| {
                        let name = e[4..].iter().take_while(|&&b| b != 0).map(|&b| b as char).collect();
                        (u16::from_le_bytes([e[0], e[1]]), e[2], e[3], name)
                    })
                    .collect();
                Some((snd.to[0], entries))
            }
            _ => None,
        })
        .collect();
    out.sort();
    out
}

// The (kind, id, count) of each EntityTextures set among `sends`, then of each EntityEffects set.
type SetCount = (u8, u32, u8);
fn set_counts(sends: &[Send]) -> (Vec<SetCount>, Vec<SetCount>) {
    let (mut textures, mut effects) = (Vec::new(), Vec::new());
    for snd in sends {
        match snd.packet {
            Outbound::EntityTextures { kind, id, count, .. } => textures.push((kind, id, count)),
            Outbound::EntityEffects { kind, id, count, .. } => effects.push((kind, id, count)),
            _ => {}
        }
    }
    textures.sort();
    effects.sort();
    (textures, effects)
}

// The image numbers ResourceImages announced to `to`, by file.
fn images_announced(sends: &[Send], to: SocketAddr) -> Vec<(u16, u16)> {
    sends
        .iter()
        .filter(|snd| snd.to.contains(&to))
        .flat_map(|snd| match &snd.packet {
            Outbound::ResourceImages { count, entries, .. } => entries
                [..usize::from(*count) * RESOURCE_IMAGE_ENTRY_LEN]
                .chunks(RESOURCE_IMAGE_ENTRY_LEN)
                .map(|e| (u16::from_le_bytes([e[0], e[1]]), u16::from_le_bytes([e[2], e[3]])))
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn a_run_announces_its_images_with_numbers_of_their_own() {
    let mut s = session();
    join(&mut s, addr(1));
    let sends = s
        .api()
        .add_client_resource(images_run("liveries", &["police", "taxi"]))
        .expect("fits");
    let announced = images_announced(&sends, addr(1));
    assert_eq!(announced.len(), 2);
    assert!(announced.iter().all(|&(number, _)| number != 0));
    assert_ne!(announced[0].0, announced[1].0);
    // A run of the same name again takes numbers no image held before.
    let again = s
        .api()
        .add_client_resource(images_run("liveries", &["police"]))
        .expect("fits");
    let renumbered = images_announced(&again, addr(1));
    assert!(announced.iter().all(|&(number, _)| number != renumbered[0].0));
}

#[test]
fn a_vehicle_texture_goes_to_every_client_it_is_shown_to() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sends = s
        .api()
        .add_client_resource(images_run("liveries", &["police"]))
        .expect("fits");
    let police = images_announced(&sends, addr(1))[0].0;
    let id = car(&mut s, 492);
    let key = EntityKey::Vehicle(id.0);
    let sends = s
        .api()
        .set_entity_texture(key, "paintjob", Some("police"), "liveries")
        .expect("a livery");
    let livery = vec![(police, TEXTURE_TARGET_PAINTJOB, 0, String::new())];
    assert_eq!(
        sets_sent(&sends, ENTITY_VEHICLE, id.0),
        vec![(addr(1), livery.clone()), (addr(2), livery.clone())]
    );
    let sends = s
        .api()
        .set_entity_texture(key, "sabre92interior128", Some("liveries.police"), "other")
        .expect("another resource's image by its full name");
    let both = vec![
        (police, TEXTURE_TARGET_PAINTJOB, 0, String::new()),
        (police, TEXTURE_TARGET_NAME, 0, "sabre92interior128".to_string()),
    ];
    assert_eq!(sets_sent(&sends, ENTITY_VEHICLE, id.0).len(), 2);
    assert_eq!(sets_sent(&sends, ENTITY_VEHICLE, id.0)[0].1, both);
    assert_eq!(
        s.api().entity_texture_names(key),
        Some(vec![
            ("paintjob".to_string(), "liveries.police".to_string()),
            ("sabre92interior128".to_string(), "liveries.police".to_string()),
        ])
    );
    // The same set again sends nothing.
    let sends = s
        .api()
        .set_entity_texture(key, "paintjob", Some("police"), "liveries")
        .expect("unchanged");
    assert!(sets_sent(&sends, ENTITY_VEHICLE, id.0).is_empty());
    // A removal sends the rest; the last one an empty set.
    let sends = s
        .api()
        .set_entity_texture(key, "paintjob", None, "liveries")
        .expect("off");
    assert_eq!(sets_sent(&sends, ENTITY_VEHICLE, id.0)[0].1, vec![both[1].clone()]);
    let sends = s
        .api()
        .set_entity_texture(key, "sabre92interior128", None, "liveries")
        .expect("off");
    assert_eq!(
        sets_sent(&sends, ENTITY_VEHICLE, id.0),
        vec![(addr(1), Vec::new()), (addr(2), Vec::new())]
    );
    assert_eq!(s.api().entity_texture_names(key), Some(Vec::new()));
}

#[test]
fn a_client_gets_the_set_when_the_entity_is_shown_and_keeps_it_while_hidden() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sends = s
        .api()
        .add_client_resource(images_run("teams", &["red"]))
        .expect("fits");
    let red = images_announced(&sends, addr(1))[0].0;
    s.api().set_virtual_world(PlayerId(1), 1).expect("away");
    let sends = s
        .api()
        .set_entity_texture(EntityKey::Player(0), "bfori_clothes", Some("red"), "teams")
        .expect("a texture");
    let set = vec![(red, TEXTURE_TARGET_NAME, 0, "bfori_clothes".to_string())];
    assert_eq!(sets_sent(&sends, ENTITY_PLAYER, 0), vec![(addr(1), set.clone())]);
    let sends = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    assert_eq!(sets_sent(&sends, ENTITY_PLAYER, 0), vec![(addr(2), set)]);
    // Hidden and shown again with the same set: the client has it.
    s.api().set_virtual_world(PlayerId(1), 1).expect("away");
    let sends = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    assert!(sets_sent(&sends, ENTITY_PLAYER, 0).is_empty());
    // Taken off while hidden: the next show clears it.
    s.api().set_virtual_world(PlayerId(1), 1).expect("away");
    s.api()
        .set_entity_texture(EntityKey::Player(0), "bfori_clothes", None, "teams")
        .expect("off");
    let sends = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    assert_eq!(sets_sent(&sends, ENTITY_PLAYER, 0), vec![(addr(2), Vec::new())]);
}

#[test]
fn a_skin_change_takes_the_players_textures_off() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api()
        .add_client_resource(images_run("teams", &["red"]))
        .expect("fits");
    let key = EntityKey::Player(0);
    s.api()
        .set_entity_texture(key, "bfori_clothes", Some("red"), "teams")
        .expect("a texture");
    s.api().set_skin(PlayerId(0), 28, 1).expect("another skin");
    assert_eq!(s.api().entity_texture_names(key), Some(Vec::new()));
    let sends = s.tick();
    assert_eq!(sets_sent(&sends, ENTITY_PLAYER, 0), vec![(addr(1), Vec::new())]);
}

#[test]
fn a_model_changed_and_changed_back_in_one_step_takes_the_textures_and_effects_off() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, skin 9
    s.api().add_client_resource(looks_run("looks")).expect("fits");
    let pos = s.api().spawn_point().pos;
    let vehicle = car(&mut s, 411);
    let (actor, _) = s
        .api()
        .add_actor(ActorParams {
            model: 28,
            variant: 1,
            pos: [pos[0] - 4.0, pos[1], pos[2]],
            heading: 0.0,
            scope: WorldScope::default(),
            on_ground: false,
        })
        .expect("an actor");
    let (object, _) = s
        .api()
        .add_object(ObjectParams {
            model: 1225,
            pos: [pos[0], pos[1] + 4.0, pos[2]],
            rot: [0.0; 3],
            stream_distance: 100.0,
            parent: None,
            viewer: None,
            scope: WorldScope::default(),
            scale: 1.0,
            collision: true,
        })
        .expect("an object");
    let entities = [
        (
            EntityKey::Vehicle(vehicle.0),
            ENTITY_VEHICLE,
            vehicle.0,
            "vehiclegeneric256",
        ),
        (EntityKey::Player(0), ENTITY_PLAYER, 0, "bfori_clothes"),
        (EntityKey::Actor(actor.0), ENTITY_ACTOR, actor.0, "bmydrug_clothes"),
        (EntityKey::Object(object.0), ENTITY_OBJECT, object.0, "redallu"),
    ];
    let mut sends = Vec::new();
    for (key, _, _, texture) in entities {
        sends.extend(
            s.api()
                .set_entity_texture(key, texture, Some("red"), "looks")
                .expect("a texture"),
        );
        sends.extend(
            s.api()
                .set_entity_effect(key, texture, Some("ghost"), "looks")
                .expect("an effect"),
        );
    }
    sends.extend(s.tick());
    let shown = |count| -> Vec<SetCount> { entities.iter().map(|&(_, kind, id, _)| (kind, id, count)).collect() };
    let (mut textures, mut effects) = set_counts(&sends);
    textures.dedup();
    effects.dedup();
    assert_eq!(
        (textures, effects),
        (shown(1), shown(1)),
        "the last set of each entity holds one"
    );

    // One resource dispatch: its streaming pass runs once, at its end, after the entities have their models back.
    s.api().begin_stream_batch();
    s.api().set_vehicle_model(vehicle, 415).expect("another model");
    s.api().set_vehicle_model(vehicle, 411).expect("the model back");
    s.api().set_skin(PlayerId(0), 28, 1).expect("another skin");
    s.api().set_skin(PlayerId(0), 9, 1).expect("the skin back");
    s.api().set_actor_model(actor, 29, 1).expect("another skin");
    s.api().set_actor_model(actor, 28, 1).expect("the skin back");
    s.api().set_object_model(object, 3095).expect("another model");
    s.api().set_object_model(object, 1225).expect("the model back");
    let mut sends = s.api().end_stream_batch();
    sends.extend(s.tick());
    for (key, ..) in entities {
        assert_eq!(s.api().entity_texture_names(key), Some(Vec::new()), "{key:?}");
        assert_eq!(s.api().entity_effect_names(key), Some(Vec::new()), "{key:?}");
    }
    assert_eq!(
        set_counts(&sends),
        (shown(0), shown(0)),
        "the client clears both sets of each"
    );
}

#[test]
fn a_resource_stop_that_puts_the_wearers_of_its_ped_on_the_base_takes_their_textures_and_effects_off() {
    let mut s = session();
    let peer = join(&mut s, addr(1));
    s.api().add_client_resource(looks_run("looks")).expect("fits");
    let courier = DeclaredModel {
        name: "courier".to_string(),
        base: 22,
        replaces: None,
        chosen: false,
        compiled: CompiledModel {
            bytes: vec![1; 16],
            reach: 3.0,
            tuning: None,
            breakable: false,
            timed_or_moving: false,
            timed: false,
            material_names: vec![Some("Jacket".to_string())],
            images: Vec::new(),
        },
    };
    let run = ClientResource::with_models("peds", 1, Vec::new(), vec![courier], Vec::new(), Vec::new()).unwrap();
    s.api().add_client_resource(Arc::new(run)).expect("fits");
    let model = u32::from(s.api().resource_model("peds", "courier").expect("numbered"));
    s.api().set_skin(peer.id, model, 1).expect("worn");
    let pos = s.api().spawn_point().pos;
    let (actor, _) = s
        .api()
        .add_actor(ActorParams {
            model,
            variant: 1,
            pos: [pos[0] - 4.0, pos[1], pos[2]],
            heading: 0.0,
            scope: WorldScope::default(),
            on_ground: false,
        })
        .expect("an actor");
    let wearers = [EntityKey::Player(peer.id.0), EntityKey::Actor(actor.0)];
    for key in wearers {
        s.api()
            .set_entity_texture(key, "Jacket", Some("red"), "looks")
            .expect("a texture");
        s.api()
            .set_entity_effect(key, "Jacket", Some("ghost"), "looks")
            .expect("an effect");
    }
    s.tick();

    let mut sends = s.api().remove_client_resource("peds");
    sends.extend(s.tick());
    for key in wearers {
        assert_eq!(s.api().entity_texture_names(key), Some(Vec::new()), "{key:?}");
        assert_eq!(s.api().entity_effect_names(key), Some(Vec::new()), "{key:?}");
    }
    let cleared = vec![(ENTITY_PLAYER, peer.id.0, 0), (ENTITY_ACTOR, actor.0, 0)];
    assert_eq!(set_counts(&sends), (cleared.clone(), cleared));
}

#[test]
fn a_connect_spawn_in_another_skin_takes_the_textures_set_before_it_off() {
    let mut s = session();
    let peer = connect(&mut s, addr(1)); // skin 9
    s.api()
        .add_client_resource(images_run("teams", &["red"]))
        .expect("fits");
    let key = EntityKey::Player(peer.id.0);
    s.api()
        .set_entity_texture(key, "bfori_clothes", Some("red"), "teams")
        .expect("a texture before the spawn");
    let spawn = s.api().spawn_point();
    s.api().spawn_player(peer.id, spawn, 28, 1).expect("armed");
    s.handle(Inbound::RequestSpawn, addr(1));
    assert_eq!(s.api().entity_texture_names(key), Some(Vec::new()));
}

#[test]
fn a_newcomer_with_a_departed_player_s_id_has_none_of_its_textures() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, skin 9
    s.api()
        .add_client_resource(images_run("teams", &["red"]))
        .expect("fits");
    s.api()
        .set_entity_texture(EntityKey::Player(0), "bfori_clothes", Some("red"), "teams")
        .expect("a texture");
    s.closed(addr(1));
    join(&mut s, addr(2)); // id 0 again, in the same skin
    assert_eq!(s.api().entity_texture_names(EntityKey::Player(0)), Some(Vec::new()));
}

#[test]
fn a_resource_stop_takes_its_images_off_every_entity() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api()
        .add_client_resource(images_run("liveries", &["police"]))
        .expect("fits");
    let id = car(&mut s, 492);
    let key = EntityKey::Vehicle(id.0);
    s.api()
        .set_entity_texture(key, "paintjob", Some("police"), "liveries")
        .expect("a livery");
    s.api().remove_client_resource("liveries");
    assert_eq!(s.api().entity_texture_names(key), Some(Vec::new()));
    let sends = s.tick();
    assert_eq!(sets_sent(&sends, ENTITY_VEHICLE, id.0), vec![(addr(1), Vec::new())]);
}

#[test]
fn a_material_of_a_resource_model_is_named_as_in_its_glb() {
    let mut s = session();
    join(&mut s, addr(1));
    let compiled = CompiledModel {
        bytes: vec![1; 16],
        reach: 3.0,
        tuning: Some(ModelTuning::default()),
        breakable: false,
        timed_or_moving: false,
        timed: false,
        material_names: vec![Some("Paint".to_string()), None, Some("Seats".to_string())],
        images: Vec::new(),
    };
    let models = vec![DeclaredModel {
        name: "car".to_string(),
        base: 492,
        replaces: None,
        chosen: false,
        compiled,
    }];
    let images = vec![DeclaredImage {
        name: "leather".to_string(),
        image: test_image(7).0,
    }];
    let run = ClientResource::with_parts(
        "cars",
        1,
        Vec::new(),
        DeclaredParts {
            models,
            images,
            image_files: vec![test_image(7).1],
            ..Default::default()
        },
    )
    .unwrap();
    let sends = s.api().add_client_resource(Arc::new(run)).expect("fits");
    let leather = images_announced(&sends, addr(1))[0].0;
    let model = s.api().resource_model("cars", "car").expect("numbered");
    let id = car(&mut s, model);
    let key = EntityKey::Vehicle(id.0);
    let sends = s
        .api()
        .set_entity_texture(key, "Seats", Some("leather"), "cars")
        .expect("a material");
    assert_eq!(
        sets_sent(&sends, ENTITY_VEHICLE, id.0),
        vec![(
            addr(1),
            vec![(leather, TEXTURE_TARGET_MATERIAL, 0, "Seats".to_string())]
        )]
    );
    assert_eq!(
        s.api().set_entity_texture(key, "seats", Some("leather"), "cars"),
        Err(ApiError::UnknownModelMaterial(u32::from(model)))
    );
    assert!(
        s.api()
            .set_entity_texture(key, "paintjob", Some("leather"), "cars")
            .is_ok(),
        "a resource vehicle has a livery too"
    );
}

#[test]
fn a_material_texture_names_its_material_so_a_reload_of_models_leaves_it_as_it_is() {
    let mut s = session();
    join(&mut s, addr(1));
    let car_of = |bytes: u8, names: &[&str]| DeclaredModel {
        name: "car".to_string(),
        base: 492,
        replaces: None,
        chosen: false,
        compiled: CompiledModel {
            bytes: vec![bytes; 16],
            reach: 3.0,
            tuning: Some(ModelTuning::default()),
            breakable: false,
            timed_or_moving: false,
            timed: false,
            material_names: names.iter().map(|n| Some(n.to_string())).collect(),
            images: Vec::new(),
        },
    };
    let run = ClientResource::with_parts(
        "cars",
        1,
        Vec::new(),
        DeclaredParts {
            models: vec![car_of(1, &["Paint", "Seats"])],
            images: vec![DeclaredImage {
                name: "leather".to_string(),
                image: test_image(7).0,
            }],
            image_files: vec![test_image(7).1],
            ..Default::default()
        },
    )
    .unwrap();
    let run = Arc::new(run);
    s.api().add_client_resource(run.clone()).expect("fits");
    let model = s.api().resource_model("cars", "car").expect("numbered");
    let id = car(&mut s, model);
    let key = EntityKey::Vehicle(id.0);
    s.api()
        .set_entity_texture(key, "Seats", Some("leather"), "cars")
        .expect("a material");
    s.tick();

    // The seats are the first material now: each client finds them by name in the model it draws.
    let (moved, changed) = run
        .with_reloaded_models(vec![car_of(2, &["Seats", "Paint"])], Vec::new())
        .expect("the same models");
    assert_eq!(changed, ["car"]);
    let moved = Arc::new(moved);
    let sends = s.api().reload_client_resource(moved.clone()).expect("fits");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, crate::protocol::Outbound::ResourceFiles { .. }))
    );
    assert!(sets_sent(&sends, ENTITY_VEHICLE, id.0).is_empty());
    assert!(
        sets_sent(&s.tick(), ENTITY_VEHICLE, id.0).is_empty(),
        "the set stays as it was"
    );
    assert_eq!(s.api().resource_model("cars", "car"), Some(model), "the number stays");
    assert_eq!(
        s.api().entity_texture_names(key),
        Some(vec![("Seats".to_string(), "cars.leather".to_string())])
    );

    // A reload takes the seats away: the texture draws nowhere, and it still comes off by its name.
    let (gone, _) = moved
        .with_reloaded_models(vec![car_of(3, &["Paint"])], Vec::new())
        .expect("the same models");
    s.api().reload_client_resource(Arc::new(gone)).expect("fits");
    assert_eq!(
        s.api().set_entity_texture(key, "Seats", Some("leather"), "cars"),
        Err(ApiError::UnknownModelMaterial(model.into()))
    );
    s.api()
        .set_entity_texture(key, "Seats", None, "cars")
        .expect("taken off by its name");
    assert_eq!(s.api().entity_texture_names(key), Some(Vec::new()));
}

#[test]
fn a_texture_that_names_nothing_it_can_be_is_refused() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api()
        .add_client_resource(images_run("teams", &["red"]))
        .expect("fits");
    let player = EntityKey::Player(0);
    assert_eq!(
        s.api().set_entity_texture(player, "paintjob", Some("red"), "teams"),
        Err(ApiError::PaintjobOnlyOnVehicles)
    );
    for pattern in ["*", "bfori_*", "?fori_clothes"] {
        s.api()
            .set_entity_texture(player, pattern, Some("red"), "teams")
            .expect("a pattern of the game's texture names");
        s.api()
            .set_entity_texture(player, pattern, None, "teams")
            .expect("comes off by the pattern");
    }
    for bad in [
        "",
        "T_bfori",
        "has space",
        "bfori[0]",
        &"x".repeat(crate::protocol::TEXTURE_NAME_LEN),
    ] {
        assert_eq!(
            s.api().set_entity_texture(player, bad, Some("red"), "teams"),
            Err(ApiError::InvalidTextureName),
            "{bad:?}"
        );
    }
    for image in ["blue", "other.red", "teams.blue"] {
        assert_eq!(
            s.api()
                .set_entity_texture(player, "bfori_clothes", Some(image), "teams"),
            Err(ApiError::UnknownEntityImage),
            "{image}"
        );
    }
    assert_eq!(
        s.api()
            .set_entity_texture(player, "bfori_clothes", Some("red"), "other"),
        Err(ApiError::UnknownEntityImage),
        "a bare name is one of the caller's images"
    );
    for i in 0..MAX_ENTITY_TEXTURES {
        s.api()
            .set_entity_texture(player, &format!("t{i}"), Some("red"), "teams")
            .expect("within the limit");
    }
    assert_eq!(
        s.api().set_entity_texture(player, "one_more", Some("red"), "teams"),
        Err(ApiError::TooManyEntityTextures)
    );
    assert!(
        s.api().set_entity_texture(player, "t0", Some("red"), "teams").is_ok(),
        "a texture it has already is replaced"
    );
    assert_eq!(
        s.api()
            .set_entity_texture(EntityKey::Vehicle(999), "paintjob", Some("red"), "teams"),
        Err(ApiError::VehicleNotFound(VehicleId(999)))
    );
}

#[test]
fn a_destroyed_vehicle_s_set_is_cleared_on_the_clients_that_had_it() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api()
        .add_client_resource(images_run("liveries", &["police"]))
        .expect("fits");
    let id = car(&mut s, 492);
    s.api()
        .set_entity_texture(EntityKey::Vehicle(id.0), "paintjob", Some("police"), "liveries")
        .expect("a livery");
    let mut sends = s.api().remove_vehicle(id).expect("removed");
    sends.extend(s.tick());
    assert_eq!(sets_sent(&sends, ENTITY_VEHICLE, id.0), vec![(addr(1), Vec::new())]);
    let sends = s.tick();
    assert!(sets_sent(&sends, ENTITY_VEHICLE, id.0).is_empty(), "once");
}
