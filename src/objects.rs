//! Server objects: a model with a transform, moved and attached only by the server. A client gets the nearest ones in
//! its scope and places them itself. See docs/protocol/world.md §ObjectState.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::object_models::{model_breakable, model_reach};
use crate::player_set::PlayerSet;
use crate::protocol::{ATTACH_NONE, ATTACH_OBJECT, ATTACH_PLAYER, ATTACH_VEHICLE, Outbound, object_offset_ok};
use crate::reliable::ReliableEndpoint;
use crate::roster::{euler_of_rotation, rotation_of_euler};
use crate::send::Send;
use crate::world_elements::MAX_ELEMENTS;
use crate::world_scope::WorldScope;

// Shown to one player at once: what a client holds beside the map's own.
const MAX_SHOWN_OBJECTS: usize = 1000;
// Queue room objects leave free: a map shown at once must not refuse the teleport or the chat line behind it.
const OBJECT_QUEUE_RESERVE: usize = 32;
// Of what a landing wants, what must fit ahead of the teleport: the nearest are the floor, and less refuses the teleport.
pub(crate) const LANDING_OBJECTS_REQUIRED: usize = OBJECT_QUEUE_RESERVE - 1;
// A parent chain longer than this has no use and every placement walks it.
pub(crate) const MAX_ATTACH_DEPTH: usize = 8;

/// A body bone an object can follow, numbered as on the wire. See docs/protocol/world.md §ObjectState.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PedBone {
    Spine = 1,
    Head,
    LeftUpperArm,
    RightUpperArm,
    LeftHand,
    RightHand,
    LeftThigh,
    RightThigh,
    LeftFoot,
    RightFoot,
    RightCalf,
    LeftCalf,
    LeftForearm,
    RightForearm,
    LeftClavicle,
    RightClavicle,
    Neck,
}

impl PedBone {
    pub const ALL: [PedBone; 17] = [
        PedBone::Spine,
        PedBone::Head,
        PedBone::LeftUpperArm,
        PedBone::RightUpperArm,
        PedBone::LeftHand,
        PedBone::RightHand,
        PedBone::LeftThigh,
        PedBone::RightThigh,
        PedBone::LeftFoot,
        PedBone::RightFoot,
        PedBone::RightCalf,
        PedBone::LeftCalf,
        PedBone::LeftForearm,
        PedBone::RightForearm,
        PedBone::LeftClavicle,
        PedBone::RightClavicle,
        PedBone::Neck,
    ];

    /// The resource-facing name.
    pub fn name(self) -> &'static str {
        match self {
            PedBone::Spine => "spine",
            PedBone::Head => "head",
            PedBone::LeftUpperArm => "left_upper_arm",
            PedBone::RightUpperArm => "right_upper_arm",
            PedBone::LeftHand => "left_hand",
            PedBone::RightHand => "right_hand",
            PedBone::LeftThigh => "left_thigh",
            PedBone::RightThigh => "right_thigh",
            PedBone::LeftFoot => "left_foot",
            PedBone::RightFoot => "right_foot",
            PedBone::RightCalf => "right_calf",
            PedBone::LeftCalf => "left_calf",
            PedBone::LeftForearm => "left_forearm",
            PedBone::RightForearm => "right_forearm",
            PedBone::LeftClavicle => "left_clavicle",
            PedBone::RightClavicle => "right_clavicle",
            PedBone::Neck => "neck",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.name() == name)
    }

    fn wire(self) -> u8 {
        self as u8
    }
}

/// What an object follows. Its scope is then the parent's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectParent {
    /// The player's root: the offset turns with the heading.
    Player(u32),
    /// A bone of the player's body: the offset is in the bone's frame, and only clients know where the bone is.
    PlayerBone(u32, PedBone),
    Vehicle(u32),
    Object(u32),
}

impl ObjectParent {
    fn wire(parent: Option<Self>) -> (u8, u32, u8) {
        match parent {
            None => (ATTACH_NONE, 0, 0),
            Some(ObjectParent::Player(id)) => (ATTACH_PLAYER, id, 0),
            Some(ObjectParent::PlayerBone(id, bone)) => (ATTACH_PLAYER, id, bone.wire()),
            Some(ObjectParent::Vehicle(id)) => (ATTACH_VEHICLE, id, 0),
            Some(ObjectParent::Object(id)) => (ATTACH_OBJECT, id, 0),
        }
    }

    fn player(self) -> Option<u32> {
        match self {
            ObjectParent::Player(id) | ObjectParent::PlayerBone(id, _) => Some(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ObjectSpec {
    pub model: u16,
    pub pos: [f32; 3], // the offset when attached
    pub rot: [f32; 3], // degrees; relative to the parent when attached
    pub stream_distance: f32,
    pub parent: Option<ObjectParent>,
    pub viewer: Option<u32>, // None = everyone
    pub scope: WorldScope,
}

#[derive(Debug, Clone, Copy)]
struct Movement {
    from: [f32; 3],
    to: [f32; 3],
    rot_from: [f32; 3],
    rot_to: [f32; 3],
    start: Instant,
    duration: Duration,
}

impl Movement {
    fn progress(&self, now: Instant) -> f32 {
        (now.saturating_duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32()).min(1.0)
    }

    fn remaining_ms(&self, now: Instant) -> u32 {
        self.duration
            .saturating_sub(now.saturating_duration_since(self.start))
            .as_millis()
            .try_into()
            .unwrap_or(u32::MAX)
    }
}

const NO_ROTATION: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let u = [x, y, z];
    let t = cross(u, v).map(|c| 2.0 * c);
    let c = cross(u, t);
    [0, 1, 2].map(|i| v[i] + w * t[i] + c[i])
}

// The rotation `a` applied after `b`.
fn compose(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

// A controller's frame can carry any finite rotation: placement must not scale by it or overflow into NaN.
fn unit_or_none(q: [f32; 4]) -> [f32; 4] {
    let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    if len.is_finite() && len > 0.5 {
        q.map(|c| c / len)
    } else {
        NO_ROTATION
    }
}

// The object rotation `[rx, ry, rz]` in degrees of `q`. Straight up or down only the sum of the turns about the vertical is
// defined, and the shared conversion loses it.
fn object_rotation_of(q: [f32; 4]) -> [f32; 3] {
    let [x, y, z, w] = q;
    if (2.0 * (y * z + w * x)).abs() < 0.9999 {
        return euler_of_rotation(&q);
    }
    let right = rotate(q, [1.0, 0.0, 0.0]);
    let pitch = (2.0 * (y * z + w * x)).clamp(-1.0, 1.0).asin().to_degrees();
    [pitch, 0.0, right[1].atan2(right[0]).to_degrees()]
}

// Only clients know where a bone is: for streaming and detach an object on one stands at the player's root.
fn on_bone(object: &Object) -> bool {
    matches!(object.spec.parent, Some(ObjectParent::PlayerBone(..)))
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

struct Object {
    id: u32,
    spec: ObjectSpec,
    movement: Option<Movement>,
    rev: u32, // a viewer holding an older one gets the object again
    // Where a free object went before its current pose: a shot claim looks back over the shooter's view.
    trail: Vec<Leg>,
    // What its chain led to before a change of a parent on it, until then: the shooter may not hold the change yet.
    former: Vec<FormerRoot>,
    // Since when it is broken: every copy shows it gone, without collision.
    broken: Option<Instant>,
    // Since when it is whole again: a shot claim never reaches into the time it was broken.
    whole_since: Option<Instant>,
}

/// What the chain of an object leads to, for a shot claim: a free object's way, a player or a vehicle.
#[derive(Debug, Clone)]
enum Root {
    Way(Vec<Leg>),
    Player(u32),
    Vehicle(u32),
}

// What a whole object's chain led to over `from..=until`; `from` None reaches back without a limit.
#[derive(Debug, Clone)]
struct FormerRoot {
    root: Root,
    reach: f32,
    from: Option<Instant>,
    until: Instant,
}

// A gamemode that moves an object between parents faster keeps a shorter look back.
const FORMER_MAX: usize = 8;

impl Object {
    fn pose(&self, now: Instant) -> ([f32; 3], [f32; 3]) {
        match &self.movement {
            Some(m) => {
                let t = m.progress(now);
                (lerp(m.from, m.to, t), lerp(m.rot_from, m.rot_to, t))
            }
            None => (self.spec.pos, self.spec.rot),
        }
    }

    // The way of the current pose up to `now`: a movement so far, then standing at its end once it is over (the pass that
    // ends it may not have run yet), or standing still.
    fn legs_until(&self, now: Instant) -> Vec<Leg> {
        let Some(m) = &self.movement else {
            return vec![Leg::still(self.spec.pos, now)];
        };
        let over = m.start + m.duration;
        if now < over {
            return vec![Leg {
                from: m.from,
                to: self.pose(now).0,
                start: m.start,
                end: now.max(m.start),
            }];
        }
        vec![
            Leg {
                from: m.from,
                to: m.to,
                start: m.start,
                end: over,
            },
            Leg::still(m.to, now),
        ]
    }

    // Before a change of the pose of a free object: keeps the way it ends.
    fn close_leg(&mut self, now: Instant) {
        if self.spec.parent.is_some() {
            return;
        }
        for leg in self.legs_until(now) {
            self.push_leg(leg, now);
        }
    }

    fn push_leg(&mut self, leg: Leg, now: Instant) {
        self.trail
            .retain(|l| now.saturating_duration_since(l.end) <= TRAIL_KEEP);
        if self.trail.len() >= TRAIL_MAX {
            self.trail.remove(0);
        }
        self.trail.push(leg);
    }
}

// How long an object keeps where it went: past the longest view of a shot claim, a round trip of 1 s and 0.5 s.
const TRAIL_KEEP: Duration = Duration::from_secs(2);
// Enough for a place set 20 times a second over the longest view; a gamemode that sets it faster keeps a shorter look back.
const TRAIL_MAX: usize = 64;

/// A straight piece of a free object's way: `from` at `start` to `to` at `end`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Leg {
    from: [f32; 3],
    to: [f32; 3],
    start: Instant,
    end: Instant,
}

impl Leg {
    fn still(at: [f32; 3], now: Instant) -> Self {
        Leg {
            from: at,
            to: at,
            start: now,
            end: now,
        }
    }

    fn at(&self, t: Instant) -> [f32; 3] {
        let span = self.end.saturating_duration_since(self.start).as_secs_f32();
        if span <= 0.0 {
            return self.to;
        }
        let part = (t.saturating_duration_since(self.start).as_secs_f32() / span).min(1.0);
        lerp(self.from, self.to, part)
    }

    // Its part within `since..=now` as the two ends; None if it ended before or starts after.
    fn within(&self, since: Instant, now: Instant) -> Option<([f32; 3], [f32; 3])> {
        (self.end >= since && self.start <= now).then(|| (self.at(since.max(self.start)), self.at(now.min(self.end))))
    }
}

/// Where the root of an object's chain went while a shot was on its way.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ShotMark {
    /// A free object's own way, as straight pieces: a teleport leaves a gap between two of them.
    Path(Vec<([f32; 3], [f32; 3])>),
    /// The player the chain hung on, over `from..=until`.
    Player {
        id: u32,
        from: Instant,
        until: Instant,
    },
    Vehicle(u32),
}

/// Where a player or vehicle is now.
#[derive(Clone, Copy)]
pub(crate) struct ParentPlace {
    pub pos: [f32; 3],
    pub scope: WorldScope,
    pub rot: [f32; 4], // unit quaternion x, y, z, w
}

impl ParentPlace {
    /// `rot` as the world reports it: anything but a rotation counts as none.
    pub(crate) fn new(pos: [f32; 3], scope: WorldScope, rot: [f32; 4]) -> Self {
        Self {
            pos,
            scope,
            rot: unit_or_none(rot),
        }
    }
}

/// Where the parents an object may follow are now.
#[derive(Default)]
pub(crate) struct ObjectParents {
    pub players: HashMap<u32, ParentPlace>,
    pub vehicles: HashMap<u32, ParentPlace>,
}

/// One object as this pass sees it: where it stands in the world and in which scope.
#[derive(Clone, Copy)]
pub(crate) struct Placement {
    id: u32,
    pos: [f32; 3],
    scope: WorldScope,
}

/// How a pass may use the reliable queue.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ObjectPass {
    /// Leaves the reserve free, hides first.
    Regular,
    /// Ahead of a teleport or spawn: what the player lands on takes the reserve too, all but the place of the teleport, and
    /// goes before the hides, which still leave the reserve.
    Landing,
}

/// One player, as what it is shown depends on it.
#[derive(Clone, Copy)]
pub(crate) struct ObjectViewer<'a> {
    pub id: u32,
    pub pos: [f32; 3],
    pub scope: WorldScope,
    pub streamed_players: &'a PlayerSet,
    pub streamed_vehicles: &'a HashSet<u32>,
}

/// What a viewer holds of an object: a change of either sends it again. The interior can change with the parent alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShownObject {
    rev: u32,
    interior: i32,
}

/// An object placement a command would break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ObjectEditError {
    NotFound,
    Attached,
    ParentNotFound,
    Cycle,
    TooDeep,
    /// The offset that keeps its place under this parent is over the limit.
    TooFar,
    /// A bone attach that cannot be: an object on a bone carries no objects, and only clients know where a bone is. See
    /// docs/protocol/world.md §ObjectState.
    OnBone,
    /// A broken object goes on no bone, and one on a bone does not break: clients hold it there without collision.
    Broken,
    /// The game never breaks this model.
    Unbreakable,
}

#[derive(Default)]
pub(crate) struct Objects {
    items: Vec<Object>,
    next_id: u32,
    move_ends: Vec<u32>,
}

impl Objects {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn add(&mut self, spec: ObjectSpec) -> Option<u32> {
        if self.items.len() >= MAX_ELEMENTS {
            return None;
        }
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        let id = self.next_id;
        self.items.push(Object {
            id,
            spec,
            movement: None,
            rev: 1,
            trail: Vec::new(),
            former: Vec::new(),
            broken: None,
            whole_since: None,
        });
        Some(id)
    }

    pub(crate) fn has_room(&self) -> bool {
        self.items.len() < MAX_ELEMENTS
    }

    pub(crate) fn room(&self) -> usize {
        MAX_ELEMENTS.saturating_sub(self.items.len())
    }

    fn find(&self, id: u32) -> Option<&Object> {
        self.items.iter().find(|o| o.id == id)
    }

    fn find_mut(&mut self, id: u32) -> Option<&mut Object> {
        self.items.iter_mut().find(|o| o.id == id)
    }

    pub(crate) fn contains(&self, id: u32) -> bool {
        self.find(id).is_some()
    }

    pub(crate) fn spec(&self, id: u32) -> Option<ObjectSpec> {
        self.find(id).map(|o| o.spec)
    }

    pub(crate) fn rev(&self, id: u32) -> Option<u32> {
        self.find(id).map(|o| o.rev)
    }

    pub(crate) fn is_moving(&self, id: u32) -> Option<bool> {
        self.find(id).map(|o| o.movement.is_some())
    }

    pub(crate) fn is_broken(&self, id: u32) -> Option<bool> {
        self.find(id).map(|o| o.broken.is_some())
    }

    /// Breaks the object or makes it whole again. Ok(false) when it already is so.
    pub(crate) fn set_broken(&mut self, id: u32, on: bool, now: Instant) -> Result<bool, ObjectEditError> {
        let o = self.find(id).ok_or(ObjectEditError::NotFound)?;
        if o.broken.is_some() == on {
            return Ok(false);
        }
        if !model_breakable(o.spec.model) {
            return Err(ObjectEditError::Unbreakable);
        }
        if on_bone(o) {
            return Err(ObjectEditError::Broken);
        }
        // Where it stood whole up to now stays a target over the shooter's view; a later move or parent does not change it.
        if on {
            self.keep_former_root(id, now);
        }
        let o = self.find_mut(id).ok_or(ObjectEditError::NotFound)?;
        o.broken = on.then_some(now);
        if !on {
            o.whole_since = Some(now);
        }
        o.rev = o.rev.wrapping_add(1);
        Ok(true)
    }

    /// The speed of the fastest object moving within `radius` of `pos` in `scope`, m/s (0 with none): a player or vehicle
    /// on it goes along.
    pub(crate) fn moving_speed_near(&self, pos: [f32; 3], scope: WorldScope, radius: f32, now: Instant) -> f32 {
        self.items
            .iter()
            .filter(|o| o.spec.scope == scope)
            .filter_map(|o| {
                let m = o.movement.as_ref()?;
                let at = lerp(m.from, m.to, m.progress(now));
                let near = (0..3).map(|i| (at[i] - pos[i]).powi(2)).sum::<f32>() <= radius * radius;
                let way = (0..3).map(|i| (m.to[i] - m.from[i]).powi(2)).sum::<f32>().sqrt();
                near.then(|| way / m.duration.as_secs_f32())
            })
            .fold(0.0, f32::max)
    }

    /// What a shot that claims to have hit the object over `since..=now` may have ended near, and how near: the model's
    /// reach and every offset up to the root of its chain, now and before a parent change or a break within the view,
    /// each only while the object was whole. Never on a bone: clients hold it there without collision.
    pub(crate) fn shot_marks(&self, id: u32, since: Instant, now: Instant) -> Vec<(ShotMark, f32)> {
        let Some(object) = self.find(id) else {
            return Vec::new();
        };
        let current = object
            .broken
            .is_none()
            .then(|| self.root_of(object, now))
            .flatten()
            .map(|(root, reach)| FormerRoot {
                root,
                reach,
                from: object.whole_since,
                until: now,
            });
        current
            .iter()
            .chain(&object.former)
            .filter_map(|f| {
                let from = f.from.map_or(since, |from| from.max(since));
                if f.until < from {
                    return None;
                }
                let mark = match &f.root {
                    Root::Way(legs) => ShotMark::Path(legs.iter().filter_map(|l| l.within(from, f.until)).collect()),
                    Root::Player(p) => ShotMark::Player {
                        id: *p,
                        from,
                        until: f.until,
                    },
                    Root::Vehicle(v) => ShotMark::Vehicle(*v),
                };
                Some((mark, f.reach))
            })
            .collect()
    }

    // What the object's chain leads to now and how far from it the object reaches. None on a bone.
    fn root_of(&self, object: &Object, now: Instant) -> Option<(Root, f32)> {
        if on_bone(object) {
            return None;
        }
        let mut reach = model_reach(object.spec.model)?;
        let mut at = object;
        loop {
            let Some(link) = at.spec.parent else {
                let legs = at.trail.iter().copied().chain(at.legs_until(now)).collect();
                return Some((Root::Way(legs), reach));
            };
            reach += at.spec.pos.iter().map(|c| c * c).sum::<f32>().sqrt();
            match link {
                ObjectParent::Player(p) | ObjectParent::PlayerBone(p, _) => return Some((Root::Player(p), reach)),
                ObjectParent::Vehicle(v) => return Some((Root::Vehicle(v), reach)),
                ObjectParent::Object(up) => at = self.find(up)?,
            }
        }
    }

    // Before the parent of `id` changes: it and what hangs on it keep where their chains led until now.
    fn keep_former_roots(&mut self, id: u32, now: Instant) {
        let mut chain = vec![id];
        let mut level = vec![id];
        for _ in 0..MAX_ATTACH_DEPTH {
            level = self
                .items
                .iter()
                .filter(|o| matches!(o.spec.parent, Some(ObjectParent::Object(p)) if level.contains(&p)))
                .map(|o| o.id)
                .collect();
            if level.is_empty() {
                break;
            }
            chain.extend(&level);
        }
        for i in chain {
            self.keep_former_root(i, now);
        }
    }

    // Before what the chain of `id` leads to changes, or it breaks: where it led while whole up to now. A broken object
    // left its mark when it broke.
    fn keep_former_root(&mut self, id: u32, now: Instant) {
        let Some(object) = self.find(id).filter(|o| o.broken.is_none()) else {
            return;
        };
        let from = object.whole_since;
        let Some((root, reach)) = self.root_of(object, now) else {
            return;
        };
        let Some(o) = self.find_mut(id) else {
            return;
        };
        o.former
            .retain(|f| now.saturating_duration_since(f.until) <= TRAIL_KEEP);
        if o.former.len() >= FORMER_MAX {
            o.former.remove(0);
        }
        o.former.push(FormerRoot {
            root,
            reach,
            from,
            until: now,
        });
    }

    /// The current position and rotation: the offset from the parent when attached.
    pub(crate) fn pose(&self, id: u32, now: Instant) -> Option<([f32; 3], [f32; 3])> {
        self.find(id).map(|o| o.pose(now))
    }

    fn remove_where(&mut self, gone: impl Fn(&Object) -> bool) -> bool {
        let before = self.items.len();
        let mut removed: HashSet<u32> = self.items.iter().filter(|o| gone(o)).map(|o| o.id).collect();
        // Down the attach chains: each round takes one level, and chains are at most MAX_ATTACH_DEPTH long.
        for _ in 0..=MAX_ATTACH_DEPTH {
            let children: Vec<u32> = self
                .items
                .iter()
                .filter(|o| !removed.contains(&o.id))
                .filter(|o| matches!(o.spec.parent, Some(ObjectParent::Object(p)) if removed.contains(&p)))
                .map(|o| o.id)
                .collect();
            if children.is_empty() {
                break;
            }
            removed.extend(children);
        }
        self.items.retain(|o| !removed.contains(&o.id));
        self.items.len() != before
    }

    /// Removes the object and what hangs on it.
    pub(crate) fn remove(&mut self, id: u32) -> bool {
        self.remove_where(|o| o.id == id)
    }

    /// Takes away what a departed player wore or alone could see.
    pub(crate) fn forget_player(&mut self, id: u32) {
        self.remove_where(|o| o.spec.parent.and_then(ObjectParent::player) == Some(id) || o.spec.viewer == Some(id));
    }

    /// Takes away what a removed vehicle carried.
    pub(crate) fn forget_vehicle(&mut self, id: u32) {
        self.remove_where(|o| o.spec.parent == Some(ObjectParent::Vehicle(id)));
    }

    /// Sets the position, or the offset when attached; ends a movement.
    pub(crate) fn set_position(&mut self, id: u32, pos: [f32; 3], now: Instant) -> bool {
        // A new offset moves what the chain reaches, like a new parent; a free object keeps its way in its trail.
        if self.find(id).is_some_and(|o| o.spec.parent.is_some()) {
            self.keep_former_roots(id, now);
        }
        let Some(o) = self.find_mut(id) else {
            return false;
        };
        o.close_leg(now);
        o.spec.rot = o.pose(now).1;
        o.spec.pos = pos;
        o.movement = None;
        o.rev = o.rev.wrapping_add(1);
        true
    }

    /// Sets the rotation, also relative to the parent when attached; ends a movement.
    pub(crate) fn set_rotation(&mut self, id: u32, rot: [f32; 3], now: Instant) -> bool {
        let Some(o) = self.find_mut(id) else {
            return false;
        };
        o.close_leg(now);
        o.spec.pos = o.pose(now).0;
        o.spec.rot = rot;
        o.movement = None;
        o.rev = o.rev.wrapping_add(1);
        true
    }

    /// Starts a movement from where the object is now, replacing the running one. An attached object follows its parent.
    pub(crate) fn start_move(
        &mut self,
        id: u32,
        to: [f32; 3],
        rot_to: [f32; 3],
        duration: Duration,
        now: Instant,
    ) -> Result<(), ObjectEditError> {
        let o = self.find_mut(id).ok_or(ObjectEditError::NotFound)?;
        if o.spec.parent.is_some() {
            return Err(ObjectEditError::Attached);
        }
        o.close_leg(now);
        let (from, rot_from) = o.pose(now);
        o.spec.pos = from;
        o.spec.rot = rot_from;
        o.movement = Some(Movement {
            from,
            to,
            rot_from,
            rot_to,
            start: now,
            duration,
        });
        o.rev = o.rev.wrapping_add(1);
        Ok(())
    }

    /// Stops where the object is now. True if it was moving.
    pub(crate) fn stop_move(&mut self, id: u32, now: Instant) -> Option<bool> {
        let o = self.find_mut(id)?;
        if o.movement.is_none() {
            return Some(false);
        }
        o.close_leg(now);
        (o.spec.pos, o.spec.rot) = o.pose(now);
        o.movement = None;
        o.rev = o.rev.wrapping_add(1);
        Some(true)
    }

    /// Ends the movements past their time. A viewer already holds the end pose, so nothing is sent again.
    pub(crate) fn advance(&mut self, now: Instant) {
        for o in &mut self.items {
            let Some(m) = o.movement else {
                continue;
            };
            if m.progress(now) >= 1.0 {
                let leg = Leg {
                    from: m.from,
                    to: m.to,
                    start: m.start,
                    end: m.start + m.duration,
                };
                o.push_leg(leg, now);
                o.spec.pos = m.to;
                o.spec.rot = m.rot_to;
                o.movement = None;
                self.move_ends.push(o.id);
            }
        }
    }

    pub(crate) fn drain_move_ends(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.move_ends)
    }

    fn chain_len(&self, mut parent: Option<ObjectParent>) -> usize {
        let mut depth = 0;
        while let Some(ObjectParent::Object(id)) = parent {
            depth += 1;
            parent = self.find(id).and_then(|o| o.spec.parent);
        }
        depth
    }

    // How many levels hang below this object, itself not counted.
    fn levels_below(&self, id: u32, limit: usize) -> usize {
        if limit == 0 {
            return 0;
        }
        self.items
            .iter()
            .filter(|o| o.spec.parent == Some(ObjectParent::Object(id)))
            .map(|o| 1 + self.levels_below(o.id, limit - 1))
            .max()
            .unwrap_or(0)
    }

    /// Whether `parent` can carry a new object: a parent object exists and has room in the chain.
    pub(crate) fn check_new_parent(&self, parent: Option<ObjectParent>) -> Result<(), ObjectEditError> {
        if let Some(ObjectParent::Object(id)) = parent {
            let above = self.find(id).ok_or(ObjectEditError::ParentNotFound)?;
            if on_bone(above) {
                return Err(ObjectEditError::OnBone);
            }
        }
        if self.chain_len(parent) >= MAX_ATTACH_DEPTH {
            return Err(ObjectEditError::TooDeep);
        }
        Ok(())
    }

    /// Attaches or moves to another parent; `pos` and `rot` are then relative to it. Ends a movement.
    pub(crate) fn attach(
        &mut self,
        id: u32,
        parent: ObjectParent,
        pos: [f32; 3],
        rot: [f32; 3],
        now: Instant,
    ) -> Result<(), ObjectEditError> {
        if !self.contains(id) {
            return Err(ObjectEditError::NotFound);
        }
        if let ObjectParent::Object(up) = parent
            && self.find(up).is_some_and(on_bone)
        {
            return Err(ObjectEditError::OnBone);
        }
        if matches!(parent, ObjectParent::PlayerBone(..)) && self.levels_below(id, 1) > 0 {
            return Err(ObjectEditError::OnBone);
        }
        if matches!(parent, ObjectParent::PlayerBone(..)) && self.find(id).is_some_and(|o| o.broken.is_some()) {
            return Err(ObjectEditError::Broken);
        }
        if let ObjectParent::Object(mut up) = parent {
            loop {
                if up == id {
                    return Err(ObjectEditError::Cycle);
                }
                let above = self.find(up).ok_or(ObjectEditError::ParentNotFound)?;
                let Some(ObjectParent::Object(next)) = above.spec.parent else {
                    break;
                };
                up = next;
            }
        }
        if self.chain_len(Some(parent)) + self.levels_below(id, MAX_ATTACH_DEPTH) >= MAX_ATTACH_DEPTH {
            return Err(ObjectEditError::TooDeep);
        }
        self.keep_former_roots(id, now);
        let o = self.find_mut(id).ok_or(ObjectEditError::NotFound)?;
        o.spec.parent = Some(parent);
        o.spec.pos = pos;
        o.spec.rot = rot;
        o.movement = None;
        o.trail.clear();
        o.rev = o.rev.wrapping_add(1);
        Ok(())
    }

    /// Attaches where the object stands now: the offset and rotation are those that keep its pose in the world.
    pub(crate) fn attach_in_place(
        &mut self,
        id: u32,
        parent: ObjectParent,
        parents: &ObjectParents,
        now: Instant,
    ) -> Result<(), ObjectEditError> {
        let object = self.find(id).ok_or(ObjectEditError::NotFound)?;
        let at = self.place(object, parents, now).ok_or(ObjectEditError::NotFound)?;
        let rot = self
            .world_rotation(object, parents, now)
            .ok_or(ObjectEditError::NotFound)?;
        let (parent_pos, parent_rot) = match parent {
            ObjectParent::Player(p) => {
                let place = parents.players.get(&p).ok_or(ObjectEditError::ParentNotFound)?;
                (place.pos, place.rot)
            }
            ObjectParent::PlayerBone(..) => return Err(ObjectEditError::OnBone),
            ObjectParent::Vehicle(v) => {
                let place = parents.vehicles.get(&v).ok_or(ObjectEditError::ParentNotFound)?;
                (place.pos, place.rot)
            }
            ObjectParent::Object(o) => {
                let above = self.find(o).ok_or(ObjectEditError::ParentNotFound)?;
                let place = self.place(above, parents, now).ok_or(ObjectEditError::ParentNotFound)?;
                let turned = self
                    .world_rotation(above, parents, now)
                    .ok_or(ObjectEditError::ParentNotFound)?;
                (place.pos, turned)
            }
        };
        let back = [-parent_rot[0], -parent_rot[1], -parent_rot[2], parent_rot[3]];
        let offset = rotate(back, [0, 1, 2].map(|i| at.pos[i] - parent_pos[i]));
        if !object_offset_ok(offset) {
            return Err(ObjectEditError::TooFar);
        }
        self.attach(id, parent, offset, object_rotation_of(compose(back, rot)), now)
    }

    /// Lets go where the object stands now, in its parent's scope. Some(false) if it was not attached.
    pub(crate) fn detach(&mut self, id: u32, parents: &ObjectParents, now: Instant) -> Option<bool> {
        let object = self.find(id)?;
        let at = self.place(object, parents, now);
        let rot = self.world_rotation(object, parents, now);
        if object.spec.parent.is_none() {
            return Some(false);
        }
        self.keep_former_roots(id, now);
        let o = self.find_mut(id)?;
        if let (Some(at), Some(rot)) = (at, rot) {
            o.spec.pos = at.pos;
            o.spec.rot = object_rotation_of(rot);
            o.spec.scope = at.scope;
        }
        o.spec.parent = None;
        o.trail.clear();
        o.rev = o.rev.wrapping_add(1);
        Some(true)
    }

    // See docs/protocol/world.md §ObjectState.
    fn parent_place(
        &self,
        link: ObjectParent,
        parents: &ObjectParents,
        now: Instant,
    ) -> Option<(ParentPlace, Option<ObjectParent>)> {
        match link {
            ObjectParent::Player(id) | ObjectParent::PlayerBone(id, _) => Some((*parents.players.get(&id)?, None)),
            ObjectParent::Vehicle(id) => Some((*parents.vehicles.get(&id)?, None)),
            ObjectParent::Object(id) => {
                let above = self.find(id)?;
                let (pos, rot) = above.pose(now);
                let place = ParentPlace {
                    pos,
                    scope: above.spec.scope,
                    rot: rotation_of_euler(rot[0], rot[1], rot[2]),
                };
                Some((place, above.spec.parent))
            }
        }
    }

    fn world_rotation(&self, object: &Object, parents: &ObjectParents, now: Instant) -> Option<[f32; 4]> {
        let own = object.pose(now).1;
        let mut rot = if on_bone(object) {
            NO_ROTATION
        } else {
            rotation_of_euler(own[0], own[1], own[2])
        };
        let mut parent = object.spec.parent;
        while let Some(link) = parent {
            let (above, next) = self.parent_place(link, parents, now)?;
            rot = compose(above.rot, rot);
            parent = next;
        }
        Some(rot)
    }

    fn place(&self, object: &Object, parents: &ObjectParents, now: Instant) -> Option<Placement> {
        let mut pos = if on_bone(object) { [0.0; 3] } else { object.pose(now).0 };
        let mut parent = object.spec.parent;
        let mut scope = object.spec.scope;
        while let Some(link) = parent {
            let (above, next) = self.parent_place(link, parents, now)?;
            let offset = rotate(above.rot, pos);
            pos = [0, 1, 2].map(|i| offset[i] + above.pos[i]);
            scope = above.scope;
            parent = next;
        }
        Some(Placement {
            id: object.id,
            pos,
            scope,
        })
    }

    /// Every object's place of this pass. An object whose parent is unknown has none.
    pub(crate) fn place_all(&self, parents: &ObjectParents, now: Instant) -> Vec<Placement> {
        self.items.iter().filter_map(|o| self.place(o, parents, now)).collect()
    }

    fn may_show(&self, object: &Object, viewer: &ObjectViewer<'_>, placed: &HashMap<u32, Placement>) -> bool {
        let mut at = Some(object);
        while let Some(o) = at {
            let Some(place) = placed.get(&o.id) else {
                return false;
            };
            let reach = o.spec.stream_distance * o.spec.stream_distance;
            if o.spec.viewer.is_some_and(|v| v != viewer.id)
                || place.scope != viewer.scope
                || dist2(place.pos, viewer.pos) > reach
            {
                return false;
            }
            at = match o.spec.parent {
                None => None,
                Some(ObjectParent::Player(id) | ObjectParent::PlayerBone(id, _)) => {
                    return id == viewer.id || viewer.streamed_players.contains(id);
                }
                Some(ObjectParent::Vehicle(id)) => return viewer.streamed_vehicles.contains(&id),
                Some(ObjectParent::Object(id)) => self.find(id),
            };
        }
        true
    }

    // Nearest first, each with its parents or not at all: a client cannot place a child without them, and an offset can rank
    // a child nearer than its parent.
    fn cap_whole_chains(&self, visible: &mut Vec<(&Object, f32)>, cap: usize) {
        if visible.len() <= cap {
            return;
        }
        let mut keep: HashSet<u32> = HashSet::new();
        for (o, _) in visible.iter() {
            let mut chain = vec![o.id];
            let mut parent = o.spec.parent;
            while let Some(ObjectParent::Object(id)) = parent {
                chain.push(id);
                parent = self.find(id).and_then(|p| p.spec.parent);
            }
            chain.retain(|id| !keep.contains(id));
            if keep.len() + chain.len() <= cap {
                keep.extend(chain);
            }
        }
        visible.retain(|(o, _)| keep.contains(&o.id));
    }

    fn visible_to(&self, viewer: &ObjectViewer<'_>, placed: &HashMap<u32, Placement>) -> Vec<(&Object, f32)> {
        let mut visible: Vec<(&Object, f32)> = self
            .items
            .iter()
            .filter(|o| self.may_show(o, viewer, placed))
            .filter_map(|o| Some((o, dist2(placed.get(&o.id)?.pos, viewer.pos))))
            .collect();
        // Always in order, not only over the cap: the queue room goes to the nearest.
        visible.sort_by(|a, b| a.1.total_cmp(&b.1));
        self.cap_whole_chains(&mut visible, MAX_SHOWN_OBJECTS);
        visible
    }

    /// What `viewer` should hold: how many of them it does not hold yet, and their ids.
    pub(crate) fn wanted_by(
        &self,
        viewer: &ObjectViewer<'_>,
        placed: &HashMap<u32, Placement>,
        shown: &HashMap<u32, ShownObject>,
    ) -> (usize, HashSet<u32>) {
        let visible = self.visible_to(viewer, placed);
        let missing = visible
            .iter()
            .filter(|(o, _)| {
                let holds = placed.get(&o.id).map(|place| ShownObject {
                    rev: o.rev,
                    interior: place.scope.interior,
                });
                holds.is_some() && shown.get(&o.id) != holds.as_ref()
            })
            .count();
        (missing, visible.iter().map(|(o, _)| o.id).collect())
    }

    /// Brings what `viewer` is shown to what is visible to it now, nearest first, as far as the queue allows: the rest
    /// follows in later passes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reconcile(
        &self,
        viewer: ObjectViewer<'_>,
        placed: &HashMap<u32, Placement>,
        shown: &mut HashMap<u32, ShownObject>,
        reliable: &mut ReliableEndpoint<Outbound>,
        addr: SocketAddr,
        now: Instant,
        out: &mut Vec<Send>,
        pass: ObjectPass,
    ) {
        let visible = self.visible_to(&viewer, placed);
        let keep: HashSet<u32> = visible.iter().map(|(o, _)| o.id).collect();
        let stale: Vec<u32> = shown.keys().copied().filter(|id| !keep.contains(id)).collect();
        let hide =
            |shown: &mut HashMap<u32, ShownObject>, reliable: &mut ReliableEndpoint<Outbound>, out: &mut Vec<Send>| {
                for id in &stale {
                    if reliable.droppable_room() <= OBJECT_QUEUE_RESERVE {
                        return false;
                    }
                    let Some(packet) = reliable.enqueue(now, |event_id| object_hide(event_id, *id)) else {
                        return false;
                    };
                    shown.remove(id);
                    out.push(Send::one(addr, packet));
                }
                true
            };
        match pass {
            ObjectPass::Regular => {
                // Under the same room: a player leaving a dense map must still get its teleport queued after them.
                if hide(shown, reliable, out) {
                    show(&visible, placed, shown, reliable, addr, now, out, OBJECT_QUEUE_RESERVE);
                }
            }
            ObjectPass::Landing => {
                show(&visible, placed, shown, reliable, addr, now, out, 1);
                hide(shown, reliable, out);
            }
        }
    }
}

// Sends what `shown` lacks of `visible`, in its order, leaving `keep_free` places of the queue.
#[allow(clippy::too_many_arguments)]
fn show(
    visible: &[(&Object, f32)],
    placed: &HashMap<u32, Placement>,
    shown: &mut HashMap<u32, ShownObject>,
    reliable: &mut ReliableEndpoint<Outbound>,
    addr: SocketAddr,
    now: Instant,
    out: &mut Vec<Send>,
    keep_free: usize,
) {
    for (o, _) in visible {
        let Some(place) = placed.get(&o.id) else {
            continue;
        };
        let holds = ShownObject {
            rev: o.rev,
            interior: place.scope.interior,
        };
        if shown.get(&o.id) == Some(&holds) {
            continue;
        }
        if reliable.droppable_room() <= keep_free {
            return;
        }
        let (pos, rot) = o.pose(now);
        let (attach_kind, attach_id, bone) = ObjectParent::wire(o.spec.parent);
        let (move_ms, to, rot_to) = match &o.movement {
            Some(m) => (m.remaining_ms(now), m.to, m.rot_to),
            None => (0, pos, rot),
        };
        let packet = reliable.enqueue(now, |event_id| Outbound::ObjectState {
            event_id,
            object_id: o.id,
            active: true,
            model: o.spec.model,
            pos,
            rot,
            interior: place.scope.interior,
            attach_kind,
            attach_id,
            move_ms,
            to,
            rot_to,
            rev: o.rev,
            bone,
            broken: o.broken.is_some(),
        });
        let Some(packet) = packet else {
            return;
        };
        shown.insert(o.id, holds);
        out.push(Send::one(addr, packet));
    }
}

pub(crate) fn placements_by_id(placed: Vec<Placement>) -> HashMap<u32, Placement> {
    placed.into_iter().map(|p| (p.id, p)).collect()
}

fn object_hide(event_id: u32, object_id: u32) -> Outbound {
    Outbound::ObjectState {
        event_id,
        object_id,
        active: false,
        model: 0,
        pos: [0.0; 3],
        rot: [0.0; 3],
        interior: 0,
        attach_kind: ATTACH_NONE,
        attach_id: 0,
        move_ms: 0,
        to: [0.0; 3],
        rot_to: [0.0; 3],
        rev: 0,
        bone: 0,
        broken: false,
    }
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORLD: WorldScope = WorldScope {
        virtual_world: 0,
        interior: 0,
    };

    fn spec() -> ObjectSpec {
        ObjectSpec {
            model: 3095,
            pos: [0.0; 3],
            rot: [0.0; 3],
            stream_distance: 100.0,
            parent: None,
            viewer: None,
            scope: WORLD,
        }
    }

    #[test]
    fn a_movement_runs_from_the_current_pose_and_ends_once() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let start = Instant::now();
        objects
            .start_move(id, [10.0, 0.0, 0.0], [0.0, 0.0, 90.0], Duration::from_secs(10), start)
            .expect("free");
        let halfway = start + Duration::from_secs(5);
        let (pos, rot) = objects.pose(id, halfway).expect("there");
        assert!((pos[0] - 5.0).abs() < 0.01 && (rot[2] - 45.0).abs() < 0.01);
        objects.advance(halfway);
        assert!(objects.drain_move_ends().is_empty());
        objects.advance(start + Duration::from_secs(11));
        assert_eq!(objects.drain_move_ends(), vec![id]);
        objects.advance(start + Duration::from_secs(12));
        assert!(objects.drain_move_ends().is_empty());
        assert_eq!(objects.pose(id, start).expect("there").0, [10.0, 0.0, 0.0]);
        assert_eq!(objects.is_moving(id), Some(false));
    }

    // Whether a ray ending at `end` reaches the object's way over `since..=now` within its mark's reach.
    fn on_way(objects: &Objects, id: u32, end: [f32; 3], since: Instant, now: Instant) -> bool {
        objects
            .shot_marks(id, since, now)
            .into_iter()
            .any(|(mark, reach)| match mark {
                ShotMark::Path(way) => way.iter().any(|&(a, b)| {
                    let ab = [0, 1, 2].map(|i| b[i] - a[i]);
                    let len2 = dist2(a, b);
                    let t = if len2 > 0.0 {
                        ((0..3).map(|i| (end[i] - a[i]) * ab[i]).sum::<f32>() / len2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    dist2(end, [0, 1, 2].map(|i| a[i] + ab[i] * t)).sqrt() <= reach
                }),
                _ => false,
            })
    }

    fn barrel() -> ObjectSpec {
        ObjectSpec { model: 1225, ..spec() }
    }

    #[test]
    fn only_a_model_the_game_breaks_breaks_and_once() {
        let mut objects = Objects::default();
        let slab = objects.add(spec()).expect("room");
        assert_eq!(
            objects.set_broken(slab, true, Instant::now()),
            Err(ObjectEditError::Unbreakable)
        );
        assert_eq!(
            objects.set_broken(99, true, Instant::now()),
            Err(ObjectEditError::NotFound)
        );
        let id = objects.add(barrel()).expect("room");
        let rev = objects.rev(id);
        assert_eq!(objects.set_broken(id, true, Instant::now()), Ok(true));
        assert_eq!(objects.is_broken(id), Some(true));
        let broken_rev = objects.rev(id);
        assert_ne!(rev, broken_rev, "viewers get it again");
        assert_eq!(objects.set_broken(id, true, Instant::now()), Ok(false));
        assert_eq!(objects.rev(id), broken_rev, "a repeat sends nothing");
        assert_eq!(objects.set_broken(id, false, Instant::now()), Ok(true));
        assert_eq!(objects.is_broken(id), Some(false));
    }

    #[test]
    fn a_broken_object_goes_on_no_bone_and_one_on_a_bone_does_not_break() {
        let mut objects = Objects::default();
        let held = objects.add(barrel()).expect("room");
        let bone = ObjectParent::PlayerBone(1, PedBone::RightHand);
        objects
            .attach(held, bone, [0.0; 3], [0.0; 3], Instant::now())
            .expect("free");
        assert_eq!(
            objects.set_broken(held, true, Instant::now()),
            Err(ObjectEditError::Broken)
        );
        let broken = objects.add(barrel()).expect("room");
        objects.set_broken(broken, true, Instant::now()).expect("breakable");
        assert_eq!(
            objects.attach(broken, bone, [0.0; 3], [0.0; 3], Instant::now()),
            Err(ObjectEditError::Broken)
        );
        // Its root still carries it.
        objects
            .attach(broken, ObjectParent::Player(1), [0.0; 3], [0.0; 3], Instant::now())
            .expect("on the root");
    }

    #[test]
    fn a_shot_claim_holds_a_broken_object_only_where_and_while_it_stood_whole() {
        let mut objects = Objects::default();
        let parent = objects.add(spec()).expect("room");
        let id = objects.add(barrel()).expect("room");
        let start = Instant::now();
        let view = Duration::from_millis(700);
        let broke = start + Duration::from_secs(3);
        objects.set_broken(id, true, broke).expect("breakable");
        // Moved and attached elsewhere while broken, before a late shot of the whole one comes in.
        let moved = broke + Duration::from_millis(100);
        objects.set_position(id, [50.0, 0.0, 0.0], moved);
        objects
            .attach(id, ObjectParent::Object(parent), [30.0, 0.0, 0.0], [0.0; 3], moved)
            .expect("free");
        let now = broke + Duration::from_millis(300);
        assert!(
            on_way(&objects, id, [0.0; 3], now - view, now),
            "fired before it broke, where it stood then"
        );
        assert!(!on_way(&objects, id, [50.0, 0.0, 0.0], now - view, now));
        assert!(
            !on_way(&objects, id, [20.0, 0.0, 0.0], now - view, now),
            "the new parent's reach is not the old one's"
        );
        let later = broke + Duration::from_secs(1);
        assert!(!on_way(&objects, id, [0.0; 3], later - view, later));
    }

    #[test]
    fn a_shot_claim_never_reaches_into_the_time_an_object_was_broken() {
        let mut objects = Objects::default();
        let id = objects.add(barrel()).expect("room");
        let start = Instant::now();
        let view = Duration::from_millis(700);
        objects.set_broken(id, true, start).expect("breakable");
        let fixed = start + Duration::from_secs(3);
        objects.set_position(id, [50.0, 0.0, 0.0], fixed - Duration::from_millis(300));
        objects.set_position(id, [80.0, 0.0, 0.0], fixed - Duration::from_millis(100));
        objects.set_broken(id, false, fixed).expect("breakable");
        let now = fixed + Duration::from_millis(100);
        assert!(on_way(&objects, id, [80.0, 0.0, 0.0], now - view, now));
        assert!(!on_way(&objects, id, [50.0, 0.0, 0.0], now - view, now));
    }

    #[test]
    fn a_whole_object_on_a_player_counts_from_when_it_became_whole() {
        let mut objects = Objects::default();
        let id = objects.add(barrel()).expect("room");
        let start = Instant::now();
        objects.set_broken(id, true, start).expect("breakable");
        objects
            .attach(id, ObjectParent::Player(1), [0.0; 3], [0.0; 3], start)
            .expect("free");
        let fixed = start + Duration::from_secs(3);
        objects.set_broken(id, false, fixed).expect("breakable");
        let now = fixed + Duration::from_millis(100);
        let marks = objects.shot_marks(id, now - Duration::from_millis(700), now);
        assert!(
            matches!(marks.as_slice(), [(ShotMark::Player { id: 1, from, until }, _)] if *from == fixed && *until == now),
            "{marks:?}"
        );
    }

    #[test]
    fn setting_what_it_already_is_never_fails() {
        let mut objects = Objects::default();
        let slab = objects.add(spec()).expect("room");
        assert_eq!(objects.set_broken(slab, false, Instant::now()), Ok(false));
        let held = objects.add(barrel()).expect("room");
        objects
            .attach(
                held,
                ObjectParent::PlayerBone(1, PedBone::Head),
                [0.0; 3],
                [0.0; 3],
                Instant::now(),
            )
            .expect("free");
        assert_eq!(objects.set_broken(held, false, Instant::now()), Ok(false));
        assert_eq!(
            objects.set_broken(held, true, Instant::now()),
            Err(ObjectEditError::Broken)
        );
    }

    #[test]
    fn a_broken_object_keeps_no_former_root_of_its_own() {
        let mut objects = Objects::default();
        let parent = objects.add(spec()).expect("room");
        let id = objects.add(barrel()).expect("room");
        let start = Instant::now();
        objects.set_broken(id, true, start).expect("breakable");
        let attached = start + Duration::from_secs(1);
        objects
            .attach(id, ObjectParent::Object(parent), [0.0; 3], [0.0; 3], attached)
            .expect("free");
        assert!(
            objects
                .shot_marks(id, attached - Duration::from_millis(700), attached)
                .is_empty()
        );
    }

    #[test]
    fn a_shot_claim_looks_back_past_a_new_offset() {
        let mut objects = Objects::default();
        let parent = objects.add(spec()).expect("room");
        let child = objects.add(spec()).expect("room");
        let rider = objects.add(spec()).expect("room");
        let start = Instant::now();
        objects
            .attach(child, ObjectParent::Object(parent), [40.0, 0.0, 0.0], [0.0; 3], start)
            .expect("free");
        objects
            .attach(rider, ObjectParent::Object(child), [0.0; 3], [0.0; 3], start)
            .expect("free");
        let changed = start + Duration::from_secs(3);
        assert!(objects.set_position(child, [1.0, 0.0, 0.0], changed));
        let now = changed + Duration::from_millis(100);
        let since = now - Duration::from_millis(700);
        assert!(
            on_way(&objects, child, [40.0, 0.0, 0.0], since, now),
            "at the offset the shooter saw"
        );
        assert!(
            on_way(&objects, rider, [40.0, 0.0, 0.0], since, now),
            "and what hangs on it"
        );
        let later = changed + Duration::from_secs(1);
        assert!(!on_way(
            &objects,
            child,
            [40.0, 0.0, 0.0],
            later - Duration::from_millis(700),
            later
        ));
    }

    #[test]
    fn a_shot_claim_looks_back_past_a_change_of_parent() {
        let mut objects = Objects::default();
        let child = objects.add(spec()).expect("room");
        let near = objects
            .add(ObjectSpec {
                pos: [50.0, 0.0, 0.0],
                ..spec()
            })
            .expect("room");
        let far = objects
            .add(ObjectSpec {
                pos: [100.0, 0.0, 0.0],
                ..spec()
            })
            .expect("room");
        let start = Instant::now();
        let view = Duration::from_millis(700);
        // Free to a parent: the free place holds over the view of the change, then only the new one.
        objects
            .attach(child, ObjectParent::Object(near), [0.0; 3], [0.0; 3], start)
            .expect("free");
        let now = start + Duration::from_millis(100);
        assert!(
            on_way(&objects, child, [0.0; 3], now - view, now),
            "where it stood free"
        );
        assert!(
            on_way(&objects, child, [50.0, 0.0, 0.0], now - view, now),
            "on its new parent"
        );
        let later = start + Duration::from_secs(1);
        assert!(
            !on_way(&objects, child, [0.0; 3], later - view, later),
            "past the view of the change"
        );
        // Another parent.
        objects
            .attach(child, ObjectParent::Object(far), [0.0; 3], [0.0; 3], later)
            .expect("free");
        let now = later + Duration::from_millis(100);
        assert!(
            on_way(&objects, child, [50.0, 0.0, 0.0], now - view, now),
            "on the parent it left"
        );
        // What hangs on a parent that moves keeps its former place too.
        let rider = objects.add(spec()).expect("room");
        objects
            .attach(rider, ObjectParent::Object(far), [0.0; 3], [0.0; 3], now)
            .expect("free");
        let moved = now + Duration::from_secs(1);
        objects
            .attach(far, ObjectParent::Object(near), [0.0; 3], [0.0; 3], moved)
            .expect("free");
        let after = moved + Duration::from_millis(100);
        assert!(
            on_way(&objects, rider, [100.0, 0.0, 0.0], after - view, after),
            "where its parent stood"
        );
        // Detached, it stands where its chain held it, and the chain still counts over the view.
        let parents = ObjectParents::default();
        assert_eq!(objects.detach(rider, &parents, after), Some(true));
        let now = after + Duration::from_millis(100);
        assert!(on_way(&objects, rider, [50.0, 0.0, 0.0], now - view, now));
        assert!(
            on_way(&objects, rider, [100.0, 0.0, 0.0], now - view, now),
            "before the earlier change"
        );
    }

    #[test]
    fn a_shot_claim_looks_back_past_an_ended_or_replaced_move() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let start = Instant::now();
        objects
            .start_move(id, [20.0, 0.0, 0.0], [0.0; 3], Duration::from_secs(1), start)
            .expect("free");
        let ended = start + Duration::from_millis(1100);
        objects.advance(ended);
        assert_eq!(objects.drain_move_ends(), vec![id]);
        // Back again from the end, as an `object_move_end` handler does.
        objects
            .start_move(id, [0.0; 3], [0.0; 3], Duration::from_secs(1), ended)
            .expect("free");
        let now = ended + Duration::from_millis(100);
        let since = now - Duration::from_millis(700);
        assert!(
            on_way(&objects, id, [12.0, 0.0, 0.0], since, now),
            "where it went before the end"
        );
        assert!(
            !on_way(&objects, id, [2.0, 0.0, 0.0], since, now),
            "where it was before the view"
        );
    }

    #[test]
    fn a_move_over_before_its_pass_stands_at_its_end() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let start = Instant::now();
        objects
            .start_move(id, [20.0, 0.0, 0.0], [0.0; 3], Duration::from_millis(200), start)
            .expect("free");
        // Long over, and the pass that ends it has not run.
        let now = start + Duration::from_secs(2);
        let since = now - Duration::from_millis(700);
        assert!(on_way(&objects, id, [20.0, 0.0, 0.0], since, now), "where it stands");
        assert!(
            !on_way(&objects, id, [10.0, 0.0, 0.0], since, now),
            "where it went long before"
        );
    }

    #[test]
    fn a_teleport_leaves_no_way_between_the_two_places() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let start = Instant::now();
        objects.set_position(id, [100.0, 0.0, 0.0], start);
        let now = start + Duration::from_millis(100);
        let since = now - Duration::from_millis(700);
        assert!(
            on_way(&objects, id, [0.0; 3], since, now),
            "the old place, seen before the jump"
        );
        assert!(on_way(&objects, id, [100.0, 0.0, 0.0], since, now));
        assert!(
            !on_way(&objects, id, [50.0, 0.0, 0.0], since, now),
            "nothing stood halfway"
        );
    }

    #[test]
    fn a_stop_keeps_the_place_reached_and_raises_no_end() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let start = Instant::now();
        objects
            .start_move(id, [10.0, 0.0, 0.0], [0.0; 3], Duration::from_secs(10), start)
            .expect("free");
        assert_eq!(objects.stop_move(id, start + Duration::from_secs(2)), Some(true));
        objects.advance(start + Duration::from_secs(20));
        assert!(objects.drain_move_ends().is_empty());
        assert!((objects.pose(id, start).expect("there").0[0] - 2.0).abs() < 0.01);
        assert_eq!(objects.stop_move(id, start), Some(false));
    }

    #[test]
    fn an_attached_object_refuses_a_move_and_a_chain_refuses_a_cycle() {
        let mut objects = Objects::default();
        let a = objects.add(spec()).expect("room");
        let b = objects.add(spec()).expect("room");
        objects
            .attach(b, ObjectParent::Object(a), [0.0; 3], [0.0; 3], Instant::now())
            .expect("free");
        assert_eq!(
            objects.start_move(b, [1.0; 3], [0.0; 3], Duration::from_secs(1), Instant::now()),
            Err(ObjectEditError::Attached)
        );
        assert_eq!(
            objects.attach(a, ObjectParent::Object(b), [0.0; 3], [0.0; 3], Instant::now()),
            Err(ObjectEditError::Cycle)
        );
        assert_eq!(
            objects.attach(a, ObjectParent::Object(a), [0.0; 3], [0.0; 3], Instant::now()),
            Err(ObjectEditError::Cycle)
        );
        assert_eq!(
            objects.attach(a, ObjectParent::Object(99), [0.0; 3], [0.0; 3], Instant::now()),
            Err(ObjectEditError::ParentNotFound)
        );
    }

    #[test]
    fn a_chain_has_a_depth_limit_from_both_ends() {
        let mut objects = Objects::default();
        let mut last = objects.add(spec()).expect("room");
        let first = last;
        for _ in 0..MAX_ATTACH_DEPTH - 1 {
            let next = objects.add(spec()).expect("room");
            objects
                .attach(next, ObjectParent::Object(last), [0.0; 3], [0.0; 3], Instant::now())
                .expect("in the limit");
            last = next;
        }
        let over = objects.add(spec()).expect("room");
        assert_eq!(
            objects.attach(over, ObjectParent::Object(last), [0.0; 3], [0.0; 3], Instant::now()),
            Err(ObjectEditError::TooDeep)
        );
        assert_eq!(
            objects.check_new_parent(Some(ObjectParent::Object(last))),
            Err(ObjectEditError::TooDeep)
        );
        assert_eq!(
            objects.attach(first, ObjectParent::Object(over), [0.0; 3], [0.0; 3], Instant::now()),
            Err(ObjectEditError::TooDeep)
        );
    }

    #[test]
    fn removal_takes_the_whole_chain_and_nothing_else() {
        let mut objects = Objects::default();
        let root = objects.add(spec()).expect("room");
        let child = objects.add(spec()).expect("room");
        let grandchild = objects.add(spec()).expect("room");
        let free = objects.add(spec()).expect("room");
        objects
            .attach(child, ObjectParent::Object(root), [0.0; 3], [0.0; 3], Instant::now())
            .expect("free");
        objects
            .attach(
                grandchild,
                ObjectParent::Object(child),
                [0.0; 3],
                [0.0; 3],
                Instant::now(),
            )
            .expect("free");
        assert!(objects.remove(root));
        assert!(!objects.contains(child) && !objects.contains(grandchild));
        assert!(objects.contains(free));
        assert!(!objects.remove(root));
    }

    #[test]
    fn a_departed_parent_or_viewer_takes_its_objects() {
        let mut objects = Objects::default();
        let worn = objects.add(spec()).expect("room");
        let on_worn = objects.add(spec()).expect("room");
        let private = objects
            .add(ObjectSpec {
                viewer: Some(3),
                ..spec()
            })
            .expect("room");
        let carried = objects.add(spec()).expect("room");
        let free = objects.add(spec()).expect("room");
        objects
            .attach(worn, ObjectParent::Player(3), [0.0; 3], [0.0; 3], Instant::now())
            .expect("free");
        objects
            .attach(on_worn, ObjectParent::Object(worn), [0.0; 3], [0.0; 3], Instant::now())
            .expect("free");
        objects
            .attach(carried, ObjectParent::Vehicle(7), [0.0; 3], [0.0; 3], Instant::now())
            .expect("free");
        objects.forget_player(3);
        assert!(!objects.contains(worn) && !objects.contains(on_worn) && !objects.contains(private));
        assert!(objects.contains(carried));
        objects.forget_vehicle(7);
        assert!(!objects.contains(carried));
        assert!(objects.contains(free));
    }

    #[test]
    fn the_cap_keeps_a_child_with_its_parent() {
        let mut objects = Objects::default();
        let parent = objects.add(spec()).expect("room");
        let child = objects.add(spec()).expect("room");
        let other = objects.add(spec()).expect("room");
        objects
            .attach(child, ObjectParent::Object(parent), [0.0; 3], [0.0; 3], Instant::now())
            .expect("free");
        let ranked = |order: [u32; 3]| -> Vec<(&Object, f32)> {
            order
                .iter()
                .map(|id| (objects.find(*id).expect("there"), 0.0))
                .collect()
        };
        let kept = |visible: &[(&Object, f32)]| -> Vec<u32> { visible.iter().map(|(o, _)| o.id).collect() };

        let mut visible = ranked([child, other, parent]);
        objects.cap_whole_chains(&mut visible, 2);
        assert_eq!(
            kept(&visible),
            vec![child, parent],
            "the parent pushes out the one between"
        );

        let mut visible = ranked([other, child, parent]);
        objects.cap_whole_chains(&mut visible, 2);
        assert_eq!(
            kept(&visible),
            vec![other, parent],
            "a child that does not fit with its parent stays out"
        );
    }

    #[test]
    fn a_parents_new_interior_sends_the_object_again() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        objects
            .attach(id, ObjectParent::Player(1), [0.0; 3], [0.0; 3], Instant::now())
            .expect("free");
        let players = PlayerSet::default();
        let vehicles = HashSet::new();
        let mut shown = HashMap::new();
        let mut reliable = ReliableEndpoint::new(Instant::now());
        let addr: SocketAddr = "127.0.0.1:1".parse().expect("valid");
        let now = Instant::now();
        let mut pass = |scope: WorldScope, shown: &mut HashMap<u32, ShownObject>| {
            let mut parents = ObjectParents::default();
            parents.players.insert(
                1,
                ParentPlace {
                    pos: [0.0; 3],
                    scope,
                    rot: NO_ROTATION,
                },
            );
            let placed = placements_by_id(objects.place_all(&parents, now));
            let viewer = ObjectViewer {
                id: 1,
                pos: [0.0; 3],
                scope,
                streamed_players: &players,
                streamed_vehicles: &vehicles,
            };
            let mut out = Vec::new();
            objects.reconcile(
                viewer,
                &placed,
                shown,
                &mut reliable,
                addr,
                now,
                &mut out,
                ObjectPass::Regular,
            );
            out
        };
        let inside = WorldScope {
            virtual_world: 0,
            interior: 4,
        };
        assert_eq!(pass(WORLD, &mut shown).len(), 1);
        assert!(pass(WORLD, &mut shown).is_empty(), "nothing changed");
        let sent = pass(inside, &mut shown);
        assert!(
            matches!(
                sent.as_slice(),
                [Send {
                    packet: Outbound::ObjectState {
                        active: true,
                        interior: 4,
                        ..
                    },
                    ..
                }]
            ),
            "{sent:?}"
        );
    }

    fn assert_near(a: [f32; 3], b: [f32; 3]) {
        assert!((0..3).all(|i| (a[i] - b[i]).abs() < 0.01), "{a:?} != {b:?}");
    }

    fn rotation(rot: [f32; 3]) -> [f32; 4] {
        rotation_of_euler(rot[0], rot[1], rot[2])
    }

    // Two rotations are the same if they turn the axes alike, whatever their angles.
    fn assert_same_rotation(a: [f32; 4], b: [f32; 4]) {
        for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
            assert_near(rotate(a, axis), rotate(b, axis));
        }
    }

    #[test]
    fn a_tilted_object_parent_turns_the_offset_about_all_axes() {
        let cases = [
            ([90.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]), // pitch: forward goes up
            ([0.0, 90.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]), // roll: right goes down
        ];
        for (rot, offset, expected) in cases {
            let mut objects = Objects::default();
            let parent = objects.add(ObjectSpec { rot, ..spec() }).expect("room");
            let child = objects.add(spec()).expect("room");
            objects
                .attach(child, ObjectParent::Object(parent), offset, [0.0; 3], Instant::now())
                .expect("free");
            assert_eq!(
                objects.detach(child, &ObjectParents::default(), Instant::now()),
                Some(true)
            );
            let detached = objects.spec(child).expect("there");
            assert_near(detached.pos, expected);
            assert_same_rotation(rotation(detached.rot), rotation(rot));
        }
    }

    #[test]
    fn a_detach_keeps_the_world_pose_under_a_tilted_vehicle_and_object() {
        let mut objects = Objects::default();
        let carried = objects.add(spec()).expect("room");
        let on_it = objects.add(spec()).expect("room");
        let (carried_offset, carried_rot) = ([1.0, 2.0, 3.0], [15.0, -25.0, 35.0]);
        let (offset, rot) = ([2.0, -1.0, 0.5], [10.0, 20.0, 30.0]);
        objects
            .attach(
                carried,
                ObjectParent::Vehicle(1),
                carried_offset,
                carried_rot,
                Instant::now(),
            )
            .expect("free");
        objects
            .attach(on_it, ObjectParent::Object(carried), offset, rot, Instant::now())
            .expect("free");
        let vehicle_pos = [100.0, 50.0, 10.0];
        let vehicle_rot = rotation_of_euler(30.0, 20.0, 40.0);
        let mut parents = ObjectParents::default();
        parents
            .vehicles
            .insert(1, ParentPlace::new(vehicle_pos, WORLD, vehicle_rot));

        let in_vehicle = [0, 1, 2].map(|i| rotate(rotation(carried_rot), offset)[i] + carried_offset[i]);
        let world = rotate(vehicle_rot, in_vehicle);
        let expected_pos = [0, 1, 2].map(|i| world[i] + vehicle_pos[i]);
        let expected_rot = compose(vehicle_rot, compose(rotation(carried_rot), rotation(rot)));

        assert_eq!(objects.detach(on_it, &parents, Instant::now()), Some(true));
        let detached = objects.spec(on_it).expect("there");
        assert_near(detached.pos, expected_pos);
        assert_same_rotation(rotation(detached.rot), expected_rot);
    }

    #[test]
    fn an_attach_in_place_keeps_the_world_pose_under_a_tilted_chain() {
        let mut objects = Objects::default();
        let carried = objects.add(spec()).expect("room");
        let parent = objects
            .add(ObjectSpec {
                pos: [10.0, 20.0, 30.0],
                rot: [25.0, -10.0, 60.0],
                ..spec()
            })
            .expect("room");
        let child = objects
            .add(ObjectSpec {
                pos: [12.0, 18.0, 33.0],
                rot: [5.0, 15.0, -40.0],
                ..spec()
            })
            .expect("room");
        objects
            .attach(
                parent,
                ObjectParent::Object(carried),
                [10.0, 20.0, 30.0],
                [25.0, -10.0, 60.0],
                Instant::now(),
            )
            .expect("free");
        let vehicle_rot = rotation_of_euler(30.0, 20.0, 40.0);
        let mut parents = ObjectParents::default();
        parents
            .vehicles
            .insert(1, ParentPlace::new([100.0, 50.0, 10.0], WORLD, vehicle_rot));
        objects
            .attach(
                carried,
                ObjectParent::Vehicle(1),
                [1.0, 2.0, 3.0],
                [15.0, -25.0, 35.0],
                Instant::now(),
            )
            .expect("free");
        let now = Instant::now();

        let world = |objects: &Objects| {
            let o = objects.find(child).expect("there");
            (
                objects.place(o, &parents, now).expect("placed").pos,
                objects.world_rotation(o, &parents, now).expect("placed"),
            )
        };
        let (pos, rot) = world(&objects);
        objects
            .attach_in_place(child, ObjectParent::Object(parent), &parents, now)
            .expect("free");
        let (pos_after, rot_after) = world(&objects);
        assert_near(pos, pos_after);
        assert_same_rotation(rot, rot_after);

        let far = objects
            .add(ObjectSpec {
                pos: [3000.0, 0.0, 0.0],
                ..spec()
            })
            .expect("room");
        assert_eq!(
            objects.attach_in_place(far, ObjectParent::Object(parent), &parents, now),
            Err(ObjectEditError::TooFar)
        );
        assert_eq!(
            objects.attach_in_place(parent, ObjectParent::Object(child), &parents, now),
            Err(ObjectEditError::Cycle)
        );
    }

    #[test]
    fn a_rotation_straight_up_survives_the_conversion() {
        for rot in [[90.0, 0.0, 40.0], [-90.0, 0.0, -70.0]] {
            assert_same_rotation(rotation(object_rotation_of(rotation(rot))), rotation(rot));
        }
    }

    #[test]
    fn a_vehicle_frame_that_is_no_rotation_does_not_scale_the_offset() {
        let place = ParentPlace::new([0.0; 3], WORLD, [1e30, 1e30, 0.0, 0.0]);
        assert_eq!(place.rot, NO_ROTATION);
        let place = ParentPlace::new([0.0; 3], WORLD, [0.0, 0.0, 0.0, 2.0]);
        assert_eq!(place.rot, NO_ROTATION);
    }

    #[test]
    fn a_detach_takes_the_heading_of_the_whole_chain() {
        let mut objects = Objects::default();
        let carried = objects.add(spec()).expect("room");
        let on_it = objects.add(spec()).expect("room");
        objects
            .attach(
                carried,
                ObjectParent::Vehicle(1),
                [2.0, 0.0, 1.0],
                [0.0, 0.0, 90.0],
                Instant::now(),
            )
            .expect("free");
        objects
            .attach(
                on_it,
                ObjectParent::Object(carried),
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 10.0],
                Instant::now(),
            )
            .expect("free");
        let mut parents = ObjectParents::default();
        parents.vehicles.insert(
            1,
            ParentPlace {
                pos: [100.0, 0.0, 0.0],
                scope: WORLD,
                rot: crate::roster::rotation_of_heading(90.0),
            },
        );
        let now = Instant::now();
        assert_eq!(objects.detach(on_it, &parents, now), Some(true));
        let spec = objects.spec(on_it).expect("there");
        // On the first object: +x turned by 90 is +y. That object: [2, 0] plus that, turned by the vehicle's 90.
        assert!((spec.pos[0] - 99.0).abs() < 0.01, "{:?}", spec.pos);
        assert!((spec.pos[1] - 2.0).abs() < 0.01, "{:?}", spec.pos);
        assert!((spec.pos[2] - 1.0).abs() < 0.01, "{:?}", spec.pos);
        assert!((spec.rot[2] + 170.0).abs() < 0.01, "190 is -170: {:?}", spec.rot);
    }

    #[test]
    fn an_attached_object_stands_at_its_parent_in_the_parents_scope() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        objects
            .attach(id, ObjectParent::Player(1), [0.0, 0.0, 2.0], [0.0; 3], Instant::now())
            .expect("free");
        let inside = WorldScope {
            virtual_world: 5,
            interior: 1,
        };
        let mut parents = ObjectParents::default();
        parents.players.insert(
            1,
            ParentPlace {
                pos: [10.0, 0.0, 0.0],
                scope: inside,
                rot: NO_ROTATION,
            },
        );
        let now = Instant::now();
        let placed = objects.place_all(&parents, now);
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].pos, [10.0, 0.0, 2.0]);
        assert_eq!(placed[0].scope, inside);
        assert_eq!(objects.detach(id, &parents, now), Some(true));
        let spec = objects.spec(id).expect("there");
        assert_eq!((spec.pos, spec.scope, spec.parent), ([10.0, 0.0, 2.0], inside, None));
        assert_eq!(objects.detach(id, &parents, now), Some(false));
    }

    #[test]
    fn an_object_on_a_bone_stands_at_the_root_and_carries_nothing() {
        let mut objects = Objects::default();
        let hat = objects.add(spec()).expect("room");
        let feather = objects.add(spec()).expect("room");
        objects
            .attach(
                hat,
                ObjectParent::PlayerBone(1, PedBone::Head),
                [0.1, 0.0, 0.0],
                [0.0, 90.0, 0.0],
                Instant::now(),
            )
            .expect("free");
        assert_eq!(
            objects.attach(feather, ObjectParent::Object(hat), [0.0; 3], [0.0; 3], Instant::now()),
            Err(ObjectEditError::OnBone)
        );
        assert_eq!(
            objects.check_new_parent(Some(ObjectParent::Object(hat))),
            Err(ObjectEditError::OnBone)
        );
        // Carrying a child, an object does not go onto a bone.
        let base = objects.add(spec()).expect("room");
        objects
            .attach(feather, ObjectParent::Object(base), [0.0; 3], [0.0; 3], Instant::now())
            .expect("free");
        assert_eq!(
            objects.attach(
                base,
                ObjectParent::PlayerBone(1, PedBone::Spine),
                [0.0; 3],
                [0.0; 3],
                Instant::now()
            ),
            Err(ObjectEditError::OnBone)
        );
        let mut parents = ObjectParents::default();
        parents.players.insert(
            1,
            ParentPlace {
                pos: [10.0, 0.0, 0.0],
                scope: WORLD,
                rot: NO_ROTATION,
            },
        );
        let now = Instant::now();
        assert_eq!(
            objects.attach_in_place(base, ObjectParent::PlayerBone(1, PedBone::Head), &parents, now),
            Err(ObjectEditError::OnBone)
        );
        let placed = objects.place_all(&parents, now);
        let at = placed.iter().find(|p| p.id == hat).expect("placed");
        assert_eq!(at.pos, [10.0, 0.0, 0.0]);
        assert_eq!(
            ObjectParent::wire(objects.spec(hat).expect("there").parent),
            (ATTACH_PLAYER, 1, 2)
        );
        // The player's leaving takes it along.
        objects.forget_player(1);
        assert!(!objects.contains(hat));
    }

    #[test]
    fn a_bone_name_round_trips_and_numbers_as_the_wire() {
        for (i, bone) in PedBone::ALL.iter().enumerate() {
            assert_eq!(PedBone::from_name(bone.name()), Some(*bone));
            assert_eq!(bone.wire() as usize, i + 1);
        }
        assert_eq!(PedBone::ALL.len(), crate::protocol::MAX_OBJECT_BONE as usize);
        assert_eq!(PedBone::from_name("jaw"), None);
    }
}
