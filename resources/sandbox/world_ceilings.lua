-- /worldceilings <aircraft> [jetpack] sets how high the aircraft of the caller's world fly (meters in the world) and how
-- high its jetpacks do (meters above the ground); "-" leaves one at the game's own. /worldceilings reset gives that
-- world the ceilings set before, or the game's.
local report = require("util").report

local USAGE = "usage: /worldceilings <0..3000|-> [0..3000|-] | /worldceilings reset"

local held = {}

local function scope_key(player)
    return player:virtual_world() .. ":" .. player:interior()
end

dlmp.add_command_handler("worldceilings", function(player, aircraft, jetpack)
    local key = scope_key(player)
    if aircraft == "reset" then
        if held[key] then
            report(player, dlmp.reset_world_ceilings(held[key]))
            held[key] = nil
        end
        return true
    end
    local spec = { virtual_world = player:virtual_world(), interior = player:interior() }
    for name, word in pairs({ aircraft = aircraft or "", jetpack = jetpack or "-" }) do
        spec[name] = tonumber(word)
        if not spec[name] and word ~= "-" then
            player:send_message(USAGE)
            return true
        end
    end
    local ceilings, err = dlmp.set_world_ceilings(spec)
    if not ceilings then
        player:send_message("worldceilings failed: " .. tostring(err))
        return true
    end
    -- The resource's new ceilings for a world replace its own: the same handle.
    held[key] = ceilings
    return true
end)
