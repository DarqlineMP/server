//! Hours of timed object models (ADR 0104): checks, the latest call of several resources, every client and a newcomer,
//! the end of a resource model.

use std::sync::Arc;

use super::*;
use crate::client_files::ClientResource;
use crate::protocol::{GAME_MODEL_HOURS, MAX_MODEL_HOURS, MODEL_HOURS_ENTRY_LEN, MODEL_HOURS_PER_PACKET};
use crate::resource_models::{CompiledModel, DeclaredModel};
use crate::sdk::{ApiError, HoursOwner};
use crate::test_support::{TEST_BINDING, connect};

const MAP: HoursOwner = HoursOwner(1);
const RACE: HoursOwner = HoursOwner(2);
const OWN: (u8, u8) = (GAME_MODEL_HOURS, GAME_MODEL_HOURS);
// A park lamp the game lights from 22 to 7, and a burger bar's neon.
const LAMP: u32 = 5465;
const NEON: u32 = 7943;

fn run(name: &str, timed: bool) -> Arc<ClientResource> {
    let files = vec![("index.html".to_string(), b"<html></html>".to_vec())];
    let models = vec![DeclaredModel {
        name: "m0".to_string(),
        base: 3095,
        replaces: None,
        chosen: false,
        compiled: CompiledModel {
            bytes: vec![1; 16],
            reach: 3.0,
            tuning: None,
            breakable: false,
            timed_or_moving: timed,
            timed,
            material_names: Vec::new(),
            images: Vec::new(),
        },
    }];
    Arc::new(ClientResource::with_models(name, 1, files, models, Vec::new(), Vec::new()).unwrap())
}

// The (model, (on, off)) entries of every ModelHours among `sends` to `to`, in order.
fn hours_sent(sends: &[crate::send::Send], to: std::net::SocketAddr) -> Vec<Vec<(u16, (u8, u8))>> {
    sends
        .iter()
        .filter(|x| x.to.contains(&to))
        .filter_map(|x| match &x.packet {
            Outbound::ModelHours { count, entries, .. } => Some(
                entries[..usize::from(*count) * MODEL_HOURS_ENTRY_LEN]
                    .chunks(MODEL_HOURS_ENTRY_LEN)
                    .map(|e| (u16::from_le_bytes([e[0], e[1]]), (e[2], e[3])))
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
fn hours_take_a_timed_object_model_and_hours_in_range() {
    let mut s = session();
    // An untimed object, a vehicle, a ped, a weapon and numbers past the model table are refused.
    for model in [3095, 411, 7, 356, 20_000, 70_000] {
        assert_eq!(
            s.api().set_model_hours(model, 0, 24, MAP),
            Err(ApiError::NoModelHours(model))
        );
        assert_eq!(
            s.api().reset_model_hours(model, MAP),
            Err(ApiError::NoModelHours(model))
        );
    }
    for (on, off) in [(7, 7), (24, 7), (22, 25), (300, 7), (22, 256)] {
        assert_eq!(
            s.api().set_model_hours(LAMP, on, off, MAP),
            Err(ApiError::InvalidModelHours(on, off))
        );
    }
    assert!(s.api().set_model_hours(LAMP, 0, 24, MAP).is_ok());
    assert!(s.api().set_model_hours(NEON, 23, 0, MAP).is_ok());
    assert_eq!(s.api().model_hours(LAMP), Some((0, 24)));
    assert_eq!(s.api().model_hours(1661), None);
}

#[test]
fn hours_go_to_every_client_once_per_change() {
    let mut s = session();
    connect(&mut s, addr(1));
    connect(&mut s, addr(2));
    let sends = s.api().set_model_hours(LAMP, 6, 20, MAP).unwrap();
    for a in [addr(1), addr(2)] {
        assert_eq!(hours_sent(&sends, a), vec![vec![(5465, (6, 20))]]);
    }
    // The same hours again: nothing goes out.
    assert_eq!(s.api().set_model_hours(LAMP, 6, 20, MAP), Ok(Vec::new()));

    let sends = s.api().reset_model_hours(LAMP, MAP).unwrap();
    assert_eq!(hours_sent(&sends, addr(2)), vec![vec![(5465, OWN)]]);
    assert_eq!(s.api().model_hours(LAMP), None);
    // Nothing set: nothing to do.
    assert_eq!(s.api().reset_model_hours(LAMP, MAP), Ok(Vec::new()));
}

#[test]
fn the_latest_hours_apply_and_a_reset_brings_back_the_ones_before() {
    let mut s = session();
    connect(&mut s, addr(1));
    s.api().set_model_hours(LAMP, 20, 6, MAP).unwrap();
    s.api().set_model_hours(NEON, 20, 6, MAP).unwrap();
    // A race shows the lamp all day over the map's hours.
    let sends = s.api().set_model_hours(LAMP, 0, 24, RACE).unwrap();
    assert_eq!(hours_sent(&sends, addr(1)), vec![vec![(5465, (0, 24))]]);
    // The race stops: the map's hours apply again.
    let sends = s.api().reset_model_hours_of(RACE);
    assert_eq!(hours_sent(&sends, addr(1)), vec![vec![(5465, (20, 6))]]);
    // A new call replaces the resource's own value and is the latest, over a value set before it.
    s.api().set_model_hours(LAMP, 0, 24, RACE).unwrap();
    let sends = s.api().set_model_hours(LAMP, 22, 4, MAP).unwrap();
    assert_eq!(hours_sent(&sends, addr(1)), vec![vec![(5465, (22, 4))]]);
    // The map stops: the race's value applies to the lamp, the neon keeps its own.
    let sends = s.api().reset_model_hours_of(MAP);
    assert_eq!(hours_sent(&sends, addr(1)), vec![vec![(5465, (0, 24)), (7943, OWN)]]);
}

#[test]
fn the_server_holds_a_bounded_number_of_hours() {
    let mut s = session();
    let timed: Vec<u32> = (0..20_000)
        .filter(|&m| crate::object_models::is_time_model(m as u16))
        .collect();
    // Values of many resources over the game's timed models, up to the limit.
    let mut owner = 0;
    for _ in 0..MAX_MODEL_HOURS.div_ceil(timed.len()) {
        owner += 1;
        for &m in &timed {
            if s.api().model_hours(m).is_some() && owner == 1 {
                continue;
            }
            match s.api().set_model_hours(m, 20, 6, HoursOwner(owner)) {
                Ok(_) => {}
                Err(ApiError::TooManyModelHours) => break,
                Err(e) => panic!("{e}"),
            }
        }
    }
    assert_eq!(
        s.api().set_model_hours(LAMP, 1, 2, HoursOwner(owner + 1)),
        Err(ApiError::TooManyModelHours)
    );
    // A resource that holds a value for a model may change it.
    assert!(s.api().set_model_hours(LAMP, 1, 2, HoursOwner(1)).is_ok());

    // A newcomer gets the hours in force: one entry a model.
    let sends = newcomer(&mut s, addr(1));
    let parts = hours_sent(&sends, addr(1));
    assert_eq!(parts.len(), timed.len().div_ceil(MODEL_HOURS_PER_PACKET));
    assert_eq!(parts.iter().map(Vec::len).sum::<usize>(), timed.len());
}

#[test]
fn a_stop_gives_back_many_models_in_parts() {
    let mut s = session();
    let timed: Vec<u32> = (0..20_000)
        .filter(|&m| crate::object_models::is_time_model(m as u16))
        .collect();
    for &m in &timed {
        s.api().set_model_hours(m, 0, 24, MAP).unwrap();
    }
    newcomer(&mut s, addr(1));
    let sends = s.api().reset_model_hours_of(MAP);
    let parts = hours_sent(&sends, addr(1));
    assert_eq!(parts.len(), timed.len().div_ceil(MODEL_HOURS_PER_PACKET));
    assert!(parts.iter().flatten().all(|&(_, hours)| hours == OWN));
    assert_eq!(parts.iter().map(Vec::len).sum::<usize>(), timed.len());
}

#[test]
fn a_newcomer_gets_the_hours_after_the_models_they_name() {
    let mut s = session();
    s.api().add_client_resource(run("props", true)).unwrap();
    let first = u32::from(s.api().resource_model("props", "m0").unwrap());
    s.api().set_model_hours(first, 0, 24, MAP).unwrap();

    let sends = newcomer(&mut s, addr(1));
    assert_eq!(hours_sent(&sends, addr(1)), vec![vec![(first as u16, (0, 24))]]);
    let at = |f: fn(&Outbound) -> bool| sends.iter().position(|x| f(&x.packet)).unwrap();
    assert!(at(|p| matches!(p, Outbound::ResourceModels { .. })) < at(|p| matches!(p, Outbound::ModelHours { .. })));

    // Nothing set: a newcomer gets none.
    s.api().reset_model_hours(first, MAP).unwrap();
    assert!(hours_sent(&newcomer(&mut s, addr(2)), addr(2)).is_empty());
}

#[test]
fn a_resource_model_s_hours_end_with_its_resource() {
    let mut s = session();
    connect(&mut s, addr(1));
    // A resource model without hours is refused.
    s.api().add_client_resource(run("plain", false)).unwrap();
    let plain = u32::from(s.api().resource_model("plain", "m0").unwrap());
    assert_eq!(
        s.api().set_model_hours(plain, 0, 24, MAP),
        Err(ApiError::NoModelHours(plain))
    );

    s.api().add_client_resource(run("props", true)).unwrap();
    let first = u32::from(s.api().resource_model("props", "m0").unwrap());
    s.api().set_model_hours(first, 0, 24, MAP).unwrap();
    s.api().set_model_hours(first, 6, 20, RACE).unwrap();
    s.api().set_model_hours(LAMP, 0, 24, MAP).unwrap();
    let sends = s.api().remove_client_resource("props");
    assert_eq!(hours_sent(&sends, addr(1)), vec![vec![(first as u16, OWN)]]);
    let reset_at = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::ModelHours { .. }))
        .unwrap();
    let remove_at = sends
        .iter()
        .position(|x| matches!(x.packet, Outbound::ResourceRemove { .. }))
        .unwrap();
    assert!(reset_at < remove_at, "the hours go before the model");
    assert_eq!(s.api().model_hours(first), None);
    assert_eq!(s.api().model_hours(LAMP), Some((0, 24)));
    assert_eq!(
        s.api().set_model_hours(first, 0, 24, MAP),
        Err(ApiError::NoModelHours(first))
    );
}
