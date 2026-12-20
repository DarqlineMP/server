//! The classes of damage a player is protected from (ADR 0133), and which of them its client may still refuse; the
//! removals of a vehicle's damage-proofing (ADR 0134) a client may not have taken yet.

use std::time::{Duration, Instant};

use crate::protocol::{DAMAGE_PROOF_ENVIRONMENT, DAMAGE_PROOF_PLAYERS};

/// How long after the client acknowledged a removal of protection it may still refuse a hit that was already on its way.
pub(crate) const DAMAGE_PROOF_ACK_GRACE: Duration = Duration::from_secs(2);

/// The class of a hit, as the victim's client and the server tell it apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DamageClass {
    /// Damage another player deals.
    Players,
    /// Everything else: the world, the player's own weapons, static actors and world weapons.
    Environment,
}

impl DamageClass {
    pub(crate) const fn bit(self) -> u8 {
        match self {
            DamageClass::Players => DAMAGE_PROOF_PLAYERS,
            DamageClass::Environment => DAMAGE_PROOF_ENVIRONMENT,
        }
    }
}

/// A player's protection: the classes the server holds, and the classes of the last removals its client has not settled.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DamageProof {
    classes: u8,
    removal: Option<Removal>,
}

#[derive(Debug, Clone, Copy)]
struct Removal {
    event: u32,
    // Every class removed since the client last settled a removal: it may still refuse any of them.
    classes: u8,
    acked: Option<Instant>,
}

impl Removal {
    fn live(&self, now: Instant) -> bool {
        self.acked
            .is_none_or(|t| now.saturating_duration_since(t) < DAMAGE_PROOF_ACK_GRACE)
    }
}

impl DamageProof {
    /// The classes the server holds: it credits no damage of them.
    pub(crate) fn classes(&self) -> u8 {
        self.classes
    }

    /// Whether the server refuses a hit of `class` now.
    pub(crate) fn refuses(&self, class: DamageClass) -> bool {
        self.classes & class.bit() != 0
    }

    /// Whether the client may still refuse a hit of `class` that reaches it now: protected, or a removal of that class
    /// not settled yet.
    pub(crate) fn may_refuse(&self, class: DamageClass, now: Instant) -> bool {
        let removed = self.removal.filter(|r| r.live(now)).map_or(0, |r| r.classes);
        (self.classes | removed) & class.bit() != 0
    }

    /// Notes `classes` sent to the owner in reliable event `event` at `now`.
    pub(crate) fn set(&mut self, classes: u8, event: u32, now: Instant) {
        let removed = self.classes & !classes;
        if removed != 0 {
            let earlier = self.removal.filter(|r| r.live(now)).map_or(0, |r| r.classes);
            self.removal = Some(Removal {
                event,
                classes: removed | earlier,
                acked: None,
            });
        }
        self.classes = classes;
    }

    /// Notes when the client acknowledged the newest removal: `DAMAGE_PROOF_ACK_GRACE` runs from there.
    pub(crate) fn note_acks(&mut self, acked: impl Fn(u32) -> bool, now: Instant) {
        if let Some(r) = self.removal.as_mut().filter(|r| r.acked.is_none() && acked(r.event)) {
            r.acked = Some(now);
        }
    }
}

/// The removals of vehicle damage-proofing (ADR 0134) a client was sent: until `DAMAGE_PROOF_ACK_GRACE` past its
/// acknowledgement of one, its copy of that vehicle may still refuse a hit.
#[derive(Debug, Clone, Default)]
pub(crate) struct VehicleProofRemovals(Vec<VehicleRemoval>);

#[derive(Debug, Clone, Copy)]
struct VehicleRemoval {
    vehicle: u32,
    event: u32,
    acked: Option<Instant>,
}

impl VehicleRemoval {
    fn live(&self, now: Instant) -> bool {
        self.acked
            .is_none_or(|t| now.saturating_duration_since(t) < DAMAGE_PROOF_ACK_GRACE)
    }
}

impl VehicleProofRemovals {
    /// Notes the removal for `vehicle` sent in reliable event `event`; it replaces an older one for that vehicle.
    pub(crate) fn note(&mut self, vehicle: u32, event: u32) {
        self.0.retain(|r| r.vehicle != vehicle);
        self.0.push(VehicleRemoval {
            vehicle,
            event,
            acked: None,
        });
    }

    /// Notes when the client acknowledged each removal and forgets the settled ones.
    pub(crate) fn note_acks(&mut self, acked: impl Fn(u32) -> bool, now: Instant) {
        for r in self.0.iter_mut().filter(|r| r.acked.is_none() && acked(r.event)) {
            r.acked = Some(now);
        }
        self.0.retain(|r| r.live(now));
    }

    /// Whether the client's copy of `vehicle` may still refuse a hit that reaches it now.
    pub(crate) fn may_refuse(&self, vehicle: u32, now: Instant) -> bool {
        self.0.iter().any(|r| r.vehicle == vehicle && r.live(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::DAMAGE_PROOF_ALL;

    #[test]
    fn a_removed_class_may_still_be_refused_until_the_grace_after_its_ack_ends() {
        let t0 = Instant::now();
        let mut proof = DamageProof::default();
        proof.set(DAMAGE_PROOF_ALL, 1, t0);
        proof.set(DAMAGE_PROOF_ENVIRONMENT, 2, t0);
        assert!(!proof.refuses(DamageClass::Players));
        assert!(proof.refuses(DamageClass::Environment));
        assert!(
            proof.may_refuse(DamageClass::Players, t0 + Duration::from_secs(30)),
            "not acked"
        );

        proof.note_acks(|event| event == 1, t0);
        assert!(
            proof.may_refuse(DamageClass::Players, t0 + Duration::from_secs(30)),
            "an older ack settles nothing"
        );
        let acked = t0 + Duration::from_secs(1);
        proof.note_acks(|event| event == 2, acked);
        assert!(proof.may_refuse(DamageClass::Players, acked + DAMAGE_PROOF_ACK_GRACE / 2));
        assert!(!proof.may_refuse(DamageClass::Players, acked + DAMAGE_PROOF_ACK_GRACE));
        assert!(
            proof.may_refuse(DamageClass::Environment, acked + DAMAGE_PROOF_ACK_GRACE),
            "still held"
        );
    }

    #[test]
    fn a_vehicle_removal_may_still_be_refused_until_the_grace_after_its_ack_ends() {
        let t0 = Instant::now();
        let mut removals = VehicleProofRemovals::default();
        removals.note(7, 4);
        assert!(removals.may_refuse(7, t0 + Duration::from_secs(30)), "not acked");
        assert!(!removals.may_refuse(8, t0));

        removals.note_acks(|event| event < 4, t0);
        assert!(removals.may_refuse(7, t0), "an older ack settles nothing");
        let acked = t0 + Duration::from_secs(1);
        removals.note_acks(|event| event == 4, acked);
        assert!(removals.may_refuse(7, acked + DAMAGE_PROOF_ACK_GRACE / 2));
        assert!(!removals.may_refuse(7, acked + DAMAGE_PROOF_ACK_GRACE));

        removals.note_acks(|_| true, acked + DAMAGE_PROOF_ACK_GRACE);
        assert!(removals.0.is_empty(), "a settled removal is forgotten");
    }

    #[test]
    fn a_second_removal_keeps_the_classes_of_an_unsettled_one() {
        let t0 = Instant::now();
        let mut proof = DamageProof::default();
        proof.set(DAMAGE_PROOF_ALL, 1, t0);
        proof.set(DAMAGE_PROOF_ENVIRONMENT, 2, t0);
        proof.set(0, 3, t0);
        proof.note_acks(|event| event <= 3, t0);
        assert!(proof.may_refuse(DamageClass::Players, t0));
        assert!(proof.may_refuse(DamageClass::Environment, t0));
        assert!(!proof.may_refuse(DamageClass::Players, t0 + DAMAGE_PROOF_ACK_GRACE));
        assert_eq!(proof.classes(), 0);
    }
}
