-- A player takes part in one activity at a time: a time trial, the group race (and its lobby) or the intercept. Each
-- activity registers the player here with the function that takes the player out of it.

local M = {}

-- The status line an activity shows its progress on.
M.STATUS_SLOT = 3

-- player id -> { name = <what the player is in>, leave = fun(player, reason) }
local current = {}

--- The name of the activity the player is in, or nil.
function M.of(player)
    local entry = current[player:id()]
    return entry and entry.name
end

--- Registers the player in an activity. `leave(player, reason)` must release everything the activity holds for the
--- player and call `M.clear`. Fails with `nil, err` while the player is in another activity.
function M.join(player, name, leave)
    local entry = current[player:id()]
    if entry then
        return nil, "you are in the " .. entry.name
    end
    current[player:id()] = { name = name, leave = leave }
    return true
end

--- Forgets the player's activity; the activity calls this once it has released the player.
function M.clear(player)
    current[player:id()] = nil
end

--- Takes the player out of its activity, if any. `reason` is "moved" (the player went elsewhere), "death", "timeout",
--- "disconnect" or "quit".
function M.leave(player, reason)
    local entry = current[player:id()]
    if entry then
        entry.leave(player, reason)
        current[player:id()] = nil
    end
end

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    M.leave(player, "disconnect")
end)

return M
