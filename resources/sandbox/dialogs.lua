-- Dialogs, forms, tables, menus and offers.

local find_player = require("util").find_player
local report = require("util").report

-- The rows /dialog table chooses from.
local function score_rows()
    local rows = {}
    for _, player in ipairs(dlmp.players()) do
        rows[#rows + 1] = {
            { text = player:name(), color = player:health() < 30 and 0xFF6060 or nil },
            player:id(),
            player:money(),
        }
    end
    return rows
end
local function score_spec(extra)
    local spec = {
        title = "Score",
        columns = { "Name", { title = "Id", align = "right" }, { title = "Money", align = "right" } },
        rows = score_rows(),
    }
    for key, value in pairs(extra or {}) do
        spec[key] = value
    end
    return spec
end

-- /dialog [message|list|input|table|form] shows a dialog and reports the answer.
local DIALOGS = {
    message = {
        kind = "message",
        title = "Hello",
        text = "A message box.\nEsc opens the pause menu and keeps it.",
        button2 = "Close",
    },
    list = {
        kind = "list",
        title = "Pick one",
        items = { "Sultan", "Infernus", "Bullet" },
        button1 = "Pick",
        button2 = "No",
    },
    input = { kind = "input", title = "Your line", text = "Say something.", button1 = "Send", button2 = "Cancel" },
    form = {
        kind = "form",
        title = "New vehicle",
        button1 = "Create",
        button2 = "Cancel",
        fields = {
            { name = "plate", label = "Plate", type = "text", value = "DARQ", max_length = 8 },
            { name = "height", label = "Height", type = "number", min = -100, max = 1000, value = 12.5 },
            { name = "doors", label = "Doors", type = "number", min = 0, max = 4, step = 1, value = 2 },
            { name = "health", label = "Health", type = "slider", min = 0, max = 1000, step = 50, value = 1000 },
            { name = "locked", label = "Locked", type = "checkbox", value = true },
            {
                name = "model",
                label = "Model",
                type = "select",
                options = { "Sultan", "Infernus", "Bullet" },
                value = 2,
            },
        },
    },
}

-- Sorted by name: a table's order is not defined.
local function form_answer_text(values)
    local parts = {}
    for name, value in pairs(values) do
        parts[#parts + 1] = name .. "=" .. tostring(value) .. " (" .. (math.type(value) or type(value)) .. ")"
    end
    table.sort(parts)
    return table.concat(parts, ", ")
end

local MENU = {
    title = "Vehicles",
    items = {
        {
            name = "cars",
            label = "Cars",
            description = "Opens a submenu from the server.",
            items = {
                { name = "infernus", label = "Infernus", value = "$95 000", description = "Fast two-door." },
                { name = "cheetah", label = "Cheetah", value = "$72 000" },
                { name = "turismo", label = "Turismo", value = "$88 000" },
                { name = "bullet", label = "Bullet", value = "$90 000" },
                { name = "banshee", label = "Banshee", value = "$45 000" },
                { name = "comet", label = "Comet", value = "$35 000" },
                { name = "sultan", label = "Sultan", value = "$35 000" },
            },
        },
        { name = "bikes", label = "Bikes", items = { { name = "nrg", label = "NRG-500", value = "$40 000" } } },
        {
            name = "hotring",
            label = "Hotring",
            value = "Locked",
            disabled = true,
            description = "Win a race to unlock it. This line is long enough to show how a description wraps under the list.",
        },
        { name = "boat", label = "Boat", value = "$20 000", description = "Picks without closing." },
    },
}

dlmp.add_command_handler("menu", function(player)
    report(
        player,
        dlmp.show_menu(player, MENU, {
            on_hover = function(who, name)
                print(string.format("[sandbox] %s menu hover %s", who:name(), name))
            end,
            on_select = function(who, name)
                print(string.format("[sandbox] %s menu select %s", who:name(), name))
                who:send_message("menu: picked " .. name)
            end,
            on_close = function(who)
                print(string.format("[sandbox] %s menu closed", who:name()))
            end,
        })
    )
    return true
end)

-- /offer [player]: a card to that player, or to yourself.
dlmp.add_command_handler("offer", function(player, whom)
    local target = find_player(player, whom, player)
    if not target then
        return true
    end
    report(
        player,
        dlmp.show_offer(target, {
            title = "Duel",
            text = player:name() .. " calls you out to a duel at the docks. Five thousand on the table.",
            accept = "Fight",
            decline = "Walk away",
            duration_ms = 15000,
        }, function(who, answer)
            print(string.format("[sandbox] %s offer %s", who:name(), answer))
            player:send_message(who:name() .. " answered: " .. answer)
        end)
    )
    return true
end)

-- /redirect <port> [host] [password]: a move to another server; an omitted host is the address you joined by.
dlmp.add_command_handler("redirect", function(player, port, host, password)
    local target_port = math.tointeger(tonumber(port))
    if not target_port then
        player:send_message("usage: /redirect <port> [host] [password]")
        return true
    end
    report(
        player,
        dlmp.redirect_player(player, { host = host, port = target_port, password = password }, function(who, answer)
            print(string.format("[sandbox] %s redirect %s", who:name(), answer))
            who:send_message("move: " .. answer)
        end)
    )
    return true
end)

local score_dialogs = {}
dlmp.add_command_handler("dialog", function(player, kind)
    local spec = DIALOGS[kind or "message"]
    if kind == "table" then
        spec = score_spec({ kind = "table", button1 = "Pick", button2 = "Close" })
    end
    if not spec then
        player:send_message("usage: /dialog <message|list|input|table|form>")
        return true
    end
    report(
        player,
        dlmp.show_dialog(player, spec, function(who, button, item, text, values)
            score_dialogs[who:id()] = nil
            if values then
                who:send_message("form answer: " .. form_answer_text(values))
                return
            end
            who:send_message(
                "dialog answer: button " .. button .. ", item " .. tostring(item) .. ", text " .. tostring(text)
            )
        end)
    )
    score_dialogs[player:id()] = kind == "table" or nil
    return true
end)

-- An open table follows the game; the selection and the scroll stay on the client.
dlmp.set_timer(1000, 0, function()
    for id in pairs(score_dialogs) do
        local player = dlmp.get_player(id)
        if player then
            dlmp.update_dialog(player, score_spec({ button1 = "Pick", button2 = "Close" }))
        end
    end
end)
dlmp.add_event_handler("player_disconnect", dlmp.root, function(player)
    score_dialogs[player:id()] = nil
end)
