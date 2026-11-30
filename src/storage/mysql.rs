//! MySQL and MariaDB namespace (ADR 0070): a database and two users per resource. The server user makes them and keeps
//! its records of the users it made and of the migrations it applied in its own database, which no resource user can
//! reach; the owner user applies the migrations, and the request user, which can only use the rows of the resource's
//! database, runs the resource's requests on the worker's one connection.
//!
//! As on PostgreSQL, every connection lives on a storage thread and runs on that thread's own single-threaded runtime.
//! At a request's time limit the server stops its statement from a second connection; a request that still has not
//! answered a moment later has its session ended and its connection dropped.

use std::cell::Cell;
use std::collections::HashSet;
use std::error::Error as StdError;
use std::io;
use std::net::IpAddr;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use mysql_async::consts::ColumnType;
use mysql_async::prelude::Queryable;
use mysql_async::{Column, Conn, DriverError, IoError, OptsBuilder, Params, SslOpts};
use mysql_common::proto::codec::error::PacketCodecError;
use sha1::{Digest, Sha1};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::UnboundedSender;
use tokio_rustls::rustls::pki_types::CertificateDer;
use tokio_rustls::rustls::pki_types::pem::PemObject;

use super::remote::{DatabaseConfig, Failure, StorageTls, new_password, numbered, value_len};
use super::{
    Completion, Job, MAX_RESULT_BYTES, MAX_ROWS, MAX_VALUE_LEN, MIGRATION_TIME_LIMIT, Migration, Reply, Request, Rows,
    STATEMENT_TIME_LIMIT, Statement, Value, unapplied,
};

/// The oldest supported release of each product, major and minor.
const MIN_MYSQL: (u32, u32) = (8, 4);
const MIN_MARIADB: (u32, u32) = (10, 11);
/// Connections one resource user may hold: the worker's, the one that stops its statement at the time limit, and one
/// the worker dropped that the database has not closed yet.
const USER_CONNECTIONS: u32 = 3;
/// A connection attempt, from the TCP connect through TLS and authentication.
const CONNECT_TIME_LIMIT: Duration = Duration::from_secs(5);
/// How long a connection the worker closes may take to end its session before its socket is dropped; also how long
/// a worker's runtime waits for its last tasks, such as a name lookup.
const CLOSE_TIME_LIMIT: Duration = Duration::from_secs(1);
/// How long a statement stopped at its time limit has to answer before its session is ended and its connection dropped.
const DEADLINE_GRACE: Duration = Duration::from_secs(1);
/// Seconds an idle session lives: a session the server lost to a broken network gives its locks back within them.
const IDLE_SESSION_SECONDS: usize = 60;
/// The longest packet the server reads: a row as large as a whole result, with the framing of its values. A longer one
/// fails the connection before the client buffers it.
const MAX_MESSAGE: usize = MAX_RESULT_BYTES + 64 * 1024;
/// MySQL's limits on the length of a user name and a database name; MariaDB's are longer.
const MAX_USER_NAME: usize = 32;
const MAX_DATABASE_NAME: usize = 64;
/// The tables of the server user's own database.
const USERS_TABLE: &str = "dlmp_users";
const DATABASES_TABLE: &str = "dlmp_databases";
const MIGRATIONS_TABLE: &str = "dlmp_migrations";
/// The statements a resource may run: they read and change rows (ADR 0070).
const ROW_STATEMENTS: [&str; 8] = [
    "SELECT", "INSERT", "UPDATE", "DELETE", "REPLACE", "WITH", "VALUES", "TABLE",
];
/// What the owner user may do in its resource's database: change the schema and its rows, and define views, triggers
/// and routines, which run with its rights.
const OWNER_PRIVILEGES: [&str; 15] = [
    "SELECT",
    "INSERT",
    "UPDATE",
    "DELETE",
    "CREATE",
    "DROP",
    "ALTER",
    "INDEX",
    "REFERENCES",
    "CREATE VIEW",
    "SHOW VIEW",
    "TRIGGER",
    "CREATE ROUTINE",
    "ALTER ROUTINE",
    "EXECUTE",
];
/// What the request user may do there: use the rows, and call the functions the migrations made.
const REQUEST_PRIVILEGES: [&str; 5] = ["SELECT", "INSERT", "UPDATE", "DELETE", "EXECUTE"];
/// The session the server sets on every connection: strict values, UTC and InnoDB tables; the idle limit follows.
const SESSION: &str = "SET SESSION sql_mode = 'STRICT_ALL_TABLES,NO_ZERO_IN_DATE,NO_ZERO_DATE,ERROR_FOR_DIVISION_BY_ZERO,\
                       NO_ENGINE_SUBSTITUTION', time_zone = '+00:00', default_storage_engine = 'InnoDB'";

/// Server error codes the server acts on.
const ER_SERVER_SHUTDOWN: u16 = 1053;
const ER_NET_ERRORS: std::ops::RangeInclusive<u16> = 1158..=1161;
const ER_QUERY_INTERRUPTED: u16 = 1317;
const ER_CANNOT_USER: u16 = 1396;
const ER_DB_CREATE_EXISTS: u16 = 1007;
const ER_CONNECTION_KILLED: u16 = 1927;
const ER_SESSION_WAS_KILLED: u16 = 3169;
const ER_CLIENT_INTERACTION_TIMEOUT: u16 = 4031;

/// The product behind the MySQL protocol, which picks the resource's SQL and migrations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Product {
    Mysql,
    Mariadb,
}

impl Product {
    /// The name `dlmp.db.backend` gives and `[storage.migrations]` keys.
    pub(super) fn name(self) -> &'static str {
        match self {
            Product::Mysql => "mysql",
            Product::Mariadb => "mariadb",
        }
    }

    fn shown(self) -> &'static str {
        match self {
            Product::Mysql => "MySQL",
            Product::Mariadb => "MariaDB",
        }
    }
}

/// The server's MySQL or MariaDB server and the way to it, shared by the namespace workers.
pub(super) struct Server {
    config: DatabaseConfig,
    tls: Option<SslOpts>,
    product: Product,
    /// One namespace at a time makes users and grants.
    provisioning: Mutex<()>,
}

impl Server {
    /// Connects as the server user, finds the product and checks what ADR 0070 asks of the server user, then makes the
    /// server's tables in its database.
    pub(super) fn check(config: DatabaseConfig) -> Result<Server, String> {
        let mut server = Server {
            tls: tls(&config.tls)?,
            config,
            product: Product::Mysql,
            provisioning: Mutex::new(()),
        };
        server.product = std::thread::scope(|scope| {
            scope
                .spawn(|| server.check_database())
                .join()
                .unwrap_or_else(|_| Err("the MySQL check panicked".into()))
        })?;
        Ok(server)
    }

    pub(super) fn product(&self) -> Product {
        self.product
    }

    fn check_database(&self) -> Result<Product, String> {
        let config = &self.config;
        let rt = runtime()?;
        let checked = (|| {
            let mut link = self
                .connect(&rt, &config.user, &config.password, &config.database)
                .map_err(|e| format!("the database at {}:{}: {e}", config.host, config.port))?;
            let checked = self.within(
                &rt,
                &mut link,
                STATEMENT_TIME_LIMIT,
                &Progress::default(),
                async |conn| check(conn, config).await,
            );
            link.close(&rt);
            checked.map_err(Failure::text)
        })();
        rt.shutdown_timeout(CLOSE_TIME_LIMIT);
        checked
    }

    /// Connects as `user` to `database`, all of it within `CONNECT_TIME_LIMIT`.
    fn connect(&self, rt: &Runtime, user: &str, password: &str, database: &str) -> Result<Link, String> {
        let mut slot = None;
        let connected = rt.block_on(async {
            tokio::time::timeout(
                CONNECT_TIME_LIMIT,
                self.open_link(&mut slot, user, password, Some(database)),
            )
            .await
            .unwrap_or_else(|_| Err(format!("no answer within {} seconds", CONNECT_TIME_LIMIT.as_secs())))
        });
        match (connected, slot) {
            (Ok(peer), Some(conn)) => Ok(Link {
                conn,
                peer,
                user: user.to_string(),
                password: password.to_string(),
            }),
            (Err(e), _) => Err(e),
            (Ok(_), None) => Err("no connection".into()),
        }
    }

    /// Connects to each address of the host in turn and puts the connection in `slot`, which lives outside the runtime:
    /// a connection dropped inside it would leave a task behind that says goodbye to the database. Returns the address
    /// the connection went to, which a later stop of its statement must reach too.
    async fn open_link(
        &self,
        slot: &mut Option<Conn>,
        user: &str,
        password: &str,
        database: Option<&str>,
    ) -> Result<IpAddr, String> {
        let addresses = tokio::net::lookup_host((self.config.host.as_str(), self.config.port))
            .await
            .map_err(|e| e.to_string())?;
        let mut failed = format!("'{}' has no address", self.config.host);
        for address in addresses {
            match self.open_at(slot, address.ip(), user, password, database).await {
                Ok(()) => return Ok(address.ip()),
                Err(e) => failed = e,
            }
        }
        Err(failed)
    }

    async fn open_at(
        &self,
        slot: &mut Option<Conn>,
        ip: IpAddr,
        user: &str,
        password: &str,
        database: Option<&str>,
    ) -> Result<(), String> {
        let opts = OptsBuilder::default()
            .ip_or_hostname(self.config.host.clone())
            .resolved_ips(Some(vec![ip]))
            .tcp_port(self.config.port)
            .user(Some(user))
            .pass(Some(password))
            .db_name(database)
            // The server's address is the one it was given: never a local socket the database names.
            .prefer_socket(false)
            .max_allowed_packet(Some(MAX_MESSAGE))
            // Known in advance, so the client does not ask the database for it.
            .wait_timeout(Some(IDLE_SESSION_SECONDS))
            // Changes count the rows a statement matched, as on SQLite and PostgreSQL.
            .client_found_rows(true)
            .init(self.session(user))
            .ssl_opts(self.tls.clone());
        let conn = Conn::new(opts).await.map_err(|e| describe(&e))?;
        *slot = Some(conn);
        Ok(())
    }

    /// What every session of `user` runs first. A resource user's session takes no role: a role granted to it, or one
    /// the database activates at login, would reach beyond its database, and the user cannot set one again.
    fn session(&self, user: &str) -> Vec<String> {
        let mut init = vec![format!("{SESSION}, wait_timeout = {IDLE_SESSION_SECONDS}")];
        if user != self.config.user {
            init.push("SET ROLE NONE".into());
        }
        init
    }

    /// Sends `KILL QUERY` or `KILL CONNECTION` for session `id` from a second connection as the same user, which may
    /// stop its own sessions. The connection stays in `killer` for a second kill.
    async fn kill(&self, killer: &mut Option<Conn>, target: &Target<'_>, what: &str) {
        if killer.is_none() {
            let mut slot = None;
            let opened = self
                .open_at(&mut slot, target.peer, target.user, target.password, None)
                .await;
            if opened.is_err() {
                return;
            }
            *killer = slot;
        }
        if let Some(conn) = killer.as_mut() {
            // Racy by nature: the statement may end on its own first.
            let _ = conn.query_drop(format!("KILL {what} {}", target.id)).await;
        }
    }

    /// Runs `work` on the link's connection within `limit`. Past it, `progress` turns overdue, so the work sends no
    /// further statement, and the server stops the statement under way and gives it `DEADLINE_GRACE` to answer: a
    /// request that answers keeps the connection. One that does not has its session ended, and the connection must be
    /// dropped: `Failure::Late`, which says whether the commit was under way.
    fn within<T>(
        &self,
        rt: &Runtime,
        link: &mut Link,
        limit: Duration,
        progress: &Progress,
        work: impl AsyncFnOnce(&mut Conn) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let target = Target {
            id: link.conn.id(),
            peer: link.peer,
            user: &link.user,
            password: &link.password,
        };
        // Outside the runtime, so dropping it does not leave a task behind.
        let mut killer = None;
        progress.deadline.set(Some(Instant::now() + limit));
        let result = rt.block_on(async {
            let mut work = std::pin::pin!(work(&mut link.conn));
            if let Ok(result) = tokio::time::timeout(limit, &mut work).await {
                return result;
            }
            progress.overdue.set(true);
            let _ = tokio::time::timeout(CONNECT_TIME_LIMIT, self.kill(&mut killer, &target, "QUERY")).await;
            match tokio::time::timeout(DEADLINE_GRACE, &mut work).await {
                // The commit had been sent before the deadline, and it went through.
                Ok(Ok(value)) => Ok(value),
                Ok(Err(_)) if progress.committing.get() => Err(Failure::Late(
                    "the request ran over its time limit during the commit; it may have been applied".into(),
                )),
                // Rolled back already: the request's own answer came after the stop.
                Ok(Err(Failure::Refused(_))) => Err(Failure::Refused("the request ran over its time limit".into())),
                // Past the deadline a broken connection ends the request too: running it again would start a new limit.
                Ok(Err(Failure::Broken { .. })) => Err(Failure::Late("the request ran over its time limit".into())),
                Ok(Err(other)) => Err(other),
                Err(_) => {
                    // The session would keep its locks until the database notices the dropped connection.
                    let _ = tokio::time::timeout(CLOSE_TIME_LIMIT, self.kill(&mut killer, &target, "CONNECTION")).await;
                    Err(Failure::Late(if progress.committing.get() {
                        "the request ran over its time limit during the commit; it may have been applied".into()
                    } else {
                        "the request ran over its time limit".into()
                    }))
                }
            }
        });
        drop(killer);
        result
    }
}

/// How far a request got, shared by the request and `Server::within`.
#[derive(Default)]
struct Progress {
    /// The commit was sent: from then on the request may have been applied.
    committing: Cell<bool>,
    /// The time limit passed: the request sends no further statement and no commit.
    overdue: Cell<bool>,
    /// When the limit passes. The work may be polled past it before `overdue` is set, as the timer is checked after
    /// the work, so the clock decides too.
    deadline: Cell<Option<Instant>>,
}

impl Progress {
    fn on_time(&self) -> Result<(), Failure> {
        if self.overdue.get() || self.deadline.get().is_some_and(|deadline| Instant::now() >= deadline) {
            return Err(Failure::Refused("the request ran over its time limit".into()));
        }
        Ok(())
    }
}

/// The session a stop of its statement goes to.
struct Target<'a> {
    id: u32,
    peer: IpAddr,
    user: &'a str,
    password: &'a str,
}

/// The client's TLS settings: TLS 1.2 or later, the certificate and host name checked against the CA certificates in
/// the file only.
fn tls(tls: &StorageTls) -> Result<Option<SslOpts>, String> {
    let StorageTls::Verify(ca_file) = tls else {
        return Ok(None);
    };
    let failed = |e: &dyn std::fmt::Display| format!("{}: {e}", ca_file.display());
    let pem = std::fs::read(ca_file).map_err(|e| failed(&e))?;
    let mut found = false;
    for cert in CertificateDer::pem_slice_iter(&pem) {
        cert.map_err(|e| failed(&e))?;
        found = true;
    }
    if !found {
        return Err(failed(&"no CA certificate in the file"));
    }
    Ok(Some(
        SslOpts::default()
            .with_root_certs(vec![pem.into()])
            .with_disable_built_in_roots(true),
    ))
}

fn runtime() -> Result<Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("the storage runtime: {e}"))
}

/// The product and release in `version`, as `VERSION()` gives it: `8.4.7` or `11.8.3-MariaDB-ubu2404`.
fn product_of(version: &str) -> Option<(Product, (u32, u32))> {
    let product = if version.contains("MariaDB") {
        Product::Mariadb
    } else {
        Product::Mysql
    };
    let mut numbers = version
        .split(|c: char| !c.is_ascii_digit())
        .map(|part| part.parse::<u32>());
    let major = numbers.next()?.ok()?;
    let minor = numbers.next()?.ok()?;
    Some((product, (major, minor)))
}

/// The checks of ADR 0070 on the server user, then the server's own tables.
async fn check(conn: &mut Conn, config: &DatabaseConfig) -> Result<Product, Failure> {
    let refused = Failure::Refused;
    let version: String = conn
        .query_first("SELECT VERSION()")
        .await
        .map_err(|e| failure(&e))?
        .unwrap_or_default();
    let Some((product, release)) = product_of(&version) else {
        return Err(refused(format!("the database server reports the version '{version}'")));
    };
    let oldest = match product {
        Product::Mysql => MIN_MYSQL,
        Product::Mariadb => MIN_MARIADB,
    };
    if release < oldest {
        return Err(refused(format!(
            "{} {version} is too old: {}.{} or later is needed",
            product.shown(),
            oldest.0,
            oldest.1
        )));
    }
    let pattern = format!("{}\\_%", escape_wildcards(&config.database));
    let grant = format!(
        "GRANT ALL PRIVILEGES ON {}.* TO {} WITH GRANT OPTION",
        ident(&pattern),
        account(&config.user)
    );
    if product == Product::Mysql {
        // With it on, MySQL reads the wildcard of a database grant as a literal character.
        let partial: Option<i64> = conn
            .query_first("SELECT @@global.partial_revokes")
            .await
            .map_err(|e| failure(&e))?;
        if partial == Some(1) {
            return Err(refused(format!(
                "MySQL's partial_revokes is on, so a grant on the databases {pattern} cannot cover the resources' \
                 databases; the server needs it off"
            )));
        }
    }
    let current = "(SELECT CONCAT('''', SUBSTRING_INDEX(CURRENT_USER(), '@', 1), '''@''', \
                   SUBSTRING_INDEX(CURRENT_USER(), '@', -1), ''''))";
    let creates_users: Option<i64> = conn
        .exec_first(
            format!(
                "SELECT 1 FROM information_schema.USER_PRIVILEGES WHERE GRANTEE = {current} \
                 AND PRIVILEGE_TYPE = 'CREATE USER'"
            ),
            (),
        )
        .await
        .map_err(|e| failure(&e))?;
    if creates_users.is_none() {
        return Err(refused(format!(
            "the user '{}' needs the CREATE USER privilege: GRANT CREATE USER ON *.* TO {}",
            config.user,
            account(&config.user)
        )));
    }
    let granted: Vec<String> = conn
        .exec(
            format!(
                "SELECT PRIVILEGE_TYPE FROM information_schema.SCHEMA_PRIVILEGES WHERE GRANTEE = {current} \
                 AND TABLE_SCHEMA = ? AND IS_GRANTABLE = 'YES'"
            ),
            (pattern.as_str(),),
        )
        .await
        .map_err(|e| failure(&e))?;
    let granted: HashSet<&str> = granted.iter().map(String::as_str).collect();
    if let Some(missing) = OWNER_PRIVILEGES.iter().find(|p| !granted.contains(*p)) {
        return Err(refused(format!(
            "the user '{}' cannot grant {missing} on the databases {pattern}, where the resources' databases live: {grant}",
            config.user
        )));
    }
    // A default MySQL logs its binary log, and then only a user with SUPER may define triggers and stored functions.
    let logging: Option<(i64, i64)> = conn
        .query_first("SELECT @@global.log_bin, @@global.log_bin_trust_function_creators")
        .await
        .map_err(|e| failure(&e))?;
    if logging == Some((1, 0)) {
        tracing::warn!(
            "storage: {} keeps a binary log and log_bin_trust_function_creators is off, so a resource's migrations \
             cannot create triggers or stored functions; set it on to allow them",
            product.shown()
        );
    }
    conn.query_drop(format!(
        "CREATE TABLE IF NOT EXISTS {USERS_TABLE} (
             name VARCHAR(128) NOT NULL PRIMARY KEY,
             resource VARCHAR(64) NOT NULL
         ) ENGINE = InnoDB;
         CREATE TABLE IF NOT EXISTS {DATABASES_TABLE} (
             name VARCHAR(64) NOT NULL PRIMARY KEY,
             resource VARCHAR(64) NOT NULL
         ) ENGINE = InnoDB;
         CREATE TABLE IF NOT EXISTS {MIGRATIONS_TABLE} (
             resource VARCHAR(64) NOT NULL,
             number INT NOT NULL,
             name TEXT NOT NULL,
             sha256 CHAR(64) NOT NULL,
             state VARCHAR(16) NOT NULL,
             changed_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
             PRIMARY KEY (resource, number)
         ) ENGINE = InnoDB"
    ))
    .await
    .map_err(|e| failure(&e))?;
    Ok(product)
}

/// A connection, and what a stop of its statement needs: the address it went to and the user it logged in as.
struct Link {
    conn: Conn,
    peer: IpAddr,
    user: String,
    password: String,
}

impl Link {
    /// Ends the session, so the database does not log a lost connection.
    fn close(self, rt: &Runtime) {
        let _ = rt.block_on(async { tokio::time::timeout(CLOSE_TIME_LIMIT, self.conn.disconnect()).await });
    }

    /// Drops the socket at once: the connection's request was stopped or the connection is past use. Outside the
    /// runtime, the client leaves no task behind to say goodbye.
    fn drop_now(self) {
        drop(self);
    }
}

/// Opens the namespace of resource `name`, reports the outcome on `opened`, then runs `jobs` in order until `Close`.
pub(super) fn serve(
    server: &Server,
    name: &str,
    migrations: &[Migration],
    opened: &mpsc::Sender<Result<(), String>>,
    jobs: &mpsc::Receiver<Job>,
    completions: &UnboundedSender<Completion>,
) {
    let rt = match runtime() {
        Ok(rt) => rt,
        Err(e) => {
            let _ = opened.send(Err(e));
            return;
        }
    };
    match Namespace::open(server, &rt, name, migrations) {
        Ok(mut namespace) => {
            let _ = opened.send(Ok(()));
            while let Ok(Job::Run { ticket, request }) = jobs.recv() {
                let reply = namespace.run(request);
                // Gone only at shutdown, when nobody waits for the answer; the write itself is done.
                let _ = completions.send(Completion { ticket, reply });
            }
            namespace.close();
        }
        Err(e) => {
            let _ = opened.send(Err(e));
        }
    }
    rt.shutdown_timeout(CLOSE_TIME_LIMIT);
}

/// The names of a resource's database and users, after the server user's database. A resource name has no dot, so no
/// two resources share a user name.
struct Names {
    resource: String,
    database: String,
    owner: String,
    requests: String,
}

impl Names {
    fn of(server_database: &str, resource: &str) -> Result<Names, String> {
        let names = Names {
            resource: resource.to_string(),
            database: format!("{server_database}_{resource}"),
            owner: format!("{server_database}.{resource}.owner"),
            requests: format!("{server_database}.{resource}"),
        };
        if names.database.len() > MAX_DATABASE_NAME {
            return Err(format!(
                "the database name '{}' is over {MAX_DATABASE_NAME} bytes; use a shorter server database or resource \
                 name",
                names.database
            ));
        }
        if names.owner.len() > MAX_USER_NAME {
            return Err(format!(
                "the user name '{}' is over {MAX_USER_NAME} bytes; use a shorter server database or resource name",
                names.owner
            ));
        }
        Ok(names)
    }
}

struct Namespace<'a> {
    server: &'a Server,
    rt: &'a Runtime,
    names: Names,
    password: String,
    /// None after the connection broke or was dropped, until the next request connects again.
    link: Option<Link>,
    /// After a failed connection attempt or a request past its deadline: until when the requests fail without
    /// another attempt, and why.
    unreachable: Option<(Instant, String)>,
}

impl<'a> Namespace<'a> {
    fn open(
        server: &'a Server,
        rt: &'a Runtime,
        resource: &str,
        migrations: &[Migration],
    ) -> Result<Namespace<'a>, String> {
        let names = Names::of(&server.config.database, resource)?;
        let owner_password = resource_password()?;
        let password = resource_password()?;
        let mut admin = server
            .connect(
                rt,
                &server.config.user,
                &server.config.password,
                &server.config.database,
            )
            .map_err(|e| format!("connecting as the server user: {e}"))?;
        let prepared = {
            let _one = server.provisioning.lock().unwrap_or_else(|e| e.into_inner());
            server.within(
                rt,
                &mut admin,
                STATEMENT_TIME_LIMIT,
                &Progress::default(),
                async |conn| provision(conn, server.product, &names, &owner_password, &password).await,
            )
        };
        let migrated = prepared
            .map_err(|e| format!("preparing the namespace: {}", e.text()))
            .and_then(|()| {
                let mut owner = server
                    .connect(rt, &names.owner, &owner_password, &names.database)
                    .map_err(|e| format!("connecting as '{}': {e}", names.owner))?;
                let migrated = confined(server, rt, &mut owner, &names)
                    .and_then(|()| migrate(server, rt, &mut admin, &mut owner, &names, migrations));
                owner.close(rt);
                migrated
            });
        admin.close(rt);
        migrated?;
        let mut link = server
            .connect(rt, &names.requests, &password, &names.database)
            .map_err(|e| format!("connecting as '{}': {e}", names.requests))?;
        if let Err(e) = confined(server, rt, &mut link, &names) {
            link.close(rt);
            return Err(e);
        }
        Ok(Namespace {
            server,
            rt,
            names,
            password,
            link: Some(link),
            unreachable: None,
        })
    }

    fn run(&mut self, request: Request) -> Reply {
        let statements: Vec<&Statement> = match &request {
            Request::Query(stmt) | Request::Exec(stmt) => vec![stmt],
            Request::Transaction(stmts) => stmts.iter().collect(),
        };
        for (i, stmt) in statements.iter().enumerate() {
            if let Err(e) = row_statement(&stmt.sql) {
                return Reply::Failed(numbered(&request, i, &e));
            }
        }
        // A request whose connection broke before its commit applied nothing, so it runs again once on a new one: a
        // connection the database closed while idle is noticed only by the next request.
        let mut again = true;
        loop {
            let mut link = match self.link.take() {
                Some(link) => link,
                None => match self.reconnect() {
                    Ok(link) => link,
                    Err(e) => return Reply::Failed(e),
                },
            };
            let progress = Progress::default();
            let result = self
                .server
                .within(self.rt, &mut link, STATEMENT_TIME_LIMIT, &progress, async |conn| {
                    answer(conn, &request, &progress).await
                });
            match result {
                Ok(reply) => {
                    self.link = Some(link);
                    return reply;
                }
                Err(Failure::Refused(e)) => {
                    self.link = Some(link);
                    return Reply::Failed(e);
                }
                Err(Failure::Broken { maybe_applied: false }) if again => {
                    again = false;
                    link.drop_now();
                }
                // A database that takes logins but not statements, or drops them, would cost every queued request its
                // deadline or two connections.
                Err(Failure::Late(e)) => {
                    link.drop_now();
                    self.hold("the database did not answer the previous request in time, the request did not run");
                    return Reply::Failed(e);
                }
                Err(broken @ Failure::Broken { .. }) => {
                    link.drop_now();
                    self.hold("the connection to the database broke on the previous request, the request did not run");
                    return Reply::Failed(broken.text());
                }
                Err(failure) => {
                    link.drop_now();
                    return Reply::Failed(failure.text());
                }
            }
        }
    }

    /// Fails the requests of the next `CONNECT_TIME_LIMIT` at once with `why`, without a connection attempt.
    fn hold(&mut self, why: &str) {
        self.unreachable = Some((Instant::now() + CONNECT_TIME_LIMIT, why.to_string()));
    }

    /// A new connection for the requests. While the database cannot be reached, the worker tries at most once per
    /// `CONNECT_TIME_LIMIT` and fails the requests in between at once, so its queue drains during an outage.
    fn reconnect(&mut self) -> Result<Link, String> {
        if let Some((until, why)) = &self.unreachable
            && Instant::now() < *until
        {
            return Err(why.clone());
        }
        match self
            .server
            .connect(self.rt, &self.names.requests, &self.password, &self.names.database)
        {
            Ok(link) => {
                self.unreachable = None;
                Ok(link)
            }
            Err(e) => {
                let why = format!("the database is unreachable, the request did not run: {e}");
                self.unreachable = Some((Instant::now() + CONNECT_TIME_LIMIT, why.clone()));
                Err(why)
            }
        }
    }

    fn close(mut self) {
        if let Some(link) = self.link.take() {
            link.close(self.rt);
        }
    }
}

/// Makes the users and the database of `names`, gives the users `owner_password` and `password` and exactly their
/// rights; run as the server user.
async fn provision(
    admin: &mut Conn,
    product: Product,
    names: &Names,
    owner_password: &str,
    password: &str,
) -> Result<(), Failure> {
    let failed = |e: mysql_async::Error| failure(&e);
    for (user, secret) in [(&names.owner, owner_password), (&names.requests, password)] {
        let quoted = account(user);
        let identified = identified(product, secret);
        let limit = format!("WITH MAX_USER_CONNECTIONS {USER_CONNECTIONS}");
        let made: Option<String> = admin
            .exec_first(format!("SELECT resource FROM {USERS_TABLE} WHERE name = ?"), (user,))
            .await
            .map_err(failed)?;
        match made {
            None => {
                match admin
                    .query_drop(format!("CREATE USER {quoted} {identified} {limit}"))
                    .await
                {
                    Err(mysql_async::Error::Server(e)) if e.code == ER_CANNOT_USER => {
                        return Err(Failure::Refused(format!(
                            "the user '{user}' exists but the server did not make it; drop or rename it"
                        )));
                    }
                    made => made.map_err(failed)?,
                }
                admin
                    .exec_drop(
                        format!("INSERT INTO {USERS_TABLE} (name, resource) VALUES (?, ?)"),
                        (user, &names.resource),
                    )
                    .await
                    .map_err(failed)?;
            }
            // The operator may have dropped it since. Not `CREATE USER IF NOT EXISTS`: MySQL refuses that for an
            // existing user who defined a routine.
            Some(_) => match admin
                .query_drop(format!("ALTER USER {quoted} {identified} {limit}"))
                .await
            {
                Err(mysql_async::Error::Server(e)) if e.code == ER_CANNOT_USER => admin
                    .query_drop(format!("CREATE USER {quoted} {identified} {limit}"))
                    .await
                    .map_err(failed)?,
                altered => altered.map_err(failed)?,
            },
        }
        admin
            .query_drop(format!("REVOKE ALL PRIVILEGES, GRANT OPTION FROM {quoted}"))
            .await
            .map_err(failed)?;
    }
    // Grants reach every table of the database, so it must be one the server made.
    let made: Option<String> = admin
        .exec_first(
            format!("SELECT resource FROM {DATABASES_TABLE} WHERE name = ?"),
            (&names.database,),
        )
        .await
        .map_err(failed)?;
    let quoted = ident(&names.database);
    match made {
        None => {
            match admin
                .query_drop(format!("CREATE DATABASE {quoted} CHARACTER SET utf8mb4"))
                .await
            {
                Err(mysql_async::Error::Server(e)) if e.code == ER_DB_CREATE_EXISTS => {
                    return Err(Failure::Refused(format!(
                        "the database '{}' exists but the server did not make it; drop or rename it",
                        names.database
                    )));
                }
                made => made.map_err(failed)?,
            }
            admin
                .exec_drop(
                    format!("INSERT INTO {DATABASES_TABLE} (name, resource) VALUES (?, ?)"),
                    (&names.database, &names.resource),
                )
                .await
                .map_err(failed)?;
        }
        Some(_) => {
            let exists: Option<String> = admin
                .exec_first(
                    "SELECT SCHEMA_NAME FROM information_schema.SCHEMATA WHERE SCHEMA_NAME = ?",
                    (&names.database,),
                )
                .await
                .map_err(failed)?;
            if exists.is_none() {
                // Made again empty, it would not get the tables of the migrations recorded as applied.
                let recorded: Option<u64> = admin
                    .exec_first(
                        format!("SELECT COUNT(*) FROM {MIGRATIONS_TABLE} WHERE resource = ?"),
                        (&names.resource,),
                    )
                    .await
                    .map_err(failed)?;
                if recorded.unwrap_or(0) > 0 {
                    return Err(Failure::Refused(format!(
                        "the database '{}' is gone, but the server's {MIGRATIONS_TABLE} records migrations of resource \
                         '{}'; restore the database, or delete the resource's rows from {MIGRATIONS_TABLE} to start it \
                         empty",
                        names.database, names.resource
                    )));
                }
                admin
                    .query_drop(format!("CREATE DATABASE {quoted} CHARACTER SET utf8mb4"))
                    .await
                    .map_err(failed)?;
            }
        }
    }
    // Escaped: in a grant, `_` and `%` in a database name are wildcards.
    let database = ident(&escape_wildcards(&names.database));
    admin
        .query_drop(format!(
            "GRANT {} ON {database}.* TO {};
             GRANT {} ON {database}.* TO {}",
            OWNER_PRIVILEGES.join(", "),
            account(&names.owner),
            REQUEST_PRIVILEGES.join(", "),
            account(&names.requests),
        ))
        .await
        .map_err(failed)
}

/// Applies the pending `migrations` as the owner user and records them as the server user. MySQL and MariaDB commit
/// every schema change at once, so a migration that failed may be partly applied: its record stays `started`, and the namespace does not open until the operator has repaired the database.
fn migrate(
    server: &Server,
    rt: &Runtime,
    admin: &mut Link,
    owner: &mut Link,
    names: &Names,
    migrations: &[Migration],
) -> Result<(), String> {
    let none = Progress::default();
    let resource = names.resource.as_str();
    let recorded: Vec<(String, String, String)> = server
        .within(rt, admin, STATEMENT_TIME_LIMIT, &none, async |conn| {
            conn.exec(
                format!("SELECT name, sha256, state FROM {MIGRATIONS_TABLE} WHERE resource = ? ORDER BY number"),
                (resource,),
            )
            .await
            .map_err(|e| failure(&e))
        })
        .map_err(|e| format!("reading applied migrations: {}", e.text()))?;
    if let Some((i, (name, _, _))) = recorded
        .iter()
        .enumerate()
        .find(|(_, (_, _, state))| state != "applied")
    {
        return Err(unfinished(server, names, i, name));
    }
    let applied: Vec<(String, String)> = recorded.into_iter().map(|(name, sha256, _)| (name, sha256)).collect();
    let pending = unapplied(&applied, migrations)?;
    transactional(server, rt, owner, names)?;
    for (i, migration) in migrations.iter().enumerate().skip(pending) {
        let number = (i + 1) as u64;
        let record = |sql: String, rt: &Runtime, admin: &mut Link| {
            server.within(rt, admin, STATEMENT_TIME_LIMIT, &Progress::default(), async |conn| {
                conn.exec_drop(sql, (resource, number)).await.map_err(|e| failure(&e))
            })
        };
        server
            .within(rt, admin, STATEMENT_TIME_LIMIT, &none, async |conn| {
                conn.exec_drop(
                    format!(
                        "INSERT INTO {MIGRATIONS_TABLE} (resource, number, name, sha256, state)
                         VALUES (?, ?, ?, ?, 'started')"
                    ),
                    (resource, number, &migration.name, &migration.sha256),
                )
                .await
                .map_err(|e| failure(&e))
            })
            .map_err(|e| format!("recording migration {number} ('{}'): {}", migration.name, e.text()))?;
        let progress = Progress::default();
        // Any failure may have changed the database: a statement that fails, even with a syntax error, may come
        // after a `CALL`, a `CREATE OR REPLACE` or a function that changed it, and a routine can raise any error.
        server
            .within(rt, owner, MIGRATION_TIME_LIMIT, &progress, async |conn| {
                run_script(conn, &migration.sql, &progress).await
            })
            .map_err(|e| {
                format!(
                    "migration {number} ('{}'): {}; {}",
                    migration.name,
                    e.text(),
                    unfinished(server, names, i, &migration.name)
                )
            })?;
        transactional(server, rt, owner, names)
            .map_err(|e| format!("migration {number} ('{}'): {e}", migration.name))?;
        record(
            format!("UPDATE {MIGRATIONS_TABLE} SET state = 'applied' WHERE resource = ? AND number = ?"),
            rt,
            admin,
        )
        .map_err(|e| format!("recording migration {number} ('{}'): {}", migration.name, e.text()))?;
    }
    Ok(())
}

/// What the operator does about migration `i` that did not finish.
fn unfinished(server: &Server, names: &Names, i: usize, name: &str) -> String {
    format!(
        "migration {} ('{name}') did not finish, and {} cannot roll back a schema change, so the database '{}' may hold \
         part of it. Repair the database, then delete the row of resource '{}', number {}, from {}.{MIGRATIONS_TABLE} \
         to run the migration again, or set its state to 'applied' if the migration is complete",
        i + 1,
        server.product.shown(),
        names.database,
        names.resource,
        i + 1,
        server.config.database
    )
}

/// Runs a migration's statements in order and commits a transaction it left open, unless the time limit passed.
async fn run_script(conn: &mut Conn, sql: &str, progress: &Progress) -> Result<(), Failure> {
    let result = conn.query_iter(sql).await.map_err(|e| failure(&e))?;
    result.drop_result().await.map_err(|e| failure(&e))?;
    progress.on_time()?;
    conn.query_drop("COMMIT").await.map_err(|e| failure(&e))
}

/// Refuses a resource user whose grants reach beyond its database, as a grant to `PUBLIC` on MariaDB or a role does:
/// the user would reach another resource's rows or the server's records.
fn confined(server: &Server, rt: &Runtime, link: &mut Link, names: &Names) -> Result<(), String> {
    let grants: Vec<String> = server
        .within(rt, link, STATEMENT_TIME_LIMIT, &Progress::default(), async |conn| {
            conn.query("SHOW GRANTS").await.map_err(|e| failure(&e))
        })
        .map_err(|e| format!("reading the grants of '{}': {}", link.user, e.text()))?;
    match beyond(&grants, &names.database) {
        Some(grant) => Err(format!(
            "the user '{}' has a grant beyond its database, which would break the resources' isolation: {grant}; \
             revoke it",
            link.user
        )),
        None => Ok(()),
    }
}

/// Refuses a table whose engine cannot roll back, as a request's rollback would leave its rows changed.
fn transactional(server: &Server, rt: &Runtime, owner: &mut Link, names: &Names) -> Result<(), String> {
    let tables: Vec<(String, Option<String>)> = server
        .within(rt, owner, STATEMENT_TIME_LIMIT, &Progress::default(), async |conn| {
            conn.exec(
                "SELECT TABLE_NAME, ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? \
                 AND TABLE_TYPE IN ('BASE TABLE', 'SYSTEM VERSIONED') AND (ENGINE IS NULL OR ENGINE <> 'InnoDB')",
                (&names.database,),
            )
            .await
            .map_err(|e| failure(&e))
        })
        .map_err(|e| format!("reading the tables' engines: {}", e.text()))?;
    match tables.first() {
        Some((table, engine)) => Err(format!(
            "the table '{table}' uses the engine {}, which cannot roll back a request; a resource's tables use InnoDB",
            engine.as_deref().unwrap_or("NULL")
        )),
        None => Ok(()),
    }
}

/// The first of `grants`, as `SHOW GRANTS` lists them, that gives more than a login and rights on `database`.
fn beyond<'a>(grants: &'a [String], database: &str) -> Option<&'a String> {
    let own = format!(" ON {}.* TO ", ident(&escape_wildcards(database)));
    grants
        .iter()
        .find(|grant| !grant.starts_with("GRANT USAGE ON *.* TO ") && !grant.contains(&own))
}

// Every request runs in a transaction of its own, so only a break during the commit leaves its outcome unknown.
async fn answer(conn: &mut Conn, request: &Request, progress: &Progress) -> Result<Reply, Failure> {
    conn.query_drop("START TRANSACTION").await.map_err(|e| failure(&e))?;
    let reply = async {
        Ok(match request {
            Request::Query(stmt) => Reply::Rows(read_rows(conn, stmt, progress).await?),
            Request::Exec(stmt) => Reply::Changes(execute(conn, stmt, progress).await?),
            Request::Transaction(stmts) => {
                for (i, stmt) in stmts.iter().enumerate() {
                    execute(conn, stmt, progress).await.map_err(|e| e.of_statement(i))?;
                }
                Reply::Committed
            }
        })
    }
    .await
    .and_then(|reply| progress.on_time().map(|()| reply));
    match reply {
        Ok(reply) => {
            progress.committing.set(true);
            conn.query_drop("COMMIT").await.map_err(|e| match failure(&e) {
                Failure::Refused(e) => Failure::Refused(e),
                _ => Failure::Broken { maybe_applied: true },
            })?;
            Ok(reply)
        }
        Err(e) => {
            // Before the answer, so the rows the request locked are free when the resource hears of it.
            if matches!(e, Failure::Refused(_)) {
                let _ = conn.query_drop("ROLLBACK").await;
            }
            Err(e)
        }
    }
}

async fn execute(conn: &mut Conn, stmt: &Statement, progress: &Progress) -> Result<u64, Failure> {
    let prepared = prepare(conn, stmt).await?;
    progress.on_time()?;
    // As on SQLite: rows come back only from a query, so a batch never drops a result unseen.
    if prepared.num_columns() > 0 {
        return Err(Failure::Refused(
            "the statement returns rows; dlmp.db.query reads them".into(),
        ));
    }
    conn.exec_drop(&prepared, params(stmt)?)
        .await
        .map_err(|e| failure(&e))?;
    Ok(conn.affected_rows())
}

async fn read_rows(conn: &mut Conn, stmt: &Statement, progress: &Progress) -> Result<Rows, Failure> {
    let prepared = prepare(conn, stmt).await?;
    progress.on_time()?;
    if let Some(e) = prepared.columns().iter().find_map(unreadable) {
        return Err(Failure::Refused(e));
    }
    let mut result = conn
        .exec_iter(&prepared, params(stmt)?)
        .await
        .map_err(|e| failure(&e))?;
    let columns = result.columns().unwrap_or_else(|| prepared.columns());
    if let Some(e) = columns.iter().find_map(unreadable) {
        return refuse(result, e).await;
    }
    let names: Vec<String> = columns.iter().map(|c| c.name_str().into_owned()).collect();
    let mut bytes: usize = names.iter().map(String::len).sum();
    let mut out = Rows {
        columns: names,
        rows: Vec::new(),
    };
    while let Some(row) = result.next().await.map_err(|e| failure(&e))? {
        if out.rows.len() == MAX_ROWS {
            return refuse(
                result,
                format!("the result has more than {MAX_ROWS} rows; page it with LIMIT"),
            )
            .await;
        }
        let mut values = Vec::with_capacity(columns.len());
        for (value, column) in row.unwrap_raw().into_iter().zip(columns.iter()) {
            match read(value, column) {
                Ok(value) => {
                    bytes += value_len(&value);
                    values.push(value);
                }
                Err(e) => return refuse(result, e).await,
            }
        }
        if bytes > MAX_RESULT_BYTES {
            return refuse(
                result,
                format!("the result is over {MAX_RESULT_BYTES} bytes; page it with LIMIT"),
            )
            .await;
        }
        out.rows.push(values);
    }
    Ok(out)
}

/// Refuses a result past its limits. The rest of it is read and dropped, so the connection can roll the request back
/// before its answer and serve the next one; the request's time limit bounds the reading.
async fn refuse(
    result: mysql_async::QueryResult<'_, 'static, mysql_async::BinaryProtocol>,
    why: String,
) -> Result<Rows, Failure> {
    result.drop_result().await.map_err(|e| failure(&e))?;
    Err(Failure::Refused(why))
}

async fn prepare(conn: &mut Conn, stmt: &Statement) -> Result<mysql_async::Statement, Failure> {
    let prepared = conn.prep(stmt.sql.as_str()).await.map_err(|e| failure(&e))?;
    let expected = usize::from(prepared.num_params());
    if expected != stmt.params.len() {
        return Err(Failure::Refused(format!(
            "the statement takes {expected} parameters, {} given",
            stmt.params.len()
        )));
    }
    Ok(prepared)
}

/// The statement's parameters as the binary protocol sends them; the database converts each to the type of its place.
fn params(stmt: &Statement) -> Result<Params, Failure> {
    let mut out = Vec::with_capacity(stmt.params.len());
    for (i, value) in stmt.params.iter().enumerate() {
        out.push(match value {
            Value::Null => mysql_async::Value::NULL,
            Value::Bool(b) => mysql_async::Value::Int(i64::from(*b)),
            Value::Int(n) => mysql_async::Value::Int(*n),
            Value::Real(r) if !r.is_finite() => {
                return Err(Failure::Refused(format!(
                    "parameter {}: {r} cannot be stored, as the database has no NaN or infinity",
                    i + 1
                )));
            }
            Value::Real(r) => mysql_async::Value::Double(*r),
            Value::Text(s) => mysql_async::Value::Bytes(s.as_bytes().to_vec()),
            Value::Blob(b) => mysql_async::Value::Bytes(b.clone()),
        });
    }
    Ok(if out.is_empty() {
        Params::Empty
    } else {
        Params::Positional(out)
    })
}

/// Why a column of this type cannot be read, with the cast that makes it readable; None for a readable one (ADR 0070).
fn unreadable(column: &Column) -> Option<String> {
    use ColumnType::*;
    let cast = match column.column_type() {
        MYSQL_TYPE_NULL
        | MYSQL_TYPE_TINY
        | MYSQL_TYPE_SHORT
        | MYSQL_TYPE_INT24
        | MYSQL_TYPE_LONG
        | MYSQL_TYPE_LONGLONG
        | MYSQL_TYPE_FLOAT
        | MYSQL_TYPE_DOUBLE
        | MYSQL_TYPE_VARCHAR
        | MYSQL_TYPE_VAR_STRING
        | MYSQL_TYPE_STRING
        | MYSQL_TYPE_TINY_BLOB
        | MYSQL_TYPE_MEDIUM_BLOB
        | MYSQL_TYPE_LONG_BLOB
        | MYSQL_TYPE_BLOB
        | MYSQL_TYPE_ENUM
        | MYSQL_TYPE_SET => return None,
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => "DOUBLE",
        _ => "CHAR",
    };
    let name = column.name_str();
    let ty = format!("{:?}", column.column_type());
    Some(format!(
        "the column '{name}' has the type {}; cast it in the SQL, as CAST({name} AS {cast})",
        ty.trim_start_matches("MYSQL_TYPE_")
    ))
}

/// The Lua value of `value`, read from a column of a readable type.
fn read(value: Option<mysql_async::Value>, column: &Column) -> Result<Value, String> {
    use mysql_async::Value as My;
    // The binary character set marks bytes; any other is text, which the session sends as UTF-8.
    const BINARY: u16 = 63;
    let name = column.name_str();
    Ok(match value.unwrap_or(My::NULL) {
        My::NULL => Value::Null,
        My::Int(n) => Value::Int(n),
        My::UInt(n) => Value::Int(i64::try_from(n).map_err(|_| {
            format!("a value in the column '{name}' is over the largest integer a resource reads, 2^63 - 1")
        })?),
        My::Float(r) => Value::Real(r.into()),
        My::Double(r) => Value::Real(r),
        My::Bytes(b) if b.len() > MAX_VALUE_LEN => {
            return Err(format!("a value in the column '{name}' is over {MAX_VALUE_LEN} bytes"));
        }
        My::Bytes(b) if column.character_set() == BINARY => Value::Blob(b),
        My::Bytes(b) => {
            Value::Text(String::from_utf8(b).map_err(|_| format!("a value in the column '{name}' is not UTF-8 text"))?)
        }
        My::Date(..) | My::Time(..) => {
            return Err(format!("a value in the column '{name}' is a date or time"));
        }
    })
}

/// What `e` means for the request: a refusal, or a broken connection (an error that ends the session counts).
fn failure(e: &mysql_async::Error) -> Failure {
    match e {
        mysql_async::Error::Server(server) => match server.code {
            ER_QUERY_INTERRUPTED => Failure::Refused("the statement was stopped".into()),
            ER_SERVER_SHUTDOWN | ER_CONNECTION_KILLED | ER_SESSION_WAS_KILLED | ER_CLIENT_INTERACTION_TIMEOUT => {
                Failure::Broken { maybe_applied: false }
            }
            code if ER_NET_ERRORS.contains(&code) => Failure::Broken { maybe_applied: false },
            _ => Failure::Refused(describe(e)),
        },
        mysql_async::Error::Io(IoError::Io(io)) if too_large(io) => Failure::Retired(format!(
            "the result is over {MAX_RESULT_BYTES} bytes; page it with LIMIT"
        )),
        mysql_async::Error::Driver(DriverError::PacketTooLarge) => Failure::Retired(format!(
            "the result is over {MAX_RESULT_BYTES} bytes; page it with LIMIT"
        )),
        // Anything else leaves the connection in a state the client does not know.
        _ => Failure::Broken { maybe_applied: false },
    }
}

/// Whether the client failed the stream on a packet over `MAX_MESSAGE`.
fn too_large(e: &io::Error) -> bool {
    e.get_ref()
        .and_then(|inner| inner.downcast_ref::<PacketCodecError>())
        .is_some_and(|e| matches!(e, PacketCodecError::PacketTooLarge))
}

/// What went wrong, with the database's own message.
fn describe(e: &mysql_async::Error) -> String {
    match e {
        mysql_async::Error::Server(server) => server.message.clone(),
        // The client's own wrappers only repeat "Input/output error" before the cause.
        mysql_async::Error::Io(IoError::Io(io)) => io.to_string(),
        mysql_async::Error::Io(IoError::Tls(tls)) => tls.to_string(),
        other => {
            let mut text = other.to_string();
            let mut source = StdError::source(other);
            while let Some(cause) = source {
                let shown = cause.to_string();
                if !text.contains(&shown) {
                    text.push_str(": ");
                    text.push_str(&shown);
                }
                source = cause.source();
            }
            text
        }
    }
}

/// Refuses a statement that does not read or change rows, by its first word after comments and opening parentheses.
fn row_statement(sql: &str) -> Result<(), String> {
    let rest = after_comments(sql);
    if rest.starts_with("/*!") || rest.starts_with("/*M!") {
        return Err("not allowed: an executable comment before the statement".into());
    }
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let word = &rest[..end];
    if ROW_STATEMENTS.iter().any(|w| w.eq_ignore_ascii_case(word)) {
        return Ok(());
    }
    let shown = if word.is_empty() { "an empty statement" } else { word };
    Err(format!(
        "not allowed: {shown} (a resource statement reads or changes rows; dlmp.db.transaction makes a transaction)"
    ))
}

/// `sql` after leading whitespace, opening parentheses and comments, as MySQL reads them: `#` and `-- ` start a line
/// comment, a block comment ends at its first `*/`, and `/*!` and `/*M!` are code, not comments.
fn after_comments(sql: &str) -> &str {
    let mut rest = sql;
    loop {
        let trimmed = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '(');
        let dashes = trimmed
            .strip_prefix("--")
            .filter(|after| after.is_empty() || after.starts_with(|c: char| c.is_whitespace() || c.is_control()));
        if let Some(line) = dashes.or_else(|| trimmed.strip_prefix('#')) {
            rest = line.split_once('\n').map_or("", |(_, after)| after);
        } else if trimmed.starts_with("/*") && !trimmed.starts_with("/*!") && !trimmed.starts_with("/*M!") {
            rest = trimmed[2..].split_once("*/").map_or("", |(_, after)| after);
        } else {
            return trimmed;
        }
    }
}

/// `user` at any host, quoted.
fn account(user: &str) -> String {
    format!("{}@'%'", literal(user))
}

/// The clause that sets a password: MySQL hides it in its logs, MariaDB is given the hash instead.
fn identified(product: Product, password: &str) -> String {
    match product {
        Product::Mysql => format!("IDENTIFIED WITH caching_sha2_password BY {}", literal(password)),
        Product::Mariadb => {
            let hash = Sha1::digest(Sha1::digest(password.as_bytes()));
            let hex: String = hash.iter().map(|b| format!("{b:02X}")).collect();
            format!("IDENTIFIED BY PASSWORD '*{hex}'")
        }
    }
}

/// A password for a resource user. Its last characters satisfy the usual password policies, which ask for an upper-case
/// letter and a character that is neither a letter nor a digit; the randomness is in the rest.
fn resource_password() -> Result<String, String> {
    Ok(format!("{}A1-", new_password()?))
}

/// A database name in a grant, with its wildcards taken literally.
fn escape_wildcards(name: &str) -> String {
    name.replace('\\', "\\\\").replace('_', "\\_").replace('%', "\\%")
}

/// A quoted SQL name.
fn ident(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// A quoted SQL string, read with backslash escapes as the session's `sql_mode` has them.
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::{
        Names, Product, Progress, after_comments, beyond, escape_wildcards, ident, identified, literal, product_of,
        row_statement,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn a_request_past_its_deadline_is_late_before_the_timer_says_so() {
        let progress = Progress::default();
        assert!(progress.on_time().is_ok());
        progress.deadline.set(Some(Instant::now() + Duration::from_secs(60)));
        assert!(progress.on_time().is_ok());
        progress.deadline.set(Some(Instant::now()));
        assert!(progress.on_time().is_err(), "the overdue flag is not set yet");
    }

    #[test]
    fn a_grant_beyond_the_resource_database_is_found() {
        // As MariaDB lists them for a user, with a grant to PUBLIC that reaches every user.
        let lines = |extra: &[&str]| -> Vec<String> {
            [
                "GRANT USAGE ON *.* TO `darqlinemp.t_x`@`%` IDENTIFIED BY PASSWORD '*092DBE9396291EBAC2DCA17C8198A20BE1F96CE4'",
                "GRANT SELECT, INSERT, UPDATE, DELETE, EXECUTE ON `darqlinemp\\_t\\_x`.* TO `darqlinemp.t_x`@`%`",
            ]
            .iter()
            .chain(extra)
            .map(|line| line.to_string())
            .collect()
        };
        assert_eq!(beyond(&lines(&[]), "darqlinemp_t_x"), None);
        for extra in [
            "GRANT SELECT ON `other`.* TO PUBLIC",
            "GRANT SELECT ON `darqlinemp`.`dlmp_migrations` TO `darqlinemp.t_x`@`%`",
            "GRANT `reporting`@`%` TO `darqlinemp.t_x`@`%`",
            "GRANT SELECT ON *.* TO `darqlinemp.t_x`@`%`",
            "GRANT SELECT ON `darqlinemp_t_x`.* TO `darqlinemp.t_x`@`%`",
        ] {
            assert_eq!(
                beyond(&lines(&[extra]), "darqlinemp_t_x").map(String::as_str),
                Some(extra),
                "{extra}"
            );
        }
    }

    #[test]
    fn a_resource_gets_a_database_and_two_users_named_after_the_server_database() {
        let names = Names::of("darqlinemp", "gangs").expect("names");
        assert_eq!(
            (names.database.as_str(), names.owner.as_str(), names.requests.as_str()),
            ("darqlinemp_gangs", "darqlinemp.gangs.owner", "darqlinemp.gangs")
        );
        let other = Names::of("darqlinemp", "gangs_owner").expect("names");
        assert_ne!(other.requests, names.owner, "no resource's user is another's");
        let e = Names::of("darqlinemp", "a_longer_resource")
            .err()
            .expect("a user name over 32 bytes");
        assert!(e.contains("over 32 bytes"), "{e}");
        let e = Names::of(&"d".repeat(40), "gangs").err().expect("a long name");
        assert!(e.contains("over 32 bytes"), "{e}");
    }

    #[test]
    fn the_version_names_the_product_and_its_release() {
        assert_eq!(product_of("8.4.7"), Some((Product::Mysql, (8, 4))));
        assert_eq!(product_of("9.7.4-commercial"), Some((Product::Mysql, (9, 7))));
        assert_eq!(product_of("26.10.0.1"), Some((Product::Mysql, (26, 10))));
        assert_eq!(product_of("11.8.3-MariaDB-ubu2404"), Some((Product::Mariadb, (11, 8))));
        assert_eq!(product_of("10.11.10-MariaDB-log"), Some((Product::Mariadb, (10, 11))));
        assert_eq!(product_of("unknown"), None);
    }

    #[test]
    fn comments_end_as_mysql_ends_them() {
        assert_eq!(after_comments("  select 1"), "select 1");
        assert_eq!(after_comments("# note\n-- note\n(( WITH x"), "WITH x");
        assert_eq!(
            after_comments("/* a /* b */ DELETE"),
            "DELETE",
            "block comments do not nest"
        );
        assert_eq!(
            after_comments("--x\nSELECT 1"),
            "--x\nSELECT 1",
            "`--` without a space is code"
        );
        assert_eq!(after_comments("--\tCOMMIT\nSELECT"), "SELECT");
        assert_eq!(after_comments("/*! SET x */ SELECT"), "/*! SET x */ SELECT");
        assert_eq!(after_comments("/* never closed SELECT"), "");
    }

    #[test]
    fn only_row_statements_pass() {
        for sql in [
            "SELECT 1",
            "insert into t values (1)",
            "REPLACE INTO t VALUES (1)",
            "(VALUES ROW(1))",
            "TABLE t",
            "/* hint */ WITH x AS (SELECT 1) UPDATE t SET a = 1",
        ] {
            assert!(row_statement(sql).is_ok(), "{sql}");
        }
        for sql in [
            "COMMIT",
            "START TRANSACTION",
            "BEGIN",
            "SET autocommit = 0",
            "LOCK TABLES t WRITE",
            "LOAD DATA LOCAL INFILE 'x' INTO TABLE t",
            "DO SLEEP(1)",
            "CALL p()",
            "KILL 1",
            "HANDLER t OPEN",
            "XA START 'x'",
            "PREPARE s FROM 'SELECT 1'",
            "CREATE TABLE x (id int)",
            "-- only a comment",
            "--x\nSELECT 1",
            "/*! COMMIT */ SELECT 1",
            "/*M!100000 COMMIT */ SELECT 1",
        ] {
            let e = row_statement(sql).expect_err(sql);
            assert!(e.starts_with("not allowed"), "{sql}: {e}");
        }
    }

    #[test]
    fn names_and_strings_are_quoted_and_grants_take_wildcards_literally() {
        assert_eq!(ident("a`b"), "`a``b`");
        assert_eq!(literal("it's a \\ path"), "'it''s a \\\\ path'");
        assert_eq!(escape_wildcards("darqlinemp_gangs%"), "darqlinemp\\_gangs\\%");
    }

    #[test]
    fn mariadb_gets_the_password_hash_and_mysql_hides_the_password_itself() {
        // The hash MariaDB's PASSWORD('darqlinemp') gives.
        assert_eq!(
            identified(Product::Mariadb, "darqlinemp"),
            "IDENTIFIED BY PASSWORD '*8AEBB7915E7B853346CD93849E4AA3EEF07435FD'"
        );
        assert_eq!(
            identified(Product::Mysql, "pw"),
            "IDENTIFIED WITH caching_sha2_password BY 'pw'"
        );
    }
}
