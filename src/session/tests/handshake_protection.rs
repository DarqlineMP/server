use super::*;
use crate::event::{PendingDisconnect, PendingEnd};
use crate::protocol::{ConnectRefusal, HelloCredential, KEEPALIVE_NO_RTT};
use crate::reliable::{RELIABLE_RESEND_BUDGET, RELIABLE_STALL_LIMIT, WAITING_STALL_LIMIT};
use crate::roster::MAX_CONNECTIONS_PER_IP;
use crate::session::{CloseCode, Hello};
use crate::test_support::{TEST_BINDING, connect, hello_of, hello_proving};

// Addresses outside loopback: loopback is exempt from the limits per IP.
fn public(last: u8, port: u16) -> SocketAddr {
    SocketAddr::from(([203, 0, 113, last], port))
}

fn raw_hello(s: &mut Session, from: SocketAddr, name: &str) -> Vec<Send> {
    s.client_hello(&hello_of(name_field(name)), from)
}

#[test]
fn the_control_secret_is_apart_from_the_public_generation() {
    let mut s = session();
    let from = addr(1);
    let sends = raw_hello(&mut s, from, "neo");
    let Outbound::ServerHello {
        token, player_token, ..
    } = sends[0].packet
    else {
        panic!("expected ServerHello");
    };
    assert_ne!(token, u64::from(player_token));
    assert_eq!(player_token, 1, "generations count up, public");
    s.closed(from);
    assert!(s.api().players().is_empty(), "the closed connection ends the session");
}

#[test]
fn a_hello_on_an_address_with_a_session_closes_that_connection_and_changes_nothing() {
    let mut s = session();
    let from = addr(1);
    raw_hello(&mut s, from, "neo");
    drain!(s, Lifecycle);
    drain!(s, Connect);
    s.take_closing();

    assert!(raw_hello(&mut s, from, "renamed").is_empty());
    assert_eq!(s.take_closing(), vec![(from, CloseCode::ProtocolError)]);
    assert_eq!(
        s.hello_gate(&hello_of(name_field("renamed")), from),
        HelloGate::Close(CloseCode::ProtocolError)
    );
    assert!(drain!(s, Lifecycle).is_empty());
    assert_eq!(name_str(&s.api().players()[0].name), "neo");
}

#[test]
fn a_hello_of_another_revision_closes_its_connection_without_an_answer() {
    let mut s = session();
    let from = addr(1);
    let hello = Hello {
        version: PROTOCOL_VERSION.wrapping_add(1),
        ..hello_of(name_field("neo"))
    };
    assert_eq!(s.hello_gate(&hello, from), HelloGate::Close(CloseCode::Version));
    assert!(s.client_hello(&hello, from).is_empty());
    assert_eq!(s.take_closing(), vec![(from, CloseCode::Version)]);
    assert!(s.api().players().is_empty());
}

#[test]
fn a_session_the_server_ends_closes_its_connection_and_one_the_client_closes_does_not_twice() {
    let mut s = session();
    let (a, b) = (addr(1), addr(2));
    raw_hello(&mut s, a, "neo");
    raw_hello(&mut s, b, "trinity");
    s.take_closing();

    s.closed(a);
    assert_eq!(
        s.take_closing(),
        vec![(a, CloseCode::Ended)],
        "the transport's close of a gone peer is a no-op"
    );
    s.advance(Duration::from_secs(30));
    s.tick();
    assert_eq!(
        s.take_closing(),
        vec![(b, CloseCode::Ended)],
        "a timed out session closes its connection"
    );
}

// The nonce and round trip of the keepalive that went to `to`.
fn keepalive_to(sends: &[Send], to: SocketAddr) -> (u32, u16) {
    let mut found = sends
        .iter()
        .filter(|send| send.to == vec![to])
        .filter_map(|send| match send.packet {
            Outbound::ServerKeepalive { nonce, rtt_ms } => Some((nonce, rtt_ms)),
            Outbound::PlayerListPing { .. } => None,
            ref other => panic!("expected a keepalive, got {other:?}"),
        });
    let keepalive = found.next().expect("a keepalive to the address");
    assert!(found.next().is_none(), "one keepalive per connection");
    keepalive
}

fn ping(s: &mut Session, id: u32) -> Option<u32> {
    s.api().player_ping(PlayerId(id))
}

#[test]
fn keepalive_reaches_every_connection_and_stops_at_removal() {
    let mut s = session();
    assert!(s.keepalive().is_empty(), "nobody to tell");
    let keepalives = |sends: &[Send]| {
        sends
            .iter()
            .filter(|snd| matches!(snd.packet, Outbound::ServerKeepalive { .. }))
            .count()
    };

    let (a, b) = (addr(1), addr(2));
    raw_hello(&mut s, a, "neo");
    raw_hello(&mut s, b, "trinity"); // both still in PreSpawn: no event would reach them
    let sends = s.keepalive();
    assert_eq!(keepalives(&sends), 2);
    assert_eq!(keepalive_to(&sends, a).1, KEEPALIVE_NO_RTT, "nothing measured yet");
    keepalive_to(&sends, b);

    s.api().kick(PlayerId(0), "bye").expect("known");
    let sends = s.keepalive();
    assert_eq!(keepalives(&sends), 1);
    keepalive_to(&sends, b);

    s.advance(Duration::from_secs(30));
    s.tick();
    assert!(s.keepalive().is_empty(), "a timed out client hears silence");
}

#[test]
fn a_pong_of_the_last_keepalive_samples_the_round_trip_once_and_the_next_keepalive_carries_it() {
    let mut s = session();
    let from = addr(1);
    raw_hello(&mut s, from, "neo"); // PreSpawn: no reliable event would measure it
    let (nonce, _) = keepalive_to(&s.keepalive(), from);
    s.advance(Duration::from_millis(80));
    assert!(s.handle(Inbound::ClientPong { nonce }, from).is_empty());
    assert_eq!(ping(&mut s, 0), Some(80));

    s.advance(Duration::from_millis(500));
    s.handle(Inbound::ClientPong { nonce }, from);
    assert_eq!(ping(&mut s, 0), Some(80), "a repeat samples nothing");

    let (nonce, rtt_ms) = keepalive_to(&s.keepalive(), from);
    assert_eq!(rtt_ms, 80);
    s.advance(Duration::from_millis(160));
    s.handle(Inbound::ClientPong { nonce }, from);
    assert_eq!(ping(&mut s, 0), Some(90), "smoothed like the acks of the lane");
}

#[test]
fn a_pong_of_an_older_or_another_nonce_samples_nothing() {
    let mut s = session();
    let from = addr(1);
    raw_hello(&mut s, from, "neo");
    let (old, _) = keepalive_to(&s.keepalive(), from);
    let (last, _) = keepalive_to(&s.keepalive(), from);
    s.advance(Duration::from_millis(40));
    if old != last {
        s.handle(Inbound::ClientPong { nonce: old }, from);
        assert_eq!(ping(&mut s, 0), None, "only the last keepalive's nonce counts");
    }
    s.handle(Inbound::ClientPong { nonce: last ^ 1 }, from);
    assert_eq!(ping(&mut s, 0), None);
    s.handle(Inbound::ClientPong { nonce: last }, from);
    assert_eq!(ping(&mut s, 0), Some(40));
}

#[test]
fn a_pong_flood_samples_once() {
    let mut s = session();
    let from = addr(1);
    raw_hello(&mut s, from, "neo");
    let (nonce, _) = keepalive_to(&s.keepalive(), from);
    s.advance(Duration::from_millis(30));
    for _ in 0..1000 {
        assert!(s.handle(Inbound::ClientPong { nonce }, from).is_empty());
        s.advance(Duration::from_millis(1));
    }
    assert_eq!(ping(&mut s, 0), Some(30));
}

#[test]
fn a_pong_from_an_address_without_a_session_changes_nothing() {
    let mut s = session();
    let from = addr(1);
    raw_hello(&mut s, from, "neo");
    let (nonce, _) = keepalive_to(&s.keepalive(), from);
    s.advance(Duration::from_secs(5));
    let seen = s.last_seen_for_test(&from);

    assert!(s.handle(Inbound::ClientPong { nonce }, addr(9)).is_empty());
    assert_eq!(ping(&mut s, 0), None);
    assert_eq!(
        s.last_seen_for_test(&from),
        seen,
        "another address's pong is no liveness"
    );
    assert_eq!(s.api().players().len(), 1, "no connection for the unknown address");

    s.handle(Inbound::ClientPong { nonce }, from);
    assert_eq!(ping(&mut s, 0), Some(5000), "the real pong still counts");
}

fn ban_refusal(sends: &[Send]) -> Option<(String, u32)> {
    match sends {
        [
            Send {
                packet:
                    Outbound::ConnectReject {
                        reason: ConnectRefusal::Banned,
                        text,
                        ban_seconds,
                        ..
                    },
                ..
            },
        ] => {
            let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
            Some((String::from_utf8_lossy(&text[..end]).into_owned(), *ban_seconds))
        }
        _ => None,
    }
}

#[test]
fn a_banned_address_is_refused_first_with_its_reason_and_time_before_a_slot_or_the_gamemode() {
    let mut s = session();
    let banned = public(1, 5000);
    s.api()
        .ban_ip(banned.ip(), "Cheating", Some(Duration::from_secs(600)))
        .expect("banned");
    s.api().ban_ip(public(3, 0).ip(), "", None).expect("banned for good");

    let HelloGate::Refuse(send) = s.hello_gate(&hello_of(name_field("neo")), banned) else {
        panic!("player_connecting never hears of it, and the refusal is decided once");
    };
    assert_eq!(ban_refusal(&[*send]).map(|(t, _)| t).as_deref(), Some("Cheating"));
    let (text, seconds) = ban_refusal(&raw_hello(&mut s, banned, "neo")).expect("a ban refusal");
    assert_eq!(text, "Cheating");
    assert!((590..=600).contains(&seconds), "{seconds}");
    assert_eq!(
        ban_refusal(&raw_hello(&mut s, banned, "x")).map(|(t, _)| t).as_deref(),
        Some("Cheating"),
        "before the name check"
    );
    assert_eq!(
        ban_refusal(&raw_hello(&mut s, public(3, 1), "neo")),
        Some((String::new(), 0)),
        "a permanent ban has no time"
    );
    assert!(s.api().players().is_empty(), "no slot");
    assert!(drain!(s, Lifecycle).is_empty() && drain!(s, Connect).is_empty());

    // Another port of the address is the same address; another address joins.
    assert!(ban_refusal(&raw_hello(&mut s, public(1, 6000), "neo")).is_some());
    assert!(matches!(
        raw_hello(&mut s, public(2, 5000), "neo")[0].packet,
        Outbound::ServerHello { .. }
    ));
}

#[test]
fn an_ended_or_lifted_ban_lets_the_address_in() {
    let mut s = session();
    let mut bans = BanList::in_memory();
    bans.ban(public(1, 0).ip(), "x", Some(1), s.unix_now() - 100)
        .expect("in memory");
    s.set_bans(bans);
    assert!(matches!(
        raw_hello(&mut s, public(1, 5000), "neo")[0].packet,
        Outbound::ServerHello { .. }
    ));
    assert!(s.api().bans().is_empty(), "an ended ban is not listed");

    let lifted = public(2, 5000);
    s.api().ban_ip(lifted.ip(), "x", None).expect("banned");
    assert!(ban_refusal(&raw_hello(&mut s, lifted, "trinity")).is_some());
    s.api().unban_ip(lifted.ip()).expect("lifted");
    assert_eq!(s.api().unban_ip(lifted.ip()), Err(ApiError::NotBanned(lifted.ip())));
    assert!(matches!(
        raw_hello(&mut s, lifted, "trinity")[0].packet,
        Outbound::ServerHello { .. }
    ));
}

#[test]
fn a_timed_ban_ends_when_the_step_calendar_passes_it() {
    let mut s = session();
    let banned = public(1, 5000);
    s.api()
        .ban_ip(banned.ip(), "x", Some(Duration::from_secs(60)))
        .expect("banned");
    s.advance(Duration::from_secs(59));
    assert_eq!(s.api().bans()[0].seconds_left, Some(1));
    assert!(ban_refusal(&raw_hello(&mut s, banned, "neo")).is_some());
    s.advance(Duration::from_secs(1));
    assert!(s.api().bans().is_empty(), "the ban ended with the step");
    assert!(matches!(
        raw_hello(&mut s, public(1, 5001), "neo")[0].packet,
        Outbound::ServerHello { .. }
    ));
}

#[test]
fn a_ban_kicks_every_connection_of_the_address_and_no_other() {
    let mut s = session();
    raw_hello(&mut s, public(1, 5000), "neo"); // id 0
    raw_hello(&mut s, public(1, 5001), "neo2"); // id 1
    raw_hello(&mut s, public(2, 5000), "trinity"); // id 2
    let _ = drain!(s, Lifecycle);

    let sends = s
        .api()
        .ban_ip(public(1, 0).ip(), "Flood", Some(Duration::from_secs(90_000)))
        .expect("banned");
    let notices: Vec<_> = sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::KickNotify { reason } => Some((send.to.clone(), reason)),
            _ => None,
        })
        .collect();
    assert_eq!(notices.len(), 2);
    for (to, reason) in &notices {
        assert_eq!(to[0].ip(), public(1, 0).ip());
        assert!(reason.starts_with(b"Banned for 1d 1h: Flood\0"), "{reason:?}");
    }
    let players = s.api().players();
    assert_eq!(players.len(), 1);
    assert_eq!(players[0].id, PlayerId(2));
    assert_eq!(drain!(s, Lifecycle).len(), 2, "two disconnects");

    for (reason, duration, error) in [
        ("123456789012345678901", None, ApiError::InvalidBanReason),
        ("bad\nreason", None, ApiError::InvalidBanReason),
        ("", Some(Duration::ZERO), ApiError::InvalidBanDuration(0)),
        (
            "",
            Some(Duration::from_secs(u64::from(u32::MAX) + 1)),
            ApiError::InvalidBanDuration(u64::from(u32::MAX) + 1),
        ),
    ] {
        assert_eq!(s.api().ban_ip(public(2, 0).ip(), reason, duration), Err(error));
    }
    assert_eq!(s.api().players().len(), 1, "a refused ban kicks nobody");
    assert_eq!(
        s.api().ban_player(PlayerId(9), "", None),
        Err(ApiError::PlayerNotFound(PlayerId(9)))
    );
}

#[test]
fn one_address_holds_a_limited_number_of_connections() {
    let mut s = session();
    let mut tokens = Vec::new();
    for i in 0..MAX_CONNECTIONS_PER_IP {
        let sends = raw_hello(&mut s, public(1, 5000 + i as u16), &format!("p{i}x"));
        let Outbound::ServerHello { token, .. } = sends[0].packet else {
            panic!("expected ServerHello");
        };
        tokens.push(token);
    }
    let over = public(1, 6000);
    let sends = raw_hello(&mut s, over, "over");
    assert!(matches!(
        sends[0].packet,
        Outbound::ConnectReject {
            reason: ConnectRefusal::TooManyConnections,
            ..
        }
    ));
    assert_eq!(s.api().players().len(), MAX_CONNECTIONS_PER_IP);

    // Another address has its own count.
    assert!(matches!(
        raw_hello(&mut s, public(2, 5000), "other")[0].packet,
        Outbound::ServerHello { .. }
    ));

    // A freed connection makes room.
    s.closed(public(1, 5000));
    assert!(matches!(
        raw_hello(&mut s, over, "over")[0].packet,
        Outbound::ServerHello { .. }
    ));
}

#[test]
fn the_config_sets_the_connection_limit() {
    let mut s = session();
    s.set_max_connections_per_ip(MAX_CONNECTIONS_PER_IP + 2);
    for i in 0..MAX_CONNECTIONS_PER_IP + 2 {
        assert!(matches!(
            raw_hello(&mut s, public(1, 5000 + i as u16), &format!("p{i}x"))[0].packet,
            Outbound::ServerHello { .. }
        ));
    }
    assert!(matches!(
        raw_hello(&mut s, public(1, 6000), "over")[0].packet,
        Outbound::ConnectReject {
            reason: ConnectRefusal::TooManyConnections,
            ..
        }
    ));

    // A lower limit leaves the held connections and refuses the next.
    s.set_max_connections_per_ip(1);
    assert_eq!(s.api().players().len(), MAX_CONNECTIONS_PER_IP + 2);
    assert!(matches!(
        raw_hello(&mut s, public(1, 6001), "next")[0].packet,
        Outbound::ConnectReject { .. }
    ));
}

#[test]
fn the_config_sets_the_connection_attempt_rate() {
    let mut s = session();
    s.set_connection_attempts_per_minute(600);
    let gate = |s: &mut Session, port: u16| s.hello_gate(&hello_of(name_field(&format!("p{port}"))), public(1, port));
    let admitted = (0..20u16)
        .filter(|i| matches!(gate(&mut s, 5000 + i), HelloGate::Gamemode(_)))
        .count();
    assert_eq!(admitted, 5, "the burst");
    assert_eq!(
        gate(&mut s, 6000),
        HelloGate::Close(CloseCode::Busy),
        "closed, not refused"
    );
    s.advance(Duration::from_millis(100));
    assert!(matches!(gate(&mut s, 6001), HelloGate::Gamemode(_)), "10 a second");
}

#[test]
fn loopback_is_exempt_from_the_connection_limit() {
    let mut s = session();
    for n in 1..=(MAX_CONNECTIONS_PER_IP as u16 + 3) {
        let from = SocketAddr::from(([127, 0, 0, 1], n));
        assert!(matches!(
            raw_hello(&mut s, from, &format!("bot{n}"))[0].packet,
            Outbound::ServerHello { .. }
        ));
    }
}

// Fills the reliable lane of a connected player with events it never acks.
fn queue_events(s: &mut Session, id: u32, count: usize) {
    for i in 0..count {
        s.api()
            .send_message(PlayerId(id), &format!("line {i}"))
            .expect("queued");
    }
}

#[test]
fn a_lane_stuck_past_the_limit_disconnects_even_while_packets_keep_coming() {
    let mut s = session();
    join(&mut s, addr(1));
    queue_events(&mut s, 0, 1);
    drain!(s, Lifecycle);
    s.advance(RELIABLE_STALL_LIMIT / 2);
    s.tick();
    assert_eq!(s.api().players().len(), 1, "within the limit");

    s.advance(RELIABLE_STALL_LIMIT);
    // A frame keeps the connection live; only the lane is stuck.
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(1),
    );
    s.tick();
    assert!(s.api().players().is_empty());
    assert_eq!(
        drain!(s, Lifecycle),
        vec![ServerEvent::PlayerDisconnected {
            id: PlayerId(0),
            reason: DisconnectReason::Overflow,
        }]
    );
}

#[test]
fn a_lane_whose_packets_wait_for_the_loop_is_not_stuck_until_they_are_handled() {
    let mut s = session();
    join(&mut s, addr(1));
    queue_events(&mut s, 0, 1);
    drain!(s, Lifecycle);
    s.advance(RELIABLE_STALL_LIMIT + Duration::from_secs(1));
    // Its acknowledgement may wait in the server's own inbox, and so may the packets that keep it live.
    s.note_inbound_waiting([addr(1)].into_iter().collect());
    s.tick();
    assert_eq!(
        s.api().players().len(),
        1,
        "the server's backlog is no stuck lane and no silence"
    );
    // Handled, they moved nothing: the lane is stuck.
    s.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: test_frame(),
        },
        addr(1),
    );
    s.tick();
    assert!(s.api().players().is_empty());
    assert_eq!(
        drain!(s, Lifecycle),
        vec![ServerEvent::PlayerDisconnected {
            id: PlayerId(0),
            reason: DisconnectReason::Overflow,
        }]
    );
}

#[test]
fn a_connection_in_pre_auth_whose_packets_wait_for_the_loop_is_not_quiet() {
    let mut s = session();
    s.set_auth(Some(Duration::from_secs(120)));
    connect(&mut s, addr(1));
    let waiting = drain!(s, Auth);
    s.advance(Duration::from_secs(30));
    s.note_inbound_waiting([addr(1)].into_iter().collect());
    s.tick();
    assert_eq!(
        s.occupied_slots(),
        1,
        "its keepalive answers may wait in the server's inbox"
    );
    assert!(drain!(s, AuthDisconnect).is_empty());
    // Handled, nothing of it came since: it is quiet.
    s.tick();
    assert_eq!(s.occupied_slots(), 0);
    assert_eq!(
        drain!(s, AuthDisconnect),
        vec![PendingDisconnect {
            id: waiting[0].id,
            token: waiting[0].token,
            reason: PendingEnd::Timeout,
        }]
    );
}

#[test]
fn packets_kept_waiting_do_not_hold_off_a_stuck_lane_for_ever() {
    let mut s = session();
    join(&mut s, addr(1));
    queue_events(&mut s, 0, 1);
    drain!(s, Lifecycle);
    s.advance(WAITING_STALL_LIMIT + Duration::from_secs(1));
    // The server's backlog is one pass over the connections; a queue that never empties is the client's doing.
    s.note_inbound_waiting([addr(1)].into_iter().collect());
    s.tick();
    assert!(s.api().players().is_empty());
}

#[test]
fn an_acked_lane_is_not_stuck() {
    let mut s = session();
    join(&mut s, addr(1));
    let sends = s.api().send_message(PlayerId(0), "line").expect("queued");
    let Outbound::ServerMessage { event_id, .. } = sends.packet else {
        panic!("expected a reliable message");
    };
    s.advance(RELIABLE_STALL_LIMIT * 2);
    s.handle(Inbound::ClientAck { ack: event_id }, addr(1));
    s.tick();
    assert_eq!(s.api().players().len(), 1);
}

#[test]
fn resends_per_tick_stay_within_the_budget_per_connection() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    for a in [addr(1), addr(2)] {
        s.handle(Inbound::ClientAck { ack: u32::MAX }, a);
    }
    queue_events(&mut s, 0, RELIABLE_RESEND_BUDGET * 3);
    queue_events(&mut s, 1, 2);
    s.advance(RELIABLE_RTO_MIN + Duration::from_millis(20));
    let sends = s.reliable_tick();
    let to = |a| sends.iter().filter(|send| send.to == vec![a]).count();
    assert_eq!(to(addr(1)), RELIABLE_RESEND_BUDGET);
    assert_eq!(to(addr(2)), 2, "one peer's backlog does not eat another's resends");
}

// A credential of the key with `seed`, proven for the connection of `binding`.
fn credential_for(s: &Session, binding: &[u8; 32], seed: u8) -> HelloCredential {
    use ed25519_dalek::{Signer, SigningKey};
    let signer = SigningKey::from_bytes(&[seed; 32]);
    let message = crate::protocol::credential_message(&s.identity().public_key(), binding);
    HelloCredential {
        key: signer.verifying_key().to_bytes(),
        proof: signer.sign(&message).to_bytes(),
    }
}

fn with_credential(name: &str, credential: HelloCredential) -> Hello {
    Hello {
        credential,
        ..hello_of(name_field(name))
    }
}

#[test]
fn a_credential_counts_only_for_the_connection_it_signed() {
    let mut s = session();
    s.set_identity(crate::identity::Identity::from_seed([0x42; 32]));

    let credential = credential_for(&s, &TEST_BINDING, 0x33);
    assert!(joined(
        &s.client_hello(&with_credential("neo", credential), public(1, 5000))
    ));
    let held = s.roster.control_binding(0).and_then(|binding| binding.credential);
    assert_eq!(held, Some(credential.key), "the connection holds the proven key");

    // A proof captured from one connection is worth nothing on another: its binding differs.
    let replayed = Hello {
        binding: [0x6C; 32],
        ..with_credential("trinity", credential)
    };
    assert_eq!(
        refusal(&s.client_hello(&replayed, public(2, 5000))).map(|r| r.0),
        Some(ConnectRefusal::InvalidCredential)
    );
    // Another server's key does not verify either.
    let mut foreign = session();
    foreign.set_identity(crate::identity::Identity::from_seed([0x43; 32]));
    let theirs = credential_for(&foreign, &TEST_BINDING, 0x33);
    assert_eq!(
        refusal(&s.client_hello(&with_credential("morpheus", theirs), public(3, 5000))).map(|r| r.0),
        Some(ConnectRefusal::InvalidCredential)
    );
    assert_eq!(s.api().players().len(), 1);
}

// --- a rejoin of the same device (ADR 0111) ------------------------------------------------------

fn keyed() -> Session {
    let mut s = session();
    s.set_identity(crate::identity::Identity::from_seed([0x42; 32]));
    s
}

// A hello through the server loop's steps: the gate, the takeover, the departures it left taken, then the answer.
// Returns what the takeover sent, the departures and the answer.
fn rejoin(s: &mut Session, hello: &Hello, from: SocketAddr) -> (Vec<Send>, Vec<ServerEvent>, Vec<Send>) {
    match s.hello_gate(hello, from) {
        HelloGate::Gamemode(_) => {}
        HelloGate::Refuse(refusal) => return (vec![], vec![], vec![*refusal]),
        HelloGate::Close(code) => panic!("closed with {code:?}"),
    }
    let takeover = s.take_over(hello, from);
    let departures = drain!(s, Lifecycle);
    (takeover, departures, s.client_hello(hello, from))
}

// The (player_id, player_token) an answer admitted.
fn admitted(answer: &[Send]) -> (u32, u32) {
    match answer.first().map(|s| &s.packet) {
        Some(&Outbound::ServerHello { id, player_token, .. }) => (id, player_token),
        other => panic!("expected ServerHello, got {other:?}"),
    }
}

#[test]
fn a_rejoin_proving_the_same_device_credential_replaces_the_lingering_session() {
    let mut s = keyed();
    let (old, new, watcher) = (addr(1), addr(2), addr(3));
    let first = hello_proving(&s, name_field("neo"), 0x33);
    let (id, player_token) = admitted(&rejoin(&mut s, &first, old).2);
    connect(&mut s, watcher);
    drain!(s, Lifecycle);
    s.take_closing();

    let hello = hello_proving(&s, name_field("NEO"), 0x33);
    let (takeover, departures, answer) = rejoin(&mut s, &hello, new);
    assert_eq!(
        takeover,
        vec![Send {
            to: vec![watcher],
            packet: Outbound::PlayerLeave { id, player_token },
        }]
    );
    assert_eq!(
        departures,
        vec![ServerEvent::PlayerDisconnected {
            id: PlayerId(id),
            reason: DisconnectReason::Replaced,
        }]
    );
    assert_eq!(
        s.take_closing(),
        vec![(old, CloseCode::Ended)],
        "the old connection is closed"
    );
    let (new_id, new_token) = admitted(&answer);
    assert_eq!(new_id, id, "the slot it freed");
    assert_ne!(new_token, player_token, "a new session, not the old one resumed");
    let named = s.api().player(PlayerId(new_id)).map(|p| name_str(&p.name));
    assert_eq!(named.as_deref(), Some("NEO"));
    let held = s.roster.control_binding(new_id).and_then(|binding| binding.credential);
    assert_eq!(held, Some(hello.credential.key));
}

#[test]
fn only_the_same_proven_credential_replaces_a_name_holder() {
    let mut s = keyed();
    let neo = hello_proving(&s, name_field("neo"), 0x33);
    rejoin(&mut s, &neo, addr(1));
    raw_hello(&mut s, addr(2), "trinity");
    drain!(s, Lifecycle);

    let name_taken = Some(ConnectRefusal::NameTaken);
    let another_key = hello_proving(&s, name_field("neo"), 0x34);
    assert_eq!(
        refusal(&rejoin(&mut s, &another_key, addr(3)).2).map(|r| r.0),
        name_taken
    );
    assert_eq!(
        refusal(&raw_hello(&mut s, addr(3), "neo")).map(|r| r.0),
        name_taken,
        "no key at all"
    );
    let holder_without_key = hello_proving(&s, name_field("trinity"), 0x33);
    assert_eq!(
        refusal(&rejoin(&mut s, &holder_without_key, addr(3)).2).map(|r| r.0),
        name_taken
    );

    // The holder's key with a proof made for another connection: refused before anybody leaves, and like another key,
    // so the refusal does not tell whose key it is.
    let replayed = Hello {
        binding: [0x6C; 32],
        ..hello_proving(&s, name_field("neo"), 0x33)
    };
    let (takeover, departures, answer) = rejoin(&mut s, &replayed, addr(3));
    assert_eq!(refusal(&answer).map(|r| r.0), name_taken);
    assert!(s.take_over(&replayed, addr(3)).is_empty());
    assert!(takeover.is_empty() && departures.is_empty() && drain!(s, Lifecycle).is_empty());
    assert_eq!(s.api().players().len(), 2);
}

#[test]
fn client_hello_takes_only_a_free_name() {
    let mut s = keyed();
    let hello = hello_proving(&s, name_field("neo"), 0x33);
    rejoin(&mut s, &hello, addr(1));
    // Without the takeover the holder stays, and so does its name.
    assert_eq!(
        refusal(&s.client_hello(&hello, addr(2))).map(|r| r.0),
        Some(ConnectRefusal::NameTaken)
    );
    assert_eq!(s.api().players().len(), 1);
}

#[test]
fn a_rejoin_takes_the_slot_and_the_address_share_of_the_session_it_replaces() {
    let mut s = keyed();
    s.set_max_players(1);
    s.set_max_connections_per_ip(1);
    let hello = hello_proving(&s, name_field("neo"), 0x33);
    rejoin(&mut s, &hello, public(1, 5000));
    assert_eq!(
        refusal(&raw_hello(&mut s, public(2, 5000), "trinity")).map(|r| r.0),
        Some(ConnectRefusal::ServerFull)
    );
    drain!(s, Lifecycle);

    let (_, departures, answer) = rejoin(&mut s, &hello, public(1, 5001));
    assert_eq!(departures.len(), 1);
    assert!(
        matches!(answer[0].packet, Outbound::ServerHello { id: 0, .. }),
        "{answer:?}"
    );
}

#[test]
fn a_rejoin_ends_a_connection_still_in_pre_auth_for_the_auth_resource() {
    let mut s = keyed();
    s.set_auth(Some(Duration::from_secs(120)));
    let hello = hello_proving(&s, name_field("neo"), 0x33);
    rejoin(&mut s, &hello, addr(1));
    let waiting = drain!(s, Auth);
    s.take_closing();

    let (takeover, departures, answer) = rejoin(&mut s, &hello, addr(2));
    assert!(
        takeover.is_empty() && departures.is_empty(),
        "no player left: there was none"
    );
    assert_eq!(
        drain!(s, AuthDisconnect),
        vec![PendingDisconnect {
            id: waiting[0].id,
            token: waiting[0].token,
            reason: PendingEnd::Replaced,
        }]
    );
    assert_eq!(s.take_closing(), vec![(addr(1), CloseCode::Ended)]);
    assert!(matches!(
        answer[0].packet,
        Outbound::ServerHello { auth_pending: true, .. }
    ));
}

// --- server password -----------------------------------------------------------------------------

// A session with `password` under one key for all the tests, so a proof's key is derived once per password.
fn locked(password: &str) -> Session {
    let mut s = session();
    s.set_identity(crate::identity::Identity::from_seed([0x24; 32]));
    s.set_password(Some(password.into()));
    s
}

// A hello proving `password` for this server and the connection of `binding`.
fn hello_with(s: &Session, name: &str, password: Option<&str>, binding: [u8; 32]) -> Hello {
    let server = s.identity().public_key();
    let password_proof = password.map_or([0; 32], |p| {
        crate::protocol::password_proof(&crate::test_support::password_key(p, &server), &server, &binding)
    });
    Hello {
        version: PROTOCOL_VERSION,
        name: name_field(name),
        binding,
        password_proof,
        credential: HelloCredential::NONE,
    }
}

fn refusal(sends: &[Send]) -> Option<(ConnectRefusal, u32)> {
    match sends.first().map(|s| &s.packet) {
        Some(Outbound::ConnectReject {
            reason, ban_seconds, ..
        }) => Some((*reason, *ban_seconds)),
        _ => None,
    }
}

fn joined(sends: &[Send]) -> bool {
    matches!(sends.first().map(|s| &s.packet), Some(Outbound::ServerHello { .. }))
}

#[test]
fn without_a_password_any_proof_joins() {
    let mut s = session();
    assert!(!s.password_required());
    let a = public(1, 5000);
    let hello = hello_with(&s, "neo", Some("anything"), [1; 32]);
    assert!(joined(&s.client_hello(&hello, a)));
}

#[test]
fn a_password_admits_only_its_proof_for_this_connection_and_server() {
    let mut s = locked("пароль с пробелом");
    assert!(s.password_required());
    let a = addr(1); // loopback: no limit on wrong passwords, every case is checked
    let wrong = |s: &mut Session, hello: Hello| refusal(&s.client_hello(&hello, a));

    for (n, password) in [None, Some("Пароль с пробелом")].into_iter().enumerate() {
        let hello = hello_with(&s, "neo", password, [n as u8 + 1; 32]);
        assert_eq!(
            wrong(&mut s, hello),
            Some((ConnectRefusal::WrongPassword, 0)),
            "{password:?}"
        );
    }
    // The right password, but proven for another connection or server.
    let other_connection = Hello {
        binding: [9; 32],
        ..hello_with(&s, "neo", Some("пароль с пробелом"), [8; 32])
    };
    assert_eq!(
        wrong(&mut s, other_connection),
        Some((ConnectRefusal::WrongPassword, 0))
    );
    let foreign = Hello {
        password_proof: crate::protocol::password_proof(
            &crate::test_support::password_key("пароль с пробелом", &[0x42; 32]),
            &[0x42; 32],
            &[10; 32],
        ),
        ..hello_with(&s, "neo", None, [10; 32])
    };
    assert_eq!(wrong(&mut s, foreign), Some((ConnectRefusal::WrongPassword, 0)));
    assert!(s.api().players().is_empty(), "no slot for any of them");
    assert!(drain!(s, Lifecycle).is_empty());

    let right = hello_with(&s, "neo", Some("пароль с пробелом"), [11; 32]);
    assert!(joined(&s.client_hello(&right, addr(2))));
}

#[test]
fn the_password_comes_after_a_ban_and_before_the_name() {
    let mut s = locked("secret");
    let banned = public(1, 5000);
    s.api().ban_ip(banned.ip(), "", None).expect("banned");
    let hello = hello_with(&s, "ab", None, [1; 32]);
    assert_eq!(
        refusal(&s.client_hello(&hello, banned)).map(|r| r.0),
        Some(ConnectRefusal::Banned)
    );
    let a = public(2, 5000);
    let hello = hello_with(&s, "ab", None, [1; 32]);
    assert_eq!(
        refusal(&s.client_hello(&hello, a)).map(|r| r.0),
        Some(ConnectRefusal::WrongPassword),
        "no word about the name without the password"
    );
    let hello = hello_with(&s, "ab", Some("secret"), [2; 32]);
    assert_eq!(
        refusal(&s.client_hello(&hello, a)).map(|r| r.0),
        Some(ConnectRefusal::InvalidName)
    );
}

#[test]
fn a_hello_whose_password_turned_wrong_after_the_gate_is_charged_once() {
    let mut s = locked("old");
    let a = public(1, 5000);
    // Five wrong passwords fit the burst: none of these hellos may count twice.
    for n in 0..5u8 {
        s.set_password(Some("old".into()));
        let hello = hello_with(&s, "neo", Some("old"), [n; 32]);
        assert!(matches!(s.hello_gate(&hello, a), HelloGate::Gamemode(_)));
        // A `player_connecting` handler changed the password.
        s.set_password(Some("new".into()));
        assert!(s.take_over(&hello, a).is_empty());
        assert_eq!(
            refusal(&s.client_hello(&hello, a)),
            Some((ConnectRefusal::WrongPassword, 0)),
            "hello {n}"
        );
    }
}

#[test]
fn wrong_passwords_are_limited_per_address_and_every_connection_is_a_guess() {
    let mut s = locked("secret");
    let a = public(1, 5000);
    for n in 0..5u8 {
        let hello = hello_with(&s, "neo", Some("guess"), [n; 32]);
        assert_eq!(
            refusal(&s.client_hello(&hello, a)),
            Some((ConnectRefusal::WrongPassword, 0))
        );
    }
    // Five spent: the next is not checked, even the right one, and says how long to wait.
    for password in ["guess", "secret"] {
        let hello = hello_with(&s, "neo", Some(password), [0x55; 32]);
        let Some((ConnectRefusal::PasswordAttempts, wait)) = refusal(&s.client_hello(&hello, a)) else {
            panic!("{password}: over the limit");
        };
        assert!((1..=30).contains(&wait), "{wait}");
    }
    // Another address is not affected.
    let b = public(2, 5000);
    assert!(joined(
        &s.client_hello(&hello_with(&s, "neo", Some("secret"), [1; 32]), b)
    ));
    // One more try after the wait.
    s.advance(Duration::from_secs(30));
    assert!(joined(
        &s.client_hello(&hello_with(&s, "trinity", Some("secret"), [0x66; 32]), a)
    ));
}

#[test]
fn a_full_password_table_still_lets_a_right_password_in() {
    let mut s = locked("secret");
    let far = |i: usize| SocketAddr::from(([198, 18, (i >> 8) as u8, i as u8], 5000));
    for i in 0..crate::handshake::MAX_TRACKED_ADDRESSES {
        let hello = hello_with(&s, "neo", Some("guess"), [1; 32]);
        assert_eq!(
            refusal(&s.client_hello(&hello, far(i))),
            Some((ConnectRefusal::WrongPassword, 0))
        );
    }
    s.advance(Duration::from_secs(1));
    // New addresses share one slow bucket instead of a refusal for all of them.
    let new = |i: u8| SocketAddr::from(([198, 51, 100, i], 5000));
    assert!(joined(
        &s.client_hello(&hello_with(&s, "neo", Some("secret"), [1; 32]), new(1))
    ));
    for i in 2..7 {
        let hello = hello_with(&s, "trinity", Some("guess"), [1; 32]);
        assert_eq!(
            refusal(&s.client_hello(&hello, new(i))),
            Some((ConnectRefusal::WrongPassword, 0))
        );
    }
    let late = new(7);
    assert_eq!(
        refusal(&s.client_hello(&hello_with(&s, "trinity", Some("secret"), [1; 32]), late)),
        Some((ConnectRefusal::PasswordAttempts, 1))
    );
    s.advance(Duration::from_secs(1));
    assert!(joined(
        &s.client_hello(&hello_with(&s, "trinity", Some("secret"), [2; 32]), late)
    ));
}

#[test]
fn loopback_is_exempt_from_the_password_limit() {
    let mut s = locked("secret");
    let a = addr(1);
    for n in 0..20u8 {
        let hello = hello_with(&s, "neo", Some("guess"), [n; 32]);
        assert_eq!(
            refusal(&s.client_hello(&hello, a)),
            Some((ConnectRefusal::WrongPassword, 0))
        );
    }
    assert!(joined(
        &s.client_hello(&hello_with(&s, "neo", Some("secret"), [99; 32]), a)
    ));
}

#[test]
fn a_new_password_keeps_the_players_in() {
    let mut s = locked("old");
    let a = public(1, 5000);
    let hello = hello_with(&s, "neo", Some("old"), [1; 32]);
    assert!(joined(&s.client_hello(&hello, a)));
    s.api().set_server_password(Some("new")).expect("valid");
    assert_eq!(s.api().players().len(), 1);
    s.api().set_server_password(Some("")).expect("empty clears");
    assert!(!s.password_required());
    assert_eq!(
        s.api().set_server_password(Some(&"x".repeat(65))),
        Err(crate::sdk::ApiError::InvalidPassword)
    );
    assert_eq!(
        s.api().set_server_password(Some("tab\there")),
        Err(crate::sdk::ApiError::InvalidPassword)
    );
}

#[test]
fn the_gate_refuses_a_wrong_password_before_the_gamemode() {
    let mut s = locked("secret");
    let a = public(1, 5000);
    let HelloGate::Refuse(send) = s.hello_gate(&hello_with(&s, "neo", None, [1; 32]), a) else {
        panic!("player_connecting never hears of it");
    };
    assert_eq!(refusal(&[*send]).map(|r| r.0), Some(ConnectRefusal::WrongPassword));
}

#[test]
fn a_refusal_and_a_kick_travel_as_the_close_of_their_connection() {
    use crate::session::{Carriage, datagrams};
    let mut s = locked("secret");
    let a = public(1, 5000);
    let refused = s.client_hello(&hello_with(&s, "neo", Some("guess"), [1; 32]), a);
    let wire = datagrams(&refused);
    assert_eq!(wire.len(), 1);
    assert_eq!(wire[0].carriage, Carriage::Close(CloseCode::Refused));
    assert_eq!(
        wire[0].bytes.len(),
        26,
        "no key and no signature: the connection proved the server"
    );

    let joined = s.client_hello(&hello_with(&s, "neo", Some("secret"), [2; 32]), public(2, 5000));
    assert_eq!(datagrams(&joined)[0].carriage, Carriage::Hello);
    let kick = s.api().kick(PlayerId(0), "bye").expect("known");
    let notice = datagrams(&kick)
        .into_iter()
        .find(|d| d.to == vec![public(2, 5000)])
        .expect("the kicked player's notice");
    assert_eq!(notice.carriage, Carriage::Close(CloseCode::Kicked));
}
