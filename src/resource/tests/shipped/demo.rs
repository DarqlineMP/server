//! The shipped demo gamemode: the hub, spawn and respawn policy, loadout, pickups, score and chat, the garage, the
//! routes, the intercept and the records.

use crate::event::PlayerDeath;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedReceiver;

use super::super::super::{ResourceHost, ResourceId};
use super::super::auth_runtime::{credential_hello, hello, hello_packet, packet, secret_of};
use super::super::storage_runtime::{settle, with_storage};
use super::{
    DEMO_SPAWN, host_addr, reply_text, run_chat, run_command, run_event, run_pickup, set_vital, start_shipped,
};
use crate::event::{CheckpointEvent, MenuEvent, MenuEventKind};
use crate::protocol::{Frame, Inbound, Outbound};
use crate::sdk::{
    CheckpointId, DialogResponse, PickupBehavior, PlayerId, PlayerVehicleChange, VehicleDeath, VehicleDeathCause,
    VehicleId,
};
use crate::session::{Send, Session};
use crate::storage::Completion;
use crate::test_support::{Harness, TempDir, connect, session};

// The demo's surface: the handlers of its modules, and /spawn, /city and /hub.
const DEMO_EVENT_HANDLERS: usize = 34;
const DEMO_COMMANDS: usize = 3;
// The score tables' and the one that starts the next intercept.
const DEMO_TIMERS: usize = 2;
// What the freeroam map places. Ids follow the map's order, which the editor keeps sorted by the document's ids:
// ls-armor, ls-deagle, ls-health, ...
const MAP_PICKUPS: usize = 9;
const MAP_VEHICLES: usize = 23;
const MAP_BLIPS: usize = 18;
const HEALTH_PICKUP: u32 = 3;
// The map's indoor point and its interior.
const HUB: [f32; 3] = [-27.312, -29.278, 1003.55];
const HUB_INTERIOR: i32 = 4;
const ROUTE_STEPS: usize = 5;
// The heist map's start, its yard, and a place past its bounds.
const HEIST_START: [f32; 3] = [2493.0, -1681.0, 12.3021];
const HEIST_YARD: [f32; 3] = [2477.0, -1667.0, 13.3];
const PAST_HEIST: [f32; 3] = [2100.0, -1668.0, 13.3];

// Where the map's cities lie.
fn in_san_fierro(pos: [f32; 3]) -> bool {
    pos[0] < -1000.0
}

fn in_las_venturas(pos: [f32; 3]) -> bool {
    pos[0] > 1000.0 && pos[1] > 500.0
}

fn in_los_santos(pos: [f32; 3]) -> bool {
    pos[0] > 0.0 && pos[1] < -1000.0
}

fn text_of(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn messages(sends: &[Send]) -> Vec<String> {
    sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::ServerMessage { text, .. } => Some(text_of(&text[..])),
            _ => None,
        })
        .collect()
}

fn notifications(sends: &[Send]) -> Vec<String> {
    sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::HudNotificationAdd { text, .. } => Some(text_of(&text[..])),
            _ => None,
        })
        .collect()
}

fn teleport(sends: &[Send]) -> Option<[f32; 3]> {
    sends.iter().find_map(|s| match s.packet {
        Outbound::TeleportPlayer { pos, .. } => Some(pos),
        _ => None,
    })
}

// Connects peer `n` and spawns it at DEMO_SPAWN, outside the resources.
fn spawn_peer(session: &mut Session, n: u8) -> u64 {
    let a = host_addr(n);
    let peer = connect(session, a);
    session
        .api()
        .spawn_player(peer.id, DEMO_SPAWN, 9, 1)
        .expect("arm connect spawn");
    session.handle(Inbound::RequestSpawn, a);
    session.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: Frame {
                pos: DEMO_SPAWN.pos,
                ..Default::default()
            },
        },
        a,
    );
    peer.token
}

/// A server running `accounts` and the demo on a storage of its own.
struct Demo {
    h: Harness,
    answers: UnboundedReceiver<Completion>,
    id: ResourceId,
    _dir: Option<TempDir>,
}

impl Demo {
    // Starts both resources on `h`, whose storage answers on `answers`. With `auth`, `accounts` decides who gets in.
    fn boot(mut h: Harness, answers: UnboundedReceiver<Completion>, auth: bool) -> Demo {
        if auth {
            h.session.set_auth(Some(Duration::from_secs(120)));
            h.host.set_auth_resource(Some("accounts".into()));
        }
        start_shipped(&mut h, "accounts");
        let id = start_shipped(&mut h, "demo");
        let mut demo = Demo {
            h,
            answers,
            id,
            _dir: None,
        };
        demo.settle();
        demo
    }

    // A guest server with nobody on it.
    fn new() -> Demo {
        let dir = TempDir::new("demo");
        let (h, answers) = with_storage(&dir.0);
        let mut demo = Demo::boot(h, answers, false);
        demo._dir = Some(dir);
        demo
    }

    // A guest server with `players` spawned at DEMO_SPAWN (peer n + 1 is player n), and their tokens.
    fn with_players(players: u8) -> (Demo, Vec<u64>) {
        let dir = TempDir::new("demo");
        let (mut h, answers) = with_storage(&dir.0);
        let tokens = (1..=players).map(|n| spawn_peer(&mut h.session, n)).collect();
        // No resource ran when they joined: their connect and spawn events are not the demo's to see later.
        while h.session.next_event().is_some() {}
        let mut demo = Demo::boot(h, answers, false);
        demo._dir = Some(dir);
        (demo, tokens)
    }

    fn settle(&mut self) -> Vec<Send> {
        settle(&mut self.h, &mut self.answers)
    }

    fn event(&mut self, dispatch: impl FnOnce(&ResourceHost)) -> Vec<Send> {
        let mut sends = run_event(&mut self.h, dispatch);
        sends.extend(self.settle());
        sends
    }

    fn command(&mut self, player: u32, text: &str) -> Vec<Send> {
        let (consumed, mut sends) = run_command(&mut self.h, player, text);
        assert!(consumed, "/{text} is the demo's");
        sends.extend(self.settle());
        sends
    }

    fn console(&mut self, line: &str) -> Vec<Send> {
        let mut sends = { self.h.run_in_dispatch(|h| h.dispatch_console_command(line)).1 };
        sends.extend(self.settle());
        sends
    }

    // The player picks the item `name` of its hub menu.
    fn select(&mut self, player: u32, name: &str) -> Vec<Send> {
        let menu = self
            .h
            .host
            .registries
            .borrow()
            .menus
            .iter()
            .rev()
            .find(|m| m.player == PlayerId(player))
            .expect("the player has a menu")
            .menu;
        let event = MenuEvent {
            player: PlayerId(player),
            menu,
            kind: MenuEventKind::Select(name.into()),
        };
        self.event(|h| h.dispatch_menu_event(&event))
    }

    // Lets `time` pass and runs the timers that came due.
    fn wait(&mut self, time: Duration) -> Vec<Send> {
        self.h.session.advance(time);
        let now = self.h.session.now();
        let mut sends = { self.h.tick_timers(now) };
        sends.extend(self.settle());
        sends
    }

    fn vehicles(&self) -> usize {
        self.h.host.owned_vehicle_count(self.id)
    }

    // The blips the demo holds beyond its map's.
    fn blips(&self) -> usize {
        let registries = self.h.host.registries.borrow();
        registries.owned.ids_of::<crate::sdk::BlipId>(self.id).len() - MAP_BLIPS
    }

    fn markers(&self) -> usize {
        let registries = self.h.host.registries.borrow();
        registries.owned.ids_of::<crate::sdk::MarkerId>(self.id).len()
    }

    // The checkpoints the demo holds for the player.
    fn checkpoints(&mut self, player: u32) -> Vec<CheckpointId> {
        let owned: Vec<CheckpointId> = self.h.host.registries.borrow().owned.ids_of(self.id);
        let api = self.h.session.api();
        owned
            .into_iter()
            .filter(|c| api.checkpoint_player(*c) == Some(PlayerId(player)))
            .collect()
    }

    // The player drives into its one checkpoint.
    fn enter_checkpoint(&mut self, player: u32) -> Vec<Send> {
        let checkpoints = self.checkpoints(player);
        assert_eq!(checkpoints.len(), 1, "player {player} has one checkpoint");
        let event = CheckpointEvent {
            player: PlayerId(player),
            checkpoint: checkpoints[0],
            entered: true,
        };
        self.event(|h| h.dispatch_checkpoint_event(&event))
    }

    // The vehicle created last.
    fn newest_vehicle(&mut self) -> VehicleId {
        let vehicles = self.h.session.api().vehicles();
        vehicles.into_iter().max_by_key(|v| v.0).expect("a vehicle")
    }

    // The player takes the wheel of the vehicle, as its own entry would.
    fn take_wheel(&mut self, player: u32, vehicle: VehicleId) -> Vec<Send> {
        self.h
            .session
            .api()
            .put_player_in_vehicle(PlayerId(player), vehicle, 0)
            .expect("seated");
        let change = PlayerVehicleChange {
            player: PlayerId(player),
            vehicle,
            seat: 0,
            entered: true,
            other: None,
        };
        self.event(|h| h.dispatch_player_vehicle_change(&change))
    }

    fn leave_wheel(&mut self, player: u32, vehicle: VehicleId) -> Vec<Send> {
        self.h
            .session
            .api()
            .remove_player_from_vehicle(PlayerId(player))
            .expect("unseated");
        let change = PlayerVehicleChange {
            player: PlayerId(player),
            vehicle,
            seat: 0,
            entered: false,
            other: None,
        };
        self.event(|h| h.dispatch_player_vehicle_change(&change))
    }

    // Player 0's client reports it at `pos`; the crossings reach the resources.
    fn walk(&mut self, seq: u32, pos: [f32; 3]) -> Vec<Send> {
        let frame = Frame {
            pos,
            ..Default::default()
        };
        self.h.session.handle(Inbound::PlayerSync { seq, frame }, host_addr(1));
        self.h.session.tick();
        let mut sends = crate::event_dispatch::lifecycle(&mut self.h.session, &mut self.h.host);
        sends.extend(self.settle());
        sends
    }

    fn world_of(&mut self, player: u32) -> u32 {
        self.h
            .session
            .api()
            .player(PlayerId(player))
            .expect("player")
            .virtual_world
    }

    // Takes the player to the hub and starts its time trial, past the countdown to the start.
    fn start_trial(&mut self, player: u32) {
        self.command(player, "hub");
        self.select(player, "trial");
        self.wait(Duration::from_secs(3));
    }
}

#[test]
fn shipped_demo_starts_sets_spawn_and_owns_pickups() {
    // The whole demo gamemode loads from disk: its resource_start loads the freeroam map and declares the spawn override.
    let default_spawn = session().api().spawn_point();
    let mut demo = Demo::new();
    let id = demo.id;

    assert_ne!(
        DEMO_SPAWN.pos, default_spawn.pos,
        "demo point differs from the core default"
    );
    assert_eq!(
        demo.h.session.api().spawn_point(),
        DEMO_SPAWN,
        "resource_start set the override"
    );
    assert_eq!(
        demo.h.host.owned_pickup_count(id),
        MAP_PICKUPS,
        "the map's pickups are the resource's"
    );
    assert_eq!(
        demo.h.host.owned_vehicle_count(id),
        MAP_VEHICLES,
        "and so are its vehicles"
    );
    assert_eq!(demo.h.host.event_handler_count(id), DEMO_EVENT_HANDLERS);
    assert_eq!(demo.h.host.command_handler_count(id), DEMO_COMMANDS);
    assert_eq!(demo.h.host.timer_count(id), DEMO_TIMERS);
    assert_eq!(
        demo.h.host.registries.borrow().owned_actions_of(id),
        vec!["demo_score".to_string()],
        "its action's default key is free for a server"
    );
}

#[test]
fn collectible_interaction_consumes_and_heals() {
    // A touch on the health collectible consumes it (despawn PickupSync)
    // and applies the additive reward. The player's vital defaults to 0, below
    // the cap, so it collects.
    let (mut demo, _tokens) = Demo::with_players(1);
    let sends = run_pickup(&mut demo.h, 0, HEALTH_PICKUP, PickupBehavior::Collectible, 1240);
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::PickupSync { active: false, .. })),
        "the demo consumes the collectible"
    );
    assert!(
        sends.iter().any(|s| matches!(
            s.packet,
            Outbound::GiveHealth { amount, max, .. } if amount == 25.0 && max == 100.0
        )),
        "the health pickup grants additive health"
    );
}

#[test]
fn vital_pickup_declined_at_full_then_collected_below_cap() {
    let (mut demo, _) = Demo::with_players(1);
    set_vital(&mut demo.h.session, 100.0, 0.0);
    let declined = run_pickup(&mut demo.h, 0, HEALTH_PICKUP, PickupBehavior::Collectible, 1240);
    assert!(declined.is_empty(), "at full health the touch is declined");

    set_vital(&mut demo.h.session, 40.0, 0.0);
    let collected = run_pickup(&mut demo.h, 0, HEALTH_PICKUP, PickupBehavior::Collectible, 1240);
    assert!(
        collected
            .iter()
            .any(|s| matches!(s.packet, Outbound::PickupSync { active: false, .. }))
    );
    assert!(
        collected
            .iter()
            .any(|s| matches!(s.packet, Outbound::GiveHealth { .. }))
    );
}

#[test]
fn touch_on_unregistered_pickup_has_no_effect() {
    let (mut demo, _tokens) = Demo::with_players(1);
    let sends = run_pickup(&mut demo.h, 0, 9999, PickupBehavior::Collectible, 0);
    assert!(sends.is_empty());
}

#[test]
fn demo_chat_ping_replies_and_ordinary_chat_stays_in_the_senders_world() {
    // Smoke through the shipped demo: "!ping" gets a private "pong"; any other line goes as a chat line to the
    // sender's virtual world only. Both cancel the default broadcast.
    let (mut demo, _tokens) = Demo::with_players(1);
    connect(&mut demo.h.session, host_addr(2)); // id 1, same world
    connect(&mut demo.h.session, host_addr(3)); // id 2, moved away below
    demo.h
        .session
        .api()
        .set_virtual_world(PlayerId(2), 5)
        .expect("known id");

    let (cancelled, sends) = run_chat(&mut demo.h, 0, "!ping");
    assert!(cancelled, "!ping cancels the default broadcast");
    assert_eq!(
        reply_text(&sends).as_deref(),
        Some("pong"),
        "sender gets a private pong"
    );

    let (cancelled, sends) = run_chat(&mut demo.h, 0, "hello world");
    assert!(cancelled, "the demo sends the line itself");
    let mut recipients: Vec<_> = sends
        .iter()
        .filter(|s| matches!(s.packet, Outbound::ChatMessage { id: 0, .. }))
        .map(|s| s.to[0])
        .collect();
    recipients.sort();
    assert_eq!(
        recipients,
        vec![host_addr(1), host_addr(2)],
        "the sender's world, sender included"
    );
}

#[test]
fn player_death_records_decision_and_replies() {
    let (mut demo, _) = Demo::with_players(1);
    // Commit the death (the sole death-commit path) so the demo's set_respawn
    // runs in the dead state it requires.
    demo.h.session.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        host_addr(1),
    );
    // Unattributed death (killer None): the demo replies once to the victim (respawn message); the HUD gets the row.
    let sends = run_event(&mut demo.h, |h| {
        h.dispatch_player_death(&PlayerDeath {
            player: PlayerId(0),
            killer: None,
            actor: None,
            world_weapon: None,
            weapon: 24,
            body_part: 0,
        })
    });
    let replies = sends
        .iter()
        .filter(|s| matches!(s.packet, Outbound::ServerMessage { .. }));
    assert_eq!(replies.count(), 1, "the demo replies once");
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::HudKillFeedAdd {
            killer: [0, ..],
            cause: 24,
            ..
        }
    )));
}

#[test]
fn player_death_scores_kill_and_sends_kill_feed() {
    // The demo counts a kill/death and sends a kill-feed message purely from the
    // player_death context (killer/weapon), with no Session/Roster access.
    let (mut demo, _tokens) = Demo::with_players(1); // player 0 = killer
    let _t1 = connect(&mut demo.h.session, host_addr(2)).token; // player 1 = victim
    run_event(&mut demo.h, |h| h.dispatch_player_connect(PlayerId(0)));
    run_event(&mut demo.h, |h| h.dispatch_player_connect(PlayerId(1)));

    // Victim (1) killed by (0) with weapon 24 -> kill-feed to both + the victim's respawn message.
    let sends = run_event(&mut demo.h, |h| {
        h.dispatch_player_death(&PlayerDeath {
            player: PlayerId(1),
            killer: Some(PlayerId(0)),
            actor: None,
            world_weapon: None,
            weapon: 24,
            body_part: 3,
        })
    });
    let msgs: Vec<String> = sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::ServerMessage { text, .. } => {
                let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
                Some(String::from_utf8_lossy(&text[..end]).into_owned())
            }
            _ => None,
        })
        .collect();
    assert!(
        msgs.iter().any(|m| m.contains("You killed")),
        "killer gets a kill-feed line: {msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| m.starts_with("Killed by")),
        "victim is told who killed it: {msgs:?}"
    );

    // The personal status line (Lua slot 2, wire slot 1) carries the tallies (kills / deaths), kept in Lua tables.
    let status = |to: SocketAddr, expected: &str| {
        sends.iter().any(|s| match &s.packet {
            Outbound::HudStatusLine { slot: 1, text, .. } if s.to.contains(&to) => {
                let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
                text[..end] == *expected.as_bytes()
            }
            _ => false,
        })
    };
    assert!(status(host_addr(1), "1 / 0"), "the killer has one kill");
    assert!(status(host_addr(2), "0 / 1"), "the victim has one death");
}

#[test]
fn player_spawn_hands_out_the_starter_loadout() {
    let (mut demo, _tokens) = Demo::with_players(1);
    let sends = run_event(&mut demo.h, |h| h.dispatch_player_spawn(PlayerId(0)));
    // Weapon + armor, then the demo's PRO-skill policy: one PlayerSkills snapshot
    // re-broadcast per class (11) to the single connected client.
    assert_eq!(sends.len(), 2 + 11, "give weapon + armor + 11 skill-class broadcasts");
    assert!(
        matches!(
            sends[0].packet,
            Outbound::GiveWeapon {
                weapon_type: 24,
                ammo: 100,
                ..
            }
        ),
        "starter sidearm"
    );
    assert!(matches!(sends[1].packet, Outbound::GiveArmor { .. }), "starter armor");
    let skill_sends = sends
        .iter()
        .filter(|s| matches!(s.packet, Outbound::PlayerSkills { .. }))
        .count();
    assert_eq!(skill_sends, 11, "one snapshot broadcast per skill class");
    // The last class set carries PRO in slot 10 (the demo's policy value).
    assert!(sends.iter().any(|s| matches!(
        &s.packet,
        Outbound::PlayerSkills { id, skills, .. } if *id == 0 && skills[10] == 999
    )));
}

#[test]
fn reloading_demo_leaves_no_leaked_handlers_timers_or_pickups() {
    // Reload does not leak: the map's pickups and vehicles go through the facade-gated cleanup path, and the fresh
    // generation loads the map again.
    let (mut demo, _tokens) = Demo::with_players(1);
    let before = demo.h.host.resource_id("demo").expect("demo running");
    assert_eq!(demo.h.host.owned_pickup_count(before), MAP_PICKUPS);

    let after = {
        demo.h
            .run_in_dispatch(|h| h.reload_resource(before))
            .0
            .expect("demo reloads")
    };
    assert_ne!(before.0, after.0, "reload mints a fresh resource id");

    // The old generation is fully revoked.
    assert_eq!(demo.h.host.event_handler_count(before), 0);
    assert_eq!(demo.h.host.command_handler_count(before), 0);
    assert_eq!(demo.h.host.owned_pickup_count(before), 0);
    assert_eq!(demo.h.host.owned_vehicle_count(before), 0);
    assert_eq!(demo.h.host.timer_count(before), 0);
    // The fresh generation has the full demo surface again.
    assert_eq!(demo.h.host.event_handler_count(after), DEMO_EVENT_HANDLERS);
    assert_eq!(demo.h.host.command_handler_count(after), DEMO_COMMANDS);
    assert_eq!(demo.h.host.owned_pickup_count(after), MAP_PICKUPS);
    assert_eq!(demo.h.host.owned_vehicle_count(after), MAP_VEHICLES);
}

#[test]
fn city_command_moves_a_spawned_player_and_refuses_an_unknown_city() {
    let (mut demo, _tokens) = Demo::with_players(1);
    let (consumed, sends) = run_command(&mut demo.h, 0, "city sf");
    assert!(consumed);
    let moved_to = sends.iter().find_map(|s| match s.packet {
        Outbound::TeleportPlayer { pos, .. } => Some(pos),
        _ => None,
    });
    assert!(moved_to.is_some_and(in_san_fierro), "teleported to {moved_to:?}");

    let (_, sends) = run_command(&mut demo.h, 0, "city paris");
    assert_eq!(reply_text(&sends).as_deref(), Some("usage: /city [ls|sf|lv]"));
    assert!(
        !sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::TeleportPlayer { .. }))
    );
}

#[test]
fn the_city_menu_moves_to_the_chosen_city_and_deaths_respawn_there() {
    let (mut demo, tokens) = Demo::with_players(1);
    let (a, _) = (host_addr(1), tokens[0]);
    let sends = demo.command(0, "city");
    assert!(
        sends.iter().any(|s| matches!(s.packet, Outbound::DialogShow { .. })),
        "a bare /city opens the city menu"
    );

    // "Go" on Las Venturas, the third row: the wire counts buttons and rows from 0.
    let dialog = demo.h.host.registries.borrow().dialogs[0].dialog;
    let response = DialogResponse {
        player: PlayerId(0),
        dialog,
        button: 0,
        item: Some(2),
        text: None,
        values: None,
    };
    let sends = demo.event(|h| h.dispatch_dialog_response(&response));
    let moved_to = teleport(&sends);
    assert!(moved_to.is_some_and(in_las_venturas), "teleported to {moved_to:?}");
    // A respawn waits for the teleport's ack.
    demo.h.session.handle(Inbound::ClientAck { ack: u32::MAX }, a);

    demo.h.session.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 24,
            anim_group: 0,
            anim: 24,
        },
        a,
    );
    demo.event(|h| {
        h.dispatch_player_death(&PlayerDeath {
            player: PlayerId(0),
            killer: None,
            actor: None,
            world_weapon: None,
            weapon: 24,
            body_part: 0,
        })
    });
    demo.h.session.advance(Duration::from_secs(6));
    let respawn = demo
        .h
        .session
        .handle(Inbound::RespawnRequest, a)
        .into_iter()
        .find_map(|s| match s.packet {
            Outbound::RespawnPlayer { spawn, .. } => Some(spawn),
            _ => None,
        })
        .expect("a respawn grant after the demo's delay");
    assert!(in_las_venturas(respawn), "respawned at {respawn:?}");
}

#[test]
fn the_maps_vehicles_respawn_by_the_core_after_the_maps_delay() {
    let (mut demo, _tokens) = Demo::with_players(1);
    let id = demo.id;
    demo.event(|h| {
        h.dispatch_vehicle_death(&VehicleDeath {
            vehicle: VehicleId(1),
            cause: VehicleDeathCause::Drowned,
            killer: None,
        })
    });
    assert_eq!(demo.h.host.timer_count(id), DEMO_TIMERS, "the demo times no respawn");
    // Every vehicle of the map waits 60 s.
    assert_eq!(demo.h.session.api().vehicle(VehicleId(1)).unwrap().respawn_delay, 60);
}

#[test]
fn a_player_starts_in_the_hub_with_its_menu() {
    let mut demo = Demo::new();
    let a = host_addr(1);
    let sends = hello(&mut demo.h, a, "neo");
    secret_of(&sends);
    assert_eq!(messages(&sends).len(), 1, "one welcome line");
    assert!(
        sends.iter().any(|s| matches!(s.packet, Outbound::MenuShow { .. })),
        "the hub menu is open"
    );
    match demo
        .h
        .session
        .handle(Inbound::RequestSpawn, a)
        .first()
        .map(|s| s.packet.clone())
    {
        Some(Outbound::SpawnPlayer { spawn, area, .. }) => {
            assert_eq!(spawn, HUB);
            assert_eq!(area, HUB_INTERIOR);
        }
        other => panic!("expected SpawnPlayer in the hub, got {other:?}"),
    }
}

#[test]
fn the_spawn_command_skips_the_hub_before_the_first_spawn() {
    let mut demo = Demo::new();
    let a = host_addr(1);
    secret_of(&hello(&mut demo.h, a, "bot"));
    let sends = demo.command(0, "spawn 285");
    assert!(
        sends.iter().any(|s| matches!(s.packet, Outbound::MenuHide { .. })),
        "the hub menu goes"
    );
    match demo
        .h
        .session
        .handle(Inbound::RequestSpawn, a)
        .first()
        .map(|s| s.packet.clone())
    {
        Some(Outbound::SpawnPlayer { spawn, skin, .. }) => {
            assert_eq!(spawn, DEMO_SPAWN.pos, "the main point of the featured city");
            assert_eq!(skin, 285, "the chosen skin rode the grant");
        }
        other => panic!("expected SpawnPlayer with the chosen skin, got {other:?}"),
    }
    let sends = demo.command(0, "spawn");
    assert!(
        reply_text(&sends).is_some_and(|t| t.starts_with("error: ")),
        "once only"
    );
}

#[test]
fn the_operator_changes_the_featured_city_without_a_restart() {
    let (mut demo, _tokens) = Demo::with_players(1);
    let sends = demo.command(0, "hub");
    assert_eq!(teleport(&sends), Some(HUB));

    let sends = demo.console("featured sf");
    assert_eq!(notifications(&sends), ["Featured city: San Fierro"]);
    assert!(
        sends.iter().any(|s| matches!(s.packet, Outbound::MenuShow { .. })),
        "a player in the hub gets the menu of the new city"
    );
    let sends = demo.console("featured paris");
    assert!(notifications(&sends).is_empty(), "an unknown city changes nothing");

    let moved_to = teleport(&demo.select(0, "city"));
    assert!(moved_to.is_some_and(in_san_fierro), "the hub leads to {moved_to:?}");
    assert!(
        teleport(&demo.select(0, "city")).is_none(),
        "the menu acts only in the hub"
    );
}

#[test]
fn the_garage_replaces_the_players_vehicle_and_its_departure_removes_it() {
    let (mut demo, _tokens) = Demo::with_players(1);
    demo.command(0, "hub");
    let sends = demo.select(0, "car:560");
    let moved_to = teleport(&sends);
    assert!(moved_to.is_some_and(in_los_santos), "drove out to {moved_to:?}");
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 1);
    let first = demo.newest_vehicle();

    demo.select(0, "car:411");
    assert_eq!(demo.newest_vehicle(), first, "no garage outside the hub");

    demo.command(0, "hub");
    assert_eq!(
        demo.newest_vehicle(),
        first,
        "the vehicle stays where its owner left it"
    );
    let sends = demo.select(0, "car:999");
    assert_eq!(messages(&sends), ["error: the garage has no such vehicle"]);
    demo.command(0, "hub");
    demo.select(0, "car:411");
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 1, "one vehicle per player");
    assert_ne!(demo.newest_vehicle(), first, "the new one replaced it");

    demo.event(|h| h.dispatch_player_disconnect(PlayerId(0), "quit"));
    assert_eq!(demo.vehicles(), MAP_VEHICLES);
}

#[test]
fn a_time_trial_runs_through_the_route_and_scores() {
    let (mut demo, _tokens) = Demo::with_players(1);
    demo.command(0, "hub");
    let sends = demo.select(0, "trial");
    let start = teleport(&sends);
    assert!(start.is_some_and(in_los_santos), "starts at {start:?}");
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 1, "the run's vehicle");
    assert!(demo.checkpoints(0).is_empty(), "no checkpoint before the start");

    demo.wait(Duration::from_secs(3));
    // On foot the checkpoint does not count.
    let vehicle = demo.newest_vehicle();
    demo.h
        .session
        .api()
        .remove_player_from_vehicle(PlayerId(0))
        .expect("unseated");
    let sends = demo.enter_checkpoint(0);
    assert_eq!(messages(&sends), ["Drive the route's vehicle through the checkpoint."]);
    demo.h
        .session
        .api()
        .put_player_in_vehicle(PlayerId(0), vehicle, 0)
        .expect("seated");
    // The lap is the step time from the start to the last checkpoint.
    const LEG_MS: u64 = 7_525;
    const LAP_MS: u64 = LEG_MS * ROUTE_STEPS as u64;
    let mut sends = Vec::new();
    for _ in 0..ROUTE_STEPS {
        assert_eq!(demo.blips(), 1, "the next checkpoint is on the radar");
        demo.wait(Duration::from_millis(LEG_MS));
        sends = demo.enter_checkpoint(0);
    }
    assert_eq!(demo.blips(), 0);
    assert!(
        sends.iter().any(|s| match &s.packet {
            Outbound::HudAnnouncement {
                active: true, title, ..
            } => text_of(&title[..]) == "Finished",
            _ => false,
        }),
        "the finish is announced"
    );
    let lap = format!("{}:{:02}.{:03}", LAP_MS / 60_000, LAP_MS / 1000 % 60, LAP_MS % 1000);
    let lines = messages(&sends);
    assert!(
        lines.contains(&format!("Los Santos route: {lap}. /hub returns to the hub.")),
        "the time is reported: {lines:?}"
    );
    assert_eq!(demo.vehicles(), MAP_VEHICLES, "the run's vehicle is gone");
    assert!(demo.checkpoints(0).is_empty());

    // The points and the time are in the score table.
    let input = crate::sdk::PlayerActionInput {
        player: PlayerId(0),
        name: "demo_score".into(),
        pressed: true,
        from_client: true,
    };
    let sends = demo.event(|h| h.dispatch_player_action(&input));
    let rows = sends.iter().find_map(|s| match &s.packet {
        Outbound::DialogTableRows { body, .. } => Some(String::from_utf8_lossy(&body[..]).into_owned()),
        _ => None,
    });
    assert!(
        rows.is_some_and(|r| r.contains("10") && r.contains(&lap)),
        "the session's score"
    );
}

#[test]
fn a_route_ends_on_timeout_death_and_departure_without_leftovers() {
    let (mut demo, _tokens) = Demo::with_players(1);
    let clean =
        |demo: &mut Demo| demo.vehicles() == MAP_VEHICLES && demo.checkpoints(0).is_empty() && demo.blips() == 0;

    demo.start_trial(0);
    assert!(!clean(&mut demo));
    let sends = demo.wait(Duration::from_secs(8 * 60));
    assert_eq!(messages(&sends), ["The route is over: out of time."]);
    assert!(clean(&mut demo), "after the timeout");

    demo.start_trial(0);
    let sends = demo.event(|h| {
        h.dispatch_player_death(&PlayerDeath {
            player: PlayerId(0),
            killer: None,
            actor: None,
            world_weapon: None,
            weapon: 54,
            body_part: 0,
        })
    });
    assert!(messages(&sends).contains(&"The route is over: you died.".to_owned()));
    assert!(clean(&mut demo), "after the death");

    demo.start_trial(0);
    let sends = demo.command(0, "city sf");
    assert!(messages(&sends).contains(&"You left the route.".to_owned()));
    assert!(clean(&mut demo), "after the player went elsewhere");

    demo.start_trial(0);
    demo.event(|h| h.dispatch_player_disconnect(PlayerId(0), "quit"));
    assert!(clean(&mut demo), "after the disconnect");
}

#[test]
fn a_group_race_starts_its_lobby_together_and_the_first_to_finish_wins() {
    let (mut demo, _tokens) = Demo::with_players(2);
    demo.command(0, "hub");
    demo.command(1, "hub");
    let mut news = notifications(&demo.select(0, "race"));
    news.dedup();
    assert_eq!(news, ["Group race in Los Santos starts in 30 s: join in the hub"]);
    let sends = demo.select(0, "trial");
    assert_eq!(
        messages(&sends),
        ["error: you are in the group race"],
        "one activity at a time"
    );
    assert_eq!(demo.vehicles(), MAP_VEHICLES);
    demo.select(1, "race");

    demo.wait(Duration::from_secs(30));
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 2, "a vehicle for each racer");
    demo.wait(Duration::from_secs(3));
    let mut sends = Vec::new();
    for _ in 0..ROUTE_STEPS {
        sends = demo.enter_checkpoint(1);
    }
    let news = notifications(&sends);
    assert!(
        news.iter().any(|n| n.ends_with("won the Los Santos race")),
        "the winner is announced: {news:?}"
    );
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 1);
    for _ in 0..ROUTE_STEPS {
        sends = demo.enter_checkpoint(0);
    }
    assert!(notifications(&sends).is_empty(), "the second place wins nothing");
    assert_eq!(demo.vehicles(), MAP_VEHICLES);

    // The next lobby opens, and a lone racer does not start.
    demo.command(0, "hub");
    assert_eq!(
        notifications(&demo.select(0, "race")).len(),
        2,
        "both players hear of it"
    );
    let sends = demo.wait(Duration::from_secs(30));
    assert_eq!(messages(&sends), ["The group race needs two players."]);
    assert_eq!(demo.vehicles(), MAP_VEHICLES);
    demo.select(0, "trial");
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 1, "free for another activity");
}

#[test]
fn joining_and_leaving_the_race_announces_its_lobby_once() {
    let (mut demo, _tokens) = Demo::with_players(2);
    demo.command(0, "hub");
    assert_eq!(
        notifications(&demo.select(0, "race")).len(),
        2,
        "both players hear of it"
    );
    for _ in 0..5 {
        let sends = demo.select(0, "race");
        assert_eq!(messages(&sends), ["You left the group race."]);
        let sends = demo.select(0, "race");
        assert!(notifications(&sends).is_empty(), "the lobby is the same one");
    }
    let sends = demo.wait(Duration::from_secs(30));
    assert_eq!(messages(&sends), ["The group race needs two players."]);
}

#[test]
fn the_intercept_van_changes_drivers_and_its_deliverer_wins() {
    let (mut demo, _tokens) = Demo::with_players(2);
    let sends = demo.console("intercept");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::HudAnnouncement { active: true, .. })),
        "the event is announced"
    );
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 1, "the van");
    assert_eq!(demo.markers(), 2, "on the van and on its target");
    assert_eq!(demo.blips(), 2, "and both on the radar");
    let van = demo.newest_vehicle();
    demo.console("intercept");
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 1, "one event at a time");

    demo.take_wheel(0, van);
    assert_eq!(demo.checkpoints(0).len(), 1, "the driver sees where to go");
    demo.leave_wheel(0, van);
    assert!(demo.checkpoints(0).is_empty(), "nobody drives");
    // A death takes a participant out of the event: it is free for another activity at once.
    demo.event(|h| {
        h.dispatch_player_death(&PlayerDeath {
            player: PlayerId(0),
            killer: None,
            actor: None,
            world_weapon: None,
            weapon: 54,
            body_part: 0,
        })
    });
    demo.start_trial(0);
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 2, "the van and the trial's vehicle");
    demo.command(0, "city ls");
    demo.take_wheel(1, van);
    assert!(demo.checkpoints(0).is_empty());

    // The van's progress is its own: the new driver goes on through the three points.
    let mut sends = Vec::new();
    for _ in 0..3 {
        sends = demo.enter_checkpoint(1);
    }
    let news = notifications(&sends);
    assert!(
        news.iter().any(|n| n.ends_with("delivered the van")),
        "the winner is announced: {news:?}"
    );
    assert_eq!(demo.vehicles(), MAP_VEHICLES);
    assert_eq!(demo.markers(), 0);
    assert_eq!(demo.blips(), 0);
    assert!(demo.checkpoints(0).is_empty() && demo.checkpoints(1).is_empty());

    // Both are free again, and the operator can call an event off.
    demo.start_trial(0);
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 1);
    demo.console("intercept");
    assert_eq!(demo.markers(), 2);
    demo.console("intercept stop");
    assert_eq!(demo.markers(), 0);
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 1, "only the trial's vehicle is left");
}

#[test]
fn a_destroyed_van_ends_the_intercept() {
    let (mut demo, _tokens) = Demo::with_players(2);
    demo.console("intercept");
    let van = demo.newest_vehicle();
    demo.take_wheel(0, van);
    let sends = demo.event(|h| {
        h.dispatch_vehicle_death(&VehicleDeath {
            vehicle: van,
            cause: VehicleDeathCause::Exploded,
            killer: Some(PlayerId(1)),
        })
    });
    let news = notifications(&sends);
    assert!(news.iter().any(|n| n.ends_with("stopped the van")), "{news:?}");
    assert_eq!(demo.vehicles(), MAP_VEHICLES);
    assert_eq!(demo.markers(), 0);
    assert!(demo.checkpoints(0).is_empty());
}

// A server whose auth resource is `accounts`: device `seed` signs in as `name` from peer `n` and stands in the hub.
fn sign_in(demo: &mut Demo, n: u8, name: &str, seed: u8) -> (u32, u64) {
    let a = host_addr(n);
    let hello = credential_hello(&demo.h.session, a, name, seed, [n; 32]);
    let mut sends = hello_packet(&mut demo.h, a, hello);
    sends.extend(demo.settle());
    let (id, token) = match sends.first().map(|s| &s.packet) {
        Some(Outbound::ServerHello { id, token, .. }) => (*id, *token),
        other => panic!("expected ServerHello, got {other:?}"),
    };
    packet(&mut demo.h, a, Inbound::RequestSpawn);
    let frame = Frame {
        pos: HUB,
        ..Default::default()
    };
    packet(&mut demo.h, a, Inbound::PlayerSync { seq: 1, frame });
    demo.settle();
    (id, token)
}

// The rows of the records table the player opens in the hub, and whether `name` is among them.
fn records(demo: &mut Demo, player: u32, name: &str) -> (u16, bool) {
    let sends = demo.select(player, "records");
    let rows = sends
        .iter()
        .find_map(|s| match s.packet {
            Outbound::DialogTable { rows, .. } => Some(rows),
            _ => None,
        })
        .expect("the records table");
    let named = sends.iter().any(|s| match &s.packet {
        Outbound::DialogTableRows { body, .. } => String::from_utf8_lossy(&body[..]).contains(name),
        _ => false,
    });
    (rows, named)
}

#[test]
fn a_best_time_outlives_a_reconnect_and_a_restart() {
    let dir = TempDir::new("demo-records");
    {
        let mut demo = {
            let (h, answers) = with_storage(&dir.0);
            Demo::boot(h, answers, true)
        };
        let (id, _) = sign_in(&mut demo, 1, "neo", 1);
        assert_eq!(records(&mut demo, id, "neo"), (1, false), "only the player's own line");

        demo.select(id, "trial");
        demo.wait(Duration::from_secs(3));
        for _ in 0..ROUTE_STEPS {
            demo.enter_checkpoint(id);
        }
        super::super::auth_runtime::closed(&mut demo.h, host_addr(1));
        demo.settle();
        assert_eq!(demo.vehicles(), MAP_VEHICLES);

        let (id, _token) = sign_in(&mut demo, 2, "neo", 1);
        assert_eq!(
            records(&mut demo, id, "neo"),
            (2, true),
            "the record is there after a reconnect"
        );
        let resource = demo.id;
        let best_loaded = demo.h.run_in_dispatch(|host| {
            host.vm_of(resource)
                .expect("demo runs")
                .load(format!(
                    "local store, player = require('store'), dlmp.get_player({id})
                     for _, city in ipairs({{ 'ls', 'sf', 'lv' }}) do
                         if store.best(player, city) then return true end
                     end
                     return false"
                ))
                .eval::<bool>()
                .expect("read the best times")
        });
        assert!(best_loaded.0, "accounts:login loaded the player's best time");
        let (other, _token) = sign_in(&mut demo, 3, "trinity", 2);
        assert_eq!(records(&mut demo, other, "neo"), (2, true), "and everyone sees it");
    }
    let mut demo = {
        let (h, answers) = with_storage(&dir.0);
        Demo::boot(h, answers, true)
    };
    let (id, _token) = sign_in(&mut demo, 1, "neo", 1);
    assert_eq!(records(&mut demo, id, "neo"), (2, true), "and after a restart");
}

fn announced(sends: &[Send], text: &str) -> bool {
    sends.iter().any(|s| match &s.packet {
        Outbound::HudAnnouncement {
            active: true, title, ..
        } => text_of(&title[..]) == text,
        _ => false,
    })
}

#[test]
fn the_heist_runs_its_map_in_a_world_of_its_own_and_ends_in_the_hub() {
    let (mut demo, _tokens) = Demo::with_players(1);
    demo.command(0, "hub");
    let sends = demo.select(0, "heist");
    assert_eq!(demo.world_of(0), 3000);
    assert_eq!(teleport(&sends), Some(HEIST_START));
    assert_eq!(demo.vehicles(), MAP_VEHICLES, "the getaway car waits for the yard");

    // The yard opens the gate, brings the car and gives the drop; the drop ends it in the hub.
    demo.walk(2, HEIST_YARD);
    assert_eq!(demo.vehicles(), MAP_VEHICLES + 1);
    let sends = demo.enter_checkpoint(0);
    assert!(announced(&sends, "Heist done"));
    assert_eq!(demo.world_of(0), 0);
    assert_eq!(teleport(&sends), Some(HUB));
    assert_eq!(demo.vehicles(), MAP_VEHICLES, "the run's map is gone");
    assert!(demo.checkpoints(0).is_empty());

    // Out of the map's bounds the next run fails.
    demo.select(0, "heist");
    demo.walk(3, HEIST_YARD);
    let sends = demo.walk(4, PAST_HEIST);
    assert!(announced(&sends, "Heist failed"));
    assert_eq!(demo.world_of(0), 0);
    assert_eq!(demo.vehicles(), MAP_VEHICLES);

    // A reload of the demo in the middle of a run brings the player back to the freeroam's world.
    demo.select(0, "heist");
    assert_eq!(demo.world_of(0), 3000);
    let id = demo.id;
    demo.h
        .run_in_dispatch(|h| h.reload_resource(id))
        .0
        .expect("demo reloads");
    assert_eq!(demo.world_of(0), 0);
}

#[test]
fn ban_runs_for_a_time_with_its_right_and_checks_the_rights_of_a_permanent_ban_and_a_ban_by_address() {
    use crate::roles::{RoleBook, RoleDef, RoleSet, RoleStore};
    use crate::sdk::Issuer;
    let (mut demo, _) = Demo::with_players(3);
    let role = |name: &str, rights: &[&str]| RoleDef {
        name: name.into(),
        rank: Some(10),
        rights: rights.iter().map(|r| r.to_string()).collect(),
        ..RoleDef::default()
    };
    demo.h.session.set_roles(RoleBook {
        set: RoleSet::resolve(vec![
            role("temp", &["demo:ban"]),
            role("forever", &["demo:ban", "demo:ban_permanent"]),
            role("address", &["demo:ban", "demo:ban_ip"]),
            RoleDef {
                rank: None,
                ..role("unranked", &["demo:ban"])
            },
        ])
        .expect("roles"),
        store: RoleStore::in_memory(None),
    });
    let mut ban = |line: &str, roles: &[&str]| {
        let issuer = Issuer::Operator {
            name: "mod".into(),
            roles: roles.iter().map(|r| r.to_string()).collect(),
        };
        let (answer, _) = demo.h.run_in_dispatch(|h| h.run_console_command(line, &issuer));
        // A refusal is the handler's `false`: an error with what it printed.
        let text = match answer.expect("held") {
            Ok(text) => {
                assert!(!text.contains("refused"), "{text}");
                text
            }
            Err(text) => {
                assert!(text.contains("refused") || text.starts_with("usage"), "{text}");
                text
            }
        };
        text.trim_end().to_string()
    };
    assert_eq!(
        ban("ban 0 10 spam", &["unranked"]),
        "ban: refused: p127.0.0.1:5555 is not below your rank",
        "a player of the same rank, 0, is not below the issuer"
    );
    assert_eq!(ban("ban 0 10 spam", &["temp"]), "ban: 0 banned");
    assert_eq!(
        ban("ban 1 0 spam", &["temp"]),
        "ban: refused: a permanent ban needs the right demo:ban_permanent"
    );
    assert_eq!(
        ban("ban 1 525601 spam", &["temp"]),
        "ban: refused: a ban longer than 365 days needs the right demo:ban_permanent"
    );
    assert_eq!(
        ban("ban 203.0.113.9 10", &["temp"]),
        "ban: refused: a ban by address needs the right demo:ban_ip"
    );
    assert_eq!(
        ban("ban 203.0.113.09 10", &["temp"]),
        "ban: refused: '203.0.113.09' is not an IP address",
        "a leading zero makes no address, so the name is looked up and needs no right of a ban by address"
    );
    assert_eq!(ban("ban 203.0.113.9 10", &["address"]), "ban: 203.0.113.9 banned");
    assert_eq!(ban("ban 1 0 spam", &["forever"]), "ban: 1 banned");
    // A colon makes no address of a name: the third player is found by the whole of it.
    assert_eq!(
        ban("ban p127.0.0.3:5555 10 spam", &["temp"]),
        "ban: p127.0.0.3:5555 banned"
    );
    assert_eq!(
        ban("ban abc:def 10", &["address"]),
        "ban: refused: 'abc:def' is not an IP address",
        "two groups are no IPv6 address, and no player has the name"
    );
    let bans = demo.h.session.api().bans();
    let permanent = bans.iter().filter(|b| b.seconds_left.is_none()).count();
    assert_eq!(
        (bans.len(), permanent),
        (4, 1),
        "players 0, 1 and 2 and the address; only player 1 for good"
    );
}

#[test]
fn ban_by_address_needs_the_right_to_lift_a_ban_to_replace_it_with_one_that_ends_sooner() {
    use crate::roles::{RoleBook, RoleDef, RoleSet, RoleStore};
    use crate::sdk::Issuer;
    let (mut demo, _) = Demo::with_players(0);
    let role = |name: &str, rights: &[&str]| RoleDef {
        name: name.into(),
        rights: rights.iter().map(|r| r.to_string()).collect(),
        ..RoleDef::default()
    };
    demo.h.session.set_roles(RoleBook {
        set: RoleSet::resolve(vec![
            role("address", &["demo:ban", "demo:ban_ip"]),
            role("lifter", &["demo:ban", "demo:ban_ip", "demo:unban"]),
        ])
        .expect("roles"),
        store: RoleStore::in_memory(None),
    });
    let mut ban = |line: &str, issuer: &Issuer| {
        let (answer, _) = demo.h.run_in_dispatch(|h| h.run_console_command(line, issuer));
        // A refusal is the handler's `false`: an error with what it printed.
        let text = match answer.expect("held") {
            Ok(text) => {
                assert!(!text.contains("refused"), "{text}");
                text
            }
            Err(text) => {
                assert!(text.contains("refused") || text.starts_with("usage"), "{text}");
                text
            }
        };
        text.trim_end().to_string()
    };
    let operator = |role: &str| Issuer::Operator {
        name: "mod".into(),
        roles: vec![role.to_string()],
    };
    assert_eq!(ban("ban 203.0.113.9 0", &Issuer::Console), "ban: 203.0.113.9 banned");
    assert_eq!(ban("ban 2001:db8::1 0", &Issuer::Console), "ban: 2001:db8::1 banned");
    for spelling in ["203.0.113.9", "::ffff:203.0.113.9", "::FFFF:cb00:7109"] {
        assert_eq!(
            ban(&format!("ban {spelling} 1"), &operator("address")),
            format!("ban: refused: {spelling} is banned for longer, and shortening a ban needs the right demo:unban"),
            "every spelling of a banned address"
        );
    }
    assert_eq!(
        ban("ban 2001:0DB8:0:0:0:0:0:1 1", &operator("address")),
        "ban: refused: 2001:0DB8:0:0:0:0:0:1 is banned for longer, and shortening a ban needs the right demo:unban"
    );
    for malformed in [
        "99999999999999999999.1.1.1",
        "203.0.113.09",
        "::ffff:256.1.1.1",
        "::ffff:1.02.3.4",
        "1:2:zz::1",
        "1::2::3",
        "1:2:3:4:5:6:7:8:9",
        "12345::1",
    ] {
        assert_eq!(
            ban(&format!("ban {malformed} 1"), &operator("address")),
            format!("ban: refused: '{malformed}' is not an IP address")
        );
    }
    assert_eq!(
        ban("ban 198.51.100.7 10", &operator("address")),
        "ban: 198.51.100.7 banned"
    );
    assert_eq!(
        ban("ban 198.51.100.7 60", &operator("address")),
        "ban: 198.51.100.7 banned",
        "a longer ban needs no more"
    );
    assert_eq!(
        ban("ban ::ffff:203.0.113.9 1", &operator("lifter")),
        "ban: ::ffff:203.0.113.9 banned"
    );
    let bans = demo.h.session.api().bans();
    assert_eq!(
        bans.iter()
            .map(|b| (b.ip.to_string(), b.seconds_left))
            .collect::<Vec<_>>(),
        [
            ("198.51.100.7".to_string(), Some(3600)),
            ("203.0.113.9".to_string(), Some(60)),
            ("2001:db8::1".to_string(), None),
        ]
    );
}
