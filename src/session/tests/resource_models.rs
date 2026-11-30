//! Models of resource runs (ADR 0074): their numbers, their announcement after the manifest, and objects of them.

use std::sync::Arc;

use super::*;
use crate::client_files::ClientResource;
use crate::protocol::{
    MAX_CLIENT_FILES, MAX_RESOURCE_MODELS, MAX_RUNNING_CLIENT_FILES, MAX_RUNNING_CLIENT_RESOURCES,
    RESOURCE_MODEL_ENTRY_LEN, RESOURCE_MODEL_NUMBERS, RESOURCE_MODELS_PER_PACKET,
};
use crate::resource_models::CompiledModel;
use crate::sdk::{ObjectParams, WorldScope};
use crate::test_support::{addr, connect, session};

// The first number resource models take.
const FIRST: u16 = RESOURCE_MODEL_NUMBERS[0].0;

fn run(name: &str, generation: u32, models: usize) -> Arc<ClientResource> {
    let files = vec![("index.html".to_string(), b"<html></html>".to_vec())];
    let models = (0..models)
        .map(|i| {
            let compiled = CompiledModel {
                bytes: vec![i as u8; 16],
                reach: 3.0,
            };
            (format!("m{i}"), 3095, compiled)
        })
        .collect();
    Arc::new(ClientResource::with_models(name, generation, files, models).unwrap())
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
