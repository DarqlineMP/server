# Storing data

A resource that declares `[storage]` gets its own database, `dlmp.db`, which the server keeps in its `data/` folder
across restarts. The [`accounts`](../../resources/accounts/) resource used on this page keeps one account per launcher
installation; its code is covered by the server's tests.

## Declare the storage

The manifest lists the migrations that create and update the schema:

<<< @/../resources/accounts/resource.toml

Each migration runs once, in order, before the resource's scripts. Never edit a migration that has already run on a
server; add a new one instead.

<<< @/../resources/accounts/migrations/sqlite/001_accounts.sql

## Query it

Every call queues the statement and returns immediately; the result is delivered to a callback in a later server step.
The `accounts` sign-in waits for its query to finish before it admits the player:

<<< @/../resources/accounts/server.lua

- [`dlmp.db.query`](../../resources/.types/dlmp.lua#DlmpDb.query) passes the rows to its callback;
  [`exec`](../../resources/.types/dlmp.lua#DlmpDb.exec) and
  [`transaction`](../../resources/.types/dlmp.lua#DlmpDb.transaction) modify rows. Pass values as `?` parameters;
  never concatenate them into the SQL.
- No Lua code runs between the statements of a single call, so put any condition that must hold at write time into the
  SQL (`WHERE money >= ?`) rather than checking it in Lua first.
- `account_id` is an export: a resource that lists `accounts` in its dependencies calls it as
  `dlmp.import("accounts").account_id(player:id())`.

The request queue, limits and storage lifecycle are described in [Resources](../scripting/resources.md#storage).
