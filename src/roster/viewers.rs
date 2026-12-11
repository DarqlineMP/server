//! Who each player and vehicle is streamed to: the reverse of every connection's `streamed_players` and
//! `streamed_vehicles`, changed together with them, so the recipients of a frame are its viewers instead of a pass over
//! every connection.

use super::*;
use crate::id_hash::IdMap;

/// The viewers of each player, by id, and of each vehicle some connection holds. Every change of a connection's
/// streamed sets goes through it.
pub(super) struct Viewers {
    players: Box<[PlayerSet]>,
    vehicles: IdMap<u32, PlayerSet>,
}

impl Default for Viewers {
    fn default() -> Self {
        Self {
            players: vec![PlayerSet::default(); MAX_PLAYERS].into_boxed_slice(),
            vehicles: IdMap::default(),
        }
    }
}

impl Viewers {
    /// Streams player `subject` to `viewer`.
    pub(super) fn show_player(&mut self, viewer: &mut PlayerState, subject: u32) {
        viewer.streamed_players.insert(subject);
        if let Some(set) = self.players.get_mut(subject as usize) {
            set.insert(viewer.id);
        }
    }

    /// Takes player `subject` out of what `viewer` is streamed.
    pub(super) fn hide_player(&mut self, viewer: &mut PlayerState, subject: u32) {
        viewer.streamed_players.remove(subject);
        viewer.paced_frames.remove(&FrameSubject::Player(subject).key());
        if let Some(set) = self.players.get_mut(subject as usize) {
            set.remove(viewer.id);
        }
    }

    /// Streams vehicle `id` to `viewer`.
    pub(super) fn show_vehicle(&mut self, viewer: &mut PlayerState, id: u32) {
        viewer.streamed_vehicles.insert(id);
        self.vehicles.entry(id).or_default().insert(viewer.id);
    }

    /// Takes vehicle `id` out of what `viewer` is streamed.
    pub(super) fn hide_vehicle(&mut self, viewer: &mut PlayerState, id: u32) {
        viewer.streamed_vehicles.remove(&id);
        viewer.paced_frames.remove(&FrameSubject::Vehicle(id).key());
        if let hash_map::Entry::Occupied(mut set) = self.vehicles.entry(id) {
            set.get_mut().remove(viewer.id);
            if set.get().is_empty() {
                set.remove();
            }
        }
    }

    /// The players `subject` is streamed to.
    pub(super) fn of_player(&self, subject: u32) -> PlayerSet {
        self.players.get(subject as usize).copied().unwrap_or_default()
    }

    /// The players vehicle `id` is streamed to.
    pub(super) fn of_vehicle(&self, id: u32) -> PlayerSet {
        self.vehicles.get(&id).copied().unwrap_or_default()
    }

    /// Takes a departing connection out of the viewers of everything it held: its own sets leave with its `Client`.
    pub(super) fn forget_viewer(&mut self, viewer: &mut PlayerState) {
        for subject in viewer.streamed_players.iter() {
            self.hide_player(viewer, subject);
        }
        for id in viewer.streamed_vehicles.iter().copied().collect::<Vec<_>>() {
            self.hide_vehicle(viewer, id);
        }
    }
}
