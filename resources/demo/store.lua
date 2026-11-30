-- What outlives a session: best route times, wins and completions, kept in the resource's storage by the account id
-- the `accounts` resource gives a player. A player without an account (a server with no auth resource) keeps nothing.
-- The storage is also the demo's clock: the sandbox has none, so a run is timed by two timestamps of the database.

local M = {}

local accounts = dlmp.import("accounts")

-- The SQL of each storage backend, in its dialect. MySQL and MariaDB share the schema but name the new row of an
-- upsert differently: MySQL by an alias, MariaDB by VALUES(), which MySQL deprecates.
local SQL = {
    sqlite = {
        now = "SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS ms",
        completion = [[
INSERT INTO players (account, name, completions) VALUES (?, ?, 1)
ON CONFLICT (account) DO UPDATE SET name = excluded.name, completions = completions + 1
]],
        best = [[
INSERT INTO route_times (account, route, best_ms) VALUES (?, ?, ?)
ON CONFLICT (account, route) DO UPDATE SET best_ms = min(best_ms, excluded.best_ms)
]],
        win = [[
INSERT INTO players (account, name, wins) VALUES (?, ?, 1)
ON CONFLICT (account) DO UPDATE SET name = excluded.name, wins = wins + 1
]],
        own_bests = "SELECT route, best_ms FROM route_times WHERE account = ?",
        top = [[
SELECT p.name AS name, t.best_ms AS best_ms FROM route_times t JOIN players p ON p.account = t.account
WHERE t.route = ? ORDER BY t.best_ms LIMIT 10
]],
        own_stats = "SELECT wins, completions FROM players WHERE account = ?",
    },
    postgres = {
        now = "SELECT (extract(epoch FROM clock_timestamp()) * 1000)::bigint AS ms",
        completion = [[
INSERT INTO players (account, name, completions) VALUES ($1, $2, 1)
ON CONFLICT (account) DO UPDATE SET name = excluded.name, completions = players.completions + 1
]],
        best = [[
INSERT INTO route_times (account, route, best_ms) VALUES ($1, $2, $3)
ON CONFLICT (account, route) DO UPDATE SET best_ms = least(route_times.best_ms, excluded.best_ms)
]],
        win = [[
INSERT INTO players (account, name, wins) VALUES ($1, $2, 1)
ON CONFLICT (account) DO UPDATE SET name = excluded.name, wins = players.wins + 1
]],
        own_bests = "SELECT route, best_ms FROM route_times WHERE account = $1",
        top = [[
SELECT p.name AS name, t.best_ms AS best_ms FROM route_times t JOIN players p ON p.account = t.account
WHERE t.route = $1 ORDER BY t.best_ms LIMIT 10
]],
        own_stats = "SELECT wins, completions FROM players WHERE account = $1",
    },
    mysql = {
        now = "SELECT CAST(UNIX_TIMESTAMP(SYSDATE(3)) * 1000 AS SIGNED) AS ms",
        completion = [[
INSERT INTO players (account, name, completions) VALUES (?, ?, 1) AS new
ON DUPLICATE KEY UPDATE name = new.name, completions = players.completions + 1
]],
        best = [[
INSERT INTO route_times (account, route, best_ms) VALUES (?, ?, ?) AS new
ON DUPLICATE KEY UPDATE best_ms = LEAST(route_times.best_ms, new.best_ms)
]],
        win = [[
INSERT INTO players (account, name, wins) VALUES (?, ?, 1) AS new
ON DUPLICATE KEY UPDATE name = new.name, wins = players.wins + 1
]],
        own_bests = "SELECT route, best_ms FROM route_times WHERE account = ?",
        top = [[
SELECT p.name AS name, t.best_ms AS best_ms FROM route_times t JOIN players p ON p.account = t.account
WHERE t.route = ? ORDER BY t.best_ms LIMIT 10
]],
        own_stats = "SELECT wins, completions FROM players WHERE account = ?",
    },
}
SQL.mariadb = {
    now = SQL.mysql.now,
    completion = [[
INSERT INTO players (account, name, completions) VALUES (?, ?, 1)
ON DUPLICATE KEY UPDATE name = VALUES(name), completions = completions + 1
]],
    best = [[
INSERT INTO route_times (account, route, best_ms) VALUES (?, ?, ?)
ON DUPLICATE KEY UPDATE best_ms = LEAST(best_ms, VALUES(best_ms))
]],
    win = [[
INSERT INTO players (account, name, wins) VALUES (?, ?, 1)
ON DUPLICATE KEY UPDATE name = VALUES(name), wins = wins + 1
]],
    own_bests = SQL.mysql.own_bests,
    top = SQL.mysql.top,
    own_stats = SQL.mysql.own_stats,
}
local sql = SQL[dlmp.db.backend]
local NOW, COMPLETION, BEST, WIN = sql.now, sql.completion, sql.best, sql.win
local OWN_BESTS, TOP, OWN_STATS = sql.own_bests, sql.top, sql.own_stats

-- player id -> the number of its connection: an answer of the storage is for the player only while it is unchanged
-- (ids are reused).
local visits = {}
local last_visit = 0
-- player id -> route -> best time in ms, as loaded on connect and kept current since.
local bests = {}

--- The account id of the player, or nil for a guest or while `accounts` is not running.
function M.account(player)
    local ok, id = pcall(accounts.account_id, player:id())
    return ok and id or nil
end

--- A function that returns the player while it is still the same connection, and nil afterwards.
function M.same(player)
    local id, visit = player:id(), visits[player:id()]
    return function()
        return visits[id] == visit and dlmp.get_player(id) or nil
    end
end

--- Calls `callback(ms)` with the current time in milliseconds, or `callback(nil)` when the storage did not answer.
function M.now(callback)
    local queued = dlmp.db.query(NOW, {}, function(rows)
        callback(rows and rows[1] and rows[1].ms)
    end)
    if not queued then
        callback(nil)
    end
end

--- The player's best time on the route in ms, or nil.
function M.best(player, route)
    local own = bests[player:id()]
    return own and own[route]
end

--- Whom the player's results are recorded for, as `{ account, name }`: taken when the result is earned, so that it is
--- kept even if the player leaves before the storage answers. Nil for a guest.
function M.identity(player)
    local account = M.account(player)
    return account and { account = account, name = player:name() }
end

--- Records a finished route for the identity: a completion, and `ms` (nil when the run could not be timed) as the best
--- time if it beats the stored one. `player` is the identity's player while still connected, nil afterwards. Returns
--- true for a new personal best the player can be told of.
function M.finish(identity, route, ms, player)
    if not identity then
        return false
    end
    local statements = { { COMPLETION, { identity.account, identity.name } } }
    local improved = false
    if ms then
        statements[2] = { BEST, { identity.account, route, ms } }
        -- Not loaded yet: the statement still keeps the lower time, only the news of it is lost.
        local own = player and bests[player:id()]
        if own and (own[route] == nil or ms < own[route]) then
            own[route] = ms
            improved = true
        end
    end
    dlmp.db.transaction(statements)
    return improved
end

--- Records a win of the identity's account.
function M.win(identity)
    if identity then
        dlmp.db.exec(WIN, { identity.account, identity.name })
    end
end

--- Calls `callback(rows)` with the ten best `{ name, best_ms }` of the route, or `callback(nil)`.
function M.top(route, callback)
    if not dlmp.db.query(TOP, { route }, callback) then
        callback(nil)
    end
end

--- Calls `callback({ wins, completions })` for the player's account; nil for a guest or without an answer.
function M.stats(player, callback)
    local account = M.account(player)
    local queued = account
        and dlmp.db.query(OWN_STATS, { account }, function(rows)
            callback(rows and (rows[1] or { wins = 0, completions = 0 }))
        end)
    if not queued then
        callback(nil)
    end
end

local function load(player)
    local id = player:id()
    bests[id] = nil
    local account = M.account(player)
    if not account then
        return
    end
    local same = M.same(player)
    dlmp.db.query(OWN_BESTS, { account }, function(rows)
        if rows and same() then
            local own = {}
            for _, row in ipairs(rows) do
                own[row.route] = row.best_ms
            end
            bests[id] = own
        end
    end)
end

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    for _, player in ipairs(dlmp.players()) do
        load(player)
    end
end)

dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    last_visit = last_visit + 1
    visits[player:id()] = last_visit
    load(player)
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    visits[player:id()] = nil
    bests[player:id()] = nil
end)

return M
