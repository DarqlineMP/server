//! Physical properties of game object models (ADR 0109): each resource holds at most one value a model, the latest set
//! applies, and every client moves the objects of its map by it.

use super::*;
use crate::protocol::{
    MAX_MODEL_PHYSICS, MODEL_PHYSICS_BODY_LEN, MODEL_PHYSICS_PER_PACKET, ModelPhysics, put_model_physics_entry,
};

/// Physical properties a resource set for a model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ModelPhysicsValue {
    model: u16,
    owner: u32,
    physics: ModelPhysics,
}

/// The properties past `MAX_MODEL_PHYSICS` values were refused; nothing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TooManyModelPhysics;

impl Roster {
    /// The physical properties `model` has now: the latest set; None while it keeps the game's.
    pub(crate) fn model_physics(&self, model: u16) -> Option<ModelPhysics> {
        self.model_physics
            .iter()
            .rev()
            .find(|p| p.model == model)
            .map(|p| p.physics)
    }

    /// Gives `model` the properties (checked by the caller) in the name of `owner`, in place of the ones `owner` set
    /// before, as the latest; every connection gets them when the model's properties change.
    pub(crate) fn set_model_physics(
        &mut self,
        model: u16,
        owner: u32,
        physics: ModelPhysics,
    ) -> Result<Vec<Send>, TooManyModelPhysics> {
        let held = self
            .model_physics
            .iter()
            .position(|p| p.model == model && p.owner == owner);
        if held.is_none() && self.model_physics.len() >= MAX_MODEL_PHYSICS {
            return Err(TooManyModelPhysics);
        }
        let before = self.model_physics(model);
        if let Some(i) = held {
            self.model_physics.remove(i);
        }
        self.model_physics.push(ModelPhysicsValue { model, owner, physics });
        let now = self.model_physics(model);
        if now == before {
            return Ok(Vec::new());
        }
        Ok(self.send_model_physics_changes(&[(model, now.unwrap_or_default())]))
    }

    /// Takes away the properties `owner` set for `model`, if any: the ones set before apply again, or the game's.
    pub(crate) fn reset_model_physics(&mut self, model: u16, owner: u32) -> Vec<Send> {
        self.remove_model_physics(&BTreeSet::from([model]), |p| p.model == model && p.owner == owner)
    }

    /// Takes away every value `owner` set: `owner` stopped.
    pub(crate) fn reset_model_physics_of(&mut self, owner: u32) -> Vec<Send> {
        let models: BTreeSet<u16> = self
            .model_physics
            .iter()
            .filter(|p| p.owner == owner)
            .map(|p| p.model)
            .collect();
        self.remove_model_physics(&models, |p| p.owner == owner)
    }

    /// Every model's properties in force, for one player after its connect, before anything of the world is shown to it.
    pub(crate) fn send_model_physics(&mut self, id: u32) -> Vec<Send> {
        let models: BTreeSet<u16> = self.model_physics.iter().map(|p| p.model).collect();
        let all: Vec<(u16, ModelPhysics)> = models
            .into_iter()
            .filter_map(|m| self.model_physics(m).map(|p| (m, p)))
            .collect();
        let now = self.now;
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        enqueue_model_physics(c, addr, &all, now, &mut out);
        out
    }

    /// The changes a resource dispatch made, in parts to every connection: called at the end of its stream batch.
    pub(crate) fn flush_model_physics_changes(&mut self) -> Vec<Send> {
        let changes: Vec<(u16, ModelPhysics)> = std::mem::take(&mut self.model_physics_changes).into_iter().collect();
        self.broadcast_model_physics(&changes)
    }

    // Removes the values `gone` takes, of the models `models`, and sends the models whose properties in force changed.
    fn remove_model_physics(&mut self, models: &BTreeSet<u16>, gone: impl Fn(&ModelPhysicsValue) -> bool) -> Vec<Send> {
        let before: Vec<(u16, Option<ModelPhysics>)> = models.iter().map(|&m| (m, self.model_physics(m))).collect();
        self.model_physics.retain(|p| !gone(p));
        let changed: Vec<(u16, ModelPhysics)> = before
            .into_iter()
            .filter_map(|(m, was)| {
                let now = self.model_physics(m);
                (now != was).then(|| (m, now.unwrap_or_default()))
            })
            .collect();
        self.send_model_physics_changes(&changed)
    }

    // Inside a resource dispatch the changes wait for its end, the latest of each model, as model hours do; outside it
    // they go at once, in parts of many models, so a stop that resets hundreds of values does not send a packet each.
    fn send_model_physics_changes(&mut self, entries: &[(u16, ModelPhysics)]) -> Vec<Send> {
        if entries.is_empty() {
            return Vec::new();
        }
        if self.stream_batch_active() {
            self.model_physics_changes.extend(entries.iter().copied());
            return Vec::new();
        }
        self.broadcast_model_physics(entries)
    }

    fn broadcast_model_physics(&mut self, entries: &[(u16, ModelPhysics)]) -> Vec<Send> {
        // Every resource dispatch ends its stream batch here, mostly with no changes: no walk over the connections.
        if entries.is_empty() {
            return Vec::new();
        }
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            enqueue_model_physics(c, addr, entries, now, &mut out);
        }
        out
    }
}

// Critical: a dropped part leaves the map's objects moving by other properties than everyone else's for the session.
fn enqueue_model_physics(
    c: &mut Client,
    addr: SocketAddr,
    entries: &[(u16, ModelPhysics)],
    now: Instant,
    out: &mut Vec<Send>,
) {
    for part in entries.chunks(MODEL_PHYSICS_PER_PACKET) {
        let mut body = Vec::with_capacity(MODEL_PHYSICS_BODY_LEN);
        for (model, physics) in part {
            put_model_physics_entry(&mut body, *model, physics);
        }
        body.resize(MODEL_PHYSICS_BODY_LEN, 0);
        let entries: [u8; MODEL_PHYSICS_BODY_LEN] = body.try_into().expect("part fits the body");
        let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ModelPhysics {
            event_id,
            count: part.len() as u8,
            entries: Box::new(entries),
        });
        out.extend(pkt.map(|p| Send::one(addr, p)));
    }
}
