//! Resource lifecycle: the dispatch context, start rollback, the time guard, ownership across resources and players that leave.

use super::*;
use crate::test_support::Harness;

#[test]
fn top_level_actions_are_rejected_even_under_a_production_boot() {
    // The production boot wraps the WHOLE resource start in with_api; the
    // facade must still be unreachable from top-level chunks — SDK actions
    // are valid only inside handler/timer dispatch. An unguarded top-level
    // action is a load error, hence a fail-closed start.
    let mut h = Harness::new();
    let script = "dlmp.set_spawn_point({ x = 1.0, y = 2.0, z = 3.0 })";
    let default_spawn = h.session.api().spawn_point();
    let (result, sends) =
        h.run_in_dispatch(|h| h.start_resource("t", vec![("server.lua".into(), script.into())], |_| {}));
    assert!(result.is_err(), "load-time SDK action must fail the start");
    assert!(sends.is_empty());
    assert_eq!(
        h.session.api().spawn_point(),
        default_spawn,
        "the session was not mutated"
    );
}

#[test]
fn failed_resource_start_rolls_back_created_pickups() {
    // A resource_start handler creates a pickup through the facade and THEN
    // fails: the fail-closed rollback must remove the pickup from the
    // session too, not just drop the owner record.
    let mut h = Harness::new();
    let script = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                assert(dlmp.create_pickup({ model = 1240, x = 1.0, y = 2.0, z = 3.0 }) ~= nil)
                error("startup boom after creating a pickup")
            end)
        "#;
    let (result, _sends) =
        h.run_in_dispatch(|h| h.start_resource("t", vec![("server.lua".into(), script.into())], |_| {}));
    assert!(result.is_err(), "the start must fail");
    assert!(
        h.host
            .registries
            .borrow()
            .owned
            .every::<crate::sdk::PickupId>()
            .is_empty()
    );
    // The pickup is gone server-side: removing it again honestly fails.
    assert!(h.session.api().remove_pickup(crate::sdk::PickupId(0)).is_err());
}

#[test]
fn stop_of_a_pickup_owning_resource_requires_a_dispatch_context() {
    let mut h = Harness::new();
    let script = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                assert(dlmp.create_pickup({ model = 1240, x = 1.0, y = 2.0, z = 3.0 }) ~= nil)
            end)
        "#;
    let (result, _sends) =
        h.run_in_dispatch(|h| h.start_resource("t", vec![("server.lua".into(), script.into())], |_| {}));
    let id = result.expect("start");

    // A bare stop cannot remove the owned pickup through the facade: it is
    // rejected up front, nothing is torn down, the resource keeps running.
    assert!(matches!(
        h.host.stop_resource(id),
        Err(crate::resource::ResourceError::NoDispatchContext)
    ));
    assert_eq!(h.host.owned_pickup_count(id), 1);
    assert_eq!(h.host.event_handler_count(id), 1);

    // The same stop under with_api succeeds and removes the pickup.
    let (stopped, _sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    stopped.expect("stop under with_api");
    assert_eq!(h.host.owned_pickup_count(id), 0);
    assert!(h.session.api().remove_pickup(crate::sdk::PickupId(0)).is_err());
}

#[test]
fn actions_require_a_dispatch_context() {
    let mut h = Harness::new();
    // At script load time no facade is installed — a dlmp action is a Lua
    // error (programming error), catchable with pcall.
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local ok, err = pcall(function() return dlmp.get_player(0) end)
            assert(ok == false)
            assert(string.find(tostring(err), "dispatch context") ~= nil)
            probe("checked")
            "#,
    );
    assert_eq!(*log.borrow(), vec!["checked"]);
}

#[test]
fn runaway_callback_is_killed_by_the_time_guard() {
    let _limit = crate::resource::dispatch::short_time_limit();
    let mut h = Harness::new();
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                probe("entered")
                while true do end
            end)
            dlmp.set_timer(60, 1, function()
                probe("survivor")
            end)
            "#,
    );

    let base = h.session.now();
    let started = Instant::now();
    let _sends = h.tick_timers(base + Duration::from_millis(70));
    // The runaway callback was cut off at the budget instead of hanging
    // the loop, and the next callback still ran.
    assert!(started.elapsed() < Duration::from_secs(10), "watchdog cut the loop");
    assert_eq!(*log.borrow(), vec!["entered", "survivor"]);
    // The VM survives: the host still evals in it.
    assert!(crate::resource::tests::eval_bool(&h.host, id, "return 1 + 1 == 2"));
}

#[test]
fn the_callback_context_is_set_without_running_the_resources_metamethods() {
    // Every metamethod here spins for seconds, far past the budget: the server must not run them outside a callback,
    // where no time limit applies. Bounded, so a regression fails the test instead of hanging it.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local d, probe, tostring, setmetatable = dlmp, probe, tostring, setmetatable
            d.set_timer(50, 1, function()
                probe(tostring(d.this_resource ~= nil))
            end)
            local function slow() for _ = 1, 3e9 do end end
            setmetatable(d, { __index = slow, __newindex = slow })
            dlmp = nil
            setmetatable(_G, { __index = slow, __newindex = slow })
            "#,
    );

    let base = h.session.now();
    let started = Instant::now();
    let _sends = h.tick_timers(base + Duration::from_millis(70));
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the dispatch took {:?}",
        started.elapsed()
    );
    assert_eq!(*log.borrow(), vec!["true"], "the context reached the callback");
}

#[test]
fn a_loop_around_pcall_or_xpcall_ends_with_its_callback() {
    // Each loop would outlive its callback 40 times over: a loop that ends only by its count reaches `outlived`.
    let _limit = crate::resource::dispatch::short_time_limit();
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local function spin() while true do end end
            -- Bounded: before the fix the handler ran with hooks off, and an endless one hung the test.
            local function slow_handler() for _ = 1, 1e7 do end end
            local function loop(name, body)
                probe(name)
                for _ = 1, 40 do body() end
                probe(name .. " outlived")
            end
            dlmp.set_timer(50, 1, function() loop("pcall", function() pcall(spin) end) end)
            dlmp.set_timer(51, 1, function() loop("xpcall", function() xpcall(spin, slow_handler) end) end)
            dlmp.set_timer(52, 1, function() loop("nested", function() pcall(pcall, pcall, spin) end) end)
            dlmp.set_timer(53, 1, function()
                probe("error")
                while true do pcall(error, "again") end
            end)
            dlmp.set_timer(60, 1, function()
                local ok, err = pcall(error, "caught")
                probe(tostring(ok) .. " " .. err .. " " .. select('#', pcall(function() return 1, nil, 3 end)))
                local ran = false
                ok, err = pcall(xpcall, function() ran = true end, nil)
                probe("handler " .. tostring(ok) .. " " .. tostring(ran))
            end)
            "#,
    );

    let base = h.session.now();
    let _sends = h.tick_timers(base + Duration::from_millis(70));
    // Within the time limit pcall still catches and returns every value, and xpcall still checks its handler first.
    assert_eq!(
        *log.borrow(),
        vec![
            "pcall",
            "xpcall",
            "nested",
            "error",
            "false caught 4",
            "handler false false"
        ]
    );
}

#[test]
fn a_resource_gets_no_finalizer() {
    // Lua runs finalizers with hooks off, so the time guard could never stop one.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local ok, err = pcall(setmetatable, {}, { __gc = function() while true do end end })
            probe(tostring(ok) .. " " .. err)
            local mt = { __index = {} }
            probe(tostring(getmetatable(setmetatable({}, mt)) == mt))
            "#,
    );
    assert_eq!(*log.borrow(), vec!["false __gc is not available in a resource", "true"]);
}

#[test]
fn a_vm_past_its_memory_limit_fails_the_callback_and_keeps_running() {
    let _memory = crate::resource::dispatch::test_memory_limit(16 * 1024 * 1024);
    let mut h = Harness::new();
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                probe("rep " .. tostring(select(2, pcall(string.rep, "x", 1 << 30))))
                local held = {}
                for i = 1, 1e8 do held[i] = tostring(i) end
                probe("unreachable")
            end)
            dlmp.set_timer(60, 1, function()
                probe("survivor")
            end)
            "#,
    );

    let base = h.session.now();
    let _sends = h.tick_timers(base + Duration::from_millis(70));
    assert_eq!(*log.borrow(), vec!["rep not enough memory", "survivor"]);
    assert!(h.host.vm_of(id).expect("vm").used_memory() < 16 * 1024 * 1024);
    assert!(crate::resource::tests::eval_bool(
        &h.host,
        id,
        "return #string.rep('x', 1000) == 1000"
    ));
}

#[test]
fn another_resource_may_destroy_an_owned_vehicle_or_pickup_and_the_owner_record_goes_with_it() {
    // Ownership is cleanup only: resource b destroys what a created, a's records drop and its stop has nothing left
    // to remove.
    use crate::sdk::{PickupBehavior, PickupId, PickupInteracted, VehicleId};
    let mut h = Harness::new();
    let owner = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                assert(dlmp.create_vehicle({ model = 411, x = 0.0, y = 0.0, z = 3.0 }))
                assert(dlmp.create_pickup({ model = 1240, x = 1.0, y = 2.0, z = 3.0 }))
            end)
        "#;
    let (a, _sends) = h.run_in_dispatch(|h| h.start_resource("a", vec![("server.lua".into(), owner.into())], |_| {}));
    let a = a.expect("start a");
    let (_b, log) = start_with_probe(
        &mut h,
        "b",
        r#"
            dlmp.add_event_handler("pickup_interact", dlmp.root, function(_, pickup)
                probe("pickup " .. tostring(dlmp.destroy_pickup(pickup)))
            end)
            dlmp.set_timer(50, 1, function()
                for _, v in ipairs(dlmp.vehicles()) do
                    probe("vehicle " .. tostring(dlmp.destroy_vehicle(v)))
                end
            end)
            "#,
    );
    let base = h.session.now();
    {
        h.run_in_dispatch(|h| {
            h.tick_timers(base + Duration::from_millis(60));
            h.dispatch_pickup_interact(&PickupInteracted {
                player: PlayerId(0),
                pickup: PickupId(1),
                behavior: PickupBehavior::Collectible,
                model: 1240,
            });
        });
    }
    assert_eq!(*log.borrow(), vec!["vehicle true", "pickup true"]);
    assert_eq!(h.host.owned_vehicle_count(a), 0);
    assert_eq!(h.host.owned_pickup_count(a), 0);
    assert!(h.session.api().vehicle(VehicleId(1)).is_none());

    // Nothing owned is left, so even a bare stop (no facade) goes through.
    h.host.stop_resource(a).expect("stop a");
}

#[test]
fn a_player_handle_held_past_its_disconnect_does_not_reach_the_next_player_of_that_id() {
    // A player id is a reusable slot, the handle is of one connection: it stays equal to itself through
    // player_disconnect and never acts on a newcomer who takes the id.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local held
            dlmp.add_event_handler("player_connect", dlmp.root, function(p)
                held = held or p
            end)
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p)
                probe("gone " .. p:id() .. " " .. tostring(p:name()) .. " " .. tostring(p == held))
            end)
            dlmp.set_timer(50, 1, function()
                local now = dlmp.get_player(0)
                local ok, err = held:send_message("x")
                probe("held " .. held:id() .. " " .. tostring(held:name()) .. " " .. tostring(ok) .. " " .. tostring(err))
                probe("newcomer " .. now:name() .. " " .. now:money() .. " " .. tostring(now == held))
                probe("argument " .. tostring(select(2, dlmp.send_message(held, "x"))))
            end)
            "#,
    );
    connect(&mut h.session, host_addr(1));
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    h.session.closed(host_addr(1));
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    connect(&mut h.session, host_addr(2));
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    h.session.advance(Duration::from_millis(60));
    crate::event_dispatch::after_timers(&mut h.session, &mut h.host);
    assert_eq!(
        *log.borrow(),
        vec![
            "gone 0 nil true",
            "held 0 nil nil no such player id 4294967295",
            "newcomer p127.0.0.2:5555 0 false",
            "argument no such player id 4294967295",
        ]
    );
}

#[test]
fn a_player_who_leaves_while_counted_dead_dies_before_its_disconnect() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_death", dlmp.root, function(p)
                probe("death " .. p:id())
            end)
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p)
                probe("gone " .. p:id())
            end)
            "#,
    );
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    h.session.handle(
        Inbound::PlayerSync {
            seq: 1,
            frame: crate::protocol::Frame {
                hp: 100.0,
                ..Default::default()
            },
        },
        host_addr(1),
    );
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    h.session.api().set_health(PlayerId(0), 0.0).expect("kill");
    h.session.closed(host_addr(1));
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    assert_eq!(*log.borrow(), vec!["death 0", "gone 0"]);
}

#[test]
fn a_player_kicked_from_a_death_handler_while_counted_dead_dies_before_its_disconnect() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("player_death", dlmp.root, function(p)
                probe("death " .. p:id())
                if p:id() == 0 then
                    dlmp.get_player(1):kick("x")
                end
            end)
            dlmp.add_event_handler("player_disconnect", dlmp.root, function(p)
                probe("gone " .. p:id())
            end)
            "#,
    );
    let mut tokens = Vec::new();
    for id in 0..2u32 {
        let a = host_addr(id as u8 + 1);
        let token = connect(&mut h.session, a).token;
        spawn_player(&mut h.session, a, id);
        h.session.handle(
            Inbound::PlayerSync {
                seq: 1,
                frame: crate::protocol::Frame {
                    hp: 100.0,
                    ..Default::default()
                },
            },
            a,
        );
        tokens.push(token);
    }
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    h.session.api().set_health(PlayerId(1), 0.0).expect("counted dead");
    h.session.handle(
        Inbound::DeathReport {
            event_id: 1,
            weapon: 0,
            anim_group: 0,
            anim: 15,
        },
        host_addr(1),
    );
    crate::event_dispatch::after_packet(&mut h.session, &mut h.host);
    assert_eq!(*log.borrow(), vec!["death 0", "death 1", "gone 1"]);
}

#[test]
fn every_destroy_drops_the_owner_record_also_for_an_entity_already_gone() {
    // One entity of each owned kind. A destroy answers true and leaves no record; once the entity was removed past the
    // resource it answers nil, err, and leaves no record either.
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            function make()
                local p = dlmp.get_player(0)
                made = {
                    { dlmp.destroy_pickup, assert(dlmp.create_pickup({ model = 1240, x = 0, y = 0, z = 3 })) },
                    { dlmp.destroy_vehicle, assert(dlmp.create_vehicle({ model = 411, x = 5, y = 0, z = 3 })) },
                    { dlmp.destroy_label, assert(dlmp.create_label({ text = "shop", x = 0, y = 0, z = 0 })) },
                    { dlmp.destroy_blip, assert(dlmp.create_blip({ x = 1, y = 2, z = 3, icon = 7 })) },
                    { dlmp.destroy_objective_marker, assert(dlmp.create_objective_marker({ x = 1, y = 2, z = 3, icon = "flag" })) },
                    {
                        dlmp.destroy_gang_zone,
                        assert(dlmp.create_gang_zone({ min_x = 1, min_y = 2, max_x = 3, max_y = 4 })),
                    },
                    {
                        dlmp.restore_buildings,
                        assert(dlmp.remove_buildings({ model = 17697, x = 2494.3, y = -1696.2, z = 17.1, radius = 2 })),
                    },
                    { dlmp.reset_sea_level, assert(dlmp.set_sea_level({ level = 10 })) },
                    { dlmp.reset_world_gravity, assert(dlmp.set_world_gravity({ gravity = 0.004 })) },
                    { dlmp.reset_world_properties, assert(dlmp.set_world_properties({ high_jump = true })) },
                    { dlmp.reset_world_ceilings, assert(dlmp.set_world_ceilings({ jetpack = 30 })) },
                    { dlmp.reset_world_game_speed, assert(dlmp.set_world_game_speed({ speed = 0.5 })) },
                    { dlmp.reset_traffic_lights, assert(dlmp.set_traffic_lights({ cycle = false })) },
                    { dlmp.destroy_checkpoint, assert(dlmp.create_checkpoint({ player = p, x = 1, y = 2, z = 3 })) },
                    {
                        dlmp.destroy_colshape,
                        assert(dlmp.create_colshape({ kind = "cylinder", x = 0, y = 0, z = 0, radius = 4, height = 6 })),
                    },
                    { dlmp.destroy_object, assert(dlmp.create_object({ model = 3095, x = 0, y = 0, z = 3 })) },
                    { dlmp.destroy_actor, assert(dlmp.create_actor({ model = 28, x = 0, y = 0, z = 3 })) },
                    { dlmp.destroy_team, assert(dlmp.create_team({ name = "Red" })) },
                    { dlmp.destroy_voice_channel, assert(dlmp.create_voice_channel({ name = "Radio" })) },
                }
                return true
            end
            function destroy_all(gone)
                for i, m in ipairs(made) do
                    local ok, err = m[1](m[2])
                    if gone then
                        assert(ok == nil and type(err) == "string", "entry " .. i .. " is already gone")
                    else
                        assert(ok == true and err == nil, "entry " .. i .. ": " .. tostring(err))
                    end
                end
                return true
            end
        "#;
    let (id, _log) = start_with_probe(&mut h, "owner", script);
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code)
                .eval::<bool>()
                .unwrap_or_else(|e| panic!("{code}: {e}"))
        })
        .0
    };

    assert!(eval(&mut h, "return make()"));
    assert_eq!(h.host.registries.borrow().owned.of(id).len(), 19);
    assert!(eval(&mut h, "return destroy_all(false)"));
    assert!(h.host.registries.borrow().owned.of(id).is_empty());

    assert!(eval(&mut h, "return make()"));
    let entities = h.host.registries.borrow().owned.of(id);
    assert_eq!(entities.len(), 19);
    {
        let mut api = h.session.api();
        for entity in entities {
            entity.remove(&mut api).expect("alive");
        }
    }
    assert!(eval(&mut h, "return destroy_all(true)"));
    assert!(h.host.registries.borrow().owned.of(id).is_empty());
}

#[test]
fn a_resource_lists_its_own_live_entities_and_nothing_after_a_stop() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            local kinds = { "objects", "actors", "pickups", "labels", "blips", "objective_markers", "world_markers",
                "gang_zones", "checkpoints", "colshapes", "weapons", "sounds", "effects", "teams", "voice_channels",
                "building_removals" }
            function make()
                local p = dlmp.get_player(0)
                local base = assert(dlmp.create_object({ model = 3095, x = 0, y = 0, z = 3 }))
                made = {
                    objects = { base, assert(dlmp.create_object({ model = 1225, x = 4, y = 0, z = 3 })) },
                    actors = { assert(dlmp.create_actor({ model = 28, x = 0, y = 0, z = 3 })) },
                    pickups = { assert(dlmp.create_pickup({ model = 1240, x = 0, y = 0, z = 3 })) },
                    labels = { assert(dlmp.create_label({ text = "shop", x = 0, y = 0, z = 0 })) },
                    blips = { assert(dlmp.create_blip({ x = 1, y = 2, z = 3, icon = 7 })) },
                    objective_markers = { assert(dlmp.create_objective_marker({ x = 1, y = 2, z = 3 })) },
                    world_markers = { assert(dlmp.create_world_marker({ x = 1, y = 2, z = 3 })) },
                    gang_zones = { assert(dlmp.create_gang_zone({ min_x = 1, min_y = 2, max_x = 3, max_y = 4 })) },
                    checkpoints = { assert(dlmp.create_checkpoint({ player = p, x = 1, y = 2, z = 3 })) },
                    colshapes = { assert(dlmp.create_colshape({ kind = "cylinder", x = 0, y = 0, z = 0, radius = 4,
                        height = 6 })) },
                    weapons = { assert(dlmp.create_weapon({ weapon = 31, x = 0, y = 0, z = 3 })) },
                    sounds = { assert(dlmp.create_sound({ url = "https://radio.example.com/a.mp3", x = 0, y = 0, z = 3 })) },
                    effects = { assert(dlmp.create_effect({ effect = "smoke", x = 0, y = 0, z = 3 })) },
                    teams = { assert(dlmp.create_team({ name = "Red" })) },
                    voice_channels = { assert(dlmp.create_voice_channel({ name = "Radio" })) },
                    building_removals = { assert(dlmp.remove_buildings({ model = 3095, x = 0, y = 0, z = 0,
                        radius = 10 })) },
                }
                -- Goes with its parent; its owner record stays until the stop.
                child = assert(dlmp.create_object({ model = 1225, attach_to = base, z = 1 }))
                table.insert(made.objects, child)
                return true
            end
            function counts()
                local out = {}
                for _, kind in ipairs(kinds) do
                    out[#out + 1] = #dlmp[kind]()
                end
                return table.concat(out, " ")
            end
            function listed_as_made()
                for _, kind in ipairs(kinds) do
                    local list = dlmp[kind]()
                    assert(#list == #made[kind], kind .. ": " .. #list)
                    for i, e in ipairs(list) do
                        assert(e == made[kind][i], kind .. " " .. i)
                    end
                end
                return true
            end
            function destroy_some()
                assert(dlmp.destroy_object(made.objects[1]) and dlmp.destroy_label(made.labels[1]))
                local objects = dlmp.objects()
                return #objects == 1 and objects[1] == made.objects[2] and #dlmp.labels() == 0
            end
        "#;
    let counts = |h: &mut Harness, id| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load("return counts()")
                .eval::<String>()
                .expect("counts")
        })
        .0
    };
    let none = "0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0";
    let (a, _) = start_with_probe(&mut h, "a", script);
    let (b, _) = start_with_probe(&mut h, "b", script);
    assert_eq!(counts(&mut h, a), none);

    assert!(eval(&mut h, a, "return make()"));
    assert_eq!(counts(&mut h, a), "3 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1");
    assert_eq!(counts(&mut h, b), none, "another resource's entities are not listed");
    assert!(eval(&mut h, b, "return make()"));
    assert!(eval(&mut h, a, "return listed_as_made()"));
    assert!(eval(&mut h, b, "return listed_as_made()"));
    assert!(
        eval(&mut h, a, "return destroy_some()"),
        "the child went with its parent"
    );

    h.run_in_dispatch(|h| h.stop_resource(a)).0.expect("stopped");
    assert!(
        !h.host.registries.borrow().owned.holds_any(a),
        "a stop drops the owner records"
    );
    let (a, _) = start_with_probe(&mut h, "a", script);
    assert_eq!(counts(&mut h, a), none, "a stop takes the entities along");
    assert!(eval(&mut h, b, "return listed_as_made()"));
}
