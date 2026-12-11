-- /wmarker places a cylinder, an arrow, a ring facing you and a corona 12 ahead of your camera, in a row across it 4
-- apart, seen by everyone in your world; /wmarker me shows them to you only; /wmarker here puts a cylinder where you
-- stand; /wmarker off takes them away. Crossing one reports.
local placed = {}

local function clear()
    for _, marker in ipairs(placed) do
        dlmp.destroy_world_marker(marker)
    end
    placed = {}
end

dlmp.add_command_handler("wmarker", function(player, arg)
    if arg == "off" then
        clear()
        return true
    end
    local x, y, z = player:position()
    if arg == "here" then
        local marker, err = dlmp.create_world_marker({
            x = x,
            y = y,
            z = z - 1,
            size = 2,
            virtual_world = player:virtual_world(),
            interior = player:interior(),
        })
        if marker then
            placed[#placed + 1] = marker
        else
            player:send_message("world marker failed: " .. tostring(err))
        end
        return true
    end
    local fx, fy = player:camera_front()
    local len = math.sqrt(fx * fx + fy * fy)
    if len < 0.1 then
        fx, fy, len = 1, 0, 1
    end
    fx, fy = fx / len, fy / len
    local only = arg == "me" and player or nil
    local function at(across, up)
        return x + fx * 12 - fy * across, y + fy * 12 + fx * across, z + up
    end
    local specs = {}
    for i, look in ipairs({
        { kind = "cylinder", up = -1, size = 1.5, color = 0xFFC000 },
        { kind = "arrow", up = 1, size = 1.5, color = 0x40A0FF },
        { kind = "ring", up = 1, size = 2, color = 0x00FF60 },
        { kind = "corona", up = 1, size = 1.5, color = 0xFF3030 },
    }) do
        local mx, my, mz = at((i - 2.5) * 4, look.up)
        specs[i] = {
            kind = look.kind,
            x = mx,
            y = my,
            z = mz,
            size = look.size,
            color = look.color,
            target_x = x,
            target_y = y,
            target_z = mz,
        }
    end
    for _, spec in ipairs(specs) do
        spec.player = only
        spec.virtual_world = player:virtual_world()
        spec.interior = player:interior()
        local marker, err = dlmp.create_world_marker(spec)
        if not marker then
            player:send_message("world marker failed: " .. tostring(err))
            return true
        end
        placed[#placed + 1] = marker
    end
    return true
end)

dlmp.add_event_handler("world_marker_enter", dlmp.resource_root, function(player, marker)
    player:send_message(marker:kind() .. " " .. marker:id() .. " entered")
end)
dlmp.add_event_handler("world_marker_leave", dlmp.resource_root, function(player, marker)
    player:send_message(marker:kind() .. " " .. marker:id() .. " left")
end)
