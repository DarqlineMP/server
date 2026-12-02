-- The DarqlineMP port of deathmatch.pwn. See docs/migration/example.md for what each part replaces.

local WIN_KILLS = 10
local KILL_REWARD = 500
local RESPAWN_MS = 3000
local TOP_ROWS = 256
local INFO = 0x33CCFF
local HEALTH_PICKUP, ARMOR_PICKUP = 1240, 1242

local SPAWNS = {
    { x = 2495.0, y = -1687.0, z = 13.5, heading = 0 },
    { x = 2470.0, y = -1660.0, z = 13.3, heading = 90 },
    { x = 2520.0, y = -1660.0, z = 13.3, heading = 270 },
    { x = 2480.0, y = -1665.0, z = 13.3, heading = 180 },
}
local SKINS = { 105, 106, 107, 270, 271 }

-- Keyed by the handle's id; a handle never acts on a later player who gets the same id.
local kills, deaths = {}, {}
-- What each pickup gives, by its id: a pickup does nothing on its own.
local pickup_effects = {}

local function broadcast(text)
    for _, player in ipairs(dlmp.players()) do
        player:send_message({ { text = text, color = INFO } })
    end
end

local function show_kills(player)
    dlmp.set_status_line(player, 1, { label = "Kills", text = tostring(kills[player:id()] or 0) })
end

local function random_spawn()
    local spot = SPAWNS[math.random(#SPAWNS)]
    return { x = spot.x, y = spot.y, z = spot.z, heading = spot.heading }
end

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    dlmp.set_mode_text("Grove Deathmatch")
    dlmp.freeze_clock(12, 0)
    assert(dlmp.set_spawn_point(random_spawn()))
    local health =
        assert(dlmp.create_pickup({ model = HEALTH_PICKUP, x = 2480.0, y = -1675.0, z = 13.4, respawn_ms = 30000 }))
    local armor =
        assert(dlmp.create_pickup({ model = ARMOR_PICKUP, x = 2510.0, y = -1675.0, z = 13.4, respawn_ms = 30000 }))
    pickup_effects[health:id()] = function(player)
        return player:set_health(100)
    end
    pickup_effects[armor:id()] = function(player)
        return player:set_armor(100)
    end
    assert(dlmp.create_object({ model = 3279, x = 2496.0, y = -1648.0, z = 12.5, rz = 90 }))
    dlmp.set_timer(120000, 0, function()
        broadcast("Type /top to see who is winning.")
    end)
end)

dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    kills[player:id()], deaths[player:id()] = 0, 0
    broadcast(player:name() .. " joined the deathmatch.")
    player:send_message({ { text = "First to 10 kills wins. /kill, /stats and /top.", color = INFO } })
    -- No class selection: the player spawns at once with a random skin.
    local args = random_spawn()
    args.skin = SKINS[math.random(#SKINS)]
    player:spawn(args)
    show_kills(player)
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    kills[player:id()], deaths[player:id()] = nil, nil
end)

-- A spawn starts with full health; armor and weapons are the mode's.
dlmp.add_event_handler("player_spawn", dlmp.root, function(player)
    player:add_armor(50, 50)
    player:clear_weapons()
    player:give_weapon(24, 70)
    player:give_weapon(31, 200, true)
end)

dlmp.add_event_handler("pickup_interact", dlmp.root, function(player, pickup)
    local effect = pickup_effects[pickup:id()]
    if effect and effect(player) then
        dlmp.collect_pickup(pickup)
    end
end)

dlmp.add_event_handler("player_death", dlmp.root, function(player, killer, weapon)
    dlmp.add_kill_feed(dlmp.root, { killer = killer, victim = player, cause = weapon })
    deaths[player:id()] = (deaths[player:id()] or 0) + 1
    local args = random_spawn()
    args.delay_ms = RESPAWN_MS
    player:set_respawn(args)
    if not killer or killer:id() == player:id() then
        return
    end
    local id = killer:id()
    kills[id] = (kills[id] or 0) + 1
    killer:give_money(KILL_REWARD)
    show_kills(killer)
    if kills[id] >= WIN_KILLS then
        dlmp.show_announcement(dlmp.root, { title = killer:name() .. " wins!", duration_ms = 5000 })
        for _, other in ipairs(dlmp.players()) do
            kills[other:id()] = 0
            show_kills(other)
        end
    end
end)

dlmp.add_command_handler("kill", function(player)
    player:set_health(0)
    return true
end)

dlmp.add_command_handler("stats", function(player)
    local id = player:id()
    player:send_message({ { text = ("Kills: %d, deaths: %d"):format(kills[id] or 0, deaths[id] or 0), color = INFO } })
    return true
end)

dlmp.add_command_handler("top", function(player)
    local rows = {}
    for _, other in ipairs(dlmp.players()) do
        rows[#rows + 1] = { other:name(), tostring(kills[other:id()] or 0) }
    end
    table.sort(rows, function(a, b)
        return tonumber(a[2]) > tonumber(b[2])
    end)
    -- A table dialog holds up to 256 rows: show the best.
    for i = #rows, TOP_ROWS + 1, -1 do
        rows[i] = nil
    end
    dlmp.show_dialog(player, {
        kind = "table",
        title = "Kills",
        columns = { "Player", "Kills" },
        rows = rows,
        button1 = "Close",
    }, function() end)
    return true
end)
