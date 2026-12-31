//! Players going through the game's interior entrances (ADR 0141): who walked into a marker, whether it may go through,
//! and the way it takes. `sdk::entrances` asks the gamemode and moves it.

use super::*;
use crate::entrances::{Entrances, Passage};
use crate::event::EntranceUse;

impl Roster {
    pub(crate) fn entrance_open(&self, entrance: u16) -> bool {
        self.world_elements.entrances.is_open(entrance)
    }

    /// Opens or shuts entrances for everyone; their markers follow.
    pub(crate) fn set_entrances_open(&mut self, entrances: &[u16], open: bool) -> Vec<Send> {
        for &entrance in entrances {
            self.world_elements.set_entrance_open(entrance, open);
        }
        self.reconcile_streaming()
    }

    // Asks the gamemode about a player who walked into the marker of an entrance, once until it steps out of that marker.
    // One who may not go through yet (in a vehicle, held in place) is asked about as soon as it may.
    pub(super) fn update_entrance_of(&mut self, id: u32) {
        let Some(c) = self.clients.by_id(id) else {
            return;
        };
        let interior = c.player.scope.interior;
        // One not in the world yet stands where its spawn put it, which may be in a marker.
        if !c.player.in_world() {
            self.world_elements.entrances.forget_put(id, interior);
            return;
        }
        if interior == 0 {
            self.world_elements.entrances.forget_indoors(id);
        }
        let here = self.entrance_passages(id);
        let may = !here.is_empty() && self.may_use_entrance(id);
        let now = self.now;
        let Some(c) = self.clients.by_id_mut(id) else {
            return;
        };
        let pos = c.player.reach_pos();
        let Some(held) = &mut c.player.entrances_held else {
            // Those shut now too: one that opens under it later must not pull it in.
            c.player.entrances_held = Some(Entrances::standing_at(pos, interior).collect());
            return;
        };
        // An entrance shut and opened again does not ask again about a player who never stepped out.
        if !held.is_empty() {
            let standing: Vec<u32> = Entrances::standing_at(pos, interior).collect();
            held.retain(|marker| standing.contains(marker));
        }
        let Some(&(marker, passage)) = here.iter().find(|(marker, _)| !held.contains(marker)) else {
            return;
        };
        // Each request wakes Lua, as a crossing does.
        if !may || !c.flood.checkpoint.allow(now) {
            return;
        }
        held.push(marker);
        let request = EntranceUse {
            player: PlayerId(id),
            token: c.conn.token,
            passage,
        };
        self.push_event(GameEvent::EntranceUse(request));
    }

    // The entrance markers the player stands in and where each leads it, but for those out of its world bounds: it would
    // land at their edge instead.
    fn entrance_passages(&self, id: u32) -> Vec<(u32, Passage)> {
        let Some(c) = self.clients.by_id(id) else {
            return Vec::new();
        };
        let scope = c.player.scope;
        if !c.player.in_world() || scope.instance != 0 {
            return Vec::new();
        }
        self.world_elements
            .entrances
            .passages_at(id, c.player.reach_pos(), scope.interior)
            .filter(|(_, passage)| c.player.world_bounds_allow(passage.to().landing))
            .collect()
    }

    // On foot, in control of its body and behind its own camera.
    fn may_use_entrance(&self, id: u32) -> bool {
        self.clients.by_id(id).is_some_and(|c| {
            c.player.takes_teleport()
                && !c.player.frozen
                && c.player.edit.is_none()
                && c.player.camera == Camera::Own
                && self.vehicle_seat_of(id).is_none()
                && self.remote_vehicle_of(id).is_none()
        })
    }

    /// Whether the player of the request still stands where it asked and may go through. One the server put somewhere
    /// since then does not, even into the same marker.
    pub(crate) fn entrance_use_holds(&self, request: &EntranceUse) -> bool {
        let id = request.player.0;
        let Some(c) = self.clients.by_id(id).filter(|c| c.conn.token == request.token) else {
            return false;
        };
        let asked = |marker: &u32| {
            c.player
                .entrances_held
                .as_ref()
                .is_some_and(|held| held.contains(marker))
        };
        self.entrance_passages(id)
            .iter()
            .any(|(marker, passage)| *passage == request.passage && asked(marker))
            && self.may_use_entrance(id)
    }

    /// Puts the player through the entrance, to the other door. An error leaves it where it is, to be asked about again.
    pub(crate) fn go_through(&mut self, id: u32, passage: Passage) -> Result<Vec<Send>, ReliableSendError> {
        let door = passage.to();
        let moved = self.teleport(id, door.landing, door.heading, door.interior, false, Some(passage));
        if moved.is_err() {
            let here = self.entrance_passages(id);
            if let Some(held) = self
                .clients
                .by_id_mut(id)
                .and_then(|c| c.player.entrances_held.as_mut())
            {
                held.retain(|marker| !here.contains(&(*marker, passage)));
            }
        }
        moved
    }
}
