//! The id index of the client registry: every lookup by id follows registration, removal and id reuse.

use super::super::*;
use crate::test_support::{TEST_BINDING, addr, nm_at};

fn register(r: &mut Roster, a: SocketAddr) -> u32 {
    r.register(a, nm_at(a), TEST_BINDING).expect("a free slot").0
}

#[test]
fn id_lookup_follows_registration_and_removal() {
    let mut r = Roster::new(Instant::now());
    assert_eq!((register(&mut r, addr(1)), register(&mut r, addr(2))), (0, 1));
    assert_eq!(r.clients.entry_by_id(1).map(|(a, _)| *a), Some(addr(2)));

    assert_eq!(r.remove_by_id(0).map(|(a, _)| a), Some(addr(1)));
    assert!(!r.player_exists(0));
    assert!(r.clients.by_id(0).is_none() && r.clients.by_id_mut(0).is_none());
    assert_eq!(
        r.clients.by_id(1).map(|c| c.player.id),
        Some(1),
        "the other player stays"
    );
    assert_eq!(r.remove_by_id(0), None);
}

#[test]
fn reused_id_resolves_to_the_newcomer() {
    let mut r = Roster::new(Instant::now());
    register(&mut r, addr(1));
    register(&mut r, addr(2));
    r.remove_by_id(0);
    r.free_slot(0);
    assert_eq!(register(&mut r, addr(3)), 0, "the lowest free id");
    assert_eq!(r.clients.entry_by_id_mut(0).map(|(a, _)| *a), Some(addr(3)));
    assert_eq!(r.id_at(addr(1)), None);
    assert_eq!(r.remove_by_id(0).map(|(a, _)| a), Some(addr(3)));
    assert_eq!(r.clients.len(), 1);
    assert_eq!(r.clients.entry_by_id(1).map(|(a, _)| *a), Some(addr(2)));
}
