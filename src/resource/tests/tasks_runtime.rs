//! `dlmp.async` and the await variants of `dlmp.db` (ADR 0068): a task runs until it waits, the answer resumes it in a
//! later step as a callback of its own, and an error, a stop or the end of the connection it signs in ends it.

use std::time::Duration;

use super::auth_runtime::{closed, hello, kick_reason, packet, secret_of};
use super::storage_runtime::{settle, start_stored, with_storage};
use crate::event_dispatch;
use crate::protocol::Inbound;
use crate::resource::{dispatch, tasks};
use crate::storage::{Completion, Reply};
use crate::test_support::{Harness, TempDir, addr, connect};

#[test]
fn a_task_runs_until_it_waits_and_each_answer_resumes_it_in_a_later_step() {
    let dir = TempDir::new("tasks-resume");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
            assert(dlmp.async(function(greeting)
                probe(greeting .. " in " .. dlmp.event_name)
                local n = dlmp.db.exec_await("INSERT INTO notes (text) VALUES (?)", { "a" })
                probe("inserted " .. n .. " in " .. tostring(dlmp.event_name) .. ", players " .. #dlmp.players())
                local rows = dlmp.db.query_await("SELECT text FROM notes")
                probe("read " .. rows[1].text)
                local ok, err = dlmp.db.query_await("SELECT nope FROM notes")
                probe(tostring(ok) .. " " .. err)
                probe("committed " .. tostring(dlmp.db.transaction_await({ { "DELETE FROM notes" } })))
            end, "hi"))
            probe("started")
        end)
        "#,
    )
    .expect("starts");
    assert_eq!(
        *log.borrow(),
        ["hi in resource_start", "started"],
        "the wait does not hold the step"
    );
    assert_eq!(h.host.tasks_waiting(), 1);
    settle(&mut h, &mut answers);
    let log = log.borrow();
    assert_eq!(log[2..4], ["inserted 1 in nil, players 0", "read a"]);
    assert!(log[4].starts_with("nil no such column: nope"), "{}", log[4]);
    assert_eq!(log[5], "committed true");
    assert_eq!(h.host.tasks_waiting(), 0);
}

#[test]
fn an_await_raises_where_a_task_cannot_suspend_and_queues_nothing() {
    let dir = TempDir::new("tasks-where");
    let (mut h, _answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        local function raises(f) local ok, err = pcall(f) probe(ok and "ran" or tostring(err)) end
        raises(function() dlmp.db.query_await("SELECT 1") end)
        dlmp.async(function()
            raises(function()
                table.sort({ 2, 1 }, function(a, b) dlmp.db.exec_await("SELECT 1") return a < b end)
            end)
            raises(function() dlmp.db.query_await("SELECT 1", function() end) end)
            raises(function() dlmp.db.transaction_await({}) end)
            raises(function() dlmp.async(42) end)
            probe("coroutine " .. tostring(coroutine))
        end)
        "#,
    )
    .expect("starts");
    let log = log.borrow();
    let expected = [
        "dlmp.db.query_await can suspend only inside a dlmp.async task",
        "dlmp.db.exec_await can suspend only inside a dlmp.async task",
        "expected (sql, params?)",
        "a transaction takes 1..256 statements, not 0",
        "dlmp.async needs a function",
        "coroutine nil",
    ];
    assert_eq!(log.len(), expected.len(), "{log:?}");
    for (got, want) in log.iter().zip(expected) {
        assert!(got.contains(want), "{got} lacks {want}");
    }
    assert_eq!(h.host.storage_pending(), 0);
    assert_eq!(h.host.tasks_waiting(), 0);
}

#[test]
fn a_wait_crosses_pcall_and_a_full_queue_answers_without_suspending() {
    let dir = TempDir::new("tasks-queue");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        dlmp.async(function()
            local ok, rows = pcall(dlmp.db.query_await, "SELECT 1 AS one")
            probe(tostring(ok) .. " " .. rows[1].one)
        end)
        for i = 1, 255 do assert(dlmp.db.exec("INSERT INTO notes (text) VALUES (?)", { "n" .. i })) end
        dlmp.async(function()
            local rows, err = dlmp.db.query_await("SELECT 1")
            probe(tostring(rows) .. " " .. err)
        end)
        probe("started")
        "#,
    )
    .expect("starts");
    assert_eq!(
        log.borrow()[..],
        ["nil 256 storage requests are already waiting", "started"]
    );
    assert_eq!(
        h.host.tasks_waiting(),
        1,
        "only the task whose request was queued waits"
    );
    settle(&mut h, &mut answers);
    assert_eq!(log.borrow()[2], "true 1");
}

#[test]
fn an_error_ends_its_task_with_a_traceback_and_not_the_code_that_started_it() {
    let dir = TempDir::new("tasks-error");
    let (mut h, mut answers) = with_storage(&dir.0);
    tasks::take_errors();
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        local function fail_late() error("late") end
        probe(tostring(dlmp.async(function() error("early") end)))
        dlmp.async(function() dlmp.db.query_await("SELECT 1") fail_late() end)
        dlmp.async(function() dlmp.db.query_await("SELECT 1") probe("another task resumes") end)
        "#,
    )
    .expect("starts");
    settle(&mut h, &mut answers);
    assert_eq!(*log.borrow(), ["true", "another task resumes"]);
    assert_eq!(h.host.tasks_waiting(), 0);
    let errors = tasks::take_errors();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors[0].contains("early") && errors[0].contains("stack traceback"),
        "{}",
        errors[0]
    );
    assert!(
        errors[1].contains("late") && errors[1].contains("fail_late"),
        "{}",
        errors[1]
    );
}

#[test]
fn every_resume_has_a_time_limit_of_its_own_and_the_vm_keeps_its_guard() {
    let _short = dispatch::short_time_limit();
    let dir = TempDir::new("tasks-watchdog");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        dlmp.async(function() dlmp.db.query_await("SELECT 1") probe("resumed") while true do end end)
        dlmp.async(function()
            dlmp.db.query_await("SELECT 1")
            probe("caught")
            pcall(function() while true do end end)
            probe("past the limit")
        end)
        -- A wait started inside a callback hands the guard back to it.
        dlmp.set_timer(50, 1, function()
            dlmp.async(function() dlmp.db.query_await("SELECT 1") probe("third") end)
            probe("timer")
            while true do end
        end)
        "#,
    )
    .expect("starts");
    settle(&mut h, &mut answers);
    assert_eq!(*log.borrow(), ["resumed", "caught"]);
    let now = h.session.now() + Duration::from_millis(60);
    h.tick_timers(now);
    assert_eq!(log.borrow()[2], "timer", "the timer ran into its own limit");
    settle(&mut h, &mut answers);
    assert_eq!(log.borrow()[3..], ["third"]);
    assert_eq!(h.host.tasks_waiting(), 0);
}

#[test]
fn a_stop_drops_the_tasks_and_their_queued_writes_still_land() {
    let dir = TempDir::new("tasks-stop");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (id, old_log) = start_stored(
        &mut h,
        "notes",
        r#"dlmp.async(function()
            dlmp.db.exec_await("INSERT INTO notes (text) VALUES ('kept')")
            probe("old task resumed")
        end)"#,
    )
    .expect("starts");
    assert_eq!(h.host.tasks_waiting(), 1);
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stops");
    assert_eq!(h.host.tasks_waiting(), 0, "the stop dropped the task");
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"dlmp.async(function() probe(dlmp.db.query_await("SELECT text FROM notes")[1].text) end)"#,
    )
    .expect("restarts");
    settle(&mut h, &mut answers);
    assert!(old_log.borrow().is_empty(), "a stopped resource's task never resumes");
    assert_eq!(*log.borrow(), ["kept"]);
}

#[test]
fn an_answer_resumes_its_task_once() {
    let dir = TempDir::new("tasks-once");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"dlmp.async(function()
            probe("first " .. dlmp.db.exec_await("INSERT INTO notes (text) VALUES ('a')"))
            probe("second " .. #dlmp.db.query_await("SELECT text FROM notes"))
        end)"#,
    )
    .expect("starts");
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let first = loop {
        if let Ok(done) = answers.try_recv() {
            break done;
        }
        assert!(std::time::Instant::now() < deadline, "the storage never answered");
        std::thread::sleep(Duration::from_millis(1));
    };
    let again = Completion {
        ticket: first.ticket,
        reply: Reply::Changes(7),
    };
    event_dispatch::after_storage(&mut h.session, &mut h.host, vec![first, again]);
    assert_eq!(*log.borrow(), ["first 1"], "the repeated answer found no task");
    settle(&mut h, &mut answers);
    assert_eq!(*log.borrow(), ["first 1", "second 1"]);
}

#[test]
fn a_resource_keeps_at_most_256_tasks_waiting() {
    let dir = TempDir::new("tasks-limit");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        local function wait() dlmp.db.query_await("SELECT 1") end
        for _ = 1, 256 do assert(dlmp.async(wait)) end
        local ok, err = dlmp.async(function() probe("never runs") end)
        probe(tostring(ok) .. " " .. err)
        "#,
    )
    .expect("starts");
    assert_eq!(*log.borrow(), ["nil 256 tasks are already waiting"]);
    assert_eq!(h.host.tasks_waiting(), 256);
    settle(&mut h, &mut answers);
    assert_eq!(h.host.tasks_waiting(), 0);
}

#[test]
fn a_handle_held_across_a_wait_answers_nil_once_its_player_is_gone() {
    let dir = TempDir::new("tasks-handle");
    let (mut h, mut answers) = with_storage(&dir.0);
    let a = addr(1);
    connect(&mut h.session, a);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
            local player = dlmp.players()[1]
            dlmp.async(function()
                dlmp.db.query_await("SELECT 1")
                local name, err = player:name()
                probe(tostring(name) .. " " .. tostring(err ~= nil) .. " " .. #dlmp.players())
            end)
        end)
        "#,
    )
    .expect("starts");
    closed(&mut h, a);
    settle(&mut h, &mut answers);
    assert_eq!(*log.borrow(), ["nil true 0"]);
}

const AUTH: &str = "auth";

// An auth resource with storage: `script` decides who gets in.
fn auth_server(
    dir: &std::path::Path,
    script: &str,
) -> (
    Harness,
    tokio::sync::mpsc::UnboundedReceiver<Completion>,
    std::rc::Rc<std::cell::RefCell<Vec<String>>>,
) {
    let (mut h, answers) = with_storage(dir);
    h.session.set_auth(Some(Duration::from_secs(120)));
    h.host.set_auth_resource(Some(AUTH.into()));
    let (_, log) = start_stored(&mut h, AUTH, script).expect("the auth resource starts");
    (h, answers, log)
}

#[test]
fn a_sign_in_task_that_fails_turns_its_connection_away_until_it_was_decided() {
    let dir = TempDir::new("tasks-auth-error");
    let (mut h, mut answers, log) = auth_server(
        &dir.0,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(pending)
            local name = pending:name()
            dlmp.async(function()
                if name == "nested" then
                    dlmp.async(function() dlmp.db.query_await("SELECT 1") error("child") end)
                    return
                end
                if name == "accepted" then pending:accept() end
                dlmp.db.query_await("SELECT 1")
                error("boom")
            end)
        end)
        dlmp.add_event_handler("player_auth_disconnect", dlmp.root, function(pending, reason)
            probe(reason)
        end)
        "#,
    );
    let (failing, nested, accepted) = (addr(1), addr(2), addr(3));
    let mut sends = hello(&mut h, failing, "failing");
    sends.extend(hello(&mut h, nested, "nested"));
    sends.extend(hello(&mut h, accepted, "accepted"));
    assert_eq!(kick_reason(&sends, failing), None, "the task still waits");
    let sends = settle(&mut h, &mut answers);
    assert_eq!(kick_reason(&sends, failing).as_deref(), Some("Login failed."));
    assert_eq!(
        kick_reason(&sends, nested).as_deref(),
        Some("Login failed."),
        "a task started by a sign-in task signs the same connection in"
    );
    assert_eq!(kick_reason(&sends, accepted), None, "an accepted connection stays");
    assert_eq!(*log.borrow(), ["error", "error"]);
    assert_eq!(h.session.api().players().len(), 1);
}

#[test]
fn a_sign_in_task_is_dropped_when_its_connection_leaves_or_times_out() {
    let dir = TempDir::new("tasks-auth-end");
    let (mut h, mut answers, log) = auth_server(
        &dir.0,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(pending)
            dlmp.async(function()
                dlmp.db.exec_await("INSERT INTO notes (text) VALUES (?)", { pending:name() })
                probe("resumed " .. tostring(pending:accept()))
            end)
        end)
        dlmp.add_event_handler("player_auth_disconnect", dlmp.root, function(pending, reason)
            probe(reason)
        end)
        dlmp.add_console_command("notes", function()
            dlmp.async(function()
                for _, row in ipairs(dlmp.db.query_await("SELECT text FROM notes ORDER BY id")) do probe(row.text) end
            end)
        end)
        "#,
    );
    let (quits, slow) = (addr(1), addr(2));
    secret_of(&hello(&mut h, quits, "quits"));
    closed(&mut h, quits);
    assert_eq!(h.host.tasks_waiting(), 0, "dropped with its connection");

    h.session.set_auth(Some(Duration::from_secs(10)));
    secret_of(&hello(&mut h, slow, "slow"));
    // The storage answers only after the connection timed out.
    for _ in 0..4 {
        h.session.advance(Duration::from_secs(3));
        packet(&mut h, slow, Inbound::RequestSpawn);
        h.session.tick();
        event_dispatch::lifecycle(&mut h.session, &mut h.host);
    }
    assert_eq!(h.host.tasks_waiting(), 0, "dropped with its timed-out connection");
    settle(&mut h, &mut answers);
    assert_eq!(*log.borrow(), ["quit", "auth_timeout"], "neither task resumed");

    h.run_in_dispatch(|host| host.dispatch_console_command("notes"));
    settle(&mut h, &mut answers);
    assert_eq!(log.borrow()[2..], ["quits", "slow"], "their writes landed");
    assert_eq!(h.session.occupied_slots(), 0);
}

#[test]
fn a_task_another_resource_starts_for_a_sign_in_signs_nothing_in() {
    use super::super::StartSpec;
    let mut h = Harness::new();
    h.session.set_auth(Some(Duration::from_secs(120)));
    h.host.set_auth_resource(Some(AUTH.into()));
    h.run_in_dispatch(|h| {
        let spec = StartSpec {
            exports: vec!["fail_later".into()],
            ..StartSpec::default()
        };
        let helper = r#"function fail_later() dlmp.async(function() error("not the sign-in's") end) end"#;
        h.start_resource_with("helper", vec![("server.lua".into(), helper.into())], spec, |_| {})
            .expect("helper starts");
        let spec = StartSpec {
            dependencies: vec!["helper".into()],
            ..StartSpec::default()
        };
        let auth = r#"
            local helper = dlmp.import("helper")
            dlmp.add_event_handler("player_auth", dlmp.root, function() helper.fail_later() end)
        "#;
        h.start_resource_with(AUTH, vec![("server.lua".into(), auth.into())], spec, |_| {})
            .expect("auth starts");
    });
    tasks::take_errors();
    let sends = hello(&mut h, addr(1), "neo");
    assert_eq!(tasks::take_errors().len(), 1, "the helper's task failed");
    assert_eq!(
        kick_reason(&sends, addr(1)),
        None,
        "the connection still waits for the auth resource"
    );
    assert_eq!(h.session.occupied_slots(), 1);
}

#[test]
fn a_loop_of_tasks_that_never_wait_ends_with_its_callback() {
    let _short = dispatch::short_time_limit();
    let mut h = Harness::new();
    let (_, log) = super::start_with_probe(
        &mut h,
        "spinner",
        r#"dlmp.set_timer(50, 1, function()
            probe("timer")
            while true do dlmp.async(function() end) end
        end)"#,
    );
    let now = h.session.now() + Duration::from_millis(60);
    h.tick_timers(now);
    assert_eq!(*log.borrow(), ["timer"], "the timer ran into its limit");
}

#[test]
fn an_error_object_becomes_text_inside_the_task_under_its_time_limit() {
    let _short = dispatch::short_time_limit();
    let dir = TempDir::new("tasks-tostring");
    let (mut h, mut answers) = with_storage(&dir.0);
    tasks::take_errors();
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        local function object(text) return setmetatable({}, { __tostring = function() return text end }) end
        dlmp.async(function() dlmp.db.query_await("SELECT 1") error(object("a table")) end)
        dlmp.async(function()
            dlmp.db.query_await("SELECT 1")
            error(setmetatable({}, { __tostring = function() while true do end end }))
        end)
        dlmp.add_console_command("spin", function() probe("console") while true do end end)
        "#,
    )
    .expect("starts");
    settle(&mut h, &mut answers);
    let errors = tasks::take_errors();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors[0].starts_with(
            "a table
stack traceback:"
        ),
        "{}",
        errors[0]
    );
    assert!(errors[1].contains(dispatch::TIME_LIMIT_ERROR), "{}", errors[1]);
    h.run_in_dispatch(|host| host.dispatch_console_command("spin"));
    assert_eq!(*log.borrow(), ["console"], "the VM kept its guard");
}

#[test]
fn a_failed_sign_in_task_drops_its_siblings_before_their_answers_in_the_same_step() {
    let dir = TempDir::new("tasks-auth-siblings");
    let (mut h, mut answers, log) = auth_server(
        &dir.0,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(pending)
            dlmp.async(function() dlmp.db.query_await("SELECT 1") error("boom") end)
            dlmp.async(function() dlmp.db.query_await("SELECT 1") probe("sibling resumed") end)
        end)
        "#,
    );
    let a = addr(1);
    hello(&mut h, a, "neo");
    let mut batch = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while batch.len() < 2 {
        assert!(std::time::Instant::now() < deadline, "the storage never answered");
        match answers.try_recv() {
            Ok(done) => batch.push(done),
            Err(_) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    let sends = event_dispatch::after_storage(&mut h.session, &mut h.host, batch);
    assert_eq!(kick_reason(&sends, a).as_deref(), Some("Login failed."));
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
    assert_eq!(h.host.tasks_waiting(), 0);
}

#[test]
fn a_connection_banned_by_an_earlier_answer_of_the_step_resumes_no_sign_in_task() {
    let dir = TempDir::new("tasks-auth-ban");
    let (mut h, mut answers, log) = auth_server(
        &dir.0,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function()
            dlmp.async(function() dlmp.db.query_await("SELECT 1") probe("sign-in resumed") end)
        end)
        dlmp.add_console_command("ban", function()
            dlmp.db.query("SELECT 1", function() probe("banned " .. tostring(dlmp.ban_ip("127.0.0.1"))) end)
        end)
        "#,
    );
    h.run_in_dispatch(|host| host.dispatch_console_command("ban"));
    hello(&mut h, addr(1), "neo");
    let mut batch = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while batch.len() < 2 {
        assert!(std::time::Instant::now() < deadline, "the storage never answered");
        match answers.try_recv() {
            Ok(done) => batch.push(done),
            Err(_) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    event_dispatch::after_storage(&mut h.session, &mut h.host, batch);
    assert_eq!(*log.borrow(), ["banned true"]);
    assert_eq!(h.host.tasks_waiting(), 0);
}

#[test]
fn a_timed_out_task_logs_the_stack_it_ran_out_in() {
    let _short = dispatch::short_time_limit();
    let dir = TempDir::new("tasks-timeout-stack");
    let (mut h, mut answers) = with_storage(&dir.0);
    tasks::take_errors();
    start_stored(
        &mut h,
        "notes",
        r#"
        local function spin() while true do end end
        dlmp.async(function() dlmp.db.query_await("SELECT 1") spin() end)
        "#,
    )
    .expect("starts");
    settle(&mut h, &mut answers);
    let errors = tasks::take_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains(dispatch::TIME_LIMIT_ERROR) && errors[0].contains("in function 'spin'"),
        "{}",
        errors[0]
    );
}

#[test]
fn a_sign_in_task_never_resumes_once_its_connection_ended_though_the_event_waits_in_the_queue() {
    let dir = TempDir::new("tasks-auth-unseen-end");
    let (mut h, mut answers, log) = auth_server(
        &dir.0,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(pending)
            local name = pending:name()
            dlmp.async(function()
                if name == "decided" then pending:accept() end
                dlmp.db.query_await("SELECT 1")
                probe(name .. " resumed")
            end)
        end)
        "#,
    );
    let (undecided, decided) = (addr(1), addr(2));
    secret_of(&hello(&mut h, undecided, "undecided"));
    secret_of(&hello(&mut h, decided, "decided"));
    // Both connections end, and their events stay queued, as past the events a pass dispatches.
    h.session.closed(undecided);
    h.session.closed(decided);
    let mut batch = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while batch.len() < 2 {
        assert!(std::time::Instant::now() < deadline, "the storage never answered");
        match answers.try_recv() {
            Ok(done) => batch.push(done),
            Err(_) => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    let first = batch.remove(0);
    let mut api = h.session.api();
    h.host.with_api(&mut api, |host| host.deliver_storage(vec![first]));
    let second = batch.remove(0);
    let mut api = h.session.api();
    h.host.with_api(&mut api, |host| host.deliver_storage(vec![second]));
    assert_eq!(
        *log.borrow(),
        ["decided resumed"],
        "a task goes on after the resource's own decision"
    );
    assert_eq!(h.host.tasks_waiting(), 0);
}

#[test]
fn a_segment_past_its_deadline_between_checks_fails_at_its_next_wait_with_the_stack() {
    let dir = TempDir::new("tasks-late-wait");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        local function heavy() return #string.rep("ab", 1 << 24, ",") end
        local function next_wait() dlmp.db.query_await("SELECT 2") end
        dlmp.async(function()
            dlmp.db.query_await("SELECT 1")
            probe("heavy " .. heavy())
            next_wait()
            probe("never")
        end)
        "#,
    )
    .expect("starts");
    tasks::take_errors();
    // One library call outlasts the resume's budget without reaching a hook check.
    let _tight = dispatch::test_time_limit(Duration::from_millis(1));
    settle(&mut h, &mut answers);
    assert_eq!(log.borrow().len(), 1, "{:?}", log.borrow());
    let errors = tasks::take_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains(dispatch::TIME_LIMIT_ERROR) && errors[0].contains("in function 'next_wait'"),
        "{}",
        errors[0]
    );
    assert_eq!(h.host.storage_pending(), 0, "nothing was queued past the deadline");
}

#[test]
fn a_request_built_past_the_deadline_is_not_queued() {
    let dir = TempDir::new("tasks-late-build");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        -- 256 statements of 256 parameters of 1 KiB: building the request copies 64 MiB.
        local value, params, statements = string.rep("x", 1024), {}, {}
        for i = 1, 256 do params[i] = value end
        for i = 1, 256 do statements[i] = { "INSERT INTO notes (text) VALUES (?)", params } end
        local function write()
            local ok = dlmp.db.transaction_await(statements)
            return ok
        end
        dlmp.async(function()
            dlmp.db.query_await("SELECT 1")
            write()
            probe("never")
        end)
        "#,
    )
    .expect("starts");
    tasks::take_errors();
    let _tight = dispatch::test_time_limit(Duration::from_millis(1));
    settle(&mut h, &mut answers);
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
    let errors = tasks::take_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains(dispatch::TIME_LIMIT_ERROR) && errors[0].contains("in function 'write'"),
        "{}",
        errors[0]
    );
    assert_eq!(h.host.storage_pending(), 0, "the transaction was not queued");
}

#[test]
fn a_failed_write_of_a_sign_in_task_dropped_on_its_answer_is_logged() {
    let dir = TempDir::new("tasks-auth-failed-write");
    let (mut h, mut answers, _) = auth_server(
        &dir.0,
        r#"dlmp.add_event_handler("player_auth", dlmp.root, function()
            dlmp.async(function() dlmp.db.exec_await("INSERT INTO nowhere VALUES (1)") end)
        end)"#,
    );
    let a = addr(1);
    secret_of(&hello(&mut h, a, "neo"));
    h.session.closed(a); // its event stays queued
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let done = loop {
        if let Ok(done) = answers.try_recv() {
            break done;
        }
        assert!(std::time::Instant::now() < deadline, "the storage never answered");
        std::thread::sleep(Duration::from_millis(1));
    };
    crate::resource::host::take_unanswered_failures();
    let mut api = h.session.api();
    h.host.with_api(&mut api, |host| host.deliver_storage(vec![done]));
    let failures = crate::resource::host::take_unanswered_failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("no such table: nowhere"), "{}", failures[0]);
    assert_eq!(h.host.tasks_waiting(), 0);
}

// The same requests through callbacks and through a task; each side logs what it got, its own prefix masked.
const BOTH_WAYS: &str = r#"
    local p = dlmp.db.backend == "postgres" and function(i) return "$" .. i end or function() return "?" end
    local insert = "INSERT INTO notes (text) VALUES (" .. p(1) .. ")"
    local select = "SELECT text FROM notes WHERE text LIKE " .. p(1) .. " ORDER BY text"
    local function render(side, a, b)
        local shown
        if type(a) == "table" then
            local texts = {}
            for _, row in ipairs(a) do texts[#texts + 1] = row.text end
            shown = "rows " .. table.concat(texts, ",")
        else
            shown = tostring(a)
        end
        return (shown .. " " .. tostring(b)):gsub(side .. "%-", "x-")
    end
    local function steps(side)
        return {
            { "exec", insert, { side .. "-a" } },
            { "exec", insert, { side .. "-a" } },
            { "transaction", { { insert, { side .. "-b" } }, { insert, { side .. "-c" } } } },
            { "transaction", { { insert, { side .. "-d" } }, { insert, { side .. "-b" } } } },
            { "query", select, { side .. "-%" } },
            { "query", "SELECT nope FROM notes" },
            { "exec", "BEGIN" },
        }
    end
    local function call(kind, a, b, callback)
        if kind == "transaction" then
            return dlmp.db.transaction(a, callback)
        end
        return dlmp.db[kind](a, b, callback)
    end
    local function by_callbacks(list, i)
        local step = list[i]
        if not step then return end
        call(step[1], step[2], step[3], function(a, b)
            probe("cb " .. i .. " " .. render("cb", a, b))
            by_callbacks(list, i + 1)
        end)
    end
    dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
        by_callbacks(steps("cb"), 1)
        dlmp.async(function()
            for i, step in ipairs(steps("aw")) do
                local kind = step[1]
                local a, b
                if kind == "transaction" then
                    a, b = dlmp.db.transaction_await(step[2])
                else
                    a, b = dlmp.db[kind .. "_await"](step[2], step[3])
                end
                probe("aw " .. i .. " " .. render("aw", a, b))
            end
        end)
    end)
"#;

fn callbacks_and_tasks_get_the_same_answers(
    mut h: Harness,
    mut answers: tokio::sync::mpsc::UnboundedReceiver<Completion>,
    notes: &str,
) {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let probe_log = log.clone();
    h.run_in_dispatch(|host| {
        host.start_resource_with_storage(
            "both",
            vec![("server.lua".into(), BOTH_WAYS.into())],
            vec![crate::storage::Migration::new("001.sql".into(), notes.into())],
            |lua| {
                let l = probe_log.clone();
                let probe = lua
                    .create_function(move |_, s: String| {
                        l.borrow_mut().push(s);
                        Ok(())
                    })
                    .expect("probe");
                lua.globals().set("probe", probe).expect("set probe");
            },
        )
    })
    .0
    .expect("starts");
    settle(&mut h, &mut answers);
    let log = log.borrow();
    let side = |prefix: &str| -> Vec<String> {
        log.iter()
            .filter_map(|line| line.strip_prefix(prefix).map(str::to_string))
            .collect()
    };
    let (by_callbacks, by_task) = (side("cb "), side("aw "));
    assert_eq!(by_callbacks.len(), 7, "{log:?}");
    assert_eq!(by_callbacks, by_task);
    assert!(by_callbacks[0].starts_with("1 1 nil"), "{by_callbacks:?}");
    assert!(by_callbacks[1].starts_with("2 nil "), "{by_callbacks:?}");
    assert!(by_callbacks[2].starts_with("3 true nil"), "{by_callbacks:?}");
    assert!(by_callbacks[3].starts_with("4 nil statement 2:"), "{by_callbacks:?}");
    assert!(
        by_callbacks[4].starts_with("5 rows x-a,x-b,x-c nil"),
        "{by_callbacks:?}"
    );
    assert!(by_callbacks[5].starts_with("6 nil "), "{by_callbacks:?}");
    assert!(by_callbacks[6].contains("not allowed"), "{by_callbacks:?}");
}

#[test]
fn on_sqlite_callbacks_and_tasks_get_the_same_answers() {
    let dir = TempDir::new("tasks-both-ways");
    let (h, answers) = with_storage(&dir.0);
    callbacks_and_tasks_get_the_same_answers(
        h,
        answers,
        "CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT NOT NULL UNIQUE);",
    );
}

#[test]
#[ignore = "needs a PostgreSQL server in DLMP_TEST_POSTGRES"]
fn on_postgres_callbacks_and_tasks_get_the_same_answers() {
    let (h, answers) = super::storage_runtime::with_postgres(&["both"]);
    callbacks_and_tasks_get_the_same_answers(
        h,
        answers,
        "CREATE TABLE notes (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, text text NOT NULL UNIQUE);",
    );
}

#[test]
#[ignore = "needs a MySQL or MariaDB server in DLMP_TEST_MYSQL"]
fn on_mysql_callbacks_and_tasks_get_the_same_answers() {
    let (h, answers) = super::storage_runtime::with_mysql(&["both"]);
    callbacks_and_tasks_get_the_same_answers(
        h,
        answers,
        "CREATE TABLE notes (id BIGINT AUTO_INCREMENT PRIMARY KEY, text VARCHAR(100) NOT NULL UNIQUE);",
    );
}

#[test]
fn a_sleep_resumes_its_task_in_the_timer_step_its_time_comes() {
    let mut h = Harness::new();
    let base = h.session.now();
    let (_, log) = super::start_with_probe(
        &mut h,
        "naps",
        r##"
        dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
            dlmp.async(function()
                probe("slept " .. select("#", dlmp.sleep(200)) .. " at " .. dlmp.uptime_ms() .. " in "
                    .. tostring(dlmp.event_name))
                dlmp.sleep(-5)
                probe("short at " .. dlmp.uptime_ms())
            end)
            dlmp.async(function()
                dlmp.sleep(400)
                probe("long at " .. dlmp.uptime_ms())
            end)
            dlmp.async(function()
                dlmp.sleep(300)
                probe("middle at " .. dlmp.uptime_ms())
            end)
        end)
        "##,
    );
    assert_eq!(h.host.tasks_waiting(), 3);
    assert_eq!(h.host.next_timer_deadline(), Some(base + Duration::from_millis(200)));
    h.tick_timers(base + Duration::from_millis(199));
    assert!(log.borrow().is_empty(), "not before its time");
    h.tick_timers(base + Duration::from_millis(200));
    assert_eq!(*log.borrow(), ["slept 0 at 200 in nil"]);
    // A wait below the timer floor is raised to it.
    assert_eq!(h.host.next_timer_deadline(), Some(base + Duration::from_millis(250)));
    // A stalled loop wakes every task whose time passed, earliest first.
    h.tick_timers(base + Duration::from_millis(500));
    assert_eq!(
        *log.borrow(),
        ["slept 0 at 200 in nil", "short at 500", "middle at 500", "long at 500"]
    );
    assert_eq!(h.host.tasks_waiting(), 0);
    assert_eq!(h.host.next_timer_deadline(), None);
}

#[test]
fn a_stop_drops_a_sleeping_task_and_its_wake() {
    let mut h = Harness::new();
    let base = h.session.now();
    let (id, log) = super::start_with_probe(
        &mut h,
        "naps",
        r#"
        dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
            dlmp.async(function()
                dlmp.sleep(100)
                probe("woke")
            end)
        end)
        "#,
    );
    assert_eq!(h.host.tasks_waiting(), 1);
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stops");
    assert_eq!(h.host.tasks_waiting(), 0);
    assert_eq!(h.host.next_timer_deadline(), None, "nothing wakes the loop for it");
    h.tick_timers(base + Duration::from_millis(100));
    assert!(log.borrow().is_empty(), "a stopped resource's task never resumes");
}

#[test]
fn a_sleep_outside_a_task_raises_and_waits_for_nothing() {
    let mut h = Harness::new();
    let (_, log) = super::start_with_probe(
        &mut h,
        "naps",
        r#"
        local ok, err = pcall(dlmp.sleep, 100)
        probe(tostring(ok) .. " " .. tostring(err))
        dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
            local ok, err = pcall(dlmp.sleep, 100)
            probe(tostring(ok) .. " " .. tostring(err))
        end)
        "#,
    );
    let raised = "false dlmp.sleep can suspend only inside a dlmp.async task";
    assert_eq!(log.borrow().len(), 2);
    assert!(
        log.borrow().iter().all(|line| line.starts_with(raised)),
        "{:?}",
        log.borrow()
    );
    assert_eq!(h.host.next_timer_deadline(), None);
}

#[test]
fn a_sleeping_sign_in_task_leaves_with_its_connection_and_wakes_nothing() {
    let dir = TempDir::new("tasks-auth-sleep");
    let (mut h, _answers, log) = auth_server(
        &dir.0,
        r#"
        dlmp.add_event_handler("player_auth", dlmp.root, function(pending)
            dlmp.async(function()
                dlmp.sleep(100)
                probe("woke " .. tostring(pending:accept()))
            end)
        end)
        "#,
    );
    let base = h.session.now();
    secret_of(&hello(&mut h, addr(1), "quits"));
    assert_eq!(h.host.tasks_waiting(), 1);
    closed(&mut h, addr(1));
    assert_eq!(h.host.tasks_waiting(), 0, "dropped with its connection");
    assert_eq!(h.host.next_timer_deadline(), None, "its sleep went with it");
    h.tick_timers(base + Duration::from_millis(100));
    assert!(log.borrow().is_empty());
}

#[test]
fn a_task_that_runs_starts_no_task_past_the_limit() {
    let dir = TempDir::new("tasks-nested-limit");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (_, log) = start_stored(
        &mut h,
        "notes",
        r#"
        local function wait() dlmp.db.query_await("SELECT 1") end
        for _ = 1, 255 do assert(dlmp.async(wait)) end
        assert(dlmp.async(function()
            local ok, err = dlmp.async(wait)
            probe(tostring(ok) .. " " .. tostring(err))
            wait()
        end))
        "#,
    )
    .expect("starts");
    assert_eq!(
        *log.borrow(),
        ["nil 256 tasks are already waiting"],
        "the task that starts it waits next and counts already"
    );
    assert_eq!(h.host.tasks_waiting(), 256);
    settle(&mut h, &mut answers);
}

#[test]
fn a_task_keeps_the_share_of_its_auth_requests_address_after_a_wait() {
    let dir = TempDir::new("tasks-address");
    let (mut h, mut answers) = with_storage(&dir.0);
    let (secrets, _worker) = crate::secrets::Secrets::new([7; 32]);
    h.host.set_secrets(secrets);
    let (id, log) = start_stored(
        &mut h,
        "accounts",
        r#"
        function sign_in()
            assert(dlmp.async(function()
                dlmp.db.query_await("SELECT 1")
                local ok, err = dlmp.hash_password("correct horse", function() end)
                probe(tostring(ok) .. " " .. tostring(err))
            end))
        end
        "#,
    )
    .expect("starts");
    // Three sign-ins of one address start while its auth request runs, and hash after their lookup.
    h.host.registries.borrow_mut().auth_address = Some(std::net::IpAddr::from([10, 0, 0, 9]));
    for _ in 0..3 {
        h.host.vm_of(id).expect("vm").load("sign_in()").exec().expect("sign in");
    }
    h.host.registries.borrow_mut().auth_address = None;
    settle(&mut h, &mut answers);
    assert_eq!(
        *log.borrow(),
        [
            "true nil",
            "true nil",
            "nil this address has too many password requests waiting"
        ]
    );
}
