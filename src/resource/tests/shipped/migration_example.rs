//! The port of the migration guide's Pawn deathmatch, `examples/migration-deathmatch/deathmatch`.

use super::{DEMO_SPAWN, host_addr, reply_text, run_command, run_event};
use crate::event::PlayerDeath;
use crate::protocol::{Inbound, Outbound};
use crate::sdk::PlayerId;
use crate::test_support::{Harness, connect};

fn deathmatch() -> Harness {
    let mut h = Harness::new();
    for n in 1..=2 {
        connect(&mut h.session, host_addr(n));
    }
    h.session
        .api()
        .spawn_player(PlayerId(0), DEMO_SPAWN, 9, 1)
        .expect("arm connect spawn");
    h.session.handle(Inbound::RequestSpawn, host_addr(1));
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/migration-deathmatch/deathmatch");
    let (started, _) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    started.expect("the example starts");
    for id in 0..2 {
        run_event(&mut h, |h| h.dispatch_player_connect(PlayerId(id)));
    }
    h
}

fn stats(h: &mut Harness, id: u32) -> String {
    let (consumed, sends) = run_command(h, id, "stats");
    assert!(consumed);
    reply_text(&sends).expect("a stats line")
}

#[test]
fn a_joining_player_is_announced() {
    let mut h = deathmatch();
    let sends = run_event(&mut h, |h| h.dispatch_player_connect(PlayerId(1)));
    assert!(reply_text(&sends).is_some_and(|t| t.ends_with(" joined the deathmatch.")));
    assert_eq!(stats(&mut h, 1), "Kills: 0, deaths: 0");
}

#[test]
fn a_kill_counts_for_the_killer_and_the_tenth_resets_the_round() {
    let mut h = deathmatch();
    let sends = run_event(&mut h, |h| {
        h.dispatch_player_death(&PlayerDeath {
            player: PlayerId(1),
            killer: Some(PlayerId(0)),
            actor: None,
            world_weapon: None,
            weapon: 24,
            body_part: 3,
        })
    });
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::HudKillFeedAdd { .. })),
        "the kill feed replaces SendDeathMessage"
    );
    assert!(
        sends.iter().any(|s| matches!(s.packet, Outbound::HudStatusLine { .. })),
        "the status line replaces the kills text draw"
    );
    assert_eq!(stats(&mut h, 0), "Kills: 1, deaths: 0");
    assert_eq!(stats(&mut h, 1), "Kills: 0, deaths: 1");
    for _ in 1..10 {
        run_event(&mut h, |h| {
            h.dispatch_player_death(&PlayerDeath {
                player: PlayerId(1),
                killer: Some(PlayerId(0)),
                actor: None,
                world_weapon: None,
                weapon: 24,
                body_part: 3,
            })
        });
    }
    assert_eq!(
        stats(&mut h, 0),
        "Kills: 0, deaths: 0",
        "the winner starts the next round at zero"
    );
    assert_eq!(stats(&mut h, 1), "Kills: 0, deaths: 10");
}

#[test]
fn top_opens_a_table_of_kills() {
    let mut h = deathmatch();
    let (consumed, sends) = run_command(&mut h, 0, "top");
    assert!(consumed);
    assert!(!sends.is_empty(), "the table goes to the player");
}
