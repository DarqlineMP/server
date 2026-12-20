-- Vehicles: spawning, state toggles, health, damage and damage-proofing, doors, repair, seating, transform and colors,
-- jacking and the respawn of a blown-up sandbox vehicle.

local own = require("own_vehicles")
local current_vehicle, target_vehicle = own.current_vehicle, own.target_vehicle
local report = require("util").report

-- How long a blown-up vehicle stays a wreck before the sandbox respawns it.
local RESPAWN_DELAY_MS = 10000

-- A vehicle blew up: tell the player credited with it, and bring it back at its
-- spawn point after a short wait. A vehicle destroyed meanwhile simply stays gone.
dlmp.add_event_handler("vehicle_death", dlmp.resource_root, function(vehicle, _cause, killer)
    if killer then
        killer:send_message(string.format("You blew up vehicle %d", vehicle:id()))
    end
    dlmp.set_timer(RESPAWN_DELAY_MS, 1, function()
        dlmp.respawn_vehicle(vehicle)
    end)
end)

local function damage_summary(status)
    return string.format(
        "panels %s doors %s lights %s wheels %s",
        table.concat(status.panels, ","),
        table.concat(status.doors, ","),
        table.concat(status.lights, ","),
        table.concat(status.wheels, ",")
    )
end

dlmp.add_event_handler("vehicle_damage", dlmp.resource_root, function(vehicle, player)
    local status = vehicle:damage_status()
    if status then
        print(string.format("vehicle %d damaged (player %d): %s", vehicle:id(), player:id(), damage_summary(status)))
    end
end)

-- A name with spaces is typed with `_` in place of each one: a word after it is a color, so a non-number there or a
-- word too many is refused rather than read as the default or dropped.
dlmp.add_command_handler("veh", function(player, model, color1, color2, extra)
    if not model or (color1 and not tonumber(color1)) or (color2 and not tonumber(color2)) or extra then
        player:send_message("usage: /veh <model 400..611 or name, _ for spaces> [color1] [color2]")
        return true
    end
    local m, err = dlmp.find_vehicle_model(model)
    if not m then
        player:send_message("veh: " .. err)
        return true
    end
    local x, y, z = player:position()
    if not x then
        return true
    end
    own.destroy("vehicle", player)
    local vehicle, err = dlmp.create_vehicle({
        model = m,
        x = x + 4.0,
        y = y,
        z = z + 0.5,
        color1 = tonumber(color1) or 1,
        color2 = tonumber(color2) or 1,
    })
    if vehicle then
        own.keep("vehicle", player, vehicle)
        player:send_message(string.format("vehicle %d (model %d) spawned", vehicle:id(), m))
    else
        player:send_message("veh: " .. tostring(err))
    end
    return true
end)

dlmp.add_command_handler("vhp", function(player, value)
    local hp = tonumber(value)
    local vehicle = current_vehicle(player)
    if not hp then
        player:send_message("usage: /vhp <0..100000> (1000 = full, below 250 burns)")
    elseif vehicle then
        report(player, dlmp.set_vehicle_health(vehicle, hp))
    end
    return true
end)

-- Toggles one param of the player's vehicle: /engine, /lights, /lock (the driver's K and L do the first two). The core never
-- starts an engine by itself and the sandbox leaves it to the driver (K); a gamemode that wants it started on entry
-- calls dlmp.set_vehicle_engine from player_enter_vehicle.
local function toggle_param(name, read, set)
    dlmp.add_command_handler(name, function(player)
        local vehicle = current_vehicle(player)
        if vehicle then
            report(player, set(vehicle, not read(vehicle)))
        end
        return true
    end)
end
toggle_param("engine", function(v)
    return v:engine()
end, dlmp.set_vehicle_engine)
toggle_param("lights", function(v)
    return v:lights()
end, dlmp.set_vehicle_lights)
toggle_param("lock", function(v)
    return v:is_locked()
end, dlmp.set_vehicle_locked)
-- /alarm sounds the alarm until switched off; /siren switches the siren of a vehicle that has one (its driver does
-- too, with a short horn press); /hassiren gives the vehicle a siren or takes it away.
toggle_param("alarm", function(v)
    return v:alarm()
end, dlmp.set_vehicle_alarm)
toggle_param("siren", function(v)
    return v:siren()
end, dlmp.set_vehicle_siren)
toggle_param("hassiren", function(v)
    return v:has_siren()
end, dlmp.set_vehicle_has_siren)

-- /taxilight switches a taxi's light.
toggle_param("taxilight", function(v)
    return v:taxi_light()
end, dlmp.set_vehicle_taxi_light)

-- /vgear lowers or raises the landing gear of a plane whose gear retracts, with or without a pilot; /vturret aims the
-- turret of a vehicle without a driver; /vpart moves the moving part of a vehicle without a driver (0 at rest .. 1).
dlmp.add_command_handler("vgear", function(player, id)
    local vehicle = target_vehicle(player, id)
    if vehicle then
        local down, err = vehicle:is_landing_gear_down()
        if down == nil then
            report(player, nil, err)
        else
            report(player, dlmp.set_vehicle_landing_gear_down(vehicle, not down))
        end
    end
    return true
end)

dlmp.add_command_handler("vturret", function(player, yaw, pitch, id)
    local y, p = tonumber(yaw), tonumber(pitch)
    if not (y and p) then
        player:send_message("usage: /vturret <yaw degrees, + turns left> <pitch degrees, + up> [vehicle id]")
        return true
    end
    local vehicle = target_vehicle(player, id)
    if vehicle then
        report(player, dlmp.set_vehicle_turret(vehicle, y, p))
    end
    return true
end)

dlmp.add_command_handler("vpart", function(player, position, id)
    local p = tonumber(position)
    if not p then
        player:send_message("usage: /vpart <0..1> [vehicle id]")
        return true
    end
    local vehicle = target_vehicle(player, id)
    if vehicle then
        report(player, dlmp.set_vehicle_moving_part(vehicle, p))
    end
    return true
end)

dlmp.add_event_handler("vehicle_syncer", dlmp.resource_root, function(vehicle, syncer, previous)
    print(
        string.format(
            "vehicle %d syncer %s (was %s)",
            vehicle:id(),
            syncer and syncer:name() or "none",
            previous and previous:name() or "none"
        )
    )
end)

-- Server-wide switch for taking a vehicle from its driver (F at the driver door); on by default.
dlmp.add_command_handler("jacking", function(player)
    local on = not dlmp.vehicle_jacking()
    dlmp.set_vehicle_jacking(on)
    player:send_message("jacking " .. (on and "on" or "off"))
    return true
end)

dlmp.add_event_handler("player_exit_vehicle", dlmp.root, function(player, _, _, jacker)
    if jacker then
        player:send_message(jacker:name() .. " took your vehicle")
    end
end)

dlmp.add_command_handler("door", function(player, door)
    local vehicle = current_vehicle(player)
    if not door then
        player:send_message("usage: /door <bonnet|boot|front_left|front_right|rear_left|rear_right>")
    elseif vehicle then
        local ok, open = pcall(vehicle.door, vehicle, door)
        if ok then
            report(player, dlmp.set_vehicle_door(vehicle, door, not open))
        else
            player:send_message("door: " .. tostring(open))
        end
    end
    return true
end)

dlmp.add_command_handler("fix", function(player)
    local vehicle = current_vehicle(player)
    if vehicle then
        report(player, dlmp.repair_vehicle(vehicle))
    end
    return true
end)

-- Transform, freeze and colors. Each acts on the vehicle you sit in, or on vehicle [id] (see
-- own_vehicles.target_vehicle): /vtp <x> <y> <z> moves it, /vbring puts it next to you, /flip rights it, /vpush
-- <m/s> drives it forward, /vspin <rad/s> spins it, /vfreeze holds it or lets it go, /vcolor <c1> <c2> repaints it,
-- /vmodel <model> gives it another model in place, /vinfo shows its state.

-- Seats the player in a vehicle by id (default: the one it spawned with /veh), at the wheel unless a seat is given.
dlmp.add_command_handler("enter", function(player, id, seat)
    local vehicle = target_vehicle(player, id)
    if vehicle then
        report(player, dlmp.put_player_in_vehicle(player, vehicle, tonumber(seat) or 0))
    end
    return true
end)

dlmp.add_command_handler("vtp", function(player, x, y, z, id)
    local px, py, pz = tonumber(x), tonumber(y), tonumber(z)
    if not (px and py and pz) then
        player:send_message("usage: /vtp <x> <y> <z> [vehicle id]")
        return true
    end
    local vehicle = target_vehicle(player, id)
    if vehicle then
        report(player, dlmp.set_vehicle_position(vehicle, px, py, pz))
    end
    return true
end)

dlmp.add_command_handler("vbring", function(player, id)
    local vehicle = target_vehicle(player, id)
    local x, y, z = player:position()
    if vehicle and x then
        report(player, dlmp.set_vehicle_position(vehicle, x + 4.0, y, z + 0.5))
    end
    return true
end)

dlmp.add_command_handler("flip", function(player, id)
    local vehicle = target_vehicle(player, id)
    if vehicle then
        local heading, err = vehicle:heading()
        if heading then
            report(player, dlmp.set_vehicle_rotation(vehicle, 0.0, 0.0, heading))
        else
            report(player, nil, err)
        end
    end
    return true
end)

-- /vroof puts the vehicle on its roof.
dlmp.add_command_handler("vroof", function(player, id)
    local vehicle = target_vehicle(player, id)
    if vehicle then
        local heading, err = vehicle:heading()
        if heading then
            report(player, dlmp.set_vehicle_rotation(vehicle, 0.0, 180.0, heading))
        else
            report(player, nil, err)
        end
    end
    return true
end)

-- /vproof makes the vehicle damage-proof, or takes that off.
dlmp.add_command_handler("vproof", function(player, id)
    local vehicle = target_vehicle(player, id)
    if vehicle then
        local proof = not vehicle:is_damage_proof()
        local ok, err = dlmp.set_vehicle_damage_proof(vehicle, proof)
        if ok then
            player:send_message(string.format("vehicle %d damage-proof: %s", vehicle:id(), tostring(proof)))
        else
            report(player, ok, err)
        end
    end
    return true
end)

dlmp.add_command_handler("vpush", function(player, speed, id)
    local v = tonumber(speed)
    if not v then
        player:send_message("usage: /vpush <m/s> [vehicle id]")
        return true
    end
    local vehicle = target_vehicle(player, id)
    if vehicle then
        local heading, err = vehicle:heading()
        if heading then
            -- Heading 0 faces +y, 90 faces -x.
            local h = math.rad(heading)
            report(player, dlmp.set_vehicle_velocity(vehicle, -math.sin(h) * v, math.cos(h) * v, 0.0))
        else
            report(player, nil, err)
        end
    end
    return true
end)

dlmp.add_command_handler("vspin", function(player, speed, id)
    local v = tonumber(speed)
    if not v then
        player:send_message("usage: /vspin <rad/s> [vehicle id]")
        return true
    end
    local vehicle = target_vehicle(player, id)
    if vehicle then
        report(player, dlmp.set_vehicle_turn_velocity(vehicle, 0.0, 0.0, v))
    end
    return true
end)

dlmp.add_command_handler("vfreeze", function(player, id)
    local vehicle = target_vehicle(player, id)
    if vehicle then
        report(player, dlmp.set_vehicle_frozen(vehicle, not vehicle:is_frozen()))
    end
    return true
end)

dlmp.add_command_handler("vcolor", function(player, color1, color2, id)
    local c1, c2 = tonumber(color1), tonumber(color2)
    if not (c1 and c2) then
        player:send_message("usage: /vcolor <0..127> <0..127> [vehicle id]")
        return true
    end
    local vehicle = target_vehicle(player, id)
    if vehicle then
        report(player, dlmp.set_vehicle_colors(vehicle, math.floor(c1), math.floor(c2)))
    end
    return true
end)

dlmp.add_command_handler("vmodel", function(player, model, id)
    local m = tonumber(model)
    if not m then
        player:send_message("usage: /vmodel <model> [vehicle id]")
        return true
    end
    local vehicle = target_vehicle(player, id)
    if vehicle then
        report(player, dlmp.set_vehicle_model(vehicle, math.floor(m)))
    end
    return true
end)

-- /vextras <extras|none> [vehicle id]: shows other extras, such as "2,4" or "none".
dlmp.add_command_handler("vextras", function(player, list, id)
    local usage = "usage: /vextras <extra,extra|none> [vehicle id]"
    if not list then
        player:send_message(usage)
        return true
    end
    local extras = {}
    if list ~= "none" then
        for item in (list .. ","):gmatch("([^,]*),") do
            local digit = item:match("^[1-9]$")
            if not digit or #extras == 2 then
                player:send_message(usage)
                return true
            end
            extras[#extras + 1] = tonumber(digit)
        end
    end
    local vehicle = target_vehicle(player, id)
    if vehicle then
        report(player, dlmp.set_vehicle_variant(vehicle, extras))
    end
    return true
end)

dlmp.add_command_handler("vinfo", function(player, id)
    local vehicle = target_vehicle(player, id)
    if not vehicle then
        return true
    end
    local x, y, z = vehicle:position()
    local pitch, roll, heading = vehicle:rotation()
    local vx, vy, vz = vehicle:velocity()
    local c1, c2 = vehicle:colors()
    local extras = vehicle:variant() or {}
    local last = vehicle:last_driver()
    player:send_message(
        string.format(
            "vehicle %d: pos %.1f %.1f %.1f, pitch %.0f roll %.0f heading %.0f, %.1f m/s, colors %d/%d",
            vehicle:id(),
            x,
            y,
            z,
            pitch,
            roll,
            heading,
            math.sqrt(vx * vx + vy * vy + vz * vz),
            c1,
            c2
        )
    )
    player:send_message(
        string.format(
            "frozen %s, %d seated, last driver %s, extras %s",
            tostring(vehicle:is_frozen()),
            vehicle:occupant_count(),
            last and last:name() or "none",
            #extras > 0 and table.concat(extras, ",") or "none"
        )
    )
    -- Each reader fails for a vehicle without that part.
    local down = vehicle:is_landing_gear_down()
    local yaw, pitch = vehicle:turret()
    local part = vehicle:moving_part()
    player:send_message(
        string.format(
            "landing gear %s, turret %s, moving part %s",
            down == nil and "none" or (down and "down" or "up"),
            yaw and string.format("%.1f %.1f", yaw, pitch) or "none",
            part and string.format("%.2f", part) or "none"
        )
    )
    return true
end)

dlmp.add_event_handler("vehicle_respawn", dlmp.resource_root, function(vehicle)
    print(string.format("vehicle %d respawned", vehicle:id()))
end)

-- /vdmg [vehicle id] tells the health and damage of the vehicle, the one the player sits in or spawned by default.
dlmp.add_command_handler("vdmg", function(player, id)
    local vehicle = target_vehicle(player, id)
    if vehicle then
        local status = vehicle:damage_status()
        local hp = vehicle:health()
        if status and hp then
            player:send_message(
                string.format(
                    "vehicle %d health %.0f%s, %s",
                    vehicle:id(),
                    hp,
                    vehicle:is_damage_proof() and " (damage-proof)" or "",
                    damage_summary(status)
                )
            )
        end
    end
    return true
end)

-- Bursts every tyre, smashes every light and takes the bonnet off, keeping the rest of the damage.
dlmp.add_command_handler("wreckparts", function(player)
    local vehicle = current_vehicle(player)
    local status = vehicle and vehicle:damage_status()
    if status then
        status.wheels = { 1, 1, 1, 1 }
        status.lights = { 1, 1, 1, 1 }
        status.doors[1] = 4
        report(player, dlmp.set_vehicle_damage_status(vehicle, status))
    end
    return true
end)
