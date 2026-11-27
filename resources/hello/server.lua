-- A starting point for a game mode: one event handler and one command. The documentation's "Your first resource" walks
-- through this file; `-- #region` markers delimit the parts it shows.

-- #region welcome
dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    player:send_message("Welcome, " .. player:name() .. "! Type /heal to restore your health.")
end)
-- #endregion welcome

-- #region heal
dlmp.add_command_handler("heal", function(player, amount)
    local health = tonumber(amount) or 100
    local ok, err = player:set_health(health)
    if ok then
        player:send_message("Health set to " .. health .. ".")
    else
        player:send_message("Cannot heal: " .. err)
    end
    return true
end)
-- #endregion heal
