//! Plausibility checks over what clients claim: how far a player or vehicle may have moved, where a player was when a shot
//! passed, and whether hits that should have hurt did. A claim past a limit is cut back to the limit; a sustained
//! difference raises a suspicion for the gamemode, which picks the sanction.
//!
//! The limits are game values held on average with a burst for jitter: knowing them lets a cheat reach the game's own
//! speed and no further.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::game_clock::Moment;
use crate::protocol::GAME_SPEED;

/// What a player was suspected of, as the `player_suspicion` event names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuspicionClass {
    Teleport,
    Speed,
    Fly,
    VehicleTeleport,
    VehicleSpeed,
    VehicleCeiling,
    GodMode,
    VehicleGodMode,
}

impl SuspicionClass {
    pub const COUNT: usize = 8;

    pub fn name(self) -> &'static str {
        match self {
            SuspicionClass::Teleport => "teleport",
            SuspicionClass::Speed => "speed",
            SuspicionClass::Fly => "fly",
            SuspicionClass::VehicleTeleport => "vehicle_teleport",
            SuspicionClass::VehicleSpeed => "vehicle_speed",
            SuspicionClass::VehicleCeiling => "vehicle_ceiling",
            SuspicionClass::GodMode => "god_mode",
            SuspicionClass::VehicleGodMode => "vehicle_god_mode",
        }
    }
}

/// One class fires at most this often per player, however long the behavior lasts.
pub(crate) const SUSPICION_INTERVAL: Duration = Duration::from_secs(5);

/// How fast a body may move, and how much of that it may spend at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MoveLimits {
    /// Horizontal speed held on average, m/s.
    pub speed: f32,
    /// Horizontal distance a burst of frames may cover at once, m.
    pub burst: f32,
    /// Climb speed held on average, m/s. A fall is free: gravity is not a cheat, and a fall gains nothing.
    pub rise_speed: f32,
    /// Height a burst of frames may gain at once, m.
    pub rise_burst: f32,
}

// A pause between frames longer than this is a network stall: the frames behind it arrive at once and cover the whole
// stall, so the time it took stays spendable for as long as it lasted.
const STALL_MIN: Duration = Duration::from_millis(300);
// The most time one stall credits. A vehicle nobody synced for an hour must not jump across the map on its first frame.
const STALL_MAX: Duration = Duration::from_secs(10);
// How long an inherited speed lasts: it falls off evenly to none.
const CARRY_FADE: Duration = Duration::from_secs(4);
// A warp is done when a frame comes this close to its target: the client settles the body on the ground there.
const WARP_REACH: f32 = 25.0;
// What carries a body counts for this long of a pause at most: a stall must not ride a vehicle across the map.
const CARRIER_CREDIT: Duration = Duration::from_secs(1);
// A client streams the world around a warp's target before it moves, for as long as its disk takes.
const WARP_DEADLINE: Duration = Duration::from_secs(30);

// A server move of the body on its way: the client is told to be at `to` by `deadline`, none until its client has it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Warp {
    to: [f32; 3],
    deadline: Option<Instant>,
    ground: bool,
}
// Frames come unevenly: a thrown body may be this far ahead of the time between two of them.
const THROW_JITTER: Duration = Duration::from_millis(250);
// Throws a body may have running at once; a further one pushes out the oldest, which only makes the check stricter.
const THROW_SLOTS: usize = 8;

// A throw the server issued at `speed` m/s, applied at some moment from `since` to `until` minus how long a throw lasts.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Throw {
    speed: f32,
    since: Instant,
    until: Instant,
}

/// The accepted position of a body and what it may still spend. The body moves on its client's game clock, so every speed
/// here is one of game time, m a game second; only a warp's deadline waits for the client's disk in real time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MoveCheck {
    pos: [f32; 3],
    at: Moment,
    reach: f32,
    rise: f32,
    // Until then a stall's credit is kept above the burst.
    stall_until: Instant,
    warp: Option<Warp>,
    carry: f32,
    carry_from: Instant,
    // The throws since the body last had none running, the path past the limits they paid for so far, and what a frame
    // left of its room for the next (no more than the jitter of the speed the body may have now).
    throws: [Option<Throw>; THROW_SLOTS],
    thrown: f32,
    throw_bank: f32,
    overrun: f32,
}

/// The outcome of one claimed position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Moved {
    /// Where the body is taken to be.
    pub pos: [f32; 3],
    /// How far the claim is from there horizontally, m; 0 if it was taken as is.
    pub overrun: f32,
    /// How far the claim is above there, m.
    pub overrise: f32,
    /// How much of `overrun` this claim alone added, m: a jump, where a speed adds a little with every frame.
    pub jump: f32,
}

impl MoveCheck {
    pub(crate) fn new(pos: [f32; 3], now: impl Into<Moment>) -> Self {
        let at = now.into();
        let now = at.game;
        Self {
            pos,
            at,
            reach: f32::INFINITY,
            rise: f32::INFINITY,
            stall_until: now,
            warp: None,
            carry: 0.0,
            carry_from: now,
            throws: [None; THROW_SLOTS],
            thrown: 0.0,
            throw_bank: 0.0,
            overrun: 0.0,
        }
    }

    /// The server put the body at `to`. Frames from before it landed keep arriving and count for nothing, until one comes
    /// near `to` or the deadline passes.
    pub(crate) fn warp(&mut self, to: [f32; 3], now: impl Into<Moment>) {
        let now = now.into();
        self.start_warp(to, false, Some(now.real + WARP_DEADLINE), now);
    }

    /// As `warp`, onto the ground under `to`: the client finds its height, so a standing body within the horizontal reach
    /// ends it, at any height. The client waits for the ground from when it has the teleport, so the deadline starts at
    /// `delivered`.
    pub(crate) fn warp_to_ground(&mut self, to: [f32; 3], now: impl Into<Moment>) {
        self.start_warp(to, true, None, now.into());
    }

    /// The client has the ground warp on its way: its deadline starts.
    pub(crate) fn delivered(&mut self, now: Instant) {
        if let Some(w) = self.warp.as_mut().filter(|w| w.deadline.is_none()) {
            w.deadline = Some(now + WARP_DEADLINE);
        }
    }

    /// Moves the target of the warp on its way, keeping its kind and whether its client has it.
    pub(crate) fn rewarp(&mut self, to: [f32; 3], now: impl Into<Moment>) {
        let now = now.into();
        let deadline = now.real + WARP_DEADLINE;
        let (ground, deadline) = self
            .warp
            .map_or((false, Some(deadline)), |w| (w.ground, w.deadline.map(|_| deadline)));
        self.start_warp(to, ground, deadline, now);
    }

    fn start_warp(&mut self, to: [f32; 3], ground: bool, deadline: Option<Instant>, now: Moment) {
        *self = Self::new(to, now);
        self.warp = Some(Warp { to, deadline, ground });
    }

    /// The server put the body at `to`, and the client is told to be there by the same step: no landing to wait for.
    pub(crate) fn place(&mut self, to: [f32; 3], now: impl Into<Moment>) {
        *self = Self::new(to, now);
    }

    /// Another client moves the body from now on, from `to`: it answers for nothing before, and gets no more to spend than
    /// was left, or two clients taking turns would each bring a burst.
    pub(crate) fn hand_over(&mut self, to: [f32; 3], now: impl Into<Moment>) {
        let (reach, rise) = (self.reach, self.rise);
        self.place(to, now);
        (self.reach, self.rise) = (reach, rise);
    }

    /// Something threw the body at up to `speed` m/s: it may keep that speed for a moment, fading out.
    pub(crate) fn kick(&mut self, speed: f32, now: impl Into<Moment>) {
        let now = now.into().game;
        if speed > self.carry_at(now) {
            self.carry = speed;
            self.carry_from = now;
        }
    }

    /// The server threw the body at `speed` m/s, and its client applied that at some moment from `earliest` to `latest`.
    /// Whenever that was, the body may take the path of such a throw for `CARRY_FADE` (a body in the air hardly slows),
    /// no faster than the throw, and a frame may show all of it at once: the frames between may have been lost.
    /// `earliest` and `latest` are on the game clock of `now`.
    pub(crate) fn throw(&mut self, speed: f32, earliest: Instant, latest: Instant, now: impl Into<Moment>) {
        let Moment { game: now, fastest, .. } = now.into();
        // Once none runs, what came before is over and leaves nothing to this one.
        if self.throws.iter().flatten().all(|t| now > t.until) {
            (self.throws, self.thrown, self.throw_bank) = ([None; THROW_SLOTS], 0.0, 0.0);
        }
        // Its client applies throws in order and this one sets the speed anew: the earlier ones end by `latest`.
        for t in self.throws.iter_mut().flatten() {
            t.until = t.until.min(latest);
        }
        let throw = Throw {
            speed,
            since: earliest,
            until: latest + CARRY_FADE,
        };
        let slot = self
            .throws
            .iter()
            .position(Option::is_none)
            .or_else(|| (0..THROW_SLOTS).min_by_key(|&i| self.throws[i].map(|t| t.since)))
            .expect("slots");
        self.throws[slot] = Some(throw);
        // It sets the speed: what an earlier one may still have run until now is on the path, not in the bank.
        self.throw_bank = speed * jitter_secs(fastest);
    }

    // The fastest throw the body may have had over all of `from..to`, m/s.
    fn throw_speed(&self, from: Instant, to: Instant) -> f32 {
        self.throws
            .iter()
            .flatten()
            .filter(|t| t.since <= from && to <= t.until)
            .map(|t| t.speed)
            .fold(0.0, f32::max)
    }

    // The path the throws may have taken the body over `from..to`, m. A throw sets the body's speed, it does not add to
    // it: at each moment the body goes no faster than the fastest throw it may have had then.
    fn thrown_path(&self, from: Instant, to: Instant) -> f32 {
        if to <= from {
            return 0.0;
        }
        let mut edges = [to; 2 * THROW_SLOTS + 1];
        edges[0] = from;
        for (i, t) in self.throws.iter().flatten().enumerate() {
            (edges[2 * i + 1], edges[2 * i + 2]) = (t.since.clamp(from, to), t.until.clamp(from, to));
        }
        edges.sort();
        edges
            .windows(2)
            .map(|w| self.throw_speed(w[0], w[1]) * w[1].saturating_duration_since(w[0]).as_secs_f32())
            .sum()
    }

    // How far past the limits the throws let a claim at `now` go, m: their path since the last frame, what that frame
    // left, and no more than the throws' own paths one after another.
    fn throw_room(&self, now: Instant) -> f32 {
        let paths: f32 = self
            .throws
            .iter()
            .flatten()
            .map(|t| t.speed * CARRY_FADE.as_secs_f32())
            .sum();
        (self.throw_bank + self.thrown_path(self.at.game, now))
            .min(paths - self.thrown)
            .max(0.0)
    }

    // What a frame at `now` may leave of its room for the next: the jitter of the speed the body may have from now on.
    // A frame after which the body is known to be on a slower throw leaves nothing of the faster one.
    fn throw_jitter(&self, now: Moment) -> f32 {
        let speed = self
            .throws
            .iter()
            .flatten()
            .filter(|t| t.since <= now.game && now.game < t.until)
            .map(|t| t.speed)
            .fold(0.0, f32::max);
        speed * jitter_secs(now.fastest)
    }

    // How long ago the inherited speed came, s: a stall before it gains nothing from it.
    fn carry_age(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.carry_from).as_secs_f32()
    }

    fn carry_at(&self, now: Instant) -> f32 {
        let faded = now.saturating_duration_since(self.carry_from).as_secs_f32() / CARRY_FADE.as_secs_f32();
        self.carry * (1.0 - faded).max(0.0)
    }

    /// A warp is still on its way: the client is not at the position taken for it.
    pub(crate) fn warping(&self) -> bool {
        self.warp.is_some()
    }

    /// True if `claim` ends a ground warp on its way. Until the ground is found the client holds the body in the air,
    /// so only a standing body has landed.
    pub(crate) fn lands_on_ground(&self, claim: [f32; 3], standing: bool) -> bool {
        self.warp
            .is_some_and(|w| w.ground && standing && horizontal(w.to, claim) <= WARP_REACH)
    }

    fn lands(&self, claim: [f32; 3], standing: bool) -> bool {
        match self.warp {
            Some(w) if w.ground => self.lands_on_ground(claim, standing),
            Some(w) => horizontal(w.to, claim).hypot(w.to[2] - claim[2]) <= WARP_REACH,
            None => false,
        }
    }

    // The game time since the last frame that counts: all of it, up to a stall of `STALL_MAX` in real time.
    fn credited(&self, now: Moment) -> Duration {
        let real = now.real.saturating_duration_since(self.at.real);
        let game = now.game.saturating_duration_since(self.at.game);
        if real <= STALL_MAX {
            game
        } else {
            STALL_MAX.mul_f64(game.as_secs_f64() / real.as_secs_f64())
        }
    }

    /// True if `claim` fits what the body may do on its own, without what it stands on.
    pub(crate) fn fits(&self, claim: [f32; 3], limits: &MoveLimits, now: impl Into<Moment>) -> bool {
        if self.warp.is_some() {
            return true;
        }
        let now = now.into();
        let dt = self.credited(now).as_secs_f32();
        let now = now.game;
        let carried = dt.min(self.carry_age(now)) * self.carry_at(now);
        // A body just put somewhere has its whole burst, as `step` takes it.
        let (reach, rise) = if self.reach.is_finite() {
            (self.reach, self.rise)
        } else {
            (limits.burst, limits.rise_burst)
        };
        let reach = reach + dt * limits.speed + carried;
        let rise = rise + dt * limits.rise_speed + carried;
        // A throw pays for both ways out of one room, as `step` takes it.
        let past = (horizontal(self.pos, claim) - reach)
            .max(0.0)
            .hypot((claim[2] - self.pos[2] - rise).max(0.0));
        past <= self.throw_room(now)
    }

    #[cfg(test)]
    pub(crate) fn pos(&self) -> [f32; 3] {
        self.pos
    }

    /// Takes one claimed position. `standing`: the claim says the body stands on something. `carrier` is the speed of
    /// what the body stands on or hangs from, m/s.
    pub(crate) fn step(
        &mut self,
        claim: [f32; 3],
        standing: bool,
        limits: &MoveLimits,
        carrier: f32,
        now: impl Into<Moment>,
    ) -> Moved {
        let at = now.into();
        let now = at.game;
        if let Some(Warp { to, deadline, .. }) = self.warp {
            if self.lands(claim, standing) {
                self.place(claim, at);
                return Moved {
                    pos: claim,
                    overrun: 0.0,
                    overrise: 0.0,
                    jump: 0.0,
                };
            }
            if deadline.is_none_or(|d| at.real < d) {
                return Moved {
                    pos: to,
                    overrun: 0.0,
                    overrise: 0.0,
                    jump: 0.0,
                };
            }
            self.warp = None;
        }
        // A body just put somewhere has its whole burst, and no more with a stall on top.
        if !self.reach.is_finite() {
            (self.reach, self.rise) = (limits.burst, limits.rise_burst);
        }
        let elapsed = self.credited(at);
        let carry = self.carry_at(now);
        let extra = carry + carrier;
        if elapsed > STALL_MIN {
            self.stall_until = now + elapsed;
        }
        let credited = elapsed.as_secs_f32();
        let carried = credited.min(CARRIER_CREDIT.as_secs_f32()) * carrier;
        let thrown = credited.min(self.carry_age(now)) * carry;
        self.reach += credited * limits.speed + thrown + carried;
        self.rise += credited * limits.rise_speed + thrown + carried;
        if now >= self.stall_until {
            self.reach = self.reach.min(limits.burst);
            self.rise = self.rise.min(limits.rise_burst);
        } else {
            let most = STALL_MAX.as_secs_f32().max(credited);
            self.reach = self.reach.min(limits.burst + most * (limits.speed + extra));
            self.rise = self.rise.min(limits.rise_burst + most * (limits.rise_speed + extra));
        }
        // The carrier's way pays for this frame's move first, and what it leaves is not kept: a body banks no carrier's
        // way for a later frame, with or without a stall before.
        let own = ((self.reach - carried).max(0.0), (self.rise - carried).max(0.0));
        // A throw pays for what the limits do not, out of its path. Its speed points one way, so what it takes across and
        // up are the sides of a right angle, not a sum.
        let room = self.throw_room(now);
        let dist = horizontal(self.pos, claim);
        let thrown_far = (dist - self.reach).clamp(0.0, room);
        let up_room = (room * room - thrown_far * thrown_far).max(0.0).sqrt();
        let thrown_up = (claim[2] - self.pos[2] - self.rise).clamp(0.0, up_room);
        let spent = thrown_far.hypot(thrown_up);
        self.reach += thrown_far;
        self.rise += thrown_up;
        self.thrown += spent;
        self.throw_bank = (room - spent).max(0.0).min(self.throw_jitter(at));
        self.at = at;

        let overrun = (dist - self.reach).max(0.0);
        if overrun > 0.0 {
            let share = self.reach / dist;
            self.pos[0] += (claim[0] - self.pos[0]) * share;
            self.pos[1] += (claim[1] - self.pos[1]) * share;
            self.reach = 0.0;
        } else {
            (self.pos[0], self.pos[1]) = (claim[0], claim[1]);
            self.reach -= dist;
        }
        let climb = claim[2] - self.pos[2];
        let overrise = (climb - self.rise).max(0.0);
        if climb <= 0.0 {
            self.pos[2] = claim[2];
        } else if overrise > 0.0 {
            self.pos[2] += self.rise;
            self.rise = 0.0;
        } else {
            self.pos[2] = claim[2];
            self.rise -= climb;
        }
        self.reach = self.reach.min(own.0);
        self.rise = self.rise.min(own.1);
        let jump = overrun - self.overrun;
        self.overrun = overrun;
        Moved {
            pos: self.pos,
            overrun,
            overrise,
            jump,
        }
    }
}

// The jitter of the network in game time: a faster game goes further in it.
fn jitter_secs(fastest: f32) -> f32 {
    THROW_JITTER.as_secs_f32() * fastest.max(GAME_SPEED)
}

fn horizontal(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

// A sample every this long at most: the fastest clients send a frame per game frame, and the history only needs the path.
const HISTORY_SPACING: Duration = Duration::from_millis(20);
// Past the longest shot correlation window and the round trip of a playable link.
const HISTORY_SPAN: Duration = Duration::from_secs(3);
// The path a speed is measured over: long enough for the heartbeat of a still body.
const SPEED_SPAN: Duration = Duration::from_millis(300);
const PATH_SPEED_FRESH: Duration = Duration::from_secs(1);
// Shorter than this, two frames of a burst say nothing of a speed.
const PATH_SPEED_MIN_SPAN: Duration = Duration::from_millis(50);
// How far past its newest frame a body is taken to have gone on: more than the heartbeat of a moving one, and no more than
// that, or a body that stopped sending would run off.
const HISTORY_COAST: Duration = Duration::from_millis(150);

/// What a history keeps of a body at one moment.
pub(crate) trait PathSample: Copy {
    fn pos(&self) -> [f32; 3];
    /// `share` of the way from `self` to `to`; past 1, on beyond `to` the way it was going.
    fn toward(&self, to: &Self, share: f32) -> Self;
}

impl PathSample for [f32; 3] {
    fn pos(&self) -> [f32; 3] {
        *self
    }

    fn toward(&self, to: &Self, share: f32) -> Self {
        [0, 1, 2].map(|i| self[i] + (to[i] - self[i]) * share)
    }
}

/// A vehicle's position and rotation (unit quaternion x, y, z, w, as `VehicleState`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pose {
    pub pos: [f32; 3],
    pub rot: [f32; 4],
}

impl PathSample for Pose {
    fn pos(&self) -> [f32; 3] {
        self.pos
    }

    // The rotation turns between samples and holds past the newest: a turn rate guessed from two frames overshoots.
    fn toward(&self, to: &Self, share: f32) -> Self {
        let turn = share.clamp(0.0, 1.0);
        // The shorter way round: q and -q are the same rotation.
        let sign = if (0..4).map(|i| self.rot[i] * to.rot[i]).sum::<f32>() < 0.0 {
            -1.0
        } else {
            1.0
        };
        let mixed: [f32; 4] = [0, 1, 2, 3].map(|i| self.rot[i] + (to.rot[i] * sign - self.rot[i]) * turn);
        let len = mixed.iter().map(|c| c * c).sum::<f32>().sqrt();
        Pose {
            pos: self.pos.toward(&to.pos, share),
            rot: if len > f32::EPSILON {
                mixed.map(|c| c / len)
            } else {
                to.rot
            },
        }
    }
}

/// Where a body has been, for judging a shot against the moment it passed.
#[derive(Debug)]
pub(crate) struct History<S> {
    samples: VecDeque<(Instant, S)>,
    // Since when the path is known: a warp starts it again, and where the body was before is not kept.
    restarted: Option<Instant>,
}

/// Where a player has been.
pub(crate) type PositionHistory = History<[f32; 3]>;
/// Where a vehicle has been, and how it was turned.
pub(crate) type PoseHistory = History<Pose>;

impl<S> Default for History<S> {
    fn default() -> Self {
        Self {
            samples: VecDeque::new(),
            restarted: None,
        }
    }
}

impl<S: PathSample> History<S> {
    pub(crate) fn push(&mut self, sample: S, now: Instant) {
        // The newest sample gives way until it stands a full spacing from the one before it, and then stays.
        let n = self.samples.len();
        if n >= 2 && self.samples[n - 1].0.saturating_duration_since(self.samples[n - 2].0) < HISTORY_SPACING {
            self.samples.pop_back();
        }
        // The last sample past the span stays: a body silent for longer than the span walked from there.
        while self
            .samples
            .get(1)
            .is_some_and(|&(t, _)| now.saturating_duration_since(t) > HISTORY_SPAN)
        {
            self.samples.pop_front();
        }
        self.samples.push_back((now, sample));
    }

    /// How fast the path has gone over its last moments, m/s; 0 without enough of it.
    pub(crate) fn speed(&self, now: Instant) -> f32 {
        let start = self
            .samples
            .iter()
            .rposition(|&(t, _)| now.saturating_duration_since(t) >= SPEED_SPAN)
            .unwrap_or(0);
        let (Some(&(first_at, _)), Some(&(last_at, _))) = (self.samples.get(start), self.samples.back()) else {
            return 0.0;
        };
        let dt = last_at.saturating_duration_since(first_at).as_secs_f32();
        if dt <= 0.0 {
            return 0.0;
        }
        // The way walked, not the way from end to end: a body that turned back has not stood still.
        let walked: f32 = self
            .samples
            .iter()
            .skip(start)
            .zip(self.samples.iter().skip(start + 1))
            .map(|(&(_, a), &(_, b))| {
                let (a, b) = (a.pos(), b.pos());
                dist2_segments(a, a, b, b).sqrt()
            })
            .sum();
        walked / dt
    }

    /// A warp or a new life at `now`: the path does not lead here, and where it went before is no longer known.
    pub(crate) fn restart(&mut self, now: Instant) {
        self.samples.clear();
        self.restarted = Some(now);
    }

    /// Where the path stood at `when`: straight between samples, and past the newest straight on as it was going, as a
    /// client's copy of the body does between frames. None with no samples at all.
    pub(crate) fn at(&self, when: Instant) -> Option<S> {
        let &(newest_at, newest) = self.samples.back()?;
        if when >= newest_at {
            let ahead = when
                .saturating_duration_since(newest_at)
                .min(HISTORY_COAST)
                .as_secs_f32();
            let before = self
                .samples
                .iter()
                .rev()
                .find(|&&(t, _)| newest_at.saturating_duration_since(t) >= PATH_SPEED_MIN_SPAN);
            return Some(before.map_or(newest, |&(t, p)| {
                let rate = ahead / newest_at.saturating_duration_since(t).as_secs_f32();
                p.toward(&newest, 1.0 + rate)
            }));
        }
        let after = self.samples.iter().position(|&(t, _)| t >= when)?;
        if after == 0 {
            return Some(self.samples[0].1);
        }
        let ((from_at, from), (to_at, to)) = (self.samples[after - 1], self.samples[after]);
        let span = to_at.saturating_duration_since(from_at).as_secs_f32();
        let part = when.saturating_duration_since(from_at).as_secs_f32() / span;
        Some(from.toward(&to, part))
    }

    /// The least distance between the segment `start`-`end` and the path walked within `from..=to` alone, cut where the
    /// body stood at both ends (held at the oldest and newest samples), or `standing` with no samples. None when all of
    /// `from..=to` came before the path restarted: where the body was then is not known.
    pub(crate) fn distance_to_ray_within(
        &self,
        start: [f32; 3],
        end: [f32; 3],
        from: Instant,
        to: Instant,
        standing: [f32; 3],
    ) -> Option<f32> {
        let from = match self.restarted {
            Some(restarted) if to < restarted => return None,
            Some(restarted) => from.max(restarted),
            None => from,
        };
        if self.samples.is_empty() {
            return Some(dist2_segments(standing, standing, start, end).sqrt());
        }
        let stood = |when: Instant| match self.samples.back() {
            Some(&(newest_at, newest)) if when >= newest_at => Some(newest),
            _ => self.at(when),
        };
        let mut path = vec![stood(from)?.pos()];
        path.extend(
            self.samples
                .iter()
                .filter(|&&(t, _)| t > from && t < to)
                .map(|&(_, p)| p.pos()),
        );
        path.push(stood(to.max(from))?.pos());
        path.windows(2)
            .map(|w| dist2_segments(w[0], w[1], start, end))
            .fold(None, |best: Option<f32>, d| Some(best.map_or(d, |b| b.min(d))))
            .map(f32::sqrt)
    }

    /// The least distance between the segment `start`-`end` and the path walked within `from..=to`, joined up with the
    /// nearest samples outside it; None with no samples at all.
    pub(crate) fn distance_to_ray(&self, start: [f32; 3], end: [f32; 3], from: Instant, to: Instant) -> Option<f32> {
        let first = self.samples.iter().rposition(|&(t, _)| t <= from).unwrap_or(0);
        let last = self
            .samples
            .iter()
            .position(|&(t, _)| t >= to)
            .unwrap_or_else(|| self.samples.len().saturating_sub(1));
        let path: Vec<[f32; 3]> = self
            .samples
            .iter()
            .skip(first)
            .take(last + 1 - first.min(last))
            .map(|&(_, p)| p.pos())
            .collect();
        match path.as_slice() {
            [] => None,
            [only] => Some(dist2_segments(*only, *only, start, end).sqrt()),
            path => path
                .windows(2)
                .map(|w| dist2_segments(w[0], w[1], start, end))
                .fold(None, |best: Option<f32>, d| Some(best.map_or(d, |b| b.min(d))))
                .map(f32::sqrt),
        }
    }
}

/// How fast a body's accepted positions have gone over the last moments, for what is copied too often to hold a history.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct PathSpeed {
    anchor: Option<([f32; 3], Instant)>,
    speed: f32,
    last: Option<Instant>,
    // A whole span has been measured: until then the speed is the one so far.
    measured: bool,
}

impl PathSpeed {
    pub(crate) fn push(&mut self, pos: [f32; 3], now: Instant) {
        self.last = Some(now);
        let Some((from, at)) = self.anchor else {
            self.anchor = Some((pos, now));
            return;
        };
        let dt = now.saturating_duration_since(at);
        if dt >= SPEED_SPAN {
            self.speed = dist2_segments(from, from, pos, pos).sqrt() / dt.as_secs_f32();
            self.anchor = Some((pos, now));
            self.measured = true;
        } else if !self.measured && dt >= PATH_SPEED_MIN_SPAN {
            self.speed = dist2_segments(from, from, pos, pos).sqrt() / dt.as_secs_f32();
        }
    }

    /// m/s; 0 once its frames have stopped.
    pub(crate) fn speed(&self, now: Instant) -> f32 {
        if self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) <= PATH_SPEED_FRESH)
        {
            self.speed
        } else {
            0.0
        }
    }

    /// A warp or another controller: the path does not lead here.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// The squared least distance between segments `p1`-`q1` and `p2`-`q2`.
pub(crate) fn dist2_segments(p1: [f32; 3], q1: [f32; 3], p2: [f32; 3], q2: [f32; 3]) -> f32 {
    let (d1, d2, r) = (sub(q1, p1), sub(q2, p2), sub(p1, p2));
    let (a, e, f) = (dot(d1, d1), dot(d2, d2), dot(d2, r));
    const EPS: f32 = 1e-6;
    let (s, t) = if a <= EPS && e <= EPS {
        (0.0, 0.0)
    } else if a <= EPS {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dot(d1, r);
        if e <= EPS {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dot(d1, d2);
            let denom = a * e - b * b;
            let s = if denom > EPS {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let t = (b * s + f) / e;
            if t < 0.0 {
                ((-c / a).clamp(0.0, 1.0), 0.0)
            } else if t > 1.0 {
                (((b - c) / a).clamp(0.0, 1.0), 1.0)
            } else {
                (s, t)
            }
        }
    };
    let c1 = [p1[0] + d1[0] * s, p1[1] + d1[1] * s, p1[2] + d1[2] * s];
    let c2 = [p2[0] + d2[0] * t, p2[1] + d2[1] * t, p2[2] + d2[2] * t];
    let d = sub(c1, c2);
    dot(d, d)
}

// How many hits that should have hurt it takes, within HIT_LEDGER_SPAN of each other, and the share of their damage that
// must be gone for them to count as felt. A share and not "any loss": a client can bleed a point now and then.
const GOD_MODE_HITS: u32 = 8;
const GOD_MODE_FELT_SHARE: f32 = 0.1;
const HIT_LEDGER_SPAN: Duration = Duration::from_secs(20);
// A loss this long before the first hit had another cause. A hit's own loss can come first: its victim's frames do not
// wait for the shooter's claim.
const LOSS_LEAD: Duration = Duration::from_secs(3);
// Losses before the first hit are kept by the time they came, in slots this long: all of `LOSS_LEAD` is always held, and a
// loss older than it by no more than one slot still counts.
const LOSS_SLOT: Duration = Duration::from_millis(250);
const LOSS_SLOTS: usize = (LOSS_LEAD.as_millis() / LOSS_SLOT.as_millis()) as usize + 1;

/// Hits a body should have felt against what it lost.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct HitLedger {
    hits: u32,
    expected: f32,
    lost: f32,
    // What it lost before its first hit, newest slot first, and when the newest began; it joins `lost` at that hit.
    lead: [f32; LOSS_SLOTS],
    lead_at: Option<Instant>,
    last_hit: Option<Instant>,
    // Full, and to be judged from then on: what it lost by then can still be on its way.
    due: Option<Instant>,
    // Who landed them, for a mode that wants more than one witness: a lone shooter can fire through a wall the victim's
    // copy does stop, and frame it.
    shooters: [Option<u32>; GOD_MODE_HITS as usize],
}

/// A body that does not feel what hits it: `hits` that should have taken `expected` and took `lost`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Unfelt {
    pub hits: u32,
    pub expected: f32,
    pub lost: f32,
    pub shooters: u32,
}

impl HitLedger {
    fn expire(&mut self, now: Instant) {
        if self
            .last_hit
            .is_some_and(|t| now.saturating_duration_since(t) > HIT_LEDGER_SPAN)
        {
            *self = Self::default();
        }
    }

    fn advance_lead(&mut self, now: Instant) {
        let Some(at) = self.lead_at else {
            self.lead_at = Some(now);
            return;
        };
        let slots = now.saturating_duration_since(at).as_millis() / LOSS_SLOT.as_millis();
        let shift = usize::try_from(slots).map_or(LOSS_SLOTS, |slots| slots.min(LOSS_SLOTS));
        self.lead.rotate_right(shift);
        self.lead[..shift].fill(0.0);
        self.lead_at = Some(at + LOSS_SLOT * u32::try_from(slots).unwrap_or(0));
    }

    fn take_recent_lead(&mut self, now: Instant) -> f32 {
        self.advance_lead(now);
        self.lead_at = None;
        std::mem::take(&mut self.lead).iter().sum()
    }

    /// A hit of `damage` by `shooter` that this body's own copy should have felt; `wait` is how long its loss can take to
    /// show here. Hits past a full ledger add nothing: what they took still counts.
    pub(crate) fn hit(&mut self, shooter: u32, damage: f32, wait: Duration, now: Instant) {
        self.expire(now);
        if self.due.is_some() {
            return;
        }
        if self.hits == 0 {
            self.lost += self.take_recent_lead(now);
        }
        self.hits += 1;
        self.expected += damage;
        self.last_hit = Some(now);
        if !self.shooters.contains(&Some(shooter))
            && let Some(free) = self.shooters.iter_mut().find(|s| s.is_none())
        {
            *free = Some(shooter);
        }
        if self.hits >= GOD_MODE_HITS {
            self.due = Some(now + wait);
        }
    }

    /// Judges a full ledger once its wait is over.
    pub(crate) fn verdict(&mut self, now: Instant) -> Option<Unfelt> {
        if self.due.is_none_or(|due| now < due) {
            return None;
        }
        let unfelt = self.lost < self.expected * GOD_MODE_FELT_SHARE;
        let result = unfelt.then_some(Unfelt {
            hits: self.hits,
            expected: self.expected,
            lost: self.lost,
            shooters: self.shooters.iter().flatten().count() as u32,
        });
        *self = Self::default();
        result
    }

    /// The body lost `amount` of its vitals.
    pub(crate) fn lost(&mut self, amount: f32, now: Instant) {
        if self.hits > 0 {
            self.lost += amount;
            return;
        }
        self.advance_lead(now);
        self.lead[0] += amount;
    }

    /// Nothing that came before counts for this body: a new life, a warp.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOOT: MoveLimits = MoveLimits {
        speed: 10.0,
        burst: 15.0,
        rise_speed: 7.0,
        rise_burst: 8.0,
    };

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    // Runs a body along +x at `speed` m/s for `ms`, a frame every `step` ms; returns the last outcome.
    fn run(c: &mut MoveCheck, base: Instant, speed: f32, ms: u64, step: u64) -> Moved {
        let mut out = None;
        let mut t = step;
        while t <= ms {
            let claim = [speed * t as f32 / 1000.0, 0.0, 0.0];
            out = Some(c.step(claim, true, &FOOT, 0.0, at(base, t)));
            t += step;
        }
        out.expect("at least one frame")
    }

    #[test]
    fn a_body_at_the_limit_moves_as_it_claims() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0; 3], base);
        let last = run(&mut c, base, 10.0, 5000, 16);
        assert_eq!(last.overrun, 0.0);
    }

    #[test]
    fn a_body_over_the_limit_is_held_to_it_on_average() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0; 3], base);
        let last = run(&mut c, base, 30.0, 10000, 16);
        // 10 s at 10 m/s, and the burst is spent at the start.
        assert!(last.pos[0] <= 10.0 * 10.0 + FOOT.burst, "{}", last.pos[0]);
        assert!(last.overrun > 100.0, "{}", last.overrun);
    }

    #[test]
    fn clients_that_take_turns_with_a_body_get_one_burst_between_them() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0; 3], base);
        for i in 1..=20 {
            let now = at(base, i * 500);
            c.hand_over(c.pos(), now);
            c.step([1000.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, i * 500 + 16));
        }
        assert!(c.pos()[0] <= 10.0 * 10.0 + FOOT.burst, "{}", c.pos()[0]);
    }

    #[test]
    fn a_teleport_is_cut_back_and_the_body_follows_at_the_limit() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0; 3], base);
        let far = [1000.0, 0.0, 0.0];
        let first = c.step(far, true, &FOOT, 0.0, at(base, 16));
        assert!(first.pos[0] < FOOT.burst + 1.0, "{}", first.pos[0]);
        assert!(first.overrun > 900.0);
        let later = c.step(far, true, &FOOT, 0.0, at(base, 1016));
        assert!((later.pos[0] - first.pos[0] - 10.0).abs() < 0.01, "{}", later.pos[0]);
    }

    #[test]
    fn a_stall_spends_its_own_time_only() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0; 3], base);
        // Two seconds without a frame, then the frames of those seconds at once.
        let stalled = at(base, 2000);
        for i in 1..=20u32 {
            let claim = [i as f32, 0.0, 0.0];
            assert_eq!(c.step(claim, true, &FOOT, 0.0, stalled).overrun, 0.0, "frame {i}");
        }
        // A cheat that stalls gains what it could have walked, not more.
        let mut c = MoveCheck::new([0.0; 3], base);
        assert!(c.step([100.0, 0.0, 0.0], true, &FOOT, 0.0, stalled).overrun > 60.0);
    }

    #[test]
    fn a_kick_counts_from_when_it_came() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0; 3], base);
        let late = at(base, 10_000);
        c.kick(60.0, late);
        assert!(
            c.step([600.0, 0.0, 0.0], true, &FOOT, 0.0, late).overrun > 400.0,
            "the silence before it is not thrown"
        );
        let mut c = MoveCheck::new([0.0; 3], base);
        c.kick(60.0, base);
        assert_eq!(run(&mut c, base, 50.0, 1000, 16).overrun, 0.0, "the time after it is");
    }

    #[test]
    fn a_throw_up_and_across_pays_for_its_path_not_for_each_way() {
        let base = Instant::now();
        // 200 m/s for 3 s, a frame every 100 ms; `per_axis`: the speed shown across and up each.
        let flight = |per_axis: f32| {
            let mut c = MoveCheck::new([0.0; 3], base);
            c.step([0.0; 3], true, &FOOT, 0.0, at(base, 16));
            c.throw(200.0, at(base, 16), at(base, 16), at(base, 16));
            let mut worst = 0.0f32;
            for i in 1..=30u64 {
                let d = per_axis * i as f32 / 10.0;
                let m = c.step([d, 0.0, d], true, &FOOT, 0.0, at(base, 16 + 100 * i));
                worst = worst.max(m.overrun).max(m.overrise);
            }
            worst
        };
        assert_eq!(flight(200.0 / 2f32.sqrt()), 0.0, "at 45 degrees");
        assert!(flight(200.0) > 10.0, "faster than it");
    }

    #[test]
    fn a_throw_lets_the_body_take_its_path_whenever_it_came_in_its_window() {
        let base = Instant::now();
        // Applied at once, its frames lost for 2 s: one frame shows it all.
        let mut c = MoveCheck::new([0.0; 3], base);
        c.step([0.0; 3], true, &FOOT, 0.0, at(base, 16));
        c.throw(60.0, base, at(base, 2000), at(base, 2000));
        assert_eq!(
            c.step([100.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 2000)).overrun,
            0.0,
            "frames lost"
        );

        // Delivered late: still frames until it came, then its speed.
        let mut c = MoveCheck::new([0.0; 3], base);
        c.throw(60.0, base, at(base, 5000), base);
        for t in (100..=5000).step_by(100) {
            c.step([0.0; 3], true, &FOOT, 0.0, at(base, t));
        }
        let mut last = 0.0;
        for t in (5016..=6000).step_by(16) {
            let x = 50.0 * (t - 5000) as f32 / 1000.0;
            last = c.step([x, 0.0, 0.0], true, &FOOT, 0.0, at(base, t)).overrun;
        }
        assert_eq!(last, 0.0, "delivered late");

        // Applied most of a second after its ack (latest: the ack plus that second), then flying the whole throw.
        let mut c = MoveCheck::new([0.0; 3], base);
        c.throw(60.0, base, at(base, 2000), base);
        for t in (100..=1900).step_by(100) {
            c.step([0.0; 3], true, &FOOT, 0.0, at(base, t));
        }
        let mut last = 0.0;
        for t in (1916..=5900).step_by(16) {
            let x = 50.0 * (t - 1900) as f32 / 1000.0;
            last = c.step([x, 0.0, 0.0], true, &FOOT, 0.0, at(base, t)).overrun;
        }
        assert_eq!(last, 0.0, "applied late in its window");

        // Frames a moment apart take no more than its speed covers in that moment.
        let mut c = MoveCheck::new([0.0; 3], base);
        c.step([0.0; 3], true, &FOOT, 0.0, at(base, 16));
        c.throw(100.0, at(base, 16), at(base, 16), at(base, 16));
        let mut last = 0.0;
        for i in 1..=16u64 {
            last = c
                .step([25.0 * i as f32, 0.0, 0.0], true, &FOOT, 0.0, at(base, 16 + i))
                .overrun;
        }
        assert!(last > 300.0, "{last}");

        // A stall gains no more than the path of one throw.
        let mut c = MoveCheck::new([0.0; 3], base);
        c.throw(60.0, base, at(base, 10_000), at(base, 10_000));
        assert!(c.step([600.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 10_000)).overrun > 200.0);
        // Nor once it is over.
        let over = |thrown: bool| {
            let mut c = MoveCheck::new([0.0; 3], base);
            if thrown {
                c.throw(60.0, base, base, base);
            }
            c.step([0.0; 3], true, &FOOT, 0.0, at(base, 5000));
            c.step([400.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 5100)).overrun
        };
        assert_eq!(over(true), over(false));
        // Nor does one that is over add to the next.
        let merged = |first: bool| {
            let mut c = MoveCheck::new([0.0; 3], base);
            if first {
                c.throw(60.0, base, base, base);
            }
            c.step([0.0; 3], true, &FOOT, 0.0, at(base, 16));
            c.throw(60.0, at(base, 9000), at(base, 10_000), at(base, 10_000));
            c.step([1000.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 10_000)).overrun
        };
        assert_eq!(merged(true), merged(false));

        // A later, faster throw starts at its own moment, not at an earlier, slower one's.
        let mut c = MoveCheck::new([0.0; 3], base);
        c.throw(1.0, base, base, base);
        c.step([0.0; 3], true, &FOOT, 0.0, at(base, 3000));
        c.throw(100.0, at(base, 3000), at(base, 3000), at(base, 3000));
        assert!(c.step([200.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 3016)).overrun > 100.0);

        // Throws applied in one tick: the last one's speed is the body's, they do not add up.
        let one_tick = |claim: f32| {
            let mut c = MoveCheck::new([0.0; 3], base);
            c.step([0.0; 3], true, &FOOT, 0.0, at(base, 16));
            for _ in 0..THROW_SLOTS {
                c.throw(100.0, at(base, 16), at(base, 16), at(base, 16));
            }
            c.step([claim, 0.0, 0.0], true, &FOOT, 0.0, at(base, 4016)).overrun
        };
        assert_eq!(one_tick(400.0), 0.0);
        assert!(one_tick(800.0) > 300.0);
    }

    #[test]
    fn a_throw_overwritten_before_the_echo_counts_only_until_the_frame_that_echoes_it() {
        let base = Instant::now();
        let echoed = at(base, 1000);
        // 100 m/s, then 0, echoed together after 1 s; `moved`: where the echoed frame shows the body.
        let overwritten = |moved: f32| {
            let mut c = MoveCheck::new([0.0; 3], base);
            c.step([0.0; 3], true, &FOOT, 0.0, at(base, 16));
            c.throw(100.0, base, echoed, echoed);
            c.throw(0.0, base, echoed, echoed);
            let shown = c.step([moved, 0.0, 0.0], true, &FOOT, 0.0, echoed).overrun;
            (
                shown,
                c.step([moved + 90.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 3000))
                    .overrun,
            )
        };
        assert_eq!(overwritten(90.0).0, 0.0, "the frames before the echo were lost");
        assert!(overwritten(0.0).1 > 40.0, "what it did not take by the echo is gone");
        assert!(overwritten(90.0).1 > 40.0);
        // Applied in one tick: the fast one is gone at once.
        let mut c = MoveCheck::new([0.0; 3], base);
        c.throw(100.0, base, base, base);
        c.throw(0.0, base, base, base);
        assert!(c.step([90.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 2000)).overrun > 40.0);
    }

    #[test]
    fn a_long_silence_credits_no_more_than_a_stall() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0; 3], base);
        let moved = c.step([1000.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 3_600_000));
        assert!(moved.pos[0] <= FOOT.burst + 10.0 * FOOT.speed, "{}", moved.pos[0]);
    }

    #[test]
    fn a_fall_is_free_and_a_climb_is_not() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0, 0.0, 500.0], base);
        let fell = c.step([0.0, 0.0, 10.0], true, &FOOT, 0.0, at(base, 16));
        assert_eq!((fell.pos[2], fell.overrise), (10.0, 0.0));
        let rose = c.step([0.0, 0.0, 500.0], true, &FOOT, 0.0, at(base, 32));
        assert!(rose.overrise > 480.0);
        assert!(rose.pos[2] <= 10.0 + FOOT.rise_burst + 0.5);
    }

    #[test]
    fn a_carrier_and_a_kick_lift_the_limit_for_as_long_as_they_last() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0; 3], base);
        let mut x = 0.0;
        for i in 1..=300u64 {
            x += 40.0 * 0.016;
            assert_eq!(
                c.step([x, 0.0, 0.0], true, &FOOT, 40.0, at(base, i * 16)).overrun,
                0.0,
                "{i}"
            );
        }
        let mut c = MoveCheck::new([0.0; 3], base);
        c.kick(40.0, base);
        assert_eq!(c.step([20.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 500)).overrun, 0.0);
        // Gone after the fade: only the plain limit and the burst left.
        let later = at(base, 500) + CARRY_FADE + Duration::from_secs(1);
        assert!(c.step([500.0, 0.0, 0.0], true, &FOOT, 0.0, later).overrun > 400.0);
    }

    #[test]
    fn a_carrier_way_the_body_did_not_take_is_not_kept() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0; 3], base);
        // After a stall, one frame names a carrier at 100 m/s but stays put; the next names none and runs off.
        assert_eq!(c.step([0.0; 3], true, &FOOT, 100.0, at(base, 2000)).overrun, 0.0);
        c.kick(100.0, at(base, 2000));
        // The burst, the stall's 2 s on foot and the kick's 20 ms: the carrier's 100 m stayed with it.
        let moved = c.step([60.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 2020));
        assert!(moved.overrun > 20.0, "{}", moved.overrun);
    }

    #[test]
    fn frames_from_before_a_warp_count_for_nothing_until_it_lands() {
        let base = Instant::now();
        let mut c = MoveCheck::new([0.0; 3], base);
        let to = [3000.0, 3000.0, 20.0];
        c.warp(to, base);
        // Still the old place, for as long as the client streams the new one: no overrun, the warp's target stands.
        let old = c.step([1.0, 0.0, 0.0], true, &FOOT, 0.0, at(base, 5000));
        assert_eq!((old.pos, old.overrun), (to, 0.0));
        // Landed, a little off the target: taken as it is.
        let landed = c.step([3001.0, 3001.0, 18.0], true, &FOOT, 0.0, at(base, 6000));
        assert_eq!((landed.pos, landed.overrun), ([3001.0, 3001.0, 18.0], 0.0));
        // A warp the client never takes ends at its deadline, and the old place is an overrun.
        let mut c = MoveCheck::new([0.0; 3], base);
        c.warp(to, base);
        let late = base + WARP_DEADLINE + Duration::from_secs(1);
        assert!(c.step([0.0; 3], true, &FOOT, 0.0, late).overrun > 1000.0);
    }

    #[test]
    fn the_ray_is_judged_against_the_path_in_its_window() {
        let base = Instant::now();
        let mut h = PositionHistory::default();
        for i in 0..=100u64 {
            h.push([i as f32, 0.0, 0.0], at(base, i * 25));
        }
        // The ray crosses x = 50, which the player passed at 1250 ms.
        let (a, b) = ([50.0, -10.0, 0.0], [50.0, 10.0, 0.0]);
        let d = h.distance_to_ray(a, b, at(base, 1200), at(base, 1300)).unwrap();
        assert!(d < 0.01, "{d}");
        // A moment later the player is ten meters past it.
        let d = h.distance_to_ray(a, b, at(base, 1500), at(base, 1600)).unwrap();
        assert!((9.0..=10.5).contains(&d), "{d}");
        assert_eq!(PositionHistory::default().distance_to_ray(a, b, base, base), None);
    }

    #[test]
    fn a_restarted_path_knows_nothing_from_before_its_restart() {
        let base = Instant::now();
        let mut h = PositionHistory::default();
        h.push([0.0; 3], base);
        h.push([10.0, 0.0, 0.0], at(base, 100));
        h.restart(at(base, 200));
        let there = [100.0, 0.0, 0.0];
        assert_eq!(
            h.distance_to_ray_within(there, there, base, at(base, 150), there),
            None,
            "over before the warp, wherever the body stands now"
        );
        h.push(there, at(base, 250));
        let near = |p: [f32; 3]| h.distance_to_ray_within(p, p, at(base, 50), at(base, 300), there);
        assert!(near(there).is_some_and(|d| d < 0.01), "across the warp: where it went");
        assert!(
            near([5.0, 0.0, 0.0]).is_some_and(|d| d > 90.0),
            "nor where it was before"
        );
    }

    #[test]
    fn the_path_is_read_back_at_a_moment() {
        let base = Instant::now();
        assert_eq!(PositionHistory::default().at(base), None);
        let mut h = PositionHistory::default();
        h.push([0.0; 3], base);
        h.push([10.0, 0.0, 0.0], at(base, 100));
        h.push([20.0, 0.0, 0.0], at(base, 200));
        let x = |ms: u64| h.at(at(base, ms)).unwrap()[0];
        // Between samples, on a straight line.
        assert!((x(150) - 15.0).abs() < 0.01, "{}", x(150));
        // Older than the path: where it starts.
        assert_eq!(
            h.at(base.checked_sub(Duration::from_secs(1)).unwrap_or(base)).unwrap()[0],
            0.0
        );
        // Past the newest frame it goes on as it was going, for the coast and no further.
        assert!((x(250) - 25.0).abs() < 0.01, "{}", x(250));
        assert!((x(350) - 35.0).abs() < 0.01, "{}", x(350));
        assert!((x(5000) - 35.0).abs() < 0.01, "{}", x(5000));
    }

    #[test]
    fn a_lone_sample_does_not_coast() {
        let base = Instant::now();
        let mut h = PositionHistory::default();
        h.push([3.0, 0.0, 0.0], base);
        assert_eq!(h.at(at(base, 100)), Some([3.0, 0.0, 0.0]));
    }

    #[test]
    fn a_pose_turns_the_shorter_way_between_frames_and_holds_its_turn_past_the_newest() {
        let base = Instant::now();
        let yawed = |yaw: f32| [0.0, 0.0, (yaw / 2.0).sin(), (yaw / 2.0).cos()];
        let mut h = PoseHistory::default();
        h.push(
            Pose {
                pos: [0.0; 3],
                rot: yawed(0.0),
            },
            base,
        );
        // The same turn of 1 rad, written the other way round.
        h.push(
            Pose {
                pos: [10.0, 0.0, 0.0],
                rot: yawed(1.0).map(|c| -c),
            },
            at(base, 100),
        );
        let dot = |a: [f32; 4], b: [f32; 4]| (0..4).map(|i| a[i] * b[i]).sum::<f32>().abs();
        let mid = h.at(at(base, 50)).expect("between frames");
        assert!((mid.pos[0] - 5.0).abs() < 1e-3, "{mid:?}");
        assert!(dot(mid.rot, yawed(0.5)) > 0.9999, "{mid:?}");
        let ahead = h.at(at(base, 150)).expect("past the newest");
        assert!((ahead.pos[0] - 15.0).abs() < 1e-3, "{ahead:?}");
        assert!(dot(ahead.rot, yawed(1.0)) > 0.9999, "{ahead:?}");
    }

    #[test]
    fn the_history_forgets_past_its_span() {
        let base = Instant::now();
        let mut h = PositionHistory::default();
        h.push([0.0; 3], base);
        h.push([1.0, 0.0, 0.0], base + Duration::from_millis(100));
        h.push([2.0, 0.0, 0.0], base + HISTORY_SPAN + Duration::from_secs(1));
        assert_eq!(h.samples.len(), 2);
    }

    #[test]
    fn a_silence_longer_than_the_span_keeps_where_the_path_came_from() {
        let base = Instant::now();
        let mut h = PositionHistory::default();
        h.push([50.0, 0.0, 0.0], base);
        let later = base + HISTORY_SPAN + Duration::from_secs(1);
        h.push([500.0, 0.0, 0.0], later);
        let d = h.distance_to_ray([50.0, -10.0, 0.0], [50.0, 10.0, 0.0], at(base, 1000), at(base, 1500));
        assert!(d.is_some_and(|d| d < 0.01), "{d:?}");
    }

    #[test]
    fn frames_faster_than_the_spacing_keep_the_path() {
        let base = Instant::now();
        let mut h = PositionHistory::default();
        for i in 0..=100u64 {
            h.push([i as f32, 0.0, 0.0], at(base, i * 10));
        }
        assert!((45..=55).contains(&h.samples.len()), "{}", h.samples.len());
        // The ray crosses x = 50, passed half a second ago: the path still knows it.
        let d = h.distance_to_ray([50.0, -10.0, 0.0], [50.0, 10.0, 0.0], at(base, 450), at(base, 550));
        assert!(d.is_some_and(|d| d < 0.01), "{d:?}");
        assert!((h.speed(at(base, 1000)) - 100.0).abs() < 10.0);
    }

    #[test]
    fn a_body_that_turns_back_has_not_stood_still() {
        let base = Instant::now();
        let mut h = PositionHistory::default();
        for i in 0..=30u64 {
            let x = if i % 10 < 5 {
                (i % 10) as f32
            } else {
                10.0 - (i % 10) as f32
            };
            h.push([x, 0.0, 0.0], at(base, i * 25));
        }
        assert!(h.speed(at(base, 750)) > 30.0, "{}", h.speed(at(base, 750)));
    }

    #[test]
    fn a_path_speed_needs_no_whole_span_to_show_a_start() {
        let base = Instant::now();
        let mut p = PathSpeed::default();
        p.push([0.0; 3], base);
        p.push([0.1, 0.0, 0.0], at(base, 1));
        assert_eq!(p.speed(at(base, 1)), 0.0, "a burst says nothing");
        p.push([2.5, 0.0, 0.0], at(base, 100));
        assert!(
            (p.speed(at(base, 100)) - 25.0).abs() < 0.1,
            "{}",
            p.speed(at(base, 100))
        );
    }

    #[test]
    fn a_path_speed_shows_the_path_and_ends_with_its_frames() {
        let base = Instant::now();
        let mut p = PathSpeed::default();
        for i in 0..=50u64 {
            p.push([i as f32 * 0.5, 0.0, 0.0], at(base, i * 20));
        }
        assert!(
            (p.speed(at(base, 1000)) - 25.0).abs() < 1.0,
            "{}",
            p.speed(at(base, 1000))
        );
        assert_eq!(p.speed(at(base, 3000)), 0.0);
    }

    #[test]
    fn segments_measure_their_closest_points() {
        let d = |a, b, c, e| dist2_segments(a, b, c, e).sqrt();
        let o = [0.0; 3];
        assert!((d(o, [1.0, 0.0, 0.0], [0.5, 2.0, 0.0], [0.5, 1.0, 0.0]) - 1.0).abs() < 1e-5);
        assert!(d(o, [2.0, 0.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0]) < 1e-5);
        assert!((d(o, o, [3.0, 0.0, 0.0], [3.0, 0.0, 0.0]) - 3.0).abs() < 1e-5);
    }

    fn hit_times(l: &mut HitLedger, n: u32, wait: Duration, now: Instant) {
        for _ in 0..n {
            l.hit(1, 25.0, wait, now);
        }
    }

    #[test]
    fn hits_that_take_nothing_flag_and_hits_that_hurt_do_not() {
        let base = Instant::now();
        let mut l = HitLedger::default();
        hit_times(&mut l, GOD_MODE_HITS - 1, Duration::ZERO, base);
        assert_eq!(l.verdict(base), None);
        l.hit(2, 25.0, Duration::ZERO, base);
        let flag = l.verdict(base).expect("flagged");
        assert_eq!((flag.hits, flag.shooters), (GOD_MODE_HITS, 2));
        // One hit in eight was felt in full: not enough to prove anything.
        let mut l = HitLedger::default();
        l.lost(25.0, base);
        hit_times(&mut l, GOD_MODE_HITS, Duration::ZERO, base);
        assert_eq!(l.verdict(base), None);
        // Hits spread beyond the span start over.
        let mut l = HitLedger::default();
        for i in 0..GOD_MODE_HITS * 2 {
            let now = base + HIT_LEDGER_SPAN * 2 * i;
            l.hit(1, 25.0, Duration::ZERO, now);
            assert_eq!(l.verdict(now), None);
        }
    }

    #[test]
    fn every_shooter_of_a_full_ledger_counts_as_a_witness() {
        let base = Instant::now();
        let mut l = HitLedger::default();
        for shooter in 0..GOD_MODE_HITS {
            l.hit(shooter, 25.0, Duration::ZERO, base);
        }
        assert_eq!(l.verdict(base).expect("flagged").shooters, GOD_MODE_HITS);
    }

    #[test]
    fn a_full_ledger_waits_for_the_loss_on_its_way() {
        let base = Instant::now();
        let wait = Duration::from_millis(450);
        let mut l = HitLedger::default();
        hit_times(&mut l, GOD_MODE_HITS * 4, wait, base);
        assert_eq!(l.verdict(base), None);
        l.lost(25.0, at(base, 300));
        assert_eq!(l.verdict(at(base, 450)), None, "what the first hits took shows in time");
        // Nothing shows by then: the hits past the first eight do not change that.
        let mut l = HitLedger::default();
        hit_times(&mut l, GOD_MODE_HITS * 4, wait, base);
        assert_eq!(l.verdict(at(base, 450)).expect("flagged").hits, GOD_MODE_HITS);
    }

    #[test]
    fn a_fresh_loss_outlives_an_old_one_before_the_first_hit() {
        let base = Instant::now();
        let mut l = HitLedger::default();
        l.lost(1.0, base);
        l.lost(200.0, at(base, 2000));
        let later = at(base, 3500);
        hit_times(&mut l, GOD_MODE_HITS, Duration::ZERO, later);
        assert_eq!(l.verdict(later), None, "the second loss is theirs");
        // The old one does not come along with it.
        let mut l = HitLedger::default();
        l.lost(200.0, base);
        l.lost(1.0, at(base, 2000));
        hit_times(&mut l, GOD_MODE_HITS, Duration::ZERO, later);
        assert!(l.verdict(later).is_some());
        // Losses in a steady stream keep the whole lead, and no more.
        let mut l = HitLedger::default();
        for i in 0..=100u64 {
            l.lost(1.0, at(base, i * 100));
        }
        let now = at(base, 10_000);
        let kept = l.take_recent_lead(now);
        assert!((30.0..=33.0).contains(&kept), "{kept}");
    }

    #[test]
    fn a_small_loss_does_not_carry_an_old_one_along() {
        let base = Instant::now();
        let later = at(base, 3900);
        let mut l = HitLedger::default();
        l.lost(100.0, base);
        l.lost(1.0, at(base, 999));
        hit_times(&mut l, GOD_MODE_HITS, Duration::ZERO, later);
        assert_eq!(l.verdict(later).expect("flagged").lost, 1.0);
    }

    #[test]
    fn the_lead_holds_its_whole_span_and_one_slot_more_at_most() {
        let base = Instant::now();
        let kept = |ms: u64| {
            let mut l = HitLedger::default();
            l.lost(1.0, base);
            l.take_recent_lead(at(base, ms))
        };
        assert_eq!(kept(0), 1.0);
        assert_eq!(kept(3000), 1.0);
        assert_eq!(kept(3249), 1.0);
        assert_eq!(kept(3250), 0.0);
        assert_eq!(kept(3_600_000), 0.0);
    }

    #[test]
    fn a_loss_long_before_the_first_hit_does_not_pay_for_it() {
        let base = Instant::now();
        let mut l = HitLedger::default();
        l.lost(90.0, base);
        let later = base + LOSS_LEAD + Duration::from_secs(1);
        hit_times(&mut l, GOD_MODE_HITS, Duration::ZERO, later);
        assert!(l.verdict(later).is_some());
        // The same loss just before its hits is theirs.
        let mut l = HitLedger::default();
        l.lost(90.0, base);
        hit_times(&mut l, GOD_MODE_HITS, Duration::ZERO, at(base, 200));
        assert_eq!(l.verdict(at(base, 200)), None);
    }
}
