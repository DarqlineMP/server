//! Player states the gamemode reads and sets: what a player is doing in the world and whom its player list names.

/// What a player is doing in the world, derived from the server's own state; the frames only confirm a spawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerLifeState {
    /// Not in the world yet: before its first spawn is granted and confirmed.
    PreSpawn,
    OnFoot,
    Driver,
    Passenger,
    /// Dead, up to the confirmed spawn of the next life.
    Dead,
    /// Its camera follows another player, wherever its body is.
    Spectating,
}

/// Whom a player's list names. Server-side: a player out of it reaches the client neither by id nor by name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlayerListScope {
    #[default]
    All,
    /// The same virtual world, in any interior: stepping indoors does not take a player off the list.
    World,
    /// The players shown to the viewer.
    Stream,
}
