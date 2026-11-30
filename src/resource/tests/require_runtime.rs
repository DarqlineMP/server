use std::path::{Path, PathBuf};

use super::super::ResourceHost;
use crate::test_support::Harness;

fn fixture_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("dlmp_0060_{tag}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("make fixture root");
    root
}

/// Writes a resource dir: a manifest (single `server.lua` entry script) plus
/// the given files. Nested paths like "sub/inner.lua" create subdirectories.
fn write_resource(root: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("make resource dir");
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"server.lua\"]\n"),
    )
    .expect("write manifest");
    for (rel, code) in files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("make module subdir");
        }
        std::fs::write(&path, code).expect("write module file");
    }
    dir
}

/// Best-effort directory symlink. Returns false where the platform needs a
/// privilege we lack (e.g. plain Windows without Developer Mode), so the
/// caller can skip a symlink-escape test rather than fail spuriously.
pub(super) fn make_dir_symlink(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(target, link).is_ok() {
            return true;
        }
        // A symlink needs a privilege we may lack; a junction resolves through
        // canonicalize the same way and needs none.
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}

#[test]
fn require_loads_caches_and_runs_body_once() {
    let root = fixture_root("cache");
    let dir = write_resource(
        &root,
        "modres",
        &[
            (
                "server.lua",
                r#"
                    local a = require("util")
                    local b = require("util")
                    assert(a == b, "repeated require returns the same cached value")
                    assert(a.tag == "util")
                    assert(util_runs == 1, "the module body ran exactly once")
                    -- Nested resource-local module: foo/bar maps to foo/bar.lua.
                    assert(require("sub/inner") == 42)
                    -- A module that returns nothing (or nil) caches as `true`.
                    assert(require("noret") == true)
                    assert(require("noret") == true, "the true normalization is stable")
                    "#,
            ),
            (
                "util.lua",
                "_G.util_runs = (_G.util_runs or 0) + 1\nreturn { tag = \"util\" }",
            ),
            ("sub/inner.lua", "return 42"),
            ("noret.lua", "_G.noret_touched = true"),
        ],
    );
    let mut host = ResourceHost::new();
    host.start_resource_from_dir(&dir)
        .expect("resource with modules starts");
}

#[test]
fn require_rejects_illegal_names() {
    let root = fixture_root("names");
    let dir = write_resource(
        &root,
        "namer",
        &[(
            "server.lua",
            r#"
                local bad = { "../evil", "foo/../bar", "foo\\bar", "/abs", "C:/x", "a.b", "foo/", "", "sub/" }
                for _, name in ipairs(bad) do
                    assert(pcall(require, name) == false, "name must be rejected: [" .. name .. "]")
                end
                -- A well-formed name for a missing file also errors (distinct from
                -- a name-escape) and does not crash.
                assert(pcall(require, "does_not_exist") == false)
                "#,
        )],
    );
    let mut host = ResourceHost::new();
    host.start_resource_from_dir(&dir).expect("name checks pass at load");
}

#[test]
fn circular_require_errors_without_hanging() {
    let root = fixture_root("cycle");
    let dir = write_resource(
        &root,
        "cyc",
        &[
            (
                "server.lua",
                r#"
                    local ok, err = pcall(require, "a")
                    assert(ok == false, "a circular require is an error, not a hang")
                    assert(string.find(tostring(err), "circular") ~= nil, "the error names the cycle")
                    "#,
            ),
            ("a.lua", "require(\"b\")\nreturn {}"),
            ("b.lua", "require(\"a\")\nreturn {}"),
        ],
    );
    let mut host = ResourceHost::new();
    host.start_resource_from_dir(&dir)
        .expect("the circular require is caught, so the load completes");
}

#[test]
fn reload_resets_the_module_cache() {
    let root = fixture_root("reload");
    let dir = write_resource(
        &root,
        "rel",
        &[
            // If the cache leaked across reload (a shared, non-VM cache), the
            // module body would be skipped on reload and util_runs would be
            // nil, failing this assert in the reloaded start.
            (
                "server.lua",
                "require(\"util\")\nassert(util_runs == 1, \"the module body ran in this VM\")",
            ),
            ("util.lua", "_G.util_runs = (_G.util_runs or 0) + 1\nreturn {}"),
        ],
    );
    let mut host = ResourceHost::new();
    let first = host.start_resource_from_dir(&dir).expect("first start");
    let second = host
        .reload_resource(first)
        .expect("reload re-runs the module body from a fresh cache");
    assert_ne!(first.0, second.0, "reload mints a fresh resource id");
    assert!(super::eval_bool(&host, second, "return util_runs == 1"));
}

#[test]
fn a_required_files_body_runs_with_the_facade_suspended() {
    use std::net::SocketAddr;

    use crate::protocol::{NAME_LEN, Outbound, PROTOCOL_VERSION};
    use crate::sdk::PlayerId;

    let root = fixture_root("suspend");
    let dir = write_resource(
        &root,
        "susp",
        &[
            (
                "server.lua",
                r#"
                    dlmp.add_command_handler("go", function(player)
                        -- First require of `late` runs INSIDE a handler, where the
                        -- facade IS installed; the module body must still run
                        -- facade-suspended (load-time semantics), so its top-level
                        -- SDK call fails and the module loads cleanly.
                        local m = require("late")
                        if m == true then
                            dlmp.send_message(player, "module loaded")
                        end
                        return true
                    end)
                    "#,
            ),
            (
                "late.lua",
                r#"
                    local ok = pcall(function() return dlmp.set_spawn_point({ x = 0.0, y = 0.0, z = 0.0 }) end)
                    assert(ok == false, "a module body must not reach the SDK facade")
                    "#,
            ),
        ],
    );

    let mut h = Harness::new();
    let a: SocketAddr = "127.0.0.9:5555".parse().expect("addr");
    let mut n = [0u8; NAME_LEN];
    n[..6].copy_from_slice(b"tester");
    h.session.client_hello(
        &crate::session::Hello {
            version: PROTOCOL_VERSION,
            name: n,
            binding: crate::test_support::TEST_BINDING,
            password_proof: [0; 32],
            credential: crate::protocol::HelloCredential::NONE,
        },
        a,
    );
    h.host.start_resource_from_dir(&dir).expect("resource starts");

    let (consumed, sends) = h.run_in_dispatch(|h| h.dispatch_command(PlayerId(0), "go"));
    assert!(consumed, "the command is consumed");
    let messages = sends
        .iter()
        .filter(|s| matches!(s.packet, Outbound::ServerMessage { .. }))
        .count();
    assert_eq!(
        messages, 1,
        "the required module loaded cleanly (its suspended-facade assert held) and the handler replied"
    );
}

#[test]
fn require_rejects_a_symlink_escape() {
    // Defense-in-depth beyond the name allowlist: a directory symlink inside
    // the resource pointing outside must not let require read through it, even
    // though the module name itself is allowlist-clean. Skips where creating a
    // symlink needs a privilege we lack (plain Windows).
    let root = fixture_root("symlink");
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).expect("outside dir");
    std::fs::write(outside.join("secret.lua"), "return 'leaked'").expect("secret");

    let dir = write_resource(&root, "linky", &[("server.lua", "return true")]);
    if !make_dir_symlink(&outside, &dir.join("escape")) {
        eprintln!("skipping require_rejects_a_symlink_escape: cannot create symlinks here");
        return;
    }

    let mut host = ResourceHost::new();
    let id = host.start_resource_from_dir(&dir).expect("resource starts");
    // "escape/secret" is allowlist-clean and maps to <resource>/escape/secret.lua,
    // but the symlink resolves it to <root>/outside/secret.lua - the
    // containment check rejects it.
    assert!(
        !super::eval_bool(&host, id, "return (pcall(require, 'escape/secret'))"),
        "a module resolving outside the resource directory is rejected"
    );
}

#[test]
fn a_runaway_required_module_is_killed_not_hung() {
    // A module body that busy-loops is cut by the (re-armed) watchdog rather
    // than hanging the server: the require errors, failing the load closed.
    let _limit = crate::resource::dispatch::short_time_limit();
    let root = fixture_root("runaway");
    let dir = write_resource(
        &root,
        "spinner",
        &[("server.lua", "require(\"spin\")"), ("spin.lua", "while true do end")],
    );
    let mut host = ResourceHost::new();
    let started = std::time::Instant::now();
    let result = host.start_resource_from_dir(&dir);
    assert!(result.is_err(), "a runaway module body fails the start");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "the time guard cut the module, no hang"
    );
}

#[test]
fn a_chain_of_modules_loads_within_the_budget_of_the_code_that_requires_them() {
    // Each module takes about 40% of the budget, so ten of them outlive the script that requires them four times over:
    // with a budget of their own each, the load would succeed.
    let limit = std::time::Duration::from_millis(200);
    let _limit = crate::resource::dispatch::test_time_limit(limit);
    let sample = mlua::Lua::new();
    let started = std::time::Instant::now();
    sample.load("for _ = 1, 2e6 do end").exec().expect("calibrate");
    let per_module = (2e6 * limit.as_secs_f64() * 0.4 / started.elapsed().as_secs_f64()).max(1.0) as u64;

    let body = format!("for _ = 1, {per_module} do end");
    let mut files: Vec<(String, String)> = (0..10).map(|i| (format!("m{i}.lua"), body.clone())).collect();
    let script = (0..10).map(|i| format!("require(\"m{i}\")\n")).collect::<String>();
    files.push(("server.lua".into(), script));
    let files: Vec<(&str, &str)> = files.iter().map(|(n, c)| (n.as_str(), c.as_str())).collect();
    let root = fixture_root("module_chain");
    let dir = write_resource(&root, "chain", &files);

    let mut host = ResourceHost::new();
    let started = std::time::Instant::now();
    let result = host.start_resource_from_dir(&dir);
    assert!(
        result.is_err(),
        "the chain ran past the script's budget and failed the start"
    );
    assert!(started.elapsed() < limit * 8, "the load took {:?}", started.elapsed());
}

/// A resource `name` whose manifest is `manifest` and whose folder holds `escape`, a link to a folder outside it with
/// `secret.html`, `secret.lua` and `secret.sql`; None where links cannot be made here.
fn resource_with_an_escape(root: &Path, name: &str, manifest: &str) -> Option<PathBuf> {
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).expect("outside dir");
    for file in ["secret.html", "secret.lua", "secret.sql"] {
        std::fs::write(outside.join(file), "THE-SECRET-CONTENT").expect("secret");
    }
    let dir = write_resource(root, name, &[("server.lua", "return true")]);
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n{manifest}"),
    )
    .expect("manifest");
    make_dir_symlink(&outside, &dir.join("escape")).then_some(dir)
}

#[test]
fn a_file_behind_a_link_out_of_the_resource_fails_its_start_and_stays_unread() {
    let root = fixture_root("file_escape");
    let cases = [
        (
            "client",
            "[server]\nscripts = [\"server.lua\"]\n\n[client]\nfiles = [\"escape/secret.html\"]\n",
        ),
        ("script", "[server]\nscripts = [\"escape/secret.lua\"]\n"),
        (
            "migration",
            "[server]\nscripts = [\"server.lua\"]\n\n[storage.migrations]\nsqlite = [\"escape/secret.sql\"]\n",
        ),
    ];
    for (name, manifest) in cases {
        let Some(dir) = resource_with_an_escape(&root, name, manifest) else {
            eprintln!("skipping: cannot create links here");
            return;
        };
        let mut host = ResourceHost::new();
        // The migration list is read for the server's backend, so the host has storage.
        let (storage, _answers) = crate::storage::Storage::new(root.join("data"));
        host.set_storage(storage);
        let error = host.start_resource_from_dir(&dir).expect_err(name).to_string();
        assert!(error.contains("outside the resource folder"), "{name}: {error}");
        assert!(!error.contains("THE-SECRET-CONTENT"), "{name}: {error}");
        assert!(
            host.client_store().read().expect("store").is_empty(),
            "{name}: nothing is served"
        );
    }
}

#[test]
fn a_link_inside_the_resource_is_followed() {
    let root = fixture_root("inner_link");
    let dir = write_resource(
        &root,
        "linked",
        &[
            ("real/server.lua", "probe_loaded = true"),
            ("real/ui.html", "<p>ui</p>"),
        ],
    );
    std::fs::write(
        dir.join("resource.toml"),
        "name = \"linked\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"inner/server.lua\"]\n\n[client]\nfiles = [\"inner/ui.html\"]\n",
    )
    .expect("manifest");
    if !make_dir_symlink(&dir.join("real"), &dir.join("inner")) {
        eprintln!("skipping a_link_inside_the_resource_is_followed: cannot create links here");
        return;
    }
    let mut h = Harness::new();
    let (started, _sends) = h.run_in_dispatch(|host| host.start_resource_from_dir(&dir));
    let id = started.expect("a link inside the folder is fine");
    assert!(super::eval_bool(&h.host, id, "return probe_loaded == true"));
    assert!(
        h.host.client_store().read().expect("store").contains_key("linked"),
        "its client file is served"
    );
}
