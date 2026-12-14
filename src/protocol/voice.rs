//! Voice packets of the reliable lane: whether the player may transmit and its channels (docs/protocol/voice.md). The
//! voice envelopes travel in voice frames of the game connection, not as packets.

use dlmp_voice::wire::{ChannelSound, NEARBY, channel_name_ok};

use super::*;

/// The most voice channels one player is a member of, and so the most one `VoiceChannels` lists.
pub const MAX_VOICE_CHANNELS: usize = 8;

/// The strongest occlusion `VoicePolicy` carries, in percent.
pub const MAX_VOICE_OCCLUSION: u8 = 100;

const PKT_VOICE_POLICY: u8 = 0xA9;

const PKT_VOICE_CHANNELS: u8 = 0xAA;

/// One channel of `VoiceChannels`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceChannel {
    /// Never `NEARBY`.
    pub id: u32,
    /// How the player plays the channel's voices.
    pub sound: ChannelSound,
    /// 1..=32 bytes of UTF-8 without control characters.
    pub name: String,
}

// At most `MAX_VOICE_CHANNELS`, ids not `NEARBY` and unique, names valid.
fn voice_channels_ok(channels: &[VoiceChannel]) -> bool {
    channels.len() <= MAX_VOICE_CHANNELS
        && channels.iter().enumerate().all(|(i, c)| {
            c.id != NEARBY && channel_name_ok(&c.name) && !channels[..i].iter().any(|other| other.id == c.id)
        })
}

impl Outbound {
    pub(super) fn encode_voice(&self) -> Option<Vec<u8>> {
        Some(match self {
            Outbound::VoicePolicy {
                event_id,
                may_transmit,
                occlusion,
            } => {
                assert!(
                    *occlusion <= MAX_VOICE_OCCLUSION,
                    "the config keeps the occlusion in range"
                );
                let mut b = Writer::new(PKT_VOICE_POLICY);
                b.put(*event_id);
                b.u8(u8::from(*may_transmit));
                b.u8(*occlusion);
                b.finish()
            }
            Outbound::VoiceChannels { event_id, channels } => {
                assert!(voice_channels_ok(channels), "the voice plane keeps channel lists valid");
                let mut b = Writer::new(PKT_VOICE_CHANNELS);
                b.put(*event_id);
                b.u8(channels.len() as u8); // <= MAX_VOICE_CHANNELS: checked above
                for channel in channels {
                    b.put(channel.id);
                    b.u8(channel.sound.to_u8());
                    b.u8(channel.name.len() as u8); // <= MAX_CHANNEL_NAME: checked above
                    b.bytes(channel.name.as_bytes());
                }
                b.finish()
            }
            _ => return None,
        })
    }

    pub(super) fn decode_voice(id: u8, payload: &[u8]) -> Option<Outbound> {
        match id {
            PKT_VOICE_POLICY => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let may_transmit = r.flag()?;
                let occlusion = r.u8()?;
                if occlusion > MAX_VOICE_OCCLUSION {
                    return None;
                }
                r.finish(Outbound::VoicePolicy {
                    event_id,
                    may_transmit,
                    occlusion,
                })
            }
            PKT_VOICE_CHANNELS => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let count = usize::from(r.u8()?);
                if count > MAX_VOICE_CHANNELS {
                    return None;
                }
                let mut channels = Vec::with_capacity(count);
                for _ in 0..count {
                    let id = r.u32()?;
                    let sound = ChannelSound::from_u8(r.u8()?)?;
                    let len = usize::from(r.u8()?);
                    let name = std::str::from_utf8(r.take(len)?).ok()?.to_owned();
                    channels.push(VoiceChannel { id, sound, name });
                }
                if !voice_channels_ok(&channels) {
                    return None;
                }
                r.finish(Outbound::VoiceChannels { event_id, channels })
            }
            _ => None,
        }
    }
}
