//! A vehicle's variant: the extras every copy shows, picked by the server or set by the gamemode.

use super::*;
use crate::sdk::VehicleId;
use crate::vehicles::{VehicleSpec, VehicleVariant};

// Four extras, no rules.
const MULE: u16 = 414;
const SULTAN: u16 = 560;

fn mule(s: &mut Session, variant: Option<VehicleVariant>) -> Result<(VehicleId, Vec<Send>), ApiError> {
    let pos = s.api().spawn_point().pos;
    s.api().add_vehicle(VehicleSpec {
        model: MULE,
        pos,
        heading: 0.0,
        colors: [1, 1],
        clockwise: true,
        variant,
        dirt: None,
        damage_proof: false,
    })
}

// The variant of the show of `vehicle` that `to` gets in `sends`.
fn shown_variant(sends: &[Send], to: SocketAddr, vehicle: VehicleId) -> Option<VehicleVariant> {
    sends
        .iter()
        .filter(|x| x.to.contains(&to))
        .find_map(|x| match x.packet {
            Outbound::VehicleSync {
                vehicle_id,
                active: true,
                variant,
                ..
            } if vehicle_id == vehicle.0 => Some(variant),
            _ => None,
        })
}

#[test]
fn every_copy_shows_the_variant_the_gamemode_gave_a_late_one_too() {
    let mut s = session();
    join(&mut s, addr(1));
    let (van, sends) = mule(&mut s, Some([Some(3), Some(0)])).expect("extras a Mule has");
    assert_eq!(shown_variant(&sends, addr(1), van), Some([Some(3), Some(0)]));
    assert_eq!(s.api().vehicle(van).expect("van").variant, [Some(3), Some(0)]);

    // A player who connects later is shown it at once.
    let sends = s.client_hello(&crate::test_support::hello_of(nm_at(addr(2))), addr(2));
    assert_eq!(shown_variant(&sends, addr(2), van), Some([Some(3), Some(0)]));
}

#[test]
fn a_variant_is_extras_the_model_has_once_each() {
    let mut s = session();
    assert_eq!(
        mule(&mut s, Some([Some(4), None])).map(|_| ()),
        Err(ApiError::VehicleNoExtra(MULE, 4))
    );
    assert_eq!(
        mule(&mut s, Some([Some(1), Some(1)])).map(|_| ()),
        Err(ApiError::VehicleExtraTwice(1))
    );
    let (van, _) = mule(&mut s, Some([None, None])).expect("no extras");
    assert_eq!(s.api().vehicle(van).expect("van").variant, [None, None]);
    assert_eq!(
        s.api().set_vehicle_variant(van, [None, Some(5)]).map(|_| ()),
        Err(ApiError::VehicleNoExtra(MULE, 5))
    );
}

#[test]
fn a_new_vehicle_without_a_variant_shows_extras_of_its_model() {
    let mut s = session();
    for _ in 0..32 {
        let (van, _) = mule(&mut s, None).expect("a Mule");
        let [first, second] = s.api().vehicle(van).expect("van").variant;
        assert!(first.is_none_or(|e| e < 4), "{first:?}");
        assert_eq!(second, None, "a Mule has no rule for a second extra");
    }
}

#[test]
fn another_variant_shows_anew_on_every_copy_and_a_respawn_keeps_it() {
    let mut s = session();
    join(&mut s, addr(1));
    join(&mut s, addr(2));
    let (van, _) = mule(&mut s, Some([Some(0), None])).expect("a Mule");
    s.tick();
    s.api().put_player_in_vehicle(PlayerId(0), van, 0).expect("driver");
    s.tick();

    let sends = s
        .api()
        .set_vehicle_variant(van, [Some(2), Some(1)])
        .expect("other extras");
    for to in [addr(1), addr(2)] {
        assert_eq!(shown_variant(&sends, to, van), Some([Some(2), Some(1)]));
        // The new copy takes the tuning and handling afresh, as after a model change.
        let show = sends
            .iter()
            .position(|x| x.to.contains(&to) && matches!(x.packet, Outbound::VehicleSync { active: true, .. }))
            .expect("a show");
        assert!(sends[show..].iter().any(|x| x.to.contains(&to)
            && matches!(x.packet, Outbound::VehicleTuning { vehicle_id, .. } if vehicle_id == van.0)));
        assert!(sends[show..].iter().any(|x| x.to.contains(&to)
            && matches!(x.packet, Outbound::VehicleHandling { vehicle_id, .. } if vehicle_id == van.0)));
    }
    assert!(
        sends
            .iter()
            .all(|x| !matches!(x.packet, Outbound::VehicleOccupancy { .. })),
        "the driver stays in"
    );
    assert_eq!(s.api().player_vehicle(PlayerId(0)), Some((van, 0)));
    assert!(
        s.api()
            .set_vehicle_variant(van, [Some(2), Some(1)])
            .expect("the same")
            .is_empty()
    );
    assert!(
        s.api()
            .set_vehicle_variant(van, [Some(1), Some(2)])
            .expect("the same extras in the other slots")
            .is_empty()
    );

    let sends = s.api().respawn_vehicle(van).expect("respawn");
    assert_eq!(shown_variant(&sends, addr(2), van), Some([Some(2), Some(1)]));
}

#[test]
fn a_model_change_shows_extras_of_the_new_model_and_a_wreck_keeps_its_own() {
    let mut s = session();
    join(&mut s, addr(1));
    let (van, _) = mule(&mut s, Some([Some(3), None])).expect("a Mule");
    s.tick();
    let sends = s.api().set_vehicle_model(van, SULTAN).expect("a car without extras");
    assert_eq!(shown_variant(&sends, addr(1), van), Some([None, None]));

    s.api().set_vehicle_model(van, MULE).expect("a Mule again");
    s.api().set_vehicle_variant(van, [Some(1), None]).expect("extras");
    enter(&mut s, addr(1), 1, van.0, 0);
    explode(&mut s, addr(1), 2, van.0, 0);
    assert_eq!(
        s.api().set_vehicle_variant(van, [None, None]).map(|_| ()),
        Err(ApiError::VehicleWrecked(van))
    );
}
