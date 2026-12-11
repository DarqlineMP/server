use super::*;
use crate::protocol::Outbound;
use crate::protocol::{AMMO_CLIP_UNSET, DEFAULT_FIGHTING_STYLE, Inbound, PROTOCOL_VERSION};
use crate::session::Session;
use crate::test_support::{addr, connect, drain, nm_at, session};
use std::net::SocketAddr;
use std::time::Duration;

use super::body::is_allowed_walking_style;
use super::players::{ALLOWED_DRESSED_SKINS, ALLOWED_SKINS, ALLOWED_SPECIAL_SKINS};
use crate::protocol::{
    ANIM_NAME_LEN, CHAT_COLOR_DEFAULT, CHAT_LEN, CHAT_SEGMENTS, ChatSegment, DRIVEBY_ON_FOOT, DRIVEBY_WEAPON_COUNT,
    GARAGE_COUNT, KICK_REASON_LEN, MAX_ANIM_SPEED, MAX_AREA, MAX_DRIVEBY_INTERVAL_MS, MAX_MINUTE_MS, MAX_MONEY,
    MAX_VITAL_SET, MAX_WEAPON_AMMO, MAX_WEAPON_TYPE, MAX_WEATHER, MIN_DRIVEBY_INTERVAL_MS, NAME_LEN,
    PLAYER_COLOR_DEFAULT, SPECIAL_ACTION_CARRY, SPECIAL_ACTION_DANCE1, SPECIAL_ACTION_DANCE2, SPECIAL_ACTION_DANCE3,
    SPECIAL_ACTION_DANCE4, SPECIAL_ACTION_HANDS_UP, SPECIAL_ACTION_JETPACK, SPECIAL_ACTION_PHONE, UiTheme,
};
use crate::roster::{euler_of_rotation, rotation_of_euler};

mod body;
mod hud;
mod players;
mod server;
mod vehicles;
mod weapons;
mod world;

// A player in a life the server counts: spawned, its first frame of the life taken. Returns its token.
fn live(s: &mut Session, a: SocketAddr) -> u64 {
    let token = connect(s, a).token;
    let id = s
        .api()
        .players()
        .iter()
        .find(|p| p.name == nm_at(a))
        .expect("connected")
        .id;
    let sp = s.api().spawn_point();
    s.api().spawn_player(id, sp, 9, 1).expect("arm spawn");
    s.handle(Inbound::RequestSpawn, a);
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: crate::protocol::Frame {
                hp: 100.0,
                ..Default::default()
            },
        },
        a,
    );
    token
}

// The null-padded reason field a KickNotify should carry.
fn reason_buf(r: &str) -> [u8; KICK_REASON_LEN] {
    let mut b = [0u8; KICK_REASON_LEN];
    b[..r.len()].copy_from_slice(r.as_bytes());
    b
}

// The (recipient, sender id, name, text) of each ChatMessage in a batch, ordered by recipient address.
fn chat_lines(sends: &[Send]) -> Vec<(SocketAddr, u32, [u8; NAME_LEN], [u8; CHAT_LEN])> {
    let mut lines: Vec<_> = sends
        .iter()
        .map(|s| match s.packet {
            Outbound::ChatMessage { id, name, ref text, .. } => (s.to[0], id, name, **text),
            ref other => panic!("expected ChatMessage, got {other:?}"),
        })
        .collect();
    lines.sort_by_key(|line| line.0);
    lines
}

// A vehicle at `pos` with fixed visual fields (model 411, heading 90, colors 3/126).
fn vehicle_at(pos: [f32; 3]) -> VehicleSpec {
    VehicleSpec {
        model: 411,
        pos,
        heading: 90.0,
        colors: [3, 126],
        clockwise: true,
        variant: None,
        dirt: None,
    }
}
