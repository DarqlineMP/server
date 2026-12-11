//! Ped models a resource ships (ADR 0080): a glTF binary whose skin's joints are the game's ped bones, checked against
//! the limits and compiled at the resource's start into a ped model file. The format of that file is in
//! docs/protocol/resources.md §Ped model files.

use std::collections::HashMap;

use serde_json::Value;

use super::tangents::{self, unit};
use super::{
    CompiledModel, Glb, IDENTITY, ImageCompiler, MAX_LEVELS, MAX_MATERIALS, MAX_MESH_FILE, MAX_TRIANGLES, MAX_VERTICES,
    Matrix, Writer, bad, box_radius, determinant3, index, level_count, level_distances, level_named, mul, node_matrix,
    to_game, transform, write_material, write_material_names,
};
use crate::protocol::MAX_CLIENT_FILE_SIZE;

/// The game's ped bones in the order of a ped model file, each with its parent (an earlier bone) or none.
pub(crate) const BONES: [(&str, Option<u8>); 32] = [
    ("Root", None),
    ("Pelvis", Some(0)),
    ("Spine", Some(1)),
    ("Spine1", Some(2)),
    ("Neck", Some(3)),
    ("Head", Some(4)),
    ("Jaw", Some(5)),
    ("L_Brow", Some(5)),
    ("R_Brow", Some(5)),
    ("Bip01_L_Clavicle", Some(4)),
    ("L_UpperArm", Some(9)),
    ("L_ForeArm", Some(10)),
    ("L_Hand", Some(11)),
    ("L_Finger", Some(12)),
    ("L_Finger01", Some(13)),
    ("Bip01_R_Clavicle", Some(4)),
    ("R_UpperArm", Some(15)),
    ("R_ForeArm", Some(16)),
    ("R_Hand", Some(17)),
    ("R_Finger", Some(18)),
    ("R_Finger01", Some(19)),
    ("L_breast", Some(3)),
    ("R_breast", Some(3)),
    ("Belly", Some(2)),
    ("L_Thigh", Some(1)),
    ("L_Calf", Some(24)),
    ("L_Foot", Some(25)),
    ("L_Toe0", Some(26)),
    ("R_Thigh", Some(1)),
    ("R_Calf", Some(28)),
    ("R_Foot", Some(29)),
    ("R_Toe0", Some(30)),
];
/// The bone weapon sockets hang on.
const R_HAND: usize = 18;
/// The models of the weapons a ped holds in its right hand (the game's weapons 1 to 45), by name, with their model
/// numbers: a socket of a skin is named `<model>_socket`.
const WEAPON_MODELS: [(&str, u16); 42] = [
    ("gun_dildo1", 321),
    ("gun_dildo2", 322),
    ("gun_vibe1", 323),
    ("gun_vibe2", 324),
    ("flowera", 325),
    ("gun_cane", 326),
    ("brassknuckle", 331),
    ("golfclub", 333),
    ("nitestick", 334),
    ("knifecur", 335),
    ("bat", 336),
    ("shovel", 337),
    ("poolcue", 338),
    ("katana", 339),
    ("chnsaw", 341),
    ("grenade", 342),
    ("teargas", 343),
    ("molotov", 344),
    ("colt45", 346),
    ("silenced", 347),
    ("desert_eagle", 348),
    ("chromegun", 349),
    ("sawnoff", 350),
    ("shotgspa", 351),
    ("micro_uzi", 352),
    ("mp5lng", 353),
    ("ak47", 355),
    ("m4", 356),
    ("cuntgun", 357),
    ("sniper", 358),
    ("rocketla", 359),
    ("heatseek", 360),
    ("flame", 361),
    ("minigun", 362),
    ("satchel", 363),
    ("bomb", 364),
    ("spraycan", 365),
    ("fire_ex", 366),
    ("camera", 367),
    ("nvgoggles", 368),
    ("irgoggles", 369),
    ("tec9", 372),
];
/// The ending of a socket's node name.
const SOCKET_SUFFIX: &str = "_socket";
/// Every point and joint lies within this many meters of the model's origin on each axis.
pub(crate) const MAX_EXTENT: f32 = 2.0;
/// Joints a vertex follows at most.
const INFLUENCES: usize = 4;

const MAGIC: &[u8; 4] = b"DLMS";
const VERSION: u32 = 7;

/// What a ped model file is compiled for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PedUse {
    /// A skin: it may hold weapons on its sockets.
    Skin,
    /// A clothing item of the player character: a body part, with no sockets.
    ClothingItem,
}

/// A weapon socket of a skin: the weapon's model number and where the right hand holds it, on `R_Hand`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Socket {
    model: u16,
    pose: BonePose,
}
/// Material flag: the game's skin shading instead of the clothing shading.
const SKIN_SHADING: u8 = 2;
/// A material with this word in its name, in any case, takes the skin shading.
const SKIN_WORD: &str = "skin";

/// The pose of a bone relative to its parent, in game axes: translation in meters and a unit quaternion (x, y, z, w).
#[derive(Debug, Clone, Copy, PartialEq)]
struct BonePose {
    translation: [f32; 3],
    rotation: [f32; 4],
}

/// A vertex in the rest pose, game axes; its tangent as `super::Vertices` has it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    tangent: [f32; 4],
    uv: [f32; 2],
    bones: [u8; INFLUENCES],
    /// Summing to 255.
    weights: [u8; INFLUENCES],
}

/// The bone of the game a joint name stands for: the name with spaces read as underscores, in any case.
fn bone_of(name: &str) -> Option<u8> {
    let name = name.trim().replace(' ', "_");
    BONES
        .iter()
        .position(|(bone, _)| bone.eq_ignore_ascii_case(&name))
        .map(|i| i as u8)
}

/// The weapon model a node named `<model>_socket` (spaces read as underscores, in any case) seats; None for a node of
/// another name.
fn socket_model(name: &str) -> Result<Option<u16>, String> {
    let name = name.trim().replace(' ', "_").to_ascii_lowercase();
    let Some(model) = name.strip_suffix(SOCKET_SUFFIX) else {
        return Ok(None);
    };
    WEAPON_MODELS
        .iter()
        .find(|(weapon, _)| *weapon == model)
        .map(|&(_, number)| Some(number))
        .ok_or_else(|| format!("socket '{name}' names no weapon model of the game"))
}

/// The triangles of a mesh: a, b, c (counter-clockwise seen from outside) and the material.
type Triangles = Vec<([u16; 3], u8)>;

/// The level of detail (ADR 0074) the skinned mesh of node `node` draws: that of the mesh or the node, or of the
/// nearest node above it named `lod1` .. `lod3`; 0 for the full mesh.
fn mesh_level(gltf: &Glb, node: usize, mesh: &Value, parent_of: &HashMap<usize, usize>) -> Result<u8, String> {
    let own = level_named(mesh).or_else(|| level_named(gltf.list("nodes").get(node)?));
    let mut above = parent_of.get(&node).copied();
    // A walk up longer than the node list runs in a cycle.
    let mut steps = 0;
    while let Some(n) = above {
        steps += 1;
        if steps > gltf.list("nodes").len() {
            return Err(bad("the glb's nodes hang on each other in a cycle"));
        }
        if let Some(level) = gltf.list("nodes").get(n).and_then(level_named) {
            return match own {
                Some(o) if o != level => Err(format!("lod{o} lies in lod{level}")),
                _ => Ok(level),
            };
        }
        above = parent_of.get(&n).copied();
    }
    Ok(own.unwrap_or(0))
}

/// Compiles `mesh` (glTF 2.0 binary with a skin on the game's ped bones) into a ped model file for `usage`; its images
/// go to `images`. A skin's levels of detail draw from `lod_distances`, one for each, or from distances derived from
/// its size (ADR 0074).
pub(crate) fn compile(
    mesh: &[u8],
    images: &mut ImageCompiler,
    usage: PedUse,
    lod_distances: Option<&[f32]>,
) -> Result<CompiledModel, String> {
    if mesh.len() > MAX_MESH_FILE {
        return Err(format!("the mesh is over {MAX_MESH_FILE} bytes"));
    }
    let gltf = Glb::parse(mesh)?;
    let skins = gltf.list("skins");
    if skins.len() != 1 {
        return Err(bad("a ped model has exactly one skin"));
    }
    let skin = &skins[0];
    let joints: Vec<usize> = skin
        .get("joints")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_u64().map(|i| i as usize)).collect())
        .unwrap_or_default();
    let worlds = gltf.world_matrices()?;
    let parent_of = gltf.parents();

    // Each joint of the skin is one bone of the game, and each bone is there once.
    let mut bone_of_joint = Vec::with_capacity(joints.len());
    let mut joint_of_bone: [Option<usize>; BONES.len()] = [None; BONES.len()];
    for (j, &node) in joints.iter().enumerate() {
        let name = gltf
            .get("nodes", node, "node")?
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("");
        let bone = bone_of(name).ok_or_else(|| format!("joint '{name}' is not a ped bone of the game"))?;
        if joint_of_bone[usize::from(bone)].replace(j).is_some() {
            return Err(format!(
                "bone '{}' is two joints of the skin",
                BONES[usize::from(bone)].0
            ));
        }
        bone_of_joint.push(bone);
    }
    if let Some(missing) = joint_of_bone.iter().position(Option::is_none) {
        return Err(format!("the skin has no joint for bone '{}'", BONES[missing].0));
    }
    let joint_of_bone: Vec<usize> = joint_of_bone.into_iter().map(|j| j.expect("checked")).collect();

    // The game's hierarchy: the nearest joint above each joint is the game's parent of its bone.
    let nodes = gltf.list("nodes").len();
    for (bone, &(name, parent)) in BONES.iter().enumerate() {
        let mut above = parent_of.get(&joints[joint_of_bone[bone]]).copied();
        // A walk up longer than the node list runs in a cycle.
        let mut steps = 0;
        while let Some(n) = above
            && !joints.contains(&n)
        {
            steps += 1;
            if steps > nodes {
                return Err(bad("the glb's nodes hang on each other in a cycle"));
            }
            above = parent_of.get(&n).copied();
        }
        let above = above.map(|n| bone_of_joint[joints.iter().position(|&j| j == n).expect("a joint")]);
        if above != parent {
            let wanted = parent.map_or("none", |p| BONES[usize::from(p)].0);
            return Err(format!("bone '{name}' must hang on '{wanted}' in the skin"));
        }
    }

    let world_of = |node: usize| -> Result<Matrix, String> {
        worlds
            .get(&node)
            .copied()
            .ok_or_else(|| bad("a joint of the skin is not in the scene"))
    };
    let mut poses = Vec::with_capacity(BONES.len());
    for (bone, &(name, parent)) in BONES.iter().enumerate() {
        let world = world_of(joints[joint_of_bone[bone]])?;
        let origin = to_game([world[12], world[13], world[14]]);
        if !within(origin) {
            return Err(format!("bone '{name}' lies past {MAX_EXTENT} m from the origin"));
        }
        let local = match parent {
            Some(p) => mul(
                &inverse_rigid(&world_of(joints[joint_of_bone[usize::from(p)]])?),
                &world,
            ),
            None => world,
        };
        poses.push(pose_in_game(&local).ok_or_else(|| format!("joint '{name}' is scaled, sheared or mirrored"))?);
    }

    // A weapon socket is a node right under the R_Hand joint; its pose is taken on that joint.
    let hand = joints[joint_of_bone[R_HAND]];
    let mut sockets: Vec<Socket> = Vec::new();
    for (node, value) in gltf.list("nodes").iter().enumerate() {
        let name = value.get("name").and_then(Value::as_str).unwrap_or("");
        let Some(model) = socket_model(name)? else {
            continue;
        };
        if usage == PedUse::ClothingItem {
            return Err(format!("socket '{name}': a clothing item holds no weapons"));
        }
        if parent_of.get(&node) != Some(&hand) {
            return Err(format!("socket '{name}' must hang on 'R_Hand'"));
        }
        if index(value, "mesh").is_some() {
            return Err(format!("socket '{name}' carries a mesh"));
        }
        if sockets.iter().any(|s| s.model == model) {
            return Err(format!("two sockets seat the model of '{name}'"));
        }
        let world = worlds
            .get(&node)
            .ok_or_else(|| format!("socket '{name}' is not in the scene"))?;
        let pose = pose_in_game(&mul(&inverse_rigid(&world_of(hand)?), world))
            .ok_or_else(|| format!("socket '{name}' is scaled, sheared or mirrored"))?;
        if !within(pose.translation) {
            return Err(format!("socket '{name}' lies past {MAX_EXTENT} m from 'R_Hand'"));
        }
        sockets.push(Socket { model, pose });
    }

    let inverse_binds: Vec<Matrix> = match index(skin, "inverseBindMatrices") {
        Some(i) => {
            let rows = gltf.accessor(i, "MAT4", 16, false)?;
            if rows.len() != joints.len() {
                return Err(bad(
                    "the skin has another number of inverse bind matrices than of joints",
                ));
            }
            rows.iter().map(|r| std::array::from_fn(|k| r[k] as f32)).collect()
        }
        None => vec![IDENTITY; joints.len()],
    };
    let skinning: Vec<Matrix> = joints
        .iter()
        .zip(&inverse_binds)
        .map(|(&node, ibm)| world_of(node).map(|w| mul(&w, ibm)))
        .collect::<Result<_, _>>()?;

    let mut vertices: Vec<Vertex> = Vec::new();
    let mut triangles: Triangles = Vec::new();
    // lod1 .. lod3: each a mesh of its own on the same bones, in the model's materials.
    let mut levels: Vec<(Vec<Vertex>, Triangles)> = (0..MAX_LEVELS).map(|_| Default::default()).collect();
    let mut materials: Vec<Option<usize>> = Vec::new();
    for (n, node) in gltf.list("nodes").iter().enumerate() {
        let Some(mesh_index) = index(node, "mesh") else {
            continue;
        };
        if index(node, "skin") != Some(0) {
            return Err(bad("every mesh of a ped model follows its skin"));
        }
        let mesh = gltf.get("meshes", mesh_index, "mesh")?;
        let level = mesh_level(&gltf, n, mesh, &parent_of)?;
        if level != 0 && usage == PedUse::ClothingItem {
            return Err(format!("lod{level}: a clothing item has no levels of detail"));
        }
        let (vertices, triangles) = match level {
            0 => (&mut vertices, &mut triangles),
            l => {
                let (v, t) = &mut levels[usize::from(l) - 1];
                (v, t)
            }
        };
        let primitives = mesh
            .get("primitives")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut computed = Vec::new();
        let mut add = || -> Result<(), String> {
            for p in primitives {
                gltf.add_skinned(
                    p,
                    &skinning,
                    &bone_of_joint,
                    vertices,
                    triangles,
                    &mut materials,
                    &mut computed,
                )?;
            }
            add_mikk_tangents(vertices, triangles, &computed)
        };
        add().map_err(|e| if level == 0 { e } else { format!("lod{level}: {e}") })?;
    }
    if triangles.is_empty() {
        return Err(bad("the glb has no triangles to draw"));
    }
    if let Some(v) = vertices.iter().find(|v| !within(v.position)) {
        return Err(format!(
            "the mesh reaches past {MAX_EXTENT} m from the origin (a point at {:?})",
            v.position
        ));
    }
    let counts: Vec<usize> = levels.iter().map(|(_, t)| t.len()).collect();
    levels.truncate(level_count(triangles.len(), &counts)?);
    for (i, (level, _)) in levels.iter().enumerate() {
        if let Some(v) = level.iter().find(|v| !within(v.position)) {
            return Err(format!(
                "lod{}: the mesh reaches past {MAX_EXTENT} m from the origin (a point at {:?})",
                i + 1,
                v.position
            ));
        }
    }
    // The box of the points the triangles draw, as for objects and vehicles: a vertex no triangle uses moves no level.
    let drawn = triangles
        .iter()
        .flat_map(|t| t.0)
        .map(|i| vertices[usize::from(i)].position);
    let distances = level_distances(levels.len(), box_radius(drawn), lod_distances)?;
    let skin_flags: Vec<u8> = materials
        .iter()
        .map(|m| {
            let name = m
                .and_then(|i| gltf.list("materials").get(i))
                .and_then(|v| v.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if name.to_ascii_lowercase().contains(SKIN_WORD) {
                SKIN_SHADING
            } else {
                0
            }
        })
        .collect();
    let material_names = gltf.material_names(&materials);
    let looks = gltf.materials(&materials, true)?;
    let materials = looks.materials;
    let images = gltf.images(&looks.images, images)?;
    let reach = vertices.iter().map(|v| super::length(v.position)).fold(0.0, f32::max);

    let mut w = Writer(Vec::new());
    w.0.extend_from_slice(MAGIC);
    w.u32(VERSION);
    // Counts fit: each was checked against its limit.
    w.u16(vertices.len() as u16);
    w.u16(triangles.len() as u16);
    w.u8(BONES.len() as u8);
    w.u8(materials.len() as u8);
    w.u8(images.len() as u8);
    // Each socket seats another of the weapon models.
    w.u8(sockets.len() as u8);
    w.u8(levels.len() as u8);
    w.0.extend_from_slice(&[0; 7]);
    for pose in &poses {
        w.vec3(pose.translation);
        pose.rotation.iter().for_each(|&c| w.f32(c));
    }
    for socket in &sockets {
        w.u16(socket.model);
        w.vec3(socket.pose.translation);
        socket.pose.rotation.iter().for_each(|&c| w.f32(c));
    }
    write_mesh(&mut w, &vertices, &triangles);
    for (m, flags) in materials.iter().zip(&skin_flags) {
        write_material(&mut w, m, *flags);
    }
    write_material_names(&mut w, &material_names);
    for image in &images {
        w.0.extend_from_slice(&image.sha256);
    }
    for ((level_vertices, level_triangles), &distance) in levels.iter().zip(&distances) {
        // Counts fit: each level keeps the limits of the full mesh.
        w.u16(level_vertices.len() as u16);
        w.u16(level_triangles.len() as u16);
        w.f32(distance);
        write_mesh(&mut w, level_vertices, level_triangles);
    }
    let bytes = w.0;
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
        breakable: false,
        timed_or_moving: false,
        timed: false,
        material_names,
        images: images.iter().map(|i| i.sha256).collect(),
    })
}

fn within(p: [f32; 3]) -> bool {
    p.iter().all(|c| c.is_finite() && c.abs() <= MAX_EXTENT)
}

/// The vertices and triangles sections of a ped model file, or of one of its levels of detail.
fn write_mesh(w: &mut Writer, vertices: &[Vertex], triangles: &[([u16; 3], u8)]) {
    for v in vertices {
        w.vec3(v.position);
        w.f32(v.uv[0]);
        w.f32(v.uv[1]);
        tangents::write_frame(w, v.normal, v.tangent);
        w.0.extend_from_slice(&v.bones);
        w.0.extend_from_slice(&v.weights);
    }
    for (t, material) in triangles {
        t.iter().for_each(|&i| w.u16(i));
        w.u8(*material);
        w.u8(0);
    }
}

/// The inverse of a rotation plus a translation.
fn inverse_rigid(m: &Matrix) -> Matrix {
    let mut out = IDENTITY;
    for r in 0..3 {
        for c in 0..3 {
            out[c * 4 + r] = m[r * 4 + c];
        }
    }
    for r in 0..3 {
        out[12 + r] = -(0..3).map(|k| m[r * 4 + k] * m[12 + k]).sum::<f32>();
    }
    out
}

/// A rigid glTF transform as a bone pose in game axes; None when it scales, shears or mirrors, or when a number in it
/// overflowed.
fn pose_in_game(m: &Matrix) -> Option<BonePose> {
    const TOLERANCE: f32 = 1e-3;
    let col = |c: usize| [m[c * 4], m[c * 4 + 1], m[c * 4 + 2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cols = [col(0), col(1), col(2)];
    // A NaN passes every comparison below.
    if m.iter().any(|c| !c.is_finite())
        || cols.iter().any(|c| (dot(*c, *c).sqrt() - 1.0).abs() > TOLERANCE)
        || [(0, 1), (0, 2), (1, 2)]
            .iter()
            .any(|&(a, b)| dot(cols[a], cols[b]).abs() > TOLERANCE)
        || super::determinant3(m) < 0.0
    {
        return None;
    }
    let r = |row: usize, c: usize| m[c * 4 + row];
    let trace = r(0, 0) + r(1, 1) + r(2, 2);
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            (r(2, 1) - r(1, 2)) / s,
            (r(0, 2) - r(2, 0)) / s,
            (r(1, 0) - r(0, 1)) / s,
            0.25 * s,
        ]
    } else if r(0, 0) > r(1, 1) && r(0, 0) > r(2, 2) {
        let s = (1.0 + r(0, 0) - r(1, 1) - r(2, 2)).sqrt() * 2.0;
        [
            0.25 * s,
            (r(0, 1) + r(1, 0)) / s,
            (r(0, 2) + r(2, 0)) / s,
            (r(2, 1) - r(1, 2)) / s,
        ]
    } else if r(1, 1) > r(2, 2) {
        let s = (1.0 + r(1, 1) - r(0, 0) - r(2, 2)).sqrt() * 2.0;
        [
            (r(0, 1) + r(1, 0)) / s,
            0.25 * s,
            (r(1, 2) + r(2, 1)) / s,
            (r(0, 2) - r(2, 0)) / s,
        ]
    } else {
        let s = (1.0 + r(2, 2) - r(0, 0) - r(1, 1)).sqrt() * 2.0;
        [
            (r(0, 2) + r(2, 0)) / s,
            (r(1, 2) + r(2, 1)) / s,
            0.25 * s,
            (r(1, 0) - r(0, 1)) / s,
        ]
    };
    let n = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    let q = q.map(|c| c / n);
    // The game's axes are glTF's turned (x, -z, y): the rotation's axis turns with them.
    Some(BonePose {
        translation: to_game([m[12], m[13], m[14]]),
        rotation: [q[0], -q[2], q[1], q[3]],
    })
}

/// Completes the frames of the vertices from `base` on, which `triangles` draw: a vertex whose glb normal is missing or
/// no direction takes the normal of the faces around it. `given`: every vertex has the glb's normal and tangent, which
/// it keeps; otherwise its tangent is left to `add_mikk_tangents`.
fn add_frames(vertices: &mut [Vertex], base: usize, triangles: &[[u16; 3]], given: bool) {
    let faces = tangents::face_normals(|i| vertices[i].position, base..vertices.len(), triangles);
    for (v, face) in vertices[base..].iter_mut().zip(faces) {
        if unit(v.normal).is_none() {
            v.normal = face;
        }
        v.tangent = tangents::square(v.normal, if given { v.tangent } else { [1.0, 0.0, 0.0, 1.0] });
    }
}

/// The MikkTSpace tangents of the triangles `computed` names, computed over all of them together, as Blender bakes a
/// mesh across its materials. A vertex that takes two tangents is drawn by a copy of it for the second.
fn add_mikk_tangents(
    vertices: &mut Vec<Vertex>,
    triangles: &mut [([u16; 3], u8)],
    computed: &[usize],
) -> Result<(), String> {
    if computed.is_empty() {
        return Ok(());
    }
    let mut tris: Vec<[u16; 3]> = computed.iter().map(|&k| triangles[k].0).collect();
    let corners = tangents::corner_tangents(|i| (vertices[i].position, vertices[i].normal, vertices[i].uv), &tris)?;
    tangents::place_tangents(&mut tris, &corners, |v, tangent, first| {
        let v = usize::from(v);
        if first {
            vertices[v].tangent = tangent;
            return Ok(v as u16);
        }
        if vertices.len() == MAX_VERTICES {
            return Err(format!("the mesh has over {MAX_VERTICES} vertices"));
        }
        vertices.push(Vertex { tangent, ..vertices[v] });
        // Below MAX_VERTICES.
        Ok((vertices.len() - 1) as u16)
    })?;
    for (&k, t) in computed.iter().zip(tris) {
        triangles[k].0 = t;
    }
    Ok(())
}

impl Glb<'_> {
    /// The parent node of each node that has one.
    fn parents(&self) -> HashMap<usize, usize> {
        let mut out = HashMap::new();
        for (i, node) in self.list("nodes").iter().enumerate() {
            for c in node
                .get("children")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
            {
                out.insert(c as usize, i);
            }
        }
        out
    }

    /// The scene's place of each node of its default scene, glTF axes.
    fn world_matrices(&self) -> Result<HashMap<usize, Matrix>, String> {
        let scene_index = index(&self.json, "scene").unwrap_or(0);
        let roots: Vec<usize> = self
            .get("scenes", scene_index, "scene")?
            .get("nodes")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_u64().map(|i| i as usize)).collect())
            .unwrap_or_default();
        let mut out = HashMap::new();
        let mut stack: Vec<(usize, Matrix, usize)> = roots.into_iter().map(|n| (n, IDENTITY, 0)).collect();
        while let Some((n, parent, depth)) = stack.pop() {
            if depth > 64 || out.len() > 4096 {
                return Err(bad("the glb's node tree is too deep or too large"));
            }
            let node = self.get("nodes", n, "node")?;
            let world = mul(&parent, &node_matrix(node)?);
            if out.insert(n, world).is_some() {
                return Err(bad("a glb node appears twice in the scene"));
            }
            for c in node
                .get("children")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
            {
                stack.push((c as usize, world, depth + 1));
            }
        }
        Ok(out)
    }

    /// Weights of a skinned primitive: floats, or unsigned bytes or shorts read as fractions of their range.
    fn weights(&self, i: usize) -> Result<Vec<Vec<f64>>, String> {
        let a = self.get("accessors", i, "accessor")?;
        match index(a, "componentType") {
            Some(5126) => self.accessor(i, "VEC4", 4, false),
            Some(component @ (5121 | 5123)) if a.get("normalized").and_then(Value::as_bool) == Some(true) => {
                let full = if component == 5121 { 255.0 } else { 65535.0 };
                Ok(self
                    .accessor(i, "VEC4", 4, true)?
                    .into_iter()
                    .map(|r| r.into_iter().map(|w| w / full).collect())
                    .collect())
            }
            _ => Err(format!("accessor {i} has weights of a type that is not supported")),
        }
    }

    /// Adds a skinned primitive in its rest pose: each vertex placed by the joints it follows. Without the glb's
    /// tangents its triangles join `computed`, for `add_mikk_tangents`.
    #[allow(clippy::too_many_arguments)]
    fn add_skinned(
        &self,
        p: &Value,
        skinning: &[Matrix],
        bone_of_joint: &[u8],
        vertices: &mut Vec<Vertex>,
        triangles: &mut Vec<([u16; 3], u8)>,
        materials: &mut Vec<Option<usize>>,
        computed: &mut Vec<usize>,
    ) -> Result<(), String> {
        if index(p, "mode").unwrap_or(4) != 4 {
            return Err(bad("a glb primitive is not a triangle list"));
        }
        let attributes = p
            .get("attributes")
            .ok_or_else(|| bad("a glb primitive has no attributes"))?;
        let attribute = |name: &str| index(attributes, name);
        let points = self.accessor(
            attribute("POSITION").ok_or_else(|| bad("a glb primitive has no positions"))?,
            "VEC3",
            3,
            false,
        )?;
        let joints = self.accessor(
            attribute("JOINTS_0").ok_or_else(|| bad("a glb primitive has no joints"))?,
            "VEC4",
            4,
            true,
        )?;
        let weights = self.weights(attribute("WEIGHTS_0").ok_or_else(|| bad("a glb primitive has no weights"))?)?;
        let normals = match attribute("NORMAL") {
            Some(i) => Some(self.accessor(i, "VEC3", 3, false)?),
            None => None,
        };
        // glTF takes tangents only with normals.
        let tangents = match (&normals, attribute("TANGENT")) {
            (Some(_), Some(i)) => Some(self.accessor(i, "VEC4", 4, false)?),
            _ => None,
        };
        let uvs = match attribute("TEXCOORD_0") {
            Some(i) => Some(self.accessor(i, "VEC2", 2, false)?),
            None => None,
        };
        let n = points.len();
        if joints.len() != n
            || weights.len() != n
            || normals.as_ref().is_some_and(|v| v.len() != n)
            || tangents.as_ref().is_some_and(|v| v.len() != n)
            || uvs.as_ref().is_some_and(|v| v.len() != n)
        {
            return Err(bad("a glb primitive has attributes of different lengths"));
        }
        let base = vertices.len();
        if base + n > MAX_VERTICES {
            return Err(format!("the mesh has over {MAX_VERTICES} vertices"));
        }
        // Whether every vertex has a normal and a tangent from the glb.
        let mut given = tangents.is_some();
        for i in 0..n {
            // The strongest joints, up to four, weighted to a whole.
            let mut influences: Vec<(usize, f64)> = (0..4)
                .filter(|&k| weights[i][k] > 0.0)
                .map(|k| (joints[i][k] as usize, weights[i][k]))
                .collect();
            if influences.iter().any(|&(j, w)| j >= skinning.len() || !w.is_finite()) {
                return Err(bad("a glb vertex names a joint the skin does not have"));
            }
            influences.sort_by(|a, b| b.1.total_cmp(&a.1));
            influences.truncate(INFLUENCES);
            let total: f64 = influences.iter().map(|&(_, w)| w).sum();
            if total <= 0.0 {
                return Err(bad("a glb vertex follows no joint"));
            }
            let p = [points[i][0] as f32, points[i][1] as f32, points[i][2] as f32];
            let mut position = [0.0f32; 3];
            let mut normal = [0.0f32; 3];
            let mut along = [0.0f32; 3];
            // The joints' turns blended as the vertex's normal and tangent are.
            let mut blend = [0.0f32; 16];
            let mut bones = [0u8; INFLUENCES];
            let mut bytes = [0u8; INFLUENCES];
            for (k, &(j, w)) in influences.iter().enumerate() {
                let share = (w / total) as f32;
                let at = transform(&skinning[j], p);
                (0..3).for_each(|c| position[c] += at[c] * share);
                let m = &skinning[j];
                (0..12).for_each(|k| blend[k] += m[k] * share);
                let turn = |v: &[f64]| -> [f32; 3] {
                    let v = [v[0] as f32, v[1] as f32, v[2] as f32];
                    [0, 1, 2].map(|r| m[r] * v[0] + m[4 + r] * v[1] + m[8 + r] * v[2])
                };
                if let Some(normals) = &normals {
                    let turned = turn(&normals[i]);
                    (0..3).for_each(|c| normal[c] += turned[c] * share);
                }
                if let Some(tangents) = &tangents {
                    let turned = turn(&tangents[i]);
                    (0..3).for_each(|c| along[c] += turned[c] * share);
                }
                bones[k] = bone_of_joint[j];
                bytes[k] = (w / total * 255.0).round() as u8;
            }
            // The rounding goes to the strongest joint, so the weights make 255.
            let sum: u32 = bytes.iter().map(|&b| u32::from(b)).sum();
            bytes[0] = (i64::from(bytes[0]) + 255 - i64::from(sum)).clamp(0, 255) as u8;
            let uv = uvs.as_ref().map_or([0.0, 0.0], |uv| [uv[i][0] as f32, uv[i][1] as f32]);
            if !uv.iter().all(|c| c.is_finite()) {
                return Err(bad(
                    "a glb primitive has a texture coordinate that is not a finite number",
                ));
            }
            // Filled below when the glb's are no directions; a vertex keeps a tangent only with its normal.
            let normal = unit(to_game(normal));
            let tangent = tangents.as_ref().and_then(|t| {
                let w = t[i][3] as f32;
                // Joints that mirror the vertex turn its bitangent around.
                let mirrored = determinant3(&blend) < 0.0;
                let sign = if (w < 0.0) != mirrored { -1.0 } else { 1.0 };
                let along = unit(to_game(along))?;
                (w.is_finite() && w != 0.0).then_some([along[0], along[1], along[2], sign])
            });
            given &= normal.is_some() && tangent.is_some();
            vertices.push(Vertex {
                position: to_game(position),
                normal: normal.unwrap_or_default(),
                tangent: tangent.unwrap_or_default(),
                uv,
                bones,
                weights: bytes,
            });
        }
        let corners: Vec<usize> = match index(p, "indices") {
            Some(i) => self
                .accessor(i, "SCALAR", 1, true)?
                .iter()
                .map(|r| r[0] as usize)
                .collect(),
            None => (0..n).collect(),
        };
        if !corners.len().is_multiple_of(3) || corners.iter().any(|&c| c >= n) {
            return Err(bad("a glb primitive has a broken index list"));
        }
        let material = index(p, "material");
        let at = materials.iter().position(|m| *m == material).unwrap_or_else(|| {
            materials.push(material);
            materials.len() - 1
        });
        if materials.len() > MAX_MATERIALS {
            return Err(format!("the glb uses over {MAX_MATERIALS} materials"));
        }
        if triangles.len() + corners.len() / 3 > MAX_TRIANGLES {
            return Err(format!("the mesh has over {MAX_TRIANGLES} triangles"));
        }
        let tris: Vec<[u16; 3]> = corners
            .chunks(3)
            .map(|t| [t[0], t[1], t[2]].map(|c| (base + c) as u16))
            .collect();
        add_frames(vertices, base, &tris, given);
        if !given {
            computed.extend(triangles.len()..triangles.len() + tris.len());
        }
        triangles.extend(tris.into_iter().map(|t| (t, at as u8)));
        Ok(())
    }
}

/// A glb of a ped on the game's bones (one triangle, each bone 5 cm above its parent), for tests of what uses models.
#[cfg(test)]
pub(crate) fn sample_ped_glb() -> Vec<u8> {
    tests::ped(|_| {})
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::tests::glb;
    use super::*;

    /// `super::compile` with images compiled and dropped.
    fn compile(mesh: &[u8]) -> Result<CompiledModel, String> {
        super::compile(mesh, &mut ImageCompiler::default(), PedUse::Skin, None)
    }

    /// A ped glb: a node per bone in the game's hierarchy, then the skinned mesh node; `edit` changes the JSON first.
    pub(super) fn ped(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
        ped_with(edit, &[])
    }

    /// A ped glb as `ped` makes it, with `extra` bytes after its 188 bytes of data.
    fn ped_with(edit: impl FnOnce(&mut Value), extra: &[u8]) -> Vec<u8> {
        let mut nodes: Vec<Value> = BONES
            .iter()
            .map(|(name, parent)| {
                json!({"name": name, "translation": if parent.is_some() { [0.0, 0.05, 0.0] } else { [0.0, 0.0, 0.0] }})
            })
            .collect();
        for (i, (_, parent)) in BONES.iter().enumerate() {
            if let Some(p) = parent {
                let children = nodes[usize::from(*p)]
                    .as_object_mut()
                    .unwrap()
                    .entry("children")
                    .or_insert(json!([]));
                children.as_array_mut().unwrap().push(json!(i));
            }
        }
        nodes.push(json!({"name": "body", "mesh": 0, "skin": 0}));
        let mut bin = Vec::new();
        for p in [[0.0f32, 0.0, 0.0], [0.1, 0.0, 0.0], [0.0, 0.1, 0.0]] {
            p.iter().for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        // Joints (u8): the first vertex on Pelvis, the second half Head and half Neck, the third on Root.
        bin.extend_from_slice(&[1, 0, 0, 0, 5, 4, 0, 0, 0, 0, 0, 0]);
        for w in [[1.0f32, 0.0, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]] {
            w.iter().for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        for i in [0u16, 1, 2] {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        // At 104, for tests that name them: a normal along glTF +Z and a tangent along +Y, bitangent sign -1, a vertex.
        bin.extend_from_slice(&[0, 0]);
        for _ in 0..3 {
            [0.0f32, 0.0, 1.0]
                .iter()
                .for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        for _ in 0..3 {
            [0.0f32, 1.0, 0.0, -1.0]
                .iter()
                .for_each(|c| bin.extend_from_slice(&c.to_le_bytes()));
        }
        bin.extend_from_slice(extra);
        let mut doc = json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0, BONES.len()]}],
            "nodes": nodes,
            "skins": [{"joints": (0..BONES.len()).collect::<Vec<_>>()}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2}, "indices": 3, "material": 0}]}],
            "materials": [{"name": "jacket"}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 1, "componentType": 5121, "count": 3, "type": "VEC4"},
                {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4"},
                {"bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR"}
            ],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 12},
                {"buffer": 0, "byteOffset": 48, "byteLength": 48},
                {"buffer": 0, "byteOffset": 96, "byteLength": 6},
                {"buffer": 0, "byteOffset": 104, "byteLength": 36},
                {"buffer": 0, "byteOffset": 140, "byteLength": 48}
            ],
            "buffers": [{"byteLength": 188}]
        });
        edit(&mut doc);
        glb(&doc.to_string(), &bin)
    }

    fn f32_at(b: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    const HEADER: usize = 24;
    const BONE: usize = 28;
    const SOCKET: usize = 30;
    const VERTEX: usize = 42;

    #[test]
    fn a_ped_on_the_game_bones_compiles_in_game_axes() {
        let m = compile(&ped(|_| {})).unwrap();
        let b = &m.bytes;
        assert_eq!(&b[..4], b"DLMS");
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 7);
        assert_eq!(u16::from_le_bytes([b[8], b[9]]), 3, "vertices");
        assert_eq!(u16::from_le_bytes([b[10], b[11]]), 1, "triangles");
        assert_eq!(
            (b[12], b[13], b[14], b[15]),
            (32, 1, 0, 0),
            "bones, materials, images, sockets"
        );
        // Pelvis is 5 cm above Root along glTF's Y: the game's Z.
        let pelvis = HEADER + BONE;
        assert_eq!(
            [f32_at(b, pelvis), f32_at(b, pelvis + 4), f32_at(b, pelvis + 8)],
            [0.0, 0.0, 0.05]
        );
        assert_eq!(f32_at(b, pelvis + 24), 1.0, "no turn: w is 1");
        // The second vertex: (0.1, 0, 0) glTF, bones Head and Neck, half each; without inverse bind matrices glTF binds
        // it as the joints stand (Head 25 cm, Neck 20 cm up).
        let v = HEADER + BONES.len() * BONE + VERTEX;
        let at = [f32_at(b, v), f32_at(b, v + 4), f32_at(b, v + 8)];
        assert!(
            (at[0] - 0.1).abs() < 1e-6 && at[1].abs() < 1e-6 && (at[2] - 0.225).abs() < 1e-6,
            "{at:?}"
        );
        assert_eq!(&b[v + 34..v + 42], &[5, 4, 0, 0, 127, 128, 0, 0], "255 together");
        // Without normals each takes its triangle's: glTF +Z is the game's -Y. The tangent is any square to it.
        let snorm = |at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
        assert_eq!([snorm(v + 20), snorm(v + 22), snorm(v + 24)], [0, -32767, 0]);
        assert_eq!(snorm(v + 28), 0, "square to the normal");
        assert_eq!(
            b.len(),
            HEADER + 32 * BONE + 3 * VERTEX + 8 + 48 + crate::protocol::TEXTURE_NAME_LEN
        );
    }

    #[test]
    fn a_ped_keeps_the_normals_and_tangents_of_its_glb() {
        let framed = |tangents: bool| {
            compile(&ped(|doc| {
                let accessors = doc["accessors"].as_array_mut().unwrap();
                accessors.push(json!({"bufferView": 4, "componentType": 5126, "count": 3, "type": "VEC3"}));
                accessors.push(json!({"bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC4"}));
                let attributes = &mut doc["meshes"][0]["primitives"][0]["attributes"];
                attributes["NORMAL"] = json!(4);
                if tangents {
                    attributes["TANGENT"] = json!(5);
                }
            }))
            .unwrap()
            .bytes
        };
        let snorms = |b: &[u8], v: usize| -> Vec<i16> {
            let at = HEADER + BONES.len() * BONE + v * VERTEX + 20;
            (0..7)
                .map(|k| i16::from_le_bytes([b[at + 2 * k], b[at + 2 * k + 1]]))
                .collect()
        };
        // glTF +Z is the game's -Y, glTF +Y the game's +Z.
        let b = framed(true);
        for v in 0..3 {
            assert_eq!(snorms(&b, v), [0, -32767, 0, 0, 0, 32767, -32767]);
        }
        // Without tangents MikkTSpace's: the texture coordinates are all 0, so any tangent square to the normal.
        let b = framed(false);
        let s = snorms(&b, 0);
        assert_eq!((s[..3].to_vec(), s[4]), (vec![0, -32767, 0], 0));
    }

    #[test]
    fn bone_names_with_spaces_or_another_case_are_the_game_bones() {
        assert!(
            compile(&ped(|d| {
                d["nodes"][9]["name"] = json!("Bip01 L Clavicle");
                d["nodes"][5]["name"] = json!("head");
            }))
            .is_ok()
        );
    }

    #[test]
    fn a_skin_short_of_a_bone_or_with_another_joint_refuses_the_start() {
        let err = compile(&ped(|d| d["skins"][0]["joints"].as_array_mut().unwrap().truncate(31))).unwrap_err();
        assert!(err.contains("no joint for bone 'R_Toe0'"), "{err}");
        let err = compile(&ped(|d| d["nodes"][31]["name"] = json!("Tail"))).unwrap_err();
        assert!(err.contains("'Tail' is not a ped bone"), "{err}");
        let err = compile(&ped(|d| d["nodes"][30]["name"] = json!("L_Foot"))).unwrap_err();
        assert!(err.contains("two joints"), "{err}");
    }

    #[test]
    fn a_bone_under_another_parent_refuses_the_start() {
        // L_Thigh (24) under Spine (2) instead of Pelvis (1).
        let err = compile(&ped(|d| {
            d["nodes"][1]["children"]
                .as_array_mut()
                .unwrap()
                .retain(|c| c != &json!(24));
            d["nodes"][2]["children"].as_array_mut().unwrap().push(json!(24));
        }))
        .unwrap_err();
        assert!(err.contains("'L_Thigh' must hang on 'Pelvis'"), "{err}");
    }

    #[test]
    fn a_scaled_joint_a_loose_mesh_and_a_far_point_refuse_the_start() {
        let err = compile(&ped(|d| d["nodes"][3]["scale"] = json!([1.0, 2.0, 1.0]))).unwrap_err();
        assert!(err.contains("'Spine1' is scaled"), "{err}");
        let err = compile(&ped(|d| {
            d["nodes"][32]
                .as_object_mut()
                .unwrap()
                .remove("skin")
                .map(|_| ())
                .unwrap()
        }))
        .unwrap_err();
        assert!(err.contains("follows its skin"), "{err}");
        let err = compile(&ped(|d| d["nodes"][0]["translation"] = json!([0.0, 3.0, 0.0]))).unwrap_err();
        assert!(err.contains("past 2 m"), "{err}");
    }

    #[test]
    fn nodes_hanging_on_each_other_in_a_cycle_refuse_the_start() {
        // Two nodes outside the scene each name the other a child, and Root hangs on them.
        let err = compile(&ped(|d| {
            let nodes = d["nodes"].as_array_mut().unwrap();
            nodes.push(json!({"name": "a", "children": [34]}));
            nodes.push(json!({"name": "b", "children": [33, 0]}));
        }))
        .unwrap_err();
        assert!(err.contains("cycle"), "{err}");
    }

    /// A node `name` under node `parent`, after the mesh node; `extra` adds its fields.
    fn hang(doc: &mut Value, parent: usize, name: &str, extra: Value) {
        let nodes = doc["nodes"].as_array_mut().unwrap();
        let mut node = json!({ "name": name });
        if let (Some(node), Some(extra)) = (node.as_object_mut(), extra.as_object()) {
            node.extend(extra.clone());
        }
        nodes.push(node);
        let at = nodes.len() - 1;
        let children = nodes[parent]
            .as_object_mut()
            .unwrap()
            .entry("children")
            .or_insert(json!([]));
        children.as_array_mut().unwrap().push(json!(at));
    }

    #[test]
    fn a_socket_on_the_right_hand_compiles_with_its_pose_on_the_hand() {
        let m = compile(&ped(|d| {
            hang(d, R_HAND, "Micro Uzi_SOCKET", json!({"translation": [0.1, 0.02, 0.0]}));
        }))
        .unwrap();
        let b = &m.bytes;
        assert_eq!(b[15], 1, "one socket");
        let at = HEADER + BONES.len() * BONE;
        assert_eq!(u16::from_le_bytes([b[at], b[at + 1]]), 352, "micro_uzi");
        // glTF +Y is the game's +Z.
        let t = [f32_at(b, at + 2), f32_at(b, at + 6), f32_at(b, at + 10)];
        assert!(
            (t[0] - 0.1).abs() < 1e-6 && t[1].abs() < 1e-6 && (t[2] - 0.02).abs() < 1e-6,
            "{t:?}"
        );
        assert_eq!(f32_at(b, at + 26), 1.0, "no turn: w is 1");
        assert_eq!(
            b.len(),
            HEADER + 32 * BONE + SOCKET + 3 * VERTEX + 8 + 48 + crate::protocol::TEXTURE_NAME_LEN
        );
    }

    #[test]
    fn a_socket_off_the_right_hand_of_no_weapon_twice_or_scaled_refuses_the_start() {
        let err = compile(&ped(|d| hang(d, 12, "colt45_socket", json!({})))).unwrap_err();
        assert!(err.contains("must hang on 'R_Hand'"), "{err}");
        let err = compile(&ped(|d| hang(d, R_HAND, "uzi_socket", json!({})))).unwrap_err();
        assert!(err.contains("names no weapon model"), "{err}");
        let err = compile(&ped(|d| {
            hang(d, R_HAND, "colt45_socket", json!({}));
            hang(d, R_HAND, "COLT45_socket", json!({}));
        }))
        .unwrap_err();
        assert!(err.contains("two sockets"), "{err}");
        let err = compile(&ped(|d| {
            hang(d, R_HAND, "colt45_socket", json!({"scale": [2.0, 1.0, 1.0]}))
        }))
        .unwrap_err();
        assert!(err.contains("is scaled"), "{err}");
        // A scale past f32 turns the matrix into NaNs.
        let err = compile(&ped(|d| {
            hang(d, R_HAND, "colt45_socket", json!({"scale": [1e39, 1.0, 1.0]}))
        }))
        .unwrap_err();
        assert!(err.contains("is scaled"), "{err}");
        let err = compile(&ped(|d| hang(d, R_HAND, "colt45_socket", json!({"mesh": 0})))).unwrap_err();
        assert!(err.contains("carries a mesh"), "{err}");
    }

    #[test]
    fn a_clothing_item_with_a_socket_refuses_the_start() {
        let err = super::compile(
            &ped(|d| hang(d, R_HAND, "colt45_socket", json!({}))),
            &mut ImageCompiler::default(),
            PedUse::ClothingItem,
            None,
        )
        .unwrap_err();
        assert!(err.contains("holds no weapons"), "{err}");
    }

    /// A ped whose full mesh draws its triangle `full` times, with a mesh node of `levels` (name, its triangle's times)
    /// after it.
    fn leveled(full: usize, levels: &[(&str, usize)]) -> Vec<u8> {
        let levels: Vec<(String, usize)> = levels.iter().map(|(n, t)| (n.to_string(), *t)).collect();
        ped(move |d| {
            let primitive = d["meshes"][0]["primitives"][0].clone();
            d["meshes"][0]["primitives"] = json!(vec![primitive.clone(); full]);
            for (name, triangles) in levels {
                let mesh = d["meshes"].as_array().unwrap().len();
                d["meshes"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"primitives": vec![primitive.clone(); triangles]}));
                let node = d["nodes"].as_array().unwrap().len();
                d["nodes"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"name": name, "mesh": mesh, "skin": 0}));
                d["scenes"][0]["nodes"].as_array_mut().unwrap().push(json!(node));
            }
        })
    }

    #[test]
    fn levels_of_detail_follow_the_bones_and_draw_from_their_distances() {
        let glb = leveled(3, &[("lod1", 2), ("lod2", 1)]);
        let m = super::compile(&glb, &mut ImageCompiler::default(), PedUse::Skin, Some(&[12.0, 30.0])).unwrap();
        let b = &m.bytes;
        assert_eq!(b[16], 2, "levels");
        let full = HEADER + 32 * BONE + 9 * VERTEX + 3 * 8 + 48 + crate::protocol::TEXTURE_NAME_LEN;
        assert_eq!(u16::from_le_bytes([b[full], b[full + 1]]), 6, "lod1 vertices");
        assert_eq!(u16::from_le_bytes([b[full + 2], b[full + 3]]), 2, "lod1 triangles");
        assert_eq!(f32_at(b, full + 4), 12.0);
        // Its second vertex follows Head and Neck, half each, as the full mesh's does.
        let v = full + 8 + VERTEX;
        assert_eq!(&b[v + 34..v + 42], &[5, 4, 0, 0, 127, 128, 0, 0]);
        let lod2 = full + 8 + 6 * VERTEX + 2 * 8;
        assert_eq!(u16::from_le_bytes([b[lod2 + 2], b[lod2 + 3]]), 1, "lod2 triangles");
        assert_eq!(f32_at(b, lod2 + 4), 30.0);
        assert_eq!(b.len(), lod2 + 8 + 3 * VERTEX + 8);
        // Without distances the server derives them from the size of the full mesh: lod1 at 10 radii.
        let auto = compile(&glb).unwrap();
        let points = [[0.0f32, 0.0, 0.05], [0.1, 0.0, 0.225], [0.0, 0.0, 0.1]];
        let radius = super::box_radius(points);
        assert!((f32_at(&auto.bytes, full + 4) - 10.0 * radius).abs() < 1e-4);
        assert!((f32_at(&auto.bytes, lod2 + 4) - 20.0 * radius).abs() < 1e-4);
        // A mesh named lod1 is a level as a node named lod1 is; the server's reach is the full mesh's.
        let named = compile(&ped(|d| {
            let primitive = d["meshes"][0]["primitives"][0].clone();
            d["meshes"][0]["primitives"] = json!(vec![primitive.clone(); 2]);
            d["meshes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name": "lod1", "primitives": [primitive]}));
            d["nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name": "far", "mesh": 1, "skin": 0}));
            d["scenes"][0]["nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!(BONES.len() + 1));
        }))
        .unwrap();
        assert_eq!(named.bytes[16], 1);
        assert_eq!(named.reach, m.reach);
    }

    #[test]
    fn automatic_distances_leave_out_a_vertex_no_triangle_draws() {
        // After the fixture's data: four positions, the fourth 1 m along glTF +Z, then their joints and weights, all on
        // Pelvis. The fixture's indices draw the first three.
        let mut extra = Vec::new();
        for p in [[0.0f32, 0.0, 0.0], [0.1, 0.0, 0.0], [0.0, 0.1, 0.0], [0.0, 0.0, 1.0]] {
            p.iter().for_each(|c| extra.extend_from_slice(&c.to_le_bytes()));
        }
        for _ in 0..4 {
            extra.extend_from_slice(&[1, 0, 0, 0]);
        }
        for _ in 0..4 {
            [1.0f32, 0.0, 0.0, 0.0]
                .iter()
                .for_each(|c| extra.extend_from_slice(&c.to_le_bytes()));
        }
        // A full mesh of two triangles and lod1 of one, from the first `count` of the four vertices.
        let lod1_distance = |count: usize| {
            let glb = ped_with(
                |d| {
                    d["bufferViews"].as_array_mut().unwrap().extend([
                        json!({"buffer": 0, "byteOffset": 188, "byteLength": 48}),
                        json!({"buffer": 0, "byteOffset": 236, "byteLength": 16}),
                        json!({"buffer": 0, "byteOffset": 252, "byteLength": 64}),
                    ]);
                    d["buffers"][0]["byteLength"] = json!(316);
                    d["accessors"].as_array_mut().unwrap().extend([
                        json!({"bufferView": 6, "componentType": 5126, "count": count, "type": "VEC3"}),
                        json!({"bufferView": 7, "componentType": 5121, "count": count, "type": "VEC4"}),
                        json!({"bufferView": 8, "componentType": 5126, "count": count, "type": "VEC4"}),
                    ]);
                    let primitive = json!({
                        "attributes": {"POSITION": 4, "JOINTS_0": 5, "WEIGHTS_0": 6}, "indices": 3, "material": 0
                    });
                    d["meshes"] = json!([
                        {"primitives": [primitive.clone(), primitive.clone()]},
                        {"primitives": [primitive]}
                    ]);
                    d["nodes"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"name": "lod1", "mesh": 1, "skin": 0}));
                    d["scenes"][0]["nodes"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(BONES.len() + 1));
                },
                &extra,
            );
            let m = compile(&glb).unwrap();
            assert_eq!(m.bytes[16], 1, "levels");
            let full = HEADER + 32 * BONE + 2 * count * VERTEX + 2 * 8 + 48 + crate::protocol::TEXTURE_NAME_LEN;
            assert_eq!(
                usize::from(u16::from_le_bytes([m.bytes[full], m.bytes[full + 1]])),
                count,
                "lod1 vertices"
            );
            f32_at(&m.bytes, full + 4)
        };
        let drawn = lod1_distance(3);
        assert!(drawn > 0.0);
        assert_eq!(lod1_distance(4), drawn);
    }

    #[test]
    fn levels_out_of_order_not_coarser_or_of_a_clothing_item_refuse_the_start() {
        let refused = |glb: Vec<u8>, what: &str| {
            let err = compile(&glb).unwrap_err();
            assert!(err.contains(what), "{err}");
        };
        refused(leveled(2, &[("lod2", 1)]), "lod2 needs lod1");
        refused(
            leveled(2, &[("lod1", 2)]),
            "lod1 has 2 triangles, not fewer than the 2 of the intact look",
        );
        refused(
            leveled(3, &[("lod1", 2), ("lod2", 2)]),
            "lod2 has 2 triangles, not fewer than the 2 of lod1",
        );
        let err = super::compile(
            &leveled(2, &[("lod1", 1)]),
            &mut ImageCompiler::default(),
            PedUse::Skin,
            Some(&[10.0, 20.0]),
        )
        .unwrap_err();
        assert!(err.contains("names 2 distances for the glb's 1 levels"), "{err}");
        let err = super::compile(
            &leveled(2, &[("lod1", 1)]),
            &mut ImageCompiler::default(),
            PedUse::ClothingItem,
            None,
        )
        .unwrap_err();
        assert!(err.contains("a clothing item has no levels of detail"), "{err}");
    }

    #[test]
    fn a_material_named_skin_takes_the_skin_shading() {
        let m = compile(&ped(|d| d["materials"][0]["name"] = json!("Body_SKIN"))).unwrap();
        let flags = HEADER + 32 * BONE + 3 * VERTEX + 8 + 41;
        assert_eq!(m.bytes[flags], SKIN_SHADING);
    }
}
