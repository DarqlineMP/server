-- Bans from the server console: `ban <ip | player id or name> <minutes, 0 for good> [reason]`, `unban <ip>`, `bans`. An
-- address bans that address, never a player whose name contains it; a name that is itself an address is banned by id.
-- Arguments are split at spaces, so a name with spaces is typed with `_` in place of each space.
--
-- Rights (`[server] rights`, granted by roles in server.toml): `demo:ban` runs `ban` for up to a year against a player of
-- a lower rank; a longer or permanent ban also needs `demo:ban_permanent`, and a ban by address `demo:ban_ip`, which the
-- handler checks. A player's ban is a ban of the player's address, which disconnects every player there, so each of
-- them must be below the issuer's rank. `demo:unban` lifts a ban, and `ban` needs it too to replace a ban with one that
-- ends sooner. `demo:bans` lists the bans with their addresses. The local console holds every right and outranks
-- everybody. A refused command returns false, so the audit records it as failed.

-- The longest ban for a time, in minutes: a longer one is permanent in all but name.
local LONGEST_TIMED_BAN = 365 * 24 * 60

-- Whether `text` is shaped like an IP address, valid or not: an IPv6 address has a colon, an IPv4 one four dotted
-- numbers. A name can have either shape too.
local function looks_like_address(text)
    return text:find(":", 1, true) ~= nil or text:match("^%d+%.%d+%.%d+%.%d+$") ~= nil
end

-- One spelling of the address `text`, so that two spellings of one address compare equal: IPv6 as eight hex groups, and
-- an IPv4-mapped IPv6 address as its IPv4 address, which is how the server keeps its ban. Nil for text that is not an
-- address.
local function address_key(text)
    local head, a, b, c, d = text:match("^(.-)(%d+)%.(%d+)%.(%d+)%.(%d+)$")
    if head then
        local value = 0
        for _, part in ipairs({ a, b, c, d }) do
            -- The server refuses a leading zero, which some parsers read as octal.
            if #part > 3 or (#part > 1 and part:sub(1, 1) == "0") or tonumber(part) > 255 then
                return nil
            end
            value = value * 256 + tonumber(part)
        end
        if head == "" then
            return string.format("%d.%d.%d.%d", value >> 24, (value >> 16) & 0xff, (value >> 8) & 0xff, value & 0xff)
        end
        -- A dotted IPv4 tail spells the last two groups.
        text = string.format("%s%x:%x", head, value >> 16, value & 0xffff)
    end
    -- Appends the groups of `part` to `into`; false for an empty group or one that is not 1..4 hex digits.
    local function read_groups(part, into)
        if part == "" then
            return true
        end
        for group in (part .. ":"):gmatch("(.-):") do
            if not group:match("^%x%x?%x?%x?$") then
                return false
            end
            into[#into + 1] = tonumber(group, 16)
        end
        return true
    end
    -- `::` stands for one or more zero groups, at most once; without it the address spells all eight.
    local left, right = text:match("^(.-)::(.*)$")
    if right and right:find("::", 1, true) then
        return nil
    end
    local groups, tail = {}, {}
    if not read_groups(left or text, groups) or not read_groups(right or "", tail) then
        return nil
    end
    local count = #groups + #tail
    if (left and count > 7) or (not left and count ~= 8) then
        return nil
    end
    for _ = 1, 8 - #groups - #tail do
        groups[#groups + 1] = 0
    end
    table.move(tail, 1, #tail, #groups + 1, groups)
    if groups[6] == 0xffff and groups[1] + groups[2] + groups[3] + groups[4] + groups[5] == 0 then
        return string.format("%d.%d.%d.%d", groups[7] >> 8, groups[7] & 0xff, groups[8] >> 8, groups[8] & 0xff)
    end
    return string.format("%x:%x:%x:%x:%x:%x:%x:%x", table.unpack(groups, 1, 8))
end

-- The first player at the address of `player`, `player` included, whom `issuer` does not outrank; nil when it outranks
-- them all.
local function unbannable_at(issuer, player)
    local key = address_key(player:ip() or "")
    for _, other in ipairs(dlmp.players()) do
        if address_key(other:ip() or "") == key and not issuer:outranks(other) then
            return other
        end
    end
    return nil
end

-- Whether a ban of the address `ip` for `seconds` (nil: for good) would replace an active ban of it that ends later,
-- which lifts that ban in part.
local function shortens_ban(ip, seconds)
    local key = address_key(ip)
    for _, ban in ipairs(dlmp.bans()) do
        if address_key(ban.ip) == key then
            return seconds ~= nil and (ban.seconds_left == nil or seconds < ban.seconds_left)
        end
    end
    return false
end

dlmp.add_console_command("ban", function(target, minutes, ...)
    minutes = math.tointeger(tonumber(minutes))
    if not target or not minutes or minutes < 0 then
        print("usage: ban <ip | player id or name, _ for a space> <minutes, 0 for good> [reason]")
        return false
    end
    local issuer = assert(dlmp.issuer()) -- a console command handler always has one
    if minutes == 0 and not issuer:has_right("demo:ban_permanent") then
        print("ban: refused: a permanent ban needs the right demo:ban_permanent")
        return false
    end
    if minutes > LONGEST_TIMED_BAN and not issuer:has_right("demo:ban_permanent") then
        print("ban: refused: a ban longer than 365 days needs the right demo:ban_permanent")
        return false
    end
    local reason = table.concat({ ... }, " ")
    local seconds = minutes > 0 and minutes * 60 or nil
    local ok, err
    if address_key(target) then
        if not issuer:has_right("demo:ban_ip") then
            print("ban: refused: a ban by address needs the right demo:ban_ip")
            return false
        end
        if shortens_ban(target, seconds) and not issuer:has_right("demo:unban") then
            print(
                "ban: refused: " .. target .. " is banned for longer, and shortening a ban needs the right demo:unban"
            )
            return false
        end
        -- The server's parser has the last word on what an address is.
        local valid
        valid, ok, err = pcall(dlmp.ban_ip, target, reason, seconds)
        if not valid then
            print("ban: refused: '" .. target .. "' is not an IP address")
            return false
        end
    else
        local player
        player, err = dlmp.find_player(target)
        if not player and looks_like_address(target) then
            print("ban: refused: '" .. target .. "' is not an IP address")
            return false
        end
        if player then
            local above = unbannable_at(issuer, player)
            local own = issuer:player()
            if above and above:id() == player:id() then
                print("ban: refused: " .. player:name() .. " is not below your rank")
                return false
            elseif above and own and above:id() == own:id() then
                print("ban: refused: " .. player:name() .. " plays from your own address")
                return false
            elseif above then
                print(
                    "ban: refused: "
                        .. above:name()
                        .. " plays from the address of "
                        .. player:name()
                        .. " and is not below your rank"
                )
                return false
            end
            ok, err = player:ban(reason, seconds)
        end
    end
    print(ok and ("ban: " .. target .. " banned") or ("ban: refused: " .. tostring(err)))
    return ok == true
end, { right = "ban" })

dlmp.add_console_command("unban", function(ip)
    local valid, ok, err = pcall(dlmp.unban_ip, ip or "")
    if not valid then
        print("usage: unban <ip>")
        return false
    end
    print(ok and ("unban: " .. ip .. " lifted") or ("unban: refused: " .. tostring(err)))
    return ok == true
end, { right = "unban" })

dlmp.add_console_command("bans", function()
    local bans = dlmp.bans()
    if #bans == 0 then
        print("bans: none")
    end
    for _, ban in ipairs(bans) do
        local left = ban.seconds_left and (math.ceil(ban.seconds_left / 60) .. " min left") or "for good"
        print(string.format("bans: %s %s %s", ban.ip, left, ban.reason))
    end
end, { right = "bans" })
