//! Resource settings through a real start from a folder: the declarations of `resource.toml`, the operator's values in
//! `server.toml`, `dlmp.setting` and what a reload reads again (ADR 0130).

use std::path::{Path, PathBuf};

use super::super::{ResourceError, ResourceHost, ResourceId};
use crate::test_support::TempDir;

const MANIFEST: &str = r#"name = "match"
type = "gamemode"

[server]
scripts = ["server.lua"]

[settings.distance]
type = "number"
default = 40
min = 1
max = 50
description = "How far a line carries, in meters."

[settings.rounds]
type = "integer"
default = 3
min = 1
description = "Rounds of a match."

[settings.greeting]
type = "string"
default = "Welcome"
description = "What a joining player reads."

[settings.hardcore]
type = "boolean"
default = false
description = "No health regeneration."
"#;

// Read at load time, as a resource reads its settings to set its constants.
const SCRIPT: &str = r#"
DISTANCE = dlmp.setting("distance")
ROUNDS = dlmp.setting("rounds")
GREETING = dlmp.setting("greeting")
HARDCORE = dlmp.setting("hardcore")
"#;

/// A server folder: `resources/match` with the manifest and the script, and the path `server.toml` would have.
struct Server {
    _root: TempDir,
    resource: PathBuf,
    config: PathBuf,
}

fn server(tag: &str, manifest: &str) -> Server {
    let root = TempDir::new(tag);
    let resource = root.0.join("resources").join("match");
    std::fs::create_dir_all(&resource).expect("resource dir");
    std::fs::write(resource.join("resource.toml"), manifest).expect("manifest");
    std::fs::write(resource.join("server.lua"), SCRIPT).expect("script");
    let config = root.0.join("server.toml");
    Server {
        _root: root,
        resource,
        config,
    }
}

fn host_reading(config: &Path) -> ResourceHost {
    let mut host = ResourceHost::new();
    host.set_settings_file(config.to_path_buf());
    host
}

fn eval<T: mlua::FromLua>(host: &ResourceHost, id: ResourceId, code: &str) -> T {
    host.vm_of(id).expect("vm").load(code).eval::<T>().expect("eval")
}

fn settings_error(result: Result<ResourceId, ResourceError>) -> String {
    match result {
        Err(ResourceError::Settings(e)) => e,
        other => panic!("expected a settings error, got {other:?}"),
    }
}

#[test]
fn without_values_of_the_operator_every_setting_reads_its_default_with_its_type() {
    let s = server("settings-defaults", MANIFEST);
    // No server.toml at all, then one without a table for the resource.
    for config in [None, Some("[resources]\nstartup = []\n")] {
        if let Some(text) = config {
            std::fs::write(&s.config, text).expect("config");
        }
        let mut host = host_reading(&s.config);
        let id = host.start_resource_from_dir(&s.resource).expect("starts");
        assert_eq!(eval::<f64>(&host, id, "return DISTANCE"), 40.0);
        assert_eq!(eval::<String>(&host, id, "return math.type(DISTANCE)"), "float");
        assert_eq!(eval::<String>(&host, id, "return math.type(ROUNDS)"), "integer");
        assert_eq!(eval::<i64>(&host, id, "return ROUNDS"), 3);
        assert_eq!(eval::<String>(&host, id, "return GREETING"), "Welcome");
        assert!(!eval::<bool>(&host, id, "return HARDCORE"));
    }
    // The developer kit's worlds and the tests have no server config: the defaults.
    let mut host = ResourceHost::new();
    let id = host.start_resource_from_dir(&s.resource).expect("starts");
    assert_eq!(eval::<i64>(&host, id, "return ROUNDS"), 3);
}

#[test]
fn the_operator_s_values_in_server_toml_override_the_defaults() {
    let s = server("settings-override", MANIFEST);
    std::fs::write(
        &s.config,
        "[resources.settings.match]\ndistance = 12.5\nrounds = 7\ngreeting = \"Hi\"\nhardcore = true\n\
         [resources.settings.other]\nanything = 1\n",
    )
    .expect("config");
    let mut host = host_reading(&s.config);
    let id = host.start_resource_from_dir(&s.resource).expect("starts");
    assert_eq!(eval::<f64>(&host, id, "return DISTANCE"), 12.5);
    assert_eq!(eval::<i64>(&host, id, "return ROUNDS"), 7);
    assert_eq!(eval::<String>(&host, id, "return GREETING"), "Hi");
    assert!(eval::<bool>(&host, id, "return HARDCORE"));
}

#[test]
fn a_wrong_type_a_value_out_of_range_or_an_unknown_key_refuses_the_start() {
    let s = server("settings-refused", MANIFEST);
    for (values, expected) in [
        (
            "rounds = \"three\"",
            "[resources.settings.match] rounds: must be an integer, not a string",
        ),
        (
            "distance = 80",
            "[resources.settings.match] distance: must be 1..50, got 80",
        ),
        (
            "rounds = 0",
            "[resources.settings.match] rounds: must be at least 1, got 0",
        ),
        (
            "distnace = 30",
            "[resources.settings.match] 'distnace' is not a setting of the resource; it declares distance, greeting, \
             hardcore, rounds",
        ),
    ] {
        std::fs::write(&s.config, format!("[resources.settings.match]\n{values}\n")).expect("config");
        let mut host = host_reading(&s.config);
        let e = settings_error(host.start_resource_from_dir(&s.resource));
        assert_eq!(e, expected);
        assert!(host.resource_id("match").is_none(), "nothing of the resource runs");
    }
    // A resource that declares no settings refuses values too.
    let bare = server(
        "settings-none",
        "name = \"match\"\ntype = \"gamemode\"\n[server]\nscripts = [\"server.lua\"]\n",
    );
    std::fs::write(bare.resource.join("server.lua"), "").expect("script");
    std::fs::write(&bare.config, "[resources.settings.match]\nrounds = 2\n").expect("config");
    let e = settings_error(host_reading(&bare.config).start_resource_from_dir(&bare.resource));
    assert!(
        e.ends_with("'rounds' is not a setting of the resource; it declares none"),
        "{e}"
    );
    // A config that does not parse names the file and the place.
    std::fs::write(&s.config, "[resources.settings.match\n").expect("config");
    let e = settings_error(host_reading(&s.config).start_resource_from_dir(&s.resource));
    assert!(e.contains("server.toml: line 1"), "{e}");
}

#[test]
fn a_bad_declaration_refuses_the_start_as_a_manifest_error() {
    let s = server(
        "settings-declaration",
        &MANIFEST.replace("default = 40\n", "default = 60\n"),
    );
    match ResourceHost::new().start_resource_from_dir(&s.resource) {
        Err(ResourceError::Manifest(e)) => assert_eq!(e, "setting 'distance': default must be 1..50, got 60"),
        other => panic!("expected a manifest error, got {other:?}"),
    }
}

#[test]
fn a_name_the_resource_does_not_declare_raises_an_error() {
    let s = server("settings-undeclared", MANIFEST);
    let mut host = host_reading(&s.config);
    let id = host.start_resource_from_dir(&s.resource).expect("starts");
    let e = host
        .vm_of(id)
        .expect("vm")
        .load("return dlmp.setting('speed')")
        .eval::<mlua::Value>()
        .expect_err("undeclared");
    assert!(
        e.to_string().contains("resource 'match' declares no setting 'speed'"),
        "{e}"
    );
}

#[test]
fn a_reload_reads_the_values_again_and_a_bad_one_keeps_the_running_resource() {
    let s = server("settings-reload", MANIFEST);
    std::fs::write(&s.config, "[resources.settings.match]\nrounds = 5\n").expect("config");
    let mut host = host_reading(&s.config);
    let id = host.start_resource_from_dir(&s.resource).expect("starts");
    assert_eq!(eval::<i64>(&host, id, "return ROUNDS"), 5);

    std::fs::write(&s.config, "[resources.settings.match]\nrounds = 9\n").expect("config");
    let id = host.reload_resource(id).expect("reloads");
    assert_eq!(
        eval::<i64>(&host, id, "return ROUNDS"),
        9,
        "the reload reads server.toml again"
    );

    std::fs::write(&s.config, "[resources.settings.match]\nrounds = -1\n").expect("config");
    let e = settings_error(host.reload_resource(id));
    assert!(e.contains("rounds: must be at least 1, got -1"), "{e}");
    assert_eq!(host.resource_id("match"), Some(id), "the run before the reload goes on");
    assert_eq!(eval::<i64>(&host, id, "return ROUNDS"), 9);
}
