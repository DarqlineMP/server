# Storing data

A resource that declares `[storage]` gets its own database, `dlmp.db`, which the server keeps across restarts: in
SQLite files in its `data/` folder, or on a [PostgreSQL](../server/configuration.md#storage-on-postgresql),
[MySQL or MariaDB](../server/configuration.md#storage-on-mysql-and-mariadb) server the operator configures. The
[`accounts`](../../resources/accounts/) resource used on this page keeps one account per launcher installation; its
code is covered by the server's tests.

## Declare the storage

The manifest lists the migrations that create and update the schema, for each backend the resource supports:

<<< @/../resources/accounts/resource.toml

Each migration runs once, in order, before the resource's scripts. On SQLite and PostgreSQL it runs in a transaction
of its own: it must not start or end one with `BEGIN`, `COMMIT` or `ROLLBACK`. Never edit a migration that has already
run on a server; add a new one instead. Line endings do not count as an edit: LF and CRLF give the same migration.
The SQL is the backend's own; the server does not translate it:

::: code-group

<<< @/../resources/accounts/migrations/sqlite/001_accounts.sql [SQLite]

<<< @/../resources/accounts/migrations/postgres/001_accounts.sql [PostgreSQL]

<<< @/../resources/accounts/migrations/mysql/001_accounts.sql [MySQL and MariaDB]

:::

A resource that lists only one backend runs only on servers with that backend. MySQL and MariaDB have a list each,
`mysql` and `mariadb`; `accounts` lists the same file under both, because its SQL is valid on both and tested on both.

MySQL and MariaDB commit every schema change at once, so a migration there is not rolled back when it fails. After
any failure, a syntax error included, the resource does not start until the operator has repaired its database, as the
error explains. Test each migration before it ships, put one schema change in each to keep a repair small, and use
InnoDB tables, the default: the server refuses any other engine.

## Query it

Every call queues its statement and returns immediately; the result comes in a later server step. A sign-in in
`accounts` runs up to three queries in turn, so it runs them in a task:
[`dlmp.async`](../../resources/.types/dlmp.lua#dlmp.async) starts the task, and each
[`dlmp.db.query_await`](../../resources/.types/dlmp.lua#DlmpDb.query_await) suspends it until its rows arrive. The step
goes on meanwhile, and so do the other players' sign-ins:

<<< @/../resources/accounts/server.lua

- [`query_await`](../../resources/.types/dlmp.lua#DlmpDb.query_await) returns the rows,
  [`exec_await`](../../resources/.types/dlmp.lua#DlmpDb.exec_await) the number of changed rows and
  [`transaction_await`](../../resources/.types/dlmp.lua#DlmpDb.transaction_await) `true`; each returns `nil, err` when
  the statement failed or the queue is full. They work only inside a task.
- Outside a task, [`dlmp.db.query`](../../resources/.types/dlmp.lua#DlmpDb.query),
  [`exec`](../../resources/.types/dlmp.lua#DlmpDb.exec) and
  [`transaction`](../../resources/.types/dlmp.lua#DlmpDb.transaction) pass the same results to a callback:

  ```lua
  dlmp.db.query("SELECT name FROM accounts WHERE id = ?", { id }, function(rows, err)
      if rows then print(rows[1] and rows[1].name) end
  end)
  ```

- Pass values as parameters, never concatenated into the SQL: `?` on SQLite, MySQL and MariaDB, `$1`, `$2`... on
  PostgreSQL.
- A statement that returns rows, such as `INSERT ... RETURNING`, goes through `query`; `exec` and a transaction fail
  on it. MySQL returns no rows from a change, so `accounts` reads the account after its update there.
  [`dlmp.db.backend`](../../resources/.types/dlmp.lua#DlmpDb) is `"sqlite"`, `"postgres"`, `"mysql"` or `"mariadb"`, so
  a resource that supports several picks its SQL by it, as `accounts` does.
- On PostgreSQL a parameter takes the type the statement needs at its place, and a string is parsed as that type, so
  `{"2026-01-01"}` fills a `timestamptz`. A result column must be a boolean, an integer, a floating-point number, text
  or `bytea`; cast any other type in the SQL (`created_at::text`, `price::float8`).
- On MySQL and MariaDB the database converts a parameter to the type of its place and fails a value that does not fit.
  There is no boolean type: `true` is stored as 1 and read back as 1. A result column must be an integer, `FLOAT`,
  `DOUBLE`, text, `ENUM`, `SET` or a binary type; cast any other type in the SQL (`CAST(created_at AS CHAR)`,
  `CAST(price AS DOUBLE)`).
- Other callbacks run while a task waits, and players may leave. After each wait, check again what the task relies
  on: `accounts` admits the player only if `pending:accept()` still succeeds.
- No Lua code runs between the statements of a single call, so put any condition that must hold at write time into the
  SQL (`WHERE money >= ?`) rather than checking it in Lua first.
- The task started in `player_auth` signs that connection in: an error in it turns the connection away, and the task
  is dropped if the player leaves first. Errors, time limits and the other rules of tasks are in
  [ADR 0068](../adr/0068-lua-tasks.md).
- `account_id` is an export: a resource that lists `accounts` in its dependencies calls it as
  `dlmp.import("accounts").account_id(player:id())`. The same resource can handle the
  [events](../scripting/events.md#events-between-resources) `accounts:login` and `accounts:logout`, which carry the
  player's id and account id.

The request queue, limits and storage lifecycle are described in [Resources](../scripting/resources.md#storage).

## Move accounts from another server

Players keep their passwords when a server moves from SA:MP or MTA. Copy the old accounts into the resource's storage
with each password hash, and its salt if there is one, in columns of their own. At a player's first sign-in,
[`dlmp.verify_legacy_password`](../../resources/.types/dlmp.lua#dlmp.verify_legacy_password) checks the password
against the old hash. Once it matches, the resource stores a new hash from
[`dlmp.hash_password`](../../resources/.types/dlmp.lua#dlmp.hash_password) and deletes the old one. The server never
makes old-style hashes, so each account moves to Argon2id at its first sign-in.

The sign-in itself is a [secure request](../scripting/events.md#secure-requests) of the auth resource. Its handler
calls a function like this one with the account's row:

```lua
-- `account.hash` is set once the player has signed in here; `old_hash` and `old_salt` came from the old server.
-- `old_password` is the password in the encoding the old server hashed, the same string for plain ASCII (see below).
local function check_password(account, password, old_password, callback)
    if account.hash then
        return dlmp.verify_password(password, account.hash, callback)
    end
    return dlmp.verify_legacy_password(old_password, {
        scheme = "sha256", -- SA:MP's SHA256_PassHash(password, salt)
        hash = account.old_hash,
        salt = account.old_salt,
    }, function(matches)
        if matches then
            dlmp.hash_password(password, function(hash)
                if hash then
                    -- The row is left alone if its password or old hash changed meanwhile.
                    dlmp.db.exec(
                        "UPDATE accounts SET hash = ?, old_hash = NULL, old_salt = NULL"
                            .. " WHERE id = ? AND hash IS NULL AND old_hash = ?",
                        { hash, account.id, account.old_hash }
                    )
                end
            end)
        end
        callback(matches)
    end)
end
```

The `scheme` and `salt` describe how the old server made its hashes:

| The old server stored | `legacy` |
|---|---|
| SA:MP `SHA256_PassHash(password, salt)` | `{ scheme = "sha256", hash = hash, salt = salt }` |
| The SA:MP Whirlpool plugin's `WP_Hash` of the password | `{ scheme = "whirlpool", hash = hash }` |
| MTA `passwordHash(password, "bcrypt")`, a SA:MP bcrypt plugin | `{ scheme = "bcrypt", hash = hash }` |
| MTA `md5(password)` | `{ scheme = "md5", hash = hash }` |
| MTA `sha256(password)` or `hash("sha256", password)` | `{ scheme = "sha256", hash = hash }` |
| A hash of the salt followed by the password, such as `md5(salt .. password)` | `{ scheme = "md5", hash = hash, salt = salt, salt_first = true }` |

- The hex of a digest matches in either case. A hash that is not of its scheme's form never matches.
- The password is hashed as the bytes given. The sign-in page sends UTF-8, and an old server hashed the bytes of its
  own code page, such as Windows-1251, so a password with letters outside ASCII matches only after the resource
  converts it. The example takes the converted copy as `old_password`, because `dlmp.hash_password` takes the UTF-8
  text the page sent.
- bcrypt counts only the first 72 bytes of a password, as everywhere. A bcrypt hash with a cost above 14 never
  matches.
- Every bcrypt version is checked as crypt_blowfish (PHP's `crypt`) checks it, including `$2x$`, which reproduces that
  library's old flaw with bytes above 127, and its countermeasure in `$2a$`. A `$2a$` hash from another library, which
  has no countermeasure, matches too.
- The check runs on the server's password worker and counts against the same limits as `dlmp.verify_password`. If
  `dlmp.hash_password` cannot queue the new hash, the old one stays and the next sign-in tries again.
