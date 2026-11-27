-- Small helpers the demo's topics share.
local M = {}

-- Replies to a player and reports a failed facade action's error text.
function M.report(player, ok, err)
    if not ok then
        player:send_message("error: " .. tostring(err))
    end
end

return M
