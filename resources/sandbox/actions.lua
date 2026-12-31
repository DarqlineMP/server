-- Input actions: a key of the player's own that the server never sees, its prompt, and the keys of the platform actions.

local report = require("util").report

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    dlmp.register_action("sandbox_wave", "Sandbox: say hello", "U")
end)

dlmp.add_event_handler("player_action", dlmp.root, function(player, name, pressed)
    if name == "sandbox_wave" and pressed then
        player:send_message("You wave")
    end
end)
-- /prompt <text> | off | drop | back shows the caller a prompt for sandbox_wave, hides it, takes the action back or declares it
-- again.
dlmp.add_command_handler("prompt", function(player, what, ...)
    if what == "off" then
        report(player, dlmp.hide_action_prompt(player))
    elseif what == "drop" then
        report(player, dlmp.unregister_action("sandbox_wave"))
    elseif what == "back" then
        report(player, dlmp.register_action("sandbox_wave", "Sandbox: say hello", "U"))
    elseif what then
        report(player, dlmp.show_action_prompt(player, "sandbox_wave", table.concat({ what, ... }, " ")))
    else
        player:send_message("usage: /prompt <text> | off | drop | back")
    end
    return true
end)

-- #region interaction-key
local has_left_alt = false
local hud_key -- what this resource set the HUD stats key to; nil while it is the stock one

-- Turns the HUD stats key off, or moves it to `stats_key`, and gives Left Alt to the interaction menu.
local function take_left_alt(stats_key)
    local ok, err = dlmp.set_platform_action_key("show_hud", stats_key or false)
    if not ok then
        return nil, err
    end
    if not has_left_alt then
        ok, err = dlmp.register_action("sandbox_interact", "Interaction menu", "LeftAlt")
        if not ok then
            if hud_key == nil then
                dlmp.reset_platform_action_key("show_hud")
            else
                dlmp.set_platform_action_key("show_hud", hud_key)
            end
            return nil, err
        end
    end
    has_left_alt = true
    hud_key = stats_key or false
    return true
end

-- The action goes first: Left Alt cannot return to the HUD stats while another action has it.
local function return_left_alt()
    local ok, err = dlmp.unregister_action("sandbox_interact")
    if not ok then
        return nil, err
    end
    has_left_alt = false
    hud_key = nil
    return dlmp.reset_platform_action_key("show_hud")
end

local MENU = {
    title = "Interaction",
    items = { { name = "greet", label = "Greet" }, { name = "trade", label = "Trade" } },
}

dlmp.add_event_handler("player_action", dlmp.root, function(player, name, pressed)
    -- Every resource hears every action, so the name alone does not make it ours.
    if name == "sandbox_interact" and pressed and has_left_alt then
        dlmp.show_menu(player, MENU, {
            on_select = function(who, item)
                who:send_message("You picked " .. item)
            end,
        })
    end
end)
-- #endregion interaction-key

-- /altmenu <off|key> frees Left Alt for the interaction menu, the HUD stats off or on that key; /altmenu reset undoes it.
dlmp.add_command_handler("altmenu", function(player, stats_key)
    if stats_key == "reset" then
        report(player, return_left_alt())
    elseif stats_key then
        report(player, take_left_alt(stats_key ~= "off" and stats_key))
    else
        player:send_message("usage: /altmenu <off|key|reset>")
    end
    return true
end)

-- An unknown action raises, so the command names the ones there are.
local PLATFORM_ACTIONS =
    { engine = true, lights = true, passenger = true, show_hud = true, player_list = true, radar_zoom_out = true }

dlmp.add_command_handler("platformkey", function(player, action, key)
    if not key or not PLATFORM_ACTIONS[action] then
        player:send_message(
            "usage: /platformkey <engine|lights|passenger|show_hud|player_list|radar_zoom_out> <key|off|reset>"
        )
        return true
    end
    local ok, err
    if key == "reset" then
        ok, err = dlmp.reset_platform_action_key(action)
    else
        ok, err = dlmp.set_platform_action_key(action, key ~= "off" and key)
    end
    report(player, ok, err)
    if ok and action == "show_hud" then
        hud_key = nil
        if key ~= "reset" then
            hud_key = key ~= "off" and key
        end
    end
    return true
end)
