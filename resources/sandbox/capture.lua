-- /capture puts a capture point around the caller, replacing the last one: a colshape shown as a gang zone. Whoever stands
-- in it alone for CAPTURE_SECONDS takes it; everyone hears who comes and goes. /capture off takes it away.
local CAPTURE_SECONDS = 5
local CAPTURE_RADIUS = 15
local capture_point = nil
local function clear_capture()
    if capture_point then
        capture_point.timer:cancel()
        dlmp.destroy_colshape(capture_point.shape)
        dlmp.destroy_gang_zone(capture_point.zone)
        capture_point = nil
    end
end
local function announce_capture(text)
    for _, player in ipairs(dlmp.players()) do
        player:send_message(text)
    end
end
dlmp.add_command_handler("capture", function(player, arg)
    clear_capture()
    if arg == "off" then
        return true
    end
    local x, y, z = player:position()
    local world, interior = player:virtual_world(), player:interior()
    local shape, err = dlmp.create_colshape({
        kind = "cylinder",
        x = x,
        y = y,
        z = z - 5,
        radius = CAPTURE_RADIUS,
        height = 20,
        virtual_world = world,
        interior = interior,
    })
    if not shape then
        player:send_message("capture failed: " .. tostring(err))
        return true
    end
    local zone, zone_err = dlmp.create_gang_zone({
        min_x = x - CAPTURE_RADIUS,
        min_y = y - CAPTURE_RADIUS,
        max_x = x + CAPTURE_RADIUS,
        max_y = y + CAPTURE_RADIUS,
        color = 0xFFC040,
        virtual_world = world,
        interior = interior,
    })
    if not zone then
        dlmp.destroy_colshape(shape)
        player:send_message("capture failed: " .. tostring(zone_err))
        return true
    end
    local point = { shape = shape, zone = zone, holder = nil, held = 0 }
    point.timer = dlmp.set_timer(1000, 0, function()
        local inside = shape:players() or {}
        local alone = #inside == 1 and inside[1] or nil
        if alone == nil or alone ~= point.holder then
            point.holder, point.held = alone, 0
        elseif point.held < CAPTURE_SECONDS then
            point.held = point.held + 1
            if point.held == CAPTURE_SECONDS then
                zone:set_color(0x40FF80)
                announce_capture(alone:name() .. " captured the point")
            end
        end
    end)
    capture_point = point
    return true
end)
dlmp.add_event_handler("colshape_enter", dlmp.resource_root, function(shape, player, vehicle)
    if not capture_point or shape ~= capture_point.shape then
        return
    end
    announce_capture((player and player:name() or "vehicle " .. vehicle:id()) .. " entered the capture point")
end)
dlmp.add_event_handler("colshape_leave", dlmp.resource_root, function(shape, player, vehicle)
    if not capture_point or shape ~= capture_point.shape then
        return
    end
    announce_capture((player and player:name() or "vehicle " .. vehicle:id()) .. " left the capture point")
end)
