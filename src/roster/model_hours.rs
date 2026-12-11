//! Hours of timed object models (ADR 0104): each resource holds at most one value a model, the latest set applies, and
//! every client draws the objects of the model by it.

use super::*;
use crate::protocol::{
    GAME_MODEL_HOURS, MAX_MODEL_HOURS, MODEL_HOURS_BODY_LEN, MODEL_HOURS_PER_PACKET, put_model_hours_entry,
};

/// Hours a resource set for a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ModelHoursValue {
    model: u16,
    owner: u32,
    hours: (u8, u8),
}

/// The hours past `MAX_MODEL_HOURS` values were refused; nothing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TooManyModelHours;

// A model's own hours on the wire.
const OWN_HOURS: (u8, u8) = (GAME_MODEL_HOURS, GAME_MODEL_HOURS);

impl Roster {
    /// The hours `model` has now, on and off: the latest set; None while it keeps its own.
    pub(crate) fn model_hours(&self, model: u16) -> Option<(u8, u8)> {
        self.model_hours
            .iter()
            .rev()
            .find(|h| h.model == model)
            .map(|h| h.hours)
    }

    /// Gives `model` the hours (checked by the caller) in the name of `owner`, in place of the ones `owner` set before, as
    /// the latest; every connection gets them when the model's hours change.
    pub(crate) fn set_model_hours(
        &mut self,
        model: u16,
        owner: u32,
        hours: (u8, u8),
    ) -> Result<Vec<Send>, TooManyModelHours> {
        let held = self
            .model_hours
            .iter()
            .position(|h| h.model == model && h.owner == owner);
        if held.is_none() && self.model_hours.len() >= MAX_MODEL_HOURS {
            return Err(TooManyModelHours);
        }
        let before = self.model_hours(model);
        if let Some(i) = held {
            self.model_hours.remove(i);
        }
        self.model_hours.push(ModelHoursValue { model, owner, hours });
        Ok(self.send_model_hours_change(model, before))
    }

    /// Takes away the hours `owner` set for `model`, if any: the ones set before apply again, or the model's own.
    pub(crate) fn reset_model_hours(&mut self, model: u16, owner: u32) -> Vec<Send> {
        self.remove_model_hours(&BTreeSet::from([model]), |h| h.model == model && h.owner == owner)
    }

    /// Takes away every value `owner` set: `owner` stopped.
    pub(crate) fn reset_model_hours_of(&mut self, owner: u32) -> Vec<Send> {
        let models: BTreeSet<u16> = self
            .model_hours
            .iter()
            .filter(|h| h.owner == owner)
            .map(|h| h.model)
            .collect();
        self.remove_model_hours(&models, |h| h.owner == owner)
    }

    /// Takes away every value of the models, whichever resource set it: they are no longer models.
    pub(crate) fn drop_model_hours(&mut self, models: &[u16]) -> Vec<Send> {
        let models: BTreeSet<u16> = models.iter().copied().collect();
        self.remove_model_hours(&models, |h| models.contains(&h.model))
    }

    /// Every model's hours in force, for one player after its connect, before anything of the world is shown to it.
    pub(crate) fn send_model_hours(&mut self, id: u32) -> Vec<Send> {
        let models: BTreeSet<u16> = self.model_hours.iter().map(|h| h.model).collect();
        let all: Vec<(u16, (u8, u8))> = models
            .into_iter()
            .filter_map(|m| self.model_hours(m).map(|h| (m, h)))
            .collect();
        let now = self.now;
        let Some((&addr, c)) = self.clients.entry_by_id_mut(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        enqueue_model_hours(c, addr, &all, now, &mut out);
        out
    }

    /// The changes a resource dispatch made, in parts to every connection: called at the end of its stream batch.
    pub(crate) fn flush_model_hours_changes(&mut self) -> Vec<Send> {
        let changes: Vec<(u16, (u8, u8))> = std::mem::take(&mut self.model_hours_changes).into_iter().collect();
        self.broadcast_model_hours(&changes)
    }

    // Removes the values `gone` takes, of the models `models`, and sends the models whose hours in force changed.
    fn remove_model_hours(&mut self, models: &BTreeSet<u16>, gone: impl Fn(&ModelHoursValue) -> bool) -> Vec<Send> {
        let before: Vec<(u16, Option<(u8, u8)>)> = models.iter().map(|&m| (m, self.model_hours(m))).collect();
        self.model_hours.retain(|h| !gone(h));
        let changed: Vec<(u16, (u8, u8))> = before
            .into_iter()
            .filter_map(|(m, was)| {
                let now = self.model_hours(m);
                (now != was).then(|| (m, now.unwrap_or(OWN_HOURS)))
            })
            .collect();
        self.send_model_hours_changes(&changed)
    }

    fn send_model_hours_change(&mut self, model: u16, before: Option<(u8, u8)>) -> Vec<Send> {
        let now = self.model_hours(model);
        if now == before {
            return Vec::new();
        }
        self.send_model_hours_changes(&[(model, now.unwrap_or(OWN_HOURS))])
    }

    // Inside a resource dispatch the changes wait for its end, the latest of each model, as draw distances do; outside
    // it they go at once, in parts of many models, so a stop that resets a thousand values does not send a packet each.
    fn send_model_hours_changes(&mut self, entries: &[(u16, (u8, u8))]) -> Vec<Send> {
        if entries.is_empty() {
            return Vec::new();
        }
        if self.stream_batch_active() {
            self.model_hours_changes.extend(entries.iter().copied());
            return Vec::new();
        }
        self.broadcast_model_hours(entries)
    }

    fn broadcast_model_hours(&mut self, entries: &[(u16, (u8, u8))]) -> Vec<Send> {
        // Every resource dispatch ends its stream batch here, mostly with no changes: no walk over the connections.
        if entries.is_empty() {
            return Vec::new();
        }
        let now = self.now;
        let mut out = Vec::new();
        for (&addr, c) in self.clients.iter_mut() {
            enqueue_model_hours(c, addr, entries, now, &mut out);
        }
        out
    }
}

// Critical: a dropped part leaves objects drawn at the wrong hours for the rest of the session.
fn enqueue_model_hours(
    c: &mut Client,
    addr: SocketAddr,
    entries: &[(u16, (u8, u8))],
    now: Instant,
    out: &mut Vec<Send>,
) {
    for part in entries.chunks(MODEL_HOURS_PER_PACKET) {
        let mut body = Vec::with_capacity(MODEL_HOURS_BODY_LEN);
        for &(model, (on, off)) in part {
            put_model_hours_entry(&mut body, model, on, off);
        }
        body.resize(MODEL_HOURS_BODY_LEN, 0);
        let entries: [u8; MODEL_HOURS_BODY_LEN] = body.try_into().expect("part fits the body");
        let pkt = c.reliable.enqueue_critical(now, |event_id| Outbound::ModelHours {
            event_id,
            count: part.len() as u8,
            entries: Box::new(entries),
        });
        out.extend(pkt.map(|p| Send::one(addr, p)));
    }
}
