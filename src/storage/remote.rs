//! What the backends behind a network connection share: how the server reaches the database, and what a failed request
//! means for the connection (ADR 0069, ADR 0070).

use std::path::PathBuf;

use super::{Request, Value};

/// How the server reaches its database server (`[storage.postgres]` or `[storage.mysql]` in `server.toml`).
#[derive(Clone, PartialEq, Eq)]
pub struct DatabaseConfig {
    pub host: String,
    pub port: u16,
    /// PostgreSQL: the database the server role owns. MySQL and MariaDB: the server user's own database, which names
    /// the resources' databases and users too.
    pub database: String,
    /// The server's role or user, which makes the resources' roles or users.
    pub user: String,
    pub password: String,
    pub tls: StorageTls,
}

impl std::fmt::Debug for DatabaseConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatabaseConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("database", &self.database)
            .field("user", &self.user)
            .field("password", &"<hidden>")
            .field("tls", &self.tls)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageTls {
    Off,
    /// TLS, with the server's certificate and host name checked against the CA certificates in this PEM file.
    Verify(PathBuf),
}

/// Why a request failed.
pub(super) enum Failure {
    /// The database or the server refused it; the connection is fine.
    Refused(String),
    /// Refused, and the connection must be dropped: a result past its limits is still arriving.
    Retired(String),
    /// The request ran past its deadline: the connection is dropped, and the next requests wait for the database.
    Late(String),
    /// The connection broke. `maybe_applied`: it broke while the commit was under way.
    Broken { maybe_applied: bool },
}

impl Failure {
    pub(super) fn text(self) -> String {
        match self {
            Failure::Refused(e) | Failure::Retired(e) | Failure::Late(e) => e,
            Failure::Broken { maybe_applied: true } => {
                "the connection to the database broke during the commit; the request may have been applied".into()
            }
            Failure::Broken { maybe_applied: false } => {
                "the connection to the database broke; the request was not applied".into()
            }
        }
    }

    pub(super) fn of_statement(self, i: usize) -> Failure {
        match self {
            Failure::Refused(e) => Failure::Refused(format!("statement {}: {e}", i + 1)),
            other => other,
        }
    }
}

/// `error` of the `i`th statement of `request`, numbered when the request is a transaction.
pub(super) fn numbered(request: &Request, i: usize, error: &str) -> String {
    match request {
        Request::Transaction(_) => format!("statement {}: {error}", i + 1),
        _ => error.to_string(),
    }
}

/// What a value counts toward the result limit.
pub(super) fn value_len(value: &Value) -> usize {
    match value {
        Value::Text(s) => s.len(),
        Value::Blob(b) => b.len(),
        _ => 8,
    }
}

/// A random password for a resource role or user; it lives only in the worker's memory.
pub(super) fn new_password() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "no OS randomness for a resource password".to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
