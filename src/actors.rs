//! Static actors: characters a resource places, which stand where the server puts them and play the animation it sets.
//! A client gets the nearest ones in its scope and mirrors them. See docs/protocol/world.md §ActorState.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::clothing::Outfit;
use crate::footprints::{Footprint, Footprints, Kind};
use crate::game_clock::GameClock;
use crate::grid::Placed;
use crate::id_hash::IdMap;
use crate::objects::ParentPlace;
use crate::protocol::{
    ACTOR_AIM_NONE, ACTOR_AIM_PLAYER, ACTOR_AIM_POINT, ACTOR_DEAD, ACTOR_FIRING, ACTOR_VULNERABLE, ANIM_FLAG_FREEZE,
    ANIM_NAME_LEN, CLOTHING_SLOTS, GAME_SPEED, MIN_GAME_SPEED, NO_PLAYER, Outbound, resource_item_number_ok,
};
use crate::reliable::ReliableEndpoint;
use crate::roster::rotation_of_heading;
use crate::send::Send;
use crate::world_scope::WorldScope;

/// Actors on the server at once.
pub const MAX_ACTORS: usize = 1000;
/// Shown to one player at once: each one is a character of the client's own pool, which remote players share.
pub const MAX_SHOWN_ACTORS: usize = 100;
/// How far from a player's view an actor is shown.
pub const ACTOR_STREAM_DISTANCE: f32 = 150.0;
// Queue room actors leave free: a crowd shown at once must not refuse the teleport or the chat line behind it.
const ACTOR_QUEUE_RESERVE: usize = 32;
// Cells of the grid actors are found by: no smaller than their stream distance.
const ACTOR_CELL: f32 = 250.0;
/// The health an actor is created and respawned with.
pub const ACTOR_FULL_HEALTH: f32 = 100.0;
// Live credits an actor holds for the per-shot, per-blow and per-tick limits of its hits; a hit past them is refused.
const ACTOR_HIT_CREDITS: usize = 256;

/// The copy of an actor a viewer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeldActor {
    rev: u32,
    anim_rev: u32,
    seat: Option<ActorSeat>,
    clothes: Outfit,
    combat: u8,
    shoots: bool,
}

/// What an actor aims its weapon at: a point, or player `id` of connection generation `token`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ActorAim {
    Point([f32; 3]),
    Player { id: u32, token: u32 },
}

/// A seat of a server vehicle an actor sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ActorSeat {
    pub(crate) vehicle: u32,
    pub(crate) seat: u8,
}

/// Why an actor was not put in a seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActorSeatError {
    ActorNotFound,
    VehicleNotFound,
    /// Not a seat of the vehicle itself: a train's carriages and an RC have none for an actor.
    InvalidSeat,
    /// A player or another actor sits there.
    SeatTaken,
}

/// Where each server vehicle is: an actor in a vehicle is shown where the vehicle is.
pub(crate) type VehiclePlaces = IdMap<u32, ([f32; 3], WorldScope)>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ActorSpec {
    pub(crate) model: u32,
    pub(crate) variant: u16,
    /// Where it stands while it sits in no vehicle.
    pub(crate) pos: [f32; 3],
    /// Degrees.
    pub(crate) heading: f32,
    pub(crate) scope: WorldScope,
    /// Weapon type in its hands; 0 is none.
    pub(crate) weapon: u8,
    pub(crate) aim: Option<ActorAim>,
    pub(crate) seat: Option<ActorSeat>,
    /// Stands on the surface under `pos` on each client rather than at its exact height.
    pub(crate) on_ground: bool,
    /// What it wears while its model is the player character's (ADR 0086).
    pub(crate) clothes: Outfit,
    /// Takes damage: weapons, blows, explosions and fire of players lower its health (ADR 0124).
    pub(crate) vulnerable: bool,
    /// Fires its weapon at its aim target on every client.
    pub(crate) firing: bool,
}

impl ActorSpec {
    // The vehicle's place while it sits in one the server has, its own otherwise.
    fn place(&self, vehicles: &VehiclePlaces) -> ([f32; 3], WorldScope) {
        self.seat
            .and_then(|s| vehicles.get(&s.vehicle).copied())
            .unwrap_or((self.pos, self.scope))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ActorAnim {
    pub(crate) lib: [u8; ANIM_NAME_LEN],
    pub(crate) name: [u8; ANIM_NAME_LEN],
    pub(crate) delta: f32,
    pub(crate) flags: u8,
    pub(crate) time_ms: u32,
    /// On the actor's game clock, set when the animation is stored.
    pub(crate) started_at: Instant,
}

impl ActorAnim {
    // A timed animation that does not freeze ends by itself on every client; one that freezes ignores its time.
    fn expired(&self, now: Instant) -> bool {
        self.time_ms > 0
            && self.flags & ANIM_FLAG_FREEZE == 0
            && now.duration_since(self.started_at) >= Duration::from_millis(u64::from(self.time_ms))
    }
}

/// Who dealt the last damage an actor took in its life: player `attacker` (id, connection generation) with `weapon`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ActorLastDamage {
    pub(crate) attacker: (u32, u32),
    pub(crate) weapon: u32,
    pub(crate) body_part: u32,
}

/// An actor's health and armor, kept by the server alone, and whether it lies dead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ActorLife {
    pub(crate) health: f32,
    pub(crate) armor: f32,
    pub(crate) dead: bool,
    pub(crate) last_damage: Option<ActorLastDamage>,
}

impl Default for ActorLife {
    fn default() -> Self {
        Self {
            health: ACTOR_FULL_HEALTH,
            armor: 0.0,
            dead: false,
            last_damage: None,
        }
    }
}

/// What a credited hit did to an actor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ActorHitResult {
    /// Health and armor it took, at most what the actor had.
    pub(crate) loss: f32,
    pub(crate) died: bool,
}

// A hit already credited to an actor: `key` names the attacker's shot or the cause of its ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HitCreditKey {
    pub(crate) attacker: (u32, u32),
    pub(crate) weapon: u32,
    /// The shot order of a bullet; 0 for a tick of fire or spray.
    pub(crate) order: u32,
}

#[derive(Debug, Clone, Copy)]
struct HitCredit {
    key: HitCreditKey,
    count: u32,
    at: Instant,
    window: Duration,
    // For a blow, when it came on its attacker's game clock.
    swung: Option<Instant>,
}

impl HitCredit {
    fn live(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) <= self.window
    }
}

struct Actor {
    id: u32,
    spec: ActorSpec,
    life: ActorLife,
    credits: Vec<HitCredit>,
    anim: Option<ActorAnim>,
    // The game time of its world (ADR 0139) since `anim` started, which it plays on.
    clock: Option<GameClock>,
    // Told apart from `rev`: a client restarts the animation only when this one changes.
    anim_rev: u32,
    // A holder of an older one is shown the actor again.
    rev: u32,
}

#[derive(Default)]
pub(crate) struct Actors {
    items: Vec<Actor>,
    next_id: u32,
}

impl Actors {
    pub(crate) fn has_room(&self) -> bool {
        self.items.len() < MAX_ACTORS
    }

    pub(crate) fn add(&mut self, spec: ActorSpec) -> Option<u32> {
        if !self.has_room() {
            return None;
        }
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        let id = self.next_id;
        self.items.push(Actor {
            id,
            spec,
            life: ActorLife::default(),
            credits: Vec::new(),
            anim: None,
            clock: None,
            anim_rev: 0,
            rev: 1,
        });
        Some(id)
    }

    pub(crate) fn remove(&mut self, id: u32) -> bool {
        let before = self.items.len();
        self.items.retain(|a| a.id != id);
        self.items.len() != before
    }

    /// Every actor with the skin it wears.
    pub(crate) fn all_models(&self) -> Vec<(u32, u32)> {
        self.items.iter().map(|a| (a.id, a.spec.model)).collect()
    }

    /// Every actor with what it wears.
    pub(crate) fn all_clothes(&self) -> Vec<(u32, Outfit)> {
        self.items.iter().map(|a| (a.id, a.spec.clothes)).collect()
    }

    /// Where actor `id` is and which way it faces: as the vehicle it sits in, or at its own place and heading.
    pub(crate) fn world_place(&self, id: u32, vehicles: &IdMap<u32, ParentPlace>) -> Option<ParentPlace> {
        let spec = self.items.iter().find(|a| a.id == id)?.spec;
        Some(
            spec.seat
                .and_then(|s| vehicles.get(&s.vehicle).copied())
                .unwrap_or_else(|| ParentPlace::new(spec.pos, spec.scope, rotation_of_heading(spec.heading))),
        )
    }

    pub(crate) fn spec(&self, id: u32) -> Option<ActorSpec> {
        self.items.iter().find(|a| a.id == id).map(|a| a.spec)
    }

    /// Where actor `id` is: where `vehicle` places the vehicle it sits in, or at its own place.
    pub(crate) fn place_with(
        &self,
        id: u32,
        vehicle: impl Fn(u32) -> Option<([f32; 3], WorldScope)>,
    ) -> Option<([f32; 3], WorldScope)> {
        let spec = self.items.iter().find(|a| a.id == id)?.spec;
        Some(
            spec.seat
                .and_then(|s| vehicle(s.vehicle))
                .unwrap_or((spec.pos, spec.scope)),
        )
    }

    pub(crate) fn life(&self, id: u32) -> Option<ActorLife> {
        self.items.iter().find(|a| a.id == id).map(|a| a.life)
    }

    /// Sets the health and armor of a living actor; health 0 kills it, under a new revision. None for no such actor,
    /// Some(None) for a dead one.
    pub(crate) fn set_vitals(&mut self, id: u32, health: Option<f32>, armor: Option<f32>) -> Option<Option<bool>> {
        let actor = self.items.iter_mut().find(|a| a.id == id)?;
        if actor.life.dead {
            return Some(None);
        }
        if let Some(armor) = armor {
            actor.life.armor = armor;
        }
        if let Some(health) = health {
            actor.life.health = health;
        }
        Some(Some(actor.die_if_spent()))
    }

    /// Takes `amount` off a living actor, armor first, and records `last` as the damage of its life; health 0 kills it,
    /// under a new revision. None for no such actor or a dead one.
    pub(crate) fn hurt(&mut self, id: u32, amount: f32, last: ActorLastDamage) -> Option<ActorHitResult> {
        let actor = self.items.iter_mut().find(|a| a.id == id && !a.life.dead)?;
        let life = &mut actor.life;
        let from_armor = amount.min(life.armor);
        let from_health = (amount - from_armor).min(life.health);
        life.armor -= from_armor;
        life.health -= from_health;
        life.last_damage = Some(last);
        Some(ActorHitResult {
            loss: from_armor + from_health,
            died: actor.die_if_spent(),
        })
    }

    /// Gives the actor full health, no armor and no damage of a past life, standing again with its animation from the
    /// start (`now`) if it lay dead; under a new revision only when it was dead. False for no such actor. Its hit
    /// credits stay: a shot of the past life still in the correlation window hits the new one at most as often as it
    /// was left to.
    pub(crate) fn respawn(&mut self, id: u32, now: Instant) -> bool {
        let Some(actor) = self.items.iter_mut().find(|a| a.id == id) else {
            return false;
        };
        if actor.life.dead {
            actor.rev = actor.rev.wrapping_add(1);
            // A new animation revision: a viewer that gets the death and the respawn in one frame restarts it too.
            if let Some(anim) = &mut actor.anim {
                anim.started_at = now;
                let speed = actor.clock.map_or(GAME_SPEED, |c| c.speed().slowest);
                actor.clock = Some(GameClock::at_speed(speed, now));
                actor.anim_rev = actor.anim_rev.wrapping_add(1);
            }
        }
        actor.life = ActorLife::default();
        true
    }

    /// Credits one more hit of `key` to actor `id` when fewer than `limit` were credited within `window` of `now`. A tick
    /// of fire or spray takes `limit` 1: one per window.
    pub(crate) fn take_credit(
        &mut self,
        id: u32,
        key: HitCreditKey,
        limit: u32,
        window: Duration,
        now: Instant,
    ) -> bool {
        let Some(actor) = self.items.iter_mut().find(|a| a.id == id) else {
            return false;
        };
        actor.credits.retain(|c| c.live(now));
        let full = actor.credits.len() >= ACTOR_HIT_CREDITS;
        match actor.credits.iter_mut().find(|c| c.key == key) {
            Some(c) if c.count >= limit => false,
            Some(c) => {
                c.count += 1;
                true
            }
            // A live credit is never dropped for a new one: dropped, its hit would credit again.
            None if full => false,
            None => {
                actor.credits.push(HitCredit {
                    key,
                    count: 1,
                    at: now,
                    window,
                    swung: None,
                });
                true
            }
        }
    }

    /// Takes one blow at actor `id` at `swung` on its attacker's game clock, at most one in `interval` of that clock
    /// whatever speeds it runs at. False for no such actor, too soon, or a full book.
    pub(crate) fn take_blow(
        &mut self,
        id: u32,
        key: HitCreditKey,
        interval: Duration,
        swung: Instant,
        now: Instant,
    ) -> bool {
        let Some(actor) = self.items.iter_mut().find(|a| a.id == id) else {
            return false;
        };
        actor.credits.retain(|c| c.live(now));
        let credit = HitCredit {
            key,
            count: 1,
            at: now,
            // The longest `interval` may last on the server's clock.
            window: interval.div_f32(MIN_GAME_SPEED),
            swung: Some(swung),
        };
        let full = actor.credits.len() >= ACTOR_HIT_CREDITS;
        match actor.credits.iter_mut().find(|c| c.key == key) {
            Some(c)
                if c.swung
                    .is_some_and(|last| swung.saturating_duration_since(last) <= interval) =>
            {
                false
            }
            Some(c) => {
                *c = credit;
                true
            }
            None if full => false,
            None => {
                actor.credits.push(credit);
                true
            }
        }
    }

    /// How many hits of `key` the actors hold credited at `now`, on every actor together.
    pub(crate) fn credited(&self, key: HitCreditKey, now: Instant) -> u32 {
        self.items
            .iter()
            .flat_map(|a| &a.credits)
            .filter(|c| c.key == key && c.live(now))
            .map(|c| c.count)
            .sum()
    }

    /// The animation still playing at `now`.
    pub(crate) fn anim(&self, id: u32, now: Instant) -> Option<Option<ActorAnim>> {
        self.items.iter().find(|a| a.id == id).map(|a| a.playing(now))
    }

    /// Changes actor `id` under a new revision. False for no such actor.
    pub(crate) fn edit(&mut self, id: u32, change: impl FnOnce(&mut ActorSpec)) -> bool {
        let Some(actor) = self.items.iter_mut().find(|a| a.id == id) else {
            return false;
        };
        change(&mut actor.spec);
        actor.rev = actor.rev.wrapping_add(1);
        true
    }

    /// The actor that sits in `seat` of `vehicle`.
    pub(crate) fn in_seat(&self, vehicle: u32, seat: u8) -> Option<u32> {
        self.items
            .iter()
            .find(|a| a.spec.seat == Some(ActorSeat { vehicle, seat }))
            .map(|a| a.id)
    }

    /// Whether an actor sits in vehicle `vehicle`.
    pub(crate) fn any_in(&self, vehicle: u32) -> bool {
        self.items
            .iter()
            .any(|a| a.spec.seat.is_some_and(|s| s.vehicle == vehicle))
    }

    /// Stops the actors aiming at player `id` under a new revision: its id goes to the next player who joins.
    pub(crate) fn forget_player(&mut self, id: u32) {
        for actor in &mut self.items {
            if matches!(actor.spec.aim, Some(ActorAim::Player { id: aimed, .. }) if aimed == id) {
                actor.spec.aim = None;
                actor.rev = actor.rev.wrapping_add(1);
            }
        }
    }

    /// Stands the actors in vehicle `id` back at their own place under a new revision.
    pub(crate) fn forget_vehicle(&mut self, id: u32) {
        self.leave_seats_from(id, 0);
    }

    /// Stands the actors in seat `from` and later seats of vehicle `id` back at their own place under a new revision.
    pub(crate) fn leave_seats_from(&mut self, id: u32, from: usize) {
        for actor in &mut self.items {
            if actor
                .spec
                .seat
                .is_some_and(|s| s.vehicle == id && usize::from(s.seat) >= from)
            {
                actor.spec.seat = None;
                actor.rev = actor.rev.wrapping_add(1);
            }
        }
    }

    /// Sets or clears the animation of actor `id`, which starts now. False for no such actor.
    pub(crate) fn set_anim(&mut self, id: u32, anim: Option<ActorAnim>, now: Instant) -> bool {
        let Some(actor) = self.items.iter_mut().find(|a| a.id == id) else {
            return false;
        };
        actor.set_anim(anim.map(|anim| ActorAnim {
            started_at: now,
            ..anim
        }));
        actor.clock = anim.map(|_| GameClock::new(now));
        true
    }

    /// Clears the animation of actor `id`, one that ended by itself too. Whether it had one; None for no such actor.
    pub(crate) fn clear_anim(&mut self, id: u32) -> Option<bool> {
        let actor = self.items.iter_mut().find(|a| a.id == id)?;
        let had = actor.anim.is_some();
        if had {
            actor.set_anim(None);
        }
        Some(had)
    }

    /// Runs each animation at the game speed `speed_of` gives for the vehicle its actor sits in, or for the actor's scope.
    pub(crate) fn run_anims(&mut self, speed_of: impl Fn(Option<u32>, WorldScope) -> f32, now: Instant) {
        for actor in &mut self.items {
            if let Some(clock) = &mut actor.clock {
                clock.set(speed_of(actor.spec.seat.map(|s| s.vehicle), actor.spec.scope), now);
            }
        }
    }

    /// Drops the timed animations that ended by `now` under a new revision: a viewer that started one late, after a
    /// delayed show, is shown the actor without it.
    pub(crate) fn expire_anims(&mut self, now: Instant) {
        for actor in &mut self.items {
            if actor.anim.is_some() && actor.playing(now).is_none() {
                actor.set_anim(None);
            }
        }
    }

    /// Where each actor stands now, by its index: `visible_to` and `stale_at` find them through it.
    pub(crate) fn places(&self, vehicles: &VehiclePlaces) -> Placed {
        let mut placed = Placed::new(ACTOR_CELL);
        self.places_into(vehicles, &mut placed);
        placed
    }

    /// `places` into the room of an earlier pass.
    pub(crate) fn places_into(&self, vehicles: &VehiclePlaces, placed: &mut Placed) {
        placed.clear();
        for a in &self.items {
            placed.push(Some(a.spec.place(vehicles)), ACTOR_STREAM_DISTANCE);
        }
    }

    /// The footprints of the actors as `placed` placed them.
    pub(crate) fn footprints(&self, placed: &Placed, out: &mut Footprints) {
        for (i, a) in self.items.iter().enumerate() {
            if let Some((pos, scope)) = placed.get(i) {
                let stamp = u64::from(a.rev) << 32 | u64::from(a.anim_rev);
                let reach = ACTOR_STREAM_DISTANCE;
                out.add(
                    Kind::Actor,
                    a.id,
                    Footprint {
                        scope,
                        pos,
                        reach,
                        stamp,
                    },
                );
            }
        }
    }

    // Nearest first, as many as a client holds.
    fn visible_to(&self, pos: [f32; 3], scope: WorldScope, placed: &Placed, candidates: &mut Vec<u32>) -> Vec<&Actor> {
        let reach = ACTOR_STREAM_DISTANCE * ACTOR_STREAM_DISTANCE;
        placed.near(scope, pos, candidates);
        let mut visible: Vec<(&Actor, f32)> = candidates
            .iter()
            .filter_map(|&i| Some((&self.items[i as usize], placed.get(i as usize)?)))
            .filter(|(_, (_, s))| *s == scope)
            .map(|(a, (p, _))| (a, dist2(p, pos)))
            .filter(|(_, d)| *d <= reach)
            .collect();
        visible.sort_by(|a, b| a.1.total_cmp(&b.1));
        visible.truncate(MAX_SHOWN_ACTORS);
        visible.into_iter().map(|(a, _)| a).collect()
    }

    /// The actors a viewer holding `shown` would no longer hold at `pos` in `scope`; `placed` holds where they stand
    /// (`places`).
    pub(crate) fn stale_at(
        &self,
        pos: [f32; 3],
        scope: WorldScope,
        placed: &Placed,
        shown: &HashMap<u32, HeldActor>,
        candidates: &mut Vec<u32>,
    ) -> Vec<u32> {
        let keep: HashSet<u32> = self
            .visible_to(pos, scope, placed, candidates)
            .iter()
            .map(|a| a.id)
            .collect();
        shown.keys().copied().filter(|id| !keep.contains(id)).collect()
    }

    /// Hides `stale` from a viewer. Critical: a hidden actor left on the client stands with its collision in a world the
    /// player is no longer in. A viewer holds at most `MAX_SHOWN_ACTORS`, so this stays bounded.
    pub(crate) fn hide(
        stale: &[u32],
        shown: &mut HashMap<u32, HeldActor>,
        reliable: &mut ReliableEndpoint<Outbound>,
        addr: SocketAddr,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        for &id in stale {
            let Some(packet) = reliable.enqueue_critical(now, |event_id| actor_hide(event_id, id)) else {
                return;
            };
            shown.remove(&id);
            out.push(Send::one(addr, packet));
        }
    }

    /// Brings what a viewer at `pos` in `scope` is shown to what is visible to it now, nearest first, as far as the queue
    /// allows: the rest follows in later passes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reconcile(
        &self,
        pos: [f32; 3],
        scope: WorldScope,
        placed: &Placed,
        candidates: &mut Vec<u32>,
        shown: &mut HashMap<u32, HeldActor>,
        reliable: &mut ReliableEndpoint<Outbound>,
        addr: SocketAddr,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        Self::hide(
            &self.stale_at(pos, scope, placed, shown, candidates),
            shown,
            reliable,
            addr,
            now,
            out,
        );
        for actor in self.visible_to(pos, scope, placed, candidates) {
            let held = shown.get(&actor.id).copied();
            if held.is_some_and(|h| h.rev == actor.rev) {
                continue;
            }
            // Critical as a hide is: the viewer's copy plays an animation that has ended or was cleared, holds a seat
            // the server may already have given a player, whose seat change is critical too, wears a resource
            // clothing item whose number the item's resource is about to free, or stands alive or fires while the
            // server refuses the hits of its shots. A show that has to wait for room is skipped, not the rest of the
            // pass, so a farther stop still goes out.
            let stops = held.is_some_and(|h| h.anim_rev != actor.anim_rev) && actor.playing(now).is_none();
            let combat = actor.combat();
            let ceases = held.is_some_and(|h| {
                (h.combat & ACTOR_DEAD == 0 && combat & ACTOR_DEAD != 0) || (h.shoots && !actor.shoots())
            });
            let reseats = held.is_some_and(|h| h.seat != actor.spec.seat);
            let undresses = held.is_some_and(|h| {
                h.clothes
                    .iter()
                    .zip(actor.spec.clothes)
                    .any(|(&was, now)| was != now && resource_item_number_ok(was))
            });
            let packet = if stops || reseats || undresses || ceases {
                reliable.enqueue_critical(now, |event_id| actor.show(event_id, now))
            } else if reliable.droppable_room() > ACTOR_QUEUE_RESERVE {
                reliable.enqueue(now, |event_id| actor.show(event_id, now))
            } else {
                continue;
            };
            let Some(packet) = packet else {
                continue;
            };
            shown.insert(
                actor.id,
                HeldActor {
                    rev: actor.rev,
                    anim_rev: actor.anim_rev,
                    seat: actor.spec.seat,
                    clothes: actor.spec.clothes,
                    combat,
                    shoots: actor.shoots(),
                },
            );
            out.push(Send::one(addr, packet));
        }
    }
}

impl Actor {
    // Kills a living actor whose health ran out, under a new revision; whether it died now.
    fn die_if_spent(&mut self) -> bool {
        if self.life.dead || self.life.health > 0.0 {
            return false;
        }
        self.life.health = 0.0;
        self.life.dead = true;
        self.rev = self.rev.wrapping_add(1);
        true
    }

    // Fires on the viewers' copies: alive, firing, aiming and standing.
    fn shoots(&self) -> bool {
        self.spec.firing && !self.life.dead && self.spec.aim.is_some() && self.spec.seat.is_none()
    }

    fn combat(&self) -> u8 {
        let mut bits = 0;
        if self.spec.vulnerable {
            bits |= ACTOR_VULNERABLE;
        }
        if self.life.dead {
            bits |= ACTOR_DEAD;
        }
        if self.spec.firing {
            bits |= ACTOR_FIRING;
        }
        bits
    }

    fn set_anim(&mut self, anim: Option<ActorAnim>) {
        self.anim = anim;
        self.anim_rev = self.anim_rev.wrapping_add(1);
        self.rev = self.rev.wrapping_add(1);
    }

    // `now` on the clock the animation plays by.
    fn anim_time(&self, now: Instant) -> Instant {
        self.clock.map_or(now, |c| c.least(now))
    }

    fn playing(&self, now: Instant) -> Option<ActorAnim> {
        self.anim.filter(|anim| !anim.expired(self.anim_time(now)))
    }

    fn show(&self, event_id: u32, now: Instant) -> Outbound {
        let anim = self.playing(now);
        let elapsed_ms = anim.map_or(0, |a| {
            let played = self.anim_time(now).saturating_duration_since(a.started_at);
            played.as_millis().min(u128::from(u32::MAX)) as u32
        });
        Outbound::ActorState {
            event_id,
            actor_id: self.id,
            active: true,
            model: self.spec.model,
            variant: self.spec.variant,
            pos: self.spec.pos,
            heading: self.spec.heading,
            rev: self.rev,
            anim_rev: self.anim_rev,
            lib: anim.map_or([0; ANIM_NAME_LEN], |a| a.lib),
            name: anim.map_or([0; ANIM_NAME_LEN], |a| a.name),
            delta: anim.map_or(0.0, |a| a.delta),
            flags: anim.map_or(0, |a| a.flags),
            time: anim.map_or(0, |a| a.time_ms),
            elapsed_ms,
            weapon: self.spec.weapon,
            aim: match self.spec.aim {
                None => ACTOR_AIM_NONE,
                Some(ActorAim::Point(_)) => ACTOR_AIM_POINT,
                Some(ActorAim::Player { .. }) => ACTOR_AIM_PLAYER,
            },
            aim_pos: match self.spec.aim {
                Some(ActorAim::Point(p)) => p,
                _ => [0.0; 3],
            },
            aim_player: match self.spec.aim {
                Some(ActorAim::Player { id, .. }) => id,
                _ => NO_PLAYER,
            },
            aim_player_token: match self.spec.aim {
                Some(ActorAim::Player { token, .. }) => token,
                _ => 0,
            },
            vehicle_id: self.spec.seat.map_or(0, |s| s.vehicle),
            seat: self.spec.seat.map_or(0, |s| s.seat),
            on_ground: self.spec.on_ground,
            clothes: self.spec.clothes,
            combat: self.combat(),
        }
    }
}

fn actor_hide(event_id: u32, actor_id: u32) -> Outbound {
    Outbound::ActorState {
        event_id,
        actor_id,
        active: false,
        model: 0,
        variant: 0,
        pos: [0.0; 3],
        heading: 0.0,
        rev: 0,
        anim_rev: 0,
        lib: [0; ANIM_NAME_LEN],
        name: [0; ANIM_NAME_LEN],
        delta: 0.0,
        flags: 0,
        time: 0,
        elapsed_ms: 0,
        weapon: 0,
        aim: ACTOR_AIM_NONE,
        aim_pos: [0.0; 3],
        aim_player: NO_PLAYER,
        aim_player_token: 0,
        vehicle_id: 0,
        seat: 0,
        on_ground: false,
        clothes: [0; CLOTHING_SLOTS],
        combat: 0,
    }
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(x: f32) -> ActorSpec {
        ActorSpec {
            model: 7,
            variant: 1,
            pos: [x, 0.0, 10.0],
            heading: 90.0,
            scope: WorldScope::default(),
            weapon: 0,
            aim: None,
            seat: None,
            on_ground: false,
            clothes: crate::clothing::default_outfit(),
            vulnerable: true,
            firing: false,
        }
    }

    #[test]
    fn the_nearest_actors_are_the_ones_shown_over_the_cap() {
        let mut actors = Actors::default();
        let ids: Vec<u32> = (0..MAX_SHOWN_ACTORS + 3)
            .map(|i| actors.add(spec(i as f32)).unwrap())
            .collect();
        let placed = actors.places(&VehiclePlaces::default());
        let visible: Vec<u32> = actors
            .visible_to([0.0, 0.0, 10.0], WorldScope::default(), &placed, &mut Vec::new())
            .iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(visible, ids[..MAX_SHOWN_ACTORS]);
    }

    #[test]
    fn an_actor_of_another_scope_or_out_of_reach_is_not_visible() {
        let mut actors = Actors::default();
        actors.add(spec(ACTOR_STREAM_DISTANCE + 1.0)).unwrap();
        let mut inside = spec(1.0);
        inside.scope.interior = 3;
        actors.add(inside).unwrap();
        let placed = actors.places(&VehiclePlaces::default());
        assert!(
            actors
                .visible_to([0.0, 0.0, 10.0], WorldScope::default(), &placed, &mut Vec::new())
                .is_empty()
        );
        assert_eq!(
            actors
                .visible_to([0.0, 0.0, 10.0], inside.scope, &placed, &mut Vec::new())
                .len(),
            1
        );
    }

    #[test]
    fn ids_are_not_reused_and_the_limit_refuses() {
        let mut actors = Actors::default();
        let first = actors.add(spec(0.0)).unwrap();
        assert!(actors.remove(first));
        assert!(!actors.remove(first));
        assert_ne!(actors.add(spec(0.0)).unwrap(), first);
        while actors.has_room() {
            actors.add(spec(0.0)).unwrap();
        }
        assert_eq!(actors.add(spec(0.0)), None);
    }

    #[test]
    fn a_timed_animation_ends_and_a_frozen_one_does_not() {
        let mut actors = Actors::default();
        let id = actors.add(spec(0.0)).unwrap();
        let start = Instant::now();
        let mut anim = ActorAnim {
            lib: [0; ANIM_NAME_LEN],
            name: [0; ANIM_NAME_LEN],
            delta: 4.0,
            flags: 0,
            time_ms: 1000,
            started_at: start,
        };
        assert!(actors.set_anim(id, Some(anim), start));
        let later = start + Duration::from_millis(1000);
        assert!(actors.anim(id, start).unwrap().is_some());
        assert!(actors.anim(id, later).unwrap().is_none());
        anim.flags = ANIM_FLAG_FREEZE;
        assert!(actors.set_anim(id, Some(anim), start));
        assert!(actors.anim(id, later).unwrap().is_some());
    }

    #[test]
    fn an_animation_plays_at_the_game_speed_of_its_world() {
        let mut actors = Actors::default();
        let id = actors.add(spec(0.0)).unwrap();
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let anim = ActorAnim {
            lib: [0; ANIM_NAME_LEN],
            name: [0; ANIM_NAME_LEN],
            delta: 4.0,
            flags: 0,
            time_ms: 1000,
            started_at: start,
        };
        actors.set_anim(id, Some(anim), start);
        actors.run_anims(|_, _| 0.5, start);
        assert!(actors.anim(id, after(1900)).unwrap().is_some(), "half speed");
        // 500 ms played by then, the rest at twice the speed.
        actors.run_anims(|_, _| 2.0, after(1000));
        assert!(actors.anim(id, after(1200)).unwrap().is_some());
        assert!(actors.anim(id, after(1250)).unwrap().is_none());
    }

    #[test]
    fn an_ended_animation_is_dropped_under_a_new_revision_and_a_frozen_one_stays() {
        let mut actors = Actors::default();
        let timed = actors.add(spec(0.0)).unwrap();
        let frozen = actors.add(spec(1.0)).unwrap();
        let start = Instant::now();
        let anim = ActorAnim {
            lib: [0; ANIM_NAME_LEN],
            name: [0; ANIM_NAME_LEN],
            delta: 4.0,
            flags: 0,
            time_ms: 1000,
            started_at: start,
        };
        actors.set_anim(timed, Some(anim), start);
        actors.set_anim(
            frozen,
            Some(ActorAnim {
                flags: ANIM_FLAG_FREEZE,
                ..anim
            }),
            start,
        );
        let rev = |actors: &Actors, id: u32| actors.items.iter().find(|a| a.id == id).map(|a| (a.rev, a.anim_rev));
        let before = (rev(&actors, timed), rev(&actors, frozen));
        actors.expire_anims(start + Duration::from_millis(999));
        assert_eq!((rev(&actors, timed), rev(&actors, frozen)), before);
        actors.expire_anims(start + Duration::from_millis(1000));
        assert_ne!(rev(&actors, timed), before.0);
        assert_eq!(rev(&actors, frozen), before.1);
        assert_eq!(actors.clear_anim(timed), Some(false));
    }
}
