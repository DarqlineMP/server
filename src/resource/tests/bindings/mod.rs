//! `dlmp` binding tests: scripts run in a real VM against a `Session`, one file per domain of the facade plus the cross-cutting dispatch and lifecycle rules.

use super::{start_probed, start_with_probe};
use crate::event::GameEvent;
use crate::protocol::{Inbound, Outbound, PROTOCOL_VERSION};
use crate::resource::ResourceHost;
use crate::sdk::PlayerId;
use crate::session::Session;
use crate::test_support::{connect, drain, nm_at};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

mod body;
mod camera;
mod dialogs;
mod editing;
mod elements;
mod events;
mod hud;
mod input;
mod lifecycle;
mod map_editor;
mod players;
mod server;
mod vehicles;
mod voice;
mod weapons;
mod world;

// Peer `n` on its own loopback host, so a ban of one IP touches no other peer.
fn host_addr(n: u8) -> SocketAddr {
    format!("127.0.0.{n}:5555").parse().expect("addr")
}

/// Drives the player through PreSpawn into Spawned (gamemode-armed spawn + RequestSpawn pull).
fn spawn_player(session: &mut Session, a: SocketAddr, id: u32) {
    let sp = session.api().spawn_point();
    session.api().spawn_player(PlayerId(id), sp, 9, 1).expect("arm spawn");
    session.handle(Inbound::RequestSpawn, a);
    assert!(session.api().player(PlayerId(id)).expect("player").spawned);
}
