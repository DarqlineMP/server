//! The shipped starter resource, the code of the "Your first resource" guide.

use super::{reply_text, run_command, run_event, set_vital, world_with};
use crate::protocol::Outbound;
use crate::sdk::PlayerId;

#[test]
fn a_connecting_player_is_welcomed_by_name() {
    let (mut h, _token) = world_with("hello");
    let sends = run_event(&mut h, |h| h.dispatch_player_connect(PlayerId(0)));
    let text = reply_text(&sends).expect("a welcome");
    let name = text
        .strip_prefix("Welcome, ")
        .and_then(|t| t.strip_suffix("! Type /heal to restore your health."));
    assert!(name.is_some_and(|n| !n.is_empty()), "{text:?}");
}

#[test]
fn heal_sets_the_health_it_is_given_or_full_and_reports_a_refusal() {
    let (mut h, _) = world_with("hello");
    set_vital(&mut h.session, 40.0, 0.0);

    let (consumed, sends) = run_command(&mut h, 0, "heal 80");
    assert!(consumed);
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::SetHealth { value, .. } if value == 80.0))
    );
    assert_eq!(reply_text(&sends).as_deref(), Some("Health set to 80."));

    let (_, sends) = run_command(&mut h, 0, "heal");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::SetHealth { value, .. } if value == 100.0))
    );

    let (consumed, sends) = run_command(&mut h, 0, "heal 500");
    assert!(consumed, "a refused heal is still the resource's command");
    assert!(!sends.iter().any(|s| matches!(s.packet, Outbound::SetHealth { .. })));
    assert!(reply_text(&sends).is_some_and(|t| t.starts_with("Cannot heal: ")));
}
