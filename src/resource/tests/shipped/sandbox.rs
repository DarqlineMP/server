//! The shipped sandbox: the commands that try the SDK by hand.

use super::{reply_text, run_command, run_event, spawned_id, world_with};
use crate::event::PlayerDeath;
use crate::event::{ViewActionEvent, ViewClosed};
use crate::protocol::{
    Outbound, SPECIAL_ACTION_CARRY, SPECIAL_ACTION_DANCE4, SPECIAL_ACTION_HANDS_UP, SPECIAL_ACTION_JETPACK,
    SPECIAL_ACTION_NONE, SPECIAL_ACTION_PHONE, VIEW_FLAG_HUD, VIEW_FLAG_VIEW_LAYER,
};
use crate::sdk::{ActorAimTarget, ActorId, PlayerId, SpecialAction, VehicleId, ViewCloseReason, ViewId};
use crate::session::{Send, Session};
use crate::test_support::{Harness, connect};

// The sandbox's surface: every module's handlers and commands.
const SANDBOX_EVENT_HANDLERS: usize = 75;
const SANDBOX_COMMANDS: usize = 195;

#[test]
fn rmb_removes_buildings_around_the_caller_and_off_brings_them_back() {
    let (mut h, _token) = world_with("sandbox");
    let removals = |sends: &[Send], active: bool| {
        sends
            .iter()
            .filter(|s| matches!(s.packet, Outbound::BuildingRemoval { active: a, .. } if a == active))
            .count()
    };
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "rmb 17697 30"));
    assert_eq!(removals(&sends, true), 1);
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "rmb any 50"));
    assert_eq!(removals(&sends, true), 1);
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "rmb any 300"));
    assert_eq!(removals(&sends, true), 0, "past the limit of every model");
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "rmb off"));
    assert_eq!(removals(&sends, false), 2);
}

#[test]
fn sea_sets_the_sea_of_the_callers_world_and_reset_gives_it_back() {
    let (mut h, _token) = world_with("sandbox");
    let levels = |sends: &[Send]| {
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::WaterLevel { sea, .. } => Some(sea),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "sea 15"));
    assert_eq!(levels(&sends), vec![Some(15.0)]);
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "sea -20"));
    assert_eq!(levels(&sends), vec![Some(-20.0)], "replaces the caller's level");
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "sea 1000"));
    assert!(levels(&sends).is_empty(), "out of range");
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "sea reset"));
    assert_eq!(levels(&sends), vec![None]);
}

#[test]
fn worldgravity_sets_the_gravity_of_the_callers_world_and_reset_gives_it_back() {
    let (mut h, _token) = world_with("sandbox");
    let gravities = |sends: &[Send]| {
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::WorldGravity { gravity, .. } => Some(gravity),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "worldgravity 0.002"));
    assert_eq!(gravities(&sends), vec![0.002]);
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "worldgravity -0.001"));
    assert_eq!(gravities(&sends), vec![-0.001], "replaces the caller's gravity");
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "worldgravity 1"));
    assert!(gravities(&sends).is_empty(), "out of range");
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "worldgravity reset"));
    assert_eq!(gravities(&sends), vec![crate::protocol::DEFAULT_GRAVITY]);
}

#[test]
fn vgravity_gives_the_callers_vehicle_a_vector_keeps_it_to_the_ground_and_resets_it() {
    let (mut h, _token) = world_with("sandbox");
    let mut run = |line: &str| {
        let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), line));
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::VehicleGravity { gravity, .. } => Some(gravity),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    run("veh 411");
    assert_eq!(run("vgravity 0 0.008 0"), vec![Some([0.0, 0.008, 0.0])]);
    assert!(run("vgravity 0 1 0").is_empty(), "too strong");
    assert!(run("vgravity 0 0.008").is_empty(), "not a vector");
    let stuck = run("vgravity stick");
    let [Some([x, y, z])] = stuck[..] else {
        panic!("one vector: {stuck:?}");
    };
    assert!(
        x.abs() < 1e-6 && y.abs() < 1e-6 && (z + 0.008).abs() < 1e-6,
        "level: down"
    );
    assert_eq!(run("vgravity reset"), vec![None]);
}

#[test]
fn worldprops_sets_the_properties_of_the_callers_world_and_reset_gives_them_back() {
    use crate::protocol::{WORLD_PROPERTIES, WORLD_PROPERTY_FLYING_CARS, WORLD_PROPERTY_HIGH_JUMP};
    let (mut h, _token) = world_with("sandbox");
    let mut run = |line: &str| {
        let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), line));
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::WorldProperties { properties, .. } => Some(properties),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        run("worldprops flying_cars high_jump"),
        vec![WORLD_PROPERTY_FLYING_CARS | WORLD_PROPERTY_HIGH_JUMP]
    );
    assert_eq!(run("worldprops all"), vec![WORLD_PROPERTIES]);
    assert!(run("worldprops nothing").is_empty(), "no such property");
    assert_eq!(run("worldprops reset"), vec![0]);
}

#[test]
fn worldceilings_sets_the_ceilings_of_the_callers_world_and_reset_gives_them_back() {
    let (mut h, _token) = world_with("sandbox");
    let mut run = |line: &str| {
        let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), line));
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::WorldCeilings { ceilings, .. } => Some((ceilings.jetpack, ceilings.aircraft)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run("worldceilings 300"), vec![(None, Some(300.0))]);
    assert_eq!(run("worldceilings - 40"), vec![(Some(40.0), None)]);
    assert!(run("worldceilings high").is_empty(), "no number");
    assert!(run("worldceilings").is_empty(), "no value");
    assert_eq!(run("worldceilings reset"), vec![(None, None)]);
}

#[test]
fn gamespeed_sets_the_speed_of_the_callers_world_and_reset_gives_it_back() {
    let (mut h, _token) = world_with("sandbox");
    let mut run = |line: &str| {
        let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), line));
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::WorldGameSpeed { speed, .. } => Some(speed),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run("gamespeed 0.5"), vec![0.5]);
    assert_eq!(run("gamespeed 2"), vec![2.0]);
    assert!(run("gamespeed fast").is_empty(), "no number");
    assert!(run("gamespeed 10").is_empty(), "out of range");
    assert_eq!(run("gamespeed reset"), vec![1.0]);
}

#[test]
fn trafficlights_set_stop_and_give_back_the_traffic_lights_of_the_callers_world() {
    use crate::protocol::{PedestrianLight, TrafficLight, TrafficLights};
    let (mut h, _token) = world_with("sandbox");
    let mut run = |line: &str| {
        let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), line));
        sends
            .iter()
            .filter_map(|s| match s.packet {
                Outbound::TrafficLights { lights, .. } => Some(lights),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let fixed = |north_south, east_west, pedestrians| {
        vec![TrafficLights::Fixed {
            north_south,
            east_west,
            pedestrians,
        }]
    };
    assert_eq!(
        run("trafficlights red blinking_yellow"),
        fixed(TrafficLight::Red, TrafficLight::BlinkingYellow, PedestrianLight::Off)
    );
    assert_eq!(run("trafficlights run"), vec![TrafficLights::Cycle]);
    assert_eq!(
        run("trafficlights stop"),
        fixed(TrafficLight::Green, TrafficLight::Red, PedestrianLight::Stop)
    );
    assert!(run("trafficlights purple red").is_empty(), "no such light");
    assert!(run("trafficlights red").is_empty(), "one way only");
    assert!(run("trafficlights").is_empty(), "a question");
    assert_eq!(run("trafficlights reset"), vec![TrafficLights::Cycle]);
}

#[test]
fn the_demo_capture_point_falls_to_a_player_standing_in_it_alone() {
    let (mut h, _token) = world_with("sandbox");
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "capture"));
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::GangZone { active: true, .. }))
    );
    let entered = crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert!(
        entered
            .iter()
            .any(|s| matches!(s.packet, Outbound::ServerMessage { .. })),
        "the caller stands in it"
    );

    let start = h.session.now();
    let captured = (1..=6).any(|i| {
        let now = start + std::time::Duration::from_millis(1100 * i);
        h.session.set_now(now);
        crate::event_dispatch::after_timers(&mut h.session, &mut h.host)
            .iter()
            .any(|s| matches!(s.packet, Outbound::GangZone { color: 0x40FF80, .. }))
    });
    assert!(captured, "the zone turns the captured color");

    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "capture off"));
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::GangZone { active: false, .. }))
    );
}

#[test]
fn demo_theme_presets_do_not_stack_and_nochat_restores_what_it_hid() {
    use crate::protocol::{UI_WIDGET_CORNER_LABEL, UiTheme};
    use std::time::Duration;
    let (mut h, _token) = world_with("sandbox");
    let command = |h: &mut Harness, text: &str| {
        assert!(run_command(h, 0, text).0, "{text} is consumed");
    };

    command(&mut h, "theme sunset");
    command(&mut h, "theme drift");
    let drift = h.session.api().ui_theme();
    assert_eq!((drift.glow, drift.opacity), (1.0, 0.7), "nothing left over from sunset");
    command(&mut h, "theme sunset");
    let sunset = h.session.api().ui_theme();
    assert_eq!(
        (sunset.glow, sunset.opacity),
        (0.8, 0.72),
        "nothing left over from drift"
    );

    // nochat gives back only what was shown before it.
    h.session
        .api()
        .set_ui_theme(UiTheme {
            widgets: sunset.widgets & !UI_WIDGET_CORNER_LABEL,
            ..sunset
        })
        .expect("valid theme");
    let before = h.session.api().ui_theme().widgets;
    command(&mut h, "theme nochat");
    assert_eq!(h.session.api().ui_theme().widgets, 0);
    let later = h.session.now() + Duration::from_secs(11);
    let tick = |h: &mut Harness| {
        h.tick_timers(later);
    };
    tick(&mut h);
    assert_eq!(h.session.api().ui_theme().widgets, before);

    // A reset during nochat cancels its timer: nothing takes the theme back afterwards.
    command(&mut h, "theme nochat");
    command(&mut h, "theme reset");
    tick(&mut h);
    assert_eq!(h.session.api().ui_theme(), UiTheme::default());
}

#[test]
fn set_weapon_skill_command_broadcasts_and_reads_back() {
    // The Lua set_weapon_skill binding mutates the stored skills and
    // re-broadcasts the PlayerSkills snapshot; player:skills() reads it back.
    let (mut h, _token) = world_with("sandbox");

    let (consumed, sends) = run_command(&mut h, 0, "setskill 2 500");
    assert!(consumed, "/setskill is consumed");
    assert!(
        sends.iter().any(|s| matches!(
            &s.packet,
            Outbound::PlayerSkills { id, skills, .. } if *id == 0 && skills[2] == 500
        )),
        "the snapshot re-broadcast carries the new skill level"
    );

    let (_consumed, reply) = run_command(&mut h, 0, "skills");
    assert!(
        reply_text(&reply).as_deref().unwrap_or("").contains("2=500"),
        "the skills readback shows the stored level, got {:?}",
        reply_text(&reply)
    );
}

#[test]
fn set_weapon_skill_rejects_invalid_input_without_a_snapshot() {
    // Validation stays authoritative and emits no reliable send on failure: an
    // out-of-range level or class is refused (the demo replies with an error
    // message, but no PlayerSkills snapshot goes out).
    let (mut h, _token) = world_with("sandbox");

    let (_consumed, sends) = run_command(&mut h, 0, "setskill 2 5000");
    assert!(
        !sends.iter().any(|s| matches!(s.packet, Outbound::PlayerSkills { .. })),
        "an invalid skill value broadcasts nothing"
    );
    assert!(
        reply_text(&sends).as_deref().unwrap_or("").starts_with("error:"),
        "the demo reports the validation error"
    );

    let (_consumed, sends) = run_command(&mut h, 0, "setskill 99 500");
    assert!(
        !sends.iter().any(|s| matches!(s.packet, Outbound::PlayerSkills { .. })),
        "an invalid skill index broadcasts nothing"
    );
}

#[test]
fn veh_and_weapon_take_a_name() {
    let (mut h, _token) = world_with("sandbox");
    let (_, sends) = run_command(&mut h, 0, "veh fire_truck");
    assert!(reply_text(&sends).unwrap().ends_with("(model 407) spawned"));
    let (_, sends) = run_command(&mut h, 0, "veh monster");
    assert!(
        reply_text(&sends)
            .unwrap()
            .starts_with("veh: 'monster' matches 3 vehicle models")
    );
    run_command(&mut h, 0, "weapon m4");
    let (_, held) = run_command(&mut h, 0, "ammo 31");
    assert!(reply_text(&held).unwrap().contains("weapon 31"));
    let (_, sends) = run_command(&mut h, 0, "weapon goggles");
    assert!(reply_text(&sends).unwrap().starts_with("'goggles' matches 2 weapons"));
    // A name is one argument: a word after it is not taken for the default ammo or color, nor dropped.
    for command in [
        "weapon desert eagle 25",
        "weapon colt 45 25",
        "setammo desert eagle 25",
        "takeweapon desert eagle",
    ] {
        let (_, sends) = run_command(&mut h, 0, command);
        assert!(reply_text(&sends).unwrap().starts_with("usage: "), "{command}");
    }
    let (_, sends) = run_command(&mut h, 0, "veh baggage trailer");
    assert!(reply_text(&sends).unwrap().starts_with("usage: /veh"));
    let (_, sends) = run_command(&mut h, 0, "veh baggage_trailer_(covered)");
    assert!(reply_text(&sends).unwrap().ends_with("(model 606) spawned"));
}

#[test]
fn weapon_readback_reports_held_inventory() {
    // player:weapon(type) reads the stored slot for a held weapon and nil for
    // one the player does not carry.
    let (mut h, _token) = world_with("sandbox");
    run_command(&mut h, 0, "weapon 24");

    let (_consumed, held) = run_command(&mut h, 0, "ammo 24");
    assert!(
        reply_text(&held).as_deref().unwrap_or("").contains("weapon 24"),
        "the held sidearm reads back, got {:?}",
        reply_text(&held)
    );

    let (_consumed, empty) = run_command(&mut h, 0, "ammo 30");
    assert!(
        reply_text(&empty).as_deref().unwrap_or("").contains("not held"),
        "an unheld weapon reads back as not held, got {:?}",
        reply_text(&empty)
    );
}

#[test]
fn demo_pinfo_reports_the_frame_readers() {
    let (mut h, _token) = world_with("sandbox");
    let (consumed, sends) = run_command(&mut h, 0, "pinfo");
    assert!(consumed);
    let reply = reply_text(&sends).expect("a reply");
    assert!(reply.starts_with("on_foot, ping nil, speed 0.0"), "{reply}");
    assert!(reply.ends_with("target none"), "{reply}");
}

#[test]
fn command_where_is_consumed_and_unknown_is_not() {
    let (mut h, _token) = world_with("sandbox");

    let (consumed, sends) = run_command(&mut h, 0, "where");
    assert!(consumed, "/where is consumed");
    assert_eq!(sends.len(), 1, "/where replies to the sender");
    assert!(matches!(sends[0].packet, Outbound::ServerMessage { .. }));

    let (consumed, sends) = run_command(&mut h, 0, "frobnicate now");
    assert!(
        !consumed,
        "an unknown command is not consumed (event_dispatch sends the notice)"
    );
    assert!(sends.is_empty());

    let (consumed, sends) = run_command(&mut h, 0, "");
    assert!(consumed, "a bare line is a consumed no-op");
    assert!(sends.is_empty());
}

#[test]
fn trailer_commands_hitch_and_unhitch_and_the_events_tell_the_player() {
    let (mut h, _token) = world_with("sandbox");
    let reply = |sends: Vec<Send>| reply_text(&sends).unwrap_or_default();

    assert_eq!(reply(run_command(&mut h, 0, "unhitch").1), "not in a vehicle");
    assert!(reply(run_command(&mut h, 0, "hitch").1).starts_with("no trailer"));

    let truck = spawned_id(&run_command(&mut h, 0, "veh 403").1);
    h.session
        .api()
        .put_player_in_vehicle(PlayerId(0), VehicleId(truck), 0)
        .expect("seat the driver");
    assert_eq!(reply(run_command(&mut h, 0, "unhitch").1), "your vehicle tows nothing");

    let (_, sends) = run_command(&mut h, 0, "trailer");
    assert!(reply_text(&sends).unwrap().ends_with("(model 435) spawned"));
    let trailer = spawned_id(&sends);
    let (_, sends) = run_command(&mut h, 0, "hitch");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::VehicleTrailer { place: true, .. })),
        "/hitch puts the trailer at the tow bar"
    );
    assert_eq!(
        h.session.api().vehicle(VehicleId(trailer)).unwrap().tractor,
        Some(VehicleId(truck))
    );
    run_command(&mut h, 0, "unhitch");
    assert_eq!(h.session.api().vehicle(VehicleId(trailer)).unwrap().tractor, None);

    let attach = crate::sdk::TrailerHitchRequest {
        trailer: VehicleId(trailer),
        tractor: VehicleId(truck),
        player: PlayerId(0),
        trailer_epoch: 0,
        tractor_epoch: 0,
    };
    let sends = run_event(&mut h, |h| {
        h.dispatch_trailer_attach(&attach);
    });
    assert_eq!(
        reply(sends),
        format!("vehicle {trailer} hitched to your vehicle {truck}")
    );
    let sends = run_event(&mut h, |h| {
        h.dispatch_trailer_detach(&crate::sdk::TrailerUnhitch {
            trailer: VehicleId(trailer),
            tractor: VehicleId(truck),
            player: PlayerId(0),
        })
    });
    assert_eq!(reply(sends), format!("vehicle {trailer} came off your vehicle {truck}"));
}

#[test]
fn command_basic_state_actions_against_the_sender() {
    let (mut h, _token) = world_with("sandbox");

    let (_, sends) = run_command(&mut h, 0, "sethp 50");
    assert_eq!(sends.len(), 1);
    assert!(
        matches!(sends[0].packet, Outbound::SetHealth { value, .. } if value == 50.0),
        "/sethp 50 -> an absolute SetHealth"
    );

    let (_, sends) = run_command(&mut h, 0, "weapon 24");
    assert!(
        matches!(
            sends[0].packet,
            Outbound::GiveWeapon {
                weapon_type: 24,
                ammo: 100,
                set_as_current: true,
                ..
            }
        ),
        "/weapon 24 -> a GiveWeapon with the default ammo"
    );

    // A bad argument is consumed with a usage reply, not an action.
    let (consumed, sends) = run_command(&mut h, 0, "sethp");
    assert!(consumed);
    assert!(matches!(sends[0].packet, Outbound::ServerMessage { .. }), "usage reply");

    // An out-of-range value replies with the facade error text.
    let (consumed, sends) = run_command(&mut h, 0, "sethp 999");
    assert!(consumed);
    assert!(matches!(sends[0].packet, Outbound::ServerMessage { .. }), "error reply");
}

#[test]
fn command_fightstyle_sets_the_style_and_reports_a_refusal() {
    let (mut h, _token) = world_with("sandbox");

    let (_, sends) = run_command(&mut h, 0, "fightstyle 6");
    assert!(matches!(sends[0].packet, Outbound::SetFightingStyle { style: 6, .. }));
    assert_eq!(h.session.api().player(PlayerId(0)).expect("player").fighting_style, 6);

    // A melee-weapon combo set is refused by the facade: no packet, the reason goes back to the player.
    let (_, sends) = run_command(&mut h, 0, "fightstyle 9");
    assert!(
        !sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::SetFightingStyle { .. }))
    );
    assert!(reply_text(&sends).is_some_and(|t| t.starts_with("fightstyle: ")));
    assert_eq!(h.session.api().player(PlayerId(0)).expect("player").fighting_style, 6);
}

#[test]
fn command_nametag_hides_renames_and_limits_the_callers_tag() {
    let (mut h, _token) = world_with("sandbox");

    run_command(&mut h, 0, "nametag hide");
    assert!(!h.session.api().player(PlayerId(0)).expect("player").nametag_visible);
    run_command(&mut h, 0, "nametag show");
    assert!(h.session.api().player(PlayerId(0)).expect("player").nametag_visible);
    run_command(&mut h, 0, "nametag text The Boss");
    assert_eq!(
        &h.session.api().player(PlayerId(0)).expect("player").nametag_text[..9],
        b"The Boss\0"
    );
    run_command(&mut h, 0, "nametag text off");
    assert_eq!(h.session.api().player(PlayerId(0)).expect("player").nametag_text[0], 0);
    run_command(&mut h, 0, "nametag distance 25");
    assert_eq!(
        h.session.api().player(PlayerId(0)).expect("player").nametag_distance,
        25.0
    );
    let (_, sends) = run_command(&mut h, 0, "nametag distance 9000");
    assert!(
        reply_text(&sends)
            .expect("the refusal")
            .contains("distance out of range")
    );
}

#[test]
fn command_rename_renames_the_caller_and_reports_a_refusal() {
    let (mut h, _token) = world_with("sandbox");

    let (_, sends) = run_command(&mut h, 0, "rename Renamed");
    assert_eq!(reply_text(&sends).expect("the reply"), "name: Renamed");
    let (_, sends) = run_command(&mut h, 0, "rename ab");
    assert!(reply_text(&sends).expect("the refusal").contains("invalid player name"));
    assert_eq!(
        &h.session.api().player(PlayerId(0)).expect("player").name[..8],
        b"Renamed\0"
    );
}

#[test]
fn command_bubble_refuses_nothing_to_show_and_takes_it_down() {
    let (mut h, _token) = world_with("sandbox");

    let (_, sends) = run_command(&mut h, 0, "bubble");
    assert!(reply_text(&sends).expect("the usage").contains("usage"));
    let (_, sends) = run_command(&mut h, 0, "bubble hello there");
    assert!(reply_text(&sends).is_none(), "{sends:?}");
    let (_, sends) = run_command(&mut h, 0, "bubble off");
    assert!(reply_text(&sends).is_none(), "{sends:?}");
}

#[test]
fn command_color_sets_and_clears_the_players_color() {
    let (mut h, _token) = world_with("sandbox");

    run_command(&mut h, 0, "color ff8000");
    assert_eq!(
        h.session.api().player(PlayerId(0)).expect("player").color,
        Some(0xFF8000)
    );
    let (_, sends) = run_command(&mut h, 0, "color 1ffffff");
    assert!(reply_text(&sends).expect("the refusal").contains("color out of range"));
    assert_eq!(
        h.session.api().player(PlayerId(0)).expect("player").color,
        Some(0xFF8000)
    );
    run_command(&mut h, 0, "color off");
    assert_eq!(h.session.api().player(PlayerId(0)).expect("player").color, None);
}

#[test]
fn command_freeze_takes_the_controls_away_and_the_lua_reader_sees_it() {
    let (mut h, _token) = world_with("sandbox");

    let (_, sends) = run_command(&mut h, 0, "freeze");
    assert!(matches!(sends[0].packet, Outbound::SetFrozen { frozen: true, .. }));
    assert!(h.session.api().player(PlayerId(0)).expect("player").frozen);
}

#[test]
fn command_headless_toggles_and_burn_commands_the_fire() {
    let (mut h, _token) = world_with("sandbox");

    let (_, sends) = run_command(&mut h, 0, "headless");
    assert!(matches!(sends[0].packet, Outbound::SetHeadless { headless: true, .. }));
    let (_, sends) = run_command(&mut h, 0, "headless");
    assert!(matches!(sends[0].packet, Outbound::SetHeadless { headless: false, .. }));

    let (_, sends) = run_command(&mut h, 0, "burn");
    assert!(matches!(sends[0].packet, Outbound::SetOnFire { on_fire: true, .. }));
    let (_, sends) = run_command(&mut h, 0, "burn off");
    assert!(matches!(sends[0].packet, Outbound::SetOnFire { on_fire: false, .. }));
}

#[test]
fn command_jetpack_toggles_the_special_action() {
    let (mut h, _token) = world_with("sandbox");

    let (_, sends) = run_command(&mut h, 0, "jetpack");
    assert!(matches!(
        sends[0].packet,
        Outbound::SetSpecialAction {
            action: SPECIAL_ACTION_JETPACK,
            ..
        }
    ));
    assert_eq!(
        h.session.api().player(PlayerId(0)).expect("player").special_action,
        SpecialAction::Jetpack
    );
    let (_, sends) = run_command(&mut h, 0, "jetpack");
    assert!(matches!(
        sends[0].packet,
        Outbound::SetSpecialAction {
            action: SPECIAL_ACTION_NONE,
            ..
        }
    ));
}

#[test]
fn commands_handsup_and_phone_toggle_their_special_actions() {
    let (mut h, _token) = world_with("sandbox");
    let gamemode_sees = |session: &mut Session| session.api().player(PlayerId(0)).expect("player").special_action;

    let (_, sends) = run_command(&mut h, 0, "handsup");
    assert!(matches!(
        sends[0].packet,
        Outbound::SetSpecialAction {
            action: SPECIAL_ACTION_HANDS_UP,
            ..
        }
    ));
    assert_eq!(gamemode_sees(&mut h.session), SpecialAction::HandsUp);
    // Another action replaces it; the same one again ends it.
    let (_, sends) = run_command(&mut h, 0, "phone");
    assert!(matches!(
        sends[0].packet,
        Outbound::SetSpecialAction {
            action: SPECIAL_ACTION_PHONE,
            ..
        }
    ));
    assert_eq!(gamemode_sees(&mut h.session), SpecialAction::Phone);
    run_command(&mut h, 0, "phone");
    assert_eq!(gamemode_sees(&mut h.session), SpecialAction::None);
}

#[test]
fn command_dance_toggles_a_dance_style() {
    let (mut h, _token) = world_with("sandbox");
    let gamemode_sees = |session: &mut Session| session.api().player(PlayerId(0)).expect("player").special_action;

    run_command(&mut h, 0, "dance");
    assert_eq!(gamemode_sees(&mut h.session), SpecialAction::Dance1);
    let (_, sends) = run_command(&mut h, 0, "dance 4");
    assert!(matches!(
        sends[0].packet,
        Outbound::SetSpecialAction {
            action: SPECIAL_ACTION_DANCE4,
            ..
        }
    ));
    assert_eq!(gamemode_sees(&mut h.session), SpecialAction::Dance4);
    // An unknown style changes nothing; the same style again ends the dance.
    let (_, sends) = run_command(&mut h, 0, "dance 5");
    assert!(
        !sends
            .iter()
            .any(|sd| matches!(sd.packet, Outbound::SetSpecialAction { .. }))
    );
    assert_eq!(gamemode_sees(&mut h.session), SpecialAction::Dance4);
    run_command(&mut h, 0, "dance 4");
    assert_eq!(gamemode_sees(&mut h.session), SpecialAction::None);
}

#[test]
fn command_carry_toggles_the_carry_pose() {
    let (mut h, _token) = world_with("sandbox");
    let gamemode_sees = |session: &mut Session| session.api().player(PlayerId(0)).expect("player").special_action;

    let (_, sends) = run_command(&mut h, 0, "carry");
    assert!(matches!(
        sends[0].packet,
        Outbound::SetSpecialAction {
            action: SPECIAL_ACTION_CARRY,
            ..
        }
    ));
    assert_eq!(gamemode_sees(&mut h.session), SpecialAction::Carry);
    run_command(&mut h, 0, "carry");
    assert_eq!(gamemode_sees(&mut h.session), SpecialAction::None);
}

#[test]
fn commands_of_the_items_urinate_and_cuff_toggle_their_special_actions() {
    let (mut h, _token) = world_with("sandbox");
    let gamemode_sees = |session: &mut Session| session.api().player(PlayerId(0)).expect("player").special_action;
    for (command, action) in [
        ("beer", SpecialAction::Beer),
        ("smoke", SpecialAction::Smoke),
        ("wine", SpecialAction::Wine),
        ("sprunk", SpecialAction::Sprunk),
        ("urinate", SpecialAction::Urinate),
        ("cuff", SpecialAction::Cuffed),
        ("cuff 0", SpecialAction::None),
        ("cuff P127.0.0", SpecialAction::Cuffed),
        ("cuff nobody", SpecialAction::Cuffed),
    ] {
        run_command(&mut h, 0, command);
        assert_eq!(gamemode_sees(&mut h.session), action, "/{command}");
    }
}

#[test]
fn command_skin_sets_appearance_and_defaults_variant() {
    let (mut h, _token) = world_with("sandbox");

    // /skin 9 7 -> SetSkin{9,7} then the skin's classic gait (bfori -> woman 129).
    let (_, sends) = run_command(&mut h, 0, "skin 9 7");
    assert!(
        matches!(
            sends[0].packet,
            Outbound::SetSkin {
                model: 9,
                variant: 7,
                ..
            }
        ),
        "explicit variant rides through"
    );
    assert!(
        matches!(sends[1].packet, Outbound::SetWalkingStyle { style: 129, .. }),
        "the skin's classic gait follows"
    );

    // /skin 9 -> variant defaults to 1.
    let (_, sends) = run_command(&mut h, 0, "skin 9");
    assert!(matches!(
        sends[0].packet,
        Outbound::SetSkin {
            model: 9,
            variant: 1,
            ..
        }
    ));

    // /skin 9 0 -> variant 0 is rejected by the facade: an error reply, not a SetSkin.
    let (_, sends) = run_command(&mut h, 0, "skin 9 0");
    assert!(
        matches!(sends[0].packet, Outbound::ServerMessage { .. }),
        "variant 0 -> error reply"
    );

    // Missing model -> usage reply.
    let (_, sends) = run_command(&mut h, 0, "skin");
    assert!(matches!(sends[0].packet, Outbound::ServerMessage { .. }), "usage reply");
}

#[test]
fn command_time_and_weather_against_the_sender() {
    let (mut h, _token) = world_with("sandbox");

    let (_, sends) = run_command(&mut h, 0, "time 23 30");
    assert!(
        matches!(
            sends[0].packet,
            Outbound::SetTime {
                hours: 23,
                minutes: 30,
                ..
            }
        ),
        "/time -> SetTime"
    );

    let (_, sends) = run_command(&mut h, 0, "weather 8");
    assert!(
        matches!(sends[0].packet, Outbound::SetWeather { weather: 8, .. }),
        "/weather -> SetWeather"
    );

    let (_, sends) = run_command(&mut h, 0, "weather 99");
    assert!(
        matches!(sends[0].packet, Outbound::ServerMessage { .. }),
        "out-of-range error reply"
    );

    let (_, sends) = run_command(&mut h, 0, "time 12");
    assert!(
        matches!(sends[0].packet, Outbound::ServerMessage { .. }),
        "missing arg usage reply"
    );

    let (_, sends) = run_command(&mut h, 0, "weather world 3");
    assert!(sends.is_empty(), "the sender keeps its own weather: {sends:?}");
    let (_, sends) = run_command(&mut h, 0, "weather reset");
    assert!(
        matches!(sends[0].packet, Outbound::SetWeather { weather: 3, .. }),
        "/weather reset -> the world weather"
    );
    let (_, sends) = run_command(&mut h, 0, "time reset");
    assert!(
        matches!(
            sends[0].packet,
            Outbound::SetTime {
                hours: 12,
                minutes: 0,
                ..
            }
        ),
        "/time reset -> the world clock"
    );
    for (command, reply) in [
        ("weather", "weather 3, world weather 3"),
        ("time", "time 12:00, world clock 12:00"),
    ] {
        let (_, sends) = run_command(&mut h, 0, command);
        assert_eq!(reply_text(&sends).as_deref(), Some(reply), "/{command}");
    }
}

#[test]
fn mystats_counts_shots_and_throws() {
    // The sandbox /mystats counters consume player_weapon_fire /
    // player_projectile_create (the two combat built-in events).
    let (mut h, _token) = world_with("sandbox");
    // A fresh connect resets the counters (the sandbox has a player_connect hook).
    run_event(&mut h, |h| h.dispatch_player_connect(PlayerId(0)));
    run_event(&mut h, |h| {
        h.dispatch_player_weapon_fire(&crate::sdk::PlayerWeaponFire {
            player: PlayerId(0),
            weapon: 24,
            start: [0.0; 3],
            end: [5.0, 6.0, 7.0],
            order: 1,
            hit: None,
        })
    });
    run_event(&mut h, |h| {
        h.dispatch_player_weapon_fire(&crate::sdk::PlayerWeaponFire {
            player: PlayerId(0),
            weapon: 24,
            start: [0.0; 3],
            end: [5.0, 6.0, 7.0],
            order: 1,
            hit: None,
        })
    });
    run_event(&mut h, |h| h.dispatch_player_projectile_create(PlayerId(0), 16));

    let (_, sends) = run_command(&mut h, 0, "mystats");
    let text = sends
        .iter()
        .find_map(|s| match &s.packet {
            Outbound::ServerMessage { text, .. } => {
                let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
                Some(String::from_utf8_lossy(&text[..end]).into_owned())
            }
            _ => None,
        })
        .expect("mystats replies");
    assert!(text.contains("shots fired: 2"), "counted two shots: {text}");
    assert!(text.contains("grenades thrown: 1"), "counted one throw: {text}");
}

#[test]
fn mystats_counts_kills_and_deaths_from_the_death_context() {
    let (mut h, _t0) = world_with("sandbox"); // player 0 = killer
    connect(&mut h.session, super::host_addr(2)); // player 1 = victim
    run_event(&mut h, |h| h.dispatch_player_connect(PlayerId(0)));
    run_event(&mut h, |h| h.dispatch_player_connect(PlayerId(1)));
    run_event(&mut h, |h| {
        h.dispatch_player_death(&PlayerDeath {
            player: PlayerId(1),
            killer: Some(PlayerId(0)),
            actor: None,
            world_weapon: None,
            weapon: 24,
            body_part: 3,
        })
    });

    let contains = |sends: &[Send], needle: &str| {
        sends.iter().any(|s| match &s.packet {
            Outbound::ServerMessage { text, .. } => String::from_utf8_lossy(&text[..]).contains(needle),
            _ => false,
        })
    };
    let (_, killer_stats) = run_command(&mut h, 0, "mystats");
    assert!(contains(&killer_stats, "kills: 1"), "killer has one kill");
    let (_, victim_stats) = run_command(&mut h, 1, "mystats");
    assert!(contains(&victim_stats, "deaths: 1"), "victim has one death");
}

#[test]
fn altmenu_gives_left_alt_to_the_menu_and_reset_gives_it_back_to_the_hud_stats() {
    let (mut h, _token) = world_with("sandbox");
    let show_hud_key = |sends: &[Send]| {
        sends.iter().find_map(|s| match s.packet {
            Outbound::PlatformKeys { keys, .. } => Some(keys[crate::sdk::PlatformAction::ShowHud as usize]),
            _ => None,
        })
    };
    let declared = |sends: &[Send]| {
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ActionDeclare { default_key: 0xA4, .. }))
    };
    let opens_menu = |h: &mut Harness| {
        let (_, sends) = h.run_in_dispatch(|h| {
            h.dispatch_player_action(&crate::sdk::PlayerActionInput {
                player: PlayerId(0),
                name: "sandbox_interact".to_string(),
                pressed: true,
                from_client: true,
            });
        });
        sends.iter().any(|s| matches!(s.packet, Outbound::MenuShow { .. }))
    };
    for (argument, key) in [("off", 0), ("J", b'J')] {
        let (_, sends) = run_command(&mut h, 0, &format!("altmenu {argument}"));
        assert_eq!(show_hud_key(&sends), Some(key));
        assert!(declared(&sends), "{argument}");
        let (_, sends) = run_command(&mut h, 0, "platformkey show_hud reset");
        assert_eq!(show_hud_key(&sends), None, "the menu still has the key");
        let (_, sends) = run_command(&mut h, 0, "altmenu reset");
        assert_eq!(show_hud_key(&sends), Some(0xA4));
        assert!(sends.iter().any(|s| matches!(s.packet, Outbound::ActionRemove { .. })));
    }

    run_command(&mut h, 0, "altmenu off");
    let (_, sends) = run_command(&mut h, 0, "altmenu T");
    assert_eq!(show_hud_key(&sends), None, "a refused key changes nothing");
    let (_, sends) = run_command(&mut h, 0, "altmenu J");
    assert_eq!(show_hud_key(&sends), Some(b'J'));
    assert!(!declared(&sends), "the menu keeps its key");
    assert!(opens_menu(&mut h));
    run_command(&mut h, 0, "altmenu reset");
    assert!(!opens_menu(&mut h), "another resource's action of that name");

    for index in 0..64 {
        // Whatever fits: the sandbox declares some of its own.
        let _ = h.session.api().register_action(&format!("filler_{index}"), "", None);
    }
    for (set, tried, kept) in [("reset", "off", 0xA4), ("J", "off", b'J'), ("off", "J", 0)] {
        run_command(&mut h, 0, &format!("platformkey show_hud {set}"));
        let (_, sends) = run_command(&mut h, 0, &format!("altmenu {tried}"));
        assert!(!declared(&sends), "no room for the action");
        let last = sends.iter().rev().find_map(|s| show_hud_key(std::slice::from_ref(s)));
        assert_eq!(last, Some(kept), "the HUD stats have the key back they had");
    }
}

#[test]
fn reloading_the_sandbox_leaves_no_leaked_handlers_timers_or_vehicles() {
    let (mut h, _token) = world_with("sandbox");
    let before = h.host.resource_id("sandbox").expect("sandbox running");
    assert_eq!(h.host.event_handler_count(before), SANDBOX_EVENT_HANDLERS);
    assert_eq!(h.host.command_handler_count(before), SANDBOX_COMMANDS);
    assert_eq!(h.host.timer_count(before), 1, "the one of the open dialog tables");
    run_command(&mut h, 0, "veh 411");
    assert_eq!(h.host.owned_vehicle_count(before), 1);

    let after = {
        h.run_in_dispatch(|h| h.reload_resource(before))
            .0
            .expect("sandbox reloads")
    };
    assert_ne!(before.0, after.0, "reload mints a fresh resource id");
    assert_eq!(h.host.event_handler_count(before), 0);
    assert_eq!(h.host.command_handler_count(before), 0);
    assert_eq!(h.host.timer_count(before), 0);
    assert_eq!(
        h.host.owned_vehicle_count(before),
        0,
        "the /veh vehicle goes with the old generation"
    );
    assert_eq!(h.host.event_handler_count(after), SANDBOX_EVENT_HANDLERS);
    assert_eq!(h.host.command_handler_count(after), SANDBOX_COMMANDS);
}

#[test]
fn the_raid_puts_seated_drivers_and_officers_aiming_at_the_caller() {
    let (mut h, _token) = world_with("sandbox");
    let id = h.host.resource_id("sandbox").expect("sandbox running");
    let (_, sends) = run_command(&mut h, 0, "raid");
    assert_eq!(reply_text(&sends).as_deref(), Some("raid: roadblock ahead"));
    assert_eq!(h.host.owned_vehicle_count(id), 2);
    {
        let api = h.session.api();
        for driver in [ActorId(1), ActorId(2)] {
            assert_eq!(api.actor_vehicle(driver).flatten().map(|(_, seat)| seat), Some(0));
        }
        for officer in (3..=6).map(ActorId) {
            assert_ne!(api.actor_weapon(officer), Some(0));
            assert_eq!(api.actor_aim(officer), Some(Some(ActorAimTarget::Player(PlayerId(0)))));
        }
    }
    run_command(&mut h, 0, "raid clear");
    assert_eq!(h.host.owned_vehicle_count(id), 0);
    assert_eq!(h.session.api().actor(ActorId(1)), None);
}

#[test]
fn hudmenu_gives_the_hud_page_the_input_and_its_actions_change_the_counter() {
    let (mut h, _token) = world_with("sandbox");
    let menu = |sends: &[Send]| {
        sends
            .iter()
            .filter_map(|s| match &s.packet {
                Outbound::ViewData {
                    revision, data, len, ..
                } => Some((
                    *revision,
                    String::from_utf8_lossy(&data[..usize::from(*len)]).into_owned(),
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "hudmenu"));
    let view = sends
        .iter()
        .find_map(|s| match s.packet {
            Outbound::ViewOpen {
                view_id,
                flags: VIEW_FLAG_HUD,
                ..
            } => Some(ViewId(view_id)),
            _ => None,
        })
        .expect("a focus of the HUD page");
    assert_eq!(menu(&sends), vec![(1, r#"{"count":0}"#.to_string())]);
    let act = |h: &mut Harness, action: &str| {
        let event = ViewActionEvent {
            player: PlayerId(0),
            view,
            action: action.into(),
            args: vec![],
            revision: 1,
        };
        h.run_in_dispatch(|h| h.dispatch_view_action(&event)).1
    };
    assert_eq!(menu(&act(&mut h, "add")), vec![(2, r#"{"count":1}"#.to_string())]);
    let sends = act(&mut h, "close");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ViewClose { view_id, .. } if view_id == view.0))
    );
}

#[test]
fn hudmenu_top_draws_the_hud_page_where_a_view_is() {
    let (mut h, _token) = world_with("sandbox");
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "hudmenu top"));
    assert!(sends.iter().any(|s| matches!(
        s.packet,
        Outbound::ViewOpen { flags, .. } if flags == VIEW_FLAG_HUD | VIEW_FLAG_VIEW_LAYER
    )));
}

#[test]
fn hudmenu_over_an_open_menu_keeps_the_new_menu_when_the_old_one_hears_replaced() {
    let (mut h, _token) = world_with("sandbox");
    let focus = |sends: &[Send]| {
        sends
            .iter()
            .find_map(|s| match s.packet {
                Outbound::ViewOpen {
                    view_id,
                    flags: VIEW_FLAG_HUD,
                    ..
                } => Some(ViewId(view_id)),
                _ => None,
            })
            .expect("a focus of the HUD page")
    };
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "hudmenu"));
    let old = focus(&sends);
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "hudmenu"));
    let new = focus(&sends);
    // The old menu hears of its replacement after the new one opened.
    h.run_in_dispatch(|h| {
        h.dispatch_view_closed(&ViewClosed {
            player: PlayerId(0),
            view: old,
            reason: ViewCloseReason::Replaced,
        })
    });
    let event = ViewActionEvent {
        player: PlayerId(0),
        view: new,
        action: "add".into(),
        args: vec![],
        revision: 1,
    };
    let (_, sends) = h.run_in_dispatch(|h| h.dispatch_view_action(&event));
    assert!(sends.iter().any(|s| matches!(
        &s.packet,
        Outbound::ViewData { view_id, revision: 2, data, len, .. }
            if *view_id == new.0 && &data[..usize::from(*len)] == br#"{"count":1}"#
    )));
}
