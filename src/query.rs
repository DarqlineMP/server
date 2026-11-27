//! Server query: what the launcher and the server list ask before anyone connects (name, players, revision) and the
//! proof that the answer comes from the holder of the server identity. Its format is frozen apart from
//! `PROTOCOL_VERSION`, so a launcher tells an older server from a newer one without connecting.
//! See docs/protocol/connection.md §Server query.

use std::net::IpAddr;
use std::time::Instant;

use crate::identity::{Identity, Rotation};
use crate::protocol::{MODE_TEXT_LEN, NONCE_LEN, QUERY_MAX_ROTATIONS, QueryAnswer, UnsignedQueryAnswer};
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
}

/// The signed answer to the query that carried `nonce`.
pub fn answer(identity: &Identity, nonce: &[u8; NONCE_LEN], info: &QueryInfo<'_>) -> Vec<u8> {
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
        },
    );
    let signature = identity.sign(&unsigned.signed_message(nonce));
    unsigned.signed(&signature)
}

/// A mode text the query can carry: empty, or printable UTF-8 within `MODE_TEXT_LEN` without surrounding spaces.
pub fn valid_mode_text(text: &str) -> bool {
    text.len() <= MODE_TEXT_LEN && text.trim() == text && text.chars().all(|c| !c.is_control() && !is_format_char(c))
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
        PROTOCOL_VERSION, QUERY_MAGIC, QUERY_PACKET_ID, QUERY_REQUEST_LEN, QUERY_SIGNATURE_CONTEXT, QUERY_VERSION,
        read_query_request as parse_request,
    };
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};

    fn request(nonce: [u8; NONCE_LEN]) -> Vec<u8> {
        let mut r = vec![QUERY_PACKET_ID];
        r.extend_from_slice(&QUERY_MAGIC);
        r.push(QUERY_VERSION);
        r.extend_from_slice(&nonce);
        r.resize(QUERY_REQUEST_LEN, 0);
        r
    }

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
        };
        let nonce = [7u8; NONCE_LEN];
        let answer = answer(&keys[3], &nonce, &info);
        assert!(answer.len() <= QUERY_REQUEST_LEN, "{} bytes", answer.len());

        // After `flags`: the count, then for each statement the key before and its signature, oldest first.
        let tail = &answer[answer.len() - (1 + 2 * 96)..];
        assert_eq!(tail[0], 2, "the two newest of three");
        assert_eq!(tail[1..33], keys[1].public_key());
        assert_eq!(tail[33..97], rotations[1].signature);
        assert_eq!(tail[97..129], keys[2].public_key());
        assert_eq!(tail[129..], rotations[2].signature);

        let none = QueryInfo { rotations: &[], ..info };
        assert_eq!(super::answer(&keys[3], &nonce, &none).last(), Some(&0));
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
        };
        (request(nonce), answer(&Identity::from_seed([0x42; 32]), &nonce, &info))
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
        };
        answer(&keys[2], &[0x5A; NONCE_LEN], &info)
    }

    #[test]
    #[ignore] // run `cargo test gen_query_fixtures -- --ignored` to (re)write the committed fixtures
    fn gen_query_fixtures() {
        let (req, ans) = fixture_pair();
        std::fs::write(format!("{FIX_DIR}/query_request.bin"), req).unwrap();
        std::fs::write(format!("{FIX_DIR}/query_answer.bin"), ans).unwrap();
        std::fs::write(format!("{FIX_DIR}/query_answer_rotated.bin"), rotated_fixture()).unwrap();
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
        let ans = answer(&id, &nonce, &info(&long, &"M".repeat(200)));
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
            &info(&"ж".repeat(40), ""),
        );
        // The body after the signature: protocol_version, then the two version strings.
        let at = 38 + 64 + 2 + 1 + "0.1.0-alpha.4".len() + 1;
        assert_eq!(ans[at], 64, "the name is cut to its 64 bytes");
        assert!(std::str::from_utf8(&ans[at + 1..at + 1 + 64]).is_ok());
    }

    #[test]
    fn mode_text_is_printable_and_short() {
        assert!(valid_mode_text(""));
        assert!(valid_mode_text("Freeroam / TDM"));
        assert!(valid_mode_text(&"ж".repeat(16)));
        assert!(!valid_mode_text(&"ж".repeat(17)));
        assert!(!valid_mode_text(" Freeroam"));
        assert!(!valid_mode_text("Free\nroam"));
        assert!(!valid_mode_text("Free\u{200B}roam"));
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
