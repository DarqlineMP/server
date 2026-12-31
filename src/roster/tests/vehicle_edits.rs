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

#[test]
fn the_angles_of_a_vehicle_on_a_wall_give_its_rotation_back() {
    let up = |[x, y, z, w]: [f32; 4]| {
        [
            2.0 * (x * z + w * y),
            2.0 * (y * z - w * x),
            1.0 - 2.0 * (x * x + y * y),
        ]
    };
    let wire = |q: [f32; 4]| q.map(|c| (c * 32767.0).round() / 32767.0);
    for pitch in [90.0, 89.99, 89.6, 89.0, 45.0, -89.7, -90.0_f32] {
        for roll in [0.0, 37.0, 170.0_f32] {
            for heading in [0.0, 90.0, 211.0_f32] {
                let q = wire(rotation_of_euler(pitch, roll, heading));
                let [p, r, h] = euler_of_rotation(&q);
                let (a, b) = (up(q), up(rotation_of_euler(p, r, h)));
                let along: f32 = (0..3).map(|i| a[i] * b[i]).sum();
                assert!(along > 0.9995, "{pitch} {roll} {heading}: {p} {r} {h}, {along}");
            }
        }
    }
}
