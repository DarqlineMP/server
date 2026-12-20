# Configuration

The server reads [`server.toml`](../../server.toml) once at startup, from the folder that contains `resources/`; only
`[resources.settings]` is read again, whenever a resource starts. The copy in the repository is the reference: it lists
every setting with its default value, valid range and environment variable.

- A missing file or key uses the default value.
- Environment variables (`DARQLINEMP_*`) override the file, and ports given on the command line override both.
- An unknown key, a value of the wrong type or a value out of range prevents the server from starting, so a typo never
  goes unnoticed. The values in `[resources.settings]` are the exception: they are checked when their resource starts,
  as described below.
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
- `[roles.<name>]` defines the roles of staff: their rights, rank, the roles each includes and may hand out, and
  whether it waits for a second factor; see [Roles and rights](roles.md). Who holds which role is kept in `roles.toml`.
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

Give the server a database of its own and one role that owns it and may create roles:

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

- At start the server checks the version (16 or later), that the role has `CREATEROLE` and owns the database, and
  takes `CREATE` and `TEMPORARY` on the database and `CREATE` on its schemas away from `PUBLIC`. A failed check stops
  the server, and so does a schema of another owner that lets `PUBLIC` create objects; the error names the `REVOKE` to
  run.
- Each resource with storage gets a schema named after it and two roles, `<user>.<resource>.owner` for its migrations
  and `<user>.<resource>` for its requests; `pg_hba.conf` must let them log in with a password, like the server role.
  The server comments the roles it makes and refuses to start a resource whose role name is taken by another role.
  The server gives them new random passwords at every start and keeps them only in memory. A resource can reach only
  the rows of its own schema.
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

Give the server a database of its own and one user that may create users and owns every database whose name starts
with that database's name and an underscore. As an administrator:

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

- `backend = "mysql"` covers both products. The server finds out at start which one it reached, and resources see it
  as `dlmp.db.backend`, `"mysql"` or `"mariadb"`, and take the migrations of that name.
- At start the server checks the version, that the user has `CREATE USER` and may grant on the databases
  `darqlinemp\_%`, and makes three tables of its own in `darqlinemp`: the users and databases it made and the
  migrations it applied. A
  failed check stops the server, and the error names the missing `GRANT`. On MySQL, `partial_revokes` must be off, as
  it turns the wildcard of that grant into a literal character.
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
- Two servers on one instance need server databases whose names do not start one another's, such as `dlmp_a` and
  `dlmp_b`.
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
