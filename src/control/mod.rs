//! The server side of the secure control channel: its TLS config (`tls`), its listener (`listener`) and the decisions
//! (`plane`). The frames and the pinned client are the `darqlinemp-control` crate's. See
//! docs/protocol/control-channel.md and ADR 0062.

pub mod listener;
pub mod plane;
pub mod tls;

pub use plane::{ConnId, Input, Operator, OperatorCall, Output, SessionKey};

/// The channel's state inside the game session: the plane and what it decided since the server loop last took it.
#[derive(Default)]
pub(crate) struct Channel {
    pub(crate) plane: plane::Plane,
    pub(crate) out: Vec<Output>,
}

#[cfg(test)]
mod tests;
