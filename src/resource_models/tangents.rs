//! Normals and tangents of a model's vertices (docs/protocol/resources.md §Model files): the glb's own, or worked out as
//! the tools that bake normal maps work them out, so a baked map lights the model as it lit it there.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::Writer;

mod mikktspace;

use mikktspace::Corner;

/// A snorm16 component of a model file: -32767..=32767 for -1..=1.
const SNORM: f32 = 32767.0;

/// `v` scaled to length 1; None for a vector that is not finite or has no length.
pub(super) fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (n > 1e-12 && n.is_finite()).then(|| v.map(|c| c / n))
}

/// `v` scaled to length 1, however short; None for a vector that is not finite or is zero. For a direction whose length
/// carries no meaning, such as a normal turned by a cofactor matrix.
pub(super) fn direction(v: [f32; 3]) -> Option<[f32; 3]> {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (n > 0.0 && n.is_finite()).then(|| v.map(|c| c / n))
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `tangent` made square to the unit `normal` and of length 1, keeping its bitangent sign; any square direction when it
/// runs along the normal.
pub(super) fn square(normal: [f32; 3], tangent: [f32; 4]) -> [f32; 4] {
    let off = |v: [f32; 3]| {
        let d = dot(v, normal);
        [0, 1, 2].map(|k| v[k] - normal[k] * d)
    };
    // A short remainder of the first projection keeps its rounding, which scaling to length 1 magnifies; a second
    // projection takes it out.
    let along = unit(off([tangent[0], tangent[1], tangent[2]]))
        .map(|a| unit(off(a)).unwrap_or(a))
        .unwrap_or_else(|| {
            let helper = if normal[2].abs() < 0.9 {
                [0.0, 0.0, 1.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            unit(cross(helper, normal)).unwrap_or([1.0, 0.0, 0.0])
        });
    [along[0], along[1], along[2], if tangent[3] < 0.0 { -1.0 } else { 1.0 }]
}

/// The area-weighted normal of the triangles around each vertex of `vertices`; one on no triangle, or only on flat
/// ones, points up. `triangles` wind counter-clockwise seen from outside and name only those vertices.
pub(super) fn face_normals(
    position: impl Fn(usize) -> [f32; 3],
    vertices: Range<usize>,
    triangles: &[[u16; 3]],
) -> Vec<[f32; 3]> {
    let mut sums = vec![[0.0f32; 3]; vertices.len()];
    for t in triangles {
        let [a, b, c] = t.map(|i| position(usize::from(i)));
        let n = cross([0, 1, 2].map(|k| b[k] - a[k]), [0, 1, 2].map(|k| c[k] - a[k]));
        for &i in t {
            let s = &mut sums[usize::from(i) - vertices.start];
            (0..3).for_each(|k| s[k] += n[k]);
        }
    }
    sums.into_iter().map(|s| unit(s).unwrap_or([0.0, 0.0, 1.0])).collect()
}

/// The MikkTSpace tangent of each corner of `triangles`, three a triangle; `vertex` gives the position, unit normal and
/// glTF texture coordinate of the vertices they name.
pub(super) fn corner_tangents(vertex: impl Fn(usize) -> Corner, triangles: &[[u16; 3]]) -> Vec<[f32; 4]> {
    // glTF's V runs down the image and the bakers' up: as they read it, the bitangent runs toward the top row, which is
    // +Y of a glTF normal map.
    let corners: Vec<Corner> = triangles
        .iter()
        .flatten()
        .map(|&i| {
            let (position, normal, [u, v]) = vertex(usize::from(i));
            (position, normal, [u, 1.0 - v])
        })
        .collect();
    mikktspace::tangents(&corners)
        .into_iter()
        .zip(&corners)
        .map(|(tangent, &(_, normal, _))| square(normal, tangent.unwrap_or([1.0, 0.0, 0.0, 1.0])))
        .collect()
}

fn snorm(c: f32) -> i16 {
    // Within -1..=1: the rounded value fits.
    (c.clamp(-1.0, 1.0) * SNORM).round() as i16
}

/// Gives each vertex `triangles` name the tangent of its corners (`corner_tangents`). The first tangent a vertex takes
/// is `put(vertex, tangent, true)`, which returns it; each other tangent of its corners is a copy of the vertex,
/// `put(vertex, tangent, false)`, which returns the copy, and the corners take it. Tangents that a model file writes
/// the same are one.
pub(super) fn place_tangents(
    triangles: &mut [[u16; 3]],
    corners: &[[f32; 4]],
    mut put: impl FnMut(u16, [f32; 4], bool) -> Result<u16, String>,
) -> Result<(), String> {
    let mut placed: HashMap<(u16, [i16; 4]), u16> = HashMap::new();
    let mut taken: HashSet<u16> = HashSet::new();
    for (t, triangle) in triangles.iter_mut().enumerate() {
        for (k, corner) in triangle.iter_mut().enumerate() {
            let tangent = corners[t * 3 + k];
            let key = (*corner, tangent.map(snorm));
            if let Some(&at) = placed.get(&key) {
                *corner = at;
                continue;
            }
            let first = taken.insert(*corner);
            let at = put(*corner, tangent, first)?;
            placed.insert(key, at);
            *corner = at;
        }
    }
    Ok(())
}

/// A vertex's unit normal and its tangent (w the bitangent sign) as a model file carries them: seven snorm16.
pub(super) fn write_frame(w: &mut Writer, normal: [f32; 3], tangent: [f32; 4]) {
    for c in normal.into_iter().chain(tangent) {
        w.0.extend_from_slice(&snorm(c).to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::super::MAX_TRIANGLES;
    use super::*;

    /// Positions, texture coordinates and triangles.
    type Mesh = (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<[u16; 3]>);

    /// A quad in the game's XY plane facing up, its UVs as glTF has them: U along +X, V down the image along -Y.
    fn quad(flip_u: bool) -> Mesh {
        let positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        let u = |x: f32| if flip_u { 1.0 - x } else { x };
        let uvs = vec![[u(0.0), 1.0], [u(1.0), 1.0], [u(1.0), 0.0], [u(0.0), 0.0]];
        (positions, uvs, vec![[0, 1, 2], [0, 2, 3]])
    }

    fn tangents_of(positions: &[[f32; 3]], uvs: &[[f32; 2]], triangles: &[[u16; 3]]) -> Vec<[f32; 4]> {
        let normals = face_normals(|i| positions[i], 0..positions.len(), triangles);
        corner_tangents(|i| (positions[i], normals[i], uvs[i]), triangles)
    }

    #[test]
    fn the_tangent_runs_along_u_and_the_bitangent_toward_the_top_row() {
        let (positions, uvs, triangles) = quad(false);
        for t in tangents_of(&positions, &uvs, &triangles) {
            assert!(
                (t[0] - 1.0).abs() < 1e-5 && t[1].abs() < 1e-5 && t[2].abs() < 1e-5,
                "{t:?}"
            );
            // cross(up, +X) is +Y, toward V = 0.
            assert_eq!(t[3], 1.0);
        }
        let (positions, uvs, triangles) = quad(true);
        for t in tangents_of(&positions, &uvs, &triangles) {
            assert!((t[0] + 1.0).abs() < 1e-5, "mirrored U runs along -X: {t:?}");
            // cross(up, -X) is -Y: the bitangent sign turns it back toward V = 0.
            assert_eq!(t[3], -1.0);
        }
    }

    #[test]
    fn a_vertex_shared_by_mirrored_halves_is_split_and_the_rest_are_kept() {
        // Two quads side by side, the right one mirrored in U; the middle edge's vertices are shared, with the same UVs.
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
        ];
        let uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0], [0.0, 1.0], [0.0, 0.0]];
        let mut triangles = vec![[0, 1, 2], [0, 2, 3], [1, 4, 5], [1, 5, 2]];
        let corners = tangents_of(&positions, &uvs, &triangles);
        let mut tangents = vec![[0.0; 4]; positions.len()];
        let mut copies = Vec::new();
        place_tangents(&mut triangles, &corners, |v, t, first| {
            if first {
                tangents[usize::from(v)] = t;
                return Ok(v);
            }
            copies.push((v, t));
            Ok((positions.len() + copies.len() - 1) as u16)
        })
        .unwrap();
        assert_eq!(copies.len(), 2, "the two middle vertices: {copies:?}");
        assert!(copies.iter().all(|(v, t)| (*v == 1 || *v == 2) && t[3] == -1.0));
        assert_eq!(
            triangles[..2],
            [[0, 1, 2], [0, 2, 3]],
            "the left quad keeps its vertices"
        );
        assert_eq!(
            triangles[2..],
            [[6, 4, 5], [6, 5, 7]],
            "the right quad takes the copies"
        );
        assert_eq!(tangents[4][3], -1.0);
    }

    #[test]
    fn a_fan_of_every_triangle_a_model_may_have_is_computed() {
        // Every triangle around the middle vertex: the time grows with the triangles, not with their square. U runs
        // along +Y, so a corner left with the fallback tangent along +X fails.
        let n = MAX_TRIANGLES;
        let mut positions = vec![[0.0f32, 0.0, 0.0]];
        let mut uvs = vec![[0.5f32, 0.5]];
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            positions.push([a.cos(), a.sin(), 0.0]);
            uvs.push([0.5 + 0.5 * a.sin(), 0.5 + 0.5 * a.cos()]);
        }
        let triangles: Vec<[u16; 3]> = (0..n).map(|i| [0, (1 + i) as u16, (1 + (i + 1) % n) as u16]).collect();
        let tangents = tangents_of(&positions, &uvs, &triangles);
        assert_eq!(tangents.len(), 3 * n);
        assert!(tangents.iter().all(|t| (t[1] - 1.0).abs() < 1e-3 && t[3] == 1.0));
    }

    #[test]
    fn a_triangle_repeated_to_the_limit_is_computed() {
        // Each side is shared by every copy: the sides pair in time with the copies, not with their square. U runs
        // along +Y, so a corner left with the fallback tangent along +X fails.
        let positions = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let uvs = [[0.0f32, 0.0], [0.0, 1.0], [1.0, 0.0]];
        let triangles = vec![[0u16, 1, 2]; MAX_TRIANGLES];
        let tangents = tangents_of(&positions, &uvs, &triangles);
        assert!(tangents.iter().all(|t| (t[1] - 1.0).abs() < 1e-5 && t[3] == 1.0));
    }

    #[test]
    fn points_and_a_vertex_with_a_texture_coordinate_for_each_triangle_are_computed() {
        // A fan whose middle takes another texture coordinate in each triangle, and as many triangles that are points,
        // each in its own place: welding and the points take time with the corners, not with their square.
        let n = MAX_TRIANGLES / 3;
        let mut positions = Vec::new();
        let mut uvs = Vec::new();
        let mut triangles = Vec::new();
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            positions.push([a.cos(), a.sin(), 0.0]);
            uvs.push([0.5 + 0.5 * a.cos(), 0.5 - 0.5 * a.sin()]);
        }
        for i in 0..n {
            positions.push([0.0, 0.0, 0.0]);
            uvs.push([i as f32 / n as f32, 0.0]);
            triangles.push([(n + i) as u16, i as u16, ((i + 1) % n) as u16]);
        }
        for i in 0..n {
            positions.push([i as f32, 0.0, 5.0]);
            uvs.push([0.0, 0.0]);
            triangles.push([(2 * n + i) as u16; 3]);
        }
        let tangents = tangents_of(&positions, &uvs, &triangles);
        assert_eq!(tangents.len(), 3 * triangles.len());
    }

    #[test]
    fn a_tangent_along_the_normal_is_made_square_to_it() {
        let t = square([0.0, 0.0, 1.0], [0.0, 0.0, 1.0, -1.0]);
        assert!(dot([t[0], t[1], t[2]], [0.0, 0.0, 1.0]).abs() < 1e-6);
        assert!((dot([t[0], t[1], t[2]], [t[0], t[1], t[2]]) - 1.0).abs() < 1e-6);
        assert_eq!(t[3], -1.0);
    }

    #[test]
    fn a_tangent_close_to_the_normal_is_made_square_to_it_within_rounding() {
        let normal = unit([1.0, 1.0, 1.0]).unwrap();
        for k in 1..64 {
            let e = k as f32 * 1e-6;
            let t = square(normal, [normal[0] + e, normal[1] - 2.0 * e, normal[2] + e, 1.0]);
            let d = dot([t[0], t[1], t[2]], normal);
            assert!(d.abs() < 1e-5, "{e}: {d}");
        }
    }

    #[test]
    fn a_frame_is_seven_snorm16() {
        let mut w = Writer(Vec::new());
        write_frame(&mut w, [0.0, -1.0, 0.0], [1.0, 0.0, 0.0, -1.0]);
        let values: Vec<i16> = w.0.chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        assert_eq!(values, [0, -32767, 0, 32767, 0, 0, -32767]);
    }
}
