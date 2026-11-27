-- The HUD widgets: the corner label, gauges, the speedometer, progress, notifications, announcements, the countdown
-- of a round and the kill feed.

local report = require("util").report

-- /corner [name] [accent] [note]: the corner label; without arguments the stock one.
dlmp.add_command_handler("corner", function(player, name, accent, note)
    report(player, dlmp.set_ui_theme({ label = name or "", label_accent = accent or "", label_note = note or "" }))
    return true
end)

-- /gauges: a set to you; /gauges off.
dlmp.add_command_handler("gauges", function(player, arg)
    if arg == "off" then
        for slot = 1, 6 do
            dlmp.clear_gauge(player, slot)
        end
        return true
    end
    dlmp.set_gauge(player, 1, { icon = "food", label = "Hunger", value = 0.8, color = 0xE0A040 })
    dlmp.set_gauge(player, 2, { icon = "energy", label = "Stamina", value = 0.45 })
    dlmp.set_gauge(player, 3, { icon = "flag", label = "Capture: docks", value = 0.2, color = 0xFF4040 })
    return true
end)

-- /speedo: the speedometer with fuel and a lock; /speedo plain: the speed alone; /speedo mph; /speedo off.
dlmp.add_command_handler("speedo", function(player, arg)
    if arg == "off" then
        dlmp.clear_speedometer(player)
        report(player, dlmp.set_ui_theme({ show_speedometer = false }))
        return true
    end
    report(player, dlmp.set_ui_theme({ show_speedometer = true, speed_unit = arg == "mph" and "mph" or "kmh" }))
    if arg == "plain" then
        dlmp.clear_speedometer(player)
    else
        dlmp.set_speedometer(player, { fuel = 0.6, locked = true })
    end
    return true
end)

-- /progress [all] <seconds> [text] | [all] <0..1> [text] | [all] off runs a bar to full, stands it at a share or hides it,
-- for the caller or for everyone.
dlmp.add_command_handler("progress", function(player, ...)
    local args = { ... }
    ---@type Player|Element
    local target = player
    if args[1] == "all" then
        target = dlmp.root
        table.remove(args, 1)
    end
    local what = table.remove(args, 1)
    local number = tonumber(what)
    local label = table.concat(args, " ")
    if what == "off" then
        report(player, dlmp.hide_progress(target))
    elseif number and number > 1 then
        report(
            player,
            dlmp.show_progress(target, { value = 0, to = 1, duration_ms = math.floor(number * 1000), label = label })
        )
    elseif number then
        report(player, dlmp.show_progress(target, { value = number, label = label }))
    else
        player:send_message("usage: /progress [all] <seconds> [text] | [all] <0..1> [text] | [all] off")
    end
    return true
end)
-- /notify <text> | all <text> | off adds a notification for the caller or for everyone, or clears the caller's.
dlmp.add_command_handler("notify", function(player, what, ...)
    if what == "off" then
        report(player, dlmp.clear_notifications(player))
    elseif what == "all" then
        report(player, dlmp.add_notification(dlmp.root, { text = table.concat({ ... }, " ") }))
    elseif what then
        report(player, dlmp.add_notification(player, { text = table.concat({ what, ... }, " ") }))
    else
        player:send_message("usage: /notify <text> | all <text> | off")
    end
    return true
end)

-- A round of /hud round: the HUD countdown only shows the time, this timer is what ends the round.
local ROUND_MS = 300000
local round_timer

local function stop_round()
    if round_timer then
        round_timer:cancel()
        round_timer = nil
    end
    dlmp.hide_countdown(dlmp.root)
end

local function start_round()
    stop_round()
    dlmp.show_countdown(dlmp.root, { duration_ms = ROUND_MS, label = "Until the next round" })
    round_timer = dlmp.set_timer(ROUND_MS, 1, function()
        round_timer = nil
        dlmp.show_announcement(
            dlmp.root,
            { title = "NEW ROUND", subtitle = "The clock starts over", duration_ms = 4000 }
        )
        start_round()
    end)
end

-- /hud announce|me|round|stop|clear: the widgets on demand. `me` shows that a write to one player is only theirs.
dlmp.add_command_handler("hud", function(player, what)
    if what == "announce" then
        report(
            player,
            dlmp.show_announcement(
                dlmp.root,
                { title = "ROUND STARTED", subtitle = "Take point B", duration_ms = 4000 }
            )
        )
    elseif what == "me" then
        report(player, dlmp.show_announcement(player, { title = "ONLY YOU", duration_ms = 4000, color = 0xFFC850 }))
    elseif what == "round" then
        start_round()
    elseif what == "stop" then
        stop_round()
    elseif what == "clear" then
        report(player, dlmp.clear_kill_feed(dlmp.root))
    else
        player:send_message("usage: /hud <announce|me|round|stop|clear>")
    end
    return true
end)

-- /gamehud [all] <component> on|off hides or shows a component of the game's own HUD for the caller or for everyone;
-- /gamehud theme <component> on|off|game|core sets it in the theme: drawn by the game or by the built-in widget;
-- /gamehud style rail|chip|board picks the look of the built-in ones; /gamehud font strong|text|mono|oxanium|teko
-- picks the face of their money; /gamehud place <component> <place> moves a
-- component to top_left, top_center, top_right, bottom_left, bottom_center or bottom_right; /gamehud scale <component>
-- <0.75..1.5> sizes it; /gamehud show always|context shows the vitals, money and weapon always or on demand;
-- /gamehud arrange game|column stands them as the game does or in one column. Components: radar, health, armor,
-- breath, money, weapon, wanted, zone_name, vehicle_name, clock, radio.
dlmp.add_command_handler("gamehud", function(player, ...)
    local args = { ... }
    local scope = args[1]
    if scope == "all" or scope == "theme" then
        table.remove(args, 1)
    end
    if scope == "style" then
        local styled, done, why = pcall(dlmp.set_ui_theme, { style_game_hud = args[2] })
        if styled then
            report(player, done, why)
        else
            dlmp.send_message(player, "Usage: /gamehud style rail|chip|board")
        end
        return true
    end
    if scope == "font" then
        local set, done, why = pcall(dlmp.set_ui_theme, { font_money = args[2] })
        if set then
            report(player, done, why)
        else
            dlmp.send_message(player, "Usage: /gamehud font strong|text|mono|oxanium|teko")
        end
        return true
    end
    if scope == "show" then
        -- Without a value the call would only take the theme over.
        local set, done, why = false, nil, nil
        if args[2] then
            set, done, why = pcall(dlmp.set_ui_theme, { hud_show = args[2] })
        end
        if set then
            report(player, done, why)
        else
            dlmp.send_message(player, "Usage: /gamehud show always|context")
        end
        return true
    end
    if scope == "arrange" then
        -- Without a value the call would only take the theme over.
        local set, done, why = false, nil, nil
        if args[2] then
            set, done, why = pcall(dlmp.set_ui_theme, { hud_arrangement = args[2] })
        end
        if set then
            report(player, done, why)
        else
            dlmp.send_message(player, "Usage: /gamehud arrange game|column")
        end
        return true
    end
    if scope == "place" or scope == "scale" then
        local value = scope == "scale" and tonumber(args[3]) or args[3]
        local placed, done, why = pcall(dlmp.set_ui_theme, { ["game_hud_" .. scope] = { [args[2] or ""] = value } })
        if placed then
            report(player, done, why)
        else
            dlmp.send_message(
                player,
                "Usage: /gamehud place <component> <place>, /gamehud scale <component> <0.75..1.5>"
            )
        end
        return true
    end
    local component, state = args[1], args[2]
    local mode = scope == "theme" and (state == "game" or state == "core")
    if not component or (state ~= "on" and state ~= "off" and not mode) then
        dlmp.send_message(
            player,
            "Usage: /gamehud [all] <component> on|off, /gamehud theme <component> on|off|game|core"
        )
        return true
    end
    local ok, result, err
    if scope == "theme" then
        local value = mode and state or state == "on"
        ok, result, err = pcall(dlmp.set_ui_theme, { game_hud = { [component] = value } })
    else
        ok, result, err =
            pcall(dlmp.set_game_hud_visible, scope == "all" and dlmp.root or player, component, state == "on")
    end
    if not ok then
        dlmp.send_message(player, "Unknown component: " .. component)
    else
        report(player, result, err)
    end
    return true
end)

-- /radar <circle|square|rect_bevel|rect_round> [frame 0..8] [none|vertical|horizontal|diagonal|around] [color] [end color] sets the look of
-- the radar the built-in UI draws; colors are RRGGBB. /gamehud theme radar core turns that radar on.
-- /radar zoom <0.5..2>, /radar zoomout on|off and /radar turn camera|north set how the radar looks at the world.
local radar_view = {
    zoom = function(value)
        return { radar_zoom = tonumber(value) }
    end,
    zoomout = function(value)
        return { radar_zoom_out = value == "on" or (value ~= "off" and nil) }
    end,
    turn = function(value)
        return { radar_rotation = value }
    end,
}

dlmp.add_command_handler("radar", function(player, shape, frame, gradient, color, color_end)
    local view = radar_view[shape or ""]
    if view then
        -- Without a value the call would only take the theme over.
        local fields = frame and view(frame)
        local ok, done, why = false, nil, nil
        if fields and next(fields) then
            ok, done, why = pcall(dlmp.set_ui_theme, fields)
        end
        if ok then
            report(player, done, why)
        else
            dlmp.send_message(player, "Usage: /radar zoom <0.5..2> | zoomout on|off | turn camera|north")
        end
        return true
    end
    local theme = { radar_shape = shape }
    if frame then
        theme.radar_frame = tonumber(frame)
    end
    theme.radar_frame_gradient = gradient
    theme.color_radar_frame = color and tonumber(color, 16)
    theme.color_radar_frame_end = color_end and tonumber(color_end, 16)
    local ok, done, why = pcall(dlmp.set_ui_theme, theme)
    if ok and shape then
        report(player, done, why)
    else
        dlmp.send_message(
            player,
            "Usage: /radar <circle|square|rect_bevel|rect_round> [frame 0..8] [none|vertical|horizontal|diagonal|around]"
                .. " [color] [end color]"
        )
    end
    return true
end)
