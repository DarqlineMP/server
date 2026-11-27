//! World bindings: objects, actors, pickups and garages.

use super::*;
use crate::test_support::Harness;

#[test]
fn an_object_belongs_to_its_resource_and_its_handle_reads_nil_once_gone() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let pos = h.session.api().spawn_point().pos;
    let script = r#"
            function make(x, y, z)
                o = assert(dlmp.create_object({ model = 3095, x = x, y = y, z = z }))
                assert(o:model() == 3095)
                assert(math.abs(o:position() - x) < 0.01)
                assert(o:is_moving() == false)
                local rx = o:rotation()
                assert(rx == 0)
                assert(o:move(x + 1, y, z, 20))
                assert(o:is_moving() == true)
                local bad, err = dlmp.create_object({ model = 411, x = x, y = y, z = z })
                assert(bad == nil and err ~= nil)
                child = assert(dlmp.create_object({ model = 1225, attach_to = o, z = 1 }))
                local no, why = child:move(x, y, z, 1000)
                assert(no == nil and why ~= nil)
                assert(child:detach())
                assert(child:attach(o, 0, 0, 2))
                dlmp.add_event_handler("object_move_end", dlmp.resource_root, function(moved)
                    probe("moved " .. moved:id() .. " " .. tostring(dlmp.source == moved or dlmp.source ~= nil))
                end)
                return true
            end
            function destroy()
                assert(dlmp.destroy_object(o))
                local gone, reason = o:position()
                assert(gone == nil and reason ~= nil)
                assert(child:position() == nil, "the chain goes too")
                local again, err = dlmp.destroy_object(o)
                assert(again == nil and err ~= nil)
                return true
            end
        "#;
    let (id, log) = start_with_probe(&mut h, "objects", script);
    let code = format!("return make({}, {}, {})", pos[0], pos[1], pos[2]);
    let made = {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code.as_str())
                .eval::<bool>()
                .expect("eval")
        })
        .0
    };
    assert!(made);
    let object = h.host.registries.borrow().owned.every::<crate::sdk::ObjectId>()[0];
    h.session.advance(Duration::from_millis(30));
    h.session.tick();
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(log.borrow().last().cloned(), Some(format!("moved {} true", object.0)));
    let destroyed = {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load("return destroy()")
                .eval::<bool>()
                .expect("eval")
        })
        .0
    };
    assert!(destroyed);
    assert!(!h.session.api().object_exists(object));

    // A stop takes the rest back.
    let survivor = {
        let params = crate::sdk::ObjectParams {
            model: 3095,
            pos,
            rot: [0.0; 3],
            stream_distance: 100.0,
            parent: None,
            viewer: None,
            scope: crate::sdk::WorldScope::default(),
        };
        h.session.api().add_object(params).expect("valid").0
    };
    h.host.registries.borrow_mut().owned.own(id, survivor);
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert!(!h.session.api().object_exists(survivor));
}

#[test]
fn an_actor_belongs_to_its_resource_and_its_handle_reads_nil_once_gone() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let pos = h.session.api().spawn_point().pos;
    let script = r#"
            function make(x, y, z)
                a = assert(dlmp.create_actor({ model = 28, x = x, y = y, z = z, heading = 90 }))
                assert(tostring(a) == "actor:" .. a:id())
                assert(a:model() == 28)
                assert(math.abs(a:position() - x) < 0.01)
                assert(a:heading() == 90)
                assert(a:animation() == nil)
                assert(a:set_heading(180) and a:heading() == 180)
                assert(a:set_position(x + 1, y, z))
                assert(a:set_model(29) and a:model() == 29)
                assert(a:set_model(29, 5) and select(2, a:model()) == 5)
                local bad, err = a:set_model(411)
                assert(bad == nil and err ~= nil)
                assert(a:apply_animation({ lib = "DEALER", name = "DEALER_IDLE", freeze = true }))
                local anim = a:animation()
                assert(anim.lib == "DEALER" and anim.name == "DEALER_IDLE" and anim.freeze == true)
                assert(a:clear_animations())
                assert(a:animation() == nil)
                local no, why = dlmp.create_actor({ model = 411, x = x, y = y, z = z })
                assert(no == nil and why ~= nil)
                return true
            end
            function destroy()
                assert(dlmp.destroy_actor(a))
                local gone, reason = a:position()
                assert(gone == nil and reason ~= nil)
                local again, err = dlmp.destroy_actor(a)
                assert(again == nil and err ~= nil)
                return true
            end
        "#;
    let (id, _log) = start_with_probe(&mut h, "actors", script);
    let code = format!("return make({}, {}, {})", pos[0], pos[1], pos[2]);
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<bool>().expect("eval"))
            .0
    };
    assert!(eval(&mut h, &code));
    let actor = h.host.registries.borrow().owned.every::<crate::sdk::ActorId>()[0];
    assert!(h.session.api().actor(actor).is_some());
    assert!(eval(&mut h, "return destroy()"));
    assert!(h.session.api().actor(actor).is_none());
    assert!(
        h.host
            .registries
            .borrow()
            .owned
            .every::<crate::sdk::ActorId>()
            .is_empty()
    );

    // A stop takes the rest back.
    assert!(eval(&mut h, &code));
    let survivor = h.host.registries.borrow().owned.every::<crate::sdk::ActorId>()[0];
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert!(h.session.api().actor(survivor).is_none());
}

#[test]
fn an_object_goes_on_a_named_bone_and_an_unknown_one_is_refused() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let script = r#"
            function make()
                local p = dlmp.get_player(0)
                hat = assert(dlmp.create_object({ model = 2052, attach_to = p, bone = "head", x = 0.1, ry = 90 }))
                local bad, err = dlmp.create_object({ model = 2052, attach_to = p, bone = "tail" })
                assert(bad == nil and err:find("unknown bone"), err)
                local loose, why = dlmp.create_object({ model = 2052, x = 0, y = 0, z = 3, bone = "head" })
                assert(loose == nil and why ~= nil)
                bat = assert(dlmp.create_object({ model = 2045, x = 0, y = 0, z = 3 }))
                assert(bat:attach_bone(p, "right_hand", 0, 0, 0, 0, 0, 90))
                local no, reason = bat:attach_bone(p, "jaw")
                assert(no == nil and reason:find("unknown bone"), reason)
                local on_hat, refused = dlmp.create_object({ model = 1225, attach_to = hat })
                assert(on_hat == nil and refused ~= nil)
                assert(not pcall(bat.attach_bone, bat, hat, "head"), "a bone hangs on a player only")
                return true
            end
        "#;
    let (id, _log) = start_with_probe(&mut h, "bones", script);
    let (made, sends) = h.run_in_dispatch(|h| {
        h.vm_of(id)
            .expect("vm")
            .load("return make()")
            .eval::<bool>()
            .expect("eval")
    });
    assert!(made);
    let bones: Vec<u8> = sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::ObjectState {
                active: true,
                attach_kind: crate::protocol::ATTACH_PLAYER,
                bone,
                ..
            } => Some(bone),
            _ => None,
        })
        .collect();
    assert!(bones.contains(&2) && bones.contains(&6), "{bones:?}");
}

#[test]
fn a_breakable_object_breaks_for_its_viewers_and_others_refuse() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let script = r#"
            function make()
                local x, y, z = dlmp.get_player(0):position()
                barrel = assert(dlmp.create_object({ model = 1225, x = x + 3, y = y, z = z }))
                assert(barrel:is_broken() == false)
                return true
            end
            function smash()
                assert(barrel:set_broken(true))
                assert(barrel:is_broken() == true)
                assert(barrel:set_broken(true), "a repeat is no error")
                local gate = assert(dlmp.create_object({ model = 971, x = 0, y = 0, z = 3 }))
                local no, why = gate:set_broken(true)
                assert(no == nil and why:find("never breaks"), why)
                local hat = assert(dlmp.create_object({ model = 1225, attach_to = dlmp.get_player(0), bone = "head" }))
                local on_bone, reason = hat:set_broken(true)
                assert(on_bone == nil and reason:find("bone"), reason)
                local held, refused = barrel:attach_bone(dlmp.get_player(0), "head")
                assert(held == nil and refused:find("bone"), refused)
                return true
            end
            function fix()
                assert(barrel:set_broken(false))
                return barrel:is_broken() == false
            end
        "#;
    let (id, _log) = start_with_probe(&mut h, "breaks", script);
    let mut call = |f: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(format!("return {f}()"))
                .eval::<bool>()
                .expect("eval")
        })
    };
    let broken_states = |sends: &[crate::session::Send], want: bool| {
        sends
                .iter()
                .filter(|send| matches!(send.packet, Outbound::ObjectState { active: true, broken, model: 1225, .. } if broken == want))
                .count()
    };
    let (made, _) = call("make");
    assert!(made);
    let (smashed, sends) = call("smash");
    assert!(smashed);
    assert_eq!(
        broken_states(&sends, true),
        1,
        "once, to the viewer, despite the repeat"
    );
    let (fixed, sends) = call("fix");
    assert!(fixed);
    assert_eq!(broken_states(&sends, false), 1);
}

#[test]
fn stop_removes_resource_owned_pickups_through_the_facade() {
    let mut h = Harness::new();
    let script = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                assert(dlmp.create_pickup({ model = 1240, x = 1.0, y = 2.0, z = 3.0 }) ~= nil)
                local doomed = dlmp.create_pickup({ model = 1240, x = 4.0, y = 5.0, z = 6.0 })
                assert(doomed ~= nil)
                -- An explicitly destroyed pickup drops its ownership record too.
                assert(dlmp.destroy_pickup(doomed) == true)
            end)
        "#;
    let (result, _sends) =
        h.run_in_dispatch(|h| h.start_resource("t", vec![("server.lua".into(), script.into())], |_| {}));
    let id = result.expect("start");
    assert_eq!(h.host.owned_pickup_count(id), 1);

    let (stopped, _sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    stopped.expect("stop");
    assert_eq!(h.host.owned_pickup_count(id), 0);
    // The surviving pickup was really removed server-side: a facade remove
    // of the same id now honestly fails.
    assert!(h.session.api().remove_pickup(crate::sdk::PickupId(0)).is_err());
    assert!(h.session.api().remove_pickup(crate::sdk::PickupId(1)).is_err());
}

#[test]
fn garage_door_is_opened_and_read_from_lua() {
    // A valid garage opens and shuts; an id out of range is a refusal (nil, err) and reads nil, not a Lua error.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                probe("default " .. tostring(dlmp.is_garage_open(12)))
                probe("open " .. tostring(dlmp.set_garage_open(12, true)))
                probe("now " .. tostring(dlmp.is_garage_open(12)))
                local ok, err = dlmp.set_garage_open(50, true)
                probe("bad " .. tostring(ok) .. " " .. tostring(err ~= nil))
                probe("none " .. tostring(dlmp.is_garage_open(50)))
                assert(dlmp.set_garage_open(3, true))
                assert(dlmp.set_garage_open(3, false))
                probe("shut " .. tostring(dlmp.is_garage_open(3)))
            end)
            "#,
    );
    {
        let at = h.session.now() + Duration::from_millis(60);
        h.tick_timers(at);
    }
    assert_eq!(h.session.api().garage_open(12), Some(true));
    assert_eq!(
        *log.borrow(),
        vec![
            "default false",
            "open true",
            "now true",
            "bad nil true",
            "none nil",
            "shut false",
        ]
    );
}

#[test]
fn pickup_bindings_create_collect_destroy() {
    // resource_start acts through the facade, so the start runs under
    // with_api — exactly like the server boot.
    let mut h = Harness::new();
    let script = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                -- respawn_ms keeps the collected pickup registered (awaiting
                -- respawn); a collect of a no-respawn collectible removes it
                -- for good and a later destroy would honestly fail.
                local pickup, err = dlmp.create_pickup({ model = 1240, x = 10.0, y = 20.0, z = 3.0, respawn_ms = 30000 })
                assert(pickup ~= nil, err)
                assert(dlmp.collect_pickup(pickup) == true)
                assert(dlmp.destroy_pickup(pickup) == true)
                local ok2, err2 = dlmp.destroy_pickup(pickup)
                assert(ok2 == nil and err2 ~= nil)
                local bad, err3 = dlmp.create_pickup({ model = 1240, x = math.huge, y = 0.0, z = 0.0 })
                assert(bad == nil and err3 ~= nil)
                local pickup2 = dlmp.create_pickup({ model = 1240, x = 1.0, y = 2.0, z = 3.0, behavior = "static" })
                assert(pickup2 ~= nil)
            end)
        "#;
    let (result, _sends) =
        h.run_in_dispatch(|h| h.start_resource("t", vec![("server.lua".into(), script.into())], |_| {}));
    result.expect("resource with facade-driven resource_start must start");
}
