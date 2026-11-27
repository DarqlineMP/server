-- How the others see the caller: its name, nametag, chat bubble and color, and whom the player list names.

local report = require("util").report

-- /playerlist all | world | stream sets whom the player list names, for everyone.
dlmp.add_command_handler("playerlist", function(player, scope)
    if scope ~= "all" and scope ~= "world" and scope ~= "stream" then
        player:send_message("usage: /playerlist all | world | stream (now: " .. dlmp.player_list_scope() .. ")")
        return true
    end
    dlmp.set_player_list_scope(scope)
    player:send_message("player list: " .. scope)
    return true
end)

-- /nametag hide | show | text <text> | text off | distance <meters> | hidefrom <id> | showto <id> | default <id> sets the
-- caller's nametag.
dlmp.add_command_handler("nametag", function(player, what, value, ...)
    local ok, err
    local number = tonumber(value)
    if what == "hide" or what == "show" then
        ok, err = player:set_nametag_visible(what == "show")
    elseif what == "text" and value then
        local text = nil
        if value ~= "off" then
            text = table.concat({ value, ... }, " ")
        end
        ok, err = player:set_nametag_text(text)
    elseif what == "distance" and number then
        ok, err = player:set_nametag_distance(number)
    elseif what == "hidefrom" or what == "showto" or what == "default" then
        local viewer = number and dlmp.get_player(math.floor(number))
        if viewer then
            local say = nil
            if what ~= "default" then
                say = what == "showto"
            end
            ok, err = player:set_nametag_visible_for(viewer, say)
        else
            err = "no such player"
        end
    else
        err =
            "usage: /nametag hide | show | text <text> | text off | distance <meters> | hidefrom <id> | showto <id> | default <id>"
    end
    if not ok then
        player:send_message("nametag: " .. tostring(err))
    end
    return true
end)

-- /rename <name> renames the caller.
dlmp.add_command_handler("rename", function(player, name)
    if not name then
        player:send_message("usage: /rename <name>")
        return true
    end
    local ok, err = player:set_name(name)
    player:send_message(ok and ("name: " .. player:name()) or ("rename: " .. tostring(err)))
    return true
end)

-- /bubble <text> shows the text over the caller for 10 seconds, /bubble off takes it down.
dlmp.add_command_handler("bubble", function(player, ...)
    local text = table.concat({ ... }, " ")
    local ok, err
    if text == "off" then
        ok, err = player:clear_chat_bubble()
    elseif text == "" then
        err = "usage: /bubble <text> | off"
    else
        ok, err = player:set_chat_bubble(text, 10000)
    end
    if not ok then
        player:send_message("bubble: " .. tostring(err))
    end
    return true
end)

-- /color <rrggbb> colors the caller on nametags and the player list, /color off returns it to its team's or the theme's.
dlmp.add_command_handler("color", function(player, arg)
    local color = tonumber(arg or "", 16)
    if arg ~= "off" and not color then
        player:send_message("usage: /color <rrggbb|off>")
        return true
    end
    report(player, player:set_color(color))
    return true
end)
