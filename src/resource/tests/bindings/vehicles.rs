//! Vehicle bindings: creation, readers, params, trains, trailers, winches and remote control.

use super::*;
use crate::test_support::Harness;

#[test]
fn resource_vehicles_read_back_and_are_removed_on_stop() {
    // Dlmp.create_vehicle returns a handle whose reads come from the server state; a bad
    // spec is nil, err; destroy drops the ownership record; stop removes the survivors through the facade.
    let mut h = Harness::new();
    let script = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                local v = assert(dlmp.create_vehicle({
                    model = 411, x = 1.0, y = 2.0, z = 3.0, heading = 90.0, color1 = 3, color2 = 126,
                }))
                assert(v:model() == 411)
                local x, y, z = v:position()
                assert(x == 1.0 and y == 2.0 and z == 3.0)
                assert(v:heading() == 90.0)
                local c1, c2 = v:colors()
                assert(c1 == 3 and c2 == 126)
                assert(tostring(v) == "vehicle:" .. v:id())

                local bad, err = dlmp.create_vehicle({ model = 399, x = 0.0, y = 0.0, z = 0.0 })
                assert(bad == nil and err:find("vehicle model 399"))

                local doomed = assert(dlmp.create_vehicle({ model = 400, x = 4.0, y = 5.0, z = 6.0 }))
                assert(dlmp.destroy_vehicle(doomed) == true)
                local gone, why = doomed:model()
                assert(gone == nil and why:find("not found"))
            end)
        "#;
    let (result, _sends) =
        h.run_in_dispatch(|h| h.start_resource("t", vec![("server.lua".into(), script.into())], |_| {}));
    let id = result.expect("start");
    assert_eq!(h.host.owned_vehicle_count(id), 1);
    assert!(h.session.api().vehicle(crate::sdk::VehicleId(1)).is_some());

    let (stopped, _sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    stopped.expect("stop");
    assert_eq!(h.host.owned_vehicle_count(id), 0);
    assert!(h.session.api().vehicle(crate::sdk::VehicleId(1)).is_none());
    assert!(h.session.api().remove_vehicle(crate::sdk::VehicleId(2)).is_err());
}

#[test]
fn handling_from_lua_takes_each_property_in_its_own_type() {
    let mut h = Harness::new();
    let script = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                local car = assert(dlmp.create_vehicle({ model = 411, x = 0.0, y = 0.0, z = 3.0 }))
                assert(dlmp.set_vehicle_handling(car, "abs", true) == true)
                assert(dlmp.set_vehicle_handling(car, "number_of_gears", 4) == true)
                assert(dlmp.set_vehicle_handling(car, "mass", 2500.5) == true)
                local h = assert(car:handling())
                assert(h.abs == true and h.number_of_gears == 4 and h.mass == 2500.5)

                local ok, err = dlmp.set_vehicle_handling(car, "number_of_gears", true)
                assert(ok == nil and err:find("number_of_gears takes a number"))
                ok, err = dlmp.set_vehicle_handling(car, "abs", 0)
                assert(ok == nil and err:find("abs takes a boolean"))
                ok, err = dlmp.set_vehicle_handling(car, "mass", "2500")
                assert(ok == nil and err:find("mass takes a number"))
                ok, err = dlmp.set_vehicle_handling(car, "wheelbase", 1)
                assert(ok == nil and err:find("unknown handling property"))

                h = assert(car:handling())
                assert(h.abs == true and h.number_of_gears == 4 and h.mass == 2500.5)
                assert(dlmp.set_vehicle_handling(car, "abs", nil) == true)
                assert(car:handling().abs == false)
            end)
        "#;
    let (result, _sends) =
        h.run_in_dispatch(|h| h.start_resource("t", vec![("server.lua".into(), script.into())], |_| {}));
    result.expect("start");
}

#[test]
fn an_rc_is_given_read_taken_back_and_its_enter_and_exit_dispatched_from_lua() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local rc
            dlmp.add_event_handler("player_remote_exit", dlmp.root, function(player, vehicle, reason)
                probe("exit " .. player:id() .. " " .. tostring(vehicle == rc) .. " " .. reason)
            end)
            dlmp.add_event_handler("player_remote_enter", dlmp.root, function(player, vehicle)
                probe("enter " .. player:id() .. " " .. tostring(vehicle == rc))
                return false
            end)
            dlmp.set_timer(50, 1, function()
                local sp = dlmp.get_player(0)
                local x, y, z = sp:position()
                rc = assert(dlmp.create_vehicle({ model = 441, x = x + 3.0, y = y, z = z }))
                local car = assert(dlmp.create_vehicle({ model = 411, x = x + 6.0, y = y, z = z }))
                local ok, err = dlmp.set_remote_vehicle(sp, car)
                probe("car " .. tostring(ok) .. " " .. tostring(err:find("not an RC") ~= nil))
                probe("give " .. tostring(select(2, dlmp.set_remote_vehicle(sp, rc)) or true))
                probe("read " .. tostring(sp:remote_vehicle() == rc) .. " " .. tostring(rc:remote_controller() == sp))
                probe("detonation " .. tostring(rc:rc_detonation()) .. " " .. tostring(dlmp.set_vehicle_rc_detonation(rc, false)) .. " " .. tostring(rc:rc_detonation()))
                probe("range " .. dlmp.rc_range() .. " " .. tostring(dlmp.set_rc_range(100)) .. " " .. dlmp.rc_range())
                probe("remove " .. tostring(dlmp.remove_remote_vehicle(sp)) .. " " .. tostring(sp:remote_vehicle()) .. " " .. tostring(rc:remote_controller()))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    {
        h.run_in_dispatch(|h| {
            h.dispatch_player_remote_exit(&crate::sdk::PlayerRemoteExit {
                player: PlayerId(0),
                vehicle: crate::sdk::VehicleId(1),
                reason: crate::sdk::RemoteExitReason::Range,
            })
        });
        let refused = h
            .run_in_dispatch(|h| {
                h.dispatch_player_remote_enter(&crate::sdk::RemoteEnterRequest {
                    player: PlayerId(0),
                    vehicle: crate::sdk::VehicleId(1),
                })
            })
            .0;
        assert!(refused, "a handler returning false refuses the take");
    }
    assert_eq!(
        *log.borrow(),
        vec![
            "car nil true",
            "give true",
            "read true true",
            "detonation true true false",
            "range 150.0 true 100.0",
            "remove true nil nil",
            "exit 0 true range",
            "enter 0 true",
        ]
    );
}

// A check that reads what a client has streamed runs the deferred pass first, and its shows go ahead of the change.
#[test]
fn an_rc_created_in_the_same_callback_is_shown_before_it_is_given() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local sp = dlmp.get_player(0)
                local x, y, z = sp:position()
                local rc = assert(dlmp.create_vehicle({ model = 441, x = x + 3.0, y = y, z = z }))
                probe("give " .. tostring(dlmp.set_remote_vehicle(sp, rc)))
            end)
            "#,
    );
    let base = h.session.now();
    let sends = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["give true"]);
    let shown = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::VehicleSync { active: true, .. }))
        .expect("the RC is shown");
    let given = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::VehicleRemote { .. }))
        .expect("the RC is given");
    assert!(shown < given, "the show goes first on the stream");
}

// An action that addresses what clients are shown runs the deferred pass first: a vehicle created in the same callback is
// shown before its velocity, which its show does not carry, is sent.
#[test]
fn a_velocity_set_right_after_the_create_reaches_the_client() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local x, y, z = dlmp.get_player(0):position()
                local car = assert(dlmp.create_vehicle({ model = 411, x = x + 3.0, y = y, z = z }))
                probe("pushed " .. tostring(dlmp.set_vehicle_velocity(car, 4, 0, 0)))
            end)
            "#,
    );
    let base = h.session.now();
    let sends = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(*log.borrow(), vec!["pushed true"]);
    let shown = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::VehicleSync { active: true, .. }))
        .expect("the vehicle is shown");
    let pushed = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::VehicleTransform { .. }))
        .expect("the velocity goes out");
    assert!(shown < pushed);
}

// A frozen driver holds its vehicle; letting the driver go lets the vehicle go at once, within the same callback.
#[test]
fn a_driver_let_go_frees_the_vehicle_for_the_rest_of_the_callback() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local car
            dlmp.set_timer(50, 1, function()
                local sp = dlmp.get_player(0)
                local x, y, z = sp:position()
                car = assert(dlmp.create_vehicle({ model = 411, x = x + 3.0, y = y, z = z }))
                assert(dlmp.put_player_in_vehicle(sp, car, 0))
                assert(sp:set_frozen(true))
            end)
            dlmp.set_timer(100, 1, function()
                local sp = dlmp.get_player(0)
                probe("held " .. tostring(dlmp.set_vehicle_velocity(car, 1, 0, 0)))
                assert(sp:set_frozen(false))
                probe("free " .. tostring(dlmp.set_vehicle_velocity(car, 1, 0, 0)))
            end)
            "#,
    );
    let base = h.session.now();
    for at in [60, 110] {
        h.tick_timers(base + Duration::from_millis(at));
    }
    assert_eq!(*log.borrow(), vec!["held nil", "free true"]);
}

// A check that reads what a client has streamed runs the deferred pass first, and its shows go ahead of the change.

#[test]
fn vehicle_occupancy_bindings_put_remove_read_and_dispatch_events() {
    // Put/remove go through the facade (no events), reads reflect the server seat, and a
    // player-initiated change dispatches player_enter_vehicle / player_exit_vehicle with (player, vehicle, seat).
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local car
            dlmp.add_event_handler("player_enter_vehicle", dlmp.root, function(player, vehicle, seat)
                probe("enter " .. player:id() .. " " .. tostring(vehicle == car) .. " " .. seat)
            end)
            dlmp.add_event_handler("player_exit_vehicle", dlmp.root, function(player, vehicle, seat)
                probe("exit " .. player:id() .. " " .. tostring(vehicle == car) .. " " .. seat)
            end)
            dlmp.set_timer(50, 1, function()
                local sp = dlmp.get_player(0)
                car = assert(dlmp.create_vehicle({ model = 411, x = 0.0, y = 0.0, z = 3.0 }))
                probe("on foot " .. tostring(sp:vehicle()))
                probe("put " .. tostring(dlmp.put_player_in_vehicle(sp, car, 1)))
                local v, seat = sp:vehicle()
                probe("in " .. tostring(v == car) .. " " .. tostring(seat))
                probe("occupant " .. tostring(car:occupant(1) == sp) .. " " .. tostring(car:occupant(0)))
                local ok, err = dlmp.put_player_in_vehicle(sp, car, 5)
                probe("bad seat " .. tostring(ok) .. " " .. tostring(err:find("seat 5") ~= nil))
                probe("remove " .. tostring(dlmp.remove_player_from_vehicle(sp)))
                local again, why = dlmp.remove_player_from_vehicle(sp)
                probe("remove again " .. tostring(again) .. " " .. tostring(why:find("not in a vehicle") ~= nil))
            end)
            "#,
    );
    let base = h.session.now();
    let sends = h.tick_timers(base + Duration::from_millis(60));
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::VehicleOccupancy {
            kind: crate::protocol::OCCUPANCY_WARP,
            ..
        }
    )));

    // A player-initiated change is dispatched by the host (`event_dispatch` hands it the drained session changes).
    let change = crate::sdk::PlayerVehicleChange {
        player: PlayerId(0),
        vehicle: crate::sdk::VehicleId(1),
        seat: 0,
        entered: true,
        other: None,
    };
    {
        h.run_in_dispatch(|h| {
            h.dispatch_player_vehicle_change(&change);
            h.dispatch_player_vehicle_change(&crate::sdk::PlayerVehicleChange {
                entered: false,
                ..change
            });
        });
    }
    assert_eq!(
        *log.borrow(),
        vec![
            "on foot nil",
            "put true",
            "in true 1",
            "occupant true nil",
            "bad seat nil true",
            "remove true",
            "remove again nil true",
            "enter 0 true 0",
            "exit 0 true 0",
        ]
    );
}

#[test]
fn vehicle_death_dispatches_from_the_vehicle_and_respawn_brings_it_back() {
    // Vehicle_death(vehicle) reaches a handler on the creating resource's resource_root, and
    // dlmp.respawn_vehicle puts the vehicle back with full health; health()/is_wrecked() read the server state.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local car
            dlmp.add_event_handler("vehicle_death", dlmp.resource_root, function(vehicle, cause)
                probe("death " .. tostring(vehicle == car) .. " " .. tostring(source == dlmp.resource_root) .. " " .. cause)
                probe("respawn " .. tostring(dlmp.respawn_vehicle(vehicle)))
                probe("after " .. vehicle:health() .. " " .. tostring(vehicle:is_wrecked()))
            end)
            dlmp.set_timer(50, 1, function()
                car = assert(dlmp.create_vehicle({ model = 411, x = 0.0, y = 0.0, z = 3.0 }))
                probe("new " .. car:health() .. " " .. tostring(car:is_wrecked()))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    {
        h.run_in_dispatch(|h| {
            h.dispatch_vehicle_death(&crate::sdk::VehicleDeath {
                vehicle: crate::sdk::VehicleId(1),
                cause: crate::sdk::VehicleDeathCause::Drowned,
                killer: None,
            })
        });
    }
    assert_eq!(
        *log.borrow(),
        vec![
            "new 1000.0 false",
            "death true false water",
            "respawn true",
            "after 1000.0 false"
        ]
    );
}

#[test]
fn vehicle_health_and_damage_status_are_set_and_read_from_lua() {
    // Set_vehicle_health / set_vehicle_damage_status / repair_vehicle change the server state that
    // health() / damage_status() read; vehicle_damage(vehicle, player) reaches a handler on resource_root.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local car
            local function wheels(v)
                return table.concat(v:damage_status().wheels, ",")
            end
            dlmp.add_event_handler("vehicle_damage", dlmp.resource_root, function(vehicle, player)
                probe("damage " .. tostring(vehicle == car) .. " " .. player:id())
            end)
            dlmp.set_timer(50, 1, function()
                car = assert(dlmp.create_vehicle({ model = 411, x = 0.0, y = 0.0, z = 3.0 }))
                probe("hp " .. tostring(dlmp.set_vehicle_health(car, 420)) .. " " .. car:health())
                probe("bad hp " .. tostring(dlmp.set_vehicle_health(car, -5)))
                probe("set " .. tostring(dlmp.set_vehicle_damage_status(car, { wheels = { 1, 0, 2, 0 } })))
                probe("wheels " .. wheels(car) .. " doors " .. table.concat(car:damage_status().doors, ","))
                probe("bad door " .. tostring(dlmp.set_vehicle_damage_status(car, { doors = { 1, 0, 0, 0, 0, 0 } })))
                probe("short " .. tostring(pcall(dlmp.set_vehicle_damage_status, car, { wheels = { 1 } })))
                probe("repair " .. tostring(dlmp.repair_vehicle(car)) .. " " .. car:health() .. " " .. wheels(car))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    {
        h.run_in_dispatch(|h| {
            h.dispatch_vehicle_damage(&crate::sdk::VehicleDamageChange {
                vehicle: crate::sdk::VehicleId(1),
                player: PlayerId(7),
            })
        });
    }
    assert_eq!(
        *log.borrow(),
        vec![
            "hp true 420.0",
            "bad hp nil",
            "set true",
            "wheels 1,0,2,0 doors 0,0,0,0,0,0",
            "bad door nil",
            "short false",
            "repair true 1000.0 0,0,0,0",
            "damage true 7",
        ]
    );
}

#[test]
fn vehicle_params_are_set_and_read_from_lua_and_a_control_can_be_refused() {
    // Set_vehicle_engine / lights / locked / door change what engine() / lights() / is_locked()
    // / door() read; a vehicle_control handler returning false refuses the driver's key.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("vehicle_control", dlmp.resource_root, function(vehicle, player, control, on)
                probe("control " .. player:id() .. " " .. control .. " " .. tostring(on))
                return control ~= "lock"
            end)
            dlmp.set_timer(50, 1, function()
                local car = assert(dlmp.create_vehicle({ model = 411, x = 0.0, y = 0.0, z = 3.0 }))
                probe("off " .. tostring(car:engine()) .. " " .. tostring(car:lights()) .. " " .. tostring(car:is_locked()))
                dlmp.set_vehicle_engine(car, true)
                dlmp.set_vehicle_lights(car, true)
                dlmp.set_vehicle_locked(car, true)
                dlmp.set_vehicle_door(car, "bonnet", true)
                probe("on " .. tostring(car:engine()) .. " " .. tostring(car:lights()) .. " " .. tostring(car:is_locked()))
                probe("doors " .. tostring(car:door("bonnet")) .. " " .. tostring(car:door("boot")))
                probe("bad door " .. tostring(pcall(dlmp.set_vehicle_door, car, "roof", true)))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    let request = |param| crate::sdk::VehicleControlRequest {
        vehicle: crate::sdk::VehicleId(1),
        player: PlayerId(4),
        param,
        on: false,
    };
    let refused = {
        h.run_in_dispatch(|h| {
            (
                h.dispatch_vehicle_control(&request(crate::sdk::VehicleParam::Engine)),
                h.dispatch_vehicle_control(&request(crate::sdk::VehicleParam::Locked)),
            )
        })
        .0
    };
    assert_eq!(refused, (false, true));
    assert_eq!(
        *log.borrow(),
        vec![
            "off false false false",
            "on true true true",
            "doors true false",
            "bad door false",
            "control 4 engine false",
            "control 4 lock false",
        ]
    );
}

#[test]
fn vehicle_transform_freeze_and_colors_are_set_and_read_from_lua_and_a_respawn_is_reported() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("vehicle_respawn", dlmp.resource_root, function(vehicle)
                probe("respawn " .. vehicle:id() .. " " .. tostring(vehicle:is_frozen()))
            end)
            dlmp.set_timer(50, 1, function()
                local car = assert(dlmp.create_vehicle({ model = 411, x = 10.0, y = 20.0, z = 3.0, heading = 90.0 }))
                local function r(v) return math.floor(v + 0.5) end
                local p, ro, h = car:rotation()
                probe("rotation " .. r(p) .. " " .. r(ro) .. " " .. r(h))
                assert(dlmp.set_vehicle_position(car, 15.0, 25.0, 4.0))
                local x, y, z = car:position()
                probe("position " .. r(x) .. " " .. r(y) .. " " .. r(z))
                assert(dlmp.set_vehicle_rotation(car, 0.0, 180.0, 45.0))
                p, ro, h = car:rotation()
                probe("flipped " .. r(p) .. " " .. r(math.abs(ro)) .. " " .. r(h) .. " " .. r(car:heading()))
                assert(dlmp.set_vehicle_velocity(car, 10.0, 0.0, 0.0))
                assert(dlmp.set_vehicle_turn_velocity(car, 0.0, 0.0, 2.0))
                local vx = car:velocity()
                local _, _, tz = car:turn_velocity()
                probe("velocity " .. r(vx) .. " " .. r(tz))
                local ok, err = dlmp.set_vehicle_velocity(car, 500.0, 0.0, 0.0)
                probe("too fast " .. tostring(ok) .. " " .. tostring(err ~= nil))
                assert(dlmp.set_vehicle_frozen(car, true))
                ok, err = dlmp.set_vehicle_velocity(car, 1.0, 0.0, 0.0)
                probe("frozen " .. tostring(car:is_frozen()) .. " " .. tostring(ok) .. " " .. tostring(err:find("frozen") ~= nil))
                assert(dlmp.set_vehicle_colors(car, 6, 126))
                local c1, c2 = car:colors()
                ok = dlmp.set_vehicle_colors(car, 200, 0)
                probe("colors " .. c1 .. " " .. c2 .. " " .. tostring(ok))
                probe("seats " .. car:occupant_count() .. " " .. tostring(car:last_driver()) .. " " .. #dlmp.vehicles())
                assert(dlmp.respawn_vehicle(car))
            end)
            "#,
    );
    h.session.advance(Duration::from_millis(60));
    crate::event_dispatch::after_timers(&mut h.session, &mut h.host);
    assert_eq!(
        *log.borrow(),
        vec![
            "rotation 0 0 90",
            "position 15 25 4",
            "flipped 0 180 45 45",
            "velocity 10 2",
            "too fast nil true",
            "frozen true nil true",
            "colors 6 126 nil",
            "seats 0 nil 1",
            "respawn 1 true",
        ]
    );
}

#[test]
fn vehicle_api_tails_are_set_and_read_from_lua_and_a_start_enter_can_be_refused() {
    // Alarm, siren and a player's own lock / objective are set and read back; a vehicle_start_enter handler
    // returning false refuses the seat; vehicle_syncer names the new and the previous syncer.
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("vehicle_start_enter", dlmp.resource_root, function(vehicle, player, seat, jacked)
                probe("start " .. player:id() .. " " .. seat .. " " .. tostring(jacked))
                return seat ~= 1
            end)
            dlmp.add_event_handler("vehicle_syncer", dlmp.resource_root, function(vehicle, syncer, previous)
                probe("syncer " .. tostring(syncer and syncer:id()) .. " " .. tostring(previous and previous:id()))
            end)
            dlmp.set_timer(50, 1, function()
                local sp = dlmp.get_player(0)
                local x, y, z = sp:position()
                local car = assert(dlmp.create_vehicle({ model = 411, x = x + 3.0, y = y, z = z }))
                local cop = assert(dlmp.create_vehicle({ model = 596, x = x + 6.0, y = y, z = z }))
                probe("alarm " .. tostring(dlmp.set_vehicle_alarm(car, true)) .. " " .. tostring(car:alarm()))
                probe("sirens " .. tostring(car:has_siren()) .. " " .. tostring(cop:has_siren()))
                local ok, err = dlmp.set_vehicle_siren(car, true)
                probe("no siren " .. tostring(ok) .. " " .. tostring(err:find("has no siren") ~= nil))
                probe("siren " .. tostring(dlmp.set_vehicle_siren(cop, true)) .. " " .. tostring(cop:siren()))
                probe("take " .. tostring(dlmp.set_vehicle_has_siren(cop, false)) .. " " .. tostring(cop:has_siren()) .. " " .. tostring(cop:siren()))
                probe("give " .. tostring(dlmp.set_vehicle_has_siren(car, true)) .. " " .. tostring(car:has_siren()))
                probe("lock for " .. tostring(dlmp.set_vehicle_locked_for(car, sp, true)) .. " " .. tostring(car:is_locked_for(sp)) .. " " .. tostring(car:is_locked()))
                probe("lock follows " .. tostring(dlmp.set_vehicle_locked_for(car, sp, nil)) .. " " .. tostring(car:is_locked_for(sp)))
                probe("objective " .. tostring(dlmp.set_vehicle_objective(car, sp, true)) .. " " .. tostring(car:objective(sp)))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    let request = |seat| crate::sdk::VehicleEnterRequest {
        vehicle: crate::sdk::VehicleId(1),
        player: PlayerId(0),
        seat,
        jacked: None,
        epoch: 0,
    };
    let refused = {
        h.run_in_dispatch(|h| {
            let refused = (
                h.dispatch_vehicle_start_enter(&request(0)),
                h.dispatch_vehicle_start_enter(&request(1)),
            );
            h.dispatch_vehicle_syncer(&crate::sdk::VehicleSyncerChange {
                vehicle: crate::sdk::VehicleId(1),
                syncer: None,
                previous: Some(PlayerId(0)),
            });
            refused
        })
        .0
    };
    assert_eq!(refused, (false, true));
    assert_eq!(
        *log.borrow(),
        vec![
            "alarm true true",
            "sirens false true",
            "no siren nil true",
            "siren true true",
            "take true false false",
            "give true true",
            "lock for true true false",
            "lock follows true false",
            "objective true true",
            "start 0 0 nil",
            "start 0 1 nil",
            "syncer nil 0",
        ]
    );
}

#[test]
fn vehicle_jacking_is_switched_from_lua_and_a_jack_can_be_refused() {
    // Set_vehicle_jacking changes what vehicle_jacking() reads; a vehicle_jack handler returning false refuses the
    // jack; a jack's exit / enter carry the other side.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("vehicle_jack", dlmp.resource_root, function(vehicle, jacker, victim)
                probe("jack " .. jacker:id() .. " " .. victim:id())
                return jacker:id() ~= 3
            end)
            dlmp.add_event_handler("player_exit_vehicle", dlmp.root, function(player, vehicle, seat, jacker)
                probe("exit " .. player:id() .. " " .. jacker:id())
            end)
            dlmp.add_event_handler("player_enter_vehicle", dlmp.root, function(player, vehicle, seat, jacked)
                probe("enter " .. player:id() .. " " .. tostring(jacked))
            end)
            dlmp.set_timer(50, 1, function()
                assert(dlmp.create_vehicle({ model = 411, x = 0.0, y = 0.0, z = 3.0 }))
                probe("default " .. tostring(dlmp.vehicle_jacking()))
                probe("set " .. tostring(dlmp.set_vehicle_jacking(false)))
                probe("now " .. tostring(dlmp.vehicle_jacking()))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    assert!(!h.session.api().vehicle_jacking());
    let jack = |jacker| crate::sdk::VehicleJackRequest {
        vehicle: crate::sdk::VehicleId(1),
        jacker: PlayerId(jacker),
        victim: PlayerId(4),
    };
    let refused = {
        h.run_in_dispatch(|h| {
            let refused = (h.dispatch_vehicle_jack(&jack(2)), h.dispatch_vehicle_jack(&jack(3)));
            let exit = crate::sdk::PlayerVehicleChange {
                player: PlayerId(4),
                vehicle: crate::sdk::VehicleId(1),
                seat: 0,
                entered: false,
                other: Some(PlayerId(2)),
            };
            h.dispatch_player_vehicle_change(&exit);
            h.dispatch_player_vehicle_change(&crate::sdk::PlayerVehicleChange {
                player: PlayerId(2),
                entered: true,
                other: None,
                ..exit
            });
            refused
        })
        .0
    };
    assert_eq!(refused, (false, true), "{:?}", log.borrow());
    assert_eq!(
        *log.borrow(),
        vec![
            "default true",
            "set true",
            "now false",
            "jack 2 4",
            "jack 3 4",
            "exit 4 2",
            "enter 2 nil",
        ]
    );
}

#[test]
fn a_train_is_created_driven_turned_and_derailed_from_lua() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local train = assert(dlmp.create_vehicle({ model = 538, x = 0.0, y = 0.0, z = 3.0, clockwise = false }))
                local car = assert(dlmp.create_vehicle({ model = 411, x = 0.0, y = 10.0, z = 3.0 }))
                probe("new " .. tostring(train:train_clockwise()) .. " " .. train:train_speed() .. " "
                    .. tostring(train:is_derailed()))
                probe("speed " .. tostring(dlmp.set_train_speed(train, 90)) .. " " .. train:train_speed())
                probe("turn " .. tostring(dlmp.set_train_direction(train, true)) .. " " .. train:train_speed())
                probe("derail " .. tostring(dlmp.set_train_derailed(train, true)) .. " " .. tostring(train:is_derailed()))
                local _, derailed_err = dlmp.set_train_speed(train, 10)
                probe("derailed " .. tostring(derailed_err ~= nil))
                local _, car_err = car:train_speed()
                local _, set_err = dlmp.set_train_speed(car, 10)
                probe("car " .. tostring(car_err ~= nil) .. " " .. tostring(set_err ~= nil))
                probe("carriage " .. tostring(dlmp.create_vehicle({ model = 570, x = 0.0, y = 0.0, z = 3.0 })))
            end)
            "#,
    );
    {
        let at = h.session.now() + Duration::from_millis(60);
        h.tick_timers(at);
    }
    assert_eq!(
        *log.borrow(),
        vec![
            "new false 0.0 false",
            "speed true 90.0",
            "turn true -90.0",
            "derail true true",
            "derailed true",
            "car true true",
            "carriage nil",
        ]
    );
}

#[test]
fn trailers_are_hitched_and_read_from_lua_and_a_players_hitch_can_be_refused() {
    // attach_trailer / detach_trailer change what trailer() / tractor() read; a trailer_attach handler returning
    // false refuses a player's hitch; trailer_detach names both vehicles and the player.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("trailer_attach", dlmp.resource_root, function(trailer, tractor, player)
                probe("attach " .. trailer:id() .. " " .. tractor:id() .. " " .. player:id())
                return player:id() ~= 3
            end)
            dlmp.add_event_handler("trailer_detach", dlmp.resource_root, function(trailer, tractor, player)
                probe("detach " .. trailer:id() .. " " .. tractor:id() .. " " .. player:id())
            end)
            dlmp.set_timer(50, 1, function()
                local truck = assert(dlmp.create_vehicle({ model = 403, x = 0.0, y = 0.0, z = 3.0 }))
                local trailer = assert(dlmp.create_vehicle({ model = 435, x = 0.0, y = -10.0, z = 3.0 }))
                local boat = assert(dlmp.create_vehicle({ model = 453, x = 0.0, y = 20.0, z = 0.0 }))
                probe("free " .. tostring(truck:trailer()) .. " " .. tostring(trailer:tractor()))
                probe("hitch " .. tostring(dlmp.attach_trailer(trailer, truck)))
                probe("read " .. truck:trailer():id() .. " " .. trailer:tractor():id())
                local ok, err = dlmp.attach_trailer(boat, truck)
                probe("boat " .. tostring(ok) .. " " .. tostring(err ~= nil))
                probe("unhitch " .. tostring(dlmp.detach_trailer(trailer)))
                local again, why = dlmp.detach_trailer(trailer)
                probe("again " .. tostring(again) .. " " .. tostring(why ~= nil))
                local far = assert(dlmp.create_vehicle({ model = 435, x = 0.0, y = -40.0, z = 3.0 }))
                local _, far_err = dlmp.attach_trailer(far, truck)
                probe("far " .. tostring(far_err:find("too far") ~= nil))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    let hitch = |player| crate::sdk::TrailerHitchRequest {
        trailer: crate::sdk::VehicleId(2),
        tractor: crate::sdk::VehicleId(1),
        player: PlayerId(player),
        trailer_epoch: 0,
        tractor_epoch: 0,
    };
    let refused = {
        h.run_in_dispatch(|h| {
            let refused = (
                h.dispatch_trailer_attach(&hitch(2)),
                h.dispatch_trailer_attach(&hitch(3)),
            );
            h.dispatch_trailer_detach(&crate::sdk::TrailerUnhitch {
                trailer: crate::sdk::VehicleId(2),
                tractor: crate::sdk::VehicleId(1),
                player: PlayerId(2),
            });
            refused
        })
        .0
    };
    assert_eq!(refused, (false, true), "{:?}", log.borrow());
    assert_eq!(
        *log.borrow(),
        vec![
            "free nil nil",
            "hitch true",
            "read 2 1",
            "boat nil true",
            "unhitch true",
            "again nil true",
            "far true",
            "attach 2 1 2",
            "attach 2 1 3",
            "detach 2 1 2",
        ]
    );
}

#[test]
fn winches_are_given_and_read_from_lua_and_a_players_pickup_can_be_refused() {
    // set_vehicle_winch changes what winch() reads (only on a helicopter, a bad name is a Lua error); a winch_attach
    // handler returning false refuses a player's pickup; winch_detach names both vehicles and the player.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "w",
        r#"
            dlmp.add_event_handler("winch_attach", dlmp.resource_root, function(vehicle, heli, player)
                probe("attach " .. vehicle:id() .. " " .. heli:id() .. " " .. player:id())
                return player:id() ~= 3
            end)
            dlmp.add_event_handler("winch_detach", dlmp.resource_root, function(vehicle, heli, player)
                probe("detach " .. vehicle:id() .. " " .. heli:id() .. " " .. player:id())
            end)
            dlmp.set_timer(50, 1, function()
                local heli = assert(dlmp.create_vehicle({ model = 548, x = 0.0, y = 0.0, z = 30.0 }))
                local car = assert(dlmp.create_vehicle({ model = 411, x = 0.0, y = 0.0, z = 3.0 }))
                probe("none " .. tostring(heli:winch()) .. " " .. tostring(heli:cargo()) .. " " .. tostring(car:lifter()))
                probe("give " .. tostring(dlmp.set_vehicle_winch(heli, "small_magnet")) .. " " .. heli:winch())
                local ok, err = dlmp.set_vehicle_winch(car, "magnet")
                probe("car " .. tostring(ok) .. " " .. tostring(err:find("not a helicopter") ~= nil))
                probe("bad " .. tostring(pcall(dlmp.set_vehicle_winch, heli, "hook")))
                probe("off " .. tostring(dlmp.set_vehicle_winch(heli, nil)) .. " " .. tostring(heli:winch()))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    let pickup = |player| crate::sdk::WinchLiftRequest {
        vehicle: crate::sdk::VehicleId(2),
        heli: crate::sdk::VehicleId(1),
        player: PlayerId(player),
        vehicle_epoch: 0,
        heli_epoch: 0,
    };
    let refused = {
        h.run_in_dispatch(|h| {
            let refused = (h.dispatch_winch_attach(&pickup(2)), h.dispatch_winch_attach(&pickup(3)));
            h.dispatch_winch_detach(&crate::sdk::WinchRelease {
                vehicle: crate::sdk::VehicleId(2),
                heli: crate::sdk::VehicleId(1),
                player: PlayerId(2),
            });
            refused
        })
        .0
    };
    assert_eq!(refused, (false, true), "{:?}", log.borrow());
    assert_eq!(
        *log.borrow(),
        vec![
            "none nil nil nil",
            "give true small_magnet",
            "car nil true",
            "bad false",
            "off true nil",
            "attach 2 1 2",
            "attach 2 1 3",
            "detach 2 1 2",
        ]
    );
}
