-- /zone puts a gang zone 200 wide around the caller for everyone; /zone color | flash | stop | hide | show change the
-- caller's newest one (hide and show only for the caller), /zone off takes all of the caller's back.
local player_zones = {}
local function clear_zones(id)
    for _, zone in ipairs(player_zones[id] or {}) do
        dlmp.destroy_gang_zone(zone)
    end
    player_zones[id] = nil
end
dlmp.add_command_handler("zone", function(player, arg)
    local id = player:id()
    if arg == "off" then
        clear_zones(id)
        return true
    end
    if not arg or arg == "" then
        local x, y = player:position()
        local zone, err = dlmp.create_gang_zone({
            min_x = x - 100,
            min_y = y - 100,
            max_x = x + 100,
            max_y = y + 100,
            color = 0xFF40A0,
            virtual_world = player:virtual_world(),
            interior = player:interior(),
        })
        if not zone then
            player:send_message("zone failed: " .. tostring(err))
            return true
        end
        player_zones[id] = player_zones[id] or {}
        table.insert(player_zones[id], zone)
        return true
    end
    local zones = player_zones[id]
    local zone = zones and zones[#zones]
    if not zone then
        player:send_message("no zone: /zone makes one")
    elseif arg == "color" then
        zone:set_color(math.random(0, 0xFFFFFF))
    elseif arg == "flash" then
        zone:flash(0x40FF80)
    elseif arg == "stop" then
        zone:stop_flash()
    elseif arg == "hide" then
        zone:hide(player)
    elseif arg == "show" then
        zone:show(player)
    else
        player:send_message("usage: /zone [color|flash|stop|hide|show|off]")
    end
    return true
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    clear_zones(player:id())
end)
