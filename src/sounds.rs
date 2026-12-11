//! Audio streams placed in the world: at a point or on a player, vehicle, object or actor. Each client plays the nearest
//! ones within their distance; the server only shows and hides them. See docs/protocol/player.md §SoundState.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::time::Instant;

use crate::actors::HeldActor;
use crate::footprints::{Footprint, Footprints, Kind};
use crate::grid::Placed;
use crate::id_hash::IdSet;
use crate::objects::{ParentPlace, ShownObject, rotate};
use crate::player_set::PlayerSet;
use crate::protocol::Outbound;
use crate::protocol::{ATTACH_ACTOR, ATTACH_NONE, ATTACH_OBJECT, ATTACH_PLAYER, ATTACH_VEHICLE, AUDIO_STREAM_URL_LEN};
use crate::reliable::ReliableEndpoint;
use crate::send::Send;
use crate::world_scope::WorldScope;

/// Sounds on the server at once.
pub const MAX_SOUNDS: usize = 1024;
/// Sounds on one entity at once.
pub const MAX_SOUNDS_PER_ENTITY: usize = 4;
/// Played for one player at once: each is a connection and a decoder on its client.
pub const MAX_SHOWN_SOUNDS: usize = 4;
// A played sound counts as this much nearer (squared) and stays this much past its distance, so a listener at about the
// same distance from two, or at the edge of one, does not stop and restart them as it sways.
const SOUND_SHOWN_FAVOR: f32 = 0.64;
const SOUND_HYSTERESIS: f32 = 10.0;
// Queue room sounds leave free, as effects do.
const SOUND_QUEUE_RESERVE: usize = 32;

/// The entity a sound follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundEntity {
    Player(u32),
    Vehicle(u32),
    Object(u32),
    Actor(u32),
}

impl SoundEntity {
    pub(crate) fn wire(self) -> (u8, u32) {
        match self {
            SoundEntity::Player(id) => (ATTACH_PLAYER, id),
            SoundEntity::Vehicle(id) => (ATTACH_VEHICLE, id),
            SoundEntity::Object(id) => (ATTACH_OBJECT, id),
            SoundEntity::Actor(id) => (ATTACH_ACTOR, id),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SoundSpec {
    pub(crate) url: Box<[u8; AUDIO_STREAM_URL_LEN]>,
    pub(crate) volume: f32,
    /// Heard up to this far, meters.
    pub(crate) distance: f32,
    /// The world position, or the offset from the entity when attached.
    pub(crate) pos: [f32; 3],
    pub(crate) attach: Option<SoundEntity>,
    /// The scope of a sound on no entity; an attached one is in its entity's.
    pub(crate) scope: WorldScope,
    /// The only player who hears it; None = everyone.
    pub(crate) viewer: Option<u32>,
}

/// Whose sound limit refused another sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundLimit {
    Server,
    Entity,
}

struct Sound {
    id: u32,
    spec: SoundSpec,
}

/// One player, with what it is shown this pass: a sound on an entity plays only where its entity is.
pub(crate) struct SoundViewer<'a> {
    pub id: u32,
    pub pos: [f32; 3],
    pub scope: WorldScope,
    pub streamed_players: &'a PlayerSet,
    pub streamed_vehicles: &'a IdSet<u32>,
    pub shown_objects: &'a HashMap<u32, ShownObject>,
    pub shown_actors: &'a HashMap<u32, HeldActor>,
}

impl Sound {
    // Whether a viewer may hear it: one on an entity only while that entity is shown to it.
    fn shown_with(&self, viewer: &SoundViewer) -> bool {
        match self.spec.attach {
            None => true,
            // A player is always shown to itself.
            Some(SoundEntity::Player(id)) => id == viewer.id || viewer.streamed_players.contains(id),
            Some(SoundEntity::Vehicle(id)) => viewer.streamed_vehicles.contains(&id),
            Some(SoundEntity::Object(id)) => viewer.shown_objects.contains_key(&id),
            Some(SoundEntity::Actor(id)) => viewer.shown_actors.contains_key(&id),
        }
    }

    fn show(&self, event_id: u32) -> Outbound {
        let (attach_kind, attach_id) = self.spec.attach.map_or((ATTACH_NONE, 0), SoundEntity::wire);
        Outbound::SoundState {
            event_id,
            sound_id: self.id,
            active: true,
            volume: self.spec.volume,
            pos: self.spec.pos,
            distance: self.spec.distance,
            attach_kind,
            attach_id,
            url: self.spec.url.clone(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Sounds {
    items: Vec<Sound>,
    next_id: u32,
}

impl Sounds {
    pub(crate) fn add(&mut self, spec: SoundSpec) -> Result<u32, SoundLimit> {
        if self.items.len() >= MAX_SOUNDS {
            return Err(SoundLimit::Server);
        }
        if spec.attach.is_some()
            && self.items.iter().filter(|s| s.spec.attach == spec.attach).count() >= MAX_SOUNDS_PER_ENTITY
        {
            return Err(SoundLimit::Entity);
        }
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        let id = self.next_id;
        self.items.push(Sound { id, spec });
        Ok(id)
    }

    pub(crate) fn remove(&mut self, id: u32) -> bool {
        let before = self.items.len();
        self.items.retain(|s| s.id != id);
        self.items.len() != before
    }

    pub(crate) fn spec(&self, id: u32) -> Option<&SoundSpec> {
        self.items.iter().find(|s| s.id == id).map(|s| &s.spec)
    }

    /// Removes the sounds on a player who left and the ones only it heard: its id may go to another.
    pub(crate) fn forget_player(&mut self, id: u32) {
        self.items
            .retain(|s| s.spec.attach != Some(SoundEntity::Player(id)) && s.spec.viewer != Some(id));
    }

    /// Where each sound is now, by its index: its point, or its entity's place with the offset turned the way the entity
    /// faces, as each client turns it. `entity` gives an entity's place; None while it has none.
    pub(crate) fn places_into(&self, entity: impl Fn(SoundEntity) -> Option<ParentPlace>, placed: &mut Placed) {
        placed.clear();
        for s in &self.items {
            let place = match s.spec.attach {
                None => Some((s.spec.pos, s.spec.scope)),
                Some(e) => entity(e).map(|at| {
                    let offset = rotate(at.rot, s.spec.pos);
                    ([0, 1, 2].map(|i| at.pos[i] + offset[i]), at.scope)
                }),
            };
            placed.push(place, s.spec.distance + SOUND_HYSTERESIS);
        }
    }

    /// The footprints of the sounds as `placed` placed them.
    pub(crate) fn footprints(&self, placed: &Placed, out: &mut Footprints) {
        for (i, s) in self.items.iter().enumerate() {
            if let Some((pos, scope)) = placed.get(i) {
                let reach = s.spec.distance + SOUND_HYSTERESIS;
                out.add(
                    Kind::Sound,
                    s.id,
                    Footprint {
                        scope,
                        pos,
                        reach,
                        stamp: 0,
                    },
                );
            }
        }
    }

    /// Removes the sounds whose entity is gone, by whatever path it went.
    pub(crate) fn prune(&mut self, exists: impl Fn(SoundEntity) -> bool) {
        self.items.retain(|s| s.spec.attach.is_none_or(&exists));
    }

    // Nearest first, as many as a client plays; the ones it plays are favored.
    fn visible_to(
        &self,
        viewer: &SoundViewer,
        placed: &Placed,
        shown: &HashSet<u32>,
        candidates: &mut Vec<u32>,
    ) -> Vec<&Sound> {
        placed.near(viewer.scope, viewer.pos, candidates);
        let mut visible: Vec<(&Sound, f32)> = candidates
            .iter()
            .map(|&i| (&self.items[i as usize], i as usize))
            .filter(|(s, _)| s.spec.viewer.is_none_or(|v| v == viewer.id) && s.shown_with(viewer))
            .filter_map(|(s, i)| placed.get(i).map(|place| (s, place)))
            .filter(|(_, (_, scope))| *scope == viewer.scope)
            .filter_map(|(s, (pos, _))| {
                let d = dist2(pos, viewer.pos);
                if shown.contains(&s.id) {
                    (d <= (s.spec.distance + SOUND_HYSTERESIS).powi(2)).then_some((s, d * SOUND_SHOWN_FAVOR))
                } else {
                    (d <= s.spec.distance.powi(2)).then_some((s, d))
                }
            })
            .collect();
        visible.sort_by(|a, b| a.1.total_cmp(&b.1));
        visible.truncate(MAX_SHOWN_SOUNDS);
        visible.into_iter().map(|(s, _)| s).collect()
    }

    /// Brings what a viewer plays to what is in its earshot now: hides first, critical, so a sound never keeps playing
    /// in a scope the player left or after it was removed; then shows nearest first, as far as the queue allows. A sound
    /// never changes, so one shown stays as it is until hidden.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reconcile(
        &self,
        viewer: &SoundViewer,
        placed: &Placed,
        candidates: &mut Vec<u32>,
        shown: &mut HashSet<u32>,
        reliable: &mut ReliableEndpoint<Outbound>,
        addr: SocketAddr,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        let visible = self.visible_to(viewer, placed, shown, candidates);
        let keep: HashSet<u32> = visible.iter().map(|s| s.id).collect();
        let stale: Vec<u32> = shown.iter().copied().filter(|id| !keep.contains(id)).collect();
        for id in stale {
            let Some(packet) = reliable.enqueue_critical(now, |event_id| sound_hide(event_id, id)) else {
                return;
            };
            shown.remove(&id);
            out.push(Send::one(addr, packet));
        }
        for sound in visible {
            if shown.contains(&sound.id) || reliable.droppable_room() <= SOUND_QUEUE_RESERVE {
                continue;
            }
            let Some(packet) = reliable.enqueue(now, |event_id| sound.show(event_id)) else {
                continue;
            };
            shown.insert(sound.id);
            out.push(Send::one(addr, packet));
        }
    }
}

fn sound_hide(event_id: u32, sound_id: u32) -> Outbound {
    Outbound::SoundState {
        event_id,
        sound_id,
        active: false,
        volume: 0.0,
        pos: [0.0; 3],
        distance: 0.0,
        attach_kind: ATTACH_NONE,
        attach_id: 0,
        url: Box::new([0; AUDIO_STREAM_URL_LEN]),
    }
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// Where a game sound (`PlaySound`) plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SoundPlace {
    /// Without a place: an interface sound or a music track.
    Interface,
    Point([f32; 3]),
    /// On an entity, which the game carries it with: only a world sound (`protocol::WORLD_SOUNDS`).
    Entity(SoundEntity),
}
