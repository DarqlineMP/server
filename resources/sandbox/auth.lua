-- Login by hand: with `[auth] resource = "sandbox"` in server.toml this resource decides who gets in, and the nick picks
-- the decision. Without that key the handler never runs. With the auth site `example` in server.toml everyone signs in
-- on the web login page instead (weblogin.lua). A nick that starts with `Pass` signs in with a password over the secure
-- control channel (passlogin.lua).
local passlogin = require("passlogin")
local weblogin = require("weblogin")

local WAIT_MS = 5000

local waits = {} -- pending id -> the timer that accepts it

dlmp.add_event_handler("player_auth", dlmp.root, function(pending)
    local name = pending:name()
    print(
        ("sandbox auth: %s (id %d, %s, credential %s) waits"):format(
            name,
            pending:id(),
            pending:ip(),
            tostring(pending:credential())
        )
    )
    if weblogin.start(pending) then
        return -- the login page decides
    elseif name:find("^Pass") and passlogin.start(pending) then
        return -- the sign-in page decides
    elseif name:find("^Reject") then
        pending:reject("Sandbox rejects this nick.")
    elseif name:find("^Fail") then
        error("sandbox auth fails for " .. name)
    elseif name:find("^Never") then
        return -- no decision: the core times it out
    elseif name:find("^Wait") then
        waits[pending:id()] = dlmp.set_timer(WAIT_MS, 1, function()
            waits[pending:id()] = nil
            local ok, err = pending:accept()
            print(("sandbox auth: %s accepted after %d ms: %s"):format(name, WAIT_MS, tostring(ok or err)))
        end)
    else
        pending:accept()
    end
end)

-- A connection that left before the decision takes its timer with it.
dlmp.add_event_handler("player_auth_disconnect", dlmp.root, function(pending, reason)
    local timer = waits[pending:id()]
    if timer then
        timer:cancel()
        waits[pending:id()] = nil
    end
    passlogin.forget(pending:id())
    print(("sandbox auth: id %d ended undecided: %s"):format(pending:id(), reason))
end)
