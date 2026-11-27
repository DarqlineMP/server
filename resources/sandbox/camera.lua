-- Fixed camera shots: /cam <x> <y> <z> <lookx> <looky> <lookz> [ms] fixes the caller's camera, /cam off gives it back.

dlmp.add_command_handler("cam", function(player, x, y, z, lx, ly, lz, ms)
    if x == "off" then
        player:reset_camera()
        return true
    end
    local px, py, pz = tonumber(x), tonumber(y), tonumber(z)
    local tx, ty, tz = tonumber(lx), tonumber(ly), tonumber(lz)
    if not (px and py and pz and tx and ty and tz) then
        player:send_message("usage: /cam <x> <y> <z> <lookx> <looky> <lookz> [ms] | /cam off")
        return true
    end
    local duration = tonumber(ms)
    local ok, err = player:set_camera(px, py, pz, tx, ty, tz, duration and math.floor(duration))
    if not ok then
        player:send_message("cam: " .. tostring(err))
    end
    return true
end)

-- /camtest <1..6> runs ready shots, the first four over one street, the last two far from it; /camtest off ends them.
local CAM_TESTS = {
    { 2510.0, -1650.0, 30.0, 2495.0, -1669.0, 13.5, 0 }, -- at once
    { 2470.0, -1690.0, 25.0, 2495.0, -1669.0, 13.5, 3000 }, -- moving there over 3 s
    { 2495.0, -1640.0, 16.0, 2495.0, -1669.0, 13.5, 1500 }, -- on from the previous shot, 1.5 s
    { 2495.0, -1640.0, 16.0, 2460.0, -1669.0, 15.0, 0 }, -- a second shot in a row, at once
    { 2050.0, 1000.0, 80.0, 2030.0, 1100.0, 20.0, 0 }, -- Las Venturas, about 3 km away
    { 2050.0, 1000.0, 80.0, 2030.0, 1100.0, 20.0, 20000 }, -- flying there over 20 s, the world streaming on the way
}

dlmp.add_command_handler("camtest", function(player, n)
    if n == "off" then
        player:reset_camera()
        return true
    end
    local shot = CAM_TESTS[tonumber(n) or 0]
    if not shot then
        player:send_message("usage: /camtest <1.." .. #CAM_TESTS .. "> | /camtest off")
        return true
    end
    local ok, err = player:set_camera(shot[1], shot[2], shot[3], shot[4], shot[5], shot[6], shot[7])
    if not ok then
        player:send_message("camtest: " .. tostring(err))
    end
    return true
end)
