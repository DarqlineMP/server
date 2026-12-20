//! Dialog bindings: forms, tables, menus and offers.

use super::*;
use crate::test_support::Harness;

#[test]
fn a_form_calls_back_with_typed_values_and_goes_with_the_stop() {
    use crate::protocol::Outbound;
    use crate::sdk::{DialogResponse, FormValue};

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let (id, log) = {
        h.run_in_dispatch(|h| {
                start_probed(h,
                    "forms",
                    r#"
                    local fields = {
                        { name = "nick", label = "Nick", type = "text", value = "a", max_length = 8 },
                        { name = "x", label = "X", type = "number", min = -10, max = 10 },
                        { name = "level", label = "Level", type = "slider", min = 0, max = 10, step = 1, value = 5 },
                        { name = "on", label = "On", type = "checkbox", value = true },
                        { name = "team", label = "Team", type = "select", options = { "a", "b" }, value = 2 },
                    }
                    function show()
                        return (dlmp.show_dialog(dlmp.get_player(0), { kind = "form", fields = fields, button2 = "No" },
                            function(who, button, item, text, values)
                                if not values then
                                    probe("cancel " .. button .. " " .. tostring(item) .. " " .. tostring(text))
                                    return
                                end
                                probe(values.nick .. " " .. values.x .. " " .. math.type(values.level) .. " "
                                    .. tostring(values.on) .. " " .. values.team)
                            end))
                    end
                    function bad(kind)
                        local spec = { kind = "form", fields = { { name = "n", label = "L", type = kind, min = 5, max = 1 } } }
                        return select(2, dlmp.show_dialog(dlmp.get_player(0), spec, function() end))
                    end
                    function update()
                        return select(2, dlmp.update_dialog(dlmp.get_player(0), { columns = { "a" } }))
                    end
                    "#,
                )
            })
            .0
    };
    let eval_bool = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<bool>().expect("eval"))
    };
    let (ok, sends) = eval_bool(&mut h, "return show()");
    assert!(ok);
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::DialogForm { .. })));
    assert!(
        eval_bool(&mut h, r#"return bad("slider") ~= nil"#).0,
        "a slider with min > max is refused"
    );
    // A refused show leaves the open form, and a form takes no table update.
    assert_eq!(h.host.registries.borrow().dialogs.len(), 1);
    assert!(eval_bool(&mut h, "return update() ~= nil").0);

    let dialog = h.host.registries.borrow().dialogs[0].dialog;
    let response = DialogResponse {
        player: PlayerId(0),
        dialog,
        button: 0,
        item: None,
        text: None,
        values: Some(vec![
            ("nick".into(), FormValue::Text("bob".into())),
            ("x".into(), FormValue::Number(1.5)),
            ("level".into(), FormValue::Integer(7)),
            ("on".into(), FormValue::Checked(false)),
            ("team".into(), FormValue::Choice(1)),
        ]),
    };
    h.run_in_dispatch(|h| h.dispatch_dialog_response(&response));
    assert!(
        log.borrow().iter().any(|l| l == "bob 1.5 integer false 2"),
        "{:?}",
        log.borrow()
    );

    assert!(eval_bool(&mut h, "return show()").0);
    let dialog = h.host.registries.borrow().dialogs.last().expect("entry").dialog;
    let cancel = DialogResponse {
        player: PlayerId(0),
        dialog,
        button: 1,
        item: None,
        text: None,
        values: None,
    };
    h.run_in_dispatch(|h| h.dispatch_dialog_response(&cancel));
    assert!(
        log.borrow().iter().any(|l| l == "cancel 2 nil nil"),
        "{:?}",
        log.borrow()
    );

    assert!(eval_bool(&mut h, "return show()").0);
    let (_, sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::DialogHide { .. })));
}

#[test]
fn a_stop_closes_the_dialog_of_the_resource_and_no_other() {
    use crate::protocol::Outbound;

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            function show()
                return (dlmp.show_dialog(dlmp.get_player(0), { text = "t" }, function() end))
            end
        "#;
    let mut start = |name: &str| h.run_in_dispatch(|h| start_probed(h, name, script)).0.0;
    let a = start("a");
    let b = start("b");
    let show = |h: &mut Harness, id: crate::resource::ResourceId| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load("return show()")
                .eval::<bool>()
                .expect("eval")
        })
    };
    assert!(show(&mut h, a).0);
    assert!(show(&mut h, b).0);
    assert_eq!(
        h.host.registries.borrow().dialogs.len(),
        1,
        "the replaced show's callback is dropped"
    );

    let stop = |h: &mut Harness, id: crate::resource::ResourceId| h.run_in_dispatch(|h| h.stop_resource(id)).1;
    let sends = stop(&mut h, a);
    assert!(
        !sends.iter().any(|s| matches!(s.packet, Outbound::DialogHide { .. })),
        "another resource's dialog stays"
    );
    let sends = stop(&mut h, b);
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::DialogHide { .. })));
}

#[test]
fn an_offer_calls_back_its_shower_once_and_goes_with_the_stop() {
    use crate::protocol::{Inbound, Outbound};

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            log = {}
            function show()
                return dlmp.show_offer(dlmp.get_player(0), { text = "Duel?", duration_ms = 5000 }, function(p, answer)
                    log[#log + 1] = answer
                end)
            end
            function joined() return table.concat(log, ",") end
        "#;
    let id = h.run_in_dispatch(|h| start_probed(h, "o", script)).0.0;
    let show = |h: &mut Harness| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load("return show()")
                .eval::<(Option<bool>, Option<String>)>()
                .expect("eval")
        })
    };
    let drain = |h: &mut Harness| {
        let events = drain!(h.session, Offer);
        h.run_in_dispatch(|h| {
            for event in &events {
                h.dispatch_offer_event(event);
            }
        });
    };
    let log = |h: &mut Harness| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load("return joined()")
                .eval::<String>()
                .expect("eval")
        })
        .0
    };

    let ((shown, _), sends) = show(&mut h);
    assert_eq!(shown, Some(true));
    let offer_id = sends
        .iter()
        .find_map(|s| match s.packet {
            Outbound::OfferShow { offer_id, .. } => Some(offer_id),
            _ => None,
        })
        .expect("the card");
    let ((refused, err), _) = show(&mut h);
    assert_eq!(refused, None, "a player with an open offer refuses the next");
    assert!(err.expect("why").contains("open offer"));

    h.session.handle(
        Inbound::OfferResponse {
            event_id: 1,
            offer_id,
            accept: 1,
        },
        host_addr(1),
    );
    drain(&mut h);
    assert_eq!(log(&mut h), "accept");

    show(&mut h);
    h.session.advance(Duration::from_secs(6));
    h.session.expire_offers();
    drain(&mut h);
    assert_eq!(log(&mut h), "accept,timeout");

    show(&mut h);
    let sends = h.run_in_dispatch(|h| h.stop_resource(id)).1;
    assert!(
        sends.iter().any(|s| matches!(s.packet, Outbound::OfferHide { .. })),
        "the stop takes the card down"
    );
    h.session.advance(Duration::from_secs(6));
    assert!(h.session.expire_offers().is_empty());
}

#[test]
fn a_show_from_an_offer_callback_leaves_the_other_ended_offers_their_call() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    connect(&mut h.session, host_addr(2));
    let script = r#"
            log = {}
            local function show(id)
                return dlmp.show_offer(dlmp.get_player(id), { text = "Duel?", duration_ms = 5000 }, function(p, answer)
                    log[#log + 1] = p:id() .. answer
                    dlmp.show_offer(p, { text = "Again?", duration_ms = 5000 })
                end)
            end
            function both() return show(0) and show(1) end
            function joined() return table.concat(log, ",") end
        "#;
    let id = h.run_in_dispatch(|h| start_probed(h, "o", script)).0.0;
    let eval = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
            .0
    };
    {
        let shown = h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load("return both()")
                .eval::<bool>()
                .expect("eval")
        });
        assert!(shown.0);
    }
    h.session.advance(Duration::from_secs(6));
    h.session.expire_offers();
    // One at a time, as `event_dispatch` hands them out: a callback's show must see the other ended offer still waiting.
    while let Some((_, event)) = h.session.next_event() {
        if let GameEvent::Offer(event) = event {
            h.run_in_dispatch(|h| h.dispatch_offer_event(&event));
        }
    }
    let log = eval(&mut h, "return joined()");
    assert!(log.contains("0timeout") && log.contains("1timeout"), "{log}");
}

#[test]
fn a_menu_calls_back_its_shower_by_item_name_and_goes_with_the_stop() {
    use crate::protocol::{Inbound, MENU_INPUT_BACK, MENU_INPUT_HOVER, MENU_INPUT_SELECT, MENU_NO_ITEM, Outbound};

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            log = {}
            function show()
                return (dlmp.show_menu(dlmp.get_player(0), {
                    title = "Shop",
                    items = {
                        { name = "buy", label = "Buy", value = "$5", description = "One" },
                        { name = "off", label = "Off", disabled = true },
                        { name = "more", label = "More", items = { { name = "deep", label = "Deep" } } },
                    },
                }, {
                    on_hover = function(p, name) log[#log + 1] = "hover " .. name end,
                    on_select = function(p, name) log[#log + 1] = "select " .. name end,
                    on_close = function(p) log[#log + 1] = "close" end,
                }))
            end
            function loop()
                local t = { items = {} }
                t.items[1] = { name = "x", label = "x", items = t.items }
                return dlmp.show_menu(dlmp.get_player(0), t)
            end
            function hide()
                return (dlmp.hide_menu(dlmp.get_player(0)))
            end
            function joined() return table.concat(log, ",") end
        "#;
    let id = h.run_in_dispatch(|h| start_probed(h, "m", script)).0.0;
    let (shown, sends) = h.run_in_dispatch(|h| {
        h.vm_of(id)
            .expect("vm")
            .load("return show()")
            .eval::<bool>()
            .expect("eval")
    });
    assert!(shown);
    let level = sends
        .iter()
        .find_map(|s| match s.packet {
            Outbound::MenuShow { menu_id, .. } => Some(menu_id),
            _ => None,
        })
        .expect("the root level");

    let input = |h: &mut Harness, event_id, action, item| {
        h.session.handle(
            Inbound::MenuInput {
                event_id,
                menu_id: level,
                action,
                item,
            },
            host_addr(1),
        );
        crate::event_dispatch::after_packet(&mut h.session, &mut h.host)
    };
    input(&mut h, 1, MENU_INPUT_HOVER, 0);
    input(&mut h, 2, MENU_INPUT_SELECT, 0);
    input(&mut h, 3, MENU_INPUT_SELECT, 1);
    input(&mut h, 4, MENU_INPUT_BACK, MENU_NO_ITEM);
    let log = {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load("return joined()")
                .eval::<String>()
                .expect("eval")
        })
        .0
    };
    assert_eq!(log, "hover buy,select buy,close");
    assert!(h.host.registries.borrow().menus.is_empty(), "a close ends the entry");

    let fails = |h: &mut Harness, code: &str| {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<bool>().is_err())
            .0
    };
    assert!(fails(&mut h, "return loop()"), "a table that holds itself");
    assert!(!fails(&mut h, "return show()"));
    assert!(!fails(&mut h, "return hide()"));
    assert!(!fails(&mut h, "return show()"));
    let sends = h.run_in_dispatch(|h| h.stop_resource(id)).1;
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::MenuHide { .. })));
}

#[test]
fn a_table_dialog_updates_for_its_shower_and_a_passive_table_goes_with_the_stop() {
    use crate::protocol::Outbound;

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            local spec = {
                kind = "table",
                title = "Scores",
                columns = { "Name", { title = "Score", align = "right" } },
                rows = { { "Nyx", 12 }, { { text = "Rae", color = 0x40FF80 }, 7.5 } },
            }
            function show()
                return (dlmp.show_dialog(dlmp.get_player(0), spec, function() end))
            end
            function update()
                spec.rows[1][2] = 13
                return (dlmp.update_dialog(dlmp.get_player(0), spec))
            end
            function bad_cell()
                return pcall(dlmp.show_table, dlmp.get_player(0), { columns = { "A" }, rows = { { true } } })
            end
            function bad_align()
                return pcall(dlmp.show_table, dlmp.get_player(0), { columns = { { title = "A", align = "up" } } })
            end
            function passive()
                return (dlmp.show_table(dlmp.get_player(0), { title = "Held", columns = { "A" }, rows = { { "a" } } }))
            end
            function passive_update()
                return (dlmp.update_table(dlmp.get_player(0), { columns = { "A" }, rows = { { "b" } } }))
            end
            function passive_hide()
                return (dlmp.hide_table(dlmp.get_player(0)))
            end
        "#;
    let mut start = |name: &str| h.run_in_dispatch(|h| start_probed(h, name, script)).0.0;
    let a = start("a");
    let b = start("b");
    let call = |h: &mut Harness, id: crate::resource::ResourceId, code: &str| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(code)
                .eval::<Option<bool>>()
                .expect("eval")
        })
    };

    let (shown, sends) = call(&mut h, a, "return show()");
    assert_eq!(shown, Some(true));
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::DialogTableRows {
            row_count: 2,
            columns: 2,
            ..
        }
    )));
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::DialogTable {
            rev: 1,
            rows: 2,
            passive: false,
            ..
        }
    )));

    let (updated, sends) = call(&mut h, b, "return update()");
    assert_eq!(updated, None, "another resource's table");
    assert!(sends.is_empty());
    let (updated, sends) = call(&mut h, a, "return update()");
    assert_eq!(updated, Some(true));
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::DialogTableRows {
            first_row: 0,
            row_count: 1,
            ..
        }
    )));

    assert_eq!(call(&mut h, a, "return (bad_cell())").0, Some(false));
    assert_eq!(call(&mut h, a, "return (bad_align())").0, Some(false));

    assert_eq!(call(&mut h, b, "return passive()").0, Some(true));
    assert_eq!(call(&mut h, a, "return passive_update()").0, None);
    assert_eq!(call(&mut h, b, "return passive_update()").0, Some(true));

    let hides = |sends: &[crate::session::Send]| {
        sends
            .iter()
            .filter(|s| matches!(s.packet, Outbound::DialogHide { .. }))
            .count()
    };
    let stop = |h: &mut Harness, id: crate::resource::ResourceId| h.run_in_dispatch(|h| h.stop_resource(id)).1;
    assert_eq!(hides(&stop(&mut h, b)), 1, "its passive table, not the other's dialog");
    assert_eq!(hides(&stop(&mut h, a)), 1, "its dialog");
}

#[test]
fn a_move_calls_back_its_resource_once_and_a_replaced_or_departed_one_never() {
    use crate::protocol::{Inbound, Outbound};

    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let script = r#"
            log = {}
            function move(spec)
                return dlmp.redirect_player(dlmp.get_player(0), spec, function(p, answer)
                    log[#log + 1] = answer
                end)
            end
            function joined() return table.concat(log, ",") end
        "#;
    let id = h.run_in_dispatch(|h| start_probed(h, "r", script)).0.0;
    let offer = |h: &mut Harness, spec: &str| {
        let ((ok, err), sends) = h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load(format!("return move({spec})"))
                .eval::<(Option<bool>, Option<String>)>()
                .expect("eval")
        });
        let redirect = sends.iter().find_map(|s| match &s.packet {
            Outbound::RedirectOffer {
                redirect_id,
                host,
                port,
                ..
            } => Some((*redirect_id, host[..4].to_vec(), *port)),
            _ => None,
        });
        (ok, err, redirect)
    };
    let answer = |h: &mut Harness, event_id: u32, redirect_id: u32, accept: u8| {
        h.session.handle(
            Inbound::RedirectResponse {
                event_id,
                redirect_id,
                accept,
            },
            host_addr(1),
        );
        let events = drain!(h.session, Redirect);
        h.run_in_dispatch(|h| {
            for event in &events {
                h.dispatch_redirect_event(event);
            }
        });
    };
    let log = |h: &mut Harness| {
        h.run_in_dispatch(|h| {
            h.vm_of(id)
                .expect("vm")
                .load("return joined()")
                .eval::<String>()
                .expect("eval")
        })
        .0
    };

    for bad in [
        r#"{ port = 0 }"#,
        r#"{ host = "a..b", port = 1 }"#,
        r#"{ port = 1, password = "a\nb" }"#,
    ] {
        let (ok, err, sent) = offer(&mut h, bad);
        assert_eq!(ok, None, "{bad}");
        assert!(err.is_some() && sent.is_none(), "{bad}");
    }
    let (_, _, first) = offer(&mut h, r#"{ host = "Hub.Example.net", port = 7778 }"#);
    let (first, host, port) = first.expect("the offer");
    assert_eq!(
        (host.as_slice(), port),
        (&b"hub."[..], 7778),
        "the host goes out in lowercase"
    );
    let (_, _, second) = offer(&mut h, r#"{ port = 7779, password = "pw" }"#);
    let second = second.expect("the next offer").0;
    assert_ne!(first, second);

    answer(&mut h, 1, first, 1);
    assert_eq!(log(&mut h), "", "a replaced move calls back no more");
    answer(&mut h, 2, second, 2);
    assert_eq!(log(&mut h), "", "an answer other than 0 or 1 is dropped");
    answer(&mut h, 3, second, 0);
    assert_eq!(log(&mut h), "decline");
    answer(&mut h, 4, second, 1);
    assert_eq!(log(&mut h), "decline", "one answer per move");

    let (_, _, third) = offer(&mut h, r#"{ port = 7778 }"#);
    let third = third.expect("a move after an answer").0;
    answer(&mut h, 5, third, 1);
    assert_eq!(log(&mut h), "decline,accept");

    let (_, _, gone) = offer(&mut h, r#"{ port = 7778 }"#);
    h.session.closed(host_addr(1));
    assert!(
        !h.session
            .api()
            .redirect_is_pending(PlayerId(0), crate::sdk::RedirectId(gone.expect("offer").0)),
        "the move goes with its player"
    );

    connect(&mut h.session, host_addr(2));
    let (_, _, stopped) = offer(&mut h, r#"{ port = 7778 }"#);
    let stopped = stopped.expect("offer").0;
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    h.session.handle(
        Inbound::RedirectResponse {
            event_id: 1,
            redirect_id: stopped,
            accept: 1,
        },
        host_addr(2),
    );
    let events = drain!(h.session, Redirect);
    assert_eq!(events.len(), 1, "the core still takes the answer");
    h.run_in_dispatch(|h| h.dispatch_redirect_event(&events[0]));
}
