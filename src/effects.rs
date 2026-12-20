//! Preset visual effects: smoke, a flare, dust and water a resource plays at a point or on a player or vehicle. Each
//! client plays the nearest ones of its scope; an effect makes no damage, fire, collision or hit. See
//! docs/protocol/world.md §EffectState.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::Instant;

use crate::footprints::{Footprint, Footprints, Kind};
use crate::grid::Placed;
use crate::protocol::Outbound;
use crate::reliable::ReliableEndpoint;
use crate::send::Send;
use crate::world_elements::{Attach, Entities, Viewer};
use crate::world_scope::WorldScope;

/// Effects on the server at once.
pub const MAX_EFFECTS: usize = 4096;
/// Effects one resource holds at once.
pub const MAX_EFFECTS_PER_OWNER: usize = 1024;
/// Effects on one player or vehicle at once.
pub const MAX_EFFECTS_PER_ENTITY: usize = 4;
/// Played for one player at once: what a client keeps in its frame budget.
pub const MAX_SHOWN_EFFECTS: usize = 128;
/// How far from a player's view an effect is played.
pub const EFFECT_STREAM_DISTANCE: f32 = 200.0;
// A played effect counts as this much nearer (squared) and stays this much farther, so a viewer among effects at about
// the same distance, or at the edge, does not stop and start them as it sways.
const EFFECT_SHOWN_FAVOR: f32 = 0.64;
const EFFECT_STREAM_HYSTERESIS: f32 = 10.0;
// Queue room effects leave free: a cloud of them shown at once must not refuse the packets behind it.
const EFFECT_QUEUE_RESERVE: usize = 32;

/// The presets a client can play, by their wire id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectKind {
    Smoke = 1,
    SmokeSmall = 2,
    Flare = 3,
    Dust = 4,
    Fountain = 5,
    Hydrant = 6,
}

impl EffectKind {
    pub const ALL: [EffectKind; 6] = [
        EffectKind::Smoke,
        EffectKind::SmokeSmall,
        EffectKind::Flare,
        EffectKind::Dust,
        EffectKind::Fountain,
        EffectKind::Hydrant,
    ];

    /// The name a resource uses.
    pub fn name(self) -> &'static str {
        match self {
            EffectKind::Smoke => "smoke",
            EffectKind::SmokeSmall => "smoke_small",
            EffectKind::Flare => "flare",
            EffectKind::Dust => "dust",
            EffectKind::Fountain => "fountain",
            EffectKind::Hydrant => "hydrant",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    fn wire(self) -> u8 {
        self as u8
    }
}

/// The resource an effect belongs to; its stop removes the effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectOwner(pub u32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EffectSpec {
    pub(crate) kind: EffectKind,
    /// The world position, or the offset from the entity when attached.
    pub(crate) pos: [f32; 3],
    pub(crate) attach: Attach,
    /// The scope of an effect on no entity; an attached one is in its entity's.
    pub(crate) scope: WorldScope,
    /// When it ends by itself; None plays until removed.
    pub(crate) expires_at: Option<Instant>,
    pub(crate) owner: EffectOwner,
}

/// Whose effect limit refused another effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectLimit {
    Server,
    Owner,
    Entity,
}

struct Effect {
    id: u32,
    spec: EffectSpec,
}

impl Effect {
    fn live(&self, now: Instant) -> bool {
        self.spec.expires_at.is_none_or(|t| t > now)
    }

    // Where it is and in which scope; None while its entity has no place.
    fn place(&self, entities: &Entities) -> Option<([f32; 3], WorldScope)> {
        match self.spec.attach {
            Attach::None => Some((self.spec.pos, self.spec.scope)),
            Attach::Player(id) => entities.players.get(&id).copied(),
            Attach::Vehicle(id) => entities.vehicles.get(&id).copied(),
        }
    }

    // Whether a viewer may see it: one on an entity only while that entity is shown to it.
    fn shown_with(&self, viewer: &Viewer) -> bool {
        match self.spec.attach {
            Attach::None => true,
            // A player is always shown to itself.
            Attach::Player(id) => id == viewer.id || viewer.streamed_players.contains(id),
            Attach::Vehicle(id) => viewer.streamed_vehicles.contains(&id),
        }
    }

    fn show(&self, event_id: u32, now: Instant) -> Outbound {
        let (attach_kind, attach_id) = self.spec.attach.wire();
        // A live effect has at least 1 ms left: 0 on the wire plays it until hidden.
        let remaining_ms = self.spec.expires_at.map_or(0, |t| {
            t.saturating_duration_since(now)
                .as_millis()
                .clamp(1, u128::from(u32::MAX)) as u32
        });
        Outbound::EffectState {
            event_id,
            effect_id: self.id,
            active: true,
            effect: self.spec.kind.wire(),
            pos: self.spec.pos,
            attach_kind,
            attach_id,
            remaining_ms,
        }
    }
}

#[derive(Default)]
pub(crate) struct Effects {
    items: Vec<Effect>,
    next_id: u32,
}

impl Effects {
    /// How many more effects on no entity `owner` can add: within its limit and the server's.
    pub(crate) fn room(&self, owner: EffectOwner) -> usize {
        let owned = self.items.iter().filter(|e| e.spec.owner == owner).count();
        MAX_EFFECTS
            .saturating_sub(self.items.len())
            .min(MAX_EFFECTS_PER_OWNER.saturating_sub(owned))
    }

    pub(crate) fn add(&mut self, spec: EffectSpec) -> Result<u32, EffectLimit> {
        if self.items.len() >= MAX_EFFECTS {
            return Err(EffectLimit::Server);
        }
        if self.items.iter().filter(|e| e.spec.owner == spec.owner).count() >= MAX_EFFECTS_PER_OWNER {
            return Err(EffectLimit::Owner);
        }
        if spec.attach != Attach::None
            && self.items.iter().filter(|e| e.spec.attach == spec.attach).count() >= MAX_EFFECTS_PER_ENTITY
        {
            return Err(EffectLimit::Entity);
        }
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        let id = self.next_id;
        self.items.push(Effect { id, spec });
        Ok(id)
    }

    pub(crate) fn remove(&mut self, id: u32) -> bool {
        let before = self.items.len();
        self.items.retain(|e| e.id != id);
        self.items.len() != before
    }

    /// The effect as it is now; None once removed or ended.
    pub(crate) fn spec(&self, id: u32, now: Instant) -> Option<EffectSpec> {
        self.items.iter().find(|e| e.id == id && e.live(now)).map(|e| e.spec)
    }

    /// The live effects of `owner` at `now`, oldest first.
    pub(crate) fn of(&self, owner: EffectOwner, now: Instant) -> Vec<u32> {
        self.items
            .iter()
            .filter(|e| e.spec.owner == owner && e.live(now))
            .map(|e| e.id)
            .collect()
    }

    /// Removes every effect of `owner`. Whether there were any.
    pub(crate) fn remove_owner(&mut self, owner: EffectOwner) -> bool {
        let before = self.items.len();
        self.items.retain(|e| e.spec.owner != owner);
        self.items.len() != before
    }

    /// Removes the effects on `attach`: its entity is gone, and its id may go to another.
    pub(crate) fn forget(&mut self, attach: Attach) {
        self.items.retain(|e| e.spec.attach != attach);
    }

    /// Removes the effects that ended by `now`.
    pub(crate) fn expire(&mut self, now: Instant) {
        self.items.retain(|e| e.live(now));
    }

    /// Where each live effect is at `now`, by its index: `reconcile` finds them through it.
    pub(crate) fn places_into(&self, entities: &Entities, now: Instant, placed: &mut Placed) {
        placed.clear();
        let reach = EFFECT_STREAM_DISTANCE + EFFECT_STREAM_HYSTERESIS;
        for e in &self.items {
            placed.push(e.live(now).then(|| e.place(entities)).flatten(), reach);
        }
    }

    /// The footprints of the effects as `placed` placed them.
    pub(crate) fn footprints(&self, placed: &Placed, out: &mut Footprints) {
        for (i, e) in self.items.iter().enumerate() {
            if let Some((pos, scope)) = placed.get(i) {
                let reach = EFFECT_STREAM_DISTANCE + EFFECT_STREAM_HYSTERESIS;
                out.add(
                    Kind::Effect,
                    e.id,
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

    // Nearest first, as many as a client plays; the ones it plays are favored.
    fn visible_to(
        &self,
        viewer: &Viewer,
        placed: &Placed,
        shown: &HashSet<u32>,
        candidates: &mut Vec<u32>,
    ) -> Vec<&Effect> {
        let reach = EFFECT_STREAM_DISTANCE * EFFECT_STREAM_DISTANCE;
        let kept = (EFFECT_STREAM_DISTANCE + EFFECT_STREAM_HYSTERESIS).powi(2);
        placed.near(viewer.scope, viewer.pos, candidates);
        let mut visible: Vec<(&Effect, f32)> = candidates
            .iter()
            .map(|&i| (&self.items[i as usize], i as usize))
            .filter(|(e, _)| e.shown_with(viewer))
            .filter_map(|(e, i)| placed.get(i).map(|place| (e, place)))
            .filter(|(_, (_, scope))| *scope == viewer.scope)
            .filter_map(|(e, (pos, _))| {
                let d = dist2(pos, viewer.pos);
                if shown.contains(&e.id) {
                    (d <= kept).then_some((e, d * EFFECT_SHOWN_FAVOR))
                } else {
                    (d <= reach).then_some((e, d))
                }
            })
            .collect();
        visible.sort_by(|a, b| a.1.total_cmp(&b.1));
        visible.truncate(MAX_SHOWN_EFFECTS);
        visible.into_iter().map(|(e, _)| e).collect()
    }

    /// Brings what a viewer plays to what is visible to it now: hides first, critical, so an effect never keeps playing in
    /// a scope the player left or after it ended; then shows nearest first, as far as the queue allows. An effect never
    /// changes, so one shown stays as it is until hidden. `placed` holds where the live ones are at `now`
    /// (`places_into`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reconcile(
        &self,
        viewer: &Viewer,
        placed: &Placed,
        candidates: &mut Vec<u32>,
        shown: &mut HashSet<u32>,
        reliable: &mut ReliableEndpoint<Outbound>,
        addr: SocketAddr,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        let visible = self.visible_to(viewer, placed, shown, candidates);
        let keep: HashSet<u32> = visible.iter().map(|e| e.id).collect();
        let stale: Vec<u32> = shown.iter().copied().filter(|id| !keep.contains(id)).collect();
        for id in stale {
            let Some(packet) = reliable.enqueue_critical(now, |event_id| effect_hide(event_id, id)) else {
                return;
            };
            shown.remove(&id);
            out.push(Send::one(addr, packet));
        }
        for effect in visible {
            if shown.contains(&effect.id) || reliable.droppable_room() <= EFFECT_QUEUE_RESERVE {
                continue;
            }
            let Some(packet) = reliable.enqueue(now, |event_id| effect.show(event_id, now)) else {
                continue;
            };
            shown.insert(effect.id);
            out.push(Send::one(addr, packet));
        }
    }
}

fn effect_hide(event_id: u32, effect_id: u32) -> Outbound {
    Outbound::EffectState {
        event_id,
        effect_id,
        active: false,
        effect: 0,
        pos: [0.0; 3],
        attach_kind: 0,
        attach_id: 0,
        remaining_ms: 0,
    }
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}
