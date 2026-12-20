-- Explosions, fires, projectiles and satchel detonation.

local find_player = require("util").find_player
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

-- /projectile <type> [player] [none]: a projectile at a player (default the caller), credited to the caller unless
-- "none". A rocket flies in from 40 m north of the target (a heat-seeking one homes on the target's vehicle); anything
-- else drops from 3 m above it.
dlmp.add_command_handler("projectile", function(player, kind, who, owner)
    local weapon = tonumber(kind)
    if not weapon then
        player:send_message("usage: /projectile <type 16..21, 58> [player] [none]")
        return true
    end
    local target = find_player(player, who, player)
    if not target then
        return true
    end
    local x, y, z = target:position()
    local spec = {
        type = weapon,
        x = x,
        y = y,
        z = z + 3.0,
        creator = owner ~= "none" and player or nil,
        virtual_world = target:virtual_world(),
        interior = target:interior(),
    }
    if weapon == 19 or weapon == 20 then
        spec.y, spec.z = y + 40.0, z + 1.0
        spec.dx, spec.dy, spec.dz = 0, -40.0, -1.0
        if weapon == 20 then
            spec.target = target:vehicle()
        end
    end
    report(player, dlmp.create_projectile(spec))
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

-- /detonate [player]: blows up that player's satchels (default: the caller's).
dlmp.add_command_handler("detonate", function(player, who)
    local target = find_player(player, who, player)
    if target then
        report(player, dlmp.detonate_satchels(target))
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
