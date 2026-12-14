//! Voice chat's side of the session: each pass tells the players what changed for them on the reliable lane and leaves
//! the route changes for the relay.

use crate::event::{GameEvent, PlayerVoice};
use crate::protocol::{MAX_VOICE_OCCLUSION, Outbound};
use crate::sdk::PlayerId;
use crate::send::Send;
use crate::voice::plane::Refresh;
use crate::voice::{Output, RouteChange};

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

    /// How strongly the players' clients muffle a voice behind an obstacle or in a closed car, in percent up to
    /// `MAX_VOICE_OCCLUSION`; 0 turns it off: the config's `[voice] occlusion` and `occlusion_strength`. Set at startup:
    /// a player learns it with its next `VoicePolicy`, which it gets on joining.
    pub fn set_voice_occlusion(&mut self, occlusion: u8) {
        self.voice.occlusion = occlusion.min(MAX_VOICE_OCCLUSION);
    }

    /// The game connections whose frames the relay took since the last call, at the step time.
    pub fn voice_talking(&mut self, keys: Vec<(u32, u32)>) {
        self.voice.plane.talking(self.roster.now(), keys);
        self.raise_voice_edges();
    }

    /// The game connections whose frames the relay holds for listeners, at the step time.
    pub fn voice_waiting(&mut self, keys: Vec<(u32, u32)>) {
        self.voice.plane.waiting(self.roster.now(), keys);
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

    /// The periodic pass of voice chat: the listeners of every speaker, as the players moved. Returns the packets that
    /// tell players their policy and channels.
    pub fn voice_pass(&mut self) -> Vec<Send> {
        self.voice_pass_of(Refresh::All)
    }

    /// The pass the relay asks for when it holds the frames of a speaker without listeners: picks theirs alone.
    pub fn voice_new_speakers(&mut self) -> Vec<Send> {
        self.voice_pass_of(Refresh::New)
    }

    fn voice_pass_of(&mut self, refresh: Refresh) -> Vec<Send> {
        self.voice.plane.follow(self.roster.take_joins_and_leaves());
        let roster = &self.roster;
        let out = self
            .voice
            .plane
            .pass(roster.now(), refresh, |players| roster.voice_players(players));
        self.raise_voice_edges();
        let occlusion = self.voice.occlusion;
        out.into_iter()
            .filter_map(|output| match output {
                Output::Policy { key, may_transmit } => self.roster.send_voice(key, |event_id| Outbound::VoicePolicy {
                    event_id,
                    may_transmit,
                    occlusion,
                }),
                Output::Channels { key, channels } => self.roster.send_voice(key, |event_id| Outbound::VoiceChannels {
                    event_id,
                    channels: channels.clone(),
                }),
            })
            .collect()
    }

    /// The route changes since the last call, in order, for the relay.
    pub fn take_voice_routes(&mut self) -> Vec<RouteChange> {
        self.voice.plane.take_route_changes()
    }

    /// Players in voice chat, for the performance report.
    pub fn voice_participants(&self) -> usize {
        self.voice.plane.participants()
    }
}
