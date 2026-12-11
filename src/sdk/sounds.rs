//! Audio streams placed in the world.

use crate::ids::{ActorId, ObjectId, PlayerId, SoundId, VehicleId};
use crate::protocol::{
    AUDIO_STREAM_URL_LEN, MAX_SOUND_OFFSET, audio_stream_distance_ok, audio_stream_url_str_ok, audio_stream_volume_ok,
    padded_text, pos_in_world,
};
use crate::send::Send;
use crate::sounds::{SoundEntity, SoundSpec};
use crate::world_scope::WorldScope;

use super::{ApiError, ServerApi};

/// An audio stream to place in the world, or as it is now. `pos` is the world position, or the offset from `attach`
/// when attached; an attached sound takes its entity's scope. `distance` is how far it is heard, meters; `viewer` is
/// the only player who hears it.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundParams {
    pub url: String,
    pub volume: f32,
    pub distance: f32,
    pub pos: [f32; 3],
    pub attach: Option<SoundEntity>,
    pub scope: WorldScope,
    pub viewer: Option<PlayerId>,
}

impl ServerApi<'_> {
    /// Places an audio stream and plays it for the players of its scope within its `distance`, the nearest
    /// `MAX_SHOWN_SOUNDS` for each. It is removed with its entity, its viewer, its owner's stop or `remove_sound`. A
    /// client plays it only once its player has allowed the stream's host, and reports nothing back.
    pub fn add_sound(&mut self, params: SoundParams) -> Result<(SoundId, Vec<Send>), ApiError> {
        if !audio_stream_url_str_ok(&params.url) {
            return Err(ApiError::InvalidAudioStream(
                "url (http:// or https://, a DNS name or a public IPv4 address, up to 255 bytes of visible ASCII)",
            ));
        }
        if !audio_stream_volume_ok(params.volume) {
            return Err(ApiError::InvalidAudioStream("volume (0..=1)"));
        }
        if !audio_stream_distance_ok(params.distance) {
            return Err(ApiError::InvalidAudioStream("distance (above 0, up to 500 m)"));
        }
        if !params.pos.iter().all(|v| v.is_finite()) {
            return Err(ApiError::InvalidSoundPosition);
        }
        match params.attach {
            None if !pos_in_world(params.pos) => return Err(ApiError::InvalidSoundPosition),
            Some(_) if params.pos.iter().any(|v| v.abs() > MAX_SOUND_OFFSET) => {
                return Err(ApiError::InvalidAudioStream("offset (up to 50 m on each axis)"));
            }
            _ => {}
        }
        if let Some(entity) = params.attach {
            self.sound_entity_exists(entity)?;
        }
        self.viewer_exists(params.viewer)?;
        let mut url = Box::new([0u8; AUDIO_STREAM_URL_LEN]);
        url[..params.url.len()].copy_from_slice(params.url.as_bytes());
        let spec = SoundSpec {
            url,
            volume: params.volume,
            distance: params.distance,
            pos: params.pos,
            attach: params.attach,
            scope: params.scope,
            viewer: params.viewer.map(|p| p.0),
        };
        let (id, sends) = self.roster.add_sound(spec).map_err(ApiError::TooManySounds)?;
        Ok((SoundId(id), sends))
    }

    pub fn remove_sound(&mut self, id: SoundId) -> Result<Vec<Send>, ApiError> {
        self.roster.remove_sound(id.0).ok_or(ApiError::SoundNotFound(id))
    }

    /// The sound as it is now; None once removed, also with its entity or viewer.
    pub fn sound(&self, id: SoundId) -> Option<SoundParams> {
        self.roster.sound_spec(id.0).map(|spec| SoundParams {
            url: padded_text(&spec.url[..]).unwrap_or_default().to_owned(),
            volume: spec.volume,
            distance: spec.distance,
            pos: spec.pos,
            attach: spec.attach,
            scope: spec.scope,
            viewer: spec.viewer.map(PlayerId),
        })
    }

    pub(super) fn sound_entity_exists(&self, entity: SoundEntity) -> Result<(), ApiError> {
        if self.roster.sound_entity_exists(entity) {
            return Ok(());
        }
        Err(match entity {
            SoundEntity::Player(id) => ApiError::PlayerNotFound(PlayerId(id)),
            SoundEntity::Vehicle(id) => ApiError::VehicleNotFound(VehicleId(id)),
            SoundEntity::Object(id) => ApiError::ObjectNotFound(ObjectId(id)),
            SoundEntity::Actor(id) => ApiError::ActorNotFound(ActorId(id)),
        })
    }
}
