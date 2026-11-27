//! Password login end to end over the control channel's plane: the shipped sandbox as the auth resource, its
//! `passlogin` module, the password worker and the one-time codes. No sockets: the test hands the plane the frames a
//! connection would bring.

use std::net::SocketAddr;
use std::time::Duration;

use dlmp_control::wire::{AUTH_VERSION, AuthReply, AuthRequest, Consumer, Role, ServerFrame, Status, VERSION};
use tokio::sync::mpsc::UnboundedReceiver;

use super::auth_runtime::{hello, secret_of, view_of};
use super::shipped::{run_command, start_shipped};
use crate::control::{ConnId, Input, Output};
use crate::event_dispatch;
use crate::protocol::Outbound;
use crate::sdk::PlayerId;
use crate::secrets::{Done, Secrets};
use crate::test_support::{Harness, UNIX_START, addr};

struct World {
    h: Harness,
    answers: UnboundedReceiver<Done>,
    next_request: u32,
    elapsed: u64,
    // The view each connection's page is in, by peer.
    views: std::collections::HashMap<u16, u32>,
    // Each connection's session secret and generation, by peer.
    sessions: std::collections::HashMap<u16, (u64, u32)>,
    // Every game datagram the server made: what a capture of the UDP port would hold.
    datagrams: Vec<Vec<u8>>,
}

// A server whose auth resource is the shipped sandbox.
fn world() -> World {
    let mut h = Harness::new();
    h.session.set_auth(Some(Duration::from_secs(600)));
    h.host.set_auth_resource(Some("sandbox".into()));
    let (secrets, answers) = Secrets::new([7; 32]);
    h.host.set_secrets(secrets);
    start_shipped(&mut h, "sandbox");
    World {
        h,
        answers,
        next_request: 0,
        elapsed: 0,
        views: Default::default(),
        sessions: Default::default(),
        datagrams: Vec::new(),
    }
}

impl World {
    // A connection under `name` from peer `n`, and its control channel as connection `n`.
    fn connect(&mut self, n: u16, name: &str) -> PlayerId {
        self.connect_from(n, addr(n), name)
    }

    // As `connect`, from the address `from`.
    fn connect_from(&mut self, n: u16, from: SocketAddr, name: &str) -> PlayerId {
        let sends = hello(&mut self.h, from, name);
        self.capture(&sends);
        let Some(Outbound::ServerHello { id, player_token, .. }) = sends.first().map(|s| &s.packet) else {
            panic!("expected ServerHello");
        };
        let id = *id;
        self.sessions.insert(n, (secret_of(&sends), *player_token));
        self.views.insert(n, view_of(&sends).expect("the sign-in view"));
        self.h.session.control_input(Input::Open {
            conn: ConnId(u64::from(n)),
            ip: from.ip(),
            version: VERSION,
            role: Role::Player {
                player_id: id,
                session_token: secret_of(&sends),
                proof: None,
            },
            binding: [0; 32],
        });
        let opened = self.h.session.take_control_output();
        assert!(
            opened.iter().any(|o| matches!(
                o,
                Output::Frame {
                    frame: ServerFrame::OpenOk { .. },
                    ..
                }
            )),
            "the channel opens"
        );
        PlayerId(id)
    }

    // The signed-in player of peer `n` opens the authenticator page with /totp.
    fn open_totp(&mut self, n: u16, player: PlayerId) {
        let (_, sends) = run_command(&mut self.h, player.0, "totp");
        self.capture(&sends);
        self.views.insert(n, view_of(&sends).expect("the authenticator view"));
    }

    // The replies to `count` requests sent together, by request id, as the password worker answers them.
    fn replies(&mut self, count: usize) -> std::collections::HashMap<u32, Vec<String>> {
        let mut replies = std::collections::HashMap::new();
        loop {
            for output in self.h.session.take_control_output() {
                if let Output::Frame {
                    frame: ServerFrame::Reply { request_id, body, .. },
                    ..
                } = output
                {
                    replies.insert(request_id, AuthReply::decode(&body).expect("an auth reply").fields);
                }
            }
            if replies.len() == count {
                return replies;
            }
            self.worker_answers();
        }
    }

    // One auth request from the page of connection `n` and the auth resource's reply.
    fn ask(&mut self, n: u16, action: &str, fields: &[&str]) -> (bool, Vec<String>) {
        match self.request(n, action, fields) {
            Ok(reply) => reply,
            Err(status) => panic!("{action} ended as {status:?}"),
        }
    }

    // As `ask`, a few seconds after the last request; an error is the status of a request nobody answered.
    fn request(&mut self, n: u16, action: &str, fields: &[&str]) -> Result<(bool, Vec<String>), Status> {
        let request_id = self.send(n, action, fields);
        loop {
            for output in self.h.session.take_control_output() {
                if let Output::Frame {
                    frame:
                        ServerFrame::Reply {
                            request_id: id,
                            status,
                            body,
                        },
                    ..
                } = output
                {
                    assert_eq!(id, request_id, "{action}");
                    if status != Status::Done {
                        return Err(status);
                    }
                    let reply = AuthReply::decode(&body).expect("an auth reply");
                    return Ok((reply.ok, reply.fields));
                }
            }
            // The resource waits for the password worker.
            self.worker_answers();
        }
    }

    // The next finished password job reaches its callback.
    fn worker_answers(&mut self) {
        let done = self.answers.blocking_recv().expect("the worker answers");
        let sends = event_dispatch::after_secrets(&mut self.h.session, &mut self.h.host, vec![done]);
        self.capture(&sends);
    }

    // Hands the plane one auth request from the page of connection `n`, a few seconds after the last one, and the auth
    // resource its event. Returns the request id.
    fn send(&mut self, n: u16, action: &str, fields: &[&str]) -> u32 {
        self.h.session.advance(Duration::from_secs(3));
        self.elapsed += 3;
        self.next_request += 1;
        let request_id = self.next_request;
        self.h.session.control_input(Input::Request {
            conn: ConnId(u64::from(n)),
            request_id,
            consumer: Consumer::Auth as u8,
            version: AUTH_VERSION,
            body: AuthRequest {
                view_id: self.views[&n],
                action: action.into(),
                fields: fields.iter().map(|f| f.to_string()).collect(),
            }
            .encode(),
        });
        let sends = event_dispatch::lifecycle(&mut self.h.session, &mut self.h.host);
        self.capture(&sends);
        request_id
    }

    // The connection of peer `n` leaves.
    fn leave(&mut self, n: u16) {
        let sends = super::auth_runtime::closed(&mut self.h, addr(n));
        self.capture(&sends);
    }

    // The account `carl` with the password `correct horse` and an authenticator app; returns the app's key.
    fn carl_with_an_app(&mut self) -> String {
        let carl = self.connect(1, "PassCarl");
        self.ask(1, "login", &["carl", "correct horse"]);
        self.open_totp(1, carl);
        let (_, enroll) = self.ask(1, "totp_enroll", &[]);
        let code = self.code(&enroll[0]);
        let (ok, _) = self.ask(1, "totp_confirm", &[&code]);
        assert!(ok);
        enroll[0].clone()
    }

    fn capture(&mut self, sends: &[crate::session::Send]) {
        self.datagrams.extend(sends.iter().map(|send| send.packet.encode()));
    }

    // Whether `text` shows in any game datagram the server made.
    fn on_the_udp_wire(&self, text: &str) -> bool {
        self.datagrams
            .iter()
            .any(|datagram| datagram.windows(text.len()).any(|window| window == text.as_bytes()))
    }

    fn is_player(&mut self, id: PlayerId) -> bool {
        self.h.session.api().player(id).is_some()
    }

    fn code(&self, secret: &str) -> String {
        crate::secrets::totp_code_at(secret, UNIX_START + self.elapsed)
    }
}

#[test]
fn a_password_registers_an_account_and_a_wrong_one_does_not_open_it() {
    let mut w = world();
    let carl = w.connect(1, "PassCarl");

    let (ok, fields) = w.ask(1, "login", &["carl", "short"]);
    assert!(!ok && fields[0] == "invalid", "{fields:?}");
    assert!(!w.is_player(carl));

    let (ok, fields) = w.ask(1, "login", &["carl", "correct horse"]);
    assert!(ok && fields == ["registered"], "{fields:?}");
    assert!(w.is_player(carl), "the first login of a name signs it in");

    let again = w.connect(2, "PassCarlAgain");
    let (ok, fields) = w.ask(2, "login", &["carl", "wrong horse!"]);
    assert!(!ok && fields[0] == "denied", "{fields:?}");
    assert!(!w.is_player(again));
    let (ok, fields) = w.ask(2, "login", &["carl", "correct horse"]);
    assert!(ok && fields == ["signed_in"], "{fields:?}");
    assert!(w.is_player(again));
}

#[test]
fn an_authenticator_code_is_the_second_step_and_is_taken_once() {
    let mut w = world();
    let carl = w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    assert!(w.is_player(carl));

    // Signed in, the player adds an authenticator app: the same channel, now a player's, from the page of /totp.
    w.open_totp(1, carl);
    let (ok, enroll) = w.ask(1, "totp_enroll", &[]);
    assert!(ok, "{enroll:?}");
    let secret = enroll[0].clone();
    let (ok, _) = w.ask(1, "totp_confirm", &["000000"]);
    assert!(!ok, "a wrong code turns nothing on");
    let first = w.code(&secret);
    let (ok, recovery) = w.ask(1, "totp_confirm", &[&first]);
    assert!(ok && recovery.len() == 5, "{recovery:?}");

    // The next login needs the password and then a code the account has not taken yet.
    let again = w.connect(2, "PassCarlAgain");
    let (ok, fields) = w.ask(2, "totp", &[&first]);
    assert!(!ok && fields[0] == "invalid", "no code before the password: {fields:?}");
    let (ok, fields) = w.ask(2, "login", &["carl", "correct horse"]);
    assert!(ok && fields == ["totp"], "{fields:?}");
    assert!(!w.is_player(again), "the password alone lets nobody in");
    let (ok, fields) = w.ask(2, "totp", &[&first]);
    assert!(
        !ok && fields[0] == "denied",
        "the code that turned the app on is spent: {fields:?}"
    );

    w.h.session.advance(Duration::from_secs(60));
    w.elapsed += 60;
    let fresh = w.code(&secret);
    let (ok, fields) = w.ask(2, "totp", &[&fresh]);
    assert!(ok && fields == ["signed_in"], "{fields:?}");
    assert!(w.is_player(again));
}

#[test]
fn a_recovery_code_sets_a_new_password_once() {
    let mut w = world();
    let carl = w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    w.open_totp(1, carl);
    let (_, enroll) = w.ask(1, "totp_enroll", &[]);
    let code = w.code(&enroll[0]);
    let (ok, recovery) = w.ask(1, "totp_confirm", &[&code]);
    assert!(ok);

    let lost = w.connect(2, "PassCarlLost");
    let (ok, _) = w.ask(2, "recover", &["carl", "not a code", "battery staple"]);
    assert!(!ok);
    let (ok, fields) = w.ask(2, "recover", &["carl", &recovery[0], "battery staple"]);
    assert!(ok && fields == ["signed_in"], "{fields:?}");
    assert!(w.is_player(lost));

    let thief = w.connect(3, "PassThief");
    let (ok, _) = w.ask(3, "recover", &["carl", &recovery[0], "stolen password"]);
    assert!(!ok, "a recovery code is good once");
    let (ok, _) = w.ask(3, "login", &["carl", "correct horse"]);
    assert!(!ok, "the old password is gone");
    assert!(!w.is_player(thief));
    let (ok, fields) = w.ask(3, "login", &["carl", "battery staple"]);
    assert!(
        ok && fields == ["signed_in"],
        "recovery removed the authenticator app: {fields:?}"
    );
}

#[test]
fn a_password_answer_for_a_connection_that_left_reaches_nobody() {
    let mut w = world();
    let secret = w.carl_with_an_app();

    // The right password is on its way to the worker when its connection leaves, and the next one takes its id.
    let ghost = w.connect(2, "PassGhost");
    let request_id = w.send(2, "login", &["carl", "correct horse"]);
    let (_, generation) = w.sessions[&2];
    w.leave(2);
    let next = w.connect(3, "PassNext");
    assert_eq!(next, ghost, "the id is taken again");
    w.h.session.take_control_output();

    // No control tick has run, so the plane still holds the channel session of the connection that left.
    w.worker_answers();
    assert!(
        w.h.session.take_control_output().is_empty(),
        "the answer of the check is not written to a channel whose connection left"
    );
    assert!(
        w.h.session
            .api()
            .reply_auth_request(ghost, generation, request_id, true, vec!["signed_in".into()])
            .is_err(),
        "the core takes no reply for a connection that left"
    );

    // The newcomer did not inherit the password check: a code alone opens nothing.
    w.h.session.advance(Duration::from_secs(60));
    w.elapsed += 60;
    let code = w.code(&secret);
    let (ok, fields) = w.ask(3, "totp", &[&code]);
    assert!(!ok && fields[0] == "invalid", "{fields:?}");
    assert!(!w.is_player(next));
}

#[test]
fn an_account_takes_only_a_few_wrong_attempts_a_minute_from_all_connections_of_an_address() {
    let mut w = world();
    let carl = w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    assert!(w.is_player(carl));

    // The guesses come from one connection after another: the channel's own limits count per connection.
    for n in 2..7 {
        w.connect(n, &format!("PassGuess{n}"));
        let (ok, fields) = w.ask(n, "login", &["carl", "wrong horse!"]);
        assert!(!ok && fields[0] == "denied", "{fields:?}");
    }
    let owner = w.connect(7, "PassCarlAgain");
    let (ok, fields) = w.ask(7, "login", &["carl", "correct horse"]);
    assert!(
        !ok && fields[0] == "locked",
        "even the right password waits: {fields:?}"
    );
    assert!(!w.is_player(owner));

    w.h.session.advance(Duration::from_secs(60));
    w.elapsed += 60;
    event_dispatch::after_timers(&mut w.h.session, &mut w.h.host);
    let (ok, fields) = w.ask(7, "login", &["carl", "correct horse"]);
    assert!(ok && fields == ["signed_in"], "{fields:?}");
    assert!(w.is_player(owner));
}

#[test]
fn guesses_from_one_address_leave_the_account_open_to_another() {
    let mut w = world();
    w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    w.leave(1);

    let guesser = SocketAddr::from(([10, 0, 0, 2], 2));
    w.connect_from(2, guesser, "PassGuess");
    for _ in 0..5 {
        let (ok, fields) = w.ask(2, "login", &["carl", "wrong horse!"]);
        assert!(!ok && fields[0] == "denied", "{fields:?}");
    }
    let (ok, fields) = w.ask(2, "login", &["carl", "correct horse"]);
    assert!(!ok && fields[0] == "locked", "the guesser's address waits: {fields:?}");

    let owner = w.connect_from(3, SocketAddr::from(([10, 0, 0, 3], 3)), "PassCarlAgain");
    let (ok, fields) = w.ask(3, "login", &["carl", "correct horse"]);
    assert!(
        ok && fields == ["signed_in"],
        "the owner signs in from another address: {fields:?}"
    );
    assert!(w.is_player(owner));
}

#[test]
fn wrong_passwords_sent_together_take_no_more_than_the_limit() {
    let mut w = world();
    w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    for n in 2..10 {
        w.connect(n, &format!("PassGuess{n}"));
    }
    // Every request reaches the resource before the worker answers any.
    for n in 2..10 {
        w.send(n, "login", &["carl", "wrong horse!"]);
    }
    let replies = w.replies(8);
    let denied = replies.values().filter(|f| f[0] == "denied").count();
    let locked = replies.values().filter(|f| f[0] == "locked").count();
    assert_eq!((denied, locked), (5, 3), "{replies:?}");
}

#[test]
fn a_right_password_answered_after_its_window_takes_nothing_from_the_next() {
    let mut w = world();
    w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    w.connect(2, "PassCarlAgain");
    w.send(2, "login", &["carl", "correct horse"]);
    // The window of that attempt ends before the worker answers.
    w.h.session.advance(Duration::from_secs(61));
    w.elapsed += 61;
    event_dispatch::after_timers(&mut w.h.session, &mut w.h.host);
    w.worker_answers();

    w.connect(3, "PassGuess");
    for _ in 0..5 {
        let (ok, fields) = w.ask(3, "login", &["carl", "wrong horse!"]);
        assert!(!ok && fields[0] == "denied", "{fields:?}");
    }
    let (ok, fields) = w.ask(3, "login", &["carl", "wrong horse!"]);
    assert!(!ok && fields[0] == "locked", "the new window takes five: {fields:?}");
}

#[test]
fn one_address_holds_only_its_share_of_the_password_worker() {
    let mut w = world();
    w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    let busy = SocketAddr::from(([10, 0, 0, 9], 9));
    for n in 2..5 {
        w.connect_from(n, SocketAddr::new(busy.ip(), n), &format!("PassBusy{n}"));
    }
    w.connect_from(5, SocketAddr::from(([10, 0, 0, 10], 5)), "PassOther");
    // Every request reaches the resource before the worker answers any.
    for n in 2..6 {
        w.send(n, "login", &["carl", "wrong horse!"]);
    }
    let replies = w.replies(4);
    let mut kinds: Vec<&str> = replies.values().map(|f| f[0].as_str()).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["busy", "denied", "denied", "denied"], "{replies:?}");
    // The third of the busy address waits; the other address got its turn.
    assert_eq!(replies[&4][0], "busy", "{replies:?}");
}

#[test]
fn refused_opens_of_one_player_id_leave_the_others_of_the_address_alone() {
    use dlmp_control::wire::OpenRefusal;
    let mut w = world();
    let refusal = |w: &mut World, conn: u64, player_id: u32| {
        w.h.session.control_input(Input::Open {
            conn: ConnId(conn),
            ip: addr(1).ip(),
            version: VERSION,
            role: Role::Player {
                player_id,
                session_token: 0xDEAD,
                proof: None,
            },
            binding: [0; 32],
        });
        w.h.session.take_control_output().into_iter().find_map(|o| match o {
            Output::Frame {
                frame: ServerFrame::OpenReject { reason, .. },
                ..
            } => Some(reason),
            _ => None,
        })
    };
    for conn in 100..105 {
        assert_eq!(refusal(&mut w, conn, 9), Some(OpenRefusal::Refused));
    }
    assert_eq!(refusal(&mut w, 105, 9), Some(OpenRefusal::Busy), "that player id waits");
    // Another player of the same address opens its channel.
    w.connect(1, "PassCarl");

    // Three more ids are counted apart; the ids past them count together, so one address cannot fill the table.
    for (conn, id) in (110..).zip(10..13) {
        assert_eq!(refusal(&mut w, conn, id), Some(OpenRefusal::Refused));
    }
    for (conn, id) in (120..).zip(20..25) {
        assert_eq!(refusal(&mut w, conn, id), Some(OpenRefusal::Refused));
    }
    assert_eq!(
        refusal(&mut w, 130, 99),
        Some(OpenRefusal::Busy),
        "the other ids of the address wait"
    );
    assert_eq!(
        refusal(&mut w, 131, 10),
        Some(OpenRefusal::Refused),
        "an id counted apart has its own"
    );
}

#[test]
fn a_recovery_the_server_could_not_start_keeps_its_code() {
    let mut w = world();
    let carl = w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    w.open_totp(1, carl);
    let (_, enroll) = w.ask(1, "totp_enroll", &[]);
    let code = w.code(&enroll[0]);
    let (_, recovery) = w.ask(1, "totp_confirm", &[&code]);
    // Two password jobs of one address wait, so its recovery gets no third.
    let busy = std::net::Ipv4Addr::new(10, 0, 0, 9);
    for n in 2..5 {
        w.connect_from(n, SocketAddr::from((busy, n)), &format!("PassBusy{n}"));
    }
    w.send(2, "login", &["carl", "wrong horse!"]);
    w.send(3, "login", &["carl", "wrong horse!"]);
    w.send(4, "recover", &["carl", &recovery[0], "battery staple"]);
    let replies = w.replies(3);
    assert_eq!(replies.values().filter(|f| f[0] == "busy").count(), 1, "{replies:?}");
    let (ok, fields) = w.ask(4, "recover", &["carl", &recovery[0], "battery staple"]);
    assert!(ok && fields == ["signed_in"], "the code still works: {fields:?}");
}

#[test]
fn a_name_nobody_has_locks_like_one_somebody_has() {
    let mut w = world();
    w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    // One connection per name: the channel's own limits count per connection.
    for (n, name) in [(2, "carl"), (3, "nobody")] {
        w.connect(n, &format!("PassGuess{n}"));
        for _ in 0..5 {
            let (ok, fields) = w.ask(n, "recover", &[name, "AAAAAAAA", "new password"]);
            assert!(!ok && fields[0] == "denied", "{name}: {fields:?}");
        }
        let (ok, fields) = w.ask(n, "recover", &[name, "AAAAAAAA", "new password"]);
        assert!(!ok && fields[0] == "locked", "{name}: {fields:?}");
    }
    // A locked name is not registered either.
    w.connect(4, "PassGuess4");
    let (ok, fields) = w.ask(4, "login", &["nobody", "some password"]);
    assert!(!ok && fields[0] == "locked", "{fields:?}");
}

#[test]
fn an_account_with_an_authenticator_app_keeps_it_until_a_recovery_code_removes_it() {
    let mut w = world();
    w.carl_with_an_app();
    let (ok, fields) = w.ask(1, "totp_enroll", &[]);
    assert!(!ok && fields[0] == "enrolled", "{fields:?}");
}

#[test]
fn a_second_session_cannot_replace_the_app_another_one_just_turned_on() {
    let mut w = world();
    let first = w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    let second = w.connect(2, "PassCarlTwo");
    w.ask(2, "login", &["carl", "correct horse"]);

    // Both sessions of the account get a key before either confirms.
    w.open_totp(1, first);
    w.open_totp(2, second);
    let (_, ours) = w.ask(1, "totp_enroll", &[]);
    let (_, theirs) = w.ask(2, "totp_enroll", &[]);
    let code = w.code(&ours[0]);
    let (ok, recovery) = w.ask(1, "totp_confirm", &[&code]);
    assert!(ok && recovery.len() == 5, "{recovery:?}");

    let code = w.code(&theirs[0]);
    let (ok, fields) = w.ask(2, "totp_confirm", &[&code]);
    assert!(
        !ok && fields[0] == "enrolled",
        "the second key turns nothing on: {fields:?}"
    );

    // The first app and its recovery codes still stand.
    w.h.session.advance(Duration::from_secs(60));
    w.elapsed += 60;
    let third = w.connect(3, "PassCarlThree");
    let (ok, fields) = w.ask(3, "login", &["carl", "correct horse"]);
    assert!(ok && fields == ["totp"], "{fields:?}");
    let stale = w.code(&theirs[0]);
    let (ok, _) = w.ask(3, "totp", &[&stale]);
    assert!(!ok, "a code of the second key opens nothing");
    let fresh = w.code(&ours[0]);
    let (ok, fields) = w.ask(3, "totp", &[&fresh]);
    assert!(ok && fields == ["signed_in"], "{fields:?}");
    assert!(w.is_player(third));
    let lost = w.connect(4, "PassCarlLost");
    let (ok, _) = w.ask(4, "recover", &["carl", &recovery[0], "battery staple"]);
    assert!(ok, "the first session's recovery codes are the account's");
    assert!(w.is_player(lost));
}

#[test]
fn nothing_the_player_typed_or_was_shown_travels_in_a_game_packet() {
    let mut w = world();
    let carl = w.connect(1, "PassCarl");
    w.ask(1, "login", &["carl", "correct horse"]);
    w.open_totp(1, carl);
    let (_, enroll) = w.ask(1, "totp_enroll", &[]);
    let code = w.code(&enroll[0]);
    let (ok, recovery) = w.ask(1, "totp_confirm", &[&code]);
    assert!(ok);
    w.connect(2, "PassCarlLost");
    w.ask(2, "recover", &["carl", &recovery[0], "battery staple"]);

    assert!(w.datagrams.len() > 10, "the logins did send game packets");
    assert!(
        w.on_the_udp_wire("PassCarl"),
        "the capture sees what does travel: a nick"
    );
    for secret in [
        "correct horse",
        "battery staple",
        enroll[0].as_str(),
        code.as_str(),
        recovery[0].as_str(),
    ] {
        assert!(!w.on_the_udp_wire(secret), "'{secret}' is in a game packet");
    }
}

#[test]
fn a_request_out_of_its_stage_or_without_a_handler_is_refused() {
    let mut w = world();
    w.connect(1, "PassCarl");
    let (ok, fields) = w.ask(1, "totp_enroll", &[]);
    assert!(!ok && fields[0] == "invalid", "not before login: {fields:?}");
    let (ok, _) = w.ask(1, "no_such_action", &[]);
    assert!(!ok);
}

#[test]
fn only_a_page_of_the_auth_resource_s_open_view_reaches_it() {
    let mut w = world();
    let carl = w.connect(1, "PassCarl");
    let login_view = w.views[&1];

    w.views.insert(1, login_view + 100);
    assert_eq!(
        w.request(1, "login", &["carl", "correct horse"]).err(),
        Some(Status::Forbidden),
        "a view that does not exist"
    );
    w.views.insert(1, login_view);
    w.ask(1, "login", &["carl", "correct horse"]);
    assert!(w.is_player(carl));
    assert_eq!(
        w.request(1, "totp_enroll", &[]).err(),
        Some(Status::Forbidden),
        "the sign-in view closed with the login"
    );

    // A view another resource opened for the player is not the auth resource's.
    let other = super::start_with_probe(
        &mut w.h,
        "other",
        r#"dlmp.add_command_handler("page", function(player)
            assert(dlmp.open_view(player, { entry = "index.html" }))
        end)"#,
    );
    let _ = other;
    let (_, sends) = run_command(&mut w.h, carl.0, "page");
    if let Some(view) = view_of(&sends) {
        w.views.insert(1, view);
        assert_eq!(w.request(1, "totp_enroll", &[]).err(), Some(Status::Forbidden));
    }
}
