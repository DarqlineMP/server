-- /sea <level> sets the sea of the caller's world, /sea reset gives that world the level set before, or the game's own.
local report = require("util").report

local levels = {}

local function scope_key(player)
    return player:virtual_world() .. ":" .. player:interior()
end

dlmp.add_command_handler("sea", function(player, value)
    local key = scope_key(player)
    if value == "reset" then
        local level = levels[key]
        if level then
            report(player, dlmp.reset_sea_level(level))
            levels[key] = nil
        end
        return true
    end
    local height = tonumber(value)
    if not height then
        player:send_message("usage: /sea <level -100..900> | /sea reset")
        return true
    end
    local level, err = dlmp.set_sea_level({
        level = height,
        virtual_world = player:virtual_world(),
        interior = player:interior(),
    })
    if not level then
        player:send_message("sea failed: " .. tostring(err))
        return true
    end
    if levels[key] then
        dlmp.reset_sea_level(levels[key])
    end
    levels[key] = level
    return true
end)
