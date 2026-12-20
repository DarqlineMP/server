mod player_console;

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
use crate::operator::OperatorStatus;
use crate::resource::ResourceHost;
use crate::roles::{RoleBook, RoleDef, RoleSet, RoleStore};
use crate::sdk::Issuer;
use crate::session::Session;

use super::console::{Audit, installed_dir};
use super::{
    FRAME_SHARE_MAX, JOIN_SLOW_TICKS, JOINS_PER_TICK, Load, Pace, Parts, SHED_AFTER, ServerLoop, TAKE_BACK_AFTER,
};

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

// The roles the tests' operators act with: `owner` holds every right, `watch` reads and sets the password, `starter`
// runs resources.
fn roles() -> RoleBook {
    let role = |name: &str, rank: Option<i64>, rights: &[&str]| RoleDef {
        name: name.into(),
        rank,
        rights: rights.iter().map(|r| r.to_string()).collect(),
        ..RoleDef::default()
    };
    RoleBook {
        set: RoleSet::resolve(vec![
            role("owner", Some(50), &["*"]),
            role("watch", Some(10), &["players", "info", "password", "demo:kick"]),
            role("starter", None, &["resources_manage"]),
        ])
        .expect("roles"),
        store: RoleStore::in_memory(None),
    }
}

// The loop around a control channel listener on loopback; its address.
async fn server(operators: Vec<Operator>) -> (ServerLoop, SocketAddr) {
    server_with(operators, roles(), ".".into()).await
}

// The loop around a control channel listener on loopback, with `roles` and the resources root `resources_dir`; its
// address.
async fn server_with(
    operators: Vec<Operator>,
    roles: RoleBook,
    resources_dir: std::path::PathBuf,
) -> (ServerLoop, SocketAddr) {
    let now = Instant::now();
    let mut session = Session::new(now);
    session.set_operators(operators);
    session.set_roles(roles);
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
        resources_dir,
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
        roles: vec!["watch".into()],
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
    let local = server.run_console_line("players", &Issuer::Console).expect("an answer");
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
        "a line the operator's rights do not allow"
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
        roles: vec!["owner".into()],
    }])
    .await;
    let call = |roles: &[&str]| OperatorCall {
        session: crate::control::SessionKey::Operator {
            operator: 0,
            session: [1; 16],
        },
        request_id: 1,
        operator: "owner".into(),
        roles: roles.iter().map(|r| r.to_string()).collect(),
        ip: "127.0.0.1".parse().expect("ip"),
        line: "shutdown update".into(),
    };
    let done = server.run_remote(ControlOutput::Operator(call(&["watch"])));
    assert_eq!(done.shutdown, None, "no right to shut down");
    assert_eq!(done.audit.map(|a| a.outcome), Some(None), "audited as forbidden");
    let done = server.run_remote(ControlOutput::Operator(call(&["owner"])));
    assert_eq!(done.shutdown.as_deref(), Some("update (operator 'owner')"));
}

#[tokio::test]
async fn every_built_in_command_and_subcommand_needs_a_right_of_its_own_and_help_none() {
    let (mut server, _) = server(Vec::new()).await;
    let right_of = |line: &str| match crate::console::core_need(line) {
        Some(crate::console::Need::Right(right)) => Some(right),
        Some(crate::console::Need::Nothing) => None,
        other => panic!("{line}: {other:?}"),
    };
    let table = [
        ("help", None),
        ("status", Some("info")),
        ("uptime", Some("info")),
        ("version", Some("info")),
        ("sver", Some("info")),
        ("perf memory", Some("info")),
        ("players", Some("players")),
        ("password set x", Some("password")),
        ("password clear", Some("password")),
        ("shutdown", Some("shutdown")),
        ("resource list", Some("resources_view")),
        ("resource start demo", Some("resources_manage")),
        ("resource stop demo", Some("resources_manage")),
        ("resource reload demo", Some("resources_manage")),
        ("resource reload_models demo", Some("resources_manage")),
        ("role list", Some("roles_view")),
        ("role add 1 helper 0", None),
        ("role remove 1 helper", None),
    ];
    for (line, right) in table {
        assert_eq!(right_of(line).as_deref(), right, "{line}");
        if let Some(right) = right {
            assert!(crate::roles::SERVER_RIGHTS.contains(&right), "{right}");
        }
    }
    for word in crate::event_dispatch::CORE_CONSOLE_COMMANDS {
        assert!(crate::console::core_need(word).is_some(), "{word} has a right");
    }

    // A resource's console command: its right, or only "*" without one; a word nobody answers needs nothing.
    let root = crate::test_support::TempDir::new("console-rights");
    let dir = root.0.join("demo");
    std::fs::create_dir_all(&dir).expect("make resource dir");
    std::fs::write(
        dir.join("resource.toml"),
        "name = \"demo\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\nrights = [\"kick\"]\n",
    )
    .expect("write manifest");
    std::fs::write(
        dir.join("s.lua"),
        "dlmp.add_console_command('open', function() end)\n\
         dlmp.add_console_command('kick', function() end, { right = 'kick' })",
    )
    .expect("write script");
    let (result, _) = {
        let mut api = server.session.api();
        server
            .resources
            .with_api(&mut api, |host| host.start_resource_from_dir(&dir))
    };
    result.expect("started");
    let watch = Issuer::Operator {
        name: "w".into(),
        roles: vec!["watch".into()],
    };
    let owner = Issuer::Operator {
        name: "o".into(),
        roles: vec!["owner".into()],
    };
    let starter = Issuer::Operator {
        name: "s".into(),
        roles: vec!["starter".into()],
    };
    assert!(server.permits(&watch, "kick 3"), "the command's right");
    assert!(!server.permits(&starter, "kick 3"));
    assert!(!server.permits(&watch, "open"), "no right: only \"*\"");
    assert!(server.permits(&owner, "open"));
    assert!(server.permits(&Issuer::Console, "open"), "and the local console");
    assert!(server.permits(&starter, "nosuch 1"), "an unknown word answers itself");
    assert!(server.permits(&starter, "help"));
    assert!(!server.permits(&starter, "resource list"));
    assert!(server.permits(&starter, "resource stop demo"));
    assert!(!server.permits(&watch, "shutdown"));
    assert!(server.permits(&watch, "status"));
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

// The names of the resources whose folders are being read.
fn loading(server: &ServerLoop) -> Vec<&str> {
    server.loading.iter().map(|(name, _)| name.as_str()).collect()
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
        loading(&server),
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
async fn models_reload_off_the_loop_for_the_console_and_for_a_script() {
    let root = crate::test_support::TempDir::new("console-models");
    let dir = root.0.join("props");
    std::fs::create_dir_all(&dir).expect("make resource dir");
    std::fs::write(
        dir.join("resource.toml"),
        "name = \"props\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n\
         [models.crate]\nmesh = \"crate.glb\"\nbase = 3095\n",
    )
    .expect("write manifest");
    std::fs::write(
        dir.join("s.lua"),
        r#"
        dlmp.add_console_command("remodel", function()
            dlmp.reload_models("props", function(changed, why)
                ended = changed and ("changed " .. table.concat(changed, ",")) or why
            end)
        end)
        dlmp.add_console_command("ended", function() print(tostring(ended)) end)
        "#,
    )
    .expect("write script");
    std::fs::write(dir.join("crate.glb"), crate::resource_models::sample_glb()).expect("write model");
    let (mut server, _) = server(Vec::new()).await;
    server.resources_dir = root.0.clone();
    server.console_line("resource start props");
    let done = server.loaded_rx.recv().await.expect("read");
    server.loaded(done);
    let id = server.resources.resource_id("props").expect("running");

    server.console_line("resource reload_models props");
    assert_eq!(loading(&server), ["props"]);
    server.console_line("resource reload_models props");
    assert_eq!(loading(&server), ["props"], "a second line begins nothing");
    let done = server.loaded_rx.recv().await.expect("read");
    server.loaded(done);
    assert!(server.loading.is_empty());
    assert_eq!(
        server.resources.resource_id("props"),
        Some(id),
        "the resource keeps running"
    );

    std::fs::write(
        dir.join("crate.glb"),
        crate::resource_models::textured_glb("Wood", &crate::resource_models::images::encode_png(1, 1, &[9; 4])),
    )
    .expect("edit model");
    server.console_line("remodel");
    assert_eq!(loading(&server), ["props"], "the script's reload began after its step");
    let done = server.loaded_rx.recv().await.expect("read");
    server.loaded(done);
    let answer = server.run_console_line("ended", &Issuer::Console).expect("an answer");
    assert_eq!(answer.text.trim(), "changed crate");
    assert_eq!(server.resources.resource_id("props"), Some(id));
}

#[tokio::test]
async fn a_remote_start_is_answered_and_audited_when_the_resource_starts() {
    let log = AuditLog::default();
    let _subscriber = tracing::subscriber::set_default(tracing_subscriber::registry().with(log.clone()));
    let root = demo_root("remote-start");
    let (mut server, addr) = server(vec![Operator {
        name: "admin".into(),
        token_hash: Sha256::digest(TOKEN).into(),
        roles: vec!["starter".into()],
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
async fn perf_memory_measures_the_live_lua_memory_and_leaves_the_window_open() {
    let (mut server, _) = server(Vec::new()).await;
    server.step(crate::perf::StepKind::Packet, |_| {});
    let memory = server
        .run_console_line("perf memory", &Issuer::Console)
        .expect("an answer");
    assert_eq!(memory.status, OperatorStatus::Success);
    assert!(memory.text.starts_with("perf memory lua_live_kib="), "{}", memory.text);
    let report = server.run_console_line("perf", &Issuer::Console).expect("an answer");
    assert!(report.text.contains("perf step kind=packet n=1 "), "{}", report.text);
    let wrong = server
        .run_console_line("perf memory now", &Issuer::Console)
        .expect("an answer");
    assert_eq!(wrong.status, OperatorStatus::Usage);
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

#[tokio::test]
async fn frames_wait_past_their_step_for_the_next_flush() {
    let (mut server, _) = server(Vec::new()).await;
    let frame = crate::session::Send {
        to: vec![SocketAddr::from(([127, 0, 0, 1], 9))],
        packet: crate::protocol::Outbound::RemotePlayerSync {
            id: 0,
            player_token: 1,
            seq: 1,
            frame: crate::test_support::test_frame(),
        },
    };
    let held = server.step(crate::perf::StepKind::Packet, |s| {
        s.deliver(std::slice::from_ref(&frame));
        // A later hand-off of the step, such as a script's answer to the packet, still goes before it.
        s.deliver(&[]);
        s.game.frames_held()
    });
    assert_eq!(held, 1, "the frame waits past its step");
    server.step(crate::perf::StepKind::Packet, |s| {
        s.deliver(std::slice::from_ref(&frame))
    });
    assert_eq!(server.game.frames_held(), 2, "with the frames of the next steps");
    server.flush_frames();
    assert_eq!(server.game.frames_held(), 0, "and leaves with them at the flush");

    // A close of the address, by the server or by the client, drops the frames for it, so a new connection from it never
    // gets them.
    let kick = crate::session::Send::kick(frame.to[0], "bye");
    server.step(crate::perf::StepKind::Packet, |s| {
        s.deliver(std::slice::from_ref(&frame));
        s.deliver(std::slice::from_ref(&kick));
    });
    assert_eq!(server.game.frames_held(), 0, "no frame waits for the kicked address");
    server.step(crate::perf::StepKind::Packet, |s| {
        s.deliver(std::slice::from_ref(&frame))
    });
    server.game_input(crate::transport::Input::Closed { from: frame.to[0] });
    assert_eq!(server.game.frames_held(), 0, "no frame waits for the closed address");
}

// Runs `load` for `ticks` reliable ticks of 100 ms, each `busy` of it in steps; the pace after the last.
fn run_load(load: &mut Load, at: &mut Instant, ticks: u32, busy: f32) -> Pace {
    let tick = Duration::from_millis(100);
    let mut pace = None;
    for _ in 0..ticks {
        load.busy(tick.mul_f32(busy));
        *at += tick;
        pace = Some(load.sample(*at));
    }
    pace.expect("a tick")
}

#[test]
fn an_idle_loop_lets_joins_in_at_full_pace_and_every_frame_through() {
    let mut at = Instant::now();
    let mut load = Load::new(at);
    let pace = run_load(&mut load, &mut at, 20, 0.2);
    assert_eq!((pace.joins, pace.frame_share), (JOINS_PER_TICK, 1));
    let pace = run_load(&mut load, &mut at, 20, 0.7);
    assert!((1..JOINS_PER_TICK).contains(&pace.joins), "{}", pace.joins);
    assert_eq!(pace.frame_share, 1);
}

#[test]
fn a_loop_at_its_limit_sheds_frames_step_by_step_and_still_lets_joins_in() {
    let mut at = Instant::now();
    let mut load = Load::new(at);
    let pace = run_load(&mut load, &mut at, 20, 1.0);
    // The first ticks only bring the smoothed load up; then a share more every `SHED_AFTER`.
    assert!(pace.frame_share > 2 && pace.frame_share <= 1 + 20 * 100 / SHED_AFTER.as_millis() as u32);
    assert_eq!(pace.joins, 1);
    let pace = run_load(&mut load, &mut at, 200, 1.0);
    assert_eq!(pace.frame_share, FRAME_SHARE_MAX);
    let joins: usize = (0..JOIN_SLOW_TICKS * 4)
        .map(|_| run_load(&mut load, &mut at, 1, 1.0).joins)
        .sum();
    assert_eq!(
        joins, 4,
        "one join every {JOIN_SLOW_TICKS} ticks with nothing left to shed"
    );
}

#[test]
fn a_busy_sender_sheds_frames_and_slows_joins_while_the_loop_idles() {
    let mut at = Instant::now();
    let mut load = Load::new(at);
    let tick = Duration::from_millis(100);
    let mut pace = None;
    for _ in 0..20 {
        load.busy(tick.mul_f32(0.1));
        load.send_busy(tick);
        at += tick;
        pace = Some(load.sample(at));
    }
    let pace = pace.expect("a tick");
    assert!(pace.frame_share > 1, "{}", pace.frame_share);
    assert_eq!(pace.joins, 1);
}

#[test]
fn frames_come_back_only_when_the_load_leaves_room_for_them() {
    let mut at = Instant::now();
    let mut load = Load::new(at);
    run_load(&mut load, &mut at, 30, 1.0);
    let shed = run_load(&mut load, &mut at, 10, 0.8).frame_share;
    // Busy enough that a share more would cross the limit: it stays.
    let pace = run_load(&mut load, &mut at, 100, 0.8);
    assert_eq!(pace.frame_share, shed);
    let pace = run_load(&mut load, &mut at, 2 * TAKE_BACK_AFTER.as_millis() as u32 / 100, 0.1);
    assert!(pace.frame_share < shed, "{} < {shed}", pace.frame_share);
    let pace = run_load(&mut load, &mut at, 1000, 0.1);
    assert_eq!(pace.frame_share, 1);
}
