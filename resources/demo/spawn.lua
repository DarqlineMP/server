-- Spawn and respawn: a player starts in the hub (the map's `indoor` point), leaves it for a city and respawns in its
-- city; /city explores the other cities, /spawn skips the hub. The operator's featured city is where the hub leads and
-- the activities run.
-- The places are the freeroam map's points: `spawn` ones by `attrs.city`, one of each city with `attrs.main`, and
-- `vehicle_spawn` ones by `attrs.city`, where the activities put vehicles: those with `attrs.grid` (1, 2, ...) are the
-- start grid of the city's route, the others stand apart from it.

local report = require("util").report
local world = require("world")
local activity = require("activity")

local M = {}

local CITIES = {
    { id = "ls", name = "Los Santos" },
    { id = "sf", name = "San Fierro" },
    { id = "lv", name = "Las Venturas" },
}
local DEFAULT_CITY = "ls"
local RESPAWN_DELAY_MS = 5000

-- The starter loadout handed out on every spawn (connect + respawn); the spawn baseline is weaponless, so this is the
-- gamemode-owned init.
local SPAWN_WEAPON, SPAWN_AMMO, SPAWN_ARMOR = 24, 100, 100.0
-- The demo's weapon-skill policy: classic PRO for every class. The server floor is a neutral 0, so a gamemode that wants
-- trained players sets it explicitly.
local PRO_SKILL = 999
local DEFAULT_SKIN, DEFAULT_VARIANT = 9, 1

-- city id -> its spawn points, and its main one; and the hub, the map's indoor point.
local spawns = {}
local mains = {}
-- city id -> its vehicle points off the grid, and its start grid by slot.
local vehicle_points = {}
local grids = {}
local hub
local featured = DEFAULT_CITY
-- By player id: the city the player chose with /city, and whether it stands in the hub.
local city_of = {}
local in_hub = {}

local function city_by_id(id)
    for _, city in ipairs(CITIES) do
        if city.id == id then
            return city
        end
    end
end

local function place_of(point)
    return { x = point.x, y = point.y, z = point.z, heading = point.heading, interior = point.interior }
end

local function random_point(city_id)
    local list = spawns[city_id]
    return list[math.random(#list)]
end

local function spawn_at(player, skin, point)
    local args = place_of(point)
    args.skin, args.variant = skin, DEFAULT_VARIANT
    local ok, err = player:spawn(args)
    if ok then
        dlmp.hide_dialog(player)
        report(player, player:set_walking_style(dlmp.default_walking_style_for_skin(skin)))
    end
    return ok, err
end

-- Moves a player to a point of the map: a spawned one at once, one that has not spawned yet spawns there.
local function place(player, point)
    if player:is_spawned() then
        return player:teleport(place_of(point))
    end
    return spawn_at(player, DEFAULT_SKIN, point)
end

--- The city with this id, or nil.
function M.city(id)
    return city_by_id(id)
end

--- The city the hub leads to and the activities run in.
function M.featured()
    return city_by_id(featured)
end

function M.set_featured(city)
    featured = city.id
end

--- The main point of a city.
function M.main(city)
    return mains[city.id]
end

--- Whether the player stands in the hub.
function M.in_hub(player)
    return in_hub[player:id()] == true
end

-- The hub's menu closes when its player leaves the hub.
local function leave_hub(player)
    if in_hub[player:id()] then
        in_hub[player:id()] = nil
        dlmp.hide_menu(player)
    end
end

--- Moves the player to a point outside the hub, for an activity that keeps the player.
function M.move(player, point)
    local ok, err = place(player, point)
    if ok then
        leave_hub(player)
    end
    return ok, err
end

--- Takes the player out of its activity and into the hub.
function M.to_hub(player)
    activity.leave(player, "moved")
    local ok, err = place(player, hub)
    if ok then
        in_hub[player:id()] = true
    end
    return ok, err
end

--- The city's vehicle points off the start grid: where a garage vehicle and the intercept's van appear.
function M.vehicle_points(city)
    return vehicle_points[city.id]
end

--- The start grid of the city's route, by slot; slot 1 is where a lone runner starts.
function M.grid(city)
    return grids[city.id]
end

--- The points of the city other than its main one.
function M.side_points(city)
    local points = {}
    for _, point in ipairs(spawns[city.id]) do
        if point ~= mains[city.id] then
            points[#points + 1] = point
        end
    end
    return points
end

--- Makes the city the one the player respawns in.
function M.set_city(player, city)
    city_of[player:id()] = city.id
end

--- Takes the player out of its activity and to a random point of the city, where it respawns from then on.
function M.to_city(player, city)
    activity.leave(player, "moved")
    local ok, err = M.move(player, random_point(city.id))
    if ok then
        M.set_city(player, city)
    end
    return ok, err
end

local function go_to_city(player, city)
    local ok, err = M.to_city(player, city)
    if ok then
        player:send_message(city.name .. ": you respawn here. /city changes it, /hub returns to the hub.")
    else
        report(player, ok, err)
    end
end

-- #region city-menu
local function city_menu(player)
    local items = {}
    for i, city in ipairs(CITIES) do
        items[i] = city.name
    end
    local spec = { kind = "list", title = "Choose a city", items = items, button1 = "Go", button2 = "Random" }
    report(
        player,
        dlmp.show_dialog(player, spec, function(who, button, item)
            go_to_city(who, button == 1 and CITIES[item] or CITIES[math.random(#CITIES)])
        end)
    )
end
-- #endregion city-menu

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    for _, point in ipairs(world.map:points("spawn")) do
        local list = spawns[point.attrs.city]
        if not list then
            list = {}
            spawns[point.attrs.city] = list
        end
        list[#list + 1] = point
        if point.attrs.main ~= nil then
            mains[point.attrs.city] = point
        end
    end
    for _, city in ipairs(CITIES) do
        vehicle_points[city.id], grids[city.id] = {}, {}
    end
    for _, point in ipairs(world.map:points("vehicle_spawn")) do
        local city = assert(city_by_id(point.attrs.city), "vehicle point " .. point.id .. " names no city")
        if point.attrs.grid then
            grids[city.id][point.attrs.grid] = point
        else
            table.insert(vehicle_points[city.id], point)
        end
    end
    for _, city in ipairs(CITIES) do
        assert(mains[city.id], "the freeroam map has no main spawn point in " .. city.name)
        assert(#vehicle_points[city.id] > 0, "the freeroam map has no vehicle point in " .. city.name)
        assert(#grids[city.id] >= 2, "the freeroam map has no start grid of two slots in " .. city.name)
    end
    hub = assert(world.map:points("indoor")[1], "the freeroam map has no indoor point")
    assert(dlmp.set_spawn_point(place_of(mains[DEFAULT_CITY])))
end)

-- #region welcome
dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    dlmp.show_announcement(player, { title = "DarqlineMP", subtitle = "Freeroam", duration_ms = 4000 })
    player:send_message({
        { text = "Welcome to ", color = 0xFFFFFF },
        { text = "DarqlineMP", color = 0x6CB4FF },
        { text = ". This is the hub: its menu has the city, the activities and the garage. " },
        { text = "/hub", color = 0xFFC850 },
        { text = " brings you back, " },
        { text = "/city", color = 0xFFC850 },
        { text = " explores." },
    })
    report(player, M.to_hub(player))
end)
-- #endregion welcome

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    city_of[player:id()] = nil
    in_hub[player:id()] = nil
end)

-- /spawn [skin] spawns a player that has not spawned yet at the main point of the featured city instead of the hub,
-- with a chosen skin: the way in for a client that does not use the hub's menu, such as a test bot. Once in-world it
-- is PlayerAlreadySpawned.
dlmp.add_command_handler("spawn", function(player, skin)
    local model = tonumber(skin) or DEFAULT_SKIN
    local ok, err = spawn_at(player, model, mains[featured])
    if ok then
        leave_hub(player)
        player:send_message(string.format("spawning as skin %d...", model))
    else
        player:send_message("error: " .. tostring(err))
    end
    return true
end)

-- #region city-command
-- /city [ls|sf|lv] goes to that city, or opens the menu.
dlmp.add_command_handler("city", function(player, id)
    local city = city_by_id(id)
    if city then
        go_to_city(player, city)
    elseif id then
        player:send_message("usage: /city [ls|sf|lv]")
    else
        city_menu(player)
    end
    return true
end)
-- #endregion city-command

-- A fresh, weaponless player materialized (connect or respawn): arm the starter sidearm + armor. give_weapon lands while
-- the ped is still materializing; add_armor is additive. Weapon skills are gamemode-owned (the server floor is a neutral
-- 0); the demo policy is max skill for every class.
-- #region starter-loadout
dlmp.add_event_handler("player_spawn", dlmp.root, function(player)
    player:give_weapon(SPAWN_WEAPON, SPAWN_AMMO, true)
    player:add_armor(SPAWN_ARMOR, SPAWN_ARMOR)
    for class = 0, 10 do
        player:set_weapon_skill(class, PRO_SKILL)
    end
end)
-- #endregion starter-loadout

-- #region respawn
-- Where and when a death respawns: a random point of the player's city, or of the featured one. The actual respawn rides
-- the client-requested, server-gated pull path.
dlmp.add_event_handler("player_death", dlmp.root, function(player)
    leave_hub(player)
    local args = place_of(random_point(city_of[player:id()] or featured))
    args.delay_ms = RESPAWN_DELAY_MS
    if player:set_respawn(args) then
        player:send_message("Wasted - respawning in 5s")
    end
end)
-- #endregion respawn

return M
