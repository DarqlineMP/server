-- /vgravity <x> <y> <z> gives the caller's vehicle a gravity of its own (0 0 -0.008 is the game's); /vgravity stick
-- keeps it pulled against the surface under its wheels, so it drives up walls and across ceilings; /vgravity reset lets
-- it follow the gravity of its world again.
local target_vehicle = require("own_vehicles").target_vehicle
local report = require("util").report

local PULL = 0.008
local STICK_INTERVAL_MS = 100
-- A turn of the vehicle smaller than this (the cosine of about a degree) changes nothing worth sending.
local SAME_WAY = 0.9998

-- The vehicles kept against the surface they drive on, by id: `{ vehicle, x, y, z }`, the unit vector it is pulled along.
local sticking = {}
local timer

-- The unit vector out of the vehicle's roof.
local function up_of(vehicle)
    local pitch, roll, heading = vehicle:rotation()
    if not heading then
        return nil
    end
    local p, r, h = math.rad(pitch), math.rad(roll), math.rad(heading)
    return math.cos(h) * math.sin(r) + math.sin(h) * math.sin(p) * math.cos(r),
        math.sin(h) * math.sin(r) - math.cos(h) * math.sin(p) * math.cos(r),
        math.cos(p) * math.cos(r)
end

local function on_ground(vehicle)
    for _, touching in ipairs(vehicle:wheels_on_ground() or {}) do
        if touching then
            return true
        end
    end
    return false
end

local function step(id, stuck)
    local x, y, z = up_of(stuck.vehicle)
    if not x then
        sticking[id] = nil
        return
    end
    -- In the air it goes on falling the way it did.
    if stuck.x and (not on_ground(stuck.vehicle) or -(x * stuck.x + y * stuck.y + z * stuck.z) > SAME_WAY) then
        return
    end
    if dlmp.set_vehicle_gravity(stuck.vehicle, -x * PULL, -y * PULL, -z * PULL) then
        stuck.x, stuck.y, stuck.z = -x, -y, -z
    end
end

local function stick_all()
    for id, stuck in pairs(sticking) do
        step(id, stuck)
    end
    if not next(sticking) then
        timer:cancel()
        timer = nil
    end
end

dlmp.add_command_handler("vgravity", function(player, x, y, z)
    local vehicle = target_vehicle(player)
    if not vehicle then
        return true
    end
    if x == "stick" then
        sticking[vehicle:id()] = { vehicle = vehicle }
        step(vehicle:id(), sticking[vehicle:id()])
        timer = timer or dlmp.set_timer(STICK_INTERVAL_MS, 0, stick_all)
        return true
    end
    local gx, gy, gz = tonumber(x), tonumber(y), tonumber(z)
    if x ~= "reset" and not (gx and gy and gz) then
        player:send_message("usage: /vgravity <x> <y> <z> | /vgravity stick | /vgravity reset")
        return true
    end
    sticking[vehicle:id()] = nil
    if x == "reset" then
        report(player, dlmp.set_vehicle_gravity(vehicle, nil))
    else
        report(player, dlmp.set_vehicle_gravity(vehicle, gx, gy, gz))
    end
    return true
end)
