//! `dlmp.base64_*`, `dlmp.url_encode`, `dlmp.sha256` and `dlmp.hmac_sha256`: the RFC 4648, FIPS 180-4 and RFC 4231
//! vectors, percent-encoding, malformed base64, argument types and the input limit.

use mlua::{Lua, LuaOptions, StdLib};

use super::super::encoding::{self, MAX_INPUT_LEN, base64_decode, base64_encode, url_encode};

fn vm() -> Lua {
    let lua = Lua::new_with(StdLib::TABLE | StdLib::STRING | StdLib::MATH, LuaOptions::default()).expect("vm");
    let dlmp = lua.create_table().expect("dlmp");
    encoding::install(&lua, &dlmp).expect("install");
    lua.globals().set("dlmp", dlmp).expect("global");
    lua
}

/// Runs `code`, which returns a string.
fn run(code: &str) -> String {
    vm().load(code).eval::<String>().expect("runs")
}

/// `call` as Lua source -> its result, or `error: <err>`.
fn result(call: &str) -> String {
    run(&format!(
        r#"local value, err = {call}
        return value or ("error: " .. err)"#
    ))
}

#[test]
fn base64_matches_the_rfc_4648_vectors() {
    let vectors = [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ];
    for (bytes, text) in vectors {
        assert_eq!(base64_encode(bytes.as_bytes(), false), text);
        assert_eq!(base64_decode(text.as_bytes(), false).as_deref(), Ok(bytes.as_bytes()));
        let url = text.trim_end_matches('=');
        assert_eq!(base64_encode(bytes.as_bytes(), true), url);
        assert_eq!(base64_decode(url.as_bytes(), true).as_deref(), Ok(bytes.as_bytes()));
    }
    // The two alphabets differ in the last two characters.
    assert_eq!(base64_encode(&[0xfb, 0xff], false), "+/8=");
    assert_eq!(base64_encode(&[0xfb, 0xff], true), "-_8");
}

#[test]
fn every_byte_round_trips_in_both_alphabets() {
    let all: Vec<u8> = (0..=255).collect();
    for len in 0..all.len() {
        for url in [false, true] {
            let text = base64_encode(&all[len..], url);
            assert_eq!(
                base64_decode(text.as_bytes(), url).as_deref(),
                Ok(&all[len..]),
                "{len} {url}"
            );
        }
    }
}

#[test]
fn malformed_base64_fails_with_the_reason() {
    let cases = [
        (
            "Zg",
            false,
            "standard base64 is padded with '=' to a multiple of 4 characters",
        ),
        (
            "Zg=",
            false,
            "standard base64 is padded with '=' to a multiple of 4 characters",
        ),
        ("Z===", false, "the base64 text has more than two '='"),
        ("=Zg=", false, "invalid base64 character at byte 1"),
        ("Zm9\nYg==", false, "invalid base64 character at byte 4"),
        ("-_8=", false, "invalid base64 character at byte 1"),
        ("Zh==", false, "the base64 text has bits set past its last byte"),
        ("Zm9=", false, "the base64 text has bits set past its last byte"),
        ("Zg==", true, "'=' at byte 3: URL-safe base64 has no padding"),
        ("+/8", true, "invalid base64 character at byte 1"),
        ("Zm9vY", true, "the base64 text ends in a lone character"),
        ("Zh", true, "the base64 text has bits set past its last byte"),
    ];
    for (text, url, err) in cases {
        assert_eq!(
            base64_decode(text.as_bytes(), url),
            Err(err.to_string()),
            "{text:?} {url}"
        );
    }
}

#[test]
fn url_encode_keeps_only_the_unreserved_characters() {
    assert_eq!(url_encode(b"AZaz09-._~"), "AZaz09-._~");
    assert_eq!(url_encode(b"a b&c=d+e/f?g#h%i"), "a%20b%26c%3Dd%2Be%2Ff%3Fg%23h%25i");
    assert_eq!(
        url_encode("café Привет".as_bytes()),
        "caf%C3%A9%20%D0%9F%D1%80%D0%B8%D0%B2%D0%B5%D1%82"
    );
    assert_eq!(url_encode(&[0x00, 0x7f, 0xff]), "%00%7F%FF");
}

#[test]
fn sha256_matches_the_fips_180_4_vectors() {
    assert_eq!(
        result(r#"dlmp.sha256("abc")"#),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        result(r#"dlmp.sha256("")"#),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        result(r#"dlmp.sha256("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")"#),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    // A million `a`, from the same examples.
    assert_eq!(
        result(r#"dlmp.sha256(string.rep("a", 1000000))"#),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn hmac_sha256_matches_the_rfc_4231_vectors() {
    // Test cases 1, 2, 6 and 7: a short key, a text key, and keys longer than the block that are hashed first.
    assert_eq!(
        result(r#"dlmp.hmac_sha256(string.rep("\x0b", 20), "Hi There")"#),
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
    );
    assert_eq!(
        result(r#"dlmp.hmac_sha256("Jefe", "what do ya want for nothing?")"#),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    assert_eq!(
        result(
            r#"dlmp.hmac_sha256(string.rep("\xaa", 131), "Test Using Larger Than Block-Size Key - Hash Key First")"#
        ),
        "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
    );
    assert_eq!(
        result(
            r#"dlmp.hmac_sha256(string.rep("\xaa", 131), "This is a test using a larger than block-size key and a "
                .. "larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm.")"#
        ),
        "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2"
    );
}

#[test]
fn raw_digests_chain_and_match_the_hex() {
    // A chain of HMACs keyed by the raw digest of the previous step, as request signing schemes build.
    let out = run(r#"
        local raw = dlmp.sha256("abc", true)
        local hex = raw:gsub(".", function(c) return string.format("%02x", c:byte()) end)
        local key = dlmp.hmac_sha256("key", "step one", true)
        local chained = dlmp.hmac_sha256(key, "step two")
        local key_hex = key:gsub(".", function(c) return string.format("%02x", c:byte()) end)
        return table.concat({ #raw, tostring(hex == dlmp.sha256("abc")), #key,
            tostring(key_hex == dlmp.hmac_sha256("key", "step one")), #chained }, " ")
    "#);
    assert_eq!(out, "32 true 32 true 64");
}

#[test]
fn lua_bindings_encode_decode_and_report_errors() {
    assert_eq!(result(r#"dlmp.base64_encode("user:pass")"#), "dXNlcjpwYXNz");
    assert_eq!(result(r#"dlmp.base64_encode("\xfb\xff", true)"#), "-_8");
    assert_eq!(result(r#"dlmp.base64_decode("dXNlcjpwYXNz")"#), "user:pass");
    assert_eq!(
        result(r#"dlmp.base64_decode("-_8", true) == "\xfb\xff" and "same""#),
        "same"
    );
    assert_eq!(
        result(r#"dlmp.base64_decode("-_8=", false)"#),
        "error: invalid base64 character at byte 1"
    );
    assert_eq!(result(r#"dlmp.url_encode("a b&c")"#), "a%20b%26c");
    // Embedded zero bytes are data.
    assert_eq!(
        result(r#"dlmp.base64_decode(dlmp.base64_encode("a\0b")) == "a\0b" and "same""#),
        "same"
    );
}

#[test]
fn wrong_argument_types_raise() {
    let out = run(r#"
        local calls = {
            function() return dlmp.base64_encode(5) end,
            function() return dlmp.base64_encode("a", "url") end,
            function() return dlmp.base64_decode(nil) end,
            function() return dlmp.url_encode({}) end,
            function() return dlmp.sha256(1, true) end,
            function() return dlmp.sha256("a", 1) end,
            function() return dlmp.hmac_sha256("k") end,
        }
        local out = {}
        for _, call in ipairs(calls) do
            local ok, err = pcall(call)
            out[#out + 1] = ok and "returned" or tostring(err):match("dlmp%.[%w_]+: [^\n]*")
        end
        return table.concat(out, "\n")
    "#);
    assert_eq!(
        out,
        [
            "dlmp.base64_encode: bytes must be a string, not an integer",
            "dlmp.base64_encode: url must be a boolean, not a string",
            "dlmp.base64_decode: text must be a string, not nil",
            "dlmp.url_encode: text must be a string, not a table",
            "dlmp.sha256: bytes must be a string, not an integer",
            "dlmp.sha256: raw must be a boolean, not an integer",
            "dlmp.hmac_sha256: bytes must be a string, not nil",
        ]
        .join("\n")
    );
}

#[test]
fn inputs_over_4_mib_fail() {
    assert_eq!(MAX_INPUT_LEN, 4 * 1024 * 1024);
    let out = run(r##"
        local at, over = string.rep("A", 4194304), string.rep("A", 4194305)
        local function show(value, err) return value and ("#" .. #value) or err end
        return table.concat({
            show(dlmp.base64_encode(at)),
            show(dlmp.base64_encode(over)),
            show(dlmp.base64_decode(at)),
            show(dlmp.base64_decode(over)),
            show(dlmp.url_encode(over)),
            show(dlmp.sha256(at)),
            show(dlmp.sha256(over)),
            show(dlmp.hmac_sha256(over, "a")),
            show(dlmp.hmac_sha256("k", over)),
        }, "\n")
    "##);
    assert_eq!(
        out,
        [
            "#5592408",
            "the input is over 4 MiB",
            "#3145728",
            "the text is over 4 MiB",
            "the text is over 4 MiB",
            "#64",
            "the input is over 4 MiB",
            "the key is over 4 MiB",
            "the input is over 4 MiB",
        ]
        .join("\n")
    );
}
