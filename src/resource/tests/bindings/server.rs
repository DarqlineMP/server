//! Server bindings: the world clock, the player list scope, bans, the password and the mode text.

use super::*;
use crate::test_support::Harness;

#[test]
fn the_world_clock_modes_are_switched_from_lua() {
    // Each mode reaches every player; a value out of range is a refusal (nil, err). The test calendar starts at 00:00 UTC.
    use crate::protocol::Outbound;
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    connect(&mut h.session, host_addr(2));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                probe(tostring(dlmp.run_clock(6, 30, 2000)))
                probe(tostring(dlmp.run_clock(7, 0)))
                probe(tostring(dlmp.freeze_clock(9, 15)))
                probe(tostring(dlmp.realtime_clock(180)))
                local ok, err = dlmp.run_clock(24, 0)
                probe("bad time " .. tostring(ok) .. " " .. tostring(err ~= nil))
                ok, err = dlmp.run_clock(6, 0, 5)
                probe("bad rate " .. tostring(ok) .. " " .. tostring(err ~= nil))
                ok, err = dlmp.realtime_clock(15 * 60)
                probe("bad offset " .. tostring(ok) .. " " .. tostring(err ~= nil))
            end)
            "#,
    );
    let sends = h.tick_timers(h.session.now() + Duration::from_millis(60));
    assert_eq!(
        *log.borrow(),
        vec![
            "true",
            "true",
            "true",
            "true",
            "bad time nil true",
            "bad rate nil true",
            "bad offset nil true",
        ]
    );
    let seen: Vec<_> = sends
        .iter()
        .map(|send| match send.packet {
            Outbound::RunClock {
                hours,
                minutes,
                minute_ms,
                ..
            } => (send.to.len(), hours, minutes, minute_ms),
            Outbound::SetTime { hours, minutes, .. } => (send.to.len(), hours, minutes, 0),
            ref other => panic!("unexpected {other:?}"),
        })
        .collect();
    let mut expected = Vec::new();
    for (hours, minutes, minute_ms) in [(6, 30, 2000), (7, 0, 1000), (9, 15, 0), (3, 0, 60_000)] {
        expected.extend([(1, hours, minutes, minute_ms); 2]);
    }
    assert_eq!(seen, expected, "every mode reaches both players");
}

#[test]
fn the_world_weather_and_the_clock_are_read_with_each_players_own_from_lua() {
    use crate::protocol::Outbound;
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    connect(&mut h.session, host_addr(2));
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                local own = dlmp.find_player(0)
                local other = dlmp.find_player(1)
                probe("world " .. dlmp.world_weather() .. " " .. own:weather())
                probe(tostring(own:set_weather(8)))
                probe(tostring(dlmp.set_world_weather(5)))
                probe("weather " .. dlmp.world_weather() .. " " .. own:weather() .. " " .. other:weather())
                local ok, err = dlmp.set_world_weather(23)
                probe("bad weather " .. tostring(ok) .. " " .. tostring(err ~= nil))
                probe(tostring(dlmp.reset_weather(own)) .. " " .. own:weather())

                probe(tostring(dlmp.freeze_clock(9, 15)))
                probe(tostring(own:set_time(23, 30)))
                probe(string.format("clock %02d:%02d", dlmp.clock_time()))
                local own_h, own_m = own:time()
                local other_h, other_m = other:time()
                probe(string.format("own %02d:%02d other %02d:%02d", own_h, own_m, other_h, other_m))
                probe(tostring(own:reset_time()))
                probe(string.format("reset %02d:%02d", own:time()))
                assert(other:kick("bye") == true)
                local h, time_err = other:time()
                local w, weather_err = other:weather()
                probe("gone " .. tostring(h) .. " " .. time_err .. ", " .. tostring(w) .. " " .. weather_err)
            end)
            "#,
    );
    let sends = h.tick_timers(h.session.now() + Duration::from_millis(60));
    assert_eq!(
        *log.borrow(),
        vec![
            "world 1 1",
            "true",
            "true",
            "weather 5 8 5",
            "bad weather nil true",
            "true 5",
            "true",
            "true",
            "clock 09:15",
            "own 23:30 other 09:15",
            "true",
            "reset 09:15",
            "gone nil player 1 not found, nil player 1 not found",
        ]
    );
    let weather_to: Vec<_> = sends
        .iter()
        .filter_map(|send| match send.packet {
            Outbound::SetWeather { weather, .. } => Some((send.to.clone(), weather)),
            _ => None,
        })
        .collect();
    assert_eq!(
        weather_to,
        vec![
            (vec![host_addr(1)], 8),
            (vec![host_addr(2)], 5),
            (vec![host_addr(1)], 5)
        ],
        "the world weather skips the player with its own"
    );
}

#[test]
fn the_calendar_is_the_step_time_in_unix_seconds() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local function note()
                probe(math.type(dlmp.unix_time()) .. " " .. dlmp.unix_time())
            end
            dlmp.set_timer(50, 1, note)
            dlmp.set_timer(2500, 1, note)
            "#,
    );
    let start = h.session.now();
    h.tick_timers(start + Duration::from_millis(60));
    h.tick_timers(start + Duration::from_millis(2_550));
    let unix = crate::test_support::UNIX_START;
    assert_eq!(
        *log.borrow(),
        vec![format!("integer {unix}"), format!("integer {}", unix + 2)]
    );
}

#[test]
fn uptime_is_the_step_time_in_milliseconds() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local function note()
                probe(math.type(dlmp.uptime_ms()) .. " " .. dlmp.uptime_ms())
            end
            dlmp.set_timer(50, 1, note)
            dlmp.set_timer(2500, 1, note)
            "#,
    );
    let start = h.session.now();
    h.tick_timers(start + Duration::from_millis(60));
    h.tick_timers(start + Duration::from_millis(2_550));
    assert_eq!(*log.borrow(), vec!["integer 60", "integer 2550"]);
}

#[test]
fn dates_are_read_from_the_step_calendar_and_turned_back_into_unix_time() {
    // The test calendar starts at 2026-01-01 00:00 UTC, a Thursday.
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            local function show(d)
                return string.format("%04d-%02d-%02d %02d:%02d:%02d wd%d yd%d", d.year, d.month, d.day, d.hour,
                    d.minute, d.second, d.weekday, d.yearday)
            end
            local function result(value, err)
                return value == nil and ("nil " .. err) or tostring(value)
            end
            dlmp.set_timer(50, 1, function()
                probe(show(dlmp.date()))
                probe(show(dlmp.date(nil, -300)))
                probe(show(dlmp.date(1709208000, 180)))
                local now = dlmp.unix_time()
                probe(tostring(dlmp.time(dlmp.date(now, 330), 330) == now))
                probe(result(dlmp.time({ year = 2026, month = 1, day = 32, hour = 2.0 })))
                probe(math.type(dlmp.time({ year = 2026, month = 1, day = 1 })))
                probe(result(dlmp.date(0, 841)))
                probe(result(dlmp.date(253402300800)))
                probe(result(dlmp.time({ year = 2026, month = 1 })))
                probe(result(dlmp.time({ year = 2026, month = 1, day = 1.5 })))
                probe(result(dlmp.time({ year = 2026, month = "1", day = 1 })))
                probe(result(dlmp.time({ year = 2026, month = 1, day = 1 }, -721)))
                probe(result(dlmp.time({ year = 10000, month = 1, day = 1 })))
                probe(tostring(pcall(dlmp.date, nil, 1.5)))
                probe(tostring(pcall(dlmp.time, nil)))
            end)
            "#,
    );
    h.tick_timers(h.session.now() + Duration::from_millis(60));
    assert_eq!(
        *log.borrow(),
        vec![
            "2026-01-01 00:00:00 wd4 yd1",
            "2025-12-31 19:00:00 wd3 yd365",
            "2024-02-29 15:00:00 wd4 yd60",
            "true",
            "1769911200",
            "integer",
            "nil utc offset 841 out of range (-720..=840 minutes)",
            "nil the date is outside years 1 to 9999",
            "nil day is required",
            "nil day is an integer",
            "nil month is an integer",
            "nil utc offset -721 out of range (-720..=840 minutes)",
            "nil the date is outside years 1 to 9999",
            "false",
            "false",
        ]
    );
}

#[test]
fn player_list_scope_is_set_and_read_from_lua() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                probe("default " .. dlmp.player_list_scope())
                probe("set " .. tostring(dlmp.set_player_list_scope("world")))
                probe("now " .. dlmp.player_list_scope())
                probe("bad " .. tostring(pcall(dlmp.set_player_list_scope, "team")))
                probe("still " .. dlmp.player_list_scope())
            end)
            "#,
    );
    {
        let at = h.session.now() + Duration::from_millis(60);
        h.tick_timers(at);
    }
    assert_eq!(h.session.api().player_list_scope(), crate::sdk::PlayerListScope::World);
    assert_eq!(
        *log.borrow(),
        vec!["default all", "set true", "now world", "bad false", "still world"]
    );
}

#[test]
fn a_ban_from_lua_kicks_the_address_and_refuses_its_next_hello() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1)); // id 0
    connect(&mut h.session, host_addr(2)); // id 1, banned below
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.set_timer(50, 1, function()
                assert(dlmp.get_player(1):ban("Cheating", 3600) == true)
                probe(tostring(dlmp.get_player(1)))
                assert(dlmp.ban_ip("203.0.113.9") == true)
                local ok, err = dlmp.ban_ip("203.0.113.8", string.rep("x", 21))
                assert(ok == nil and err ~= nil)
                ok, err = dlmp.ban_ip("203.0.113.8", "bad\nreason")
                assert(ok == nil and err ~= nil)
                ok, err = dlmp.ban_player(dlmp.get_player(0), "x", 0)
                assert(ok == nil and err ~= nil)
                assert(not pcall(dlmp.ban_ip, "not an address"))
                for _, ban in ipairs(dlmp.bans()) do
                    probe(ban.ip .. " " .. ban.reason .. " " .. tostring(ban.seconds_left and ban.seconds_left > 3590))
                end
                assert(dlmp.unban_ip("203.0.113.9") == true)
                ok, err = dlmp.unban_ip("203.0.113.9")
                assert(ok == nil and err ~= nil)
                probe(tostring(#dlmp.bans()))
            end)
            "#,
    );
    let base = h.session.now();
    let sends = h.tick_timers(base + Duration::from_millis(60));
    assert_eq!(
        *log.borrow(),
        vec!["nil", "127.0.0.2 Cheating true", "203.0.113.9  nil", "1"]
    );
    let notice = sends
        .iter()
        .find_map(|s| match s.packet {
            Outbound::KickNotify { reason } if s.to == vec![host_addr(2)] => Some(reason),
            _ => None,
        })
        .expect("the banned player is told why");
    assert!(notice.starts_with(b"Banned for 1h 0m: Cheating\0"));
    assert!(
        h.session.api().player(PlayerId(0)).is_some(),
        "another address plays on"
    );

    let sends = h.session.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: nm_at(host_addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        host_addr(2),
    );
    let Outbound::ConnectReject {
        reason: crate::protocol::ConnectRefusal::Banned,
        text,
        ban_seconds,
        ..
    } = sends[0].packet
    else {
        panic!("expected a ban refusal, got {sends:?}");
    };
    assert!(text.starts_with(b"Cheating\0"));
    assert!((3590..=3600).contains(&ban_seconds));
}

#[test]
fn the_server_password_is_set_and_cleared_from_lua_and_never_read_back() {
    let mut h = Harness::new();
    let ((_, log), _) = h.run_in_dispatch(|h| {
        start_probed(
            h,
            "pw",
            r#"
            dlmp.add_console_command("pw", function(what)
                if what == "set" then
                    probe(tostring(dlmp.set_server_password("два слова")))
                    probe(tostring(dlmp.set_server_password(string.rep("x", 65))))
                    probe(tostring(dlmp.set_server_password("tab	here")))
                    probe(tostring(dlmp.server_password))
                else
                    probe(tostring(dlmp.set_server_password(nil)))
                end
            end)
            "#,
        )
    });
    h.run_in_dispatch(|h| h.dispatch_console_command("pw set"));
    assert_eq!(
        *log.borrow(),
        vec!["true", "nil", "nil", "nil"],
        "refused values, no getter"
    );
    assert!(h.session.password_required(), "a refused value changes nothing");
    h.run_in_dispatch(|h| h.dispatch_console_command("pw clear"));
    assert!(!h.session.password_required());
}

#[test]
fn mode_text_is_held_by_its_last_setter_until_cleared_or_stopped() {
    let mut h = Harness::new();
    fn start(h: &mut Harness, name: &str, script: &str) -> crate::resource::ResourceId {
        h.run_in_dispatch(|h| start_probed(h, name, script)).0.0
    }
    // Set while the script loads: the text is not a session action.
    let first = start(
        &mut h,
        "first",
        r#"
            assert(dlmp.set_mode_text("Freeroam") == true)
            function set(text) return dlmp.set_mode_text(text) end
            function get() return dlmp.mode_text() end
            "#,
    );
    assert_eq!(h.host.mode_text(), "Freeroam");
    let eval = |h: &Harness, id: crate::resource::ResourceId, code: &str| {
        h.host
            .vm_of(id)
            .expect("vm")
            .load(code)
            .eval::<(Option<bool>, Option<String>)>()
            .expect("eval")
    };
    for bad in [" Freeroam", "Free\nroam", &"x".repeat(33)] {
        let (ok, err) = eval(&h, first, &format!("return set({bad:?})"));
        assert_eq!(ok, None, "{bad:?} is refused");
        assert!(err.is_some());
    }
    assert_eq!(h.host.mode_text(), "Freeroam", "a refused text changes nothing");
    let second = start(
        &mut h,
        "second",
        r#"assert(dlmp.set_mode_text("Team deathmatch") == true)"#,
    );
    assert_eq!(h.host.mode_text(), "Team deathmatch", "the last setter wins");
    h.run_in_dispatch(|h| h.stop_resource(first)).0.expect("stop first");
    assert_eq!(h.host.mode_text(), "Team deathmatch", "a stop clears only its own text");
    h.run_in_dispatch(|h| h.stop_resource(second)).0.expect("stop second");
    assert_eq!(h.host.mode_text(), "");
}

#[test]
fn map_text_is_its_own_slot_with_the_same_rules() {
    let mut h = Harness::new();
    let (id, _) = h
        .run_in_dispatch(|h| {
            start_probed(
                h,
                "maps",
                r#"
                assert(dlmp.set_map_text("Las Venturas") == true)
                assert(dlmp.map_text() == "Las Venturas")
                assert(dlmp.mode_text() == "", "the mode is another slot")
                local ok, err = dlmp.set_map_text(string.rep("x", 33))
                assert(ok == nil and err:find("map text"))
                "#,
            )
        })
        .0;
    assert_eq!(h.host.map_text(), "Las Venturas");
    assert_eq!(h.host.mode_text(), "");
    h.run_in_dispatch(|h| h.stop_resource(id)).0.expect("stop");
    assert_eq!(h.host.map_text(), "", "a stop clears the text its resource set");
}

#[test]
fn the_server_name_and_slots_are_the_configs_and_readable_at_load() {
    let script = r#"
        probe(dlmp.server_name() .. " " .. dlmp.max_players())
        dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
            probe(dlmp.server_name() .. " " .. dlmp.max_players())
        end)
        "#;
    let mut h = Harness::new();
    let (_, log) = start_with_probe(&mut h, "info", script);
    let defaults = crate::config::ServerConfig::default();
    let expected = format!("{} {}", defaults.name, defaults.max_players);
    assert_eq!(
        *log.borrow(),
        [expected.as_str(), expected.as_str()],
        "a host told nothing reports the defaults"
    );

    let dir = crate::test_support::TempDir::new("server-details");
    std::fs::create_dir_all(&dir.0).expect("make the folder");
    let file = dir.0.join("server.toml");
    std::fs::write(&file, "name = \"Night Drift | DM\"\nmax_players = 24\n").expect("write the config");
    let cfg = crate::config::load(&file, &|_| Ok(None), crate::config::Overrides::default())
        .expect("loads")
        .config;
    let mut h = Harness::new();
    h.host.set_server_details(cfg.name.clone(), cfg.max_players);
    let (_, log) = start_with_probe(&mut h, "info", script);
    assert_eq!(*log.borrow(), ["Night Drift | DM 24", "Night Drift | DM 24"]);
}
