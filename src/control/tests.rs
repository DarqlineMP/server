//! The channel end to end: a real listener and TLS on loopback, the blocking client of `darqlinemp-control`, and a game
//! session whose server loop the test plays by hand.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use dlmp_control::client::{Connection, Error, timed_out};
use dlmp_control::pin;
use dlmp_control::wire::{
    AUTH_VERSION, AuthReply, AuthRequest, ClientFrame, CloseReason, Consumer, MAX_CLIENT_FRAME, OPERATOR_VERSION,
    OpenRefusal, OperatorOutcome, OperatorReply, OperatorRequest, Role, ServerFrame, Status, VERSION,
};
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;

use super::listener::{self, Hub, Limits};
use super::{ConnId, Input, Operator, Output};
use crate::event::AuthRequestEvent;
use crate::protocol::{HelloCredential, Outbound, PROTOCOL_VERSION, credential_message};
use crate::session::Session;
use crate::test_support::{Peer, addr, connect, drain, nm_at, session};

const TIMEOUT: Duration = Duration::from_secs(5);
const OPERATOR_TOKEN: [u8; 32] = [0x5A; 32];

struct Server {
    session: Session,
    hub: Hub,
    addr: SocketAddr,
    key: [u8; 32],
    /// Auth requests the test's auth resource answered, by action.
    answered: Vec<String>,
    /// Console lines the test's console ran.
    ran: Vec<String>,
    /// The connection of every `Open` seen, in order.
    opened: Vec<ConnId>,
}

impl Server {
    /// A server whose control channel has a TCP port of its own, or shares one with the client files.
    async fn start(limits: Limits, with_files: bool) -> Server {
        let mut session = session();
        session.set_operators(vec![Operator {
            name: "admin".into(),
            token_hash: Sha256::digest(OPERATOR_TOKEN).into(),
            roles: vec!["admin".into()],
        }]);
        let key = session.identity().public_key();
        let config = super::tls::server_config(session.identity()).expect("TLS config");
        let (hub, acceptor) = listener::channel(config, limits);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("address");
        let files = with_files.then(|| crate::http::Acceptor::new(Default::default()));
        tokio::spawn(crate::tcp::serve(listener, files, Some(acceptor)));
        Server {
            session,
            hub,
            addr,
            key,
            answered: Vec::new(),
            ran: Vec::new(),
            opened: Vec::new(),
        }
    }

    // One step of the server loop: the input, then the auth resource and the console of the test. The auth resource
    // answers every action but `hang`; the console answers `players` shortly and `big` at length.
    fn step(&mut self, input: Input) {
        if let Input::Open { conn, .. } = &input {
            self.opened.push(*conn);
        }
        self.session.control_input(input);
        for AuthRequestEvent {
            id,
            token,
            request_id,
            action,
            fields,
            ..
        } in drain!(self.session, AuthRequest)
        {
            self.answered.push(action.clone());
            if action != "hang" {
                let reply = vec![action, fields.join("+")];
                let _ = self
                    .session
                    .api()
                    .reply_auth_request(id, token, request_id, true, reply);
            }
        }
        loop {
            let rest = self.hub.deliver(self.session.take_control_output());
            if rest.is_empty() {
                break;
            }
            for output in rest {
                if let Output::Operator(call) = output {
                    let text = match call.line.as_str() {
                        "big" => "x".repeat(50_000),
                        line => format!("ran {line}"),
                    };
                    self.ran.push(call.line);
                    let reply = OperatorReply::new(OperatorOutcome::Success, &text);
                    self.session
                        .complete_operator_request(call.session, call.request_id, &reply);
                }
            }
        }
    }

    /// Runs the blocking `client` on a thread of its own and plays the server loop until it returns.
    async fn drive<T: Send + 'static>(&mut self, client: impl FnOnce() -> T + Send + 'static) -> T {
        let mut job = tokio::task::spawn_blocking(client);
        loop {
            tokio::select! {
                done = &mut job => return done.expect("the client panicked"),
                Some(input) = self.hub.recv() => self.step(input),
            }
        }
    }

    /// Plays the server loop until no input came for a moment.
    async fn settle(&mut self) {
        while let Ok(Some(input)) = tokio::time::timeout(Duration::from_millis(200), self.hub.recv()).await {
            self.step(input);
        }
    }
}

fn player(peer: Peer) -> Role {
    Role::Player {
        player_id: peer.id.0,
        session_token: peer.token,
        proof: None,
    }
}

fn operator(session: u8) -> Role {
    Role::Operator {
        name: "admin".into(),
        token: OPERATOR_TOKEN,
        session: [session; 16],
    }
}

fn open(addr: SocketAddr, key: [u8; 32], role: Role) -> Result<(Connection, ServerFrame), Error> {
    let mut conn = Connection::connect(addr, &key, TIMEOUT)?;
    conn.send(&ClientFrame::Open { version: VERSION, role })?;
    let answer = conn.recv()?;
    Ok((conn, answer))
}

fn opened(addr: SocketAddr, key: [u8; 32], role: Role) -> Connection {
    match open(addr, key, role) {
        Ok((conn, ServerFrame::OpenOk { .. })) => conn,
        Ok((_, other)) => panic!("expected OpenOk, got {other:?}"),
        Err(e) => panic!("open failed: {e}"),
    }
}

fn auth_frame(request_id: u32, action: &str) -> ClientFrame {
    ClientFrame::Request {
        request_id,
        consumer: Consumer::Auth as u8,
        version: AUTH_VERSION,
        body: AuthRequest {
            view_id: 1,
            action: action.into(),
            fields: vec!["name".into(), "secret".into()],
        }
        .encode(),
    }
}

fn console_frame(request_id: u32, line: &str) -> ClientFrame {
    ClientFrame::Request {
        request_id,
        consumer: Consumer::Operator as u8,
        version: OPERATOR_VERSION,
        body: OperatorRequest { line: line.into() }.encode(),
    }
}

fn reply(conn: &mut Connection) -> (u32, Status, Vec<u8>) {
    match conn.recv() {
        Ok(ServerFrame::Reply {
            request_id,
            status,
            body,
        }) => (request_id, status, body),
        other => panic!("expected a reply, got {other:?}"),
    }
}

// A session where every connection waits for the auth resource, and one such connection.
fn pending_player(server: &mut Server) -> Peer {
    server.session.set_auth(Some(Duration::from_secs(120)));
    connect(&mut server.session, addr(1))
}

#[tokio::test]
async fn a_player_logs_in_over_the_channel_on_the_port_it_shares_with_the_client_files() {
    let mut server = Server::start(Limits::SERVER, true).await;
    let peer = pending_player(&mut server);
    let (addr, key) = (server.addr, server.key);

    let fields = server
        .drive(move || {
            let mut conn = opened(addr, key, player(peer));
            conn.send(&auth_frame(1, "login")).expect("send");
            let (id, status, body) = reply(&mut conn);
            assert_eq!((id, status), (1, Status::Done));
            let reply = AuthReply::decode(&body).expect("an auth reply");
            assert!(reply.ok);
            reply.fields
        })
        .await;
    assert_eq!(fields, vec!["login".to_string(), "name+secret".to_string()]);
    assert_eq!(server.answered, vec!["login"]);

    // The same port still answers a plain HTTP request.
    let http = tokio::task::spawn_blocking(move || {
        let mut tcp = TcpStream::connect(addr).expect("connect");
        tcp.write_all(b"GET /nothing/here HTTP/1.1\r\n\r\n").expect("write");
        let mut answer = String::new();
        tcp.read_to_string(&mut answer).expect("read");
        answer
    })
    .await
    .expect("http");
    assert!(http.starts_with("HTTP/1.1 404"), "{http}");
}

#[tokio::test]
async fn a_client_that_pinned_another_key_does_not_complete_the_handshake() {
    let mut server = Server::start(Limits::SERVER, false).await;
    let addr = server.addr;
    let other = crate::identity::Identity::from_seed([9; 32]).public_key();
    let result = server
        .drive(move || Connection::connect(addr, &other, TIMEOUT).err())
        .await;
    assert!(matches!(result, Some(Error::Tls(_))), "{result:?}");
}

#[tokio::test]
async fn tls_1_2_plain_text_and_another_application_protocol_are_turned_away() {
    let mut server = Server::start(Limits::SERVER, false).await;
    let (addr, key) = (server.addr, server.key);

    // A TLS 1.2 ClientHello: no supported_versions extension, so 1.2 is the most it offers.
    let alert = server
        .drive(move || {
            let mut hello = vec![0x03, 0x03];
            hello.extend_from_slice(&[0x11; 32]);
            hello.extend_from_slice(&[0x00, 0x00, 0x02, 0xC0, 0x2F, 0x01, 0x00]);
            // Extensions: signature_algorithms (ed25519, ecdsa_secp256r1_sha256) and supported_groups (x25519).
            hello.extend_from_slice(&[0x00, 0x12]);
            hello.extend_from_slice(&[0x00, 0x0D, 0x00, 0x06, 0x00, 0x04, 0x08, 0x07, 0x04, 0x03]);
            hello.extend_from_slice(&[0x00, 0x0A, 0x00, 0x04, 0x00, 0x02, 0x00, 0x1D]);
            let mut handshake = vec![0x01, 0x00, 0x00, hello.len() as u8];
            handshake.extend_from_slice(&hello);
            let mut record = vec![0x16, 0x03, 0x01, 0x00, handshake.len() as u8];
            record.extend_from_slice(&handshake);
            let mut tcp = TcpStream::connect(addr).expect("connect");
            tcp.set_read_timeout(Some(TIMEOUT)).expect("timeout");
            tcp.write_all(&record).expect("write");
            let mut answer = Vec::new();
            let _ = tcp.read_to_end(&mut answer);
            answer
        })
        .await;
    assert_eq!(alert.first(), Some(&0x15), "an alert record, no ServerHello: {alert:?}");
    assert_eq!(alert[alert.len() - 2..], [2, 70], "fatal protocol_version");

    let silent = server
        .drive(move || {
            let mut tcp = TcpStream::connect(addr).expect("connect");
            tcp.set_read_timeout(Some(TIMEOUT)).expect("timeout");
            tcp.write_all(b"\x01\x00\x05hello, is this the control channel?")
                .expect("write");
            let mut answer = Vec::new();
            let _ = tcp.read_to_end(&mut answer);
            answer
        })
        .await;
    assert!(
        silent.first().is_none_or(|&b| b == 0x15),
        "plain text gets no frame back: {silent:?}"
    );

    let other_protocol = server
        .drive(move || {
            let mut config = pin::client_config(&key).expect("config");
            config.alpn_protocols = vec![b"h2".to_vec()];
            let name = pin::SERVER_NAME.try_into().expect("name");
            let mut tls = dlmp_control::rustls::ClientConnection::new(config.into(), name).expect("client");
            let mut tcp = TcpStream::connect(addr).expect("connect");
            tcp.set_read_timeout(Some(TIMEOUT)).expect("timeout");
            while tls.is_handshaking() {
                if let Err(e) = tls.complete_io(&mut tcp) {
                    return Some(e.to_string());
                }
            }
            None
        })
        .await;
    assert!(other_protocol.is_some(), "the handshake must fail");
}

#[tokio::test]
async fn a_request_repeated_after_a_reconnect_gets_the_reply_it_missed_and_runs_once() {
    let mut server = Server::start(Limits::SERVER, false).await;
    let peer = pending_player(&mut server);
    let (addr, key) = (server.addr, server.key);

    // The request goes out and the connection drops before the reply is read.
    server
        .drive(move || {
            let mut conn = opened(addr, key, player(peer));
            conn.send(&auth_frame(1, "login")).expect("send");
        })
        .await;
    server.settle().await;
    assert_eq!(server.answered, vec!["login"]);

    let (last, first, second) = server
        .drive(move || {
            let (mut conn, answer) = open(addr, key, player(peer)).expect("reopen");
            let ServerFrame::OpenOk { last_request_id, .. } = answer else {
                panic!("expected OpenOk, got {answer:?}");
            };
            conn.send(&auth_frame(1, "login")).expect("send");
            let first = reply(&mut conn);
            conn.send(&auth_frame(1, "login")).expect("send");
            let second = reply(&mut conn);
            (last_request_id, first, second)
        })
        .await;
    assert_eq!(last, 1);
    assert_eq!((first.0, first.1), (1, Status::Done));
    assert_eq!(first, second, "a duplicate gets the same reply");
    assert_eq!(server.answered, vec!["login"], "the auth resource was asked once");
}

#[tokio::test]
async fn a_channel_cannot_be_carried_over_to_the_next_game_connection() {
    let mut server = Server::start(Limits::SERVER, false).await;
    let old = pending_player(&mut server);
    let (addr, key) = (server.addr, server.key);

    let mut conn = server.drive(move || opened(addr, key, player(old))).await;

    // The player leaves; another connection takes the id with a new session.
    server.session.closed(crate::test_support::addr(1));
    let new = connect(&mut server.session, crate::test_support::addr(2));
    assert_eq!(new.id, old.id, "the id is reused");

    let (closed, reopen_old, reopen_new) = server
        .drive(move || {
            conn.send(&auth_frame(1, "login")).expect("send");
            let closed = conn.recv();
            let old_secret = open(addr, key, player(old)).map(|(_, answer)| answer);
            let new_session = open(addr, key, player(new)).map(|(_, answer)| answer);
            (closed, old_secret, new_session)
        })
        .await;
    assert!(
        matches!(
            closed,
            Ok(ServerFrame::Closed {
                reason: CloseReason::SessionEnded
            })
        ),
        "{closed:?}"
    );
    assert!(
        matches!(
            reopen_old,
            Ok(ServerFrame::OpenReject {
                reason: OpenRefusal::Refused,
                ..
            })
        ),
        "{reopen_old:?}"
    );
    assert!(matches!(reopen_new, Ok(ServerFrame::OpenOk { .. })), "{reopen_new:?}");
    assert!(server.answered.is_empty(), "the old channel's request never ran");
}

#[tokio::test]
async fn a_connection_that_brought_a_credential_opens_only_with_its_proof_of_this_tls_connection() {
    let mut server = Server::start(Limits::SERVER, false).await;
    server.session.set_auth(Some(Duration::from_secs(120)));
    let (addr, key) = (server.addr, server.key);
    let credential = SigningKey::from_bytes(&[0x33; 32]);
    let from = crate::test_support::addr(1);
    let sends = server.session.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(from),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: HelloCredential {
                key: credential.verifying_key().to_bytes(),
                proof: credential
                    .sign(&credential_message(&key, &crate::test_support::TEST_BINDING))
                    .to_bytes(),
            },
        },
        from,
    );
    let Some(Outbound::ServerHello { id, token, .. }) = sends.first().map(|s| &s.packet) else {
        panic!("expected ServerHello");
    };
    let (player_id, session_token) = (*id, *token);

    let (without, with) = server
        .drive(move || {
            let role = |proof| Role::Player {
                player_id,
                session_token,
                proof,
            };
            let without = open(addr, key, role(None)).map(|(_, answer)| answer);
            let mut conn = Connection::connect(addr, &key, TIMEOUT).expect("connect");
            let proof = credential.sign(&pin::proof_message(&key, conn.binding())).to_bytes();
            conn.send(&ClientFrame::Open {
                version: VERSION,
                role: role(Some(proof)),
            })
            .expect("send");
            (without, conn.recv())
        })
        .await;
    assert!(
        matches!(
            without,
            Ok(ServerFrame::OpenReject {
                reason: OpenRefusal::Refused,
                ..
            })
        ),
        "{without:?}"
    );
    assert!(matches!(with, Ok(ServerFrame::OpenOk { .. })), "{with:?}");
}

#[tokio::test]
async fn an_oversize_frame_a_flood_and_a_late_open_each_end_the_connection() {
    let limits = Limits {
        frames_per_second: 20,
        handshake: Duration::from_millis(300),
        ..Limits::SERVER
    };
    let mut server = Server::start(limits, false).await;
    let peer = pending_player(&mut server);
    let (addr, key) = (server.addr, server.key);

    let oversize = server
        .drive(move || {
            let mut conn = opened(addr, key, player(peer));
            let len = (MAX_CLIENT_FRAME + 1) as u16;
            let mut frame = len.to_le_bytes().to_vec();
            frame.extend(std::iter::repeat_n(0x02, usize::from(len)));
            let _ = conn.send_bytes(&frame);
            conn.recv()
        })
        .await;
    assert!(
        matches!(oversize, Err(Error::Closed | Error::Io(_))),
        "an oversize frame is not read: {oversize:?}"
    );

    let flood = server
        .drive(move || {
            let mut conn = opened(addr, key, player(peer));
            for request_id in 1..=200 {
                if conn.send(&ClientFrame::Cancel { request_id }).is_err() {
                    break;
                }
            }
            loop {
                match conn.recv() {
                    Ok(ServerFrame::Closed { reason }) => return Some(reason),
                    Ok(_) => {}
                    Err(_) => return None,
                }
            }
        })
        .await;
    // The server says why and closes; a client still writing may lose that last frame to the reset.
    assert!(matches!(flood, None | Some(CloseReason::ProtocolError)), "{flood:?}");

    let late = server
        .drive(move || {
            let mut conn = Connection::connect(addr, &key, TIMEOUT).expect("connect");
            std::thread::sleep(Duration::from_millis(600));
            conn.recv()
        })
        .await;
    assert!(
        matches!(
            late,
            Ok(ServerFrame::Closed {
                reason: CloseReason::ProtocolError
            }) | Err(Error::Closed | Error::Io(_))
        ),
        "{late:?}"
    );
    assert!(server.answered.is_empty());
}

#[tokio::test]
async fn a_peer_that_does_not_read_its_replies_is_dropped() {
    let mut server = Server::start(Limits::SERVER, false).await;
    let (addr, key) = (server.addr, server.key);

    let mut conn = server.drive(move || opened(addr, key, operator(1))).await;
    let id = *server.opened.last().expect("the connection opened");

    // Far more than the socket and the connection's queue hold, while the client reads nothing.
    let big = ServerFrame::Reply {
        request_id: 1,
        status: Status::Done,
        body: vec![0; 60_000],
    };
    let mut dropped = false;
    for _ in 0..2000 {
        server.hub.deliver(vec![Output::Frame {
            conn: id,
            frame: big.clone(),
        }]);
        tokio::task::yield_now().await;
        if let Ok(Some(Input::Closed { conn })) =
            tokio::time::timeout(Duration::from_millis(1), server.hub.recv()).await
        {
            dropped = conn == id;
            break;
        }
    }
    if !dropped {
        // The writer is stalled on the socket: the hub lets go of the connection once its queue is full.
        let closed = tokio::time::timeout(Duration::from_secs(30), server.hub.recv()).await;
        dropped = matches!(closed, Ok(Some(Input::Closed { conn })) if conn == id);
    }
    assert!(dropped, "the connection was let go");

    // The client finds the connection ended, whatever it had in its socket by then.
    let end = tokio::task::spawn_blocking(move || {
        conn.set_read_timeout(Some(Duration::from_secs(10)));
        loop {
            match conn.recv() {
                Ok(ServerFrame::Closed { reason }) => return Some(reason),
                Ok(_) => {}
                Err(e) if timed_out(&e) => panic!("the connection is still open"),
                Err(_) => return None,
            }
        }
    })
    .await
    .expect("client");
    assert!(matches!(end, None | Some(CloseReason::Overloaded)), "{end:?}");
}

#[tokio::test]
async fn an_operator_s_lines_reach_the_console_and_a_player_cannot_reach_it() {
    let mut server = Server::start(Limits::SERVER, false).await;
    let peer = pending_player(&mut server);
    let (addr, key) = (server.addr, server.key);

    // The channel checks no rights: the console checks every line against the operator's roles.
    let (ran, second, as_player, wrong_token) = server
        .drive(move || {
            let mut conn = opened(addr, key, operator(1));
            conn.send(&console_frame(1, "players")).expect("send");
            let ran = reply(&mut conn);
            conn.send(&console_frame(2, "shutdown")).expect("send");
            let second = reply(&mut conn);

            let mut game = opened(addr, key, player(peer));
            game.send(&console_frame(1, "players")).expect("send");
            let as_player = reply(&mut game);

            let wrong = Role::Operator {
                name: "admin".into(),
                token: [0; 32],
                session: [2; 16],
            };
            let wrong_token = open(addr, key, wrong).map(|(_, answer)| answer);
            (ran, second, as_player, wrong_token)
        })
        .await;
    assert_eq!((ran.0, ran.1), (1, Status::Done));
    assert_eq!(
        OperatorReply::decode(&ran.2).map(|r| r.text),
        Some("ran players".to_string())
    );
    assert_eq!(
        OperatorReply::decode(&second.2).map(|r| r.text),
        Some("ran shutdown".to_string())
    );
    assert_eq!(as_player.1, Status::Forbidden);
    assert!(
        matches!(
            wrong_token,
            Ok(ServerFrame::OpenReject {
                reason: OpenRefusal::Refused,
                ..
            })
        ),
        "{wrong_token:?}"
    );
    assert_eq!(
        server.ran,
        vec!["players", "shutdown"],
        "the player's line reached nothing"
    );
}

#[tokio::test]
async fn a_stopping_server_tells_its_connections_and_closes_them() {
    let mut server = Server::start(Limits::SERVER, false).await;
    let (addr, key) = (server.addr, server.key);
    let mut conn = server.drive(move || opened(addr, key, operator(1))).await;

    server.session.stop_control();
    server.hub.deliver(server.session.take_control_output());
    server.hub.drain(Duration::from_secs(2)).await;
    let (told, after) = tokio::task::spawn_blocking(move || (conn.recv(), conn.recv()))
        .await
        .expect("client");
    assert!(
        matches!(
            told,
            Ok(ServerFrame::Closed {
                reason: CloseReason::Shutdown
            })
        ),
        "{told:?}"
    );
    assert!(matches!(after, Err(Error::Closed | Error::Io(_))), "{after:?}");
}
