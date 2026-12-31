use super::inbound::combat::{MAX_BODY_PART, MIN_THROW_INTERVAL, projectile_forward};
use super::*;
use crate::event::{
    DisconnectReason, MenuEvent, MenuEventKind, PickupInteracted, PlayerChat, PlayerCommand, PlayerDamage, PlayerPause,
    PlayerProjectileCreate, PlayerRemoteExit, PlayerStreamChange, PlayerWeaponFire, PlayerWeaponReload,
    PlayerWeaponSwitch, RemoteExitReason, ShotTarget, SpectateLoss, VehicleDeath, VehicleDeathCause,
    VehicleSyncerChange,
};
use crate::ids::{ObjectId, PickupId};
use crate::pickups::{PickupBehavior, PickupSpec};
use crate::players::PlayerLifeState;
use crate::protocol::OCCUPANCY_ENTER;
use crate::protocol::{
    CAMERA_FIXED, CAMERA_OWN, CAMERA_SPECTATE, CAMERA_SPECTATE_VEHICLE, CHAT_LEN, DEFAULT_DEATH_POSE,
    DEFAULT_FIGHTING_STYLE, DEFAULT_GRAVITY, DIALOG_INPUT, DIALOG_LIST, DIALOG_NO_ITEM, DamageReportBody, FRAME_KEYS,
    Frame, Inbound, JET_STRAFE_MAX, KEY_AIM, KEY_FIRE, MAX_EXTINGUISH_RADIUS, MAX_FIRE_SIZE, MAX_SPECIAL_ACTION,
    MAX_VITAL_SET, MENU_INPUT_HOVER, MIN_FIRE_SIZE, NO_AIM_TARGET, NO_PLAYER, PLAYER_COLOR_DEFAULT, PlayerTraits, Ray,
    SPECIAL_ACTION_DANCE1, SPECIAL_ACTION_DANCE3, SPECIAL_ACTION_HANDS_UP, SPECIAL_ACTION_JETPACK, SPECIAL_ACTION_NONE,
    SPECIAL_ACTION_PHONE, ShotHit, ShotRewind, VehicleDamageStatus, VehicleState, WEAPON_EXPLOSION,
};
use crate::reliable::RELIABLE_RTO_MIN;
use crate::roster::gen_of;
use crate::roster::{DamageClaim, DamageOutcome, STEPS_PER_SECOND};
use crate::roster::{
    FIRE_EDGE_INTERVAL, FROZEN_REACH, FROZEN_RISE, FROZEN_SEATED_REACH, MAX_PLAYERS, MIN_RESPAWN_TIME,
    PAUSE_EDGE_INTERVAL, PHYSICS_ACK_GRACE, PHYSICS_PENDING_MAX, PHYSICS_SEND_LIMIT, STEALTH_KILL_VICTIM_WINDOW,
    VEHICLE_KILL_DEATH_WINDOW, VEHICLE_MIN_BURN, skin_for, variant_for,
};
use crate::sdk::{
    ApiError, CameraView, EffectScope, MAX_CAMERA_COORD, MAX_CAMERA_TRANSITION_MS, PlayerStat, SpecialAction,
};
use crate::sdk::{ProjectileSpec, RemoteEnterRequest, SatchelDetonateRequest, VehicleEnterRequest, VehicleId};
use crate::test_support::{addr, deliver_departures, drain, join, name_field, nm_at, session, test_frame};
use crate::vehicle_models;
use crate::world_scope::WorldScope;
use std::time::{Duration, Instant};

mod actor_combat;
mod actors;
mod animations;
mod bundles;
mod carriers;
mod clothing;
mod colshape_crossings;
mod controls;
mod damage;
mod damage_proof;
mod dirt;
mod draw_distances;
mod effects;
mod entity_textures;
mod frame;
mod ghosts;
mod handshake_protection;
mod idle;
mod idle_respawn;
mod lifecycle;
mod model_changes;
mod model_hours;
mod model_physics;
mod moving_parts;
mod physics;
mod pickups;
mod player;
mod presentation;
mod projectiles;
mod rc;
mod resource_models;
mod shots;
mod sounds;
mod step_time;
mod streaming;
mod surface_properties;
mod towing;
mod variants;
mod vehicle_damage_proof;
mod vehicle_gravity;
mod vehicles;
mod views;
mod voice;
mod waypoint;
mod wheel_contact;
mod world_elements;
mod world_weapons;

// Kills `a`'s player via the reliable DeathReport — the SOLE death-commit path (ADR 0017), as the connection's first
// reliable C->S event (event_id 1); a later death is `kill_as_event`.
fn kill(s: &mut Session, a: SocketAddr) {
    kill_as_event(s, a, 1);
}

// The death report as event `event_id` of the client's reliable lane: a later life's death is a later event.
fn kill_as_event(s: &mut Session, a: SocketAddr, event_id: u32) {
    s.handle(
        Inbound::DeathReport {
            event_id,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        a,
    );
}

// The relayed frame of the player at addr(1) for one PlayerSync.
fn frozen_relay(s: &mut Session, seq: u32, frame: Frame) -> Option<Frame> {
    s.handle(Inbound::PlayerSync { seq, frame }, addr(1))
        .iter()
        .find_map(|sd| match sd.packet {
            Outbound::RemotePlayerSync { frame, .. } => Some(frame),
            _ => None,
        })
}

// A CHAT_LEN text field from a short string (null-padded).
fn chat_text(s: &str) -> [u8; CHAT_LEN] {
    let mut t = [0u8; CHAT_LEN];
    t[..s.len()].copy_from_slice(s.as_bytes());
    t
}

// The ChatMessage a recipient at `addr` got (None if it got none), from a batch of Sends.
fn chat_to(sends: &[Send], a: SocketAddr) -> Option<Outbound> {
    sends
        .iter()
        .find(|s| s.to == vec![a] && matches!(s.packet, Outbound::ChatMessage { .. }))
        .map(|s| s.packet.clone())
}

// Full chat path: `handle` acks and queues the sanitized line, then `route_chat` broadcasts uncancelled lines. With no
// resource host nothing cancels.
fn send_chat(s: &mut Session, event_id: u32, from: SocketAddr, text: [u8; CHAT_LEN]) -> Vec<Send> {
    let mut sends = s.handle(Inbound::ClientChat { event_id, text }, from);
    let chats = drain!(s, Chat);
    let mut api = s.api();
    for c in chats {
        sends.extend(api.broadcast_chat(c.id, &c.text));
    }
    sends
}

// The cumulative ack the sender at `addr` was replied (None if no ServerAck went to it).
fn server_ack_to(sends: &[Send], a: SocketAddr) -> Option<u32> {
    sends.iter().find_map(|s| match s.packet {
        Outbound::ServerAck { ack } if s.to == vec![a] => Some(ack),
        _ => None,
    })
}

// A core refusal of a Hello.
fn connect_reject(to: SocketAddr, reason: ConnectRefusal) -> Send {
    Send::one(
        to,
        Outbound::ConnectReject {
            reason,
            text: [0; CONNECT_REJECT_TEXT_LEN],
            ban_seconds: 0,
        },
    )
}

// A WeaponShot from the attacker, origin at the synced position, end a few units away (well within range).
fn shot(order: u32, weapon: u32) -> Inbound {
    Inbound::WeaponShot {
        order,
        weapon,
        start: [1.0, 2.0, 3.0],
        end: [10.0, 2.0, 3.0],
        props_rev: 0,
        hit: ShotHit::None,
    }
}

// A victim DamageReport naming attacker (atk_id, atk_token) for shot `order`/`weapon`.
fn report(seq: u32, atk_id: u32, atk_token: u32, order: u32, weapon: u32) -> Inbound {
    Inbound::DamageReport(DamageReportBody {
        damage_seq: seq,
        attacker_id: atk_id,
        attacker_token: atk_token,
        shot_order: order,
        weapon,
        body_part: 3,
        requested_damage: 25.0,
        applied_hp_delta: -25.0,
        applied_armor_delta: 0.0,
        hp_after: 75.0,
        armor_after: 50.0,
        vital_rev: 0,
        attacker_kind: 0,
    })
}

// Registers attacker (id 0, addr 1) + victim (id 1, addr 2), syncs both at the test frame's position so a shot
// passes the origin check and its ray passes by the victim (the victim's frame is seq 0, so a test's own seq 1 frame
// still moves it), gives the attacker weapon 24 with ammo (a shot must be backed by the server-owned inventory),
// and returns their tokens.
fn combat_pair(s: &mut Session) -> (u64, u64) {
    let atk = join(s, addr(1)).token;
    let vic = join(s, addr(2)).token;
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(1),
    );
    s.handle(
        Inbound::PlayerSync {
            seq: 0,
            frame: test_frame(),
        },
        addr(2),
    );
    s.api().give_weapon(PlayerId(0), 24, 100, true).expect("arm attacker");
    (atk, vic)
}

// The per-weapon cadence gap for the combat tests' weapon (24), just past its floor.
fn shot_gap() -> Duration {
    crate::weapons::hitscan_spec(24).unwrap().min_interval + Duration::from_millis(5)
}

fn sync(s: &mut Session, from: SocketAddr, seq: u32, frame: Frame) {
    s.handle(Inbound::PlayerSync { seq, frame }, from);
}

// A grenade throw on the reliable lane at the thrower's synced position, `event_id` the reliable stream id.
// `speed` is the throw velocity magnitude (put on the x axis; within MAX_PROJECTILE_SPEED for a valid throw).
fn throw(event_id: u32, speed: f32) -> Inbound {
    Inbound::ProjectileCreate {
        event_id,
        seen_event: 0,
        weapon: 16,
        origin: [1.0, 2.0, 3.0],
        velocity: [speed, 0.0, 0.0],
        forward: [0.0, 0.0, 0.0], // grenade: ballistic, no orientation synced
        from_vehicle: false,
        target: None,
    }
}

// Reuses `combat_pair` (thrower id 0 / observer id 1, synced position) and additionally arms the thrower with
// grenades (weapon 16) in the server-owned store — a throw must be inventory-backed like a shot. Returns the
// thrower token; the observer is addr(2).
fn thrower_pair(s: &mut Session) -> u64 {
    let (atk, _vic) = combat_pair(s);
    s.api().give_weapon(PlayerId(0), 16, 5, false).expect("give grenades");
    atk
}

// A satchel throw (weapon 39) on the reliable lane — an accepted one arms the detonate latch.
fn throw_satchel(event_id: u32) -> Inbound {
    throw_satchel_seen(event_id, 0)
}

// A satchel throw sent after the client received S->C events up to `seen_event`.
fn throw_satchel_seen(event_id: u32, seen_event: u32) -> Inbound {
    Inbound::ProjectileCreate {
        event_id,
        seen_event,
        weapon: 39,
        origin: [1.0, 2.0, 3.0],
        velocity: [0.5, 0.0, 0.0],
        forward: [0.0, 0.0, 0.0],
        from_vehicle: false,
        target: None,
    }
}

// combat_pair + arm the thrower with satchels (weapon 39) so a throw is inventory-backed. Returns the thrower token.
fn satchel_thrower_pair(s: &mut Session) -> u64 {
    let (atk, _vic) = combat_pair(s);
    s.api().give_weapon(PlayerId(0), 39, 5, false).expect("give satchels");
    atk
}

// A frame placed at `pos` facing `yaw` degrees, standing still and upright - the pose a stealth-kill victim
// must be in. `test_frame` deliberately is not usable here (it ducks and sprints).
fn stealth_frame(pos: [f32; 3], yaw: f32) -> Frame {
    Frame {
        pos,
        yaw,
        ducked: false,
        move_state: 1, // still
        ..test_frame()
    }
}

// Attacker id 0 at addr(1) standing BEHIND victim id 1 at addr(2), knife in hand. The victim faces +Y
// (yaw 0 => forward (0,1)), so a position at -Y is on its back. Returns (attacker token, victim token).
fn stealth_pair(s: &mut Session) -> (u64, u64) {
    let atk = join(s, addr(1)).token;
    let vic = join(s, addr(2)).token;
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: stealth_frame([0.0, -1.0, 0.0], 0.0),
        },
        addr(1),
    );
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: stealth_frame([0.0, 0.0, 0.0], 0.0),
        },
        addr(2),
    );
    s.api().give_weapon(PlayerId(0), 4, 1, true).expect("arm the knife");
    (atk, vic)
}

// Sets the game speed of the default world, long enough for the clients at addr(1) and addr(2) to run at nothing else.
fn set_speed(s: &mut Session, speed: f32) {
    let params = crate::sdk::WorldGameSpeedParams {
        speed,
        scope: WorldScope::default(),
    };
    s.api().set_world_game_speed(params).expect("room");
    let ack = |s: &mut Session| {
        for n in 1..=2 {
            s.handle(Inbound::ClientAck { ack: u32::MAX }, addr(n));
        }
    };
    ack(s);
    s.advance(Duration::from_millis(1100));
    // The first packet past the wait is the one that settles it.
    ack(s);
}

fn stealth_request(event_id: u32, target_id: u32, target_token: u32) -> Inbound {
    Inbound::StealthKillRequest {
        event_id,
        target_id,
        target_token,
    }
}

// A request and, as `event_dispatch` does with no handler refusing it, its resolution.
fn handle_stealth(s: &mut Session, request: Inbound, from: SocketAddr) -> Vec<Send> {
    let mut sends = s.handle(request, from);
    for kill in drain!(s, StealthKill) {
        sends.extend(s.api().resolve_stealth_kill(kill, true));
    }
    sends
}

// Every rejection path acks the reliable stream and relays nothing. Asserting that shape once keeps the
// per-rule tests short.
fn assert_rejected(sends: &[Send], from: SocketAddr, ack: u32) {
    assert_eq!(sends.len(), 1, "a rejected request must relay nothing");
    assert_eq!(sends[0].to, vec![from]);
    assert!(matches!(sends[0].packet, Outbound::ServerAck { ack: a } if a == ack));
}

// A detonator press on the reliable lane, resolved as `allowed` by the event: the ack, then what the resolution sent.
fn detonate(s: &mut Session, event_id: u32, from: SocketAddr, allowed: bool) -> Vec<Send> {
    let mut sends = s.handle(Inbound::SatchelDetonate { event_id }, from);
    for r in drain!(s, SatchelDetonation) {
        sends.extend(s.api().resolve_satchel_detonation(r, allowed));
    }
    sends
}

// combat_pair + `weapon` in the attacker's store, the victim synced beside the attacker. Returns (attacker token,
// victim token).
fn area_pair(s: &mut Session, weapon: u32, ammo: u32) -> (u64, u64) {
    let (atk, vic) = combat_pair(s);
    s.api()
        .give_weapon(PlayerId(0), weapon, ammo, false)
        .expect("arm attacker");
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(2),
    );
    (atk, vic)
}

// The victim's (id 1, addr 2) report of area damage `weapon` (51 or 37) naming attacker 0.
fn area_report(s: &mut Session, atk: u32, seq: u32, weapon: u32) -> bool {
    s.handle(report(seq, 0, atk, 0, weapon), addr(2));
    s.last_damage_seq(&addr(2)) == seq
}

// A vehicle of `model` at the combat pair's position with the attacker (id 0) in the driver's seat.
fn armed_vehicle(s: &mut Session, model: u16) -> u32 {
    let vid = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model,
            pos: test_frame().pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    s.api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(vid), 0)
        .expect("seat the driver");
    vid
}

fn vshot(order: u32, vehicle_id: u32, used: &[Ray]) -> Inbound {
    let mut rays = [([0.0; 3], [0.0; 3]); crate::protocol::MAX_VEHICLE_SHOT_RAYS];
    rays[..used.len()].copy_from_slice(used);
    Inbound::VehicleShot {
        order,
        vehicle_id,
        count: used.len() as u8,
        rays,
        props_rev: 0,
    }
}

// The rays from the vehicle at [1,2,3] along +x past the victim, as the combat pair stands.
const GUN_RAY: Ray = ([1.0, 2.0, 3.0], [40.0, 2.0, 3.0]);

const SIDE_GUN_RAY: Ray = ([1.5, 2.0, 3.0], [40.5, 2.0, 3.0]);

fn vehicle_shot_gap(model: u16) -> Duration {
    vehicle_models::vehicle_weapon(model).unwrap().min_interval + Duration::from_millis(5)
}

fn launch(event_id: u32, weapon: u32, origin: [f32; 3]) -> Inbound {
    Inbound::ProjectileCreate {
        event_id,
        seen_event: 0,
        weapon,
        origin,
        velocity: [0.5, 0.0, 0.0],
        forward: [1.0, 0.0, 0.0],
        from_vehicle: false,
        target: None,
    }
}

// The relayed frame of id 0 in `sends`.
fn relayed_frame(sends: &[Send]) -> Frame {
    sends
        .iter()
        .find_map(|snd| match snd.packet {
            Outbound::RemotePlayerSync { id: 0, frame, .. } => Some(frame),
            _ => None,
        })
        .expect("frame relayed")
}

// Puts the players in one new team.
// The traits of player `subject` the last `PlayerTraits` among `sends` gives `viewer`.
fn traits_to(sends: &[Send], viewer: SocketAddr, subject: u32) -> Option<PlayerTraits> {
    sends
        .iter()
        .rev()
        .filter(|sd| sd.to.contains(&viewer))
        .find_map(|sd| match sd.packet {
            Outbound::PlayerTraits { id, traits, .. } if id == subject => Some(traits),
            _ => None,
        })
}

// A frame of `from`, then the tick that tells its viewers what changed.
fn sync_and_tick(s: &mut Session, from: SocketAddr, seq: u32, frame: Frame) -> Vec<Send> {
    let mut sends = s.handle(Inbound::PlayerSync { seq, frame }, from);
    sends.extend(s.tick());
    sends
}

fn one_team(s: &mut Session, ids: &[u32], friendly_fire: bool) -> crate::sdk::TeamId {
    let team = s.api().add_team("red", 0xFF0000, friendly_fire).expect("team");
    for &id in ids {
        s.api().set_player_team(PlayerId(id), Some(team)).expect("member");
    }
    team
}

fn claim(seq: u32, attacker_token: u32, weapon: u32, shot_order: u32) -> DamageClaim {
    DamageClaim {
        seq,
        attacker_id: 0,
        attacker_token,
        weapon,
        shot_order,
        body_part: 3,
        lethal: false,
    }
}

// A victim's environmental DamageReport: no attacker, cause `weapon`, 25 hp lost.
fn env_report(seq: u32, weapon: u32) -> Inbound {
    Inbound::DamageReport(DamageReportBody {
        damage_seq: seq,
        attacker_id: NO_PLAYER,
        attacker_token: 0,
        shot_order: 0,
        weapon,
        body_part: 3,
        requested_damage: 25.0,
        applied_hp_delta: -25.0,
        applied_armor_delta: 0.0,
        hp_after: 75.0,
        armor_after: 0.0,
        vital_rev: 0,
        attacker_kind: 0,
    })
}

// Give the attacker (id 0) a melee weapon in the server-owned store so a melee report clears the inventory gate.
fn arm_melee(s: &mut Session, weapon: u32) {
    s.api().give_weapon(PlayerId(0), weapon, 1, true).expect("arm melee");
}

// Sync the victim (id 1) next to the attacker ([1,2,3], from combat_pair's attacker frame) so a melee report
// is within reach. A fresh player's server-side position seeds to the spawn point until its first sync, so the
// victim must actually be positioned near the attacker for the proximity gate (as in a real melee).
fn sync_victim_close(s: &mut Session) {
    let mut f = test_frame();
    f.pos = [1.0, 2.0, 3.0];
    s.handle(Inbound::PlayerSync { seq: 1, frame: f }, addr(2));
}

// The active flag of a PickupSync for `pickup_id` sent to `a` (None if none). active=false = removal.
fn pickup_sync_to(sends: &[Send], a: SocketAddr, pickup_id: u32) -> Option<bool> {
    sends.iter().find_map(|s| match s.packet {
        Outbound::PickupSync {
            pickup_id: pid, active, ..
        } if pid == pickup_id && s.to == vec![a] => Some(active),
        _ => None,
    })
}

// Registers a player (id 0, addr 1), syncs its position to test_frame's pos so a nearby pickup touch passes,
// and returns its token. (Its first C->S reliable event_id is therefore 1.)
fn touch_player(s: &mut Session) -> u64 {
    let tok = join(s, addr(1)).token;
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(), // pos [1,2,3]
        },
        addr(1),
    );
    tok
}

// Sends an in-range PickupTouch from addr(1) for `pid` at reliable `event_id` and returns the resulting Sends.
fn touch(s: &mut Session, event_id: u32, pid: u32) -> Vec<Send> {
    s.handle(
        Inbound::PickupTouch {
            event_id,
            pickup_id: pid,
        },
        addr(1),
    )
}

// Feeds one PlayerSync moving `a`'s player to `pos` (its server-known position; the streaming distance filter
// reads it). Reuses test_frame's other fields. The reconcile happens on the next tick, not here.
fn sync_pos(s: &mut Session, seq: u32, a: SocketAddr, pos: [f32; 3]) {
    let mut f = test_frame();
    f.pos = pos;
    s.handle(Inbound::PlayerSync { seq, frame: f }, a);
}

// An Infernus (driver + 1 passenger) at the default spawn, so every join().token'd player has it streamed.
fn infernus_at_spawn(s: &mut Session) -> u32 {
    let pos = s.api().spawn_point().pos;
    infernus_at(s, pos)
}

fn infernus_at(s: &mut Session, pos: [f32; 3]) -> u32 {
    vehicle_of_at(s, 411, pos)
}

fn vehicle_of_at(s: &mut Session, model: u16, pos: [f32; 3]) -> u32 {
    s.api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model,
            pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0
}

fn enter(s: &mut Session, a: SocketAddr, event_id: u32, vehicle_id: u32, seat: u8) -> Vec<Send> {
    let mut sends = request_enter(s, a, event_id, vehicle_id, seat);
    // No resource refuses: a free seat is taken at once, a jack stays pending.
    let (jacks, plain): (Vec<_>, Vec<_>) = drain!(s, VehicleEnter).into_iter().partition(|r| r.jacked.is_some());
    for r in jacks {
        s.push_event(GameEvent::VehicleEnter(r));
    }
    for r in plain {
        sends.extend(s.api().resolve_vehicle_enter(r, true));
    }
    sends
}

// A `VehicleEnter` alone: a seat it may take waits in `vehicle_enters`.
fn request_enter(s: &mut Session, a: SocketAddr, event_id: u32, vehicle_id: u32, seat: u8) -> Vec<Send> {
    s.handle(
        Inbound::VehicleEnter {
            event_id,
            vehicle_id,
            seat,
        },
        a,
    )
}

// The (recipient, player, seat, kind) of every VehicleOccupancy in `sends`.
fn occupancy(sends: &[Send]) -> Vec<(SocketAddr, u32, u8, u8)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::VehicleOccupancy {
                player_id, seat, kind, ..
            } => Some((s.to[0], player_id, seat, kind)),
            _ => None,
        })
        .collect()
}

// Sends a vehicle frame with the next seq of this test (a client numbers them monotonically).
fn vehicle_frame(s: &mut Session, a: SocketAddr, vehicle_id: u32, state: VehicleState) -> Vec<Send> {
    thread_local!(static SEQ: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    let seq = SEQ.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    vehicle_frame_seq(s, a, vehicle_id, seq, state)
}

fn vehicle_frame_seq(s: &mut Session, a: SocketAddr, vehicle_id: u32, seq: u32, state: VehicleState) -> Vec<Send> {
    s.handle(Inbound::VehicleFrame { seq, vehicle_id, state }, a)
}

// A driving state at `pos` facing heading 90 degrees (a 90-degree rotation about +z: forward = (-1, 0, 0)).
fn driving_state(pos: [f32; 3]) -> VehicleState {
    let half = std::f32::consts::FRAC_PI_4;
    VehicleState {
        pos,
        rot: [0.0, 0.0, half.sin(), half.cos()],
        move_speed: [-0.5, 0.0, 0.0],
        turn_speed: [0.0, 0.0, 0.01],
        raw_steer: 0.25,
        steer: 0.1,
        gas: 1.0,
        brake: 0.0,
        flags: 0,
        health: 1000.0,
        epoch: 0,
        doors: [0; 6],
        lean: 0.0,
        lean_angle: 0.0,
        pedal: 0.0,
        hop: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        throttle: 0.0,
        rotor: 0.0,
        part: 0,
        gear: 0,
        health_rev: 0,
        turret_yaw: 0.0,
        turret_pitch: 0.0,
        rail: 0.0,
        rail_speed: 0.0,
        track: 0,
        rope: 0.0,
        siren_rev: 0,
        nitro: 1.0,
        hydraulics: 0,
        hydraulic_axes: [0, 0],
        pose_rev: 0,
        gear_rev: 0,
        turret_rev: 0,
        part_rev: 0,
        wheels: 0,
    }
}

// The (recipient, vehicle, active) of every VehicleSyncer in `sends`.
fn syncer_changes(sends: &[Send]) -> Vec<(SocketAddr, u32, bool)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::VehicleSyncer { vehicle_id, active, .. } => Some((s.to[0], vehicle_id, active)),
            _ => None,
        })
        .collect()
}

fn offset_from_spawn(s: &mut Session, dx: f32) -> [f32; 3] {
    let mut p = s.api().spawn_point().pos;
    p[0] += dx;
    p
}

fn explode(s: &mut Session, a: SocketAddr, event_id: u32, vehicle_id: u32, epoch: u8) -> Vec<Send> {
    die(
        s,
        a,
        event_id,
        vehicle_id,
        epoch,
        crate::protocol::VEHICLE_DEATH_EXPLODED,
    )
}

fn die(s: &mut Session, a: SocketAddr, event_id: u32, vehicle_id: u32, epoch: u8, cause: u8) -> Vec<Send> {
    // A vehicle that burned out: the explosion gate has its own tests.
    if cause == crate::protocol::VEHICLE_DEATH_EXPLODED {
        s.burn_vehicle_for_test(vehicle_id);
        s.advance(VEHICLE_MIN_BURN);
    }
    s.handle(
        Inbound::VehicleExplode {
            event_id,
            vehicle_id,
            epoch,
            cause,
            attacker: None,
        },
        a,
    )
}

// The (recipient, vehicle, epoch) of every VehicleDeath in `sends`.
fn vehicle_deaths(sends: &[Send]) -> Vec<(SocketAddr, u32, u8)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::VehicleDeath { vehicle_id, epoch, .. } => Some((s.to[0], vehicle_id, epoch)),
            _ => None,
        })
        .collect()
}

const KILL_CAR_POS: [f32; 3] = [20.0, 2.0, 3.0];

// The relayed state of every RemoteVehicleFrame in `sends`.
fn relayed_states(sends: &[Send]) -> Vec<VehicleState> {
    sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::RemoteVehicleFrame { state, .. } => Some(state),
            _ => None,
        })
        .collect()
}

fn vehicle_of(s: &mut Session, model: u16, pos: [f32; 3]) -> u32 {
    s.api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model,
            pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0
}

fn tow(s: &mut Session, a: SocketAddr, event_id: u32, trailer: (u32, u8), tractor: Option<(u32, u8)>) -> Vec<Send> {
    s.handle(
        Inbound::VehicleTow {
            event_id,
            trailer,
            tractor,
        },
        a,
    )
}

fn winch(s: &mut Session, a: SocketAddr, event_id: u32, vehicle: (u32, u8), heli: Option<(u32, u8)>) -> Vec<Send> {
    s.handle(
        Inbound::VehicleWinch {
            event_id,
            vehicle,
            heli,
        },
        a,
    )
}

// area_pair with `weapon`, and the victim (id 1, addr 2) driving a car at KILL_CAR_POS (its enter is event 1).
// Returns (attacker token, driver token, vehicle).
fn vehicle_kill_pair(s: &mut Session, weapon: u32) -> (u64, u64, u32) {
    let (atk, drv) = area_pair(s, weapon, 5);
    let vid = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos: KILL_CAR_POS,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    // Walks up to the car first: a player gets in only from beside it.
    sync_pos(s, 2, addr(2), [KILL_CAR_POS[0] - 2.0, KILL_CAR_POS[1], KILL_CAR_POS[2]]);
    enter(s, addr(2), 1, vid, 0);
    (atk, drv, vid)
}

// The driver's report (event 2) that its copy blew up, naming `attacker`.
fn explode_by(s: &mut Session, vid: u32, cause: u8, attacker: Option<(u32, u32)>) -> Vec<Send> {
    s.burn_vehicle_for_test(vid);
    s.advance(VEHICLE_MIN_BURN);
    s.handle(
        Inbound::VehicleExplode {
            event_id: 2,
            vehicle_id: vid,
            epoch: 0,
            cause,
            attacker,
        },
        addr(2),
    )
}

fn m4_shot(order: u32, end: [f32; 3]) -> Inbound {
    Inbound::WeaponShot {
        order,
        weapon: 31,
        start: [1.0, 2.0, 3.0],
        end,
        props_rev: 0,
        hit: ShotHit::None,
    }
}

// The driver dies in the wreck (event 3); returns the committed death.
fn driver_dies(s: &mut Session) -> crate::sdk::PlayerDeath {
    s.handle(
        Inbound::DeathReport {
            event_id: 3,
            weapon: 51,
            anim_group: 0,
            anim: 15,
        },
        addr(2),
    );
    drain!(s, Death).pop().expect("the driver's death")
}

// Attacker (id 0, addr 1) at test_frame, the victim (id 1, addr 2) at `victim_pos`, a car at `car_pos` that the
// attacker enters in `seat`; returns the tokens. `seat` None leaves the attacker on foot.
fn ram_pair(s: &mut Session, victim_pos: [f32; 3], car_pos: [f32; 3], seat: Option<u8>) -> (u64, u64) {
    let (atk, vic) = combat_pair(s);
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: Frame {
                pos: victim_pos,
                ..test_frame()
            },
        },
        addr(2),
    );
    let vid = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model: 411,
            pos: car_pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    if let Some(seat) = seat {
        enter(s, addr(1), 1, vid, seat);
        if seat == 0 {
            vehicle_frame(s, addr(1), vid, driving_state(car_pos));
            s.drive_vehicle_for_test(vid, 25.0);
        }
    }
    (atk, vic)
}

// The attacker (id 0, armed only with weapon 24) in seat `seat` of a `model` at test_frame (its enter is event 1),
// the observer (id 1) beside it. Returns the attacker token.
fn aircraft_pair(s: &mut Session, model: u16, seat: u8) -> u64 {
    let (atk, _) = combat_pair(s);
    let vid = s
        .api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model,
            pos: test_frame().pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0;
    enter(s, addr(1), 1, vid, seat);
    atk
}

fn damage(
    s: &mut Session,
    a: SocketAddr,
    event_id: u32,
    vehicle_id: u32,
    epoch: u8,
    status: VehicleDamageStatus,
) -> Vec<Send> {
    // From a copy that took the gamemode's latest damage set.
    let damage_rev = s.api().vehicle_damage_rev(VehicleId(vehicle_id));
    s.handle(
        Inbound::VehicleDamage {
            event_id,
            vehicle_id,
            epoch,
            status,
            damage_rev,
        },
        a,
    )
}

// The relayed states of `vid` in `sends`.
fn relayed(sends: &[Send], vid: u32) -> Vec<VehicleState> {
    sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::RemoteVehicleFrame { vehicle_id, state, .. } if vehicle_id == vid => Some(state),
            _ => None,
        })
        .collect()
}

// The recipients of every packet in `sends` matching `pred`, sorted.
fn recipients(sends: &[Send], pred: impl Fn(&Outbound) -> bool) -> Vec<SocketAddr> {
    let mut to: Vec<SocketAddr> = sends
        .iter()
        .filter(|snd| pred(&snd.packet))
        .flat_map(|snd| snd.to.clone())
        .collect();
    to.sort();
    to
}

// An untimed looped animation, so it is still current when a stream-in replays it.
fn looped_anim() -> crate::sdk::AnimationParams {
    crate::sdk::AnimationParams {
        delta: 4.1,
        looped: true,
        lock_x: false,
        lock_y: false,
        freeze: false,
        time_ms: 0,
        interruptable: true,
        retain_state: false,
    }
}

fn nametags(sends: &[Send]) -> Vec<(SocketAddr, u32, bool)> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::PlayerNametag { id, shown, .. } => Some((snd.to[0], id, shown)),
            _ => None,
        })
        .collect();
    out.sort();
    out
}

fn hidden_to(sends: &[Send], id: u32) -> Vec<SocketAddr> {
    recipients(
        sends,
        |p| matches!(p, Outbound::PlayerStreamOut { id: i, .. } if *i == id),
    )
}

// Moves a player by a frame; the tick reconciles.
fn walk(s: &mut Session, a: SocketAddr, seq: u32, pos: [f32; 3]) -> Vec<Send> {
    let frame = Frame { pos, ..test_frame() };
    s.handle(Inbound::PlayerSync { seq, frame }, a);
    s.tick()
}

// Two players standing at test_frame()'s position and an RC of `model` 5 m from them, streamed to both.
fn rc_setup(model: u16) -> (Session, [u64; 2], u32) {
    let mut s = session();
    let toks = [join(&mut s, addr(1)).token, join(&mut s, addr(2)).token];
    for i in 0..toks.len() {
        s.handle(
            Inbound::PlayerSync {
                seq: 1,
                frame: test_frame(),
            },
            addr(i as u16 + 1),
        );
    }
    let rc = add_rc(&mut s, model);
    (s, toks, rc)
}

fn add_rc(s: &mut Session, model: u16) -> u32 {
    let mut pos = test_frame().pos;
    pos[0] += 5.0;
    s.api()
        .add_vehicle(crate::vehicles::VehicleSpec {
            model,
            pos,
            heading: 0.0,
            colors: [1, 1],
            clockwise: true,
            variant: None,
            dirt: None,
            damage_proof: false,
        })
        .expect("valid vehicle")
        .0
        .0
}

fn rc_state(pos: [f32; 3]) -> VehicleState {
    VehicleState {
        pos,
        ..driving_state(pos)
    }
}

fn remote_enter(s: &mut Session, a: SocketAddr, event_id: u32, vehicle_id: u32) -> Vec<Send> {
    s.handle(Inbound::VehicleRemoteEnter { event_id, vehicle_id }, a)
}

// A world held to the limits: two spawned players at `at`, the second watching, in one scope.
fn strict_pair(at: [f32; 3]) -> (Session, u64, u64) {
    let mut s = session();
    s.enable_strict_checks();
    let a = join(&mut s, addr(1)).token;
    let b = join(&mut s, addr(2)).token;
    s.place_for_test(&addr(1), at);
    s.place_for_test(&addr(2), at);
    send_frame(&mut s, addr(2), 1, frame_at(at));
    s.tick();
    (s, a, b)
}

fn frame_at(pos: [f32; 3]) -> Frame {
    Frame {
        pos,
        vel: [0.0; 3],
        hp: 100.0,
        armor: 0.0,
        ..test_frame()
    }
}

fn send_frame(s: &mut Session, a: SocketAddr, seq: u32, frame: Frame) -> Vec<Send> {
    s.handle(Inbound::PlayerSync { seq, frame }, a)
}

fn suspicions(s: &mut Session) -> Vec<(u32, &'static str)> {
    drain!(s, Suspicion)
        .iter()
        .map(|f| (f.player.0, f.class.name()))
        .collect()
}

fn relayed_pos(sends: &[Send]) -> Option<[f32; 3]> {
    sends.iter().find_map(|snd| match snd.packet {
        Outbound::RemotePlayerSync { frame, .. } => Some(frame.pos),
        _ => None,
    })
}

const ORIGIN: [f32; 3] = [100.0, 100.0, 20.0];
