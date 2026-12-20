//! Idle time: how long since a player's input last changed, judged from its accepted frames.

use std::time::{Duration, Instant};

/// How far a body that moves itself goes horizontally from where the last change left it before the move counts, m.
/// Waves, stance animations and small pushes stay under it.
const MOVE_REACH: f32 = 2.0;
/// How far the camera turns from where the last change left it before the turn counts: the cosine of 5°.
const TURN_COS: f32 = 0.996_194_7;
/// How long after its client has a server command that moved, seated, threw or turned the body, changed what its camera
/// shows or froze or thawed it, what the command changed is no input: the camera swings after it, and frames sent before
/// it may still arrive.
pub(crate) const INPUT_SETTLE: Duration = Duration::from_secs(2);

/// What a frame the player controls says of its input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct InputSample {
    /// Its keys; None while the server ignores them (frozen).
    pub keys: Option<u32>,
    /// Its own camera's front, unit length; None while the camera follows a seat or is not the player's own.
    pub camera: Option<[f32; 3]>,
    /// Where it moves itself to: its body on foot, the vehicle it drives; None as a passenger, on a carrier, frozen or
    /// held by a server move.
    pub pos: Option<[f32; 3]>,
}

/// What the player's reliable lane holds when a frame arrives: the last event sent, and which are acked.
pub(super) struct Lane<F: Fn(u32) -> bool> {
    pub sent: u32,
    pub acked: F,
}

/// A wait for the client to have a server command, and `INPUT_SETTLE` more.
#[derive(Debug, Clone, Copy, Default)]
enum Fence {
    #[default]
    Open,
    /// Closes once the client acks every event sent by the first frame after the command (`upto`): the command is
    /// queued by then, as commands come from calls between packets.
    Queued {
        upto: Option<u32>,
    },
    Until(Instant),
}

impl Fence {
    fn raise(&mut self) {
        *self = Fence::Queued { upto: None };
    }

    fn update<F: Fn(u32) -> bool>(&mut self, lane: &Lane<F>, now: Instant) {
        if let Fence::Queued { upto } = self {
            let upto = *upto.get_or_insert(lane.sent);
            if (lane.acked)(upto) {
                *self = Fence::Until(now + INPUT_SETTLE);
            }
        }
    }

    // The client shows it has the command (it landed a move, it lives the new life): `INPUT_SETTLE` from now, unless a
    // later command is still on its way.
    fn extend(&mut self, now: Instant) {
        match *self {
            Fence::Queued { .. } => {}
            Fence::Open => *self = Fence::Until(now + INPUT_SETTLE),
            Fence::Until(t) => *self = Fence::Until(t.max(now + INPUT_SETTLE)),
        }
    }

    fn holds(&self, now: Instant) -> bool {
        match *self {
            Fence::Open => false,
            Fence::Queued { .. } => true,
            Fence::Until(t) => now < t,
        }
    }
}

/// The moment of the last input change and what that change left to measure the next against.
#[derive(Debug, Clone, Copy)]
pub(super) struct InputWatch {
    changed_at: Instant,
    keys: Option<u32>,
    camera: Option<[f32; 3]>,
    pos: Option<[f32; 3]>,
    // Server commands its client may not have applied yet: to the camera and the position, and to the keys.
    body_fence: Fence,
    keys_fence: Fence,
}

impl InputWatch {
    /// Counts from `now`: a new connection has shown no input yet.
    pub(super) fn new(now: Instant) -> Self {
        Self {
            changed_at: now,
            keys: None,
            camera: None,
            pos: None,
            body_fence: Fence::Open,
            keys_fence: Fence::Open,
        }
    }

    /// Takes one accepted frame: `None` for one that shows no input (paused, dead, before its life is confirmed), which
    /// leaves nothing to measure the next against. A value with nothing to measure against is taken without counting.
    pub(super) fn observe<F: Fn(u32) -> bool>(&mut self, sample: Option<InputSample>, lane: &Lane<F>, now: Instant) {
        let Some(mut s) = sample else {
            (self.keys, self.camera, self.pos) = (None, None, None);
            self.update_fences(lane, now);
            return;
        };
        self.update_fences(lane, now);
        if self.body_fence.holds(now) {
            (s.camera, s.pos) = (None, None);
        }
        if self.keys_fence.holds(now) {
            s.keys = None;
        }
        let pressed = matches!((self.keys, s.keys), (Some(a), Some(b)) if a != b);
        let turned = matches!((self.camera, s.camera), (Some(a), Some(b)) if dot(a, b) < TURN_COS);
        let moved = matches!((self.pos, s.pos), (Some(a), Some(b)) if horizontal(a, b) > MOVE_REACH);
        let changed = pressed || turned || moved;
        if changed {
            self.changed_at = now;
        }
        self.keys = s.keys;
        self.camera = s.camera.map(|c| if changed { c } else { self.camera.unwrap_or(c) });
        self.pos = s.pos.map(|p| if changed { p } else { self.pos.unwrap_or(p) });
    }

    fn update_fences<F: Fn(u32) -> bool>(&mut self, lane: &Lane<F>, now: Instant) {
        self.body_fence.update(lane, now);
        self.keys_fence.update(lane, now);
    }

    /// An input that comes without a frame: the free camera of an edit session moved.
    pub(super) fn note(&mut self, now: Instant) {
        self.changed_at = now;
    }

    /// The server moved, seated, threw or turned the body, or changed what its camera shows: until its client has the
    /// command and `INPUT_SETTLE` after, its camera and position are no input, and then they are measured from where
    /// they settled. The command is queued by the next frame.
    pub(super) fn settle(&mut self) {
        self.body_fence.raise();
        (self.camera, self.pos) = (None, None);
    }

    /// As `settle` for a command its client shows it has by this frame: a move it lands, a life it confirms. Covers a
    /// command its client applies after the ack (a ground warp waits for the ground) or that comes outside the reliable
    /// lane (a respawn).
    pub(super) fn settle_from(&mut self, now: Instant) {
        self.body_fence.extend(now);
        (self.camera, self.pos) = (None, None);
    }

    /// The server froze or thawed the player: its keys are no input until its client has the command and
    /// `INPUT_SETTLE` after, as frames from before it show the keys of the other state.
    pub(super) fn settle_keys(&mut self) {
        self.keys_fence.raise();
        self.keys = None;
    }

    /// The time since the last input change.
    pub(super) fn idle(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.changed_at)
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn horizontal(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
