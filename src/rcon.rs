//! The remote console client and the operator token generator, as subcommands of the server binary:
//! `darqlinemp-server rcon <host:port> <server-key> <operator> [command ...]` and
//! `darqlinemp-server operator-token [name]`. See docs/server/remote-console.md.

use std::io::{BufRead, Write};
use std::net::ToSocketAddrs;
use std::time::Duration;

use dlmp_control::client::{Connection, Error};
use dlmp_control::wire::{
    ClientFrame, Consumer, OPERATOR_SESSION_LEN, OPERATOR_TOKEN_LEN, OPERATOR_VERSION, OpenRefusal, OperatorOutcome,
    OperatorReply, OperatorRequest, Role, ServerFrame, Status, VERSION, operator_line_ok, operator_name_ok,
};
use sha2::{Digest, Sha256};

/// The environment variable the console client reads the operator's token from, so it stays out of the process list.
pub const TOKEN_ENV: &str = "DARQLINEMP_RCON_TOKEN";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The server answers every request within its own limit; this is past it.
const REPLY_TIMEOUT: Duration = Duration::from_secs(40);

const USAGE: &str = "usage: darqlinemp-server rcon <host:port> <server-key-hex> <operator> [command ...]\n\
                     the operator's token is read from the DARQLINEMP_RCON_TOKEN environment variable";

fn hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (byte, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `operator-token [name]`: a new random token and the config entry that admits it. Returns the exit code.
pub fn operator_token(args: &[String]) -> i32 {
    let name = match args {
        [] => "admin",
        [name] if operator_name_ok(name) => name,
        _ => {
            eprintln!("usage: darqlinemp-server operator-token [name]\nthe name is [a-z0-9_-], 1..32 bytes");
            return 2;
        }
    };
    let mut token = [0u8; OPERATOR_TOKEN_LEN];
    if getrandom::fill(&mut token).is_err() {
        eprintln!("no OS randomness for a token");
        return 1;
    }
    println!("Token of the operator '{name}' (shown once; whoever has it acts with the operator's roles):");
    println!("  {}", to_hex(&token));
    println!();
    println!("Add to server.toml and restart the server; the role 'owner' holds every right, so narrow it or name");
    println!("another role from [roles] for an operator who needs less:");
    println!("[roles.owner]");
    println!("rank = 100");
    println!("rights = [\"*\"]");
    println!("grants = [\"*\"]");
    println!();
    println!("[[operators]]");
    println!("name = \"{name}\"");
    println!("token_sha256 = \"{}\"", to_hex(&Sha256::digest(token)));
    println!("roles = [\"owner\"]");
    0
}

struct Console {
    conn: Connection,
    next_id: u32,
}

impl Console {
    // One line to the server and its answer: the text, and whether the command succeeded.
    fn run(&mut self, line: &str) -> Result<(String, bool), String> {
        let request_id = self.next_id;
        self.next_id += 1;
        let request = ClientFrame::Request {
            request_id,
            consumer: Consumer::Operator as u8,
            version: OPERATOR_VERSION,
            body: OperatorRequest { line: line.to_string() }.encode(),
        };
        self.conn.send(&request).map_err(|e| e.to_string())?;
        loop {
            match self.conn.recv().map_err(|e| e.to_string())? {
                ServerFrame::Reply {
                    request_id: id,
                    status,
                    body,
                } if id == request_id => {
                    return match status {
                        Status::Done => {
                            let reply = OperatorReply::decode(&body).ok_or("the server sent an invalid reply")?;
                            let mut text = reply.text;
                            if reply.truncated {
                                text.push_str("\n[the answer was cut]");
                            }
                            Ok((text, reply.outcome == OperatorOutcome::Success))
                        }
                        Status::Forbidden => Ok(("this operator may not run that command".into(), false)),
                        Status::RateLimited | Status::Busy => Ok(("too many commands, try again".into(), false)),
                        Status::Timeout => Ok(("the server did not answer in time".into(), false)),
                        other => Ok((format!("the server refused the request: {other:?}"), false)),
                    };
                }
                ServerFrame::Closed { reason } => return Err(format!("the server closed the console: {reason:?}")),
                _ => {}
            }
        }
    }
}

fn open(target: &str, key: &str, operator: &str) -> Result<Console, String> {
    let key: [u8; 32] = hex(key).ok_or("the server key is 64 hex digits, as the server prints it at start")?;
    if !operator_name_ok(operator) {
        return Err("the operator name is [a-z0-9_-], 1..32 bytes".into());
    }
    let token = std::env::var(TOKEN_ENV).map_err(|_| format!("{TOKEN_ENV} is not set"))?;
    let token: [u8; OPERATOR_TOKEN_LEN] =
        hex(token.trim()).ok_or(format!("{TOKEN_ENV} is not a token (64 hex digits)"))?;
    let addr = target
        .to_socket_addrs()
        .map_err(|e| format!("{target}: {e}"))?
        .next()
        .ok_or(format!("{target}: no address"))?;
    let mut session = [0u8; OPERATOR_SESSION_LEN];
    getrandom::fill(&mut session).map_err(|_| "no OS randomness".to_string())?;

    let mut conn = Connection::connect(addr, &key, CONNECT_TIMEOUT).map_err(|e| match e {
        Error::Tls(e) => format!("{target} is not the server with that key: {e}"),
        e => format!("{target}: {e}"),
    })?;
    conn.set_read_timeout(Some(REPLY_TIMEOUT));
    let role = Role::Operator {
        name: operator.to_string(),
        token,
        session,
    };
    conn.send(&ClientFrame::Open { version: VERSION, role })
        .map_err(|e| e.to_string())?;
    match conn.recv().map_err(|e| e.to_string())? {
        ServerFrame::OpenOk { last_request_id, .. } => Ok(Console {
            conn,
            next_id: last_request_id + 1,
        }),
        ServerFrame::OpenReject {
            reason: OpenRefusal::Version,
            version,
        } => Err(format!(
            "the server speaks control channel version {version}, this client {VERSION}"
        )),
        ServerFrame::OpenReject {
            reason: OpenRefusal::Busy,
            ..
        } => Err("the server is busy or this address made too many failed attempts; try again in a minute".into()),
        ServerFrame::OpenReject { .. } => Err("the server refused the operator name or token".into()),
        _ => Err("the server sent an invalid answer".into()),
    }
}

/// `rcon <host:port> <server-key-hex> <operator> [command ...]`: one command when given, else a console that reads
/// lines until the input ends. Returns the exit code: 0 when the (last) command succeeded.
pub fn run(args: &[String]) -> i32 {
    let [target, key, operator, command @ ..] = args else {
        eprintln!("{USAGE}");
        return 2;
    };
    let mut console = match open(target, key, operator) {
        Ok(console) => console,
        Err(e) => {
            eprintln!("rcon: {e}");
            return 1;
        }
    };
    let mut run = |line: &str| -> Option<bool> {
        if !operator_line_ok(line) {
            eprintln!("rcon: a command is 1..1024 bytes without control characters");
            return Some(false);
        }
        match console.run(line) {
            Ok((text, ok)) => {
                if !text.is_empty() {
                    println!("{}", text.trim_end_matches('\n'));
                }
                Some(ok)
            }
            Err(e) => {
                eprintln!("rcon: {e}");
                None
            }
        }
    };
    if !command.is_empty() {
        return match run(&command.join(" ")) {
            Some(true) => 0,
            _ => 1,
        };
    }
    let mut last = true;
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match run(line) {
            Some(ok) => last = ok,
            None => return 1,
        }
        let _ = std::io::stdout().flush();
    }
    i32::from(!last)
}
