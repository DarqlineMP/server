//! The issuers of players' requests (ADR 0132 §Issuers): `dlmp.issuer()` in each source of a request and nowhere else,
//! roles changed by an issuer through the facade's one delegation check, and the trail of `audit` entries.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::super::StartSpec;
use super::ResourceId;
use super::auth_runtime::{closed, hello};
use super::roles_runtime::{FOR_GOOD, account, change, eval, held, join, server};
use crate::event::{DialogResponse, GameEvent, MenuEvent, MenuEventKind, PlayerCommand, ViewActionEvent};
use crate::roles::MAX_AUDIT_DATA;
use crate::sdk::{Issuer, PlayerActionInput, PlayerId, RoleChange, RoleTarget};
use crate::test_support::{Harness, addr};

// A panel: every source of a request reports the issuer it sees; `/give`, `/take` and `/grantable` act in the issuer's
// name, `/warn` and `note()` add entries of their own, and `audit` entries are logged as one line each.
const PANEL: &str = r#"
    local function who(tag)
        local issuer = dlmp.issuer()
        if not issuer then
            probe(tag .. " nil")
            return
        end
        local player = issuer:player()
        probe(tag .. " " .. issuer:kind() .. " " .. issuer:name() .. " " .. tostring(issuer:account()) .. " "
            .. tostring(player and player:id()))
        KEPT = issuer
    end
    local function kept()
        return tostring((pcall(KEPT.kind, KEPT)))
    end
    local function target_of(text)
        return tonumber(text) and dlmp.get_player(tonumber(text)) or text
    end

    dlmp.add_command_handler("who", function()
        who("command")
        return true
    end)
    dlmp.add_command_handler("check", function()
        probe("check " .. kept())
        return true
    end)
    dlmp.add_command_handler("dialog", function(player)
        assert(dlmp.show_dialog(player, { text = "x" }, function() who("dialog") end))
        return true
    end)
    dlmp.add_command_handler("menu", function(player)
        assert(dlmp.show_menu(player, { items = { { name = "a", label = "A" } } }, {
            on_select = function() who("menu") end,
        }))
        return true
    end)
    dlmp.add_command_handler("view", function(player)
        assert(dlmp.open_view(player, { entry = "index.html", actions = { go = {} } }, {
            on_ready = function() who("ready") end,
            on_action = function() who("view") end,
        }))
        return true
    end)
    dlmp.add_event_handler("player_action", dlmp.root, function() who("action") end)
    dlmp.add_event_handler("player_role_change", dlmp.root, function() who("role_change") end)
    dlmp.add_command_handler("later", function()
        who("later_cmd")
        dlmp.set_timer(500, 1, function()
            who("timer")
            probe("timer kept " .. kept())
        end)
        dlmp.async(function()
            dlmp.sleep(1000)
            probe("task " .. tostring(dlmp.issuer() ~= nil) .. " " .. kept())
            local ok, a, b = pcall(KEPT.add_role, KEPT, "trin", "helper")
            probe("task add " .. tostring(ok) .. " " .. tostring(a) .. " " .. tostring(b))
            dlmp.sleep(60000)
            who("late")
            probe("late kept " .. kept())
            ok = pcall(dlmp.audit, "late", { issuer = KEPT })
            probe("late audit " .. tostring(ok))
        end)
        return true
    end)

    dlmp.add_command_handler("give", function(_, target, role, seconds)
        local ok, err = dlmp.issuer():add_role(target_of(target), role, { seconds = tonumber(seconds), reason = "panel" })
        probe("give " .. tostring(ok) .. " " .. tostring(err))
        return true
    end)
    dlmp.add_command_handler("take", function(_, target, role)
        local ok, err = dlmp.issuer():remove_role(target_of(target), role)
        probe("take " .. tostring(ok) .. " " .. tostring(err))
        return true
    end)
    dlmp.add_command_handler("grantable", function()
        probe("grantable " .. table.concat(dlmp.issuer():grantable_roles(), ","))
        probe("forever " .. tostring((pcall(dlmp.issuer().add_role, dlmp.issuer(), "trin", "builder", { seconds = 0 }))))
        probe("timed take " .. tostring((pcall(dlmp.issuer().remove_role, dlmp.issuer(), "trin", "builder",
            { seconds = 5 }))))
        probe("bad reason " .. tostring(select(2, dlmp.issuer():add_role("trin", "builder",
            { reason = string.char(255) }))))
        return true
    end)
    dlmp.add_command_handler("warn", function(_, target)
        local ok, err = dlmp.audit("warn", { issuer = dlmp.issuer(), target = target_of(target), reason = "spam" })
        probe("warn " .. tostring(ok) .. " " .. tostring(err))
        return true
    end)
    function note()
        local ok, err = dlmp.audit("note", { target = "trin", reason = "r", data = { n = 1, tags = { "a" } } })
        local big = dlmp.audit("note", { data = string.rep("x", 5000) })
        local bad = pcall(dlmp.audit, "Note!", {})
        local _, bad_reason = dlmp.audit("note", { reason = string.char(255) })
        return tostring(ok) .. " " .. tostring(err) .. " " .. tostring(big) .. " " .. tostring(bad) .. " | "
            .. tostring(bad_reason)
    end

    local function party(p)
        if not p then
            return "-"
        end
        return tostring(p.kind) .. "/" .. tostring(p.name) .. "/" .. tostring(p.account) .. "/" .. tostring(p.id)
    end
    dlmp.add_event_handler("audit", dlmp.root, function(e)
        probe("audit " .. table.concat({
            e.action, party(e.issuer), party(e.target), e.reason, tostring(e.role), tostring(e.ends_at),
            table.concat(e.before or {}, ","), table.concat(e.after or {}, ","),
            e.data and dlmp.json.encode(e.data) or "-", tostring(e.time),
        }, " | "))
    end)
"#;

// The panel, with an `index.html` for its view.
fn panel(h: &mut Harness) -> (ResourceId, Rc<RefCell<Vec<String>>>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let probe_log = log.clone();
    let id = h
        .run_in_dispatch(|host| {
            host.start_resource_with_files(
                "panel",
                vec![("server.lua".into(), PANEL.into())],
                vec![("index.html".into(), b"<html></html>".to_vec())],
                |lua| {
                    let l = probe_log.clone();
                    let f = lua
                        .create_function(move |_, s: String| {
                            l.borrow_mut().push(s);
                            Ok(())
                        })
                        .expect("probe");
                    lua.globals().set("probe", f).expect("probe");
                },
            )
        })
        .0
        .expect("panel");
    (id, log)
}

// Player `id` types `/<line>`; the resources then hear what it raised.
fn command(h: &mut Harness, id: PlayerId, line: &str) {
    h.run_in_dispatch(|host| host.dispatch_command(id, line));
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
}

// The panel's lines that report neither a role change nor an audit entry.
const QUIET: &[&str] = &["audit ", "role_change "];

// What the panel logged since the last call, without the lines that start with one of `skip`.
fn take(log: &Rc<RefCell<Vec<String>>>, skip: &[&str]) -> Vec<String> {
    log.borrow_mut()
        .drain(..)
        .filter(|l| !skip.iter().any(|p| l.starts_with(p)))
        .collect()
}

#[test]
fn every_source_of_a_player_s_request_gives_the_issuer_and_nothing_else_does() {
    let (mut h, _, _) = server();
    let neo = join(&mut h, 1, "neo1");
    let (_, log) = panel(&mut h);
    let me = format!("player neo1 neo {}", neo.0);

    command(&mut h, neo, "who");
    command(&mut h, neo, "check");
    assert_eq!(
        take(&log, QUIET),
        [format!("command {me}"), "check false".into()],
        "the issuer of one command fails in the handler of the next"
    );

    command(&mut h, neo, "dialog");
    let dialog = h.host.registries.borrow().dialogs[0].dialog;
    h.run_in_dispatch(|host| {
        host.dispatch_dialog_response(&DialogResponse {
            player: neo,
            dialog,
            button: 0,
            item: None,
            text: None,
            values: None,
        })
    });
    command(&mut h, neo, "menu");
    let menu = h.host.registries.borrow().menus[0].menu;
    h.run_in_dispatch(|host| {
        host.dispatch_menu_event(&MenuEvent {
            player: neo,
            menu,
            kind: MenuEventKind::Select("a".into()),
        })
    });
    command(&mut h, neo, "view");
    let view = h.host.registries.borrow().views[0].view;
    h.run_in_dispatch(|host| {
        host.dispatch_view_ready(&crate::event::ViewReady { player: neo, view });
        host.dispatch_view_action(&ViewActionEvent {
            player: neo,
            view,
            action: "go".into(),
            args: Vec::new(),
            revision: 0,
        });
    });
    for (pressed, from_client) in [(true, true), (false, false)] {
        h.run_in_dispatch(|host| {
            host.dispatch_player_action(&PlayerActionInput {
                player: neo,
                name: "go".into(),
                pressed,
                from_client,
            })
        });
    }
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "builder", FOR_GOOD),
        Ok(())
    );
    assert_eq!(
        take(&log, &["audit "]),
        [
            format!("dialog {me}"),
            format!("menu {me}"),
            "ready nil".into(),
            format!("view {me}"),
            format!("action {me}"),
            "action nil".into(),
            "role_change nil".into(),
        ],
        "an answer to a dialog or a menu, an action of a view and a key action are requests; a page loading, the release \
         the server raises for a held action it takes back and a role change are not"
    );

    let base = h.session.now();
    command(&mut h, neo, "later");
    h.tick_timers(base + Duration::from_millis(500));
    h.tick_timers(base + Duration::from_millis(1000));
    h.tick_timers(base + Duration::from_millis(61_000));
    let lines = take(&log, QUIET);
    assert_eq!(
        lines[..5],
        [
            format!("later_cmd {me}"),
            "timer nil".into(),
            "timer kept false".into(),
            "task true true".into(),
            "task add true nil 'helper' is not among the roles you may hand out".into(),
        ],
        "a timer has no issuer and a kept one fails there; a task has it, and the issuer acts with the rights it holds"
    );
    assert_eq!(
        lines[5..],
        ["late nil", "late kept false", "late audit false"],
        "60 seconds after the request the issuer fails, in an audit entry too"
    );
}

#[test]
fn an_issuer_acts_with_the_roles_held_at_the_call_and_fails_once_its_player_left() {
    let (mut h, _, _) = server();
    let neo = join(&mut h, 1, "neo1");
    join(&mut h, 2, "trin1");
    let (_, log) = panel(&mut h);
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "moderator", FOR_GOOD),
        Ok(())
    );

    let base = h.session.now();
    command(&mut h, neo, "later");
    assert_eq!(
        change(
            &mut h,
            &Issuer::Console,
            &account("neo"),
            "moderator",
            RoleChange::Remove
        ),
        Ok(())
    );
    h.tick_timers(base + Duration::from_millis(500));
    h.tick_timers(base + Duration::from_millis(1000));
    assert_eq!(
        take(&log, QUIET)[3..],
        [
            "task true true",
            "task add true nil 'helper' is not among the roles you may hand out"
        ],
        "a role taken away between the request and the call no longer acts"
    );
    assert_eq!(held(&mut h, "trin"), Vec::<String>::new());

    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "moderator", FOR_GOOD),
        Ok(())
    );
    let base = h.session.now();
    command(&mut h, neo, "later");
    closed(&mut h, addr(1));
    hello(&mut h, addr(5), "smith1");
    let smith = h
        .session
        .api()
        .players()
        .iter()
        .find(|p| crate::text::name_str(&p.name) == "smith1")
        .map(|p| p.id);
    assert_eq!(smith, Some(neo), "the new player has the id of the one who left");
    h.tick_timers(base + Duration::from_millis(500));
    h.tick_timers(base + Duration::from_millis(1000));
    let lines = take(&log, QUIET);
    assert_eq!(
        lines[3], "task false false",
        "the issuer of a player who left: {lines:?}"
    );
    assert!(lines[4].starts_with("task add false "), "{lines:?}");
    assert!(lines[4].contains("left"), "{lines:?}");
    assert_eq!(
        held(&mut h, "trin"),
        Vec::<String>::new(),
        "the new player acts in nobody's name"
    );
}

#[test]
fn an_issuer_hands_out_roles_by_the_same_delegation_check_as_the_console() {
    let (mut h, _, _) = server();
    let neo = join(&mut h, 1, "neo1");
    let trin = join(&mut h, 2, "trin1");
    let rec = join(&mut h, 3, "rec1");
    let (_, log) = panel(&mut h);
    for (key, role) in [("neo", "moderator"), ("morph", "moderator"), ("rec", "recruiter")] {
        assert_eq!(change(&mut h, &Issuer::Console, &account(key), role, FOR_GOOD), Ok(()));
    }

    command(&mut h, neo, "grantable");
    let t = trin.0;
    for line in [
        "give trin admin".to_string(),
        "give trin marshal".into(),
        "give morph builder".into(),
        format!("give {} builder", neo.0),
        format!("give {t} trainee"),
    ] {
        command(&mut h, neo, &line);
    }
    command(&mut h, rec, "give trin helper");
    command(&mut h, neo, "give trin helper 60");
    let now = h.session.api().unix_now();
    command(&mut h, neo, "take trin trainee");
    assert_eq!(
        take(&log, QUIET),
        [
            "grantable builder,helper,trainee",
            "forever false",
            "timed take false",
            "bad reason a reason is printable text of up to 256 bytes",
            "give nil 'admin' is not among the roles you may hand out",
            "give nil only a higher rank than that of 'marshal' changes it",
            "give nil you do not outrank the account",
            "give nil nobody changes their own roles",
            "give true nil",
            "give nil 'trainee' is not among the roles you may hand out",
            "give true nil",
            "take nil the account does not hold 'trainee'",
        ]
    );
    let assignments = h.session.api().role_assignments(Some("trin"));
    assert_eq!(assignments.len(), 1, "the role with a rank replaced the one held");
    let helper = &assignments[0];
    assert_eq!(
        (
            helper.role.as_str(),
            helper.ends_at,
            helper.given_by.as_str(),
            helper.reason.as_str()
        ),
        ("helper", Some(now + 60), "account:neo", "panel")
    );
    command(&mut h, neo, "take trin helper");
    assert_eq!(take(&log, QUIET), ["take true nil"]);
    assert_eq!(held(&mut h, "trin"), Vec::<String>::new());
}

#[test]
fn every_role_change_and_every_entry_of_a_resource_reach_the_audit_event() {
    let (mut h, _, _) = server();
    let neo = join(&mut h, 1, "neo1");
    let trin = join(&mut h, 2, "trin1");
    let (panel_id, log) = panel(&mut h);
    let (n, t) = (neo.0, trin.0);
    let start = h.session.api().unix_now();
    let result = h.session.api().change_role(
        &Issuer::Console,
        &RoleTarget::Player(neo),
        "moderator",
        FOR_GOOD,
        "trusted",
    );
    assert_eq!(result, Ok(()));
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    command(&mut h, neo, "give trin builder 60");
    command(&mut h, neo, &format!("warn {t}"));
    assert_eq!(
        eval::<String>(&mut h, panel_id, "return note()"),
        Ok("true nil nil false | a reason is printable text of up to 256 bytes".to_string()),
        "data over {MAX_AUDIT_DATA} bytes and a reason that is not UTF-8 are refused, and an action outside [a-z0-9_] \
         raises"
    );
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    h.session.advance(Duration::from_secs(60));
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    let end = start + 60;
    let audit: Vec<String> = take(&log, &["role_change "])
        .into_iter()
        .filter(|l| l.starts_with("audit "))
        .collect();
    assert_eq!(
        audit,
        [
            format!(
                "audit role_add | console/console/nil/nil | nil/neo1/neo/{n} | trusted | moderator | nil |  | moderator | - \
                 | {start}"
            ),
            format!(
                "audit role_add | player/neo1/neo/{n} | nil/nil/trin/nil | panel | builder | {end} |  | builder | - | \
                 {start}"
            ),
            format!(
                "audit panel:warn | player/neo1/neo/{n} | nil/trin1/trin/{t} | spam | nil | nil |  |  | - | {start}"
            ),
            format!(
                "audit panel:note | resource/panel/nil/nil | nil/nil/trin/nil | r | nil | nil |  |  | {{\"n\":1,\"tags\":[\"a\"]}} \
                 | {start}"
            ),
            format!(
                "audit role_expire | server/server/nil/nil | nil/nil/trin/nil |  | builder | {end} | builder |  | - | {end}"
            ),
        ]
    );
    let other = Issuer::Player {
        id: neo,
        token: h.session.player_token(n).expect("token").wrapping_add(1),
    };
    assert_eq!(
        h.session
            .api()
            .audit_resource("panel", "note", Some(&other), None, "", None),
        Err(crate::roles::RoleError::IssuerExpired),
        "an issuer whose player is not the one with the id"
    );
    assert_eq!(
        h.session
            .api()
            .audit_resource("panel", "note", None, None, "", Some("x".repeat(MAX_AUDIT_DATA + 1))),
        Err(crate::roles::RoleError::DataTooLarge)
    );
}

// Starts `code` as resource `name` with `spec`; its `probe(text)` appends to `log`.
fn start(h: &mut Harness, log: &Rc<RefCell<Vec<String>>>, name: &str, code: &str, spec: StartSpec) -> ResourceId {
    let probe_log = log.clone();
    h.run_in_dispatch(|host| {
        host.start_resource_with(name, vec![("server.lua".into(), code.into())], spec, |lua| {
            let l = probe_log.clone();
            let f = lua
                .create_function(move |_, s: String| {
                    l.borrow_mut().push(s);
                    Ok(())
                })
                .expect("probe");
            lua.globals().set("probe", f).expect("probe");
        })
    })
    .0
    .expect("start")
}

#[test]
fn an_event_a_resource_raises_and_an_export_that_calls_back_get_no_issuer() {
    let (mut h, _, _) = server();
    let neo = join(&mut h, 1, "neo1");
    let log = Rc::new(RefCell::new(Vec::new()));
    start(
        &mut h,
        &log,
        "relay",
        r#"
            local function seen(tag)
                probe(tag .. " " .. tostring(dlmp.issuer() ~= nil) .. " " .. tostring((pcall(KEPT.kind, KEPT))))
            end
            dlmp.add_event_handler("relay:nested", dlmp.resource_root, function() seen("event") end)
            function back() seen("export") end
            dlmp.add_command_handler("nest", function()
                KEPT = dlmp.issuer()
                dlmp.trigger_event("nested")
                dlmp.import("hop").go()
                seen("after")
                return true
            end)
        "#,
        StartSpec {
            exports: vec!["back".into()],
            events: vec!["nested".into()],
            ..StartSpec::default()
        },
    );
    start(
        &mut h,
        &log,
        "hop",
        r#"
            local relay = dlmp.import("relay")
            function go() relay.back() end
        "#,
        StartSpec {
            dependencies: vec!["relay".into()],
            exports: vec!["go".into()],
            ..StartSpec::default()
        },
    );

    command(&mut h, neo, "nest");
    assert_eq!(
        take(&log, &[]),
        ["event false false", "export false false", "after true true"],
        "the handler of an event the resource raised and its export called back from another resource handle no \
         request, while the command's handler still does"
    );
}

#[test]
fn a_request_delivered_late_counts_its_issuer_from_the_step_it_was_made_in() {
    let (mut h, _, _) = server();
    let neo = join(&mut h, 1, "neo1");
    let (_, log) = panel(&mut h);
    for wait in [59, 61] {
        h.session.push_event(GameEvent::Command(PlayerCommand {
            id: neo,
            text: "who".into(),
        }));
        h.session.advance(Duration::from_secs(wait));
        crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    }
    assert_eq!(
        take(&log, QUIET),
        [format!("command player neo1 neo {}", neo.0), "command nil".into()],
        "a command that waited in the stream for more than 60 seconds has no issuer left"
    );
}
