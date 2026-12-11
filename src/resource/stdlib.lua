-- The string and table functions of Lua 5.4 whose loops run in C, where the resource time limit cannot stop them.
-- Pattern matching runs in the server's matcher (patterns.rs), which checks the limit as it works; the loops here run
-- as Lua code, which the limit stops, and move elements with Lua's own table.move a bounded run at a time or, when
-- metamethods can see the order, one by one. Each library function is a C closure (`noyield`) that calls its Lua body
-- here, so code it calls back cannot yield and its errors name and point at the call as Lua's own would. Arguments,
-- results and error messages follow Lua 5.4. See docs/scripting/errors-and-sandbox.md#time-limit.
-- This file replaces library functions on purpose.
---@diagnostic disable: duplicate-set-field
local find_core, match_core, arg_message, raw_metafield, noyield = ...

local type, select, error, tostring, tonumber = type, select, error, tostring, tonumber
local getmetatable, rawget = getmetatable, rawget
local tointeger, ult, maxinteger = math.tointeger, math.ult, math.maxinteger
local format, sub, byte, raw_find, raw_rep = string.format, string.sub, string.byte, string.find, string.rep
local raw_move, concat = table.move, table.concat
local string_meta = getmetatable("")

-- Elements one call of Lua's table.move copies: the time limit is checked between two calls.
local MOVE_RUN = 1024
local PERCENT = byte("%")
-- Lua's limit on the result of string.rep (MAXSIZE of lstrlib.c).
local MAX_REP = 0x7fffffff

-- A field of the metatable of `v`, past any `__metatable` (luaL_getmetafield).
local function metafield(v, key)
    if type(v) == "string" then
        return rawget(string_meta, key)
    end
    return raw_metafield(v, key)
end

-- Levels: a body below runs under its C closure, so level 3 from a body is the caller of the library function.

-- Raises Lua's error for argument `i` of the library function `name`. `depth` counts the functions between the body
-- and this one, so the message names the function as its caller called it (luaL_argerror) and the error points at
-- that caller.
local function argerror(depth, i, name, problem)
    error(arg_message(depth + 3, i, name, problem), depth + 4)
end

local function typeerror(depth, i, name, expected, n, v)
    local got
    if i > n then
        got = "no value"
    else
        got = metafield(v, "__name")
        if type(got) ~= "string" then
            got = type(v)
        end
    end
    argerror(depth + 1, i, name, expected .. " expected, got " .. got)
end

-- The check functions below are called by the bodies themselves: depth 1.

local function checkstring(name, i, n, v)
    local t = type(v)
    if t == "string" then
        return v
    elseif t == "number" then
        return tostring(v)
    end
    typeerror(1, i, name, "string", n, v)
end

local function checkinteger(name, i, n, v)
    local r = tointeger(v)
    if r then
        return r
    elseif i <= n and tonumber(v) then
        argerror(1, i, name, "number has no integer representation")
    end
    typeerror(1, i, name, "number", n, v)
end

local function optinteger(name, i, n, v, default)
    if v == nil then
        return default
    end
    local r = tointeger(v)
    if r then
        return r
    elseif tonumber(v) then
        argerror(1, i, name, "number has no integer representation")
    end
    typeerror(1, i, name, "number", n, v)
end

-- A table, or a value whose metatable has the metamethods the function uses (checktab).
local function checktable(name, i, n, v, read, write, len)
    if type(v) == "table" then
        return
    end
    -- Every caller asks for at least one metamethod, so a value that passes has a metatable.
    if
        (not read or metafield(v, "__index") ~= nil)
        and (not write or metafield(v, "__newindex") ~= nil)
        and (not len or metafield(v, "__len") ~= nil)
    then
        return
    end
    typeerror(1, i, name, "table", n, v)
end

local function length(t)
    local n = tointeger(#t)
    if n == nil then
        error("object length is not an integer", 4)
    end
    return n
end

-- A position relative to a string of `len` bytes, from 1 (posrelatI).
local function position(pos, len)
    if pos > 0 then
        return pos
    elseif pos == 0 or pos < -len then
        return 1
    end
    return len + pos + 1
end

-- Whether metamethods of `v` see the order and number of the reads, writes and comparisons of table.move.
local function observed(v)
    return metafield(v, "__index") ~= nil or metafield(v, "__newindex") ~= nil or metafield(v, "__eq") ~= nil
end

-- `table.move(a1, f, e, t, a2)` with valid arguments, in the order Lua's own copies them. Runs of Lua's table.move
-- would read each run upward and compare `a1` with `a2` once per run, so tables whose metamethods would see that are
-- moved one element per call, which never compares.
local function move_runs(a1, f, e, t, a2)
    local tt = a2
    if tt == nil then
        tt = a1
    end
    local forward = t > e or t <= f or (a2 ~= nil and a1 ~= a2)
    if observed(a1) or observed(tt) then
        if forward then
            for i = 0, e - f do
                raw_move(a1, f + i, f + i, t + i, a2)
            end
        else
            for i = e - f, 0, -1 do
                raw_move(a1, f + i, f + i, t + i, a2)
            end
        end
        return
    end
    local count = e - f + 1
    if forward then
        local done = 0
        while done < count do
            local run = count - done
            if run > MOVE_RUN then
                run = MOVE_RUN
            end
            raw_move(a1, f + done, f + done + run - 1, t + done, a2)
            done = done + run
        end
    else
        local left = count
        while left > 0 do
            local run = left
            if run > MOVE_RUN then
                run = MOVE_RUN
            end
            left = left - run
            raw_move(a1, f + left, f + left + run - 1, t + left, a2)
        end
    end
end

-- The result of a matcher call: `nil` for no match, `false, message` for a pattern error, or the match. Tail-called by
-- a body, so level 3 is the caller of the library function.
local function found(first, ...)
    if first == false then
        error((...), 3)
    end
    return first, ...
end

local function matched(s, first, last, ...)
    if first == nil then
        return nil
    elseif first == false then
        error(last, 3)
    elseif select("#", ...) == 0 then
        return sub(s, first, last)
    end
    return ...
end

local function find(...)
    local n = select("#", ...)
    local s, p, init, plain = ...
    s = checkstring("string.find", 1, n, s)
    p = checkstring("string.find", 2, n, p)
    init = position(optinteger("string.find", 3, n, init, 1), #s)
    if init > #s + 1 then
        return nil
    end
    return found(find_core(s, p, init, plain and true or false))
end

local function match(...)
    local n = select("#", ...)
    local s, p, init = ...
    s = checkstring("string.match", 1, n, s)
    p = checkstring("string.match", 2, n, p)
    init = position(optinteger("string.match", 3, n, init, 1), #s)
    if init > #s + 1 then
        return nil
    end
    return matched(s, match_core(s, p, init, true, nil, true))
end

local function gmatch(...)
    local n = select("#", ...)
    local s, p, init = ...
    s = checkstring("string.gmatch", 1, n, s)
    p = checkstring("string.gmatch", 2, n, p)
    local len = #s
    local src = position(optinteger("string.gmatch", 3, n, init, 1), len)
    local last
    local function step(first, e, ...)
        if first == nil then
            return
        elseif first == false then
            error(e, 3)
        end
        -- Lua moves past the match before it raises an unfinished capture, so a caught error does not repeat.
        src, last = e + 1, e
        local ncap = select("#", ...)
        if ncap == 0 then
            return sub(s, first, e)
        end
        for i = 1, ncap do
            if select(i, ...) == false then
                error("unfinished capture", 3)
            end
        end
        return ...
    end
    return noyield(function()
        if src > len + 1 then
            return
        end
        return step(match_core(s, p, src, false, last, false))
    end)
end

-- The replacement string of `gsub` cut at its `%` escapes: text, capture numbers 0..9, or false for an invalid escape.
-- An escape raises its error only when a match uses it, as in Lua.
local function replacement_parts(repl)
    local parts, at = {}, 1
    while true do
        local esc = raw_find(repl, "%", at, true)
        if esc == nil then
            parts[#parts + 1] = sub(repl, at)
            return parts
        end
        parts[#parts + 1] = sub(repl, at, esc - 1)
        local c = byte(repl, esc + 1)
        if c == PERCENT then
            parts[#parts + 1] = "%"
        elseif c and c >= 48 and c <= 57 then
            parts[#parts + 1] = c - 48
        else
            parts[#parts + 1] = false
        end
        at = esc + 2
    end
end

-- Appends the replacement of one match to `out` and returns the end of the match, or nil when nothing matched.
-- Called (not tail-called) by the body of `string.gsub`, so level 4 is the caller of `string.gsub`.
local function replace(g, out, first, e, ...)
    if first == nil then
        return nil
    elseif first == false then
        error(e, 4)
    end
    local s, ncap = g.s, select("#", ...)
    out[#out + 1] = sub(s, g.pos, first - 1)
    local value
    if g.text then
        -- Cut at the first match: Lua reads the replacement only when something matched.
        local parts = g.parts or replacement_parts(g.text)
        g.parts = parts
        for i = 1, #parts do
            local part = parts[i]
            if type(part) == "string" then
                out[#out + 1] = part
            elseif part == 0 then
                out[#out + 1] = sub(s, first, e)
            elseif part == false then
                error("invalid use of '%' in replacement string", 4)
            elseif part > ncap then
                if part ~= 1 then
                    error(format("invalid capture index %%%d", part), 4)
                end
                out[#out + 1] = sub(s, first, e)
            else
                local cap = select(part, ...)
                if cap == false then
                    error("unfinished capture", 4)
                end
                out[#out + 1] = tostring(cap)
            end
        end
        g.changed = true
        return e
    elseif g.kind == "function" then
        if ncap == 0 then
            value = g.repl(sub(s, first, e))
        else
            for i = 1, ncap do
                if select(i, ...) == false then
                    error("unfinished capture", 4)
                end
            end
            value = g.repl(...)
        end
    else
        local key
        if ncap == 0 then
            key = sub(s, first, e)
        else
            key = ...
            if key == false then
                error("unfinished capture", 4)
            end
        end
        value = g.repl[key]
    end
    if not value then
        out[#out + 1] = sub(s, first, e)
        return e
    end
    local t = type(value)
    if t ~= "string" and t ~= "number" then
        error(format("invalid replacement value (a %s)", t), 4)
    end
    out[#out + 1] = tostring(value)
    g.changed = true
    return e
end

local function gsub(...)
    local n = select("#", ...)
    local s, p, repl, max_s = ...
    s = checkstring("string.gsub", 1, n, s)
    p = checkstring("string.gsub", 2, n, p)
    local kind = type(repl)
    max_s = optinteger("string.gsub", 4, n, max_s, #s + 1)
    if kind ~= "number" and kind ~= "string" and kind ~= "function" and kind ~= "table" then
        typeerror(0, 3, "string.gsub", "string/function/table", n, repl)
    end
    local g = { s = s, repl = repl, kind = kind, pos = 1, changed = false }
    if kind == "string" or kind == "number" then
        g.text = tostring(repl)
    end
    local anchor = byte(p) == 94
    local out, count, last = {}, 0, nil
    while count < max_s do
        local e = replace(g, out, match_core(s, p, g.pos, true, last, false))
        if e == nil then
            break
        end
        count = count + 1
        g.pos, last = e + 1, e
        if anchor then
            break
        end
    end
    if not g.changed then
        return s, count
    end
    out[#out + 1] = sub(s, g.pos)
    return concat(out), count
end

local function rep(...)
    local n = select("#", ...)
    local s, count, sep = ...
    s = checkstring("string.rep", 1, n, s)
    count = checkinteger("string.rep", 2, n, count)
    if sep == nil then
        sep = ""
    else
        sep = checkstring("string.rep", 3, n, sep)
    end
    if count <= 0 then
        return ""
    end
    local l = #s + #sep
    -- Lua would copy nothing `count` times.
    if l == 0 then
        return ""
    elseif l > MAX_REP // count then
        error("resulting string too large", 3)
    end
    return raw_rep(s, count, sep)
end

local function insert(...)
    local n = select("#", ...)
    local t, a, b = ...
    checktable("table.insert", 1, n, t, true, true, true)
    local e = length(t) + 1
    if n == 2 then
        t[e] = a
        return
    elseif n ~= 3 then
        error("wrong number of arguments to 'insert'", 3)
    end
    local pos = checkinteger("table.insert", 2, n, a)
    if not ult(pos - 1, e) then
        argerror(0, 2, "table.insert", "position out of bounds")
    end
    if e > pos then
        move_runs(t, pos, e - 1, pos + 1, nil)
    end
    t[pos] = b
end

local function remove(...)
    local n = select("#", ...)
    local t, p = ...
    checktable("table.remove", 1, n, t, true, true, true)
    local size = length(t)
    local pos = optinteger("table.remove", 2, n, p, size)
    if pos ~= size and ult(size, pos - 1) then
        argerror(0, 2, "table.remove", "position out of bounds")
    end
    local result = t[pos]
    if pos < size then
        move_runs(t, pos + 1, size, pos, nil)
        pos = size
    end
    t[pos] = nil
    return result
end

local function move(...)
    local n = select("#", ...)
    local a1, f, e, t, a2 = ...
    f = checkinteger("table.move", 2, n, f)
    e = checkinteger("table.move", 3, n, e)
    t = checkinteger("table.move", 4, n, t)
    local tt = a1
    if a2 ~= nil then
        tt = a2
    end
    checktable("table.move", 1, n, a1, true, false, false)
    checktable("table.move", a2 ~= nil and 5 or 1, n, tt, false, true, false)
    if e >= f then
        if not (f > 0 or e < maxinteger + f) then
            argerror(0, 3, "table.move", "too many elements to move")
        end
        if t > maxinteger - (e - f + 1) + 1 then
            argerror(0, 4, "table.move", "destination wrap around")
        end
        move_runs(a1, f, e, t, a2)
    end
    return tt
end

string.find, string.match, string.gmatch, string.gsub, string.rep =
    noyield(find), noyield(match), noyield(gmatch), noyield(gsub), noyield(rep)
table.insert, table.remove, table.move = noyield(insert), noyield(remove), noyield(move)
