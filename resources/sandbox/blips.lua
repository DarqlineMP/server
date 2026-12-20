-- /blip [icon] marks where the caller stands for everyone, /blipme marks the caller for the others, /blipcar puts a small
-- grey dot on the caller's vehicle, /blipstyle <size> [pulse 0|1] [short range 0|1] [draw distance] restyles the caller's
-- blips, /blip off takes the caller's back.

local find_player = require("util").find_player

local player_blips = {}
local function clear_blips(id)
    for _, blip in ipairs(player_blips[id] or {}) do
        dlmp.destroy_blip(blip)
    end
    player_blips[id] = nil
end
local function keep_blip(player, blip, err)
    if not blip then
        player:send_message("blip failed: " .. tostring(err))
        return
    end
    local id = player:id()
    player_blips[id] = player_blips[id] or {}
    table.insert(player_blips[id], blip)
end
dlmp.add_command_handler("blip", function(player, arg)
    if arg == "off" then
        clear_blips(player:id())
        return true
    end
    local x, y, z = player:position()
    keep_blip(
        player,
        dlmp.create_blip({
            x = x,
            y = y,
            z = z,
            icon = math.floor(tonumber(arg) or 0),
            color = 0xFF40A0,
            virtual_world = player:virtual_world(),
            interior = player:interior(),
        })
    )
    return true
end)
dlmp.add_command_handler("blipme", function(player)
    keep_blip(player, dlmp.create_blip({ attach_player = player, color = player:color() or 0x40FF80 }))
    return true
end)

dlmp.add_command_handler("blipcar", function(player)
    local vehicle = player:vehicle()
    if not vehicle then
        player:send_message("get in a vehicle first")
        return true
    end
    keep_blip(player, dlmp.create_blip({ attach_vehicle = vehicle, color = 0x909090, size = 0.5 }))
    return true
end)
dlmp.add_command_handler("blipstyle", function(player, size, pulse, short, distance)
    size = tonumber(size)
    if not size then
        player:send_message("usage: /blipstyle <size> [pulse 0|1] [short range 0|1] [draw distance]")
        return true
    end
    for _, blip in ipairs(player_blips[player:id()] or {}) do
        local ok, err = blip:set_size(size)
        if ok then
            ok, err = blip:set_pulse(pulse == "1")
        end
        if ok then
            ok, err = blip:set_short_range(short == "1")
        end
        if ok then
            ok, err = blip:set_draw_distance(tonumber(distance))
        end
        if not ok then
            player:send_message("blipstyle failed: " .. tostring(err))
            return true
        end
    end
    return true
end)

-- /tpwp stands the caller on the ground at its waypoint, /sharewp <player> puts the caller's waypoint on that player's
-- map.
dlmp.add_command_handler("tpwp", function(player)
    local x, y = player:waypoint()
    if not (x and y) then
        player:send_message("no waypoint on your map")
        return true
    end
    local ok, err = player:teleport({ x = x, y = y, ground = true })
    if not ok then
        player:send_message("tpwp failed: " .. tostring(err))
    end
    return true
end)
dlmp.add_command_handler("sharewp", function(player, who)
    local x, y = player:waypoint()
    if not (x and y and who) then
        player:send_message("usage: /sharewp <player>, with a waypoint on your map")
        return true
    end
    local other = find_player(player, who)
    if not other then
        return true
    end
    local ok, err = other:set_waypoint(x, y)
    player:send_message(ok and ("waypoint sent to " .. other:name()) or ("sharewp failed: " .. tostring(err)))
    return true
end)
dlmp.add_event_handler("player_waypoint", dlmp.root, function(player, x, y)
    player:send_message(x and string.format("waypoint %.1f %.1f", x, y) or "waypoint off")
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    clear_blips(player:id())
end)
