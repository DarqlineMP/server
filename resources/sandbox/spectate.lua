-- Spectating: /spec <player> watches a player, /specveh [id] a vehicle (by default the one the player sits in or
-- spawned), /spec off stops; while watching, the spec_prev and spec_next actions change the target to the next player or
-- vehicle. Streaming in and out is told to the player who sees it.

local find_player = require("util").find_player
local own_vehicles = require("own_vehicles")

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    dlmp.register_action("spec_prev", "Spectate: previous target", "PageUp")
    dlmp.register_action("spec_next", "Spectate: next target", "PageDown")
end)

-- Whether each spectator watches a vehicle, by player id; set by every spectate, so a reused id inherits nothing.
local watches_vehicle = {}

local function spectate(player, target, vehicle)
    local ok, err = player:spectate(target, { prev = "spec_prev", next = "spec_next" })
    if ok then
        watches_vehicle[player:id()] = vehicle
    else
        player:send_message("spec: " .. tostring(err))
    end
    return ok
end

dlmp.add_command_handler("spec", function(player, who)
    if who == "off" then
        player:reset_camera()
        return true
    end
    if not who then
        player:send_message("usage: /spec <player> | /spec off")
        return true
    end
    local target = find_player(player, who)
    if not target then
        return true
    end
    spectate(player, target, false)
    return true
end)

dlmp.add_command_handler("specveh", function(player, id)
    local vehicle = own_vehicles.target_vehicle(player, id)
    if vehicle then
        spectate(player, vehicle, true)
    end
    return true
end)

-- The other players (or vehicles, while watching one) in id order, going `step` around the list from the current target
-- and ending with it.
local function targets_after(player, step)
    local current = player:spectate_target()
    if not current then
        return {}
    end
    local candidates = {}
    if watches_vehicle[player:id()] then
        candidates = dlmp.vehicles()
    else
        for _, p in ipairs(dlmp.players()) do
            if p ~= player then
                candidates[#candidates + 1] = p
            end
        end
    end
    table.sort(candidates, function(a, b)
        return a:id() < b:id()
    end)
    for i, candidate in ipairs(candidates) do
        if candidate:id() == current:id() then
            local order = {}
            for n = 1, #candidates do
                order[n] = candidates[(i - 1 + n * step) % #candidates + 1]
            end
            return order
        end
    end
    return {}
end

-- The first target in that order the server lets the player watch: one in another world or not spawned is skipped.
dlmp.add_event_handler("player_action", dlmp.root, function(player, name, pressed)
    if not pressed or (name ~= "spec_prev" and name ~= "spec_next") then
        return
    end
    for _, target in ipairs(targets_after(player, name == "spec_next" and 1 or -1)) do
        if player:spectate(target, { prev = "spec_prev", next = "spec_next" }) then
            return
        end
    end
end)

dlmp.add_event_handler("spectate_lost", dlmp.root, function(player, target)
    if watches_vehicle[player:id()] then
        player:send_message(
            target and "The vehicle you watched is in another world." or "The vehicle you watched is gone."
        )
    else
        player:send_message(
            target and "The player you watched went to another world." or "The player you watched left."
        )
    end
end)

dlmp.add_event_handler("player_stream_in", dlmp.root, function(player, for_player)
    for_player:send_message(player:name() .. " streamed in.")
end)

dlmp.add_event_handler("player_stream_out", dlmp.root, function(player, for_player)
    for_player:send_message(player:name() .. " streamed out.")
end)
