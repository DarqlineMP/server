//! Spawn policy (ADR 0012): the owner of spawn-point selection for connect and respawn, separate from the grant packets
//! and from the global world baseline. MVP: one point for everyone; `select()` gets player context once per-player spawns
//! exist.

/// A spawn point: a position in world coordinates, a facing heading in degrees (the `teleport` convention) and the
/// interior it is in (0 = outside), which the player's scope takes on the grant. The wire layout that carries it
/// (SpawnPlayer / RespawnPlayer / PlayerSpawned) lives in docs/protocol/README.md.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpawnPoint {
    pub pos: [f32; 3],
    pub heading: f32,
    pub interior: i32,
}

impl SpawnPoint {
    /// The heading as the spawn packets carry it: radians.
    pub(crate) fn wire_heading(&self) -> f32 {
        self.heading.to_radians()
    }
}

/// A core `default` plus an optional gamemode `override`; `select()` prefers the override, and clearing it restores the
/// default.
pub struct SpawnPolicy {
    default: SpawnPoint,
    /// Gamemode-owned override: a resource sets it through the facade (`ServerApi::set_spawn`). `None` => the core
    /// default is in effect.
    spawn_override: Option<SpawnPoint>,
}

impl SpawnPolicy {
    /// Core fallback: one fixed point on solid ground (where the client also stages its pre-connect ped), heading 0.
    pub fn new() -> Self {
        Self {
            default: SpawnPoint {
                pos: [2498.6, -1668.4, 13.3],
                heading: 0.0,
                interior: 0,
            },
            spawn_override: None,
        }
    }

    /// Spawn for a player materializing now: the override, else the default.
    pub fn select(&self) -> SpawnPoint {
        self.spawn_override.unwrap_or(self.default)
    }

    /// Sets the gamemode-owned global spawn override. The next connect/respawn selection uses it;
    /// already-connected players are not moved retroactively. The core default is left intact as the fallback.
    pub fn set_override(&mut self, point: SpawnPoint) {
        self.spawn_override = Some(point);
    }

    /// Clears the gamemode override, restoring the core default. The structural seam for a future resource-stop
    /// cleanup (no lifecycle caller yet).
    pub fn clear_override(&mut self) {
        self.spawn_override = None;
    }
}

impl Default for SpawnPolicy {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_returns_the_fixed_point() {
        let policy = SpawnPolicy::new();
        let sp = policy.select();
        assert_eq!(sp.pos, [2498.6, -1668.4, 13.3]);
        assert_eq!(sp.heading, 0.0);
        assert_eq!(sp.interior, 0);
    }

    #[test]
    fn select_is_stable_across_calls() {
        // MVP policy is context-free: every selection is the same point (connect and respawn must agree).
        let policy = SpawnPolicy::new();
        assert_eq!(policy.select(), policy.select());
    }

    #[test]
    fn override_takes_precedence_and_clear_restores_the_default() {
        // A gamemode override wins over the core default; clearing it restores the default, so the
        // default stays a structural fallback that is never overwritten.
        let mut policy = SpawnPolicy::new();
        let default = policy.select();

        let over = SpawnPoint {
            pos: [1.0, 2.0, 3.0],
            heading: 90.0,
            interior: 4,
        };
        policy.set_override(over);
        assert_eq!(policy.select(), over);
        assert_ne!(
            policy.select(),
            default,
            "override must move the spawn off the core default"
        );

        policy.clear_override();
        assert_eq!(
            policy.select(),
            default,
            "clearing the override restores the core default"
        );
    }
}
