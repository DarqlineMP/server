//! Reads a DFF file: a RenderWare binary stream of one clump, with its frames, geometries, materials, atomics and the
//! extensions the game's models carry. Coordinates stay in the game's axes (Z up), in meters.

use super::rw::{Chunk, Reader, chunks, chunks_until, file_chunks, find, read_string, version_of};
use super::{Matrix, Unsupported};

const ID_STRUCT: u32 = 0x01;
const ID_STRING: u32 = 0x02;
const ID_EXTENSION: u32 = 0x03;
const ID_TEXTURE: u32 = 0x06;
const ID_MATERIAL: u32 = 0x07;
const ID_MATERIAL_LIST: u32 = 0x08;
const ID_FRAME_LIST: u32 = 0x0E;
const ID_GEOMETRY: u32 = 0x0F;
const ID_CLUMP: u32 = 0x10;
const ID_ATOMIC: u32 = 0x14;
const ID_GEOMETRY_LIST: u32 = 0x1A;
const ID_UV_ANIM_DICT: u32 = 0x2B;
const ID_MORPH: u32 = 0x105;
const ID_SKIN: u32 = 0x116;
const ID_HANIM: u32 = 0x11E;
const ID_MATERIAL_EFFECTS: u32 = 0x120;
const ID_UV_ANIM: u32 = 0x135;
const ID_BIN_MESH: u32 = 0x50E;
const ID_NATIVE_DATA: u32 = 0x510;
const ID_SPECULAR: u32 = 0x253F2F6;
const ID_2DFX: u32 = 0x253F2F8;
const ID_NIGHT_COLORS: u32 = 0x253F2F9;
const ID_COLLISION: u32 = 0x253F2FA;
const ID_REFLECTION: u32 = 0x253F2FC;
const ID_BREAKABLE: u32 = 0x253F2FD;
const ID_FRAME_NAME: u32 = 0x253F2FE;

const GEOMETRY_TEXTURED: u32 = 0x04;
const GEOMETRY_PRELIT: u32 = 0x08;
const GEOMETRY_NORMALS: u32 = 0x10;
const GEOMETRY_MODULATE: u32 = 0x40;
const GEOMETRY_TEXTURED2: u32 = 0x80;
const GEOMETRY_NATIVE: u32 = 0x0100_0000;

/// Up to this many of each list: far past any model the server takes, so a broken count fails before it allocates.
const MAX_ITEMS: usize = 1 << 20;

#[derive(Debug, Clone)]
pub(super) struct Frame {
    pub name: String,
    pub parent: Option<usize>,
    /// The frame's place in its parent's space.
    pub matrix: Matrix,
    /// The node id of the frame's bone in an animation hierarchy, if it is one.
    pub bone: Option<i32>,
    /// The node ids of the hierarchy this frame roots, in the order a skin numbers its bones.
    pub hierarchy: Option<Vec<i32>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Material {
    pub color: [u8; 4],
    pub texture: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct Skin {
    /// Per vertex: four bones, indexes into the hierarchy's nodes, and their weights.
    pub bones: Vec<[u8; 4]>,
    pub weights: Vec<[f32; 4]>,
    /// The inverse of each bone's place in the model at rest.
    pub inverse: Vec<Matrix>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Geometry {
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub uvs: Option<Vec<[f32; 2]>>,
    /// a, b, c (counter-clockwise seen from the front), material
    pub triangles: Vec<([u32; 3], usize)>,
    pub materials: Vec<Material>,
    pub skin: Option<Skin>,
    /// The material colors tint the geometry; without the flag RenderWare draws it white.
    pub modulate: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Atomic {
    pub frame: usize,
    pub geometry: usize,
}

#[derive(Debug, Default)]
pub(super) struct Clump {
    pub frames: Vec<Frame>,
    pub geometries: Vec<Geometry>,
    pub atomics: Vec<Atomic>,
    /// The collision a vehicle carries in its file, as a COL file's bytes.
    pub collision: Option<Vec<u8>>,
    /// What the file has that the import does not carry over.
    pub unsupported: Vec<Unsupported>,
}

impl Clump {
    fn note(&mut self, what: Unsupported) {
        if !self.unsupported.contains(&what) {
            self.unsupported.push(what);
        }
    }
}

fn count(r: &mut Reader, what: &str) -> Result<usize, String> {
    let n = r.i32()?;
    usize::try_from(n)
        .ok()
        .filter(|n| *n <= MAX_ITEMS)
        .ok_or_else(|| format!("the DFF has a broken count of {what} ({n})"))
}

/// Reads the first clump of a DFF file.
pub(super) fn parse(bytes: &[u8]) -> Result<Clump, String> {
    let top = file_chunks(bytes);
    let mut clump = Clump::default();
    let mut found = None;
    for c in &top {
        match c.id {
            ID_CLUMP if found.is_none() => found = Some(c),
            ID_CLUMP => clump.note(Unsupported::MoreClumps),
            ID_UV_ANIM_DICT => clump.note(Unsupported::UvAnimation),
            _ => {}
        }
    }
    // The game reads a clump's parts up to its extension whatever the clump's size says, which some editors leave
    // short or past the end of the file; a clump without an extension, whose parts would run on into another clump, is
    // read to its size.
    let (at, body) = match found {
        Some(c) => (c.body.as_ptr() as usize - bytes.as_ptr() as usize, c.body),
        None => {
            let at: usize = top.iter().map(|c| 12 + c.body.len()).sum::<usize>() + 12;
            match bytes.get(at - 12..at - 8) {
                Some(id) if id == ID_CLUMP.to_le_bytes() => match bytes.get(at..) {
                    Some(body) => (at, body),
                    None => return Err("the file ends inside the header of its clump".to_owned()),
                },
                _ => return Err("the file is not a DFF: it has no clump".to_owned()),
            }
        }
    };
    let parts = match chunks_until(&bytes[at..], ID_EXTENSION) {
        Ok(parts) if parts.iter().all(|c| c.id != ID_CLUMP) => parts,
        Ok(_) => chunks(body)?,
        Err(e) => chunks(body).map_err(|_| e)?,
    };
    read_clump(&parts, &mut clump)?;
    Ok(clump)
}

fn read_clump(parts: &[Chunk], clump: &mut Clump) -> Result<(), String> {
    let mut geometries_read = false;
    for part in parts {
        match part.id {
            ID_FRAME_LIST => clump.frames = read_frames(part)?,
            ID_GEOMETRY_LIST => {
                let list = chunks(part.body)?;
                let mut r = Reader::new(find(&list, ID_STRUCT, "geometry list")?.body);
                let n = count(&mut r, "geometries")?;
                for g in list.iter().filter(|g| g.id == ID_GEOMETRY) {
                    let geometry = read_geometry(g, clump)?;
                    clump.geometries.push(geometry);
                }
                if clump.geometries.len() != n {
                    return Err(format!(
                        "the DFF says it has {n} geometries and has {}",
                        clump.geometries.len()
                    ));
                }
                geometries_read = true;
            }
            ID_ATOMIC => {
                let inner = chunks(part.body)?;
                let mut r = Reader::new(find(&inner, ID_STRUCT, "atomic")?.body);
                let frame = count(&mut r, "frames")?;
                let geometry = count(&mut r, "geometries")?;
                // An atomic of an old stream carries its geometry inside itself.
                let geometry = match inner.iter().find(|g| g.id == ID_GEOMETRY) {
                    Some(g) if !geometries_read => {
                        let geometry = read_geometry(g, clump)?;
                        clump.geometries.push(geometry);
                        clump.geometries.len() - 1
                    }
                    _ => geometry,
                };
                clump.atomics.push(Atomic { frame, geometry });
            }
            ID_EXTENSION => {
                for e in chunks(part.body)? {
                    if e.id == ID_COLLISION {
                        clump.collision = Some(e.body.to_vec())
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(a) = clump
        .atomics
        .iter()
        .find(|a| a.frame >= clump.frames.len() || a.geometry >= clump.geometries.len())
    {
        return Err(format!(
            "an atomic of the DFF names frame {} or geometry {}, which the file does not have",
            a.frame, a.geometry
        ));
    }
    Ok(())
}

fn read_frames(c: &Chunk) -> Result<Vec<Frame>, String> {
    let list = chunks(c.body)?;
    let mut r = Reader::new(find(&list, ID_STRUCT, "frame list")?.body);
    let n = count(&mut r, "frames")?;
    let mut frames = Vec::with_capacity(n.min(1024));
    for i in 0..n {
        let right = r.vec3()?;
        let up = r.vec3()?;
        let at = r.vec3()?;
        let pos = r.vec3()?;
        let parent = r.i32()?;
        let _flags = r.u32()?;
        let parent = match usize::try_from(parent) {
            Ok(p) if p < i => Some(p),
            Ok(_) => return Err(format!("frame {i} of the DFF hangs on a frame after it")),
            Err(_) => None,
        };
        frames.push(Frame {
            name: String::new(),
            parent,
            matrix: [
                right[0], right[1], right[2], 0.0, up[0], up[1], up[2], 0.0, at[0], at[1], at[2], 0.0, pos[0], pos[1],
                pos[2], 1.0,
            ],
            bone: None,
            hierarchy: None,
        });
    }
    for (frame, ext) in frames.iter_mut().zip(list.iter().filter(|e| e.id == ID_EXTENSION)) {
        for e in chunks(ext.body)? {
            match e.id {
                ID_FRAME_NAME => {
                    let end = e.body.iter().position(|&b| b == 0).unwrap_or(e.body.len());
                    frame.name = String::from_utf8_lossy(&e.body[..end]).into_owned();
                }
                ID_HANIM => {
                    let mut r = Reader::new(e.body);
                    let _version = r.i32()?;
                    frame.bone = Some(r.i32()?);
                    let nodes = count(&mut r, "bones")?;
                    if nodes > 0 {
                        let _flags = r.i32()?;
                        let _key_size = r.i32()?;
                        let mut ids = Vec::with_capacity(nodes.min(256));
                        for _ in 0..nodes {
                            ids.push(r.i32()?);
                            let _index = r.i32()?;
                            let _flags = r.i32()?;
                        }
                        frame.hierarchy = Some(ids);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(frames)
}

fn read_geometry(c: &Chunk, clump: &mut Clump) -> Result<Geometry, String> {
    let parts = chunks(c.body)?;
    let s = find(&parts, ID_STRUCT, "geometry")?;
    let version = version_of(s.stamp);
    let mut r = Reader::new(s.body);
    let format = r.u32()?;
    let triangles = count(&mut r, "triangles")?;
    let vertices = count(&mut r, "vertices")?;
    let morph_targets = count(&mut r, "morph targets")?;
    if version < 0x34000 {
        r.skip(12)?;
    }
    if format & GEOMETRY_NATIVE != 0 {
        return Err("the DFF holds geometry built for a console, not for PC".to_owned());
    }
    let mut g = Geometry {
        modulate: format & GEOMETRY_MODULATE != 0,
        ..Geometry::default()
    };
    if format & GEOMETRY_PRELIT != 0 {
        r.skip(vertices * 4)?;
        clump.note(Unsupported::Prelight);
    }
    let sets = match (format >> 16) & 0xFF {
        0 if format & GEOMETRY_TEXTURED2 != 0 => 2,
        0 if format & GEOMETRY_TEXTURED != 0 => 1,
        n => n as usize,
    };
    for set in 0..sets {
        let mut uvs = Vec::with_capacity(vertices);
        for _ in 0..vertices {
            let uv = [r.f32()?, r.f32()?];
            if set == 0 && uv.iter().any(|c| !c.is_finite()) {
                clump.note(Unsupported::BrokenUvs);
                uvs.push([0.0; 2]);
            } else {
                uvs.push(uv);
            }
        }
        if set == 0 {
            g.uvs = Some(uvs);
        } else {
            clump.note(Unsupported::MoreUvSets);
        }
    }
    for _ in 0..triangles {
        // Two little-endian words: (a << 16 | b) and (c << 16 | material), so b comes first.
        let b = r.u16()?;
        let a = r.u16()?;
        let material = r.u16()?;
        let c3 = r.u16()?;
        g.triangles
            .push(([u32::from(a), u32::from(b), u32::from(c3)], usize::from(material)));
    }
    for target in 0..morph_targets {
        r.skip(16)?;
        let has_positions = r.i32()? != 0;
        let has_normals = r.i32()? != 0;
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        if has_positions {
            for _ in 0..vertices {
                positions.push(r.vec3()?);
            }
        }
        if has_normals {
            for _ in 0..vertices {
                normals.push(r.vec3()?);
            }
        }
        if target == 0 {
            g.positions = positions;
            if has_normals && format & GEOMETRY_NORMALS != 0 {
                g.normals = Some(normals);
            }
        } else {
            clump.note(Unsupported::MorphTargets);
        }
    }
    if g.positions.len() != vertices {
        return Err("a geometry of the DFF has no vertex positions".to_owned());
    }
    let list = find(&parts, ID_MATERIAL_LIST, "geometry")?;
    g.materials = read_materials(list, clump)?;
    let mut bin_mesh = None;
    for ext in parts.iter().filter(|p| p.id == ID_EXTENSION) {
        for e in chunks(ext.body)? {
            match e.id {
                ID_BIN_MESH => bin_mesh = Some(e.body),
                ID_SKIN => g.skin = Some(read_skin(e.body, vertices)?),
                ID_NATIVE_DATA => return Err("the DFF holds geometry built for a console, not for PC".to_owned()),
                ID_NIGHT_COLORS => clump.note(Unsupported::Prelight),
                ID_2DFX => clump.note(Unsupported::Effects2d),
                // Exporters write the chunk to every model; a first word of 0 holds no breakable parts.
                ID_BREAKABLE if e.body.get(..4).is_some_and(|w| w != [0; 4]) => clump.note(Unsupported::Breakable),
                ID_BREAKABLE => {}
                ID_MORPH => clump.note(Unsupported::MorphTargets),
                _ => {}
            }
        }
    }
    if g.triangles.is_empty()
        && let Some(body) = bin_mesh
    {
        g.triangles = read_bin_mesh(body)?;
    }
    g.triangles
        .retain(|(t, _)| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]);
    if g.triangles
        .iter()
        .any(|(t, m)| t.iter().any(|&v| v as usize >= vertices) || *m >= g.materials.len())
    {
        return Err("a triangle of the DFF names a vertex or a material its geometry does not have".to_owned());
    }
    Ok(g)
}

/// The triangles of a mesh split by material, as lists or strips of indices.
fn read_bin_mesh(body: &[u8]) -> Result<Vec<([u32; 3], usize)>, String> {
    let mut r = Reader::new(body);
    let strips = r.u32()? == 1;
    let meshes = count(&mut r, "meshes")?;
    let _total = r.u32()?;
    let mut out = Vec::new();
    for _ in 0..meshes {
        let n = count(&mut r, "indices")?;
        let material = count(&mut r, "materials")?;
        let mut indices = Vec::with_capacity(n.min(MAX_ITEMS));
        for _ in 0..n {
            indices.push(r.u32()?);
        }
        if strips {
            for (k, w) in indices.windows(3).enumerate() {
                // Every other triangle of a strip turns the other way.
                let t = if k % 2 == 0 {
                    [w[0], w[1], w[2]]
                } else {
                    [w[1], w[0], w[2]]
                };
                out.push((t, material));
            }
        } else {
            out.extend(
                indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|t| ([t[0], t[1], t[2]], material)),
            );
        }
    }
    Ok(out)
}

fn read_materials(c: &Chunk, clump: &mut Clump) -> Result<Vec<Material>, String> {
    let parts = chunks(c.body)?;
    let mut r = Reader::new(find(&parts, ID_STRUCT, "material list")?.body);
    let n = count(&mut r, "materials")?;
    let mut refs = Vec::with_capacity(n.min(1024));
    for _ in 0..n {
        refs.push(r.i32()?);
    }
    let mut own = parts.iter().filter(|p| p.id == ID_MATERIAL);
    let mut out: Vec<Material> = Vec::with_capacity(refs.len());
    for (i, reference) in refs.into_iter().enumerate() {
        let m = match usize::try_from(reference) {
            Ok(earlier) if earlier < i => out[earlier].clone(),
            Ok(_) => return Err(format!("material {i} of the DFF repeats a material after it")),
            Err(_) => read_material(
                own.next()
                    .ok_or_else(|| "the DFF has fewer materials than it lists".to_owned())?,
                clump,
            )?,
        };
        out.push(m);
    }
    Ok(out)
}

fn read_material(c: &Chunk, clump: &mut Clump) -> Result<Material, String> {
    let parts = chunks(c.body)?;
    let mut r = Reader::new(find(&parts, ID_STRUCT, "material")?.body);
    let _flags = r.u32()?;
    let color = [r.u8()?, r.u8()?, r.u8()?, r.u8()?];
    let _unused = r.u32()?;
    let textured = r.i32()? != 0;
    let mut m = Material { color, texture: None };
    if textured && let Some(t) = parts.iter().find(|p| p.id == ID_TEXTURE) {
        let inner = chunks(t.body)?;
        let mut strings = inner.iter().filter(|s| s.id == ID_STRING);
        // The mask name that follows needs no reading: a PC texture holds its alpha itself.
        let name = strings.next().map(|s| read_string(s.body)).unwrap_or_default();
        if !name.is_empty() {
            m.texture = Some(name);
        }
    }
    for ext in parts.iter().filter(|p| p.id == ID_EXTENSION) {
        for e in chunks(ext.body)? {
            match e.id {
                ID_MATERIAL_EFFECTS | ID_REFLECTION | ID_SPECULAR => clump.note(Unsupported::Reflections),
                ID_UV_ANIM => clump.note(Unsupported::UvAnimation),
                _ => {}
            }
        }
    }
    Ok(m)
}

fn read_skin(body: &[u8], vertices: usize) -> Result<Skin, String> {
    let mut r = Reader::new(body);
    let bones = usize::from(r.u8()?);
    let used = usize::from(r.u8()?);
    let _max_weights = r.u8()?;
    let _pad = r.u8()?;
    // A stream without the used bones writes a marker before each matrix instead.
    let old = used == 0;
    r.skip(used)?;
    let mut skin = Skin {
        bones: Vec::with_capacity(vertices),
        weights: Vec::with_capacity(vertices),
        inverse: Vec::with_capacity(bones),
    };
    for _ in 0..vertices {
        skin.bones.push([r.u8()?, r.u8()?, r.u8()?, r.u8()?]);
    }
    for _ in 0..vertices {
        skin.weights.push([r.f32()?, r.f32()?, r.f32()?, r.f32()?]);
    }
    for _ in 0..bones {
        if old {
            r.skip(4)?;
        }
        let mut m = [0.0f32; 16];
        for v in &mut m {
            *v = r.f32()?;
        }
        // The fourth float of each row is a flag or padding, not part of the matrix.
        m[3] = 0.0;
        m[7] = 0.0;
        m[11] = 0.0;
        m[15] = 1.0;
        skin.inverse.push(m);
    }
    if skin.bones.iter().flatten().any(|&b| usize::from(b) >= bones.max(1)) {
        return Err("the DFF's skin names a bone it does not have".to_owned());
    }
    Ok(skin)
}
