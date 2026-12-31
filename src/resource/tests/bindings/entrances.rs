//! The game's interior entrances (ADR 0141), walked into with a player's frames and watched from Lua.

use super::*;
use crate::protocol::WORLD_MARKER_ARROW;
use crate::sdk::{EntranceView, VehicleSpec};
use crate::session::Send;
use crate::test_support::{Harness, test_frame};

const SCRIPT: &str = r#"
    refuse = false
    dlmp.add_event_handler("player_use_entrance", dlmp.root, function(player, entrance, leaving)
        probe(player:id() .. " " .. entrance.id .. " " .. entrance.name .. (leaving and " out" or " in"))
        return not refuse
    end)
    dlmp.add_event_handler("player_stream_in", dlmp.root, function(player, viewer)
        if watching then probe(viewer:id() .. " sees " .. player:id()) end
    end)
    function find(name)
        for _, e in ipairs(dlmp.entrances()) do
            if e.name == name then return e end
        end
    end
"#;

struct Street {
    h: Harness,
    id: crate::resource::ResourceId,
    log: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    seq: [u32; 2],
}

impl Street {
    fn new() -> Self {
        let mut h = Harness::new();
        for n in 0..2u8 {
            connect(&mut h.session, host_addr(n + 1));
            spawn_player(&mut h.session, host_addr(n + 1), n.into());
        }
        let (id, log) = start_with_probe(&mut h, "doors", SCRIPT);
        Street {
            h,
            id,
            log,
            seq: [0; 2],
        }
    }

    fn lua(&mut self, code: &str) -> bool {
        eval(&mut self.h, self.id, code)
    }

    fn entrance(&mut self, name: &str) -> EntranceView {
        let all = self.h.session.api().entrances();
        *all.iter().find(|e| e.name == name).expect("an entrance")
    }

    /// A step of the server loop, with every packet acknowledged.
    fn step(&mut self) -> Vec<Send> {
        self.h.session.advance(Duration::from_millis(1000));
        let mut out = self.h.session.tick();
        out.extend(crate::event_dispatch::after_packet(
            &mut self.h.session,
            &mut self.h.host,
        ));
        for n in 1..=2 {
            self.h
                .session
                .handle(Inbound::ClientAck { ack: u32::MAX }, host_addr(n));
        }
        out
    }

    /// Player `n` reports that it stands at `pos`.
    fn stand(&mut self, n: u8, pos: [f32; 3]) -> Vec<Send> {
        self.h.session.advance(Duration::from_millis(1000));
        self.seq[usize::from(n)] += 1;
        let mut frame = test_frame();
        frame.pos = pos;
        let sync = Inbound::PlayerSync {
            seq: self.seq[usize::from(n)],
            frame,
        };
        let mut out = self.h.session.handle(sync, host_addr(n + 1));
        out.extend(crate::event_dispatch::after_packet(
            &mut self.h.session,
            &mut self.h.host,
        ));
        out.extend(self.step());
        out
    }

    /// The gamemode puts player `n` at `pos`, where its client reports it.
    fn put(&mut self, n: u8, pos: [f32; 3], interior: i32) -> Vec<Send> {
        self.h
            .session
            .api()
            .teleport(PlayerId(n.into()), pos, 0.0, interior)
            .expect("teleport");
        self.step();
        self.stand(n, pos)
    }

    fn interior(&mut self, n: u8) -> i32 {
        self.h
            .session
            .api()
            .player(PlayerId(n.into()))
            .expect("player")
            .interior
    }

    fn log(&self) -> Vec<String> {
        std::mem::take(&mut self.log.borrow_mut())
    }
}

fn teleport_of(sends: &[Send], n: u8) -> Option<([f32; 3], f32, i32)> {
    sends.iter().find_map(|s| match s.packet {
        Outbound::TeleportPlayer {
            pos,
            heading,
            area,
            camera_behind: true,
            ..
        } if s.to.contains(&host_addr(n + 1)) => Some((pos, heading, area)),
        _ => None,
    })
}

fn arrows(sends: &[Send], n: u8) -> Vec<[f32; 3]> {
    sends
        .iter()
        .filter(|s| s.to.contains(&host_addr(n + 1)))
        .filter_map(|s| match s.packet {
            Outbound::WorldMarker {
                active: true,
                kind: WORLD_MARKER_ARROW,
                pos,
                ..
            } => Some(pos),
            _ => None,
        })
        .collect()
}

#[test]
fn a_player_walks_in_and_out_of_an_open_entrance() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(!door.open);
    s.put(0, door.outside.pos, 0);
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_none(), "shut by default");
    s.stand(0, door.outside.pos);

    assert!(s.lua("return dlmp.set_entrances_open(true) and find('LSPD HQ').open"));
    let shown = arrows(&s.step(), 0);
    let [x, y, z] = door.pos;
    assert!(shown.is_empty() || shown.contains(&[x, y, z + 1.0]));
    let inside = door.inside;
    let sends = s.stand(0, door.pos);
    assert_eq!(
        teleport_of(&sends, 0),
        Some((inside.pos, inside.heading, inside.interior))
    );
    assert_eq!(s.interior(0), inside.interior);

    s.stand(0, inside.pos);
    let back = crate::entrances::all()[door.id as usize - 1].inside.center;
    let sends = s.stand(0, back);
    let outside = door.outside;
    assert_eq!(teleport_of(&sends, 0), Some((outside.pos, outside.heading, 0)));
    assert_eq!(s.interior(0), 0);
    let id = door.id;
    assert_eq!(s.log(), [format!("0 {id} LSPD HQ in"), format!("0 {id} LSPD HQ out")]);
}

#[test]
fn the_marker_shows_to_players_near_it_while_the_entrance_is_open() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    s.put(0, door.outside.pos, 0);
    s.put(1, [door.pos[0] + 100.0, door.pos[1], door.pos[2]], 0);
    let sends = {
        let api = &mut s.h.session.api();
        api.set_entrances_open(true, Some(&[door.id])).expect("open")
    };
    let [x, y, z] = door.pos;
    assert_eq!(arrows(&sends, 0), [[x, y, z + 1.0]]);
    assert!(arrows(&sends, 1).is_empty());
    let sends = s.h.session.api().set_entrances_open(false, None).expect("shut");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::WorldMarker { active: false, .. }))
    );
}

#[test]
fn a_player_away_from_the_marker_goes_nowhere() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(s.lua("return dlmp.set_entrances_open(true)"));
    s.put(0, door.outside.pos, 0);
    let [x, y, z] = door.pos;
    for pos in [[x, y + 2.0, z], [x, y, z + 1.5], door.outside.pos] {
        assert!(teleport_of(&s.stand(0, pos), 0).is_none());
    }
    // The same place in another interior is no door.
    s.put(0, [x + 3.0, y, z], 5);
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_none());
    assert!(s.log().is_empty());
}

#[test]
fn a_refused_player_is_asked_about_again_once_it_stepped_out() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(s.lua("refuse = true; return dlmp.set_entrances_open(true)"));
    s.put(0, door.outside.pos, 0);
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_none());
    assert!(s.lua("refuse = false; return true"));
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_none(), "still in the marker");
    assert_eq!(s.log().len(), 1);
    assert_eq!(s.interior(0), 0);
    s.stand(0, door.outside.pos);
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_some());
}

#[test]
fn a_player_refused_in_one_marker_is_asked_about_the_next_that_overlaps_it() {
    let mut s = Street::new();
    let all = s.h.session.api().entrances();
    // The wardrobe of this suite is so near its exit that the two markers overlap.
    let (suite, wardrobe) = (all[98], all[180]);
    assert_eq!((suite.name, wardrobe.name), ("Hotel Suite", "Wardrobe"));
    assert!(s.lua("refuse = true; return dlmp.set_entrances_open(true)"));
    let [x, y, z] = suite.inside.pos;
    s.put(0, [x, y - 3.0, z], suite.inside.interior);
    let exit = crate::entrances::all()[98].inside.center;
    s.stand(0, exit);
    s.stand(0, [2216.7, -1075.45, 1050.51]);
    s.stand(0, wardrobe.pos);
    s.stand(0, [2216.7, -1075.45, 1050.51]);
    assert_eq!(
        s.log(),
        ["0 99 Hotel Suite out", "0 181 Wardrobe in", "0 99 Hotel Suite out"],
        "once per visit to each"
    );
}

#[test]
fn a_player_on_a_roof_gets_down_by_an_entrance_shut_behind_it() {
    let mut s = Street::new();
    let roof = s.h.session.api().entrances()[7];
    assert_eq!((roof.interior, roof.inside.interior), (0, 0));
    let back = crate::entrances::all()[7].inside.center;
    assert!(s.lua("return dlmp.set_entrances_open(true)"));
    s.put(0, roof.outside.pos, 0);
    assert!(teleport_of(&s.stand(0, roof.pos), 0).is_some());
    assert!(s.lua("return dlmp.set_entrances_open(false)"));
    s.stand(0, roof.inside.pos);
    let down = teleport_of(&s.stand(0, back), 0);
    assert_eq!(down, Some((roof.outside.pos, roof.outside.heading, 0)));
}

#[test]
fn a_teleport_forgets_the_way_onto_a_roof() {
    let mut s = Street::new();
    let roof = s.h.session.api().entrances()[7];
    let back = crate::entrances::all()[7].inside.center;
    assert!(s.lua("return dlmp.set_entrances_open(true)"));
    s.put(0, roof.outside.pos, 0);
    assert!(teleport_of(&s.stand(0, roof.pos), 0).is_some());
    s.put(0, roof.inside.pos, 0);
    assert!(s.lua("return dlmp.set_entrances_open(false)"));
    assert!(teleport_of(&s.stand(0, back), 0).is_none());
}

#[test]
fn a_player_put_into_a_marker_has_to_step_out_first() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(s.lua("return dlmp.set_entrances_open(true)"));
    let sends = s.put(0, door.pos, 0);
    assert!(teleport_of(&sends, 0).is_none() && s.log().is_empty());
    s.stand(0, door.outside.pos);
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_some());
}

#[test]
fn only_a_player_on_foot_and_in_control_goes_through() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(s.lua("return dlmp.set_entrances_open(true)"));
    s.put(0, door.outside.pos, 0);
    s.h.session.api().set_frozen(PlayerId(0), true).expect("frozen");
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_none());
    s.h.session.api().set_frozen(PlayerId(0), false).expect("released");
    s.stand(0, door.outside.pos);

    let (car, _) =
        s.h.session
            .api()
            .add_vehicle(VehicleSpec {
                model: 411,
                pos: door.pos,
                heading: 0.0,
                colors: [0, 0],
                clockwise: true,
                variant: None,
                dirt: None,
                damage_proof: false,
            })
            .expect("vehicle");
    s.h.session
        .api()
        .put_player_in_vehicle(PlayerId(0), car, 0)
        .expect("driver");
    s.step();
    assert_eq!(s.interior(0), 0);
    assert!(s.log().is_empty());
}

#[test]
fn a_handler_that_moves_the_player_away_keeps_it_there() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(s.lua(
        r#"
        dlmp.add_event_handler("player_use_entrance", dlmp.root, function(player)
            player:teleport({ x = 0, y = 0, z = 5 })
        end)
        return dlmp.set_entrances_open(true)
        "#
    ));
    s.put(0, door.outside.pos, 0);
    s.stand(0, door.pos);
    assert_eq!(s.interior(0), 0);
}

#[test]
fn entrances_open_by_id_and_an_unknown_id_changes_nothing() {
    let mut s = Street::new();
    assert!(s.lua(
        r#"
        local all = dlmp.entrances()
        assert(#all == 192 and all[7].id == 7)
        local shop = find("24-7")
        assert(shop.interior == 0 and shop.inside.interior > 0 and shop.inside.x and shop.outside.heading)
        local ok, err = dlmp.set_entrances_open(true, { shop.id, 193 })
        assert(ok == nil and err == "no entrance with id 193")
        assert(not dlmp.set_entrances_open(true, { 0 }))
        assert(not find("24-7").open)
        assert(dlmp.set_entrances_open(true, { shop.id }))
        local open = 0
        for _, e in ipairs(dlmp.entrances()) do open = open + (e.open and 1 or 0) end
        return open == 1 and find("24-7").open
        "#
    ));
}

#[test]
fn another_player_sees_who_went_in_only_from_inside() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(s.lua("watching = true; return dlmp.set_entrances_open(true)"));
    s.put(1, door.outside.pos, 0);
    s.put(0, door.outside.pos, 0);
    let sends = s.stand(0, door.pos);
    let left = |sends: &[Send]| {
        sends
            .iter()
            .any(|s| s.to.contains(&host_addr(2)) && matches!(s.packet, Outbound::PlayerStreamOut { .. }))
    };
    assert!(left(&sends), "the one on the street loses sight of it");
    s.log();
    s.stand(1, door.pos);
    assert!(s.log().contains(&"1 sees 0".to_string()), "and sees it again inside");
}

#[test]
fn an_entrance_shut_and_opened_again_does_not_ask_who_never_stepped_out() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(s.lua("refuse = true; return dlmp.set_entrances_open(true)"));
    s.put(0, door.outside.pos, 0);
    s.stand(0, door.pos);
    assert_eq!(s.log().len(), 1);
    assert!(s.lua("refuse = false; return dlmp.set_entrances_open(false)"));
    s.stand(0, door.pos);
    assert!(s.lua("return dlmp.set_entrances_open(true)"));
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_none() && s.log().is_empty());
    s.stand(0, door.outside.pos);
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_some());
}

#[test]
fn an_entrance_opened_under_a_player_put_there_waits_for_it_to_step_out() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    s.put(0, door.pos, 0);
    assert!(s.lua("return dlmp.set_entrances_open(true)"));
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_none() && s.log().is_empty());
}

#[test]
fn a_handler_that_puts_the_player_back_into_the_marker_keeps_it_there() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(s.lua(
        r#"dlmp.add_event_handler("player_use_entrance", dlmp.root, function(player, entrance)
            assert(player:teleport({ x = entrance.x, y = entrance.y, z = entrance.z, heading = 0, interior = 0 }))
        end)
        return dlmp.set_entrances_open(true)"#
    ));
    s.put(0, door.outside.pos, 0);
    s.stand(0, door.pos);
    assert_eq!((s.log().len(), s.interior(0)), (1, 0));
}

#[test]
fn an_entrance_that_leads_out_of_the_world_bounds_asks_nobody() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(s.lua("return dlmp.set_entrances_open(true)"));
    s.put(0, door.outside.pos, 0);
    let around = |d: f32| [door.pos[0] + d, door.pos[1] + d];
    s.h.session
        .api()
        .set_world_bounds(PlayerId(0), Some((around(-100.0), around(100.0))))
        .expect("bounds");
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_none() && s.log().is_empty());
    s.h.session
        .api()
        .set_world_bounds(PlayerId(0), None)
        .expect("no bounds");
    assert!(teleport_of(&s.stand(0, door.pos), 0).is_some());
}

#[test]
fn a_request_an_earlier_handler_made_void_is_not_asked_about() {
    let mut s = Street::new();
    let door = s.entrance("LSPD HQ");
    assert!(s.lua(
        r#"dlmp.add_event_handler("player_use_entrance", dlmp.root, function() dlmp.set_entrances_open(false) end)
        return dlmp.set_entrances_open(true)"#
    ));
    for n in 0..2 {
        s.put(n, door.outside.pos, 0);
    }
    // Both walk in before the events of either are delivered.
    s.h.session.advance(Duration::from_millis(1000));
    for n in 0..2u8 {
        s.seq[usize::from(n)] += 1;
        let mut frame = test_frame();
        frame.pos = door.pos;
        let seq = s.seq[usize::from(n)];
        s.h.session.handle(Inbound::PlayerSync { seq, frame }, host_addr(n + 1));
    }
    s.step();
    assert_eq!(s.log().len(), 1, "the door is shut for the second");
}
