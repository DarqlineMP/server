//! The listener against a client of the game connection's own handshake, on loopback.

use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

use dlmp_game::{ClientHandshake, ClientStep, CloseCode, Frame, MAX_DATAGRAM_LEN, close_payload, parse_close};

use super::*;
use crate::protocol::{CHAT_LEN, HelloCredential, NAME_LEN, PASSWORD_PROOF_LEN, QUERY_REQUEST_LEN};
use crate::session::{Carriage, Datagram};
use crate::voice::{Route, Targets};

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
    senders: 2,
};

struct Listening {
    hub: Hub,
    addr: SocketAddr,
    key: [u8; 32],
}

fn listening(limits: Limits) -> Listening {
    let identity = Identity::generate().expect("OS randomness");
    let socket = UdpSocket::bind("127.0.0.1:0").expect("bind");
    // As large as the server asks for: a burst a test sends waits there while the tests running beside it hold the
    // reader up.
    let _ = socket2::SockRef::from(&socket).set_recv_buffer_size(4 * 1024 * 1024);
    let hub = listen(&identity, socket, limits).expect("the listener");
    let addr = hub.local_addr().expect("address");
    Listening {
        hub,
        addr,
        key: identity.public_key(),
    }
}

fn socket() -> UdpSocket {
    UdpSocket::bind("127.0.0.1:0").expect("bind")
}

// The next datagram from `server` within `limit`. One receive waits for all the time left: on Windows a datagram that
// arrives while a timed-out receive is being cancelled is lost, so short receives in a loop would drop some.
fn receive(socket: &UdpSocket, server: SocketAddr, limit: Duration) -> Option<Vec<u8>> {
    let deadline = Instant::now() + limit;
    let mut buf = [0u8; 2048];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        socket
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .expect("timeout");
        if let Ok((n, sender)) = socket.recv_from(&mut buf)
            && sender == server
        {
            return Some(buf[..n].to_vec());
        }
    }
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
    // Short receives, so the handshake is sent again on time; a datagram they lose is answered again after a resend.
    socket
        .set_read_timeout(Some(Duration::from_millis(50)))
        .expect("timeout");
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
fn frame_of(socket: &UdpSocket, l: &Listening, connection: &mut dlmp_game::Connection) -> Option<(Frame, Vec<u8>)> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        let datagram = receive(socket, l.addr, deadline - Instant::now())?;
        if let Some(opened) = connection.opener.open(&datagram) {
            return Some(opened);
        }
    }
    None
}

// A `ClientHello` of `version`.
fn hello_of(version: u16) -> Vec<u8> {
    Inbound::ClientHello {
        version,
        name: [b'a'; NAME_LEN],
        password_proof: [0; PASSWORD_PROOF_LEN],
        credential: HelloCredential::NONE,
    }
    .encode()
}

fn client_hello() -> Vec<u8> {
    hello_of(PROTOCOL_VERSION)
}

// A game packet that tells itself apart by `nonce`; never merged with the next one.
fn pong(nonce: u32) -> Vec<u8> {
    Inbound::ClientPong { nonce }.encode()
}

// An unreliable game packet: it takes a place of the unreliable share.
fn unreliable() -> Vec<u8> {
    Inbound::RequestSpawn.encode()
}

// The nonce of a `pong` the loop got.
fn pong_of(input: &Input) -> Option<u32> {
    match input {
        Input::Packet {
            packet: Inbound::ClientPong { nonce },
            ..
        } => Some(*nonce),
        _ => None,
    }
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

// A connection through its hello, which the loop lets in at once; returns the address the listener names it by.
async fn said_hello(socket: &UdpSocket, l: &mut Listening, connection: &dlmp_game::Connection) -> SocketAddr {
    l.hub.admit_joins(1);
    send(socket, l, connection, Frame::Hello, &client_hello());
    let Input::Hello { from, binding, bytes } = next(&mut l.hub).await else {
        panic!("expected the hello");
    };
    assert_eq!(bytes, client_hello());
    assert_eq!(binding, connection.binding, "both ends name the connection alike");
    assert_eq!(from, socket.local_addr().expect("address"));
    from
}

// A connection past its hello and its answer.
async fn joined(socket: &UdpSocket, l: &mut Listening) -> (dlmp_game::Connection, SocketAddr) {
    let mut connection = handshake(socket, l);
    let from = said_hello(socket, l, &connection).await;
    assert!(l.hub.awaits_answer(from));
    l.hub.deliver(one(b"welcome", from, Carriage::Hello));
    assert_eq!(
        frame_of(socket, l, &mut connection),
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

    send(&socket, &l, &connection, Frame::Packet, &pong(7));
    let Input::Packet {
        from: sender,
        packet,
        len,
        repeats,
    } = next(&mut l.hub).await
    else {
        panic!("expected a packet");
    };
    assert_eq!(
        (sender, packet, len, repeats),
        (from, Inbound::ClientPong { nonce: 7 }, pong(7).len(), 0)
    );
    assert_eq!(l.hub.deliver(one(b"down", from, Carriage::Datagram)), 1);
    assert_eq!(
        frame_of(&socket, &l, &mut connection),
        Some((Frame::Packet, b"down".to_vec()))
    );

    // The largest game packet, a full reliable bundle, travels as one datagram; a chat line, the largest a client sends,
    // comes in as one.
    let chat = Inbound::ClientChat {
        event_id: 1,
        text: [b'x'; CHAT_LEN],
    };
    send(&socket, &l, &connection, Frame::Packet, &chat.encode());
    assert!(matches!(next(&mut l.hub).await, Input::Packet { packet, .. } if packet == chat));
    let largest = vec![0x5A; MAX_DATAGRAM_LEN];
    l.hub.deliver(one(&largest, from, Carriage::Datagram));
    assert_eq!(frame_of(&socket, &l, &mut connection), Some((Frame::Packet, largest)));
    l.hub.settle();
    let wire = l.hub.take_wire();
    assert!(wire.out_bytes > 0 && wire.in_bytes > 0);
    assert_eq!(wire.out_by_peer.len(), 1);
    let peer = wire.out_by_peer[0].1;
    assert_eq!(
        (peer.packets, peer.packet_bytes),
        (3, (7 + 4 + MAX_DATAGRAM_LEN) as u64),
        "the answer, the packet and the largest one, as the loop handed them over"
    );
}

#[tokio::test]
async fn a_connection_gets_one_datagram_of_frames_per_flush_and_the_rest_wait_for_the_next() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (mut connection, from) = joined(&socket, &mut l).await;
    let frame = |subject: u64, n: u8, len: usize| Datagram {
        bytes: vec![n; len],
        to: vec![from],
        carriage: Carriage::Frame { subject },
    };
    let reliable = || Datagram {
        bytes: b"event".to_vec(),
        to: vec![from],
        carriage: Carriage::Datagram,
    };

    // Frames wait for the flush, which counts them, while a packet handed over after them leaves at once; at the flush
    // the frames go together, in order.
    assert_eq!(
        l.hub.deliver(vec![frame(1, 1, 100), frame(2, 2, 200), frame(3, 3, 50)]),
        0
    );
    assert_eq!(l.hub.deliver(vec![reliable()]), 1);
    assert_eq!(l.hub.frames_held(), 3);
    assert_eq!(l.hub.flush_frames(), Some(3));
    assert_eq!(l.hub.frames_held(), 0);
    assert_eq!(
        frame_of(&socket, &l, &mut connection),
        Some((Frame::Packet, b"event".to_vec()))
    );
    let (kind, payload) = frame_of(&socket, &l, &mut connection).expect("the frames");
    assert_eq!(kind, Frame::Packets);
    assert_eq!(
        dlmp_game::split_packets(&payload),
        Some(vec![&[1u8; 100][..], &[2u8; 200][..], &[3u8; 50][..]])
    );
    assert!(!l.hub.frames_waiting());

    // Past one datagram the rest wait, ahead of the next flush's frames; a newer frame of a waiting subject takes its
    // place, and one of a lone frame goes as a packet frame.
    l.hub
        .deliver(vec![frame(1, 4, 600), frame(2, 5, 600), frame(3, 6, 600)]);
    assert_eq!(l.hub.flush_frames(), Some(3));
    assert_eq!(
        frame_of(&socket, &l, &mut connection),
        Some((Frame::Packet, vec![4; 600])),
        "two of 600 do not fit one datagram with their lengths"
    );
    assert!(l.hub.frames_waiting());
    l.hub.deliver(vec![frame(3, 7, 500)]);
    assert_eq!(l.hub.flush_frames(), Some(1));
    let (_, payload) = frame_of(&socket, &l, &mut connection).expect("the waiting frames");
    assert_eq!(
        dlmp_game::split_packets(&payload),
        Some(vec![&[5u8; 600][..], &[7u8; 500][..]]),
        "the waiting frame of subject 3 is the newest, in its place"
    );
    assert!(!l.hub.frames_waiting());
    assert_eq!(l.hub.flush_frames(), None, "nothing to flush");

    // The packets of a step leave alone while frames wait; a flush without new frames sends the waiting ones.
    l.hub.deliver(vec![frame(1, 8, 700), frame(2, 9, 700)]);
    l.hub.flush_frames();
    assert_eq!(
        frame_of(&socket, &l, &mut connection),
        Some((Frame::Packet, vec![8; 700]))
    );
    assert_eq!(l.hub.deliver(vec![reliable()]), 1);
    assert_eq!(
        frame_of(&socket, &l, &mut connection),
        Some((Frame::Packet, b"event".to_vec()))
    );
    assert!(l.hub.frames_waiting(), "a step does not flush");
    assert_eq!(l.hub.flush_frames(), Some(0), "only the frames the sender holds");
    assert_eq!(
        frame_of(&socket, &l, &mut connection),
        Some((Frame::Packet, vec![9; 700]))
    );
    assert!(!l.hub.frames_waiting());

    let wire = l.hub.take_wire();
    assert_eq!(wire.out_by_peer.len(), 1);
    let peer = wire.out_by_peer[0].1;
    assert_eq!(
        (peer.datagrams, peer.frame_datagrams, peer.packets),
        (8, 5, 11),
        "the answer, the packets and the frames: {peer:?}"
    );
}

#[tokio::test]
async fn the_frames_waiting_for_a_closed_connection_are_dropped() {
    let mut l = listening(LIMITS);
    let frames = |to: SocketAddr| {
        [1, 2].map(|subject| Datagram {
            bytes: vec![1; 700],
            to: vec![to],
            carriage: Carriage::Frame { subject },
        })
    };
    let (socket, other) = (socket(), socket());
    let (_connection, from) = joined(&socket, &mut l).await;
    l.hub.deliver(Vec::from(frames(from)));
    l.hub.flush_frames();
    assert!(l.hub.frames_waiting());
    l.hub.close(from, CloseCode::Kicked);
    assert!(!l.hub.frames_waiting());
    assert_eq!(l.hub.flush_frames(), None);

    // Forgotten when the loop closes it or releases its address, before any flush: a new connection from the address
    // never gets them.
    let (_connection, from) = joined(&other, &mut l).await;
    l.hub.deliver(Vec::from(frames(from)));
    assert_eq!(l.hub.frames_held(), 2);
    l.hub.close(from, CloseCode::Kicked);
    assert_eq!(l.hub.frames_held(), 0);
    l.hub.deliver(Vec::from(frames(from)));
    l.hub.release(from);
    assert_eq!(l.hub.frames_held(), 0);
    assert!(!l.hub.frames_waiting());
}

#[tokio::test]
async fn a_sender_behind_holds_one_flush_and_the_frames_since_wait_for_the_next() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (mut connection, from) = joined(&socket, &mut l).await;
    let frame = |n: u8| one(&[n; 100], from, Carriage::Frame { subject: 1 });
    let (shared, sender) = (l.hub.shared.clone(), sender_of(from, l.hub.jobs.len()));

    // As if the sender had not started on its last flush yet.
    shared.senders[sender].flush_queued.store(true, Ordering::Relaxed);
    l.hub.deliver(frame(1));
    assert_eq!(l.hub.flush_frames(), None);
    assert_eq!(l.hub.frames_held(), 1);
    shared.senders[sender].flush_queued.store(false, Ordering::Relaxed);
    l.hub.deliver(frame(2));
    assert_eq!(l.hub.flush_frames(), Some(2));
    assert_eq!(
        frame_of(&socket, &l, &mut connection),
        Some((Frame::Packet, vec![2; 100])),
        "the newer frame of the subject in place of the one that waited"
    );
    assert!(!l.hub.frames_waiting());
    assert!(!shared.senders[sender].flush_queued.load(Ordering::Relaxed));
}

#[tokio::test]
async fn a_sender_that_stops_stops_the_reader_so_the_loop_hears_of_it() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (connection, _) = joined(&socket, &mut l).await;
    // What a sender leaves behind when it panics.
    drop(Stopped(l.hub.shared.clone()));
    std::thread::sleep(QUIET);
    send(&socket, &l, &connection, Frame::Packet, &pong(1));
    let input = tokio::time::timeout(WAIT, l.hub.recv()).await.expect("in time");
    assert!(input.is_none(), "nothing reaches the loop past the stop: {input:?}");
}

#[test]
fn connections_spread_over_the_senders_and_each_keeps_its_own() {
    let mut count = [0; 3];
    for port in 40_000..40_300u16 {
        for ip in [
            IpAddr::from([127, 0, 0, 1]),
            IpAddr::from([0x2001, 0xdb8, 0, 0, 0, 0, 0, 1]),
        ] {
            let addr = SocketAddr::new(ip, port);
            let sender = sender_of(addr, 3);
            assert_eq!(sender_of(addr, 3), sender);
            count[sender] += 1;
        }
    }
    assert!(count.iter().all(|&n| n > 150), "{count:?}");
    assert_eq!(sender_of(SocketAddr::from(([127, 0, 0, 1], 9)), 1), 0);
}

// Sockets whose connections spread over every sender of `l`, `per_sender` for each.
fn sockets_for_every_sender(l: &Listening, per_sender: usize) -> Vec<UdpSocket> {
    let senders = l.hub.jobs.len();
    let mut by_sender = vec![0; senders];
    let mut sockets = Vec::new();
    while by_sender.iter().any(|&n| n < per_sender) {
        let socket = socket();
        let sender = sender_of(socket.local_addr().expect("address"), senders);
        if by_sender[sender] < per_sender {
            by_sender[sender] += 1;
            sockets.push(socket);
        }
    }
    sockets
}

#[tokio::test]
async fn each_connection_gets_its_datagrams_in_order_and_its_close_after_them_whatever_its_sender() {
    let mut l = listening(LIMITS);
    let sockets = sockets_for_every_sender(&l, 2);
    let mut connections = Vec::new();
    for socket in &sockets {
        connections.push(joined(socket, &mut l).await);
    }
    let everyone: Vec<SocketAddr> = connections.iter().map(|(_, from)| *from).collect();
    // Hand-offs that mix a packet to everyone with a packet to each: no more than a client's receive buffer holds.
    for n in 0..20u8 {
        let mut datagrams = vec![Datagram {
            bytes: vec![n, 0],
            to: everyone.clone(),
            carriage: Carriage::Datagram,
        }];
        for (i, &to) in everyone.iter().enumerate() {
            datagrams.push(Datagram {
                bytes: vec![n, 1 + i as u8],
                to: vec![to],
                carriage: Carriage::Datagram,
            });
        }
        assert_eq!(l.hub.deliver(datagrams), 2 * everyone.len() as u64);
    }
    for &to in &everyone {
        l.hub.close(to, CloseCode::Ended);
    }
    l.hub.settle();
    assert_eq!(l.hub.take_dropped(), 0, "the socket took every datagram");
    for (i, (socket, (connection, _))) in sockets.iter().zip(&mut connections).enumerate() {
        for n in 0..20u8 {
            for want in [vec![n, 0], vec![n, 1 + i as u8]] {
                assert_eq!(
                    frame_of(socket, &l, connection),
                    Some((Frame::Packet, want)),
                    "connection {i}"
                );
            }
        }
        let (frame, payload) = frame_of(socket, &l, connection).expect("the close");
        assert_eq!(
            (frame, parse_close(&payload)),
            (Frame::Close, Some((Some(CloseCode::Ended), &[][..])))
        );
    }
}

#[tokio::test]
async fn a_shutdown_closes_every_connection_the_loop_heard_of_after_what_was_handed_before() {
    let mut l = listening(LIMITS);
    let sockets = sockets_for_every_sender(&l, 2);
    let mut connections = Vec::new();
    for socket in &sockets {
        connections.push(joined(socket, &mut l).await);
    }
    // Only through its handshake: the loop never heard of it, and it gets no close.
    let silent = self::socket();
    let _silent = handshake(&silent, &l);
    l.hub.deliver(vec![Datagram {
        bytes: b"last".to_vec(),
        to: connections.iter().map(|(_, from)| *from).collect(),
        carriage: Carriage::Datagram,
    }]);
    l.hub.shutdown();
    for (socket, (connection, _)) in sockets.iter().zip(&mut connections) {
        assert_eq!(
            frame_of(socket, &l, connection),
            Some((Frame::Packet, b"last".to_vec()))
        );
        let (frame, payload) = frame_of(socket, &l, connection).expect("the close");
        assert_eq!(
            (frame, parse_close(&payload)),
            (Frame::Close, Some((Some(CloseCode::Shutdown), &[][..])))
        );
    }
    assert!(receive(&silent, l.addr, QUIET).is_none());
}

#[tokio::test]
async fn a_client_that_packs_packets_reaches_nothing() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (connection, _) = joined(&socket, &mut l).await;
    let packed = dlmp_game::batch(&[&pong(1), &pong(2)]).expect("a frame");
    assert_eq!(packed.frame, Frame::Packets);
    send(&socket, &l, &connection, Frame::Packets, &packed.payload);
    nothing_from(&mut l.hub).await;
}

#[tokio::test]
async fn a_packet_too_large_for_one_datagram_is_dropped() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (_connection, from) = joined(&socket, &mut l).await;
    l.hub
        .deliver(one(&vec![0; MAX_DATAGRAM_LEN + 1], from, Carriage::Datagram));
    l.hub.settle();
    assert_eq!(l.hub.take_dropped(), 1);
    let left: u64 = l.hub.take_wire().out_by_peer.iter().map(|(_, peer)| peer.packets).sum();
    assert_eq!(left, 1, "only the answer to the hello");
}

#[tokio::test]
async fn a_refusal_closes_the_connection_with_its_packet() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let mut connection = handshake(&socket, &l);
    let from = said_hello(&socket, &mut l, &connection).await;
    l.hub.deliver(one(b"no", from, Carriage::Close(CloseCode::Refused)));
    let (frame, payload) = frame_of(&socket, &l, &mut connection).expect("the close");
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
    send(&socket, &l, &connection, Frame::Packet, &pong(1));
    nothing_from(&mut l.hub).await;

    let other = self::socket();
    let (mut connection, from) = joined(&other, &mut l).await;
    l.hub.close(from, CloseCode::Ended);
    let (frame, payload) = frame_of(&other, &l, &mut connection).expect("the close");
    assert_eq!(
        (frame, parse_close(&payload)),
        (Frame::Close, Some((Some(CloseCode::Ended), &[][..])))
    );
    // A client that missed it hears it again on its next datagram, and the loop hears nothing more.
    send(&other, &l, &connection, Frame::Packet, &pong(2));
    assert_eq!(
        self::frame_of(&other, &l, &mut connection).map(|(f, _)| f),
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
    let sealed = connection.sealer.seal(Frame::Packet, &pong(1)).expect("fits");
    socket.send_to(&sealed, l.addr).expect("send");
    socket.send_to(&sealed, l.addr).expect("send");
    assert_eq!(pong_of(&next(&mut l.hub).await), Some(1));
    nothing_from(&mut l.hub).await;
    let mut altered = connection.sealer.seal(Frame::Packet, &pong(2)).expect("fits");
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
    l.hub.admit_joins(1);
    send(&silent, &l, &silent_connection, Frame::Hello, &client_hello());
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
    let wire = l.hub.take_wire();
    assert!(
        wire.out_by_peer.is_empty(),
        "the traffic of the old connection left with it"
    );
    assert_eq!(
        (wire.out_gone.datagrams, wire.out_gone.packets),
        (1, 1),
        "and still counts in the totals: the answer to its hello"
    );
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
    let (frame, payload) = frame_of(&socket, &l, &mut connection).expect("the close");
    assert_eq!(
        (frame, parse_close(&payload)),
        (Frame::Close, Some((Some(CloseCode::Busy), &[][..])))
    );
    assert!(matches!(next(&mut l.hub).await, Input::Closed { from: closed } if closed == from));
    // A hello still queued for the loop belongs to a closed connection now: it admits nobody.
    assert!(!l.hub.awaits_answer(from));
}

#[tokio::test]
async fn a_connection_whose_key_is_nearly_spent_ends_and_its_close_still_seals() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (mut connection, from) = joined(&socket, &mut l).await;
    {
        let table = l.hub.shared.table.lock().expect("the table");
        dlmp_game::test_support::skip_to(&table.connections[&from].link.sealer, dlmp_game::test_support::CLOSE_AT);
    }
    let (frame, payload) = frame_of(&socket, &l, &mut connection).expect("the close");
    assert_eq!(
        (frame, parse_close(&payload)),
        (Frame::Close, Some((Some(CloseCode::KeyLimit), &[][..])))
    );
    assert!(matches!(next(&mut l.hub).await, Input::Closed { from: closed } if closed == from));
    // A client that missed it hears it again on its next datagram.
    send(&socket, &l, &connection, Frame::Packet, &pong(1));
    assert_eq!(
        frame_of(&socket, &l, &mut connection).map(|(f, _)| f),
        Some(Frame::Close)
    );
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
    send(&socket, &l, &connection, Frame::Hello, &client_hello());
    assert!(receive(&socket, l.addr, Duration::from_millis(100)).is_none());
    std::thread::sleep(dlmp_game::RESEND / 2);
    send(&socket, &l, &connection, Frame::Hello, &client_hello());
    assert_eq!(
        frame_of(&socket, &l, &mut connection),
        Some((Frame::Hello, b"welcome".to_vec()))
    );
    nothing_from(&mut l.hub).await;
    send(&socket, &l, &connection, Frame::Packet, &pong(1));
    assert_eq!(pong_of(&next(&mut l.hub).await), Some(1));
    send(&socket, &l, &connection, Frame::Hello, &client_hello());
    assert!(receive(&socket, l.addr, QUIET).is_none(), "past the first packet");
}

#[tokio::test]
async fn one_connection_holds_a_bounded_share_of_the_loop_queue() {
    let mut l = listening(LIMITS);
    let socket = socket();
    let (connection, _) = joined(&socket, &mut l).await;
    for _ in 0..200 {
        send(&socket, &l, &connection, Frame::Packet, &unreliable());
    }
    // Reliable events and the connection's upkeep keep a share of their own.
    for nonce in 0..20 {
        send(&socket, &l, &connection, Frame::Packet, &pong(nonce));
    }
    std::thread::sleep(Duration::from_millis(200));
    let mut held = Vec::new();
    while let Ok(Some(input)) = tokio::time::timeout(QUIET, l.hub.recv()).await {
        held.push(input);
    }
    let pongs: Vec<u32> = held.iter().filter_map(pong_of).collect();
    assert_eq!(pongs, (0..20).collect::<Vec<_>>());
    assert_eq!(held.len() - pongs.len(), QUEUED_PER_CONNECTION);
    assert_eq!(l.hub.take_in_dropped(), 200 - QUEUED_PER_CONNECTION as u64);
    // Taken by the loop, they make room again.
    send(&socket, &l, &connection, Frame::Packet, &unreliable());
    assert!(matches!(
        next(&mut l.hub).await,
        Input::Packet {
            packet: Inbound::RequestSpawn,
            ..
        }
    ));
}

#[tokio::test]
async fn a_join_waits_in_line_and_hears_how_many_are_ahead_while_its_client_asks() {
    let mut l = listening(Limits {
        answer: Duration::from_millis(1500),
        ..LIMITS
    });
    let (a, b) = (socket(), socket());
    let first = handshake(&a, &l);
    let mut second = handshake(&b, &l);
    send(&a, &l, &first, Frame::Hello, &client_hello());
    // Datagrams of two sockets may arrive in either order on a virtual loopback (WSL): the first one goes in line first.
    std::thread::sleep(Duration::from_millis(50));
    send(&b, &l, &second, Frame::Hello, &client_hello());
    nothing_from(&mut l.hub).await;
    // Past the answer time: a client that keeps asking keeps its place.
    for _ in 0..3 {
        std::thread::sleep(dlmp_game::RESEND / 2);
        send(&b, &l, &second, Frame::Hello, &client_hello());
        let (frame, payload) = frame_of(&b, &l, &mut second).expect("the place in line");
        assert_eq!(frame, Frame::Hello);
        assert_eq!(Outbound::decode(&payload), Some(Outbound::JoinQueued { ahead: 1 }));
    }
    // The first one stopped asking: its connection ends busy and leaves the line.
    assert!(matches!(next(&mut l.hub).await, Input::Closed { from } if from == a.local_addr().expect("address")));
    l.hub.admit_joins(5);
    let Input::Hello { from, .. } = next(&mut l.hub).await else {
        panic!("the second join");
    };
    assert_eq!(from, b.local_addr().expect("address"));
    nothing_from(&mut l.hub).await;
}

#[tokio::test]
async fn a_hello_of_another_revision_is_closed_before_it_waits_in_line() {
    let mut l = listening(LIMITS);
    for (hello, code) in [
        (hello_of(PROTOCOL_VERSION - 1), CloseCode::Version),
        (pong(1), CloseCode::ProtocolError),
    ] {
        let socket = socket();
        let mut connection = handshake(&socket, &l);
        send(&socket, &l, &connection, Frame::Hello, &hello);
        let (frame, payload) = frame_of(&socket, &l, &mut connection).expect("the close");
        assert_eq!(
            (frame, parse_close(&payload)),
            (Frame::Close, Some((Some(code), &[][..])))
        );
    }
    l.hub.admit_joins(5);
    nothing_from(&mut l.hub).await;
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

// The voice stats once `sent` copies are counted: the relay counts a copy after the socket took it, which may be after the
// listener has it.
fn stats_of_sent(l: &Listening, sent: u64) -> VoiceStats {
    let mut stats = l.hub.take_voice_stats();
    let deadline = Instant::now() + WAIT;
    while stats.frames_out < sent && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
        let more = l.hub.take_voice_stats();
        stats.frames_out += more.frames_out;
        stats.dropped_not_allowed += more.dropped_not_allowed;
    }
    stats
}

fn peer_of(connection: &dlmp_game::Connection, addr: SocketAddr) -> crate::voice::Peer {
    crate::voice::Peer {
        addr,
        binding: connection.binding,
    }
}

// The route of the speaker with `binding` at `from`, as player 1 of token 10 with a distance of 40, its frames reaching
// `nearby`; None: it waits for its listeners.
fn route_of(from: SocketAddr, binding: [u8; 32], nearby: Option<Vec<crate::voice::Peer>>) -> Vec<RouteChange> {
    vec![RouteChange::Set(
        from,
        Route {
            binding,
            player_id: 1,
            player_token: 10,
            targets: nearby.map(|nearby| Targets {
                distance: 40.0,
                nearby: Some(nearby),
                channels: Vec::new(),
            }),
        },
    )]
}

#[tokio::test]
async fn a_voice_frame_reaches_the_listeners_of_its_route_under_the_server_s_identity() {
    use crate::voice::ChannelRoute;
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b, c) = (socket(), socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (mut near, from_b) = joined(&b, &mut l).await;
    let (mut member, from_c) = joined(&c, &mut l).await;
    l.hub.publish_voice(vec![RouteChange::Set(
        from_a,
        Route {
            binding: speaker.binding,
            player_id: 7,
            player_token: 70,
            targets: Some(Targets {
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
            }),
        },
    )]);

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

#[tokio::test]
async fn the_first_frames_of_a_transmission_wait_for_the_speaker_s_listeners() {
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b) = (socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (mut listener, from_b) = joined(&b, &mut l).await;
    let asks = l.hub.voice_asks();
    // The speaker may transmit and has no listeners yet: its frames wait, and the loop is asked once for them.
    l.hub.publish_voice(route_of(from_a, speaker.binding, None));
    send(&a, &l, &speaker, Frame::Voice, &voice(0, NEARBY));
    tokio::time::timeout(WAIT, asks.notified())
        .await
        .expect("the relay asks");
    send(&a, &l, &speaker, Frame::Voice, &voice(1, NEARBY));
    assert_eq!(heard(&b, &l, &mut listener, Duration::from_millis(100)), None);
    assert_eq!(l.hub.take_voice_waiting(), [(1, 10)]);
    assert!(l.hub.take_voice_talking().is_empty(), "a held frame is no speech yet");

    // Its listeners come: the held frames leave in order, then the next one.
    l.hub.publish_voice(route_of(
        from_a,
        speaker.binding,
        Some(vec![peer_of(&listener, from_b)]),
    ));
    assert_eq!(heard(&b, &l, &mut listener, WAIT), Some((1, 10, 0, NEARBY, 40.0)));
    assert_eq!(heard(&b, &l, &mut listener, WAIT), Some((1, 10, 1, NEARBY, 40.0)));
    send(&a, &l, &speaker, Frame::Voice, &voice(2, NEARBY));
    assert_eq!(heard(&b, &l, &mut listener, WAIT), Some((1, 10, 2, NEARBY, 40.0)));
    assert_eq!(l.hub.take_voice_talking(), [(1, 10)]);
    assert_eq!(stats_of_sent(&l, 3).frames_out, 3);

    // A frame that waited longer than the frames held for one speaker last is too late to send.
    l.hub.publish_voice(route_of(from_a, speaker.binding, None));
    send(&a, &l, &speaker, Frame::Voice, &voice(3, NEARBY));
    tokio::time::timeout(WAIT, asks.notified())
        .await
        .expect("the relay asks");
    std::thread::sleep(Duration::from_millis(400));
    l.hub.publish_voice(route_of(
        from_a,
        speaker.binding,
        Some(vec![peer_of(&listener, from_b)]),
    ));
    assert_eq!(heard(&b, &l, &mut listener, QUIET), None);
    let stats = l.hub.take_voice_stats();
    assert_eq!((stats.frames_out, stats.dropped_stale), (0, 1), "{stats:?}");
}

#[tokio::test]
async fn a_held_frame_the_speaker_may_not_send_is_dropped_and_is_no_speech() {
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b) = (socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (mut listener, _) = joined(&b, &mut l).await;
    let asks = l.hub.voice_asks();
    l.hub.publish_voice(route_of(from_a, speaker.binding, None));
    send(&a, &l, &speaker, Frame::Voice, &voice(0, NEARBY));
    tokio::time::timeout(WAIT, asks.notified())
        .await
        .expect("the relay asks");
    // A dead speaker may not talk nearby: the frame it held goes nowhere.
    let mut changes = route_of(from_a, speaker.binding, Some(Vec::new()));
    if let RouteChange::Set(_, route) = &mut changes[0] {
        route.targets.as_mut().expect("targets").nearby = None;
    }
    l.hub.publish_voice(changes);
    // The next frame takes the route the relay holds, so the held one went before it.
    send(&a, &l, &speaker, Frame::Voice, &voice(1, NEARBY));
    assert_eq!(heard(&b, &l, &mut listener, QUIET), None);
    let stats = l.hub.take_voice_stats();
    assert_eq!((stats.frames_in, stats.dropped_not_allowed), (2, 2), "{stats:?}");
    assert!(l.hub.take_voice_talking().is_empty());

    // A speaker whose route goes while its frames wait loses them.
    l.hub.publish_voice(route_of(from_a, speaker.binding, None));
    send(&a, &l, &speaker, Frame::Voice, &voice(2, NEARBY));
    tokio::time::timeout(WAIT, asks.notified())
        .await
        .expect("the relay asks");
    l.hub
        .publish_voice(vec![RouteChange::Remove(peer_of(&speaker, from_a))]);
    let deadline = Instant::now() + WAIT;
    while l.hub.take_voice_stats().dropped_not_allowed == 0 {
        assert!(Instant::now() < deadline, "the held frame is dropped");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[tokio::test]
async fn a_speaker_whose_route_was_taken_away_starts_a_new_stream_when_it_comes_back() {
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b) = (socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (mut listener, from_b) = joined(&b, &mut l).await;
    let hears = peer_of(&listener, from_b);
    l.hub
        .publish_voice(route_of(from_a, speaker.binding, Some(vec![hears])));
    for sequence in 0..3 {
        send(&a, &l, &speaker, Frame::Voice, &voice(sequence, NEARBY));
        assert_eq!(
            heard(&b, &l, &mut listener, WAIT),
            Some((1, 10, sequence, NEARBY, 40.0))
        );
    }
    // Muted and let speak again before the relay looked: its frames count from 0 anew, and that is a new stream.
    l.hub
        .publish_voice(vec![RouteChange::Remove(peer_of(&speaker, from_a))]);
    l.hub
        .publish_voice(route_of(from_a, speaker.binding, Some(vec![hears])));
    send(&a, &l, &speaker, Frame::Voice, &voice(0, NEARBY));
    assert_eq!(heard(&b, &l, &mut listener, WAIT), Some((1, 10, 0, NEARBY, 40.0)));
    assert_eq!(l.hub.take_voice_stats().dropped_stale, 0);
}

#[tokio::test]
async fn frames_held_for_a_route_taken_away_never_leave_even_when_it_comes_back() {
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b) = (socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (mut listener, from_b) = joined(&b, &mut l).await;
    let asks = l.hub.voice_asks();
    l.hub.publish_voice(route_of(from_a, speaker.binding, None));
    send(&a, &l, &speaker, Frame::Voice, &voice(5, NEARBY));
    tokio::time::timeout(WAIT, asks.notified())
        .await
        .expect("the relay asks");
    // Muted and let speak again before the relay looked: the frame held before the mute goes nowhere, and the next
    // stream counts from 0.
    l.hub
        .publish_voice(vec![RouteChange::Remove(peer_of(&speaker, from_a))]);
    l.hub.publish_voice(route_of(
        from_a,
        speaker.binding,
        Some(vec![peer_of(&listener, from_b)]),
    ));
    assert_eq!(heard(&b, &l, &mut listener, QUIET), None);
    send(&a, &l, &speaker, Frame::Voice, &voice(0, NEARBY));
    assert_eq!(heard(&b, &l, &mut listener, WAIT), Some((1, 10, 0, NEARBY, 40.0)));
    let stats = stats_of_sent(&l, 1);
    assert_eq!((stats.frames_out, stats.dropped_not_allowed), (1, 1), "{stats:?}");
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
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b) = (socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (mut listener, from_b) = joined(&b, &mut l).await;
    l.hub.publish_voice(route_of(
        from_a,
        speaker.binding,
        Some(vec![peer_of(&listener, from_b)]),
    ));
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
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b) = (socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (mut listener, from_b) = joined(&b, &mut l).await;
    let route = |binding, listener_binding| {
        route_of(
            from_a,
            binding,
            Some(vec![crate::voice::Peer {
                addr: from_b,
                binding: listener_binding,
            }]),
        )
    };
    // The route of another connection at the speaker's address takes none of its frames.
    l.hub.publish_voice(route([1; 32], listener.binding));
    send(&a, &l, &speaker, Frame::Voice, &voice(0, NEARBY));
    assert_eq!(heard(&b, &l, &mut listener, QUIET), None);
    assert_eq!(l.hub.take_voice_stats().dropped_not_allowed, 1);
    // A removal of that other connection leaves the route of the one at the address in place, and the reverse.
    l.hub.publish_voice(route(speaker.binding, [2; 32]));
    l.hub.publish_voice(vec![RouteChange::Remove(crate::voice::Peer {
        addr: from_a,
        binding: [1; 32],
    })]);
    assert!(l.hub.shared.voice.routes.read().expect("routes").contains_key(&from_a));
    // A listener named by another connection's binding at its address gets nothing.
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
    use dlmp_voice::wire::NEARBY;

    let mut l = listening(LIMITS);
    let (a, b) = (socket(), socket());
    let (speaker, from_a) = joined(&a, &mut l).await;
    let (listener, from_b) = joined(&b, &mut l).await;
    l.hub.publish_voice(route_of(
        from_a,
        speaker.binding,
        Some(vec![peer_of(&listener, from_b)]),
    ));
    // The relay stops at the first frame it takes, as a busy relay would; the reader goes on.
    let shared = l.hub.shared.clone();
    let busy = shared.voice.talking.lock().expect("the voice talking set");
    // Far more voice than real time has room for, and then game packets behind it.
    const FLOOD: u16 = 300;
    for sequence in 0..FLOOD {
        send(&a, &l, &speaker, Frame::Voice, &voice(sequence, NEARBY));
    }
    for nonce in 0..20 {
        send(&a, &l, &speaker, Frame::Packet, &pong(nonce));
    }
    for nonce in 0..20 {
        assert_eq!(
            pong_of(&next(&mut l.hub).await),
            Some(nonce),
            "every game packet, in order"
        );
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
    // Nobody takes the inputs while two connections send past the share of all unreliable game packets.
    for _ in 0..40 {
        send(&a, &l, &to_a, Frame::Packet, &unreliable());
        send(&b, &l, &to_b, Frame::Packet, &unreliable());
    }
    tokio::time::sleep(QUIET).await;

    let c = socket();
    let to_c = handshake(&c, &l);
    l.hub.admit_joins(1);
    send(&c, &l, &to_c, Frame::Hello, &client_hello());
    let (mut packets, mut hello) = (0, false);
    while let Ok(Some(input)) = tokio::time::timeout(QUIET, l.hub.recv()).await {
        match input {
            Input::Packet { .. } => packets += 1,
            Input::Hello { .. } => hello = true,
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(hello, "the reader answered the handshake and handed the hello over");
    assert_eq!(packets, 8, "the share of all unreliable game packets");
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
        l.hub.admit_joins(1);
        send(&socket, &l, &connection, Frame::Hello, &client_hello());
        // The queries of the flood come in between.
        let from = loop {
            if let Input::Hello { from, .. } = next(&mut l.hub).await {
                break from;
            }
        };
        l.hub.deliver(one(b"welcome", from, Carriage::Hello));
        assert_eq!(
            frame_of(&socket, &l, &mut connection),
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

// The crate this transport is built on agrees with an implementation of its own (scripts/game_connection_vectors.py).
// The game client's tests check their build of it against the same vectors.
#[test]
fn the_game_connection_matches_its_known_answer_vectors() {
    let vectors = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/fixtures/protocol/game_connection.txt"
    ));
    dlmp_game::test_support::check_vectors(vectors).unwrap_or_else(|error| panic!("{error}"));
}

#[test]
fn the_replay_window_matches_its_model() {
    dlmp_game::test_support::check_replay_window(0x0497, 64).unwrap_or_else(|error| panic!("{error}"));
}
