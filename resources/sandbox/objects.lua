local own = require("own_vehicles")
local report = require("util").report

-- Objects: /obj plate | lift | slide | spin | flag | target | cover | chain | pad | put <model> | break <id> | fix |
-- scale <id> <scale> | look <id> <slot> <RRGGBB|-|off> [<model> [<model_slot>]] | shift <id> <dx> <dy> <dz> |
-- move <id> <dx> <dy> <dz> <ms> | col <id> on|off | grid <model> <count> | clear.
-- What it made goes with the resource too.
local made_objects = {}

local function make_object(spec)
    local object, err = dlmp.create_object(spec)
    if object then
        made_objects[#made_objects + 1] = object
    end
    return object, err
end

local object_scenes = {
    -- A floor in the air: walk off or /tp onto it.
    plate = function(_, x, y, z)
        return make_object({ model = 3095, x = x, y = y, z = z + 8 })
    end,
    lift = function(_, x, y, z)
        local plate, err = make_object({ model = 3095, x = x, y = y, z = z - 1.6 })
        if plate then
            plate:move(x, y, z + 8, 8000)
        end
        return plate, err
    end,
    slide = function(_, x, y, z)
        local plate, err = make_object({ model = 3095, x = x, y = y, z = z - 1.6 })
        if plate then
            plate:move(x + 15, y, z - 1.6, 10000)
        end
        return plate, err
    end,
    -- Turns in place: a gate on its hinge.
    spin = function(_, x, y, z)
        local gate, err = make_object({ model = 971, x = x + 6, y = y, z = z + 1 })
        if gate then
            gate:move(x + 6, y, z + 1, 4000, 0, 0, 90)
        end
        return gate, err
    end,
    flag = function(player)
        return make_object({ model = 2780, attach_to = player, x = 0, y = -0.3, z = 1.2 })
    end,
    -- A barrel to shoot at, 8 m ahead at chest height: a hit names it to the shooter and breaks it.
    target = function(player, x, y, z)
        local heading = math.rad(player:heading() or 0)
        return make_object({ model = 1225, x = x - math.sin(heading) * 8, y = y + math.cos(heading) * 8, z = z + 0.6 })
    end,
    -- Any model 8 m ahead on the ground.
    put = function(player, x, y, z, model)
        local heading = math.rad(player:heading() or 0)
        return make_object({
            model = tonumber(model) or 0,
            x = x - math.sin(heading) * 8,
            y = y + math.cos(heading) * 8,
            z = z - 1,
        })
    end,
    -- On the head bone: it follows the head through every animation.
    hat = function(player)
        return make_object({ model = 2052, attach_to = player, bone = "head", x = 0.1, ry = 90 })
    end,
    -- In the right hand.
    bat = function(player)
        return make_object({ model = 2045, attach_to = player, bone = "right_hand" })
    end,
    -- On the back.
    pack = function(player)
        return make_object({ model = 1550, attach_to = player, bone = "spine", y = -0.2 })
    end,
    -- On the vehicle the player sits in or spawned last.
    cover = function(player)
        local vehicle = player:vehicle() or own.get("vehicle", player)
        if not vehicle then
            return nil, "get in a vehicle or spawn one first"
        end
        return make_object({ model = 1225, attach_to = vehicle, z = 1.2 })
    end,
    -- A stack hanging on its first object: removing it takes the whole chain.
    chain = function(_, x, y, z)
        local base, err = make_object({ model = 1225, x = x + 3, y = y, z = z })
        if base then
            local middle = make_object({ model = 1225, attach_to = base, z = 1.2 })
            make_object({ model = 1225, attach_to = middle, z = 1.2 })
        end
        return base, err
    end,
    -- A floor far above the map; the player lands on it.
    pad = function(player, x, y, z)
        local plate, err = make_object({ model = 3095, x = x, y = y, z = z + 200 })
        if plate then
            player:teleport({ x = x, y = y, z = z + 202 })
        end
        return plate, err
    end,
}

dlmp.add_command_handler("obj", function(player, name, arg, value, ...)
    if name == "clear" then
        for _, object in ipairs(made_objects) do
            dlmp.destroy_object(object)
        end
        made_objects = {}
        return true
    end
    -- Whole again: every sandbox object that is broken.
    if name == "fix" then
        for _, object in ipairs(made_objects) do
            if object:is_broken() then
                object:set_broken(false)
            end
        end
        return true
    end
    if name == "scale" then
        for _, object in ipairs(made_objects) do
            if object:id() == tonumber(arg) then
                report(player, object:set_scale(tonumber(value) or 0))
                return true
            end
        end
        player:send_message("no sandbox object " .. tostring(arg))
        return true
    end
    -- A material look: a hex color ("-" for none), a source model and its slot; "off" gives the model's look back.
    if name == "look" then
        local slot = tonumber(value)
        local color, source, source_slot = ...
        for _, object in ipairs(made_objects) do
            if object:id() == tonumber(arg) then
                local look = nil
                if color ~= "off" then
                    look = { color = color ~= "-" and tonumber(color or "", 16) or nil, model = tonumber(source) }
                    if look.model then
                        look.model_slot = tonumber(source_slot)
                    end
                end
                report(player, object:set_material(math.min(math.max(slot or 255, 0), 255), look))
                return true
            end
        end
        player:send_message("no sandbox object " .. tostring(arg))
        return true
    end
    -- At once by an offset: a move to another place, not a movement.
    if name == "shift" then
        local dy, dz = ...
        for _, object in ipairs(made_objects) do
            if object:id() == tonumber(arg) then
                local x, y, z = object:position()
                report(
                    player,
                    object:set_position(x + (tonumber(value) or 0), y + (tonumber(dy) or 0), z + (tonumber(dz) or 0))
                )
                return true
            end
        end
        player:send_message("no sandbox object " .. tostring(arg))
        return true
    end
    -- Over `ms` by an offset: a movement, as a lift's.
    if name == "move" then
        local dy, dz, ms = ...
        for _, object in ipairs(made_objects) do
            if object:id() == tonumber(arg) then
                local x, y, z = object:position()
                report(
                    player,
                    object:move(
                        x + (tonumber(value) or 0),
                        y + (tonumber(dy) or 0),
                        z + (tonumber(dz) or 0),
                        math.floor(tonumber(ms) or 0)
                    )
                )
                return true
            end
        end
        player:send_message("no sandbox object " .. tostring(arg))
        return true
    end
    if name == "col" then
        if value ~= "on" and value ~= "off" then
            player:send_message("usage: /obj col <id> on|off")
            return true
        end
        for _, object in ipairs(made_objects) do
            if object:id() == tonumber(arg) then
                report(player, object:set_collision(value == "on"))
                return true
            end
        end
        player:send_message("no sandbox object " .. tostring(arg))
        return true
    end
    -- A load test: `value` objects of model `arg` in a square around the player, 2.5 m apart.
    if name == "grid" then
        local x, y, z = player:position()
        local count = math.floor(tonumber(value) or 0)
        local side = math.ceil(math.sqrt(count))
        local made, err = 0, nil
        for i = 0, count - 1 do
            local object
            object, err = make_object({
                model = tonumber(arg) or 0,
                x = x + (i % side - (side - 1) / 2) * 2.5,
                y = y + (i // side - (side - 1) / 2) * 2.5,
                z = z - 1,
            })
            if not object then
                break
            end
            made = made + 1
        end
        player:send_message(string.format("%d objects%s", made, err and (": " .. err) or ""))
        return true
    end
    if name == "model" then
        for _, object in ipairs(made_objects) do
            if object:id() == tonumber(arg) then
                report(player, object:set_model(math.floor(tonumber(value) or 0)))
                return true
            end
        end
        player:send_message("no sandbox object " .. tostring(arg))
        return true
    end
    if name == "break" then
        for _, object in ipairs(made_objects) do
            if object:id() == tonumber(arg) then
                report(player, object:set_broken(true))
                return true
            end
        end
        player:send_message("no sandbox object " .. tostring(arg))
        return true
    end
    local scene = object_scenes[name]
    if not scene then
        player:send_message(
            "usage: /obj plate|lift|slide|spin|flag|target|hat|bat|pack|cover|chain|pad|put <model>|break <id>|model <id> <model>|"
                .. "scale <id> <scale>|look <id> <slot> <RRGGBB|-|off> [<model> [<slot>]]|shift <id> <dx> <dy> <dz>|"
                .. "move <id> <dx> <dy> <dz> <ms>|col <id> on|off|grid <model> <count>|fix|clear"
        )
        return true
    end
    local x, y, z = player:position()
    if x then
        local object, err = scene(player, x, y, z, arg)
        if object then
            local ox, oy, oz = object:position()
            player:send_message(string.format("object %d at %.1f %.1f %.1f", object:id(), ox, oy, oz))
        else
            player:send_message("failed: " .. tostring(err))
        end
    end
    return true
end)

dlmp.add_event_handler("object_move_end", dlmp.resource_root, function(object)
    for _, player in ipairs(dlmp.players()) do
        player:send_message("object " .. object:id() .. " arrived")
    end
end)

-- A hit names the object to the shooter. The mode decides what a hit breaks; the game's own barrel blast is the mode's
-- explosion here.
dlmp.add_event_handler(
    "player_weapon_fire",
    dlmp.root,
    function(player, _weapon, _x, _y, _z, _hit_player, _hit_vehicle, hit_object)
        if not hit_object then
            return
        end
        player:send_message("hit object " .. hit_object:id())
        if hit_object:set_broken(true) then
            player:send_message("broke object " .. hit_object:id())
            if hit_object:model() == 1225 then
                local bx, by, bz = hit_object:position()
                dlmp.create_explosion({ x = bx, y = by, z = bz, type = 9, creator = player })
            end
        end
    end
)
