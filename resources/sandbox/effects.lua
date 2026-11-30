-- Effects: /fx <name> [seconds] plays one 4 m ahead of you, until cleared without seconds | on <name> [seconds] plays
-- one on you | car <name> [seconds] [vehicle id] plays one on your vehicle or that one | ring <name> [count] plays
-- `count` (default 128) in a ring 15 m around you, to see a player's budget | clear. Names: smoke, smoke_small, flare,
-- dust, fountain, hydrant. What it made goes with the resource too.
local own = require("own_vehicles")

local made = {}

-- Drops the effects that no longer exist: ended ones and ones whose player or vehicle is gone.
local function forget_gone()
    local live = {}
    for _, effect in ipairs(made) do
        if effect:name() then
            live[#live + 1] = effect
        end
    end
    made = live
end

local function duration(seconds)
    local s = tonumber(seconds)
    return s and math.floor(s * 1000) or nil
end

local function reply(player, effect, err)
    if effect then
        made[#made + 1] = effect
        player:send_message("fx: " .. effect:name() .. " " .. effect:id())
    else
        player:send_message("fx: " .. tostring(err))
    end
end

local actions = {
    on = function(player, name, seconds)
        reply(player, dlmp.create_effect({ effect = name, attach_to = player, z = 1, duration_ms = duration(seconds) }))
    end,
    ring = function(player, name, count)
        local n = math.min(tonumber(count) or 128, 1024)
        local x, y, z = player:position()
        local made_now = 0
        for i = 1, n do
            local a = 2 * math.pi * i / n
            local effect = dlmp.create_effect({
                effect = name,
                x = x + math.cos(a) * 15,
                y = y + math.sin(a) * 15,
                z = z - 1,
                virtual_world = player:virtual_world(),
                interior = player:interior(),
            })
            if not effect then
                break
            end
            made[#made + 1] = effect
            made_now = made_now + 1
        end
        player:send_message("fx: " .. made_now .. " in a ring")
    end,
    car = function(player, name, seconds, id)
        local vehicle = own.target_vehicle(player, id)
        if vehicle then
            reply(
                player,
                dlmp.create_effect({ effect = name, attach_to = vehicle, z = 1, duration_ms = duration(seconds) })
            )
        end
    end,
}

dlmp.add_command_handler("fx", function(player, what, ...)
    forget_gone()
    if what == "clear" then
        for _, effect in ipairs(made) do
            dlmp.destroy_effect(effect)
        end
        made = {}
        player:send_message("fx: cleared")
        return true
    end
    local action = actions[what]
    if action then
        action(player, ...)
        return true
    end
    if not what then
        player:send_message("usage: /fx <name> [seconds] | on <name> [seconds] | car <name> [seconds] [id] | clear")
        return true
    end
    -- 4 m ahead of the caller, at its feet, in its world and interior.
    local x, y, z = player:position()
    local rad = math.rad(player:heading() or 0)
    reply(
        player,
        dlmp.create_effect({
            effect = what,
            x = x - math.sin(rad) * 4,
            y = y + math.cos(rad) * 4,
            z = z - 1,
            duration_ms = duration(...),
            virtual_world = player:virtual_world(),
            interior = player:interior(),
        })
    )
    return true
end)
