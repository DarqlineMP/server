//! The gamemode's vehicle edits through `edit_vehicle`: the one check of whether a vehicle may be edited, nothing sent
//! for an edit that changes nothing, and the observers of a change.

use super::super::*;
use crate::test_support::{TEST_BINDING, addr, nm_at};

const INFERNUS: u16 = 411;

fn roster_with_car() -> (Roster, u32, u32) {
    let mut r = Roster::new(Instant::now());
    let player = r
        .register(addr(1), nm_at(addr(1)), TEST_BINDING)
        .expect("a free slot")
        .0;
    let spec = VehicleSpec {
        model: INFERNUS,
        pos: [0.0, 0.0, 3.0],
        heading: 0.0,
        colors: [1, 1],
        clockwise: false,
        variant: None,
        dirt: None,
        damage_proof: false,
    };
    let (car, _) = r.add_vehicle(spec, WorldScope::default());
    r.keep_vehicle_streamed(player, car);
    (r, player, car)
}

// One of each kind, valid for an Infernus but for the train and the winch.
fn every_edit() -> Vec<VehicleEdit> {
    vec![
        VehicleEdit::Pose(VehiclePose {
            pos: Some([10.0, 0.0, 3.0]),
            ..VehiclePose::default()
        }),
        VehicleEdit::Frozen(true),
        VehicleEdit::Health(500.0),
        VehicleEdit::Damage(VehicleDamageStatus::default()),
        VehicleEdit::Colors([2, 3]),
        VehicleEdit::Param(VehicleParam::Engine, true),
        VehicleEdit::HasSiren(true),
        VehicleEdit::Handling(0, Some(1500.0)),
        VehicleEdit::Tuning(TuningEdit::TaxiLight(true)),
        VehicleEdit::Dirt(15),
        VehicleEdit::Train(TrainEdit::Direction(true)),
        VehicleEdit::Winch(None),
    ]
}

#[test]
fn a_wreck_or_a_missing_vehicle_takes_no_edit() {
    let (mut r, _, car) = roster_with_car();
    r.vehicles.iter_mut().find(|v| v.id == car).expect("the car").wrecked = true;
    for edit in every_edit() {
        assert_eq!(r.edit_vehicle(car, edit), Err(VehicleEditError::Wrecked), "{edit:?}");
        assert_eq!(
            r.edit_vehicle(car + 1, edit),
            Err(VehicleEditError::VehicleNotFound),
            "{edit:?}"
        );
    }
}

#[test]
fn a_change_reaches_the_observer_once_and_a_repeat_sends_nothing() {
    let (mut r, _, car) = roster_with_car();
    let edits = [
        VehicleEdit::Colors([2, 3]),
        VehicleEdit::Param(VehicleParam::Engine, true),
        VehicleEdit::HasSiren(true),
        VehicleEdit::Handling(0, Some(1500.0)),
        VehicleEdit::Tuning(TuningEdit::Plate(Some(*b"DLMP 528"))),
        // A new vehicle is never at the dirtiest level.
        VehicleEdit::Dirt(15),
    ];
    for edit in edits {
        let sends = r.edit_vehicle(car, edit).expect("applied");
        assert_eq!(sends.len(), 1, "{edit:?}: {sends:?}");
        assert_eq!(sends[0].to, vec![addr(1)], "{edit:?}");
        assert_eq!(r.edit_vehicle(car, edit), Ok(Vec::new()), "{edit:?} again");
    }
}

#[test]
fn an_edit_the_vehicle_cannot_take_changes_nothing() {
    let (mut r, _, car) = roster_with_car();
    let before = r.vehicle(car);
    for (edit, err) in [
        (VehicleEdit::Train(TrainEdit::Speed(1.0)), VehicleEditError::NotTrain),
        (VehicleEdit::Winch(None), VehicleEditError::NotHelicopter),
        (VehicleEdit::Param(VehicleParam::Siren, true), VehicleEditError::NoSiren),
        (
            VehicleEdit::Tuning(TuningEdit::TaxiLight(true)),
            VehicleEditError::NotTaxi,
        ),
        (
            VehicleEdit::Tuning(TuningEdit::NitroCharges(3)),
            VehicleEditError::NoNitro,
        ),
    ] {
        assert_eq!(r.edit_vehicle(car, edit), Err(err), "{edit:?}");
    }
    assert_eq!(r.vehicle(car), before);
}
