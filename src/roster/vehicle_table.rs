//! The server's vehicles in creation order, found by id, by occupant and by remote driver without a pass over all of
//! them.

use std::ops::{Deref, DerefMut};

use super::*;
use crate::id_hash::IdMap;

/// The vehicles, oldest first, with the place of each id, the seat of each seated player and the RC each player drives.
/// Reads go through the slice it derefs to; a vehicle comes and goes with `push` and `remove`, a seat changes with
/// `set_occupant` and a remote driver with `set_remote`, which keep the indexes. A vehicle's id, occupants and remote
/// driver never change through the slice.
pub(super) struct VehicleTable {
    list: Vec<Vehicle>,
    at: IdMap<u32, usize>,
    // By player id: the vehicle and seat it sits in, and the RC it drives.
    seats: Box<[Option<(u32, u8)>]>,
    remotes: Box<[Option<u32>]>,
}

impl Default for VehicleTable {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            at: IdMap::default(),
            seats: vec![None; MAX_PLAYERS].into_boxed_slice(),
            remotes: vec![None; MAX_PLAYERS].into_boxed_slice(),
        }
    }
}

impl Deref for VehicleTable {
    type Target = [Vehicle];

    fn deref(&self) -> &[Vehicle] {
        &self.list
    }
}

impl DerefMut for VehicleTable {
    fn deref_mut(&mut self) -> &mut [Vehicle] {
        &mut self.list
    }
}

impl VehicleTable {
    pub(super) fn get(&self, id: u32) -> Option<&Vehicle> {
        self.at.get(&id).map(|&i| &self.list[i])
    }

    /// Where vehicle `id` stands in the slice.
    pub(super) fn index_of(&self, id: u32) -> Option<usize> {
        self.at.get(&id).copied()
    }

    pub(super) fn get_mut(&mut self, id: u32) -> Option<&mut Vehicle> {
        self.at.get(&id).map(|&i| &mut self.list[i])
    }

    /// Adds a vehicle with a new id, nobody in it and no remote driver.
    pub(super) fn push(&mut self, v: Vehicle) {
        debug_assert!(
            v.occupants.iter().all(Option::is_none) && v.remote.is_none(),
            "a new vehicle is empty"
        );
        let old = self.at.insert(v.id, self.list.len());
        debug_assert!(old.is_none(), "vehicle {} already exists", v.id);
        self.list.push(v);
    }

    /// Removes vehicle `id`; whoever sat in it sits nowhere and whoever drove it remotely drives nothing.
    pub(super) fn remove(&mut self, id: u32) -> Option<Vehicle> {
        let i = self.at.remove(&id)?;
        let v = self.list.remove(i);
        for later in &self.list[i..] {
            if let Some(at) = self.at.get_mut(&later.id) {
                *at -= 1;
            }
        }
        for player in v.occupants.iter().flatten() {
            set(&mut self.seats, *player, None);
        }
        if let Some(driver) = v.remote {
            set(&mut self.remotes, driver, None);
        }
        Some(v)
    }

    /// Puts `occupant` in `seat` of vehicle `id`, or empties it with None. The player sits in no other seat.
    pub(super) fn set_occupant(&mut self, id: u32, seat: u8, occupant: Option<u32>) {
        debug_assert!(
            occupant.is_none_or(|player| self.seat_of(player).is_none()),
            "player {occupant:?} already sits somewhere"
        );
        let Some(v) = self.get_mut(id) else {
            return;
        };
        let Some(slot) = v.occupants.get_mut(usize::from(seat)) else {
            return;
        };
        let was = std::mem::replace(slot, occupant);
        if was != occupant {
            v.seats_rev = v.seats_rev.wrapping_add(1);
            // Held nitro burns by its driver's key: a new driver, or none, holds none yet.
            if seat == 0 && v.tuning.nitro_mode == NitroMode::Hold {
                v.nitro_level = 1.0;
            }
        }
        if let Some(player) = was {
            set(&mut self.seats, player, None);
        }
        if let Some(player) = occupant {
            set(&mut self.seats, player, Some((id, seat)));
        }
    }

    /// Makes `driver` the remote driver of vehicle `id`, or leaves it without one with None. The driver drives no other.
    pub(super) fn set_remote(&mut self, id: u32, driver: Option<u32>) {
        debug_assert!(
            driver.is_none_or(|player| self.remote_of(player).is_none_or(|rc| rc == id)),
            "player {driver:?} already drives another RC"
        );
        let Some(v) = self.get_mut(id) else {
            return;
        };
        if let Some(player) = std::mem::replace(&mut v.remote, driver) {
            set(&mut self.remotes, player, None);
        }
        if let Some(player) = driver {
            set(&mut self.remotes, player, Some(id));
        }
    }

    /// The vehicle and seat player `player` sits in.
    pub(super) fn seat_of(&self, player: u32) -> Option<(u32, u8)> {
        let seat = self.seats.get(player as usize).copied().flatten();
        debug_assert_eq!(
            seat,
            self.list.iter().find_map(|v| {
                let seat = v.occupants.iter().position(|s| *s == Some(player))?;
                Some((v.id, seat as u8))
            }),
            "seat index out of sync for player {player}"
        );
        seat
    }

    /// The RC player `player` drives remotely.
    pub(super) fn remote_of(&self, player: u32) -> Option<u32> {
        let rc = self.remotes.get(player as usize).copied().flatten();
        debug_assert_eq!(
            rc,
            self.list.iter().find(|v| v.remote == Some(player)).map(|v| v.id),
            "remote index out of sync for player {player}"
        );
        rc
    }
}

// Sets the entry of `player` in an index by player id.
fn set<T>(index: &mut [Option<T>], player: u32, value: Option<T>) {
    if let Some(slot) = index.get_mut(player as usize) {
        *slot = value;
    }
}
