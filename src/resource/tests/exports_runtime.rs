use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::super::{ResourceError, ResourceHost, ResourceId, StartSpec};
use crate::test_support::Harness;

const LIB: &str = "\
        function echo(x) return x end\n\
        function sum(a, b) return a + b end\n\
        function pack(a, b) return { a = a, b = b } end\n";

/// Starts an in-memory resource with explicit dependencies/exports (no disk).
fn start_spec(
    host: &mut ResourceHost,
    name: &str,
    code: &str,
    deps: &[&str],
    exports: &[&str],
) -> Result<ResourceId, ResourceError> {
    host.start_resource_with(
        name,
        vec![("server.lua".into(), code.into())],
        StartSpec {
            dependencies: deps.iter().map(|s| s.to_string()).collect(),
            exports: exports.iter().map(|s| s.to_string()).collect(),
            dir: None,
            client: None,
            storage: None,
        },
        |_| {},
    )
}

/// pcall wrapper truncated to its ok flag: `false` means the export call raised.
fn call_ok(host: &ResourceHost, id: ResourceId, body: &str) -> bool {
    super::eval_bool(host, id, &format!("return (pcall(function() {body} end))"))
}

#[test]
fn imports_marshal_scalars_and_tables_across_vms() {
    let mut host = ResourceHost::new();
    start_spec(&mut host, "lib", LIB, &[], &["echo", "sum", "pack"]).expect("lib starts");
    let caller = start_spec(&mut host, "caller", "", &["lib"], &[]).expect("caller starts");

    assert!(super::eval_bool(
        &host,
        caller,
        "return dlmp.import('lib').echo('hi') == 'hi'"
    ));
    assert!(super::eval_bool(
        &host,
        caller,
        "return dlmp.import('lib').sum(2, 3) == 5"
    ));
    assert!(
        super::eval_bool(
            &host,
            caller,
            "local t = dlmp.import('lib').pack(4, 5); return t.a == 4 and t.b == 5"
        ),
        "a plain table survives the round trip"
    );
}

#[test]
fn imports_reject_non_data_and_missing_targets() {
    let mut host = ResourceHost::new();
    let lib = start_spec(&mut host, "lib", LIB, &[], &["echo"]).expect("lib");
    let caller = start_spec(&mut host, "caller", "", &["lib"], &[]).expect("caller");

    assert!(
        !call_ok(&host, caller, "return dlmp.import('lib').echo(function() end)"),
        "a function argument is rejected"
    );
    assert!(
        !call_ok(
            &host,
            caller,
            "local t = {}; t.self = t; return dlmp.import('lib').echo(t)"
        ),
        "a cyclic table is rejected"
    );
    assert!(
        !call_ok(&host, caller, "return dlmp.import('lib').nope()"),
        "an undeclared function is a Lua error"
    );

    // Stopping the target (allowed while a dependent runs) makes the call
    // fail — the imported proxy resolves by name lazily, so it errors rather
    // than calling into a gone VM.
    host.stop_resource(lib).expect("stop lib");
    assert!(
        !call_ok(&host, caller, "return dlmp.import('lib').echo(1)"),
        "a call into a stopped resource is a Lua error"
    );
}

#[test]
fn import_is_gated_on_declared_dependencies() {
    // `import` is the ONLY cross-resource surface, and it is gated
    // on `[server] dependencies`. An undeclared target is a Lua error at the
    // import call, before any function access. The removed raw `dlmp.exports`
    // table is gone, so there is no ungated bypass.
    let mut host = ResourceHost::new();
    start_spec(&mut host, "lib", LIB, &[], &["echo"]).expect("lib");
    let declared = start_spec(&mut host, "declared", "", &["lib"], &[]).expect("declared");
    let undeclared = start_spec(&mut host, "undeclared", "", &[], &[]).expect("undeclared");

    assert!(
        super::eval_bool(&host, declared, "return dlmp.import('lib').echo(7) == 7"),
        "a declared dependency imports and calls"
    );
    assert!(
        !call_ok(&host, undeclared, "return dlmp.import('lib')"),
        "importing an undeclared resource is a Lua error"
    );
    assert!(
        super::eval_bool(&host, undeclared, "return dlmp.exports == nil"),
        "the raw exports table is not a public surface"
    );

    // With dependency gating plus an acyclic start graph, unbounded export
    // recursion is structurally impossible (a resource cannot import itself,
    // and a -> b -> a would be a start cycle), so the internal depth guard is
    // now a pure defensive backstop rather than a reachable path.
}

#[test]
fn a_dependency_must_be_running_before_its_dependent() {
    let mut host = ResourceHost::new();
    assert!(
        matches!(
            start_spec(&mut host, "b", "", &["a"], &[]),
            Err(ResourceError::MissingDependency { .. })
        ),
        "b cannot start before a"
    );
    start_spec(&mut host, "a", "", &[], &[]).expect("a starts");
    start_spec(&mut host, "b", "", &["a"], &[]).expect("b starts once a is up");
}

#[test]
fn a_missing_export_fails_the_start_closed() {
    let mut host = ResourceHost::new();
    let err = start_spec(&mut host, "lib", "function real() end", &[], &["real", "ghost"]);
    assert!(matches!(err, Err(ResourceError::MissingExport { .. })));
    assert!(host.resource_id("lib").is_none(), "the failed start rolled back");
}

fn fixture_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("dlmp_0034_{tag}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("make fixture root");
    root
}

fn write_res(root: &Path, name: &str, deps: &[&str]) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("make resource dir");
    let deps_line = if deps.is_empty() {
        String::new()
    } else {
        let list = deps.iter().map(|d| format!("\"{d}\"")).collect::<Vec<_>>().join(", ");
        format!("dependencies = [{list}]\n")
    };
    std::fs::write(
        dir.join("resource.toml"),
        format!("name = \"{name}\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"s.lua\"]\n{deps_line}"),
    )
    .expect("write manifest");
    std::fs::write(dir.join("s.lua"), "").expect("write script");
}

fn ordered_names(order: &[PathBuf]) -> Vec<String> {
    order
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn plan_startup_orders_by_dependency() {
    let root = fixture_root("order");
    write_res(&root, "a", &[]);
    write_res(&root, "b", &["a"]);
    write_res(&root, "c", &["b", "a"]);
    let host = ResourceHost::new();
    let order = host.plan_startup(&root, &["c", "b", "a"]).expect("plan");
    assert_eq!(ordered_names(&order), vec!["a", "b", "c"]);
}

#[test]
fn plan_startup_rejects_missing_and_cyclic_dependencies() {
    let host = ResourceHost::new();

    let missing = fixture_root("missing");
    write_res(&missing, "solo", &["absent"]);
    assert!(matches!(
        host.plan_startup(&missing, &["solo"]),
        Err(ResourceError::MissingDependency { .. })
    ));

    let cycle = fixture_root("cycle");
    write_res(&cycle, "x", &["y"]);
    write_res(&cycle, "y", &["x"]);
    assert!(matches!(
        host.plan_startup(&cycle, &["x", "y"]),
        Err(ResourceError::DependencyCycle(_))
    ));
}

#[test]
fn every_shipped_resource_plans_on_its_own() {
    // A shipped resource starts alone; only the demo needs another one, `accounts`, for its records.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
    let host = ResourceHost::new();
    for entry in std::fs::read_dir(&root).expect("resources dir") {
        let dir = entry.expect("entry").path();
        if !dir.join("resource.toml").is_file() {
            continue;
        }
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let batch: &[&str] = if name == "demo" {
            &["accounts", "demo"]
        } else {
            &[name.as_str()]
        };
        host.plan_startup(&root, batch)
            .unwrap_or_else(|e| panic!("{name} plans alone: {e:?}"));
    }
}

#[test]
fn reloading_a_dependency_rebinds_the_dependents_import() {
    // The import resolves the export by name on each call, so it reaches the fresh VM after a reload of the dependency.
    let root = fixture_root("reload_dependency");
    let write = |name: &str, manifest_tail: &str, code: &str| {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).expect("make resource dir");
        std::fs::write(
            dir.join("resource.toml"),
            format!(
                "name = \"{name}\"
type = \"library\"

[server]
scripts = [\"s.lua\"]
{manifest_tail}"
            ),
        )
        .expect("write manifest");
        std::fs::write(dir.join("s.lua"), code).expect("write script");
        dir
    };
    let counter = write(
        "counter",
        "exports = [\"add\"]
",
        "local n = 0
function add() n = n + 1 return n end
",
    );
    let user = write(
        "user",
        "dependencies = [\"counter\"]
",
        "local counter = dlmp.import(\"counter\")
function bump() return counter.add() end
",
    );
    let mut host = ResourceHost::new();
    let before = host.start_resource_from_dir(&counter).expect("counter starts");
    let user = host.start_resource_from_dir(&user).expect("user starts");
    assert!(super::eval_bool(&host, user, "bump() return bump() == 2"));

    let after = host
        .reload_resource(before)
        .expect("a dependency reloads while its dependent runs");
    assert_ne!(before.0, after.0, "reload mints a fresh resource id");
    assert!(
        super::eval_bool(&host, user, "return bump() == 1"),
        "the import reaches the fresh VM, whose count starts over"
    );
}

#[test]
fn export_calls_that_each_return_in_time_end_with_their_callers_budget() {
    let limit = Duration::from_millis(200);
    let _limit = crate::resource::dispatch::test_time_limit(limit);
    let mut h = Harness::new();
    let lib = h
        .run_in_dispatch(|host| start_spec(host, "lib", "function work(n) for _ = 1, n do end end", &[], &["work"]))
        .0
        .expect("lib starts");

    // One call takes about 40% of the budget on this machine: well within the callee's own budget, while 40 calls
    // outlive the caller's 8 times over.
    const SAMPLE: f64 = 2e6;
    let started = Instant::now();
    h.host
        .vm_of(lib)
        .expect("vm")
        .load("work(2e6)")
        .exec()
        .expect("calibrate");
    let per_call = (SAMPLE * limit.as_secs_f64() * 0.4 / started.elapsed().as_secs_f64()).max(1.0) as u64;

    let log = Rc::new(RefCell::new(Vec::new()));
    let probe_log = log.clone();
    let script = format!(
        "local lib = dlmp.import('lib')\n\
         dlmp.set_timer(50, 1, function()\n\
             probe('start')\n\
             for _ = 1, 40 do lib.work({per_call}) end\n\
             probe('outlived')\n\
         end)\n"
    );
    h.run_in_dispatch(|host| {
        host.start_resource_with(
            "caller",
            vec![("server.lua".into(), script)],
            StartSpec {
                dependencies: vec!["lib".into()],
                exports: vec![],
                dir: None,
                client: None,
                storage: None,
            },
            move |lua| {
                let l = probe_log.clone();
                let probe = lua.create_function(move |_, s: String| {
                    l.borrow_mut().push(s);
                    Ok(())
                });
                lua.globals().set("probe", probe.expect("probe")).expect("set probe");
            },
        )
    })
    .0
    .expect("caller starts");

    let base = h.session.now();
    let started = Instant::now();
    let _sends = h.tick_timers(base + Duration::from_millis(70));
    assert_eq!(*log.borrow(), vec!["start"], "the loop ended at the caller's budget");
    assert!(
        started.elapsed() < limit * 8,
        "the callback took {:?}",
        started.elapsed()
    );
}
