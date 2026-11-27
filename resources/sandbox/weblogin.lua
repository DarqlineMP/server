-- Web login by hand: with the auth site `example` of server/examples/web-auth-provider in server.toml
-- (`[[auth.providers]] id = "example"`), every connection gets the login page instead of a decision by nick. The page
-- posts the name and password with a one-time ticket to that site, the site answers a signed token, the core checks it
-- and tells this resource who signed in. The same (provider, subject) is the same sandbox account while the server runs;
-- a real auth resource keeps the mapping in dlmp.db.

local PROVIDER = "example"
local M = {}

local accounts = {} -- "provider subject" -> account number
local next_account = 1

local function account_of(provider, subject)
    local key = provider .. " " .. subject
    local returning = accounts[key] ~= nil
    if not returning then
        accounts[key] = next_account
        next_account = next_account + 1
    end
    return accounts[key], returning
end

-- Takes `pending` to the login page; false when the server has no `example` auth site, so the nick decides.
function M.start(pending)
    local name = pending:name()
    local view
    -- A ticket for the page; each answer of the site spends it, so a refusal brings a fresh one.
    local function ticket()
        return pending:web_auth(PROVIDER, function(provider, subject)
            if not provider then
                local grant = ticket()
                if grant then
                    view:send("login", {
                        ticket = grant.ticket,
                        site = grant.origin,
                        message = "Sign-in refused (" .. subject .. "), try again.",
                    })
                end
                return
            end
            local account, returning = account_of(provider, subject)
            print(
                ("sandbox weblogin: %s is %s, account %d (%s)"):format(
                    name,
                    subject,
                    account,
                    returning and "returning" or "new"
                )
            )
            view:close()
            pending:accept()
        end)
    end
    local grant = ticket()
    if not grant then
        return false
    end
    local opened, err = pending:open_view({ entry = "ui/login.html", input = "full" })
    if not opened then
        print(("sandbox weblogin: %s gets no login view: %s"):format(name, err))
        return false
    end
    view = opened
    view:send("login", { ticket = grant.ticket, site = grant.origin, message = "" })
    return true
end

return M
