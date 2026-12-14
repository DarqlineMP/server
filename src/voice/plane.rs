//! The decision layer of voice chat: who may transmit and who hears whom. No socket I/O and no clock: the session tells
//! it who joined and left and hands it the step time, and it returns what to tell the players and the changes to the
//! routes the relay follows. It walks the players only to pick the listeners of those speaking (ADR 0051).

use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use super::channels::{Channel, Channels, JoinError};
use crate::grid::Grid;
use crate::id_hash::{IdMap, IdSet};
use crate::protocol::{BINDING_LEN, VoiceChannel};
use crate::world_scope::WorldScope;
use dlmp_voice::wire::ChannelSound;

/// How far a voice carries unless the config says otherwise, world units.
pub const DEFAULT_DISTANCE: f32 = 40.0;
/// A listener who hears a speaker keeps hearing it up to this multiple of the distance, so one standing on the edge
/// does not flicker in and out.
const LEAVE_FACTOR: f32 = 1.1;
/// How long after the last frame the relay took or held a player still counts as speaking and its route keeps its
/// listeners: three passes, so a pause between words or a lost frame does not end it.
const SPEAKING_HOLD: Duration = Duration::from_millis(300);
/// The cells listeners are found in: a look as far as the default distance and its edge walks at most nine.
const LISTENER_CELL: f32 = 50.0;
/// How long a pass of new speakers picks listeners from the players' places another pass took: the period of the
/// periodic pass, whose routes are as old. So the passes a client can make the relay ask for add at most one walk over
/// the players per period to those of the periodic pass.
const PLACES_AGE: Duration = Duration::from_millis(100);

/// The resource that last set a player's voice distance; only its stop puts the default back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DistanceOwner(pub u32);

/// A game connection as the relay names it: its address and the binding of its handshake. A later connection from the
/// same address has another binding, so a route made for the old one never reaches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Peer {
    pub addr: SocketAddr,
    pub binding: [u8; BINDING_LEN],
}

/// A joined game connection as a pass that picks listeners reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VoicePlayer {
    pub(crate) id: u32,
    pub(crate) token: u32,
    pub(crate) peer: Peer,
    pub(crate) scope: WorldScope,
    pub(crate) pos: [f32; 3],
    /// Alive in the world, on foot or in a vehicle.
    pub(crate) talks: bool,
    /// Has a body in the world, alive or dead.
    pub(crate) hears: bool,
}

/// A game connection that joined, past PreAuth, or left, in the order the roster saw them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Membership {
    Joined { key: Key, peer: Peer },
    Left(Key),
}

/// What a player is told, on the reliable lane.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// Whether the game mode lets the player of `key` transmit: when it joins voice and on every change.
    Policy { key: (u32, u32), may_transmit: bool },
    /// The channels the player of `key` is a member of now, in id order.
    Channels {
        key: (u32, u32),
        channels: Vec<VoiceChannel>,
    },
}

/// The route of one connection that may transmit, by its address in the relay's table. A connection without one may
/// not transmit.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    /// The binding of the speaker's connection: a frame from another connection at the address takes no route.
    pub binding: [u8; BINDING_LEN],
    /// The speaker's identity the relay writes into every frame it forwards.
    pub player_id: u32,
    pub player_token: u32,
    /// Whom its frames reach while it speaks. None until a pass picked them, and again once it stopped speaking: the
    /// relay holds its frames meanwhile and asks the loop for a pass.
    pub targets: Option<Targets>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Targets {
    /// How far the speaker carries nearby: the relay writes it into every frame, the listener fades the voice over it.
    pub distance: f32,
    /// The listeners in range, or None while the speaker may not talk to the players nearby.
    pub nearby: Option<Vec<Peer>>,
    /// Every channel the speaker is a member of, with whom it reaches there, or None while it may not speak in it.
    pub channels: Vec<(u32, Option<ChannelRoute>)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelRoute {
    /// The other members: they hear the speaker in the channel.
    pub members: Vec<Peer>,
    /// Listeners in range who are no members, for a channel heard nearby: they hear the speaker as a voice nearby.
    pub nearby: Vec<Peer>,
}

/// One change to the routes the relay follows. Changes apply in the order the plane made them.
#[derive(Debug, Clone, PartialEq)]
pub enum RouteChange {
    /// The connection at the address may transmit by this route, which replaces any route at the address.
    Set(SocketAddr, Route),
    /// The connection may transmit no more. A route of another connection at its address stays.
    Remove(Peer),
}

/// The speakers a pass picks the listeners of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refresh {
    /// Every speaker: the periodic pass, which follows the players' movement.
    All,
    /// Only the speakers the relay asked for since the last pass, whose frames it holds until then.
    New,
}

// A game connection: its player id and generation.
type Key = (u32, u32);

// What a player was last told.
#[derive(Debug, Clone, PartialEq)]
struct Told {
    may_transmit: bool,
    channels: Vec<VoiceChannel>,
}

// A joined game connection.
struct Member {
    peer: Peer,
    // What its player was last told; None until the first pass after it joined.
    told: Option<Told>,
}

/// The voice state of the session: who joined voice, who may transmit, who speaks and who heard whom.
pub struct Plane {
    enabled: bool,
    // Game connections the game mode does not let transmit.
    silenced: IdSet<Key>,
    // How far the voice of a game connection carries, where a resource set it, and that resource.
    distances: IdMap<Key, (f32, DistanceOwner)>,
    members: IdMap<Key, Member>,
    // Members whose policy or channels may have changed since the last pass.
    dirty: IdSet<Key>,
    // Game connections that are speaking, with the time the relay last took a frame of theirs.
    speaking: IdMap<Key, Instant>,
    // Game connections whose frames the relay took or holds, with the time of the last: their routes carry listeners.
    active: IdMap<Key, Instant>,
    // Game connections the relay asked listeners for since the last pass.
    asked: Vec<Key>,
    // Game connections that started (true) or stopped speaking since the session last took them.
    edges: Vec<(Key, bool)>,
    channels: Channels,
    // The speakers whose routes carry listeners, each with the ids of the listeners in range at its last pass, for the
    // wider leave distance.
    routed: IdMap<Key, IdSet<u32>>,
    // Speakers in `routed` whose routes a change of channels made stale since the last pass: any pass routes them again,
    // so a player learns a change of its channels no earlier than the routes follow it.
    stale: IdSet<Key>,
    // What the relay has not been given yet, in order.
    changes: Vec<RouteChange>,
    // How far a voice carries when no resource set the speaker's own; None is DEFAULT_DISTANCE.
    default_distance: Option<f32>,
    // The players' places the last pass took, when it took them, and the grid of those who hear.
    players: Vec<VoicePlayer>,
    placed: IdMap<Key, usize>,
    placed_at: Option<Instant>,
    hearers: Grid,
}

impl Default for Plane {
    fn default() -> Self {
        Self {
            enabled: false,
            silenced: IdSet::default(),
            distances: IdMap::default(),
            members: IdMap::default(),
            dirty: IdSet::default(),
            speaking: IdMap::default(),
            active: IdMap::default(),
            asked: Vec::new(),
            edges: Vec::new(),
            channels: Channels::default(),
            routed: IdMap::default(),
            stale: IdSet::default(),
            changes: Vec::new(),
            default_distance: None,
            players: Vec::new(),
            placed: IdMap::default(),
            placed_at: None,
            hearers: Grid::new(LISTENER_CELL),
        }
    }
}

impl Plane {
    /// How far a voice carries when no resource set the speaker's own, world units. Kept while voice is off too: Lua
    /// reads it either way.
    pub fn set_default_distance(&mut self, distance: f32) {
        self.default_distance = Some(distance);
    }

    /// Turns voice chat on or off for the server: every joined connection that may transmit gets a route or loses it.
    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled == self.enabled {
            return;
        }
        let keys: Vec<Key> = self.members.keys().copied().collect();
        if !enabled {
            for &key in &keys {
                self.deny(key);
            }
        }
        self.enabled = enabled;
        self.placed_at = None;
        self.speaking.clear();
        self.active.clear();
        self.routed.clear();
        self.stale.clear();
        self.dirty.clear();
        for key in keys {
            if enabled {
                self.dirty.insert(key);
                self.admit(key);
            } else if let Some(member) = self.members.get_mut(&key) {
                member.told = None;
            }
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Follows the game connections that joined and left. A connection that leaves gets no speaking edge: its
    /// disconnect says it.
    pub(crate) fn follow(&mut self, changes: impl IntoIterator<Item = Membership>) {
        for change in changes {
            match change {
                Membership::Joined { key, peer } => {
                    self.members.insert(key, Member { peer, told: None });
                    if self.enabled {
                        self.dirty.insert(key);
                    }
                    self.admit(key);
                }
                Membership::Left(key) => self.leave(key),
            }
        }
    }

    fn leave(&mut self, key: Key) {
        self.deny(key);
        self.members.remove(&key);
        self.silenced.remove(&key);
        self.distances.remove(&key);
        self.dirty.remove(&key);
        self.speaking.remove(&key);
        self.active.remove(&key);
        self.stale.remove(&key);
        self.channels.forget(key);
        // A reused id starts outside every speaker's range.
        for heard in self.routed.values_mut() {
            heard.remove(&key.0);
        }
    }

    // Whether the relay has a route for `key`: it joined, voice is on and the game mode lets it transmit.
    fn admitted(&self, key: Key) -> bool {
        self.enabled && self.members.contains_key(&key) && !self.silenced.contains(&key)
    }

    // Gives the relay a route for `key` that carries no listeners yet, if it may transmit.
    fn admit(&mut self, key: Key) {
        if !self.admitted(key) {
            return;
        }
        let peer = self.members[&key].peer;
        self.changes.push(bare(key, peer));
    }

    // Takes the route of `key` away from the relay, if it had one.
    fn deny(&mut self, key: Key) {
        if self.admitted(key) {
            self.changes.push(RouteChange::Remove(self.members[&key].peer));
        }
        self.routed.remove(&key);
    }

    /// How far the voice of the game connection `key` carries: what a resource set, or the server's default.
    pub(crate) fn distance(&self, key: Key) -> f32 {
        match self.distances.get(&key) {
            Some(&(distance, _)) => distance,
            None => self.default_distance.unwrap_or(DEFAULT_DISTANCE),
        }
    }

    /// Sets how far the voice of `key` carries in the name of `owner`; None puts the default back. The caller checked
    /// the distance (`dlmp_voice::wire::distance_ok`).
    pub(crate) fn set_distance(&mut self, key: Key, distance: Option<f32>, owner: DistanceOwner) {
        match distance {
            Some(distance) => {
                self.distances.insert(key, (distance, owner));
            }
            None => {
                self.distances.remove(&key);
            }
        }
    }

    /// Puts the default back for every voice whose distance `owner` set last.
    pub(crate) fn reset_distances_of(&mut self, owner: DistanceOwner) {
        self.distances.retain(|_, (_, by)| *by != owner);
    }

    /// The game connections whose frames the relay took since the last call, at `now`.
    pub(crate) fn talking(&mut self, now: Instant, keys: impl IntoIterator<Item = Key>) {
        for key in keys {
            // A frame relayed before the routes caught up with a mute or a departure starts no speech.
            if !self.admitted(key) {
                continue;
            }
            self.active.insert(key, now);
            if self.speaking.insert(key, now).is_none() {
                self.edges.push((key, true));
            }
        }
    }

    /// The game connections whose frames the relay holds for listeners, at `now`: a pass picks them. A held frame is not
    /// speech yet: the relay may still find it is one the speaker may not send.
    pub(crate) fn waiting(&mut self, now: Instant, keys: impl IntoIterator<Item = Key>) {
        for key in keys {
            if self.admitted(key) {
                self.active.insert(key, now);
                self.asked.push(key);
            }
        }
    }

    /// Whether the relay is taking frames of the game connection `key`.
    pub(crate) fn speaking(&self, key: Key) -> bool {
        self.speaking.contains_key(&key)
    }

    /// The game connections that started (true) or stopped speaking since the last call, in order.
    pub(crate) fn take_edges(&mut self) -> Vec<(Key, bool)> {
        std::mem::take(&mut self.edges)
    }

    /// Lets the game connection `key` transmit or not; the next pass tells its player.
    pub(crate) fn set_may_transmit(&mut self, key: Key, may: bool) {
        if may == self.may_transmit(key) {
            return;
        }
        if self.members.contains_key(&key) && self.enabled {
            self.dirty.insert(key);
        }
        if may {
            self.silenced.remove(&key);
            self.admit(key);
        } else {
            self.deny(key);
            self.silenced.insert(key);
        }
    }

    pub(crate) fn may_transmit(&self, key: Key) -> bool {
        !self.silenced.contains(&key)
    }

    /// A new channel without members; None when the name is not valid or there are too many channels.
    pub(crate) fn create_channel(
        &mut self,
        name: &str,
        nearby: bool,
        anyone_speaks: bool,
        sound: ChannelSound,
    ) -> Option<u32> {
        self.channels.create(name, nearby, anyone_speaks, sound)
    }

    /// The channel with its members, if it was there; the next pass tells them.
    pub(crate) fn remove_channel(&mut self, id: u32) -> Option<Channel> {
        let channel = self.channels.remove(id)?;
        for &member in &channel.members {
            self.touch(member);
        }
        Some(channel)
    }

    pub(crate) fn channel(&self, id: u32) -> Option<&Channel> {
        self.channels.get(id)
    }

    /// Ok(true) when `key` joined the channel, Ok(false) when it was a member already; the next pass tells it.
    pub(crate) fn join_channel(&mut self, id: u32, key: Key) -> Result<bool, JoinError> {
        let joined = self.channels.join(id, key)?;
        if joined {
            self.touch(key);
            self.restale_members(id);
        }
        Ok(joined)
    }

    /// Some(true) when `key` left the channel, Some(false) when it was no member; None without such a channel.
    pub(crate) fn leave_channel(&mut self, id: u32, key: Key) -> Option<bool> {
        let left = self.channels.leave(id, key)?;
        if left {
            self.touch(key);
            self.restale_members(id);
        }
        Some(left)
    }

    // The channels of `key` changed: the next pass tells it and, while it speaks, routes it again.
    fn touch(&mut self, key: Key) {
        if self.enabled && self.members.contains_key(&key) {
            self.dirty.insert(key);
        }
        if self.routed.contains_key(&key) {
            self.stale.insert(key);
        }
    }

    // The members of channel `id` changed: the routes of those who speak name them.
    fn restale_members(&mut self, id: u32) {
        if let Some(channel) = self.channels.get(id) {
            let routed = &self.routed;
            self.stale.extend(
                channel
                    .members
                    .iter()
                    .copied()
                    .filter(|member| routed.contains_key(member)),
            );
        }
    }

    /// One pass: what the players whose policy or channels changed must be told, and the listeners of the speakers
    /// `refresh` names and of those whose channels changed, among the joined players `world` puts into the buffer it is
    /// given. `world` runs only when a speaker needs listeners: a pass without one walks no player. Only the periodic
    /// pass ends the speech of the speakers whose frames stopped, so a pass of new speakers costs in proportion to them
    /// and to the changes of channels. The route changes wait in `take_route_changes`.
    pub(crate) fn pass(
        &mut self,
        now: Instant,
        refresh: Refresh,
        world: impl FnOnce(&mut Vec<VoicePlayer>),
    ) -> Vec<Output> {
        let mut out = Vec::new();
        if !self.enabled {
            return out;
        }
        if refresh == Refresh::All {
            self.expire(now);
        }
        self.tell(&mut out);
        self.route(now, refresh, world);
        out
    }

    // A speaker whose frames stopped coming has stopped speaking, and its route carries no listeners until it speaks
    // again.
    fn expire(&mut self, now: Instant) {
        let fresh = |last: &mut Instant| now.saturating_duration_since(*last) < SPEAKING_HOLD;
        let edges = &mut self.edges;
        self.speaking.retain(|&key, last| {
            let keeps = fresh(last);
            if !keeps {
                edges.push((key, false));
            }
            keeps
        });
        let mut idle = Vec::new();
        self.active.retain(|&key, last| {
            let keeps = fresh(last);
            if !keeps {
                idle.push(key);
            }
            keeps
        });
        for key in idle {
            if self.routed.remove(&key).is_some() && self.admitted(key) {
                let peer = self.members[&key].peer;
                self.changes.push(bare(key, peer));
            }
        }
    }

    // Each player learns its policy when it joins voice and its channels once they changed; the relay checks both
    // itself.
    fn tell(&mut self, out: &mut Vec<Output>) {
        for key in self.dirty.drain() {
            let Some(member) = self.members.get_mut(&key) else {
                continue;
            };
            let may_transmit = !self.silenced.contains(&key);
            let channels: Vec<VoiceChannel> = self
                .channels
                .of(key)
                .map(|(id, c)| VoiceChannel {
                    id,
                    sound: c.sound,
                    name: c.name.clone(),
                })
                .collect();
            let told = member.told.get_or_insert_with(|| {
                out.push(Output::Policy { key, may_transmit });
                Told {
                    may_transmit,
                    channels: Vec::new(),
                }
            });
            if told.may_transmit != may_transmit {
                told.may_transmit = may_transmit;
                out.push(Output::Policy { key, may_transmit });
            }
            if told.channels != channels {
                told.channels.clone_from(&channels);
                out.push(Output::Channels { key, channels });
            }
        }
    }

    // Picks the listeners of the speakers `refresh` names and of those whose routes are stale: those in range among the
    // players who hear, and the members of the speaker's channels.
    fn route(&mut self, now: Instant, refresh: Refresh, world: impl FnOnce(&mut Vec<VoicePlayer>)) {
        let mut asked = std::mem::take(&mut self.asked);
        let mut stale = std::mem::take(&mut self.stale);
        let speakers: Vec<Key> = match refresh {
            Refresh::All => self.active.keys().copied().filter(|key| self.admitted(*key)).collect(),
            Refresh::New => {
                asked.sort_unstable();
                asked.dedup();
                let new = asked.iter().copied().filter(|key| {
                    self.admitted(*key) && self.active.contains_key(key) && !self.routed.contains_key(key)
                });
                let stale = stale
                    .iter()
                    .copied()
                    .filter(|key| self.admitted(*key) && self.routed.contains_key(key));
                new.chain(stale).collect()
            }
        };
        asked.clear();
        self.asked = asked;
        stale.clear();
        self.stale = stale;
        if speakers.is_empty() {
            return;
        }
        let recent = self
            .placed_at
            .is_some_and(|at| now.saturating_duration_since(at) < PLACES_AGE);
        if refresh == Refresh::All || !recent {
            self.place(now, world);
        }
        let players = std::mem::take(&mut self.players);
        let mut candidates = Vec::new();
        for key in speakers {
            // One that joined after the places were taken waits for the next periodic pass.
            let Some(&at) = self.placed.get(&key) else {
                continue;
            };
            let speaker = players[at];
            let distance = self.distance(key);
            let before = self.routed.remove(&key).unwrap_or_default();
            let mut heard = IdSet::default();
            let nearby = speaker.talks.then(|| {
                let enter2 = distance * distance;
                let leave2 = (distance * LEAVE_FACTOR) * (distance * LEAVE_FACTOR);
                candidates.clear();
                self.hearers
                    .near(speaker.scope, speaker.pos, distance * LEAVE_FACTOR, &mut candidates);
                let mut listeners = Vec::new();
                for &i in &candidates {
                    let listener = &players[i as usize];
                    if listener.id == speaker.id {
                        continue;
                    }
                    let limit2 = if before.contains(&listener.id) { leave2 } else { enter2 };
                    let dist2: f32 = (0..3).map(|i| (speaker.pos[i] - listener.pos[i]).powi(2)).sum();
                    if dist2 <= limit2 {
                        listeners.push(listener.peer);
                        heard.insert(listener.id);
                    }
                }
                listeners
            });
            let channels = self
                .channels
                .of(key)
                .map(|(id, channel)| {
                    let may_speak = speaker.talks || channel.anyone_speaks;
                    let route = may_speak.then(|| {
                        let members: Vec<Peer> = channel
                            .members
                            .iter()
                            .filter(|&&member| member != key)
                            .filter_map(|member| self.members.get(member).map(|m| m.peer))
                            .collect();
                        let nearby = match (&nearby, channel.nearby) {
                            (Some(in_range), true) => {
                                let heard: HashSet<&Peer> = members.iter().collect();
                                in_range.iter().filter(|p| !heard.contains(p)).copied().collect()
                            }
                            _ => Vec::new(),
                        };
                        ChannelRoute { members, nearby }
                    });
                    (id, route)
                })
                .collect();
            self.routed.insert(key, heard);
            let peer = self.members[&key].peer;
            self.changes.push(RouteChange::Set(
                peer.addr,
                Route {
                    binding: peer.binding,
                    player_id: key.0,
                    player_token: key.1,
                    targets: Some(Targets {
                        distance,
                        nearby,
                        channels,
                    }),
                },
            ));
        }
        self.players = players;
    }

    // Takes the places of the joined players `world` gives: a grid of those who hear, and where each is in the buffer.
    fn place(&mut self, now: Instant, world: impl FnOnce(&mut Vec<VoicePlayer>)) {
        self.players.clear();
        world(&mut self.players);
        self.hearers.clear();
        self.placed.clear();
        for (i, player) in self.players.iter().enumerate() {
            if player.hears {
                self.hearers.insert(player.scope, player.pos, i as u32);
            }
            self.placed.insert((player.id, player.token), i);
        }
        self.placed_at = Some(now);
    }

    /// The route changes since the last call, in order, for the relay.
    pub(crate) fn take_route_changes(&mut self) -> Vec<RouteChange> {
        std::mem::take(&mut self.changes)
    }

    /// Players in voice chat, for the performance report.
    pub fn participants(&self) -> usize {
        if self.enabled { self.members.len() } else { 0 }
    }
}

// The route of `key` at `peer` without listeners.
fn bare(key: Key, peer: Peer) -> RouteChange {
    RouteChange::Set(
        peer.addr,
        Route {
            binding: peer.binding,
            player_id: key.0,
            player_token: key.1,
            targets: None,
        },
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    // Player `id` joined from 10.0.0.<id>, with a binding of its own.
    fn peer(id: u32) -> Peer {
        Peer {
            addr: SocketAddr::from(([10, 0, 0, id as u8], 7000)),
            binding: [id as u8; BINDING_LEN],
        }
    }

    fn player(id: u32, x: f32) -> VoicePlayer {
        VoicePlayer {
            id,
            token: id + 100,
            peer: peer(id),
            scope: WorldScope::default(),
            pos: [x, 0.0, 0.0],
            talks: true,
            hears: true,
        }
    }

    fn key(p: &VoicePlayer) -> Key {
        (p.id, p.token)
    }

    // A plane with voice on and the relay's table its route changes build.
    #[derive(Default)]
    struct Fixture {
        plane: Plane,
        relay: HashMap<SocketAddr, Route>,
    }

    impl Fixture {
        fn new() -> Self {
            let mut f = Fixture::default();
            f.plane.set_enabled(true);
            f
        }

        // Joins the players the plane does not have and lets those it has that are not in `players` leave, as the
        // roster's joins and leaves would.
        fn follow(&mut self, players: &[VoicePlayer]) {
            let mut changes: Vec<Membership> = self
                .plane
                .members
                .keys()
                .filter(|k| !players.iter().any(|p| key(p) == **k))
                .map(|&k| Membership::Left(k))
                .collect();
            changes.extend(
                players
                    .iter()
                    .filter(|p| !self.plane.members.contains_key(&key(p)))
                    .map(|p| Membership::Joined {
                        key: key(p),
                        peer: p.peer,
                    }),
            );
            self.plane.follow(changes);
        }

        // A pass after `talking` sent frames, with `players` joined; the relay takes the changes.
        fn pass_with(
            &mut self,
            now: Instant,
            players: &[VoicePlayer],
            talking: &[VoicePlayer],
            refresh: Refresh,
        ) -> Vec<Output> {
            self.follow(players);
            self.plane.talking(now, talking.iter().map(key));
            let out = self.plane.pass(now, refresh, |out| out.extend_from_slice(players));
            self.take();
            out
        }

        // A periodic pass in which every player of `players` speaks.
        fn pass(&mut self, now: Instant, players: &[VoicePlayer]) -> Vec<Output> {
            self.pass_with(now, players, players, Refresh::All)
        }

        fn take(&mut self) {
            for change in self.plane.take_route_changes() {
                match change {
                    RouteChange::Set(addr, route) => {
                        self.relay.insert(addr, route);
                    }
                    RouteChange::Remove(peer) => {
                        if self.relay.get(&peer.addr).is_some_and(|r| r.binding == peer.binding) {
                            self.relay.remove(&peer.addr);
                        }
                    }
                }
            }
        }

        fn targets(&self, speaker: u32) -> Option<&Targets> {
            self.relay.get(&peer(speaker).addr)?.targets.as_ref()
        }

        // Who hears `speaker` nearby; None while it may not talk nearby or has no listeners.
        fn listeners(&self, speaker: u32) -> Option<Vec<u32>> {
            self.targets(speaker).and_then(|t| t.nearby.as_deref()).map(sorted)
        }

        // Who hears `speaker` in `channel` and who nearby; None while it may not speak there, and no entry for a
        // channel it is not in.
        fn in_channel(&self, speaker: u32, channel: u32) -> Option<Option<(Vec<u32>, Vec<u32>)>> {
            let (_, target) = self.targets(speaker)?.channels.iter().find(|(id, _)| *id == channel)?;
            Some(target.as_ref().map(|t| (sorted(&t.members), sorted(&t.nearby))))
        }
    }

    fn sorted(peers: &[Peer]) -> Vec<u32> {
        let mut ids: Vec<u32> = peers.iter().map(|p| u32::from(p.binding[0])).collect();
        ids.sort_unstable();
        ids
    }

    // The channel lists of `out`, by player id.
    fn told_channels(out: &[Output], id: u32) -> Option<Vec<(u32, String)>> {
        out.iter().find_map(|o| match o {
            Output::Channels { key, channels } if key.0 == id => {
                Some(channels.iter().map(|c| (c.id, c.name.clone())).collect())
            }
            _ => None,
        })
    }

    #[test]
    fn every_joined_player_is_told_its_policy_once_and_then_each_change() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut f = Fixture::new();
        // A player the game mode muted before its first pass is told so at once.
        f.plane.set_may_transmit((2, 102), false);
        let out = f.pass_with(now, &players, &[], Refresh::All);
        assert_eq!(out.len(), 2);
        assert!(out.contains(&Output::Policy {
            key: (1, 101),
            may_transmit: true
        }));
        assert!(out.contains(&Output::Policy {
            key: (2, 102),
            may_transmit: false
        }));
        assert!(f.pass_with(now, &players, &[], Refresh::All).is_empty());
        f.plane.set_may_transmit((2, 102), true);
        assert_eq!(
            f.pass_with(now, &players, &[], Refresh::All),
            [Output::Policy {
                key: (2, 102),
                may_transmit: true
            }]
        );
        assert_eq!(f.plane.participants(), 2);
    }

    #[test]
    fn a_pass_without_speakers_walks_no_player_and_routes_carry_listeners_only_for_speakers() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0), player(3, 2.0)];
        let mut f = Fixture::new();
        f.follow(&players);
        f.plane.pass(now, Refresh::All, |_| panic!("nobody speaks"));
        f.take();
        // Everyone who may transmit has a route, so its first frame is taken, and none carries listeners yet.
        assert_eq!(f.relay.len(), 3);
        assert!(f.relay.values().all(|r| r.targets.is_none()));

        f.plane.talking(now, [(1, 101)]);
        let mut walks = 0;
        f.plane.pass(now, Refresh::All, |out| {
            walks += 1;
            out.extend_from_slice(&players);
        });
        f.take();
        assert_eq!(walks, 1);
        assert_eq!(f.listeners(1), Some(vec![2, 3]));
        assert!(f.targets(2).is_none() && f.targets(3).is_none());
        assert_eq!(f.relay[&peer(2).addr].player_id, 2);

        // Once its frames stop, its route carries no listeners again and the passes walk nobody.
        f.plane
            .pass(now + SPEAKING_HOLD, Refresh::All, |_| panic!("nobody speaks"));
        f.take();
        assert!(f.targets(1).is_none());
        assert!(f.relay.contains_key(&peer(1).addr), "it may still transmit");
    }

    #[test]
    fn a_pass_of_new_speakers_picks_only_the_listeners_of_those_the_relay_asked_for() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut f = Fixture::new();
        f.pass_with(now, &players, &players[..1], Refresh::All);
        assert_eq!(f.listeners(1), Some(vec![2]));
        // Nobody asked, or only for a speaker with listeners: nothing to walk.
        f.plane.talking(now, [(2, 102)]);
        f.plane.pass(now, Refresh::New, |_| panic!("nobody asked"));
        f.plane.waiting(now, [(1, 101)]);
        f.plane.pass(now, Refresh::New, |_| panic!("it has listeners"));
        assert!(f.plane.take_route_changes().is_empty());
        f.plane.take_edges();

        // A speaker asked for within the period of the periodic pass takes the places that pass took.
        f.plane.waiting(now, [(2, 102), (2, 102)]);
        f.plane
            .pass(now + PLACES_AGE / 2, Refresh::New, |_| panic!("the places are recent"));
        let changes = f.plane.take_route_changes();
        assert!(
            matches!(&changes[..], [RouteChange::Set(addr, route)] if *addr == peer(2).addr && route.targets.is_some()),
            "{changes:?}"
        );
        // A pass of new speakers ends no speech: only the periodic pass does.
        f.plane
            .pass(now + SPEAKING_HOLD, Refresh::New, |_| panic!("nobody asked"));
        assert!(f.plane.take_edges().is_empty() && f.plane.take_route_changes().is_empty());

        // Once both stopped and the places are older than that period, it takes them anew, once for any number of
        // speakers asked for.
        let later = now + SPEAKING_HOLD;
        f.pass_with(later, &players, &[], Refresh::All);
        assert!(f.targets(1).is_none() && f.targets(2).is_none());
        f.plane.waiting(later, [(1, 101), (2, 102)]);
        let mut walks = 0;
        f.plane.pass(later, Refresh::New, |out| {
            walks += 1;
            out.extend_from_slice(&players);
        });
        f.take();
        assert_eq!(walks, 1);
        assert_eq!((f.listeners(1), f.listeners(2)), (Some(vec![2]), Some(vec![1])));
    }

    #[test]
    fn a_speaker_the_relay_holds_frames_of_gets_listeners_without_speaking() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 1.0)];
        // Player 1 is dead: it may not talk nearby, and a frame held for it is no speech.
        players[0].talks = false;
        let mut f = Fixture::new();
        f.pass_with(now, &players, &[], Refresh::All);
        f.plane.waiting(now, [(1, 101), (9, 109)]);
        f.plane.pass(now, Refresh::New, |out| out.extend_from_slice(&players));
        f.take();
        assert!(f.targets(1).is_some_and(|t| t.nearby.is_none()));
        assert!(f.plane.take_edges().is_empty() && !f.plane.speaking((1, 101)));
        // With no frame taken or held since, its listeners go after the hold.
        f.plane
            .pass(now + SPEAKING_HOLD, Refresh::All, |_| panic!("nobody speaks"));
        f.take();
        assert!(f.targets(1).is_none());
    }

    #[test]
    fn a_mute_takes_the_route_away_and_its_end_gives_it_back_without_listeners() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut f = Fixture::new();
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![2]));
        f.plane.set_may_transmit((1, 101), false);
        f.take();
        assert!(!f.relay.contains_key(&peer(1).addr));
        // A frame the relay took before it learned of the mute starts no speech.
        f.plane.talking(now, [(1, 101)]);
        f.plane.set_may_transmit((1, 101), true);
        f.take();
        assert!(f.relay.contains_key(&peer(1).addr) && f.targets(1).is_none());

        // A player that leaves loses its route; a later connection from its address has none until it joins.
        f.pass(now, &players[..1]);
        assert!(!f.relay.contains_key(&peer(2).addr));
    }

    #[test]
    fn a_route_names_the_connection_and_not_only_its_address() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 1.0)];
        let mut f = Fixture::new();
        f.pass(now, &players);
        assert_eq!(f.relay[&peer(1).addr].binding, peer(1).binding);
        // Player 2 left and a new connection from the same address took its id: it is a listener of its own.
        players[1].token = 300;
        players[1].peer.binding = [99; BINDING_LEN];
        f.pass(now, &players);
        let heard = f.targets(1).and_then(|t| t.nearby.clone()).expect("may talk");
        assert_eq!(heard, [players[1].peer]);
        assert_eq!(f.relay[&peer(2).addr].binding, [99; BINDING_LEN]);
    }

    #[test]
    fn a_channel_carries_to_its_members_anywhere_and_to_nobody_else() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 5000.0), player(3, 1.0), player(4, 2.0)];
        players[1].scope.virtual_world = 7;
        players[1].scope.interior = 2;
        let mut f = Fixture::new();
        let team = f
            .plane
            .create_channel("Team", false, false, ChannelSound::Normal)
            .expect("valid");
        let radio = f
            .plane
            .create_channel("Radio", true, false, ChannelSound::Radio)
            .expect("valid");
        for key in [(1, 101), (2, 102)] {
            f.plane.join_channel(team, key).expect("room");
            f.plane.join_channel(radio, key).expect("room");
        }
        f.plane.join_channel(radio, (3, 103)).expect("room");

        let out = f.pass(now, &players);
        let both = vec![(team, "Team".to_owned()), (radio, "Radio".to_owned())];
        assert_eq!(told_channels(&out, 1), Some(both.clone()));
        assert_eq!(told_channels(&out, 3), Some(vec![(radio, "Radio".to_owned())]));
        assert_eq!(told_channels(&out, 4), None);
        // A team channel is not heard nearby; a radio is, by those in range who are not on it.
        assert_eq!(f.in_channel(1, team), Some(Some((vec![2], vec![]))));
        assert_eq!(f.in_channel(1, radio), Some(Some((vec![2, 3], vec![4]))));
        assert_eq!(f.in_channel(4, team), None);
        assert_eq!(f.listeners(1), Some(vec![3, 4]));
        // Told once: the next pass says nothing while nothing changed.
        assert!(f.pass(now, &players).is_empty());

        // A player taken out stops hearing at the next pass and is told so.
        f.plane.leave_channel(team, (2, 102));
        let out = f.pass(now, &players);
        assert_eq!(
            out,
            [Output::Channels {
                key: (2, 102),
                channels: vec![VoiceChannel {
                    id: radio,
                    sound: ChannelSound::Radio,
                    name: "Radio".to_owned()
                }]
            }]
        );
        assert_eq!(f.in_channel(1, team), Some(Some((vec![], vec![]))));
        assert_eq!(f.in_channel(2, team), None);

        // A removed channel leaves nobody a route into it, and its members learn it.
        f.plane.remove_channel(radio);
        let out = f.pass(now, &players);
        assert_eq!(f.in_channel(1, radio), None);
        assert_eq!(told_channels(&out, 3), Some(vec![]));
        assert_eq!(told_channels(&out, 1), Some(vec![(team, "Team".to_owned())]));
    }

    #[test]
    fn a_pass_of_new_speakers_that_tells_a_change_of_channels_routes_the_speakers_it_changes() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 3000.0), player(3, 6000.0)];
        let mut f = Fixture::new();
        let team = f
            .plane
            .create_channel("Team", false, false, ChannelSound::Normal)
            .expect("valid");
        let radio = f
            .plane
            .create_channel("Radio", false, false, ChannelSound::Radio)
            .expect("valid");
        for key in [(1, 101), (2, 102)] {
            f.plane.join_channel(team, key).expect("room");
            f.plane.join_channel(radio, key).expect("room");
        }
        f.pass_with(now, &players, &players[..2], Refresh::All);
        assert_eq!(f.in_channel(1, team), Some(Some((vec![2], vec![]))));

        // Player 2 is taken out of the team and player 3 put in: the pass that tells them routes both speakers anew.
        f.plane.leave_channel(team, (2, 102));
        f.plane.join_channel(team, (3, 103)).expect("room");
        let out = f.plane.pass(now, Refresh::New, |_| panic!("the places are recent"));
        f.take();
        assert_eq!(told_channels(&out, 2), Some(vec![(radio, "Radio".to_owned())]));
        assert_eq!(told_channels(&out, 3), Some(vec![(team, "Team".to_owned())]));
        assert_eq!(f.in_channel(1, team), Some(Some((vec![3], vec![]))));
        assert_eq!(f.in_channel(2, team), None);

        // A removed channel leaves its speaking members no route into it at once.
        f.plane.remove_channel(radio);
        f.plane.pass(now, Refresh::New, |_| panic!("the places are recent"));
        f.take();
        assert_eq!((f.in_channel(1, radio), f.in_channel(2, radio)), (None, None));
        // Nothing changed since: a pass of new speakers routes nobody.
        f.plane.pass(now, Refresh::New, |_| panic!("nobody asked"));
        assert!(f.plane.take_route_changes().is_empty());
    }

    #[test]
    fn who_may_speak_in_a_channel_follows_its_policy() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 3000.0), player(3, 1.0)];
        // Player 1 is dead, player 3 is spectating.
        players[0].talks = false;
        players[2].talks = false;
        players[2].hears = false;
        let mut f = Fixture::new();
        let team = f
            .plane
            .create_channel("Team", true, false, ChannelSound::Normal)
            .expect("valid");
        let admins = f
            .plane
            .create_channel("Admins", false, true, ChannelSound::Normal)
            .expect("valid");
        for key in [(1, 101), (2, 102), (3, 103)] {
            f.plane.join_channel(team, key).expect("room");
            f.plane.join_channel(admins, key).expect("room");
        }
        f.pass(now, &players);
        // In a living-only channel the dead and the spectator say nothing, and everyone hears the living.
        assert_eq!(f.in_channel(1, team), Some(None));
        assert_eq!(f.in_channel(3, team), Some(None));
        assert_eq!(f.in_channel(2, team), Some(Some((vec![1, 3], vec![]))));
        // In a channel anyone speaks in they do, and a dead speaker still reaches nobody nearby.
        assert_eq!(f.in_channel(1, admins), Some(Some((vec![2, 3], vec![]))));
        assert_eq!(f.in_channel(3, admins), Some(Some((vec![1, 2], vec![]))));
        assert_eq!(f.listeners(1), None);

        // The game mode's mute holds in every channel.
        f.plane.set_may_transmit((2, 102), false);
        f.pass(now, &players);
        assert!(!f.relay.contains_key(&peer(2).addr));
    }

    #[test]
    fn membership_is_of_a_game_connection_and_ends_with_it() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut f = Fixture::new();
        let team = f
            .plane
            .create_channel("Team", false, false, ChannelSound::Normal)
            .expect("valid");
        f.plane.join_channel(team, (1, 101)).expect("room");
        f.plane.join_channel(team, (2, 102)).expect("room");
        f.pass(now, &players);
        // Player 2 left and a new connection took its id: it is no member and the speaker reaches nobody.
        let after = [
            player(1, 0.0),
            VoicePlayer {
                token: 300,
                ..player(2, 1.0)
            },
        ];
        f.pass(now, &after);
        assert_eq!(f.in_channel(1, team), Some(Some((vec![], vec![]))));
        assert_eq!(f.plane.channel(team).expect("there").members, [(1, 101)]);
    }

    #[test]
    fn a_voice_carries_to_listeners_in_range_of_the_same_world_and_interior() {
        let now = Instant::now();
        let mut players = [
            player(1, 0.0),
            player(2, 30.0),
            player(3, 41.0),
            player(4, 5.0),
            player(5, 5.0),
        ];
        players[3].scope.virtual_world = 1;
        players[4].scope.interior = 3;
        let mut f = Fixture::new();
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![2]));
        assert_eq!(f.listeners(2), Some(vec![1, 3]));
        assert_eq!(f.listeners(3), Some(vec![2]));
        assert_eq!(f.listeners(4), Some(vec![]));
        assert_eq!(f.listeners(5), Some(vec![]));
    }

    #[test]
    fn listeners_are_found_across_cells_and_far_apart() {
        let now = Instant::now();
        // Neighbors across cell edges, on both sides of the origin, and one a voice of 300 reaches far away.
        let mut players = [player(1, 49.0), player(2, 51.0), player(3, -30.0), player(4, 330.0)];
        players[2].pos[1] = -20.0;
        let mut f = Fixture::new();
        f.plane.set_distance((4, 104), Some(300.0), DistanceOwner(1));
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![2]));
        assert_eq!(f.listeners(2), Some(vec![1]));
        assert_eq!(f.listeners(3), Some(vec![]));
        assert_eq!(f.listeners(4), Some(vec![1, 2]));
        // The grid finds what a walk over every player finds.
        crate::grid::walk_all(true);
        let mut all = Fixture::new();
        all.plane.set_distance((4, 104), Some(300.0), DistanceOwner(1));
        all.pass(now, &players);
        crate::grid::walk_all(false);
        for id in 1..=4 {
            assert_eq!(f.listeners(id), all.listeners(id), "{id}");
        }
    }

    #[test]
    fn a_listener_on_the_edge_does_not_flicker() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 42.0)];
        let mut f = Fixture::new();
        // Outside the distance: not heard. Stepping in is heard, and stays heard a little past the distance.
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![]));
        players[1].pos[0] = 39.0;
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![2]));
        players[1].pos[0] = 42.0;
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![2]));
        players[1].pos[0] = 45.0;
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![]));
        players[1].pos[0] = 42.0;
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![]));
    }

    #[test]
    fn a_speaker_carries_as_far_as_its_own_distance() {
        let now = Instant::now();
        // The default distance is 40: player 2 is out of it, player 3 well inside.
        let mut players = [player(1, 0.0), player(2, 60.0), player(3, 4.0)];
        let mut f = Fixture::new();
        let shout = DistanceOwner(7);
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![3]));
        assert_eq!(f.targets(1).expect("speaks").distance, 40.0);

        // A shout carries farther than the default, and a listener on its edge does not flicker.
        f.plane.set_distance((1, 101), Some(80.0), shout);
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![2, 3]));
        assert_eq!(f.targets(1).expect("speaks").distance, 80.0);
        // Player 2 hears player 1, not the other way round: its own distance is the default.
        assert_eq!(f.listeners(2), Some(vec![]));
        players[1].pos[0] = 85.0;
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![2, 3]));
        players[1].pos[0] = 89.0;
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![3]));

        // A whisper reaches nobody farther than its distance.
        f.plane.set_distance((1, 101), Some(3.0), DistanceOwner(8));
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![]));
        assert_eq!(f.targets(1).expect("speaks").distance, 3.0);

        // A stop of the resource that did not set it last changes nothing; a stop of the one that did puts the default
        // back, and so does a reset.
        f.plane.reset_distances_of(shout);
        assert_eq!(f.plane.distance((1, 101)), 3.0);
        f.plane.reset_distances_of(DistanceOwner(8));
        assert_eq!(f.plane.distance((1, 101)), 40.0);
        f.plane.set_distance((1, 101), Some(3.0), shout);
        f.plane.set_distance((1, 101), None, DistanceOwner(9));
        assert_eq!(f.plane.distance((1, 101)), 40.0);
    }

    #[test]
    fn the_default_distance_is_the_configured_one_with_voice_off_too() {
        let mut plane = Plane::default();
        assert_eq!(plane.distance((1, 101)), DEFAULT_DISTANCE);
        plane.set_default_distance(25.0);
        assert_eq!(plane.distance((1, 101)), 25.0);
        plane.set_distance((1, 101), Some(90.0), DistanceOwner(1));
        plane.set_distance((1, 101), None, DistanceOwner(1));
        assert_eq!(plane.distance((1, 101)), 25.0);
    }

    #[test]
    fn a_distance_belongs_to_a_game_connection() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 4.0)];
        let mut f = Fixture::new();
        f.plane.set_distance((1, 101), Some(100.0), DistanceOwner(1));
        f.pass(now, &players);
        // The id is taken by a new connection: it carries the default.
        let reused = [
            VoicePlayer {
                token: 102,
                ..player(1, 0.0)
            },
            player(2, 4.0),
        ];
        f.pass(now, &reused);
        assert_eq!(f.plane.distance((1, 102)), 40.0);
        assert!(f.plane.distances.is_empty());
    }

    #[test]
    fn only_a_living_player_the_game_mode_allows_may_transmit() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 1.0), player(3, 2.0)];
        // Player 2 is dead: it hears and says nothing. Player 3 is not in the world.
        players[1].talks = false;
        players[2].talks = false;
        players[2].hears = false;
        let mut f = Fixture::new();
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![2]));
        assert_eq!(f.listeners(2), None);
        assert_eq!(f.listeners(3), None);

        f.plane.set_may_transmit((1, 101), false);
        assert!(!f.plane.may_transmit((1, 101)));
        f.pass(now, &players);
        assert_eq!(f.listeners(1), None);
        f.plane.set_may_transmit((1, 101), true);
        f.pass(now, &players);
        assert_eq!(f.listeners(1), Some(vec![2]));
    }

    #[test]
    fn a_player_speaks_while_the_relay_takes_its_frames() {
        let start = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut f = Fixture::new();
        f.pass_with(start, &players, &[], Refresh::All);
        // A connection that is not in voice is nobody's voice, and a muted one is silent before the routes know it.
        f.plane.set_may_transmit((2, 102), false);
        f.plane.talking(start, [(1, 101), (9, 109), (2, 102)]);
        f.plane.set_may_transmit((2, 102), true);
        assert_eq!(f.plane.take_edges(), [((1, 101), true)]);
        assert!(f.plane.speaking((1, 101)) && !f.plane.speaking((2, 102)));

        // Frames that keep coming raise nothing more, and a short pause does not end it.
        let later = start + Duration::from_millis(200);
        f.pass_with(later, &players, &players[..1], Refresh::All);
        f.pass_with(
            later + SPEAKING_HOLD - Duration::from_millis(1),
            &players,
            &[],
            Refresh::All,
        );
        assert!(f.plane.take_edges().is_empty());
        assert_eq!(f.listeners(1), Some(vec![2]));
        f.pass_with(later + SPEAKING_HOLD, &players, &[], Refresh::All);
        assert_eq!(f.plane.take_edges(), [((1, 101), false)]);
        assert!(!f.plane.speaking((1, 101)));

        // A player that left stops without an edge: its disconnect says it.
        f.plane.talking(later, [(1, 101), (2, 102)]);
        f.plane.take_edges();
        f.pass_with(later, &players[..1], &[], Refresh::All);
        assert!(f.plane.take_edges().is_empty());
        assert!(!f.plane.speaking((2, 102)));
    }

    #[test]
    fn a_newcomer_with_a_reused_id_inherits_no_silence() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut f = Fixture::new();
        f.plane.set_may_transmit((2, 102), false);
        f.pass(now, &players);
        let after = [
            player(1, 0.0),
            VoicePlayer {
                token: 300,
                ..player(2, 1.0)
            },
        ];
        let out = f.pass(now, &after);
        assert_eq!(
            out,
            [Output::Policy {
                key: (2, 300),
                may_transmit: true
            }]
        );
        assert_eq!(f.listeners(2), Some(vec![1]));
        assert!(f.plane.may_transmit((2, 300)));
    }

    #[test]
    fn voice_turned_on_or_off_gives_or_takes_every_route() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut f = Fixture::default();
        let out = f.pass(now, &players);
        assert!(out.is_empty() && f.relay.is_empty());
        assert_eq!(f.plane.participants(), 0);

        f.plane.set_enabled(true);
        let out = f.pass(now, &players);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(f.listeners(1), Some(vec![2]));
        f.plane.set_enabled(false);
        f.take();
        assert!(f.relay.is_empty());
        assert!(!f.plane.speaking((1, 101)));
    }
}
