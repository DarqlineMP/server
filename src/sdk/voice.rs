//! Voice chat: mute, hearing distance and voice channels (ADR 0051).

use dlmp_voice::wire::ChannelSound;

use crate::event::VoiceChannelChange;
use crate::ids::{PlayerId, VoiceChannelId};

use super::ServerApi;
use super::error::ApiError;

/// Read-only view of a voice channel; its members are `voice_channel_players`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceChannelView {
    pub name: String,
    /// Players near a member who talks into the channel hear that member too.
    pub nearby: bool,
    /// Dead, not yet spawned and spectating members may speak in it, not only living ones.
    pub anyone_speaks: bool,
    /// How members play its voices.
    pub sound: ChannelSound,
}

impl ServerApi<'_> {
    /// Stops the player's voice from reaching anyone, or lets it through again. The player still hears the others.
    /// Kept for the connection, through death and respawn; gone on a disconnect. Valid in PreSpawn or dead.
    pub fn set_voice_muted(&mut self, id: PlayerId, muted: bool) -> Result<(), ApiError> {
        let token = self.roster.player_token(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        self.voice.plane.set_may_transmit((id.0, token), !muted);
        Ok(())
    }

    /// Whether the game mode muted the player's voice (`set_voice_muted`); None when no such player is connected.
    pub fn voice_muted(&self, id: PlayerId) -> Option<bool> {
        let token = self.roster.player_token(id.0)?;
        Some(!self.voice.plane.may_transmit((id.0, token)))
    }

    /// Sets how far the player's voice carries nearby, world units (`MIN_DISTANCE..=MAX_DISTANCE` of the voice wire),
    /// in the name of `owner`; None puts the server's default back. Kept for the connection, through death and respawn;
    /// gone on a disconnect and when `owner` stops while it set the value last.
    pub fn set_voice_distance(
        &mut self,
        id: PlayerId,
        distance: Option<f32>,
        owner: crate::voice::DistanceOwner,
    ) -> Result<(), ApiError> {
        let token = self.roster.player_token(id.0).ok_or(ApiError::PlayerNotFound(id))?;
        if let Some(distance) = distance
            && !dlmp_voice::wire::distance_ok(distance)
        {
            return Err(ApiError::InvalidVoiceDistance(distance));
        }
        self.voice.plane.set_distance((id.0, token), distance, owner);
        Ok(())
    }

    /// How far the player's voice carries nearby now, world units: a resource's value or the server's default. None
    /// when no such player is connected.
    pub fn voice_distance(&self, id: PlayerId) -> Option<f32> {
        let token = self.roster.player_token(id.0)?;
        Some(self.voice.plane.distance((id.0, token)))
    }

    /// Puts the default back for every voice whose distance `owner` set last: the owner stopped.
    pub fn reset_voice_distances(&mut self, owner: crate::voice::DistanceOwner) {
        self.voice.plane.reset_distances_of(owner);
    }

    /// Whether the player is speaking in voice chat now: the server takes its voice frames. None when no such player
    /// is connected.
    pub fn voice_speaking(&self, id: PlayerId) -> Option<bool> {
        let token = self.roster.player_token(id.0)?;
        Some(self.voice.plane.speaking((id.0, token)))
    }

    /// Creates a voice channel with no members. Its members hear each other at any distance, in any world and interior,
    /// and play its voices with `sound`.
    pub fn add_voice_channel(
        &mut self,
        name: &str,
        nearby: bool,
        anyone_speaks: bool,
        sound: ChannelSound,
    ) -> Result<VoiceChannelId, ApiError> {
        if !dlmp_voice::wire::channel_name_ok(name) {
            return Err(ApiError::InvalidVoiceChannel(
                "a name is 1..32 bytes with no control characters",
            ));
        }
        self.voice
            .plane
            .create_channel(name, nearby, anyone_speaks, sound)
            .map(VoiceChannelId)
            .ok_or(ApiError::TooManyPrimitives)
    }

    /// Removes a voice channel; its members stop hearing it at the next voice pass. Raises no event.
    pub fn remove_voice_channel(&mut self, id: VoiceChannelId) -> Result<(), ApiError> {
        self.voice
            .plane
            .remove_channel(id.0)
            .map(|_| ())
            .ok_or(ApiError::VoiceChannelNotFound(id))
    }

    pub fn voice_channel(&self, id: VoiceChannelId) -> Option<VoiceChannelView> {
        self.voice.plane.channel(id.0).map(|c| VoiceChannelView {
            name: c.name.clone(),
            nearby: c.nearby,
            anyone_speaks: c.anyone_speaks,
            sound: c.sound,
        })
    }

    /// The members in the order they joined; None without such a channel.
    pub fn voice_channel_players(&self, id: VoiceChannelId) -> Option<Vec<PlayerId>> {
        let channel = self.voice.plane.channel(id.0)?;
        Some(
            channel
                .members
                .iter()
                .filter(|&&(player, token)| self.roster.player_token(player) == Some(token))
                .map(|&(player, _)| PlayerId(player))
                .collect(),
        )
    }

    /// Adds a player to a voice channel and raises `VoiceChannelChange`; a member already is left as it is. The player
    /// hears the channel from the next voice pass on. Valid in any life state.
    pub fn add_voice_channel_player(&mut self, id: VoiceChannelId, player: PlayerId) -> Result<(), ApiError> {
        use crate::voice::channels::JoinError;
        let token = self
            .roster
            .player_token(player.0)
            .ok_or(ApiError::PlayerNotFound(player))?;
        match self.voice.plane.join_channel(id.0, (player.0, token)) {
            Ok(joined) => {
                if joined {
                    self.roster
                        .push_event(crate::event::GameEvent::VoiceChannel(VoiceChannelChange {
                            channel: id,
                            player,
                            joined: true,
                        }));
                }
                Ok(())
            }
            Err(JoinError::NoChannel) => Err(ApiError::VoiceChannelNotFound(id)),
            Err(JoinError::ChannelFull) => Err(ApiError::VoiceChannelFull(id)),
            Err(JoinError::PlayerFull) => Err(ApiError::TooManyVoiceChannels(player)),
        }
    }

    /// Takes a player out of a voice channel and raises `VoiceChannelChange`; a player who is no member is left as it
    /// is. The player stops hearing the channel at the next voice pass.
    pub fn remove_voice_channel_player(&mut self, id: VoiceChannelId, player: PlayerId) -> Result<(), ApiError> {
        let token = self
            .roster
            .player_token(player.0)
            .ok_or(ApiError::PlayerNotFound(player))?;
        let left = self
            .voice
            .plane
            .leave_channel(id.0, (player.0, token))
            .ok_or(ApiError::VoiceChannelNotFound(id))?;
        if left {
            self.roster
                .push_event(crate::event::GameEvent::VoiceChannel(VoiceChannelChange {
                    channel: id,
                    player,
                    joined: false,
                }));
        }
        Ok(())
    }
}
