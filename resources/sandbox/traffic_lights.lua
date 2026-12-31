-- /trafficlights <north-south> <east-west> sets the traffic lights of the caller's world (green, yellow, red, off,
-- blinking_yellow); /trafficlights stop keeps what the cycle shows now, /trafficlights run starts it again, /trafficlights reset takes the
-- setting back, and /trafficlights alone tells what they show.
local report = require("util").report

local held = {}

local function set(player, spec)
    spec.virtual_world, spec.interior = player:virtual_world(), player:interior()
    local ok, lights, err = pcall(dlmp.set_traffic_lights, spec)
    if not ok or not lights then
        player:send_message("trafficlights failed: " .. tostring(ok and err or lights))
        return
    end
    held[spec.virtual_world .. ":" .. spec.interior] = lights
end

dlmp.add_command_handler("trafficlights", function(player, north_south, east_west)
    local world = { virtual_world = player:virtual_world(), interior = player:interior() }
    if not north_south then
        local now = dlmp.traffic_lights(world)
        player:send_message(
            ("north-south %s, east-west %s, pedestrians %s, %s"):format(
                now.north_south,
                now.east_west,
                now.pedestrians,
                now.cycle and "cycle runs" or "cycle stopped"
            )
        )
    elseif north_south == "stop" or north_south == "run" then
        set(player, { cycle = north_south == "run" })
    elseif north_south == "reset" then
        local key = world.virtual_world .. ":" .. world.interior
        if held[key] then
            report(player, dlmp.reset_traffic_lights(held[key]))
            held[key] = nil
        end
    elseif not east_west then
        player:send_message("usage: /trafficlights [<north-south> <east-west> | stop | run | reset]")
    else
        set(player, { north_south = north_south, east_west = east_west })
    end
    return true
end)
