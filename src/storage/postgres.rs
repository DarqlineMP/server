//! PostgreSQL namespace (ADR 0069): a schema and two roles per resource in the server's database. The server role makes
//! them, the owner role applies the migrations, and the request role, which can only use the rows of the schema, runs
//! the resource's requests on the worker's one connection.
//!
//! Every connection lives on a storage thread and runs on that thread's own single-threaded runtime, which cannot start
//! on a thread the server loop's runtime runs. The worker waits for each operation within its time limit; past it, the
//! server cancels the request and drops the connection.

use std::cell::Cell;
use std::error::Error as StdError;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};

use bytes::{BufMut, BytesMut};
use futures_util::StreamExt;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;
use tokio_postgres::config::SslMode;
use tokio_postgres::error::{Severity, SqlState};
use tokio_postgres::tls::{ChannelBinding, MakeTlsConnect, TlsConnect, TlsStream};
use tokio_postgres::types::{FromSql, IsNull, ToSql, Type, to_sql_checked};
use tokio_postgres::{CancelToken, Client, NoTls, Row, Transaction};
use tokio_postgres_rustls::MakeRustlsConnect;
use tokio_rustls::rustls;
use tokio_rustls::rustls::pki_types::CertificateDer;
use tokio_rustls::rustls::pki_types::pem::PemObject;

use super::remote::{DatabaseConfig, Failure, StorageTls, new_password, numbered, value_len};
use super::{
    Completion, Job, MAX_RESULT_BYTES, MAX_ROWS, MAX_VALUE_LEN, MIGRATION_TIME_LIMIT, Migration, Reply, Request, Rows,
    STATEMENT_TIME_LIMIT, Statement, Value, unapplied,
};

/// `server_version_num` of the oldest supported server.
const MIN_SERVER_VERSION: i32 = 160_000;
/// Connections one resource role may hold: the worker's, and the ones it dropped that the database has not closed yet.
const ROLE_CONNECTIONS: u32 = 3;
/// A connection attempt, from the TCP connect through TLS and authentication; also a cancel request.
const CONNECT_TIME_LIMIT: Duration = Duration::from_secs(5);
/// How long a connection the worker closes may take to end its session before its socket is dropped; also how long
/// a worker's runtime waits for its last tasks, such as a name lookup.
const CLOSE_TIME_LIMIT: Duration = Duration::from_secs(1);
/// The server's own deadline comes this much after the role's `statement_timeout`, which stops a long statement and
/// keeps the connection.
const DEADLINE_GRACE: Duration = Duration::from_secs(1);
/// The longest message the server reads from PostgreSQL: a row as large as a whole result, with the framing of its
/// values. A longer one fails the connection before the client buffers it.
const MAX_MESSAGE: usize = MAX_RESULT_BYTES + 64 * 1024;
/// PostgreSQL's limit on the length of a name.
const MAX_NAME: usize = 63;
const MIGRATIONS_TABLE: &str = "_dlmp_migrations";
/// The statements a resource may run: they read and change rows (ADR 0069).
const ROW_STATEMENTS: [&str; 8] = [
    "SELECT", "INSERT", "UPDATE", "DELETE", "MERGE", "WITH", "VALUES", "TABLE",
];

#[derive(Clone)]
enum Tls {
    Off,
    Verify(MakeRustlsConnect),
}

impl Tls {
    fn new(tls: &StorageTls) -> Result<Tls, String> {
        let StorageTls::Verify(ca_file) = tls else {
            return Ok(Tls::Off);
        };
        let failed = |e: &dyn std::fmt::Display| format!("{}: {e}", ca_file.display());
        let mut roots = rustls::RootCertStore::empty();
        for cert in CertificateDer::pem_file_iter(ca_file).map_err(|e| failed(&e))? {
            roots.add(cert.map_err(|e| failed(&e))?).map_err(|e| failed(&e))?;
        }
        if roots.is_empty() {
            return Err(failed(&"no CA certificate in the file"));
        }
        let config = rustls::ClientConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Tls::Verify(MakeRustlsConnect::new(config)))
    }
}

/// The server's PostgreSQL database and the way to it, shared by the namespace workers.
pub(super) struct Server {
    config: DatabaseConfig,
    tls: Tls,
    /// One namespace at a time changes roles and grants: PostgreSQL fails concurrent changes of one catalog row.
    provisioning: Mutex<()>,
}

impl Server {
    /// Connects as the server role and checks what ADR 0069 asks of it, then takes from `PUBLIC` the right to create
    /// objects in the database and its schemas.
    pub(super) fn check(config: DatabaseConfig) -> Result<Server, String> {
        let server = Server {
            tls: Tls::new(&config.tls)?,
            config,
            provisioning: Mutex::new(()),
        };
        std::thread::scope(|scope| {
            scope
                .spawn(|| server.check_database())
                .join()
                .unwrap_or_else(|_| Err("the PostgreSQL check panicked".into()))
        })?;
        Ok(server)
    }

    fn check_database(&self) -> Result<(), String> {
        let config = &self.config;
        let rt = runtime()?;
        let checked = (|| {
            let mut link = self
                .connect(&rt, &config.user, &config.password)
                .map_err(|e| format!("PostgreSQL at {}:{}: {e}", config.host, config.port))?;
            let checked = self.within(
                &rt,
                link.watch(),
                STATEMENT_TIME_LIMIT,
                &Cell::new(false),
                check(&mut link.client, config),
            );
            link.close(&rt);
            checked.map_err(Failure::text)
        })();
        rt.shutdown_timeout(CLOSE_TIME_LIMIT);
        checked
    }

    /// Connects as `user`, all of it within `CONNECT_TIME_LIMIT`.
    fn connect(&self, rt: &Runtime, user: &str, password: &str) -> Result<Link, String> {
        rt.block_on(async {
            tokio::time::timeout(CONNECT_TIME_LIMIT, self.open_link(user, password))
                .await
                .unwrap_or_else(|_| Err(format!("no answer within {} seconds", CONNECT_TIME_LIMIT.as_secs())))
        })
    }

    async fn open_link(&self, user: &str, password: &str) -> Result<Link, String> {
        let mut config = tokio_postgres::Config::new();
        config
            .dbname(&self.config.database)
            .user(user)
            .password(password)
            .application_name("darqlinemp")
            // The driver logs every notice, and the provisioning's `IF NOT EXISTS` makes them at each start.
            .options("-c client_min_messages=warning");
        let tcp = self.tcp().await?;
        let peer = tcp.peer_addr().map_err(|e| e.to_string())?;
        let oversized = Arc::new(AtomicBool::new(false));
        let (client, task) = match &self.tls {
            Tls::Off => {
                let (client, connection) = config
                    .ssl_mode(SslMode::Disable)
                    .connect_raw(Limited::new(tcp, oversized.clone()), NoTls)
                    .await
                    .map_err(|e| describe(&e))?;
                (client, tokio::spawn(async move { drop(connection.await) }))
            }
            Tls::Verify(make) => {
                let tls = LimitedTls {
                    tls: connector(make, &self.config.host),
                    oversized: oversized.clone(),
                };
                let (client, connection) = config
                    .ssl_mode(SslMode::Require)
                    .connect_raw(tcp, tls)
                    .await
                    .map_err(|e| describe(&e))?;
                (client, tokio::spawn(async move { drop(connection.await) }))
            }
        };
        Ok(Link {
            client,
            task: Task(task),
            peer,
            oversized,
        })
    }

    async fn tcp(&self) -> Result<TcpStream, String> {
        let tcp = TcpStream::connect((self.config.host.as_str(), self.config.port))
            .await
            .map_err(|e| e.to_string())?;
        // Requests are small and wait for their answer.
        let _ = tcp.set_nodelay(true);
        Ok(tcp)
    }

    /// Sends a cancel request to `peer`, the address the session's connection went to: the host name may lead to
    /// another server by now. TLS still checks the certificate against the host name.
    async fn cancel(&self, token: &CancelToken, peer: SocketAddr) {
        // Racy by nature: the request may end on its own first.
        let Ok(tcp) = TcpStream::connect(peer).await else {
            return;
        };
        let _ = match &self.tls {
            Tls::Off => token.cancel_query_raw(tcp, NoTls).await,
            Tls::Verify(make) => token.cancel_query_raw(tcp, connector(make, &self.config.host)).await,
        };
    }

    /// Runs `work` within `limit` and `DEADLINE_GRACE`. Past it, the server cancels the request, and the connection
    /// must be dropped: `Failure::Late`, which says whether the commit was under way (`committing`).
    fn within<T>(
        &self,
        rt: &Runtime,
        watch: Watch,
        limit: Duration,
        committing: &Cell<bool>,
        work: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        let result = rt.block_on(async {
            match tokio::time::timeout(limit + DEADLINE_GRACE, work).await {
                Ok(result) => result,
                Err(_) => {
                    let _ = tokio::time::timeout(CONNECT_TIME_LIMIT, self.cancel(&watch.token, watch.peer)).await;
                    Err(Failure::Late(if committing.get() {
                        "the request ran over its time limit during the commit; it may have been applied".into()
                    } else {
                        "the request ran over its time limit".into()
                    }))
                }
            }
        });
        if watch.oversized.load(Ordering::Relaxed) {
            // A notice can come during the commit too, for one from a deferred trigger.
            return Err(Failure::Retired(if committing.get() {
                "a message from the database was over the server's limit during the commit; the request may have been \
                 applied"
                    .into()
            } else {
                format!("the result is over {MAX_RESULT_BYTES} bytes; page it with LIMIT")
            }));
        }
        result
    }
}

/// The TLS connector for `host`, whose name the certificate must carry.
fn connector(make: &MakeRustlsConnect, host: &str) -> <MakeRustlsConnect as MakeTlsConnect<TcpStream>>::TlsConnect {
    let Ok(tls) = MakeTlsConnect::<TcpStream>::make_tls_connect(&mut make.clone(), host);
    tls
}

fn runtime() -> Result<Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("the storage runtime: {e}"))
}

/// The checks of ADR 0069 on the server role and its database.
async fn check(client: &mut Client, config: &DatabaseConfig) -> Result<(), Failure> {
    let refused = Failure::Refused;
    let row = client
        .query_one(
            "SELECT current_setting('server_version_num')::int, current_setting('server_version'),
                    r.rolcreaterole OR r.rolsuper, d.datdba = r.oid
             FROM pg_roles r, pg_database d
             WHERE r.rolname = current_user AND d.datname = current_database()",
            &[],
        )
        .await
        .map_err(|e| failure(&e))?;
    let (version, shown, creates_roles, owns): (i32, String, bool, bool) =
        (row.get(0), row.get(1), row.get(2), row.get(3));
    if version < MIN_SERVER_VERSION {
        return Err(refused(format!("PostgreSQL {shown} is too old: 16 or later is needed")));
    }
    if !creates_roles {
        return Err(refused(format!("the role '{}' needs CREATEROLE", config.user)));
    }
    if !owns {
        return Err(refused(format!(
            "the role '{}' must own the database '{}'",
            config.user, config.database
        )));
    }
    // Changed only when needed: a change of the database's privileges fails while another one is under way.
    let open: bool = client
        .query_one(
            "SELECT has_database_privilege('public', current_database(), 'CREATE')
                 OR has_database_privilege('public', current_database(), 'TEMPORARY')",
            &[],
        )
        .await
        .map_err(|e| failure(&e))?
        .get(0);
    if open {
        client
            .batch_execute(&format!(
                "REVOKE CREATE, TEMPORARY ON DATABASE {} FROM PUBLIC",
                ident(&config.database)
            ))
            .await
            .map_err(|e| failure(&e))?;
    }
    // A schema that lets PUBLIC create objects would let a request role keep a table outside its own schema, as
    // `SELECT ... INTO` does. A database made from an old template still has one in `public`.
    let open_schemas = "SELECT nspname FROM pg_namespace WHERE has_schema_privilege('public', oid, 'CREATE')";
    let schemas: Vec<String> = client
        .query(open_schemas, &[])
        .await
        .map_err(|e| failure(&e))?
        .iter()
        .map(|row| row.get(0))
        .collect();
    if schemas.is_empty() {
        return Ok(());
    }
    for schema in &schemas {
        // Takes effect only for the schema's owner; the check below tells.
        let _ = client
            .batch_execute(&format!("REVOKE CREATE ON SCHEMA {} FROM PUBLIC", ident(schema)))
            .await;
    }
    let left = client.query(open_schemas, &[]).await.map_err(|e| failure(&e))?;
    if let Some(row) = left.first() {
        let schema: String = row.get(0);
        return Err(refused(format!(
            "PUBLIC may create objects in the schema '{schema}', and the role '{}' cannot change that; as the schema's \
             owner, run REVOKE CREATE ON SCHEMA {} FROM PUBLIC",
            config.user,
            ident(&schema)
        )));
    }
    Ok(())
}

/// A connection and the task that drives it on the worker's runtime.
struct Link {
    client: Client,
    task: Task,
    peer: SocketAddr,
    /// Set when PostgreSQL sent a message over `MAX_MESSAGE`, which failed the connection.
    oversized: Arc<AtomicBool>,
}

/// Stops the connection's task, and with it its socket, when dropped.
struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// What `Server::within` needs of a link while a request borrows its client.
struct Watch {
    token: CancelToken,
    peer: SocketAddr,
    oversized: Arc<AtomicBool>,
}

impl Link {
    fn watch(&self) -> Watch {
        Watch {
            token: self.client.cancel_token(),
            peer: self.peer,
            oversized: self.oversized.clone(),
        }
    }

    /// Ends the session, so the database does not log a lost connection.
    fn close(self, rt: &Runtime) {
        let Link { client, mut task, .. } = self;
        drop(client);
        let _ = rt.block_on(async { tokio::time::timeout(CLOSE_TIME_LIMIT, &mut task.0).await });
    }

    /// Drops the socket at once: the connection's request is cancelled or the connection is past use.
    fn drop_now(self, rt: &Runtime) {
        let Link { client, mut task, .. } = self;
        task.0.abort();
        drop(client);
        let _ = rt.block_on(&mut task.0);
    }
}

/// Reads PostgreSQL's messages through and fails the stream on one longer than `MAX_MESSAGE`, before the client
/// buffers it. It reads the protocol after TLS: each message is a type byte and a big-endian length that counts itself.
struct Limited<S> {
    inner: S,
    header: [u8; 5],
    have: usize,
    /// Bytes of the current message's body still to come.
    body: usize,
    oversized: Arc<AtomicBool>,
}

impl<S> Limited<S> {
    fn new(inner: S, oversized: Arc<AtomicBool>) -> Limited<S> {
        Limited {
            inner,
            header: [0; 5],
            have: 0,
            body: 0,
            oversized,
        }
    }

    fn scan(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            if self.body > 0 {
                let n = self.body.min(bytes.len());
                self.body -= n;
                bytes = &bytes[n..];
                continue;
            }
            self.header[self.have] = bytes[0];
            self.have += 1;
            bytes = &bytes[1..];
            if self.have == self.header.len() {
                self.have = 0;
                let len = u32::from_be_bytes([self.header[1], self.header[2], self.header[3], self.header[4]]);
                let body = (len as usize).saturating_sub(4);
                if body > MAX_MESSAGE {
                    self.oversized.store(true, Ordering::Relaxed);
                    return Err(io::Error::other("a message from PostgreSQL is over the server's limit"));
                }
                self.body = body;
            }
        }
        Ok(())
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Limited<S> {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let start = buf.filled().len();
        ready!(Pin::new(&mut this.inner).poll_read(cx, buf))?;
        Poll::Ready(this.scan(&buf.filled()[start..]))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Limited<S> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

impl<S: TlsStream + Unpin> TlsStream for Limited<S> {
    fn channel_binding(&self) -> ChannelBinding {
        self.inner.channel_binding()
    }
}

/// A TLS connector whose stream is `Limited`, so the limit reads the messages, not the TLS records.
struct LimitedTls<T> {
    tls: T,
    oversized: Arc<AtomicBool>,
}

impl<S, T> TlsConnect<S> for LimitedTls<T>
where
    T: TlsConnect<S>,
    T::Future: 'static,
{
    type Stream = Limited<T::Stream>;
    type Error = T::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Limited<T::Stream>, T::Error>>>>;

    fn connect(self, stream: S) -> Self::Future {
        let handshake = self.tls.connect(stream);
        let oversized = self.oversized;
        Box::pin(async move { Ok(Limited::new(handshake.await?, oversized)) })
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

/// The names of a resource's schema and roles. A resource name has no dot, so no two resources share a role name.
struct Names {
    server_role: String,
    resource: String,
    schema: String,
    owner: String,
    requests: String,
}

impl Names {
    fn of(server_role: &str, resource: &str) -> Result<Names, String> {
        if resource.starts_with("pg_") {
            return Err(format!(
                "PostgreSQL reserves schema names that start with pg_, so '{resource}' cannot have its storage there"
            ));
        }
        let names = Names {
            server_role: server_role.to_string(),
            resource: resource.to_string(),
            schema: resource.to_string(),
            owner: format!("{server_role}.{resource}.owner"),
            requests: format!("{server_role}.{resource}"),
        };
        if names.owner.len() > MAX_NAME {
            return Err(format!(
                "the role name '{}' is over {MAX_NAME} bytes; use a shorter server role or resource name",
                names.owner
            ));
        }
        Ok(names)
    }

    /// The comment the server puts on a role it makes; a role without it is not the server's to take.
    fn note(&self, role: &str) -> String {
        let kind = if role == self.owner { "owner" } else { "requests" };
        format!(
            "DarqlineMP storage: the {kind} role of resource '{}' for server role '{}'",
            self.resource, self.server_role
        )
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
        let names = Names::of(&server.config.user, resource)?;
        let owner_password = new_password()?;
        let password = new_password()?;
        {
            let _one = server.provisioning.lock().unwrap_or_else(|e| e.into_inner());
            let mut admin = server
                .connect(rt, &server.config.user, &server.config.password)
                .map_err(|e| format!("connecting as the server role: {e}"))?;
            let provisioned = server.within(
                rt,
                admin.watch(),
                STATEMENT_TIME_LIMIT,
                &Cell::new(false),
                provision(
                    &mut admin.client,
                    &server.config.database,
                    &names,
                    &owner_password,
                    &password,
                ),
            );
            admin.close(rt);
            provisioned.map_err(|e| format!("preparing the namespace: {}", e.text()))?;
        }
        let mut owner = server
            .connect(rt, &names.owner, &owner_password)
            .map_err(|e| format!("connecting as '{}': {e}", names.owner))?;
        let migrated = migrate(server, rt, &mut owner, &names, migrations);
        owner.close(rt);
        migrated?;
        let link = server
            .connect(rt, &names.requests, &password)
            .map_err(|e| format!("connecting as '{}': {e}", names.requests))?;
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
                Some(link) if !link.client.is_closed() => link,
                stale => {
                    if let Some(link) = stale {
                        link.drop_now(self.rt);
                    }
                    match self.reconnect() {
                        Ok(link) => link,
                        Err(e) => return Reply::Failed(e),
                    }
                }
            };
            let committing = Cell::new(false);
            let result = self.server.within(
                self.rt,
                link.watch(),
                STATEMENT_TIME_LIMIT,
                &committing,
                answer(&mut link.client, &request, &committing),
            );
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
                    link.drop_now(self.rt);
                }
                // A database that takes logins but not statements, or drops them, would cost every queued request its
                // deadline or two connections.
                Err(Failure::Late(e)) => {
                    link.drop_now(self.rt);
                    self.hold("the database did not answer the previous request in time, the request did not run");
                    return Reply::Failed(e);
                }
                Err(broken @ Failure::Broken { .. }) => {
                    link.drop_now(self.rt);
                    self.hold("the connection to the database broke on the previous request, the request did not run");
                    return Reply::Failed(broken.text());
                }
                Err(failure) => {
                    link.drop_now(self.rt);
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
        match self.server.connect(self.rt, &self.names.requests, &self.password) {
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

/// Makes the schema and roles of `names` and gives the roles `owner_password` and `password`; run as the server role.
async fn provision(
    admin: &mut Client,
    database: &str,
    names: &Names,
    owner_password: &str,
    password: &str,
) -> Result<(), Failure> {
    let failed = |e: tokio_postgres::Error| failure(&e);
    let schema = ident(&names.schema);
    for (role, secret, limit) in [
        (&names.owner, owner_password, MIGRATION_TIME_LIMIT),
        (&names.requests, password, STATEMENT_TIME_LIMIT),
    ] {
        let note = names.note(role);
        let row = admin
            .query_opt(
                "SELECT shobj_description(r.oid, 'pg_authid'),
                        r.rolsuper OR r.rolcreaterole OR r.rolcreatedb OR r.rolreplication OR r.rolbypassrls
                        OR EXISTS (SELECT 1 FROM pg_auth_members m WHERE m.member = r.oid)
                 FROM pg_roles r WHERE r.rolname = $1",
                &[role],
            )
            .await
            .map_err(failed)?;
        let quoted = ident(role);
        match row {
            // One statement each, so a role never exists without its comment.
            None => admin
                .batch_execute(&format!(
                    "CREATE ROLE {quoted} LOGIN NOINHERIT; COMMENT ON ROLE {quoted} IS {}",
                    literal(&note)
                ))
                .await
                .map_err(failed)?,
            Some(row) if row.get::<_, Option<String>>(0).as_deref() != Some(note.as_str()) => {
                return Err(Failure::Refused(format!(
                    "the role '{role}' exists but the server did not make it for this resource; drop or rename it"
                )));
            }
            Some(row) if row.get::<_, bool>(1) => {
                return Err(Failure::Refused(format!(
                    "the role '{role}' has attributes or memberships a resource role must not have"
                )));
            }
            Some(_) => {}
        }
        let verifier = postgres_protocol::password::scram_sha_256(secret.as_bytes());
        let ms = limit.as_millis();
        admin
            .batch_execute(&format!(
                "ALTER ROLE {quoted} LOGIN NOINHERIT CONNECTION LIMIT {ROLE_CONNECTIONS} PASSWORD {verifier};
                 ALTER ROLE {quoted} SET search_path TO {schema};
                 ALTER ROLE {quoted} SET statement_timeout TO {ms};
                 ALTER ROLE {quoted} SET idle_in_transaction_session_timeout TO {ms};",
                verifier = literal(&verifier),
            ))
            .await
            .map_err(failed)?;
        // PUBLIC may connect unless the operator took that away.
        let connects: bool = admin
            .query_one(
                "SELECT has_database_privilege($1, current_database(), 'CONNECT')",
                &[role],
            )
            .await
            .map_err(failed)?
            .get(0);
        if !connects {
            admin
                .batch_execute(&format!("GRANT CONNECT ON DATABASE {} TO {quoted}", ident(database)))
                .await
                .map_err(failed)?;
        }
    }
    let owner = ident(&names.owner);
    // Creating a schema for a role takes the right to act as it: a role made with CREATEROLE gives only ADMIN.
    admin
        .batch_execute(&format!(
            "GRANT {owner} TO CURRENT_USER WITH INHERIT FALSE, SET TRUE;
             CREATE SCHEMA IF NOT EXISTS {schema} AUTHORIZATION {owner};"
        ))
        .await
        .map_err(failed)?;
    let row = admin
        .query_one(
            "SELECT r.rolname FROM pg_namespace n JOIN pg_roles r ON r.oid = n.nspowner WHERE n.nspname = $1",
            &[&names.schema],
        )
        .await
        .map_err(failed)?;
    let holder: String = row.get(0);
    if holder != names.owner {
        return Err(Failure::Refused(format!(
            "the schema '{}' belongs to '{holder}', not to '{}'",
            names.schema, names.owner
        )));
    }
    Ok(())
}

/// Applies the pending `migrations` as the owner role and gives the request role the rows of what they made.
fn migrate(
    server: &Server,
    rt: &Runtime,
    owner: &mut Link,
    names: &Names,
    migrations: &[Migration],
) -> Result<(), String> {
    let schema = ident(&names.schema);
    let requests = ident(&names.requests);
    let table = format!("{schema}.{MIGRATIONS_TABLE}");
    let none = Cell::new(false);
    // The migrations table is made before the default privileges, so they do not reach it.
    let prepare = format!(
        "CREATE TABLE IF NOT EXISTS {table} (
             number integer PRIMARY KEY,
             name text NOT NULL,
             sha256 text NOT NULL,
             applied_at timestamptz NOT NULL DEFAULT now()
         );
         REVOKE ALL ON SCHEMA {schema} FROM PUBLIC;
         GRANT USAGE ON SCHEMA {schema} TO {requests};
         ALTER DEFAULT PRIVILEGES IN SCHEMA {schema} GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO {requests};
         ALTER DEFAULT PRIVILEGES IN SCHEMA {schema} GRANT USAGE, SELECT, UPDATE ON SEQUENCES TO {requests};"
    );
    server
        .within(rt, owner.watch(), STATEMENT_TIME_LIMIT, &none, async {
            owner.client.batch_execute(&prepare).await.map_err(|e| failure(&e))
        })
        .map_err(|e| format!("preparing the namespace: {}", e.text()))?;
    let select = format!("SELECT name, sha256 FROM {table} ORDER BY number");
    let applied: Vec<(String, String)> = server
        .within(rt, owner.watch(), STATEMENT_TIME_LIMIT, &none, async {
            let rows = owner.client.query(&select, &[]).await.map_err(|e| failure(&e))?;
            Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
        })
        .map_err(|e| format!("reading applied migrations: {}", e.text()))?;
    let insert = format!("INSERT INTO {table} (number, name, sha256) VALUES ($1, $2, $3)");
    for (i, migration) in migrations.iter().enumerate().skip(unapplied(&applied, migrations)?) {
        let number = i32::try_from(i + 1).map_err(|_| "too many migrations".to_string())?;
        let sql = in_one_transaction(&migration.sql)?;
        let committing = Cell::new(false);
        server
            .within(rt, owner.watch(), MIGRATION_TIME_LIMIT, &committing, async {
                let tx = owner.client.transaction().await.map_err(|e| failure(&e))?;
                tx.batch_execute(&sql).await.map_err(|e| failure(&e))?;
                tx.execute(&insert, &[&number, &migration.name, &migration.sha256])
                    .await
                    .map_err(|e| failure(&e))?;
                committing.set(true);
                commit(tx).await
            })
            .map_err(|e| format!("migration {} ('{}'): {}", i + 1, migration.name, e.text()))?;
    }
    let grant = format!(
        "GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA {schema} TO {requests};
         GRANT USAGE, SELECT, UPDATE ON ALL SEQUENCES IN SCHEMA {schema} TO {requests};
         REVOKE ALL ON {table} FROM {requests};"
    );
    server
        .within(rt, owner.watch(), STATEMENT_TIME_LIMIT, &none, async {
            owner.client.batch_execute(&grant).await.map_err(|e| failure(&e))
        })
        .map_err(|e| format!("granting the rows to '{}': {}", names.requests, e.text()))
}

/// A migration's SQL as one statement that cannot start or end a transaction: PL/pgSQL's `EXECUTE` refuses
/// transaction control, so the migration commits together with its row in the migrations table.
fn in_one_transaction(sql: &str) -> Result<String, String> {
    let tag = loop {
        let tag = format!("dlmp_{}", &new_password()?[..16]);
        if !sql.contains(&tag) {
            break tag;
        }
    };
    Ok(format!(
        "DO ${tag}_do$ BEGIN EXECUTE ${tag}${sql}${tag}$; END ${tag}_do$"
    ))
}

// Every request runs in a transaction of its own, so only a break during the commit leaves its outcome unknown; a
// result over the limits rolls back what the statement wrote.
async fn answer(client: &mut Client, request: &Request, committing: &Cell<bool>) -> Result<Reply, Failure> {
    let tx = client.transaction().await.map_err(|e| failure(&e))?;
    let reply = async {
        Ok(match request {
            Request::Query(stmt) => Reply::Rows(read_rows(&tx, stmt).await?),
            Request::Exec(stmt) => Reply::Changes(execute(&tx, stmt).await?),
            Request::Transaction(stmts) => {
                for (i, stmt) in stmts.iter().enumerate() {
                    execute(&tx, stmt).await.map_err(|e| e.of_statement(i))?;
                }
                Reply::Committed
            }
        })
    }
    .await;
    match reply {
        Ok(reply) => {
            committing.set(true);
            commit(tx).await?;
            Ok(reply)
        }
        Err(e) => {
            // Before the answer, so the rows the request locked are free when the resource hears of it; a dropped
            // transaction would only queue its rollback until the next request.
            if matches!(e, Failure::Refused(_)) {
                let _ = tx.rollback().await;
            }
            Err(e)
        }
    }
}

async fn execute(tx: &Transaction<'_>, stmt: &Statement) -> Result<u64, Failure> {
    let (prepared, params) = prepare(tx, stmt).await?;
    // As on SQLite: rows come back only from a query, so a batch never drops a result unseen.
    if !prepared.columns().is_empty() {
        return Err(Failure::Refused(
            "the statement returns rows; dlmp.db.query reads them".into(),
        ));
    }
    let params: Vec<&(dyn ToSql + Sync)> = params.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
    tx.execute(&prepared, &params).await.map_err(|e| failure(&e))
}

async fn commit(tx: Transaction<'_>) -> Result<(), Failure> {
    tx.commit().await.map_err(|e| match failure(&e) {
        Failure::Broken { .. } => Failure::Broken { maybe_applied: true },
        refused => refused,
    })
}

async fn read_rows(tx: &Transaction<'_>, stmt: &Statement) -> Result<Rows, Failure> {
    let (prepared, params) = prepare(tx, stmt).await?;
    let columns: Vec<String> = prepared.columns().iter().map(|c| c.name().to_string()).collect();
    for column in prepared.columns() {
        if !readable(column.type_()) {
            return Err(Failure::Refused(format!(
                "the column '{}' has the type {}; cast it in the SQL, as {}::text",
                column.name(),
                column.type_(),
                column.name()
            )));
        }
    }
    let mut bytes: usize = columns.iter().map(String::len).sum();
    let mut out = Rows {
        columns,
        rows: Vec::new(),
    };
    let rows = tx.query_raw(&prepared, params.iter()).await.map_err(|e| failure(&e))?;
    let mut rows = std::pin::pin!(rows);
    // A refusal here leaves the rest of the result on its way; the connection is dropped instead of reading it.
    let retired = Failure::Retired;
    while let Some(row) = rows.next().await {
        let row = row.map_err(|e| failure(&e))?;
        if out.rows.len() == MAX_ROWS {
            return Err(retired(format!(
                "the result has more than {MAX_ROWS} rows; page it with LIMIT"
            )));
        }
        let mut values = Vec::with_capacity(out.columns.len());
        for (i, column) in prepared.columns().iter().enumerate() {
            let value = read(&row, i, column.type_()).map_err(|e| match e {
                Unread::Long => retired(format!(
                    "a value in the column '{}' is over {MAX_VALUE_LEN} bytes",
                    column.name()
                )),
                Unread::Bad(e) => retired(describe(&e)),
            })?;
            bytes += value_len(&value);
            values.push(value);
        }
        if bytes > MAX_RESULT_BYTES {
            return Err(retired(format!(
                "the result is over {MAX_RESULT_BYTES} bytes; page it with LIMIT"
            )));
        }
        out.rows.push(values);
    }
    Ok(out)
}

async fn prepare<'p>(
    tx: &Transaction<'_>,
    stmt: &'p Statement,
) -> Result<(tokio_postgres::Statement, Vec<Param<'p>>), Failure> {
    let prepared = tx.prepare(&stmt.sql).await.map_err(|e| failure(&e))?;
    let expected = prepared.params().len();
    if expected != stmt.params.len() {
        return Err(Failure::Refused(format!(
            "the statement takes {expected} parameters, {} given",
            stmt.params.len()
        )));
    }
    Ok((prepared, stmt.params.iter().map(Param).collect()))
}

/// Whether an error of this severity ends the session. `parsed` comes from the protocol's untranslated field; `shown`
/// follows the server's `lc_messages`, which translates FATAL too, so it counts only when the field is missing.
fn ends_session(parsed: Option<Severity>, shown: &str) -> bool {
    match parsed {
        Some(severity) => matches!(severity, Severity::Fatal | Severity::Panic),
        None => matches!(shown, "FATAL" | "PANIC"),
    }
}

/// What `e` means for the request: a refusal, or a broken connection (an error that ends the session counts).
fn failure(e: &tokio_postgres::Error) -> Failure {
    if let Some(db) = e.as_db_error() {
        if ends_session(db.parsed_severity(), db.severity()) {
            return Failure::Broken { maybe_applied: false };
        }
        if *db.code() == SqlState::QUERY_CANCELED {
            return Failure::Refused("the statement ran over its time limit".into());
        }
        return Failure::Refused(describe(e));
    }
    if e.is_closed() || StdError::source(e).is_some_and(|s| s.is::<io::Error>()) {
        return Failure::Broken { maybe_applied: false };
    }
    Failure::Refused(describe(e))
}

/// What went wrong, with PostgreSQL's own message: the error's `Display` names only its kind.
fn describe(e: &tokio_postgres::Error) -> String {
    if let Some(db) = e.as_db_error() {
        return match db.detail() {
            Some(detail) => format!("{} ({detail})", db.message()),
            None => db.message().to_string(),
        };
    }
    let mut text = e.to_string();
    let mut source = StdError::source(e);
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// Refuses a statement that does not read or change rows, by its first word after comments and opening parentheses.
fn row_statement(sql: &str) -> Result<(), String> {
    let word = first_word(sql);
    if ROW_STATEMENTS.iter().any(|w| w.eq_ignore_ascii_case(word)) {
        return Ok(());
    }
    let shown = if word.is_empty() { "an empty statement" } else { word };
    Err(format!(
        "not allowed: {shown} (a resource statement reads or changes rows; dlmp.db.transaction makes a transaction)"
    ))
}

fn first_word(sql: &str) -> &str {
    let mut rest = sql;
    loop {
        let trimmed = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '(');
        if let Some(line) = trimmed.strip_prefix("--") {
            rest = line.split_once('\n').map_or("", |(_, after)| after);
        } else if trimmed.starts_with("/*") {
            rest = skip_block_comment(trimmed);
        } else {
            rest = trimmed;
            break;
        }
    }
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    &rest[..end]
}

// PostgreSQL's block comments nest.
fn skip_block_comment(sql: &str) -> &str {
    let mut depth = 0usize;
    let mut i = 0;
    let bytes = sql.as_bytes();
    while i + 1 < bytes.len() {
        match &bytes[i..i + 2] {
            b"/*" => {
                depth += 1;
                i += 2;
            }
            b"*/" => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    return &sql[i..];
                }
            }
            _ => i += 1,
        }
    }
    ""
}

/// A value bound to a parameter of the type PostgreSQL inferred for it: binary where the kinds match, otherwise its
/// text for PostgreSQL to parse (ADR 0069).
#[derive(Debug)]
struct Param<'a>(&'a Value);

impl Param<'_> {
    fn binary(&self, ty: &Type) -> bool {
        match self.0 {
            Value::Null => true,
            Value::Bool(_) => *ty == Type::BOOL,
            Value::Int(_) => [Type::INT2, Type::INT4, Type::INT8, Type::FLOAT4, Type::FLOAT8].contains(ty),
            Value::Real(_) => [Type::FLOAT4, Type::FLOAT8].contains(ty),
            Value::Text(_) | Value::Blob(_) => <&str as FromSql>::accepts(ty) || *ty == Type::BYTEA,
        }
    }
}

impl ToSql for Param<'_> {
    fn to_sql(&self, ty: &Type, out: &mut BytesMut) -> Result<IsNull, Box<dyn StdError + Sync + Send>> {
        if !self.binary(ty) {
            out.put_slice(text_of(self.0).as_bytes());
            return Ok(IsNull::No);
        }
        match self.0 {
            Value::Null => Ok(IsNull::Yes),
            Value::Bool(b) => b.to_sql(ty, out),
            Value::Int(i) => match *ty {
                Type::INT2 => i16::try_from(*i)
                    .map_err(|_| format!("{i} is out of range for smallint"))?
                    .to_sql(ty, out),
                Type::INT4 => i32::try_from(*i)
                    .map_err(|_| format!("{i} is out of range for integer"))?
                    .to_sql(ty, out),
                Type::INT8 => i.to_sql(ty, out),
                Type::FLOAT4 => (*i as f32).to_sql(ty, out),
                _ => (*i as f64).to_sql(ty, out),
            },
            Value::Real(r) => match *ty {
                Type::FLOAT4 => {
                    let narrow = *r as f32;
                    if r.is_finite() && narrow.is_infinite() {
                        return Err(format!("{r} is out of range for real").into());
                    }
                    narrow.to_sql(ty, out)
                }
                _ => r.to_sql(ty, out),
            },
            Value::Text(s) if *ty == Type::BYTEA => {
                out.put_slice(s.as_bytes());
                Ok(IsNull::No)
            }
            Value::Blob(b) if *ty == Type::BYTEA => {
                out.put_slice(b);
                Ok(IsNull::No)
            }
            // The driver's own encoder: some text-like types, such as `ltree`, put a version byte first.
            Value::Text(s) => s.to_sql(ty, out),
            Value::Blob(b) => std::str::from_utf8(b)
                .map_err(|_| format!("the bytes are not UTF-8 text for {ty}"))?
                .to_sql(ty, out),
        }
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    fn encode_format(&self, ty: &Type) -> tokio_postgres::types::Format {
        if self.binary(ty) {
            tokio_postgres::types::Format::Binary
        } else {
            tokio_postgres::types::Format::Text
        }
    }

    to_sql_checked!();
}

fn text_of(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Real(r) if r.is_nan() => "NaN".into(),
        Value::Real(r) if r.is_infinite() => if *r > 0.0 { "Infinity" } else { "-Infinity" }.into(),
        Value::Real(r) => r.to_string(),
        Value::Text(s) => s.clone(),
        Value::Blob(b) => String::from_utf8_lossy(b).into_owned(),
    }
}

/// The column types a result may hold (ADR 0069).
fn readable(ty: &Type) -> bool {
    <bool as FromSql>::accepts(ty)
        || <i64 as FromSql>::accepts(ty)
        || <i32 as FromSql>::accepts(ty)
        || <i16 as FromSql>::accepts(ty)
        || <f64 as FromSql>::accepts(ty)
        || <f32 as FromSql>::accepts(ty)
        || <&str as FromSql>::accepts(ty)
        || <&[u8] as FromSql>::accepts(ty)
}

/// Why a value was not read.
enum Unread {
    /// Over `MAX_VALUE_LEN`, found before it is copied.
    Long,
    Bad(tokio_postgres::Error),
}

fn read(row: &Row, i: usize, ty: &Type) -> Result<Value, Unread> {
    fn or_null<T>(value: Option<T>, f: impl FnOnce(T) -> Value) -> Value {
        value.map_or(Value::Null, f)
    }
    fn short<T: AsRef<[u8]> + ?Sized>(value: Option<&T>) -> Result<Option<&T>, Unread> {
        match value {
            Some(v) if v.as_ref().len() > MAX_VALUE_LEN => Err(Unread::Long),
            v => Ok(v),
        }
    }
    let bad = Unread::Bad;
    Ok(if <bool as FromSql>::accepts(ty) {
        or_null(row.try_get(i).map_err(bad)?, Value::Bool)
    } else if <i64 as FromSql>::accepts(ty) {
        or_null(row.try_get(i).map_err(bad)?, Value::Int)
    } else if <i32 as FromSql>::accepts(ty) {
        or_null(row.try_get::<_, Option<i32>>(i).map_err(bad)?, |v| Value::Int(v.into()))
    } else if <i16 as FromSql>::accepts(ty) {
        or_null(row.try_get::<_, Option<i16>>(i).map_err(bad)?, |v| Value::Int(v.into()))
    } else if <f64 as FromSql>::accepts(ty) {
        or_null(row.try_get(i).map_err(bad)?, Value::Real)
    } else if <f32 as FromSql>::accepts(ty) {
        or_null(row.try_get::<_, Option<f32>>(i).map_err(bad)?, |v| {
            Value::Real(v.into())
        })
    } else if <&str as FromSql>::accepts(ty) {
        or_null(short(row.try_get::<_, Option<&str>>(i).map_err(bad)?)?, |v| {
            Value::Text(v.to_string())
        })
    } else {
        or_null(short(row.try_get::<_, Option<&[u8]>>(i).map_err(bad)?)?, |v| {
            Value::Blob(v.to_vec())
        })
    })
}

/// A quoted SQL name.
fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A quoted SQL string.
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use tokio_postgres::error::Severity;

    use super::{Limited, MAX_MESSAGE, Names, ends_session, first_word, in_one_transaction, row_statement};

    #[test]
    fn an_error_ends_the_session_by_its_untranslated_severity() {
        assert!(ends_session(Some(Severity::Fatal), "ВАЖНО"));
        assert!(ends_session(Some(Severity::Panic), "ПАНИКА"));
        assert!(!ends_session(Some(Severity::Error), "ОШИБКА"));
        assert!(
            !ends_session(Some(Severity::Error), "FATAL"),
            "the translated text never decides"
        );
        assert!(ends_session(None, "FATAL"));
        assert!(!ends_session(None, "ERROR"));
    }

    #[test]
    fn a_resource_gets_a_schema_and_two_roles_named_after_it() {
        let names = Names::of("darqlinemp", "gangs").expect("names");
        assert_eq!(
            (names.schema.as_str(), names.owner.as_str(), names.requests.as_str()),
            ("gangs", "darqlinemp.gangs.owner", "darqlinemp.gangs")
        );
        let other = Names::of("darqlinemp", "gangs_owner").expect("names");
        assert_ne!(other.requests, names.owner, "no resource's role is another's");
        assert_ne!(names.note(&names.owner), names.note(&names.requests));
        let e = Names::of("darqlinemp", "pg_stats")
            .err()
            .expect("a reserved schema name");
        assert!(e.contains("pg_"), "{e}");
        let e = Names::of(&"r".repeat(30), &"g".repeat(31))
            .err()
            .expect("a name over 63 bytes");
        assert!(e.contains("over 63 bytes"), "{e}");
    }

    #[test]
    fn the_first_word_skips_comments_and_parentheses() {
        assert_eq!(first_word("  select 1"), "select");
        assert_eq!(first_word("-- note\n(( WITH x AS (SELECT 1) SELECT * FROM x"), "WITH");
        assert_eq!(first_word("/* a /* nested */ comment */ DELETE FROM t"), "DELETE");
        assert_eq!(first_word("/* never closed SELECT"), "");
    }

    #[test]
    fn only_row_statements_pass() {
        for sql in [
            "SELECT 1",
            "insert into t values (1)",
            "(VALUES (1))",
            "TABLE t",
            "MERGE INTO t USING s ON true",
        ] {
            assert!(row_statement(sql).is_ok(), "{sql}");
        }
        for sql in [
            "COMMIT",
            "BEGIN",
            "SET ROLE x",
            "RESET ALL",
            "COPY t TO STDOUT",
            "DO $$ BEGIN END $$",
            "CALL p()",
            "LOCK t",
            "CREATE TABLE x (id int)",
            "-- only a comment",
        ] {
            let e = row_statement(sql).expect_err(sql);
            assert!(e.starts_with("not allowed"), "{sql}: {e}");
        }
    }

    #[test]
    fn a_migration_runs_as_one_quoted_block() {
        let sql = "CREATE TABLE t (id int); CREATE FUNCTION f() RETURNS int AS $$ SELECT 1 $$ LANGUAGE sql;";
        let wrapped = in_one_transaction(sql).expect("wrapped");
        let tag = &wrapped[3..wrapped.find("_do$").expect("the block's tag")];
        assert!(tag.starts_with("$dlmp_") && tag.len() == 22, "{wrapped}");
        assert_eq!(
            wrapped,
            format!("DO {tag}_do$ BEGIN EXECUTE {tag}${sql}{tag}$; END {tag}_do$")
        );
    }

    #[test]
    fn a_message_over_the_limit_fails_the_stream_as_its_header_arrives() {
        let oversized = Arc::new(AtomicBool::new(false));
        let mut limited = Limited::new((), oversized.clone());
        let message = |len: u32| {
            let mut bytes = vec![b'D'];
            bytes.extend_from_slice(&len.to_be_bytes());
            bytes
        };
        // A whole small message, then a header split across two reads.
        let mut small = message(4 + 3);
        small.extend_from_slice(b"abc");
        limited.scan(&small).expect("a small message");
        let big = message(4 + MAX_MESSAGE as u32);
        limited.scan(&big[..2]).expect("half a header");
        limited.scan(&big[2..]).expect("a message at the limit");
        limited.scan(&vec![0; MAX_MESSAGE]).expect("its body");
        assert!(!oversized.load(std::sync::atomic::Ordering::Relaxed));
        let over = message(5 + MAX_MESSAGE as u32);
        limited.scan(&over).expect_err("a message over the limit");
        assert!(oversized.load(std::sync::atomic::Ordering::Relaxed));
    }
}
