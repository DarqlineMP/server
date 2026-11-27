-- Operator bans from the server console, which no player reaches: `ban <player id | ip> <minutes, 0 for good> [reason]`,
-- `unban <ip>`, `bans`.
dlmp.add_console_command("ban", function(target, minutes, ...)
    minutes = math.tointeger(tonumber(minutes))
    if not target or not minutes or minutes < 0 then
        print("usage: ban <player id | ip> <minutes, 0 for good> [reason]")
        return
    end
    local reason = table.concat({ ... }, " ")
    local seconds = minutes > 0 and minutes * 60 or nil
    local id = math.tointeger(tonumber(target))
    local player = id and dlmp.get_player(id)
    local ok, err
    if player then
        ok, err = player:ban(reason, seconds)
    else
        local valid, result, message = pcall(dlmp.ban_ip, target, reason, seconds)
        if valid then
            ok, err = result, message
        else
            ok, err = nil, "not a connected player id or an IP address"
        end
    end
    print(ok and ("ban: " .. target .. " banned") or ("ban: refused: " .. tostring(err)))
end)

dlmp.add_console_command("unban", function(ip)
    local valid, ok, err = pcall(dlmp.unban_ip, ip or "")
    if not valid then
        print("usage: unban <ip>")
        return
    end
    print(ok and ("unban: " .. ip .. " lifted") or ("unban: refused: " .. tostring(err)))
end)

dlmp.add_console_command("bans", function()
    local bans = dlmp.bans()
    if #bans == 0 then
        print("bans: none")
    end
    for _, ban in ipairs(bans) do
        local left = ban.seconds_left and (math.ceil(ban.seconds_left / 60) .. " min left") or "for good"
        print(string.format("bans: %s %s %s", ban.ip, left, ban.reason))
    end
end)
