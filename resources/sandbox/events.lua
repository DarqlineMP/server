-- Player events the sandbox only logs on the server console.

dlmp.add_event_handler(
    "player_weapon_fire",
    dlmp.root,
    function(player, weapon, x, y, z, hit_player, hit_vehicle, hit_object)
        local hit = hit_player and hit_player:name()
            or hit_vehicle and ("vehicle " .. hit_vehicle:id())
            or hit_object and ("object " .. hit_object:id())
            or "nothing"
        print(string.format("[sandbox] %s fired %d at %.1f %.1f %.1f, hit %s", player:name(), weapon, x, y, z, hit))
    end
)

dlmp.add_event_handler("player_weapon_reload", dlmp.root, function(player, weapon)
    print(string.format("[sandbox] %s reloads %d", player:name(), weapon))
end)

-- A real mode weighs repeats and picks a sanction (`player:kick`); the sandbox only shows them.
dlmp.add_event_handler("player_suspicion", dlmp.root, function(player, class, value, limit)
    print(string.format("[sandbox] suspicion: %s %s (%.1f, limit %.1f)", player:name(), class, value, limit))
end)

dlmp.add_event_handler("player_state_change", dlmp.root, function(player, state, previous)
    print(string.format("[sandbox] %s: %s -> %s", player:name(), previous, state))
end)

dlmp.add_event_handler("player_interior_change", dlmp.root, function(player, interior, previous)
    print(string.format("[sandbox] %s: interior %d -> %d", player:name(), previous, interior))
end)

dlmp.add_event_handler("player_stealth_kill", dlmp.root, function(player, victim)
    print(string.format("[sandbox] %s stealth-kills %s", player:name(), victim:name()))
end)

local MOVEMENT_KEYS = { forward = true, backward = true, left = true, right = true }
dlmp.add_event_handler("player_key_change", dlmp.root, function(player, key, pressed)
    if not MOVEMENT_KEYS[key] then
        print(string.format("[sandbox] %s: key %s %s", player:name(), key, pressed and "down" or "up"))
    end
end)
