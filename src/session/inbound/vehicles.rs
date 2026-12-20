//! Admission of the vehicle packets: entering and leaving, frames, damage, controls and towing.

use std::net::SocketAddr;

use tracing::{debug, info};

use super::{Dropped, Handled};
use crate::event::GameEvent;
use crate::event::{
    PlayerRemoteExit, PlayerVehicleChange, RemoteEnterRequest, RemoteExitReason, TrailerHitchRequest, TrailerUnhitch,
    VehicleControlRequest, VehicleDamageChange, VehicleDeath, VehicleDeathCause, VehicleEnterRequest, WinchLiftRequest,
    WinchRelease,
};
use crate::ids::{PlayerId, VehicleId};
use crate::protocol::{CONTROL_ENTER_EXIT, Outbound, VehicleDamageStatus, VehicleState};
use crate::roster::{Flood, FrameSubject};
use crate::session::{Send, Session};

impl Session {
    pub(super) fn vehicle_enter(&mut self, from: SocketAddr, event_id: u32, vehicle_id: u32, seat: u8) -> Handled {
        let Some(delivery) = self.roster.accept_vehicle_request(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver || !self.roster.allow(from, Flood::Vehicle) {
            return Ok(sends);
        }
        if self.roster.player_frozen(delivery.player_id) {
            debug!(
                "[VEHICLE] player {} enter vehicle {vehicle_id} seat {seat} denied: frozen",
                delivery.player_id
            );
            sends.extend(self.deny_vehicle_enter(from, vehicle_id, seat));
            return Ok(sends);
        }
        if self
            .roster
            .player_control_disabled(delivery.player_id, CONTROL_ENTER_EXIT)
        {
            debug!(
                "[VEHICLE] player {} enter vehicle {vehicle_id} seat {seat} denied: entering is disabled",
                delivery.player_id
            );
            sends.extend(self.deny_vehicle_enter(from, vehicle_id, seat));
            return Ok(sends);
        }
        // Before the jack: cuffed hands neither pull a driver out nor drive.
        if seat == 0 && self.roster.player_cuffed(delivery.player_id) {
            debug!(
                "[VEHICLE] player {} enter vehicle {vehicle_id} seat 0 denied: cuffed",
                delivery.player_id
            );
            sends.extend(self.deny_vehicle_enter(from, vehicle_id, seat));
            return Ok(sends);
        }
        match self.roster.jack_target(delivery.player_id, vehicle_id, seat) {
            Ok(Some(victim)) if self.roster.vehicle_jacking() => {
                self.roster.push_event(GameEvent::VehicleEnter(VehicleEnterRequest {
                    vehicle: VehicleId(vehicle_id),
                    player: PlayerId(delivery.player_id),
                    seat,
                    jacked: Some(PlayerId(victim)),
                    epoch: self.roster.vehicle(vehicle_id).map_or(0, |v| v.epoch),
                }));
                return Ok(sends);
            }
            Ok(Some(_)) => {
                debug!(
                    "[VEHICLE] player {} jack of vehicle {vehicle_id} denied: jacking is off",
                    delivery.player_id
                );
                sends.extend(self.deny_vehicle_enter(from, vehicle_id, seat));
                return Ok(sends);
            }
            Err(e) => {
                debug!(
                    "[VEHICLE] player {} jack of vehicle {vehicle_id} denied: {e:?}",
                    delivery.player_id
                );
                sends.extend(self.deny_vehicle_enter(from, vehicle_id, seat));
                return Ok(sends);
            }
            Ok(None) => {}
        }
        // A seat it may take waits for the resource host (`vehicle_start_enter`); the rest is denied at once.
        match self.roster.check_enter(delivery.player_id, vehicle_id, seat) {
            Ok(()) => self.roster.push_event(GameEvent::VehicleEnter(VehicleEnterRequest {
                vehicle: VehicleId(vehicle_id),
                player: PlayerId(delivery.player_id),
                seat,
                jacked: None,
                epoch: self.roster.vehicle(vehicle_id).map_or(0, |v| v.epoch),
            })),
            Err(e) => {
                debug!(
                    "[VEHICLE] player {} enter vehicle {vehicle_id} seat {seat} denied: {e:?}",
                    delivery.player_id
                );
                sends.extend(self.deny_vehicle_enter(from, vehicle_id, seat));
            }
        }
        Ok(sends)
    }

    pub(super) fn vehicle_frame(
        &mut self,
        from: SocketAddr,
        seq: u32,
        vehicle_id: u32,
        mut state: VehicleState,
    ) -> Handled {
        // Unreliable driver state, the vehicle analogue of PlayerSync: validate() checks the
        // token and refreshes liveness; the roster accepts it only from the vehicle's seat-0 player.
        let (sender_id, player_token) = {
            let Some(client) = self.roster.validate(from) else {
                return Err(Dropped::NoSession);
            };
            if !client.player.is_spawned() || !client.player.is_alive() {
                return Ok(vec![]);
            }
            (client.player.id, client.conn.token())
        };
        let accepted = match self.roster.accept_vehicle_frame(sender_id, vehicle_id, seq, &mut state) {
            Ok(accepted) => accepted,
            Err(e) => return Err(Dropped::ignored(format!("for vehicle {vehicle_id}: {e:?}"))),
        };
        self.roster.update_vehicle_crossings_of(vehicle_id);
        if accepted.derailed {
            info!("[TRAIN] vehicle {vehicle_id} derailed by player {sender_id}");
        }
        let mut sends: Vec<Send> = accepted.sends.into_iter().collect();
        // Past its range the frame goes nowhere: its driver has just lost it.
        if let Some((driver, out)) = self.roster.release_remote_out_of_range(vehicle_id) {
            info!("[RC] player {driver} lost RC {vehicle_id}: out of range");
            self.roster.push_event(GameEvent::RemoteExit(PlayerRemoteExit {
                player: PlayerId(driver),
                vehicle: VehicleId(vehicle_id),
                reason: RemoteExitReason::Range,
            }));
            sends.extend(out);
            return Ok(sends);
        }
        let to = self.roster.frame_viewers(
            FrameSubject::Vehicle(vehicle_id),
            Some(sender_id),
            state.pos,
            accepted.relay_seq,
            false,
        );
        if !to.is_empty() {
            sends.push(Send {
                to,
                packet: Outbound::RemoteVehicleFrame {
                    source_id: sender_id,
                    source_token: player_token,
                    seq: accepted.relay_seq,
                    vehicle_id,
                    state,
                },
            });
        }
        Ok(sends)
    }

    pub(super) fn vehicle_exit(&mut self, from: SocketAddr, event_id: u32, vehicle_id: u32) -> Handled {
        let Some(delivery) = self.roster.accept_vehicle_request(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Only an exit from the vehicle the sender actually holds a seat in counts; a stale or duplicate exit
        // (already freed by death, a server removal or a deny) is a no-op.
        if delivery.deliver
            && self.roster.allow(from, Flood::Vehicle)
            && self.roster.vehicle_seat_of(delivery.player_id).map(|(v, _)| v) == Some(vehicle_id)
            && let Some((vehicle_id, seat, out)) = self.roster.vacate_player(delivery.player_id)
        {
            info!(
                "[VEHICLE] player {} exited vehicle {vehicle_id} seat {seat}",
                delivery.player_id
            );
            // A dead client sends no exit: this one got out alive, so the explosion of that vehicle did not kill
            // it, even when the explosion was accepted first.
            self.roster.clear_vehicle_kill(delivery.player_id);
            self.roster.push_event(GameEvent::VehicleChange(PlayerVehicleChange {
                player: PlayerId(delivery.player_id),
                vehicle: VehicleId(vehicle_id),
                seat,
                entered: false,
                other: None,
            }));
            sends.extend(out);
        }
        Ok(sends)
    }

    pub(super) fn vehicle_remote_exit(&mut self, from: SocketAddr, event_id: u32, vehicle_id: u32) -> Handled {
        let Some(delivery) = self.roster.accept_vehicle_request(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        // Only the RC the sender drives now; a stale exit (already taken back) is a no-op.
        if delivery.deliver
            && self.roster.allow(from, Flood::Vehicle)
            && self.roster.remote_vehicle_of(delivery.player_id) == Some(vehicle_id)
            && let Some((vehicle_id, out)) = self.roster.release_remote(delivery.player_id)
        {
            info!("[RC] player {} left RC {vehicle_id}", delivery.player_id);
            self.roster.push_event(GameEvent::RemoteExit(PlayerRemoteExit {
                player: PlayerId(delivery.player_id),
                vehicle: VehicleId(vehicle_id),
                reason: RemoteExitReason::Exit,
            }));
            sends.extend(out);
        }
        Ok(sends)
    }

    pub(super) fn vehicle_remote_enter(&mut self, from: SocketAddr, event_id: u32, vehicle_id: u32) -> Handled {
        let Some(delivery) = self.roster.accept_vehicle_request(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        if delivery.deliver
            && self.roster.allow(from, Flood::Vehicle)
            && !self.roster.player_frozen(delivery.player_id)
            && !self
                .roster
                .player_control_disabled(delivery.player_id, CONTROL_ENTER_EXIT)
        {
            match self.roster.check_remote_enter(delivery.player_id, vehicle_id) {
                Ok(()) => self.roster.push_event(GameEvent::RemoteEnter(RemoteEnterRequest {
                    player: PlayerId(delivery.player_id),
                    vehicle: VehicleId(vehicle_id),
                })),
                Err(e) => debug!(
                    "[RC] player {} take of RC {vehicle_id} refused: {e:?}",
                    delivery.player_id
                ),
            }
        }
        Ok(vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })])
    }

    pub(super) fn vehicle_explode(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        vehicle_id: u32,
        epoch: u8,
        cause: u8,
        attacker: Option<(u32, u32)>,
    ) -> Handled {
        // The controlling player's copy blew up or drowned, same C->S reliable lane as
        // enter/exit.
        let Some(delivery) = self.roster.accept_vehicle_request(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver {
            return Ok(sends);
        }
        match self
            .roster
            .accept_vehicle_explode(delivery.player_id, vehicle_id, epoch, cause, attacker)
        {
            Ok(out) => {
                let cause = if cause == crate::protocol::VEHICLE_DEATH_DROWNED {
                    VehicleDeathCause::Drowned
                } else {
                    VehicleDeathCause::Exploded
                };
                info!(
                    "[VEHICLE] vehicle {vehicle_id} {} (reported by player {}, killer {:?})",
                    if cause == VehicleDeathCause::Drowned {
                        "drowned"
                    } else {
                        "blew up"
                    },
                    delivery.player_id,
                    out.killer
                );
                self.roster.push_event(GameEvent::VehicleDeath(VehicleDeath {
                    vehicle: VehicleId(vehicle_id),
                    cause,
                    killer: out.killer.map(PlayerId),
                }));
                sends.extend(out.sends);
            }
            Err(e) => debug!(%from, vehicle_id, epoch, ?e, "VehicleExplode dropped"),
        }
        Ok(sends)
    }

    pub(super) fn vehicle_damage(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        vehicle_id: u32,
        epoch: u8,
        status: VehicleDamageStatus,
        damage_rev: u16,
    ) -> Handled {
        // The controlling player's damage status changed, same C->S reliable lane.
        let Some(delivery) = self.roster.accept_vehicle_request(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver || !self.roster.allow(from, Flood::Vehicle) {
            return Ok(sends);
        }
        match self
            .roster
            .accept_vehicle_damage(delivery.player_id, vehicle_id, epoch, status, damage_rev)
        {
            Ok((out, changed)) => {
                if changed {
                    self.roster.push_event(GameEvent::VehicleDamage(VehicleDamageChange {
                        vehicle: VehicleId(vehicle_id),
                        player: PlayerId(delivery.player_id),
                    }));
                }
                sends.extend(out);
            }
            Err(e) => debug!(%from, vehicle_id, epoch, ?e, "VehicleDamage dropped"),
        }
        Ok(sends)
    }

    pub(super) fn vehicle_control(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        vehicle_id: u32,
        control: u8,
        value: bool,
    ) -> Handled {
        // A driver's engine / lights / lock key, same C->S reliable lane as enter/exit.
        let Some(delivery) = self.roster.accept_vehicle_request(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if delivery.deliver && self.roster.allow(from, Flood::Vehicle) && !self.roster.player_frozen(delivery.player_id)
        {
            match self
                .roster
                .accept_vehicle_control(delivery.player_id, vehicle_id, control)
            {
                Ok(param) => self.roster.push_event(GameEvent::VehicleControl(VehicleControlRequest {
                    vehicle: VehicleId(vehicle_id),
                    player: PlayerId(delivery.player_id),
                    param,
                    on: value,
                })),
                Err(e) => debug!(%from, vehicle_id, control, ?e, "VehicleControl dropped"),
            }
        }
        Ok(sends)
    }

    pub(super) fn vehicle_tow(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        trailer: (u32, u8),
        tractor: Option<(u32, u8)>,
    ) -> Handled {
        // The controller of a tractor hitched or unhitched on its copy, same C->S reliable lane as enter/exit.
        let Some(delivery) = self.roster.accept_vehicle_request(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver {
            return Ok(sends);
        }
        let player = delivery.player_id;
        if !self.roster.allow(from, Flood::Vehicle) {
            // Dropped, but its copy goes back to the server's link like a refused report's.
            sends.extend(self.roster.trailer_state_to(player, trailer.0));
            return Ok(sends);
        }
        let refused = match tractor {
            Some(tractor) => match self.roster.check_player_hitch(player, trailer, tractor) {
                Ok(fresh) => {
                    if fresh {
                        self.roster.push_event(GameEvent::TrailerHitch(TrailerHitchRequest {
                            trailer: VehicleId(trailer.0),
                            tractor: VehicleId(tractor.0),
                            player: PlayerId(player),
                            trailer_epoch: trailer.1,
                            tractor_epoch: tractor.1,
                        }));
                    }
                    None
                }
                Err(e) => Some(e),
            },
            None => match self.roster.accept_player_unhitch(player, trailer) {
                Ok(Some((tractor, out))) => {
                    info!(
                        "[VEHICLE] player {player} unhitched vehicle {} from {tractor}",
                        trailer.0
                    );
                    self.roster.push_event(GameEvent::TrailerUnhitch(TrailerUnhitch {
                        trailer: VehicleId(trailer.0),
                        tractor: VehicleId(tractor),
                        player: PlayerId(player),
                    }));
                    sends.extend(out);
                    None
                }
                Ok(None) => None,
                Err(e) => Some(e),
            },
        };
        if let Some(e) = refused {
            debug!(%from, ?trailer, ?tractor, ?e, "VehicleTow refused");
            // Its copy goes back to the server's link.
            sends.extend(self.roster.trailer_state_to(player, trailer.0));
        }
        Ok(sends)
    }

    pub(super) fn vehicle_winch(
        &mut self,
        from: SocketAddr,
        event_id: u32,
        vehicle: (u32, u8),
        heli: Option<(u32, u8)>,
    ) -> Handled {
        // The controller of a helicopter picked up or let go on its copy, same C->S reliable lane as enter/exit.
        let Some(delivery) = self.roster.accept_vehicle_request(from, event_id) else {
            return Err(Dropped::NoSession);
        };
        let mut sends = vec![Send::one(from, Outbound::ServerAck { ack: delivery.ack })];
        if !delivery.deliver {
            return Ok(sends);
        }
        let player = delivery.player_id;
        if !self.roster.allow(from, Flood::Vehicle) {
            // Dropped, but its copy goes back to the server's lift like a refused report's.
            sends.extend(self.roster.lift_state_to(player, vehicle.0));
            return Ok(sends);
        }
        let refused = match heli {
            Some(heli) => match self.roster.check_player_lift(player, vehicle, heli) {
                Ok(fresh) => {
                    if fresh {
                        self.roster.push_event(GameEvent::WinchLift(WinchLiftRequest {
                            vehicle: VehicleId(vehicle.0),
                            heli: VehicleId(heli.0),
                            player: PlayerId(player),
                            vehicle_epoch: vehicle.1,
                            heli_epoch: heli.1,
                        }));
                    }
                    None
                }
                Err(e) => Some(e),
            },
            None => match self.roster.accept_player_unlift(player, vehicle) {
                Ok(Some((heli, out))) => {
                    info!("[VEHICLE] player {player} let vehicle {} go from {heli}", vehicle.0);
                    self.roster.push_event(GameEvent::WinchRelease(WinchRelease {
                        vehicle: VehicleId(vehicle.0),
                        heli: VehicleId(heli),
                        player: PlayerId(player),
                    }));
                    sends.extend(out);
                    None
                }
                Ok(None) => None,
                Err(e) => Some(e),
            },
        };
        if let Some(e) = refused {
            debug!(%from, ?vehicle, ?heli, ?e, "VehicleWinch refused");
            // Its copy goes back to the server's lift.
            sends.extend(self.roster.lift_state_to(player, vehicle.0));
        }
        Ok(sends)
    }
}
