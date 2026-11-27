-- Game sounds and audio streams on the caller's client.

local report = require("util").report

-- /sound <id> [here]: a game sound; "here" plays a world sound from where the caller stands.
dlmp.add_command_handler("sound", function(player, id, where)
    local sound = math.tointeger(tonumber(id) or -1)
    if not sound then
        player:send_message("usage: /sound <id> [here]")
        return true
    end
    if where == "here" then
        report(player, player:play_sound(sound, player:position()))
    else
        report(player, player:play_sound(sound))
    end
    return true
end)

-- /stream <url> [volume 0..1] [here [distance]]: an audio stream; "here" leaves it where the caller stands.
dlmp.add_command_handler("stream", function(player, url, volume, where, distance)
    if not url then
        player:send_message("usage: /stream <url> [volume 0..1] [here [distance]]")
        return true
    end
    local opts = { volume = tonumber(volume) }
    if where == "here" then
        opts.x, opts.y, opts.z = player:position()
        opts.distance = tonumber(distance)
    end
    report(player, player:play_audio_stream(url, opts))
    return true
end)

-- /stopstream stops the caller's audio stream.
dlmp.add_command_handler("stopstream", function(player)
    report(player, player:stop_audio_stream())
    return true
end)
