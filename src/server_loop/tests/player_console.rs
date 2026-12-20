//! The console from the game (ADR 0132): `/rcon <line>` runs through the console's router in the player's name, within
//! the player's rights, answers that player alone and leaves an audit line.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tracing_subscriber::layer::SubscriberExt;

use super::super::ServerLoop;
use super::server_with;
use crate::event_dispatch;
use crate::protocol::{CHAT_LEN, Inbound};
use crate::roles::{RoleBook, RoleDef, RoleSet, RoleStore};
use crate::roster::{skin_for, variant_for};
use crate::sdk::{Issuer, PlayerId, RoleChange, RoleTarget};
use crate::test_support::{TempDir, hello_of, name_field};

const AUTH: &str = "auth";

// The name before its trailing digits is the account key; a name that starts with "guest" joins without one.
const AUTH_SCRIPT: &str = r#"
    dlmp.add_event_handler("player_auth", dlmp.root, function(pending)
        local name = pending:name()
        if name:sub(1, 5) == "guest" then
            assert(pending:accept())
        else
            assert(pending:accept((name:gsub("%d+$", ""))))
        end
    end)
"#;

// `who` prints the issuer it sees, `long` an answer of 40 lines, `refusals` what taking the player command `rcon` gave.
const TOOLS_SCRIPT: &str = r#"
    REFUSED = { dlmp.add_command_handler("rcon", function() return true end) }
    REFUSED_UPPER = { dlmp.add_command_handler("RCON", function() return true end) }
    dlmp.add_console_command("who", function()
        local issuer = dlmp.issuer()
        local player = issuer:player()
        print("who " .. issuer:kind() .. " " .. issuer:name() .. " " .. tostring(player and player:id()) .. " "
            .. tostring(issuer:account()))
    end, { right = "who" })
    dlmp.add_console_command("refusals", function()
        print(tostring(REFUSED[1]) .. " " .. tostring(REFUSED[2]) .. " | " .. tostring(REFUSED_UPPER[1]) .. " "
            .. tostring(REFUSED_UPPER[2]))
    end)
    dlmp.add_console_command("long", function()
        for i = 1, 40 do
            print("line " .. i)
        end
    end, { right = "long" })
"#;

fn def(name: &str, rank: Option<i64>, rights: &[&str], includes: &[&str], grants: &[&str]) -> RoleDef {
    let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
    RoleDef {
        name: name.into(),
        rank,
        rights: list(rights),
        includes: list(includes),
        grants: list(grants),
        confirm: false,
    }
}

fn roles() -> RoleBook {
    RoleBook {
        set: RoleSet::resolve(vec![
            def("helper", Some(10), &["players"], &[], &[]),
            def(
                "moderator",
                Some(20),
                &["demo:ban", "map_editor:sessions", "tools:who"],
                &["helper"],
                &["helper"],
            ),
            def("admin", Some(30), &["*"], &[], &["*"]),
        ])
        .expect("roles"),
        store: RoleStore::in_memory(Some(AUTH.into())),
    }
}

// A resource folder `name` under `root` with `manifest` after its name and the files `files`.
fn write_resource(root: &Path, name: &str, manifest: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("resource dir");
    std::fs::write(dir.join("resource.toml"), format!("name = \"{name}\"\n{manifest}")).expect("manifest");
    for (file, text) in files {
        std::fs::write(dir.join(file), text).expect("file");
    }
    dir
}

// The resources the tests start: the auth resource, `tools`, the shipped `ban` of `demo` and the shipped map editor.
fn fixtures(root: &Path) -> Vec<PathBuf> {
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
    let read = |path: PathBuf| std::fs::read_to_string(path).expect("shipped file");
    let bans = read(shipped.join("demo").join("bans.lua"));
    let editor = write_resource(
        root,
        "map_editor",
        &read(shipped.join("map_editor").join("resource.toml")).replace("name = \"map_editor\"\n", ""),
        &[
            ("server.lua", &read(shipped.join("map_editor").join("server.lua"))),
            ("scenario.lua", &read(shipped.join("map_editor").join("scenario.lua"))),
        ],
    );
    std::fs::create_dir_all(editor.join("maps").join(".autosave")).expect("maps");
    vec![
        write_resource(
            root,
            AUTH,
            "type = \"library\"\n[server]\nscripts = [\"s.lua\"]\n",
            &[("s.lua", AUTH_SCRIPT)],
        ),
        write_resource(
            root,
            "tools",
            "type = \"library\"\n[server]\nscripts = [\"s.lua\"]\nrights = [\"who\", \"long\"]\n",
            &[("s.lua", TOOLS_SCRIPT)],
        ),
        write_resource(
            root,
            "demo",
            "type = \"gamemode\"\n[server]\nscripts = [\"bans.lua\"]\n\
             rights = [\"ban\", \"ban_permanent\", \"ban_ip\", \"unban\", \"bans\"]\n",
            &[("bans.lua", &bans)],
        ),
        editor,
    ]
}

// A connected, spawned player and the next event id of its reliable stream.
struct Peer {
    id: PlayerId,
    addr: SocketAddr,
    next_event: u32,
}

// A loop whose auth resource names accounts, with the fixtures started from `fixtures` and `resources_dir` as the root
// of the installed resources.
async fn staffed(fixtures_root: &Path, resources_dir: &Path) -> ServerLoop {
    let (mut server, _) = server_with(Vec::new(), roles(), resources_dir.to_path_buf()).await;
    server.session.set_auth(Some(Duration::from_secs(120)));
    server.resources.set_auth_resource(Some(AUTH.into()));
    for dir in fixtures(fixtures_root) {
        let (result, _) = {
            let mut api = server.session.api();
            server
                .resources
                .with_api(&mut api, |host| host.start_resource_from_dir(&dir))
        };
        result.unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    }
    server
}

// Peer `n`, on a loopback host of its own so that a ban of one player's address touches no other, joins as `name`
// through the auth resource and spawns.
fn join(server: &mut ServerLoop, n: u8, name: &str) -> Peer {
    join_from(server, SocketAddr::from(([127, 0, 0, n], 5555)), name)
}

// `join` from the address `a`, which another peer may share.
fn join_from(server: &mut ServerLoop, a: SocketAddr, name: &str) -> Peer {
    let hello = hello_of(name_field(name));
    let before: Vec<PlayerId> = server.session.api().players().iter().map(|p| p.id).collect();
    let (_, admitted) = event_dispatch::admit(&mut server.session, &mut server.resources, &hello, a);
    assert!(admitted, "{name} admitted");
    server.session.client_hello(&hello, a);
    event_dispatch::after_packet(&mut server.session, &mut server.resources);
    let id = server
        .session
        .api()
        .players()
        .iter()
        .map(|p| p.id)
        .find(|id| !before.contains(id))
        .expect("accepted");
    let sp = server.session.api().spawn_point();
    let slot = id.0 as usize;
    server
        .session
        .api()
        .spawn_player(id, sp, skin_for(slot), variant_for(slot))
        .expect("arm spawn");
    server.session.handle(Inbound::RequestSpawn, a);
    server.session.seal_reliable();
    Peer {
        id,
        addr: a,
        next_event: 1,
    }
}

// The peer's connection closes, and the resources hear its departure.
fn leave(server: &mut ServerLoop, peer: &Peer) {
    server.session.closed(peer.addr);
    event_dispatch::after_packet(&mut server.session, &mut server.resources);
}

fn give(server: &mut ServerLoop, account: &str, role: &str) {
    server
        .session
        .api()
        .change_role(
            &Issuer::Console,
            &RoleTarget::Account(account.into()),
            role,
            RoleChange::Add { seconds: None },
            "",
        )
        .expect("role given");
}

// The server messages the peer got since `from`.
fn messages_since(server: &ServerLoop, peer: &Peer, from: usize) -> Vec<String> {
    server.session.unacked_messages(&peer.addr)[from..].to_vec()
}

// The peer types `/<text>` as a step of the loop; the server messages it got for it.
fn command(server: &mut ServerLoop, peer: &mut Peer, text: &str) -> Vec<String> {
    let before = server.session.unacked_messages(&peer.addr).len();
    let mut field = [0u8; CHAT_LEN];
    field[..text.len()].copy_from_slice(text.as_bytes());
    let event_id = peer.next_event;
    peer.next_event += 1;
    server.packet(
        Inbound::ClientCommand { event_id, text: field },
        1 + 4 + CHAT_LEN,
        0,
        peer.addr,
    );
    messages_since(server, peer, before)
}

fn rcon(server: &mut ServerLoop, peer: &mut Peer, line: &str) -> Vec<String> {
    command(server, peer, &format!("rcon {line}"))
}

// Every line the loop logs, its message and fields as `name=value`, and the in-game console's audit lines as (player,
// command, outcome).
#[derive(Clone, Default)]
struct Logs(std::sync::Arc<std::sync::Mutex<Vec<std::collections::HashMap<&'static str, String>>>>);

impl Logs {
    fn text(&self) -> String {
        let lines = self.0.lock().unwrap();
        let mut text = String::new();
        for fields in lines.iter() {
            for (name, value) in fields {
                text.push_str(&format!("{name}={value} "));
            }
            text.push('\n');
        }
        text
    }

    fn audit(&self) -> Vec<(String, String, String)> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|f| f.get("message").map(String::as_str) == Some("[AUDIT] game console"))
            .map(|f| {
                let get = |name| f.get(name).cloned().unwrap_or_default();
                (get("player"), get("command"), get("outcome"))
            })
            .collect()
    }
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Logs {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        #[derive(Default)]
        struct Fields(std::collections::HashMap<&'static str, String>);
        impl tracing::field::Visit for Fields {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.insert(field.name(), format!("{value:?}"));
            }
        }
        let mut fields = Fields::default();
        event.record(&mut fields);
        self.0.lock().unwrap().push(fields.0);
    }
}

fn audited(player: &str, command: &str, outcome: &str) -> (String, String, String) {
    (format!("{player:?}"), format!("{command:?}"), outcome.to_string())
}

#[tokio::test]
async fn a_line_runs_only_within_the_player_s_rights_and_every_line_is_audited() {
    let logs = Logs::default();
    let _subscriber = tracing::subscriber::set_default(tracing_subscriber::registry().with(logs.clone()));
    let (fixtures, installed) = (TempDir::new("rcon-rights"), TempDir::new("rcon-rights-root"));
    let mut server = staffed(&fixtures.0, &installed.0).await;
    let mut guest = join(&mut server, 1, "guest1");
    let mut neo = join(&mut server, 2, "neo1");
    give(&mut server, "neo", "helper");

    assert_eq!(
        rcon(&mut server, &mut guest, "players"),
        ["rcon: your roles do not allow 'players'"],
        "a guest holds no right"
    );
    let help = rcon(&mut server, &mut guest, "help");
    assert_eq!(
        help.first().map(String::as_str),
        Some("available console commands:"),
        "help needs none"
    );
    for role in ["helper", "nosuch"] {
        assert_eq!(
            rcon(&mut server, &mut guest, &format!("role add {} {role} 0", neo.id.0)),
            [format!("role add: '{role}' is not among the roles you may hand out")],
            "a role a guest may not hand out tells nothing of the roles or the target"
        );
    }
    let players = rcon(&mut server, &mut neo, "players");
    assert_eq!(players.first().map(String::as_str), Some("2 player(s):"), "{players:?}");
    assert!(
        players.iter().any(|l| l.contains("name=neo1 account=neo roles=helper")),
        "{players:?}"
    );
    assert!(!players.iter().any(|l| l.contains("ip=")), "addresses need players_ip");
    assert_eq!(
        rcon(&mut server, &mut neo, &format!("ban {} 10", guest.id.0)),
        ["rcon: your roles do not allow 'ban'"],
        "a resource's command needs its right"
    );
    assert_eq!(
        command(&mut server, &mut neo, "rcon"),
        ["usage: /rcon <console command>; /rcon help lists the commands"]
    );
    assert_eq!(
        rcon(&mut server, &mut neo, "nosuch 1"),
        ["unknown command: nosuch"],
        "a line no command answers is not a command of a resource handler"
    );
    assert!(server.session.api().player(guest.id).is_some(), "nobody was banned");
    assert_eq!(
        logs.audit(),
        [
            audited("guest1", "players", "Forbidden"),
            audited("guest1", "help", "Success"),
            audited("guest1", &format!("role add {} helper 0", neo.id.0), "Failed"),
            audited("guest1", &format!("role add {} nosuch 0", neo.id.0), "Failed"),
            audited("neo1", "players", "Success"),
            audited("neo1", &format!("ban {} 10", guest.id.0), "Forbidden"),
            audited("neo1", "nosuch 1", "Unknown"),
        ]
    );
    let line = logs
        .0
        .lock()
        .unwrap()
        .iter()
        .find(|f| f.get("message").map(String::as_str) == Some("[AUDIT] game console"))
        .cloned()
        .expect("an audit line");
    assert_eq!(
        line.get("id").map(String::as_str),
        Some(guest.id.0.to_string().as_str())
    );
    assert_eq!(
        line.get("account").map(String::as_str),
        Some("\"-\""),
        "a guest has no account"
    );
}

#[tokio::test]
async fn a_moderator_bans_and_opens_an_editing_session_from_the_game_and_resources_see_the_player() {
    let logs = Logs::default();
    let _subscriber = tracing::subscriber::set_default(tracing_subscriber::registry().with(logs.clone()));
    let (fixtures, installed) = (TempDir::new("rcon-staff"), TempDir::new("rcon-staff-root"));
    let mut server = staffed(&fixtures.0, &installed.0).await;
    let mut trin = join(&mut server, 1, "trin1");
    let neo = join(&mut server, 2, "neo1");
    let guest = join(&mut server, 3, "guest1");
    let morph = join(&mut server, 4, "morph1");
    // A guest behind the administrator's address, such as one household or one carrier's NAT.
    let lodger = join_from(&mut server, SocketAddr::from(([127, 0, 0, 4], 5556)), "guest2");
    give(&mut server, "trin", "moderator");
    give(&mut server, "morph", "admin");

    assert_eq!(
        rcon(&mut server, &mut trin, "who"),
        [format!("who player trin1 {} trin", trin.id.0)],
        "the resource's command sees the player as its issuer"
    );
    assert_eq!(
        rcon(&mut server, &mut trin, &format!("ban {} 0 for good", neo.id.0)),
        ["ban: refused: a permanent ban needs the right demo:ban_permanent"],
        "the handler checks a finer right of the player"
    );
    assert_eq!(
        rcon(&mut server, &mut trin, &format!("ban {} 10 spam", morph.id.0)),
        ["ban: refused: morph1 is not below your rank"],
        "a moderator does not ban an administrator"
    );
    assert_eq!(
        rcon(&mut server, &mut trin, &format!("ban {} 10 spam", lodger.id.0)),
        ["ban: refused: morph1 plays from the address of guest2 and is not below your rank"],
        "nor a player whose address ban would disconnect one"
    );
    assert!(server.session.api().player(morph.id).is_some());
    assert_eq!(
        rcon(&mut server, &mut trin, &format!("ban {} 10 spam", guest.id.0)),
        [format!("ban: {} banned", guest.id.0)]
    );
    assert!(server.session.api().player(guest.id).is_none(), "the guest is gone");
    assert_eq!(
        rcon(&mut server, &mut trin, &format!("editor {} yard", neo.id.0)),
        ["editor: neo1 edits yard"]
    );
    assert_ne!(
        server.session.api().player(neo.id).expect("neo").virtual_world,
        0,
        "neo is in the editor's world"
    );
    let trin_id = trin.id.0;
    assert_eq!(
        rcon(&mut server, &mut trin, &format!("editor {} yard2", trin_id)),
        ["editor: refused: your own session is /edit, which needs the right map_editor:edit"],
        "opening sessions of others is not editing of one's own"
    );
    assert_eq!(server.session.api().player(trin.id).expect("trin").virtual_world, 0);

    // A refusal of the resource's handler is a failure in the audit, not a command that ran.
    let outcome = |command: String| {
        logs.audit()
            .into_iter()
            .find(|(_, c, _)| *c == format!("{command:?}"))
            .map(|(_, _, outcome)| outcome)
    };
    assert_eq!(
        outcome(format!("ban {} 0 for good", neo.id.0)).as_deref(),
        Some("Failed")
    );
    assert_eq!(
        outcome(format!("ban {} 10 spam", lodger.id.0)).as_deref(),
        Some("Failed")
    );
    assert_eq!(
        outcome(format!("ban {} 10 spam", guest.id.0)).as_deref(),
        Some("Success")
    );
}

#[tokio::test]
async fn roles_change_from_the_game_by_the_rules_of_delegation() {
    let (fixtures, installed) = (TempDir::new("rcon-roles"), TempDir::new("rcon-roles-root"));
    let mut server = staffed(&fixtures.0, &installed.0).await;
    let mut trin = join(&mut server, 1, "trin1");
    let mut neo = join(&mut server, 2, "neo1");
    let smith = join(&mut server, 3, "smith1");
    give(&mut server, "trin", "moderator");
    give(&mut server, "neo", "helper");
    let held = |server: &mut ServerLoop, key: &str| -> Vec<String> {
        server
            .session
            .api()
            .role_assignments(Some(key))
            .into_iter()
            .map(|a| a.role)
            .collect()
    };

    assert_eq!(
        rcon(
            &mut server,
            &mut trin,
            &format!("role add {} helper 0 trial", smith.id.0)
        ),
        ["role add: helper given for good"]
    );
    assert_eq!(held(&mut server, "smith"), ["helper"]);
    let refused = rcon(&mut server, &mut trin, &format!("role add {} moderator 0", smith.id.0));
    assert!(
        refused[0].contains("'moderator' is not among the roles you may hand out"),
        "{refused:?}"
    );
    let line = format!("role remove {} moderator", trin.id.0);
    let own = rcon(&mut server, &mut trin, &line);
    assert!(own[0].starts_with("role remove: "), "{own:?}");
    assert_eq!(
        held(&mut server, "trin"),
        ["moderator"],
        "nobody changes their own roles"
    );
    let helper = rcon(&mut server, &mut neo, &format!("role remove {} helper", smith.id.0));
    assert!(helper[0].starts_with("role remove: "), "{helper:?}");
    assert_eq!(held(&mut server, "smith"), ["helper"], "a helper hands out nothing");
    assert_eq!(
        rcon(&mut server, &mut neo, "role list"),
        ["rcon: your roles do not allow 'role'"],
        "the list needs roles_view"
    );
    let assignment = server.session.api().role_assignments(Some("smith"));
    assert_eq!(
        assignment[0].given_by, "account:trin",
        "the change names the player who made it"
    );
}

#[tokio::test]
async fn password_never_runs_from_the_game_and_its_text_never_reaches_the_log() {
    let logs = Logs::default();
    let _subscriber = tracing::subscriber::set_default(tracing_subscriber::registry().with(logs.clone()));
    let (fixtures, installed) = (TempDir::new("rcon-password"), TempDir::new("rcon-password-root"));
    let mut server = staffed(&fixtures.0, &installed.0).await;
    let mut morph = join(&mut server, 1, "morph1");
    give(&mut server, "morph", "admin");

    let refusal = ["rcon: password does not run from the game; set it on the server console"];
    assert_eq!(rcon(&mut server, &mut morph, "password set hunter2"), refusal);
    assert_eq!(rcon(&mut server, &mut morph, "password clear"), refusal);
    assert!(
        !server.session.password_required(),
        "the admin holds every right, yet nothing changed"
    );
    assert!(!logs.text().contains("hunter2"), "{}", logs.text());
    assert_eq!(
        logs.audit(),
        [
            audited("morph1", "password set <redacted>", "Forbidden"),
            audited("morph1", "password clear", "Forbidden"),
        ]
    );
}

#[tokio::test]
async fn a_long_answer_is_cut_and_an_answer_names_no_path_of_the_machine() {
    let (fixtures, installed) = (TempDir::new("rcon-answers"), TempDir::new("rcon-answers-root"));
    let mut server = staffed(&fixtures.0, &installed.0).await;
    let mut morph = join(&mut server, 1, "morph1");
    give(&mut server, "morph", "admin");

    let long = rcon(&mut server, &mut morph, "long");
    assert_eq!(long.len(), super::super::console::PLAYER_ANSWER_LINES, "{long:?}");
    assert_eq!(long[28], "line 29");
    assert_eq!(long[29], "[11 more lines left out]");

    let machine = |text: &str| {
        let parent = installed.0.parent().expect("temp").display().to_string();
        text.contains(&parent) || text.contains(&std::env::temp_dir().display().to_string())
    };
    let empty = rcon(&mut server, &mut morph, "resource list");
    assert_eq!(empty.len(), 1, "{empty:?}");
    assert!(empty[0].starts_with("no installed resources found under "), "{empty:?}");
    assert!(!machine(&empty[0]), "{empty:?}");

    write_resource(
        &installed.0,
        "broken",
        "type = \"library\"\n[server]\nscripts = [\"gone.lua\"]\n",
        &[],
    );
    let before = server.session.unacked_messages(&morph.addr).len();
    assert_eq!(
        rcon(&mut server, &mut morph, "resource start broken"),
        Vec::<String>::new()
    );
    let loaded = server.loaded_rx.recv().await.expect("read");
    server.loaded(loaded);
    let failed = messages_since(&server, &morph, before);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].starts_with("resource start: io: "), "{failed:?}");
    assert!(failed[0].contains("gone.lua"), "{failed:?}");
    assert!(!machine(&failed[0]), "{failed:?}");
}

#[tokio::test]
async fn a_load_answers_the_session_that_began_it_and_nobody_after_it_left() {
    let logs = Logs::default();
    let _subscriber = tracing::subscriber::set_default(tracing_subscriber::registry().with(logs.clone()));
    let (fixtures, installed) = (TempDir::new("rcon-load"), TempDir::new("rcon-load-root"));
    let mut server = staffed(&fixtures.0, &installed.0).await;
    for name in ["late", "later"] {
        write_resource(
            &installed.0,
            name,
            "type = \"library\"\n[server]\nscripts = [\"s.lua\"]\n",
            &[("s.lua", "started = true")],
        );
    }
    let mut morph = join(&mut server, 1, "morph1");
    give(&mut server, "morph", "admin");

    let before = server.session.unacked_messages(&morph.addr).len();
    assert_eq!(
        rcon(&mut server, &mut morph, "resource start late"),
        Vec::<String>::new()
    );
    let loaded = server.loaded_rx.recv().await.expect("read");
    server.loaded(loaded);
    let started = messages_since(&server, &morph, before);
    assert_eq!(started.len(), 1, "{started:?}");
    assert!(started[0].starts_with("resource started name=late"), "{started:?}");

    assert_eq!(
        rcon(&mut server, &mut morph, "resource start later"),
        Vec::<String>::new()
    );
    leave(&mut server, &morph);
    let newcomer = join(&mut server, 2, "guest2");
    assert_eq!(newcomer.id, morph.id, "the newcomer has the id of the player who left");
    let before = server.session.unacked_messages(&newcomer.addr).len();
    let loaded = server.loaded_rx.recv().await.expect("read");
    server.loaded(loaded);
    assert_eq!(
        messages_since(&server, &newcomer, before),
        Vec::<String>::new(),
        "the answer goes to nobody"
    );
    assert!(
        server.resources.resource_id("later").is_some(),
        "the start is not undone"
    );
    assert_eq!(
        logs.audit(),
        [
            audited("morph1", "resource start late", "Success"),
            audited("morph1", "resource start later", "Success"),
        ],
        "a load is audited when it ends, after its player left too"
    );
}

#[tokio::test]
async fn a_load_the_server_stops_before_is_answered_and_audited() {
    let logs = Logs::default();
    let _subscriber = tracing::subscriber::set_default(tracing_subscriber::registry().with(logs.clone()));
    let (fixtures, installed) = (TempDir::new("rcon-stop"), TempDir::new("rcon-stop-root"));
    let mut server = staffed(&fixtures.0, &installed.0).await;
    write_resource(
        &installed.0,
        "late",
        "type = \"library\"\n[server]\nscripts = [\"s.lua\"]\n",
        &[("s.lua", "started = true")],
    );
    let mut morph = join(&mut server, 1, "morph1");
    give(&mut server, "morph", "admin");

    let before = server.session.unacked_messages(&morph.addr).len();
    assert_eq!(
        rcon(&mut server, &mut morph, "resource start late"),
        Vec::<String>::new()
    );
    server.end_loads();
    assert!(server.loading.is_empty());
    assert!(
        server.resources.resource_id("late").is_none(),
        "nothing starts once the server stops"
    );
    assert_eq!(
        messages_since(&server, &morph, before),
        ["resource 'late' was not loaded: the server is stopping"]
    );
    assert_eq!(logs.audit(), [audited("morph1", "resource start late", "Failed")]);

    let read = server.loaded_rx.recv().await.expect("the read still ends");
    server.loaded(read);
    assert!(
        server.resources.resource_id("late").is_none(),
        "a read that ends after the answer starts nothing"
    );
    assert_eq!(logs.audit().len(), 1, "and is not audited again");
}

#[tokio::test]
async fn no_resource_takes_the_rcon_command() {
    let (fixtures, installed) = (TempDir::new("rcon-handler"), TempDir::new("rcon-handler-root"));
    let mut server = staffed(&fixtures.0, &installed.0).await;
    let answer = server
        .run_console_line("refusals", &Issuer::Console)
        .expect("an answer");
    assert_eq!(
        answer.text.trim_end(),
        "nil the server core holds this command | nil the server core holds this command"
    );
}

#[test]
fn a_path_below_a_root_becomes_relative_and_a_folder_that_only_starts_alike_stays() {
    use super::super::console::relative_paths;
    let roots = [r"C:\srv\dlmp".to_string(), "/srv/dlmp".to_string()];
    assert_eq!(
        relative_paths(r"io: C:\srv\dlmp\resources\x\s.lua: gone", &roots),
        r"io: resources\x\s.lua: gone"
    );
    assert_eq!(relative_paths("under /srv/dlmp/resources", &roots), "under resources");
    assert_eq!(relative_paths("cannot read /srv/dlmp", &roots), "cannot read .");
    assert_eq!(
        relative_paths("/srv/dlmp2/x and /srv/dlmp_old", &roots),
        "/srv/dlmp2/x and /srv/dlmp_old"
    );
    assert_eq!(
        relative_paths("/srv/dlmp.old/x and /srv/dlmp.lua", &roots),
        "/srv/dlmp.old/x and /srv/dlmp.lua"
    );
    assert_eq!(relative_paths("read from /srv/dlmp.", &roots), "read from ..");
    let roots = ["/server".to_string()];
    assert_eq!(
        relative_paths("resources/map_editor/server.lua and /server/resources", &roots),
        "resources/map_editor/server.lua and resources",
        "a relative path that contains the root's text stays"
    );
    assert_eq!(
        relative_paths(
            "resources/[maps]/server/main.lua, https://[::1]/server/help, /server+old",
            &roots
        ),
        "resources/[maps]/server/main.lua, https://[::1]/server/help, /server+old"
    );
    assert_eq!(
        relative_paths("'/server/[maps]/x' (/server), at /server: denied", &roots),
        "'[maps]/x' (.), at .: denied"
    );
}
