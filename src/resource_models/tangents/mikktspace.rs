// Copyright (C) 2011 by Morten S. Mikkelsen
//
// This software is provided 'as-is', without any express or implied warranty. In no event will the authors be held
// liable for any damages arising from the use of this software.
//
// Permission is granted to anyone to use this software for any purpose, including commercial applications, and to alter
// it and redistribute it freely, subject to the following restrictions:
//
// 1. The origin of this software must not be misrepresented; you must not claim that you wrote the original software. If
//    you use this software in a product, an acknowledgment in the product documentation would be appreciated but is not
//    required.
// 2. Altered source versions must be plainly marked as such, and must not be misrepresented as being the original
//    software.
// 3. This notice may not be removed or altered from any source distribution.

//! MikkTSpace tangents of a triangle list as the reference implementation (<https://github.com/mmikk/MikkTSpace>)
//! computes them, bit for bit, so that a normal map baked against that code lights the model as it did there. The
//! reference's vertex welding and edge sort keep their quirks: they decide which triangles share a tangent. The tests
//! check the results against bevy_mikktspace with its default features, which restates the reference in Rust.
//!
//! This is an altered version of the reference: it takes triangles only, it runs without recursion, and no step takes
//! time with the square of the triangles around a vertex. The reference splits apart the triangles around a vertex
//! whose tangents or bitangents point opposite ways to within f32 rounding; where more than `SPLIT_LIMIT` triangles
//! around a vertex would share its tangent, this version does not, and the tangent those triangles share there can
//! differ widely from the reference's.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

/// A corner of a triangle as MikkTSpace reads it: position, unit normal and texture coordinate, V up the image.
pub(super) type Corner = ([f32; 3], [f32; 3], [f32; 2]);

type Vec3 = [f32; 3];

/// The most triangles of a group that are split into subgroups by the directions of their tangents. The split
/// takes time with the square of the triangles, and at the reference's threshold it only parts triangles whose
/// tangents or bitangents point opposite ways to within f32 rounding: their dot product rounds to -1 or less.
const SPLIT_LIMIT: usize = 64;

/// The seed of the pivots of the reference's edge sort.
const SORT_SEED: u32 = 39871946;

/// The cells along the longest axis that welding first sorts the corners into.
const WELD_CELLS: u16 = 2048;

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(v: Vec3, k: f32) -> Vec3 {
    [k * v[0], k * v[1], k * v[2]]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn not_zero(x: f32) -> bool {
    x.abs() > f32::MIN_POSITIVE
}

/// `v` scaled to length 1; `v` itself when no component is above the smallest normal f32.
fn normalized(v: Vec3) -> Vec3 {
    if v.iter().any(|&c| not_zero(c)) {
        scale(v, dot(v, v).sqrt().recip())
    } else {
        v
    }
}

/// `v` without its part along the unit `normal`, scaled to length 1.
fn flat(v: Vec3, normal: Vec3) -> Vec3 {
    normalized(sub(v, scale(normal, dot(normal, v))))
}

/// The index into the corners of the corner with id `face << 2 | k`, the reference's name of a corner.
fn corner_of(id: usize) -> usize {
    (id >> 2) * 3 + (id & 3)
}

/// A triangle of the input.
struct Triangle {
    face: usize,
    /// The good triangle across each side; side k runs from corner k to corner k + 1.
    neighbors: [Option<usize>; 3],
    /// The group each corner joined.
    groups: [Option<usize>; 3],
    /// The directions of the triangle's tangent and bitangent.
    s: Vec3,
    t: Vec3,
    /// Its texture coordinates give it no tangent: it joins any group, and adds nothing to the group's tangent.
    any: bool,
    /// Its texture coordinates are not mirrored.
    preserving: bool,
}

/// The MikkTSpace tangent of each of `corners`, three a triangle: its direction and the bitangent's sign. None for a
/// corner the reference leaves without one.
pub(super) fn tangents(corners: &[Corner]) -> Vec<Option<[f32; 4]>> {
    let faces = corners.len() / 3;
    let mut good = Vec::new();
    let mut degenerate = Vec::new();
    for face in 0..faces {
        match triangle(corners, face) {
            Some(t) => good.push(t),
            None => degenerate.push(blank(face)),
        }
    }
    // The id of the corner each corner is welded to, the good triangles' first.
    let mut ids: Vec<usize> = good
        .iter()
        .chain(&degenerate)
        .flat_map(|t| (0..3).map(move |k| (t.face << 2) | k))
        .collect();
    weld(corners, &mut ids);
    let (good_ids, degenerate_ids) = ids.split_at(good.len() * 3);
    link_neighbors(&mut good, good_ids);
    let mut out = vec![None; faces * 3];
    for (id, group) in build_groups(&mut good, good_ids).iter().enumerate() {
        write_group(corners, &good, good_ids, id, group, &mut out);
    }
    // A corner of a degenerate triangle takes the tangent of the first good corner welded with it.
    let mut first = HashMap::new();
    for (t, ids) in good.iter().zip(good_ids.as_chunks::<3>().0) {
        for (k, &id) in ids.iter().enumerate() {
            first.entry(id).or_insert(3 * t.face + k);
        }
    }
    for (t, ids) in degenerate.iter().zip(degenerate_ids.as_chunks::<3>().0) {
        for (k, id) in ids.iter().enumerate() {
            if let Some(&from) = first.get(id) {
                out[3 * t.face + k] = out[from];
            }
        }
    }
    out
}

fn blank(face: usize) -> Triangle {
    Triangle {
        face,
        neighbors: [None; 3],
        groups: [None; 3],
        s: [0.0; 3],
        t: [0.0; 3],
        any: false,
        preserving: false,
    }
}

/// Face `face` of `corners` with its first-order tangent; None when two of its corners have one position.
fn triangle(corners: &[Corner], face: usize) -> Option<Triangle> {
    let [a, b, c] = [0, 1, 2].map(|k| corners[3 * face + k]);
    if a.0 == b.0 || b.0 == c.0 || c.0 == a.0 {
        return None;
    }
    let d = [b.2, c.2].map(|uv| [uv[0] - a.2[0], uv[1] - a.2[1]]);
    let dp = [sub(b.0, a.0), sub(c.0, a.0)];
    let signed_area = d[0][0] * d[1][1] - d[0][1] * d[1][0];
    let area = signed_area.abs();
    let s = sub(scale(dp[0], d[1][1]), scale(dp[1], d[0][1]));
    let t = add(scale(dp[0], -d[1][0]), scale(dp[1], d[0][0]));
    let mut triangle = blank(face);
    triangle.preserving = signed_area > 0.0;
    triangle.any = true;
    if not_zero(area) {
        let sign = if triangle.preserving { 1.0 } else { -1.0 };
        triangle.s = scale(normalized(s), sign);
        triangle.t = scale(normalized(t), sign);
        let length = |v: Vec3| dot(v, v).sqrt();
        triangle.any = !(not_zero(length(s) / area) && not_zero(length(t) / area));
    }
    Some(triangle)
}

/// A corner on its way through welding.
struct Welding {
    position: Vec3,
    /// Its place in the ids being welded.
    index: usize,
    cell: u16,
}

fn bounds(points: impl Iterator<Item = Vec3>) -> Option<(Vec3, Vec3)> {
    points.fold(None, |state, p| {
        let (min, max) = state.unwrap_or((p, p));
        Some(([0, 1, 2].map(|k| min[k].min(p[k])), [0, 1, 2].map(|k| max[k].max(p[k]))))
    })
}

fn longest(extent: Vec3) -> usize {
    if extent[1] > extent[0] && extent[1] > extent[2] {
        1
    } else if extent[2] > extent[0] {
        2
    } else {
        0
    }
}

/// Points each of `ids` at the first corner with its position, normal and texture coordinate, in the reference's
/// order: it sorts the corners into cells along the longest axis, then halves each cell until its corners share a
/// position.
fn weld(corners: &[Corner], ids: &mut [usize]) {
    let position = |id: usize| corners[corner_of(id)].0;
    let Some((min, max)) = bounds(ids.iter().map(|&id| position(id))) else {
        return;
    };
    let extent = sub(max, min);
    let axis = longest(extent);
    let mut weldings: Vec<Welding> = ids
        .iter()
        .enumerate()
        .map(|(index, &id)| {
            let p = position(id);
            let along = (p[axis] - min[axis]) / extent[axis];
            // A float cast saturates, and NaN casts to 0.
            let cell = (f32::from(WELD_CELLS) * along.clamp(0.0, 1.0)) as u16;
            Welding {
                position: p,
                index,
                cell: cell.min(WELD_CELLS - 1),
            }
        })
        .collect();
    weldings.sort_by_key(|w| w.cell);
    for cell in weldings.chunk_by_mut(|a, b| a.cell == b.cell) {
        weld_cell(corners, ids, cell);
    }
}

fn weld_cell(corners: &[Corner], ids: &mut [usize], cell: &mut [Welding]) {
    // The parts are disjoint, and corners with one position end up in one part: their order does not matter.
    let mut pending = vec![(0, cell.len())];
    while let Some((start, end)) = pending.pop() {
        let part = &mut cell[start..end];
        if part.len() < 2 {
            continue;
        }
        let Some((min, max)) = bounds(part.iter().map(|w| w.position)) else {
            continue;
        };
        let axis = longest(sub(max, min));
        let split = 0.5 * (max[axis] + min[axis]);
        if !split.is_finite() {
            continue;
        }
        if !(min[axis] < split && split < max[axis]) {
            merge_equal(corners, ids, part);
            continue;
        }
        let below = partition(part, axis, split);
        pending.push((start, start + below));
        pending.push((start + below, end));
    }
}

/// Moves the corners of `part` below `split` on `axis` before the others, as the reference swaps them; returns how many
/// come first.
fn partition(part: &mut [Welding], axis: usize, split: f32) -> usize {
    let (mut start, mut end) = (0, part.len());
    while end - start >= 2 {
        let Some(a) = (start..end).find(|&i| part[i].position[axis] >= split) else {
            start = end;
            break;
        };
        match (a + 1..end).rev().find(|&i| part[i].position[axis] < split) {
            Some(b) => {
                part.swap(a, b);
                start = a + 1;
                end = b;
            }
            None => {
                start = a;
                end = a + 1;
            }
        }
    }
    if start < end && part[start].position[axis] < split {
        start + 1
    } else {
        start
    }
}

/// Points each corner of `part` at the first before it with an equal position, normal and texture coordinate, equal as
/// f32 compare: -0 equals 0, and NaN equals nothing.
fn merge_equal(corners: &[Corner], ids: &mut [usize], part: &[Welding]) {
    let mut first: HashMap<[u32; 8], usize> = HashMap::new();
    for w in part {
        let id = ids[w.index];
        let (_, normal, uv) = corners[corner_of(id)];
        let values = [
            w.position[0],
            w.position[1],
            w.position[2],
            normal[0],
            normal[1],
            normal[2],
            uv[0],
            uv[1],
        ];
        if values.iter().any(|v| v.is_nan()) {
            continue;
        }
        let key = values.map(|v| if v == 0.0 { 0 } else { v.to_bits() });
        match first.entry(key) {
            Entry::Occupied(e) => ids[w.index] = *e.get(),
            Entry::Vacant(e) => {
                e.insert(id);
            }
        }
    }
}

/// A side of a good triangle; its corners are distinct, so its key (`low`, `high`, `triangle`) is unique.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    low: usize,
    high: usize,
    triangle: usize,
    side: usize,
    /// It runs from `low` to `high` in its triangle.
    forward: bool,
}

/// Links the good triangles across their sides, as the reference pairs sides that join the same corners in opposite
/// directions.
fn link_neighbors(triangles: &mut [Triangle], ids: &[usize]) {
    let mut edges: Vec<Edge> = ids
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .flat_map(|(triangle, &c)| {
            (0..3).map(move |side| {
                let (a, b) = (c[side], c[(side + 1) % 3]);
                Edge {
                    low: a.min(b),
                    high: a.max(b),
                    triangle,
                    side,
                    forward: a < b,
                }
            })
        })
        .collect();
    sort_edges(&mut edges);
    for run in edges.chunk_by(|a, b| (a.low, a.high) == (b.low, b.high)) {
        pair_run(triangles, run);
    }
}

/// Pairs the sides of `run`, which join the same corners: each side still open takes the first later open one that runs
/// the other way. A cursor for each way keeps this linear: a side it passes is behind the current one or taken for
/// good.
fn pair_run(triangles: &mut [Triangle], run: &[Edge]) {
    let open = |triangles: &[Triangle], e: &Edge| triangles[e.triangle].neighbors[e.side].is_none();
    let ways: [Vec<usize>; 2] =
        [false, true].map(|forward| (0..run.len()).filter(|&i| run[i].forward == forward).collect());
    let mut cursors = [0; 2];
    for (i, edge) in run.iter().enumerate() {
        if !open(triangles, edge) {
            continue;
        }
        let way = usize::from(!edge.forward);
        let cursor = &mut cursors[way];
        while ways[way]
            .get(*cursor)
            .is_some_and(|&j| j <= i || !open(triangles, &run[j]))
        {
            *cursor += 1;
        }
        if let Some(&j) = ways[way].get(*cursor) {
            let other = run[j];
            triangles[edge.triangle].neighbors[edge.side] = Some(other.triangle);
            triangles[other.triangle].neighbors[other.side] = Some(edge.triangle);
        }
    }
}

/// Sorts `edges` as the reference does: by `low` with its quicksort, then fully, except among the edges of the largest
/// `low`, where only each run of one `high` is sorted by triangle, and not the last run. The order left among those
/// edges decides which sides pair.
fn sort_edges(edges: &mut [Edge]) {
    quicksort_by_low(edges);
    let last = edges
        .chunk_by(|a, b| a.low == b.low)
        .next_back()
        .map_or(0, <[Edge]>::len);
    let (sorted, last) = edges.split_at_mut(edges.len() - last);
    sorted.sort_unstable();
    let mut runs: Vec<&mut [Edge]> = last.chunk_by_mut(|a, b| a.high == b.high).collect();
    runs.pop();
    for run in runs {
        run.sort_unstable_by_key(|e| e.triangle);
    }
}

/// The reference's quicksort by `low`, its pivots drawn from a fixed seed.
fn quicksort_by_low(edges: &mut [Edge]) {
    let mut pending = vec![(0, edges.len(), SORT_SEED)];
    while let Some((start, end, seed)) = pending.pop() {
        let part = &mut edges[start..end];
        if part.len() <= 2 {
            part.sort_unstable_by_key(|e| e.low);
            continue;
        }
        let seed = seed.wrapping_add(seed.rotate_left(seed & 31)).wrapping_add(3);
        // Fewer than 2^32 edges: the length fits.
        let pivot = part[(seed % part.len() as u32) as usize].low;
        let (mut a, mut b) = (0, part.len() - 1);
        while a <= b {
            while part[a].low < pivot {
                a += 1;
            }
            while part[b].low > pivot {
                b -= 1;
            }
            if a <= b {
                part.swap(a, b);
                a += 1;
                b = b.saturating_sub(1);
            }
        }
        pending.push((start, start + b + 1, seed));
        pending.push((start + a, end, seed));
    }
}

/// The good triangles around one welded corner that share its tangent, gathered by the reference's four rules.
struct Group {
    /// The id of the corner.
    corner: usize,
    preserving: bool,
    /// The triangles, in the order they joined.
    triangles: Vec<usize>,
}

/// The triangles across the two sides of `t` that meet at corner `k`.
fn beside(t: &Triangle, k: usize) -> [Option<usize>; 2] {
    [t.neighbors[(k + 2) % 3], t.neighbors[k]]
}

/// Gathers the groups: from each corner of a triangle with a tangent, the triangles reached across the sides at the
/// corner that are not mirrored the other way, depth first as the reference recurses.
fn build_groups(triangles: &mut [Triangle], ids: &[usize]) -> Vec<Group> {
    let mut groups = Vec::new();
    for first in 0..triangles.len() {
        for k in 0..3 {
            let t = &mut triangles[first];
            if t.any || t.groups[k].is_some() {
                continue;
            }
            let id = groups.len();
            t.groups[k] = Some(id);
            let mut group = Group {
                corner: ids[3 * first + k],
                preserving: t.preserving,
                triangles: vec![first],
            };
            let mut pending = vec![(beside(t, k), 0)];
            while let Some((next, taken)) = pending.last_mut() {
                let Some(&next) = next.get(*taken) else {
                    pending.pop();
                    continue;
                };
                *taken += 1;
                let Some(n) = next else { continue };
                let Some(at) = (0..3).find(|&c| ids[3 * n + c] == group.corner) else {
                    continue;
                };
                let t = &mut triangles[n];
                if t.groups[at].is_some() {
                    continue;
                }
                // The first group to reach a triangle without a tangent decides its mirroring.
                if t.any && t.groups == [None; 3] {
                    t.preserving = group.preserving;
                }
                if t.preserving != group.preserving {
                    continue;
                }
                t.groups[at] = Some(id);
                group.triangles.push(n);
                pending.push((beside(t, at), 0));
            }
            groups.push(group);
        }
    }
    groups
}

/// The angle at the corner with id `corner` of the triangle with corner ids `ids`, between its sides laid flat around
/// `normal`.
fn angle(corners: &[Corner], ids: &[usize], corner: usize, normal: Vec3) -> f32 {
    let Some(k) = ids.iter().position(|&id| id == corner) else {
        return 0.0;
    };
    let position = |k: usize| corners[corner_of(ids[k % 3])].0;
    let sides = [position(k + 1), position(k + 2)].map(|p| flat(sub(p, position(k)), normal));
    // In f64, as the reference.
    f64::from(dot(sides[0], sides[1]).clamp(-1.0, 1.0)).acos() as f32
}

/// Gives each corner of `group` the tangent of its subgroup: the triangles of the group whose tangent and bitangent,
/// laid flat around the corner's normal, have dot products above -1 with its own, and those without a tangent. The
/// tangent of a subgroup is the sum of its triangles' tangents weighted by their angles at the corner.
fn write_group(
    corners: &[Corner],
    triangles: &[Triangle],
    ids: &[usize],
    id: usize,
    group: &Group,
    out: &mut [Option<[f32; 4]>],
) {
    let normal = corners[corner_of(group.corner)].1;
    let mut members = group.triangles.clone();
    members.sort_unstable();
    let any: Vec<bool> = members.iter().map(|&m| triangles[m].any).collect();
    let s: Vec<Vec3> = members.iter().map(|&m| flat(triangles[m].s, normal)).collect();
    let weighted: Vec<Vec3> = members
        .iter()
        .zip(&s)
        .map(|(&m, &s)| {
            if triangles[m].any {
                s
            } else {
                scale(s, angle(corners, &ids[3 * m..][..3], group.corner, normal))
            }
        })
        .collect();
    // The reference adds in the order of the triangles.
    let tangent = |subgroup: &mut dyn Iterator<Item = usize>| {
        normalized(
            subgroup
                .filter(|&i| !any[i])
                .fold([0.0; 3], |sum, i| add(sum, weighted[i])),
        )
    };
    let sign = if group.preserving { 1.0 } else { -1.0 };
    let mut write = |m: usize, [x, y, z]: Vec3| {
        let t = &triangles[m];
        if let Some(k) = t.groups.iter().position(|&g| g == Some(id)) {
            out[3 * t.face + k] = Some([x, y, z, sign]);
        }
    };
    if members.len() > SPLIT_LIMIT {
        let all = tangent(&mut (0..members.len()));
        group.triangles.iter().for_each(|&m| write(m, all));
        return;
    }
    let t: Vec<Vec3> = members.iter().map(|&m| flat(triangles[m].t, normal)).collect();
    let mut subgroups: HashMap<Vec<usize>, Vec3> = HashMap::new();
    for (a, &m) in members.iter().enumerate() {
        let subgroup: Vec<usize> = (0..members.len())
            .filter(|&b| any[a] || any[b] || a == b || (dot(s[a], s[b]) > -1.0 && dot(t[a], t[b]) > -1.0))
            .collect();
        let value = match subgroups.entry(subgroup) {
            Entry::Occupied(e) => *e.get(),
            Entry::Vacant(e) => {
                let value = tangent(&mut e.key().iter().copied());
                *e.insert(value)
            }
        };
        write(m, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use bevy_mikktspace::{Geometry, TangentSpace, generate_tangents};

    struct Reference<'a> {
        corners: &'a [Corner],
        out: Vec<Option<[f32; 4]>>,
    }

    impl Geometry for Reference<'_> {
        fn num_faces(&self) -> usize {
            self.corners.len() / 3
        }
        fn num_vertices_of_face(&self, _face: usize) -> usize {
            3
        }
        fn position(&self, face: usize, vert: usize) -> [f32; 3] {
            self.corners[3 * face + vert].0
        }
        fn normal(&self, face: usize, vert: usize) -> [f32; 3] {
            self.corners[3 * face + vert].1
        }
        fn tex_coord(&self, face: usize, vert: usize) -> [f32; 2] {
            self.corners[3 * face + vert].2
        }
        fn set_tangent(&mut self, tangent_space: Option<TangentSpace>, face: usize, vert: usize) {
            self.out[3 * face + vert] = tangent_space.map(|t| t.tangent_encoded());
        }
    }

    fn reference(corners: &[Corner]) -> Vec<Option<[f32; 4]>> {
        let mut r = Reference {
            corners,
            out: vec![None; corners.len()],
        };
        // The error type has no values.
        let _ = generate_tangents(&mut r);
        r.out
    }

    fn assert_as_reference(corners: &[Corner], what: &str) {
        let bits = |t: &Option<[f32; 4]>| t.map(|t| t.map(f32::to_bits));
        let ours = tangents(corners);
        let theirs = reference(corners);
        if let Some(k) = (0..corners.len()).find(|&k| bits(&ours[k]) != bits(&theirs[k])) {
            panic!(
                "{what}: corner {k} of {}: {:?}, the reference {:?}",
                corners.len(),
                ours[k],
                theirs[k]
            );
        }
    }

    /// A xorshift generator: the meshes repeat from run to run.
    struct Random(u64);

    impl Random {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
        fn pick<T: Copy>(&mut self, from: &[T]) -> T {
            from[self.below(from.len())]
        }
        fn unit(&mut self) -> f32 {
            self.below(1 << 20) as f32 / (1 << 20) as f32
        }
    }

    /// A few vertices on a coarse lattice, drawn by triangles that repeat, turn over and fold onto themselves: welded,
    /// degenerate, mirrored and shared sides come often.
    fn tangled(r: &mut Random) -> Vec<Corner> {
        const COORDS: [f32; 6] = [0.0, -0.0, 1.0, -1.0, 0.5, 2.0];
        const UVS: [f32; 4] = [0.0, 0.25, 0.5, 1.0];
        const NORMALS: [Vec3; 5] = [
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.6, 0.0, 0.8],
            [0.0, 0.0, -1.0],
        ];
        let vertices: Vec<Corner> = (0..3 + r.below(10))
            .map(|_| {
                let p = [r.pick(&COORDS), r.pick(&COORDS), r.pick(&COORDS)];
                (p, r.pick(&NORMALS), [r.pick(&UVS), r.pick(&UVS)])
            })
            .collect();
        let mut triangles: Vec<[usize; 3]> = Vec::new();
        for _ in 0..1 + r.below(40) {
            let t = match r.below(4) {
                0 if !triangles.is_empty() => {
                    let [a, b, c] = r.pick(&triangles);
                    [a, c, b]
                }
                1 if !triangles.is_empty() => r.pick(&triangles),
                _ => [0; 3].map(|_| r.below(vertices.len())),
            };
            triangles.push(t);
        }
        triangles.iter().flatten().map(|&v| vertices[v]).collect()
    }

    /// A bumpy grid of quads, each quad's texture coordinates turned, mirrored or squashed at random.
    fn grid(r: &mut Random, w: usize, h: usize) -> Vec<Corner> {
        let at = |x: usize, y: usize, r: &mut Random| -> Vec3 { [x as f32, y as f32, 0.3 * r.unit()] };
        let points: Vec<Vec<Vec3>> = (0..=h).map(|y| (0..=w).map(|x| at(x, y, r)).collect()).collect();
        let mut corners = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let quad = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)];
                let mirror = r.below(3) == 0;
                let squash = if r.below(5) == 0 { 0.0 } else { 1.0 };
                let uv = |(qx, qy): (usize, usize)| {
                    let u = if mirror { -(qx as f32) } else { qx as f32 };
                    [u / w as f32, squash * qy as f32 / h as f32]
                };
                let normal = [0.0, 0.0, 1.0];
                for k in [0, 1, 2, 0, 2, 3] {
                    let (qx, qy) = quad[k];
                    corners.push((points[qy][qx], normal, uv(quad[k])));
                }
            }
        }
        corners
    }

    #[test]
    fn tangled_meshes_take_the_reference_tangents() {
        let mut r = Random(0x9e37_79b9_7f4a_7c15);
        for n in 0..4000 {
            assert_as_reference(&tangled(&mut r), &format!("mesh {n}"));
        }
    }

    #[test]
    fn grids_take_the_reference_tangents() {
        let mut r = Random(0x2545_f491_4f6c_dd1d);
        for n in 0..40 {
            let (w, h) = (1 + r.below(12), 1 + r.below(12));
            assert_as_reference(&grid(&mut r, w, h), &format!("grid {n} of {w}x{h}"));
        }
    }

    #[test]
    fn a_fan_past_the_split_limit_takes_the_reference_tangents() {
        // Its tangents all run one way: no triangles are split apart.
        let n = 1000;
        let rim = |i: usize| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            (
                [a.cos(), a.sin(), 0.0],
                [0.0, 0.0, 1.0],
                [0.5 + 0.5 * a.cos(), 0.5 + 0.5 * a.sin()],
            )
        };
        let middle = ([0.0; 3], [0.0, 0.0, 1.0], [0.5, 0.5]);
        let corners: Vec<Corner> = (0..n).flat_map(|i| [middle, rim(i), rim((i + 1) % n)]).collect();
        assert!(n > SPLIT_LIMIT);
        assert_as_reference(&corners, "fan");
    }

    #[test]
    fn a_triangle_repeated_both_ways_takes_the_reference_tangents() {
        let a = ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0]);
        let b = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0]);
        let c = ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0]);
        let mut r = Random(7);
        let corners: Vec<Corner> = (0..600)
            .flat_map(|_| if r.below(3) == 0 { [a, c, b] } else { [a, b, c] })
            .collect();
        assert_as_reference(&corners, "repeated triangle");
    }

    #[test]
    fn opposite_tangents_around_a_vertex_are_split_within_the_limit() {
        // Eight triangles around the middle whose texture turns twice as fast as they do: the tangents of triangles half
        // a turn apart run exactly opposite ways, and the reference keeps those apart.
        let normal = [0.0, 0.0, 1.0];
        let rim = [
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
            [-1.0, 1.0],
            [-1.0, 0.0],
            [-1.0, -1.0],
            [0.0, -1.0],
            [1.0, -1.0],
        ];
        let uvs = [[1.0, 0.5], [0.5, 1.0], [0.0, 0.5], [0.5, 0.0]];
        let corner = |i: usize| ([rim[i % 8][0], rim[i % 8][1], 0.0], normal, uvs[i % 4]);
        let corners: Vec<Corner> = (0..8)
            .flat_map(|i| [([0.0; 3], normal, [0.5, 0.5]), corner(i), corner(i + 1)])
            .collect();
        assert_as_reference(&corners, "turning fan");
        let middles: Vec<_> = tangents(&corners).into_iter().step_by(3).collect();
        assert!(middles.iter().any(|m| *m != middles[0]), "{middles:?}");
    }
}
