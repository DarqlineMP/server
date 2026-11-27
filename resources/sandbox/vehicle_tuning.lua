-- Tuning. /mod <part> puts a part on the vehicle you sit in (in place of the part of its kind), /unmod <part>
-- takes it off, /mods lists what it carries and what its model takes; /paintjob [n] paints it (none = plain colors),
-- /plate [text] sets its number plate (none = a random one), /dirt [0..15] its dirt, /nitro [n] shows or sets its nitro
-- charges, /handling [property value|reset] shows or sets its handling.

local current_vehicle = require("own_vehicles").current_vehicle
local report = require("util").report

dlmp.add_command_handler("mod", function(player, part)
    local vehicle = current_vehicle(player)
    if vehicle then
        report(player, dlmp.add_vehicle_component(vehicle, tonumber(part) or 0))
    end
    return true
end)
dlmp.add_command_handler("unmod", function(player, part)
    local vehicle = current_vehicle(player)
    if vehicle then
        report(player, dlmp.remove_vehicle_component(vehicle, tonumber(part) or 0))
    end
    return true
end)
dlmp.add_command_handler("mods", function(player)
    local vehicle = current_vehicle(player)
    if vehicle then
        player:send_message("parts: " .. table.concat(vehicle:components(), " "))
        player:send_message("takes: " .. table.concat(dlmp.vehicle_compatible_components(vehicle:model()), " "))
        player:send_message("paintjobs: " .. dlmp.vehicle_paintjobs(vehicle:model()))
    end
    return true
end)
dlmp.add_command_handler("paintjob", function(player, n)
    local vehicle = current_vehicle(player)
    if vehicle then
        report(player, dlmp.set_vehicle_paintjob(vehicle, tonumber(n)))
    end
    return true
end)
dlmp.add_command_handler("plate", function(player, ...)
    local vehicle = current_vehicle(player)
    if vehicle then
        local text = table.concat({ ... }, " ")
        report(player, dlmp.set_vehicle_plate(vehicle, text ~= "" and text or nil))
    end
    return true
end)
dlmp.add_command_handler("dirt", function(player, level)
    local vehicle = current_vehicle(player)
    if vehicle then
        report(player, dlmp.set_vehicle_dirt(vehicle, tonumber(level)))
    end
    return true
end)

dlmp.add_command_handler("handling", function(player, property, value)
    local vehicle = current_vehicle(player)
    if not vehicle then
        return true
    end
    if not property then
        local h = vehicle:handling()
        player:send_message(
            ("mass %s, max_velocity %s, engine_acceleration %s, traction_multiplier %s, number_of_gears %s"):format(
                h.mass,
                h.max_velocity,
                h.engine_acceleration,
                h.traction_multiplier,
                h.number_of_gears
            )
        )
    elseif value == "reset" then
        report(player, dlmp.set_vehicle_handling(vehicle, property, nil))
    elseif value == "true" or value == "false" then
        report(player, dlmp.set_vehicle_handling(vehicle, property, value == "true"))
    elseif tonumber(value) then
        report(player, dlmp.set_vehicle_handling(vehicle, property, tonumber(value)))
    else
        player:send_message("usage: /handling [property [number | true | false | reset]]")
    end
    return true
end)

dlmp.add_command_handler("nitro", function(player, n)
    local vehicle = current_vehicle(player)
    local charges = tonumber(n)
    if vehicle and charges then
        report(player, dlmp.set_vehicle_nitro_charges(vehicle, charges))
    elseif vehicle then
        player:send_message("nitro charges: " .. vehicle:nitro_charges())
    end
    return true
end)
