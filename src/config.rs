//! Server config: `server.toml` next to `resources/`, read once at start. A value comes from the command line, else a
//! `DARQLINEMP_*` environment variable, else the file, else the built-in default. Any invalid value prevents the
//! server from starting; nothing silently falls back to its default.

mod storage;

pub use storage::StorageBackend;

use crate::control::Operator;
use crate::roles::{RoleDef, RoleSet};
use crate::web_auth::{MAX_PROVIDERS, Provider};
use std::collections::BTreeMap;
use std::path::{Component, Path};

use serde::Deserialize;

use crate::handshake::{CONNECTION_ATTEMPTS_PER_MINUTE, MAX_CONNECTION_ATTEMPTS_PER_MINUTE};
use crate::protocol::{LANGUAGE_LEN, WEBSITE_LEN};
use crate::roster::{MAX_CONNECTIONS_PER_IP, MAX_PLAYERS};
use crate::text::{is_format_char, password_ok};

/// The config file name, looked up next to `resources/`.
pub const CONFIG_FILE: &str = "server.toml";

/// The game port when nothing sets one.
pub const DEFAULT_GAME_PORT: u16 = 23277;

// Bytes, not characters: a server list or query field has a byte budget.
const MAX_NAME_BYTES: usize = 64;

const ENV_NAME: &str = "DARQLINEMP_NAME";
const ENV_MAX_PLAYERS: &str = "DARQLINEMP_MAX_PLAYERS";
const ENV_PASSWORD: &str = "DARQLINEMP_PASSWORD";
const ENV_LANGUAGE: &str = "DARQLINEMP_LANGUAGE";
const ENV_WEBSITE: &str = "DARQLINEMP_WEBSITE";
const ENV_DISCORD: &str = "DARQLINEMP_DISCORD";
const ENV_GAME_PORT: &str = "DARQLINEMP_NETWORK_GAME_PORT";
const ENV_CLIENT_FILES_PORT: &str = "DARQLINEMP_NETWORK_CLIENT_FILES_PORT";
const ENV_CONTROL_PORT: &str = "DARQLINEMP_NETWORK_CONTROL_PORT";
const ENV_MAX_CONNECTIONS_PER_IP: &str = "DARQLINEMP_NETWORK_MAX_CONNECTIONS_PER_IP";
const ENV_CONNECTION_ATTEMPTS_PER_MINUTE: &str = "DARQLINEMP_NETWORK_CONNECTION_ATTEMPTS_PER_MINUTE";
const ENV_LIMIT_LOCAL_CONNECTIONS: &str = "DARQLINEMP_NETWORK_LIMIT_LOCAL_CONNECTIONS";
// A comma-separated list; an empty value is an empty list.
const ENV_STARTUP: &str = "DARQLINEMP_RESOURCES_STARTUP";
// An empty value is no auth resource (guest).
const ENV_AUTH_RESOURCE: &str = "DARQLINEMP_AUTH_RESOURCE";
const ENV_AUTH_TIMEOUT: &str = "DARQLINEMP_AUTH_TIMEOUT_SECONDS";
const ENV_VOICE_ENABLED: &str = "DARQLINEMP_VOICE_ENABLED";
const ENV_VOICE_DISTANCE: &str = "DARQLINEMP_VOICE_DISTANCE";
const ENV_VOICE_OCCLUSION: &str = "DARQLINEMP_VOICE_OCCLUSION";
const ENV_VOICE_OCCLUSION_STRENGTH: &str = "DARQLINEMP_VOICE_OCCLUSION_STRENGTH";
const ENV_METRICS_INTERVAL: &str = "DARQLINEMP_METRICS_LOG_INTERVAL_SECONDS";
const METRICS_INTERVAL_MAX: u32 = 3600;
const ENV_SLOW_LUA_CALL: &str = "DARQLINEMP_METRICS_SLOW_LUA_CALL_MS";
const DEFAULT_SLOW_LUA_CALL_MS: u32 = 50;
// The time limit of a call: a slower one is stopped, with an error of its own.
const SLOW_LUA_CALL_MAX_MS: u32 = 1000;
/// Operators the config may name.
pub const MAX_OPERATORS: usize = 16;

/// How far a voice carries when nothing sets a distance, world units.
pub const DEFAULT_VOICE_DISTANCE: u16 = 40;
const VOICE_DISTANCE_RANGE: std::ops::RangeInclusive<u16> = 5..=200;
/// How strongly a voice behind an obstacle is muffled when nothing sets it, in percent.
pub const DEFAULT_VOICE_OCCLUSION_STRENGTH: u8 = 80;
const VOICE_OCCLUSION_STRENGTH_RANGE: std::ops::RangeInclusive<u8> = 10..=100;

/// The time a connection may wait for the auth resource's decision when nothing sets one.
pub const DEFAULT_AUTH_TIMEOUT_SECONDS: u32 = 120;
const AUTH_TIMEOUT_RANGE: std::ops::RangeInclusive<u32> = 10..=600;

/// The resolved launch parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// The server's display name.
    pub name: String,
    /// Slots a connection may take, `1..=MAX_PLAYERS`.
    pub max_players: usize,
    /// What a new connection must prove it knows; None (an empty value) lets everyone in.
    pub password: Option<String>,
    /// The languages spoken on the server, for the server list; empty when unset.
    pub language: String,
    /// The server's website, an `https://` link for the server list; empty when unset.
    pub website: String,
    /// The server's Discord invite link for the server list; empty when unset.
    pub discord: String,
    /// The UDP port of the game.
    pub game_port: u16,
    /// The TCP port of the resource client files; None serves them on the game's port number.
    pub client_files_port: Option<u16>,
    /// The TCP port of the secure control channel; None serves it on the game's port number.
    pub control_port: Option<u16>,
    /// Who may run console commands over the control channel, with their roles.
    pub operators: Vec<Operator>,
    /// The roles players and operators hold (ADR 0132), with what `includes` adds.
    pub roles: RoleSet,
    /// Connections one address may hold, `1..=MAX_PLAYERS`; loopback is exempt unless `limit_local_connections`.
    pub max_connections_per_ip: usize,
    /// New connections one address may try per minute after the first few, `1..=6000`; loopback is exempt unless
    /// `limit_local_connections`.
    pub connection_attempts_per_minute: u32,
    /// Connections from this machine (loopback) get the limits of any other address: a server behind a tunnel or a
    /// proxy on the same machine sees every player there.
    pub limit_local_connections: bool,
    /// Resources started at boot; the order among them follows their dependencies.
    pub startup_resources: Vec<String>,
    /// The resources `[resources.settings]` gives values of their settings to; each start of one reads its table again
    /// (`resource_settings`, ADR 0130).
    pub resources_with_settings: Vec<String>,
    /// The resource that decides who gets in, one of `startup_resources`; None lets everyone in as a guest (ADR 0052).
    pub auth_resource: Option<String>,
    /// Seconds a connection may wait for the auth resource's decision.
    pub auth_timeout_seconds: u32,
    /// The auth sites the auth resource's login screen may reach and whose JWTs the core takes (ADR 0055).
    pub auth_providers: Vec<Provider>,
    /// Whether the server relays voice chat, on the game connection.
    pub voice_enabled: bool,
    /// How far a voice carries, world units.
    pub voice_distance: u16,
    /// Whether players hear a voice behind an obstacle or in a closed car muffled.
    pub voice_occlusion: bool,
    /// How strongly such a voice is muffled, in percent.
    pub voice_occlusion_strength: u8,
    /// Seconds between the performance report lines in the log; 0 writes none.
    pub metrics_log_interval_seconds: u32,
    /// Milliseconds of its own time past which a call into a resource's Lua is logged; 0 logs none.
    pub metrics_slow_lua_call_ms: u32,
    /// Where resource storage lives; a relative `ca_file` is relative to the server's folder.
    pub storage: StorageBackend,
}

impl ServerConfig {
    /// The TCP port the client files are served on and `ServerHello` announces.
    pub fn client_files_port(&self) -> u16 {
        self.client_files_port.unwrap_or(self.game_port)
    }

    /// The TCP port the secure control channel is served on and `ServerHello` announces.
    pub fn control_port(&self) -> u16 {
        self.control_port.unwrap_or(self.game_port)
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            name: "DarqlineMP server".into(),
            max_players: MAX_PLAYERS,
            password: None,
            language: String::new(),
            website: String::new(),
            discord: String::new(),
            game_port: DEFAULT_GAME_PORT,
            client_files_port: None,
            control_port: None,
            operators: Vec::new(),
            roles: RoleSet::default(),
            max_connections_per_ip: MAX_CONNECTIONS_PER_IP,
            connection_attempts_per_minute: CONNECTION_ATTEMPTS_PER_MINUTE,
            limit_local_connections: false,
            startup_resources: vec!["accounts".into(), "demo".into()],
            resources_with_settings: Vec::new(),
            auth_resource: None,
            auth_timeout_seconds: DEFAULT_AUTH_TIMEOUT_SECONDS,
            auth_providers: Vec::new(),
            voice_enabled: true,
            voice_distance: DEFAULT_VOICE_DISTANCE,
            voice_occlusion: true,
            voice_occlusion_strength: DEFAULT_VOICE_OCCLUSION_STRENGTH,
            metrics_log_interval_seconds: 0,
            metrics_slow_lua_call_ms: DEFAULT_SLOW_LUA_CALL_MS,
            storage: StorageBackend::Sqlite,
        }
    }
}

/// Values given on the command line, over every other source.
#[derive(Debug, Default, Clone, Copy)]
pub struct Overrides {
    pub game_port: Option<u16>,
    pub client_files_port: Option<u16>,
}

/// A loaded config and whether the file was there.
#[derive(Debug)]
pub struct Loaded {
    pub config: ServerConfig,
    pub file_found: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct File {
    name: Option<String>,
    max_players: Option<usize>,
    #[serde(default, deserialize_with = "secret")]
    password: Option<String>,
    language: Option<String>,
    website: Option<String>,
    discord: Option<String>,
    #[serde(default)]
    network: NetworkTable,
    #[serde(default)]
    resources: ResourcesTable,
    #[serde(default)]
    auth: AuthTable,
    #[serde(default)]
    voice: VoiceTable,
    #[serde(default)]
    metrics: MetricsTable,
    #[serde(default)]
    operators: Vec<OperatorTable>,
    #[serde(default)]
    roles: BTreeMap<String, RoleTable>,
    #[serde(default)]
    storage: storage::StorageTable,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct VoiceTable {
    enabled: Option<bool>,
    distance: Option<u16>,
    occlusion: Option<bool>,
    occlusion_strength: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OperatorTable {
    name: String,
    token_sha256: String,
    #[serde(default)]
    roles: Vec<String>,
    // Replaced by `roles`; read only to name the replacement.
    allow: Option<toml::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleTable {
    rank: Option<i64>,
    #[serde(default)]
    rights: Vec<String>,
    #[serde(default)]
    includes: Vec<String>,
    #[serde(default)]
    grants: Vec<String>,
    #[serde(default)]
    confirm: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct MetricsTable {
    log_interval_seconds: Option<u32>,
    slow_lua_call_ms: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NetworkTable {
    game_port: Option<u16>,
    client_files_port: Option<u16>,
    control_port: Option<u16>,
    max_connections_per_ip: Option<usize>,
    connection_attempts_per_minute: Option<u32>,
    limit_local_connections: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ResourcesTable {
    startup: Option<Vec<String>>,
    /// The operator's values of resource settings, a table per resource; the resource checks them when it starts.
    #[serde(default)]
    settings: BTreeMap<String, toml::Table>,
}

// What a resource's start reads of the file again: its own table of `[resources.settings]`, so a change elsewhere, other
// resources' tables included, still waits for the next server start or for their own starts.
#[derive(Deserialize)]
struct SettingsFile {
    #[serde(default)]
    resources: SettingsResources,
}

#[derive(Deserialize, Default)]
struct SettingsResources {
    #[serde(default)]
    settings: toml::Table,
}

/// The operator's values of the settings of resource `resource` (ADR 0130): its `[resources.settings.<resource>]` table of
/// the config file at `path`, read again at every start of the resource, so `resource reload` applies a change without a
/// server restart. The rest of the file, other resources' tables included, is not checked here. A missing file or table
/// is no values.
pub fn resource_settings(path: &Path, resource: &str) -> Result<Option<toml::Table>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let mut file: SettingsFile =
        toml::from_str(&text).map_err(|e| format!("{}: {}", path.display(), parse_error(&text, &e)))?;
    match file.resources.settings.remove(resource) {
        None => Ok(None),
        Some(toml::Value::Table(values)) => Ok(Some(values)),
        Some(other) => Err(format!(
            "{}: resources.settings.{resource} must be a table, not {}",
            path.display(),
            other.type_str()
        )),
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct AuthTable {
    resource: Option<String>,
    timeout_seconds: Option<u32>,
    #[serde(default)]
    providers: Vec<ProviderTable>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderTable {
    id: String,
    origin: String,
    public_key: String,
}

/// Reads one environment variable; a value that is not UTF-8 is an error, not an absent variable.
pub fn process_env(key: &str) -> Result<Option<String>, String> {
    match std::env::var(key) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!("{key}: the value is not UTF-8")),
    }
}

/// Loads the config at `path`: a missing file leaves the defaults; `env` reads one variable.
pub fn load(
    path: &Path,
    env: &dyn Fn(&str) -> Result<Option<String>, String>,
    overrides: Overrides,
) -> Result<Loaded, String> {
    let (text, file_found) = match std::fs::read_to_string(path) {
        Ok(text) => (text, true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), false),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let config = resolve(&text, &path.display().to_string(), env, overrides)?;
    Ok(Loaded { config, file_found })
}

// Layers the sources over the defaults, lowest first; `file` names the file in errors.
fn parse_bool(name: &str, value: &str) -> Result<bool, String> {
    match value.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("{name}: '{value}' is neither true nor false")),
    }
}

fn resolve(
    text: &str,
    file: &str,
    env: &dyn Fn(&str) -> Result<Option<String>, String>,
    overrides: Overrides,
) -> Result<ServerConfig, String> {
    let mut config = ServerConfig::default();
    let storage = apply_file(&mut config, text).map_err(|e| format!("{file}: {e}"))?;
    apply_env(&mut config, env)?;
    config.storage = storage::resolve(storage, env)?;
    if let Some(port) = overrides.game_port {
        config.game_port = check_port(port).map_err(|e| format!("command line: {e}"))?;
    }
    if let Some(port) = overrides.client_files_port {
        config.client_files_port = Some(check_port(port).map_err(|e| format!("command line: {e}"))?);
    }
    if !config.auth_providers.is_empty() && config.auth_resource.is_none() {
        return Err("auth.providers: no auth.resource shows a login screen that could use them".into());
    }
    // Over the layered values: the file may name the resource and env change the startup list, or the other way round.
    if let Some(name) = &config.auth_resource
        && !config.startup_resources.contains(name)
    {
        return Err(format!(
            "auth.resource: '{name}' is not in resources.startup, so nobody could ever get in"
        ));
    }
    Ok(config)
}

/// A parse error by its line and column, without the source line the error's own text quotes: it may hold a password.
fn parse_error(text: &str, e: &toml::de::Error) -> String {
    let Some(span) = e.span() else {
        return e.message().to_string();
    };
    let before = &text[..span.start];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    format!(
        "line {}, column {}: {}",
        before.matches('\n').count() + 1,
        before[line_start..].chars().count() + 1,
        e.message()
    )
}

/// A password from the file. A value of another type fails without the value in the error, which reaches the log:
/// serde's own type error quotes it.
pub(crate) fn secret<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    match toml::Value::deserialize(d)? {
        toml::Value::String(password) => Ok(Some(password)),
        _ => Err(serde::de::Error::custom("a password must be a string")),
    }
}

// The `[storage]` table is resolved with its variables, key by key.
fn apply_file(config: &mut ServerConfig, text: &str) -> Result<storage::StorageTable, String> {
    let file: File = toml::from_str(text).map_err(|e| parse_error(text, &e))?;
    if let Some(name) = file.name {
        config.name = check_name(name).map_err(|e| format!("name: {e}"))?;
    }
    if let Some(max) = file.max_players {
        config.max_players = check_max_players(max).map_err(|e| format!("max_players: {e}"))?;
    }
    if let Some(password) = file.password {
        config.password = check_password(password).map_err(|e| format!("password: {e}"))?;
    }
    if let Some(language) = file.language {
        config.language = check_language(language).map_err(|e| format!("language: {e}"))?;
    }
    if let Some(website) = file.website {
        config.website = check_website(website).map_err(|e| format!("website: {e}"))?;
    }
    if let Some(discord) = file.discord {
        config.discord = check_discord(discord).map_err(|e| format!("discord: {e}"))?;
    }
    if let Some(port) = file.network.game_port {
        config.game_port = check_port(port).map_err(|e| format!("network.game_port: {e}"))?;
    }
    if let Some(port) = file.network.client_files_port {
        config.client_files_port = Some(check_port(port).map_err(|e| format!("network.client_files_port: {e}"))?);
    }
    if let Some(port) = file.network.control_port {
        config.control_port = Some(check_port(port).map_err(|e| format!("network.control_port: {e}"))?);
    }
    if let Some(max) = file.network.max_connections_per_ip {
        config.max_connections_per_ip =
            check_max_players(max).map_err(|e| format!("network.max_connections_per_ip: {e}"))?;
    }
    if let Some(rate) = file.network.connection_attempts_per_minute {
        config.connection_attempts_per_minute =
            check_attempt_rate(rate).map_err(|e| format!("network.connection_attempts_per_minute: {e}"))?;
    }
    if let Some(limit) = file.network.limit_local_connections {
        config.limit_local_connections = limit;
    }
    if let Some(startup) = file.resources.startup {
        config.startup_resources = check_startup(startup).map_err(|e| format!("resources.startup: {e}"))?;
    }
    for name in file.resources.settings.keys() {
        check_resource_name(name).map_err(|e| format!("resources.settings: {e}"))?;
    }
    config.resources_with_settings = file.resources.settings.into_keys().collect();
    if let Some(name) = file.auth.resource {
        config.auth_resource = check_auth_resource(name).map_err(|e| format!("auth.resource: {e}"))?;
    }
    if let Some(seconds) = file.auth.timeout_seconds {
        config.auth_timeout_seconds = check_auth_timeout(seconds).map_err(|e| format!("auth.timeout_seconds: {e}"))?;
    }
    config.auth_providers = check_providers(file.auth.providers).map_err(|e| format!("auth.providers: {e}"))?;
    let roles = file
        .roles
        .into_iter()
        .map(|(name, t)| RoleDef {
            name,
            rank: t.rank,
            rights: t.rights,
            includes: t.includes,
            grants: t.grants,
            confirm: t.confirm,
        })
        .collect();
    config.roles = RoleSet::resolve(roles).map_err(|e| format!("roles: {e}"))?;
    config.operators = check_operators(file.operators, &config.roles).map_err(|e| format!("operators: {e}"))?;
    if let Some(enabled) = file.voice.enabled {
        config.voice_enabled = enabled;
    }
    if let Some(distance) = file.voice.distance {
        config.voice_distance = check_voice_distance(distance).map_err(|e| format!("voice.distance: {e}"))?;
    }
    if let Some(occlusion) = file.voice.occlusion {
        config.voice_occlusion = occlusion;
    }
    if let Some(strength) = file.voice.occlusion_strength {
        config.voice_occlusion_strength =
            check_voice_occlusion_strength(strength).map_err(|e| format!("voice.occlusion_strength: {e}"))?;
    }
    if let Some(seconds) = file.metrics.log_interval_seconds {
        config.metrics_log_interval_seconds =
            check_metrics_interval(seconds).map_err(|e| format!("metrics.log_interval_seconds: {e}"))?;
    }
    if let Some(ms) = file.metrics.slow_lua_call_ms {
        config.metrics_slow_lua_call_ms =
            check_slow_lua_call(ms).map_err(|e| format!("metrics.slow_lua_call_ms: {e}"))?;
    }
    Ok(file.storage)
}

fn check_providers(tables: Vec<ProviderTable>) -> Result<Vec<Provider>, String> {
    if tables.len() > MAX_PROVIDERS {
        return Err(format!("at most {MAX_PROVIDERS} providers"));
    }
    let mut providers: Vec<Provider> = Vec::with_capacity(tables.len());
    for t in tables {
        let provider = Provider::new(&t.id, &t.origin, &t.public_key)?;
        if providers
            .iter()
            .any(|p| p.id == provider.id || p.origin == provider.origin)
        {
            return Err(format!("'{}' repeats an id or an origin", provider.id));
        }
        providers.push(provider);
    }
    Ok(providers)
}

fn check_operators(tables: Vec<OperatorTable>, roles: &RoleSet) -> Result<Vec<Operator>, String> {
    if tables.len() > MAX_OPERATORS {
        return Err(format!("at most {MAX_OPERATORS} operators"));
    }
    let mut operators: Vec<Operator> = Vec::with_capacity(tables.len());
    for t in tables {
        if !dlmp_control::wire::operator_name_ok(&t.name) {
            return Err(format!("name '{}' must be [a-z0-9_-], 1..32 bytes", t.name));
        }
        if operators.iter().any(|o| o.name == t.name) {
            return Err(format!("'{}' is listed twice", t.name));
        }
        let token_hash =
            hex32(&t.token_sha256).ok_or_else(|| format!("'{}': token_sha256 must be 64 hex digits", t.name))?;
        if t.allow.is_some() {
            return Err(format!(
                "'{}': allow is no longer read; name the operator's roles from [roles] in roles",
                t.name
            ));
        }
        if t.roles.is_empty() {
            return Err(format!("'{}': roles must name at least one role from [roles]", t.name));
        }
        for (i, role) in t.roles.iter().enumerate() {
            if roles.get(role).is_none() {
                return Err(format!(
                    "'{}': roles names '{role}', which [roles] does not define",
                    t.name
                ));
            }
            if t.roles[..i].contains(role) {
                return Err(format!("'{}': roles lists '{role}' twice", t.name));
            }
        }
        if t.roles
            .iter()
            .filter(|r| roles.get(r).is_some_and(|r| r.rank.is_some()))
            .count()
            > 1
        {
            return Err(format!("'{}': roles names more than one role with a rank", t.name));
        }
        operators.push(Operator {
            name: t.name,
            token_hash,
            roles: t.roles,
        });
    }
    Ok(operators)
}

fn hex32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (byte, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

fn apply_env(config: &mut ServerConfig, env: &dyn Fn(&str) -> Result<Option<String>, String>) -> Result<(), String> {
    if let Some(name) = env(ENV_NAME)? {
        config.name = check_name(name).map_err(|e| format!("{ENV_NAME}: {e}"))?;
    }
    if let Some(value) = env(ENV_MAX_PLAYERS)? {
        let max = parse(&value).map_err(|e| format!("{ENV_MAX_PLAYERS}: {e}"))?;
        config.max_players = check_max_players(max).map_err(|e| format!("{ENV_MAX_PLAYERS}: {e}"))?;
    }
    if let Some(value) = env(ENV_PASSWORD)? {
        config.password = check_password(value).map_err(|e| format!("{ENV_PASSWORD}: {e}"))?;
    }
    if let Some(value) = env(ENV_LANGUAGE)? {
        config.language = check_language(value).map_err(|e| format!("{ENV_LANGUAGE}: {e}"))?;
    }
    if let Some(value) = env(ENV_WEBSITE)? {
        config.website = check_website(value).map_err(|e| format!("{ENV_WEBSITE}: {e}"))?;
    }
    if let Some(value) = env(ENV_DISCORD)? {
        config.discord = check_discord(value).map_err(|e| format!("{ENV_DISCORD}: {e}"))?;
    }
    if let Some(value) = env(ENV_GAME_PORT)? {
        let port = parse(&value).map_err(|e| format!("{ENV_GAME_PORT}: {e}"))?;
        config.game_port = check_port(port).map_err(|e| format!("{ENV_GAME_PORT}: {e}"))?;
    }
    if let Some(value) = env(ENV_CLIENT_FILES_PORT)? {
        let port = parse(&value).map_err(|e| format!("{ENV_CLIENT_FILES_PORT}: {e}"))?;
        config.client_files_port = Some(check_port(port).map_err(|e| format!("{ENV_CLIENT_FILES_PORT}: {e}"))?);
    }
    if let Some(value) = env(ENV_CONTROL_PORT)? {
        let port = parse(&value).map_err(|e| format!("{ENV_CONTROL_PORT}: {e}"))?;
        config.control_port = Some(check_port(port).map_err(|e| format!("{ENV_CONTROL_PORT}: {e}"))?);
    }
    if let Some(value) = env(ENV_MAX_CONNECTIONS_PER_IP)? {
        let max = parse(&value).map_err(|e| format!("{ENV_MAX_CONNECTIONS_PER_IP}: {e}"))?;
        config.max_connections_per_ip =
            check_max_players(max).map_err(|e| format!("{ENV_MAX_CONNECTIONS_PER_IP}: {e}"))?;
    }
    if let Some(value) = env(ENV_CONNECTION_ATTEMPTS_PER_MINUTE)? {
        let rate = parse(&value).map_err(|e| format!("{ENV_CONNECTION_ATTEMPTS_PER_MINUTE}: {e}"))?;
        config.connection_attempts_per_minute =
            check_attempt_rate(rate).map_err(|e| format!("{ENV_CONNECTION_ATTEMPTS_PER_MINUTE}: {e}"))?;
    }
    if let Some(value) = env(ENV_STARTUP)? {
        let names = if value.trim().is_empty() {
            Vec::new()
        } else {
            value.split(',').map(|n| n.trim().to_string()).collect()
        };
        config.startup_resources = check_startup(names).map_err(|e| format!("{ENV_STARTUP}: {e}"))?;
    }
    if let Some(value) = env(ENV_AUTH_RESOURCE)? {
        config.auth_resource = check_auth_resource(value).map_err(|e| format!("{ENV_AUTH_RESOURCE}: {e}"))?;
    }
    if let Some(value) = env(ENV_AUTH_TIMEOUT)? {
        let seconds = parse(&value).map_err(|e| format!("{ENV_AUTH_TIMEOUT}: {e}"))?;
        config.auth_timeout_seconds = check_auth_timeout(seconds).map_err(|e| format!("{ENV_AUTH_TIMEOUT}: {e}"))?;
    }
    if let Some(value) = env(ENV_VOICE_ENABLED)? {
        config.voice_enabled = parse_bool(ENV_VOICE_ENABLED, &value)?;
    }
    if let Some(value) = env(ENV_LIMIT_LOCAL_CONNECTIONS)? {
        config.limit_local_connections = parse_bool(ENV_LIMIT_LOCAL_CONNECTIONS, &value)?;
    }
    if let Some(value) = env(ENV_VOICE_DISTANCE)? {
        let distance = parse(&value).map_err(|e| format!("{ENV_VOICE_DISTANCE}: {e}"))?;
        config.voice_distance = check_voice_distance(distance).map_err(|e| format!("{ENV_VOICE_DISTANCE}: {e}"))?;
    }
    if let Some(value) = env(ENV_VOICE_OCCLUSION)? {
        config.voice_occlusion = parse_bool(ENV_VOICE_OCCLUSION, &value)?;
    }
    if let Some(value) = env(ENV_VOICE_OCCLUSION_STRENGTH)? {
        let strength = parse(&value).map_err(|e| format!("{ENV_VOICE_OCCLUSION_STRENGTH}: {e}"))?;
        config.voice_occlusion_strength =
            check_voice_occlusion_strength(strength).map_err(|e| format!("{ENV_VOICE_OCCLUSION_STRENGTH}: {e}"))?;
    }
    if let Some(value) = env(ENV_METRICS_INTERVAL)? {
        let seconds = parse(&value).map_err(|e| format!("{ENV_METRICS_INTERVAL}: {e}"))?;
        config.metrics_log_interval_seconds =
            check_metrics_interval(seconds).map_err(|e| format!("{ENV_METRICS_INTERVAL}: {e}"))?;
    }
    if let Some(value) = env(ENV_SLOW_LUA_CALL)? {
        let ms = parse(&value).map_err(|e| format!("{ENV_SLOW_LUA_CALL}: {e}"))?;
        config.metrics_slow_lua_call_ms = check_slow_lua_call(ms).map_err(|e| format!("{ENV_SLOW_LUA_CALL}: {e}"))?;
    }
    Ok(())
}

fn parse<T: std::str::FromStr>(value: &str) -> Result<T, String> {
    value
        .trim()
        .parse()
        .map_err(|_| format!("'{value}' is not a valid number"))
}

fn check_name(name: String) -> Result<String, String> {
    let printable = name.chars().all(|c| !c.is_control() && !is_format_char(c));
    if name.trim().is_empty() || name.trim() != name || !printable || name.len() > MAX_NAME_BYTES {
        return Err(format!(
            "must be 1..{MAX_NAME_BYTES} bytes of printable text without surrounding spaces"
        ));
    }
    Ok(name)
}

// Empty is no password. Any text otherwise, spaces included, as the players type it: the error never repeats it.
fn check_password(password: String) -> Result<Option<String>, String> {
    if password.is_empty() {
        return Ok(None);
    }
    if !password_ok(&password) {
        return Err("must be empty or 1..64 bytes of text without control characters".into());
    }
    Ok(Some(password))
}

fn check_language(language: String) -> Result<String, String> {
    if !crate::query::valid_text(&language, LANGUAGE_LEN) {
        return Err(format!(
            "must be at most {LANGUAGE_LEN} bytes of printable text without surrounding spaces"
        ));
    }
    Ok(language)
}

// The error never repeats the value: a broken link may be long or carry anything.
fn check_website(website: String) -> Result<String, String> {
    if !crate::query::valid_website(&website) {
        return Err(format!(
            "must be empty or an https:// link to a domain name, at most {WEBSITE_LEN} bytes, such as https://example.org/forum"
        ));
    }
    Ok(website)
}

fn check_discord(discord: String) -> Result<String, String> {
    if !crate::query::valid_discord(&discord) {
        return Err("must be empty or a Discord invite link, such as https://discord.gg/abc123".into());
    }
    Ok(discord)
}

fn check_max_players(max: usize) -> Result<usize, String> {
    if !(1..=MAX_PLAYERS).contains(&max) {
        return Err(format!("must be 1..{MAX_PLAYERS}, got {max}"));
    }
    Ok(max)
}

fn check_attempt_rate(rate: u32) -> Result<u32, String> {
    if !(1..=MAX_CONNECTION_ATTEMPTS_PER_MINUTE).contains(&rate) {
        return Err(format!("must be 1..{MAX_CONNECTION_ATTEMPTS_PER_MINUTE}, got {rate}"));
    }
    Ok(rate)
}

fn check_voice_distance(distance: u16) -> Result<u16, String> {
    if !VOICE_DISTANCE_RANGE.contains(&distance) {
        return Err(format!(
            "must be {}..{}, got {distance}",
            VOICE_DISTANCE_RANGE.start(),
            VOICE_DISTANCE_RANGE.end()
        ));
    }
    Ok(distance)
}

fn check_voice_occlusion_strength(strength: u8) -> Result<u8, String> {
    if !VOICE_OCCLUSION_STRENGTH_RANGE.contains(&strength) {
        return Err(format!(
            "must be {}..{}, got {strength}",
            VOICE_OCCLUSION_STRENGTH_RANGE.start(),
            VOICE_OCCLUSION_STRENGTH_RANGE.end()
        ));
    }
    Ok(strength)
}

fn check_port(port: u16) -> Result<u16, String> {
    if port == 0 {
        return Err("must be 1..65535, got 0".into());
    }
    Ok(port)
}

// Empty is guest; a name otherwise, checked as a startup entry is.
fn check_auth_resource(name: String) -> Result<Option<String>, String> {
    if name.is_empty() {
        return Ok(None);
    }
    let mut checked = check_startup(vec![name])?;
    Ok(checked.pop())
}

fn check_auth_timeout(seconds: u32) -> Result<u32, String> {
    if !AUTH_TIMEOUT_RANGE.contains(&seconds) {
        return Err(format!(
            "must be {}..{}, got {seconds}",
            AUTH_TIMEOUT_RANGE.start(),
            AUTH_TIMEOUT_RANGE.end()
        ));
    }
    Ok(seconds)
}

fn check_metrics_interval(seconds: u32) -> Result<u32, String> {
    if seconds > METRICS_INTERVAL_MAX {
        return Err(format!("must be 0..{METRICS_INTERVAL_MAX}, got {seconds}"));
    }
    Ok(seconds)
}

fn check_slow_lua_call(ms: u32) -> Result<u32, String> {
    if ms > SLOW_LUA_CALL_MAX_MS {
        return Err(format!("must be 0..{SLOW_LUA_CALL_MAX_MS}, got {ms}"));
    }
    Ok(ms)
}

fn check_resource_name(name: &str) -> Result<(), String> {
    // A name is one directory under `resources/`, never a path out of it: `join` drops the root for a Windows drive prefix
    // (`C:demo`), so a colon is refused on every OS.
    let mut parts = Path::new(name).components();
    let single = matches!((parts.next(), parts.next()), (Some(Component::Normal(part)), None) if part == name);
    if !single || name.contains(['/', '\\', ':']) {
        return Err(format!("'{name}' is not a resource directory name"));
    }
    Ok(())
}

fn check_startup(names: Vec<String>) -> Result<Vec<String>, String> {
    for (i, name) in names.iter().enumerate() {
        check_resource_name(name)?;
        if names[..i].contains(name) {
            return Err(format!("'{name}' is listed twice"));
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn with(text: &str, vars: &[(&str, &str)], overrides: Overrides) -> Result<ServerConfig, String> {
        let vars: HashMap<String, String> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        resolve(
            text,
            CONFIG_FILE,
            &move |key: &str| Ok(vars.get(key).cloned()),
            overrides,
        )
    }

    fn from_file(text: &str) -> Result<ServerConfig, String> {
        with(text, &[], Overrides::default())
    }

    #[test]
    fn shipped_template_states_the_defaults() {
        let template = include_str!("../server.toml");
        assert_eq!(from_file(template), Ok(ServerConfig::default()));
    }

    #[test]
    fn listing_fields_are_checked_and_an_invalid_link_stops_the_start() {
        let c = from_file(
            "language = \"English, Russian\"\nwebsite = \"https://example.org/forum\"\n\
             discord = \"https://discord.gg/abc123\"\n",
        )
        .expect("valid");
        assert_eq!(
            (c.language.as_str(), c.website.as_str(), c.discord.as_str()),
            (
                "English, Russian",
                "https://example.org/forum",
                "https://discord.gg/abc123"
            )
        );
        assert_eq!(
            with("", &[(ENV_WEBSITE, "https://example.org")], Overrides::default()).map(|c| c.website),
            Ok("https://example.org".into())
        );
        let err = from_file("website = \"http://example.org\"\n").expect_err("plain http");
        assert!(err.contains("website: "), "{err}");
        assert!(from_file("website = \"https://192.168.0.1\"\n").is_err());
        assert!(from_file("discord = \"https://example.org/abc\"\n").is_err());
        assert!(with("", &[(ENV_DISCORD, "discord.gg/abc")], Overrides::default()).is_err());
        assert!(from_file(&format!("language = \"{}\"\n", "a".repeat(LANGUAGE_LEN + 1))).is_err());
        assert!(from_file("language = \" English\"\n").is_err());
    }

    #[test]
    fn voice_is_on_by_default_and_rides_the_game_port() {
        assert_eq!(from_file("").map(|c| c.voice_enabled), Ok(true));
        assert_eq!(
            from_file("[voice]\nenabled = false\n").map(|c| c.voice_enabled),
            Ok(false)
        );
        assert_eq!(
            with("", &[(ENV_VOICE_ENABLED, "false")], Overrides::default()).map(|c| c.voice_enabled),
            Ok(false)
        );
        assert_eq!(
            with("", &[(ENV_VOICE_DISTANCE, "60")], Overrides::default()).map(|c| c.voice_distance),
            Ok(60)
        );
        assert_eq!(
            with("", &[(ENV_LIMIT_LOCAL_CONNECTIONS, "true")], Overrides::default()).map(|c| c.limit_local_connections),
            Ok(true)
        );
        assert!(with("", &[(ENV_LIMIT_LOCAL_CONNECTIONS, "yes")], Overrides::default()).is_err());
        // Voice has no port of its own: a config that names one is refused, as any unknown key.
        assert!(from_file("[voice]\nport = 9000\n").is_err());
        assert!(from_file("[network]\ngame_port = 65535\n").is_ok());
        assert!(from_file("[voice]\ndistance = 4\n").is_err());
        assert!(from_file("[voice]\ndistance = 201\n").is_err());
        assert_eq!(
            from_file("[voice]\nocclusion = false\nocclusion_strength = 40\n")
                .map(|c| (c.voice_occlusion, c.voice_occlusion_strength)),
            Ok((false, 40))
        );
        assert_eq!(
            with(
                "",
                &[(ENV_VOICE_OCCLUSION, "false"), (ENV_VOICE_OCCLUSION_STRENGTH, "100")],
                Overrides::default()
            )
            .map(|c| (c.voice_occlusion, c.voice_occlusion_strength)),
            Ok((false, 100))
        );
        assert!(from_file("[voice]\nocclusion_strength = 9\n").is_err());
        assert!(from_file("[voice]\nocclusion_strength = 101\n").is_err());
        assert!(from_file("[voice]\nocclusion_strength = 0.5\n").is_err());
        assert!(with("", &[(ENV_VOICE_ENABLED, "yes")], Overrides::default()).is_err());
    }

    #[test]
    fn storage_is_sqlite_unless_a_database_server_is_named_with_all_it_needs() {
        use crate::storage::{DatabaseConfig, StorageTls};
        let storage = |text: &str, vars: &[(&str, &str)]| with(text, vars, Overrides::default()).map(|c| c.storage);
        assert_eq!(storage("", &[]), Ok(StorageBackend::Sqlite));
        assert_eq!(
            storage(
                "[storage]
backend = \"sqlite\"
",
                &[]
            ),
            Ok(StorageBackend::Sqlite)
        );
        let full = "[storage]
backend = \"postgres\"
[storage.postgres]
host = \"db\"
database = \"dlmp\"
                    user = \"darqlinemp\"
password = \"from-file\"
ca_file = \"pg-ca.pem\"
";
        let expected = DatabaseConfig {
            host: "db".into(),
            port: 5432,
            database: "dlmp".into(),
            user: "darqlinemp".into(),
            password: "from-file".into(),
            tls: StorageTls::Verify("pg-ca.pem".into()),
        };
        assert_eq!(storage(full, &[]), Ok(StorageBackend::Postgres(expected.clone())));
        let from_env = storage(
            full,
            &[
                ("DARQLINEMP_STORAGE_POSTGRES_PASSWORD", "from-env"),
                ("DARQLINEMP_STORAGE_POSTGRES_PORT", "6432"),
            ],
        );
        let expected_env = DatabaseConfig {
            password: "from-env".into(),
            port: 6432,
            ..expected.clone()
        };
        assert_eq!(from_env, Ok(StorageBackend::Postgres(expected_env.clone())));
        assert!(
            !format!("{expected_env:?}").contains("from-env"),
            "the password stays out of Debug"
        );
        let all_env = [
            ("DARQLINEMP_STORAGE_BACKEND", "postgres"),
            ("DARQLINEMP_STORAGE_POSTGRES_HOST", "127.0.0.1"),
            ("DARQLINEMP_STORAGE_POSTGRES_DATABASE", "dlmp"),
            ("DARQLINEMP_STORAGE_POSTGRES_USER", "darqlinemp"),
            ("DARQLINEMP_STORAGE_POSTGRES_PASSWORD", "pw"),
            ("DARQLINEMP_STORAGE_POSTGRES_TLS", "off"),
        ];
        assert!(matches!(
            storage("", &all_env),
            Ok(StorageBackend::Postgres(DatabaseConfig {
                tls: StorageTls::Off,
                ..
            }))
        ));
        // The same keys for MySQL and MariaDB, in their own table and variables.
        let mysql = "[storage]
backend = \"mysql\"
[storage.postgres]
host = \"elsewhere\"
[storage.mysql]
host = \"db\"
database = \"dlmp\"
user = \"darqlinemp\"
password = \"from-file\"
tls = \"off\"
";
        assert_eq!(
            storage(mysql, &[("DARQLINEMP_STORAGE_MYSQL_PASSWORD", "from-env")]),
            Ok(StorageBackend::Mysql(DatabaseConfig {
                port: 3306,
                password: "from-env".into(),
                tls: StorageTls::Off,
                ..expected.clone()
            }))
        );
        for (text, vars, wanted) in [
            (
                "[storage]
backend = \"redis\"
",
                &[][..],
                "storage.backend",
            ),
            (
                "[storage]
backend = \"mysql\"
",
                &[][..],
                "storage.mysql.host",
            ),
            (
                "[storage]
backend = \"postgres\"
",
                &[][..],
                "storage.postgres.host",
            ),
            ("", &all_env[..5], "ca_file"),
            (
                "[storage.postgres]
ca_file = \"x.pem\"
",
                &all_env[..],
                "turns TLS off",
            ),
            (
                "[storage.postgres]
tls = \"maybe\"
",
                &all_env[..5],
                "storage.postgres.tls",
            ),
            (
                "[storage.postgres]
port = 0
",
                &all_env[..],
                "port",
            ),
            (
                "[storage.postgres]
sslmode = \"x\"
",
                &all_env[..],
                "sslmode",
            ),
        ] {
            let e = storage(text, vars).expect_err(text);
            assert!(e.contains(wanted), "{text}: {e}");
        }
    }

    #[test]
    fn empty_file_is_the_defaults() {
        assert_eq!(from_file(""), Ok(ServerConfig::default()));
    }

    #[test]
    fn missing_file_is_the_defaults() {
        let path = std::env::temp_dir().join("darqlinemp-no-such-dir").join(CONFIG_FILE);
        let loaded = load(&path, &|_| Ok(None), Overrides::default()).expect("defaults");
        assert!(!loaded.file_found);
        assert_eq!(loaded.config, ServerConfig::default());
    }

    #[test]
    fn file_sets_every_key() {
        let config = from_file(
            "name = \"Test\"\nmax_players = 32\n[network]\ngame_port = 7790\nclient_files_port = 7795\ncontrol_port = 7796\nmax_connections_per_ip = 12\nconnection_attempts_per_minute = 90\nlimit_local_connections = true\n[resources]\nstartup = [\"demo\"]\n[resources.settings.demo]\ncity = \"ls\"\n[voice]\nenabled = true\ndistance = 25\nocclusion = false\nocclusion_strength = 55\n",
        )
        .expect("valid");
        assert_eq!(
            config,
            ServerConfig {
                name: "Test".into(),
                max_players: 32,
                password: None,
                language: String::new(),
                website: String::new(),
                discord: String::new(),
                game_port: 7790,
                client_files_port: Some(7795),
                control_port: Some(7796),
                operators: Vec::new(),
                roles: RoleSet::default(),
                max_connections_per_ip: 12,
                connection_attempts_per_minute: 90,
                limit_local_connections: true,
                startup_resources: vec!["demo".into()],
                resources_with_settings: vec!["demo".into()],
                auth_resource: None,
                auth_timeout_seconds: DEFAULT_AUTH_TIMEOUT_SECONDS,
                auth_providers: Vec::new(),
                voice_enabled: true,
                voice_distance: 25,
                voice_occlusion: false,
                voice_occlusion_strength: 55,
                metrics_log_interval_seconds: 0,
                metrics_slow_lua_call_ms: DEFAULT_SLOW_LUA_CALL_MS,
                storage: StorageBackend::Sqlite,
            }
        );
    }

    #[test]
    fn the_control_port_defaults_to_the_game_port_number() {
        assert_eq!(from_file("").map(|c| c.control_port()), Ok(DEFAULT_GAME_PORT));
        assert_eq!(
            from_file("[network]\ngame_port = 7790\n").map(|c| c.control_port()),
            Ok(7790)
        );
        assert_eq!(
            with(
                "[network]\ncontrol_port = 7796\n",
                &[(ENV_CONTROL_PORT, "7797")],
                Overrides::default()
            )
            .map(|c| c.control_port()),
            Ok(7797)
        );
        assert!(from_file("[network]\ncontrol_port = 0\n").is_err());
    }

    const ROLES: &str = "[roles.admin]\nrank = 30\nrights = [\"*\"]\n[roles.mod]\nrank = 20\nrights = [\"players\"]\n\
                         [roles.builder]\nrights = [\"map_editor:edit\"]\n";

    #[test]
    fn operators_are_named_once_with_a_token_hash_and_their_roles() {
        let hash = "ab".repeat(32);
        let entry = |name: &str, hash: &str, roles: &str| {
            format!("[[operators]]\nname = \"{name}\"\ntoken_sha256 = \"{hash}\"\nroles = {roles}\n")
        };
        let with_roles = |entries: &str| from_file(&format!("{ROLES}{entries}"));
        let config = with_roles(&entry("night-shift", &hash, "[\"mod\", \"builder\"]")).expect("valid");
        assert_eq!(
            config.operators,
            vec![Operator {
                name: "night-shift".into(),
                token_hash: [0xAB; 32],
                roles: vec!["mod".into(), "builder".into()],
            }]
        );
        assert!(with_roles(&entry("admin", &hash, "[\"admin\"]")).is_ok());
        assert!(
            with_roles(&entry("Admin", &hash, "[\"admin\"]")).is_err(),
            "a name outside [a-z0-9_-]"
        );
        assert!(
            with_roles(&entry("admin", "abc", "[\"admin\"]")).is_err(),
            "a short hash"
        );
        assert!(
            with_roles(&entry("admin", &"zz".repeat(32), "[\"admin\"]")).is_err(),
            "not hex"
        );
        assert!(with_roles(&entry("admin", &hash, "[]")).is_err(), "no role");
        assert!(
            with_roles(&entry("admin", &hash, "[\"owner\"]")).is_err(),
            "an undefined role"
        );
        assert!(
            with_roles(&entry("admin", &hash, "[\"admin\", \"mod\"]")).is_err(),
            "two roles with a rank"
        );
        assert!(
            with_roles(&entry("admin", &hash, "[\"builder\", \"builder\"]")).is_err(),
            "one role twice"
        );
        let twice = entry("admin", &hash, "[\"admin\"]").repeat(2);
        assert!(with_roles(&twice).is_err(), "one name twice");
        let many = (0..=MAX_OPERATORS)
            .map(|i| entry(&format!("op{i}"), &hash, "[\"admin\"]"))
            .collect::<String>();
        assert!(with_roles(&many).is_err(), "too many");
        assert!(
            with_roles("[[operators]]\nname = \"a\"\ntoken = \"x\"\nroles = [\"admin\"]\n").is_err(),
            "a token in clear"
        );
        let allow = from_file(&format!(
            "[[operators]]\nname = \"a\"\ntoken_sha256 = \"{hash}\"\nallow = [\"*\"]\n"
        ))
        .expect_err("allow is gone");
        assert!(allow.contains("roles"), "the error names the replacement: {allow}");
    }

    #[test]
    fn roles_include_others_by_rank_without_cycles() {
        let config = from_file(
            "[roles.helper]\nrank = 10\nrights = [\"players\", \"demo:kick\"]\n\
             [roles.moderator]\nrank = 20\nincludes = [\"helper\"]\nrights = [\"demo:ban\"]\ngrants = [\"helper\"]\n\
             [roles.admin]\nrank = 30\nincludes = [\"moderator\", \"builder\"]\ngrants = [\"*\"]\nconfirm = true\n\
             [roles.builder]\nrights = [\"map_editor:edit\"]\nconfirm = true\n",
        )
        .expect("valid");
        let admin = config.roles.get("admin").expect("admin");
        assert_eq!(
            admin.rights.iter().map(String::as_str).collect::<Vec<_>>(),
            ["demo:ban", "demo:kick", "map_editor:edit", "players"],
            "includes adds the rights of the included roles and of the roles they include"
        );
        assert_eq!(
            admin.grants.iter().map(String::as_str).collect::<Vec<_>>(),
            ["*", "helper"]
        );
        assert!(admin.confirm);
        assert_eq!(admin.rank, Some(30));
        assert!(!config.roles.get("moderator").expect("moderator").confirm);
        let bad = [
            (
                "[roles.a]\nincludes = [\"b\"]\n[roles.b]\nincludes = [\"a\"]\n",
                "a cycle",
            ),
            ("[roles.a]\nincludes = [\"a\"]\n", "includes itself"),
            (
                "[roles.a]\nrank = 20\n[roles.b]\nrank = 20\nincludes = [\"a\"]\n",
                "an equal rank",
            ),
            (
                "[roles.a]\nrank = 20\n[roles.b]\nincludes = [\"a\"]\n",
                "a rank under no rank",
            ),
            ("[roles.a]\nincludes = [\"nobody\"]\n", "an undefined include"),
            ("[roles.a]\ngrants = [\"nobody\"]\n", "an undefined grant"),
            ("[roles.Admin]\n", "a name outside [a-z0-9_-]"),
            (&format!("[roles.{}]\n", "a".repeat(33)), "a long name"),
            ("[roles.a]\nrank = 0\n", "rank 0"),
            ("[roles.a]\nrank = 101\n", "rank 101"),
            ("[roles.a]\nrights = [\"kick\"]\n", "an unknown right of the server"),
            ("[roles.a]\nrights = [\"demo:Kick\"]\n", "a malformed resource right"),
            ("[roles.a]\nrights = [\"de mo:kick\"]\n", "a malformed resource name"),
            ("[roles.a]\nrights = [\"resource list\"]\n", "a command, not a right"),
            ("[roles.a]\nlevel = 3\n", "an unknown key"),
        ];
        for (text, what) in bad {
            assert!(from_file(text).is_err(), "{what}");
        }
        let many = (0..=crate::roles::MAX_ROLES)
            .map(|i| format!("[roles.r{i}]\n"))
            .collect::<String>();
        assert!(from_file(&many).is_err(), "too many roles");
    }

    #[test]
    fn connections_per_ip_default_to_five_and_stay_within_the_slots() {
        assert_eq!(
            from_file("").map(|c| c.max_connections_per_ip),
            Ok(MAX_CONNECTIONS_PER_IP)
        );
        assert_eq!(
            from_file("[network]\nmax_connections_per_ip = 40\n").map(|c| c.max_connections_per_ip),
            Ok(40)
        );
        assert_eq!(
            with(
                "[network]\nmax_connections_per_ip = 40\n",
                &[(ENV_MAX_CONNECTIONS_PER_IP, "2")],
                Overrides::default()
            )
            .map(|c| c.max_connections_per_ip),
            Ok(2)
        );
        assert!(from_file("[network]\nmax_connections_per_ip = 0\n").is_err());
        assert!(from_file(&format!("[network]\nmax_connections_per_ip = {}\n", MAX_PLAYERS + 1)).is_err());
        assert!(with("", &[(ENV_MAX_CONNECTIONS_PER_IP, "many")], Overrides::default()).is_err());
    }

    #[test]
    fn connection_attempts_default_to_thirty_a_minute_and_are_capped() {
        assert_eq!(
            from_file("").map(|c| c.connection_attempts_per_minute),
            Ok(CONNECTION_ATTEMPTS_PER_MINUTE)
        );
        assert_eq!(
            with(
                "[network]\nconnection_attempts_per_minute = 600\n",
                &[(ENV_CONNECTION_ATTEMPTS_PER_MINUTE, "6000")],
                Overrides::default()
            )
            .map(|c| c.connection_attempts_per_minute),
            Ok(MAX_CONNECTION_ATTEMPTS_PER_MINUTE)
        );
        assert!(from_file("[network]\nconnection_attempts_per_minute = 0\n").is_err());
        assert!(
            from_file(&format!(
                "[network]\nconnection_attempts_per_minute = {}\n",
                MAX_CONNECTION_ATTEMPTS_PER_MINUTE + 1
            ))
            .is_err()
        );
        assert!(with("", &[(ENV_CONNECTION_ATTEMPTS_PER_MINUTE, "-1")], Overrides::default()).is_err());
    }

    #[test]
    fn the_slow_lua_call_threshold_defaults_to_50_ms_and_stops_at_the_time_limit() {
        assert_eq!(from_file("").map(|c| c.metrics_slow_lua_call_ms), Ok(50));
        assert_eq!(
            from_file(
                "[metrics]
slow_lua_call_ms = 0
"
            )
            .map(|c| c.metrics_slow_lua_call_ms),
            Ok(0)
        );
        assert_eq!(
            with("", &[(ENV_SLOW_LUA_CALL, "20")], Overrides::default()).map(|c| c.metrics_slow_lua_call_ms),
            Ok(20)
        );
        assert!(
            from_file(
                "[metrics]
slow_lua_call_ms = 1001
"
            )
            .is_err()
        );
        assert!(with("", &[(ENV_SLOW_LUA_CALL, "x")], Overrides::default()).is_err());
    }

    #[test]
    fn metrics_interval_is_off_by_default_and_capped() {
        assert_eq!(from_file("").map(|c| c.metrics_log_interval_seconds), Ok(0));
        assert_eq!(
            from_file(
                "[metrics]
log_interval_seconds = 10
"
            )
            .map(|c| c.metrics_log_interval_seconds),
            Ok(10)
        );
        assert_eq!(
            with(
                "[metrics]
log_interval_seconds = 10
",
                &[(ENV_METRICS_INTERVAL, "0")],
                Overrides::default()
            )
            .map(|c| c.metrics_log_interval_seconds),
            Ok(0)
        );
        assert!(
            from_file(
                "[metrics]
log_interval_seconds = 3601
"
            )
            .is_err()
        );
        assert!(with("", &[(ENV_METRICS_INTERVAL, "-1")], Overrides::default()).is_err());
        assert!(
            from_file(
                "[metrics]
unknown = 1
"
            )
            .is_err()
        );
    }

    #[test]
    fn auth_names_a_startup_resource_and_empty_is_guest() {
        let file =
            "[resources]\nstartup = [\"demo\", \"accounts\"]\n[auth]\nresource = \"accounts\"\ntimeout_seconds = 300\n";
        let config = from_file(file).expect("valid");
        assert_eq!(config.auth_resource.as_deref(), Some("accounts"));
        assert_eq!(config.auth_timeout_seconds, 300);
        assert_eq!(
            from_file("[auth]\nresource = \"\"\n").map(|c| c.auth_resource),
            Ok(None)
        );
        let cleared = with(file, &[(ENV_AUTH_RESOURCE, "")], Overrides::default());
        assert_eq!(cleared.map(|c| c.auth_resource), Ok(None), "an empty variable is guest");
        let env = with(
            "[resources]\nstartup = [\"demo\"]\n",
            &[(ENV_AUTH_RESOURCE, "demo"), (ENV_AUTH_TIMEOUT, "10")],
            Overrides::default(),
        )
        .expect("valid");
        assert_eq!(
            (env.auth_resource.as_deref(), env.auth_timeout_seconds),
            (Some("demo"), 10)
        );
    }

    #[test]
    fn an_auth_resource_outside_startup_stops_the_start() {
        assert!(from_file("[auth]\nresource = \"sandbox\"\n").is_err());
        let file = "[resources]\nstartup = [\"accounts\"]\n[auth]\nresource = \"accounts\"\n";
        assert!(with(file, &[(ENV_STARTUP, "demo")], Overrides::default()).is_err());
        assert!(from_file("[resources]\nstartup = [\"x\"]\n[auth]\nresource = \"../x\"\n").is_err());
    }

    #[test]
    fn auth_timeout_out_of_range_stops_the_start() {
        for seconds in ["9", "601", "0"] {
            assert!(
                from_file(&format!("[auth]\ntimeout_seconds = {seconds}\n")).is_err(),
                "{seconds}"
            );
            assert!(
                with("", &[(ENV_AUTH_TIMEOUT, seconds)], Overrides::default()).is_err(),
                "{seconds}"
            );
        }
        assert!(from_file("[auth]\ntimeout_seconds = 600\n").is_ok());
        assert!(from_file("[auth]\nunknown = 1\n").is_err());
    }

    #[test]
    fn env_overrides_the_file_and_the_command_line_overrides_env() {
        let file = "name = \"File\"\nmax_players = 10\n[network]\ngame_port = 7790\n";
        let vars = [
            (ENV_NAME, "Env"),
            (ENV_MAX_PLAYERS, " 20 "),
            (ENV_GAME_PORT, "7791"),
            (ENV_STARTUP, "sandbox, demo ,map_editor"),
        ];
        let cli = Overrides {
            game_port: Some(7792),
            client_files_port: None,
        };
        let config = with(file, &vars, cli).expect("valid");
        assert_eq!(config.name, "Env");
        assert_eq!(config.max_players, 20);
        assert_eq!(config.game_port, 7792);
        assert_eq!(config.startup_resources, ["sandbox", "demo", "map_editor"]);
        assert_eq!(with(file, &vars, Overrides::default()).map(|c| c.game_port), Ok(7791));
    }

    #[test]
    fn client_files_follow_the_game_port_unless_set() {
        assert_eq!(ServerConfig::default().client_files_port(), DEFAULT_GAME_PORT);
        let moved = Overrides {
            game_port: Some(7792),
            client_files_port: None,
        };
        assert_eq!(with("", &[], moved).map(|c| c.client_files_port()), Ok(7792));
        let file = "[network]\ngame_port = 7790\nclient_files_port = 7800\n";
        assert_eq!(from_file(file).map(|c| c.client_files_port()), Ok(7800));
        let env = with(file, &[(ENV_CLIENT_FILES_PORT, "7801")], Overrides::default());
        assert_eq!(env.map(|c| c.client_files_port()), Ok(7801));
        let cli = Overrides {
            game_port: None,
            client_files_port: Some(7802),
        };
        let config = with(file, &[(ENV_CLIENT_FILES_PORT, "7801")], cli).expect("valid");
        assert_eq!((config.game_port, config.client_files_port()), (7790, 7802));
    }

    #[test]
    fn empty_env_list_starts_no_resource() {
        let config = with("", &[(ENV_STARTUP, " ")], Overrides::default()).expect("valid");
        assert!(config.startup_resources.is_empty());
    }

    #[test]
    fn unknown_key_stops_the_start() {
        assert!(from_file("maxplayers = 10\n").is_err());
        assert!(from_file("[network]\nport = 7777\n").is_err());
        assert!(from_file("[gameplay]\nweather = 1\n").is_err());
    }

    #[test]
    fn wrong_type_stops_the_start() {
        assert!(from_file("max_players = \"10\"\n").is_err());
        assert!(from_file("name = 5\n").is_err());
        assert!(from_file("[resources]\nstartup = \"demo\"\n").is_err());
        assert!(from_file("not toml").is_err());
    }

    #[test]
    fn a_parse_error_names_its_place_but_never_a_password() {
        let e = from_file("name = \"ok\"\nmax_players = \"10\"\n").expect_err("a string for a number");
        assert!(e.starts_with("server.toml: line 2, column 15: invalid type"), "{e}");
        for text in [
            "[storage.postgres]\npassword = \"s3cret\n",
            "[storage.postgres]\npassword = 12345678\n",
            "[storage.postgres]\n\"passw\\u006frd\" = 12345678\n",
            "\"passw\\u006frd\" = 12345678\n",
            "password = [\"s3cret\"]\n",
            "password = \"s3cret\" oops\n",
            "password = \"s3\\qcret\"\n",
            "password = s3cret\n",
        ] {
            let e = from_file(text).expect_err(text);
            assert!(e.contains("line "), "{text}: {e}");
            assert!(!e.contains("s3") && !e.contains("12345678"), "{text}: {e}");
        }
    }

    #[test]
    fn out_of_range_stops_the_start() {
        assert!(from_file("max_players = 0\n").is_err());
        assert!(from_file(&format!("max_players = {}\n", MAX_PLAYERS + 1)).is_err());
        assert_eq!(
            from_file(&format!("max_players = {MAX_PLAYERS}\n")).map(|c| c.max_players),
            Ok(MAX_PLAYERS)
        );
        assert!(from_file("max_players = -1\n").is_err());
        assert!(from_file("[network]\ngame_port = 0\n").is_err());
        assert!(from_file("[network]\ngame_port = 65536\n").is_err());
        assert!(from_file("[network]\nclient_files_port = 0\n").is_err());
        assert!(from_file("[network]\nclient_files_port = 65536\n").is_err());
        for (game_port, client_files_port) in [(Some(0), None), (None, Some(0))] {
            let cli = Overrides {
                game_port,
                client_files_port,
            };
            assert!(with("", &[], cli).is_err());
        }
    }

    #[test]
    fn bad_name_stops_the_start() {
        for name in ["", " ", " padded", "tab\there", "\u{200B}hidden"] {
            assert!(from_file(&format!("name = {name:?}\n")).is_err(), "{name:?}");
        }
        assert!(from_file(&format!("name = \"{}\"\n", "x".repeat(MAX_NAME_BYTES + 1))).is_err());
        assert!(from_file(&format!("name = \"{}\"\n", "x".repeat(MAX_NAME_BYTES))).is_ok());
        assert_eq!(from_file("name = \"Сервер\"\n").map(|c| c.name), Ok("Сервер".into()));
    }

    #[test]
    fn a_password_is_text_and_empty_is_none() {
        assert_eq!(from_file("").map(|c| c.password), Ok(None));
        assert_eq!(from_file("password = \"\"\n").map(|c| c.password), Ok(None));
        assert_eq!(
            from_file("password = \" пароль с пробелами \"\n").map(|c| c.password),
            Ok(Some(" пароль с пробелами ".into()))
        );
        assert!(from_file(&format!("password = \"{}\"\n", "x".repeat(65))).is_err());
        assert!(from_file("password = \"tab\\there\"\n").is_err());
        let env = with("password = \"file\"\n", &[(ENV_PASSWORD, "env")], Overrides::default());
        assert_eq!(env.map(|c| c.password), Ok(Some("env".into())));
        let cleared = with("password = \"file\"\n", &[(ENV_PASSWORD, "")], Overrides::default());
        assert_eq!(
            cleared.map(|c| c.password),
            Ok(None),
            "an empty variable clears the file's"
        );
    }

    #[test]
    fn bad_startup_list_stops_the_start() {
        for list in [
            "[\"\"]",
            "[\"..\"]",
            "[\"../demo\"]",
            "[\"a\\\\b\"]",
            "[\".\"]",
            "[\"C:demo\"]",
            "[\"demo:x\"]",
            "[\"demo\", \"demo\"]",
        ] {
            assert!(
                from_file(&format!("[resources]\nstartup = {list}\n")).is_err(),
                "{list}"
            );
        }
        assert!(with("", &[(ENV_STARTUP, "demo,,sandbox")], Overrides::default()).is_err());
    }

    #[test]
    fn resource_settings_name_their_resources_and_take_any_values() {
        let c = from_file(
            "[resources.settings.local_chat]\nsay_distance = 25\n[resources.settings.demo]\ncity = \"ls\"\nlaps = [1, 2]\n",
        )
        .expect("valid");
        assert_eq!(c.resources_with_settings, ["demo", "local_chat"]);
        assert!(from_file("").expect("valid").resources_with_settings.is_empty());
        for name in ["\"..\"", "\"a/b\"", "\"C:demo\"", "\"\""] {
            let text = format!("[resources.settings.{name}]\nx = 1\n");
            assert!(
                from_file(&text).expect_err(name).contains("resources.settings"),
                "{name}"
            );
        }
        assert!(
            from_file("[resources.settings]\nlocal_chat = 5\n").is_err(),
            "a table per resource"
        );
        assert!(from_file("[resources]\nsettings = []\n").is_err());
    }

    #[test]
    fn a_resource_start_reads_its_settings_again_and_nothing_else() {
        let dir = crate::test_support::TempDir::new("config-settings");
        std::fs::create_dir_all(&dir.0).expect("dir");
        let file = dir.0.join(CONFIG_FILE);
        assert_eq!(resource_settings(&file, "local_chat"), Ok(None), "no file is no values");

        // Keys the server checks at its own start, and other resources' tables, are not this read's business: they apply at
        // the next server start or at those resources' own starts.
        std::fs::write(
            &file,
            "max_players = 0\nunknown = 1\n[resources]\nstartup = [\"demo\"]\n\
             [resources.settings]\ndemo = 5\n[resources.settings.local_chat]\nsay_distance = 25\n",
        )
        .expect("write");
        let values = resource_settings(&file, "local_chat").expect("read").expect("a table");
        assert_eq!(values.get("say_distance"), Some(&toml::Value::Integer(25)));
        assert_eq!(resource_settings(&file, "sandbox"), Ok(None), "no table is no values");
        let e = resource_settings(&file, "demo").expect_err("not a table");
        assert!(
            e.ends_with("resources.settings.demo must be a table, not integer"),
            "{e}"
        );

        std::fs::write(&file, "password = \"hunter2\"\n[resources.settings.local_chat\n").expect("write");
        let e = resource_settings(&file, "local_chat").expect_err("broken");
        assert!(e.contains("line 2") && !e.contains("hunter2"), "{e}");
    }

    #[test]
    fn unparsable_env_stops_the_start() {
        assert!(with("", &[(ENV_MAX_PLAYERS, "many")], Overrides::default()).is_err());
        assert!(with("", &[(ENV_MAX_PLAYERS, "0")], Overrides::default()).is_err());
        assert!(with("", &[(ENV_GAME_PORT, "70000")], Overrides::default()).is_err());
        assert!(with("", &[(ENV_CLIENT_FILES_PORT, "0")], Overrides::default()).is_err());
        assert!(with("", &[(ENV_CLIENT_FILES_PORT, "http")], Overrides::default()).is_err());
        assert!(with("", &[(ENV_NAME, "")], Overrides::default()).is_err());
        let broken = |_: &str| Err("X: the value is not UTF-8".to_string());
        assert!(resolve("", CONFIG_FILE, &broken, Overrides::default()).is_err());
    }
}
