//! Server-wide draw distances of object models (ADR 0085): each set by one running resource, sent to every client.

use super::*;
use crate::protocol::{
    GAME_DRAW_DISTANCE, MODEL_DRAW_DISTANCES_BODY_LEN, MODEL_DRAW_DISTANCES_PER_PACKET, put_model_draw_distance_entry,
};

/// A model's draw distance and the running resource that set it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ModelDrawDistance {
    pub(crate) holder: String,
    pub(crate) meters: f32,
}

impl Roster {
    /// The draw distance of `model` and who set it; None while the model draws as far as the game's own value says.
    pub(crate) fn model_draw_distance(&self, model: u16) -> Option<&ModelDrawDistance> {
        self.model_draw_distances.get(&model)
    }

    pub(crate) fn model_draw_distance_count(&self) -> usize {
        self.model_draw_distances.len()
    }

    /// The models whose draw distance `holder` set.
    pub(crate) fn model_draw_distances_of(&self, holder: &str) -> Vec<u16> {
        self.model_draw_distances
            .iter()
            .filter(|(_, d)| d.holder == holder)
            .map(|(&model, _)| model)
            .collect()
    }

    /// Gives `model` the distance (checked by the caller) and sends it to every connection; nothing goes out when it
    /// has that distance already.
    pub(crate) fn set_model_draw_distance(&mut self, model: u16, distance: ModelDrawDistance) -> Vec<Send> {
        let meters = distance.meters;
        if self.model_draw_distances.insert(model, distance).map(|d| d.meters) == Some(meters) {
            return Vec::new();
        }
        self.send_draw_distance_changes(&[(model, meters)])
    }

    /// The models draw as far as the game's own values say again, on every connection; those with no distance are
    /// skipped.
    pub(crate) fn reset_model_draw_distances(&mut self, models: &[u16]) -> Vec<Send> {
        let reset: Vec<(u16, f32)> = models
            .iter()
            .filter(|m| self.model_draw_distances.remove(m).is_some())
            .map(|&m| (m, GAME_DRAW_DISTANCE))
            .collect();
        self.send_draw_distance_changes(&reset)
    }

    /// Every distance set, for one player after its connect, before anything of the world is shown to it.
    pub(crate) fn send_model_draw_distances(&mut self, id: u32) -> Vec<Send> {
        let all: Vec<(u16, f32)> = self
            .model_draw_distances
            .iter()
            .map(|(&model, d)| (model, d.meters))
            .collect();
        let now = self.now;
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        enqueue_model_draw_distances(c, addr, &all, now, &mut out);
        out
    }

    /// The changes a resource dispatch made, in parts to every connection: called at the end of its stream batch.
    pub(crate) fn flush_draw_distance_changes(&mut self) -> Vec<Send> {
        let changes: Vec<(u16, f32)> = std::mem::take(&mut self.draw_distance_changes).into_iter().collect();
        self.broadcast_model_draw_distances(&changes)
    }

    // Inside a resource dispatch the changes wait for its end, the latest of each model: a callback that sets a thousand
    // models sends a few parts, not a packet a model past the reliable lane's room.
    fn send_draw_distance_changes(&mut self, entries: &[(u16, f32)]) -> Vec<Send> {
        if !self.stream_batch_active() {
            return self.broadcast_model_draw_distances(entries);
        }
        self.draw_distance_changes.extend(entries.iter().copied());
        Vec::new()
    }

    fn broadcast_model_draw_distances(&mut self, entries: &[(u16, f32)]) -> Vec<Send> {
        // Every resource dispatch ends its stream batch here, mostly with no changes: no walk over the connections.
        if entries.is_empty() {
            return Vec::new();
        }
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            enqueue_model_draw_distances(c, addr, entries, now, &mut out);
        }
        out
    }
}

// Critical: a dropped part leaves models drawing at the wrong distance for the rest of the session.
fn enqueue_model_draw_distances(
    c: &mut Client,
    addr: SocketAddr,
    entries: &[(u16, f32)],
    now: Instant,
    out: &mut Vec<Send>,
) {
    for part in entries.chunks(MODEL_DRAW_DISTANCES_PER_PACKET) {
        let mut body = Vec::with_capacity(MODEL_DRAW_DISTANCES_BODY_LEN);
        for &(model, meters) in part {
            put_model_draw_distance_entry(&mut body, model, meters);
        }
        body.resize(MODEL_DRAW_DISTANCES_BODY_LEN, 0);
        let entries: [u8; MODEL_DRAW_DISTANCES_BODY_LEN] = body.try_into().expect("part fits the body");
        let pkt = c
            .reliable
            .enqueue_critical(now, |event_id| Outbound::ModelDrawDistances {
                event_id,
                count: part.len() as u8,
                entries: Box::new(entries),
            });
        out.extend(pkt.map(|p| Send::one(addr, p)));
    }
}
