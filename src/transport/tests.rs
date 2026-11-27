//! The listener against a client of the game connection's own handshake, on loopback.

use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

use dlmp_game::{ClientHandshake, ClientStep, CloseCode, Frame, MAX_DATAGRAM_LEN, close_payload, parse_close};

use super::*;
use crate::protocol::QUERY_REQUEST_LEN;
use crate::session::{Carriage, Datagram};

const WAIT: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(500);

const LIMITS: Limits = Limits {
    connections: 16,
    connections_per_ip: 4,
    answer: Duration::from_secs(5),
    hello: Duration::from_secs(3),
    linger: Duration::from_millis(200),
    handshakes_per_sec: 1.0,
    queued_datagrams: 4096,
    limit_local: false,
};

struct Listening {
    hub: Hub,
    addr: SocketAddr,
    key: [u8; 32],
}

fn listening(limits: Limits) -> Listening {
    let identity = Identity::generate().expect("OS randomness");
    let socket = UdpSocket::bind("127.0.0.1:0").expect("bind");
    let hub = listen(&identity, socket, limits).expect("the listener");
    let addr = hub.local_addr().expect("address");
    Listening {
        hub,
        addr,
        key: identity.public_key(),
    }
}

fn socket() -> UdpSocket {
    let socket = UdpSocket::bind("127.0.0.1:0").expect("bind");
    socket
        .set_read_timeout(Some(Duration::from_millis(50)))
        .expect("timeout");
    socket
}

// The next datagram from `server` within `limit`.
fn receive(socket: &UdpSocket, server: SocketAddr, limit: Duration) -> Option<Vec<u8>> {
    let deadline = Instant::now() + limit;
    let mut buf = [0u8; 2048];
    while Instant::now() < deadline {
        if let Ok((n, sender)) = socket.recv_from(&mut buf)
            && sender == server
        {
            return Some(buf[..n].to_vec());
        }
    }
    None
}

// The handshake from `socket`, resending as a client does; None when no answer completes it within `limit`.
fn handshake_within(
    socket: &UdpSocket,
    server: SocketAddr,
    key: &[u8; 32],
    limit: Duration,
) -> Option<dlmp_game::Connection> {
    let mut handshake = ClientHandshake::new(key).expect("a key");
    let deadline = Instant::now() + limit;
    let mut buf = [0u8; 2048];
    let mut resend = Instant::now();
    while Instant::now() < deadline {
        if Instant::now() >= resend {
            socket.send_to(handshake.datagram(), server).expect("send");
            resend = Instant::now() + dlmp_game::RESEND;
        }
        if let Ok((n, _)) = socket.recv_from(&mut buf) {
            match handshake.handle(&buf[..n]) {
                ClientStep::Send => resend = Instant::now(),
                ClientStep::Done(connection) => return Some(*connection),
                ClientStep::WrongIdentity => return None,
                ClientStep::Ignored => {}
            }
        }
    }
    None
}

fn handshake(socket: &UdpSocket, l: &Listening) -> dlmp_game::Connection {
    handshake_within(socket, l.addr, &l.key, WAIT).expect("the handshake")
}

fn send(socket: &UdpSocket, l: &Listening, connection: &dlmp_game::Connection, frame: Frame, payload: &[u8]) {
    let sealed = connection.sealer.seal(frame, payload).expect("fits");
    socket.send_to(&sealed, l.addr).expect("send");
}

// The next frame of `connection` from the listener.
fn frame(socket: &UdpSocket, l: &Listening, connection: &mut dlmp_game::Connection) -> Option<(Frame, Vec<u8>)> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let datagram = receive(socket, l.addr, deadline - Instant::now())?;
        if let Some(opened) = connection.opener.open(&datagram) {
            return Some(opened);
        }
    }
    None
}

async fn next(hub: &mut Hub) -> Input {
    tokio::time::timeout(WAIT, hub.recv())
        .await
        .expect("an input in time")
        .expect("the listener runs")
}

async fn nothing_from(hub: &mut Hub) {
    if let Ok(Some(input)) = tokio::time::timeout(QUIET, hub.recv()).await {
        panic!("expected nothing, got {input:?}");
    }
}

// A connection through its hello; returns the address the listener names it by.
async fn said_hello(socket: &UdpSocket, l: &mut Listening, connection: &dlmp_game::Connection) -> SocketAddr {
    send(socket, l, connection, Frame::Hello, b"hello");
    let Input::Hello { from, binding, bytes } = next(&mut l.hub).await else {
        panic!("expected the hello");
    };
    assert_eq!(bytes, b"hello");
    assert_eq!(binding, connection.binding, "both ends name the connection alike");
    assert_eq!(from, socket.local_addr().expect("address"));
    from
}

// A connection past its hello and its answer.
async fn joined(socket: &UdpSocket, l: &mut Listening) -> (dlmp_game::Connection, SocketAddr) {
    let mut connection = handshake(socket, l);
    let from = said_hello(socket, l, &connection).await;
    assert!(l.hub.awaits_answer(from));
    l.hub.deliver(&one(b"welcome", from, Carriage::Hello), |_, _| {});
    assert_eq!(
        frame(socket, l, &mut connection),
        Some((Frame::Hello, b"welcome".to_vec()))
    );
    (connection, from)
}

fn one(bytes: &[u8], to: SocketAddr, carriage: Carriage) -> Vec<Datagram> {
    vec![Datagram {
        bytes: bytes.to_vec(),
        to: vec![to],
        carriage,
    }]
}

#[tokio::test]
async fn a_hello_gets_its_answer_and_game_packets_flow_both_ways() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (mut connection, from) = joined(&socket, &mut l).await;

    send(&socket, &l, &connection, Frame::Packet, b"up");
    let Input::Datagram {
        from: sender, bytes, ..
    } = next(&mut l.hub).await
    else {
        panic!("expected a datagram");
    };
    assert_eq!((sender, &bytes[..]), (from, &b"up"[..]));
    let mut sent = Vec::new();
    l.hub
        .deliver(&one(b"down", from, Carriage::Datagram), |to, len| sent.push((to, len)));
    assert_eq!(sent, vec![(from, 4)]);
    assert_eq!(
        frame(&socket, &l, &mut connection),
        Some((Frame::Packet, b"down".to_vec()))
    );

    // The largest game packet, a full reliable bundle, travels as one datagram both ways.
    let largest = vec![0x5A; MAX_DATAGRAM_LEN];
    send(&socket, &l, &connection, Frame::Packet, &largest);
    assert!(matches!(next(&mut l.hub).await, Input::Datagram { bytes, .. } if bytes.len() == MAX_DATAGRAM_LEN));
    l.hub.deliver(&one(&largest, from, Carriage::Datagram), |_, _| {});
    assert_eq!(frame(&socket, &l, &mut connection), Some((Frame::Packet, largest)));
    let wire = l.hub.take_wire();
    assert!(wire.out_bytes > 0 && wire.in_bytes > 0);
    assert_eq!(wire.out_by_peer.len(), 1);
}

#[tokio::test]
async fn a_packet_too_large_for_one_datagram_is_dropped() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (_connection, from) = joined(&socket, &mut l).await;
    let mut sent = 0;
    l.hub.deliver(
        &one(&vec![0; MAX_DATAGRAM_LEN + 1], from, Carriage::Datagram),
        |_, _| sent += 1,
    );
    assert_eq!((sent, l.hub.take_dropped()), (0, 1));
}

#[tokio::test]
async fn a_refusal_closes_the_connection_with_its_packet() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let mut connection = handshake(&socket, &l);
    let from = said_hello(&socket, &mut l, &connection).await;
    l.hub
        .deliver(&one(b"no", from, Carriage::Close(CloseCode::Refused)), |_, _| {});
    let (frame, payload) = frame(&socket, &l, &mut connection).expect("the close");
    assert_eq!(frame, Frame::Close);
    assert_eq!(parse_close(&payload), Some((Some(CloseCode::Refused), &b"no"[..])));
}

#[tokio::test]
async fn a_close_by_the_client_is_reported_once_and_one_by_the_loop_is_repeated() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (connection, from) = joined(&socket, &mut l).await;
    send(
        &socket,
        &l,
        &connection,
        Frame::Close,
        &close_payload(CloseCode::Bye, &[]),
    );
    assert!(matches!(next(&mut l.hub).await, Input::Closed { from: closed } if closed == from));
    send(
        &socket,
        &l,
        &connection,
        Frame::Close,
        &close_payload(CloseCode::Bye, &[]),
    );
    send(&socket, &l, &connection, Frame::Packet, b"late");
    nothing_from(&mut l.hub).await;

    let other = self::socket();
    let (mut connection, from) = joined(&other, &mut l).await;
    l.hub.close(from, CloseCode::Ended);
    let (frame, payload) = frame(&other, &l, &mut connection).expect("the close");
    assert_eq!(
        (frame, parse_close(&payload)),
        (Frame::Close, Some((Some(CloseCode::Ended), &[][..])))
    );
    // A client that missed it hears it again on its next datagram, and the loop hears nothing more.
    send(&other, &l, &connection, Frame::Packet, b"still here");
    assert_eq!(
        self::frame(&other, &l, &mut connection).map(|(f, _)| f),
        Some(Frame::Close)
    );
    nothing_from(&mut l.hub).await;
}

#[tokio::test]
async fn a_server_with_another_key_gives_no_answer() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let other = Identity::generate().expect("OS randomness").public_key();
    assert!(handshake_within(&socket, l.addr, &other, QUIET).is_none());
    nothing_from(&mut l.hub).await;
}

#[tokio::test]
async fn a_plain_hello_gets_no_answer_and_reaches_nothing() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let mut plain = vec![0x01];
    plain.resize(195, 0x5A);
    socket.send_to(&plain, l.addr).expect("send");
    assert!(receive(&socket, l.addr, QUIET).is_none());
    nothing_from(&mut l.hub).await;
}

fn query_request(nonce: u8) -> Vec<u8> {
    let mut query = vec![QUERY_PACKET_ID];
    query.extend_from_slice(&QUERY_MAGIC);
    query.push(1);
    query.resize(QUERY_REQUEST_LEN, nonce);
    query
}

#[tokio::test]
async fn a_query_reaches_the_loop_with_its_nonce_and_its_answer_leaves_from_the_game_port() {
    let mut l = listening(LIMITS);
    let raw = socket();
    raw.send_to(&query_request(0x5A), l.addr).expect("send");
    let Input::Query { from, nonce, len, .. } = next(&mut l.hub).await else {
        panic!("expected the query");
    };
    assert_eq!(from, raw.local_addr().expect("address"));
    assert_eq!((nonce, len), ([0x5A; NONCE_LEN], QUERY_REQUEST_LEN));
    assert!(l.hub.answer_query(from, b"answer"));
    assert_eq!(receive(&raw, l.addr, WAIT), Some(b"answer".to_vec()));
}

#[tokio::test]
async fn only_well_formed_queries_within_the_address_limit_reach_the_queue() {
    let mut l = listening(LIMITS);
    let raw = socket();
    let short = &query_request(1)[..QUERY_REQUEST_LEN - 1];
    raw.send_to(short, l.addr).expect("send");
    for n in 0..10 {
        raw.send_to(&query_request(n), l.addr).expect("send");
    }
    // The address's burst of 4, in order; the short one and the rest are dropped by the listener.
    for n in 0..4 {
        let Input::Query { nonce, .. } = next(&mut l.hub).await else {
            panic!("expected a query");
        };
        assert_eq!(nonce, [n; NONCE_LEN]);
    }
    nothing_from(&mut l.hub).await;
}

#[tokio::test]
async fn a_replayed_or_altered_packet_is_dropped() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (connection, _) = joined(&socket, &mut l).await;
    let sealed = connection.sealer.seal(Frame::Packet, b"once").expect("fits");
    socket.send_to(&sealed, l.addr).expect("send");
    socket.send_to(&sealed, l.addr).expect("send");
    assert!(matches!(next(&mut l.hub).await, Input::Datagram { bytes, .. } if &bytes[..] == b"once"));
    nothing_from(&mut l.hub).await;
    let mut altered = connection.sealer.seal(Frame::Packet, b"altered").expect("fits");
    let last = altered.len() - 1;
    altered[last] ^= 1;
    socket.send_to(&altered, l.addr).expect("send");
    nothing_from(&mut l.hub).await;
}

#[tokio::test]
async fn an_address_holds_one_connection_and_the_listener_a_limited_number() {
    let mut l = listening(Limits {
        connections: 2,
        ..LIMITS
    });
    let socket = socket();
    let _first = joined(&socket, &mut l).await;
    assert!(
        handshake_within(&socket, l.addr, &l.key, QUIET).is_none(),
        "a second connection from the same address"
    );
    let second = self::socket();
    let _second = joined(&second, &mut l).await;
    let third = self::socket();
    assert!(
        handshake_within(&third, l.addr, &l.key, QUIET).is_none(),
        "over the limit"
    );
}

#[tokio::test]
async fn a_full_listener_gives_up_its_oldest_handshake_without_a_hello() {
    let mut l = listening(Limits {
        connections: 2,
        ..LIMITS
    });
    let first = socket();
    let _first = joined(&first, &mut l).await;
    // One copy of each handshake datagram: a late copy would start the silent one over and take the place back.
    let silent = socket();
    let mut silent_handshake = ClientHandshake::new(&l.key).expect("a key");
    silent.send_to(silent_handshake.datagram(), l.addr).expect("send");
    let cookie = receive(&silent, l.addr, WAIT).expect("the cookie");
    assert!(matches!(silent_handshake.handle(&cookie), ClientStep::Send));
    silent.send_to(silent_handshake.datagram(), l.addr).expect("send");
    let answer = receive(&silent, l.addr, WAIT).expect("the answer");
    let ClientStep::Done(silent_connection) = silent_handshake.handle(&answer) else {
        panic!("established");
    };
    let third = socket();
    let third_connection = handshake(&third, &l);
    // The silent one lost its place: its hello reaches nothing, the newcomer's does.
    send(&silent, &l, &silent_connection, Frame::Hello, b"hello");
    nothing_from(&mut l.hub).await;
    said_hello(&third, &mut l, &third_connection).await;
}

#[tokio::test]
async fn a_handshake_without_a_hello_is_forgotten() {
    let l = listening(Limits {
        hello: Duration::from_millis(200),
        ..LIMITS
    });
    let socket = socket();
    let _silent = handshake(&socket, &l);
    std::thread::sleep(Duration::from_millis(500));
    assert!(handshake_within(&socket, l.addr, &l.key, WAIT).is_some());
}

#[tokio::test]
async fn an_address_takes_a_new_connection_only_once_the_loop_released_the_old_one() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (connection, from) = joined(&socket, &mut l).await;
    send(
        &socket,
        &l,
        &connection,
        Frame::Close,
        &close_payload(CloseCode::Bye, &[]),
    );
    assert!(matches!(next(&mut l.hub).await, Input::Closed { .. }));
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        handshake_within(&socket, l.addr, &l.key, QUIET).is_none(),
        "not released yet"
    );
    l.hub.release(from);
    std::thread::sleep(Duration::from_millis(400));
    assert!(handshake_within(&socket, l.addr, &l.key, WAIT).is_some());
}

#[tokio::test]
async fn a_hello_the_loop_does_not_answer_ends_the_connection_busy() {
    let mut l = listening(Limits {
        answer: Duration::from_millis(200),
        ..LIMITS
    });
    let socket = socket();
    let mut connection = handshake(&socket, &l);
    let from = said_hello(&socket, &mut l, &connection).await;
    let (frame, payload) = frame(&socket, &l, &mut connection).expect("the close");
    assert_eq!(
        (frame, parse_close(&payload)),
        (Frame::Close, Some((Some(CloseCode::Busy), &[][..])))
    );
    assert!(matches!(next(&mut l.hub).await, Input::Closed { from: closed } if closed == from));
    // A hello still queued for the loop belongs to a closed connection now: it admits nobody.
    assert!(!l.hub.awaits_answer(from));
}

#[tokio::test]
async fn a_lost_answer_is_sent_again() {
    let l = listening(LIMITS);
    let socket = socket();
    let mut handshake = ClientHandshake::new(&l.key).expect("a key");
    socket.send_to(handshake.datagram(), l.addr).expect("send");
    let cookie = receive(&socket, l.addr, WAIT).expect("the cookie");
    assert!(matches!(handshake.handle(&cookie), ClientStep::Send));
    socket.send_to(handshake.datagram(), l.addr).expect("send");
    let _lost = receive(&socket, l.addr, WAIT).expect("the answer");
    // A copy right after the answer gets nothing: answers to one address are spaced.
    socket.send_to(handshake.datagram(), l.addr).expect("send");
    assert!(receive(&socket, l.addr, Duration::from_millis(100)).is_none());
    std::thread::sleep(dlmp_game::RESEND / 2);
    socket.send_to(handshake.datagram(), l.addr).expect("send");
    let again = receive(&socket, l.addr, WAIT).expect("the answer again");
    assert!(matches!(handshake.handle(&again), ClientStep::Done(_)));
}

#[tokio::test]
async fn a_repeated_hello_gets_the_same_answer_until_the_first_game_packet() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (mut connection, _) = joined(&socket, &mut l).await;
    // At once it gets nothing: a client asks again only after `RESEND`.
    send(&socket, &l, &connection, Frame::Hello, b"hello");
    assert!(receive(&socket, l.addr, Duration::from_millis(100)).is_none());
    std::thread::sleep(dlmp_game::RESEND / 2);
    send(&socket, &l, &connection, Frame::Hello, b"hello");
    assert_eq!(
        frame(&socket, &l, &mut connection),
        Some((Frame::Hello, b"welcome".to_vec()))
    );
    nothing_from(&mut l.hub).await;
    send(&socket, &l, &connection, Frame::Packet, b"in");
    assert!(matches!(next(&mut l.hub).await, Input::Datagram { .. }));
    send(&socket, &l, &connection, Frame::Hello, b"hello");
    assert!(receive(&socket, l.addr, QUIET).is_none(), "past the first packet");
}

#[tokio::test]
async fn one_connection_holds_a_bounded_share_of_the_loop_queue() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (connection, _) = joined(&socket, &mut l).await;
    for i in 0..200u32 {
        send(&socket, &l, &connection, Frame::Packet, &i.to_le_bytes());
    }
    std::thread::sleep(Duration::from_millis(200));
    // Inputs the loop has not handled yet keep their share taken.
    let mut held = Vec::new();
    while let Ok(Some(input)) = tokio::time::timeout(QUIET, l.hub.recv()).await {
        held.push(input);
    }
    assert!(!held.is_empty());
    assert!(held.len() <= QUEUED_PER_CONNECTION, "{} queued", held.len());
    // Handled, they make room again.
    held.clear();
    send(&socket, &l, &connection, Frame::Packet, b"later");
    assert!(matches!(next(&mut l.hub).await, Input::Datagram { bytes, .. } if &bytes[..] == b"later"));
}

#[tokio::test]
async fn no_datagram_of_the_port_starts_with_a_fixed_byte() {
    let l = listening(LIMITS);
    let mut firsts = std::collections::HashSet::new();
    for _ in 0..24 {
        let socket = socket();
        let mut handshake = ClientHandshake::new(&l.key).expect("a key");
        firsts.insert(handshake.datagram()[0]);
        socket.send_to(handshake.datagram(), l.addr).expect("send");
        let cookie = receive(&socket, l.addr, WAIT).expect("the cookie");
        firsts.insert(cookie[0]);
        handshake.handle(&cookie);
        firsts.insert(handshake.datagram()[0]);
    }
    assert!(firsts.len() > 30, "{} distinct first bytes", firsts.len());
}

#[tokio::test]
async fn a_handshake_closed_before_its_hello_keeps_its_place_while_it_lingers() {
    let l = listening(Limits {
        connections: 1,
        ..LIMITS
    });
    let socket = socket();
    let connection = handshake(&socket, &l);
    send(
        &socket,
        &l,
        &connection,
        Frame::Close,
        &close_payload(CloseCode::Bye, &[]),
    );
    let other = self::socket();
    assert!(
        handshake_within(&other, l.addr, &l.key, Duration::from_millis(100)).is_none(),
        "the place is not free at once"
    );
    std::thread::sleep(Duration::from_millis(400));
    assert!(handshake_within(&other, l.addr, &l.key, WAIT).is_some());
}

// One voice envelope of the client, frame `sequence` of a running stream, into `channel`.
fn voice(sequence: u16, channel: u32) -> Vec<u8> {
    dlmp_voice::wire::ClientVoice {
        sequence,
        timestamp: u32::from(sequence) * dlmp_voice::wire::FRAME_SAMPLES,
        flags: 0,
        channel,
        opus: &[0xf8, 1, 2],
    }
    .encode()
}

// The next voice envelope `connection` receives within `limit`.
fn heard(
    socket: &UdpSocket,
    l: &Listening,
    connection: &mut dlmp_game::Connection,
    limit: Duration,
) -> Option<(u32, u32, u16, u32, f32)> {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        let datagram = receive(socket, l.addr, deadline - Instant::now())?;
        if let Some((Frame::Voice, bytes)) = connection.opener.open(&datagram) {
            let v = dlmp_voice::wire::ServerVoice::decode(&bytes).expect("an envelope");
            return Some((v.player_id, v.player_token, v.sequence, v.channel, v.distance));
        }
    }
    None
}

fn peer_of(connection: &dlmp_game::Connection, addr: SocketAddr) -> crate::voice::Peer {
    crate::voice::Peer {
        addr,
        binding: connection.binding,
    }
}

#[tokio::test]
async fn a_voice_frame_reaches_the_listeners_of_its_route_under_the_server_s_identity() {
    use crate::voice::{ChannelRoute, Route, Routes};
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b, c) = (socket(), socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (mut near, from_b) = joined(&b, &mut l).await;
    let (mut member, from_c) = joined(&c, &mut l).await;
    let mut routes = Routes::default();
    routes.speakers.insert(
        from_a,
        Route {
            binding: speaker.binding,
            player_id: 7,
            player_token: 70,
            distance: 25.0,
            nearby: Some(vec![peer_of(&near, from_b)]),
            channels: vec![
                (
                    9,
                    Some(ChannelRoute {
                        members: vec![peer_of(&member, from_c)],
                        nearby: Vec::new(),
                    }),
                ),
                (11, None),
            ],
        },
    );
    l.hub.publish_voice(routes);

    send(&a, &l, &speaker, Frame::Voice, &voice(0, NEARBY));
    assert_eq!(heard(&b, &l, &mut near, WAIT), Some((7, 70, 0, NEARBY, 25.0)));
    assert_eq!(heard(&c, &l, &mut member, QUIET), None, "no listener nearby");
    send(&a, &l, &speaker, Frame::Voice, &voice(1, 9));
    assert_eq!(heard(&c, &l, &mut member, WAIT), Some((7, 70, 1, 9, 25.0)));
    assert_eq!(heard(&b, &l, &mut near, QUIET), None, "no member of the channel");

    // A channel it may not speak in, one it is not in, and no envelope at all: nobody hears them.
    send(&a, &l, &speaker, Frame::Voice, &voice(2, 11));
    send(&a, &l, &speaker, Frame::Voice, &voice(3, 12));
    send(&a, &l, &speaker, Frame::Voice, b"junk");
    assert_eq!(heard(&b, &l, &mut near, QUIET), None);
    assert_eq!(heard(&c, &l, &mut member, QUIET), None);
    let stats = l.hub.take_voice_stats();
    assert_eq!((stats.frames_in, stats.frames_out), (5, 2), "{stats:?}");
    assert_eq!(
        (
            stats.dropped_not_allowed,
            stats.dropped_channel,
            stats.dropped_malformed
        ),
        (1, 1, 1)
    );
    assert_eq!(l.hub.take_voice_talking(), [(7, 70)]);
    // Voice never reaches the server loop.
    nothing_from(&mut l.hub).await;
}

#[test]
fn a_game_packet_refused_during_a_fan_out_stops_the_copies_left() {
    let to: SocketAddr = "127.0.0.1:9".parse().unwrap();
    let payload = [0u8; 4];
    let datagrams: Vec<(&[u8], SocketAddr)> = (0..5).map(|_| (&payload[..], to)).collect();
    // The game's send is refused while the second copy leaves: the third is not sent.
    let refusals = AtomicU64::new(0);
    let mut seen = 0;
    let mut sent = Vec::new();
    let refused = super::voice::fan_out(
        &datagrams,
        1,
        || {
            let now = refusals.load(Ordering::Relaxed);
            std::mem::replace(&mut seen, now) == now
        },
        |at, part| {
            sent.push(at);
            if at == 1 {
                refusals.fetch_add(1, Ordering::Relaxed);
            }
            part.len()
        },
    );
    assert_eq!((sent, refused), (vec![0, 1], false));
    // A copy the socket refused ends the fan-out as well, and says so.
    let mut sent = Vec::new();
    let refused = super::voice::fan_out(
        &datagrams,
        2,
        || true,
        |at, part| {
            sent.push(at);
            if at == 2 { 1 } else { part.len() }
        },
    );
    assert_eq!((sent, refused), (vec![0, 2], true));
}

#[tokio::test]
async fn voice_yields_the_socket_for_a_while_after_it_refused_a_datagram() {
    use crate::voice::{Route, Routes};
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b) = (socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (mut listener, from_b) = joined(&b, &mut l).await;
    let mut routes = Routes::default();
    routes.speakers.insert(
        from_a,
        Route {
            binding: speaker.binding,
            player_id: 1,
            player_token: 10,
            distance: 40.0,
            nearby: Some(vec![peer_of(&listener, from_b)]),
            channels: Vec::new(),
        },
    );
    l.hub.publish_voice(routes);
    // The socket refused a game packet: the next frame is held back, so the room that frees is the game packets'.
    l.hub.shared.refusals.fetch_add(1, Ordering::Relaxed);
    send(&a, &l, &speaker, Frame::Voice, &voice(0, NEARBY));
    assert_eq!(heard(&b, &l, &mut listener, QUIET), None);
    assert_eq!(l.hub.take_voice_stats().send_failed, 1);
    send(&a, &l, &speaker, Frame::Voice, &voice(1, NEARBY));
    assert_eq!(heard(&b, &l, &mut listener, WAIT), Some((1, 10, 1, NEARBY, 40.0)));
}

#[tokio::test]
async fn a_route_reaches_only_the_connections_it_names() {
    use crate::voice::{Route, Routes};
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b) = (socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (mut listener, from_b) = joined(&b, &mut l).await;
    let route = |binding, listener_binding| Route {
        binding,
        player_id: 1,
        player_token: 10,
        distance: 40.0,
        nearby: Some(vec![crate::voice::Peer {
            addr: from_b,
            binding: listener_binding,
        }]),
        channels: Vec::new(),
    };
    // The route of another connection at the speaker's address takes none of its frames.
    let mut routes = Routes::default();
    routes.speakers.insert(from_a, route([1; 32], listener.binding));
    l.hub.publish_voice(routes);
    send(&a, &l, &speaker, Frame::Voice, &voice(0, NEARBY));
    assert_eq!(heard(&b, &l, &mut listener, QUIET), None);
    assert_eq!(l.hub.take_voice_stats().dropped_not_allowed, 1);
    // A listener named by another connection's binding at its address gets nothing.
    let mut routes = Routes::default();
    routes.speakers.insert(from_a, route(speaker.binding, [2; 32]));
    l.hub.publish_voice(routes);
    send(&a, &l, &speaker, Frame::Voice, &voice(1, NEARBY));
    assert_eq!(heard(&b, &l, &mut listener, QUIET), None);
    let stats = l.hub.take_voice_stats();
    assert_eq!((stats.frames_in, stats.frames_out), (1, 0));
}

#[tokio::test]
#[expect(
    clippy::await_holding_lock,
    reason = "the lock holds the relay back; the reader it is awaited for never takes it"
)]
async fn a_voice_flood_loses_voice_and_leaves_the_game_packets_their_place() {
    use crate::voice::{Route, Routes};
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b) = (socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (listener, from_b) = joined(&b, &mut l).await;
    let mut routes = Routes::default();
    routes.speakers.insert(
        from_a,
        Route {
            binding: speaker.binding,
            player_id: 1,
            player_token: 10,
            distance: 40.0,
            nearby: Some(vec![peer_of(&listener, from_b)]),
            channels: Vec::new(),
        },
    );
    l.hub.publish_voice(routes);
    // The relay stops at the first frame it takes, as a busy relay would; the reader goes on.
    let shared = l.hub.shared.clone();
    let busy = shared.voice.talking.lock().expect("the voice talking set");
    // Far more voice than real time has room for, and then game packets behind it.
    const FLOOD: u16 = 300;
    for sequence in 0..FLOOD {
        send(&a, &l, &speaker, Frame::Voice, &voice(sequence, NEARBY));
    }
    for n in 0..20u8 {
        send(&a, &l, &speaker, Frame::Packet, &[n]);
    }
    for n in 0..20u8 {
        let Input::Datagram { bytes, .. } = next(&mut l.hub).await else {
            panic!("expected a game packet");
        };
        assert_eq!(&bytes[..], [n], "every game packet, in order");
    }
    drop(busy);
    nothing_from(&mut l.hub).await;
    let stats = l.hub.take_voice_stats();
    // The frame in hand and the connection's share of the queue wait; the rest is lost in the queue. Of those, a burst
    // of ten frames at most is relayed: the rest goes to the rate limit, or as a jump over the frames lost before it.
    assert!(
        stats.dropped_queue >= u64::from(FLOOD) - 1 - super::voice::VOICE_QUEUED_PER_CONNECTION as u64,
        "{stats:?}"
    );
    assert!(stats.frames_out <= 11, "{stats:?}");
    assert_eq!(
        stats.frames_out + stats.dropped_queue + stats.dropped_flood + stats.dropped_stale,
        u64::from(FLOOD),
        "{stats:?}"
    );
}

#[tokio::test]
async fn game_packets_take_only_their_share_and_a_new_hello_still_gets_through() {
    let mut l = listening(Limits {
        queued_datagrams: 8,
        ..LIMITS
    });
    let (a, b) = (socket(), socket());
    let (to_a, _) = joined(&a, &mut l).await;
    let (to_b, _) = joined(&b, &mut l).await;
    // Nobody takes the inputs while two connections send past the share of all game packets.
    for n in 0..40u8 {
        send(&a, &l, &to_a, Frame::Packet, &[n]);
        send(&b, &l, &to_b, Frame::Packet, &[n]);
    }
    tokio::time::sleep(QUIET).await;

    let c = socket();
    let to_c = handshake(&c, &l);
    send(&c, &l, &to_c, Frame::Hello, b"hello");
    let (mut datagrams, mut hello) = (0, false);
    while let Ok(Some(input)) = tokio::time::timeout(QUIET, l.hub.recv()).await {
        match input {
            Input::Datagram { .. } => datagrams += 1,
            Input::Hello { .. } => hello = true,
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(hello, "the reader answered the handshake and handed the hello over");
    assert_eq!(datagrams, 8, "the share of all game packets");
}

#[tokio::test]
async fn this_machine_gets_the_limits_per_address_when_local_connections_are_limited() {
    // Two connections from one address at most: loopback is exempt unless the local connections are limited.
    for limit_local in [false, true] {
        let mut l = listening(Limits {
            connections_per_ip: 2,
            limit_local,
            ..LIMITS
        });
        let sockets: Vec<UdpSocket> = (0..3).map(|_| socket()).collect();
        let _first = joined(&sockets[0], &mut l).await;
        let _second = joined(&sockets[1], &mut l).await;
        let third = handshake_within(&sockets[2], l.addr, &l.key, QUIET);
        assert_eq!(third.is_none(), limit_local, "limit_local = {limit_local}");
    }
}

// A measurement, run by hand: `cargo test --lib measure_an_honest_join -- --ignored --nocapture`, with the flood rate of
// all addresses in `DLMP_FLOOD_PER_SEC` (datagrams a second, 20000 by default). Eight addresses send cookie requests
// and queries while a client from a ninth joins: handshake, hello, answer.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn measure_an_honest_join_under_a_cookie_and_query_flood() {
    use std::sync::atomic::AtomicBool;
    let mut l = listening(Limits {
        limit_local: true,
        connections_per_ip: 4,
        ..LIMITS
    });
    let stop = Arc::new(AtomicBool::new(false));
    let sent = Arc::new(AtomicU64::new(0));
    let cookie_request = ClientHandshake::new(&l.key).expect("a key").datagram().to_vec();
    let query = query_request(7);
    let per_sec: u64 = std::env::var("DLMP_FLOOD_PER_SEC")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20_000);
    // Each address sends a pair every this long.
    let gap = Duration::from_secs_f64(16.0 / per_sec as f64);
    let flooders: Vec<_> = (2..10u8)
        .map(|last| {
            let (stop, sent, server) = (stop.clone(), sent.clone(), l.addr);
            let (cookie_request, query) = (cookie_request.clone(), query.clone());
            std::thread::spawn(move || {
                let socket = UdpSocket::bind(SocketAddr::from(([127, 0, 0, last], 0))).expect("bind 127.0.0.x");
                let mut next = Instant::now();
                while !stop.load(Ordering::Relaxed) {
                    let _ = socket.send_to(&cookie_request, server);
                    let _ = socket.send_to(&query, server);
                    sent.fetch_add(2, Ordering::Relaxed);
                    next += gap;
                    while Instant::now() < next {
                        std::hint::spin_loop();
                    }
                }
            })
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut joins = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        let socket = socket();
        let mut connection = handshake(&socket, &l);
        send(&socket, &l, &connection, Frame::Hello, b"hello");
        // The queries of the flood come in between.
        let from = loop {
            if let Input::Hello { from, .. } = next(&mut l.hub).await {
                break from;
            }
        };
        l.hub.deliver(&one(b"welcome", from, Carriage::Hello), |_, _| {});
        assert_eq!(
            frame(&socket, &l, &mut connection),
            Some((Frame::Hello, b"welcome".to_vec()))
        );
        joins.push(started.elapsed());
        send(
            &socket,
            &l,
            &connection,
            Frame::Close,
            &close_payload(CloseCode::Bye, &[]),
        );
        loop {
            if let Input::Closed { from: closed } = next(&mut l.hub).await {
                assert_eq!(closed, from);
                l.hub.release(from);
                break;
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    for flooder in flooders {
        flooder.join().expect("a flooder");
    }
    println!(
        "flood of {per_sec}/s: {} datagrams; joins in ms: {:?}",
        sent.load(Ordering::Relaxed),
        joins.iter().map(|d| d.as_millis()).collect::<Vec<_>>()
    );
}
