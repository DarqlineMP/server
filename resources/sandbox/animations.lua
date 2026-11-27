-- Animations on the caller, its walking and fighting styles.

local b2i = require("util").b2i

dlmp.add_command_handler("anim", function(player, lib, name, time, lock, freeze, noint, retain)
    if not (lib and name) then
        player:send_message("usage: /anim <lib> <name> [time_ms] [lock 0/1] [freeze 0/1] [noint 0/1] [retain 0/1]")
        return true
    end
    local time_ms = tonumber(time) or 0
    local is_lock = lock == "1"
    local ok, err = player:apply_animation({
        lib = lib,
        name = name,
        delta = 4.1,
        looped = time_ms == 0,
        lock_x = is_lock,
        lock_y = is_lock,
        freeze = freeze == "1",
        time_ms = time_ms,
        interruptable = noint ~= "1",
        retain_state = retain == "1",
    })
    if not ok then
        player:send_message("anim: " .. tostring(err))
    end
    return true
end)

dlmp.add_command_handler("stopanim", function(player)
    local ok, err = player:clear_animations()
    if not ok then
        player:send_message("stopanim: " .. tostring(err))
    end
    return true
end)

dlmp.add_command_handler("animprog", function(player, value)
    local p = tonumber(value)
    if not p then
        player:send_message("usage: /animprog <0..1>")
        return true
    end
    local ok, err = player:set_animation_progress(p)
    if not ok then
        player:send_message("animprog: " .. tostring(err))
    end
    return true
end)

dlmp.add_command_handler("animspeed", function(player, value)
    local s = tonumber(value)
    if not s then
        player:send_message("usage: /animspeed <0..10>")
        return true
    end
    local ok, err = player:set_animation_speed(s)
    if not ok then
        player:send_message("animspeed: " .. tostring(err))
    end
    return true
end)

dlmp.add_command_handler("getanim", function(player)
    local a = player:animation()
    if a then
        player:send_message(
            string.format(
                "anim: %s/%s time=%dms loop=%d freeze=%d speed=%s progress=%s",
                a.lib,
                a.name,
                a.time_ms,
                b2i(a.looped),
                b2i(a.freeze),
                tostring(a.speed),
                tostring(a.progress)
            )
        )
    else
        player:send_message("anim: nothing playing")
    end
    return true
end)

dlmp.add_command_handler("walkstyle", function(player, value)
    local style = tonumber(value)
    if style then
        local ok, err = player:set_walking_style(style)
        if not ok then
            player:send_message("walkstyle: " .. tostring(err))
        end
    else
        player:send_message("usage: /walkstyle <0|54-70|118-138>")
    end
    return true
end)

dlmp.add_command_handler("fightstyle", function(player, value)
    local style = tonumber(value)
    if style and style >= 0 and style <= 255 then
        local ok, err = player:set_fighting_style(style)
        if not ok then
            player:send_message("fightstyle: " .. tostring(err))
        end
    else
        player:send_message("usage: /fightstyle <4 normal|5 boxing|6 kungfu|7 kneehead|15 grabkick|16 elbow>")
    end
    return true
end)
