-- /worldgravity <value> sets the gravity of the caller's world (0.008 the game's own, -0.1..0.1) for its vehicles,
-- objects and the bodies without their own; /worldgravity reset gives that world the gravity set before, or the game's.
local report = require("util").report

local gravities = {}

local function scope_key(player)
    return player:virtual_world() .. ":" .. player:interior()
end

dlmp.add_command_handler("worldgravity", function(player, value)
    local key = scope_key(player)
    if value == "reset" then
        local gravity = gravities[key]
        if gravity then
            report(player, dlmp.reset_world_gravity(gravity))
            gravities[key] = nil
        end
        return true
    end
    local g = tonumber(value)
    if not g then
        player:send_message("usage: /worldgravity <-0.1..0.1> | /worldgravity reset")
        return true
    end
    local gravity, err = dlmp.set_world_gravity({
        gravity = g,
        virtual_world = player:virtual_world(),
        interior = player:interior(),
    })
    if not gravity then
        player:send_message("worldgravity failed: " .. tostring(err))
        return true
    end
    -- The resource's new gravity for a world replaces its own: the same handle.
    gravities[key] = gravity
    return true
end)
