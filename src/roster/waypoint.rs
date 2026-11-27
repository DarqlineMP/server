//! The map waypoint of each player: its client reports the one on its map, a resource may set or clear it.

use super::*;
use crate::protocol::waypoint_ok;

// A report this close to the waypoint the server holds is the same one: the client reads back what it was given.
const SAME_WAYPOINT: f32 = 1.0;

/// Why a `PlayerWaypoint` was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WaypointError {
    NotSpawned,
    Value,
    Unchanged,
}

fn same_waypoint(a: Option<[f32; 2]>, b: Option<[f32; 2]>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => (a[0] - b[0]).hypot(a[1] - b[1]) <= SAME_WAYPOINT,
        _ => false,
    }
}

impl Roster {
    /// Takes the waypoint the connection's player has on its map now; a change raises `player_waypoint`, now or, past
    /// the flood budget, from `tell_waypoints`.
    pub(crate) fn accept_waypoint(&mut self, addr: SocketAddr, active: u8, pos: [f32; 2]) -> Result<(), WaypointError> {
        let c = self.clients.get_mut(&addr).ok_or(WaypointError::NotSpawned)?;
        if !c.player.is_spawned() {
            return Err(WaypointError::NotSpawned);
        }
        let waypoint = match active {
            0 => None,
            1 if waypoint_ok(pos) => Some(pos),
            _ => return Err(WaypointError::Value),
        };
        if same_waypoint(c.waypoint, waypoint) {
            return Err(WaypointError::Unchanged);
        }
        c.waypoint = waypoint;
        if let Some(event) = Self::tell_waypoint(c, self.now) {
            self.events.push(self.now, event);
        }
        Ok(())
    }

    /// Raises the `player_waypoint` the flood budget held back, once it allows.
    pub(crate) fn tell_waypoints(&mut self) {
        let now = self.now;
        for c in self.clients.values_mut() {
            if let Some(event) = Self::tell_waypoint(c, now) {
                self.events.push(now, event);
            }
        }
    }

    // The event that brings the resources up to the waypoint the server holds, if it is owed and the budget allows.
    fn tell_waypoint(c: &mut Client, now: Instant) -> Option<GameEvent> {
        if same_waypoint(c.waypoint_told, c.waypoint) || !c.flood.waypoint.allow(now) {
            return None;
        }
        c.waypoint_told = c.waypoint;
        Some(GameEvent::Waypoint(PlayerWaypoint {
            player: PlayerId(c.player.id),
            pos: c.waypoint,
        }))
    }

    /// The waypoint on the player's map as the server knows it; None for an unknown player.
    pub(crate) fn waypoint(&self, id: u32) -> Option<Option<[f32; 2]>> {
        self.clients.by_id(id).map(|c| c.waypoint)
    }

    /// Puts `waypoint` on the player's map, None takes it off. Raises no `player_waypoint`: the caller set it.
    pub(crate) fn set_waypoint(&mut self, id: u32, waypoint: Option<[f32; 2]>) -> Result<Vec<Send>, ReliableSendError> {
        let now = self.now;
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Err(ReliableSendError::PlayerNotFound);
        };
        let pkt = c
            .reliable
            .enqueue(now, |event_id| Outbound::SetWaypoint {
                event_id,
                active: waypoint.is_some(),
                pos: waypoint.unwrap_or_default(),
            })
            .ok_or(ReliableSendError::QueueFull)?;
        c.waypoint = waypoint;
        c.waypoint_told = waypoint;
        Ok(vec![Send::one(addr, pkt)])
    }
}
