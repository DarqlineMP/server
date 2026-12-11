//! Physical properties of game object models (ADR 0109): checks, the latest call of several resources, every client and
//! a newcomer, a stop that gives back many models.

use super::*;
use crate::protocol::{
    MAX_MODEL_PHYSICS, MODEL_PHYSICS_ENTRY_LEN, MODEL_PHYSICS_FIXED, MODEL_PHYSICS_PER_PACKET, MODEL_PHYSICS_VALUES,
    ModelPhysics,
};
use crate::sdk::{ApiError, PhysicsOwner};
use crate::test_support::{TEST_BINDING, connect};

const MAP: PhysicsOwner = PhysicsOwner(1);
const RACE: PhysicsOwner = PhysicsOwner(2);
// A street lamp and a barrel.
const LAMP: u32 = 1226;
const BARREL: u32 = 1225;

const FIXED: ModelPhysics = ModelPhysics {
    values: [None; MODEL_PHYSICS_VALUES],
    fixed: true,
};

// Properties with `value` at property `index` of MODEL_PHYSICS_PROPERTIES.
fn with(index: usize, value: f32) -> ModelPhysics {
    let mut physics = ModelPhysics::default();
    physics.values[index] = Some(value);
    physics
}

// The (model, bits, values) entries of every ModelPhysics among `sends` to `to`, in order.
type Entry = (u16, u8, [f32; MODEL_PHYSICS_VALUES]);
fn physics_sent(sends: &[crate::send::Send], to: std::net::SocketAddr) -> Vec<Vec<Entry>> {
    sends
        .iter()
        .filter(|x| x.to.contains(&to))
        .filter_map(|x| match &x.packet {
            Outbound::ModelPhysics { count, entries, .. } => Some(
                entries[..usize::from(*count) * MODEL_PHYSICS_ENTRY_LEN]
                    .chunks(MODEL_PHYSICS_ENTRY_LEN)
                    .map(|e| {
                        let mut values = [0.0; MODEL_PHYSICS_VALUES];
                        for (v, raw) in values.iter_mut().zip(e[3..].chunks(4)) {
                            *v = f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                        }
                        (u16::from_le_bytes([e[0], e[1]]), e[2], values)
                    })
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

const GAME: [f32; MODEL_PHYSICS_VALUES] = [0.0; MODEL_PHYSICS_VALUES];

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

fn physical_models() -> Vec<u32> {
    (0..20_000)
        .filter(|&m| crate::object_models::is_physical_model(m as u16))
        .collect()
}

#[test]
fn physics_take_a_game_model_with_properties_and_values_in_range() {
    let mut s = session();
    // A park lamp the game never moves, a vehicle, a ped, a weapon and numbers past the model table are refused.
    for model in [5465, 411, 7, 356, 20_000, 70_000] {
        assert_eq!(
            s.api().set_model_physics(model, FIXED, MAP),
            Err(ApiError::NoModelPhysics(model))
        );
        assert_eq!(
            s.api().reset_model_physics(model, MAP),
            Err(ApiError::NoModelPhysics(model))
        );
    }
    for (index, name, value) in [
        (0, "mass", 0.5),
        (0, "mass", 90_001.0),
        (1, "turn_mass", 0.0),
        (2, "air_resistance", 1.5),
        (3, "elasticity", -0.1),
        (4, "submerged", 0.0),
        (5, "uproot_limit", -1.0),
        (6, "damage_multiplier", 101.0),
        (0, "mass", f32::INFINITY),
    ] {
        assert_eq!(
            s.api().set_model_physics(LAMP, with(index, value), MAP),
            Err(ApiError::InvalidModelPhysics(name, value))
        );
    }
    let nan = s.api().set_model_physics(LAMP, with(3, f32::NAN), MAP);
    assert!(matches!(nan, Err(ApiError::InvalidModelPhysics("elasticity", v)) if v.is_nan()));
    let fixed_with_mass = ModelPhysics {
        fixed: true,
        ..with(0, 100.0)
    };
    assert_eq!(
        s.api().set_model_physics(LAMP, fixed_with_mass, MAP),
        Err(ApiError::FixedModelMass)
    );
    assert_eq!(s.api().model_physics(LAMP), None);

    assert!(s.api().set_model_physics(LAMP, FIXED, MAP).is_ok());
    // A slab the game keeps in place may move.
    assert!(s.api().set_model_physics(3095, with(0, 500.0), MAP).is_ok());
    assert_eq!(s.api().model_physics(LAMP), Some(FIXED));
    assert_eq!(s.api().model_physics(BARREL), None);
}

#[test]
fn physics_go_to_every_client_once_per_change() {
    let mut s = session();
    connect(&mut s, addr(1));
    connect(&mut s, addr(2));
    let light = ModelPhysics {
        values: [
            Some(20.0),
            Some(30.0),
            Some(0.9),
            Some(0.5),
            Some(80.0),
            Some(0.0),
            Some(0.0),
        ],
        fixed: false,
    };
    let sends = s.api().set_model_physics(BARREL, light, MAP).unwrap();
    for a in [addr(1), addr(2)] {
        assert_eq!(
            physics_sent(&sends, a),
            vec![vec![(1225, 0x7F, [20.0, 30.0, 0.9, 0.5, 80.0, 0.0, 0.0])]]
        );
    }
    // The same properties again: nothing goes out.
    assert_eq!(s.api().set_model_physics(BARREL, light, MAP), Ok(Vec::new()));

    let sends = s.api().set_model_physics(LAMP, FIXED, MAP).unwrap();
    assert_eq!(
        physics_sent(&sends, addr(1)),
        vec![vec![(1226, MODEL_PHYSICS_FIXED, GAME)]]
    );
    let sends = s.api().reset_model_physics(BARREL, MAP).unwrap();
    assert_eq!(physics_sent(&sends, addr(2)), vec![vec![(1225, 0, GAME)]]);
    assert_eq!(s.api().model_physics(BARREL), None);
    // Nothing set: nothing to do.
    assert_eq!(s.api().reset_model_physics(BARREL, MAP), Ok(Vec::new()));
}

#[test]
fn the_latest_physics_apply_and_a_reset_brings_back_the_ones_before() {
    let mut s = session();
    connect(&mut s, addr(1));
    s.api().set_model_physics(LAMP, with(5, 1000.0), MAP).unwrap();
    s.api().set_model_physics(BARREL, with(0, 50.0), MAP).unwrap();
    // A race fixes the lamp over the map's properties; values do not merge.
    let sends = s.api().set_model_physics(LAMP, FIXED, RACE).unwrap();
    assert_eq!(
        physics_sent(&sends, addr(1)),
        vec![vec![(1226, MODEL_PHYSICS_FIXED, GAME)]]
    );
    // The race stops: the map's properties apply again.
    let sends = s.api().reset_model_physics_of(RACE);
    let mut uproot = GAME;
    uproot[5] = 1000.0;
    assert_eq!(physics_sent(&sends, addr(1)), vec![vec![(1226, 1 << 5, uproot)]]);
    // A new call replaces the resource's own value and is the latest, over a value set before it.
    s.api().set_model_physics(LAMP, FIXED, RACE).unwrap();
    s.api().set_model_physics(LAMP, with(5, 2000.0), MAP).unwrap();
    // The map stops: the race's value applies to the lamp, the barrel gets the game's.
    let sends = s.api().reset_model_physics_of(MAP);
    assert_eq!(
        physics_sent(&sends, addr(1)),
        vec![vec![(1225, 0, GAME), (1226, MODEL_PHYSICS_FIXED, GAME)]]
    );
}

#[test]
fn the_server_holds_a_bounded_number_of_physics() {
    let mut s = session();
    let models = physical_models();
    // Values of two resources over the game's models, up to the limit.
    let mut owner = 0;
    'fill: for _ in 0..MAX_MODEL_PHYSICS.div_ceil(models.len()) {
        owner += 1;
        for &m in &models {
            match s.api().set_model_physics(m, FIXED, PhysicsOwner(owner)) {
                Ok(_) => {}
                Err(ApiError::TooManyModelPhysics) => break 'fill,
                Err(e) => panic!("{e}"),
            }
        }
    }
    assert_eq!(
        s.api().set_model_physics(LAMP, with(0, 10.0), PhysicsOwner(owner + 1)),
        Err(ApiError::TooManyModelPhysics)
    );
    // A resource that holds a value for a model may change it.
    assert!(s.api().set_model_physics(LAMP, with(0, 10.0), PhysicsOwner(1)).is_ok());

    // A newcomer gets the properties in force: one entry a model.
    let sends = newcomer(&mut s, addr(1));
    let parts = physics_sent(&sends, addr(1));
    assert_eq!(parts.len(), models.len().div_ceil(MODEL_PHYSICS_PER_PACKET));
    assert_eq!(parts.iter().map(Vec::len).sum::<usize>(), models.len());
}

#[test]
fn a_stop_gives_back_many_models_in_parts() {
    let mut s = session();
    let models = physical_models();
    for &m in &models {
        s.api().set_model_physics(m, FIXED, MAP).unwrap();
    }
    newcomer(&mut s, addr(1));
    let sends = s.api().reset_model_physics_of(MAP);
    let parts = physics_sent(&sends, addr(1));
    assert_eq!(parts.len(), models.len().div_ceil(MODEL_PHYSICS_PER_PACKET));
    assert!(
        parts
            .iter()
            .flatten()
            .all(|&(_, bits, values)| bits == 0 && values == GAME)
    );
    assert_eq!(parts.iter().map(Vec::len).sum::<usize>(), models.len());
}

#[test]
fn a_newcomer_gets_the_physics_in_force() {
    let mut s = session();
    s.api().set_model_physics(LAMP, FIXED, MAP).unwrap();
    let sends = newcomer(&mut s, addr(1));
    assert_eq!(
        physics_sent(&sends, addr(1)),
        vec![vec![(1226, MODEL_PHYSICS_FIXED, GAME)]]
    );

    // Nothing set: a newcomer gets none.
    s.api().reset_model_physics(LAMP, MAP).unwrap();
    assert!(physics_sent(&newcomer(&mut s, addr(2)), addr(2)).is_empty());
}

#[test]
fn a_spawn_grant_waits_for_the_physics_in_flight() {
    let grants = |sends: &[crate::send::Send]| {
        sends
            .iter()
            .filter(|x| matches!(x.packet, Outbound::RespawnPlayer { .. }))
            .count()
    };
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let first = s.api().set_model_physics(LAMP, FIXED, MAP).unwrap();
    let first = first
        .iter()
        .find_map(|x| match x.packet {
            Outbound::ModelPhysics { event_id, .. } => Some(event_id),
            _ => None,
        })
        .expect("sent");
    assert_eq!(grants(&s.handle(Inbound::RespawnRequest, addr(1))), 0);
    assert_eq!(grants(&s.tick()), 0, "not acked yet");
    // Properties queued while the grant waits reach the client as after a spawn and do not hold it.
    let second = s.api().set_model_physics(BARREL, FIXED, MAP).unwrap();
    assert!(
        second
            .iter()
            .any(|x| matches!(x.packet, Outbound::ModelPhysics { event_id, .. } if event_id > first)),
        "the second has an event of its own"
    );
    s.handle(Inbound::ClientAck { ack: first }, addr(1));
    assert_eq!(grants(&s.tick()), 1, "the second is not acked");
}
