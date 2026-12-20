//! PreAuth end to end (ADR 0052): a Hello through `event_dispatch::admit` and `Session::client_hello`, the auth
//! resource's decision through its pending handle, and what the other resources and the wire see of it.

use std::net::SocketAddr;
use std::time::Duration;

use super::{ResourceId, start_with_probe};
use crate::event_dispatch;
use crate::protocol::{CHAT_LEN, ConnectRefusal, Inbound, KICK_REASON_LEN, Outbound, PROTOCOL_VERSION};
use crate::sdk::PlayerId;
use crate::session::{Hello, Send, Session};
use crate::test_support::{Harness, addr, name_field};

const AUTH: &str = "auth";

// A harness where `AUTH` decides who gets in.
fn gated() -> Harness {
    let mut h = Harness::new();
    h.session.set_auth(Some(Duration::from_secs(120)));
    h.host.set_auth_resource(Some(AUTH.into()));
    h
}

// One ClientHello as the server loop takes it: admission, the session, then the delivery pass.
pub(super) fn hello(h: &mut Harness, a: SocketAddr, name: &str) -> Vec<Send> {
    hello_packet(h, a, crate::test_support::hello_of(name_field(name)))
}

pub(super) fn hello_packet(h: &mut Harness, a: SocketAddr, hello: Hello) -> Vec<Send> {
    let (mut sends, admitted) = event_dispatch::admit(&mut h.session, &mut h.host, &hello, a);
    if admitted {
        sends.extend(h.session.client_hello(&hello, a));
        sends.extend(event_dispatch::after_packet(&mut h.session, &mut h.host));
    }
    sends
}

// The game connection of `a` closed, as the server loop takes it.
pub(super) fn closed(h: &mut Harness, a: SocketAddr) -> Vec<Send> {
    let mut sends = h.session.closed(a);
    sends.extend(event_dispatch::after_packet(&mut h.session, &mut h.host));
    sends
}

// A Hello with the credential of the key from `seed`, proven for this server and the connection of `binding`.
pub(super) fn credential_hello(session: &Session, _a: SocketAddr, name: &str, seed: u8, binding: [u8; 32]) -> Hello {
    use ed25519_dalek::{Signer, SigningKey};
    let signer = SigningKey::from_bytes(&[seed; 32]);
    let message = crate::protocol::credential_message(&session.identity().public_key(), &binding);
    Hello {
        version: PROTOCOL_VERSION,
        name: name_field(name),
        binding,
        password_proof: [0; 32],
        credential: crate::protocol::HelloCredential {
            key: signer.verifying_key().to_bytes(),
            proof: signer.sign(&message).to_bytes(),
        },
    }
}

// An auth resource that logs each waiting connection's credential and turns it away.
fn credential_probe(h: &mut Harness) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
    start_with_probe(
        h,
        AUTH,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(p)
            probe(tostring(p:credential()))
            p:reject("bye")
        end)
        "#,
    )
    .1
}

pub(super) fn packet(h: &mut Harness, a: SocketAddr, packet: Inbound) -> Vec<Send> {
    let mut sends = h.session.handle(packet, a);
    sends.extend(event_dispatch::after_packet(&mut h.session, &mut h.host));
    sends
}

pub(super) fn secret_of(sends: &[Send]) -> u64 {
    match sends.first().map(|s| &s.packet) {
        Some(Outbound::ServerHello { token, .. }) => *token,
        other => panic!("expected ServerHello, got {other:?}"),
    }
}

/// The id of the view the last `ViewOpen` of `sends` opened.
pub(super) fn view_of(sends: &[Send]) -> Option<u32> {
    sends.iter().rev().find_map(|s| match &s.packet {
        Outbound::ViewOpen { view_id, .. } => Some(*view_id),
        _ => None,
    })
}

pub(super) fn kick_reason(sends: &[Send], to: SocketAddr) -> Option<String> {
    sends.iter().find_map(|s| match &s.packet {
        Outbound::KickNotify { reason } if s.to == [to] => {
            let end = reason.iter().position(|&b| b == 0).unwrap_or(KICK_REASON_LEN);
            Some(String::from_utf8_lossy(&reason[..end]).into_owned())
        }
        _ => None,
    })
}

// A gameplay resource that logs what it hears of players.
fn mode(h: &mut Harness) -> (ResourceId, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
    start_with_probe(
        h,
        "mode",
        r#"
        dlmp.add_event_handler("player_connect", dlmp.root, function(p) probe("connect " .. p:id()) end)
        dlmp.add_event_handler("player_disconnect", dlmp.root, function(p) probe("disconnect " .. p:id()) end)
        dlmp.add_event_handler("player_auth", dlmp.root, function() probe("auth seen by mode") end)
        dlmp.add_event_handler("player_chat", dlmp.root, function() probe("chat") end)
        "#,
    )
}

#[test]
fn without_an_auth_resource_a_hello_joins_at_once() {
    let mut h = Harness::new();
    let (_, log) = mode(&mut h);
    let sends = hello(&mut h, addr(1), "guest");
    secret_of(&sends);
    assert_eq!(*log.borrow(), ["connect 0"]);
}

#[test]
fn an_accepted_connection_joins_on_its_id_and_only_the_auth_resource_heard_it_wait() {
    let mut h = gated();
    let (_, mode_log) = mode(&mut h);
    let (_, auth_log) = start_with_probe(
        &mut h,
        AUTH,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(p)
            probe(p:name() .. " " .. p:id() .. " " .. p:ip() .. " " .. tostring(p))
            assert(p:accept() == true)
            local ok, err = p:accept()
            probe(tostring(ok) .. " " .. err)
        end)
        dlmp.add_event_handler("player_connect", dlmp.root, function(p) probe("connect " .. p:id()) end)
        "#,
    );
    let sends = hello(&mut h, addr(1), "neo");
    secret_of(&sends);
    assert_eq!(
        *auth_log.borrow(),
        [
            "neo 0 127.0.0.1 pending:0",
            "nil no connection waits for login as player id 0",
            "connect 0"
        ]
    );
    assert_eq!(*mode_log.borrow(), ["connect 0"], "no other resource hears player_auth");
    assert!(h.session.api().player(PlayerId(0)).is_some());
}

#[test]
fn a_waiting_connection_is_invisible_and_its_gameplay_input_is_dropped_until_accepted() {
    let mut h = gated();
    let (_, mode_log) = mode(&mut h);
    start_with_probe(
        &mut h,
        AUTH,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(p)
            dlmp.set_timer(1000, 1, function() p:accept() end)
        end)
        "#,
    );
    let a = addr(1);
    secret_of(&hello(&mut h, a, "neo"));
    assert!(h.session.api().players().is_empty());
    assert!(h.session.api().player(PlayerId(0)).is_none());
    assert_eq!(h.session.occupied_slots(), 1, "it holds a slot");
    let mut text = [0; CHAT_LEN];
    text[..2].copy_from_slice(b"hi");
    let chat = Inbound::ClientChat { event_id: 1, text };
    assert!(packet(&mut h, a, chat).is_empty());
    assert!(packet(&mut h, a, Inbound::RequestSpawn).is_empty());
    assert!(mode_log.borrow().is_empty(), "nothing of it reached the mode");

    h.session.advance(Duration::from_millis(1100));
    event_dispatch::after_timers(&mut h.session, &mut h.host);
    assert_eq!(*mode_log.borrow(), ["connect 0"]);
    assert_eq!(h.session.api().players().len(), 1);
}

#[test]
fn an_accepted_connection_gets_the_world_time_and_weather_set_while_it_waited() {
    let mut h = gated();
    start_with_probe(
        &mut h,
        AUTH,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(p)
            dlmp.set_timer(1000, 1, function() p:accept() end)
        end)
        "#,
    );
    let a = addr(1);
    secret_of(&hello(&mut h, a, "neo"));
    assert!(h.session.api().freeze_clock(21, 40).expect("freeze").is_empty());
    assert!(h.session.api().set_world_weather(8).expect("weather").is_empty());

    h.session.advance(Duration::from_millis(1100));
    let sends = event_dispatch::after_timers(&mut h.session, &mut h.host);
    let world: Vec<_> = sends
        .iter()
        .filter(|s| s.to == [a])
        .filter_map(|s| match s.packet {
            Outbound::AuthAccepted { .. } => Some("accepted".to_string()),
            Outbound::SetTime { hours, minutes, .. } => Some(format!("time {hours}:{minutes}")),
            Outbound::SetWeather { weather, .. } => Some(format!("weather {weather}")),
            _ => None,
        })
        .collect();
    assert_eq!(world, ["accepted", "time 21:40", "weather 8"]);
}

#[test]
fn a_rejected_connection_is_told_and_frees_its_slot_without_a_disconnect() {
    let mut h = gated();
    let (_, mode_log) = mode(&mut h);
    let (_, auth_log) = start_with_probe(
        &mut h,
        AUTH,
        r#"
        local first
        dlmp.add_event_handler("player_auth", dlmp.root, function(p)
            if first == nil then
                first = p
                assert(p:reject("Not on the list."))
            else
                local ok, err = first:accept()
                probe(tostring(ok) .. " " .. err .. " " .. tostring(first == p))
            end
        end)
        "#,
    );
    let sends = hello(&mut h, addr(1), "neo");
    assert_eq!(kick_reason(&sends, addr(1)).as_deref(), Some("Not on the list."));
    assert_eq!(h.session.occupied_slots(), 0);
    // The next connection takes the freed id: the old handle does not reach it.
    secret_of(&hello(&mut h, addr(2), "trinity"));
    assert_eq!(
        *auth_log.borrow(),
        ["nil no connection waits for login as player id 0 false"]
    );
    assert!(mode_log.borrow().is_empty());
}

#[test]
fn a_failing_auth_handler_rejects_the_connection() {
    let mut h = gated();
    start_with_probe(
        &mut h,
        AUTH,
        r#"dlmp.add_event_handler("player_auth", dlmp.root, function() error("boom") end)"#,
    );
    let sends = hello(&mut h, addr(1), "neo");
    assert_eq!(kick_reason(&sends, addr(1)).as_deref(), Some("Login failed."));
    assert_eq!(h.session.occupied_slots(), 0);
}

#[test]
fn an_undecided_connection_times_out_though_it_keeps_its_link_alive() {
    let mut h = gated();
    h.session.set_auth(Some(Duration::from_secs(10)));
    start_with_probe(
        &mut h,
        AUTH,
        r#"dlmp.add_event_handler("player_auth", dlmp.root, function() end)"#,
    );
    let a = addr(1);
    secret_of(&hello(&mut h, a, "neo"));
    let mut told = None;
    for _ in 0..4 {
        h.session.advance(Duration::from_secs(3));
        packet(&mut h, a, Inbound::RequestSpawn);
        told = told.or_else(|| kick_reason(&h.session.tick(), a));
    }
    assert_eq!(told.as_deref(), Some("Login timed out."));
    assert_eq!(h.session.occupied_slots(), 0);
}

#[test]
fn a_hello_again_in_preauth_closes_its_connection_without_a_second_player_auth() {
    let mut h = gated();
    let (_, auth_log) = start_with_probe(
        &mut h,
        AUTH,
        r#"dlmp.add_event_handler("player_auth", dlmp.root, function(p) probe("auth " .. p:id()) end)"#,
    );
    hello(&mut h, addr(1), "neo");
    h.session.take_closing();
    assert!(hello(&mut h, addr(1), "neo").is_empty());
    assert_eq!(
        h.session.take_closing(),
        vec![(addr(1), crate::session::CloseCode::ProtocolError)]
    );
    assert_eq!(*auth_log.borrow(), ["auth 0"]);
    assert_eq!(h.session.occupied_slots(), 1);
}

#[test]
fn a_waiting_name_is_taken_and_a_bye_frees_the_slot() {
    let mut h = gated();
    start_with_probe(
        &mut h,
        AUTH,
        r#"dlmp.add_event_handler("player_auth", dlmp.root, function() end)"#,
    );
    secret_of(&hello(&mut h, addr(1), "neo"));
    let refused = hello(&mut h, addr(2), "NEO");
    assert!(matches!(
        refused.first().map(|s| &s.packet),
        Some(Outbound::ConnectReject {
            reason: ConnectRefusal::NameTaken,
            ..
        })
    ));
    closed(&mut h, addr(2));
    assert_eq!(h.session.occupied_slots(), 1, "the refused connection held nothing");
    closed(&mut h, addr(1));
    assert_eq!(h.session.occupied_slots(), 0);
}

#[test]
fn stopping_the_auth_resource_disconnects_everyone_and_lets_nobody_in() {
    let mut h = gated();
    let (_, mode_log) = mode(&mut h);
    let (auth, _) = start_with_probe(
        &mut h,
        AUTH,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(p)
            if p:name() == "player" then p:accept() end
        end)
        "#,
    );
    secret_of(&hello(&mut h, addr(1), "player"));
    secret_of(&hello(&mut h, addr(2), "waiting"));
    assert!(
        h.host.stop_resource(auth).is_err(),
        "it ends sessions, so only under a dispatch context"
    );

    let (stopped, mut sends) = h.run_in_dispatch(|h| h.stop_resource(auth));
    stopped.expect("stops");
    sends.extend(event_dispatch::lifecycle(&mut h.session, &mut h.host));
    let reason = Some("The server's login stopped.");
    assert_eq!(kick_reason(&sends, addr(1)).as_deref(), reason);
    assert_eq!(kick_reason(&sends, addr(2)).as_deref(), reason);
    assert_eq!(*mode_log.borrow(), ["connect 0", "disconnect 0"]);
    assert_eq!(h.session.occupied_slots(), 0);

    let refused = hello(&mut h, addr(3), "late");
    assert!(matches!(
        refused.as_slice(),
        [Send {
            packet: Outbound::ConnectReject {
                reason: ConnectRefusal::AuthUnavailable,
                ..
            },
            ..
        }]
    ));
    assert_eq!(h.session.occupied_slots(), 0, "refused before a slot");
}

#[test]
fn the_auth_resource_hears_every_end_of_a_waiting_connection_but_its_own_decision() {
    let mut h = gated();
    let (_, log) = start_with_probe(
        &mut h,
        AUTH,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(p)
            if p:name() == "player" then p:accept() elseif p:name() == "refused" then p:reject("no") end
        end)
        dlmp.add_event_handler("player_auth_disconnect", dlmp.root, function(p, reason)
            probe(reason .. " " .. p:id() .. " " .. tostring(p:name()) .. " " .. tostring(p:accept()))
        end)
        "#,
    );
    hello(&mut h, addr(1), "player");
    hello(&mut h, addr(2), "refused");
    assert!(log.borrow().is_empty(), "its own decisions are not told back");

    secret_of(&hello(&mut h, addr(3), "bye"));
    closed(&mut h, addr(3));
    assert_eq!(*log.borrow(), ["quit 1 nil nil"]);

    // A short decision time for the next connection, kept alive meanwhile.
    h.session.set_auth(Some(Duration::from_secs(10)));
    secret_of(&hello(&mut h, addr(4), "slow"));
    for _ in 0..4 {
        h.session.advance(Duration::from_secs(3));
        packet(&mut h, addr(4), Inbound::RequestSpawn);
        h.session.tick();
        event_dispatch::lifecycle(&mut h.session, &mut h.host);
    }
    assert_eq!(log.borrow().last().map(String::as_str), Some("auth_timeout 1 nil nil"));

    // A connection that goes quiet; the accepted player goes too, as a player.
    h.session.set_auth(Some(Duration::from_secs(120)));
    hello(&mut h, addr(5), "quiet");
    h.session.advance(Duration::from_secs(16));
    h.session.tick();
    event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(log.borrow().last().map(String::as_str), Some("timeout 1 nil nil"));

    hello(&mut h, addr(6), "banned");
    h.session.api().ban_ip(addr(6).ip(), "", None).expect("banned");
    event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(
        *log.borrow(),
        [
            "quit 1 nil nil",
            "auth_timeout 1 nil nil",
            "timeout 1 nil nil",
            "kicked 0 nil nil"
        ]
    );
    assert_eq!(h.session.occupied_slots(), 0);
}

#[test]
fn a_failed_auth_handler_still_lets_the_resource_clean_up() {
    // The handler keeps state before it fails; the core's refusal is not the resource's decision, so
    // `player_auth_disconnect` reaches it with `error`.
    let mut h = gated();
    let (_, log) = start_with_probe(
        &mut h,
        AUTH,
        r#"
        local held = {}
        dlmp.add_event_handler("player_auth", dlmp.root, function(p)
            held[p:id()] = true
            error("boom")
        end)
        dlmp.add_event_handler("player_auth_disconnect", dlmp.root, function(p, reason)
            probe(reason .. " " .. tostring(held[p:id()]))
            held[p:id()] = nil
        end)
        "#,
    );
    let sends = hello(&mut h, addr(1), "neo");
    assert_eq!(kick_reason(&sends, addr(1)).as_deref(), Some("Login failed."));
    assert_eq!(*log.borrow(), ["error true"]);
    assert_eq!(h.session.occupied_slots(), 0);
}

#[test]
fn a_ban_turns_a_waiting_connection_away() {
    let mut h = gated();
    start_with_probe(
        &mut h,
        AUTH,
        r#"dlmp.add_event_handler("player_auth", dlmp.root, function() end)"#,
    );
    let a = addr(1);
    secret_of(&hello(&mut h, a, "neo"));
    let sends = h.session.api().ban_ip(a.ip(), "", None).expect("banned");
    assert!(kick_reason(&sends, a).is_some());
    assert_eq!(h.session.occupied_slots(), 0);
}

#[test]
fn the_auth_resource_reads_one_credential_id_per_computer_and_server_and_nil_without_one() {
    let mut h = gated();
    let log = credential_probe(&mut h);
    let first = credential_hello(&h.session, addr(1), "neo", 7, [1; 32]);
    hello_packet(&mut h, addr(1), first);
    // The same computer again, from another port and attempt.
    let again = credential_hello(&h.session, addr(2), "neo", 7, [2; 32]);
    hello_packet(&mut h, addr(2), again);
    let other = credential_hello(&h.session, addr(3), "neo", 8, [3; 32]);
    hello_packet(&mut h, addr(3), other);
    hello(&mut h, addr(4), "neo");
    let log = log.borrow();
    assert_eq!(log.len(), 4);
    assert_eq!(log[0].len(), 64);
    assert!(log[0].bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    assert_eq!(log[0], log[1], "the same key is the same id");
    assert_ne!(log[0], log[2], "another key is another id");
    assert_eq!(log[3], "nil");
}

#[test]
fn a_false_or_replayed_credential_proof_opens_nothing() {
    let mut h = gated();
    let log = credential_probe(&mut h);
    let a = addr(1);
    // A proof for another connection.
    let forged = Hello {
        binding: [9; 32],
        ..credential_hello(&h.session, a, "neo", 7, [1; 32])
    };
    let sends = hello_packet(&mut h, a, forged);
    assert!(matches!(
        sends.as_slice(),
        [Send {
            packet: Outbound::ConnectReject {
                reason: ConnectRefusal::InvalidCredential,
                ..
            },
            ..
        }]
    ));
    assert!(log.borrow().is_empty(), "the auth resource never hears of it");
    // A recorded Hello replayed on a connection of its own: that connection has another binding.
    let recorded = credential_hello(&h.session, a, "neo", 7, [2; 32]);
    hello_packet(&mut h, a, recorded);
    assert_eq!(log.borrow().len(), 1);
    let replayed = hello_packet(
        &mut h,
        addr(2),
        Hello {
            binding: [3; 32],
            ..recorded
        },
    );
    assert!(matches!(
        replayed.as_slice(),
        [Send {
            packet: Outbound::ConnectReject {
                reason: ConnectRefusal::InvalidCredential,
                ..
            },
            ..
        }]
    ));
    assert_eq!(log.borrow().len(), 1, "and no second login");
}

#[test]
fn a_waiting_connection_is_told_so_and_hears_auth_accepted_before_its_join() {
    let mut h = gated();
    start_with_probe(
        &mut h,
        AUTH,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(p)
            dlmp.set_timer(1000, 1, function() p:accept() end)
        end)
        "#,
    );
    let a = addr(1);
    let pending = |sends: &[Send]| {
        matches!(
            sends,
            [Send {
                packet: Outbound::ServerHello { auth_pending: true, .. },
                ..
            }]
        )
    };
    assert!(pending(&hello(&mut h, a, "neo")));
    h.session.advance(Duration::from_millis(1100));
    let joined = event_dispatch::after_timers(&mut h.session, &mut h.host);
    let first = joined.iter().find(|s| s.to == [a]).map(|s| s.packet.clone());
    assert_eq!(
        first,
        Some(Outbound::AuthAccepted { event_id: 1 }),
        "the first event of its lane"
    );
}

#[test]
fn a_guest_joins_at_once_without_auth_accepted() {
    let mut h = Harness::new();
    let sends = hello(&mut h, addr(1), "guest");
    assert!(matches!(
        sends[0].packet,
        Outbound::ServerHello {
            auth_pending: false,
            ..
        }
    ));
    assert!(!sends.iter().any(|s| matches!(s.packet, Outbound::AuthAccepted { .. })));
}

#[test]
fn a_server_shutdown_stops_the_auth_resource_without_kicking_anyone() {
    let mut h = gated();
    start_with_probe(
        &mut h,
        AUTH,
        r#"dlmp.add_event_handler("player_auth", dlmp.root, function(p) p:accept() end)"#,
    );
    let a = addr(1);
    secret_of(&hello(&mut h, a, "neo"));
    assert_eq!(h.session.api().players().len(), 1);
    let sends = event_dispatch::shutdown(&mut h.session, &mut h.host);
    assert_eq!(kick_reason(&sends, a), None, "the players hear no login failure");
    assert!(!h.host.auth_running());
}
