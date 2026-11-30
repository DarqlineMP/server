//! `[storage]` in `server.toml`: the backend of resource storage (ADR 0054) and how to reach PostgreSQL (ADR 0069) or
//! MySQL and MariaDB (ADR 0070). Each value comes from its `DARQLINEMP_STORAGE_*` variable, else the file.

use std::path::PathBuf;

use serde::Deserialize;

use crate::storage::{DatabaseConfig, StorageTls};

const ENV_BACKEND: &str = "DARQLINEMP_STORAGE_BACKEND";

/// Where resource storage lives.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum StorageBackend {
    /// One SQLite file per resource in `data/` next to `resources/`.
    #[default]
    Sqlite,
    Postgres(DatabaseConfig),
    /// A MySQL or MariaDB server; the server finds out which at start.
    Mysql(DatabaseConfig),
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct StorageTable {
    backend: Option<String>,
    #[serde(default)]
    postgres: DatabaseTable,
    #[serde(default)]
    mysql: DatabaseTable,
}

/// `[storage.postgres]` or `[storage.mysql]`.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct DatabaseTable {
    host: Option<String>,
    port: Option<u16>,
    database: Option<String>,
    user: Option<String>,
    #[serde(default, deserialize_with = "super::secret")]
    password: Option<String>,
    tls: Option<String>,
    ca_file: Option<String>,
}

/// The backend `table` and the environment name; the variables override the file key by key.
pub(super) fn resolve(
    table: StorageTable,
    env: &dyn Fn(&str) -> Result<Option<String>, String>,
) -> Result<StorageBackend, String> {
    let backend = match env(ENV_BACKEND)? {
        Some(value) => Some((value, ENV_BACKEND.to_string())),
        None => table.backend.map(|value| (value, "storage.backend".to_string())),
    };
    match backend.as_ref().map(|(value, from)| (value.as_str(), from)) {
        None | Some(("sqlite", _)) => Ok(StorageBackend::Sqlite),
        Some(("postgres", _)) => database("postgres", 5432, table.postgres, env).map(StorageBackend::Postgres),
        Some(("mysql", _)) => database("mysql", 3306, table.mysql, env).map(StorageBackend::Mysql),
        Some((other, from)) => Err(format!(
            "{from}: '{other}' is not \"sqlite\", \"postgres\" or \"mysql\""
        )),
    }
}

/// `[storage.<backend>]` and its `DARQLINEMP_STORAGE_<BACKEND>_*` variables.
fn database(
    backend: &str,
    default_port: u16,
    file: DatabaseTable,
    env: &dyn Fn(&str) -> Result<Option<String>, String>,
) -> Result<DatabaseConfig, String> {
    let var = |key: &str| format!("DARQLINEMP_STORAGE_{}_{}", backend.to_uppercase(), key.to_uppercase());
    // A value and the name it came by, for the error that names it.
    let pick = |key: &str, file: Option<String>| -> Result<Option<(String, String)>, String> {
        Ok(match env(&var(key))? {
            Some(value) => Some((value, var(key))),
            None => file.map(|value| (value, format!("storage.{backend}.{key}"))),
        })
    };
    let required = |key: &str, value: Option<String>| -> Result<String, String> {
        match pick(key, value)? {
            Some((value, from)) if value.is_empty() => Err(format!("{from}: must not be empty")),
            Some((value, _)) => Ok(value),
            None => Err(format!(
                "storage.{backend}.{key} (or {}) is required with storage.backend = \"{backend}\"",
                var(key)
            )),
        }
    };
    let host = required("host", file.host)?;
    let database = required("database", file.database)?;
    let user = required("user", file.user)?;
    let password = required("password", file.password)?;
    let port = match env(&var("port"))? {
        Some(value) => value
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or_else(|| format!("{}: '{value}' is not a port", var("port")))?,
        None => match file.port {
            Some(0) => return Err(format!("storage.{backend}.port: 0 is not a port")),
            Some(port) => port,
            None => default_port,
        },
    };
    let tls = pick("tls", file.tls)?;
    let ca_file = pick("ca_file", file.ca_file)?;
    let tls = match tls.as_ref().map(|(value, from)| (value.as_str(), from)) {
        None | Some(("verify", _)) => match ca_file {
            Some((path, _)) if !path.is_empty() => StorageTls::Verify(PathBuf::from(path)),
            _ => {
                return Err(format!(
                    "storage.{backend}.ca_file (or {}) is required with tls = \"verify\", the default; tls = \"off\" \
                     connects without TLS",
                    var("ca_file")
                ));
            }
        },
        Some(("off", from)) => match ca_file {
            Some((_, ca_from)) => return Err(format!("{ca_from}: set, but {from} turns TLS off")),
            None => StorageTls::Off,
        },
        Some((other, from)) => return Err(format!("{from}: '{other}' is neither \"verify\" nor \"off\"")),
    };
    Ok(DatabaseConfig {
        host,
        port,
        database,
        user,
        password,
        tls,
    })
}
