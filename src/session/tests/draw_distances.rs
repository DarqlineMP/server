//! Draw distances of object models (ADR 0085): checks, one holder a model, every client and a newcomer, the end of a
//! resource model.

use std::sync::Arc;

use super::*;
use crate::client_files::ClientResource;
use crate::protocol::{
    GAME_DRAW_DISTANCE, MAX_MODEL_DRAW_DISTANCES, MODEL_DRAW_DISTANCE_ENTRY_LEN, MODEL_DRAW_DISTANCES_PER_PACKET,
    RESOURCE_MODEL_NUMBERS,
};
use crate::resource_models::{CompiledModel, DeclaredModel};
use crate::sdk::ApiError;
use crate::test_support::{TEST_BINDING, connect};

const FIRST: u16 = RESOURCE_MODEL_NUMBERS[0].0;

fn run(name: &str, base: u16) -> Arc<ClientResource> {
    let files = vec![("index.html".to_string(), b"<html></html>".to_vec())];
    let models = vec![DeclaredModel {
        name: "m0".to_string(),
        base,
        replaces: None,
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
    }];
    Arc::new(ClientResource::with_models(name, 1, files, models, Vec::new(), Vec::new()).unwrap())
}

// The (model, meters) entries of every ModelDrawDistances among `sends` to `to`, in order.
fn distances_sent(sends: &[crate::send::Send], to: std::net::SocketAddr) -> Vec<Vec<(u16, f32)>> {
    sends
        .iter()
        .filter(|x| x.to.contains(&to))
        .filter_map(|x| match &x.packet {
            Outbound::ModelDrawDistances { count, entries, .. } => Some(
                entries[..usize::from(*count) * MODEL_DRAW_DISTANCE_ENTRY_LEN]
                    .chunks(MODEL_DRAW_DISTANCE_ENTRY_LEN)
                    .map(|e| {
                        (
                            u16::from_le_bytes([e[0], e[1]]),
                            f32::from_le_bytes([e[2], e[3], e[4], e[5]]),
                        )
                    })
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

fn newcomer(s: &mut Session, a: std::net::SocketAddr) -> Vec<crate::send::Send> {
    s.client_hello(
        &crate::session::Hello {
            version: crate::protocol::PROTOCOL_VERSION,
            name: nm_at(a),
            binding: TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        a,
    )
}

#[test]
fn a_draw_distance_takes_an_object_model_and_a_distance_in_range() {
    let mut s = session();
    // A vehicle, a ped, a weapon, a model without collision and numbers past the model table are refused.
    for model in [411, 7, 356, 784, 20_000, 70_000] {
        assert_eq!(
            s.api().set_model_draw_distance(model, 100.0, "a"),
            Err(ApiError::NoDrawDistanceModel(model))
        );
    }
    for meters in [0.0, 0.5, 750.5, -1.0, f32::NAN, f32::INFINITY] {
        assert!(matches!(
            s.api().set_model_draw_distance(3095, meters, "a"),
            Err(ApiError::InvalidDrawDistance(_))
        ));
    }
    assert!(s.api().set_model_draw_distance(3095, 1.0, "a").is_ok());
    assert!(s.api().set_model_draw_distance(1225, 750.0, "a").is_ok());
    assert_eq!(s.api().model_draw_distance(3095), Some((1.0, "a".to_string())));
    assert_eq!(s.api().model_draw_distance(16670), None);
}

#[test]
fn a_draw_distance_goes_to_every_client_once_per_change() {
    let mut s = session();
    connect(&mut s, addr(1));
    connect(&mut s, addr(2));
    let sends = s.api().set_model_draw_distance(3095, 300.0, "a").unwrap();
    for a in [addr(1), addr(2)] {
        assert_eq!(distances_sent(&sends, a), vec![vec![(3095, 300.0)]]);
    }
    // The same distance again: nothing goes out.
    assert_eq!(s.api().set_model_draw_distance(3095, 300.0, "a"), Ok(Vec::new()));
    let sends = s.api().set_model_draw_distance(3095, 40.0, "a").unwrap();
    assert_eq!(distances_sent(&sends, addr(1)), vec![vec![(3095, 40.0)]]);

    let sends = s.api().reset_model_draw_distance(3095, "a").unwrap();
    assert_eq!(distances_sent(&sends, addr(2)), vec![vec![(3095, GAME_DRAW_DISTANCE)]]);
    assert_eq!(s.api().model_draw_distance(3095), None);
    // Nothing set: nothing to do.
    assert_eq!(s.api().reset_model_draw_distance(3095, "a"), Ok(Vec::new()));
}

#[test]
fn a_model_s_draw_distance_has_one_holder_until_it_stops() {
    let mut s = session();
    connect(&mut s, addr(1));
    s.api().set_model_draw_distance(3095, 300.0, "a").unwrap();
    s.api().set_model_draw_distance(1225, 20.0, "a").unwrap();
    s.api().set_model_draw_distance(16670, 500.0, "b").unwrap();
    assert_eq!(
        s.api().set_model_draw_distance(3095, 100.0, "b"),
        Err(ApiError::DrawDistanceHeld(3095))
    );
    assert_eq!(
        s.api().reset_model_draw_distance(3095, "b"),
        Err(ApiError::DrawDistanceHeld(3095))
    );
    assert_eq!(s.api().model_draw_distance(3095), Some((300.0, "a".to_string())));

    // The holder stops: its models go back in one part, the other resource's stays.
    let sends = s.api().reset_model_draw_distances_of("a");
    assert_eq!(
        distances_sent(&sends, addr(1)),
        vec![vec![(1225, GAME_DRAW_DISTANCE), (3095, GAME_DRAW_DISTANCE)]]
    );
    assert_eq!(s.api().model_draw_distance(16670), Some((500.0, "b".to_string())));
    assert!(s.api().set_model_draw_distance(3095, 100.0, "b").is_ok());
}

#[test]
fn the_server_holds_a_bounded_number_of_draw_distances() {
    let mut s = session();
    let models: Vec<u32> = (0..20_000)
        .filter(|&m| crate::object_models::is_object_model(m as u16))
        .take(MAX_MODEL_DRAW_DISTANCES + 1)
        .collect();
    let (last, held) = models.split_last().unwrap();
    for &m in held {
        s.api().set_model_draw_distance(m, 100.0, "a").unwrap();
    }
    assert_eq!(
        s.api().set_model_draw_distance(*last, 100.0, "a"),
        Err(ApiError::TooManyDrawDistances)
    );
    // A model that has one may change it.
    assert!(s.api().set_model_draw_distance(held[0], 200.0, "a").is_ok());

    // A newcomer gets them all, in full parts but the last.
    let sends = newcomer(&mut s, addr(1));
    let parts = distances_sent(&sends, addr(1));
    assert_eq!(
        parts.len(),
        MAX_MODEL_DRAW_DISTANCES.div_ceil(MODEL_DRAW_DISTANCES_PER_PACKET)
    );
    assert_eq!(parts.iter().map(Vec::len).sum::<usize>(), MAX_MODEL_DRAW_DISTANCES);
}

#[test]
fn a_newcomer_gets_the_distances_after_the_models_they_name() {
    let mut s = session();
    s.api().add_client_resource(run("props", 3095)).unwrap();
    s.api().set_model_draw_distance(u32::from(FIRST), 600.0, "map").unwrap();

    // The join streams the world after them (`Roster::join`).
    let sends = newcomer(&mut s, addr(1));
    assert_eq!(distances_sent(&sends, addr(1)), vec![vec![(FIRST, 600.0)]]);
    let at = |f: fn(&Outbound) -> bool| sends.iter().position(|x| f(&x.packet)).unwrap();
    assert!(
        at(|p| matches!(p, Outbound::ResourceModels { .. })) < at(|p| matches!(p, Outbound::ModelDrawDistances { .. }))
    );

    // Nothing set: a newcomer gets none.
    s.api().reset_model_draw_distance(u32::from(FIRST), "map").unwrap();
    assert!(distances_sent(&newcomer(&mut s, addr(2)), addr(2)).is_empty());
}

#[test]
fn a_resource_model_s_draw_distance_ends_with_its_resource() {
    let mut s = session();
    connect(&mut s, addr(1));
    s.api().add_client_resource(run("props", 3095)).unwrap();
    // A resource vehicle or ped model is not an object model.
    s.api().add_client_resource(run("cars", 411)).unwrap();
    let car = s.api().resource_model("cars", "m0").unwrap();
    assert_eq!(
        s.api().set_model_draw_distance(u32::from(car), 100.0, "map"),
        Err(ApiError::NoDrawDistanceModel(u32::from(car)))
    );

    s.api().set_model_draw_distance(u32::from(FIRST), 600.0, "map").unwrap();
    s.api().set_model_draw_distance(3095, 200.0, "map").unwrap();
    let sends = s.api().remove_client_resource("props");
    assert_eq!(distances_sent(&sends, addr(1)), vec![vec![(FIRST, GAME_DRAW_DISTANCE)]]);
    let reset_at = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::ModelDrawDistances { .. }))
        .unwrap();
    let remove_at = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::ResourceRemove { .. }))
        .unwrap();
    assert!(reset_at < remove_at, "the distance goes before the model");
    assert_eq!(s.api().model_draw_distance(u32::from(FIRST)), None);
    assert_eq!(s.api().model_draw_distance(3095), Some((200.0, "map".to_string())));
    assert_eq!(
        s.api().set_model_draw_distance(u32::from(FIRST), 600.0, "map"),
        Err(ApiError::NoDrawDistanceModel(u32::from(FIRST)))
    );
}
