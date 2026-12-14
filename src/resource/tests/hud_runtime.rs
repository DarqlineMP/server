//! HUD pages (ADR 0123): declared in the manifest, checked at start, announced after the manifest, the latest snapshots
//! for all players and for one sent to every client that lacks them, and gone with the resource.

use std::path::PathBuf;

use super::super::ResourceId;
use crate::event::{ViewClosed, ViewReady};
use crate::protocol::{
    HUD_FLAG_CHAT, MAX_HUD_PAGES, MAX_HUD_TOPICS, Outbound, VIEW_FLAG_HUD, VIEW_FLAG_VIEW_LAYER, VIEW_INPUT_REGIONS,
    padded_text,
};
use crate::sdk::{PlayerId, ViewCloseReason, ViewId};
use crate::session::Send;
use crate::test_support::{Harness, addr, connect, deliver_departures, hello_of, nm_at};

fn newcomer(h: &mut Harness, a: std::net::SocketAddr) -> Vec<Send> {
    deliver_departures(&mut h.session);
    h.session.client_hello(&hello_of(nm_at(a)), a)
}

// Tests run at once: each takes a folder of its own by `tag`.
fn fixture(tag: &str, name: &str, manifest: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("dlmp_hud_{}_{tag}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("ui")).expect("fixture");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n\n{manifest}"),
    )
    .expect("fixture");
    std::fs::write(dir.join("s.lua"), "").expect("fixture");
    std::fs::write(dir.join("ui/hud.html"), b"<html></html>").expect("fixture");
    std::fs::write(dir.join("ui/hud.js"), b"1").expect("fixture");
    dir
}

const HUD: &str = "[client]\nfiles = [\"ui/\"]\nhud = \"ui/hud.html\"\n";

fn start_named(h: &mut Harness, tag: &str, name: &str, manifest: &str) -> Result<(ResourceId, Vec<Send>), String> {
    let dir = fixture(tag, name, manifest);
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&dir));
    id.map(|id| (id, sends)).map_err(|e| e.to_string())
}

fn start(h: &mut Harness, tag: &str, manifest: &str) -> (ResourceId, Vec<Send>) {
    start_named(h, tag, "arena", manifest).expect("starts")
}

fn eval(h: &mut Harness, id: ResourceId, code: &str) -> (String, Vec<Send>) {
    h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
}

// The HUD pages announced among `sends`: (to, resource, page, flags).
fn huds(sends: &[Send]) -> Vec<(std::net::SocketAddr, String, String, u8)> {
    sends
        .iter()
        .filter_map(|s| match &s.packet {
            Outbound::ResourceHud { name, page, flags, .. } => Some((
                s.to[0],
                padded_text(name).expect("a name").to_string(),
                padded_text(page).expect("a page").to_string(),
                *flags,
            )),
            _ => None,
        })
        .collect()
}

// The whole snapshots of `sends`: (to, resource, topic, json), each snapshot's parts joined.
fn snapshots(sends: &[Send]) -> Vec<(std::net::SocketAddr, String, String, String)> {
    let mut out: Vec<(std::net::SocketAddr, String, String, String)> = Vec::new();
    for s in sends {
        if let Outbound::HudData {
            name,
            topic,
            part,
            len,
            data,
            ..
        } = &s.packet
        {
            let text = std::str::from_utf8(&data[..usize::from(*len)])
                .expect("utf-8")
                .to_string();
            if *part == 0 {
                out.push((
                    s.to[0],
                    padded_text(name).expect("a name").to_string(),
                    padded_text(topic).expect("a topic").to_string(),
                    text,
                ));
            } else {
                out.last_mut().expect("the first part").3.push_str(&text);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn a_hud_page_reaches_every_client_after_the_manifest() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (_, sends) = start(&mut h, "announce", HUD);
    let at = |pred: fn(&Outbound) -> bool| sends.iter().position(|s| pred(&s.packet)).expect("sent");
    assert!(at(|p| matches!(p, Outbound::ResourceFiles { .. })) < at(|p| matches!(p, Outbound::ResourceHud { .. })));
    assert_eq!(huds(&sends), vec![(addr(1), "arena".into(), "ui/hud.html".into(), 0)]);
    assert_eq!(
        huds(&newcomer(&mut h, addr(2))),
        vec![(addr(2), "arena".into(), "ui/hud.html".into(), 0)]
    );
}

#[test]
fn a_hud_page_that_draws_the_chat_says_so() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (_, sends) = start(&mut h, "chat", &format!("{HUD}chat = true\n"));
    assert_eq!(huds(&sends)[0].3, HUD_FLAG_CHAT);
}

#[test]
fn a_hud_page_that_breaks_the_rules_refuses_the_start() {
    let cases = [
        (
            "missing",
            "[client]\nfiles = [\"ui/\"]\nhud = \"ui/none.html\"\n",
            "is not an .html page",
        ),
        (
            "script",
            "[client]\nfiles = [\"ui/\"]\nhud = \"ui/hud.js\"\n",
            "is not an .html page",
        ),
        ("nofiles", "[client]\nhud = \"ui/hud.html\"\n", "is not an .html page"),
        (
            "chatonly",
            "[client]\nfiles = [\"ui/\"]\nchat = true\n",
            "[client].chat needs a [client].hud page",
        ),
    ];
    for (tag, manifest, why) in cases {
        let mut h = Harness::new();
        let err = start_named(&mut h, tag, "arena", manifest).expect_err(tag);
        assert!(err.contains(why), "{tag}: {err}");
    }
}

#[test]
fn the_server_runs_four_hud_pages_and_one_chat() {
    let mut h = Harness::new();
    for i in 0..MAX_HUD_PAGES {
        let chat = if i == 0 { "chat = true\n" } else { "" };
        start_named(&mut h, "limit", &format!("hud{i}"), &format!("{HUD}{chat}")).expect("fits");
    }
    let err = start_named(&mut h, "limit", "hudx", HUD).expect_err("a fifth");
    assert!(err.contains("as many resources with a HUD page"), "{err}");

    let mut h = Harness::new();
    start_named(&mut h, "chats", "first", &format!("{HUD}chat = true\n")).expect("the first chat");
    let err = start_named(&mut h, "chats", "second", &format!("{HUD}chat = true\n")).expect_err("a second chat");
    assert!(err.contains("draws the chat"), "{err}");
}

#[test]
fn a_snapshot_for_all_reaches_everyone_and_later_connections() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    connect(&mut h.session, addr(2));
    let (id, _) = start(&mut h, "all", HUD);
    let (out, sends) = eval(
        &mut h,
        id,
        r#"local ok, err = dlmp.send_hud("online", { count = 2 }) return tostring(ok or err)"#,
    );
    assert_eq!(out, "true");
    let json = r#"{"count":2}"#.to_string();
    assert_eq!(
        snapshots(&sends),
        vec![
            (addr(1), "arena".into(), "online".into(), json.clone()),
            (addr(2), "arena".into(), "online".into(), json.clone())
        ]
    );
    // A newcomer gets it after the page; nobody gets it twice.
    let sends = newcomer(&mut h, addr(3));
    let hud = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::ResourceHud { .. }))
        .expect("page");
    let data = sends
        .iter()
        .position(|s| matches!(s.packet, Outbound::HudData { .. }))
        .expect("data");
    assert!(hud < data);
    assert_eq!(
        snapshots(&sends),
        vec![(addr(3), "arena".into(), "online".into(), json)]
    );
    assert!(snapshots(&h.session.tick()).is_empty(), "every client has the latest");
}

#[test]
fn a_snapshot_for_one_player_reaches_only_that_player_and_the_newer_one_wins() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    connect(&mut h.session, addr(2));
    let (id, _) = start(&mut h, "own", HUD);
    let (out, sends) = eval(
        &mut h,
        id,
        r#"local ok, err = dlmp.send_hud(dlmp.get_player(0), "money", { cash = 50 }) return tostring(ok or err)"#,
    );
    assert_eq!(out, "true");
    assert_eq!(
        snapshots(&sends),
        vec![(addr(1), "arena".into(), "money".into(), r#"{"cash":50}"#.into())]
    );

    // A snapshot of the same topic for all is newer, so everyone gets it; then the player's own is newer again.
    let (_, sends) = eval(&mut h, id, r#"dlmp.send_hud("money", { cash = 0 }) return "" "#);
    assert_eq!(snapshots(&sends).len(), 2);
    let (_, sends) = eval(
        &mut h,
        id,
        r#"dlmp.send_hud(dlmp.get_player(0), "money", { cash = 70 }) return "" "#,
    );
    assert_eq!(
        snapshots(&sends),
        vec![(addr(1), "arena".into(), "money".into(), r#"{"cash":70}"#.into())]
    );
    assert!(snapshots(&h.session.tick()).is_empty());
}

#[test]
fn a_snapshot_without_a_hud_page_or_past_the_limits_is_refused() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (plain, _) = start_named(&mut h, "refuse", "plain", "[client]\nfiles = [\"ui/\"]\n").expect("starts");
    let (out, _) = eval(
        &mut h,
        plain,
        r#"local ok, err = dlmp.send_hud("a", {}) return tostring(ok or err)"#,
    );
    assert!(out.contains("no [client].hud page"), "{out}");

    let (id, _) = start(&mut h, "refuse", HUD);
    let (out, _) = eval(
        &mut h,
        id,
        r#"local ok, err = dlmp.send_hud("Bad", {}) return tostring(ok or err)"#,
    );
    assert!(out.contains("a topic is"), "{out}");
    let (out, _) = eval(
        &mut h,
        id,
        r#"local ok, err = pcall(dlmp.send_hud, "big", { text = string.rep("x", 17000) }) return tostring(err)"#,
    );
    assert!(out.contains("over 16384 bytes"), "{out}");
    let code = format!(
        r#"for i = 1, {MAX_HUD_TOPICS} do dlmp.send_hud("t" .. i, {{}}) end
        local ok, err = dlmp.send_hud("one_more", {{}}) return tostring(ok or err)"#
    );
    let (out, _) = eval(&mut h, id, &code);
    assert!(out.contains("at most"), "{out}");
    // The player's own topics have a limit of their own.
    let code = format!(
        r#"local p = dlmp.get_player(0)
        for i = 1, {MAX_HUD_TOPICS} do dlmp.send_hud(p, "o" .. i, {{}}) end
        local ok, err = dlmp.send_hud(p, "one_more", {{}}) return tostring(ok or err)"#
    );
    let (out, _) = eval(&mut h, id, &code);
    assert!(out.contains("at most"), "{out}");
}

#[test]
fn a_stop_takes_the_page_and_its_snapshots_along() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (id, _) = start(&mut h, "stop", HUD);
    eval(
        &mut h,
        id,
        r#"dlmp.send_hud("online", { count = 1 }) dlmp.send_hud(dlmp.get_player(0), "money", { cash = 5 }) return "" "#,
    );
    let (stopped, sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    stopped.expect("stops");
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ResourceRemove { .. }))
    );
    let sends = newcomer(&mut h, addr(2));
    assert!(huds(&sends).is_empty() && snapshots(&sends).is_empty());
    assert!(snapshots(&h.session.tick()).is_empty());

    // A new start announces its page again, without the snapshots of the run before.
    let (_, sends) = start(&mut h, "stop", HUD);
    assert_eq!(huds(&sends).len(), 2);
    assert!(snapshots(&sends).is_empty() && snapshots(&h.session.tick()).is_empty());
}

#[test]
fn focus_hud_gives_the_page_the_input_as_a_view_and_calls_back_its_resource() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (plain, _) = start_named(&mut h, "focus", "plain", "[client]\nfiles = [\"ui/\"]\n").expect("starts");
    let (out, _) = eval(
        &mut h,
        plain,
        r#"local v, err = dlmp.focus_hud(dlmp.get_player(0)) return tostring(v) .. " " .. tostring(err)"#,
    );
    assert!(out.starts_with("nil ") && out.contains("no [client].hud page"), "{out}");

    let (id, _) = start(&mut h, "focus", HUD);
    let (out, _) = eval(
        &mut h,
        id,
        r#"local ok, err = pcall(dlmp.focus_hud, dlmp.get_player(0), { entry = "ui/hud.html" }) return tostring(err)"#,
    );
    assert!(out.contains("takes no entry"), "{out}");
    let (out, _) = eval(
        &mut h,
        id,
        r#"local ok, err = pcall(dlmp.focus_hud, dlmp.get_player(0), { layer = "top" }) return tostring(err)"#,
    );
    assert!(out.contains("not one of hud, view"), "{out}");
    let (out, _) = eval(
        &mut h,
        id,
        r#"local ok, err = pcall(dlmp.open_view, dlmp.get_player(0), { entry = "ui/hud.html", layer = "view" })
        return tostring(err)"#,
    );
    assert!(out.contains("takes no layer"), "{out}");
    let (_, sends) = eval(
        &mut h,
        id,
        r#"dlmp.focus_hud(dlmp.get_player(0), { layer = "view" }) return "" "#,
    );
    assert!(sends.iter().any(|s| matches!(
        &s.packet,
        Outbound::ViewOpen { flags, .. } if *flags == VIEW_FLAG_HUD | VIEW_FLAG_VIEW_LAYER
    )));
    let (out, sends) = eval(
        &mut h,
        id,
        r#"
        log = {}
        focus = dlmp.focus_hud(dlmp.get_player(0), { input = "regions", actions = { pick = { slot = "integer" } } }, {
            on_ready = function(v) log[#log + 1] = "ready" end,
            on_close = function(v, reason) log[#log + 1] = "closed " .. reason end,
        })
        return tostring(focus:id())
        "#,
    );
    let focus = ViewId(out.parse().expect("an id"));
    assert!(sends.iter().any(|s| matches!(
        &s.packet,
        Outbound::ViewOpen { view_id, flags: VIEW_FLAG_HUD, input: VIEW_INPUT_REGIONS, entry, .. }
            if *view_id == focus.0 && padded_text(entry) == Some("ui/hud.html")
    )));
    h.run_in_dispatch(|h| {
        h.dispatch_view_ready(&ViewReady {
            player: PlayerId(0),
            view: focus,
        })
    });
    // A view of the resource's own takes its place.
    eval(
        &mut h,
        id,
        r#"dlmp.open_view(dlmp.get_player(0), { entry = "ui/hud.html" }) return "" "#,
    );
    h.run_in_dispatch(|h| {
        h.dispatch_view_closed(&ViewClosed {
            player: PlayerId(0),
            view: focus,
            reason: ViewCloseReason::Replaced,
        })
    });
    let (out, _) = eval(
        &mut h,
        id,
        r#"return table.concat(log, ", ") .. " " .. tostring(focus:is_open())"#,
    );
    assert_eq!(out, "ready, closed replaced false");
}
