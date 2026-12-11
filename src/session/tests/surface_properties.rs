//! Properties of the game's surfaces (ADR 0110): checks, the latest call of several resources, every client and a
//! newcomer, a stop that gives back many surfaces.

use super::*;
use crate::protocol::{
    MAX_SURFACE_PROPERTIES, SURFACE_PROPERTIES_PER_PACKET, SURFACE_SWITCH_COUNT, SurfaceProperties,
    surface_properties_entries,
};
use crate::sdk::{ApiError, SurfaceOwner};
use crate::test_support::{TEST_BINDING, connect};

const MAP: SurfaceOwner = SurfaceOwner(1);
const RACE: SurfaceOwner = SurfaceOwner(2);
const TARMAC: u32 = 1;
const WOOD_SOLID: u32 = 43;
const SURFACES: u32 = 179;

const ICE: SurfaceProperties = SurfaceProperties {
    wet_grip: Some(-100),
    adhesion: Some(5),
    skidmarks: None,
    bullet_effect: None,
    switches: [None; SURFACE_SWITCH_COUNT],
};

// Bullets pass and leave nothing.
const GHOST: SurfaceProperties = SurfaceProperties {
    wet_grip: None,
    adhesion: None,
    skidmarks: None,
    bullet_effect: Some(0),
    switches: [Some(true), None, None, None],
};

const GAME: SurfaceProperties = SurfaceProperties {
    wet_grip: None,
    adhesion: None,
    skidmarks: None,
    bullet_effect: None,
    switches: [None; SURFACE_SWITCH_COUNT],
};

// The (surface, properties) entries of every SurfaceProperties among `sends` to `to`, in order.
fn surfaces_sent(sends: &[crate::send::Send], to: std::net::SocketAddr) -> Vec<Vec<(u8, SurfaceProperties)>> {
    sends
        .iter()
        .filter(|x| x.to.contains(&to))
        .filter_map(|x| match &x.packet {
            Outbound::SurfaceProperties { count, entries, .. } => {
                let decoded = surface_properties_entries(*count, entries);
                assert_eq!(decoded.len(), usize::from(*count), "every entry decodes");
                Some(decoded)
            }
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
fn surfaces_take_a_game_surface_and_values_in_range() {
    let mut s = session();
    for surface in [SURFACES, 255, 256, 70_000] {
        assert_eq!(
            s.api().set_surface(surface, ICE, MAP),
            Err(ApiError::NoSurface(surface))
        );
        assert_eq!(s.api().reset_surface(surface, MAP), Err(ApiError::NoSurface(surface)));
    }
    for bad in [
        SurfaceProperties {
            wet_grip: Some(-101),
            ..GAME
        },
        SurfaceProperties {
            adhesion: Some(6),
            ..GAME
        },
        SurfaceProperties {
            skidmarks: Some(3),
            ..GAME
        },
        SurfaceProperties {
            bullet_effect: Some(5),
            ..GAME
        },
    ] {
        assert_eq!(
            s.api().set_surface(TARMAC, bad, MAP),
            Err(ApiError::InvalidSurfaceProperties)
        );
    }
    assert_eq!(s.api().surface_properties(TARMAC), None);
    assert!(s.api().set_surface(TARMAC, ICE, MAP).is_ok());
    assert!(s.api().set_surface(SURFACES - 1, GHOST, MAP).is_ok());
    assert_eq!(s.api().surface_properties(TARMAC), Some(ICE));
    assert_eq!(s.api().surface_properties(WOOD_SOLID), None);
}

#[test]
fn surfaces_go_to_every_client_once_per_change() {
    let mut s = session();
    connect(&mut s, addr(1));
    connect(&mut s, addr(2));
    let sends = s.api().set_surface(TARMAC, ICE, MAP).unwrap();
    for a in [addr(1), addr(2)] {
        assert_eq!(surfaces_sent(&sends, a), vec![vec![(1, ICE)]]);
    }
    // The same properties again: nothing goes out.
    assert_eq!(s.api().set_surface(TARMAC, ICE, MAP), Ok(Vec::new()));

    let sends = s.api().set_surface(WOOD_SOLID, GHOST, MAP).unwrap();
    assert_eq!(surfaces_sent(&sends, addr(1)), vec![vec![(43, GHOST)]]);
    let sends = s.api().reset_surface(TARMAC, MAP).unwrap();
    assert_eq!(surfaces_sent(&sends, addr(2)), vec![vec![(1, GAME)]]);
    assert_eq!(s.api().surface_properties(TARMAC), None);
    // Nothing set: nothing to do.
    assert_eq!(s.api().reset_surface(TARMAC, MAP), Ok(Vec::new()));
}

#[test]
fn the_latest_surface_properties_apply_and_a_reset_brings_back_the_ones_before() {
    let mut s = session();
    connect(&mut s, addr(1));
    s.api().set_surface(WOOD_SOLID, ICE, MAP).unwrap();
    s.api().set_surface(TARMAC, ICE, MAP).unwrap();
    // A race lets bullets through the wood over the map's ice; values do not merge.
    let sends = s.api().set_surface(WOOD_SOLID, GHOST, RACE).unwrap();
    assert_eq!(surfaces_sent(&sends, addr(1)), vec![vec![(43, GHOST)]]);
    // The race stops: the map's properties apply again.
    let sends = s.api().reset_surface_properties_of(RACE);
    assert_eq!(surfaces_sent(&sends, addr(1)), vec![vec![(43, ICE)]]);
    // A new call replaces the resource's own value and is the latest, over a value set before it.
    s.api().set_surface(WOOD_SOLID, GHOST, RACE).unwrap();
    s.api().set_surface(WOOD_SOLID, ICE, MAP).unwrap();
    // The map stops: the race's value applies to the wood, the tarmac gets the game's.
    let sends = s.api().reset_surface_properties_of(MAP);
    assert_eq!(surfaces_sent(&sends, addr(1)), vec![vec![(1, GAME), (43, GHOST)]]);
}

#[test]
fn the_server_holds_a_bounded_number_of_surface_properties() {
    let mut s = session();
    let mut owner = 0;
    'fill: loop {
        owner += 1;
        for surface in 0..SURFACES {
            match s.api().set_surface(surface, ICE, SurfaceOwner(owner)) {
                Ok(_) => {}
                Err(ApiError::TooManySurfaceProperties) => break 'fill,
                Err(e) => panic!("{e}"),
            }
        }
    }
    assert_eq!(owner as usize, MAX_SURFACE_PROPERTIES / SURFACES as usize + 1);
    assert_eq!(
        s.api().set_surface(TARMAC, GHOST, SurfaceOwner(owner + 1)),
        Err(ApiError::TooManySurfaceProperties)
    );
    // A resource that holds a value for a surface may change it.
    assert!(s.api().set_surface(TARMAC, GHOST, SurfaceOwner(1)).is_ok());

    // A newcomer gets the properties in force: one entry a surface.
    let sends = newcomer(&mut s, addr(1));
    let parts = surfaces_sent(&sends, addr(1));
    assert_eq!(parts.len(), (SURFACES as usize).div_ceil(SURFACE_PROPERTIES_PER_PACKET));
    assert_eq!(parts.iter().map(Vec::len).sum::<usize>(), SURFACES as usize);
}

#[test]
fn a_stop_gives_back_every_surface_in_parts() {
    let mut s = session();
    for surface in 0..SURFACES {
        s.api().set_surface(surface, GHOST, MAP).unwrap();
    }
    newcomer(&mut s, addr(1));
    let sends = s.api().reset_surface_properties_of(MAP);
    let parts = surfaces_sent(&sends, addr(1));
    assert_eq!(parts.len(), (SURFACES as usize).div_ceil(SURFACE_PROPERTIES_PER_PACKET));
    assert!(parts.iter().flatten().all(|&(_, p)| p == GAME));
    assert_eq!(parts.iter().map(Vec::len).sum::<usize>(), SURFACES as usize);
}

#[test]
fn a_newcomer_gets_the_surface_properties_in_force() {
    let mut s = session();
    s.api().set_surface(WOOD_SOLID, GHOST, MAP).unwrap();
    let sends = newcomer(&mut s, addr(1));
    assert_eq!(surfaces_sent(&sends, addr(1)), vec![vec![(43, GHOST)]]);

    // Nothing set: a newcomer gets none.
    s.api().reset_surface(WOOD_SOLID, MAP).unwrap();
    assert!(surfaces_sent(&newcomer(&mut s, addr(2)), addr(2)).is_empty());
}

#[test]
fn a_spawn_grant_waits_for_the_surface_properties_in_flight() {
    let grants = |sends: &[crate::send::Send]| {
        sends
            .iter()
            .filter(|x| matches!(x.packet, Outbound::RespawnPlayer { .. }))
            .count()
    };
    let event = |sends: &[crate::send::Send]| {
        sends
            .iter()
            .find_map(|x| match x.packet {
                Outbound::SurfaceProperties { event_id, .. } => Some(event_id),
                _ => None,
            })
            .expect("sent")
    };
    let mut s = session();
    join(&mut s, addr(1));
    s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(1));
    kill(&mut s, addr(1));
    s.advance(MIN_RESPAWN_TIME);
    let first = event(&s.api().set_surface(TARMAC, ICE, MAP).unwrap());
    assert_eq!(grants(&s.handle(Inbound::RespawnRequest, addr(1))), 0);
    assert_eq!(grants(&s.tick()), 0, "not acked yet");
    // A change queued in a later step while the grant waits reaches the client as after a spawn: a resource that keeps
    // changing the surfaces cannot hold the grant.
    s.advance(Duration::from_millis(50));
    let later = event(&s.api().set_surface(TARMAC, GHOST, MAP).unwrap());
    assert!(later > first, "the later change has an event of its own");
    s.handle(Inbound::ClientAck { ack: first }, addr(1));
    assert_eq!(grants(&s.tick()), 1, "the later change is not acked");
}
