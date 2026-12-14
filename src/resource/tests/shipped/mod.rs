//! Harness for the shipped resources driven end to end through the host: a real Session drives the facade, no
//! sockets. A resource_start acts through the facade, so the whole runtime lives under `with_api` like the real boot.

use std::net::SocketAddr;
use std::path::PathBuf;

use super::super::{ResourceHost, ResourceId};
use crate::protocol::{Frame, Inbound, Outbound};
use crate::sdk::{PickupBehavior, PickupId, PickupInteracted, PlayerId};
use crate::session::{Send, Session};
use crate::spawn::SpawnPoint;
use crate::test_support::{Harness, connect};

mod accounts;
mod chat_page;
mod demo;
mod hello;
mod local_chat;
mod migration_example;
mod sandbox;

/// Mirrors the demo's connect spawn, the main Los Santos point of its map (`demo/maps/freeroam.toml`); player 0 stands
/// there, in stream range of the Los Santos pickups.
pub(super) const DEMO_SPAWN: SpawnPoint = SpawnPoint {
    pos: [1481.0, -1742.3, 13.55],
    heading: 180.0,
    interior: 0,
};

// Peer `n` on its own loopback host, so a ban of one IP touches no other peer.
pub(super) fn host_addr(n: u8) -> SocketAddr {
    format!("127.0.0.{n}:5555").parse().expect("addr")
}

/// Starts the shipped resource `name` from `server/resources`.
pub(super) fn start_shipped(h: &mut Harness, name: &str) -> ResourceId {
    let dir: PathBuf = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join(name);
    let (result, _sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    result.unwrap_or_else(|e| panic!("shipped {name} resource must start: {e:?}"))
}

/// Connects and spawns player 0 at DEMO_SPAWN, then starts the shipped resource `name`.
pub(super) fn world_with(name: &str) -> (Harness, u64) {
    let mut h = Harness::new();
    let a = host_addr(1);
    let token = connect(&mut h.session, a).token;
    h.session
        .api()
        .spawn_player(PlayerId(0), DEMO_SPAWN, 9, 1)
        .expect("arm connect spawn");
    h.session.handle(Inbound::RequestSpawn, a);
    h.session.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: Frame {
                pos: DEMO_SPAWN.pos,
                ..Default::default()
            },
        },
        a,
    );
    start_shipped(&mut h, name);
    (h, token)
}

pub(super) fn set_vital(session: &mut Session, hp: f32, armor: f32) {
    // Each call needs a newer seq: the server drops a repeated one.
    thread_local!(static SEQ: std::cell::Cell<u32> = const { std::cell::Cell::new(1) });
    let seq = SEQ.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    session.handle(
        Inbound::PlayerSync {
            seq,
            frame: Frame {
                hp,
                armor,
                pos: DEMO_SPAWN.pos,
                ..Default::default()
            },
        },
        host_addr(1),
    );
}

pub(super) fn run_command(h: &mut Harness, id: u32, text: &str) -> (bool, Vec<Send>) {
    h.run_in_dispatch(|h| h.dispatch_command(PlayerId(id), text))
}

/// Runs a `player_chat` dispatch under the facade; returns (cancelled, handler-produced sends).
pub(super) fn run_chat(h: &mut Harness, id: u32, text: &str) -> (bool, Vec<Send>) {
    h.run_in_dispatch(|h| h.dispatch_player_chat(PlayerId(id), text))
}

/// First `ServerMessage` body in a send batch, NUL-trimmed to a String.
pub(super) fn reply_text(sends: &[Send]) -> Option<String> {
    sends.iter().find_map(|s| match &s.packet {
        Outbound::ServerMessage { text, .. } => {
            let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
            Some(String::from_utf8_lossy(&text[..end]).into_owned())
        }
        _ => None,
    })
}

pub(super) fn run_pickup(h: &mut Harness, player: u32, pickup: u32, behavior: PickupBehavior, model: u32) -> Vec<Send> {
    let it = PickupInteracted {
        player: PlayerId(player),
        pickup: PickupId(pickup),
        behavior,
        model,
    };
    h.run_in_dispatch(|h| h.dispatch_pickup_interact(&it)).1
}

pub(super) fn run_event(h: &mut Harness, dispatch: impl FnOnce(&ResourceHost)) -> Vec<Send> {
    h.run_in_dispatch(|h| dispatch(h)).1
}

// The id in a "<what> <id> (model <m>) spawned" reply.
pub(super) fn spawned_id(sends: &[Send]) -> u32 {
    let text = reply_text(sends).expect("a spawn reply");
    text.split_whitespace()
        .nth(1)
        .and_then(|id| id.parse().ok())
        .unwrap_or_else(|| panic!("no id in {text:?}"))
}
