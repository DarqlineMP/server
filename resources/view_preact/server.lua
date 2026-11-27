-- The server side of the view template: a counter per player. The page shows the state this script sends and proposes
-- the actions declared below; every decision is made here. `/panel` opens the view full screen, `/panel regions` as a
-- panel under a cursor while the player keeps moving.

local counts = {}

local function push(view, revision)
    local player = view:player()
    local ok, err = view:send("state", { name = player:name(), count = counts[player:id()] or 0 }, revision)
    if not ok then
        print("send failed: " .. tostring(err))
    end
end

local function open(player, input)
    local view, err = dlmp.open_view(player, {
        entry = "ui/index.html",
        input = input,
        actions = {
            add = { amount = { type = "integer", min = 1, max = 10 } },
            close = {},
        },
    }, {
        on_ready = function(view)
            push(view)
        end,
        on_action = function(view, name, args, revision)
            local id = view:player():id()
            if name == "add" then
                counts[id] = (counts[id] or 0) + args.amount
                push(view, revision + 1)
            elseif name == "close" then
                view:close()
            end
        end,
        on_close = function(view, reason)
            print("view " .. view:id() .. " closed: " .. reason)
        end,
    })
    if not view then
        dlmp.send_message(player, "view failed: " .. tostring(err))
    end
end

dlmp.add_command_handler("panel", function(player, input)
    open(player, input == "regions" and "regions" or "full")
    return true
end)

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    counts[player:id()] = nil
end)
