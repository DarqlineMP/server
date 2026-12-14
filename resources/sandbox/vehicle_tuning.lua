-- Tuning. /mod <part> puts a part on the vehicle you sit in (in place of the part of its kind), /unmod <part>
-- takes it off, /mods lists what it carries and what its model takes; /paintjob [n] paints it (none = plain colors),
-- /plate [text] sets its number plate (none = a random one), /dirt [0..15] shows or sets its dirt, /nitro [n] shows
-- or sets its nitro charges and shows its mode and whether it burns, /holdnitro switches its nitro between burning while
-- you hold the Nitro key, without end (fitting nitro if it has none), and burning charge by charge, /handling [property
-- value|reset] shows or sets its handling (/handling reset clears everything set on it), /modelhandling [property
-- value|reset] adds to the profile of its model or takes the profile away.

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
        local value = math.tointeger(tonumber(level))
        if level == nil then
            player:send_message("dirt: " .. vehicle:dirt())
        elseif value then
            report(player, dlmp.set_vehicle_dirt(vehicle, value))
        else
            player:send_message("usage: /dirt [0..15]")
        end
    end
    return true
end)

-- A handling value typed in a command: a boolean, a drive type or a number; nil for anything else.
local function handling_value(text)
    if text == "true" or text == "false" then
        return text == "true"
    elseif text == "fwd" or text == "rwd" or text == "awd" then
        return text
    end
    return tonumber(text)
end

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
        player:send_message(
            ("drive_type %s, suspension %s / %s, bias %s, anti-dive %s, rear steer %s, handbrake rear steer %s"):format(
                h.drive_type,
                h.suspension_upper_limit,
                h.suspension_lower_limit,
                h.suspension_front_rear_bias,
                h.suspension_anti_dive_multiplier,
                tostring(h.steer_rear_wheels),
                tostring(h.handbrake_rear_wheel_steer)
            )
        )
    elseif property == "reset" then
        report(player, dlmp.set_vehicle_handling(vehicle, nil))
    elseif value == "reset" then
        report(player, dlmp.set_vehicle_handling(vehicle, property, nil))
    elseif handling_value(value) ~= nil then
        report(player, dlmp.set_vehicle_handling(vehicle, property, handling_value(value)))
    else
        player:send_message("usage: /handling [reset | property [number | true | false | fwd | rwd | awd | reset]]")
    end
    return true
end)

-- The profile this resource gave each model, by model.
local model_profiles = {}

dlmp.add_command_handler("modelhandling", function(player, property, value)
    local vehicle = current_vehicle(player)
    if not vehicle then
        return true
    end
    local model = vehicle:model()
    if property == "reset" then
        model_profiles[model] = nil
        report(player, dlmp.reset_model_handling(model))
    elseif property and handling_value(value) ~= nil then
        local profile = {}
        for k, v in pairs(model_profiles[model] or {}) do
            profile[k] = v
        end
        profile[property] = handling_value(value)
        local ok, err = dlmp.set_model_handling(model, profile)
        if ok then
            model_profiles[model] = profile
        end
        report(player, ok, err)
    else
        player:send_message("usage: /modelhandling [reset | property number | true | false | fwd | rwd | awd]")
    end
    return true
end)

dlmp.add_command_handler("nitro", function(player, n)
    local vehicle = current_vehicle(player)
    local charges = tonumber(n)
    if vehicle and charges then
        report(player, dlmp.set_vehicle_nitro_charges(vehicle, charges))
    elseif vehicle then
        player:send_message(
            "nitro charges: "
                .. vehicle:nitro_charges()
                .. ", mode "
                .. vehicle:nitro_mode()
                .. (vehicle:nitro_burning() and ", burning" or "")
        )
    end
    return true
end)

local NITRO_PART = 1010

local function has_nitro(vehicle)
    local slot = dlmp.vehicle_component_slot(NITRO_PART)
    for _, part in ipairs(vehicle:components() or {}) do
        if dlmp.vehicle_component_slot(part) == slot then
            return true
        end
    end
    return false
end

-- Nitro that burns while the Nitro key is held, without end: the vehicle gets NITRO_PART if it has no nitro yet.
dlmp.add_command_handler("holdnitro", function(player)
    local vehicle = current_vehicle(player)
    if not vehicle then
        return true
    end
    local hold = vehicle:nitro_mode() ~= "hold"
    -- The part goes first: a refused part leaves the mode as it was.
    if hold and not has_nitro(vehicle) then
        local fitted, err = dlmp.add_vehicle_component(vehicle, NITRO_PART)
        if not fitted then
            report(player, fitted, err)
            return true
        end
    end
    local ok, err = dlmp.set_vehicle_nitro_mode(vehicle, hold and "hold" or "charges")
    report(player, ok, err)
    if ok then
        player:send_message(hold and "nitro burns while you hold the Nitro key" or "nitro burns charge by charge")
    end
    return true
end)
