//! Clothing of the player character (ADR 0086): the owner and its viewers, a show, skin changes, actors and the
//! clothing items of a resource run.

use std::sync::Arc;

use super::*;
use crate::client_files::ClientResource;
use crate::clothing::{default_outfit, game_item};
use crate::protocol::{CLOTHING_SLOTS, FIRST_RESOURCE_ITEM, RESOURCE_CLOTHING_ENTRY_LEN};
use crate::resource_models::DeclaredClothing;
use crate::sdk::{ActorParams, ApiError};
use crate::test_support::TEST_BINDING;

const TORSO: usize = 0;
const SHOES: usize = 3;
const HAT: usize = 16;

// The outfits about player `id` among `sends`, by recipient.
fn clothes_sent(sends: &[Send], id: u32) -> Vec<(SocketAddr, [u16; CLOTHING_SLOTS])> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::PlayerClothes { id: of, items, .. } if of == id => Some((snd.to[0], items)),
            _ => None,
        })
        .collect();
    out.sort();
    out
}

fn actor_clothes_sent(sends: &[Send]) -> Vec<[u16; CLOTHING_SLOTS]> {
    sends
        .iter()
        .filter_map(|snd| match snd.packet {
            Outbound::ActorState {
                active: true, clothes, ..
            } => Some(clothes),
            _ => None,
        })
        .collect()
}

// The player's items by slot name, as Lua reads them.
fn worn(s: &mut Session, id: u32) -> Vec<(&'static str, String)> {
    s.api().clothes(PlayerId(id)).expect("known")
}

fn default_names() -> Vec<(&'static str, String)> {
    [
        ("torso", "vest"),
        ("hair", "player_face"),
        ("legs", "jeansdenim"),
        ("shoes", "sneakerbincblk"),
    ]
    .iter()
    .map(|&(slot, item)| (slot, item.to_string()))
    .collect()
}

fn newcomer(s: &mut Session, a: SocketAddr) -> Vec<Send> {
    s.client_hello(
        &crate::session::Hello {
            version: crate::protocol::PROTOCOL_VERSION,
            name: nm_at(a),
            binding: TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        a,
    )
}

fn item(name: &str) -> u16 {
    game_item(name).expect("a game item")
}

fn run(name: &str, items: &[(&str, u8)]) -> Arc<ClientResource> {
    let clothes = items
        .iter()
        .map(|&(item, slot)| DeclaredClothing {
            name: item.to_string(),
            slot,
            mesh: vec![7; 16],
            images: Vec::new(),
        })
        .collect();
    Arc::new(
        ClientResource::with_parts(
            name,
            1,
            Vec::new(),
            crate::client_files::DeclaredParts {
                clothes,
                ..Default::default()
            },
        )
        .unwrap(),
    )
}

// The (item, slot, file) entries of every ResourceClothes among `sends` to `to`.
fn items_announced(sends: &[Send], to: SocketAddr) -> Vec<(u16, u8, u16)> {
    sends
        .iter()
        .filter(|snd| snd.to.contains(&to))
        .flat_map(|snd| match &snd.packet {
            Outbound::ResourceClothes { count, entries, .. } => entries
                [..usize::from(*count) * RESOURCE_CLOTHING_ENTRY_LEN]
                .chunks(RESOURCE_CLOTHING_ENTRY_LEN)
                .map(|e| (u16::from_le_bytes([e[0], e[1]]), e[2], u16::from_le_bytes([e[4], e[5]])))
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn a_player_starts_in_the_default_outfit() {
    let mut s = session();
    join(&mut s, addr(1));
    assert_eq!(worn(&mut s, 0), default_names());
}

#[test]
fn wearing_an_item_tells_the_owner_and_the_players_it_is_shown_to() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sends = s.api().wear_clothes(PlayerId(0), "tshirtwhite").expect("a game item");
    let mut expected = default_outfit();
    expected[TORSO] = item("tshirtwhite");
    assert_eq!(clothes_sent(&sends, 0), vec![(addr(1), expected), (addr(2), expected)]);

    let sends = s.api().wear_clothes(PlayerId(0), "cowboy").expect("a hat");
    expected[HAT] = item("cowboy");
    assert_eq!(clothes_sent(&sends, 0), vec![(addr(1), expected), (addr(2), expected)]);

    let sends = s.api().remove_clothes(PlayerId(0), "torso").expect("a slot");
    expected[TORSO] = item("vest");
    assert_eq!(clothes_sent(&sends, 0), vec![(addr(1), expected), (addr(2), expected)]);
    let sends = s.api().remove_clothes(PlayerId(0), "hat").expect("a slot");
    expected[HAT] = 0;
    assert_eq!(clothes_sent(&sends, 0), vec![(addr(1), expected), (addr(2), expected)]);
}

#[test]
fn an_unknown_item_or_slot_changes_nothing() {
    let mut s = session();
    join(&mut s, addr(1));
    for bad in ["", "tshirt", "no_such_look", "fashion.jacket", "TSHIRTWHITE"] {
        assert_eq!(
            s.api().wear_clothes(PlayerId(0), bad),
            Err(ApiError::UnknownClothingItem),
            "{bad:?}"
        );
    }
    assert_eq!(
        s.api().remove_clothes(PlayerId(0), "feet"),
        Err(ApiError::UnknownClothingSlot)
    );
    assert_eq!(
        s.api().wear_clothes(PlayerId(7), "vest"),
        Err(ApiError::PlayerNotFound(PlayerId(7)))
    );
    assert_eq!(worn(&mut s, 0), default_names());
}

#[test]
fn a_new_viewer_gets_the_outfit_in_the_show() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api().set_virtual_world(PlayerId(1), 1).expect("move the viewer away");
    s.api().wear_clothes(PlayerId(0), "cowboyboot2").expect("shoes");
    let sends = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    let mut expected = default_outfit();
    expected[SHOES] = item("cowboyboot2");
    assert_eq!(clothes_sent(&sends, 0), vec![(addr(2), expected)]);
}

#[test]
fn the_outfit_stays_through_a_skin_change() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api().wear_clothes(PlayerId(0), "tshirtwhite").expect("a top");
    s.api().set_skin(PlayerId(0), 28, 1).expect("another skin");
    s.api().set_skin(PlayerId(0), 0, 1).expect("the player character");
    let mut expected = default_names();
    expected[TORSO] = ("torso", "tshirtwhite".to_string());
    assert_eq!(worn(&mut s, 0), expected);
}

#[test]
fn an_actor_wears_and_shows_its_outfit() {
    let mut s = session();
    join(&mut s, addr(1));
    let pos = s.api().spawn_point().pos;
    let params = ActorParams {
        model: 0,
        variant: 1,
        pos: [pos[0] + 5.0, pos[1], pos[2]],
        heading: 0.0,
        scope: WorldScope::default(),
        on_ground: false,
    };
    let (id, sends) = s.api().add_actor(params).expect("valid");
    assert_eq!(actor_clothes_sent(&sends), vec![default_outfit()]);
    let sends = s.api().wear_actor_clothes(id, "hairred").expect("a haircut");
    let mut expected = default_outfit();
    expected[1] = item("hairred");
    assert_eq!(actor_clothes_sent(&sends), vec![expected]);
    let names = s.api().actor_clothes(id).expect("known");
    assert!(names.contains(&("hair", "hairred".to_string())));
    assert_eq!(
        s.api().wear_actor_clothes(id, "nope"),
        Err(ApiError::UnknownClothingItem)
    );
}

#[test]
fn a_resource_item_is_announced_worn_by_its_name_and_taken_off_when_the_resource_stops() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sends = s
        .api()
        .add_client_resource(run("fashion", &[("jacket", 0), ("crown", 16)]))
        .expect("fits");
    // Items go in name order of the manifest, numbered from the first resource item number.
    assert_eq!(
        items_announced(&sends, addr(1)),
        vec![(FIRST_RESOURCE_ITEM, 0, 0), (FIRST_RESOURCE_ITEM + 1, 16, 1)]
    );
    s.api()
        .wear_clothes(PlayerId(0), "fashion.crown")
        .expect("a resource item");
    s.api()
        .wear_clothes(PlayerId(0), "fashion.jacket")
        .expect("a resource item");
    s.api().wear_clothes(PlayerId(0), "cowboyboot2").expect("a game item");
    let names = worn(&mut s, 0);
    assert!(names.contains(&("torso", "fashion.jacket".to_string())));
    assert!(names.contains(&("hat", "fashion.crown".to_string())));

    let sends = s.api().remove_client_resource("fashion");
    let mut expected = default_outfit();
    expected[SHOES] = item("cowboyboot2");
    assert_eq!(clothes_sent(&sends, 0), vec![(addr(1), expected), (addr(2), expected)]);
    // The items come off before the run goes, on every lane.
    for to in [addr(1), addr(2)] {
        let clothes = sends
            .iter()
            .position(|snd| snd.to.contains(&to) && matches!(snd.packet, Outbound::PlayerClothes { .. }));
        let remove = sends
            .iter()
            .position(|snd| snd.to.contains(&to) && matches!(snd.packet, Outbound::ResourceRemove { .. }));
        assert!(clothes < remove, "{to}");
    }
    assert_eq!(
        s.api().wear_clothes(PlayerId(0), "fashion.crown"),
        Err(ApiError::UnknownClothingItem)
    );
}

#[test]
fn a_newcomer_gets_the_items_of_the_running_resources() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api()
        .add_client_resource(run("fashion", &[("jacket", 0)]))
        .expect("fits");
    let sends = newcomer(&mut s, addr(2));
    assert_eq!(items_announced(&sends, addr(2)), vec![(FIRST_RESOURCE_ITEM, 0, 0)]);
}

// The index of the first send to `to` that `matches` picks.
fn first_to(sends: &[Send], to: SocketAddr, matches: impl Fn(&Outbound) -> bool) -> Option<usize> {
    sends
        .iter()
        .position(|snd| snd.to.contains(&to) && matches(&snd.packet))
}

#[test]
fn an_outfit_a_full_queue_held_back_goes_before_the_resource_is_removed() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, the viewer
    s.api()
        .add_client_resource(run("fashion", &[("jacket", 0)]))
        .expect("fits");
    s.api()
        .wear_clothes(PlayerId(0), "fashion.jacket")
        .expect("a resource item");
    s.saturate_reliable_tx(1);
    let held_back = s.api().wear_clothes(PlayerId(0), "tshirtwhite").expect("a game item");
    assert!(
        clothes_sent(&held_back, 0).iter().all(|&(to, _)| to != addr(2)),
        "the viewer's queue is full"
    );

    let sends = s.api().remove_client_resource("fashion");
    let clothes = first_to(&sends, addr(2), |p| matches!(p, Outbound::PlayerClothes { id: 0, .. }));
    let remove = first_to(&sends, addr(2), |p| matches!(p, Outbound::ResourceRemove { .. }));
    assert!(clothes.is_some() && clothes < remove, "{sends:?}");
}

#[test]
fn an_actor_takes_a_resource_item_off_before_the_resource_is_removed_over_a_crowded_queue() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api()
        .add_client_resource(run("fashion", &[("crown", 16)]))
        .expect("fits");
    let pos = s.api().spawn_point().pos;
    let params = ActorParams {
        model: 0,
        variant: 1,
        pos: [pos[0] + 5.0, pos[1], pos[2]],
        heading: 0.0,
        scope: WorldScope::default(),
        on_ground: false,
    };
    let (id, _) = s.api().add_actor(params).expect("valid");
    s.api()
        .wear_actor_clothes(id, "fashion.crown")
        .expect("a resource item");
    // Room for a few packets only: an ordinary actor resend waits for more.
    s.fill_reliable_tx(0, 4);

    let sends = s.api().remove_client_resource("fashion");
    let undressed = first_to(
        &sends,
        addr(1),
        |p| matches!(p, Outbound::ActorState { active: true, clothes, .. } if clothes[HAT] == 0),
    );
    let remove = first_to(&sends, addr(1), |p| matches!(p, Outbound::ResourceRemove { .. }));
    assert!(undressed.is_some() && undressed < remove, "{sends:?}");
}

#[test]
fn a_player_whose_hide_waits_for_room_takes_a_resource_item_off_before_the_resource_is_removed() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, the viewer
    s.api()
        .add_client_resource(run("fashion", &[("jacket", 0)]))
        .expect("fits");
    s.api()
        .wear_clothes(PlayerId(0), "fashion.jacket")
        .expect("a resource item");
    s.saturate_reliable_tx(1);
    let away = s.api().set_virtual_world(PlayerId(0), 1).expect("known id");
    assert!(
        !away
            .iter()
            .any(|snd| snd.to == vec![addr(2)] && matches!(snd.packet, Outbound::PlayerStreamOut { id: 0, .. })),
        "the viewer's queue is full: the hide waits"
    );

    let sends = s.api().remove_client_resource("fashion");
    let clothes = first_to(&sends, addr(2), |p| matches!(p, Outbound::PlayerClothes { id: 0, .. }));
    let remove = first_to(&sends, addr(2), |p| matches!(p, Outbound::ResourceRemove { .. }));
    assert!(clothes.is_some() && clothes < remove, "{sends:?}");
}

#[test]
fn a_viewer_keeps_a_players_outfit_only_until_its_hide_is_queued() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0, the viewer
    join(&mut s, addr(2)); // id 1
    assert_eq!(s.held_outfits_for_test(&addr(1)), 1, "shown with its outfit");

    s.saturate_reliable_tx(0);
    let _ = s.api().set_virtual_world(PlayerId(1), 1).expect("known id");
    assert_eq!(
        s.held_outfits_for_test(&addr(1)),
        1,
        "the hide waits: the client still holds the player"
    );

    s.handle(Inbound::ClientAck { ack: 10_000 }, addr(1));
    let tick = s.tick();
    assert!(
        tick.iter()
            .any(|snd| snd.to == vec![addr(1)] && matches!(snd.packet, Outbound::PlayerStreamOut { id: 1, .. }))
    );
    assert_eq!(
        s.held_outfits_for_test(&addr(1)),
        0,
        "every player a viewer has seen would stay otherwise"
    );
}

#[test]
fn a_stop_sends_no_outfit_that_holds_none_of_the_resources_items() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1, the viewer
    s.api()
        .add_client_resource(run("fashion", &[("jacket", 0)]))
        .expect("fits");
    s.saturate_reliable_tx(1);
    s.api().wear_clothes(PlayerId(0), "tshirtwhite").expect("a game item");

    let sends = s.api().remove_client_resource("fashion");
    assert!(clothes_sent(&sends, 0).is_empty(), "{sends:?}");
}
