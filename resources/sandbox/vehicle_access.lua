-- Who gets into a vehicle: a lock for one player, an objective marker for one player, a reservation.

local own_vehicle = require("own_vehicles").own_vehicle
local find_player = require("util").find_player
local report = require("util").report

-- The player a command argument names, or a message why there is none.
local function target_player(player, who, usage)
    if not who then
        player:send_message(usage)
        return nil
    end
    return find_player(player, who)
end

-- /lockfor <player>: locks your vehicle for that player alone, or gives it the vehicle's own lock again.
dlmp.add_command_handler("lockfor", function(player, who)
    local target = target_player(player, who, "usage: /lockfor <player>")
    local vehicle = target and own_vehicle(player)
    if target and vehicle then
        local locked = not vehicle:is_locked_for(target)
        report(player, dlmp.set_vehicle_locked_for(vehicle, target, locked or nil))
        player:send_message(
            string.format("vehicle %d %s for %s", vehicle:id(), locked and "locked" or "unlocked", target:name())
        )
    end
    return true
end)

-- /objective <player>: shows or hides the objective marker over your vehicle to that player alone.
dlmp.add_command_handler("objective", function(player, who)
    local target = target_player(player, who, "usage: /objective <player>")
    local vehicle = target and own_vehicle(player)
    if target and vehicle then
        report(player, dlmp.set_vehicle_objective(vehicle, target, not vehicle:objective(target)))
    end
    return true
end)

-- /reserve: nobody but you gets into your vehicle (vehicle_start_enter refuses them); again to release it.
local reserved = {}
dlmp.add_command_handler("reserve", function(player)
    local vehicle = own_vehicle(player)
    if vehicle then
        local id = vehicle:id()
        reserved[id] = reserved[id] == nil and player or nil
        player:send_message(string.format("vehicle %d %s", id, reserved[id] and "reserved for you" or "free for all"))
    end
    return true
end)
dlmp.add_event_handler("vehicle_start_enter", dlmp.resource_root, function(vehicle, player)
    local owner = reserved[vehicle:id()]
    if owner and owner ~= player then
        player:send_message("this vehicle is reserved for " .. owner:name())
        return false
    end
end)
