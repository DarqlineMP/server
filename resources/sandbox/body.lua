-- The caller's body: skin, head, fire, physics, drunkenness, stats, world bounds, visibility and controls.

local report = require("util").report

-- Set appearance {model, variant}; the skin brings its classic gait along.
dlmp.add_command_handler("skin", function(player, model, variant)
    local m = tonumber(model)
    if not m then
        player:send_message("usage: /skin <model> [variant>=1]")
        return true
    end
    local ok, err = player:set_skin(m, tonumber(variant) or 1)
    if ok then
        report(player, player:set_walking_style(dlmp.default_walking_style_for_skin(m)))
    else
        player:send_message("error: " .. tostring(err))
    end
    return true
end)

-- /headless toggles the caller's head; the respawn brings it back.
dlmp.add_command_handler("headless", function(player)
    local ok, err = player:set_headless(not player:is_headless())
    if not ok then
        player:send_message("headless: " .. tostring(err))
    end
    return true
end)

-- /burn [off] sets the caller on fire or puts it out.
dlmp.add_command_handler("burn", function(player, value)
    local ok, err = player:set_on_fire(value ~= "off")
    if not ok then
        player:send_message("burn: " .. tostring(err))
    end
    return true
end)

-- /launch [up m/s] [forward m/s] throws the caller up (default 15) and along its heading.
dlmp.add_command_handler("launch", function(player, up, forward)
    local heading = math.rad(player:heading() or 0)
    local speed = tonumber(forward) or 0
    local ok, err = player:set_velocity(-math.sin(heading) * speed, math.cos(heading) * speed, tonumber(up) or 15)
    if not ok then
        player:send_message("launch: " .. tostring(err))
    end
    return true
end)

-- /gravity [value] sets the gravity of the caller's body (0.008 the game's own, -0.1..0.1); no value makes it follow
-- its world's again.
dlmp.add_command_handler("gravity", function(player, value)
    local ok, err = player:set_gravity(tonumber(value))
    player:send_message(ok and ("gravity: " .. player:gravity()) or ("gravity: " .. tostring(err)))
    return true
end)

-- /drunk [0..255] sets how drunk the caller is; the respawn sobers it up.
dlmp.add_command_handler("drunk", function(player, value)
    local ok, err = player:set_drunk_level(math.tointeger(tonumber(value) or 0) or 0)
    if not ok then
        player:send_message("drunk: " .. tostring(err))
    end
    return true
end)

-- /stat stamina|lung_capacity <0..1000> sets a stat of the caller's body; /stat alone shows both.
dlmp.add_command_handler("stat", function(player, name, value)
    if name and value then
        local ok, err = pcall(player.set_stat, player, name, math.tointeger(tonumber(value) or -1) or -1)
        if not ok or err == nil then
            player:send_message("usage: /stat stamina|lung_capacity <0..1000>")
            return true
        end
    end
    player:send_message(
        string.format("stamina %d, lung capacity %d", player:stat("stamina"), player:stat("lung_capacity"))
    )
    return true
end)

-- /bounds [half-size] keeps the caller within a square around where it stands (default 20 m); /bounds off ends it.
dlmp.add_command_handler("bounds", function(player, value)
    local ok, err
    if value == "off" then
        ok, err = player:clear_world_bounds()
    else
        local x, y = player:position()
        local half = tonumber(value) or 20
        ok, err = player:set_world_bounds(x - half, y - half, x + half, y + half)
    end
    if not ok then
        player:send_message("bounds: " .. tostring(err))
    end
    return true
end)

-- /hide toggles whether the others see the caller; it survives a respawn.
dlmp.add_command_handler("hide", function(player)
    local ok, err = player:set_visible(not player:is_visible())
    if not ok then
        player:send_message("hide: " .. tostring(err))
    end
    return true
end)

-- /freeze [seconds] takes the caller's controls away and gives them back after the time (default 5).
dlmp.add_command_handler("freeze", function(player, seconds)
    local ok, err = player:set_frozen(true)
    if not ok then
        player:send_message("freeze: " .. tostring(err))
        return true
    end
    dlmp.set_timer((tonumber(seconds) or 5) * 1000, 1, function()
        player:set_frozen(false)
    end)
    return true
end)

local CONTROLS = {
    fire = true,
    aim = true,
    weapon_switch = true,
    enter_exit = true,
    sprint = true,
    jump = true,
    crouch = true,
    vehicle_fire = true,
    all = true,
}

-- /control <name> <0|1> disables one of the caller's controls or enables it again.
dlmp.add_command_handler("control", function(player, name, on)
    if CONTROLS[name] and (on == "0" or on == "1") then
        report(player, player:set_control_enabled(name, on == "1"))
    else
        player:send_message(
            "usage: /control <fire|aim|weapon_switch|enter_exit|sprint|jump|crouch|vehicle_fire|all> <0|1>"
        )
    end
    return true
end)
