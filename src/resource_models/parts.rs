//! Moving parts of an object model (ADR 0083): the nodes the glb's first animation moves, each drawn apart and posed by
//! the animation's keys. The format of the parts and keys in a model file is in docs/protocol/resources.md §Model files.

use std::collections::BTreeMap;

use serde_json::Value;

use super::{Glb, MAX_EXTENT, Matrix, Writer, bad, floats, index, mul, to_game};

/// Up to this many moving nodes, keys of all of them together and seconds of animation.
pub(crate) const MAX_PARTS: usize = 16;
pub(crate) const MAX_KEYS: usize = 4096;
pub(crate) const MAX_SECONDS: f32 = 600.0;

/// What a key sets of its node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Channel {
    Translation = 0,
    Rotation = 1,
    Scale = 2,
}

/// A key of a moving node in game axes: `value` is a translation or a scale (the fourth number 0) or a unit quaternion
/// x, y, z, w.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Key {
    pub time: f32,
    pub channel: Channel,
    pub step: bool,
    pub value: [f32; 4],
}

/// The keys of every node the first animation moves, by node, sorted by channel and then by time.
pub(crate) struct Motion {
    pub nodes: BTreeMap<usize, Vec<Key>>,
    pub seconds: f32,
}

/// A moving part: where its parent places it, its own pose when no key sets a channel, and its keys, all in game axes.
pub(crate) struct Part {
    pub node: usize,
    /// The parent's world matrix at rest: the part moves inside it.
    pub parent: Matrix,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub keys: Vec<Key>,
    /// The part's world matrix at rest, which places its triangles where the glb draws them.
    pub rest: Matrix,
}

/// glTF (Y up) to game (Z up) for a matrix: the same turn as `to_game`, on both sides.
const TO_GAME: Matrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];
const FROM_GAME: Matrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

pub(crate) fn game_matrix(m: &Matrix) -> Matrix {
    mul(&TO_GAME, &mul(m, &FROM_GAME))
}

fn game_rotation(q: [f32; 4]) -> [f32; 4] {
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let [x, y, z] = to_game([q[0], q[1], q[2]]);
    [x / len, y / len, z / len, q[3] / len]
}

fn game_scale(s: [f32; 3]) -> [f32; 3] {
    [s[0], s[2], s[1]]
}

fn sane(v: &[f32]) -> bool {
    v.iter().all(|c| c.is_finite() && c.abs() <= MAX_EXTENT)
}

impl Part {
    /// A part for the moving node `node` whose parent's world matrix (glTF axes) is `parent`.
    pub(super) fn new(glb: &Glb, node: usize, parent: &Matrix, keys: Vec<Key>) -> Result<Self, String> {
        let n = glb.get("nodes", node, "node")?;
        if n.get("matrix").is_some() {
            return Err(format!(
                "node {node} moves but has a matrix: give it a translation, a rotation and a scale instead"
            ));
        }
        let t = floats(n.get("translation"), 3).unwrap_or(vec![0.0; 3]);
        let r = floats(n.get("rotation"), 4).unwrap_or(vec![0.0, 0.0, 0.0, 1.0]);
        let s = floats(n.get("scale"), 3).unwrap_or(vec![1.0; 3]);
        if !sane(&t) || !sane(&s) || !r.iter().all(|c| c.is_finite()) || r.iter().all(|c| *c == 0.0) {
            return Err(format!(
                "node {node} has a pose that is not a finite translation, rotation and scale"
            ));
        }
        let world = mul(parent, &super::node_matrix(n)?);
        Ok(Self {
            node,
            parent: game_matrix(parent),
            translation: to_game([t[0], t[1], t[2]]),
            rotation: game_rotation([r[0], r[1], r[2], r[3]]),
            scale: game_scale([s[0], s[1], s[2]]),
            keys,
            rest: game_matrix(&world),
        })
    }

    /// Writes the part as the model file carries it; `first` is the index of its first key.
    pub(super) fn write(&self, w: &mut Writer, first: u16) {
        for col in [0, 4, 8, 12] {
            (0..3).for_each(|row| w.f32(self.parent[col + row]));
        }
        w.vec3(self.translation);
        self.rotation.iter().for_each(|&c| w.f32(c));
        w.vec3(self.scale);
        w.u16(first);
        // At most MAX_KEYS in all.
        w.u16(self.keys.len() as u16);
    }
}

pub(super) fn write_key(w: &mut Writer, k: &Key) {
    w.f32(k.time);
    w.u8(k.channel as u8);
    w.u8(u8::from(k.step));
    w.u16(0);
    k.value.iter().for_each(|&c| w.f32(c));
}

impl Glb<'_> {
    /// The keys of the glb's first animation by node, checked; empty for a glb without animations.
    pub(crate) fn motion(&self) -> Result<Motion, String> {
        let mut motion = Motion {
            nodes: BTreeMap::new(),
            seconds: 0.0,
        };
        let Some(animation) = self.list("animations").first() else {
            return Ok(motion);
        };
        let samplers = animation
            .get("samplers")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let channels = animation
            .get("channels")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut total = 0;
        for c in channels {
            let target = c
                .get("target")
                .ok_or_else(|| bad("an animation channel has no target"))?;
            let node = index(target, "node").ok_or_else(|| bad("an animation channel moves no node"))?;
            self.get("nodes", node, "node")?;
            let channel = match target.get("path").and_then(Value::as_str) {
                Some("translation") => Channel::Translation,
                Some("rotation") => Channel::Rotation,
                Some("scale") => Channel::Scale,
                _ => {
                    return Err(bad(
                        "an animation changes morph target weights, which are not supported",
                    ));
                }
            };
            let sampler = index(c, "sampler")
                .and_then(|i| samplers.get(i))
                .ok_or_else(|| bad("an animation channel names a sampler the animation does not have"))?;
            let step = match sampler.get("interpolation").and_then(Value::as_str) {
                None | Some("LINEAR") => false,
                Some("STEP") => true,
                _ => {
                    return Err(bad(
                        "an animation samples by cubic spline: export it with linear or step keys",
                    ));
                }
            };
            let input = index(sampler, "input").ok_or_else(|| bad("an animation sampler has no times"))?;
            let output = index(sampler, "output").ok_or_else(|| bad("an animation sampler has no values"))?;
            let times = self.accessor(input, "SCALAR", 1, false)?;
            let (kind, width) = if channel == Channel::Rotation {
                ("VEC4", 4)
            } else {
                ("VEC3", 3)
            };
            let values = self.accessor(output, kind, width, false)?;
            if times.is_empty() || times.len() != values.len() {
                return Err(bad(
                    "an animation sampler has no keys or another number of times than of values",
                ));
            }
            total += times.len();
            if total > MAX_KEYS {
                return Err(format!("the animation has over {MAX_KEYS} keys"));
            }
            let keys = motion.nodes.entry(node).or_default();
            if keys.iter().any(|k| k.channel == channel) {
                return Err(format!("the animation sets the same channel of node {node} twice"));
            }
            let mut last = 0.0f32;
            for (time, value) in times.iter().zip(&values) {
                let time = time[0] as f32;
                if !time.is_finite() || time < last || time > MAX_SECONDS {
                    return Err(format!(
                        "an animation key time is not a growing number of seconds from 0 to {MAX_SECONDS}"
                    ));
                }
                last = time;
                let v: Vec<f32> = value.iter().map(|&c| c as f32).collect();
                let value = match channel {
                    Channel::Translation | Channel::Scale if !sane(&v) => {
                        return Err(bad("an animation key moves or scales past the model's extent"));
                    }
                    Channel::Rotation if !v.iter().all(|c| c.is_finite()) || v.iter().all(|c| *c == 0.0) => {
                        return Err(bad("an animation key is not a rotation"));
                    }
                    Channel::Translation => {
                        let [x, y, z] = to_game([v[0], v[1], v[2]]);
                        [x, y, z, 0.0]
                    }
                    Channel::Scale => {
                        let [x, y, z] = game_scale([v[0], v[1], v[2]]);
                        [x, y, z, 0.0]
                    }
                    Channel::Rotation => game_rotation([v[0], v[1], v[2], v[3]]),
                };
                keys.push(Key {
                    time,
                    channel,
                    step,
                    value,
                });
            }
            motion.seconds = motion.seconds.max(last);
        }
        if motion.nodes.len() > MAX_PARTS {
            return Err(format!("the animation moves over {MAX_PARTS} nodes"));
        }
        if !motion.nodes.is_empty() && motion.seconds <= 0.0 {
            return Err(bad("the animation lasts no time"));
        }
        for keys in motion.nodes.values_mut() {
            keys.sort_by(|a, b| a.channel.cmp(&b.channel).then(a.time.total_cmp(&b.time)));
        }
        Ok(motion)
    }
}
