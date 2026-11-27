//! Voice chat on the server: who may transmit and who hears whom (`plane`) and the checks of an incoming frame
//! (`intake`). The relay runs in the game connection's listener (`transport`). The envelopes are the
//! `darqlinemp-voice` crate's. See docs/protocol/voice.md, ADR 0051 and ADR 0067.

pub(crate) mod channels;
pub mod intake;
pub mod plane;

pub use plane::{ChannelRoute, DistanceOwner, Output, Peer, Route, Routes};

/// The voice state inside the game session: the plane and the routes of its last pass until the server loop takes them.
#[derive(Default)]
pub(crate) struct Voice {
    pub(crate) plane: plane::Plane,
    pub(crate) routes: Option<Routes>,
}
