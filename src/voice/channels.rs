//! Voice channels: resource-owned groups whose members hear each other at any distance, in any world and interior.
//! A member is a game connection, not a player id, so a reused id inherits no membership.

use std::collections::BTreeMap;

use dlmp_voice::wire::{ChannelSound, NEARBY, channel_name_ok};

use crate::id_hash::IdMap;
use crate::world_elements::MAX_ELEMENTS;

/// The most members one channel has.
pub(crate) const MAX_CHANNEL_MEMBERS: usize = 128;
/// The most channels one player is a member of.
pub(crate) const MAX_PLAYER_CHANNELS: usize = 8;

// A game connection: its player id and generation.
type Key = (u32, u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Channel {
    pub(crate) name: String,
    /// Players near a member who talks into the channel hear that member too.
    pub(crate) nearby: bool,
    /// Dead, not yet spawned and spectating members may speak in the channel, not only living ones.
    pub(crate) anyone_speaks: bool,
    /// How members play its voices.
    pub(crate) sound: ChannelSound,
    /// In the order they joined.
    pub(crate) members: Vec<Key>,
}

/// Why a player did not join a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JoinError {
    NoChannel,
    ChannelFull,
    PlayerFull,
}

#[derive(Debug)]
pub(crate) struct Channels {
    channels: BTreeMap<u32, Channel>,
    // The channels of each member, ascending: a pass reads a speaker's channels without walking every channel.
    by_member: IdMap<Key, Vec<u32>>,
    last_id: u32,
}

impl Default for Channels {
    fn default() -> Self {
        Channels {
            channels: BTreeMap::new(),
            by_member: IdMap::default(),
            last_id: NEARBY,
        }
    }
}

impl Channels {
    /// A new channel without members; None when the name is not valid or there are too many channels.
    pub(crate) fn create(&mut self, name: &str, nearby: bool, anyone_speaks: bool, sound: ChannelSound) -> Option<u32> {
        if !channel_name_ok(name) || self.channels.len() >= MAX_ELEMENTS {
            return None;
        }
        // Ids are not reused while the server runs, short of wrapping the counter.
        loop {
            self.last_id = self.last_id.wrapping_add(1);
            if self.last_id != NEARBY && !self.channels.contains_key(&self.last_id) {
                break;
            }
        }
        self.channels.insert(
            self.last_id,
            Channel {
                name: name.to_owned(),
                nearby,
                anyone_speaks,
                sound,
                members: Vec::new(),
            },
        );
        Some(self.last_id)
    }

    /// The channel with its members, if it was there.
    pub(crate) fn remove(&mut self, id: u32) -> Option<Channel> {
        let channel = self.channels.remove(&id)?;
        for member in &channel.members {
            self.unlist(*member, id);
        }
        Some(channel)
    }

    pub(crate) fn get(&self, id: u32) -> Option<&Channel> {
        self.channels.get(&id)
    }

    /// Ok(true) when `key` joined, Ok(false) when it was a member already.
    pub(crate) fn join(&mut self, id: u32, key: Key) -> Result<bool, JoinError> {
        let held = self.by_member.get(&key).map_or(0, Vec::len);
        let channel = self.channels.get_mut(&id).ok_or(JoinError::NoChannel)?;
        if channel.members.contains(&key) {
            return Ok(false);
        }
        if channel.members.len() >= MAX_CHANNEL_MEMBERS {
            return Err(JoinError::ChannelFull);
        }
        if held >= MAX_PLAYER_CHANNELS {
            return Err(JoinError::PlayerFull);
        }
        channel.members.push(key);
        let ids = self.by_member.entry(key).or_default();
        let at = ids.partition_point(|&held| held < id);
        ids.insert(at, id);
        Ok(true)
    }

    /// Some(true) when `key` left, Some(false) when it was no member; None without such a channel.
    pub(crate) fn leave(&mut self, id: u32, key: Key) -> Option<bool> {
        let channel = self.channels.get_mut(&id)?;
        let before = channel.members.len();
        channel.members.retain(|&member| member != key);
        let left = channel.members.len() != before;
        if left {
            self.unlist(key, id);
        }
        Some(left)
    }

    /// The channels `key` is a member of, in id order.
    pub(crate) fn of(&self, key: Key) -> impl Iterator<Item = (u32, &Channel)> {
        let ids = self.by_member.get(&key).map_or(&[][..], Vec::as_slice);
        ids.iter().map(|id| (*id, &self.channels[id]))
    }

    /// Takes `key` out of every channel: its game connection ended.
    pub(crate) fn forget(&mut self, key: Key) {
        for id in self.by_member.remove(&key).unwrap_or_default() {
            if let Some(channel) = self.channels.get_mut(&id) {
                channel.members.retain(|&member| member != key);
            }
        }
    }

    // Strikes `id` from the channels of `key`.
    fn unlist(&mut self, key: Key, id: u32) {
        if let Some(ids) = self.by_member.get_mut(&key) {
            ids.retain(|&held| held != id);
            if ids.is_empty() {
                self.by_member.remove(&key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_takes_members_up_to_its_limits() {
        let mut channels = Channels::default();
        assert_eq!(channels.create("", false, false, ChannelSound::Normal), None);
        assert_eq!(channels.create("a\tb", false, false, ChannelSound::Normal), None);
        let team = channels
            .create("Team", false, false, ChannelSound::Normal)
            .expect("valid");
        assert_ne!(team, NEARBY);

        assert_eq!(channels.join(team, (1, 10)), Ok(true));
        assert_eq!(channels.join(team, (1, 10)), Ok(false));
        assert_eq!(channels.join(team + 100, (1, 10)), Err(JoinError::NoChannel));
        for i in 1..MAX_CHANNEL_MEMBERS as u32 {
            assert_eq!(channels.join(team, (100 + i, 0)), Ok(true));
        }
        assert_eq!(channels.join(team, (2, 20)), Err(JoinError::ChannelFull));

        let more: Vec<u32> = (0..MAX_PLAYER_CHANNELS)
            .map(|_| {
                channels
                    .create("Radio", true, true, ChannelSound::Radio)
                    .expect("valid")
            })
            .collect();
        for &id in &more[..MAX_PLAYER_CHANNELS - 1] {
            assert_eq!(channels.join(id, (1, 10)), Ok(true));
        }
        assert_eq!(
            channels.join(more[MAX_PLAYER_CHANNELS - 1], (1, 10)),
            Err(JoinError::PlayerFull)
        );
        // The same id under another generation is another player.
        assert_eq!(channels.join(more[MAX_PLAYER_CHANNELS - 1], (1, 11)), Ok(true));
        assert_eq!(channels.of((1, 10)).count(), MAX_PLAYER_CHANNELS);

        assert_eq!(channels.leave(team, (1, 10)), Some(true));
        assert_eq!(channels.leave(team, (1, 10)), Some(false));
        assert_eq!(channels.join(more[MAX_PLAYER_CHANNELS - 1], (1, 10)), Ok(true));
        let ids: Vec<u32> = channels.of((1, 10)).map(|(id, _)| id).collect();
        assert!(ids.is_sorted() && ids.len() == MAX_PLAYER_CHANNELS, "{ids:?}");
        channels.forget((1, 10));
        channels.forget((1, 11));
        assert_eq!(channels.of((1, 10)).count(), 0);
        assert_eq!(channels.of((1, 11)).count(), 0);
        assert!(
            more.iter()
                .all(|&id| !channels.get(id).expect("there").members.contains(&(1, 10)))
        );

        let removed = channels.remove(team).expect("there");
        assert_eq!(removed.members.len(), MAX_CHANNEL_MEMBERS - 1);
        assert_eq!(channels.of((101, 0)).count(), 0, "a removed channel is nobody's");
        assert_eq!(channels.leave(team, (2, 20)), None);
        assert!(channels.get(team).is_none());
        // A new channel does not take the id of a removed one.
        assert!(
            channels
                .create("Team", false, false, ChannelSound::Normal)
                .expect("valid")
                > team
        );
    }
}
