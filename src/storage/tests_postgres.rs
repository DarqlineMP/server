//! PostgreSQL namespaces against a live server (ADR 0069): provisioning, migrations, types, atomicity, the boundary
//! between resources, a broken connection, the time limit and the queue across a reopen. They need
//! `DLMP_TEST_POSTGRES`, the server role's connection string (`scripts/postgres-for-tests.sh` starts a server):
//! `cargo test --lib postgres -- --ignored`.

use std::net::TcpListener;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::tests::{Fixture, Proxy, failed, migrations, stmt};
use super::{DatabaseConfig, Reply, Request, Rows, Storage, StorageTls, Value};

const SCHEMA: &str =
    "CREATE TABLE items (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, name text NOT NULL UNIQUE,
    count integer NOT NULL);";

fn url() -> String {
    std::env::var("DLMP_TEST_POSTGRES").expect("DLMP_TEST_POSTGRES names the server role's connection string")
}

/// The server role's settings, from `DLMP_TEST_POSTGRES`.
pub(crate) fn test_config() -> DatabaseConfig {
    let parsed: tokio_postgres::Config = url().parse().expect("a connection string");
    let host = match &parsed.get_hosts()[0] {
        tokio_postgres::config::Host::Tcp(host) => host.clone(),
        #[allow(unreachable_patterns)]
        _ => panic!("a TCP host"),
    };
    DatabaseConfig {
        host,
        port: parsed.get_ports().first().copied().unwrap_or(5432),
        database: parsed.get_dbname().expect("a database").to_string(),
        user: parsed.get_user().expect("a user").to_string(),
        password: String::from_utf8(parsed.get_password().expect("a password").to_vec()).expect("UTF-8"),
        tls: StorageTls::Off,
    }
}

/// A connection as the server role, for what a test does behind the storage's back.
pub(crate) struct Admin {
    rt: tokio::runtime::Runtime,
    client: tokio_postgres::Client,
}

impl Admin {
    pub(crate) fn batch_execute(&self, sql: &str) -> Result<(), tokio_postgres::Error> {
        self.rt.block_on(self.client.batch_execute(sql))
    }

    fn role_exists(&self, role: &str) -> bool {
        self.rt
            .block_on(
                self.client
                    .query_opt("SELECT 1 FROM pg_roles WHERE rolname = $1", &[&role]),
            )
            .expect("look the role up")
            .is_some()
    }
}

pub(crate) fn admin() -> Admin {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let config: tokio_postgres::Config = url().parse().expect("a connection string");
    let (client, connection) = rt
        .block_on(config.connect(tokio_postgres::NoTls))
        .expect("the server role connects");
    rt.spawn(connection);
    Admin { rt, client }
}

/// The tests change roles and the database's privileges one at a time: PostgreSQL fails a concurrent change of one
/// catalog row.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Removes what earlier runs left of the namespaces of `resources`: their schemas and roles.
pub(crate) fn forget(resources: &[&str]) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let config = test_config();
    let admin = admin();
    for resource in resources {
        let owner = format!("{}.{resource}.owner", config.user);
        let requests = format!("{}.{resource}", config.user);
        if admin.role_exists(&owner) {
            // The server role may act as the owner it made, and only the owner drops the schema.
            admin
                .batch_execute(&format!(
                    "GRANT \"{owner}\" TO CURRENT_USER WITH INHERIT FALSE, SET TRUE;
                     SET ROLE \"{owner}\"; DROP SCHEMA IF EXISTS \"{resource}\" CASCADE; RESET ROLE;"
                ))
                .expect("drop the schema");
        }
        for role in [owner, requests] {
            if admin.role_exists(&role) {
                admin
                    .batch_execute(&format!(
                        "REVOKE ALL ON DATABASE \"{}\" FROM \"{role}\"; DROP ROLE \"{role}\"",
                        config.database
                    ))
                    .expect("drop the role");
            }
        }
    }
}

fn fixture(resources: &[&str]) -> Fixture {
    forget(resources);
    let (storage, answers) = storage();
    Fixture::of(storage, answers)
}

/// The tests' storages one at a time: the first one takes privileges on the database from PUBLIC, and PostgreSQL
/// fails a second change of them under way.
pub(crate) fn storage() -> (Storage, tokio::sync::mpsc::UnboundedReceiver<super::Completion>) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    Storage::postgres(test_config()).expect("the server role passes the checks")
}

#[test]
fn a_database_that_never_answers_fails_the_start_in_bounded_time() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("its address").port();
    // Accepts, then says nothing: TLS and authentication have the connection's time limit too.
    let held = std::thread::spawn(move || listener.accept().map(|(stream, _)| stream));
    let started = Instant::now();
    let e = Storage::postgres(DatabaseConfig {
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
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn values_bind_by_the_inferred_type_and_come_back_by_kind() {
    {
        // A type of an extension: its binary form puts a version byte before the text.
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        admin()
            .batch_execute("CREATE EXTENSION IF NOT EXISTS ltree SCHEMA public")
            .expect("the ltree extension");
    }
    let mut f = fixture(&["t_types"]);
    let ns = f.open(
        "t_types",
        &["CREATE TABLE items (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, name text NOT NULL, small smallint,
              ratio real, price numeric, made timestamptz, raw bytea, flag boolean, path public.ltree);"],
    );
    assert_eq!(ns.backend(), "postgres");
    let reply = f.exec(
        &ns,
        "INSERT INTO items (name, small, ratio, price, made, raw, flag, path) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        vec![
            Value::Text("rope".into()),
            Value::Int(7),
            Value::Real(0.5),
            Value::Text("1.50".into()),
            Value::Text("2026-11-28 10:00:00+00".into()),
            Value::Text("ab".into()),
            Value::Bool(true),
            Value::Text("top.middle.leaf".into()),
        ],
    );
    assert_eq!(reply, Reply::Changes(1));
    let reply = f.query(
        &ns,
        "SELECT id, name, small, ratio, price::text AS price, made AT TIME ZONE 'UTC' || '' AS made, raw, flag,
                NULL::integer AS absent, $1::float8 AS half, path
         FROM items",
        vec![Value::Int(3)],
    );
    assert_eq!(
        reply,
        Reply::Rows(Rows {
            columns: [
                "id", "name", "small", "ratio", "price", "made", "raw", "flag", "absent", "half", "path"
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
                Value::Bool(true),
                Value::Null,
                Value::Real(3.0),
                Value::Text("top.middle.leaf".into()),
            ]],
        })
    );
    let e = failed(f.query(&ns, "SELECT made FROM items", vec![]));
    assert!(
        e.contains("'made' has the type timestamptz") && e.contains("::text"),
        "{e}"
    );
    let e = failed(f.exec(&ns, "UPDATE items SET small = $1", vec![Value::Int(100_000)]));
    assert!(e.contains("out of range for smallint"), "{e}");
    let e = failed(f.exec(&ns, "UPDATE items SET ratio = $1", vec![Value::Real(1e100)]));
    assert!(e.contains("out of range for real"), "{e}");
    let e = failed(f.exec(
        &ns,
        "UPDATE items SET made = $1",
        vec![Value::Text("not a time".into())],
    ));
    assert!(e.contains("invalid input syntax"), "{e}");
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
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
    let broken = "CREATE TABLE half (id integer); INSERT INTO nowhere VALUES (1);";
    let e = f
        .storage
        .open("t_migrate", migrations(&[SCHEMA, index, broken]))
        .err()
        .expect("the broken migration fails the open");
    assert!(e.contains("migration 3") && e.contains("nowhere"), "{e}");
    let ns = f.open("t_migrate", &[SCHEMA, index]);
    let e = failed(f.query(&ns, "SELECT * FROM half", vec![]));
    assert!(
        e.contains("does not exist"),
        "the half of the broken migration is gone: {e}"
    );
    drop(ns);
    // The migration and its row in the migrations table commit together, so a migration cannot end the transaction.
    for ending in [
        "CREATE TABLE early (id integer); COMMIT; CREATE TABLE late (id integer);",
        "CREATE TABLE early (id integer); ROLLBACK;",
        "CREATE TABLE early (id integer); BEGIN;",
    ] {
        let e = f
            .storage
            .open("t_migrate", migrations(&[SCHEMA, index, ending]))
            .err()
            .expect("transaction control in a migration is refused");
        assert!(e.contains("migration 3") && e.contains("transaction"), "{ending}: {e}");
    }
    let ns = f.open("t_migrate", &[SCHEMA, index]);
    let e = failed(f.query(&ns, "SELECT * FROM early", vec![]));
    assert!(e.contains("does not exist"), "nothing of them stayed: {e}");
    assert_eq!(f.count(&ns), 1);
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn a_transaction_is_all_or_nothing_and_a_large_result_writes_nothing() {
    let mut f = fixture(&["t_atomic"]);
    let ns = f.open("t_atomic", &[SCHEMA]);
    let insert = "INSERT INTO items (name, count) VALUES ($1, 1)";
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
    assert!(e.starts_with("statement 2:") && e.contains("duplicate key"), "{e}");
    assert_eq!(
        f.count(&ns),
        2,
        "the first statement of the failed batch is rolled back"
    );
    let e = failed(f.query(
        &ns,
        "INSERT INTO items (name, count) SELECT 'n' || i, i FROM generate_series(1, 10001) i RETURNING id",
        vec![],
    ));
    assert!(e.contains("more than 10000 rows"), "{e}");
    assert_eq!(f.count(&ns), 2, "the refused result rolled its write back");
    let e = failed(f.query(&ns, "SELECT repeat('x', 2000000) AS big", vec![]));
    assert!(e.contains("over 1048576 bytes"), "{e}");
    // One row over the whole result's limit fails the connection before the row is read.
    let columns: Vec<String> = (0..17).map(|i| format!("repeat('x', 1000000) AS c{i}")).collect();
    let e = failed(f.query(&ns, &format!("SELECT {}", columns.join(", ")), vec![]));
    assert!(e.contains("over 16777216 bytes"), "{e}");
    assert_eq!(f.count(&ns), 2, "the next request connects again");
    let e = failed(f.exec(&ns, insert, vec![]));
    assert!(e.contains("takes 1 parameters, 0 given"), "{e}");
    // Rows come back only from a query, as on SQLite: a batch does not drop them and commit.
    let returning = "INSERT INTO items (name, count) VALUES ($1, 1) RETURNING id";
    let e = failed(f.exec(&ns, returning, vec![Value::Text("r".into())]));
    assert!(e.contains("returns rows"), "{e}");
    let e = failed(f.ask(
        &ns,
        Request::Transaction(vec![
            stmt(insert, vec![Value::Text("s".into())]),
            stmt(returning, vec![Value::Text("t".into())]),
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
    let owner = format!("{}.t_atomic.owner", test_config().user);
    admin()
        .batch_execute(&format!(
            "SET ROLE \"{owner}\"; SET lock_timeout = '1s'; UPDATE t_atomic.items SET count = 1 WHERE name = 'a';"
        ))
        .expect("the row is not locked");
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn a_resource_reaches_only_the_rows_of_its_own_schema() {
    let config = test_config();
    let mut f = fixture(&["t_shop", "t_bank", "t_shop_owner"]);
    let shop = f.open("t_shop", &[SCHEMA]);
    let bank = f.open("t_bank", &["CREATE TABLE vault (gold integer);"]);
    f.exec(&shop, "INSERT INTO items (name, count) VALUES ('rope', 1)", vec![]);
    // Its name ends as the owner role of `t_shop` would if names were joined by underscores alone.
    let shop_owner = f.open("t_shop_owner", &[SCHEMA]);
    let e = failed(f.query(&shop_owner, "SELECT * FROM t_shop.items", vec![]));
    assert!(e.contains("permission denied for schema t_shop"), "{e}");
    for (sql, refused) in [
        ("SELECT * FROM t_shop.items", "permission denied for schema t_shop"),
        (
            "SELECT name FROM _dlmp_migrations",
            "permission denied for table _dlmp_migrations",
        ),
        ("CREATE TABLE more (id integer)", "not allowed: CREATE"),
        (
            "SELECT 1 INTO TEMP scratch",
            "permission denied to create temporary tables",
        ),
        ("COMMIT", "not allowed: COMMIT"),
        ("BEGIN", "not allowed: BEGIN"),
        ("SET statement_timeout = 0", "not allowed: SET"),
        ("RESET ROLE", "not allowed: RESET"),
        ("COPY vault TO STDOUT", "not allowed: COPY"),
        ("DO $$ BEGIN END $$", "not allowed: DO"),
        ("INSERT INTO vault VALUES (1); DROP TABLE vault", "multiple commands"),
    ] {
        let request = if sql.starts_with("SELECT") {
            Request::Query(stmt(sql, vec![]))
        } else {
            Request::Exec(stmt(sql, vec![]))
        };
        let e = failed(f.ask(&bank, request));
        assert!(e.contains(refused), "{sql}: {e}");
    }
    let e = failed(f.query(
        &bank,
        &format!("SELECT set_config('role', '{}', false) AS r", config.user),
        vec![],
    ));
    assert!(e.contains("permission denied to set role"), "{e}");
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
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn a_request_past_its_time_is_cancelled_even_with_the_timeout_turned_off() {
    let mut f = fixture(&["t_slow"]);
    let ns = f.open("t_slow", &[SCHEMA]);
    let sleep = "SELECT 1 AS one FROM pg_sleep(30)";
    let started = Instant::now();
    let e = failed(f.query(&ns, sleep, vec![]));
    assert!(e.contains("time limit"), "the role's statement_timeout: {e}");
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    // The session's own setting takes the role's away; the server's cancel still comes.
    let reply = f.query(&ns, "SELECT set_config('statement_timeout', '0', false) AS off", vec![]);
    assert!(matches!(reply, Reply::Rows(_)), "{reply:?}");
    let started = Instant::now();
    let e = failed(f.query(&ns, sleep, vec![]));
    assert!(e.contains("time limit"), "the server's cancel: {e}");
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    // A request past the server's deadline holds the namespace's next requests back for a while.
    let started = Instant::now();
    let e = failed(f.query(&ns, "SELECT 1 AS one", vec![]));
    assert!(e.contains("did not answer the previous request in time"), "{e}");
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    std::thread::sleep(Duration::from_millis(5200));
    assert_eq!(f.count(&ns), 0, "the namespace answers after a cancel");
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn a_broken_connection_fails_its_request_and_holds_the_next_ones_back() {
    let mut f = fixture(&["t_break"]);
    let ns = f.open("t_break", &[SCHEMA]);
    // A statement that ends its own connection while it runs: the session goes, and the statement with it.
    let e = failed(f.exec(
        &ns,
        "INSERT INTO items (name, count) SELECT 'lost', 1 FROM (SELECT pg_terminate_backend(pg_backend_pid())) t",
        vec![],
    ));
    assert!(
        e.contains("the connection to the database broke; the request was not applied"),
        "{e}"
    );
    // It broke on the second connection too, so the queue behind it fails at once for a while.
    let started = Instant::now();
    let e = failed(f.exec(&ns, "INSERT INTO items (name, count) VALUES ('queued', 1)", vec![]));
    assert!(e.contains("broke on the previous request"), "{e}");
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    std::thread::sleep(Duration::from_millis(5200));
    assert_eq!(
        f.count(&ns),
        0,
        "the next request connects again, and nothing of the broken one stayed"
    );
    assert_eq!(
        f.exec(&ns, "INSERT INTO items (name, count) VALUES ('after', 1)", vec![]),
        Reply::Changes(1)
    );
    assert_eq!(f.count(&ns), 1);
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn a_commit_whose_answer_is_lost_may_have_been_applied() {
    let mut f = fixture(&["t_loud"]);
    // A deferred trigger speaks during the commit, in a message over the server's limit.
    let ns = f.open(
        "t_loud",
        &["CREATE TABLE notes (id integer);
           CREATE FUNCTION loud() RETURNS trigger LANGUAGE plpgsql
               AS $$ BEGIN RAISE WARNING '%', repeat('x', 17000000); RETURN NULL; END $$;
           CREATE CONSTRAINT TRIGGER loud AFTER INSERT ON notes DEFERRABLE INITIALLY DEFERRED
               FOR EACH ROW EXECUTE FUNCTION loud();"],
    );
    let e = failed(f.exec(&ns, "INSERT INTO notes VALUES (1)", vec![]));
    assert!(
        e.contains("during the commit") && e.contains("may have been applied"),
        "{e}"
    );
    let reply = f.query(&ns, "SELECT count(*) AS n FROM notes", vec![]);
    assert!(
        matches!(reply, Reply::Rows(_)),
        "the next request connects again: {reply:?}"
    );
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn a_reopen_waits_for_the_writes_of_the_previous_run_and_a_drop_drains_them() {
    let mut f = fixture(&["t_order"]);
    let ns = f.open("t_order", &[SCHEMA]);
    for i in 0..200 {
        ns.submit(
            1000 + i,
            Request::Exec(stmt(
                "INSERT INTO items (name, count) VALUES ($1, $2)",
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
                "INSERT INTO items (name, count) VALUES ($1, 0)",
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
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn the_server_role_is_checked_before_anything_starts() {
    let mut config = test_config();
    config.password = "not-the-password".into();
    let e = Storage::postgres(config).err().expect("a wrong password is refused");
    assert!(e.contains("password authentication failed"), "{e}");
    assert!(
        !e.contains("not-the-password"),
        "the password stays out of the error: {e}"
    );
    // A role the server did not make for the resource is not taken over.
    forget(&["t_taken"]);
    let user = test_config().user;
    admin()
        .batch_execute(&format!("CREATE ROLE \"{user}.t_taken\" LOGIN"))
        .expect("a role of someone else");
    let (mut storage, _answers) = storage();
    let e = storage
        .open("t_taken", migrations(&[SCHEMA]))
        .err()
        .expect("a role of someone else is refused");
    assert!(e.contains("the server did not make it"), "{e}");
    forget(&["t_taken"]);
    // Nor is one of its own that gained a membership since.
    drop(
        storage
            .open("t_taken", migrations(&[SCHEMA]))
            .expect("the roles are made"),
    );
    admin()
        .batch_execute(&format!(
            "DROP ROLE IF EXISTS \"{user}.extra\"; CREATE ROLE \"{user}.extra\";
             GRANT \"{user}.extra\" TO \"{user}.t_taken\";"
        ))
        .expect("a membership");
    let e = storage
        .open("t_taken", migrations(&[SCHEMA]))
        .err()
        .expect("a role with a membership is refused");
    assert!(e.contains("must not have"), "{e}");
    drop(storage);
    forget(&["t_taken"]);
    admin()
        .batch_execute(&format!("DROP ROLE \"{user}.extra\""))
        .expect("clean up");
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn a_schema_where_everyone_may_create_is_closed_or_refuses_the_start() {
    let open = "SELECT n.nspname FROM pg_namespace n WHERE has_schema_privilege('public', n.oid, 'CREATE')";
    let closed = || {
        let admin = admin();
        admin
            .rt
            .block_on(admin.client.query(open, &[]))
            .expect("the open schemas")
            .is_empty()
    };
    {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        admin()
            .batch_execute("GRANT CREATE ON SCHEMA public TO PUBLIC")
            .expect("public as an old template left it");
    }
    drop(storage());
    assert!(closed(), "the server closed the schema it owns");
    // A schema of another owner: the server role cannot close it, so it does not start.
    let user = test_config().user;
    let other = format!("{user}.t_other");
    let gone = || {
        let admin = admin();
        if admin.role_exists(&other) {
            admin
                .batch_execute(&format!(
                    "GRANT \"{other}\" TO CURRENT_USER WITH INHERIT FALSE, SET TRUE;
                     SET ROLE \"{other}\"; DROP SCHEMA IF EXISTS t_open; RESET ROLE; DROP ROLE \"{other}\";"
                ))
                .expect("drop the open schema");
        }
    };
    // Held until the schema is gone: a storage started meanwhile would refuse to start too.
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    gone();
    admin()
        .batch_execute(&format!(
            "CREATE ROLE \"{other}\"; GRANT \"{other}\" TO CURRENT_USER WITH INHERIT FALSE, SET TRUE;
             CREATE SCHEMA t_open AUTHORIZATION \"{other}\";
             SET ROLE \"{other}\"; GRANT CREATE ON SCHEMA t_open TO PUBLIC; RESET ROLE;"
        ))
        .expect("an open schema of another role");
    let refused = Storage::postgres(test_config()).err();
    gone();
    let e = refused.expect("the start is refused");
    assert!(e.contains("schema 't_open'") && e.contains("REVOKE CREATE"), "{e}");
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn a_stalled_or_lost_database_fails_requests_in_bounded_time() {
    forget(&["t_stall"]);
    let upstream = test_config();
    let proxy = Proxy::start(&upstream.host, upstream.port);
    let (storage, answers) = {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        Storage::postgres(DatabaseConfig {
            host: "127.0.0.1".into(),
            port: proxy.port,
            ..upstream
        })
        .expect("the server role passes the checks")
    };
    let mut f = Fixture::of(storage, answers);
    let ns = f.open("t_stall", &[SCHEMA]);
    // A database that stops answering: the request has its time, the cancel its own, and the connection goes.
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
