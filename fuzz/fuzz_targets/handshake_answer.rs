//! The client's end of the handshake on whatever reaches its socket: cookies and responses that anyone who knows the
//! server's identity key can seal, among other bytes. Nothing completes the handshake without the server's signature:
//! a valid Noise reply with other signature bytes starts it over.

#![no_main]

use dlmp_game::test_support::{
    COOKIE, COOKIE_REQUEST, NONCE_LEN, forge_response, identity, open_handshake, seal_handshake,
};
use dlmp_game::{ClientHandshake, ClientStep, MAX_UDP_PAYLOAD, Random};
use libfuzzer_sys::arbitrary::{self, Arbitrary};
use libfuzzer_sys::fuzz_target;

const SEED: [u8; 32] = [7; 32];

#[derive(Arbitrary, Debug)]
enum Datagram {
    /// Bytes as they come.
    Raw(Vec<u8>),
    /// Sealed as anyone who knows the server's identity key can seal it.
    Sealed { kind: u8, body: Vec<u8>, len: u16 },
    /// A cookie for the client's current request, as an observer who reads the request can make it: its nonce, then
    /// these bytes.
    Cookie { rest: Vec<u8>, len: u16 },
    /// A Noise reply to the client's current init, as an observer who reads the init can make it, carrying these mask
    /// keys and these bytes where the server's signature goes.
    Response {
        keys: [u8; 64],
        signature: [u8; 64],
        len: u16,
    },
}

fuzz_target!(|datagrams: Vec<Datagram>| {
    let identity = identity(&SEED);
    let mut client = ClientHandshake::with_random(&identity, Random::fixed(vec![5; 1024])).expect("an Ed25519 key");
    for datagram in datagrams {
        let (bytes, forged) = match datagram {
            Datagram::Raw(bytes) => (bytes, false),
            Datagram::Sealed { kind, body, len } => (seal_handshake(&identity, kind, &body, len.into()), false),
            Datagram::Cookie { rest, len } => {
                let (kind, request) = open_handshake(&identity, client.datagram()).expect("the client's own datagram");
                if kind != COOKIE_REQUEST {
                    continue;
                }
                let body = [&request[..NONCE_LEN], &rest].concat();
                (seal_handshake(&identity, COOKIE, &body, len.into()), false)
            }
            Datagram::Response { keys, signature, len } => {
                match forge_response(&identity, client.datagram(), &keys, &signature, len.into()) {
                    Some(response) => (response, true),
                    None => continue,
                }
            }
        };
        let step = client.handle(&bytes);
        if let ClientStep::Done(_) = step {
            panic!("a handshake completed without the server's signature");
        }
        if forged {
            assert!(
                matches!(step, ClientStep::WrongIdentity),
                "a Noise reply without the server's signature is not refused as one"
            );
        }
        assert!(client.datagram().len() <= MAX_UDP_PAYLOAD);
    }
});
