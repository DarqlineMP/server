//! Voice bindings: channels, hearing distance and mute.

use super::*;
use crate::test_support::Harness;

#[test]
fn a_voice_channel_belongs_to_its_resource_and_reports_who_joins_and_leaves() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (id, log) = {
        h.run_in_dispatch(|h| {
            start_probed(
                h,
                "channels",
                r#"
                    dlmp.add_event_handler("voice_channel_join", dlmp.root, function(channel, player)
                        probe("join " .. channel:name() .. " " .. player:id())
                    end)
                    dlmp.add_event_handler("voice_channel_leave", dlmp.root, function(channel, player)
                        probe("leave " .. channel:name() .. " " .. player:id())
                    end)
                    function make()
                        radio = assert(dlmp.create_voice_channel({
                            name = "Radio", nearby = true, anyone_speaks = true, sound = "radio",
                        }))
                        team = assert(dlmp.create_voice_channel({ name = "Team" }))
                        local phone = assert(dlmp.create_voice_channel({ name = "Phone", sound = "phone" }))
                        local sounds = radio:sound() == "radio" and team:sound() == "normal" and phone:sound() == "phone"
                        assert(dlmp.destroy_voice_channel(phone))
                        return sounds and radio:nearby() and radio:anyone_speaks() and not team:nearby()
                            and not team:anyone_speaks() and team:name() == "Team" and tostring(team) ~= tostring(radio)
                    end
                    function bad_spec() return (pcall(dlmp.create_voice_channel, {})) end
                    function bad_sound()
                        return (pcall(dlmp.create_voice_channel, { name = "Echo", sound = "echo" }))
                    end
                    function bad_name()
                        local long, err = dlmp.create_voice_channel({ name = string.rep("r", 33) })
                        local empty, err2 = dlmp.create_voice_channel({ name = "" })
                        return long == nil and err ~= nil and empty == nil and err2 ~= nil
                    end
                    function bad_handle() return (pcall(dlmp.destroy_voice_channel, dlmp.get_player(0))) end
                    function join()
                        local p = dlmp.get_player(0)
                        assert(team:add_player(p))
                        assert(team:add_player(p))
                        local members = team:players()
                        return #members == 1 and members[1] == p
                    end
                    function leave()
                        local p = dlmp.get_player(0)
                        assert(team:remove_player(p))
                        assert(team:remove_player(p))
                        return #team:players() == 0
                    end
                    function destroy_radio()
                        assert(radio:add_player(dlmp.get_player(0)))
                        local ok = dlmp.destroy_voice_channel(radio)
                        local again, err = dlmp.destroy_voice_channel(radio)
                        local name, name_err = radio:name()
                        local added, add_err = radio:add_player(dlmp.get_player(0))
                        return ok == true and again == nil and err ~= nil and name == nil and name_err ~= nil
                            and added == nil and add_err ~= nil
                    end
                    "#,
            )
        })
        .0
    };
    let call = |h: &mut Harness, f: &str| -> bool {
        let code = format!("return {f}()");
        let ok = {
            h.run_in_dispatch(|h| {
                h.vm_of(id)
                    .expect("vm")
                    .load(code.as_str())
                    .eval::<bool>()
                    .expect("eval")
            })
            .0
        };
        crate::event_dispatch::after_timers(&mut h.session, &mut h.host);
        ok
    };

    assert!(call(&mut h, "make"));
    assert!(!call(&mut h, "bad_spec"), "no name is a Lua error");
    assert!(!call(&mut h, "bad_sound"), "an unknown sound is a Lua error");
    assert!(call(&mut h, "bad_name"), "a bad name is nil, err");
    assert!(!call(&mut h, "bad_handle"), "another family's handle is a Lua error");
    assert!(call(&mut h, "join"));
    assert!(call(&mut h, "leave"));
    // Joining a channel that is removed before its event is dispatched reports nothing.
    assert!(call(&mut h, "destroy_radio"));
    assert_eq!(*log.borrow(), ["join Team 0", "leave Team 0"]);

    assert!(call(&mut h, "join"));
    let team = crate::sdk::VoiceChannelId(2);
    assert_eq!(h.session.api().voice_channel_players(team), Some(vec![PlayerId(0)]));
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    assert!(h.session.api().voice_channel(team).is_none());
    assert!(
        h.host
            .registries
            .borrow()
            .owned
            .every::<crate::sdk::VoiceChannelId>()
            .is_empty()
    );
}

#[test]
fn a_voice_distance_holds_until_reset_or_the_stop_of_the_resource_that_set_it_last() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let script = r#"
        function set(d) return (dlmp.set_voice_distance(dlmp.get_player(0), d)) == true end
        function get() return dlmp.get_player(0):get_voice_distance() end
        function bad()
            local p = dlmp.get_player(0)
            for _, d in ipairs({ 0.5, 301, 0 / 0, math.huge }) do
                local ok, err = dlmp.set_voice_distance(p, d)
                if ok ~= nil or err == nil then return false end
            end
            return not pcall(dlmp.set_voice_distance, nil, 10)
        end
    "#;
    let (shout, whisper) = {
        h.run_in_dispatch(|h| (start_probed(h, "shout", script).0, start_probed(h, "whisper", script).0))
            .0
    };
    let eval = |h: &mut Harness, id: crate::resource::ResourceId, code: &str| -> mlua::Value {
        h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<mlua::Value>().expect("eval"))
            .0
    };
    let distance = |session: &mut Session| session.api().voice_distance(PlayerId(0));
    let stop = |h: &mut Harness, id: crate::resource::ResourceId| {
        h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stopped");
    };

    // Without a value of a resource the server's default holds.
    let default = crate::voice::plane::DEFAULT_DISTANCE;
    assert_eq!(eval(&mut h, shout, "return get()").as_f32(), Some(default));
    assert_eq!(eval(&mut h, shout, "return bad()"), mlua::Value::Boolean(true));
    assert_eq!(distance(&mut h.session), Some(default));
    // Set and reset with nil.
    assert_eq!(eval(&mut h, shout, "return set(120)"), mlua::Value::Boolean(true));
    assert_eq!(eval(&mut h, whisper, "return get()").as_f32(), Some(120.0));
    assert_eq!(eval(&mut h, shout, "return set(nil)"), mlua::Value::Boolean(true));
    assert_eq!(distance(&mut h.session), Some(default));

    // The resource that set the value last owns it: the other's stop leaves it, its own stop puts the default back.
    eval(&mut h, shout, "return set(120)");
    eval(&mut h, whisper, "return set(2)");
    stop(&mut h, shout);
    assert_eq!(distance(&mut h.session), Some(2.0));
    stop(&mut h, whisper);
    assert_eq!(distance(&mut h.session), Some(default));
    assert!(h.host.registries.borrow().voice_distance_writers.is_empty());
}

#[test]
fn a_voice_mute_is_set_and_read_from_lua() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local p = dlmp.get_player(0)
                probe("before " .. tostring(p:is_voice_muted()))
                probe("set " .. tostring(p:set_voice_muted(true)))
                probe("muted " .. tostring(p:is_voice_muted()))
                probe("flat " .. tostring(dlmp.set_voice_muted(p, false)))
                probe("after " .. tostring(p:is_voice_muted()))
            end)
            "#,
    );
    let base = h.session.now();
    h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(
        *log.borrow(),
        vec!["before false", "set true", "muted true", "flat true", "after false"]
    );
    assert_eq!(h.session.api().voice_muted(PlayerId(0)), Some(false));
    assert_eq!(h.session.api().voice_muted(PlayerId(9)), None);
}
