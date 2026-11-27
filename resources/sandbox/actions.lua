-- Input actions: a key of the player's own that the server never sees, its prompt, and the platform's engine key.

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

dlmp.add_command_handler("enginekey", function(player, key)
    if key == "reset" then
        report(player, dlmp.reset_platform_action_key("engine"))
    elseif key == "off" then
        report(player, dlmp.set_platform_action_key("engine", false))
    elseif key then
        report(player, dlmp.set_platform_action_key("engine", key))
    else
        player:send_message("usage: /enginekey <key|off|reset>")
    end
    return true
end)
