//! The world scope: the visibility partition every player and entity lives in.

/// World scope, the visibility partition on top of distance: an entity is visible only to players in the same scope.
/// `interior` mirrors the teleport `area`; `virtual_world` is purely logical (`set_virtual_world`, no wire). Default =
/// the main world. `instance` parts the players of one place whom nobody else there may see: the id of the vehicle in a
/// mod shop (ADR 0140), 0 everywhere else. Resources do not see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct WorldScope {
    pub virtual_world: u32,
    pub interior: i32,
    pub instance: u32,
}
