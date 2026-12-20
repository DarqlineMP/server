-- Actors: /actor [model] | anim <lib> <name> [time_ms] [freeze 0/1] | stopanim | turn <degrees> |
-- skin <model> [variant] | wear <item> | unwear <slot> | here | weapon <type> | aim [x y z | off] (no point: at you) |
-- seat [vehicle id] [seat] |
-- unseat | giveseat (its seat to you) | takeseat (your seat to it) | vulnerable [0/1] | fire [0/1] | health <value> |
-- armor <value> | respawn | crowd <count> [model] | clear. Each command but the first acts on the last actor made. What it
-- made goes with the resource too; its hits and deaths are announced in the chat.
local own = require("own_vehicles")

local made_actors = {}

local function last_actor(player)
    local actor = made_actors[#made_actors]
    if not actor then
        player:send_message("actor: make one with /actor first")
    end
    return actor
end

local function reply(player, what, ok, err)
    player:send_message(ok and ("actor: " .. what) or ("actor: " .. tostring(err)))
end

local actions = {
    anim = function(player, actor, lib, name, time, freeze)
        if not (lib and name) then
            player:send_message("usage: /actor anim <lib> <name> [time_ms] [freeze 0/1]")
            return
        end
        local time_ms = tonumber(time) or 0
        reply(
            player,
            "plays " .. lib .. "/" .. name,
            actor:apply_animation({
                lib = lib,
                name = name,
                delta = 4.1,
                looped = time_ms == 0,
                freeze = freeze == "1",
                time_ms = time_ms,
            })
        )
    end,
    stopanim = function(player, actor)
        reply(player, "animation cleared", actor:clear_animations())
    end,
    turn = function(player, actor, degrees)
        reply(player, "turned", actor:set_heading(tonumber(degrees) or 0))
    end,
    skin = function(player, actor, model, variant)
        reply(player, "model set", actor:set_model(tonumber(model) or 0, tonumber(variant)))
    end,
    wear = function(player, actor, item)
        reply(player, "wears " .. tostring(item), actor:wear_clothes(item or ""))
    end,
    unwear = function(player, actor, slot)
        reply(player, tostring(slot) .. " back to its default", actor:remove_clothes(slot or ""))
    end,
    here = function(player, actor)
        local x, y, z = player:position()
        reply(player, "moved", actor:set_position(x, y, z))
    end,
    weapon = function(player, actor, weapon)
        reply(player, "armed", actor:set_weapon(tonumber(weapon) or 0))
    end,
    aim = function(player, actor, x, y, z)
        if x == "off" then
            reply(player, "aim lowered", actor:stop_aiming())
        elseif x and y and z then
            reply(player, "aims at the point", actor:aim_at(tonumber(x) or 0, tonumber(y) or 0, tonumber(z) or 0))
        else
            reply(player, "aims at you", actor:aim_at(player))
        end
    end,
    seat = function(player, actor, id, seat)
        local vehicle = own.target_vehicle(player, id)
        if vehicle then
            reply(player, "seated", actor:put_in_vehicle(vehicle, tonumber(seat) or 0))
        end
    end,
    unseat = function(player, actor)
        reply(player, "stands", actor:remove_from_vehicle())
    end,
    -- Stands the actor and puts the caller in its seat in one step.
    giveseat = function(player, actor)
        local vehicle, seat = actor:vehicle()
        if not vehicle then
            player:send_message("actor: in no vehicle")
            return
        end
        actor:remove_from_vehicle()
        reply(player, "seat given", dlmp.put_player_in_vehicle(player, vehicle, seat))
    end,
    -- Takes the caller out and sits the actor in the caller's seat in one step.
    takeseat = function(player, actor)
        local vehicle, seat = player:vehicle()
        if not vehicle then
            player:send_message("actor: you are in no vehicle")
            return
        end
        dlmp.remove_player_from_vehicle(player)
        reply(player, "seat taken", actor:put_in_vehicle(vehicle, seat))
    end,
    vulnerable = function(player, actor, on)
        reply(player, on == "0" and "invulnerable" or "vulnerable", actor:set_vulnerable(on ~= "0"))
    end,
    fire = function(player, actor, on)
        reply(player, on == "0" and "holds fire" or "fires", actor:set_firing(on ~= "0"))
    end,
    health = function(player, actor, value)
        reply(player, "health set", actor:set_health(tonumber(value) or 100))
    end,
    armor = function(player, actor, value)
        reply(player, "armor set", actor:set_armor(tonumber(value) or 0))
    end,
    respawn = function(player, actor)
        reply(player, "respawned", actor:respawn())
    end,
}

local function announce(text)
    for _, p in ipairs(dlmp.players()) do
        p:send_message(text)
    end
end

dlmp.add_event_handler("actor_damage", dlmp.resource_root, function(actor, attacker, weapon, body_part, amount)
    announce(
        string.format(
            "actor %d hit by %s: weapon %d part %d -%.1f, health %.1f",
            actor:id(),
            attacker:name(),
            weapon,
            body_part,
            amount,
            actor:health() or 0
        )
    )
end)

dlmp.add_event_handler("actor_death", dlmp.resource_root, function(actor, killer, weapon)
    announce(string.format("actor %d killed by %s with %d", actor:id(), killer and killer:name() or "nobody", weapon))
end)

dlmp.add_event_handler("player_damage", dlmp.root, function(victim, _, weapon, _, amount, actor)
    if actor and tostring(actor):find("^actor:") then
        announce(string.format("actor %d shot %s: weapon %d -%.1f", actor:id(), victim:name(), weapon, amount))
    end
end)

dlmp.add_command_handler("actor", function(player, what, ...)
    if what == "clear" then
        for _, actor in ipairs(made_actors) do
            dlmp.destroy_actor(actor)
        end
        made_actors = {}
        player:send_message("actor: cleared")
        return true
    end
    -- A load test: `count` actors of `model` in a square around the caller, 2.5 m apart, none on the caller.
    if what == "crowd" then
        local count, model = ...
        count = math.floor(tonumber(count) or 0)
        local x, y, z = player:position()
        local side = math.ceil(math.sqrt(count))
        local made, err = 0, nil
        for i = 0, count - 1 do
            local actor
            actor, err = dlmp.create_actor({
                model = tonumber(model) or 28,
                x = x + 1.25 + (i % side - (side - 1) / 2) * 2.5,
                y = y + 1.25 + (i // side - (side - 1) / 2) * 2.5,
                z = z,
                virtual_world = player:virtual_world(),
                interior = player:interior(),
            })
            if not actor then
                break
            end
            made_actors[#made_actors + 1] = actor
            made = made + 1
        end
        player:send_message(string.format("actor: %d made%s", made, err and (": " .. tostring(err)) or ""))
        return true
    end
    local action = actions[what]
    if action then
        local actor = last_actor(player)
        if actor then
            action(player, actor, ...)
        end
        return true
    end
    -- 3 m ahead of the caller, facing it, in its world and interior.
    local x, y, z = player:position()
    local heading = player:heading() or 0
    local rad = math.rad(heading)
    local actor, err = dlmp.create_actor({
        model = tonumber(what) or 28,
        x = x - math.sin(rad) * 3,
        y = y + math.cos(rad) * 3,
        z = z,
        heading = (heading + 180) % 360,
        virtual_world = player:virtual_world(),
        interior = player:interior(),
    })
    if actor then
        made_actors[#made_actors + 1] = actor
    end
    reply(player, "made " .. tostring(actor and actor:id()), actor, err)
    return true
end)
