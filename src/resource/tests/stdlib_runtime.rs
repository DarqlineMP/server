//! The replacements of stdlib.rs answer like Lua's own functions, and the time limit stops calls that ran in C for
//! hours.

use std::time::{Duration, Instant};

use mlua::{Lua, LuaOptions, StdLib};

use super::super::dispatch::{self, Watchdog};
use super::super::stdlib;

fn vm() -> Lua {
    Lua::new_with(StdLib::TABLE | StdLib::STRING | StdLib::MATH, LuaOptions::default()).expect("vm")
}

/// Runs `corpus` in a VM with Lua's own functions and in one with the replacements, and returns both outputs.
fn both(corpus: &str) -> (Vec<String>, Vec<String>) {
    let run = |lua: &Lua| -> Vec<String> {
        let out: mlua::LuaString = lua
            .load(format!("{SERIALIZE}\n{corpus}"))
            .set_name("=corpus")
            .eval()
            .expect("corpus runs");
        String::from_utf8_lossy(&out.as_bytes())
            .lines()
            .map(str::to_string)
            .collect()
    };
    let lua_own = vm();
    let replaced = vm();
    stdlib::install(&replaced, &Watchdog::new()).expect("install");
    (run(&lua_own), run(&replaced))
}

fn assert_same(corpus: &str) {
    let (want, got) = both(corpus);
    assert_eq!(want.len(), got.len(), "line counts differ");
    for (want, got) in want.iter().zip(&got) {
        assert_eq!(got, want);
    }
    assert!(want.len() > 10, "the corpus ran");
}

// `out` collects one line per call: the arguments' label, then pcall's results. Errors keep their position, so a
// wrong error level shows. Tables print their contents in key order.
const SERIALIZE: &str = r#"
local lines = {}
local function show(v)
    local t = type(v)
    if t == "string" then
        return string.format("%q", v)
    elseif t == "table" then
        local keys = {}
        for k in pairs(v) do
            keys[#keys + 1] = k
        end
        table.sort(keys, function(a, b)
            if type(a) == type(b) and (type(a) == "number" or type(a) == "string") then
                return a < b
            end
            return type(a) < type(b)
        end)
        local parts = {}
        for _, k in ipairs(keys) do
            parts[#parts + 1] = tostring(k) .. "=" .. show(v[k])
        end
        return "{" .. table.concat(parts, ",") .. "}"
    elseif t == "function" then
        return "function"
    end
    return t .. ":" .. tostring(v)
end
local function record(label, ...)
    local parts = { label, tostring(select('#', ...)) }
    for i = 1, select('#', ...) do
        parts[#parts + 1] = show((select(i, ...)))
    end
    lines[#lines + 1] = table.concat(parts, " | ")
end
local function call(label, f, ...)
    record(label, pcall(f, ...))
end
"#;

const SUBJECTS: &str = r#"
local subjects = { "", "a", "hello world", "aaa", "  x  ", "abc123def", "key=value; k2=v2", "(foo(bar))baz",
    "THE (quick) fox", "a.b.c", "\0a\0b", "x\200y", "%d", "[]", "]]", "a+b-c*d?e", "\tvtab\vend\n", "aXbXc" }
local patterns = { "", "a", "^a", "a$", "^$", "l+", "l*", "l-", "l?", "o.", "%a+", "%d+", "%D+", "%s*", "%S+",
    "%w+", "%p", "%u", "%l+", "%x+", "%c", "%g+", "%z", "[a-c]+", "[^a-c]+", "[%a_][%w_]*", "[]]", "[^]]", "[a-]",
    "%f[%w]%w+", "%f[%W]", "%b()", "%b%)(", "(a)(b)", "()a()", "(h)(e)(l)", "(%w+)=(%w+)", "(.)%1", "((%w)%w*)",
    "(a*(.)%w(%s*))", "^(%s*)(.-)(%s*)$", ".-$", "x*$", "%.", "a.b", "[%.]", "$a", "a$b", "%%", "%", "[a", "[^", "%b",
    "%ba", "%f", "%fa", "(", ")", "(()", "%1", "(a)%2", "(a%1)", "%0", "[%z]", "\0", "%z+", "[\0-a]+", "\200", ".*",
    ".+", "a-b", "^", "^^", "(a", "(a)(", ")a", "%g", "[%]]", "[a%-z]", "[z-a]", "%A", "%W+", "(.-)%s", "%v",
    "((((((((((a))))))))))", "()", "(X)", "%f[%z]", "[%s%d]+", "[^%s]+", "%u%l", "(()a)" }
"#;

#[test]
fn find_and_match_answer_like_lua() {
    assert_same(&format!(
        r#"{SUBJECTS}
for _, s in ipairs(subjects) do
    for _, p in ipairs(patterns) do
        call("find " .. show(s) .. " " .. show(p), string.find, s, p)
        call("match " .. show(s) .. " " .. show(p), string.match, s, p)
    end
    for _, init in ipairs({{ 1, 2, 0, -1, -3, 100, -100 }}) do
        call("find init " .. show(s) .. " " .. init, string.find, s, "a", init)
        call("find plain " .. show(s) .. " " .. init, string.find, s, "%a", init, true)
        call("find pat " .. show(s) .. " " .. init, string.find, s, "(%a)", init)
        call("match init " .. show(s) .. " " .. init, string.match, s, ".", init)
    end
end
return table.concat(lines, "\n")"#
    ));
}

#[test]
fn gmatch_answers_like_lua() {
    assert_same(&format!(
        r#"{SUBJECTS}
local function all(s, p, init)
    local got = {{}}
    for a, b, c in string.gmatch(s, p, init) do
        got[#got + 1] = {{ a, b, c }}
        if #got > 50 then break end
    end
    return got
end
for _, s in ipairs(subjects) do
    for _, p in ipairs(patterns) do
        call("gmatch " .. show(s) .. " " .. show(p), all, s, p)
    end
    for _, init in ipairs({{ 1, 3, -2, 100 }}) do
        call("gmatch init " .. show(s) .. " " .. init, all, s, "%a", init)
    end
end
local it = string.gmatch("abc", "z")
call("gmatch none", it)
call("gmatch past", string.gmatch("abc", ".", 10))
local function resumed(s, p)
    local it, got = string.gmatch(s, p), {{}}
    for i = 1, 4 do got[i] = {{ pcall(it) }} end
    return got
end
call("gmatch unfinished resumes", resumed, "aXa", "(a")
call("gmatch unfinished second", resumed, "ab", "(a)(b")
return table.concat(lines, "\n")"#
    ));
}

#[test]
fn gsub_answers_like_lua() {
    assert_same(&format!(
        r#"{SUBJECTS}
local repls = {{ "<%0>", "%1", "%2", "%%", "%", "%x", "[%1|%2]", 7, "", "-",
    function(a) return a and string.upper(a) end, function() return nil end, function() return false end,
    function() return {{}} end, function(a, b) return (a or "") .. (b or "") end, function() return 1.5 end,
    {{ a = "A", hello = "HI", [1] = "one" }}, setmetatable({{}}, {{ __index = function(_, k) return "<" .. tostring(k) .. ">" end }}) }}
for _, s in ipairs(subjects) do
    for _, p in ipairs(patterns) do
        for i, r in ipairs(repls) do
            call("gsub " .. show(s) .. " " .. show(p) .. " " .. i, string.gsub, s, p, r)
        end
    end
    for _, n in ipairs({{ 0, 1, 2, -1 }}) do
        call("gsub max " .. show(s) .. " " .. n, string.gsub, s, "%a", "@", n)
    end
end
call("gsub number subject", string.gsub, 12321, "2", "x")
call("gsub number subject unchanged", string.gsub, 12321, "9", "x")
call("gsub repl error", string.gsub, "abc", "b", function() error("boom") end)
call("gsub repl error table", string.gsub, "abc", "b", function() error({{ code = 1 }}) end)
return table.concat(lines, "\n")"#
    ));
}

#[test]
fn argument_errors_read_like_lua() {
    assert_same(
        r#"
local cases = {
    { "find", { n = 0 } }, { "find", { "a", n = 1 } }, { "find", { "a", {}, n = 2 } }, { "find", { "a", "b", "x", n = 3 } },
    { "find", { "a", "b", 1.5, n = 3 } }, { "find", { "a", "b", "2", n = 3 } }, { "find", { 12, 2, n = 2 } },
    { "find", { "a", "b", nil, n = 3 } }, { "find", { nil, "b", n = 2 } }, { "match", { n = 0 } }, { "match", { true, "x", n = 2 } },
    { "gmatch", { n = 0 } }, { "gmatch", { "a", n = 1 } }, { "gmatch", { "a", "a", 2.5, n = 3 } },
    { "gsub", { "a", "a", n = 2 } }, { "gsub", { "a", "a", true, n = 3 } }, { "gsub", { "a", "a", "b", "z", n = 4 } },
    { "gsub", { "a", "a", "b", 1.5, n = 4 } }, { "gsub", { "a", n = 1 } }, { "gsub", { "a", "a", nil, n = 3 } },
    { "rep", { "ab", 3, n = 2 } }, { "rep", { "ab", 3, ",", n = 3 } }, { "rep", { "", 5, n = 2 } }, { "rep", { "", 5, "", n = 3 } },
    { "rep", { "x", 0, n = 2 } }, { "rep", { "x", -1, n = 2 } }, { "rep", { "ab", 2, 5, n = 3 } }, { "rep", { 5, 2, n = 2 } },
    { "rep", { "x", 1.5, n = 2 } }, { "rep", { "x", "3", n = 2 } }, { "rep", { nil, 1, n = 2 } }, { "rep", { "x", n = 1 } },
    { "rep", { "xx", 0x40000000, n = 2 } }, { "rep", { "x", 0x80000000, n = 2 } }, { "rep", { "x", 2, {}, n = 3 } },
    { "rep", { "x", 2, nil, n = 3 } }, { "rep", { "", 0x80000000, ",", n = 3 } },
}
for i, c in ipairs(cases) do
    local f = string[c[1]]
    call("direct " .. i, f, table.unpack(c[2], 1, c[2].n))
    call("nested " .. i, function() local r = { f(table.unpack(c[2], 1, c[2].n)) } return r end)
    call("tail " .. i, function() return f(table.unpack(c[2], 1, c[2].n)) end)
end
local strings = setmetatable({}, { __index = string })
local tables = setmetatable({}, { __index = table })
call("method", function() local r = { ("x"):rep({}) } return r end)
call("method self", function() local r = { strings:rep(2) } return r end)
call("method find", function() local s = "abc"; local r = { s:find({}) } return r end)
call("method gsub", function() local r = { ("abc"):gsub("a") } return r end)
call("method insert", function() tables:insert(1, 2, 3, 4) end)
call("method insert self", function() local r = { ("s"):len(), tables.insert("s", 1) } return r end)
call("method insert position", function() local t = setmetatable({}, { __index = table }); t:insert(5, 9) end)
call("method move", function() local t = setmetatable({}, { __index = table }); t:move(1, 2, math.maxinteger) end)
call("local alias", function() local find = string.find; local r = { find(nil) } return r end)
call("global table", function() local r = { table.insert(nil, 1) } return r end)
call("named type", function() local r = { string.find(setmetatable({}, { __name = "Thing" })) } return r end)
call("protected named type", function()
    local r = { string.find(setmetatable({}, { __name = "Thing", __metatable = false })) }
    return r
end)
call("protected table", function()
    local t = setmetatable({}, { __index = {}, __newindex = {}, __len = function() return 0 end, __metatable = false })
    local r = { table.insert(t, 1) }
    return r
end)
call("string source", function() local r = { table.move("abc", 1, 2, 1, {}) } return r end)
return table.concat(lines, "\n")"#,
    );
}

#[test]
fn table_functions_answer_like_lua() {
    assert_same(
        r#"
local function list(n)
    local t = {}
    for i = 1, n do t[i] = i * 10 end
    return t
end
local function proxy(n, log)
    local store = list(n)
    return setmetatable({}, {
        __index = function(_, k) log[#log + 1] = "get " .. tostring(k); return store[k] end,
        __newindex = function(_, k, v) log[#log + 1] = "set " .. tostring(k) .. " " .. tostring(v); store[k] = v end,
        __len = function() return #store end,
    }), store
end
local function insert(label, t, ...)
    call(label, function(...) table.insert(t, ...) return t end, ...)
    call(label .. " nested", function(...) table.insert(...) end, t, ...)
end
insert("insert end", list(3), 99)
insert("insert front", list(3), 1, 99)
insert("insert middle", list(5), 3, 99)
insert("insert after", list(3), 4, 99)
insert("insert zero", list(3), 0, 99)
insert("insert past", list(3), 5, 99)
insert("insert none", list(3))
insert("insert many", list(3), 1, 2, 3)
insert("insert float", list(3), 1.5, 99)
insert("insert string pos", list(3), "2", 99)
insert("insert empty", {}, 1, 99)
insert("insert big", list(3000), 1, 99)
call("insert nil", table.insert, nil, 1)
call("insert string", table.insert, "s", 1)
call("insert nothing", table.insert)
call("remove last", function() local t = list(3); return table.remove(t), t end)
call("remove first", function() local t = list(3); return table.remove(t, 1), t end)
call("remove after", function() local t = list(3); return table.remove(t, 4), t end)
call("remove past", function() local t = list(3); return table.remove(t, 5), t end)
call("remove empty", function() local t = {}; return table.remove(t), t end)
call("remove empty zero", function() local t = {}; return table.remove(t, 0), t end)
call("remove negative", function() local t = list(3); return table.remove(t, -1), t end)
call("remove big", function() local t = list(3000); return table.remove(t, 2), t end)
call("remove nil", table.remove, nil)
call("remove float", table.remove, list(3), 1.5)
call("move forward", function() local t = list(5); return table.move(t, 2, 4, 1) end)
call("move backward", function() local t = list(5); return table.move(t, 1, 3, 2) end)
call("move other", function() return table.move(list(5), 1, 3, 3, { 7, 7 }) end)
call("move empty", function() return table.move(list(5), 3, 2, 1) end)
call("move same", function() return table.move(list(5), 1, 5, 1) end)
call("move big forward", function() return table.move(list(5000), 2, 4999, 1) end)
call("move big backward", function() return table.move(list(5000), 1, 4000, 7) end)
call("move big backward near", function() return table.move(list(5000), 1, 4000, 2) end)
call("move big far", function() return table.move(list(3000), 1, 3000, 2500) end)
call("move too many", table.move, {}, -1, math.maxinteger, 1)
call("move wrap", table.move, {}, 1, 2, math.maxinteger)
call("move bad", table.move, {}, 1, 2)
call("move nil", table.move, nil, 1, 2, 3)
call("move bad dest", table.move, {}, 1, 2, 3, "x")
for _, op in ipairs({ "insert front", "insert end", "remove first", "remove last", "move up", "move down" }) do
    local log = {}
    local t, store = proxy(4, log)
    if op == "insert front" then table.insert(t, 1, 5)
    elseif op == "insert end" then table.insert(t, 5)
    elseif op == "remove first" then table.remove(t, 1)
    elseif op == "remove last" then table.remove(t)
    elseif op == "move up" then table.move(t, 1, 3, 2)
    else table.move(t, 2, 4, 1) end
    call("proxy " .. op, function() return log, store end)
end
for _, shift in ipairs({ 1, 1100, 2099 }) do
    local log = {}
    local t, store = proxy(2100, log)
    table.move(t, 1, 2100, 1 + shift)
    call("proxy move far " .. shift, function() return table.concat(log, ","), store end)
end
for _, equal in ipairs({ true, false }) do
    call("move eq " .. tostring(equal), function()
        local n = 0
        local mt = { __eq = function() n = n + 1 return equal end }
        local a, b = setmetatable(list(3000), mt), setmetatable({}, mt)
        table.move(a, 1, 2500, 10, b)
        return n, b
    end)
end
call("len not integer", table.insert, setmetatable({}, { __len = function() return 1.5 end }), 1)
call("len string", function()
    local t = setmetatable({}, { __len = function() return "2" end })
    table.insert(t, 9)
    return rawget(t, 3)
end)
return table.concat(lines, "\n")"#,
    );
}

#[test]
fn errors_inside_a_coroutine_read_like_lua() {
    let run = |lua: &Lua| -> String {
        lua.load(
            r#"
            local function try(f, ...)
                local co = coroutine.create(f)
                local _, err = coroutine.resume(co, ...)
                return tostring(err)
            end
            return table.concat({
                try(function() local r = { string.rep({}) } return r end),
                try(function() local r = { ("x"):rep({}) } return r end),
                try(function() local r = { string.find("a", "%") } return r end),
                try(function() local r = { table.insert({}, 9, 1) } return r end),
                try(function()
                    local t = setmetatable({}, { __index = function() coroutine.yield() end })
                    table.move(t, 1, 2, 2)
                end),
                try(function()
                    local t = setmetatable({ 1, 2 }, { __newindex = function() coroutine.yield() end })
                    table.insert(t, 1, 0)
                end),
                try(function() return string.gsub("abc", "b", function() coroutine.yield() end) end),
                try(function()
                    return string.gsub("abc", "b", setmetatable({}, { __index = function() coroutine.yield() end }))
                end),
                try(function()
                    local t = setmetatable({}, { __len = function() coroutine.yield() return 0 end })
                    table.insert(t, 1)
                end),
                try(function()
                    local t = setmetatable({}, { __index = function() coroutine.yield() end, __len = function() return 1 end })
                    return table.remove(t)
                end),
                try(function() for _ in string.gmatch("aa", "a") do coroutine.yield() end end),
            }, "\n")"#,
        )
        .set_name("=corpus")
        .eval()
        .expect("runs")
    };
    let libs = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::COROUTINE;
    let lua_own = Lua::new_with(libs, LuaOptions::default()).expect("vm");
    let replaced = Lua::new_with(libs, LuaOptions::default()).expect("vm");
    stdlib::install(&replaced, &Watchdog::new()).expect("install");
    assert_eq!(run(&replaced), run(&lua_own));
}

/// Each call ran in C until it ended, which is never in practice; now it ends with the time limit.
#[test]
fn the_time_limit_stops_calls_that_ran_in_c() {
    let _limit = dispatch::test_time_limit(Duration::from_millis(200));
    let cases = [
        r#"table.move({}, 1, math.maxinteger, 1)"#,
        r#"table.insert(setmetatable({}, { __len = function() return 1e15 end }), 1, 0)"#,
        r#"table.remove(setmetatable({}, { __len = function() return 1e15 end }), 1)"#,
        r#"string.find(string.rep("a", 40), "(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)b")"#,
        r#"string.match(string.rep("a", 40), "(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)b")"#,
        r#"for _ in string.gmatch(string.rep("a", 40), "(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)b") do end"#,
        r#"string.gsub(string.rep("a", 40), "(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)(.-)b", "")"#,
        r#"string.find(string.rep("a", 1 << 24), string.rep("a", 1 << 16) .. "b", 1, true)"#,
        r#"string.find(string.rep("c", 1 << 16), "[" .. string.rep("b", 1 << 20) .. "]")"#,
        r#"string.find(string.rep("c", 1 << 16), "%f[" .. string.rep("b", 1 << 20) .. "]")"#,
    ];
    for case in cases {
        let lua = vm();
        let watchdog = Watchdog::new();
        stdlib::install(&lua, &watchdog).expect("install");
        dispatch::hook_running(&lua, &watchdog).expect("hook");
        let _armed = watchdog.arm_within();
        let started = Instant::now();
        let result = lua.load(case).exec();
        let error = result.expect_err(case).to_string();
        assert!(error.contains(dispatch::TIME_LIMIT_ERROR), "{case}: {error}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{case}: {:?}",
            started.elapsed()
        );
    }
}

#[test]
fn an_empty_repetition_returns_at_once() {
    let lua = vm();
    stdlib::install(&lua, &Watchdog::new()).expect("install");
    let (a, b): (String, String) = lua
        .load(r#"return string.rep("", math.maxinteger), ("").rep("", math.maxinteger, "")"#)
        .eval()
        .expect("returns");
    assert_eq!((a.as_str(), b.as_str()), ("", ""));
}

/// `utf8` counts and walks the characters of Cyrillic text; malformed text gives `nil` and the byte where it breaks from
/// `len` and an error from the rest, never a panic.
#[test]
fn utf8_walks_cyrillic_and_reports_malformed_text() {
    let lua = Lua::new_with(
        StdLib::TABLE | StdLib::STRING | StdLib::UTF8 | StdLib::MATH,
        LuaOptions::default(),
    )
    .expect("vm");
    stdlib::install(&lua, &Watchdog::new()).expect("install");
    lua.load(
        r#"
        local function eq(got, want, what)
            assert(got == want, what .. ": got " .. tostring(got) .. ", want " .. tostring(want))
        end
        local function fails(what, want, f, ...)
            local ok, err = pcall(f, ...)
            assert(not ok, what .. " raised no error")
            assert(string.find(err, want, 1, true), what .. ": " .. err)
        end

        local s = "Привет, мир"
        eq(#s, 20, "bytes")
        eq(utf8.len(s), 11, "len")
        eq(utf8.len(s, 13), 5, "len from a byte")
        eq(utf8.offset(s, 3), 5, "offset of the third character")
        eq(utf8.offset(s, -1), 19, "offset of the last character")
        eq(utf8.offset(s, 12), 21, "offset past the end")
        eq(utf8.offset(s, 13), nil, "offset beyond the end")
        eq(utf8.offset(s, 0, 8), 7, "start of the character holding a byte")
        eq(s:sub(1, utf8.offset(s, 0, 8) - 1), "При", "cut under a byte limit")
        eq(utf8.codepoint(s), 0x41F, "codepoint")
        eq(utf8.char(0x41F, 0x440, 0x438), "При", "char")
        eq(utf8.char(72), "H", "char of one")

        local walked = {}
        for at, code in utf8.codes("Мир") do
            walked[#walked + 1] = at .. ":" .. code
        end
        eq(table.concat(walked, " "), "1:1052 3:1080 5:1088", "codes")
        local n = 0
        for _ in string.gmatch(s, utf8.charpattern) do
            n = n + 1
        end
        eq(n, 11, "charpattern")

        local function len(text, lax)
            local count, at = utf8.len(text, 1, -1, lax)
            return tostring(count) .. "@" .. tostring(at)
        end
        eq(len("Пр\255и"), "nil@5", "len of a stray byte")
        eq(len("При\208"), "nil@7", "len of a cut character")
        eq(len("\192\128"), "nil@1", "len of an overlong form")
        eq(len("\255" .. string.rep("\128", 7)), "nil@1", "len of a lead byte with seven continuations")
        eq(len("\237\160\128"), "nil@1", "len of a surrogate")
        eq(len("\237\160\128", true), "1@nil", "lax len of a surrogate")
        fails("offset from a continuation byte", "continuation byte", utf8.offset, s, 1, 2)
        fails("codes of a stray byte", "invalid UTF-8 code", function()
            for _ in utf8.codes("Пр\255и") do
            end
        end)
        fails("codes from a continuation byte", "invalid UTF-8 code", utf8.codes, "\176")
        fails("codepoint of a stray byte", "invalid UTF-8 code", utf8.codepoint, "Пр\255и", 1, -1)
        fails("char out of range", "value out of range", utf8.char, 0x80000000)
        "#,
    )
    .set_name("=utf8")
    .exec()
    .expect("utf8 corpus");
}
