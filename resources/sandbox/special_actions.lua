-- Special actions of the caller.

local find_player = require("util").find_player

-- /jetpack, /handsup, /phone, /dance [1..4], /carry, /beer, /smoke, /wine, /sprunk, /cuff and /urinate toggle the
-- caller's special action; the enter key drops a jetpack too. /cuff <player> toggles another player's cuffs.
local function toggle_special_action(player, action)
    local next_action = player:special_action() == action and "none" or action
    local ok, err = player:set_special_action(next_action)
    if not ok then
        player:send_message(action .. ": " .. tostring(err))
    end
    return true
end

dlmp.add_command_handler("jetpack", function(player)
    return toggle_special_action(player, "jetpack")
end)

dlmp.add_command_handler("handsup", function(player)
    return toggle_special_action(player, "hands_up")
end)

dlmp.add_command_handler("phone", function(player)
    return toggle_special_action(player, "phone")
end)

local DANCES = { ["1"] = "dance1", ["2"] = "dance2", ["3"] = "dance3", ["4"] = "dance4" }

dlmp.add_command_handler("dance", function(player, style)
    local action = DANCES[style or "1"]
    if not action then
        player:send_message("usage: /dance [1..4]")
        return true
    end
    return toggle_special_action(player, action)
end)

dlmp.add_command_handler("carry", function(player)
    return toggle_special_action(player, "carry")
end)

for _, action in ipairs({ "beer", "smoke", "wine", "sprunk", "urinate" }) do
    dlmp.add_command_handler(action, function(player)
        return toggle_special_action(player, action)
    end)
end

dlmp.add_command_handler("cuff", function(player, who)
    local target = find_player(player, who, player)
    if not target then
        return true
    end
    return toggle_special_action(target, "cuffed")
end)
