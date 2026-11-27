//! The decision layer of voice chat: who may transmit and who hears whom. No socket I/O and no clock: the session hands
//! it the players with the step time, and it returns what to tell them and the routes the relay follows until the next
//! pass.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use super::channels::Channels;
use crate::protocol::BINDING_LEN;
use crate::world_scope::WorldScope;

/// How far a voice carries unless the config says otherwise, world units.
pub const DEFAULT_DISTANCE: f32 = 40.0;
/// A listener who hears a speaker keeps hearing it up to this multiple of the distance, so one standing on the edge
/// does not flicker in and out.
const LEAVE_FACTOR: f32 = 1.1;
/// How long after the last frame the relay took a player still counts as speaking: three passes, so a pause between
/// words or a lost frame does not end it.
const SPEAKING_HOLD: Duration = Duration::from_millis(300);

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

/// A joined game connection as the plane reads it.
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

/// What a player is told, on the reliable lane.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// Whether the game mode lets the player of `key` transmit: when it joins voice and on every change.
    Policy { key: (u32, u32), may_transmit: bool },
    /// The channels the player of `key` is a member of now, as (id, name) in id order.
    Channels {
        key: (u32, u32),
        channels: Vec<(u32, String)>,
    },
}

/// Whose frames the relay forwards, and to whom, until the next pass, by the speaker's address. A connection that is not
/// a key may not transmit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Routes {
    pub speakers: HashMap<SocketAddr, Route>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    /// The binding of the speaker's connection: a frame from another connection at the address takes no route.
    pub binding: [u8; BINDING_LEN],
    /// The speaker's identity the relay writes into every frame it forwards.
    pub player_id: u32,
    pub player_token: u32,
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

// A game connection: its player id and generation.
type Key = (u32, u32);

// What a player was last told.
#[derive(Debug, Clone, PartialEq)]
struct Told {
    may_transmit: bool,
    channels: Vec<(u32, String)>,
}

/// The voice state of the session: who joined voice, who may transmit, who heard whom at the last pass.
#[derive(Default)]
pub struct Plane {
    enabled: bool,
    // Game connections the game mode does not let transmit.
    silenced: HashSet<Key>,
    // How far the voice of a game connection carries, where a resource set it, and that resource.
    distances: HashMap<Key, (f32, DistanceOwner)>,
    // (speaker, listener) pairs of the last routes, for the wider leave distance.
    heard: HashSet<(u32, u32)>,
    // Game connections that are speaking, with the time the relay last took a frame of theirs.
    speaking: HashMap<Key, Instant>,
    // Game connections that started (true) or stopped speaking since the session last took them.
    edges: Vec<(Key, bool)>,
    pub(crate) channels: Channels,
    // The joined game connections of the last pass, with what each was told.
    told: HashMap<Key, Told>,
    // How far a voice carries when no resource set the speaker's own; None is DEFAULT_DISTANCE.
    default_distance: Option<f32>,
}

impl Plane {
    /// How far a voice carries when no resource set the speaker's own, world units. Kept while voice is off too: Lua
    /// reads it either way.
    pub fn set_default_distance(&mut self, distance: f32) {
        self.default_distance = Some(distance);
    }

    /// Turns voice chat on or off for the server.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn enabled(&self) -> bool {
        self.enabled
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

    /// Forgets the channel memberships and distances of game connections that `live` does not keep.
    pub(crate) fn retain_players(&mut self, live: impl Fn(&Key) -> bool) {
        self.channels.retain_members(&live);
        self.distances.retain(|key, _| live(key));
    }

    /// The game connections whose frames the relay took since the last call, at `now`.
    pub(crate) fn talking(&mut self, now: Instant, keys: impl IntoIterator<Item = Key>) {
        for key in keys {
            // A frame relayed before the routes caught up with a mute starts no speech.
            if self.silenced.contains(&key) {
                continue;
            }
            if self.told.contains_key(&key) && self.speaking.insert(key, now).is_none() {
                self.edges.push((key, true));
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
        if may {
            self.silenced.remove(&key);
        } else {
            self.silenced.insert(key);
        }
    }

    pub(crate) fn may_transmit(&self, key: Key) -> bool {
        !self.silenced.contains(&key)
    }

    /// One pass over the joined players: what each must be told and the routes that hold until the next pass. Without
    /// voice it only forgets the state of game connections that ended.
    pub(crate) fn pass(&mut self, now: Instant, players: &[VoicePlayer]) -> (Vec<Output>, Routes) {
        let mut out = Vec::new();
        let live: HashMap<Key, &VoicePlayer> = players.iter().map(|p| ((p.id, p.token), p)).collect();
        self.silenced.retain(|key| live.contains_key(key));
        self.retain_players(|key| live.contains_key(key));
        if !self.enabled {
            self.told.clear();
            self.speaking.clear();
            self.heard.clear();
            return (out, Routes::default());
        }

        // A speaker whose frames stopped coming has stopped speaking; one who left gets no edge, its disconnect says it.
        let edges = &mut self.edges;
        self.speaking.retain(|key, last| {
            let keeps = live.contains_key(key) && now.saturating_duration_since(*last) < SPEAKING_HOLD;
            if !keeps && live.contains_key(key) {
                edges.push((*key, false));
            }
            keeps
        });

        // Each player learns its policy when it joins voice and its channels once they changed; the relay checks both
        // itself.
        self.told.retain(|key, _| live.contains_key(key));
        for &key in live.keys() {
            let may_transmit = !self.silenced.contains(&key);
            let channels: Vec<(u32, String)> = self.channels.of(key).map(|(id, c)| (id, c.name.clone())).collect();
            let told = self.told.entry(key).or_insert_with(|| {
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

        let mut routes = Routes::default();
        let mut nearby = self.nearby(&live);
        for (&key, speaker) in &live {
            if self.silenced.contains(&key) {
                continue;
            }
            let in_range = nearby.remove(&key);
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
                            .filter_map(|member| live.get(member).map(|p| p.peer))
                            .collect();
                        let nearby = match (&in_range, channel.nearby) {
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
            routes.speakers.insert(
                speaker.peer.addr,
                Route {
                    binding: speaker.peer.binding,
                    player_id: speaker.id,
                    player_token: speaker.token,
                    distance: self.distance(key),
                    nearby: in_range,
                    channels,
                },
            );
        }
        (out, routes)
    }

    // The listeners in range of every speaker who may talk to the players nearby, each speaker's own distance, and the
    // pairs heard for the next pass's wider leave distance.
    fn nearby(&mut self, live: &HashMap<Key, &VoicePlayer>) -> HashMap<Key, Vec<Peer>> {
        let mut by_scope: HashMap<WorldScope, Vec<&VoicePlayer>> = HashMap::new();
        for player in live.values() {
            if player.hears {
                by_scope.entry(player.scope).or_default().push(player);
            }
        }
        let mut heard = HashSet::new();
        let mut speakers = HashMap::new();
        for group in by_scope.values() {
            for &speaker in group {
                if !speaker.talks || self.silenced.contains(&(speaker.id, speaker.token)) {
                    continue;
                }
                let distance = self.distance((speaker.id, speaker.token));
                let (enter2, leave2) = (
                    distance * distance,
                    (distance * LEAVE_FACTOR) * (distance * LEAVE_FACTOR),
                );
                let mut listeners = Vec::new();
                for &listener in group {
                    if listener.id == speaker.id {
                        continue;
                    }
                    let pair = (speaker.id, listener.id);
                    let limit2 = if self.heard.contains(&pair) { leave2 } else { enter2 };
                    let dist2: f32 = (0..3).map(|i| (speaker.pos[i] - listener.pos[i]).powi(2)).sum();
                    if dist2 <= limit2 {
                        listeners.push(listener.peer);
                        heard.insert(pair);
                    }
                }
                speakers.insert((speaker.id, speaker.token), listeners);
            }
        }
        self.heard = heard;
        speakers
    }

    /// Players in voice chat at the last pass, for the performance report.
    pub fn participants(&self) -> usize {
        self.told.len()
    }
}

#[cfg(test)]
mod tests {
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

    fn plane() -> Plane {
        let mut plane = Plane::default();
        plane.set_enabled(true);
        plane
    }

    fn sorted(peers: &[Peer]) -> Vec<u32> {
        let mut ids: Vec<u32> = peers.iter().map(|p| u32::from(p.binding[0])).collect();
        ids.sort_unstable();
        ids
    }

    // Who hears `speaker` nearby; None while it may not talk nearby.
    fn listeners(routes: &Routes, speaker: u32) -> Option<Vec<u32>> {
        routes
            .speakers
            .get(&peer(speaker).addr)
            .and_then(|r| r.nearby.as_deref())
            .map(sorted)
    }

    // Who hears `speaker` in `channel` and who nearby; None while it may not speak there, and no entry for a channel it
    // is not in.
    fn in_channel(routes: &Routes, speaker: u32, channel: u32) -> Option<Option<(Vec<u32>, Vec<u32>)>> {
        let route = routes.speakers.get(&peer(speaker).addr)?;
        let (_, target) = route.channels.iter().find(|(id, _)| *id == channel)?;
        Some(target.as_ref().map(|t| (sorted(&t.members), sorted(&t.nearby))))
    }

    // The channel lists of `out`, by player id.
    fn told_channels(out: &[Output], id: u32) -> Option<Vec<(u32, String)>> {
        out.iter().find_map(|o| match o {
            Output::Channels { key, channels } if key.0 == id => Some(channels.clone()),
            _ => None,
        })
    }

    #[test]
    fn every_joined_player_is_told_its_policy_once_and_then_each_change() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut plane = plane();
        // A player the game mode muted before its first pass is told so at once.
        plane.set_may_transmit((2, 102), false);
        let (out, _) = plane.pass(now, &players);
        assert_eq!(out.len(), 2);
        assert!(out.contains(&Output::Policy {
            key: (1, 101),
            may_transmit: true
        }));
        assert!(out.contains(&Output::Policy {
            key: (2, 102),
            may_transmit: false
        }));
        assert!(plane.pass(now, &players).0.is_empty());
        plane.set_may_transmit((2, 102), true);
        assert_eq!(
            plane.pass(now, &players).0,
            [Output::Policy {
                key: (2, 102),
                may_transmit: true
            }]
        );
        assert_eq!(plane.participants(), 2);
    }

    #[test]
    fn a_route_names_the_connection_and_not_only_its_address() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 1.0)];
        let mut plane = plane();
        let routes = plane.pass(now, &players).1;
        assert_eq!(routes.speakers[&peer(1).addr].binding, peer(1).binding);
        // Player 2 left and a new connection from the same address took its id: it is a listener of its own.
        players[1].token = 300;
        players[1].peer.binding = [99; BINDING_LEN];
        let routes = plane.pass(now, &players).1;
        let heard = routes.speakers[&peer(1).addr].nearby.clone().expect("may talk");
        assert_eq!(heard, [players[1].peer]);
    }

    #[test]
    fn a_channel_carries_to_its_members_anywhere_and_to_nobody_else() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 5000.0), player(3, 1.0), player(4, 2.0)];
        players[1].scope.virtual_world = 7;
        players[1].scope.interior = 2;
        let mut plane = plane();
        let team = plane.channels.create("Team", false, false).expect("valid");
        let radio = plane.channels.create("Radio", true, false).expect("valid");
        for key in [(1, 101), (2, 102)] {
            plane.channels.join(team, key).expect("room");
            plane.channels.join(radio, key).expect("room");
        }
        plane.channels.join(radio, (3, 103)).expect("room");

        let (out, routes) = plane.pass(now, &players);
        let both = vec![(team, "Team".to_owned()), (radio, "Radio".to_owned())];
        assert_eq!(told_channels(&out, 1), Some(both.clone()));
        assert_eq!(told_channels(&out, 3), Some(vec![(radio, "Radio".to_owned())]));
        assert_eq!(told_channels(&out, 4), None);
        // A team channel is not heard nearby; a radio is, by those in range who are not on it.
        assert_eq!(in_channel(&routes, 1, team), Some(Some((vec![2], vec![]))));
        assert_eq!(in_channel(&routes, 1, radio), Some(Some((vec![2, 3], vec![4]))));
        assert_eq!(in_channel(&routes, 4, team), None);
        assert_eq!(listeners(&routes, 1), Some(vec![3, 4]));
        // Told once: the next pass says nothing while nothing changed.
        assert!(plane.pass(now, &players).0.is_empty());

        // A player taken out stops hearing at the next pass and is told so.
        plane.channels.leave(team, (2, 102));
        let (out, routes) = plane.pass(now, &players);
        assert_eq!(
            out,
            [Output::Channels {
                key: (2, 102),
                channels: vec![(radio, "Radio".to_owned())]
            }]
        );
        assert_eq!(in_channel(&routes, 1, team), Some(Some((vec![], vec![]))));
        assert_eq!(in_channel(&routes, 2, team), None);

        // A removed channel leaves nobody a route into it.
        plane.channels.remove(radio);
        let routes = plane.pass(now, &players).1;
        assert_eq!(in_channel(&routes, 1, radio), None);
    }

    #[test]
    fn who_may_speak_in_a_channel_follows_its_policy() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 3000.0), player(3, 1.0)];
        // Player 1 is dead, player 3 is spectating.
        players[0].talks = false;
        players[2].talks = false;
        players[2].hears = false;
        let mut plane = plane();
        let team = plane.channels.create("Team", true, false).expect("valid");
        let admins = plane.channels.create("Admins", false, true).expect("valid");
        for key in [(1, 101), (2, 102), (3, 103)] {
            plane.channels.join(team, key).expect("room");
            plane.channels.join(admins, key).expect("room");
        }
        let routes = plane.pass(now, &players).1;
        // In a living-only channel the dead and the spectator say nothing, and everyone hears the living.
        assert_eq!(in_channel(&routes, 1, team), Some(None));
        assert_eq!(in_channel(&routes, 3, team), Some(None));
        assert_eq!(in_channel(&routes, 2, team), Some(Some((vec![1, 3], vec![]))));
        // In a channel anyone speaks in they do, and a dead speaker still reaches nobody nearby.
        assert_eq!(in_channel(&routes, 1, admins), Some(Some((vec![2, 3], vec![]))));
        assert_eq!(in_channel(&routes, 3, admins), Some(Some((vec![1, 2], vec![]))));
        assert_eq!(listeners(&routes, 1), None);

        // The game mode's mute holds in every channel.
        plane.set_may_transmit((2, 102), false);
        assert!(!plane.pass(now, &players).1.speakers.contains_key(&peer(2).addr));
    }

    #[test]
    fn membership_is_of_a_game_connection_and_ends_with_it() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut plane = plane();
        let team = plane.channels.create("Team", false, false).expect("valid");
        plane.channels.join(team, (1, 101)).expect("room");
        plane.channels.join(team, (2, 102)).expect("room");
        plane.pass(now, &players);
        // Player 2 left and a new connection took its id: it is no member and the speaker reaches nobody.
        let after = [
            player(1, 0.0),
            VoicePlayer {
                token: 300,
                ..player(2, 1.0)
            },
        ];
        let routes = plane.pass(now, &after).1;
        assert_eq!(in_channel(&routes, 1, team), Some(Some((vec![], vec![]))));
        assert_eq!(plane.channels.get(team).expect("there").members, [(1, 101)]);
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
        let mut plane = plane();
        let routes = plane.pass(now, &players).1;
        assert_eq!(listeners(&routes, 1), Some(vec![2]));
        assert_eq!(listeners(&routes, 2), Some(vec![1, 3]));
        assert_eq!(listeners(&routes, 3), Some(vec![2]));
        assert_eq!(listeners(&routes, 4), Some(vec![]));
        assert_eq!(listeners(&routes, 5), Some(vec![]));
    }

    #[test]
    fn a_listener_on_the_edge_does_not_flicker() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 42.0)];
        let mut plane = plane();
        // Outside the distance: not heard. Stepping in is heard, and stays heard a little past the distance.
        assert_eq!(listeners(&plane.pass(now, &players).1, 1), Some(vec![]));
        players[1].pos[0] = 39.0;
        assert_eq!(listeners(&plane.pass(now, &players).1, 1), Some(vec![2]));
        players[1].pos[0] = 42.0;
        assert_eq!(listeners(&plane.pass(now, &players).1, 1), Some(vec![2]));
        players[1].pos[0] = 45.0;
        assert_eq!(listeners(&plane.pass(now, &players).1, 1), Some(vec![]));
        players[1].pos[0] = 42.0;
        assert_eq!(listeners(&plane.pass(now, &players).1, 1), Some(vec![]));
    }

    #[test]
    fn a_speaker_carries_as_far_as_its_own_distance() {
        let now = Instant::now();
        // The default distance is 40: player 2 is out of it, player 3 well inside.
        let mut players = [player(1, 0.0), player(2, 60.0), player(3, 4.0)];
        let mut plane = plane();
        let shout = DistanceOwner(7);
        let routes = plane.pass(now, &players).1;
        assert_eq!(listeners(&routes, 1), Some(vec![3]));
        assert_eq!(routes.speakers[&peer(1).addr].distance, 40.0);

        // A shout carries farther than the default, and a listener on its edge does not flicker.
        plane.set_distance((1, 101), Some(80.0), shout);
        let routes = plane.pass(now, &players).1;
        assert_eq!(listeners(&routes, 1), Some(vec![2, 3]));
        assert_eq!(routes.speakers[&peer(1).addr].distance, 80.0);
        // Player 2 hears player 1, not the other way round: its own distance is the default.
        assert_eq!(listeners(&routes, 2), Some(vec![]));
        players[1].pos[0] = 85.0;
        assert_eq!(listeners(&plane.pass(now, &players).1, 1), Some(vec![2, 3]));
        players[1].pos[0] = 89.0;
        assert_eq!(listeners(&plane.pass(now, &players).1, 1), Some(vec![3]));

        // A whisper reaches nobody farther than its distance.
        plane.set_distance((1, 101), Some(3.0), DistanceOwner(8));
        let routes = plane.pass(now, &players).1;
        assert_eq!(listeners(&routes, 1), Some(vec![]));
        assert_eq!(routes.speakers[&peer(1).addr].distance, 3.0);

        // A stop of the resource that did not set it last changes nothing; a stop of the one that did puts the default
        // back, and so does a reset.
        plane.reset_distances_of(shout);
        assert_eq!(plane.distance((1, 101)), 3.0);
        plane.reset_distances_of(DistanceOwner(8));
        assert_eq!(plane.distance((1, 101)), 40.0);
        plane.set_distance((1, 101), Some(3.0), shout);
        plane.set_distance((1, 101), None, DistanceOwner(9));
        assert_eq!(plane.distance((1, 101)), 40.0);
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
        let mut plane = plane();
        plane.set_distance((1, 101), Some(100.0), DistanceOwner(1));
        plane.pass(now, &players);
        // The id is taken by a new connection: it carries the default.
        let reused = [
            VoicePlayer {
                token: 102,
                ..player(1, 0.0)
            },
            player(2, 4.0),
        ];
        plane.pass(now, &reused);
        assert_eq!(plane.distance((1, 102)), 40.0);
        assert!(plane.distances.is_empty());
    }

    #[test]
    fn only_a_living_player_the_game_mode_allows_may_transmit() {
        let now = Instant::now();
        let mut players = [player(1, 0.0), player(2, 1.0), player(3, 2.0)];
        // Player 2 is dead: it hears and says nothing. Player 3 is not in the world.
        players[1].talks = false;
        players[2].talks = false;
        players[2].hears = false;
        let mut plane = plane();
        let routes = plane.pass(now, &players).1;
        assert_eq!(listeners(&routes, 1), Some(vec![2]));
        assert_eq!(listeners(&routes, 2), None);
        assert_eq!(listeners(&routes, 3), None);

        plane.set_may_transmit((1, 101), false);
        assert!(!plane.may_transmit((1, 101)));
        assert_eq!(listeners(&plane.pass(now, &players).1, 1), None);
        plane.set_may_transmit((1, 101), true);
        assert_eq!(listeners(&plane.pass(now, &players).1, 1), Some(vec![2]));
    }

    #[test]
    fn a_player_speaks_while_the_relay_takes_its_frames() {
        let start = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut plane = plane();
        plane.pass(start, &players);
        // A connection that is not in voice is nobody's voice, and a muted one is silent before the routes know it.
        plane.set_may_transmit((2, 102), false);
        plane.talking(start, [(1, 101), (9, 109), (2, 102)]);
        plane.set_may_transmit((2, 102), true);
        assert_eq!(plane.take_edges(), [((1, 101), true)]);
        assert!(plane.speaking((1, 101)) && !plane.speaking((2, 102)));

        // Frames that keep coming raise nothing more, and a short pause does not end it.
        let later = start + Duration::from_millis(200);
        plane.talking(later, [(1, 101)]);
        plane.pass(later + SPEAKING_HOLD - Duration::from_millis(1), &players);
        assert!(plane.take_edges().is_empty());
        plane.pass(later + SPEAKING_HOLD, &players);
        assert_eq!(plane.take_edges(), [((1, 101), false)]);
        assert!(!plane.speaking((1, 101)));

        // A player that left stops without an edge: its disconnect says it.
        plane.talking(later, [(1, 101), (2, 102)]);
        plane.take_edges();
        plane.pass(later, &players[..1]);
        assert!(plane.take_edges().is_empty());
        assert!(!plane.speaking((2, 102)));
    }

    #[test]
    fn a_newcomer_with_a_reused_id_inherits_no_silence() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut plane = plane();
        plane.set_may_transmit((2, 102), false);
        plane.pass(now, &players);
        let after = [
            player(1, 0.0),
            VoicePlayer {
                token: 300,
                ..player(2, 1.0)
            },
        ];
        let (out, routes) = plane.pass(now, &after);
        assert_eq!(
            out,
            [Output::Policy {
                key: (2, 300),
                may_transmit: true
            }]
        );
        assert_eq!(listeners(&routes, 2), Some(vec![1]));
        assert!(plane.may_transmit((2, 300)));
    }

    #[test]
    fn a_server_without_voice_routes_and_tells_nothing() {
        let now = Instant::now();
        let players = [player(1, 0.0), player(2, 1.0)];
        let mut plane = Plane::default();
        let (out, routes) = plane.pass(now, &players);
        assert!(out.is_empty() && routes.speakers.is_empty());
        assert_eq!(plane.participants(), 0);
    }
}
