-- /cp [normal|race|race_finish|air|air_finish] places a checkpoint 10 ahead on the x axis, pointing 10 further; entering
-- it reports and takes it away.
dlmp.add_command_handler("cp", function(player, kind)
    local x, y, z = player:position()
    local checkpoint, err = dlmp.create_checkpoint({
        player = player,
        x = x + 10,
        y = y,
        z = z,
        kind = kind or "normal",
        next_x = x + 20,
        next_y = y,
        next_z = z,
        color = 0x00FF00,
        virtual_world = player:virtual_world(),
        interior = player:interior(),
    })
    if not checkpoint then
        player:send_message("checkpoint failed: " .. tostring(err))
    end
    return true
end)
dlmp.add_event_handler("checkpoint_enter", dlmp.resource_root, function(player, checkpoint)
    player:send_message("checkpoint " .. checkpoint:id() .. " entered")
    dlmp.destroy_checkpoint(checkpoint)
end)
dlmp.add_event_handler("checkpoint_leave", dlmp.resource_root, function(player, checkpoint)
    player:send_message("checkpoint " .. checkpoint:id() .. " left")
end)
