//! What a refusable request comes to once the gamemode's handlers ran (ADR 0038, ADR 0064): an allowed one is carried
//! out if its rules still hold, a refused one changes nothing or puts the reporter's copy back. Only the event dispatch
//! calls these.

use tracing::info;

use super::ServerApi;
use crate::event::GameEvent;
use crate::ids::PlayerId;
use crate::protocol::{CONTROL_ENTER_EXIT, CONTROL_FIRE, OCCUPANCY_ENTER};
use crate::sdk::{
    PlayerVehicleChange, RemoteEnterRequest, SatchelDetonateRequest, StealthKillRequest, TrailerHitchRequest,
    VehicleEnterRequest, WinchLiftRequest,
};
use crate::send::Send;

impl ServerApi<'_> {
    /// Hands over an `allowed` RC request that still holds; a refused one changes nothing (the client stops waiting).
    pub(crate) fn resolve_remote_enter(&mut self, request: RemoteEnterRequest, allowed: bool) -> Vec<Send> {
        let RemoteEnterRequest { player, vehicle } = request;
        // Its enter / exit may have been disabled while the request waited.
        let result = if allowed && self.roster.player_control_disabled(player.0, CONTROL_ENTER_EXIT) {
            Err("entering is disabled".to_string())
        } else if allowed {
            self.roster
                .check_remote_enter(player.0, vehicle.0)
                .and_then(|()| self.roster.give_remote(player.0, vehicle.0))
                .map_err(|e| format!("{e:?}"))
        } else {
            Err("refused by a handler".to_string())
        };
        match result {
            Ok(out) => {
                info!("[RC] player {} took RC {}", player.0, vehicle.0);
                out.into_iter().collect()
            }
            Err(e) => {
                info!("[RC] player {} take of RC {} refused: {e}", player.0, vehicle.0);
                Vec::new()
            }
        }
    }

    /// Carries out an `allowed` kill if its rules still hold; a refused one changes nothing but the attacker's cadence.
    pub(crate) fn resolve_stealth_kill(&mut self, request: StealthKillRequest, allowed: bool) -> Vec<Send> {
        let (attacker, victim) = (request.attacker.0, request.victim.0);
        if !allowed {
            info!("[STEALTH] kill by {attacker} of {victim} refused by a handler");
            return Vec::new();
        }
        match self.roster.commit_stealth_kill(attacker, victim, request.victim_token) {
            // Broadcast to both parties and their observers: the attacker needs the confirmation to start its half, and
            // the victim needs the half that kills its ped. The death itself then rides the ordinary
            // DeathReport/PlayerWasted path with the stealth pose the victim's die task carries.
            Ok(kill) => self.roster.broadcast_stealth_kill(&kill).into_iter().collect(),
            Err(reason) => {
                info!("[STEALTH] kill by {attacker} of {victim} dropped after its handlers: {reason:?}");
                Vec::new()
            }
        }
    }

    /// Blows up the satchels of an `allowed` request whose player is still alive with a live satchel; a refused one
    /// changes nothing (the satchels stay, on every copy).
    pub(crate) fn resolve_satchel_detonation(&mut self, request: SatchelDetonateRequest, allowed: bool) -> Vec<Send> {
        let id = request.player;
        if !allowed {
            info!("[SATCHEL] detonation of player {} refused by a handler", id.0);
            return Vec::new();
        }
        if !self.player(id).is_some_and(|p| p.alive) {
            info!("[SATCHEL] detonation of player {} dropped: no longer alive", id.0);
            return Vec::new();
        }
        if self.roster.player_control_disabled(id.0, CONTROL_FIRE) {
            info!("[SATCHEL] detonation of player {} dropped: its fire is disabled", id.0);
            return Vec::new();
        }
        match self.detonate_satchels(id) {
            Ok(sends) => {
                info!("[SATCHEL] player {} detonated", id.0);
                sends
            }
            Err(e) => {
                info!("[SATCHEL] detonation of player {} dropped: {e}", id.0);
                Vec::new()
            }
        }
    }

    /// Applies an `allowed` pickup that still holds; otherwise puts the reporter's copy back to the server's lift.
    pub(crate) fn resolve_winch_lift(&mut self, request: WinchLiftRequest, allowed: bool) -> Vec<Send> {
        let WinchLiftRequest {
            vehicle,
            heli,
            player,
            vehicle_epoch,
            heli_epoch,
        } = request;
        let result = if allowed {
            self.roster
                .check_player_lift(player.0, (vehicle.0, vehicle_epoch), (heli.0, heli_epoch))
                .map_err(|e| format!("{e:?}"))
        } else {
            Err("refused by a handler".to_string())
        };
        let sends = match result {
            Ok(true) => {
                info!(
                    "[VEHICLE] player {} picked vehicle {} up with {}",
                    player.0, vehicle.0, heli.0
                );
                self.roster.lift(vehicle.0, heli.0)
            }
            Ok(false) => Vec::new(),
            Err(e) => {
                info!(
                    "[VEHICLE] player {} pickup of vehicle {} with {} refused: {e}",
                    player.0, vehicle.0, heli.0
                );
                self.roster.lift_state_to(player.0, vehicle.0).into_iter().collect()
            }
        };
        sends.into_iter().collect()
    }

    /// Applies an `allowed` hitch that still holds; otherwise puts the reporter's copy back to the server's link.
    pub(crate) fn resolve_trailer_hitch(&mut self, request: TrailerHitchRequest, allowed: bool) -> Vec<Send> {
        let TrailerHitchRequest {
            trailer,
            tractor,
            player,
            trailer_epoch,
            tractor_epoch,
        } = request;
        let result = if allowed {
            self.roster
                .check_player_hitch(player.0, (trailer.0, trailer_epoch), (tractor.0, tractor_epoch))
                .map_err(|e| format!("{e:?}"))
        } else {
            Err("refused by a handler".to_string())
        };
        let sends = match result {
            Ok(true) => {
                info!(
                    "[VEHICLE] player {} hitched vehicle {} to {}",
                    player.0, trailer.0, tractor.0
                );
                self.roster.hitch(trailer.0, tractor.0, false)
            }
            Ok(false) => Vec::new(),
            Err(e) => {
                info!(
                    "[VEHICLE] player {} hitch of vehicle {} to {} refused: {e}",
                    player.0, trailer.0, tractor.0
                );
                self.roster.trailer_state_to(player.0, trailer.0).into_iter().collect()
            }
        };
        sends.into_iter().collect()
    }

    /// Seats an `allowed` request that still holds (`Roster::seat_player`, for a jack `Roster::jack_vehicle`) and queues
    /// its seat changes; otherwise denies the player.
    pub(crate) fn resolve_vehicle_enter(&mut self, request: VehicleEnterRequest, allowed: bool) -> Vec<Send> {
        let VehicleEnterRequest {
            vehicle,
            player,
            seat,
            jacked,
            epoch,
        } = request;
        // A handler may have respawned the vehicle, switched jacking off or disabled the player's enter / exit meanwhile.
        let respawned = self.roster.vehicle(vehicle.0).is_some_and(|v| v.epoch != epoch);
        let result = match (allowed, jacked) {
            (false, _) => Err("refused by a handler".to_string()),
            _ if respawned => Err("the vehicle respawned".to_string()),
            _ if self.roster.player_control_disabled(player.0, CONTROL_ENTER_EXIT) => {
                Err("entering is disabled".to_string())
            }
            (true, Some(_)) if !self.roster.vehicle_jacking() => Err("jacking is off".to_string()),
            (true, Some(victim)) => self
                .roster
                .jack_vehicle(player.0, vehicle.0, victim.0)
                .map_err(|e| format!("{e:?}")),
            (true, None) => self
                .roster
                .seat_player(player.0, vehicle.0, seat, OCCUPANCY_ENTER, true, false)
                .map(|out| (None, out))
                .map_err(|e| format!("{e:?}")),
        };
        match result {
            Ok((jacked, out)) => {
                match jacked {
                    Some(v) => info!(
                        "[VEHICLE] player {} took vehicle {} from player {v}",
                        player.0, vehicle.0
                    ),
                    None => info!(
                        "[VEHICLE] player {} entered vehicle {} seat {seat}",
                        player.0, vehicle.0
                    ),
                }
                if let Some(v) = jacked {
                    self.roster.push_event(GameEvent::VehicleChange(PlayerVehicleChange {
                        player: PlayerId(v),
                        vehicle,
                        seat: 0,
                        entered: false,
                        other: Some(player),
                    }));
                }
                self.roster.push_event(GameEvent::VehicleChange(PlayerVehicleChange {
                    player,
                    vehicle,
                    seat,
                    entered: true,
                    other: jacked.map(PlayerId),
                }));
                out.into_iter().collect()
            }
            Err(e) => {
                info!(
                    "[VEHICLE] player {} enter vehicle {} seat {seat} denied: {e}",
                    player.0, vehicle.0
                );
                match self.roster.addr_of(player.0) {
                    Some(addr) => self.roster.occupancy_deny(addr, vehicle.0, seat).into_iter().collect(),
                    None => Vec::new(),
                }
            }
        }
    }
}
