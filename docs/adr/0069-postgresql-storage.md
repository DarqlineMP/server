# Resource storage on PostgreSQL: a schema and two roles per resource, made by the server

Status: Accepted (2026-11-28); clarified 2026-12-01: `dlmp.db.backend` also names MySQL and MariaDB
([ADR 0070](0070-mysql-mariadb-storage.md))

## Context

[ADR 0054](0054-resource-storage.md) gives every resource an SQL namespace and starts with SQLite. A server that keeps
its data in a PostgreSQL server it already runs, backs up and monitors needs the same `dlmp.db` there. PostgreSQL has
no statement authorizer like SQLite's, so the namespace boundary has to come from the database's own roles and
privileges. Its connection is a network link that can break while a write commits.

## Decision

- **One backend per server.** `[storage] backend = "postgres"` in `server.toml` selects PostgreSQL for every resource;
  the default stays `"sqlite"`. Versions 16, 17 and 18 are supported and tested. The request, reply and namespace types
  stay the same: each namespace keeps one worker thread with one connection, its requests run strictly in order, and
  callbacks, tasks, limits and lifecycle work as on SQLite.
- **The operator gives the server one role.** It has `CREATEROLE` and owns a database dedicated to the server:

  ```sql
  CREATE ROLE darqlinemp LOGIN CREATEROLE PASSWORD '...';
  CREATE DATABASE darqlinemp OWNER darqlinemp;
  ```

  Its password comes from `server.toml` or an environment variable and never reaches Lua or the log. The server
  revokes `CREATE` and `TEMPORARY` on that database and `CREATE` on its schemas from `PUBLIC`, so a resource role
  cannot keep a table outside its schema; a schema it cannot close, because another role owns it, refuses the start.
- **A schema and two roles per resource.** For resource `gangs`, served by role `darqlinemp`, the server makes the
  schema `gangs`, the role `darqlinemp.gangs.owner`, which owns the schema and runs the migrations, and the role
  `darqlinemp.gangs`, which runs the resource's requests. A resource name has no dot, so no two resources share a role
  name. The server marks the roles it makes with a comment and does not take over a role of that name without the
  mark. A name over 63 bytes refuses the start, and so does a resource whose name starts with `pg_`, which PostgreSQL
  reserves for its own schemas. The request role may
  only use the schema and select, insert, update and delete rows of its tables and use its sequences; it cannot change
  the schema, make temporary tables, or reach another resource's schema. The server sets both roles' `search_path` to
  the schema, so SQL names tables without a schema. The server gives both roles new random passwords each time the
  resource starts and keeps them only in memory; it sends a SCRAM verifier, so the password itself never reaches the
  database's log. Stopping a resource keeps its schema, roles and data.
- **The server applies migrations as the owner role,** each in its own transaction, and records them in the schema's
  `_dlmp_migrations` table, which the request role cannot read. A migration runs as one PL/pgSQL `EXECUTE`, which
  refuses transaction control, so a `COMMIT` or `ROLLBACK` in it fails the migration instead of separating it from its
  record. The rules of ADR 0054 hold: a resource without
  `[storage.migrations] postgres` does not start, and an applied migration that was edited or removed stops it.
- **Only row statements.** A resource statement must start with `SELECT`, `INSERT`, `UPDATE`, `DELETE`, `MERGE`,
  `WITH`, `VALUES` or `TABLE`, after comments and opening parentheses; anything else (transaction and session control,
  `COPY`, `DO`, `CALL`, `LOCK`) is refused before it runs. A request holds one statement. Parameters are positional,
  `$1` to `$n`, as PostgreSQL writes them; the server does not translate SQL. As on SQLite, only a query returns
  rows: a statement with result columns, such as `INSERT ... RETURNING`, fails `exec` and a transaction.
- **Types.** A parameter takes the type PostgreSQL infers for its place: an integer binds to `smallint`, `integer` and
  `bigint` within their range, a number to `real` within its range and `double precision`, a boolean to `boolean`, a
  string to the text types and `bytea`; any other combination, such as a string for `timestamptz`, `uuid`, `jsonb` or
  `numeric`, is sent as text for PostgreSQL to parse. A result column of type `boolean`, an integer type, `real`,
  `double precision`, a text type or `bytea` becomes the Lua value of that kind; any other type fails the request with
  the column's name, so the SQL casts it (`created_at::text`, `price::float8`). The server reads no message from
  PostgreSQL longer than the result limit with its framing: a longer row fails the request and the connection before it
  is buffered. A longer message during the commit, such as a notice from a deferred trigger, fails the request as one
  that may have been applied.
- **Time limits and the connection.** A request has 5 seconds and a migration 60: the role's `statement_timeout`
  stops a statement at that limit and keeps the connection. A connection attempt has 5 seconds, from the TCP connect
  through TLS and authentication. One second after a request's or a migration's limit the server sends a cancel
  request to the address the connection went to and drops the connection, so a session that turned its timeout off,
  or a database that stopped answering, cannot hold the worker, and a late cancel cannot reach the next request.
  After a failed connection attempt, a request past that deadline or a request whose connection broke for good (on
  its retry, or during the commit), the worker fails the namespace's requests at
  once for 5 seconds before it tries again, so a queue drains in seconds during an outage and a stop or restart does
  not wait for it. Every request runs in a transaction of its own, and a failed one is rolled back before its answer,
  so its locks are free when the resource hears of it. A connection that breaks before the commit leaves nothing of
  the request applied, apart from sequence values, which PostgreSQL never rolls back: the worker connects again and
  runs that request once more, which also covers a connection the database closed while it was idle. A connection
  that breaks
  during the commit fails the request with an error that says it may have been applied, and the server never repeats
  it. A request that finds the database unreachable fails as not applied. No error contains a password or a
  connection string.
- **TLS.** `tls = "verify"`, the default, requires TLS 1.2 or later and checks the server's certificate and host name
  against the CA certificates in `ca_file`. `tls = "off"` connects without TLS, for a database on the same host or a
  private network.
- **The dialect is the resource's choice.** `dlmp.db.backend` is `"sqlite"` or `"postgres"` (and `"mysql"` or
  `"mariadb"` since [ADR 0070](0070-mysql-mariadb-storage.md)); a resource that supports several picks its SQL by it.
  The 1 GiB namespace limit is SQLite's: a PostgreSQL namespace is limited by the database.

## Consequences

- The server depends on `tokio-postgres` and `tokio-postgres-rustls`, with the ring provider it already uses; each
  namespace worker drives its connection on a single-threaded runtime of its own. The wire protocol does not change.
- The shipped `accounts` resource has migrations for both backends and picks its SQL by `dlmp.db.backend`.
- Roles are global to a PostgreSQL cluster, so two servers sharing a cluster need different server roles.
- The request role can still read the system catalogs, as every PostgreSQL role can, and call functions PostgreSQL
  grants to everyone, such as advisory locks and large objects. Isolation covers the resources' data, not their use
  of the database's capacity.
- The integration tests run when `DLMP_TEST_POSTGRES` names a server role's connection string, on each supported
  version.

## Alternatives considered

- **One connection as the server role and `SET ROLE` per resource.** `SELECT set_config('role', ...)` takes the role
  back, so a resource's statement could act as the server.
- **Roles the operator makes for every resource.** No `CREATEROLE`, but a manual step and a secret for every resource
  the server runs.
- **One role and a schema per resource on `search_path`.** Isolation by convention only: a resource could name
  another resource's schema.
- **The blocking `postgres` client.** It cannot bound a TLS handshake or a reply that never comes, and another thread
  cannot drop its connection, so a stalled database could hold a worker, and with it a resource restart or the
  shutdown, without end.
- **A connection pool or an async client per server.** Every namespace already runs its requests in order on one
  connection; a pool adds nothing to that and hides which connection ran a write.
- **PostgreSQL 14 and 15.** 14 is out of support since November 2026, and a new server picks a current release;
  `GRANT ... WITH SET`, which the provisioning uses, exists only since 16.
