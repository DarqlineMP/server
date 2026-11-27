-- /raid puts a police roadblock 25 m ahead of the caller: two cars across the road with their sirens on and a driver
-- in each, four officers behind them aiming at the caller. /raid again builds it anew where the caller is now;
-- /raid clear takes it away.

local made = { vehicles = {}, actors = {} }

local AHEAD = 25.0
local CARS = {
    { side = -3.2, turn = 110 },
    { side = 3.2, turn = -110 },
}
local OFFICERS = {
    { model = 280, weapon = 31, side = -4.5 },
    { model = 281, weapon = 25, side = -1.5 },
    { model = 285, weapon = 29, side = 1.5 },
    { model = 280, weapon = 24, side = 4.5 },
}

local function clear()
    for _, actor in ipairs(made.actors) do
        dlmp.destroy_actor(actor)
    end
    for _, vehicle in ipairs(made.vehicles) do
        dlmp.destroy_vehicle(vehicle)
    end
    made = { vehicles = {}, actors = {} }
end

-- The point `ahead` units forward and `side` units to the right of the caller.
local function place(x, y, rad, ahead, side)
    return x - math.sin(rad) * ahead + math.cos(rad) * side, y + math.cos(rad) * ahead + math.sin(rad) * side
end

local function build(player)
    local x, y, z = player:position()
    local heading = player:heading() or 0
    local rad = math.rad(heading)
    local world, interior = player:virtual_world(), player:interior()
    for _, car in ipairs(CARS) do
        local cx, cy = place(x, y, rad, AHEAD, car.side)
        local vehicle, err = dlmp.create_vehicle({
            model = 596,
            x = cx,
            y = cy,
            z = z,
            heading = (heading + car.turn) % 360,
            color1 = 0,
            color2 = 1,
            virtual_world = world,
            interior = interior,
        })
        if not vehicle then
            return false, err
        end
        made.vehicles[#made.vehicles + 1] = vehicle
        dlmp.set_vehicle_lights(vehicle, true)
        dlmp.set_vehicle_siren(vehicle, true)
        local driver = dlmp.create_actor({
            model = 280,
            variant = 1,
            x = cx,
            y = cy,
            z = z,
            on_ground = true,
            virtual_world = world,
            interior = interior,
        })
        if driver then
            made.actors[#made.actors + 1] = driver
            driver:put_in_vehicle(vehicle, 0)
        end
    end
    for _, officer in ipairs(OFFICERS) do
        local ox, oy = place(x, y, rad, AHEAD + 3.0, officer.side)
        local actor, err = dlmp.create_actor({
            model = officer.model,
            variant = 1,
            x = ox,
            y = oy,
            z = z,
            heading = (heading + 180) % 360,
            -- The caller's height 28 m away: the ground there may be higher or lower.
            on_ground = true,
            virtual_world = world,
            interior = interior,
        })
        if not actor then
            return false, err
        end
        made.actors[#made.actors + 1] = actor
        actor:set_weapon(officer.weapon)
        actor:aim_at(player)
    end
    return true
end

dlmp.add_command_handler("raid", function(player, what)
    clear()
    if what == "clear" then
        player:send_message("raid: cleared")
        return true
    end
    local ok, err = build(player)
    if not ok then
        clear()
    end
    player:send_message(ok and "raid: roadblock ahead" or ("raid: " .. tostring(err)))
    return true
end)
