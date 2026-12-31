# A MySQL or MariaDB database and two users per resource

Status: Accepted (2026-11-28)

## Context

[ADR 0054](0054-resource-storage.md) gives every resource an SQL namespace, and
[ADR 0069](0069-postgresql-storage.md) puts the namespaces on PostgreSQL. Many hosts already run MySQL or MariaDB.
The two products share a wire protocol and much of their SQL, but they differ in types, upserts, `RETURNING`, password
plugins and statement time limits, and each has changed since the two split. A server that speaks the protocol
promises less still. Neither product has schemas inside a database, so a namespace has to be a database of its own. A
user can grant only the rights it holds itself, and every schema change commits at once, so a migration cannot be
rolled back.

## Decision

- **One backend for two products.** `[storage] backend = "mysql"` in `server.toml` selects it, and `[storage.mysql]`
  takes the same keys as `[storage.postgres]`. The server reads `VERSION()` at start and treats the server as MariaDB
  or MySQL. `dlmp.db.backend` is `"mysql"` or `"mariadb"`, and the resource's migrations are the list of that name in
  `[storage.migrations]`. The server never runs the list of one product on the other: a resource whose SQL suits both
  lists the same files under both keys. MySQL 8.4 and 9.7 and MariaDB 10.11, 11.4, 11.8 and 12.3 are supported and
  tested. Older versions prevent startup. Newer versions can start but have not been tested. Other servers that speak the
  protocol, such as Percona Server, TiDB or Vitess, are not supported. The request, reply and namespace types, the
  worker per namespace and the callbacks and tasks stay as they are.
- **The operator gives the server one user and one database.** The server's database holds the server's records and
  names the resources' databases and users:

  ```sql
  CREATE USER 'darqlinemp'@'%' IDENTIFIED BY '...';
  GRANT CREATE USER ON *.* TO 'darqlinemp'@'%';
  CREATE DATABASE darqlinemp;
  GRANT ALL PRIVILEGES ON darqlinemp.* TO 'darqlinemp'@'%';
  GRANT ALL PRIVILEGES ON `darqlinemp\_%`.* TO 'darqlinemp'@'%' WITH GRANT OPTION;
  ```

  The server checks the version, `CREATE USER` and the grantable rights on `darqlinemp\_%` before any resource starts,
  and reports any missing `GRANT` as a startup error. MySQL deprecates wildcards in database grants and reads them
  literally when `partial_revokes` is on, so the server refuses that setting. The password comes from `server.toml` or
  an environment variable and never reaches Lua or the log.
- **A database and two users per resource.** For resource `gangs` the server makes the database `darqlinemp_gangs`,
  the user `darqlinemp.gangs.owner`, which runs the migrations, and the user `darqlinemp.gangs`, which runs the
  resource's requests, both at host `%`. A resource name has no dot, so no two resources share a user name, and a
  grant names the database with `_` and `%` escaped, so it never covers another one. Startup fails if a username exceeds MySQL's 32-byte limit
  or a database name exceeds 64. The owner may change the schema of its database and define views,
  triggers and routines in it, which run with its rights; it cannot make temporary tables, events or grants. A MySQL or
  MariaDB server that keeps a binary log lets a user without `SUPER` define triggers and stored functions only with
  `log_bin_trust_function_creators` on; the server warns at start when it is off. The request user may select, insert,
  update and delete rows of the database's tables and execute its routines, and nothing else. A session of either user
  starts with `SET ROLE NONE`, so a role the database activates at login gives it nothing, and the user cannot set one
  again. Before the namespace opens, each user's `SHOW GRANTS` must list only its login and its rights on its own
  database. Any assigned role prevents startup. On MariaDB, a grant to `PUBLIC` also prevents startup
  because it applies to every user. The
  server records the users and the database it makes in its own database and does not take over a user or a database
  of that name it did not record, as the grants would reach every table of that database. A recorded user the operator
  dropped is made again. A recorded database that is gone is made again only while no migration of the resource is
  recorded: made empty under the records, it would miss the tables of the migrations they list, so the start fails
  until the operator restores it or removes those records. At every start the server gives both users new random
  passwords, which it keeps only in memory, takes away any right it did not give, and limits each user to 3
  connections. To MySQL it sends the password, which MySQL hides in its
  logs; to MariaDB, which logs it, it sends the password's hash instead. Stopping a resource keeps its database, users
  and data.
- **The server sets every session.** Strict `sql_mode`, so a value out of range or too long fails instead of being cut;
  UTC; InnoDB as the default engine; and an idle limit of 60 seconds, so a session the server lost to a broken network
  gives its locks back. A change counts the rows the statement matched, as on SQLite and PostgreSQL, except where
  MySQL and MariaDB count otherwise: `INSERT ... ON DUPLICATE KEY UPDATE` counts 2 for each row it updates, and
  `REPLACE` 2 for each row it replaces.
- **Migrations run as scripts, and their records say how far they got.** The owner user runs each migration's
  statements in order and commits a transaction the migration left open. The server records the migration in its own
  database as `started` before it runs and `applied` after it, where no resource user can reach the record. A schema
  change commits at once, so a migration that fails is not rolled back, and any failure may have left part of it
  applied: a `CALL`, a `CREATE OR REPLACE` or a function a statement calls may change the database before the
  statement fails, and a routine can raise any error, a syntax error included. A migration that ran over its time limit
  is not committed, but may have changed the database too. In every such case the record stays `started`, and the
  namespace does not open until the operator has repaired the database and removed the record, or marked it
  `applied`. After each migration every table of the database, MariaDB's system-versioned tables included, must use
  InnoDB, as a table that cannot roll back would keep the rows of a failed request. The other rules of ADR 0054 hold:
  an applied migration that was edited or removed stops the resource.
- **Only row statements.** A resource statement must start with `SELECT`, `INSERT`, `UPDATE`, `DELETE`, `REPLACE`,
  `WITH`, `VALUES` or `TABLE`, after opening parentheses and comments as MySQL reads them (`#`, `-- `, and `/* */`,
  which does not nest). An executable comment (`/*! */`, `/*M! */`) is code and refuses the statement, as does anything
  else (transaction and session control, `LOCK`, `LOAD`, `DO`, `CALL`, `HANDLER`, `KILL`). A request runs as a prepared
  statement, so it holds one statement. Parameters are `?`. As on SQLite, only a query returns rows: a statement with
  result columns, such as MariaDB's `INSERT ... RETURNING`, fails `exec` and a transaction.
- **Types.** A parameter goes by its kind: an integer, a number, a string as bytes, a boolean as 1 or 0; the database
  converts it to the type of its place under the strict mode. A number that is not finite fails the request, as neither
  product stores NaN or infinity. A result column of an integer type, `FLOAT`, `DOUBLE`, a text type, `ENUM` or `SET`
  becomes the Lua value of that kind, and one of a binary type a string of its bytes. There is no boolean type:
  `BOOLEAN` is `TINYINT(1)` and reads as 0 or 1. A `BIGINT UNSIGNED` over 2^63 - 1 fails the request. A `DECIMAL`
  column fails the request with its name, so the SQL casts it (`CAST(price AS DOUBLE)`), and so does any other type,
  such as a date, a time or MySQL's `JSON` (`CAST(made AS CHAR)`). A result past a limit, or with a value the server
  cannot read, fails the request after the rest of it is read and dropped, so the request is rolled back on its
  connection before its answer. The client reads no packet longer than the result limit with its framing: a longer row
  fails the request and the connection before it is buffered.
- **Time limits and the connection.** A request has 5 seconds and a migration 60, and a connection attempt 5, from the
  TCP connect through TLS and authentication. Neither product limits every statement's time the same way, so the server
  keeps the time itself: at the limit the request sends no further statement and no commit, and the server sends `KILL
  QUERY` for the session from a second connection of the same user, to the address the session's connection went to. A
  request that answers then fails and is rolled back, even when its statement ended on its own after the limit, and the
  connection serves the next request; only a commit sent before the limit may still go through. A connection that breaks
  after the limit ends the request too, without the run on a new connection below. One that has not answered a second
  later has its session ended with `KILL CONNECTION`, and its connection is dropped. The rest is as on PostgreSQL: the
  5-second hold after a failed connection attempt, a request past its deadline or one whose connection broke for good; a
  rollback before every failed request's answer; one more run of a request whose connection broke before its commit,
  which also covers a session the database ended while idle; and an error that says a request may have been applied when
  the connection broke during its commit. As with sequences on PostgreSQL, an `AUTO_INCREMENT` value a rolled-back
  request took is not given back. No error contains a password.
- **TLS.** `tls = "verify"`, the default, requires TLS 1.2 or later and checks the server's certificate and host name
  against the CA certificates in `ca_file` only. `tls = "off"` connects without TLS, for a database on the same host
  or a private network.

## Consequences

- The server depends on `mysql_async`, with rustls and the ring provider it already uses, and on `mysql_common` and
  `sha1` for the packet limit and the MariaDB password hash. Each namespace worker drives its connection on a
  single-threaded runtime of its own. The wire protocol does not change.
- The shipped `accounts` resource lists one migration for both products; the `demo` resource shares its schema but
  writes its upserts for each product.
- `CREATE USER` lets its holder change other accounts: on MySQL every account without `SYSTEM_USER`, on MariaDB every
  account. The server user's password is as sensitive as an administrator's.
- Two servers on one instance need server databases whose names do not start one another's.
- When MySQL removes wildcards from database grants, the server user's grant has to change, and this decision with it.
- The request user can still read the metadata of its own objects in `information_schema`, take named locks with
  `GET_LOCK`, which every session of the instance shares, and keep a statement busy until its time limit. Isolation
  covers the resources' data, not their use of the server's capacity.
- The integration tests run when `DLMP_TEST_MYSQL` names a server user's connection string, on each supported release
  of both products.

## Alternatives considered

- **A backend and a driver for each product.** They share the protocol, and one driver serves both; the product
  matters to the SQL, which the resource writes.
- **One dialect name for both.** The products differ in upserts, `RETURNING`, JSON and types; a resource would have to
  find out which one it runs on by trial.
- **MariaDB falling back to the MySQL migrations.** A resource would run SQL on a product nobody tested it on.
- **Global rights with `GRANT OPTION`.** No wildcard, but the server user could read and change every database of the
  instance, the system's own included.
- **All resources in one database, with grants on their tables.** An owner with the right to create tables could alter
  or drop another resource's, and a grant cannot name a table before a migration makes it.
- **The migration records in the resource's database.** Its owner and request users could change them.
- **Removing the record when the first statement had a syntax error.** The error code proves nothing: a routine can
  raise it, and a statement can change the database before it fails.
- **The database's own statement time limits.** MySQL's `max_execution_time` covers only `SELECT`, and MariaDB's
  `max_statement_time` is set differently; neither stops a session that turned it off.
- **The blocking `mysql` client.** As in ADR 0069, it cannot bound a handshake or a reply that never comes.
