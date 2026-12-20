-- The caller's time and weather, the world clock and weather, and the server-wide garage doors.

local report = require("util").report

-- The caller's own time: /time shows it, /time <h> <m> sets it, /time reset returns to the world clock.
dlmp.add_command_handler("time", function(player, hours, minutes)
    local h, m = tonumber(hours), tonumber(minutes)
    if h and m then
        report(player, player:set_time(h, m))
    elseif hours == "reset" then
        report(player, player:reset_time())
    elseif not hours then
        local own_h, own_m = player:time()
        local world_h, world_m = dlmp.clock_time()
        player:send_message(string.format("time %02d:%02d, world clock %02d:%02d", own_h, own_m, world_h, world_m))
    else
        player:send_message("usage: /time [<hours 0..23> <minutes 0..59> | reset]")
    end
    return true
end)

-- The world clock for everyone: /clock freeze <h> <m> | run <h> <m> [ms per game minute] | realtime <UTC offset in minutes>.
dlmp.add_command_handler("clock", function(player, mode, a, b, c)
    local x, y, minute_ms = math.tointeger(tonumber(a)), math.tointeger(tonumber(b)), math.tointeger(tonumber(c))
    if mode == "freeze" and x and y then
        report(player, dlmp.freeze_clock(x, y))
    elseif mode == "run" and x and y then
        report(player, dlmp.run_clock(x, y, minute_ms))
    elseif mode == "realtime" and x then
        report(player, dlmp.realtime_clock(x))
    else
        player:send_message("usage: /clock freeze <h> <m> | run <h> <m> [minute_ms] | realtime <utc_offset_min>")
    end
    return true
end)

-- /weather shows the caller's and the world's, /weather <id> sets the caller's own, /weather reset returns it to the
-- world's, /weather world <id> sets the world's.
dlmp.add_command_handler("weather", function(player, weather, world)
    local w = tonumber(weather)
    if w then
        report(player, player:set_weather(w))
    elseif weather == "reset" then
        report(player, player:reset_weather())
    elseif weather == "world" and tonumber(world) then
        report(player, dlmp.set_world_weather(tonumber(world)))
    elseif not weather then
        player:send_message(string.format("weather %d, world weather %d", player:weather(), dlmp.world_weather()))
    else
        player:send_message("usage: /weather [<0..22> | reset | world <0..22>]")
    end
    return true
end)

-- Server-wide garage doors (id 0..49), shut by default: /garage <id> toggles one door.
dlmp.add_command_handler("garage", function(player, id)
    id = tonumber(id)
    if not id or id < 0 or id % 1 ~= 0 then
        player:send_message("usage: /garage <id 0..49>")
        return true
    end
    local open = dlmp.is_garage_open(id)
    if open == nil then
        player:send_message("garage: no garage " .. id)
        return true
    end
    local ok, err = dlmp.set_garage_open(id, not open)
    report(player, ok, err)
    if ok then
        player:send_message(string.format("garage %d %s", id, open and "shut" or "open"))
    end
    return true
end)
