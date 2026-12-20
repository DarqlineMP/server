local own = require("own_vehicles")
local report = require("util").report

-- Trains: /veh 537 (freight), 538 (passenger) or 449 (tram) spawns one on the nearest track; /train drives the train
-- the player sits in, else the one it spawned: speed <km/h>, turn (face the other way), derail (off its rails or back
-- on), keep (no derailing on curves, or derailing again), at <meters> [track] (put it there at rest), where (its place
-- on its track).
local switches = {
    turn = { read = "train_clockwise", set = dlmp.set_train_direction },
    derail = { read = "is_derailed", set = dlmp.set_train_derailed },
    keep = { read = "is_derailable", set = dlmp.set_train_derailable },
}

dlmp.add_command_handler("train", function(player, action, value, track)
    local train = player:vehicle() or own.get("vehicle", player)
    local number = tonumber(value)
    local switch = switches[action]
    if not train then
        player:send_message("no train: spawn one with /veh 537|538|449")
    elseif action == "speed" and number then
        report(player, dlmp.set_train_speed(train, number))
    elseif action == "at" and number then
        report(player, dlmp.set_train_position(train, number, tonumber(track)))
    elseif action == "where" then
        local meters, err = train:train_position()
        if err then
            report(player, nil, err)
        else
            player:send_message(("train at %s m on track %s"):format(tostring(meters), tostring(train:train_track())))
        end
    elseif switch then
        local on, err = train[switch.read](train)
        if on == nil then
            report(player, nil, err)
        else
            report(player, switch.set(train, not on))
        end
    else
        player:send_message("usage: /train speed <km/h> | turn | derail | keep | at <meters> [track] | where")
    end
    return true
end)
