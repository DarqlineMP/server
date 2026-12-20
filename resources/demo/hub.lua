-- The hub: where a player starts and what /hub returns to. Its menu leads to the featured city, the activities, the
-- garage and the help. The operator picks the featured city with the console command `featured <ls|sf|lv>`.

local report = require("util").report
local spawn = require("spawn")
local activity = require("activity")
local garage = require("garage")
local route = require("route")
local heist = require("heist")
local store = require("store")
local score = require("score")

local HELP = table.concat({
    "The hub menu is where everything starts; /hub brings you back here from anywhere.",
    "City: walk out into the featured city. /city explores the other cities.",
    "Garage: take a vehicle into the city. You own one at a time; come back for a new one.",
    "Time trial: drive the city's route against the clock, any time.",
    "Group race: wait for other players here, then start together in the same car.",
    "Intercept: now and then a marked van appears. Deliver it through its points, or stop its driver.",
    "Heist: a job of its own, alone in a world of its own; the map's rules run it.",
    "Hold P for the score of the session. Best times, wins and completions stay with your profile.",
}, "\n")

local open_menu

-- The hub and its menu: /hub, and the way back from an activity that ends on its own.
local function go_home(player)
    local ok, err = spawn.to_hub(player)
    if ok then
        open_menu(player)
    else
        report(player, ok, err)
    end
end

local function records(player)
    local city = spawn.featured()
    local same = store.same(player)
    store.top(city.id, function(rows)
        local who = same()
        if not who then
            return
        end
        store.stats(who, function(stats)
            who = same()
            if not who then
                return
            end
            local table_rows = {}
            for i, row in ipairs(rows or {}) do
                table_rows[i] = { i, row.name, score.format_time(row.best_ms) }
            end
            local own = "Join through the launcher to keep records"
            if stats then
                own = string.format("Your wins: %d, completions: %d", stats.wins, stats.completions)
            end
            table_rows[#table_rows + 1] = { "", own, "" }
            report(
                who,
                dlmp.show_dialog(who, {
                    kind = "table",
                    title = city.name .. " route: best times",
                    columns = { { title = "#", align = "right" }, "Name", { title = "Time", align = "right" } },
                    rows = table_rows,
                    button1 = "Close",
                }, function() end)
            )
        end)
    end)
end

local function leave_for_city(player)
    local city = spawn.featured()
    local ok, err = spawn.to_city(player, city)
    if ok then
        player:send_message(city.name .. ": you respawn here. /hub returns to the hub.")
    else
        report(player, ok, err)
    end
end

local function take_vehicle(player, model)
    local city = spawn.featured()
    activity.leave(player, "moved")
    local points = spawn.vehicle_points(city)
    local entry, err = garage.take(player, model, points[math.random(#points)])
    if entry then
        spawn.set_city(player, city)
        player:send_message(entry.name .. ": yours until you take another one in the hub.")
    else
        report(player, nil, err)
    end
end

local function on_select(player, name)
    if not spawn.in_hub(player) then
        return
    end
    if name == "city" then
        leave_for_city(player)
    elseif name == "trial" then
        report(player, route.trial(player))
    elseif name == "race" then
        local result, err = route.toggle_race(player)
        if result == "joined" then
            player:send_message("You are in the group race: stay in the hub until it starts.")
        elseif result == "left" then
            player:send_message("You left the group race.")
        else
            report(player, nil, err)
        end
    elseif name == "heist" then
        report(player, heist.start(player, go_home))
    elseif name == "records" then
        records(player)
    elseif name == "help" then
        report(player, dlmp.show_dialog(player, { title = "Freeroam", text = HELP, button1 = "Close" }, function() end))
    else
        local model = math.tointeger(tonumber(name:match("^car:(%d+)$")))
        if model then
            take_vehicle(player, model)
        end
    end
end

function open_menu(player)
    local city = spawn.featured()
    local vehicles = {}
    for i, entry in ipairs(garage.MODELS) do
        vehicles[i] = {
            name = "car:" .. entry.model,
            label = entry.name,
            description = "Drive it out into " .. city.name .. ". It replaces the vehicle you took before.",
        }
    end
    local spec = {
        title = "Freeroam hub",
        items = {
            { name = "city", label = "Go to " .. city.name, description = "Leave the hub on foot." },
            {
                name = "activities",
                label = "Activities",
                items = {
                    {
                        name = "trial",
                        label = "Time trial",
                        value = city.name,
                        description = "The city's route against the clock, in the vehicle of your last garage choice.",
                    },
                    {
                        name = "race",
                        label = "Group race",
                        value = city.name,
                        description = "Join or leave the next race: same car for everyone, starts 30 s after the first racer joins.",
                    },
                    {
                        name = "heist",
                        label = "Heist",
                        description = "Get into the yard, grab the bag and get it to the drop before time runs out.",
                    },
                    { name = "records", label = "Records", description = "The best times of the city's route." },
                },
            },
            { name = "garage", label = "Garage", items = vehicles },
            { name = "help", label = "Help" },
        },
    }
    report(
        player,
        dlmp.show_menu(player, spec, {
            on_select = on_select,
            on_close = function(who)
                who:send_message("/hub opens the menu again.")
            end,
        })
    )
end

dlmp.add_event_handler("player_connect", dlmp.root, function(player)
    if spawn.in_hub(player) then
        open_menu(player)
    end
end)

dlmp.add_command_handler("hub", function(player)
    go_home(player)
    return true
end)

dlmp.add_console_command("featured", function(id)
    local city = spawn.city(id)
    if not city then
        print("usage: featured <ls|sf|lv>")
        return false
    end
    spawn.set_featured(city)
    for _, player in ipairs(dlmp.players()) do
        if spawn.in_hub(player) then
            open_menu(player)
        end
    end
    dlmp.add_notification(dlmp.root, { text = "Featured city: " .. city.name })
    print("featured: " .. city.name)
end)
