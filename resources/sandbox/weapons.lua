-- Weapons: giving, taking and arming them, ammo, skills, weapon properties and which weapons are allowed.

local util = require("util")
local report = util.report

-- A name with spaces is typed with `_` in place of each one: a word after the name is an argument, so a non-number
-- there or a word too many is refused rather than read as the default or dropped.
dlmp.add_command_handler("weapon", function(player, weapon, ammo, extra)
    if not weapon or (ammo and not tonumber(ammo)) or extra then
        player:send_message("usage: /weapon <type 1..46 or name, _ for spaces> [ammo]")
        return true
    end
    local w = util.find_weapon(player, weapon)
    if w then
        report(player, player:give_weapon(w, tonumber(ammo) or 100, true))
    end
    return true
end)

dlmp.add_command_handler("takeweapon", function(player, weapon, extra)
    if not weapon or extra then
        player:send_message("usage: /takeweapon <type 1..46 or name, _ for spaces>")
        return true
    end
    local w = util.find_weapon(player, weapon)
    if w then
        report(player, player:take_weapon(w))
    end
    return true
end)

dlmp.add_command_handler("setammo", function(player, weapon, ammo, clip, extra)
    local a = tonumber(ammo)
    if not weapon or not a or (clip and not tonumber(clip)) or extra then
        player:send_message("usage: /setammo <type 1..46 or name, _ for spaces> <ammo> [clip]")
        return true
    end
    local w = util.find_weapon(player, weapon)
    if w then
        report(player, player:set_ammo(w, a, tonumber(clip)))
    end
    return true
end)

dlmp.add_command_handler("clearweapons", function(player)
    report(player, player:clear_weapons())
    return true
end)

dlmp.add_command_handler("armed", function(player, weapon)
    local w = tonumber(weapon)
    if w then
        report(player, player:set_armed_weapon(w))
    else
        player:send_message("usage: /armed <type 0..46>")
    end
    return true
end)

-- Weapon-skill setter + readback: set one 0..10 skill class to a
-- 0..1000 level, then read the stored skills back. Server-owned state.
dlmp.add_command_handler("setskill", function(player, skill, value)
    local s, v = tonumber(skill), tonumber(value)
    if s and v then
        report(player, player:set_weapon_skill(s, v))
    else
        player:send_message("usage: /setskill <class 0..10> <level 0..1000>")
    end
    return true
end)

dlmp.add_command_handler("skills", function(player)
    local skills = player:skills()
    if skills then
        local parts = {}
        for i = 0, 10 do
            parts[#parts + 1] = string.format("%d=%d", i, skills[i] or 0)
        end
        player:send_message("skills: " .. table.concat(parts, " "))
    else
        player:send_message("skills: unavailable")
    end
    return true
end)

-- Stored inventory for a specific weapon type (player:weapon readback).
dlmp.add_command_handler("ammo", function(player, weapon)
    local w = tonumber(weapon)
    if not w then
        player:send_message("usage: /ammo <type 1..46>")
        return true
    end
    local slot = player:weapon(w)
    if slot then
        player:send_message(
            string.format("weapon %d (slot %d) clip %d/%d", slot.weapon, slot.slot, slot.clip, slot.total)
        )
    else
        player:send_message(string.format("weapon %d: not held", w))
    end
    return true
end)

dlmp.add_command_handler("wprop", function(player, weapon, skill, property, value)
    local id = tonumber(weapon)
    if not id or not skill then
        player:send_message("usage: /wprop weapon poor|std|pro [property [number | true | false | reset]]")
    elseif not property then
        local names = { "damage", "range", "accuracy", "clip", "fire_loop_start", "fire_loop_end" }
        local parts = {}
        for _, name in ipairs(names) do
            local v, err = dlmp.weapon_property(id, skill, name)
            if not v then
                report(player, v, err)
                return true
            end
            parts[#parts + 1] = ("%s %s"):format(name, v)
        end
        player:send_message(table.concat(parts, ", "))
    elseif not value then
        local v, err = dlmp.weapon_property(id, skill, property)
        if v == nil then
            report(player, v, err)
        else
            player:send_message(("%s %s"):format(property, tostring(v)))
        end
    elseif value == "reset" then
        report(player, dlmp.set_weapon_property(id, skill, property, nil))
    elseif value == "true" or value == "false" then
        report(player, dlmp.set_weapon_property(id, skill, property, value == "true"))
    elseif tonumber(value) then
        report(player, dlmp.set_weapon_property(id, skill, property, tonumber(value)))
    else
        player:send_message("usage: /wprop weapon poor|std|pro [property [number | true | false | reset]]")
    end
    return true
end)
dlmp.add_command_handler("wdmg", function(player, weapon, value)
    local id = tonumber(weapon)
    if not id then
        player:send_message("usage: /wdmg weapon [multiplier | reset]")
    elseif not value then
        local m = dlmp.damage_multiplier(id)
        player:send_message(
            m and ("weapon %d: damage x%s"):format(id, m) or ("weapon %d: no damage multiplier"):format(id)
        )
    elseif value == "reset" then
        report(player, dlmp.set_damage_multiplier(id, nil))
    elseif tonumber(value) then
        report(player, dlmp.set_damage_multiplier(id, tonumber(value)))
    else
        player:send_message("usage: /wdmg weapon [multiplier | reset]")
    end
    return true
end)

dlmp.add_command_handler("wallow", function(player, weapon, on)
    local id = tonumber(weapon)
    if not id or (on ~= "on" and on ~= "off") then
        player:send_message("usage: /wallow weapon on|off")
        return true
    end
    report(player, dlmp.set_weapon_allowed(id, on == "on"))
    return true
end)

dlmp.add_command_handler("glitch", function(player, glitch, on)
    if on ~= "on" and on ~= "off" then
        player:send_message("usage: /glitch fast_fire|quick_reload on|off")
        return true
    end
    report(player, dlmp.set_glitch_allowed(glitch, on == "on"))
    return true
end)

dlmp.add_command_handler("reload", function(player)
    report(player, player:reload_weapon())
    return true
end)

dlmp.add_event_handler("player_weapon_switch", dlmp.root, function(player, previous, current)
    player:send_message(string.format("weapon %d -> %d", previous, current))
end)

-- The caller's world weapon, by caller id: /turret places it, again takes it away.
local turrets = {}

-- /turret [weapon 22..34, 38] [player]: a weapon 6 m ahead of the caller firing at a player (default the caller);
-- again, takes it away. /turretshot fires it once; /turretstop stops it firing.
dlmp.add_command_handler("turret", function(player, weapon, who)
    local own = turrets[player:id()]
    if own then
        dlmp.destroy_weapon(own)
        turrets[player:id()] = nil
        player:send_message("turret removed")
        return true
    end
    local target = util.find_player(player, who, player)
    if not target then
        return true
    end
    local x, y, z = player:position()
    local h = math.rad(player:heading() or 0)
    local turret, err = dlmp.create_weapon({
        weapon = tonumber(weapon) or 31,
        x = x - math.sin(h) * 6.0,
        y = y + math.cos(h) * 6.0,
        z = z + 0.5,
        virtual_world = player:virtual_world(),
        interior = player:interior(),
    })
    if not turret then
        report(player, nil, err)
        return true
    end
    turrets[player:id()] = turret
    turret:aim_at(target)
    report(player, turret:set_firing(true))
    return true
end)

dlmp.add_command_handler("turretshot", function(player)
    local own = turrets[player:id()]
    if own then
        own:set_firing(false)
        report(player, own:fire())
    else
        player:send_message("no turret: /turret")
    end
    return true
end)

dlmp.add_command_handler("turretstop", function(player)
    local own = turrets[player:id()]
    if own then
        report(player, own:set_firing(false))
    else
        player:send_message("no turret: /turret")
    end
    return true
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    local own = turrets[player:id()]
    if own then
        dlmp.destroy_weapon(own)
        turrets[player:id()] = nil
    end
end)

dlmp.add_event_handler("player_damage", dlmp.root, function(victim, attacker, weapon, part, amount, shooter)
    if shooter and tostring(shooter):find("^weapon:") then
        victim:send_message(("hit by %s: weapon %d, %.1f"):format(tostring(shooter), weapon, amount))
    end
end)
