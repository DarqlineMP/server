//! World element bindings: labels, blips, objective markers, world markers, gang zones, checkpoints and colshapes.

use super::*;
use crate::test_support::Harness;

#[test]
fn primitives_belong_to_their_resource_and_a_dialog_calls_back_its_shower() {
    use crate::protocol::Outbound;
    use crate::sdk::{CheckpointEvent, CheckpointId, DialogId, DialogResponse};

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let (id, log) = {
        h.run_in_dispatch(|h| {
                start_probed(h,
                    "prims",
                    r#"
                    function make()
                        local p = dlmp.get_player(0)
                        label = assert(dlmp.create_label({ text = "shop", x = 0, y = 0, z = 0, virtual_world = 2 }))
                        blip = assert(dlmp.create_blip({ x = 1, y = 2, z = 3, icon = 7, color = 0x00FF00 }))
                        zone = assert(dlmp.create_gang_zone({ min_x = 1, min_y = 2, max_x = 3, max_y = 4, color = 0x00FF00, alpha = 64 }))
                        cp = assert(dlmp.create_checkpoint({ player = p, x = 1, y = 2, z = 3, kind = "race", next_x = 9 }))
                        assert(dlmp.show_dialog(p, { kind = "list", title = "T", items = { "a", "b" } },
                            function(who, button, item, text)
                                probe("answer " .. who:id() .. " " .. button .. " " .. item .. " " .. tostring(text))
                            end))
                        return true
                    end
                    function zone_ops()
                        local p = dlmp.get_player(0)
                        return zone:set_color(0x0000FF, 32) == true and zone:flash(0xFF0000) == true
                            and zone:stop_flash() == true and zone:hide(p) == true and zone:show(p) == true
                            and zone:hide() == true and zone:show() == true
                    end
                    function destroy_zone()
                        local other = assert(dlmp.create_gang_zone({ min_x = 5, min_y = 6, max_x = 7, max_y = 8 }))
                        local ok = dlmp.destroy_gang_zone(other)
                        local again, err = dlmp.destroy_gang_zone(other)
                        local set, set_err = other:flash(0xFF0000)
                        return ok == true and again == nil and err ~= nil and set == nil and set_err ~= nil
                    end
                    function bad_zone()
                        local z, err = dlmp.create_gang_zone({ min_x = 3, min_y = 2, max_x = 1, max_y = 4 })
                        return z == nil and err ~= nil
                    end
                    function blip_style()
                        local styled = assert(dlmp.create_blip({ x = 1, y = 2, z = 3, size = 0.5, pulse = true,
                            short_range = true, draw_distance = 20000 }))
                        local bad, err = dlmp.create_blip({ x = 1, y = 2, z = 3, size = 9 })
                        local far, far_err = dlmp.create_blip({ x = 1, y = 2, z = 3, draw_distance = 0 })
                        local set_bad, set_err = styled:set_size(0.1)
                        return bad == nil and err ~= nil and far == nil and far_err ~= nil
                            and set_bad == nil and set_err ~= nil
                            and styled:set_size(2) == true and styled:set_pulse(false) == true
                            and styled:set_short_range(false) == true and styled:set_draw_distance(nil) == true
                            and styled:set_draw_distance(50) == true
                    end
                    function bad_kind() return (pcall(dlmp.create_checkpoint, { player = dlmp.get_player(0), x = 0, y = 0, z = 0, kind = "x" })) end
                    function bad_attach()
                        return (pcall(dlmp.create_label, { text = "t", attach_player = dlmp.get_player(0), attach_vehicle = dlmp.get_player(0) }))
                    end
                    function destroy_label()
                        local ok = dlmp.destroy_label(label)
                        local again, err = dlmp.destroy_label(label)
                        local set, set_err = label:set_text("x")
                        return ok == true and again == nil and err ~= nil and set == nil and set_err ~= nil
                    end
                    dlmp.add_event_handler("checkpoint_enter", dlmp.resource_root, function(p, c)
                        probe("enter " .. p:id() .. " " .. tostring(c == cp))
                    end)
                    "#,
                )
            })
            .0
    };
    let call = |h: &mut Harness, f: &str| {
        let code = format!("return {f}()");
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code.as_str())
                .eval::<bool>()
                .expect("eval")
        })
    };

    let (made, sends) = call(&mut h, "make");
    assert!(made);
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::Blip {
            active: true,
            sprite: 7,
            ..
        }
    )));
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::GangZone {
            active: true,
            color: 0x00FF00,
            alpha: 64,
            ..
        }
    )));
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::Checkpoint { active: true, .. }))
    );
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::DialogShow { .. })));
    let (styled, sends) = call(&mut h, "blip_style");
    assert!(styled);
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::Blip {
            active: true,
            size: 0.5,
            flags: 3,
            ..
        }
    )));
    assert!(call(&mut h, "zone_ops").0);
    assert!(call(&mut h, "bad_zone").0);
    assert!(call(&mut h, "destroy_zone").0);
    assert!(
        !sends.iter().any(|s| matches!(s.packet, Outbound::Label3D { .. })),
        "the label is in another world"
    );
    assert!(!call(&mut h, "bad_kind").0, "an unknown kind is a Lua error");
    assert!(!call(&mut h, "bad_attach").0, "two attachments are a Lua error");
    assert!(call(&mut h, "destroy_label").0);

    // The element contract: the source is the checkpoint, under the owner's resource_root.
    let checkpoint = h.host.registries.borrow().owned.every::<CheckpointId>()[0];
    {
        h.run_in_dispatch(|h| {
            h.dispatch_checkpoint_event(&CheckpointEvent {
                player: PlayerId(0),
                checkpoint,
                entered: true,
            });
        });
    }
    assert!(log.borrow().iter().any(|l| l == "enter 0 true"), "{:?}", log.borrow());

    // One answer: the entry is gone after the callback.
    let dialog: DialogId = h.host.registries.borrow().dialogs[0].dialog;
    let response = DialogResponse {
        player: PlayerId(0),
        dialog,
        button: 1,
        item: Some(1),
        text: None,
        values: None,
    };
    {
        h.run_in_dispatch(|h| h.dispatch_dialog_response(&response));
        let before = log.borrow().len();
        h.run_in_dispatch(|h| h.dispatch_dialog_response(&response));
        assert_eq!(log.borrow().len(), before, "called back once");
    }
    assert!(
        log.borrow().iter().any(|l| l == "answer 0 2 2 nil"),
        "{:?}",
        log.borrow()
    );

    // A stop takes the rest back through the facade.
    let (_, sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::Blip { active: false, .. }))
    );
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::GangZone { active: false, .. }))
    );
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::Checkpoint { active: false, .. }))
    );
    assert!(h.session.api().checkpoint_inside(checkpoint).is_none());
}

#[test]
fn a_world_marker_belongs_to_its_resource_and_raises_events_at_itself() {
    use crate::protocol::{Outbound, WORLD_MARKER_RING};
    use crate::sdk::{WorldMarkerEvent, WorldMarkerId};

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let (id, log) = {
        h.run_in_dispatch(|h| {
            start_probed(
                h,
                "markers",
                r#"
                    function make()
                        ring = assert(dlmp.create_world_marker({ kind = "ring", x = 1, y = 2, z = 3, size = 4,
                            color = 0x00FF00, target_x = 9 }))
                        return ring:kind() == "ring"
                    end
                    function edit()
                        local bad, err = ring:set_size(0)
                        return bad == nil and err ~= nil and ring:set_size(5) == true
                            and ring:set_color(0xFF0000, 100) == true and ring:set_target(1, 9, 3) == true
                            and ring:set_position(2, 2, 3) == true and #ring:players() == 0
                    end
                    function bad_kind() return (pcall(dlmp.create_world_marker, { x = 0, y = 0, z = 0, kind = "x" })) end
                    function destroy_other()
                        local other = assert(dlmp.create_world_marker({ kind = "corona", x = 0, y = 0, z = 3 }))
                        local ok = dlmp.destroy_world_marker(other)
                        local again, err = dlmp.destroy_world_marker(other)
                        local read, read_err = other:players()
                        return ok == true and again == nil and err ~= nil and read == nil and read_err ~= nil
                    end
                    dlmp.add_event_handler("world_marker_enter", dlmp.resource_root, function(p, m)
                        probe("enter " .. p:id() .. " " .. tostring(m == ring) .. " " .. tostring(m))
                    end)
                    "#,
            )
        })
        .0
    };
    let call = |h: &mut Harness, f: &str| {
        let code = format!("return {f}()");
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code.as_str())
                .eval::<bool>()
                .expect("eval")
        })
    };

    let (made, sends) = call(&mut h, "make");
    assert!(made);
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::WorldMarker {
            active: true,
            kind: WORLD_MARKER_RING,
            size: 4.0,
            alpha: 255,
            target: [9.0, 2.0, 3.0],
            ..
        }
    )));
    let (edited, sends) = call(&mut h, "edit");
    assert!(edited);
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::WorldMarker {
            active: true,
            size: 5.0,
            color: 0xFF0000,
            alpha: 100,
            ..
        }
    )));
    assert!(!call(&mut h, "bad_kind").0, "an unknown kind is a Lua error");
    assert!(call(&mut h, "destroy_other").0);

    let marker = h.host.registries.borrow().owned.every::<WorldMarkerId>()[0];
    h.run_in_dispatch(|h| {
        h.dispatch_world_marker_event(&WorldMarkerEvent {
            player: PlayerId(0),
            marker,
            entered: true,
        });
    });
    let expected = format!("enter 0 true world_marker:{}", marker.0);
    assert!(log.borrow().contains(&expected), "{:?}", log.borrow());

    let (_, sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::WorldMarker { active: false, .. }))
    );
    assert!(h.session.api().world_marker(marker).is_none());
}

#[test]
fn a_polygon_colshape_reads_back_its_points_and_takes_new_ones() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (id, log) = h
        .run_in_dispatch(|h| {
            start_probed(
                h,
                "turf",
                r#"
                local function square(x, y, z, half)
                    return {
                        kind = "polygon",
                        points = {
                            { x = x - half, y = y - half }, { x = x + half, y = y - half },
                            { x = x + half, y = y + half }, { x = x - half, y = y + half },
                        },
                        min_z = z - 5,
                        max_z = z + 5,
                    }
                end
                function make()
                    local x, y, z = dlmp.get_player(0):position()
                    shape = assert(dlmp.create_colshape(square(x, y, z, 5)))
                    local form = shape:form()
                    return form.kind == "polygon" and #form.points == 4
                        and math.abs(form.points[2].x - (x + 5)) < 0.01 and math.abs(form.points[2].y - (y - 5)) < 0.01
                        and math.abs(form.max_z - (z + 5)) < 0.01
                end
                function move_away()
                    local x, y, z = dlmp.get_player(0):position()
                    return shape:set_form(square(x + 100, y, z, 5)) == true
                end
                function shown()
                    return shape:show(dlmp.get_player(0)) == true
                end
                function too_few()
                    local c, err = dlmp.create_colshape({
                        kind = "polygon", points = { { x = 0, y = 0 }, { x = 1, y = 0 } }, min_z = 0, max_z = 1,
                    })
                    return c == nil and err ~= nil
                end
                function bad_point()
                    return (pcall(dlmp.create_colshape, {
                        kind = "polygon", points = { { x = 0 }, { x = 1, y = 0 }, { x = 0, y = 1 } }, min_z = 0, max_z = 1,
                    }))
                end
                function holed()
                    local form = shape:form()
                    local p = form.points
                    p[5] = { x = p[4].x, y = (p[4].y + p[1].y) / 2 }
                    p[4] = nil
                    local ok = pcall(shape.set_form, shape, form)
                    return not ok and #shape:form().points == 4
                end
                dlmp.add_event_handler("colshape_enter", dlmp.resource_root, function(c, player)
                    probe("enter " .. player:id())
                end)
                dlmp.add_event_handler("colshape_leave", dlmp.resource_root, function(c, player)
                    probe("leave " .. player:id())
                end)
                "#,
            )
        })
        .0;
    let call = |h: &mut Harness, f: &str| {
        let code = format!("return {f}()");
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code.as_str())
                .eval::<bool>()
                .expect("eval")
        })
        .0
    };

    assert!(call(&mut h, "make"));
    assert!(call(&mut h, "shown"), "a polygon shows its outline as any form does");
    assert!(call(&mut h, "too_few"), "two points is nil, err");
    assert!(!call(&mut h, "bad_point"), "a point without y is a Lua error");
    assert!(
        call(&mut h, "holed"),
        "a hole in the points is a Lua error, not a shorter outline"
    );
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(*log.borrow(), vec!["enter 0"]);

    assert!(call(&mut h, "move_away"));
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(
        log.borrow().last().map(String::as_str),
        Some("leave 0"),
        "new points, no frame needed"
    );
}

#[test]
fn a_colshape_belongs_to_its_resource_and_raises_events_at_itself() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (id, log) = {
        h.run_in_dispatch(|h| {
                start_probed(h,
                    "zones",
                    r#"
                    function make()
                        local x, y, z = dlmp.get_player(0):position()
                        shape = assert(dlmp.create_colshape({ kind = "cylinder", x = x, y = y, z = z - 1, radius = 5, height = 10 }))
                        victim = assert(dlmp.create_colshape({ kind = "sphere", x = x, y = y, z = z, radius = 5 }))
                        return true
                    end
                    function bad_kind() return (pcall(dlmp.create_colshape, { kind = "x", x = 0, y = 0, z = 0 })) end
                    function missing_field() return (pcall(dlmp.create_colshape, { kind = "sphere", x = 0, y = 0, z = 0 })) end
                    function bad_size()
                        local c, err = dlmp.create_colshape({ kind = "sphere", x = 0, y = 0, z = 0, radius = -1 })
                        return c == nil and err ~= nil
                    end
                    function bad_handle() return (pcall(dlmp.destroy_colshape, dlmp.get_player(0))) end
                    function read()
                        local players = shape:players()
                        return #players == 1 and players[1]:id() == 0 and #shape:vehicles() == 0
                    end
                    function destroy()
                        local ok = dlmp.destroy_colshape(shape)
                        local again, err = dlmp.destroy_colshape(shape)
                        local players, read_err = shape:players()
                        local vehicles, vehicles_err = shape:vehicles()
                        return ok == true and again == nil and err ~= nil and players == nil and read_err ~= nil
                            and vehicles == nil and vehicles_err ~= nil and shape:id() > 0
                    end
                    dlmp.add_event_handler("colshape_enter", dlmp.resource_root, function(c, player, vehicle)
                        probe("enter " .. tostring(c == shape) .. " " .. player:id() .. " " .. tostring(vehicle)
                            .. " " .. tostring(dlmp.source ~= dlmp.resource_root))
                        -- A handler removing another colshape takes the event still queued for it.
                        dlmp.destroy_colshape(victim)
                    end)
                    dlmp.add_event_handler("colshape_leave", dlmp.resource_root, function(c, player)
                        probe("leave " .. tostring(c == shape) .. " " .. player:id())
                    end)
                    "#,
                )
            })
            .0
    };
    let call = |h: &mut Harness, f: &str| {
        let code = format!("return {f}()");
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code.as_str())
                .eval::<bool>()
                .expect("eval")
        })
        .0
    };

    assert!(call(&mut h, "make"));
    assert!(!call(&mut h, "bad_kind"), "an unknown kind is a Lua error");
    assert!(!call(&mut h, "missing_field"), "a missing field is a Lua error");
    assert!(call(&mut h, "bad_size"), "a bad size is nil, err");
    assert!(!call(&mut h, "bad_handle"), "another family's handle is a Lua error");
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(
        *log.borrow(),
        vec!["enter true 0 nil true"],
        "the second one's enter is dropped"
    );
    assert!(call(&mut h, "read"));

    h.session.api().set_virtual_world(PlayerId(0), 3).expect("known");
    h.session.tick();
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(log.borrow().last().map(String::as_str), Some("leave true 0"));

    let colshape = h.host.registries.borrow().owned.every::<crate::sdk::ColshapeId>()[0];
    assert!(call(&mut h, "destroy"));
    assert!(!h.session.api().colshape_exists(colshape));
    assert!(
        h.host
            .registries
            .borrow()
            .owned
            .every::<crate::sdk::ColshapeId>()
            .is_empty()
    );

    // A stop takes the rest back; nothing fires for it.
    let before = log.borrow().len();
    let survivor = {
        let mut api = h.session.api();
        api.add_colshape(
            crate::sdk::ColshapeForm::Sphere {
                center: [0.0; 3],
                radius: 1.0,
            },
            crate::sdk::WorldScope::default(),
        )
        .expect("valid")
    };
    h.host.registries.borrow_mut().owned.own(id, survivor);
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert!(!h.session.api().colshape_exists(survivor));
    assert_eq!(log.borrow().len(), before);
}

#[test]
fn labels_blips_markers_and_zones_read_back_what_the_server_keeps() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    connect(&mut h.session, host_addr(2));
    let (id, _log) = start_with_probe(
        &mut h,
        "reads",
        r#"
            local p, q
            local function same(got, want) return table.concat(got, " ") == want end
            function reads()
                p, q = dlmp.get_player(0), dlmp.get_player(1)
                label = assert(dlmp.create_label({ text = "shop", color = 0x00FF00, x = 1, y = 2, z = 3 }))
                tag = assert(dlmp.create_label({ text = "tag", attach_player = p, z = 1 }))
                blip = assert(dlmp.create_blip({ x = 1, y = 2, z = 3, icon = 7, color = 0x00FF00 }))
                follow = assert(dlmp.create_blip({ attach_player = p }))
                marker = assert(dlmp.create_objective_marker({ x = 1, y = 2, z = 3, text = "Go" }))
                pointer = assert(dlmp.create_objective_marker({ attach_vehicle = assert(dlmp.create_vehicle({
                    model = 411, x = 5, y = 0, z = 3 })) }))
                zone = assert(dlmp.create_gang_zone({ min_x = 1, min_y = 2, max_x = 3, max_y = 4, color = 0x00FF00,
                    alpha = 64 }))
                ring = assert(dlmp.create_world_marker({ kind = "ring", x = 1, y = 2, z = 3, size = 2, color = 0xFF0000 }))

                assert(label:set_text("bank") and label:set_color(0xFF0000) and label:set_position(4, 5, 6))
                assert(label:text() == "bank" and label:color() == 0xFF0000, "label")
                assert(same({ label:position() }, "4.0 5.0 6.0") and label:attached_to() == nil, "label place")
                assert(same({ tag:position() }, "0.0 0.0 1.0") and tag:attached_to() == p, "label offset")

                assert(blip:set_color(0x0000FF) and blip:set_position(7, 8, 9) and blip:set_size(2)
                    and blip:set_pulse(true) and blip:set_short_range(true) and blip:set_draw_distance(150))
                assert(blip:color() == 0x0000FF and blip:size() == 2 and blip:is_pulsing() == true
                    and blip:is_short_range() == true and blip:draw_distance() == 150, "blip")
                assert(same({ blip:position() }, "7.0 8.0 9.0") and blip:attached_to() == nil, "blip place")
                assert(blip:set_draw_distance(nil) and blip:draw_distance() == nil, "any distance")
                local x, err = follow:position()
                assert(x == nil and err == "an attached blip follows its entity", tostring(err))
                assert(follow:attached_to() == p, "blip entity")

                assert(marker:color() == nil and marker:text() == "Go", "theme color")
                assert(marker:set_text("Drop") and marker:set_color(0xFF8800) and marker:set_position(1, 1, 1))
                assert(marker:text() == "Drop" and marker:color() == 0xFF8800, "marker")
                assert(same({ marker:position() }, "1.0 1.0 1.0") and marker:attached_to() == nil, "marker place")
                local mx, merr = pointer:position()
                assert(mx == nil and merr == "an attached marker follows its entity", tostring(merr))
                assert(tostring(pointer:attached_to()):find("vehicle") ~= nil, "marker entity")

                assert(zone:set_area(-10, -20, 10, 20) and zone:set_color(0x0000FF) and zone:flash(0xFF0000))
                assert(same({ zone:area() }, "-10.0 -20.0 10.0 20.0"), "area")
                assert(same({ zone:color() }, "255 64") and zone:flash_color() == 0xFF0000, "zone colors")
                assert(zone:stop_flash() and zone:flash_color() == nil, "not flashing")
                assert(zone:hide(q) and zone:is_shown_to(p) == true and zone:is_shown_to(q) == false, "shown")
                assert(zone:hide() and zone:show(q) and zone:is_shown_to(p) == false and zone:is_shown_to(q) == true)

                assert(ring:set_position(2, 3, 4) and ring:set_size(5) and ring:set_color(0x00FF00, 40)
                    and ring:set_target(9, 9, 9))
                assert(same({ ring:position() }, "2.0 3.0 4.0") and ring:size() == 5, "ring place")
                assert(same({ ring:color() }, "65280 40") and same({ ring:target() }, "9.0 9.0 9.0"), "ring look")
                return true
            end
            function gone()
                assert(dlmp.destroy_label(label) and dlmp.destroy_blip(blip) and dlmp.destroy_objective_marker(marker)
                    and dlmp.destroy_gang_zone(zone) and dlmp.destroy_world_marker(ring))
                local reads = {
                    { label.text, label, "label" }, { label.position, label, "label" },
                    { label.attached_to, label, "label" }, { blip.color, blip, "blip" },
                    { blip.position, blip, "blip" }, { blip.draw_distance, blip, "blip" },
                    { marker.text, marker, "objective marker" }, { marker.position, marker, "objective marker" },
                    { zone.area, zone, "gang zone" }, { zone.flash_color, zone, "gang zone" },
                    { ring.position, ring, "world marker" }, { ring.target, ring, "world marker" },
                }
                for i, r in ipairs(reads) do
                    local v, err = r[1](r[2])
                    assert(v == nil and err == r[3] .. " " .. r[2]:id() .. " not found", i .. ": " .. tostring(err))
                end
                local shown, err = zone:is_shown_to(p)
                assert(shown == nil and err:find("no such gang zone") ~= nil, tostring(err))
                return true
            end
        "#,
    );
    assert!(eval(&mut h, id, "return reads()"));
    assert!(eval(&mut h, id, "return gone()"));
}
