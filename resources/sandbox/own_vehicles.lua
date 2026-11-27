-- The vehicles a player spawned, one of each kind (`vehicle` by /veh, `trailer` by /trailer, `rc` by /rc): a new spawn
-- replaces the last and a disconnect removes them. Also how a command picks the vehicle it acts on.

local M = {}

local KINDS = { "vehicle", "trailer", "rc" }
local spawned = { vehicle = {}, trailer = {}, rc = {} }

-- The player's vehicle of a kind, nil when it spawned none.
function M.get(kind, player)
    return spawned[kind][player:id()]
end

function M.keep(kind, player, vehicle)
    spawned[kind][player:id()] = vehicle
end

-- Destroys the player's vehicle of a kind; a new spawn calls it first, so the old one frees its room.
function M.destroy(kind, player)
    local id = player:id()
    local vehicle = spawned[kind][id]
    if vehicle then
        dlmp.destroy_vehicle(vehicle)
        spawned[kind][id] = nil
    end
end

-- The vehicle the player sits in, or a message why there is none.
function M.current_vehicle(player)
    local vehicle = player:vehicle()
    if not vehicle then
        player:send_message("not in a vehicle")
    end
    return vehicle
end

-- The player's spawned vehicle (/veh), else the one it sits in.
function M.own_vehicle(player)
    local vehicle = M.get("vehicle", player) or player:vehicle()
    if not vehicle then
        player:send_message("no vehicle: spawn one with /veh")
    end
    return vehicle
end

-- The vehicle by id, any vehicle (see /vinfo); without an id the one the player sits in, else its /veh vehicle.
function M.target_vehicle(player, id)
    local n = tonumber(id)
    if n then
        for _, v in ipairs(dlmp.vehicles()) do
            if v:id() == n then
                return v
            end
        end
        player:send_message(string.format("no vehicle %d", n))
        return nil
    end
    local vehicle = player:vehicle() or M.get("vehicle", player)
    if not vehicle then
        player:send_message("not in a vehicle and none spawned with /veh")
    end
    return vehicle
end

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    for _, kind in ipairs(KINDS) do
        M.destroy(kind, player)
    end
end)

return M
