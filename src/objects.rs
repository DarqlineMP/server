//! Server objects: a model with a transform, moved and attached only by the server. A client gets the nearest ones in
//! its scope and places them itself. See docs/protocol/world.md §ObjectState.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::footprints::{Footprint, Footprints, Kind};
use crate::grid::Grid;
use crate::id_hash::{IdMap, IdSet};
use crate::object_models::{is_weapon_model, model_breakable, model_reach, model_scalable, scale_fits};
use crate::player_set::PlayerSet;
use crate::protocol::{
    ATTACH_NONE, ATTACH_OBJECT, ATTACH_PLAYER, ATTACH_VEHICLE, ObjectMaterial, Outbound, SATCHEL_OBJECT_MODEL,
    object_offset_ok,
};
use crate::reliable::ReliableEndpoint;
use crate::roster::{euler_of_rotation, rotation_of_euler};
use crate::send::Send;
use crate::world_scope::WorldScope;

/// Objects on the server at once.
pub(crate) const MAX_OBJECTS: usize = 65_536;
// Shown to one player at once: what a client holds beside the map's own. See docs/protocol/world.md §ObjectState.
const MAX_SHOWN_OBJECTS: usize = 12_000;
// The side of a square of the grid a pass finds the objects near a viewer in, meters.
const PLACE_CELL: f32 = 250.0;
// Queue room objects leave free: a map shown at once must not refuse the teleport or the chat line behind it.
const OBJECT_QUEUE_RESERVE: usize = 32;
// Of what a landing wants, what must fit ahead of the teleport: the nearest are the floor, and less refuses the teleport.
pub(crate) const LANDING_OBJECTS_REQUIRED: usize = OBJECT_QUEUE_RESERVE - 1;
// A parent chain longer than this has no use and every placement walks it.
pub(crate) const MAX_ATTACH_DEPTH: usize = 8;
// Models at another size in the world at once, each counted once per size: a client keeps a scaled copy of every one.
pub(crate) const MAX_OBJECT_SIZES: usize = 256;
// Models whose materials objects in the world wear at once, each counted once: a client loads every one.
pub(crate) const MAX_MATERIAL_SOURCES: usize = 64;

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
    pub scale: f32, // times the model's size, collision included; 1 = its own size
    // False: players, vehicles and shots pass through it on every copy.
    pub collision: bool,
}

/// Where a moving object's movement ends, `rotation` in degrees, and its speed in m/s.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectMovement {
    pub target: [f32; 3],
    pub rotation: [f32; 3],
    pub speed: f32,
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

pub(crate) fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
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
pub(crate) fn unit_or_none(q: [f32; 4]) -> [f32; 4] {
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
    // The movements that ended within `ENDED_KEPT`, each with when.
    ended: Vec<(Movement, Instant)>,
    rev: u32, // a viewer holding an older one gets the object again
    // Where a free object went before its current pose: a shot claim looks back over the shooter's view.
    trail: Vec<Leg>,
    // What its chain led to before a change of a parent on it, until then: the shooter may not hold the change yet.
    former: Vec<FormerRoot>,
    // Since when it is broken: every copy shows it gone, without collision.
    broken: Option<Instant>,
    // Since when it is whole and collides again: a shot claim never reaches into the time it had no collision.
    solid_since: Option<Instant>,
    // Since when it has its current size: a shot claim reaches by it only from then.
    sized_since: Option<Instant>,
    // The slots it wears differently from its model, by ascending slot.
    materials: Vec<ObjectMaterial>,
    // Grows when the gamemode places or moves it anew: a copy carries its rider only along one movement.
    pose_rev: u32,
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
    // Whole, with its collision on and of a model that has one: a shot can stop at it and a player can stand on it.
    fn solid(&self) -> bool {
        self.broken.is_none() && self.spec.collision && !is_weapon_model(self.spec.model.into())
    }

    // Since when its current reach holds: solid again and at its current size.
    fn reach_since(&self) -> Option<Instant> {
        self.solid_since.max(self.sized_since)
    }

    // How fast a point up to `arm` meters from its origin moved by its own movement at most since `since`, m/s: its way
    // plus its turn. A movement that ended since then counts, as a copy that lags the server's still moves along it.
    fn movement_speed(&self, arm: f32, since: Instant) -> f32 {
        let running = self.movement.map(|m| (m, m.start + m.duration));
        running
            .into_iter()
            .chain(self.ended.iter().copied())
            .filter(|&(m, end)| !m.duration.is_zero() && end >= since)
            .map(|(m, _)| {
                let way = (0..3).map(|i| (m.to[i] - m.from[i]).powi(2)).sum::<f32>().sqrt();
                let turn = (0..3)
                    .map(|i| (m.rot_to[i] - m.rot_from[i]).abs())
                    .fold(0.0, f32::max)
                    .to_radians();
                (way + turn * arm) / m.duration.as_secs_f32()
            })
            .fold(0.0, f32::max)
    }

    // Takes the running movement away, kept with the moment it ended for `movement_speed`; the pose is the caller's.
    fn end_movement(&mut self, now: Instant) {
        self.ended
            .retain(|&(_, end)| now.saturating_duration_since(end) <= ENDED_KEPT);
        if let Some(m) = self.movement.take() {
            self.ended.push((m, now.min(m.start + m.duration)));
        }
    }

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
// How long a movement that ended counts toward the speed of a carrier: past how far a client's copy of a carrier may lag
// the server's (ADR 0128).
const ENDED_KEPT: Duration = Duration::from_secs(1);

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
    Player { id: u32, from: Instant, until: Instant },
    /// The vehicle the chain hung on, over `from..=until`.
    Vehicle { id: u32, from: Instant, until: Instant },
}

/// What an object gives a player who stands on it: its reach at its size, m; how fast the point the body stands on moved
/// at most by the movements of the object and its parents, m/s; and the vehicle its chain hangs on, whose own speed comes
/// on top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ObjectCarrier {
    pub reach: f32,
    pub speed: f32,
    pub vehicle: Option<u32>,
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
    pub players: IdMap<u32, ParentPlace>,
    pub vehicles: IdMap<u32, ParentPlace>,
}

/// One object as this pass sees it: where it stands in the world and in which scope.
#[derive(Clone, Copy)]
pub(crate) struct Placement {
    pos: [f32; 3],
    scope: WorldScope,
}

/// How a pass may use the reliable queue.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ObjectPass {
    /// Leaves the reserve free, hides first.
    Regular,
    /// Ahead of a teleport or spawn: what the player lands on takes the reserve too, all but `keep_free` places for what
    /// follows it on the stream (the teleport or spawn among them), and goes before the hides, which leave the larger of
    /// the reserve and `keep_free`.
    Landing { keep_free: usize },
}

/// One player, as what it is shown depends on it.
#[derive(Clone, Copy)]
pub(crate) struct ObjectViewer<'a> {
    pub id: u32,
    pub pos: [f32; 3],
    pub scope: WorldScope,
    pub streamed_players: &'a PlayerSet,
    pub streamed_vehicles: &'a IdSet<u32>,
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
    /// The satchel's model hangs on no object: clients drop it from an object without collision.
    SatchelOnObject,
    /// The game never breaks this model.
    Unbreakable,
    /// The model keeps its own size.
    FixedSize,
    /// `MAX_OBJECT_SIZES` models at other sizes are in the world already.
    TooManySizes,
    /// Larger than the largest model at its own size.
    TooLarge,
    /// Objects in the world wear the materials of `MAX_MATERIAL_SOURCES` models already.
    TooManyMaterialSources,
}

/// Where every object is in one pass, and a grid to find those near a point.
pub(crate) struct ObjectPlaces {
    by_id: HashMap<u32, Placement>,
    // Ids by scope too: instanced maps at the same coordinates in other worlds are not walked.
    grid: Grid,
    // The longest stream distance of any object: a viewer looks this far around it.
    reach: f32,
}

impl Default for ObjectPlaces {
    fn default() -> Self {
        Self {
            by_id: HashMap::new(),
            grid: Grid::new(PLACE_CELL),
            reach: 0.0,
        }
    }
}

impl ObjectPlaces {
    pub(crate) fn get(&self, id: &u32) -> Option<&Placement> {
        self.by_id.get(id)
    }

    // The objects placed in `scope` within `reach` of `pos` across the ground, and some farther.
    fn near(&self, scope: WorldScope, pos: [f32; 3]) -> Vec<u32> {
        let mut ids = Vec::new();
        self.grid.near(scope, pos, self.reach, &mut ids);
        ids
    }
}

#[derive(Default)]
pub(crate) struct Objects {
    items: BTreeMap<u32, Object>,
    // The objects attached to each object, kept in step with their parents.
    children: HashMap<u32, BTreeSet<u32>>,
    // The objects that started a movement; `advance` drops those whose movement has ended.
    moving: BTreeSet<u32>,
    // Objects at each other size (model, scale bits), and material slots wearing the materials of each model.
    sizes: HashMap<(u16, u32), usize>,
    sources: HashMap<u16, usize>,
    next_id: u32,
    move_ends: Vec<u32>,
    // The object models of the running resources (ADR 0074); the game's own are in object_models.
    resource_models: std::collections::HashMap<u16, ResourceObjectModel>,
    // The reach of the replacement of each replaced game number (ADR 0081).
    replaced_reach: std::collections::HashMap<u16, f32>,
}

/// An object model of a running resource: how far it reaches, whether it breaks: it has a broken look (ADR 0083) or
/// pieces (ADR 0083), and the game model it replaces (ADR 0081).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ResourceObjectModel {
    pub reach: f32,
    pub breakable: bool,
    /// It has hours of the day (ADR 0083).
    pub timed: bool,
    pub replaces: Option<u16>,
}

impl Objects {
    /// Makes `model` the resource model `m`, or no model with None. Objects of a model that goes must have gone first.
    pub(crate) fn set_resource_model(&mut self, model: u16, m: Option<ResourceObjectModel>) {
        match m {
            Some(m) => {
                if let Some(replaced) = m.replaces {
                    self.replaced_reach.insert(replaced, m.reach);
                }
                self.resource_models.insert(model, m);
            }
            None => {
                debug_assert!(self.items.values().all(|o| o.spec.model != model));
                if let Some(replaced) = self.resource_models.remove(&model).and_then(|m| m.replaces) {
                    self.replaced_reach.remove(&replaced);
                }
            }
        }
    }

    pub(crate) fn is_resource_model(&self, model: u16) -> bool {
        self.resource_models.contains_key(&model)
    }

    /// True if `model` is a resource object model with hours of the day (ADR 0083).
    pub(crate) fn is_timed_resource_model(&self, model: u16) -> bool {
        self.resource_models.get(&model).is_some_and(|m| m.timed)
    }

    /// The objects of the models `models`.
    pub(crate) fn of_models(&self, models: &[u16]) -> Vec<u32> {
        self.items
            .values()
            .filter(|o| models.contains(&o.spec.model))
            .map(|o| o.id)
            .collect()
    }

    // A replaced number reaches as far as the larger of its two models: a client that has not loaded the replacement
    // collides with the game's model.
    fn reach_of(&self, model: u16) -> Option<f32> {
        let reach = model_reach(model).or_else(|| self.resource_models.get(&model).map(|m| m.reach))?;
        Some(self.replaced_reach.get(&model).map_or(reach, |&r| reach.max(r)))
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn add(&mut self, spec: ObjectSpec) -> Option<u32> {
        if self.items.len() >= MAX_OBJECTS {
            return None;
        }
        // Past u32::MAX ids start over at 1, skipping those still taken.
        let mut id = self.next_id;
        loop {
            id = id.checked_add(1).unwrap_or(1);
            if !self.items.contains_key(&id) {
                break;
            }
        }
        self.next_id = id;
        if let Some(ObjectParent::Object(parent)) = spec.parent {
            self.children.entry(parent).or_default().insert(id);
        }
        if spec.scale != 1.0 {
            *self.sizes.entry((spec.model, spec.scale.to_bits())).or_default() += 1;
        }
        let object = Object {
            id,
            spec,
            movement: None,
            ended: Vec::new(),
            rev: 1,
            trail: Vec::new(),
            former: Vec::new(),
            broken: None,
            solid_since: None,
            sized_since: None,
            materials: Vec::new(),
            pose_rev: 1,
        };
        self.items.insert(id, object);
        Some(id)
    }

    pub(crate) fn has_room(&self) -> bool {
        self.items.len() < MAX_OBJECTS
    }

    pub(crate) fn room(&self) -> usize {
        MAX_OBJECTS.saturating_sub(self.items.len())
    }

    fn find(&self, id: u32) -> Option<&Object> {
        self.items.get(&id)
    }

    fn find_mut(&mut self, id: u32) -> Option<&mut Object> {
        self.items.get_mut(&id)
    }

    // The objects attached to `id` now.
    fn children_of(&self, id: u32) -> impl Iterator<Item = &Object> + '_ {
        self.children
            .get(&id)
            .into_iter()
            .flatten()
            .filter_map(|child| self.items.get(child))
    }

    // Takes `id` off the children of the object it hangs on, before its parent changes or it goes.
    fn unlink(&mut self, id: u32) {
        let Some(ObjectParent::Object(up)) = self.find(id).and_then(|o| o.spec.parent) else {
            return;
        };
        if let Some(children) = self.children.get_mut(&up) {
            children.remove(&id);
            if children.is_empty() {
                self.children.remove(&up);
            }
        }
    }

    pub(crate) fn contains(&self, id: u32) -> bool {
        self.find(id).is_some()
    }

    /// Whether other objects hang on `id` now.
    pub(crate) fn carries(&self, id: u32) -> bool {
        self.children_of(id).next().is_some()
    }

    pub(crate) fn spec(&self, id: u32) -> Option<ObjectSpec> {
        self.find(id).map(|o| o.spec)
    }

    pub(crate) fn rev(&self, id: u32) -> Option<u32> {
        self.find(id).map(|o| o.rev)
    }

    #[cfg(test)]
    fn pose_rev(&self, id: u32) -> u32 {
        self.find(id).map_or(0, |o| o.pose_rev)
    }

    /// The running movement; Some(None) while the object stands, None if it is gone.
    pub(crate) fn movement(&self, id: u32) -> Option<Option<ObjectMovement>> {
        self.find(id).map(|o| {
            o.movement.map(|m| {
                let distance = (0..3).map(|i| (m.to[i] - m.from[i]).powi(2)).sum::<f32>().sqrt();
                ObjectMovement {
                    target: m.to,
                    rotation: m.rot_to,
                    speed: distance / m.duration.as_secs_f32(),
                }
            })
        })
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
        if !model_breakable(o.spec.model) && !self.resource_models.get(&o.spec.model).is_some_and(|m| m.breakable) {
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
            o.solid_since = Some(now);
        }
        o.rev = o.rev.wrapping_add(1);
        Ok(true)
    }

    pub(crate) fn has_collision(&self, id: u32) -> Option<bool> {
        self.find(id).map(|o| o.spec.collision)
    }

    /// Turns the object's collision on or off on every copy. Ok(false) when it already is so.
    pub(crate) fn set_collision(&mut self, id: u32, on: bool, now: Instant) -> Result<bool, ObjectEditError> {
        let o = self.find(id).ok_or(ObjectEditError::NotFound)?;
        if o.spec.collision == on {
            return Ok(false);
        }
        // Where it stood solid up to now stays a target over the shooter's view, as when it breaks.
        if !on {
            self.keep_former_root(id, now);
        }
        let o = self.find_mut(id).ok_or(ObjectEditError::NotFound)?;
        o.spec.collision = on;
        if on {
            o.solid_since = Some(now);
        }
        o.rev = o.rev.wrapping_add(1);
        Ok(true)
    }

    pub(crate) fn scale(&self, id: u32) -> Option<f32> {
        self.find(id).map(|o| o.spec.scale)
    }

    /// Whether an object of `model` at `scale`, in place of object `except`, keeps the models at other sizes within
    /// `MAX_OBJECT_SIZES`.
    pub(crate) fn size_room(&self, model: u16, scale: f32, except: Option<u32>) -> bool {
        if scale == 1.0 {
            return true;
        }
        let size = (model, scale.to_bits());
        let mut taken = self.sizes.len();
        let mut there = self.sizes.contains_key(&size);
        // The size `except` alone holds is free once it changes.
        if let Some(o) = except.and_then(|id| self.find(id)).filter(|o| o.spec.scale != 1.0) {
            let own = (o.spec.model, o.spec.scale.to_bits());
            if self.sizes.get(&own) == Some(&1) {
                taken -= 1;
                there &= own != size;
            }
        }
        there || taken < MAX_OBJECT_SIZES
    }

    /// The look of slot `slot`: None when it wears its model's.
    pub(crate) fn material(&self, id: u32, slot: u8) -> Option<Option<ObjectMaterial>> {
        self.find(id)
            .map(|o| o.materials.iter().find(|m| m.slot == slot).copied())
    }

    /// Whether new objects at the sizes `sizes` (model, scale), wearing the materials of the models `sources`, fit with
    /// the objects there are: within `MAX_OBJECT_SIZES` models at other sizes and `MAX_MATERIAL_SOURCES` material
    /// models.
    pub(crate) fn looks_room(
        &self,
        sizes: impl IntoIterator<Item = (u16, f32)>,
        sources: impl IntoIterator<Item = u16>,
    ) -> bool {
        let new_sizes: HashSet<(u16, u32)> = sizes
            .into_iter()
            .filter(|(_, scale)| *scale != 1.0)
            .map(|(m, s)| (m, s.to_bits()))
            .filter(|size| !self.sizes.contains_key(size))
            .collect();
        let new_sources: HashSet<u16> = sources
            .into_iter()
            .filter(|model| !self.sources.contains_key(model))
            .collect();
        self.sizes.len() + new_sizes.len() <= MAX_OBJECT_SIZES
            && self.sources.len() + new_sources.len() <= MAX_MATERIAL_SOURCES
    }

    /// Whether objects may wear the materials of `model`, slot `slot` of object `id` taking them: they keep the models
    /// whose materials they wear within `MAX_MATERIAL_SOURCES`.
    pub(crate) fn material_source_room(&self, model: u16, id: u32, slot: u8) -> bool {
        let mut taken = self.sources.len();
        let mut there = self.sources.contains_key(&model);
        // The source the slot alone wears is free once it changes.
        let own = self
            .find(id)
            .and_then(|o| o.materials.iter().find(|m| m.slot == slot))
            .and_then(|m| m.source)
            .map(|(source, _)| source);
        if let Some(own) = own
            && self.sources.get(&own) == Some(&1)
        {
            taken -= 1;
            there &= own != model;
        }
        there || taken < MAX_MATERIAL_SOURCES
    }

    /// Gives slot `slot` the look `look`, or its model's own with None; the caller checks the look. Ok(false) when it
    /// already is so.
    pub(crate) fn set_material(
        &mut self,
        id: u32,
        slot: u8,
        look: Option<ObjectMaterial>,
    ) -> Result<bool, ObjectEditError> {
        let o = self.find(id).ok_or(ObjectEditError::NotFound)?;
        let look = look.map(|m| ObjectMaterial { slot, ..m });
        if o.materials.iter().find(|m| m.slot == slot).copied() == look {
            return Ok(false);
        }
        if let Some((model, _)) = look.and_then(|m| m.source)
            && !self.material_source_room(model, id, slot)
        {
            return Err(ObjectEditError::TooManyMaterialSources);
        }
        let o = self.items.get_mut(&id).ok_or(ObjectEditError::NotFound)?;
        if let Some((source, _)) = o.materials.iter().find(|m| m.slot == slot).and_then(|m| m.source) {
            forget(&mut self.sources, source);
        }
        o.materials.retain(|m| m.slot != slot);
        if let Some(look) = look {
            let at = o.materials.partition_point(|m| m.slot < slot);
            o.materials.insert(at, look);
            if let Some((source, _)) = look.source {
                *self.sources.entry(source).or_default() += 1;
            }
        }
        o.rev = o.rev.wrapping_add(1);
        Ok(true)
    }

    /// Shows the object at `scale` times its model's size, its collision included. Ok(false) when it already is so.
    pub(crate) fn set_scale(&mut self, id: u32, scale: f32, now: Instant) -> Result<bool, ObjectEditError> {
        let o = self.find(id).ok_or(ObjectEditError::NotFound)?;
        if o.spec.scale == scale {
            return Ok(false);
        }
        if !model_scalable(o.spec.model) {
            return Err(ObjectEditError::FixedSize);
        }
        if !scale_fits(o.spec.model, scale) {
            return Err(ObjectEditError::TooLarge);
        }
        if !self.size_room(o.spec.model, scale, Some(id)) {
            return Err(ObjectEditError::TooManySizes);
        }
        // A shot claim from before the change reaches as far as the old size did.
        self.keep_former_root(id, now);
        let o = self.items.get_mut(&id).ok_or(ObjectEditError::NotFound)?;
        if o.spec.scale != 1.0 {
            forget(&mut self.sizes, (o.spec.model, o.spec.scale.to_bits()));
        }
        if scale != 1.0 {
            *self.sizes.entry((o.spec.model, scale.to_bits())).or_default() += 1;
        }
        o.spec.scale = scale;
        o.sized_since = Some(now);
        o.rev = o.rev.wrapping_add(1);
        Ok(true)
    }

    /// Gives the object `model` (the caller checks it is one an object can have), whole and in its model's material
    /// looks, at the scale it has (ADR 0105). Ok(false) when it already has that model.
    pub(crate) fn set_model(&mut self, id: u32, model: u16, now: Instant) -> Result<bool, ObjectEditError> {
        let o = self.find(id).ok_or(ObjectEditError::NotFound)?;
        if o.spec.model == model {
            return Ok(false);
        }
        if model == SATCHEL_OBJECT_MODEL && matches!(o.spec.parent, Some(ObjectParent::Object(_))) {
            return Err(ObjectEditError::SatchelOnObject);
        }
        let scale = o.spec.scale;
        if scale != 1.0 {
            // A resource model keeps its own size (ADR 0074).
            if self.resource_models.contains_key(&model) || !model_scalable(model) {
                return Err(ObjectEditError::FixedSize);
            }
            if !scale_fits(model, scale) {
                return Err(ObjectEditError::TooLarge);
            }
            if !self.size_room(model, scale, Some(id)) {
                return Err(ObjectEditError::TooManySizes);
            }
        }
        // A shot claim from before the change reaches as far as the old model did.
        self.keep_former_root(id, now);
        let o = self.items.get_mut(&id).ok_or(ObjectEditError::NotFound)?;
        if scale != 1.0 {
            forget(&mut self.sizes, (o.spec.model, scale.to_bits()));
            *self.sizes.entry((model, scale.to_bits())).or_default() += 1;
        }
        for (source, _) in o.materials.drain(..).filter_map(|m| m.source) {
            forget(&mut self.sources, source);
        }
        if o.broken.take().is_some() {
            o.solid_since = Some(now);
        }
        o.spec.model = model;
        o.sized_since = Some(now);
        o.rev = o.rev.wrapping_add(1);
        Ok(true)
    }

    /// What object `id` gives a player who stands `arm` meters from its origin (ADR 0128), with the fastest its chain moved
    /// that point since `since`; None for no such object, one that is not solid, one on a bone or one whose chain hangs on
    /// a player.
    pub(crate) fn carrier(&self, id: u32, arm: f32, since: Instant) -> Option<ObjectCarrier> {
        let object = self.find(id)?;
        if !object.solid() || on_bone(object) {
            return None;
        }
        let reach = self.reach_of(object.spec.model)? * object.spec.scale;
        let (mut speed, mut arm, mut at) = (0.0, arm, object);
        loop {
            speed += at.movement_speed(arm, since);
            arm += at.spec.pos.iter().map(|c| c * c).sum::<f32>().sqrt();
            match at.spec.parent {
                None => {
                    return Some(ObjectCarrier {
                        reach,
                        speed,
                        vehicle: None,
                    });
                }
                Some(ObjectParent::Vehicle(v)) => {
                    return Some(ObjectCarrier {
                        reach,
                        speed,
                        vehicle: Some(v),
                    });
                }
                Some(ObjectParent::Player(_) | ObjectParent::PlayerBone(..)) => return None,
                Some(ObjectParent::Object(up)) => at = self.find(up)?,
            }
        }
    }

    /// The speed of the fastest object moving within `radius` of `pos` in `scope`, m/s (0 with none): a player or vehicle
    /// on it or on what hangs on it goes along. One that is not solid and carries nothing solid carries no one.
    pub(crate) fn moving_speed_near(&self, pos: [f32; 3], scope: WorldScope, radius: f32, now: Instant) -> f32 {
        self.moving
            .iter()
            .filter_map(|id| self.items.get(id))
            .filter(|o| o.spec.scope == scope)
            .filter_map(|o| {
                let m = o.movement.as_ref()?;
                let at = lerp(m.from, m.to, m.progress(now));
                let near = (0..3).map(|i| (at[i] - pos[i]).powi(2)).sum::<f32>() <= radius * radius;
                let way = (0..3).map(|i| (m.to[i] - m.from[i]).powi(2)).sum::<f32>().sqrt();
                (near && self.solid_below(o, MAX_ATTACH_DEPTH)).then_some(way / m.duration.as_secs_f32())
            })
            .fold(0.0, f32::max)
    }

    /// What a shot that claims to have hit the object over `since..=now` may have ended near, and how near: the model's
    /// reach and every offset up to the root of its chain, now and before a parent change, a break or a loss of collision
    /// within the view, each only while the object was whole and collided. Never on a bone: clients hold it there without
    /// collision.
    pub(crate) fn shot_marks(&self, id: u32, since: Instant, now: Instant) -> Vec<(ShotMark, f32)> {
        let Some(object) = self.find(id) else {
            return Vec::new();
        };
        let current = object
            .solid()
            .then(|| self.root_of(object, now))
            .flatten()
            .map(|(root, reach)| FormerRoot {
                root,
                reach,
                from: object.reach_since(),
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
                    Root::Vehicle(v) => ShotMark::Vehicle {
                        id: *v,
                        from,
                        until: f.until,
                    },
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
        let mut reach = self.reach_of(object.spec.model)? * object.spec.scale;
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
            level = level.iter().flat_map(|&p| self.children_of(p)).map(|o| o.id).collect();
            if level.is_empty() {
                break;
            }
            chain.extend(&level);
        }
        for i in chain {
            self.keep_former_root(i, now);
        }
    }

    // Before what the chain of `id` leads to changes, or it breaks or loses its collision: where it led while solid up to
    // now. An object without collision left its mark when it lost it.
    fn keep_former_root(&mut self, id: u32, now: Instant) {
        let Some(object) = self.find(id).filter(|o| o.solid()) else {
            return;
        };
        let from = object.reach_since();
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
        let gone: Vec<u32> = self.items.values().filter(|o| gone(o)).map(|o| o.id).collect();
        self.remove_all(gone)
    }

    // Removes `ids` and what hangs on them.
    fn remove_all(&mut self, ids: Vec<u32>) -> bool {
        let mut removed: HashSet<u32> = ids.iter().copied().collect();
        // Down the attach chains: each round takes one level, and chains are at most MAX_ATTACH_DEPTH long.
        let mut level = ids;
        for _ in 0..=MAX_ATTACH_DEPTH {
            level = level
                .iter()
                .flat_map(|&p| self.children_of(p))
                .map(|o| o.id)
                .filter(|id| !removed.contains(id))
                .collect();
            if level.is_empty() {
                break;
            }
            removed.extend(&level);
        }
        let mut any = false;
        for id in removed {
            self.unlink(id);
            self.children.remove(&id);
            self.moving.remove(&id);
            let Some(o) = self.items.remove(&id) else {
                continue;
            };
            any = true;
            if o.spec.scale != 1.0 {
                forget(&mut self.sizes, (o.spec.model, o.spec.scale.to_bits()));
            }
            for (source, _) in o.materials.iter().filter_map(|m| m.source) {
                forget(&mut self.sources, source);
            }
        }
        any
    }

    /// Removes the object and what hangs on it.
    pub(crate) fn remove(&mut self, id: u32) -> bool {
        self.contains(id) && self.remove_all(vec![id])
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
        o.pose_rev = o.pose_rev.wrapping_add(1);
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
        o.pose_rev = o.pose_rev.wrapping_add(1);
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
        let o = self.items.get_mut(&id).ok_or(ObjectEditError::NotFound)?;
        if o.spec.parent.is_some() {
            return Err(ObjectEditError::Attached);
        }
        o.close_leg(now);
        let (from, rot_from) = o.pose(now);
        o.spec.pos = from;
        o.spec.rot = rot_from;
        o.end_movement(now);
        o.movement = Some(Movement {
            from,
            to,
            rot_from,
            rot_to,
            start: now,
            duration,
        });
        self.moving.insert(id);
        o.rev = o.rev.wrapping_add(1);
        o.pose_rev = o.pose_rev.wrapping_add(1);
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
        o.end_movement(now);
        o.rev = o.rev.wrapping_add(1);
        o.pose_rev = o.pose_rev.wrapping_add(1);
        Some(true)
    }

    /// Ends the movements past their time. A viewer already holds the end pose, so nothing is sent again.
    pub(crate) fn advance(&mut self, now: Instant) {
        let items = &mut self.items;
        for id in &self.moving {
            let Some(o) = items.get_mut(id) else {
                continue;
            };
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
                o.end_movement(now);
                self.move_ends.push(o.id);
            }
        }
        self.moving
            .retain(|id| items.get(id).is_some_and(|o| o.movement.is_some()));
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

    // Whether it or something up to `limit` levels below it is solid.
    fn solid_below(&self, object: &Object, limit: usize) -> bool {
        object.solid() || (limit > 0 && self.children_of(object.id).any(|o| self.solid_below(o, limit - 1)))
    }

    // How many levels hang below this object, itself not counted.
    fn levels_below(&self, id: u32, limit: usize) -> usize {
        if limit == 0 {
            return 0;
        }
        self.children_of(id)
            .map(|o| 1 + self.levels_below(o.id, limit - 1))
            .max()
            .unwrap_or(0)
    }

    /// Whether `parent` can carry a new object of `model`: a parent object exists and has room in the chain.
    pub(crate) fn check_new_parent(&self, model: u16, parent: Option<ObjectParent>) -> Result<(), ObjectEditError> {
        if let Some(ObjectParent::Object(id)) = parent {
            let above = self.find(id).ok_or(ObjectEditError::ParentNotFound)?;
            if on_bone(above) {
                return Err(ObjectEditError::OnBone);
            }
            if model == SATCHEL_OBJECT_MODEL {
                return Err(ObjectEditError::SatchelOnObject);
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
        if matches!(parent, ObjectParent::Object(_))
            && self.find(id).is_some_and(|o| o.spec.model == SATCHEL_OBJECT_MODEL)
        {
            return Err(ObjectEditError::SatchelOnObject);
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
        self.unlink(id);
        if let ObjectParent::Object(up) = parent {
            self.children.entry(up).or_default().insert(id);
        }
        let o = self.find_mut(id).ok_or(ObjectEditError::NotFound)?;
        o.spec.parent = Some(parent);
        o.spec.pos = pos;
        o.spec.rot = rot;
        o.movement = None;
        o.trail.clear();
        o.rev = o.rev.wrapping_add(1);
        o.pose_rev = o.pose_rev.wrapping_add(1);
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
        self.unlink(id);
        let o = self.find_mut(id)?;
        if let (Some(at), Some(rot)) = (at, rot) {
            o.spec.pos = at.pos;
            o.spec.rot = object_rotation_of(rot);
            o.spec.scope = at.scope;
        }
        o.spec.parent = None;
        o.trail.clear();
        o.rev = o.rev.wrapping_add(1);
        o.pose_rev = o.pose_rev.wrapping_add(1);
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
        Some(Placement { pos, scope })
    }

    /// Where object `id` is in the world and which way it faces; None while it or a parent of it is unknown. One on a
    /// bone counts as at its player's origin.
    pub(crate) fn world_place(&self, id: u32, parents: &ObjectParents, now: Instant) -> Option<ParentPlace> {
        let object = self.find(id)?;
        let place = self.place(object, parents, now)?;
        let rot = self.world_rotation(object, parents, now)?;
        Some(ParentPlace {
            pos: place.pos,
            scope: place.scope,
            rot,
        })
    }

    /// Every object's place of this pass, with the grid to find them by. An object whose parent is unknown has none.
    pub(crate) fn places(&self, parents: &ObjectParents, now: Instant) -> ObjectPlaces {
        let mut places = ObjectPlaces::default();
        self.places_into(parents, now, &mut places);
        places
    }

    /// `places` into the buffers of an earlier pass.
    pub(crate) fn places_into(&self, parents: &ObjectParents, now: Instant, places: &mut ObjectPlaces) {
        places.by_id.clear();
        places.grid.clear();
        places.reach = 0.0;
        for o in self.items.values() {
            let Some(place) = self.place(o, parents, now) else {
                continue;
            };
            places.reach = places.reach.max(o.spec.stream_distance);
            places.grid.insert(place.scope, place.pos, o.id);
            places.by_id.insert(o.id, place);
        }
    }

    /// The footprints of the objects as `placed` placed them.
    pub(crate) fn footprints(&self, placed: &ObjectPlaces, out: &mut Footprints) {
        for o in self.items.values() {
            if let Some(place) = placed.get(&o.id) {
                let footprint = Footprint {
                    scope: place.scope,
                    pos: place.pos,
                    reach: o.spec.stream_distance,
                    stamp: u64::from(o.rev),
                };
                out.add(Kind::Object, o.id, footprint);
            }
        }
    }

    fn may_show(&self, object: &Object, viewer: &ObjectViewer<'_>, placed: &ObjectPlaces) -> bool {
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

    fn visible_to(&self, viewer: &ObjectViewer<'_>, placed: &ObjectPlaces) -> Vec<(&Object, f32)> {
        let mut visible: Vec<(&Object, f32)> = placed
            .near(viewer.scope, viewer.pos)
            .into_iter()
            .filter_map(|id| self.items.get(&id))
            .filter(|o| self.may_show(o, viewer, placed))
            .filter_map(|o| Some((o, dist2(placed.get(&o.id)?.pos, viewer.pos))))
            .collect();
        // Always in order, not only over the cap: the queue room goes to the nearest, the older first at one distance.
        visible.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.id.cmp(&b.0.id)));
        self.cap_whole_chains(&mut visible, MAX_SHOWN_OBJECTS);
        visible
    }

    /// What `viewer` should hold: how many of them it does not hold yet, and their ids.
    pub(crate) fn wanted_by(
        &self,
        viewer: &ObjectViewer<'_>,
        placed: &ObjectPlaces,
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
        placed: &ObjectPlaces,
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
        let mut hidden = 0;
        // Hides the next of `stale`; false when none is left or the queue has no room for it.
        let mut hide_one = |shown: &mut HashMap<u32, ShownObject>,
                            reliable: &mut ReliableEndpoint<Outbound>,
                            out: &mut Vec<Send>,
                            keep_free: usize| {
            let Some(id) = stale.get(hidden) else {
                return false;
            };
            if reliable.droppable_room() <= keep_free {
                return false;
            }
            let Some(packet) = reliable.enqueue(now, |event_id| object_hide(event_id, *id)) else {
                return false;
            };
            hidden += 1;
            shown.remove(id);
            out.push(Send::one(addr, packet));
            true
        };
        match pass {
            ObjectPass::Regular => {
                // Under the same room: a player leaving a dense map must still get its teleport queued after them.
                while hide_one(shown, reliable, out, OBJECT_QUEUE_RESERVE) {}
                if hidden == stale.len() {
                    show(
                        &visible,
                        placed,
                        shown,
                        reliable,
                        addr,
                        now,
                        out,
                        OBJECT_QUEUE_RESERVE,
                        &mut |_, _, _| false,
                    );
                }
            }
            ObjectPass::Landing { keep_free } => {
                // What the player lands on goes first; at the client's cap each new show hides one it leaves behind.
                let keep_free = keep_free.max(1);
                show(
                    &visible,
                    placed,
                    shown,
                    reliable,
                    addr,
                    now,
                    out,
                    keep_free,
                    &mut |shown, reliable, out| hide_one(shown, reliable, out, keep_free),
                );
                while hide_one(shown, reliable, out, keep_free.max(OBJECT_QUEUE_RESERVE)) {}
            }
        }
    }
}

// The client's room for one more object: frees a place it holds, or false.
type MakeRoom<'a> =
    dyn FnMut(&mut HashMap<u32, ShownObject>, &mut ReliableEndpoint<Outbound>, &mut Vec<Send>) -> bool + 'a;

// Sends what `shown` lacks of `visible`, in its order, leaving `keep_free` places of the queue. A new object past the
// client's cap needs `make_room` first.
#[allow(clippy::too_many_arguments)]
fn show(
    visible: &[(&Object, f32)],
    placed: &ObjectPlaces,
    shown: &mut HashMap<u32, ShownObject>,
    reliable: &mut ReliableEndpoint<Outbound>,
    addr: SocketAddr,
    now: Instant,
    out: &mut Vec<Send>,
    keep_free: usize,
    make_room: &mut MakeRoom<'_>,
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
        if !shown.contains_key(&o.id) && shown.len() >= MAX_SHOWN_OBJECTS && !make_room(shown, reliable, out) {
            return;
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
            collision: o.spec.collision,
            scale: o.spec.scale,
            pose_rev: o.pose_rev,
            materials: o.materials.clone(),
        });
        let Some(packet) = packet else {
            return;
        };
        shown.insert(o.id, holds);
        out.push(Send::one(addr, packet));
    }
}

// One fewer of `key`, gone at none.
fn forget<K: std::hash::Hash + Eq>(counts: &mut HashMap<K, usize>, key: K) {
    if let Some(n) = counts.get_mut(&key) {
        *n -= 1;
        if *n == 0 {
            counts.remove(&key);
        }
    }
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
        collision: false,
        scale: 1.0,
        pose_rev: 0,
        materials: Vec::new(),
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
        instance: 0,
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
            scale: 1.0,
            collision: true,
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
    fn only_a_new_place_or_movement_changes_the_pose_revision() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let now = Instant::now();
        let to = [10.0, 0.0, 0.0];
        objects
            .start_move(id, to, [0.0; 3], Duration::from_secs(10), now)
            .expect("free");
        let moving = objects.pose_rev(id);
        let look = ObjectMaterial {
            slot: 0,
            color: Some(1),
            source: None,
        };
        objects.set_material(id, 0, Some(look)).expect("found");
        objects.set_scale(id, 2.0, now).expect("scalable");
        assert_eq!(objects.pose_rev(id), moving, "shown again along the same movement");
        // Put elsewhere, then sent off to the same end: another way there.
        objects.set_position(id, [-30.0, 0.0, 0.0], now);
        objects
            .start_move(id, to, [0.0; 3], Duration::from_secs(10), now)
            .expect("free");
        assert_ne!(objects.pose_rev(id), moving);
        let rerouted = objects.pose_rev(id);
        objects.stop_move(id, now);
        assert_ne!(objects.pose_rev(id), rerouted);
    }

    #[test]
    fn a_material_look_replaces_its_slot_and_a_repeat_sends_nothing() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let look = |color: u32| ObjectMaterial {
            slot: 0,
            color: Some(color),
            source: None,
        };
        let rev = objects.rev(id);
        assert_eq!(objects.set_material(id, 3, Some(look(1))), Ok(true));
        assert_eq!(objects.set_material(id, 1, Some(look(2))), Ok(true));
        assert_ne!(objects.rev(id), rev, "viewers get it again");
        let worn_rev = objects.rev(id);
        assert_eq!(objects.set_material(id, 1, Some(look(2))), Ok(false));
        assert_eq!(objects.rev(id), worn_rev, "a repeat sends nothing");
        assert_eq!(
            objects.material(id, 3),
            Some(Some(ObjectMaterial { slot: 3, ..look(1) })),
            "the slot is the one it was set at"
        );
        let slots: Vec<u8> = objects
            .find(id)
            .expect("object")
            .materials
            .iter()
            .map(|m| m.slot)
            .collect();
        assert_eq!(slots, [1, 3], "by ascending slot");
        assert_eq!(objects.set_material(id, 3, None), Ok(true));
        assert_eq!(objects.material(id, 3), Some(None));
        assert_eq!(objects.set_material(id, 3, None), Ok(false), "its model's look already");
        assert_eq!(objects.set_material(99, 0, None), Err(ObjectEditError::NotFound));
    }

    #[test]
    fn each_material_source_model_counts_once_against_the_limit() {
        let mut objects = Objects::default();
        let source = |model: u16| ObjectMaterial {
            slot: 0,
            color: None,
            source: Some((model, 0)),
        };
        for model in 0..MAX_MATERIAL_SOURCES as u16 {
            let id = objects.add(spec()).expect("room");
            assert_eq!(objects.set_material(id, 0, Some(source(1000 + model))), Ok(true));
        }
        let other = objects.add(spec()).expect("room");
        assert_eq!(
            objects.set_material(other, 0, Some(source(5000))),
            Err(ObjectEditError::TooManyMaterialSources)
        );
        assert_eq!(
            objects.set_material(other, 0, Some(source(1000))),
            Ok(true),
            "a model in use already"
        );
        let worn = objects.add(spec()).expect("room");
        assert_eq!(objects.set_material(worn, 0, Some(source(1001))), Ok(true));
        assert_eq!(objects.set_material(worn, 0, Some(source(1001))), Ok(false));
        assert_eq!(
            objects.set_material(worn, 0, Some(source(5000))),
            Err(ObjectEditError::TooManyMaterialSources)
        );
    }

    #[test]
    fn a_new_scale_is_shown_again_and_a_repeat_sends_nothing() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let rev = objects.rev(id);
        assert_eq!(objects.set_scale(id, 2.0, Instant::now()), Ok(true));
        assert_eq!(objects.scale(id), Some(2.0));
        let scaled_rev = objects.rev(id);
        assert_ne!(rev, scaled_rev, "viewers get it again");
        assert_eq!(objects.set_scale(id, 2.0, Instant::now()), Ok(false));
        assert_eq!(objects.rev(id), scaled_rev, "a repeat sends nothing");
        assert_eq!(
            objects.set_scale(99, 2.0, Instant::now()),
            Err(ObjectEditError::NotFound)
        );
    }

    #[test]
    fn a_new_model_comes_whole_at_the_same_size_without_the_old_looks() {
        let mut objects = Objects::default();
        let now = Instant::now();
        let id = objects.add(barrel()).expect("room");
        objects.set_scale(id, 2.0, now).expect("scalable");
        objects.set_broken(id, true, now).expect("breakable");
        let look = ObjectMaterial {
            slot: 0,
            color: Some(0xFF0000),
            source: Some((3095, 0)),
        };
        objects.set_material(id, 0, Some(look)).expect("room");
        let rev = objects.rev(id);
        assert_eq!(objects.set_model(id, 3095, now), Ok(true));
        assert_ne!(objects.rev(id), rev, "viewers get it again");
        assert_eq!(objects.spec(id).map(|s| (s.model, s.scale)), Some((3095, 2.0)));
        assert_eq!(objects.is_broken(id), Some(false));
        assert_eq!(objects.material(id, 0), Some(None));
        assert!(objects.sources.is_empty(), "the old look's source model is free again");
        assert_eq!(objects.sizes.get(&(1225, 2.0f32.to_bits())), None);
        assert_eq!(objects.sizes.get(&(3095, 2.0f32.to_bits())), Some(&1));
        assert_eq!(objects.set_model(id, 3095, now), Ok(false), "a repeat sends nothing");
        assert_eq!(
            objects.set_model(id, 738, now),
            Err(ObjectEditError::FixedSize),
            "a model that keeps its own size takes no other"
        );
        assert_eq!(objects.set_model(99, 3095, now), Err(ObjectEditError::NotFound));
    }

    #[test]
    fn a_model_with_a_damaged_look_keeps_its_size() {
        let mut objects = Objects::default();
        let tree = objects.add(ObjectSpec { model: 738, ..spec() }).expect("room");
        assert_eq!(
            objects.set_scale(tree, 2.0, Instant::now()),
            Err(ObjectEditError::FixedSize)
        );
        assert_eq!(
            objects.set_scale(tree, 1.0, Instant::now()),
            Ok(false),
            "its own size is no change"
        );
    }

    #[test]
    fn each_model_and_size_counts_once_against_the_limit() {
        let mut objects = Objects::default();
        let sizes: Vec<u32> = (0..MAX_OBJECT_SIZES)
            .map(|i| {
                let id = objects.add(spec()).expect("room");
                let scale = 1.5 + i as f32 * 0.01;
                objects.set_scale(id, scale, Instant::now()).expect("within the limit");
                id
            })
            .collect();
        let more = objects.add(spec()).expect("room");
        assert_eq!(
            objects.set_scale(more, 9.0, Instant::now()),
            Err(ObjectEditError::TooManySizes)
        );
        assert_eq!(objects.set_scale(more, 1.5, Instant::now()), Ok(true), "a size in use");
        assert!(!objects.size_room(1225, 1.5, None), "another model is another count");
        // The only object at its size takes another one: the count stays.
        let last = *sizes.last().expect("some");
        assert_eq!(objects.set_scale(last, 9.0, Instant::now()), Ok(true));
        assert!(!objects.size_room(3095, 7.0, None));
        objects.remove(last);
        assert!(objects.size_room(3095, 7.0, None), "a size goes with its last object");
        assert!(
            objects.looks_room([(3095, 7.0), (3095, 1.0)], []),
            "the free size, and none for its own"
        );
        assert!(
            !objects.looks_room([(3095, 7.0), (3095, 8.0)], []),
            "two new sizes, one place"
        );
    }

    #[test]
    fn a_removed_object_frees_the_models_its_materials_wear() {
        let mut objects = Objects::default();
        let source = |model: u16| ObjectMaterial {
            slot: 0,
            color: None,
            source: Some((model, 0)),
        };
        let worn: Vec<u32> = (0..MAX_MATERIAL_SOURCES as u16)
            .map(|model| {
                let id = objects.add(spec()).expect("room");
                objects.set_material(id, 0, Some(source(1000 + model))).expect("room");
                id
            })
            .collect();
        let other = objects.add(spec()).expect("room");
        assert_eq!(
            objects.set_material(other, 0, Some(source(5000))),
            Err(ObjectEditError::TooManyMaterialSources)
        );
        assert!(objects.remove(worn[0]));
        assert_eq!(objects.set_material(other, 0, Some(source(5000))), Ok(true));
    }

    #[test]
    fn an_object_put_on_another_parent_goes_only_with_that_one() {
        let mut objects = Objects::default();
        let now = Instant::now();
        let first = objects.add(spec()).expect("room");
        let second = objects.add(spec()).expect("room");
        let child = objects.add(spec()).expect("room");
        for parent in [first, second] {
            objects
                .attach(child, ObjectParent::Object(parent), [0.0; 3], [0.0; 3], now)
                .expect("free");
        }
        assert!(objects.remove(first));
        assert!(objects.contains(child), "it left the first");
        assert!(objects.remove(second));
        assert!(!objects.contains(child), "it went with the second");
    }

    #[test]
    fn a_parent_keeps_only_the_children_that_hang_on_it() {
        let mut objects = Objects::default();
        let now = Instant::now();
        let parent = objects.add(spec()).expect("room");
        let other = objects.add(spec()).expect("room");
        let put_on = |objects: &mut Objects, child: u32, on: u32| {
            objects
                .attach(child, ObjectParent::Object(on), [0.0; 3], [0.0; 3], now)
                .expect("free");
        };
        for _ in 0..100 {
            let child = objects.add(spec()).expect("room");
            put_on(&mut objects, child, parent);
            put_on(&mut objects, child, other);
            put_on(&mut objects, child, parent);
            assert!(objects.remove(child));
        }
        let kept = objects.add(spec()).expect("room");
        put_on(&mut objects, kept, parent);
        assert_eq!(objects.children.get(&parent), Some(&BTreeSet::from([kept])));
        assert!(!objects.children.contains_key(&other));
    }

    #[test]
    fn only_a_moving_object_carries_what_stands_on_it() {
        let mut objects = Objects::default();
        let now = Instant::now();
        let id = objects.add(spec()).expect("room");
        objects.add(spec()).expect("room");
        let speed = |objects: &Objects, at: Instant| objects.moving_speed_near([0.0; 3], WORLD, 5.0, at);
        assert_eq!(speed(&objects, now), 0.0);
        let way = [10.0, 0.0, 0.0];
        objects
            .start_move(id, way, [0.0; 3], Duration::from_secs(1), now)
            .expect("free");
        assert_eq!(speed(&objects, now), 10.0);
        assert_eq!(objects.stop_move(id, now), Some(true));
        assert_eq!(speed(&objects, now), 0.0);
        objects
            .start_move(id, way, [0.0; 3], Duration::from_secs(1), now)
            .expect("free");
        let later = now + Duration::from_secs(2);
        objects.advance(later);
        assert_eq!(speed(&objects, later), 0.0, "the movement ended");
        assert!(objects.moving.is_empty());
    }

    #[test]
    fn a_set_of_new_looks_fits_only_whole() {
        let mut objects = Objects::default();
        for model in 0..MAX_MATERIAL_SOURCES as u16 - 1 {
            let id = objects.add(spec()).expect("room");
            let look = ObjectMaterial {
                slot: 0,
                color: None,
                source: Some((1000 + model, 0)),
            };
            assert_eq!(objects.set_material(id, 0, Some(look)), Ok(true));
        }
        assert!(objects.looks_room([], [1000, 5000]), "one model in use, one new");
        assert!(!objects.looks_room([], [5000, 5001]), "two new, one place");
    }

    #[test]
    fn a_piece_of_the_coast_grows_no_larger_than_the_largest_model() {
        let mut objects = Objects::default();
        let coast = objects.add(ObjectSpec { model: 7047, ..spec() }).expect("room");
        assert_eq!(objects.set_scale(coast, 3.0, Instant::now()), Ok(true));
        assert_eq!(
            objects.set_scale(coast, 10.0, Instant::now()),
            Err(ObjectEditError::TooLarge)
        );
        assert_eq!(objects.scale(coast), Some(3.0));
    }

    #[test]
    fn a_new_size_reaches_only_from_when_it_was_set() {
        let mut objects = Objects::default();
        let start = Instant::now();
        let id = objects.add(barrel()).expect("room");
        let moved = start + Duration::from_millis(50);
        objects.set_position(id, [10.0, 0.0, 0.0], moved);
        let grown = start + Duration::from_millis(100);
        objects.set_scale(id, 5.0, grown).expect("scalable");
        // 2 m from where it stood small (reach 1.1 m) before the move: the 5.5 m of its new size never stood there.
        assert!(!on_way(&objects, id, [2.0, 0.0, 0.0], start, grown));
        assert!(
            on_way(&objects, id, [6.0, 0.0, 0.0], start, grown),
            "near where it stands grown"
        );
    }

    #[test]
    fn a_shot_reaches_as_far_as_the_size_it_was_fired_at() {
        let mut objects = Objects::default();
        let start = Instant::now();
        let id = objects.add(barrel()).expect("room");
        // The barrel reaches 1.1 m, at twice its size 2.2 m.
        assert!(!on_way(&objects, id, [2.0, 0.0, 0.0], start, start));
        objects.set_scale(id, 2.0, start).expect("scalable");
        assert!(on_way(&objects, id, [2.0, 0.0, 0.0], start, start));
        let later = start + Duration::from_millis(100);
        objects.set_scale(id, 1.0, later).expect("scalable");
        assert!(
            on_way(&objects, id, [2.0, 0.0, 0.0], start, later),
            "fired before the shooter saw it shrink"
        );
        let after = later + Duration::from_millis(1);
        assert!(!on_way(&objects, id, [2.0, 0.0, 0.0], after, after));
    }

    #[test]
    fn a_replaced_object_reaches_as_far_as_the_larger_of_its_models() {
        let mut objects = Objects::default();
        let now = Instant::now();
        let id = objects.add(barrel()).expect("room");
        let replacement = |reach| {
            Some(ResourceObjectModel {
                reach,
                breakable: false,
                timed: false,
                replaces: Some(1225),
            })
        };
        // The barrel reaches 1.1 m; a replacement of 3 m reaches past it, one of 0.5 m keeps the barrel's reach.
        objects.set_resource_model(18000, replacement(3.0));
        assert!(on_way(&objects, id, [2.5, 0.0, 0.0], now, now));
        assert!(!on_way(&objects, id, [3.5, 0.0, 0.0], now, now));
        objects.set_resource_model(18000, None);
        assert!(
            !on_way(&objects, id, [2.5, 0.0, 0.0], now, now),
            "the game's reach again"
        );
        objects.set_resource_model(18000, replacement(0.5));
        assert!(on_way(&objects, id, [1.0, 0.0, 0.0], now, now));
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
    fn a_resource_model_breaks_only_with_a_broken_look() {
        let mut objects = Objects::default();
        let look = |breakable| {
            Some(ResourceObjectModel {
                reach: 2.0,
                breakable,
                timed: false,
                replaces: None,
            })
        };
        objects.set_resource_model(1194, look(true));
        objects.set_resource_model(1195, look(false));
        let [breaks, stays] = [1194, 1195].map(|model| objects.add(ObjectSpec { model, ..spec() }).expect("room"));
        assert_eq!(objects.set_broken(breaks, true, Instant::now()), Ok(true));
        assert_eq!(
            objects.set_broken(stays, true, Instant::now()),
            Err(ObjectEditError::Unbreakable)
        );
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
    fn collision_goes_off_and_on_once_and_shows_again() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let now = Instant::now();
        assert_eq!(objects.has_collision(id), Some(true));
        let rev = objects.rev(id);
        assert_eq!(objects.set_collision(id, false, now), Ok(true));
        assert_eq!(objects.has_collision(id), Some(false));
        let off_rev = objects.rev(id);
        assert_ne!(rev, off_rev, "viewers get it again");
        assert_eq!(objects.set_collision(id, false, now), Ok(false));
        assert_eq!(objects.rev(id), off_rev, "a repeat sends nothing");
        assert_eq!(objects.set_collision(id, true, now), Ok(true));
        assert_eq!(objects.set_collision(99, true, now), Err(ObjectEditError::NotFound));
        let off = objects
            .add(ObjectSpec {
                collision: false,
                ..spec()
            })
            .expect("room");
        assert_eq!(objects.has_collision(off), Some(false));
    }

    #[test]
    fn a_shot_claim_holds_an_object_only_while_it_had_collision() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let start = Instant::now();
        let view = Duration::from_millis(700);
        let off = start + Duration::from_secs(3);
        objects.set_collision(id, false, off).expect("there");
        let now = off + Duration::from_millis(300);
        assert!(
            on_way(&objects, id, [0.0; 3], now - view, now),
            "fired before its collision went off"
        );
        let later = off + Duration::from_secs(1);
        assert!(!on_way(&objects, id, [0.0; 3], later - view, later));
        // Moved without collision, then on again: the claim reaches only from then, where it stands now.
        objects.set_position(id, [50.0, 0.0, 0.0], later);
        let on = later + Duration::from_secs(1);
        objects.set_position(id, [80.0, 0.0, 0.0], on - Duration::from_millis(100));
        objects.set_collision(id, true, on).expect("there");
        let after = on + Duration::from_millis(100);
        assert!(on_way(&objects, id, [80.0, 0.0, 0.0], after - view, after));
        assert!(!on_way(&objects, id, [50.0, 0.0, 0.0], after - view, after));
    }

    #[test]
    fn a_whole_object_without_collision_takes_no_shot_until_it_collides() {
        let mut objects = Objects::default();
        let id = objects.add(barrel()).expect("room");
        let start = Instant::now();
        objects.set_collision(id, false, start).expect("there");
        objects.set_broken(id, true, start).expect("breakable");
        let fixed = start + Duration::from_secs(1);
        objects.set_broken(id, false, fixed).expect("breakable");
        let now = fixed + Duration::from_millis(100);
        assert!(objects.shot_marks(id, now - Duration::from_millis(700), now).is_empty());
        let on = now + Duration::from_secs(1);
        objects.set_collision(id, true, on).expect("there");
        let marks = objects.shot_marks(id, on - Duration::from_millis(700), on);
        assert!(matches!(marks.as_slice(), [(ShotMark::Path(_), _)]), "{marks:?}");
    }

    #[test]
    fn an_object_without_collision_carries_no_one() {
        let mut objects = Objects::default();
        let now = Instant::now();
        let id = objects.add(spec()).expect("room");
        objects
            .start_move(id, [10.0, 0.0, 0.0], [0.0; 3], Duration::from_secs(1), now)
            .expect("free");
        objects.set_collision(id, false, now).expect("there");
        assert_eq!(objects.moving_speed_near([0.0; 3], WORLD, 5.0, now), 0.0);
        objects.set_collision(id, true, now).expect("there");
        assert_eq!(objects.moving_speed_near([0.0; 3], WORLD, 5.0, now), 10.0);
        // A platform that collides goes with a mover that does not, and carries whoever stands on it.
        objects.set_collision(id, false, now).expect("there");
        let platform = objects.add(spec()).expect("room");
        objects
            .attach(platform, ObjectParent::Object(id), [0.0, 0.0, 1.0], [0.0; 3], now)
            .expect("free");
        assert_eq!(objects.moving_speed_near([0.0; 3], WORLD, 5.0, now), 10.0);
        objects.set_collision(platform, false, now).expect("there");
        assert_eq!(objects.moving_speed_near([0.0; 3], WORLD, 5.0, now), 0.0);
        // A weapon's model has no collision whatever its flag says.
        let gun = objects.add(ObjectSpec { model: 355, ..spec() }).expect("room");
        objects
            .attach(gun, ObjectParent::Object(id), [0.0; 3], [0.0; 3], now)
            .expect("free");
        assert_eq!(objects.has_collision(gun), Some(true));
        assert_eq!(objects.moving_speed_near([0.0; 3], WORLD, 5.0, now), 0.0);
    }

    #[test]
    fn the_satchel_hangs_on_no_object() {
        let mut objects = Objects::default();
        let now = Instant::now();
        let crate_ = objects.add(spec()).expect("room");
        let on_crate = Some(ObjectParent::Object(crate_));
        assert_eq!(
            objects.check_new_parent(SATCHEL_OBJECT_MODEL, on_crate),
            Err(ObjectEditError::SatchelOnObject)
        );
        assert_eq!(
            objects.check_new_parent(SATCHEL_OBJECT_MODEL, Some(ObjectParent::Player(1))),
            Ok(())
        );
        let satchel = objects
            .add(ObjectSpec {
                model: SATCHEL_OBJECT_MODEL,
                ..spec()
            })
            .expect("room");
        assert_eq!(
            objects.attach(satchel, ObjectParent::Object(crate_), [0.0; 3], [0.0; 3], now),
            Err(ObjectEditError::SatchelOnObject)
        );
        objects
            .attach(satchel, ObjectParent::Vehicle(1), [0.0; 3], [0.0; 3], now)
            .expect("on a vehicle");
        let hung = objects.add(spec()).expect("room");
        objects
            .attach(hung, ObjectParent::Object(crate_), [0.0; 3], [0.0; 3], now)
            .expect("free");
        assert_eq!(
            objects.set_model(hung, SATCHEL_OBJECT_MODEL, now),
            Err(ObjectEditError::SatchelOnObject)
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
    fn a_carrier_goes_as_fast_as_the_point_the_body_stands_on_moved_since_asked() {
        use std::f32::consts::PI;
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let start = Instant::now();
        // A quarter turn in 1 s: a point 2 m from the origin goes at pi m/s, one 8 m away four times as fast.
        objects
            .start_move(id, [0.0; 3], [0.0, 0.0, 90.0], Duration::from_secs(1), start)
            .expect("free");
        let halfway = start + Duration::from_millis(500);
        let speed = |objects: &Objects, arm: f32, since: Instant| objects.carrier(id, arm, since).expect("solid").speed;
        assert!((speed(&objects, 2.0, halfway) - PI).abs() < 0.01);
        assert!((speed(&objects, 8.0, halfway) - 4.0 * PI).abs() < 0.01);
        // A short slow movement ends right after it: the turn still counts for a copy that lags behind.
        let ended = start + Duration::from_secs(1);
        objects.advance(ended);
        objects
            .start_move(id, [0.1, 0.0, 0.0], [0.0, 0.0, 90.0], Duration::from_millis(100), ended)
            .expect("free");
        let later = ended + Duration::from_millis(150);
        objects.advance(later);
        assert!((speed(&objects, 2.0, later - Duration::from_millis(500)) - PI).abs() < 0.01);
        assert!((speed(&objects, 2.0, later) - 0.0).abs() < 0.01, "both over by then");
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
            objects.check_new_parent(3095, Some(ObjectParent::Object(last))),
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
        let vehicles = IdSet::default();
        let mut shown = HashMap::new();
        let mut reliable = ReliableEndpoint::detached(Instant::now());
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
            let placed = objects.places(&parents, now);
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
            instance: 0,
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

    #[test]
    fn a_landing_at_the_clients_cap_hides_one_before_each_new_show() {
        let mut objects = Objects::default();
        let id = objects.add(spec()).expect("room");
        let placed = objects.places(&ObjectParents::default(), Instant::now());
        let place = *placed.get(&id).expect("placed");
        // The client holds as many as it can, all of them left behind.
        let mut shown: HashMap<u32, ShownObject> = (0..MAX_SHOWN_OBJECTS as u32)
            .map(|i| (1_000_000 + i, ShownObject { rev: 1, interior: 0 }))
            .collect();
        let players = PlayerSet::default();
        let vehicles = IdSet::default();
        let viewer = ObjectViewer {
            id: 1,
            pos: place.pos,
            scope: place.scope,
            streamed_players: &players,
            streamed_vehicles: &vehicles,
        };
        let mut reliable = ReliableEndpoint::detached(Instant::now());
        let mut out = Vec::new();
        objects.reconcile(
            viewer,
            &placed,
            &mut shown,
            &mut reliable,
            "127.0.0.1:1".parse().expect("valid"),
            Instant::now(),
            &mut out,
            ObjectPass::Landing { keep_free: 1 },
        );
        let first: Vec<(u32, bool)> = out
            .iter()
            .take(2)
            .filter_map(|send| match send.packet {
                Outbound::ObjectState { object_id, active, .. } => Some((object_id, active)),
                _ => None,
            })
            .collect();
        assert!(
            matches!(first.as_slice(), [(_, false), (shown_id, true)] if *shown_id == id),
            "{first:?}"
        );
        assert!(shown.len() <= MAX_SHOWN_OBJECTS);
        assert!(shown.contains_key(&id));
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
            instance: 0,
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
        let placed = objects.places(&parents, now);
        assert_eq!(placed.by_id.len(), 1);
        let at = placed.get(&id).expect("placed");
        assert_eq!(at.pos, [10.0, 0.0, 2.0]);
        assert_eq!(at.scope, inside);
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
            objects.check_new_parent(3095, Some(ObjectParent::Object(hat))),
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
        let placed = objects.places(&parents, now);
        let at = placed.get(&hat).expect("placed");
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
    // The cost of one visibility pass over a full server, or `PASS_COST_OBJECTS` objects:
    // `cargo test --release --lib pass_cost -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn pass_cost() {
        const VIEWERS: usize = 100;
        let count: usize = std::env::var("PASS_COST_OBJECTS").map_or(MAX_OBJECTS, |n| n.parse().expect("a count"));
        let mut objects = Objects::default();
        let mut seed = 1u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 * 6000.0 - 3000.0
        };
        while objects.len() < count.min(MAX_OBJECTS) {
            objects.add(ObjectSpec {
                pos: [next(), next(), 10.0],
                stream_distance: 300.0,
                ..spec()
            });
        }
        let viewers: Vec<[f32; 3]> = (0..VIEWERS).map(|_| [next(), next(), 10.0]).collect();
        let (players, vehicles) = (PlayerSet::default(), IdSet::default());
        let now = Instant::now();
        let started = Instant::now();
        let placed = objects.places(&ObjectParents::default(), now);
        let placing = started.elapsed();
        let mut shown = 0;
        for (i, pos) in viewers.iter().enumerate() {
            let viewer = ObjectViewer {
                id: i as u32,
                pos: *pos,
                scope: WORLD,
                streamed_players: &players,
                streamed_vehicles: &vehicles,
            };
            shown += objects.visible_to(&viewer, &placed).len();
        }
        println!(
            "{} objects, {VIEWERS} viewers: placing {placing:?}, pass {:?}, {} shown on average",
            objects.len(),
            started.elapsed(),
            shown / VIEWERS
        );
    }
}
