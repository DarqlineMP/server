//! A vehicle's model changed in place (ADR 0105): what the new model keeps and resets, its seats and links, and the
//! show that has every client replace its copy.

use super::*;

impl Vehicle {
    /// Puts it on game model `base`, drawn as `look`: the parts `fits` keeps stay, and the rest of the tuning, the siren,
    /// the moving part, landing gear and turret and the damage follow the new model as ADR 0105 lays out.
    /// `model_handling`: the profile `base` has now. A copy's frames from before the change no longer count
    /// (`pose_rev`).
    fn change_model(
        &mut self,
        base: u16,
        look: u16,
        fits: impl Fn(u16) -> bool,
        model_handling: HandlingValues,
        now: Instant,
    ) {
        let before = self.top_speed();
        let old = self.model;
        let same_kind = vehicle_models::vehicle_kind(old) == vehicle_models::vehicle_kind(base);
        self.model = base;
        self.look = look;
        let t = &mut self.tuning;
        for c in t.components.iter_mut().filter(|c| **c != 0 && !fits(**c)) {
            *c = 0;
        }
        if t.components[vehicle_tuning::NITRO_KIND] == 0 && t.nitro != 0 {
            t.nitro = 0;
            self.nitro_level = 1.0;
            self.nitro_lit = None;
            self.nitro_refilled = None;
        }
        if t.components[vehicle_tuning::HYDRAULICS_KIND] == 0 {
            self.hydraulics = 0;
        }
        t.paintjob = None;
        t.taxi_light &= vehicle_tuning::is_taxi(base);
        let has_siren = vehicle_models::has_siren(base);
        if self.has_siren != has_siren {
            self.has_siren = has_siren;
            self.siren = false;
            self.siren_rev = self.siren_rev.wrapping_add(1);
        }
        self.searchlight &= base == vehicle_models::POLICE_MAVERICK;
        // As a command to each the old model has: the old copy kept until the new one replaces it puts them back too,
        // and its frames cannot bring the old ones back.
        if vehicle_models::has_landing_gear(old) {
            self.gear_rev = self.gear_rev.wrapping_add(1);
        }
        if vehicle_models::has_turret(old) {
            self.turret_rev = self.turret_rev.wrapping_add(1);
        }
        if vehicle_max_part(old) != 0 {
            self.part_rev = self.part_rev.wrapping_add(1);
        }
        self.part = 0;
        self.part_target = 0;
        self.part_slew = PartSlew::of_model(base, self.clock.most(now));
        self.gear = 0;
        self.turret = [0.0; 2];
        if !same_kind {
            self.damage = VehicleDamageStatus::default();
            self.damage_rev = self.damage_rev.wrapping_add(1);
        }
        self.handling.model = model_handling;
        self.slow_down_from(before, now);
        self.wheel_source = None;
        self.wheel_contact = None;
        self.pose_rev = self.pose_rev.wrapping_add(1);
    }
}

impl Roster {
    /// Gives vehicle `id` model `model` (a spawnable game vehicle model or a running resource vehicle model, the caller
    /// checks) in place: same id, life, pose and speeds (ADR 0105). Occupants of seats the new model lacks and links it
    /// cannot keep are let go first. Ok(empty) when it already has that model.
    pub(crate) fn set_vehicle_model(&mut self, id: u32, model: u16) -> Result<Vec<Send>, VehicleEditError> {
        let base = self.resource_vehicle_base(model).unwrap_or(model);
        let v = self.vehicle(id).ok_or(VehicleEditError::VehicleNotFound)?;
        if v.wrecked {
            return Err(VehicleEditError::Wrecked);
        }
        if v.look == model {
            return Ok(Vec::new());
        }
        if v.train.is_some() || vehicle_models::is_train(base) {
            return Err(VehicleEditError::TrainModel);
        }
        if !self
            .model_handling_layers(base)
            .iter()
            .all(|layer| handling_holds(base, layer, &v.handling.values))
        {
            return Err(VehicleEditError::HandlingSuspension);
        }
        let own = self.resource_vehicle_tuning(model).cloned();
        let model_handling = self.model_handling(base);
        // Extras belong to their model: the new one shows its own, picked as for a new vehicle.
        let variant = self.random_variant(model);
        let mut out = self.let_go_for_model(&v, base);
        let now = self.now;
        let v = self.edited(id);
        v.change_model(
            base,
            model,
            |c| {
                own.as_deref()
                    .map_or_else(|| vehicle_tuning::fits(base, c), |own| own.fits(base, c))
            },
            model_handling,
            now,
        );
        v.variant = variant;
        let v = *v;
        self.drop_entity_surfaces(EntityKey::Vehicle(id));
        out.extend(self.show_again(&v, true));
        self.reconcile_syncers(now, &mut out);
        out.extend(self.reconcile_streaming());
        Ok(out)
    }

    // Before vehicle `v` becomes a vehicle of game model `base`: who sits in a seat `base` lacks gets out, and the remote
    // driver, tow links and winch links `base` cannot keep end. Without a streaming pass (the caller makes one).
    fn let_go_for_model(&mut self, v: &Vehicle, base: u16) -> Vec<Send> {
        let mut out = Vec::new();
        let seats = vehicle_models::seat_count(base);
        for player in v.occupants.iter().skip(seats).flatten() {
            if let Some((_, _, exit)) = self.free_seat(*player) {
                out.extend(exit);
            }
        }
        self.actors.leave_seats_from(v.id, seats);
        self.note_actors_aboard(v.id);
        if v.remote.is_some() && !vehicle_models::is_rc(base) {
            out.extend(self.release_remote_vehicle(v.id));
        }
        if let Some(tractor) = v.towed_by
            && !self
                .vehicle(tractor)
                .is_some_and(|t| vehicle_models::tows(t.model, base))
            && let Some((_, sends)) = self.unhitch(v.id)
        {
            out.extend(sends);
        }
        if let Some(trailer) = self.trailer_of(v.id)
            && !self
                .vehicle(trailer)
                .is_some_and(|t| vehicle_models::tows(base, t.model))
            && let Some((_, sends)) = self.unhitch(trailer)
        {
            out.extend(sends);
        }
        if v.winch.is_some() && !vehicle_models::is_helicopter(base) {
            self.edited(v.id).winch = None;
            if let Some((_, sends)) = self.cargo_of(v.id).and_then(|c| self.unlift(c)) {
                out.extend(sends);
            }
        }
        if let Some(heli) = v.lifted_by
            && !self
                .vehicle(heli)
                .and_then(|h| h.winch)
                .is_some_and(|w| vehicle_models::liftable(base, w == Winch::SmallMagnet))
            && let Some((_, sends)) = self.unlift(v.id)
        {
            out.extend(sends);
        }
        out
    }
}
