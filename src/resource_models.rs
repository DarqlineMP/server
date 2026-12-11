//! Object models a resource ships (ADR 0074): a glTF binary mesh with an optional COL3 collision file, checked against
//! the limits and compiled at the resource's start into one model file that clients download as a client file. The
//! format of that file is in docs/protocol/resources.md §Model files.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::protocol::{MAX_CLIENT_FILE_SIZE, MAX_MODEL_DRAW_DISTANCE, MIN_MODEL_DRAW_DISTANCE};
use crate::surfaces;
use images::{ImageCompiler, ImageKind, ImageRef, MAX_MODEL_IMAGE_BYTES, checked_image_size, decode_image};

pub(crate) mod images;
pub(crate) mod parts;
pub(crate) mod ped;
pub(crate) mod pieces;
mod tangents;
pub(crate) mod vehicle;

/// Up to this many bytes of source mesh and of source collision.
pub(crate) const MAX_MESH_FILE: usize = 32 * 1024 * 1024;
pub(crate) const MAX_COLLISION_FILE: usize = 1024 * 1024;
pub(crate) const MAX_VERTICES: usize = 65535;
pub(crate) const MAX_TRIANGLES: usize = 65535;
pub(crate) const MAX_MATERIALS: usize = 64;
pub(crate) const MAX_IMAGES: usize = 32;
/// The largest emissive factor, after a glb's emissive strength: past it is no longer a light but an error.
pub(crate) const MAX_EMISSIVE: f32 = 1000.0;
/// Collision coordinates are 1/128 m in 16 bits, so every point stays this close to the origin on each axis.
pub(crate) const MAX_EXTENT: f32 = 32767.0 / 128.0;
pub(crate) const MAX_SPHERES: usize = 1024;
pub(crate) const MAX_BOXES: usize = 1024;

const MODEL_MAGIC: &[u8; 4] = b"DLMM";
const MODEL_VERSION: u32 = 9;
/// The levels of detail an object model may have (ADR 0074).
pub(crate) const MAX_LEVELS: usize = 3;
/// Level `n` of a model without `lod_distances` draws from `AUTO_LEVEL_RADII` × 2^(n-1) times the radius of the sphere
/// around its intact look (ADR 0074).
const AUTO_LEVEL_RADII: f32 = 10.0;
/// The group of a triangle drawn only once the object breaks; 0 is the intact model, 1..=16 a moving part.
const BROKEN: u8 = 0xFF;
/// Hours of a model drawn all day.
const ALL_DAY: u8 = 0xFF;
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

/// The materials of a model with the images they use, in the order of the model file's images.
struct Looks {
    materials: Vec<Material>,
    images: Vec<ImageUse>,
}

/// An image of the glb as a material samples it; a packed image is remade from the metallic-roughness one.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ImageUse {
    source: usize,
    kind: ImageKind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sphere {
    center: [f32; 3],
    radius: f32,
    surface: u8,
    /// The part of a vehicle a hit on it damages (`vehicle::MAX_PIECE`), 0 for none; an object model leaves it out.
    piece: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Box3 {
    min: [f32; 3],
    max: [f32; 3],
    surface: u8,
    /// As `Sphere::piece`.
    piece: u8,
}

#[derive(Debug, Default)]
struct Collision {
    spheres: Vec<Sphere>,
    boxes: Vec<Box3>,
    vertices: Vec<[f32; 3]>,
    /// a, b, c (clockwise seen from outside, as the game's collision), surface
    triangles: Vec<([u16; 3], u8)>,
}

/// A model as clients load it, in game axes (Z up) and meters.
#[derive(Debug)]
pub(crate) struct CompiledModel {
    /// The model file clients download.
    pub bytes: Vec<u8>,
    /// How far from the origin the model reaches, drawn at full detail or colliding, in meters.
    pub reach: f32,
    /// A vehicle model's own tuning; None for other models.
    pub tuning: Option<crate::vehicle_tuning::ModelTuning>,
    /// The model has a broken look or pieces (ADR 0083): the gamemode may break its objects.
    pub breakable: bool,
    /// The model has hours of the day or moving parts (ADR 0083).
    pub timed_or_moving: bool,
    /// The model has hours of the day (ADR 0083), which a script may change (ADR 0104).
    pub timed: bool,
    /// The glb name of each material in model order, which is the order of the material slots clients draw; None for an
    /// unnamed one. Entity textures name a material by it (ADR 0087).
    pub material_names: Vec<Option<String>>,
    /// The SHA-256 of each image file the model file names (ADR 0074).
    pub images: Vec<[u8; 32]>,
}

/// A model as the manifest declares it, compiled: its name, the game model it behaves as and the game model it replaces
/// (ADR 0081).
#[derive(Debug)]
pub(crate) struct DeclaredModel {
    pub name: String,
    pub base: u16,
    pub replaces: Option<u16>,
    /// The replacement is shown only to the players a script chooses (ADR 0081).
    pub chosen: bool,
    pub compiled: CompiledModel,
}

/// A texture as the manifest declares it (ADR 0082), its image compiled: the game model, the texture's name and what
/// it draws.
#[derive(Debug)]
pub(crate) struct DeclaredTexture {
    pub name: String,
    pub model: u16,
    pub texture: String,
    pub draws: TextureDraws,
    /// The texture is shown only to the players a script chooses (ADR 0081).
    pub chosen: bool,
}

/// What a declared texture draws: the image file clients download, or a screen of the resource by name (ADR 0108).
#[derive(Debug)]
pub(crate) enum TextureDraws {
    Image(ImageRef),
    Screen(String),
}

/// An image of entity textures a resource declares (ADR 0087), compiled as a texture's image.
#[derive(Debug)]
pub(crate) struct DeclaredImage {
    pub name: String,
    pub image: ImageRef,
}

/// A clothing item a resource declares (ADR 0086): its slot and its mesh, compiled into a ped model file.
pub(crate) struct DeclaredClothing {
    pub name: String,
    pub slot: u8,
    pub mesh: Vec<u8>,
    /// The SHA-256 of each image file the mesh names.
    pub images: Vec<[u8; 32]>,
}

fn bad(what: impl Into<String>) -> String {
    what.into()
}

/// Compiles `mesh` (glTF 2.0 binary) and the optional `collision` (COL3) into a model file drawn between the `hours`
/// `[on, off]` of the day, or all day; its images go to `images`. A collision from the glb takes the surface
/// `surfaces` gives the glb material of each triangle (ADR 0110), the default surface for a material it leaves out.
/// The glb's levels of detail draw from `lod_distances`, one for each, or from distances derived from the model's size
/// (ADR 0074).
pub(crate) fn compile(
    mesh: &[u8],
    collision: Option<&[u8]>,
    hours: Option<[u8; 2]>,
    surfaces: &BTreeMap<String, u8>,
    lod_distances: Option<&[f32]>,
    images: &mut ImageCompiler,
) -> Result<CompiledModel, String> {
    if mesh.len() > MAX_MESH_FILE {
        return Err(format!("the mesh is over {MAX_MESH_FILE} bytes"));
    }
    let gltf = Glb::parse(mesh)?;
    let material_surfaces = gltf.material_surfaces(surfaces)?;
    let mut scene = gltf.scene(&material_surfaces)?;
    let distances = level_distances(scene.levels.len(), intact_radius(&scene), lod_distances)?;
    let image_refs = gltf.images(&scene.images, images)?;
    let collision = match collision {
        Some(bytes) => {
            if bytes.len() > MAX_COLLISION_FILE {
                return Err(format!("the collision file is over {MAX_COLLISION_FILE} bytes"));
            }
            parse_col3(bytes)?
        }
        None => match scene.collision.take() {
            Some(c) => c,
            None => intact_collision(&scene),
        },
    };
    check_collision(&collision)?;
    let mut reach = scene.reach;
    for p in &collision.vertices {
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
    // The file grows past its sources: vertices take 34 bytes, and collision built from the mesh repeats it.
    let bytes = write_model(&scene, &image_refs, &collision, hours, &distances);
    if bytes.len() > MAX_CLIENT_FILE_SIZE as usize {
        return Err(format!(
            "the model file comes to {} bytes, over the {MAX_CLIENT_FILE_SIZE} bytes of a client file: use fewer \
             vertices",
            bytes.len()
        ));
    }
    Ok(CompiledModel {
        bytes,
        reach,
        tuning: None,
        breakable: scene.groups.contains(&BROKEN) || !scene.pieces.is_empty(),
        timed_or_moving: hours.is_some() || !scene.parts.is_empty(),
        timed: hours.is_some(),
        material_names: scene.material_names,
        images: image_refs.iter().map(|i| i.sha256).collect(),
    })
}

/// The distance in meters from which each of `levels` levels of detail draws: `declared`, one for each level, or
/// AUTO_LEVEL_RADII × 2^(n-1) times `radius` for level `n`, the radius of the sphere around the bounding box of the
/// model's intact look (ADR 0074).
pub(crate) fn level_distances(levels: usize, radius: f32, declared: Option<&[f32]>) -> Result<Vec<f32>, String> {
    if let Some(d) = declared {
        if d.len() != levels {
            return Err(format!(
                "lod_distances names {} distances for the glb's {levels} levels of detail",
                d.len()
            ));
        }
        let in_range = |m: &f32| (MIN_MODEL_DRAW_DISTANCE..=MAX_MODEL_DRAW_DISTANCE).contains(m);
        if !d.iter().all(in_range) || !d.windows(2).all(|w| w[0] < w[1]) {
            return Err(format!(
                "lod_distances must increase, each from {MIN_MODEL_DRAW_DISTANCE} to {MAX_MODEL_DRAW_DISTANCE} m"
            ));
        }
    }
    if levels == 0 {
        return Ok(Vec::new());
    }
    // Clients switch levels by how large the intact look's bounding sphere looks: one without size never switches.
    if radius.is_nan() || radius <= 0.0 {
        return Err(bad(
            "the glb has levels of detail, but its intact look has no size to switch them by",
        ));
    }
    Ok(match declared {
        Some(d) => d.to_vec(),
        None => (0..levels)
            .map(|n| AUTO_LEVEL_RADII * radius * (1u32 << n) as f32)
            .collect(),
    })
}

/// The radius of the sphere around the bounding box of the intact look: half the box's diagonal.
fn intact_radius(scene: &Scene) -> f32 {
    box_radius(
        scene
            .triangles
            .iter()
            .zip(&scene.groups)
            .filter(|(_, g)| **g == 0)
            .flat_map(|(t, _)| t.0)
            .map(|i| scene.vertices.positions[usize::from(i)]),
    )
}

/// The radius of the sphere around the bounding box of `points`: half the box's diagonal; NaN without points.
pub(crate) fn box_radius(points: impl IntoIterator<Item = [f32; 3]>) -> f32 {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in points {
        for k in 0..3 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    length([0, 1, 2].map(|k| max[k] - min[k])) / 2.0
}

/// How many levels of detail a model has, given the triangles of `lod1` .. `lod3` (0 for a level the glb leaves out)
/// and of the intact look: levels come in order, each with fewer triangles than the look before it (ADR 0074).
pub(crate) fn level_count(intact: usize, levels: &[usize]) -> Result<usize, String> {
    let count = levels.iter().rposition(|&t| t > 0).map_or(0, |i| i + 1);
    let mut coarser_than = intact;
    for (i, &triangles) in levels[..count].iter().enumerate() {
        if triangles == 0 {
            return Err(format!("lod{} needs lod{}", i + 2, i + 1));
        }
        if triangles >= coarser_than {
            let before = if i == 0 {
                "the intact look".to_string()
            } else {
                format!("lod{i}")
            };
            return Err(format!(
                "lod{} has {triangles} triangles, not fewer than the {coarser_than} of {before}",
                i + 1
            ));
        }
        coarser_than = triangles;
    }
    Ok(count)
}

/// The collision of a model without a collision file or mesh: the triangles of its intact look, which do not move.
fn intact_collision(scene: &Scene) -> Collision {
    let mut c = Collision::default();
    let mut at = vec![u16::MAX; scene.vertices.positions.len()];
    for (t, _) in scene.triangles.iter().zip(&scene.groups).filter(|(_, g)| **g == 0) {
        let corners = t.0.map(|i| {
            let i = usize::from(i);
            if at[i] == u16::MAX {
                // Fewer than MAX_VERTICES: the drawn vertices fit.
                at[i] = c.vertices.len() as u16;
                c.vertices.push(scene.vertices.positions[i]);
            }
            at[i]
        });
        c.triangles
            .push((collision_winding(corners), scene.surfaces[usize::from(t.1)]));
    }
    c
}

/// A glb triangle, counter-clockwise seen from outside, wound as the game's collision is: clockwise, the game taking
/// (c − a) × (b − a) for the normal it pushes along and throws bullet effects along.
fn collision_winding([a, b, c]: [u16; 3]) -> [u16; 3] {
    [a, c, b]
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
        if !s.radius.is_finite() || s.radius < 0.0 {
            return Err(bad("a collision sphere has a radius below 0 or that is no number"));
        }
        if !within_extent(reach) {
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

fn write_model(s: &Scene, images: &[ImageRef], c: &Collision, hours: Option<[u8; 2]>, distances: &[f32]) -> Vec<u8> {
    let mut w = Writer(Vec::new());
    w.0.extend_from_slice(MODEL_MAGIC);
    w.u32(MODEL_VERSION);
    // Counts fit: each was checked against its limit.
    w.u16(s.vertices.positions.len() as u16);
    w.u16(s.triangles.len() as u16);
    w.u8(s.materials.len() as u8);
    w.u8(images.len() as u8);
    w.u16(c.spheres.len() as u16);
    w.u16(c.boxes.len() as u16);
    w.u16(c.vertices.len() as u16);
    w.u16(c.triangles.len() as u16);
    let [on, off] = hours.unwrap_or([ALL_DAY; 2]);
    w.u8(on);
    w.u8(off);
    w.u8(s.parts.len() as u8);
    w.u8(s.pieces.len() as u8);
    let keys: usize = s.parts.iter().map(|p| p.keys.len()).sum();
    w.u16(keys as u16);
    w.f32(s.seconds);
    w.u8(s.levels.len() as u8);
    w.0.extend_from_slice(&[0; 3]);
    s.vertices.write(&mut w);
    for ((t, material), group) in s.triangles.iter().zip(&s.groups) {
        t.iter().for_each(|&i| w.u16(i));
        w.u8(*material);
        w.u8(*group);
    }
    for m in &s.materials {
        write_material(&mut w, m, 0);
    }
    write_material_names(&mut w, &s.material_names);
    for image in images {
        w.0.extend_from_slice(&image.sha256);
    }
    write_collision(&mut w, c, false);
    let mut first = 0;
    for p in &s.parts {
        p.write(&mut w, first);
        first += p.keys.len() as u16;
    }
    for k in s.parts.iter().flat_map(|p| &p.keys) {
        parts::write_key(&mut w, k);
    }
    for piece in &s.pieces {
        piece.write(&mut w);
    }
    for (level, &distance) in s.levels.iter().zip(distances) {
        w.u16(level.vertices.positions.len() as u16);
        w.u16(level.triangles.len() as u16);
        w.f32(distance);
        level.vertices.write(&mut w);
        for (t, material) in &level.triangles {
            t.iter().for_each(|&i| w.u16(i));
            w.u8(*material);
            w.u8(0);
        }
    }
    w.0
}

/// The material names of a model file, in material order: each NUL-padded to 32 bytes, all zeros for a material
/// without a name a texture can take (docs/protocol/resources.md §Material names).
fn write_material_names(w: &mut Writer, names: &[Option<String>]) {
    for name in names {
        let mut field = [0u8; crate::protocol::TEXTURE_NAME_LEN];
        if let Some(name) = name {
            // Shorter than the field: `material_names` keeps only names material_name_str_ok takes.
            field[..name.len()].copy_from_slice(name.as_bytes());
        }
        w.0.extend_from_slice(&field);
    }
}

/// A material of a model file (docs/protocol/resources.md §Materials); `flags` adds bits past double-sided.
fn write_material(w: &mut Writer, m: &Material, flags: u8) {
    m.color.iter().for_each(|&c| w.f32(c));
    w.f32(m.metallic);
    w.f32(m.roughness);
    w.vec3(m.emissive);
    w.f32(m.cutoff);
    w.u8(m.mode as u8);
    w.u8(flags | if m.double_sided { DOUBLE_SIDED } else { 0 });
    for image in [m.base, m.packed, m.normal, m.emissive_image] {
        w.u8(image.unwrap_or(NO_IMAGE));
    }
    w.0.extend_from_slice(&[0; 2]);
}

/// The collision sections of a model file: spheres, boxes, vertices, triangles; a vehicle model file carries the
/// `pieces` of its spheres and boxes.
fn write_collision(w: &mut Writer, c: &Collision, pieces: bool) {
    for sphere in &c.spheres {
        w.vec3(sphere.center);
        w.f32(sphere.radius);
        w.u8(sphere.surface);
        w.u8(if pieces { sphere.piece } else { 0 });
        w.0.extend_from_slice(&[0; 2]);
    }
    for b in &c.boxes {
        w.vec3(b.min);
        w.vec3(b.max);
        w.u8(b.surface);
        w.u8(if pieces { b.piece } else { 0 });
        w.0.extend_from_slice(&[0; 2]);
    }
    for v in &c.vertices {
        w.vec3(*v);
    }
    for (t, surface) in &c.triangles {
        t.iter().for_each(|&i| w.u16(i));
        w.u8(*surface);
        w.u8(0);
    }
}

// ---- glTF ----

struct Glb<'a> {
    json: Value,
    bin: &'a [u8],
}

/// The vertices of a model in game axes: each with its texture coordinate, unit normal and tangent, whose w (±1) is the
/// sign of the bitangent `cross(normal, tangent) * w`, which runs toward the top row of an image.
#[derive(Default)]
struct Vertices {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    normals: Vec<[f32; 3]>,
    tangents: Vec<[f32; 4]>,
}

impl Vertices {
    /// The vertices section of a model file.
    fn write(&self, w: &mut Writer) {
        for (((p, uv), n), t) in self
            .positions
            .iter()
            .zip(&self.uvs)
            .zip(&self.normals)
            .zip(&self.tangents)
        {
            w.vec3(*p);
            w.f32(uv[0]);
            w.f32(uv[1]);
            tangents::write_frame(w, *n, *t);
        }
    }
}

/// What `Glb::add_mesh` keeps of a mesh's vertices in the glb's own space for MikkTSpace, which bakers run there.
#[derive(Default)]
struct GlbFrames {
    /// The first vertex of the mesh in its `Vertices`.
    first: usize,
    positions: Vec<[f32; 3]>,
    /// Unit normals.
    normals: Vec<[f32; 3]>,
    /// The triangles whose tangents MikkTSpace computes.
    computed: Vec<usize>,
}

/// The drawn geometry of a glTF scene in game axes, and its collision node when it has one.
struct Scene {
    vertices: Vertices,
    /// a, b, c (counter-clockwise seen from outside), material
    triangles: Vec<([u16; 3], u8)>,
    /// Each triangle's group: 0 intact, 1..=16 the moving part of that number (its vertices in the part's own space),
    /// `pieces::FIRST_GROUP` + i the piece i (its vertices in the piece's own space), BROKEN the broken look.
    groups: Vec<u8>,
    parts: Vec<parts::Part>,
    pieces: Vec<pieces::Piece>,
    /// The length of the moving parts' loop.
    seconds: f32,
    /// How far from the origin the drawn geometry reaches at rest, levels of detail aside.
    reach: f32,
    materials: Vec<Material>,
    material_names: Vec<Option<String>>,
    /// The surface of each material in model order, which a collision of the drawn triangles takes.
    surfaces: Vec<u8>,
    images: Vec<ImageUse>,
    collision: Option<Collision>,
    /// The levels of detail of the intact look, finest first (ADR 0074).
    levels: Vec<Level>,
}

/// A level of detail: a coarser version of the intact look, in the model's materials and space.
#[derive(Default)]
struct Level {
    vertices: Vertices,
    /// a, b, c (counter-clockwise seen from outside), material
    triangles: Vec<([u16; 3], u8)>,
}

/// The level of detail a node or mesh named `lod1` .. `lod3` is; the name may go on after a dot or an underscore, as
/// Blender names a second object `lod1.001`.
pub(crate) fn level_named(v: &Value) -> Option<u8> {
    let rest = v.get("name").and_then(Value::as_str)?.strip_prefix("lod")?;
    let level = match rest.as_bytes().first()? {
        b'1' => 1,
        b'2' => 2,
        b'3' => 3,
        _ => return None,
    };
    (rest.len() == 1 || rest[1..].starts_with(['.', '_'])).then_some(level)
}

/// The level of detail `named` of a node or mesh in `group` under level `level` (0 for none) lies in: a level is the
/// intact look, and a level does not lie in another.
fn within_level(group: u8, level: u8, named: u8) -> Result<u8, String> {
    if group != 0 {
        return Err(format!("lod{named} lies in a moving part, the broken mesh or a piece"));
    }
    if level != 0 && level != named {
        return Err(format!("lod{named} lies in lod{level}"));
    }
    Ok(named)
}

/// The slot of glb material `material` among the model's `materials`, which it joins if new.
fn material_slot(materials: &mut Vec<Option<usize>>, material: Option<usize>) -> Result<u8, String> {
    let at = materials.iter().position(|m| *m == material).unwrap_or_else(|| {
        materials.push(material);
        materials.len() - 1
    });
    if materials.len() > MAX_MATERIALS {
        return Err(format!("the glb uses over {MAX_MATERIALS} materials"));
    }
    Ok(at as u8)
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

/// The inverse of an affine matrix; None for one that flattens space.
fn inverse(m: &Matrix) -> Option<Matrix> {
    let det = determinant3(m);
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let a = |col: usize, row: usize| m[col * 4 + row];
    let mut out = IDENTITY;
    for col in 0..3 {
        for row in 0..3 {
            // The adjugate's (row, col) is the cofactor of (col, row).
            let (r0, r1) = ((col + 1) % 3, (col + 2) % 3);
            let (c0, c1) = ((row + 1) % 3, (row + 2) % 3);
            out[col * 4 + row] = (a(c0, r0) * a(c1, r1) - a(c1, r0) * a(c0, r1)) / det;
        }
    }
    let t = [m[12], m[13], m[14]];
    for row in 0..3 {
        out[12 + row] = -(0..3).map(|k| out[k * 4 + row] * t[k]).sum::<f32>();
    }
    Some(out)
}

/// A normal of the glb's own space turned with `m`: by its cofactor matrix, the inverse transpose scaled by the
/// determinant, so it stays square to a surface scaled unevenly and, with the determinant's sign, points out of a
/// mirrored one. Not of unit length.
fn turn_normal(m: &Matrix, n: [f32; 3]) -> [f32; 3] {
    let col = |c: usize| [m[c * 4], m[c * 4 + 1], m[c * 4 + 2]];
    let cofactor = [
        tangents::cross(col(1), col(2)),
        tangents::cross(col(2), col(0)),
        tangents::cross(col(0), col(1)),
    ];
    let sign = if determinant3(m) < 0.0 { -1.0 } else { 1.0 };
    [0, 1, 2].map(|r| sign * (0..3).map(|k| cofactor[k][r] * n[k]).sum::<f32>())
}

/// A tangent of the glb's own space (w the bitangent sign) turned with `m` to game axes and made square to the turned
/// `normal`; None when `m` flattens it.
fn turn_tangent(m: &Matrix, mirrored: bool, normal: [f32; 3], t: [f32; 4]) -> Option<[f32; 4]> {
    let along = [0, 1, 2].map(|r| (0..3).map(|k| m[k * 4 + r] * t[k]).sum());
    let along = tangents::unit(to_game(along))?;
    // A mirroring transform turns the bitangent around with the faces.
    let sign = if (t[3] < 0.0) != mirrored { -1.0 } else { 1.0 };
    Some(tangents::square(normal, [along[0], along[1], along[2], sign]))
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

    /// The names of the glb materials `used`, in that order; None for glTF's default material, an unnamed one and one
    /// whose name an entity texture cannot take (`material_name_str_ok`).
    fn material_names(&self, used: &[Option<usize>]) -> Vec<Option<String>> {
        used.iter()
            .map(|m| {
                let material = self.list("materials").get((*m)?)?;
                let name = material.get("name").and_then(Value::as_str)?;
                crate::protocol::material_name_str_ok(name).then(|| name.to_string())
            })
            .collect()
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

    /// The surface of each glb material by `surfaces` (glb material name to surface), the default surface for a
    /// material it leaves out; a name no glb material has is refused.
    fn material_surfaces(&self, surfaces: &BTreeMap<String, u8>) -> Result<Vec<u8>, String> {
        let names: Vec<Option<&str>> = self
            .list("materials")
            .iter()
            .map(|m| m.get("name").and_then(Value::as_str))
            .collect();
        if let Some(missing) = surfaces.keys().find(|k| !names.contains(&Some(k.as_str()))) {
            return Err(format!(
                "surfaces name material '{missing}', which the glb does not have"
            ));
        }
        Ok(names
            .iter()
            .map(|n| n.and_then(|n| surfaces.get(n)).copied().unwrap_or(surfaces::DEFAULT))
            .collect())
    }

    /// The scene; `surfaces` holds the surface of each glb material (`material_surfaces`).
    fn scene(&self, surfaces: &[u8]) -> Result<Scene, String> {
        let surface_of = |material: Option<usize>| {
            material
                .and_then(|i| surfaces.get(i))
                .copied()
                .unwrap_or(surfaces::DEFAULT)
        };
        let scene_index = index(&self.json, "scene").unwrap_or(0);
        let roots: Vec<usize> = self
            .get("scenes", scene_index, "scene")?
            .get("nodes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_u64().map(|i| i as usize)).collect())
            .unwrap_or_default();
        let mut motion = self.motion()?;
        let mut scene = Scene {
            vertices: Vertices::default(),
            triangles: Vec::new(),
            groups: Vec::new(),
            parts: Vec::new(),
            pieces: Vec::new(),
            seconds: motion.seconds,
            reach: 0.0,
            materials: Vec::new(),
            material_names: Vec::new(),
            surfaces: Vec::new(),
            images: Vec::new(),
            collision: None,
            levels: (0..MAX_LEVELS).map(|_| Level::default()).collect(),
        };
        let mut materials: Vec<Option<usize>> = Vec::new();
        // Node, its parent's world matrix, depth, the group its triangles fall in, what takes the world to the group's
        // own space (a moving part's or a piece's; the model's for the others), whether its parent is a pieces node and
        // the level of detail it lies in (0 for none).
        let mut stack: Vec<(usize, Matrix, usize, u8, Matrix, bool, u8)> = roots
            .into_iter()
            .map(|n| (n, IDENTITY, 0, 0, IDENTITY, false, 0))
            .collect();
        let mut visited = 0;
        let named = |v: &Value, name: &str| v.get("name").and_then(Value::as_str) == Some(name);
        while let Some((n, parent, depth, mut group, mut frame, piece, mut level)) = stack.pop() {
            visited += 1;
            if depth > 64 || visited > 4096 {
                return Err(bad("the glb's node tree is too deep or too large"));
            }
            let node = self.get("nodes", n, "node")?;
            let world = mul(&parent, &node_matrix(node)?);
            if piece {
                if scene.pieces.len() == pieces::MAX_PIECES {
                    return Err(format!("the glb has over {} pieces", pieces::MAX_PIECES));
                }
                let (p, own) = pieces::Piece::new(n, &world)?;
                scene.pieces.push(p);
                // Up to MAX_PIECES: the groups stay below BROKEN.
                group = pieces::FIRST_GROUP + (scene.pieces.len() - 1) as u8;
                frame = own;
            }
            if let Some(keys) = motion.nodes.remove(&n) {
                if group != 0 || level != 0 {
                    return Err(format!(
                        "node {n} moves inside another moving node, the broken mesh, a piece or a level of detail, \
                         which is not supported"
                    ));
                }
                scene.parts.push(parts::Part::new(self, n, &parent, keys)?);
                // Up to MAX_PARTS: the animation moves no more nodes.
                group = scene.parts.len() as u8;
                frame = inverse(&world).ok_or_else(|| format!("moving node {n} is scaled to nothing"))?;
            }
            if named(node, "broken") {
                if (group != 0 && group != BROKEN) || level != 0 {
                    return Err(bad(
                        "the broken mesh lies in a moving part, a piece or a level of detail",
                    ));
                }
                group = BROKEN;
            }
            if let Some(l) = level_named(node) {
                level = within_level(group, level, l)?;
            }
            let pieces_node = named(node, "pieces");
            if pieces_node && (group != 0 || level != 0) {
                return Err(bad(
                    "the pieces lie in a moving part, the broken mesh, another piece or a level of detail",
                ));
            }
            if pieces_node && node.get("mesh").is_some() {
                return Err(bad(
                    "the pieces node draws a mesh of its own: put each piece in a node under it",
                ));
            }
            if let Some(children) = node.get("children").and_then(Value::as_array) {
                for c in children.iter().filter_map(Value::as_u64) {
                    stack.push((c as usize, world, depth + 1, group, frame, pieces_node, level));
                }
            }
            let Some(mesh_index) = index(node, "mesh") else {
                continue;
            };
            let mesh = self.get("meshes", mesh_index, "mesh")?;
            if named(node, "collision") || named(mesh, "collision") {
                if group != 0 || level != 0 {
                    return Err(bad(
                        "the collision mesh lies in a moving part, the broken mesh, a piece or a level of detail",
                    ));
                }
                if scene.collision.is_some() {
                    return Err(bad("the glb has more than one collision mesh"));
                }
                let mut c = Collision::default();
                let mut vertices = Vertices::default();
                let mut tris = Vec::new();
                self.add_mesh(mesh, &world, &mut vertices, false, &mut tris, |m| Ok(surface_of(m)))?;
                c.vertices = vertices.positions;
                c.triangles = tris.into_iter().map(|(t, s)| (collision_winding(t), s)).collect();
                scene.collision = Some(c);
                continue;
            }
            let mesh_group = if named(mesh, "broken") {
                if (group != 0 && group != BROKEN) || level != 0 {
                    return Err(bad(
                        "the broken mesh lies in a moving part, a piece or a level of detail",
                    ));
                }
                BROKEN
            } else {
                group
            };
            if let Some(l) = level_named(mesh) {
                level = within_level(mesh_group, level, l)?;
            }
            if level != 0 {
                // A level is the intact look again, in the model's space.
                let Level { vertices, triangles } = &mut scene.levels[usize::from(level) - 1];
                let first_vertex = vertices.positions.len();
                self.add_mesh(mesh, &world, vertices, true, triangles, |m| {
                    material_slot(&mut materials, m)
                })
                .map_err(|e| format!("lod{level}: {e}"))?;
                // A level is presentation only: it does not widen the reach the server's hit checks use.
                if !vertices.positions[first_vertex..].iter().all(|p| within_extent(*p)) {
                    return Err(format!("lod{level} reaches past {MAX_EXTENT} m from the origin"));
                }
                continue;
            }
            let mut vertices = std::mem::take(&mut scene.vertices);
            let mut triangles = std::mem::take(&mut scene.triangles);
            let first_vertex = vertices.positions.len();
            self.add_mesh(mesh, &mul(&frame, &world), &mut vertices, true, &mut triangles, |m| {
                material_slot(&mut materials, m)
            })?;
            // Where the part's vertices stand at rest: its own space placed by its rest pose.
            let rest = match mesh_group {
                0 | BROKEN => IDENTITY,
                piece if piece >= pieces::FIRST_GROUP => scene.pieces[usize::from(piece - pieces::FIRST_GROUP)].rest,
                part => scene.parts[usize::from(part) - 1].rest,
            };
            for p in &vertices.positions[first_vertex..] {
                let at_rest = transform(&rest, *p);
                if !within_extent(at_rest) {
                    return Err(format!("the mesh reaches past {MAX_EXTENT} m from the origin"));
                }
                scene.reach = scene.reach.max(length(at_rest));
            }
            scene.groups.resize(triangles.len(), mesh_group);
            scene.vertices = vertices;
            scene.triangles = triangles;
        }
        if let Some(&n) = motion.nodes.keys().next() {
            return Err(format!("the animation moves node {n}, which the scene does not draw"));
        }
        // The game draws an object by a mesh that stands still; parts, pieces and the broken look come with it.
        if !scene.groups.contains(&0) {
            return Err(bad(
                "the glb has no triangles to draw that stand still, outside the broken mesh, the moving parts and the                  pieces",
            ));
        }
        for (i, part) in scene.parts.iter().enumerate() {
            if !scene.groups.contains(&(i as u8 + 1)) {
                return Err(format!("moving node {} draws no triangles", part.node));
            }
        }
        for (i, piece) in scene.pieces.iter().enumerate() {
            if !scene.groups.contains(&(pieces::FIRST_GROUP + i as u8)) {
                return Err(format!("piece node {} draws no triangles", piece.node));
            }
        }
        let intact = scene.groups.iter().filter(|g| **g == 0).count();
        let triangles: Vec<usize> = scene.levels.iter().map(|l| l.triangles.len()).collect();
        let count = level_count(intact, &triangles)?;
        scene.levels.truncate(count);
        if !scene.vertices.positions.iter().all(|p| within_extent(*p)) {
            return Err(format!("the mesh reaches past {MAX_EXTENT} m from the origin"));
        }
        let looks = self.materials(&materials, false)?;
        (scene.materials, scene.images) = (looks.materials, looks.images);
        scene.material_names = self.material_names(&materials);
        scene.surfaces = materials.iter().map(|m| surface_of(*m)).collect();
        Ok(scene)
    }

    /// The materials of the model, glb material indices in model order (`None` for glTF's default), with the images
    /// they use. `opaque`: clients draw every material opaque (ped models), so a translucent one keeps its
    /// metallic-roughness image and color images lose their alpha. The image budget is checked by the image headers,
    /// before any image is read: each way an image is sampled is an image file of its own and counts.
    fn materials(&self, used: &[Option<usize>], opaque: bool) -> Result<Looks, String> {
        let mut images: Vec<ImageUse> = Vec::new();
        let mut materials = Vec::with_capacity(used.len());
        for &material in used {
            materials.push(self.material(material, opaque, &mut images)?);
        }
        let mut bytes = 0;
        for image in &images {
            let (_, w, h) = self.image_source(image.source)?;
            bytes += images::data_bytes(w, h);
            if bytes > MAX_MODEL_IMAGE_BYTES {
                return Err(format!(
                    "the glb's images come to over {MAX_MODEL_IMAGE_BYTES} bytes of image data together"
                ));
            }
        }
        Ok(Looks { materials, images })
    }

    /// The image files of `uses`, compiled into `compiler`. Every image is read whole, so a broken one fails here; a
    /// packed image is made from the metallic-roughness one: metallic (blue) to red, roughness stays green, specular
    /// level 1 in blue.
    fn images(&self, uses: &[ImageUse], compiler: &mut ImageCompiler) -> Result<Vec<ImageRef>, String> {
        let mut out = Vec::with_capacity(uses.len());
        for used in uses {
            let (mut pixels, w, h) = self.decoded(used.source)?;
            if used.kind == ImageKind::Data {
                for p in pixels.as_chunks_mut::<4>().0 {
                    *p = [p[2], p[1], 255, 255];
                }
            }
            out.push(compiler.compile_pixels(&pixels, w, h, used.kind)?);
        }
        Ok(out)
    }

    /// Adds the triangles of every primitive of `mesh`, placed by `world` and turned to game axes. With `frames` its
    /// vertices take normals and tangents (`frames`); without, only positions and texture coordinates.
    fn add_mesh(
        &self,
        mesh: &Value,
        world: &Matrix,
        out: &mut Vertices,
        frames: bool,
        triangles: &mut Vec<([u16; 3], u8)>,
        mut material_of: impl FnMut(Option<usize>) -> Result<u8, String>,
    ) -> Result<(), String> {
        // A mirroring transform turns the faces inside out; swapping two corners turns them back.
        let mirrored = determinant3(world) < 0.0;
        let first_triangle = triangles.len();
        let mut glb_frames = GlbFrames {
            first: out.positions.len(),
            ..GlbFrames::default()
        };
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
            let base = out.positions.len();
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
                let p = [p[0] as f32, p[1] as f32, p[2] as f32];
                out.positions.push(to_game(transform(world, p)));
                out.uvs
                    .push(uv.as_ref().map_or([0.0, 0.0], |uv| [uv[i][0] as f32, uv[i][1] as f32]));
                if frames {
                    glb_frames.positions.push(p);
                }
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
            if triangles.len() + corners.len() / 3 > MAX_TRIANGLES {
                return Err(format!("the mesh has over {MAX_TRIANGLES} triangles"));
            }
            let material = material_of(index(p, "material"))?;
            let tris: Vec<[u16; 3]> = corners
                .chunks(3)
                .map(|t| [t[0], t[1], t[2]].map(|c| (base + c) as u16))
                .collect();
            if frames && !self.add_frames(attributes, world, mirrored, base, out, &mut glb_frames, &tris)? {
                glb_frames
                    .computed
                    .extend(triangles.len()..triangles.len() + tris.len());
            }
            triangles.extend(tris.into_iter().map(|t| (t, material)));
        }
        if !glb_frames.computed.is_empty() {
            Self::add_mikk_tangents(world, mirrored, out, &glb_frames, triangles)?;
        }
        if mirrored {
            for (t, _) in &mut triangles[first_triangle..] {
                t.swap(1, 2);
            }
        }
        Ok(())
    }

    /// The normals of the vertices `out` holds from `base` on, which `triangles` draw (wound in the glb's own space),
    /// and their tangents when the glb has them. The glb's own normals turn with `world`; a primitive without them, and
    /// a vertex whose normal is no direction, takes the normal of the faces around it. The glb's tangents are taken
    /// only with its normals, as glTF has it. Returns whether the tangents are the glb's; otherwise they are left to
    /// `add_mikk_tangents`.
    #[allow(clippy::too_many_arguments)]
    fn add_frames(
        &self,
        attributes: &Value,
        world: &Matrix,
        mirrored: bool,
        base: usize,
        out: &mut Vertices,
        glb_frames: &mut GlbFrames,
        triangles: &[[u16; 3]],
    ) -> Result<bool, String> {
        let count = out.positions.len() - base;
        let read = |name: &str, kind: &str, width: usize| -> Result<Option<Vec<Vec<f64>>>, String> {
            let Some(i) = index(attributes, name) else {
                return Ok(None);
            };
            let rows = self.accessor(i, kind, width, false)?;
            if rows.len() != count {
                return Err(format!(
                    "a glb primitive has another number of {name} values than of positions"
                ));
            }
            Ok(Some(rows))
        };
        let normals = read("NORMAL", "VEC3", 3)?;
        let tangents = match normals {
            Some(_) => read("TANGENT", "VEC4", 4)?,
            None => None,
        };
        let first = glb_frames.first;
        let faces = tangents::face_normals(
            |i| glb_frames.positions[i - first],
            base..out.positions.len(),
            triangles,
        );
        let mut all_given = normals.is_some();
        for (i, face) in faces.into_iter().enumerate() {
            let given = normals
                .as_ref()
                .and_then(|n| tangents::unit([n[i][0] as f32, n[i][1] as f32, n[i][2] as f32]));
            all_given &= given.is_some();
            let normal = given.unwrap_or(face);
            glb_frames.normals.push(normal);
            // A flattening transform leaves the normal no direction.
            out.normals
                .push(tangents::direction(to_game(turn_normal(world, normal))).unwrap_or([0.0, 0.0, 1.0]));
        }
        let given: Option<Vec<[f32; 4]>> = tangents.filter(|_| all_given).and_then(|t| {
            (0..count)
                .map(|i| {
                    let t = [t[i][0] as f32, t[i][1] as f32, t[i][2] as f32, t[i][3] as f32];
                    (t[3].is_finite() && t[3] != 0.0).then_some(())?;
                    turn_tangent(world, mirrored, out.normals[base + i], t)
                })
                .collect()
        });
        let tangents_given = given.is_some();
        out.tangents.extend(given.unwrap_or_else(|| {
            (base..out.positions.len())
                .map(|i| tangents::square(out.normals[i], [1.0, 0.0, 0.0, 1.0]))
                .collect()
        }));
        Ok(tangents_given)
    }

    /// The MikkTSpace tangents of the triangles `glb_frames.computed` names, computed in the glb's own space over all
    /// of them together, as Blender bakes a mesh across its materials, and turned with `world`. A vertex that takes two
    /// tangents is drawn by a copy of it for the second.
    fn add_mikk_tangents(
        world: &Matrix,
        mirrored: bool,
        out: &mut Vertices,
        glb_frames: &GlbFrames,
        triangles: &mut [([u16; 3], u8)],
    ) -> Result<(), String> {
        let first = glb_frames.first;
        let mut tris: Vec<[u16; 3]> = glb_frames.computed.iter().map(|&k| triangles[k].0).collect();
        let corners = tangents::corner_tangents(
            |i| {
                (
                    glb_frames.positions[i - first],
                    glb_frames.normals[i - first],
                    out.uvs[i],
                )
            },
            &tris,
        )?;
        let corners: Vec<[f32; 4]> = corners
            .into_iter()
            .zip(tris.iter().flatten())
            .map(|(t, &v)| {
                let normal = out.normals[usize::from(v)];
                turn_tangent(world, mirrored, normal, t)
                    .unwrap_or_else(|| tangents::square(normal, [1.0, 0.0, 0.0, 1.0]))
            })
            .collect();
        tangents::place_tangents(&mut tris, &corners, |v, tangent, first| {
            let v = usize::from(v);
            if first {
                out.tangents[v] = tangent;
                return Ok(v as u16);
            }
            if out.positions.len() == MAX_VERTICES {
                return Err(format!("the mesh has over {MAX_VERTICES} vertices"));
            }
            out.positions.push(out.positions[v]);
            out.uvs.push(out.uvs[v]);
            out.normals.push(out.normals[v]);
            out.tangents.push(tangent);
            // Below MAX_VERTICES.
            Ok((out.positions.len() - 1) as u16)
        })?;
        for (&k, t) in glb_frames.computed.iter().zip(tris) {
            triangles[k].0 = t;
        }
        Ok(())
    }

    fn material(&self, i: Option<usize>, opaque: bool, images: &mut Vec<ImageUse>) -> Result<Material, String> {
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
        let color_kind = if opaque { ImageKind::Opaque } else { ImageKind::Color };
        let base = self.texture(pbr.and_then(|p| p.get("baseColorTexture")), color_kind, images)?;
        // Clients draw a translucent material that does not emit by its factors alone: its image is checked but not sent.
        let metallic_roughness = pbr.and_then(|p| p.get("metallicRoughnessTexture"));
        let packed = if !opaque && mode == AlphaMode::Blend && emissive.iter().all(|c| *c == 0.0) {
            if let Some(source) = self.texture_source(metallic_roughness)? {
                self.decoded(source)?;
            }
            None
        } else {
            self.texture(metallic_roughness, ImageKind::Data, images)?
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
            normal: self.texture(m.get("normalTexture"), ImageKind::Normal, images)?,
            emissive_image: self.texture(m.get("emissiveTexture"), ImageKind::Color, images)?,
        })
    }

    /// The model image a texture reference names, added to `images` once for each way it is used.
    fn texture(&self, t: Option<&Value>, kind: ImageKind, images: &mut Vec<ImageUse>) -> Result<Option<u8>, String> {
        let Some(source) = self.texture_source(t)? else {
            return Ok(None);
        };
        let image = ImageUse { source, kind };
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
        let (w, h) = checked_image_size(bytes, GLB_IMAGE)?;
        Ok((bytes, w, h))
    }

    /// The pixels of image `i` of the glb with its size, read whole.
    fn decoded(&self, i: usize) -> Result<(Vec<u8>, u32, u32), String> {
        decode_image(self.image_source(i)?.0, GLB_IMAGE)
    }
}

const GLB_IMAGE: &str = "a glb image";

/// The glTF extensions a model may require: the ones the compiler reads.
const SUPPORTED_EXTENSIONS: &[&str] = &["KHR_materials_emissive_strength"];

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
/// A surface a collision file names, refused past the game's surfaces.
fn col_surface(number: u8) -> Result<u8, String> {
    if surfaces::surface_ok(number) {
        Ok(number)
    } else {
        Err(format!(
            "the collision file names surface {number}, which the game does not have"
        ))
    }
}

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
            surface: col_surface(b[s + 16])?,
            piece: vehicle::piece_or_none(b[s + 17]),
        });
    }
    let at = in_model(offset(COL_BOXES)?, boxes * 28)?;
    for i in 0..boxes {
        let s = at + i * 28;
        c.boxes.push(Box3 {
            min: [f32_at(s)?, f32_at(s + 4)?, f32_at(s + 8)?],
            max: [f32_at(s + 12)?, f32_at(s + 16)?, f32_at(s + 20)?],
            surface: col_surface(b[s + 24])?,
            piece: vehicle::piece_or_none(b[s + 25]),
        });
    }
    if faces > 0 {
        let at = in_model(offset(COL_FACES)?, faces * 8)?;
        let mut top = 0;
        for i in 0..faces {
            let s = at + i * 8;
            let t = [u16_at(s)?, u16_at(s + 2)?, u16_at(s + 4)?];
            top = top.max(t.iter().copied().max().unwrap_or(0));
            c.triangles.push((t, col_surface(b[s + 6])?));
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

/// A glb of one square of 2 m whose material `material` draws the image `png` as its color, for tests of what uses
/// models.
#[cfg(test)]
pub(crate) fn textured_glb(material: &str, png: &[u8]) -> Vec<u8> {
    tests::glb_with(
        &format!(r#"{{"name":"{material}","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}}"#),
        &[png],
    )
}

#[cfg(test)]
mod tests {
    use super::images::{PNG_SIGNATURE, encode_png, image_size};
    use super::*;

    /// A vertex of a model file: position, texture coordinate, normal and tangent.
    pub(super) const VERTEX: usize = 34;
    /// The header of a model file.
    const HEADER: usize = 36;

    /// `super::compile` with images compiled and dropped.
    fn compile(mesh: &[u8], collision: Option<&[u8]>, hours: Option<[u8; 2]>) -> Result<CompiledModel, String> {
        super::compile(
            mesh,
            collision,
            hours,
            &BTreeMap::new(),
            None,
            &mut ImageCompiler::default(),
        )
    }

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

    fn read_u32(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    fn read_u16(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }

    #[test]
    fn a_quad_compiles_to_game_axes_with_its_material_and_collides_as_drawn() {
        let model = compile(&glb(&quad_json("", r#","material":0"#), &quad_bin()), None, None).unwrap();
        let b = &model.bytes;
        assert_eq!(&b[..4], b"DLMM");
        assert_eq!(read_u16(b, 8), 4, "vertices");
        assert_eq!(read_u16(b, 10), 2, "triangles");
        assert_eq!(b[12], 1, "materials");
        assert_eq!(b[13], 0, "images");
        assert_eq!(read_u16(b, 18), 4, "collision vertices");
        assert_eq!(read_u16(b, 20), 2, "collision triangles");
        // glTF (-1, 0, 1) is game (-1, -1, 0): +Z toward the viewer is -Y in the game.
        let first = [HEADER, HEADER + 4, HEADER + 8].map(|at| f32::from_le_bytes(b[at..at + 4].try_into().unwrap()));
        assert_eq!(first, [-1.0, -1.0, 0.0]);
        assert!((model.reach - 2f32.sqrt()).abs() < 1e-5);
    }

    #[test]
    fn a_collision_node_is_not_drawn() {
        let json = quad_json(r#","name":"collision""#, "");
        let err = compile(&glb(&json, &quad_bin()), None, None).unwrap_err();
        assert!(err.contains("no triangles to draw"), "{err}");
    }

    #[test]
    fn a_mesh_too_far_from_the_origin_is_refused() {
        let mut json = quad_json("", "");
        json = json.replace(r#""mesh":0"#, r#""mesh":0,"translation":[300,0,0]"#);
        let err = compile(&glb(&json, &quad_bin()), None, None).unwrap_err();
        assert!(err.contains("reaches past"), "{err}");
    }

    #[test]
    fn a_mirrored_node_keeps_its_faces_outside() {
        let plain = compile(&glb(&quad_json("", ""), &quad_bin()), None, None).unwrap();
        let json = quad_json("", "").replace(r#""mesh":0"#, r#""mesh":0,"scale":[-1,1,1]"#);
        let mirrored = compile(&glb(&json, &quad_bin()), None, None).unwrap();
        let tri = |b: &[u8]| {
            let at = HEADER + 4 * VERTEX;
            [read_u16(b, at), read_u16(b, at + 2), read_u16(b, at + 4)]
        };
        assert_eq!(tri(&plain.bytes), [0, 1, 2]);
        assert_eq!(tri(&mirrored.bytes), [0, 2, 1]);
    }

    /// The quad of `quad_json` with texture coordinates U along glTF +X and V along +Z, normals up and tangents along
    /// glTF -Z with bitangent sign -1; `attributes` names the ones the primitive has besides its positions.
    fn framed_quad(attributes: &str, node: &str) -> Vec<u8> {
        let mut bin = quad_bin();
        for uv in [[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]] {
            uv.iter().for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        for _ in 0..4 {
            [0.0f32, 1.0, 0.0]
                .iter()
                .for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        for _ in 0..4 {
            [0.0f32, 0.0, -1.0, -1.0]
                .iter()
                .for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0{node}}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0{attributes}}},"indices":1}}]}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}},
                         {{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},
                         {{"bufferView":3,"componentType":5126,"count":4,"type":"VEC3"}},
                         {{"bufferView":4,"componentType":5126,"count":4,"type":"VEC4"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":12}},
                           {{"buffer":0,"byteOffset":60,"byteLength":32}},{{"buffer":0,"byteOffset":92,"byteLength":48}},
                           {{"buffer":0,"byteOffset":140,"byteLength":64}}],
            "buffers":[{{"byteLength":204}}]}}"#
        );
        glb(&json, &bin)
    }

    /// The vertices of a model file and the normal and tangent of each, as snorm16.
    fn frames(b: &[u8]) -> Vec<[i16; 7]> {
        (0..usize::from(read_u16(b, 8)))
            .map(|v| std::array::from_fn(|k| read_u16(b, HEADER + v * VERTEX + 20 + 2 * k) as i16))
            .collect()
    }

    #[test]
    fn the_normals_and_tangents_of_the_glb_turn_with_the_model() {
        const UVS: &str = r#","TEXCOORD_0":2"#;
        let b = compile(
            &framed_quad(r#","TEXCOORD_0":2,"NORMAL":3,"TANGENT":4"#, ""),
            None,
            None,
        )
        .unwrap()
        .bytes;
        // glTF up is the game's +Z and glTF -Z the game's +Y.
        assert_eq!(frames(&b), vec![[0, 0, 32767, 0, 32767, 0, -32767]; 4]);
        // A mirroring node turns the bitangent around with the faces.
        let json_node = r#","scale":[-1,1,1]"#;
        let b = compile(
            &framed_quad(r#","TEXCOORD_0":2,"NORMAL":3,"TANGENT":4"#, json_node),
            None,
            None,
        )
        .unwrap()
        .bytes;
        assert_eq!(frames(&b), vec![[0, 0, 32767, 0, 32767, 0, 32767]; 4]);
        // Without tangents MikkTSpace's: along U (the game's +X), the bitangent toward V = 0 (the game's +Y).
        let mikk = vec![[0, 0, 32767, 32767, 0, 0, 32767]; 4];
        let b = compile(&framed_quad(r#","TEXCOORD_0":2,"NORMAL":3"#, ""), None, None)
            .unwrap()
            .bytes;
        assert_eq!(frames(&b), mikk);
        // Without normals glTF takes no tangents: the faces' normal and MikkTSpace's tangents.
        let b = compile(&framed_quad(&format!("{UVS},\"TANGENT\":4"), ""), None, None)
            .unwrap()
            .bytes;
        assert_eq!(frames(&b), mikk);
    }

    #[test]
    fn a_vertex_a_mirrored_half_shares_is_drawn_twice() {
        // The quad's second triangle mirrored in U: its corners 0 and 2, on the mirror line, take a second tangent.
        let mut bin = quad_bin();
        for uv in [[0.0f32, 1.0], [1.0, 1.0], [0.0, 0.0], [1.0, 0.0]] {
            uv.iter().for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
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
                r#"{"buffer":0,"byteOffset":48,"byteLength":12},{"buffer":0,"byteOffset":60,"byteLength":32}"#,
            )
            .replace(r#""byteLength":60}"#, r#""byteLength":92}"#);
        let b = compile(&glb(&json, &bin), None, None).unwrap().bytes;
        let f = frames(&b);
        assert_eq!(f.len(), 6, "two vertices drawn twice");
        let tri = |t: usize| [0, 2, 4].map(|o| read_u16(&b, HEADER + 6 * VERTEX + t * 8 + o));
        assert_eq!((tri(0), tri(1)), ([0, 1, 2], [4, 5, 3]));
        assert_eq!(f[0][6], -f[4][6], "the copy has the other bitangent sign");
        assert_eq!(f[2][6], -f[5][6]);
    }

    /// A primitive of `mesh_glb`: glTF axes, its indices counting from its own first vertex.
    struct Primitive {
        positions: Vec<[f32; 3]>,
        uvs: Vec<[f32; 2]>,
        normals: Vec<[f32; 3]>,
        tangents: Option<Vec<[f32; 4]>>,
        indices: Vec<u16>,
        material: usize,
    }

    /// A glb of one node, `node` its JSON after the mesh, drawing `primitives` with two plain materials.
    fn mesh_glb(primitives: &[Primitive], node: &str) -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        let (mut views, mut accessors, mut prims) = (Vec::new(), Vec::new(), Vec::new());
        // Adds an accessor of `count` rows of `kind` on a view of `bytes`; returns its index.
        let mut add = |bytes: Vec<u8>, component: u32, kind: &str, count: usize| {
            views.push(format!(
                r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
                bin.len(),
                bytes.len()
            ));
            bin.extend_from_slice(&bytes);
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            accessors.push(format!(
                r#"{{"bufferView":{},"componentType":{component},"count":{count},"type":"{kind}"}}"#,
                views.len() - 1
            ));
            accessors.len() - 1
        };
        let floats = |v: Vec<f32>| -> Vec<u8> { v.iter().flat_map(|c| c.to_le_bytes()).collect() };
        for p in primitives {
            let n = p.positions.len();
            let position = add(floats(p.positions.concat()), 5126, "VEC3", n);
            let uv = add(floats(p.uvs.concat()), 5126, "VEC2", n);
            let normal = add(floats(p.normals.concat()), 5126, "VEC3", n);
            let tangent = p
                .tangents
                .as_ref()
                .map(|t| format!(r#","TANGENT":{}"#, add(floats(t.concat()), 5126, "VEC4", n)))
                .unwrap_or_default();
            let bytes = p.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
            let indices = add(bytes, 5123, "SCALAR", p.indices.len());
            prims.push(format!(
                r#"{{"attributes":{{"POSITION":{position},"TEXCOORD_0":{uv},"NORMAL":{normal}{tangent}}},"indices":{indices},"material":{}}}"#,
                p.material
            ));
        }
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0{node}}}],
            "meshes":[{{"primitives":[{}]}}],"materials":[{{}},{{}}],"accessors":[{}],"bufferViews":[{}],
            "buffers":[{{"byteLength":{}}}]}}"#,
            prims.join(","),
            accessors.join(","),
            views.join(","),
            bin.len()
        );
        glb(&json, &bin)
    }

    /// The quad of `quad_bin` facing up, one corner's texture coordinate moved so its two triangles' tangents differ
    /// and MikkTSpace blends them at the corners they share; `corners` picks the quad's vertices.
    fn skewed_quad(corners: &[usize], indices: Vec<u16>, material: usize) -> Primitive {
        let positions = [
            [-1.0f32, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 0.0, -1.0],
            [-1.0, 0.0, -1.0],
        ];
        let uvs = [[0.0f32, 1.0], [1.0, 0.75], [1.0, 0.0], [0.0, 0.0]];
        Primitive {
            positions: corners.iter().map(|&c| positions[c]).collect(),
            uvs: corners.iter().map(|&c| uvs[c]).collect(),
            normals: vec![[0.0, 1.0, 0.0]; corners.len()],
            tangents: None,
            indices,
            material,
        }
    }

    fn frames_of(glb: &[u8]) -> Vec<[i16; 7]> {
        frames(&compile(glb, None, None).unwrap().bytes)
    }

    #[test]
    fn a_normal_turns_with_a_node_scaled_to_almost_nothing_on_two_axes() {
        let mut quad = skewed_quad(&[0, 1, 2, 3], vec![0, 1, 2, 0, 2, 3], 0);
        quad.normals = vec![[1.0, 0.0, 0.0]; 4];
        // glTF +X is the game's +X.
        let f = frames_of(&mesh_glb(&[quad], r#","scale":[10,5e-7,5e-7]"#));
        assert!(f.iter().all(|f| f[..3] == [32767, 0, 0]), "{f:?}");
    }

    #[test]
    fn mikktspace_runs_across_the_primitives_of_a_mesh() {
        let whole = frames_of(&mesh_glb(&[skewed_quad(&[0, 1, 2, 3], vec![0, 1, 2, 0, 2, 3], 0)], ""));
        let split = frames_of(&mesh_glb(
            &[
                skewed_quad(&[0, 1, 2], vec![0, 1, 2], 0),
                skewed_quad(&[0, 2, 3], vec![0, 1, 2], 1),
            ],
            "",
        ));
        assert_eq!(whole.len(), 4);
        // Each primitive's copy of the shared corners 0 and 2 takes the tangent of the whole quad.
        assert_eq!(split, [0, 1, 2, 0, 2, 3].map(|c| whole[c]));
        let alone = frames_of(&mesh_glb(&[skewed_quad(&[0, 1, 2], vec![0, 1, 2], 0)], ""));
        assert_ne!(
            alone[0], whole[0],
            "a primitive alone does not blend its corners with the other's"
        );
    }

    #[test]
    fn mikktspace_runs_in_the_space_of_the_glb_mesh() {
        const SCALE: &str = r#","scale":[3,1,1]"#;
        let quad = || skewed_quad(&[0, 1, 2, 3], vec![0, 1, 2, 0, 2, 3], 0);
        let scaled = frames_of(&mesh_glb(&[quad()], SCALE));
        // The tangents of the unscaled mesh, back in glTF axes, given to the scaled node turn as computed ones do.
        let given = Primitive {
            tangents: Some(
                frames_of(&mesh_glb(&[quad()], ""))
                    .iter()
                    .map(|f| [f[3], f[5], -f[4], f[6]].map(|c| f32::from(c) / 32767.0))
                    .collect(),
            ),
            ..quad()
        };
        let turned = frames_of(&mesh_glb(&[given], SCALE));
        let close = |a: &[[i16; 7]], b: &[[i16; 7]]| {
            a.len() == b.len()
                && a.iter()
                    .flatten()
                    .zip(b.iter().flatten())
                    .all(|(x, y)| (i32::from(*x) - i32::from(*y)).abs() <= 2)
        };
        assert!(close(&scaled, &turned), "{scaled:?} {turned:?}");
        // The same quad stretched in its vertices, not by its node, blends its triangles' tangents otherwise.
        let mut stretched = quad();
        stretched.positions.iter_mut().for_each(|p| p[0] *= 3.0);
        assert!(!close(&scaled, &frames_of(&mesh_glb(&[stretched], ""))));
    }

    #[test]
    fn broken_files_are_refused_not_read_past() {
        assert!(compile(b"glTF", None, None).is_err());
        let mut file = glb(&quad_json("", ""), &quad_bin());
        let cut = file.len() - 8;
        file.truncate(cut);
        assert!(compile(&file, None, None).is_err());
        let json = quad_json("", "").replace(r#""byteLength":12"#, r#""byteLength":1200"#);
        assert!(compile(&glb(&json, &quad_bin()), None, None).is_err());
        let json = quad_json("", "").replace(r#""count":6"#, r#""count":7"#);
        assert!(compile(&glb(&json, &quad_bin()), None, None).is_err());
    }

    #[test]
    fn an_accessor_longer_than_its_view_is_refused_before_anything_is_held() {
        let json = quad_json("", "").replace(r#""count":4"#, &format!(r#""count":{}"#, usize::MAX / 2));
        let err = compile(&glb(&json, &quad_bin()), None, None).unwrap_err();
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
        let err = compile(&glb(&json, &bin), None, None).unwrap_err();
        assert!(err.contains("texture coordinate"), "{err}");
    }

    pub(super) fn col3(spheres: &[([f32; 3], f32)], boxes: &[([f32; 3], [f32; 3])]) -> Vec<u8> {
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
        let model = compile(&glb(&quad_json("", ""), &quad_bin()), Some(&col), None).unwrap();
        let b = &model.bytes;
        assert_eq!(read_u16(b, 14), 1, "spheres");
        assert_eq!(read_u16(b, 16), 1, "boxes");
        assert_eq!(read_u16(b, 20), 0, "collision triangles");
        assert!((model.reach - 11f32.sqrt()).abs() < 1e-5, "{}", model.reach);
    }

    #[test]
    fn a_col3_file_naming_a_surface_the_game_does_not_have_is_refused() {
        let mut col = col3(&[([0.0, 0.0, 1.0], 1.5)], &[]);
        col[COL_BODY + 16] = surfaces::SURFACES.len() as u8;
        let err = compile(&glb(&quad_json("", ""), &quad_bin()), Some(&col), None).unwrap_err();
        assert!(err.contains("names surface 179"), "{err}");
        col[COL_BODY + 16] = 178;
        assert!(compile(&glb(&quad_json("", ""), &quad_bin()), Some(&col), None).is_ok());
    }

    /// A glb of a quad drawn with material "paint" and, with `collision`, a collision node of the same quad in
    /// material "wood".
    fn surfaces_glb(collision: bool) -> Vec<u8> {
        let (roots, node) = if collision {
            ("[0,1]", r#",{"mesh":1,"name":"collision"}"#)
        } else {
            ("[0]", "")
        };
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":{roots}}}],"nodes":[{{"mesh":0}}{node}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":0}}]}},
                      {{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"material":1}}]}}],
            "materials":[{{"name":"paint"}},{{"name":"wood"}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":12}}],
            "buffers":[{{"byteLength":60}}]}}"#
        );
        glb(&json, &quad_bin())
    }

    /// The surfaces of the triangles of the collision `surfaces` gives a glb.
    fn collision_surfaces(mesh: &[u8], surfaces: &[(&str, u8)]) -> Result<Vec<u8>, String> {
        let map = surfaces.iter().map(|(m, s)| (m.to_string(), *s)).collect();
        let gltf = Glb::parse(mesh)?;
        let mut scene = gltf.scene(&gltf.material_surfaces(&map)?)?;
        let c = scene.collision.take().unwrap_or_else(|| intact_collision(&scene));
        Ok(c.triangles.iter().map(|(_, s)| *s).collect())
    }

    #[test]
    fn glb_collision_triangles_take_the_surface_of_their_material() {
        // The drawn triangles collide with the surface of their material; a material left out is the default.
        let drawn = surfaces_glb(false);
        assert_eq!(collision_surfaces(&drawn, &[("paint", 43)]), Ok(vec![43, 43]));
        assert_eq!(collision_surfaces(&drawn, &[("wood", 45)]), Ok(vec![0, 0]));
        assert_eq!(collision_surfaces(&drawn, &[]), Ok(vec![0, 0]));
        // A collision node's triangles take the surface of their own material, not the drawn one's.
        let node = surfaces_glb(true);
        assert_eq!(
            collision_surfaces(&node, &[("paint", 43), ("wood", 45)]),
            Ok(vec![45, 45])
        );
        assert_eq!(collision_surfaces(&node, &[("paint", 43)]), Ok(vec![0, 0]));
        // The model file carries them: without parts or pieces it ends with the collision triangles, each a, b, c, the
        // surface and a pad byte.
        let model = super::compile(
            &drawn,
            None,
            None,
            &BTreeMap::from([("paint".to_string(), 43)]),
            None,
            &mut ImageCompiler::default(),
        )
        .unwrap();
        let b = &model.bytes;
        assert_eq!((b[b.len() - 2], b[b.len() - 10]), (43, 43));
    }

    #[test]
    fn glb_collision_triangles_face_outward_as_the_game_takes_their_normal() {
        // The quad faces up; the game's normal of a collision face is (c - a) x (b - a).
        for collision in [false, true] {
            let mesh = surfaces_glb(collision);
            let gltf = Glb::parse(&mesh).unwrap();
            let mut scene = gltf.scene(&gltf.material_surfaces(&BTreeMap::new()).unwrap()).unwrap();
            let c = scene.collision.take().unwrap_or_else(|| intact_collision(&scene));
            for ([a, b, cc], _) in &c.triangles {
                let p = |i: &u16| c.vertices[usize::from(*i)];
                let (a, b, cc) = (p(a), p(b), p(cc));
                let ca = [cc[0] - a[0], cc[1] - a[1], cc[2] - a[2]];
                let ba = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let up = ca[0] * ba[1] - ca[1] * ba[0];
                assert!(up > 0.0, "collision {collision}: normal z {up}");
            }
        }
    }

    #[test]
    fn surfaces_of_a_material_the_glb_does_not_have_are_refused() {
        let err = collision_surfaces(&surfaces_glb(false), &[("steel", 51)]).unwrap_err();
        assert_eq!(err, "surfaces name material 'steel', which the glb does not have");
    }

    #[test]
    fn a_col3_file_past_the_limits_is_refused() {
        let far = col3(&[([255.0, 0.0, 0.0], 2.0)], &[]);
        assert!(compile(&glb(&quad_json("", ""), &quad_bin()), Some(&far), None).is_err());
        let mut cut = col3(&[([0.0; 3], 1.0)], &[]);
        let len = cut.len();
        cut.truncate(len - 4);
        assert!(compile(&glb(&quad_json("", ""), &quad_bin()), Some(&cut), None).is_err());
        let empty = col3(&[], &[]);
        assert!(compile(&glb(&quad_json("", ""), &quad_bin()), Some(&empty), None).is_err());
        let inside_out = col3(&[([0.0; 3], -0.1)], &[]);
        let err = compile(&glb(&quad_json("", ""), &quad_bin()), Some(&inside_out), None).unwrap_err();
        assert!(err.contains("radius below 0"), "{err}");
    }

    /// A quad glb with `material` (a JSON object) and `images` embedded; texture `i` shows image `i`.
    pub(super) fn glb_with(material: &str, images: &[&[u8]]) -> Vec<u8> {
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

    #[test]
    fn a_material_s_name_follows_the_materials_and_one_a_texture_cannot_take_is_none() {
        let named = |name: &str| {
            let material = format!(r#"{{"name":"{name}","pbrMetallicRoughness":{{"baseColorFactor":[1,0,0,1]}}}}"#);
            let model = compile(&glb_with(&material, &[]), None, None).unwrap();
            let at = QUAD_MATERIAL + 48;
            (
                model.material_names,
                model.bytes[at..at + crate::protocol::TEXTURE_NAME_LEN].to_vec(),
            )
        };
        let (names, field) = named("Seats");
        assert_eq!(names, [Some("Seats".to_string())]);
        assert_eq!(&field[..5], b"Seats");
        assert!(field[5..].iter().all(|&b| b == 0));
        // The glb's JSON escapes a tab as \t.
        for unusable in [
            "x".repeat(crate::protocol::TEXTURE_NAME_LEN),
            r"tab\there".to_string(),
            String::new(),
        ] {
            let (names, field) = named(&unusable);
            assert_eq!(names, [None], "{unusable:?}");
            assert!(field.iter().all(|&b| b == 0));
        }
    }

    /// The material entry of a quad's model file: after the header, 4 vertices and 2 triangles.
    const QUAD_MATERIAL: usize = HEADER + 4 * VERTEX + 2 * 8;
    /// A material of a model file with its name, which follows the materials.
    const MATERIAL: usize = 48 + crate::protocol::TEXTURE_NAME_LEN;

    fn read_f32(b: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn a_material_brings_its_metal_roughness_emission_and_alpha() {
        let material = r#"{"pbrMetallicRoughness":{"baseColorFactor":[1,1,1,0.5],"metallicFactor":0.25,
            "roughnessFactor":0.75},"emissiveFactor":[1,0.5,0],
            "extensions":{"KHR_materials_emissive_strength":{"emissiveStrength":4}},
            "alphaMode":"MASK","alphaCutoff":0.25,"doubleSided":true}"#;
        let b = compile(&glb_with(material, &[]), None, None).unwrap().bytes;
        let m = QUAD_MATERIAL;
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 9, "version");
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
            None,
        )
        .unwrap()
        .bytes;
        assert_eq!((read_f32(&b, m + 16), read_f32(&b, m + 20)), (1.0, 1.0));
        assert_eq!((b[m + 40], b[m + 41]), (AlphaMode::Opaque as u8, 0));
    }

    /// The image file a model file names as its image `i`, `materials` materials in.
    fn image_file<'a>(b: &[u8], materials: usize, i: usize, compiler: &'a ImageCompiler) -> &'a [u8] {
        let at = QUAD_MATERIAL + materials * MATERIAL + i * 32;
        compiler.file(b[at..at + 32].try_into().unwrap()).expect("compiled")
    }

    #[test]
    fn each_way_an_image_is_sampled_is_an_image_file_of_its_kind() {
        let source = encode_png(2, 1, &[10, 20, 30, 255, 40, 50, 60, 255]);
        let material = r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0},
            "metallicRoughnessTexture":{"index":0}},"normalTexture":{"index":0}}"#;
        let mut compiler = ImageCompiler::default();
        let b = super::compile(
            &glb_with(material, &[&source]),
            None,
            None,
            &BTreeMap::new(),
            None,
            &mut compiler,
        )
        .unwrap()
        .bytes;
        assert_eq!(b[13], 3, "color, packed and normal");
        let m = QUAD_MATERIAL;
        assert_eq!(
            &b[m + 42..m + 46],
            &[0, 1, 2, NO_IMAGE],
            "base, packed, normal, emissive"
        );
        // Format and color space: BC7 sRGB, BC7 linear, BC5.
        let kinds: Vec<(u8, u8)> = (0..3)
            .map(|i| image_file(&b, 1, i, &compiler))
            .map(|f| (f[8], f[9]))
            .collect();
        assert_eq!(kinds, [(1, 1), (1, 0), (2, 0)]);
        // Collision built from the mesh follows the images: 4 vertices and 2 triangles.
        assert_eq!(
            b.len(),
            m + MATERIAL + 3 * 32 + 4 * 12 + 2 * 8,
            "the images are not in the model file"
        );
        // Metallic (blue) to red, roughness stays green, specular level 1 in blue.
        let packed = ImageCompiler::default()
            .compile_pixels(&[30, 20, 255, 255, 60, 50, 255, 255], 2, 1, ImageKind::Data)
            .unwrap();
        assert_eq!(&b[m + MATERIAL + 32..m + MATERIAL + 64], &packed.sha256);
    }

    #[test]
    fn a_16_bit_png_and_a_jpeg_compile_by_their_pixels() {
        let mut source = Vec::new();
        let mut encoder = png::Encoder::new(&mut source, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Sixteen);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC]).unwrap();
        writer.finish().unwrap();
        let material = r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}"#;
        let b = compile(&glb_with(material, &[&source]), None, None).unwrap().bytes;
        let eight = ImageCompiler::default()
            .compile_pixels(&[0x12, 0x56, 0x9A, 255], 1, 1, ImageKind::Color)
            .unwrap();
        assert_eq!(
            &b[QUAD_MATERIAL + MATERIAL..QUAD_MATERIAL + MATERIAL + 32],
            &eight.sha256
        );
        let jpeg = include_bytes!("resource_models/testdata/orange_8x4.jpg");
        let mut compiler = ImageCompiler::default();
        let b = super::compile(
            &glb_with(material, &[jpeg]),
            None,
            None,
            &BTreeMap::new(),
            None,
            &mut compiler,
        )
        .unwrap()
        .bytes;
        assert_eq!(image_file(&b, 1, 0, &compiler)[12..16], [8, 0, 4, 0], "8 x 4");
    }

    #[test]
    fn models_whose_images_have_the_same_pixels_name_one_image_file() {
        let jpeg = include_bytes!("resource_models/testdata/orange_8x4.jpg");
        let (rgba, w, h) = decode_image(jpeg, "jpeg").unwrap();
        let rgba_png = encode_png(w, h, &rgba);
        // The same pixels as an RGB PNG, without alpha and compressed otherwise.
        let mut rgb_png = Vec::new();
        let mut encoder = png::Encoder::new(&mut rgb_png, w, h);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_compression(png::Compression::Fastest);
        let mut writer = encoder.write_header().unwrap();
        let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        writer.write_image_data(&rgb).unwrap();
        writer.finish().unwrap();
        assert_ne!(rgba_png, rgb_png);

        let color = r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}"#;
        let emission = r#"{"emissiveTexture":{"index":0},"emissiveFactor":[1,1,1]}"#;
        let mut compiler = ImageCompiler::default();
        let mut image_of = |material: &str, source: &[u8], at: usize| {
            let b = super::compile(
                &glb_with(material, &[source]),
                None,
                None,
                &BTreeMap::new(),
                None,
                &mut compiler,
            )
            .unwrap()
            .bytes;
            <[u8; 32]>::try_from(&b[at..at + 32]).unwrap()
        };
        let image = QUAD_MATERIAL + MATERIAL;
        let from_jpeg = image_of(color, jpeg, image);
        assert_eq!(image_of(color, &rgba_png, image), from_jpeg);
        assert_eq!(image_of(color, &rgb_png, image), from_jpeg);
        // Emission is color as well.
        assert_eq!(image_of(emission, &rgb_png, image), from_jpeg);
        // The same pixels as a normal map are linear data: a file of their own.
        let normal = r#"{"normalTexture":{"index":0}}"#;
        assert_ne!(image_of(normal, &rgba_png, image), from_jpeg);
        assert_eq!(compiler.into_files().len(), 2);
    }

    #[test]
    fn each_way_an_image_is_sampled_counts_against_the_budget() {
        let mut header = PNG_SIGNATURE.to_vec();
        header.extend_from_slice(b"\0\0\0\x0dIHDR");
        header.extend_from_slice(&2048u32.to_be_bytes());
        header.extend_from_slice(&2048u32.to_be_bytes());
        // Six 2048 x 2048 images of 5 592 432 bytes each with their mips; five fit.
        let looks = r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicRoughnessTexture":{"index":0}},
            "normalTexture":{"index":0}},{"pbrMetallicRoughness":{"baseColorTexture":{"index":1}},
            "normalTexture":{"index":1},"emissiveTexture":{"index":2}}"#;
        let bytes = glb_with(looks, &[&header, &header, &header]);
        let gltf = Glb::parse(&bytes).unwrap();
        assert_eq!(gltf.materials(&[Some(0)], false).unwrap().images.len(), 3);
        let err = gltf.materials(&[Some(0), Some(1)], false).err().unwrap();
        assert!(err.contains("bytes of image data together"), "{err}");
    }

    #[test]
    fn a_translucent_material_without_emission_sends_no_packed_image() {
        let source = encode_png(1, 1, &[1, 2, 3, 255]);
        let material = r#"{"pbrMetallicRoughness":{"metallicRoughnessTexture":{"index":0}},"alphaMode":"BLEND"}"#;
        let b = compile(&glb_with(material, &[&source]), None, None).unwrap().bytes;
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
        assert!(compile(&required("KHR_materials_emissive_strength"), None, None).is_ok());
        let err = compile(&required("KHR_draco_mesh_compression"), None, None).unwrap_err();
        assert!(err.contains("KHR_draco_mesh_compression"), "{err}");
    }

    #[test]
    fn broken_or_unsupported_images_and_materials_are_refused() {
        let mut broken = encode_png(4, 4, &[128; 64]);
        let idat = broken.windows(4).position(|w| w == b"IDAT").unwrap();
        broken[idat + 6] ^= 0xFF;
        let base = r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}"#;
        let err = compile(&glb_with(base, &[&broken]), None, None).unwrap_err();
        assert!(err.contains("broken PNG"), "{err}");
        let mut tail = encode_png(4, 4, &[128; 64]);
        let end = tail.len();
        tail[end - 1] ^= 0xFF;
        let err = compile(&glb_with(base, &[&tail]), None, None).unwrap_err();
        assert!(err.contains("broken PNG"), "a broken IEND: {err}");
        // A text chunk after the image data with a wrong checksum.
        let mut text = encode_png(4, 4, &[128; 64]);
        let iend = text.len() - 12;
        text.splice(iend..iend, [0, 0, 0, 1, b't', b'E', b'X', b't', b'a', 0, 0, 0, 0]);
        let err = compile(&glb_with(base, &[&text]), None, None).unwrap_err();
        assert!(err.contains("broken PNG"), "a broken text chunk: {err}");
        // The image of a translucent material is checked though it is not sent.
        let translucent = r#"{"pbrMetallicRoughness":{"metallicRoughnessTexture":{"index":0}},"alphaMode":"BLEND"}"#;
        let err = compile(&glb_with(translucent, &[&broken]), None, None).unwrap_err();
        assert!(err.contains("broken PNG"), "{err}");

        let jpeg: &[u8] = &[0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 4, 0, 4, 0, 0, 0, 0, 0];
        let err = compile(&glb_with(base, &[jpeg]), None, None).unwrap_err();
        assert!(err.contains("broken JPEG"), "{err}");

        let err = compile(&glb_with(r#"{"alphaMode":"CUTOUT"}"#, &[]), None, None).unwrap_err();
        assert!(err.contains("alpha mode"), "{err}");
        let err = compile(
            &glb_with(
                r#"{"emissiveFactor":[1,1,1],"extensions":
            {"KHR_materials_emissive_strength":{"emissiveStrength":5000}}}"#,
                &[],
            ),
            None,
            None,
        )
        .unwrap_err();
        assert!(err.contains("emits over"), "{err}");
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

    /// The quad's buffer with two key times (0 and 2 s) and two rotations after it: views 2 and 3.
    fn moving_bin() -> Vec<u8> {
        let mut bin = quad_bin();
        for t in [0.0f32, 2.0] {
            bin.extend_from_slice(&t.to_le_bytes());
        }
        // No turn, then half a turn about glTF's Y (up).
        for q in [[0.0f32, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.0]] {
            q.iter().for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        bin
    }

    /// A glb of `nodes` (JSON), all drawing the quad, under a root list `roots`, with `animation` (JSON or empty).
    fn scene_glb(roots: &str, nodes: &str, animation: &str) -> Vec<u8> {
        let animations = if animation.is_empty() {
            String::new()
        } else {
            format!(r#""animations":[{animation}],"#)
        };
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":{roots}}}],"nodes":{nodes},{animations}
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}},
                      {{"name":"broken","primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}},
                         {{"bufferView":1,"componentType":5123,"count":6,"type":"SCALAR"}},
                         {{"bufferView":2,"componentType":5126,"count":2,"type":"SCALAR"}},
                         {{"bufferView":3,"componentType":5126,"count":2,"type":"VEC4"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":12}},
                           {{"buffer":0,"byteOffset":60,"byteLength":8}},{{"buffer":0,"byteOffset":68,"byteLength":32}}],
            "buffers":[{{"byteLength":100}}]}}"#
        );
        glb(&json, &moving_bin())
    }

    const TURN: &str =
        r#"{"samplers":[{"input":2,"output":3}],"channels":[{"sampler":0,"target":{"node":1,"path":"rotation"}}]}"#;

    #[test]
    fn a_broken_mesh_is_a_look_of_its_own_and_does_not_collide() {
        // The second mesh is named broken; a node named broken would do the same.
        let model = compile(&scene_glb("[0,1]", r#"[{"mesh":0},{"mesh":1}]"#, ""), None, None).unwrap();
        let b = &model.bytes;
        assert!(model.breakable && !model.timed_or_moving);
        assert_eq!(read_u16(b, 10), 4, "triangles of both looks");
        assert_eq!(read_u16(b, 20), 2, "only the intact look collides");
        let mut groups: Vec<u8> = (0..4).map(|t| b[HEADER + 8 * VERTEX + t * 8 + 7]).collect();
        groups.sort();
        assert_eq!(groups, [0, 0, BROKEN, BROKEN]);
        let by_node = compile(
            &scene_glb("[0,1]", r#"[{"mesh":0},{"mesh":0,"name":"broken"}]"#, ""),
            None,
            None,
        )
        .unwrap();
        assert!(by_node.breakable);
        let err = compile(&scene_glb("[0]", r#"[{"mesh":1}]"#, ""), None, None).unwrap_err();
        assert!(err.contains("no triangles to draw"), "{err}");
    }

    #[test]
    fn hours_go_into_the_header_and_all_day_is_none() {
        let b = compile(&sample_glb(), None, Some([22, 7])).unwrap().bytes;
        assert_eq!((b[22], b[23]), (22, 7));
        let model = compile(&sample_glb(), None, None).unwrap();
        assert_eq!((model.bytes[22], model.bytes[23]), (ALL_DAY, ALL_DAY));
        assert!(!model.breakable && !model.timed_or_moving);
    }

    #[test]
    fn a_moving_node_is_a_part_with_its_keys_in_game_axes() {
        let nodes = r#"[{"mesh":0},{"mesh":0,"translation":[0,1,0]}]"#;
        let model = compile(&scene_glb("[0,1]", nodes, TURN), None, None).unwrap();
        let b = &model.bytes;
        assert!(model.timed_or_moving && !model.breakable);
        assert_eq!((b[24], read_u16(b, 26)), (1, 2), "one part, two keys");
        assert_eq!(f32::from_le_bytes(b[28..32].try_into().unwrap()), 2.0, "seconds");
        assert_eq!(read_u16(b, 20), 2, "the part does not collide");
        let mut groups: Vec<u8> = (0..4).map(|t| b[HEADER + 8 * VERTEX + t * 8 + 7]).collect();
        groups.sort();
        assert_eq!(groups, [0, 0, 1, 1]);
        // The part's vertices stand in its own space: the quad as drawn at the origin.
        let v = |i: usize| [0, 4, 8].map(|o| read_f32(b, HEADER + i * VERTEX + o));
        assert_eq!(v(4), v(0));
        // After the material, the collision (4 vertices, 2 triangles), the part: identity parent, raised 1 m.
        let part = HEADER + 8 * VERTEX + 4 * 8 + MATERIAL + 4 * 12 + 2 * 8;
        let parent: Vec<f32> = (0..12).map(|i| read_f32(b, part + i * 4)).collect();
        assert_eq!(parent, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
        assert_eq!([0, 4, 8].map(|o| read_f32(b, part + 48 + o)), [0.0, 0.0, 1.0]);
        assert_eq!((read_u16(b, part + 88), read_u16(b, part + 90)), (0, 2));
        // Half a turn about glTF's Y is about the game's Z.
        let key = part + 92 + 24;
        assert_eq!((read_f32(b, key), b[key + 4], b[key + 5]), (2.0, 1, 0));
        assert_eq!([8, 12, 16, 20].map(|o| read_f32(b, key + o)), [0.0, 0.0, 1.0, 0.0]);
        // The reach is where the part stands at rest.
        assert!((model.reach - 3f32.sqrt()).abs() < 1e-5, "{}", model.reach);
    }

    #[test]
    fn animations_the_clients_cannot_play_are_refused() {
        let nodes = r#"[{"mesh":0},{"mesh":0,"translation":[0,1,0]}]"#;
        let refused = |nodes: &str, animation: &str, what: &str| {
            let err = compile(&scene_glb("[0,1]", nodes, animation), None, None).unwrap_err();
            assert!(err.contains(what), "{err}");
        };
        refused(
            nodes,
            &TURN.replace(r#""output":3}"#, r#""output":3,"interpolation":"CUBICSPLINE"}"#),
            "cubic spline",
        );
        refused(nodes, &TURN.replace("rotation", "weights"), "morph target");
        refused(
            r#"[{"mesh":0},{"mesh":0,"matrix":[1,0,0,0,0,1,0,0,0,0,1,0,0,1,0,1]}]"#,
            TURN,
            "has a matrix",
        );
        refused(
            r#"[{"mesh":0},{"mesh":0,"name":"broken"}]"#,
            TURN,
            "broken mesh lies in a moving part",
        );
        let both = TURN.replace(r#"}]}"#, r#"},{"sampler":0,"target":{"node":2,"path":"rotation"}}]}"#);
        refused(
            r#"[{"mesh":0},{"mesh":0,"children":[2]},{"mesh":0}]"#,
            &both,
            "inside another moving node",
        );
        refused(
            r#"[{"mesh":0},{"children":[2]},{"mesh":0}]"#,
            &TURN.replace(r#""node":1"#, r#""node":3"#),
            "node 3",
        );
        refused(
            r#"[{"mesh":0},{"mesh":0},{"mesh":0}]"#,
            &TURN.replace(r#""node":1"#, r#""node":2"#),
            "does not draw",
        );
        // The parts move with a mesh that stands still.
        let err = compile(&scene_glb("[1]", r#"[{"mesh":0},{"mesh":0}]"#, TURN), None, None).unwrap_err();
        assert!(err.contains("stand still"), "{err}");
    }

    #[test]
    fn each_node_under_pieces_is_a_piece_in_its_own_space() {
        // A quarter turn about glTF's Y, 2 m up glTF's Z; the other piece 1 m along X.
        let nodes = r#"[{"mesh":0},{"name":"pieces","children":[2,3]},{"mesh":0,"translation":[1,0,0]},
            {"mesh":0,"translation":[0,0,2],"rotation":[0,0.70710677,0,0.70710677],"scale":[3,3,3]}]"#;
        let model = compile(&scene_glb("[0,1]", nodes, ""), None, None).unwrap();
        let b = &model.bytes;
        assert!(model.breakable && !model.timed_or_moving);
        assert_eq!(read_u32(b, 4), 9, "version");
        assert_eq!(b[25], 2, "two pieces");
        assert_eq!(read_u16(b, 20), 2, "only the intact look collides");
        let mut groups: Vec<u8> = (0..6).map(|t| b[HEADER + 12 * VERTEX + t * 8 + 7]).collect();
        groups.sort();
        assert_eq!(groups, [0, 0, 0x80, 0x80, 0x81, 0x81]);
        // After the material and the collision (4 vertices, 2 triangles), the pieces: rotation, then translation.
        let first = HEADER + 12 * VERTEX + 6 * 8 + MATERIAL + 4 * 12 + 2 * 8;
        let piece = |i: usize| {
            let at = first + i * 28;
            (
                [0, 4, 8, 12].map(|o| read_f32(b, at + o)),
                [16, 20, 24].map(|o| read_f32(b, at + o)),
            )
        };
        assert_eq!(b.len(), first + 2 * 28, "no keys and no images");
        let (turned, plain) = if piece(0).1 == [1.0, 0.0, 0.0] {
            (piece(1), piece(0))
        } else {
            (piece(0), piece(1))
        };
        assert_eq!(plain, ([0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
        assert_eq!(turned.1, [0.0, -2.0, 0.0]);
        let s = std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (turned.0[2] - s).abs() < 1e-5 && (turned.0[3] - s).abs() < 1e-5,
            "{:?}",
            turned.0
        );
        // A piece keeps its node's scale in its vertices: a 6 m square for the scaled one, 2 m for the other.
        let x = |i: usize| read_f32(b, HEADER + i * VERTEX);
        let mut sides: Vec<f32> = [0, 4, 8]
            .iter()
            .map(|&v| (0..4).map(|k| x(v + k).abs()).fold(0.0, f32::max))
            .collect();
        sides.sort_by(f32::total_cmp);
        assert!(
            (sides[0] - 1.0).abs() < 1e-5 && (sides[2] - 3.0).abs() < 1e-5,
            "{sides:?}"
        );
        // The reach is where the scaled piece stands at rest: a corner at (3, -5, 0).
        assert!((model.reach - 34f32.sqrt()).abs() < 1e-4, "{}", model.reach);
    }

    #[test]
    fn pieces_the_clients_cannot_throw_are_refused() {
        let refused = |roots: &str, nodes: &str, animation: &str, what: &str| {
            let err = compile(&scene_glb(roots, nodes, animation), None, None).unwrap_err();
            assert!(err.contains(what), "{err}");
        };
        refused(
            "[0,1]",
            r#"[{"mesh":0},{"name":"pieces","mesh":0,"children":[2]},{"mesh":0}]"#,
            "",
            "draws a mesh of its own",
        );
        refused(
            "[0,1]",
            r#"[{"mesh":0},{"name":"pieces","children":[2]},{}]"#,
            "",
            "piece node 2 draws no triangles",
        );
        refused(
            "[0,1]",
            r#"[{"mesh":0},{"name":"broken","children":[2]},{"name":"pieces","children":[3]},{"mesh":0}]"#,
            "",
            "the pieces lie in",
        );
        refused(
            "[0,2]",
            r#"[{"mesh":0},{"mesh":0},{"name":"pieces","children":[1]}]"#,
            TURN,
            "inside another moving node, the broken mesh, a piece or a level of detail",
        );
        refused(
            "[0,2]",
            r#"[{"mesh":0},{"mesh":1},{"name":"pieces","children":[1]}]"#,
            "",
            "broken mesh lies in a moving part, a piece or a level of detail",
        );
        refused(
            "[0,1]",
            r#"[{"mesh":0},{"name":"pieces","children":[2]},{"mesh":0,"scale":[0,1,1]}]"#,
            "",
            "piece node 2 is scaled to nothing",
        );
        let many: Vec<String> = (0..=pieces::MAX_PIECES).map(|i| (i + 2).to_string()).collect();
        let nodes = format!(
            r#"[{{"mesh":0}},{{"name":"pieces","children":[{}]}}{}]"#,
            many.join(","),
            r#",{"mesh":0}"#.repeat(pieces::MAX_PIECES + 1)
        );
        refused("[0,1]", &nodes, "", "over 32 pieces");
        refused(
            "[1]",
            r#"[{"mesh":0},{"name":"pieces","children":[0]}]"#,
            "",
            "stand still",
        );
    }

    /// A glb of `nodes` under the roots `roots` (JSON): each node's JSON members besides its mesh, and its mesh: 0 to 3
    /// draw the first 1 to 4 triangles over all the points, which repeat the four corners of a quad `vertices` times
    /// over; 4 is a mesh named `lod1` of one triangle over them; 5 draws 4 triangles over the first four points only.
    fn levels_glb(vertices: usize, roots: &str, nodes: &[(&str, Option<usize>)]) -> Vec<u8> {
        let corners = [
            [-1.0f32, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 0.0, -1.0],
            [-1.0, 0.0, -1.0],
        ];
        let mut bin = Vec::new();
        for i in 0..vertices * 4 {
            corners[i % 4]
                .iter()
                .for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        let indices_at = bin.len();
        for i in [0u16, 1, 2, 0, 2, 3, 0, 1, 3, 1, 2, 3] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let mut accessors = vec![format!(
            r#"{{"bufferView":0,"componentType":5126,"count":{},"type":"VEC3"}}"#,
            vertices * 4
        )];
        accessors.extend((1..=4).map(|k| {
            format!(
                r#"{{"bufferView":1,"componentType":5123,"count":{},"type":"SCALAR"}}"#,
                3 * k
            )
        }));
        accessors.push(r#"{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3"}"#.to_string());
        let mesh = |name: &str, positions: usize, k: usize| {
            format!(r#"{{{name}"primitives":[{{"attributes":{{"POSITION":{positions}}},"indices":{k}}}]}}"#)
        };
        let mut meshes: Vec<String> = (1..=4).map(|k| mesh("", 0, k)).collect();
        meshes.push(mesh(r#""name":"lod1","#, 0, 1));
        meshes.push(mesh("", 5, 4));
        let nodes: Vec<String> = nodes
            .iter()
            .map(|(members, m)| match m {
                Some(m) => format!(r#"{{"mesh":{m}{members}}}"#),
                None => format!(r#"{{{}}}"#, members.trim_start_matches(',')),
            })
            .collect();
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":{roots}}}],"nodes":[{}],
            "meshes":[{}],"accessors":[{}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{indices_at}}},
                           {{"buffer":0,"byteOffset":{indices_at},"byteLength":24}}],
            "buffers":[{{"byteLength":{}}}]}}"#,
            nodes.join(","),
            meshes.join(","),
            accessors.join(","),
            bin.len()
        );
        glb(&json, &bin)
    }

    /// An intact look of 4 triangles and the levels `lod1` .. `lod3` of 3, 2 and 1 under the roots.
    fn three_levels() -> Vec<u8> {
        levels_glb(
            1,
            "[0,1,2,3]",
            &[
                ("", Some(3)),
                (r#","name":"lod1""#, Some(2)),
                (r#","name":"lod2""#, Some(1)),
                (r#","name":"lod3""#, Some(0)),
            ],
        )
    }

    fn compile_levels(glb: &[u8], distances: Option<&[f32]>) -> Result<CompiledModel, String> {
        super::compile(
            glb,
            None,
            None,
            &BTreeMap::new(),
            distances,
            &mut ImageCompiler::default(),
        )
    }

    /// A level of a model file: its vertex and triangle counts, its distance and each triangle's corners, material and
    /// group.
    type Level = (u16, u16, f32, Vec<([u16; 3], u8, u8)>);

    /// Each level of a model file. Checks that the levels end the file.
    fn levels_of(b: &[u8]) -> Vec<Level> {
        let n = |at: usize| usize::from(read_u16(b, at));
        let mut at = HEADER
            + n(8) * VERTEX
            + n(10) * 8
            + usize::from(b[12]) * MATERIAL
            + usize::from(b[13]) * 32
            + n(14) * 20
            + n(16) * 28
            + n(18) * 12
            + n(20) * 8
            + usize::from(b[24]) * 92
            + n(26) * 24
            + usize::from(b[25]) * 28;
        let mut out = Vec::new();
        for _ in 0..b[32] {
            let (vertices, triangles, distance) = (read_u16(b, at), read_u16(b, at + 2), read_f32(b, at + 4));
            at += 8 + usize::from(vertices) * VERTEX;
            let tris = (0..usize::from(triangles))
                .map(|t| {
                    let e = at + t * 8;
                    (
                        [read_u16(b, e), read_u16(b, e + 2), read_u16(b, e + 4)],
                        b[e + 6],
                        b[e + 7],
                    )
                })
                .collect();
            at += usize::from(triangles) * 8;
            out.push((vertices, triangles, distance, tris));
        }
        assert_eq!(at, b.len(), "the levels end the file");
        out
    }

    #[test]
    fn levels_of_detail_follow_the_model_at_distances_from_its_size() {
        let model = compile_levels(&three_levels(), None).unwrap();
        let b = &model.bytes;
        assert_eq!(&b[33..36], &[0, 0, 0], "reserved");
        // The intact look alone is drawn and collides as before.
        assert_eq!(read_u16(b, 10), 4, "intact triangles");
        assert_eq!(read_u16(b, 20), 4, "collision triangles");
        let levels = levels_of(b);
        assert_eq!(levels.len(), 3);
        // The quad's box is 2 x 2 x 0 m: the sphere around it has a radius of sqrt(2) m.
        let r = 2f32.sqrt();
        for (i, (vertices, triangles, distance, tris)) in levels.iter().enumerate() {
            assert_eq!(*vertices, 4, "lod{}", i + 1);
            assert_eq!(usize::from(*triangles), 3 - i, "lod{}", i + 1);
            let expected = 10.0 * r * (1 << i) as f32;
            assert!(
                (distance - expected).abs() < 1e-4,
                "lod{}: {distance} m, not {expected}",
                i + 1
            );
            assert!(
                tris.iter()
                    .all(|(t, material, group)| { t.iter().all(|&v| v < *vertices) && *material == 0 && *group == 0 })
            );
        }
    }

    #[test]
    fn declared_distances_go_into_the_file_as_they_are() {
        let model = compile_levels(&three_levels(), Some(&[5.0, 20.0, 750.0])).unwrap();
        let distances: Vec<f32> = levels_of(&model.bytes).iter().map(|l| l.2).collect();
        assert_eq!(distances, [5.0, 20.0, 750.0]);
        // A mesh named lod1 is a level as a node named lod1 is.
        let glb = levels_glb(1, "[0,1]", &[("", Some(1)), ("", Some(4))]);
        let model = compile_levels(&glb, Some(&[1.0])).unwrap();
        assert_eq!(levels_of(&model.bytes).iter().map(|l| l.1).collect::<Vec<_>>(), [1]);
        // Without levels the file ends with the pieces, as before, and has no level count.
        let plain = compile_levels(&levels_glb(1, "[0]", &[("", Some(3))]), None).unwrap();
        assert_eq!(plain.bytes[32], 0);
        assert!(levels_of(&plain.bytes).is_empty());
    }

    #[test]
    fn a_level_does_not_widen_the_reach() {
        // lod1 stands 5 m above the quad: the server's hit checks take the model at full detail only.
        let glb = levels_glb(
            1,
            "[0,1]",
            &[("", Some(1)), (r#","name":"lod1","translation":[0,5,0]"#, Some(0))],
        );
        let model = compile_levels(&glb, Some(&[10.0])).unwrap();
        assert_eq!(levels_of(&model.bytes).len(), 1);
        assert!((model.reach - 2f32.sqrt()).abs() < 1e-5, "{}", model.reach);
    }

    #[test]
    fn distances_that_do_not_fit_the_levels_are_refused() {
        let refused = |glb: &[u8], distances: &[f32], what: &str| {
            let err = compile_levels(glb, Some(distances)).unwrap_err();
            assert!(err.contains(what), "{err}");
        };
        let glb = three_levels();
        refused(&glb, &[5.0, 20.0], "names 2 distances for the glb's 3 levels");
        refused(
            &levels_glb(1, "[0]", &[("", Some(3))]),
            &[5.0],
            "names 1 distances for the glb's 0 levels",
        );
        for bad in [
            [5.0, 5.0, 20.0],
            [20.0, 5.0, 30.0],
            [0.5, 5.0, 20.0],
            [5.0, 20.0, 750.5],
            [5.0, f32::NAN, 20.0],
        ] {
            refused(&glb, &bad, "must increase, each from 1 to 750 m");
        }
    }

    #[test]
    fn levels_out_of_order_or_not_coarser_are_refused() {
        let refused = |roots: &str, nodes: &[(&str, Option<usize>)], what: &str| {
            let err = compile_levels(&levels_glb(1, roots, nodes), None).unwrap_err();
            assert!(err.contains(what), "{err}");
        };
        refused(
            "[0,1]",
            &[("", Some(3)), (r#","name":"lod2""#, Some(0))],
            "lod2 needs lod1",
        );
        refused(
            "[0,1,2]",
            &[
                ("", Some(3)),
                (r#","name":"lod1""#, Some(1)),
                (r#","name":"lod3""#, Some(0)),
            ],
            "lod3 needs lod2",
        );
        refused(
            "[0,1]",
            &[("", Some(3)), (r#","name":"lod1""#, Some(3))],
            "lod1 has 4 triangles, not fewer than the 4 of the intact look",
        );
        refused(
            "[0,1,2]",
            &[
                ("", Some(3)),
                (r#","name":"lod1""#, Some(1)),
                (r#","name":"lod2""#, Some(1)),
            ],
            "lod2 has 2 triangles, not fewer than the 2 of lod1",
        );
        // Two meshes of one level count together.
        refused(
            "[0,1,2]",
            &[
                ("", Some(2)),
                (r#","name":"lod1""#, Some(1)),
                (r#","name":"lod1""#, Some(0)),
            ],
            "lod1 has 3 triangles, not fewer than the 3 of the intact look",
        );
        refused(
            "[0,1]",
            &[("", Some(3)), (r#","name":"lod1","translation":[300,0,0]"#, Some(0))],
            "lod1 reaches past",
        );
    }

    #[test]
    fn a_level_lies_in_the_intact_look_and_holds_only_itself() {
        let refused = |roots: &str, nodes: &[(&str, Option<usize>)], what: &str| {
            let err = compile_levels(&levels_glb(1, roots, nodes), None).unwrap_err();
            assert!(err.contains(what), "{err}");
        };
        refused(
            "[0,1]",
            &[
                ("", Some(3)),
                (r#","name":"broken","children":[2]"#, None),
                (r#","name":"lod1""#, Some(0)),
            ],
            "lod1 lies in a moving part, the broken mesh or a piece",
        );
        refused(
            "[0,1]",
            &[
                ("", Some(3)),
                (r#","name":"lod1","children":[2]"#, Some(1)),
                (r#","name":"lod2""#, Some(0)),
            ],
            "lod2 lies in lod1",
        );
        refused(
            "[0,1]",
            &[
                ("", Some(3)),
                (r#","name":"lod1","children":[2]"#, Some(1)),
                (r#","name":"collision""#, Some(0)),
            ],
            "the collision mesh lies in a moving part, the broken mesh, a piece or a level of detail",
        );
        refused(
            "[0,1]",
            &[
                ("", Some(3)),
                (r#","name":"lod1","children":[2]"#, Some(1)),
                (r#","name":"broken""#, Some(0)),
            ],
            "the broken mesh lies in a moving part, a piece or a level of detail",
        );
        refused(
            "[0,1]",
            &[
                ("", Some(3)),
                (r#","name":"lod2","children":[2]"#, Some(1)),
                ("", Some(4)),
            ],
            "lod1 lies in lod2",
        );
        // The nodes under a level are the level.
        let glb = levels_glb(
            1,
            "[0,1]",
            &[
                ("", Some(3)),
                (r#","name":"lod1","children":[2]"#, Some(1)),
                ("", Some(0)),
            ],
        );
        assert_eq!(levels_of(&compile_levels(&glb, None).unwrap().bytes)[0].1, 3);
    }

    #[test]
    fn each_level_has_the_vertex_limit_of_its_own() {
        // 40 000 vertices each: together past the limit of one mesh, apart within it.
        let glb = levels_glb(10_000, "[0,1]", &[("", Some(3)), (r#","name":"lod1""#, Some(2))]);
        let model = compile_levels(&glb, None).unwrap();
        assert_eq!(read_u16(&model.bytes, 8), 40_000);
        assert_eq!(levels_of(&model.bytes)[0].0, 40_000);
        let glb = levels_glb(16_384, "[0,1]", &[("", Some(5)), (r#","name":"lod1""#, Some(2))]);
        let err = compile_levels(&glb, None).unwrap_err();
        assert!(err.contains("lod1: the mesh has over 65535 vertices"), "{err}");
    }
}
