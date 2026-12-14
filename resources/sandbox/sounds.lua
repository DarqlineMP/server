-- Game sounds and audio streams: on the caller's client, and placed in the world for everyone around.

local report = require("util").report
local own = require("own_vehicles")

local DEFAULT_URL = "https://www.soundhelix.com/examples/mp3/SoundHelix-Song-1.mp3"
-- An audio file of this resource's client files: it comes from the server, so the client plays it without asking.
local THEME = "sounds/theme.mp3"

-- /sound <id> [here|me|car]: a game sound; "here" plays a world sound from where the caller stands, "me" on the caller
-- and "car" on its vehicle, moving with it.
dlmp.add_command_handler("sound", function(player, id, where)
    local sound = math.tointeger(tonumber(id) or -1)
    if not sound then
        player:send_message("usage: /sound <id> [here|me|car]")
        return true
    end
    if where == "here" then
        report(player, player:play_sound(sound, player:position()))
    elseif where == "me" then
        report(player, player:play_sound(sound, player))
    elseif where == "car" then
        local vehicle = own.own_vehicle(player)
        if vehicle then
            report(player, player:play_sound(sound, vehicle))
        end
    else
        report(player, player:play_sound(sound))
    end
    return true
end)

-- /stream <url|file> [volume 0..1] [here [distance]]: an audio stream from a URL or from an audio file of this
-- resource ("file" plays sounds/theme.mp3); "here" leaves it where the caller stands.
dlmp.add_command_handler("stream", function(player, url, volume, where, distance)
    if not url then
        player:send_message("usage: /stream <url|file> [volume 0..1] [here [distance]]")
        return true
    end
    if url == "file" then
        url = THEME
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

-- The sounds each player placed, by player id.
local placed = {}

-- `source` is a URL, "file" for sounds/theme.mp3, or none for DEFAULT_URL.
local function place(player, spec, source)
    if source == "file" then
        spec.file = THEME
    else
        spec.url = source or DEFAULT_URL
    end
    local sound, err = dlmp.create_sound(spec)
    if not sound then
        report(player, nil, err)
        return
    end
    local list = placed[player:id()] or {}
    list[#list + 1] = sound
    placed[player:id()] = list
    player:send_message(string.format("sound %d placed", sound:id()))
end

-- /carradio [url|file] [distance]: a stream on the caller's vehicle that everyone near it hears.
dlmp.add_command_handler("carradio", function(player, url, distance)
    local vehicle = own.own_vehicle(player)
    if vehicle then
        place(player, { attach_to = vehicle, z = 0.5, distance = tonumber(distance) }, url)
    end
    return true
end)

-- /boombox [url|file] [distance]: a stream on the caller.
dlmp.add_command_handler("boombox", function(player, url, distance)
    place(player, { attach_to = player, distance = tonumber(distance) }, url)
    return true
end)

-- /radiohere [url|file] [distance]: a stream left where the caller stands, in its world.
dlmp.add_command_handler("radiohere", function(player, url, distance)
    local x, y, z = player:position()
    place(player, {
        x = x,
        y = y,
        z = z,
        distance = tonumber(distance),
        virtual_world = player:virtual_world(),
        interior = player:interior(),
    }, url)
    return true
end)

-- /stopsounds removes the sounds the caller placed.
dlmp.add_command_handler("stopsounds", function(player)
    for _, sound in ipairs(placed[player:id()] or {}) do
        dlmp.destroy_sound(sound)
    end
    placed[player:id()] = nil
    return true
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    placed[player:id()] = nil
end)
