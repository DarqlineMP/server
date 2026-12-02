-- A small game mode for the testing guide (docs/guides/testing.md): stand in the zone for five seconds to capture it,
-- knock other players out for money, take the armor pickup, and taunt with an action key.

local SPAWN = { x = 1481.0, y = -1742.3, z = 13.55 }
local ZONE = { x = 1491.0, y = -1742.3, z = 13.55, radius = 4.0 }
local ARMOR = { x = 1481.0, y = -1752.3, z = 13.55 }
local HOLD_MS = 5000
local CAPTURE_REWARD = 100
local KILL_REWARD = 50
local RESPAWN_MS = 3000

local captured = {} -- player id -> zones captured
local holding = {} -- player id -> the capture timer of a player in the zone

-- Exported (`[server] exports`): how many times player `id` captured the zone.
function captures(id)
    return captured[id] or 0
end

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    -- `assert` turns a refusal into a failed start, which the log and the tests show with its reason.
    assert(dlmp.create_colshape({ kind = "sphere", x = ZONE.x, y = ZONE.y, z = ZONE.z, radius = ZONE.radius }))
    assert(dlmp.create_pickup({ model = 1242, x = ARMOR.x, y = ARMOR.y, z = ARMOR.z, behavior = "static" }))
    assert(dlmp.register_action("taunt", "Taunt everyone", "U"))
end)

dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    captured[player:id()] = 0
    player:spawn({ skin = 0, x = SPAWN.x, y = SPAWN.y, z = SPAWN.z })
    player:send_message("Welcome, " .. player:name() .. "! Hold the zone east of here to capture it.")
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    local id = player:id()
    if holding[id] then
        holding[id]:cancel()
    end
    captured[id], holding[id] = nil, nil
end)

dlmp.add_event_handler("colshape_enter", dlmp.resource_root, function(_, player)
    if not player then
        return -- a vehicle
    end
    local id = player:id()
    player:send_message("Capturing... stay in the zone.")
    holding[id] = dlmp.set_timer(HOLD_MS, 1, function()
        holding[id] = nil
        captured[id] = captured[id] + 1
        player:give_money(CAPTURE_REWARD)
        player:send_message("Zone captured!")
    end)
end)

dlmp.add_event_handler("colshape_leave", dlmp.resource_root, function(_, player)
    local id = player and player:id()
    if id and holding[id] then
        holding[id]:cancel()
        holding[id] = nil
        player:send_message("You left the zone.")
    end
end)

dlmp.add_event_handler("player_death", dlmp.root, function(player, killer)
    if killer then
        killer:give_money(KILL_REWARD)
        killer:send_message("You knocked out " .. player:name() .. ".")
    end
    player:set_respawn({ delay_ms = RESPAWN_MS, x = SPAWN.x, y = SPAWN.y, z = SPAWN.z })
end)

dlmp.add_event_handler("pickup_interact", dlmp.resource_root, function(player)
    player:set_armor(100)
end)

dlmp.add_event_handler("player_action", dlmp.root, function(player, name, pressed)
    if name == "taunt" and pressed then
        for _, other in ipairs(dlmp.players()) do
            other:send_message(player:name() .. " taunts everyone.")
        end
    end
end)

dlmp.add_command_handler("score", function(player)
    player:send_message(string.format("Captures: %d, money: %d", captures(player:id()), player:money()))
    return true
end)
