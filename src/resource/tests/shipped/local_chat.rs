//! The shipped proximity chat: who hears a line, the whisper, shout and global commands, the bubble over the speaker
//! and what the resource's stop puts back.

use std::net::SocketAddr;
use std::time::Duration;

use super::{DEMO_SPAWN, host_addr, reply_text, run_chat, run_command, start_shipped, world_with};
use crate::protocol::{Frame, Inbound, Outbound};
use crate::sdk::PlayerId;
use crate::session::Send;
use crate::spawn::SpawnPoint;
use crate::test_support::{Harness, TempDir, connect};

// The resource's distances by default: the default voice distance, a quarter of it and twice it.
const SAY: f32 = 40.0;
const WHISPER: f32 = 10.0;
const SHOUT: f32 = 80.0;

// Connects peer `n` and spawns it `east` meters east of DEMO_SPAWN in `interior`, then moves it to `world`.
fn place(h: &mut Harness, n: u8, east: f32, interior: i32, world: u32) -> PlayerId {
    let pos = [DEMO_SPAWN.pos[0] + east, DEMO_SPAWN.pos[1], DEMO_SPAWN.pos[2]];
    place_at(h, n, pos, interior, world)
}

fn place_at(h: &mut Harness, n: u8, pos: [f32; 3], interior: i32, world: u32) -> PlayerId {
    let a = host_addr(n);
    let peer = connect(&mut h.session, a);
    let at = SpawnPoint {
        pos,
        heading: 0.0,
        interior,
    };
    h.session
        .api()
        .spawn_player(peer.id, at, 9, 1)
        .expect("arm connect spawn");
    h.session.handle(Inbound::RequestSpawn, a);
    let frame = Frame {
        pos,
        ..Default::default()
    };
    h.session.handle(Inbound::PlayerSync { seq: 1, frame }, a);
    if world != 0 {
        h.session.api().set_virtual_world(peer.id, world).expect("known id");
    }
    peer.id
}

// Player 0 at DEMO_SPAWN with the others around it: 1 at 5 m, 2 at 30 m, 3 at 60 m, 4 at 100 m; 5 next to it in
// another virtual world and 6 next to it in an interior.
fn crowd() -> Harness {
    let (mut h, _token) = world_with("local_chat");
    for (n, east) in [(2, 5.0), (3, 30.0), (4, 60.0), (5, 100.0)] {
        place(&mut h, n, east, 0, 0);
    }
    place(&mut h, 6, 1.0, 0, 7);
    place(&mut h, 7, 1.0, 3, 0);
    h.session.tick();
    h
}

fn text_of(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8(bytes[..end].to_vec()).expect("UTF-8")
}

// The recipients of player 0's chat lines and the text of the first one.
fn chat_lines(sends: &[Send]) -> (Vec<SocketAddr>, Option<String>) {
    let mut to = Vec::new();
    let mut text = None;
    for s in sends {
        if let Outbound::ChatMessage { id: 0, text: ref t, .. } = s.packet {
            to.extend(s.to.iter().copied());
            text.get_or_insert_with(|| text_of(&t[..]));
        }
    }
    to.sort();
    (to, text)
}

// The (time_ms, distance, text) of every bubble update over player 0.
fn bubbles(sends: &[Send]) -> Vec<(u32, f32, String)> {
    sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::PlayerChatBubble {
                id: 0,
                time_ms,
                distance,
                ref text,
                ..
            } => Some((time_ms, distance, text_of(&text[..]))),
            _ => None,
        })
        .collect()
}

fn peers(ns: &[u8]) -> Vec<SocketAddr> {
    ns.iter().map(|&n| host_addr(n)).collect()
}

#[test]
fn a_line_reaches_the_players_in_range_of_the_same_world_and_interior_with_a_bubble_as_far() {
    let mut h = crowd();
    let (cancelled, sends) = run_chat(&mut h, 0, "hello");
    assert!(cancelled, "the resource sends the line itself");
    assert_eq!(chat_lines(&sends), (peers(&[1, 2, 3]), Some("hello".into())));
    let shown = bubbles(&sends);
    assert!(!shown.is_empty(), "{sends:?}");
    assert!(
        shown
            .iter()
            .all(|(ms, distance, text)| *ms > 0 && *distance == SAY && text == "hello"),
        "{shown:?}"
    );
}

#[test]
fn a_whisper_carries_less_a_shout_more_and_global_chat_reaches_everyone() {
    let mut h = crowd();

    let (consumed, sends) = run_command(&mut h, 0, "w just us");
    assert!(consumed);
    assert_eq!(chat_lines(&sends), (peers(&[1, 2]), Some("[whisper] just us".into())));
    let shown = bubbles(&sends);
    assert!(!shown.is_empty() && shown.iter().all(|(_, d, t)| *d == WHISPER && t == "just us"));

    let (_, sends) = run_command(&mut h, 0, "s over here");
    assert_eq!(
        chat_lines(&sends),
        (peers(&[1, 2, 3, 4]), Some("[shout] over here".into()))
    );
    let shown = bubbles(&sends);
    assert!(!shown.is_empty() && shown.iter().all(|(_, d, t)| *d == SHOUT && t == "over here"));

    let (_, sends) = run_command(&mut h, 0, "o anyone");
    assert_eq!(
        chat_lines(&sends),
        (peers(&[1, 2, 3, 4, 5, 6, 7]), Some("[global] anyone".into()))
    );
    assert!(bubbles(&sends).is_empty(), "global chat shows no bubble");
}

#[test]
fn the_operator_s_say_distance_sets_every_distance_from_the_next_start() {
    let mut h = crowd();
    let root = TempDir::new("local-chat-settings");
    std::fs::create_dir_all(&root.0).expect("dir");
    let config = root.0.join("server.toml");
    std::fs::write(&config, "[resources.settings.local_chat]\nsay_distance = 24\n").expect("config");
    h.host.set_settings_file(config);
    let id = h.host.resource_id("local_chat").expect("running");
    let (reloaded, _) = h.run_in_dispatch(|h| h.reload_resource(id));
    reloaded.expect("reloads with the operator's distance");

    // 24 m reaches the player at 5 m, not the one at 30; a whisper 6 m, a shout 48 m.
    for (line, heard, distance) in [
        ("hello", &[1, 2][..], 24.0),
        ("/w psst", &[1, 2], 6.0),
        ("/s hey", &[1, 2, 3], 48.0),
    ] {
        let (_, sends) = match line.strip_prefix('/') {
            Some(command) => run_command(&mut h, 0, command),
            None => run_chat(&mut h, 0, line),
        };
        assert_eq!(chat_lines(&sends).0, peers(heard), "{line}");
        let shown = bubbles(&sends);
        assert!(
            !shown.is_empty() && shown.iter().all(|(_, d, _)| *d == distance),
            "{line}: {shown:?}"
        );
    }
}

#[test]
fn an_empty_line_gets_the_usage_or_the_refusal_and_a_long_one_is_cut_for_the_bubble() {
    let mut h = crowd();
    for name in ["w", "s", "o"] {
        let (consumed, sends) = run_command(&mut h, 0, name);
        assert!(consumed);
        assert_eq!(reply_text(&sends), Some(format!("Usage: /{name} <text>")));
        assert_eq!(chat_lines(&sends).0, Vec::new());
    }
    // Only a control character: nothing is left to send, and the default broadcast stays canceled.
    let (cancelled, sends) = run_chat(&mut h, 0, "\u{7}");
    assert!(cancelled);
    assert!(
        reply_text(&sends).is_some_and(|t| t.starts_with("Not sent: ")),
        "{sends:?}"
    );
    assert_eq!(chat_lines(&sends).0, Vec::new());
    assert!(bubbles(&sends).is_empty());

    // Two-byte characters past what a bubble holds, the cut falling inside one: the bubble ends on a whole character.
    let long = format!("a{}", "é".repeat(400));
    let (_, sends) = run_chat(&mut h, 0, &long);
    assert_eq!(chat_lines(&sends).0, peers(&[1, 2, 3]));
    let shown = bubbles(&sends);
    assert!(!shown.is_empty());
    for (_, _, text) in shown {
        assert!(text.len() < 256 && text.ends_with("..."), "{} bytes", text.len());
        assert!(long.starts_with(text.trim_end_matches("...")));
    }
}

#[test]
fn the_stop_gives_the_chat_back_to_everyone_and_takes_the_bubble_down_and_a_reload_brings_it_back() {
    let mut h = crowd();
    run_chat(&mut h, 0, "hello");
    let id = h.host.resource_id("local_chat").expect("running");

    let (stopped, sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    stopped.expect("stops");
    let down = bubbles(&sends);
    assert!(!down.is_empty() && down.iter().all(|(ms, _, _)| *ms == 0), "{down:?}");
    let (cancelled, _) = run_chat(&mut h, 0, "hello");
    assert!(!cancelled, "the default broadcast is back");
    assert!(!run_command(&mut h, 0, "w hi").0, "the commands are gone");

    start_shipped(&mut h, "local_chat");
    let id = h.host.resource_id("local_chat").expect("running");
    run_chat(&mut h, 0, "hello again");
    let (reloaded, sends) = h.run_in_dispatch(|h| h.reload_resource(id));
    reloaded.expect("reloads");
    assert!(bubbles(&sends).iter().all(|(ms, _, _)| *ms == 0) && !bubbles(&sends).is_empty());
    assert!(
        run_chat(&mut h, 0, "still near").0,
        "the new generation handles the chat"
    );
}

#[test]
fn the_id_of_a_departed_speaker_reused_keeps_its_own_bubble_through_the_stop() {
    let mut h = crowd();
    run_chat(&mut h, 0, "bye");
    super::super::auth_runtime::closed(&mut h, host_addr(1));

    let newcomer = place(&mut h, 9, 0.0, 0, 0);
    assert_eq!(newcomer, PlayerId(0), "the id comes back");
    h.session.tick();
    let shown = h
        .session
        .api()
        .set_chat_bubble(newcomer, "mine", 60_000, None, None)
        .expect("valid");
    assert!(!bubbles(&shown).is_empty(), "the viewers see it");

    let id = h.host.resource_id("local_chat").expect("running");
    let (stopped, sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    stopped.expect("stops");
    assert!(bubbles(&sends).is_empty(), "{sends:?}");
}

#[test]
fn a_player_before_its_first_spawn_neither_hears_nor_speaks_nearby() {
    let (mut h, _token) = world_with("local_chat");
    let speaker = place_at(&mut h, 2, [1.0, 0.0, 0.0], 0, 0);
    let waiting = connect(&mut h.session, host_addr(3)).id;
    h.session.tick();

    let (_, sends) = run_chat(&mut h, speaker.0, "anyone here");
    let to: Vec<_> = sends
        .iter()
        .filter(|s| matches!(s.packet, Outbound::ChatMessage { .. }))
        .flat_map(|s| s.to.iter().copied())
        .collect();
    assert_eq!(to, peers(&[2]), "only the speaker: the waiting player has no place yet");

    let (cancelled, sends) = run_chat(&mut h, waiting.0, "hello?");
    assert!(cancelled);
    assert_eq!(
        reply_text(&sends).as_deref(),
        Some("Nobody hears you before you spawn; /o writes to everyone.")
    );
    assert!(!sends.iter().any(|s| matches!(s.packet, Outbound::ChatMessage { .. })));
    assert!(
        !sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::PlayerChatBubble { .. }))
    );
}

#[test]
fn a_bubble_put_up_after_ours_expired_survives_the_stop() {
    let mut h = crowd();
    run_chat(&mut h, 0, "hello");
    let later = h.session.now() + Duration::from_millis(10_100);
    h.tick_timers(later);
    let shown = h
        .session
        .api()
        .set_chat_bubble(PlayerId(0), "another resource's", 60_000, None, None)
        .expect("valid");
    assert!(!bubbles(&shown).is_empty(), "the viewers see it");

    let id = h.host.resource_id("local_chat").expect("running");
    let (stopped, sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    stopped.expect("stops");
    assert!(bubbles(&sends).is_empty(), "{sends:?}");
}
