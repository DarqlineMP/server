use std::net::{Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
use tracing::{error, info, warn};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use dlmp_server::bans::{BAN_FILE, BanList};
use dlmp_server::config::{self, CONFIG_FILE, Overrides, StorageBackend};
use dlmp_server::control::listener::Limits as ControlLimits;
use dlmp_server::identity::{self, IDENTITY_FILE, Identity, ROTATION_FILE};
use dlmp_server::resource::ResourceHost;
use dlmp_server::roles::{ROLE_FILE, RoleBook, RoleStore};
use dlmp_server::server_loop::{self, Inputs, Parts, ServerLoop};
use dlmp_server::session::Session;
use dlmp_server::transport::Limits as GameLimits;

mod mcp;
mod rcon;

// Resources root: the working directory (deploy layout); a debug build also falls back to the crate directory (dev run
// from the repo root). None is a startup failure.
fn resources_root() -> Option<std::path::PathBuf> {
    let cwd_local = std::path::PathBuf::from("resources");
    if cwd_local.is_dir() {
        return Some(cwd_local);
    }
    #[cfg(debug_assertions)]
    {
        let crate_local = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
        if crate_local.is_dir() {
            return Some(crate_local);
        }
    }
    None
}

// The exact names of the folders under `root` that hold a `resource.toml`.
fn installed_resources(root: &std::path::Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if entry.path().join("resource.toml").is_file()
            && let Ok(name) = entry.file_name().into_string()
        {
            names.push(name);
        }
    }
    Ok(names)
}

// Turns off SIO_UDP_CONNRESET so a closed peer's ICMP error can no longer break
// recv_from for the whole socket (classic Windows UDP gotcha).
#[cfg(windows)]
fn disable_udp_conn_reset(socket: &UdpSocket) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{SIO_UDP_CONNRESET, WSAIoctl};

    let raw = socket.as_raw_socket() as usize; // SOCKET
    let enable: u32 = 0; // FALSE = disable connection-reset reporting
    let mut bytes_returned: u32 = 0;
    let ret = unsafe {
        WSAIoctl(
            raw,
            SIO_UDP_CONNRESET,
            &enable as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
            std::ptr::null_mut(),
            0,
            &mut bytes_returned,
            std::ptr::null_mut(),
            None,
        )
    };
    if ret != 0 {
        warn!("failed to disable SIO_UDP_CONNRESET");
    }
}

// The size of both buffers of the game socket; the kernel's default (208 KiB on Linux, less on Windows) holds about 200
// small datagrams. The receive buffer takes the acks that come back at once after a step sent to every player, and a
// lost ack costs a resend after the RTO. The send buffer holds what one step hands the kernel, up to a datagram per player
// and event, until the network card has sent it; the kernel refuses the rest, the server drops it, and a dropped reliable
// bundle waits for its resend.
const SOCKET_BUFFER: usize = 4 * 1024 * 1024;

fn size_socket_buffers(socket: &UdpSocket) {
    let sock = socket2::SockRef::from(socket);
    let receive = sock
        .set_recv_buffer_size(SOCKET_BUFFER)
        .and_then(|()| sock.recv_buffer_size());
    report_buffer(
        receive,
        "receive",
        "acks can be dropped when every player gets packets at once",
        "rmem_max",
    );
    let send = sock
        .set_send_buffer_size(SOCKET_BUFFER)
        .and_then(|()| sock.send_buffer_size());
    report_buffer(
        send,
        "send",
        "packets can be dropped when a step sends to every player",
        "wmem_max",
    );
}

// Logs the size the OS gave one buffer of the game socket: `lost` is what a smaller one costs, `cap` the Linux setting
// that limits it.
fn report_buffer(granted: std::io::Result<usize>, which: &str, lost: &str, cap: &str) {
    match granted {
        Ok(reported) => {
            // Linux reports twice the size it granted: the other half is for its own bookkeeping.
            let bytes = if cfg!(target_os = "linux") {
                reported / 2
            } else {
                reported
            };
            if bytes >= SOCKET_BUFFER {
                info!(bytes, "game socket {which} buffer");
            } else {
                warn!(
                    bytes,
                    wanted = SOCKET_BUFFER,
                    "the game socket's {which} buffer is smaller than wanted - {lost}; on Linux raise net.core.{cap}"
                );
            }
        }
        Err(e) => warn!("cannot size the game socket's {which} buffer: {e}"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("rcon") => std::process::exit(rcon::run(&args[1..])),
        Some("operator-token") => std::process::exit(rcon::operator_token(&args[1..])),
        Some("rotate-identity") => std::process::exit(rotate_identity(&args[1..])),
        Some("import-map") => std::process::exit(import_map(&args[1..])),
        Some("import-model") => std::process::exit(import_model(&args[1..])),
        Some("test") => std::process::exit(test_resource(&args[1..])),
        Some("check-map") => std::process::exit(check_map(&args[1..])),
        Some("mcp") => serve(Mode::Mcp, &args[1..]),
        _ => serve(Mode::Console, &args),
    }
}

/// How the server is driven: by its console on standard input, or as the developer server of an MCP client.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Console,
    /// Standard input and output carry the MCP messages (`mcp.rs`); the log goes to standard error, and a startup
    /// resource that fails stays stopped instead of stopping the server, so the client can read why and fix it.
    Mcp,
}

// `test <resource> [filter]`: runs the resource's headless tests and prints the report. Returns the exit code.
fn test_resource(args: &[String]) -> i32 {
    let (resource, filter) = match args {
        [resource] => (resource, None),
        [resource, filter] => (resource, Some(filter.as_str())),
        _ => {
            eprintln!("usage: darqlinemp-server test <resource> [name filter]   (in the server folder)");
            return 2;
        }
    };
    let Some(resources_dir) = resources_root() else {
        eprintln!("no 'resources' directory here: run this in the server folder");
        return 1;
    };
    match dlmp_server::devkit::runner::run(&resources_dir, resource, filter) {
        Ok(report) => {
            print!("{}", report.text());
            if report.passed() { 0 } else { 1 }
        }
        Err(e) => {
            eprintln!("test: {e}");
            1
        }
    }
}

// `check-map <resource> [map]`: checks the resource's map documents and prints what is wrong. Returns the exit code.
fn check_map(args: &[String]) -> i32 {
    let (resource, map) = match args {
        [resource] => (resource, None),
        [resource, map] => (resource, Some(map.as_str())),
        _ => {
            eprintln!("usage: darqlinemp-server check-map <resource> [map]   (in the server folder)");
            return 2;
        }
    };
    let Some(resources_dir) = resources_root() else {
        eprintln!("no 'resources' directory here: run this in the server folder");
        return 1;
    };
    match dlmp_server::devkit::map_check::check(&resources_dir, resource, map) {
        Ok(checks) => {
            print!("{}", dlmp_server::devkit::map_check::text(resource, &checks));
            if checks.iter().all(|c| c.problems.is_empty()) {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!("check-map: {e}");
            1
        }
    }
}

const IMPORT_MAP_USAGE: &str = "usage: darqlinemp-server import-map <file> <resource> <map> [--interior <0..255>]";

// `import-map`: converts a Pawn or XML `.map` mapping into the map `<map>` of a resource in the server folder and prints
// what it left out. Returns the exit code.
fn import_map(args: &[String]) -> i32 {
    let (source, resource, map, interior) = match args {
        [source, resource, map] => (source, resource, map, None),
        [source, resource, map, flag, value] if flag == "--interior" => {
            match value.parse::<i64>().ok().filter(|i| (0..=255).contains(i)) {
                Some(interior) => (source, resource, map, Some(interior)),
                None => {
                    eprintln!("import-map: the interior must be 0..255");
                    return 2;
                }
            }
        }
        _ => {
            eprintln!("{IMPORT_MAP_USAGE}");
            return 2;
        }
    };
    let Some(resources_dir) = resources_root() else {
        eprintln!("no 'resources' directory here: run this in the server folder");
        return 1;
    };
    let resource_dir = resources_dir.join(resource);
    if !dlmp_server::protocol::resource_name_str_ok(resource) || !resource_dir.join("resource.toml").is_file() {
        eprintln!("import-map: no resource '{resource}' in {}", resources_dir.display());
        return 1;
    }
    let text = match std::fs::read(source) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) => {
            eprintln!("import-map: cannot read {source}: {e}");
            return 1;
        }
    };
    let report = match dlmp_server::map_import::import(&resource_dir, map, &text, interior) {
        Ok(report) => report,
        Err(e) => {
            if let Some(report) = &e.report {
                print_import_notes(report);
                println!();
            }
            eprintln!("import-map: {e}");
            return 1;
        }
    };
    print_import_report(&report, resource, map, interior);
    0
}

fn print_import_report(report: &dlmp_server::map_import::Report, resource: &str, map: &str, interior: Option<i64>) {
    println!(
        "Wrote {resource}/maps/{map}.toml: {} objects, {} building removals.",
        report.objects, report.removals
    );
    if report.every_interior > 0 {
        println!(
            "{} entries are shown in every interior in the source; they are placed in interior {}{}.",
            report.every_interior,
            interior.unwrap_or(0),
            if interior.is_none() {
                " (set another with --interior)"
            } else {
                ""
            }
        );
    }
    if report.every_world > 0 {
        println!(
            "{} entries are shown in every virtual world in the source; the map shows them in the one world that \
             dlmp.load_map is given.",
            report.every_world
        );
    }
    if !report.notes.is_empty() {
        println!();
    }
    print_import_notes(report);
}

// The lines left out and changed, each reason with all its lines.
fn print_import_notes(report: &dlmp_server::map_import::Report) {
    use dlmp_server::map_import::NoteKind;
    let mut first = true;
    for (kind, title) in [
        (NoteKind::Skipped, "Not imported:"),
        (NoteKind::Changed, "Imported with changes:"),
    ] {
        let notes: Vec<_> = report.notes.iter().filter(|n| n.kind == kind).collect();
        if notes.is_empty() {
            continue;
        }
        if !std::mem::take(&mut first) {
            println!();
        }
        println!("{title}");
        for note in notes {
            let lines: Vec<String> = note.lines.iter().map(usize::to_string).collect();
            println!("  {} ({}): line {}", note.reason, note.lines.len(), lines.join(", "));
        }
    }
}

const IMPORT_MODEL_USAGE: &str = "usage: darqlinemp-server import-model <dff> <resource> <model> [--txd <file>]...                                   [--col <file>] [--base <model>] [--replaces <model>]                                   [--siren <texture>]...";

// `import-model`: converts a DFF with its TXD and COL files into the model `<model>` of a resource in the server folder
// and prints what it left out. Returns the exit code.
fn import_model(args: &[String]) -> i32 {
    let (dff, resource, model) = match args {
        [dff, resource, model, ..]
            if !dff.starts_with("--") && !resource.starts_with("--") && !model.starts_with("--") =>
        {
            (dff, resource, model)
        }
        _ => {
            eprintln!("{IMPORT_MODEL_USAGE}");
            return 2;
        }
    };
    let mut options = dlmp_server::model_import::Options::default();
    let mut rest = args[3..].iter();
    while let Some(flag) = rest.next() {
        let Some(value) = rest.next() else {
            eprintln!("{IMPORT_MODEL_USAGE}");
            return 2;
        };
        let number = |what: &str| -> Option<u16> {
            let n = value.parse::<u16>().ok();
            if n.is_none() {
                eprintln!("import-model: {what} takes a model number, not '{value}'");
            }
            n
        };
        match flag.as_str() {
            "--txd" => options.txd.push(value.into()),
            "--siren" => options.sirens.push(value.clone()),
            "--col" if options.col.is_none() => options.col = Some(value.into()),
            "--base" if options.base.is_none() => match number("--base") {
                Some(n) => options.base = Some(n),
                None => return 2,
            },
            "--replaces" if options.replaces.is_none() => match number("--replaces") {
                Some(n) => options.replaces = Some(n),
                None => return 2,
            },
            _ => {
                eprintln!("{IMPORT_MODEL_USAGE}");
                return 2;
            }
        }
    }
    let Some(resources_dir) = resources_root() else {
        eprintln!("no 'resources' directory here: run this in the server folder");
        return 1;
    };
    if !dlmp_server::protocol::resource_name_str_ok(resource)
        || !resources_dir.join(resource).join("resource.toml").is_file()
    {
        eprintln!("import-model: no resource '{resource}' in {}", resources_dir.display());
        return 1;
    }
    let cache = resources_dir
        .parent()
        .unwrap_or(std::path::Path::new(""))
        .join("cache")
        .join("images");
    match dlmp_server::model_import::import(
        &resources_dir,
        resource,
        model,
        std::path::Path::new(dff),
        &options,
        Some(cache),
    ) {
        Ok(report) => {
            println!("Wrote {}: {}.", report.files.join(", "), report.summary);
            println!(
                "Added to {resource}/resource.toml:
"
            );
            for line in report.manifest.lines() {
                println!("  {line}");
            }
            print_model_notes(&report);
            0
        }
        Err(e) => {
            if let Some(report) = &e.report {
                print_model_notes(report);
                println!();
            }
            eprintln!("import-model: {e}");
            1
        }
    }
}

// What was read, then each reason left out or changed with its items.
fn print_model_notes(report: &dlmp_server::model_import::Report) {
    use dlmp_server::model_import::NoteKind;
    if !report.sources.is_empty() {
        println!();
        report.sources.iter().for_each(|s| println!("{s}"));
    }
    for (kind, title) in [
        (NoteKind::Skipped, "Not imported:"),
        (NoteKind::Changed, "Imported with changes:"),
    ] {
        let notes: Vec<_> = report.notes.iter().filter(|n| n.kind == kind).collect();
        if notes.is_empty() {
            continue;
        }
        println!();
        println!("{title}");
        for note in notes {
            if note.items.is_empty() {
                println!("  {}", note.reason);
            } else {
                println!("  {} ({}): {}", note.reason, note.items.len(), note.items.join(", "));
            }
        }
    }
}

// `rotate-identity`: gives the server in the working directory a new identity key and records, signed by the old key,
// that the server moved to it. Run while the server is stopped. Returns the exit code.
fn rotate_identity(args: &[String]) -> i32 {
    if !args.is_empty() {
        eprintln!("usage: darqlinemp-server rotate-identity   (in the server folder, with the server stopped)");
        return 2;
    }
    let Some(resources_dir) = resources_root() else {
        eprintln!("no 'resources' directory here: run this in the server folder");
        return 1;
    };
    let server_dir = resources_dir.parent().unwrap_or(std::path::Path::new("")).to_path_buf();
    match identity::rotate(&server_dir.join(IDENTITY_FILE), &server_dir.join(ROTATION_FILE)) {
        Ok((old, new)) => {
            println!(
                "The server identity moved from {} to {}.",
                old.fingerprint(),
                new.fingerprint()
            );
            println!("New key: {}", new.public_key_hex());
            println!();
            println!("Launchers that remember the old key follow the server after the player confirms the move.");
            println!("Keep {ROTATION_FILE} with the key file. The old key is in server_identity.key.old:");
            println!("destroy it if it may have leaked. A server in the server list needs its entry updated.");
            0
        }
        Err(e) => {
            eprintln!("rotate-identity: {e}");
            1
        }
    }
}

// The console reads standard input on a blocking thread that waits for a line. At exit the runtime leaves that thread
// behind instead of waiting for it: with stdin held open (`docker run -i`, Pterodactyl) the process would never end.
// The server loop has finished all its work, storage writes included, by the time `run_server` returns.
fn serve(mode: Mode, ports: &[String]) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("the async runtime");
    runtime.block_on(run_server(mode, ports));
    runtime.shutdown_background();
}

// A panic on any thread or task stops the server. Left alone, the panic of one thread would poison the locks it held and
// fail the threads that share them one after another, and Tokio would swallow the panic of a task, leaving its work
// undone without a word.
fn exit_on_panic() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        let thread = std::thread::current();
        error!(
            "thread '{}' {info}; the server stops",
            thread.name().unwrap_or("unnamed")
        );
        std::process::exit(101);
    }));
}

async fn run_server(mode: Mode, ports: &[String]) {
    let log_limit = dlmp_server::log_limit::PeerLogLimit::default();
    let suppressed_warnings = log_limit.suppressed_counter();
    let logs = match mode {
        Mode::Console => {
            tracing_subscriber::fmt().finish().with(log_limit).init();
            None
        }
        Mode::Mcp => {
            let logs = dlmp_server::devkit::logs::LogBuffer::new(mcp::LOG_LINES);
            tracing_subscriber::fmt()
                .with_writer(std::io::stderr)
                .with_ansi(false)
                .finish()
                .with(log_limit)
                .with(logs.clone())
                .init();
            Some(logs)
        }
    };
    exit_on_panic();
    info!("{}", server_loop::version_text());
    dlmp_server::tcp::raise_descriptor_limit();

    // Server start, for the console `uptime`/`status` built-ins.
    let start = Instant::now();

    // `darqlinemp-server [mcp] [game_port [client_files_port]]`, over the config: a second server on one machine takes
    // other ports.
    let mut args = ports.iter().cloned();
    let mut cli_port = |what: &str| match args.next() {
        None => None,
        Some(arg) => match arg.parse::<u16>() {
            Ok(port) if port != 0 => Some(port),
            _ => {
                error!("the {what} port must be 1..65535, got '{arg}'; refusing to start");
                std::process::exit(1);
            }
        },
    };
    let overrides = Overrides {
        game_port: cli_port("game"),
        client_files_port: cli_port("client files"),
    };
    if let Some(extra) = args.next() {
        error!(
            "unexpected argument '{extra}' (usage: darqlinemp-server [game_port [client_files_port]]); refusing to start"
        );
        std::process::exit(1);
    }

    let Some(resources_dir) = resources_root() else {
        error!("no 'resources' directory in the working directory; refusing to start (fail-closed)");
        std::process::exit(1);
    };
    info!("resources root: {}", resources_dir.display());
    // The config and the ban file sit next to `resources`.
    let server_dir = resources_dir.parent().unwrap_or(std::path::Path::new("")).to_path_buf();
    let config_file = server_dir.join(CONFIG_FILE);
    let cfg = match config::load(&config_file, &config::process_env, overrides) {
        Ok(loaded) => {
            if loaded.file_found {
                info!("config: {}", config_file.display());
            } else {
                info!("config: {} not found, built-in defaults", config_file.display());
            }
            loaded.config
        }
        Err(e) => {
            error!("config: {e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    };
    // Settings for a resource that is not installed are a typo the resource's start would never report (ADR 0130). Names
    // compare exactly, as that start looks its table up: a case-insensitive file system would take `LOCAL_CHAT` for
    // `local_chat`.
    if !cfg.resources_with_settings.is_empty() {
        let installed = match installed_resources(&resources_dir) {
            Ok(names) => names,
            Err(e) => {
                error!(
                    "config: resources.settings: cannot list {}: {e}; refusing to start (fail-closed)",
                    resources_dir.display()
                );
                std::process::exit(1);
            }
        };
        if let Some(name) = cfg
            .resources_with_settings
            .iter()
            .find(|name| !installed.contains(name))
        {
            error!(
                "config: resources.settings: no resource '{name}' in {}; refusing to start (fail-closed)",
                resources_dir.display()
            );
            std::process::exit(1);
        }
    }
    let port = cfg.game_port;
    let files_port = cfg.client_files_port();
    let control_port = cfg.control_port();
    info!(name = %cfg.name, max_players = cfg.max_players, password = cfg.password.is_some(), "server");

    // The developer server hands its log, players' chat included, to a coding agent that also runs its console: only
    // players on this computer reach it.
    let host = if mode == Mode::Mcp {
        Ipv4Addr::LOCALHOST
    } else {
        Ipv4Addr::UNSPECIFIED
    };
    let socket = match UdpSocket::bind((host, port)) {
        Ok(socket) => socket,
        Err(e) => {
            error!("cannot listen for the game on UDP :{port}: {e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    };

    // On Windows a sendto() to a closed peer makes the NEXT recv_from fail with WSAECONNRESET (10054); disable that legacy
    // behavior.
    #[cfg(windows)]
    disable_udp_conn_reset(&socket);
    size_socket_buffers(&socket);

    // Client files go over TCP, on the game's port number unless configured apart; ServerHello announces the port.
    let http = match TcpListener::bind((host, files_port)).await {
        Ok(listener) => listener,
        Err(e) => {
            error!("cannot listen for client files on TCP :{files_port}: {e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    };

    // The control channel shares the client files' listener when their ports are one number.
    let control_listener = if control_port == files_port {
        None
    } else {
        match TcpListener::bind((host, control_port)).await {
            Ok(listener) => Some(listener),
            Err(e) => {
                error!(
                    "cannot listen for the control channel on TCP :{control_port}: {e}; refusing to start (fail-closed)"
                );
                std::process::exit(1);
            }
        }
    };

    info!(
        "DarqlineMP server listening on UDP {host}:{port} (game), TCP {host}:{files_port} (client files) and TCP \
         {host}:{control_port} (control channel)"
    );
    if cfg.voice_enabled {
        info!("voice chat on the game port, heard within {} m", cfg.voice_distance);
        if cfg.voice_occlusion {
            info!(
                "voices behind obstacles are muffled at {} % strength",
                cfg.voice_occlusion_strength
            );
        }
    } else {
        info!("voice chat is off");
    }

    let started = Instant::now();
    let mut session = Session::new(started);
    session.set_wall_clock(started, server_loop::wall_unix_now());
    session.set_client_files_port(files_port);
    session.set_control_port(control_port);
    session.set_operators(cfg.operators.clone());
    session.set_voice(cfg.voice_enabled);
    session.set_voice_distance(f32::from(cfg.voice_distance));
    session.set_voice_occlusion(if cfg.voice_occlusion {
        cfg.voice_occlusion_strength
    } else {
        0
    });
    for operator in &cfg.operators {
        info!(
            "operator '{}' acts with the roles: {}",
            operator.name,
            operator.roles.join(", ")
        );
    }
    session.set_max_players(cfg.max_players);
    session.set_max_connections_per_ip(cfg.max_connections_per_ip);
    session.set_connection_attempts_per_minute(cfg.connection_attempts_per_minute);
    session.set_limit_local_connections(cfg.limit_local_connections);
    session.set_password(cfg.password.clone());
    session.set_auth(
        cfg.auth_resource
            .as_ref()
            .map(|_| Duration::from_secs(u64::from(cfg.auth_timeout_seconds))),
    );
    session.set_auth_providers(cfg.auth_providers.clone());
    for provider in &cfg.auth_providers {
        info!("auth provider '{}' at {}", provider.id, provider.origin);
    }

    // An unreadable ban file prevents the server from starting: an empty list would let every banned address
    // back in.
    let ban_file = server_dir.join(BAN_FILE);
    match BanList::load(&ban_file) {
        Ok(bans) => {
            info!("ban list: {}", ban_file.display());
            session.set_bans(bans);
        }
        Err(e) => {
            error!("ban list unreadable: {e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    }
    // An unreadable role file prevents the server from starting: an empty list would drop every role on the next write,
    // and a file of another auth resource's accounts would give roles to whoever that resource names by the same keys.
    let role_file = server_dir.join(ROLE_FILE);
    match RoleStore::load(&role_file, cfg.auth_resource.as_deref(), &cfg.roles) {
        Ok(store) => {
            info!(
                "role list: {} ({} role(s) defined, {} held)",
                role_file.display(),
                cfg.roles.iter().count(),
                store.assignments().len()
            );
            session.set_roles(RoleBook {
                set: cfg.roles.clone(),
                store,
            });
        }
        Err(e) => {
            error!("role list unreadable: {e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    }
    // The players pinned this key: a new one would lock them all out, so only a missing file makes one.
    let identity_file = server_dir.join(IDENTITY_FILE);
    let rotations = match Identity::load_or_create(&identity_file) {
        Ok(identity) => {
            info!(
                "server identity {} (key {}): {}",
                identity.fingerprint(),
                identity.public_key_hex(),
                identity_file.display()
            );
            // How the identity came to this key: launchers that remember an earlier one follow the statements.
            let rotations = identity::load_rotations(&server_dir.join(ROTATION_FILE), &identity.public_key());
            session.set_identity(identity);
            rotations
        }
        Err(e) => Err(e),
    };
    let rotations = match rotations {
        Ok(rotations) => {
            if !rotations.is_empty() {
                info!("the identity key was rotated {} time(s)", rotations.len());
            }
            rotations
        }
        Err(e) => {
            error!("server identity: {e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    };
    let mut resources = ResourceHost::new();
    match &cfg.auth_resource {
        Some(name) => info!("auth resource '{name}': it decides who gets in"),
        None => info!("no auth resource: everyone joins as a guest"),
    }
    resources.set_auth_resource(cfg.auth_resource.clone());
    resources.set_server_details(cfg.name.clone(), cfg.max_players);
    resources.set_settings_file(config_file);
    resources.set_slow_lua_call(
        (cfg.metrics_slow_lua_call_ms > 0).then(|| Duration::from_millis(u64::from(cfg.metrics_slow_lua_call_ms))),
    );
    // Compiled model images (ADR 0074), kept next to `resources` so a restart does not compress them again.
    resources.set_image_cache(server_dir.join("cache").join("images"));
    // Resource storage (ADR 0054): one SQLite file per resource next to `resources`, or the database server the config
    // names (PostgreSQL: ADR 0069, MySQL and MariaDB: ADR 0070), checked before any resource starts.
    let (storage, storage_answers) = match &cfg.storage {
        StorageBackend::Sqlite => dlmp_server::storage::Storage::new(server_dir.join("data")),
        StorageBackend::Postgres(database) | StorageBackend::Mysql(database) => {
            let mut database = database.clone();
            if let dlmp_server::storage::StorageTls::Verify(ca_file) = &mut database.tls {
                *ca_file = server_dir.join(&*ca_file);
            }
            let (shown, open): (_, fn(_) -> _) = match &cfg.storage {
                StorageBackend::Postgres(_) => ("PostgreSQL", dlmp_server::storage::Storage::postgres),
                _ => ("MySQL or MariaDB", dlmp_server::storage::Storage::mysql),
            };
            info!(
                "storage: {shown} database '{}' at {}:{} as '{}'",
                database.database, database.host, database.port, database.user
            );
            match open(database) {
                Ok(storage) => storage,
                Err(e) => {
                    error!("storage: {e}; refusing to start (fail-closed)");
                    std::process::exit(1);
                }
            }
        }
    };
    resources.set_storage(storage);
    // The key that seals what resources store sits next to `resources` too, made on the first start.
    let secrets_file = server_dir.join(dlmp_server::secrets::SECRETS_FILE);
    let secret_answers = match dlmp_server::secrets::Secrets::load_or_create(&secrets_file) {
        Ok((secrets, answers)) => {
            resources.set_secrets(secrets);
            answers
        }
        Err(e) => {
            error!("secrets key: {e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    };
    // Outbound HTTPS of resources (ADR 0076), on a runtime of its own.
    let http_answers = match dlmp_server::fetch::Fetcher::start() {
        Ok((fetcher, answers)) => {
            resources.set_http(fetcher);
            answers
        }
        Err(e) => {
            error!("{e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    };
    // The control channel's certificate is over the identity key, so it starts after the key is known.
    let control_tls = match dlmp_server::control::tls::server_config(session.identity()) {
        Ok(config) => config,
        Err(e) => {
            error!("control channel: {e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    };
    let (control, control_acceptor) = dlmp_server::control::listener::channel(
        control_tls,
        ControlLimits {
            limit_local: cfg.limit_local_connections,
            ..ControlLimits::SERVER
        },
    );
    let files = dlmp_server::http::Acceptor::new(resources.client_store());
    match control_listener {
        None => {
            tokio::spawn(dlmp_server::tcp::serve(http, Some(files), Some(control_acceptor)));
        }
        Some(listener) => {
            tokio::spawn(dlmp_server::tcp::serve(http, Some(files), None));
            tokio::spawn(dlmp_server::tcp::serve(listener, None, Some(control_acceptor)));
        }
    }
    // The game connections present the same certificate, so their listener starts after the key is known too.
    let game = match dlmp_server::transport::listen(
        session.identity(),
        socket,
        GameLimits::server(
            cfg.max_connections_per_ip,
            cfg.connection_attempts_per_minute,
            cfg.limit_local_connections,
        ),
    ) {
        Ok(hub) => hub,
        Err(e) => {
            error!("{e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    };
    // Every configured startup resource must start or the server refuses to run (fail-closed); they are ordered by
    // dependency first, and a missing dependency or a cycle is a boot error too.
    let startup: Vec<&str> = cfg.startup_resources.iter().map(String::as_str).collect();
    let startup_order = match resources.plan_startup(&resources_dir, &startup) {
        Ok(order) => order,
        Err(e) if mode == Mode::Mcp => {
            error!("resource startup planning failed: {e}; no startup resource is started");
            Vec::new()
        }
        Err(e) => {
            error!("resource startup planning failed: {e}; refusing to start (fail-closed)");
            std::process::exit(1);
        }
    };
    let tools_dir = resources_dir.clone();
    let mut server = ServerLoop::new(Parts {
        game,
        session,
        resources,
        config: cfg,
        resources_dir,
        rotations,
        control,
        suppressed_warnings,
        start,
    });
    if mode == Mode::Mcp {
        for dir in &startup_order {
            if let Err(e) = server.start_resources(std::slice::from_ref(dir)) {
                error!("{e}; it stays stopped");
            }
        }
    } else if let Err(e) = server.start_resources(&startup_order) {
        error!("{e}; refusing to start (fail-closed)");
        drop(server); // the storage writes the started resources queued still land
        std::process::exit(1);
    }
    match logs {
        None => {
            server
                .run(Inputs {
                    storage: storage_answers,
                    secrets: secret_answers,
                    http: http_answers,
                    console: BufReader::new(tokio::io::stdin()).lines(),
                    requests: None,
                    stop: Box::pin(stop_signal()),
                })
                .await;
        }
        Some(logs) => {
            let (requests, requests_rx) = tokio::sync::mpsc::unbounded_channel();
            tokio::spawn(mcp::serve(mcp::Tools {
                requests,
                logs,
                resources_dir: tools_dir,
            }));
            server
                .run(Inputs {
                    storage: storage_answers,
                    secrets: secret_answers,
                    http: http_answers,
                    // Standard input carries the MCP messages.
                    console: BufReader::new(tokio::io::empty()).lines(),
                    requests: Some(requests_rx),
                    stop: Box::pin(stop_signal()),
                })
                .await;
        }
    }
}

// Ctrl-C, or SIGTERM on Unix (`docker stop`): a shutdown like the console's. A signal that cannot be watched never fires.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                Ok(()) = tokio::signal::ctrl_c() => return,
                Some(()) = term.recv() => return,
                else => {}
            }
        }
    }
    if tokio::signal::ctrl_c().await.is_err() {
        std::future::pending::<()>().await;
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    // The test runs itself again as a child that installs the hook and panics where `DLMP_PANIC_CHILD` says.
    #[test]
    fn a_panic_on_a_thread_or_a_task_stops_the_server_with_a_log_line() {
        const NAME: &str = "tests::a_panic_on_a_thread_or_a_task_stops_the_server_with_a_log_line";
        if let Some(place) = std::env::var_os("DLMP_PANIC_CHILD") {
            tracing_subscriber::fmt().init();
            super::exit_on_panic();
            if place == "task" {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .expect("runtime");
                let _ = runtime.block_on(async { tokio::spawn(async { panic!("the task failed") }).await });
            } else {
                let _ = std::thread::spawn(|| panic!("the thread failed")).join();
            }
            // Reached only if the process went on after the panic: the parent sees a clean exit.
            return;
        }
        for place in ["thread", "task"] {
            let out = Command::new(std::env::current_exe().expect("the test binary"))
                .args([NAME, "--exact", "--nocapture"])
                .env("DLMP_PANIC_CHILD", place)
                .output()
                .expect("the child runs");
            let log = String::from_utf8_lossy(&out.stdout);
            assert_eq!(out.status.code(), Some(101), "{place}: {log}");
            assert!(
                log.contains(&format!("the {place} failed; the server stops")),
                "{place}: {log}"
            );
        }
    }
}
