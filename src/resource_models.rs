//! Object models a resource ships (ADR 0074): a glTF binary mesh with an optional COL3 collision file, checked against
//! the limits and compiled at the resource's start into one model file that clients download as a client file. The
//! format of that file is in docs/protocol/resources.md §Model files.

use serde_json::Value;

use crate::protocol::MAX_CLIENT_FILE_SIZE;

/// Up to this many bytes of source mesh and of source collision.
pub(crate) const MAX_MESH_FILE: usize = 4 * 1024 * 1024;
pub(crate) const MAX_COLLISION_FILE: usize = 1024 * 1024;
pub(crate) const MAX_VERTICES: usize = 65535;
pub(crate) const MAX_TRIANGLES: usize = 65535;
pub(crate) const MAX_MATERIALS: usize = 8;
pub(crate) const MAX_IMAGES: usize = 16;
pub(crate) const MAX_IMAGE_SIDE: u32 = 2048;
/// Pixels of every image of a model together: clients hold each as 4 bytes a pixel without mipmaps, so 32 MiB.
pub(crate) const MAX_TEXELS: u64 = 2 * 2048 * 2048;
/// The largest emissive factor, after a glb's emissive strength: past it is no longer a light but an error.
pub(crate) const MAX_EMISSIVE: f32 = 1000.0;
/// Collision coordinates are 1/128 m in 16 bits, so every point stays this close to the origin on each axis.
pub(crate) const MAX_EXTENT: f32 = 32767.0 / 128.0;
pub(crate) const MAX_SPHERES: usize = 1024;
pub(crate) const MAX_BOXES: usize = 1024;

const MODEL_MAGIC: &[u8; 4] = b"DLMM";
const MODEL_VERSION: u32 = 2;
const NO_IMAGE: u8 = 0xFF;
const DOUBLE_SIDED: u8 = 1;

/// How a material covers what lies behind it, as glTF's alphaMode.
#[derive(Debug, Clone, Copy, PartialEq)]
enum AlphaMode {
    Opaque = 0,
    Mask = 1,
    Blend = 2,
}

/// A material of the glTF metallic-roughness model: factors (linear) times the images it has, each an index into the
/// model's images.
#[derive(Debug, Clone, PartialEq)]
struct Material {
    color: [f32; 4],
    metallic: f32,
    roughness: f32,
    emissive: [f32; 3],
    cutoff: f32,
    mode: AlphaMode,
    double_sided: bool,
    base: Option<u8>,
    /// Metallic in red, roughness in green, specular level in blue: made from the glb's metallic-roughness image.
    packed: Option<u8>,
    normal: Option<u8>,
    emissive_image: Option<u8>,
}

impl Default for Material {
    /// glTF's default material.
    fn default() -> Self {
        Self {
            color: [1.0; 4],
            metallic: 1.0,
            roughness: 1.0,
            emissive: [0.0; 3],
            cutoff: 0.5,
            mode: AlphaMode::Opaque,
            double_sided: false,
            base: None,
            packed: None,
            normal: None,
            emissive_image: None,
        }
    }
}

/// An image of the glb as a material uses it: as it is, or remade as a packed image.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ImageUse {
    source: usize,
    packed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sphere {
    center: [f32; 3],
    radius: f32,
    surface: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Box3 {
    min: [f32; 3],
    max: [f32; 3],
    surface: u8,
}

#[derive(Debug, Default)]
struct Collision {
    spheres: Vec<Sphere>,
    boxes: Vec<Box3>,
    vertices: Vec<[f32; 3]>,
    /// a, b, c, surface
    triangles: Vec<([u16; 3], u8)>,
}

/// A model as clients load it, in game axes (Z up) and meters.
#[derive(Debug)]
pub(crate) struct CompiledModel {
    /// The model file clients download.
    pub bytes: Vec<u8>,
    /// How far from the origin the model reaches, drawn or colliding, in meters.
    pub reach: f32,
}

fn bad(what: impl Into<String>) -> String {
    what.into()
}

/// Compiles `mesh` (glTF 2.0 binary) and the optional `collision` (COL3) into a model file.
pub(crate) fn compile(mesh: &[u8], collision: Option<&[u8]>) -> Result<CompiledModel, String> {
    if mesh.len() > MAX_MESH_FILE {
        return Err(format!("the mesh is over {MAX_MESH_FILE} bytes"));
    }
    let gltf = Glb::parse(mesh)?;
    let mut scene = gltf.scene()?;
    let collision = match collision {
        Some(bytes) => {
            if bytes.len() > MAX_COLLISION_FILE {
                return Err(format!("the collision file is over {MAX_COLLISION_FILE} bytes"));
            }
            parse_col3(bytes)?
        }
        None => match scene.collision.take() {
            Some(c) => c,
            None => Collision {
                vertices: scene.positions.clone(),
                triangles: scene.triangles.iter().map(|t| (t.0, 0)).collect(),
                ..Collision::default()
            },
        },
    };
    check_collision(&collision)?;
    let mut reach: f32 = 0.0;
    for p in scene.positions.iter().chain(&collision.vertices) {
        reach = reach.max(length(*p));
    }
    for s in &collision.spheres {
        reach = reach.max(length(s.center) + s.radius);
    }
    for b in &collision.boxes {
        for corner in 0..8 {
            let pick = |axis: usize| {
                if corner >> axis & 1 == 0 {
                    b.min[axis]
                } else {
                    b.max[axis]
                }
            };
            reach = reach.max(length([pick(0), pick(1), pick(2)]));
        }
    }
    // The file grows past its sources: vertices take 20 bytes, collision built from the mesh repeats it, and a 16-bit
    // or metallic-roughness image is written again.
    let bytes = write_model(&scene, &collision);
    if bytes.len() > MAX_CLIENT_FILE_SIZE as usize {
        return Err(format!(
            "the model file comes to {} bytes, over the {MAX_CLIENT_FILE_SIZE} bytes of a client file: use fewer \
             vertices or smaller images",
            bytes.len()
        ));
    }
    Ok(CompiledModel { bytes, reach })
}

fn length(p: [f32; 3]) -> f32 {
    (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt()
}

fn within_extent(p: [f32; 3]) -> bool {
    p.iter().all(|c| c.is_finite() && c.abs() <= MAX_EXTENT)
}

fn check_collision(c: &Collision) -> Result<(), String> {
    if c.spheres.len() > MAX_SPHERES || c.boxes.len() > MAX_BOXES {
        return Err(format!(
            "the collision has over {MAX_SPHERES} spheres or {MAX_BOXES} boxes"
        ));
    }
    if c.triangles.len() > MAX_TRIANGLES || c.vertices.len() > MAX_VERTICES {
        return Err(format!(
            "the collision has over {MAX_TRIANGLES} triangles or {MAX_VERTICES} vertices"
        ));
    }
    if c.spheres.is_empty() && c.boxes.is_empty() && c.triangles.is_empty() {
        return Err(bad("the collision is empty"));
    }
    let far = || format!("the collision reaches past {MAX_EXTENT} m from the origin");
    for s in &c.spheres {
        let reach = [0, 1, 2].map(|i| s.center[i].abs() + s.radius);
        if !s.radius.is_finite() || s.radius < 0.0 || !within_extent(reach) {
            return Err(far());
        }
    }
    for b in &c.boxes {
        if !within_extent(b.min) || !within_extent(b.max) || (0..3).any(|i| b.min[i] > b.max[i]) {
            return Err(format!("{} or has a box turned inside out", far()));
        }
    }
    if !c.vertices.iter().all(|v| within_extent(*v)) {
        return Err(far());
    }
    if c.triangles
        .iter()
        .any(|(t, _)| t.iter().any(|&i| usize::from(i) >= c.vertices.len()))
    {
        return Err(bad("a collision triangle names a vertex the collision does not have"));
    }
    Ok(())
}

// ---- Model file ----

struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn vec3(&mut self, v: [f32; 3]) {
        v.iter().for_each(|&c| self.f32(c));
    }
}

fn write_model(s: &Scene, c: &Collision) -> Vec<u8> {
    let mut w = Writer(Vec::new());
    w.0.extend_from_slice(MODEL_MAGIC);
    w.u32(MODEL_VERSION);
    // Counts fit: each was checked against its limit.
    w.u16(s.positions.len() as u16);
    w.u16(s.triangles.len() as u16);
    w.u8(s.materials.len() as u8);
    w.u8(s.images.len() as u8);
    w.u16(c.spheres.len() as u16);
    w.u16(c.boxes.len() as u16);
    w.u16(c.vertices.len() as u16);
    w.u16(c.triangles.len() as u16);
    w.u16(0);
    for (p, uv) in s.positions.iter().zip(&s.uvs) {
        w.vec3(*p);
        w.f32(uv[0]);
        w.f32(uv[1]);
    }
    for (t, material) in &s.triangles {
        t.iter().for_each(|&i| w.u16(i));
        w.u8(*material);
        w.u8(0);
    }
    for m in &s.materials {
        m.color.iter().for_each(|&c| w.f32(c));
        w.f32(m.metallic);
        w.f32(m.roughness);
        w.vec3(m.emissive);
        w.f32(m.cutoff);
        w.u8(m.mode as u8);
        w.u8(if m.double_sided { DOUBLE_SIDED } else { 0 });
        for image in [m.base, m.packed, m.normal, m.emissive_image] {
            w.u8(image.unwrap_or(NO_IMAGE));
        }
        w.0.extend_from_slice(&[0; 2]);
    }
    for image in &s.images {
        w.u32(image.len() as u32);
    }
    for sphere in &c.spheres {
        w.vec3(sphere.center);
        w.f32(sphere.radius);
        w.u8(sphere.surface);
        w.0.extend_from_slice(&[0; 3]);
    }
    for b in &c.boxes {
        w.vec3(b.min);
        w.vec3(b.max);
        w.u8(b.surface);
        w.0.extend_from_slice(&[0; 3]);
    }
    for v in &c.vertices {
        w.vec3(*v);
    }
    for (t, surface) in &c.triangles {
        t.iter().for_each(|&i| w.u16(i));
        w.u8(*surface);
        w.u8(0);
    }
    for image in &s.images {
        w.0.extend_from_slice(image);
    }
    w.0
}

// ---- glTF ----

struct Glb<'a> {
    json: Value,
    bin: &'a [u8],
}

/// The drawn geometry of a glTF scene in game axes, and its collision node when it has one.
struct Scene {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    /// a, b, c (counter-clockwise seen from outside), material
    triangles: Vec<([u16; 3], u8)>,
    materials: Vec<Material>,
    images: Vec<Vec<u8>>,
    texels: u64,
    collision: Option<Collision>,
}

type Matrix = [f32; 16]; // column-major, as glTF

const IDENTITY: Matrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [0.0; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    out
}

fn transform(m: &Matrix, p: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r])
}

fn determinant3(m: &Matrix) -> f32 {
    m[0] * (m[5] * m[10] - m[9] * m[6]) - m[4] * (m[1] * m[10] - m[9] * m[2]) + m[8] * (m[1] * m[6] - m[5] * m[2])
}

/// glTF is Y up with +Z forward; the game is Z up. The turn keeps a model exported from a Z-up tool where it was there.
fn to_game(p: [f32; 3]) -> [f32; 3] {
    [p[0], -p[2], p[1]]
}

fn floats(v: Option<&Value>, n: usize) -> Option<Vec<f32>> {
    let a = v?.as_array()?;
    if a.len() != n {
        return None;
    }
    a.iter().map(|x| x.as_f64().map(|f| f as f32)).collect()
}

fn index(v: &Value, key: &str) -> Option<usize> {
    v.get(key)?.as_u64().map(|i| i as usize)
}

fn node_matrix(node: &Value) -> Result<Matrix, String> {
    if let Some(m) = node.get("matrix") {
        let m = floats(Some(m), 16).ok_or_else(|| bad("a node matrix is not 16 numbers"))?;
        return Ok(m.try_into().expect("16"));
    }
    let t = floats(node.get("translation"), 3).unwrap_or(vec![0.0; 3]);
    let r = floats(node.get("rotation"), 4).unwrap_or(vec![0.0, 0.0, 0.0, 1.0]);
    let s = floats(node.get("scale"), 3).unwrap_or(vec![1.0; 3]);
    let (x, y, z, w) = (r[0], r[1], r[2], r[3]);
    let rot = [
        1.0 - 2.0 * (y * y + z * z),
        2.0 * (x * y + z * w),
        2.0 * (x * z - y * w),
        0.0,
        2.0 * (x * y - z * w),
        1.0 - 2.0 * (x * x + z * z),
        2.0 * (y * z + x * w),
        0.0,
        2.0 * (x * z + y * w),
        2.0 * (y * z - x * w),
        1.0 - 2.0 * (x * x + y * y),
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ];
    let mut m = rot;
    for col in 0..3 {
        for row in 0..3 {
            m[col * 4 + row] *= s[col];
        }
    }
    m[12] = t[0];
    m[13] = t[1];
    m[14] = t[2];
    Ok(m)
}

impl<'a> Glb<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self, String> {
        let u32_at = |at: usize| -> Option<u32> { Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?)) };
        if bytes.get(..4) != Some(b"glTF") || u32_at(4) != Some(2) {
            return Err(bad("the mesh is not a glTF 2.0 binary (.glb)"));
        }
        if u32_at(8).map(|n| n as usize) != Some(bytes.len()) {
            return Err(bad("the glb's length does not match its header"));
        }
        let mut at = 12;
        let mut json = None;
        let mut bin: &[u8] = &[];
        while at + 8 <= bytes.len() {
            let len = u32_at(at).unwrap_or(0) as usize;
            let kind = u32_at(at + 4).unwrap_or(0);
            let body = bytes
                .get(at + 8..at + 8 + len)
                .ok_or_else(|| bad("a glb chunk runs past the file"))?;
            match kind {
                0x4E4F534A if json.is_none() => {
                    json = Some(serde_json::from_slice::<Value>(body).map_err(|e| format!("the glb's JSON: {e}"))?)
                }
                0x004E4942 if bin.is_empty() => bin = body,
                _ => {}
            }
            at += 8 + len;
        }
        let json = json.ok_or_else(|| bad("the glb has no JSON chunk"))?;
        if let Some(other) = json
            .get("extensionsRequired")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|e| e.as_str().is_none_or(|e| !SUPPORTED_EXTENSIONS.contains(&e)))
        {
            return Err(format!("the glb requires extension {other}, which is not supported"));
        }
        Ok(Self { json, bin })
    }

    fn list(&self, key: &str) -> &[Value] {
        self.json
            .get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn get(&self, key: &str, i: usize, what: &str) -> Result<&Value, String> {
        self.list(key)
            .get(i)
            .ok_or_else(|| format!("the glb names {what} {i}, which it does not have"))
    }

    /// The bytes of buffer view `i`, which must lie in the binary chunk.
    fn view(&self, i: usize) -> Result<(&'a [u8], Option<usize>), String> {
        let view = self.get("bufferViews", i, "buffer view")?;
        if index(view, "buffer") != Some(0) || self.get("buffers", 0, "buffer")?.get("uri").is_some() {
            return Err(bad("the glb's data must be in its own binary chunk"));
        }
        let offset = index(view, "byteOffset").unwrap_or(0);
        let len = index(view, "byteLength").ok_or_else(|| bad("a buffer view has no length"))?;
        let bytes = self
            .bin
            .get(
                offset
                    ..offset
                        .checked_add(len)
                        .ok_or_else(|| bad("a buffer view is too long"))?,
            )
            .ok_or_else(|| bad("a buffer view runs past the binary chunk"))?;
        Ok((bytes, index(view, "byteStride")))
    }

    /// Accessor `i` as rows of `width` numbers. Floats are read as they are; an index accessor may be any unsigned size.
    fn accessor(&self, i: usize, kind: &str, width: usize, indices: bool) -> Result<Vec<Vec<f64>>, String> {
        let a = self.get("accessors", i, "accessor")?;
        if a.get("type").and_then(Value::as_str) != Some(kind) || a.get("sparse").is_some() {
            return Err(format!("accessor {i} is not a plain {kind}"));
        }
        let component = index(a, "componentType").unwrap_or(0);
        let size = match (component, indices) {
            (5126, false) => 4,
            (5121, true) => 1,
            (5123, true) => 2,
            (5125, true) => 4,
            _ => return Err(format!("accessor {i} has a component type that is not supported")),
        };
        let count = index(a, "count").unwrap_or(0);
        let view = index(a, "bufferView").ok_or_else(|| format!("accessor {i} has no buffer view"))?;
        let (bytes, stride) = self.view(view)?;
        let offset = index(a, "byteOffset").unwrap_or(0);
        let stride = stride.unwrap_or(size * width);
        // Every row inside the view, checked before anything is held for them; no list of a model is longer.
        let end = count
            .checked_sub(1)
            .map(|last| last.checked_mul(stride).and_then(|v| v.checked_add(offset)))
            .unwrap_or(Some(0))
            .and_then(|start| start.checked_add(size * width));
        if count > 3 * MAX_TRIANGLES || stride < size * width || end.is_none_or(|end| end > bytes.len()) {
            return Err(format!("accessor {i} runs past its view or is too long"));
        }
        let mut rows = Vec::with_capacity(count);
        for row in 0..count {
            let start = offset + row * stride;
            let mut values = Vec::with_capacity(width);
            for c in 0..width {
                let at = start + c * size;
                let b = bytes
                    .get(at..at + size)
                    .ok_or_else(|| format!("accessor {i} runs past its view"))?;
                values.push(match size {
                    1 => f64::from(b[0]),
                    2 => f64::from(u16::from_le_bytes([b[0], b[1]])),
                    _ if indices => f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                    _ => f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                });
            }
            rows.push(values);
        }
        Ok(rows)
    }

    fn scene(&self) -> Result<Scene, String> {
        let scene_index = index(&self.json, "scene").unwrap_or(0);
        let roots: Vec<usize> = self
            .get("scenes", scene_index, "scene")?
            .get("nodes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_u64().map(|i| i as usize)).collect())
            .unwrap_or_default();
        let mut scene = Scene {
            positions: Vec::new(),
            uvs: Vec::new(),
            triangles: Vec::new(),
            materials: Vec::new(),
            images: Vec::new(),
            texels: 0,
            collision: None,
        };
        let mut materials: Vec<Option<usize>> = Vec::new();
        let mut images: Vec<ImageUse> = Vec::new();
        let mut stack: Vec<(usize, Matrix, usize)> = roots.into_iter().map(|n| (n, IDENTITY, 0)).collect();
        let mut visited = 0;
        while let Some((n, parent, depth)) = stack.pop() {
            visited += 1;
            if depth > 64 || visited > 4096 {
                return Err(bad("the glb's node tree is too deep or too large"));
            }
            let node = self.get("nodes", n, "node")?;
            let world = mul(&parent, &node_matrix(node)?);
            if let Some(children) = node.get("children").and_then(Value::as_array) {
                for c in children.iter().filter_map(Value::as_u64) {
                    stack.push((c as usize, world, depth + 1));
                }
            }
            let Some(mesh_index) = index(node, "mesh") else {
                continue;
            };
            let mesh = self.get("meshes", mesh_index, "mesh")?;
            let named = |v: &Value| v.get("name").and_then(Value::as_str) == Some("collision");
            if named(node) || named(mesh) {
                if scene.collision.is_some() {
                    return Err(bad("the glb has more than one collision mesh"));
                }
                let mut c = Collision::default();
                let mut uvs = Vec::new();
                let mut tris = Vec::new();
                self.add_mesh(mesh, &world, &mut c.vertices, &mut uvs, &mut tris, |_| Ok(0))?;
                c.triangles = tris.into_iter().map(|(t, _)| (t, 0)).collect();
                scene.collision = Some(c);
                continue;
            }
            let mut positions = std::mem::take(&mut scene.positions);
            let mut uvs = std::mem::take(&mut scene.uvs);
            let mut triangles = std::mem::take(&mut scene.triangles);
            self.add_mesh(mesh, &world, &mut positions, &mut uvs, &mut triangles, |material| {
                let at = materials.iter().position(|m| *m == material).unwrap_or_else(|| {
                    materials.push(material);
                    materials.len() - 1
                });
                if materials.len() > MAX_MATERIALS {
                    return Err(format!("the glb uses over {MAX_MATERIALS} materials"));
                }
                Ok(at as u8)
            })?;
            scene.positions = positions;
            scene.uvs = uvs;
            scene.triangles = triangles;
        }
        if scene.triangles.is_empty() {
            return Err(bad("the glb has no triangles to draw"));
        }
        if !scene.positions.iter().all(|p| within_extent(*p)) {
            return Err(format!("the mesh reaches past {MAX_EXTENT} m from the origin"));
        }
        for material in materials {
            scene.materials.push(self.material(material, &mut images)?);
        }
        // By the headers first: a model over the budget is refused before any image is read. Clients make a texture
        // of an image for each way it is sampled, as color or as data, so each counts.
        for (i, image) in images.iter().enumerate() {
            let (_, w, h) = self.image_source(image.source)?;
            let i = Some(i as u8);
            let color = scene.materials.iter().any(|m| m.base == i || m.emissive_image == i);
            let data = scene.materials.iter().any(|m| m.packed == i || m.normal == i);
            scene.texels += u64::from(w) * u64::from(h) * (u64::from(color) + u64::from(data));
            if scene.texels > MAX_TEXELS {
                return Err(format!("the glb's images have over {MAX_TEXELS} pixels together"));
            }
        }
        for image in images {
            scene.images.push(self.image(image)?);
        }
        Ok(scene)
    }

    /// Adds the triangles of every primitive of `mesh`, placed by `world` and turned to game axes.
    fn add_mesh(
        &self,
        mesh: &Value,
        world: &Matrix,
        positions: &mut Vec<[f32; 3]>,
        uvs: &mut Vec<[f32; 2]>,
        triangles: &mut Vec<([u16; 3], u8)>,
        mut material_of: impl FnMut(Option<usize>) -> Result<u8, String>,
    ) -> Result<(), String> {
        // A mirroring transform turns the faces inside out; swapping two corners turns them back.
        let mirrored = determinant3(world) < 0.0;
        let primitives = mesh
            .get("primitives")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for p in primitives {
            if index(p, "mode").unwrap_or(4) != 4 {
                return Err(bad("a glb primitive is not a triangle list"));
            }
            let attributes = p
                .get("attributes")
                .ok_or_else(|| bad("a glb primitive has no attributes"))?;
            let position = index(attributes, "POSITION").ok_or_else(|| bad("a glb primitive has no positions"))?;
            let points = self.accessor(position, "VEC3", 3, false)?;
            let uv = match index(attributes, "TEXCOORD_0") {
                Some(i) => Some(self.accessor(i, "VEC2", 2, false)?),
                None => None,
            };
            if uv.as_ref().is_some_and(|uv| uv.len() != points.len()) {
                return Err(bad(
                    "a glb primitive has another number of texture coordinates than of positions",
                ));
            }
            let base = positions.len();
            if base + points.len() > MAX_VERTICES {
                return Err(format!("the mesh has over {MAX_VERTICES} vertices"));
            }
            if uv
                .as_ref()
                .is_some_and(|uv| uv.iter().flatten().any(|c| !(*c as f32).is_finite()))
            {
                return Err(bad(
                    "a glb primitive has a texture coordinate that is not a finite number",
                ));
            }
            for (i, p) in points.iter().enumerate() {
                positions.push(to_game(transform(world, [p[0] as f32, p[1] as f32, p[2] as f32])));
                uvs.push(uv.as_ref().map_or([0.0, 0.0], |uv| [uv[i][0] as f32, uv[i][1] as f32]));
            }
            let corners: Vec<usize> = match index(p, "indices") {
                Some(i) => self
                    .accessor(i, "SCALAR", 1, true)?
                    .iter()
                    .map(|r| r[0] as usize)
                    .collect(),
                None => (0..points.len()).collect(),
            };
            if !corners.len().is_multiple_of(3) || corners.iter().any(|&c| c >= points.len()) {
                return Err(bad("a glb primitive has a broken index list"));
            }
            let material = material_of(index(p, "material"))?;
            for t in corners.chunks(3) {
                let t = [t[0], t[1], t[2]].map(|c| (base + c) as u16);
                triangles.push((if mirrored { [t[0], t[2], t[1]] } else { t }, material));
            }
            if triangles.len() > MAX_TRIANGLES {
                return Err(format!("the mesh has over {MAX_TRIANGLES} triangles"));
            }
        }
        Ok(())
    }

    fn material(&self, i: Option<usize>, images: &mut Vec<ImageUse>) -> Result<Material, String> {
        let Some(i) = i else {
            return Ok(Material::default());
        };
        let m = self.get("materials", i, "material")?;
        let pbr = m.get("pbrMetallicRoughness");
        let color = floats(pbr.and_then(|p| p.get("baseColorFactor")), 4).unwrap_or(vec![1.0; 4]);
        if color.iter().any(|c| !c.is_finite() || !(0.0..=1.0).contains(c)) {
            return Err(bad("a glb material has a base color out of 0..1"));
        }
        let unit = |v: Option<&Value>, default: f32, what: &str| -> Result<f32, String> {
            match v {
                None => Ok(default),
                Some(v) => v
                    .as_f64()
                    .map(|f| f as f32)
                    .filter(|f| (0.0..=1.0).contains(f))
                    .ok_or_else(|| format!("a glb material has a {what} out of 0..1")),
            }
        };
        let metallic = unit(pbr.and_then(|p| p.get("metallicFactor")), 1.0, "metallic factor")?;
        let roughness = unit(pbr.and_then(|p| p.get("roughnessFactor")), 1.0, "roughness factor")?;
        let cutoff = unit(m.get("alphaCutoff"), 0.5, "alpha cutoff")?;
        let emissive = floats(m.get("emissiveFactor"), 3).unwrap_or(vec![0.0; 3]);
        if emissive.iter().any(|c| !c.is_finite() || !(0.0..=1.0).contains(c)) {
            return Err(bad("a glb material has an emissive factor out of 0..1"));
        }
        let strength = match m
            .get("extensions")
            .and_then(|e| e.get("KHR_materials_emissive_strength"))
            .and_then(|e| e.get("emissiveStrength"))
        {
            None => 1.0,
            Some(v) => v
                .as_f64()
                .map(|f| f as f32)
                .filter(|f| f.is_finite() && *f >= 0.0)
                .ok_or_else(|| bad("a glb material has an emissive strength that is not a number of 0 or more"))?,
        };
        let emissive: [f32; 3] = [0, 1, 2].map(|c| emissive[c] * strength);
        if emissive.iter().any(|c| *c > MAX_EMISSIVE) {
            return Err(format!("a glb material emits over {MAX_EMISSIVE}"));
        }
        let mode = match m.get("alphaMode").and_then(Value::as_str) {
            None | Some("OPAQUE") => AlphaMode::Opaque,
            Some("MASK") => AlphaMode::Mask,
            Some("BLEND") => AlphaMode::Blend,
            Some(other) => return Err(format!("a glb material has alpha mode '{other}'")),
        };
        let base = self.texture(pbr.and_then(|p| p.get("baseColorTexture")), false, images)?;
        // Clients draw a translucent material that does not emit by its factors alone: its image is checked but not sent.
        let metallic_roughness = pbr.and_then(|p| p.get("metallicRoughnessTexture"));
        let packed = if mode == AlphaMode::Blend && emissive.iter().all(|c| *c == 0.0) {
            if let Some(source) = self.texture_source(metallic_roughness)? {
                self.image(ImageUse { source, packed: true })?;
            }
            None
        } else {
            self.texture(metallic_roughness, true, images)?
        };
        Ok(Material {
            color: color.try_into().expect("4"),
            metallic,
            roughness,
            emissive,
            cutoff,
            mode,
            double_sided: m.get("doubleSided").and_then(Value::as_bool).unwrap_or(false),
            base,
            packed,
            normal: self.texture(m.get("normalTexture"), false, images)?,
            emissive_image: self.texture(m.get("emissiveTexture"), false, images)?,
        })
    }

    /// The model image a texture reference names, added to `images` once for each way it is used.
    fn texture(&self, t: Option<&Value>, packed: bool, images: &mut Vec<ImageUse>) -> Result<Option<u8>, String> {
        let Some(source) = self.texture_source(t)? else {
            return Ok(None);
        };
        let image = ImageUse { source, packed };
        let at = images.iter().position(|i| *i == image).unwrap_or_else(|| {
            images.push(image);
            images.len() - 1
        });
        if images.len() > MAX_IMAGES {
            return Err(format!("the glb uses over {MAX_IMAGES} images"));
        }
        Ok(Some(at as u8))
    }

    /// The glb image a texture reference names.
    fn texture_source(&self, t: Option<&Value>) -> Result<Option<usize>, String> {
        let Some(t) = t else {
            return Ok(None);
        };
        if index(t, "texCoord").unwrap_or(0) != 0 {
            return Err(bad("a glb texture uses a texture coordinate set other than the first"));
        }
        let texture = index(t, "index").ok_or_else(|| bad("a glb texture reference has no index"))?;
        index(self.get("textures", texture, "texture")?, "source")
            .map(Some)
            .ok_or_else(|| bad("a glb texture has no image"))
    }

    /// The bytes of image `i` of the glb with its size, which is within the limits.
    fn image_source(&self, i: usize) -> Result<(&'a [u8], u32, u32), String> {
        let image = self.get("images", i, "image")?;
        if image.get("uri").is_some() {
            return Err(bad("a glb image must be inside the file, not behind a URI"));
        }
        let view = index(image, "bufferView").ok_or_else(|| bad("a glb image has no buffer view"))?;
        let bytes = self.view(view)?.0;
        let (w, h) = image_size(bytes).ok_or_else(|| bad("a glb image is not a PNG or a JPEG"))?;
        if w == 0 || h == 0 || w > MAX_IMAGE_SIDE || h > MAX_IMAGE_SIDE {
            return Err(format!(
                "a glb image is {w} x {h}, over {MAX_IMAGE_SIDE} pixels on a side"
            ));
        }
        Ok((bytes, w, h))
    }

    /// The image as the model file carries it. A PNG is read whole, so a broken one fails here; a packed image is made
    /// from the metallic-roughness one: metallic (blue) to red, roughness stays green, specular level 1 in blue.
    fn image(&self, used: ImageUse) -> Result<Vec<u8>, String> {
        let (bytes, w, h) = self.image_source(used.source)?;
        if !bytes.starts_with(PNG_SIGNATURE) {
            if used.packed {
                return Err(bad("a glb metallic-roughness image must be a PNG"));
            }
            return Ok(bytes.to_vec());
        }
        let (mut pixels, sixteen) = decode_png(bytes)?;
        // Clients hold a 16-bit image at 8 bytes a pixel: it goes to them at 8 bits a channel.
        if !used.packed {
            return if sixteen {
                encode_png(w, h, &pixels)
            } else {
                Ok(bytes.to_vec())
            };
        }
        for p in pixels.as_chunks_mut::<4>().0 {
            *p = [p[2], p[1], 255, 255];
        }
        encode_png(w, h, &pixels)
    }
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The glTF extensions a model may require: the ones the compiler reads.
const SUPPORTED_EXTENSIONS: &[&str] = &["KHR_materials_emissive_strength"];

/// The pixels of a PNG as RGBA, 8 bits a channel, row after row, and whether it has 16 bits a channel. Every chunk is
/// read to the end. Its size was checked against the limits first.
fn decode_png(bytes: &[u8]) -> Result<(Vec<u8>, bool), String> {
    let broken = |e: png::DecodingError| format!("a glb image is a broken PNG: {e}");
    let mut options = png::DecodeOptions::default();
    options.set_skip_ancillary_crc_failures(false);
    let mut decoder = png::Decoder::new_with_options(std::io::Cursor::new(bytes), options);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(broken)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| bad("a glb image is too large"))?;
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).map_err(broken)?;
    reader.finish().map_err(broken)?;
    let sixteen = reader.info().bit_depth == png::BitDepth::Sixteen;
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(bad("a glb image is a PNG of a kind that is not supported")),
    };
    let (w, h) = (info.width as usize, info.height as usize);
    let mut out = Vec::with_capacity(w * h * 4);
    for row in buf.chunks(info.line_size).take(h) {
        for p in row[..w * channels].chunks_exact(channels) {
            out.extend_from_slice(&match p {
                [v] => [*v, *v, *v, 255],
                [v, a] => [*v, *v, *v, *a],
                [r, g, b] => [*r, *g, *b, 255],
                [r, g, b, a] => [*r, *g, *b, *a],
                _ => unreachable!("chunks of 1..4"),
            });
        }
    }
    Ok((out, sixteen))
}

/// RGBA pixels, 8 bits a channel, as a PNG.
fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let failed = |e: png::EncodingError| format!("a glb image could not be written again: {e}");
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(failed)?;
    writer.write_image_data(rgba).map_err(failed)?;
    writer.finish().map_err(failed)?;
    Ok(out)
}

/// The width and height of a PNG or a baseline or progressive JPEG.
fn image_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.starts_with(PNG_SIGNATURE) && b.get(12..16) == Some(b"IHDR") {
        let w = u32::from_be_bytes(b.get(16..20)?.try_into().ok()?);
        let h = u32::from_be_bytes(b.get(20..24)?.try_into().ok()?);
        return Some((w, h));
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        let mut at = 2;
        while at + 4 <= b.len() {
            if b[at] != 0xFF {
                return None;
            }
            let marker = b[at + 1];
            let len = usize::from(u16::from_be_bytes([b[at + 2], b[at + 3]]));
            if matches!(marker, 0xC0..=0xC2) {
                let h = u16::from_be_bytes(b.get(at + 5..at + 7)?.try_into().ok()?);
                let w = u16::from_be_bytes(b.get(at + 7..at + 9)?.try_into().ok()?);
                return Some((u32::from(w), u32::from(h)));
            }
            at += 2 + len;
        }
    }
    None
}

// ---- COL3 ----

// Fields of a COL3 model: a 32-byte file header (tag, size, name, model id), then bounds and these counts and offsets.
const COL_SPHERE_COUNT: usize = 72;
const COL_BOX_COUNT: usize = 74;
const COL_FACE_COUNT: usize = 76;
const COL_LINE_COUNT: usize = 78;
const COL_SPHERES: usize = 84;
const COL_BOXES: usize = 88;
const COL_VERTICES: usize = 96;
const COL_FACES: usize = 100;
#[cfg(test)]
const COL_BODY: usize = 120;

/// The first model of a COL3 file: offsets in its header count from the file's fifth byte.
fn parse_col3(b: &[u8]) -> Result<Collision, String> {
    let short = || bad("the collision file is cut short");
    let u16_at = |at: usize| -> Result<u16, String> {
        Ok(u16::from_le_bytes(
            b.get(at..at + 2).ok_or_else(short)?.try_into().expect("2"),
        ))
    };
    let u32_at = |at: usize| -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            b.get(at..at + 4).ok_or_else(short)?.try_into().expect("4"),
        ))
    };
    let f32_at = |at: usize| -> Result<f32, String> { Ok(f32::from_bits(u32_at(at)?)) };
    if b.get(..4) != Some(b"COL3") {
        return Err(bad("the collision file is not COL3"));
    }
    let end = (u32_at(4)? as usize).checked_add(8).ok_or_else(short)?;
    if end > b.len() {
        return Err(short());
    }
    let spheres = usize::from(u16_at(COL_SPHERE_COUNT)?);
    let boxes = usize::from(u16_at(COL_BOX_COUNT)?);
    let faces = usize::from(u16_at(COL_FACE_COUNT)?);
    let lines = b.get(COL_LINE_COUNT).copied().ok_or_else(short)?;
    if lines != 0 {
        return Err(bad("collision lines and disks are not supported"));
    }
    let offset = |at: usize| -> Result<usize, String> { Ok(u32_at(at)? as usize + 4) };
    let in_model = |at: usize, len: usize| -> Result<usize, String> {
        match at.checked_add(len) {
            Some(e) if e <= end => Ok(at),
            _ => Err(bad("a collision section runs past its model")),
        }
    };
    let mut c = Collision::default();
    let at = in_model(offset(COL_SPHERES)?, spheres * 20)?;
    for i in 0..spheres {
        let s = at + i * 20;
        c.spheres.push(Sphere {
            center: [f32_at(s)?, f32_at(s + 4)?, f32_at(s + 8)?],
            radius: f32_at(s + 12)?,
            surface: b[s + 16],
        });
    }
    let at = in_model(offset(COL_BOXES)?, boxes * 28)?;
    for i in 0..boxes {
        let s = at + i * 28;
        c.boxes.push(Box3 {
            min: [f32_at(s)?, f32_at(s + 4)?, f32_at(s + 8)?],
            max: [f32_at(s + 12)?, f32_at(s + 16)?, f32_at(s + 20)?],
            surface: b[s + 24],
        });
    }
    if faces > 0 {
        let at = in_model(offset(COL_FACES)?, faces * 8)?;
        let mut top = 0;
        for i in 0..faces {
            let s = at + i * 8;
            let t = [u16_at(s)?, u16_at(s + 2)?, u16_at(s + 4)?];
            top = top.max(t.iter().copied().max().unwrap_or(0));
            c.triangles.push((t, b[s + 6]));
        }
        let count = usize::from(top) + 1;
        let at = in_model(offset(COL_VERTICES)?, count * 6)?;
        for i in 0..count {
            let s = at + i * 6;
            let v = |k: usize| -> Result<f32, String> { Ok(f32::from(u16_at(s + k)? as i16) / 128.0) };
            c.vertices.push([v(0)?, v(2)?, v(4)?]);
        }
    }
    Ok(c)
}

/// A glb of one red square of 2 m, for tests of what uses models.
#[cfg(test)]
pub(crate) fn sample_glb() -> Vec<u8> {
    tests::glb(&tests::quad_json("", r#","material":0"#), &tests::quad_bin())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A glb of one quad (two triangles) at `y` with `material` and an optional collision node of one triangle.
    pub(super) fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
        let mut json = json.as_bytes().to_vec();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let mut bin = bin.to_vec();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&((12 + 8 + json.len() + 8 + bin.len()) as u32).to_le_bytes());
        out.extend_from_slice(&(json.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        out.extend_from_slice(&json);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E4942u32.to_le_bytes());
        out.extend_from_slice(&bin);
        out
    }

    pub(super) fn quad_bin() -> Vec<u8> {
        let mut bin = Vec::new();
        // Four corners in glTF axes (Y up): a square of 2 m on the ground plane.
        for p in [
            [-1.0f32, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 0.0, -1.0],
            [-1.0, 0.0, -1.0],
        ] {
            p.iter().for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        for i in [0u16, 1, 2, 0, 2, 3] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        bin
    }

    pub(super) fn quad_json(node: &str, material: &str) -> String {
        format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0{node}}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1{material}}}]}}],
            "materials":[{{"pbrMetallicRoughness":{{"baseColorFactor":[1,0,0,1]}}}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":12}}],
            "buffers":[{{"byteLength":60}}]}}"#
        )
    }

    fn read_u16(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }

    #[test]
    fn a_quad_compiles_to_game_axes_with_its_material_and_collides_as_drawn() {
        let model = compile(&glb(&quad_json("", r#","material":0"#), &quad_bin()), None).unwrap();
        let b = &model.bytes;
        assert_eq!(&b[..4], b"DLMM");
        assert_eq!(read_u16(b, 8), 4, "vertices");
        assert_eq!(read_u16(b, 10), 2, "triangles");
        assert_eq!(b[12], 1, "materials");
        assert_eq!(b[13], 0, "images");
        assert_eq!(read_u16(b, 18), 4, "collision vertices");
        assert_eq!(read_u16(b, 20), 2, "collision triangles");
        // glTF (-1, 0, 1) is game (-1, -1, 0): +Z toward the viewer is -Y in the game.
        let first = [24, 28, 32].map(|at| f32::from_le_bytes(b[at..at + 4].try_into().unwrap()));
        assert_eq!(first, [-1.0, -1.0, 0.0]);
        assert!((model.reach - 2f32.sqrt()).abs() < 1e-5);
    }

    #[test]
    fn a_collision_node_is_not_drawn() {
        let json = quad_json(r#","name":"collision""#, "");
        let err = compile(&glb(&json, &quad_bin()), None).unwrap_err();
        assert!(err.contains("no triangles to draw"), "{err}");
    }

    #[test]
    fn a_mesh_too_far_from_the_origin_is_refused() {
        let mut json = quad_json("", "");
        json = json.replace(r#""mesh":0"#, r#""mesh":0,"translation":[300,0,0]"#);
        let err = compile(&glb(&json, &quad_bin()), None).unwrap_err();
        assert!(err.contains("reaches past"), "{err}");
    }

    #[test]
    fn a_mirrored_node_keeps_its_faces_outside() {
        let plain = compile(&glb(&quad_json("", ""), &quad_bin()), None).unwrap();
        let json = quad_json("", "").replace(r#""mesh":0"#, r#""mesh":0,"scale":[-1,1,1]"#);
        let mirrored = compile(&glb(&json, &quad_bin()), None).unwrap();
        let tri = |b: &[u8]| {
            let at = 4 + 4 + 16 + 4 * 20;
            [read_u16(b, at), read_u16(b, at + 2), read_u16(b, at + 4)]
        };
        assert_eq!(tri(&plain.bytes), [0, 1, 2]);
        assert_eq!(tri(&mirrored.bytes), [0, 2, 1]);
    }

    #[test]
    fn broken_files_are_refused_not_read_past() {
        assert!(compile(b"glTF", None).is_err());
        let mut file = glb(&quad_json("", ""), &quad_bin());
        let cut = file.len() - 8;
        file.truncate(cut);
        assert!(compile(&file, None).is_err());
        let json = quad_json("", "").replace(r#""byteLength":12"#, r#""byteLength":1200"#);
        assert!(compile(&glb(&json, &quad_bin()), None).is_err());
        let json = quad_json("", "").replace(r#""count":6"#, r#""count":7"#);
        assert!(compile(&glb(&json, &quad_bin()), None).is_err());
    }

    #[test]
    fn an_accessor_longer_than_its_view_is_refused_before_anything_is_held() {
        let json = quad_json("", "").replace(r#""count":4"#, &format!(r#""count":{}"#, usize::MAX / 2));
        let err = compile(&glb(&json, &quad_bin()), None).unwrap_err();
        assert!(err.contains("runs past its view"), "{err}");
    }

    #[test]
    fn a_texture_coordinate_that_is_not_a_number_is_refused() {
        let mut bin = quad_bin();
        let uv_at = bin.len();
        for i in 0..4 {
            let u = if i == 2 { f32::NAN } else { 0.0 };
            bin.extend_from_slice(&u.to_le_bytes());
            bin.extend_from_slice(&0.0f32.to_le_bytes());
        }
        let json = quad_json("", "")
            .replace(r#""POSITION":0"#, r#""POSITION":0,"TEXCOORD_0":2"#)
            .replace(
                r#"{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}"#,
                r#"{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"},
                   {"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}"#,
            )
            .replace(
                r#"{"buffer":0,"byteOffset":48,"byteLength":12}"#,
                &format!(r#"{{"buffer":0,"byteOffset":48,"byteLength":12}},{{"buffer":0,"byteOffset":{uv_at},"byteLength":32}}"#),
            )
            .replace(r#""byteLength":60}"#, &format!(r#""byteLength":{}}}"#, bin.len()));
        let err = compile(&glb(&json, &bin), None).unwrap_err();
        assert!(err.contains("texture coordinate"), "{err}");
    }

    fn col3(spheres: &[([f32; 3], f32)], boxes: &[([f32; 3], [f32; 3])]) -> Vec<u8> {
        let body_at = COL_BODY;
        let mut b = vec![0u8; body_at];
        b[..4].copy_from_slice(b"COL3");
        b[COL_SPHERE_COUNT..COL_SPHERE_COUNT + 2].copy_from_slice(&(spheres.len() as u16).to_le_bytes());
        b[COL_BOX_COUNT..COL_BOX_COUNT + 2].copy_from_slice(&(boxes.len() as u16).to_le_bytes());
        let put_offset = |b: &mut Vec<u8>, field: usize, at: usize| {
            b[field..field + 4].copy_from_slice(&((at - 4) as u32).to_le_bytes())
        };
        let spheres_at = b.len();
        put_offset(&mut b, COL_SPHERES, spheres_at);
        for (c, r) in spheres {
            c.iter().chain([r]).for_each(|f| b.extend_from_slice(&f.to_le_bytes()));
            b.extend_from_slice(&[0; 4]);
        }
        let boxes_at = b.len();
        put_offset(&mut b, COL_BOXES, boxes_at);
        for (min, max) in boxes {
            min.iter()
                .chain(max)
                .for_each(|f| b.extend_from_slice(&f.to_le_bytes()));
            b.extend_from_slice(&[0; 4]);
        }
        let size = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&size.to_le_bytes());
        b
    }

    #[test]
    fn a_col3_file_brings_spheres_and_boxes() {
        let col = col3(&[([0.0, 0.0, 1.0], 1.5)], &[([-1.0, -1.0, 0.0], [1.0, 1.0, 3.0])]);
        let model = compile(&glb(&quad_json("", ""), &quad_bin()), Some(&col)).unwrap();
        let b = &model.bytes;
        assert_eq!(read_u16(b, 14), 1, "spheres");
        assert_eq!(read_u16(b, 16), 1, "boxes");
        assert_eq!(read_u16(b, 20), 0, "collision triangles");
        assert!((model.reach - 11f32.sqrt()).abs() < 1e-5, "{}", model.reach);
    }

    #[test]
    fn a_col3_file_past_the_limits_is_refused() {
        let far = col3(&[([255.0, 0.0, 0.0], 2.0)], &[]);
        assert!(compile(&glb(&quad_json("", ""), &quad_bin()), Some(&far)).is_err());
        let mut cut = col3(&[([0.0; 3], 1.0)], &[]);
        let len = cut.len();
        cut.truncate(len - 4);
        assert!(compile(&glb(&quad_json("", ""), &quad_bin()), Some(&cut)).is_err());
        let empty = col3(&[], &[]);
        assert!(compile(&glb(&quad_json("", ""), &quad_bin()), Some(&empty)).is_err());
    }

    /// A quad glb with `material` (a JSON object) and `images` embedded; texture `i` shows image `i`.
    fn glb_with(material: &str, images: &[&[u8]]) -> Vec<u8> {
        let mut bin = quad_bin();
        let mut views = vec![
            r#"{"buffer":0,"byteOffset":0,"byteLength":48}"#.to_string(),
            r#"{"buffer":0,"byteOffset":48,"byteLength":12}"#.to_string(),
        ];
        let (mut textures, mut sources) = (Vec::new(), Vec::new());
        for (i, image) in images.iter().enumerate() {
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            views.push(format!(
                r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
                bin.len(),
                image.len()
            ));
            bin.extend_from_slice(image);
            sources.push(format!(r#"{{"bufferView":{}}}"#, i + 2));
            textures.push(format!(r#"{{"source":{i}}}"#));
        }
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}}],
            "materials":[{material}],"textures":[{}],"images":[{}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}}],
            "bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
            textures.join(","),
            sources.join(","),
            views.join(","),
            bin.len()
        );
        glb(&json, &bin)
    }

    /// The material entry of a quad's model file: after the header, 4 vertices and 2 triangles.
    const QUAD_MATERIAL: usize = 24 + 4 * 20 + 2 * 8;

    fn read_f32(b: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn a_material_brings_its_metal_roughness_emission_and_alpha() {
        let material = r#"{"pbrMetallicRoughness":{"baseColorFactor":[1,1,1,0.5],"metallicFactor":0.25,
            "roughnessFactor":0.75},"emissiveFactor":[1,0.5,0],
            "extensions":{"KHR_materials_emissive_strength":{"emissiveStrength":4}},
            "alphaMode":"MASK","alphaCutoff":0.25,"doubleSided":true}"#;
        let b = compile(&glb_with(material, &[]), None).unwrap().bytes;
        let m = QUAD_MATERIAL;
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 2, "version");
        assert_eq!(read_f32(&b, m + 12), 0.5, "alpha");
        assert_eq!((read_f32(&b, m + 16), read_f32(&b, m + 20)), (0.25, 0.75));
        assert_eq!(
            [0, 4, 8].map(|o| read_f32(&b, m + 24 + o)),
            [4.0, 2.0, 0.0],
            "emission times strength"
        );
        assert_eq!(read_f32(&b, m + 36), 0.25, "cutoff");
        assert_eq!((b[m + 40], b[m + 41]), (AlphaMode::Mask as u8, DOUBLE_SIDED));
        assert_eq!(&b[m + 42..m + 48], &[NO_IMAGE, NO_IMAGE, NO_IMAGE, NO_IMAGE, 0, 0]);

        // glTF's defaults: a material that names only its color is a rough metal.
        let b = compile(
            &glb_with(r#"{"pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]}}"#, &[]),
            None,
        )
        .unwrap()
        .bytes;
        assert_eq!((read_f32(&b, m + 16), read_f32(&b, m + 20)), (1.0, 1.0));
        assert_eq!((b[m + 40], b[m + 41]), (AlphaMode::Opaque as u8, 0));
    }

    #[test]
    fn a_metallic_roughness_image_is_remade_as_a_packed_image() {
        let source = encode_png(2, 1, &[10, 20, 30, 255, 40, 50, 60, 255]).unwrap();
        let material = r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0},
            "metallicRoughnessTexture":{"index":0}},"normalTexture":{"index":0}}"#;
        let b = compile(&glb_with(material, &[&source]), None).unwrap().bytes;
        assert_eq!(b[13], 2, "one image as it is, one remade");
        let m = QUAD_MATERIAL;
        assert_eq!(
            &b[m + 42..m + 46],
            &[0, 1, 0, NO_IMAGE],
            "base, packed, normal, emissive"
        );
        let sizes = [0, 4].map(|o| u32::from_le_bytes(b[m + 48 + o..m + 52 + o].try_into().unwrap()) as usize);
        let packed = &b[b.len() - sizes[1]..];
        let first = &b[b.len() - sizes[1] - sizes[0]..b.len() - sizes[1]];
        assert_eq!(first, &source[..]);
        assert_eq!(decode_png(packed).unwrap().0, vec![30, 20, 255, 255, 60, 50, 255, 255]);
    }

    #[test]
    fn an_image_sampled_as_color_and_as_data_counts_twice() {
        let mut header = PNG_SIGNATURE.to_vec();
        header.extend_from_slice(b"\0\0\0\x0dIHDR");
        header.extend_from_slice(&2048u32.to_be_bytes());
        header.extend_from_slice(&2048u32.to_be_bytes());
        let material = r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}},"normalTexture":{"index":0},
            "emissiveFactor":[1,1,1],"emissiveTexture":{"index":1}}"#;
        let err = compile(&glb_with(material, &[&header, &header]), None).unwrap_err();
        assert!(err.contains("pixels together"), "{err}");
    }

    #[test]
    fn a_16_bit_png_goes_to_clients_at_8_bits() {
        let mut source = Vec::new();
        let mut encoder = png::Encoder::new(&mut source, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Sixteen);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC]).unwrap();
        writer.finish().unwrap();
        let material = r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}"#;
        let b = compile(&glb_with(material, &[&source]), None).unwrap().bytes;
        let size = u32::from_le_bytes(b[QUAD_MATERIAL + 48..QUAD_MATERIAL + 52].try_into().unwrap()) as usize;
        let image = &b[b.len() - size..];
        assert_eq!(image[24], 8, "bit depth");
        assert_eq!(decode_png(image).unwrap(), (vec![0x12, 0x56, 0x9A, 255], false));
    }

    #[test]
    fn a_translucent_material_without_emission_sends_no_packed_image() {
        let source = encode_png(1, 1, &[1, 2, 3, 255]).unwrap();
        let material = r#"{"pbrMetallicRoughness":{"metallicRoughnessTexture":{"index":0}},"alphaMode":"BLEND"}"#;
        let b = compile(&glb_with(material, &[&source]), None).unwrap().bytes;
        assert_eq!(b[13], 0, "images");
        assert_eq!(b[QUAD_MATERIAL + 43], NO_IMAGE);
    }

    #[test]
    fn a_supported_extension_may_be_required() {
        let required = |ext: &str| {
            glb(
                &quad_json("", "").replace(
                    r#""asset":{"version":"2.0"},"#,
                    &format!(r#""asset":{{"version":"2.0"}},"extensionsRequired":["{ext}"],"#),
                ),
                &quad_bin(),
            )
        };
        assert!(compile(&required("KHR_materials_emissive_strength"), None).is_ok());
        let err = compile(&required("KHR_draco_mesh_compression"), None).unwrap_err();
        assert!(err.contains("KHR_draco_mesh_compression"), "{err}");
    }

    #[test]
    fn broken_or_unsupported_images_and_materials_are_refused() {
        let mut broken = encode_png(4, 4, &[128; 64]).unwrap();
        let idat = broken.windows(4).position(|w| w == b"IDAT").unwrap();
        broken[idat + 6] ^= 0xFF;
        let base = r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}"#;
        let err = compile(&glb_with(base, &[&broken]), None).unwrap_err();
        assert!(err.contains("broken PNG"), "{err}");
        let mut tail = encode_png(4, 4, &[128; 64]).unwrap();
        let end = tail.len();
        tail[end - 1] ^= 0xFF;
        let err = compile(&glb_with(base, &[&tail]), None).unwrap_err();
        assert!(err.contains("broken PNG"), "a broken IEND: {err}");
        // A text chunk after the image data with a wrong checksum.
        let mut text = encode_png(4, 4, &[128; 64]).unwrap();
        let iend = text.len() - 12;
        text.splice(iend..iend, [0, 0, 0, 1, b't', b'E', b'X', b't', b'a', 0, 0, 0, 0]);
        let err = compile(&glb_with(base, &[&text]), None).unwrap_err();
        assert!(err.contains("broken PNG"), "a broken text chunk: {err}");
        // The image of a translucent material is checked though it is not sent.
        let translucent = r#"{"pbrMetallicRoughness":{"metallicRoughnessTexture":{"index":0}},"alphaMode":"BLEND"}"#;
        let err = compile(&glb_with(translucent, &[&broken]), None).unwrap_err();
        assert!(err.contains("broken PNG"), "{err}");

        let jpeg: &[u8] = &[0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 4, 0, 4, 0, 0, 0, 0, 0];
        let packed = r#"{"pbrMetallicRoughness":{"metallicRoughnessTexture":{"index":0}}}"#;
        let err = compile(&glb_with(packed, &[jpeg]), None).unwrap_err();
        assert!(err.contains("must be a PNG"), "{err}");
        assert!(
            compile(&glb_with(base, &[jpeg]), None).is_ok(),
            "a JPEG base color is taken as it is"
        );

        let err = compile(&glb_with(r#"{"alphaMode":"CUTOUT"}"#, &[]), None).unwrap_err();
        assert!(err.contains("alpha mode"), "{err}");
        let err = compile(
            &glb_with(
                r#"{"emissiveFactor":[1,1,1],"extensions":
            {"KHR_materials_emissive_strength":{"emissiveStrength":5000}}}"#,
                &[],
            ),
            None,
        )
        .unwrap_err();
        assert!(err.contains("emits over"), "{err}");
    }

    #[test]
    fn images_over_the_pixel_budget_are_refused_before_they_are_read() {
        // Headers only: the budget refuses the model before a body is read.
        let mut header = PNG_SIGNATURE.to_vec();
        header.extend_from_slice(b"\0\0\0\x0dIHDR");
        header.extend_from_slice(&2048u32.to_be_bytes());
        header.extend_from_slice(&2048u32.to_be_bytes());
        let material = r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0},
            "metallicRoughnessTexture":{"index":1}},"emissiveTexture":{"index":2}}"#;
        let err = compile(&glb_with(material, &[&header, &header, &header]), None).unwrap_err();
        assert!(err.contains("pixels together"), "{err}");
    }

    #[test]
    fn image_sizes_are_read_from_png_and_jpeg_headers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&300u32.to_be_bytes());
        png.extend_from_slice(&200u32.to_be_bytes());
        assert_eq!(image_size(&png), Some((300, 200)));
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 11, 8, 0, 100, 0, 50];
        assert_eq!(image_size(&jpeg), Some((50, 100)));
        assert_eq!(image_size(b"GIF89a"), None);
    }

    #[test]
    fn a_model_whose_file_outgrows_a_client_file_is_refused_by_name() {
        // 21845 separate triangles, collision built from them, and a base color image of noise: the glb keeps every
        // source limit, the model file does not.
        let n = 21845 * 3;
        let mut bin = Vec::new();
        for i in 0..n {
            let at = (i / 3) as f32 * 0.01;
            let p = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]][i % 3];
            [p[0] + at % 200.0, p[1], p[2] + at / 200.0]
                .iter()
                .for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        let uvs = bin.len();
        for i in 0..n {
            [(i % 3) as f32 * 0.5, 0.5f32]
                .iter()
                .for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        let indices = bin.len();
        (0..n).for_each(|i| bin.extend_from_slice(&(i as u16).to_le_bytes()));
        let mut x: u32 = 12345;
        let noise: Vec<u8> = (0..1024 * 512 * 4)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        let png = encode_png(1024, 512, &noise).unwrap();
        let image = bin.len();
        bin.extend_from_slice(&png);
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"indices":2,"material":0}}]}}],
            "materials":[{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}}],
            "textures":[{{"source":0}}],"images":[{{"bufferView":3}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":{n},"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5126,"count":{n},"type":"VEC2"}},
                         {{"bufferView":2,"componentType":5123,"count":{n},"type":"SCALAR"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{uvs}}},
                           {{"buffer":0,"byteOffset":{uvs},"byteLength":{}}},
                           {{"buffer":0,"byteOffset":{indices},"byteLength":{}}},
                           {{"buffer":0,"byteOffset":{image},"byteLength":{}}}],
            "buffers":[{{"byteLength":{}}}]}}"#,
            indices - uvs,
            n * 2,
            png.len(),
            bin.len()
        );
        let source = glb(&json, &bin);
        assert!(source.len() <= MAX_MESH_FILE);
        let err = compile(&source, None).unwrap_err();
        assert!(err.contains("the model file comes to"), "{err}");
    }
}
