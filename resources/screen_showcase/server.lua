-- The screen showcase: a basketball scoreboard with the race's board, a TV with the news, and a scoreboard and a large
-- TV with the views of cameras at Pershing Square in world 0. The pages are client files of the resource; the script sends them
-- snapshots with dlmp.send_screen and places the cameras with dlmp.set_screen_camera, and every player's client draws
-- them on the surfaces.

local SQUARE = { x = 1479.0, y = -1650.0, z = 13.6 }
-- North of the board, facing south: at midday the sun lights the north faces of the board and the TV.
local ENTRANCE = { x = 1479.0, y = -1618.0, z = 14.05, heading = 180 }

-- A scoreboard is 21 m wide: the city camera's stands 24 m west of the board's, by the yellow walls of the square.
local BOARD_SPACING = 24.0
-- In front of the board's scoreboard and over its top, looking at the entrance and the TV beside it; and high over the
-- square, looking north over downtown.
local SQUARE_CAMERA = { x = 1479.0, y = -1638.0, z = 28.0, look_x = 1479.0, look_y = -1618.0, look_z = 14.0 }
local CITY_CAMERA = { x = 1479.0, y = -1720.0, z = 110.0, look_x = 1479.0, look_y = -1450.0, look_z = 30.0, fov = 60 }
-- No player of the showcase is in this world: its camera renders for nobody.
local AWAY_WORLD = 1

local leader = "Nobody yet"
local laps = 0
local seconds = 0

local function send_board()
    assert(dlmp.send_screen("scoreboard", "board", {
        title = "Pershing Square Grand Prix",
        leader = leader,
        laps = laps,
    }))
end

dlmp.add_event_handler("resource_start", dlmp.resource_root, function()
    -- A scoreboard of the basketball courts of Las Venturas: this one alone shows the board in place of its face.
    local board = assert(dlmp.create_object({ model = 7617, x = SQUARE.x, y = SQUARE.y, z = SQUARE.z }))
    assert(board:set_texture("scoreboardvgn_256", "scoreboard"))
    -- On the paving between the entrance and the fountain, its screen to the entrance.
    assert(dlmp.create_object({ model = 1429, x = SQUARE.x - 4.5, y = SQUARE.y + 27, z = 13.31, rz = 180 }))
    -- A TV four times its size across the paving shows the square's camera, a scoreboard beside the board's the city's.
    local square = assert(dlmp.create_object({
        model = 1792,
        x = SQUARE.x + 5,
        y = SQUARE.y + 24,
        z = 13.31,
        rz = 180,
        scale = 4,
    }))
    assert(square:set_texture("cj_tv_screen", "square"))
    local city = assert(dlmp.create_object({ model = 7617, x = SQUARE.x - BOARD_SPACING, y = SQUARE.y, z = SQUARE.z }))
    assert(city:set_texture("scoreboardvgn_256", "city"))
    assert(dlmp.set_screen_camera("square", SQUARE_CAMERA))
    assert(dlmp.set_screen_camera("city", CITY_CAMERA))
    send_board()
    assert(dlmp.send_screen("news", "headline", { text = "Screens arrive in San Andreas" }))
    -- The race clock of the board, once a second: a snapshot that has not reached a player yet gives way to the newer
    -- one.
    dlmp.set_timer(1000, 0, function()
        seconds = seconds + 1
        local time = string.format("%02d:%02d", seconds // 60 % 60, seconds % 60)
        assert(dlmp.send_screen("scoreboard", "clock", { time = time }))
    end)
end)

-- /lead <name>: the board shows the player of that name in the lead and one lap more.
dlmp.add_command_handler("lead", function(player, name)
    if not name or name == "" then
        player:send_message("Usage: /lead <name>")
        return true
    end
    leader = name
    laps = laps + 1
    send_board()
    player:send_message("The board shows " .. name .. " in the lead.")
    return true
end)

-- /headline <text>: every TV with the news shows the headline.
dlmp.add_command_handler("headline", function(player, ...)
    local text = table.concat({ ... }, " ")
    if text == "" then
        player:send_message("Usage: /headline <text>")
        return true
    end
    assert(dlmp.send_screen("news", "headline", { text = text }))
    player:send_message("The news shows the headline.")
    return true
end)

-- /camera here: the square's camera takes the player's view, in the player's world and interior; /camera back puts it
-- over the scoreboards again.
dlmp.add_command_handler("camera", function(player, where)
    if where == "back" then
        assert(dlmp.set_screen_camera("square", SQUARE_CAMERA))
        player:send_message("The square's camera is back over the scoreboards.")
        return true
    end
    if where ~= "here" then
        player:send_message("Usage: /camera here|back")
        return true
    end
    local x, y, z = player:position()
    local fx, fy, fz = player:camera_front()
    if fx == 0 and fy == 0 and fz == 0 then
        player:send_message("Look around first.")
        return true
    end
    local ok, err = dlmp.set_screen_camera("square", {
        x = x,
        y = y,
        z = z + 0.7,
        look_x = x + fx * 10,
        look_y = y + fy * 10,
        look_z = z + 0.7 + fz * 10,
        virtual_world = player:virtual_world(),
        interior = player:interior(),
    })
    player:send_message(ok and "The square's camera has your view." or ("No camera: " .. tostring(err)))
    return true
end)

-- /citycam off: the city camera goes to a world no player of the showcase is in, and its scoreboard shows its own face;
-- /citycam on brings it back.
dlmp.add_command_handler("citycam", function(player, state)
    if state ~= "on" and state ~= "off" then
        player:send_message("Usage: /citycam on|off")
        return true
    end
    local camera = {}
    for k, v in pairs(CITY_CAMERA) do
        camera[k] = v
    end
    camera.virtual_world = state == "off" and AWAY_WORLD or 0
    assert(dlmp.set_screen_camera("city", camera))
    player:send_message("The city camera is " .. state .. ".")
    return true
end)

dlmp.add_command_handler("screens", function(player)
    local world = player:virtual_world() or 0
    assert(player:set_virtual_world(0))
    -- Side by side: players who come at once do not stand in each other.
    local ok, err = player:teleport({
        x = ENTRANCE.x + player:id() % 8 * 1.5,
        y = ENTRANCE.y,
        z = ENTRANCE.z,
        heading = ENTRANCE.heading,
        interior = 0,
    })
    if not ok then
        player:set_virtual_world(world)
        player:send_message("The screens are out of reach now: " .. tostring(err))
    end
    return true
end)
