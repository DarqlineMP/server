-- The garage of the hub: a player owns one vehicle of the resource at a time. Taking a model replaces the previous
-- vehicle, a wreck stays a wreck until the player takes a vehicle again, and the vehicle goes when its owner leaves.

local spawn = require("spawn")

local M = {}

M.MODELS = {
    { model = 560, name = "Sultan" },
    { model = 411, name = "Infernus" },
    { model = 429, name = "Banshee" },
    { model = 402, name = "Buffalo" },
    { model = 579, name = "Huntley" },
    { model = 522, name = "NRG-500" },
    { model = 468, name = "Sanchez" },
}

-- By player id: the vehicle the player owns, and the model it last took.
local vehicles = {}
local models = {}

local function offered(model)
    for _, entry in ipairs(M.MODELS) do
        if entry.model == model then
            return entry
        end
    end
end

--- The model the player last took, or the first of the garage.
function M.model_of(player)
    return models[player:id()] or M.MODELS[1].model
end

--- Creates a vehicle at a point of the map and seats the player at its wheel, moving the player there first. Returns
--- the vehicle, or `nil, err` with nothing left behind.
function M.drive(player, model, point)
    local ok, err = spawn.move(player, point)
    if not ok then
        return nil, err
    end
    local vehicle
    vehicle, err = dlmp.create_vehicle({
        model = model,
        x = point.x,
        y = point.y,
        z = point.z,
        heading = point.heading,
        interior = point.interior,
    })
    if not vehicle then
        return nil, err
    end
    ok, err = dlmp.put_player_in_vehicle(player, vehicle, 0)
    if not ok then
        dlmp.destroy_vehicle(vehicle)
        return nil, err
    end
    dlmp.set_vehicle_engine(vehicle, true)
    return vehicle
end

local function release(id)
    if vehicles[id] then
        dlmp.destroy_vehicle(vehicles[id])
        vehicles[id] = nil
    end
end

--- Replaces the player's vehicle with a new one of `model` at the point and seats the player in it.
function M.take(player, model, point)
    local entry = offered(model)
    if not entry then
        return nil, "the garage has no such vehicle"
    end
    local id = player:id()
    release(id)
    local vehicle, err = M.drive(player, model, point)
    if not vehicle then
        return nil, err
    end
    vehicles[id], models[id] = vehicle, model
    return entry
end

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    release(player:id())
    models[player:id()] = nil
end)

return M
