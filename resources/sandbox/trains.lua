local own = require("own_vehicles")
local report = require("util").report

-- Trains: /veh 537 (freight), 538 (passenger) or 449 (tram) spawns one on the nearest track; /train drives the train the
-- player sits in, else the one it spawned: speed <km/h>, turn (face the other way), derail (off its rails or back on).
dlmp.add_command_handler("train", function(player, action, value)
    local train = player:vehicle() or own.get("vehicle", player)
    local kmh = tonumber(value)
    if not train then
        player:send_message("no train: spawn one with /veh 537|538|449")
    elseif action == "speed" and kmh then
        report(player, dlmp.set_train_speed(train, kmh))
    elseif action == "turn" or action == "derail" then
        local read = action == "turn" and train.train_clockwise or train.is_derailed
        local set = action == "turn" and dlmp.set_train_direction or dlmp.set_train_derailed
        local on, err = read(train)
        if on == nil then
            report(player, nil, err)
        else
            report(player, set(train, not on))
        end
    else
        player:send_message("usage: /train speed <km/h> | turn | derail")
    end
    return true
end)
