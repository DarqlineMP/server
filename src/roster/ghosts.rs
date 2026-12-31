//! Ghost modes (ADR 0135): which players, and what they drive, pass through each other.

use super::towing::MAX_TOW_CHAIN;
use super::*;

/// Whether two ghost modes let their bodies pass through each other.
pub(crate) fn ghosts_pass(a: u32, b: u32) -> bool {
    a == GHOST_EVERYONE || b == GHOST_EVERYONE || (a != GHOST_NONE && a == b)
}

pub(super) fn vehicle_ghost_event(event_id: u32, vehicle_id: u32, ghost: Option<u32>) -> Outbound {
    Outbound::VehicleGhost {
        event_id,
        vehicle_id,
        ghost,
    }
}

impl Roster {
    /// `SetGhost` with store-after-enqueue (others get it in `PlayerTraits`), and the mode of the vehicle the player moves;
    /// nothing for no change.
    pub(crate) fn set_ghost(&mut self, id: u32, ghost: u32) -> Result<Vec<Send>, ReliableSendError> {
        let now = self.now;
        let (&addr, c) = self
            .clients
            .entry_by_id_mut(id)
            .ok_or(ReliableSendError::PlayerNotFound)?;
        if c.player.ghost == ghost {
            return Ok(Vec::new());
        }
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetGhost { event_id, ghost })
            .ok_or(ReliableSendError::QueueFull)?;
        c.player.ghost = ghost;
        c.player.traits_dirty = true;
        let mut out = vec![Send::one(addr, pkt)];
        out.extend(self.sync_vehicle_ghosts());
        Ok(out)
    }

    // The player who moves `v`: its driver, whoever drives it remotely, or the one who moves the vehicle that tows or
    // carries it.
    fn mover_of(&self, v: &Vehicle) -> Option<u32> {
        let mut top = v;
        for _ in 0..=MAX_TOW_CHAIN {
            let Some(above) = top.towed_by.or(top.lifted_by) else {
                break;
            };
            top = self.vehicles.get(above)?;
        }
        top.occupants[0].or(top.remote)
    }

    fn vehicle_ghost(&self, v: &Vehicle) -> Option<u32> {
        let mover = self.mover_of(v)?;
        self.clients.by_id(mover).map(|c| c.player.ghost)
    }

    /// Whether the bodies of two players pass through each other: a seated player's body is its vehicle, solid for
    /// everyone while nobody moves it.
    pub(super) fn passes_through(&self, a: u32, b: u32) -> bool {
        let body = |id: u32| match self.vehicle_seat_of(id) {
            Some((vehicle, _)) => self.vehicles.get(vehicle).and_then(|v| self.vehicle_ghost(v)),
            None => self.clients.by_id(id).map(|c| c.player.ghost),
        };
        matches!((body(a), body(b)), (Some(a), Some(b)) if ghosts_pass(a, b))
    }

    /// Gives every vehicle the ghost mode of the player who moves it and tells its viewers of a change. Runs with every
    /// streaming pass, which follows every change of seat, remote driver, tow link and winch.
    pub(super) fn sync_vehicle_ghosts(&mut self) -> Vec<Send> {
        let changed: Vec<(u32, Option<u32>)> = self
            .vehicles
            .iter()
            .map(|v| (v, self.vehicle_ghost(v)))
            .filter(|(v, ghost)| v.ghost != *ghost)
            .map(|(v, ghost)| (v.id, ghost))
            .collect();
        let mut out = Vec::new();
        for (id, ghost) in changed {
            if let Some(v) = self.vehicles.get_mut(id) {
                v.ghost = ghost;
            }
            out.extend(
                self.enqueue_to_vehicle_observers(id, None, "vehicle ghost mode", |event_id| {
                    vehicle_ghost_event(event_id, id, ghost)
                }),
            );
        }
        out
    }
}
