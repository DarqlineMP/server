-- Refusing a connection: join with this nick to see it.
dlmp.add_event_handler("player_connecting", dlmp.root, function(name)
    if name == "Refused" then
        return false, "Sandbox refuses this"
    end
end)
