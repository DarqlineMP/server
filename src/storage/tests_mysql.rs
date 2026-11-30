//! MySQL and MariaDB namespaces against a live server (ADR 0070): provisioning, migrations and their failures, types,
//! atomicity, the boundary between resources, a broken connection, a lost commit, the time limit and the queue across a
//! reopen. They need `DLMP_TEST_MYSQL`, the server user's connection string (`scripts/mysql-for-tests.sh` starts a
//! server): `cargo test --lib mysql -- --ignored`.

use std::net::TcpListener;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use mysql_async::prelude::Queryable;

use super::tests::{Fixture, Proxy, failed, migrations, stmt};
use super::{DatabaseConfig, Reply, Request, Rows, Storage, StorageTls, Value};

const SCHEMA: &str = "CREATE TABLE items (id BIGINT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(100) NOT NULL UNIQUE,
    count INT NOT NULL);";

fn url() -> String {
    std::env::var("DLMP_TEST_MYSQL").expect("DLMP_TEST_MYSQL names the server user's connection string")
}

/// The server user's settings, from `DLMP_TEST_MYSQL`.
pub(crate) fn test_config() -> DatabaseConfig {
    let opts = mysql_async::Opts::from_url(&url()).expect("a connection string");
    DatabaseConfig {
        host: opts.ip_or_hostname().to_string(),
        port: opts.tcp_port(),
        database: opts.db_name().expect("a database").to_string(),
        user: opts.user().expect("a user").to_string(),
        password: opts.pass().expect("a password").to_string(),
        tls: StorageTls::Off,
    }
}

/// A connection as the server user, for what a test does behind the storage's back.
pub(crate) struct Admin {
    rt: tokio::runtime::Runtime,
    conn: Option<mysql_async::Conn>,
}

impl Admin {
    pub(crate) fn run(&mut self, sql: &str) -> Result<(), mysql_async::Error> {
        let conn = self.conn.as_mut().expect("connected");
        self.rt.block_on(conn.query_drop(sql))
    }

    fn first(&mut self, sql: &str) -> Option<String> {
        let conn = self.conn.as_mut().expect("connected");
        self.rt.block_on(conn.query_first(sql)).expect("a query")
    }
}

impl Drop for Admin {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            let _ = self.rt.block_on(conn.disconnect());
        }
    }
}

pub(crate) fn admin() -> Admin {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let opts = mysql_async::OptsBuilder::from_opts(mysql_async::Opts::from_url(&url()).expect("a connection string"))
        .prefer_socket(false);
    let conn = rt
        .block_on(mysql_async::Conn::new(opts))
        .expect("the server user connects");
    Admin { rt, conn: Some(conn) }
}

/// Removes what earlier runs left of the namespaces of `resources`: their databases, users and the server's records.
pub(crate) fn forget(resources: &[&str]) {
    let config = test_config();
    let mut admin = admin();
    for resource in resources {
        let db = &config.database;
        admin
            .run(&format!(
                "DROP DATABASE IF EXISTS `{db}_{resource}`;
                 DROP USER IF EXISTS '{db}.{resource}.owner'@'%', '{db}.{resource}'@'%'"
            ))
            .expect("drop the database and users");
        for table in ["dlmp_users", "dlmp_databases", "dlmp_migrations"] {
            // Missing before the first storage of this database makes them.
            let _ = admin.run(&format!("DELETE FROM {table} WHERE resource = '{resource}'"));
        }
    }
}

fn fixture(resources: &[&str]) -> Fixture {
    forget(resources);
    let (storage, answers) = storage();
    Fixture::of(storage, answers)
}

pub(crate) fn storage() -> (Storage, tokio::sync::mpsc::UnboundedReceiver<super::Completion>) {
    Storage::mysql(test_config()).expect("the server user passes the checks")
}

#[test]
fn a_database_that_never_answers_fails_the_start_in_bounded_time() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("its address").port();
    // Accepts, then says nothing: the handshake has the connection's time limit too.
    let held = std::thread::spawn(move || listener.accept().map(|(stream, _)| stream));
    let started = Instant::now();
    let e = Storage::mysql(DatabaseConfig {
        host: "127.0.0.1".into(),
        port,
        database: "darqlinemp".into(),
        user: "darqlinemp".into(),
        password: "unused".into(),
        tls: StorageTls::Off,
    })
    .err()
    .expect("no answer fails the start");
    assert!(e.contains("no answer within 5 seconds"), "{e}");
    assert!(started.elapsed() < Duration::from_secs(8), "{:?}", started.elapsed());
    drop(held.join());
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn values_bind_by_their_kind_and_come_back_by_the_column_type() {
    let mut f = fixture(&["t_types"]);
    let ns = f.open(
        "t_types",
        &[
            "CREATE TABLE items (id BIGINT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(100) NOT NULL, small SMALLINT,
              ratio FLOAT, price DECIMAL(10, 2), made DATETIME, raw VARBINARY(10), flag BOOLEAN, big BIGINT UNSIGNED,
              kind ENUM('a', 'b'));",
        ],
    );
    let product = ns.backend();
    assert!(product == "mysql" || product == "mariadb", "{product}");
    let reply = f.exec(
        &ns,
        "INSERT INTO items (name, small, ratio, price, made, raw, flag, big, kind) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        vec![
            Value::Text("rope".into()),
            Value::Int(7),
            Value::Real(0.5),
            Value::Text("1.50".into()),
            Value::Text("2026-11-28 10:00:00".into()),
            Value::Text("ab".into()),
            Value::Bool(true),
            Value::Int(5),
            Value::Text("b".into()),
        ],
    );
    assert_eq!(reply, Reply::Changes(1));
    let reply = f.query(
        &ns,
        "SELECT id, name, small, ratio, CAST(price AS CHAR) AS price, CAST(made AS CHAR) AS made, raw, flag,
                NULL AS absent, CAST(? AS DOUBLE) AS half, big, kind
         FROM items",
        vec![Value::Int(3)],
    );
    assert_eq!(
        reply,
        Reply::Rows(Rows {
            columns: [
                "id", "name", "small", "ratio", "price", "made", "raw", "flag", "absent", "half", "big", "kind"
            ]
            .map(String::from)
            .to_vec(),
            rows: vec![vec![
                Value::Int(1),
                Value::Text("rope".into()),
                Value::Int(7),
                Value::Real(0.5),
                Value::Text("1.50".into()),
                Value::Text("2026-11-28 10:00:00".into()),
                Value::Blob(b"ab".to_vec()),
                Value::Int(1),
                Value::Null,
                Value::Real(3.0),
                Value::Int(5),
                Value::Text("b".into()),
            ]],
        })
    );
    let e = failed(f.query(&ns, "SELECT made FROM items", vec![]));
    assert!(
        e.contains("'made' has the type DATETIME") && e.contains("CAST(made AS CHAR)"),
        "{e}"
    );
    let e = failed(f.query(&ns, "SELECT price FROM items", vec![]));
    assert!(e.contains("CAST(price AS DOUBLE)"), "{e}");
    let e = failed(f.exec(&ns, "UPDATE items SET small = ?", vec![Value::Int(100_000)]));
    assert!(e.contains("Out of range value"), "{e}");
    let e = failed(f.exec(&ns, "UPDATE items SET ratio = ?", vec![Value::Real(1e100)]));
    assert!(e.contains("Out of range value"), "{e}");
    let e = failed(f.exec(&ns, "UPDATE items SET ratio = ?", vec![Value::Real(f64::NAN)]));
    assert!(e.contains("no NaN or infinity"), "{e}");
    let e = failed(f.exec(&ns, "UPDATE items SET made = ?", vec![Value::Text("not a time".into())]));
    assert!(e.contains("Incorrect datetime value"), "{e}");
    let e = failed(f.exec(&ns, "UPDATE items SET name = ?", vec![Value::Text("x".repeat(101))]));
    assert!(e.contains("Data too long"), "strict values: {e}");
    f.exec(&ns, "UPDATE items SET big = 18446744073709551615", vec![]);
    let e = failed(f.query(&ns, "SELECT big FROM items", vec![]));
    assert!(e.contains("over the largest integer"), "{e}");
    assert_eq!(f.count(&ns), 1);
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn migrations_apply_once_and_an_applied_one_cannot_change() {
    let mut f = fixture(&["t_migrate"]);
    let ns = f.open("t_migrate", &[SCHEMA]);
    f.exec(&ns, "INSERT INTO items (name, count) VALUES ('rope', 1)", vec![]);
    drop(ns);
    let index = "CREATE INDEX items_count ON items (count);";
    let ns = f.open("t_migrate", &[SCHEMA, index]);
    assert_eq!(f.count(&ns), 1, "a reopen keeps the rows");
    drop(ns);
    let e = f
        .storage
        .open(
            "t_migrate",
            migrations(&[SCHEMA, "CREATE INDEX items_count ON items (count DESC);"]),
        )
        .err()
        .expect("a changed migration is refused");
    assert!(e.contains("migration 2") && e.contains("changed"), "{e}");
    let e = f
        .storage
        .open("t_migrate", migrations(&[SCHEMA]))
        .err()
        .expect("a missing migration is refused");
    assert!(e.contains("2 migrations applied"), "{e}");
    // Even a syntax error is no proof that nothing ran, so the operator removes the record of the failed migration.
    let e = f
        .storage
        .open("t_migrate", migrations(&[SCHEMA, index, "CREATE TABLE notes (id INT"]))
        .err()
        .expect("the broken migration fails the open");
    assert!(
        e.contains("migration 3") && e.contains("syntax") && e.contains("did not finish"),
        "{e}"
    );
    admin()
        .run(&format!(
            "DELETE FROM {}.dlmp_migrations WHERE resource = 't_migrate' AND number = 3",
            test_config().database
        ))
        .expect("the operator removes the record");
    let fixed = "CREATE TABLE notes (id INT);";
    let ns = f.open("t_migrate", &[SCHEMA, index, fixed]);
    f.exec(&ns, "INSERT INTO notes VALUES (1)", vec![]);
    drop(ns);
    // A statement failing as it runs may leave changes behind, so the namespace waits for the operator.
    let half = "CREATE TABLE half (id INT); INSERT INTO nowhere VALUES (1);";
    for _ in 0..2 {
        let e = f
            .storage
            .open("t_migrate", migrations(&[SCHEMA, index, fixed, half]))
            .err()
            .expect("the half-applied migration fails the open");
        assert!(e.contains("migration 4") && e.contains("did not finish"), "{e}");
        assert!(e.contains("Repair the database"), "{e}");
    }
    let config = test_config();
    let mut admin = admin();
    admin
        .run(&format!(
            "DROP TABLE `{db}_t_migrate`.half;
             DELETE FROM {db}.dlmp_migrations WHERE resource = 't_migrate' AND number = 4",
            db = config.database
        ))
        .expect("the operator repairs the database");
    let ns = f.open("t_migrate", &[SCHEMA, index, fixed, "CREATE TABLE half (id INT);"]);
    assert_eq!(f.count(&ns), 1);
    drop(ns);
    // A table that cannot roll back a request is refused.
    let e = f
        .storage
        .open(
            "t_migrate",
            migrations(&[
                SCHEMA,
                index,
                fixed,
                "CREATE TABLE half (id INT);",
                "CREATE TABLE loose (id INT) ENGINE = MyISAM;",
            ]),
        )
        .err()
        .expect("a MyISAM table is refused");
    assert!(e.contains("'loose' uses the engine MyISAM"), "{e}");
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn a_migration_that_calls_a_procedure_or_keeps_history_is_held_to_the_rules() {
    let mut f = fixture(&["t_call", "t_dynamic", "t_versioned"]);
    // A procedure commits what it did before it failed, so its failed call waits for the operator.
    let procedure = "CREATE TABLE notes (id INT);
        CREATE PROCEDURE fill() BEGIN INSERT INTO notes VALUES (1); SIGNAL SQLSTATE '45000'; END;";
    drop(f.open("t_call", &[procedure]));
    let e = f
        .storage
        .open("t_call", migrations(&[procedure, "CALL fill();"]))
        .err()
        .expect("the failed call fails the open");
    assert!(e.contains("migration 2") && e.contains("did not finish"), "{e}");
    // A syntax error in SQL text a procedure runs is no proof that the call changed nothing.
    let dynamic = "CREATE TABLE notes (id INT);
        CREATE PROCEDURE fill() BEGIN INSERT INTO notes VALUES (1); PREPARE s FROM 'SELEC 1'; END;";
    drop(f.open("t_dynamic", &[dynamic]));
    for run in 0..2 {
        let e = f
            .storage
            .open("t_dynamic", migrations(&[dynamic, "CALL fill();"]))
            .err()
            .expect("the failed call fails the open");
        // The record of the first run stays `started`, so the second does not run the call.
        assert!(e.contains("did not finish") && (run > 0 || e.contains("syntax")), "{e}");
    }
    // A MariaDB table that keeps its history is a table too, and it must roll back.
    let ns = f.open("t_versioned", &[SCHEMA]);
    if ns.backend() == "mariadb" {
        drop(ns);
        let e = f
            .storage
            .open(
                "t_versioned",
                migrations(&[
                    SCHEMA,
                    "CREATE TABLE past (id INT) ENGINE = MyISAM WITH SYSTEM VERSIONING;",
                ]),
            )
            .err()
            .expect("a versioned MyISAM table is refused");
        assert!(e.contains("'past' uses the engine MyISAM"), "{e}");
    }
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn a_transaction_is_all_or_nothing_and_a_large_result_writes_nothing() {
    let mut f = fixture(&["t_atomic"]);
    let ns = f.open("t_atomic", &[SCHEMA]);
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
    assert!(e.starts_with("statement 2:") && e.contains("Duplicate entry"), "{e}");
    assert_eq!(
        f.count(&ns),
        2,
        "the first statement of the failed batch is rolled back"
    );
    // A changed row counts when its new values equal the old ones, as on SQLite.
    let reply = f.exec(&ns, "UPDATE items SET count = 1", vec![]);
    assert_eq!(reply, Reply::Changes(2));
    // An upsert counts 1 for a row it inserts or leaves as it was and 2 for one it updates, a REPLACE
    // 2 for a row it replaces.
    let upsert = "INSERT INTO items (name, count) VALUES ('c', 1) ON DUPLICATE KEY UPDATE count = count + ?";
    assert_eq!(f.exec(&ns, upsert, vec![Value::Int(1)]), Reply::Changes(1));
    assert_eq!(f.exec(&ns, upsert, vec![Value::Int(1)]), Reply::Changes(2));
    assert_eq!(f.exec(&ns, upsert, vec![Value::Int(0)]), Reply::Changes(1));
    let replace = "REPLACE INTO items (name, count) VALUES ('c', 1)";
    assert_eq!(f.exec(&ns, replace, vec![]), Reply::Changes(2));
    assert_eq!(
        f.exec(&ns, "DELETE FROM items WHERE name = 'c'", vec![]),
        Reply::Changes(1)
    );
    let e = failed(f.query(
        &ns,
        "WITH d AS (SELECT 0 AS i UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4
                    UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9)
         SELECT a.i FROM d a, d b, d c, d e, d g LIMIT 10001",
        vec![],
    ));
    assert!(e.contains("more than 10000 rows"), "{e}");
    let e = failed(f.query(&ns, "SELECT REPEAT('x', 2000000) AS big", vec![]));
    assert!(e.contains("over 1048576 bytes"), "{e}");
    // One row over the whole result's limit fails the connection before the row is read.
    let columns: Vec<String> = (0..17).map(|i| format!("REPEAT('x', 1000000) AS c{i}")).collect();
    let e = failed(f.query(&ns, &format!("SELECT {}", columns.join(", ")), vec![]));
    assert!(e.contains("over 16777216 bytes"), "{e}");
    assert_eq!(f.count(&ns), 2, "the next request connects again");
    let e = failed(f.exec(&ns, insert, vec![]));
    assert!(e.contains("takes 1 parameters, 0 given"), "{e}");
    // Rows come back only from a query, as on SQLite: a batch does not drop them and commit.
    let e = failed(f.exec(&ns, "SELECT 1", vec![]));
    assert!(e.contains("returns rows"), "{e}");
    let e = failed(f.ask(
        &ns,
        Request::Transaction(vec![
            stmt(insert, vec![Value::Text("s".into())]),
            stmt("SELECT 1", vec![]),
        ]),
    ));
    assert!(e.starts_with("statement 2:") && e.contains("returns rows"), "{e}");
    assert_eq!(f.count(&ns), 2);
    // A failed batch has let go of its locks when its answer comes.
    let e = failed(f.ask(
        &ns,
        Request::Transaction(vec![
            stmt("UPDATE items SET count = 5 WHERE name = 'a'", vec![]),
            stmt(insert, vec![]),
        ]),
    ));
    assert!(e.starts_with("statement 2:"), "{e}");
    admin()
        .run(&format!(
            "SET SESSION innodb_lock_wait_timeout = 1;
             UPDATE `{}_t_atomic`.items SET count = 1 WHERE name = 'a'",
            test_config().database
        ))
        .expect("the row is not locked");
    // A result refused for its size is read to its end and rolled back before its answer, so its locks are free too.
    f.exec(
        &ns,
        "INSERT INTO items (name, count)
         WITH d AS (SELECT 0 AS i UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4
                    UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8 UNION ALL SELECT 9)
         SELECT CONCAT('n', a.i, b.i, c.i, e.i, g.i), 1 FROM d a, d b, d c, d e, d g",
        vec![],
    );
    let e = failed(f.query(&ns, "SELECT id FROM items FOR UPDATE", vec![]));
    assert!(e.contains("more than 10000 rows"), "{e}");
    admin()
        .run(&format!(
            "SET SESSION innodb_lock_wait_timeout = 1;
             UPDATE `{}_t_atomic`.items SET count = 2 WHERE name = 'n99999'",
            test_config().database
        ))
        .expect("the rows are not locked");
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn a_resource_reaches_only_the_rows_of_its_own_database() {
    let config = test_config();
    let db = &config.database;
    let mut f = fixture(&["t_shop", "t_bank", "t_shop_owner"]);
    let shop = f.open("t_shop", &[SCHEMA]);
    let bank = f.open("t_bank", &["CREATE TABLE vault (gold INT);"]);
    f.exec(&shop, "INSERT INTO items (name, count) VALUES ('rope', 1)", vec![]);
    // Its name ends as the owner user of `t_shop` would if names were joined by underscores alone.
    let shop_owner = f.open("t_shop_owner", &[SCHEMA]);
    let e = failed(f.query(&shop_owner, &format!("SELECT * FROM `{db}_t_shop`.items"), vec![]));
    assert!(e.contains("denied"), "{e}");
    for (sql, refused) in [
        (format!("SELECT * FROM `{db}_t_shop`.items"), "denied"),
        (format!("SELECT name FROM {db}.dlmp_migrations"), "denied"),
        ("SELECT user FROM mysql.user".into(), "denied"),
        ("CREATE TABLE more (id INT)".into(), "not allowed: CREATE"),
        ("COMMIT".into(), "not allowed: COMMIT"),
        ("START TRANSACTION".into(), "not allowed: START"),
        ("SET autocommit = 0".into(), "not allowed: SET"),
        ("LOCK TABLES vault WRITE".into(), "not allowed: LOCK"),
        ("DO SLEEP(1)".into(), "not allowed: DO"),
        ("/*! COMMIT */ SELECT 1".into(), "executable comment"),
        ("INSERT INTO vault VALUES (1); DROP TABLE vault".into(), "syntax"),
        ("SELECT 1 INTO OUTFILE '/tmp/x'".into(), "denied"),
        ("SELECT LOAD_FILE('/etc/passwd') AS f".into(), ""),
    ] {
        let request = if sql.starts_with("SELECT") && !sql.contains("OUTFILE") {
            Request::Query(stmt(&sql, vec![]))
        } else {
            Request::Exec(stmt(&sql, vec![]))
        };
        match f.ask(&bank, request) {
            Reply::Failed(e) => assert!(e.contains(refused), "{sql}: {e}"),
            // Without the FILE privilege the file reads as NULL.
            Reply::Rows(rows) if refused.is_empty() => assert_eq!(rows.rows, vec![vec![Value::Null]], "{sql}"),
            other => panic!("{sql}: {other:?}"),
        }
    }
    let e = failed(f.ask(
        &bank,
        Request::Transaction(vec![
            stmt("INSERT INTO vault VALUES (1)", vec![]),
            stmt("COMMIT", vec![]),
        ]),
    ));
    assert!(e.starts_with("statement 2: not allowed: COMMIT"), "{e}");
    let reply = f.query(&bank, "SELECT count(*) AS n FROM vault", vec![]);
    assert_eq!(
        reply,
        Reply::Rows(Rows {
            columns: vec!["n".into()],
            rows: vec![vec![Value::Int(0)]],
        }),
        "nothing of the refused requests ran"
    );
    assert_eq!(f.count(&shop), 1);
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn a_request_past_its_time_is_stopped_and_the_connection_stays() {
    let mut f = fixture(&["t_slow"]);
    let ns = f.open("t_slow", &[SCHEMA]);
    f.exec(&ns, "INSERT INTO items (name, count) VALUES ('rope', 1)", vec![]);
    // Another session holds the row, so the request waits for its lock until the server stops it.
    let mut holder = admin();
    holder
        .run(&format!(
            "START TRANSACTION; SELECT * FROM `{}_t_slow`.items FOR UPDATE",
            test_config().database
        ))
        .expect("the row is held");
    let started = Instant::now();
    let e = failed(f.exec(&ns, "UPDATE items SET count = 2", vec![]));
    assert!(e.contains("ran over its time limit"), "{e}");
    assert!(started.elapsed() < Duration::from_secs(8), "{:?}", started.elapsed());
    holder.run("ROLLBACK").expect("the row is let go");
    // The stopped statement answered, so the connection serves the next request at once.
    let started = Instant::now();
    assert_eq!(f.count(&ns), 1);
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn a_request_past_its_time_commits_nothing_even_when_its_statement_ends_late() {
    forget(&["t_late"]);
    let upstream = test_config();
    let db = upstream.database.clone();
    let proxy = Proxy::start(&upstream.host, upstream.port);
    let (storage, answers) = Storage::mysql(DatabaseConfig {
        host: "127.0.0.1".into(),
        port: proxy.port,
        ..upstream
    })
    .expect("the server user passes the checks");
    let mut f = Fixture::of(storage, answers);
    let ns = f.open("t_late", &[SCHEMA]);
    f.exec(&ns, "INSERT INTO items (name, count) VALUES ('rope', 1)", vec![]);
    let mut holder = admin();
    holder
        .run(&format!(
            "START TRANSACTION; SELECT * FROM `{db}_t_late`.items FOR UPDATE"
        ))
        .expect("the row is held");
    // The stop takes two seconds to connect; the row is let go in between, so the first statement ends after the
    // deadline on its own.
    proxy.slow.store(true, Ordering::SeqCst);
    ns.submit(
        9,
        Request::Transaction(vec![
            stmt("UPDATE items SET count = 2", vec![]),
            stmt("INSERT INTO items (name, count) VALUES ('late', 1)", vec![]),
        ]),
    )
    .expect("submit");
    std::thread::sleep(Duration::from_secs(6));
    holder.run("ROLLBACK").expect("the row is let go");
    let done = f.answers.blocking_recv().expect("an answer");
    assert_eq!(done.ticket, 9);
    assert!(failed(done.reply).contains("ran over its time limit"));
    proxy.slow.store(false, Ordering::SeqCst);
    let reply = f.query(&ns, "SELECT name, count FROM items", vec![]);
    assert_eq!(
        reply,
        Reply::Rows(Rows {
            columns: vec!["name".into(), "count".into()],
            rows: vec![vec![Value::Text("rope".into()), Value::Int(1)]],
        }),
        "nothing of the late request committed"
    );
    drop(ns);
    drop(f);
    forget(&["t_late"]);
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn a_broken_connection_runs_its_request_again_on_a_new_one() {
    forget(&["t_break"]);
    let upstream = test_config();
    let proxy = Proxy::start(&upstream.host, upstream.port);
    let (storage, answers) = Storage::mysql(DatabaseConfig {
        host: "127.0.0.1".into(),
        port: proxy.port,
        ..upstream
    })
    .expect("the server user passes the checks");
    let mut f = Fixture::of(storage, answers);
    let ns = f.open("t_break", &[SCHEMA]);
    // The request's bytes are held, then its connection breaks: nothing reached the database, so it runs again.
    proxy.frozen.store(true, Ordering::SeqCst);
    ns.submit(
        7,
        Request::Exec(stmt("INSERT INTO items (name, count) VALUES ('once', 1)", vec![])),
    )
    .expect("submit");
    std::thread::sleep(Duration::from_millis(500));
    proxy.sever();
    proxy.frozen.store(false, Ordering::SeqCst);
    let done = f.answers.blocking_recv().expect("an answer");
    assert_eq!((done.ticket, done.reply), (7, Reply::Changes(1)));
    assert_eq!(f.count(&ns), 1, "applied once");
    // A connection that broke while idle is noticed by the next request, which runs on a new one.
    proxy.sever();
    assert_eq!(
        f.exec(&ns, "INSERT INTO items (name, count) VALUES ('after', 1)", vec![]),
        Reply::Changes(1)
    );
    // A commit whose answer is lost may have been applied, and here it was.
    proxy.lose_commit.store(true, Ordering::SeqCst);
    let e = failed(f.exec(&ns, "INSERT INTO items (name, count) VALUES ('maybe', 1)", vec![]));
    assert!(
        e.contains("during the commit") && e.contains("may have been applied"),
        "{e}"
    );
    proxy.lose_commit.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(5200));
    assert_eq!(
        f.count(&ns),
        3,
        "the commit went through; the server did not run it again"
    );
    drop(ns);
    drop(f);
    forget(&["t_break"]);
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn a_reopen_waits_for_the_writes_of_the_previous_run_and_a_drop_drains_them() {
    let mut f = fixture(&["t_order"]);
    let ns = f.open("t_order", &[SCHEMA]);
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
    let ns = f.open("t_order", &[SCHEMA]);
    for i in 0..200 {
        let done = f.answers.blocking_recv().expect("the old run's answers");
        assert_eq!(done.ticket, 1000 + i, "answers keep the order of the requests");
        assert_eq!(done.reply, Reply::Changes(1));
    }
    assert_eq!(f.count(&ns), 200);
    for i in 0..50 {
        ns.submit(
            i,
            Request::Exec(stmt(
                "INSERT INTO items (name, count) VALUES (?, 0)",
                vec![Value::Text(format!("late{i}"))],
            )),
        )
        .expect("submit");
    }
    drop(ns);
    drop(f); // waits for the queued writes
    let (mut storage, mut answers) = storage();
    let ns = storage.open("t_order", migrations(&[SCHEMA])).expect("reopen");
    ns.submit(1, Request::Query(stmt("SELECT count(*) AS n FROM items", vec![])))
        .expect("submit");
    let reply = answers.blocking_recv().expect("answer").reply;
    assert_eq!(
        reply,
        Reply::Rows(Rows {
            columns: vec!["n".into()],
            rows: vec![vec![Value::Int(250)]],
        })
    );
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn the_server_user_is_checked_and_a_user_it_did_not_make_is_not_taken_over() {
    let mut config = test_config();
    config.password = "not-the-password".into();
    let e = Storage::mysql(config).err().expect("a wrong password is refused");
    assert!(e.contains("Access denied"), "{e}");
    assert!(
        !e.contains("not-the-password"),
        "the password stays out of the error: {e}"
    );
    let mut config = test_config();
    config.database = "elsewhere".into();
    let e = Storage::mysql(config)
        .err()
        .expect("a database without its grants is refused");
    assert!(e.contains("Access denied") || e.contains("cannot grant"), "{e}");
    // A user the server did not make for the resource is not taken over.
    forget(&["t_taken"]);
    let db = test_config().database;
    admin()
        .run(&format!(
            "CREATE USER '{db}.t_taken'@'%' IDENTIFIED BY 'Someone-else-1'"
        ))
        .expect("a user of someone else");
    let (mut storage, _answers) = storage();
    let e = storage
        .open("t_taken", migrations(&[SCHEMA]))
        .err()
        .expect("a user of someone else is refused");
    assert!(e.contains("the server did not make it"), "{e}");
    forget(&["t_taken"]);
    // Nor is a database: the grants would reach every table of it.
    admin()
        .run(&format!(
            "CREATE DATABASE `{db}_t_taken`; CREATE TABLE `{db}_t_taken`.secrets (id INT)"
        ))
        .expect("a database of someone else");
    let e = storage
        .open("t_taken", migrations(&[SCHEMA]))
        .err()
        .expect("a database of someone else is refused");
    assert!(
        e.contains(&format!(
            "the database '{db}_t_taken' exists but the server did not make it"
        )),
        "{e}"
    );
    forget(&["t_taken"]);
    // One of its own that the operator dropped is made again, and the data stays.
    let (mut f, ns) = {
        let mut f = Fixture::of(storage, _answers);
        let ns = f.open("t_taken", &[SCHEMA]);
        (f, ns)
    };
    f.exec(&ns, "INSERT INTO items (name, count) VALUES ('kept', 1)", vec![]);
    drop(ns);
    let mut admin = admin();
    admin
        .run(&format!("DROP USER '{db}.t_taken'@'%'"))
        .expect("the operator drops the user");
    let ns = f.open("t_taken", &[SCHEMA]);
    assert_eq!(f.count(&ns), 1);
    assert_eq!(
        admin.first(&format!(
            "SELECT resource FROM {db}.dlmp_users WHERE name = '{db}.t_taken'"
        )),
        Some("t_taken".into())
    );
    drop(ns);
    // A lost database is not made again empty under the records of its migrations.
    admin
        .run(&format!("DROP DATABASE `{db}_t_taken`"))
        .expect("the database is lost");
    let e = f
        .storage
        .open("t_taken", migrations(&[SCHEMA]))
        .err()
        .expect("a lost database is refused");
    assert!(e.contains(&format!("the database '{db}_t_taken' is gone")), "{e}");
    admin
        .run(&format!("DELETE FROM {db}.dlmp_migrations WHERE resource = 't_taken'"))
        .expect("the operator starts it empty");
    let ns = f.open("t_taken", &[SCHEMA]);
    assert_eq!(f.count(&ns), 0);
    drop(ns);
    drop(f);
    forget(&["t_taken"]);
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn a_stalled_or_lost_database_fails_requests_in_bounded_time() {
    forget(&["t_stall"]);
    let upstream = test_config();
    let proxy = Proxy::start(&upstream.host, upstream.port);
    let (storage, answers) = Storage::mysql(DatabaseConfig {
        host: "127.0.0.1".into(),
        port: proxy.port,
        ..upstream
    })
    .expect("the server user passes the checks");
    let mut f = Fixture::of(storage, answers);
    let ns = f.open("t_stall", &[SCHEMA]);
    // A database that stops answering: the request has its time, the stop its own, and the connection goes.
    proxy.frozen.store(true, Ordering::SeqCst);
    let started = Instant::now();
    let e = failed(f.exec(&ns, "INSERT INTO items (name, count) VALUES ('held', 1)", vec![]));
    assert!(e.contains("ran over its time limit"), "{e}");
    assert!(started.elapsed() < Duration::from_secs(15), "{:?}", started.elapsed());
    // The queue behind it fails at once instead of waiting out a deadline each.
    let attempts = proxy.accepted.load(Ordering::SeqCst);
    let started = Instant::now();
    let e = failed(f.exec(&ns, "INSERT INTO items (name, count) VALUES ('queued', 1)", vec![]));
    assert!(e.contains("did not answer the previous request in time"), "{e}");
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    assert_eq!(proxy.accepted.load(Ordering::SeqCst), attempts, "no attempt in between");
    proxy.frozen.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(5200));
    assert_eq!(
        f.count(&ns),
        0,
        "a new connection answers; the held insert never committed"
    );
    // A database that went away: one failed attempt, then the queue fails at once until the next attempt is due.
    proxy.cut();
    let e = failed(f.exec(&ns, "INSERT INTO items (name, count) VALUES ('lost', 1)", vec![]));
    assert!(e.contains("unreachable"), "{e}");
    let attempts = proxy.accepted.load(Ordering::SeqCst);
    let started = Instant::now();
    let e = failed(f.exec(&ns, "INSERT INTO items (name, count) VALUES ('lost', 2)", vec![]));
    assert!(e.contains("unreachable"), "{e}");
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    assert_eq!(proxy.accepted.load(Ordering::SeqCst), attempts, "no attempt in between");
    proxy.cut.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_secs(6));
    assert_eq!(f.count(&ns), 0, "the next attempt connects");
    drop(ns);
    drop(f);
    forget(&["t_stall"]);
}
