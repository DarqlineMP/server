-- Proximity text chat: a chat line reaches only the players near the speaker in the same virtual world and interior,
-- and shows as a bubble over the speaker for as far as it carries. /w whispers, /s shouts, /o writes to everyone on
-- the server. Run it next to a game mode that does not handle `player_chat` itself. The documentation's "Chat and
-- commands" guide shows this file; `-- #region` markers delimit the parts it shows.

-- #region distances
-- How far a chat line carries, in meters: the server's default voice distance (`[voice] distance`).
local SAY_DISTANCE = 40
local WHISPER_DISTANCE = SAY_DISTANCE / 4
local SHOUT_DISTANCE = SAY_DISTANCE * 2
-- #endregion distances

local BUBBLE_MS = 10000
-- A bubble holds less than 256 bytes; a longer line is cut on a character boundary and ends with "...".
local BUBBLE_MAX_BYTES = 255

-- The bubbles this resource put up and that have not expired, by player id: the player and the bubble's timer. Its
-- stop takes them down. The API cannot tell whose bubble is up, so one that another resource put over the same player
-- in that time comes down too.
local bubbles = {}

-- #region nearby
-- The spawned players within `distance` meters of `speaker` in its virtual world and interior, the speaker included.
-- Before its first spawn a player has no place in the world, so it hears nobody nearby.
local function players_near(speaker, distance)
    local x, y, z = speaker:position()
    local world, interior = speaker:virtual_world(), speaker:interior()
    local near = {}
    for _, other in ipairs(dlmp.players()) do
        local ox, oy, oz = other:position()
        if ox and other:is_spawned() and other:virtual_world() == world and other:interior() == interior then
            local dx, dy, dz = ox - x, oy - y, oz - z
            if dx * dx + dy * dy + dz * dz <= distance * distance then
                near[#near + 1] = other
            end
        end
    end
    return near
end
-- #endregion nearby

-- `text` cut to fit a bubble, never inside a multi-byte UTF-8 character.
local function bubble_text(text)
    if #text <= BUBBLE_MAX_BYTES then
        return text
    end
    local cut = BUBBLE_MAX_BYTES - 3
    -- Back off while the next byte continues a character (0x80..0xBF).
    while cut > 0 and text:byte(cut + 1) >= 0x80 and text:byte(cut + 1) < 0xC0 do
        cut = cut - 1
    end
    return text:sub(1, cut) .. "..."
end

local function forget_bubble(id)
    local bubble = bubbles[id]
    if bubble then
        bubble.timer:cancel()
        bubbles[id] = nil
    end
end

-- #region speak
-- Sends `line` to the players within `distance` and shows `text` over the speaker as far.
local function speak(player, distance, line, text)
    if not player:is_spawned() then
        player:send_message("Nobody hears you before you spawn; /o writes to everyone.")
        return
    end
    local ok, err = player:send_chat(players_near(player, distance), line)
    if not ok then
        player:send_message("Not sent: " .. tostring(err))
        return
    end
    if player:set_chat_bubble(bubble_text(text), BUBBLE_MS, nil, distance) then
        local id = player:id()
        forget_bubble(id)
        bubbles[id] = { player = player, timer = dlmp.set_timer(BUBBLE_MS, 1, forget_bubble, id) }
    end
end

dlmp.add_event_handler("player_chat", dlmp.root, function(player, text)
    speak(player, SAY_DISTANCE, text, text)
    return false
end)
-- #endregion speak

-- #region commands
-- A command that sends its arguments as one line through `send`, or replies with its usage when there are none.
local function chat_command(name, send)
    dlmp.add_command_handler(name, function(player, ...)
        local text = table.concat({ ... }, " ")
        if text == "" then
            player:send_message("Usage: /" .. name .. " <text>")
        else
            send(player, text)
        end
        return true
    end)
end

chat_command("w", function(player, text)
    speak(player, WHISPER_DISTANCE, "[whisper] " .. text, text)
end)

chat_command("s", function(player, text)
    speak(player, SHOUT_DISTANCE, "[shout] " .. text, text)
end)

chat_command("o", function(player, text)
    local ok, err = player:send_chat(dlmp.root, "[global] " .. text)
    if not ok then
        player:send_message("Not sent: " .. tostring(err))
    end
end)
-- #endregion commands

-- #region cleanup
dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    forget_bubble(player:id())
end)

-- The stop removes the handlers, and the chat goes back to everyone; the bubbles come down with it.
dlmp.add_event_handler("resource_stop", dlmp.resource_root, function()
    for _, bubble in pairs(bubbles) do
        bubble.player:clear_chat_bubble()
    end
end)
-- #endregion cleanup
