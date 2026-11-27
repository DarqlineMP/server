//! What the server sends: one packet and the addresses it goes to.

use std::net::SocketAddr;

use crate::protocol::{KICK_REASON_LEN, Outbound};

/// One packet destined for one or more recipients. The transport encodes it once and sends to every address in `to`
/// (encode-once / send-many).
#[derive(Debug, Clone, PartialEq)]
pub struct Send {
    pub to: Vec<SocketAddr>,
    pub packet: Outbound,
}

impl Send {
    /// A packet for one recipient: every packet of a reliable lane, which numbers its events per connection.
    pub(crate) fn one(to: SocketAddr, packet: Outbound) -> Send {
        Send { to: vec![to], packet }
    }

    /// The `KickNotify` that ends a connection with `reason`, which the caller kept within `KICK_REASON_LEN`.
    pub(crate) fn kick(to: SocketAddr, reason: &str) -> Send {
        debug_assert!(reason.len() <= KICK_REASON_LEN, "kick reason over the field");
        let mut field = [0u8; KICK_REASON_LEN];
        let len = reason.len().min(KICK_REASON_LEN);
        field[..len].copy_from_slice(&reason.as_bytes()[..len]);
        Send::one(to, Outbound::KickNotify { reason: field })
    }

    /// Each of `packets` for the one recipient, in order.
    pub(crate) fn each(to: SocketAddr, packets: Vec<Outbound>) -> Vec<Send> {
        packets.into_iter().map(|packet| Send::one(to, packet)).collect()
    }
}
