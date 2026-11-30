-- /rmb <model> <radius> removes the game's buildings of that model around the caller, /rmb any <radius> every
-- building, both in the caller's world; /rmb off brings back what the caller removed.
local player_removals = {}

local function restore_all(id)
    for _, removal in ipairs(player_removals[id] or {}) do
        dlmp.restore_buildings(removal)
    end
    player_removals[id] = nil
end

dlmp.add_command_handler("rmb", function(player, what, radius)
    local id = player:id()
    if what == "off" then
        restore_all(id)
        return true
    end
    local model = what ~= "any" and tonumber(what) or nil
    local r = tonumber(radius)
    if not r or (what ~= "any" and not model) then
        player:send_message("usage: /rmb <model|any> <radius> | /rmb off")
        return true
    end
    local x, y, z = player:position()
    local removal, err = dlmp.remove_buildings({
        model = model,
        x = x,
        y = y,
        z = z,
        radius = r,
        virtual_world = player:virtual_world(),
        interior = player:interior(),
    })
    if not removal then
        player:send_message("rmb failed: " .. tostring(err))
        return true
    end
    player_removals[id] = player_removals[id] or {}
    table.insert(player_removals[id], removal)
    return true
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    restore_all(player:id())
end)
