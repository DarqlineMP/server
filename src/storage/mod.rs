//! Resource storage (ADR 0054): every resource with `[storage]` owns one namespace, served by its own worker thread off
//! the server step. Requests of a namespace run strictly in order; each answer comes back as a `Completion` the host
//! hands to the resource's callback in a later step. The types here do not depend on the backend; SQLite is the only one.

mod sqlite;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tracing::warn;

/// Requests of one resource waiting for their answer.
pub const MAX_PENDING: usize = 256;
/// Bytes of SQL in one statement a resource sends.
pub const MAX_SQL_LEN: usize = 64 * 1024;
/// Parameters of one statement.
pub const MAX_PARAMS: usize = 256;
/// Statements of one transaction.
pub const MAX_BATCH: usize = 256;
/// Bytes of one string value, sent or stored.
pub const MAX_VALUE_LEN: usize = 1024 * 1024;
/// Rows of one query result.
pub const MAX_ROWS: usize = 10_000;
/// Bytes of one query result, values and column names.
pub const MAX_RESULT_BYTES: usize = 16 * 1024 * 1024;
/// Run time of one statement, or of a whole transaction.
pub const STATEMENT_TIME_LIMIT: Duration = Duration::from_secs(5);
/// Run time of one migration.
pub const MIGRATION_TIME_LIMIT: Duration = Duration::from_secs(60);
/// Size of one namespace.
pub const MAX_NAMESPACE_BYTES: u64 = 1024 * 1024 * 1024;

/// A value bound to a statement or read from a row.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Text(String),
    /// Only read: a resource binds text, the backend may hold bytes a migration wrote.
    Blob(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct Statement {
    pub sql: String,
    pub params: Vec<Value>,
}

#[derive(Debug)]
pub enum Request {
    Query(Statement),
    Exec(Statement),
    /// All or nothing, in order; no rows come back.
    Transaction(Vec<Statement>),
}

#[derive(Debug, Default, PartialEq)]
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

#[derive(Debug, PartialEq)]
pub enum Reply {
    Rows(Rows),
    /// Rows the statement changed.
    Changes(u64),
    Committed,
    /// What the backend said; nothing of the request stays applied when it was a transaction.
    Failed(String),
}

/// The answer to the request submitted under `ticket`.
#[derive(Debug)]
pub struct Completion {
    pub ticket: u64,
    pub reply: Reply,
}

/// One file of a resource's migration list: its manifest path names it, its content hash pins it once applied.
#[derive(Debug, Clone)]
pub struct Migration {
    pub name: String,
    pub sql: String,
    pub sha256: String,
}

impl Migration {
    pub fn new(name: String, sql: String) -> Migration {
        let sha256 = Sha256::digest(sql.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Migration { name, sql, sha256 }
    }
}

enum Job {
    Run { ticket: u64, request: Request },
    Close,
}

struct Worker {
    jobs: mpsc::Sender<Job>,
    thread: JoinHandle<()>,
}

/// Creates `dir` and its missing parents; on Unix the new directories are readable by the server's user only, as the
/// namespaces hold what players registered. An existing directory keeps its permissions.
fn create_private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Opens the namespaces and owns their workers; dropping it waits until every queued request has run.
pub struct Storage {
    dir: PathBuf,
    completions: UnboundedSender<Completion>,
    workers: HashMap<String, Worker>,
}

impl Storage {
    /// Storage under `dir` (created on the first open) and the stream of answers for the server loop.
    pub fn new(dir: PathBuf) -> (Storage, UnboundedReceiver<Completion>) {
        let (completions, rx) = unbounded_channel();
        let storage = Storage {
            dir,
            completions,
            workers: HashMap::new(),
        };
        (storage, rx)
    }

    /// Opens the namespace of resource `name` and applies its pending `migrations`, blocking until done. A worker of the
    /// previous run of `name` finishes its queue first, so the new run reads what the old one wrote.
    pub fn open(&mut self, name: &str, migrations: Vec<Migration>) -> Result<Namespace, String> {
        if let Some(previous) = self.workers.remove(name) {
            let _ = previous.jobs.send(Job::Close);
            if previous.thread.join().is_err() {
                warn!("storage worker of '{name}' panicked");
            }
        }
        create_private_dir(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let path = self.dir.join(format!("{name}.sqlite3"));
        let (jobs, job_rx) = mpsc::channel();
        let (opened_tx, opened_rx) = mpsc::channel();
        let completions = self.completions.clone();
        let thread = std::thread::Builder::new()
            .name(format!("storage-{name}"))
            .spawn(move || sqlite::serve(&path, &migrations, &opened_tx, &job_rx, &completions))
            .map_err(|e| format!("storage worker: {e}"))?;
        let opened = opened_rx
            .recv()
            .unwrap_or_else(|_| Err("storage worker stopped".into()));
        if let Err(e) = opened {
            let _ = thread.join();
            return Err(e);
        }
        self.workers.insert(
            name.to_string(),
            Worker {
                jobs: jobs.clone(),
                thread,
            },
        );
        Ok(Namespace { jobs })
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        for (name, worker) in self.workers.drain() {
            let _ = worker.jobs.send(Job::Close);
            if worker.thread.join().is_err() {
                warn!("storage worker of '{name}' panicked");
            }
        }
    }
}

/// A resource's way into its namespace. Dropping it closes the namespace after the requests already queued.
pub struct Namespace {
    jobs: mpsc::Sender<Job>,
}

impl Namespace {
    /// Queues `request`; its `Completion` carries `ticket`. Err when the namespace is closed (server shutting down).
    pub fn submit(&self, ticket: u64, request: Request) -> Result<(), &'static str> {
        self.jobs
            .send(Job::Run { ticket, request })
            .map_err(|_| "storage is closed")
    }
}

impl Drop for Namespace {
    fn drop(&mut self) {
        let _ = self.jobs.send(Job::Close);
    }
}

#[cfg(test)]
mod tests;
