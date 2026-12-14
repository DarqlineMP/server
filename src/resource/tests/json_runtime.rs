//! `dlmp.json`: every row of the type mapping both ways, round trips, the size and depth caps, and malformed JSON.

use mlua::{Lua, LuaOptions, StdLib};

use super::super::json::{self, MAX_DEPTH, MAX_JSON_LEN};

fn vm() -> Lua {
    let lua = Lua::new_with(StdLib::TABLE | StdLib::STRING | StdLib::MATH, LuaOptions::default()).expect("vm");
    let dlmp = lua.create_table().expect("dlmp");
    json::install(&lua, &dlmp).expect("install");
    lua.globals().set("dlmp", dlmp).expect("global");
    lua
}

/// Runs `code`, which returns a string.
fn run(code: &str) -> String {
    vm().load(code).eval::<String>().expect("runs")
}

/// `encode(value)` as Lua source -> the text, or `error: <err>`.
fn encoded(value: &str) -> String {
    run(&format!(
        r#"local text, err = dlmp.json.encode({value})
        return text or ("error: " .. err)"#
    ))
}

/// `decode(text)`, then `describe` of the result, or `error: <err>`.
fn decoded(text: &str) -> String {
    run(&format!(
        r#"local function describe(v)
            if type(v) == "table" then
                local keys = {{}}
                for k in pairs(v) do keys[#keys + 1] = k end
                table.sort(keys, function(a, b) return tostring(a) < tostring(b) end)
                local parts = {{}}
                for _, k in ipairs(keys) do
                    parts[#parts + 1] = (math.type(k) or "string") .. " " .. tostring(k) .. "=" .. describe(v[k])
                end
                return "{{" .. table.concat(parts, ", ") .. "}}"
            end
            return (math.type(v) or type(v)) .. " " .. tostring(v)
        end
        local value, err = dlmp.json.decode({text:?})
        if err then return "error: " .. err end
        return describe(value)"#
    ))
}

#[test]
fn values_encode_by_the_type_mapping() {
    for (value, want) in [
        ("nil", "null"),
        ("true", "true"),
        ("false", "false"),
        ("-42", "-42"),
        ("1.5", "1.5"),
        ("2.0", "2"),
        ("0.1", "0.1"),
        (
            r#""line\n\"q\" <b>&</b> \u{e9}""#,
            r#""line\n\"q\" \u003cb\u003e\u0026\u003c/b\u003e é""#,
        ),
        ("{}", "[]"),
        ("{ 'a', 'b', 3 }", r#"["a","b",3]"#),
        (
            "{ b = 1, a = { 2 }, ['c d'] = false }",
            r#"{"a":[2],"b":1,"c d":false}"#,
        ),
        ("{ [2] = 'b', [1] = 'a' }", r#"["a","b"]"#),
    ] {
        assert_eq!(encoded(value), want, "{value}");
    }
}

#[test]
fn what_json_cannot_hold_fails_with_the_reason() {
    for (value, want) in [
        ("0/0", "a number is NaN or infinite"),
        ("math.huge", "a number is NaN or infinite"),
        ("{ x = -math.huge }", "a number is NaN or infinite"),
        ("{ 1, x = 2 }", "a table mixes list and named keys"),
        ("{ [1] = 1, [3] = 3 }", "a list has holes or does not start at 1"),
        ("{ [0] = 1 }", "a list has holes or does not start at 1"),
        ("{ [1.5] = 1 }", "a number key"),
        ("{ [true] = 1 }", "a boolean key"),
        ("'\\xff'", "a string is not UTF-8"),
        ("{ ['\\xff'] = 1 }", "a key is not UTF-8"),
        ("print", "a function is not plain data"),
        ("{ f = string.len }", "a function is not plain data"),
    ] {
        assert_eq!(encoded(value), format!("error: {want}"), "{value}");
    }
}

#[test]
fn a_cycle_fails_and_a_shared_table_does_not() {
    assert_eq!(
        run(r#"local t = { 1 }
        t[2] = t
        local text, err = dlmp.json.encode(t)
        return tostring(text) .. " " .. err"#),
        "nil a table contains itself"
    );
    assert_eq!(
        run(r#"local shared = { x = 1 }
        return (dlmp.json.encode({ a = shared, b = { shared } }))"#),
        r#"{"a":{"x":1},"b":[{"x":1}]}"#
    );
}

#[test]
fn values_decode_by_the_type_mapping() {
    for (text, want) in [
        ("null", "nil nil"),
        ("true", "boolean true"),
        ("-42", "integer -42"),
        ("9223372036854775807", "integer 9223372036854775807"),
        ("9223372036854775808", "float 9.2233720368548e+18"),
        ("1.0", "float 1.0"),
        ("1e2", "float 100.0"),
        ("-0", "float -0.0"),
        (r#""aé\n\"""#, "string a\u{e9}\n\""),
        ("[]", "{}"),
        ("{}", "{}"),
        ("[1, null, 3]", "{integer 1=integer 1, integer 3=integer 3}"),
        (r#"{"a": null, "b": [true]}"#, "{string b={integer 1=boolean true}}"),
        (r#"{"1": "x"}"#, "{string 1=string x}"),
        (r#"{"k": 1, "k": 2}"#, "{string k=integer 2}"),
        (" [ \"x\" ] \n", "{integer 1=string x}"),
    ] {
        assert_eq!(decoded(text), want, "{text}");
    }
}

#[test]
fn malformed_json_fails_with_the_position() {
    for (text, want) in [
        ("", "EOF while parsing a value at line 1 column 0"),
        ("[1, 2", "EOF while parsing a list at line 1 column 5"),
        ("[1,]", "trailing comma at line 1 column 4"),
        ("{a: 1}", "key must be a string at line 1 column 2"),
        ("[1] x", "trailing characters at line 1 column 5"),
        ("NaN", "expected value at line 1 column 1"),
        ("1e400", "number out of range at line 1 column 5"),
        (r#""\ud800""#, "unexpected end of hex escape at line 1 column 8"),
        (
            "\"\u{1}\"",
            "control character (\\u0000-\\u001F) found while parsing a string at line 1 column 2",
        ),
    ] {
        assert_eq!(decoded(text), format!("error: {want}"), "{text:?}");
    }
    assert_eq!(
        run(r#"local value, err = dlmp.json.decode('"\xff"') return tostring(value) .. " " .. err"#),
        "nil invalid unicode code point at line 1 column 2"
    );
    for arg in ["{}", "42"] {
        let raised = run(&format!(
            r#"local ok, err = pcall(dlmp.json.decode, {arg}) return tostring(ok) .. " " .. tostring(err)"#
        ));
        assert!(
            raised.starts_with("false ") && raised.contains("text must be a string"),
            "a non-string argument is a programming mistake: {raised}"
        );
    }
}

#[test]
fn a_value_round_trips() {
    let value = r#"{ name = "Ада", ids = { 1, 2, 3 }, pos = { x = 1.25, y = -3 }, on = true, nested = { { {} } } }"#;
    let text = encoded(value);
    assert_eq!(
        text,
        r#"{"ids":[1,2,3],"name":"Ада","nested":[[[]]],"on":true,"pos":{"x":1.25,"y":-3}}"#
    );
    let again = run(&format!(
        r#"local value = assert(dlmp.json.decode({text:?}))
        assert(value.pos.x == 1.25 and math.type(value.pos.y) == "integer" and value.ids[3] == 3)
        return (dlmp.json.encode(value))"#
    ));
    assert_eq!(again, text);
    // The parser rounds correctly: the shortest text of a float reads back to the same float.
    assert_eq!(
        run(r#"local x = 0.10000000000000005
        local y = assert(dlmp.json.decode(dlmp.json.encode(x)))
        return tostring(x == y)"#),
        "true"
    );
}

#[test]
fn nesting_is_capped_both_ways() {
    let nest = |n: u32| format!("{}{}", "{".repeat(n as usize), "}".repeat(n as usize));
    assert_eq!(
        encoded(&nest(MAX_DEPTH)),
        "[".repeat(MAX_DEPTH as usize) + &"]".repeat(MAX_DEPTH as usize)
    );
    assert_eq!(
        encoded(&nest(MAX_DEPTH + 1)),
        format!("error: nests deeper than {MAX_DEPTH} tables")
    );

    let arrays = |n: u32| format!("{}{}", "[".repeat(n as usize), "]".repeat(n as usize));
    assert!(!decoded(&arrays(MAX_DEPTH)).starts_with("error"));
    assert_eq!(
        decoded(&arrays(MAX_DEPTH + 1)),
        format!(
            "error: nests deeper than {MAX_DEPTH} arrays and objects at line 1 column {}",
            MAX_DEPTH + 2
        )
    );
    let objects = format!(
        "{}1{}",
        r#"{"a":"#.repeat(MAX_DEPTH as usize + 1),
        "}".repeat(MAX_DEPTH as usize + 1)
    );
    assert!(decoded(&objects).starts_with(&format!("error: nests deeper than {MAX_DEPTH} arrays and objects")));
}

#[test]
fn size_is_capped_both_ways() {
    let quoted = MAX_JSON_LEN - 2;
    assert_eq!(
        run(&format!(
            r#"return tostring(#dlmp.json.encode(string.rep("x", {quoted})))"#
        )),
        MAX_JSON_LEN.to_string()
    );
    let over = format!("error: over {MAX_JSON_LEN} bytes of JSON");
    assert_eq!(encoded(&format!(r#"string.rep("x", {})"#, quoted + 1)), over);
    // A list too long to fit fails before it is collected whole.
    assert_eq!(
        encoded(&format!(
            "(function() local t = {{}} for i = 1, {} do t[i] = 0 end return t end)()",
            MAX_JSON_LEN / 2 + 1
        )),
        over
    );
    // Long keys count toward the cap before they are copied.
    assert_eq!(
        encoded(&format!(r#"{{ [string.rep("k", {})] = 0 }}"#, MAX_JSON_LEN - 3)),
        over
    );
    // One budget for the whole value: keys the enclosing tables still have to write count against a nested table's.
    let third = MAX_JSON_LEN / 3;
    let nested_keys = |levels: usize| {
        format!(
            r#"local k = string.rep("k", {third}) local t = 0
            for i = 1, {levels} do t = {{ [k .. i] = t }} end
            local text, err = dlmp.json.encode(t) return text and tostring(#text) or ("error: " .. err)"#
        )
    };
    assert_eq!(run(&nested_keys(2)), (2 * (third + 1) + 11).to_string());
    assert_eq!(run(&nested_keys(3)), over);
    // A list of a million items within the cap encodes: its values are not all held at once.
    assert_eq!(
        run(r#"local t = {} for i = 1, 1100000 do t[i] = "" end return tostring(#dlmp.json.encode(t))"#),
        (1_100_000 * 3 + 1).to_string()
    );

    assert_eq!(
        run(&format!(
            r#"return tostring(#dlmp.json.decode('"' .. string.rep("x", {quoted}) .. '"'))"#
        )),
        quoted.to_string()
    );
    assert_eq!(
        run(&format!(
            r#"local value, err = dlmp.json.decode('"' .. string.rep("x", {}) .. '"') return tostring(value) .. " " .. err"#,
            quoted + 1
        )),
        format!("nil over {MAX_JSON_LEN} bytes of JSON")
    );
}
