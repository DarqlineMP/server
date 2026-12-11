//! `Opener` on the datagrams of an established connection: bytes from the network, and frames the peer seals, since a
//! client holds its connection's keys. A sealed datagram opens to what was sealed, once, while its number is within the
//! window; a modified one never opens. One with an unknown frame byte opens to nothing but uses up its number, and one
//! without a frame byte does not open.

#![no_main]

use std::net::SocketAddr;

use dlmp_game::test_support::{connected, seal_plain};
use dlmp_game::{Frame, MAX_DATAGRAM_LEN, parse_close};
use libfuzzer_sys::arbitrary::{self, Arbitrary};
use libfuzzer_sys::fuzz_target;

const SEED: [u8; 32] = [7; 32];
/// The packet numbers a receiver remembers up to the highest it accepted (docs/protocol/connection.md).
const WINDOW: u64 = 1024;
/// The frame of each frame byte the specification defines, from 0 (docs/protocol/connection.md).
const FRAMES: [Frame; 5] = [Frame::Hello, Frame::Packet, Frame::Close, Frame::Voice, Frame::Packets];

#[derive(Arbitrary, Debug)]
enum Step {
    /// Bytes as they come.
    Raw(Vec<u8>),
    /// The client seals a frame, which arrives now or is held for later.
    Send { frame: u8, payload: Vec<u8>, now: bool },
    /// The client seals any bytes where the frame byte and the payload go.
    SendPlain { plain: Vec<u8>, now: bool },
    /// A datagram sealed before arrives: late, or again.
    Deliver(u16),
    /// A datagram sealed before arrives with one bit flipped.
    Flip { which: u16, bit: u16 },
    /// The client seals datagrams that are lost on the way.
    Lose(u16),
}

struct Sealed {
    datagram: Vec<u8>,
    number: u64,
    /// What the datagram opens to while fresh: None for an unknown frame byte.
    opens_to: Option<(Frame, Vec<u8>)>,
    /// False for a datagram too short to carry a frame byte: the receiver drops it before the authentication.
    authenticates: bool,
    opened: bool,
}

fuzz_target!(|steps: Vec<Step>| {
    let from: SocketAddr = "192.0.2.7:52814".parse().expect("an address");
    let (client, mut server) = connected(&SEED, from);
    let mut sealed: Vec<Sealed> = Vec::new();
    let mut next = 0u64;
    let mut highest: Option<u64> = None;
    for step in steps {
        match step {
            Step::Raw(bytes) => {
                if let Some((Frame::Close, payload)) = server.opener.open(&bytes) {
                    parse_close(&payload);
                }
            }
            Step::Send { frame, payload, now } => {
                let frame = FRAMES[usize::from(frame) % FRAMES.len()];
                let Some(datagram) = client.sealer.seal(frame, &payload) else {
                    assert!(payload.len() > MAX_DATAGRAM_LEN);
                    continue;
                };
                sealed.push(Sealed {
                    datagram,
                    number: next,
                    opens_to: Some((frame, payload)),
                    authenticates: true,
                    opened: false,
                });
                next += 1;
                if now {
                    let last = sealed.len() - 1;
                    deliver(&mut server.opener, &mut sealed, last, &mut highest);
                }
            }
            Step::SendPlain { plain, now } => {
                // The reader drops a datagram longer than MAX_UDP_PAYLOAD before the connection sees it.
                if plain.len() > 1 + MAX_DATAGRAM_LEN {
                    continue;
                }
                let datagram = seal_plain(&client.sealer, &plain).expect("Noise seals a datagram of this length");
                let opens_to = plain
                    .split_first()
                    .and_then(|(&byte, payload)| Some((*FRAMES.get(usize::from(byte))?, payload.to_vec())));
                sealed.push(Sealed {
                    datagram,
                    number: next,
                    opens_to,
                    authenticates: !plain.is_empty(),
                    opened: false,
                });
                next += 1;
                if now {
                    let last = sealed.len() - 1;
                    deliver(&mut server.opener, &mut sealed, last, &mut highest);
                }
            }
            Step::Deliver(which) if !sealed.is_empty() => {
                let which = usize::from(which) % sealed.len();
                deliver(&mut server.opener, &mut sealed, which, &mut highest);
            }
            Step::Flip { which, bit } if !sealed.is_empty() => {
                let mut datagram = sealed[usize::from(which) % sealed.len()].datagram.clone();
                let bit = usize::from(bit) % (datagram.len() * 8);
                datagram[bit / 8] ^= 1 << (bit % 8);
                assert!(server.opener.open(&datagram).is_none(), "a modified datagram opened");
            }
            Step::Lose(count) => {
                for _ in 0..count % 2048 {
                    client.sealer.seal(Frame::Packet, &[]).expect("an empty packet");
                    next += 1;
                }
            }
            Step::Deliver(_) | Step::Flip { .. } => {}
        }
    }
});

// Delivers `sealed[which]` and checks the outcome against the window the specification describes.
fn deliver(opener: &mut dlmp_game::Opener, sealed: &mut [Sealed], which: usize, highest: &mut Option<u64>) {
    let entry = &mut sealed[which];
    let fresh =
        entry.authenticates && !entry.opened && highest.is_none_or(|h| entry.number > h || h - entry.number < WINDOW);
    let opened = opener.open(&entry.datagram);
    if !fresh {
        assert!(
            opened.is_none(),
            "datagram {} opened again, too late or without a frame byte",
            entry.number
        );
        return;
    }
    assert_eq!(
        opened, entry.opens_to,
        "datagram {} does not open to what was sealed",
        entry.number
    );
    if let Some((Frame::Close, payload)) = &entry.opens_to {
        parse_close(payload);
    }
    entry.opened = true;
    *highest = (*highest).max(Some(entry.number));
}
