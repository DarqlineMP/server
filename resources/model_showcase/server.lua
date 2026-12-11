-- The model showcase: maps/showcase.toml places every exhibit in world 0. A map places objects of resource models
-- itself; vehicles and actors of resource models it marks with points (`roadster`, `courier`), and this script creates
-- them there.

local map

local function create_roadster(point)
    local car = assert(dlmp.create_vehicle({
        model = assert(dlmp.get_model("roadster")),
        x = point.x,
        y = point.y,
        z = point.z,
        heading = point.heading,
        color1 = tonumber(point.attrs.color1),
        color2 = tonumber(point.attrs.color2),
    }))
    if point.attrs.paintjob then
        assert(dlmp.set_vehicle_paintjob(car, tonumber(point.attrs.paintjob)))
    end
end

local function create_courier(point)
    local actor = assert(dlmp.create_actor({
        model = assert(dlmp.get_model("courier")),
        x = point.x,
        y = point.y,
        z = point.z,
        heading = point.heading,
        on_ground = true,
    }))
    -- The image takes the place of the glb's `jacket` material on this actor only, and the effect glows over it.
    if point.attrs.jacket then
        assert(actor:set_texture("jacket", point.attrs.jacket))
        assert(actor:set_effect("jacket", "pulse"))
    end
end

-- A van of the game whose adverts wear the sticker: the effect has no model, so only this van draws it.
local function create_van(point)
    local van = assert(dlmp.create_vehicle({
        model = 414,
        x = point.x,
        y = point.y,
        z = point.z,
        heading = point.heading,
    }))
    assert(van:set_effect("mule92adverts256", "van_sticker"))
end

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    map = assert(dlmp.load_map("showcase"))
    for _, point in ipairs(map:points("roadster")) do
        create_roadster(point)
    end
    for _, point in ipairs(map:points("courier")) do
        create_courier(point)
    end
    for _, point in ipairs(map:points("van")) do
        create_van(point)
    end
    -- The windmill is seen from across the airport; its map object has a stream_distance that reaches as far.
    assert(dlmp.set_model_draw_distance(assert(dlmp.get_model("windmill")), 600))
end)

dlmp.add_command_handler("windmill", function(player)
    local windmill = assert(map:object("windmill"))
    local broken = not windmill:is_broken()
    assert(windmill:set_broken(broken))
    player:send_message(broken and "The windmill breaks." or "The windmill stands again.")
    return true
end)

-- The game's own barrels and hydrants for this player alone, or the showcase's again; the other players keep theirs.
-- The lantern's hours for every player: all day, or its own 20:00 to 06:00 again.
local lantern_all_day = false
dlmp.add_command_handler("lantern", function(player)
    local lantern = assert(dlmp.get_model("lantern"))
    lantern_all_day = not lantern_all_day
    if lantern_all_day then
        assert(dlmp.set_model_hours(lantern, 0, 24))
    else
        assert(dlmp.reset_model_hours(lantern))
    end
    player:send_message(lantern_all_day and "The lantern shows all day." or "The lantern shows from 20:00 to 06:00.")
    return true
end)

-- The game's street lamps for every player: fixed where they stand, so cars no longer knock them down, or the game's
-- again.
local STREET_LAMPS = { 1226, 1290, 1297 }
local lamps_fixed = false
dlmp.add_command_handler("lamps", function(player)
    lamps_fixed = not lamps_fixed
    for _, model in ipairs(STREET_LAMPS) do
        if lamps_fixed then
            assert(dlmp.set_model_physics(model, { fixed = true }))
        else
            assert(dlmp.reset_model_physics(model))
        end
    end
    player:send_message(
        lamps_fixed and "The street lamps stand whatever hits them." or "Cars knock the street lamps down again."
    )
    return true
end)

-- The game's surface `wood_solid` for every player: bullets pass it and leave no mark, or the game's again. The target's
-- wall takes it from `surfaces` in resource.toml, and so does every solid wooden thing of the map.
local planks_open = false
dlmp.add_command_handler("planks", function(player)
    if planks_open then
        assert(dlmp.reset_surface("wood_solid"))
    else
        assert(dlmp.set_surface("wood_solid", { shoot_through = true, bullet_effect = "none" }))
    end
    planks_open = not planks_open
    player:send_message(
        planks_open and "Bullets pass solid wood and leave no mark." or "Solid wood stops bullets and splinters again."
    )
    return true
end)

-- The effects of the game models and of the pulse for every player, moving over two seconds: the hydrants stop glowing
-- and the pulse flares, the see-through boxes turn solid and the blue ones red, and back.
local faded = false
dlmp.add_command_handler("fade", function(player)
    faded = not faded
    assert(dlmp.set_effect("hydrant_glow", { glow = { strength = faded and 0 or 3 } }, 2000))
    assert(dlmp.set_effect("pulse", { glow = { strength = faded and 8 or 2 } }, 2000))
    assert(dlmp.set_effect("ghost_boxes", { opacity = faded and 1 or 0.35 }, 2000))
    assert(dlmp.set_effect("blue_boxes", { tint = faded and { 3, 0.6, 0.4, 1 } or { 0.4, 0.8, 3, 1 } }, 2000))
    player:send_message(faded and "The effects fade over two seconds." or "The effects come back over two seconds.")
    return true
end)

-- The one gun box takes the pulse, the see-through effect, the fast belt, and its model's belt again.
local CRATE_EFFECTS = { "pulse", "ghost", "fast_belt", false }
local crate_effect = #CRATE_EFFECTS
dlmp.add_command_handler("crate", function(player)
    crate_effect = crate_effect % #CRATE_EFFECTS + 1
    local effect = CRATE_EFFECTS[crate_effect]
    assert(assert(map:object("effect-crate")):set_effect("crate_b", effect or nil))
    player:send_message("The crate draws " .. (effect or "its model's belt") .. ".")
    return true
end)

dlmp.add_command_handler("classic", function(player)
    local showcase, err = player:is_replacement_shown(1225)
    assert(showcase ~= nil, err)
    assert(player:show_replacement(1225, not showcase))
    assert(player:show_retexture(1211, "firehydrant_yell", not showcase))
    player:send_message(
        showcase and "You see the game's barrels and hydrants." or "You see the showcase's drums and hydrants."
    )
    return true
end)

-- Dusk over the whole map for this player alone, or the game's light again. The effect `dusk` has no model, which
-- `show_retexture` names with nil.
dlmp.add_command_handler("dusk", function(player)
    local dusk, err = player:is_retexture_shown(nil, "*")
    assert(dusk ~= nil, err)
    assert(player:show_retexture(nil, "*", not dusk))
    player:send_message(dusk and "You see the map in the game's light." or "Dusk falls over the map for you alone.")
    return true
end)

dlmp.add_command_handler("showcase", function(player)
    local p = map:points("entrance")[1]
    -- The map is loaded in world 0; a refused teleport puts the player back in its own world.
    local world = player:virtual_world() or 0
    assert(player:set_virtual_world(0))
    local ok, err = player:teleport({ x = p.x, y = p.y, z = p.z, heading = p.heading, interior = 0 })
    if not ok then
        player:set_virtual_world(world)
        player:send_message("The showcase is out of reach now: " .. tostring(err))
    end
    return true
end)
