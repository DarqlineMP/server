use super::*;
use crate::test_support::TempDir;

const NOW: u64 = 1_800_000_000;

fn def(name: &str, rank: Option<i64>, rights: &[&str]) -> RoleDef {
    RoleDef {
        name: name.into(),
        rank,
        rights: rights.iter().map(|r| r.to_string()).collect(),
        ..RoleDef::default()
    }
}

fn set() -> RoleSet {
    RoleSet::resolve(vec![
        def("admin", Some(30), &["*"]),
        def("moderator", Some(20), &["players"]),
        def("builder", None, &["map_editor:edit"]),
    ])
    .expect("roles")
}

fn held(account: &str, role: &str, ends_at: Option<u64>) -> Assignment {
    Assignment {
        account: account.into(),
        role: role.into(),
        ends_at,
        given_by: "console".into(),
        given_at: NOW,
        reason: String::new(),
    }
}

#[test]
fn a_right_is_one_of_the_server_s_or_a_resource_s() {
    assert_eq!(parse_right("players"), Ok(Right::Server("players")));
    assert_eq!(
        parse_right("map_editor:edit"),
        Ok(Right::Resource {
            resource: "map_editor",
            right: "edit"
        })
    );
    for bad in [
        "*",
        "kick",
        "resource list",
        "Map:edit",
        "map:Edit",
        "map:",
        ":edit",
        "map:a:b",
        "",
    ] {
        assert!(parse_right(bad).is_err(), "{bad:?}");
    }
    assert!(parse_right(&format!("map:{}", "a".repeat(33))).is_err());
}

#[test]
fn an_account_key_is_printable_ascii_without_spaces() {
    assert!(account_key_ok("3f2a9c"));
    assert!(account_key_ok(&"k".repeat(MAX_ACCOUNT_KEY)));
    for bad in ["", "a b", "ключ", "a\tb", &"k".repeat(MAX_ACCOUNT_KEY + 1)] {
        assert!(!account_key_ok(bad), "{bad:?}");
    }
}

#[test]
fn authority_is_the_union_of_the_acting_roles_and_the_highest_rank() {
    let set = set();
    let a = set.authority(["moderator", "builder"]);
    assert!(a.has_right("players") && a.has_right("map_editor:edit"));
    assert!(!a.has_right("shutdown") && !a.has_every_right());
    assert_eq!(a.rank(), 20);
    assert!(a.outranks(19) && !a.outranks(20));
    let star = set.authority(["admin"]);
    assert!(star.has_right("shutdown") && star.has_every_right());
    let console = Authority::console();
    assert!(console.has_every_right() && console.grants("admin") && console.outranks(u8::MAX));
    assert_eq!(set.rank(["builder"]), 0, "a role without a rank outranks nobody");
}

#[test]
fn a_missing_file_is_an_empty_list_and_a_change_outlives_a_restart() {
    let dir = TempDir::new("roles-restart");
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join(ROLE_FILE);
    let mut store = RoleStore::load(&path, Some("accounts"), &set()).expect("a missing file");
    assert!(store.assignments().is_empty());
    let list = vec![held("k1", "admin", None), held("k2", "builder", Some(NOW + 60))];
    store.replace(list.clone()).expect("written");
    let again = RoleStore::load(&path, Some("accounts"), &set()).expect("read back");
    assert_eq!(again.assignments(), list.as_slice());
    assert_eq!(again.auth_resource(), Some("accounts"));
}

#[test]
fn a_file_the_server_cannot_trust_stops_it() {
    let dir = TempDir::new("roles-bad");
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join(ROLE_FILE);
    let entry = |account: &str, role: &str| {
        format!("[[role]]\naccount = \"{account}\"\nrole = \"{role}\"\ngiven_by = \"console\"\ngiven_at = 1\n")
    };
    let head = "auth_resource = \"accounts\"\n";
    let bad = [
        ("auth_resource = \"accounts\"\n[[role\n".to_string(), "broken TOML"),
        (
            format!("{head}{}", entry("k1", "owner")),
            "a role [roles] does not define",
        ),
        (
            format!("{head}{}{}", entry("k1", "builder"), entry("k1", "builder")),
            "one role twice",
        ),
        (
            format!("{head}{}{}", entry("k1", "admin"), entry("k1", "moderator")),
            "two roles with a rank",
        ),
        (format!("{head}{}", entry("a b", "admin")), "not an account key"),
        (
            format!("auth_resource = \"web_login\"\n{}", entry("k1", "admin")),
            "another auth resource",
        ),
        (
            format!("{head}[[role]]\naccount = \"k\"\nrole = \"admin\"\n"),
            "missing fields",
        ),
        (format!("{head}{}level = 3\n", entry("k1", "admin")), "an unknown key"),
    ];
    for (text, what) in bad {
        std::fs::write(&path, text).unwrap();
        assert!(RoleStore::load(&path, Some("accounts"), &set()).is_err(), "{what}");
    }
    std::fs::write(&path, head).unwrap();
    assert!(
        RoleStore::load(&path, None, &set()).is_err(),
        "a file of an auth resource the configuration no longer names"
    );
    assert!(RoleStore::load(&path, Some("accounts"), &set()).is_ok());
}

#[test]
fn a_failed_write_changes_nothing() {
    let dir = TempDir::new("roles-write");
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join(ROLE_FILE);
    let mut store = RoleStore::load(&path, Some("accounts"), &set()).expect("empty");
    // The file's place is taken by a directory, so the rename over it fails.
    std::fs::create_dir(&path).unwrap();
    assert!(store.replace(vec![held("k1", "admin", None)]).is_err());
    assert!(store.assignments().is_empty());
}

#[test]
fn an_ended_role_goes_even_when_the_file_cannot_take_it() {
    let dir = TempDir::new("roles-expire");
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join(ROLE_FILE);
    let mut store = RoleStore::load(&path, Some("accounts"), &set()).expect("empty");
    store
        .replace(vec![held("k1", "builder", Some(NOW)), held("k2", "admin", None)])
        .expect("written");
    assert_eq!(store.expire(NOW - 1).0, Vec::new(), "not before its end");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let (gone, error) = store.expire(NOW);
    assert_eq!(gone, vec![held("k1", "builder", Some(NOW))]);
    assert!(error.is_some());
    assert_eq!(store.assignments(), [held("k2", "admin", None)].as_slice());
}
