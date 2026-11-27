//! The secure control channel of a DarqlineMP server: a TLS 1.3 connection next to the game's UDP, pinned to the server
//! identity key, that carries bounded requests and their replies. This crate holds what both ends share: the frames
//! (`wire`), the pinned TLS setup (`pin`) and a blocking client (`client`). The server side lives in the server crate.
//! See docs/protocol/control-channel.md.

pub mod client;
pub mod pin;
pub mod wire;

pub use rustls;
