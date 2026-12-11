//! World bindings: objects, actors, effects, pickups and garages.

use super::*;
use crate::protocol::ObjectMaterial;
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
            scale: 1.0,
            collision: true,
        };
        h.session.api().add_object(params).expect("valid").0
    };
    h.host.registries.borrow_mut().owned.own(id, survivor);
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert!(!h.session.api().object_exists(survivor));
}

#[test]
fn an_effect_belongs_to_its_resource_and_its_handle_reads_nil_once_gone() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let pos = h.session.api().spawn_point().pos;
    let script = r#"
            function make(x, y, z)
                e = assert(dlmp.create_effect({ effect = "smoke", x = x, y = y, z = z }))
                assert(tostring(e) == "effect:" .. e:id())
                assert(e:name() == "smoke")
                assert(math.abs(e:position() - x) < 0.01)
                assert(e:remaining_ms() == nil)
                local timed = assert(dlmp.create_effect({ effect = "flare", x = x, y = y, z = z, duration_ms = 5000 }))
                assert(timed:remaining_ms() == 5000)
                local no, why = dlmp.create_effect({ effect = "sparks", x = x, y = y, z = z })
                assert(no == nil and why:find("unknown effect") ~= nil)
                no, why = dlmp.create_effect({ effect = "dust", x = x, y = y, z = z, duration_ms = 0 })
                assert(no == nil and why ~= nil)
                return e:id()
            end
            function destroy()
                assert(dlmp.destroy_effect(e))
                local gone, reason = e:name()
                assert(gone == nil and reason ~= nil)
                local again, err = dlmp.destroy_effect(e)
                assert(again == nil and err ~= nil)
                return 0
            end
        "#;
    let (id, _log) = start_with_probe(&mut h, "effects", script);
    let code = format!("return make({}, {}, {})", pos[0], pos[1], pos[2]);
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<u32>().expect("eval"))
            .0
    };
    let first = crate::sdk::EffectId(eval(&mut h, &code));
    assert!(h.session.api().effect(first).is_some());
    eval(&mut h, "return destroy()");
    assert!(h.session.api().effect(first).is_none());

    // A stop takes the rest back.
    let survivor = crate::sdk::EffectId(eval(&mut h, &code));
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert!(h.session.api().effect(survivor).is_none());
}

#[test]
fn a_sound_belongs_to_its_resource_follows_its_entity_and_reads_nil_once_gone() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let pos = h.session.api().spawn_point().pos;
    let script = r#"
            function make(x, y, z)
                local url = "https://radio.example.com/live.mp3"
                s = assert(dlmp.create_sound({ url = url, x = x, y = y, z = z, volume = 0.5, distance = 30 }))
                assert(tostring(s) == "sound:" .. s:id())
                assert(s:url() == url and s:volume() == 0.5 and s:distance() == 30)
                assert(math.abs(s:position() - x) < 0.01)
                assert(s:attached_to() == nil)
                local car = assert(dlmp.create_vehicle({ model = 596, x = x + 5, y = y, z = z }))
                local radio = assert(dlmp.create_sound({ url = url, attach_to = car, z = 1 }))
                assert(radio:attached_to() == car)
                assert(radio:distance() == 50 and radio:volume() == 1)
                local px, py, pz = radio:position()
                assert(px == 0 and py == 0 and pz == 1)
                assert(dlmp.destroy_vehicle(car))
                local gone, why = radio:url()
                assert(gone == nil and why:find("not found"))
                local no, err = dlmp.create_sound({ url = "http://10.0.0.1/a.mp3", x = x, y = y, z = z })
                assert(no == nil and err:find("url"))
                assert(not pcall(dlmp.create_sound, { url = url }), "a point needs x, y and z")
                assert(not pcall(dlmp.create_sound, { url = url, attach_to = s }), "a sound is not an entity")
                return s:id()
            end
            function destroy()
                assert(dlmp.destroy_sound(s))
                local gone, reason = s:url()
                assert(gone == nil and reason ~= nil)
                local again, err = dlmp.destroy_sound(s)
                assert(again == nil and err ~= nil)
                return 0
            end
        "#;
    let (id, _log) = start_with_probe(&mut h, "sounds", script);
    let code = format!("return make({}, {}, {})", pos[0], pos[1], pos[2]);
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<u32>().expect("eval"))
            .0
    };
    let first = crate::sdk::SoundId(eval(&mut h, &code));
    assert!(h.session.api().sound(first).is_some());
    eval(&mut h, "return destroy()");
    assert!(h.session.api().sound(first).is_none());

    // A stop takes the rest back.
    let survivor = crate::sdk::SoundId(eval(&mut h, &code));
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert!(h.session.api().sound(survivor).is_none());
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
                assert(a:clothes().legs == "jeansdenim")
                assert(a:wear_clothes("hairred") and a:clothes().hair == "hairred")
                assert(a:remove_clothes("hair") and a:clothes().hair == "player_face")
                local nope, why_not = a:wear_clothes("nope")
                assert(nope == nil and why_not ~= nil)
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
fn an_object_turns_its_collision_off_and_on_for_its_viewers() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let script = r#"
            function make()
                local x, y, z = dlmp.get_player(0):position()
                ghost = assert(dlmp.create_object({ model = 3095, x = x + 3, y = y, z = z, collision = false }))
                slab = assert(dlmp.create_object({ model = 3095, x = x - 3, y = y, z = z }))
                assert(ghost:has_collision() == false and slab:has_collision() == true)
                local no, why = dlmp.create_object({ model = 363, attach_to = slab })
                assert(no == nil and why:find("satchel"), why)
                return true
            end
            function solid()
                assert(ghost:set_collision(true))
                assert(ghost:set_collision(true), "a repeat is no error")
                return ghost:has_collision() == true
            end
        "#;
    let (id, _log) = start_with_probe(&mut h, "collision", script);
    let mut call = |f: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(format!("return {f}()"))
                .eval::<bool>()
                .expect("eval")
        })
    };
    let collisions = |sends: &[crate::session::Send]| {
        let mut on: Vec<bool> = sends
            .iter()
            .filter_map(|send| match send.packet {
                Outbound::ObjectState {
                    active: true,
                    collision,
                    ..
                } => Some(collision),
                _ => None,
            })
            .collect();
        on.sort();
        on
    };
    let (made, sends) = call("make");
    assert!(made);
    assert_eq!(collisions(&sends), [false, true]);
    let (solid, sends) = call("solid");
    assert!(solid);
    assert_eq!(collisions(&sends), [true], "once, to the viewer, despite the repeat");
}

#[test]
fn an_object_takes_another_size_for_its_viewers_and_out_of_range_refuses() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let script = r#"
            function make()
                local x, y, z = dlmp.get_player(0):position()
                crate = assert(dlmp.create_object({ model = 3095, x = x + 3, y = y, z = z, scale = 2 }))
                return crate:scale() == 2
            end
            function resize()
                assert(crate:set_scale(0.5))
                assert(crate:scale() == 0.5)
                assert(crate:set_scale(0.5), "a repeat is no error")
                for _, bad in ipairs({ 0, 0.05, 11, -1, 0 / 0 }) do
                    local no, why = crate:set_scale(bad)
                    assert(no == nil and why:find("scale"), why)
                end
                local tree = assert(dlmp.create_object({ model = 738, x = 0, y = 0, z = 3 }))
                local fixed, reason = tree:set_scale(2)
                assert(fixed == nil and reason:find("own size"), reason)
                local made, refused = dlmp.create_object({ model = 738, x = 0, y = 0, z = 3, scale = 2 })
                assert(made == nil and refused:find("own size"), refused)
                return crate:scale() == 0.5
            end
        "#;
    let (id, _log) = start_with_probe(&mut h, "scales", script);
    let mut call = |f: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(format!("return {f}()"))
                .eval::<bool>()
                .expect("eval")
        })
    };
    let scaled = |sends: &[crate::session::Send], want: f32| {
        sends
            .iter()
            .filter(|send| matches!(send.packet, Outbound::ObjectState { active: true, scale, model: 3095, .. } if scale == want))
            .count()
    };
    let (made, sends) = call("make");
    assert!(made);
    assert_eq!(scaled(&sends, 2.0), 1, "shown at its size from the start");
    let (resized, sends) = call("resize");
    assert!(resized);
    assert_eq!(scaled(&sends, 0.5), 1, "once, to the viewer, despite the repeat");
}

#[test]
fn an_object_changes_its_model_in_place_and_a_model_it_cannot_take_refuses() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let script = r#"
            function make()
                local x, y, z = dlmp.get_player(0):position()
                crate = assert(dlmp.create_object({ model = 3095, x = x + 3, y = y, z = z }))
                lamp = assert(dlmp.create_object({ model = 1271, x = x + 3, y = y, z = z + 1 }))
                assert(lamp:attach_in_place(crate))
                assert(crate:set_material(0, { color = 0xFF0000 }))
                big = assert(dlmp.create_object({ model = 3095, x = x - 3, y = y, z = z, scale = 2 }))
                return true
            end
            function change()
                local id = crate:id()
                assert(crate:set_model(1271))
                assert(crate:set_model(1271), "a repeat is no error")
                assert(crate:id() == id and crate:model() == 1271)
                local ox, oy, oz = lamp:position()
                assert(math.abs(ox) < 0.01 and math.abs(oz - 1) < 0.01, "what hangs on it keeps its offset")
                assert(crate:material(0) == nil, "slot looks belong to the old model")
                local no, why = crate:set_model(411)
                assert(no == nil and why:find("not an object model"), why)
                local fixed, reason = big:set_model(738)
                assert(fixed == nil and reason:find("own size"), reason)
                return big:model() == 3095 and big:scale() == 2
            end
        "#;
    let (id, _log) = start_with_probe(&mut h, "models", script);
    let mut call = |f: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(format!("return {f}()"))
                .eval::<bool>()
                .expect("eval")
        })
    };
    let (made, _) = call("make");
    assert!(made);
    let (changed, sends) = call("change");
    assert!(changed);
    let shown = sends
        .iter()
        .filter(|send| {
            matches!(&send.packet, Outbound::ObjectState { active: true, model: 1271, materials, .. }
                if materials.is_empty())
        })
        .count();
    assert_eq!(
        shown, 1,
        "once, to the viewer, without the old looks, despite the repeat"
    );
}

#[test]
fn an_object_wears_a_material_look_for_its_viewers_and_a_bad_one_refuses() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let script = r#"
            function make()
                local x, y, z = dlmp.get_player(0):position()
                crate = assert(dlmp.create_object({ model = 1271, x = x + 3, y = y, z = z }))
                return crate:material(0) == nil
            end
            function dress()
                assert(crate:set_material(2, { color = 0xFF0000, model = 1346 }))
                assert(crate:set_material(0, { color = 0x00FF00 }))
                assert(crate:set_material(0, { color = 0x00FF00 }), "a repeat is no error")
                local look = crate:material(2)
                assert(look.color == 0xFF0000 and look.model == 1346 and look.model_slot == 0)
                return crate:material(1) == nil
            end
            function refuse()
                for _, bad in ipairs({
                    { 16, { color = 1 } },
                    { 0, {} },
                    { 0, { color = 0x1000000 } },
                    { 0, { model = 400 } },
                    { 0, { model = 1346, model_slot = 16 } },
                }) do
                    local no, why = crate:set_material(bad[1], bad[2])
                    assert(no == nil and why:find("material"), why)
                end
                assert(not pcall(crate.set_material, crate, 0, { model_slot = 1 }), "model_slot needs model")
                return true
            end
            function strip()
                assert(crate:set_material(2, nil))
                return crate:material(2) == nil and crate:material(0).color == 0x00FF00
            end
        "#;
    let (id, _log) = start_with_probe(&mut h, "materials", script);
    let mut call = |f: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(format!("return {f}()"))
                .eval::<bool>()
                .expect("eval")
        })
    };
    let looks = |sends: &[crate::session::Send]| -> Vec<Vec<ObjectMaterial>> {
        sends
            .iter()
            .filter_map(|send| match &send.packet {
                Outbound::ObjectState {
                    active: true,
                    model: 1271,
                    materials,
                    ..
                } => Some(materials.clone()),
                _ => None,
            })
            .collect()
    };
    let (made, sends) = call("make");
    assert!(made);
    assert_eq!(looks(&sends), vec![Vec::new()], "shown with its model's look");
    let (dressed, sends) = call("dress");
    assert!(dressed);
    let green = ObjectMaterial {
        slot: 0,
        color: Some(0x00FF00),
        source: None,
    };
    let red_kiosk = ObjectMaterial {
        slot: 2,
        color: Some(0xFF0000),
        source: Some((1346, 0)),
    };
    assert_eq!(
        looks(&sends),
        vec![vec![red_kiosk], vec![green, red_kiosk]],
        "each change once, by ascending slot; the repeat sends nothing"
    );
    let (refused, sends) = call("refuse");
    assert!(refused);
    assert!(looks(&sends).is_empty(), "a refusal changes nothing");
    let (stripped, sends) = call("strip");
    assert!(stripped);
    assert_eq!(looks(&sends), vec![vec![green]]);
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

#[test]
fn a_sea_level_holds_its_scope_until_reset_or_the_stop_of_its_resource() {
    let mut h = Harness::new();
    let scope = crate::world_scope::WorldScope::default();
    let flood = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                local level, err = dlmp.set_sea_level({ level = 1000 })
                assert(level == nil and type(err) == "string", "out of range")
                assert(dlmp.set_sea_level({ level = 15 }))
                local gone = assert(dlmp.set_sea_level({ level = 40, virtual_world = 3 }))
                assert(tostring(gone):match("^sea_level:%d+$"))
                assert(dlmp.reset_sea_level(gone) == true)
            end)
        "#;
    let drain = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                assert(dlmp.set_sea_level({ level = -20 }))
            end)
        "#;
    let (flood_id, _) =
        h.run_in_dispatch(|h| h.start_resource("flood", vec![("server.lua".into(), flood.into())], |_| {}));
    let flood_id = flood_id.expect("start");
    assert_eq!(h.session.api().sea_level(scope), Some(15.0));
    let world3 = crate::world_scope::WorldScope {
        virtual_world: 3,
        interior: 0,
    };
    assert_eq!(h.session.api().sea_level(world3), None, "reset");
    let (drain_id, _) =
        h.run_in_dispatch(|h| h.start_resource("drain", vec![("server.lua".into(), drain.into())], |_| {}));
    let drain_id = drain_id.expect("start");
    assert_eq!(h.session.api().sea_level(scope), Some(-20.0), "the latest set wins");
    let (stopped, _) = h.run_in_dispatch(|h| h.stop_resource(drain_id));
    stopped.expect("stop");
    assert_eq!(h.session.api().sea_level(scope), Some(15.0), "the one set before it");
    let (stopped, _) = h.run_in_dispatch(|h| h.stop_resource(flood_id));
    stopped.expect("stop");
    assert_eq!(h.session.api().sea_level(scope), None, "the game's own sea");
}

#[test]
fn a_world_gravity_holds_its_scope_until_reset_or_the_stop_of_its_resource() {
    let mut h = Harness::new();
    let scope = crate::world_scope::WorldScope::default();
    let moon = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                local gravity, err = dlmp.set_world_gravity({ gravity = 0.2 })
                assert(gravity == nil and type(err) == "string", "out of range")
                assert(dlmp.set_world_gravity({ gravity = 0.002 }))
                local gone = assert(dlmp.set_world_gravity({ gravity = 0, virtual_world = 3 }))
                assert(tostring(gone):match("^world_gravity:%d+$"))
                assert(dlmp.reset_world_gravity(gone) == true)
                local first = assert(dlmp.set_world_gravity({ gravity = 0.004, virtual_world = 4 }))
                local second = assert(dlmp.set_world_gravity({ gravity = 0.006, virtual_world = 4 }))
                assert(second == first, "a new value of its own")
            end)
        "#;
    let float = r#"
            dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
                assert(dlmp.set_world_gravity({ gravity = -0.001 }))
            end)
        "#;
    let (moon_id, _) =
        h.run_in_dispatch(|h| h.start_resource("moon", vec![("server.lua".into(), moon.into())], |_| {}));
    let moon_id = moon_id.expect("start");
    assert_eq!(h.session.api().world_gravity(scope), Some(0.002));
    let world3 = crate::world_scope::WorldScope {
        virtual_world: 3,
        interior: 0,
    };
    assert_eq!(h.session.api().world_gravity(world3), None, "reset");
    let world4 = crate::world_scope::WorldScope {
        virtual_world: 4,
        interior: 0,
    };
    assert_eq!(
        h.session.api().world_gravity(world4),
        Some(0.006),
        "one a resource per world"
    );
    let (float_id, _) =
        h.run_in_dispatch(|h| h.start_resource("float", vec![("server.lua".into(), float.into())], |_| {}));
    let float_id = float_id.expect("start");
    assert_eq!(
        h.session.api().world_gravity(scope),
        Some(-0.001),
        "the latest set wins"
    );
    let (stopped, _) = h.run_in_dispatch(|h| h.stop_resource(float_id));
    stopped.expect("stop");
    assert_eq!(
        h.session.api().world_gravity(scope),
        Some(0.002),
        "the one set before it"
    );
    let (stopped, _) = h.run_in_dispatch(|h| h.stop_resource(moon_id));
    stopped.expect("stop");
    assert_eq!(h.session.api().world_gravity(scope), None, "the game's own gravity");
    assert_eq!(h.session.api().world_gravity(world4), None);
}

#[test]
fn a_model_draw_distance_is_held_by_one_resource_until_it_stops() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
        function set(model, meters)
            local ok, err = dlmp.set_model_draw_distance(model, meters)
            return ok == true and "ok" or err
        end
        function reset(model)
            local ok, err = dlmp.reset_model_draw_distance(model)
            return ok == true and "ok" or err
        end
    "#;
    let (map, race) = h
        .run_in_dispatch(|h| (start_probed(h, "map", script).0, start_probed(h, "race", script).0))
        .0;
    let eval = |h: &mut Harness, id: crate::resource::ResourceId, code: &str| -> String {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
            .0
    };

    assert_eq!(eval(&mut h, map, "return set(3095, 500)"), "ok");
    assert_eq!(eval(&mut h, map, "return set(3095, 80)"), "ok");
    assert_eq!(
        eval(&mut h, race, "return set(3095, 100)"),
        "the draw distance of model 3095 is held by resource 'map'"
    );
    assert_eq!(
        eval(&mut h, race, "return reset(3095)"),
        "the draw distance of model 3095 is held by resource 'map'"
    );
    assert!(eval(&mut h, race, "return set(411, 100)").contains("not an object model"));
    assert!(eval(&mut h, race, "return set(1225, 751)").contains("out of range"));
    assert_eq!(eval(&mut h, race, "return set(1225, 20)"), "ok");
    assert_eq!(
        h.session.api().model_draw_distance(3095),
        Some((80.0, "map".to_string()))
    );

    // The holder's stop gives its models the game's distance back; the other's stay.
    h.run_in_dispatch(|h| h.stop_resource(map)).0.expect("stopped");
    assert_eq!(h.session.api().model_draw_distance(3095), None);
    assert_eq!(
        h.session.api().model_draw_distance(1225),
        Some((20.0, "race".to_string()))
    );
    assert_eq!(eval(&mut h, race, "return set(3095, 100)"), "ok");
    assert_eq!(eval(&mut h, race, "return reset(3095)"), "ok");
    assert_eq!(h.session.api().model_draw_distance(3095), None);
    h.run_in_dispatch(|h| h.stop_resource(race)).0.expect("stopped");
    assert_eq!(h.session.api().model_draw_distance(1225), None);
    assert!(h.host.registries.borrow().draw_distance_writers.is_empty());
}

#[test]
fn model_hours_layer_by_the_latest_call_until_each_resource_stops() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
        function set(model, on, off)
            local ok, err = dlmp.set_model_hours(model, on, off)
            return ok == true and "ok" or err
        end
        function reset(model)
            local ok, err = dlmp.reset_model_hours(model)
            return ok == true and "ok" or err
        end
    "#;
    let (map, race) = h
        .run_in_dispatch(|h| (start_probed(h, "map", script).0, start_probed(h, "race", script).0))
        .0;
    let eval = |h: &mut Harness, id: crate::resource::ResourceId, code: &str| -> String {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
            .0
    };

    assert_eq!(eval(&mut h, map, "return set(5465, 20, 6)"), "ok");
    assert_eq!(eval(&mut h, race, "return set(5465, 0, 24)"), "ok");
    assert!(eval(&mut h, race, "return set(3095, 0, 24)").contains("not a timed object model"));
    assert!(eval(&mut h, race, "return set(5465, 7, 7)").contains("out of range"));
    assert_ne!(
        eval(&mut h, race, "return set(5465, 6.5, 20)"),
        "ok",
        "a fraction of an hour"
    );
    assert_ne!(
        eval(&mut h, race, "return set(5465.5, 6, 20)"),
        "ok",
        "a fraction of a model"
    );
    assert_eq!(h.session.api().model_hours(5465), Some((0, 24)));

    // The race's stop brings back the map's hours, the map's stop the model's own.
    h.run_in_dispatch(|h| h.stop_resource(race)).0.expect("stopped");
    assert_eq!(h.session.api().model_hours(5465), Some((20, 6)));
    assert_eq!(eval(&mut h, map, "return reset(5465)"), "ok");
    assert_eq!(h.session.api().model_hours(5465), None);
    assert_eq!(eval(&mut h, map, "return set(7943, 0, 24)"), "ok");
    h.run_in_dispatch(|h| h.stop_resource(map)).0.expect("stopped");
    assert_eq!(h.session.api().model_hours(7943), None);
    assert!(h.host.registries.borrow().hours_writers.is_empty());
}

#[test]
fn model_physics_layer_by_the_latest_call_until_each_resource_stops() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
        function set(model, properties)
            local ok, err = dlmp.set_model_physics(model, properties)
            return ok == true and "ok" or err
        end
        function reset(model)
            local ok, err = dlmp.reset_model_physics(model)
            return ok == true and "ok" or err
        end
    "#;
    let (map, race) = h
        .run_in_dispatch(|h| (start_probed(h, "map", script).0, start_probed(h, "race", script).0))
        .0;
    let eval = |h: &mut Harness, id: crate::resource::ResourceId, code: &str| -> String {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
            .0
    };
    let lamp = |h: &mut Harness| h.session.api().model_physics(1226);

    assert_eq!(
        eval(&mut h, map, "return set(1226, { mass = 300, uproot_limit = 5000 })"),
        "ok"
    );
    assert_eq!(eval(&mut h, race, "return set(1226, { fixed = true })"), "ok");
    assert!(lamp(&mut h).is_some_and(|p| p.fixed && p.values.iter().all(Option::is_none)));
    for (code, refusal) in [
        ("return set(5465, { fixed = true })", "not an object model of the game"),
        ("return set(1226, { mass = 0 })", "mass 0 out of range"),
        (
            "return set(1226, { fixed = true, mass = 10 })",
            "a fixed model takes no mass",
        ),
        ("return set(1226, { weight = 10 })", "unknown physical property"),
        ("return set(1226, { mass = '10' })", "mass is a number"),
        ("return set(1226, { fixed = 1 })", "fixed is true or false"),
        ("return set(1226, { 10 })", "keyed by property names"),
        ("return set(1226.5, { fixed = true })", "whole number"),
    ] {
        assert!(eval(&mut h, race, code).contains(refusal), "{code}");
    }
    assert!(lamp(&mut h).is_some_and(|p| p.fixed), "a refused call changes nothing");

    // The race's stop brings back the map's properties, the map's stop the game's.
    h.run_in_dispatch(|h| h.stop_resource(race)).0.expect("stopped");
    let mut map_values = [None; crate::sdk::MODEL_PHYSICS_PROPERTIES.len()];
    map_values[0] = Some(300.0);
    map_values[5] = Some(5000.0);
    assert!(lamp(&mut h).is_some_and(|p| !p.fixed && p.values == map_values));
    assert_eq!(eval(&mut h, map, "return reset(1226)"), "ok");
    assert_eq!(lamp(&mut h), None);
    assert_eq!(eval(&mut h, map, "return set(1225, { elasticity = 0.5 })"), "ok");
    h.run_in_dispatch(|h| h.stop_resource(map)).0.expect("stopped");
    assert_eq!(h.session.api().model_physics(1225), None);
    assert!(h.host.registries.borrow().physics_writers.is_empty());
}

#[test]
fn surface_properties_layer_by_the_latest_call_until_each_resource_stops() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
        function set(surface, properties)
            local ok, err = dlmp.set_surface(surface, properties)
            return ok == true and "ok" or err
        end
        function reset(surface)
            local ok, err = dlmp.reset_surface(surface)
            return ok == true and "ok" or err
        end
    "#;
    let (map, race) = h
        .run_in_dispatch(|h| (start_probed(h, "map", script).0, start_probed(h, "race", script).0))
        .0;
    let eval = |h: &mut Harness, id: crate::resource::ResourceId, code: &str| -> String {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
            .0
    };
    let wood = |h: &mut Harness| h.session.api().surface_properties(43);

    assert_eq!(
        eval(
            &mut h,
            map,
            r#"return set("wood_solid", { wet_grip = -0.555, adhesion = "wet", skidmarks = "mud" })"#
        ),
        "ok"
    );
    let map_value = crate::sdk::SurfaceProperties {
        wet_grip: Some(-56),
        adhesion: Some(5),
        skidmarks: Some(1),
        ..Default::default()
    };
    assert_eq!(wood(&mut h), Some(map_value));
    assert_eq!(
        eval(
            &mut h,
            race,
            r#"return set("wood_solid", { shoot_through = true, bullet_effect = "none", climbable = false })"#
        ),
        "ok"
    );
    let race_value = crate::sdk::SurfaceProperties {
        bullet_effect: Some(0),
        switches: [Some(true), None, None, Some(false)],
        ..Default::default()
    };
    assert_eq!(wood(&mut h), Some(race_value));
    for (code, refusal) in [
        (
            r#"return set("wood", { climbable = true })"#,
            "unknown surface \"wood\"",
        ),
        (r#"return set("Wood_Solid", { climbable = true })"#, "unknown surface"),
        (
            r#"return set("wood_solid", { wet_grip = -1.01 })"#,
            "wet_grip -1.01 out of range",
        ),
        (
            r#"return set("wood_solid", { wet_grip = 1.5 })"#,
            "wet_grip 1.5 out of range (-1..=1)",
        ),
        (r#"return set("wood_solid", { wet_grip = 0/0 })"#, "out of range"),
        (
            r#"return set("wood_solid", { wet_grip = "1" })"#,
            "wet_grip is a number",
        ),
        (
            r#"return set("wood_solid", { adhesion = "ice" })"#,
            "adhesion is one of rubber, hard, road, loose, sand, wet",
        ),
        (
            r#"return set("wood_solid", { skidmarks = 1 })"#,
            "skidmarks is one of normal, mud, sand",
        ),
        (
            r#"return set("wood_solid", { bullet_effect = "fire" })"#,
            "bullet_effect is one of none, sparks",
        ),
        (
            r#"return set("wood_solid", { see_through = 1 })"#,
            "see_through is true or false",
        ),
        (
            r#"return set("wood_solid", { tyre_grip = 0.5 })"#,
            "unknown surface property \"tyre_grip\"",
        ),
        (r#"return set("wood_solid", { true })"#, "keyed by property names"),
        (r#"return reset("woods")"#, "unknown surface"),
    ] {
        assert!(
            eval(&mut h, race, code).contains(refusal),
            "{code}: {}",
            eval(&mut h, race, code)
        );
    }
    assert_eq!(wood(&mut h), Some(race_value), "a refused call changes nothing");

    // The race's stop brings back the map's properties, the map's reset the game's.
    h.run_in_dispatch(|h| h.stop_resource(race)).0.expect("stopped");
    assert_eq!(wood(&mut h), Some(map_value));
    assert_eq!(eval(&mut h, map, r#"return reset("wood_solid")"#), "ok");
    assert_eq!(wood(&mut h), None);
    assert_eq!(
        eval(&mut h, map, r#"return set("tarmac", { steep_slope = true })"#),
        "ok"
    );
    h.run_in_dispatch(|h| h.stop_resource(map)).0.expect("stopped");
    assert_eq!(h.session.api().surface_properties(1), None);
    assert!(h.host.registries.borrow().surface_writers.is_empty());
}

#[test]
fn a_thousand_model_draw_distances_from_one_callback_go_in_parts() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let models: Vec<String> = (0..20_000u16)
        .filter(|&m| crate::object_models::is_object_model(m))
        .take(crate::protocol::MAX_MODEL_DRAW_DISTANCES)
        .map(|m| m.to_string())
        .collect();
    let script = format!(
        r#"
        function set_all()
            for _, model in ipairs({{ {} }}) do
                assert(dlmp.set_model_draw_distance(model, 500))
            end
            return true
        end
    "#,
        models.join(", ")
    );
    let id = h.run_in_dispatch(|h| start_probed(h, "map", &script).0).0;
    let (ok, sends) = h.run_in_dispatch(|h| {
        h.vm_of(id)
            .expect("vm")
            .load("return set_all()")
            .eval::<bool>()
            .expect("eval")
    });
    assert!(ok);
    let parts = sends
        .iter()
        .filter(|s| s.to.contains(&host_addr(1)))
        .filter(|s| matches!(s.packet, Outbound::ModelDrawDistances { .. }))
        .count();
    assert_eq!(
        parts,
        crate::protocol::MAX_MODEL_DRAW_DISTANCES.div_ceil(crate::protocol::MODEL_DRAW_DISTANCES_PER_PACKET)
    );
    assert_eq!(h.session.api().players().len(), 1, "the player keeps its connection");
}

#[test]
fn a_draw_distance_set_in_a_callback_reaches_the_client_before_an_object_an_early_pass_shows() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let pos = h.session.api().spawn_point().pos;
    let script = format!(
        r#"
        function place()
            assert(dlmp.set_model_draw_distance(3095, 600))
            assert(dlmp.create_object({{ model = 3095, x = {}, y = {}, z = {} }}))
            assert(dlmp.set_garage_open(3, true))
            return true
        end
    "#,
        pos[0], pos[1], pos[2]
    );
    let id = h.run_in_dispatch(|h| start_probed(h, "map", &script).0).0;
    let (ok, sends) = h.run_in_dispatch(|h| {
        h.vm_of(id)
            .expect("vm")
            .load("return place()")
            .eval::<bool>()
            .expect("eval")
    });
    assert!(ok);
    let at = |f: fn(&Outbound) -> bool| {
        sends
            .iter()
            .position(|s| s.to.contains(&host_addr(1)) && f(&s.packet))
            .expect("sent")
    };
    assert!(
        at(|p| matches!(p, Outbound::ModelDrawDistances { .. }))
            < at(|p| matches!(p, Outbound::ObjectState { active: true, .. }))
    );
}
