//! Trailers and winches: hitching, lifting and their state on the streamed copies.

use super::*;

/// How far apart (server positions) a hitch may be: a semi's trailer center trails its tractor's by ~10, and both
/// positions lag their last frames.
pub(crate) const VEHICLE_TOW_DISTANCE: f32 = 25.0;
/// The most links in one chain of hitched vehicles (the baggage tug pulls up to three baggage trailers).
const MAX_TOW_CHAIN: usize = 4;
/// How far apart (server positions) a winch pickup may be: the magnet's rope hangs ~20 below the helicopter, and both
/// positions lag their last frames.
pub(crate) const VEHICLE_WINCH_DISTANCE: f32 = 30.0;

/// Why a hitch or an unhitch was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TowError {
    VehicleNotFound,
    /// The reporter does not control the tractor, or is not alive.
    NotController,
    /// A reported vehicle is of another life (sent before a respawn reached the sender).
    StaleEpoch,
    Wrecked,
    /// The two vehicles (or the reporter) are in different worlds, or a vehicle is not streamed to the reporter.
    OtherScope,
    /// The game has no link between the two models (`vehicle_models::tows`).
    CannotTow,
    /// The two vehicles are farther apart than VEHICLE_TOW_DISTANCE.
    TooFar,
    /// A player drives the trailer: a driven vehicle is never towed.
    Driven,
    /// The tractor tows another vehicle, or the trailer hangs on another tractor.
    Busy,
    /// The hitch would close a loop or exceed MAX_TOW_CHAIN.
    Chain,
    /// This vehicle is frozen: it stays where the server holds it.
    Frozen(u32),
}

/// The tractor a trailer left and the sends telling everyone it was streamed to.
pub(crate) type Unhitched = (u32, Vec<Send>);

/// Why a winch pickup or letting go was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WinchError {
    VehicleNotFound,
    /// The reporter does not control the helicopter, or is not alive.
    NotController,
    /// A reported vehicle is of another life (sent before a respawn reached the sender).
    StaleEpoch,
    Wrecked,
    /// The two vehicles (or the reporter) are in different worlds, or a vehicle is not streamed to the reporter.
    OtherScope,
    /// The helicopter has no winch.
    NoWinch,
    /// The winch does not pick up that model (`vehicle_models::liftable`).
    CannotLift,
    /// The two vehicles are farther apart than VEHICLE_WINCH_DISTANCE.
    TooFar,
    /// A player sits in the vehicle (any seat) or drives it remotely: an occupied vehicle is never carried.
    Driven,
    /// The winch carries another vehicle, the vehicle hangs on another winch, or either is in a tow link.
    Busy,
    /// Either vehicle is frozen: it stays where the server holds it.
    Frozen,
}

/// The helicopter a carried vehicle left and the sends telling everyone it was streamed to.
pub(crate) type Unlifted = (u32, Vec<Send>);

// A pair the game hitches, close enough to: every hitch, the player's and the gamemode's.
pub(super) fn check_tow_pair(trailer: &Vehicle, tractor: &Vehicle) -> Result<(), TowError> {
    if !vehicle_models::tows(tractor.model, trailer.model) {
        return Err(TowError::CannotTow);
    }
    let dist2: f32 = (0..3).map(|i| (trailer.pos[i] - tractor.pos[i]).powi(2)).sum();
    if dist2 > VEHICLE_TOW_DISTANCE * VEHICLE_TOW_DISTANCE {
        return Err(TowError::TooFar);
    }
    Ok(())
}

impl Roster {
    /// The vehicle `tractor_id` tows, if any.
    pub(crate) fn trailer_of(&self, tractor_id: u32) -> Option<u32> {
        self.vehicles
            .iter()
            .find(|v| v.towed_by == Some(tractor_id))
            .map(|v| v.id)
    }

    // `id` and the tractors above it, nearest first.
    pub(super) fn tow_chain(&self, id: u32) -> Vec<u32> {
        let mut chain = vec![id];
        while let Some(t) = self.vehicle(chain[chain.len() - 1]).and_then(|v| v.towed_by) {
            if chain.contains(&t) || chain.len() > MAX_TOW_CHAIN {
                break;
            }
            chain.push(t);
        }
        chain
    }

    /// The checks of every hitch, the gamemode's too: both vehicles intact, in one world and not frozen, the trailer
    /// not driven, both free (the same hitch again passes), and no loop or chain longer than MAX_TOW_CHAIN. Returns
    /// both.
    pub(super) fn check_hitch(&self, trailer_id: u32, tractor_id: u32) -> Result<(Vehicle, Vehicle), TowError> {
        let trailer = self.vehicle(trailer_id).ok_or(TowError::VehicleNotFound)?;
        let tractor = self.vehicle(tractor_id).ok_or(TowError::VehicleNotFound)?;
        if trailer.wrecked || tractor.wrecked {
            return Err(TowError::Wrecked);
        }
        if trailer.scope != tractor.scope {
            return Err(TowError::OtherScope);
        }
        if let Some(v) = [&trailer, &tractor].into_iter().find(|v| v.frozen) {
            return Err(TowError::Frozen(v.id));
        }
        if trailer.occupants[0].is_some() {
            return Err(TowError::Driven);
        }
        if trailer.towed_by == Some(tractor_id) {
            return Ok((trailer, tractor));
        }
        if trailer.towed_by.is_some() || self.trailer_of(tractor_id).is_some() {
            return Err(TowError::Busy);
        }
        // A tow link and a winch never hold one vehicle together: each moves it its own way.
        if [&trailer, &tractor]
            .iter()
            .any(|v| v.lifted_by.is_some() || self.cargo_of(v.id).is_some())
        {
            return Err(TowError::Busy);
        }
        let above = self.tow_chain(tractor_id);
        if above.contains(&trailer_id) {
            return Err(TowError::Chain);
        }
        let mut below = 0;
        let mut last = trailer_id;
        while let Some(next) = self.trailer_of(last) {
            below += 1;
            last = next;
            if below > MAX_TOW_CHAIN {
                break;
            }
        }
        // Links of the joined chain: those above the tractor, the new one, those below the trailer.
        if above.len() + below > MAX_TOW_CHAIN {
            return Err(TowError::Chain);
        }
        Ok((trailer, tractor))
    }

    /// A hitch the controller of `tractor` reports: both vehicles of those lives, streamed to it and in its world, a
    /// pair the game hitches, close together. Ok(false) when the hitch is in place already.
    pub(crate) fn check_player_hitch(
        &self,
        player_id: u32,
        trailer: (u32, u8),
        tractor: (u32, u8),
    ) -> Result<bool, TowError> {
        let c = self.clients.by_id(player_id).ok_or(TowError::NotController)?;
        if !c.player.is_spawned() || !c.player.is_alive() {
            return Err(TowError::NotController);
        }
        let (tv, tr) = self.check_hitch(trailer.0, tractor.0)?;
        if tv.epoch != trailer.1 || tr.epoch != tractor.1 {
            return Err(TowError::StaleEpoch);
        }
        if !controls(&tr, player_id, self.driver_inactive(tr.id)) {
            return Err(TowError::NotController);
        }
        // Checked live, not through the streamed set alone: that may lag a scope change.
        if c.player.scope != tr.scope
            || !c.player.streamed_vehicles.contains(&tv.id)
            || !c.player.streamed_vehicles.contains(&tr.id)
        {
            return Err(TowError::OtherScope);
        }
        check_tow_pair(&tv, &tr)?;
        Ok(tv.towed_by != Some(tr.id))
    }

    /// A hitch the gamemode makes: the same pairs and distance as a player's, as the game holds no other link (and a
    /// trailer farther away would wait for frames from a controller it is not streamed to). Ok(false) when the hitch is
    /// in place already.
    pub(crate) fn check_mode_hitch(&self, trailer_id: u32, tractor_id: u32) -> Result<bool, TowError> {
        let (tv, tr) = self.check_hitch(trailer_id, tractor_id)?;
        check_tow_pair(&tv, &tr)?;
        Ok(tv.towed_by != Some(tr.id))
    }

    /// Hitches `trailer_id` to `tractor_id` (checked by the caller), tells everyone the trailer is streamed to (`place`:
    /// every copy is put at the tow bar) and hands the trailer to the tractor's controller.
    pub(crate) fn hitch(&mut self, trailer_id: u32, tractor_id: u32, place: bool) -> Vec<Send> {
        let Some(v) = self.vehicles.iter_mut().find(|v| v.id == trailer_id) else {
            return Vec::new();
        };
        v.towed_by = Some(tractor_id);
        let mut out = self.trailer_to_streamed(trailer_id, Some(tractor_id), place);
        self.reconcile_syncers(self.now, &mut out);
        out
    }

    /// Unhitches `trailer_id` and tells everyone it is streamed to. Returns the tractor it left, None if it hung on
    /// nothing.
    pub(crate) fn unhitch(&mut self, trailer_id: u32) -> Option<Unhitched> {
        let tractor = self.vehicles.iter_mut().find(|v| v.id == trailer_id)?.towed_by.take()?;
        let mut out = self.trailer_to_streamed(trailer_id, None, false);
        self.reconcile_syncers(self.now, &mut out);
        Some((tractor, out))
    }

    // Unhitches `id` from its tractor and its trailer from it.
    pub(super) fn unhitch_all(&mut self, id: u32) -> Vec<Send> {
        let mut out = Vec::new();
        if let Some((_, sends)) = self.unhitch(id) {
            out.extend(sends);
        }
        if let Some((_, sends)) = self.trailer_of(id).and_then(|t| self.unhitch(t)) {
            out.extend(sends);
        }
        out
    }

    /// An unhitch the controller of the trailer's tractor reports for `trailer` (id, life). Returns the tractor it left
    /// and the sends; Ok(None) when it hangs on nothing already.
    pub(crate) fn accept_player_unhitch(
        &mut self,
        player_id: u32,
        trailer: (u32, u8),
    ) -> Result<Option<Unhitched>, TowError> {
        if !self.player_alive(player_id) {
            return Err(TowError::NotController);
        }
        let tv = self.vehicle(trailer.0).ok_or(TowError::VehicleNotFound)?;
        if tv.epoch != trailer.1 {
            return Err(TowError::StaleEpoch);
        }
        let Some(tractor) = tv.towed_by else {
            return Ok(None);
        };
        let tr = self.vehicle(tractor).ok_or(TowError::VehicleNotFound)?;
        if !controls(&tr, player_id, self.driver_inactive(tractor)) {
            return Err(TowError::NotController);
        }
        Ok(self.unhitch(trailer.0))
    }

    // `VehicleTrailer` to everyone `trailer_id` is streamed to. Critical: nothing repeats a link change.
    pub(super) fn trailer_to_streamed(&mut self, trailer_id: u32, tractor: Option<u32>, place: bool) -> Vec<Send> {
        self.enqueue_to_vehicle_observers(trailer_id, None, "trailer link", |event_id| Outbound::VehicleTrailer {
            event_id,
            trailer_id,
            tractor,
            place,
        })
    }

    /// The server's tow link of `trailer_id` to `player_id` alone, if the trailer is streamed to it: puts back the copy
    /// of a player whose hitch or unhitch was refused.
    pub(crate) fn trailer_state_to(&mut self, player_id: u32, trailer_id: u32) -> Option<Send> {
        let tractor = self.vehicle(trailer_id)?.towed_by;
        let (&addr, c) = self.clients.entry_by_id_mut(player_id)?;
        if !c.player.streamed_vehicles.contains(&trailer_id) {
            return None;
        }
        let pkt = c
            .reliable
            .enqueue_critical(self.now, |event_id| Outbound::VehicleTrailer {
                event_id,
                trailer_id,
                tractor,
                place: false,
            });
        if pkt.is_none() {
            warn!(from = %addr, "reliable lane overflowed - trailer link not queued, the link is torn down");
        }
        Some(Send::one(addr, pkt?))
    }

    /// The vehicle the winch of `heli_id` carries, if any.
    pub(crate) fn cargo_of(&self, heli_id: u32) -> Option<u32> {
        self.vehicles
            .iter()
            .find(|v| v.lifted_by == Some(heli_id))
            .map(|v| v.id)
    }

    /// The checks of every winch pickup: both vehicles intact, in one world and not frozen, the helicopter with a winch
    /// that lifts the vehicle's model, the vehicle not driven, neither in a tow link, both free (the same pickup again
    /// passes), close together. Returns both.
    pub(super) fn check_lift(&self, vehicle_id: u32, heli_id: u32) -> Result<(Vehicle, Vehicle), WinchError> {
        let cargo = self.vehicle(vehicle_id).ok_or(WinchError::VehicleNotFound)?;
        let heli = self.vehicle(heli_id).ok_or(WinchError::VehicleNotFound)?;
        if cargo.wrecked || heli.wrecked {
            return Err(WinchError::Wrecked);
        }
        if cargo.scope != heli.scope {
            return Err(WinchError::OtherScope);
        }
        if cargo.frozen || heli.frozen {
            return Err(WinchError::Frozen);
        }
        let winch = heli.winch.ok_or(WinchError::NoWinch)?;
        if !vehicle_models::liftable(cargo.model, winch == Winch::SmallMagnet) {
            return Err(WinchError::CannotLift);
        }
        if cargo.occupants.iter().any(Option::is_some) || cargo.remote.is_some() {
            return Err(WinchError::Driven);
        }
        if cargo.lifted_by == Some(heli_id) {
            return Ok((cargo, heli));
        }
        let towing = |v: &Vehicle| v.towed_by.is_some() || self.trailer_of(v.id).is_some();
        if cargo.lifted_by.is_some() || self.cargo_of(heli_id).is_some() || towing(&cargo) || towing(&heli) {
            return Err(WinchError::Busy);
        }
        let dist2: f32 = (0..3).map(|i| (cargo.pos[i] - heli.pos[i]).powi(2)).sum();
        if dist2 > VEHICLE_WINCH_DISTANCE * VEHICLE_WINCH_DISTANCE {
            return Err(WinchError::TooFar);
        }
        Ok((cargo, heli))
    }

    /// A pickup the controller of `heli` reports: both vehicles of those lives, streamed to it and in its world, as
    /// `check_lift` allows. Ok(false) when the vehicle hangs on that winch already.
    pub(crate) fn check_player_lift(
        &self,
        player_id: u32,
        vehicle: (u32, u8),
        heli: (u32, u8),
    ) -> Result<bool, WinchError> {
        let c = self.clients.by_id(player_id).ok_or(WinchError::NotController)?;
        if !c.player.is_spawned() || !c.player.is_alive() {
            return Err(WinchError::NotController);
        }
        let (cv, hv) = self.check_lift(vehicle.0, heli.0)?;
        if cv.epoch != vehicle.1 || hv.epoch != heli.1 {
            return Err(WinchError::StaleEpoch);
        }
        if !controls(&hv, player_id, self.driver_inactive(hv.id)) {
            return Err(WinchError::NotController);
        }
        // Checked live, not through the streamed set alone: that may lag a scope change.
        if c.player.scope != hv.scope
            || !c.player.streamed_vehicles.contains(&cv.id)
            || !c.player.streamed_vehicles.contains(&hv.id)
        {
            return Err(WinchError::OtherScope);
        }
        Ok(cv.lifted_by != Some(hv.id))
    }

    /// Hangs `vehicle_id` on the winch of `heli_id` (checked by the caller), tells everyone the vehicle is streamed to
    /// and hands it to the helicopter's controller.
    pub(crate) fn lift(&mut self, vehicle_id: u32, heli_id: u32) -> Vec<Send> {
        let Some(v) = self.vehicles.iter_mut().find(|v| v.id == vehicle_id) else {
            return Vec::new();
        };
        v.lifted_by = Some(heli_id);
        let mut out = self.lift_to_streamed(vehicle_id, Some(heli_id));
        self.reconcile_syncers(self.now, &mut out);
        out
    }

    /// Lets `vehicle_id` go from the winch carrying it and tells everyone it is streamed to. Returns the helicopter it
    /// left, None if nothing carried it.
    pub(crate) fn unlift(&mut self, vehicle_id: u32) -> Option<Unlifted> {
        let heli = self
            .vehicles
            .iter_mut()
            .find(|v| v.id == vehicle_id)?
            .lifted_by
            .take()?;
        let mut out = self.lift_to_streamed(vehicle_id, None);
        self.reconcile_syncers(self.now, &mut out);
        Some((heli, out))
    }

    // Lets `id` go from its winch and drops its own cargo.
    pub(super) fn unlift_all(&mut self, id: u32) -> Vec<Send> {
        let mut out = Vec::new();
        if let Some((_, sends)) = self.unlift(id) {
            out.extend(sends);
        }
        if let Some((_, sends)) = self.cargo_of(id).and_then(|c| self.unlift(c)) {
            out.extend(sends);
        }
        out
    }

    /// Letting go of `vehicle` (id, life) the controller of the helicopter carrying it reports. Returns the helicopter
    /// it left and the sends; Ok(None) when nothing carries it already.
    pub(crate) fn accept_player_unlift(
        &mut self,
        player_id: u32,
        vehicle: (u32, u8),
    ) -> Result<Option<Unlifted>, WinchError> {
        if !self.player_alive(player_id) {
            return Err(WinchError::NotController);
        }
        let cv = self.vehicle(vehicle.0).ok_or(WinchError::VehicleNotFound)?;
        if cv.epoch != vehicle.1 {
            return Err(WinchError::StaleEpoch);
        }
        let Some(heli) = cv.lifted_by else {
            return Ok(None);
        };
        let hv = self.vehicle(heli).ok_or(WinchError::VehicleNotFound)?;
        if !controls(&hv, player_id, self.driver_inactive(heli)) {
            return Err(WinchError::NotController);
        }
        Ok(self.unlift(vehicle.0))
    }

    // A winch on helicopter `id`, swapped or taken off; a vehicle it carried falls.
    pub(super) fn edit_winch(&mut self, id: u32, winch: Option<Winch>) -> Result<Vec<Send>, VehicleEditError> {
        let v = self.edited(id);
        if !vehicle_models::is_helicopter(v.model) {
            return Err(VehicleEditError::NotHelicopter);
        }
        if v.winch == winch {
            return Ok(Vec::new());
        }
        v.winch = winch;
        let mut out = match self.cargo_of(id).and_then(|c| self.unlift(c)) {
            Some((_, sends)) => sends,
            None => Vec::new(),
        };
        out.extend(self.send_vehicle_params(id, None, 0));
        Ok(out)
    }

    // `VehicleLift` to everyone `vehicle_id` is streamed to. Critical: nothing repeats a lift change.
    pub(super) fn lift_to_streamed(&mut self, vehicle_id: u32, heli: Option<u32>) -> Vec<Send> {
        self.enqueue_to_vehicle_observers(vehicle_id, None, "winch lift", |event_id| Outbound::VehicleLift {
            event_id,
            vehicle_id,
            heli,
        })
    }

    /// What carries `vehicle_id` on the server, to `player_id` alone, if the vehicle is streamed to it: puts back the
    /// copy of a player whose pickup or letting go was refused.
    pub(crate) fn lift_state_to(&mut self, player_id: u32, vehicle_id: u32) -> Option<Send> {
        let heli = self.vehicle(vehicle_id)?.lifted_by;
        let (&addr, c) = self.clients.entry_by_id_mut(player_id)?;
        if !c.player.streamed_vehicles.contains(&vehicle_id) {
            return None;
        }
        let pkt = c.reliable.enqueue_critical(self.now, |event_id| Outbound::VehicleLift {
            event_id,
            vehicle_id,
            heli,
        });
        if pkt.is_none() {
            warn!(from = %addr, "reliable lane overflowed - winch lift not queued, the link is torn down");
        }
        Some(Send::one(addr, pkt?))
    }
}
