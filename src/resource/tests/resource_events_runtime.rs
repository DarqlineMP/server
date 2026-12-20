use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use super::super::{ResourceError, ResourceHost, ResourceId, StartSpec};
use crate::test_support::{Harness, TempDir};

type Log = Rc<RefCell<Vec<String>>>;

/// Starts an in-memory resource with dependencies, exports and events, whose `probe(text)` appends to `log`.
fn start(
    host: &mut ResourceHost,
    log: &Log,
    name: &str,
    code: &str,
    deps: &[&str],
    exports: &[&str],
    events: &[&str],
) -> Result<ResourceId, ResourceError> {
    let probe_log = log.clone();
    let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect();
    host.start_resource_with(
        name,
        vec![("server.lua".into(), code.into())],
        StartSpec {
            dependencies: strings(deps),
            exports: strings(exports),
            events: strings(events),
            ..StartSpec::default()
        },
        move |lua| {
            let l = probe_log.clone();
            let probe = lua
                .create_function(move |_, text: String| {
                    l.borrow_mut().push(text);
                    Ok(())
                })
                .expect("probe");
            lua.globals().set("probe", probe).expect("set probe");
        },
    )
}

fn run(host: &ResourceHost, id: ResourceId, code: &str) {
    host.vm_of(id).expect("vm").load(code).exec().expect("run");
}

fn taken(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn handlers_run_by_priority_then_registration_before_the_trigger_returns() {
    let mut host = ResourceHost::new();
    let log = Log::default();
    let publisher = start(
        &mut host,
        &log,
        "pub",
        r#"
            dlmp.add_event_handler("pub:ping", dlmp.resource_root, function(n) probe("own " .. n) end)
            function fire()
                probe("before")
                dlmp.trigger_event("ping", 7)
                probe("after")
                return tostring(dlmp.event_name) .. " " .. tostring(dlmp.source) .. " " .. tostring(dlmp.this_resource)
            end
        "#,
        &[],
        &["fire"],
        &["ping"],
    )
    .expect("pub");
    let source = format!("resource_root:{}", publisher.0);
    start(
        &mut host,
        &log,
        "a",
        &format!(
            r#"
            dlmp.add_event_handler("pub:ping", dlmp.root, function(n)
                probe("a " .. n .. " " .. dlmp.event_name .. " " .. tostring(dlmp.source) .. " "
                    .. tostring(dlmp.this_resource == dlmp.resource and tostring(dlmp.source) == "{source}"))
            end)
            "#
        ),
        &["pub"],
        &[],
        &[],
    )
    .expect("a");
    let b = start(
        &mut host,
        &log,
        "b",
        r#"
            local pub = dlmp.import("pub")
            dlmp.add_event_handler("pub:ping", dlmp.root, function() probe("b low") end, { priority = "low" })
            dlmp.add_event_handler("pub:ping", dlmp.root, function() probe("b high") end, { priority = "high" })
            dlmp.add_event_handler("pub:ping", dlmp.resource_root, function() probe("b's own root") end)
            function call_fire() return pub.fire() end
        "#,
        &["pub"],
        &["call_fire"],
        &[],
    )
    .expect("b");

    run(&host, publisher, "assert(fire() == 'nil nil nil')");
    assert_eq!(
        taken(&log),
        [
            "before",
            "b high",
            "own 7",
            &format!("a 7 pub:ping {source} true"),
            "b low",
            "after"
        ],
        "high first, then registration order across resources; a handler on another resource root does not hear it"
    );

    // Raised inside an export call, the publisher's own handler re-enters its VM, which gets its context back.
    assert!(super::eval_bool(
        &host,
        b,
        &format!("return call_fire() == 'nil nil resource:{}'", publisher.0)
    ));
    assert_eq!(taken(&log).len(), 6);
}

#[test]
fn arguments_are_copied_as_plain_data_for_each_handler() {
    let mut host = ResourceHost::new();
    let log = Log::default();
    let publisher = start(&mut host, &log, "pub", "", &[], &[], &["data"]).expect("pub");
    for name in ["a", "b"] {
        start(
            &mut host,
            &log,
            name,
            &format!(
                r#"
                dlmp.add_event_handler("pub:data", dlmp.root, function(t, gap, s, f)
                    probe("{name} " .. t.inner.n .. " " .. tostring(gap) .. " " .. s .. " " .. f .. " " .. #t.list)
                    t.inner.n = 99
                    t.list[4] = "added"
                end)
                "#
            ),
            &["pub"],
            &[],
            &[],
        )
        .expect("subscriber");
    }

    run(
        &host,
        publisher,
        r#"
            local t = { inner = { n = 1 }, list = { 1, 2, 3 } }
            dlmp.trigger_event("data", t, nil, "text", 2.5)
            assert(t.inner.n == 1 and #t.list == 3, "the publisher's table is its own")
        "#,
    );
    assert_eq!(
        taken(&log),
        ["a 1 nil text 2.5 3", "b 1 nil text 2.5 3"],
        "every handler gets its own copy"
    );

    for bad in [
        "dlmp.trigger_event('data', function() end)",
        "dlmp.trigger_event('data', dlmp.root)",
        "local t = {} t.t = t dlmp.trigger_event('data', t)",
    ] {
        assert!(
            super::eval_bool(&host, publisher, &format!("return not pcall(function() {bad} end)")),
            "{bad} raises in the publisher"
        );
    }
    assert!(taken(&log).is_empty(), "no handler ran for refused arguments");
}

#[test]
fn a_failing_handler_is_logged_and_neither_the_others_nor_the_publisher_stop() {
    let mut host = ResourceHost::new();
    let log = Log::default();
    let publisher = start(&mut host, &log, "pub", "", &[], &[], &["ping"]).expect("pub");
    start(
        &mut host,
        &log,
        "broken",
        r#"dlmp.add_event_handler("pub:ping", dlmp.root, function() error("boom") end)"#,
        &["pub"],
        &[],
        &[],
    )
    .expect("broken");
    start(
        &mut host,
        &log,
        "fine",
        r#"dlmp.add_event_handler("pub:ping", dlmp.root, function() probe("fine") return false end)"#,
        &["pub"],
        &[],
        &[],
    )
    .expect("fine");

    run(
        &host,
        publisher,
        r##"
            local results = select("#", dlmp.trigger_event("ping"))
            probe("after " .. results)
        "##,
    );
    assert_eq!(
        taken(&log),
        ["fine", "after 0"],
        "the call returns nothing, whatever the handlers did"
    );
}

#[test]
fn subscribing_follows_the_dependencies_and_the_declared_events() {
    let mut host = ResourceHost::new();
    let log = Log::default();
    let publisher = start(
        &mut host,
        &log,
        "pub",
        r#"
            local ok, err = dlmp.add_event_handler("pub:nope", dlmp.resource_root, function() end)
            probe("own undeclared " .. tostring(ok) .. " " .. tostring(err ~= nil))
        "#,
        &[],
        &[],
        &["ping"],
    )
    .expect("pub");
    let dependent = start(&mut host, &log, "dependent", "", &["pub"], &[], &[]).expect("dependent");
    let stranger = start(&mut host, &log, "stranger", "", &[], &[], &[]).expect("stranger");
    assert_eq!(taken(&log), ["own undeclared nil true"]);

    let subscribes = |host: &ResourceHost, id, event: &str| {
        super::eval_bool(
            host,
            id,
            &format!("return dlmp.add_event_handler('{event}', dlmp.root, function() end) == true"),
        )
    };
    assert!(subscribes(&host, dependent, "pub:ping"));
    assert!(
        !subscribes(&host, dependent, "pub:pong"),
        "an event the running publisher does not declare"
    );
    assert!(
        !subscribes(&host, stranger, "pub:ping"),
        "a publisher that is not a dependency"
    );
    assert!(!subscribes(&host, dependent, "ping"), "an unknown built-in name");
    assert!(
        super::eval_bool(
            &host,
            publisher,
            "return not pcall(dlmp.trigger_event, 'pong') and not pcall(dlmp.trigger_event, 'pub:ping')"
        ),
        "a publisher raises only its declared events, by their short names"
    );

    host.stop_resource(publisher).expect("stop pub");
    assert!(
        subscribes(&host, dependent, "pub:pong"),
        "while the publisher is down, the name cannot be checked against its manifest"
    );
    assert!(
        !subscribes(&host, dependent, "pub:Pong"),
        "a name no manifest can declare is refused while the publisher is down"
    );
}

fn write_resource(root: &Path, name: &str, manifest_tail: &str, code: &str) -> std::path::PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("make resource dir");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"library\"\n\n[server]\nscripts = [\"s.lua\"]\n{manifest_tail}"),
    )
    .expect("write manifest");
    std::fs::write(dir.join("s.lua"), code).expect("write script");
    dir
}

#[test]
fn a_subscription_outlives_a_reload_of_the_publisher_and_goes_with_its_subscriber() {
    let root = TempDir::new("resource-events-reload");
    let publisher = write_resource(
        &root.0,
        "pub",
        "exports = [\"heard\", \"heard_count\"]\nevents = [\"ping\"]\n",
        "local count = 0\nfunction heard() count = count + 1 end\nfunction heard_count() return count end\n",
    );
    let subscriber = write_resource(
        &root.0,
        "sub",
        "dependencies = [\"pub\"]\n",
        "local pub = dlmp.import('pub')\ndlmp.add_event_handler('pub:ping', dlmp.root, function() pub.heard() end)\n",
    );
    let mut host = ResourceHost::new();
    let first = host.start_resource_from_dir(&publisher).expect("pub starts");
    let sub = host.start_resource_from_dir(&subscriber).expect("sub starts");
    run(&host, first, "dlmp.trigger_event('ping')");
    assert!(super::eval_bool(&host, first, "return heard_count() == 1"));

    let second = host.reload_resource(first).expect("pub reloads");
    run(&host, second, "dlmp.trigger_event('ping')");
    assert!(
        super::eval_bool(&host, second, "return heard_count() == 1"),
        "the subscription hears the new run of the publisher"
    );

    let sub = host.reload_resource(sub).expect("sub reloads");
    run(&host, second, "dlmp.trigger_event('ping')");
    assert!(
        super::eval_bool(&host, second, "return heard_count() == 2"),
        "the reloaded subscriber hears it once: its old handler went with its old run"
    );

    host.stop_resource(sub).expect("stop sub");
    run(&host, second, "dlmp.trigger_event('ping')");
    assert!(
        super::eval_bool(&host, second, "return heard_count() == 2"),
        "a stop revokes the subscription"
    );
}

#[test]
fn events_and_export_calls_nest_up_to_one_cap() {
    let mut host = ResourceHost::new();
    let log = Log::default();
    let publisher = start(
        &mut host,
        &log,
        "pub",
        "function again() dlmp.trigger_event('echo') end",
        &[],
        &["again"],
        &["echo"],
    )
    .expect("pub");
    let sub = start(
        &mut host,
        &log,
        "sub",
        r#"
            local pub = dlmp.import("pub")
            runs = 0
            dlmp.add_event_handler("pub:echo", dlmp.root, function()
                runs = runs + 1
                local ok, err = pcall(pub.again)
                if not ok then capped = tostring(err) end
            end)
        "#,
        &["pub"],
        &[],
        &[],
    )
    .expect("sub");

    run(&host, publisher, "again()");
    assert!(
        super::eval_bool(
            &host,
            sub,
            "return runs == 8 and capped:find('nesting exceeded 16', 1, true) ~= nil"
        ),
        "every round adds an event and an export call to one count of 16"
    );
}

#[test]
fn a_publisher_whose_time_runs_out_in_a_handler_fails_and_the_rest_do_not_run() {
    let _limit = crate::resource::dispatch::short_time_limit();
    let mut h = Harness::new();
    let log = Log::default();
    let started = h.run_in_dispatch(|host| {
        start(
            host,
            &log,
            "pub",
            r#"
                dlmp.set_timer(50, 1, function()
                    probe("start")
                    dlmp.trigger_event("ping")
                    probe("survived")
                end)
            "#,
            &[],
            &[],
            &["ping"],
        )?;
        start(
            host,
            &log,
            "slow",
            r#"dlmp.add_event_handler("pub:ping", dlmp.root, function() while true do end end)"#,
            &["pub"],
            &[],
            &[],
        )?;
        start(
            host,
            &log,
            "late",
            r#"dlmp.add_event_handler("pub:ping", dlmp.root, function() probe("late") end)"#,
            &["pub"],
            &[],
            &[],
        )
    });
    started.0.expect("resources start");

    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(70));
    assert_eq!(
        taken(&log),
        ["start"],
        "the slow handler ran out the publisher's time: the publisher failed and the late handler never ran"
    );
}

#[test]
fn events_raised_in_the_publishers_stop_reach_every_subscriber_after_it_on_their_own_time() {
    let _limit = crate::resource::dispatch::short_time_limit();
    let mut h = Harness::new();
    let log = Log::default();
    // `save` takes 15 ms, so ten of them would spend the 50 ms of the publisher's stop three times over.
    let slow_log = log.clone();
    let started = h.run_in_dispatch(|host| {
        let publisher = start(
            host,
            &log,
            "pub",
            r#"
                dlmp.add_event_handler("resource_stop", dlmp.resource_root, function()
                    probe("stop begins")
                    for id = 1, 10 do
                        dlmp.trigger_event("logout", id)
                    end
                    probe("stop ends")
                end)
            "#,
            &[],
            &[],
            &["logout"],
        )?;
        host.start_resource_with(
            "save",
            vec![(
                "server.lua".into(),
                r#"dlmp.add_event_handler("pub:logout", dlmp.root, function(id) save(id) end)"#.into(),
            )],
            super::super::StartSpec {
                dependencies: vec!["pub".into()],
                ..super::super::StartSpec::default()
            },
            move |lua| {
                let l = slow_log.clone();
                let save = lua
                    .create_function(move |_, id: i64| {
                        std::thread::sleep(Duration::from_millis(15));
                        l.borrow_mut().push(format!("saved {id}"));
                        Ok(())
                    })
                    .expect("save");
                lua.globals().set("save", save).expect("set save");
            },
        )?;
        Ok::<_, ResourceError>(publisher)
    });
    let publisher = started.0.expect("resources start");

    h.run_in_dispatch(|host| host.stop_resource(publisher))
        .0
        .expect("stops");
    let mut expected = vec!["stop begins".to_string(), "stop ends".to_string()];
    expected.extend((1..=10).map(|id| format!("saved {id}")));
    assert_eq!(taken(&log), expected);
}

#[test]
fn a_stopping_resource_queues_a_bounded_number_of_events() {
    let mut h = Harness::new();
    let log = Log::default();
    let started = h.run_in_dispatch(|host| {
        let publisher = start(
            host,
            &log,
            "pub",
            r#"
                dlmp.add_event_handler("resource_stop", dlmp.resource_root, function()
                    local queued = 0
                    for _ = 1, 5000 do
                        if pcall(dlmp.trigger_event, "e") then
                            queued = queued + 1
                        end
                    end
                    probe("queued " .. queued)
                end)
            "#,
            &[],
            &[],
            &["e"],
        )?;
        start(
            host,
            &log,
            "sub",
            r#"COUNT = 0 dlmp.add_event_handler("pub:e", dlmp.root, function() COUNT = COUNT + 1 end)"#,
            &["pub"],
            &[],
            &[],
        )?;
        Ok::<_, ResourceError>(publisher)
    });
    let publisher = started.0.expect("resources start");
    h.run_in_dispatch(|host| host.stop_resource(publisher))
        .0
        .expect("stops");
    assert_eq!(taken(&log), ["queued 4096"]);
    let sub = h.run_in_dispatch(|host| host.resource_id("sub")).0.expect("sub runs");
    let count: i64 = h
        .run_in_dispatch(|host| host.vm_of(sub).expect("vm").globals().get("COUNT"))
        .0
        .expect("count");
    assert_eq!(count, 4096);
}
