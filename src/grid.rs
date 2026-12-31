//! A grid of square cells over the ground plane, apart for each world scope: a pass that streams by distance looks only
//! in the cells around a viewer instead of at every entity.

use crate::id_hash::IdMap;
use crate::world_scope::WorldScope;

// Added to every reach: a point exactly at the reach may round past the edge of the last cell looked in.
const REACH_PAD: f32 = 1.0;

#[cfg(test)]
thread_local! {
    static WALK_ALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While on, on this thread every look walks the whole scope, as a pass without the grid did: a test checks that a pass
/// through the grid leaves such a pass nothing to do.
#[cfg(test)]
pub(crate) fn walk_all(on: bool) {
    WALK_ALL.with(|w| w.set(on));
}

/// Whether `walk_all` is on: never outside tests.
pub(crate) fn walking_all() -> bool {
    #[cfg(test)]
    return WALK_ALL.with(std::cell::Cell::get);
    #[cfg(not(test))]
    false
}

/// Entities by the cell they stand in, each as the index the builder gave it (its place in the collection it came from).
pub(crate) struct Grid {
    size: f32,
    cells: IdMap<(WorldScope, i32, i32), Vec<u32>>,
}

impl Grid {
    /// An empty grid of `size`-meter cells: a look as far as `size` walks at most nine.
    pub(crate) fn new(size: f32) -> Self {
        Self {
            size,
            cells: IdMap::default(),
        }
    }

    /// Empties the grid for a new build. A cell keeps its room while the last build put something in it, so a pass reuses
    /// the cells of the one before and a cell nobody stands in any more is let go.
    pub(crate) fn clear(&mut self) {
        self.cells.retain(|_, items| {
            let used = !items.is_empty();
            items.clear();
            used
        });
    }

    pub(crate) fn insert(&mut self, scope: WorldScope, pos: [f32; 3], item: u32) {
        let (x, y) = self.cell_of(pos[0], pos[1]);
        self.cells.entry((scope, x, y)).or_default().push(item);
    }

    /// Puts `item` in every cell the ground rectangle `min`..`max` crosses, unless they are more than `max_cells`: false
    /// then, and the grid is left as it was.
    pub(crate) fn insert_area(
        &mut self,
        scope: WorldScope,
        min: [f32; 2],
        max: [f32; 2],
        max_cells: i64,
        item: u32,
    ) -> bool {
        let (x0, y0) = self.cell_of(min[0], min[1]);
        let (x1, y1) = self.cell_of(max[0], max[1]);
        let span = (i64::from(x1) - i64::from(x0) + 1).saturating_mul(i64::from(y1) - i64::from(y0) + 1);
        if !(1..=max_cells).contains(&span) {
            return false;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                self.cells.entry((scope, x, y)).or_default().push(item);
            }
        }
        true
    }

    /// Appends to `out` the items placed in `scope` within `reach` of `pos` across the ground, and some farther, in
    /// ascending order: a caller walks them in the order of its collection, as a walk over all of it would.
    pub(crate) fn near(&self, scope: WorldScope, pos: [f32; 3], reach: f32, out: &mut Vec<u32>) {
        let start = out.len();
        let reach = reach + REACH_PAD;
        let (x0, y0) = self.cell_of(pos[0] - reach, pos[1] - reach);
        let (x1, y1) = self.cell_of(pos[0] + reach, pos[1] + reach);
        let span = (i64::from(x1) - i64::from(x0) + 1).saturating_mul(i64::from(y1) - i64::from(y0) + 1);
        if walking_all() {
            for (&(s, _, _), items) in &self.cells {
                if s == scope {
                    out.extend_from_slice(items);
                }
            }
        } else if span > self.cells.len() as i64 {
            // A reach wider than the grid's occupied cells (a far edge, a stream distance a gamemode raised) walks those.
            for (&(s, x, y), items) in &self.cells {
                if s == scope && (x0..=x1).contains(&x) && (y0..=y1).contains(&y) {
                    out.extend_from_slice(items);
                }
            }
        } else {
            for x in x0..=x1 {
                for y in y0..=y1 {
                    if let Some(items) = self.cells.get(&(scope, x, y)) {
                        out.extend_from_slice(items);
                    }
                }
            }
        }
        out[start..].sort_unstable();
    }

    // Saturating casts: a place far outside the world, or not a number, still falls in a cell.
    fn cell_of(&self, x: f32, y: f32) -> (i32, i32) {
        ((x / self.size).floor() as i32, (y / self.size).floor() as i32)
    }
}

/// Where each entity of one collection stands in a pass, by its index there (None: nowhere), with the grid to find them
/// by and the farthest any of them is seen from.
pub(crate) struct Placed {
    at: Vec<Option<([f32; 3], WorldScope)>>,
    grid: Grid,
    reach: f32,
}

impl Placed {
    pub(crate) fn new(cell: f32) -> Self {
        Self {
            at: Vec::new(),
            grid: Grid::new(cell),
            reach: 0.0,
        }
    }

    /// Starts the places of a new pass, keeping the room of the last.
    pub(crate) fn clear(&mut self) {
        self.at.clear();
        self.grid.clear();
        self.reach = 0.0;
    }

    /// Places the next entity of the collection, which a viewer sees from as far as `reach`.
    pub(crate) fn push(&mut self, place: Option<([f32; 3], WorldScope)>, reach: f32) {
        if let Some((pos, scope)) = place {
            self.grid.insert(scope, pos, self.at.len() as u32);
            self.reach = self.reach.max(reach);
        }
        self.at.push(place);
    }

    pub(crate) fn get(&self, index: usize) -> Option<([f32; 3], WorldScope)> {
        self.at.get(index).copied().flatten()
    }

    /// Replaces `out` with the indices of the entities placed in `scope` that a viewer at `pos` may be within reach of,
    /// ascending.
    pub(crate) fn near(&self, scope: WorldScope, pos: [f32; 3], out: &mut Vec<u32>) {
        out.clear();
        self.grid.near(scope, pos, self.reach, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: WorldScope = WorldScope {
        virtual_world: 0,
        interior: 0,
        instance: 0,
    };

    fn near(grid: &Grid, scope: WorldScope, pos: [f32; 3], reach: f32) -> Vec<u32> {
        let mut out = Vec::new();
        grid.near(scope, pos, reach, &mut out);
        out
    }

    #[test]
    fn a_look_finds_everything_within_its_reach_in_its_scope_ascending() {
        let mut grid = Grid::new(100.0);
        let there = WorldScope {
            virtual_world: 1,
            interior: 0,
            instance: 0,
        };
        grid.insert(HERE, [250.0, 0.0, 0.0], 3);
        grid.insert(HERE, [-99.0, 99.0, 50.0], 1);
        grid.insert(HERE, [0.0, 0.0, 0.0], 2);
        grid.insert(there, [0.0, 0.0, 0.0], 4);
        grid.insert(HERE, [1000.0, 0.0, 0.0], 5);
        let found = near(&grid, HERE, [0.0, 0.0, 0.0], 250.0);
        assert_eq!(found, [1, 2, 3], "the other scope and the far one stay out");
        assert_eq!(near(&grid, there, [0.0, 0.0, 0.0], 10.0), [4]);
    }

    #[test]
    fn a_reach_wider_than_the_grid_walks_its_cells() {
        let mut grid = Grid::new(100.0);
        grid.insert(HERE, [5000.0, -5000.0, 0.0], 7);
        grid.insert(HERE, [0.0, 0.0, 0.0], 6);
        assert_eq!(near(&grid, HERE, [0.0, 0.0, 0.0], 1.0e9), [6, 7]);
        assert_eq!(near(&grid, HERE, [0.0, 0.0, 0.0], f32::INFINITY), [6, 7]);
        assert!(near(&grid, HERE, [f32::NAN, 0.0, 0.0], 10.0).len() <= 2);
    }

    #[test]
    fn an_area_is_found_from_every_cell_it_crosses_unless_it_crosses_too_many() {
        let mut grid = Grid::new(100.0);
        assert!(grid.insert_area(HERE, [-50.0, -50.0], [150.0, 50.0], 9, 1));
        assert!(!grid.insert_area(HERE, [-5000.0, 0.0], [5000.0, 10.0], 9, 2));
        assert_eq!(near(&grid, HERE, [140.0, 40.0, 0.0], 0.0), [1]);
        assert_eq!(near(&grid, HERE, [-40.0, -40.0, 0.0], 0.0), [1]);
        assert!(near(&grid, HERE, [400.0, 0.0, 0.0], 0.0).is_empty());
    }

    #[test]
    fn a_rebuild_drops_what_the_last_one_held() {
        let mut grid = Grid::new(100.0);
        grid.insert(HERE, [0.0, 0.0, 0.0], 1);
        grid.clear();
        assert!(near(&grid, HERE, [0.0, 0.0, 0.0], 10.0).is_empty());
        grid.clear();
        assert!(grid.cells.is_empty(), "a cell empty for a whole build is let go");
    }
}
