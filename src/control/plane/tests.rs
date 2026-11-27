use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};

use dlmp_control::wire::{AuthReply, OPERATOR_TOKEN_LEN};
use ed25519_dalek::{Signer, SigningKey};

use super::*;

const SERVER_KEY: [u8; SERVER_KEY_LEN] = [7; SERVER_KEY_LEN];
const BINDING: [u8; BINDING_LEN] = [9; BINDING_LEN];
const TOKEN: [u8; OPERATOR_TOKEN_LEN] = [0x5A; OPERATOR_TOKEN_LEN];

struct World {
    players: HashMap<u32, GameBinding>,
    auth: bool,
}

impl Game for World {
    fn binding(&self, player_id: u32) -> Option<GameBinding> {
        self.players.get(&player_id).copied()
    }

    fn auth_configured(&self) -> bool {
        self.auth
    }

    fn server_key(&self) -> [u8; SERVER_KEY_LEN] {
        SERVER_KEY
    }
}

fn world() -> World {
    let player = GameBinding {
        secret: 0xAABB,
        token: 1,
        credential: None,
        pending: true,
    };
    World {
        players: HashMap::from([(0, player)]),
        auth: true,
    }
}

fn ip(n: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, n))
}

fn plane() -> Plane {
    let mut plane = Plane::default();
    plane.set_operators(vec![Operator {
        name: "admin".into(),
        token_hash: Sha256::digest(TOKEN).into(),
        allow: vec!["players".into(), "status".into()],
    }]);
    plane
}

fn open_player(conn: u64, secret: u64, proof: Option<[u8; 64]>) -> Input {
    Input::Open {
        conn: ConnId(conn),
        ip: ip(1),
        version: VERSION,
        role: Role::Player {
            player_id: 0,
            session_token: secret,
            proof,
        },
        binding: BINDING,
    }
}

fn open_operator(conn: u64, name: &str, token: [u8; OPERATOR_TOKEN_LEN], session: u8) -> Input {
    Input::Open {
        conn: ConnId(conn),
        ip: ip(2),
        version: VERSION,
        role: Role::Operator {
            name: name.into(),
            token,
            session: [session; OPERATOR_SESSION_LEN],
        },
        binding: BINDING,
    }
}

fn auth(conn: u64, request_id: u32) -> Input {
    let request = AuthRequest {
        view_id: 1,
        action: "login".into(),
        fields: vec!["name".into(), "secret".into()],
    };
    Input::Request {
        conn: ConnId(conn),
        request_id,
        consumer: Consumer::Auth as u8,
        version: AUTH_VERSION,
        body: request.encode(),
    }
}

fn console(conn: u64, request_id: u32, line: &str) -> Input {
    Input::Request {
        conn: ConnId(conn),
        request_id,
        consumer: Consumer::Operator as u8,
        version: OPERATOR_VERSION,
        body: OperatorRequest { line: line.into() }.encode(),
    }
}

fn frames(out: &[Output]) -> Vec<(u64, ServerFrame)> {
    out.iter()
        .filter_map(|o| match o {
            Output::Frame { conn, frame } => Some((conn.0, frame.clone())),
            _ => None,
        })
        .collect()
}

fn status_of(out: &[Output]) -> Option<Status> {
    frames(out).into_iter().find_map(|(_, f)| match f {
        ServerFrame::Reply { status, .. } => Some(status),
        _ => None,
    })
}

fn opened(out: &[Output]) -> bool {
    frames(out).iter().any(|(_, f)| matches!(f, ServerFrame::OpenOk { .. }))
}

fn refusal(out: &[Output]) -> Option<OpenRefusal> {
    let closes = out.iter().any(|o| matches!(o, Output::Close { .. }));
    frames(out).into_iter().find_map(|(_, f)| match f {
        ServerFrame::OpenReject { reason, .. } if closes => Some(reason),
        _ => None,
    })
}

fn closed(out: &[Output]) -> Vec<(u64, CloseReason)> {
    frames(out)
        .into_iter()
        .filter_map(|(conn, f)| match f {
            ServerFrame::Closed { reason } => Some((conn, reason)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_player_channel_opens_with_the_session_secret_of_its_game_connection() {
    let (mut p, w, now) = (plane(), world(), Instant::now());
    assert_eq!(
        refusal(&p.input(now, open_player(1, 0xAABC, None), &w)),
        Some(OpenRefusal::Refused),
        "a wrong secret"
    );
    let mut nobody = open_player(2, 0xAABB, None);
    if let Input::Open {
        role: Role::Player { player_id, .. },
        ..
    } = &mut nobody
    {
        *player_id = 5;
    }
    assert_eq!(
        refusal(&p.input(now, nobody, &w)),
        Some(OpenRefusal::Refused),
        "no such connection"
    );
    assert!(opened(&p.input(now, open_player(3, 0xAABB, None), &w)));
    assert_eq!(p.session_count(), 1);
}

#[test]
fn another_channel_version_is_told_which_one_the_server_speaks() {
    let (mut p, w, now) = (plane(), world(), Instant::now());
    let mut open = open_player(1, 0xAABB, None);
    if let Input::Open { version, .. } = &mut open {
        *version = VERSION + 1;
    }
    let out = p.input(now, open, &w);
    assert_eq!(refusal(&out), Some(OpenRefusal::Version));
    assert!(
        frames(&out)
            .iter()
            .any(|(_, f)| matches!(f, ServerFrame::OpenReject { version: VERSION, .. }))
    );
}

#[test]
fn a_connection_with_a_credential_must_sign_this_tls_connection() {
    let (mut p, mut w, now) = (plane(), world(), Instant::now());
    let credential = SigningKey::from_bytes(&[3; 32]);
    w.players.get_mut(&0).unwrap().credential = Some(credential.verifying_key().to_bytes());
    let sign = |server: &[u8; 32], binding: &[u8; 32]| credential.sign(&proof_message(server, binding)).to_bytes();

    assert_eq!(
        refusal(&p.input(now, open_player(1, 0xAABB, None), &w)),
        Some(OpenRefusal::Refused),
        "no proof"
    );
    let other_connection = sign(&SERVER_KEY, &[1; BINDING_LEN]);
    assert_eq!(
        refusal(&p.input(now, open_player(2, 0xAABB, Some(other_connection)), &w)),
        Some(OpenRefusal::Refused),
        "a proof made for another TLS connection"
    );
    let other_server = sign(&[8; 32], &BINDING);
    assert_eq!(
        refusal(&p.input(now, open_player(3, 0xAABB, Some(other_server)), &w)),
        Some(OpenRefusal::Refused),
        "a proof made for another server"
    );
    let stranger = SigningKey::from_bytes(&[4; 32])
        .sign(&proof_message(&SERVER_KEY, &BINDING))
        .to_bytes();
    assert_eq!(
        refusal(&p.input(now, open_player(4, 0xAABB, Some(stranger)), &w)),
        Some(OpenRefusal::Refused),
        "another key's proof"
    );
    assert!(opened(&p.input(
        now,
        open_player(5, 0xAABB, Some(sign(&SERVER_KEY, &BINDING))),
        &w
    )));
}

#[test]
fn refused_opens_from_one_address_run_out() {
    let (mut p, w, mut now) = (plane(), world(), Instant::now());
    for conn in 0..u64::from(FAILED_OPENS) {
        assert_eq!(
            refusal(&p.input(now, open_player(conn, 1, None), &w)),
            Some(OpenRefusal::Refused)
        );
    }
    assert_eq!(
        refusal(&p.input(now, open_player(50, 2, None), &w)),
        Some(OpenRefusal::Busy),
        "a wrong secret waits"
    );
    assert!(
        opened(&p.input(now, open_player(51, 0xAABB, None), &w)),
        "the player's own secret is not held back by the address's refusals"
    );
    assert!(
        opened(&p.input(now, open_operator(52, "admin", TOKEN, 1), &w)),
        "another address is not held back"
    );
    now += FAILED_OPEN_WINDOW;
    p.tick(now, &w);
    assert_eq!(
        refusal(&p.input(now, open_player(53, 2, None), &w)),
        Some(OpenRefusal::Refused),
        "the window over, a wrong secret is checked again"
    );
}

#[test]
fn a_player_behind_an_address_others_spent_its_refusals_on_opens_their_channel() {
    let (mut p, mut w, now) = (plane(), world(), Instant::now());
    for id in 1..=8u32 {
        let binding = GameBinding {
            secret: 0x1000 + u64::from(id),
            token: id + 1,
            credential: None,
            pending: true,
        };
        w.players.insert(id, binding);
    }
    let open = |conn: u64, player_id: u32, secret: u64| Input::Open {
        conn: ConnId(conn),
        ip: ip(1),
        version: VERSION,
        role: Role::Player {
            player_id,
            session_token: secret,
            proof: None,
        },
        binding: BINDING,
    };
    // Wrong secrets for more player ids than an address counts apart, until every count of it is spent.
    let mut conn = 0;
    for id in 0..FAILED_OPEN_IDS as u32 + 3 {
        for _ in 0..FAILED_OPENS {
            conn += 1;
            p.input(now, open(conn, id, 1), &w);
        }
    }
    assert_eq!(
        refusal(&p.input(now, open(100, 7, 1), &w)),
        Some(OpenRefusal::Busy),
        "a wrong secret waits"
    );
    assert!(
        opened(&p.input(now, open(101, 7, 0x1007), &w)),
        "the player behind the same address opens with their own secret"
    );
}

#[test]
fn a_full_table_of_refused_addresses_turns_no_new_address_away() {
    let (mut p, w, now) = (plane(), world(), Instant::now());
    let from = |n: u32, secret: u64| {
        let mut open = open_player(u64::from(n), secret, None);
        if let Input::Open { ip, .. } = &mut open {
            *ip = IpAddr::from((0x0A00_0000 + n).to_be_bytes());
        }
        open
    };
    for n in 0..FAILED_OPEN_ADDRESSES as u32 {
        assert_eq!(refusal(&p.input(now, from(n, 1), &w)), Some(OpenRefusal::Refused));
    }
    let stranger = FAILED_OPEN_ADDRESSES as u32;
    for _ in 0..=FAILED_OPENS {
        assert_eq!(
            refusal(&p.input(now, from(stranger, 1), &w)),
            Some(OpenRefusal::Refused),
            "checked, not turned away unread"
        );
    }
    assert!(opened(&p.input(now, from(stranger, 0xAABB), &w)));
    assert_eq!(p.failed_opens.len(), FAILED_OPEN_ADDRESSES);
}

#[test]
fn refused_opens_count_against_an_ipv6_host_s_whole_prefix() {
    let (mut p, w, now) = (plane(), world(), Instant::now());
    let from = |conn: u64, host: u16, secret: u64| {
        let mut open = open_player(conn, secret, None);
        if let Input::Open { ip, .. } = &mut open {
            *ip = IpAddr::from([0x2001, 0xdb8, 1, 2, 0, 0, 0, host]);
        }
        open
    };
    for n in 0..FAILED_OPENS as u16 {
        assert_eq!(
            refusal(&p.input(now, from(u64::from(n), n, 1), &w)),
            Some(OpenRefusal::Refused)
        );
    }
    assert_eq!(refusal(&p.input(now, from(50, 0x99, 2), &w)), Some(OpenRefusal::Busy));
}

#[test]
fn an_auth_request_reaches_the_auth_resource_and_its_reply_the_connection() {
    let (mut p, w, now) = (plane(), world(), Instant::now());
    p.input(now, open_player(1, 0xAABB, None), &w);
    let out = p.input(now, auth(1, 1), &w);
    let Some(Output::Auth(call)) = out.first() else {
        panic!("expected an auth call");
    };
    assert_eq!((call.id, call.token, call.request_id), (0, 1, 1));
    assert_eq!(call.request.action, "login");
    assert!(frames(&out).is_empty(), "no reply before the resource answers");

    let key = SessionKey::Player { id: 0, token: 1 };
    let body = AuthReply {
        ok: true,
        fields: vec!["welcome".into()],
    }
    .encode();
    let (done, out) = p.complete(key, 1, body.clone());
    assert!(done);
    assert_eq!(
        frames(&out),
        vec![(
            1,
            ServerFrame::Reply {
                request_id: 1,
                status: Status::Done,
                body
            }
        )]
    );
    let (again, out) = p.complete(key, 1, Vec::new());
    assert!(!again && out.is_empty(), "a request is answered once");
}

#[test]
fn a_repeated_request_gets_the_stored_reply_and_runs_once() {
    let (mut p, w, now) = (plane(), world(), Instant::now());
    p.input(now, open_player(1, 0xAABB, None), &w);
    let key = SessionKey::Player { id: 0, token: 1 };

    p.input(now, auth(1, 1), &w);
    assert!(p.input(now, auth(1, 1), &w).is_empty(), "still waiting: dropped");
    p.complete(key, 1, vec![1, 0]);

    // The connection drops before the reply arrives; the client reopens and asks again.
    p.input(now, Input::Closed { conn: ConnId(1) }, &w);
    let out = p.input(now, open_player(2, 0xAABB, None), &w);
    assert!(
        frames(&out)
            .iter()
            .any(|(_, f)| matches!(f, ServerFrame::OpenOk { last_request_id: 1, .. }))
    );
    let out = p.input(now, auth(2, 1), &w);
    assert!(
        !out.iter().any(|o| matches!(o, Output::Auth(_))),
        "the resource is not asked again"
    );
    assert_eq!(
        frames(&out),
        vec![(
            2,
            ServerFrame::Reply {
                request_id: 1,
                status: Status::Done,
                body: vec![1, 0]
            }
        )]
    );
}

#[test]
fn a_reply_made_while_the_connection_was_away_waits_for_the_repeat() {
    let (mut p, w, now) = (plane(), world(), Instant::now());
    p.input(now, open_player(1, 0xAABB, None), &w);
    p.input(now, auth(1, 1), &w);
    p.input(now, Input::Closed { conn: ConnId(1) }, &w);
    let (done, out) = p.complete(SessionKey::Player { id: 0, token: 1 }, 1, vec![1, 0]);
    assert!(done && out.is_empty(), "nobody to write to");
    p.input(now, open_player(2, 0xAABB, None), &w);
    assert_eq!(status_of(&p.input(now, auth(2, 1), &w)), Some(Status::Done));
}

#[test]
fn an_id_at_or_below_the_last_one_without_a_stored_reply_is_stale() {
    let (mut p, w, mut now) = (plane(), world(), Instant::now());
    p.input(now, open_player(1, 0xAABB, None), &w);
    let key = SessionKey::Player { id: 0, token: 1 };
    assert_eq!(status_of(&p.input(now, auth(1, 0), &w)), Some(Status::Stale), "id 0");
    for id in 1..=(STORED_REPLIES as u32 + 1) {
        now += Duration::from_secs(5);
        p.input(now, auth(1, id), &w);
        p.complete(key, id, vec![1, 0]);
    }
    assert_eq!(
        status_of(&p.input(now, auth(1, 1), &w)),
        Some(Status::Stale),
        "its reply is no longer kept"
    );
    assert_eq!(status_of(&p.input(now, auth(1, 2), &w)), Some(Status::Done));
}

#[test]
fn a_second_open_of_the_session_takes_it_over_and_closes_the_first() {
    let (mut p, w, now) = (plane(), world(), Instant::now());
    p.input(now, open_player(1, 0xAABB, None), &w);
    let out = p.input(now, open_player(2, 0xAABB, None), &w);
    assert_eq!(closed(&out), vec![(1, CloseReason::Replaced)]);
    assert!(opened(&out));
    assert_eq!(p.session_count(), 1);
    let out = p.input(now, auth(1, 1), &w);
    assert_eq!(
        closed(&out),
        vec![(1, CloseReason::ProtocolError)],
        "the old connection speaks for nobody"
    );
}

#[test]
fn a_channel_dies_with_its_game_connection_and_cannot_speak_for_the_next_one() {
    let (mut p, mut w, now) = (plane(), world(), Instant::now());
    p.input(now, open_player(1, 0xAABB, None), &w);
    p.input(now, auth(1, 1), &w);

    // The player leaves and another connection takes the id, with a new generation and secret.
    w.players.insert(
        0,
        GameBinding {
            secret: 0xCCDD,
            token: 2,
            credential: None,
            pending: true,
        },
    );
    let out = p.input(now, auth(1, 2), &w);
    assert!(!out.iter().any(|o| matches!(o, Output::Auth(_))));
    assert_eq!(closed(&out), vec![(1, CloseReason::SessionEnded)]);
    let (done, _) = p.complete(SessionKey::Player { id: 0, token: 1 }, 1, vec![1, 0]);
    assert!(!done, "the old request has nobody to answer");
    assert_eq!(
        refusal(&p.input(now, open_player(2, 0xAABB, None), &w)),
        Some(OpenRefusal::Refused),
        "the old secret opens nothing"
    );

    assert!(opened(&p.input(now, open_player(3, 0xCCDD, None), &w)));
    w.players.clear();
    assert_eq!(closed(&p.tick(now, &w)), vec![(3, CloseReason::SessionEnded)]);
    assert_eq!(p.session_count(), 0);
}

#[test]
fn requests_are_limited_in_rate_in_flight_and_before_login() {
    let (mut p, mut w, mut now) = (plane(), world(), Instant::now());
    p.input(now, open_player(1, 0xAABB, None), &w);
    let key = SessionKey::Player { id: 0, token: 1 };

    for id in 1..=MAX_IN_FLIGHT as u32 {
        assert!(matches!(p.input(now, auth(1, id), &w).first(), Some(Output::Auth(_))));
    }
    assert_eq!(status_of(&p.input(now, auth(1, 5), &w)), Some(Status::Busy));
    for id in 1..=MAX_IN_FLIGHT as u32 {
        p.complete(key, id, vec![1, 0]);
    }
    assert_eq!(
        status_of(&p.input(now, auth(1, 6), &w)),
        Some(Status::RateLimited),
        "the burst is spent"
    );

    // Slowly, a connection without a credential still runs out before login.
    let mut id = 6;
    let mut admitted = MAX_IN_FLIGHT as u32;
    loop {
        now += Duration::from_secs(3);
        id += 1;
        let out = p.input(now, auth(1, id), &w);
        if status_of(&out) == Some(Status::RateLimited) {
            break;
        }
        assert!(matches!(out.first(), Some(Output::Auth(_))));
        p.complete(key, id, vec![1, 0]);
        admitted += 1;
    }
    assert_eq!(admitted, PREAUTH_REQUESTS_NO_CREDENTIAL);

    // Once the auth resource let it in, the cap of the login stage no longer applies.
    w.players.get_mut(&0).unwrap().pending = false;
    now += Duration::from_secs(3);
    assert!(matches!(
        p.input(now, auth(1, id + 1), &w).first(),
        Some(Output::Auth(_))
    ));
}

#[test]
fn a_request_nobody_answers_times_out_and_a_cancelled_one_is_over() {
    let (mut p, w, mut now) = (plane(), world(), Instant::now());
    p.input(now, open_player(1, 0xAABB, None), &w);
    let key = SessionKey::Player { id: 0, token: 1 };

    p.input(now, auth(1, 1), &w);
    now += REQUEST_TIMEOUT - Duration::from_secs(1);
    assert!(frames(&p.tick(now, &w)).is_empty());
    now += Duration::from_secs(1);
    assert_eq!(status_of(&p.tick(now, &w)), Some(Status::Timeout));
    assert!(!p.complete(key, 1, vec![1, 0]).0, "too late");

    p.input(now, auth(1, 2), &w);
    let out = p.input(
        now,
        Input::Cancel {
            conn: ConnId(1),
            request_id: 2,
        },
        &w,
    );
    assert_eq!(status_of(&out), Some(Status::Cancelled));
    assert!(!p.complete(key, 2, vec![1, 0]).0);
    let stray = Input::Cancel {
        conn: ConnId(1),
        request_id: 99,
    };
    assert!(p.input(now, stray, &w).is_empty(), "nothing to cancel");
}

#[test]
fn a_request_for_the_former_voice_consumer_is_unsupported() {
    let (mut p, mut w, now) = (plane(), world(), Instant::now());
    p.input(now, open_player(1, 0xAABB, None), &w);
    w.players.get_mut(&0).expect("the player").pending = false;
    let voice = Input::Request {
        conn: ConnId(1),
        request_id: 1,
        consumer: 3,
        version: 1,
        body: Vec::new(),
    };
    assert_eq!(status_of(&p.input(now, voice, &w)), Some(Status::Unsupported));
}

#[test]
fn a_request_is_checked_against_its_role_schema_and_consumer() {
    let (mut p, mut w, now) = (plane(), world(), Instant::now());
    p.input(now, open_player(1, 0xAABB, None), &w);
    p.input(now, open_operator(2, "admin", TOKEN, 1), &w);
    let request = |conn, request_id, consumer, version, body: &[u8]| Input::Request {
        conn: ConnId(conn),
        request_id,
        consumer,
        version,
        body: body.to_vec(),
    };

    assert_eq!(
        status_of(&p.input(now, console(1, 1, "players"), &w)),
        Some(Status::Forbidden),
        "a player asks for the console"
    );
    assert_eq!(
        status_of(&p.input(now, auth(2, 1), &w)),
        Some(Status::Forbidden),
        "an operator asks for the auth resource"
    );
    assert_eq!(
        status_of(&p.input(now, request(1, 2, 77, 1, &[]), &w)),
        Some(Status::Unsupported)
    );
    assert_eq!(
        status_of(&p.input(now, request(1, 3, Consumer::Auth as u8, 9, &[]), &w)),
        Some(Status::Unsupported)
    );
    assert_eq!(
        status_of(&p.input(now, request(1, 4, Consumer::Auth as u8, AUTH_VERSION, &[1, 2, 3]), &w)),
        Some(Status::Malformed)
    );
    w.auth = false;
    assert_eq!(
        status_of(&p.input(now, auth(1, 5), &w)),
        Some(Status::Unavailable),
        "no auth resource"
    );
    let before_open = p.input(now, auth(9, 1), &w);
    assert_eq!(closed(&before_open), vec![(9, CloseReason::ProtocolError)]);
}

#[test]
fn an_operator_opens_with_the_token_and_runs_only_the_allowed_commands() {
    let (mut p, w, now) = (plane(), world(), Instant::now());
    assert_eq!(
        refusal(&p.input(now, open_operator(1, "admin", [0; OPERATOR_TOKEN_LEN], 1), &w)),
        Some(OpenRefusal::Refused),
        "a wrong token"
    );
    assert_eq!(
        refusal(&p.input(now, open_operator(2, "nobody", TOKEN, 1), &w)),
        Some(OpenRefusal::Refused),
        "an unknown name"
    );
    assert!(opened(&p.input(now, open_operator(3, "admin", TOKEN, 1), &w)));

    let out = p.input(now, console(3, 1, "players"), &w);
    let Some(Output::Operator(call)) = out.first() else {
        panic!("expected a console call");
    };
    assert_eq!(
        (call.operator.as_str(), call.ip, call.line.as_str()),
        ("admin", ip(2), "players")
    );

    let out = p.input(now, console(3, 2, "shutdown now"), &w);
    assert_eq!(status_of(&out), Some(Status::Forbidden));
    assert!(
        out.iter().any(
            |o| matches!(o, Output::Denied { operator, line, .. } if operator == "admin" && line == "shutdown now")
        ),
        "a refused line leaves an audit note"
    );
    assert!(!out.iter().any(|o| matches!(o, Output::Operator(_))));
}

#[test]
fn an_operator_session_survives_a_reconnect_for_a_while_and_only_a_few_are_held() {
    let (mut p, w, mut now) = (plane(), world(), Instant::now());
    p.input(now, open_operator(1, "admin", TOKEN, 1), &w);
    let key = SessionKey::Operator {
        operator: 0,
        session: [1; OPERATOR_SESSION_LEN],
    };
    p.input(now, console(1, 1, "players"), &w);
    p.complete(key, 1, vec![0, 0, 0, 0]);
    p.input(now, Input::Closed { conn: ConnId(1) }, &w);

    p.input(now, open_operator(2, "admin", TOKEN, 1), &w);
    let out = p.input(now, console(2, 1, "players"), &w);
    assert!(
        !out.iter().any(|o| matches!(o, Output::Operator(_))),
        "the line does not run twice"
    );
    assert_eq!(status_of(&out), Some(Status::Done));

    p.input(now, Input::Closed { conn: ConnId(2) }, &w);
    now += OPERATOR_DETACHED;
    p.tick(now, &w);
    assert_eq!(p.session_count(), 0, "a session left for a minute is forgotten");

    for session in 0..OPERATOR_SESSIONS as u8 {
        assert!(opened(&p.input(
            now,
            open_operator(10 + u64::from(session), "admin", TOKEN, session),
            &w
        )));
    }
    assert_eq!(
        refusal(&p.input(now, open_operator(20, "admin", TOKEN, 99), &w)),
        Some(OpenRefusal::Busy),
        "every session is connected"
    );
    p.input(now, Input::Closed { conn: ConnId(10) }, &w);
    assert!(
        opened(&p.input(now, open_operator(21, "admin", TOKEN, 99), &w)),
        "a session without a connection gives way"
    );
}

#[test]
fn an_idle_console_is_closed_and_a_shutdown_closes_every_connection() {
    let (mut p, w, mut now) = (plane(), world(), Instant::now());
    p.input(now, open_operator(1, "admin", TOKEN, 1), &w);
    p.input(now, open_player(2, 0xAABB, None), &w);
    now += OPERATOR_IDLE;
    assert_eq!(
        closed(&p.tick(now, &w)),
        vec![(1, CloseReason::Idle)],
        "a player channel has no idle limit"
    );
    assert_eq!(closed(&p.shutdown()), vec![(2, CloseReason::Shutdown)]);
    assert_eq!(p.session_count(), 0);
}
