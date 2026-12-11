//! Animation blocks of resources (ADR 0088): the blocks of a run with their numbers, `<resource>.<block>` clips played
//! on players and actors, a player's or an actor's replaced clips told to every client it is shown to, and a resource
//! stop.

use std::sync::Arc;

use super::*;
use crate::client_files::{ClientResource, DeclaredParts};
use crate::protocol::{
    ANIMATION_REPLACEMENT_ENTRY_LEN, ENTITY_ACTOR, ENTITY_PLAYER, GAME_ANIM_BLOCK_LEN, GAME_ANIM_CLIP_LEN,
    MAX_ANIMATION_REPLACEMENTS, MAX_RESOURCE_ANIMATION_BLOCKS, RESOURCE_ANIMATION_ENTRY_LEN,
};
use crate::resource_animations::DeclaredBlock;
use crate::roster::EntityKey;
use crate::sdk::{ActorParams, ApiError};

fn anim_run(name: &str, blocks: &[(&str, &[&str])]) -> Arc<ClientResource> {
    let animations = blocks
        .iter()
        .map(|&(block, clips)| DeclaredBlock {
            name: block.to_string(),
            bytes: vec![7; 16],
            clips: clips.iter().map(|c| c.to_string()).collect(),
        })
        .collect();
    Arc::new(
        ClientResource::with_parts(
            name,
            1,
            Vec::new(),
            DeclaredParts {
                animations,
                ..Default::default()
            },
        )
        .unwrap(),
    )
}

// `join`, with what the newcomer's handshake and spawn send.
fn join_with_sends(s: &mut Session, a: SocketAddr) -> (PlayerId, Vec<Send>) {
    let hello = crate::session::Hello {
        version: crate::protocol::PROTOCOL_VERSION,
        name: crate::test_support::nm_at(a),
        binding: crate::test_support::TEST_BINDING,
        password_proof: [0; 32],
        credential: crate::protocol::HelloCredential::NONE,
    };
    let mut sends = s.client_hello(&hello, a);
    s.seal_reliable();
    let id = match sends.first().map(|x| &x.packet) {
        Some(Outbound::ServerHello { id, .. }) => PlayerId(*id),
        other => panic!("expected ServerHello, got {other:?}"),
    };
    let sp = s.api().spawn_point();
    s.api().spawn_player(id, sp, 28, 1).expect("arm connect spawn");
    sends.extend(s.handle(Inbound::RequestSpawn, a));
    s.seal_reliable();
    (id, sends)
}

fn actor_near(s: &mut Session) -> crate::sdk::ActorId {
    let at = s.api().spawn_point().pos;
    let params = ActorParams {
        model: 28,
        variant: 1,
        pos: [at[0] + 5.0, at[1], at[2]],
        heading: 0.0,
        scope: WorldScope::default(),
        on_ground: false,
    };
    s.api().add_actor(params).expect("valid").0
}

// The blocks ResourceAnimations announced to `to`: (number, file, name).
fn blocks_announced(sends: &[Send], to: SocketAddr) -> Vec<(u16, u16, String)> {
    sends
        .iter()
        .filter(|snd| snd.to.contains(&to))
        .flat_map(|snd| match &snd.packet {
            Outbound::ResourceAnimations { count, entries, .. } => entries
                [..usize::from(*count) * RESOURCE_ANIMATION_ENTRY_LEN]
                .chunks(RESOURCE_ANIMATION_ENTRY_LEN)
                .map(|e| {
                    let name = e[4..].iter().take_while(|&&b| b != 0).map(|&b| b as char).collect();
                    (u16::from_le_bytes([e[0], e[1]]), u16::from_le_bytes([e[2], e[3]]), name)
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

fn text(field: &[u8]) -> String {
    field.iter().take_while(|&&b| b != 0).map(|&b| b as char).collect()
}

// The replacement sets of (kind, id) among `sends`, by recipient: (game block, game clip, block number, clip) each.
type Entry = (String, String, u16, u16);
fn sets_sent(sends: &[Send], kind: u8, id: u32) -> Vec<(SocketAddr, Vec<Entry>)> {
    let mut out: Vec<_> = sends
        .iter()
        .filter_map(|snd| match &snd.packet {
            Outbound::AnimationReplacements {
                kind: k,
                id: of,
                count,
                entries,
                ..
            } if *k == kind && *of == id => {
                let entries = entries[..usize::from(*count) * ANIMATION_REPLACEMENT_ENTRY_LEN]
                    .chunks(ANIMATION_REPLACEMENT_ENTRY_LEN)
                    .map(|e| {
                        let n = &e[GAME_ANIM_BLOCK_LEN + GAME_ANIM_CLIP_LEN..];
                        (
                            text(&e[..GAME_ANIM_BLOCK_LEN]),
                            text(&e[GAME_ANIM_BLOCK_LEN..GAME_ANIM_BLOCK_LEN + GAME_ANIM_CLIP_LEN]),
                            u16::from_le_bytes([n[0], n[1]]),
                            u16::from_le_bytes([n[2], n[3]]),
                        )
                    })
                    .collect();
                Some((snd.to[0], entries))
            }
            _ => None,
        })
        .collect();
    out.sort();
    out
}

fn clears_to(sends: &[Send], id: u32) -> Vec<SocketAddr> {
    let mut out: Vec<SocketAddr> = sends
        .iter()
        .filter(|snd| matches!(snd.packet, Outbound::ClearAnimations { id: of, .. } if of == id))
        .map(|snd| snd.to[0])
        .collect();
    out.sort();
    out
}

#[test]
fn a_run_announces_its_blocks_with_numbers_of_their_own() {
    let mut s = session();
    join(&mut s, addr(1));
    let sends = s
        .api()
        .add_client_resource(anim_run(
            "gm",
            &[("dances", &["wave", "armsup"]), ("walks", &["strut"])],
        ))
        .expect("fits");
    let announced = blocks_announced(&sends, addr(1));
    assert_eq!(announced.len(), 2);
    assert_eq!((announced[0].2.as_str(), announced[1].2.as_str()), ("dances", "walks"));
    assert!(announced.iter().all(|&(number, _, _)| number != 0));
    assert_ne!(announced[0].0, announced[1].0);
    let again = s
        .api()
        .add_client_resource(anim_run("gm", &[("dances", &["wave"])]))
        .expect("fits");
    let renumbered = blocks_announced(&again, addr(1));
    assert!(announced.iter().all(|&(number, _, _)| number != renumbered[0].0));
    // A newcomer gets the blocks with the run's other parts.
    let (_, sends) = join_with_sends(&mut s, addr(2));
    assert_eq!(blocks_announced(&sends, addr(2)), renumbered);
}

#[test]
fn a_run_past_the_block_or_clip_limit_of_the_server_is_refused() {
    let mut s = session();
    let blocks: Vec<String> = (0..MAX_RESOURCE_ANIMATION_BLOCKS).map(|i| format!("b{i}")).collect();
    let blocks: Vec<(&str, &[&str])> = blocks.iter().map(|b| (b.as_str(), &["c"][..])).collect();
    s.api().add_client_resource(anim_run("full", &blocks)).expect("fits");
    assert!(s.api().add_client_resource(anim_run("more", &[("b", &["c"])])).is_err());
    // A restart of the same resource replaces its own blocks.
    assert!(s.api().add_client_resource(anim_run("full", &blocks)).is_ok());
    s.api().remove_client_resource("full");
    let clips: Vec<String> = (0..256).map(|i| format!("c{i}")).collect();
    let clips: Vec<&str> = clips.iter().map(String::as_str).collect();
    let two = [("a", &clips[..]), ("b", &clips[..])];
    s.api()
        .add_client_resource(anim_run("big", &two))
        .expect("512 clips fit");
    assert!(s.api().add_client_resource(anim_run("more", &[("b", &["c"])])).is_err());
}

#[test]
fn a_clip_of_a_resource_plays_only_from_a_running_block() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api()
        .add_client_resource(anim_run("gm", &[("dances", &["wave"])]))
        .expect("fits");
    let actor = actor_near(&mut s);
    assert!(
        s.api()
            .apply_animation(PlayerId(0), "gm.dances", "wave", looped_anim())
            .is_ok()
    );
    assert!(
        s.api()
            .apply_animation(PlayerId(0), "GM.Dances", "WAVE", looped_anim())
            .is_ok(),
        "letter case is ignored"
    );
    assert!(
        s.api()
            .apply_actor_animation(actor, "gm.dances", "wave", looped_anim())
            .is_ok()
    );
    for (lib, name) in [("gm.dances", "bow"), ("gm.none", "wave"), ("other.dances", "wave")] {
        assert_eq!(
            s.api().apply_animation(PlayerId(0), lib, name, looped_anim()),
            Err(ApiError::UnknownResourceClip),
            "{lib}/{name}"
        );
        assert_eq!(
            s.api().apply_actor_animation(actor, lib, name, looped_anim()),
            Err(ApiError::UnknownResourceClip),
            "{lib}/{name}"
        );
    }
    assert!(
        s.api()
            .apply_animation(PlayerId(0), "DANCING", "no_such_clip", looped_anim())
            .is_ok(),
        "a library of the game is not checked"
    );
}

#[test]
fn a_replacement_goes_to_every_client_the_ped_is_shown_to() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    let sends = s
        .api()
        .add_client_resource(anim_run("gm", &[("walks", &["strut", "lean"])]))
        .expect("fits");
    let walks = blocks_announced(&sends, addr(1))[0].0;
    let key = EntityKey::Player(0);
    let sends = s
        .api()
        .replace_animation(key, "ped", "walk_civi", "gm.walks/strut")
        .expect("replaced");
    let set = vec![("ped".to_string(), "walk_civi".to_string(), walks, 0)];
    assert_eq!(
        sets_sent(&sends, ENTITY_PLAYER, 0),
        vec![(addr(1), set.clone()), (addr(2), set)]
    );
    let sends = s
        .api()
        .replace_animation(key, "PED", "WALK_civi", "gm.walks/LEAN")
        .expect("the same game clip again");
    let set = vec![("PED".to_string(), "WALK_civi".to_string(), walks, 1)];
    assert_eq!(sets_sent(&sends, ENTITY_PLAYER, 0)[0].1, set);
    s.api()
        .replace_animation(key, "ped", "IDLE_stance", "gm.walks/lean")
        .expect("replaced");
    assert_eq!(
        s.api().replaced_animations(key),
        Some(vec![
            ("PED/WALK_civi".to_string(), "gm.walks/lean".to_string()),
            ("ped/IDLE_stance".to_string(), "gm.walks/lean".to_string()),
        ])
    );
    let sends = s
        .api()
        .replace_animation(key, "ped", "IDLE_stance", "gm.walks/lean")
        .expect("unchanged");
    assert!(sets_sent(&sends, ENTITY_PLAYER, 0).is_empty());
    let sends = s
        .api()
        .restore_animation(key, Some(("ped", "walk_civi")))
        .expect("restored");
    assert_eq!(sets_sent(&sends, ENTITY_PLAYER, 0)[0].1.len(), 1);
    let sends = s.api().restore_animation(key, None).expect("all restored");
    assert_eq!(
        sets_sent(&sends, ENTITY_PLAYER, 0),
        vec![(addr(1), Vec::new()), (addr(2), Vec::new())]
    );
    assert_eq!(s.api().replaced_animations(key), Some(Vec::new()));
    // An actor's set as well.
    let actor = actor_near(&mut s);
    let sends = s
        .api()
        .replace_animation(EntityKey::Actor(actor.0), "ped", "IDLE_stance", "gm.walks/lean")
        .expect("replaced");
    assert_eq!(sets_sent(&sends, ENTITY_ACTOR, actor.0).len(), 2);
}

#[test]
fn a_client_gets_the_set_when_the_ped_is_shown_and_a_skin_change_keeps_it() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    s.api()
        .add_client_resource(anim_run("gm", &[("walks", &["strut"])]))
        .expect("fits");
    let key = EntityKey::Player(0);
    s.api()
        .replace_animation(key, "ped", "walk_civi", "gm.walks/strut")
        .expect("replaced");
    let (_, mut sends) = join_with_sends(&mut s, addr(2));
    sends.extend(s.tick());
    assert_eq!(
        sets_sent(&sends, ENTITY_PLAYER, 0).len(),
        1,
        "the newcomer gets it with the show"
    );
    assert_eq!(sets_sent(&sends, ENTITY_PLAYER, 0)[0].0, addr(2));
    s.api().set_skin(PlayerId(0), 28, 1).expect("another skin");
    assert_eq!(s.api().replaced_animations(key).map(|r| r.len()), Some(1));
    // Hidden and shown again with the same set: the client has it.
    s.api().set_virtual_world(PlayerId(1), 1).expect("away");
    let sends = s.api().set_virtual_world(PlayerId(1), 0).expect("back");
    assert!(sets_sent(&sends, ENTITY_PLAYER, 0).is_empty());
}

#[test]
fn a_resource_stop_stops_its_clips_and_takes_its_replacements_off() {
    let mut s = session();
    join(&mut s, addr(1)); // id 0
    join(&mut s, addr(2)); // id 1
    s.api()
        .add_client_resource(anim_run("gm", &[("dances", &["wave"])]))
        .expect("fits");
    s.api()
        .add_client_resource(anim_run("other", &[("walks", &["strut"])]))
        .expect("fits");
    let actor = actor_near(&mut s);
    s.api()
        .apply_animation(PlayerId(0), "gm.dances", "wave", looped_anim())
        .expect("plays");
    s.api()
        .apply_animation(PlayerId(1), "DANCING", "dnce_m_a", looped_anim())
        .expect("plays");
    s.api()
        .apply_actor_animation(actor, "gm.dances", "wave", looped_anim())
        .expect("plays");
    let key = EntityKey::Player(1);
    s.api()
        .replace_animation(key, "ped", "walk_civi", "gm.dances/wave")
        .expect("replaced");
    s.api()
        .replace_animation(key, "ped", "IDLE_stance", "other.walks/strut")
        .expect("replaced");
    let mut sends = s.api().remove_client_resource("gm");
    assert_eq!(clears_to(&sends, 0), vec![addr(1), addr(2)]);
    assert!(clears_to(&sends, 1).is_empty(), "a game clip plays on");
    assert!(s.api().actor_animation(actor) == Some(None));
    assert_eq!(
        s.api().replaced_animations(key),
        Some(vec![("ped/IDLE_stance".to_string(), "other.walks/strut".to_string())])
    );
    sends.extend(s.tick());
    assert_eq!(sets_sent(&sends, ENTITY_PLAYER, 1).len(), 2);
    assert_eq!(sets_sent(&sends, ENTITY_PLAYER, 1)[0].1.len(), 1);
    assert_eq!(
        s.api().apply_animation(PlayerId(0), "gm.dances", "wave", looped_anim()),
        Err(ApiError::UnknownResourceClip)
    );
}

#[test]
fn a_replacement_that_names_nothing_it_can_be_is_refused() {
    let mut s = session();
    join(&mut s, addr(1));
    s.api()
        .add_client_resource(anim_run("gm", &[("walks", &["strut"])]))
        .expect("fits");
    let key = EntityKey::Player(0);
    for (lib, name) in [
        ("", "walk_civi"),
        ("gm.walks", "strut"),
        ("ped", "walk civi"),
        (&"p".repeat(16)[..], "a"),
    ] {
        assert_eq!(
            s.api().replace_animation(key, lib, name, "gm.walks/strut"),
            Err(ApiError::InvalidGameClip),
            "{lib}/{name}"
        );
    }
    for with in [
        "gm.walks",
        "gm.walks/none",
        "gm.none/strut",
        "strut",
        "other.walks/strut",
    ] {
        assert_eq!(
            s.api().replace_animation(key, "ped", "walk_civi", with),
            Err(ApiError::UnknownResourceClip),
            "{with}"
        );
    }
    for i in 0..MAX_ANIMATION_REPLACEMENTS {
        s.api()
            .replace_animation(key, "ped", &format!("clip{i}"), "gm.walks/strut")
            .expect("within the limit");
    }
    assert_eq!(
        s.api().replace_animation(key, "ped", "one_more", "gm.walks/strut"),
        Err(ApiError::TooManyAnimationReplacements)
    );
    assert_eq!(
        s.api()
            .replace_animation(EntityKey::Actor(999), "ped", "walk_civi", "gm.walks/strut"),
        Err(ApiError::ActorNotFound(crate::sdk::ActorId(999)))
    );
}
