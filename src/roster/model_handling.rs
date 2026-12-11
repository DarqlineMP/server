//! Handling profiles of vehicle models: each set by one running resource; the latest set for a model applies to every
//! vehicle of that model, under the properties set on the vehicle itself.

use super::*;

/// At most this many profiles exist at once, over every model and resource.
pub(crate) const MAX_MODEL_HANDLINGS: usize = 1024;

/// A profile a resource set for a model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ModelHandling {
    model: u16,
    owner: u32,
    values: HandlingValues,
}

/// Why a model profile was refused; nothing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelHandlingError {
    /// The profile's own suspension does not hold on the model (`handling_holds`).
    Suspension,
    /// The suspension of this vehicle of the model, with its own properties over the profile, would not hold.
    VehicleSuspension(u32),
    TooMany,
}

/// Whether the suspension of a vehicle of `model` holds (`handling_suspension_ok`) with `own` over `layer` over the
/// model's game values; a limit counts as set when either layer sets it.
pub(crate) fn handling_holds(model: u16, layer: &HandlingValues, own: &HandlingValues) -> bool {
    let mut values = vehicle_handling::defaults(model).unwrap_or([0.0; HANDLING_PROPERTIES]);
    for (i, value) in values.iter_mut().enumerate() {
        if let Some(set) = own[i].or(layer[i]) {
            *value = set;
        }
    }
    let limit = [HANDLING_SUSPENSION_UPPER, HANDLING_SUSPENSION_LOWER]
        .iter()
        .any(|&i| own[i].or(layer[i]).is_some());
    handling_suspension_ok(&values, limit)
}

impl Roster {
    /// The profile `model` has now: the latest one set, none set by default.
    pub(crate) fn model_handling(&self, model: u16) -> HandlingValues {
        self.model_handlings
            .iter()
            .rev()
            .find(|h| h.model == model)
            .map_or_else(HandlingValues::default, |h| h.values)
    }

    /// Everything a vehicle of `model` may fall back to: its game values and each profile set for it. The properties
    /// set on a vehicle hold over every one of them, so a reset or a stop never leaves a vehicle whose suspension
    /// fails.
    pub(super) fn model_handling_layers(&self, model: u16) -> Vec<HandlingValues> {
        std::iter::once(HandlingValues::default())
            .chain(
                self.model_handlings
                    .iter()
                    .filter(|h| h.model == model)
                    .map(|h| h.values),
            )
            .collect()
    }

    /// Gives `model` the profile (values in their ranges, the caller checks) in the name of `owner`, in place of the
    /// one `owner` set before, as the latest; every vehicle of the model takes it while it is the latest.
    pub(crate) fn set_model_handling(
        &mut self,
        model: u16,
        owner: u32,
        values: HandlingValues,
    ) -> Result<Vec<Send>, ModelHandlingError> {
        if !handling_holds(model, &values, &HandlingValues::default()) {
            return Err(ModelHandlingError::Suspension);
        }
        if let Some(v) = self
            .vehicles
            .iter()
            .find(|v| v.model == model && !handling_holds(model, &values, &v.handling.values))
        {
            return Err(ModelHandlingError::VehicleSuspension(v.id));
        }
        let held = self
            .model_handlings
            .iter()
            .position(|h| h.model == model && h.owner == owner);
        match held {
            Some(i) => {
                self.model_handlings.remove(i);
            }
            None if self.model_handlings.len() >= MAX_MODEL_HANDLINGS => return Err(ModelHandlingError::TooMany),
            None => {}
        }
        self.model_handlings.push(ModelHandling { model, owner, values });
        Ok(self.apply_model_handling(model))
    }

    /// Takes away the profile `owner` set for `model`, if any: the one set before it applies again, or the game's.
    pub(crate) fn reset_model_handling(&mut self, model: u16, owner: u32) -> Vec<Send> {
        let before = self.model_handlings.len();
        self.model_handlings.retain(|h| !(h.model == model && h.owner == owner));
        if self.model_handlings.len() == before {
            return Vec::new();
        }
        self.apply_model_handling(model)
    }

    /// Takes away every profile `owner` set: `owner` stopped.
    pub(crate) fn reset_model_handlings_of(&mut self, owner: u32) -> Vec<Send> {
        let mut models: Vec<u16> = self
            .model_handlings
            .iter()
            .filter(|h| h.owner == owner)
            .map(|h| h.model)
            .collect();
        models.sort_unstable();
        models.dedup();
        models
            .into_iter()
            .flat_map(|model| self.reset_model_handling(model, owner))
            .collect()
    }

    /// The handling changes of a resource dispatch, each vehicle's latest to its observers: called at the end of its
    /// stream batch, not by an early pass (a vehicle that pass shows gets its handling with the show).
    pub(crate) fn flush_handling_changes(&mut self) -> Vec<Send> {
        let changed = std::mem::take(&mut self.handling_changes);
        changed.into_iter().flat_map(|id| self.send_handling(id)).collect()
    }

    // Every vehicle of `model` takes its profile now; the observers of each whose handling changed get it whole. Inside a
    // resource dispatch they get it at its end, once a vehicle: a callback that changes profiles of a model with a
    // thousand vehicles a few times sends a thousand events, not a few thousand past the reliable lane's room.
    fn apply_model_handling(&mut self, model: u16) -> Vec<Send> {
        let (profile, now) = (self.model_handling(model), self.now);
        let mut changed = Vec::new();
        for v in self.vehicles.iter_mut().filter(|v| v.model == model) {
            let shown = v.handling.effective();
            v.change_handling(
                VehicleHandling {
                    model: profile,
                    ..v.handling
                },
                now,
            );
            if v.handling.effective() != shown {
                changed.push(v.id);
            }
        }
        if self.stream_batch_active() {
            self.handling_changes.extend(changed);
            return Vec::new();
        }
        changed.into_iter().flat_map(|id| self.send_handling(id)).collect()
    }

    // The handling of vehicle `id` to everyone it is streamed to; nothing for a vehicle gone.
    fn send_handling(&mut self, id: u32) -> Vec<Send> {
        let Some(handling) = self.vehicles.get(id).map(|v| v.handling) else {
            return Vec::new();
        };
        self.enqueue_to_vehicle_observers(id, None, "vehicle handling", |event_id| handling.event(event_id, id))
    }
}
