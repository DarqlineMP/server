# Configuration

The server reads [`server.toml`](../../server.toml) from the directory containing `resources/` at startup.
It rereads `[resources.settings]` whenever a resource starts. The sample file lists defaults, valid ranges
and environment variables.

- Missing settings use their defaults, even if the entire file is missing.
- Environment variables (`DARQLINEMP_*`) override file settings. Command-line ports take precedence over both.
- Unknown keys, incorrect types and out-of-range values prevent startup. The server checks individual
  resource settings when the corresponding resource starts.

- `name` is the server name shown in the launcher's server list. `language`, `website` and `discord` add the
  server's languages, website and Discord invite to its panel there (empty by default, which shows nothing). A link
  that is not `https://` to a domain name, or a Discord link that is not an invite, prevents the server from starting.
  A listed server shows the language of its [list entry](listing.md); the map comes from the game mode
  (`dlmp.set_map_text`), like the mode text.
- `[network] max_connections_per_ip` limits how many players may connect from one address (5 by default; local
  connections have no limit). Raise it when many players share one address, such as a LAN event behind one router.
- `[network] connection_attempts_per_minute` limits how fast one address may start new connections: 5 at once, then
  this many per minute (30 by default; local connections have no limit). The game port completes twice as many
  encrypted handshakes for one address, 10 at once. Raise it together with
  `max_connections_per_ip` when many players join from one address at the same time.
- `[network] limit_local_connections` gives connections from this machine (loopback) the limits of any other address.
  It is off by default, so bots and local clients run without limits. Turn it on when a tunnel or a proxy on the same
  machine forwards the players: they all arrive from loopback. Every player then shares one address, so the limits
  per address count them together and a ban of that address turns them all away; the server log warns once about this
  when the first local connection arrives while the setting is off.
- `[network] control_port` moves the [secure control channel](../protocol/control-channel.md) to a TCP port of its
  own. By default it shares the game port's number with the client files.
- `[voice]` controls [voice chat](../protocol/voice.md), which travels on the game port: `enabled` turns it on or
  off and `distance` is how far a voice carries by default, in meters (5..200). `occlusion` (on by default) makes
  players hear a voice muffled behind a wall or from a closed car, and `occlusion_strength` (10..100 percent, 80 by
  default) sets how strongly; see [Occlusion](../protocol/voice.md#occlusion). A
  game mode can mute single players with `player:set_voice_muted`, give a player's voice its own distance with
  `dlmp.set_voice_distance` and put players into team or radio channels with `dlmp.create_voice_channel`.
- `[roles.<name>]` defines a staff role's rights, rank, included roles, roles it can grant and any second-factor
  requirement. The server stores [role assignments](roles.md) in `roles.toml`.
- `[[operators]]` lists who may use the [remote console](remote-console.md) and the roles each acts with. Without an
  entry the remote console is closed; an entry with the former `allow` key prevents the server from starting.
- `[resources] startup` lists the resources that start with the server; see
  [Resources](../scripting/resources.md#startup-list-and-console).
- `[resources.settings.<resource>]` sets the values of the settings a resource declares, such as `say_distance` of the
  bundled `local_chat`; see [Settings](../scripting/resources.md#settings). A wrong value or a key the resource does not
  declare keeps that resource from starting, and a table for a resource that is not installed stops the server. Edit the
  table and run `resource reload <name>` to apply a change.
- `[auth]` names the resource that decides who may join. The bundled `accounts` resource keeps one profile per launcher
  installation.
- `[storage]` chooses where resources keep their data: SQLite files in `data/` (the default), a PostgreSQL 16, 17
  or 18 database, or a MySQL or MariaDB server; see [Storage on PostgreSQL](#storage-on-postgresql) and
  [Storage on MySQL and MariaDB](#storage-on-mysql-and-mariadb).
- `[metrics] log_interval_seconds` writes the [performance report](README.md#performance-report) to the log at that
  interval; 0 turns it off. `[metrics] slow_lua_call_ms` logs a warning for every call into a resource's Lua that
  takes longer than that many milliseconds (50 by default, 0..1000; 0 turns it off).

[ADR 0050](../adr/0050-server-config-file.md) explains the design of the file.

## Storage on PostgreSQL

Create a dedicated database and give the database owner permission to create roles.

```sql
CREATE ROLE darqlinemp LOGIN CREATEROLE PASSWORD 'a long random password';
CREATE DATABASE darqlinemp OWNER darqlinemp;
```

Then select the backend in `server.toml` and pass the password through the environment:

```toml
[storage]
backend = "postgres"

[storage.postgres]
host = "db.example.org"
database = "darqlinemp"
user = "darqlinemp"
ca_file = "postgres-ca.pem"
```

```sh
DARQLINEMP_STORAGE_POSTGRES_PASSWORD='a long random password' ./darqlinemp-server
```

- At startup, the server checks that PostgreSQL is version 16 or later and the configured role owns the database
  and has `CREATEROLE`. It revokes `CREATE` and `TEMPORARY` on the database and `CREATE` on its schemas from `PUBLIC`.
  If a schema owned by another role permits `PUBLIC` to create objects, startup fails. The error shows
  the required `REVOKE` command.
- Each resource that uses storage gets a schema with its name and two roles. The server uses
  `<user>.<resource>.owner` for migrations and `<user>.<resource>` for queries. Configure `pg_hba.conf`
  to allow password authentication for these roles and the server role.
- The server marks the roles it creates with comments. A conflicting role name prevents the resource from starting.
  The server generates fresh random passwords at each startup and holds them in memory. Resources can access
  only the data in their own schemas.
- Roles belong to the whole PostgreSQL cluster: two servers on one cluster need different server roles.
- `tls = "verify"` needs the CA certificate that signed the database's certificate in `ca_file`; `tls = "off"` is for a
  database on the same host or a private network.
- Stopping or removing a resource keeps its schema and roles; drop them by hand when the data is no longer needed.

[ADR 0069](../adr/0069-postgresql-storage.md) explains the design.

## Storage on MySQL and MariaDB

The server supports MySQL 8.4 and 9.7 and MariaDB 10.11, 11.4, 11.8 and 12.3, and its tests run on each of them.
Newer releases speak the same protocol and are expected to work, but are not tested. Other servers that speak the
MySQL protocol, such as Percona Server, TiDB or Vitess, are not supported: they may accept the connection and still
differ in SQL, types or transactions.

As a database administrator, create a dedicated database and a user that can create other users.
Grant it privileges on the main database and all resource databases, whose names start with
the main database name followed by an underscore.

```sql
CREATE USER 'darqlinemp'@'%' IDENTIFIED BY 'a long random password';
GRANT CREATE USER ON *.* TO 'darqlinemp'@'%';
CREATE DATABASE darqlinemp;
GRANT ALL PRIVILEGES ON darqlinemp.* TO 'darqlinemp'@'%';
GRANT ALL PRIVILEGES ON `darqlinemp\_%`.* TO 'darqlinemp'@'%' WITH GRANT OPTION;
```

Then select the backend in `server.toml` and pass the password through the environment:

```toml
[storage]
backend = "mysql"

[storage.mysql]
host = "db.example.org"
database = "darqlinemp"
user = "darqlinemp"
ca_file = "mysql-ca.pem"
```

```sh
DARQLINEMP_STORAGE_MYSQL_PASSWORD='a long random password' ./darqlinemp-server
```

- Use `backend = "mysql"` for both products. At startup the server detects the database engine and selects
  the matching migrations. Resources can read `dlmp.db.backend` to determine whether the engine is
  `"mysql"` or `"mariadb"`.
- The server checks the database version, the `CREATE USER` privilege and the ability to grant permissions on
  `darqlinemp\_%`. A failed check stops startup and the error identifies the missing grant. On MySQL, disable
  `partial_revokes` so the wildcard in the grant works as intended.
- The server creates three tables in `darqlinemp` to track the users and databases it creates and the migrations
  it applies.
- Each resource with storage gets the database `darqlinemp_<resource>` and two users, `darqlinemp.<resource>.owner`
  for its migrations and `darqlinemp.<resource>` for its requests, at host `%`. A user name is at most 32 bytes, so
  the server database's name and the resource's name together have at most 25. The server refuses to start a resource
  whose user or database name is taken by one it did not make, or whose user has a grant beyond its database, such as a
  role or, on MariaDB, a grant to `PUBLIC`. It gives the users new random passwords at every start and keeps them only
  in memory. A resource can reach only the rows of its own database.
- A server that keeps a binary log, as MySQL does by default, lets the resources' migrations create triggers and
  stored functions only with `log_bin_trust_function_creators` on; the server warns at start when it is off.
- `CREATE USER` lets its holder change other accounts: on MySQL every account without the `SYSTEM_USER` privilege,
  on MariaDB every account. Keep the server user's password as safe as an administrator's, or give the server an
  instance of its own.
- If two servers share an instance, choose database names such as `dlmp_a` and `dlmp_b` so neither name
  is a prefix of the other.
- `tls = "verify"` needs the CA certificate that signed the database's certificate in `ca_file`; `tls = "off"` is for a
  database on the same host or a private network.
- A resource whose database is gone while its migrations are recorded does not start: restore the database from a
  backup, or delete the resource's rows from `darqlinemp.dlmp_migrations` to start it empty.
- Stopping or removing a resource keeps its database and users; drop them by hand when the data is no longer needed,
  and delete the resource's rows from `darqlinemp.dlmp_users`, `darqlinemp.dlmp_databases` and
  `darqlinemp.dlmp_migrations`.

[ADR 0070](../adr/0070-mysql-mariadb-storage.md) explains the design.

## Default file

<<< @/../server.toml
