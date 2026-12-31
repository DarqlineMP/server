//! The game's mod shops and Pay'n'Sprays (ADR 0140): the server sees a vehicle stop at one, asks the gamemode, and runs
//! the visit: the way in and out, the shop's menu and cameras, the look before it is bought, and the garage's work.

use std::time::Duration;

use tracing::info;

use super::{ApiError, MenuItem, MenuParams, ServerApi, SoundPlace};
use crate::dialogs::MenuOutcome;
use crate::event::{GameEvent, ModShopLeave, ShopAct, ShopRequest};
use crate::ids::{PlayerId, VehicleId};
use crate::roster::shops::{Preview, SprayJob, Stranded, Visit};
use crate::roster::{Camera, TuningEdit, VehicleEdit};
use crate::send::Send;
use crate::shops::{self, MOD_SHOPS, ModShop, SPRAY_GARAGES, ShopPlace, Trade, TurnAway};

/// The most the game's prices are multiplied by.
pub const MAX_PRICE_FACTOR: f32 = 1000.0;

/// How long a Pay'n'Spray works on a vehicle, its door shutting first.
const SPRAY_TIME: Duration = Duration::from_secs(4);

// The game's sounds of its shops.
const SOUND_REFUSED: u16 = 1055;
const SOUND_PART: u16 = 1133;
const SOUND_PAINT: u16 = 1134;

/// How far to the side of its vehicle, and toward the street from the one before it, a player put out of a shop stands, m.
const PUT_OUT_ASIDE: f32 = 2.0;
const PUT_OUT_APART: f32 = 1.2;

const PART: &str = "part";
const PAINTJOB: &str = "paintjob";
const COLOR: [&str; 2] = ["color1", "color2"];

/// What a line of the shop's menu stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    Part(u16),
    Paintjob(u8),
    /// The primary (0) or secondary (1) color.
    Color(usize, u8),
}

impl Line {
    fn name(self) -> String {
        match self {
            Line::Part(part) => format!("{PART}:{part}"),
            Line::Paintjob(paintjob) => format!("{PAINTJOB}:{paintjob}"),
            Line::Color(which, color) => format!("{}:{color}", COLOR[which]),
        }
    }

    /// None for a heading.
    fn parse(name: &str) -> Option<Self> {
        let (what, number) = name.split_once(':')?;
        let number: u16 = number.parse().ok()?;
        let small = u8::try_from(number).ok();
        match what {
            PART => Some(Line::Part(number)),
            PAINTJOB => small.map(Line::Paintjob),
            _ => {
                let which = COLOR.iter().position(|&c| c == what)?;
                small.map(|color| Line::Color(which, color))
            }
        }
    }
}

fn heading(name: &str, label: &str, items: Vec<MenuItem>) -> MenuItem {
    MenuItem {
        name: name.to_string(),
        label: label.to_string(),
        value: String::new(),
        description: String::new(),
        disabled: false,
        submenu: Some(MenuParams {
            title: label.to_string(),
            items,
        }),
    }
}

fn line(line: Line, label: String, value: String) -> MenuItem {
    MenuItem {
        name: line.name(),
        label,
        value,
        description: String::new(),
        disabled: false,
        submenu: None,
    }
}

fn price_text(price: u32) -> String {
    if price == 0 { String::new() } else { format!("${price}") }
}

fn price(base: u32, factor: f32) -> u32 {
    (base as f32 * factor).round() as u32
}

impl ServerApi<'_> {
    /// Opens the game's mod shops to every driver, at `price_factor` times the game's prices, or shuts them (None):
    /// whoever is in one comes out.
    pub fn set_mod_shops_open(&mut self, price_factor: Option<f32>) -> Result<Vec<Send>, ApiError> {
        check_price_factor(price_factor)?;
        self.roster.shops_mut().mod_shop_prices = price_factor;
        let mut out = Vec::new();
        if price_factor.is_none() {
            for visit in self.roster.shops().visits.clone() {
                out.extend(self.end_visit(visit.vehicle));
            }
        }
        out.extend(self.roster.sync_garage_doors());
        Ok(out)
    }

    pub fn mod_shops_open(&self) -> bool {
        self.roster.shops().mod_shop_prices.is_some()
    }

    /// Opens the game's Pay'n'Sprays, at `price_factor` times the game's price, or shuts them (None); one at work
    /// finishes first.
    pub fn set_resprays_open(&mut self, price_factor: Option<f32>) -> Result<Vec<Send>, ApiError> {
        check_price_factor(price_factor)?;
        self.roster.shops_mut().respray_prices = price_factor;
        Ok(self.roster.sync_garage_doors())
    }

    pub fn resprays_open(&self) -> bool {
        self.roster.shops().respray_prices.is_some()
    }

    /// The mod shop the player's vehicle is in, by its name in the Lua API.
    pub fn player_mod_shop(&self, player: PlayerId) -> Option<&'static str> {
        let (vehicle, _) = self.roster.vehicle_seat_of(player.0)?;
        self.visit(vehicle).map(|v| MOD_SHOPS[v.shop].trade.key())
    }

    fn visit(&self, vehicle: u32) -> Option<&Visit> {
        self.roster.shops().visits.iter().find(|v| v.vehicle == vehicle)
    }

    fn visit_mut(&mut self, vehicle: u32) -> Option<&mut Visit> {
        self.roster.shops_mut().visits.iter_mut().find(|v| v.vehicle == vehicle)
    }

    /// Runs the shops for one server step: ends the visits that cannot go on, finishes the resprays that are due and
    /// asks the gamemode about the vehicles that have stopped at a shop.
    pub(crate) fn step_shops(&mut self) -> Vec<Send> {
        let mut out = Vec::new();
        for visit in self.roster.shops().visits.clone() {
            // Another menu over the shop's, or none, ends the visit like a step back out of it.
            let menu_open = visit.menu.is_some_and(|m| self.roster.menu_is_open(visit.driver, m));
            if !menu_open || !self.roster.visit_holds(&visit) {
                out.extend(self.end_visit(visit.vehicle));
                continue;
            }
            let shop = MOD_SHOPS[visit.shop];
            let mut nth = visit.put_out;
            for player in self.roster.left_in_shop(visit.vehicle) {
                // One whose queue is full is tried again next step.
                if let Some(sends) = self.put_out(player, beside(visit.back, &shop, nth), shop.exit_heading) {
                    out.extend(sends);
                    nth += 1;
                }
            }
            if let Some(visit) = self.visit_mut(visit.vehicle) {
                visit.put_out = nth;
            }
            out.extend(self.release_absent(visit.vehicle));
        }
        for left in std::mem::take(&mut self.roster.shops_mut().stranded) {
            let inside = self.roster.in_shop_instance((left.player, left.token), left.vehicle)
                && self.roster.left_in_shop(left.vehicle).contains(&left.player);
            // A dead one is out with its respawn.
            if inside {
                match self.put_out(left.player, left.back, left.heading) {
                    Some(sends) => out.extend(sends),
                    None => self.roster.shops_mut().stranded.push(left),
                }
            }
        }
        let now = self.now();
        let (due, working): (Vec<SprayJob>, Vec<SprayJob>) =
            self.roster.shops().jobs.iter().partition(|job| now >= job.done);
        if !due.is_empty() {
            self.roster.shops_mut().jobs = working;
            for job in due {
                out.extend(self.finish_respray(job));
            }
            out.extend(self.roster.sync_garage_doors());
        }
        for (vehicle, driver, place) in self.roster.shop_arrivals() {
            out.extend(self.arrive(vehicle, driver, place));
        }
        out
    }

    // A vehicle stopped at a shop: a request to the gamemode, or a word to the driver why it is not served.
    fn arrive(&mut self, vehicle: u32, driver: u32, place: ShopPlace) -> Option<Send> {
        let v = self.roster.vehicle(vehicle)?;
        let act = match place {
            ShopPlace::ModShop(shop) => match self.stock_for(MOD_SHOPS[shop].trade, vehicle) {
                Ok(_) => ShopAct::Enter { shop },
                Err(why) => {
                    let text = match why {
                        TurnAway::Elsewhere => "You cannot mod this vehicle here.",
                        TurnAway::Unmoddable => "You cannot mod this vehicle.",
                    };
                    return self.send_message(PlayerId(driver), text).ok();
                }
            },
            ShopPlace::Spray(_) if !shops::sprayable(v.model) => {
                return self
                    .send_message(PlayerId(driver), "This vehicle cannot be resprayed.")
                    .ok();
            }
            ShopPlace::Spray(_) => {
                let draw = |n: usize| getrandom::u32().unwrap_or_default() as usize % n;
                ShopAct::Colors {
                    colors: shops::respray(v.model, v.colors, draw),
                    price: price(shops::RESPRAY_PRICE, self.roster.shops().respray_prices?),
                    place,
                }
            }
        };
        self.roster.push_event(GameEvent::Shop(ShopRequest {
            vehicle: VehicleId(vehicle),
            epoch: v.epoch,
            player: PlayerId(driver),
            act,
        }));
        None
    }

    fn stock_for(&self, trade: Trade, vehicle: u32) -> Result<Vec<u16>, TurnAway> {
        let v = self.roster.vehicle(vehicle).ok_or(TurnAway::Unmoddable)?;
        let own = self.roster.resource_vehicle_tuning(v.look).cloned();
        shops::parts_for(trade, v.model, |part| match &own {
            Some(own) => own.fits(v.model, part),
            None => crate::vehicle_tuning::fits(v.model, part),
        })
    }

    /// Whether what a shop is about to do can still be done: asked before the gamemode is, which may charge for it.
    pub(crate) fn shop_request_holds(&self, request: &ShopRequest) -> bool {
        let (vehicle, player) = (request.vehicle.0, request.player.0);
        let there = |place| self.roster.still_at_shop(vehicle, request.epoch, player, place);
        match request.act {
            ShopAct::Enter { shop } => {
                self.mod_shops_open()
                    && there(ShopPlace::ModShop(shop))
                    && self.stock_for(MOD_SHOPS[shop].trade, vehicle).is_ok()
            }
            ShopAct::Colors {
                place: place @ ShopPlace::Spray(garage),
                ..
            } => {
                let busy = self.roster.shops().jobs.iter().any(|j| j.garage == garage);
                let takes = self.roster.vehicle(vehicle).is_some_and(|v| shops::sprayable(v.model));
                !busy && self.resprays_open() && there(place) && takes
            }
            _ => self
                .visit(vehicle)
                .is_some_and(|v| v.epoch == request.epoch && v.driver == player && self.roster.visit_holds(v)),
        }
    }

    /// Carries out what the gamemode `allowed` if it still holds; a refused purchase takes the look off the vehicle again,
    /// any other refusal changes nothing.
    pub(crate) fn resolve_shop(&mut self, request: ShopRequest, allowed: bool) -> Vec<Send> {
        let holds = self.shop_request_holds(&request);
        let ShopRequest {
            vehicle: VehicleId(vehicle),
            epoch,
            player,
            act,
        } = request;
        match act {
            ShopAct::Enter { shop } => {
                if !allowed || !holds {
                    info!(
                        "[SHOP] player {} not let into a mod shop with vehicle {vehicle}",
                        player.0
                    );
                    return Vec::new();
                }
                self.begin_visit(vehicle, epoch, player.0, shop)
            }
            ShopAct::Colors {
                colors,
                place: ShopPlace::Spray(garage),
                ..
            } => {
                if !allowed || !holds {
                    info!("[SHOP] vehicle {vehicle} of player {} not resprayed", player.0);
                    return Vec::new();
                }
                self.begin_respray(SprayJob {
                    garage,
                    vehicle,
                    epoch,
                    driver: player.0,
                    token: self.roster.player_token(player.0).unwrap_or_default(),
                    colors,
                    done: self.now() + SPRAY_TIME,
                })
            }
            _ if !holds => Vec::new(),
            _ if !allowed => {
                info!(
                    "[SHOP] purchase of player {} for vehicle {vehicle} refused: {act:?}",
                    player.0
                );
                let mut out = self.preview(vehicle, None);
                out.extend(self.shop_sound(player, SOUND_REFUSED));
                out
            }
            ShopAct::Part { component, .. } => self.sell(vehicle, player, act, |api| {
                let edit = VehicleEdit::Tuning(TuningEdit::AddComponent(component));
                api.roster.edit_vehicle(vehicle, edit).ok()
            }),
            ShopAct::Paintjob { paintjob, .. } => self.sell(vehicle, player, act, |api| {
                let edit = VehicleEdit::Tuning(TuningEdit::Paintjob(Some(paintjob)));
                let mut out = api.roster.edit_vehicle(vehicle, edit).ok()?;
                out.extend(api.repair_vehicle(VehicleId(vehicle)).ok()?);
                Some(out)
            }),
            ShopAct::Colors { colors, .. } => self.sell(vehicle, player, act, |api| {
                let mut out = api.set_vehicle_colors(VehicleId(vehicle), colors).ok()?;
                out.extend(api.repair_vehicle(VehicleId(vehicle)).ok()?);
                Some(out)
            }),
        }
    }

    // Applies a purchase, washes the vehicle and goes back to the top of the menu, as the game's shop does. A menu that a
    // handler of the purchase opened over the shop's stays and ends the visit.
    fn sell(
        &mut self,
        vehicle: u32,
        player: PlayerId,
        act: ShopAct,
        apply: impl FnOnce(&mut Self) -> Option<Vec<Send>>,
    ) -> Vec<Send> {
        let mut out = self.preview(vehicle, None);
        let Some(applied) = apply(self) else {
            info!("[SHOP] purchase of player {} not applied: {act:?}", player.0);
            return out;
        };
        out.extend(applied);
        out.extend(self.set_vehicle_dirt(VehicleId(vehicle), 0).unwrap_or_default());
        let sound = if matches!(act, ShopAct::Part { .. }) {
            SOUND_PART
        } else {
            SOUND_PAINT
        };
        out.extend(self.shop_sound(player, sound));
        info!("[SHOP] player {} bought for vehicle {vehicle}: {act:?}", player.0);
        let menu_open = self
            .visit(vehicle)
            .and_then(|v| v.menu)
            .is_some_and(|m| self.roster.menu_is_open(player.0, m));
        out.extend(if menu_open {
            self.open_shop_menu(vehicle)
        } else {
            self.end_visit(vehicle)
        });
        out
    }

    fn shop_sound(&mut self, player: PlayerId, sound: u16) -> Option<Send> {
        self.play_sound(player, sound, SoundPlace::Interface).ok()
    }

    fn begin_visit(&mut self, vehicle: u32, epoch: u8, driver: u32, shop: usize) -> Vec<Send> {
        let (Some(v), Some(token)) = (self.roster.vehicle(vehicle), self.roster.player_token(driver)) else {
            return Vec::new();
        };
        let camera = shop_camera(MOD_SHOPS[shop].trade, None);
        let watching: Vec<(u32, u32)> = v
            .occupants
            .iter()
            .flatten()
            .filter_map(|&rider| Some((rider, self.roster.player_token(rider)?)))
            .collect();
        self.roster.shops_mut().visits.push(Visit {
            vehicle,
            epoch,
            look: v.look,
            driver,
            token,
            shop,
            back: v.pos,
            menu: None,
            prices: 1.0,
            camera,
            put_out: 0,
            watching: watching.clone(),
            preview: None,
        });
        info!(
            "[SHOP] player {driver} enters {} with vehicle {vehicle}",
            MOD_SHOPS[shop].trade.key()
        );
        let mut out = self.roster.drive_into_shop(vehicle, shop);
        // Everyone aboard watches, but for a passenger under a camera of the gamemode: the camera also takes the controls, so
        // nobody gets out in there.
        for rider in watching {
            out.extend(self.roster.move_shop_camera(rider, Camera::Own, camera));
        }
        out.extend(self.open_shop_menu(vehicle));
        out
    }

    // Puts the shop's menu on the driver's screen at its top; a menu that does not go out ends the visit.
    fn open_shop_menu(&mut self, vehicle: u32) -> Vec<Send> {
        // The menu keeps the prices it was made with, whatever the gamemode sets while it is open.
        if let (Some(factor), Some(visit)) = (self.roster.shops().mod_shop_prices, self.visit_mut(vehicle)) {
            visit.prices = factor;
        }
        let Some(params) = self.shop_menu(vehicle) else {
            return Vec::new();
        };
        let Some(driver) = self.visit(vehicle).map(|v| v.driver) else {
            return Vec::new();
        };
        match self.show_menu(PlayerId(driver), &params) {
            Ok((menu, sends)) => {
                if let Some(visit) = self.visit_mut(vehicle) {
                    visit.menu = Some(menu.0);
                }
                sends
            }
            Err(e) => {
                info!("[SHOP] no menu for player {driver}: {e}");
                self.end_visit(vehicle)
            }
        }
    }

    fn shop_menu(&self, vehicle: u32) -> Option<MenuParams> {
        let visit = self.visit(vehicle)?;
        let v = self.roster.vehicle(vehicle)?;
        let factor = visit.prices;
        let trade = MOD_SHOPS[visit.shop].trade;
        let stock = self.stock_for(trade, vehicle).ok()?;
        let mut items = Vec::new();
        let paintjobs = self.vehicle_model_paintjobs(v.look);
        if paintjobs > 0 {
            let lines = (0..paintjobs)
                .map(|p| {
                    let value = if v.tuning.paintjob == Some(p) {
                        "Applied".to_string()
                    } else {
                        price_text(price(shops::PAINTJOB_PRICE, factor))
                    };
                    line(Line::Paintjob(p), format!("Paint job {}", p + 1), value)
                })
                .collect();
            items.push(heading("paintjobs", "Paint jobs", lines));
        }
        let colors = |which: usize| -> Vec<MenuItem> {
            shops::color_names()
                .iter()
                .enumerate()
                .map(|(color, name)| {
                    let color = color as u8; // fewer than 128 colors
                    let value = if v.colors[which] == color {
                        "Applied".to_string()
                    } else {
                        price_text(price(shops::COLOR_PRICE, factor))
                    };
                    line(Line::Color(which, color), (*name).to_string(), value)
                })
                .collect()
        };
        items.push(heading(
            "colors",
            "Colors",
            vec![
                heading("primary", "Primary color", colors(0)),
                heading("secondary", "Secondary color", colors(1)),
            ],
        ));
        for (kind, label) in shops::SECTIONS {
            let lines: Vec<MenuItem> = stock
                .iter()
                .filter(|&&part| crate::vehicle_tuning::component_slot(part) == Some(kind))
                .filter_map(|&part| {
                    let (name, base) = shops::part(part)?;
                    let value = if v.tuning.components[kind] == part {
                        "Installed".to_string()
                    } else {
                        price_text(price(base, factor))
                    };
                    Some(line(Line::Part(part), name.to_string(), value))
                })
                .collect();
            if !lines.is_empty() {
                items.push(heading(label, label, lines));
            }
        }
        Some(MenuParams {
            title: trade.title().to_string(),
            items,
        })
    }

    /// Takes a move, a pick or the way out in `menu` if it is the menu of a shop visit of `player`; None for any other
    /// menu.
    pub(crate) fn shop_menu_input(&mut self, player: u32, menu: u32, outcome: &MenuOutcome) -> Option<Vec<Send>> {
        let visit = self
            .roster
            .shops()
            .visits
            .iter()
            .find(|v| v.driver == player && v.menu == Some(menu))?;
        let (vehicle, trade) = (visit.vehicle, MOD_SHOPS[visit.shop].trade);
        // The driver may have left the wheel since the last step: the gamemode must not charge for a purchase that cannot be
        // carried out.
        if !self.roster.visit_holds(visit) {
            return Some(self.end_visit(vehicle));
        }
        Some(match outcome {
            MenuOutcome::Moved => Vec::new(),
            MenuOutcome::Closed => self.end_visit(vehicle),
            MenuOutcome::Hover(name) => {
                let line = Line::parse(name);
                let kind = match line {
                    Some(Line::Part(part)) => crate::vehicle_tuning::component_slot(part),
                    _ => None,
                };
                let mut out = self.look_at(vehicle, shop_camera(trade, kind));
                let colors = self.roster.vehicle(vehicle).map(|v| v.colors);
                let preview = line.and_then(|line| match line {
                    Line::Part(part) => Some(Preview::Part(part)),
                    Line::Paintjob(paintjob) => Some(Preview::Paintjob(paintjob)),
                    Line::Color(which, color) => colors.map(|now| Preview::Colors(with_color(now, which, color))),
                });
                out.extend(self.preview(vehicle, preview));
                out
            }
            MenuOutcome::Select(name) => match Line::parse(name) {
                Some(line) => self.ask_to_buy(vehicle, line),
                None => Vec::new(),
            },
        })
    }

    // A pick in the menu: a request to the gamemode, or the game's "no" for what the vehicle already has.
    fn ask_to_buy(&mut self, vehicle: u32, line: Line) -> Vec<Send> {
        let (Some(visit), Some(v)) = (self.visit(vehicle).cloned(), self.roster.vehicle(vehicle)) else {
            return Vec::new();
        };
        let factor = visit.prices;
        let act = match line {
            Line::Part(component) => {
                let has = v.tuning.components.contains(&component);
                shops::part(component).filter(|_| !has).map(|(_, base)| ShopAct::Part {
                    component,
                    price: price(base, factor),
                })
            }
            Line::Paintjob(paintjob) => (v.tuning.paintjob != Some(paintjob)).then(|| ShopAct::Paintjob {
                paintjob,
                price: price(shops::PAINTJOB_PRICE, factor),
            }),
            Line::Color(which, color) => (v.colors[which] != color).then(|| ShopAct::Colors {
                colors: with_color(v.colors, which, color),
                price: price(shops::COLOR_PRICE, factor),
                place: ShopPlace::ModShop(visit.shop),
            }),
        };
        let player = PlayerId(visit.driver);
        match act {
            Some(act) => {
                self.roster.push_event(GameEvent::Shop(ShopRequest {
                    vehicle: VehicleId(vehicle),
                    epoch: v.epoch,
                    player,
                    act,
                }));
                Vec::new()
            }
            None => self.shop_sound(player, SOUND_REFUSED).into_iter().collect(),
        }
    }

    // Moves the shop's camera of everyone in it, where it is still theirs.
    fn look_at(&mut self, vehicle: u32, camera: Camera) -> Vec<Send> {
        let Some(visit) = self.visit_mut(vehicle).filter(|v| v.camera != camera) else {
            return Vec::new();
        };
        let old = std::mem::replace(&mut visit.camera, camera);
        let watching = visit.watching.clone();
        let mut out = Vec::new();
        for player in watching {
            out.extend(self.roster.move_shop_camera(player, old, camera));
        }
        out
    }

    // Gives their own camera back to those who are no longer in the shop, moved out by the gamemode or put out of it.
    fn release_absent(&mut self, vehicle: u32) -> Vec<Send> {
        let Some(visit) = self.visit(vehicle) else {
            return Vec::new();
        };
        let camera = visit.camera;
        let (inside, gone): (Vec<_>, Vec<_>) = visit
            .watching
            .iter()
            .partition(|&&player| self.roster.in_shop_instance(player, vehicle));
        if let Some(visit) = self.visit_mut(vehicle) {
            visit.watching = inside;
        }
        let mut out = Vec::new();
        for player in gone {
            out.extend(self.roster.move_shop_camera(player, camera, Camera::Own));
        }
        out
    }

    // Shows a look on the vehicle in place of the one shown now.
    fn preview(&mut self, vehicle: u32, preview: Option<Preview>) -> Vec<Send> {
        let Some(visit) = self.visit_mut(vehicle) else {
            return Vec::new();
        };
        let old = std::mem::replace(&mut visit.preview, preview);
        if old == preview {
            return Vec::new();
        }
        let mut out = old.map(|old| self.roster.end_preview(vehicle, old)).unwrap_or_default();
        if let Some(preview) = preview {
            out.extend(self.roster.show_preview(vehicle, preview));
        }
        out
    }

    /// Ends the visit of `vehicle`: its menu and camera go, the vehicle comes out as the server holds it, and so does
    /// whoever got out of it inside.
    pub(crate) fn end_visit(&mut self, vehicle: u32) -> Vec<Send> {
        let mut out = self.preview(vehicle, None);
        let shops = self.roster.shops_mut();
        let Some(at) = shops.visits.iter().position(|v| v.vehicle == vehicle) else {
            return out;
        };
        let visit = shops.visits.remove(at);
        let shop = MOD_SHOPS[visit.shop];
        if let Some(menu) = visit.menu {
            out.extend(self.roster.hide_menu(visit.driver, Some(menu)));
        }
        out.extend(self.roster.drive_out_of_shop(vehicle, visit.back, shop.exit_heading));
        for (nth, player) in (visit.put_out..).zip(self.roster.left_in_shop(vehicle)) {
            let back = beside(visit.back, &shop, nth);
            match self.put_out(player, back, shop.exit_heading) {
                Some(sends) => out.extend(sends),
                None => {
                    let token = self.roster.player_token(player).unwrap_or_default();
                    self.roster.shops_mut().stranded.push(Stranded {
                        player,
                        token,
                        vehicle,
                        back,
                        heading: shop.exit_heading,
                    });
                }
            }
        }
        for player in visit.watching {
            out.extend(self.roster.move_shop_camera(player, visit.camera, Camera::Own));
        }
        info!("[SHOP] vehicle {vehicle} left {}", shop.trade.key());
        self.roster.push_event(GameEvent::ModShopLeave(ModShopLeave {
            vehicle: VehicleId(vehicle),
            player: (self.roster.player_token(visit.driver) == Some(visit.token)).then_some(PlayerId(visit.driver)),
            shop: visit.shop,
        }));
        out
    }

    /// Ends the visit `player` is on, if any, before it changes worlds.
    pub(crate) fn end_visit_of(&mut self, player: PlayerId) -> Vec<Send> {
        match self.roster.vehicle_seat_of(player.0) {
            Some((vehicle, _)) if self.visit(vehicle).is_some() => self.end_visit(vehicle),
            _ => Vec::new(),
        }
    }

    // A player on foot in a shop goes to `at` in front of it; None if its queue has no room for that now.
    fn put_out(&mut self, player: u32, at: [f32; 3], heading: f32) -> Option<Vec<Send>> {
        self.teleport(PlayerId(player), at, heading, 0).ok()
    }

    fn begin_respray(&mut self, job: SprayJob) -> Vec<Send> {
        info!(
            "[SHOP] garage {} resprays vehicle {} of player {}",
            SPRAY_GARAGES[job.garage].garage, job.vehicle, job.driver
        );
        self.roster.shops_mut().jobs.push(job);
        let mut out = self.roster.set_vehicle_serviced(job.vehicle, true);
        out.extend(self.roster.sync_garage_doors());
        out
    }

    fn finish_respray(&mut self, job: SprayJob) -> Vec<Send> {
        let vehicle = VehicleId(job.vehicle);
        let mut out = Vec::new();
        // A respawn took the vehicle out of the garage's hands.
        let Some(v) = self.roster.vehicle(job.vehicle).filter(|v| v.epoch == job.epoch) else {
            return out;
        };
        if !v.wrecked {
            for done in [
                self.set_vehicle_colors(vehicle, job.colors),
                self.repair_vehicle(vehicle),
                self.set_vehicle_dirt(vehicle, 0),
            ] {
                out.extend(done.unwrap_or_default());
            }
            if self.roster.player_token(job.driver) == Some(job.token) {
                out.extend(self.shop_sound(PlayerId(job.driver), SOUND_PAINT));
            }
        }
        out.extend(self.roster.set_vehicle_serviced(job.vehicle, false));
        out
    }
}

// Where the `nth` player put out of `shop` stands: beside the place its vehicle goes back to, on the side of the middle of
// the garage, away from the nearer wall, in a line toward the street.
fn beside([x, y, z]: [f32; 3], shop: &ModShop, nth: usize) -> [f32; 3] {
    let (sin, cos) = shop.exit_heading.to_radians().sin_cos();
    let middle = (shop.entrance[0] - x) * cos + (shop.entrance[1] - y) * sin;
    let aside = if middle < 0.0 { -PUT_OUT_ASIDE } else { PUT_OUT_ASIDE };
    let behind = nth as f32 * PUT_OUT_APART;
    [x + cos * aside + sin * behind, y + sin * aside - cos * behind, z]
}

fn check_price_factor(factor: Option<f32>) -> Result<(), ApiError> {
    match factor {
        Some(f) if !(0.0..=MAX_PRICE_FACTOR).contains(&f) => Err(ApiError::InvalidPriceFactor(f)),
        _ => Ok(()),
    }
}

fn with_color(mut colors: [u8; 2], which: usize, color: u8) -> [u8; 2] {
    colors[which] = color;
    colors
}

fn shop_camera(trade: Trade, kind: Option<usize>) -> Camera {
    let (pos, look_at) = trade.camera(kind);
    Camera::Fixed { pos, look_at }
}
