//! Host tests: lifecycle dispatch, registry cleanup on stop,
//! resource timer semantics, event bus addressing (propagation + priority), sandbox
//! baseline and fail-closed startup. Pure Rust, no sockets, no real sleeping —
//! time moves only with the session's step time.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::bindings::{BUILTIN_EVENTS, REFUSABLE_EVENTS};
use super::handles::PLAYER_TWINS;
use super::{ResourceHost, ResourceId};
use crate::test_support::{Harness, addr, connect, drain};

/// Starts an in-memory resource with a Rust `probe(tag)` observation function
/// injected before the scripts run. The start runs in a dispatch of `h`, as the server boots its resources. The probe log
/// outlives the VM, so stop-path behavior stays observable after the resource is gone.
fn start_with_probe(h: &mut Harness, name: &str, script: &str) -> (ResourceId, Rc<RefCell<Vec<String>>>) {
    h.run_in_dispatch(|host| start_probed(host, name, script)).0
}

/// `start_with_probe` for a caller already inside `Harness::run_in_dispatch`.
fn start_probed(host: &mut ResourceHost, name: &str, script: &str) -> (ResourceId, Rc<RefCell<Vec<String>>>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let probe_log = log.clone();
    let id = host
        .start_resource(name, vec![("server.lua".into(), script.into())], |lua| {
            let l = probe_log.clone();
            lua.globals()
                .set(
                    "probe",
                    lua.create_function(move |_, s: String| {
                        l.borrow_mut().push(s);
                        Ok(())
                    })
                    .expect("create probe"),
                )
                .expect("set probe");
        })
        .expect("resource must start");
    (id, log)
}

fn eval_bool(host: &ResourceHost, id: ResourceId, code: &str) -> bool {
    host.vm_of(id).expect("vm").load(code).eval::<bool>().expect("eval")
}

#[test]
fn player_pause_hands_the_edge_and_is_paused_reads_the_state() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_pause", dlmp.root, function(p, paused)
                probe(p:id() .. " " .. tostring(paused) .. " " .. tostring(p:is_paused()))
            end)
            "#,
    );
    let spawn = h.session.api().spawn_point();
    h.session
        .api()
        .spawn_player(crate::sdk::PlayerId(0), spawn, 9, 1)
        .expect("spawn");
    h.session.handle(crate::protocol::Inbound::RequestSpawn, addr(1));
    h.session.handle(
        crate::protocol::Inbound::PlayerSync {
            seq: 1,
            frame: crate::protocol::Frame {
                paused: true,
                ..crate::protocol::Frame::default()
            },
        },
        addr(1),
    );
    for p in drain!(h.session, Pause) {
        h.run_in_dispatch(|h| h.dispatch_player_pause(p.player, p.paused));
    }
    assert_eq!(*log.borrow(), vec!["0 true true"]);
}

#[test]
fn player_voice_hands_the_edge_and_is_speaking_reads_the_state() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_voice", dlmp.root, function(p, speaking)
                probe(p:id() .. " " .. tostring(speaking) .. " " .. tostring(p:is_speaking()))
            end)
            "#,
    );
    h.run_in_dispatch(|h| h.dispatch_player_voice(crate::sdk::PlayerId(0), true));
    // No voice frame came: the state the method reads is the server's, not the event's.
    assert_eq!(*log.borrow(), vec!["0 true false"]);
}

#[test]
fn player_waypoint_hands_the_point_and_the_player_methods_read_and_set_it() {
    let mut h = Harness::new();
    crate::test_support::join(&mut h.session, addr(1));
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_waypoint", dlmp.root, function(p, x, y)
                local wx, wy = p:waypoint()
                probe(p:id() .. " " .. tostring(x) .. " " .. tostring(y) .. " " .. tostring(wx) .. " " .. tostring(wy))
            end)
            "#,
    );
    for (event_id, active) in [(1, 1), (2, 0)] {
        h.session.handle(
            crate::protocol::Inbound::PlayerWaypoint {
                event_id,
                active,
                pos: [12.5, -40.0],
            },
            addr(1),
        );
        for w in drain!(h.session, Waypoint) {
            h.run_in_dispatch(|h| h.dispatch_player_waypoint(w.player, w.pos));
        }
    }
    assert_eq!(*log.borrow(), vec!["0 12.5 -40.0 12.5 -40.0", "0 nil nil nil nil"]);

    let ok = h.run_in_dispatch(|h| {
        eval_bool(
            h,
            id,
            r#"
                local p = dlmp.get_player(0)
                local bad, err = p:set_waypoint(5000, 0)
                local set = p:set_waypoint(100, 200)
                local x, y = p:waypoint()
                local cleared = p:clear_waypoint()
                local none = p:waypoint()
                local landed = p:teleport({ x = 100, y = 200, ground = true })
                local no_z = pcall(p.teleport, p, { x = 100, y = 200 })
                return bad == nil and err ~= nil and set == true and x == 100 and y == 200 and cleared == true
                    and none == nil and landed == true and not no_z
            "#,
        )
    });
    assert!(ok.0, "waypoint methods and the ground teleport");
}

#[test]
fn manifest_is_strict_and_fail_closed() {
    use super::manifest::parse;

    let good = "name = \"demo\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"server.lua\"]\n";
    assert!(parse(good).is_ok());

    let library = "name = \"counter\"\ntype = \"library\"\n\n[server]\nscripts = [\"server.lua\"]\n";
    assert!(parse(library).is_ok());

    // Unknown field anywhere is a typo, not forward compatibility.
    let unknown = "name = \"demo\"\ntype = \"gamemode\"\nexports = []\n\n[server]\nscripts = [\"a.lua\"]\n";
    assert!(parse(unknown).is_err());

    let bad_type = "name = \"demo\"\ntype = \"map\"\n\n[server]\nscripts = [\"a.lua\"]\n";
    assert!(parse(bad_type).is_err());

    let no_scripts = "name = \"demo\"\ntype = \"gamemode\"\n\n[server]\nscripts = []\n";
    assert!(parse(no_scripts).is_err());

    let escape = "name = \"demo\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"../evil.lua\"]\n";
    assert!(parse(escape).is_err());

    // Events: short names of [a-z0-9_], 1..32 bytes, each once.
    let events = |list: &str| {
        parse(&format!(
            "name = \"accounts\"\ntype = \"library\"\n\n[server]\nscripts = [\"a.lua\"]\nevents = [{list}]\n"
        ))
    };
    assert!(events("\"login\", \"logout_2\"").is_ok());
    for list in [
        "\"\"",
        "\"Login\"",
        "\"accounts:login\"",
        "\"log-in\"",
        "\"login\", \"login\"",
        &format!("\"{}\"", "e".repeat(33)),
    ] {
        assert!(events(list).is_err(), "{list}");
    }

    // Storage: a list per known backend, of safe distinct paths, for a name that can be a file name.
    let stored = |name: &str, storage: &str| {
        parse(&format!(
            "name = \"{name}\"\ntype = \"library\"\n\n[server]\nscripts = [\"a.lua\"]\n\n{storage}"
        ))
    };
    for storage in [
        "[storage.migrations]\nsqlite = [\"m/001.sql\"]\n",
        "[storage.migrations]\npostgres = [\"m/001.sql\"]\n",
        "[storage.migrations]\nsqlite = [\"s/001.sql\"]\npostgres = [\"p/001.sql\"]\n",
        // One list of shared SQL for both products.
        "[storage.migrations]\nmysql = [\"m/001.sql\"]\nmariadb = [\"m/001.sql\"]\n",
    ] {
        assert!(stored("bank", storage).is_ok(), "{storage}");
    }
    for (name, storage) in [
        ("bank", "[storage.migrations]\nsqlite = []\n"),
        ("bank", "[storage.migrations]\nsqlite = [\"../001.sql\"]\n"),
        ("bank", "[storage.migrations]\nsqlite = [\"a.sql\", \"a.sql\"]\n"),
        (
            "bank",
            "[storage.migrations]\nsqlite = [\"a.sql\"]\npostgres = [\"/abs.sql\"]\n",
        ),
        ("bank", "[storage.migrations]\nmssql = [\"a.sql\"]\n"),
        ("bank", "[storage.migrations]\nmariadb = []\n"),
        ("bank", "[storage.migrations]\n"),
        ("bank", "[storage]\n"),
        ("Bank", "[storage.migrations]\nsqlite = [\"a.sql\"]\n"),
    ] {
        assert!(stored(name, storage).is_err(), "{name}: {storage}");
    }
}

#[test]
fn nested_watchdog_arm_restores_the_outer_deadline() {
    // A cross-VM export can re-enter the same VM (A -> A, or A -> B -> A). The
    // inner arm/drop must NOT disarm the outer callback's time guard - it saves
    // and restores the outer deadline instead of clearing it to None.
    use super::dispatch::Watchdog;
    use super::lua_time::Call;

    let wd = Watchdog::new();
    assert!(wd.deadline().is_none(), "starts disarmed");

    let outer = wd.arm(Call::load("outer.lua"));
    let outer_deadline = wd.deadline();
    assert!(outer_deadline.is_some(), "outer arms a deadline");

    {
        let inner = wd.arm(Call::load("inner.lua"));
        assert!(wd.deadline().is_some(), "inner arms its own deadline");
        drop(inner);
    }
    assert_eq!(
        wd.deadline(),
        outer_deadline,
        "dropping the inner scope restores the outer deadline, not None"
    );

    drop(outer);
    assert!(wd.deadline().is_none(), "the outermost scope disarms fully");
}

#[test]
fn lua_stub_lists_the_refusable_events_and_the_player_twins() {
    let stub = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/.types/dlmp.lua"))
        .expect("read the dlmp editor stub");
    let from = stub
        .find("---Every event that can be refused (")
        .expect("the refusable list");
    let list = &stub[from..from + stub[from..].find(") fails closed").expect("its end")];
    let mut listed: Vec<&str> = list.split('`').skip(1).step_by(2).collect();
    listed.sort_unstable();
    let mut refusable = REFUSABLE_EVENTS.to_vec();
    refusable.sort_unstable();
    assert_eq!(listed, refusable, "the stub's refusable list");
    assert!(refusable.iter().all(|e| BUILTIN_EVENTS.contains(e)));

    for (name, method) in PLAYER_TWINS {
        assert!(
            stub.contains(&format!("function Player:{method}(")),
            "Player:{method} undocumented"
        );
        let at = stub.find(&format!("function dlmp.{name}(")).expect("documented");
        let doc_start = stub[..at].rfind("\n\n").expect("a doc block");
        assert!(
            stub[doc_start..at].contains(&format!("---Same as `Player:{method}`.")),
            "dlmp.{name} points at Player:{method}"
        );
    }
}

#[test]
fn a_player_twin_acts_as_the_method_and_refuses_another_handle() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (id, _log) = start_with_probe(&mut h, "twins", "");
    let (result, _) = h.run_in_dispatch(|h| {
        h.vm_of(id)
            .expect("vm")
            .load(
                r#"
                local p = dlmp.get_player(0)
                local named = dlmp.set_player_name(p, "renamed")
                local pickup = dlmp.create_pickup({ model = 1240, x = 0, y = 0, z = 3 })
                local wrong = pcall(dlmp.set_player_name, pickup, "x")
                return tostring(named) .. " " .. p:name() .. " " .. tostring(wrong)
                "#,
            )
            .eval::<String>()
            .expect("eval")
    });
    assert_eq!(result, "true renamed false");
}

#[test]
fn resource_start_dispatches_with_context_and_registers_everything() {
    let mut h = Harness::new();
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        probe("loaded")
        dlmp.add_event_handler("resource_start", dlmp.resource_root, function(source)
            probe("start")
            assert(dlmp.event_name == "resource_start")
            assert(dlmp.source == dlmp.resource_root)
            assert(source == dlmp.resource_root)
            assert(dlmp.this_resource == dlmp.resource)
        end)
        dlmp.add_event_handler("player_connect", dlmp.root, function() end)
        dlmp.add_command_handler("hello", function() end)
        dlmp.set_timer(1000, 0, function() end)
        "#,
    );

    assert_eq!(*log.borrow(), vec!["loaded".to_string(), "start".to_string()]);
    assert_eq!(h.host.event_handler_count(id), 2);
    assert_eq!(h.host.command_handler_count(id), 1);
    assert_eq!(h.host.timer_count(id), 1);
    // Context is scoped to the callback: cleared once dispatch is over.
    assert!(eval_bool(
        &h.host,
        id,
        "return dlmp.event_name == nil and dlmp.source == nil"
    ));
}

#[test]
fn stop_dispatches_resource_stop_and_removes_handlers_commands_timers() {
    let mut h = Harness::new();
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        dlmp.add_event_handler("resource_stop", dlmp.resource_root, function()
            probe("stop")
        end)
        dlmp.add_event_handler("player_death", dlmp.root, function() end)
        dlmp.add_command_handler("x", function() end)
        dlmp.set_timer(1000, 0, function() end)
        "#,
    );

    h.host.stop_resource(id).expect("stop");
    assert!(log.borrow().contains(&"stop".to_string()));
    assert_eq!(h.host.event_handler_count(id), 0);
    assert_eq!(h.host.command_handler_count(id), 0);
    assert_eq!(h.host.timer_count(id), 0);
    assert!(h.host.next_timer_deadline().is_none());
    assert!(matches!(
        h.host.stop_resource(id),
        Err(super::ResourceError::UnknownResource)
    ));
}

#[test]
fn timers_follow_resource_timer_semantics() {
    let mut h = Harness::new();
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        t_rep = dlmp.set_timer(0, 2, function(a, b) probe("rep " .. a .. b) end, "x", "y")
        t_inf = dlmp.set_timer(60, 0, function() probe("inf") end)
        local t_cancel = dlmp.set_timer(50, 0, function() probe("cancelled fired") end)
        t_cancel:cancel()
        assert(t_cancel:is_active() == false)
        assert(t_rep:is_active() == true)
        assert(t_inf:remaining_ms() == 60)
        assert(t_cancel:remaining_ms() == 0)
        "#,
    );
    let base = h.session.now();
    // Cancelled timer is already inert; the two live ones remain.
    assert_eq!(h.host.timer_count(id), 2);

    // delay 0 clamps to 50ms; both live timers come due by +61ms.
    h.host.tick_timers(base + Duration::from_millis(61));
    // Second tick: repeating timer exhausts (2 runs), infinite keeps going.
    h.host.tick_timers(base + Duration::from_millis(61 + 61));
    // Third tick: only the infinite timer is left.
    h.host.tick_timers(base + Duration::from_millis(61 + 61 + 61));

    assert_eq!(*log.borrow(), vec!["rep xy", "inf", "rep xy", "inf", "inf"]);
    assert!(!eval_bool(&h.host, id, "return t_rep:is_active()"));
    assert!(eval_bool(&h.host, id, "return t_rep:remaining_ms() == 0"));
    assert!(eval_bool(&h.host, id, "return t_inf:is_active()"));
    assert_eq!(h.host.timer_count(id), 1);
    assert!(h.host.next_timer_deadline().is_some());
}

#[test]
fn timer_cancel_from_inside_a_callback_purges_and_suppresses() {
    let mut h = Harness::new();
    // Registration order = snapshot order: self-canceller, then the killer,
    // then its victim (due the same tick, snapshotted before the kill).
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        t_self = dlmp.set_timer(50, 0, function()
            probe("self")
            t_self:cancel()
        end)
        t_killer = dlmp.set_timer(50, 0, function()
            probe("killer")
            t_victim:cancel()
        end)
        t_victim = dlmp.set_timer(60, 0, function() probe("victim") end)
        "#,
    );
    let base = h.session.now();
    assert_eq!(h.host.timer_count(id), 3);

    h.host.tick_timers(base + Duration::from_millis(61));
    // The victim was due but got cancelled mid-tick by the killer: never fires.
    assert_eq!(*log.borrow(), vec!["self", "killer"]);
    // Cancelled-from-callback entries are purged, not leaked until stop:
    // only the repeating killer survives in the raw registry.
    assert_eq!(h.host.registries.borrow().timers.len(), 1);
    assert_eq!(h.host.timer_count(id), 1);

    h.host.tick_timers(base + Duration::from_millis(122));
    assert_eq!(*log.borrow(), vec!["self", "killer", "killer"]);
}

// Moves the step time on to `at` (firing the timers due by then) and runs `code` in the VM of `id` within that step.
fn run_at(h: &mut Harness, at: std::time::Instant, id: ResourceId, code: &str) {
    h.tick_timers(at);
    h.run_in_dispatch(|host| host.vm_of(id).expect("vm").load(code).exec())
        .0
        .expect("runs");
}

#[test]
fn a_paused_timer_keeps_its_remaining_time_until_it_resumes() {
    let mut h = Harness::new();
    let base = h.session.now();
    let at = |ms| base + Duration::from_millis(ms);
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"t = dlmp.set_timer(1000, 0, function() probe("fired at " .. dlmp.uptime_ms()) end)"#,
    );
    let state = "probe(t:remaining_ms() .. ' ' .. tostring(t:is_paused()) .. ' ' .. tostring(t:is_active()))";
    run_at(&mut h, at(300), id, &format!("assert(t:pause() == true) {state}"));
    assert_eq!(h.host.next_timer_deadline(), None, "a paused timer is due never");
    run_at(
        &mut h,
        at(5000),
        id,
        &format!("{state} assert(t:pause() == true) {state}"),
    );
    run_at(&mut h, at(5000), id, &format!("assert(t:resume() == true) {state}"));
    h.tick_timers(at(5699));
    h.tick_timers(at(5700));
    run_at(&mut h, at(5700), id, &format!("assert(t:resume() == true) {state}"));
    assert_eq!(
        *log.borrow(),
        [
            "700 true true",
            "700 true true",
            "700 true true",
            "700 false true",
            "fired at 5700",
            "1000 false true",
        ]
    );
    run_at(
        &mut h,
        at(5800),
        id,
        "t:cancel() local ok, err = t:pause() probe(tostring(ok) .. ' ' .. err .. ' ' .. tostring(t:is_paused()))",
    );
    assert_eq!(
        log.borrow().last().map(String::as_str),
        Some("nil the timer has ended false")
    );
    assert_eq!(h.host.timer_count(id), 0);
}

#[test]
fn a_reset_starts_the_countdown_again_and_keeps_the_runs_left() {
    let mut h = Harness::new();
    let base = h.session.now();
    let at = |ms| base + Duration::from_millis(ms);
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"t = dlmp.set_timer(1000, 2, function() probe("fired at " .. dlmp.uptime_ms()) end)"#,
    );
    run_at(
        &mut h,
        at(600),
        id,
        "assert(t:reset() == true) probe('left ' .. t:remaining_ms())",
    );
    h.tick_timers(at(1000));
    h.tick_timers(at(1599));
    h.tick_timers(at(1600));
    // Paused, a reset gives back the whole interval for the resume.
    run_at(
        &mut h,
        at(2000),
        id,
        "t:pause() assert(t:reset() == true) probe('paused ' .. t:remaining_ms() .. ' ' .. tostring(t:is_paused()))",
    );
    run_at(&mut h, at(2500), id, "t:resume()");
    h.tick_timers(at(3499));
    h.tick_timers(at(3500));
    run_at(
        &mut h,
        at(3500),
        id,
        "local ok, err = t:reset() probe(tostring(ok) .. ' ' .. err .. ' ' .. tostring(t:is_active()))",
    );
    assert_eq!(
        *log.borrow(),
        [
            "left 1000",
            "fired at 1600",
            "paused 1000 true",
            "fired at 3500",
            "nil the timer has ended false",
        ]
    );
}

#[test]
fn a_timer_paused_or_reset_earlier_in_its_step_does_not_run_in_it() {
    let mut h = Harness::new();
    let base = h.session.now();
    let at = |ms| base + Duration::from_millis(ms);
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        dlmp.set_timer(100, 1, function()
            probe("first")
            paused:pause()
            reset:reset()
        end)
        paused = dlmp.set_timer(100, 0, function() probe("paused at " .. dlmp.uptime_ms()) end)
        reset = dlmp.set_timer(100, 1, function() probe("reset at " .. dlmp.uptime_ms()) end)
        "#,
    );
    h.tick_timers(at(100));
    assert_eq!(*log.borrow(), ["first"]);
    assert!(eval_bool(
        &h.host,
        id,
        "return paused:is_paused() and paused:remaining_ms() == 0"
    ));
    h.tick_timers(at(200));
    run_at(&mut h, at(400), id, "paused:resume()");
    h.tick_timers(at(400));
    assert_eq!(*log.borrow(), ["first", "reset at 200", "paused at 400"]);
}

#[test]
fn event_bus_propagation_priority_and_duplicates() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        dlmp.add_event_handler("resource_start", dlmp.resource_root, function() probe("src normal") end)
        dlmp.add_event_handler("resource_start", dlmp.root, function() probe("root prop") end)
        dlmp.add_event_handler("resource_start", dlmp.root, function() probe("root noprop") end,
            { propagate = false })
        dlmp.add_event_handler("resource_start", dlmp.resource_root, function() probe("src high") end,
            { priority = "high" })
        dlmp.add_event_handler("resource_start", dlmp.resource_root, function() probe("src low") end,
            { priority = "low" })

        local f = function() end
        assert(dlmp.add_event_handler("player_death", dlmp.root, f) == true)
        local ok, err = dlmp.add_event_handler("player_death", dlmp.root, f)
        assert(ok == nil and err ~= nil)
        local ok2, err2 = dlmp.add_event_handler("bogus_event", dlmp.root, function() end)
        assert(ok2 == nil and err2 ~= nil)
        assert(dlmp.remove_event_handler("player_death", dlmp.root, f) == true)
        local ok3, err3 = dlmp.remove_event_handler("player_death", dlmp.root, f)
        assert(ok3 == nil and err3 ~= nil)
        "#,
    );

    // resource_start fires on resource_root: direct handlers match; the root
    // handler only via propagation. Priority high -> normal (registration
    // order) -> low; the non-propagating root handler never runs.
    assert_eq!(*log.borrow(), vec!["src high", "src normal", "root prop", "src low"]);
}

#[test]
fn command_registry_validates_and_deduplicates() {
    let mut h = Harness::new();
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        local f = function() end
        assert(dlmp.add_command_handler("spawn", f) == true)
        local ok, err = dlmp.add_command_handler("spawn", f)
        assert(ok == nil and err ~= nil)
        local ok2 = dlmp.add_command_handler("bad name", function() end)
        assert(ok2 == nil)
        local ok3 = dlmp.add_command_handler("", function() end)
        assert(ok3 == nil)
        assert(dlmp.add_command_handler("spawn", function() end) == true)
        assert(dlmp.remove_command_handler("spawn", f) == true)
        assert(dlmp.add_command_handler("args", function(player, first, second)
            probe(tostring(first) .. ":" .. tostring(second))
            return true
        end) == true)
        "#,
    );
    assert_eq!(h.host.command_handler_count(id), 2);
    assert!(h.host.dispatch_command(crate::sdk::PlayerId(0), "args one two"));
    assert!(
        log.borrow().contains(&"one:two".to_string()),
        "command callbacks receive user arguments directly, without the command name"
    );
}

#[test]
fn player_chat_is_a_builtin_event_and_aggregates_cancel() {
    let mut h = Harness::new();
    // Player_chat is a registrable built-in event. A handler returning false cancels the default
    // broadcast; nil/true let it through; ALL handlers run and ANY false cancels; a handler error is isolated
    // and cancels too (fail-closed).
    let (_id, log) = start_with_probe(
        &mut h,
        "chat",
        r#"
        assert(dlmp.add_event_handler("player_chat", dlmp.root, function(player, text)
            probe("a:" .. text)
            if text == "block" then return false end
            if text == "keep" then return true end
        end) == true)
        dlmp.add_event_handler("player_chat", dlmp.root, function(player, text)
            probe("b:" .. text)
            if text == "boom" then error("kaboom") end
        end)
        "#,
    );

    // Ordinary line: both handlers run, nothing cancels.
    assert!(!h.host.dispatch_player_chat(crate::sdk::PlayerId(0), "hi"));
    // An explicit `true` is not a cancel (only `false` is).
    assert!(!h.host.dispatch_player_chat(crate::sdk::PlayerId(0), "keep"));
    // One handler returns false: cancelled, but the other handler still ran.
    assert!(h.host.dispatch_player_chat(crate::sdk::PlayerId(0), "block"));
    // A handler error is isolated and cancels (fail-closed).
    assert!(h.host.dispatch_player_chat(crate::sdk::PlayerId(0), "boom"));

    let l = log.borrow();
    assert!(
        l.contains(&"a:hi".to_string()) && l.contains(&"b:hi".to_string()),
        "both handlers run for an ordinary line"
    );
    assert!(
        l.contains(&"b:block".to_string()),
        "a false from one handler does not stop the others"
    );
    assert!(
        l.contains(&"a:boom".to_string()) && l.contains(&"b:boom".to_string()),
        "an erroring handler runs alongside the rest"
    );
}

/// Dispatches every refusable event once with a broken handler (`mode` "error", "timeout" or "caught", a timeout it
/// catches itself) ahead of one that lets it through; returns whether each was refused and the events the later handler
/// still saw.
fn refusals_under_a_broken_handler(mode: &str) -> (Vec<bool>, Vec<String>) {
    use crate::sdk::ShopAct;
    let mut h = Harness::new();
    use crate::sdk::{PlayerId, VehicleId};
    let script = r#"
        local mode = "MODE"
        for _, event in ipairs({ "vehicle_start_enter", "vehicle_jack", "vehicle_control", "trailer_attach",
            "winch_attach", "mod_shop_enter", "vehicle_mod", "vehicle_paintjob", "vehicle_respray",
            "player_use_entrance", "player_remote_enter", "player_detonate_satchels", "player_stealth_kill",
            "player_chat", "player_connecting" }) do
            dlmp.add_event_handler(event, dlmp.root, function()
                if mode == "error" then error("broken") end
                if mode == "caught" then
                    pcall(function() while true do end end)
                    return true
                end
                while true do end
            end, { priority = "high" })
            dlmp.add_event_handler(event, dlmp.root, function()
                probe(event)
            end)
        end
        "#
    .replace("MODE", mode);
    let _limit = crate::resource::dispatch::short_time_limit();
    let (_id, log) = start_with_probe(&mut h, "t", &script);
    // Vehicles 1 and 2 must exist: an event of a vehicle already gone is dropped before its handlers.
    for _ in 0..2 {
        h.session
            .api()
            .add_vehicle(crate::sdk::VehicleSpec {
                model: 411,
                pos: [0.0, 0.0, 3.0],
                heading: 0.0,
                colors: [0, 0],
                clockwise: true,
                variant: None,
                dirt: None,
                damage_proof: false,
            })
            .expect("vehicle");
    }
    let shop = |host: &ResourceHost, act| {
        host.dispatch_shop(&crate::sdk::ShopRequest {
            vehicle: VehicleId(1),
            epoch: 0,
            player: PlayerId(0),
            act,
        })
    };
    let (refused, _sends) = h.run_in_dispatch(|host| {
        vec![
            host.dispatch_vehicle_start_enter(&crate::sdk::VehicleEnterRequest {
                vehicle: VehicleId(1),
                player: PlayerId(0),
                seat: 0,
                jacked: None,
                epoch: 0,
            }),
            host.dispatch_vehicle_jack(&crate::sdk::VehicleJackRequest {
                vehicle: VehicleId(1),
                jacker: PlayerId(0),
                victim: PlayerId(1),
            }),
            host.dispatch_vehicle_control(&crate::sdk::VehicleControlRequest {
                vehicle: VehicleId(1),
                player: PlayerId(0),
                param: crate::sdk::VehicleParam::Engine,
                on: true,
            }),
            host.dispatch_trailer_attach(&crate::sdk::TrailerHitchRequest {
                trailer: VehicleId(2),
                tractor: VehicleId(1),
                player: PlayerId(0),
                trailer_epoch: 0,
                tractor_epoch: 0,
            }),
            host.dispatch_winch_attach(&crate::sdk::WinchLiftRequest {
                vehicle: VehicleId(2),
                heli: VehicleId(1),
                player: PlayerId(0),
                vehicle_epoch: 0,
                heli_epoch: 0,
            }),
            shop(host, ShopAct::Enter { shop: 0 }),
            shop(
                host,
                ShopAct::Part {
                    component: 1009,
                    price: 200,
                },
            ),
            shop(
                host,
                ShopAct::Paintjob {
                    paintjob: 0,
                    price: 500,
                },
            ),
            shop(
                host,
                ShopAct::Colors {
                    colors: [1, 1],
                    price: 100,
                    place: crate::sdk::ShopPlace::Spray(0),
                },
            ),
            host.dispatch_player_use_entrance(&crate::sdk::EntranceUse {
                player: PlayerId(0),
                token: 0,
                passage: crate::entrances::Passage {
                    entrance: 0,
                    leaving: false,
                },
            }),
            host.dispatch_player_remote_enter(&crate::sdk::RemoteEnterRequest {
                player: PlayerId(0),
                vehicle: VehicleId(1),
            }),
            host.dispatch_player_detonate_satchels(&crate::sdk::SatchelDetonateRequest { player: PlayerId(0) }),
            host.dispatch_player_stealth_kill(&crate::sdk::StealthKillRequest {
                attacker: PlayerId(0),
                victim: PlayerId(0),
                victim_token: 0,
            }),
            host.dispatch_player_chat(PlayerId(0), "hi"),
            host.dispatch_player_connecting("neo", std::net::Ipv4Addr::LOCALHOST.into())
                .refused,
        ]
    });
    let seen = log.borrow().clone();
    (refused, seen)
}

#[test]
fn a_refusable_event_whose_handler_errors_is_refused_and_the_rest_still_run() {
    let (refused, seen) = refusals_under_a_broken_handler("error");
    assert_eq!(refused, vec![true; 15]);
    assert_eq!(seen, REFUSABLE_EVENTS);
}

#[test]
fn a_refusable_event_whose_handler_times_out_is_refused_and_the_rest_still_run() {
    let (refused, seen) = refusals_under_a_broken_handler("timeout");
    assert_eq!(refused, vec![true; 15]);
    assert_eq!(seen, REFUSABLE_EVENTS);
}

#[test]
fn a_refusable_event_whose_handler_catches_its_own_timeout_is_refused() {
    let (refused, seen) = refusals_under_a_broken_handler("caught");
    assert_eq!(refused, vec![true; 15]);
    assert_eq!(seen, REFUSABLE_EVENTS);
}

fn hello_from(n: u8, name: &str) -> (crate::session::Hello, std::net::SocketAddr) {
    let mut field = [0; crate::protocol::NAME_LEN];
    field[..name.len()].copy_from_slice(name.as_bytes());
    let from = std::net::SocketAddr::from(([10, 0, 0, n], 7777));
    (crate::test_support::hello_of(field), from)
}

fn reject_of(send: &crate::session::Send) -> Option<(crate::protocol::ConnectRefusal, String)> {
    match send.packet {
        crate::protocol::Outbound::ConnectReject { reason, text, .. } => {
            let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
            Some((reason, String::from_utf8_lossy(&text[..end]).into_owned()))
        }
        _ => None,
    }
}

#[test]
fn the_gamemode_refuses_a_new_connection_with_its_reason_and_no_slot() {
    let mut h = Harness::new();
    use crate::protocol::{ConnectRefusal, Outbound};
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        local admit = false
        dlmp.add_event_handler("player_connecting", dlmp.root, function(name, ip)
            probe(name .. "@" .. ip)
            if name == "first" then return false, "Members only" end
            if name == "long" then return false, "A reason that does not fit the packet" end
            if name == "control" then return false, "bad\nreason" end
            if name == "bare" then return false end
            if name == "broken" then error("oops") end
        end)
        dlmp.add_event_handler("player_connecting", dlmp.root, function(name)
            if name == "first" then return false, "Second reason" end
        end)
        "#,
    );

    let refused = |h: &mut Harness, n: u8, name: &str| {
        let (hello, from) = hello_from(n, name);
        let (sends, admitted) = crate::event_dispatch::admit(&mut h.session, &mut h.host, &hello, from);
        assert!(!admitted, "{name}");
        assert_eq!(h.session.api().players().len(), 0, "{name} holds no slot");
        assert!(drain!(h.session, Lifecycle).is_empty(), "{name} raises no connect");
        assert_eq!(sends.len(), 1, "{name}");
        assert_eq!(sends[0].to, vec![from]);
        reject_of(&sends[0]).expect("a reject")
    };
    let gamemode = |text: &str| (ConnectRefusal::Gamemode, text.to_string());
    assert_eq!(refused(&mut h, 1, "first"), gamemode("Members only"));
    assert_eq!(log.borrow().as_slice(), ["first@10.0.0.1"]);
    assert_eq!(refused(&mut h, 2, "long"), gamemode(""));
    assert_eq!(refused(&mut h, 3, "control"), gamemode(""));
    assert_eq!(refused(&mut h, 4, "bare"), gamemode(""));
    assert_eq!(refused(&mut h, 5, "broken"), gamemode(""));

    // The refused address starts clean: the next Hello is a new connection like any other.
    let (hello, from) = hello_from(1, "neo");
    let (sends, admitted) = crate::event_dispatch::admit(&mut h.session, &mut h.host, &hello, from);
    assert!(admitted && sends.is_empty());
    let sends = h.session.client_hello(&hello, from);
    assert!(matches!(sends[0].packet, Outbound::ServerHello { id: 0, .. }));
    assert_eq!(h.session.api().players().len(), 1);
}

#[test]
fn an_address_runs_out_of_attempts_and_its_connection_is_closed() {
    let mut h = Harness::new();
    use crate::session::CloseCode;
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        dlmp.add_event_handler("player_connecting", dlmp.root, function(name)
            probe(name)
            return false
        end)
        "#,
    );

    // The handler runs until the address's budget is out, then the connection is closed unanswered.
    for _ in 0..5 {
        let (hello, from) = hello_from(1, "proven");
        let (sends, admitted) = crate::event_dispatch::admit(&mut h.session, &mut h.host, &hello, from);
        assert!(!admitted);
        assert_eq!(sends.len(), 1, "a refusal");
    }
    assert_eq!(log.borrow().len(), 5);
    let (hello, from) = hello_from(1, "proven");
    h.session.take_closing();
    let (sends, admitted) = crate::event_dispatch::admit(&mut h.session, &mut h.host, &hello, from);
    assert!(!admitted && sends.is_empty());
    assert_eq!(h.session.take_closing(), vec![(from, CloseCode::Busy)]);
    assert_eq!(log.borrow().len(), 5);
    // Another address is not affected.
    let (hello, from) = hello_from(2, "other");
    assert!(!crate::event_dispatch::admit(&mut h.session, &mut h.host, &hello, from).1);
    assert_eq!(log.borrow().len(), 6);
}

#[test]
fn the_gamemode_is_asked_only_about_what_the_core_would_admit() {
    let mut h = Harness::new();
    use crate::protocol::ConnectRefusal;
    use crate::session::CloseCode;
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"dlmp.add_event_handler("player_connecting", dlmp.root, function(name) probe(name) end)"#,
    );
    let (hello, from) = hello_from(1, "neo");
    assert!(crate::event_dispatch::admit(&mut h.session, &mut h.host, &hello, from).1);
    h.session.client_hello(&hello, from);
    assert_eq!(log.borrow().len(), 1);
    h.session.take_closing();

    // A hello on an address with a session and a foreign version are closed by the core; a taken or invalid name is
    // refused before it.
    assert!(!crate::event_dispatch::admit(&mut h.session, &mut h.host, &hello, from).1);
    assert_eq!(h.session.take_closing(), vec![(from, CloseCode::ProtocolError)]);
    let (taken, taken_from) = hello_from(2, "NEO");
    let (sends, admitted) = crate::event_dispatch::admit(&mut h.session, &mut h.host, &taken, taken_from);
    assert!(!admitted);
    assert_eq!(reject_of(&sends[0]), Some((ConnectRefusal::NameTaken, String::new())));
    let (short, short_from) = hello_from(3, "ab");
    let (sends, admitted) = crate::event_dispatch::admit(&mut h.session, &mut h.host, &short, short_from);
    assert!(!admitted);
    assert_eq!(reject_of(&sends[0]), Some((ConnectRefusal::InvalidName, String::new())));
    let foreign = crate::session::Hello { version: 0, ..hello };
    assert!(!crate::event_dispatch::admit(&mut h.session, &mut h.host, &foreign, taken_from).1);
    assert_eq!(h.session.take_closing(), vec![(taken_from, CloseCode::Version)]);
    assert_eq!(log.borrow().len(), 1);
}

#[test]
fn a_kick_in_player_connecting_reaches_lua_before_the_id_is_reused() {
    let mut h = Harness::new();
    use crate::protocol::Outbound;
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        dlmp.add_event_handler("player_connecting", dlmp.root, function(name)
            for _, player in ipairs(dlmp.players()) do player:kick("make room") end
        end)
        dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
            probe("left " .. player:id())
        end)
        "#,
    );
    let (first, first_from) = hello_from(1, "first");
    assert!(crate::event_dispatch::admit(&mut h.session, &mut h.host, &first, first_from).1);
    h.session.client_hello(&first, first_from);
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);

    let (second, second_from) = hello_from(2, "second");
    let (sends, admitted) = crate::event_dispatch::admit(&mut h.session, &mut h.host, &second, second_from);
    assert!(admitted);
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::KickNotify { .. })));
    assert_eq!(log.borrow().as_slice(), ["left 0"], "before the slot is handed on");
    let sends = h.session.client_hello(&second, second_from);
    assert!(matches!(sends[0].packet, Outbound::ServerHello { id: 0, .. }));
}

#[test]
fn callback_errors_are_isolated_after_start() {
    let mut h = Harness::new();
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
        dlmp.add_event_handler("resource_stop", dlmp.resource_root, function()
            error("boom")
        end, { priority = "high" })
        dlmp.add_event_handler("resource_stop", dlmp.resource_root, function()
            probe("stop survived")
        end)
        dlmp.set_timer(50, 0, function()
            probe("tick")
            error("timer boom")
        end)
        "#,
    );
    let base = h.session.now();

    // An erroring callback never cancels a repeating timer.
    h.host.tick_timers(base + Duration::from_millis(60));
    h.host.tick_timers(base + Duration::from_millis(120));
    assert_eq!(log.borrow().iter().filter(|s| *s == "tick").count(), 2);

    // A failing resource_stop handler does not silence the others.
    h.host.stop_resource(id).expect("stop");
    assert!(log.borrow().contains(&"stop survived".to_string()));
}

#[test]
fn start_failures_are_fail_closed_and_leak_free() {
    // Syntax error in a script.
    let mut host = ResourceHost::new();
    let err = host.start_resource("bad", vec![("server.lua".into(), "this is not lua".into())], |_| {});
    assert!(err.is_err());

    // A registration made before a later script fails must not leak.
    let err = host.start_resource(
        "half",
        vec![
            ("a.lua".into(), "dlmp.add_command_handler(\"x\", function() end)".into()),
            ("b.lua".into(), "syntax error here".into()),
        ],
        |_| {},
    );
    assert!(err.is_err());

    // A failing resource_start handler aborts the start and purges everything.
    let err = host.start_resource(
        "boom",
        vec![(
            "server.lua".into(),
            r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                error("startup boom")
            end)
            dlmp.set_timer(1000, 0, function() end)
            "#
            .into(),
        )],
        |_| {},
    );
    assert!(err.is_err());

    assert!(host.resources.is_empty());
    assert!(host.registries.borrow().events.is_empty());
    assert!(host.registries.borrow().commands.is_empty());
    assert!(host.registries.borrow().timers.is_empty());
}

#[test]
fn sandbox_baseline_strips_dangerous_globals() {
    let mut h = Harness::new();
    // Asserts run at load time: a missing guarantee fails the start.
    let (_id, _log) = start_with_probe(
        &mut h,
        "t",
        r#"
        assert(os == nil)
        assert(io == nil)
        assert(package == nil)
        assert(debug == nil)
        -- require is reinstalled as the resource-local loader, not
        -- Lua's package system; the raw code loaders stay stripped.
        assert(require ~= nil)
        assert(load == nil)
        assert(loadfile == nil)
        assert(dofile == nil)
        assert(pairs ~= nil)
        assert(type ~= nil)
        assert(pcall ~= nil)
        assert(string ~= nil and math ~= nil and table ~= nil and utf8 ~= nil)
        assert(print ~= nil)
        "#,
    );
}

#[test]
fn the_live_lua_memory_leaves_out_the_garbage_the_census_still_counts() {
    let mut h = Harness::new();
    let (id, _log) = start_with_probe(&mut h, "t", "");
    let (live, _) = h.host.live_lua();
    let vm = h.host.vm_of(id).expect("vm");
    vm.load(r#"collectgarbage("stop") for i = 1, 20000 do local t = { i, tostring(i) } end"#)
        .exec()
        .expect("garbage");
    let held = vm.used_memory();
    assert!(held > live + 1024 * 1024, "the garbage is still held");
    assert_eq!(h.host.census().lua_bytes, held, "the census collects nothing");
    let (counted, _) = h.host.live_lua();
    // The string table keeps some of the room it grew to; the garbage itself is gone.
    assert!(
        counted - live < (held - live) / 10,
        "{counted} bytes counted, {live} live, {held} held"
    );
}

// --- SDK binding tests (no sockets; a real Session drives the facade) ---
mod bindings;

// --- PreAuth: the auth resource's decision end to end (ADR 0052) ---
mod auth_runtime;

#[test]
fn a_resource_owns_its_actions_and_platform_keys_until_it_stops() {
    let mut h = Harness::new();
    let (first, log) = start_with_probe(
        &mut h,
        "first",
        r#"
        dlmp.add_event_handler("player_action", dlmp.root, function(player, name, pressed)
            probe("action " .. name .. " " .. tostring(pressed))
        end)
        dlmp.set_timer(50, 1, function()
            probe("register " .. tostring(dlmp.register_action("wave", "Wave", "U")))
            probe("unknown key " .. tostring(select(2, dlmp.register_action("x", "", "nope"))))
            probe("core key " .. tostring(select(2, dlmp.register_action("x", "", "T"))))
            probe("engine " .. tostring(dlmp.set_platform_action_key("engine", "J")))
            probe("lights off " .. tostring(dlmp.set_platform_action_key("lights", false)))
            probe("bad action " .. tostring(pcall(dlmp.set_platform_action_key, "horn", "J")))
            probe("bad key type " .. tostring(pcall(dlmp.set_platform_action_key, "engine", 5)))
        end)
        "#,
    );
    let (_second, second_log) = start_with_probe(
        &mut h,
        "second",
        r#"
        dlmp.set_timer(100, 1, function()
            probe("taken " .. tostring(dlmp.unregister_action("wave")))
            probe("held " .. tostring(dlmp.set_platform_action_key("engine", "Y")))
        end)
        "#,
    );
    let base = h.session.now();
    for ms in [60, 120] {
        h.tick_timers(base + Duration::from_millis(ms));
    }
    assert_eq!(
        *log.borrow(),
        vec![
            "register true",
            "unknown key unknown key name",
            "core key that key is the client's, the game's or another action's",
            "engine true",
            "lights off true",
            "bad action false",
            "bad key type false",
        ]
    );
    assert_eq!(
        *second_log.borrow(),
        vec!["taken nil", "held nil"],
        "another resource's are not its to take"
    );

    {
        h.run_in_dispatch(|h| {
            h.dispatch_player_action(&crate::sdk::PlayerActionInput {
                player: crate::sdk::PlayerId(0),
                name: "wave".to_string(),
                pressed: true,
                from_client: true,
            });
        });
    }
    assert_eq!(log.borrow().last().map(String::as_str), Some("action wave true"));

    h.run_in_dispatch(|h| h.stop_resource(first).expect("stops"));
    let mut api = h.session.api();
    assert_eq!(
        api.unregister_action("wave"),
        Err(crate::sdk::ApiError::ActionNotFound),
        "stop took it back"
    );
    api.register_action("again", "", Some(crate::input_actions::Chord::plain(b'J')))
        .expect("the stop put the engine back on its stock key");
}

#[test]
fn a_freed_stock_key_belongs_to_the_resource_that_freed_it() {
    const HUD: &str = r#"
        dlmp.set_timer(50, 1, function()
            probe("early " .. tostring(dlmp.register_action("menu", "Menu", "LeftAlt")))
            probe("off " .. tostring(dlmp.set_platform_action_key("show_hud", false)))
        end)
        dlmp.set_timer(150, 1, function()
            probe("menu " .. tostring(dlmp.register_action("menu", "Menu", "LeftAlt")))
            probe("reset " .. tostring(dlmp.reset_platform_action_key("show_hud")))
        end)
        "#;
    let mut h = Harness::new();
    let (hud, log) = start_with_probe(&mut h, "hud", HUD);
    let (_other, other_log) = start_with_probe(
        &mut h,
        "other",
        r#"
        dlmp.set_timer(100, 1, function()
            probe("menu " .. tostring(dlmp.register_action("other_menu", "Menu", "LeftAlt")))
            probe("move " .. tostring(dlmp.set_platform_action_key("show_hud", "J")))
            probe("reset " .. tostring(dlmp.reset_platform_action_key("show_hud")))
        end)
        dlmp.set_timer(200, 1, function()
            probe("move after a refused reset " .. tostring(dlmp.set_platform_action_key("show_hud", "J")))
        end)
        "#,
    );
    let base = h.session.now();
    for ms in [60, 110, 160, 210] {
        h.tick_timers(base + Duration::from_millis(ms));
    }
    assert_eq!(*log.borrow(), vec!["early nil", "off true", "menu true", "reset nil"]);
    assert_eq!(
        *other_log.borrow(),
        vec!["menu nil", "move nil", "reset nil", "move after a refused reset nil"],
        "the key is the first resource's"
    );

    h.run_in_dispatch(|h| h.stop_resource(hud).expect("stops"));
    assert_eq!(
        h.session
            .api()
            .register_action("late", "", Some(crate::input_actions::Chord::plain(0xA4))),
        Err(crate::sdk::ApiError::ActionKeyTaken),
        "the stop gave the key back to the HUD"
    );

    let (_again, log) = start_with_probe(&mut h, "hud", HUD);
    let base = h.session.now().max(base + Duration::from_millis(210));
    for ms in [60, 160] {
        h.tick_timers(base + Duration::from_millis(ms));
    }
    assert_eq!(
        *log.borrow(),
        vec!["early nil", "off true", "menu true", "reset nil"],
        "a restart frees and takes it again"
    );
}

#[test]
fn duplicate_resource_name_is_rejected() {
    let mut h = Harness::new();
    let (_id, _log) = start_with_probe(&mut h, "t", "");
    let err = h
        .host
        .start_resource("t", vec![("server.lua".into(), "".into())], |_| {});
    assert!(matches!(err, Err(super::ResourceError::DuplicateName(_))));
}

/// The shipped `demo` gamemode and `sandbox` driven end to end through the host.
mod shipped;

/// The export/dependency mechanism in isolation: in-memory resources for
/// the cross-VM call surface, marshalling and dependency ordering (no sockets).
mod exports_runtime;

/// Events between resources (ADR 0129): order, arguments, failures, the dependency gate, reloads and the nesting cap.
mod resource_events_runtime;

/// Resource settings (ADR 0130): declarations, the operator's values in `server.toml`, `dlmp.setting` and reloads.
mod settings_runtime;

/// `dlmp.read_file` (ADR 0131): reads, refused paths, links out of the folder, the size limit and missing files.
mod files_runtime;

/// Resource-local `require`: module load/cache, name rejection, circular
/// detection, reload cache reset and the facade-suspended-at-load rule. Modules
/// live on disk (require reads `.lua` files), so these use temp-dir fixtures.
mod require_runtime;

/// Resource views: the Lua surface, its callbacks and the client files' lifecycle.
mod views_runtime;

/// Resource models (ADR 0074): declared, compiled at start and used for objects.
mod models_runtime;

mod animations_runtime;
mod images_runtime;
/// Replacements and textures shown to some players (ADR 0081).
mod looks_runtime;
/// A reload of a running resource's models (ADR 0074).
mod model_reload;
/// Textures of the game's models (ADR 0082): declared and checked at start.
mod textures_runtime;
// Screens of resources (ADR 0108).
/// Effects of resources (ADR 0107).
mod effects_runtime;
mod hud_runtime;
mod screens_runtime;

/// `dlmp.http`: HTTPS requests seen from Lua (ADR 0076).
mod http_runtime;

/// `dlmp.db`: the storage namespace seen from Lua (ADR 0054).
mod storage_runtime;
mod tasks_runtime;

/// The resources' Lua time in `perf` and the slow call warning.
mod lua_time_runtime;

/// `dlmp.json`: the type mapping, round trips, caps and malformed JSON.
mod json_runtime;

/// `dlmp.base64_*`, `dlmp.url_encode`, `dlmp.sha256` and `dlmp.hmac_sha256`: the standard vectors, malformed input and
/// the input limit.
mod encoding_runtime;

/// `dlmp.date` and `dlmp.time`: the calendar arithmetic, the carry of fields and the range of years.
mod calendar_runtime;

/// The string and table functions the time limit stops, against Lua's own.
mod stdlib_runtime;

/// Web auth: the login view of a waiting connection, tickets and signed identities (ADR 0055).
mod web_auth_runtime;

mod secure_auth_runtime;

/// `dlmp.verify_legacy_password`: the stored hash a resource describes, refusals and the password worker's answer.
mod legacy_passwords_runtime;

/// Roles and rights (ADR 0132): accounts, delegation, `confirm`, the end of a role, issuers and rights checks.
mod roles_runtime;

/// The issuers of players' requests, roles changed from resources, and the audit trail (ADR 0132).
mod roles_requests;

// The API reference on the documentation site is built from the stub, so the stub must list exactly what a resource
// can call: no binding left out, and nothing that is not bound. One resource, the auth resource with storage, holds a
// handle of every class; each class's methods are the `__index` table of its metatable.
#[test]
fn lua_stub_documents_exactly_the_bound_api() {
    const SCRIPT: &str = r#"
        H = {}
        dlmp.add_console_command("probe_issuer", function()
            H.Issuer = dlmp.issuer()
        end)
        dlmp.add_event_handler("player_auth", dlmp.root, function(pending)
            H.Pending = pending
            assert(pending:accept())
        end)
        dlmp.add_event_handler("auth_request", dlmp.root, function(request)
            H.AuthRequest = request
        end)
        dlmp.add_event_handler("player_connect", dlmp.root, function(player)
            H.Element = dlmp.root
            H.Player = player
            H.Vehicle = assert(dlmp.create_vehicle({ model = 411, x = 0, y = 0, z = 3 }))
            H.Object = assert(dlmp.create_object({ model = 3095, x = 0, y = 0, z = 3 }))
            H.Actor = assert(dlmp.create_actor({ model = 28, x = 0, y = 0, z = 3 }))
            H.Weapon = assert(dlmp.create_weapon({ weapon = 31, x = 0, y = 0, z = 3 }))
            H.Effect = assert(dlmp.create_effect({ effect = "smoke", x = 0, y = 0, z = 3 }))
            H.Sound = assert(dlmp.create_sound({ url = "https://radio.example.com/live.mp3", x = 0, y = 0, z = 3 }))
            H.Pickup = assert(dlmp.create_pickup({ model = 1240, x = 0, y = 0, z = 3 }))
            H.Label = assert(dlmp.create_label({ text = "label", x = 0, y = 0, z = 3 }))
            H.Blip = assert(dlmp.create_blip({ x = 0, y = 0, z = 3 }))
            H.GangZone = assert(dlmp.create_gang_zone({ min_x = 0, min_y = 0, max_x = 10, max_y = 10 }))
            H.BuildingRemoval = assert(dlmp.remove_buildings({ model = 17697, x = 2494.3, y = -1696.2, z = 17.1, radius = 2 }))
            H.SeaLevel = assert(dlmp.set_sea_level({ level = 10 }))
            H.WorldGravity = assert(dlmp.set_world_gravity({ gravity = 0.004 }))
            H.WorldProperties = assert(dlmp.set_world_properties({ high_jump = true }))
            H.WorldCeilings = assert(dlmp.set_world_ceilings({ aircraft = 300 }))
            H.WorldGameSpeed = assert(dlmp.set_world_game_speed({ speed = 0.5 }))
            H.TrafficLights = assert(dlmp.set_traffic_lights({ cycle = false }))
            H.Checkpoint = assert(dlmp.create_checkpoint({ player = player, x = 0, y = 0, z = 3 }))
            H.WorldMarker = assert(dlmp.create_world_marker({ x = 0, y = 0, z = 3 }))
            H.Colshape = assert(dlmp.create_colshape({ kind = "sphere", x = 0, y = 0, z = 3, radius = 5 }))
            H.Team = assert(dlmp.create_team({ name = "team" }))
            H.VoiceChannel = assert(dlmp.create_voice_channel({ name = "channel" }))
            H.ObjectiveMarker = assert(dlmp.create_objective_marker({ x = 0, y = 0, z = 3 }))
            H.Timer = dlmp.set_timer(1000, 1, function() end)
            H.View = assert(dlmp.open_view(player, { entry = "index.html" }))
            assert(dlmp.save_map("probe", { version = 1, scenario = {} }))
            H.Map = assert(dlmp.load_map("probe"))
            H.Scenario = assert(H.Map:start_scenario())
        end)
    "#;
    let dir = std::env::temp_dir()
        .join(format!("dlmp_stub_{}", std::process::id()))
        .join("stubcheck");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture");
    std::fs::write(
        dir.join("resource.toml"),
        "name = \"stubcheck\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n[client]\nfiles = [\"index.html\"]\n\n[storage.migrations]\nsqlite = [\"m.sql\"]\n",
    )
    .expect("fixture");
    std::fs::write(dir.join("s.lua"), SCRIPT).expect("fixture");
    std::fs::write(dir.join("index.html"), "<html></html>").expect("fixture");
    std::fs::write(dir.join("m.sql"), "CREATE TABLE t (x INTEGER);").expect("fixture");
    let (mut h, _answers) = storage_runtime::with_storage(&dir.join("data"));
    h.session.set_auth(Some(std::time::Duration::from_secs(120)));
    h.host.set_auth_resource(Some("stubcheck".into()));
    let id = {
        h.run_in_dispatch(|h| h.start_resource_from_dir(&dir))
            .0
            .expect("starts")
    };
    let sends = auth_runtime::hello(&mut h, addr(1), "probe");
    // One request over the control channel, for a handle of its class.
    {
        use crate::control::{ConnId, Input};
        use dlmp_control::wire::{AUTH_VERSION, AuthRequest, Consumer, Role, VERSION};
        h.session.control_input(Input::Open {
            conn: ConnId(1),
            ip: addr(1).ip(),
            version: VERSION,
            role: Role::Player {
                player_id: 0,
                session_token: auth_runtime::secret_of(&sends),
                proof: None,
            },
            binding: [0; 32],
        });
        let request = AuthRequest {
            view_id: auth_runtime::view_of(&sends).expect("the view of player_connect"),
            action: "probe".into(),
            fields: Vec::new(),
        };
        h.session.control_input(Input::Request {
            conn: ConnId(1),
            request_id: 1,
            consumer: Consumer::Auth as u8,
            version: AUTH_VERSION,
            body: request.encode(),
        });
        crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    }
    assert!(h.run_in_dispatch(|h| h.dispatch_console_command("probe_issuer")).0);

    let stub = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/.types/dlmp.lua"))
        .expect("read the dlmp editor stub");
    let documented = |owner: &str| -> std::collections::BTreeSet<String> {
        stub.lines()
            .filter_map(|l| l.strip_prefix("function ")?.strip_prefix(owner))
            .filter_map(|rest| Some(rest.split_once('(')?.0.to_string()))
            .collect()
    };
    let vm = h.host.vm_of(id).expect("vm");
    let keys = |table: mlua::Table| -> std::collections::BTreeSet<String> {
        table
            .pairs::<String, mlua::Value>()
            .map(|kv| kv.expect("pair").0)
            .collect()
    };

    let dlmp: mlua::Table = vm.globals().get("dlmp").expect("dlmp");
    let bound: std::collections::BTreeSet<String> = dlmp
        .pairs::<String, mlua::Value>()
        .map(|kv| kv.expect("pair"))
        .filter(|(_, v)| v.is_function())
        .map(|(k, _)| k)
        .collect();
    assert_eq!(
        documented("dlmp."),
        bound,
        "dlmp functions: the stub against the bindings"
    );
    let db: mlua::Table = dlmp.get("db").expect("storage");
    let db_functions: std::collections::BTreeSet<String> = db
        .pairs::<String, mlua::Value>()
        .map(|kv| kv.expect("pair"))
        .filter(|(_, v)| v.is_function())
        .map(|(k, _)| k)
        .collect();
    assert_eq!(
        documented("DlmpDb."),
        db_functions,
        "dlmp.db functions: the stub against the bindings"
    );
    let http: mlua::Table = dlmp.get("http").expect("http");
    let http_functions: std::collections::BTreeSet<String> = http
        .pairs::<String, mlua::Value>()
        .map(|kv| kv.expect("pair"))
        .filter(|(_, v)| v.is_function())
        .map(|(k, _)| k)
        .collect();
    assert_eq!(
        documented("DlmpHttp."),
        http_functions,
        "dlmp.http functions: the stub against the bindings"
    );
    assert!(
        stub.contains("---@field backend \"sqlite\"|\"postgres\"|\"mysql\"|\"mariadb\""),
        "dlmp.db.backend is documented"
    );

    let handles: mlua::Table = vm.globals().get("H").expect("H");
    let classes: std::collections::BTreeSet<String> = stub
        .lines()
        .filter_map(|l| l.strip_prefix("function "))
        .filter_map(|rest| Some(rest.split_once(':')?.0.to_string()))
        .collect();
    let held = keys(handles.clone());
    assert!(
        classes.is_subset(&held),
        "classes with methods but no handle here: {:?}",
        classes.difference(&held).collect::<Vec<_>>()
    );
    for class in held {
        // A class without methods (an element of the tree) has no method table. A scenario is a Lua table, not userdata.
        let index: Option<mlua::Table> = match handles.get::<mlua::Value>(class.as_str()).expect("a handle") {
            mlua::Value::UserData(handle) => handle
                .metatable()
                .expect("metatable")
                .get("__index")
                .expect("method table"),
            mlua::Value::Table(handle) => handle
                .metatable()
                .expect("metatable")
                .get("__index")
                .expect("method table"),
            other => panic!("{class} is a {}", other.type_name()),
        };
        let methods = index.map(keys).unwrap_or_default();
        assert_eq!(
            documented(&format!("{class}:")),
            methods,
            "{class} methods: the stub against the bindings"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
