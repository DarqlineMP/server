-- The caller's vitals, damage protection, ghost mode, position, virtual world, wanted level and money.

local find_player = require("util").find_player
local report = require("util").report

dlmp.add_command_handler("sethp", function(player, value)
    local v = tonumber(value)
    if v then
        report(player, player:set_health(v))
    else
        player:send_message("usage: /sethp <0..200>")
    end
    return true
end)

dlmp.add_command_handler("proof", function(player, class, on)
    if (class == "players" or class == "environment" or class == "all") and (on == "0" or on == "1") then
        report(player, player:set_damage_proof(class, on == "1"))
    else
        player:send_message("usage: /proof <players|environment|all> <0|1>")
    end
    return true
end)

-- /ghost [on | off | <group>] [id] lets the caller, or player `id`, and what it drives pass through everyone or a group.
dlmp.add_command_handler("ghost", function(player, mode, id)
    local ghost = tonumber(mode)
    if mode == "on" or mode == "off" then
        ghost = mode == "on"
    end
    if ghost == nil then
        player:send_message("usage: /ghost <on | off | group> [id]")
        return true
    end
    local target = find_player(player, id, player)
    if target then
        report(player, target:set_ghost(ghost))
    end
    return true
end)

local function set_armour(player, value)
    local v = tonumber(value)
    if v then
        report(player, player:set_armor(v))
    else
        player:send_message("usage: /setarmour <0..200>")
    end
    return true
end
dlmp.add_command_handler("setarmour", set_armour)
dlmp.add_command_handler("setarmor", set_armour)

dlmp.add_command_handler("tp", function(player, x, y, z, heading, interior)
    local px, py, pz = tonumber(x), tonumber(y), tonumber(z)
    if px and py and pz then
        report(
            player,
            player:teleport({
                x = px,
                y = py,
                z = pz,
                heading = tonumber(heading) or 0.0,
                interior = tonumber(interior) or 0,
            })
        )
    else
        player:send_message("usage: /tp <x> <y> <z> [heading] [interior]")
    end
    return true
end)

-- /tpg <x> <y> stands the caller on the ground there: its client finds the height.
dlmp.add_command_handler("tpg", function(player, x, y)
    local px, py = tonumber(x), tonumber(y)
    if px and py then
        report(player, player:teleport({ x = px, y = py, ground = true }))
    else
        player:send_message("usage: /tpg <x> <y>")
    end
    return true
end)

dlmp.add_command_handler("vw", function(player, world)
    local w = tonumber(world)
    if w and w >= 0 then
        report(player, player:set_virtual_world(math.floor(w)))
    else
        player:send_message("usage: /vw <virtual world>")
    end
    return true
end)

-- Who speaks in voice chat, on the server console.
dlmp.add_event_handler("player_voice", dlmp.root, function(player, speaking)
    print(player:name() .. (speaking and " started speaking" or " stopped speaking"))
end)

dlmp.add_command_handler("voicemute", function(player, on)
    if on == "0" or on == "1" then
        report(player, player:set_voice_muted(on == "1"))
    else
        player:send_message("usage: /voicemute <0|1>")
    end
    return true
end)

-- How far the player's voice carries: /voicedist <meters> (whisper 3, shout 80), or /voicedist alone for the default.
dlmp.add_command_handler("voicedist", function(player, meters)
    if meters == nil then
        report(player, dlmp.set_voice_distance(player, nil))
    elseif tonumber(meters) then
        report(player, dlmp.set_voice_distance(player, tonumber(meters)))
    else
        player:send_message("usage: /voicedist [meters]")
        return true
    end
    player:send_message(string.format("voice carries %.1f m", player:get_voice_distance()))
    return true
end)

-- Voice channels by name: /vchan create <name> [nearby] [anyone], join|leave <name> [player], destroy <name>.
local channels = {}

dlmp.add_event_handler("voice_channel_join", dlmp.root, function(channel, player)
    print(player:name() .. " joined voice channel " .. channel:name())
end)

dlmp.add_event_handler("voice_channel_leave", dlmp.root, function(channel, player)
    print(player:name() .. " left voice channel " .. channel:name())
end)

dlmp.add_command_handler("vchan", function(player, action, name, a, b, c)
    local usage =
        "usage: /vchan create <name> [nearby] [anyone] [radio|phone] | join|leave <name> [player] | destroy <name>"
    if not name then
        player:send_message(usage)
        return true
    end
    if action == "create" then
        if channels[name] then
            player:send_message("voice channel " .. name .. " exists")
            return true
        end
        local flags = { [a or ""] = true, [b or ""] = true, [c or ""] = true }
        local channel, err = dlmp.create_voice_channel({
            name = name,
            nearby = flags.nearby == true,
            anyone_speaks = flags.anyone == true,
            sound = flags.radio and "radio" or flags.phone and "phone" or nil,
        })
        if channel then
            channels[name] = channel
        end
        report(player, channel ~= nil or nil, err)
        return true
    end
    local channel = channels[name]
    if not channel then
        player:send_message("no voice channel " .. name)
        return true
    end
    if action == "destroy" then
        channels[name] = nil
        report(player, dlmp.destroy_voice_channel(channel))
    elseif action == "join" or action == "leave" then
        local target = find_player(player, a, player)
        if target and action == "join" then
            report(player, channel:add_player(target))
        elseif target then
            report(player, channel:remove_player(target))
        end
    else
        player:send_message(usage)
    end
    return true
end)

dlmp.add_command_handler("wanted", function(player, level)
    local l = tonumber(level)
    if l then
        report(player, player:set_wanted(l))
    else
        player:send_message("usage: /wanted <0..6>")
    end
    return true
end)

dlmp.add_command_handler("money", function(player, amount)
    local a = tonumber(amount)
    if a then
        report(player, player:set_money(a))
    else
        player:send_message("usage: /money <amount>")
    end
    return true
end)
