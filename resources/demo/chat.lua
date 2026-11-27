-- Plain chat: "!ping" gets a private reply; any other line stays in the sender's
-- virtual world. Both cancel the default broadcast (return false).
dlmp.add_event_handler("player_chat", dlmp.root, function(player, text)
    if text == "!ping" then
        player:send_message("pong")
        return false
    end
    local world = player:virtual_world()
    local recipients = {}
    for _, other in ipairs(dlmp.players()) do
        if other:virtual_world() == world then
            recipients[#recipients + 1] = other
        end
    end
    player:send_chat(recipients, text)
    return false
end)

-- A fresh, weaponless player materialized (connect or respawn): arm the starter
-- sidearm + armor. give_weapon lands while the ped is still materializing;
-- add_armor is additive. Weapon skills are gamemode-owned (the server floor is a
