//! The SQLite namespace through the backend-neutral service: migrations, answers, atomicity and the boundary.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc::UnboundedReceiver;

use super::{Completion, Migration, Namespace, Reply, Request, Rows, Statement, Storage, Value};
use crate::test_support::TempDir;

const SCHEMA: &str = "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, count INTEGER NOT NULL);";

pub(super) fn migrations(sqls: &[&str]) -> Vec<Migration> {
    sqls.iter()
        .enumerate()
        .map(|(i, sql)| Migration::new(format!("{:03}.sql", i + 1), (*sql).to_string()))
        .collect()
}

pub(super) fn stmt(sql: &str, params: Vec<Value>) -> Statement {
    Statement {
        sql: sql.into(),
        params,
    }
}

/// A storage and its answers, asked one request at a time.
pub(super) struct Fixture {
    pub(super) storage: Storage,
    pub(super) answers: UnboundedReceiver<Completion>,
    next: u64,
    // Kept so the directory outlives the storage.
    _dir: Option<TempDir>,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = TempDir::new("storage");
        let (storage, answers) = Storage::new(dir.0.clone());
        Fixture {
            _dir: Some(dir),
            ..Fixture::of(storage, answers)
        }
    }

    pub(super) fn of(storage: Storage, answers: UnboundedReceiver<Completion>) -> Fixture {
        Fixture {
            storage,
            answers,
            next: 0,
            _dir: None,
        }
    }

    pub(super) fn open(&mut self, name: &str, sqls: &[&str]) -> Namespace {
        self.storage.open(name, migrations(sqls)).expect("namespace opens")
    }

    pub(super) fn ask(&mut self, ns: &Namespace, request: Request) -> Reply {
        self.next += 1;
        ns.submit(self.next, request).expect("submit");
        let done = self.answers.blocking_recv().expect("an answer");
        assert_eq!(done.ticket, self.next);
        done.reply
    }

    pub(super) fn query(&mut self, ns: &Namespace, sql: &str, params: Vec<Value>) -> Reply {
        self.ask(ns, Request::Query(stmt(sql, params)))
    }

    pub(super) fn exec(&mut self, ns: &Namespace, sql: &str, params: Vec<Value>) -> Reply {
        self.ask(ns, Request::Exec(stmt(sql, params)))
    }

    pub(super) fn count(&mut self, ns: &Namespace) -> i64 {
        match self.query(ns, "SELECT count(*) AS n FROM items", vec![]) {
            Reply::Rows(Rows { rows, .. }) => match rows[0][0] {
                Value::Int(n) => n,
                ref other => panic!("count is {other:?}"),
            },
            other => panic!("count failed: {other:?}"),
        }
    }
}

/// A TCP proxy to a database server for the tests of the network backends. It can hold the bytes it carries, as a
/// database that stalls; cut every connection and refuse new ones, as a database that went away; sever the connections
/// it carries and take new ones, as a network that dropped them; pass a `COMMIT` on and lose its answer; or take two
/// seconds to open each new connection, as a slow network.
pub(super) struct Proxy {
    pub(super) port: u16,
    pub(super) frozen: Arc<AtomicBool>,
    pub(super) cut: Arc<AtomicBool>,
    pub(super) lose_commit: Arc<AtomicBool>,
    pub(super) slow: Arc<AtomicBool>,
    pub(super) accepted: Arc<AtomicUsize>,
    open: Arc<Mutex<Vec<TcpStream>>>,
}

impl Proxy {
    pub(super) fn start(upstream_host: &str, upstream_port: u16) -> Proxy {
        let upstream = (upstream_host.to_string(), upstream_port);
        let listener = TcpListener::bind("127.0.0.1:0").expect("a proxy port");
        let proxy = Proxy {
            port: listener.local_addr().expect("its address").port(),
            frozen: Arc::default(),
            cut: Arc::default(),
            lose_commit: Arc::default(),
            slow: Arc::default(),
            accepted: Arc::default(),
            open: Arc::default(),
        };
        let (frozen, cut, lose_commit, slow, accepted, open) = (
            proxy.frozen.clone(),
            proxy.cut.clone(),
            proxy.lose_commit.clone(),
            proxy.slow.clone(),
            proxy.accepted.clone(),
            proxy.open.clone(),
        );
        std::thread::spawn(move || {
            for client in listener.incoming() {
                let Ok(client) = client else { continue };
                accepted.fetch_add(1, Ordering::SeqCst);
                if cut.load(Ordering::SeqCst) {
                    continue;
                }
                if slow.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_secs(2));
                }
                let Ok(server) = TcpStream::connect((upstream.0.as_str(), upstream.1)) else {
                    continue;
                };
                let mut open = open.lock().unwrap_or_else(|e| e.into_inner());
                for stream in [&client, &server] {
                    open.push(stream.try_clone().expect("a clone"));
                }
                let to_server = Pump {
                    frozen: frozen.clone(),
                    lose_commit: Some(lose_commit.clone()),
                };
                let to_client = Pump {
                    frozen: frozen.clone(),
                    lose_commit: None,
                };
                let (c, s) = (
                    client.try_clone().expect("a clone"),
                    server.try_clone().expect("a clone"),
                );
                std::thread::spawn(move || to_server.run(c, s));
                std::thread::spawn(move || to_client.run(server, client));
            }
        });
        proxy
    }

    pub(super) fn cut(&self) {
        self.cut.store(true, Ordering::SeqCst);
        self.sever();
    }

    pub(super) fn sever(&self) {
        for stream in self.open.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// One direction of a proxied connection.
struct Pump {
    frozen: Arc<AtomicBool>,
    /// Toward the server only: when set, a `COMMIT` goes on and the connection ends before its answer comes back.
    lose_commit: Option<Arc<AtomicBool>>,
}

impl Pump {
    fn run(self, mut from: TcpStream, mut to: TcpStream) {
        let mut buf = [0u8; 16 * 1024];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            let commit = buf[..n].windows(6).any(|w| w == b"COMMIT");
            if commit
                && self
                    .lose_commit
                    .as_ref()
                    .is_some_and(|lose| lose.load(Ordering::SeqCst))
            {
                // Holds the answer back, lets the database commit, then ends both sides.
                self.frozen.store(true, Ordering::SeqCst);
                let _ = to.write_all(&buf[..n]);
                std::thread::sleep(Duration::from_millis(300));
                let _ = from.shutdown(Shutdown::Both);
                let _ = to.shutdown(Shutdown::Both);
                self.frozen.store(false, Ordering::SeqCst);
                return;
            }
            while self.frozen.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            if to.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = to.shutdown(Shutdown::Both);
    }
}

pub(super) fn failed(reply: Reply) -> String {
    match reply {
        Reply::Failed(e) => e,
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn only_the_server_user_opens_a_new_storage_directory() {
    use std::os::unix::fs::PermissionsExt;
    let mut f = Fixture::new();
    f.open("shop", &[SCHEMA]);
    let mode = std::fs::metadata(&f._dir.as_ref().expect("a directory").0)
        .expect("the directory")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn rows_come_back_by_column_and_type() {
    let mut f = Fixture::new();
    let ns = f.open("shop", &[SCHEMA]);
    let reply = f.exec(
        &ns,
        "INSERT INTO items (name, count) VALUES (?, ?)",
        vec![Value::Text("rope".into()), Value::Int(3)],
    );
    assert_eq!(reply, Reply::Changes(1));
    let reply = f.query(
        &ns,
        "SELECT id, name, count * 1.5 AS half, NULL AS absent, ? AS flag FROM items",
        vec![Value::Bool(true)],
    );
    assert_eq!(
        reply,
        Reply::Rows(Rows {
            columns: vec![
                "id".into(),
                "name".into(),
                "half".into(),
                "absent".into(),
                "flag".into()
            ],
            rows: vec![vec![
                Value::Int(1),
                Value::Text("rope".into()),
                Value::Real(4.5),
                Value::Null,
                Value::Int(1)
            ]],
        })
    );
}

#[test]
fn a_restart_keeps_the_rows_and_applies_only_the_new_migration() {
    let mut f = Fixture::new();
    let ns = f.open("shop", &[SCHEMA]);
    f.exec(&ns, "INSERT INTO items (name, count) VALUES ('rope', 1)", vec![]);
    drop(ns);
    let ns = f.open(
        "shop",
        &[SCHEMA, "ALTER TABLE items ADD COLUMN price INTEGER NOT NULL DEFAULT 5;"],
    );
    let reply = f.query(&ns, "SELECT name, price FROM items", vec![]);
    assert_eq!(
        reply,
        Reply::Rows(Rows {
            columns: vec!["name".into(), "price".into()],
            rows: vec![vec![Value::Text("rope".into()), Value::Int(5)]],
        })
    );
}

#[test]
fn a_changed_or_missing_applied_migration_stops_the_open() {
    let mut f = Fixture::new();
    drop(f.open("shop", &[SCHEMA, "CREATE INDEX items_count ON items (count);"]));
    let changed = f
        .storage
        .open(
            "shop",
            migrations(&[SCHEMA, "CREATE INDEX items_count ON items (count DESC);"]),
        )
        .err()
        .expect("a changed migration is refused");
    assert!(
        changed.contains("migration 2") && changed.contains("changed"),
        "{changed}"
    );
    let missing = f
        .storage
        .open("shop", migrations(&[SCHEMA]))
        .err()
        .expect("a missing migration is refused");
    assert!(missing.contains("2 migrations applied"), "{missing}");
    let mut renamed = migrations(&[SCHEMA, "CREATE INDEX items_count ON items (count);"]);
    renamed[1].name = "002_index.sql".into();
    let e = f
        .storage
        .open("shop", renamed)
        .err()
        .expect("a renamed migration is refused");
    assert!(e.contains("migration 2") && e.contains("renamed"), "{e}");
}

#[test]
fn line_endings_do_not_change_an_applied_migration() {
    const INDEX: &str = "CREATE INDEX items_count\nON items (count);\n";
    let crlf = INDEX.replace('\n', "\r\n");
    let mut f = Fixture::new();
    drop(f.open("lf_first", &[SCHEMA, INDEX]));
    drop(f.open("lf_first", &[SCHEMA, &crlf]));
    drop(f.open("crlf_first", &[SCHEMA, &crlf]));
    drop(f.open("crlf_first", &[SCHEMA, INDEX]));
    // Records made before the normalization hold the hash of the file as read, mixed line endings included.
    let mixed = "CREATE INDEX a ON items (count);\r\nCREATE INDEX b ON items (name);\n";
    let earlier = [crlf.as_str(), mixed].map(|sql| (String::from("001.sql"), super::hex_sha256(sql)));
    for (record, sql) in earlier.iter().zip([INDEX, mixed]) {
        assert_eq!(
            super::unapplied(
                std::slice::from_ref(record),
                &[Migration::new("001.sql".into(), sql.into())]
            ),
            Ok(1)
        );
    }
}

#[test]
fn a_failed_migration_leaves_nothing_behind() {
    let mut f = Fixture::new();
    let broken = "CREATE TABLE half (id INTEGER); INSERT INTO nowhere VALUES (1);";
    let e = f
        .storage
        .open("shop", migrations(&[SCHEMA, broken]))
        .err()
        .expect("the broken migration fails the open");
    assert!(e.contains("migration 2"), "{e}");
    // The first one committed on its own; the half of the second did not.
    let ns = f.open("shop", &[SCHEMA]);
    assert_eq!(f.count(&ns), 0);
    let e = failed(f.query(&ns, "SELECT * FROM half", vec![]));
    assert!(e.contains("no such table"), "{e}");
}

#[test]
fn a_transaction_is_all_or_nothing() {
    let mut f = Fixture::new();
    let ns = f.open("shop", &[SCHEMA]);
    let insert = "INSERT INTO items (name, count) VALUES (?, 1)";
    let reply = f.ask(
        &ns,
        Request::Transaction(vec![
            stmt(insert, vec![Value::Text("a".into())]),
            stmt(insert, vec![Value::Text("b".into())]),
        ]),
    );
    assert_eq!(reply, Reply::Committed);
    let e = failed(f.ask(
        &ns,
        Request::Transaction(vec![
            stmt(insert, vec![Value::Text("c".into())]),
            stmt(insert, vec![Value::Text("a".into())]),
        ]),
    ));
    assert!(e.starts_with("statement 2:") && e.contains("UNIQUE"), "{e}");
    assert_eq!(
        f.count(&ns),
        2,
        "the first statement of the failed batch is rolled back"
    );
}

#[test]
fn a_resource_statement_stays_inside_its_rows() {
    let mut f = Fixture::new();
    let ns = f.open("shop", &[SCHEMA]);
    for (sql, refused) in [
        ("ATTACH DATABASE 'other.sqlite3' AS other", "ATTACH"),
        ("PRAGMA journal_mode = DELETE", "PRAGMA"),
        ("PRAGMA writable_schema = ON", "PRAGMA"),
        ("BEGIN", "transaction control"),
        ("SAVEPOINT s", "transaction control"),
        ("CREATE TABLE more (id INTEGER)", "schema change"),
        ("CREATE TEMP TABLE scratch (id INTEGER)", "this statement"),
        ("DROP TABLE items", "schema change"),
        ("SELECT * FROM _dlmp_migrations", "_dlmp_migrations"),
        ("DELETE FROM _DLMP_migrations", "_dlmp_migrations"),
        ("SELECT load_extension('x')", "load_extension"),
    ] {
        let e = failed(f.exec(&ns, sql, vec![]));
        assert!(e.contains("not allowed") && e.contains(refused), "{sql}: {e}");
    }
    let e = failed(f.exec(&ns, "VACUUM INTO 'copy.sqlite3'", vec![]));
    assert!(!e.is_empty());
    let e = failed(f.exec(&ns, "INSERT INTO items (name, count) VALUES ('a', 1); SELECT 1", vec![]));
    assert!(e.contains("Multiple statements"), "{e}");
    assert_eq!(f.count(&ns), 0, "nothing of the two-statement text ran");
}

#[test]
fn a_migration_may_change_the_schema_but_not_the_server_tables() {
    let mut f = Fixture::new();
    for (sql, refused) in [
        ("DROP TABLE _dlmp_migrations;", "_dlmp_migrations"),
        ("PRAGMA foreign_keys = OFF;", "PRAGMA"),
        ("BEGIN; CREATE TABLE x (id INTEGER); COMMIT;", "transaction control"),
    ] {
        let e = f.storage.open("guarded", migrations(&[sql])).err().expect("refused");
        assert!(e.contains(refused), "{sql}: {e}");
    }
}

#[test]
fn namespaces_do_not_see_each_other() {
    let mut f = Fixture::new();
    let shop = f.open("shop", &[SCHEMA]);
    let bank = f.open("bank", &["CREATE TABLE vault (gold INTEGER);"]);
    f.exec(&shop, "INSERT INTO items (name, count) VALUES ('rope', 1)", vec![]);
    let e = failed(f.query(&bank, "SELECT * FROM items", vec![]));
    assert!(e.contains("no such table"), "{e}");
    let e = failed(f.query(&bank, "SELECT * FROM shop.items", vec![]));
    assert!(e.contains("no such table"), "{e}");
}

#[test]
fn a_reopen_waits_for_the_writes_of_the_previous_run() {
    let mut f = Fixture::new();
    let ns = f.open("shop", &[SCHEMA]);
    for i in 0..200 {
        ns.submit(
            1000 + i,
            Request::Exec(stmt(
                "INSERT INTO items (name, count) VALUES (?, ?)",
                vec![Value::Text(format!("item{i}")), Value::Int(i as i64)],
            )),
        )
        .expect("submit");
    }
    drop(ns);
    let ns = f.open("shop", &[SCHEMA]);
    for i in 0..200 {
        let done = f.answers.blocking_recv().expect("the old run's answers");
        assert_eq!(done.ticket, 1000 + i, "answers keep the order of the requests");
    }
    assert_eq!(f.count(&ns), 200);
}

#[test]
fn a_dropped_storage_finishes_the_queued_writes() {
    let dir = TempDir::new("storage-drop");
    {
        let (mut storage, _answers) = Storage::new(dir.0.clone());
        let ns = storage.open("shop", migrations(&[SCHEMA])).expect("open");
        for i in 0..50 {
            ns.submit(
                i,
                Request::Exec(stmt(
                    "INSERT INTO items (name, count) VALUES (?, 0)",
                    vec![Value::Text(format!("item{i}"))],
                )),
            )
            .expect("submit");
        }
    }
    let (mut storage, mut answers) = Storage::new(dir.0.clone());
    let ns = storage.open("shop", migrations(&[SCHEMA])).expect("reopen");
    ns.submit(1, Request::Query(stmt("SELECT count(*) FROM items", vec![])))
        .expect("submit");
    let reply = answers.blocking_recv().expect("answer").reply;
    assert_eq!(
        reply,
        Reply::Rows(Rows {
            columns: vec!["count(*)".into()],
            rows: vec![vec![Value::Int(50)]],
        })
    );
}

#[test]
fn the_limits_refuse_instead_of_running_away() {
    let mut f = Fixture::new();
    let ns = f.open("shop", &[SCHEMA]);
    let e = failed(f.exec(
        &ns,
        "INSERT INTO items (name, count) VALUES (?, ?)",
        vec![Value::Int(1)],
    ));
    assert!(e.contains("takes 2 parameters, 1 given"), "{e}");
    let rows = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n LIMIT 10001) SELECT x FROM n";
    let e = failed(f.query(&ns, rows, vec![]));
    assert!(e.contains("more than 10000 rows"), "{e}");
    let e = failed(f.query(&ns, "SELECT zeroblob(2000000)", vec![]));
    assert!(e.contains("too big"), "{e}");
    let forever = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT count(*) FROM n";
    let e = failed(f.query(&ns, forever, vec![]));
    assert!(e.contains("time limit"), "{e}");
    // The namespace still answers after each refusal.
    assert_eq!(f.count(&ns), 0);
}
