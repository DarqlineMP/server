-- The demo's world is the freeroam map, `maps/freeroam.toml` in world 0: its parked vehicles and their respawn, its
-- pickups and what they do, its blips, and the spawn points `spawn.lua` picks from.

local M = {}

-- vehicle id -> seconds a wreck of a map vehicle waits for its respawn; the core does not respawn map vehicles.
local respawn_delays = {}
-- pickup id -> the `attrs` of the map's pickup: `effect` names what a touch does, the other keys are its values.
local pickup_attrs = {}

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    M.map = assert(dlmp.load_map("freeroam"))
    for _, entry in ipairs(M.map:vehicles()) do
        if entry.respawn_delay > 0 then
            respawn_delays[entry.vehicle:id()] = entry.respawn_delay
        end
    end
    for _, entry in ipairs(M.map:pickups()) do
        pickup_attrs[entry.pickup:id()] = entry.attrs
    end
    print("demo gamemode started")
end)

-- A vehicle blew up: tell the player credited with it, and bring a map vehicle back at its spawn point after its delay. A
-- vehicle destroyed meanwhile simply stays gone.
dlmp.add_event_handler("vehicle_death", dlmp.resource_root, function(vehicle, _cause, killer)
    if killer then
        killer:send_message(string.format("You blew up vehicle %d", vehicle:id()))
    end
    local delay = respawn_delays[vehicle:id()]
    if delay then
        dlmp.set_timer(delay * 1000, 1, function()
            dlmp.respawn_vehicle(vehicle)
        end)
    end
end)

-- A pickup touch: apply the map's effect. A health/armor collect is declined at full vital (classic "can't pick up at
-- full"); a collectible is consumed before the effect applies.
dlmp.add_event_handler("pickup_interact", dlmp.resource_root, function(player, pickup, info)
    local attrs = pickup_attrs[pickup:id()]
    if not attrs then
        return -- not a demo pickup
    end

    if attrs.effect == "health" then
        local hp = player:health()
        if hp and hp >= attrs.max then
            return
        end
    elseif attrs.effect == "armor" then
        local armor = player:armor()
        if armor and armor >= attrs.max then
            return
        end
    end

    if info.behavior == "collectible" then
        if not dlmp.collect_pickup(pickup) then
            return -- already consumed this tick
        end
    end

    if attrs.effect == "health" then
        player:add_health(attrs.amount, attrs.max)
    elseif attrs.effect == "armor" then
        player:add_armor(attrs.amount, attrs.max)
    elseif attrs.effect == "weapon" then
        player:give_weapon(attrs.weapon, attrs.ammo, true)
    end
end)

return M
