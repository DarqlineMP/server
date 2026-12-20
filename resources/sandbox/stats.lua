-- What the caller can read about itself: position, frame readers and its tallies of shots, throws, kills, deaths and
-- damage dealt.

-- Per-player tallies by id: reset on connect and dropped on disconnect (ids are reused).
local shots_fired = {}
local grenades_thrown = {}
local kills = {}
local deaths = {}
local damage_dealt = {}
local TALLIES = { shots_fired, grenades_thrown, kills, deaths, damage_dealt }

local function bump(tally, player, by)
    local id = player:id()
    tally[id] = (tally[id] or 0) + (by or 1)
end

dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    for _, tally in ipairs(TALLIES) do
        tally[player:id()] = 0
    end
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    for _, tally in ipairs(TALLIES) do
        tally[player:id()] = nil
    end
end)

dlmp.add_event_handler("player_weapon_fire", dlmp.root, function(player)
    bump(shots_fired, player)
end)

dlmp.add_event_handler("player_projectile_create", dlmp.root, function(player)
    bump(grenades_thrown, player)
end)

-- The attacker is nil for environmental damage (fall, drowning).
dlmp.add_event_handler("player_damage", dlmp.root, function(_victim, attacker, _weapon, _body_part, amount)
    if attacker then
        bump(damage_dealt, attacker, amount)
    end
end)

-- The killer is nil for an unattributed death, e.g. a fall.
dlmp.add_event_handler("player_death", dlmp.root, function(player, killer)
    bump(deaths, player)
    if killer then
        bump(kills, killer)
    end
end)

dlmp.add_command_handler("where", function(player)
    local x, y, z = player:position()
    if x then
        local district, city = dlmp.zone_name(x, y, z)
        local zone = district and string.format(" (%s, %s)", district, city) or ""
        player:send_message(string.format("pos: %.1f, %.1f, %.1f%s", x, y, z, zone))
    end
    return true
end)

dlmp.add_command_handler("pinfo", function(player)
    local vx, vy, vz = player:velocity()
    local fx, fy, fz = player:camera_front()
    local target = player:target()
    player:send_message(
        string.format(
            "%s, ping %s, speed %.1f, front %.2f %.2f %.2f, ducked %s, ground %s, keys %s, target %s",
            player:state(),
            tostring(player:ping()),
            math.sqrt(vx * vx + vy * vy + vz * vz),
            fx,
            fy,
            fz,
            tostring(player:is_ducked()),
            tostring(player:is_on_ground()),
            table.concat(player:keys() or {}, "+"),
            target and target:name() or "none"
        )
    )
    return true
end)

dlmp.add_command_handler("mystats", function(player)
    local id = player:id()
    local shots = shots_fired[id] or 0
    local grenades = grenades_thrown[id] or 0
    local held = player:armed()
    local desc
    if held then
        desc = string.format("weapon %d (slot %d) clip %d/%d", held.weapon, held.slot, held.clip, held.total)
    else
        desc = "unarmed"
    end
    player:send_message(string.format("shots fired: %d - grenades thrown: %d - %s", shots, grenades, desc))
    player:send_message(
        string.format(
            "kills: %d - deaths: %d - damage dealt: %.0f",
            kills[id] or 0,
            deaths[id] or 0,
            damage_dealt[id] or 0
        )
    )
    local model, variant = player:skin()
    player:send_message(
        string.format(
            "heading %.0f - skin %d/%d - wanted %d - world %d - interior %d - walk %d - fight %d",
            player:heading(),
            model,
            variant,
            player:wanted(),
            player:virtual_world(),
            player:interior(),
            player:walking_style(),
            player:fighting_style()
        )
    )
    return true
end)
