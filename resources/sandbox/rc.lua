local own = require("own_vehicles")
local report = require("util").report

-- RC: /rc [model] spawns an RC beside the player (an RC Bandit by default: 441, 464, 465, 501, 564, 594) and hands it
-- over with its engine running (nobody sits in an RC to start it with K); F gives it back, and F beside it on foot takes
-- it again. /rcdet toggles its detonation (off: the RC Tiger's minigun fires instead).
dlmp.add_command_handler("rc", function(player, model)
    local m = tonumber(model) or 441
    local x, y, z = player:position()
    if not x then
        return true
    end
    own.destroy("rc", player)
    local rc, err = dlmp.create_vehicle({ model = m, x = x + 3.0, y = y, z = z + 0.5 })
    if not rc then
        player:send_message("rc: " .. tostring(err))
        return true
    end
    own.keep("rc", player, rc)
    dlmp.set_vehicle_engine(rc, true)
    report(player, dlmp.set_remote_vehicle(player, rc))
    return true
end)

dlmp.add_command_handler("rcdet", function(player)
    local rc = player:remote_vehicle()
    if not rc then
        player:send_message("you drive no RC: /rc [model]")
        return true
    end
    local on = not rc:rc_detonation()
    report(player, dlmp.set_vehicle_rc_detonation(rc, on))
    player:send_message("RC detonation " .. (on and "on" or "off"))
    return true
end)

dlmp.add_event_handler("player_remote_exit", dlmp.root, function(player, rc, reason)
    player:send_message(string.format("RC %d let go (%s)", rc:id(), reason))
end)
