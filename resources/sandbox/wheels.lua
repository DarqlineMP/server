-- Wheels on the ground: /wheels watches the vehicle you sit in (again: stops) and reports every change of how it stands,
-- to you and to the server log: on the ground, a wheel up (which), in the air, landed (after how long), and no report
-- (nobody drives or syncs it, or its controller changed). The watch stays on the vehicle when you get out.

local current_vehicle = require("own_vehicles").current_vehicle

local POLL_MS = 50
local WHEEL_NAMES = {
    [2] = { "front", "rear" },
    [4] = { "front-left", "rear-left", "front-right", "rear-right" },
}

local watches = {}

-- How the vehicle stands by its wheels: "ground", "lift" (with the wheels up), "air" or "none" (no report).
local function stance(wheels)
    if not wheels then
        return "none"
    end
    local up = {}
    for i, on in ipairs(wheels) do
        if not on then
            up[#up + 1] = WHEEL_NAMES[#wheels][i]
        end
    end
    if #up == 0 then
        return "ground"
    elseif #up == #wheels then
        return "air"
    end
    return "lift", table.concat(up, ", ")
end

local function say(player, vehicle, text)
    player:send_message(text)
    print(("[sandbox] wheels vehicle %d: %s"):format(vehicle:id(), text))
end

local function poll(player, w)
    w.polls = w.polls + 1
    local wheels, err = w.vehicle:wheels_on_ground()
    if err then
        say(player, w.vehicle, "vehicle gone")
        w.timer:cancel()
        watches[player:id()] = nil
        return
    end
    local now, up = stance(wheels)
    local key = now .. (up or "")
    if key == w.last then
        return
    end
    if w.last_stance == "air" and (now == "ground" or now == "lift") then
        say(player, w.vehicle, ("landed after %d ms in the air"):format((w.polls - w.since) * POLL_MS))
    end
    if now == "lift" then
        say(player, w.vehicle, "wheel up: " .. up)
    elseif now == "air" then
        say(player, w.vehicle, "in the air")
    elseif now == "ground" then
        say(player, w.vehicle, "on the ground")
    else
        say(player, w.vehicle, "no report")
    end
    if now ~= w.last_stance then
        w.since = w.polls
    end
    w.last, w.last_stance = key, now
end

dlmp.add_command_handler("wheels", function(player)
    local id = player:id()
    local w = watches[id]
    if w then
        w.timer:cancel()
        watches[id] = nil
        player:send_message("wheels: watch off")
        return true
    end
    local vehicle = current_vehicle(player)
    if vehicle then
        w = { vehicle = vehicle, polls = 0, since = 0 }
        w.timer = dlmp.set_timer(POLL_MS, 0, function()
            poll(player, w)
        end)
        watches[id] = w
        player:send_message("wheels: watching vehicle " .. vehicle:id())
    end
    return true
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    local w = watches[player:id()]
    if w then
        w.timer:cancel()
        watches[player:id()] = nil
    end
end)
