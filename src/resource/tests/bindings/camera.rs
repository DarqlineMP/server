//! Camera bindings: spectating and its loss.

use super::*;
use crate::test_support::Harness;

// Players 0 and 1 spectating player 2, who has just changed world: both spectates are lost.
fn two_lost_spectates(session: &mut Session) {
    for (n, id) in [(1, 0), (2, 1), (3, 2)] {
        connect(session, host_addr(n));
        spawn_player(session, host_addr(n), id);
    }
    for id in [0, 1] {
        session
            .api()
            .spectate(PlayerId(id), PlayerId(2), None, None)
            .expect("spectate");
    }
    session.api().set_virtual_world(PlayerId(2), 5).expect("world");
}

#[test]
fn a_spectate_lost_handler_that_kicks_ends_the_loss_of_that_player() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("spectate_lost", dlmp.root, function(p, target)
                probe("lost by " .. target:id())
                dlmp.get_player(1 - p:id()):kick("bye")
            end)
            "#,
    );
    two_lost_spectates(&mut h.session);

    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(*log.borrow(), vec!["lost by 2"]);
}

#[test]
fn a_spectator_gone_before_the_settlement_gets_no_spectate_lost() {
    let mut h = Harness::new();
    let (_id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("spectate_lost", dlmp.root, function(p)
                probe("lost " .. p:id())
            end)
            "#,
    );
    two_lost_spectates(&mut h.session);
    h.session.api().kick(PlayerId(0), "bye").expect("kick");

    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(*log.borrow(), vec!["lost 1"]);
}

#[test]
fn a_spectated_vehicle_is_the_target_and_comes_back_in_spectate_lost() {
    let mut h = Harness::new();
    connect(&mut h.session, host_addr(1));
    spawn_player(&mut h.session, host_addr(1), 0);
    let (id, log) = start_with_probe(
        &mut h,
        "t",
        r#"
            dlmp.add_event_handler("spectate_lost", dlmp.root, function(p, target)
                probe("lost " .. tostring(target == car))
            end)
            "#,
    );
    assert!(eval(
        &mut h,
        id,
        r#"
            car = dlmp.create_vehicle({ model = 411, x = 3000, y = 0, z = 3 })
            local p = dlmp.get_player(0)
            return p:spectate(car) == true and p:spectate_target() == car and p:camera_mode() == "spectate"
        "#
    ));
    assert!(eval(
        &mut h,
        id,
        "return dlmp.get_player(0):set_virtual_world(5) == true"
    ));

    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(*log.borrow(), vec!["lost true"]);
    assert!(eval(&mut h, id, "return dlmp.get_player(0):spectate_target() == nil"));
}
