//! `dlmp.db` through the host (ADR 0054): requests queue at once, answers reach the callbacks in a later step, a stop
//! drops the callbacks but not the writes.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedReceiver;

use super::super::StartSpec;
use super::{ResourceId, start_with_probe};
use crate::event_dispatch;
use crate::resource::ResourceError;
use crate::session::Send;
use crate::storage::{Completion, Migration, Storage};
use crate::test_support::{Harness, TempDir};

type ProbeLog = Rc<RefCell<Vec<String>>>;

const NOTES: &str = "CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT NOT NULL UNIQUE);";

/// A harness whose host keeps its storage in `dir`, and the stream of the storage's answers.
pub(super) fn with_storage(dir: &Path) -> (Harness, UnboundedReceiver<Completion>) {
    let (storage, answers) = Storage::new(dir.to_path_buf());
    let mut h = Harness::new();
    h.host.set_storage(storage);
    (h, answers)
}

/// A harness whose host keeps its storage in the PostgreSQL server of `DLMP_TEST_POSTGRES`, after the namespaces of
/// `resources` are removed there.
pub(super) fn with_postgres(resources: &[&str]) -> (Harness, UnboundedReceiver<Completion>) {
    crate::storage::tests_postgres::forget(resources);
    let (storage, answers) = crate::storage::tests_postgres::storage();
    let mut h = Harness::new();
    h.host.set_storage(storage);
    (h, answers)
}

/// A harness whose host keeps its storage in the MySQL or MariaDB server of `DLMP_TEST_MYSQL`, after the namespaces of
/// `resources` are removed there.
pub(super) fn with_mysql(resources: &[&str]) -> (Harness, UnboundedReceiver<Completion>) {
    crate::storage::tests_mysql::forget(resources);
    let (storage, answers) = crate::storage::tests_mysql::storage();
    let mut h = Harness::new();
    h.host.set_storage(storage);
    (h, answers)
}

/// Delivers answers until no request of a running resource waits, as the server loop does.
pub(super) fn settle(h: &mut Harness, answers: &mut UnboundedReceiver<Completion>) -> Vec<Send> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut sends = Vec::new();
    while h.host.storage_pending() > 0 {
        let mut batch = Vec::new();
        while let Ok(done) = answers.try_recv() {
            batch.push(done);
        }
        if batch.is_empty() {
            assert!(Instant::now() < deadline, "the storage never answered");
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        sends.extend(event_dispatch::after_storage(&mut h.session, &mut h.host, batch));
    }
    sends
}

pub(super) fn start_stored(h: &mut Harness, name: &str, script: &str) -> Result<(ResourceId, ProbeLog), ResourceError> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let probe_log = log.clone();
    let started = h
        .run_in_dispatch(|host| {
            host.start_resource_with_storage(
                name,
                vec![("server.lua".into(), script.into())],
                vec![Migration::new("001.sql".into(), NOTES.into())],
                |lua| {
                    let l = probe_log.clone();
                    let probe = lua
                        .create_function(move |_, s: String| {
                            l.borrow_mut().push(s);
                            Ok(())
                        })
                        .expect("create probe");
                    lua.globals().set("probe", probe).expect("set probe");
                },
            )
        })
        .0;
    started.map(|id| (id, log))
}

#[test]
fn answers_reach_the_callbacks_in_a_later_step_in_order() {
    let dir = TempDir::new("db-runtime");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        assert(dlmp.db.exec("INSERT INTO notes (text) VALUES (?)", { "hello" }))
        assert(dlmp.db.query("SELECT id, text, NULL AS gone FROM notes", function(rows)
            probe(#rows .. " " .. rows[1].id .. " " .. rows[1].text .. " " .. tostring(rows[1].gone))
            probe("players " .. #dlmp.players()) -- in a dispatch: the facade is there
        end))
        assert(dlmp.db.exec("UPDATE notes SET text = ? WHERE id = ?", table.pack("x", 1), function(n) probe("changed " .. n) end))
        assert(dlmp.db.query("SELECT nope FROM notes", function(rows, err) probe(tostring(rows) .. " " .. err) end))
        probe("queued")
        "#,
    )
    .expect("starts");
    assert_eq!(*log.borrow(), ["queued"], "nothing answers inside the call");
    settle(&mut h, &mut answers);
    let log = log.borrow();
    assert_eq!(log[1..4], ["1 1 hello nil", "players 0", "changed 1"]);
    assert!(log[4].starts_with("nil no such column: nope"), "{}", log[4]);
}

#[test]
fn a_failed_transaction_changes_nothing_and_says_why() {
    let dir = TempDir::new("db-tx");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        local insert = "INSERT INTO notes (text) VALUES (?)"
        dlmp.db.transaction({ { insert, { "a" } }, { insert, { "b" } } }, function(ok) probe("first " .. tostring(ok)) end)
        dlmp.db.transaction({ { insert, { "c" } }, { insert, { "a" } } }, function(ok, err) probe(tostring(ok) .. " " .. err) end)
        dlmp.db.query("SELECT text FROM notes ORDER BY text", function(rows)
            local texts = {}
            for _, row in ipairs(rows) do texts[#texts + 1] = row.text end
            probe(table.concat(texts, ","))
        end)
        "#,
    )
    .expect("starts");
    settle(&mut h, &mut answers);
    let log = log.borrow();
    assert_eq!(log[0], "first true");
    assert!(log[1].starts_with("nil statement 2: UNIQUE"), "{}", log[1]);
    assert_eq!(log[2], "a,b", "the failed batch left no row");
}

#[test]
fn a_stop_drops_the_callbacks_but_the_queued_writes_land() {
    let dir = TempDir::new("db-stop");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (id, old_log) = start_stored(
        &mut h,
        "notes",
        r#"
        dlmp.db.exec("INSERT INTO notes (text) VALUES ('kept')", function() probe("old callback") end)
        dlmp.db.exec("INSERT INTO nowhere VALUES (1)") -- fails with nobody waiting
        "#,
    )
    .expect("starts");
    {
        h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stops");
    }
    assert_eq!(
        h.host.storage_pending(),
        1,
        "the unwatched write stays to log its failure"
    );
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"dlmp.db.query("SELECT text FROM notes", function(rows) probe(rows[1].text) end)"#,
    )
    .expect("restarts");
    settle(&mut h, &mut answers);
    assert!(old_log.borrow().is_empty(), "a stopped resource hears nothing");
    assert_eq!(*log.borrow(), ["kept"]);
}

#[test]
fn storage_is_only_for_a_resource_that_declares_it_on_a_server_that_has_it() {
    let mut h = Harness::new();
    let (_, log) = start_with_probe(&mut h, "plain", "probe(tostring(dlmp.db))");
    assert_eq!(*log.borrow(), ["nil"]);
    let e = start_stored(&mut h, "notes", "").expect_err("refused");
    assert!(matches!(e, ResourceError::Storage(_)), "{e:?}");
}

#[test]
fn bad_arguments_raise_and_a_full_queue_refuses() {
    let dir = TempDir::new("db-args");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        local function raises(f) local ok, err = pcall(f) probe(ok and "ran" or tostring(err)) end
        raises(function() dlmp.db.query("SELECT 1") end)
        raises(function() dlmp.db.exec("SELECT ?", { {} }) end)
        raises(function() dlmp.db.exec("SELECT ?", { "\255" }) end)
        raises(function() dlmp.db.exec("SELECT ?", { x = 1 }) end)
        raises(function() dlmp.db.exec(string.rep(" ", 65537)) end)
        raises(function() dlmp.db.transaction({}) end)
        for i = 1, 256 do assert(dlmp.db.exec("INSERT INTO notes (text) VALUES (?)", { "n" .. i })) end
        local ok, err = dlmp.db.exec("SELECT 1")
        probe(tostring(ok) .. " " .. err)
        "#,
    )
    .expect("starts");
    settle(&mut h, &mut answers);
    let log = log.borrow();
    let expected = [
        "dlmp.db.query needs a callback",
        "parameter 1 must be nil, a boolean, a number or a string, not table",
        "parameter 1 is not UTF-8 text",
        "params is a list: keys 1..n and an optional n",
        "SQL is over 65536 bytes",
        "a transaction takes 1..256 statements, not 0",
    ];
    assert_eq!(log.len(), expected.len() + 1, "{log:?}");
    for (got, want) in log.iter().zip(expected) {
        assert!(got.contains(want), "{got} lacks {want}");
    }
    assert_eq!(log[expected.len()], "nil 256 storage requests are already waiting");
}

#[test]
fn a_shutdown_stops_dependents_first_and_their_last_writes_land() {
    let dir = TempDir::new("db-shutdown");
    let (mut h, _answers) = with_storage(&dir.0);
    let log: ProbeLog = Rc::new(RefCell::new(Vec::new()));
    let probe = |log: &ProbeLog| {
        let log = log.clone();
        move |lua: &mlua::Lua| {
            let l = log.clone();
            let f = lua
                .create_function(move |_, s: String| {
                    l.borrow_mut().push(s);
                    Ok(())
                })
                .expect("probe");
            lua.globals().set("probe", f).expect("set probe");
        }
    };
    let notes = r#"
        function note(text) dlmp.db.exec("INSERT INTO notes (text) VALUES (?)", { text }) end
        dlmp.add_event_handler("resource_stop", dlmp.resource_root, function()
            probe("notes stop")
            note("notes bye")
        end)
    "#;
    let gangs = r#"
        local notes = dlmp.import("notes")
        dlmp.add_event_handler("resource_stop", dlmp.resource_root, function()
            probe("gangs stop")
            notes.note("gangs bye")
        end)
    "#;
    {
        h.run_in_dispatch(|h| {
            let spec = StartSpec {
                exports: vec!["note".into()],
                storage: Some(vec![Migration::new("001.sql".into(), NOTES.into())]),
                ..StartSpec::default()
            };
            h.start_resource_with("notes", vec![("server.lua".into(), notes.into())], spec, probe(&log))
                .expect("notes starts");
            let spec = StartSpec {
                dependencies: vec!["notes".into()],
                ..StartSpec::default()
            };
            h.start_resource_with("gangs", vec![("server.lua".into(), gangs.into())], spec, probe(&log))
                .expect("gangs starts");
        });
    }
    event_dispatch::shutdown(&mut h.session, &mut h.host);
    assert_eq!(
        *log.borrow(),
        ["gangs stop", "notes stop"],
        "a dependent stops while its dependency still runs"
    );
    assert!(h.host.running_resource_names().is_empty());
    drop(h.host); // waits for the queued writes

    let (restarted, mut answers) = with_storage(&dir.0);
    h.host = restarted.host;
    let (_, read) = start_stored(
        &mut h,
        "notes",
        r#"dlmp.db.query("SELECT text FROM notes ORDER BY id", function(rows)
            for _, row in ipairs(rows) do probe(row.text) end
        end)"#,
    )
    .expect("restarts");
    settle(&mut h, &mut answers);
    assert_eq!(*read.borrow(), ["gangs bye", "notes bye"]);
}
