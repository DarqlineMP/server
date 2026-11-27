-- Spectating: /spec <id> watches a player, /spec off stops; while watching, the spec_prev and spec_next actions change
-- the target. Streaming in and out is told to the player who sees it.

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    dlmp.register_action("spec_prev", "Spectate: previous player", "PageUp")
    dlmp.register_action("spec_next", "Spectate: next player", "PageDown")
end)

local function spectate(player, target)
    local ok, err = player:spectate(target, { prev = "spec_prev", next = "spec_next" })
    if not ok then
        player:send_message("spec: " .. tostring(err))
    end
    return ok
end

dlmp.add_command_handler("spec", function(player, id)
    if id == "off" then
        player:reset_camera()
        return true
    end
    local n = tonumber(id)
    local target = n and dlmp.get_player(math.floor(n))
    if not target then
        player:send_message("usage: /spec <id> | /spec off")
        return true
    end
    spectate(player, target)
    return true
end)

-- The next player by id who can be watched, going `step` around the list from the current target.
local function next_target(player, step)
    local current = player:spectate_target()
    if not current then
        return nil
    end
    local ids = {}
    for _, p in ipairs(dlmp.players()) do
        if p ~= player then
            ids[#ids + 1] = p:id()
        end
    end
    table.sort(ids)
    for i, id in ipairs(ids) do
        if id == current:id() then
            return dlmp.get_player(ids[(i - 1 + step) % #ids + 1])
        end
    end
    return nil
end

dlmp.add_event_handler("player_action", dlmp.root, function(player, name, pressed)
    if not pressed or (name ~= "spec_prev" and name ~= "spec_next") then
        return
    end
    local target = next_target(player, name == "spec_next" and 1 or -1)
    if target then
        spectate(player, target)
    end
end)

dlmp.add_event_handler("spectate_lost", dlmp.root, function(player, target)
    player:send_message(target and "The player you watched went to another world." or "The player you watched left.")
end)

dlmp.add_event_handler("player_stream_in", dlmp.root, function(player, for_player)
    for_player:send_message(player:name() .. " streamed in.")
end)

dlmp.add_event_handler("player_stream_out", dlmp.root, function(player, for_player)
    for_player:send_message(player:name() .. " streamed out.")
end)
