//! What the mod shops and the Pay'n'Sprays (ADR 0140) need of the world: who stops at one, moving a vehicle into a shop
//! and out of it with everyone aboard, a look shown before it is bought, and the garage doors. `sdk::shops` runs them.

use super::*;
use crate::shops::{INSIDE_HEADING, MOD_SHOPS, SPRAY_GARAGES, ShopPlace};

/// A vehicle moving slower than this (m/s) has stopped.
const STOPPED_SPEED: f32 = 0.5;
/// How long it must have stood at a shop: one passing through a stop, or still coming down onto its wheels, is not taken.
const STOPPED_FOR: Duration = Duration::from_millis(500);

/// A look shown to those aboard a vehicle in a mod shop; the server keeps the vehicle as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Preview {
    Part(u16),
    Paintjob(u8),
    Colors([u8; 2]),
}

/// A vehicle in a mod shop.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Visit {
    pub vehicle: u32,
    pub epoch: u8,
    /// Its model at the entrance: the menu holds what that one takes.
    pub look: u16,
    pub driver: u32,
    /// The driver's session: another player may take its id once it left.
    pub token: u32,
    pub shop: usize,
    /// Where it goes back to.
    pub back: [f32; 3],
    /// The shop's menu on the driver's screen; None until it is there.
    pub menu: Option<u32>,
    /// The price factor the menu on the screen was made with: what it shows is what a purchase costs.
    pub prices: f32,
    pub camera: Camera,
    /// How many players were put out on foot: each stands in a place of its own.
    pub put_out: usize,
    /// The players given the shop's camera, as (id, session), until they have their own back.
    pub watching: Vec<(u32, u32)>,
    pub preview: Option<Preview>,
}

/// A vehicle a Pay'n'Spray works on behind its shut door, until `done`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SprayJob {
    pub garage: usize,
    pub vehicle: u32,
    pub epoch: u8,
    pub driver: u32,
    /// The driver's session.
    pub token: u32,
    pub colors: [u8; 2],
    pub done: Instant,
}

/// A player left in the instance of a visit that is over: the way to the street did not fit its queue and is tried again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stranded {
    pub player: u32,
    pub token: u32,
    pub vehicle: u32,
    pub back: [f32; 3],
    pub heading: f32,
}

/// The shops and what goes on in them.
#[derive(Debug, Default)]
pub(crate) struct Shops {
    /// What the game's prices are multiplied by while the mod shops, or the Pay'n'Sprays, are open; None while shut.
    pub mod_shop_prices: Option<f32>,
    pub respray_prices: Option<f32>,
    pub visits: Vec<Visit>,
    pub stranded: Vec<Stranded>,
    pub jobs: Vec<SprayJob>,
    /// The vehicles a place has served, turned away or is asking the gamemode about: it leaves them alone until they
    /// drive off.
    pub seen: HashMap<u32, ShopPlace>,
    /// The vehicles that have stopped at a place, and since when.
    stopped: HashMap<u32, (ShopPlace, Instant)>,
}

impl Shops {
    fn doors(&self) -> u64 {
        let shops = MOD_SHOPS.iter().map(|s| s.garage);
        let sprays = SPRAY_GARAGES
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.jobs.iter().any(|j| j.garage == *i))
            .map(|(_, s)| s.garage);
        let open = |on: bool, id: u32| if on { 1 << id } else { 0 };
        shops
            .map(|id| open(self.mod_shop_prices.is_some(), id))
            .chain(sprays.map(|id| open(self.respray_prices.is_some(), id)))
            .fold(0, |mask, bit| mask | bit)
    }

    // A door shut on the vehicle being worked on stays shut whatever the gamemode set.
    fn shut_doors(&self) -> u64 {
        self.jobs
            .iter()
            .fold(0, |mask, j| mask | 1 << SPRAY_GARAGES[j.garage].garage)
    }

    fn serves(&self, vehicle: u32) -> bool {
        self.visits.iter().any(|v| v.vehicle == vehicle) || self.jobs.iter().any(|j| j.vehicle == vehicle)
    }
}

impl Roster {
    pub(crate) fn shops(&self) -> &Shops {
        &self.shops
    }

    pub(crate) fn shops_mut(&mut self) -> &mut Shops {
        &mut self.shops
    }

    /// The doors the gamemode opened and those the open shops keep open, to everyone when they changed.
    pub(crate) fn sync_garage_doors(&mut self) -> Vec<Send> {
        let doors = (self.mode_garage_doors | self.shops.doors()) & !self.shops.shut_doors();
        if doors == self.garage_doors {
            return Vec::new();
        }
        self.garage_doors = doors;
        let now = self.now;
        self.clients
            .iter_mut()
            .filter_map(|(&addr, c)| {
                // Critical: a dropped change leaves the door wrong for the rest of the session.
                let pkt = c
                    .reliable
                    .enqueue_critical(now, |event_id| Outbound::GarageDoors { event_id, open: doors })?;
                Some(Send::one(addr, pkt))
            })
            .collect()
    }

    /// The driven vehicles that have stood at an open shop for `STOPPED_FOR`, as (vehicle, driver, place); each comes up
    /// once until it drives off.
    pub(crate) fn shop_arrivals(&mut self) -> Vec<(u32, u32, ShopPlace)> {
        let shops = std::mem::take(&mut self.shops);
        let mut seen = shops.seen.clone();
        seen.retain(|&id, place| {
            shops.serves(id)
                || self
                    .vehicles
                    .get(id)
                    .is_some_and(|v| v.scope.instance == 0 && place.holds(v.pos, v.heading))
        });
        let mut arrivals = Vec::new();
        let mut stopped = HashMap::new();
        if shops.mod_shop_prices.is_some() || shops.respray_prices.is_some() {
            let places = |on: bool, n: usize| 0..if on { n } else { 0 };
            for v in self.vehicles.iter() {
                let Some(driver) = v.occupants[0].filter(|_| !seen.contains_key(&v.id)) else {
                    continue;
                };
                if !self.may_be_served(v) {
                    continue;
                }
                let place = places(shops.mod_shop_prices.is_some(), MOD_SHOPS.len())
                    .map(ShopPlace::ModShop)
                    .chain(
                        places(shops.respray_prices.is_some(), SPRAY_GARAGES.len())
                            .filter(|&i| !shops.jobs.iter().any(|j| j.garage == i))
                            .map(ShopPlace::Spray),
                    )
                    .find(|p| p.holds(v.pos, v.heading) && self.may_go_in(driver, *p));
                let Some(place) = place else {
                    continue;
                };
                let since = shops
                    .stopped
                    .get(&v.id)
                    .filter(|(at, _)| *at == place)
                    .map_or(self.now, |&(_, since)| since);
                // A Pay'n'Spray takes one at a time: the next is asked about once this one is refused or done.
                let taken = matches!(place, ShopPlace::Spray(_)) && arrivals.iter().any(|&(_, _, at)| at == place);
                if !taken && self.now.saturating_duration_since(since) >= STOPPED_FOR {
                    seen.insert(v.id, place);
                    arrivals.push((v.id, driver, place));
                } else {
                    stopped.insert(v.id, (place, since));
                }
            }
        }
        self.shops = Shops { seen, stopped, ..shops };
        arrivals
    }

    // A vehicle its driver has stopped outdoors: whole, free to move, with its driver at its own camera and nobody but
    // players aboard (an actor does not follow a vehicle into another interior).
    fn may_be_served(&self, v: &Vehicle) -> bool {
        v.scope.interior == 0
            && v.scope.instance == 0
            && !v.wrecked
            && !v.frozen
            && !v.serviced
            && v.train.is_none()
            && !v.actors_aboard
            && v.speed() * STEPS_PER_SECOND < STOPPED_SPEED
            && v.occupants[0]
                .and_then(|id| self.clients.by_id(id))
                .is_some_and(|c| c.player.in_world() && c.player.edit.is_none() && c.player.camera == Camera::Own)
    }

    /// Whether `vehicle`, in the life `epoch`, still stands at `place` with `driver` at its wheel, free to be served.
    pub(crate) fn still_at_shop(&self, vehicle: u32, epoch: u8, driver: u32, place: ShopPlace) -> bool {
        self.vehicles.get(vehicle).is_some_and(|v| {
            v.epoch == epoch
                && v.occupants[0] == Some(driver)
                && self.may_be_served(v)
                && place.holds(v.pos, v.heading)
                && self.may_go_in(driver, place)
        })
    }

    // A driver's world bounds hold its vehicle too: one they keep out of a mod shop's interior is not served there.
    fn may_go_in(&self, driver: u32, place: ShopPlace) -> bool {
        let ShopPlace::ModShop(shop) = place else {
            return true;
        };
        self.clients
            .by_id(driver)
            .is_some_and(|c| c.player.world_bounds_allow(MOD_SHOPS[shop].trade.floor()))
    }

    /// Whether the visit goes on: its vehicle in the same life and of the same model in the shop, its driver at the wheel
    /// and let in there by its world bounds.
    pub(crate) fn visit_holds(&self, visit: &Visit) -> bool {
        self.vehicles.get(visit.vehicle).is_some_and(|v| {
            v.epoch == visit.epoch
                && v.look == visit.look
                && !v.wrecked
                && v.home.is_some()
                && v.occupants[0] == Some(visit.driver)
                && self.may_go_in(visit.driver, ShopPlace::ModShop(visit.shop))
        })
    }

    /// Moves the camera of player `id` in the session `token` from `from` to `to`, with its controls; one that is no longer
    /// at `from` belongs to the gamemode and stays. Critical: a player must not be left with the shop's camera.
    pub(crate) fn move_shop_camera(&mut self, (id, token): (u32, u32), from: Camera, to: Camera) -> Vec<Send> {
        let now = self.now;
        let Some((&addr, c)) = self
            .clients
            .entry_by_id_mut(id)
            .filter(|(_, c)| c.conn.token == token && c.player.camera == from)
        else {
            return Vec::new();
        };
        let taken = c.player.frozen_by_mode || to != Camera::Own;
        let mut out = Vec::new();
        // In the order of `set_camera`: a player never holds its controls under a camera that is not its own.
        if taken {
            out.extend(sync_camera_controls(addr, c, true, now));
        }
        let Some(pkt) = c.reliable.enqueue_critical(now, |event_id| to.packet(event_id, 0)) else {
            warn!(from = %addr, "reliable lane overflowed - shop camera not queued, the link is torn down");
            return out;
        };
        c.player.show_camera(to);
        c.player.camera_move = None;
        out.push(Send::one(addr, pkt));
        if !taken {
            out.extend(sync_camera_controls(addr, c, false, now));
        }
        out.extend(self.reconcile_streaming());
        out
    }

    /// Moves a vehicle into mod shop `shop` with everyone aboard, held there, in an instance of its own: nobody else in
    /// that interior meets it.
    pub(crate) fn drive_into_shop(&mut self, id: u32, shop: usize) -> Vec<Send> {
        let Some(v) = self.vehicles.get(id) else {
            return Vec::new();
        };
        let trade = MOD_SHOPS[shop].trade;
        // The floor under it goes from the entrance's to the shop's: it stands as high above either.
        let [x, y, floor] = trade.floor();
        let pos = [x, y, floor + v.pos[2] - MOD_SHOPS[shop].entrance[2]];
        let (home, scope) = (
            v.scope,
            WorldScope {
                interior: trade.interior(),
                instance: id,
                ..v.scope
            },
        );
        let v = self.vehicles.get_mut(id).expect("found above");
        v.home = Some(home);
        self.carry_vehicle(id, scope, pos, INSIDE_HEADING)
    }

    /// Moves a vehicle out of a mod shop to `pos` with everyone aboard, back in the scope it came from.
    pub(crate) fn drive_out_of_shop(&mut self, id: u32, pos: [f32; 3], heading: f32) -> Vec<Send> {
        let Some(home) = self.vehicles.get_mut(id).and_then(|v| v.home.take()) else {
            return Vec::new();
        };
        self.carry_vehicle(id, home, pos, heading)
    }

    // Puts vehicle `id` at `pos` in `scope`, turned to `heading` and at rest, with everyone aboard. Those aboard keep their
    // copy and are told the interior; to everyone else it leaves one scope and appears in the other.
    fn carry_vehicle(&mut self, id: u32, scope: WorldScope, pos: [f32; 3], heading: f32) -> Vec<Send> {
        let now = self.now;
        let mut out = self.unlink(id);
        let v = self.edited(id);
        v.scope = scope;
        v.frozen = v.mode_frozen || v.home.is_some() || v.serviced;
        v.pos = pos;
        v.rot = rotation_of_heading(heading);
        v.heading = heading;
        (v.moved, v.rotated) = (true, true);
        (v.move_speed, v.turn_speed) = ([0.0; 3], [0.0; 3]);
        v.mover.place(pos, v.clock.moment(now));
        v.path.clear();
        v.flight_top = None;
        v.pose_rev = v.pose_rev.wrapping_add(1);
        let v = *v;
        self.restart_vehicle_path(&v);
        let riders: Vec<u32> = v.occupants.iter().flatten().copied().collect();
        for &rider in &riders {
            let Some((&addr, c)) = self.clients.entry_by_id_mut(rider) else {
                continue;
            };
            c.player.scope = scope;
            c.player.warp_to(pos, now);
            let flags = VEHICLE_TRANSFORM_POS | VEHICLE_TRANSFORM_ROT | VEHICLE_TRANSFORM_INTERIOR;
            match c
                .reliable
                .enqueue_critical(now, |event_id| v.transform_event(event_id, flags))
            {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => {
                    warn!(from = %addr, "reliable lane overflowed - vehicle move not queued, the link is torn down")
                }
            }
        }
        // Each is in the new interior once it applied the move, so the fences follow it.
        for rider in riders {
            out.extend(self.fence_scope_change(rider));
        }
        out.extend(self.reconcile_streaming());
        out
    }

    /// The players in the instance of vehicle `id` who no longer sit in it, alive.
    pub(crate) fn left_in_shop(&self, id: u32) -> Vec<u32> {
        self.clients
            .values()
            .filter(|c| c.player.scope.instance == id && c.player.in_world())
            .map(|c| c.player.id)
            .filter(|&p| self.vehicle_seat_of(p).is_none_or(|(v, _)| v != id))
            .collect()
    }

    /// Whether player `id`, in the session `token`, is in the instance of vehicle `vehicle`.
    pub(crate) fn in_shop_instance(&self, (id, token): (u32, u32), vehicle: u32) -> bool {
        self.clients
            .by_id(id)
            .is_some_and(|c| c.conn.token == token && c.player.scope.instance == vehicle)
    }

    /// Holds a vehicle in place while a garage works on it, or lets it go.
    pub(crate) fn set_vehicle_serviced(&mut self, id: u32, serviced: bool) -> Vec<Send> {
        match self.vehicles.get_mut(id) {
            Some(v) => v.serviced = serviced,
            None => return Vec::new(),
        }
        self.sync_vehicle_holds()
    }

    /// Shows those in the shop with vehicle `id` how it would look with `preview`. The server's vehicle stays the same.
    /// Empty for a look the vehicle does not take.
    pub(crate) fn show_preview(&mut self, id: u32, preview: Preview) -> Vec<Send> {
        let Some(mut v) = self.vehicle(id) else {
            return Vec::new();
        };
        let own = self.resource_vehicle_tuning(v.look).cloned();
        let shown = match preview {
            Preview::Part(part) => v.edit_tuning(TuningEdit::AddComponent(part), own.as_deref()).ok(),
            Preview::Paintjob(paintjob) => v.edit_tuning(TuningEdit::Paintjob(Some(paintjob)), own.as_deref()).ok(),
            Preview::Colors(colors) => Some(v.edit_colors(colors)),
        };
        let Some(shown) = shown.flatten() else {
            return Vec::new();
        };
        let now = self.now;
        let mut out = Vec::new();
        // Not every viewer: a full queue may still hold back the hide of someone outside.
        for addr in self.vehicle_viewers(id, None) {
            let Some(c) = self.clients.get_mut(&addr).filter(|c| c.player.scope.instance == id) else {
                continue;
            };
            let pkt = c.reliable.enqueue_critical(now, |event_id| match shown {
                EditShown::Colors => Outbound::VehicleColors {
                    event_id,
                    vehicle_id: id,
                    colors: v.colors,
                },
                _ => v.tuning.event(event_id, id),
            });
            match pkt {
                Some(pkt) => out.push(Send::one(addr, pkt)),
                None => {
                    warn!(from = %addr, "reliable lane overflowed - vehicle look not queued, the link is torn down")
                }
            }
        }
        out
    }

    /// Takes `preview` off the copies of vehicle `id`: they get what the server holds.
    pub(crate) fn end_preview(&mut self, id: u32, preview: Preview) -> Vec<Send> {
        let Some(v) = self.vehicle(id) else {
            return Vec::new();
        };
        let shown = match preview {
            Preview::Part(_) | Preview::Paintjob(_) => EditShown::Tuning,
            Preview::Colors(_) => EditShown::Colors,
        };
        self.show_edit(&v, shown)
    }
}
