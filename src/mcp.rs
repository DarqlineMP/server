//! `darqlinemp-server mcp`: the developer server with a Model Context Protocol server on standard input and output, for
//! coding agents that write resources. Messages are JSON-RPC 2.0, one per line. The tools run console lines on the
//! server, read its log, and run the developer kit's headless tests and map check. See docs/guides/agents.md.

use std::path::PathBuf;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;
use tracing::Level;

use dlmp_server::devkit::logs::LogBuffer;
use dlmp_server::devkit::{map_check, runner};
use dlmp_server::server_loop::ConsoleRequest;

/// The protocol revisions this server speaks; the first is offered to a client that asks for another.
const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// The log lines the server keeps for the `logs` tool.
pub const LOG_LINES: usize = 10_000;
const DEFAULT_LOG_LIMIT: u64 = 200;
const MAX_LOG_LIMIT: u64 = 2000;

const INSTRUCTIONS: &str = "A DarqlineMP developer server runs in this process with the resources of its server folder. \
Edit a resource's files, then start it with the `resource` tool, or reload it once it runs: a failed start answers \
with the Lua error and its file:line. Read `logs` with `script_errors` to see errors raised later by handlers, timers and commands. `run_tests` runs \
a resource's tests/*.lua headless, with virtual players and no game; `check_map` checks its map documents. Game clients \
on this computer can join this server at the same time; it listens on 127.0.0.1 only.";

/// What the tools reach: the server's console, its log, and the installed resources.
pub struct Tools {
    pub requests: UnboundedSender<ConsoleRequest>,
    pub logs: LogBuffer,
    pub resources_dir: PathBuf,
}

/// Answers the client until it closes standard input, then stops the server: the developer server lives as long as its
/// client.
pub async fn serve(tools: Tools) {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let Some(response) = handle(&tools, &line).await else {
            continue;
        };
        let mut text = response.to_string();
        text.push('\n');
        if out.write_all(text.as_bytes()).await.is_err() || out.flush().await.is_err() {
            break;
        }
    }
    let (reply, _) = oneshot::channel();
    let _ = tools.requests.send(ConsoleRequest {
        line: "shutdown the MCP client closed its connection".to_string(),
        reply,
    });
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

// The response to one message; None for a notification, which gets none.
async fn handle(tools: &Tools, line: &str) -> Option<Value> {
    let message: Value = match serde_json::from_str(line) {
        Ok(message) => message,
        Err(e) => return Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
    };
    let id = message.get("id").cloned()?;
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return Some(error(id, -32600, "not a request"));
    };
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_list() })),
        "tools/call" => call(tools, &params).await,
        _ => Err((-32601, format!("unknown method '{method}'"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => error(id, code, &message),
    })
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked
        .filter(|v| PROTOCOL_VERSIONS.contains(v))
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "darqlinemp-server", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn tool_list() -> Value {
    let resource = json!({ "type": "string", "description": "The resource's folder name under resources/." });
    json!([
        {
            "name": "status",
            "description": "The server's name, ports, players and running resources.",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "console",
            "description": "Runs one server console line and returns its answer: `help` lists the commands, \
                            `players`, `kick`, a console command of a resource and the rest work as on the console.",
            "inputSchema": {
                "type": "object",
                "properties": { "command": { "type": "string", "description": "The console line." } },
                "required": ["command"],
            },
        },
        {
            "name": "resource",
            "description": "Lists the installed resources, or starts, stops or reloads one. A start or reload \
                            answers once the resource runs, or with the error that stopped it, Lua errors with \
                            their file:line. `reload_models` compiles the models of a running resource again and \
                            puts those whose files changed in place, keeping the resource and what stands as its \
                            models; it answers with the models that changed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "start", "stop", "reload", "reload_models"] },
                    "name": resource,
                },
                "required": ["action"],
            },
        },
        {
            "name": "logs",
            "description": "The server log after line `after`, oldest first, ending with the number of the last \
                            line: pass it as `after` next time to read only what is new. A Lua error that escaped \
                            a resource's handler, timer or command is a script error (`script_errors` shows only \
                            those); every warning or error that names a script line, a failed start too, ends with \
                            its file:line.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "after": { "type": "integer", "minimum": 0, "description": "Lines after this number; 0 for all kept." },
                    "level": { "type": "string", "enum": ["info", "warn", "error"], "description": "The least severe level shown; info by default." },
                    "script_errors": { "type": "boolean", "description": "Only the Lua errors of resources." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LOG_LIMIT, "description": "The most recent lines shown, 200 by default." },
                },
            },
        },
        {
            "name": "run_tests",
            "description": "Runs the headless tests in the resource's tests/*.lua: each test gets a fresh world with \
                            the resource and its dependencies started and virtual players, no game. A test fails \
                            on its own error or on a Lua error of a resource; the report gives file:line and the \
                            failed test's log.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resource": resource,
                    "filter": { "type": "string", "description": "Only the tests whose names contain this text." },
                },
                "required": ["resource"],
            },
        },
        {
            "name": "check_map",
            "description": "Checks the resource's map documents (maps/<name>.toml) as dlmp.load_map would: the \
                            schema, the limits, the ids the document refers to (parents, checkpoints, scenario \
                            rules) and the resource models its objects use.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resource": resource,
                    "map": { "type": "string", "description": "One map by name; every map by default." },
                },
                "required": ["resource"],
            },
        },
    ])
}

fn text_result(text: String, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

fn string_arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, (i64, String)> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| (-32602, format!("the argument '{name}' must be a string")))
}

async fn call(tools: &Tools, params: &Value) -> Result<Value, (i64, String)> {
    let name = string_arg(params, "name")?;
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    match name {
        "status" => Ok(console(tools, "status".to_string()).await),
        "console" => Ok(console(tools, string_arg(&args, "command")?.to_string()).await),
        "resource" => {
            let action = string_arg(&args, "action")?;
            let line = match (action, args.get("name").and_then(Value::as_str)) {
                ("list", _) => "resource list".to_string(),
                ("start" | "stop" | "reload" | "reload_models", Some(resource)) => {
                    format!("resource {action} {resource}")
                }
                ("start" | "stop" | "reload" | "reload_models", None) => {
                    return Err((-32602, format!("resource {action} needs a name")));
                }
                _ => return Err((-32602, format!("unknown action '{action}'"))),
            };
            Ok(console(tools, line).await)
        }
        "logs" => Ok(logs(tools, &args)),
        "run_tests" => {
            let resource = string_arg(&args, "resource")?.to_string();
            let filter = args.get("filter").and_then(Value::as_str).map(str::to_string);
            let root = tools.resources_dir.clone();
            let ran = tokio::task::spawn_blocking(move || runner::run(&root, &resource, filter.as_deref())).await;
            Ok(match ran {
                Ok(Ok(report)) => text_result(report.text(), false),
                Ok(Err(e)) => text_result(e, true),
                Err(e) => text_result(format!("the test run failed: {e}"), true),
            })
        }
        "check_map" => {
            let resource = string_arg(&args, "resource")?;
            let map = args.get("map").and_then(Value::as_str);
            Ok(match map_check::check(&tools.resources_dir, resource, map) {
                Ok(checks) => text_result(map_check::text(resource, &checks), false),
                Err(e) => text_result(e, true),
            })
        }
        _ => Err((-32602, format!("unknown tool '{name}'"))),
    }
}

async fn console(tools: &Tools, line: String) -> Value {
    let (reply, answer) = oneshot::channel();
    if tools.requests.send(ConsoleRequest { line, reply }).is_err() {
        return text_result("the server has stopped".to_string(), true);
    }
    match answer.await {
        Ok(reply) if reply.text.is_empty() => text_result("(no output)".to_string(), !reply.ok),
        Ok(reply) => text_result(reply.text, !reply.ok),
        Err(_) => text_result("the server stopped before it answered".to_string(), true),
    }
}

fn logs(tools: &Tools, args: &Value) -> Value {
    let after = args.get("after").and_then(Value::as_u64).unwrap_or(0);
    let least = match args.get("level").and_then(Value::as_str) {
        Some("error") => Level::ERROR,
        Some("warn") => Level::WARN,
        _ => Level::INFO,
    };
    let script_errors = args.get("script_errors").and_then(Value::as_bool).unwrap_or(false);
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_LOG_LIMIT)
        .clamp(1, MAX_LOG_LIMIT) as usize;
    let (lines, last) = tools.logs.after(after);
    let lines: Vec<_> = lines
        .into_iter()
        .filter(|l| l.level <= least && (!script_errors || l.is_script_error()))
        .collect();
    let mut text = String::new();
    if lines.len() > limit {
        text.push_str(&format!("({} earlier lines left out)\n", lines.len() - limit));
    }
    for line in &lines[lines.len().saturating_sub(limit)..] {
        text.push_str(&format!("#{} {} {}: {}", line.seq, line.level, line.target, line.text));
        if line.level <= Level::WARN
            && let Some((file, at)) = line.script_location()
        {
            text.push_str(&format!(" (at {file}:{at})"));
        }
        text.push('\n');
    }
    text.push_str(&format!("last={last}"));
    text_result(text, false)
}
