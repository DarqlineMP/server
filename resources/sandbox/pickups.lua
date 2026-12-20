-- /pickup puts a static pickup 3 units east of the caller for everyone, /pickup mine one only the caller sees;
-- /pickup hide | show [player] change the caller's newest one for that player or for everyone, /pickup off takes all
-- of the caller's back. A touch is announced to the toucher and in the server log.

local find_player = require("util").find_player

local player_pickups = {}
local function clear_pickups(id)
    for _, pickup in ipairs(player_pickups[id] or {}) do
        dlmp.destroy_pickup(pickup)
    end
    player_pickups[id] = nil
end

dlmp.add_command_handler("pickup", function(player, arg, target)
    local id = player:id()
    if arg == "off" then
        clear_pickups(id)
        return true
    end
    if not arg or arg == "" or arg == "mine" then
        local x, y, z = player:position()
        local pickup, err = dlmp.create_pickup({
            model = 1239,
            x = x + 3,
            y = y,
            z = z,
            behavior = "static",
            player = arg == "mine" and player or nil,
            virtual_world = player:virtual_world(),
            interior = player:interior(),
        })
        if not pickup then
            player:send_message("pickup failed: " .. tostring(err))
            return true
        end
        player_pickups[id] = player_pickups[id] or {}
        table.insert(player_pickups[id], pickup)
        local whom = arg == "mine" and "you" or "everyone"
        player:send_message(("pickup %d for %s at %.1f %.1f %.1f"):format(pickup:id(), whom, x + 3, y, z))
        return true
    end
    local pickups = player_pickups[id]
    local pickup = pickups and pickups[#pickups]
    if not pickup then
        player:send_message("no pickup: /pickup makes one")
        return true
    end
    if arg ~= "hide" and arg ~= "show" then
        player:send_message("usage: /pickup [mine|hide [player]|show [player]|off]")
        return true
    end
    local who = find_player(player, target)
    if target and not who then
        return true
    end
    local ok, err = pickup[arg](pickup, who)
    player:send_message(("pickup %d %s %s: %s"):format(pickup:id(), arg, target or "all", tostring(ok or err)))
    return true
end)

dlmp.add_event_handler("pickup_interact", dlmp.resource_root, function(player, pickup)
    print(("sandbox pickup: %d touched by %d"):format(pickup:id(), player:id()))
    player:send_message("touched pickup " .. pickup:id())
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    clear_pickups(player:id())
end)
