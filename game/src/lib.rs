//! The game connection (ADR 0066) without its I/O: the datagrams of the handshake, the protection of every datagram
//! after it, and the frames they carry. Both the server and the game client drive it over their own UDP sockets. The
//! game packets themselves are the server crate's `protocol` module. See docs/protocol/connection.md.

mod handshake;
mod mask;
mod random;
mod session;
#[cfg(feature = "test-support")]
pub mod test_support;

use std::time::Duration;

pub use handshake::{ClientHandshake, ClientStep, Request, Responder};
#[cfg(feature = "test-support")]
pub use random::Random;
pub use session::{Connection, Opener, ReplayWindow, Sealer};

/// The largest UDP payload either end sends: every path games use takes it without fragmentation.
pub const MAX_UDP_PAYLOAD: usize = 1200;

/// What a datagram of an established connection adds to its frame's payload: the packet number, the frame byte and
/// the authentication tag.
pub const OVERHEAD: usize = session::PACKET_NUMBER_LEN + 1 + session::TAG_LEN;

/// The largest game packet: one datagram of `MAX_UDP_PAYLOAD`.
pub const MAX_DATAGRAM_LEN: usize = MAX_UDP_PAYLOAD - OVERHEAD;

/// The binding of a connection: its Noise handshake hash, which the handshake proofs sign.
pub const BINDING_LEN: usize = 32;

/// The server's identity key: an Ed25519 public key.
pub const IDENTITY_LEN: usize = 32;

/// A handshake datagram or a `ClientHello` without an answer is sent again after this.
pub const RESEND: Duration = Duration::from_millis(500);

/// How long the server answers the datagrams of a connection it closed with the close again; a client does not.
pub const CLOSE_LINGER: Duration = Duration::from_secs(2);

/// The frame of a datagram on an established connection: its first plaintext byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Frame {
    /// `ClientHello` from the client, `ServerHello` from the server.
    Hello = 0,
    /// One game packet.
    Packet = 1,
    /// The end of the connection: a close code and its reason (`close_payload`).
    Close = 2,
    /// One voice envelope: `ClientVoice` from the client, `ServerVoice` from the server (docs/protocol/voice.md).
    Voice = 3,
    /// Two or more game packets, each after its length (`batch`, `split_packets`); from the server only.
    Packets = 4,
}

impl Frame {
    pub fn from_byte(byte: u8) -> Option<Frame> {
        Some(match byte {
            0 => Frame::Hello,
            1 => Frame::Packet,
            2 => Frame::Close,
            3 => Frame::Voice,
            4 => Frame::Packets,
            _ => return None,
        })
    }
}

/// What a packet adds to a packets frame besides its bytes: its length, a little-endian `u16`.
pub const PACKET_LEN: usize = 2;

/// The frame `batch` builds: its kind, its payload and how many of the packets it carries, from the first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub frame: Frame,
    pub payload: Vec<u8>,
    pub packets: usize,
}

/// One frame that carries as many of `packets` as fit within `MAX_DATAGRAM_LEN`, in order from the first: a packet
/// frame for a packet that travels alone, a packets frame for two or more; None for no packets. A first packet longer
/// than `MAX_DATAGRAM_LEN` travels alone, and the seal refuses it.
pub fn batch(packets: &[&[u8]]) -> Option<Batch> {
    let first = packets.first()?;
    let mut count = 1;
    let mut len = PACKET_LEN + first.len();
    while let Some(next) = packets.get(count) {
        if len + PACKET_LEN + next.len() > MAX_DATAGRAM_LEN {
            break;
        }
        len += PACKET_LEN + next.len();
        count += 1;
    }
    if count == 1 {
        return Some(Batch {
            frame: Frame::Packet,
            payload: first.to_vec(),
            packets: 1,
        });
    }
    let mut payload = Vec::with_capacity(len);
    for packet in &packets[..count] {
        // Within MAX_DATAGRAM_LEN, so within u16.
        payload.extend_from_slice(&(packet.len() as u16).to_le_bytes());
        payload.extend_from_slice(packet);
    }
    Some(Batch {
        frame: Frame::Packets,
        payload,
        packets: count,
    })
}

/// The packets of a packets frame's payload, in order; None when it is not one: fewer than two packets, an empty one,
/// or a length past the end.
pub fn split_packets(mut payload: &[u8]) -> Option<Vec<&[u8]>> {
    let mut packets = Vec::new();
    while !payload.is_empty() {
        let (len, rest) = payload.split_first_chunk::<PACKET_LEN>()?;
        let len = usize::from(u16::from_le_bytes(*len));
        if len == 0 || len > rest.len() {
            return None;
        }
        let (packet, rest) = rest.split_at(len);
        packets.push(packet);
        payload = rest;
    }
    (packets.len() >= 2).then_some(packets)
}

/// Why a game connection was closed. A refusal and a kick carry their packet in the close reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CloseCode {
    /// The client ended its session.
    Bye = 0,
    /// The server refused the connection; the reason is its `ConnectReject`.
    Refused = 1,
    /// The server kicked the player; the reason is its `KickNotify`.
    Kicked = 2,
    /// The server ended the session without a word: a timeout or a reliable lane that stopped moving.
    Ended = 3,
    /// The server is shutting down.
    Shutdown = 4,
    /// `ClientHello` names another protocol revision.
    Version = 5,
    /// Something on the connection is not this protocol.
    ProtocolError = 6,
    /// The server could not serve the connection in time.
    Busy = 7,
    /// The closing side has sealed as many datagrams as one key may protect (`Sealer::spent`); the client connects
    /// again.
    KeyLimit = 8,
}

impl CloseCode {
    pub fn from_wire(code: u8) -> Option<CloseCode> {
        Some(match code {
            0 => CloseCode::Bye,
            1 => CloseCode::Refused,
            2 => CloseCode::Kicked,
            3 => CloseCode::Ended,
            4 => CloseCode::Shutdown,
            5 => CloseCode::Version,
            6 => CloseCode::ProtocolError,
            7 => CloseCode::Busy,
            8 => CloseCode::KeyLimit,
            _ => return None,
        })
    }
}

/// The payload of a close frame.
pub fn close_payload(code: CloseCode, reason: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(1 + reason.len());
    payload.push(code as u8);
    payload.extend_from_slice(reason);
    payload
}

/// The code and the reason of a close frame's payload; the code is None when this end does not know it.
pub fn parse_close(payload: &[u8]) -> Option<(Option<CloseCode>, &[u8])> {
    let (&code, reason) = payload.split_first()?;
    Some((CloseCode::from_wire(code), reason))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_close_code_reads_back() {
        for code in 0..9 {
            assert_eq!(CloseCode::from_wire(code).map(|c| c as u8), Some(code));
        }
        assert_eq!(CloseCode::from_wire(9), None);
    }

    #[test]
    fn a_close_payload_reads_back() {
        let payload = close_payload(CloseCode::Kicked, b"reason");
        assert_eq!(parse_close(&payload), Some((Some(CloseCode::Kicked), &b"reason"[..])));
        assert_eq!(parse_close(&[]), None);
    }

    #[test]
    fn a_game_packet_fits_the_udp_payload() {
        assert_eq!(MAX_DATAGRAM_LEN, 1175);
    }

    #[test]
    fn every_frame_byte_reads_back() {
        for byte in 0..5 {
            assert_eq!(Frame::from_byte(byte).map(|f| f as u8), Some(byte));
        }
        assert_eq!(Frame::from_byte(5), None);
    }

    #[test]
    fn a_lone_packet_travels_as_a_packet_frame_and_more_share_a_packets_frame() {
        assert_eq!(
            batch(&[b"one"]),
            Some(Batch {
                frame: Frame::Packet,
                payload: b"one".to_vec(),
                packets: 1,
            })
        );
        let two = batch(&[b"one", b"three"]).expect("a frame");
        assert_eq!((two.frame, two.packets), (Frame::Packets, 2));
        assert_eq!(two.payload, b"\x03\x00one\x05\x00three");
        assert_eq!(split_packets(&two.payload), Some(vec![&b"one"[..], &b"three"[..]]));
        assert_eq!(batch(&[]), None);
    }

    #[test]
    fn a_frame_takes_the_packets_that_fit_one_datagram_in_order() {
        // Of 400 bytes: two fit, as three take 1206 with their lengths.
        let packet = [7u8; 400];
        assert_eq!(batch(&[&packet[..]; 6]).map(|b| b.packets), Some(2));

        // Exactly full: the lengths count.
        let a = vec![1u8; MAX_DATAGRAM_LEN - 2 * PACKET_LEN - 10];
        let full = batch(&[&a, &[2u8; 10]]).expect("a frame");
        assert_eq!((full.packets, full.payload.len()), (2, MAX_DATAGRAM_LEN));
        assert_eq!(batch(&[&a, &[2u8; 11]]).map(|b| b.packets), Some(1));

        // A packet too long for a datagram goes on its own, for the seal to refuse.
        let long = vec![0u8; MAX_DATAGRAM_LEN + 1];
        let alone = batch(&[&long, b"y"]).expect("a frame");
        assert_eq!((alone.frame, alone.packets), (Frame::Packet, 1));
    }

    #[test]
    fn a_payload_that_is_no_packets_frame_splits_into_nothing() {
        assert_eq!(split_packets(b""), None);
        assert_eq!(split_packets(b"\x01\x00a"), None, "one packet");
        assert_eq!(split_packets(b"\x01\x00a\x00\x00"), None, "an empty one");
        assert_eq!(split_packets(b"\x01\x00a\x02\x00b"), None, "past the end");
        assert_eq!(split_packets(b"\x01\x00a\x01"), None, "half a length");
        assert_eq!(split_packets(b"\x01\x00a\x01\x00b"), Some(vec![&b"a"[..], &b"b"[..]]));
    }
}
