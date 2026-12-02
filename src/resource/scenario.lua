-- The scenario executor (docs/adr/0077-map-scenarios-run-in-the-loading-resource.md). It runs in the VM of the resource
-- that loaded the map and uses only what any resource has: the public `dlmp` API and the `Map` handle. The core hands it
-- a checked scenario with every default filled in and, for each rule that names something the map lacks, the reason.

local dlmp, print, pcall, error, type, ipairs, pairs = dlmp, print, pcall, error, type, ipairs, pairs
local setmetatable, tostring, floor = setmetatable, tostring, math.floor

-- How many signals one event may raise, those its rules raise included, before the rest are dropped.
local MAX_SIGNALS = 64

-- An action that ended the player's part or the instance: the rest of the firing is skipped.
local STOP = {}

---@class ScenarioInstance
---@field name string the map's name, for the log
---@field map Map
---@field on_end function|nil
---@field on_signal function|nil
---@field on_error function|nil
---@field on_trace function|nil
---@field traced integer firings begun, the `seq` of the next trace entry less one
---@field vars table<string, table> declared variables by name
---@field timers table<string, table> declared timers by name
---@field rules table[]
---@field shared_vars table<string, any>
---@field shared_timers table<string, Timer>
---@field player_vars table<integer, table<string, any>> by player id
---@field player_timers table<integer, table<string, Timer>> by player id
---@field participants table<integer, { player: Player }> each player's part, by player id; a new join is a new part
---@field hud table<integer, string> the timer whose countdown each player sees, by player id
---@field shared_shown string|nil the shared timer whose countdown the participants see
---@field worn table<integer, Object[]> objects on the players' bones, by player id
---@field given table<integer, table> checkpoints handed out, by checkpoint id
---@field handlers table[] `{ event, element, handler }` to remove at the stop
---@field firing table<table, boolean> rules running now
---@field nesting integer `fire` calls under way: an event raised inside one belongs to the same chain
---@field signals integer signals raised in this chain
---@field handling table<string, boolean> signals whose rules run now
---@field told table<string, boolean> what this chain reported about its signals already
---@field running boolean
local Instance = {}
Instance.__index = Instance

local function must(value, err)
    if value == nil or value == false then
        error(err or "refused", 0)
    end
    return value
end

local function need_player(player, what)
    if not player then
        error(what .. " needs a player, and this rule fired for nobody", 0)
    end
    return player
end

-- `in_firing`: the error of a rule's firing, which its trace entry carries; any other report is an entry of its own,
-- with the id of the rule it is about if any.
function Instance:report(text, in_firing, rule_id)
    if self.on_trace and not in_firing then
        -- After the firing under way began, before the next one.
        pcall(self.on_trace, { report = text, rule = rule_id, seq = self.traced + 0.5 })
    end
    text = "scenario " .. self.name .. ": " .. text
    print(text)
    if self.on_error then
        pcall(self.on_error, text)
    end
end

function Instance:callback(fn, ...)
    if fn then
        local ok, err = pcall(fn, ...)
        if not ok then
            self:report("a callback of the game mode failed: " .. tostring(err))
        end
    end
end

-- Variables and timers ------------------------------------------------------------------------------------------------

function Instance:slot_of(declared, shared, personal, name, player)
    local def = declared[name]
    if def.scope == "player" then
        return personal[need_player(player, name):id()]
    end
    return shared
end

function Instance:get_var(name, player)
    return self:slot_of(self.vars, self.shared_vars, self.player_vars, name, player)[name]
end

function Instance:set_var(name, value, player)
    self:slot_of(self.vars, self.shared_vars, self.player_vars, name, player)[name] = value
end

function Instance:timer_players(def, player)
    if def.scope == "player" then
        return { player }
    end
    return self:players()
end

-- A player's HUD shows one countdown: the timer that started last there.
function Instance:show_countdown(p, name, ms)
    dlmp.show_countdown(p, { duration_ms = ms, label = self.timers[name].hud })
    self.hud[p:id()] = name
end

-- Forgets `name`'s countdown where it is still the one shown, and hides it unless the client did at zero (`shown`).
function Instance:hide_countdown(p, name, shown)
    local id = p:id()
    if self.hud[id] == name then
        self.hud[id] = nil
        if shown then
            dlmp.hide_countdown(p)
        end
    end
end

function Instance:forget_shared(name)
    if self.shared_shown == name then
        self.shared_shown = nil
    end
end

function Instance:timer_start(name, seconds, player)
    local def = self.timers[name]
    local slot = self:slot_of(self.timers, self.shared_timers, self.player_timers, name, player)
    if slot[name] then
        slot[name]:cancel()
    end
    local ms = floor(seconds * 1000)
    slot[name] = dlmp.set_timer(ms, 1, function()
        slot[name] = nil
        if def.hud then
            self:forget_shared(name)
            for _, p in ipairs(self:timer_players(def, player)) do
                self:hide_countdown(p, name, false)
            end
        end
        self:begin()
        self:fire("timer", def.scope == "player" and player or nil, function(when)
            return when.timer == name
        end)
    end)
    if def.hud then
        if def.scope == "shared" then
            self.shared_shown = name
        end
        for _, p in ipairs(self:timer_players(def, player)) do
            self:show_countdown(p, name, ms)
        end
    end
end

function Instance:timer_stop(name, player)
    local def = self.timers[name]
    local slot = self:slot_of(self.timers, self.shared_timers, self.player_timers, name, player)
    if not slot[name] then
        return
    end
    slot[name]:cancel()
    slot[name] = nil
    if def.hud then
        self:forget_shared(name)
        for _, p in ipairs(self:timer_players(def, player)) do
            self:hide_countdown(p, name, true)
        end
    end
end

-- Conditions ----------------------------------------------------------------------------------------------------------

local CHECKS = {}

function CHECKS.var(inst, c, player)
    local v, w = inst:get_var(c.var, player), c.value
    if c.op == "eq" then
        return v == w
    elseif c.op == "ne" then
        return v ~= w
    elseif c.op == "lt" then
        return v < w
    end
    return v >= w
end

function CHECKS.in_vehicle(inst, c, player)
    local seat = need_player(player, "in_vehicle"):vehicle()
    if not seat then
        return false
    end
    if not c.entity then
        return true
    end
    local wanted = inst.map:vehicle(c.entity)
    return wanted ~= nil and wanted:id() == seat:id()
end

-- Actions -------------------------------------------------------------------------------------------------------------

local ACTIONS = {}

local function object_of(inst, id)
    return must(inst.map:object(id), "the object " .. id .. " is not in the world")
end

function ACTIONS.move(inst, a)
    local o = object_of(inst, a.entity)
    local x, y, z = o:position()
    if a.by then
        x, y, z = x + a.by[1], y + a.by[2], z + a.by[3]
    else
        x, y, z = a.to[1], a.to[2], a.to[3]
    end
    if a.rot then
        must(o:move(x, y, z, a.ms, a.rot[1], a.rot[2], a.rot[3]))
    else
        must(o:move(x, y, z, a.ms))
    end
end

function ACTIONS.rotate(inst, a)
    local o = object_of(inst, a.entity)
    local x, y, z = o:position()
    must(o:move(x, y, z, a.ms, a.rot[1], a.rot[2], a.rot[3]))
end

function ACTIONS.spawn(inst, a)
    must(inst.map:spawn(a.entity))
end

function ACTIONS.despawn(inst, a)
    must(inst.map:despawn(a.entity))
end

function ACTIONS.set_var(inst, a, player)
    inst:set_var(a.var, a.value, player)
end

function ACTIONS.add_var(inst, a, player)
    inst:set_var(a.var, inst:get_var(a.var, player) + a.value, player)
end

function ACTIONS.timer_start(inst, a, player)
    inst:timer_start(a.timer, a.seconds, player)
end

function ACTIONS.timer_stop(inst, a, player)
    inst:timer_stop(a.timer, player)
end

function ACTIONS.message(inst, a, player)
    local spec = { title = a.text, subtitle = a.subtitle, duration_ms = floor(a.seconds * 1000) }
    if a.to == "all" then
        for _, p in ipairs(inst:players()) do
            dlmp.show_announcement(p, spec)
        end
    else
        must(dlmp.show_announcement(need_player(player, "message"), spec))
    end
end

function ACTIONS.give_checkpoint(inst, a, player)
    local cp = must(inst.map:give_checkpoint(a.entity, need_player(player, "give_checkpoint")))
    inst.given[cp:id()] = { id = a.entity, player = player:id(), handle = cp }
end

function ACTIONS.teleport(inst, a, player)
    need_player(player, "teleport")
    for _, p in ipairs(inst.map:points()) do
        if p.id == a.entity then
            must(player:teleport({ x = p.x, y = p.y, z = p.z, heading = p.heading, interior = p.interior }))
            return
        end
    end
    error("the point " .. a.entity .. " is gone", 0)
end

function ACTIONS.give_weapon(_, a, player)
    must(need_player(player, "give_weapon"):give_weapon(a.weapon, a.ammo, true))
end

function ACTIONS.set_health(_, a, player)
    must(need_player(player, "set_health"):set_health(a.value))
end

function ACTIONS.attach_bone(inst, a, player)
    need_player(player, "attach_bone")
    local model = a.model
    if a.model_resource then
        model =
            must(dlmp.get_model(a.model, a.model_resource), "the resource " .. a.model_resource .. " is not running")
    end
    local worn = must(dlmp.create_object({
        model = model,
        scale = a.scale,
        attach_to = player,
        bone = a.bone,
        x = a.offset[1],
        y = a.offset[2],
        z = a.offset[3],
        rx = a.rot[1],
        ry = a.rot[2],
        rz = a.rot[3],
    }))
    local list = inst.worn[player:id()]
    list[#list + 1] = worn
end

function ACTIONS.success(inst, a, player)
    inst:outcome("success", a.to, player)
    return STOP
end

function ACTIONS.fail(inst, a, player)
    inst:outcome("fail", a.to, player)
    return STOP
end

function ACTIONS.signal(inst, a, player, part)
    if not inst:may_signal(a.name) then
        return
    end
    inst:callback(inst.on_signal, a.name, player)
    -- The game mode may have ended the part or begun a new one: the signal belongs to the part that sent it.
    if not inst:active(player, part) then
        return STOP
    end
    inst:deliver(a.name, player)
end

-- Rules ---------------------------------------------------------------------------------------------------------------

-- Whether rules may still run for `player` (nil for nobody): the instance runs and the player still has the `part`
-- the event came for, not a new one the game mode began meanwhile.
function Instance:active(player, part)
    return self.running and (player == nil or self.participants[player:id()] == part)
end

-- An event from outside starts a new signal chain; one raised by an action of a running rule continues it.
function Instance:begin()
    if self.nesting == 0 then
        self.signals = 0
        self.handling = {}
        self.told = {}
    end
end

-- Reports `key`'s `text` once in this chain.
function Instance:tell(key, text)
    if not self.told[key] then
        self.told[key] = true
        self:report(text)
    end
end

-- Whether a signal may go: one its own rules are still running for would loop, and the chain has a budget.
function Instance:may_signal(name)
    if self.handling[name] then
        self:tell(
            "loop " .. name,
            ("signal '%s' is sent again by a rule it runs: a loop; the repeat is dropped"):format(name)
        )
        return false
    end
    if self.signals >= MAX_SIGNALS then
        self:tell("budget", ("one event raised %d signals; the rest are dropped"):format(MAX_SIGNALS))
        return false
    end
    self.signals = self.signals + 1
    return true
end

function Instance:deliver(name, player)
    self.handling[name] = true
    self:fire("signal", player, function(when)
        return when.name == name
    end)
    self.handling[name] = nil
end

-- Whether the rule's conditions hold: each of `if` and, when `any` has some, one of those. Nil when a check failed.
function Instance:holds(rule, player, entry)
    for i, c in ipairs(rule.conditions) do
        local ok, holds = pcall(CHECKS[c.check], self, c, player)
        if not ok then
            entry.failed_if, entry.error = i, tostring(holds)
            self:report(("rule %s, if %d (%s): %s"):format(rule.id, i, c.check, entry.error), true)
            return nil
        end
        if not holds then
            entry.failed_if = i
            return false
        end
    end
    if #rule.any == 0 then
        return true
    end
    for i, c in ipairs(rule.any) do
        local ok, holds = pcall(CHECKS[c.check], self, c, player)
        if not ok then
            entry.failed_any, entry.error = true, tostring(holds)
            self:report(("rule %s, any %d (%s): %s"):format(rule.id, i, c.check, entry.error), true)
            return nil
        end
        if holds then
            return true
        end
    end
    entry.failed_any = true
    return false
end

-- Runs the rule's conditions, then the actions of the branch they chose while those succeed: `do` when they hold,
-- `else` when they do not. A check that failed runs neither. `entry` gathers what happened for the trace.
function Instance:run_rule(rule, player, part, entry)
    local holds = self:holds(rule, player, entry)
    if holds == nil then
        return
    end
    local branch = holds and "do" or "else"
    local actions = holds and rule.actions or rule.otherwise
    if #actions == 0 then
        return
    end
    entry.branch = branch
    for i, a in ipairs(actions) do
        if not self:active(player, part) then
            entry.ended = true
            return
        end
        local ok, result = pcall(ACTIONS[a.action], self, a, player, part)
        if not ok then
            entry.failed_do, entry.error = i, tostring(result)
            self:report(("rule %s, %s %d (%s): %s"):format(rule.id, branch, i, a.action, entry.error), true)
            return
        end
        entry.done = i
        if result == STOP then
            if a.action == "success" or a.action == "fail" then
                entry.outcome = a.action
            else
                entry.ended = true
            end
            return
        end
    end
end

function Instance:run(rule, player, part)
    -- The entry goes once the firing is over; `seq` keeps the order the firings began in, nested ones after theirs.
    self.traced = self.traced + 1
    local entry = { seq = self.traced, rule = rule.id, name = rule.name, event = rule.when.event, player = player }
    entry.done = 0
    self:run_rule(rule, player, part, entry)
    self:callback(self.on_trace, entry)
end

-- Runs the rules of `event` that `matches` accepts, in the document's order, for `player` (nil for nobody).
function Instance:fire(event, player, matches)
    local part = player and self:part_of(player)
    if not self.running or (player and not part) then
        return
    end
    self.nesting = self.nesting + 1
    for _, rule in ipairs(self.rules) do
        -- An earlier rule may have ended the player's part or the instance.
        if not self:active(player, part) then
            break
        end
        if rule.live and rule.when.event == event and not self.firing[rule] and (not matches or matches(rule.when)) then
            -- A rule does not fire itself again through an event its own actions raise.
            self.firing[rule] = true
            self:run(rule, player, part)
            self.firing[rule] = nil
        end
    end
    self.nesting = self.nesting - 1
end

-- `when.entity` names the map entity `element` must be; none matches any.
function Instance:is(lookup, when, element)
    if not when.entity then
        return true
    end
    local wanted = lookup(self.map, when.entity)
    return wanted ~= nil and element ~= nil and wanted:id() == element:id()
end

-- Participants and outcomes -------------------------------------------------------------------------------------------

-- The player's part, if this connection takes part: a player id is reused after its player leaves, and a handle of
-- the old connection is not the new participant.
function Instance:part_of(player)
    local part = self.participants[player:id()]
    if part and part.player == player then
        return part
    end
end

function Instance:players()
    local list = {}
    for _, part in pairs(self.participants) do
        list[#list + 1] = part.player
    end
    return list
end

function Instance:join(player)
    if not self.running then
        return nil, "the scenario is not running"
    end
    local id = player:id()
    if self:part_of(player) then
        return true
    end
    if not player:name() then
        return nil, "the player is not connected"
    end
    if self.participants[id] then
        return nil, "another player with this id still takes part"
    end
    self.participants[id] = { player = player }
    local vars = {}
    for name, def in pairs(self.vars) do
        if def.scope == "player" then
            vars[name] = def.initial
        end
    end
    self.player_vars[id] = vars
    self.player_timers[id] = {}
    self.worn[id] = {}
    local shown = self.shared_shown and self.shared_timers[self.shared_shown]
    if shown and shown:remaining_ms() > 0 then
        self:show_countdown(player, self.shared_shown, shown:remaining_ms())
    end
    self:begin()
    self:fire("join", player)
    return true
end

-- Ends the player's part: its timers, countdowns, worn objects and checkpoints go, its variables are dropped.
function Instance:drop(player)
    local id = player:id()
    for _, timer in pairs(self.player_timers[id]) do
        timer:cancel()
    end
    if self.hud[id] then
        self.hud[id] = nil
        dlmp.hide_countdown(player)
    end
    for _, worn in ipairs(self.worn[id]) do
        dlmp.destroy_object(worn)
    end
    for cp, given in pairs(self.given) do
        if given.player == id then
            self.given[cp] = nil
            dlmp.destroy_checkpoint(given.handle)
        end
    end
    self.participants[id] = nil
    self.player_vars[id] = nil
    self.player_timers[id] = nil
    self.worn[id] = nil
end

function Instance:leave(player)
    local part = self:part_of(player)
    if not part then
        return true
    end
    self:begin()
    self:fire("leave", player)
    -- A `leave` rule may have ended the part with an outcome already, and `on_end` may have begun a new one.
    if self.participants[player:id()] == part then
        self:drop(player)
    end
    return true
end

-- The player's part ends at once, without `leave` rules: an outcome is the last thing a part reports.
function Instance:outcome(outcome, to, player)
    if to == "all" then
        self:stop()
        self:callback(self.on_end, outcome, nil)
    else
        self:drop(need_player(player, outcome))
        self:callback(self.on_end, outcome, player)
    end
end

function Instance:signal(name, player)
    if not self.running then
        return nil, "the scenario is not running"
    end
    if type(name) ~= "string" then
        error("signal needs a name", 2)
    end
    if player and not self:part_of(player) then
        return nil, "the player does not take part"
    end
    self:begin()
    if not self:may_signal(name) then
        return nil, "the signal was dropped: it loops or the event raised too many"
    end
    self:deliver(name, player)
    return true
end

function Instance:is_running()
    return self.running
end

-- Ends the instance without running `leave` rules; the map's entities stay as they are.
function Instance:stop()
    if not self.running then
        return
    end
    self.running = false
    for _, p in ipairs(self:players()) do
        self:drop(p)
    end
    for name, timer in pairs(self.shared_timers) do
        timer:cancel()
        self.shared_timers[name] = nil
    end
    for _, h in ipairs(self.handlers) do
        dlmp.remove_event_handler(h[1], h[2], h[3])
    end
end

-- Events --------------------------------------------------------------------------------------------------------------

function Instance:on(event, element, fn)
    local function handler(...)
        self:begin()
        fn(...)
    end
    must(dlmp.add_event_handler(event, element, handler))
    self.handlers[#self.handlers + 1] = { event, element, handler }
end

local function colshape(map, id)
    return map:colshape(id)
end

local function vehicle(map, id)
    return map:vehicle(id)
end

local function pickup(map, id)
    return map:pickup(id)
end

local function object(map, id)
    return map:object(id)
end

function Instance:subscribe()
    local root, own = dlmp.root, dlmp.resource_root
    for _, edge in ipairs({ "enter", "leave" }) do
        self:on("colshape_" .. edge, own, function(shape, player)
            if player then
                self:fire("zone_" .. edge, player, function(when)
                    return self:is(colshape, when, shape)
                end)
            end
        end)
    end
    self:on("checkpoint_enter", own, function(player, cp)
        local given = self.given[cp:id()]
        if given and given.player == player:id() then
            self.given[cp:id()] = nil
            dlmp.destroy_checkpoint(cp)
            self:fire("checkpoint_enter", player, function(when)
                return when.entity == given.id
            end)
        end
    end)
    self:on("pickup_interact", own, function(player, item)
        self:fire("pickup", player, function(when)
            return self:is(pickup, when, item)
        end)
    end)
    for _, edge in ipairs({ "enter", "exit" }) do
        self:on("player_" .. edge .. "_vehicle", root, function(player, car)
            self:fire("vehicle_" .. edge, player, function(when)
                return self:is(vehicle, when, car)
            end)
        end)
    end
    self:on("player_death", root, function(player)
        self:fire("death", player)
    end)
    self:on("object_move_end", own, function(moved)
        self:fire("move_end", nil, function(when)
            return self:is(object, when, moved)
        end)
    end)
    self:on("player_disconnect", root, function(player)
        self:leave(player)
    end)
end

-- Start ---------------------------------------------------------------------------------------------------------------

-- What the game mode holds: the documented methods only, the instance's state out of its reach.
local Public = {}
local HANDLE = { __index = Public, __metatable = false }
local states = setmetatable({}, { __mode = "k" })

function Public:join(player)
    return states[self]:join(player)
end

function Public:leave(player)
    return states[self]:leave(player)
end

function Public:signal(name, player)
    return states[self]:signal(name, player)
end

function Public:players()
    return states[self]:players()
end

function Public:is_running()
    return states[self]:is_running()
end

function Public:stop()
    states[self]:stop()
end

-- The running instance of each map; weak keys, so a map nobody holds goes with its stopped instance.
local by_map = setmetatable({}, { __mode = "k" })

local M = {}

local function callback_opt(opts, key)
    local fn = opts[key]
    if fn ~= nil and type(fn) ~= "function" then
        error("start_scenario: " .. key .. " must be a function", 3)
    end
    return fn
end

---@param map Map
---@param data table the scenario as the core checked it
---@param opts table|nil `on_end`, `on_signal`, `on_error`, `on_trace`
function M.start(map, data, opts)
    local current = by_map[map]
    if current and current.running then
        return nil, "the map's scenario is already running"
    end
    opts = opts or {}
    local self = setmetatable({
        name = data.name,
        map = map,
        on_end = callback_opt(opts, "on_end"),
        on_signal = callback_opt(opts, "on_signal"),
        on_error = callback_opt(opts, "on_error"),
        on_trace = callback_opt(opts, "on_trace"),
        traced = 0,
        vars = {},
        timers = {},
        rules = data.rules,
        shared_vars = {},
        shared_timers = {},
        player_vars = {},
        player_timers = {},
        participants = {},
        hud = {},
        worn = {},
        given = {},
        handlers = {},
        firing = {},
        nesting = 0,
        signals = 0,
        handling = {},
        told = {},
        running = true,
    }, Instance)
    for _, v in ipairs(data.vars) do
        self.vars[v.name] = v
        if v.scope == "shared" then
            self.shared_vars[v.name] = v.initial
        end
    end
    for _, t in ipairs(data.timers) do
        self.timers[t.name] = t
    end
    -- Known before the first callback: `on_error` or a `start` rule's may unload the map or start the scenario again.
    by_map[map] = self
    local handle = setmetatable({}, HANDLE)
    states[handle] = self
    for _, rule in ipairs(self.rules) do
        rule.live = rule.enabled and not rule.broken
        if rule.broken then
            self:report(("rule %s is off: %s"):format(rule.id, rule.broken), false, rule.id)
        end
    end
    if self.running then
        self:subscribe()
        self:fire("start", nil)
    end
    return handle
end

---@param map Map
function M.stop(map)
    local current = by_map[map]
    if current then
        current:stop()
    end
end

return M
