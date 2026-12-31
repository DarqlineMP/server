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

-- The game's mod shops and Pay'n'Sprays, shut by default: /modshops and /resprays open them at the game's prices times
-- a factor, or shut them; /refuse <event> makes this resource refuse a shop event or an entrance, or let it through again.
local shop_switches = {
    modshops = { set = dlmp.set_mod_shops_open, open = dlmp.mod_shops_open },
    resprays = { set = dlmp.set_resprays_open, open = dlmp.resprays_open },
}
for name, switch in pairs(shop_switches) do
    dlmp.add_command_handler(name, function(player, factor)
        if factor and factor ~= "off" and not tonumber(factor) then
            player:send_message(string.format("usage: /%s [<price factor> | off]", name))
            return true
        end
        local open = factor ~= "off" and (factor ~= nil or not switch.open())
        local ok, err = switch.set(open, tonumber(factor))
        report(player, ok, err)
        if ok then
            player:send_message(string.format("%s %s", name, open and "open" or "shut"))
        end
        return true
    end)
end

local refused = { player_use_entrance = false }
for _, event in ipairs({ "mod_shop_enter", "vehicle_mod", "vehicle_paintjob", "vehicle_respray" }) do
    refused[event] = false
    dlmp.add_event_handler(event, dlmp.root, function(vehicle, player, ...)
        print(
            string.format("%s: vehicle %d, player %d, %s", event, vehicle:id(), player:id(), table.concat({ ... }, " "))
        )
        return not refused[event]
    end)
end

dlmp.add_command_handler("refuse", function(player, event)
    if refused[event] == nil then
        player:send_message(
            "usage: /refuse mod_shop_enter | vehicle_mod | vehicle_paintjob | vehicle_respray | player_use_entrance"
        )
        return true
    end
    refused[event] = not refused[event]
    player:send_message(string.format("%s: %s", event, refused[event] and "refused" or "allowed"))
    return true
end)

dlmp.add_event_handler("player_use_entrance", dlmp.root, function(player, entrance, leaving)
    print(
        string.format(
            "player_use_entrance: player %d, entrance %d %s, %s",
            player:id(),
            entrance.id,
            entrance.name,
            leaving and "out" or "in"
        )
    )
    return not refused.player_use_entrance
end)

-- The game's interior entrances, shut by default: /entrances opens or shuts them all; /entrance <id> goes to the street
-- side of one, "in" to where it leads.
dlmp.add_command_handler("entrances", function(player)
    local open = not dlmp.entrances()[1].open
    local ok, err = dlmp.set_entrances_open(open)
    report(player, ok, err)
    if ok then
        player:send_message("entrances " .. (open and "open" or "shut"))
    end
    return true
end)

dlmp.add_command_handler("entrance", function(player, id, side)
    local entrance = dlmp.entrances()[tonumber(id)]
    if not entrance then
        player:send_message("usage: /entrance <id> [in]")
        return true
    end
    local ok, err = player:teleport(side == "in" and entrance.inside or entrance.outside)
    report(player, ok, err)
    if ok then
        player:send_message(string.format("entrance %d %s", entrance.id, entrance.name))
    end
    return true
end)
