//! Roles and rights end to end (ADR 0132): accounts the auth resource names, the facade's one function that changes roles
//! and its delegation check, `confirm`, the end of a time-limited role, `player_role_change`, the issuer of a console
//! command, the rights checks of resources, and the console's `role` and `players`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::super::StartSpec;
use super::auth_runtime::hello;
use super::{ResourceId, start_probed, start_with_probe};
use crate::roles::{RoleBook, RoleDef, RoleError, RoleSet, RoleStore};
use crate::sdk::{Issuer, PlayerId, RoleChange, RoleTarget};
use crate::test_support::{Harness, TempDir, addr};

const AUTH: &str = "auth";

// The name before its trailing digits is the account key, so `neo1` and `neo2` are two connections of one account; a
// name starting with "guest" joins without one, and a name in CONFIRM has its session confirmed before the accept.
const AUTH_SCRIPT: &str = r#"
    CONFIRM = {}
    dlmp.add_event_handler("player_auth", dlmp.root, function(pending)
        local name = pending:name()
        if CONFIRM[name] then
            assert(pending:confirm_roles())
        end
        if name:sub(1, 5) == "guest" then
            assert(pending:accept())
        else
            assert(pending:accept((name:gsub("%d+$", ""))))
        end
    end)
    dlmp.add_event_handler("player_role_change", dlmp.root, function(player, role, held, reason)
        probe(player:id() .. " " .. role .. " " .. tostring(held) .. " " .. reason)
    end)
"#;

fn def(name: &str, rank: Option<i64>, rights: &[&str], includes: &[&str], grants: &[&str], confirm: bool) -> RoleDef {
    let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
    RoleDef {
        name: name.into(),
        rank,
        rights: list(rights),
        includes: list(includes),
        grants: list(grants),
        confirm,
    }
}

fn roles() -> RoleSet {
    RoleSet::resolve(vec![
        def("trainee", Some(5), &["players"], &[], &[], false),
        def("helper", Some(10), &["players"], &[], &[], false),
        def(
            "moderator",
            Some(20),
            &["roles_view"],
            &["helper"],
            &["helper", "builder", "trainee", "marshal"],
            false,
        ),
        def("marshal", Some(20), &[], &[], &[], false),
        def("recruiter", Some(25), &[], &[], &["helper"], false),
        def("admin", Some(30), &["shutdown"], &["moderator"], &["*"], true),
        def("builder", None, &["map_editor:edit"], &[], &[], false),
        def("vault", None, &["password"], &[], &[], true),
        def("wrapper", None, &[], &["vault"], &[], false),
    ])
    .expect("roles")
}

// A server where `AUTH` names accounts, with `roles()` and an empty role list, and the log of `player_role_change`.
fn staff(store: RoleStore) -> (Harness, ResourceId, Rc<RefCell<Vec<String>>>) {
    let mut h = Harness::new();
    h.session.set_auth(Some(Duration::from_secs(120)));
    h.host.set_auth_resource(Some(AUTH.into()));
    h.session.set_roles(RoleBook { set: roles(), store });
    let (id, log) = start_with_probe(&mut h, AUTH, AUTH_SCRIPT);
    (h, id, log)
}

pub(super) fn server() -> (Harness, ResourceId, Rc<RefCell<Vec<String>>>) {
    staff(RoleStore::in_memory(Some(AUTH.into())))
}

// Peer `n` joins as `name`; its player id.
pub(super) fn join(h: &mut Harness, n: u16, name: &str) -> PlayerId {
    let before: Vec<PlayerId> = h.session.api().players().iter().map(|p| p.id).collect();
    hello(h, addr(n), name);
    let after = h.session.api().players();
    after
        .iter()
        .map(|p| p.id)
        .find(|id| !before.contains(id))
        .expect("accepted")
}

fn op(roles: &[&str]) -> Issuer {
    Issuer::Operator {
        name: "op".into(),
        roles: roles.iter().map(|r| r.to_string()).collect(),
    }
}

pub(super) fn account(key: &str) -> RoleTarget {
    RoleTarget::Account(key.into())
}

// Changes a role through the facade, then lets the resources hear what it raised.
pub(super) fn change(
    h: &mut Harness,
    issuer: &Issuer,
    target: &RoleTarget,
    role: &str,
    change: RoleChange,
) -> Result<(), RoleError> {
    let result = h.session.api().change_role(issuer, target, role, change, "");
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    result
}

pub(super) const FOR_GOOD: RoleChange = RoleChange::Add { seconds: None };

pub(super) fn held(h: &mut Harness, key: &str) -> Vec<String> {
    h.session
        .api()
        .role_assignments(Some(key))
        .into_iter()
        .map(|a| a.role)
        .collect()
}

fn holds(h: &mut Harness, player: PlayerId, right: &str) -> bool {
    h.session
        .api()
        .player_authority(player)
        .expect("a player")
        .has_right(right)
}

pub(super) fn eval<T: mlua::FromLuaMulti>(h: &mut Harness, id: ResourceId, code: &str) -> Result<T, String> {
    h.run_in_dispatch(|host| host.vm_of(id).expect("vm").load(code).eval::<T>())
        .0
        .map_err(|e| e.to_string())
}

#[test]
fn delegation_needs_the_role_in_grants_a_higher_rank_and_another_account() {
    let (mut h, _, _) = server();
    let neo = join(&mut h, 1, "neo1");
    let trin = join(&mut h, 2, "trin1");
    assert_eq!(
        change(
            &mut h,
            &Issuer::Console,
            &RoleTarget::Player(neo),
            "moderator",
            FOR_GOOD
        ),
        Ok(())
    );
    let moderator = op(&["moderator"]);
    assert_eq!(
        change(&mut h, &moderator, &account("trin"), "admin", FOR_GOOD),
        Err(RoleError::NotGranted("admin".into())),
        "a role not in the issuer's grants"
    );
    assert_eq!(
        change(&mut h, &moderator, &account("trin"), "marshal", FOR_GOOD),
        Err(RoleError::RankTooLow("marshal".into())),
        "a role with the issuer's own rank"
    );
    assert_eq!(
        change(&mut h, &moderator, &account("neo"), "builder", FOR_GOOD),
        Err(RoleError::NotOutranked),
        "a target of the issuer's rank"
    );
    let neo_issuer = Issuer::Player {
        id: neo,
        token: h.session.player_token(neo.0).expect("token"),
    };
    assert_eq!(
        change(&mut h, &neo_issuer, &account("neo"), "builder", FOR_GOOD),
        Err(RoleError::OwnRoles),
        "nobody changes their own roles"
    );
    assert_eq!(
        change(&mut h, &neo_issuer, &RoleTarget::Player(trin), "trainee", FOR_GOOD),
        Ok(())
    );
    assert_eq!(
        change(&mut h, &op(&["recruiter"]), &account("trin"), "helper", FOR_GOOD),
        Err(RoleError::NotGranted("trainee".into())),
        "giving a role with a rank takes away the one held, which the issuer must be allowed to"
    );
    assert_eq!(held(&mut h, "trin"), ["trainee"], "nothing changed");
    assert_eq!(change(&mut h, &moderator, &account("trin"), "helper", FOR_GOOD), Ok(()));
    assert_eq!(held(&mut h, "trin"), ["helper"], "one role with a rank per account");
    assert_eq!(
        change(&mut h, &moderator, &account("trin"), "builder", FOR_GOOD),
        Ok(())
    );
    assert_eq!(held(&mut h, "trin"), ["helper", "builder"]);
    assert_eq!(
        change(&mut h, &moderator, &account("trin"), "vault", RoleChange::Remove),
        Err(RoleError::NotGranted("vault".into()))
    );
    assert_eq!(
        change(&mut h, &moderator, &account("trin"), "trainee", RoleChange::Remove),
        Err(RoleError::NotHeld("trainee".into()))
    );
    assert_eq!(
        change(
            &mut h,
            &Issuer::Console,
            &RoleTarget::Player(PlayerId(9)),
            "helper",
            FOR_GOOD
        ),
        Err(RoleError::PlayerNotFound(9))
    );
    let guest = join(&mut h, 3, "guest1");
    assert_eq!(
        change(&mut h, &Issuer::Console, &RoleTarget::Player(guest), "helper", FOR_GOOD),
        Err(RoleError::Guest(guest.0))
    );
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("a b"), "helper", FOR_GOOD),
        Err(RoleError::InvalidAccount)
    );
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("x"), "owner", FOR_GOOD),
        Err(RoleError::UnknownRole("owner".into()))
    );
    assert_eq!(
        h.session
            .api()
            .change_role(&Issuer::Console, &account("x"), "helper", FOR_GOOD, &"r".repeat(257)),
        Err(RoleError::InvalidReason)
    );
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("offline"), "builder", FOR_GOOD),
        Ok(()),
        "an account that is not connected"
    );
}

#[test]
fn a_role_with_confirm_acts_only_in_a_session_the_auth_resource_confirmed_but_its_rank_protects_at_once() {
    let (mut h, auth, log) = server();
    let neo1 = join(&mut h, 1, "neo1");
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "admin", FOR_GOOD),
        Ok(())
    );
    assert_eq!(*log.borrow(), [format!("{} admin true granted", neo1.0)]);
    assert!(!holds(&mut h, neo1, "shutdown"), "no rights before the confirmation");
    assert!(!holds(&mut h, neo1, "players"), "nor those it includes");
    assert_eq!(h.session.api().player_authority(neo1).map(|a| a.rank()), Ok(0));
    assert_eq!(
        change(&mut h, &op(&["moderator"]), &account("neo"), "builder", FOR_GOOD),
        Err(RoleError::NotOutranked),
        "the rank protects the account at once"
    );

    let confirm = format!("return dlmp.get_player({}):confirm_roles()", neo1.0);
    assert_eq!(eval::<bool>(&mut h, auth, &confirm), Ok(true));
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert!(holds(&mut h, neo1, "shutdown") && holds(&mut h, neo1, "players"));
    assert_eq!(h.session.api().player_authority(neo1).map(|a| a.rank()), Ok(30));
    assert_eq!(eval::<bool>(&mut h, auth, &confirm), Ok(true));
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(
        *log.borrow(),
        [
            format!("{} admin true granted", neo1.0),
            format!("{} admin true confirmed", neo1.0)
        ],
        "confirming again raises nothing"
    );

    let neo2 = join(&mut h, 2, "neo2");
    assert!(
        !holds(&mut h, neo2, "shutdown"),
        "every connection of an account starts unconfirmed"
    );
    log.borrow_mut().clear();
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "vault", FOR_GOOD),
        Ok(())
    );
    assert_eq!(
        *log.borrow(),
        [
            format!("{} vault true granted", neo1.0),
            format!("{} vault true granted", neo2.0)
        ],
        "every connection of the account hears the change"
    );
    assert!(
        holds(&mut h, neo1, "password"),
        "in a confirmed session a new role acts at once"
    );
    assert!(!holds(&mut h, neo2, "password"), "in another it waits");

    let trin = join(&mut h, 3, "trin1");
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("trin"), "wrapper", FOR_GOOD),
        Ok(())
    );
    assert!(
        !holds(&mut h, trin, "password"),
        "a role that includes a role with confirm waits too"
    );

    eval::<()>(&mut h, auth, "CONFIRM.cara1 = true").expect("set");
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("cara"), "admin", FOR_GOOD),
        Ok(())
    );
    let cara = join(&mut h, 4, "cara1");
    assert!(holds(&mut h, cara, "shutdown"), "confirmed before the accept");

    let (other, _) = start_with_probe(&mut h, "other", "");
    let refused = eval::<bool>(
        &mut h,
        other,
        &format!("return dlmp.get_player({}):confirm_roles()", neo2.0),
    );
    assert!(refused.is_err(), "only the auth resource confirms");
    assert!(!holds(&mut h, neo2, "shutdown"));
}

#[test]
fn every_kind_of_change_names_its_reason_and_a_time_limited_role_ends_by_itself() {
    let (mut h, _, log) = server();
    let neo = join(&mut h, 1, "neo1");
    let n = neo.0;
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "helper", FOR_GOOD),
        Ok(())
    );
    let week = RoleChange::Add { seconds: Some(60) };
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "moderator", week),
        Ok(())
    );
    assert_eq!(held(&mut h, "neo"), ["moderator"]);
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "builder", week),
        Ok(())
    );
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "builder", FOR_GOOD),
        Ok(())
    );
    let builder = h.session.api().role_assignments(Some("neo"));
    assert!(
        builder.iter().any(|a| a.role == "builder" && a.ends_at.is_none()),
        "giving a held role again replaces its end"
    );
    assert_eq!(change(&mut h, &Issuer::Console, &account("neo"), "vault", week), Ok(()));
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "vault", RoleChange::Remove),
        Ok(())
    );

    // Every step opens with the pass, so no tick is needed: a player silent for a minute would time out in one.
    h.session.advance(Duration::from_secs(59));
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(held(&mut h, "neo"), ["moderator", "builder"], "not before its end");
    h.session.advance(Duration::from_secs(1));
    crate::event_dispatch::lifecycle(&mut h.session, &mut h.host);
    assert_eq!(held(&mut h, "neo"), ["builder"], "no earlier role comes back");
    assert_eq!(
        *log.borrow(),
        [
            format!("{n} helper true granted"),
            format!("{n} helper false revoked"),
            format!("{n} moderator true granted"),
            format!("{n} builder true granted"),
            format!("{n} builder true granted"),
            format!("{n} vault true granted"),
            format!("{n} vault false revoked"),
            format!("{n} moderator false expired"),
        ]
    );
}

#[test]
fn the_role_list_outlives_a_restart_and_an_end_that_passed_meanwhile_applies_at_the_first_step() {
    let dir = TempDir::new("roles-restart-session");
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join(crate::roles::ROLE_FILE);
    {
        let (mut h, _, _) = staff(RoleStore::load(&path, Some(AUTH), &roles()).expect("empty"));
        let hour = RoleChange::Add { seconds: Some(3600) };
        assert_eq!(
            change(&mut h, &Issuer::Console, &account("neo"), "builder", hour),
            Ok(())
        );
        assert_eq!(
            change(&mut h, &Issuer::Console, &account("neo"), "helper", FOR_GOOD),
            Ok(())
        );
    }
    let (mut h, _, _) = staff(RoleStore::load(&path, Some(AUTH), &roles()).expect("read back"));
    assert_eq!(held(&mut h, "neo"), ["builder", "helper"]);
    h.session.advance(Duration::from_secs(3600));
    h.session.tick();
    assert_eq!(held(&mut h, "neo"), ["helper"]);
    let again = RoleStore::load(&path, Some(AUTH), &roles()).expect("read again");
    assert_eq!(again.assignments().len(), 1, "the end was written");
}

#[test]
fn a_change_the_file_cannot_take_changes_nothing_and_raises_nothing() {
    let dir = TempDir::new("roles-write-session");
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join(crate::roles::ROLE_FILE);
    let (mut h, _, log) = staff(RoleStore::load(&path, Some(AUTH), &roles()).expect("empty"));
    join(&mut h, 1, "neo1");
    std::fs::create_dir(&path).unwrap();
    let result = change(&mut h, &Issuer::Console, &account("neo"), "helper", FOR_GOOD);
    assert!(matches!(result, Err(RoleError::Write(_))), "{result:?}");
    assert!(held(&mut h, "neo").is_empty());
    assert!(log.borrow().is_empty());
}

#[test]
fn without_an_auth_resource_nobody_holds_a_role() {
    let mut h = Harness::new();
    h.session.set_roles(RoleBook {
        set: roles(),
        store: RoleStore::in_memory(None),
    });
    assert_eq!(
        h.session
            .api()
            .change_role(&Issuer::Console, &account("neo"), "helper", FOR_GOOD, ""),
        Err(RoleError::NoAuthResource)
    );
}

// A resource `name` from a folder, declaring `rights`.
fn start_declaring(h: &mut Harness, root: &TempDir, name: &str, rights: &str, script: &str) -> ResourceId {
    let dir = root.0.join(name);
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\nrights = {rights}\n"),
    )
    .expect("manifest");
    std::fs::write(dir.join("s.lua"), script).expect("script");
    h.run_in_dispatch(|host| host.start_resource_from_dir(&dir))
        .0
        .expect("starts")
}

#[test]
fn has_right_checks_the_name_and_answers_from_the_roles_that_act() {
    let (mut h, auth, _) = server();
    let neo = join(&mut h, 1, "neo1");
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "builder", FOR_GOOD),
        Ok(())
    );
    let root = TempDir::new("roles-rights");
    start_declaring(&mut h, &root, "map_editor", "[\"edit\"]", "");
    let ask = |h: &mut Harness, right: &str| {
        eval::<bool>(
            h,
            auth,
            &format!("return (dlmp.get_player({}):has_right({right:?}))", neo.0),
        )
    };
    assert_eq!(ask(&mut h, "map_editor:edit"), Ok(true));
    assert_eq!(ask(&mut h, "players"), Ok(false));
    assert_eq!(
        ask(&mut h, "stopped:fly"),
        Ok(false),
        "a resource that is not running: only the form"
    );
    for bad in [
        "Players",
        "kick",
        "*",
        "map_editor:fly",
        "map editor:edit",
        "map_editor:",
    ] {
        assert!(ask(&mut h, bad).is_err(), "{bad} raises");
    }
    let rank = eval::<i64>(&mut h, auth, &format!("return (dlmp.get_player({}):rank())", neo.0));
    assert_eq!(rank, Ok(0));
    let roles = eval::<Vec<String>>(&mut h, auth, &format!("return (dlmp.get_player({}):roles())", neo.0));
    assert_eq!(roles, Ok(vec!["builder".to_string()]));
    let key = eval::<String>(&mut h, auth, &format!("return (dlmp.get_player({}):account())", neo.0));
    assert_eq!(key, Ok("neo".to_string()));
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("trin"), "helper", FOR_GOOD),
        Ok(())
    );
    let outranks = |h: &mut Harness, target: &str| {
        eval::<bool>(
            h,
            auth,
            &format!("return (dlmp.get_player({}):outranks({target}))", neo.0),
        )
    };
    assert_eq!(outranks(&mut h, "'trin'"), Ok(false));
    assert_eq!(
        change(&mut h, &Issuer::Console, &account("neo"), "moderator", FOR_GOOD),
        Ok(())
    );
    assert_eq!(outranks(&mut h, "'trin'"), Ok(true), "rank 20 over rank 10");
    assert_eq!(
        outranks(&mut h, "'nobody'"),
        Ok(true),
        "an account without a role has rank 0"
    );
    assert!(outranks(&mut h, "'a b'").is_err(), "not an account key");
    let listed = eval::<i64>(&mut h, auth, "return #dlmp.roles()");
    assert_eq!(listed, Ok(9));
    let admin = eval::<String>(
        &mut h,
        auth,
        "for _, r in ipairs(dlmp.roles()) do if r.name == 'admin' then \
         return table.concat(r.rights, ',') .. ' ' .. tostring(r.confirm) .. ' ' .. r.rank end end",
    );
    assert_eq!(admin, Ok("players,roles_view,shutdown true 30".to_string()));
    let assignments = eval::<String>(
        &mut h,
        auth,
        "local a = dlmp.role_assignments('neo') table.sort(a, function(x, y) return x.role < y.role end) \
         return a[1].role .. ' ' .. a[1].given_by .. ' ' .. tostring(a[1].ends_at) .. ' ' .. #dlmp.role_assignments()",
    );
    assert_eq!(assignments, Ok("builder console nil 3".to_string()));
}

#[test]
fn a_console_command_s_issuer_works_in_its_handler_and_tasks_and_nowhere_else() {
    let mut h = Harness::new();
    h.session.set_roles(RoleBook {
        set: roles(),
        store: RoleStore::in_memory(None),
    });
    let base = h.session.now();
    h.run_in_dispatch(|host| {
        let spec = StartSpec {
            exports: vec!["peek".into()],
            ..StartSpec::default()
        };
        host.start_resource_with(
            "peek",
            vec![(
                "s.lua".into(),
                "function peek() return tostring(dlmp.issuer()) end".into(),
            )],
            spec,
            |_| {},
        )
    })
    .0
    .expect("peek");
    let log = Rc::new(RefCell::new(Vec::new()));
    let probe_log = log.clone();
    h.run_in_dispatch(|host| {
        let spec = StartSpec {
            dependencies: vec!["peek".into()],
            ..StartSpec::default()
        };
        host.start_resource_with("staff", vec![("s.lua".into(), ISSUER_SCRIPT.into())], spec, |lua| {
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
    .expect("staff");
    let night = op(&["helper"]);
    let answer = h.run_in_dispatch(|host| host.run_console_command("who", &night)).0;
    assert_eq!(answer.map(|a| a.is_ok()), Some(true));
    assert_eq!(
        *log.borrow(),
        ["handler operator op true false nil nil", "other nil"],
        "the operator's rights; another resource sees no issuer"
    );
    h.tick_timers(base + Duration::from_millis(500));
    h.tick_timers(base + Duration::from_millis(1000));
    h.tick_timers(base + Duration::from_millis(61_000));
    assert_eq!(
        log.borrow()[2..],
        ["timer nil false", "task true true", "late nil false"],
        "a timer has no issuer and a kept one fails there; a task has it for 60 seconds"
    );
    log.borrow_mut().clear();
    h.run_in_dispatch(|host| host.run_console_command("who", &Issuer::Console));
    assert_eq!(log.borrow()[0], "handler console console true true nil nil");
}

const ISSUER_SCRIPT: &str = r#"
    local peek = dlmp.import("peek")
    dlmp.add_console_command("who", function()
        local issuer = dlmp.issuer()
        probe("handler " .. issuer:kind() .. " " .. issuer:name() .. " " .. tostring(issuer:has_right("players")) .. " "
            .. tostring(issuer:has_right("shutdown")) .. " " .. tostring(issuer:player()) .. " "
            .. tostring(issuer:account()))
        probe("other " .. peek.peek())
        KEPT = issuer
        if issuer:kind() == "console" then
            return
        end
        dlmp.set_timer(500, 1, function()
            probe("timer " .. tostring(dlmp.issuer()) .. " " .. tostring((pcall(KEPT.kind, KEPT))))
        end)
        dlmp.async(function()
            dlmp.sleep(1000)
            probe("task " .. tostring(dlmp.issuer() ~= nil) .. " " .. tostring((pcall(KEPT.kind, KEPT))))
            dlmp.sleep(60000)
            probe("late " .. tostring(dlmp.issuer()) .. " " .. tostring((pcall(KEPT.kind, KEPT))))
        end)
    end)
"#;

#[test]
fn the_console_role_command_changes_and_lists_roles_and_players_shows_accounts() {
    let (mut h, _, _) = server();
    let neo = join(&mut h, 1, "neo1");
    let run = |h: &mut Harness, issuer: &Issuer, line: &str| {
        let out = crate::operator::dispatch(line, &mut h.session.api(), issuer).expect("an answer");
        (out.reply.status, out.reply.text)
    };
    use crate::operator::OperatorStatus::{Failed, Success, Usage};
    let (status, text) = run(
        &mut h,
        &Issuer::Console,
        &format!("role add {} moderator 0 trusted", neo.0),
    );
    assert_eq!((status, text.as_str()), (Success, "role add: moderator given for good"));
    let (status, _) = run(&mut h, &Issuer::Console, "role add account:trin helper 90");
    assert_eq!(status, Success);
    let (status, text) = run(&mut h, &op(&["helper"]), "role add account:x builder 0");
    assert_eq!(status, Failed);
    assert!(
        text.contains("'builder' is not among the roles you may hand out"),
        "{text}"
    );
    let (status, text) = run(&mut h, &Issuer::Console, "role list account:trin");
    assert_eq!(
        (status, text.as_str()),
        (Success, "account trin:\n  helper 90 min left by=console")
    );
    let (_, text) = run(&mut h, &Issuer::Console, &format!("role list {}", neo.0));
    assert_eq!(text, "account neo:\n  moderator for good by=console reason=\"trusted\"");
    let (_, text) = run(&mut h, &Issuer::Console, "role list");
    assert!(text.starts_with("9 role(s):"), "{text}");
    assert!(text.contains("\n  moderator rank=20 confirm=false rights=players,roles_view grants=builder,helper,marshal,trainee\n    account=neo for good by=console reason=\"trusted\""), "{text}");
    let (status, _) = run(&mut h, &Issuer::Console, "role remove account:trin helper");
    assert_eq!(status, Success);
    for usage in [
        "role",
        "role add",
        "role add 1 helper",
        "role add 1 helper soon",
        "role list a b",
        "role kick",
    ] {
        assert_eq!(run(&mut h, &Issuer::Console, usage).0, Usage, "{usage}");
    }

    let (_, players) = run(&mut h, &op(&["helper"]), "players");
    assert!(players.contains("account=neo roles=moderator"), "{players}");
    assert!(!players.contains("ip="), "addresses need players_ip: {players}");
    let (_, players) = run(&mut h, &Issuer::Console, "players");
    assert!(players.contains("ip=127.0.0.1"), "{players}");
}

#[test]
fn a_resource_console_command_names_a_right_it_declares() {
    let mut h = Harness::new();
    let root = TempDir::new("roles-commands");
    let id = start_declaring(
        &mut h,
        &root,
        "shop",
        "[\"refund\"]",
        "ok, err = dlmp.add_console_command('refund', print, { right = 'refund' })\n\
         ok2, err2 = dlmp.add_console_command('steal', print, { right = 'steal' })",
    );
    assert_eq!(h.host.console_command_right("refund"), Some(Some("shop:refund".into())));
    assert_eq!(h.host.console_command_right("steal"), None);
    assert!(super::eval_bool(
        &h.host,
        id,
        "return ok == true and ok2 == nil and err2:find('steal') ~= nil"
    ));
    h.run_in_dispatch(|host| start_probed(host, "other", "dlmp.add_console_command('free', print)"));
    assert_eq!(h.host.console_command_right("free"), Some(None));
}
