//! Voice chat on the server: who may transmit and who hears whom (`plane`) and the checks of an incoming frame
//! (`intake`). The relay runs in the game connection's listener (`transport`). The envelopes are the
//! `darqlinemp-voice` crate's. See docs/protocol/voice.md, ADR 0051.

pub(crate) mod channels;
pub mod intake;
pub mod plane;

pub use plane::{ChannelRoute, DistanceOwner, Output, Peer, Route, RouteChange, Targets};

/// The voice state inside the game session.
#[derive(Default)]
pub(crate) struct Voice {
    pub(crate) plane: plane::Plane,
    /// How strongly the players' clients muffle a voice behind an obstacle, in percent; 0 is off. Every `VoicePolicy`
    /// carries it.
    pub(crate) occlusion: u8,
}
