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
mod entrances;
mod events;
mod hud;
mod input;
mod lifecycle;
mod map_editor;
mod players;
mod scenario;
mod server;
mod shops;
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

/// A resource directory of one script, for the map functions that need a folder.
pub(super) fn map_resource(tag: &str, script: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("dlmp_map_{}", std::process::id()))
        .join(tag);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{tag}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n"),
    )
    .expect("fixture");
    std::fs::write(dir.join("s.lua"), script).expect("fixture");
    dir
}

/// Evaluates `code` in the resource's VM within a dispatch; a Lua error fails the test.
pub(super) fn eval(h: &mut crate::test_support::Harness, id: crate::resource::ResourceId, code: &str) -> bool {
    h.run_in_dispatch(|h| {
        h.vm_of(id)
            .expect("vm")
            .load(code)
            .eval::<bool>()
            .unwrap_or_else(|e| panic!("{code}: {e}"))
    })
    .0
}
