//! The SQLite namespace through the backend-neutral service: migrations, answers, atomicity and the boundary.

use tokio::sync::mpsc::UnboundedReceiver;

use super::{Completion, Migration, Namespace, Reply, Request, Rows, Statement, Storage, Value};
use crate::test_support::TempDir;

const SCHEMA: &str = "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, count INTEGER NOT NULL);";

fn migrations(sqls: &[&str]) -> Vec<Migration> {
    sqls.iter()
        .enumerate()
        .map(|(i, sql)| Migration::new(format!("{:03}.sql", i + 1), (*sql).to_string()))
        .collect()
}

fn stmt(sql: &str, params: Vec<Value>) -> Statement {
    Statement {
        sql: sql.into(),
        params,
    }
}

struct Fixture {
    storage: Storage,
    answers: UnboundedReceiver<Completion>,
    next: u64,
    _dir: TempDir,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = TempDir::new("storage");
        let (storage, answers) = Storage::new(dir.0.clone());
        Fixture {
            storage,
            answers,
            next: 0,
            _dir: dir,
        }
    }

    fn open(&mut self, name: &str, sqls: &[&str]) -> Namespace {
        self.storage.open(name, migrations(sqls)).expect("namespace opens")
    }

    fn ask(&mut self, ns: &Namespace, request: Request) -> Reply {
        self.next += 1;
        ns.submit(self.next, request).expect("submit");
        let done = self.answers.blocking_recv().expect("an answer");
        assert_eq!(done.ticket, self.next);
        done.reply
    }

    fn query(&mut self, ns: &Namespace, sql: &str, params: Vec<Value>) -> Reply {
        self.ask(ns, Request::Query(stmt(sql, params)))
    }

    fn exec(&mut self, ns: &Namespace, sql: &str, params: Vec<Value>) -> Reply {
        self.ask(ns, Request::Exec(stmt(sql, params)))
    }

    fn count(&mut self, ns: &Namespace) -> i64 {
        match self.query(ns, "SELECT count(*) AS n FROM items", vec![]) {
            Reply::Rows(Rows { rows, .. }) => match rows[0][0] {
                Value::Int(n) => n,
                ref other => panic!("count is {other:?}"),
            },
            other => panic!("count failed: {other:?}"),
        }
    }
}

fn failed(reply: Reply) -> String {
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
    let mode = std::fs::metadata(&f._dir.0)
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
