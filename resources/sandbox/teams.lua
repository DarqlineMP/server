local report = require("util").report

-- /team <red|blue|none> and /ff <on|off>: two teams to check friendly fire with. Both start with it off.
local teams = {}

local function team_of(name)
    local spec = ({
        red = { name = "Red", color = 0xE04040, friendly_fire = false },
        blue = { name = "Blue", color = 0x4070E0, friendly_fire = false },
    })[name]
    teams[name] = teams[name] or (spec and assert(dlmp.create_team(spec)))
    return teams[name]
end

dlmp.add_command_handler("team", function(player, name)
    local team = team_of(name)
    if name ~= "none" and not team then
        player:send_message("usage: /team <red|blue|none>")
        return true
    end
    report(player, player:set_team(team))
    return true
end)

dlmp.add_command_handler("ff", function(player, state)
    local team = player:team()
    if not team or (state ~= "on" and state ~= "off") then
        player:send_message("usage: /ff <on|off>, in a team")
        return true
    end
    report(player, team:set_friendly_fire(state == "on"))
    return true
end)
