use std::time::{Duration, Instant};

use mlua::Lua;
use tracing_subscriber::layer::SubscriberExt;

use super::super::{ResourceHost, StartSpec};
use crate::devkit::logs::LogBuffer;
use crate::test_support::Harness;

// Several scheduler time slices (about 16 ms on Windows) long, so a fast call that is preempted once still reads as fast.
const SPIN: Duration = Duration::from_millis(100);
const SLOW: Duration = Duration::from_millis(50);

// `spin()`: holds the calling Lua for `SPIN`, as slow work would.
fn with_spin(lua: &Lua) {
    let spin = lua
        .create_function(|_, ()| {
            let until = Instant::now() + SPIN;
            while Instant::now() < until {
                std::hint::spin_loop();
            }
            Ok(())
        })
        .expect("create spin");
    lua.globals().set("spin", spin).expect("set spin");
}

#[test]
fn a_slow_handler_is_named_in_perf_and_logged() {
    let mut h = Harness::new();
    h.host.set_slow_lua_call(Some(SLOW));
    let log = LogBuffer::new(16);
    let subscriber = tracing_subscriber::registry().with(log.clone());
    tracing::subscriber::with_default(subscriber, || {
        h.run_in_dispatch(|host| {
            let script = "dlmp.add_event_handler('resource_start', dlmp.resource_root, function()\n\
                          \x20   spin()\n\
                          end)\n";
            host.start_resource("slow", vec![("server.lua".into(), script.into())], with_spin)
                .expect("starts");
        });
    });

    let times = h.host.take_lua_times();
    let slow = times.resources.iter().find(|r| r.resource == "slow").expect("ran Lua");
    assert_eq!(
        (slow.calls, slow.slow),
        (2, 1),
        "the load and the handler, which was slow"
    );
    assert!(slow.total >= SPIN && slow.max >= SPIN, "{slow:?}");
    let call = &times.slowest[0];
    assert_eq!(
        (
            call.resource.as_str(),
            call.kind,
            call.name.as_str(),
            call.at.as_deref()
        ),
        ("slow", "event", "resource_start", Some("slow/server.lua:1"))
    );
    assert!(call.took >= SPIN, "{call:?}");
    assert_eq!(times.slowest[1].kind, "load");

    let (lines, _) = log.after(0);
    let warned: Vec<&String> = lines
        .iter()
        .map(|l| &l.text)
        .filter(|t| t.starts_with("slow Lua call"))
        .collect();
    assert_eq!(warned.len(), 1, "{lines:?}");
    assert!(
        warned[0].starts_with("slow Lua call: event 'resource_start' at slow/server.lua:1 took ")
            && warned[0].ends_with(" ms resource=slow"),
        "{}",
        warned[0]
    );

    assert!(
        h.host.take_lua_times().resources.is_empty(),
        "the next window starts empty"
    );
}

#[test]
fn an_export_counts_for_its_own_resource_and_not_for_the_caller() {
    let mut host = ResourceHost::new();
    host.start_resource_with(
        "lib",
        vec![("server.lua".into(), "function work() spin() end\n".into())],
        StartSpec {
            exports: vec!["work".into()],
            ..StartSpec::default()
        },
        with_spin,
    )
    .expect("lib starts");
    host.start_resource_with(
        "caller",
        vec![(
            "server.lua".into(),
            "dlmp.add_event_handler('resource_start', dlmp.resource_root, function() dlmp.import('lib').work() end)\n"
                .into(),
        )],
        StartSpec {
            dependencies: vec!["lib".into()],
            ..StartSpec::default()
        },
        |_| {},
    )
    .expect("caller starts");

    let times = host.take_lua_times();
    let total = |name: &str| {
        times
            .resources
            .iter()
            .find(|r| r.resource == name)
            .map(|r| r.total)
            .expect("ran Lua")
    };
    assert!(total("lib") >= SPIN, "{times:?}");
    assert!(
        total("caller") < SPIN,
        "the export's time is not the caller's: {times:?}"
    );
    let call = &times.slowest[0];
    assert_eq!(
        (
            call.resource.as_str(),
            call.kind,
            call.name.as_str(),
            call.at.as_deref()
        ),
        ("lib", "export", "work", Some("lib/server.lua:1"))
    );
}
