use crate::sdk::Issuer;
use crate::session::Session;

use std::time::Instant;

use super::args::Args;
use super::{OperatorStatus, dispatch};

// --- dispatch ----------------------------------------------------------------------------------

#[test]
fn blank_line_is_no_op() {
    let mut session = Session::new(Instant::now());
    let mut api = session.api();
    assert!(dispatch("", &mut api, &Issuer::Console).is_none());
    assert!(dispatch("   \t ", &mut api, &Issuer::Console).is_none());
}

#[test]
fn unknown_command_reports_unknown() {
    let mut session = Session::new(Instant::now());
    let mut api = session.api();
    let out = dispatch("frobnicate 1 2", &mut api, &Issuer::Console).expect("outcome");
    assert_eq!(out.reply.status, OperatorStatus::Unknown);
    assert!(out.reply.text.contains("frobnicate"));
    assert!(out.sends.is_empty());
}

#[test]
fn mutating_commands_are_not_built_in() {
    // Gameplay/world/admin mutators (wanted, money, weapons, animations, pickups, and the
    // world time/weather/global-clock family) belong to the resource/client command path; the
    // read-only Rust operator knows none of them.
    let mut session = Session::new(Instant::now());
    let mut api = session.api();
    for line in [
        "wanted 0 3",
        "time 0 12 0",
        "weather 0 5",
        "runclock 12 0",
        "freezeclock 12 0",
        "realtime",
        "giveweapon 0 24 100",
    ] {
        let out = dispatch(line, &mut api, &Issuer::Console).expect("outcome");
        assert_eq!(out.reply.status, OperatorStatus::Unknown, "line: {line}");
        assert!(out.sends.is_empty(), "line: {line}");
    }
}

#[test]
fn password_sets_and_clears_the_server_password_without_echoing_it() {
    let mut session = Session::new(Instant::now());
    let out = dispatch("password set  two words ", &mut session.api(), &Issuer::Console).expect("outcome");
    assert_eq!(out.reply.status, OperatorStatus::Success);
    assert!(!out.reply.text.contains("two words"), "{}", out.reply.text);
    assert!(session.password_required());
    let out = dispatch("password clear", &mut session.api(), &Issuer::Console).expect("outcome");
    assert_eq!(out.reply.status, OperatorStatus::Success);
    assert!(!session.password_required());

    for line in ["password", "password set", "password clear now", "password show"] {
        let out = dispatch(line, &mut session.api(), &Issuer::Console).expect("outcome");
        assert_eq!(out.reply.status, OperatorStatus::Usage, "{line}");
    }
    let long = format!("password set {}", "x".repeat(65));
    let out = dispatch(&long, &mut session.api(), &Issuer::Console).expect("outcome");
    assert_eq!(out.reply.status, OperatorStatus::Failed);
    assert!(!session.password_required(), "nothing changed");
}

#[test]
fn players_on_empty_session_reports_none() {
    let mut session = Session::new(Instant::now());
    let mut api = session.api();
    let out = dispatch("players", &mut api, &Issuer::Console).expect("outcome");
    assert_eq!(out.reply.status, OperatorStatus::Success);
    assert_eq!(out.reply.text, "no players connected");
    assert!(out.sends.is_empty());
}

// --- Args --------------------------------------------------------------------------------------

#[test]
fn args_yields_tokens_in_order_then_none() {
    let mut a = Args::new("players  extra   tail");
    assert_eq!(a.next_str(), Some("players"));
    assert_eq!(a.next_str(), Some("extra"));
    assert_eq!(a.next_str(), Some("tail"));
    assert_eq!(a.next_str(), None);
}

#[test]
fn args_rest_keeps_the_text_as_typed() {
    let mut a = Args::new("password set  two words ");
    assert_eq!(a.next_str(), Some("password"));
    assert_eq!(a.next_str(), Some("set"));
    assert_eq!(a.rest(), " two words ");
    assert_eq!(a.next_str(), None);
    let mut b = Args::new("password set");
    b.next_str();
    b.next_str();
    assert_eq!(b.rest(), "");
}
