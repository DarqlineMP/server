//! Converts a model of SA Classic mods (a DFF file with the TXD files of its textures and a COL file of its collision)
//! into a resource model: a glb, a COL3 file and its table in `resource.toml`, checked as the resource's start checks it.
//! Whatever the import cannot carry over is reported with the reason. See docs/migration/model-import.md.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::protocol::{MAX_PED_BASE, resource_name_str_ok};
use crate::resource_models::images::encode_png;
use crate::resource_models::ped::BONES;
use crate::resource_models::vehicle::{
    Frames, GAME_TEXTURE_PROPERTY, GAME_TEXTURES, MAX_EXTENT, frames, material_role,
};
use crate::vehicle_models::{VehicleKind, base_parts, is_vehicle_model, vehicle_kind};

mod col;
mod dff;
mod gltf;
mod rw;
mod txd;

#[cfg(test)]
mod tests;

type Matrix = [f32; 16];
const IDENTITY: Matrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];
/// The game's axes (Z up) turned into glTF's (Y up), and back.
const TO_GL: Matrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];
const FROM_GL: Matrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// Source files are read whole; none of the game's formats comes near this.
const MAX_SOURCE_FILE: u64 = 64 * 1024 * 1024;
/// The largest side of an image a resource model takes.
const MAX_IMAGE_SIDE: u32 = 2048;

/// Parts of a DFF file that the import does not carry over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unsupported {
    MoreClumps,
    UvAnimation,
    Prelight,
    MoreUvSets,
    MorphTargets,
    Effects2d,
    Breakable,
    Reflections,
    BrokenUvs,
}

impl Unsupported {
    fn reason(self) -> &'static str {
        match self {
            Unsupported::MoreClumps => "the file has more than one clump; the first is imported",
            Unsupported::UvAnimation => "animated texture coordinates",
            Unsupported::Prelight => {
                "vertex colors: the light SA Classic bakes into a model, which SA DE works out itself"
            }
            Unsupported::MoreUvSets => "texture coordinate sets after the first",
            Unsupported::MorphTargets => "morph targets after the first",
            Unsupported::Effects2d => "2D effects: lights, particles and other effects placed on the model",
            Unsupported::Breakable => "the breakable glass data of the model",
            Unsupported::Reflections => "reflection, specular and environment map effects of materials",
            Unsupported::BrokenUvs => "texture coordinates that are not numbers: they are set to 0",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    /// Left out of the model.
    Skipped,
    /// In the model, but not as the source has it.
    Changed,
}

/// A reason with every item of the source it applies to; an empty list for a reason that applies to the whole file.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub kind: NoteKind,
    pub reason: String,
    pub items: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Report {
    /// What the model is and how much of it there is.
    pub summary: String,
    /// The files written, relative to the resources folder.
    pub files: Vec<String>,
    /// The table added to `resource.toml`.
    pub manifest: String,
    /// What was read from which file.
    pub sources: Vec<String>,
    pub notes: Vec<Note>,
}

impl Report {
    fn note(&mut self, kind: NoteKind, reason: impl Into<String>, item: Option<&str>) {
        let reason = reason.into();
        let at = match self.notes.iter().position(|n| n.kind == kind && n.reason == reason) {
            Some(at) => at,
            None => {
                self.notes.push(Note {
                    kind,
                    reason,
                    items: Vec::new(),
                });
                self.notes.len() - 1
            }
        };
        if let Some(item) = item
            && !self.notes[at].items.iter().any(|i| i == item)
        {
            self.notes[at].items.push(item.to_owned());
        }
    }
}

#[derive(Debug)]
pub struct ImportError {
    pub message: String,
    /// What the import made of the source before it failed.
    pub report: Option<Box<Report>>,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<String> for ImportError {
    fn from(message: String) -> Self {
        Self { message, report: None }
    }
}

/// The source files beside the DFF and what the model is to play as.
#[derive(Debug, Default, Clone)]
pub struct Options {
    /// The TXD files of the textures; none reads the TXD of the DFF's name beside it, if there is one.
    pub txd: Vec<PathBuf>,
    /// The COL file of the collision; none reads the COL of the DFF's name beside it, if there is one.
    pub col: Option<PathBuf>,
    pub base: Option<u16>,
    pub replaces: Option<u16>,
    /// Textures a vehicle draws its light bar with, besides those `is_light_bar_texture` finds by name.
    pub sirens: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Object,
    Vehicle(VehicleKind),
    Ped,
}

impl Kind {
    fn noun(self) -> &'static str {
        match self {
            Kind::Object => "object",
            Kind::Vehicle(_) => "vehicle",
            Kind::Ped => "ped",
        }
    }
}

// ---- Matrices (column-major, as glTF's) ----

fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|i| {
        let (c, r) = (i / 4, i % 4);
        (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum()
    })
}

fn transform(m: &Matrix, p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
}

fn rotate(m: &Matrix, v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|r| m[r] * v[0] + m[4 + r] * v[1] + m[8 + r] * v[2])
}

fn determinant3(m: &Matrix) -> f32 {
    m[0] * (m[5] * m[10] - m[9] * m[6]) - m[4] * (m[1] * m[10] - m[9] * m[2]) + m[8] * (m[1] * m[6] - m[5] * m[2])
}

/// The inverse of an affine matrix; the identity for one that flattens space.
fn inverse(m: &Matrix) -> Matrix {
    let det = determinant3(m);
    if det.abs() < 1e-12 || !det.is_finite() {
        return IDENTITY;
    }
    let a = |r: usize, c: usize| m[c * 4 + r];
    let mut out = IDENTITY;
    for r in 0..3 {
        for c in 0..3 {
            let (r1, r2) = ((c + 1) % 3, (c + 2) % 3);
            let (c1, c2) = ((r + 1) % 3, (r + 2) % 3);
            out[c * 4 + r] = (a(r1, c1) * a(r2, c2) - a(r1, c2) * a(r2, c1)) / det;
        }
    }
    let t = rotate(&out, [m[12], m[13], m[14]]);
    out[12] = -t[0];
    out[13] = -t[1];
    out[14] = -t[2];
    out
}

/// A transform of game axes as one of glTF's.
fn gl_matrix(m: &Matrix) -> Matrix {
    mul(&TO_GL, &mul(m, &FROM_GL))
}

fn gl_point(p: [f32; 3]) -> [f32; 3] {
    [p[0], p[2], -p[1]]
}

/// Each frame's place in the model, game axes.
fn world_matrices(frames: &[dff::Frame]) -> Vec<Matrix> {
    let mut out: Vec<Matrix> = Vec::with_capacity(frames.len());
    for f in frames {
        let world = match f.parent {
            Some(p) => mul(&out[p], &f.matrix),
            None => f.matrix,
        };
        out.push(world);
    }
    out
}

/// Each frame's turn in the order the game searches a model's frames for a name: depth first, a frame's children from
/// the last in the file, since the stream reader adds each child in front of those it already has.
fn search_order(frames: &[dff::Frame]) -> Vec<usize> {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); frames.len()];
    let mut stack = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        match f.parent {
            Some(p) => children[p].push(i),
            None => stack.push(i),
        }
    }
    let mut turn = vec![0; frames.len()];
    let mut next = 0;
    while let Some(i) = stack.pop() {
        turn[i] = next;
        next += 1;
        stack.extend(&children[i]);
    }
    turn
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

// ---- Looks: textures and materials ----

/// How texels draw by their alpha, in rising order of what they need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Alpha {
    Opaque,
    /// Every texel near fully clear or fully solid: a cutout, drawn with an alpha test.
    Cutout,
    Blend,
}

impl Alpha {
    fn of_texel(alpha: u8) -> Self {
        match alpha {
            0..16 => Alpha::Cutout,
            16..=240 => Alpha::Blend,
            _ => Alpha::Opaque,
        }
    }
}

/// The textures of the TXD files and the materials of the glb made of them.
struct Looks {
    textures: HashMap<String, txd::Texture>,
    /// The glb texture of each texture name used.
    images: HashMap<String, Option<usize>>,
    /// How all the texels of each texture name used draw.
    texture_alphas: HashMap<String, Alpha>,
    /// The glb material of each source material, with the name it took.
    materials: Vec<(MaterialKey, usize)>,
    /// The glb material of each vehicle look.
    vehicle_materials: Vec<(VehicleLook, usize)>,
    /// The glb materials of the left and right halves of each light bar look, by the left one's.
    light_bars: Vec<(usize, usize)>,
    /// Textures `Options::sirens` names, in lower case.
    sirens: Vec<String>,
    names: Vec<String>,
}

/// What a vehicle material draws: its role (by its word, the body without one), its glb texture, the game texture it
/// draws instead (its number in `GAME_TEXTURES`), the color of a body or decal material and a decal's opacity.
type VehicleLook = (Option<&'static str>, Option<usize>, Option<usize>, [u8; 3], u8);

#[derive(Debug, Clone, PartialEq)]
struct MaterialKey {
    material: dff::Material,
    modulate: bool,
    alpha: Option<Alpha>,
}

impl Looks {
    fn image(&mut self, b: &mut gltf::Builder, name: &str, report: &mut Report) -> Option<usize> {
        let key = name.to_ascii_lowercase();
        if let Some(found) = self.images.get(&key) {
            return *found;
        }
        let found = match self.textures.get(&key) {
            None => {
                report.note(
                    NoteKind::Skipped,
                    "textures that are in none of the TXD files read: the material is drawn without one",
                    Some(name),
                );
                None
            }
            Some(t) if t.width > MAX_IMAGE_SIDE || t.height > MAX_IMAGE_SIDE => {
                report.note(
                    NoteKind::Skipped,
                    format!("textures over {MAX_IMAGE_SIDE} pixels on a side: the material is drawn without one"),
                    Some(name),
                );
                None
            }
            Some(t) => Some(b.texture(&t.name, &encode_png(t.width, t.height, &t.rgba))),
        };
        self.images.insert(key, found);
        found
    }

    /// How triangle `t` of `g` draws its material's texture by alpha. Only the texels it covers count: a texture often
    /// keeps its translucent texels to a part, such as the glass of a lamp in the atlas of a body, and RenderWare
    /// blends texel by texel.
    fn triangle_alpha(&mut self, g: &dff::Geometry, t: usize) -> Alpha {
        let (corners, material) = &g.triangles[t];
        let Some(name) = g.materials[*material].texture.as_deref() else {
            return Alpha::Opaque;
        };
        let key = name.to_ascii_lowercase();
        // A texture the glb leaves out draws no alpha.
        let Some(texture) = self
            .textures
            .get(&key)
            .filter(|t| t.width <= MAX_IMAGE_SIDE && t.height <= MAX_IMAGE_SIDE)
        else {
            return Alpha::Opaque;
        };
        let whole = *self.texture_alphas.entry(key).or_insert_with(|| {
            texture
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| Alpha::of_texel(p[3]))
                .max()
                .unwrap_or(Alpha::Opaque)
        });
        if whole == Alpha::Opaque {
            return whole;
        }
        let Some(uvs) = &g.uvs else {
            return whole;
        };
        covered_alpha(texture, corners.map(|v| uvs[v as usize])).unwrap_or(whole)
    }

    fn unique_name(&mut self, wanted: &str) -> String {
        let mut name = wanted.to_owned();
        let mut n = 1;
        while self.names.contains(&name) {
            n += 1;
            name = format!("{wanted}_{n}");
        }
        self.names.push(name.clone());
        name
    }

    /// The glb material of an object or ped material whose triangles draw its texture as `alpha`; `None` draws it
    /// without alpha.
    fn material(
        &mut self,
        b: &mut gltf::Builder,
        m: &dff::Material,
        modulate: bool,
        alpha: Option<Alpha>,
        report: &mut Report,
    ) -> usize {
        let key = MaterialKey {
            material: m.clone(),
            modulate,
            alpha,
        };
        if let Some((_, i)) = self.materials.iter().find(|(k, _)| *k == key) {
            return *i;
        }
        let image = m.texture.as_deref().and_then(|t| self.image(b, t, report));
        let color = if modulate { m.color } else { [255; 4] };
        let mut pbr = json!({
            "baseColorFactor": [
                srgb_to_linear(color[0]),
                srgb_to_linear(color[1]),
                srgb_to_linear(color[2]),
                f32::from(color[3]) / 255.0,
            ],
            "metallicFactor": 0.0,
            "roughnessFactor": 1.0,
        });
        if let Some(texture) = image {
            pbr["baseColorTexture"] = json!({ "index": texture });
        }
        let name = self.unique_name(m.texture.as_deref().unwrap_or("material"));
        let mut material = json!({ "name": name, "pbrMetallicRoughness": pbr });
        if let Some(alpha) = alpha {
            if alpha == Alpha::Blend || color[3] < 255 {
                material["alphaMode"] = json!("BLEND");
            } else if alpha == Alpha::Cutout {
                material["alphaMode"] = json!("MASK");
                material["alphaCutoff"] = json!(0.5);
            }
        }
        let i = b.material(material);
        self.materials.push((key, i));
        i
    }
}

/// How the texels of `texture` that lie whole in the triangle of texture coordinates `uvs` draw by alpha, repeating the
/// texture as RenderWare wraps it. A texel the triangle's edge crosses draws mostly beside it, as does the edge of a
/// texture that mods often leave with alpha: it counts only for a triangle with no whole texel, by its center, and the
/// texel under the triangle's center for one that covers no center either. `None` for a triangle with a coordinate that
/// is not finite or one too large to walk.
fn covered_alpha(texture: &txd::Texture, uvs: [[f32; 2]; 3]) -> Option<Alpha> {
    let (w, h) = (i64::from(texture.width), i64::from(texture.height));
    let p = uvs.map(|[u, v]| [u * w as f32, v * h as f32]);
    if p.iter().flatten().any(|c| !c.is_finite()) {
        return None;
    }
    let low = |axis: usize| p.iter().map(|q| q[axis]).fold(f32::INFINITY, f32::min).floor() as i64;
    let high = |axis: usize| p.iter().map(|q| q[axis]).fold(f32::NEG_INFINITY, f32::max).ceil() as i64;
    let (x0, x1, y0, y1) = (low(0), high(0), low(1), high(1));
    // Coordinates far out saturate the casts; a span of no texels still walks its rows or columns.
    let span = |a: i64, b: i64| b.checked_sub(a).map(|s| s.max(1));
    if span(x0, x1)?.checked_mul(span(y0, y1)?)? > 4 * w * h {
        return None;
    }
    let texel = |x: i64, y: i64| {
        let at = (y.rem_euclid(h) * w + x.rem_euclid(w)) as usize;
        Alpha::of_texel(texture.rgba[at * 4 + 3])
    };
    let edge = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let inside = |c: [f32; 2]| {
        let e = [edge(p[0], p[1], c), edge(p[1], p[2], c), edge(p[2], p[0], c)];
        e.iter().all(|&e| e >= 0.0) || e.iter().all(|&e| e <= 0.0)
    };
    let (mut whole, mut centered) = (None, None);
    for y in y0..y1 {
        for x in x0..x1 {
            let (fx, fy) = (x as f32, y as f32);
            if !inside([fx + 0.5, fy + 0.5]) {
                continue;
            }
            let alpha = texel(x, y);
            if [[fx, fy], [fx + 1.0, fy], [fx, fy + 1.0], [fx + 1.0, fy + 1.0]]
                .into_iter()
                .all(inside)
            {
                if alpha == Alpha::Blend {
                    return Some(alpha);
                }
                whole = whole.max(Some(alpha));
            } else {
                centered = centered.max(Some(alpha));
            }
        }
    }
    whole.or(centered).or_else(|| {
        let center = |axis: usize| ((p[0][axis] + p[1][axis] + p[2][axis]) / 3.0).floor() as i64;
        Some(texel(center(0), center(1)))
    })
}

/// Vertex attributes of a skin, already given as glb joints.
type SkinOf<'a> = &'a dyn Fn(usize) -> ([u8; 4], [f32; 4]);

/// The triangles of `g` as glb primitives, one a glb material, in the space `m` takes the geometry to. `material_of`
/// gives the glb material of each triangle by its index, none to leave it out.
fn primitives(
    g: &dff::Geometry,
    m: &Matrix,
    material_of: impl FnMut(usize) -> Option<usize>,
    skin: Option<SkinOf>,
) -> Vec<gltf::Primitive> {
    let mirrored = determinant3(m) < 0.0;
    let normal_matrix = {
        let inv = inverse(m);
        std::array::from_fn::<f32, 16, _>(|i| inv[(i % 4) * 4 + i / 4])
    };
    let of: Vec<Option<usize>> = (0..g.triangles.len()).map(material_of).collect();
    let mut order: Vec<usize> = Vec::new();
    for material in of.iter().flatten() {
        if !order.contains(material) {
            order.push(*material);
        }
    }
    let mut out = Vec::with_capacity(order.len());
    for glb_material in order {
        let mut p = gltf::Primitive {
            normals: g.normals.as_ref().map(|_| Vec::new()),
            uvs: g.uvs.as_ref().map(|_| Vec::new()),
            joints: skin.map(|_| Vec::new()),
            weights: skin.map(|_| Vec::new()),
            material: glb_material,
            ..gltf::Primitive::default()
        };
        let mut at: HashMap<u32, u32> = HashMap::new();
        for ((t, _), _) in g.triangles.iter().zip(&of).filter(|(_, m)| **m == Some(glb_material)) {
            let t = if mirrored { [t[0], t[2], t[1]] } else { *t };
            for v in t {
                let index = *at.entry(v).or_insert_with(|| {
                    let i = v as usize;
                    p.positions.push(gl_point(transform(m, g.positions[i])));
                    if let (Some(out), Some(n)) = (&mut p.normals, &g.normals) {
                        let n = rotate(&normal_matrix, n[i]);
                        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                        let n = if len > 1e-12 {
                            n.map(|c| c / len)
                        } else {
                            [0.0, 0.0, 1.0]
                        };
                        out.push(gl_point(n));
                    }
                    if let (Some(out), Some(uv)) = (&mut p.uvs, &g.uvs) {
                        out.push(uv[i]);
                    }
                    if let (Some(skin), Some(joints), Some(weights)) = (skin, &mut p.joints, &mut p.weights) {
                        let (j, w) = skin(i);
                        joints.push(j);
                        weights.push(w);
                    }
                    (p.positions.len() - 1) as u32
                });
                p.indices.push(index);
            }
        }
        out.push(p);
    }
    out
}

fn triangles(primitives: &[gltf::Primitive]) -> usize {
    primitives.iter().map(|p| p.indices.len() / 3).sum()
}

// ---- Objects ----

/// An object model as the game loads one from its file: the last atomic is the model, drawn in its own space without
/// its frame's place, and the last atomic of a frame named `..._dam` is its damaged look.
fn convert_object(
    clump: &dff::Clump,
    looks: &mut Looks,
    b: &mut gltf::Builder,
    replaces: bool,
    report: &mut Report,
) -> Result<usize, String> {
    let name_of = |a: &dff::Atomic| clump.frames[a.frame].name.clone();
    let (damaged, intact): (Vec<&dff::Atomic>, Vec<&dff::Atomic>) = clump
        .atomics
        .iter()
        .partition(|a| name_of(a).to_ascii_lowercase().ends_with("_dam"));
    let Some(main) = intact.last() else {
        return Err("the DFF has no atomic to draw".to_owned());
    };
    for extra in intact[..intact.len() - 1].iter().chain(damaged.iter().rev().skip(1)) {
        report.note(
            NoteKind::Skipped,
            "atomics the game does not draw: an object model draws its last atomic, and its last '_dam' one when \
             damaged",
            Some(&name_of(extra)),
        );
    }
    let mut count = 0;
    let mut add = |b: &mut gltf::Builder, looks: &mut Looks, report: &mut Report, a: &dff::Atomic, name: &str| {
        let g = &clump.geometries[a.geometry];
        let prims = primitives(
            g,
            &IDENTITY,
            |t| {
                let alpha = looks.triangle_alpha(g, t);
                Some(looks.material(b, &g.materials[g.triangles[t].1], g.modulate, Some(alpha), report))
            },
            None,
        );
        count += triangles(&prims);
        let mesh = b.mesh(name, &prims);
        let node = b.node(name, &IDENTITY, None);
        b.set_mesh(node, mesh, None);
    };
    add(b, looks, report, main, "model");
    if let Some(d) = damaged.last() {
        if replaces {
            report.note(
                NoteKind::Skipped,
                "the damaged look: a model that replaces a game model has none",
                Some(&name_of(d)),
            );
        } else {
            add(b, looks, report, d, "broken");
            report.sources.push(format!(
                "The atomic '{}' is the broken look (the mesh named broken).",
                name_of(d)
            ));
        }
    }
    Ok(count)
}

// ---- Vehicles ----

/// Whether `name` is a frame of `f` under the frame `parent`, and then whether it is a point without geometry.
fn vehicle_frame(f: &Frames, name: &str, parent: Option<&str>) -> Option<bool> {
    if f.parts.contains(&name) || f.damageable.contains(&name) {
        return Some(false);
    }
    if f.points.contains(&name) || f.tuning.contains(&name) {
        return Some(true);
    }
    let stem = name.strip_suffix("_ok").or_else(|| name.strip_suffix("_dam"))?;
    (f.damageable.contains(&stem) && parent == Some(stem)).then_some(false)
}

/// A frame of the vehicle model: its place in the model (game axes) and the geometries drawn with it, each with what
/// takes it into the frame's space.
struct VehicleNode {
    name: String,
    parent: Option<usize>,
    world: Matrix,
    /// The place of the file's frame that the node stands for.
    frame: Matrix,
    point: bool,
    removed: bool,
    pieces: Vec<(usize, Matrix)>,
}

/// The game's colors of vehicle materials and the word of the glb material that takes each one's role.
const VEHICLE_COLORS: &[([u8; 3], &str)] = &[
    ([60, 255, 0], "color1"),
    ([255, 0, 175], "color2"),
    ([255, 175, 0], "light_fl"),
    ([0, 255, 200], "light_fr"),
    ([185, 255, 0], "light_rl"),
    ([255, 60, 0], "light_rr"),
];
/// The third and fourth paint colors, which a resource vehicle does not have.
const MORE_PAINT: [[u8; 3]; 2] = [[0, 255, 255], [255, 0, 255]];

impl Looks {
    /// The game texture (its number in `GAME_TEXTURES`) a vehicle material draws: a shared vehicle texture of the game
    /// that none of the TXD files read holds.
    fn game_texture(&self, name: &str, report: &mut Report) -> Option<usize> {
        let lower = name.to_ascii_lowercase();
        let i = GAME_TEXTURES.iter().position(|t| *t == lower)?;
        if self.textures.contains_key(&lower) {
            return None;
        }
        report.note(
            NoteKind::Changed,
            "shared vehicle textures of the game: the model draws SA DE's own",
            Some(name),
        );
        Some(i)
    }

    /// The glb material of a vehicle material whose triangles draw its texture as `texels`: its role by the game's color
    /// codes, the image or game texture where the role draws one, and a body material's color.
    fn vehicle_material(
        &mut self,
        b: &mut gltf::Builder,
        m: &dff::Material,
        modulate: bool,
        texels: Alpha,
        report: &mut Report,
    ) -> usize {
        let rgb = [m.color[0], m.color[1], m.color[2]];
        let texture = m.texture.as_deref();
        // The plate's back takes the city's design whatever its color, and cracked glass SA DE's own whatever its alpha.
        // SA DE draws a translucent material as its glass where the material is a window and as a decal over the body
        // anywhere else.
        let window = texture.is_none_or(|t| t.eq_ignore_ascii_case(WINDOW_TEXTURE));
        // A light bar draws solid in its texture's own colors whatever its material's color and alpha, which light bar
        // mods use as codes.
        let light_bar = texture.is_some_and(|t| self.is_light_bar(t));
        let role = texture
            .is_some_and(|t| t.eq_ignore_ascii_case(PLATE_BACK))
            .then_some("plateback")
            .or(texture
                .is_some_and(|t| t.eq_ignore_ascii_case(SHATTER_TEXTURE))
                .then_some("shatter"))
            .or(light_bar.then_some("siren_l"))
            .or(VEHICLE_COLORS.iter().find(|(c, _)| *c == rgb).map(|(_, role)| *role))
            .or((m.color[3] < 255).then_some(if window { "glass" } else { "decal" }));
        if role != Some("plateback") && MORE_PAINT.contains(&rgb) {
            report.note(
                NoteKind::Changed,
                "the third and fourth paint colors draw as the body: a resource vehicle takes two colors",
                texture.or(Some("material")),
            );
        }
        // The body, a decal and the paint draw their texture, the game's own where the TXD files lack a shared one; the
        // color of the body and of a decal multiplies it, while the paint takes the vehicle's color in place of the
        // material's.
        let (image, game) = match (role, texture) {
            (None | Some("color1" | "color2" | "decal" | "siren_l"), Some(t)) => match self.game_texture(t, report) {
                Some(game) => (None, Some(game)),
                None => (self.image(b, t, report), None),
            },
            _ => (None, None),
        };
        // RenderWare blends the texels of a texture with alpha, and SA DE draws its decal textures as decals: such a body
        // or paint material, on the triangles that show its alpha, is a decal, which draws in its own colors.
        let decal_texture = (image.is_some() || game.is_some())
            && texture.is_some_and(|t| DECAL_TEXTURES.iter().any(|d| t.eq_ignore_ascii_case(d)))
            || texels != Alpha::Opaque;
        let role = match role {
            None | Some("color1" | "color2") if decal_texture => Some("decal"),
            role => role,
        };
        // The codes of the paint colors and the lamps are no colors to draw.
        let code = MORE_PAINT.contains(&rgb) || VEHICLE_COLORS.iter().any(|(c, _)| *c == rgb);
        let color = if matches!(role, None | Some("decal")) && modulate && !code {
            rgb
        } else {
            [255; 3]
        };
        let alpha = if role == Some("decal") { m.color[3] } else { 255 };
        // Materials alike in all of these are one, which keeps a model within the server's limit.
        let key = (role, image, game, color, alpha);
        if let Some((_, i)) = self.vehicle_materials.iter().find(|(k, _)| *k == key) {
            return *i;
        }
        if role == Some("siren_l") {
            report.note(
                NoteKind::Changed,
                "light bars: drawn solid in their texture's colors, as a left and a right half that light up in turn with \
                 the siren",
                texture,
            );
        }
        let plain = role.unwrap_or("body");
        let wanted = match (role, texture) {
            (Some(role), Some(t)) => format!("{role}_{t}"),
            (None, Some(t)) => t.to_owned(),
            (_, None) => plain.to_owned(),
        };
        // The server takes the role by a word anywhere in the name: a texture name that reads as another role is left
        // out of it.
        let wanted = if material_role(&wanted) == material_role(plain) {
            wanted
        } else {
            plain.to_owned()
        };
        let name = self.unique_name(&wanted);
        // SA DE draws a classic material's color as the factor byte / 255 on its texture.
        let factor = color.map(|c| f32::from(c) / 255.0);
        let mut pbr = json!({
            "baseColorFactor": [factor[0], factor[1], factor[2], f32::from(alpha) / 255.0],
            "metallicFactor": 0.0,
            "roughnessFactor": 1.0,
        });
        if let Some(texture) = image {
            pbr["baseColorTexture"] = json!({ "index": texture });
        }
        let mut material = json!({ "name": name, "pbrMetallicRoughness": pbr });
        if alpha < 255 || role == Some("decal") {
            material["alphaMode"] = json!("BLEND");
        }
        if let Some(game) = game {
            material["extras"] = json!({ GAME_TEXTURE_PROPERTY: GAME_TEXTURES[game] });
        }
        let i = b.material(material.clone());
        self.vehicle_materials.push((key, i));
        if role == Some("siren_l") {
            let right = wanted.replacen("siren_l", "siren_r", 1);
            let right = if material_role(&right) == material_role("siren_r") {
                right
            } else {
                "siren_r".to_owned()
            };
            material["name"] = json!(self.unique_name(&right));
            let twin = b.material(material);
            self.light_bars.push((i, twin));
        }
        i
    }

    /// Whether a vehicle material in texture `name` draws a light bar: by its name or as `Options::sirens` names it.
    fn is_light_bar(&self, name: &str) -> bool {
        is_light_bar_texture(name) || self.sirens.contains(&name.to_ascii_lowercase())
    }

    /// Splits each primitive in the left half's material of a light bar (`light_bars`) by the side of the vehicle its
    /// triangles lie on: the right half (+X in game axes) takes the right half's material. `world` places the
    /// primitives' node on the model.
    fn split_light_bars(&self, prims: Vec<gltf::Primitive>, world: &Matrix) -> Vec<gltf::Primitive> {
        let mut out = Vec::with_capacity(prims.len());
        for p in prims {
            let Some(&(_, right)) = self.light_bars.iter().find(|(left, _)| *left == p.material) else {
                out.push(p);
                continue;
            };
            let side_x = |v: u32| transform(world, game_point(p.positions[v as usize]))[0];
            let mut halves = [p.clone(), p.clone()];
            halves[1].material = right;
            for half in &mut halves {
                half.indices.clear();
            }
            for t in p.indices.as_chunks::<3>().0 {
                let x: f32 = t.iter().map(|&v| side_x(v)).sum();
                halves[usize::from(x > 0.0)].indices.extend_from_slice(t);
            }
            out.extend(halves.into_iter().filter(|h| !h.indices.is_empty()).map(compact));
        }
        out
    }
}

/// How high above the top of each half of its light bar SA DE's own vehicles have their siren points, in meters.
const SIREN_POINT_RISE: f32 = 0.1;

/// The siren points of a vehicle whose `nodes` draw a light bar (`Looks::is_light_bar`): above the middle of each half,
/// the left one (`siren_l`, -X) and the right one, where the half has triangles. The game lights its rotating lamps on
/// them. Returns the name and the place in game axes of each.
fn siren_points(clump: &dff::Clump, nodes: &[VehicleNode], looks: &Looks) -> Vec<(&'static str, [f32; 3])> {
    let mut bounds: [Option<([f32; 3], [f32; 3])>; 2] = [None, None];
    for n in nodes.iter().filter(|n| !n.removed) {
        for (geometry, rel) in &n.pieces {
            let g = &clump.geometries[*geometry];
            let to_game = mul(&n.world, rel);
            for (t, material) in &g.triangles {
                if !g.materials[*material]
                    .texture
                    .as_deref()
                    .is_some_and(|t| looks.is_light_bar(t))
                {
                    continue;
                }
                let corners = t.map(|v| transform(&to_game, g.positions[v as usize]));
                let side = usize::from(corners.iter().map(|c| c[0]).sum::<f32>() > 0.0);
                for c in corners {
                    let (lo, hi) = bounds[side].get_or_insert((c, c));
                    *lo = [0, 1, 2].map(|k| lo[k].min(c[k]));
                    *hi = [0, 1, 2].map(|k| hi[k].max(c[k]));
                }
            }
        }
    }
    ["siren_l", "siren_r"]
        .into_iter()
        .zip(bounds)
        .filter_map(|(name, b)| {
            b.map(|(lo, hi)| {
                (
                    name,
                    [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, hi[2] + SIREN_POINT_RISE],
                )
            })
        })
        .collect()
}

/// The point `p` of glTF axes in game axes (`gl_point` undone).
fn game_point(p: [f32; 3]) -> [f32; 3] {
    [p[0], -p[2], p[1]]
}

/// A primitive with only the vertices its triangles use.
fn compact(p: gltf::Primitive) -> gltf::Primitive {
    let mut at: HashMap<u32, u32> = HashMap::new();
    let mut out = gltf::Primitive {
        normals: p.normals.as_ref().map(|_| Vec::new()),
        uvs: p.uvs.as_ref().map(|_| Vec::new()),
        joints: p.joints.as_ref().map(|_| Vec::new()),
        weights: p.weights.as_ref().map(|_| Vec::new()),
        material: p.material,
        ..gltf::Primitive::default()
    };
    for &v in &p.indices {
        let index = *at.entry(v).or_insert_with(|| {
            let i = v as usize;
            out.positions.push(p.positions[i]);
            if let (Some(o), Some(n)) = (&mut out.normals, &p.normals) {
                o.push(n[i]);
            }
            if let (Some(o), Some(uv)) = (&mut out.uvs, &p.uvs) {
                o.push(uv[i]);
            }
            if let (Some(o), Some(j)) = (&mut out.joints, &p.joints) {
                o.push(j[i]);
            }
            if let (Some(o), Some(w)) = (&mut out.weights, &p.weights) {
                o.push(w[i]);
            }
            (out.positions.len() - 1) as u32
        });
        out.indices.push(index);
    }
    out
}

/// The frames of a rotor or propeller: its blades and its blur when it spins.
const ROTORS: [(&str, &str); 4] = [
    ("static_rotor", "moving_rotor"),
    ("static_rotor2", "moving_rotor2"),
    ("static_prop", "moving_prop"),
    ("static_prop2", "moving_prop2"),
];

/// Whether the frame `name` is one of a rotor or propeller.
fn is_rotor(name: &str) -> bool {
    ROTORS.iter().any(|(still, moving)| name == *still || name == *moving)
}

/// The shared texture of the game's vehicle windows: a translucent material in it, or in none, is glass.
const WINDOW_TEXTURE: &str = "vehiclegeneric256";
/// The shared texture of the game's cracked vehicle windows, which SA DE draws as its own cracked glass.
const SHATTER_TEXTURE: &str = "vehicleshatter128";
/// The shared textures SA DE draws only as decals over the body: stickers and scratches.
const DECAL_TEXTURES: [&str; 2] = ["vehiclepoldecals128", "vehiclescratch64"];

/// Whether a texture by its name draws a light bar: SA Classic marks none, and mods name theirs `sirens`, `elm_64` and
/// alike. A word of the name, read as its runs of letters, is `elm` or begins with `siren`.
fn is_light_bar_texture(name: &str) -> bool {
    name.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|word| word == "elm" || word.starts_with("siren"))
}

/// The texture of a vehicle's number plate, whose quads the game draws its plate text on, and of the plate's back.
const PLATE: &str = "carplate";
const PLATE_BACK: &str = "carpback";
/// The size of the plate's text the game draws at scale 1, width and height in meters: 8 characters.
const PLATE_TEXT: [f32; 2] = [0.2625, 0.0558];
/// On a plate's back the game's own vehicles draw the text over this share of its width and height, this share of its
/// height below its middle and this many meters in front of it.
const BACK_TEXT: [f32; 2] = [0.88, 0.35];
const BACK_TEXT_DROP: f32 = 0.1;
const BACK_TEXT_OUT: f32 = 0.01;
/// The scale of the plate's text the server takes.
const PLATE_SCALE: [f32; 2] = [0.1, 10.0];

/// The plate points a vehicle part `node` drawn by the `pieces` of `clump` offers: for each side its `carplate` quads
/// face, one in the middle of them, turned with them and sized to them; for each side its `carpback` quads face, one on
/// them, as the game's own vehicles have their text on the plate's back. Returns the name, the place in game axes, the
/// scale and whether it stands on a plate's back, of each.
fn plate_points(
    clump: &dff::Clump,
    node: &VehicleNode,
    pieces: &[(usize, Matrix)],
) -> Vec<(String, Matrix, f32, bool)> {
    let damaged = node.name.ends_with("_dam");
    // Per kind (plate, back) and side (rear, front): the corners of the quads in game axes and the sum of their normals.
    let mut sides: [[Quads; 2]; 2] = Default::default();
    for (geometry, rel) in pieces {
        let g = &clump.geometries[*geometry];
        let to_game = mul(&node.world, rel);
        for (t, material) in &g.triangles {
            let texture = g.materials[*material].texture.as_deref().unwrap_or_default();
            let Some(kind) = [PLATE, PLATE_BACK].iter().position(|n| texture.eq_ignore_ascii_case(n)) else {
                continue;
            };
            // A fully clear plate's back draws nothing, so it holds no text; a rotor's draws solid.
            if kind == 1 && g.modulate && g.materials[*material].color[3] == 0 && !is_rotor(&node.name) {
                continue;
            }
            let [a, b, c] = t.map(|v| transform(&to_game, g.positions[v as usize]));
            let mut n = cross(sub(b, a), sub(c, a));
            if determinant3(&to_game) < 0.0 {
                n = n.map(|v| -v);
            }
            let side = &mut sides[kind][usize::from(n[1] > 0.0)];
            side.0.extend([a, b, c]);
            side.1 = [0, 1, 2].map(|k| side.1[k] + n[k]);
        }
    }
    let mut out = Vec::new();
    for (kind, front) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let back = kind == 1;
        let (corners, normal) = &sides[kind][front];
        let len = dot(*normal, *normal).sqrt();
        if corners.is_empty() || len < 1e-9 {
            continue;
        }
        let n = normal.map(|v| v / len);
        // Up the plate: the game's up laid on its face, or forward for a plate that faces up.
        let mut up = [0, 1, 2].map(|k| [0.0, 0.0, 1.0][k] - n[2] * n[k]);
        if dot(up, up) < 1e-6 {
            up = [0.0, 1.0, 0.0];
        }
        let u = up.map(|v| v / dot(up, up).sqrt());
        let r = cross(u, n);
        let span = |axis: [f32; 3]| {
            let d = corners.iter().map(|p| dot(*p, axis));
            (d.clone().fold(f32::MAX, f32::min), d.fold(f32::MIN, f32::max))
        };
        let ((r0, r1), (u0, u1), (n0, n1)) = (span(r), span(u), span(n));
        let (mut along_u, mut along_n) = ((u0 + u1) / 2.0, (n0 + n1) / 2.0);
        let mut size = [r1 - r0, u1 - u0];
        if back {
            along_u -= BACK_TEXT_DROP * size[1];
            along_n = n1 + BACK_TEXT_OUT;
            size = [0, 1].map(|k| size[k] * BACK_TEXT[k]);
        }
        let center = [0, 1, 2].map(|k| r[k] * (r0 + r1) / 2.0 + u[k] * along_u + n[k] * along_n);
        let scale = (size[0] / PLATE_TEXT[0]).min(size[1] / PLATE_TEXT[1]);
        // The turn takes the game's plate, which reads along X facing back (along -X facing forward), onto this one.
        let base = if front == 1 {
            [[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]]
        } else {
            [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]]
        };
        let actual = [r, u, n];
        let mut world = IDENTITY;
        for col in 0..3 {
            for row in 0..3 {
                world[col * 4 + row] = (0..3).map(|k| actual[k][row] * base[k][col]).sum::<f32>() * scale;
            }
        }
        world[12..15].copy_from_slice(&center);
        let name = match (front == 1, damaged) {
            (false, false) => "plate",
            (true, false) => "plate_front",
            (false, true) => "plate_dam",
            (true, true) => "plate_front_dam",
        };
        out.push((name.to_owned(), world, scale, back));
    }
    out
}

/// The corners of some quads and the sum of their normals.
type Quads = (Vec<[f32; 3]>, [f32; 3]);

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|k| a[k] - b[k])
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| a[k] * b[k]).sum()
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Whether the game moves the atomics under the frame `name` onto it without the places of the frames between: a part
/// that breaks and its `_ok` and `_dam` looks.
fn collapsed(f: &Frames, name: &str) -> bool {
    let stem = name
        .strip_suffix("_ok")
        .or_else(|| name.strip_suffix("_dam"))
        .unwrap_or(name);
    f.damageable.contains(&stem)
}

// Renames the extra frames among `names` in their order from `extra1`; returns the names that changed.
fn close_extra_gaps<'a>(names: impl Iterator<Item = &'a mut String>) -> Vec<String> {
    let mut extras: Vec<(u8, &mut String)> = names
        .filter_map(|n| {
            let number = n.strip_prefix("extra")?.parse::<u8>().ok()?;
            Some((number, n))
        })
        .collect();
    extras.sort_by_key(|(number, _)| *number);
    let mut changed = Vec::new();
    for (i, (_, name)) in extras.into_iter().enumerate() {
        let wanted = format!("extra{}", i + 1);
        if *name != wanted {
            changed.push(std::mem::replace(name, wanted));
        }
    }
    changed
}

fn convert_vehicle(
    clump: &dff::Clump,
    kind: VehicleKind,
    parts: &[&str],
    looks: &mut Looks,
    b: &mut gltf::Builder,
    report: &mut Report,
) -> Result<usize, String> {
    let f = frames(kind);
    let worlds = world_matrices(&clump.frames);
    let mut nodes: Vec<VehicleNode> = Vec::new();
    // The node that stands for each frame of the file: its own, or the nearest above it.
    let mut owner: Vec<Option<usize>> = Vec::with_capacity(clump.frames.len());
    let has_atomic = |i: usize| clump.atomics.iter().any(|a| a.frame == i);
    let stems: Vec<String> = clump
        .frames
        .iter()
        .map(|f| {
            let lower = f.name.to_ascii_lowercase();
            lower.strip_suffix("_dummy").unwrap_or(&lower).to_owned()
        })
        .collect();
    // Of frames of one name, the game gives the part to the one it finds first.
    let turn = search_order(&clump.frames);
    let mut first: HashMap<&str, usize> = HashMap::new();
    for (i, stem) in stems.iter().enumerate() {
        let j = first.entry(stem.as_str()).or_insert(i);
        if turn[i] < turn[*j] {
            *j = i;
        }
    }
    for (i, frame) in clump.frames.iter().enumerate() {
        let parent = frame.parent.and_then(|p| owner[p]);
        let stem = stems[i].as_str();
        let taken = first[stem] != i;
        let point = if taken {
            None
        } else {
            vehicle_frame(f, stem, parent.map(|p| nodes[p].name.as_str()))
        };
        match point {
            Some(point) => {
                // The game hangs the atomics of a part's `_ok` and `_dam` frames on the part itself, without their
                // own places.
                let world = match parent {
                    // The game turns a wheel by itself each frame and keeps only the place of its frame.
                    _ if stem.starts_with("wheel_") => {
                        let mut at = IDENTITY;
                        at[12..15].copy_from_slice(&worlds[i][12..15]);
                        at
                    }
                    Some(p) if collapsed(f, stem) && !f.damageable.contains(&stem) => nodes[p].world,
                    _ => worlds[i],
                };
                nodes.push(VehicleNode {
                    name: stem.to_owned(),
                    parent,
                    world,
                    frame: worlds[i],
                    point,
                    removed: false,
                    pieces: Vec::new(),
                });
                owner.push(Some(nodes.len() - 1));
            }
            None => {
                if !taken && frame.parent.is_some() && !has_atomic(i) {
                    report.note(
                        NoteKind::Skipped,
                        "frames that are no frame of the base's kind of vehicle",
                        Some(&frame.name),
                    );
                }
                owner.push(parent);
            }
        }
    }
    for old in close_extra_gaps(nodes.iter_mut().map(|n| &mut n.name)) {
        report.note(
            NoteKind::Changed,
            "extras numbered again from extra1 without a gap: the game shows extra n only while the model has n of them",
            Some(&old),
        );
    }
    for a in &clump.atomics {
        let name = &clump.frames[a.frame].name;
        if name.to_ascii_lowercase().ends_with("_vlo") {
            report.note(
                NoteKind::Skipped,
                "low-detail parts (_vlo): SA DE draws a vehicle in full detail at every distance",
                Some(name),
            );
            continue;
        }
        let mut at = owner[a.frame];
        while let Some(n) = at
            && nodes[n].point
        {
            at = nodes[n].parent;
        }
        // The game hides every atomic of a frame named `..._dam` until its part breaks: under a part that breaks, however
        // deep and whatever the frame's name, it is that part's damaged look; anywhere else it never shows.
        if name.to_ascii_lowercase().contains("_dam") {
            let mut up = at;
            let part = loop {
                match up {
                    Some(n) if f.damageable.contains(&nodes[n].name.as_str()) => break Some(n),
                    Some(n) if collapsed(f, &nodes[n].name) => break nodes[n].parent,
                    Some(n) => up = nodes[n].parent,
                    None => break None,
                }
            };
            let Some(part) = part else {
                report.note(
                    NoteKind::Skipped,
                    "damaged looks of no part that breaks: the game never shows them",
                    Some(name),
                );
                continue;
            };
            let dam = format!("{}_dam", nodes[part].name);
            at = Some(match nodes.iter().position(|n| n.name == dam) {
                Some(n) => n,
                None => {
                    let world = nodes[part].world;
                    nodes.push(VehicleNode {
                        name: dam,
                        parent: Some(part),
                        world,
                        frame: world,
                        point: false,
                        removed: false,
                        pieces: Vec::new(),
                    });
                    nodes.len() - 1
                }
            });
        }
        match at {
            Some(n) => {
                // A part that breaks draws its atomics on its own frame: the game drops the places of the frames between.
                // A wheel keeps them, under its frame as the game turns it.
                let rel = if collapsed(f, &nodes[n].name) {
                    IDENTITY
                } else {
                    mul(&inverse(&nodes[n].frame), &worlds[a.frame])
                };
                nodes[n].pieces.push((a.geometry, rel));
            }
            // The game draws every atomic of the model with the vehicle, wherever it hangs: one outside the vehicle's
            // parts goes with the body, in its place.
            // A model without a `chassis` frame, as the game's boats hang their hull on one named after the model,
            // gets one at its origin.
            None => {
                let n = match nodes.iter().position(|n| n.name == "chassis") {
                    Some(n) => n,
                    None => {
                        nodes.push(VehicleNode {
                            name: "chassis".to_owned(),
                            parent: None,
                            world: IDENTITY,
                            frame: IDENTITY,
                            point: false,
                            removed: false,
                            pieces: Vec::new(),
                        });
                        nodes.len() - 1
                    }
                };
                let rel = mul(&inverse(&nodes[n].frame), &worlds[a.frame]);
                nodes[n].pieces.push((a.geometry, rel));
            }
        }
    }
    // The game draws one wheel's geometry on every wheel frame without its own.
    let wheel = |n: &VehicleNode| n.name.starts_with("wheel_");
    let source = ["wheel_rf", "wheel_lf"]
        .iter()
        .find_map(|w| nodes.iter().position(|n| n.name == *w && !n.pieces.is_empty()))
        .or_else(|| nodes.iter().position(|n| wheel(n) && !n.pieces.is_empty()));
    // It moves that wheel's atomics onto its frame and puts each copy right on a frame, without the places between.
    if let Some(source) = source
        && nodes.iter().any(|n| wheel(n) && n.pieces.is_empty())
    {
        for piece in &mut nodes[source].pieces {
            piece.1 = IDENTITY;
        }
        let pieces = nodes[source].pieces.clone();
        for n in nodes.iter_mut().filter(|n| wheel(n) && n.pieces.is_empty()) {
            n.pieces.clone_from(&pieces);
        }
    }
    // SA DE draws no blur for a spinning rotor or propeller: it spins both frames of the pair, and its own models carry
    // the blades alone. A blur beside the blades would show over them at every speed.
    for (still, moving) in ROTORS {
        let draws = |name: &str| {
            nodes
                .iter()
                .any(|n| n.name == name && n.pieces.iter().any(|(g, _)| !clump.geometries[*g].triangles.is_empty()))
        };
        if !draws(still) || !draws(moving) {
            continue;
        }
        for n in nodes.iter_mut().filter(|n| n.name == moving) {
            n.pieces.clear();
        }
        report.note(
            NoteKind::Skipped,
            "the blur of a spinning rotor or propeller (moving_*): SA DE spins the blades of static_*",
            Some(moving),
        );
    }
    // A damageable part draws its intact look from its `_ok` child.
    for i in 0..nodes.len() {
        if !f.damageable.contains(&nodes[i].name.as_str()) {
            continue;
        }
        let ok = format!("{}_ok", nodes[i].name);
        if nodes.iter().any(|n| n.name == ok) {
            continue;
        }
        if nodes[i].pieces.is_empty() {
            nodes[i].removed = true;
            report.note(
                NoteKind::Skipped,
                "parts without an intact look (a '<part>_ok' frame or geometry)",
                Some(&nodes[i].name.clone()),
            );
        } else {
            let pieces = std::mem::take(&mut nodes[i].pieces);
            let world = nodes[i].world;
            nodes.push(VehicleNode {
                name: ok,
                parent: Some(i),
                world,
                frame: world,
                point: false,
                removed: false,
                pieces,
            });
        }
    }
    for i in 0..nodes.len() {
        if nodes[i].parent.is_some_and(|p| nodes[p].removed) {
            let name = nodes[i].name.clone();
            if name.ends_with("_dam") {
                nodes[i].removed = true;
            }
        }
    }
    // A frame without geometry far off the model, as some models carry for a lamp or a part they do not have, marks
    // nothing: a point goes, a part the base may move stays on its parent.
    for i in 0..nodes.len() {
        if !nodes[i].pieces.is_empty() || nodes[i].world[12..15].iter().all(|c| c.abs() <= MAX_EXTENT) {
            continue;
        }
        let name = nodes[i].name.clone();
        if nodes[i].point {
            nodes[i].removed = true;
            report.note(
                NoteKind::Skipped,
                "points past 32 m from the model's origin",
                Some(&name),
            );
        } else {
            let at = nodes[i].parent.map_or([0.0; 3], |p| {
                let w = &nodes[p].world;
                [w[12], w[13], w[14]]
            });
            nodes[i].world[12..15].copy_from_slice(&at);
            nodes[i].frame = nodes[i].world;
            report.note(
                NoteKind::Changed,
                "parts without geometry past 32 m from the model's origin: placed on their parent",
                Some(&name),
            );
        }
    }
    // A part the kind needs or the base moves that the model lacks draws and moves nothing in the game; a resource
    // vehicle needs its node.
    for part in f.required.iter().chain(parts) {
        if nodes.iter().any(|n| n.name == *part && !n.removed) {
            continue;
        }
        let chassis = nodes.iter().position(|n| n.name == "chassis");
        let world = chassis.map_or(IDENTITY, |c| nodes[c].world);
        nodes.push(VehicleNode {
            name: (*part).to_owned(),
            parent: chassis,
            world,
            frame: world,
            point: false,
            removed: false,
            pieces: Vec::new(),
        });
        report.note(
            NoteKind::Changed,
            "parts the base's kind needs or the base moves that the model lacks: added without geometry on the body",
            Some(part),
        );
    }
    // The game draws its plate text where the model has plate quads, on a side without them on the plate's back,
    // wherever on the model either is.
    let offered: Vec<_> = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| !n.removed)
        .flat_map(|(i, n)| plate_points(clump, n, &n.pieces).into_iter().map(move |p| (i, p)))
        .collect();
    let mut scale = f32::MAX;
    for back in [false, true] {
        for (i, (name, world, s, on_back)) in &offered {
            if *on_back != back {
                continue;
            }
            if nodes.iter().any(|n| n.name == *name) {
                if !back {
                    report.note(NoteKind::Skipped, "number plates past one on each side", Some(name));
                }
                continue;
            }
            scale = scale.min(*s);
            nodes.push(VehicleNode {
                name: name.clone(),
                parent: Some(*i),
                world: *world,
                frame: *world,
                point: true,
                removed: false,
                pieces: Vec::new(),
            });
        }
    }
    // The game lights the rotating lamps of a vehicle's siren on its siren points, which SA Classic models lack.
    if f.points.contains(&"siren_l") {
        let chassis = nodes.iter().position(|n| n.name == "chassis" && !n.removed);
        for (name, at) in siren_points(clump, &nodes, looks) {
            if nodes.iter().any(|n| n.name == name && !n.removed) {
                continue;
            }
            let mut world = IDENTITY;
            world[12..15].copy_from_slice(&at);
            nodes.push(VehicleNode {
                name: name.to_owned(),
                parent: chassis,
                world,
                frame: world,
                point: true,
                removed: false,
                pieces: Vec::new(),
            });
            report.note(
                NoteKind::Changed,
                "siren points, which SA Classic models lack: added above the halves of the light bar",
                Some(name),
            );
        }
    }
    // Every plate of a model draws its text at one scale: the one that fits the smallest.
    for n in nodes
        .iter_mut()
        .filter(|n| n.point && n.pieces.is_empty() && n.name.starts_with("plate"))
    {
        let at = [n.world[12], n.world[13], n.world[14]];
        let fit = scale.clamp(PLATE_SCALE[0], PLATE_SCALE[1]);
        let current = [n.world[0], n.world[1], n.world[2]]
            .iter()
            .map(|v| v * v)
            .sum::<f32>()
            .sqrt();
        for v in &mut n.world[..11] {
            *v *= fit / current;
        }
        n.world[12..15].copy_from_slice(&at);
        n.frame = n.world;
    }
    let mut gl_of: Vec<Option<usize>> = vec![None; nodes.len()];
    let mut count = 0;
    // Children come after their parents, apart from a `_ok` or `_dam` frame made above, whose parent is earlier still.
    for i in 0..nodes.len() {
        if nodes[i].removed {
            continue;
        }
        let mut parent = nodes[i].parent;
        while let Some(p) = parent
            && nodes[p].removed
        {
            parent = nodes[p].parent;
        }
        let local = match parent {
            Some(p) => mul(&inverse(&nodes[p].world), &nodes[i].world),
            None => nodes[i].world,
        };
        let node = b.node(&nodes[i].name, &gl_matrix(&local), parent.and_then(|p| gl_of[p]));
        gl_of[i] = Some(node);
        if nodes[i].pieces.is_empty() {
            continue;
        }
        // A wheel keeps the side the file models it with: SA DE turns the left ones half round as it draws them, as
        // SA Classic does.
        let mut prims = Vec::new();
        // SA Classic sets the alpha of a rotor or propeller as it draws it, the blades solid at rest, whatever their
        // material says; SA DE draws its own solid.
        let rotor = is_rotor(&nodes[i].name);
        for (geometry, rel) in &nodes[i].pieces {
            let g = &clump.geometries[*geometry];
            prims.extend(primitives(
                g,
                rel,
                |t| {
                    let mut material = g.materials[g.triangles[t].1].clone();
                    if material
                        .texture
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(PLATE))
                    {
                        return None;
                    }
                    if rotor && material.color[3] < 255 {
                        material.color[3] = 255;
                        report.note(
                            NoteKind::Changed,
                            "translucent rotors and propellers: drawn solid, as the game draws its own",
                            Some(&nodes[i].name),
                        );
                    }
                    // A geometry that takes its materials' colors draws nothing of a fully clear one; a light bar draws
                    // solid whatever its alpha.
                    let light_bar = material.texture.as_deref().is_some_and(|t| looks.is_light_bar(t));
                    if g.modulate && material.color[3] == 0 && !light_bar {
                        report.note(
                            NoteKind::Skipped,
                            "fully clear materials: the game draws nothing of them",
                            Some(&nodes[i].name),
                        );
                        return None;
                    }
                    let texels = looks.triangle_alpha(g, t);
                    Some(looks.vehicle_material(b, &material, g.modulate, texels, report))
                },
                None,
            ));
        }
        let prims = looks.split_light_bars(prims, &nodes[i].world);
        // A part drawn by its plate quads alone has no mesh: glTF takes none without primitives.
        if prims.is_empty() {
            continue;
        }
        count += triangles(&prims);
        let mesh = b.mesh(&nodes[i].name, &prims);
        b.set_mesh(node, mesh, None);
    }
    Ok(count)
}

// ---- Peds ----

/// The node ids the game's ped bones have in an animation hierarchy.
const BONE_IDS: [(i32, &str); 32] = [
    (0, "Root"),
    (1, "Pelvis"),
    (2, "Spine"),
    (3, "Spine1"),
    (4, "Neck"),
    (5, "Head"),
    (6, "L_Brow"),
    (7, "R_Brow"),
    (8, "Jaw"),
    (21, "Bip01_R_Clavicle"),
    (22, "R_UpperArm"),
    (23, "R_ForeArm"),
    (24, "R_Hand"),
    (25, "R_Finger"),
    (26, "R_Finger01"),
    (31, "Bip01_L_Clavicle"),
    (32, "L_UpperArm"),
    (33, "L_ForeArm"),
    (34, "L_Hand"),
    (35, "L_Finger"),
    (36, "L_Finger01"),
    (41, "L_Thigh"),
    (42, "L_Calf"),
    (43, "L_Foot"),
    (44, "L_Toe0"),
    (51, "R_Thigh"),
    (52, "R_Calf"),
    (53, "R_Foot"),
    (54, "R_Toe0"),
    (201, "Belly"),
    (301, "R_breast"),
    (302, "L_breast"),
];

/// The game bone a frame is: by its bone id, or else by its name with spaces read as underscores, in any case.
fn game_bone(frame: &dff::Frame) -> Option<&'static str> {
    if let Some(id) = frame.bone
        && let Some((_, name)) = BONE_IDS.iter().find(|(i, _)| *i == id)
    {
        return Some(name);
    }
    let name = frame.name.trim().replace(' ', "_");
    BONES
        .iter()
        .map(|(bone, _)| *bone)
        .find(|bone| bone.eq_ignore_ascii_case(&name))
}

fn convert_ped(
    clump: &dff::Clump,
    looks: &mut Looks,
    b: &mut gltf::Builder,
    report: &mut Report,
) -> Result<usize, String> {
    let worlds = world_matrices(&clump.frames);
    let hierarchy = clump
        .frames
        .iter()
        .find_map(|f| f.hierarchy.as_ref())
        .ok_or_else(|| "the DFF's skin has no bone hierarchy".to_owned())?;
    // The frame of each bone of the hierarchy, in the order the skin numbers them.
    let frame_of_bone: Vec<usize> = hierarchy
        .iter()
        .map(|id| {
            clump
                .frames
                .iter()
                .position(|f| f.bone == Some(*id))
                .ok_or_else(|| format!("the DFF's bone hierarchy names bone {id}, which no frame is"))
        })
        .collect::<Result<_, _>>()?;
    // Each frame as a glb node; the first frame of each game bone is its joint.
    let mut gl_of = Vec::with_capacity(clump.frames.len());
    let mut joint_frames: Vec<usize> = Vec::new();
    for (i, frame) in clump.frames.iter().enumerate() {
        let bone =
            game_bone(frame).filter(|bone| !joint_frames.iter().any(|&j| game_bone(&clump.frames[j]) == Some(bone)));
        let name = bone.map_or_else(|| frame.name.clone(), str::to_owned);
        let parent = frame.parent.map(|p| gl_of[p]);
        gl_of.push(b.node(&name, &gl_matrix(&frame.matrix), parent));
        if bone.is_some() {
            joint_frames.push(i);
        }
    }
    let joint_of_frame = |mut frame: usize| -> Option<u8> {
        loop {
            if let Some(j) = joint_frames.iter().position(|&f| f == frame) {
                return Some(j as u8);
            }
            frame = clump.frames[frame].parent?;
        }
    };
    let skinned: Vec<&dff::Atomic> = clump
        .atomics
        .iter()
        .filter(|a| clump.geometries[a.geometry].skin.is_some())
        .collect();
    for a in clump
        .atomics
        .iter()
        .filter(|a| clump.geometries[a.geometry].skin.is_none())
    {
        report.note(
            NoteKind::Skipped,
            "parts without a skin: a ped model follows its skin",
            Some(&clump.frames[a.frame].name),
        );
    }
    let first = clump.geometries[skinned[0].geometry].skin.as_ref().expect("skinned");
    let inverse_of = |skin: &dff::Skin, frame: usize| -> Matrix {
        frame_of_bone
            .iter()
            .position(|&f| f == frame)
            .and_then(|k| skin.inverse.get(k).copied())
            .unwrap_or_else(|| inverse(&worlds[frame]))
    };
    for a in &skinned[1..] {
        let skin = clump.geometries[a.geometry].skin.as_ref().expect("skinned");
        let same = joint_frames.iter().all(|&f| {
            let (x, y) = (inverse_of(first, f), inverse_of(skin, f));
            x.iter().zip(&y).all(|(p, q)| (p - q).abs() < 1e-3)
        });
        if !same {
            return Err("the skinned parts of the DFF bind its bones in different poses".to_owned());
        }
    }
    // The joint of each bone the skin numbers: the bone's own, or the game bone above one that is not the game's.
    let mut joint_of_bone = Vec::with_capacity(frame_of_bone.len());
    for &frame in &frame_of_bone {
        let joint = joint_of_frame(frame);
        if joint.is_some_and(|j| joint_frames[usize::from(j)] != frame) {
            report.note(
                NoteKind::Changed,
                "bones that are not the game's: their vertices follow the game bone above them",
                Some(&clump.frames[frame].name),
            );
        }
        joint_of_bone.push(joint);
    }
    let mut count = 0;
    let mut prims = Vec::new();
    for a in &skinned {
        let g = &clump.geometries[a.geometry];
        let skin = g.skin.as_ref().expect("skinned");
        let attributes = |v: usize| -> ([u8; 4], [f32; 4]) {
            let mut joints = [0u8; 4];
            let mut weights = [0.0f32; 4];
            for k in 0..4 {
                let w = skin.weights[v][k];
                if w.is_nan() || w <= 0.0 {
                    continue;
                }
                if let Some(Some(j)) = joint_of_bone.get(usize::from(skin.bones[v][k])) {
                    joints[k] = *j;
                    weights[k] = w;
                }
            }
            let sum: f32 = weights.iter().sum();
            if sum > 0.0 {
                (joints, weights.map(|w| w / sum))
            } else {
                ([0; 4], [1.0, 0.0, 0.0, 0.0])
            }
        };
        prims.extend(primitives(
            g,
            &IDENTITY,
            |t| Some(looks.material(b, &g.materials[g.triangles[t].1], g.modulate, None, report)),
            Some(&attributes),
        ));
    }
    count += triangles(&prims);
    let joints: Vec<usize> = joint_frames.iter().map(|&f| gl_of[f]).collect();
    let binds: Vec<Matrix> = joint_frames.iter().map(|&f| gl_matrix(&inverse_of(first, f))).collect();
    let skin = b.skin(&joints, &binds);
    let mesh = b.mesh("body", &prims);
    let node = b.node("body", &IDENTITY, None);
    b.set_mesh(node, mesh, Some(skin));
    Ok(count)
}

// ---- Collision ----

/// The collision model of a COL file for the DFF `stem`: the one of that name, or else the first, as the game reads a
/// COL file of one model.
fn pick_collision(models: Vec<col::Model>, stem: &str, file: &str, report: &mut Report) -> col::Model {
    let total = models.len();
    let at = models
        .iter()
        .position(|m| m.name.eq_ignore_ascii_case(stem))
        .unwrap_or(0);
    let model = models.into_iter().nth(at).expect("a COL file has a model");
    report.sources.push(if total > 1 {
        format!("Read the collision '{}' of the {total} in {file}.", model.name)
    } else {
        format!("Read the collision of {file}.")
    });
    model
}

/// The COL3 file of `m` for the model `name`, or None when nothing of it is left; `vehicle` keeps it only with spheres.
fn collision_file(
    mut m: col::Model,
    name: &str,
    vehicle: bool,
    report: &mut Report,
) -> Result<Option<Vec<u8>>, String> {
    if m.lines > 0 {
        report.note(
            NoteKind::Skipped,
            "collision lines and disks: a vehicle's wheels hold it on the ground",
            None,
        );
        m.lines = 0;
    }
    if m.shadow_faces > 0 {
        report.note(NoteKind::Skipped, "the shadow mesh of the collision", None);
    }
    // The game tests a sphere against the world by the square of its radius.
    if m.spheres.iter().any(|s| s.radius < 0.0) {
        report.note(
            NoteKind::Changed,
            "collision spheres of a radius below 0: the game collides with the world by their size, which they keep",
            None,
        );
        for s in &mut m.spheres {
            s.radius = s.radius.abs();
        }
    }
    if m.spheres.is_empty() && m.boxes.is_empty() && m.faces.is_empty() {
        report.note(NoteKind::Skipped, "the collision, which is empty", None);
        return Ok(None);
    }
    if vehicle && (m.spheres.is_empty() || m.spheres.len() > 128) {
        report.note(
            NoteKind::Skipped,
            "the collision, which has no spheres or over 128: a vehicle collides with the world by 1 to 128 \
             spheres, which the server builds from the parts instead",
            None,
        );
        return Ok(None);
    }
    let far = m
        .vertices
        .iter()
        .chain(m.boxes.iter().flat_map(|b| [&b.min, &b.max]))
        .any(|p| p.iter().any(|c| !c.is_finite() || c.abs() > col::MAX_VERTEX));
    if far {
        return Err(format!(
            "the collision reaches past {} m from the model's origin",
            col::MAX_VERTEX
        ));
    }
    Ok(Some(col::write_col3(&m, name)))
}

// ---- Import ----

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if meta.len() > MAX_SOURCE_FILE {
        return Err(format!("{} is over {MAX_SOURCE_FILE} bytes", path.display()));
    }
    std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// The file of `path`'s name with the extension `ext`, in lower or upper case, beside it.
fn beside(path: &Path, ext: &str) -> Option<PathBuf> {
    [ext.to_ascii_lowercase(), ext.to_ascii_uppercase()]
        .into_iter()
        .map(|e| path.with_extension(e))
        .find(|p| p.is_file())
}

/// `n` and the noun, in the plural unless `n` is 1.
fn counted(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// What the DFF holds: a skinned ped, a vehicle by its frames, or else an object.
fn content_of(clump: &dff::Clump) -> Kind {
    if clump
        .atomics
        .iter()
        .any(|a| clump.geometries[a.geometry].skin.is_some())
    {
        return Kind::Ped;
    }
    let vehicle = clump.frames.iter().any(|f| {
        let n = f.name.to_ascii_lowercase();
        n == "chassis"
            || n == "chassis_dummy"
            || n == "ped_frontseat"
            || (n.starts_with("wheel_") && n.ends_with("_dummy"))
    });
    if vehicle {
        Kind::Vehicle(VehicleKind::Car)
    } else {
        Kind::Object
    }
}

/// The base the model plays as and the kind of model that makes it.
fn resolve_base(content: Kind, options: &Options) -> Result<(u16, Kind), String> {
    let base = match (options.base, options.replaces, content) {
        (Some(base), _, _) => base,
        (None, Some(replaces), Kind::Vehicle(_) | Kind::Ped) => replaces,
        (None, _, Kind::Object) => {
            return Err(
                "give --base: the game object model the model behaves as (its physical properties), such as \
                        3095"
                    .to_owned(),
            );
        }
        (None, None, Kind::Vehicle(_)) => {
            return Err("give --base or --replaces: the game vehicle the model plays as, 400..611".to_owned());
        }
        (None, None, Kind::Ped) => {
            return Err("give --base or --replaces: the game skin the model plays as, 1..311".to_owned());
        }
    };
    let kind = if is_vehicle_model(base) {
        Kind::Vehicle(vehicle_kind(base).ok_or_else(|| format!("{base} is no vehicle the server spawns"))?)
    } else if base <= MAX_PED_BASE {
        Kind::Ped
    } else {
        Kind::Object
    };
    if std::mem::discriminant(&kind) != std::mem::discriminant(&content) {
        return Err(format!(
            "the DFF is a model of {} {}, and base {base} is {} {} of the game",
            article(content),
            content.noun(),
            article(kind),
            kind.noun()
        ));
    }
    Ok((base, kind))
}

fn article(kind: Kind) -> &'static str {
    if kind == Kind::Object { "an" } else { "a" }
}

/// The converted model: its glb, its COL3 file and the report so far.
struct Converted {
    glb: Vec<u8>,
    col: Option<Vec<u8>>,
    base: u16,
    kind: Kind,
    triangles: usize,
    materials: usize,
    images: usize,
}

/// Converts the DFF at `dff_path` with the sources of `options` into the model `name`, without writing anything.
fn convert(dff_path: &Path, name: &str, options: &Options, report: &mut Report) -> Result<Converted, String> {
    let clump = dff::parse(&read_file(dff_path)?)?;
    let stem = dff_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for what in &clump.unsupported {
        report.note(NoteKind::Skipped, what.reason(), None);
    }
    let (base, kind) = resolve_base(content_of(&clump), options)?;
    // The plate, its back and cracked glass draw as the game's own, so they cannot draw a light bar.
    if let Some(t) = options.sirens.iter().find(|t| {
        [PLATE, PLATE_BACK, SHATTER_TEXTURE]
            .iter()
            .any(|own| t.eq_ignore_ascii_case(own))
    }) {
        return Err(format!(
            "--siren {t}: the game draws this texture as its own, not as a light bar"
        ));
    }

    let txds = if options.txd.is_empty() {
        beside(dff_path, "txd").into_iter().collect()
    } else {
        options.txd.clone()
    };
    let mut textures = HashMap::new();
    for path in &txds {
        let dict = txd::parse(&read_file(path)?).map_err(|e| format!("{}: {e}", file_name(path)))?;
        report.sources.push(format!(
            "Read {} of {}.",
            counted(dict.textures.len(), "texture"),
            file_name(path)
        ));
        for (texture, why) in dict.skipped {
            report.note(
                NoteKind::Skipped,
                format!("textures that cannot be read: {why}"),
                Some(&texture),
            );
        }
        for t in dict.textures {
            textures.entry(t.name.to_ascii_lowercase()).or_insert(t);
        }
    }
    let mut looks = Looks {
        textures,
        images: HashMap::new(),
        texture_alphas: HashMap::new(),
        materials: Vec::new(),
        vehicle_materials: Vec::new(),
        light_bars: Vec::new(),
        sirens: options.sirens.iter().map(|t| t.to_ascii_lowercase()).collect(),
        names: Vec::new(),
    };

    let col_path = options.col.clone().or_else(|| beside(dff_path, "col"));
    let source_collision = match (&col_path, &clump.collision) {
        (Some(path), _) => {
            let models = col::parse(&read_file(path)?).map_err(|e| format!("{}: {e}", file_name(path)))?;
            Some(pick_collision(models, &stem, &file_name(path), report))
        }
        // The game reads the collision inside a DFF only in these versions and takes none for anything else.
        (None, Some(bytes))
            if kind != Kind::Ped && ![&b"COLL"[..], b"COL2", b"COL3"].contains(&&bytes[..bytes.len().min(4)]) =>
        {
            report.note(
                NoteKind::Skipped,
                "the collision inside the DFF: it is no COLL, COL2 or COL3 data, which the game reads as none",
                None,
            );
            None
        }
        (None, Some(bytes)) if kind != Kind::Ped => {
            let models = col::parse(bytes).map_err(|e| format!("the collision inside the DFF: {e}"))?;
            Some(pick_collision(models, &stem, "the DFF", report))
        }
        _ => None,
    };

    let mut b = gltf::Builder::default();
    let triangles = match kind {
        Kind::Object => convert_object(&clump, &mut looks, &mut b, options.replaces.is_some(), report)?,
        Kind::Vehicle(v) => convert_vehicle(&clump, v, base_parts(base), &mut looks, &mut b, report)?,
        Kind::Ped => convert_ped(&clump, &mut looks, &mut b, report)?,
    };
    let col = match source_collision {
        Some(_) if kind == Kind::Ped => {
            report.note(
                NoteKind::Skipped,
                "the collision: a ped model collides as its base",
                None,
            );
            None
        }
        Some(m) => collision_file(m, name, matches!(kind, Kind::Vehicle(_)), report)?,
        None => None,
    };
    let (materials, images) = b.counts();
    Ok(Converted {
        materials,
        images,
        glb: b.finish(),
        col,
        base,
        kind,
        triangles,
    })
}

/// Converts the DFF at `dff_path` (see `Options` for its other files) into the model `name` of the resource `resource`
/// in `resources_dir`: writes `models/<name>.glb` and `models/<name>.col`, adds `[models.<name>]` to its
/// `resource.toml` and checks the resource's models and client files as its start would. Refuses to replace a file or a model, and
/// leaves nothing behind when the check fails. Compiled images are kept in `image_cache`.
pub fn import(
    resources_dir: &Path,
    resource: &str,
    name: &str,
    dff_path: &Path,
    options: &Options,
    image_cache: Option<PathBuf>,
) -> Result<Report, ImportError> {
    if !resource_name_str_ok(name) {
        return Err(format!("the model name '{name}' must be [a-z0-9_-], 1..31 bytes").into());
    }
    let dir = resources_dir.join(resource);
    let manifest_path = dir.join("resource.toml");
    let manifest =
        std::fs::read_to_string(&manifest_path).map_err(|e| format!("cannot read {resource}/resource.toml: {e}"))?;
    let declared = toml::from_str::<toml::Table>(&manifest)
        .map_err(|e| format!("{resource}/resource.toml: {e}"))?
        .get("models")
        .and_then(toml::Value::as_table)
        .is_some_and(|m| m.contains_key(name));
    if declared {
        return Err(format!("{resource}/resource.toml already declares the model '{name}'").into());
    }

    let mut report = Report::default();
    let converted = match convert(dff_path, name, options, &mut report) {
        Ok(c) => c,
        Err(message) => {
            return Err(ImportError {
                message,
                report: Some(Box::new(report)),
            });
        }
    };
    let mesh = format!("models/{name}.glb");
    let collision = converted.col.as_ref().map(|_| format!("models/{name}.col"));
    let mut table = format!("[models.{name}]\nmesh = \"{mesh}\"\n");
    if let Some(c) = &collision {
        table.push_str(&format!("collision = \"{c}\"\n"));
    }
    table.push_str(&format!("base = {}\n", converted.base));
    if let Some(r) = options.replaces {
        table.push_str(&format!("replaces = {r}\n"));
    }
    report.summary = format!(
        "{} {} model of {}, {} and {}",
        if converted.kind == Kind::Object { "An" } else { "A" },
        converted.kind.noun(),
        counted(converted.triangles, "triangle"),
        counted(converted.materials, "material"),
        counted(converted.images, "image"),
    );
    report.manifest = table.clone();

    let fail = |message: String, report: Report| ImportError {
        message,
        report: Some(Box::new(report)),
    };
    let mut files: Vec<(PathBuf, String, &[u8])> = vec![(dir.join(&mesh), mesh.clone(), &converted.glb)];
    if let (Some(rel), Some(bytes)) = (&collision, &converted.col) {
        files.push((dir.join(rel), rel.clone(), bytes));
    }
    // Not `exists`, which follows links: a link to nothing is a file the undo would remove.
    if let Some((_, rel, _)) = files.iter().find(|(path, _, _)| path.symlink_metadata().is_ok()) {
        return Err(fail(
            format!("{resource}/{rel} exists: the import does not replace files"),
            report,
        ));
    }
    let mut written: Vec<PathBuf> = Vec::new();
    let undo = |written: &[PathBuf]| {
        for path in written {
            let _ = std::fs::remove_file(path);
        }
        let _ = std::fs::write(&manifest_path, &manifest);
    };
    if let Err(e) = std::fs::create_dir_all(dir.join("models")) {
        return Err(fail(format!("cannot create {resource}/models: {e}"), report));
    }
    for (path, rel, bytes) in &files {
        // Before the write: a write that fails part way leaves a file the undo removes.
        written.push(path.clone());
        if let Err(e) = std::fs::write(path, bytes) {
            undo(&written);
            return Err(fail(format!("cannot write {resource}/{rel}: {e}"), report));
        }
        report.files.push(format!("{resource}/{rel}"));
    }
    let separator = if manifest.is_empty() || manifest.ends_with("\n\n") {
        ""
    } else if manifest.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    if let Err(e) = std::fs::write(&manifest_path, format!("{manifest}{separator}{table}")) {
        undo(&written);
        return Err(fail(format!("cannot write {resource}/resource.toml: {e}"), report));
    }
    let options = crate::resource::PrepareOptions {
        storage_backend: None,
        image_cache,
    };
    if let Err(e) = crate::resource::ResourceHost::check_client(&dir, &options) {
        undo(&written);
        report.files.clear();
        return Err(fail(
            format!("the server refuses the resource with the model, so nothing was written: {e}"),
            report,
        ));
    }
    Ok(report)
}
