//! The scenario executor (`Map:start_scenario`) run against a session: a player walks through the example of the task by
//! position frames, and the game mode hears the outcomes, signals and errors through its callbacks.

use super::{eval, map_resource};
use crate::protocol::Inbound;
use crate::resource::ResourceId;
use crate::test_support::{Harness, addr, join_on_foot, test_frame};
use std::time::Duration;

// The player stands at (1, 2, 3) after its first frame; the yard is north of it, the goal further on.
const HEIST: &str = r#"
    DOC = {
        object = {
            { id = "gate", model = 980, pos = { 11, 2, 5 }, rot = { 0, 0, 0 } },
            { id = "bag", model = 1550, pos = { 12, 2, 3 }, rot = { 0, 0, 0 }, spawn = false },
        },
        vehicle = { { id = "car", model = 411, pos = { 6, 7, 3 }, rot = { 0, 0, 0 }, spawn = false } },
        colshape = {
            { id = "yard", kind = "sphere", center = { 1, 22, 3 }, radius = 3 },
            { id = "area", kind = "sphere", center = { 1, 2, 3 }, radius = 60 },
        },
        checkpoint = { { id = "goal", pos = { 1, 42, 3 }, radius = 3 } },
        point = { { id = "start", kind = "spawn", pos = { 1, 2, 3 } } },
        scenario = {
            var = {
                { name = "gate_open", type = "flag" },
                { name = "in_heist", type = "flag", scope = "player" },
                { name = "tries", type = "int", scope = "player" },
            },
            timer = { { name = "escape", scope = "player", hud = "Escape" } },
            rule = {
                { id = "r1", when = { event = "join" }, ["do"] = {
                    { action = "teleport", entity = "start" },
                    { action = "move", entity = "bag", by = { 0, 0, 1 } },
                    { action = "message", text = "never shown" },
                } },
                { id = "r2", when = { event = "zone_enter", entity = "yard" },
                  ["if"] = { { check = "var", var = "gate_open", op = "eq", value = false } },
                  ["do"] = {
                    { action = "set_var", var = "gate_open", value = true },
                    { action = "move", entity = "gate", by = { 0, 0, -6 }, ms = 2000 },
                    { action = "spawn", entity = "car" },
                } },
                { id = "r3", when = { event = "zone_enter", entity = "yard" },
                  ["if"] = { { check = "var", var = "in_heist", op = "eq", value = false } },
                  ["do"] = {
                    { action = "set_var", var = "in_heist", value = true },
                    { action = "add_var", var = "tries", value = 1 },
                    { action = "timer_start", timer = "escape", seconds = 60 },
                    { action = "give_checkpoint", entity = "goal" },
                    { action = "signal", name = "started" },
                } },
                { id = "r4", when = { event = "zone_leave", entity = "area" },
                  ["if"] = { { check = "var", var = "in_heist", op = "eq", value = true } },
                  ["do"] = { { action = "fail" } } },
                { id = "r5", when = { event = "timer", timer = "escape" }, ["do"] = { { action = "fail" } } },
                { id = "r6", when = { event = "checkpoint_enter", entity = "goal" }, ["do"] = {
                    { action = "timer_stop", timer = "escape" },
                    { action = "success" },
                } },
                { id = "r7", when = { event = "signal", name = "ping" }, ["do"] = { { action = "signal", name = "ping" } } },
                { id = "r8", when = { event = "signal", name = "finish" }, ["do"] = { { action = "success", to = "all" } } },
                { id = "r9", when = { event = "zone_enter", entity = "gone" }, ["do"] = { { action = "fail" } } },
                { id = "r10", enabled = false, when = { event = "join" }, ["do"] = { { action = "fail" } } },
            },
        },
    }
"#;

// The game mode's side: it loads `DOC` as the map "heist", starts its scenario and logs what the callbacks hear.
const MODE: &str = r#"
    log = {}
    function setup()
        assert(dlmp.save_map("heist", DOC))
        assert(dlmp.save_map("plain", { object = DOC.object }))
        map = assert(dlmp.load_map("heist"))
        sc = assert(map:start_scenario({
            on_end = function(o, p) log[#log + 1] = "end " .. o .. " " .. (p and p:id() or "all") end,
            on_signal = function(n, p) log[#log + 1] = "signal " .. n .. " " .. (p and p:id() or "-") end,
            on_error = function(t) log[#log + 1] = "error " .. t end,
            on_trace = function(e)
                if e.report and e.rule then log[#log + 1] = "report of " .. e.rule .. ": " .. e.report end
            end,
        }))
        return true
    end
    function join() return sc:join(dlmp.get_player(0)) == true end
    function count(text)
        local n = 0
        for _, l in ipairs(log) do
            if l:find(text, 1, true) then n = n + 1 end
        end
        return n
    end
    function playing() return #sc:players() end
"#;

struct Run {
    h: Harness,
    id: ResourceId,
    seq: u32,
}

impl Run {
    fn new(tag: &str) -> Run {
        Run::new_with(tag, HEIST)
    }

    fn new_with(tag: &str, doc: &str) -> Run {
        Run::script(tag, &format!("{doc}{MODE}"))
    }

    // `script` defines `setup()`, which must return true.
    fn script(tag: &str, script: &str) -> Run {
        let dir = map_resource(tag, script);
        let mut h = Harness::new();
        join_on_foot(&mut h.session, addr(1));
        let id = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir)).0.expect("start");
        let mut run = Run { h, id, seq: 1 };
        assert!(run.eval("return setup()"));
        run
    }

    fn eval(&mut self, code: &str) -> bool {
        eval(&mut self.h, self.id, code)
    }

    fn count(&mut self, text: &str) -> usize {
        let code = format!("return count({text:?})");
        self.h
            .run_in_dispatch(|h| {
                h.vm_of(self.id)
                    .expect("vm")
                    .load(code.as_str())
                    .eval::<usize>()
                    .expect("count")
            })
            .0
    }

    fn number(&mut self, code: &str) -> u32 {
        self.h
            .run_in_dispatch(|h| {
                h.vm_of(self.id)
                    .expect("vm")
                    .load(code)
                    .eval::<u32>()
                    .expect("a number")
            })
            .0
    }

    // Puts `event` on the stream as its packet would, and lets the resources hear it.
    fn raise(&mut self, event: crate::event::GameEvent) {
        self.h.session.push_event(event);
        crate::event_dispatch::lifecycle(&mut self.h.session, &mut self.h.host);
    }

    // The player's client reports it at `pos`; the crossings reach the resource.
    fn walk(&mut self, pos: [f32; 3]) {
        self.seq += 1;
        let mut frame = test_frame();
        frame.pos = pos;
        self.h
            .session
            .handle(Inbound::PlayerSync { seq: self.seq, frame }, addr(1));
        self.h.session.tick();
        crate::event_dispatch::lifecycle(&mut self.h.session, &mut self.h.host);
    }
}

const START: [f32; 3] = [1.0, 2.0, 3.0];
const YARD: [f32; 3] = [1.0, 22.0, 3.0];
const GOAL: [f32; 3] = [1.0, 42.0, 3.0];
const OUTSIDE: [f32; 3] = [1.0, 80.0, 3.0];

#[test]
fn the_example_runs_to_success_and_a_broken_rule_stays_off() {
    let mut run = Run::new("scenario_success");
    assert_eq!(
        run.count("error scenario heist: rule r9 is off: the map has no colshape 'gone'"),
        1
    );
    assert_eq!(run.count("report of r9: rule r9 is off"), 1, "the trace names the rule");
    assert!(run.eval("return join() and playing() == 1"));
    assert_eq!(
        run.count("error scenario heist: rule r1, do 2 (move): the object bag is not in the world"),
        1,
        "the failed action ends its firing"
    );
    assert!(run.eval("return map:vehicle('car') == nil"));

    run.walk(YARD);
    assert!(
        run.eval("return map:vehicle('car') ~= nil"),
        "the gate rule spawned the car"
    );
    assert_eq!(run.count("signal started 0"), 1);
    let gate = crate::sdk::ObjectId(
        run.h
            .run_in_dispatch(|h| {
                h.vm_of(run.id)
                    .expect("vm")
                    .load("return map:object('gate'):id()")
                    .eval::<u32>()
            })
            .0
            .expect("id"),
    );
    let now = run.h.session.now();
    run.h.tick_timers(now + Duration::from_secs(3));
    let z = run.h.session.api().object_pose(gate).expect("there").0[2];
    assert!((z - -1.0).abs() < 0.01, "the gate went down: {z}");

    run.walk(GOAL);
    assert_eq!(run.count("end success 0"), 1);
    assert!(run.eval("return playing() == 0"), "success ends the player's part");
    let now = run.h.session.now();
    run.h.tick_timers(now + Duration::from_secs(120));
    assert_eq!(run.count("end fail"), 0, "the escape timer went with the player");
    assert_eq!(run.count("error"), 2, "nothing else failed");
}

#[test]
fn leaving_the_area_or_the_time_fails_and_shared_state_stays_with_the_instance() {
    let mut run = Run::new("scenario_fail");
    assert!(run.eval("return join()"));
    run.walk(YARD);
    let car = run
        .h
        .run_in_dispatch(|h| {
            h.vm_of(run.id)
                .expect("vm")
                .load("return map:vehicle('car'):id()")
                .eval::<u32>()
        })
        .0;
    run.walk(OUTSIDE);
    assert_eq!(run.count("end fail 0"), 1, "out of the area");

    // A new try: the player's flag starts over, the open gate does not, so the car is not made again.
    assert!(run.eval("return join()"));
    run.walk(START);
    run.walk(YARD);
    let again = run
        .h
        .run_in_dispatch(|h| {
            h.vm_of(run.id)
                .expect("vm")
                .load("return map:vehicle('car'):id()")
                .eval::<u32>()
        })
        .0;
    assert_eq!(again.expect("id"), car.expect("id"));
    assert_eq!(run.count("signal started 0"), 2);
    let now = run.h.session.now();
    run.h.tick_timers(now + Duration::from_secs(61));
    assert_eq!(run.count("end fail 0"), 2, "out of time");
}

#[test]
fn the_mode_signals_and_stops_and_a_map_runs_one_scenario_at_a_time() {
    let mut run = Run::new("scenario_mode");
    assert!(run.eval("return join()"));
    assert!(run.eval(
        "local again, err = map:start_scenario()
         return again == nil and err:find('already running') ~= nil"
    ));
    assert!(run.eval(
        "local plain = assert(dlmp.load_map('plain', { virtual_world = 3 }))
         local none, err = plain:start_scenario()
         plain:unload()
         return none == nil and err:find('no scenario') ~= nil"
    ));
    assert!(run.eval("return select(2, sc:signal('ping', dlmp.get_player(0))) == nil"));
    assert_eq!(
        run.count("signal 'ping' is sent again by a rule it runs"),
        1,
        "a rule does not fire itself through its own signal"
    );
    assert!(run.eval("return sc:signal('finish') == true"));
    assert_eq!(run.count("end success all"), 1);
    assert!(run.eval("return not sc:is_running() and playing() == 0"));
    assert!(run.eval(
        "local ok, err = sc:join(dlmp.get_player(0))
         return ok == nil and err ~= nil"
    ));
    assert!(run.eval(
        "sc2 = assert(map:start_scenario())
         assert(sc2:join(dlmp.get_player(0)))
         map:unload()
         return not sc2:is_running()"
    ));
}

// Every block the first test leaves out; each action must succeed, so no error is reported.
const BLOCKS: &str = r#"
    DOC = {
        object = {
            { id = "lamp", model = 1238, pos = { 11, 2, 3 }, rot = { 0, 0, 0 } },
            { id = "bag", model = 1550, pos = { 12, 2, 3 }, rot = { 0, 0, 0 }, spawn = false },
        },
        vehicle = {
            { id = "car", model = 411, pos = { 6, 7, 3 }, rot = { 0, 0, 0 } },
            { id = "van", model = 482, pos = { 6, 12, 3 }, rot = { 0, 0, 0 } },
        },
        pickup = { { id = "hp", model = 1240, pos = { 3, 4, 3 } } },
        scenario = {
            var = {
                { name = "started", type = "flag" },
                { name = "score", type = "int", scope = "player" },
            },
            rule = {
                { id = "s1", when = { event = "start" }, ["do"] = { { action = "set_var", var = "started", value = true } } },
                { id = "j1", when = { event = "join" },
                  ["if"] = { { check = "var", var = "started", op = "eq", value = true } },
                  ["do"] = {
                    { action = "give_weapon", weapon = 22, ammo = 50 },
                    { action = "set_health", value = 50 },
                    { action = "message", text = "Welcome", to = "all" },
                    { action = "attach_bone", entity = "bag", bone = "spine", offset = { 0, -0.25, 0 } },
                    { action = "rotate", entity = "lamp", rot = { 0, 0, 90 }, ms = 100 },
                    { action = "despawn", entity = "car" },
                    { action = "add_var", var = "score", value = 5 },
                } },
                { id = "p1", when = { event = "pickup", entity = "hp" },
                  ["if"] = { { check = "var", var = "score", op = "ge", value = 5 } },
                  ["do"] = { { action = "signal", name = "picked" } } },
                { id = "p2", when = { event = "pickup", entity = "hp" },
                  ["if"] = { { check = "var", var = "score", op = "lt", value = 5 } },
                  ["do"] = { { action = "signal", name = "never" } } },
                { id = "v1", when = { event = "vehicle_enter" }, ["do"] = { { action = "signal", name = "entered" } } },
                { id = "v2", when = { event = "vehicle_exit", entity = "van" }, ["do"] = { { action = "signal", name = "exited" } } },
                { id = "v3", when = { event = "vehicle_exit", entity = "car" }, ["do"] = { { action = "signal", name = "never" } } },
                { id = "i1", when = { event = "signal", name = "check" },
                  ["if"] = { { check = "in_vehicle", entity = "van" } },
                  ["do"] = { { action = "signal", name = "seated" } } },
                { id = "d1", when = { event = "death" }, ["do"] = { { action = "signal", name = "died" } } },
                { id = "l1", when = { event = "leave" }, ["do"] = { { action = "signal", name = "left" } } },
            },
        },
    }
"#;

#[test]
fn every_trigger_condition_and_action_runs_through_the_public_api() {
    use crate::event::{GameEvent, PickupInteracted, PlayerDeath, PlayerVehicleChange};
    use crate::sdk::{PickupId, PlayerId, VehicleId};
    let mut run = Run::new_with("scenario_blocks", BLOCKS);
    let objects = run.h.session.api().object_room();
    assert!(run.eval("return join()"));
    assert_eq!(run.count("error"), 0, "every action of the join succeeded");
    assert_eq!(
        run.h.session.api().object_room(),
        objects - 1,
        "the player wears a copy of the bag"
    );
    assert!(run.eval("return map:vehicle('car') == nil and map:object('bag') == nil"));
    let lamp = crate::sdk::ObjectId(run.number("return map:object('lamp'):id()"));
    let now = run.h.session.now();
    run.h.tick_timers(now + Duration::from_secs(1));
    let rz = run.h.session.api().object_pose(lamp).expect("there").1[2];
    assert!((rz - 90.0).abs() < 0.01, "the lamp turned: {rz}");

    let pickup = PickupId(run.number("return map:pickup('hp'):id()"));
    let van = VehicleId(run.number("return map:vehicle('van'):id()"));
    let player = PlayerId(0);
    run.raise(GameEvent::PickupTouch(PickupInteracted {
        player,
        pickup,
        behavior: crate::pickups::PickupBehavior::Collectible,
        model: 1240,
    }));
    for (vehicle, entered) in [(van, true), (van, false)] {
        run.raise(GameEvent::VehicleChange(PlayerVehicleChange {
            player,
            vehicle,
            seat: 0,
            entered,
            other: None,
        }));
    }
    run.h
        .session
        .api()
        .put_player_in_vehicle(player, van, 0)
        .expect("seated");
    assert!(run.eval("return sc:signal('check', dlmp.get_player(0)) == true"));
    run.raise(GameEvent::Death(PlayerDeath {
        player,
        killer: None,
        actor: None,
        world_weapon: None,
        weapon: 0,
        body_part: 0,
    }));
    for signal in ["picked", "entered", "exited", "seated", "died"] {
        assert_eq!(run.count(&format!("signal {signal} 0")), 1, "{signal}");
    }
    assert_eq!(run.count("signal never"), 0);

    assert!(run.eval("return sc:leave(dlmp.get_player(0)) == true and playing() == 0"));
    assert_eq!(run.count("signal left 0"), 1);
    assert_eq!(
        run.h.session.api().object_room(),
        objects,
        "the worn copy goes with the player"
    );
    assert_eq!(run.count("error"), 0);
}

// Signals that loop or meet, a part the game mode replaces while it hears a signal, and one movement that moves and turns
// with the object's stop as a trigger.
const SIGNALS: &str = r#"
    DOC = {
        object = { { id = "gate", model = 980, pos = { 11, 2, 5 }, rot = { 0, 0, 0 } } },
        scenario = {
            rule = {
                { id = "f1", when = { event = "signal", name = "fan" }, ["do"] = { { action = "signal", name = "score" } } },
                { id = "f2", when = { event = "signal", name = "fan" }, ["do"] = { { action = "signal", name = "score" } } },
                { id = "s1", when = { event = "signal", name = "score" }, ["do"] = { { action = "signal", name = "scored" } } },
                { id = "h1", when = { event = "signal", name = "swap" }, ["do"] = { { action = "signal", name = "hop" } } },
                { id = "h2", when = { event = "signal", name = "hop" }, ["do"] = { { action = "success" } } },
                { id = "g1", when = { event = "signal", name = "open" }, ["do"] = {
                    { action = "move", entity = "gate", by = { 0, 0, -6 }, rot = { 0, 0, 90 }, ms = 1000 },
                } },
                { id = "g2", when = { event = "move_end", entity = "gate" }, ["do"] = { { action = "signal", name = "opened" } } },
            },
        },
    }
    -- Five rules that each answer `x` with `x`.
    for i = 1, 5 do
        table.insert(DOC.scenario.rule, { id = "x" .. i, when = { event = "signal", name = "x" }, ["do"] = {
            { action = "signal", name = "ran" },
            { action = "signal", name = "x" },
        } })
    end

    log = {}
    function count(text)
        local n = 0
        for _, l in ipairs(log) do
            if l:find(text, 1, true) then n = n + 1 end
        end
        return n
    end
    function playing() return #sc:players() end
    function setup()
        assert(dlmp.save_map("signals", DOC))
        map = assert(dlmp.load_map("signals"))
        sc = assert(map:start_scenario({
            on_end = function(o) log[#log + 1] = "end " .. o end,
            on_signal = function(n, p)
                log[#log + 1] = "signal " .. n .. " " .. (p and p:id() or "-")
                if n == "hop" then
                    sc:leave(p)
                    sc:join(p)
                end
            end,
            on_error = function(t) log[#log + 1] = "error " .. t end,
            on_trace = function(e)
                if e.report then
                    log[#log + 1] = "trace report " .. e.report
                else
                    log[#log + 1] = ("trace %s %s done %d%s"):format(e.rule, e.event, e.done, e.outcome and (" " .. e.outcome) or "")
                end
            end,
        }))
        return sc:join(dlmp.get_player(0)) == true
    end
"#;

#[test]
fn a_signal_runs_each_rule_once_per_sending_and_stays_with_the_part_that_sent_it() {
    let mut run = Run::script("scenario_signals", SIGNALS);
    assert!(run.eval("return sc:signal('x', dlmp.get_player(0)) == true"));
    assert_eq!(run.count("signal ran 0"), 5, "each of the five rules runs once");
    assert_eq!(
        run.count("error scenario signals: signal 'x' is sent again by a rule it runs: a loop; the repeat is dropped"),
        1,
        "the loop is reported once"
    );
    assert_eq!(run.count("signal x"), 0, "a dropped signal reaches nobody");
    // The trace has each firing with how far it got, and the loop as a report of its own.
    assert_eq!(run.count("trace x"), 5);
    assert_eq!(run.count("trace x1 signal done 2"), 1);
    assert_eq!(run.count("trace report signal 'x' is sent again"), 1);

    assert!(run.eval("return sc:signal('fan', dlmp.get_player(0)) == true"));
    assert_eq!(run.count("signal scored 0"), 2, "two rules send it, so it runs twice");

    assert!(run.eval("return sc:signal('swap', dlmp.get_player(0)) == true"));
    assert_eq!(run.count("signal hop 0"), 1);
    assert_eq!(run.count("end "), 0, "the new part does not hear the old part's signal");
    assert!(run.eval("return playing() == 1"));

    assert!(run.eval("return sc:signal('open') == true"));
    let gate = crate::sdk::ObjectId(run.number("return map:object('gate'):id()"));
    run.h.session.advance(Duration::from_millis(1100));
    run.h.session.tick();
    crate::event_dispatch::lifecycle(&mut run.h.session, &mut run.h.host);
    let (pos, rot) = run.h.session.api().object_pose(gate).expect("there");
    assert!(
        (pos[2] - -1.0).abs() < 0.01 && (rot[2] - 90.0).abs() < 0.01,
        "{pos:?} {rot:?}"
    );
    assert_eq!(run.count("signal opened -"), 1, "the stop fires its rule for nobody");
    assert_eq!(run.count("error"), 1);
}

#[test]
fn a_bad_callback_is_a_lua_error_at_the_start() {
    let mut run = Run::new("scenario_opts");
    assert!(run.eval("sc:stop() return true"));
    assert!(run.eval("return not pcall(map.start_scenario, map, { on_end = 1 })"));
}

// Edges of the run: who an outcome reaches, which countdown a player sees, how far a chain through the game mode goes.
const EDGES: &str = r#"
    DOC = {
        checkpoint = { { id = "goal", pos = { 1, 42, 3 }, radius = 3 } },
        scenario = {
            var = { { name = "score", type = "int", scope = "player" } },
            timer = {
                { name = "lap", hud = "Lap" },
                { name = "round", hud = "Round" },
                { name = "mine", scope = "player", hud = "Mine" },
                { name = "idle", scope = "player", hud = "Idle" },
            },
            rule = {
                { id = "s1", when = { event = "start" }, ["do"] = {
                    { action = "timer_start", timer = "lap", seconds = 30 },
                    { action = "timer_start", timer = "round", seconds = 30 },
                    { action = "signal", name = "boot" },
                } },
                { id = "n1", when = { event = "signal", name = "nobody" }, ["do"] = { { action = "success" } } },
                { id = "j1", when = { event = "join" }, ["do"] = {
                    { action = "give_checkpoint", entity = "goal" },
                    { action = "timer_start", timer = "mine", seconds = 10 },
                } },
                { id = "g1", when = { event = "checkpoint_enter", entity = "goal" }, ["do"] = { { action = "success" } } },
                { id = "g2", when = { event = "checkpoint_enter", entity = "goal" },
                  ["if"] = { { check = "var", var = "score", op = "eq", value = 0 } },
                  ["do"] = { { action = "signal", name = "after" } } },
                { id = "l1", when = { event = "leave" }, ["do"] = { { action = "fail" } } },
                { id = "t1", when = { event = "signal", name = "stop_idle" }, ["do"] = { { action = "timer_stop", timer = "idle" } } },
                { id = "b1", when = { event = "zone_enter", entity = "gone" }, ["do"] = { { action = "fail" } } },
            },
        },
    }
    -- c<i> signals m<i>, and the game mode answers m<i> with c<i+1>: one chain through both sides.
    for i = 1, 40 do
        table.insert(DOC.scenario.rule, {
            id = "c" .. i,
            when = { event = "signal", name = "c" .. i },
            ["do"] = { { action = "signal", name = "m" .. i } },
        })
    end

    log = {}
    local show, hide = dlmp.show_countdown, dlmp.hide_countdown
    dlmp.show_countdown = function(p, spec)
        log[#log + 1] = "show " .. spec.label
        return show(p, spec)
    end
    dlmp.hide_countdown = function(p)
        log[#log + 1] = "hide"
        return hide(p)
    end
    function count(text)
        local n = 0
        for _, l in ipairs(log) do
            if l:find(text, 1, true) then n = n + 1 end
        end
        return n
    end
    function playing() return #sc:players() end
    function join() return sc:join(dlmp.get_player(0)) == true end

    function setup()
        assert(dlmp.save_map("edges", DOC))
        map = assert(dlmp.load_map("edges"))
        sc = assert(map:start_scenario({
            on_end = function(o, p)
                log[#log + 1] = "end " .. o .. " " .. (p and p:id() or "all")
                if p and rejoin then sc:join(p) end
            end,
            on_signal = function(n, p)
                log[#log + 1] = "signal " .. n
                if n == "boot" then
                    log[#log + 1] = "again " .. select(2, map:start_scenario())
                end
                local i = n:match("^m(%d+)$")
                if i then sc:signal("c" .. (tonumber(i) + 1)) end
            end,
            on_error = function(t) log[#log + 1] = "error " .. t end,
        }))
        return true
    end

    -- A map unloaded by the first callback of its start, and a stopped map nobody holds any more.
    function unload_while_starting(callback)
        local m = assert(dlmp.load_map("edges", { virtual_world = 5 }))
        local s = assert(m:start_scenario({ [callback] = function() m:unload() end }))
        return not s:is_running()
    end
    function forget()
        local m = assert(dlmp.load_map("edges", { virtual_world = 6 }))
        assert(m:start_scenario())
        m:unload()
        weak = setmetatable({ m }, { __mode = "v" })
        return true
    end
    function forgotten()
        collectgarbage()
        collectgarbage()
        return weak[1] == nil
    end
"#;

#[test]
fn outcomes_countdowns_and_chains_keep_to_their_player_and_event() {
    let mut run = Run::script("scenario_edges", EDGES);
    assert_eq!(run.count("again the map's scenario is already running"), 1);
    assert!(run.eval("return unload_while_starting('on_error')"));
    assert!(run.eval("return unload_while_starting('on_signal')"));
    assert!(run.eval("return forget()"));
    // A cancelled timer leaves the registry at the next tick.
    let now = run.h.session.now();
    run.h.tick_timers(now + Duration::from_millis(100));
    assert!(
        run.eval("return forgotten()"),
        "an unloaded map and its stopped scenario are collected"
    );

    assert!(run.eval("return join()"));
    assert_eq!(run.count("show Round"), 1, "the shared countdown started last");
    assert_eq!(run.count("show Lap"), 0);
    assert_eq!(run.count("show Mine"), 1);
    assert!(run.eval("return sc:signal('stop_idle', dlmp.get_player(0)) == true"));
    assert_eq!(
        run.count("hide"),
        0,
        "a timer that does not run hides no other countdown"
    );

    run.walk(GOAL);
    assert_eq!(run.count("end success 0"), 1);
    assert_eq!(run.count("end fail"), 0, "an outcome fires no leave rules");
    assert_eq!(
        run.count("signal after"),
        0,
        "the rest of the event skips a player who is done"
    );
    assert_eq!(run.count("hide"), 1, "the player's countdown goes");
    assert_eq!(run.count("error"), 1, "only the broken rule at the start");

    assert!(run.eval("return sc:signal('nobody') == true"));
    assert_eq!(
        run.count("error scenario edges: rule n1, do 1 (success): success needs a player"),
        1,
        "an outcome for this player in a firing for nobody fails it"
    );
    assert!(run.eval("return sc:is_running()"));

    run.walk(START);
    assert!(run.eval("return join() and sc:leave(dlmp.get_player(0)) == true"));
    assert_eq!(run.count("end fail 0"), 1, "a leave rule's outcome is reported once");
    assert!(run.eval("rejoin = true return join() and sc:leave(dlmp.get_player(0)) == true"));
    assert_eq!(run.count("end fail 0"), 2);
    assert!(
        run.eval("rejoin = false return playing() == 1"),
        "the part begun by on_end stays"
    );
    assert!(run.eval("return sc:leave(dlmp.get_player(0)) == true"));

    // Each link raises two signals: c<i> from the game mode, m<i> from the rule.
    assert!(run.eval("return join() and sc:signal('c1') == true"));
    assert_eq!(run.count("signal m32"), 1);
    assert_eq!(
        run.count("signal m33"),
        0,
        "the game mode's answers count against the event"
    );
    assert_eq!(run.count("one event raised 64 signals; the rest are dropped"), 1);

    let hidden = run.count("hide");
    assert!(run.eval("sc:stop() return playing() == 0"));
    assert_eq!(run.count("hide"), hidden + 1, "the stop takes the countdown");
}

// A rule's branches: `do` when every `if` and one of `any` hold, `else` when they do not, neither after a failed check.
const BRANCHES: &str = r#"
    DOC = {
        object = { { id = "bag", model = 1550, pos = { 12, 2, 3 }, rot = { 0, 0, 0 }, spawn = false } },
        scenario = {
            var = {
                { name = "score", type = "int", scope = "player" },
                { name = "armed", type = "flag", scope = "player" },
            },
            rule = {
                { id = "b1", when = { event = "signal", name = "try" },
                  ["if"] = { { check = "var", var = "score", op = "ge", value = 2 } },
                  any = {
                    { check = "var", var = "armed", op = "eq", value = true },
                    { check = "in_vehicle" },
                  },
                  ["do"] = { { action = "signal", name = "yes" } },
                  ["else"] = { { action = "signal", name = "no" } } },
                { id = "b2", when = { event = "signal", name = "only" },
                  ["if"] = { { check = "var", var = "score", op = "lt", value = 0 } },
                  ["do"] = { { action = "signal", name = "yes" } } },
                { id = "b3", when = { event = "signal", name = "bad" },
                  ["do"] = { { action = "move", entity = "bag", by = { 0, 0, 1 } } },
                  ["else"] = { { action = "signal", name = "no" } } },
                { id = "u1", when = { event = "signal", name = "up" },
                  ["do"] = { { action = "add_var", var = "score", value = 2 } } },
                { id = "u2", when = { event = "signal", name = "arm" },
                  ["do"] = { { action = "set_var", var = "armed", value = true } } },
            },
        },
    }
    log = {}
    function count(text)
        local n = 0
        for _, l in ipairs(log) do
            if l:find(text, 1, true) then n = n + 1 end
        end
        return n
    end
    function try(name) return sc:signal(name, dlmp.get_player(0)) == true end
    function setup()
        assert(dlmp.save_map("branches", DOC))
        map = assert(dlmp.load_map("branches"))
        sc = assert(map:start_scenario({
            on_signal = function(n) log[#log + 1] = "signal " .. n end,
            on_error = function(t) log[#log + 1] = "error " .. t end,
            on_trace = function(e)
                if not e.report then
                    local failed = e.failed_if and ("if " .. e.failed_if) or e.failed_any and "any" or "-"
                    log[#log + 1] = ("trace %s %s %s done %d"):format(e.rule, e.branch or "-", failed, e.done)
                end
            end,
        }))
        return sc:join(dlmp.get_player(0)) == true
    end
"#;

#[test]
fn a_rule_runs_do_when_its_conditions_hold_and_else_when_they_do_not() {
    let mut run = Run::script("scenario_branches", BRANCHES);
    assert!(run.eval("return try('try')"));
    assert_eq!(run.count("signal no"), 1, "if fails: else");
    assert_eq!(run.count("trace b1 else if 1 done 1"), 1);

    assert!(run.eval("return try('up') and try('try')"));
    assert_eq!(run.count("signal no"), 2, "if holds, none of any: else");
    assert_eq!(run.count("trace b1 else any done 1"), 1);

    assert!(run.eval("return try('arm') and try('try')"));
    assert_eq!(run.count("signal yes"), 1, "if holds and one of any: do");
    assert_eq!(run.count("trace b1 do - done 1"), 1);

    assert!(run.eval("return try('only')"));
    assert_eq!(run.count("trace b2 - if 1 done 0"), 1, "no else: nothing runs");
    assert_eq!(run.count("signal yes"), 1);

    assert!(run.eval("return try('bad')"));
    assert_eq!(run.count("error scenario branches: rule b3, do 1 (move)"), 1);
    assert_eq!(run.count("trace b3 do - done 0"), 1);
    assert_eq!(run.count("signal no"), 2, "a failed action of do does not run else");

    // A signal without a player cannot check a player's variable: neither branch runs.
    assert!(run.eval("return sc:signal('try') == true"));
    assert_eq!(run.count("error scenario branches: rule b1, if 1 (var)"), 1);
    assert_eq!(run.count("trace b1 - if 1 done 0"), 1);
    assert_eq!((run.count("signal no"), run.count("signal yes")), (2, 1));
}
