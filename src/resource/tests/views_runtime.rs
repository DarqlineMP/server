use std::cell::RefCell;
use std::rc::Rc;

use super::super::{ResourceHost, ResourceId};
use crate::event::{ViewActionEvent, ViewClosed, ViewReady};
use crate::protocol::{MAX_CLIENT_FILES, Outbound};
use crate::sdk::{PlayerId, ViewCloseReason, ViewValue};
use crate::session::Send;
use crate::test_support::{Harness, addr, connect};

const UI: &str = r#"
    function open(input)
        local view, err = dlmp.open_view(dlmp.get_player(0), {
            entry = "index.html",
            input = input,
            actions = {
                move = { id = "integer", x = { type = "number", min = -10, max = 10 }, label = { type = "string", max_len = 8, optional = true } },
                save = {},
            },
        }, {
            on_ready = function(v) probe("ready " .. v:id()) end,
            on_action = function(v, name, args, revision)
                probe(name .. " " .. tostring(args.id) .. " " .. math.type(args.id or 0) .. " " .. tostring(args.x)
                    .. " " .. tostring(args.label) .. " r" .. revision .. " same " .. tostring(v == current))
            end,
            on_close = function(v, reason) probe("closed " .. v:id() .. " " .. reason) end,
        })
        current = view
        return view and view:id() or err
    end
    function send(topic, data, revision)
        local ok, err = current:send(topic, data, revision)
        return ok and "ok" or err
    end
    function bad(spec)
        local ok, err = pcall(dlmp.open_view, dlmp.get_player(0), spec)
        return tostring(ok) .. " " .. tostring(err)
    end
"#;

fn start(h: &mut Harness) -> (ResourceId, Rc<RefCell<Vec<String>>>, Vec<Send>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let probe_log = log.clone();
    let (id, sends) = h.run_in_dispatch(|h| {
        h.start_resource_with_files(
            "ui",
            vec![("server.lua".into(), UI.into())],
            vec![
                ("index.html".into(), b"<html></html>".to_vec()),
                ("app.js".into(), b"1".to_vec()),
            ],
            |lua| {
                let l = probe_log.clone();
                lua.globals()
                    .set(
                        "probe",
                        lua.create_function(move |_, s: String| {
                            l.borrow_mut().push(s);
                            Ok(())
                        })
                        .expect("probe"),
                    )
                    .expect("set probe");
            },
        )
        .expect("starts")
    });
    (id, log, sends)
}

fn eval(h: &mut Harness, id: ResourceId, code: &str) -> (String, Vec<Send>) {
    h.run_in_dispatch(|h| h.vm_of(id).expect("vm").load(code).eval::<String>().expect("eval"))
}

#[test]
fn a_view_calls_back_its_opener_and_goes_with_the_stop() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (id, log, sends) = start(&mut h);
    assert!(sends.iter().any(|s| matches!(s.packet, Outbound::ResourceFiles { .. })));
    assert_eq!(h.host.client_store().read().unwrap()["ui"].files.len(), 2);

    let (view, sends) = eval(&mut h, id, r#"return tostring(open("regions"))"#);
    assert!(
        sends.iter().any(|s| matches!(s.packet, Outbound::ViewOpen { .. })),
        "{view}"
    );
    let view = crate::sdk::ViewId(view.parse().expect("an id"));

    let dispatch = |h: &mut Harness, f: &dyn Fn(&ResourceHost)| {
        h.run_in_dispatch(|h| f(h));
    };
    dispatch(&mut h, &|h| {
        h.dispatch_view_ready(&ViewReady {
            player: PlayerId(0),
            view,
        })
    });
    dispatch(&mut h, &|h| {
        h.dispatch_view_action(&ViewActionEvent {
            player: PlayerId(0),
            view,
            action: "move".into(),
            args: vec![
                ("id".into(), ViewValue::Number(3.0)),
                ("x".into(), ViewValue::Number(1.5)),
            ],
            revision: 2,
        })
    });
    assert_eq!(
        *log.borrow(),
        vec![
            format!("ready {}", view.0),
            "move 3 integer 1.5 nil r2 same true".to_string()
        ]
    );

    let (out, sends) = eval(
        &mut h,
        id,
        r#"return send("doc", { name = "a<b", list = { 1, 2.5, true }, empty = {}, nested = { k = "v" } }, 3)"#,
    );
    assert_eq!(out, "ok");
    let json: Vec<u8> = sends
        .iter()
        .filter_map(|s| match s.packet {
            Outbound::ViewData {
                ref data,
                len,
                revision: 3,
                ..
            } => Some(data[..usize::from(len)].to_vec()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(
        String::from_utf8(json).unwrap(),
        // `<` goes out as a unicode escape.
        format!(
            r#"{{"empty":[],"list":[1,2.5,true],"name":"a{}u003cb","nested":{{"k":"v"}}}}"#,
            '\\'
        )
    );
    let (out, _) = eval(&mut h, id, r#"return send("doc", {}, 2)"#);
    assert!(out.contains("below"), "{out}");
    for (data, why) in [
        ("{ f = function() end }", "plain data"),
        ("{ 0/0 }", "NaN"),
        ("{ [1] = 1, a = 2 }", "mixes"),
        ("{ [2] = 1 }", "holes"),
    ] {
        let code = format!("local ok, err = pcall(send, 'doc', {data}) return tostring(err)");
        let (out, _) = eval(&mut h, id, &code);
        assert!(out.contains(why), "{data}: {out}");
    }

    // Another open replaces it: the old one hears `replaced`.
    let (second, _) = eval(&mut h, id, r#"return tostring(open("full"))"#);
    dispatch(&mut h, &|h| {
        h.dispatch_view_closed(&ViewClosed {
            player: PlayerId(0),
            view,
            reason: ViewCloseReason::Replaced,
        })
    });
    assert_eq!(log.borrow().last().unwrap(), &format!("closed {} replaced", view.0));
    assert_eq!(h.host.registries.borrow().views.len(), 1);

    let (_, sends) = h.run_in_dispatch(|h| h.stop_resource(id));
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ViewClose { view_id, .. } if view_id.to_string() == second))
    );
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ResourceRemove { .. }))
    );
    assert!(h.host.client_store().read().unwrap().is_empty());
    assert!(h.host.registries.borrow().views.is_empty());
}

#[test]
fn a_view_spec_outside_its_rules_is_an_argument_error() {
    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let (id, _, _) = start(&mut h);
    for (spec, why) in [
        (r#"{ entry = "app.js" }"#, ".html"),
        (r#"{ entry = "../x.html" }"#, ".html"),
        (r#"{ entry = "index.html", input = "mouse" }"#, "input"),
        (r#"{ entry = "index.html", actions = { Bad = {} } }"#, "action name"),
        (
            r#"{ entry = "index.html", actions = { a = { f = "float" } } }"#,
            "unknown type",
        ),
        (
            r#"{ entry = "index.html", actions = { a = { f = { type = "number", min = 5, max = 1 } } } }"#,
            "bounds",
        ),
        (
            r#"{ entry = "index.html", actions = { a = { f = { type = "string", max_len = 300 } } } }"#,
            "at most",
        ),
    ] {
        let (out, _) = eval(&mut h, id, &format!("return bad({spec})"));
        assert!(out.starts_with("false") && out.contains(why), "{spec}: {out}");
    }
    let (out, _) = eval(
        &mut h,
        id,
        r#"local v, err = dlmp.open_view(dlmp.get_player(0), { entry = "other.html" }) return tostring(err)"#,
    );
    assert!(out.contains("not one of the resource's client files"), "{out}");
}

#[test]
fn a_reload_announces_a_new_generation() {
    let dir = std::env::temp_dir().join(format!("dlmp_views_{}", std::process::id()));
    let res = dir.join("ui");
    std::fs::create_dir_all(res.join("js")).unwrap();
    std::fs::write(
        res.join("resource.toml"),
        "name = \"ui\"\ntype = \"gamemode\"\n[server]\nscripts = [\"server.lua\"]\n[client]\nfiles = [\"index.html\", \"js/app.js\"]\n",
    )
    .unwrap();
    std::fs::write(res.join("server.lua"), "").unwrap();
    std::fs::write(res.join("index.html"), "<html></html>").unwrap();
    std::fs::write(res.join("js/app.js"), "1").unwrap();

    let mut h = Harness::new();
    connect(&mut h.session, addr(1));
    let generation = |sends: &[Send]| {
        sends.iter().find_map(|s| match s.packet {
            Outbound::ResourceFiles { generation, .. } => Some(generation),
            _ => None,
        })
    };
    let (id, sends) = h.run_in_dispatch(|h| h.start_resource_from_dir(&res));
    let first = generation(&sends).expect("announced");
    let (_, sends) = h.run_in_dispatch(|h| h.reload_resource(id.expect("started")));
    assert!(
        sends
            .iter()
            .any(|s| matches!(s.packet, Outbound::ResourceRemove { .. }))
    );
    assert_eq!(generation(&sends), Some(first + 1));

    // A file outside the resource or of a type it may not ship refuses the start.
    for files in ["\"../x.html\"", "\"run.exe\"", "\"index.html\", \"index.html\""] {
        std::fs::write(
            res.join("resource.toml"),
            format!("name = \"ui\"\ntype = \"gamemode\"\n[server]\nscripts = [\"server.lua\"]\n[client]\nfiles = [{files}]\n"),
        )
        .unwrap();
        let other = ResourceHost::new().start_resource_from_dir(&res);
        assert!(
            matches!(other, Err(crate::resource::ResourceError::Manifest(_))),
            "{files}: {other:?}"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A resource `ui` in a fresh folder, with `[client].files` as given and `files` (path, size) written under it.
fn client_folder_resource(tag: &str, entries: &str, files: &[(&str, usize)]) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("dlmp_client_folder_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let res = root.join("ui");
    std::fs::create_dir_all(&res).unwrap();
    std::fs::write(
        res.join("resource.toml"),
        format!(
            "name = \"ui\"\ntype = \"gamemode\"\n[server]\nscripts = [\"server.lua\"]\n[client]\nfiles = [{entries}]\n"
        ),
    )
    .unwrap();
    std::fs::write(res.join("server.lua"), "").unwrap();
    for (path, size) in files {
        let path = res.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Set, not written: the limits are checked by size before any file is read.
        std::fs::File::create(path).unwrap().set_len(*size as u64).unwrap();
    }
    res
}

/// The start error of the resource in `res`; its fixture folder is removed.
fn start_error(res: &std::path::Path) -> String {
    let mut host = ResourceHost::new();
    let error = host.start_resource_from_dir(res).expect_err("refused").to_string();
    assert!(host.client_store().read().unwrap().is_empty(), "nothing is served");
    std::fs::remove_dir_all(res.parent().unwrap()).ok();
    error
}

#[test]
fn a_client_folder_stands_for_every_file_under_it() {
    let res = client_folder_resource(
        "expand",
        "\"ui/\", \"logo.png\"",
        &[
            ("ui/index.html", 1),
            ("ui/assets/app.js", 2),
            ("ui/assets/fonts/a.woff2", 3),
            ("ui/app.css", 4),
            ("ui/models/ship.glb", 7),
            ("ui/music/theme.mp3", 5 * 1024 * 1024),
            ("ui/music/rain.flac", 8),
            ("logo.png", 5),
            ("notes.txt", 6),
        ],
    );
    let mut h = Harness::new();
    let (started, _sends) = h.run_in_dispatch(|host| host.start_resource_from_dir(&res));
    started.expect("started");
    let store = h.host.client_store();
    let store = store.read().unwrap();
    let paths: Vec<&str> = store["ui"].files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "ui/app.css",
            "ui/assets/app.js",
            "ui/assets/fonts/a.woff2",
            "ui/index.html",
            "ui/models/ship.glb",
            "ui/music/rain.flac",
            "ui/music/theme.mp3",
            "logo.png"
        ]
    );
}

#[test]
fn a_client_folder_is_held_to_the_rules_of_listed_files() {
    // Tag, `[client].files`, files as (path, size), and what the error says.
    type Case = (&'static str, &'static str, Vec<(String, usize)>, &'static str);
    let cases: [Case; 9] = [
        (
            "extension",
            "\"ui/\"",
            vec![("ui/index.html".into(), 1), ("ui/app.js.map".into(), 1)],
            "'ui/app.js.map' must be",
        ),
        (
            "uppercase",
            "\"ui/\"",
            vec![("ui/index.html".into(), 1), ("ui/assets/App.js".into(), 1)],
            "'ui/assets/App.js' must be",
        ),
        (
            "count",
            "\"ui/\"",
            (0..=MAX_CLIENT_FILES).map(|i| (format!("ui/f{i:04}.js"), 1)).collect(),
            "'ui/f4096.js' is one too many",
        ),
        (
            "file_size",
            "\"ui/\"",
            vec![("ui/big.js".into(), 4 * 1024 * 1024 + 1)],
            "'ui/big.js' is over",
        ),
        (
            "audio_size",
            "\"ui/\"",
            vec![("ui/theme.mp3".into(), 16 * 1024 * 1024 + 1)],
            "'ui/theme.mp3' is over",
        ),
        (
            "ogg",
            "\"ui/\"",
            vec![("ui/theme.ogg".into(), 1)],
            "'ui/theme.ogg' must be",
        ),
        (
            "total_size",
            "\"ui/\"",
            (0..65).map(|i| (format!("ui/f{i:02}.js"), 4 * 1024 * 1024)).collect(),
            "'ui/f64.js' takes the client files over",
        ),
        (
            "no_extension",
            "\"ui/\", \"index.html\"",
            vec![("index.html".into(), 1), ("ui/empty/.keep/x".into(), 0)],
            "'ui/empty/.keep/x' must be",
        ),
        (
            "twice",
            "\"ui/\", \"ui/index.html\"",
            vec![("ui/index.html".into(), 1)],
            "'ui/index.html' is listed more than once",
        ),
    ];
    for (tag, entries, files, expected) in cases {
        let files: Vec<(&str, usize)> = files.iter().map(|(path, size)| (path.as_str(), *size)).collect();
        let error = start_error(&client_folder_resource(tag, entries, &files));
        assert!(error.contains(expected), "{tag}: {error}");
    }

    let res = client_folder_resource("no_files", "\"ui/\", \"index.html\"", &[("index.html", 1)]);
    std::fs::create_dir_all(res.join("ui/sub")).unwrap();
    assert!(start_error(&res).contains("client folder 'ui/' has no files"));

    for entries in ["\"/\"", "\"ui//\"", "\"../ui/\"", "\"./\"", "\"Ui/\""] {
        let error = start_error(&client_folder_resource("form", entries, &[("ui/index.html", 1)]));
        assert!(error.contains("client folder"), "{entries}: {error}");
    }
}

#[test]
fn a_link_in_a_client_folder_does_not_leave_the_resource() {
    let res = client_folder_resource("link", "\"ui/\"", &[("ui/index.html", 1)]);
    let outside = res.parent().unwrap().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.html"), "THE-SECRET-CONTENT").unwrap();
    if !super::require_runtime::make_dir_symlink(&outside, &res.join("ui").join("escape")) {
        eprintln!("skipping a_link_in_a_client_folder_does_not_leave_the_resource: cannot create links here");
        return;
    }
    let error = start_error(&res);
    assert!(error.contains("client folder 'ui/escape/'"), "{error}");
    assert!(error.contains("outside the resource folder"), "{error}");

    // A folder that links to one above it ends at the path length, not in a loop.
    let res = client_folder_resource("loop", "\"ui/\"", &[("ui/index.html", 1)]);
    assert!(super::require_runtime::make_dir_symlink(
        &res.join("ui"),
        &res.join("ui").join("again")
    ));
    let error = start_error(&res);
    assert!(error.contains("nested past the path limit"), "{error}");
    std::fs::remove_dir_all(res.parent().unwrap()).ok();
}
