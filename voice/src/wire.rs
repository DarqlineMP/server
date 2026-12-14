//! The voice envelopes a voice frame of the game connection carries, and the bounds of voice chat. Decoding is strict:
//! an unknown type, a wrong length or an unknown flag is not an envelope.

/// Opus sampling rate of a voice frame's timestamp, Hz.
pub const SAMPLE_RATE: u32 = 48_000;
/// Samples in one voice frame: 20 ms at `SAMPLE_RATE`.
pub const FRAME_SAMPLES: u32 = 960;
/// The longest Opus packet a voice frame carries, bytes: 128 kbit/s at 20 ms.
pub const MAX_OPUS_LEN: usize = 320;

/// The last frame of a transmission: the speaker released the key.
pub const FLAG_END: u8 = 0x01;
const KNOWN_FLAGS: u8 = FLAG_END;

/// The target of a voice frame that is no channel: the players nearby.
pub const NEARBY: u32 = 0;
/// The longest channel name, bytes of UTF-8.
pub const MAX_CHANNEL_NAME: usize = 32;
/// The bounds of how far a speaker's voice carries nearby, world units.
pub const MIN_DISTANCE: f32 = 1.0;
pub const MAX_DISTANCE: f32 = 300.0;

const CLIENT_VOICE: u8 = 0x01;
const SERVER_VOICE: u8 = 0x81;

const CLIENT_VOICE_HEADER: usize = 12;
const SERVER_VOICE_HEADER: usize = 24;

/// What the server lets a player do. Long-lived: it changes with the game mode's policy, not with every death and
/// spawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// Whether the game mode lets the player transmit.
    pub may_transmit: bool,
}

/// Whether `distance` is how far a voice may carry: finite, `MIN_DISTANCE..=MAX_DISTANCE`.
pub fn distance_ok(distance: f32) -> bool {
    (MIN_DISTANCE..=MAX_DISTANCE).contains(&distance)
}

/// How a listener plays the voices of a channel. The listener's client processes the decoded audio; the frames are the
/// same for every sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChannelSound {
    /// The voice as it was captured.
    #[default]
    Normal,
    /// A narrow band with light distortion and hiss, and a click when a transmission starts and ends.
    Radio,
    /// A narrow band without noise or clicks.
    Phone,
}

impl ChannelSound {
    pub fn to_u8(self) -> u8 {
        match self {
            ChannelSound::Normal => 0,
            ChannelSound::Radio => 1,
            ChannelSound::Phone => 2,
        }
    }

    pub fn from_u8(value: u8) -> Option<ChannelSound> {
        match value {
            0 => Some(ChannelSound::Normal),
            1 => Some(ChannelSound::Radio),
            2 => Some(ChannelSound::Phone),
            _ => None,
        }
    }
}

/// Non-empty, at most `MAX_CHANNEL_NAME` bytes, no control characters.
pub fn channel_name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_CHANNEL_NAME && !name.chars().any(char::is_control)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        if self.0.len() < N {
            return None;
        }
        let (head, rest) = self.0.split_at(N);
        self.0 = rest;
        head.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }
}

/// Whether `packet` is an Opus packet of the voice profile: one mono frame of 20 ms, at most `MAX_OPUS_LEN` bytes.
/// Only the packet's first byte is read (RFC 6716, section 3.1); the audio is not decoded.
pub fn opus_packet_ok(packet: &[u8]) -> bool {
    let Some(&toc) = packet.first() else {
        return false;
    };
    if packet.len() > MAX_OPUS_LEN {
        return false;
    }
    let (config, stereo, frames) = (toc >> 3, toc & 0x04 != 0, toc & 0x03);
    let twenty_ms = match config {
        0..=11 => config % 4 == 1,  // SILK: 10, 20, 40, 60 ms
        12..=15 => config % 2 == 1, // hybrid: 10, 20 ms
        _ => config % 4 == 3,       // CELT: 2.5, 5, 10, 20 ms
    };
    twenty_ms && !stereo && frames == 0
}

/// One voice frame as its speaker sends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientVoice<'a> {
    /// Grows by one with every frame sent, wrapping.
    pub sequence: u16,
    /// The capture time of the frame's first sample in `SAMPLE_RATE` units, wrapping.
    pub timestamp: u32,
    pub flags: u8,
    /// The channel the speaker talks into, or `NEARBY`.
    pub channel: u32,
    pub opus: &'a [u8],
}

impl<'a> ClientVoice<'a> {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(CLIENT_VOICE_HEADER + self.opus.len());
        out.push(CLIENT_VOICE);
        out.extend_from_slice(&self.sequence.to_le_bytes());
        out.extend_from_slice(&self.timestamp.to_le_bytes());
        out.push(self.flags);
        out.extend_from_slice(&self.channel.to_le_bytes());
        out.extend_from_slice(self.opus);
        out
    }

    pub fn decode(datagram: &'a [u8]) -> Option<ClientVoice<'a>> {
        let mut r = Reader(datagram);
        if r.u8()? != CLIENT_VOICE {
            return None;
        }
        let (sequence, timestamp, flags, channel) = (r.u16()?, r.u32()?, r.u8()?, r.u32()?);
        (flags & !KNOWN_FLAGS == 0 && opus_packet_ok(r.0)).then_some(ClientVoice {
            sequence,
            timestamp,
            flags,
            channel,
            opus: r.0,
        })
    }
}

/// One voice frame as the server relays it: the speaker's frame under the identity the server gives it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ServerVoice<'a> {
    pub player_id: u32,
    /// The generation of the speaker's game connection.
    pub player_token: u32,
    pub sequence: u16,
    pub timestamp: u32,
    pub flags: u8,
    /// The channel the listener hears the speaker in, or `NEARBY`.
    pub channel: u32,
    /// How far the speaker's voice carries nearby now, world units; a listener fades it to silence over it.
    pub distance: f32,
    pub opus: &'a [u8],
}

impl<'a> ServerVoice<'a> {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(SERVER_VOICE_HEADER + self.opus.len());
        out.push(SERVER_VOICE);
        out.extend_from_slice(&self.player_id.to_le_bytes());
        out.extend_from_slice(&self.player_token.to_le_bytes());
        out.extend_from_slice(&self.sequence.to_le_bytes());
        out.extend_from_slice(&self.timestamp.to_le_bytes());
        out.push(self.flags);
        out.extend_from_slice(&self.channel.to_le_bytes());
        out.extend_from_slice(&self.distance.to_le_bytes());
        out.extend_from_slice(self.opus);
        out
    }

    pub fn decode(datagram: &'a [u8]) -> Option<ServerVoice<'a>> {
        let mut r = Reader(datagram);
        if r.u8()? != SERVER_VOICE {
            return None;
        }
        let (player_id, player_token, sequence, timestamp, flags) = (r.u32()?, r.u32()?, r.u16()?, r.u32()?, r.u8()?);
        let (channel, distance) = (r.u32()?, f32::from_le_bytes(r.array()?));
        (flags & !KNOWN_FLAGS == 0 && distance_ok(distance) && opus_packet_ok(r.0)).then_some(ServerVoice {
            player_id,
            player_token,
            sequence,
            timestamp,
            flags,
            channel,
            distance,
            opus: r.0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // CELT fullband, 20 ms, mono, one frame.
    const TOC: u8 = 31 << 3;

    #[test]
    fn only_a_single_mono_frame_of_twenty_milliseconds_is_a_voice_packet() {
        assert!(opus_packet_ok(&[TOC]));
        assert!(opus_packet_ok(&[1 << 3, 0])); // SILK narrowband, 20 ms
        assert!(opus_packet_ok(&[13 << 3, 0])); // hybrid, 20 ms
        assert!(!opus_packet_ok(&[]));
        assert!(!opus_packet_ok(&[30 << 3])); // CELT, 10 ms
        assert!(!opus_packet_ok(&[2 << 3])); // SILK, 40 ms
        assert!(!opus_packet_ok(&[12 << 3])); // hybrid, 10 ms
        assert!(!opus_packet_ok(&[TOC | 0x04])); // stereo
        assert!(!opus_packet_ok(&[TOC | 0x01])); // two frames
        assert!(opus_packet_ok(&[TOC; MAX_OPUS_LEN]));
        assert!(!opus_packet_ok(&[TOC; MAX_OPUS_LEN + 1]));
    }

    #[test]
    fn voice_envelopes_round_trip_and_refuse_unknown_flags() {
        let opus = [TOC, 1, 2, 3];
        let frame = ClientVoice {
            sequence: 65535,
            timestamp: 0xdead_beef,
            flags: FLAG_END,
            channel: 0x0102_0304,
            opus: &opus,
        };
        let bytes = frame.encode();
        assert_eq!(ClientVoice::decode(&bytes), Some(frame));
        assert_eq!(ClientVoice::decode(&bytes[..CLIENT_VOICE_HEADER]), None);
        let mut unknown = bytes.clone();
        unknown[7] = 0x02;
        assert_eq!(ClientVoice::decode(&unknown), None);
        assert_eq!(ServerVoice::decode(&bytes), None);

        let relayed = ServerVoice {
            player_id: 3,
            player_token: 11,
            sequence: frame.sequence,
            timestamp: frame.timestamp,
            flags: frame.flags,
            channel: frame.channel,
            distance: 12.5,
            opus: &opus,
        };
        let bytes = relayed.encode();
        assert_eq!(ServerVoice::decode(&bytes), Some(relayed));
        assert_eq!(ServerVoice::decode(&bytes[..SERVER_VOICE_HEADER]), None);
        assert_eq!(ClientVoice::decode(&bytes), None);
        // A distance below the least, above the most, or not a number is no frame.
        for distance in [0.5, MAX_DISTANCE + 1.0, f32::NAN, f32::INFINITY] {
            let bytes = ServerVoice { distance, ..relayed }.encode();
            assert_eq!(ServerVoice::decode(&bytes), None, "{distance}");
        }
        for distance in [MIN_DISTANCE, MAX_DISTANCE] {
            let bytes = ServerVoice { distance, ..relayed }.encode();
            assert!(ServerVoice::decode(&bytes).is_some(), "{distance}");
        }
    }
}
