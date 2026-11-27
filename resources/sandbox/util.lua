-- Small helpers the sandbox's modules share.
local M = {}

-- Boolean -> 0/1 for compact status strings.
function M.b2i(v)
    return v and 1 or 0
end

-- Replies to a player and reports a failed facade action's error text.
function M.report(player, ok, err)
    if not ok then
        player:send_message("error: " .. tostring(err))
    end
end

return M
