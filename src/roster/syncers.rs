//! Who simulates each vehicle: syncers and remote-controlled vehicles.

use super::*;

// A vehicle without a driver keeps its syncer while the syncer is within this distance; farther,
// the vehicle is handed to the nearest player within it.
const VEHICLE_SYNCER_DISTANCE: f32 = 130.0;

// How far an RC may get from its driver's body by default, and the most the gamemode may allow: the RC stays streamed to
// its driver, whose stream follows the body (VEHICLE_STREAM_DISTANCE), with room for the lag of both positions.
pub(crate) const RC_DEFAULT_RANGE: f32 = 150.0;
pub(crate) const RC_MAX_RANGE: f32 = 180.0;
// A player takes an RC by its key a few meters from it; the rest covers movement since the last states reached the server.
const RC_ENTER_DISTANCE: f32 = 10.0;

impl Roster {
    /// Syncer rule per vehicle: none while driven by a player not paused; else whoever drives it remotely (an RC); else
    /// the controller of its tractor or of the helicopter carrying it; else its first passenger; else the current
    /// syncer while within VEHICLE_SYNCER_DISTANCE; else the nearest spawned player it is streamed to within that distance.
    /// A paused player never syncs. A start that can't be enqueued leaves no syncer, retried next reconcile.
    pub(super) fn reconcile_syncers(&mut self, now: Instant, out: &mut Vec<Send>) {
        // Tractors before their trailers and helicopters before their cargo: a towed or carried vehicle's syncer is the
        // controller of what moves it, as just decided. A tow link and a winch never share a vehicle (`check_hitch`,
        // `check_lift`), so a helicopter's cargo comes right after it.
        let mut order: Vec<usize> = (0..self.vehicles.len()).collect();
        order.sort_by_key(|&i| {
            let v = &self.vehicles[i];
            self.tow_chain(v.id).len() + usize::from(v.lifted_by.is_some())
        });
        for i in order {
            let v = self.vehicles[i];
            let desired = self.desired_syncer(&v);
            if desired == v.syncer {
                continue;
            }
            if let Some(old) = v.syncer {
                self.send_syncer(old, v.id, false, now, out);
            }
            let syncer = desired.filter(|&new| self.send_syncer(new, v.id, true, now, out));
            self.vehicles[i].syncer = syncer;
            if syncer != v.syncer {
                self.push_syncer_change(v.id, syncer, v.syncer);
            }
        }
        self.drop_stale_wheel_sources();
    }

    // One syncer change per vehicle and step: its first previous and its last syncer; a vehicle back with the syncer it
    // had in the step raises none. A change of a step before, still waiting, stays as it was.
    pub(super) fn push_syncer_change(&mut self, vehicle: u32, syncer: Option<u32>, previous: Option<u32>) {
        let (vehicle, syncer, previous) = (VehicleId(vehicle), syncer.map(PlayerId), previous.map(PlayerId));
        let of_vehicle = |e: &GameEvent| matches!(e, GameEvent::VehicleSyncer(c) if c.vehicle == vehicle);
        let Some(GameEvent::VehicleSyncer(change)) = self.events.last_of_step(self.now, of_vehicle) else {
            self.events.push(
                self.now,
                GameEvent::VehicleSyncer(VehicleSyncerChange {
                    vehicle,
                    syncer,
                    previous,
                }),
            );
            return;
        };
        change.syncer = syncer;
        if change.syncer == change.previous {
            self.events.remove_last_of_step(self.now, of_vehicle);
        }
    }

    pub(super) fn desired_syncer(&self, v: &Vehicle) -> Option<u32> {
        if v.occupants[0].is_some_and(|d| !self.player_inactive(d)) {
            return None;
        }
        let connected = |id: u32| {
            self.clients
                .by_id(id)
                .is_some_and(|c| !c.player.inactive() && c.player.is_alive())
        };
        // An RC is synced by whoever drives it remotely, however far its body stands.
        if let Some(driver) = v
            .remote
            .filter(|&id| connected(id) && self.is_vehicle_streamed(id, v.id))
        {
            return Some(driver);
        }
        // A towed vehicle moves with its tractor, a carried one with the helicopter, so their controller drives both
        // copies.
        if let Some(mover) = v.towed_by.or(v.lifted_by) {
            return self
                .vehicle(mover)
                .and_then(|t| self.controller(&t))
                .filter(|&id| connected(id) && self.is_vehicle_streamed(id, v.id));
        }
        if let Some(passenger) = v.occupants[1..].iter().flatten().copied().find(|&id| connected(id)) {
            return Some(passenger);
        }
        let r2 = VEHICLE_SYNCER_DISTANCE * VEHICLE_SYNCER_DISTANCE;
        let dist2 = |c: &Client| (0..3).map(|i| (c.player.last_pos[i] - v.pos[i]).powi(2)).sum::<f32>();
        // Its viewers rather than every client: the vehicle is streamed to each candidate.
        let candidates = || {
            let viewers = self.viewers.of_vehicle(v.id);
            viewers.iter().filter_map(|id| self.clients.by_id(id)).filter(|c| {
                c.player.is_spawned()
                    && c.player.is_alive()
                    && !c.player.inactive()
                    && !c.player.is_hidden() // nobody could see what moves the vehicle
                    && c.player.scope == v.scope // the streamed set may lag a scope change
                    && c.player.streamed_vehicles.contains(&v.id)
                    && dist2(c) <= r2
            })
        };
        if let Some(current) = v.syncer.filter(|&s| candidates().any(|c| c.player.id == s)) {
            return Some(current);
        }
        candidates()
            .min_by(|a, b| dist2(a).total_cmp(&dist2(b)))
            .map(|c| c.player.id)
    }

    // The player whose copy of `v` is the authority (see `controls`).
    pub(super) fn controller(&self, v: &Vehicle) -> Option<u32> {
        match v.occupants[0] {
            Some(driver) if !self.player_inactive(driver) => Some(driver),
            _ => v.syncer,
        }
    }

    // Enqueues `VehicleSyncer` to `player_id` (critical: a lost stop would leave it syncing); false when it is not
    // connected or its reliable lane overflowed.
    pub(super) fn send_syncer(
        &mut self,
        player_id: u32,
        vehicle_id: u32,
        active: bool,
        now: Instant,
        out: &mut Vec<Send>,
    ) -> bool {
        let Some((&addr, c)) = self.clients.entry_by_id_mut(player_id) else {
            return false;
        };
        match c.reliable.enqueue_critical(now, |event_id| Outbound::VehicleSyncer {
            event_id,
            vehicle_id,
            active,
        }) {
            Some(pkt) => {
                out.push(Send::one(addr, pkt));
                true
            }
            None => {
                warn!(from = %addr, "reliable lane overflowed - vehicle syncer change not queued, the link is torn down");
                false
            }
        }
    }

    /// The RC player `player_id` drives remotely, if any.
    pub(crate) fn remote_vehicle_of(&self, player_id: u32) -> Option<u32> {
        self.vehicles.remote_of(player_id)
    }

    /// Hands RC `vehicle_id` to `player_id` to drive remotely (any RC it drove before is let go). The player stands on
    /// foot, alive, in the RC's scope, within the RC range of it and has it streamed; nobody else drives it.
    pub(crate) fn give_remote(&mut self, player_id: u32, vehicle_id: u32) -> Result<Vec<Send>, RemoteError> {
        self.flush_stream_batch(); // the player must have the RC streamed
        if self.check_remote(player_id, vehicle_id, self.rc_range)? {
            return Ok(Vec::new());
        }
        let detonation = self.vehicle(vehicle_id).is_some_and(|v| v.rc_detonates());
        let mut out = self.release_remote(player_id).map(|(_, out)| out).unwrap_or_default();
        // A driven RC is not carried.
        if let Some((_, unlifted)) = self.unlift(vehicle_id) {
            out.extend(unlifted);
        }
        let now = self.now;
        if !self.send_remote(player_id, Some(vehicle_id), detonation, now, &mut out) {
            return Err(RemoteError::QueueFull);
        }
        self.vehicles.set_remote(vehicle_id, Some(player_id), now);
        out.extend(self.reconcile_streaming());
        Ok(out)
    }

    /// Whether `player_id` may take RC `vehicle_id` by its key: as `give_remote` allows, within a few meters of it, not
    /// locked, and while the player drives no RC.
    pub(crate) fn check_remote_enter(&self, player_id: u32, vehicle_id: u32) -> Result<(), RemoteError> {
        if self.check_remote(player_id, vehicle_id, RC_ENTER_DISTANCE)? || self.remote_vehicle_of(player_id).is_some() {
            return Err(RemoteError::Driving);
        }
        if self.vehicle(vehicle_id).is_some_and(|v| self.locked_for(&v, player_id)) {
            return Err(RemoteError::Locked);
        }
        Ok(())
    }

    // Whether `player_id` may drive RC `vehicle_id` from within `reach` of it: true when it drives it already.
    pub(super) fn check_remote(&self, player_id: u32, vehicle_id: u32, reach: f32) -> Result<bool, RemoteError> {
        let c = self.clients.by_id(player_id).ok_or(RemoteError::PlayerNotFound)?;
        let v = self.vehicle(vehicle_id).ok_or(RemoteError::VehicleNotFound)?;
        if !vehicle_models::is_rc(v.model) {
            return Err(RemoteError::NotRc);
        }
        if !c.player.is_spawned() || !c.player.is_alive() {
            return Err(RemoteError::PlayerNotAlive);
        }
        if c.player.cuffed() {
            return Err(RemoteError::Cuffed);
        }
        if v.wrecked {
            return Err(RemoteError::VehicleWrecked);
        }
        if c.player.scope != v.scope {
            return Err(RemoteError::OtherScope);
        }
        if dist2(c.player.last_pos, v.pos) > reach * reach {
            return Err(RemoteError::TooFar);
        }
        if !c.player.streamed_vehicles.contains(&vehicle_id) {
            return Err(RemoteError::NotStreamed);
        }
        if self.vehicle_seat_of(player_id).is_some() {
            return Err(RemoteError::InVehicle);
        }
        match v.remote {
            Some(other) if other != player_id => Err(RemoteError::Taken),
            Some(_) => Ok(true),
            None => Ok(false),
        }
    }

    /// Takes back the RC `player_id` drives remotely: its id and the sends, None when it drives none.
    pub(crate) fn release_remote(&mut self, player_id: u32) -> Option<(u32, Vec<Send>)> {
        let vehicle_id = self.remote_vehicle_of(player_id)?;
        self.vehicles.set_remote(vehicle_id, None, self.now);
        let mut out = Vec::new();
        self.send_remote(player_id, None, false, self.now, &mut out);
        out.extend(self.reconcile_streaming());
        Some((vehicle_id, out))
    }

    // Takes back the RC `player_id` drives, without a streaming pass (its caller makes one).
    pub(super) fn release_remote_vehicle_of(&mut self, player_id: u32) -> Vec<Send> {
        self.remote_vehicle_of(player_id)
            .map(|vehicle_id| self.release_remote_vehicle(vehicle_id))
            .unwrap_or_default()
    }

    // Takes RC `vehicle_id` back from whoever drives it, without a streaming pass (its caller makes one).
    pub(super) fn release_remote_vehicle(&mut self, vehicle_id: u32) -> Vec<Send> {
        let mut out = Vec::new();
        if let Some(driver) = self.vehicles.get(vehicle_id).and_then(|v| v.remote) {
            self.vehicles.set_remote(vehicle_id, None, self.now);
            self.send_remote(driver, None, false, self.now, &mut out);
        }
        out
    }

    /// Whether the fire key and a crash blow RC `vehicle_id` up; its driver takes the change at once (none while the RC
    /// is damage-proof). None if no such vehicle.
    pub(crate) fn set_rc_detonation(&mut self, vehicle_id: u32, on: bool) -> Option<Vec<Send>> {
        let v = self.vehicles.get_mut(vehicle_id)?;
        let mut out = Vec::new();
        let before = v.rc_detonates();
        v.rc_detonation = on;
        let detonates = v.rc_detonates();
        if let (Some(driver), true) = (v.remote, detonates != before) {
            self.send_remote(driver, Some(vehicle_id), detonates, self.now, &mut out);
        }
        Some(out)
    }

    pub(crate) fn rc_range(&self) -> f32 {
        self.rc_range
    }

    /// Clamped to RC_MAX_RANGE; RCs farther than the new range are taken back by their next frame.
    pub(crate) fn set_rc_range(&mut self, range: f32) {
        self.rc_range = range.clamp(0.0, RC_MAX_RANGE);
    }

    /// Takes RC `vehicle_id` back from its driver when it got farther from the driver's body than the RC range: the
    /// driver and the sends, None while in range (or nobody drives it).
    pub(crate) fn release_remote_out_of_range(&mut self, vehicle_id: u32) -> Option<(u32, Vec<Send>)> {
        let v = self.vehicles.get(vehicle_id)?;
        let (driver, pos) = (v.remote?, v.pos);
        let body = self.clients.by_id(driver)?.player.last_pos;
        if dist2(body, pos) <= self.rc_range * self.rc_range {
            return None;
        }
        self.release_remote(driver).map(|(_, out)| (driver, out))
    }

    // Enqueues `VehicleRemote` to `player_id` (critical: a lost release would leave its game driving a vehicle it no longer
    // syncs); false when it is not connected or its reliable lane overflowed.
    pub(super) fn send_remote(
        &mut self,
        player_id: u32,
        vehicle_id: Option<u32>,
        detonation: bool,
        now: Instant,
        out: &mut Vec<Send>,
    ) -> bool {
        let Some((&addr, c)) = self.clients.entry_by_id_mut(player_id) else {
            return false;
        };
        match c.reliable.enqueue_critical(now, |event_id| Outbound::VehicleRemote {
            event_id,
            vehicle_id,
            detonation,
        }) {
            Some(pkt) => {
                out.push(Send::one(addr, pkt));
                true
            }
            None => {
                warn!(from = %addr, "reliable lane overflowed - vehicle remote change not queued, the link is torn down");
                false
            }
        }
    }

    /// The player syncing vehicle `vehicle_id` while it has no driver.
    #[cfg(test)]
    pub(crate) fn vehicle_syncer(&self, vehicle_id: u32) -> Option<u32> {
        self.vehicle(vehicle_id)?.syncer
    }
}
