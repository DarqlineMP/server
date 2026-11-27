//! Teams: resource-owned entities on the server. Membership lives on the player, so a departure takes it along, and the
//! client only ever learns the damage group, never the team.

pub(crate) const MAX_TEAM_NAME: usize = 64;

/// Team ids start at 1, so this never matches a team.
pub(crate) const NO_DAMAGE_GROUP: u32 = 0;

/// Name and color are metadata; `friendly_fire` decides whether its members can hurt each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Team {
    pub name: String,
    pub color: u32,
    pub friendly_fire: bool,
}

impl Team {
    /// The damage group of its members: the team id with friendly fire off, else none.
    pub(crate) fn damage_group(&self, id: u32) -> u32 {
        if self.friendly_fire { NO_DAMAGE_GROUP } else { id }
    }
}

/// A shared group refuses damage; no group refuses nothing.
pub(crate) fn same_damage_group(a: u32, b: u32) -> bool {
    a != NO_DAMAGE_GROUP && a == b
}

/// Non-empty, in length, no control characters.
pub(crate) fn valid_team_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_TEAM_NAME && !name.chars().any(char::is_control)
}
