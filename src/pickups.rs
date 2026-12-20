//! A pickup as the gamemode describes it: the model, transform and touch policy the server creates it from.

use std::time::Duration;

use crate::ids::PlayerId;

/// Server-side touch policy, never on the wire. `Collectible`: consumed on an accepted touch (despawn + optional
/// respawn). `Static`: a permanent marker. The effect is always the gamemode's (ADR 0019), via `PickupInteracted`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickupBehavior {
    Collectible,
    Static,
}

/// Caller description of a pickup to create (model, transform, policy). `Default` = stock visual (scale 1.0, highlight
/// on, no respawn) shown to everyone, so call sites spell only what they change. `viewer` shows it to that player alone,
/// and the pickup is removed when that player leaves.
#[derive(Debug, Clone, Copy)]
pub struct PickupSpec {
    pub model: u32,
    pub pos: [f32; 3],
    pub scale: f32,
    pub highlight: bool,
    pub behavior: PickupBehavior,
    pub respawn: Option<Duration>,
    pub viewer: Option<PlayerId>,
}

impl Default for PickupSpec {
    fn default() -> Self {
        Self {
            model: 0,
            pos: [0.0; 3],
            scale: 1.0,
            highlight: true,
            behavior: PickupBehavior::Collectible,
            respawn: None,
            viewer: None,
        }
    }
}
