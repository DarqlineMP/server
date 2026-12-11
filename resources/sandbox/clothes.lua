-- The player character's clothing (skin 0): /wear <item> (a game item such as tshirtwhite, or <resource>.<item>) |
-- /unwear <slot> | /outfit. Actors: /actor wear <item>, /actor unwear <slot>.
local report = require("util").report

dlmp.add_command_handler("wear", function(player, item)
    if not item then
        player:send_message("usage: /wear <item>")
        return true
    end
    report(player, player:wear_clothes(item))
    return true
end)

dlmp.add_command_handler("unwear", function(player, slot)
    if not slot then
        player:send_message("usage: /unwear <slot>")
        return true
    end
    report(player, player:remove_clothes(slot))
    return true
end)

dlmp.add_command_handler("outfit", function(player)
    local clothes = player:clothes() or {}
    local parts = {}
    for slot, item in pairs(clothes) do
        parts[#parts + 1] = slot .. "=" .. item
    end
    table.sort(parts)
    player:send_message("outfit: " .. table.concat(parts, " "))
    return true
end)
