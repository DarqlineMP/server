//! Voice chat's side of the session: each pass tells the players what changed for them on the reliable lane and leaves
//! the routes for the relay.

use crate::event::{GameEvent, PlayerVoice};
use crate::protocol::{Outbound, VoiceChannel};
use crate::sdk::PlayerId;
use crate::send::Send;
use crate::voice::{Output, Routes};

use super::Session;

impl Session {
    /// Turns voice chat on or off: the server config's `[voice] enabled`.
    pub fn set_voice(&mut self, enabled: bool) {
        self.voice.plane.set_enabled(enabled);
    }

    /// How far a voice carries when no resource set the speaker's own, world units: the config's `[voice] distance`,
    /// whether voice is on or not.
    pub fn set_voice_distance(&mut self, distance: f32) {
        self.voice.plane.set_default_distance(distance);
    }

    /// The game connections whose frames the relay took since the last call, at the step time.
    pub fn voice_talking(&mut self, keys: Vec<(u32, u32)>) {
        self.voice.plane.talking(self.roster.now(), keys);
        self.raise_voice_edges();
    }

    // A player that started or stopped speaking, as an event for the resources.
    fn raise_voice_edges(&mut self) {
        for ((id, token), speaking) in self.voice.plane.take_edges() {
            if self.roster.player_token(id) == Some(token) {
                self.roster.push_event(GameEvent::Voice(PlayerVoice {
                    player: PlayerId(id),
                    speaking,
                }));
            }
        }
    }

    /// One pass of voice chat: who hears whom until the next one. Returns the packets that tell players their policy
    /// and channels.
    pub fn voice_pass(&mut self) -> Vec<Send> {
        let players = self.roster.voice_players();
        let (out, routes) = self.voice.plane.pass(self.roster.now(), &players);
        if self.voice.plane.enabled() {
            self.voice.routes = Some(routes);
        }
        self.raise_voice_edges();
        out.into_iter()
            .filter_map(|output| match output {
                Output::Policy { key, may_transmit } => self
                    .roster
                    .send_voice(key, |event_id| Outbound::VoicePolicy { event_id, may_transmit }),
                Output::Channels { key, channels } => {
                    let channels: Vec<VoiceChannel> = channels
                        .into_iter()
                        .map(|(id, name)| VoiceChannel { id, name })
                        .collect();
                    self.roster.send_voice(key, |event_id| Outbound::VoiceChannels {
                        event_id,
                        channels: channels.clone(),
                    })
                }
            })
            .collect()
    }

    /// The routes of the last pass, once, for the relay.
    pub fn take_voice_routes(&mut self) -> Option<Routes> {
        self.voice.routes.take()
    }

    /// Players in voice chat, for the performance report.
    pub fn voice_participants(&self) -> usize {
        self.voice.plane.participants()
    }
}
