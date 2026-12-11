//! Pieces of an object model (ADR 0083): the nodes directly under the glb's `pieces` node, which fly apart when an object
//! of the model breaks. The format of the pieces in a model file is in docs/protocol/resources.md §Model files.

use super::{IDENTITY, Matrix, Writer, inverse, parts::game_matrix};

/// Up to this many pieces a model.
pub(crate) const MAX_PIECES: usize = 32;

/// The triangle group of the first piece; piece `i` is `FIRST_GROUP + i`.
pub(crate) const FIRST_GROUP: u8 = 0x80;

/// A piece: the place of its own space on the model, a rotation and a translation in game axes. The piece's node's
/// scale and shear stay in its vertices.
#[derive(Debug)]
pub(crate) struct Piece {
    pub node: usize,
    pub rotation: [f32; 4],
    pub translation: [f32; 3],
    /// The place as a matrix in game axes, which puts the piece's triangles where the glb draws them.
    pub rest: Matrix,
}

fn normalized(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len.is_finite() && len > 1e-6).then(|| v.map(|c| c / len))
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The unit quaternion x, y, z, w of the rotation in the upper 3x3 of `m` (column-major).
fn quaternion(m: &Matrix) -> [f32; 4] {
    let at = |row: usize, col: usize| m[col * 4 + row];
    let trace = at(0, 0) + at(1, 1) + at(2, 2);
    let q = if trace > 0.0 {
        let k = 0.5 / (trace + 1.0).sqrt();
        [
            (at(2, 1) - at(1, 2)) * k,
            (at(0, 2) - at(2, 0)) * k,
            (at(1, 0) - at(0, 1)) * k,
            0.25 / k,
        ]
    } else if at(0, 0) > at(1, 1) && at(0, 0) > at(2, 2) {
        let k = 2.0 * (1.0 + at(0, 0) - at(1, 1) - at(2, 2)).sqrt();
        [
            0.25 * k,
            (at(0, 1) + at(1, 0)) / k,
            (at(0, 2) + at(2, 0)) / k,
            (at(2, 1) - at(1, 2)) / k,
        ]
    } else if at(1, 1) > at(2, 2) {
        let k = 2.0 * (1.0 + at(1, 1) - at(0, 0) - at(2, 2)).sqrt();
        [
            (at(0, 1) + at(1, 0)) / k,
            0.25 * k,
            (at(1, 2) + at(2, 1)) / k,
            (at(0, 2) - at(2, 0)) / k,
        ]
    } else {
        let k = 2.0 * (1.0 + at(2, 2) - at(0, 0) - at(1, 1)).sqrt();
        [
            (at(0, 2) + at(2, 0)) / k,
            (at(1, 2) + at(2, 1)) / k,
            0.25 * k,
            (at(1, 0) - at(0, 1)) / k,
        ]
    };
    let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    q.map(|c| c / len)
}

impl Piece {
    /// The piece of node `node` placed by its world matrix `world` (glTF axes), and the matrix that takes the world to
    /// the piece's own space. The own space keeps the node's turn and place and leaves its scale to the vertices.
    pub(super) fn new(node: usize, world: &Matrix) -> Result<(Self, Matrix), String> {
        let column = |c: usize| [world[c * 4], world[c * 4 + 1], world[c * 4 + 2]];
        let scaled_to_nothing = || format!("piece node {node} is scaled to nothing");
        let x = normalized(column(0)).ok_or_else(scaled_to_nothing)?;
        let y = column(1);
        let y = normalized([0, 1, 2].map(|i| y[i] - dot(x, y) * x[i])).ok_or_else(scaled_to_nothing)?;
        let z = cross(x, y);
        let mut place = IDENTITY;
        for (c, axis) in [x, y, z].into_iter().enumerate() {
            place[c * 4..c * 4 + 3].copy_from_slice(&axis);
        }
        place[12..15].copy_from_slice(&world[12..15]);
        let frame = inverse(&place).ok_or_else(scaled_to_nothing)?;
        let rest = game_matrix(&place);
        Ok((
            Self {
                node,
                rotation: quaternion(&rest),
                translation: [rest[12], rest[13], rest[14]],
                rest,
            },
            frame,
        ))
    }

    /// Writes the piece as the model file carries it.
    pub(super) fn write(&self, w: &mut Writer) {
        self.rotation.iter().for_each(|&c| w.f32(c));
        w.vec3(self.translation);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_and_scaled_node_keeps_its_turn_and_place_and_leaves_its_scale() {
        // A quarter turn about glTF's Y (the game's Z), scaled by 2, at (1, 2, 3).
        let world: Matrix = [
            0.0, 0.0, -2.0, 0.0, 0.0, 2.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 1.0,
        ];
        let (piece, frame) = Piece::new(0, &world).unwrap();
        assert_eq!(piece.translation, [1.0, -3.0, 2.0]);
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let q = piece.rotation;
        assert!((q[2].abs() - s).abs() < 1e-5 && (q[3].abs() - s).abs() < 1e-5, "{q:?}");
        // The frame undoes the turn and the place: what is left is the scale.
        let own = super::super::mul(&frame, &world);
        for (c, expected) in [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]].iter().enumerate() {
            for r in 0..3 {
                assert!((own[c * 4 + r] - expected[r]).abs() < 1e-5, "{own:?}");
            }
        }
    }

    #[test]
    fn a_node_scaled_to_nothing_is_refused() {
        let mut world = IDENTITY;
        world[0] = 0.0;
        assert!(Piece::new(3, &world).unwrap_err().contains("piece node 3"));
    }
}
