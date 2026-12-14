-- The HUD page (ADR 0123): a page of this resource on every player's screen that takes no input. It stays empty until
-- `/hudpage` shows it to you; `/hudpage add` counts for you alone, and the online count goes to everyone. `/hudmenu`
-- gives the page your input for a menu that changes your counter: no page load, as the page is on your screen already.
-- `/hudmenu top` draws the page over the radar, the HUD widgets and the chat while the menu is open.

local shown = {}
local counts = {}

local function send_online()
    dlmp.send_hud("online", { count = #dlmp.players() })
end

local function send_mine(player)
    local id = player:id()
    dlmp.send_hud(player, "mine", { shown = shown[id] == true, count = counts[id] or 0 })
end

dlmp.add_event_handler("resource_start", dlmp.resource_root, send_online)
dlmp.add_event_handler("player_connect", dlmp.root, send_online)

-- Each player's open menu: its view's id and its revision. An action from a menu the server has redrawn since is
-- dropped.
local menus = {}

dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    shown[player:id()] = nil
    counts[player:id()] = nil
    menus[player:id()] = nil
    -- The leaving player still counts until the step ends.
    dlmp.set_timer(100, 1, send_online)
end)

-- /hudpage: shows or hides the page for you; /hudpage add: one more on your counter.
dlmp.add_command_handler("hudpage", function(player, arg)
    local id = player:id()
    if arg == "add" then
        counts[id] = (counts[id] or 0) + 1
        shown[id] = true
    else
        shown[id] = not shown[id]
    end
    send_mine(player)
    return true
end)

local function send_menu(view, id)
    local menu = menus[id]
    menu.revision = menu.revision + 1
    view:send("menu", { count = counts[id] or 0 }, menu.revision)
end

-- /hudmenu [top]: the HUD page takes your input and shows a menu, in its place or, with `top`, over the client's
-- widgets and chat; picking an item changes your counter, Close or a view of another page ends the menu.
dlmp.add_command_handler("hudmenu", function(player, arg)
    local id = player:id()
    local view, err = dlmp.focus_hud(player, {
        input = "full",
        actions = { add = {}, reset = {}, close = {} },
        layer = arg == "top" and "view" or "hud",
    }, {
        on_action = function(v, name)
            if name == "close" then
                menus[id] = nil
                v:close()
                return
            end
            counts[id] = name == "add" and (counts[id] or 0) + 1 or 0
            shown[id] = true
            send_mine(player)
            send_menu(v, id)
        end,
        on_close = function(v)
            -- A menu that replaces this one closes it after it opened: only this menu's own record goes.
            if menus[id] and menus[id].view == v:id() then
                menus[id] = nil
            end
        end,
    })
    if not view then
        player:send_message("hudmenu: " .. err)
        return true
    end
    menus[id] = { view = view:id(), revision = 0 }
    send_menu(view, id)
    return true
end)
