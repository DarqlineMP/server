-- Explosions, fires and satchel detonation.

local report = require("util").report

-- Players whose own detonator presses /nodetonate refuses, by id.
local refuse_detonation = {}

-- /explode [type 0..12] [none]: an explosion 8 m ahead of the caller, credited to it unless "none".
dlmp.add_command_handler("explode", function(player, kind, owner)
    local x, y, z = player:position()
    local h = math.rad(player:heading() or 0)
    report(
        player,
        dlmp.create_explosion({
            x = x - math.sin(h) * 8.0,
            y = y + math.cos(h) * 8.0,
            z = z,
            type = tonumber(kind) or 2,
            creator = owner ~= "none" and player or nil,
        })
    )
    return true
end)

-- /fire [size 1..3] [none]: a fire 6 m ahead of the caller, credited to it unless "none".
dlmp.add_command_handler("fire", function(player, size, owner)
    local x, y, z = player:position()
    local h = math.rad(player:heading() or 0)
    report(
        player,
        dlmp.create_fire({
            x = x - math.sin(h) * 6.0,
            y = y + math.cos(h) * 6.0,
            z = z,
            size = tonumber(size),
            creator = owner ~= "none" and player or nil,
        })
    )
    return true
end)

-- /extinguish [radius]: puts out the fires around the caller (default 15 m).
dlmp.add_command_handler("extinguish", function(player, radius)
    local x, y, z = player:position()
    local vw, interior = player:virtual_world(), player:interior()
    report(
        player,
        dlmp.extinguish_fire({
            x = x,
            y = y,
            z = z,
            radius = tonumber(radius) or 15,
            virtual_world = vw,
            interior = interior,
        })
    )
    return true
end)

-- /detonate [player id]: blows up that player's satchels (default: the caller's).
dlmp.add_command_handler("detonate", function(player, id)
    local target = id and dlmp.get_player(tonumber(id) or -1) or player
    if target then
        report(player, dlmp.detonate_satchels(target))
    else
        player:send_message("usage: /detonate [player id]")
    end
    return true
end)

-- /nodetonate toggles refusing the caller's own detonator presses.
dlmp.add_command_handler("nodetonate", function(player)
    refuse_detonation[player:id()] = not refuse_detonation[player:id()] or nil
    player:send_message("detonator " .. (refuse_detonation[player:id()] and "refused" or "allowed"))
    return true
end)

dlmp.add_event_handler("player_detonate_satchels", dlmp.root, function(player)
    if refuse_detonation[player:id()] then
        player:send_message("detonation refused")
        return false
    end
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    refuse_detonation[player:id()] = nil
end)
