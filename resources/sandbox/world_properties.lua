-- /worldprops <name> ... turns the named special properties of the caller's world on and the rest off: cars_on_water,
-- flying_cars, high_bunny_hop, high_jump, or all; /worldprops reset gives that world the ones set before, or none.
local report = require("util").report

local NAMES = { "cars_on_water", "flying_cars", "high_bunny_hop", "high_jump" }

local held = {}

local function scope_key(player)
    return player:virtual_world() .. ":" .. player:interior()
end

dlmp.add_command_handler("worldprops", function(player, ...)
    local key = scope_key(player)
    local words = { ... }
    if words[1] == "reset" then
        if held[key] then
            report(player, dlmp.reset_world_properties(held[key]))
            held[key] = nil
        end
        return true
    end
    local asked = {}
    for _, word in ipairs(words) do
        asked[word] = true
    end
    local spec = { virtual_world = player:virtual_world(), interior = player:interior() }
    local on = 0
    for _, name in ipairs(NAMES) do
        if asked.all or asked[name] then
            spec[name] = true
            on = on + 1
        end
    end
    if on == 0 then
        player:send_message("usage: /worldprops <" .. table.concat(NAMES, "|") .. "|all> ... | /worldprops reset")
        return true
    end
    local properties, err = dlmp.set_world_properties(spec)
    if not properties then
        player:send_message("worldprops failed: " .. tostring(err))
        return true
    end
    -- The resource's new set for a world replaces its own: the same handle.
    held[key] = properties
    return true
end)
