-- Password login by hand: a nick that starts with `Pass` gets the sign-in page of ui/secure-login.html, and what the
-- player types there reaches this module over the secure control channel, never over the game's UDP. The first login
-- of a name registers it, so a login tells whether a name is taken, as any sign-up does. A signed-in player can add an
-- authenticator app with /totp, which also gives recovery codes. Accounts live while the server runs; a real auth
-- resource keeps them in dlmp.db.

local M = {}

local RECOVERY_CODES = 5
-- Wrong passwords, codes and recovery codes within LOCK_MS of the first one: a name takes MAX_FAILURES from one
-- address and an address MAX_ADDRESS_FAILURES over all names, then none until that time is over, from any connection
-- of that address. The channel's own limits count per connection, and a guesser reconnects. Counting per address keeps
-- a stranger from locking the owner out of an account; names that do not exist count the same, so a refusal does not
-- tell which names do.
local MAX_FAILURES = 5
local MAX_ADDRESS_FAILURES = 20
local LOCK_MS = 60000

-- name -> { hash, totp = sealed secret | nil, totp_step = last accepted step, recovery = { sealed codes } }
local accounts = {}
-- pending id -> { view, name = the account whose password was right, waiting for its code }
local logins = {}
-- player id -> { name = its account, view = the /totp page, secret = the one being enrolled }
local players = {}
-- "name@address" and "address" -> { n = the wrong attempts within the current LOCK_MS }
local failures = {}

-- The counters of attempts at `name` from the address of `pending`.
local function counters(name, pending)
    local address = pending:ip()
    return { name .. "@" .. address, address }
end

local function attempts(key)
    return failures[key] and failures[key].n or 0
end

local function locked(keys)
    return attempts(keys[1]) >= MAX_FAILURES or attempts(keys[2]) >= MAX_ADDRESS_FAILURES
end

-- Counts one attempt and returns the counters it went to; a counter goes LOCK_MS after its first attempt.
local function count(keys)
    local counted = {}
    for i, key in ipairs(keys) do
        local counter = failures[key]
        if not counter then
            counter = { n = 0 }
            failures[key] = counter
            dlmp.set_timer(LOCK_MS, 1, function()
                failures[key] = nil
            end)
        end
        counter.n = counter.n + 1
        counted[i] = counter
    end
    return counted
end

-- Takes back an attempt from the counters `count` returned: a counter that already went changes nothing.
local function uncount(counted)
    for _, counter in ipairs(counted) do
        counter.n = counter.n - 1
    end
end

local function refuse_locked(request)
    return request:reply(false, { "locked", "Too many wrong attempts. Try again in a minute." })
end

-- Whether `login` is still the sign-in of the connection `pending`. The password worker answers later: by then the
-- connection may have left, and another one may hold its id.
local function current(pending, login)
    return login ~= nil and logins[pending:id()] == login
end

local function finish(pending, name)
    local login = logins[pending:id()]
    logins[pending:id()] = nil
    if login and login.view then
        login.view:close()
    end
    players[pending:id()] = { name = name }
    print(("sandbox passlogin: %s signed in as %s"):format(pending:name(), name))
    pending:accept()
end

-- Takes `pending` to the sign-in page; false when it could not be opened, so the nick decides.
function M.start(pending)
    local view, err = pending:open_view({ entry = "ui/secure-login.html", input = "full" })
    if not view then
        print(("sandbox passlogin: %s gets no sign-in view: %s"):format(pending:name(), err))
        return false
    end
    logins[pending:id()] = { view = view }
    return true
end

function M.forget(id)
    logins[id] = nil
    players[id] = nil
end

local before_login = {}
local after_login = {}

-- login(name, password): registers the name on its first login, else checks the password; an account with an
-- authenticator app then needs `totp`.
function before_login.login(request, pending, fields)
    local name, password = fields[1], fields[2]
    if not name or not name:find("^[%w_]+$") or #name > 24 or not password or #password < 8 then
        return request:reply(
            false,
            { "invalid", "A name of letters and digits and a password of 8 characters or more." }
        )
    end
    local keys = counters(name, pending)
    if locked(keys) then
        return refuse_locked(request)
    end
    local login = logins[pending:id()]
    local account = accounts[name]
    if not account then
        local queued = dlmp.hash_password(password, function(hash)
            if not current(pending, login) then
                return
            end
            if not hash or accounts[name] then
                return request:reply(false, { "failed", "Try again." })
            end
            accounts[name] = { hash = hash, recovery = {} }
            if request:reply(true, { "registered" }) then
                finish(pending, name)
            end
        end)
        return queued or request:reply(false, { "busy", "The server is busy, try again." })
    end
    -- Counted before the answer: requests in flight together cannot pass the limit. A right password takes it back.
    local counted = count(keys)
    local queued = dlmp.verify_password(password, account.hash, function(matches)
        if matches then
            uncount(counted)
        end
        if not current(pending, login) then
            return
        end
        if not matches then
            return request:reply(false, { "denied", "Wrong name or password." })
        end
        if account.totp then
            login.name = name
            return request:reply(true, { "totp" })
        end
        if request:reply(true, { "signed_in" }) then
            finish(pending, name)
        end
    end)
    if not queued then
        uncount(counted)
        return request:reply(false, { "busy", "The server is busy, try again." })
    end
    return queued
end

-- totp(code): the second step of a login whose password was right.
function before_login.totp(request, pending, fields)
    local login = logins[pending:id()]
    local account = login and login.name and accounts[login.name]
    if not account or not account.totp then
        return request:reply(false, { "invalid", "Sign in with the password first." })
    end
    local keys = counters(login.name, pending)
    if locked(keys) then
        return refuse_locked(request)
    end
    local step = dlmp.totp_verify(dlmp.unseal(account.totp) or "", fields[1] or "", account.totp_step)
    if not step then
        count(keys)
        return request:reply(false, { "denied", "Wrong code." })
    end
    account.totp_step = step -- the same code is never taken twice
    if request:reply(true, { "signed_in" }) then
        finish(pending, login.name)
    end
end

-- recover(name, recovery code, new password): one recovery code sets a new password and removes the authenticator
-- app. The code is spent whether or not the rest succeeds.
function before_login.recover(request, pending, fields)
    local name, code, password = fields[1], fields[2], fields[3]
    if not name or not name:find("^[%w_]+$") or #name > 24 then
        return request:reply(false, { "denied", "Wrong name or recovery code, or a password under 8 characters." })
    end
    local keys = counters(name, pending)
    if locked(keys) then
        return refuse_locked(request)
    end
    local login = logins[pending:id()]
    local account = accounts[name]
    local found
    for i, sealed in ipairs(account and account.recovery or {}) do
        if dlmp.unseal(sealed) == code then
            found = i
        end
    end
    if not found or not password or #password < 8 then
        if not found then
            count(keys)
        end
        return request:reply(false, { "denied", "Wrong name or recovery code, or a password under 8 characters." })
    end
    local queued = dlmp.hash_password(password, function(hash)
        if not hash then
            return request:reply(false, { "failed", "Try again." })
        end
        -- The code is spent, so the password changes even if the connection left meanwhile.
        account.hash, account.totp, account.totp_step = hash, nil, nil
        if current(pending, login) and request:reply(true, { "signed_in" }) then
            finish(pending, name)
        end
    end)
    if not queued then
        -- Nothing started: the code stays good for the next try.
        return request:reply(false, { "busy", "The server is busy, try again." })
    end
    -- Spent once the new password is on its way, in the same handler: a second request with the code finds it gone.
    table.remove(account.recovery, found)
    return queued
end

local function refuse_enrolled(request)
    return request:reply(false, { "enrolled", "This account already has an authenticator app." })
end

-- totp_enroll(): a new secret for the player's authenticator app; it counts only after `totp_confirm`. An account
-- that has an app keeps it: only a recovery code removes one, so a session left open cannot replace it.
function after_login.totp_enroll(request, player)
    local state = players[player:id()]
    local account = state and accounts[state.name]
    if account and account.totp then
        return refuse_enrolled(request)
    end
    local secret = dlmp.totp_secret()
    if not account or not secret then
        return request:reply(false, { "failed", "The server gave no key." })
    end
    state.secret = secret
    request:reply(true, { secret, "DarqlineMP sandbox", state.name })
end

-- totp_confirm(code): the first code of the app turns it on and gives the recovery codes, each good once.
function after_login.totp_confirm(request, player, fields)
    local state = players[player:id()]
    local account = state and accounts[state.name]
    -- Checked here too: another session of the account may have turned an app on since this one got its key.
    if account and account.totp then
        state.secret = nil
        return refuse_enrolled(request)
    end
    local step = state and state.secret and dlmp.totp_verify(state.secret, fields[1] or "")
    if not account or not step then
        return request:reply(false, { "denied", "Wrong code." })
    end
    local codes, sealed = {}, {}
    for i = 1, RECOVERY_CODES do
        codes[i] = dlmp.random_token(8)
        sealed[i] = dlmp.seal(codes[i])
    end
    account.totp, account.totp_step, account.recovery = dlmp.seal(state.secret), step, sealed
    state.secret = nil
    request:reply(true, codes)
end

dlmp.add_event_handler("auth_request", dlmp.root, function(request)
    local pending, player = request:pending(), request:player()
    local handler = pending and before_login[request:action()] or player and after_login[request:action()]
    if not handler then
        return request:reply(false, { "invalid", "Not now." })
    end
    handler(request, pending or player, request:fields())
end)

-- /totp opens the page that adds an authenticator app to the account the player signed in to.
dlmp.add_command_handler("totp", function(player)
    local state = players[player:id()]
    if not state then
        dlmp.send_message(player, "Sign in with a password first: join with a nick that starts with Pass.")
        return true
    end
    if state.view then
        state.view:close()
    end
    state.view = dlmp.open_view(player, { entry = "ui/secure-totp.html", input = "full", actions = { close = {} } }, {
        on_action = function(view)
            view:close()
            state.view = nil
        end,
        on_close = function()
            state.view = nil
        end,
    })
    return true
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    M.forget(player:id())
end)

return M
