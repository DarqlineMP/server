//! Reads COL files (COL1, COL2, COL3 and COL4 models, many to a file) and writes one model as COL3, the collision
//! format resource models take. Coordinates are the game's axes, in meters.

use super::rw::Reader;

/// What a surface carries: the material, a flag, the brightness and the light.
pub(super) type Surface = [u8; 4];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Sphere {
    pub center: [f32; 3],
    pub radius: f32,
    pub surface: Surface,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Box3 {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub surface: Surface,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Model {
    pub name: String,
    pub version: u8,
    pub spheres: Vec<Sphere>,
    pub boxes: Vec<Box3>,
    pub vertices: Vec<[f32; 3]>,
    /// a, b, c, material, light
    pub faces: Vec<([u32; 3], u8, u8)>,
    /// Suspension lines or disks of a vehicle, which resource models do not take.
    pub lines: usize,
    /// Faces of the shadow mesh, which resource models do not take.
    pub shadow_faces: usize,
}

/// Up to this many of each list in one model.
const MAX_ITEMS: usize = 65535;
/// COL2 and later quantize a vertex to 1/128 m in 16 bits.
const UNITS: f32 = 128.0;

/// Every model of a COL file, in file order. Bytes after the last model, such as the zeros some tools pad with, are
/// ignored.
pub(super) fn parse(bytes: &[u8]) -> Result<Vec<Model>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let version = match &bytes[at..at + 4] {
            b"COLL" => 1,
            b"COL2" => 2,
            b"COL3" => 3,
            b"COL4" => 4,
            _ if out.is_empty() => return Err("the file is not a COL file".to_owned()),
            _ => break,
        };
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().expect("4 bytes")) as usize;
        let entry = at
            .checked_add(8 + size)
            .and_then(|end| bytes.get(at..end))
            .ok_or_else(|| "a model of the COL file runs past its end".to_owned())?;
        out.push(parse_model(entry, version).map_err(|e| format!("model {} of the COL file: {e}", out.len() + 1))?);
        at += 8 + size;
    }
    if out.is_empty() {
        return Err("the file is not a COL file".to_owned());
    }
    Ok(out)
}

fn surface(r: &mut Reader) -> Result<Surface, String> {
    Ok([r.u8()?, r.u8()?, r.u8()?, r.u8()?])
}

fn count(n: u32) -> Result<usize, String> {
    usize::try_from(n)
        .ok()
        .filter(|n| *n <= MAX_ITEMS)
        .ok_or_else(|| format!("a count of {n} is past the {MAX_ITEMS} a model holds"))
}

fn parse_model(entry: &[u8], version: u8) -> Result<Model, String> {
    let mut r = Reader::new(entry);
    r.skip(8)?;
    let name = {
        let raw = r.bytes(22)?;
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        String::from_utf8_lossy(&raw[..end]).into_owned()
    };
    let _id = r.u16()?;
    let mut m = Model {
        name,
        version,
        ..Model::default()
    };
    if version == 1 {
        r.skip(40)?;
        for _ in 0..count(r.u32()?)? {
            let radius = r.f32()?;
            let center = r.vec3()?;
            m.spheres.push(Sphere {
                center,
                radius,
                surface: surface(&mut r)?,
            });
        }
        m.lines = count(r.u32()?)?;
        // A line is two points; the import leaves lines out (`collision_file` reports them).
        r.skip(m.lines * 24)?;
        for _ in 0..count(r.u32()?)? {
            m.boxes.push(Box3 {
                min: r.vec3()?,
                max: r.vec3()?,
                surface: surface(&mut r)?,
            });
        }
        for _ in 0..count(r.u32()?)? {
            m.vertices.push(r.vec3()?);
        }
        for _ in 0..count(r.u32()?)? {
            let t = [r.u32()?, r.u32()?, r.u32()?];
            let s = surface(&mut r)?;
            m.faces.push((t, s[0], s[3]));
        }
    } else {
        // Offsets count from the fifth byte of the model.
        r.skip(40)?;
        let spheres = usize::from(r.u16()?);
        let boxes = usize::from(r.u16()?);
        let faces = usize::from(r.u16()?);
        m.lines = usize::from(r.u8()?);
        let _pad = r.u8()?;
        let _flags = r.u32()?;
        let at_spheres = r.u32()? as usize;
        let at_boxes = r.u32()? as usize;
        let _at_lines = r.u32()?;
        let at_vertices = r.u32()? as usize;
        let at_faces = r.u32()? as usize;
        let _at_planes = r.u32()?;
        if version >= 3 {
            m.shadow_faces = r.u32()? as usize;
        }
        let section = |offset: usize| -> Result<Reader, String> {
            let start = offset.checked_add(4).filter(|s| *s <= entry.len());
            start
                .map(|s| Reader::new(&entry[s..]))
                .ok_or_else(|| "a section runs past its model".to_owned())
        };
        if spheres > 0 {
            let mut s = section(at_spheres)?;
            for _ in 0..spheres {
                m.spheres.push(Sphere {
                    center: s.vec3()?,
                    radius: s.f32()?,
                    surface: surface(&mut s)?,
                });
            }
        }
        if boxes > 0 {
            let mut s = section(at_boxes)?;
            for _ in 0..boxes {
                m.boxes.push(Box3 {
                    min: s.vec3()?,
                    max: s.vec3()?,
                    surface: surface(&mut s)?,
                });
            }
        }
        if faces > 0 {
            let mut s = section(at_faces)?;
            for _ in 0..faces {
                let t = [u32::from(s.u16()?), u32::from(s.u16()?), u32::from(s.u16()?)];
                let material = s.u8()?;
                let light = s.u8()?;
                m.faces.push((t, material, light));
            }
            // The vertex count is not stored: the faces name every vertex there is.
            let vertices = m.faces.iter().flat_map(|f| f.0).max().map_or(0, |v| v as usize + 1);
            let mut s = section(at_vertices)?;
            for _ in 0..vertices {
                let v = |s: &mut Reader| -> Result<f32, String> { Ok(f32::from(s.u16()? as i16) / UNITS) };
                m.vertices.push([v(&mut s)?, v(&mut s)?, v(&mut s)?]);
            }
        }
    }
    if m.faces
        .iter()
        .any(|f| f.0.iter().any(|&v| v as usize >= m.vertices.len()))
    {
        return Err("a face names a vertex the model does not have".to_owned());
    }
    Ok(m)
}

/// The largest coordinate a COL3 vertex holds, in meters.
pub(super) const MAX_VERTEX: f32 = 32767.0 / UNITS;

/// `m` as a COL3 file of one model named `name` (up to 21 bytes), without lines and a shadow mesh. Every vertex must lie
/// within `MAX_VERTEX` on each axis.
pub(super) fn write_col3(m: &Model, name: &str) -> Vec<u8> {
    const HEADER: usize = 120;
    let mut body = Vec::new();
    let at_spheres = HEADER;
    for s in &m.spheres {
        s.center.iter().for_each(|c| body.extend_from_slice(&c.to_le_bytes()));
        body.extend_from_slice(&s.radius.to_le_bytes());
        body.extend_from_slice(&s.surface);
    }
    let at_boxes = HEADER + body.len();
    for b in &m.boxes {
        b.min
            .iter()
            .chain(&b.max)
            .for_each(|c| body.extend_from_slice(&c.to_le_bytes()));
        body.extend_from_slice(&b.surface);
    }
    let at_vertices = HEADER + body.len();
    for v in &m.vertices {
        for c in v {
            body.extend_from_slice(&(((c * UNITS).round() as i32).clamp(-32768, 32767) as i16).to_le_bytes());
        }
    }
    while body.len() % 4 != 0 {
        body.push(0);
    }
    let at_faces = HEADER + body.len();
    for (t, material, light) in &m.faces {
        t.iter()
            .for_each(|&v| body.extend_from_slice(&(v as u16).to_le_bytes()));
        body.push(*material);
        body.push(*light);
    }
    let points = m
        .spheres
        .iter()
        .flat_map(|s| [s.center.map(|c| c - s.radius), s.center.map(|c| c + s.radius)])
        .chain(m.boxes.iter().flat_map(|b| [b.min, b.max]))
        .chain(m.vertices.iter().copied());
    let (min, max) = points.fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), p| {
        ([0, 1, 2].map(|k| lo[k].min(p[k])), [0, 1, 2].map(|k| hi[k].max(p[k])))
    });
    let (min, max) = if min[0] > max[0] {
        ([0.0; 3], [0.0; 3])
    } else {
        (min, max)
    };
    let center = [0, 1, 2].map(|k| (min[k] + max[k]) / 2.0);
    let radius = (0..3).map(|k| (max[k] - center[k]).powi(2)).sum::<f32>().sqrt();

    let mut out = Vec::with_capacity(HEADER + body.len());
    out.extend_from_slice(b"COL3");
    out.extend_from_slice(&((HEADER + body.len() - 8) as u32).to_le_bytes());
    let mut fixed = [0u8; 22];
    let name = name.as_bytes();
    let n = name.len().min(21);
    fixed[..n].copy_from_slice(&name[..n]);
    out.extend_from_slice(&fixed);
    out.extend_from_slice(&0u16.to_le_bytes());
    for c in min.iter().chain(&max).chain(&center) {
        out.extend_from_slice(&c.to_le_bytes());
    }
    out.extend_from_slice(&radius.to_le_bytes());
    out.extend_from_slice(&(m.spheres.len() as u16).to_le_bytes());
    out.extend_from_slice(&(m.boxes.len() as u16).to_le_bytes());
    out.extend_from_slice(&(m.faces.len() as u16).to_le_bytes());
    out.push(0);
    out.push(0);
    // The flag of a model that is not empty.
    let not_empty = !(m.spheres.is_empty() && m.boxes.is_empty() && m.faces.is_empty());
    out.extend_from_slice(&(if not_empty { 2u32 } else { 0 }).to_le_bytes());
    for offset in [at_spheres, at_boxes, 0, at_vertices, at_faces, 0] {
        out.extend_from_slice(&((offset - usize::from(offset > 0) * 4) as u32).to_le_bytes());
    }
    // No shadow mesh: its face count and two offsets.
    out.extend_from_slice(&[0; 12]);
    debug_assert_eq!(out.len(), HEADER);
    out.extend_from_slice(&body);
    out
}
