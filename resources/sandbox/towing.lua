-- Trailers and winches.

local own = require("own_vehicles")
local current_vehicle = own.current_vehicle
local report = require("util").report

-- Trailers: /trailer spawns one beside the player (a semi trailer by default); back a semi truck onto it
-- (or lower a tow truck's boom onto a car) to hitch it, or /hitch it to the vehicle the player sits in.
dlmp.add_command_handler("trailer", function(player, model)
    local m = tonumber(model) or 435
    local x, y, z = player:position()
    if not x then
        return true
    end
    own.destroy("trailer", player)
    local trailer, err = dlmp.create_vehicle({ model = m, x = x - 6.0, y = y, z = z + 0.5 })
    if trailer then
        own.keep("trailer", player, trailer)
        player:send_message(string.format("trailer %d (model %d) spawned", trailer:id(), m))
    else
        player:send_message("trailer: " .. tostring(err))
    end
    return true
end)

dlmp.add_command_handler("hitch", function(player)
    local trailer = own.get("trailer", player)
    if not trailer then
        player:send_message("no trailer: spawn one with /trailer [model]")
        return true
    end
    local vehicle = current_vehicle(player)
    if vehicle then
        report(player, dlmp.attach_trailer(trailer, vehicle))
    end
    return true
end)

dlmp.add_command_handler("unhitch", function(player)
    local vehicle = current_vehicle(player)
    local trailer = vehicle and vehicle:trailer()
    if vehicle and not trailer then
        player:send_message("your vehicle tows nothing")
    elseif trailer then
        report(player, dlmp.detach_trailer(trailer))
    end
    return true
end)

dlmp.add_event_handler("trailer_attach", dlmp.root, function(trailer, tractor, player)
    player:send_message(string.format("vehicle %d hitched to your vehicle %d", trailer:id(), tractor:id()))
end)

dlmp.add_event_handler("trailer_detach", dlmp.root, function(trailer, tractor, player)
    player:send_message(string.format("vehicle %d came off your vehicle %d", trailer:id(), tractor:id()))
end)

-- Winches: /winch gives the helicopter the player sits in or drives remotely a magnet ("small" = the small magnet, "off"
-- takes it off); lower the rope onto a car to pick it up, let it go with the drop key.
dlmp.add_command_handler("winch", function(player, kind)
    local vehicle = player:vehicle() or player:remote_vehicle()
    if not vehicle then
        player:send_message("not in a vehicle")
        return true
    end
    local winches = { magnet = "magnet", small = "small_magnet", off = false }
    local winch = winches[kind or "magnet"]
    if winch == nil then
        player:send_message("usage: /winch [magnet|small|off]")
        return true
    end
    report(player, dlmp.set_vehicle_winch(vehicle, winch or nil))
    return true
end)

dlmp.add_event_handler("winch_attach", dlmp.root, function(vehicle, heli, player)
    player:send_message(string.format("vehicle %d picked up by your vehicle %d", vehicle:id(), heli:id()))
end)

dlmp.add_event_handler("winch_detach", dlmp.root, function(vehicle, heli, player)
    player:send_message(string.format("vehicle %d let go by your vehicle %d", vehicle:id(), heli:id()))
end)
