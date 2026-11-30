-- Device-only accounts: the credential the launcher proves for this server is the account, so a player gets the same
-- account back on every visit from the same launcher, with no password. Make it the server's auth resource with
-- `[auth] resource = "accounts"` in server.toml (and list it in `[resources] startup`). Other resources key their data by
-- `dlmp.import("accounts").account_id(player:id())`; a server with logins of its own replaces this resource.

local NO_CREDENTIAL = "Join through the DarqlineMP launcher to keep a profile here." -- at most 64 bytes
local SIGN_IN_FAILED = "Sign-in failed, try again later."

-- A returning device finds its account by the update; only a new one costs the second statement. Not an upsert: that
-- spends an id on every sign-in. NEW creates nothing when a parallel sign-in of the same device already has, and that
-- sign-in's account is then found by the update again. The SQL is the dialect of the server's storage backend; MySQL
-- and MariaDB return no rows from a change, so there the account is read after it.
local SQL = {
    sqlite = {
        returning = [[
UPDATE accounts SET name = ?, sign_ins = sign_ins + 1, last_seen_at = unixepoch() WHERE credential = ?
RETURNING id, sign_ins
]],
        new = [[
INSERT INTO accounts (credential, name) SELECT ?, ? WHERE NOT EXISTS (SELECT 1 FROM accounts WHERE credential = ?)
RETURNING id, sign_ins
]],
    },
    postgres = {
        returning = [[
UPDATE accounts SET name = $1, sign_ins = sign_ins + 1, last_seen_at = now() WHERE credential = $2
RETURNING id, sign_ins
]],
        new = [[
INSERT INTO accounts (credential, name) SELECT $1, $2 WHERE NOT EXISTS (SELECT 1 FROM accounts WHERE credential = $3)
RETURNING id, sign_ins
]],
    },
    mysql = {
        returning = [[
UPDATE accounts SET name = ?, sign_ins = sign_ins + 1, last_seen_at = CURRENT_TIMESTAMP WHERE credential = ?
]],
        new = [[
INSERT INTO accounts (credential, name) SELECT ?, ? FROM DUAL
WHERE NOT EXISTS (SELECT 1 FROM accounts WHERE credential = ?)
]],
        read = "SELECT id, sign_ins FROM accounts WHERE credential = ?",
    },
}
SQL.mariadb = SQL.mysql
local RETURNING = SQL[dlmp.db.backend].returning
local NEW = SQL[dlmp.db.backend].new
local READ = SQL[dlmp.db.backend].read

local account_of = {} -- player id -> account id, from the accept to the disconnect

-- The account row of `credential` signing in as `name`, created on its first sign-in; nil and why when the storage
-- failed. Runs in a task: every query suspends it until the answer.
local function sign_in(credential, name)
    if READ then
        local changed, err = dlmp.db.exec_await(RETURNING, { name, credential })
        if changed == 0 then
            changed, err = dlmp.db.exec_await(NEW, { credential, name, credential })
            if changed == 0 then
                changed, err = dlmp.db.exec_await(RETURNING, { name, credential })
            end
        end
        if not changed then
            return nil, err
        end
        local rows
        rows, err = dlmp.db.query_await(READ, { credential })
        return rows and rows[1], err or "no account"
    end
    local rows, err = dlmp.db.query_await(RETURNING, { name, credential })
    if rows and #rows == 0 then
        rows, err = dlmp.db.query_await(NEW, { credential, name, credential })
        if rows and #rows == 0 then
            rows, err = dlmp.db.query_await(RETURNING, { name, credential })
        end
    end
    return rows and rows[1], err or "no account"
end

dlmp.add_event_handler("player_auth", dlmp.root, function(pending)
    local credential = pending:credential()
    if not credential then
        pending:reject(NO_CREDENTIAL)
        return
    end
    local name = pending:name()
    -- The task signs this connection in: an error in it turns the connection away, and it is dropped when the
    -- connection leaves or times out first.
    local started, err = dlmp.async(function()
        local account, why = sign_in(credential, name)
        if not account then
            print(("accounts: sign-in of %s failed: %s"):format(name, why))
            pending:reject(SIGN_IN_FAILED)
            return
        end
        if not pending:accept() then
            return -- turned away while the storage answered
        end
        account_of[pending:id()] = account.id
        local kind = account.sign_ins == 1 and "new" or "returning"
        print(("accounts: %s is account %d (%s)"):format(name, account.id, kind))
    end)
    if not started then
        print(("accounts: sign-in of %s not started: %s"):format(name, err))
        pending:reject(SIGN_IN_FAILED)
    end
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    account_of[player:id()] = nil
end)

--- The account id of the connected player `player_id`, or nil before its sign-in finished.
---@param player_id integer
---@return integer?
---@diagnostic disable-next-line: lowercase-global
function account_id(player_id)
    return account_of[player_id]
end
