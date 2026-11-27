-- The smallest resource view: a counter page that proves client files, snapshots and actions end to end. `/view`
-- opens it full screen, `/view regions` as a panel under a cursor while the player keeps walking.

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
            print("view " .. view:id() .. " ready for " .. view:player():name())
            push(view)
        end,
        on_action = function(view, name, args, revision)
            local id = view:player():id()
            if name == "add" then
                counts[id] = (counts[id] or 0) + args.amount
                print("add " .. args.amount .. " at revision " .. revision .. " -> " .. counts[id])
                push(view, revision + 1)
            elseif name == "close" then
                print("view " .. view:id() .. " closed by its page")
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

dlmp.add_command_handler("view", function(player, input)
    open(player, input == "regions" and "regions" or "full")
    return true
end)
