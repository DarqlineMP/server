-- Small helpers the sandbox's modules share.
local M = {}

-- Boolean -> 0/1 for compact status strings.
function M.b2i(v)
    return v and 1 or 0
end

-- The player a command argument names by id or name, or `default` without an argument; nil after telling the caller
-- why.
function M.find_player(player, text, default)
    if not text then
        return default
    end
    local target, err = dlmp.find_player(text)
    if not target then
        player:send_message(err)
    end
    return target
end

-- The weapon a command argument names by type or name; nil after telling the caller why.
function M.find_weapon(player, text)
    local weapon, err = dlmp.find_weapon(text)
    if not weapon then
        player:send_message(err)
    end
    return weapon
end

-- Replies to a player and reports a failed facade action's error text.
function M.report(player, ok, err)
    if not ok then
        player:send_message("error: " .. tostring(err))
    end
end

return M
