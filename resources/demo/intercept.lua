-- The intercept: a marked van appears in the featured city and must be driven through a sequence of the city's points.
-- Whoever sits at its wheel at the last point wins; the wheel changes hands when the driver dies or gets out. Getting
-- into the van, or damaging its driver, makes a player a participant. The operator starts it with the console command
-- `intercept`, and it starts on its own every 8 to 12 minutes while enough players roam the world.

local spawn = require("spawn")
local activity = require("activity")
local store = require("store")
local score = require("score")

local M = {}

local NAME = "intercept"
local VAN_MODEL = 428
local DELIVERIES = 3
local DURATION_MS = 6 * 60 * 1000
local AUTO_MIN_PLAYERS = 3
local AUTO_MIN_MINUTES, AUTO_MAX_MINUTES = 8, 12
local CHECKPOINT_RADIUS = 10.0
local DELIVERY_POINTS, STOP_POINTS = 30, 20
local COLOR = 0xFFC850
-- On the radar and the map: the van is a large pulsing dot wherever it is, its delivery point the flag icon.
local VAN_BLIP_SIZE, TARGET_BLIP_SIZE, TARGET_ICON = 1.5, 1.25, 53

-- The running event: { city, van, van_marker, van_blip, target_marker, target_blip, targets = { point, ... }, step,
-- driver = <player id>, checkpoint, participants = { [player id] = Player }, timer }.
local event
local auto_timer

local function tell(text)
    for _, player in pairs(event.participants) do
        player:send_message(text)
    end
end

local function status(player)
    local text = string.format("delivery %d/%d", event.step, #event.targets)
    dlmp.set_status_line(player, activity.STATUS_SLOT, { label = "Intercept", text = text })
end

local function clear_driver()
    if event.checkpoint then
        dlmp.destroy_checkpoint(event.checkpoint)
        event.checkpoint = nil
    end
    event.driver = nil
end

-- Gives the driver the checkpoint of the current delivery point.
local function show_target(driver)
    local target, after = event.targets[event.step], event.targets[event.step + 1]
    event.checkpoint = dlmp.create_checkpoint({
        player = driver,
        x = target.x,
        y = target.y,
        z = target.z,
        kind = after and "race" or "race_finish",
        next_x = after and after.x,
        next_y = after and after.y,
        next_z = after and after.z,
        radius = CHECKPOINT_RADIUS,
        color = COLOR,
    })
end

local function leave(player, reason)
    local id = player:id()
    event.participants[id] = nil
    dlmp.clear_status_line(player, activity.STATUS_SLOT)
    if event.driver == id then
        clear_driver()
        if reason == "moved" or reason == "quit" then
            dlmp.remove_player_from_vehicle(player)
        end
    end
end

local function join(player)
    if event.participants[player:id()] then
        return true
    end
    if not activity.join(player, NAME, leave) then
        return false
    end
    event.participants[player:id()] = player
    status(player)
    player:send_message("You are in the intercept: drive the marked van through its points, or stop it.")
    return true
end

local function schedule()
    if auto_timer then
        auto_timer:cancel()
    end
    local minutes = math.random(AUTO_MIN_MINUTES, AUTO_MAX_MINUTES)
    auto_timer = dlmp.set_timer(minutes * 60 * 1000, 1, function()
        auto_timer = nil
        local roaming = 0
        for _, player in ipairs(dlmp.players()) do
            if player:is_spawned() and not spawn.in_hub(player) and not activity.of(player) then
                roaming = roaming + 1
            end
        end
        if event or roaming < AUTO_MIN_PLAYERS or not M.start() then
            schedule()
        end
    end)
end

local function finish(text)
    event.timer:cancel()
    clear_driver()
    for _, player in pairs(event.participants) do
        activity.clear(player)
        dlmp.clear_status_line(player, activity.STATUS_SLOT)
    end
    dlmp.destroy_objective_marker(event.van_marker)
    dlmp.destroy_objective_marker(event.target_marker)
    dlmp.destroy_blip(event.van_blip)
    dlmp.destroy_blip(event.target_blip)
    dlmp.destroy_vehicle(event.van)
    event = nil
    dlmp.add_notification(dlmp.root, { text = text, color = COLOR })
    schedule()
end

local function reward(player, points)
    score.add_points(player, points)
    store.win(store.identity(player))
end

local function is_van(vehicle)
    return event ~= nil and vehicle:id() == event.van:id()
end

--- Starts the event in the featured city. Fails with `nil, err` while one runs or the van cannot be created.
function M.start()
    if event then
        return nil, "an intercept is running"
    end
    local city = spawn.featured()
    local points = spawn.side_points(city)
    for i = #points, 2, -1 do
        local j = math.random(i)
        points[i], points[j] = points[j], points[i]
    end
    local origins = spawn.vehicle_points(city)
    local origin = origins[math.random(#origins)]
    local van, err = dlmp.create_vehicle({
        model = VAN_MODEL,
        x = origin.x,
        y = origin.y,
        z = origin.z,
        heading = origin.heading,
    })
    if not van then
        return nil, err
    end
    local targets = {}
    for i = 1, math.min(DELIVERIES, #points) do
        targets[i] = points[i]
    end
    local first = targets[1]
    event = {
        city = city,
        van = van,
        targets = targets,
        step = 1,
        participants = {},
        van_marker = dlmp.create_objective_marker({
            attach_vehicle = van,
            icon = "target",
            text = "Intercept",
            color = COLOR,
        }),
        van_blip = dlmp.create_blip({ attach_vehicle = van, color = COLOR, size = VAN_BLIP_SIZE, pulse = true }),
        target_blip = dlmp.create_blip({
            x = first.x,
            y = first.y,
            z = first.z,
            color = COLOR,
            size = TARGET_BLIP_SIZE,
            icon = TARGET_ICON,
        }),
        target_marker = dlmp.create_objective_marker({
            x = first.x,
            y = first.y,
            z = first.z,
            icon = "flag",
            text = "Delivery",
            color = COLOR,
        }),
        timer = dlmp.set_timer(DURATION_MS, 1, function()
            finish("Intercept: time is up, nobody delivered the van")
        end),
    }
    dlmp.show_announcement(dlmp.root, {
        title = "Intercept",
        subtitle = "A marked van waits in " .. city.name .. ": deliver it or stop it",
        color = COLOR,
        duration_ms = 6000,
    })
    return true
end

--- Ends the running event without a winner. Fails with `nil, err` when none runs.
function M.stop()
    if not event then
        return nil, "no intercept is running"
    end
    finish("Intercept: called off")
    return true
end

-- A player in a route cannot take a seat of the van.
dlmp.add_event_handler("vehicle_start_enter", dlmp.resource_root, function(vehicle, player)
    if is_van(vehicle) and not event.participants[player:id()] and activity.of(player) then
        player:send_message("Finish your " .. activity.of(player) .. " first.")
        return false
    end
end)

dlmp.add_event_handler("player_enter_vehicle", dlmp.root, function(player, vehicle, seat)
    if not is_van(vehicle) or not join(player) then
        return
    end
    if seat == 0 then
        clear_driver()
        event.driver = player:id()
        show_target(player)
        tell(player:name() .. " drives the van")
    end
end)

-- Also raised for the seat a death frees.
dlmp.add_event_handler("player_exit_vehicle", dlmp.root, function(player, vehicle)
    if is_van(vehicle) and event.driver == player:id() then
        clear_driver()
        tell("The van has no driver")
    end
end)

-- A dead participant is out of the event; getting into the van again, or another hit on its driver, brings it back.
dlmp.add_event_handler("player_death", dlmp.root, function(player)
    if event and event.participants[player:id()] then
        activity.leave(player, "death")
    end
end)

dlmp.add_event_handler("player_damage", dlmp.root, function(victim, attacker)
    if event and attacker and event.driver == victim:id() then
        join(attacker)
    end
end)

dlmp.add_event_handler("checkpoint_enter", dlmp.root, function(player, checkpoint)
    if not event or not event.checkpoint or event.checkpoint:id() ~= checkpoint:id() then
        return
    end
    local vehicle = player:vehicle()
    if event.driver ~= player:id() or not vehicle or not is_van(vehicle) then
        return
    end
    dlmp.destroy_checkpoint(event.checkpoint)
    event.checkpoint = nil
    if event.step == #event.targets then
        reward(player, DELIVERY_POINTS)
        finish(string.format("Intercept: %s delivered the van", player:name()))
        return
    end
    event.step = event.step + 1
    local target = event.targets[event.step]
    event.target_marker:set_position(target.x, target.y, target.z)
    event.target_blip:set_position(target.x, target.y, target.z)
    show_target(player)
    for _, participant in pairs(event.participants) do
        status(participant)
    end
end)

dlmp.add_event_handler("vehicle_death", dlmp.resource_root, function(vehicle, _cause, killer)
    if not is_van(vehicle) then
        return
    end
    if killer and killer:id() ~= event.driver and join(killer) then
        reward(killer, STOP_POINTS)
        finish(string.format("Intercept: %s stopped the van", killer:name()))
    else
        finish("Intercept: the van is destroyed")
    end
end)

dlmp.add_event_handler("resource_start", dlmp.resource_root, schedule)

dlmp.add_console_command("intercept", function(action)
    local ok, err
    if action == "stop" then
        ok, err = M.stop()
    elseif action == nil then
        ok, err = M.start()
    else
        print("usage: intercept [stop]")
        return false
    end
    print(ok and "intercept: done" or ("intercept: refused: " .. tostring(err)))
    return ok == true
end)

return M
