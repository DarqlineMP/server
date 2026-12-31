//! Colshapes: invisible zones a resource watches. The server alone decides who is inside, from its own copy of each
//! position; only the form goes on the wire, to the players a resource shows it to.

use std::collections::{BTreeSet, HashMap};

use crate::grid::Grid;
use crate::player_set::PlayerSet;
use crate::protocol::pos_in_world;
use crate::protocol::{
    COLSHAPE_BOX, COLSHAPE_CYLINDER, COLSHAPE_MAX_POINTS, COLSHAPE_MAX_SIZE, COLSHAPE_POLYGON, COLSHAPE_SPHERE,
    colshape_shape_ok,
};
use crate::world_elements::MAX_ELEMENTS;
use crate::world_scope::WorldScope;

// Cells of the grid colshapes are found by. A shape across more of them is looked at for every collider instead.
const SHAPE_CELL: f32 = 250.0;
const MAX_SHAPE_CELLS: i64 = 64;

/// The most points a polygon colshape has: as many as the wire carries.
pub const MAX_POLYGON_POINTS: usize = COLSHAPE_MAX_POINTS;

/// The volume of a colshape. Its surface counts as inside.
#[derive(Debug, Clone, PartialEq)]
pub enum ColshapeForm {
    Sphere {
        center: [f32; 3],
        radius: f32,
    },
    /// A circle on the XY plane, rising `height` from `base`.
    Cylinder {
        base: [f32; 3],
        radius: f32,
        height: f32,
    },
    /// Axis-aligned.
    Box {
        min: [f32; 3],
        max: [f32; 3],
    },
    /// A prism: the simple polygon through `points` on the XY plane, in either winding, from `min_z` up to `max_z`.
    Polygon {
        points: Vec<[f32; 2]>,
        min_z: f32,
        max_z: f32,
    },
}

impl ColshapeForm {
    /// Whether it lies in the world and has a volume of up to `COLSHAPE_MAX_SIZE` across; a polygon also needs 3 to
    /// `MAX_POLYGON_POINTS` points and edges that neither cross nor touch but where neighbors meet. NaN fails every
    /// comparison here.
    pub(crate) fn is_valid(&self) -> bool {
        let size_ok = |v: f32| v > 0.0 && v <= COLSHAPE_MAX_SIZE;
        match *self {
            ColshapeForm::Sphere { center, radius } => pos_in_world(center) && size_ok(radius),
            ColshapeForm::Cylinder { base, radius, height } => pos_in_world(base) && size_ok(radius) && size_ok(height),
            ColshapeForm::Box { min, max } => pos_in_world(min) && pos_in_world(max) && (0..3).all(|i| min[i] < max[i]),
            ColshapeForm::Polygon {
                ref points,
                min_z,
                max_z,
            } => {
                (3..=MAX_POLYGON_POINTS).contains(&points.len())
                    && min_z < max_z
                    && points
                        .iter()
                        .all(|p| pos_in_world([p[0], p[1], min_z]) && pos_in_world([p[0], p[1], max_z]))
                    && polygon_is_simple(points)
            }
        }
    }

    /// Its `ColshapeShape.form`, `a`, `b` and points: those of a polygon, none for another form.
    pub(crate) fn wire(&self) -> (u8, [f32; 3], [f32; 3], &[[f32; 2]]) {
        match *self {
            ColshapeForm::Sphere { center, radius } => (COLSHAPE_SPHERE, center, [radius, 0.0, 0.0], &[]),
            ColshapeForm::Cylinder { base, radius, height } => (COLSHAPE_CYLINDER, base, [radius, height, 0.0], &[]),
            ColshapeForm::Box { min, max } => (COLSHAPE_BOX, min, max, &[]),
            ColshapeForm::Polygon {
                ref points,
                min_z,
                max_z,
            } => (COLSHAPE_POLYGON, [0.0, 0.0, min_z], [0.0, 0.0, max_z], points),
        }
    }

    /// The form `wire` gives, if `colshape_shape_ok` takes it and only a polygon has points; how many and where it
    /// stands are still `is_valid`'s.
    pub(crate) fn from_wire(form: u8, a: [f32; 3], b: [f32; 3], points: Vec<[f32; 2]>) -> Option<Self> {
        if !colshape_shape_ok(form, a, b) || (form == COLSHAPE_POLYGON) == points.is_empty() {
            return None;
        }
        Some(match form {
            COLSHAPE_SPHERE => ColshapeForm::Sphere {
                center: a,
                radius: b[0],
            },
            COLSHAPE_CYLINDER => ColshapeForm::Cylinder {
                base: a,
                radius: b[0],
                height: b[1],
            },
            COLSHAPE_BOX => ColshapeForm::Box { min: a, max: b },
            _ => ColshapeForm::Polygon {
                points,
                min_z: a[2],
                max_z: b[2],
            },
        })
    }

    /// Where it is, for which of many a viewer is shown: the middle of its volume, of its bounds for a polygon.
    fn center(&self) -> [f32; 3] {
        match *self {
            ColshapeForm::Sphere { center, .. } => center,
            ColshapeForm::Cylinder { base, height, .. } => [base[0], base[1], base[2] + height / 2.0],
            ColshapeForm::Box { min, max } => [
                (min[0] + max[0]) / 2.0,
                (min[1] + max[1]) / 2.0,
                (min[2] + max[2]) / 2.0,
            ],
            ColshapeForm::Polygon { min_z, max_z, .. } => {
                let (min, max) = self.ground();
                [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0, (min_z + max_z) / 2.0]
            }
        }
    }

    // The rectangle it covers on the ground.
    fn ground(&self) -> ([f32; 2], [f32; 2]) {
        match *self {
            ColshapeForm::Sphere { center: c, radius: r } | ColshapeForm::Cylinder { base: c, radius: r, .. } => {
                ([c[0] - r, c[1] - r], [c[0] + r, c[1] + r])
            }
            ColshapeForm::Box { min, max } => ([min[0], min[1]], [max[0], max[1]]),
            ColshapeForm::Polygon { ref points, .. } => {
                points
                    .iter()
                    .fold(([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]), |(min, max), p| {
                        (
                            [min[0].min(p[0]), min[1].min(p[1])],
                            [max[0].max(p[0]), max[1].max(p[1])],
                        )
                    })
            }
        }
    }

    fn contains(&self, pos: [f32; 3]) -> bool {
        match *self {
            ColshapeForm::Sphere { center, radius } => {
                (0..3).map(|i| (pos[i] - center[i]).powi(2)).sum::<f32>() <= radius * radius
            }
            ColshapeForm::Cylinder { base, radius, height } => {
                (pos[0] - base[0]).powi(2) + (pos[1] - base[1]).powi(2) <= radius * radius
                    && (base[2]..=base[2] + height).contains(&pos[2])
            }
            ColshapeForm::Box { min, max } => (0..3).all(|i| (min[i]..=max[i]).contains(&pos[i])),
            ColshapeForm::Polygon {
                ref points,
                min_z,
                max_z,
            } => (min_z..=max_z).contains(&pos[2]) && polygon_contains(points, [pos[0], pos[1]]),
        }
    }
}

// The sign of the turn from `a` to `b` to `c`: above 0 to the left, 0 in a line. In f64, exact for an axis-aligned edge
// and for coordinates in steps of 1/1024 m, such as whole or half meters.
fn turn(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f64 {
    let d = |p: [f32; 2], q: [f32; 2]| [f64::from(q[0]) - f64::from(p[0]), f64::from(q[1]) - f64::from(p[1])];
    let (ab, ac) = (d(a, b), d(a, c));
    ab[0] * ac[1] - ab[1] * ac[0]
}

// Whether `p`, on the line through `a` and `b`, lies between them.
fn within(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> bool {
    (a[0].min(b[0])..=a[0].max(b[0])).contains(&p[0]) && (a[1].min(b[1])..=a[1].max(b[1])).contains(&p[1])
}

// Whether the segments `a`..`b` and `c`..`d` share a point.
fn segments_meet(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let (t1, t2, t3, t4) = (turn(c, d, a), turn(c, d, b), turn(a, b, c), turn(a, b, d));
    (t1 * t2 < 0.0 && t3 * t4 < 0.0)
        || (t1 == 0.0 && within(c, d, a))
        || (t2 == 0.0 && within(c, d, b))
        || (t3 == 0.0 && within(a, b, c))
        || (t4 == 0.0 && within(a, b, d))
}

// Whether the closed outline through `points` neither crosses nor touches itself: edges meet only at the corner two
// neighbors share, and a corner never turns back along its edge. Such an outline also encloses an area above 0.
fn polygon_is_simple(points: &[[f32; 2]]) -> bool {
    let n = points.len();
    let edge = |i: usize| (points[i], points[(i + 1) % n]);
    (0..n).all(|i| {
        let (a, b) = edge(i);
        let c = points[(i + 2) % n];
        let back = turn(a, b, c) == 0.0
            && (f64::from(a[0]) - f64::from(b[0])) * (f64::from(c[0]) - f64::from(b[0]))
                + (f64::from(a[1]) - f64::from(b[1])) * (f64::from(c[1]) - f64::from(b[1]))
                >= 0.0;
        // Every pair once, without the neighbors: the edge after `i` and, for the first, the last one.
        let last = if i == 0 { n - 1 } else { n };
        !back
            && (i + 2..last).all(|j| {
                let (c, d) = edge(j);
                !segments_meet(a, b, c, d)
            })
    })
}

// Whether `p` lies in the polygon or on its outline. Crossing number: a ray to +x crosses its edges an odd number of
// times from inside.
fn polygon_contains(points: &[[f32; 2]], p: [f32; 2]) -> bool {
    let n = points.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (points[i], points[(i + 1) % n]);
        if turn(a, b, p) == 0.0 && within(a, b, p) {
            return true;
        }
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let (ay, by, py) = (f64::from(a[1]), f64::from(b[1]), f64::from(p[1]));
            let x = f64::from(a[0]) + (py - ay) * (f64::from(b[0]) - f64::from(a[0])) / (by - ay);
            if f64::from(p[0]) < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// What a colshape tracks. A player id is reused, so a departure goes through `forget_player`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Collider {
    Player(u32),
    Vehicle(u32),
}

/// A player or vehicle crossed the bounds of a colshape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ColshapeCrossing {
    pub colshape: u32,
    pub collider: Collider,
    pub entered: bool,
}

#[derive(Default)]
struct Members {
    players: PlayerSet,
    vehicles: BTreeSet<u32>,
}

impl Members {
    fn contains(&self, collider: Collider) -> bool {
        match collider {
            Collider::Player(id) => self.players.contains(id),
            Collider::Vehicle(id) => self.vehicles.contains(&id),
        }
    }

    fn set(&mut self, collider: Collider, inside: bool) {
        match collider {
            Collider::Player(id) if inside => self.players.insert(id),
            Collider::Player(id) => self.players.remove(id),
            Collider::Vehicle(id) if inside => {
                self.vehicles.insert(id);
            }
            Collider::Vehicle(id) => {
                self.vehicles.remove(&id);
            }
        }
    }
}

// `inside` is always true to the last check; `announced` is what the events have said so far. They differ only while the
// crossing budget holds an event back, and a crossing undone by then raises nothing. `rev` counts the changes of the
// form: a viewer holding an older one gets it again.
struct Colshape {
    id: u32,
    form: ColshapeForm,
    scope: WorldScope,
    inside: Members,
    announced: Members,
    rev: u32,
    shown_to: PlayerSet,
}

/// A colshape as one viewer is shown it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShownColshape<'a> {
    pub id: u32,
    pub rev: u32,
    pub form: &'a ColshapeForm,
    pub dist2: f32,
}

/// Which colshapes a check walks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColshapePass {
    All,
    Newest,
    Only(u32),
}

/// Every colshape. Ids are monotonic and never reused.
pub(crate) struct Colshapes {
    shapes: Vec<Colshape>,
    next_id: u32,
    crossings: Vec<ColshapeCrossing>,
    // Where the shapes are, for a check to walk only those near its collider; None after a shape came, went or changed
    // form, until the next check builds it again.
    index: Option<ShapeIndex>,
    // By collider: the ids of the shapes it is inside of or was last told it entered, which a check walks however far
    // the collider is now.
    held: HashMap<Collider, Vec<u32>>,
}

// The shapes by the cells their ground rectangle crosses and the wide ones apart, as indices in `shapes`.
struct ShapeIndex {
    grid: Grid,
    wide: Vec<u32>,
    at: HashMap<u32, usize>,
}

impl ShapeIndex {
    fn of(shapes: &[Colshape]) -> Self {
        let mut index = ShapeIndex {
            grid: Grid::new(SHAPE_CELL),
            wide: Vec::new(),
            at: HashMap::with_capacity(shapes.len()),
        };
        for (i, shape) in shapes.iter().enumerate() {
            let (min, max) = shape.form.ground();
            if !index.grid.insert_area(shape.scope, min, max, MAX_SHAPE_CELLS, i as u32) {
                index.wide.push(i as u32);
            }
            index.at.insert(shape.id, i);
        }
        index
    }
}

impl Colshapes {
    pub(crate) fn len(&self) -> usize {
        self.shapes.len()
    }

    pub(crate) fn new() -> Self {
        Self {
            shapes: Vec::new(),
            next_id: 1,
            crossings: Vec::new(),
            index: None,
            held: HashMap::new(),
        }
    }

    pub(crate) fn room(&self) -> usize {
        MAX_ELEMENTS.saturating_sub(self.shapes.len())
    }

    pub(crate) fn add(&mut self, form: ColshapeForm, scope: WorldScope) -> Option<u32> {
        if self.shapes.len() >= MAX_ELEMENTS {
            return None;
        }
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).unwrap_or(1);
        self.shapes.push(Colshape {
            id,
            form,
            scope,
            inside: Members::default(),
            announced: Members::default(),
            rev: 1,
            shown_to: PlayerSet::default(),
        });
        self.index = None;
        Some(id)
    }

    /// Gives it a new form; false if it is gone. Who is inside is the caller's to check again.
    pub(crate) fn set_form(&mut self, id: u32, form: ColshapeForm) -> bool {
        let Some(shape) = self.shapes.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        shape.form = form;
        shape.rev = shape.rev.wrapping_add(1);
        self.index = None;
        true
    }

    pub(crate) fn form(&self, id: u32) -> Option<ColshapeForm> {
        self.shapes.iter().find(|s| s.id == id).map(|s| s.form.clone())
    }

    pub(crate) fn scope(&self, id: u32) -> Option<WorldScope> {
        self.shapes.iter().find(|s| s.id == id).map(|s| s.scope)
    }

    pub(crate) fn rev(&self, id: u32) -> Option<u32> {
        self.shapes.iter().find(|s| s.id == id).map(|s| s.rev)
    }

    /// Shows or hides its form to one player; false if it is gone.
    pub(crate) fn set_shown(&mut self, id: u32, player: u32, shown: bool) -> bool {
        let Some(shape) = self.shapes.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        if shown {
            shape.shown_to.insert(player);
        } else {
            shape.shown_to.remove(player);
        }
        true
    }

    /// The `ColshapeShape.form` and revision of the colshape, if it is there and shown to `viewer` in `scope`.
    pub(crate) fn shown_for(&self, id: u32, viewer: u32, scope: WorldScope) -> Option<(u8, u32)> {
        self.shapes
            .iter()
            .find(|s| s.id == id && s.scope == scope && s.shown_to.contains(viewer))
            .map(|s| (s.form.wire().0, s.rev))
    }

    /// The colshapes shown to `viewer` in `scope`, with their distance from `pos`.
    pub(crate) fn shown_to(&self, viewer: u32, scope: WorldScope, pos: [f32; 3]) -> Vec<ShownColshape<'_>> {
        self.shapes
            .iter()
            .filter(|s| s.scope == scope && s.shown_to.contains(viewer))
            .map(|s| {
                let center = s.form.center();
                ShownColshape {
                    id: s.id,
                    rev: s.rev,
                    form: &s.form,
                    dist2: (0..3).map(|i| (pos[i] - center[i]).powi(2)).sum(),
                }
            })
            .collect()
    }

    /// None if it is gone, else whether its outline was shown to anyone.
    pub(crate) fn remove(&mut self, id: u32) -> Option<bool> {
        let at = self.shapes.iter().position(|s| s.id == id)?;
        let shape = self.shapes.remove(at);
        self.index = None;
        Some(shape.shown_to.iter().next().is_some())
    }

    pub(crate) fn exists(&self, id: u32) -> bool {
        self.shapes.iter().any(|s| s.id == id)
    }

    /// The ids of the players inside, ascending; None if it is gone.
    pub(crate) fn players(&self, id: u32) -> Option<Vec<u32>> {
        self.shapes
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.inside.players.iter().collect())
    }

    /// The ids of the vehicles inside, ascending; None if it is gone.
    pub(crate) fn vehicles(&self, id: u32) -> Option<Vec<u32>> {
        self.shapes
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.inside.vehicles.iter().copied().collect())
    }

    /// Brings who is inside up to date for one collider (one not `live` is outside all) and records up to `budget` of its
    /// crossings; a later call records the rest. Returns how many it recorded.
    pub(crate) fn update(
        &mut self,
        pass: ColshapePass,
        collider: Collider,
        pos: [f32; 3],
        scope: WorldScope,
        live: bool,
        budget: usize,
    ) -> usize {
        let before = self.crossings.len();
        // In the order of the shapes, as the budget holds back the later crossings.
        let walked: Vec<usize> = match pass {
            ColshapePass::All => self.walked_by(collider, scope, pos),
            ColshapePass::Newest => (self.shapes.len().saturating_sub(1)..self.shapes.len()).collect(),
            ColshapePass::Only(id) => self.shapes.iter().position(|s| s.id == id).into_iter().collect(),
        };
        // A check of every shape walks each once, and every shape the collider is in or announced in is among them: it
        // builds the list anew. Any other check walks at most one shape and keeps the rest of the list.
        let anew = pass == ColshapePass::All;
        let mut held = if anew {
            Vec::new()
        } else {
            self.held.remove(&collider).unwrap_or_default()
        };
        for i in walked {
            let shape = &mut self.shapes[i];
            let inside = live && shape.scope == scope && shape.form.contains(pos);
            shape.inside.set(collider, inside);
            if shape.announced.contains(collider) != inside && self.crossings.len() - before < budget {
                shape.announced.set(collider, inside);
                self.crossings.push(ColshapeCrossing {
                    colshape: shape.id,
                    collider,
                    entered: inside,
                });
            }
            if !anew {
                held.retain(|&id| id != shape.id);
            }
            if inside || shape.announced.contains(collider) {
                held.push(shape.id);
            }
        }
        if held.is_empty() {
            self.held.remove(&collider);
        } else {
            self.held.insert(collider, held);
        }
        self.crossings.len() - before
    }

    // The indices of the shapes a check of `collider` at `pos` in `scope` walks, ascending: those whose ground rectangle
    // holds the point, the wide ones and those that hold the collider now.
    fn walked_by(&mut self, collider: Collider, scope: WorldScope, pos: [f32; 3]) -> Vec<usize> {
        if crate::grid::walking_all() {
            return (0..self.shapes.len()).collect();
        }
        let index = self.index.get_or_insert_with(|| ShapeIndex::of(&self.shapes));
        let mut walked = Vec::new();
        index.grid.near(scope, pos, 0.0, &mut walked);
        walked.extend_from_slice(&index.wide);
        if let Some(ids) = self.held.get(&collider) {
            walked.extend(ids.iter().filter_map(|id| index.at.get(id)).map(|&i| i as u32));
        }
        walked.sort_unstable();
        walked.dedup();
        walked.into_iter().map(|i| i as usize).collect()
    }

    /// Takes a departed player out of everything without an event: its id will name another one.
    pub(crate) fn forget_player(&mut self, id: u32) {
        for shape in &mut self.shapes {
            shape.inside.set(Collider::Player(id), false);
            shape.announced.set(Collider::Player(id), false);
            shape.shown_to.remove(id);
        }
        self.held.remove(&Collider::Player(id));
    }

    /// Takes a removed vehicle out of everything without an event.
    pub(crate) fn forget_vehicle(&mut self, id: u32) {
        for shape in &mut self.shapes {
            shape.inside.set(Collider::Vehicle(id), false);
            shape.announced.set(Collider::Vehicle(id), false);
        }
        self.held.remove(&Collider::Vehicle(id));
    }

    pub(crate) fn drain_crossings(&mut self) -> Vec<ColshapeCrossing> {
        std::mem::take(&mut self.crossings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: [f32; 3] = [100.0, 200.0, 10.0];

    fn at(dx: f32, dy: f32, dz: f32) -> [f32; 3] {
        [AT[0] + dx, AT[1] + dy, AT[2] + dz]
    }

    // A U open to +y about `AT`: arms 10 wide at x 0..10 and 20..30, joined at y 0..10, from z 0 up to 10.
    const U: [[f32; 2]; 8] = [
        [0.0, 0.0],
        [30.0, 0.0],
        [30.0, 30.0],
        [20.0, 30.0],
        [20.0, 10.0],
        [10.0, 10.0],
        [10.0, 30.0],
        [0.0, 30.0],
    ];

    fn polygon(points: &[[f32; 2]], min_z: f32, max_z: f32) -> ColshapeForm {
        ColshapeForm::Polygon {
            points: points.iter().map(|p| [AT[0] + p[0], AT[1] + p[1]]).collect(),
            min_z: AT[2] + min_z,
            max_z: AT[2] + max_z,
        }
    }

    #[test]
    fn a_sphere_is_round_in_all_three_axes() {
        let form = ColshapeForm::Sphere {
            center: AT,
            radius: 5.0,
        };
        assert!(form.contains(at(5.0, 0.0, 0.0)), "the surface counts");
        assert!(form.contains(at(0.0, 0.0, -5.0)));
        assert!(!form.contains(at(0.0, 0.0, 5.1)));
        assert!(!form.contains(at(4.0, 4.0, 0.0)), "the corner of its bounding box");
    }

    #[test]
    fn a_cylinder_rises_from_its_base() {
        let form = ColshapeForm::Cylinder {
            base: AT,
            radius: 5.0,
            height: 20.0,
        };
        assert!(form.contains(at(0.0, 0.0, 0.0)));
        assert!(form.contains(at(3.0, 4.0, 20.0)));
        assert!(!form.contains(at(0.0, 0.0, -0.1)), "under the base");
        assert!(!form.contains(at(0.0, 0.0, 20.1)), "above the top");
        assert!(!form.contains(at(4.0, 4.0, 10.0)), "out of the circle");
    }

    #[test]
    fn a_box_holds_its_corners_on_every_axis() {
        let form = ColshapeForm::Box {
            min: AT,
            max: at(10.0, 20.0, 30.0),
        };
        assert!(form.contains(AT));
        assert!(form.contains(at(10.0, 20.0, 30.0)));
        assert!(!form.contains(at(10.1, 0.0, 0.0)));
        assert!(!form.contains(at(0.0, -0.1, 0.0)));
        assert!(!form.contains(at(0.0, 0.0, 30.1)));
    }

    #[test]
    fn a_concave_polygon_leaves_its_notch_out_in_either_winding() {
        let reversed: Vec<[f32; 2]> = U.iter().rev().copied().collect();
        for form in [polygon(&U, 0.0, 10.0), polygon(&reversed, 0.0, 10.0)] {
            assert!(form.is_valid());
            assert!(form.contains(at(5.0, 20.0, 5.0)), "the left arm");
            assert!(form.contains(at(25.0, 20.0, 5.0)), "the right arm");
            assert!(form.contains(at(15.0, 5.0, 5.0)), "the base");
            assert!(form.contains(at(5.0, 10.0, 5.0)), "level with the notch's corners");
            assert!(!form.contains(at(15.0, 20.0, 5.0)), "the notch");
            assert!(!form.contains(at(15.0, 31.0, 5.0)), "above the notch");
            assert!(!form.contains(at(35.0, 5.0, 5.0)));
            assert!(!form.contains(at(-0.1, 5.0, 5.0)));
            assert!(form.contains(at(15.0, 10.0, 5.0)), "the notch's floor is its surface");
            assert!(form.contains(at(20.0, 20.0, 5.0)), "an inner wall");
            assert!(form.contains(at(30.0, 30.0, 5.0)), "a corner");
            assert!(
                form.contains(at(5.0, 20.0, 0.0)) && form.contains(at(5.0, 20.0, 10.0)),
                "its floor and roof"
            );
            assert!(!form.contains(at(5.0, 20.0, -0.1)), "under it");
            assert!(!form.contains(at(5.0, 20.0, 10.1)), "over it");
            assert!(!form.contains([f32::NAN; 3]));
        }
    }

    #[test]
    fn a_polygon_needs_a_simple_outline_of_up_to_the_limit_of_points_and_a_height() {
        let ring = |n: usize| -> Vec<[f32; 2]> {
            (0..n)
                .map(|i| {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    [1000.0 * a.cos(), 1000.0 * a.sin()]
                })
                .collect()
        };
        assert!(polygon(&[[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]], 0.0, 1.0).is_valid());
        assert!(polygon(&ring(MAX_POLYGON_POINTS), 0.0, 1.0).is_valid());
        let refused: [(&str, ColshapeForm); 11] = [
            ("two points", polygon(&[[0.0, 0.0], [10.0, 0.0]], 0.0, 1.0)),
            ("past the limit", polygon(&ring(MAX_POLYGON_POINTS + 1), 0.0, 1.0)),
            ("in a line", polygon(&[[0.0, 0.0], [5.0, 0.0], [10.0, 0.0]], 0.0, 1.0)),
            (
                "a bowtie",
                polygon(&[[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]], 0.0, 1.0),
            ),
            (
                "a point twice",
                polygon(&[[0.0, 0.0], [10.0, 0.0], [10.0, 0.0], [0.0, 10.0]], 0.0, 1.0),
            ),
            (
                "a corner on another edge",
                polygon(
                    &[[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [10.0, 0.0], [0.0, 10.0]],
                    0.0,
                    1.0,
                ),
            ),
            (
                "a spike back along its edge",
                polygon(
                    &[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [10.0, 5.0], [0.0, 10.0]],
                    0.0,
                    1.0,
                ),
            ),
            ("no height", polygon(&U, 1.0, 1.0)),
            ("an inverted height", polygon(&U, 1.0, 0.0)),
            ("NaN", polygon(&[[0.0, 0.0], [f32::NAN, 0.0], [0.0, 10.0]], 0.0, 1.0)),
            (
                "out of the world",
                polygon(&[[0.0, 0.0], [1.0e7, 0.0], [0.0, 10.0]], 0.0, 1.0),
            ),
        ];
        for (name, form) in refused {
            assert!(!form.is_valid(), "{name}");
        }
    }

    #[test]
    fn a_show_outlives_a_change_of_form_to_a_polygon_and_back() {
        let mut shapes = Colshapes::new();
        let scope = WorldScope::default();
        let boxed = ColshapeForm::Box {
            min: AT,
            max: at(10.0, 10.0, 10.0),
        };
        let id = shapes.add(boxed.clone(), scope).expect("room");
        assert!(shapes.set_shown(id, 0, true));
        assert!(shapes.set_form(id, polygon(&U, 0.0, 10.0)));
        assert_eq!(shapes.shown_for(id, 0, scope), Some((COLSHAPE_POLYGON, 2)));
        let shown = shapes.shown_to(0, scope, AT);
        assert_eq!(shown.len(), 1);
        assert_eq!(*shown[0].form, polygon(&U, 0.0, 10.0));
        assert!(shapes.set_form(id, boxed));
        assert_eq!(shapes.shown_for(id, 0, scope), Some((COLSHAPE_BOX, 3)));
    }

    #[test]
    fn a_form_needs_a_place_in_the_world_and_a_volume() {
        let sphere = |center, radius| ColshapeForm::Sphere { center, radius };
        let cylinder = |height| ColshapeForm::Cylinder {
            base: AT,
            radius: 1.0,
            height,
        };
        let boxed = |max| ColshapeForm::Box { min: AT, max };
        assert!(sphere(AT, 1.0).is_valid());
        assert!(!sphere(AT, 0.0).is_valid());
        assert!(!sphere(AT, -1.0).is_valid());
        assert!(!sphere(AT, f32::NAN).is_valid());
        assert!(!sphere(AT, f32::INFINITY).is_valid());
        assert!(!sphere([f32::NAN, 0.0, 0.0], 1.0).is_valid());
        assert!(!sphere([1.0e7, 0.0, 0.0], 1.0).is_valid());
        assert!(cylinder(1.0).is_valid());
        assert!(!cylinder(0.0).is_valid());
        assert!(boxed(at(1.0, 1.0, 1.0)).is_valid());
        assert!(!boxed(at(1.0, 0.0, 1.0)).is_valid(), "flat");
        assert!(!boxed(at(-1.0, 1.0, 1.0)).is_valid(), "inverted");
    }

    #[test]
    fn a_position_never_valid_is_outside_every_form() {
        let nan = [f32::NAN; 3];
        let sphere = ColshapeForm::Sphere {
            center: AT,
            radius: 5.0,
        };
        let boxed = ColshapeForm::Box {
            min: AT,
            max: at(1.0, 1.0, 1.0),
        };
        assert!(!sphere.contains(nan));
        assert!(!boxed.contains(nan));
    }

    #[test]
    fn the_budget_holds_events_back_but_never_who_is_inside() {
        let mut shapes = Colshapes::new();
        let form = ColshapeForm::Sphere {
            center: AT,
            radius: 5.0,
        };
        let scope = WorldScope::default();
        let ids: Vec<u32> = (0..3).map(|_| shapes.add(form.clone(), scope).expect("room")).collect();
        let player = Collider::Player(0);
        assert_eq!(shapes.update(ColshapePass::All, player, AT, scope, true, 2), 2);
        for &id in &ids {
            assert_eq!(shapes.players(id), Some(vec![0]), "inside before its event");
        }
        assert_eq!(
            shapes.update(ColshapePass::All, player, AT, scope, true, 2),
            1,
            "only the one still owed"
        );
        assert_eq!(shapes.update(ColshapePass::All, player, AT, scope, true, 2), 0);
        assert_eq!(shapes.drain_crossings().len(), 3);
    }

    #[test]
    fn a_crossing_undone_while_held_back_raises_nothing() {
        let mut shapes = Colshapes::new();
        let form = ColshapeForm::Sphere {
            center: AT,
            radius: 5.0,
        };
        let scope = WorldScope::default();
        let id = shapes.add(form, scope).expect("room");
        let vehicle = Collider::Vehicle(7);
        assert_eq!(shapes.update(ColshapePass::All, vehicle, AT, scope, true, 0), 0);
        assert_eq!(shapes.vehicles(id), Some(vec![7]));
        assert_eq!(
            shapes.update(ColshapePass::All, vehicle, AT, scope, false, 1),
            0,
            "a wreck before its enter was told"
        );
        assert_eq!(shapes.vehicles(id), Some(vec![]));
        assert!(shapes.drain_crossings().is_empty());
    }

    #[test]
    fn a_collider_out_of_every_shape_is_held_by_none() {
        let mut shapes = Colshapes::new();
        let form = ColshapeForm::Sphere {
            center: AT,
            radius: 5.0,
        };
        let scope = WorldScope::default();
        let ids: Vec<u32> = (0..3).map(|_| shapes.add(form.clone(), scope).expect("room")).collect();
        let player = Collider::Player(0);
        shapes.update(ColshapePass::All, player, AT, scope, true, usize::MAX);
        assert_eq!(shapes.held.get(&player), Some(&ids), "each shape it is in, once");
        shapes.update(ColshapePass::All, player, at(500.0, 0.0, 0.0), scope, true, usize::MAX);
        assert!(
            !shapes.held.contains_key(&player),
            "a later check far away walks none of them"
        );
    }

    #[test]
    fn a_pass_over_the_newest_leaves_the_others_alone() {
        let mut shapes = Colshapes::new();
        let form = ColshapeForm::Sphere {
            center: AT,
            radius: 5.0,
        };
        let scope = WorldScope::default();
        let older = shapes.add(form.clone(), scope).expect("room");
        let newest = shapes.add(form, scope).expect("room");
        let player = Collider::Player(0);
        assert_eq!(shapes.update(ColshapePass::Newest, player, AT, scope, true, 9), 1);
        assert_eq!(shapes.players(newest), Some(vec![0]));
        assert_eq!(shapes.players(older), Some(vec![]));
    }

    #[test]
    fn a_form_goes_on_the_wire_and_back_and_a_proposal_keeps_to_its_kind() {
        let forms = [
            ColshapeForm::Sphere {
                center: AT,
                radius: 5.0,
            },
            ColshapeForm::Cylinder {
                base: AT,
                radius: 5.0,
                height: 8.0,
            },
            ColshapeForm::Box {
                min: AT,
                max: at(1.0, 2.0, 3.0),
            },
            polygon(&U, 0.0, 10.0),
        ];
        for form in forms {
            let (kind, a, b, points) = form.wire();
            assert_eq!(ColshapeForm::from_wire(kind, a, b, points.to_vec()), Some(form));
        }
        let u = polygon(&U, 0.0, 10.0);
        let (kind, a, b, points) = u.wire();
        assert_eq!(
            (kind, a, b),
            (COLSHAPE_POLYGON, [0.0, 0.0, AT[2]], [0.0, 0.0, AT[2] + 10.0])
        );
        assert_eq!(points.len(), U.len());
        let refused = [
            ("a sphere with a height", COLSHAPE_SPHERE, AT, [5.0, 1.0, 0.0]),
            ("a cylinder with a third size", COLSHAPE_CYLINDER, AT, [5.0, 8.0, 1.0]),
            ("a radius of 0", COLSHAPE_CYLINDER, AT, [0.0, 8.0, 0.0]),
            (
                "a radius past the limit",
                COLSHAPE_SPHERE,
                AT,
                [COLSHAPE_MAX_SIZE + 1.0, 0.0, 0.0],
            ),
            ("a box's max below its min", COLSHAPE_BOX, AT, at(1.0, -2.0, 3.0)),
            ("an unknown kind", 4, AT, [5.0, 0.0, 0.0]),
            ("NaN", COLSHAPE_SPHERE, AT, [f32::NAN, 0.0, 0.0]),
            (
                "a polygon's roof under its floor",
                COLSHAPE_POLYGON,
                [0.0, 0.0, 5.0],
                [0.0, 0.0, 4.0],
            ),
            (
                "a polygon's floor with an x",
                COLSHAPE_POLYGON,
                [1.0, 0.0, 5.0],
                [0.0, 0.0, 9.0],
            ),
        ];
        let corners = vec![[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]];
        for (name, kind, a, b) in refused {
            let points = if kind == COLSHAPE_POLYGON {
                corners.clone()
            } else {
                Vec::new()
            };
            assert_eq!(ColshapeForm::from_wire(kind, a, b, points), None, "{name}");
        }
        assert_eq!(
            ColshapeForm::from_wire(COLSHAPE_SPHERE, AT, [5.0, 0.0, 0.0], corners),
            None,
            "points on a sphere"
        );
        assert_eq!(
            ColshapeForm::from_wire(COLSHAPE_POLYGON, [0.0, 0.0, 5.0], [0.0, 0.0, 9.0], Vec::new()),
            None,
            "a polygon without points"
        );
        let huge = ColshapeForm::Sphere {
            center: AT,
            radius: COLSHAPE_MAX_SIZE * 2.0,
        };
        assert!(
            !huge.is_valid(),
            "a size past the limit is no form for a resource either"
        );
    }

    #[test]
    fn a_pass_over_one_leaves_the_others_alone() {
        let mut shapes = Colshapes::new();
        let scope = WorldScope::default();
        let far = ColshapeForm::Sphere {
            center: at(100.0, 0.0, 0.0),
            radius: 5.0,
        };
        let first = shapes.add(far.clone(), scope).expect("room");
        let second = shapes.add(far, scope).expect("room");
        let player = Collider::Player(0);
        assert_eq!(shapes.update(ColshapePass::All, player, AT, scope, true, 9), 0);
        let here = ColshapeForm::Sphere {
            center: AT,
            radius: 5.0,
        };
        assert!(shapes.set_form(first, here.clone()) && shapes.set_form(second, here.clone()));
        assert_eq!(shapes.rev(first), Some(2));
        assert_eq!(shapes.update(ColshapePass::Only(first), player, AT, scope, true, 9), 1);
        assert_eq!(shapes.players(first), Some(vec![0]));
        assert_eq!(shapes.players(second), Some(vec![]), "not walked");
        assert!(!shapes.set_form(999, here), "gone");
    }

    #[test]
    fn an_outline_is_shown_only_to_whom_it_is_shown_in_its_scope_and_not_after_a_departure() {
        let mut shapes = Colshapes::new();
        let scope = WorldScope::default();
        let form = ColshapeForm::Sphere {
            center: AT,
            radius: 5.0,
        };
        let id = shapes.add(form, scope).expect("room");
        assert!(shapes.shown_to(0, scope, AT).is_empty(), "nobody by default");
        assert!(shapes.set_shown(id, 0, true));
        assert_eq!(shapes.shown_for(id, 0, scope), Some((COLSHAPE_SPHERE, 1)));
        assert_eq!(shapes.shown_to(0, scope, at(3.0, 4.0, 0.0))[0].dist2, 25.0);
        assert!(shapes.shown_to(1, scope, AT).is_empty(), "another player");
        let elsewhere = WorldScope {
            virtual_world: 7,
            interior: 0,
            instance: 0,
        };
        assert!(shapes.shown_to(0, elsewhere, AT).is_empty(), "another world");
        shapes.forget_player(0);
        assert_eq!(shapes.shown_for(id, 0, scope), None, "its id will name another player");
        assert!(!shapes.set_shown(999, 0, true));
    }

    #[test]
    fn the_family_has_a_ceiling() {
        let mut shapes = Colshapes::new();
        let form = ColshapeForm::Sphere {
            center: AT,
            radius: 5.0,
        };
        for _ in 0..MAX_ELEMENTS {
            assert!(shapes.add(form.clone(), WorldScope::default()).is_some());
        }
        assert!(shapes.add(form, WorldScope::default()).is_none());
    }

    #[test]
    fn a_check_through_the_grid_crosses_as_a_walk_over_every_shape_does() {
        let mut seed = 11u64;
        let mut unit = move || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut through_grid = Colshapes::new();
        let mut walking = Colshapes::new();
        let scopes = [
            WorldScope::default(),
            WorldScope {
                virtual_world: 1,
                interior: 0,
                instance: 0,
            },
        ];
        let mut colliders: Vec<(Collider, [f32; 3], usize)> = (0..30u32)
            .map(|i| {
                let collider = if i % 3 == 0 {
                    Collider::Vehicle(i)
                } else {
                    Collider::Player(i)
                };
                (collider, [0.0; 3], 0)
            })
            .collect();
        for step in 0..400 {
            let roll = unit();
            if roll < 0.05 || through_grid.len() < 5 {
                let center = [(unit() - 0.5) * 2000.0, (unit() - 0.5) * 2000.0, 10.0];
                let size = if unit() < 0.1 { 3000.0 } else { 5.0 + unit() * 200.0 };
                let form = match step % 4 {
                    0 => ColshapeForm::Sphere { center, radius: size },
                    1 => ColshapeForm::Cylinder {
                        base: center,
                        radius: size,
                        height: 50.0,
                    },
                    2 => ColshapeForm::Box {
                        min: center,
                        max: [center[0] + size, center[1] + size, center[2] + 40.0],
                    },
                    _ => ColshapeForm::Polygon {
                        points: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.5, 0.5], [0.0, 1.0]]
                            .map(|p| [center[0] + p[0] * size, center[1] + p[1] * size])
                            .to_vec(),
                        min_z: center[2],
                        max_z: center[2] + 40.0,
                    },
                };
                let scope = scopes[usize::from(unit() < 0.3)];
                assert_eq!(through_grid.add(form.clone(), scope), walking.add(form, scope));
            } else if roll < 0.08 {
                let id = through_grid.shapes[(unit() * through_grid.len() as f32) as usize % through_grid.len()].id;
                assert_eq!(through_grid.remove(id), walking.remove(id));
            } else if roll < 0.1 {
                let id = through_grid.shapes[(unit() * through_grid.len() as f32) as usize % through_grid.len()].id;
                let form = ColshapeForm::Sphere {
                    center: [(unit() - 0.5) * 2000.0, (unit() - 0.5) * 2000.0, 10.0],
                    radius: 100.0,
                };
                assert_eq!(through_grid.set_form(id, form.clone()), walking.set_form(id, form));
            }
            for (collider, pos, scope) in &mut colliders {
                *pos = if unit() < 0.05 {
                    [(unit() - 0.5) * 2000.0, (unit() - 0.5) * 2000.0, 10.0 + unit() * 40.0]
                } else {
                    [pos[0] + (unit() - 0.5) * 80.0, pos[1] + (unit() - 0.5) * 80.0, pos[2]]
                };
                if unit() < 0.02 {
                    *scope = 1 - *scope;
                }
                let live = unit() > 0.05;
                let budget = if unit() < 0.2 { 1 } else { usize::MAX };
                let pass = if unit() < 0.1 {
                    ColshapePass::Newest
                } else {
                    ColshapePass::All
                };
                let a = through_grid.update(pass, *collider, *pos, scopes[*scope], live, budget);
                crate::grid::walk_all(true);
                let b = walking.update(pass, *collider, *pos, scopes[*scope], live, budget);
                crate::grid::walk_all(false);
                assert_eq!(a, b, "step {step}");
                assert_eq!(through_grid.drain_crossings(), walking.drain_crossings(), "step {step}");
            }
        }
    }
}
