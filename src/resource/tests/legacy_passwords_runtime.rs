//! `dlmp.verify_legacy_password` in a resource: the stored hash it describes, what it refuses, and the answer through
//! the password worker. The vectors of each scheme are checked in `secrets.rs`.

use tokio::sync::mpsc::UnboundedReceiver;

use super::super::{ResourceHost, ResourceId};
use crate::secrets::{Done, Secrets};

const SCRIPT: &str = r#"
    MATCHES = {}
    function check(name, password, legacy)
        return dlmp.verify_legacy_password(password, legacy, function(matches)
            MATCHES[name] = matches
        end)
    end
"#;

fn start() -> (ResourceHost, ResourceId, UnboundedReceiver<Done>) {
    let mut host = ResourceHost::new();
    let (secrets, answers) = Secrets::new([7; 32]);
    host.set_secrets(secrets);
    let id = host
        .start_resource("migrate", vec![("server.lua".into(), SCRIPT.into())], |_| {})
        .expect("start");
    (host, id, answers)
}

/// Lua `code` returning `ok, err`: `queued`, `error: <err>`, or `raised: <message>` for a Lua error.
fn call(host: &ResourceHost, id: ResourceId, code: &str) -> String {
    let chunk = format!(
        r#"local ok, value, err = pcall(function() return {code} end)
        if not ok then return "raised: " .. tostring(value) end
        return value and "queued" or ("error: " .. tostring(err))"#
    );
    host.vm_of(id).expect("vm").load(chunk).eval::<String>().expect("runs")
}

#[test]
fn each_scheme_answers_through_the_callback() {
    let (mut host, id, mut answers) = start();
    let checks = [
        (
            "bcrypt",
            r#"check("bcrypt", "U*U", { scheme = "bcrypt", hash = "$2y$05$CCCCCCCCCCCCCCCCCCCCC.E5YPO9kmyuRGyh0XouQYb4YMJKvyOeW" })"#,
        ),
        (
            "whirlpool",
            r#"check("whirlpool", "abc", { scheme = "whirlpool", hash = "4E2448A4C6F486BB16B6562C73B4020BF3043E3A731BCE721AE1B303D97E6D4C7181EEBDB6C57E277D0E34957114CBD6C797FC9D95D8B582D225292076D4EEF5" })"#,
        ),
        (
            "salt_after",
            r#"check("salt_after", "ab", { scheme = "sha256", hash = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD", salt = "c" })"#,
        ),
        (
            "salt_first",
            r#"check("salt_first", "bc", { scheme = "sha256", hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", salt = "a", salt_first = true })"#,
        ),
        (
            "wrong",
            r#"check("wrong", "abd", { scheme = "md5", hash = "900150983cd24fb0d6963f7d28e17f72" })"#,
        ),
        (
            "bytes",
            r#"check("bytes", "\xa3", { scheme = "bcrypt", hash = "$2a$05$/OK.fbVrR/bpIqNJ5ianF.Sa7shbm4.OzKpvFnX1pQLmQW96oUlCq" })"#,
        ),
        (
            "not_utf8",
            r#"check("not_utf8", "abc", { scheme = "md5", hash = "\xff\xfe" })"#,
        ),
    ];
    for (name, code) in checks {
        assert_eq!(call(&host, id, code), "queued", "{name}");
    }
    assert_eq!(host.secrets_pending(), checks.len());
    let done = (0..checks.len())
        .map(|_| answers.blocking_recv().expect("an answer"))
        .collect();
    host.deliver_secrets(done);
    assert_eq!(host.secrets_pending(), 0);

    let vm = host.vm_of(id).expect("vm");
    for (name, expected) in [
        ("bcrypt", true),
        ("whirlpool", true),
        ("salt_after", true),
        ("salt_first", true),
        ("wrong", false),
        ("bytes", true),
        ("not_utf8", false),
    ] {
        let matches: Option<bool> = vm.load(format!("return MATCHES.{name}")).eval().expect("read");
        assert_eq!(matches, Some(expected), "{name}");
    }
}

#[test]
fn a_malformed_hash_raises_and_one_that_does_not_fit_is_refused() {
    let (host, id, _answers) = start();
    let md5 = r#"hash = "900150983cd24fb0d6963f7d28e17f72""#;
    let raised = [
        (
            format!(r#"check("x", "abc", {{ scheme = "sha1", {md5} }})"#),
            r#"unknown password scheme "sha1""#,
        ),
        (
            r#"check("x", "abc", { scheme = "md5" })"#.to_string(),
            "missing required field 'hash'",
        ),
        (
            format!(r#"check("x", "abc", {{ {md5} }})"#),
            "missing required field 'scheme'",
        ),
        (
            r#"check("x", "U*U", { scheme = "bcrypt", hash = "$2a$05$x", salt = "s" })"#.to_string(),
            "a bcrypt hash holds its own salt",
        ),
        (
            format!(r#"check("x", "abc", {{ scheme = "md5", {md5}, salt_first = true }})"#),
            "salt_first needs a salt",
        ),
    ];
    for (code, message) in raised {
        let result = call(&host, id, &code);
        assert!(
            result.starts_with("raised: ") && result.contains(message),
            "{code}: {result}"
        );
    }
    for (code, message) in [
        (
            format!(r#"check("x", "", {{ scheme = "md5", {md5} }})"#),
            "error: a password is 1..256 bytes",
        ),
        (
            format!(r#"check("x", string.rep("p", 257), {{ scheme = "md5", {md5} }})"#),
            "error: a password is 1..256 bytes",
        ),
        (
            format!(r#"check("x", "abc", {{ scheme = "md5", {md5}, salt = string.rep("s", 257) }})"#),
            "error: a salt is at most 256 bytes",
        ),
    ] {
        assert_eq!(call(&host, id, &code), message, "{code}");
    }
    assert_eq!(host.secrets_pending(), 0, "nothing was queued");
    assert_eq!(
        call(
            &host,
            id,
            &format!(r#"check("x", string.rep("p", 256), {{ scheme = "md5", {md5}, salt = string.rep("s", 256) }})"#)
        ),
        "queued",
        "the longest password and salt"
    );
}
