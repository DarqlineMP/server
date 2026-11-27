-- /label [text] puts a label for everyone where the caller stands, /label off takes the caller's back; /labelme on the
-- caller, seen by the others.
local player_labels = {}
local function clear_labels(id)
    for _, label in ipairs(player_labels[id] or {}) do
        dlmp.destroy_label(label)
    end
    player_labels[id] = nil
end
local function keep_label(player, label, err)
    if not label then
        player:send_message("label failed: " .. tostring(err))
        return
    end
    local id = player:id()
    player_labels[id] = player_labels[id] or {}
    table.insert(player_labels[id], label)
end
dlmp.add_command_handler("label", function(player, ...)
    local text = table.concat({ ... }, " ")
    if text == "off" then
        clear_labels(player:id())
        return true
    end
    local x, y, z = player:position()
    keep_label(
        player,
        dlmp.create_label({
            text = text ~= "" and text or player:name() or "player",
            x = x,
            y = y,
            z = z + 1,
            color = 0x6CB4FF,
            virtual_world = player:virtual_world(),
            interior = player:interior(),
        })
    )
    return true
end)
dlmp.add_command_handler("labelme", function(player)
    keep_label(
        player,
        dlmp.create_label({ text = player:name() or "player", attach_player = player, z = 1.3, color = 0xFFD060 })
    )
    return true
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    clear_labels(player:id())
end)
