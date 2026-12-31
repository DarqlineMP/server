//! The mod shops and Pay'n'Sprays (ADR 0140), driven through a driver's packets and watched from Lua.

use super::*;
use crate::protocol::{
    MENU_INPUT_BACK, MENU_INPUT_HOVER, MENU_INPUT_SELECT, MENU_NO_ITEM, VEHICLE_TRANSFORM_FROZEN,
    VEHICLE_TRANSFORM_INTERIOR,
};
use crate::sdk::{VehicleId, VehicleSpec, WorldScope};
use crate::session::Send;
use crate::test_support::{Harness, test_frame};

const TRANSFENDER: [f32; 3] = [1042.0, -1020.0, 31.8];
const WHEEL_ARCH_ANGELS: [f32; 3] = [-2723.8, 217.8, 4.2];
/// The middle of garage 8, a Pay'n'Spray along x.
const SPRAY: [f32; 3] = [2064.0, -1831.4, 13.3];

const PREMIER: u16 = 426;
const ELEGY: u16 = 562;
const NITRO_X2: u16 = 1009;
const ALPHA_SPOILER: u16 = 1003;

const SCRIPT: &str = r#"
    refuse = {}
    local function watch(event, line)
        dlmp.add_event_handler(event, dlmp.root, function(...)
            probe(event .. " " .. line(...))
            return not refuse[event]
        end)
    end
    local function player_id(player) return player and player:id() or "gone" end
    watch("mod_shop_enter", function(_, player, shop) return player_id(player) .. " " .. shop end)
    watch("mod_shop_leave", function(_, player, shop) return player_id(player) .. " " .. shop end)
    watch("vehicle_mod", function(_, player, part, price) return player_id(player) .. " " .. part .. " " .. price end)
    watch("vehicle_paintjob", function(_, player, job, price) return player_id(player) .. " " .. job .. " " .. price end)
    watch("vehicle_respray", function(_, player, c1, c2, price, shop)
        return player_id(player) .. " " .. c1 .. " " .. c2 .. " " .. price .. " " .. shop
    end)
    function shop() return dlmp.get_player(0):mod_shop() end
"#;

/// Player 0 at the wheel of a vehicle, player 1 aboard or on the street beside it.
struct Shop {
    h: Harness,
    id: crate::resource::ResourceId,
    log: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    vehicle: VehicleId,
    events: u32,
}

impl Shop {
    fn at(model: u16, pos: [f32; 3], heading: f32) -> Shop {
        let mut h = Harness::new();
        for n in 0..2u8 {
            connect(&mut h.session, host_addr(n + 1));
            spawn_player(&mut h.session, host_addr(n + 1), n.into());
        }
        let (id, log) = start_with_probe(&mut h, "shops", SCRIPT);
        let (vehicle, _) = h
            .session
            .api()
            .add_vehicle(VehicleSpec {
                model,
                pos,
                heading,
                colors: [3, 1],
                clockwise: true,
                variant: None,
                dirt: Some(9),
                damage_proof: false,
            })
            .expect("vehicle");
        for n in 0..2u8 {
            h.session
                .api()
                .teleport(PlayerId(n.into()), pos, 0.0, 0)
                .expect("teleport");
            let mut frame = test_frame();
            frame.pos = pos;
            h.session
                .handle(Inbound::PlayerSync { seq: 1, frame }, host_addr(n + 1));
        }
        h.session
            .api()
            .put_player_in_vehicle(PlayerId(0), vehicle, 0)
            .expect("driver");
        Shop {
            h,
            id,
            log,
            vehicle,
            events: 0,
        }
    }

    fn lua(&mut self, code: &str) -> bool {
        eval(&mut self.h, self.id, code)
    }

    /// Steps of the server loop for `ms`, with every packet acknowledged.
    fn run(&mut self, ms: u64) -> Vec<Send> {
        let mut out = Vec::new();
        for _ in 0..ms.div_ceil(100) {
            self.h.session.advance(Duration::from_millis(100));
            out.extend(self.h.session.tick());
            out.extend(crate::event_dispatch::after_packet(
                &mut self.h.session,
                &mut self.h.host,
            ));
            for n in 1..=2 {
                self.h
                    .session
                    .handle(Inbound::ClientAck { ack: u32::MAX }, host_addr(n));
            }
        }
        out
    }

    fn input(&mut self, action: u8, item: u16) -> Vec<Send> {
        self.events += 1;
        let input = Inbound::MenuInput {
            event_id: self.events,
            menu_id: self.h.session.menu_level_for_test(0).expect("the shop's menu").0,
            action,
            item,
        };
        let mut out = self.h.session.handle(input, host_addr(1));
        out.extend(crate::event_dispatch::after_packet(
            &mut self.h.session,
            &mut self.h.host,
        ));
        self.h
            .session
            .handle(Inbound::ClientAck { ack: u32::MAX }, host_addr(1));
        out
    }

    /// Settles on the line `name` of the level on the screen and picks it.
    fn pick(&mut self, name: &str) -> (Vec<Send>, Vec<Send>) {
        let (_, names) = self.h.session.menu_level_for_test(0).expect("the shop's menu");
        let item = names
            .iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("no {name} in {names:?}")) as u16;
        let hover = self.input(MENU_INPUT_HOVER, item);
        (hover, self.input(MENU_INPUT_SELECT, item))
    }

    fn scope(&self) -> (WorldScope, WorldScope) {
        let scope = |id| self.h.session.scope_for_test(id);
        (self.h.session.vehicle_scope_for_test(self.vehicle.0), scope(0))
    }

    fn parts(&mut self) -> Vec<u16> {
        let view = self.h.session.api().vehicle(self.vehicle).expect("vehicle");
        view.components.into_iter().filter(|&c| c != 0).collect()
    }

    fn seen(&self) -> Vec<String> {
        self.log.borrow_mut().drain(..).collect()
    }
}

// The part each `VehicleTuning` in `sends` shows on the vehicle in `slot`.
fn shown_part(sends: &[Send], slot: usize) -> Vec<u16> {
    sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::VehicleTuning { components, .. } => Some(components[slot]),
            _ => None,
        })
        .collect()
}

#[test]
fn a_vehicle_goes_into_a_shop_buys_a_part_and_comes_out_with_it() {
    let mut s = Shop::at(PREMIER, TRANSFENDER, 0.0);
    assert!(
        s.run(900)
            .iter()
            .all(|x| !matches!(x.packet, Outbound::MenuShow { .. }))
    );
    assert!(s.seen().is_empty(), "the shops are shut by default");

    assert!(s.lua("return dlmp.set_mod_shops_open(true) and dlmp.mod_shops_open() and dlmp.is_garage_open(10)"));
    s.run(400);
    assert!(s.seen().is_empty(), "it has to stand there for a moment");
    let entered = s.run(700);
    assert_eq!(s.seen(), ["mod_shop_enter 0 transfender"]);
    let moved: Vec<_> = entered
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::VehicleTransform { flags, interior, .. } if flags & VEHICLE_TRANSFORM_INTERIOR != 0 => {
                Some((x.to.clone(), flags & VEHICLE_TRANSFORM_FROZEN != 0, interior))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        moved,
        [(vec![host_addr(1)], true, 1)],
        "only those aboard are told the interior"
    );
    assert!(
        entered
            .iter()
            .any(|x| x.to.contains(&host_addr(2)) && matches!(x.packet, Outbound::VehicleSync { active: false, .. })),
        "the street sees the vehicle go"
    );
    let (vehicle, driver) = s.scope();
    assert_eq!(vehicle, driver, "the driver goes with its vehicle");
    assert_eq!((vehicle.interior, vehicle.instance), (1, s.vehicle.0));
    assert!(s.lua("return shop() == 'transfender'"));

    // The spoiler shows while its line is lit, before the server's vehicle has it.
    s.pick("Spoilers");
    let (hover, bought) = s.pick("part:1003");
    assert_eq!(shown_part(&hover, 2), [ALPHA_SPOILER]);
    assert_eq!(s.seen(), ["vehicle_mod 0 1003 250"]);
    assert_eq!(shown_part(&bought, 2).last(), Some(&ALPHA_SPOILER));
    assert_eq!(s.parts(), [ALPHA_SPOILER]);

    // The top level is back; a step out of it ends the visit.
    let left = s.input(MENU_INPUT_BACK, MENU_NO_ITEM);
    assert_eq!(s.seen(), ["mod_shop_leave 0 transfender"]);
    assert_eq!(s.scope(), (WorldScope::default(), WorldScope::default()));
    assert!(
        left.iter().any(|x| x.to.contains(&host_addr(2))
            && matches!(x.packet, Outbound::VehicleTuning { components, .. } if components[2] == ALPHA_SPOILER)),
        "the street sees the vehicle with its part"
    );
    assert!(s.lua("return shop() == nil"));
    s.run(1000);
    assert!(
        s.seen().is_empty(),
        "a vehicle still at the entrance is not asked in again"
    );
}

#[test]
fn a_refused_part_comes_off_the_vehicle_and_a_refused_visit_leaves_it_outside() {
    let mut s = Shop::at(PREMIER, TRANSFENDER, 0.0);
    assert!(s.lua("refuse.mod_shop_enter = true; return dlmp.set_mod_shops_open(true)"));
    s.run(900);
    assert_eq!(s.seen(), ["mod_shop_enter 0 transfender"], "asked once");
    assert_eq!(s.scope().0, WorldScope::default());

    let mut s = Shop::at(PREMIER, TRANSFENDER, 0.0);
    assert!(s.lua("refuse.vehicle_mod = true; refuse.vehicle_respray = true; return dlmp.set_mod_shops_open(true)"));
    s.run(700);
    s.pick("Nitro");
    let (hover, refused) = s.pick("part:1009");
    assert_eq!(shown_part(&hover, 8), [NITRO_X2]);
    assert_eq!(shown_part(&refused, 8), [0], "the copy gives the part back");
    assert!(s.parts().is_empty());
    s.input(MENU_INPUT_BACK, MENU_NO_ITEM);
    s.pick("colors");
    s.pick("primary");
    let (_, refused) = s.pick("color1:44");
    assert!(
        refused
            .iter()
            .any(|x| matches!(x.packet, Outbound::VehicleColors { colors: [3, 1], .. }))
    );
    assert_eq!(s.h.session.api().vehicle(s.vehicle).expect("vehicle").colors, [3, 1]);
}

#[test]
fn a_shop_offers_only_what_fits_and_turns_away_what_it_does_not_serve() {
    // A street racer at TransFender hears why, and no event is raised.
    let mut s = Shop::at(ELEGY, TRANSFENDER, 0.0);
    assert!(s.lua("return dlmp.set_mod_shops_open(true)"));
    let told = s.run(900);
    assert_eq!(
        told.iter()
            .filter(|x| matches!(x.packet, Outbound::ServerMessage { .. }))
            .count(),
        1
    );
    assert!(s.seen().is_empty());

    let mut s = Shop::at(ELEGY, WHEEL_ARCH_ANGELS, 0.0);
    assert!(s.lua("return dlmp.set_mod_shops_open(true, 0.5)"));
    s.run(700);
    assert_eq!(s.seen(), ["mod_shop_enter 0 wheel_arch_angels"]);
    s.pick("Spoilers");
    let (_, names) = s.h.session.menu_level_for_test(0).expect("menu");
    assert_eq!(
        names,
        ["part:1146", "part:1147"],
        "the Elegy's own spoilers, no other model's"
    );
    // An item past the list names nothing, whatever the client says.
    s.input(MENU_INPUT_SELECT, 7);
    assert!(s.seen().is_empty());
    s.input(MENU_INPUT_BACK, MENU_NO_ITEM);
    s.pick("paintjobs");
    s.pick("paintjob:1");
    assert_eq!(s.seen(), ["vehicle_paintjob 0 1 250"], "half the game's price");
    assert_eq!(s.h.session.api().vehicle(s.vehicle).expect("vehicle").paintjob, Some(1));
    // What it already has is not sold again.
    s.pick("paintjobs");
    s.pick("paintjob:1");
    assert!(s.seen().is_empty());
}

#[test]
fn a_visit_ends_with_its_driver_and_nobody_stays_inside() {
    let mut s = Shop::at(PREMIER, TRANSFENDER, 0.0);
    s.h.session
        .api()
        .put_player_in_vehicle(PlayerId(1), s.vehicle, 1)
        .expect("passenger");
    assert!(s.lua("return dlmp.set_mod_shops_open(true)"));
    s.run(700);
    assert_eq!(s.h.session.scope_for_test(1), s.scope().0, "a passenger goes along");
    // A client that gets out inside is put back on the street, and the visit of a vehicle without its driver ends.
    let vehicle_id = s.vehicle.0;
    s.h.session.handle(
        Inbound::VehicleExit {
            event_id: 1,
            vehicle_id,
        },
        host_addr(2),
    );
    s.run(100);
    assert_eq!(s.h.session.scope_for_test(1), WorldScope::default());
    assert_eq!(s.scope().0.interior, 1);
    s.h.session.handle(
        Inbound::VehicleExit {
            event_id: 1,
            vehicle_id,
        },
        host_addr(1),
    );
    s.run(100);
    assert_eq!(s.scope(), (WorldScope::default(), WorldScope::default()));
    let seen = s.seen();
    assert_eq!(seen.last().map(String::as_str), Some("mod_shop_leave 0 transfender"));

    // A respawn inside starts the vehicle where it was created, and shutting the shops empties them.
    for end in [
        "dlmp.respawn_vehicle(dlmp.vehicles()[1])",
        "dlmp.set_mod_shops_open(false)",
    ] {
        let mut s = Shop::at(PREMIER, TRANSFENDER, 0.0);
        assert!(s.lua("return dlmp.set_mod_shops_open(true)"));
        s.run(700);
        assert_eq!(s.scope().0.interior, 1);
        s.lua(&format!("return {end} ~= nil"));
        s.run(100);
        assert_eq!(s.scope(), (WorldScope::default(), WorldScope::default()), "{end}");
    }
}

#[test]
fn a_pay_n_spray_shuts_its_door_repairs_and_repaints() {
    let door = |sends: &[Send]| {
        sends
            .iter()
            .filter(|x| x.to.contains(&host_addr(1)))
            .filter_map(|x| match x.packet {
                Outbound::GarageDoors { open, .. } => Some(open & (1 << 8) != 0),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let mut s = Shop::at(PREMIER, SPRAY, 90.0);
    let vehicle = s.vehicle;
    s.h.session.api().set_vehicle_health(vehicle, 400.0).expect("health");
    assert!(s.lua("return dlmp.set_resprays_open(true) and dlmp.is_garage_open(8) and not dlmp.is_garage_open(15)"));
    let begun = s.run(700);
    let asked = s.seen();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].starts_with("vehicle_respray 0 ") && asked[0].ends_with(" 100 pay_n_spray"));
    assert_eq!(door(&begun), [false]);
    let held = s.h.session.api().vehicle(vehicle).expect("vehicle");
    assert!(held.frozen && held.health == 400.0);
    let done = s.run(4200);
    assert_eq!(door(&done), [true]);
    let v = s.h.session.api().vehicle(vehicle).expect("vehicle");
    assert_eq!((v.health, v.dirt, v.frozen), (1000.0, 0, false));
    assert_ne!(v.colors, [3, 1]);
    assert!(s.seen().is_empty(), "served once until it drives off");

    // A refusal leaves the vehicle as it is, and a police car is not even asked about.
    let mut s = Shop::at(PREMIER, SPRAY, 90.0);
    assert!(s.lua("refuse.vehicle_respray = true; return dlmp.set_resprays_open(true)"));
    s.run(5000);
    assert_eq!(s.seen().len(), 1);
    assert_eq!(s.h.session.api().vehicle(s.vehicle).expect("vehicle").colors, [3, 1]);
    let mut s = Shop::at(596, SPRAY, 90.0);
    assert!(s.lua("return dlmp.set_resprays_open(true)"));
    s.run(900);
    assert!(s.seen().is_empty());
    assert!(!s.lua("return (dlmp.set_resprays_open(true, -1)) == true"));
}

impl Shop {
    /// A step of the server loop with nothing acknowledged.
    fn step(&mut self) -> Vec<Send> {
        self.h.session.advance(Duration::from_millis(100));
        let mut out = self.h.session.tick();
        out.extend(crate::event_dispatch::after_packet(
            &mut self.h.session,
            &mut self.h.host,
        ));
        out
    }

    fn driver_exits(&mut self) {
        self.events += 1;
        let exit = Inbound::VehicleExit {
            event_id: self.events,
            vehicle_id: self.vehicle.0,
        };
        self.h.session.handle(exit, host_addr(1));
    }

    /// The driver, and player 1 if `passenger`, inside TransFender.
    fn inside(passenger: bool) -> Shop {
        let mut s = Shop::at(PREMIER, TRANSFENDER, 0.0);
        if passenger {
            s.h.session
                .api()
                .put_player_in_vehicle(PlayerId(1), s.vehicle, 1)
                .expect("passenger");
        }
        assert!(s.lua("return dlmp.set_mod_shops_open(true)"));
        s.run(700);
        assert_eq!(s.seen(), ["mod_shop_enter 0 transfender"]);
        s
    }
}

// Whether each camera sent to player `n` is its own.
fn own_cameras(sends: &[Send], n: u8) -> Vec<bool> {
    sends
        .iter()
        .filter(|s| s.to.contains(&host_addr(n + 1)))
        .filter_map(|s| match s.packet {
            Outbound::SetCamera { mode, .. } => Some(mode == 0),
            _ => None,
        })
        .collect()
}

#[test]
fn a_passenger_the_gamemode_teleports_out_gets_its_camera_back() {
    let mut s = Shop::inside(true);
    s.h.session
        .api()
        .teleport(PlayerId(1), [0.0, 0.0, 5.0], 0.0, 0)
        .expect("teleport");
    let sends = s.run(100);
    assert_eq!(own_cameras(&sends, 1), [true]);
    assert!(own_cameras(&sends, 0).is_empty(), "the driver stays in the shop");
    assert_eq!(s.scope().0.interior, 1);
}

#[test]
fn a_full_queue_delays_the_way_out_and_does_not_lose_it() {
    let mut s = Shop::inside(false);
    s.h.session.fill_reliable_tx(0, 0);
    s.driver_exits();
    let sends = s.step();
    assert_eq!(own_cameras(&sends, 0), [true], "the camera comes back whatever waits");
    assert_eq!(s.scope().0, WorldScope::default());
    assert_eq!(s.scope().1.instance, s.vehicle.0, "no room for the teleport yet");
    s.run(200);
    assert_eq!(s.scope().1, WorldScope::default());
}

#[test]
fn a_change_of_world_does_not_leave_a_player_in_the_shop() {
    let mut s = Shop::inside(false);
    s.h.session.fill_reliable_tx(0, 0);
    s.driver_exits();
    s.step();
    s.h.session.api().set_virtual_world(PlayerId(0), 5).expect("world");
    let sends = s.run(200);
    assert!(
        sends
            .iter()
            .any(|x| x.to.contains(&host_addr(1)) && matches!(x.packet, Outbound::TeleportPlayer { area: 0, .. }))
    );
    let street = WorldScope {
        virtual_world: 5,
        ..WorldScope::default()
    };
    assert_eq!(s.scope().1, street);
}

#[test]
fn a_driver_who_left_the_wheel_buys_nothing() {
    let mut s = Shop::inside(false);
    s.pick("Spoilers");
    s.driver_exits();
    s.input(MENU_INPUT_SELECT, 0);
    assert_eq!(s.seen(), ["mod_shop_leave 0 transfender"], "no purchase to charge for");
}

#[test]
fn an_open_menu_keeps_its_prices() {
    let mut s = Shop::inside(false);
    s.pick("Spoilers");
    assert!(s.lua("return dlmp.set_mod_shops_open(true, 4)"));
    s.pick("part:1003");
    assert_eq!(s.seen(), ["vehicle_mod 0 1003 250"]);
    // The menu shown after the purchase has the new ones.
    s.pick("Nitro");
    s.pick("part:1009");
    let (_, base) = crate::shops::part(NITRO_X2).expect("part");
    assert_eq!(s.seen(), [format!("vehicle_mod 0 1009 {}", base * 4)]);
}

#[test]
fn a_menu_of_the_gamemode_opened_by_a_purchase_ends_the_visit() {
    let mut s = Shop::inside(false);
    assert!(s.lua(
        r#"dlmp.add_event_handler("vehicle_mod", dlmp.root, function(_, player)
            assert(dlmp.show_menu(player, { title = "Receipt", items = { { name = "ok", label = "OK" } } }))
        end)
        return true"#
    ));
    s.pick("Spoilers");
    s.pick("part:1003");
    assert_eq!(s.seen(), ["vehicle_mod 0 1003 250", "mod_shop_leave 0 transfender"]);
    assert_eq!(s.parts(), [ALPHA_SPOILER]);
    assert_eq!(s.scope().0, WorldScope::default());
    let (_, names) = s.h.session.menu_level_for_test(0).expect("the gamemode's menu");
    assert_eq!(names.len(), 1);
}

#[test]
fn a_look_is_shown_to_nobody_outside() {
    let mut s = Shop::inside(false);
    s.pick("Spoilers");
    // The hide of the vehicle still waits for room in the queue of the player on the street.
    s.h.session.fill_reliable_tx(1, 0);
    s.h.session.keep_vehicle_streamed(1, s.vehicle.0);
    let hover = s.input(MENU_INPUT_HOVER, 0);
    let to: Vec<_> = hover
        .iter()
        .filter(|x| matches!(x.packet, Outbound::VehicleTuning { .. }))
        .map(|x| x.to.clone())
        .collect();
    assert_eq!(to, [vec![host_addr(1)]]);
}

#[test]
fn a_new_player_in_the_drivers_slot_is_not_taken_for_the_driver() {
    let mut s = Shop::inside(false);
    s.h.session.api().kick(PlayerId(0), "bye").expect("kick");
    crate::event_dispatch::after_packet(&mut s.h.session, &mut s.h.host);
    let peer = connect(&mut s.h.session, host_addr(3));
    assert_eq!(peer.id, PlayerId(0), "the slot is taken again");
    s.run(100);
    assert_eq!(s.seen(), ["mod_shop_leave gone transfender"]);
}

#[test]
fn a_pay_n_spray_asks_about_one_vehicle_at_a_time() {
    let mut s = Shop::at(PREMIER, SPRAY, 90.0);
    let elsewhere = WorldScope {
        virtual_world: 5,
        ..WorldScope::default()
    };
    let (other, _) =
        s.h.session
            .api()
            .add_vehicle_scoped(
                VehicleSpec {
                    model: PREMIER,
                    pos: SPRAY,
                    heading: 90.0,
                    colors: [3, 1],
                    clockwise: true,
                    variant: None,
                    dirt: None,
                    damage_proof: false,
                },
                elsewhere,
            )
            .expect("vehicle");
    let mut api = s.h.session.api();
    api.set_virtual_world(PlayerId(1), 5).expect("world");
    api.put_player_in_vehicle(PlayerId(1), other, 0).expect("driver");
    assert!(s.lua("return dlmp.set_resprays_open(true)"));
    s.run(700);
    assert_eq!(s.seen().len(), 1, "the garage is taken");
    s.run(5200);
    assert_eq!(s.seen().len(), 1, "the other one's turn");
}

#[test]
fn a_vehicle_respawned_in_a_pay_n_spray_is_let_go() {
    let mut s = Shop::at(PREMIER, SPRAY, 90.0);
    assert!(s.lua("return dlmp.set_resprays_open(true)"));
    s.run(700);
    let vehicle = s.vehicle;
    assert!(s.h.session.api().vehicle(vehicle).expect("vehicle").frozen);
    assert!(s.lua("return dlmp.respawn_vehicle(dlmp.vehicles()[1]) ~= nil"));
    s.run(100);
    assert!(!s.h.session.api().vehicle(vehicle).expect("vehicle").frozen);
    s.run(4200);
    assert_eq!(s.h.session.api().vehicle(vehicle).expect("vehicle").colors, [3, 1]);
}

#[test]
fn a_new_model_ends_the_visit_before_a_part_of_the_old_one_is_charged() {
    let mut s = Shop::inside(false);
    s.pick("Spoilers");
    let vehicle = s.vehicle;
    s.h.session.api().set_vehicle_model(vehicle, ELEGY).expect("model");
    s.input(MENU_INPUT_SELECT, 0);
    assert_eq!(s.seen(), ["mod_shop_leave 0 transfender"]);
    assert!(s.parts().is_empty());
    assert_eq!(s.scope(), (WorldScope::default(), WorldScope::default()));
}

#[test]
fn the_same_world_again_does_not_end_the_visit() {
    let mut s = Shop::inside(false);
    s.h.session.api().set_virtual_world(PlayerId(0), 0).expect("world");
    s.run(200);
    assert!(s.seen().is_empty());
    assert_eq!(s.scope().1.instance, s.vehicle.0);
    s.h.session.api().set_virtual_world(PlayerId(0), 5).expect("world");
    assert_eq!(s.scope().0, WorldScope::default(), "another one does");
}

#[test]
fn a_driver_whose_world_bounds_leave_the_shop_out_is_not_served() {
    let mut s = Shop::at(PREMIER, TRANSFENDER, 0.0);
    let around = |d: f32| [TRANSFENDER[0] + d, TRANSFENDER[1] + d];
    s.h.session
        .api()
        .set_world_bounds(PlayerId(0), Some((around(-100.0), around(100.0))))
        .expect("bounds");
    assert!(s.lua("return dlmp.set_mod_shops_open(true)"));
    s.run(1000);
    assert!(s.seen().is_empty());
    s.h.session
        .api()
        .set_world_bounds(PlayerId(0), None)
        .expect("no bounds");
    s.run(1000);
    assert_eq!(s.seen(), ["mod_shop_enter 0 transfender"]);
}

#[test]
fn players_left_on_foot_come_out_beside_the_vehicle_and_apart() {
    let mut s = Shop::inside(true);
    let mut sends = Vec::new();
    // The passenger while the visit goes on, the driver later.
    for n in [1, 0] {
        s.h.session.api().remove_player_from_vehicle(PlayerId(n)).expect("out");
        sends.extend(s.run(300));
    }
    let landed: Vec<[f32; 3]> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::TeleportPlayer { pos, .. } => Some(pos),
            _ => None,
        })
        .collect();
    let apart = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]);
    assert_eq!(landed.len(), 2);
    let vehicle = s.h.session.api().vehicle(s.vehicle).expect("vehicle").pos;
    assert!(
        landed.iter().all(|&at| apart(at, vehicle) >= 1.5),
        "{landed:?} {vehicle:?}"
    );
    assert!(apart(landed[0], landed[1]) >= 1.0, "{landed:?}");
}

#[test]
fn a_garage_shut_by_the_handler_before_charges_nobody() {
    let mut s = Shop::at(PREMIER, SPRAY, 90.0);
    // The middle of garage 32, another Pay'n'Spray.
    let (other, _) =
        s.h.session
            .api()
            .add_vehicle(VehicleSpec {
                model: PREMIER,
                pos: [2393.9, 1490.5, 10.5],
                heading: 0.0,
                colors: [3, 1],
                clockwise: true,
                variant: None,
                dirt: None,
                damage_proof: false,
            })
            .expect("vehicle");
    s.h.session
        .api()
        .put_player_in_vehicle(PlayerId(1), other, 0)
        .expect("driver");
    assert!(s.lua(
        r#"dlmp.add_event_handler("vehicle_respray", dlmp.root, function() dlmp.set_resprays_open(false) end)
        return dlmp.set_resprays_open(true)"#
    ));
    s.run(1000);
    assert_eq!(s.seen().len(), 1);
}

#[test]
fn world_bounds_that_leave_the_shop_out_end_the_visit() {
    let mut s = Shop::inside(false);
    let around = |d: f32| [TRANSFENDER[0] + d, TRANSFENDER[1] + d];
    s.h.session
        .api()
        .set_world_bounds(PlayerId(0), Some((around(-100.0), around(100.0))))
        .expect("bounds");
    s.run(100);
    assert_eq!(s.seen(), ["mod_shop_leave 0 transfender"]);
    assert_eq!(s.scope(), (WorldScope::default(), WorldScope::default()));
}

#[test]
fn a_model_the_shop_does_not_take_is_not_let_in_by_a_handler_that_sets_it() {
    const BICYCLE: u16 = 509;
    for (pos, heading, open) in [(TRANSFENDER, 0.0, "mod_shops"), (SPRAY, 90.0, "resprays")] {
        let mut s = Shop::at(PREMIER, pos, heading);
        assert!(s.lua(&format!(
            r#"local function swap(vehicle) assert(dlmp.set_vehicle_model(vehicle, {BICYCLE})) end
            dlmp.add_event_handler("mod_shop_enter", dlmp.root, swap)
            dlmp.add_event_handler("vehicle_respray", dlmp.root, swap)
            return dlmp.set_{open}_open(true)"#
        )));
        s.run(6000);
        assert_eq!(s.seen().len(), 1, "{open}");
        assert_eq!(s.scope().0, WorldScope::default());
        let colors = s.h.session.api().vehicle(s.vehicle).expect("vehicle").colors;
        assert_eq!(colors, [3, 1], "{open}");
    }
}
