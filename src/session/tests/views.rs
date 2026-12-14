use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::client_files::{ClientHud, ClientResource};
use crate::event::{ViewActionEvent, ViewClosed};
use crate::ids::ViewId;
use crate::protocol::{
    CLIENT_FILE_ENTRY_LEN, MAX_VIEW_DATA_PARTS, VIEW_DATA_LEN, VIEW_FIELD_NUMBER, VIEW_FIELDS_LEN, VIEW_FLAG_HUD,
    VIEW_FLAG_VIEW_LAYER, VIEW_INPUT_FULL, VIEW_INPUT_REGIONS, VIEW_NAME_LEN, VIEW_ORIGINS_LEN, VIEW_STATUS_INTEGRITY,
    VIEW_STATUS_READY, padded_text,
};
use crate::reliable::MAX_PENDING_RELIABLE;
use crate::sdk::{
    ApiError, HudLayer, ViewAction, ViewCloseReason, ViewField, ViewFieldKind, ViewInput, ViewPage, ViewParams,
    ViewValue,
};
use crate::test_support::{addr, connect, drain, join, session};
use crate::views::put_field;

fn ui(name: &str, generation: u32, files: usize) -> Arc<ClientResource> {
    let mut list = vec![("index.html".to_string(), b"<html></html>".to_vec())];
    list.extend((1..files).map(|i| (format!("f{i}.js"), vec![b'x'; i])));
    Arc::new(ClientResource::from_files(name, generation, list).unwrap())
}

fn params() -> ViewParams {
    ViewParams {
        resource: "ui".into(),
        page: ViewPage::Entry("index.html".into()),
        input: ViewInput::Regions,
        actions: vec![
            ViewAction {
                name: "move".into(),
                fields: vec![
                    ViewField {
                        name: "id".into(),
                        kind: ViewFieldKind::Number {
                            min: 0.0,
                            max: 100.0,
                            integer: true,
                        },
                        optional: false,
                    },
                    ViewField {
                        name: "x".into(),
                        kind: ViewFieldKind::Number {
                            min: -10.0,
                            max: 10.0,
                            integer: false,
                        },
                        optional: false,
                    },
                    ViewField {
                        name: "label".into(),
                        kind: ViewFieldKind::String { max_len: 4 },
                        optional: true,
                    },
                    ViewField {
                        name: "on".into(),
                        kind: ViewFieldKind::Boolean,
                        optional: true,
                    },
                ],
            },
            ViewAction {
                name: "save".into(),
                fields: vec![],
            },
        ],
    }
}

fn action_name(name: &str) -> [u8; VIEW_NAME_LEN] {
    let mut f = [0u8; VIEW_NAME_LEN];
    f[..name.len()].copy_from_slice(name.as_bytes());
    f
}

fn fields(values: &[(&str, ViewValue)]) -> [u8; VIEW_FIELDS_LEN] {
    let mut body = Vec::new();
    for (name, value) in values {
        put_field(&mut body, name, value);
    }
    let mut f = [0u8; VIEW_FIELDS_LEN];
    f[..body.len()].copy_from_slice(&body);
    f
}

struct Client {
    event: u32,
    from: SocketAddr,
}

impl Client {
    fn status(&mut self, s: &mut Session, view: u32, status: u8) {
        self.event += 1;
        let sends = s.handle(
            Inbound::ViewStatus {
                event_id: self.event,
                view_id: view,
                status,
            },
            self.from,
        );
        assert!(sends.iter().any(|x| matches!(x.packet, Outbound::ServerAck { .. })));
    }

    fn act_raw(&mut self, s: &mut Session, view: u32, revision: u32, name: &str, count: u8, f: [u8; VIEW_FIELDS_LEN]) {
        self.event += 1;
        let sends = s.handle(
            Inbound::ViewAction {
                event_id: self.event,
                view_id: view,
                revision,
                action: action_name(name),
                count,
                fields: f,
            },
            self.from,
        );
        assert!(
            sends.iter().any(|x| matches!(x.packet, Outbound::ServerAck { .. })),
            "an action is acknowledged, taken or not"
        );
    }

    fn act(&mut self, s: &mut Session, view: u32, revision: u32, name: &str, values: &[(&str, ViewValue)]) {
        self.act_raw(s, view, revision, name, values.len() as u8, fields(values));
    }
}

fn client(s: &mut Session, n: u16) -> Client {
    join(s, addr(n));
    Client {
        event: 0,
        from: addr(n),
    }
}

fn good_move() -> Vec<(&'static str, ViewValue)> {
    vec![("id", ViewValue::Number(3.0)), ("x", ViewValue::Number(-1.5))]
}

// A ready view of resource "ui" for player 0 at revision 0.
fn ready_view(s: &mut Session, c: &mut Client) -> ViewId {
    s.api().add_client_resource(ui("ui", 1, 1)).unwrap();
    let (view, _) = s.api().open_view(PlayerId(0), params()).expect("open");
    c.status(s, view.0, VIEW_STATUS_READY);
    assert_eq!(drain!(s, ViewReady).len(), 1);
    view
}

#[test]
fn a_manifest_reaches_everyone_now_and_every_newcomer() {
    let mut s = session();
    connect(&mut s, addr(1));
    let res = ui("ui", 7, 9);
    let sends = s.api().add_client_resource(res.clone()).unwrap();
    let announced: Vec<_> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::ResourceFiles {
                generation,
                files,
                size,
                sha256,
                ..
            } => Some((generation, files, size, sha256)),
            _ => None,
        })
        .collect();
    assert_eq!(
        announced,
        vec![(7, 9, (9 * CLIENT_FILE_ENTRY_LEN) as u32, res.manifest_sha256)]
    );
    let entries = crate::protocol::read_client_manifest(&res.manifest).expect("a manifest");
    assert_eq!(entries.len(), 9);
    assert_eq!(entries[0].0, res.files[0].path);
    let newcomer = s.client_hello(
        &crate::session::Hello {
            version: crate::protocol::PROTOCOL_VERSION,
            name: crate::test_support::nm_at(addr(2)),
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        addr(2),
    );
    assert_eq!(
        newcomer
            .iter()
            .filter(|x| matches!(x.packet, Outbound::ResourceFiles { .. }))
            .count(),
        1
    );
}

#[test]
fn removing_the_files_closes_their_views_and_tells_everyone() {
    let mut s = session();
    let mut c = client(&mut s, 1);
    connect(&mut s, addr(2));
    let view = ready_view(&mut s, &mut c);
    let sends = s.api().remove_client_resource("ui");
    assert_eq!(
        sends
            .iter()
            .filter(|x| matches!(x.packet, Outbound::ResourceRemove { generation: 1, .. }))
            .count(),
        2
    );
    assert!(!s.api().view_is_open(PlayerId(0), view));
    assert_eq!(
        s.api().open_view(PlayerId(0), params()).unwrap_err(),
        ApiError::NoClientFiles
    );
}

#[test]
fn a_view_opens_only_on_a_running_resource_entry_and_replaces_the_open_one() {
    let mut s = session();
    join(&mut s, addr(1));
    assert_eq!(
        s.api().open_view(PlayerId(0), params()).unwrap_err(),
        ApiError::NoClientFiles
    );
    s.api().add_client_resource(ui("ui", 1, 1)).unwrap();
    let mut missing = params();
    missing.page = ViewPage::Entry("other.html".into());
    assert_eq!(
        s.api().open_view(PlayerId(0), missing).unwrap_err(),
        ApiError::NoClientFile
    );
    let mut script = params();
    script.page = ViewPage::Entry("f1.js".into());
    assert!(matches!(
        s.api().open_view(PlayerId(0), script).unwrap_err(),
        ApiError::InvalidView(_)
    ));
    let (first, sends) = s.api().open_view(PlayerId(0), params()).unwrap();
    assert_eq!(sends.len(), 1, "a player had the manifest on connect");
    assert!(matches!(
        sends[0].packet,
        Outbound::ViewOpen {
            input: VIEW_INPUT_REGIONS,
            generation: 1,
            ref origins,
            ..
        } if **origins == [0; VIEW_ORIGINS_LEN]
    ));
    let (second, _) = s.api().open_view(PlayerId(0), params()).unwrap();
    assert_ne!(first, second);
    assert_eq!(
        drain!(s, ViewClosed),
        vec![ViewClosed {
            player: PlayerId(0),
            view: first,
            reason: ViewCloseReason::Replaced
        }]
    );
    assert!(s.api().view_is_open(PlayerId(0), second));
    assert!(
        s.api().close_view(PlayerId(0), first).is_none(),
        "the replaced one is gone"
    );
    assert!(s.api().close_view(PlayerId(0), second).is_some());
    assert!(!s.api().view_is_open(PlayerId(0), second));
}

#[test]
fn an_action_comes_typed_by_its_schema() {
    let mut s = session();
    let mut c = client(&mut s, 1);
    let view = ready_view(&mut s, &mut c);
    let mut values = good_move();
    values.push(("label", ViewValue::String("ab".into())));
    values.push(("on", ViewValue::Boolean(true)));
    c.act(&mut s, view.0, 0, "move", &values);
    c.act(&mut s, view.0, 0, "save", &[]);
    let got = drain!(s, ViewAction);
    assert_eq!(
        got,
        vec![
            ViewActionEvent {
                player: PlayerId(0),
                view,
                action: "move".into(),
                args: values.iter().map(|(n, v)| (n.to_string(), v.clone())).collect(),
                revision: 0,
            },
            ViewActionEvent {
                player: PlayerId(0),
                view,
                action: "save".into(),
                args: vec![],
                revision: 0,
            },
        ]
    );
}

#[test]
fn an_action_outside_its_schema_is_dropped() {
    let mut s = session();
    let mut c = client(&mut s, 1);
    let view = ready_view(&mut s, &mut c);
    let with = |extra: (&'static str, ViewValue)| {
        let mut v = good_move();
        v.retain(|(n, _)| *n != extra.0);
        v.push(extra);
        v
    };
    let bad: Vec<(&str, Vec<(&str, ViewValue)>)> = vec![
        ("unknown action", vec![]),
        ("move", vec![("id", ViewValue::Number(3.0))]),     // missing x
        ("move", with(("id", ViewValue::Number(3.5)))),     // fraction in an integer
        ("move", with(("id", ViewValue::Number(101.0)))),   // over max
        ("move", with(("x", ViewValue::Number(f64::NAN)))), // NaN
        ("move", with(("x", ViewValue::Number(f64::INFINITY)))), // inf
        ("move", with(("x", ViewValue::Boolean(true)))),    // wrong type
        ("move", with(("label", ViewValue::String("abcde".into())))), // too long
        ("move", with(("label", ViewValue::String("a\nb".into())))), // control character
        ("move", with(("label", ViewValue::String("a\u{202E}b".into())))), // format character
        ("move", with(("other", ViewValue::Number(1.0)))),  // undeclared field
    ];
    for (name, values) in &bad {
        let name = if *name == "unknown action" { "nope" } else { name };
        c.act(&mut s, view.0, 0, name, values);
    }
    // The same field twice.
    let mut twice = good_move();
    twice.push(("x", ViewValue::Number(1.0)));
    c.act(&mut s, view.0, 0, "move", &twice);
    // A count over the fields sent, and junk after them.
    c.act_raw(&mut s, view.0, 0, "move", 3, fields(&good_move()));
    let mut junk = fields(&good_move());
    junk[VIEW_FIELDS_LEN - 1] = 1;
    c.act_raw(&mut s, view.0, 0, "move", 2, junk);
    // A name length past the field.
    let mut long = [0u8; VIEW_FIELDS_LEN];
    long[0] = 40;
    c.act_raw(&mut s, view.0, 0, "move", 1, long);
    // A number tag with the number cut off at the end of the field.
    let mut cut = [0u8; VIEW_FIELDS_LEN];
    let at = VIEW_FIELDS_LEN - 5;
    cut[..at].fill(0);
    cut[at] = 1;
    cut[at + 1] = b'x';
    cut[at + 2] = VIEW_FIELD_NUMBER;
    c.act_raw(&mut s, view.0, 0, "move", 0, cut);
    assert!(drain!(s, ViewAction).is_empty());
    c.act(&mut s, view.0, 0, "move", &good_move());
    assert_eq!(drain!(s, ViewAction).len(), 1, "a good one still goes through");
}

#[test]
fn an_action_needs_the_open_loaded_view_of_its_connection_at_its_revision() {
    let mut s = session();
    let mut a = client(&mut s, 1);
    let mut b = client(&mut s, 2);
    s.api().add_client_resource(ui("ui", 1, 1)).unwrap();
    let (view, _) = s.api().open_view(PlayerId(0), params()).unwrap();
    a.act(&mut s, view.0, 0, "save", &[]);
    assert!(drain!(s, ViewAction).is_empty(), "before the page loaded");
    b.status(&mut s, view.0, VIEW_STATUS_READY);
    assert!(drain!(s, ViewReady).is_empty(), "another connection's view");
    a.status(&mut s, view.0, VIEW_STATUS_READY);
    a.status(&mut s, view.0, VIEW_STATUS_READY);
    assert_eq!(drain!(s, ViewReady).len(), 1, "loaded once");
    b.act(&mut s, view.0, 0, "save", &[]);
    a.act(&mut s, view.0 + 1, 0, "save", &[]);
    assert!(drain!(s, ViewAction).is_empty(), "another connection, another view");
    s.api().send_view(PlayerId(0), view, "doc", "{}", Some(5)).unwrap();
    a.act(&mut s, view.0, 0, "save", &[]);
    a.act(&mut s, view.0, 6, "save", &[]);
    assert!(drain!(s, ViewAction).is_empty(), "stale and future revisions");
    a.act(&mut s, view.0, 5, "save", &[]);
    assert_eq!(drain!(s, ViewAction).len(), 1);
    assert_eq!(
        s.api().send_view(PlayerId(0), view, "doc", "{}", Some(4)).unwrap_err(),
        ApiError::StaleViewRevision(5)
    );
    s.api().close_view(PlayerId(0), view);
    a.act(&mut s, view.0, 5, "save", &[]);
    assert!(drain!(s, ViewAction).is_empty(), "a closed view");
}

#[test]
fn a_failure_status_closes_the_view_for_its_resource() {
    let mut s = session();
    let mut c = client(&mut s, 1);
    s.api().add_client_resource(ui("ui", 1, 1)).unwrap();
    let (view, _) = s.api().open_view(PlayerId(0), params()).unwrap();
    c.status(&mut s, view.0, 9);
    assert!(
        s.api().view_is_open(PlayerId(0), view),
        "an unknown status changes nothing"
    );
    c.status(&mut s, view.0, VIEW_STATUS_INTEGRITY);
    assert_eq!(
        drain!(s, ViewClosed),
        vec![ViewClosed {
            player: PlayerId(0),
            view,
            reason: ViewCloseReason::Integrity
        }]
    );
    assert!(!s.api().view_is_open(PlayerId(0), view));
}

#[test]
fn view_input_is_rate_limited() {
    let mut s = session();
    let mut c = client(&mut s, 1);
    let view = ready_view(&mut s, &mut c);
    for _ in 0..100 {
        c.act(&mut s, view.0, 0, "save", &[]);
    }
    let first = drain!(s, ViewAction).len();
    assert!((19..=20).contains(&first), "the burst, {first}");
    s.advance(Duration::from_secs(1));
    for _ in 0..100 {
        c.act(&mut s, view.0, 0, "save", &[]);
    }
    assert_eq!(drain!(s, ViewAction).len(), 10, "then the rate");
}

#[test]
fn a_snapshot_goes_in_parts_all_or_none() {
    let mut s = session();
    let mut c = client(&mut s, 1);
    let view = ready_view(&mut s, &mut c);
    let json = format!("\"{}\"", "a".repeat(VIEW_DATA_LEN * 2));
    let sends = s.api().send_view(PlayerId(0), view, "tree", &json, None).unwrap();
    let parts: Vec<(u8, u8, u16)> = sends
        .iter()
        .filter_map(|x| match x.packet {
            Outbound::ViewData { part, parts, len, .. } => Some((part, parts, len)),
            _ => None,
        })
        .collect();
    assert_eq!(parts, vec![(0, 3, 1024), (1, 3, 1024), (2, 3, 2)]);
    let too_big = "a".repeat(VIEW_DATA_LEN * MAX_VIEW_DATA_PARTS + 1);
    assert_eq!(
        s.api()
            .send_view(PlayerId(0), view, "tree", &too_big, None)
            .unwrap_err(),
        ApiError::ViewSnapshotTooLarge
    );
    assert!(matches!(
        s.api()
            .send_view(PlayerId(0), view, "Bad-Topic", "{}", None)
            .unwrap_err(),
        ApiError::InvalidView(_)
    ));
    // A queue without room for every part sends none.
    let mut sent = 0;
    while s.api().send_view(PlayerId(0), view, "fill", "1", None).is_ok() {
        sent += 1;
        assert!(sent <= MAX_PENDING_RELIABLE);
    }
    assert_eq!(
        s.api().send_view(PlayerId(0), view, "tree", &json, None).unwrap_err(),
        ApiError::ReliableQueueFull
    );
}

// Resource "ui" with `index.html` as its HUD page (ADR 0123).
fn hud_ui(generation: u32) -> Arc<ClientResource> {
    let mut list = vec![("index.html".to_string(), b"<html></html>".to_vec())];
    list.push(("hud.html".to_string(), b"<html></html>".to_vec()));
    let mut res = ClientResource::from_files("ui", generation, list).unwrap();
    res.hud = Some(ClientHud {
        page: "hud.html".into(),
        chat: false,
    });
    Arc::new(res)
}

fn focus_params() -> ViewParams {
    ViewParams {
        page: ViewPage::Hud(HudLayer::Hud),
        input: ViewInput::Full,
        ..params()
    }
}

// A ready focus of the HUD page of resource "ui" for player 0 at revision 0.
fn ready_focus(s: &mut Session, c: &mut Client) -> ViewId {
    let (view, _) = s.api().open_view(PlayerId(0), focus_params()).expect("focus");
    c.status(s, view.0, VIEW_STATUS_READY);
    assert_eq!(drain!(s, ViewReady).len(), 1);
    view
}

#[test]
fn a_focus_opens_the_hud_page_as_a_view_of_a_resource_that_has_one() {
    let mut s = session();
    let _c = client(&mut s, 1);
    s.api().add_client_resource(ui("ui", 1, 1)).unwrap();
    assert_eq!(
        s.api().open_view(PlayerId(0), focus_params()).unwrap_err(),
        ApiError::Hud(crate::roster::HudError::NoHudPage)
    );
    s.api().remove_client_resource("ui");
    s.api().add_client_resource(hud_ui(2)).unwrap();
    let (focus, sends) = s.api().open_view(PlayerId(0), focus_params()).unwrap();
    assert_eq!(sends.len(), 1);
    assert!(matches!(
        sends[0].packet,
        Outbound::ViewOpen {
            input: VIEW_INPUT_FULL,
            flags: VIEW_FLAG_HUD,
            generation: 2,
            ref entry,
            ref origins,
            ..
        } if padded_text(entry) == Some("hud.html") && **origins == [0; VIEW_ORIGINS_LEN]
    ));
    // On the view's layer, and a view opened later takes the focus's place, as it takes any view's.
    let raised = ViewParams {
        page: ViewPage::Hud(HudLayer::View),
        ..focus_params()
    };
    let (raised, sends) = s.api().open_view(PlayerId(0), raised).unwrap();
    assert!(matches!(
        sends[0].packet,
        Outbound::ViewOpen { flags, .. } if flags == VIEW_FLAG_HUD | VIEW_FLAG_VIEW_LAYER
    ));
    let (view, sends) = s.api().open_view(PlayerId(0), params()).unwrap();
    assert!(matches!(sends[0].packet, Outbound::ViewOpen { flags: 0, .. }));
    let replaced = |view| ViewClosed {
        player: PlayerId(0),
        view,
        reason: ViewCloseReason::Replaced,
    };
    assert_eq!(drain!(s, ViewClosed), vec![replaced(focus), replaced(raised)]);
    assert!(s.api().view_is_open(PlayerId(0), view));
}

#[test]
fn a_focus_takes_only_its_own_actions_at_its_revision_while_it_lasts() {
    let mut s = session();
    let mut c = client(&mut s, 1);
    s.api().add_client_resource(hud_ui(1)).unwrap();
    let focus = ready_focus(&mut s, &mut c);
    s.api().send_view(PlayerId(0), focus, "menu", "{}", Some(4)).unwrap();
    c.act(&mut s, focus.0, 4, "save", &[]);
    // A stale revision, and an action without the focus: after its close and from the focus before.
    c.act(&mut s, focus.0, 3, "save", &[]);
    assert!(s.api().close_view(PlayerId(0), focus).is_some());
    c.act(&mut s, focus.0, 4, "save", &[]);
    let again = ready_focus(&mut s, &mut c);
    assert_ne!(again, focus);
    c.act(&mut s, focus.0, 0, "save", &[]);
    c.act(&mut s, again.0, 0, "save", &[]);
    // A view of another page in its place takes the focus away.
    s.api().open_view(PlayerId(0), params()).unwrap();
    c.act(&mut s, again.0, 0, "save", &[]);
    let got: Vec<(ViewId, u32)> = drain!(s, ViewAction)
        .into_iter()
        .map(|a| (a.view, a.revision))
        .collect();
    assert_eq!(got, vec![(focus, 4), (again, 0)]);
}

#[test]
fn a_stop_ends_the_focus_with_the_page() {
    let mut s = session();
    let mut c = client(&mut s, 1);
    s.api().add_client_resource(hud_ui(1)).unwrap();
    let focus = ready_focus(&mut s, &mut c);
    s.api().remove_client_resource("ui");
    assert!(!s.api().view_is_open(PlayerId(0), focus));
    c.act(&mut s, focus.0, 0, "save", &[]);
    assert!(drain!(s, ViewAction).is_empty());
}
