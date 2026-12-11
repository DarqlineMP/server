local report = require("util").report

-- /theme [sunset|drift|combat|plain|mono|large|rail|chip|board|noping|nochat|reset] restyles the built-in UI for everyone. nochat hides the chat too, so nobody could type
-- the reset: it undoes itself. A theme call only overlays the fields it names, so each color preset names all of its own.
local THEMES = {
    sunset = {
        color_text = 0xFFF3E6,
        color_name = 0xFFC27A,
        color_time = 0xA8948A,
        color_line = 0xFFB347,
        color_accent = 0xFF4D6D,
        color_panel = 0x140A08,
        color_icon = 0xFFF3E6,
        color_health = 0xFF4D6D,
        opacity = 0.72,
        glow = 0.8,
    },
    drift = {
        color_text = 0xEFFFF9,
        color_name = 0x6FF0D8,
        color_time = 0x86A69E,
        color_line = 0x00E5C8,
        color_accent = 0xB6FF3C,
        color_panel = 0x03100E,
        color_icon = 0xEFFFF9,
        color_health = 0xB6FF3C,
        opacity = 0.7,
        glow = 1,
    },
    combat = {
        color_text = 0xFFFFFF,
        color_name = 0xFF8C82,
        color_time = 0xA09494,
        color_line = 0xFF3B30,
        color_accent = 0xFF3B30,
        color_panel = 0x0C0505,
        color_icon = 0xFFFFFF,
        color_health = 0xFF3B30,
        opacity = 0.78,
        glow = 0.35,
    },
    plain = {
        color_text = 0xFFFFFF,
        color_name = 0xD8DAE2,
        color_time = 0x9A9CA6,
        color_line = 0xFFFFFF,
        color_accent = 0xB9BCC8,
        color_panel = 0x000000,
        color_icon = 0xFFFFFF,
        color_health = 0xFF3B30,
        opacity = 0.82,
        glow = 0,
    },
    mono = { font = "mono", font_size = 16, chat_rows = 8, chat_width = 0.4 },
    large = { font_size = 48 },
    nochat = {
        show_chat = false,
        show_nametags = false,
        show_corner_label = false,
        show_player_list = false,
        show_announcement = false,
        show_countdown = false,
        show_status = false,
        show_kill_feed = false,
        show_gauges = false,
        show_speedometer = false,
        game_hud = { zone_name = false },
    },
    rail = { style_kill_feed = "rail", style_status = "rail", style_countdown = "rail" },
    chip = { style_kill_feed = "chip", style_status = "chip", style_countdown = "chip" },
    board = { style_kill_feed = "board", style_status = "board", style_countdown = "board" },
    noping = { show_player_list_ping = false },
}

-- What nochat hid and the timer that brings it back; another /theme meanwhile must not be overwritten by that timer.
local nochat_timer, nochat_widgets

local function stop_nochat_timer()
    if nochat_timer then
        nochat_timer:cancel()
        nochat_timer = nil
    end
end

dlmp.add_command_handler("theme", function(player, name)
    if name == "reset" then
        stop_nochat_timer()
        report(player, dlmp.reset_ui_theme())
    elseif name == "nochat" then
        if not nochat_timer then
            local theme = dlmp.ui_theme()
            nochat_widgets = {
                show_chat = theme.show_chat,
                show_nametags = theme.show_nametags,
                show_corner_label = theme.show_corner_label,
                show_player_list = theme.show_player_list,
                show_announcement = theme.show_announcement,
                show_countdown = theme.show_countdown,
                show_status = theme.show_status,
                show_kill_feed = theme.show_kill_feed,
                show_gauges = theme.show_gauges,
                show_speedometer = theme.show_speedometer,
                game_hud = { zone_name = theme.game_hud.zone_name },
            }
        end
        local ok, err = dlmp.set_ui_theme(THEMES.nochat)
        report(player, ok, err)
        if ok then
            stop_nochat_timer()
            nochat_timer = dlmp.set_timer(10000, 1, function()
                nochat_timer = nil
                dlmp.set_ui_theme(nochat_widgets)
            end)
        end
    elseif THEMES[name] then
        if nochat_timer then
            stop_nochat_timer()
            dlmp.set_ui_theme(nochat_widgets)
        end
        report(player, dlmp.set_ui_theme(THEMES[name]))
    else
        player:send_message("usage: /theme <sunset|drift|combat|plain|mono|large|rail|chip|board|noping|nochat|reset>")
    end
    return true
end)

local VOICE_PLACES = { bottom = true, top = true, bottom_left = true, bottom_right = true }

-- Where the voice transmit indicator stands.
dlmp.add_command_handler("voiceui", function(player, place)
    if not VOICE_PLACES[place] then
        player:send_message("usage: /voiceui <bottom|top|bottom_left|bottom_right>")
        return true
    end
    report(player, dlmp.set_ui_theme({ voice_place = place }))
    return true
end)
