//! World weapons: hitscan weapons a resource stands in the world on their own, which aim and fire with nobody holding
//! them (a turret, a trap). A client holds the nearest ones of its scope and fires each copy itself; the player a shot
//! hits confirms the damage. See docs/protocol/world.md §WorldWeaponState.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::footprints::{Footprint, Footprints, Kind};
use crate::grid::Placed;
use crate::protocol::{Outbound, WorldWeaponAim};
use crate::reliable::ReliableEndpoint;
use crate::send::Send;
use crate::world_scope::WorldScope;

/// World weapons on the server at once.
pub const MAX_WORLD_WEAPONS: usize = 1000;
/// Held by one player at once: each one is an object of the client's own pool.
pub const MAX_SHOWN_WORLD_WEAPONS: usize = 64;
/// How far from a player's view a world weapon is held: as far as the longest range a gamemode gives a weapon, so a shot
/// never reaches a player whose client does not fire it.
pub const WORLD_WEAPON_STREAM_DISTANCE: f32 = 350.0;
// Queue room world weapons leave free: a battery shown at once must not refuse the packets behind it.
const WORLD_WEAPON_QUEUE_RESERVE: usize = 32;
// Cells of the grid world weapons are found by: no smaller than their stream distance.
const WORLD_WEAPON_CELL: f32 = 500.0;
// Live credits a world weapon holds for the per-shot limit of its hits; a hit past them is refused.
const WORLD_WEAPON_HIT_CREDITS: usize = 256;
// Single shots a world weapon keeps within `WORLD_WEAPON_FIRE_GRACE`; past them the oldest goes and credits no more hits.
const WORLD_WEAPON_LIVE_SHOTS: usize = 64;
// Lines of fire a world weapon keeps from before its moves and aim changes within `WORLD_WEAPON_FIRE_GRACE`; past them
// the oldest goes.
const WORLD_WEAPON_PAST_LINES: usize = 64;
/// How long after a single shot, or after it stopped firing, a world weapon's hits still count: a copy fires when the
/// command reaches it, and its victim reports a moment later.
pub const WORLD_WEAPON_FIRE_GRACE: Duration = Duration::from_secs(2);

/// What a world weapon aims at: a point, player `id` of connection generation `token`, or vehicle `id` of life `epoch`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum WorldWeaponTarget {
    Point([f32; 3]),
    Player { id: u32, token: u32 },
    Vehicle { id: u32, epoch: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WorldWeaponSpec {
    /// A hitscan weapon (`is_hitscan_weapon`).
    pub(crate) weapon: u8,
    pub(crate) pos: [f32; 3],
    /// Degrees, as an object's: with no aim it fires along `forward_of(rot)`.
    pub(crate) rot: [f32; 3],
    pub(crate) scope: WorldScope,
    pub(crate) aim: Option<WorldWeaponTarget>,
    pub(crate) firing: bool,
    /// Time between two shots while it fires.
    pub(crate) interval_ms: u16,
}

impl WorldWeaponSpec {
    fn line(&self) -> FireLine {
        FireLine {
            pos: self.pos,
            rot: self.rot,
            aim: self.aim,
        }
    }
}

/// Where a world weapon stands and what it aims at: what its line of fire runs along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FireLine {
    pub(crate) pos: [f32; 3],
    /// Degrees: with no aim it fires along `forward_of(rot)`.
    pub(crate) rot: [f32; 3],
    pub(crate) aim: Option<WorldWeaponTarget>,
}

// A line a world weapon fired along until `until`, when it moved or changed its aim.
#[derive(Debug, Clone, Copy)]
struct PastLine {
    line: FireLine,
    until: Instant,
}

impl PastLine {
    fn live(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.until) <= WORLD_WEAPON_FIRE_GRACE
    }
}

/// The copy of a world weapon a viewer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeldWorldWeapon {
    rev: u32,
    firing: bool,
}

// A hit already credited to a world weapon: `victim` (id, token) of one shot of the weapon, of its pace while it fires
// (`shot` None) or single shot `shot`.
#[derive(Debug, Clone, Copy)]
struct HitCredit {
    victim: (u32, u32),
    shot: Option<u32>,
    count: u32,
    at: Instant,
    window: Duration,
}

impl HitCredit {
    fn live(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) <= self.window
    }
}

// A single shot of a world weapon, or its stop: the last shot a copy fires before the stop reaches it.
#[derive(Debug, Clone, Copy)]
struct LiveShot {
    serial: u32,
    at: Instant,
}

impl LiveShot {
    fn live(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) <= WORLD_WEAPON_FIRE_GRACE
    }
}

struct WorldWeapon {
    id: u32,
    spec: WorldWeaponSpec,
    // Single shots fired so far: a holder fires the ones it has not yet.
    shots: u32,
    // Single shots and stops within `WORLD_WEAPON_FIRE_GRACE`, oldest first: each counts its pellets of hits.
    live_shots: Vec<LiveShot>,
    next_serial: u32,
    credits: Vec<HitCredit>,
    // When a single shot or a stop last fired along the current line.
    line_fired_at: Option<Instant>,
    // Lines it fired along before it moved or changed its aim, within `WORLD_WEAPON_FIRE_GRACE`, oldest first: a copy
    // fires along one until the change reaches it.
    past_lines: Vec<PastLine>,
    // A holder of an older one is shown the weapon again.
    rev: u32,
}

/// The direction a world weapon with no aim fires in, for rotation `rot` in degrees: the forward axis (+Y) of the object
/// rotation `Rz(rz) Rx(rx) Ry(ry)`, so `rz` turns it as a heading (0 north) and `rx` tilts it up.
pub(crate) fn forward_of(rot: [f32; 3]) -> [f32; 3] {
    let (sx, cx) = rot[0].to_radians().sin_cos();
    let (sz, cz) = rot[2].to_radians().sin_cos();
    [-sz * cx, cz * cx, sx]
}

#[derive(Default)]
pub(crate) struct WorldWeapons {
    items: Vec<WorldWeapon>,
    next_id: u32,
}

impl WorldWeapons {
    pub(crate) fn has_room(&self) -> bool {
        self.items.len() < MAX_WORLD_WEAPONS
    }

    pub(crate) fn add(&mut self, spec: WorldWeaponSpec) -> Option<u32> {
        if !self.has_room() {
            return None;
        }
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        let id = self.next_id;
        self.items.push(WorldWeapon {
            id,
            spec,
            shots: 0,
            live_shots: Vec::new(),
            next_serial: 0,
            credits: Vec::new(),
            line_fired_at: None,
            past_lines: Vec::new(),
            rev: 1,
        });
        Some(id)
    }

    pub(crate) fn remove(&mut self, id: u32) -> bool {
        let before = self.items.len();
        self.items.retain(|w| w.id != id);
        self.items.len() != before
    }

    pub(crate) fn spec(&self, id: u32) -> Option<WorldWeaponSpec> {
        self.items.iter().find(|w| w.id == id).map(|w| w.spec)
    }

    /// Changes world weapon `id` under a new revision; a stop of its fire counts as one more single shot, and a move or
    /// aim change keeps the line it fired along. False for no such weapon.
    pub(crate) fn edit(&mut self, id: u32, change: impl FnOnce(&mut WorldWeaponSpec), now: Instant) -> bool {
        let Some(weapon) = self.items.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        let was_firing = weapon.spec.firing;
        let line = weapon.spec.line();
        change(&mut weapon.spec);
        if was_firing && !weapon.spec.firing {
            weapon.add_live_shot(now);
            weapon.line_fired_at = Some(now);
        }
        if weapon.spec.line() != line {
            // Its copies fired along the old line until now while it fired, else until its last single shot or stop.
            let until = if was_firing { Some(now) } else { weapon.line_fired_at };
            if let Some(until) = until {
                weapon.add_past_line(line, until, now);
            }
            weapon.line_fired_at = None;
        }
        weapon.rev = weapon.rev.wrapping_add(1);
        true
    }

    /// Fires one single shot of world weapon `id` on its holders' copies. False for no such weapon.
    pub(crate) fn fire(&mut self, id: u32, now: Instant) -> bool {
        let Some(weapon) = self.items.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        weapon.shots = weapon.shots.wrapping_add(1);
        weapon.add_live_shot(now);
        weapon.line_fired_at = Some(now);
        weapon.rev = weapon.rev.wrapping_add(1);
        true
    }

    /// The lines world weapon `id`'s copies may have fired along at `now`: its current one, and those it fired along
    /// before a move or aim change within `WORLD_WEAPON_FIRE_GRACE`. Empty for no such weapon.
    pub(crate) fn fire_lines(&self, id: u32, now: Instant) -> Vec<FireLine> {
        self.items.iter().find(|w| w.id == id).map_or_else(Vec::new, |w| {
            let past = w.past_lines.iter().filter(|p| p.live(now)).map(|p| p.line);
            std::iter::once(w.spec.line()).chain(past).collect()
        })
    }

    /// Whether world weapon `id`'s copies may have fired at `now`: it fires, or fired a single shot or stopped firing
    /// within `WORLD_WEAPON_FIRE_GRACE`.
    pub(crate) fn may_have_fired(&self, id: u32, now: Instant) -> bool {
        self.items
            .iter()
            .find(|w| w.id == id)
            .is_some_and(|w| w.spec.firing || w.live_shots.iter().any(|s| s.live(now)))
    }

    /// Credits one more hit on `victim` to world weapon `id` within one shot's `limit` pellets: of its pace, while it
    /// fires, when fewer than `limit` were credited within `window` of `now`; else of the oldest single shot within
    /// `WORLD_WEAPON_FIRE_GRACE` that has room.
    pub(crate) fn take_credit(
        &mut self,
        id: u32,
        victim: (u32, u32),
        limit: u32,
        window: Duration,
        now: Instant,
    ) -> bool {
        let Some(weapon) = self.items.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        weapon.credits.retain(|c| c.live(now));
        weapon.live_shots.retain(|s| s.live(now));
        let full = weapon.credits.len() >= WORLD_WEAPON_HIT_CREDITS;
        let pace = weapon.spec.firing.then_some((None, now, window));
        let singles = weapon
            .live_shots
            .iter()
            .map(|s| (Some(s.serial), s.at, WORLD_WEAPON_FIRE_GRACE));
        for (shot, at, window) in pace.into_iter().chain(singles) {
            match weapon.credits.iter_mut().find(|c| c.victim == victim && c.shot == shot) {
                Some(c) if c.count >= limit => {}
                Some(c) => {
                    c.count += 1;
                    return true;
                }
                // A live credit is never dropped for a new one: dropped, its hit would credit again.
                None if full => {}
                None => {
                    weapon.credits.push(HitCredit {
                        victim,
                        shot,
                        count: 1,
                        at,
                        window,
                    });
                    return true;
                }
            }
        }
        false
    }

    /// Stops the world weapons aiming at player `id` under a new revision: its id goes to the next player who joins.
    pub(crate) fn forget_player(&mut self, id: u32) {
        self.forget_aim(|aim| matches!(aim, WorldWeaponTarget::Player { id: aimed, .. } if aimed == id));
    }

    /// Stops the world weapons aiming at vehicle `id` under a new revision: the vehicle is gone.
    pub(crate) fn forget_vehicle(&mut self, id: u32) {
        self.forget_aim(|aim| matches!(aim, WorldWeaponTarget::Vehicle { id: aimed, .. } if aimed == id));
    }

    fn forget_aim(&mut self, aimed: impl Fn(WorldWeaponTarget) -> bool) {
        for weapon in &mut self.items {
            if weapon.spec.aim.is_some_and(&aimed) {
                weapon.spec.aim = None;
                weapon.rev = weapon.rev.wrapping_add(1);
            }
        }
    }

    /// Where each world weapon stands, by its index: `reconcile` finds them through it.
    pub(crate) fn places_into(&self, placed: &mut Placed) {
        placed.clear();
        for w in &self.items {
            placed.push(Some((w.spec.pos, w.spec.scope)), WORLD_WEAPON_STREAM_DISTANCE);
        }
    }

    /// The footprints of the world weapons as `placed` placed them.
    pub(crate) fn footprints(&self, placed: &Placed, out: &mut Footprints) {
        for (i, w) in self.items.iter().enumerate() {
            if let Some((pos, scope)) = placed.get(i) {
                out.add(
                    Kind::WorldWeapon,
                    w.id,
                    Footprint {
                        scope,
                        pos,
                        reach: WORLD_WEAPON_STREAM_DISTANCE,
                        stamp: u64::from(w.rev),
                    },
                );
            }
        }
    }

    // Nearest first, as many as a client holds.
    fn visible_to(
        &self,
        pos: [f32; 3],
        scope: WorldScope,
        placed: &Placed,
        candidates: &mut Vec<u32>,
    ) -> Vec<&WorldWeapon> {
        let reach = WORLD_WEAPON_STREAM_DISTANCE * WORLD_WEAPON_STREAM_DISTANCE;
        placed.near(scope, pos, candidates);
        let mut visible: Vec<(&WorldWeapon, f32)> = candidates
            .iter()
            .filter_map(|&i| Some((&self.items[i as usize], placed.get(i as usize)?)))
            .filter(|(_, (_, s))| *s == scope)
            .map(|(w, (p, _))| (w, dist2(p, pos)))
            .filter(|(_, d)| *d <= reach)
            .collect();
        visible.sort_by(|a, b| a.1.total_cmp(&b.1));
        visible.truncate(MAX_SHOWN_WORLD_WEAPONS);
        visible.into_iter().map(|(w, _)| w).collect()
    }

    /// Brings what a viewer at `pos` in `scope` holds to what is visible to it now. Hides first, critical, so a copy never
    /// keeps firing in a world the player left; a change that stops a copy firing is critical too. Then shows and changes,
    /// nearest first, as far as the queue allows: the rest follows in later passes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reconcile(
        &self,
        pos: [f32; 3],
        scope: WorldScope,
        placed: &Placed,
        candidates: &mut Vec<u32>,
        shown: &mut HashMap<u32, HeldWorldWeapon>,
        reliable: &mut ReliableEndpoint<Outbound>,
        addr: SocketAddr,
        now: Instant,
        out: &mut Vec<Send>,
    ) {
        let visible = self.visible_to(pos, scope, placed, candidates);
        let keep: HashSet<u32> = visible.iter().map(|w| w.id).collect();
        let stale: Vec<u32> = shown.keys().copied().filter(|id| !keep.contains(id)).collect();
        for id in stale {
            let Some(packet) = reliable.enqueue_critical(now, |event_id| world_weapon_hide(event_id, id)) else {
                return;
            };
            shown.remove(&id);
            out.push(Send::one(addr, packet));
        }
        for weapon in visible {
            let held = shown.get(&weapon.id).copied();
            if held.is_some_and(|h| h.rev == weapon.rev) {
                continue;
            }
            let ceases = held.is_some_and(|h| h.firing && !weapon.spec.firing);
            let packet = if ceases {
                reliable.enqueue_critical(now, |event_id| weapon.show(event_id))
            } else if reliable.droppable_room() > WORLD_WEAPON_QUEUE_RESERVE {
                reliable.enqueue(now, |event_id| weapon.show(event_id))
            } else {
                continue;
            };
            let Some(packet) = packet else {
                continue;
            };
            shown.insert(
                weapon.id,
                HeldWorldWeapon {
                    rev: weapon.rev,
                    firing: weapon.spec.firing,
                },
            );
            out.push(Send::one(addr, packet));
        }
    }
}

impl WorldWeapon {
    fn show(&self, event_id: u32) -> Outbound {
        Outbound::WorldWeaponState {
            event_id,
            weapon_id: self.id,
            active: true,
            weapon: self.spec.weapon,
            pos: self.spec.pos,
            rot: self.spec.rot,
            // A scope's interior is 0..=MAX_AREA.
            interior: self.spec.scope.interior as u8,
            rev: self.rev,
            aim: match self.spec.aim {
                None => WorldWeaponAim::None,
                Some(WorldWeaponTarget::Point(p)) => WorldWeaponAim::Point(p),
                Some(WorldWeaponTarget::Player { id, token }) => WorldWeaponAim::Player { id, token },
                Some(WorldWeaponTarget::Vehicle { id, epoch }) => WorldWeaponAim::Vehicle { id, epoch },
            },
            firing: self.spec.firing,
            shots: self.shots,
            interval_ms: self.spec.interval_ms,
        }
    }

    fn add_live_shot(&mut self, now: Instant) {
        self.live_shots.retain(|s| s.live(now));
        if self.live_shots.len() >= WORLD_WEAPON_LIVE_SHOTS {
            self.live_shots.remove(0);
        }
        self.next_serial = self.next_serial.wrapping_add(1);
        self.live_shots.push(LiveShot {
            serial: self.next_serial,
            at: now,
        });
    }

    fn add_past_line(&mut self, line: FireLine, until: Instant, now: Instant) {
        let past = PastLine { line, until };
        self.past_lines.retain(|p| p.live(now));
        if !past.live(now) {
            return;
        }
        if self.past_lines.len() >= WORLD_WEAPON_PAST_LINES {
            self.past_lines.remove(0);
        }
        self.past_lines.push(past);
    }
}

/// A grid of the cell world weapons are found by.
pub(crate) fn world_weapon_grid() -> Placed {
    Placed::new(WORLD_WEAPON_CELL)
}

fn world_weapon_hide(event_id: u32, weapon_id: u32) -> Outbound {
    Outbound::WorldWeaponState {
        event_id,
        weapon_id,
        active: false,
        weapon: 0,
        pos: [0.0; 3],
        rot: [0.0; 3],
        interior: 0,
        rev: 0,
        aim: WorldWeaponAim::None,
        firing: false,
        shots: 0,
        interval_ms: 0,
    }
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}
