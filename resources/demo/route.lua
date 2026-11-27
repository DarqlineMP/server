-- Routes: one chain of checkpoints per city, the map's checkpoint templates with `attrs.route` (the city) and
-- `attrs.step` (the order). A time trial is always open to one player in the vehicle of its garage choice; the group
-- race gathers players in a lobby and starts them together on the city's start grid in the same model. Both run in a vehicle of their own,
-- which goes when the run ends, and count as one activity of the player.

local world = require("world")
local spawn = require("spawn")
local activity = require("activity")
local garage = require("garage")
local store = require("store")
local score = require("score")

local M = {}

local TRIAL, RACE = "time trial", "group race"
local READY_MS = 3000
local TIME_LIMIT_MS = 8 * 60 * 1000
local LOBBY_MS = 30000
local RACE_MODEL = 560
local TRIAL_POINTS = 10
-- Points by place in a group race; later places get the last value.
local RACE_POINTS = { 25, 15, 10, 5 }
-- The next checkpoint on the runner's radar and map; the finish is the flag icon.
local BLIP_COLOR, BLIP_SIZE, FINISH_ICON = 0xFFC850, 1.25, 53

-- city id -> the ids of its checkpoint templates, in order.
local routes = {}
-- player id -> its run: { city, step, vehicle, checkpoint, blip, timer, clock, race }. `clock.started_ms` is the start
-- time.
local runs = {}
-- The lobby of the next race: { city, members = { Player, ... }, timer }. It stays until its timer, also when everyone
-- leaves, so joining and leaving cannot announce a new lobby to everybody again and again.
local lobby
-- The race under way: { city, running, finished, started_ms }.
local race

local function status(player, text)
    dlmp.set_status_line(player, activity.STATUS_SLOT, { label = "Route", text = text })
end

local function clear_checkpoint(run)
    if run.checkpoint then
        dlmp.destroy_checkpoint(run.checkpoint)
        run.checkpoint = nil
    end
    if run.blip then
        dlmp.destroy_blip(run.blip)
        run.blip = nil
    end
end

local function release(player, run)
    runs[player:id()] = nil
    if run.timer then
        run.timer:cancel()
    end
    clear_checkpoint(run)
    dlmp.destroy_vehicle(run.vehicle)
    dlmp.clear_status_line(player, activity.STATUS_SLOT)
    dlmp.hide_countdown(player)
    if run.race then
        run.race.running = run.race.running - 1
        if run.race.running == 0 and race == run.race then
            race = nil
        end
    end
end

local LEFT = { death = "The route is over: you died.", timeout = "The route is over: out of time." }

local function leave(player, reason)
    local run = runs[player:id()]
    if run then
        release(player, run)
        if reason ~= "disconnect" then
            player:send_message(LEFT[reason] or "You left the route.")
        end
    end
end

local function give(player, run)
    local steps = routes[run.city.id]
    local id = steps[run.step]
    local at = assert(world.map:checkpoint(id))
    run.checkpoint = world.map:give_checkpoint(id, player)
    run.blip = dlmp.create_blip({
        player = player,
        x = at.x,
        y = at.y,
        z = at.z,
        color = BLIP_COLOR,
        size = BLIP_SIZE,
        icon = run.step == #steps and FINISH_ICON or nil,
    })
    status(player, string.format("%s %d/%d", run.city.name, run.step, #steps))
end

-- Seats the player in a frozen vehicle at the point and starts the countdown to the start.
local function begin(player, city, point, model, clock)
    local vehicle, err = garage.drive(player, model, point)
    if not vehicle then
        return nil, err
    end
    dlmp.set_vehicle_frozen(vehicle, true)
    local run = { city = city, step = 0, vehicle = vehicle, clock = clock }
    runs[player:id()] = run
    status(player, "get ready")
    dlmp.show_countdown(player, { duration_ms = READY_MS, label = "Get ready" })
    return run
end

local function go(player, run)
    dlmp.set_vehicle_frozen(run.vehicle, false)
    run.step = 1
    give(player, run)
    dlmp.show_countdown(player, { duration_ms = TIME_LIMIT_MS, label = run.city.name .. " route" })
    run.timer = dlmp.set_timer(TIME_LIMIT_MS, 1, function()
        activity.leave(player, "timeout")
    end)
end

local function stamp(clock)
    store.now(function(ms)
        clock.started_ms = ms
    end)
end

local PLACES = { "1st", "2nd", "3rd" }

local function finish(player, run)
    local city, clock = run.city, run.clock
    local place
    if run.race then
        run.race.finished = run.race.finished + 1
        place = run.race.finished
    end
    release(player, run)
    activity.clear(player)
    local same, identity = store.same(player), store.identity(player)
    store.now(function(ms)
        local who = same()
        local elapsed = ms and clock.started_ms and ms - clock.started_ms
        if elapsed and elapsed <= 0 then
            elapsed = nil -- the storage's clock was set back during the run
        end
        local improved = store.finish(identity, city.id, elapsed, who)
        if place == 1 then
            store.win(identity)
        end
        if not who then
            return
        end
        local result = elapsed and score.format_time(elapsed) or "no time"
        score.add_points(who, place and RACE_POINTS[math.min(place, #RACE_POINTS)] or TRIAL_POINTS)
        if elapsed then
            score.add_time(who, elapsed)
        end
        if improved then
            result = result .. ", your new best"
        end
        local title = "Finished"
        if place then
            title = (PLACES[place] or (place .. "th")) .. " place"
            if place == 1 then
                local text = string.format("%s won the %s race", who:name(), city.name)
                dlmp.add_notification(dlmp.root, { text = text })
            end
        end
        dlmp.show_announcement(who, { title = title, subtitle = result, duration_ms = 5000 })
        who:send_message(string.format("%s route: %s. /hub returns to the hub.", city.name, result))
    end)
end

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    local steps = {}
    for _, checkpoint in ipairs(world.map:checkpoints()) do
        local route = checkpoint.attrs.route
        if route then
            steps[route] = steps[route] or {}
            table.insert(steps[route], checkpoint)
        end
    end
    for route, list in pairs(steps) do
        assert(spawn.city(route), "the freeroam map has a route in the unknown city " .. route)
        table.sort(list, function(a, b)
            return a.attrs.step < b.attrs.step
        end)
        routes[route] = {}
        for i, checkpoint in ipairs(list) do
            routes[route][i] = checkpoint.id
        end
    end
    for _, id in ipairs({ "ls", "sf", "lv" }) do
        assert(routes[id], "the freeroam map has no route in " .. spawn.city(id).name)
    end
end)

dlmp.add_event_handler("checkpoint_enter", dlmp.root, function(player, checkpoint)
    local run = runs[player:id()]
    if not run or not run.checkpoint or run.checkpoint:id() ~= checkpoint:id() then
        return
    end
    -- On foot or in another vehicle the checkpoint does not count: a race is run in the same model by everyone.
    local vehicle = player:vehicle()
    if not vehicle or vehicle:id() ~= run.vehicle:id() then
        player:send_message("Drive the route's vehicle through the checkpoint.")
        return
    end
    clear_checkpoint(run)
    if run.step < #routes[run.city.id] then
        run.step = run.step + 1
        give(player, run)
    else
        finish(player, run)
    end
end)

dlmp.add_event_handler("player_death", dlmp.root, function(player)
    local name = activity.of(player)
    if name == TRIAL or name == RACE then
        activity.leave(player, "death")
    end
end)

--- Starts a time trial of the featured city for the player. Fails with `nil, err`.
function M.trial(player)
    local city = spawn.featured()
    local ok, err = activity.join(player, TRIAL, leave)
    if not ok then
        return nil, err
    end
    local clock = {}
    local run
    run, err = begin(player, city, spawn.grid(city)[1], garage.model_of(player), clock)
    if not run then
        activity.clear(player)
        return nil, err
    end
    run.timer = dlmp.set_timer(READY_MS, 1, function()
        stamp(clock)
        go(player, run)
    end)
    return true
end

local function leave_lobby(player)
    for i, member in ipairs(lobby.members) do
        if member:id() == player:id() then
            table.remove(lobby.members, i)
            break
        end
    end
end

local function start_race()
    local members, city = lobby.members, lobby.city
    lobby = nil
    for _, player in ipairs(members) do
        activity.clear(player)
    end
    if #members < 2 then
        for _, player in ipairs(members) do
            player:send_message("The group race needs two players.")
        end
        return
    end
    local started = { city = city, running = 0, finished = 0 }
    local racers = {}
    for index, player in ipairs(members) do
        local run, err
        if activity.join(player, RACE, leave) then
            run, err = begin(player, city, spawn.grid(city)[index], RACE_MODEL, started)
        end
        if run then
            run.race = started
            started.running = started.running + 1
            racers[#racers + 1] = { player = player, run = run }
            run.timer = dlmp.set_timer(READY_MS, 1, function()
                go(player, run)
            end)
        else
            activity.clear(player)
            player:send_message("error: " .. tostring(err))
        end
    end
    if #racers == 0 then
        return
    end
    race = started
    dlmp.set_timer(READY_MS, 1, function()
        stamp(started)
    end)
end

--- The lobby as `{ city, count }`, or nil; and whether a race is under way.
function M.lobby()
    return lobby and { city = lobby.city, count = #lobby.members }
end

function M.racing()
    return race ~= nil
end

--- Whether the player waits in the lobby.
function M.in_lobby(player)
    return lobby ~= nil and activity.of(player) == RACE
end

--- Puts the player into the lobby of the next group race, opening it in the featured city if there is none, or takes
--- the player out of it. Returns "joined" or "left", or `nil, err`.
function M.toggle_race(player)
    if M.in_lobby(player) then
        activity.leave(player, "quit")
        return "left"
    end
    if race then
        return nil, "a race is under way, wait for its finish"
    end
    if lobby and #lobby.members >= #spawn.grid(lobby.city) then
        return nil, "the race is full"
    end
    local ok, err = activity.join(player, RACE, leave_lobby)
    if not ok then
        return nil, err
    end
    if not lobby then
        lobby = { city = spawn.featured(), members = {}, timer = dlmp.set_timer(LOBBY_MS, 1, start_race) }
        local text = string.format("Group race in %s starts in 30 s: join in the hub", lobby.city.name)
        dlmp.add_notification(dlmp.root, { text = text })
    end
    table.insert(lobby.members, player)
    return "joined"
end

return M
