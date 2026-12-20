//! Headless tests of a resource: the Lua files in its `tests` folder. Each file registers its tests with
//! `test(name, fn)`; each test runs on a fresh world with the resource and its dependencies started, and fails on an
//! error of its own or on an error that escaped the resources' Lua code. See docs/guides/testing.md.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Function, Lua, LuaOptions, StdLib, Table};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::{Layer, SubscriberExt};

use super::logs::{LogBuffer, LogLine};
use super::lua_api::{self, WorldRef};
use super::world::World;

/// The folder of a resource that holds its tests.
pub const TESTS_DIR: &str = "tests";
/// The log lines a test keeps.
const CASE_LOG_LINES: usize = 2000;
/// How long a test file's Lua code may run, its load and one test together.
#[cfg(not(test))]
const TIME_LIMIT: Duration = Duration::from_secs(60);
#[cfg(test)]
const TIME_LIMIT: Duration = Duration::from_secs(2);
/// The log lines a failed test shows.
const SHOWN_LOG_LINES: usize = 20;

/// One test and how it ended.
#[derive(Debug)]
pub struct Case {
    /// The test file, relative to the resource.
    pub file: String,
    pub name: String,
    /// Why the test failed; None when it passed.
    pub failure: Option<String>,
    /// Errors that escaped the resources' Lua code while the test ran; any fails the test.
    pub script_errors: Vec<String>,
    /// What the server logged while the test ran.
    pub log: Vec<LogLine>,
    pub took: Duration,
}

impl Case {
    pub fn passed(&self) -> bool {
        self.failure.is_none() && self.script_errors.is_empty()
    }
}

/// The tests of one resource.
#[derive(Debug)]
pub struct Report {
    pub resource: String,
    pub cases: Vec<Case>,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.cases.iter().all(Case::passed)
    }

    /// The report as the command line and the MCP server show it: a line per test, the reasons and the last log lines
    /// of a failed one, and the totals.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for case in &self.cases {
            let verdict = if case.passed() { "PASS" } else { "FAIL" };
            out.push_str(&format!(
                "{verdict} {}/{}: {} ({} ms)\n",
                self.resource,
                case.file,
                case.name,
                case.took.as_millis()
            ));
            if case.passed() {
                continue;
            }
            if let Some(failure) = &case.failure {
                out.push_str(&indent(failure));
            }
            for error in &case.script_errors {
                out.push_str(&indent(&format!("script error: {error}")));
            }
            let shown = case.log.len().saturating_sub(SHOWN_LOG_LINES);
            if !case.log.is_empty() {
                out.push_str("    log:\n");
                for line in &case.log[shown..] {
                    let mut text = line.text.lines();
                    out.push_str(&format!(
                        "      {:>5} {}\n",
                        line.level,
                        text.next().unwrap_or_default()
                    ));
                    for more in text {
                        out.push_str(&format!("            {more}\n"));
                    }
                }
            }
        }
        let passed = self.cases.iter().filter(|c| c.passed()).count();
        out.push_str(&format!("{passed} passed, {} failed\n", self.cases.len() - passed));
        out
    }
}

fn indent(text: &str) -> String {
    text.lines().map(|l| format!("    {l}\n")).collect()
}

/// Runs the tests of the resource `resource` installed under `root` whose names contain `filter`. Fails when the
/// resource or its tests cannot be found.
pub fn run(root: &Path, resource: &str, filter: Option<&str>) -> Result<Report, String> {
    let Some(dir) = super::installed_resource(root, resource) else {
        return Err(format!("no resource '{resource}' in {}", root.display()));
    };
    let files = test_files(&dir.join(TESTS_DIR))?;
    if files.is_empty() {
        return Err(format!("resource '{resource}' has no {TESTS_DIR}/*.lua"));
    }
    let mut cases = Vec::new();
    for path in files {
        let file = format!(
            "{TESTS_DIR}/{}",
            path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
        );
        let started = Instant::now();
        let source = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()));
        let names = source.clone().and_then(|source| test_names(resource, &file, &source));
        let (source, names) = match (source, names) {
            (Ok(source), Ok(names)) => (source, names),
            (Err(e), _) | (_, Err(e)) => {
                cases.push(Case {
                    file,
                    name: "(load)".to_string(),
                    failure: Some(e),
                    script_errors: Vec::new(),
                    log: Vec::new(),
                    took: started.elapsed(),
                });
                continue;
            }
        };
        for (index, name) in names.into_iter().enumerate() {
            if filter.is_some_and(|f| !name.contains(f)) {
                continue;
            }
            cases.push(run_case(root, resource, &file, &source, index, name));
        }
    }
    Ok(Report {
        resource: resource.to_string(),
        cases,
    })
}

// The `.lua` files directly in `dir`, by name.
fn test_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "lua"))
        .collect();
    files.sort();
    Ok(files)
}

// A test VM with the helpers and a `test` that keeps the test functions in order; `names` gets their names.
fn test_vm(resource: &str, file: &str, source: &str) -> Result<(Lua, Table, Vec<String>), String> {
    let shown = |e: mlua::Error| describe(&e);
    // The resource's sandbox: a test file of a resource from elsewhere reaches no more of the machine than its scripts.
    // No `coroutine` either: the time limit's hook does not reach other threads.
    let lua = Lua::new_with(
        StdLib::TABLE | StdLib::STRING | StdLib::UTF8 | StdLib::MATH,
        LuaOptions::default(),
    )
    .map_err(shown)?;
    lua_api::install_helpers(&lua).map_err(shown)?;
    // A test that never returns would hold the runner, and an MCP client's every later call with it.
    let deadline = Instant::now() + TIME_LIMIT;
    lua.set_hook(mlua::HookTriggers::new().every_nth_instruction(10_000), move |_, _| {
        if Instant::now() > deadline {
            Err(mlua::Error::runtime(format!(
                "the test ran past its time limit of {} s",
                TIME_LIMIT.as_secs()
            )))
        } else {
            Ok(mlua::VmState::Continue)
        }
    })
    .map_err(shown)?;
    let tests = lua.create_table().map_err(shown)?;
    let names = Rc::new(RefCell::new(Vec::new()));
    let (kept, named) = (tests.clone(), names.clone());
    let register = lua
        .create_function(move |_, (name, f): (String, Function)| {
            if name.is_empty() {
                return Err(mlua::Error::runtime("a test needs a name"));
            }
            // A test is found again by its name and place, so a name stands for one test.
            if named.borrow().contains(&name) {
                return Err(mlua::Error::runtime(format!(
                    "a test named '{name}' is registered already"
                )));
            }
            kept.push(f)?;
            named.borrow_mut().push(name);
            Ok(())
        })
        .map_err(shown)?;
    lua.globals().set("test", register).map_err(shown)?;
    lua.load(source)
        .set_name(format!("@{resource}/{file}"))
        .exec()
        .map_err(shown)?;
    let names = names.take();
    Ok((lua, tests, names))
}

fn test_names(resource: &str, file: &str, source: &str) -> Result<Vec<String>, String> {
    test_vm(resource, file, source).map(|(_, _, names)| names)
}

fn run_case(root: &Path, resource: &str, file: &str, source: &str, index: usize, name: String) -> Case {
    let started = Instant::now();
    let buffer = LogBuffer::new(CASE_LOG_LINES);
    let subscriber = tracing_subscriber::registry().with(buffer.clone().with_filter(LevelFilter::INFO));
    let outcome =
        tracing::subscriber::with_default(subscriber, || run_test(root, resource, file, source, index, &name));
    let (log, _) = buffer.after(0);
    let mut script_errors: Vec<String> = log
        .iter()
        .filter(|l| l.is_script_error())
        .map(|l| l.text.clone())
        .collect();
    let dropped = buffer.script_errors().saturating_sub(script_errors.len() as u64);
    if dropped > 0 {
        script_errors.push(format!("{dropped} earlier script errors are no longer in the log"));
    }
    Case {
        file: file.to_string(),
        name,
        failure: outcome.err(),
        script_errors,
        log,
        took: started.elapsed(),
    }
}

// The test `index` of the file on a fresh world. The locals drop in reverse: the VM, then the world, then its storage.
fn run_test(root: &Path, resource: &str, file: &str, source: &str, index: usize, name: &str) -> Result<(), String> {
    let data = DataDir::new()?;
    let world = Rc::new(RefCell::new(World::new(&data.0)?));
    world.borrow_mut().start(root, resource)?;
    let (lua, tests, names) = test_vm(resource, file, source)?;
    // The test is found by its place: a file that registers in another order on this load would run another test.
    if names.get(index).map(String::as_str) != Some(name) {
        return Err(
            "the file registered its tests in another order when loaded again; register them in a fixed order"
                .to_string(),
        );
    }
    let test: Function = tests.get(index + 1).map_err(|e| describe(&e))?;
    let result = test.call::<()>(WorldRef(world.clone())).map_err(|e| describe(&e));
    drop(lua);
    let stopped = world.borrow_mut().shut_down();
    result.and(stopped)
}

/// An error as the test author reads it: the message with the place in the test file it came from, no traceback.
fn describe(e: &mlua::Error) -> String {
    match e {
        mlua::Error::CallbackError { traceback, cause } => {
            let place = traceback
                .lines()
                .map(str::trim)
                .find(|l| l.contains(&format!("/{TESTS_DIR}/")))
                .and_then(|l| l.split(": in ").next());
            let cause = describe(cause);
            match place {
                Some(place) if !cause.starts_with(place) => format!("{place}: {cause}"),
                _ => cause,
            }
        }
        mlua::Error::WithContext { cause, .. } => describe(cause),
        mlua::Error::RuntimeError(message) => message
            .split("\nstack traceback:")
            .next()
            .unwrap_or(message)
            .to_string(),
        other => other.to_string(),
    }
}

// A fresh directory for a test's storage, removed with everything in it when dropped.
struct DataDir(PathBuf);

impl DataDir {
    fn new() -> Result<DataDir, String> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("darqlinemp-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
        Ok(DataDir(dir))
    }
}

impl Drop for DataDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zone_capture_example_passes_its_tests() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join("zone-capture");
        let report = run(&root, "zone_capture", None).expect("the example runs");
        assert!(report.passed(), "{}", report.text());
        assert_eq!(report.cases.len(), 6, "{}", report.text());
    }

    // A resource `broken` with `server.lua` and `tests/broken.lua`, under a fresh root.
    fn broken(server: &str, tests: &str) -> crate::test_support::TempDir {
        let root = crate::test_support::TempDir::new("runner");
        let dir = root.0.join("broken");
        std::fs::create_dir_all(dir.join(TESTS_DIR)).expect("dirs");
        std::fs::write(
            dir.join("resource.toml"),
            "name = \"broken\"\ntype = \"gamemode\"\n[server]\nscripts = [\"server.lua\"]\n",
        )
        .expect("manifest");
        std::fs::write(dir.join("server.lua"), server).expect("script");
        std::fs::write(dir.join(TESTS_DIR).join("broken.lua"), tests).expect("tests");
        root
    }

    #[test]
    fn a_failure_names_its_line_and_a_script_error_fails_the_test() {
        let root = broken(
            r#"dlmp.add_command_handler("boom", function(player)
    local t = nil
    return t.x
end)
dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    player:spawn({ skin = 0 })
end)
"#,
            r#"test("own check", function(w)
    local p = w:join("Alice")
    assert_eq(p:money(), 5)
end)
test("script error", function(w)
    w:join("Alice"):command("boom")
end)
test("bad call", function(w)
    local p = w:join("Alice")
    p:pickup(99)
end)
test("passes", function(w)
    assert(w:join("Alice"):is_spawned())
end)
"#,
        );
        let report = run(&root.0, "broken", None).expect("ran");
        let text = report.text();
        let [own, script, call, passes] = &report.cases[..] else {
            panic!("{text}");
        };
        assert_eq!(
            own.failure.as_deref(),
            Some("broken/tests/broken.lua:3: expected 5, got 0"),
            "{text}"
        );
        assert!(script.failure.is_none(), "{text}");
        assert_eq!(script.script_errors.len(), 1, "{text}");
        assert!(
            script.script_errors[0].contains("[string \"broken/server.lua\"]:3:"),
            "{text}"
        );
        assert_eq!(
            call.failure.as_deref(),
            Some("broken/tests/broken.lua:10: pickup 99 is not shown to Alice"),
            "{text}"
        );
        assert!(passes.passed(), "{text}");
        assert!(!report.passed());
        assert!(text.ends_with("1 passed, 3 failed\n"), "{text}");
        // Filtered by name.
        let only = run(&root.0, "broken", Some("pass")).expect("ran");
        assert_eq!(only.cases.len(), 1);
        assert!(only.passed());
    }

    #[test]
    fn a_resource_that_does_not_start_fails_every_test_and_a_refusal_answers_join() {
        let root = broken("error(\"no start\")\n", "test(\"one\", function(w) end)\n");
        let report = run(&root.0, "broken", None).expect("ran");
        let failure = report.cases[0].failure.as_deref().unwrap_or_default();
        assert!(
            failure.contains("failed to start") && failure.contains("no start"),
            "{failure}"
        );

        let root = broken(
            r#"dlmp.add_event_handler("player_connecting", dlmp.root, function(name)
    if name == "Mallory" then
        return false, "Not you."
    end
end)
"#,
            r#"test("refused", function(w)
    local p, reason = w:try_join("Mallory")
    assert_eq(p, nil)
    assert_eq(reason, "Not you.")
    local ok, err = pcall(w.join, w, "Mallory")
    assert_eq(ok, false)
    assert(tostring(err):find("the connection was refused: Not you.", 1, true), tostring(err))
end)
"#,
        );
        let report = run(&root.0, "broken", None).expect("ran");
        assert!(report.passed(), "{}", report.text());
        assert!(run(&root.0, "missing", None).is_err());
    }

    #[test]
    fn a_test_sets_the_calendar_and_it_runs_on_with_the_virtual_clock() {
        let root = broken(
            r#"dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    player:spawn({ skin = 0 })
end)
dlmp.add_command_handler("time", function(player)
    player:send_message(tostring(dlmp.unix_time()))
    return true
end)
"#,
            r#"test("calendar", function(w)
    local p = w:join("Alice")
    w:set_unix_time(1000000000)
    p:command("/time")
    assert_eq(p:last_message(), "1000000000")
    w:advance(3000)
    p:command("/time")
    assert_eq(p:last_message(), "1000000003")
    assert_eq(pcall(w.set_unix_time, w, -1), false)
    assert_eq(pcall(w.set_unix_time, w, -0.5), false)
    assert_eq(pcall(w.set_unix_time, w, 1.5), false)
    assert_eq(pcall(w.set_unix_time, w, 253402300800), false)
    w:set_unix_time(253402300799)
    p:command("/time")
    assert_eq(p:last_message(), "253402300799")
end)
"#,
        );
        let report = run(&root.0, "broken", None).expect("ran");
        assert!(report.passed(), "{}", report.text());
    }

    #[test]
    fn rcon_is_answered_that_the_kit_runs_no_server_console() {
        let root = broken(
            r#"dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    player:spawn({ skin = 0 })
end)
"#,
            r#"test("rcon", function(w)
    local p = w:join("Alice")
    p:command("/rcon status")
    assert_eq(p:last_message(), "rcon: the developer kit runs no server console")
end)
"#,
        );
        let report = run(&root.0, "broken", None).expect("ran");
        assert!(report.passed(), "{}", report.text());
    }

    #[test]
    fn every_method_of_the_stub_exists_and_a_leave_is_a_quit() {
        let stub = include_str!("../../resources/.types/dlmp_test.lua");
        let methods = |class: &str| -> Vec<String> {
            let prefix = format!("function {class}:");
            stub.lines()
                .filter_map(|l| l.strip_prefix(prefix.as_str()))
                .filter_map(|rest| rest.split('(').next())
                .map(|name| format!("assert({}.{name}, \"{class}:{name}\")\n", class[4..5].to_lowercase()))
                .collect()
        };
        let (world, player) = (methods("TestWorld"), methods("TestPlayer"));
        assert!(world.len() >= 3 && player.len() >= 20, "{world:?} {player:?}");
        let root = broken(
            r#"dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    player:spawn({ skin = 0 })
end)
dlmp.add_event_handler("player_disconnect", dlmp.root, function(player, reason)
    for _, other in ipairs(dlmp.players()) do
        other:send_message("left: " .. reason)
    end
end)
"#,
            &format!(
                "test(\"stub\", function(w)\nlocal p = w:join(\"Alice\")\n{}{}\
                 local q = w:join(\"Bob\")\np:leave()\nassert_eq(p:is_connected(), false)\n\
                 assert_eq(p:disconnect_reason(), \"left\")\nassert_eq(q:last_message(), \"left: quit\")\nend)\n",
                world.concat(),
                player.concat()
            ),
        );
        let report = run(&root.0, "broken", None).expect("ran");
        assert!(report.passed(), "{}", report.text());
    }

    #[test]
    fn print_goes_to_the_log_a_runaway_test_stops_and_a_zero_health_body_dies() {
        let root = broken(
            r#"dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    player:spawn({ skin = 0 })
end)
dlmp.add_event_handler("player_death", dlmp.root, function(player)
    player:set_respawn({ delay_ms = 1000, x = 0, y = 0, z = 3 })
end)
dlmp.add_command_handler("kill", function(player)
    player:set_health(0)
    return true
end)
"#,
            r#"test("prints", function(w)
    print("hello", 1, nil)
    print("\255")
end)
test("runs away", function(w)
    assert_eq(coroutine, nil)
    assert_eq(os, nil)
    assert_eq(io, nil)
    assert_eq(package, nil)
    assert_eq(require, nil)
    assert_eq(load, nil)
    assert_eq(loadfile, nil)
    assert_eq(dofile, nil)
    while true do end
end)
test("nan", function(w)
    assert_near(0 / 0, 100)
end)
test("killed by the server", function(w)
    local p = w:join("Alice")
    p:command("/kill")
    w:advance(200)
    assert_eq(p:is_alive(), false)
    w:advance(1500)
    assert_eq(p:is_alive(), true, "respawned")
end)
"#,
        );
        let report = run(&root.0, "broken", None).expect("ran");
        let text = report.text();
        let [prints, runaway, nan, killed] = &report.cases[..] else {
            panic!("{text}");
        };
        assert!(prints.passed(), "{text}");
        assert!(
            prints
                .log
                .iter()
                .any(|l| l.target == "test" && l.text == "hello\t1\tnil"),
            "{text}"
        );
        assert!(
            runaway.failure.as_deref().is_some_and(|f| f.contains("time limit")),
            "{text}"
        );
        assert!(
            nan.failure.as_deref().is_some_and(|f| f.contains("expected 100")),
            "{text}"
        );
        assert!(killed.passed(), "{text}");

        let twice = broken("", "test(\"a\", function(w) end)\ntest(\"a\", function(w) end)\n");
        let report = run(&twice.0, "broken", None).expect("ran");
        let failure = report.cases[0].failure.as_deref().unwrap_or_default();
        assert!(
            failure.contains("a test named 'a' is registered already"),
            "{}",
            report.text()
        );
    }

    #[test]
    fn a_resource_folder_needs_only_a_folder_name() {
        let root = crate::test_support::TempDir::new("runner-name");
        let dir = root.0.join("MyMode");
        std::fs::create_dir_all(dir.join(TESTS_DIR)).expect("dirs");
        std::fs::write(
            dir.join("resource.toml"),
            "name = \"MyMode\"\ntype = \"gamemode\"\n[server]\nscripts = [\"server.lua\"]\n",
        )
        .expect("manifest");
        std::fs::write(dir.join("server.lua"), "").expect("script");
        std::fs::write(dir.join(TESTS_DIR).join("t.lua"), "test(\"runs\", function(w) end)\n").expect("tests");
        let report = run(&root.0, "MyMode", None).expect("ran");
        assert!(report.passed(), "{}", report.text());
        assert!(run(&root.0, "../MyMode", None).is_err());
    }

    #[test]
    fn a_test_reads_and_acts_on_views_and_answers_offers() {
        let root = crate::test_support::TempDir::new("runner_views");
        let dir = root.0.join("probe");
        std::fs::create_dir_all(dir.join(TESTS_DIR)).expect("dirs");
        std::fs::create_dir_all(dir.join("ui")).expect("ui dir");
        std::fs::write(
            dir.join("resource.toml"),
            "name = \"probe\"\ntype = \"gamemode\"\n[server]\nscripts = [\"server.lua\"]\nexports = [\"last\"]\n\
             [client]\nfiles = [\"ui/index.html\"]\n",
        )
        .expect("manifest");
        std::fs::write(dir.join("ui").join("index.html"), "<!doctype html><title>probe</title>").expect("page");
        std::fs::write(
            dir.join("server.lua"),
            r#"local log, views = {}, {}
function last() return log[#log] end
local function open(player)
    views[player:id()] = dlmp.open_view(player, {
        entry = "ui/index.html",
        actions = { pick = { item = "string", count = { type = "integer", min = 1, max = 3 } } },
    }, {
        on_ready = function(view) view:send("state", { greeting = "hi", items = { "a", "b" } }) end,
        on_action = function(view, name, args, revision)
            log[#log + 1] = name .. ":" .. args.item .. ":" .. args.count
            view:send("state", { greeting = "picked " .. args.item }, revision + 1)
        end,
    })
end
dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    player:spawn({ skin = 0 })
    open(player)
end)
dlmp.add_command_handler("close", function(player) views[player:id()]:close() return true end)
dlmp.add_command_handler("reopen", function(player) open(player) return true end)
dlmp.add_command_handler("offer", function(player)
    dlmp.show_offer(player, { title = "Duel", text = "Duel?", duration_ms = 5000 }, function(_, answer)
        log[#log + 1] = "offer:" .. answer
    end)
    return true
end)
"#,
        )
        .expect("script");
        std::fs::write(
            dir.join(TESTS_DIR).join("probe.lua"),
            r#"test("views", function(w)
    local p = w:join("Alice")
    w:advance(200)
    local view = p:view()
    assert_eq(view.resource, "probe")
    assert_eq(view.entry, "ui/index.html")
    assert_eq(view.topics.state.greeting, "hi")
    assert_eq(view.topics.state.items[2], "b")
    p:view_action("pick", { item = "b", count = 2 })
    w:advance(200)
    assert_eq(w:call("probe", "last"), "pick:b:2")
    assert_eq(p:view().topics.state.greeting, "picked b")
    assert_eq(p:view().revision, 1)
    p:view_action("pick", { item = "a", count = 3 })
    w:advance(200)
    assert_eq(w:call("probe", "last"), "pick:a:3", "an action carries the latest revision")
    assert_eq(p:view().revision, 2)
    p:view_action("pick", { item = "c", count = 9 })
    w:advance(200)
    assert_eq(w:call("probe", "last"), "pick:a:3", "an action outside its schema does not arrive")
    assert(not pcall(p.view_action, p, "pick", { item = string.rep("x", 256), count = 1 }), "a long string raises")
    assert(not pcall(p.view_action, p, "Pick", {}), "a name outside the wire's alphabet raises")
    p:command("/reopen")
    w:advance(200)
    assert_eq(p:view().revision, 0, "a view replaced while open starts over")
    assert_eq(p:view().topics.state.greeting, "hi", "the new view's page loads and gets its own snapshots")
    p:command("/close")
    w:advance(200)
    assert_eq(p:view(), nil)
    assert(not pcall(p.view_action, p, "pick", { item = "a", count = 1 }), "no view takes no action")
    p:command("/reopen")
    w:advance(200)
    assert_eq(p:view().topics.state.greeting, "hi", "a new view starts from its own snapshots")
    p:leave()
    assert_eq(p:view(), nil, "a player who left has no view")
end)
test("offers", function(w)
    local p = w:join("Alice")
    assert_eq(p:offer(), nil)
    p:command("/offer")
    w:advance(200)
    local offer = p:offer()
    assert_eq(offer.title, "Duel")
    assert_eq(offer.text, "Duel?")
    assert_eq(offer.accept, "Accept")
    p:answer_offer(true)
    w:advance(200)
    assert_eq(w:call("probe", "last"), "offer:accept")
    assert_eq(p:offer(), nil)
    assert(not pcall(p.answer_offer, p, false), "no offer takes no answer")
    -- Shown mid-slice, the card reaches its own end before the server's next deadline check.
    w:advance(50)
    p:command("/offer")
    w:advance(5000)
    assert_eq(p:offer(), nil, "the card leaves at its own end")
    assert(not pcall(p.answer_offer, p, true), "a card past its end takes no answer")
    assert_eq(w:call("probe", "last"), "offer:accept", "the server has not timed the offer out yet")
    w:advance(100)
    assert_eq(w:call("probe", "last"), "offer:timeout")
    assert_eq(p:offer(), nil, "the card leaves when its time is up")
    p:command("/offer")
    w:advance(200)
    p:leave()
    assert_eq(p:offer(), nil, "a player who left has no card")
end)
"#,
        )
        .expect("tests");
        let report = run(&root.0, "probe", None).expect("ran");
        assert!(report.passed(), "{}", report.text());
        assert_eq!(report.cases.len(), 2, "{}", report.text());
    }
}
