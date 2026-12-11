local report = require("util").report

-- /marker: a point ahead of you; /marker <id>: on that player; /marker off.
local markers = {}
dlmp.add_command_handler("marker", function(player, arg)
    if arg == "off" then
        for _, marker in ipairs(markers) do
            dlmp.destroy_objective_marker(marker)
        end
        markers = {}
        return true
    end
    local spec
    if arg then
        local target_id = math.tointeger(tonumber(arg))
        local target = target_id and dlmp.get_player(target_id)
        if not target then
            player:send_message("no such player")
            return true
        end
        spec = { attach_player = target, icon = "person", text = target:name(), color = 0xFF8040 }
    else
        local x, y, z = player:position()
        spec = { x = x + 40, y = y, z = z, icon = "flag", text = "Objective" }
    end
    local marker, err = dlmp.create_objective_marker(spec)
    if marker then
        markers[#markers + 1] = marker
    end
    report(player, marker and true, err)
    return true
end)
