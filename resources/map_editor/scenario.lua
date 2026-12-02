-- The map's scenario as the Studio edits it: rules, variables and timers on the scene list's Logic tab, a rule's form
-- in blocks of When, If and Do. The section is kept as the document holds it (server/docs/scripting/maps.md), so what
-- the editor saves is what the core reads. Each change is one step of the session's undo: the section before and after.

local M = {}

-- What the editor asks of the session's entities, set by server.lua.
local env

local NAME_LEN = 32
local RULE_NAME_LEN = 48
local MESSAGE_LEN = 63
local SUBTITLE_LEN = 127
local HUD_LEN = 63
local MAX_RULES = 256
local MAX_VARS = 64
local MAX_TIMERS = 32
local MAX_CONDITIONS = 8
local MAX_ACTIONS = 32
local MAX_OPTIONS = 32 -- of a choice
local SHOWN_LEN = 48 -- bytes of the name a reference shows
-- Where an absolute place may be (the map format's world).
local WORLD_MIN = { -6650, -6650, -200 }
local WORLD_MAX = { 6650, 6650, 4000 }
-- How far a Move By may shift on each axis: at most across the world.
local BY_MAX = { WORLD_MAX[1] - WORLD_MIN[1], WORLD_MAX[2] - WORLD_MIN[2], WORLD_MAX[3] - WORLD_MIN[3] }
local BY_MIN = { -BY_MAX[1], -BY_MAX[2], -BY_MAX[3] }
local BIG = 1000000000

M.GROUPS = {
    { key = "rule", label = "Rules", kind = "rule" },
    { key = "variable", label = "Variables", kind = "variable" },
    { key = "timer", label = "Timers", kind = "timer" },
    { key = "log", label = "Last run", kind = "rule" },
}

-- Entries of the last play's log: past this the oldest go, and a first entry counts them.
local MAX_LOG = 200
local NOTE_LEN = 160

-- The kind of entity a reference takes; `spawnable` is an object that stands alone, a vehicle or a pickup.
local FAMILY_NAMES = {
    colshape = "colshape",
    checkpoint = "checkpoint",
    pickup = "pickup",
    vehicle = "vehicle",
    object = "object",
    point = "point",
    spawnable = "object, vehicle or pickup",
}

-- Triggers in the order the form offers them: what each is called, what it names and whether it fires for nobody.
local EVENTS = {
    { event = "start", label = "The scenario starts", nobody = true },
    { event = "join", label = "A player joins" },
    { event = "leave", label = "A player leaves" },
    { event = "zone_enter", label = "Player enters a colshape", family = "colshape" },
    { event = "zone_leave", label = "Player leaves a colshape", family = "colshape" },
    { event = "checkpoint_enter", label = "Player enters a checkpoint", family = "checkpoint" },
    { event = "pickup", label = "Player picks up a pickup", family = "pickup" },
    { event = "vehicle_enter", label = "Player gets in a vehicle", family = "vehicle", any = true },
    { event = "vehicle_exit", label = "Player gets out of a vehicle", family = "vehicle", any = true },
    { event = "death", label = "Player dies" },
    { event = "timer", label = "A timer ends", timer = true },
    { event = "signal", label = "A signal comes", signal = true },
    { event = "move_end", label = "An object stops moving", family = "object", nobody = true },
}

local CHECKS = {
    { check = "var", label = "A variable" },
    { check = "in_vehicle", label = "Player is in a vehicle", family = "vehicle", any = true },
}

local ACTIONS = {
    { action = "move", label = "Move an object", family = "object" },
    { action = "rotate", label = "Turn an object", family = "object" },
    { action = "spawn", label = "Spawn an entity", family = "spawnable" },
    { action = "despawn", label = "Remove an entity", family = "spawnable" },
    { action = "set_var", label = "Set a variable" },
    { action = "add_var", label = "Add to a variable" },
    { action = "timer_start", label = "Start a timer" },
    { action = "timer_stop", label = "Stop a timer" },
    { action = "message", label = "Show a message" },
    { action = "give_checkpoint", label = "Give a checkpoint", family = "checkpoint" },
    { action = "teleport", label = "Teleport to a point", family = "point" },
    { action = "give_weapon", label = "Give a weapon" },
    { action = "set_health", label = "Set health" },
    { action = "attach_bone", label = "Put an object on a bone", family = "object" },
    { action = "success", label = "Succeed" },
    { action = "fail", label = "Fail" },
    { action = "signal", label = "Send a signal" },
}

local BONES = {
    "spine",
    "head",
    "neck",
    "left_clavicle",
    "right_clavicle",
    "left_upper_arm",
    "right_upper_arm",
    "left_forearm",
    "right_forearm",
    "left_hand",
    "right_hand",
    "left_thigh",
    "right_thigh",
    "left_calf",
    "right_calf",
    "left_foot",
    "right_foot",
}

local ANY_VEHICLE = "Any vehicle"
-- An object's rotation, in degrees either way, as the map format takes it.
local ROT_MAX = 3600
local TURNS = { "Keep", "To" }
local OPS_FLAG = { eq = "is", ne = "is not" }
local OPS_INT = { eq = "equals", ne = "differs from", lt = "less than", ge = "at least" }
local OP_ORDER = { "eq", "ne", "lt", "ge" }
local TARGETS = { player = "This player", all = "Everyone" }
-- The form's group of a rule's OR conditions.
local OR_GROUP = "Any of"

local function by(list, key, value)
    for _, entry in ipairs(list) do
        if entry[key] == value then
            return entry
        end
    end
end

local function labels(list)
    local out = {}
    for i, entry in ipairs(list) do
        out[i] = entry.label
    end
    return out
end

local function copy(value)
    if type(value) ~= "table" then
        return value
    end
    local out = {}
    for k, v in pairs(value) do
        out[k] = copy(v)
    end
    return out
end

-- Whether two values hold the same, tables by their content.
local function same(a, b)
    if type(a) ~= "table" or type(b) ~= "table" then
        return a == b
    end
    for k, v in pairs(a) do
        if not same(v, b[k]) then
            return false
        end
    end
    for k in pairs(b) do
        if a[k] == nil then
            return false
        end
    end
    return true
end

local function list_of(value)
    return type(value) == "table" and value or {}
end

local function valid_name(text)
    return #text >= 1 and #text <= NAME_LEN and text:match("^[a-z0-9_]+$") ~= nil
end

-- A rule's lists of blocks as the document names them: conditions (`if`, `any`), then actions (`do`, `else`).
local CONDITION_LISTS = { "if", "any" }
local ACTION_LISTS = { "do", "else" }
-- The block keys of each list's entries in a rule's form: `i1`, `a1`, `d1`, `e1`.
local LIST_OF_PREFIX = { i = "if", a = "any", d = "do", e = "else" }

-- Every block of the lists `keys` of a rule, in order.
local function blocks_of(rule, keys)
    local out = {}
    for _, key in ipairs(keys) do
        for _, block in ipairs(list_of(rule[key])) do
            out[#out + 1] = block
        end
    end
    return out
end

local function all_blocks(rule)
    return blocks_of(rule, { "if", "any", "do", "else" })
end

-- Setup and the document -------------------------------------------------------------------------------------------

---@param callbacks table `record(session, id)`, `kind_of(record)`, `shown_kind(record)`, `label(record)`,
---`where(record)`, `spawnable(session, record)`, `push_undo(session, step)`, `next_id(session, prefix)`
function M.setup(callbacks)
    env = callbacks
end

-- The section as the document holds it; the core checked it on read.
function M.load(session, section)
    section = type(section) == "table" and section or {}
    session.scenario = {
        vars = copy(list_of(section.var)),
        timers = copy(list_of(section.timer)),
        rules = copy(list_of(section.rule)),
    }
    session.logic_selected = nil
end

-- The section to save, or nil for a map without one.
function M.section(session)
    local s = session.scenario
    if #s.vars == 0 and #s.timers == 0 and #s.rules == 0 then
        return nil
    end
    local rules = copy(s.rules)
    -- A rule without a name is shown by its trigger: the document leaves the name out.
    for _, rule in ipairs(rules) do
        if rule.name == "" then
            rule.name = nil
        end
    end
    return {
        var = #s.vars > 0 and copy(s.vars) or nil,
        timer = #s.timers > 0 and copy(s.timers) or nil,
        rule = #rules > 0 and rules or nil,
    }
end

-- Whether a rule has this id: rules share the document's ids with its entities.
function M.has_id(session, id)
    return by(session.scenario.rules, "id", id) ~= nil
end

-- Rows -------------------------------------------------------------------------------------------------------------

local function var_of(session, name)
    return by(session.scenario.vars, "name", name)
end

local function timer_of(session, name)
    return by(session.scenario.timers, "name", name)
end

local function is_int(var)
    return var and var.type == "int"
end

-- Whether `id` names an entity of `family` in the map.
local function fits(session, family, id)
    local record = id and env.record(session, id)
    if not record then
        return false
    end
    if family == "spawnable" then
        return env.spawnable(session, record)
    end
    return env.kind_of(record) == family
end

local function entity_why(session, family, id)
    if not id then
        return "it names no " .. FAMILY_NAMES[family] .. " yet"
    elseif not fits(session, family, id) then
        return "the map has no " .. FAMILY_NAMES[family] .. " '" .. id .. "'"
    end
end

local function var_why(session, name, value, int_only)
    local var = var_of(session, name)
    if not var then
        return "no variable '" .. tostring(name) .. "'"
    end
    local int = is_int(var)
    if (int_only and not int) or (value ~= nil and (math.type(value) == "integer") ~= int) then
        return "variable '" .. name .. "' holds another type"
    end
end

-- Whether the rule's trigger always fires for nobody: then a block that acts on its player fails at every firing.
local function fires_for_nobody(session, when)
    local trigger = by(EVENTS, "event", when.event)
    if trigger and trigger.nobody then
        return true
    end
    local timer = when.event == "timer" and timer_of(session, when.timer)
    return timer and timer.scope ~= "player" or false
end

-- What in a condition or an action acts on the rule's player, as the core names it; nil when nothing does.
local function player_need(session, block)
    if block.check == "in_vehicle" then
        return "in_vehicle"
    elseif block.var then
        local var = var_of(session, block.var)
        return var and var.scope == "player" and "variable '" .. block.var .. "'" or nil
    elseif block.timer then
        local timer = timer_of(session, block.timer)
        return timer and timer.scope == "player" and "timer '" .. block.timer .. "'" or nil
    end
    local a = block.action
    if a == "attach_bone" or a == "give_checkpoint" or a == "teleport" or a == "give_weapon" or a == "set_health" then
        return a
    elseif (a == "message" or a == "success" or a == "fail") and block.to ~= "all" then
        return a
    end
end

local function player_why(session, nobody, block)
    local need = nobody and player_need(session, block)
    if need then
        return need .. " needs a player, and its trigger fires for nobody"
    end
end

-- Why the rule cannot run, as the core will find it when the scenario starts; nil when it can.
function M.broken(session, rule)
    local when = rule.when
    local trigger = by(EVENTS, "event", when.event)
    if trigger and trigger.family and not (trigger.any and not when.entity) then
        local why = entity_why(session, trigger.family, when.entity)
        if why then
            return why
        end
    end
    if when.event == "timer" and not timer_of(session, when.timer) then
        return "no timer '" .. tostring(when.timer) .. "'"
    end
    local nobody = fires_for_nobody(session, when)
    for _, c in ipairs(blocks_of(rule, CONDITION_LISTS)) do
        local why
        if c.check == "var" then
            why = var_why(session, c.var, c.value, c.op == "lt" or c.op == "ge")
        elseif c.entity then
            why = entity_why(session, "vehicle", c.entity)
        end
        why = why or player_why(session, nobody, c)
        if why then
            return why
        end
    end
    for _, a in ipairs(blocks_of(rule, ACTION_LISTS)) do
        local spec = by(ACTIONS, "action", a.action)
        local why
        if spec and spec.family then
            why = entity_why(session, spec.family, a.entity)
        elseif a.action == "set_var" then
            why = var_why(session, a.var, a.value, false)
        elseif a.action == "add_var" then
            why = var_why(session, a.var, nil, true)
        elseif (a.action == "timer_start" or a.action == "timer_stop") and not timer_of(session, a.timer) then
            why = "no timer '" .. tostring(a.timer) .. "'"
        end
        why = why or player_why(session, nobody, a)
        if why then
            return why
        end
    end
end

function M.counts(session)
    local s = session.scenario
    return { rule = #s.rules, variable = #s.vars, timer = #s.timers, log = #session.play_log }
end

local function row_id(kind, item)
    if kind == "rule" then
        return item.id
    elseif kind == "log" then
        return "log." .. item.at
    end
    return (kind == "variable" and "var." or "timer.") .. item.name
end

-- At most `max` bytes of `text`, cut between characters.
local function cut(text, max)
    if #text <= max then
        return text
    end
    local n = max
    while n > 0 and (text:byte(n + 1) or 0) & 0xC0 == 0x80 do
        n = n - 1
    end
    return text:sub(1, n)
end

-- Keeps an entry of a play's trace (`Map:start_scenario`'s `on_trace`) in its `log`, in the order the firings began.
-- The log holds the newest MAX_LOG entries: an older one goes, though not one that ended the scenario, since how a run
-- ended is what its log is read for, and a first entry says how many went.
function M.trace(log, entry)
    entry.player = entry.player and entry.player:id()
    local at = #log + 1
    while at > 1 and log[at - 1].seq > entry.seq do
        log[at] = log[at - 1]
        log[at].at = at
        at = at - 1
    end
    log[at] = entry
    entry.at = at
    local first = log[1].dropped and 2 or 1
    if #log - first + 1 <= MAX_LOG then
        return
    end
    local drop = first
    while drop < #log and log[drop].outcome do
        drop = drop + 1
    end
    table.remove(log, drop)
    if first == 1 then
        table.insert(log, 1, { seq = math.mininteger, dropped = 0 })
    end
    local head = log[1]
    head.dropped = head.dropped + 1
    head.report = head.dropped == 1 and "1 earlier entry dropped" or (head.dropped .. " earlier entries dropped")
    for i, e in ipairs(log) do
        e.at = i
    end
end

-- What an entry of the log came to, in a line.
local function log_line(entry)
    if entry.report then
        return entry.report
    end
    local head = entry.rule .. " " .. (entry.name ~= "" and entry.name or entry.event)
    local ran
    if entry.failed_do then
        ran = "action " .. entry.failed_do .. " failed"
    elseif entry.outcome then
        ran = entry.outcome
    elseif entry.ended then
        ran = "stopped"
    else
        ran = entry.done == 1 and "1 action" or entry.done .. " actions"
    end
    local held
    if entry.failed_if then
        held = "condition " .. entry.failed_if .. (entry.error and not entry.failed_do and " failed" or " did not hold")
    elseif entry.failed_any then
        held = entry.error and not entry.failed_do and "an OR condition failed" or "no OR condition held"
    end
    if not held then
        return head .. ": " .. ran
    elseif entry.branch == "else" then
        -- What Else came to; the entry's form says which condition sent it there.
        return head .. ": else, " .. ran
    end
    return head .. ": " .. held
end

-- A variable's or a timer's type and whose it is: the name of its row, which the id already names.
local function type_text(kind, item)
    if kind == "variable" then
        return (is_int(item) and "number" or "flag") .. (item.scope == "player" and ", player" or ", shared")
    end
    return (item.scope == "player" and "player" or "shared") .. (item.hud and ", on HUD" or "")
end

local function declared(session, kind, name)
    if kind == "variable" then
        return var_of(session, name)
    end
    return timer_of(session, name)
end

local function rule_name(rule)
    if rule.name and rule.name ~= "" then
        return rule.name
    end
    local trigger = by(EVENTS, "event", rule.when.event)
    return trigger and trigger.label or rule.when.event
end

-- The rows of a group, in the document's order: what the list shows and whether a rule is broken.
function M.rows(session, group)
    local out = {}
    local s = session.scenario
    if group == "rule" then
        for _, rule in ipairs(s.rules) do
            out[#out + 1] = {
                id = rule.id,
                group = group,
                name = rule_name(rule) .. (rule.enabled == false and " (off)" or ""),
                broken = M.broken(session, rule) ~= nil or nil,
            }
        end
    elseif group == "log" then
        for _, entry in ipairs(session.play_log) do
            out[#out + 1] = {
                id = row_id(group, entry),
                group = group,
                name = log_line(entry),
                broken = not entry.dropped and (entry.report or entry.error) and true or nil,
            }
        end
    else
        for _, item in ipairs(group == "variable" and s.vars or s.timers) do
            out[#out + 1] = { id = row_id(group, item), group = group, name = type_text(group, item) }
        end
    end
    return out
end

-- The group and the item a row id names, or nil.
function M.find(session, id)
    if type(id) ~= "string" then
        return nil
    end
    local s = session.scenario
    for i, rule in ipairs(s.rules) do
        if rule.id == id then
            return { kind = "rule", index = i, item = rule }
        end
    end
    local at = math.tointeger(tonumber(id:match("^log%.(%d+)$")))
    if at and session.play_log[at] then
        return { kind = "log", index = at, item = session.play_log[at] }
    end
    local name = id:match("^var%.(.+)$")
    for i, var in ipairs(s.vars) do
        if var.name == name then
            return { kind = "variable", index = i, item = var }
        end
    end
    name = id:match("^timer%.(.+)$")
    for i, timer in ipairs(s.timers) do
        if timer.name == name then
            return { kind = "timer", index = i, item = timer }
        end
    end
end

function M.row_of(found)
    return row_id(found.kind, found.item)
end

-- How many rules an entity's form leads to; a note counts the rest.
local USED_BY_SHOWN = 8

-- An entity's form: a link to each rule that names it, which a click selects.
function M.usage_fields(session, id)
    local users = M.used_by(session, id)
    local out = {}
    for i, rule_id in ipairs(users) do
        if i > USED_BY_SHOWN then
            out[#out + 1] = { type = "note", group = "Scenario", text = ("and %d more"):format(#users - USED_BY_SHOWN) }
            break
        end
        local rule = by(session.scenario.rules, "id", rule_id)
        out[#out + 1] = {
            type = "reference",
            group = "Scenario",
            key = "used" .. i,
            label = i == 1 and "Used by" or "",
            value = rule_id,
            kind = "rule",
            shown = cut(rule_id .. "  " .. rule_name(rule), SHOWN_LEN),
            go = true,
        }
    end
    return out
end

-- The rules that name an entity: its form says so, and its removal warns.
function M.used_by(session, id)
    local out = {}
    for _, rule in ipairs(session.scenario.rules) do
        local named = rule.when.entity == id
        for _, block in ipairs(all_blocks(rule)) do
            named = named or block.entity == id
        end
        if named then
            out[#out + 1] = rule.id
        end
    end
    return out
end

-- Changes ----------------------------------------------------------------------------------------------------------

-- Applies `change` to a copy of the section: why it was refused, or nothing and one step of the undo. A change that
-- leaves the section as it was, such as a variable picked again, makes no step and leaves the map unchanged.
local function edit(session, change)
    local before = copy(session.scenario)
    local after = copy(session.scenario)
    local why = change(after)
    if why then
        return why
    end
    if same(before, after) then
        return nil
    end
    session.scenario = after
    env.push_undo(session, { kind = "logic", before = before, after = copy(after) })
end

-- A step of the undo, either way; the selection stays where its row still is.
function M.apply(session, step, direction)
    session.scenario = copy(direction == "undo" and step.before or step.after)
    if session.logic_selected and not M.find(session, session.logic_selected) then
        session.logic_selected = nil
    end
end

local function names_taken(s)
    local taken = {}
    for _, var in ipairs(s.vars) do
        taken[var.name] = true
    end
    for _, timer in ipairs(s.timers) do
        taken[timer.name] = true
    end
    return taken
end

-- `base` and the first number free after it, within the length of a name.
local function free_name(s, base)
    local taken = names_taken(s)
    local n = 1
    while taken[base:sub(1, NAME_LEN - #tostring(n)) .. n] do
        n = n + 1
    end
    return base:sub(1, NAME_LEN - #tostring(n)) .. n
end

-- A new rule, variable or timer from the library: added at the end and selected. Why not, or nothing and its row.
function M.add(session, kind)
    local id
    local why = edit(session, function(s)
        if kind == "rule" then
            if #s.rules >= MAX_RULES then
                return "a scenario holds up to " .. MAX_RULES .. " rules"
            end
            id = env.next_id(session, "r")
            s.rules[#s.rules + 1] = { id = id, name = "", when = { event = "join" } }
        elseif kind == "variable" then
            if #s.vars >= MAX_VARS then
                return "a scenario holds up to " .. MAX_VARS .. " variables"
            end
            local name = free_name(s, "var")
            s.vars[#s.vars + 1] = { name = name, scope = "shared", type = "flag", initial = false }
            id = "var." .. name
        else
            if #s.timers >= MAX_TIMERS then
                return "a scenario holds up to " .. MAX_TIMERS .. " timers"
            end
            local name = free_name(s, "timer")
            s.timers[#s.timers + 1] = { name = name, scope = "shared" }
            id = "timer." .. name
        end
    end)
    if why then
        return why
    end
    session.logic_selected = id
    return nil, id
end

function M.delete(session, found)
    local list = found.kind == "rule" and "rules" or found.kind == "variable" and "vars" or "timers"
    local why = edit(session, function(s)
        table.remove(s[list], found.index)
    end)
    if not why then
        session.logic_selected = nil
    end
    return why
end

function M.duplicate(session, found)
    local new_id
    local why = edit(session, function(s)
        local item = copy(found.item)
        if found.kind == "rule" then
            if #s.rules >= MAX_RULES then
                return "a scenario holds up to " .. MAX_RULES .. " rules"
            end
            item.id = env.next_id(session, "r")
            new_id = item.id
            table.insert(s.rules, found.index + 1, item)
        elseif found.kind == "variable" then
            if #s.vars >= MAX_VARS then
                return "a scenario holds up to " .. MAX_VARS .. " variables"
            end
            item.name = free_name(s, item.name:gsub("%d+$", "") .. "_")
            new_id = "var." .. item.name
            table.insert(s.vars, found.index + 1, item)
        else
            if #s.timers >= MAX_TIMERS then
                return "a scenario holds up to " .. MAX_TIMERS .. " timers"
            end
            item.name = free_name(s, item.name:gsub("%d+$", "") .. "_")
            new_id = "timer." .. item.name
            table.insert(s.timers, found.index + 1, item)
        end
    end)
    if not why then
        session.logic_selected = new_id
    end
    return why
end

-- Forms ------------------------------------------------------------------------------------------------------------

-- A form under construction: the fields as `dlmp.studio_form` takes them, with what sets each.
local Form = {}
Form.__index = Form

local function new_form()
    return setmetatable({ fields = {}, setters = {}, refs = {}, blocks = {}, adds = {} }, Form)
end

function Form:field(field, set)
    self.fields[#self.fields + 1] = field
    if field.key then
        self.setters[field.key] = set
    end
    return field
end

function Form:number(group, key, label, value, min, max, whole, set, axis)
    return self:field({
        type = "number",
        group = group,
        key = key,
        label = label,
        value = math.min(max, math.max(min, value or 0)),
        min = min,
        max = max,
        whole = whole,
        axis = axis,
    }, set)
end

function Form:text(group, key, label, value, max_len, set)
    return self:field(
        { type = "text", group = group, key = key, label = label, value = value or "", max_len = max_len },
        set
    )
end

function Form:choice(group, key, label, options, value, set)
    if #options == 0 then
        return nil
    end
    local shown = {}
    for i = 1, math.min(#options, MAX_OPTIONS) do
        shown[i] = options[i]
    end
    -- The value shown is always among the options: a long list keeps its own name in place of the last one.
    local found = false
    for _, option in ipairs(shown) do
        found = found or option == value
    end
    if not found and value then
        shown[#shown] = value
    end
    return self:field(
        { type = "choice", group = group, key = key, label = label, options = shown, value = value or shown[1] },
        set
    )
end

function Form:toggle(group, key, label, value, set)
    return self:field({ type = "toggle", group = group, key = key, label = label, value = value == true }, set)
end

-- A reference: the row of the map it names, picked in the world or in the scene list. With `empty`, what naming
-- nothing means, the field may also be cleared.
function Form:reference(session, group, key, label, family, id, set, empty)
    local record = id and env.record(session, id)
    local field = { type = "reference", group = group, key = key, label = label, value = id, empty = empty }
    if record and fits(session, family, id) then
        field.kind = env.shown_kind(record)
        field.shown = env.label(record)
    end
    self.refs[key] = { family = family, set = set }
    return self:field(field, empty and function(target)
        set(target, nil)
    end)
end

-- A variable or a timer a block names, picked from its row on the Logic tab, where the search finds it however long the
-- list. `why(item)` says why a declared one does not fit here, nil when it does.
function Form:logic_ref(session, group, key, label, kind, name, why, set)
    local item = name and declared(session, kind, name)
    local field = { type = "reference", group = group, key = key, label = label, logic = true }
    if name then
        field.value = row_id(kind, { name = name })
    end
    -- The name alone: the field has room for it whole, and the type is on its row on the Logic tab.
    if item then
        field.kind = kind
        field.shown = item.name
    end
    self.refs[key] = { logic = kind, why = why, set = set }
    return self:field(field, nil)
end

function Form:block(group, key, title, remove, up, down, on)
    self.blocks[key] = on
    return self:field({ type = "block", group = group, key = key, title = title, remove = remove, up = up, down = down })
end

function Form:add(group, key, label, options, set)
    return self:field({ type = "add", group = group, key = key, label = label, options = options }, set)
end

function Form:note(group, text, warning)
    return self:field({ type = "note", group = group, text = text, warning = warning })
end

-- The names a choice of a variable offers: of any type, or whole numbers only.
local function var_names(s, int_only)
    local out = {}
    for _, var in ipairs(s.vars) do
        if not int_only or is_int(var) then
            out[#out + 1] = var.name
        end
    end
    return out
end

local function whole_only(var)
    if not is_int(var) then
        return "it adds to a whole number variable"
    end
end

local function default_value(var)
    return is_int(var) and 0 or false
end

-- What a variable's value field holds once the variable changes: the value it had when that fits the new variable's
-- type, the type's default when not.
local function kept_value(var, value)
    if is_int(var) then
        return type(value) == "number" and math.tointeger(value) or 0
    end
    if type(value) == "boolean" then
        return value
    end
    return false
end

-- The value of a variable as a field: a choice of true and false for a flag, a whole number for an int.
local function value_field(form, group, key, label, var, value, set)
    if is_int(var) then
        return form:number(group, key, label, math.tointeger(value) or 0, -BIG, BIG, true, set)
    end
    return form:choice(group, key, label, { "true", "false" }, value == true and "true" or "false", function(t, v)
        set(t, v == "true")
    end)
end

-- Three numbers, each within its own bounds when `min` and `max` are lists.
local function vector(form, group, prefix, label, value, min, max, set)
    value = value or { 0, 0, 0 }
    for i, axis in ipairs({ "x", "y", "z" }) do
        local low = type(min) == "table" and min[i] or min
        local high = type(max) == "table" and max[i] or max
        form:number(group, prefix .. axis, label, value[i] or 0, low, high, false, function(t, v)
            local now = set(t)
            now[i] = v
        end, axis)
    end
end

-- The rule's own fields at `r` (the rule in the section being edited) through `at(s)`.
local function rule_form(session, rule, index)
    local s = session.scenario
    local form = new_form()
    -- The rules of one event run in the document's order: an earlier one may set what a later one reads.
    form:block("Rule", "rule", ("Rule %d of %d"):format(index, #s.rules), false, index > 1, index < #s.rules)
    form:text("Rule", "name", "Name", rule.name, RULE_NAME_LEN, function(r, v)
        r.name = v
    end)
    form:toggle("Rule", "enabled", "On", rule.enabled ~= false, function(r, v)
        -- On is the default: the document keeps only `enabled = false`.
        if v then
            r.enabled = nil
        else
            r.enabled = false
        end
    end)
    local broken = M.broken(session, rule)
    if broken then
        form:note("Rule", "Off while " .. broken .. ".", true)
    end

    -- When: one trigger.
    local when = rule.when
    local trigger = by(EVENTS, "event", when.event) or EVENTS[1]
    form:block("When", "w", trigger.label, false, false, false)
    form:choice("When", "w_event", "Event", labels(EVENTS), trigger.label, function(r, v)
        local chosen = by(EVENTS, "label", v)
        local next_when = { event = chosen.event }
        if chosen.timer then
            local first = s.timers[1]
            if not first then
                return "declare a timer first: Library, Logic, Timer"
            end
            next_when.timer = first.name
        elseif chosen.signal then
            next_when.name = "signal"
        end
        r.when = next_when
    end)
    if trigger.family then
        form:reference(
            session,
            "When",
            "w_entity",
            trigger.any and "Vehicle" or FAMILY_NAMES[trigger.family]:gsub("^%l", string.upper),
            trigger.family,
            when.entity,
            function(r, id)
                r.when.entity = id
            end,
            trigger.any and ANY_VEHICLE or nil
        )
    elseif trigger.timer then
        form:logic_ref(session, "When", "w_timer", "Timer", "timer", when.timer, nil, function(r, v)
            r.when.timer = v
        end)
    elseif trigger.signal then
        form:text("When", "w_name", "Signal", when.name, NAME_LEN, function(r, v)
            if not valid_name(v) then
                return "a signal's name is 1 to 32 of a-z, 0-9 and _"
            end
            r.when.name = v
        end)
    end
    -- Under the first block that acts on the rule's player, when the trigger has none. Each warning shows once per rule:
    -- a rule at its limits must still fit its form.
    local nobody = fires_for_nobody(session, when)
    local needs_told = false
    local function need_note(group, block)
        if nobody and not needs_told and player_need(session, block) then
            needs_told = true
            form:note(group, "This needs a player, and the trigger fires for nobody.", true)
        end
    end
    if trigger.signal then
        local needs = false
        for _, block in ipairs(all_blocks(rule)) do
            needs = needs or player_need(session, block) ~= nil
        end
        if needs then
            form:note(
                "When",
                "A signal sent without a player runs this rule for nobody, and its blocks that need a player fail.",
                false
            )
        end
    end

    -- If: every condition holds and, when there are OR conditions, one of those.
    local conditions, alternatives = list_of(rule["if"]), list_of(rule["any"])
    local condition_room = #conditions + #alternatives < MAX_CONDITIONS
    local function condition_blocks(group, list, prefix, entries)
        for i, c in ipairs(entries) do
            local key = prefix .. i
            local spec = by(CHECKS, "check", c.check) or CHECKS[1]
            -- `if` stops at the first that does not hold and `any` at the first that does: the order decides which check
            -- runs, and one that needs what the firing lacks fails it.
            form:block(group, key, spec.label, true, i > 1, i < #entries)
            local function cond(r)
                return r[list][i]
            end
            if c.check == "var" then
                local var = var_of(session, c.var)
                form:logic_ref(session, group, key .. "_var", "Variable", "variable", c.var, nil, function(r, v)
                    local chosen = var_of(session, v)
                    local now = cond(r)
                    now.var = v
                    now.value = kept_value(chosen, now.value)
                    if not is_int(chosen) and (now.op == "lt" or now.op == "ge") then
                        now.op = "eq"
                    end
                end)
                local ops = is_int(var) and OPS_INT or OPS_FLAG
                local op_labels = {}
                for _, op in ipairs(OP_ORDER) do
                    if ops[op] then
                        op_labels[#op_labels + 1] = ops[op]
                    end
                end
                form:choice(group, key .. "_op", "Is", op_labels, ops[c.op] or op_labels[1], function(r, v)
                    for op, label in pairs(ops) do
                        if label == v then
                            cond(r).op = op
                        end
                    end
                end)
                value_field(form, group, key .. "_value", "Value", var, c.value, function(r, v)
                    cond(r).value = v
                end)
            else
                form:reference(session, group, key .. "_entity", "Vehicle", "vehicle", c.entity, function(r, id)
                    cond(r).entity = id
                end, ANY_VEHICLE)
            end
            need_note(group, c)
        end
    end
    local function add_condition(list)
        return function(r, v)
            local spec = by(CHECKS, "label", v)
            local entry = { check = spec.check }
            if spec.check == "var" then
                local first = s.vars[1]
                if not first then
                    return "declare a variable first: Library, Logic, Variable"
                end
                entry.var, entry.op, entry.value = first.name, "eq", default_value(first)
            end
            r[list] = list_of(r[list])
            r[list][#r[list] + 1] = entry
        end
    end
    condition_blocks("If", "if", "i", conditions)
    if #conditions == 0 and #alternatives == 0 then
        form:note("If", "Always: add a condition to fire only sometimes.", false)
    end
    if condition_room then
        form:add("If", "add_if", "Add a condition", labels(CHECKS), add_condition("if"))
        if #alternatives == 0 then
            form:add("If", "add_any", "Add an OR condition", labels(CHECKS), add_condition("any"))
        end
    end
    if #alternatives > 0 then
        if #alternatives == 1 then
            form:note(OR_GROUP, "One OR condition must hold like any other: add a second to give a choice.", false)
        end
        condition_blocks(OR_GROUP, "any", "a", alternatives)
        if condition_room then
            form:add(OR_GROUP, "add_any", "Add an OR condition", labels(CHECKS), add_condition("any"))
        end
    end

    -- Do when the conditions hold, Else when they do not: each in order. An object runs one movement: a later move
    -- or turn of it in the same branch replaces an earlier one.
    local actions, otherwise = list_of(rule["do"]), list_of(rule["else"])
    local action_room = #actions + #otherwise < MAX_ACTIONS
    local function action_blocks(group, list, prefix, entries)
        local moved, replace_told = {}, false
        for i, a in ipairs(entries) do
            local key = prefix .. i
            local spec = by(ACTIONS, "action", a.action) or ACTIONS[1]
            form:block(group, key, spec.label, true, i > 1, i < #entries)
            local function act(r)
                return r[list][i]
            end
            local name = a.action
            if spec.family then
                local label = spec.family == "spawnable" and "Entity"
                    or FAMILY_NAMES[spec.family]:gsub("^%l", string.upper)
                form:reference(session, group, key .. "_entity", label, spec.family, a.entity, function(r, id)
                    act(r).entity = id
                end)
            end
            if name == "move" then
                local to = a.to ~= nil
                form:choice(group, key .. "_motion", "Motion", { "By", "To" }, to and "To" or "By", function(r, v)
                    local now = act(r)
                    local values = now.by or now.to or { 0, 0, 0 }
                    now.by, now.to = nil, nil
                    if v == "To" then
                        -- An offset may lie past the world; a place may not.
                        for i = 1, 3 do
                            values[i] = math.min(WORLD_MAX[i], math.max(WORLD_MIN[i], values[i]))
                        end
                        now.to = values
                    else
                        now.by = values
                    end
                end)
                local low = to and WORLD_MIN or BY_MIN
                local high = to and WORLD_MAX or BY_MAX
                vector(form, group, key .. "_", to and "To" or "By", a.to or a.by, low, high, function(r)
                    local now = act(r)
                    return now.to or now.by
                end)
                form:choice(group, key .. "_turn", "Turn", TURNS, a.rot and "To" or "Keep", function(r, v)
                    local now = act(r)
                    now.rot = v == "To" and (now.rot or { 0, 0, 0 }) or nil
                end)
                if a.rot then
                    vector(form, group, key .. "_r", "Turn to", a.rot, -ROT_MAX, ROT_MAX, function(r)
                        return act(r).rot
                    end)
                end
                form:number(group, key .. "_ms", "Time, ms", a.ms or 1000, 1, 3600000, true, function(r, v)
                    act(r).ms = v
                end)
            elseif name == "rotate" then
                vector(form, group, key .. "_", "Rotation", a.rot, -ROT_MAX, ROT_MAX, function(r)
                    local now = act(r)
                    now.rot = now.rot or { 0, 0, 0 }
                    return now.rot
                end)
                form:number(group, key .. "_ms", "Time, ms", a.ms or 1000, 1, 3600000, true, function(r, v)
                    act(r).ms = v
                end)
            elseif name == "set_var" or name == "add_var" then
                local int_only = name == "add_var"
                local var = var_of(session, a.var)
                form:logic_ref(
                    session,
                    group,
                    key .. "_var",
                    "Variable",
                    "variable",
                    a.var,
                    int_only and whole_only or nil,
                    function(r, v)
                        local now = act(r)
                        now.var = v
                        if int_only then
                            now.value = type(now.value) == "number" and math.tointeger(now.value) or 1
                        else
                            now.value = kept_value(var_of(session, v), now.value)
                        end
                    end
                )
                if int_only then
                    form:number(
                        group,
                        key .. "_value",
                        "Add",
                        math.tointeger(a.value) or 0,
                        -BIG,
                        BIG,
                        true,
                        function(r, v)
                            act(r).value = v
                        end
                    )
                else
                    value_field(form, group, key .. "_value", "Value", var, a.value, function(r, v)
                        act(r).value = v
                    end)
                end
            elseif name == "timer_start" or name == "timer_stop" then
                form:logic_ref(session, group, key .. "_timer", "Timer", "timer", a.timer, nil, function(r, v)
                    act(r).timer = v
                end)
                if name == "timer_start" then
                    form:number(group, key .. "_seconds", "Seconds", a.seconds or 10, 0.05, 86400, false, function(r, v)
                        act(r).seconds = v
                    end)
                end
            elseif name == "message" then
                form:text(group, key .. "_text", "Text", a.text, MESSAGE_LEN, function(r, v)
                    if v == "" then
                        return "a message needs its text"
                    end
                    act(r).text = v
                end)
                form:text(group, key .. "_sub", "Subtitle", a.subtitle, SUBTITLE_LEN, function(r, v)
                    act(r).subtitle = v ~= "" and v or nil
                end)
                form:number(group, key .. "_seconds", "Seconds", a.seconds or 3, 0.5, 300, false, function(r, v)
                    act(r).seconds = v
                end)
            elseif name == "give_weapon" then
                form:number(group, key .. "_weapon", "Weapon", a.weapon or 22, 1, 46, true, function(r, v)
                    if v >= 19 and v <= 21 then
                        return "weapons 19 to 21 cannot be given"
                    end
                    act(r).weapon = v
                end)
                form:number(group, key .. "_ammo", "Ammo", a.ammo or 0, 0, 65535, true, function(r, v)
                    act(r).ammo = v
                end)
            elseif name == "set_health" then
                form:number(group, key .. "_value", "Health", a.value or 100, 0, 200, false, function(r, v)
                    act(r).value = v
                end)
            elseif name == "attach_bone" then
                form:choice(group, key .. "_bone", "Bone", BONES, a.bone or "spine", function(r, v)
                    act(r).bone = v
                end)
                vector(form, group, key .. "_o", "Offset", a.offset, -100, 100, function(r)
                    local now = act(r)
                    now.offset = now.offset or { 0, 0, 0 }
                    return now.offset
                end)
                vector(form, group, key .. "_r", "Rotation", a.rot, -ROT_MAX, ROT_MAX, function(r)
                    local now = act(r)
                    now.rot = now.rot or { 0, 0, 0 }
                    return now.rot
                end)
            elseif name == "success" or name == "fail" then
                form:choice(
                    group,
                    key .. "_to",
                    "For",
                    { TARGETS.player, TARGETS.all },
                    TARGETS[a.to or "player"],
                    function(r, v)
                        act(r).to = v == TARGETS.all and "all" or nil
                    end
                )
            elseif name == "signal" then
                form:text(group, key .. "_name", "Signal", a.name, NAME_LEN, function(r, v)
                    if not valid_name(v) then
                        return "a signal's name is 1 to 32 of a-z, 0-9 and _"
                    end
                    act(r).name = v
                end)
            end
            if name == "message" then
                form:choice(
                    group,
                    key .. "_to",
                    "For",
                    { TARGETS.player, TARGETS.all },
                    TARGETS[a.to or "player"],
                    function(r, v)
                        act(r).to = v == TARGETS.all and "all" or nil
                    end
                )
            end
            if (name == "move" or name == "rotate") and a.entity then
                if moved[a.entity] and not replace_told then
                    replace_told = true
                    form:note(
                        group,
                        ("This replaces the movement of action %d: a Move that turns too does both at once."):format(
                            moved[a.entity]
                        ),
                        true
                    )
                end
                moved[a.entity] = i
            end
            need_note(group, a)
        end
    end
    local function add_action(list)
        return function(r, v)
            local spec = by(ACTIONS, "label", v)
            local entry = { action = spec.action }
            if spec.action == "move" then
                entry.by = { 0, 0, 0 }
            elseif spec.action == "set_var" or spec.action == "add_var" then
                local names = var_names(s, spec.action == "add_var")
                if #names == 0 then
                    return spec.action == "add_var" and "declare a whole number variable first"
                        or "declare a variable first: Library, Logic, Variable"
                end
                entry.var = names[1]
                entry.value = spec.action == "add_var" and 1 or default_value(var_of(session, names[1]))
            elseif spec.action == "timer_start" or spec.action == "timer_stop" then
                if #s.timers == 0 then
                    return "declare a timer first: Library, Logic, Timer"
                end
                entry.timer = s.timers[1].name
                entry.seconds = spec.action == "timer_start" and 10 or nil
            elseif spec.action == "message" then
                entry.text = "Message"
            elseif spec.action == "give_weapon" then
                entry.weapon, entry.ammo = 22, 50
            elseif spec.action == "set_health" then
                entry.value = 100
            elseif spec.action == "attach_bone" then
                entry.bone = "spine"
            elseif spec.action == "signal" then
                entry.name = "signal"
            end
            r[list] = list_of(r[list])
            r[list][#r[list] + 1] = entry
        end
    end
    action_blocks("Do", "do", "d", actions)
    if action_room then
        form:add("Do", "add_do", "Add an action", labels(ACTIONS), add_action("do"))
    end
    local conditional = #conditions + #alternatives > 0
    if not conditional and #otherwise > 0 then
        form:note("Else", "With no condition the rule always takes Do, so these never run.", true)
    elseif conditional and #otherwise == 0 then
        form:note("Else", "When the conditions do not hold, nothing runs.", false)
    end
    action_blocks("Else", "else", "e", otherwise)
    if action_room and (conditional or #otherwise > 0) then
        form:add("Else", "add_else", "Add an action", labels(ACTIONS), add_action("else"))
    end
    -- Each setter works on the rule in the section being edited.
    form.at = function(s2)
        return s2.rules[index]
    end
    return form
end

local function var_form(session, var, index)
    local form = new_form()
    local s = session.scenario
    form:text("Variable", "name", "Name", var.name, NAME_LEN, function(v_, value, s2)
        if not valid_name(value) then
            return "a name is 1 to 32 of a-z, 0-9 and _"
        end
        if names_taken(s2)[value] then
            return "a variable or a timer has this name already"
        end
        -- What named the old name names the new one.
        for _, rule in ipairs(s2.rules) do
            for _, block in ipairs(all_blocks(rule)) do
                if block.var == v_.name then
                    block.var = value
                end
            end
        end
        v_.name = value
    end)
    form:choice(
        "Variable",
        "scope",
        "For",
        { "Everyone", "Each player" },
        var.scope == "player" and "Each player" or "Everyone",
        function(v_, value)
            v_.scope = value == "Each player" and "player" or "shared"
        end
    )
    form:choice(
        "Variable",
        "type",
        "Holds",
        { "A flag", "A whole number" },
        is_int(var) and "A whole number" or "A flag",
        function(v_, value)
            v_.type = value == "A whole number" and "int" or "flag"
            v_.initial = default_value(v_)
        end
    )
    value_field(form, "Variable", "initial", "Starts as", var, var.initial, function(v_, value)
        v_.initial = value
    end)
    local users = 0
    for _, rule in ipairs(s.rules) do
        for _, block in ipairs(all_blocks(rule)) do
            users = users + (block.var == var.name and 1 or 0)
        end
    end
    form:note("Variable", users > 0 and ("Used " .. users .. " times by the rules.") or "No rule uses it yet.", false)
    form.at = function(s2)
        return s2.vars[index]
    end
    return form
end

local function timer_form(timer, index)
    local form = new_form()
    form:text("Timer", "name", "Name", timer.name, NAME_LEN, function(t_, value, s2)
        if not valid_name(value) then
            return "a name is 1 to 32 of a-z, 0-9 and _"
        end
        if names_taken(s2)[value] then
            return "a variable or a timer has this name already"
        end
        for _, rule in ipairs(s2.rules) do
            if rule.when.timer == t_.name then
                rule.when.timer = value
            end
            for _, a in ipairs(blocks_of(rule, ACTION_LISTS)) do
                if a.timer == t_.name then
                    a.timer = value
                end
            end
        end
        t_.name = value
    end)
    form:choice(
        "Timer",
        "scope",
        "For",
        { "Everyone", "Each player" },
        timer.scope == "player" and "Each player" or "Everyone",
        function(t_, value)
            t_.scope = value == "Each player" and "player" or "shared"
        end
    )
    form:text("Timer", "hud", "On the HUD", timer.hud, HUD_LEN, function(t_, value)
        t_.hud = value ~= "" and value or nil
    end)
    form:note("Timer", "A label on the HUD shows its countdown; empty shows none.", false)
    form.at = function(s2)
        return s2.timers[index]
    end
    return form
end

-- An entry of the last play's log: what fired, how far it got and why it stopped, and the way to its rule.
local function log_form(session, entry)
    local form = new_form()
    local rule = entry.rule and by(session.scenario.rules, "id", entry.rule)
    if rule then
        form:field({
            type = "reference",
            group = "Rule",
            key = "rule",
            label = "Rule",
            value = rule.id,
            kind = "rule",
            shown = cut(rule.id .. "  " .. rule_name(rule), SHOWN_LEN),
            go = true,
        }, nil)
    elseif entry.rule then
        form:note("Rule", "The rule " .. entry.rule .. " is gone since.", true)
    end
    if entry.report then
        if entry.dropped then
            form:note(
                "Report",
                ("%s: the log keeps the last %d and how the run ended."):format(entry.report, MAX_LOG),
                false
            )
        else
            form:note("Report", cut(entry.report, NOTE_LEN), true)
        end
        return form
    end
    local trigger = by(EVENTS, "event", entry.event)
    form:note(
        "When",
        (trigger and trigger.label or entry.event)
            .. (entry.player and (", for player " .. entry.player) or ", for nobody")
            .. ".",
        false
    )
    -- An error is the check's unless an action failed with it.
    local checked = entry.error and not entry.failed_do
    if entry.failed_if and checked then
        form:note("If", cut(("Condition %d failed: %s"):format(entry.failed_if, entry.error), NOTE_LEN), true)
    elseif entry.failed_any and checked then
        form:note("If", cut("An OR condition failed: " .. entry.error, NOTE_LEN), true)
    elseif entry.failed_if then
        form:note("If", ("Condition %d did not hold."):format(entry.failed_if), true)
    elseif entry.failed_any then
        form:note("If", "None of the OR conditions held.", true)
    else
        form:note("If", "Every condition held.", false)
    end
    local branch = entry.branch == "else" and "Else" or "Do"
    if entry.failed_do then
        local text = entry.done == 0 and ("Action %d failed: %s"):format(entry.failed_do, entry.error)
            or ("Actions 1 to %d ran; action %d failed: %s"):format(entry.done, entry.failed_do, entry.error)
        form:note(branch, cut(text, NOTE_LEN), true)
    elseif entry.branch then
        form:note(branch, (entry.done == 1 and "1 action ran." or entry.done .. " actions ran."), false)
    elseif checked then
        form:note("Do", "No action ran: a condition could not be checked.", true)
    elseif entry.failed_if or entry.failed_any then
        form:note("Else", "No action ran: the rule has nothing under Else.", false)
    else
        form:note("Do", "The rule has no action.", false)
    end
    if entry.outcome then
        form:note("Outcome", entry.outcome == "success" and "It succeeded." or "It failed.", entry.outcome == "fail")
    elseif entry.ended then
        form:note("Outcome", "The player's part or the scenario ended before the rest.", false)
    end
    return form
end

local function form_of(session, found)
    if found.kind == "rule" then
        return rule_form(session, found.item, found.index)
    elseif found.kind == "variable" then
        return var_form(session, found.item, found.index)
    elseif found.kind == "log" then
        return log_form(session, found.item)
    end
    return timer_form(found.item, found.index)
end

-- Where the lines of a rule go: its trigger's entity first, the source of the lines, then what it names.
local function links(session, rule)
    local out, seen = {}, {}
    local function link(id, from)
        if not id or seen[id] then
            return
        end
        local record = env.record(session, id)
        local pos = record and env.where(record)
        if not pos then
            return
        end
        seen[id] = true
        out[#out + 1] = {
            type = "link",
            kind = env.shown_kind(record),
            pos = pos,
            name = env.label(record),
            from = from or nil,
            on_demand = record.spawn == false or nil,
        }
    end
    link(rule.when.entity, true)
    for _, block in ipairs(all_blocks(rule)) do
        link(block.entity, false)
    end
    return out
end

-- The inspector's form of a logic row, as `dlmp.studio_form` takes it.
function M.form(session, found, rev)
    local form = form_of(session, found)
    local fields = form.fields
    if found.kind == "rule" then
        for _, link in ipairs(links(session, found.item)) do
            fields[#fields + 1] = link
        end
    end
    local title
    if found.kind == "rule" then
        title = rule_name(found.item)
    elseif found.kind == "log" then
        title = found.item.report and "Report of the run" or ("Firing of " .. found.item.rule)
    else
        title = found.item.name
    end
    local log = found.kind == "log"
    return {
        rev = rev,
        id = M.row_of(found),
        title = cut(title, SHOWN_LEN),
        kind = log and "rule" or found.kind,
        duplicate = not log,
        delete = not log,
        fields = fields,
    }
end

-- The branch whose actions the author changed last in the rule of `found`, for the preview.
local function note_branch(session, found, key)
    local prefix = key:match("^([de])%d") or (key == "add_do" and "d") or (key == "add_else" and "e")
    if found.kind == "rule" and prefix then
        session.worn_branch = session.worn_branch or {}
        session.worn_branch[found.item.id] = prefix == "e" and "else" or "do"
    end
end

-- A field's new value, already of its type and within its limits: why it was refused, or nothing.
function M.set_field(session, found, key, value)
    note_branch(session, found, key)
    local form = form_of(session, found)
    local set = form.setters[key]
    if not set then
        return "it has no " .. key
    end
    local why = edit(session, function(s)
        return set(form.at(s), value, s)
    end)
    -- A renamed variable or timer is a row of another id: the selection follows it.
    if not why and session.logic_selected == M.row_of(found) then
        session.logic_selected = row_id(found.kind, form.at(session.scenario))
    end
    return why
end

-- Removes or moves a condition or an action.
function M.block(session, found, key, op)
    if found.kind ~= "rule" then
        return "it has no " .. key
    end
    if key == "rule" then
        return edit(session, function(s)
            local to = op == "up" and found.index - 1 or found.index + 1
            if op == "remove" or not s.rules[to] then
                return "it is at the end already"
            end
            s.rules[found.index], s.rules[to] = s.rules[to], s.rules[found.index]
        end)
    end
    note_branch(session, found, key)
    local list_key = LIST_OF_PREFIX[key:sub(1, 1)]
    local index = math.tointeger(tonumber(key:sub(2)))
    return edit(session, function(s)
        local list = list_key and list_of(s.rules[found.index][list_key]) or {}
        if not index or not list[index] then
            return "it has no " .. key
        end
        if op == "remove" then
            table.remove(list, index)
        else
            local to = op == "up" and index - 1 or index + 1
            if not list[to] then
                return "it is at the end already"
            end
            list[index], list[to] = list[to], list[index]
        end
        s.rules[found.index][list_key] = #list > 0 and list or nil
    end)
end

-- What a rule's `attach_bone` actions put on the player: the object of the map each names and where it sits. A firing
-- runs one branch, so the preview wears one: the branch the author changed last, else Do, else Else.
function M.worn(session, found)
    if found.kind ~= "rule" then
        return {}
    end
    local function worn(list)
        local out = {}
        for _, a in ipairs(list_of(found.item[list])) do
            if a.action == "attach_bone" and fits(session, "object", a.entity) then
                out[#out + 1] = {
                    record = env.record(session, a.entity),
                    bone = a.bone or "spine",
                    offset = a.offset or { 0, 0, 0 },
                    rot = a.rot or { 0, 0, 0 },
                }
            end
        end
        return out
    end
    local branch = session.worn_branch and session.worn_branch[found.item.id]
    if branch then
        return worn(branch)
    end
    local out = worn("do")
    return #out > 0 and out or worn("else")
end

-- Whether the form of `found` has a reference under `key`.
function M.has_reference(session, found, key)
    return form_of(session, found).refs[key] ~= nil
end

-- Whether the reference under `key` names a variable or a timer: its pick is a row of the Logic tab.
function M.picks_logic(session, found, key)
    local ref = form_of(session, found).refs[key]
    return ref ~= nil and ref.logic ~= nil
end

-- Whether the reference under `key` can name `record`: the scene list offers only what fits.
function M.fits_pick(session, found, key, record)
    local ref = form_of(session, found).refs[key]
    return ref ~= nil and ref.family ~= nil and fits(session, ref.family, record.id)
end

-- The declared variable or timer a logic row names, if the reference under `key` takes it, and why not.
local function logic_pick(session, ref, id)
    local found = M.find(session, id)
    if not found or found.kind ~= ref.logic then
        return nil, "pick a " .. ref.logic .. " on the Logic tab"
    end
    local why = ref.why and ref.why(found.item)
    if why then
        return nil, why
    end
    return found.item
end

-- Whether the logic row `id` fits the reference under `key`.
function M.fits_row(session, found, key, id)
    local ref = form_of(session, found).refs[key]
    return ref ~= nil and ref.logic ~= nil and logic_pick(session, ref, id) ~= nil
end

-- The entity or the logic row picked for a reference: why it does not fit, or nothing.
function M.pick(session, found, key, record, id)
    note_branch(session, found, key)
    local form = form_of(session, found)
    local ref = form.refs[key]
    if not ref then
        return "it has no " .. key
    end
    local value
    if ref.logic then
        local item, why = logic_pick(session, ref, id)
        if not item then
            return why
        end
        value = item.name
    elseif not record or not fits(session, ref.family, record.id) then
        return "pick a " .. FAMILY_NAMES[ref.family] .. " of the map"
    else
        value = record.id
    end
    return edit(session, function(s)
        return ref.set(form.at(s), value)
    end)
end

return M
