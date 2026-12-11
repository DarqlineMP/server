//! The server's end of the handshake on a datagram from an address without a connection: what `Responder` reads, the
//! cookie it checks and the key work it does for a valid one. No answer is longer than the datagram it answers, and
//! only a valid cookie gets the key work.

#![no_main]

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Instant;

use dlmp_game::test_support::{COOKIE_LEN, NONCE_LEN, identity, open_handshake, seal_handshake};
use dlmp_game::{MAX_UDP_PAYLOAD, Random, Request, Responder};
use libfuzzer_sys::arbitrary::{self, Arbitrary};
use libfuzzer_sys::fuzz_target;

const SEED: [u8; 32] = [7; 32];

#[derive(Arbitrary, Debug)]
enum Datagram {
    /// Bytes as they come.
    Raw(Vec<u8>),
    /// Sealed as anyone who knows the server's identity key can seal it.
    Sealed { kind: u8, body: Vec<u8>, len: u16 },
}

#[derive(Arbitrary, Debug)]
struct Input {
    ip: [u8; 16],
    v6: bool,
    port: u16,
    datagram: Datagram,
    /// An init carries the cookie the server gives its address, so the key work runs on the rest of it.
    valid_cookie: bool,
}

fuzz_target!(|input: Input| {
    let now = Instant::now();
    let identity = identity(&SEED);
    let ip = if input.v6 {
        IpAddr::V6(Ipv6Addr::from(input.ip))
    } else {
        IpAddr::V4(Ipv4Addr::new(input.ip[0], input.ip[1], input.ip[2], input.ip[3]))
    };
    let from = SocketAddr::new(ip, input.port);
    let datagram = match input.datagram {
        Datagram::Raw(bytes) => bytes,
        Datagram::Sealed { kind, body, len } => seal_handshake(&identity, kind, &body, len.into()),
    };
    // The reader drops a longer one before the handshake sees it.
    if datagram.len() > MAX_UDP_PAYLOAD {
        return;
    }
    let mut responder = Responder::with_random(&SEED, now, Random::fixed(vec![9; 256]));
    match responder.open(&datagram) {
        None => {}
        Some(Request::Cookie { nonce, len }) => {
            assert_eq!(len, datagram.len());
            let reply = responder.cookie(&nonce, from, len, now);
            assert!(reply.len() <= datagram.len(), "a cookie longer than its request");
        }
        Some(Request::Init { mut cookie, first, len }) => {
            assert_eq!(len, datagram.len());
            if input.valid_cookie {
                let reply = responder.cookie(&[0; NONCE_LEN], from, MAX_UDP_PAYLOAD, now);
                let (_, body) = open_handshake(&identity, &reply).expect("the server's own cookie");
                cookie.copy_from_slice(&body[NONCE_LEN..NONCE_LEN + COOKIE_LEN]);
            }
            let valid = responder.cookie_valid(&cookie, from, now);
            if let Some((_, answer)) = responder.accept(&cookie, &first, from, len, now) {
                assert!(valid, "key work without a valid cookie");
                assert!(answer.len() <= datagram.len(), "a response longer than its init");
            }
        }
    }
});
