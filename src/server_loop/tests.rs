use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use dlmp_control::client::Connection;
use dlmp_control::wire::{
    ClientFrame, Consumer, OPERATOR_VERSION, OperatorOutcome, OperatorReply as WireReply, OperatorRequest, Role,
    ServerFrame, Status, VERSION,
};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tracing_subscriber::layer::SubscriberExt;

use crate::config::ServerConfig;
use crate::control::listener::{self, Limits as ControlLimits};
use crate::control::{Operator, OperatorCall, Output as ControlOutput};
use crate::resource::ResourceHost;
use crate::session::Session;

use super::console::{Audit, audit_command, installed_dir};
use super::{Parts, ServerLoop};

#[test]
fn the_audit_trail_keeps_a_line_whole_but_never_a_password() {
    assert_eq!(audit_command("ban 5 10 bad manners"), "ban 5 10 bad manners");
    assert_eq!(
        audit_command("password set hunter2 and more"),
        "password set <redacted>"
    );
    assert_eq!(audit_command("password clear"), "password clear");
    assert_eq!(audit_command("players"), "players");
}

#[test]
fn a_resource_is_started_only_from_a_folder_of_the_resources_root() {
    let root = std::path::Path::new("resources");
    assert_eq!(installed_dir(root, "freeroam"), Some(root.join("freeroam")));
    for name in ["..", ".", "../outside", "a/b", "/etc", "a/../../b", ""] {
        assert_eq!(installed_dir(root, name), None, "{name}");
    }
    #[cfg(windows)]
    for name in ["C:\\outside", "C:outside", "a\\b", "\\\\host\\share"] {
        assert_eq!(installed_dir(root, name), None, "{name}");
    }
}

#[test]
fn the_peer_log_limit_drops_no_audit_line() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tracing_subscriber::layer::{Context, Layer};

    struct Count(Arc<AtomicUsize>);
    impl<S: tracing::Subscriber> Layer<S> for Count {
        fn on_event(&self, _: &tracing::Event<'_>, _: Context<'_, S>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let count = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry()
        .with(crate::log_limit::PeerLogLimit::default())
        .with(Count(count.clone()));
    let refused = Audit {
        operator: "night-shift".into(),
        ip: "203.0.113.7".parse().unwrap(),
        command: "shutdown".into(),
        outcome: None,
    };
    tracing::subscriber::with_default(subscriber, || {
        for _ in 0..1000 {
            refused.log();
        }
    });
    assert_eq!(count.load(Ordering::Relaxed), 1000);
}

const TOKEN: [u8; 32] = [0x5A; 32];

// The loop around a control channel listener on loopback; its address.
async fn server(operators: Vec<Operator>) -> (ServerLoop, SocketAddr) {
    let now = Instant::now();
    let mut session = Session::new(now);
    session.set_operators(operators);
    let tls = crate::control::tls::server_config(session.identity()).expect("TLS config");
    let (control, acceptor) = listener::channel(tls, ControlLimits::SERVER);
    let tcp = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = tcp.local_addr().expect("address");
    tokio::spawn(crate::tcp::serve(tcp, None, Some(acceptor)));
    let server = ServerLoop::new(Parts {
        game: crate::transport::listen(
            session.identity(),
            UdpSocket::bind("127.0.0.1:0").expect("udp"),
            crate::transport::Limits::server(5, crate::handshake::CONNECTION_ATTEMPTS_PER_MINUTE, false),
        )
        .expect("game listener"),
        session,
        resources: ResourceHost::new(),
        config: ServerConfig::default(),
        resources_dir: ".".into(),
        rotations: Vec::new(),
        control,
        suppressed_warnings: crate::log_limit::PeerLogLimit::default().suppressed_counter(),
        start: now,
    });
    (server, addr)
}

fn admin() -> Operator {
    Operator {
        name: "admin".into(),
        token_hash: Sha256::digest(TOKEN).into(),
        allow: vec!["players".into(), "status".into(), "password".into(), "nosuch".into()],
    }
}

// Runs the loop's control branch until the client is done; the audit lines of the remote console go to the log.
async fn drive<T: std::marker::Send + 'static>(
    server: &mut ServerLoop,
    client: impl FnOnce() -> T + std::marker::Send + 'static,
) -> T {
    let mut job = tokio::task::spawn_blocking(client);
    loop {
        tokio::select! {
            done = &mut job => return done.expect("the client panicked"),
            Some(input) = server.control.recv() => server.control_input(input),
            Some(done) = server.loaded_rx.recv() => server.loaded(done),
        }
    }
}

// The audit lines the loop logs, as (operator, command, outcome).
#[derive(Clone, Default)]
struct AuditLog(std::sync::Arc<std::sync::Mutex<Vec<(String, String, String)>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for AuditLog {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        #[derive(Default)]
        struct Fields(std::collections::HashMap<&'static str, String>);
        impl tracing::field::Visit for Fields {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.insert(field.name(), format!("{value:?}"));
            }
        }
        let mut fields = Fields::default();
        event.record(&mut fields);
        if fields.0.get("message").map(String::as_str) == Some("[AUDIT] remote console") {
            let get = |name| fields.0.get(name).cloned().unwrap_or_default();
            self.0
                .lock()
                .unwrap()
                .push((get("operator"), get("command"), get("outcome")));
        }
    }
}

#[tokio::test]
async fn a_remote_operator_gets_the_local_console_s_answer_and_every_line_is_audited() {
    let log = AuditLog::default();
    let _subscriber = tracing::subscriber::set_default(tracing_subscriber::registry().with(log.clone()));
    let (mut server, addr) = server(vec![admin()]).await;
    let key = server.session.identity().public_key();

    let replies = drive(&mut server, move || {
        let mut conn = Connection::connect(addr, &key, Duration::from_secs(5)).expect("connect");
        let role = Role::Operator {
            name: "admin".into(),
            token: TOKEN,
            session: [1; 16],
        };
        conn.send(&ClientFrame::Open { version: VERSION, role }).expect("open");
        assert!(matches!(conn.recv(), Ok(ServerFrame::OpenOk { .. })));
        let lines = ["players", "password set hunter2", "shutdown", "nosuch thing"];
        let mut replies = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let request = ClientFrame::Request {
                request_id: i as u32 + 1,
                consumer: Consumer::Operator as u8,
                version: OPERATOR_VERSION,
                body: OperatorRequest { line: line.to_string() }.encode(),
            };
            conn.send(&request).expect("send");
            match conn.recv() {
                Ok(ServerFrame::Reply { status, body, .. }) => replies.push((status, WireReply::decode(&body))),
                other => panic!("expected a reply, got {other:?}"),
            }
        }
        replies
    })
    .await;

    // The same line on the local console, in the same state.
    let local = server.run_console_line("players").expect("an answer");
    let (status, players) = &replies[0];
    let players = players.as_ref().expect("a console reply");
    assert_eq!(*status, Status::Done);
    assert_eq!(players.outcome, OperatorOutcome::Success);
    assert_eq!(players.text, local.text);
    assert_eq!(players.text, "no players connected");

    assert_eq!(replies[1].0, Status::Done);
    assert!(
        server.session.password_required(),
        "the allowed line changed the server"
    );
    assert_eq!(
        replies[2],
        (Status::Forbidden, None),
        "a line outside the operator's list"
    );
    assert!(server.shutdown.is_none(), "a forbidden shutdown stops nothing");
    assert_eq!(
        replies[3].1.as_ref().map(|r| (r.outcome, r.text.as_str())),
        Some((OperatorOutcome::Unknown, "unknown command: nosuch"))
    );

    let line = |command: &str, outcome: &str| ("admin".to_string(), format!("{command:?}"), outcome.to_string());
    assert_eq!(
        *log.0.lock().unwrap(),
        vec![
            line("players", "Success"),
            line("password set <redacted>", "Success"),
            line("shutdown", "Forbidden"),
            line("nosuch thing", "Unknown"),
        ]
    );
}

#[tokio::test]
async fn a_remote_shutdown_stops_the_server_only_for_an_operator_allowed_to() {
    let (mut server, _) = server(vec![Operator {
        name: "owner".into(),
        token_hash: Sha256::digest(TOKEN).into(),
        allow: vec!["*".into()],
    }])
    .await;
    let call = OperatorCall {
        session: crate::control::SessionKey::Operator {
            operator: 0,
            session: [1; 16],
        },
        request_id: 1,
        operator: "owner".into(),
        ip: "127.0.0.1".parse().expect("ip"),
        line: "shutdown update".into(),
    };
    let done = server.run_remote(ControlOutput::Operator(call));
    assert_eq!(done.shutdown.as_deref(), Some("update (operator 'owner')"));
}

// A resources root with the resource `demo`, whose script sets a global.
fn demo_root(tag: &str) -> crate::test_support::TempDir {
    let root = crate::test_support::TempDir::new(tag);
    let dir = root.0.join("demo");
    std::fs::create_dir_all(&dir).expect("make resource dir");
    std::fs::write(
        dir.join("resource.toml"),
        "name = \"demo\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n",
    )
    .expect("write manifest");
    std::fs::write(dir.join("s.lua"), "started = true").expect("write script");
    root
}

#[tokio::test]
async fn a_console_start_reads_the_folder_off_the_loop_and_starts_when_it_is_read() {
    let root = demo_root("console-start");
    let (mut server, _) = server(Vec::new()).await;
    server.resources_dir = root.0.clone();

    server.console_line("resource start demo");
    assert!(
        server.resources.resource_id("demo").is_none(),
        "not before the folder is read"
    );
    server.console_line("resource start demo");
    assert_eq!(
        server.loading,
        ["demo"],
        "a second line for the resource begins nothing"
    );

    let done = server.loaded_rx.recv().await.expect("the folder is read");
    server.loaded(done);
    assert!(server.resources.resource_id("demo").is_some());
    assert!(server.loading.is_empty());
    assert!(server.loaded_rx.try_recv().is_err(), "one load");
}

#[tokio::test]
async fn a_reload_whose_folder_is_broken_leaves_the_resource_running() {
    let root = demo_root("console-reload");
    let (mut server, _) = server(Vec::new()).await;
    server.resources_dir = root.0.clone();
    server.console_line("resource start demo");
    let done = server.loaded_rx.recv().await.expect("read");
    server.loaded(done);
    let id = server.resources.resource_id("demo").expect("running");

    std::fs::write(root.0.join("demo").join("resource.toml"), "name = ").expect("break the manifest");
    server.console_line("resource reload demo");
    let done = server.loaded_rx.recv().await.expect("read");
    server.loaded(done);
    assert_eq!(server.resources.resource_id("demo"), Some(id), "the running one stays");
}

#[tokio::test]
async fn a_remote_start_is_answered_and_audited_when_the_resource_starts() {
    let log = AuditLog::default();
    let _subscriber = tracing::subscriber::set_default(tracing_subscriber::registry().with(log.clone()));
    let root = demo_root("remote-start");
    let (mut server, addr) = server(vec![Operator {
        name: "admin".into(),
        token_hash: Sha256::digest(TOKEN).into(),
        allow: vec!["resource".into()],
    }])
    .await;
    server.resources_dir = root.0.clone();
    let key = server.session.identity().public_key();

    let reply = drive(&mut server, move || {
        let mut conn = Connection::connect(addr, &key, Duration::from_secs(5)).expect("connect");
        let role = Role::Operator {
            name: "admin".into(),
            token: TOKEN,
            session: [1; 16],
        };
        conn.send(&ClientFrame::Open { version: VERSION, role }).expect("open");
        assert!(matches!(conn.recv(), Ok(ServerFrame::OpenOk { .. })));
        let request = ClientFrame::Request {
            request_id: 1,
            consumer: Consumer::Operator as u8,
            version: OPERATOR_VERSION,
            body: OperatorRequest {
                line: "resource start demo".into(),
            }
            .encode(),
        };
        conn.send(&request).expect("send");
        match conn.recv() {
            Ok(ServerFrame::Reply { status, body, .. }) => (status, WireReply::decode(&body)),
            other => panic!("expected a reply, got {other:?}"),
        }
    })
    .await;

    let id = server.resources.resource_id("demo").expect("started").0;
    let (status, reply) = reply;
    assert_eq!(status, Status::Done);
    let reply = reply.expect("a console reply");
    assert_eq!(reply.outcome, OperatorOutcome::Success);
    assert_eq!(reply.text, format!("resource started name=demo id={id}"));
    assert_eq!(
        *log.0.lock().unwrap(),
        vec![(
            "admin".to_string(),
            format!("{:?}", "resource start demo"),
            "Success".to_string()
        )]
    );
}

#[tokio::test]
async fn a_shutdown_line_on_the_local_console_ends_the_loop() {
    let (mut server, _) = server(Vec::new()).await;
    server.console_line("shutdown maintenance");
    assert_eq!(server.shutdown.as_deref(), Some("maintenance"));
}

#[tokio::test]
async fn a_storage_step_hands_over_at_most_its_share_of_answers() {
    let (mut server, _) = server(Vec::new()).await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    for ticket in 1..=100 {
        tx.send(crate::storage::Completion {
            ticket,
            reply: crate::storage::Reply::Committed,
        })
        .expect("send");
    }
    let first = rx.try_recv().expect("an answer");
    server.storage(first, &mut rx);
    assert_eq!(
        rx.len(),
        100 - crate::storage::MAX_ANSWERS_PER_STEP,
        "the rest wait in order"
    );
}
