//! SQLite namespace: one file per resource. The authorizer is the namespace boundary: a resource statement may only
//! read and change rows, a migration may also change the schema, and only the server's own statements may touch
//! pragmas, transactions or the `_dlmp_` tables.

use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OpenFlags};
use tokio::sync::mpsc::UnboundedSender;

use super::{
    Completion, Job, MAX_NAMESPACE_BYTES, MAX_PARAMS, MAX_RESULT_BYTES, MAX_ROWS, MAX_VALUE_LEN, MIGRATION_TIME_LIMIT,
    Migration, Reply, Request, Rows, STATEMENT_TIME_LIMIT, Statement, Value,
};

const MIGRATIONS_TABLE: &str = "_dlmp_migrations";
const RESERVED_PREFIX: &str = "_dlmp_";
/// Migrations may be long files; a resource statement is held to `MAX_SQL_LEN` before it is queued.
const MAX_SQL_BYTES: i32 = 1024 * 1024;
/// VM operations between deadline checks.
const PROGRESS_STRIDE: i32 = 1000;
/// How long a statement waits for a lock held by another connection to the file (an operator's shell).
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Who the statement being prepared comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Mode {
    Server = 0,
    Migration = 1,
    Resource = 2,
}

/// State the authorizer and progress handler share with the worker; they run on its thread, inside its calls.
#[derive(Default)]
struct Guard {
    mode: AtomicU8,
    deadline: Mutex<Option<Instant>>,
    /// What the authorizer refused last, for the error the resource reads.
    denied: Mutex<Option<String>>,
}

impl Guard {
    fn mode(&self) -> Mode {
        match self.mode.load(Ordering::Relaxed) {
            1 => Mode::Migration,
            2 => Mode::Resource,
            _ => Mode::Server,
        }
    }

    fn set_mode(&self, mode: Mode) {
        self.mode.store(mode as u8, Ordering::Relaxed);
    }

    fn arm(&self, limit: Duration) {
        *self.deadline.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + limit);
        *self.denied.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn expired(&self) -> bool {
        self.deadline
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|d| Instant::now() > d)
    }
}

/// Opens the namespace at `path`, reports the outcome on `opened`, then runs `jobs` in order until `Close`.
pub(super) fn serve(
    path: &Path,
    migrations: &[Migration],
    opened: &mpsc::Sender<Result<(), String>>,
    jobs: &mpsc::Receiver<Job>,
    completions: &UnboundedSender<Completion>,
) {
    let db = match Db::open(path, migrations) {
        Ok(db) => {
            let _ = opened.send(Ok(()));
            db
        }
        Err(e) => {
            let _ = opened.send(Err(e));
            return;
        }
    };
    while let Ok(Job::Run { ticket, request }) = jobs.recv() {
        let reply = db.run(request);
        // Gone only at shutdown, when nobody waits for the answer; the write itself is done.
        let _ = completions.send(Completion { ticket, reply });
    }
}

struct Db {
    conn: Connection,
    guard: Arc<Guard>,
}

impl Db {
    fn open(path: &Path, migrations: &[Migration]) -> Result<Db, String> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut conn = Connection::open_with_flags(path, flags).map_err(|e| format!("{}: {e}", path.display()))?;
        let guard = Arc::new(Guard::default());
        configure(&mut conn, &guard).map_err(|e| format!("{}: {e}", path.display()))?;
        let db = Db { conn, guard };
        db.migrate(migrations)?;
        Ok(db)
    }

    fn migrate(&self, migrations: &[Migration]) -> Result<(), String> {
        let applied = self.applied().map_err(|e| format!("reading applied migrations: {e}"))?;
        if applied.len() > migrations.len() {
            return Err(format!(
                "the namespace has {} migrations applied, the resource declares {}",
                applied.len(),
                migrations.len()
            ));
        }
        for (i, (name, sha256)) in applied.iter().enumerate() {
            if *name != migrations[i].name || *sha256 != migrations[i].sha256 {
                return Err(format!(
                    "migration {} ('{name}') was renamed or changed after it was applied; add a new migration instead",
                    i + 1
                ));
            }
        }
        for (i, migration) in migrations.iter().enumerate().skip(applied.len()) {
            self.apply(i + 1, migration)
                .map_err(|e| format!("migration {} ('{}'): {e}", i + 1, migration.name))?;
        }
        Ok(())
    }

    fn applied(&self) -> rusqlite::Result<Vec<(String, String)>> {
        self.guard.set_mode(Mode::Server);
        self.conn.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS {MIGRATIONS_TABLE} (
                version INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                sha256 TEXT NOT NULL
            )"
        ))?;
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT name, sha256 FROM {MIGRATIONS_TABLE} ORDER BY version"))?;
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
    }

    fn apply(&self, version: usize, migration: &Migration) -> Result<(), String> {
        self.guard.set_mode(Mode::Server);
        self.conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
        let result = (|| {
            self.guard.arm(MIGRATION_TIME_LIMIT);
            self.guard.set_mode(Mode::Migration);
            let ran = self.conn.execute_batch(&migration.sql);
            self.guard.set_mode(Mode::Server);
            ran.map_err(|e| self.failure(e))?;
            self.conn
                .execute(
                    &format!("INSERT INTO {MIGRATIONS_TABLE} (version, name, sha256) VALUES (?1, ?2, ?3)"),
                    rusqlite::params![version as i64, migration.name, migration.sha256],
                )
                .map_err(|e| e.to_string())?;
            self.conn.execute_batch("COMMIT").map_err(|e| e.to_string())
        })();
        self.guard.set_mode(Mode::Server);
        if result.is_err() {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        result
    }

    fn run(&self, request: Request) -> Reply {
        let reply = match request {
            Request::Query(stmt) => {
                self.guard.arm(STATEMENT_TIME_LIMIT);
                self.query(&stmt).map(Reply::Rows)
            }
            Request::Exec(stmt) => {
                self.guard.arm(STATEMENT_TIME_LIMIT);
                self.exec(&stmt).map(Reply::Changes)
            }
            Request::Transaction(stmts) => self.transaction(&stmts).map(|()| Reply::Committed),
        };
        self.guard.set_mode(Mode::Server);
        reply.unwrap_or_else(Reply::Failed)
    }

    fn transaction(&self, stmts: &[Statement]) -> Result<(), String> {
        self.guard.set_mode(Mode::Server);
        self.conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
        self.guard.arm(STATEMENT_TIME_LIMIT);
        let mut result = Ok(());
        for (i, stmt) in stmts.iter().enumerate() {
            if let Err(e) = self.exec(stmt) {
                result = Err(format!("statement {}: {e}", i + 1));
                break;
            }
        }
        self.guard.set_mode(Mode::Server);
        if result.is_ok() {
            result = self.conn.execute_batch("COMMIT").map_err(|e| e.to_string());
        }
        if result.is_err() {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        result
    }

    fn exec(&self, stmt: &Statement) -> Result<u64, String> {
        let mut prepared = self.prepare(stmt)?;
        let changes = prepared.raw_execute().map_err(|e| self.failure(e))?;
        Ok(changes as u64)
    }

    fn query(&self, stmt: &Statement) -> Result<Rows, String> {
        let mut prepared = self.prepare(stmt)?;
        let columns: Vec<String> = prepared.column_names().map(str::to_string).collect();
        let mut bytes: usize = columns.iter().map(String::len).sum();
        let mut out = Rows {
            columns,
            rows: Vec::new(),
        };
        let mut rows = prepared.raw_query();
        while let Some(row) = rows.next().map_err(|e| self.failure(e))? {
            if out.rows.len() == MAX_ROWS {
                return Err(format!("the result has more than {MAX_ROWS} rows; page it with LIMIT"));
            }
            let mut values = Vec::with_capacity(out.columns.len());
            for i in 0..out.columns.len() {
                let value = row.get_ref(i).map_err(|e| e.to_string())?;
                bytes += value_len(value);
                values.push(read(value));
            }
            if bytes > MAX_RESULT_BYTES {
                return Err(format!(
                    "the result is over {MAX_RESULT_BYTES} bytes; page it with LIMIT"
                ));
            }
            out.rows.push(values);
        }
        Ok(out)
    }

    fn prepare(&self, stmt: &Statement) -> Result<rusqlite::Statement<'_>, String> {
        self.guard.set_mode(Mode::Resource);
        let mut prepared = self.conn.prepare(&stmt.sql).map_err(|e| self.failure(e))?;
        let expected = prepared.parameter_count();
        if expected != stmt.params.len() {
            return Err(format!(
                "the statement takes {expected} parameters, {} given",
                stmt.params.len()
            ));
        }
        for (i, value) in stmt.params.iter().enumerate() {
            prepared
                .raw_bind_parameter(i + 1, bind(value))
                .map_err(|e| self.failure(e))?;
        }
        Ok(prepared)
    }

    fn failure(&self, e: rusqlite::Error) -> String {
        if let Some(denied) = self.guard.denied.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return format!("not allowed: {denied}");
        }
        match e.sqlite_error_code() {
            Some(ErrorCode::OperationInterrupted) => "the statement ran over its time limit".into(),
            Some(ErrorCode::DiskFull) => "the storage is full".into(),
            _ => e.to_string(),
        }
    }
}

fn configure(conn: &mut Connection, guard: &Arc<Guard>) -> rusqlite::Result<()> {
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, MAX_VALUE_LEN as i32)?;
    conn.set_limit(Limit::SQLITE_LIMIT_SQL_LENGTH, MAX_SQL_BYTES)?;
    conn.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, MAX_PARAMS as i32)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    let journal: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if !journal.eq_ignore_ascii_case("wal") {
        return Err(rusqlite::Error::InvalidQuery);
    }
    // FULL: a committed write survives a power loss, not just a crash of the server.
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "foreign_keys", true)?;
    let page_size: i64 = conn.query_row("PRAGMA page_size", [], |row| row.get(0))?;
    let pages = MAX_NAMESPACE_BYTES as i64 / page_size.max(512);
    let _: i64 = conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |row| row.get(0))?;

    let auth = guard.clone();
    conn.authorizer(Some(move |ctx: AuthContext<'_>| authorize(&auth, &ctx)))?;
    let progress = guard.clone();
    conn.progress_handler(PROGRESS_STRIDE, Some(move || progress.expired()))?;
    Ok(())
}

fn authorize(guard: &Guard, ctx: &AuthContext<'_>) -> Authorization {
    let mode = guard.mode();
    if mode == Mode::Server {
        return Authorization::Allow;
    }
    match verdict(mode, &ctx.action) {
        Ok(()) => Authorization::Allow,
        Err(what) => {
            *guard.denied.lock().unwrap_or_else(|e| e.into_inner()) = Some(what);
            Authorization::Deny
        }
    }
}

// A whitelist: what SQLite adds later stays refused until it is looked at.
fn verdict(mode: Mode, action: &AuthAction<'_>) -> Result<(), String> {
    let schema = mode == Mode::Migration;
    let table = match *action {
        AuthAction::Select | AuthAction::Recursive => return Ok(()),
        AuthAction::Function { function_name } => {
            return if function_name.eq_ignore_ascii_case("load_extension") {
                Err("load_extension".into())
            } else {
                Ok(())
            };
        }
        AuthAction::Read { table_name, .. }
        | AuthAction::Insert { table_name }
        | AuthAction::Update { table_name, .. }
        | AuthAction::Delete { table_name } => table_name,
        AuthAction::CreateTable { table_name }
        | AuthAction::DropTable { table_name }
        | AuthAction::AlterTable { table_name, .. }
        | AuthAction::CreateIndex { table_name, .. }
        | AuthAction::DropIndex { table_name, .. }
        | AuthAction::CreateTrigger { table_name, .. }
        | AuthAction::DropTrigger { table_name, .. }
        | AuthAction::Analyze { table_name }
            if schema =>
        {
            table_name
        }
        AuthAction::CreateView { view_name } | AuthAction::DropView { view_name } if schema => view_name,
        AuthAction::Reindex { .. } if schema => return Ok(()),
        AuthAction::CreateTable { .. }
        | AuthAction::DropTable { .. }
        | AuthAction::AlterTable { .. }
        | AuthAction::CreateIndex { .. }
        | AuthAction::DropIndex { .. }
        | AuthAction::CreateTrigger { .. }
        | AuthAction::DropTrigger { .. }
        | AuthAction::CreateView { .. }
        | AuthAction::DropView { .. }
        | AuthAction::Reindex { .. }
        | AuthAction::Analyze { .. } => return Err("a schema change outside a migration".into()),
        AuthAction::Pragma { pragma_name, .. } => return Err(format!("PRAGMA {pragma_name}")),
        AuthAction::Transaction { .. } | AuthAction::Savepoint { .. } => {
            return Err("transaction control (use dlmp.db.transaction)".into());
        }
        AuthAction::Attach { .. } | AuthAction::Detach { .. } => return Err("ATTACH and DETACH".into()),
        _ => return Err("this statement".into()),
    };
    if table
        .get(..RESERVED_PREFIX.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(RESERVED_PREFIX))
    {
        return Err(format!("'{table}' (the {RESERVED_PREFIX} names belong to the server)"));
    }
    Ok(())
}

fn bind(value: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sql;
    match value {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(i64::from(*b)),
        Value::Int(i) => Sql::Integer(*i),
        Value::Real(r) => Sql::Real(*r),
        Value::Text(s) => Sql::Text(s.clone()),
        Value::Blob(b) => Sql::Blob(b.clone()),
    }
}

fn read(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::Int(i),
        ValueRef::Real(r) => Value::Real(r),
        ValueRef::Text(t) => match std::str::from_utf8(t) {
            Ok(s) => Value::Text(s.to_string()),
            Err(_) => Value::Blob(t.to_vec()),
        },
        ValueRef::Blob(b) => Value::Blob(b.to_vec()),
    }
}

fn value_len(value: ValueRef<'_>) -> usize {
    match value {
        ValueRef::Text(b) | ValueRef::Blob(b) => b.len(),
        _ => 8,
    }
}
