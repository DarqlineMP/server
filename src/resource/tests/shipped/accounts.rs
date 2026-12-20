//! The shipped `accounts` resource as the auth resource: the device credential is the account, across reconnects and a
//! restart of the server.

use std::path::Path;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedReceiver;

use super::super::super::StartSpec;
use super::super::ResourceId;
use super::super::auth_runtime::{credential_hello, hello, hello_packet, kick_reason, secret_of};
use super::super::storage_runtime::{settle, with_mysql, with_postgres, with_storage};
use super::{host_addr, start_shipped};
use crate::event_dispatch;
use crate::protocol::Outbound;
use crate::sdk::PlayerId;
use crate::session::Send;
use crate::storage::Completion;
use crate::test_support::{Harness, TempDir};

struct Server {
    h: Harness,
    answers: UnboundedReceiver<Completion>,
    accounts: ResourceId,
}

// A server whose auth resource is `accounts`, storing in `dir`.
fn server(dir: &Path) -> Server {
    let (h, answers) = with_storage(dir);
    serving(h, answers)
}

// A server whose auth resource is `accounts`, storing in the PostgreSQL server of `DLMP_TEST_POSTGRES`; a fresh one
// starts from an empty namespace, a restart keeps what the last one stored.
fn postgres_server(fresh: bool) -> Server {
    let (h, answers) = with_postgres(if fresh { &["accounts"] } else { &[] });
    serving(h, answers)
}

// The same on the MySQL or MariaDB server of `DLMP_TEST_MYSQL`.
fn mysql_server(fresh: bool) -> Server {
    let (h, answers) = with_mysql(if fresh { &["accounts"] } else { &[] });
    serving(h, answers)
}

fn serving(mut h: Harness, answers: UnboundedReceiver<Completion>) -> Server {
    h.session.set_auth(Some(Duration::from_secs(120)));
    h.host.set_auth_resource(Some("accounts".into()));
    let accounts = start_shipped(&mut h, "accounts");
    Server { h, answers, accounts }
}

impl Server {
    // A device `seed` signs in as `name` from peer `n`; the sends of the hello and of the storage answer.
    fn sign_in(&mut self, n: u8, name: &str, seed: u8) -> Vec<Send> {
        let a = host_addr(n);
        let packet = credential_hello(&self.h.session, a, name, seed, [n; 32]);
        let mut sends = hello_packet(&mut self.h, a, packet);
        sends.extend(settle(&mut self.h, &mut self.answers));
        sends
    }

    fn account_id(&self, player: u32) -> Option<i64> {
        self.h
            .host
            .vm_of(self.accounts)
            .expect("accounts runs")
            .load(format!("return account_id({player})"))
            .eval()
            .expect("account_id")
    }

    // The account key player `player` was accepted with.
    fn key(&mut self, player: u32) -> String {
        let key = self.h.session.api().player_account(PlayerId(player)).expect("a player");
        let key = key.expect("an account key");
        assert!(
            key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()),
            "a random token: {key}"
        );
        key
    }

    fn leave(&mut self, n: u8, sends: &[Send]) {
        secret_of(sends);
        super::super::auth_runtime::closed(&mut self.h, host_addr(n));
    }
}

// A gameplay resource keyed by account: it logs the account of each player it hears of, and the events of `accounts`.
fn consumer(s: &mut Server) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let probe_log = log.clone();
    let script = r#"
        local accounts = dlmp.import("accounts")
        dlmp.add_event_handler("player_connect", dlmp.root, function(p)
            probe(p:name() .. " " .. tostring(accounts.account_id(p:id())))
        end)
        dlmp.add_event_handler("player_disconnect", dlmp.root, function(p) probe("disconnect " .. p:id()) end)
        dlmp.add_event_handler("accounts:login", dlmp.root, function(id, account)
            probe("login " .. id .. " " .. account)
        end)
        dlmp.add_event_handler("accounts:logout", dlmp.root, function(id, account)
            probe("logout " .. id .. " " .. account .. " " .. tostring(accounts.account_id(id)))
        end)
    "#;
    let spec = StartSpec {
        dependencies: vec!["accounts".into()],
        ..StartSpec::default()
    };
    s.h.run_in_dispatch(|h| {
        h.start_resource_with("gangs", vec![("server.lua".into(), script.into())], spec, |lua| {
            let l = probe_log.clone();
            let probe = lua
                .create_function(move |_, t: String| {
                    l.borrow_mut().push(t);
                    Ok(())
                })
                .expect("probe");
            lua.globals().set("probe", probe).expect("set probe");
        })
    })
    .0
    .expect("the consumer starts");
    log
}

fn accepted(sends: &[Send]) -> bool {
    sends.iter().any(|s| matches!(s.packet, Outbound::AuthAccepted { .. }))
}

#[test]
fn a_device_gets_its_account_back_after_a_restart_and_another_device_its_own() {
    let dir = TempDir::new("accounts");
    devices_keep_their_accounts(&|_| server(&dir.0));
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn on_postgres_a_device_gets_its_account_back_after_a_restart_and_another_device_its_own() {
    let _one = ONE_POSTGRES_ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    devices_keep_their_accounts(&postgres_server);
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn on_mysql_a_device_gets_its_account_back_after_a_restart_and_another_device_its_own() {
    let _one = ONE_MYSQL_ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    devices_keep_their_accounts(&mysql_server);
}

// The tests of each database server share the `accounts` namespace of the test server.
static ONE_POSTGRES_ACCOUNTS: std::sync::Mutex<()> = std::sync::Mutex::new(());
static ONE_MYSQL_ACCOUNTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

// `start(true)` starts a server on empty storage, `start(false)` restarts it on what the last one stored.
fn devices_keep_their_accounts(start: &dyn Fn(bool) -> Server) {
    let neo_key = {
        let mut s = start(true);
        let gangs = consumer(&mut s);
        let neo = s.sign_in(1, "neo", 1);
        assert!(accepted(&neo), "the storage answer accepts the device");
        assert!(s.h.session.api().player(PlayerId(0)).is_some());
        assert_eq!(s.account_id(0), Some(1));
        let neo_key = s.key(0);
        let trinity = s.sign_in(2, "trinity", 2);
        assert!(accepted(&trinity));
        assert_eq!(s.account_id(1), Some(2), "another device, another account");
        assert_ne!(s.key(1), neo_key, "and another key");
        assert_eq!(
            std::mem::take(&mut *gangs.borrow_mut()),
            ["neo 1", "login 0 1", "trinity 2", "login 1 2"],
            "player_connect already sees the account, and the login follows it"
        );
        s.leave(1, &neo);
        assert_eq!(s.account_id(0), None, "a departed player has no account");
        assert_eq!(
            std::mem::take(&mut *gangs.borrow_mut()),
            ["logout 0 1 nil", "disconnect 0"],
            "the logout comes before the disconnect, after accounts forgot the account"
        );
        let accounts = s.accounts;
        s.h.run_in_dispatch(|h| h.stop_resource(accounts))
            .0
            .expect("accounts stops");
        assert_eq!(
            *gangs.borrow(),
            ["logout 1 2 nil"],
            "the stop logs out the players still signed in, after accounts forgot their accounts"
        );
        neo_key
    };
    let mut s = start(false);
    let back = s.sign_in(3, "neo-renamed", 1);
    assert!(accepted(&back));
    assert_eq!(
        s.account_id(0),
        Some(1),
        "the same device is the same account, whatever its nick"
    );
    assert_eq!(s.key(0), neo_key, "with the same key");
    assert!(accepted(&s.sign_in(4, "morpheus", 3)));
    assert_eq!(s.account_id(1), Some(3), "a sign-in of a known device spends no id");
}

#[test]
fn an_account_from_before_keys_gets_a_random_key_of_its_own() {
    let dir = TempDir::new("accounts-keys");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources").join("accounts");
    let read = |file: &str| std::fs::read_to_string(root.join(file)).expect("shipped file");
    {
        let (mut h, _answers) = with_storage(&dir.0);
        let spec = StartSpec {
            storage: Some(vec![crate::storage::Migration::new(
                "migrations/sqlite/001_accounts.sql".into(),
                read("migrations/sqlite/001_accounts.sql"),
            )]),
            ..StartSpec::default()
        };
        h.run_in_dispatch(|h| h.start_resource_with("accounts", vec![("s.lua".into(), String::new())], spec, |_| {}))
            .0
            .expect("the old schema");
    }
    let db = dir.0.join("accounts.sqlite3");
    let conn = rusqlite::Connection::open(&db).expect("open");
    conn.execute_batch("INSERT INTO accounts (credential, name) VALUES ('a', 'old'), ('b', 'older')")
        .expect("old accounts");
    drop(conn);
    drop(server(&dir.0));
    let conn = rusqlite::Connection::open(&db).expect("open");
    let keys: Vec<String> = conn
        .prepare("SELECT account_key FROM accounts ORDER BY id")
        .expect("prepare")
        .query_map([], |row| row.get(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("keys");
    assert_eq!(keys.len(), 2);
    assert!(
        keys.iter()
            .all(|k| k.len() == 32 && k.bytes().all(|b| b.is_ascii_hexdigit())),
        "{keys:?}"
    );
    assert_ne!(keys[0], keys[1]);
}

#[test]
fn two_first_sign_ins_of_one_device_share_one_account() {
    let dir = TempDir::new("accounts-race");
    first_sign_ins_race(server(&dir.0));
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn on_postgres_two_first_sign_ins_of_one_device_share_one_account() {
    let _one = ONE_POSTGRES_ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    first_sign_ins_race(postgres_server(true));
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn on_mysql_two_first_sign_ins_of_one_device_share_one_account() {
    let _one = ONE_MYSQL_ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    first_sign_ins_race(mysql_server(true));
}

fn first_sign_ins_race(mut s: Server) {
    let mut sends = Vec::new();
    for (n, name) in [(1, "neo"), (2, "neo-2")] {
        let a = host_addr(n);
        let packet = credential_hello(&s.h.session, a, name, 1, [n; 32]);
        sends.extend(hello_packet(&mut s.h, a, packet));
    }
    // Both lookups answer in one batch, as the server loop collects them, before either callback asks to create.
    let mut batch = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while batch.len() < 2 {
        assert!(std::time::Instant::now() < deadline, "the storage never answered");
        match s.answers.try_recv() {
            Ok(done) => batch.push(done),
            Err(_) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    sends.extend(event_dispatch::after_storage(&mut s.h.session, &mut s.h.host, batch));
    sends.extend(settle(&mut s.h, &mut s.answers));
    let accepts = sends
        .iter()
        .filter(|send| matches!(send.packet, Outbound::AuthAccepted { .. }))
        .count();
    assert_eq!(accepts, 2, "neither sign-in is turned away");
    assert_eq!((s.account_id(0), s.account_id(1)), (Some(1), Some(1)));
    assert!(accepted(&s.sign_in(3, "trinity", 2)));
    assert_eq!(s.account_id(2), Some(2), "the race spent no id");
}

#[test]
fn a_connection_without_a_credential_is_turned_away() {
    let dir = TempDir::new("accounts-guest");
    let mut s = server(&dir.0);
    let a = host_addr(1);
    let sends = hello(&mut s.h, a, "nolauncher");
    assert_eq!(
        kick_reason(&sends, a).as_deref(),
        Some("Join through the DarqlineMP launcher to keep a profile here.")
    );
    assert!(s.h.session.api().players().is_empty());
    assert_eq!(s.h.host.storage_pending(), 0, "nothing was asked of the storage");
}

#[test]
fn a_sign_in_that_leaves_while_the_storage_answers_is_dropped_and_its_write_still_lands() {
    let dir = TempDir::new("accounts-leave");
    let mut s = server(&dir.0);
    let first = s.sign_in(1, "neo", 1);
    s.leave(1, &first);
    let a = host_addr(2);
    let packet = credential_hello(&s.h.session, a, "neo", 1, [2; 32]);
    secret_of(&hello_packet(&mut s.h, a, packet));
    super::super::auth_runtime::closed(&mut s.h, a);
    assert_eq!(s.h.host.tasks_waiting(), 0, "the sign-in went with its connection");
    settle(&mut s.h, &mut s.answers);
    assert!(s.h.session.api().players().is_empty());
    let db = rusqlite::Connection::open(dir.0.join("accounts.sqlite3")).expect("open");
    let (id, sign_ins): (i64, i64) = db
        .query_row("SELECT id, sign_ins FROM accounts", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("one account");
    assert_eq!((id, sign_ins), (1, 2), "the queued update of the dropped sign-in ran");
}

#[test]
fn a_storage_failure_turns_the_sign_in_away() {
    let dir = TempDir::new("accounts-failure");
    let (mut h, _answers) = with_storage(&dir.0);
    h.session.set_auth(Some(Duration::from_secs(120)));
    h.host.set_auth_resource(Some("accounts".into()));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources").join("accounts");
    let read = |file: &str| std::fs::read_to_string(root.join(file)).expect("shipped file");
    let spec = StartSpec {
        exports: vec!["account_id".into()],
        storage: Some(vec![crate::storage::Migration::new(
            "migrations/sqlite/001_accounts.sql".into(),
            read("migrations/sqlite/001_accounts.sql"),
        )]),
        ..StartSpec::default()
    };
    h.run_in_dispatch(|h| {
        h.start_resource_with(
            "accounts",
            vec![("server.lua".into(), read("server.lua"))],
            spec,
            |lua| {
                lua.load(r#"dlmp.db.query_await = function() return nil, "disk full" end"#)
                    .exec()
                    .expect("failing storage");
            },
        )
    })
    .0
    .expect("accounts starts");
    let a = host_addr(1);
    let packet = credential_hello(&h.session, a, "neo", 1, [1; 32]);
    let sends = hello_packet(&mut h, a, packet);
    assert_eq!(
        kick_reason(&sends, a).as_deref(),
        Some("Sign-in failed, try again later.")
    );
    assert!(h.session.api().players().is_empty());
}
