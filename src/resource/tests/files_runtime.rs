//! `dlmp.read_file` through a real start from a folder: what it reads, the paths it refuses, links out of the folder,
//! the size limit and missing files (ADR 0131).

use std::path::{Path, PathBuf};

use super::super::files::MAX_READ_LEN;
use super::super::{ResourceHost, ResourceId};
use super::require_runtime::make_dir_symlink;
use crate::test_support::TempDir;

/// A resource folder `reader` under `root` with `server.lua` and `files`; nested paths make their folders.
fn resource(root: &Path, script: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let dir = root.join("reader");
    std::fs::create_dir_all(&dir).expect("resource dir");
    std::fs::write(
        dir.join("resource.toml"),
        "name = \"reader\"\ntype = \"gamemode\"\n\n[server]\nscripts = [\"server.lua\"]\n",
    )
    .expect("manifest");
    std::fs::write(dir.join("server.lua"), script).expect("script");
    for (path, bytes) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("data dir");
        std::fs::write(path, bytes).expect("data file");
    }
    dir
}

fn start(dir: &Path) -> (ResourceHost, ResourceId) {
    let mut host = ResourceHost::new();
    let id = host.start_resource_from_dir(dir).expect("start");
    (host, id)
}

/// `dlmp.read_file(path)` as `(text, err)`.
fn read(host: &ResourceHost, id: ResourceId, path: &str) -> (Option<mlua::BString>, Option<String>) {
    let vm = host.vm_of(id).expect("vm");
    vm.globals().set("PATH", path).expect("path");
    vm.load("return dlmp.read_file(PATH)").eval().expect("read_file")
}

fn refusal(host: &ResourceHost, id: ResourceId, path: &str) -> String {
    let (text, err) = read(host, id, path);
    assert!(text.is_none(), "{path}: refused");
    err.unwrap_or_else(|| panic!("{path}: an error message"))
}

#[test]
fn a_data_file_reads_at_load_time_and_decodes_as_json() {
    let root = TempDir::new("read_file_json");
    let script = r#"
        local text = assert(dlmp.read_file("data/spawns.json"))
        local spawns = assert(dlmp.json.decode(text))
        SPAWN_COUNT = #spawns
        FIRST_X = spawns[1].x
        FIRST_NAME = spawns[1].name
    "#;
    let spawns = br#"[{ "name": "Ganton", "x": 2495.5, "y": -1687.4, "z": 13.5 }, { "name": "Docks", "x": 2770.1, "y": -2440.0, "z": 13.6 }]"#;
    let dir = resource(&root.0, script, &[("data/spawns.json", spawns)]);
    let (host, id) = start(&dir);
    let vm = host.vm_of(id).expect("vm");
    assert_eq!(vm.globals().get::<i64>("SPAWN_COUNT").expect("count"), 2);
    assert_eq!(vm.globals().get::<f64>("FIRST_X").expect("x"), 2495.5);
    assert_eq!(vm.globals().get::<String>("FIRST_NAME").expect("name"), "Ganton");
}

#[test]
fn a_file_reads_whole_as_bytes_at_any_depth() {
    let root = TempDir::new("read_file_bytes");
    let bytes: &[u8] = b"line one\r\n\0\xff\xfe word\n";
    let dir = resource(
        &root.0,
        "",
        &[
            ("words.txt", b"alpha\nbeta\n"),
            ("data/deep/er/blob.bin", bytes),
            ("data/empty.txt", b""),
            ("data/v1.2-final_list.txt", b"ok"),
        ],
    );
    let (host, id) = start(&dir);
    assert_eq!(read(&host, id, "words.txt").0.expect("text"), "alpha\nbeta\n");
    assert_eq!(read(&host, id, "data/deep/er/blob.bin").0.expect("bytes"), bytes);
    assert_eq!(read(&host, id, "data/empty.txt").0.expect("empty"), "");
    assert_eq!(
        read(&host, id, "data/v1.2-final_list.txt").0.expect("dots and dashes"),
        "ok"
    );
    // The resource's own files are its data as well.
    assert!(
        read(&host, id, "resource.toml")
            .0
            .expect("manifest")
            .starts_with(b"name = \"reader\"")
    );
}

#[test]
fn a_path_out_of_the_folder_or_of_another_shape_is_refused() {
    let root = TempDir::new("read_file_paths");
    std::fs::create_dir_all(&root.0).expect("root");
    std::fs::write(root.0.join("secret.txt"), "THE-SECRET-CONTENT").expect("secret");
    let dir = resource(&root.0, "", &[("data/a.txt", b"a")]);
    let (host, id) = start(&dir);
    let absolute = root.0.join("secret.txt").to_string_lossy().replace('\\', "/");
    for path in [
        "../secret.txt",
        "data/../../secret.txt",
        "data/../data/a.txt",
        "./data/a.txt",
        "/etc/passwd",
        absolute.as_str(),
        "C:/Windows/win.ini",
        "data\\a.txt",
        "data//a.txt",
        "data/a.txt/",
        "",
        "data/a.txt:stream",
        "data/a b.txt",
        "данные/a.txt",
    ] {
        let err = refusal(&host, id, path);
        assert!(err.starts_with(&format!("invalid path '{path}': ")), "{path}: {err}");
        assert!(!err.contains("THE-SECRET-CONTENT"), "{path}: {err}");
    }
}

#[test]
fn a_file_behind_a_link_out_of_the_folder_stays_unread() {
    let root = TempDir::new("read_file_escape");
    let outside = root.0.join("outside");
    std::fs::create_dir_all(&outside).expect("outside dir");
    std::fs::write(outside.join("secret.txt"), "THE-SECRET-CONTENT").expect("secret");
    let dir = resource(&root.0, "", &[("real/inner.txt", b"inner")]);
    if !make_dir_symlink(&outside, &dir.join("escape")) || !make_dir_symlink(&dir.join("real"), &dir.join("linked")) {
        eprintln!("skipping a_file_behind_a_link_out_of_the_folder_stays_unread: cannot create links here");
        return;
    }
    let (host, id) = start(&dir);
    let err = refusal(&host, id, "escape/secret.txt");
    assert_eq!(
        err,
        "cannot read 'escape/secret.txt': it resolves outside the resource folder"
    );
    // A link to another place in the folder works.
    assert_eq!(read(&host, id, "linked/inner.txt").0.expect("inner"), "inner");
}

#[test]
fn a_file_up_to_the_limit_reads_and_one_byte_more_is_refused() {
    let root = TempDir::new("read_file_limit");
    let at = vec![b'x'; MAX_READ_LEN];
    let over = vec![b'x'; MAX_READ_LEN + 1];
    let dir = resource(&root.0, "", &[("data/at.txt", &at), ("data/over.txt", &over)]);
    let (host, id) = start(&dir);
    assert_eq!(
        read(&host, id, "data/at.txt").0.expect("at the limit").len(),
        MAX_READ_LEN
    );
    assert_eq!(
        refusal(&host, id, "data/over.txt"),
        "cannot read 'data/over.txt': it is over 4 MiB"
    );
}

#[test]
fn a_missing_file_or_a_folder_is_nil_and_an_error() {
    let root = TempDir::new("read_file_missing");
    let dir = resource(&root.0, "", &[("data/a.txt", b"a")]);
    let (host, id) = start(&dir);
    assert_eq!(refusal(&host, id, "data/missing.json"), "no file 'data/missing.json'");
    assert_eq!(refusal(&host, id, "nowhere/a.txt"), "no file 'nowhere/a.txt'");
    assert_eq!(
        refusal(&host, id, "data"),
        "cannot read 'data': it is not a regular file"
    );
}

#[test]
fn a_path_that_is_not_a_string_raises() {
    let root = TempDir::new("read_file_type");
    let dir = resource(&root.0, "", &[]);
    let (host, id) = start(&dir);
    let vm = host.vm_of(id).expect("vm");
    for code in ["dlmp.read_file(1)", "dlmp.read_file()", "dlmp.read_file({})"] {
        let err = vm.load(code).exec().expect_err(code).to_string();
        assert!(err.contains("dlmp.read_file: path must be a string"), "{code}: {err}");
    }
}
