-- /gamespeed <0.1..3> sets how fast the game runs in the caller's world (1 the game's own speed); /gamespeed reset gives
-- that world the speed set before, or the game's.
local report = require("util").report

local held = {}

local function scope_key(player)
    return player:virtual_world() .. ":" .. player:interior()
end

dlmp.add_command_handler("gamespeed", function(player, value)
    local key = scope_key(player)
    if value == "reset" then
        if held[key] then
            report(player, dlmp.reset_world_game_speed(held[key]))
            held[key] = nil
        end
        return true
    end
    local speed = tonumber(value)
    if not speed then
        player:send_message("usage: /gamespeed <0.1..3> | /gamespeed reset")
        return true
    end
    local game_speed, err = dlmp.set_world_game_speed({
        speed = speed,
        virtual_world = player:virtual_world(),
        interior = player:interior(),
    })
    if not game_speed then
        player:send_message("gamespeed failed: " .. tostring(err))
        return true
    end
    -- The resource's new speed for a world replaces its own: the same handle.
    held[key] = game_speed
    return true
end)
