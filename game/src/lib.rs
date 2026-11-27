//! The game connection (ADR 0066) without its I/O: the datagrams of the handshake, the protection of every datagram
//! after it, and the frames they carry. Both the server and the game client drive it over their own UDP sockets. The
//! game packets themselves are the server crate's `protocol` module. See docs/protocol/connection.md.

mod handshake;
mod mask;
mod session;

use std::time::Duration;

pub use handshake::{ClientHandshake, ClientStep, Request, Responder};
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

/// A side that closed a connection answers its next datagrams with the close for this long.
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
}

impl Frame {
    pub fn from_byte(byte: u8) -> Option<Frame> {
        Some(match byte {
            0 => Frame::Hello,
            1 => Frame::Packet,
            2 => Frame::Close,
            3 => Frame::Voice,
            _ => return None,
        })
    }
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
        for code in 0..8 {
            assert_eq!(CloseCode::from_wire(code).map(|c| c as u8), Some(code));
        }
        assert_eq!(CloseCode::from_wire(8), None);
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
}
