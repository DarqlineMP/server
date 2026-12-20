//! Server query: what the launcher and the server list ask before anyone connects (name, players, revision) and the
//! proof that the answer comes from the holder of the server identity. Its format is frozen apart from
//! `PROTOCOL_VERSION`, so a launcher tells an older server from a newer one without connecting.
//! See docs/protocol/connection.md §Server query.

use std::net::IpAddr;
use std::time::Instant;

use crate::identity::{Identity, Rotation};
use crate::protocol::{
    DISCORD_LEN, NONCE_LEN, QUERY_FIELDS_REQUEST_LEN, QUERY_MAX_ROTATIONS, QueryAnswer, QueryFields,
    UnsignedQueryAnswer, WEBSITE_LEN,
};
use crate::rate_limit::Shares;
use crate::text::is_format_char;

// Answers per address: enough for a launcher's retries and a refresh, not for a reflection flood.
const PER_IP_BURST: f32 = 4.0;
const PER_IP_PER_SEC: f32 = 1.0;
// Answers per second for the whole server, whatever the source addresses: high enough that a flood from spoofed sources
// has to be large to crowd out real launchers, low enough that signing stays a small share of the loop.
const GLOBAL_PER_SEC: u32 = 1000;
// The shares of the addresses: an address that floods spends its own, and the memory is the same for any number.
const ADDRESS_SHARES: usize = 4096;

/// What the answer reports. The strings are within their wire limits (checked at their source); a longer one is cut at
/// a character boundary rather than breaking the format.
pub struct QueryInfo<'a> {
    pub server_version: &'a str,
    pub minimum_client_version: &'a str,
    pub name: &'a str,
    pub mode: &'a str,
    pub players: u16,
    pub max_players: u16,
    /// Joining needs the server password.
    pub password: bool,
    /// How the identity came to its current key, oldest first (`identity::load_rotations`); the answer carries the
    /// newest of them.
    pub rotations: &'a [Rotation],
    /// The listing fields, which only a request of `QUERY_FIELDS_REQUEST_LEN` bytes or more gets.
    pub fields: QueryFields<'a>,
}

/// The signed answer to the query of `request_len` bytes that carried `nonce`.
pub fn answer(identity: &Identity, nonce: &[u8; NONCE_LEN], request_len: usize, info: &QueryInfo<'_>) -> Vec<u8> {
    let newest = &info.rotations[info.rotations.len().saturating_sub(QUERY_MAX_ROTATIONS)..];
    let rotations: Vec<_> = newest.iter().map(|r| (r.previous, r.signature)).collect();
    let unsigned = UnsignedQueryAnswer::new(
        &identity.public_key(),
        &QueryAnswer {
            server_version: info.server_version,
            minimum_client_version: info.minimum_client_version,
            name: info.name,
            mode: info.mode,
            players: info.players,
            max_players: info.max_players,
            password: info.password,
            rotations: &rotations,
            fields: (request_len >= QUERY_FIELDS_REQUEST_LEN).then_some(info.fields),
        },
    );
    let signature = identity.sign(&unsigned.signed_message(nonce));
    unsigned.signed(&signature)
}

/// A text field the query can carry (the mode, the map, the language): empty, or printable UTF-8 within `limit` bytes
/// without surrounding spaces.
pub fn valid_text(text: &str, limit: usize) -> bool {
    text.len() <= limit && text.trim() == text && text.chars().all(|c| !c.is_control() && !is_format_char(c))
}

/// A website link the query can carry: empty, or `https://` and a DNS name, an optional port and path, within
/// `WEBSITE_LEN` bytes of URL characters. An IP address, credentials and anything a browser would have to guess are
/// refused: the launcher opens the link as it is.
pub fn valid_website(url: &str) -> bool {
    if url.is_empty() {
        return true;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if url.len() > WEBSITE_LEN {
        return false;
    }
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let port_ok = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n > 0) && p.bytes().all(|b| b.is_ascii_digit()));
    dns_name(host) && port_ok && url_path(path)
}

/// A Discord invite link the query can carry: empty, or `https://discord.gg/<code>` or
/// `https://discord.com/invite/<code>` with a code of 2..=32 letters, digits and hyphens.
pub fn valid_discord(url: &str) -> bool {
    if url.is_empty() {
        return true;
    }
    let code = url
        .strip_prefix("https://discord.gg/")
        .or_else(|| url.strip_prefix("https://discord.com/invite/"));
    url.len() <= DISCORD_LEN
        && code
            .is_some_and(|c| (2..=32).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

// Two or more labels of letters, digits and inner hyphens, the last one of letters: no IP address, nothing local.
fn dns_name(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let label_ok = |l: &&str| {
        (1..=63).contains(&l.len())
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(label_ok)
        && labels
            .last()
            .is_some_and(|tld| tld.bytes().all(|b| b.is_ascii_alphabetic()))
}

// A path, a query and a fragment of the bytes RFC 3986 allows there, each `%` starting a `%XX` escape.
fn url_path(path: &str) -> bool {
    let b = path.as_bytes();
    b.iter().enumerate().all(|(i, &c)| match c {
        b'%' => b.get(i + 1..i + 3).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)),
        _ => c.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=".contains(&c),
    })
}

/// How many queries get an answer: per address (an IPv6 /64) and for the whole server. Over either limit a query is
/// dropped.
pub struct QueryLimit {
    shares: Shares,
}

impl Default for QueryLimit {
    fn default() -> Self {
        Self::new()
    }
}

impl QueryLimit {
    pub fn new() -> Self {
        Self {
            shares: Shares::new(
                ADDRESS_SHARES,
                (PER_IP_BURST, PER_IP_PER_SEC),
                GLOBAL_PER_SEC as f32,
                Instant::now(),
            ),
        }
    }

    /// Takes one answer from the budgets of `ip` and of the server.
    pub fn allow(&mut self, ip: IpAddr, now: Instant) -> bool {
        self.shares.allow(crate::tcp::peer_key(ip), now)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::protocol::{
        LANGUAGE_LEN, MAP_TEXT_LEN, MODE_TEXT_LEN, PROTOCOL_VERSION, QUERY_MAGIC, QUERY_PACKET_ID, QUERY_REQUEST_LEN,
        QUERY_SIGNATURE_CONTEXT, QUERY_VERSION, read_query_request as parse_request,
    };
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};

    fn request_of(nonce: [u8; NONCE_LEN], len: usize) -> Vec<u8> {
        let mut r = vec![QUERY_PACKET_ID];
        r.extend_from_slice(&QUERY_MAGIC);
        r.push(QUERY_VERSION);
        r.extend_from_slice(&nonce);
        r.resize(len, 0);
        r
    }

    fn request(nonce: [u8; NONCE_LEN]) -> Vec<u8> {
        request_of(nonce, QUERY_REQUEST_LEN)
    }

    const NO_FIELDS: QueryFields<'static> = QueryFields {
        map: "",
        language: "",
        website: "",
        discord: "",
    };

    const FIELDS: QueryFields<'static> = QueryFields {
        map: "Las Venturas",
        language: "English, Russian",
        website: "https://example.org/server",
        discord: "https://discord.gg/darqline",
    };

    fn info<'a>(name: &'a str, mode: &'a str) -> QueryInfo<'a> {
        QueryInfo {
            server_version: "0.1.0-alpha.4",
            minimum_client_version: "",
            name,
            mode,
            players: 12,
            max_players: 100,
            password: false,
            rotations: &[],
            fields: NO_FIELDS,
        }
    }

    #[test]
    fn an_answer_carries_the_newest_rotations_and_still_fits_its_request() {
        let keys: Vec<Identity> = (1..=4).map(|seed| Identity::from_seed([seed; 32])).collect();
        let rotations: Vec<Rotation> = keys
            .windows(2)
            .map(|pair| pair[0].hand_over(&pair[1].public_key()))
            .collect();
        let long = "x".repeat(64);
        let info = QueryInfo {
            server_version: &long,
            minimum_client_version: &long,
            name: &long,
            mode: &long,
            players: 1,
            max_players: 2,
            password: true,
            rotations: &rotations,
            fields: QueryFields {
                map: &long,
                language: &long,
                website: &long,
                discord: &long,
            },
        };
        let nonce = [7u8; NONCE_LEN];
        let answer = answer(&keys[3], &nonce, QUERY_REQUEST_LEN, &info);
        assert!(answer.len() <= QUERY_REQUEST_LEN, "{} bytes", answer.len());

        // After `flags`: the count, then for each statement the key before and its signature, oldest first.
        let tail = &answer[answer.len() - (1 + 2 * 96)..];
        assert_eq!(tail[0], 2, "the two newest of three");
        assert_eq!(tail[1..33], keys[1].public_key());
        assert_eq!(tail[33..97], rotations[1].signature);
        assert_eq!(tail[97..129], keys[2].public_key());
        assert_eq!(tail[129..], rotations[2].signature);

        let none = QueryInfo { rotations: &[], ..info };
        assert_eq!(
            super::answer(&keys[3], &nonce, QUERY_REQUEST_LEN, &none).last(),
            Some(&0)
        );

        // The longest answer of all: every field cut to its limit after the two rotations.
        let long = "x".repeat(200);
        let full = QueryInfo {
            fields: QueryFields {
                map: &long,
                language: &long,
                website: &long,
                discord: &long,
            },
            ..info
        };
        let with_fields = super::answer(&keys[3], &nonce, QUERY_FIELDS_REQUEST_LEN, &full);
        assert_eq!(
            with_fields.len(),
            answer.len() + 4 + MAP_TEXT_LEN + LANGUAGE_LEN + WEBSITE_LEN + DISCORD_LEN
        );
        assert!(
            with_fields.len() <= QUERY_FIELDS_REQUEST_LEN,
            "{} bytes",
            with_fields.len()
        );
    }

    #[test]
    fn only_a_long_request_gets_the_listing_fields_after_the_rotations() {
        let id = Identity::from_seed([1; 32]);
        let nonce = [7u8; NONCE_LEN];
        let filled = QueryInfo {
            fields: FIELDS,
            ..info("Friends", "Freeroam")
        };
        let short = answer(&id, &nonce, QUERY_FIELDS_REQUEST_LEN - 1, &filled);
        assert_eq!(short.last(), Some(&0), "ends with the count of no rotations");
        let long = answer(&id, &nonce, QUERY_FIELDS_REQUEST_LEN, &filled);
        // The same answer up to the rotations, apart from the signature, which covers the whole body.
        assert_eq!(long[..38], short[..38]);
        assert_eq!(long[102..short.len()], short[102..]);
        let mut tail = &long[short.len()..];
        for expected in [FIELDS.map, FIELDS.language, FIELDS.website, FIELDS.discord] {
            let n = tail[0] as usize;
            assert_eq!(&tail[1..1 + n], expected.as_bytes());
            tail = &tail[1 + n..];
        }
        assert!(tail.is_empty());
        let empty = answer(&id, &nonce, QUERY_FIELDS_REQUEST_LEN, &info("Friends", "Freeroam"));
        assert_eq!(empty[short.len()..], [0, 0, 0, 0], "four empty strings");
    }

    // The request and its answer the launcher's codec is checked against: seed 0x42..42, nonce 0x5A..5A.
    const FIX_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/fixtures/protocol");

    fn fixture_pair() -> (Vec<u8>, Vec<u8>) {
        let nonce = [0x5A; NONCE_LEN];
        let info = QueryInfo {
            server_version: "0.1.0-alpha.4",
            minimum_client_version: "",
            name: "DarqlineMP",
            mode: "Freeroam",
            players: 12,
            max_players: 100,
            password: true,
            rotations: &[],
            fields: FIELDS,
        };
        (
            request(nonce),
            answer(&Identity::from_seed([0x42; 32]), &nonce, QUERY_REQUEST_LEN, &info),
        )
    }

    // The same server asked with a request long enough for its listing fields.
    fn fields_fixture_pair() -> (Vec<u8>, Vec<u8>) {
        let nonce = [0x5A; NONCE_LEN];
        let (_, short) = fixture_pair();
        let info = QueryInfo {
            server_version: "0.1.0-alpha.4",
            minimum_client_version: "",
            name: "DarqlineMP",
            mode: "Freeroam",
            players: 12,
            max_players: 100,
            password: true,
            rotations: &[],
            fields: FIELDS,
        };
        let long = answer(
            &Identity::from_seed([0x42; 32]),
            &nonce,
            QUERY_FIELDS_REQUEST_LEN,
            &info,
        );
        assert_eq!(long[102..short.len()], short[102..]);
        (request_of(nonce, QUERY_FIELDS_REQUEST_LEN), long)
    }

    // The same answer from a server whose identity moved from the keys of seeds 0x40 and 0x41 to the one of 0x42.
    fn rotated_fixture() -> Vec<u8> {
        let keys: Vec<Identity> = [0x40, 0x41, 0x42].map(|seed| Identity::from_seed([seed; 32])).into();
        let rotations = [
            keys[0].hand_over(&keys[1].public_key()),
            keys[1].hand_over(&keys[2].public_key()),
        ];
        let info = QueryInfo {
            server_version: "0.1.0-alpha.4",
            minimum_client_version: "",
            name: "DarqlineMP",
            mode: "Freeroam",
            players: 12,
            max_players: 100,
            password: true,
            rotations: &rotations,
            fields: NO_FIELDS,
        };
        answer(&keys[2], &[0x5A; NONCE_LEN], QUERY_REQUEST_LEN, &info)
    }

    #[test]
    #[ignore] // run `cargo test gen_query_fixtures -- --ignored` to (re)write the committed fixtures
    fn gen_query_fixtures() {
        let (req, ans) = fixture_pair();
        std::fs::write(format!("{FIX_DIR}/query_request.bin"), req).unwrap();
        std::fs::write(format!("{FIX_DIR}/query_answer.bin"), ans).unwrap();
        std::fs::write(format!("{FIX_DIR}/query_answer_rotated.bin"), rotated_fixture()).unwrap();
        let (req, ans) = fields_fixture_pair();
        std::fs::write(format!("{FIX_DIR}/query_request_fields.bin"), req).unwrap();
        std::fs::write(format!("{FIX_DIR}/query_answer_fields.bin"), ans).unwrap();
    }

    #[test]
    fn query_fixtures_match() {
        let (req, ans) = fixture_pair();
        assert_eq!(
            std::fs::read(format!("{FIX_DIR}/query_request.bin")).expect("fixture"),
            req
        );
        assert_eq!(
            std::fs::read(format!("{FIX_DIR}/query_answer.bin")).expect("fixture"),
            ans
        );
        assert_eq!(
            std::fs::read(format!("{FIX_DIR}/query_answer_rotated.bin")).expect("fixture"),
            rotated_fixture()
        );
        let (req, ans) = fields_fixture_pair();
        assert_eq!(
            std::fs::read(format!("{FIX_DIR}/query_request_fields.bin")).expect("fixture"),
            req
        );
        assert_eq!(
            std::fs::read(format!("{FIX_DIR}/query_answer_fields.bin")).expect("fixture"),
            ans
        );
    }

    #[test]
    fn a_padded_query_gives_its_nonce_and_anything_else_is_dropped() {
        let nonce = [5u8; NONCE_LEN];
        assert_eq!(parse_request(&request(nonce)), Some(nonce));
        let mut longer = request(nonce);
        longer.extend_from_slice(&[0; 100]);
        assert_eq!(parse_request(&longer), Some(nonce));
        assert_eq!(parse_request(&request(nonce)[..QUERY_REQUEST_LEN - 1]), None, "short");
        let mut magic = request(nonce);
        magic[1] = b'X';
        assert_eq!(parse_request(&magic), None, "magic");
        let mut id = request(nonce);
        id[0] = 0x01;
        assert_eq!(parse_request(&id), None, "packet id");
        assert_eq!(parse_request(&[]), None);
    }

    #[test]
    fn the_answer_is_signed_over_the_nonce_and_never_larger_than_the_request() {
        let id = Identity::from_seed([1; 32]);
        let nonce = [7u8; NONCE_LEN];
        let long = "N".repeat(200);
        let ans = answer(&id, &nonce, QUERY_REQUEST_LEN, &info(&long, &"M".repeat(200)));
        assert!(ans.len() <= QUERY_REQUEST_LEN, "{} bytes", ans.len());
        assert_eq!(ans[..6], [QUERY_PACKET_ID, b'D', b'Q', b'R', b'Y', QUERY_VERSION]);
        assert_eq!(ans[6..38], id.public_key());
        let sig = Signature::from_slice(&ans[38..102]).expect("signature");
        let key = VerifyingKey::from_bytes(&id.public_key()).expect("key");
        let signed = |n: &[u8]| [QUERY_SIGNATURE_CONTEXT, n, &ans[..38], &ans[102..]].concat();
        assert!(key.verify_strict(&signed(&nonce), &sig).is_ok());
        assert!(
            key.verify(&signed(&[0; NONCE_LEN]), &sig).is_err(),
            "bound to the nonce"
        );
    }

    #[test]
    fn the_body_carries_the_revision_and_the_server_s_strings() {
        let ans = answer(
            &Identity::from_seed([1; 32]),
            &[0; NONCE_LEN],
            QUERY_REQUEST_LEN,
            &info("Привет", "Freeroam"),
        );
        let body = &ans[102..];
        assert_eq!(u16::from_le_bytes([body[0], body[1]]), PROTOCOL_VERSION);
        let mut at = 2;
        let mut take = || {
            let n = body[at] as usize;
            let s = std::str::from_utf8(&body[at + 1..at + 1 + n])
                .expect("utf-8")
                .to_string();
            at += 1 + n;
            s
        };
        assert_eq!(take(), "0.1.0-alpha.4");
        assert_eq!(take(), "");
        assert_eq!(take(), "Привет");
        assert_eq!(take(), "Freeroam");
        assert_eq!(
            body[at..],
            [12, 0, 100, 0, 0, 0],
            "players, slots, flags without a password, no rotations"
        );
    }

    #[test]
    fn a_cut_string_stays_whole_utf8() {
        let ans = answer(
            &Identity::from_seed([1; 32]),
            &[0; NONCE_LEN],
            QUERY_REQUEST_LEN,
            &info(&"ж".repeat(40), ""),
        );
        // The body after the signature: protocol_version, then the two version strings.
        let at = 38 + 64 + 2 + 1 + "0.1.0-alpha.4".len() + 1;
        assert_eq!(ans[at], 64, "the name is cut to its 64 bytes");
        assert!(std::str::from_utf8(&ans[at + 1..at + 1 + 64]).is_ok());
    }

    #[test]
    fn a_text_field_is_printable_and_short() {
        assert!(valid_text("", MODE_TEXT_LEN));
        assert!(valid_text("Freeroam / TDM", MODE_TEXT_LEN));
        assert!(valid_text(&"ж".repeat(16), MODE_TEXT_LEN));
        assert!(!valid_text(&"ж".repeat(17), MODE_TEXT_LEN));
        assert!(!valid_text(" Freeroam", MODE_TEXT_LEN));
        assert!(!valid_text("Free\nroam", MODE_TEXT_LEN));
        assert!(!valid_text("Free\u{200B}roam", MODE_TEXT_LEN));
    }

    #[test]
    fn a_website_is_an_https_link_to_a_dns_name() {
        for ok in [
            "",
            "https://example.org",
            "https://www.example.org/",
            "https://forum.example.co.uk:8443/t/rules?page=2#top",
            "https://example.org/%D0%BF%D1%80%D0%B8",
        ] {
            assert!(valid_website(ok), "{ok}");
        }
        let long = format!("https://example.org/{}", "a".repeat(WEBSITE_LEN));
        for bad in [
            "example.org",
            "http://example.org",
            "https://",
            "https://localhost",
            "https://192.168.0.1",
            "https://user:pass@example.org",
            "https://example.org:0",
            "https://example.org:99999",
            "https://-example.org",
            "https://exa mple.org",
            "https://example.org/a b",
            "https://example.org/<script>",
            "https://example.org/\"",
            "https://example.org/%",
            "https://example.org/%4",
            "https://example.org/%zz",
            "https://пример.рф",
            "javascript:alert(1)",
            " https://example.org",
            &long,
        ] {
            assert!(!valid_website(bad), "{bad}");
        }
    }

    #[test]
    fn a_discord_link_is_an_invite() {
        for ok in ["", "https://discord.gg/darqline", "https://discord.com/invite/Ab-12"] {
            assert!(valid_discord(ok), "{ok}");
        }
        for bad in [
            "discord.gg/darqline",
            "http://discord.gg/darqline",
            "https://discord.gg/",
            "https://discord.gg/a",
            "https://discord.gg/darqline/extra",
            "https://discord.gg/darqline?x=1",
            "https://discord.com/channels/1/2",
            "https://discord.gg.example.org/darqline",
            "https://example.org/darqline",
            &format!("https://discord.gg/{}", "a".repeat(33)),
        ] {
            assert!(!valid_discord(bad), "{bad}");
        }
    }

    #[test]
    fn answers_are_limited_per_address_and_for_the_server() {
        let mut limit = QueryLimit::new();
        let t0 = Instant::now();
        let ip = IpAddr::from([203, 0, 113, 1]);
        let answered = (0..100).filter(|_| limit.allow(ip, t0)).count();
        assert_eq!(answered, PER_IP_BURST as usize);
        assert!(
            limit.allow(ip, t0 + Duration::from_millis(1100)),
            "refills one a second"
        );
        // Twice the total in addresses: the hash puts a few of them in one share, which must not keep the total from
        // running out.
        let mut limit = QueryLimit::new();
        let total = (0..2 * GLOBAL_PER_SEC)
            .filter(|i| limit.allow(IpAddr::from(i.to_be_bytes()), t0))
            .count();
        assert_eq!(total, GLOBAL_PER_SEC as usize);
        assert!(limit.allow(IpAddr::from([198, 51, 100, 1]), t0 + Duration::from_secs(1)));
    }
}
