-- Weapons: giving, taking and arming them, ammo, skills, weapon properties and which weapons are allowed.

local util = require("util")
local report = util.report

dlmp.add_command_handler("weapon", function(player, weapon, ammo)
    local w = tonumber(weapon)
    if w then
        report(player, player:give_weapon(w, tonumber(ammo) or 100, true))
    else
        player:send_message("usage: /weapon <type 1..46> [ammo]")
    end
    return true
end)

dlmp.add_command_handler("takeweapon", function(player, weapon)
    local w = tonumber(weapon)
    if w then
        report(player, player:take_weapon(w))
    else
        player:send_message("usage: /takeweapon <type 1..46>")
    end
    return true
end)

dlmp.add_command_handler("setammo", function(player, weapon, ammo, clip)
    local w = tonumber(weapon)
    local a = tonumber(ammo)
    if w and a then
        report(player, player:set_ammo(w, a, tonumber(clip)))
    else
        player:send_message("usage: /setammo <type 1..46> <ammo> [clip]")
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

dlmp.add_event_handler("player_weapon_switch", dlmp.root, function(player, previous, current)
    player:send_message(string.format("weapon %d -> %d", previous, current))
end)
